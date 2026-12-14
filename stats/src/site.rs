use std::cmp::Ordering;
use std::io::Read as _;
use std::path::Path;
use std::sync::{Arc, LazyLock};
use std::time::{Instant, SystemTime};

use axum::body::Body;
use axum::extract::{Path as AxPath, State};
use axum::http::header::{
    CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use bson::Bson;
use chrono::{DateTime, Utc};
use dashmap::DashMap;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio_util::io::ReaderStream;

use crate::auth::fail_resp;
use crate::handlers::AppState;
use crate::ops::ok_val;
use crate::records_ext::{gbool, gi64, gstr};

const MAX_FIRMS: usize = 5;

pub const FEATURE_LIST: &[(&str, &str, &str, &str)] = &[
    ("invoices", "Invoices", "Sales", "Wholesale invoices, issuing them and turning estimates into them"),
    ("retail", "Retail invoices", "Sales", "Counter bills and the payments taken on them"),
    ("estimates", "Estimates", "Sales", "Quotes that become invoices"),
    ("payments", "Payments", "Sales", "Cash, fine and fine-cut payments"),
    ("orders", "Orders", "Sales", "Customer orders to make or deliver"),
    ("racks", "Racks", "Inventory", "What sits on each rack, low rack alerts"),
    ("processes", "Processes", "Inventory", "Making steps on products and jobs for customers"),
    ("marginer", "Cost marginer", "Inventory", "Product cost estimates and employee costs"),
    ("expenses", "Expenses & Incomes", "Finance", "What the business spends and takes in"),
    ("reminders", "Annex Reminder", "Finance", "Salaries, vendor bills and payments due"),
    ("work", "Employees and works", "Work", "Workers, work given out and work payments"),
    ("aes", "Annex Ecosystem", "Online", "Invoices between companies on AnnexOne"),
    ("care", "Customer care", "Online", "Reports from customers and the safety report"),
    ("ai", "AI insights", "Insights", "Forecasts, reorders and customer scores"),
    ("scanner", "Phone scanner", "Insights", "Scanning products with a phone"),
    ("printing", "AnnexOne Desktop", "Workspace", "Signing a Windows PC in to AnnexOne Desktop, its print queue and printers"),
    ("instant", "Instant Print", "Workspace", "Bills, statements and labels sent to AnnexOne Desktop, printed at once without a dialog"),
    ("layouts", "Print layouts", "Workspace", "Creating and changing print layouts in AnnexOne Desktop's designer"),
    ("scale", "Weighing scale", "Workspace", "A weighing scale on AnnexOne Desktop's COM port, read into forms"),
    ("barcode", "Barcode scanner", "Workspace", "A barcode scanner on AnnexOne Desktop's COM port, read into forms"),
    ("team", "Team members", "Workspace", "People besides the owner who sign in"),
    ("firms", "More companies", "Workspace", "Registering more companies on one account"),
];

pub fn known_feature(key: &str) -> bool {
    FEATURE_LIST.iter().any(|(k, _, _, _)| *k == key)
}

pub fn features_json() -> Vec<Value> {
    FEATURE_LIST
        .iter()
        .map(|(k, label, group, about)| {
            json!({ "key": k, "label": label, "group": group, "about": about })
        })
        .collect()
}

static SITE_CACHE: LazyLock<tokio::sync::RwLock<Option<(Value, Instant)>>> =
    LazyLock::new(|| tokio::sync::RwLock::new(None));
static PLANS_CACHE: LazyLock<tokio::sync::RwLock<Option<(Value, Instant)>>> =
    LazyLock::new(|| tokio::sync::RwLock::new(None));
static DOWNLOADS_CACHE: LazyLock<tokio::sync::RwLock<Option<(Vec<Value>, Instant)>>> =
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
    let path_buf = path.to_path_buf();
    let sum = tokio::task::spawn_blocking(move || -> std::io::Result<String> {
        let mut f = std::fs::File::open(&path_buf)?;
        let mut hasher = Sha256::new();
        let mut buf = [0u8; 65_536];
        loop {
            let n = f.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
        Ok(hex::encode(hasher.finalize()))
    })
    .await
    .map_err(std::io::Error::other)??;
    SUMS_CACHE.insert(key, (size, mtime, sum.clone()));
    Ok(sum)
}

pub fn invalidate_sum_cache(path: &Path) {
    SUMS_CACHE.remove(&path.to_string_lossy().into_owned());
}

pub async fn invalidate_site_cache() {
    *SITE_CACHE.write().await = None;
}

pub async fn invalidate_plans_cache() {
    *PLANS_CACHE.write().await = None;
}

pub async fn invalidate_downloads_cache() {
    *DOWNLOADS_CACHE.write().await = None;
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
    if let Some((ref val, until)) = *PLANS_CACHE.read().await {
        if Instant::now() < until {
            let mut r = ok_val(StatusCode::OK, "Plans", val.clone());
            r.headers_mut()
                .insert(CACHE_CONTROL, HeaderValue::from_static("public, max-age=15"));
            return r;
        }
    }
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
        let max_users = if d.contains_key("m_usr") { gi64(&d, "m_usr") } else { gi64(&d, "m_u") };
        let max_companies = if d.contains_key("m_firm") { gi64(&d, "m_firm") } else { gi64(&d, "m_f") };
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
                "maxUsers": max_users,
                "maxCompanies": max_companies,
                "storageMb": gi64(&d, "st_mb"),
                "default": gbool(&d, "dflt"),
            }),
        ));
    }
    active_plans.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let out: Vec<Value> = active_plans.into_iter().map(|(_, _, v)| v).collect();
    let val = json!({
        "plans": out,
        "features": features_json(),
        "maxCompanies": MAX_FIRMS,
        "open": open,
    });
    *PLANS_CACHE.write().await = Some((val.clone(), Instant::now() + std::time::Duration::from_secs(30)));
    let mut r = ok_val(StatusCode::OK, "Plans", val);
    r.headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("public, max-age=15"));
    r
}

/// GET /api/public/downloads
pub async fn site_downloads(State(state): State<Arc<AppState>>) -> Response {
    if let Some((ref list, until)) = *DOWNLOADS_CACHE.read().await {
        if Instant::now() < until {
            let mut r = ok_val(StatusCode::OK, &format!("{} downloads", list.len()), list.clone());
            r.headers_mut()
                .insert(CACHE_CONTROL, HeaderValue::from_static("no-cache"));
            return r;
        }
    }
    let dir = Path::new(&state.cfg.download_dir);
    let mut entries = match tokio::fs::read_dir(dir).await {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            *DOWNLOADS_CACHE.write().await =
                Some((Vec::new(), Instant::now() + std::time::Duration::from_secs(15)));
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
    *DOWNLOADS_CACHE.write().await =
        Some((list.clone(), Instant::now() + std::time::Duration::from_secs(15)));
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
    let Ok(file) = tokio::fs::File::open(&path).await else {
        return fail_resp(404, "No such download");
    };
    let size = file.metadata().await.map(|m| m.len()).ok();
    let mime = if name.to_ascii_lowercase().ends_with(".msi") {
        "application/x-msi"
    } else {
        "application/octet-stream"
    };
    let stream = ReaderStream::with_capacity(file, 65_536);
    let mut resp = (StatusCode::OK, Body::from_stream(stream)).into_response();
    let h = resp.headers_mut();
    h.insert(CONTENT_TYPE, HeaderValue::from_static(mime));
    if let Some(len) = size {
        if let Ok(lv) = HeaderValue::from_str(&len.to_string()) {
            h.insert(CONTENT_LENGTH, lv);
        }
    }
    if let Ok(cd) = HeaderValue::from_str(&format!("attachment; filename=\"{name}\"")) {
        h.insert(CONTENT_DISPOSITION, cd);
    }
    h.insert(CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    h.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    resp
}
