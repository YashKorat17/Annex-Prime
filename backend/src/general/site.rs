//! The public site's data: what the web app's /plans and /downloads pages show anyone, signed in or not. The plans are
//! the ones root made in the root console (root.rs → Plans) and left on; the downloads are the installers in DOWNLOAD_DIR
//! (AnnexOne Desktop's .msi, which root uploads in the root console, or scripts/Build-PrinterMsi.ps1 puts there). A backup of the
//! files holds them too, so they come along to another server (backup.rs). Nothing the two pages ask reads a session; the public
//! rate limit covers both.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::SystemTime;

use axum::http::{header, HeaderValue};
use bson::doc;
use parking_lot::Mutex;
use regex::Regex;
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};

use super::auth::is_root;
use super::files::serve_content;
use super::plans::FEATURES;
use super::util::now;
use super::web::{fail, ok, Ctx, Res};
use super::{audit, A};
use crate::db::{DbError, FindOpts};
use crate::m::Time;
use crate::mdl::Plan;
use crate::model;

/// MAX_FIRMS is how many companies an account may run.
const MAX_FIRMS: i64 = 5;
const MAX_INSTALLER: u64 = 1 << 30;

model! {
    /// SiteFlags are the public site's switches, set in the root console (meta "site"). plans_page shows the Plans page
    /// (the plans and their prices; a plan is asked for from Customer care, as nothing is paid online) and the links to
    /// it, in the site and the workspace; it is off until root turns it on.
    pub struct SiteFlags {
        plans_page: bool => "plans", "plansPage";
    }
}

/// SITE keeps the switches 15 seconds: every page load asks for them.
static SITE: LazyLock<Mutex<Option<(SiteFlags, i64)>>> = LazyLock::new(|| Mutex::new(None));

/// site_flags are the site's switches now; none stored (or unreadable) is every switch off.
pub async fn site_flags(a: &A) -> SiteFlags {
    if let Some((f, until)) = SITE.lock().clone() {
        if now().ms() < until {
            return f;
        }
    }
    let f = a.db.collection("meta").find_one_as::<SiteFlags>(doc! {"_id": "site"}, FindOpts::new()).await.ok().flatten().unwrap_or_default();
    *SITE.lock() = Some((f.clone(), now().ms() + 15_000));
    f
}

/// site_info: GET /api/public/site, the site's switches, for anyone.
pub async fn site_info(a: A, _c: Ctx) -> Res {
    let mut r = ok(200, "Site", &site_flags(&a).await)?;
    r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=5"));
    Ok(r)
}

/// save_site_flags: PUT /api/root/site {plansPage}, from the root console's Plans.
pub async fn save_site_flags(a: A, c: Ctx) -> Res {
    let i: SiteFlags = c.bind("Invalid site settings")?;
    let before = site_flags(&a).await;
    a.db.collection("meta").upsert_one(doc! {"_id": "site"}, doc! {"$set": {"plans": i.plans_page, "at": now().bson(), "by": &c.actor().id}}).await?;
    *SITE.lock() = Some((i.clone(), now().ms() + 15_000));
    let words = if i.plans_page { "The Plans page is shown" } else { "The Plans page is hidden" };
    audit::change(&a, &c, "changed site", "meta", "site", words, Some(&audit::snap(&before)), Some(&audit::snap(&i))).await?;
    ok(200, words, &i)
}

/// read_plans is every plan, cheapest first.
pub async fn read_plans(a: &A) -> Result<Vec<Plan>, DbError> {
    a.db.collection("plans").find_as(doc! {}, FindOpts::new().sort(doc! {"price": 1, "name": 1})).await
}

/// SitePlan is a plan as the Plans page shows it: no counts, no dates, nothing about who is on it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SitePlan {
    id: String,
    name: String,
    about: String,
    price_paise: i64,
    days: i64,
    features: Vec<String>,
    max_users: i64,
    max_companies: i64,
    storage_mb: i64,
    default: bool,
}

/// features_json is every feature a plan can open, as the root console and the Plans page list them.
pub fn features_json() -> serde_json::Value {
    FEATURES.iter().map(|(key, label, group, about)| json!({"key": key, "label": label, "group": group, "about": about})).collect()
}

/// site_plans: GET /api/public/plans, the plans that can be given now (cheapest first), every feature a plan can open,
/// and open: no plan is the default, so a new account keeps every feature until root gives it a plan.
pub async fn site_plans(a: A, _c: Ctx) -> Res {
    let mut plans = read_plans(&a).await?;
    let open = !plans.iter().any(|p| p.default);
    // While root keeps the Plans page off, its prices are not on show either.
    if !site_flags(&a).await.plans_page {
        plans.clear();
    }
    let out: Vec<SitePlan> = plans
        .into_iter()
        .filter(|p| p.active)
        .map(|p| SitePlan {
            id: p.id,
            name: p.name,
            about: p.about,
            price_paise: p.price_paise,
            days: p.days,
            features: p.features,
            max_users: p.max_users,
            max_companies: p.max_firms,
            storage_mb: p.storage_mb,
            default: p.default,
        })
        .collect();
    let words = format!("{} plans", out.len());
    let mut r = ok(200, &words, &json!({"plans": out, "features": features_json(), "maxCompanies": MAX_FIRMS, "open": open}))?;
    r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    Ok(r)
}

/// Download is one installer in DOWNLOAD_DIR.
#[derive(Serialize, Clone)]
struct Download {
    file: String,
    app: String,
    version: String,
    /// msi or exe.
    kind: String,
    size: u64,
    sha256: String,
    #[serde(rename = "updatedAt")]
    at: Time,
    url: String,
}

/// An installer's name: letters, digits, dots, dashes, underscores and spaces, ending .msi or .exe.
static INSTALLER_NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9][A-Za-z0-9 ._-]{0,150}\.(?i:msi|exe)$").expect("a fixed pattern"));
/// installer_name says a file's name is an installer's, with no folder in it: what the page offers, and what a backup of the files carries
/// (backup.rs).
pub fn installer_name(name: &str) -> bool {
    INSTALLER_NAME.is_match(name)
}
static VERSION_IN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\d+)\.(\d+)\.(\d+)").expect("a fixed pattern"));

/// SUMS keeps each installer's SHA-256, worked out once for its size and time.
static SUMS: LazyLock<Mutex<HashMap<PathBuf, (u64, SystemTime, String)>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// sum_of is a file's SHA-256, from SUMS while its size and time stay the same. One is worked out at a time, and who
/// waited finds it done: this list is open to anyone, and an installer may be 1 GB.
async fn sum_of(path: &Path, size: u64, at: SystemTime) -> std::io::Result<String> {
    static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let known = || SUMS.lock().get(path).filter(|(s, t, _)| *s == size && *t == at).map(|(_, _, sum)| sum.clone());
    if let Some(sum) = known() {
        return Ok(sum);
    }
    let _turn = TURN.lock().await;
    if let Some(sum) = known() {
        return Ok(sum);
    }
    let p = path.to_path_buf();
    let sum = tokio::task::spawn_blocking(move || {
        let mut f = std::fs::File::open(&p)?;
        let mut h = Sha256::new();
        // Read in pieces: the digest takes bytes, not a writer.
        let mut buf = vec![0u8; 64 << 10];
        loop {
            let n = std::io::Read::read(&mut f, &mut buf)?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
        }
        Ok::<_, std::io::Error>(hex::encode(h.finalize()))
    })
    .await
    .map_err(std::io::Error::other)??;
    SUMS.lock().insert(path.to_path_buf(), (size, at, sum.clone()));
    Ok(sum)
}

fn time_of(t: SystemTime) -> Time {
    Time::from_ms(t.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0))
}

/// installers lists DOWNLOAD_DIR's installers, newest version first. A missing folder is an empty list.
async fn installers(a: &A) -> std::io::Result<Vec<Download>> {
    let mut entries = match tokio::fs::read_dir(&a.cfg.download_dir).await {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut out = Vec::new();
    while let Some(e) = entries.next_entry().await? {
        let name = e.file_name().to_string_lossy().to_string();
        let Ok(info) = e.metadata().await else { continue };
        if !info.is_file() || !INSTALLER_NAME.is_match(&name) {
            continue;
        }
        let at = info.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        let sum = sum_of(&e.path(), info.len(), at).await?;
        let (stem, ext) = name.rsplit_once('.').unwrap_or((&name, ""));
        let mut d = Download { file: name.clone(), app: String::new(), version: String::new(), kind: ext.to_lowercase(), size: info.len(), sha256: sum, at: time_of(at), url: format!("/api/public/downloads/{name}") };
        let mut base = stem;
        if let Some(m) = VERSION_IN.find(stem) {
            d.version = m.as_str().to_string();
            base = &stem[..m.start()];
        }
        d.app = base.split(['-', '_', ' ']).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
        out.push(d);
    }
    out.sort_by(|x, y| x.app.cmp(&y.app).then_with(|| compare_versions(&y.version, &x.version)).then_with(|| y.at.ms().cmp(&x.at.ms())));
    Ok(out)
}

/// compare_versions orders "1.10.0" after "1.9.2"; a name without one comes first.
fn compare_versions(x: &str, y: &str) -> Ordering {
    let parts = |s: &str| VERSION_IN.captures(s).map(|m| [1, 2, 3].map(|i| m[i].parse::<u64>().unwrap_or(0)));
    match (parts(x), parts(y)) {
        (Some(a), Some(b)) => a.cmp(&b),
        (a, b) => a.is_some().cmp(&b.is_some()),
    }
}

/// site_downloads: GET /api/public/downloads, the installers this server offers.
pub async fn site_downloads(a: A, _c: Ctx) -> Res {
    let Ok(list) = installers(&a).await else { return Err(fail(500, "The downloads could not be read")) };
    let mut r = ok(200, &format!("{} downloads", list.len()), &list)?;
    r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    Ok(r)
}

/// site_download: GET /api/public/downloads/:file, one installer by its listed name; nothing else in the folder or
/// beside it.
pub async fn site_download(a: A, c: Ctx) -> Res {
    let name = c.param("file");
    if !INSTALLER_NAME.is_match(name) || name.contains(['/', '\\']) {
        return Err(fail(404, "No such download"));
    }
    let path = Path::new(&a.cfg.download_dir).join(name);
    let info = match tokio::fs::metadata(&path).await {
        Ok(i) if i.is_file() => i,
        _ => return Err(fail(404, "No such download")),
    };
    let kind = if name.to_lowercase().ends_with(".msi") { "application/x-msi" } else { "application/octet-stream" };
    let headers = [
        (header::CACHE_CONTROL, "no-cache".to_string()),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
        (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{name}\"")),
    ];
    serve_content(&c, &path, kind, info.modified().ok().map(time_of), &headers).await.map_err(|_| fail(404, "No such download"))
}

/// upload_download: POST /api/root/downloads (root only), saves an installer (.msi or .exe) in DOWNLOAD_DIR with its
/// version. The file is written as it arrives, never whole in memory.
pub async fn upload_download(a: A, mut c: Ctx) -> Res {
    if !is_root(c.actor()) {
        return Err(fail(403, "Only the root account can upload the printing application"));
    }
    let dir = PathBuf::from(&a.cfg.download_dir);
    let (form, file) = match c.form_to_disk("file", &dir, MAX_INSTALLER).await {
        Ok(x) => x,
        Err(r) if r.status() == 413 => return Err(fail(413, "The installer file is too large (maximum 1 GB)")),
        Err(r) => return Err(r),
    };
    let Some(file) = file else { return Err(fail(400, "Choose an AnnexOne Desktop installer file (.msi or .exe)")) };
    // Whatever is wrong with the upload, the file written for it goes.
    let refuse = |words: &str| {
        let _ = std::fs::remove_file(&file.path);
        Err(fail(400, words))
    };
    let ext = file.name.rsplit_once('.').map(|(_, e)| format!(".{}", e.to_lowercase())).unwrap_or_default();
    if ext != ".msi" && ext != ".exe" {
        return refuse("The installer must be a .msi or .exe file");
    }
    let given = form.value("version").trim();
    let given = given.strip_prefix('v').unwrap_or(given);
    let given = given.strip_prefix('V').unwrap_or(given);
    let version = if !given.is_empty() {
        match VERSION_IN.find(given) {
            Some(m) => m.as_str().to_string(),
            None => return refuse("Enter a valid 3-part version number, such as 1.4.0"),
        }
    } else {
        match VERSION_IN.find(&file.name) {
            Some(m) => m.as_str().to_string(),
            None => return refuse("Enter the version (e.g. 1.4.0) or include it in the installer filename"),
        }
    };
    let name = format!("AnnexOne-Desktop-{version}-x64{ext}");
    let target = dir.join(&name);
    if tokio::fs::rename(&file.path, &target).await.is_err() {
        let _ = tokio::fs::remove_file(&file.path).await;
        return Err(fail(500, "The installer could not be saved"));
    }
    let at = tokio::fs::metadata(&target).await.ok().and_then(|m| m.modified().ok()).unwrap_or_else(SystemTime::now);
    SUMS.lock().insert(target, (file.size, at, file.sha256.clone()));
    let d = Download {
        file: name.clone(),
        app: "AnnexOne Desktop".into(),
        version: version.clone(),
        kind: ext.trim_start_matches('.').into(),
        size: file.size,
        sha256: file.sha256.clone(),
        at: time_of(at),
        url: format!("/api/public/downloads/{name}"),
    };
    let after = json!({"file": name, "version": version, "size": file.size, "sha256": file.sha256});
    let _ = audit::change(&a, &c, &format!("uploaded printing installer {name}"), "system", "downloads", &name, None, Some(&after)).await;
    ok(200, &format!("AnnexOne Desktop {version} uploaded successfully"), &d)
}

/// delete_download: DELETE /api/root/downloads/:file (root only), removes an installer from DOWNLOAD_DIR.
pub async fn delete_download(a: A, c: Ctx) -> Res {
    if !is_root(c.actor()) {
        return Err(fail(403, "Only the root account can delete installers"));
    }
    let name = c.param("file");
    if !INSTALLER_NAME.is_match(name) || name.contains(['/', '\\']) {
        return Err(fail(400, "Invalid installer filename"));
    }
    let path = Path::new(&a.cfg.download_dir).join(name);
    match tokio::fs::remove_file(&path).await {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(fail(404, "Installer not found")),
        Err(_) => return Err(fail(500, "Could not remove the installer")),
    }
    SUMS.lock().remove(&path);
    let _ = audit::change(&a, &c, &format!("deleted installer {name}"), "system", "downloads", name, None, None).await;
    ok(200, "Installer removed", &json!({"file": name}))
}
