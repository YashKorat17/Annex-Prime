use std::cmp::Ordering;
use std::path::Path;
use std::sync::{Arc, LazyLock};
use std::time::{Instant, SystemTime};

use axum::body::Body;
use axum::extract::{Path as AxPath, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS};
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use bson::Bson;
use chrono::{DateTime, Utc};
use dashmap::DashMap;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::auth::fail_resp;
use crate::handlers::AppState;
use crate::ops::ok_val;
use crate::records_ext::{gbool, gi64, gstr};

const MAX_FIRMS: usize = 5;

const FEATURE_LIST: &[(&str, &str)] = &[
    ("customers", "Parties"),
    ("products", "Products"),
    ("racks", "Racks"),
    ("invoices", "Invoices"),
    ("retail", "Retail bills"),
    ("estimates", "Estimates"),
    ("orders", "Orders"),
    ("payments", "Payments"),
    ("expenses", "Expenses"),
    ("commodities", "Metal stock"),
    ("employees", "Employees"),
    ("works", "Works"),
    ("wages", "Wages"),
    ("melting", "Melting"),
    ("scanner", "Scanner"),
    ("printing", "AnnexOne Desktop"),
    ("instant", "Instant print"),
    ("layouts", "Custom layouts"),
    ("scale", "Scale reading"),
    ("barcode", "Barcode generator"),
    ("links", "Payment links"),
    ("reminders", "Reminders"),
    ("planner", "Planner"),
    ("storage", "Storage"),
    ("aes", "AES"),
    ("care", "Customer care"),
    ("team", "Team"),
    ("firms", "Multiple companies"),
    ("ai", "AnnexOne AI"),
    ("liveRate", "Live MCX rates"),
];

static SITE_CACHE: LazyLock<tokio::sync::RwLock<Option<(Value, Instant)>>> =
    LazyLock::new(|| tokio::sync::RwLock::new(None));
static SUMS_CACHE: LazyLock<DashMap<String, (u64, SystemTime, String)>> = LazyLock::new(DashMap::new);

pub fn valid_installer_name(name: &str) -> bool {
    if name.is_empty() || name.len() > 160 || name.contains('/') || name.contains('\\') || name.contains("..") {
        return false;
    }
    let lower = name.to_ascii_lowercase();
    if !(lower.ends_with(".msi") || lower.ends_with(".exe")) {
        return false;
    }
    let mut chars = name.chars();
    let Some(first) = chars.next() else { return false };
    if !first.is_ascii_alphanumeric() {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '.' | '_' | '-'))
}

pub fn extract_semver(s: &str) -> Option<(String, usize, usize)> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            let mut parts = 0;
            let mut ok = true;
            loop {
                let ps = i;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                if i == ps {
                    ok = false;
                    break;
                }
                parts += 1;
                if parts == 3 {
                    break;
                }
                if i < bytes.len() && bytes[i] == b'.' {
                    i += 1;
                } else {
                    ok = false;
                    break;
                }
            }
            if ok && parts == 3 {
                return Some((s[start..i].to_string(), start, i));
            }
        }
        i += 1;
    }
    None
}

fn cmp_semver(a: &str, b: &str) -> Ordering {
    let parse = |s: &str| -> Option<[u32; 3]> {
        let mut it = s.split('.');
        Some([
            it.next()?.parse().ok()?,
            it.next()?.parse().ok()?,
            it.next()?.parse().ok()?,
        ])
    };
    match (parse(a), parse(b)) {
        (Some(x), Some(y)) => x.cmp(&y),
        (Some(_), None) => Ordering::Greater,
        (None, Some(_)) => Ordering::Less,
        (None, None) => Ordering::Equal,
    }
}

pub async fn file_sha256_cached(path: &Path, size: u64, mtime: SystemTime) -> std::io::Result<String> {
    let key = path.to_string_lossy().into_owned();
    if let Some(entry) = SUMS_CACHE.get(&key) {
        if entry.0 == size && entry.1 == mtime {
            return Ok(entry.2.clone());
        }
    }
    let data = tokio::fs::read(path).await?;
    let sum = hex::encode(Sha256::digest(&data));
    SUMS_CACHE.insert(key, (size, mtime, sum.clone()));
    Ok(sum)
}

pub fn invalidate_sum_cache(path: &Path) {
    SUMS_CACHE.remove(&path.to_string_lossy().into_owned());
}

pub async fn invalidate_site_cache() {
    *SITE_CACHE.write().await = None;
}

/// GET /api/public/site
pub async fn site_info(State(state): State<Arc<AppState>>) -> Response {
    if let Some((ref val, until)) = *SITE_CACHE.read().await {
        if Instant::now() < until {
            let mut r = ok_val(StatusCode::OK, "Site", val.clone());
            r.headers_mut()
                .insert(CACHE_CONTROL, HeaderValue::from_static("public, max-age=5"));
            return r;
        }
    }
    let plans_page = state
        .db
        .get_doc(&state.db.main_ks, "meta", "site")
        .await
        .ok()
        .flatten()
        .is_some_and(|(d, _)| gbool(&d, "plans"));
    let val = json!({ "plansPage": plans_page });
    *SITE_CACHE.write().await = Some((val.clone(), Instant::now() + std::time::Duration::from_secs(15)));
    let mut r = ok_val(StatusCode::OK, "Site", val);
    r.headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("public, max-age=5"));
    r
}

/// GET /api/public/plans
pub async fn site_plans(State(state): State<Arc<AppState>>) -> Response {
    let rows = match state.db.scan_col_docs(&state.db.main_ks, "plans").await {
        Ok(r) => r,
        Err(e) => {
            tracing::error!("site_plans: {e}");
            return fail_resp(500, "Could not load plans");
        }
    };
    let mut open = true;
    let mut active_plans: Vec<(i64, String, Value)> = Vec::new();
    for (d, _) in rows {
        if gbool(&d, "dflt") {
            open = false;
        }
        if !gbool(&d, "on") {
            continue;
        }
        let price = gi64(&d, "price");
        let name = gstr(&d, "name");
        let features: Vec<String> = d
            .get_array("feat")
            .map(|a| a.iter().filter_map(Bson::as_str).map(ToString::to_string).collect())
            .unwrap_or_default();
        active_plans.push((
            price,
            name.clone(),
            json!({
                "id": gstr(&d, "_id"),
                "name": name,
                "about": gstr(&d, "about"),
                "pricePaise": price,
                "days": gi64(&d, "days"),
                "features": features,
                "maxUsers": gi64(&d, "m_u"),
                "maxCompanies": gi64(&d, "m_f"),
                "storageMb": gi64(&d, "st_mb"),
                "default": gbool(&d, "dflt"),
            }),
        ));
    }
    active_plans.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let out: Vec<Value> = active_plans.into_iter().map(|(_, _, v)| v).collect();
    let features_json: Vec<Value> = FEATURE_LIST
        .iter()
        .map(|(k, label)| json!({ "key": k, "label": label }))
        .collect();
    let mut r = ok_val(
        StatusCode::OK,
        &format!("{} plans", out.len()),
        json!({
            "plans": out,
            "features": features_json,
            "maxCompanies": MAX_FIRMS,
            "open": open,
        }),
    );
    r.headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    r
}

/// GET /api/public/downloads
pub async fn site_downloads(State(state): State<Arc<AppState>>) -> Response {
    let dir = Path::new(&state.cfg.download_dir);
    let mut entries = match tokio::fs::read_dir(dir).await {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let mut r = ok_val(StatusCode::OK, "0 downloads", Vec::<Value>::new());
            r.headers_mut()
                .insert(CACHE_CONTROL, HeaderValue::from_static("no-cache"));
            return r;
        }
        Err(_) => return fail_resp(500, "The downloads could not be read"),
    };

    let mut out: Vec<(String, String, i64, Value)> = Vec::new();
    while let Ok(Some(entry)) = entries.next_entry().await {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !valid_installer_name(&name) {
            continue;
        }
        let Ok(meta) = entry.metadata().await else { continue };
        if !meta.is_file() {
            continue;
        }
        let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        let Ok(sum) = file_sha256_cached(&entry.path(), meta.len(), mtime).await else {
            return fail_resp(500, "The downloads could not be read");
        };
        let kind = Path::new(&name)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let stem = Path::new(&name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&name);
        let (version, base) = if let Some((ver, start, _)) = extract_semver(stem) {
            (ver, &stem[..start])
        } else {
            (String::new(), stem)
        };
        let app = base
            .split(|c: char| matches!(c, '-' | '_' | ' '))
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        let dt: DateTime<Utc> = mtime.into();
        out.push((
            app.clone(),
            version.clone(),
            dt.timestamp_millis(),
            json!({
                "file": name,
                "app": app,
                "version": version,
                "kind": kind,
                "size": meta.len() as i64,
                "sha256": sum,
                "updatedAt": dt.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
                "url": format!("/api/public/downloads/{name}"),
            }),
        ));
    }
    out.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| cmp_semver(&b.1, &a.1))
            .then_with(|| b.2.cmp(&a.2))
    });
    let list: Vec<Value> = out.into_iter().map(|(_, _, _, v)| v).collect();
    let mut r = ok_val(StatusCode::OK, &format!("{} downloads", list.len()), list);
    r.headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    r
}

/// GET /api/public/downloads/{file}
pub async fn site_download(
    State(state): State<Arc<AppState>>,
    AxPath(name): AxPath<String>,
) -> Response {
    if !valid_installer_name(&name) {
        return fail_resp(404, "No such download");
    }
    let path = Path::new(&state.cfg.download_dir).join(&name);
    let Ok(bytes) = tokio::fs::read(&path).await else {
        return fail_resp(404, "No such download");
    };
    let mime = if name.to_ascii_lowercase().ends_with(".msi") {
        "application/x-msi"
    } else {
        "application/octet-stream"
    };
    let mut resp = (StatusCode::OK, Body::from(bytes)).into_response();
    let h = resp.headers_mut();
    h.insert(CONTENT_TYPE, HeaderValue::from_static(mime));
    if let Ok(cd) = HeaderValue::from_str(&format!("attachment; filename=\"{name}\"")) {
        h.insert(CONTENT_DISPOSITION, cd);
    }
    h.insert(CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    h.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    resp
}
