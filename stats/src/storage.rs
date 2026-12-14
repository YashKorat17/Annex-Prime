use std::io::SeekFrom;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::extract::{Multipart, Path, Query, State};
use axum::http::header::{ACCEPT_RANGES, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, RANGE};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use bson::{doc, DateTime as BsonDateTime, Document};
use chrono::{DateTime, Utc};
use dashmap::DashSet;
use rustc_hash::FxBuildHasher;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio_util::io::ReaderStream;

use crate::auth::{
    access_for, authenticate_actor, enforce_csrf, enforce_plan, enforce_public_rate_limit,
    enforce_rate_limit_named, load_company, storage_owner, tab_header, AuthedActor,
};
use crate::docdb::{encode_datetime_key, encode_str_key, successor};
use crate::handlers::AppState;
use crate::ops::{
    bson_now_ms, clean_file_name, clean_storage_name, file_ext, new_token, new_uuid, ok_val,
    set_opt_str, spawn_audit, upload_path, upload_rel, valid_upload, AppErr,
};

const DEFAULT_STORAGE_MB: i64 = 200;
const MAX_STORAGE_ITEMS: usize = 10_000;
const MAX_SINGLE_UPLOAD: u64 = 250 << 20;
const MAX_UPLOAD_SIZE: u64 = 2 << 30;
const UPLOAD_CHUNK: u64 = 8 << 20;
const MAX_OPEN_UPLOADS: usize = 30;
const MAX_THUMB_BYTES: usize = 512 << 10;
const UPLOAD_LIFE_SECS: i64 = 24 * 3600;

static TRANSCODING: std::sync::LazyLock<DashSet<String, FxBuildHasher>> =
    std::sync::LazyLock::new(|| DashSet::with_hasher(FxBuildHasher));

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageItem {
    pub id: String,
    #[serde(skip)] pub tenant_id: String,
    #[serde(skip_serializing_if = "String::is_empty")] pub parent_id: String,
    #[serde(rename = "type")] pub kind: String,
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")] pub mime: String,
    pub size: i64,
    #[serde(skip)] pub path: String,
    #[serde(skip)] pub thumb_path: String,
    #[serde(skip)] pub med_path: String,
    #[serde(skip)] pub low_path: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")] pub has_thumb: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")] pub qualities: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")] pub share_token: String,
    #[serde(skip_serializing_if = "String::is_empty")] pub created_by: String,
    #[serde(skip_serializing_if = "String::is_empty")] pub created_by_name: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

fn fill_meta(it: &mut StorageItem) {
    if it.kind != "file" {
        return;
    }
    it.has_thumb = !it.thumb_path.is_empty();
    let mut q = vec!["original".to_string()];
    if !it.med_path.is_empty() { q.push("medium".into()); }
    if !it.low_path.is_empty() || !it.thumb_path.is_empty() { q.push("low".into()); }
    it.qualities = q;
}

fn doc_to_item(d: &Document) -> StorageItem {
    let mut it = StorageItem {
        id: d.get_str("_id").unwrap_or_default().into(),
        tenant_id: d.get_str("tid").unwrap_or_default().into(),
        parent_id: d.get_str("parent").unwrap_or_default().into(),
        kind: d.get_str("type").unwrap_or("file").into(),
        name: d.get_str("name").unwrap_or_default().into(),
        mime: d.get_str("mime").unwrap_or_default().into(),
        size: d.get_i64("size").or_else(|_| d.get_i32("size").map(i64::from)).unwrap_or(0),
        path: d.get_str("path").unwrap_or_default().into(),
        thumb_path: d.get_str("thumb").unwrap_or_default().into(),
        med_path: d.get_str("med").unwrap_or_default().into(),
        low_path: d.get_str("low").unwrap_or_default().into(),
        share_token: d.get_str("share_tok").unwrap_or_default().into(),
        created_by: d.get_str("c_by").unwrap_or_default().into(),
        created_by_name: d.get_str("c_by_name").unwrap_or_default().into(),
        created_at: d.get_datetime("c_at").ok().and_then(|t| DateTime::from_timestamp_millis(t.timestamp_millis())).unwrap_or_else(Utc::now),
        updated_at: d.get_datetime("u_at").ok().and_then(|t| DateTime::from_timestamp_millis(t.timestamp_millis())).unwrap_or_else(Utc::now),
        ..Default::default()
    };
    fill_meta(&mut it);
    it
}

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
pub struct ListQuery { pub parent: Option<String>, pub q: Option<String> }

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderBody { pub parent_id: Option<String>, pub name: String }

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartUploadBody { pub name: String, pub mime: Option<String>, pub parent_id: Option<String>, pub size: i64 }

#[derive(Deserialize)]
pub struct OffsetQuery { pub offset: Option<i64> }

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateBody { pub name: Option<String>, pub parent_id: Option<String> }

#[derive(Deserialize)]
pub struct ShareBody { pub enabled: bool }

#[derive(Deserialize)]
pub struct FileQuery { pub inline: Option<String>, pub quality: Option<String>, pub size: Option<String>, pub chunk: Option<i64>, pub item: Option<String> }

async fn auth_storage(state: &AppState, method: &Method, headers: &HeaderMap, limit_name: &str, limit: i64, window: i64) -> Result<AuthedActor, Response> {
    let actor = authenticate_actor(headers, &state.db, &state.redis, &state.auth).await?;
    enforce_csrf(method, headers, &actor)?;
    enforce_rate_limit_named(&actor, limit_name, limit, window, &state.redis).await?;
    enforce_plan(&actor, "", &state.db, &state.redis, &state.auth).await?;
    Ok(actor)
}

async fn storage_quota(state: &AppState, tid: &str) -> Result<(i64, i64, bool), AppErr> {
    let (owner_res, all_docs) = tokio::join!(
        storage_owner(&state.db, tid),
        state.db.find_docs_by_tid(&state.db.files_ks, "storage_items", tid),
    );
    let used: i64 = all_docs
        .unwrap_or_default()
        .into_iter()
        .filter(|(d, _)| !d.get_bool("is_delete").unwrap_or(false) && d.get_str("type").ok() == Some("file"))
        .map(|(d, _)| d.get_i64("size").or_else(|_| d.get_i32("size").map(i64::from)).unwrap_or(0))
        .sum();
    let owner = owner_res.map_err(AppErr::Internal)?;
    let limit_mb: i64 = if owner.root || owner.storage_mb < 0 {
        -1
    } else if owner.storage_mb > 0 {
        owner.storage_mb as i64
    } else {
        match access_for(&state.db, &state.redis, &state.auth, tid).await {
            Ok(acc) if acc.storage_mb != 0 => acc.storage_mb as i64,
            _ => DEFAULT_STORAGE_MB,
        }
    };
    let unlimited = limit_mb < 0;
    Ok((used, if unlimited { -1 } else { limit_mb << 20 }, unlimited))
}

async fn storage_breadcrumbs(state: &AppState, tid: &str, parent_id: &str) -> Result<Vec<StorageItem>, AppErr> {
    let mut trail = Vec::new();
    let mut seen = Vec::new();
    let mut cur = parent_id.to_string();
    while !cur.is_empty() && trail.len() < 32 {
        if seen.contains(&cur) { break; }
        seen.push(cur.clone());
        let Some((d, _)) = state.db.get_doc(&state.db.files_ks, "storage_items", &cur).await? else { break };
        if d.get_str("tid").ok() != Some(tid) || d.get_str("type").ok() != Some("folder") || d.get_bool("is_delete").unwrap_or(false) {
            break;
        }
        let it = doc_to_item(&d);
        cur = it.parent_id.clone();
        trail.push(it);
    }
    trail.reverse();
    Ok(trail)
}

async fn check_folder_exists(state: &AppState, tid: &str, parent_id: &str) -> Result<bool, AppErr> {
    if parent_id.is_empty() { return Ok(true); }
    let Some((d, _)) = state.db.get_doc(&state.db.files_ks, "storage_items", parent_id).await? else { return Ok(false) };
    Ok(d.get_str("tid").ok() == Some(tid) && d.get_str("type").ok() == Some("folder") && !d.get_bool("is_delete").unwrap_or(false))
}

/// GET /api/storage?parent=&q=
pub async fn list_storage(State(state): State<Arc<AppState>>, headers: HeaderMap, Query(q): Query<ListQuery>) -> Response {
    let actor = match auth_storage(&state, &Method::GET, &headers, "api", 600, 60).await { Ok(a) => a, Err(r) => return r };
    match list_storage_inner(&state, &actor.tenant_id, q).await {
        Ok(v) => ok_val(StatusCode::OK, &format!("{} items", v.0), v.1),
        Err(e) => e.into_response("list_storage"),
    }
}

async fn list_storage_inner(state: &AppState, tid: &str, q: ListQuery) -> Result<(usize, serde_json::Value), AppErr> {
    let parent = q.parent.unwrap_or_default().trim().to_string();
    let needle = q.q.unwrap_or_default().trim().to_lowercase();

    // Load tenant's storage_items once, computing listing + quota usedBytes concurrently with owner lookup!
    let (all_docs, owner_res, crumbs) = tokio::join!(
        state.db.find_docs_by_tid(&state.db.files_ks, "storage_items", tid),
        storage_owner(&state.db, tid),
        storage_breadcrumbs(state, tid, &parent),
    );
    let docs = all_docs?;
    let owner = owner_res.map_err(AppErr::Internal)?;
    let breadcrumbs = crumbs?;

    let mut used = 0i64;
    let mut items = Vec::new();
    for (d, _) in docs {
        if d.get_bool("is_delete").unwrap_or(false) { continue; }
        let it = doc_to_item(&d);
        if it.kind == "file" {
            used += it.size;
        }
        let matches = if !needle.is_empty() {
            it.name.to_lowercase().contains(&needle)
        } else {
            it.parent_id == parent
        };
        if matches {
            items.push(it);
        }
    }
    items.sort_by(|a, b| b.kind.cmp(&a.kind).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    items.truncate(2000);
    let limit_mb: i64 = if owner.root || owner.storage_mb < 0 {
        -1
    } else if owner.storage_mb > 0 {
        owner.storage_mb as i64
    } else {
        access_for(&state.db, &state.redis, &state.auth, tid).await.ok().filter(|a| a.storage_mb != 0).map(|a| a.storage_mb as i64).unwrap_or(DEFAULT_STORAGE_MB)
    };
    let unlimited = limit_mb < 0;
    let limit_bytes = if unlimited { -1 } else { limit_mb << 20 };
    let n = items.len();
    Ok((n, serde_json::json!({
        "items": items,
        "breadcrumbs": breadcrumbs,
        "usedBytes": used,
        "limitBytes": limit_bytes,
        "unlimited": unlimited,
    })))
}

/// POST /api/storage/folders
pub async fn create_folder(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<FolderBody>) -> Response {
    let actor = match auth_storage(&state, &Method::POST, &headers, "api", 600, 60).await { Ok(a) => a, Err(r) => return r };
    let tab = tab_header(&headers);
    match create_folder_inner(&state, &actor, body, &tab).await {
        Ok(it) => ok_val(StatusCode::CREATED, "Folder created", it),
        Err(e) => e.into_response("create_folder"),
    }
}

async fn create_folder_inner(state: &AppState, actor: &AuthedActor, body: FolderBody, tab: &str) -> Result<StorageItem, AppErr> {
    let name = clean_storage_name(&body.name);
    let len = name.chars().count();
    if !(1..=120).contains(&len) {
        return Err(AppErr::Bad("Enter a folder name (1–120 characters)".into()));
    }
    let tid = &actor.tenant_id;
    let parent_id = body.parent_id.unwrap_or_default().trim().to_string();
    if !check_folder_exists(state, tid, &parent_id).await? {
        return Err(AppErr::NotFound("Parent folder not found".into()));
    }
    let total = state.db.find_docs_by_tid(&state.db.files_ks, "storage_items", tid).await?.into_iter().filter(|(d, _)| !d.get_bool("is_delete").unwrap_or(false)).count();
    if total >= MAX_STORAGE_ITEMS {
        return Err(AppErr::Conflict("Storage item limit reached".into()));
    }
    let id = new_uuid();
    let now = bson_now_ms();
    let mut d = doc! {
        "_id": &id, "tid": tid, "type": "folder", "name": &name,
        "c_by": &actor.user_id, "c_by_name": &actor.name, "c_at": now, "u_at": now,
    };
    set_opt_str(&mut d, "parent", &parent_id);
    state.db.insert_doc(&state.db.files_ks, "storage_items", &id, &d).await?;
    let it = doc_to_item(&d);
    state.redis.publish_changed(tid, "storage", tab, false);
    spawn_audit(&state.db, actor, "created folder", "storage", &it.id, &it.name, "POST", "/api/storage/folders", None::<&StorageItem>, Some(&it));
    Ok(it)
}

/// POST /api/storage/files (multipart form: file, parentId, optional thumb)
pub async fn upload_storage_file(State(state): State<Arc<AppState>>, headers: HeaderMap, mut mp: Multipart) -> Response {
    let actor = match auth_storage(&state, &Method::POST, &headers, "api", 600, 60).await { Ok(a) => a, Err(r) => return r };
    let tab = tab_header(&headers);
    let tid = &actor.tenant_id;

    let (used, limit, unlimited) = match storage_quota(&state, tid).await { Ok(q) => q, Err(e) => return e.into_response("upload_storage_file") };
    if let Some(cl) = headers.get(CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|s| s.parse::<u64>().ok()) {
        if cl > MAX_SINGLE_UPLOAD + (1 << 20) {
            return AppErr::TooLarge("Send large files using chunked upload (up to 2 GB)".into()).into_response("upload");
        }
        if !unlimited && used + cl as i64 > limit + (2 << 20) {
            return AppErr::TooLarge(format!("Storage limit reached ({} MB). Delete old files or ask root to increase your storage limit.", limit >> 20)).into_response("upload");
        }
    }

    let mut parent_id = String::new();
    let mut file_name = String::new();
    let mut file_mime = String::new();
    let mut file_rel = String::new();
    let mut file_size = 0i64;
    let mut thumb_bytes: Option<(Vec<u8>, String)> = None;
    let now_dt = Utc::now();
    let id = new_uuid();

    while let Ok(Some(mut field)) = mp.next_field().await {
        let fname = field.name().unwrap_or("").to_string();
        if fname == "parentId" {
            parent_id = field.text().await.unwrap_or_default().trim().to_string();
        } else if fname == "file" {
            let orig = clean_file_name(field.file_name().unwrap_or("file"));
            file_name = if orig.is_empty() { "file".into() } else { orig };
            file_mime = storage_mime(&file_name, field.content_type().unwrap_or(""));
            let ext = file_ext(&file_name);
            file_rel = upload_rel(tid, "storage", &id, &ext, now_dt);
            let dst = upload_path(&state.cfg, &file_rel);
            if let Some(dir) = dst.parent() {
                if let Err(e) = tokio::fs::create_dir_all(dir).await {
                    return AppErr::Internal(e.into()).into_response("upload mkdir");
                }
            }
            let tmp = dst.with_extension("part");
            let mut f = match tokio::fs::File::create(&tmp).await {
                Ok(f) => f,
                Err(e) => return AppErr::Internal(e.into()).into_response("upload create"),
            };
            while let Ok(Some(chunk)) = field.chunk().await {
                file_size += chunk.len() as i64;
                if file_size as u64 > MAX_SINGLE_UPLOAD {
                    drop(f);
                    let _ = tokio::fs::remove_file(&tmp).await;
                    return AppErr::TooLarge("Send large files using chunked upload (up to 2 GB)".into()).into_response("upload");
                }
                if !unlimited && used + file_size > limit {
                    drop(f);
                    let _ = tokio::fs::remove_file(&tmp).await;
                    return AppErr::TooLarge(format!("Storage limit reached ({} MB). Delete old files or ask root to increase your storage limit.", limit >> 20)).into_response("upload");
                }
                if let Err(e) = f.write_all(&chunk).await {
                    drop(f);
                    let _ = tokio::fs::remove_file(&tmp).await;
                    return AppErr::Internal(e.into()).into_response("upload write");
                }
            }
            let _ = f.flush().await;
            drop(f);
            if let Err(e) = tokio::fs::rename(&tmp, &dst).await {
                let _ = tokio::fs::remove_file(&tmp).await;
                return AppErr::Internal(e.into()).into_response("upload rename");
            }
        } else if fname == "thumb" {
            let ct = field.content_type().unwrap_or("").to_string();
            let mut buf = Vec::new();
            while let Ok(Some(ch)) = field.chunk().await {
                if buf.len() + ch.len() > MAX_THUMB_BYTES { buf.clear(); break; }
                buf.extend_from_slice(&ch);
            }
            if !buf.is_empty() {
                let ext = if ct.contains("png") { ".png" } else if ct.contains("webp") { ".webp" } else { ".jpg" };
                thumb_bytes = Some((buf, ext.into()));
            }
        }
    }

    if file_rel.is_empty() || file_size <= 0 {
        return AppErr::Bad("Choose a non-empty file to upload".into()).into_response("upload");
    }
    if let Ok(false) = check_folder_exists(&state, tid, &parent_id).await {
        let _ = tokio::fs::remove_file(upload_path(&state.cfg, &file_rel)).await;
        return AppErr::NotFound("Parent folder not found".into()).into_response("upload");
    }

    let mut thumb_rel = String::new();
    if file_mime.starts_with("image/") {
        if let Some((buf, ext)) = thumb_bytes {
            let tr = upload_rel(tid, "storage", &format!("{id}.thumb"), &ext, now_dt);
            let tp = upload_path(&state.cfg, &tr);
            if let Some(dir) = tp.parent() { let _ = tokio::fs::create_dir_all(dir).await; }
            if tokio::fs::write(&tp, &buf).await.is_ok() {
                thumb_rel = tr;
            }
        }
    }

    let now = bson_now_ms();
    let mut d = doc! {
        "_id": &id, "tid": tid, "type": "file", "name": &file_name, "mime": &file_mime,
        "size": file_size, "path": &file_rel, "c_by": &actor.user_id, "c_by_name": &actor.name,
        "c_at": now, "u_at": now,
    };
    set_opt_str(&mut d, "parent", &parent_id);
    set_opt_str(&mut d, "thumb", &thumb_rel);
    if let Err(e) = state.db.insert_doc(&state.db.files_ks, "storage_items", &id, &d).await {
        let _ = tokio::fs::remove_file(upload_path(&state.cfg, &file_rel)).await;
        if !thumb_rel.is_empty() { let _ = tokio::fs::remove_file(upload_path(&state.cfg, &thumb_rel)).await; }
        return AppErr::from(e).into_response("upload insert");
    }
    if file_mime.starts_with("video/") {
        spawn_transcode(state.clone(), id.clone(), tid.clone(), file_rel, now_dt);
    }
    let it = doc_to_item(&d);
    state.redis.publish_changed(tid, "storage", &tab, false);
    spawn_audit(&state.db, &actor, "uploaded file", "storage", &it.id, &it.name, "POST", "/api/storage/files", None::<&StorageItem>, Some(&it));
    ok_val(StatusCode::CREATED, "File uploaded", it)
}

/// POST /api/storage/uploads
pub async fn start_upload(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<StartUploadBody>) -> Response {
    let actor = match auth_storage(&state, &Method::POST, &headers, "storage-upload-new", 120, 3600).await { Ok(a) => a, Err(r) => return r };
    match start_upload_inner(&state, &actor, body).await {
        Ok(v) => ok_val(StatusCode::CREATED, "Upload started", v),
        Err(e) => e.into_response("start_upload"),
    }
}

async fn start_upload_inner(state: &AppState, actor: &AuthedActor, body: StartUploadBody) -> Result<serde_json::Value, AppErr> {
    if body.size < 1 { return Err(AppErr::Bad("Send the file's name and size".into())); }
    if body.size as u64 > MAX_UPLOAD_SIZE { return Err(AppErr::TooLarge("A single file can be up to 2 GB".into())); }
    let tid = &actor.tenant_id;
    let (used, limit, unlimited) = storage_quota(state, tid).await?;
    if !unlimited && used + body.size > limit {
        return Err(AppErr::TooLarge(format!("Storage limit reached ({} MB). Delete old files or ask root to increase your storage limit.", limit >> 20)));
    }
    let open_n = state.db.find_docs_by_tid(&state.db.files_ks, "storage_uploads", tid).await?.len();
    if open_n >= MAX_OPEN_UPLOADS {
        return Err(AppErr::TooMany("Too many uploads are open; finish or cancel some first".into()));
    }
    let parent_id = body.parent_id.unwrap_or_default().trim().to_string();
    if !check_folder_exists(state, tid, &parent_id).await? {
        return Err(AppErr::NotFound("Parent folder not found".into()));
    }
    let name = {
        let c = clean_file_name(&body.name);
        if c.is_empty() { "file".into() } else { c }
    };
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
        "size": body.size, "got": 0i64, "path": &rel, "at": bson_now_ms(),
    };
    set_opt_str(&mut d, "parent", &parent_id);
    if let Err(e) = state.db.insert_doc(&state.db.files_ks, "storage_uploads", &id, &d).await {
        let _ = tokio::fs::remove_file(&full).await;
        return Err(e.into());
    }
    Ok(serde_json::json!({ "id": id, "chunk": UPLOAD_CHUNK }))
}

/// PUT /api/storage/uploads/:id?offset=
pub async fn put_upload_chunk(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<OffsetQuery>,
    body: Body,
) -> Response {
    let actor = match auth_storage(&state, &Method::PUT, &headers, "storage-upload-part", 1000, 60).await { Ok(a) => a, Err(r) => return r };
    let tid = &actor.tenant_id;
    let Some((udoc, ver)) = state.db.get_doc(&state.db.files_ks, "storage_uploads", &id).await.ok().flatten() else {
        return AppErr::NotFound("This upload has ended; send the file again".into()).into_response("put_chunk");
    };
    if udoc.get_str("tid").ok() != Some(tid.as_str()) {
        return AppErr::NotFound("This upload has ended; send the file again".into()).into_response("put_chunk");
    }
    let size = udoc.get_i64("size").unwrap_or(0);
    let got = udoc.get_i64("got").unwrap_or(0);
    let Some(offset) = q.offset.filter(|&o| o >= 0 && o <= size) else {
        return AppErr::Bad("Invalid offset".into()).into_response("put_chunk");
    };
    if offset != got {
        return (StatusCode::CONFLICT, Json(serde_json::json!({ "error": "Send the part from the byte received", "received": got }))).into_response();
    }
    let want = UPLOAD_CHUNK.min((size - offset) as u64);
    let rel = udoc.get_str("path").unwrap_or_default().to_string();
    let Ok(mut f) = tokio::fs::OpenOptions::new().write(true).open(upload_path(&state.cfg, &rel)).await else {
        return AppErr::NotFound("This upload has ended; send the file again".into()).into_response("put_chunk");
    };
    if f.seek(SeekFrom::Start(offset as u64)).await.is_err() {
        return AppErr::Internal(anyhow::anyhow!("seek failed")).into_response("put_chunk");
    }
    let bytes = match axum::body::to_bytes(body, want as usize + 1).await {
        Ok(b) => b,
        Err(_) => return AppErr::Bad("The part arrived incomplete; send it again".into()).into_response("put_chunk"),
    };
    let take = bytes.len().min(want as usize);
    if (take as u64) != want {
        return AppErr::Bad(format!("Send each part whole: {want} bytes from this offset")).into_response("put_chunk");
    }
    if f.write_all(&bytes[..take]).await.is_err() {
        return AppErr::Internal(anyhow::anyhow!("write chunk failed")).into_response("put_chunk");
    }
    let _ = f.flush().await;
    let new_got = offset + take as i64;
    let mut next_doc = udoc.clone();
    next_doc.insert("got", new_got);
    let _ = state.db.replace_doc_cas(&state.db.files_ks, "storage_uploads", &id, ver, &udoc, &next_doc).await;
    ok_val(StatusCode::OK, "Received", serde_json::json!({ "received": new_got, "size": size }))
}

/// POST /api/storage/uploads/:id/finish (accepts optional multipart `thumb` or empty body)
pub async fn finish_upload(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    req: axum::extract::Request,
) -> Response {
    let actor = match auth_storage(&state, &Method::POST, &headers, "api", 600, 60).await { Ok(a) => a, Err(r) => return r };
    let tab = tab_header(&headers);
    let mut thumb_bytes: Option<(Vec<u8>, String)> = None;
    let is_mp = headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|s| s.to_ascii_lowercase().starts_with("multipart/form-data"));
    if is_mp {
        use axum::extract::FromRequest;
        if let Ok(mut mp) = Multipart::from_request(req, &()).await {
            while let Ok(Some(mut field)) = mp.next_field().await {
                if field.name() == Some("thumb") {
                    let ct = field.content_type().unwrap_or("").to_string();
                    let mut buf = Vec::new();
                    while let Ok(Some(ch)) = field.chunk().await {
                        if buf.len() + ch.len() > MAX_THUMB_BYTES { buf.clear(); break; }
                        buf.extend_from_slice(&ch);
                    }
                    if !buf.is_empty() {
                        let ext = if ct.contains("png") { ".png" } else if ct.contains("webp") { ".webp" } else { ".jpg" };
                        thumb_bytes = Some((buf, ext.into()));
                    }
                }
            }
        }
    }
    match finish_upload_inner(state.clone(), &actor, &id, &tab, thumb_bytes).await {
        Ok(it) => ok_val(StatusCode::CREATED, "File uploaded", it),
        Err(e) => e.into_response("finish_upload"),
    }
}

async fn finish_upload_inner(
    state: Arc<AppState>,
    actor: &AuthedActor,
    id: &str,
    tab: &str,
    thumb_bytes: Option<(Vec<u8>, String)>,
) -> Result<StorageItem, AppErr> {
    let tid = &actor.tenant_id;
    let Some((udoc, _)) = state.db.get_doc(&state.db.files_ks, "storage_uploads", id).await? else {
        return Err(AppErr::NotFound("This upload has ended; send the file again".into()));
    };
    if udoc.get_str("tid").ok() != Some(tid.as_str()) {
        return Err(AppErr::NotFound("This upload has ended; send the file again".into()));
    }
    let size = udoc.get_i64("size").unwrap_or(0);
    let got = udoc.get_i64("got").unwrap_or(0);
    if got != size {
        return Err(AppErr::Conflict("Upload is incomplete; send the remaining bytes first".into()));
    }
    let (used, limit, unlimited) = storage_quota(&state, tid).await?;
    let u_rel = udoc.get_str("path").unwrap_or_default().to_string();
    if !unlimited && used + size > limit {
        let _ = tokio::fs::remove_file(upload_path(&state.cfg, &u_rel)).await;
        let _ = state.db.delete_doc(&state.db.files_ks, "storage_uploads", id).await;
        return Err(AppErr::TooLarge(format!("Storage limit reached ({} MB). Delete old files or ask root to increase your storage limit.", limit >> 20)));
    }
    let name = udoc.get_str("name").unwrap_or("file").to_string();
    let mime = udoc.get_str("mime").unwrap_or("application/octet-stream").to_string();
    let parent_id = udoc.get_str("parent").unwrap_or_default().to_string();
    let ext = file_ext(&name);
    let now_dt = Utc::now();
    let item_id = new_uuid();
    let rel = upload_rel(tid, "storage", &item_id, &ext, now_dt);
    let dest = upload_path(&state.cfg, &rel);
    if let Some(dir) = dest.parent() {
        tokio::fs::create_dir_all(dir).await.map_err(|e| AppErr::Internal(e.into()))?;
    }
    tokio::fs::rename(upload_path(&state.cfg, &u_rel), &dest).await.map_err(|e| AppErr::Internal(e.into()))?;
    let _ = state.db.delete_doc(&state.db.files_ks, "storage_uploads", id).await;
    let mut thumb_rel = String::new();
    if mime.starts_with("image/") {
        if let Some((buf, text)) = thumb_bytes {
            let tr = upload_rel(tid, "storage", &format!("{item_id}.thumb"), &text, now_dt);
            let tp = upload_path(&state.cfg, &tr);
            if let Some(dir) = tp.parent() { let _ = tokio::fs::create_dir_all(dir).await; }
            if tokio::fs::write(&tp, &buf).await.is_ok() {
                thumb_rel = tr;
            }
        }
    }
    let now = bson_now_ms();
    let mut d = doc! {
        "_id": &item_id, "tid": tid, "type": "file", "name": &name, "mime": &mime, "size": size,
        "path": &rel, "c_by": &actor.user_id, "c_by_name": &actor.name, "c_at": now, "u_at": now,
    };
    set_opt_str(&mut d, "parent", &parent_id);
    set_opt_str(&mut d, "thumb", &thumb_rel);
    if let Err(e) = state.db.insert_doc(&state.db.files_ks, "storage_items", &item_id, &d).await {
        let _ = tokio::fs::remove_file(&dest).await;
        if !thumb_rel.is_empty() { let _ = tokio::fs::remove_file(upload_path(&state.cfg, &thumb_rel)).await; }
        return Err(e.into());
    }
    if mime.starts_with("video/") {
        spawn_transcode(state.clone(), item_id.clone(), tid.clone(), rel, now_dt);
    }
    let it = doc_to_item(&d);
    state.redis.publish_changed(tid, "storage", tab, false);
    spawn_audit(&state.db, actor, "uploaded file", "storage", &it.id, &it.name, "POST", &format!("/api/storage/uploads/{id}/finish"), None::<&StorageItem>, Some(&it));
    Ok(it)
}

/// DELETE /api/storage/uploads/:id
pub async fn cancel_upload(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let actor = match auth_storage(&state, &Method::DELETE, &headers, "api", 600, 60).await { Ok(a) => a, Err(r) => return r };
    if let Ok(Some((udoc, _))) = state.db.get_doc(&state.db.files_ks, "storage_uploads", &id).await {
        if udoc.get_str("tid").ok() == Some(actor.tenant_id.as_str()) {
            let rel = udoc.get_str("path").unwrap_or_default();
            if valid_upload(&actor.tenant_id, rel) {
                let _ = tokio::fs::remove_file(upload_path(&state.cfg, rel)).await;
            }
            let _ = state.db.delete_doc(&state.db.files_ks, "storage_uploads", &id).await;
        }
    }
    ok_val(StatusCode::OK, "Cancelled", serde_json::Value::Null)
}

/// GET /api/storage/:id
pub async fn get_storage_item(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let actor = match auth_storage(&state, &Method::GET, &headers, "api", 600, 60).await { Ok(a) => a, Err(r) => return r };
    let Ok(Some((d, _))) = state.db.get_doc(&state.db.files_ks, "storage_items", &id).await else {
        return AppErr::NotFound("Item not found".into()).into_response("get_storage_item");
    };
    if d.get_str("tid").ok() != Some(actor.tenant_id.as_str()) || d.get_bool("is_delete").unwrap_or(false) {
        return AppErr::NotFound("Item not found".into()).into_response("get_storage_item");
    }
    let it = doc_to_item(&d);
    if it.kind == "file" && it.mime.starts_with("video/") && it.med_path.is_empty() && it.low_path.is_empty() {
        spawn_transcode(state.clone(), it.id.clone(), actor.tenant_id.clone(), it.path.clone(), it.created_at);
    }
    ok_val(StatusCode::OK, "Item", it)
}

/// PATCH /api/storage/:id
pub async fn update_storage_item(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>, Json(body): Json<UpdateBody>) -> Response {
    let actor = match auth_storage(&state, &Method::PATCH, &headers, "api", 600, 60).await { Ok(a) => a, Err(r) => return r };
    let tab = tab_header(&headers);
    match update_storage_inner(&state, &actor, &id, body, &tab).await {
        Ok(it) => ok_val(StatusCode::OK, "Updated", it),
        Err(e) => e.into_response("update_storage_item"),
    }
}

async fn update_storage_inner(state: &AppState, actor: &AuthedActor, id: &str, body: UpdateBody, tab: &str) -> Result<StorageItem, AppErr> {
    let tid = &actor.tenant_id;
    let Some((old_doc, ver)) = state.db.get_doc(&state.db.files_ks, "storage_items", id).await? else {
        return Err(AppErr::NotFound("Item not found".into()));
    };
    if old_doc.get_str("tid").ok() != Some(tid.as_str()) || old_doc.get_bool("is_delete").unwrap_or(false) {
        return Err(AppErr::NotFound("Item not found".into()));
    }
    let mut next = old_doc.clone();
    next.insert("u_at", bson_now_ms());
    if let Some(raw_name) = body.name {
        let name = clean_storage_name(&raw_name);
        if !(1..=200).contains(&name.chars().count()) {
            return Err(AppErr::Bad("Enter a valid name".into()));
        }
        next.insert("name", name);
    }
    if let Some(raw_pid) = body.parent_id {
        let pid = raw_pid.trim();
        if pid == id { return Err(AppErr::Bad("Cannot move a folder into itself".into())); }
        if !pid.is_empty() {
            let trail = storage_breadcrumbs(state, tid, pid).await?;
            if trail.last().is_none_or(|f| f.id != pid) {
                return Err(AppErr::NotFound("Destination folder not found".into()));
            }
            if old_doc.get_str("type").ok() == Some("folder") && trail.iter().any(|f| f.id == id) {
                return Err(AppErr::Bad("Cannot move a folder into its own subfolder".into()));
            }
            next.insert("parent", pid);
        } else {
            next.remove("parent");
        }
    }
    if !state.db.replace_doc_cas(&state.db.files_ks, "storage_items", id, ver, &old_doc, &next).await? {
        return Err(AppErr::Conflict("Item changed meanwhile; try again".into()));
    }
    state.redis.publish_changed(tid, "storage", tab, false);
    Ok(doc_to_item(&next))
}

/// DELETE /api/storage/:id
pub async fn delete_storage_item(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let actor = match auth_storage(&state, &Method::DELETE, &headers, "api", 600, 60).await { Ok(a) => a, Err(r) => return r };
    let tab = tab_header(&headers);
    match delete_storage_inner(&state, &actor, &id, &tab).await {
        Ok(()) => ok_val(StatusCode::OK, "Deleted", serde_json::Value::Null),
        Err(e) => e.into_response("delete_storage_item"),
    }
}

async fn delete_storage_inner(state: &AppState, actor: &AuthedActor, id: &str, tab: &str) -> Result<(), AppErr> {
    let tid = &actor.tenant_id;
    let Some((root_doc, _)) = state.db.get_doc(&state.db.files_ks, "storage_items", id).await? else {
        return Err(AppErr::NotFound("Item not found".into()));
    };
    if root_doc.get_str("tid").ok() != Some(tid.as_str()) || root_doc.get_bool("is_delete").unwrap_or(false) {
        return Err(AppErr::NotFound("Item not found".into()));
    }
    let root = doc_to_item(&root_doc);
    let mut ids = vec![root.id.clone()];
    let mut paths = Vec::new();
    let mut push_paths = |it: &StorageItem| {
        for p in [&it.path, &it.thumb_path, &it.med_path, &it.low_path] {
            if !p.is_empty() { paths.push(p.clone()); }
        }
    };
    push_paths(&root);
    if root.kind == "folder" {
        let all = state.db.find_docs_by_tid(&state.db.files_ks, "storage_items", tid).await?;
        let mut children_map: rustc_hash::FxHashMap<String, Vec<StorageItem>> = rustc_hash::FxHashMap::default();
        for (d, _) in all {
            if d.get_bool("is_delete").unwrap_or(false) { continue; }
            let it = doc_to_item(&d);
            if !it.parent_id.is_empty() {
                children_map.entry(it.parent_id.clone()).or_default().push(it);
            }
        }
        let mut queue = vec![root.id.clone()];
        while let Some(cur) = queue.pop() {
            if let Some(ch_list) = children_map.remove(&cur) {
                for ch in ch_list {
                    ids.push(ch.id.clone());
                    push_paths(&ch);
                    if ch.kind == "folder" { queue.push(ch.id); }
                }
            }
        }
    }
    let futs = ids.iter().map(|iid| state.db.delete_doc(&state.db.files_ks, "storage_items", iid));
    for r in futures::future::join_all(futs).await {
        let _ = r;
    }
    for rel in paths {
        if valid_upload(tid, &rel) {
            let _ = tokio::fs::remove_file(upload_path(&state.cfg, &rel)).await;
        }
    }
    state.redis.publish_changed(tid, "storage", tab, false);
    spawn_audit(&state.db, actor, "deleted storage item", "storage", &root.id, &root.name, "DELETE", &format!("/api/storage/{id}"), Some(&root), None::<&StorageItem>);
    Ok(())
}

/// POST /api/storage/:id/share
pub async fn share_storage_item(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>, Json(body): Json<ShareBody>) -> Response {
    let actor = match auth_storage(&state, &Method::POST, &headers, "api", 600, 60).await { Ok(a) => a, Err(r) => return r };
    let tid = &actor.tenant_id;
    let Ok(Some((old_doc, ver))) = state.db.get_doc(&state.db.files_ks, "storage_items", &id).await else {
        return AppErr::NotFound("Item not found".into()).into_response("share_storage");
    };
    if old_doc.get_str("tid").ok() != Some(tid.as_str()) || old_doc.get_bool("is_delete").unwrap_or(false) {
        return AppErr::NotFound("Item not found".into()).into_response("share_storage");
    }
    let mut next = old_doc.clone();
    next.insert("u_at", bson_now_ms());
    if body.enabled {
        if next.get_str("share_tok").unwrap_or("").is_empty() {
            next.insert("share_tok", new_token());
        }
    } else {
        next.remove("share_tok");
    }
    match state.db.replace_doc_cas(&state.db.files_ks, "storage_items", &id, ver, &old_doc, &next).await {
        Ok(true) => ok_val(StatusCode::OK, if body.enabled { "Share link ready" } else { "Sharing turned off" }, doc_to_item(&next)),
        Ok(false) => AppErr::Conflict("Item changed meanwhile; try again".into()).into_response("share_storage"),
        Err(e) => AppErr::from(e).into_response("share_storage"),
    }
}

/// GET /api/storage/:id/file
pub async fn download_storage_file(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<FileQuery>,
) -> Response {
    let actor = match auth_storage(&state, &Method::GET, &headers, "api", 600, 60).await { Ok(a) => a, Err(r) => return r };
    let Ok(Some((d, _))) = state.db.get_doc(&state.db.files_ks, "storage_items", &id).await else {
        return AppErr::NotFound("File not found".into()).into_response("download_storage");
    };
    if d.get_str("tid").ok() != Some(actor.tenant_id.as_str()) || d.get_bool("is_delete").unwrap_or(false) {
        return AppErr::NotFound("File not found".into()).into_response("download_storage");
    }
    let it = doc_to_item(&d);
    let inline = q.inline.as_deref() == Some("1");
    let qual = q.quality.or(q.size).unwrap_or_default();
    serve_storage_file(&state, &headers, &it, inline, &qual, q.chunk).await
}

/// GET /api/public/storage/:token
pub async fn public_storage(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(token): Path<String>) -> Response {
    if let Err(r) = enforce_public_rate_limit(&headers, "public", 600, 60, &state.redis).await { return r; }
    let tok = token.trim();
    let uk = encode_str_key(tok);
    let Ok(Some((d, _))) = state.db.find_one_unique(&state.db.files_ks, "storage_items", "share_tok_1", &uk).await else {
        return AppErr::NotFound("This shared item was not found or sharing was turned off".into()).into_response("public_storage");
    };
    if d.get_bool("is_delete").unwrap_or(false) {
        return AppErr::NotFound("This shared item was not found or sharing was turned off".into()).into_response("public_storage");
    }
    let item = doc_to_item(&d);
    let mut children = Vec::new();
    if item.kind == "folder" {
        let c_lo = encode_str_key(&item.id);
        let c_hi = successor(&c_lo);
        if let Ok(rows) = state.db.query_idx_docs(&state.db.files_ks, "storage_items", "tid_1_parent_1_type_-1_name_1", encode_str_key(&item.tenant_id), Some(c_lo), c_hi, false, false, Some(500)).await {
            for (cd, _) in rows {
                if !cd.get_bool("is_delete").unwrap_or(false) {
                    children.push(doc_to_item(&cd));
                }
            }
        }
    }
    let owner = load_company(&state.db, &state.auth, &item.tenant_id).await.map(|c| c.name).unwrap_or_default();
    ok_val(StatusCode::OK, "Shared item", serde_json::json!({ "item": item, "children": children, "owner": owner }))
}

/// GET /api/public/storage/:token/file
pub async fn public_storage_file(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(token): Path<String>,
    Query(q): Query<FileQuery>,
) -> Response {
    if let Err(r) = enforce_public_rate_limit(&headers, "public", 600, 60, &state.redis).await { return r; }
    let tok = token.trim();
    let Ok(Some((rd, _))) = state.db.find_one_unique(&state.db.files_ks, "storage_items", "share_tok_1", &encode_str_key(tok)).await else {
        return AppErr::NotFound("Shared file not found".into()).into_response("public_storage_file");
    };
    if rd.get_bool("is_delete").unwrap_or(false) {
        return AppErr::NotFound("Shared file not found".into()).into_response("public_storage_file");
    }
    let root = doc_to_item(&rd);
    let mut target = root.clone();
    if let Some(sub) = q.item.as_deref().map(str::trim).filter(|s| !s.is_empty() && *s != root.id) {
        if root.kind != "folder" {
            return AppErr::NotFound("File not found".into()).into_response("public_storage_file");
        }
        let Ok(Some((cd, _))) = state.db.get_doc(&state.db.files_ks, "storage_items", sub).await else {
            return AppErr::NotFound("File not found".into()).into_response("public_storage_file");
        };
        let ch = doc_to_item(&cd);
        if cd.get_bool("is_delete").unwrap_or(false) || ch.tenant_id != root.tenant_id || ch.parent_id != root.id || ch.kind != "file" {
            return AppErr::NotFound("File not found".into()).into_response("public_storage_file");
        }
        target = ch;
    }
    let inline = q.inline.as_deref() == Some("1");
    let qual = q.quality.or(q.size).unwrap_or_default();
    serve_storage_file(&state, &headers, &target, inline, &qual, q.chunk).await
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

async fn serve_storage_file(
    state: &AppState,
    headers: &HeaderMap,
    item: &StorageItem,
    inline: bool,
    quality: &str,
    q_chunk: Option<i64>,
) -> Response {
    if item.kind != "file" || !valid_upload(&item.tenant_id, &item.path) {
        return AppErr::NotFound("File not found".into()).into_response("serve_file");
    }
    let (mut rel, mut ctype) = (item.path.as_str(), item.mime.as_str());
    match quality {
        "low" | "thumb" => {
            if !item.thumb_path.is_empty() && valid_upload(&item.tenant_id, &item.thumb_path) {
                rel = &item.thumb_path; ctype = "image/jpeg";
            } else if !item.low_path.is_empty() && valid_upload(&item.tenant_id, &item.low_path) {
                rel = &item.low_path; ctype = "video/mp4";
            }
        }
        "medium" => {
            if !item.med_path.is_empty() && valid_upload(&item.tenant_id, &item.med_path) {
                rel = &item.med_path; ctype = "video/mp4";
            }
        }
        _ => {}
    }
    let Ok(mut f) = tokio::fs::File::open(upload_path(&state.cfg, rel)).await else {
        return AppErr::NotFound("File not found on disk".into()).into_response("serve_file");
    };
    let Ok(meta) = f.metadata().await else {
        return AppErr::NotFound("File not found".into()).into_response("serve_file");
    };
    let total = meta.len();
    let disp = if inline { "inline" } else { "attachment" };
    let clean_name = item.name.replace('"', "");
    let disp_hdr = format!("{disp}; filename=\"{clean_name}\"");

    if let Some(rng) = headers.get(RANGE).and_then(|v| v.to_str().ok()) {
        if let Some((start, mut end, open_end)) = parse_range(rng, total) {
            if inline && ctype.starts_with("video/") {
                let mut chunk_size: u64 = match quality {
                    "low" => 1 << 20,
                    "medium" => 1536 << 10,
                    _ => 2 << 20,
                };
                if let Some(qc) = q_chunk.filter(|&x| x > 0) {
                    chunk_size = (qc as u64).clamp(128 << 10, 4 << 20);
                } else if start == 0 && open_end {
                    chunk_size = chunk_size.min(512 << 10);
                }
                if open_end || end - start + 1 > (4 << 20) {
                    end = (total - 1).min(start + chunk_size - 1);
                }
            }
            let len = end - start + 1;
            if f.seek(SeekFrom::Start(start)).await.is_ok() {
                let stream = ReaderStream::with_capacity(f.take(len), 64 * 1024);
                let mut resp = Response::new(Body::from_stream(stream));
                *resp.status_mut() = StatusCode::PARTIAL_CONTENT;
                let h = resp.headers_mut();
                if let Ok(v) = HeaderValue::from_str(ctype) { h.insert(CONTENT_TYPE, v); }
                if let Ok(v) = HeaderValue::from_str(&disp_hdr) { h.insert(CONTENT_DISPOSITION, v); }
                h.insert(ACCEPT_RANGES, HeaderValue::from_static("bytes"));
                if let Ok(v) = HeaderValue::from_str(&format!("bytes {start}-{end}/{total}")) { h.insert(CONTENT_RANGE, v); }
                if let Ok(v) = HeaderValue::from_str(&len.to_string()) { h.insert(CONTENT_LENGTH, v); }
                return resp;
            }
        }
    }

    let stream = ReaderStream::with_capacity(f, 64 * 1024);
    let mut resp = Response::new(Body::from_stream(stream));
    *resp.status_mut() = StatusCode::OK;
    let h = resp.headers_mut();
    if let Ok(v) = HeaderValue::from_str(ctype) { h.insert(CONTENT_TYPE, v); }
    if let Ok(v) = HeaderValue::from_str(&disp_hdr) { h.insert(CONTENT_DISPOSITION, v); }
    h.insert(ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    if let Ok(v) = HeaderValue::from_str(&total.to_string()) { h.insert(CONTENT_LENGTH, v); }
    resp
}

fn spawn_transcode(state: Arc<AppState>, id: String, tid: String, rel: String, now: DateTime<Utc>) {
    if !TRANSCODING.insert(id.clone()) {
        return;
    }
    tokio::spawn(async move {
        let _guard = scopeguard_remove(&id);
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
                        .args(["-vf", &format!("scale='trunc(min({scale},iw)/2)*2':-2"), "-pix_fmt", "yuv420p", "-c:v", "libx264", "-preset", "veryfast", "-crf", &crf, "-c:a", "aac", "-b:a", &ab, "-movflags", "+faststart"])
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
        let _ = state
            .db
            .update_doc_with(&state.db.files_ks, "storage_items", &id, |old| {
                if old.get_str("tid").ok() != Some(tid.as_str()) || old.get_bool("is_delete").unwrap_or(false) {
                    return Ok(None);
                }
                let mut next = old.clone();
                if !med_rel.is_empty() { next.insert("med", &med_rel); }
                if !low_rel.is_empty() { next.insert("low", &low_rel); }
                Ok(Some((next, ())))
            })
            .await;
    });
}

struct TranscodeGuard(String);
impl Drop for TranscodeGuard {
    fn drop(&mut self) { TRANSCODING.remove(&self.0); }
}
fn scopeguard_remove(id: &str) -> TranscodeGuard { TranscodeGuard(id.to_string()) }

/// Background cleaner removing abandoned chunked uploads older than 24 hours.
pub fn spawn_upload_cleaner(state: Arc<AppState>) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(120)).await;
        loop {
            let cutoff_ms = Utc::now().timestamp_millis() - UPLOAD_LIFE_SECS * 1000;
            let c_hi = encode_datetime_key(BsonDateTime::from_millis(cutoff_ms));
            if let Ok(rows) = state.db.query_idx_docs_bucketed(&state.db.files_ks, "storage_uploads", "at_1", None, Some(c_hi), Some(100)).await {
                for (d, _) in rows {
                    let id = d.get_str("_id").unwrap_or_default();
                    let tid = d.get_str("tid").unwrap_or_default();
                    let rel = d.get_str("path").unwrap_or_default();
                    if valid_upload(tid, rel) {
                        let _ = tokio::fs::remove_file(upload_path(&state.cfg, rel)).await;
                    }
                    let _ = state.db.delete_doc(&state.db.files_ks, "storage_uploads", id).await;
                }
            }
            tokio::time::sleep(Duration::from_secs(1800)).await;
        }
    });
}
