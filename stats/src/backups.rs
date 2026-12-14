use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::extract::{Multipart, Path as AxPath, State};
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use bson::{doc, Bson, Document};
use chrono::Utc;
use serde_json::{json, Value};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::auth::{
    authenticate_actor_ex, enforce_csrf, fail_resp,
};
use crate::docdb::encode_str_key;
use crate::handlers::AppState;
use crate::ops::{bson_now_ms, new_uuid, ok_val};
use crate::records_ext::{bson_dt_rfc, gbool, gdt_ms, gi64, gstr};
use crate::settings::on_master;

const BACKUP_VERSION: i64 = 5;
const KEEP_AUTO_BACKUPS: usize = 7;
const MAX_BACKUP_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const SECRET_KEYS: &[&str] = &["pwd_h", "pin_h", "pin_n"];

const MAIN_COLS: &[&str] = &[
    "companies", "users", "customers", "products", "racks", "invoices", "retail", "estimates",
    "orders", "payments", "expenses", "commodities", "employees", "works", "wages", "settlements",
    "melting", "reminders", "planners", "audit", "notices", "tickets", "problems",
    "product_labels", "label_batches", "product_label_counts", "printing_devices", "printing_jobs",
    "printing_layouts", "pay_links", "pay_splits", "pay_settlements", "pay_gateways", "plan_orders",
    "plans", "subscriptions", "blocked_devices", "meta", "signins", "storage_items",
];
const FILES_COLS: &[&str] = &["images", "printing_files"];
const STATS_COLS: &[&str] = &["ai_predictions", "ai_snapshots", "mcx_days", "mcx_ticks", "mcx_expiries"];

fn backup_path(cfg_dir: &str, id: &str, whole: bool, tid: &str) -> PathBuf {
    if whole {
        Path::new(cfg_dir).join("database").join(format!("{id}.zip"))
    } else {
        Path::new(cfg_dir).join(tid).join(format!("{id}.zip"))
    }
}

fn require_root_master(
    state: &AppState,
    headers: &HeaderMap,
) -> Option<()> {
    if on_master(state, headers) { Some(()) } else { None }
}

async fn auth_root_backup(
    state: &AppState,
    headers: &HeaderMap,
    csrf_method: Option<Method>,
) -> Result<(crate::auth::AuthedActor, String), Response> {
    if require_root_master(state, headers).is_none() {
        return Err(fail_resp(404, "Not found"));
    }
    let (actor, sess, _) = authenticate_actor_ex(headers, &state.db, &state.redis, &state.auth, true).await?;
    if let Some(m) = csrf_method {
        enforce_csrf(&m, headers, &actor)?;
    }
    let Some((u, _)) = state.db.get_doc(&state.db.main_ks, "users", &actor.user_id).await.ok().flatten() else {
        return Err(fail_resp(404, "Not found"));
    };
    if !gbool(&u, "root") || !sess.master {
        return Err(fail_resp(404, "Not found"));
    }
    if sess.tenant_id != gstr(&u, "tid") {
        return Err(fail_resp(403, "Switch to the company you registered to open backups"));
    }
    Ok((actor, gstr(&u, "tid")))
}

fn strip_secrets(doc: &Document) -> Document {
    let mut out = Document::new();
    for (k, v) in doc {
        if !SECRET_KEYS.contains(&k.as_str()) {
            out.insert(k.clone(), v.clone());
        }
    }
    out
}

fn backup_to_json(d: &Document) -> Value {
    let mut counts = serde_json::Map::new();
    if let Ok(c) = d.get_document("counts") {
        for (k, v) in c {
            let n = match v {
                Bson::Int32(x) => *x as i64,
                Bson::Int64(x) => *x,
                _ => 0,
            };
            counts.insert(k.clone(), json!(n));
        }
    }
    json!({
        "id": gstr(d, "_id"),
        "whole": gbool(d, "all"),
        "auto": gbool(d, "auto"),
        "status": gstr(d, "status"),
        "size": gi64(d, "size"),
        "error": gstr(d, "err"),
        "byName": gstr(d, "by_n"),
        "counts": counts,
        "createdAt": bson_dt_rfc(d, "c_at"),
    })
}

async fn write_backup_zip(state: &AppState, path: &Path) -> anyhow::Result<(BTreeMap<String, i64>, i64)> {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    let tmp = path.with_file_name(format!(".bak-{}.zip", new_uuid()));
    let file = File::create(&tmp)?;
    let mut zw = ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    let mut counts: BTreeMap<String, i64> = BTreeMap::new();
    let mut databases: BTreeMap<String, Vec<String>> = BTreeMap::new();

    for (part, ks, cols) in [
        ("main", state.db.main_ks.as_str(), MAIN_COLS),
        ("files", state.db.files_ks.as_str(), FILES_COLS),
        ("statistics", state.db.stats_ks.as_str(), STATS_COLS),
    ] {
        let mut exported = Vec::new();
        for &col in cols {
            let Ok(rows) = state.db.scan_col_docs(ks, col).await else { continue };
            if rows.is_empty() {
                continue;
            }
            let entry_name = if part == "main" {
                format!("{col}.jsonl")
            } else {
                format!("{part}__{col}.jsonl")
            };
            zw.start_file(&entry_name, opts)?;
            let mut n = 0i64;
            for (d, _) in rows {
                let clean = if matches!(col, "users" | "companies") {
                    strip_secrets(&d)
                } else {
                    d
                };
                let ext_json = Bson::Document(clean).into_relaxed_extjson();
                let line = serde_json::to_vec(&ext_json)?;
                zw.write_all(&line)?;
                zw.write_all(b"\n")?;
                n += 1;
            }
            counts.insert(col.to_string(), n);
            exported.push(col.to_string());
        }
        if !exported.is_empty() {
            databases.insert(part.to_string(), exported);
        }
    }

    let manifest = json!({
        "version": BACKUP_VERSION,
        "database": state.cfg.database,
        "databases": databases,
        "counts": counts,
        "createdAt": Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
    });
    zw.start_file("manifest.json", opts)?;
    zw.write_all(&serde_json::to_vec_pretty(&manifest)?)?;
    zw.finish()?;
    std::fs::rename(&tmp, path)?;
    let size = std::fs::metadata(path)?.len() as i64;
    Ok((counts, size))
}

async fn run_backup_task(state: Arc<AppState>, mut bdoc: Document) {
    let id = gstr(&bdoc, "_id");
    let tid = gstr(&bdoc, "tid");
    let path = backup_path(&state.cfg.backup_dir, &id, gbool(&bdoc, "all"), &tid);
    match write_backup_zip(&state, &path).await {
        Ok((counts, size)) => {
            let mut cd = Document::new();
            for (k, v) in counts {
                cd.insert(k, v);
            }
            bdoc.insert("status", "ready");
            bdoc.insert("size", size);
            bdoc.insert("counts", cd);
        }
        Err(e) => {
            tracing::error!("backup {id} failed: {e}");
            bdoc.insert("status", "failed");
            bdoc.insert("err", "The backup could not be written; see the API log");
        }
    }
    let _ = state.db.upsert_doc_unchecked(&state.db.main_ks, "backups", &id, &bdoc).await;
    state.redis.publish_changed(&tid, "backups", "", false);
}

/// GET /api/backups?limit=
pub async fn list_backups(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    axum::extract::Query(q): axum::extract::Query<crate::settings::LimitQuery>,
) -> Response {
    if let Err(r) = auth_root_backup(&state, &headers, None).await { return r; }
    let limit = q.limit.unwrap_or(crate::records_ext::DEFAULT_LIST_LIMIT).clamp(1, crate::records_ext::MAX_LIST_LIMIT) as usize;
    let mut rows = state.db.scan_col_docs(&state.db.main_ks, "backups").await.unwrap_or_default();
    rows.sort_by(|a, b| gdt_ms(&b.0, "c_at").cmp(&gdt_ms(&a.0, "c_at")));
    let data: Vec<Value> = rows.into_iter().take(limit).map(|(d, _)| backup_to_json(&d)).collect();
    ok_val(StatusCode::OK, &format!("{} backups", data.len()), data)
}

/// POST /api/backups (supports JSON create OR multipart .zip upload)
pub async fn add_backup(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    req: axum::extract::Request,
) -> Response {
    let (actor, root_tid) = match auth_root_backup(&state, &headers, Some(Method::POST)).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    let ct = headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if ct.starts_with("multipart/form-data") {
        let mut mp = match <Multipart as axum::extract::FromRequest<Arc<AppState>>>::from_request(req, &state).await {
            Ok(m) => m,
            Err(_) => return fail_resp(400, "Upload a backup .zip file"),
        };
        return handle_upload_backup(state, actor, root_tid, &mut mp).await;
    }

    let id = new_uuid();
    let now = bson_now_ms();
    let bdoc = doc! {
        "_id": &id,
        "tid": &root_tid,
        "all": true,
        "auto": false,
        "status": "running",
        "by": &actor.user_id,
        "by_n": &actor.name,
        "c_at": now,
    };
    let _ = state.db.insert_doc(&state.db.main_ks, "backups", &id, &bdoc).await;
    let st = state.clone();
    let bd = bdoc.clone();
    tokio::spawn(async move {
        run_backup_task(st, bd).await;
    });
    ok_val(StatusCode::ACCEPTED, "Backup started", backup_to_json(&bdoc))
}

async fn handle_upload_backup(
    state: Arc<AppState>,
    actor: crate::auth::AuthedActor,
    root_tid: String,
    mp: &mut Multipart,
) -> Response {
    let mut file_bytes: Option<Vec<u8>> = None;
    while let Ok(Some(field)) = mp.next_field().await {
        if field.name() == Some("file") {
            match field.bytes().await {
                Ok(b) if !b.is_empty() => file_bytes = Some(b.to_vec()),
                _ => return fail_resp(400, "Upload a backup .zip file"),
            }
        }
    }
    let Some(bytes) = file_bytes else {
        return fail_resp(400, "Upload a backup .zip file");
    };
    let id = new_uuid();
    let path = backup_path(&state.cfg.backup_dir, &id, true, &root_tid);
    if let Some(p) = path.parent() {
        let _ = tokio::fs::create_dir_all(p).await;
    }
    let size = bytes.len() as i64;
    if tokio::fs::write(&path, &bytes).await.is_err() {
        return fail_resp(500, "Could not save the backup file");
    }
    let counts = read_zip_manifest(&path)
        .and_then(|v| v.get("counts").cloned())
        .and_then(|c| c.as_object().cloned())
        .unwrap_or_default();
    let mut cd = Document::new();
    for (k, v) in counts {
        if let Some(n) = v.as_i64() { cd.insert(k, n); }
    }
    let bdoc = doc! {
        "_id": &id,
        "tid": &root_tid,
        "all": true,
        "auto": false,
        "status": "ready",
        "size": size,
        "counts": cd,
        "by": &actor.user_id,
        "by_n": &actor.name,
        "c_at": bson_now_ms(),
    };
    let _ = state.db.insert_doc(&state.db.main_ks, "backups", &id, &bdoc).await;
    ok_val(StatusCode::CREATED, "Backup uploaded", backup_to_json(&bdoc))
}

fn read_zip_manifest(path: &Path) -> Option<Value> {
    let f = File::open(path).ok()?;
    let mut z = ZipArchive::new(f).ok()?;
    let mf = z.by_name("manifest.json").ok()?;
    let mut buf = Vec::new();
    mf.take(4 * 1024 * 1024).read_to_end(&mut buf).ok()?;
    serde_json::from_slice(&buf).ok()
}

/// GET /api/backups/{id}
pub async fn download_backup(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(id): AxPath<String>,
) -> Response {
    if let Err(r) = auth_root_backup(&state, &headers, None).await { return r; }
    let Some((d, _)) = state.db.get_doc(&state.db.main_ks, "backups", &id).await.ok().flatten() else {
        return fail_resp(404, "Backup not found");
    };
    let path = backup_path(&state.cfg.backup_dir, &id, gbool(&d, "all"), &gstr(&d, "tid"));
    let Ok(bytes) = tokio::fs::read(&path).await else {
        return fail_resp(404, "Backup file is missing");
    };
    let mut resp = (StatusCode::OK, Body::from(bytes)).into_response();
    resp.headers_mut().insert(CONTENT_TYPE, HeaderValue::from_static("application/zip"));
    if let Ok(cd) = HeaderValue::from_str(&format!("attachment; filename=\"annexone-{id}.zip\"")) {
        resp.headers_mut().insert(CONTENT_DISPOSITION, cd);
    }
    resp.headers_mut().insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    resp
}

/// POST /api/backups/{id}/restore
pub async fn restore_backup(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(id): AxPath<String>,
) -> Response {
    if let Err(r) = auth_root_backup(&state, &headers, Some(Method::POST)).await { return r; }
    let Some((d, _)) = state.db.get_doc(&state.db.main_ks, "backups", &id).await.ok().flatten() else {
        return fail_resp(404, "Backup not found");
    };
    let path = backup_path(&state.cfg.backup_dir, &id, gbool(&d, "all"), &gstr(&d, "tid"));
    let Ok(f) = File::open(&path) else {
        return fail_resp(404, "Backup file is missing");
    };
    let Ok(mut z) = ZipArchive::new(f) else {
        return fail_resp(400, "Backup zip is invalid");
    };
    let mut total_unpacked = 0u64;
    for i in 0..z.len() {
        if let Ok(ent) = z.by_index(i) {
            total_unpacked = total_unpacked.saturating_add(ent.size());
            if total_unpacked > MAX_BACKUP_BYTES {
                return fail_resp(400, "Backup exceeds maximum unpacked size");
            }
        }
    }

    // Preserve live password/M-Pin hashes before restoring users and companies.
    let mut saved_hashes: BTreeMap<(String, String), Document> = BTreeMap::new();
    for col in ["users", "companies"] {
        if let Ok(rows) = state.db.scan_col_docs(&state.db.main_ks, col).await {
            for (doc_row, _) in rows {
                let mut keep = Document::new();
                for &sk in SECRET_KEYS {
                    if let Some(v) = doc_row.get(sk) {
                        keep.insert(sk, v.clone());
                    }
                }
                if !keep.is_empty() {
                    saved_hashes.insert((col.to_string(), gstr(&doc_row, "_id")), keep);
                }
            }
        }
    }

    let mut restored_counts: BTreeMap<String, i64> = BTreeMap::new();
    let names: Vec<String> = (0..z.len())
        .filter_map(|i| z.by_index(i).ok().map(|e| e.name().to_string()))
        .collect();
    for name in names {
        if !name.ends_with(".jsonl") || name.contains('/') || name.contains('\\') || name.contains("..") {
            continue;
        }
        let stem = name.trim_end_matches(".jsonl");
        let (ks, col) = if let Some(c) = stem.strip_prefix("files__") {
            (&state.db.files_ks, c)
        } else if let Some(c) = stem.strip_prefix("statistics__") {
            (&state.db.stats_ks, c)
        } else {
            (&state.db.main_ks, stem)
        };
        if matches!(col, "backups" | "mpins") {
            continue;
        }
        let Ok(ent) = z.by_name(&name) else { continue };
        let _ = state.db.ensure_col(ks, col).await;
        let _ = state.db.clear_col(ks, col).await;
        let reader = BufReader::new(ent);
        let mut n = 0i64;
        for line in reader.lines().map_while(Result::ok) {
            if line.trim().is_empty() { continue; }
            let Ok(jv) = serde_json::from_str::<Value>(&line) else { continue };
            let Ok(Bson::Document(mut doc_obj)) = Bson::try_from(jv) else { continue };
            let rid = gstr(&doc_obj, "_id");
            if rid.is_empty() { continue; }
            if let Some(keep) = saved_hashes.get(&(col.to_string(), rid.clone())) {
                for (k, v) in keep {
                    doc_obj.insert(k.clone(), v.clone());
                }
            }
            if state.db.upsert_doc_unchecked(ks, col, &rid, &doc_obj).await.is_ok() {
                n += 1;
            }
        }
        restored_counts.insert(col.to_string(), n);
    }
    state.auth.hot_companies.clear();
    state.auth.hot_users.clear();
    ok_val(StatusCode::OK, "Backup restored", json!({ "restored": restored_counts }))
}

/// DELETE /api/backups/{id}
pub async fn delete_backup(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(id): AxPath<String>,
) -> Response {
    if let Err(r) = auth_root_backup(&state, &headers, Some(Method::DELETE)).await { return r; }
    let Some(d) = state.db.delete_doc(&state.db.main_ks, "backups", &id).await.ok().flatten() else {
        return fail_resp(404, "Backup not found");
    };
    let path = backup_path(&state.cfg.backup_dir, &id, gbool(&d, "all"), &gstr(&d, "tid"));
    let _ = tokio::fs::remove_file(path).await;
    ok_val(StatusCode::OK, "Backup deleted", Value::Null)
}

/// Daily automatic backup scheduler keeping the latest `KEEP_AUTO_BACKUPS` archives.
pub fn spawn_auto_backups(state: Arc<AppState>) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(6 * 3600));
        loop {
            tick.tick().await;
            let now_ms = Utc::now().timestamp_millis();
            let mut auto_rows: Vec<Document> = state
                .db
                .query_idx_docs(
                    &state.db.main_ks,
                    "backups",
                    "auto_1_all_1_status_1_c_at_-1",
                    encode_str_key("auto"),
                    None,
                    None,
                    false,
                    false,
                    Some(20),
                )
                .await
                .unwrap_or_default()
                .into_iter()
                .map(|(d, _)| d)
                .collect();
            if auto_rows.is_empty() {
                auto_rows = state
                    .db
                    .scan_col_docs(&state.db.main_ks, "backups")
                    .await
                    .unwrap_or_default()
                    .into_iter()
                    .map(|(d, _)| d)
                    .filter(|d| gbool(d, "auto") && gbool(d, "all") && gstr(d, "status") == "ready")
                    .collect();
                auto_rows.sort_by(|a, b| gdt_ms(b, "c_at").cmp(&gdt_ms(a, "c_at")));
            }
            let due = auto_rows
                .first()
                .map(|d| now_ms - gdt_ms(d, "c_at") > 24 * 3600 * 1000)
                .unwrap_or(true);
            if !due {
                continue;
            }
            let id = new_uuid();
            let bdoc = doc! {
                "_id": &id,
                "tid": "system",
                "all": true,
                "auto": true,
                "status": "running",
                "by_n": "Auto",
                "c_at": bson_now_ms(),
            };
            let _ = state.db.insert_doc(&state.db.main_ks, "backups", &id, &bdoc).await;
            run_backup_task(state.clone(), bdoc).await;
            for old in auto_rows.into_iter().skip(KEEP_AUTO_BACKUPS - 1) {
                let oid = gstr(&old, "_id");
                let _ = state.db.delete_doc(&state.db.main_ks, "backups", &oid).await;
                let _ = tokio::fs::remove_file(backup_path(&state.cfg.backup_dir, &oid, true, "system")).await;
            }
        }
    });
}
