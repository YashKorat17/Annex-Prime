//! An order's photos and documents: the design a customer sent, a signed slip, a measurement. The order lists them
//! (Record.files) and each file is an Image of the same ID, used for "orders", under the company's own folder of UPLOAD_DIR,
//! so backups hold them as they hold every upload. They are the business's own: the business an order reaches on AES gets
//! none of them (aes_pages::shared_copy names what it gets).

use axum::http::header;
use axum::response::Response;
use bson::doc;

use super::audit;
use super::files::{room_for, serve_content, sniff_image, upload_path, write_file};
use super::guard::require_write;
use super::ledger::ch;
use super::storage::opens_here;
use super::store::{col, get_record, live_scope, named};
use super::util::{new_id, now};
use super::web::{biz, fail, ok, Ctx, Res, E};
use super::A;
use crate::db::FindOpts;
use crate::mdl::{Image, OrderFile, Record};
use crate::ops::{clean_file_name, file_ext, upload_rel, valid_upload};

/// MAX_ORDER_FILE is the largest photo or document, in bytes. The browser makes a photo small before it sends it.
pub const MAX_ORDER_FILE: usize = 25 << 20;
const MAX_THUMB_BYTES: usize = 512 << 10;
/// MAX_FILES is how many an order holds; "files.19" below is the last of them.
const MAX_FILES: usize = 20;

/// kind_of is what a file is and the ending it is stored with: a photo or a PDF by its first bytes, an office document or
/// a text by its ending, when its first bytes agree. None: not a photo or a document.
fn kind_of(name: &str, data: &[u8]) -> Option<(&'static str, &'static str)> {
    if let Some(photo) = sniff_image(data) {
        return Some(photo);
    }
    if data.starts_with(b"%PDF-") {
        return Some(("application/pdf", ".pdf"));
    }
    // The newer office files are zips; the older ones all start with the same eight bytes; a text holds no zero byte.
    let (zip, old, text) = (data.starts_with(b"PK\x03\x04"), data.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]), !data.contains(&0));
    match file_ext(name).as_str() {
        ".docx" if zip => Some(("application/vnd.openxmlformats-officedocument.wordprocessingml.document", ".docx")),
        ".xlsx" if zip => Some(("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", ".xlsx")),
        ".pptx" if zip => Some(("application/vnd.openxmlformats-officedocument.presentationml.presentation", ".pptx")),
        ".odt" if zip => Some(("application/vnd.oasis.opendocument.text", ".odt")),
        ".ods" if zip => Some(("application/vnd.oasis.opendocument.spreadsheet", ".ods")),
        ".doc" if old => Some(("application/msword", ".doc")),
        ".xls" if old => Some(("application/vnd.ms-excel", ".xls")),
        ".ppt" if old => Some(("application/vnd.ms-powerpoint", ".ppt")),
        ".rtf" if text => Some(("application/rtf", ".rtf")),
        ".csv" if text => Some(("text/csv", ".csv")),
        ".txt" if text => Some(("text/plain", ".txt")),
        _ => None,
    }
}

/// only_orders refuses the other kinds of record, which keep no files.
fn only_orders(c: &Ctx) -> Result<(), Response> {
    if c.param("kind") == "orders" {
        Ok(())
    } else {
        Err(fail(404, "Photos and documents are kept with orders"))
    }
}

/// forget takes an image's files off the disk.
async fn forget(a: &A, img: &Image) {
    for rel in [&img.path, &img.thumb] {
        if valid_upload(&img.tenant_id, rel) {
            let _ = tokio::fs::remove_file(upload_path(a, rel)).await;
        }
    }
}

/// add_order_file: POST /api/records/orders/:id/files (multipart: file and, for a photo, a small copy, thumb) keeps a photo
/// or a document with the order, and answers with the order.
pub async fn add_order_file(a: A, c: Ctx) -> Res {
    only_orders(&c)?;
    require_write(&c, "orders")?;
    let form = c.form().await;
    let Some(file) = form.file("file").filter(|f| !f.data.is_empty()) else { return Err(fail(400, "Choose a photo or a document")) };
    if file.data.len() > MAX_ORDER_FILE {
        return Err(fail(413, "A photo or document can be up to 25 MB"));
    }
    let name = clean_file_name(&file.name);
    let Some((mime, ext)) = kind_of(&name, &file.data) else {
        return Err(fail(400, "Add a photo (JPEG, PNG, WebP), a PDF, or a Word, Excel, PowerPoint or text file"));
    };
    // The small copy lists show belongs to a photo alone.
    let thumb = form.file("thumb").filter(|t| mime.starts_with("image/") && t.data.len() <= MAX_THUMB_BYTES).and_then(|t| sniff_image(&t.data).map(|(k, e)| (t, k, e)));
    let (at, tid) = (now(), c.tenant().to_string());
    let mut img = Image { id: new_id(), tenant_id: tid.clone(), used_for: "orders".into(), name: name.clone(), mime: mime.into(), size: file.data.len() as i64, created_at: at, created_by: c.actor().id.clone(), ..Default::default() };
    // Asked before the file is written; the change below asks again, as another may be added meanwhile.
    if get_record(&a, &tid, "orders", c.param("id")).await?.files.len() >= MAX_FILES {
        return Err(full().into());
    }
    room_for(&a, &tid, img.size).await?;
    img.path = upload_rel(&tid, "orders", &img.id, ext, at.chrono());
    let mut stored = write_file(&upload_path(&a, &img.path), &file.data).await;
    if let (Ok(()), Some((t, kind, end))) = (&stored, thumb) {
        img.thumb = upload_rel(&tid, "orders", &format!("{}.thumb", img.id), end, at.chrono());
        img.thumb_type = kind.into();
        stored = write_file(&upload_path(&a, &img.thumb), &t.data).await;
    }
    if let Err(e) = stored {
        forget(&a, &img).await;
        tracing::warn!("request {} storing an order's file failed: {e}", c.req_id);
        return Err(fail(500, "The file could not be stored"));
    }
    let kept = OrderFile { id: img.id.clone(), name, mime: mime.into(), size: img.size, by: c.actor().name.clone(), at };
    let (ar, cr, ir, kr) = (&a, &c, &img, &kept);
    let saved = audit::tx(&a, || async move {
        let before = get_record(ar, cr.tenant(), "orders", cr.param("id")).await?;
        let mut mine = live_scope(cr.tenant());
        mine.insert("_id", &before.id);
        mine.insert("files.19", doc! {"$exists": false});
        // Only the list of files changes, so an edit of the order saved at the same moment loses nothing.
        let res = col(ar, "orders").update_one(mine, doc! {"$push": {"files": crate::m::to_bson(kr)}, "$set": {"u_at": now().bson()}}).await?;
        if res.modified != 1 {
            return Err(full());
        }
        ar.files.collection("images").insert_one(crate::m::to_doc(ir)).await?;
        changed(ar, cr, "added a file to orders", &kr.name, before).await
    })
    .await;
    match saved {
        Ok(after) => ok(201, if mime.starts_with("image/") { "Photo added" } else { "Document added" }, &named(&a, after).await),
        Err(e) => {
            forget(&a, &img).await;
            Err(e.into())
        }
    }
}

fn full() -> E {
    biz(format!("An order holds up to {MAX_FILES} photos and documents; remove one first"))
}

/// changed logs what became of an order's files and answers with the order as it is now.
async fn changed(a: &A, c: &Ctx, action: &str, name: &str, before: Record) -> Result<Record, E> {
    let after = get_record(a, c.tenant(), "orders", &before.id).await?;
    ch(a, c, action, "orders", &after.id, &format!("{} · {name}", after.code), Some(&before), Some(&after)).await?;
    Ok(after)
}

/// get_order_file: GET /api/records/orders/:id/files/:fid (?inline=1 to open it in the browser, ?size=thumb for a photo's
/// small copy) sends a file of the order. Only a photo, a PDF or a plain text opens in the browser; the rest downloads.
pub async fn get_order_file(a: A, c: Ctx) -> Res {
    only_orders(&c)?;
    let missing = || fail(404, "This file is no longer on the order");
    let order = get_record(&a, c.tenant(), "orders", c.param("id")).await?;
    let Some(f) = order.files.iter().find(|f| f.id == c.param("fid")) else { return Err(missing()) };
    let img: Option<Image> = a.files.collection("images").find_one_as(doc! {"_id": &f.id, "tid": c.tenant(), "use": "orders"}, FindOpts::new()).await.map_err(E::from)?;
    let Some(img) = img.filter(|i| valid_upload(c.tenant(), &i.path)) else { return Err(missing()) };
    if c.query("size") == "thumb" && !img.thumb.is_empty() {
        return super::files::send_image(&a, &c, &img).await;
    }
    let opens = opens_here(&img.mime);
    let plain: String = f.name.chars().map(|ch| if (ch.is_ascii_graphic() && ch != '"' && ch != '\\') || ch == ' ' { ch } else { '_' }).collect();
    let shown = if opens && c.query("inline") == "1" { "inline" } else { "attachment" };
    let headers = [
        (header::CACHE_CONTROL, "private, no-cache".to_string()),
        (header::CONTENT_DISPOSITION, format!("{shown}; filename=\"{plain}\"; filename*=UTF-8''{}", urlencoding::encode(&f.name))),
    ];
    let kind = if opens { img.mime.as_str() } else { "application/octet-stream" };
    serve_content(&c, &upload_path(&a, &img.path), kind, Some(img.created_at), &headers).await.map_err(|_| fail(404, "The file is missing from storage; restore it from a backup"))
}

/// remove_order_file: DELETE /api/records/orders/:id/files/:fid takes a file off the order and off the server.
pub async fn remove_order_file(a: A, c: Ctx) -> Res {
    only_orders(&c)?;
    require_write(&c, "orders")?;
    let (ar, cr) = (&a, &c);
    let (after, img) = audit::tx(&a, || async move {
        let before = get_record(ar, cr.tenant(), "orders", cr.param("id")).await?;
        let Some(f) = before.files.iter().find(|f| f.id == cr.param("fid")).cloned() else { return Err(biz("This file was already removed")) };
        let mut mine = live_scope(cr.tenant());
        mine.insert("_id", &before.id);
        col(ar, "orders").update_one(mine, doc! {"$pull": {"files": {"id": &f.id}}, "$set": {"u_at": now().bson()}}).await?;
        let images = ar.files.collection("images");
        let held = doc! {"_id": &f.id, "tid": cr.tenant(), "use": "orders"};
        let img: Option<Image> = images.find_one_as(held.clone(), FindOpts::new()).await?;
        images.delete_one(held).await?;
        Ok((changed(ar, cr, "removed a file from orders", &f.name, before).await?, img))
    })
    .await?;
    if let Some(img) = img {
        forget(&a, &img).await;
    }
    ok(200, "Removed from the order", &named(&a, after).await)
}
