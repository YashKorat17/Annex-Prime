//! Files under UPLOAD_DIR: storing an upload whole (never a half-written file served), serving one
//! (its type, Last-Modified, If-Modified-Since and one byte range), and the product photos,
//! signatures and logos the API keeps in images.

use std::path::{Path, PathBuf};

use axum::body::Body;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::Response;
use bson::doc;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio_util::io::ReaderStream;

use super::archive::open_upload;
use super::audit;
use super::guard::require_write;
use super::shelf::{self, Who};
use super::store::col;
use super::util::{new_id, now};
use super::web::{fail, ok, Ctx, Res, E};
use super::A;
use crate::auth::can_read;
use crate::db::FindOpts;
use crate::kv::Op;
use crate::m::Time;
use crate::mdl::Image;
pub use crate::ops::{clean_file_name, upload_rel, valid_upload};

/// Product photos and signatures: the browser shrinks photos before upload, so 5 MB is plenty; the small copy lists
/// show is 512 KB at most.
const MAX_IMAGE_BYTES: usize = 5 << 20;
const MAX_THUMB_BYTES: usize = 512 << 10;

/// upload_path is where a stored upload's relative path is on this computer.
pub fn upload_path(a: &A, rel: &str) -> PathBuf {
    crate::ops::upload_path(&a.cfg, rel)
}

/// DAY_OF_FILES is how many bytes of pictures and other files one company may add in a day.
const DAY_OF_FILES: i64 = 10 << 30;
/// KEEP_FREE is the room the disk keeps for the database and the backups: uploads stop before they take it.
#[cfg_attr(not(unix), allow(dead_code))]
const KEEP_FREE: u64 = 10 << 30;

pub const NO_ROOM: &str = "The server has no room for more files at the moment; please try again later";

/// disk_full is whether a file of this many bytes would take the room the disk keeps free (KEEP_FREE). Only a Unix server is
/// asked; on a Windows computer used to work on AnnexOne the answer is no.
#[cfg_attr(not(unix), allow(unused_variables))]
pub fn disk_full(dir: &str, bytes: i64) -> bool {
    #[cfg(unix)]
    if let Ok(d) = nix::sys::statvfs::statvfs(Path::new(dir)) {
        #[allow(clippy::unnecessary_cast)] // the widths differ from system to system
        let free = d.blocks_available() as u64 * d.fragment_size() as u64;
        if free < KEEP_FREE.saturating_add(bytes.max(0) as u64) {
            tracing::error!("uploads refused: the disk has only {} MB free", free >> 20);
            return true;
        }
    }
    false
}

/// room_for answers 413 or 507 when a file of this many bytes may not be stored: Storage's own limit counts only its
/// files, and everything else a company uploads shares one disk with every other company's data and the database.
pub async fn room_for(a: &A, tid: &str, bytes: i64) -> Result<(), Response> {
    if disk_full(&a.cfg.upload_dir, bytes) {
        return Err(fail(507, NO_ROOM));
    }
    let key = format!("annexprime:files:{tid}:{}", chrono::Utc::now().format("%Y%m%d"));
    let day = std::time::Duration::from_secs(24 * 3600);
    if a.kv.one(Op::IncrWindow(key.clone(), bytes, day)).await.is_ok_and(|v| v.int() > DAY_OF_FILES) {
        let _ = a.kv.one(Op::IncrWindow(key, -bytes, day)).await;
        return Err(fail(413, "Your business has uploaded 10 GB today, the most in a day; go on tomorrow"));
    }
    Ok(())
}

/// write_file writes into a temporary file beside path and renames it, so no half-written file is ever served.
pub async fn write_file(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    tokio::fs::create_dir_all(dir).await?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = tokio::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o750)).await;
    }
    let tmp = dir.join(format!(".upload-{}", new_id()));
    let res = async {
        tokio::fs::write(&tmp, data).await?;
        tokio::fs::rename(&tmp, path).await
    }
    .await;
    if res.is_err() {
        let _ = tokio::fs::remove_file(&tmp).await;
    }
    res
}

/// sniff_image tells a JPEG, PNG or WebP image by its first bytes, as http.DetectContentType does, with the extension
/// it is stored with.
pub fn sniff_image(data: &[u8]) -> Option<(&'static str, &'static str)> {
    if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(("image/jpeg", ".jpg"))
    } else if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(("image/png", ".png"))
    } else if data.len() >= 14 && &data[..4] == b"RIFF" && &data[8..14] == b"WEBPVP" {
        Some(("image/webp", ".webp"))
    } else {
        None
    }
}

/// http_date writes a time as HTTP headers do: "Mon, 02 Jan 2006 15:04:05 GMT".
fn http_date(t: Time) -> String {
    t.chrono().format("%a, %d %b %Y %H:%M:%S GMT").to_string()
}

/// byte_range reads a single "bytes=a-b", "bytes=a-" or "bytes=-n" range of a file of total bytes.
fn byte_range(v: &str, total: u64) -> Option<(u64, u64)> {
    let spec = v.trim().strip_prefix("bytes=")?;
    if spec.contains(',') || total == 0 {
        return None;
    }
    let (from, to) = spec.split_once('-')?;
    let (from, to) = (from.trim(), to.trim());
    if from.is_empty() {
        let n: u64 = to.parse().ok()?;
        if n == 0 {
            return None;
        }
        return Some((total.saturating_sub(n), total - 1));
    }
    let start: u64 = from.parse().ok()?;
    if start >= total {
        return None;
    }
    let end = if to.is_empty() { total - 1 } else { to.parse::<u64>().ok()?.min(total - 1) };
    (end >= start).then_some((start, end))
}

/// serve_upload answers with a stored upload, by its path under UPLOAD_DIR, as serve_content does with any other file.
pub async fn serve_upload(a: &A, c: &Ctx, rel: &str, kind: &str, modified: Option<Time>, headers: &[(header::HeaderName, String)]) -> Result<Response, std::io::Error> {
    serve_file(c, open_upload(&a.cfg, rel).await?, kind, modified, headers).await
}

/// serve_content answers with a file: its type, Last-Modified and an answer of 304 to
/// If-Modified-Since when modified is known, and one byte range (206) when asked. headers are added as they are.
pub async fn serve_content(c: &Ctx, path: &Path, kind: &str, modified: Option<Time>, headers: &[(header::HeaderName, String)]) -> Result<Response, std::io::Error> {
    serve_file(c, tokio::fs::File::open(path).await?, kind, modified, headers).await
}

async fn serve_file(c: &Ctx, mut f: tokio::fs::File, kind: &str, modified: Option<Time>, headers: &[(header::HeaderName, String)]) -> Result<Response, std::io::Error> {
    let total = f.metadata().await?.len();
    let mut out = Response::new(Body::empty());
    let h = out.headers_mut();
    for (k, v) in headers {
        if let Ok(v) = HeaderValue::from_str(v) {
            h.insert(k.clone(), v);
        }
    }
    if let Ok(v) = HeaderValue::from_str(kind) {
        h.insert(header::CONTENT_TYPE, v);
    }
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    if let Some(m) = modified.filter(|m| !m.is_zero() && m.ms() > 0) {
        if let Ok(v) = HeaderValue::from_str(&http_date(m)) {
            h.insert(header::LAST_MODIFIED, v);
        }
        // HTTP dates count whole seconds.
        let since = chrono::DateTime::parse_from_rfc2822(c.header("If-Modified-Since")).ok();
        if since.is_some_and(|s| m.ms() / 1000 <= s.timestamp()) && c.header("Range").is_empty() {
            *out.status_mut() = StatusCode::NOT_MODIFIED;
            out.headers_mut().remove(header::CONTENT_TYPE);
            return Ok(out);
        }
    }
    let range = c.header("Range");
    if !range.is_empty() {
        match byte_range(range, total) {
            Some((start, end)) => {
                f.seek(std::io::SeekFrom::Start(start)).await?;
                let len = end - start + 1;
                *out.body_mut() = Body::from_stream(ReaderStream::with_capacity(f.take(len), 64 << 10));
                *out.status_mut() = StatusCode::PARTIAL_CONTENT;
                let h = out.headers_mut();
                h.insert(header::CONTENT_LENGTH, HeaderValue::from(len));
                if let Ok(v) = HeaderValue::from_str(&format!("bytes {start}-{end}/{total}")) {
                    h.insert(header::CONTENT_RANGE, v);
                }
                return Ok(out);
            }
            None => {
                *out.status_mut() = StatusCode::RANGE_NOT_SATISFIABLE;
                if let Ok(v) = HeaderValue::from_str(&format!("bytes */{total}")) {
                    out.headers_mut().insert(header::CONTENT_RANGE, v);
                }
                return Ok(out);
            }
        }
    }
    out.headers_mut().insert(header::CONTENT_LENGTH, HeaderValue::from(total));
    *out.body_mut() = Body::from_stream(ReaderStream::with_capacity(f, 64 << 10));
    Ok(out)
}

/// image_use is what an image is for, and the module whose write access uploading one needs (signatures and logos
/// belong to print settings, which administrators change). A picture on a file's details in
/// Storage (cad) is for whoever adds files there, a die's own photo for whoever changes dies, and a photo of a purity sample
/// or of the place's slip for whoever changes invoices.
fn image_use(u: &str) -> Option<&'static str> {
    match u {
        // The banners and pages of a link (brochures.rs) are for whoever may show the products on one.
        "products" | "links" => Some("products"),
        "signatures" | "logos" => Some("team"),
        "cad" => Some("storage"),
        "dies" => Some("dies"),
        "touch" => Some("invoices"),
        _ => None,
    }
}

/// upload_image: POST /images (multipart: use, file and an optional small copy, thumb).
pub async fn upload_image(a: A, c: Ctx) -> Res {
    let form = c.form().await;
    let used_for = if form.fields.iter().any(|(k, _)| k == "use") { form.value("use").to_string() } else { "products".to_string() };
    let Some(module) = image_use(&used_for) else { return Err(fail(400, "Images are for products, links, dies, purity samples, files in Storage, signatures or logos")) };
    let who = Who::new(&c.actor().id, &c.actor().role, c.actor().root);
    if module != "storage" || !shelf::adds(&a.old, c.tenant(), &who).await {
        require_write(&c, module)?;
    }
    let read = |field: &str, limit: usize| form.file(field).filter(|f| !f.data.is_empty() && f.data.len() <= limit).and_then(|f| sniff_image(&f.data).map(|(k, e)| (f, k, e)));
    let Some((file, kind, ext)) = read("file", MAX_IMAGE_BYTES) else { return Err(fail(400, "Upload a JPEG, PNG or WebP image under 5 MB")) };
    // A small copy (thumb) is optional: lists and a shop's front show it, so they load quickly on a phone.
    let thumb = match form.file("thumb") {
        None => None,
        Some(_) => match read("thumb", MAX_THUMB_BYTES) {
            Some(t) => Some(t),
            None => return Err(fail(400, "The small copy must be a JPEG, PNG or WebP under 512 KB")),
        },
    };
    let at = now();
    let mut img = Image {
        id: new_id(),
        tenant_id: c.tenant().to_string(),
        used_for: used_for.clone(),
        name: clean_file_name(&file.name),
        mime: kind.to_string(),
        size: file.data.len() as i64,
        created_at: at,
        created_by: c.actor().id.clone(),
        ..Default::default()
    };
    room_for(&a, &img.tenant_id, img.size).await?;
    img.path = upload_rel(&img.tenant_id, &used_for, &img.id, ext, at.chrono());
    let mut stored = write_file(&upload_path(&a, &img.path), &file.data).await;
    if let (Ok(()), Some((t, tkind, text))) = (&stored, thumb) {
        img.thumb = upload_rel(&img.tenant_id, &used_for, &format!("{}.thumb", img.id), text, at.chrono());
        img.thumb_type = tkind.to_string();
        stored = write_file(&upload_path(&a, &img.thumb), &t.data).await;
    }
    let remove = |img: &Image| {
        let mut paths = vec![upload_path(&a, &img.path)];
        if !img.thumb.is_empty() {
            paths.push(upload_path(&a, &img.thumb));
        }
        async move {
            for p in paths {
                let _ = tokio::fs::remove_file(p).await;
            }
        }
    };
    if let Err(e) = stored {
        remove(&img).await;
        tracing::warn!("request {} storing image failed: {e}", c.req_id);
        return Err(fail(500, "The image could not be stored"));
    }
    let (ar, cr, ir) = (&a, &c, &img);
    let saved = audit::tx(&a, || async move {
        ar.files.collection("images").insert_one(crate::m::to_doc(ir)).await?;
        let detail = format!("{} · {} · {} KB", ir.used_for, ir.mime, ir.size / 1024);
        audit::change(ar, cr, "uploaded image", "images", &ir.id, &detail, None, Some(&audit::snap(ir))).await
    })
    .await;
    if let Err(e) = saved {
        remove(&img).await;
        return Err(E::from(e).into());
    }
    ok(201, "Image uploaded", &img)
}

/// get_image: GET /images/:id (?size=thumb for the small copy). Every image stays inside its company, but for a
/// business's logo, which goes on every bill it gives (a bill received on AES prints with its seller's logo), and the
/// signature an AES acceptance was signed with, which shows to both businesses of that record.
pub async fn get_image(a: A, c: Ctx) -> Res {
    let (id, tid) = (c.param("id"), c.tenant());
    // file- and a design's ID: a CAD design whose own file is the picture, as a die names it.
    if let Some(design) = id.strip_prefix("file-") {
        return super::dies::design_photo(&a, &c, design).await;
    }
    let images = a.files.collection("images");
    let mut img: Option<Image> = images.find_one_as(doc! {"_id": id, "tid": tid}, FindOpts::new()).await.map_err(E::from)?;
    if img.is_none() && a.db.collection("companies").count_limit(doc! {"logo_img": id}, 1).await.is_ok_and(|n| n > 0) {
        img = images.find_one_as(doc! {"_id": id}, FindOpts::new()).await.map_err(E::from)?;
    }
    if img.is_none() {
        for kind in ["invoices", "payments", "orders"] {
            // The signature is the image of one of the record's two businesses: a record that names another company's
            // image opens nothing.
            let rec = col(&a, kind).find_one(doc! {"aes_accept.sign": id, "$or": [{"tid": tid}, {"aes_to": tid}]}, FindOpts::new().projection(doc! {"tid": 1, "aes_to": 1})).await.ok().flatten();
            if let Some(d) = rec {
                let two = [d.get_str("tid").unwrap_or(""), d.get_str("aes_to").unwrap_or("")];
                img = images.find_one_as(doc! {"_id": id, "tid": {"$in": two.to_vec()}}, FindOpts::new()).await.map_err(E::from)?;
                break;
            }
        }
    }
    let Some(img) = img else { return Err(super::web::db_error(&crate::db::DbError::NoDocuments)) };
    // A photo of a purity sample belongs to the invoice it was given from.
    if img.used_for == "touch" && !can_read(&c.actor().role, "invoices") {
        return Err(super::web::db_error(&crate::db::DbError::NoDocuments));
    }
    // A photo kept with an order is for who may read orders; its documents open only from the order itself (orderfiles.rs).
    if img.used_for == "orders" && !(img.mime.starts_with("image/") && can_read(&c.actor().role, "orders")) {
        return Err(super::web::db_error(&crate::db::DbError::NoDocuments));
    }
    // A design's picture is as private as the design: it shows to who may see a file of Storage that carries it, to who
    // sent it up, whose file is not saved yet, and to who opens the dies once somebody put it on one of them (dies.rs).
    if img.used_for == "cad" && img.created_by != c.actor().id {
        let who = Who::new(&c.actor().id, &c.actor().role, c.actor().root);
        let shelf = super::shelf::shelf_of(&a.old, tid).await.map_err(|_| fail(503, "The image could not be opened; try again in a moment"))?;
        if !shelf.all().any(|x| x.specs.as_ref().is_some_and(|s| s.images.iter().any(|i| i == id)) && shelf.can(x, &who).see) && !(can_read(&c.actor().role, "dies") && super::dies::carries(&a, tid, id).await.map_err(E::from)?) {
            return Err(super::web::db_error(&crate::db::DbError::NoDocuments));
        }
    }
    send_image(&a, &c, &img).await
}

/// send_image answers with an image: its small copy when ?size=thumb asks for it and it has one, else the image itself.
/// Whoever calls it has checked that the image may be seen.
pub async fn send_image(a: &A, c: &Ctx, img: &Image) -> Res {
    let cache = [(header::CACHE_CONTROL, "private, max-age=31536000, immutable".to_string())];
    if c.query("size") == "thumb" && !img.thumb.is_empty() && valid_upload(&img.tenant_id, &img.thumb) {
        // A small copy that went missing: the whole image in its place.
        if let Ok(r) = serve_upload(a, c, &img.thumb, &img.thumb_type, Some(img.created_at), &cache).await {
            return Ok(r);
        }
    }
    let missing = || fail(404, "The image is missing from storage; restore it from a backup");
    if img.path.is_empty() {
        return Err(missing());
    }
    serve_upload(a, c, &img.path, &img.mime, Some(img.created_at), &cache).await.map_err(|_| missing())
}
