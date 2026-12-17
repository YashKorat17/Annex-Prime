//! CAD designs and the Wax Department (v1.73). The CAD page keeps a company's jewellery designs: the CAD file, pictures,
//! the category and the diamonds it takes by shape, size and pieces. The Wax page shows the same designs to the people
//! who print them in wax, the new ones (not downloaded yet) apart from the ones already taken: downloading a design's
//! file there marks it, with who took it and when. Looking at a file from the CAD page marks nothing, and a design
//! whose file is replaced is new again.
//!
//! Files are kept under UPLOAD_DIR beside the company's other uploads and go out only as downloads. Every upload,
//! change, download and delete is in the activity log.

use std::path::Path;

use axum::http::header;
use axum::response::Response;
use bson::{doc, Document};
use serde::Deserialize;
use serde_json::json;

use super::files::{serve_content, upload_path};
use super::records::valid_images;
use super::util::{new_id, now, short_text, title_words};
use super::web::{biz, done, fail, ok, reply, Ctx, DiskFile, Form, Res, E};
use super::{audit, live, A};
use crate::db::FindOpts;
use crate::m::{to_doc, Time};
use crate::model;

/// The largest CAD file, and the file types a design may be (a set of files goes up as one archive).
pub const MAX_CAD: u64 = 200 << 20;
const CAD_TYPES: [&str; 23] =
    ["3dm", "stl", "obj", "step", "stp", "igs", "iges", "3mf", "ply", "fbx", "3ds", "jcd", "zpr", "ztl", "slc", "cli", "dwg", "dxf", "blend", "zip", "rar", "7z", "pdf"];
/// Designs a page of either list.
const PAGE: i64 = 60;

model! {
    /// CadStone is one row of a design's stones: so many pieces of a shape at a size (carat_milli: all of them together,
    /// in thousandths of a carat).
    pub struct CadStone {
        shape: String => "shape" o, "shape";
        size: String => "size" o, "size";
        pieces: i64 => "pcs" o, "pieces";
        carat_milli: i64 => "ct_m" o, "caratMilli";
    }
}

model! {
    /// CadFile is a design's file: its name as uploaded and where it is kept.
    pub struct CadFile {
        name: String => "name" o, "name";
        path: String => "path" o, "-";
        size: i64 => "size" o, "size";
        sha256: String => "sha" o, "-";
        at: Time => "at" o, "at";
    }
}

model! {
    /// Cad is one design. status is new until the Wax Department downloads its file, then done.
    pub struct Cad {
        id: String => "_id" o, "id";
        tenant_id: String => "tid" o, "-";
        code: String => "code" o, "code";
        name: String => "name" o, "name";
        category: String => "cat" o, "category";
        notes: String => "notes" o, "notes";
        /// The finished piece's weight, when it is known (milligrams).
        weight_mg: i64 => "wt" o, "weightMg";
        stones: Vec<CadStone> => "stones" o, "stones";
        images: Vec<String> => "imgs" o, "images";
        file: Option<CadFile> => "file" o, "file";
        status: String => "status" o, "status";
        by: String => "by" o, "by";
        created_at: Time => "c_at" o, "createdAt";
        updated_at: Time => "u_at" o, "updatedAt";
        downloaded_at: Option<Time> => "dl_at" o, "downloadedAt" o;
        downloaded_by: String => "dl_by" o, "downloadedBy" o;
        is_delete: bool => "is_delete" o, "-";
    }
}

/// CadIn is what a person fills in of a design.
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct CadIn {
    name: String,
    category: String,
    notes: String,
    weight_mg: i64,
    stones: Vec<CadStone>,
    images: Vec<String>,
}

/// fill puts what was typed on a design, tidied and checked.
async fn fill(a: &A, d: &mut Cad, i: CadIn) -> Result<(), E> {
    d.name = title_words(&i.name);
    d.category = title_words(&i.category);
    d.notes = i.notes.trim().to_string();
    if !(2..=120).contains(&d.name.chars().count()) {
        return Err(biz("Name the design in 2 to 120 characters"));
    }
    if d.category.chars().count() > 60 || d.notes.chars().count() > 4000 {
        return Err(biz("Keep the category to 60 characters and the description to 4,000"));
    }
    if !(0..=crate::commodities::metals::MAX_WEIGHT).contains(&i.weight_mg) {
        return Err(biz("The weight is outside the supported range"));
    }
    d.weight_mg = i.weight_mg;
    d.stones = Vec::new();
    for s in i.stones {
        let row = CadStone { shape: title_words(&s.shape), size: short_text(s.size.trim(), 40), ..s };
        if row.shape.is_empty() && row.size.is_empty() && row.pieces == 0 && row.carat_milli == 0 {
            continue;
        }
        if row.size.is_empty() || !(1..=100_000).contains(&row.pieces) || !(0..=10_000_000).contains(&row.carat_milli) || row.shape.chars().count() > 40 {
            return Err(biz("Each stone row needs its size and how many pieces"));
        }
        d.stones.push(row);
    }
    if d.stones.len() > 100 || i.images.len() > 12 {
        return Err(biz("A design holds up to 100 stone rows and 12 pictures"));
    }
    valid_images(a, &d.tenant_id, &i.images).await?;
    d.images = i.images;
    Ok(())
}

/// find_cad is a live design of the company.
async fn find_cad(a: &A, c: &Ctx) -> Result<Cad, Response> {
    let found = a.db.collection("cads").find_one_as::<Cad>(doc! {"_id": c.param("id"), "tid": c.tenant(), "is_delete": {"$ne": true}}, FindOpts::new()).await?;
    found.ok_or_else(|| fail(404, "This design was not found"))
}

/// keep moves an uploaded file to its place among the company's uploads.
async fn keep(a: &A, tid: &str, f: &DiskFile) -> Result<CadFile, Response> {
    let ext = f.name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    if !CAD_TYPES.contains(&ext.as_str()) || f.size == 0 {
        let _ = tokio::fs::remove_file(&f.path).await;
        return Err(fail(400, "Upload a CAD file (3DM, STL, OBJ, STEP, IGES, 3MF, DXF…) or a ZIP of them"));
    }
    let t = now();
    let rel = crate::ops::upload_rel(tid, "cad", &new_id(), &format!(".{ext}"), t.chrono());
    let to = upload_path(a, &rel);
    let moved = async {
        tokio::fs::create_dir_all(to.parent().unwrap_or(Path::new("."))).await?;
        tokio::fs::rename(&f.path, &to).await
    }
    .await;
    if let Err(e) = moved {
        tracing::warn!("cad: keeping an uploaded file failed: {e}");
        let _ = tokio::fs::remove_file(&f.path).await;
        return Err(fail(500, "The file could not be saved; try again"));
    }
    // The name as uploaded, without any folder a browser put in front of it.
    let name = f.name.rsplit(['/', '\\']).next().unwrap_or("design");
    Ok(CadFile { name: short_text(name, 160), path: rel, size: f.size as i64, sha256: f.sha256.clone(), at: t })
}

/// drop_file removes a design's file from the disk.
async fn drop_file(a: &A, d: &Cad) {
    if let Some(f) = d.file.as_ref().filter(|f| crate::ops::valid_upload(&d.tenant_id, &f.path)) {
        let _ = tokio::fs::remove_file(upload_path(a, &f.path)).await;
    }
}

/// uploaded reads the request's form: its fields, and the file it carries (written beside the company's uploads).
async fn uploaded(a: &A, c: &mut Ctx) -> Result<(Form, DiskFile), Response> {
    let dir = upload_path(a, &format!("{}/cad", c.tenant()));
    let (form, file) = match c.form_to_disk("file", &dir, MAX_CAD).await {
        Ok(x) => x,
        Err(r) if r.status() == 413 => return Err(fail(413, "A CAD file can be up to 200 MB")),
        Err(r) => return Err(r),
    };
    let Some(file) = file else { return Err(fail(400, "Choose the CAD file")) };
    Ok((form, file))
}

/// save writes a design with its line in the activity log.
async fn save(a: &A, c: &Ctx, action: &str, before: Option<&Cad>, d: &Cad) -> Result<(), E> {
    audit::tx(a, || async move {
        a.db.collection("cads").replace_one(doc! {"_id": &d.id, "tid": c.tenant()}, to_doc(d), true).await?;
        audit::change(a, c, action, "cads", &d.id, &format!("{} · {}", d.code, d.name), before.map(audit::snap).as_ref(), Some(&audit::snap(d))).await
    })
    .await?;
    Ok(())
}

/// list is a page of designs, newest first: ?q= in their code, name or category, after= the createdAt of the last one
/// shown. status: new or done, for the Wax page.
async fn list(a: &A, c: &Ctx, status: Option<&str>) -> Res {
    let mut filter: Document = doc! {"tid": c.tenant()};
    if let Some(s) = status {
        filter.insert("status", s);
    }
    if let Ok(after) = chrono::DateTime::parse_from_rfc3339(c.query("after")) {
        filter.insert("c_at", doc! {"$lt": bson::DateTime::from_millis(after.timestamp_millis())});
    }
    filter.insert("is_delete", doc! {"$ne": true});
    let q = short_text(c.query("q").trim(), 60);
    if !q.is_empty() {
        let like = doc! {"$regex": regex::escape(&q), "$options": "i"};
        filter.insert("$or", vec![doc! {"name": like.clone()}, doc! {"code": like.clone()}, doc! {"cat": like}]);
    }
    let rows: Vec<Cad> = a.db.collection("cads").find_as(filter, FindOpts::new().sort(doc! {"c_at": -1}).limit(PAGE + 1)).await?;
    let more = rows.len() as i64 > PAGE;
    let rows = &rows[..rows.len().min(PAGE as usize)];
    // How many wait for the Wax Department, for the tab's badge.
    let waiting = if status.is_some() && c.query("after").is_empty() {
        a.db.collection("cads").count(doc! {"tid": c.tenant(), "status": "new", "is_delete": {"$ne": true}}).await?
    } else {
        0
    };
    reply(200, &json!({"message": format!("{} designs", rows.len()), "data": rows.iter().map(crate::m::json).collect::<Vec<_>>(), "more": more, "waiting": waiting}))
}

/// send answers a design's file as a download, by the name it was uploaded with.
async fn send(a: &A, c: &Ctx, d: &Cad) -> Res {
    let gone = || fail(404, "This design's file is no longer on the server; upload it again");
    let Some(f) = d.file.as_ref().filter(|f| crate::ops::valid_upload(c.tenant(), &f.path)) else { return Err(gone()) };
    let plain: String = f.name.chars().map(|ch| if (ch.is_ascii_graphic() && ch != '"' && ch != '\\') || ch == ' ' { ch } else { '_' }).collect();
    let headers = [
        (header::CACHE_CONTROL, "private, no-store".to_string()),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
        (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{plain}\"; filename*=UTF-8''{}", urlencoding::encode(&f.name))),
    ];
    serve_content(c, &upload_path(a, &f.path), "application/octet-stream", Some(f.at), &headers).await.map_err(|_| gone())
}

/// whole: a download that starts at the beginning, so a paused one carried on is not logged or marked again.
fn whole(c: &Ctx) -> bool {
    let range = c.header("range");
    range.is_empty() || range.starts_with("bytes=0-")
}

/// file_line names a design and its file in the activity log.
fn file_line(d: &Cad) -> String {
    format!("{} · {} · {}", d.code, d.name, d.file.as_ref().map(|f| f.name.as_str()).unwrap_or(""))
}

// ----- the CAD page -----

/// list_cad: GET /api/cad?q=&after= is every design, newest first.
pub async fn list_cad(a: A, c: Ctx) -> Res {
    list(&a, &c, None).await
}

/// add_cad: POST /api/cad, a form with the design's details (data, as JSON) and its CAD file.
pub async fn add_cad(a: A, mut c: Ctx) -> Res {
    let (form, file) = uploaded(&a, &mut c).await?;
    let t = now();
    let id = new_id();
    let mut d = Cad { code: format!("CAD-{}", id[..8].to_uppercase()), id, tenant_id: c.tenant().to_string(), status: "new".into(), by: c.actor().name.clone(), created_at: t, updated_at: t, ..Default::default() };
    let read = match crate::db::mode::with_json(|| serde_json::from_str::<CadIn>(form.value("data"))) {
        Ok(i) => fill(&a, &mut d, i).await,
        Err(_) => Err(biz("The design's details could not be read")),
    };
    if let Err(e) = read {
        let _ = tokio::fs::remove_file(&file.path).await;
        return Err(e.into());
    }
    d.file = Some(keep(&a, c.tenant(), &file).await?);
    if let Err(e) = save(&a, &c, "uploaded CAD design", None, &d).await {
        drop_file(&a, &d).await;
        return Err(e.into());
    }
    ok(201, &format!("{} uploaded", d.name), &d)
}

/// edit_cad: PATCH /api/cad/:id changes a design's details; its file stays.
pub async fn edit_cad(a: A, c: Ctx) -> Res {
    let before = find_cad(&a, &c).await?;
    let mut d = before.clone();
    fill(&a, &mut d, c.bind("Invalid design")?).await?;
    d.updated_at = now();
    save(&a, &c, "updated CAD design", Some(&before), &d).await?;
    ok(200, &format!("{} saved", d.name), &d)
}

/// fresh puts a design among the new ones, as if its file was never taken.
fn fresh(d: &mut Cad) {
    (d.status, d.downloaded_at, d.downloaded_by, d.updated_at) = ("new".into(), None, String::new(), now());
}

/// replace_file: PUT /api/cad/:id/file, a form with a corrected CAD file. The design is new again for the Wax
/// Department, who may have taken the old one.
pub async fn replace_file(a: A, mut c: Ctx) -> Res {
    let before = find_cad(&a, &c).await?;
    let (_, file) = uploaded(&a, &mut c).await?;
    let mut d = before.clone();
    d.file = Some(keep(&a, c.tenant(), &file).await?);
    fresh(&mut d);
    if let Err(e) = save(&a, &c, "replaced CAD file", Some(&before), &d).await {
        drop_file(&a, &d).await;
        return Err(e.into());
    }
    drop_file(&a, &before).await;
    ok(200, &format!("{} has its new file", d.name), &d)
}

/// delete_cad: DELETE /api/cad/:id takes a design off both pages and its file off the disk; its details stay in the
/// activity log.
pub async fn delete_cad(a: A, c: Ctx) -> Res {
    let before = find_cad(&a, &c).await?;
    let mut d = before.clone();
    (d.is_delete, d.updated_at) = (true, now());
    save(&a, &c, "deleted CAD design", Some(&before), &d).await?;
    drop_file(&a, &before).await;
    done(200, &format!("{} deleted", d.name))
}

/// cad_file: GET /api/cad/:id/file downloads a design's file from the CAD page, which marks nothing.
pub async fn cad_file(a: A, c: Ctx) -> Res {
    let d = find_cad(&a, &c).await?;
    let r = send(&a, &c, &d).await?;
    if whole(&c) {
        audit::change(&a, &c, "downloaded CAD file", "cads", &d.id, &file_line(&d), None, None).await?;
    }
    Ok(r)
}

// ----- the Wax Department -----

/// list_wax: GET /api/wax?status=new|done&q=&after= is the designs to print in wax: the new ones, or those taken.
pub async fn list_wax(a: A, c: Ctx) -> Res {
    list(&a, &c, Some(if c.query("status") == "done" { "done" } else { "new" })).await
}

/// wax_file: GET /api/wax/:id/file downloads a design's file for the Wax Department and marks the design taken.
pub async fn wax_file(a: A, c: Ctx) -> Res {
    let d = find_cad(&a, &c).await?;
    let r = send(&a, &c, &d).await?;
    if whole(&c) {
        let (ar, cr, dr) = (&a, &c, &d);
        audit::tx(&a, || async move {
            let mark = doc! {"status": "done", "dl_at": now().bson(), "dl_by": &cr.actor().name};
            ar.db.collection("cads").update_one(doc! {"_id": &dr.id, "tid": cr.tenant()}, doc! {"$set": mark}).await?;
            audit::change(ar, cr, "downloaded CAD file for wax", "cads", &dr.id, &file_line(dr), None, None).await
        })
        .await?;
        // A download is a GET, which announces nothing by itself: the open pages move the design to Downloaded.
        live::changed(&a, c.tenant(), "cad", "");
    }
    Ok(r)
}

/// wax_again: POST /api/wax/:id/new puts a taken design back among the new ones (a wax that failed).
pub async fn wax_again(a: A, c: Ctx) -> Res {
    let before = find_cad(&a, &c).await?;
    let mut d = before.clone();
    fresh(&mut d);
    save(&a, &c, "put CAD design back to new", Some(&before), &d).await?;
    done(200, &format!("{} is among the new designs again", d.name))
}
