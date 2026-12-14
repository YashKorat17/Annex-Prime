use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::extract::{Multipart, Path as AxPath, Request, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_TYPE};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::Response;
use axum::Json;
use bson::{doc, Bson, Document};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;
use tokio_util::io::ReaderStream;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::auth::fail_resp;
use crate::auth_api::clear_hot_blocks;
use crate::docdb::{encode_str_key, successor};
use crate::handlers::AppState;
use crate::ops::{bson_now_ms, clean_file_name, new_uuid, ok_val, spawn_audit, valid_upload};
use crate::records_ext::{bson_dt_rfc, gbool, gi64, gstr, set_i, set_s};
use crate::root_console::{invalidate_all_access, root_only};
use crate::search::spawn_search_resync;

const MAX_BACKUP_UPLOAD_BYTES: usize = 1024 * 1024 * 1024; // 1 GiB
const MAX_ZIP_ENTRY_BYTES: u64 = 512 * 1024 * 1024; // 512 MiB per JSONL entry
const MAX_UPLOAD_ENTRY_BYTES: u64 = 128 * 1024 * 1024; // 128 MiB per extracted file
const MAX_BACKUP_TOTAL_BYTES: u64 = 8 * 1024 * 1024 * 1024; // 8 GiB total extracted bytes
const MAX_BACKUP_DOCS: u64 = 100_000_000;
const KEEP_AUTO_BACKUPS: usize = 7;

static BACKUP_BUSY: AtomicBool = AtomicBool::new(false);

const NOT_BACKED_UP: &[&str] = &["backups", "mpins"];
const SECRET_KEYS: &[&str] = &["pwd_h", "fpw_h", "pin_h", "pin_n"];

const MAIN_COLS: &[&str] = &[
    "companies",
    "users",
    "customers",
    "products",
    "racks",
    "employees",
    "invoices",
    "estimates",
    "payments",
    "works",
    "expenses",
    "retail",
    "wages",
    "commodities",
    "settlements",
    "audit",
    "notices",
    "signins",
    "product_labels",
    "label_batches",
    "product_label_counts",
    "printing_devices",
    "printing_jobs",
    "printing_layouts",
    "tickets",
    "problems",
    "planners",
    "reminders",
    "melting",
    "pay_links",
    "pay_splits",
    "pay_settlements",
    "plan_orders",
    "plans",
    "subscriptions",
    "blocked_devices",
    "mcx_days",
    "mcx_ticks",
    "mcx_expiries",
    "mcx_quotes",
    "links",
    "web_orders",
    "due_notices",
    "meta",
    "posts",
    "post_views",
    "post_likes",
    "post_tags",
    "follows",
    "biz_blocks",
    "profiles",
    "chats",
    "chat_messages",
];

const FILES_COLS: &[&str] = &[
    "images",
    "printing_files",
    "files",
    "post_uploads",
    "storage_items",
    "storage_uploads",
];

const STATS_COLS: &[&str] = &[
    "ai_predictions",
    "ai_snapshots",
    "ai_patterns",
    "ai_pattern_checks",
    "fc_predictions",
];

struct BusyGuard;

impl BusyGuard {
    fn acquire() -> Option<Self> {
        BACKUP_BUSY
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .ok()
            .map(|_| Self)
    }
}

impl Drop for BusyGuard {
    fn drop(&mut self) {
        BACKUP_BUSY.store(false, Ordering::SeqCst);
    }
}

#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct BackupManifest {
    #[serde(default)]
    version: i32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    scope: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    company_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    company: String,
    #[serde(default)]
    collections: Vec<String>,
    #[serde(default)]
    databases: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    file_collections: Vec<String>,
    #[serde(default)]
    stats_collections: Vec<String>,
    #[serde(default)]
    uploads: Vec<String>,
    #[serde(default)]
    created_at: String,
    #[serde(default)]
    counts: BTreeMap<String, i64>,
}

enum ZipStreamMsg {
    StartFile(String),
    Chunk(Vec<u8>),
    Finish(BackupManifest),
}

enum RestoreEntry {
    DocLine { col: String, line: String },
    UploadDone,
}

fn valid_col_name(col: &str) -> bool {
    !col.is_empty()
        && col.len() <= 44
        && col.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn is_stats_col(col: &str) -> bool {
    STATS_COLS.contains(&col)
}

fn is_files_col(col: &str) -> bool {
    FILES_COLS.contains(&col)
}

fn resolve_target_ks<'a>(state: &'a AppState, col: &str) -> &'a str {
    if is_stats_col(col) {
        &state.db.stats_ks
    } else if is_files_col(col) {
        &state.db.files_ks
    } else {
        &state.db.main_ks
    }
}

fn strip_secret_fields(doc: &mut Document) {
    for k in SECRET_KEYS {
        doc.remove(*k);
    }
}

fn resolve_backup_file(state: &AppState, doc: &Document) -> PathBuf {
    let base = Path::new(&state.cfg.backup_dir);
    let stored = gstr(doc, "file");
    if !stored.is_empty() {
        let p = PathBuf::from(&stored);
        if p.is_file() {
            return p;
        }
    }
    let id = gstr(doc, "_id");
    let whole = gbool(doc, "all");
    let tid = gstr(doc, "tid");
    let candidates = if whole {
        vec![
            base.join("database").join(format!("{id}.zip")),
            base.join(format!("{id}.zip")),
        ]
    } else {
        vec![
            base.join(&tid).join(format!("{id}.zip")),
            base.join(format!("{id}.zip")),
        ]
    };
    for c in candidates {
        if c.is_file() {
            return c;
        }
    }
    if whole {
        base.join("database").join(format!("{id}.zip"))
    } else {
        base.join(&tid).join(format!("{id}.zip"))
    }
}

fn default_backup_path(state: &AppState, id: &str, whole: bool, tid: &str) -> PathBuf {
    let base = Path::new(&state.cfg.backup_dir);
    if whole {
        base.join("database").join(format!("{id}.zip"))
    } else {
        base.join(tid).join(format!("{id}.zip"))
    }
}

fn backup_to_json(d: &Document) -> Value {
    let mut counts = serde_json::Map::new();
    if let Ok(cd) = d.get_document("counts") {
        for (k, v) in cd {
            let n = v.as_i64().or_else(|| v.as_i32().map(i64::from)).unwrap_or(0);
            counts.insert(k.clone(), json!(n));
        }
    }
    json!({
        "id": gstr(d, "_id"),
        "whole": gbool(d, "all"),
        "auto": gbool(d, "auto"),
        "status": gstr(d, "status"),
        "createdAt": bson_dt_rfc(d, "c_at"),
        "createdByName": gstr(d, "by_n"),
        "company": gstr(d, "co_n"),
        "size": gi64(d, "size"),
        "counts": counts,
        "error": gstr(d, "err"),
    })
}

fn clean_rel_upload(raw: &str) -> Option<String> {
    let norm = raw.trim().replace('\\', "/");
    let rel = norm.trim_start_matches('/');
    if rel.is_empty() || rel.contains('\0') {
        return None;
    }
    let mut parts = Vec::new();
    for comp in Path::new(rel).components() {
        match comp {
            Component::Normal(os) => {
                let s = os.to_str()?;
                if s.is_empty() || s.starts_with('.') {
                    return None;
                }
                parts.push(s.to_string());
            }
            _ => return None,
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

fn collect_upload_files(root: &Path, sub_tid: Option<&str>) -> Vec<(String, PathBuf)> {
    fn walk(base: &Path, cur: &Path, out: &mut Vec<(String, PathBuf)>) {
        let Ok(rd) = std::fs::read_dir(cur) else {
            return;
        };
        for ent in rd.flatten() {
            let name = ent.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let p = ent.path();
            if p.is_dir() {
                walk(base, &p, out);
            } else if p.is_file() {
                if let Ok(rel) = p.strip_prefix(base) {
                    let rel_s = rel.to_string_lossy().replace('\\', "/");
                    out.push((rel_s, p));
                }
            }
        }
    }
    let mut out = Vec::new();
    match sub_tid {
        Some(tid) if !tid.is_empty() => {
            let start = root.join(tid);
            if start.is_dir() {
                walk(root, &start, &mut out);
            }
        }
        _ => {
            if root.is_dir() {
                walk(root, root, &mut out);
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

async fn write_backup_zip(
    state: &AppState,
    whole: bool,
    tid: &str,
    co_name: &str,
    dest_path: PathBuf,
) -> anyhow::Result<(i64, Document)> {
    if let Some(parent) = dest_path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let tmp_path = dest_path.with_extension("zip.tmp");
    let _ = tokio::fs::remove_file(&tmp_path).await;

    let mut all_cols = BTreeSet::new();
    for &c in MAIN_COLS.iter().chain(FILES_COLS.iter()).chain(STATS_COLS.iter()) {
        if !NOT_BACKED_UP.contains(&c) {
            all_cols.insert(c.to_string());
        }
    }
    if whole {
        for ks in [&state.db.main_ks, &state.db.files_ks, &state.db.stats_ks] {
            if let Ok(found) = state.db.list_collections(ks).await {
                for c in found {
                    if valid_col_name(&c) && !NOT_BACKED_UP.contains(&c.as_str()) {
                        all_cols.insert(c);
                    }
                }
            }
        }
    }

    let upload_root = PathBuf::from(&state.cfg.upload_dir);
    let sub_tid = if whole { None } else { Some(tid) };
    let upload_root_c = upload_root.clone();
    let sub_tid_owned = sub_tid.map(ToString::to_string);
    let upload_files = tokio::task::spawn_blocking(move || {
        collect_upload_files(&upload_root_c, sub_tid_owned.as_deref())
    })
    .await?;

    let (tx, mut rx) = mpsc::channel::<ZipStreamMsg>(64);
    let tmp_c = tmp_path.clone();
    let upload_list_for_zip = upload_files.clone();
    let writer_handle = tokio::task::spawn_blocking(move || -> anyhow::Result<u64> {
        let f = File::create(&tmp_c)?;
        let bw = BufWriter::with_capacity(256 * 1024, f);
        let mut zw = ZipWriter::new(bw);
        let opts = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .compression_level(Some(1));
        let mut in_entry = false;
        let mut manifest_opt: Option<BackupManifest> = None;

        while let Some(msg) = rx.blocking_recv() {
            match msg {
                ZipStreamMsg::StartFile(name) => {
                    zw.start_file(name, opts)?;
                    in_entry = true;
                }
                ZipStreamMsg::Chunk(bytes) => {
                    if in_entry && !bytes.is_empty() {
                        zw.write_all(&bytes)?;
                    }
                }
                ZipStreamMsg::Finish(manifest) => {
                    manifest_opt = Some(manifest);
                    break;
                }
            }
        }

        let mut buf = [0u8; 64 * 1024];
        for (rel, path) in upload_list_for_zip {
            if let Ok(mut uf) = File::open(&path) {
                zw.start_file(format!("uploads/{rel}"), opts)?;
                loop {
                    let n = uf.read(&mut buf)?;
                    if n == 0 {
                        break;
                    }
                    zw.write_all(&buf[..n])?;
                }
            }
        }

        if let Some(m) = manifest_opt {
            zw.start_file("manifest.json", opts)?;
            let m_bytes = serde_json::to_vec_pretty(&m)?;
            zw.write_all(&m_bytes)?;
        }

        let mut finished = zw.finish()?;
        finished.flush()?;
        Ok(std::fs::metadata(&tmp_c)?.len())
    });

    let mut counts: BTreeMap<String, i64> = BTreeMap::new();
    let mut main_list = Vec::new();
    let mut files_list = Vec::new();
    let mut stats_list = Vec::new();
    let mut all_written = Vec::new();

    for col in &all_cols {
        if is_stats_col(col) {
            stats_list.push(col.clone());
        } else if is_files_col(col) {
            files_list.push(col.clone());
        } else {
            main_list.push(col.clone());
        }
        all_written.push(col.clone());

        if tx
            .send(ZipStreamMsg::StartFile(format!("{col}.jsonl")))
            .await
            .is_err()
        {
            anyhow::bail!("Zip writer channel closed");
        }

        let col_count = Arc::new(std::sync::atomic::AtomicI64::new(0));
        let buf_acc = Arc::new(tokio::sync::Mutex::new(Vec::<u8>::with_capacity(64 * 1024)));
        let ks = resolve_target_ks(state, col);

        if whole {
            let tx_c = tx.clone();
            let count_c = col_count.clone();
            let buf_c = buf_acc.clone();
            state
                .db
                .stream_col_docs_async(ks, col, move |mut doc, _ver| {
                    let tx_c = tx_c.clone();
                    let count_c = count_c.clone();
                    let buf_c = buf_c.clone();
                    async move {
                        strip_secret_fields(&mut doc);
                        let ext = Bson::Document(doc).into_canonical_extjson();
                        let line = serde_json::to_vec(&ext)?;
                        let flush = {
                            let mut guard = buf_c.lock().await;
                            guard.extend_from_slice(&line);
                            guard.push(b'\n');
                            count_c.fetch_add(1, Ordering::Relaxed);
                            if guard.len() >= 32 * 1024 {
                                Some(std::mem::take(&mut *guard))
                            } else {
                                None
                            }
                        };
                        if let Some(chunk) = flush {
                            tx_c.send(ZipStreamMsg::Chunk(chunk))
                                .await
                                .map_err(|_| anyhow::anyhow!("Zip writer aborted"))?;
                        }
                        Ok(())
                    }
                })
                .await?;
        } else {
            let docs = if col == "companies" || col == "profiles" {
                match state.db.get_doc(ks, col, tid).await? {
                    Some(row) => vec![row],
                    None => Vec::new(),
                }
            } else {
                state.db.find_docs_by_tid(ks, col, tid).await?
            };
            let mut guard = buf_acc.lock().await;
            for (mut doc, _) in docs {
                strip_secret_fields(&mut doc);
                let ext = Bson::Document(doc).into_canonical_extjson();
                let line = serde_json::to_vec(&ext)?;
                guard.extend_from_slice(&line);
                guard.push(b'\n');
                col_count.fetch_add(1, Ordering::Relaxed);
                if guard.len() >= 32 * 1024 {
                    let chunk = std::mem::take(&mut *guard);
                    tx.send(ZipStreamMsg::Chunk(chunk))
                        .await
                        .map_err(|_| anyhow::anyhow!("Zip writer aborted"))?;
                }
            }
        }

        let rem = {
            let mut guard = buf_acc.lock().await;
            std::mem::take(&mut *guard)
        };
        if !rem.is_empty() && tx.send(ZipStreamMsg::Chunk(rem)).await.is_err() {
            anyhow::bail!("Zip writer aborted");
        }
        let n = col_count.load(Ordering::Relaxed);
        if n > 0 {
            counts.insert(col.clone(), n);
        }
    }

    let upload_rels: Vec<String> = upload_files.iter().map(|(r, _)| r.clone()).collect();
    if !upload_rels.is_empty() {
        counts.insert("uploads".to_string(), upload_rels.len() as i64);
    }

    let mut databases = BTreeMap::new();
    databases.insert("main".to_string(), main_list);
    databases.insert("files".to_string(), files_list.clone());
    databases.insert("statistics".to_string(), stats_list.clone());

    let manifest = BackupManifest {
        version: if whole { 5 } else { 3 },
        scope: if whole { "all" } else { "company" }.to_string(),
        company_id: if whole { String::new() } else { tid.to_string() },
        company: if whole { String::new() } else { co_name.to_string() },
        collections: all_written,
        databases,
        file_collections: files_list,
        stats_collections: stats_list,
        uploads: upload_rels,
        created_at: Utc::now().to_rfc3339(),
        counts: counts.clone(),
    };

    if tx.send(ZipStreamMsg::Finish(manifest)).await.is_err() {
        let _ = tokio::fs::remove_file(&tmp_path).await;
        anyhow::bail!("Failed finalizing backup zip");
    }

    let size = match writer_handle.await? {
        Ok(len) => len,
        Err(e) => {
            let _ = tokio::fs::remove_file(&tmp_path).await;
            return Err(e);
        }
    };

    tokio::fs::rename(&tmp_path, &dest_path).await?;

    let mut counts_doc = Document::new();
    for (k, v) in counts {
        set_i(&mut counts_doc, &k, v);
    }
    Ok((size as i64, counts_doc))
}

async fn run_one_backup(
    state: Arc<AppState>,
    id: String,
    whole: bool,
    tid: String,
    co_name: String,
    dest_path: PathBuf,
) -> Result<(i64, Document), String> {
    match write_backup_zip(&state, whole, &tid, &co_name, dest_path.clone()).await {
        Ok((size, counts)) => {
            let _ = state
                .db
                .update_doc_with(&state.db.main_ks, "backups", &id, |old| {
                    let mut next = old.clone();
                    set_s(&mut next, "status", "ready");
                    set_i(&mut next, "size", size);
                    next.insert("counts", counts.clone());
                    next.remove("err");
                    Ok(Some((next, ())))
                })
                .await;
            state.redis.publish_changed(&tid, "backups", "", false);
            Ok((size, counts))
        }
        Err(e) => {
            let msg = format!("{e:#}");
            let _ = tokio::fs::remove_file(&dest_path).await;
            let _ = tokio::fs::remove_file(dest_path.with_extension("zip.tmp")).await;
            let _ = state
                .db
                .update_doc_with(&state.db.main_ks, "backups", &id, |old| {
                    let mut next = old.clone();
                    set_s(&mut next, "status", "failed");
                    set_s(&mut next, "err", &msg);
                    Ok(Some((next, ())))
                })
                .await;
            state.redis.publish_changed(&tid, "backups", "", false);
            Err(msg)
        }
    }
}

/// GET /api/backups
pub async fn list_backups(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = root_only(&state, &headers, None).await {
        return r;
    }
    let docs = match state
        .db
        .query_idx_docs_bucketed_ex(
            &state.db.main_ks,
            "backups",
            "c_at_-1",
            None,
            None,
            true,
            Some(200),
        )
        .await
    {
        Ok(d) => d,
        Err(e) => {
            tracing::warn!("list_backups query failed: {e:#}");
            return fail_resp(500, "Could not load backups");
        }
    };
    let out: Vec<Value> = docs.into_iter().map(|(d, _)| backup_to_json(&d)).collect();
    ok_val(StatusCode::OK, "OK", out)
}

async fn handle_upload_backup(
    state: Arc<AppState>,
    actor: crate::auth::AuthedActor,
    root_tid: String,
    req: Request,
) -> Response {
    let mut multipart = match <Multipart as axum::extract::FromRequest<Arc<AppState>>>::from_request(req, &state).await {
        Ok(m) => m,
        Err(_) => return fail_resp(400, "Choose a backup .zip file to upload"),
    };

    let id = new_uuid();
    let dest = default_backup_path(&state, &id, true, &root_tid);
    if let Some(parent) = dest.parent() {
        if tokio::fs::create_dir_all(parent).await.is_err() {
            return fail_resp(500, "Could not prepare backup folder");
        }
    }
    let tmp = dest.with_extension("zip.tmp");
    let mut got_file = false;
    let mut orig_name = String::new();
    let mut written: usize = 0;

    loop {
        let mut field = match multipart.next_field().await {
            Ok(Some(f)) => f,
            Ok(None) => break,
            Err(_) => {
                let _ = tokio::fs::remove_file(&tmp).await;
                return fail_resp(400, "Could not read backup upload");
            }
        };
        if field.name().unwrap_or("") != "file" {
            continue;
        }
        orig_name = clean_file_name(field.file_name().unwrap_or("backup.zip"));
        let mut out_file = match tokio::fs::File::create(&tmp).await {
            Ok(f) => f,
            Err(_) => return fail_resp(500, "Could not save uploaded backup"),
        };
        while let Some(chunk) = match field.chunk().await {
            Ok(c) => c,
            Err(_) => {
                let _ = tokio::fs::remove_file(&tmp).await;
                return fail_resp(400, "Upload connection interrupted");
            }
        } {
            written = written.saturating_add(chunk.len());
            if written > MAX_BACKUP_UPLOAD_BYTES {
                let _ = tokio::fs::remove_file(&tmp).await;
                return fail_resp(413, "Backup zip exceeds 1 GiB limit");
            }
            if out_file.write_all(&chunk).await.is_err() {
                let _ = tokio::fs::remove_file(&tmp).await;
                return fail_resp(500, "Could not write uploaded backup");
            }
        }
        if out_file.flush().await.is_err() {
            let _ = tokio::fs::remove_file(&tmp).await;
            return fail_resp(500, "Could not flush uploaded backup");
        }
        got_file = true;
        break;
    }

    if !got_file || written == 0 {
        let _ = tokio::fs::remove_file(&tmp).await;
        return fail_resp(400, "Choose a backup .zip file to upload");
    }

    let tmp_c = tmp.clone();
    let inspected = tokio::task::spawn_blocking(move || -> anyhow::Result<(bool, String, BTreeMap<String, i64>)> {
        let f = File::open(&tmp_c)?;
        let mut zip = ZipArchive::new(BufReader::new(f))?;
        let mut whole = true;
        let mut co_name = String::new();
        let mut counts = BTreeMap::new();
        let mut has_manifest = false;
        {
            if let Ok(mf) = zip.by_name("manifest.json") {
                has_manifest = true;
                let mut text = String::new();
                mf.take(4 * 1024 * 1024).read_to_string(&mut text)?;
                if let Ok(m) = serde_json::from_str::<BackupManifest>(&text) {
                    if !m.company_id.is_empty() || m.scope == "company" || m.version == 3 {
                        whole = false;
                        co_name = m.company;
                    }
                    counts = m.counts;
                }
            }
        }
        if !has_manifest {
            let mut has_jsonl = false;
            for i in 0..zip.len() {
                if let Ok(ent) = zip.by_index(i) {
                    if ent.name().ends_with(".jsonl") {
                        has_jsonl = true;
                        break;
                    }
                }
            }
            if !has_jsonl {
                anyhow::bail!("This zip is not an AnnexOne backup");
            }
        }
        Ok((whole, co_name, counts))
    })
    .await;

    let Ok(Ok((whole, co_name, counts_map))) = inspected else {
        let _ = tokio::fs::remove_file(&tmp).await;
        return fail_resp(400, "This file is not a valid AnnexOne backup .zip");
    };

    if tokio::fs::rename(&tmp, &dest).await.is_err() {
        let _ = tokio::fs::remove_file(&tmp).await;
        return fail_resp(500, "Could not finalize uploaded backup");
    }

    let mut counts_doc = Document::new();
    for (k, v) in counts_map {
        set_i(&mut counts_doc, &k, v);
    }

    let doc = doc! {
        "_id": &id,
        "tid": &root_tid,
        "all": whole,
        "auto": false,
        "status": "ready",
        "c_at": bson_now_ms(),
        "by": &actor.user_id,
        "by_n": &actor.name,
        "co_n": &co_name,
        "size": written as i64,
        "counts": counts_doc,
        "file": dest.to_string_lossy().as_ref(),
    };
    if state
        .db
        .insert_doc(&state.db.main_ks, "backups", &id, &doc)
        .await
        .is_err()
    {
        let _ = tokio::fs::remove_file(&dest).await;
        return fail_resp(500, "Could not save backup record");
    }

    state.redis.publish_changed(&root_tid, "backups", "", false);
    let _ = orig_name;
    spawn_audit(
        &state.db,
        &actor,
        "uploaded backup",
        "backups",
        &id,
        &co_name,
        "POST",
        "/api/backups",
        None::<&Value>,
        Some(&backup_to_json(&doc)),
    );
    ok_val(StatusCode::CREATED, "Backup uploaded", backup_to_json(&doc))
}

/// POST /api/backups (JSON `{scope}` starts background backup; multipart uploads a `.zip`).
pub async fn add_backup(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    req: Request,
) -> Response {
    let (actor, _u, root_tid) = match root_only(&state, &headers, Some(Method::POST)).await {
        Ok(v) => v,
        Err(r) => return r,
    };

    let ct = headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if ct.contains("multipart/form-data") {
        return handle_upload_backup(state, actor, root_tid, req).await;
    }

    let _guard = match BusyGuard::acquire() {
        Some(g) => g,
        None => return fail_resp(409, "A backup or restore is already running"),
    };

    let bytes = match axum::body::to_bytes(req.into_body(), 64 * 1024).await {
        Ok(b) => b,
        Err(_) => return fail_resp(400, "Invalid request body"),
    };
    let body: Value = if bytes.is_empty() {
        json!({})
    } else {
        serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({}))
    };
    let scope = body.get("scope").and_then(Value::as_str).unwrap_or("all");
    let whole = scope != "company";
    let co_name = if whole {
        String::new()
    } else {
        state
            .db
            .get_doc(&state.db.main_ks, "companies", &root_tid)
            .await
            .ok()
            .flatten()
            .map(|(c, _)| gstr(&c, "name"))
            .unwrap_or_default()
    };

    let id = new_uuid();
    let dest = default_backup_path(&state, &id, whole, &root_tid);
    let doc = doc! {
        "_id": &id,
        "tid": &root_tid,
        "all": whole,
        "auto": false,
        "status": "running",
        "c_at": bson_now_ms(),
        "by": &actor.user_id,
        "by_n": &actor.name,
        "co_n": &co_name,
        "file": dest.to_string_lossy().as_ref(),
    };
    if let Err(e) = state
        .db
        .insert_doc(&state.db.main_ks, "backups", &id, &doc)
        .await
    {
        tracing::error!("insert backup failed: {e:#}");
        return fail_resp(500, "Could not start backup");
    }

    let st_c = state.clone();
    let id_c = id.clone();
    let tid_c = root_tid.clone();
    let co_c = co_name.clone();
    tokio::spawn(async move {
        let _hold = _guard;
        let _ = run_one_backup(st_c, id_c, whole, tid_c, co_c, dest).await;
    });

    spawn_audit(
        &state.db,
        &actor,
        "started backup",
        "backups",
        &id,
        &co_name,
        "POST",
        "/api/backups",
        None::<&Value>,
        Some(&backup_to_json(&doc)),
    );
    ok_val(StatusCode::ACCEPTED, "Backup started", backup_to_json(&doc))
}

/// GET /api/backups/{id}
pub async fn download_backup(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(id): AxPath<String>,
) -> Response {
    if let Err(r) = root_only(&state, &headers, None).await {
        return r;
    }
    let Some((doc, _)) = state
        .db
        .get_doc(&state.db.main_ks, "backups", &id)
        .await
        .ok()
        .flatten()
    else {
        return fail_resp(404, "Backup not found");
    };
    if gstr(&doc, "status") != "ready" {
        return fail_resp(409, "Backup is not ready yet");
    }
    let path = resolve_backup_file(&state, &doc);
    let Ok(file) = tokio::fs::File::open(&path).await else {
        return fail_resp(404, "Backup file not found on disk");
    };
    let len = file.metadata().await.map(|m| m.len()).unwrap_or(0);
    let stamp = bson_dt_rfc(&doc, "c_at")
        .unwrap_or_else(|| "backup".into())
        .chars()
        .take(10)
        .collect::<String>();
    let fname = format!("annexone-backup-{stamp}-{}.zip", &id[..id.len().min(8)]);
    let mut resp = Response::new(Body::from_stream(ReaderStream::new(file)));
    resp.headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/zip"));
    resp.headers_mut().insert(
        CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    if len > 0 {
        if let Ok(hv) = HeaderValue::from_str(&len.to_string()) {
            resp.headers_mut().insert(CONTENT_LENGTH, hv);
        }
    }
    if let Ok(hv) = HeaderValue::from_str(&format!("attachment; filename=\"{fname}\"")) {
        resp.headers_mut().insert(CONTENT_DISPOSITION, hv);
    }
    resp
}

/// DELETE /api/backups/{id}
pub async fn delete_backup(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(id): AxPath<String>,
) -> Response {
    let (actor, _u, root_tid) = match root_only(&state, &headers, Some(Method::DELETE)).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    let Some((doc, _)) = state
        .db
        .get_doc(&state.db.main_ks, "backups", &id)
        .await
        .ok()
        .flatten()
    else {
        return fail_resp(404, "Backup not found");
    };
    if gstr(&doc, "status") == "running" {
        return fail_resp(409, "Cannot delete a running backup");
    }
    let path = resolve_backup_file(&state, &doc);
    let _ = tokio::fs::remove_file(&path).await;
    if let Err(e) = state.db.delete_doc(&state.db.main_ks, "backups", &id).await {
        tracing::error!("delete_backup failed: {e:#}");
        return fail_resp(500, "Could not delete backup");
    }
    state.redis.publish_changed(&root_tid, "backups", "", false);
    spawn_audit(
        &state.db,
        &actor,
        "deleted backup",
        "backups",
        &id,
        &gstr(&doc, "co_n"),
        "DELETE",
        &format!("/api/backups/{id}"),
        Some(&backup_to_json(&doc)),
        None::<&Value>,
    );
    ok_val(StatusCode::OK, "Backup deleted", json!({ "id": id }))
}

fn entry_col_from_name(name: &str) -> Option<(String, Option<&'static str>)> {
    if !name.ends_with(".jsonl") || name.contains('/') {
        return None;
    }
    let stem = name.strip_suffix(".jsonl")?;
    if let Some(c) = stem.strip_prefix("files__") {
        valid_col_name(c).then(|| (c.to_string(), Some("files")))
    } else if let Some(c) = stem.strip_prefix("statistics__") {
        valid_col_name(c).then(|| (c.to_string(), Some("statistics")))
    } else {
        valid_col_name(stem).then(|| (stem.to_string(), None))
    }
}

/// POST /api/backups/{id}/restore
pub async fn restore_backup(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(id): AxPath<String>,
    body: Option<Json<Value>>,
) -> Response {
    let (actor, root_user, root_tid) = match root_only(&state, &headers, Some(Method::POST)).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    let confirm = body
        .as_ref()
        .and_then(|Json(v)| v.get("confirm").and_then(Value::as_str))
        .unwrap_or("");
    if confirm != "RESTORE" {
        return fail_resp(400, "Type RESTORE to confirm");
    }
    let _guard = match BusyGuard::acquire() {
        Some(g) => g,
        None => return fail_resp(409, "A backup or restore is already running"),
    };

    let Some((doc, _)) = state
        .db
        .get_doc(&state.db.main_ks, "backups", &id)
        .await
        .ok()
        .flatten()
    else {
        return fail_resp(404, "Backup not found");
    };
    if gstr(&doc, "status") != "ready" {
        return fail_resp(409, "Only ready backups can be restored");
    }
    let whole = gbool(&doc, "all");
    let backup_tid = gstr(&doc, "tid");
    if !whole && backup_tid.is_empty() {
        return fail_resp(400, "This company backup has no company id");
    }
    let zip_path = resolve_backup_file(&state, &doc);
    if !zip_path.is_file() {
        return fail_resp(404, "Backup file is missing from storage");
    }

    // Create a safety backup of the whole database first before touching any collection.
    let safety_id = new_uuid();
    let safety_path = default_backup_path(&state, &safety_id, true, &root_tid);
    let safety_doc = doc! {
        "_id": &safety_id,
        "tid": &root_tid,
        "all": true,
        "auto": false,
        "status": "running",
        "c_at": bson_now_ms(),
        "by": &actor.user_id,
        "by_n": &actor.name,
        "co_n": "Pre-restore safety backup",
        "file": safety_path.to_string_lossy().as_ref(),
    };
    if state
        .db
        .insert_doc(&state.db.main_ks, "backups", &safety_id, &safety_doc)
        .await
        .is_err()
    {
        return fail_resp(500, "Could not create pre-restore safety backup");
    }
    if let Err(err_msg) = run_one_backup(
        state.clone(),
        safety_id,
        true,
        root_tid.clone(),
        "Pre-restore safety backup".to_string(),
        safety_path,
    )
    .await
    {
        tracing::error!("Pre-restore safety backup failed: {err_msg}");
        return fail_resp(500, "Pre-restore safety backup failed; nothing was changed");
    }

    // Snapshot preserved secrets and root identity before modifying collections.
    let mut kept_secrets: HashMap<(&'static str, String), Document> = HashMap::new();
    for col in ["users", "companies"] {
        let mut snap: Vec<(String, Document)> = Vec::new();
        let _ = state
            .db
            .stream_col_docs_with(&state.db.main_ks, col, |d, _ver| {
                let did = gstr(&d, "_id");
                let mut sec = Document::new();
                for k in SECRET_KEYS {
                    if let Some(v) = d.get(*k) {
                        sec.insert(*k, v.clone());
                    }
                }
                if !did.is_empty() && !sec.is_empty() {
                    snap.push((did, sec));
                }
                Ok(())
            })
            .await;
        for (did, sec) in snap {
            kept_secrets.insert((col, did), sec);
        }
    }
    let preserved_root_company = state
        .db
        .get_doc(&state.db.main_ks, "companies", &root_tid)
        .await
        .ok()
        .flatten()
        .map(|(c, _)| c);
    let preserved_root_meta = state
        .db
        .get_doc(&state.db.main_ks, "meta", "root")
        .await
        .ok()
        .flatten()
        .map(|(m, _)| m);

    // Inspect zip entries and manifest first inside spawn_blocking.
    let zip_c = zip_path.clone();
    let preflight = tokio::task::spawn_blocking(move || -> anyhow::Result<(Option<BackupManifest>, Vec<String>)> {
        let f = File::open(&zip_c)?;
        let mut zip = ZipArchive::new(BufReader::new(f))?;
        let manifest = if let Ok(mf) = zip.by_name("manifest.json") {
            let mut text = String::new();
            mf.take(4 * 1024 * 1024).read_to_string(&mut text)?;
            Some(serde_json::from_str::<BackupManifest>(&text)?)
        } else {
            None
        };
        if let Some(m) = &manifest {
            if m.version != 0 && !matches!(m.version, 1..=5) {
                anyhow::bail!("This backup version cannot be restored");
            }
        }
        let mut cols = Vec::new();
        for i in 0..zip.len() {
            let ent = zip.by_index(i)?;
            if let Some((col, _)) = entry_col_from_name(ent.name()) {
                if !cols.contains(&col) {
                    cols.push(col);
                }
            }
        }
        Ok((manifest, cols))
    })
    .await;

    let (manifest_opt, zip_cols) = match preflight {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => return fail_resp(400, &format!("Invalid backup archive: {e:#}")),
        Err(_) => return fail_resp(500, "Could not inspect backup archive"),
    };

    let mut manifest_db: HashMap<String, String> = HashMap::new();
    if let Some(m) = &manifest_opt {
        for (db_name, col_names) in &m.databases {
            for c in col_names {
                manifest_db.insert(c.clone(), db_name.clone());
            }
        }
        for c in &m.file_collections {
            manifest_db.insert(c.clone(), "files".to_string());
        }
        for c in &m.stats_collections {
            manifest_db.insert(c.clone(), "statistics".to_string());
        }
    }

    let ks_for_restore = |col: &str| -> &str {
        if let Some(db_tag) = manifest_db.get(col) {
            if db_tag == "statistics" {
                return &state.db.stats_ks;
            }
            if db_tag == "files" {
                return &state.db.files_ks;
            }
        }
        resolve_target_ks(&state, col)
    };

    let skip_company_col = |col: &str| -> bool {
        NOT_BACKED_UP.contains(&col)
            || (!whole
                && matches!(
                    col,
                    "users"
                        | "companies"
                        | "plans"
                        | "subscriptions"
                        | "plan_orders"
                        | "pay_splits"
                        | "pay_settlements"
                        | "mcx_days"
                        | "mcx_ticks"
                        | "mcx_expiries"
                        | "mcx_quotes"
                        | "blocked_devices"
                        | "problems"
                        | "audit"
                        | "meta"
                ))
    };

    // Clear target collections cleanly before inserting restored documents.
    let mut cols_to_clear: HashSet<String> = zip_cols.iter().cloned().collect();
    if whole {
        for ks in [&state.db.main_ks, &state.db.files_ks, &state.db.stats_ks] {
            if let Ok(existing) = state.db.list_collections(ks).await {
                cols_to_clear.extend(existing);
            }
        }
    }
    for col in &cols_to_clear {
        if !valid_col_name(col) || skip_company_col(col) {
            continue;
        }
        let ks = ks_for_restore(col);
        if whole {
            if let Err(e) = state.db.ensure_col(ks, col).await {
                tracing::error!("ensure_col {ks}.{col} failed: {e:#}");
                return fail_resp(500, "Restore failed preparing tables");
            }
            if let Err(e) = state.db.clear_col(ks, col).await {
                tracing::error!("clear_col {ks}.{col} failed: {e:#}");
                return fail_resp(500, "Restore failed clearing table");
            }
        } else {
            let tid_cols_ok = state.db.find_docs_by_tid(ks, col, &backup_tid).await;
            if let Ok(existing) = tid_cols_ok {
                for (d, _) in existing {
                    let did = gstr(&d, "_id");
                    if !did.is_empty() {
                        let _ = state.db.delete_doc(ks, col, &did).await;
                    }
                }
            }
        }
    }

    // Stream entries from zip inside spawn_blocking with strict decompressed size/doc caps.
    let (tx, mut rx) = mpsc::channel::<Result<RestoreEntry, String>>(128);
    let zip_read = zip_path.clone();
    let upload_root = PathBuf::from(&state.cfg.upload_dir);
    let scope_tid_filter = if whole { None } else { Some(backup_tid.clone()) };
    let reader_task = tokio::task::spawn_blocking(move || {
        use std::io::BufRead;
        let f = match File::open(&zip_read) {
            Ok(f) => f,
            Err(e) => {
                let _ = tx.blocking_send(Err(format!("Could not open backup zip: {e}")));
                return;
            }
        };
        let mut zip = match ZipArchive::new(BufReader::new(f)) {
            Ok(z) => z,
            Err(e) => {
                let _ = tx.blocking_send(Err(format!("Invalid backup zip: {e}")));
                return;
            }
        };
        let mut total_bytes: u64 = 0;
        let mut total_docs: u64 = 0;
        let mut buf = [0u8; 64 * 1024];

        for i in 0..zip.len() {
            let mut ent = match zip.by_index(i) {
                Ok(e) => e,
                Err(e) => {
                    let _ = tx.blocking_send(Err(format!("Corrupt zip entry: {e}")));
                    return;
                }
            };
            if ent.is_dir() {
                continue;
            }
            let name = ent.name().to_string();

            if let Some(rel_raw) = name.strip_prefix("uploads/") {
                let Some(rel) = clean_rel_upload(rel_raw) else {
                    continue;
                };
                if let Some(req_tid) = &scope_tid_filter {
                    if !valid_upload(req_tid, &rel) {
                        continue;
                    }
                }
                let out_path = upload_root.join(&rel);
                if let Some(parent) = out_path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let tmp_out = out_path.with_extension("restore.tmp");
                let mut wf = match File::create(&tmp_out) {
                    Ok(wf) => wf,
                    Err(e) => {
                        let _ = tx.blocking_send(Err(format!("Upload write failed: {e}")));
                        return;
                    }
                };
                let mut ent_bytes = 0u64;
                loop {
                    let n = match ent.by_ref().take(MAX_UPLOAD_ENTRY_BYTES + 1).read(&mut buf) {
                        Ok(n) => n,
                        Err(e) => {
                            let _ = std::fs::remove_file(&tmp_out);
                            let _ = tx.blocking_send(Err(format!("Zip upload read failed: {e}")));
                            return;
                        }
                    };
                    if n == 0 {
                        break;
                    }
                    ent_bytes += n as u64;
                    total_bytes += n as u64;
                    if ent_bytes > MAX_UPLOAD_ENTRY_BYTES || total_bytes > MAX_BACKUP_TOTAL_BYTES {
                        let _ = std::fs::remove_file(&tmp_out);
                        let _ = tx.blocking_send(Err("Backup exceeds maximum extracted size".into()));
                        return;
                    }
                    if let Err(e) = wf.write_all(&buf[..n]) {
                        let _ = std::fs::remove_file(&tmp_out);
                        let _ = tx.blocking_send(Err(format!("Disk write failed: {e}")));
                        return;
                    }
                }
                if wf.flush().is_err() || std::fs::rename(&tmp_out, &out_path).is_err() {
                    let _ = std::fs::remove_file(&tmp_out);
                    let _ = tx.blocking_send(Err("Upload rename failed".into()));
                    return;
                }
                if tx.blocking_send(Ok(RestoreEntry::UploadDone)).is_err() {
                    return;
                }
                continue;
            }

            if let Some((col, _)) = entry_col_from_name(&name) {
                if NOT_BACKED_UP.contains(&col.as_str()) {
                    continue;
                }
                let limited = BufReader::new(ent.take(MAX_ZIP_ENTRY_BYTES + 1));
                let mut col_bytes: u64 = 0;
                for line_res in limited.lines() {
                    let line = match line_res {
                        Ok(l) => l,
                        Err(e) => {
                            let _ = tx.blocking_send(Err(format!("Failed reading {col}: {e}")));
                            return;
                        }
                    };
                    col_bytes += line.len() as u64 + 1;
                    total_bytes += line.len() as u64 + 1;
                    if col_bytes > MAX_ZIP_ENTRY_BYTES || total_bytes > MAX_BACKUP_TOTAL_BYTES {
                        let _ = tx.blocking_send(Err(format!("{col} exceeds safe size limit")));
                        return;
                    }
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    total_docs += 1;
                    if total_docs > MAX_BACKUP_DOCS {
                        let _ = tx.blocking_send(Err("Backup exceeds maximum document count".into()));
                        return;
                    }
                    if tx
                        .blocking_send(Ok(RestoreEntry::DocLine {
                            col: col.clone(),
                            line: trimmed.to_string(),
                        }))
                        .is_err()
                    {
                        return;
                    }
                }
            }
        }
    });

    let mut restored_docs = 0u64;
    let mut restored_uploads = 0u64;
    while let Some(msg) = rx.recv().await {
        match msg {
            Err(err_msg) => {
                let _ = reader_task.await;
                return fail_resp(400, &err_msg);
            }
            Ok(RestoreEntry::UploadDone) => {
                restored_uploads += 1;
            }
            Ok(RestoreEntry::DocLine { col, line }) => {
                if !valid_col_name(&col) || skip_company_col(&col) {
                    continue;
                }
                let jv: Value = match serde_json::from_str(&line) {
                    Ok(v) => v,
                    Err(e) => {
                        tracing::error!("restore json parse error in {col}: {e}");
                        return fail_resp(400, &format!("Corrupt document in {col}"));
                    }
                };
                let Bson::Document(mut d) = (match Bson::try_from(jv) {
                    Ok(b) => b,
                    Err(e) => {
                        tracing::error!("restore bson decode error in {col}: {e}");
                        return fail_resp(400, &format!("Corrupt BSON in {col}"));
                    }
                }) else {
                    return fail_resp(400, &format!("Non-document line in {col}"));
                };
                let id_val = gstr(&d, "_id");
                if id_val.is_empty() {
                    continue;
                }
                if !whole {
                    let dtid = gstr(&d, "tid");
                    if !dtid.is_empty() && dtid != backup_tid {
                        continue;
                    }
                    if dtid.is_empty() && id_val != backup_tid {
                        continue;
                    }
                }
                if col == "users" {
                    if let Some(sec) = kept_secrets.get(&("users", id_val.clone())) {
                        for (sk, sv) in sec {
                            d.insert(sk, sv.clone());
                        }
                    }
                } else if col == "companies" {
                    if let Some(sec) = kept_secrets.get(&("companies", id_val.clone())) {
                        for (sk, sv) in sec {
                            d.insert(sk, sv.clone());
                        }
                    }
                }
                let ks = ks_for_restore(&col);
                if let Err(e) = state.db.ensure_col(ks, &col).await {
                    tracing::error!("restore ensure_col {ks}.{col} failed: {e:#}");
                    return fail_resp(500, "Restore failed preparing collection");
                }
                if let Err(e) = state.db.upsert_doc_unchecked(ks, &col, &id_val, &d).await {
                    tracing::error!("restore write {ks}.{col}/{id_val} failed: {e:#}");
                    return fail_resp(500, &format!("Restore write failed in {col}"));
                }
                restored_docs += 1;
            }
        }
    }
    let _ = reader_task.await;

    // Ensure root user, root company, and meta["root"] remain intact after a whole-DB restore.
    if whole {
        let mut root_u = root_user.clone();
        if let Some(sec) = kept_secrets.get(&("users", actor.user_id.clone())) {
            for (k, v) in sec {
                root_u.insert(k, v.clone());
            }
        }
        let _ = state.db.ensure_col(&state.db.main_ks, "users").await;
        let _ = state
            .db
            .upsert_doc_unchecked(&state.db.main_ks, "users", &actor.user_id, &root_u)
            .await;
        if let Some(rco) = preserved_root_company {
            let _ = state.db.ensure_col(&state.db.main_ks, "companies").await;
            let _ = state
                .db
                .upsert_doc_unchecked(&state.db.main_ks, "companies", &root_tid, &rco)
                .await;
        }
        if let Some(rmeta) = preserved_root_meta {
            let _ = state.db.ensure_col(&state.db.main_ks, "meta").await;
            let _ = state
                .db
                .upsert_doc_unchecked(&state.db.main_ks, "meta", "root", &rmeta)
                .await;
        }
    }

    // Clear all in-memory and Redis caches and trigger background RediSearch rebuild.
    state.auth.hot_sessions.clear();
    state.auth.hot_users.clear();
    state.auth.hot_companies.clear();
    state.db.invalidate_mcx_exp_cache();
    clear_hot_blocks();
    invalidate_all_access(&state).await;
    spawn_search_resync(state.clone());
    state.redis.publish_changed(&actor.tenant_id, "all", "", true);

    spawn_audit(
        &state.db,
        &actor,
        "restored backup",
        "backups",
        &id,
        &gstr(&doc, "co_n"),
        "POST",
        &format!("/api/backups/{id}/restore"),
        Some(&backup_to_json(&doc)),
        None::<&Value>,
    );
    ok_val(
        StatusCode::OK,
        "Backup restored",
        json!({
            "restoredDocs": restored_docs,
            "restoredUploads": restored_uploads,
        }),
    )
}

/// Spawns daily automatic whole-database backups, keeping the newest 7 successful auto backups.
pub fn spawn_auto_backups(state: Arc<AppState>) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(300)).await;
        loop {
            let now = Utc::now();
            let latest_auto = state
                .db
                .query_idx_docs(
                    &state.db.main_ks,
                    "backups",
                    "auto_1_all_1_status_1_c_at_-1",
                    vec![9, 1],
                    Some(
                        [9u8, 1]
                            .into_iter()
                            .chain(encode_str_key("ready"))
                            .collect(),
                    ),
                    Some(
                        [9u8, 1]
                            .into_iter()
                            .chain(successor(&encode_str_key("ready")).unwrap_or_else(|| vec![0xFF; 4]))
                            .collect(),
                    ),
                    false,
                    true,
                    Some(20),
                )
                .await
                .unwrap_or_default();

            let due = latest_auto
                .first()
                .and_then(|(d, _)| d.get_datetime("c_at").ok())
                .map(|dt| (now.timestamp_millis() - dt.timestamp_millis()) >= 24 * 3600 * 1000)
                .unwrap_or(true);

            if due {
                if let Some(_guard) = BusyGuard::acquire() {
                    let id = new_uuid();
                    let root_tid = state
                        .db
                        .get_doc(&state.db.main_ks, "meta", "root")
                        .await
                        .ok()
                        .flatten()
                        .map(|(m, _)| gstr(&m, "tid"))
                        .unwrap_or_default();
                    let dest = default_backup_path(&state, &id, true, &root_tid);
                    let doc = doc! {
                        "_id": &id,
                        "tid": &root_tid,
                        "all": true,
                        "auto": true,
                        "status": "running",
                        "c_at": bson_now_ms(),
                        "by": "",
                        "by_n": "Automatic",
                        "co_n": "",
                        "file": dest.to_string_lossy().as_ref(),
                    };
                    if state
                        .db
                        .insert_doc(&state.db.main_ks, "backups", &id, &doc)
                        .await
                        .is_ok()
                    {
                        let res = run_one_backup(
                            state.clone(),
                            id.clone(),
                            true,
                            root_tid.clone(),
                            String::new(),
                            dest,
                        )
                        .await;
                        // Only prune older automatic backups if the new backup succeeded (`status == "ready"`).
                        if res.is_ok() {
                            if let Ok(mut list) = state
                                .db
                                .query_idx_docs(
                                    &state.db.main_ks,
                                    "backups",
                                    "auto_1_all_1_status_1_c_at_-1",
                                    vec![9, 1],
                                    Some(
                                        [9u8, 1]
                                            .into_iter()
                                            .chain(encode_str_key("ready"))
                                            .collect(),
                                    ),
                                    Some(
                                        [9u8, 1]
                                            .into_iter()
                                            .chain(successor(&encode_str_key("ready")).unwrap_or_else(|| vec![0xFF; 4]))
                                            .collect(),
                                    ),
                                    false,
                                    true,
                                    Some(50),
                                )
                                .await
                            {
                                list.sort_by(|a, b| {
                                    let ad = a.0.get_datetime("c_at").map(|d| d.timestamp_millis()).unwrap_or(0);
                                    let bd = b.0.get_datetime("c_at").map(|d| d.timestamp_millis()).unwrap_or(0);
                                    bd.cmp(&ad)
                                });
                                for (old, _) in list.into_iter().skip(KEEP_AUTO_BACKUPS) {
                                    let oid = gstr(&old, "_id");
                                    let op = resolve_backup_file(&state, &old);
                                    let _ = tokio::fs::remove_file(&op).await;
                                    let _ = state.db.delete_doc(&state.db.main_ks, "backups", &oid).await;
                                }
                            }
                        }
                    }
                }
            }
            tokio::time::sleep(Duration::from_secs(3600)).await;
        }
    });
}
