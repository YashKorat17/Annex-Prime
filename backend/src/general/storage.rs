//! Storage: a company's files and folders, up to 2 GB a file, with their details, who may see and take each, and links
//! that share them. What it holds is kept in RAM (shelf.rs), which also answers what a person may do with an item.
//!
//! CAD designs live here since v1.74 (they had pages of their own): a file may carry specs (its code, category, weight,
//! size X, Y and Z, stones, description and pictures), and is new until somebody who adds no files, the Wax Department
//! say, takes it. The app makes a design's PDF sheet from its pictures and specs.
//!
//! A large file goes up in parts of 8 MB, several at once and in any order, each written to its place in the file as it
//! arrives; one that failed is sent again alone.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::SeekFrom;
use std::pin::Pin;
use std::sync::{Arc, LazyLock};
use std::task::{Context, Poll};
use std::time::Duration;

use axum::body::Body;
use axum::extract::{Multipart, Path, Query, State};
use axum::http::header::{ACCEPT_RANGES, CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, ETAG, IF_NONE_MATCH, IF_RANGE, RANGE};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use bson::{doc, Bson, DateTime as BsonDateTime, Document};
use chrono::{DateTime, Utc};
use dashmap::{DashMap, DashSet};
use futures::{Stream, StreamExt};
use rustc_hash::FxBuildHasher;
use serde::Deserialize;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt, BufWriter};
use tokio_util::io::ReaderStream;

use super::shelf::{self, grants_doc, int_of, shelf_of, Can, Grant, Level, Shelf, Specs, Stone, StorageItem, Who};
use super::A;
use crate::auth::{
    access_for, authenticate_actor, enforce_csrf, enforce_plan, enforce_public_rate_limit,
    enforce_rate_limit_named, load_company, storage_owner, tab_header, AuthedActor,
};
use crate::db::FindOpts;
use crate::docdb::{encode_datetime_key, encode_str_key};
use crate::general::handlers::AppState;
use crate::ops::{
    bson_now_ms, clean_file_name, clean_storage_name, file_ext, new_token, new_uuid, ok_val,
    set_opt_str, spawn_audit, title_words, upload_path, upload_rel, valid_upload, AppErr,
};

const DEFAULT_STORAGE_MB: i64 = 200;
const MAX_STORAGE_ITEMS: usize = 10_000;
const MAX_SINGLE_UPLOAD: u64 = 250 << 20;
const MAX_UPLOAD_SIZE: u64 = 2 << 30;
/// A part of a file sent in parts.
const UPLOAD_CHUNK: u64 = 8 << 20;
const MAX_OPEN_UPLOADS: usize = 30;
const MAX_THUMB_BYTES: usize = 512 << 10;
const UPLOAD_LIFE_SECS: i64 = 24 * 3600;
/// What is read from the disk at a time for a file going out, and gathered before a part coming in is written.
const DISK_BUF: usize = 512 << 10;
/// People named on one item at most.
const MAX_PEOPLE: usize = 200;

static TRANSCODING: LazyLock<DashSet<String, FxBuildHasher>> = LazyLock::new(|| DashSet::with_hasher(FxBuildHasher));
/// One video is made smaller at a time: ffmpeg on every core made the whole app wait.
static ONE_VIDEO: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

const NOT_HERE: &str = "Item not found";
const TAKEN: &str = "You have downloaded this file once already. Ask the owner to let you take it again.";
const ONCE_INLINE: &str = "This file is yours to download once; it does not open here first";

fn storage_mime(name: &str, raw: &str) -> String {
    let r = raw.trim();
    if !r.is_empty() && r != "application/octet-stream" {
        return r.to_string();
    }
    match file_ext(name).as_str() {
        ".mp4" | ".m4v" => "video/mp4",
        ".mov" => "video/quicktime",
        ".webm" => "video/webm",
        ".mkv" => "video/x-matroska",
        ".avi" => "video/x-msvideo",
        ".3gp" => "video/3gpp",
        ".ts" => "video/mp2t",
        ".mp3" => "audio/mpeg",
        ".m4a" => "audio/mp4",
        ".wav" => "audio/wav",
        ".ogg" => "audio/ogg",
        ".jpg" | ".jpeg" => "image/jpeg",
        ".png" => "image/png",
        ".webp" => "image/webp",
        ".pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
    .to_string()
}

#[derive(Deserialize)]
pub struct ListQuery {
    pub parent: Option<String>,
    pub q: Option<String>,
    pub category: Option<String>,
    pub state: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderBody {
    pub parent_id: Option<String>,
    pub name: String,
}

/// StartUploadBody: replace names the file this one takes the place of.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartUploadBody {
    pub name: String,
    pub mime: Option<String>,
    pub parent_id: Option<String>,
    pub size: i64,
    pub replace: Option<String>,
}

#[derive(Deserialize)]
pub struct OffsetQuery {
    pub offset: Option<i64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateBody {
    pub name: Option<String>,
    pub parent_id: Option<String>,
    pub specs: Option<Specs>,
    /// Takes the specs off a file.
    #[serde(default)]
    pub no_specs: bool,
    /// Puts a file among the new ones again, as if nobody took it.
    #[serde(default)]
    pub fresh: bool,
}

#[derive(Deserialize)]
pub struct ShareBody {
    pub enabled: bool,
    #[serde(default)]
    pub once: bool,
}

/// PersonIn names one person on an item. again lets a one-time download be taken another time.
#[derive(Deserialize)]
pub struct PersonIn {
    pub user: String,
    pub level: Level,
    #[serde(default)]
    pub again: bool,
}

#[derive(Deserialize)]
pub struct AccessBody {
    #[serde(default)]
    pub private: bool,
    #[serde(default)]
    pub people: Vec<PersonIn>,
}

/// FileQuery: v is the file's version, put in an address so the browser may keep what it gets.
#[derive(Deserialize)]
pub struct FileQuery {
    pub inline: Option<String>,
    pub quality: Option<String>,
    pub size: Option<String>,
    pub chunk: Option<i64>,
    pub item: Option<String>,
    pub v: Option<String>,
}

/// auth_storage is the person asking, with what their role opens in Storage. A custom role without Storage still gets
/// in: it sees the files its person is named on, and nothing else.
async fn auth_storage(state: &AppState, method: &Method, headers: &HeaderMap, limit_name: &str, limit: i64, window: i64) -> Result<(AuthedActor, Who), Response> {
    let actor = authenticate_actor(headers, &state.db, &state.redis, &state.auth).await?;
    enforce_csrf(method, headers, &actor)?;
    enforce_rate_limit_named(&actor, limit_name, limit, window, &state.redis).await?;
    enforce_plan(&actor, "", &state.db, &state.redis, &state.auth).await?;
    let who = Who::new(&actor.user_id, &actor.role, actor.root);
    Ok((actor, who))
}

/// limit_of is how many bytes a company may keep, -1 for no limit.
async fn limit_of(state: &AppState, tid: &str) -> Result<i64, AppErr> {
    let owner = storage_owner(&state.db, tid).await.map_err(AppErr::Internal)?;
    let mb: i64 = if owner.root || owner.storage_mb < 0 {
        -1
    } else if owner.storage_mb > 0 {
        owner.storage_mb as i64
    } else {
        access_for(&state.db, &state.redis, &state.auth, tid).await.ok().filter(|a| a.storage_mb != 0).map(|a| a.storage_mb as i64).unwrap_or(DEFAULT_STORAGE_MB)
    };
    Ok(if mb < 0 { -1 } else { mb << 20 })
}

/// room refuses what would go past the company's limit.
fn room(used: i64, more: i64, limit: i64) -> Result<(), AppErr> {
    if limit >= 0 && used + more > limit {
        return Err(AppErr::TooLarge(format!("Storage limit reached ({} MB). Delete old files or ask root to increase your storage limit.", limit >> 20)));
    }
    Ok(())
}

fn not_here() -> AppErr {
    AppErr::NotFound(NOT_HERE.into())
}

/// found is an item the person may see, with what they may do with it.
fn found(shelf: &Shelf, who: &Who, id: &str) -> Result<(Arc<StorageItem>, Can), AppErr> {
    let it = shelf.get(id).ok_or_else(not_here)?;
    let can = shelf.can(it, who);
    if can.see {
        Ok((it.clone(), can))
    } else {
        Err(not_here())
    }
}

/// changeable is an item the person may change.
fn changeable(shelf: &Shelf, who: &Who, id: &str) -> Result<Arc<StorageItem>, AppErr> {
    let (it, can) = found(shelf, who, id)?;
    if can.write {
        Ok(it)
    } else {
        Err(AppErr::Forbidden("You may see this, but not change it".into()))
    }
}

/// place checks that a person may add to a folder ("" is Home).
fn place(shelf: &Shelf, who: &Who, parent: &str) -> Result<(), AppErr> {
    let write = if parent.is_empty() {
        who.write || who.boss
    } else {
        let folder = found(shelf, who, parent).ok().filter(|(f, _)| f.kind == "folder");
        folder.ok_or_else(|| AppErr::NotFound("Parent folder not found".into()))?.1.write
    };
    if write {
        Ok(())
    } else {
        Err(AppErr::Forbidden("Your role does not add files here".into()))
    }
}

/// alter changes an item's document, f saying whether it did, and puts it on the shelf. Answers it before and after, or
/// None when it is gone or f left it as it was.
async fn alter(state: &AppState, tid: &str, id: &str, mut f: impl FnMut(&mut Document) -> bool) -> Result<Option<(StorageItem, StorageItem)>, AppErr> {
    let out = state
        .db
        .update_doc_with(&state.db.files_db, "storage_items", id, |old| {
            let mut next = old.clone();
            let ours = old.get_str("tid").ok() == Some(tid) && !old.get_bool("is_delete").unwrap_or(false);
            Ok(if ours && f(&mut next) { Some((next, ())) } else { None })
        })
        .await?;
    let Some((old, new, ())) = out else { return Ok(None) };
    let (old, new) = (StorageItem::from_doc(&old), StorageItem::from_doc(&new));
    let put = new.clone();
    shelf::change(tid, |s| s.put(put)).await;
    Ok(Some((old, new)))
}

/// drop_files removes files of a company from the disk.
async fn drop_files(state: &AppState, tid: &str, paths: impl IntoIterator<Item = &String>) {
    for rel in paths {
        if !rel.is_empty() && valid_upload(tid, rel) {
            let _ = tokio::fs::remove_file(upload_path(&state.cfg, rel)).await;
        }
    }
}

/// GET /api/storage?parent=&q=&category=&state=new|done — a folder, or what is searched for in all of them.
pub async fn list_storage(State(state): State<Arc<AppState>>, headers: HeaderMap, Query(q): Query<ListQuery>) -> Response {
    let (actor, who) = match auth_storage(&state, &Method::GET, &headers, "api", 600, 60).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    match list_storage_inner(&state, &actor.tenant_id, &who, q).await {
        Ok((n, v)) => ok_val(StatusCode::OK, &format!("{n} items"), v),
        Err(e) => e.into_response("list_storage"),
    }
}

async fn list_storage_inner(state: &AppState, tid: &str, who: &Who, q: ListQuery) -> Result<(usize, serde_json::Value), AppErr> {
    let parent = q.parent.unwrap_or_default().trim().to_string();
    let needle = q.q.unwrap_or_default().trim().to_lowercase();
    let category = q.category.unwrap_or_default().trim().to_lowercase();
    let want = q.state.unwrap_or_default();
    let anywhere = !needle.is_empty() || !category.is_empty() || want == "new" || want == "done";
    let (shelf, limit) = tokio::join!(shelf_of(state, tid), limit_of(state, tid));
    let (shelf, limit) = (shelf?, limit?);
    let mut crumbs = Vec::new();
    if !parent.is_empty() {
        let (folder, _) = found(&shelf, who, &parent)?;
        crumbs = shelf.trail(&folder).map(|x| (x, shelf.can(x, who))).take_while(|(_, c)| c.see).map(|(x, c)| x.seen(c, who.boss)).collect();
        crumbs.reverse();
    }
    let mut items = Vec::new();
    // Every category the files the person sees are in, with how many, and how many of them are new.
    let mut categories: BTreeMap<String, (String, usize)> = BTreeMap::new();
    let mut waiting = 0;
    for it in shelf.all() {
        let can = shelf.can(it, who);
        if !can.see {
            continue;
        }
        let spec = it.specs.as_ref();
        if let Some(s) = spec {
            waiting += usize::from(it.downloaded_at.is_none());
            if !s.category.is_empty() {
                categories.entry(s.category.to_lowercase()).or_insert_with(|| (s.category.clone(), 0)).1 += 1;
            }
        }
        let shown = if anywhere {
            let has = |t: &str| t.to_lowercase().contains(&needle);
            (needle.is_empty() || has(&it.name) || spec.is_some_and(|s| has(&s.code) || has(&s.category) || has(&s.notes)))
                && (category.is_empty() || spec.is_some_and(|s| s.category.to_lowercase() == category))
                && match want.as_str() {
                    "new" => spec.is_some() && it.downloaded_at.is_none(),
                    "done" => it.downloaded_at.is_some(),
                    _ => true,
                }
        } else if parent.is_empty() {
            // At Home: what is there, and what the person was given out of a folder they do not see.
            it.parent_id.is_empty() || shelf.get(&it.parent_id).is_none_or(|p| !shelf.can(p, who).see)
        } else {
            it.parent_id == parent
        };
        if shown {
            items.push(it.seen(can, who.boss));
        }
    }
    if want.is_empty() {
        items.sort_by(by_name);
    } else {
        items.sort_by_key(|x| std::cmp::Reverse(if want == "done" { x.downloaded_at } else { Some(x.created_at) }));
    }
    items.truncate(2000);
    Ok((
        items.len(),
        serde_json::json!({
            "items": items,
            "breadcrumbs": crumbs,
            "usedBytes": shelf.bytes,
            "limitBytes": limit,
            "unlimited": limit < 0,
            "categories": categories.into_values().map(|(name, count)| serde_json::json!({ "name": name, "count": count })).collect::<Vec<_>>(),
            "waiting": waiting,
            "canAdd": place(&shelf, who, &parent).is_ok(),
            "canManage": who.boss,
        }),
    ))
}

/// by_name puts folders first, each kind by name.
fn by_name(a: &StorageItem, b: &StorageItem) -> std::cmp::Ordering {
    b.kind.cmp(&a.kind).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
}

/// POST /api/storage/folders
pub async fn create_folder(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<FolderBody>) -> Response {
    let (actor, who) = match auth_storage(&state, &Method::POST, &headers, "api", 600, 60).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    match create_folder_inner(&state, &actor, &who, body, &tab_header(&headers)).await {
        Ok(it) => ok_val(StatusCode::CREATED, "Folder created", it),
        Err(e) => e.into_response("create_folder"),
    }
}

async fn create_folder_inner(state: &AppState, actor: &AuthedActor, who: &Who, body: FolderBody, tab: &str) -> Result<StorageItem, AppErr> {
    let name = clean_storage_name(&body.name);
    if !(1..=120).contains(&name.chars().count()) {
        return Err(AppErr::Bad("Enter a folder name (1–120 characters)".into()));
    }
    let tid = &actor.tenant_id;
    let parent_id = body.parent_id.unwrap_or_default().trim().to_string();
    let shelf = shelf_of(state, tid).await?;
    place(&shelf, who, &parent_id)?;
    if shelf.len() >= MAX_STORAGE_ITEMS {
        return Err(AppErr::Conflict("Storage item limit reached".into()));
    }
    let id = new_uuid();
    let now = bson_now_ms();
    let mut d = doc! {
        "_id": &id, "tid": tid, "type": "folder", "name": &name,
        "c_by": &actor.user_id, "c_by_name": &actor.name, "c_at": now, "u_at": now,
    };
    set_opt_str(&mut d, "parent", &parent_id);
    let it = add_item(state, tid, &d).await?;
    state.redis.publish_changed(tid, "storage", tab, false);
    spawn_audit(&state.db, actor, "created folder", "storage", &it.id, &it.name, "POST", "/api/storage/folders", None::<&StorageItem>, Some(&it));
    Ok(it)
}

/// add_item saves a new item and puts it on the shelf.
async fn add_item(state: &AppState, tid: &str, d: &Document) -> Result<StorageItem, AppErr> {
    let it = StorageItem::from_doc(d);
    state.db.insert_doc(&state.db.files_db, "storage_items", &it.id, d).await?;
    let put = it.clone();
    shelf::change(tid, |s| s.put(put)).await;
    Ok(it)
}

/// Arrived is a file that is whole on the disk, on its way to become an item, or the new file of one (replace).
struct Arrived {
    id: String,
    name: String,
    mime: String,
    size: i64,
    rel: String,
    parent: String,
    replace: String,
    thumb: Option<(Vec<u8>, &'static str)>,
    at: DateTime<Utc>,
}

/// keep_file makes an uploaded file an item, or gives an item its new file. What fails leaves nothing on the disk.
async fn keep_file(state: &Arc<AppState>, actor: &AuthedActor, who: &Who, tab: &str, path: &str, f: Arrived) -> Result<StorageItem, AppErr> {
    let tid = &actor.tenant_id;
    let mut thumb_rel = String::new();
    if let Some((buf, ext)) = f.thumb.as_ref().filter(|_| f.mime.starts_with("image/")) {
        let rel = upload_rel(tid, "storage", &format!("{}.thumb", f.id), ext, f.at);
        let full = upload_path(&state.cfg, &rel);
        if let Some(dir) = full.parent() {
            let _ = tokio::fs::create_dir_all(dir).await;
        }
        if tokio::fs::write(&full, buf).await.is_ok() {
            thumb_rel = rel;
        }
    }
    match save_file(state, actor, who, tab, path, &f, &thumb_rel).await {
        Ok(it) => {
            if f.mime.starts_with("video/") {
                spawn_transcode(state.clone(), it.id.clone(), tid.clone(), f.rel, f.at);
            }
            Ok(it)
        }
        Err(e) => {
            drop_files(state, tid, [&f.rel, &thumb_rel]).await;
            Err(e)
        }
    }
}

async fn save_file(state: &AppState, actor: &AuthedActor, who: &Who, tab: &str, path: &str, f: &Arrived, thumb_rel: &str) -> Result<StorageItem, AppErr> {
    let tid = &actor.tenant_id;
    // Checked again now that the file is here: the folder may have gone, or the space been filled, meanwhile.
    let (shelf, limit) = tokio::join!(shelf_of(state, tid), limit_of(state, tid));
    let (shelf, limit) = (shelf?, limit?);
    let now = bson_now_ms();
    if !f.replace.is_empty() {
        let before = changeable(&shelf, who, &f.replace)?;
        room(shelf.bytes - before.size, f.size, limit)?;
        let out = alter(state, tid, &f.replace, |d| {
            if d.get_str("type").ok() != Some("file") {
                return false;
            }
            // A corrected file is new again for who took the old one, a one-time download too.
            for k in ["thumb", "med", "low", "dl_at", "dl_by"] {
                d.remove(k);
            }
            for g in grants_of(d) {
                g.remove("used");
            }
            d.extend(doc! {"name": &f.name, "mime": &f.mime, "size": f.size, "path": &f.rel, "u_at": now});
            set_opt_str(d, "thumb", thumb_rel);
            true
        })
        .await?;
        let Some((old, new)) = out else { return Err(not_here()) };
        drop_files(state, tid, [&old.path, &old.thumb_path, &old.med_path, &old.low_path]).await;
        state.redis.publish_changed(tid, "storage", tab, false);
        spawn_audit(&state.db, actor, "replaced file", "storage", &new.id, &new.name, "POST", path, Some(&old), Some(&new));
        return Ok(new);
    }
    place(&shelf, who, &f.parent)?;
    room(shelf.bytes, f.size, limit)?;
    if shelf.len() >= MAX_STORAGE_ITEMS {
        return Err(AppErr::Conflict("Storage item limit reached".into()));
    }
    let mut d = doc! {
        "_id": &f.id, "tid": tid, "type": "file", "name": &f.name, "mime": &f.mime, "size": f.size,
        "path": &f.rel, "c_by": &actor.user_id, "c_by_name": &actor.name, "c_at": now, "u_at": now,
    };
    set_opt_str(&mut d, "parent", &f.parent);
    set_opt_str(&mut d, "thumb", thumb_rel);
    let it = add_item(state, tid, &d).await?;
    state.redis.publish_changed(tid, "storage", tab, false);
    spawn_audit(&state.db, actor, "uploaded file", "storage", &it.id, &it.name, "POST", path, None::<&StorageItem>, Some(&it));
    Ok(it)
}

/// grants_of is the people named on an item's document, to change them in place.
fn grants_of(d: &mut Document) -> impl Iterator<Item = &mut Document> {
    d.get_array_mut("acc").ok().into_iter().flatten().filter_map(Bson::as_document_mut)
}

/// read_thumb reads a form's small copy of a picture; one over the limit is left out.
async fn read_thumb(field: &mut axum::extract::multipart::Field<'_>) -> Option<(Vec<u8>, &'static str)> {
    let kind = field.content_type().unwrap_or("").to_string();
    let mut buf = Vec::new();
    while let Ok(Some(ch)) = field.chunk().await {
        if buf.len() + ch.len() > MAX_THUMB_BYTES {
            return None;
        }
        buf.extend_from_slice(&ch);
    }
    let ext = if kind.contains("png") {
        ".png"
    } else if kind.contains("webp") {
        ".webp"
    } else {
        ".jpg"
    };
    (!buf.is_empty()).then_some((buf, ext))
}

/// POST /api/storage/files (multipart form: file, parentId, optional thumb)
pub async fn upload_storage_file(State(state): State<Arc<AppState>>, headers: HeaderMap, mut mp: Multipart) -> Response {
    let (actor, who) = match auth_storage(&state, &Method::POST, &headers, "api", 600, 60).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    match upload_inner(&state, &actor, &who, &headers, &mut mp).await {
        Ok(it) => ok_val(StatusCode::CREATED, "File uploaded", it),
        Err(e) => e.into_response("upload_storage_file"),
    }
}

async fn upload_inner(state: &Arc<AppState>, actor: &AuthedActor, who: &Who, headers: &HeaderMap, mp: &mut Multipart) -> Result<StorageItem, AppErr> {
    let tid = &actor.tenant_id;
    let (shelf, limit) = tokio::join!(shelf_of(state, tid), limit_of(state, tid));
    let (used, limit) = (shelf?.bytes, limit?);
    let too_big = || AppErr::TooLarge("Send large files using chunked upload (up to 2 GB)".into());
    if let Some(cl) = headers.get(CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|s| s.parse::<u64>().ok()) {
        if cl > MAX_SINGLE_UPLOAD + (1 << 20) {
            return Err(too_big());
        }
        // The form itself takes a little beside the file.
        room(used, (cl as i64 - (2 << 20)).max(0), limit)?;
    }
    let mut f = Arrived { id: new_uuid(), name: String::new(), mime: String::new(), size: 0, rel: String::new(), parent: String::new(), replace: String::new(), thumb: None, at: Utc::now() };
    let broken = |_: axum::extract::multipart::MultipartError| AppErr::Bad("The file arrived incomplete; send it again".into());
    let disk = |e: std::io::Error| AppErr::Internal(e.into());
    let read: Result<(), AppErr> = async {
        while let Some(mut field) = mp.next_field().await.map_err(broken)? {
            match field.name().unwrap_or("") {
                "parentId" => f.parent = field.text().await.map_err(broken)?.trim().to_string(),
                "thumb" => f.thumb = read_thumb(&mut field).await,
                "file" if f.rel.is_empty() => {
                    let name = clean_file_name(field.file_name().unwrap_or("file"));
                    f.name = if name.is_empty() { "file".into() } else { name };
                    f.mime = storage_mime(&f.name, field.content_type().unwrap_or(""));
                    f.rel = upload_rel(tid, "storage", &f.id, &file_ext(&f.name), f.at);
                    let dst = upload_path(&state.cfg, &f.rel);
                    if let Some(dir) = dst.parent() {
                        tokio::fs::create_dir_all(dir).await.map_err(disk)?;
                    }
                    let mut out = BufWriter::with_capacity(DISK_BUF, tokio::fs::File::create(&dst).await.map_err(disk)?);
                    while let Some(chunk) = field.chunk().await.map_err(broken)? {
                        f.size += chunk.len() as i64;
                        if f.size as u64 > MAX_SINGLE_UPLOAD {
                            return Err(too_big());
                        }
                        room(used, f.size, limit)?;
                        out.write_all(&chunk).await.map_err(disk)?;
                    }
                    out.flush().await.map_err(disk)?;
                }
                _ => {}
            }
        }
        if f.rel.is_empty() || f.size <= 0 {
            return Err(AppErr::Bad("Choose a non-empty file to upload".into()));
        }
        Ok(())
    }
    .await;
    if let Err(e) = read {
        drop_files(state, tid, [&f.rel]).await;
        return Err(e);
    }
    keep_file(state, actor, who, &tab_header(headers), "/api/storage/files", f).await
}

/// Parts is one file being sent in parts: which of them are on the disk. Its document keeps the same for a server that
/// starts again meanwhile.
struct Parts {
    tid: String,
    uid: String,
    size: u64,
    path: String,
    got: std::sync::Mutex<BTreeSet<u64>>,
}

impl Parts {
    /// missing is where each part not received yet starts.
    fn missing(&self) -> Vec<u64> {
        let got = self.got.lock().unwrap_or_else(|e| e.into_inner());
        (0..self.size.div_ceil(UPLOAD_CHUNK)).filter(|n| !got.contains(n)).map(|n| n * UPLOAD_CHUNK).collect()
    }
}

static OPEN: LazyLock<DashMap<String, Arc<Parts>>> = LazyLock::new(DashMap::new);

fn ended() -> AppErr {
    AppErr::NotFound("This upload has ended; send the file again".into())
}

/// parts_of is an open upload of the person, from RAM or its document.
async fn parts_of(state: &AppState, actor: &AuthedActor, id: &str) -> Result<Arc<Parts>, AppErr> {
    let held = OPEN.get(id).map(|p| p.value().clone());
    let p = match held {
        Some(p) => p,
        None => {
            let Some((d, _)) = state.db.get_doc(&state.db.files_db, "storage_uploads", id).await? else { return Err(ended()) };
            let got = d.get_array("parts").map(|a| a.iter().filter_map(Bson::as_i64).map(|n| n as u64).collect()).unwrap_or_default();
            let p = Parts {
                tid: d.get_str("tid").unwrap_or_default().into(),
                uid: d.get_str("uid").unwrap_or_default().into(),
                size: d.get_i64("size").unwrap_or(0) as u64,
                path: d.get_str("path").unwrap_or_default().into(),
                got: std::sync::Mutex::new(got),
            };
            OPEN.entry(id.to_string()).or_insert_with(|| Arc::new(p)).value().clone()
        }
    };
    if p.tid == actor.tenant_id && p.uid == actor.user_id {
        Ok(p)
    } else {
        Err(ended())
    }
}

/// POST /api/storage/uploads
pub async fn start_upload(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<StartUploadBody>) -> Response {
    let (actor, who) = match auth_storage(&state, &Method::POST, &headers, "storage-upload-new", 600, 3600).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    match start_upload_inner(&state, &actor, &who, body).await {
        Ok(v) => ok_val(StatusCode::CREATED, "Upload started", v),
        Err(e) => e.into_response("start_upload"),
    }
}

async fn start_upload_inner(state: &AppState, actor: &AuthedActor, who: &Who, body: StartUploadBody) -> Result<serde_json::Value, AppErr> {
    if body.size < 1 {
        return Err(AppErr::Bad("Send the file's name and size".into()));
    }
    if body.size as u64 > MAX_UPLOAD_SIZE {
        return Err(AppErr::TooLarge("A single file can be up to 2 GB".into()));
    }
    let tid = &actor.tenant_id;
    let parent_id = body.parent_id.unwrap_or_default().trim().to_string();
    let replace = body.replace.unwrap_or_default().trim().to_string();
    let (shelf, limit, open) = tokio::join!(shelf_of(state, tid), limit_of(state, tid), state.db.find_docs_by_tid(&state.db.files_db, "storage_uploads", tid));
    let shelf = shelf?;
    let freed = if replace.is_empty() {
        place(&shelf, who, &parent_id)?;
        0
    } else {
        changeable(&shelf, who, &replace)?.size
    };
    room(shelf.bytes - freed, body.size, limit?)?;
    if open?.len() >= MAX_OPEN_UPLOADS {
        return Err(AppErr::TooMany("Too many uploads are open; finish or cancel some first".into()));
    }
    let name = Some(clean_file_name(&body.name)).filter(|n| !n.is_empty()).unwrap_or_else(|| "file".into());
    let mime = storage_mime(&name, body.mime.as_deref().unwrap_or(""));
    let id = new_uuid();
    let rel = format!("{tid}/tmp/{id}.part");
    let full = upload_path(&state.cfg, &rel);
    if let Some(dir) = full.parent() {
        tokio::fs::create_dir_all(dir).await.map_err(|e| AppErr::Internal(e.into()))?;
    }
    tokio::fs::OpenOptions::new().create_new(true).write(true).open(&full).await.map_err(|e| AppErr::Internal(e.into()))?;
    let mut d = doc! {
        "_id": &id, "tid": tid, "uid": &actor.user_id, "name": &name, "mime": &mime,
        "size": body.size, "path": &rel, "at": bson_now_ms(),
    };
    set_opt_str(&mut d, "parent", &parent_id);
    set_opt_str(&mut d, "rep", &replace);
    if let Err(e) = state.db.insert_doc(&state.db.files_db, "storage_uploads", &id, &d).await {
        let _ = tokio::fs::remove_file(&full).await;
        return Err(e.into());
    }
    OPEN.insert(id.clone(), Arc::new(Parts { tid: tid.clone(), uid: actor.user_id.clone(), size: body.size as u64, path: rel, got: Default::default() }));
    Ok(serde_json::json!({ "id": id, "chunk": UPLOAD_CHUNK }))
}

/// PUT /api/storage/uploads/:id?offset= — one part, any of them; several may arrive at once.
pub async fn put_upload_chunk(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>, Query(q): Query<OffsetQuery>, body: Body) -> Response {
    let (actor, _) = match auth_storage(&state, &Method::PUT, &headers, "storage-upload-part", 2000, 60).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    match put_part(&state, &actor, &id, q.offset.unwrap_or(-1), body).await {
        Ok(v) => ok_val(StatusCode::OK, "Received", v),
        Err(e) => e.into_response("put_upload_chunk"),
    }
}

async fn put_part(state: &Arc<AppState>, actor: &AuthedActor, id: &str, offset: i64, body: Body) -> Result<serde_json::Value, AppErr> {
    let p = parts_of(state, actor, id).await?;
    let at = u64::try_from(offset).ok().filter(|o| *o < p.size && o % UPLOAD_CHUNK == 0).ok_or_else(|| AppErr::Bad("Invalid offset".into()))?;
    let want = UPLOAD_CHUNK.min(p.size - at);
    let file = tokio::fs::OpenOptions::new().write(true).open(upload_path(&state.cfg, &p.path)).await.map_err(|_| ended())?;
    let mut out = BufWriter::with_capacity(DISK_BUF, file);
    let disk = |e: std::io::Error| AppErr::Internal(e.into());
    let whole = || AppErr::Bad(format!("Send each part whole: {want} bytes from this offset"));
    out.seek(SeekFrom::Start(at)).await.map_err(disk)?;
    let (mut body, mut n) = (body.into_data_stream(), 0u64);
    while let Some(chunk) = body.next().await {
        let chunk = chunk.map_err(|_| AppErr::Bad("The part arrived incomplete; send it again".into()))?;
        n += chunk.len() as u64;
        if n > want {
            return Err(whole());
        }
        out.write_all(&chunk).await.map_err(disk)?;
    }
    if n != want {
        return Err(whole());
    }
    out.flush().await.map_err(disk)?;
    let got: Vec<i64> = {
        let mut got = p.got.lock().unwrap_or_else(|e| e.into_inner());
        got.insert(at / UPLOAD_CHUNK);
        got.iter().map(|n| *n as i64).collect()
    };
    let received = got.iter().map(|n| UPLOAD_CHUNK.min(p.size - *n as u64 * UPLOAD_CHUNK)).sum::<u64>();
    // Written down for a restart without keeping the sender waiting: a part it misses is asked for again at the end.
    let (state, id) = (state.clone(), id.to_string());
    tokio::spawn(async move {
        let _ = state
            .db
            .update_doc_with(&state.db.files_db, "storage_uploads", &id, |old| {
                let mut all: BTreeSet<i64> = got.iter().copied().collect();
                all.extend(old.get_array("parts").ok().into_iter().flatten().filter_map(Bson::as_i64));
                let mut next = old.clone();
                next.insert("parts", all.into_iter().collect::<Vec<i64>>());
                Ok(Some((next, ())))
            })
            .await;
    });
    Ok(serde_json::json!({ "received": received, "size": p.size }))
}

/// POST /api/storage/uploads/:id/finish (accepts optional multipart `thumb` or empty body)
pub async fn finish_upload(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>, req: axum::extract::Request) -> Response {
    let (actor, who) = match auth_storage(&state, &Method::POST, &headers, "api", 600, 60).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    let mut thumb = None;
    if headers.get(CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(|s| s.to_ascii_lowercase().starts_with("multipart/form-data")) {
        use axum::extract::FromRequest;
        if let Ok(mut mp) = Multipart::from_request(req, &()).await {
            while let Ok(Some(mut field)) = mp.next_field().await {
                if field.name() == Some("thumb") {
                    thumb = read_thumb(&mut field).await;
                }
            }
        }
    }
    let missing = match parts_of(&state, &actor, &id).await {
        Ok(p) => p.missing(),
        Err(e) => return e.into_response("finish_upload"),
    };
    // Parts that never arrived are named, so the sender sends those alone.
    if !missing.is_empty() {
        return (StatusCode::CONFLICT, Json(serde_json::json!({ "error": "Upload is incomplete; send the missing parts first", "missing": missing }))).into_response();
    }
    match finish_upload_inner(&state, &actor, &who, &id, &tab_header(&headers), thumb).await {
        Ok(it) => ok_val(StatusCode::CREATED, "File uploaded", it),
        Err(e) => e.into_response("finish_upload"),
    }
}

async fn finish_upload_inner(state: &Arc<AppState>, actor: &AuthedActor, who: &Who, id: &str, tab: &str, thumb: Option<(Vec<u8>, &'static str)>) -> Result<StorageItem, AppErr> {
    let tid = &actor.tenant_id;
    // Whoever takes the document finishes the upload; a second finish finds none.
    OPEN.remove(id);
    let Some(d) = state.db.delete_doc(&state.db.files_db, "storage_uploads", id).await? else { return Err(ended()) };
    let (name, at, item_id) = (d.get_str("name").unwrap_or("file").to_string(), Utc::now(), new_uuid());
    let rel = upload_rel(tid, "storage", &item_id, &file_ext(&name), at);
    let dest = upload_path(&state.cfg, &rel);
    if let Some(dir) = dest.parent() {
        tokio::fs::create_dir_all(dir).await.map_err(|e| AppErr::Internal(e.into()))?;
    }
    let part = d.get_str("path").unwrap_or_default().to_string();
    if let Err(e) = tokio::fs::rename(upload_path(&state.cfg, &part), &dest).await {
        drop_files(state, tid, [&part]).await;
        return Err(AppErr::Internal(e.into()));
    }
    let f = Arrived {
        id: item_id,
        name,
        mime: d.get_str("mime").unwrap_or("application/octet-stream").into(),
        size: d.get_i64("size").unwrap_or(0),
        rel,
        parent: d.get_str("parent").unwrap_or_default().into(),
        replace: d.get_str("rep").unwrap_or_default().into(),
        thumb,
        at,
    };
    keep_file(state, actor, who, tab, &format!("/api/storage/uploads/{id}/finish"), f).await
}

/// DELETE /api/storage/uploads/:id
pub async fn cancel_upload(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let (actor, _) = match auth_storage(&state, &Method::DELETE, &headers, "api", 600, 60).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Ok(p) = parts_of(&state, &actor, &id).await {
        OPEN.remove(&id);
        drop_files(&state, &actor.tenant_id, [&p.path]).await;
        let _ = state.db.delete_doc(&state.db.files_db, "storage_uploads", &id).await;
    }
    ok_val(StatusCode::OK, "Cancelled", serde_json::Value::Null)
}

/// GET /api/storage/:id
pub async fn get_storage_item(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let (actor, who) = match auth_storage(&state, &Method::GET, &headers, "api", 600, 60).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    let one = shelf_of(&state, &actor.tenant_id).await.map_err(AppErr::Internal).and_then(|s| found(&s, &who, &id));
    let (it, can) = match one {
        Ok(x) => x,
        Err(e) => return e.into_response("get_storage_item"),
    };
    if it.kind == "file" && it.mime.starts_with("video/") && it.med_path.is_empty() && it.low_path.is_empty() {
        spawn_transcode(state.clone(), it.id.clone(), actor.tenant_id.clone(), it.path.clone(), it.created_at);
    }
    ok_val(StatusCode::OK, "Item", it.seen(can, who.boss))
}

/// clean_specs tidies and checks a file's details. Its code is given once and stays.
async fn clean_specs(state: &AppState, it: &StorageItem, s: Specs) -> Result<Specs, AppErr> {
    let code = it.specs.as_ref().map(|o| o.code.clone()).filter(|c| !c.is_empty()).unwrap_or_else(|| format!("CAD-{}", it.id.chars().take(8).collect::<String>().to_uppercase()));
    let mut out = Specs { code, category: title_words(&s.category), notes: s.notes.trim().to_string(), weight_mg: s.weight_mg, x_um: s.x_um, y_um: s.y_um, z_um: s.z_um, stones: Vec::new(), images: s.images };
    if out.category.chars().count() > 60 || out.notes.chars().count() > 4000 {
        return Err(AppErr::Biz("Keep the category to 60 characters and the description to 4,000".into()));
    }
    if !(0..=crate::commodities::metals::MAX_WEIGHT).contains(&s.weight_mg) {
        return Err(AppErr::Biz("The weight is outside the supported range".into()));
    }
    // X, Y and Z need not be given (0); one given is up to a metre.
    if [s.x_um, s.y_um, s.z_um].iter().any(|v| !(0..=1_000_000).contains(v)) {
        return Err(AppErr::Biz("Keep X, Y and Z between 0 and 1,000 mm".into()));
    }
    for r in s.stones {
        let row = Stone { shape: title_words(&r.shape), size: r.size.trim().chars().take(40).collect(), ..r };
        if row == Stone::default() {
            continue;
        }
        if row.size.is_empty() || !(1..=100_000).contains(&row.pieces) || !(0..=10_000_000).contains(&row.carat_milli) || row.shape.chars().count() > 40 {
            return Err(AppErr::Biz("Each stone row needs its size and how many pieces".into()));
        }
        out.stones.push(row);
    }
    if out.stones.len() > 100 || out.images.len() > 12 {
        return Err(AppErr::Biz("A file holds up to 100 stone rows and 12 pictures".into()));
    }
    for id in &out.images {
        let found = state.db.get_doc(&state.db.files_db, "images", id).await?;
        if !found.is_some_and(|(d, _)| d.get_str("tid").ok() == Some(it.tenant_id.as_str())) {
            return Err(AppErr::Biz("An image is missing; upload it again".into()));
        }
    }
    Ok(out)
}

/// PATCH /api/storage/:id
pub async fn update_storage_item(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>, Json(body): Json<UpdateBody>) -> Response {
    let (actor, who) = match auth_storage(&state, &Method::PATCH, &headers, "api", 600, 60).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    match update_storage_inner(&state, &actor, &who, &id, body, &tab_header(&headers)).await {
        Ok(it) => ok_val(StatusCode::OK, "Saved", it),
        Err(e) => e.into_response("update_storage_item"),
    }
}

async fn update_storage_inner(state: &AppState, actor: &AuthedActor, who: &Who, id: &str, body: UpdateBody, tab: &str) -> Result<StorageItem, AppErr> {
    let tid = &actor.tenant_id;
    let shelf = shelf_of(state, tid).await?;
    let (it, can) = found(&shelf, who, id)?;
    // Who takes files may put one back among the new ones (a wax that failed); the rest asks for the right to change.
    let only_fresh = body.fresh && body.name.is_none() && body.parent_id.is_none() && body.specs.is_none() && !body.no_specs;
    if !(can.write || (only_fresh && can.load && !can.once)) {
        return Err(AppErr::Forbidden("You may see this, but not change it".into()));
    }
    let name = body.name.as_deref().map(clean_storage_name);
    if name.as_ref().is_some_and(|n| !(1..=200).contains(&n.chars().count())) {
        return Err(AppErr::Bad("Enter a valid name".into()));
    }
    let parent = body.parent_id.as_deref().map(str::trim);
    if let Some(pid) = parent.filter(|p| *p != it.parent_id) {
        if shelf.closed(&it) && !who.boss {
            return Err(AppErr::Forbidden("Only the owner moves a private file".into()));
        }
        place(&shelf, who, pid)?;
        if shelf.get(pid).is_some_and(|f| shelf.trail(f).any(|x| x.id == id)) {
            return Err(AppErr::Bad("Cannot move a folder into itself or a folder inside it".into()));
        }
    }
    let specs = match body.specs {
        Some(_) if it.kind != "file" => return Err(AppErr::Bad("Details are kept on files, not folders".into())),
        Some(s) => Some(clean_specs(state, &it, s).await?.to_doc()),
        None => None,
    };
    let out = alter(state, tid, id, |d| {
        d.insert("u_at", bson_now_ms());
        if let Some(n) = &name {
            d.insert("name", n);
        }
        match parent {
            Some("") => {
                d.remove("parent");
            }
            Some(p) => {
                d.insert("parent", p);
            }
            None => {}
        }
        if let Some(s) = &specs {
            d.insert("spec", s.clone());
        } else if body.no_specs {
            d.remove("spec");
        }
        if body.fresh {
            d.remove("dl_at");
            d.remove("dl_by");
        }
        true
    })
    .await?;
    let Some((old, new)) = out else { return Err(not_here()) };
    state.redis.publish_changed(tid, "storage", tab, false);
    spawn_audit(&state.db, actor, "updated storage item", "storage", id, &new.name, "PATCH", &format!("/api/storage/{id}"), Some(&old), Some(&new));
    Ok(new.seen(can, who.boss))
}

/// PUT /api/storage/:id/access {private, people: [{user, level: see|load|once|edit, again}]} — the owner says who may see
/// and take an item.
pub async fn storage_access(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>, Json(body): Json<AccessBody>) -> Response {
    let (actor, who) = match auth_storage(&state, &Method::PUT, &headers, "api", 600, 60).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    match storage_access_inner(&state, &actor, &who, &id, body, &tab_header(&headers)).await {
        Ok(it) => ok_val(StatusCode::OK, "Access saved", it),
        Err(e) => e.into_response("storage_access"),
    }
}

async fn storage_access_inner(state: &AppState, actor: &AuthedActor, who: &Who, id: &str, body: AccessBody, tab: &str) -> Result<StorageItem, AppErr> {
    if !who.boss {
        return Err(AppErr::Forbidden("Only the owner says who sees a file".into()));
    }
    let tid = &actor.tenant_id;
    let shelf = shelf_of(state, tid).await?;
    let (it, can) = found(&shelf, who, id)?;
    if body.people.len() > MAX_PEOPLE {
        return Err(AppErr::Bad(format!("Name up to {MAX_PEOPLE} people on one item")));
    }
    if it.kind == "folder" && body.people.iter().any(|p| p.level == Level::Once) {
        return Err(AppErr::Bad("A one-time download is given file by file".into()));
    }
    let team = state.db.find_docs_by_tid(&state.db.main_db, "users", tid).await?;
    let mut list: Vec<Grant> = Vec::new();
    for p in body.people {
        if !team.iter().any(|(d, _)| d.get_str("_id").ok() == Some(p.user.as_str())) {
            return Err(AppErr::Bad("Choose people of your team".into()));
        }
        if list.iter().any(|g| g.user == p.user) {
            return Err(AppErr::Bad("Name each person once".into()));
        }
        // A one-time download already taken stays taken unless the owner gives it again.
        let used = it.access.iter().find(|g| g.user == p.user && g.level == Level::Once && p.level == Level::Once && !p.again).and_then(|g| g.used);
        list.push(Grant { user: p.user, level: p.level, used });
    }
    let out = alter(state, tid, id, |d| {
        d.insert("u_at", bson_now_ms());
        d.remove("priv");
        d.remove("acc");
        if body.private {
            d.insert("priv", true);
        }
        if !list.is_empty() {
            d.insert("acc", grants_doc(&list));
        }
        true
    })
    .await?;
    let Some((old, new)) = out else { return Err(not_here()) };
    state.redis.publish_changed(tid, "storage", tab, false);
    spawn_audit(&state.db, actor, "changed who sees a file", "storage", id, &new.name, "PUT", &format!("/api/storage/{id}/access"), Some(&old), Some(&new));
    Ok(new.seen(can, who.boss))
}

/// DELETE /api/storage/:id
pub async fn delete_storage_item(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let (actor, who) = match auth_storage(&state, &Method::DELETE, &headers, "api", 600, 60).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    match delete_storage_inner(&state, &actor, &who, &id, &tab_header(&headers)).await {
        Ok(()) => ok_val(StatusCode::OK, "Deleted", serde_json::Value::Null),
        Err(e) => e.into_response("delete_storage_item"),
    }
}

async fn delete_storage_inner(state: &AppState, actor: &AuthedActor, who: &Who, id: &str, tab: &str) -> Result<(), AppErr> {
    let tid = &actor.tenant_id;
    let shelf = shelf_of(state, tid).await?;
    let root = changeable(&shelf, who, id)?;
    let mut gone = shelf.under(id);
    if gone.iter().any(|x| !shelf.can(x, who).write) {
        return Err(AppErr::Forbidden("This folder holds files you may not change; ask the owner to delete it".into()));
    }
    gone.push(root.clone());
    for part in gone.chunks(50) {
        let mut going = Vec::with_capacity(part.len());
        for x in part {
            going.push(state.db.delete_doc(&state.db.files_db, "storage_items", &x.id));
        }
        for r in futures::future::join_all(going).await {
            r?;
        }
        shelf::change(tid, |s| part.iter().for_each(|x| s.remove(&x.id))).await;
        let paths: Vec<&String> = part.iter().flat_map(|x| [&x.path, &x.thumb_path, &x.med_path, &x.low_path]).collect();
        drop_files(state, tid, paths).await;
    }
    state.redis.publish_changed(tid, "storage", tab, false);
    spawn_audit(&state.db, actor, "deleted storage item", "storage", &root.id, &root.name, "DELETE", &format!("/api/storage/{id}"), Some(root.as_ref()), None::<&StorageItem>);
    Ok(())
}

/// POST /api/storage/:id/share {enabled, once}
pub async fn share_storage_item(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>, Json(body): Json<ShareBody>) -> Response {
    let (actor, who) = match auth_storage(&state, &Method::POST, &headers, "api", 600, 60).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    match share_inner(&state, &actor, &who, &id, body).await {
        Ok(it) => ok_val(StatusCode::OK, if it.share_token.is_empty() { "Sharing turned off" } else { "Share link ready" }, it),
        Err(e) => e.into_response("share_storage"),
    }
}

async fn share_inner(state: &AppState, actor: &AuthedActor, who: &Who, id: &str, body: ShareBody) -> Result<StorageItem, AppErr> {
    let tid = &actor.tenant_id;
    let shelf = shelf_of(state, tid).await?;
    let (it, can) = found(&shelf, who, id)?;
    if !(can.write && can.load) {
        return Err(AppErr::Forbidden("Your role does not share files outside".into()));
    }
    if shelf.closed(&it) && !who.boss {
        return Err(AppErr::Forbidden("Only the owner shares a private file".into()));
    }
    if body.once && it.kind != "file" {
        return Err(AppErr::Bad("A one-time link opens one file, not a folder".into()));
    }
    let out = alter(state, tid, id, |d| {
        d.insert("u_at", bson_now_ms());
        d.remove("share_one");
        if !body.enabled {
            d.remove("share_tok");
            return true;
        }
        if d.get_str("share_tok").unwrap_or("").is_empty() {
            d.insert("share_tok", new_token());
        }
        if body.once {
            d.insert("share_one", true);
        }
        true
    })
    .await?;
    let Some((old, new)) = out else { return Err(not_here()) };
    spawn_audit(&state.db, actor, if body.enabled { "shared file" } else { "stopped sharing file" }, "storage", id, &new.name, "POST", &format!("/api/storage/{id}/share"), Some(&old), Some(&new));
    Ok(new.seen(can, who.boss))
}

/// Want is how a file is asked for: shown in the page or downloaded, which copy of it, and whether the browser may keep
/// what it gets (an address that changes with the file).
struct Want {
    inline: bool,
    quality: String,
    chunk: Option<i64>,
    keep: bool,
}

impl Want {
    fn of(q: FileQuery) -> Want {
        Want { inline: q.inline.as_deref() == Some("1"), quality: q.quality.or(q.size).unwrap_or_default(), chunk: q.chunk, keep: q.v.is_some() }
    }
}

/// small_copy is the smaller copy of a file asked for, when it has one: a picture's, or a video's.
fn small_copy<'a>(it: &'a StorageItem, quality: &str) -> Option<(&'a str, &'static str)> {
    let ok = |p: &str| !p.is_empty() && valid_upload(&it.tenant_id, p);
    match quality {
        "low" | "thumb" if ok(&it.thumb_path) => Some((&it.thumb_path, "image/jpeg")),
        "low" | "thumb" if ok(&it.low_path) => Some((&it.low_path, "video/mp4")),
        "medium" if ok(&it.med_path) => Some((&it.med_path, "video/mp4")),
        _ => None,
    }
}

/// whole: a download that starts at the beginning, so a paused one carried on is not logged or marked again.
fn whole(headers: &HeaderMap) -> bool {
    headers.get(RANGE).and_then(|v| v.to_str().ok()).is_none_or(|r| r.starts_with("bytes=0-"))
}

/// GET /api/storage/:id/file
pub async fn download_storage_file(State(state): State<Arc<AppState>>, method: Method, headers: HeaderMap, Path(id): Path<String>, Query(q): Query<FileQuery>) -> Response {
    let (actor, who) = match auth_storage(&state, &Method::GET, &headers, "api", 1200, 60).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    match download_inner(&state, &method, &headers, &actor, &who, &id, Want::of(q)).await {
        Ok(r) => r,
        Err(e) => e.into_response("download_storage_file"),
    }
}

async fn download_inner(state: &Arc<AppState>, method: &Method, headers: &HeaderMap, actor: &AuthedActor, who: &Who, id: &str, want: Want) -> Result<Response, AppErr> {
    let tid = &actor.tenant_id;
    let shelf = shelf_of(state, tid).await?;
    let (it, can) = found(&shelf, who, id)?;
    let full = small_copy(&it, &want.quality).is_none();
    if full && !can.load {
        return Err(AppErr::Forbidden(if can.once { TAKEN } else { "You may see this file, but not download it" }.into()));
    }
    let once = full && can.once;
    if once && want.inline {
        return Err(AppErr::Forbidden(ONCE_INLINE.into()));
    }
    let taking = full && !want.inline && method != Method::HEAD && (once || whole(headers));
    let mut back: Option<GiveBack> = None;
    if once && taking {
        let at = bson_now_ms();
        // The document decides, not the shelf: two downloads started together find one right.
        let took = alter(state, tid, id, |d| {
            let mut mine = grants_of(d).filter(|g| g.get_str("u").ok() == Some(who.id.as_str()) && g.get_str("lv").ok() == Some("once") && !g.contains_key("used"));
            mine.next().map(|g| g.insert("used", at)).is_some()
        })
        .await?;
        if took.is_none() {
            return Err(AppErr::Forbidden(TAKEN.into()));
        }
        let (state, tid, id, uid) = (state.clone(), tid.clone(), id.to_string(), who.id.clone());
        back = Some(Box::new(move || {
            tokio::spawn(async move {
                let _ = alter(&state, &tid, &id, |d| {
                    let mut mine = grants_of(d).filter(|g| g.get_str("u").ok() == Some(uid.as_str()) && g.get_datetime("used").ok() == Some(&at));
                    mine.next().map(|g| g.remove("used")).is_some()
                })
                .await;
                state.redis.publish_changed(&tid, "storage", "", false);
            });
        }));
    }
    let resp = serve_storage_file(state, headers, &it, &want, back).await;
    if taking && resp.status().is_success() {
        // Taken by somebody who adds no files here: the file leaves the new ones.
        if !can.write && it.downloaded_at.is_none() {
            alter(state, tid, id, |d| {
                d.extend(doc! {"dl_at": bson_now_ms(), "dl_by": &actor.name});
                true
            })
            .await?;
        }
        if once || !can.write {
            state.redis.publish_changed(tid, "storage", "", false);
        }
        spawn_audit(&state.db, actor, "downloaded file", "storage", id, &it.name, "GET", &format!("/api/storage/{id}/file"), None::<&StorageItem>, None::<&StorageItem>);
    }
    Ok(resp)
}

/// shared finds what a share link opens.
async fn shared(state: &AppState, headers: &HeaderMap, token: &str) -> Result<(Arc<Shelf>, Arc<StorageItem>), Response> {
    enforce_public_rate_limit(headers, "public", 600, 60, &state.redis).await?;
    let token = token.trim();
    let gone = || AppErr::NotFound("This shared item was not found or sharing was turned off".into()).into_response("public_storage");
    let Ok(Some((d, _))) = state.db.find_one_unique(&state.db.files_db, "storage_items", "share_tok_1", &encode_str_key(token)).await else { return Err(gone()) };
    let Ok(shelf) = shelf_of(state, d.get_str("tid").unwrap_or_default()).await else { return Err(gone()) };
    let item = shelf.get(d.get_str("_id").unwrap_or_default()).filter(|x| !token.is_empty() && x.share_token == token).cloned();
    item.map(|it| (shelf, it)).ok_or_else(gone)
}

/// outside is an item as a share link's visitor gets it: nothing of who made it, its details or who else sees it.
fn outside(it: &StorageItem) -> StorageItem {
    StorageItem {
        id: it.id.clone(),
        kind: it.kind.clone(),
        name: it.name.clone(),
        mime: it.mime.clone(),
        size: it.size,
        has_thumb: it.has_thumb,
        qualities: it.qualities.clone(),
        share_once: it.share_once,
        created_at: it.created_at,
        updated_at: it.updated_at,
        ..Default::default()
    }
}

/// GET /api/public/storage/:token
pub async fn public_storage(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(token): Path<String>) -> Response {
    let (shelf, item) = match shared(&state, &headers, &token).await {
        Ok(x) => x,
        Err(r) => return r,
    };
    // A private file inside a shared folder stays private.
    let mut children: Vec<StorageItem> = shelf.all().filter(|x| item.kind == "folder" && x.parent_id == item.id && !x.private).map(|x| outside(x)).collect();
    children.sort_by(by_name);
    children.truncate(500);
    let owner = load_company(&state.db, &state.auth, &item.tenant_id).await.map(|c| c.name).unwrap_or_default();
    ok_val(StatusCode::OK, "Shared item", serde_json::json!({ "item": outside(&item), "children": children, "owner": owner }))
}

/// GET /api/public/storage/:token/file
pub async fn public_storage_file(State(state): State<Arc<AppState>>, method: Method, headers: HeaderMap, Path(token): Path<String>, Query(q): Query<FileQuery>) -> Response {
    let (shelf, root) = match shared(&state, &headers, &token).await {
        Ok(x) => x,
        Err(r) => return r,
    };
    let mut target = root.clone();
    if let Some(sub) = q.item.as_deref().map(str::trim).filter(|s| !s.is_empty() && *s != root.id) {
        let Some(ch) = shelf.get(sub).filter(|x| root.kind == "folder" && x.parent_id == root.id && x.kind == "file" && !x.private) else {
            return AppErr::NotFound("File not found".into()).into_response("public_storage_file");
        };
        target = ch.clone();
    }
    let want = Want::of(q);
    let mut back: Option<GiveBack> = None;
    if root.share_once && small_copy(&target, &want.quality).is_none() {
        if want.inline {
            return AppErr::Forbidden(ONCE_INLINE.into()).into_response("public_storage_file");
        }
        if method != Method::HEAD {
            let (tid, id, token) = (root.tenant_id.clone(), root.id.clone(), token.trim().to_string());
            // The link ends as its download starts, and comes back if the file did not go out whole.
            let took = alter(&state, &tid, &id, |d| d.get_str("share_tok").ok() == Some(token.as_str()) && d.remove("share_tok").is_some()).await;
            if !matches!(took, Ok(Some(_))) {
                return AppErr::NotFound("This link was for one download, and it has been used".into()).into_response("public_storage_file");
            }
            let state = state.clone();
            back = Some(Box::new(move || {
                tokio::spawn(async move {
                    let _ = alter(&state, &tid, &id, |d| d.get_bool("share_one").unwrap_or(false) && !d.contains_key("share_tok") && d.insert("share_tok", &token).is_none()).await;
                });
            }));
        }
    }
    serve_storage_file(&state, &headers, &target, &want, back).await
}

fn parse_range(hdr: &str, size: u64) -> Option<(u64, u64, bool)> {
    let spec = hdr.strip_prefix("bytes=")?;
    if spec.is_empty() || spec.contains(',') || size == 0 { return None; }
    let (s_part, e_part) = spec.split_once('-')?;
    let start: u64 = s_part.trim().parse().ok()?;
    if start >= size { return None; }
    let e_str = e_part.trim();
    if e_str.is_empty() {
        return Some((start, size - 1, true));
    }
    let end: u64 = e_str.parse().ok()?;
    if end < start { return None; }
    Some((start, end.min(size - 1), false))
}

/// GiveBack undoes the taking of a one-time download.
type GiveBack = Box<dyn FnOnce() + Send + Sync>;

/// OneGo is a one-time download going out: when it ends before its last byte, the right to it is given back.
struct OneGo<S> {
    inner: S,
    left: u64,
    back: Option<GiveBack>,
}

impl<S, E> Stream for OneGo<S>
where
    S: Stream<Item = Result<bytes::Bytes, E>> + Unpin,
{
    type Item = Result<bytes::Bytes, E>;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let got = Pin::new(&mut self.inner).poll_next(cx);
        if let Poll::Ready(Some(Ok(b))) = &got {
            self.left = self.left.saturating_sub(b.len() as u64);
            if self.left == 0 {
                self.back = None;
            }
        }
        got
    }
}

impl<S> Drop for OneGo<S> {
    fn drop(&mut self) {
        if let Some(back) = self.back.take() {
            back();
        }
    }
}

/// opens_here: what a browser shows in the page. Anything else goes out as a download, so a page or script somebody
/// uploaded never runs as a part of the app.
fn opens_here(kind: &str) -> bool {
    (kind.starts_with("image/") && kind != "image/svg+xml") || kind.starts_with("video/") || kind.starts_with("audio/") || kind == "application/pdf" || kind == "text/plain"
}

async fn serve_storage_file(state: &AppState, headers: &HeaderMap, item: &StorageItem, want: &Want, back: Option<GiveBack>) -> Response {
    let (rel, ctype) = small_copy(item, &want.quality).unwrap_or((&item.path, &item.mime));
    let opened = async {
        if item.kind != "file" || !valid_upload(&item.tenant_id, rel) {
            return Err(std::io::Error::from(std::io::ErrorKind::NotFound));
        }
        let f = tokio::fs::File::open(upload_path(&state.cfg, rel)).await?;
        let meta = f.metadata().await?;
        Ok((f, meta))
    };
    let (mut f, meta) = match opened.await {
        Ok(x) => x,
        Err(_) => {
            if let Some(back) = back {
                back();
            }
            return AppErr::NotFound("File not found".into()).into_response("serve_file");
        }
    };
    let total = meta.len();
    let at = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis()).unwrap_or(0);
    let tag = format!("\"{total:x}-{at:x}\"");
    let asked = |h: axum::http::HeaderName| headers.get(h).and_then(|v| v.to_str().ok()).unwrap_or("");
    let inline = want.inline && opens_here(ctype);
    let plain: String = item.name.chars().map(|ch| if (ch.is_ascii_graphic() && ch != '"' && ch != '\\') || ch == ' ' { ch } else { '_' }).collect();
    let named = format!("{}; filename=\"{plain}\"; filename*=UTF-8''{}", if inline { "inline" } else { "attachment" }, urlencoding::encode(&item.name));
    // An address with the file's version in it (v) never shows another file, so the browser keeps what it got; other
    // addresses ask again and get 304 while the file is the same. A one-time download is kept nowhere.
    let cache = if back.is_some() {
        "private, no-store"
    } else if want.keep {
        "private, max-age=31536000, immutable"
    } else {
        "private, no-cache"
    };
    let mut resp = Response::new(Body::empty());
    let h = resp.headers_mut();
    for (k, v) in [(CONTENT_TYPE, ctype), (CONTENT_DISPOSITION, &named), (CACHE_CONTROL, cache), (ETAG, &tag)] {
        if let Ok(v) = HeaderValue::from_str(v) {
            h.insert(k, v);
        }
    }
    if back.is_none() {
        h.insert(ACCEPT_RANGES, HeaderValue::from_static("bytes"));
        if asked(IF_NONE_MATCH) == tag {
            *resp.status_mut() = StatusCode::NOT_MODIFIED;
            return resp;
        }
        let same = asked(IF_RANGE);
        let range = if same.is_empty() || same == tag { parse_range(asked(RANGE), total) } else { None };
        if let Some((start, mut end, open_end)) = range {
            // A video plays from short pieces, so a jump in it does not wait for what was asked before.
            if inline && ctype.starts_with("video/") {
                let mut size: u64 = match want.quality.as_str() {
                    "low" => 1 << 20,
                    "medium" => 1536 << 10,
                    _ => 2 << 20,
                };
                if let Some(c) = want.chunk.filter(|&x| x > 0) {
                    size = (c as u64).clamp(128 << 10, 4 << 20);
                } else if start == 0 && open_end {
                    size = size.min(512 << 10);
                }
                if open_end || end - start + 1 > (4 << 20) {
                    end = (total - 1).min(start + size - 1);
                }
            }
            let len = end - start + 1;
            if f.seek(SeekFrom::Start(start)).await.is_ok() {
                if let Ok(v) = HeaderValue::from_str(&format!("bytes {start}-{end}/{total}")) {
                    h.insert(CONTENT_RANGE, v);
                }
                h.insert(CONTENT_LENGTH, HeaderValue::from(len));
                *resp.status_mut() = StatusCode::PARTIAL_CONTENT;
                *resp.body_mut() = Body::from_stream(ReaderStream::with_capacity(f.take(len), DISK_BUF));
                return resp;
            }
        }
    }
    h.insert(CONTENT_LENGTH, HeaderValue::from(total));
    let out = ReaderStream::with_capacity(f, DISK_BUF);
    *resp.body_mut() = match back {
        Some(back) => Body::from_stream(OneGo { inner: out, left: total, back: Some(back) }),
        None => Body::from_stream(out),
    };
    resp
}

fn spawn_transcode(state: Arc<AppState>, id: String, tid: String, rel: String, now: DateTime<Utc>) {
    if !TRANSCODING.insert(id.clone()) {
        return;
    }
    tokio::spawn(async move {
        let _guard = scopeguard_remove(&id);
        let Ok(_turn) = ONE_VIDEO.acquire().await else { return };
        let src = upload_path(&state.cfg, &rel);
        let run_one = |suffix: &str, scale: &str, crf: &str, ab: &str| {
            let state = state.clone();
            let id = id.clone();
            let tid = tid.clone();
            let src = src.clone();
            let suffix = suffix.to_string();
            let scale = scale.to_string();
            let crf = crf.to_string();
            let ab = ab.to_string();
            async move {
                let dst_rel = upload_rel(&tid, "storage", &format!("{id}{suffix}"), ".mp4", now);
                let dst = upload_path(&state.cfg, &dst_rel);
                if let Some(dir) = dst.parent() { let _ = tokio::fs::create_dir_all(dir).await; }
                let status = tokio::time::timeout(
                    Duration::from_secs(900),
                    tokio::process::Command::new("ffmpeg")
                        .args(["-y", "-i"])
                        .arg(&src)
                        .args(["-vf", &format!("scale='trunc(min({scale},iw)/2)*2':-2"), "-pix_fmt", "yuv420p", "-c:v", "libx264", "-preset", "veryfast", "-threads", "2", "-crf", &crf, "-c:a", "aac", "-b:a", &ab, "-movflags", "+faststart"])
                        .arg(&dst)
                        .output(),
                )
                .await;
                match status {
                    Ok(Ok(out)) if out.status.success() => dst_rel,
                    _ => {
                        let _ = tokio::fs::remove_file(&dst).await;
                        String::new()
                    }
                }
            }
        };
        let med_rel = run_one(".med", "1280", "28", "96k").await;
        let low_rel = run_one(".low", "640", "32", "64k").await;
        if med_rel.is_empty() && low_rel.is_empty() {
            return;
        }
        let done = alter(&state, &tid, &id, |d| {
            // The file was replaced while ffmpeg read the old one: its copies are no longer this item's.
            if d.get_str("path").ok() != Some(rel.as_str()) {
                return false;
            }
            set_opt_str(d, "med", &med_rel);
            set_opt_str(d, "low", &low_rel);
            true
        })
        .await;
        if !matches!(done, Ok(Some(_))) {
            drop_files(&state, &tid, [&med_rel, &low_rel]).await;
        }
    });
}

struct TranscodeGuard(String);
impl Drop for TranscodeGuard {
    fn drop(&mut self) { TRANSCODING.remove(&self.0); }
}
fn scopeguard_remove(id: &str) -> TranscodeGuard { TranscodeGuard(id.to_string()) }

/// bring_cads moves what v1.73's CAD and Wax pages kept into Storage: each design becomes a file with its details, in a
/// folder called CAD designs, and a role that opened those pages opens Storage instead: changing designs is changing
/// files, seeing either page is seeing and downloading. It runs as the server starts and after a backup is put back,
/// and finds nothing once all are moved.
pub async fn bring_cads(a: &A) {
    if let Err(e) = move_cads(a).await {
        tracing::warn!("storage: moving the CAD designs in failed: {e}");
    }
    if let Err(e) = move_design_roles(a).await {
        tracing::warn!("storage: moving the CAD and Wax roles failed: {e}");
    }
}

async fn move_cads(a: &A) -> anyhow::Result<()> {
    let state = &a.old;
    let cads = a.db.collection("cads").find(doc! {"is_delete": {"$ne": true}}, FindOpts::new()).await?;
    let mut folders: HashMap<String, String> = HashMap::new();
    for d in &cads {
        let (id, tid) = (d.get_str("_id").unwrap_or_default(), d.get_str("tid").unwrap_or_default());
        let Ok(file) = d.get_document("file") else { continue };
        let now = bson_now_ms();
        if !folders.contains_key(tid) {
            let held = shelf_of(state, tid).await?.all().find(|x| x.kind == "folder" && x.parent_id.is_empty() && x.name == "CAD designs").map(|x| x.id.clone());
            let folder = match held {
                Some(f) => f,
                None => {
                    let f = new_uuid();
                    let row = doc! {"_id": &f, "tid": tid, "type": "folder", "name": "CAD designs", "c_at": now, "u_at": now};
                    add_item(state, tid, &row).await.map_err(|_| anyhow::anyhow!("the CAD designs folder of {tid} was not made"))?;
                    f
                }
            };
            folders.insert(tid.to_string(), folder);
        }
        let name = file.get_str("name").unwrap_or("design");
        let mut spec = Document::new();
        for k in ["code", "cat", "wt", "stones", "imgs"] {
            if let Some(v) = d.get(k) {
                spec.insert(k, v.clone());
            }
        }
        // The design's own name leads its description: the file is called what its maker called it.
        let notes = [d.get_str("name").unwrap_or_default(), d.get_str("notes").unwrap_or_default()];
        spec.insert("notes", notes.into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n"));
        let mut row = doc! {
            "_id": id, "tid": tid, "type": "file", "name": name, "mime": storage_mime(name, ""), "size": int_of(file, "size"),
            "path": file.get_str("path").unwrap_or_default(), "parent": folders.get(tid).map(String::as_str).unwrap_or_default(), "spec": spec,
            "c_by_name": d.get_str("by").unwrap_or_default(), "c_at": d.get_datetime("c_at").copied().unwrap_or(now), "u_at": now,
        };
        if d.get_str("status").ok() == Some("done") {
            for k in ["dl_at", "dl_by"] {
                if let Some(v) = d.get(k) {
                    row.insert(k, v.clone());
                }
            }
        }
        // One moved before a stop part-way is there already; it only leaves the old place.
        if state.db.get_doc(&state.db.files_db, "storage_items", id).await?.is_none() {
            add_item(state, tid, &row).await.map_err(|_| anyhow::anyhow!("design {id} was not moved"))?;
        }
        a.db.collection("cads").delete_one(doc! {"_id": id, "tid": tid}).await?;
    }
    if !cads.is_empty() {
        tracing::info!("storage: {} CAD designs moved in", cads.len());
    }
    Ok(())
}

async fn move_design_roles(a: &A) -> anyhow::Result<()> {
    // Downloading was a part of seeing Storage in v1.73, so a role that saw it keeps its downloads, once: an owner who
    // takes them away later means it.
    let meta = a.db.collection("meta");
    let first = meta.count(doc! {"_id": "role-downloads"}).await? == 0;
    for mut r in a.db.collection("roles").find_as::<super::roles::Role>(doc! {}, FindOpts::new()).await? {
        let held = |k: &str| r.perms.iter().filter_map(|p| p.split_once(':')).find(|(a, _)| *a == k).map(|(_, v)| v);
        let (cad, wax, files) = (held("cad"), held("wax"), held("storage"));
        if cad.is_none() && wax.is_none() && !(first && files.is_some()) {
            continue;
        }
        let word = if cad == Some("w") || files == Some("w") { "storage:w" } else { "storage:r" };
        r.perms.retain(|p| !["cad", "wax", "storage", "downloads"].contains(&p.split(':').next().unwrap_or_default()));
        r.perms.extend([word.to_string(), "downloads:r".to_string()]);
        a.db.collection("roles").update_one(doc! {"_id": &r.id, "tid": &r.tenant_id}, doc! {"$set": {"perms": &r.perms}}).await?;
        let who = doc! {"tid": &r.tenant_id, "role_id": &r.id};
        let people = a.db.collection("users").find(who.clone(), FindOpts::new().projection(doc! {"_id": 1})).await?;
        a.db.collection("users").update_many(who, doc! {"$set": {"role": r.written()}}).await?;
        a.forget_user(&people.iter().filter_map(|u| u.get_str("_id").ok()).collect::<Vec<_>>()).await;
    }
    if first {
        meta.insert_one(doc! {"_id": "role-downloads", "at": bson_now_ms()}).await?;
    }
    Ok(())
}

/// Background cleaner removing abandoned chunked uploads older than 24 hours.
pub fn spawn_upload_cleaner(state: Arc<AppState>) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(120)).await;
        loop {
            let cutoff_ms = Utc::now().timestamp_millis() - UPLOAD_LIFE_SECS * 1000;
            let c_hi = encode_datetime_key(BsonDateTime::from_millis(cutoff_ms));
            if let Ok(rows) = state.db.query_idx_docs_bucketed(&state.db.files_db, "storage_uploads", "at_1", None, Some(c_hi), Some(100)).await {
                for (d, _) in rows {
                    let id = d.get_str("_id").unwrap_or_default();
                    let tid = d.get_str("tid").unwrap_or_default();
                    let rel = d.get_str("path").unwrap_or_default();
                    if valid_upload(tid, rel) {
                        let _ = tokio::fs::remove_file(upload_path(&state.cfg, rel)).await;
                    }
                    OPEN.remove(id);
                    let _ = state.db.delete_doc(&state.db.files_db, "storage_uploads", id).await;
                }
            }
            tokio::time::sleep(Duration::from_secs(1800)).await;
        }
    });
}
