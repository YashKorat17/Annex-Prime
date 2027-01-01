//! Backups are of every company's data, and only the root account sees them. A backup is a zip holding manifest.json
//! and one of two parts: the database, one <collection>.jsonl per collection of every database (MongoDB canonical
//! extended JSON, so dates survive): the main one, the uploads' and the statistics' three; or the files,
//! uploads/<path> for every file in UPLOAD_DIR, those packed away among them (archive.rs), in the zips they are in, and
//! downloads/<name> for AnnexOne Desktop's installers in DOWNLOAD_DIR. What
//! packing makes smaller is packed hard. The automatic daily backup is of the database alone and goes to S3
//! (s3.rs) when .env holds its keys, the newest five kept; without them it stays on this server. Root downloads either
//! part on its own.
//!
//! The two parts together move AnnexOne to another server: both are downloaded on the old one, uploaded on the new one (in parts,
//! send_backup) and put back in one go (restore_backup). A new server opens for the person .env names as root before it holds
//! anything (auth.rs open_first), and their own account takes the place of that one when the database comes (root_after).
//!
//! Version 6 is version 5 packed with Zstandard, which a server before v2.15 cannot read, so it refuses one by its number.
//! Version 5 names each collection's database in its manifest, and one made before v1.73 holds both parts; version 4 is
//! the main database alone, and restores into the databases each collection lives in now, as the statistics of a backup
//! from before v1.85 (one database then) do into their layers' three; version 3 is one company's, as
//! backups were made before (BACKUP_DIR/<company>/<id>.zip), and such a backup still restores that company. Older ones
//! do not restore.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use axum::http::header;
use bson::{doc, Bson, Document};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::archive;
use super::audit;
use super::files::{disk_full, upload_path, valid_upload, NO_ROOM};
use super::guard::const_eq;
use super::s3::S3;
use super::site::installer_name;
use crate::commodities::metals::{known_metal, settings_of, valid_metal_name, RECORD_KINDS};
use super::store::{col, db_of, read_company, set_fields, stats_home, FILE_COLLECTIONS};
use super::util::{ist, new_id, now, random_token};
use super::web::{done, fail, list_limit, ok, reply, reply_resp, Ctx, Res, E};
use super::A;
use crate::db::{Database, DbError, FindOpts};
use crate::kv::Op;
use crate::m::Time;
use crate::mdl::{Any, Backup, MetalSetting, User};
use crate::models::is_zero_i64;

/// MAX_BACKUP_UPLOAD is the largest zip taken back: one of the files is as large as all of them. The disk's own room is looked at too.
const MAX_BACKUP_UPLOAD: i64 = 64 << 30;
/// UPLOAD_PART is how much of it comes in one request.
pub const UPLOAD_PART: usize = 8 << 20;
/// UNSENT is how long a zip that is not all here yet waits for the rest.
const UNSENT: Duration = Duration::from_secs(3 * 24 * 3600);
const BACKUP_VERSION: i64 = 6;
/// DEFLATED_BACKUP is what backups were before v2.15, but for how they are packed.
const DEFLATED_BACKUP: i64 = 5;
const WHOLE_BACKUP: i64 = 4;
const COMPANY_BACKUP: i64 = 3;
/// KEEP_BACKUPS is how many database backups stay in S3, and how many automatic ones on this server without it.
const KEEP_BACKUPS: i64 = 5;
/// FILES is the part of a backup that holds the uploaded files; a blank part is the database.
const FILES: &str = "files";
/// What a backup may unpack to: MAX_BACKUP_BYTES, or MAX_GROWTH times its own size when that is more. An uploaded zip is untrusted: a
/// few MB of zip can claim terabytes.
const MAX_BACKUP_BYTES: u64 = 8 << 30;
const MAX_GROWTH: u64 = 20;
/// MAX_LINE is the longest a document may be in a backup.
const MAX_LINE: u64 = 64 << 20;

// NOT_BACKED_UP are the collections a backup leaves out: device M-Pins, the 90-day request log (its day files keep
// it) and the jobs still to do (jobs.rs), as a restore must not send old emails again. Everything else—including
// metal_rates and backups—is backed up and restored; account and company password and firm M-Pin hashes stay stripped
// below (KEPT_HASHES / SECRET_KEYS).
const NOT_BACKED_UP: [&str; 3] = ["mpins", "requests", "jobs"];

/// KEPT_HASHES are the collections whose password and M-Pin hashes stay on the server: a backup can be downloaded, and
/// a hash in it could be cracked offline. A restore keeps the hashes each account and firm has now.
const KEPT_HASHES: [&str; 2] = ["users", "companies"];

/// SECRET_KEYS are the fields that hold them: a password's hash (an account's, a firm's own), a firm M-Pin's hash and its
/// length, and the hash of a computer's token for AnnexOne Desktop: computers sign in again after a restore, so one
/// signed out since the backup stays out.
const SECRET_KEYS: [&str; 5] = ["pwd_h", "fpw_h", "pin_h", "pin_n", "tok_h"];

/// KEPT_NOW are what an account is now, whatever an older backup says of it: closed to its person, waiting to be deleted,
/// or suspended, or signed out everywhere. A restore must not open an account again that its owner closed since.
const KEPT_NOW: [&str; 5] = ["active", "del_at", "susp", "out_at", "out_keep"];

#[derive(Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Manifest {
    version: i64,
    /// A company backup (version 3).
    #[serde(skip_serializing_if = "String::is_empty")]
    company_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    company: String,
    /// A whole-database backup: the database it was taken of.
    #[serde(skip_serializing_if = "String::is_empty")]
    database: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    collections: Vec<String>,
    /// Each collection's database by its part: main, files or a layer of the statistics (from version 5).
    #[serde(skip_serializing_if = "Option::is_none")]
    databases: Option<BTreeMap<String, Vec<String>>>,
    /// The files in uploads/.
    #[serde(skip_serializing_if = "is_zero_i64")]
    uploads: i64,
    /// The installers in downloads/, each with the time it was published, as the Downloads page shows it (a zip's own times know no
    /// time zone).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    downloads: BTreeMap<String, String>,
    created_at: String,
    counts: BTreeMap<String, i64>,
}

/// require_root lets in the root account alone, in the company it registered.
fn require_root(c: &Ctx) -> Result<(), axum::response::Response> {
    let (u, s) = (c.actor(), c.session());
    if !u.root {
        return Err(fail(403, "Only the root account of AnnexOne can use backups"));
    }
    if !(s.home || s.tenant_id == u.tenant_id) {
        return Err(fail(403, "Switch to the company you registered (its M-Pin or your account's password) to use backups"));
    }
    Ok(())
}

/// backup_path is where a backup's zip lives: BACKUP_DIR/database/<id>.zip, or BACKUP_DIR/<company>/<id>.zip for a
/// company backup made before.
fn backup_path(a: &A, b: &Backup) -> PathBuf {
    let dir = if b.whole { "database" } else { b.tenant_id.as_str() };
    Path::new(&a.cfg.backup_dir).join(dir).join(format!("{}.zip", b.id))
}

/// parts are the databases a backup holds, by the part of the app each is (its name in the manifest). The statistics are
/// three, one a layer (v1.85).
fn parts(a: &A) -> [(&'static str, &Database); 5] {
    [("main", &a.db), ("files", &a.files), ("statistics_data", &a.pop), ("statistics_relations", &a.rel), ("statistics_predictions", &a.pred)]
}

/// ONE_STATISTICS is the part of a backup from before v1.85, whose statistics were one database: restoring it puts each
/// of its collections into the database of the layer it belongs to now (store.rs stats_home).
const ONE_STATISTICS: &str = "statistics";

fn part_db<'a>(a: &'a A, part: &str) -> Option<&'a Database> {
    parts(a).into_iter().find(|(p, _)| *p == part).map(|(_, d)| d)
}

/// backed_up are the collections a backup holds, by part, each list sorted. A collection's file in the zip is named after
/// it alone, so a name found in two databases (none is, by design) is kept from the first part only.
async fn backed_up(a: &A) -> Result<BTreeMap<String, Vec<String>>, DbError> {
    let mut out = BTreeMap::new();
    let mut seen = std::collections::HashSet::new();
    for (part, db) in parts(a) {
        let mut names: Vec<String> = db.list_collection_names().await?.into_iter().filter(|n| !seen.contains(n) && !NOT_BACKED_UP.contains(&n.as_str()) && !n.starts_with("system.")).collect();
        names.sort();
        seen.extend(names.iter().cloned());
        out.insert(part.to_string(), names);
    }
    Ok(out)
}

/// ext_json writes a value as canonical extended JSON, keeping each document's field order.
fn ext_json(v: &Bson, out: &mut String) {
    match v {
        Bson::Document(d) => {
            out.push('{');
            for (i, (k, x)) in d.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(k).unwrap_or_default());
                out.push(':');
                ext_json(x, out);
            }
            out.push('}');
        }
        Bson::Array(xs) => {
            out.push('[');
            for (i, x) in xs.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                ext_json(x, out);
            }
            out.push(']');
        }
        other => out.push_str(&other.clone().into_canonical_extjson().to_string()),
    }
}

type Zip = zip::ZipWriter<std::io::BufWriter<std::fs::File>>;

/// write_backup writes every collection of every database, or (files) every file in UPLOAD_DIR and every installer, to one zip. It
/// reads and writes as it goes, so a collection never sits in memory whole; it runs on a thread of its own (run_backup).
async fn write_backup(a: &A, path: &Path, files: bool) -> anyhow::Result<(BTreeMap<String, i64>, i64)> {
    let mut counts: BTreeMap<String, i64> = BTreeMap::new();
    let lists = if files { BTreeMap::new() } else { backed_up(a).await? };
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(".backup-{}", new_id()));
    let res = async {
        let mut z: Zip = zip::ZipWriter::new(std::io::BufWriter::with_capacity(1 << 20, std::fs::File::create(&tmp)?));
        // Zstandard at a high level: a database's JSON comes out at two thirds of what the fast deflate used before made of it,
        // at some 20 MB a second. The levels above take many times as long for a few percent, the database held busy meanwhile.
        let packed = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Zstd).compression_level(Some(9)).large_file(true);
        let mut names = Vec::new();
        for (part, list) in &lists {
            let Some(db) = part_db(a, part) else { continue };
            for name in list {
                names.push(name.clone());
                z.start_file(format!("{name}.jsonl"), packed)?;
                let mut line = String::with_capacity(4096);
                let n = db
                    .collection(name)
                    .scan_each(doc! {}, |mut d| {
                        // Everything but a password or M-Pin hash.
                        for k in SECRET_KEYS {
                            d.remove(k);
                        }
                        line.clear();
                        ext_json(&Bson::Document(d), &mut line);
                        line.push('\n');
                        z.write_all(line.as_bytes()).map_err(DbError::db)
                    })
                    .await?;
                if n > 0 {
                    counts.insert(name.clone(), n);
                }
            }
        }
        let mut downloads = BTreeMap::new();
        if files {
            pack_uploads(Path::new(&a.cfg.upload_dir), &mut z, packed, &mut counts)?;
            downloads = pack_downloads(Path::new(&a.cfg.download_dir), &mut z, packed, &mut counts)?;
        }
        let manifest = Manifest {
            version: BACKUP_VERSION,
            database: a.cfg.database.clone(),
            collections: names,
            databases: (!files).then(|| lists.clone()),
            uploads: counts.get("uploads").copied().unwrap_or(0),
            downloads,
            created_at: now().rfc3339(),
            counts: counts.clone(),
            ..Default::default()
        };
        // Packed as it always was, so every version reads which one made the backup.
        z.start_file("manifest.json", packed.compression_method(zip::CompressionMethod::Deflated))?;
        z.write_all(&serde_json::to_vec_pretty(&manifest)?)?;
        z.finish()?.flush()?;
        let size = std::fs::metadata(&tmp)?.len() as i64;
        std::fs::rename(&tmp, path)?;
        Ok::<_, anyhow::Error>(size)
    }
    .await;
    match res {
        Ok(size) => Ok((counts, size)),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// pack_file writes one file into a backup under a name. One that is packed already (a photo, a video) goes in as it is, which is
/// quicker and no larger; a mesh or a drawing is packed as packed says.
fn pack_file(z: &mut Zip, path: &Path, name: String, packed: zip::write::SimpleFileOptions) -> std::io::Result<()> {
    let mut f = std::fs::File::open(path)?;
    let hard = !archive::packed_kind(path) && archive::shrinks(&mut f)?;
    let how = if hard { packed } else { packed.compression_method(zip::CompressionMethod::Stored).compression_level(None) };
    z.start_file(name, how).map_err(std::io::Error::other)?;
    std::io::copy(&mut f, z).map(|_| ())
}

/// pack_downloads writes AnnexOne Desktop's installers into a backup of the files, so the server it is put back on offers the same
/// downloads, and answers when each was published.
fn pack_downloads(dir: &Path, z: &mut Zip, packed: zip::write::SimpleFileOptions, counts: &mut BTreeMap<String, i64>) -> anyhow::Result<BTreeMap<String, String>> {
    let mut published = BTreeMap::new();
    let mut entries: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().to_string();
        let Some(info) = e.metadata().ok().filter(|i| i.is_file() && installer_name(&name)) else { continue };
        match pack_file(z, &e.path(), format!("downloads/{name}"), packed) {
            Ok(()) => {
                *counts.entry("downloads".into()).or_insert(0) += 1;
                if let Ok(at) = info.modified() {
                    published.insert(name, Time::from_chrono(at.into()).rfc3339());
                }
            }
            // Taken down since its folder was read.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => *counts.entry("missingFiles".into()).or_insert(0) += 1,
        }
    }
    Ok(published)
}

/// pack_uploads writes every file in UPLOAD_DIR into a backup, videos too: the records point at them, and without them a restore
/// shows broken pictures.
fn pack_uploads(root: &Path, z: &mut Zip, packed: zip::write::SimpleFileOptions, counts: &mut BTreeMap<String, i64>) -> anyhow::Result<()> {
    let stored = packed.compression_method(zip::CompressionMethod::Stored).compression_level(None);
    let place = |p: &Path| p.strip_prefix(root).map(|r| format!("uploads/{}", r.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")));
    let mut count = |what: &str, n: i64| *counts.entry(what.into()).or_insert(0) += n;
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else { continue };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let p = e.path();
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                if e.file_name() != archive::FOLDER {
                    stack.push(p);
                }
                continue;
            }
            if e.file_name().to_string_lossy().starts_with(".upload-") {
                continue;
            }
            match pack_file(z, &p, place(&p)?, packed) {
                Ok(()) => count("uploads", 1),
                // Gone since its folder was read: deleted, or packed away just now, and then it is in a zip below.
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => count("missingFiles", 1),
            }
        }
    }
    // The files packed away come last, in their zips as they are: a file leaves its place only once a zip that holds it is in
    // place, so what was gone above is in one of these. A zip written again while they are read has another name, and its folder
    // is read again for it.
    for company in std::fs::read_dir(root).into_iter().flatten().flatten().filter(|e| e.path().is_dir()) {
        let (mut taken, mut again) = (std::collections::HashSet::new(), true);
        while std::mem::take(&mut again) {
            for p in archive::zips(&company.path().join(archive::FOLDER))? {
                if !taken.insert(p.clone()) {
                    continue;
                }
                match std::fs::File::open(&p) {
                    Ok(mut f) => {
                        let holds = archive::holds(&f);
                        f.rewind()?;
                        z.start_file(place(&p)?, stored)?;
                        std::io::copy(&mut f, z)?;
                        count("uploads", holds);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => again = true,
                    Err(_) => count("missingFiles", 1),
                }
            }
        }
    }
    Ok(())
}

/// run_backup writes the zip for a backup document that is already saved as running, on a thread of its own: the
/// writing is plain file work, and a backup must not hold up the requests. to_s3 keeps it in the bucket, when there is
/// one, in place of this server.
async fn run_backup(a: &A, mut b: Backup, to_s3: bool) -> Backup {
    let (a2, path, files, h) = (a.clone(), backup_path(a, &b), b.part == FILES, tokio::runtime::Handle::current());
    let res = tokio::task::spawn_blocking(move || h.block_on(write_backup(&a2, &path, files))).await;
    let (counts, size, err) = match res {
        Ok(Ok((counts, size))) => (counts, size, None),
        Ok(Err(e)) => (BTreeMap::new(), 0, Some(e.to_string())),
        Err(e) => (BTreeMap::new(), 0, Some(e.to_string())),
    };
    b.status = "ready".into();
    b.size = size;
    b.counts = Any(Bson::Document(counts.iter().map(|(k, v)| (k.clone(), Bson::Int64(*v))).collect()));
    if let Some(e) = err {
        tracing::error!("backup {} failed: {e}", b.id);
        b.status = "failed".into();
        b.error = "The backup could not be written; see the API log".into();
    }
    if to_s3 && b.status == "ready" {
        store_away(a, &mut b).await;
    }
    if let Err(e) = a.db.collection("backups").replace_one(doc! {"_id": &b.id}, crate::m::to_doc(&b), false).await {
        tracing::warn!("backup {}: saving its status failed: {e}", b.id);
    }
    // The root account's company, when root started it.
    super::live::changed(a, &b.tenant_id, "backups", "");
    b
}

/// store_away moves a ready database backup to S3 and deletes all but the newest five there. A backup that does not
/// get there stays on this server, with the reason in its error, so a day without S3 is never a day without a backup.
async fn store_away(a: &A, b: &mut Backup) {
    let Some(s3) = S3::of(&a.cfg, &a.http) else { return };
    let path = backup_path(a, b);
    let name = format!("{}-{}.zip", b.created_at.chrono().format("%Y%m%dT%H%M%SZ"), b.id);
    // Reading the parts off the disk is plain file work, like the writing.
    let (p2, h) = (path.clone(), tokio::runtime::Handle::current());
    let res = tokio::task::spawn_blocking(move || h.block_on(async {
        let key = s3.put(&name, &p2).await?;
        Ok::<_, anyhow::Error>((s3.keep_newest(KEEP_BACKUPS as usize).await, key))
    })).await.map_err(|e| anyhow::anyhow!("{e}")).and_then(|r| r);
    match res {
        Ok((gone, key)) => {
            b.s3 = key;
            let _ = tokio::fs::remove_file(&path).await;
            match gone {
                Ok(keys) if !keys.is_empty() => {
                    let _ = a.db.collection("backups").delete_many(doc! {"s3": {"$in": keys}}).await;
                }
                Ok(_) => {}
                Err(e) => tracing::warn!("backup {}: deleting the older ones in S3 failed: {e}", b.id),
            }
        }
        Err(e) => {
            tracing::error!("backup {}: storing it in S3 failed: {e}", b.id);
            b.error = format!("Not in S3, kept on this server: {e}");
        }
    }
}

/// list_backups: GET /backups?limit=, every backup of this server, newest first (15 unless asked, up to 200), the
/// S3 bucket the automatic ones go to, blank without one, and how the restore under way stands, so a page opened anew follows it.
pub async fn list_backups(a: A, c: Ctx) -> Res {
    require_root(&c)?;
    let limit = list_limit(&c, 200)?;
    let rows: Vec<Backup> = a.db.collection("backups").find_as(doc! {}, FindOpts::new().sort(doc! {"c_at": -1}).limit(limit)).await.map_err(E::from)?;
    let bucket = S3::of(&a.cfg, &a.http).map(|s| s.bucket).unwrap_or_default();
    let restoring = told(&a).await.ok().flatten().filter(|r| !r.over());
    reply(200, &json!({"data": crate::m::json(&rows), "bucket": bucket, "restoring": restoring, "limit": limit, "message": format!("{} backups", rows.len())}))
}

/// create_backup: POST /backups starts a backup in the background; the list shows it as running until it is ready. ?make=database or
/// ?make=files writes that part to a zip for root to download; without it the database is backed up now, as every day does.
pub async fn create_backup(a: A, c: Ctx) -> Res {
    require_root(&c)?;
    let make = c.query("make").to_string();
    if !["", "database", FILES].contains(&make.as_str()) {
        return Err(fail(400, "Back up the database or the files"));
    }
    let files = make == FILES;
    let what = if files { "the uploaded files and desktop apps" } else { "the database" };
    let recent = Time::from_ms(now().ms() - 30 * 60 * 1000);
    if !matches!(a.db.collection("backups").count(doc! {"status": "running", "c_at": {"$gt": recent.bson()}}).await, Ok(0)) {
        return Err(fail(409, "A backup is already running; wait for it to finish"));
    }
    let u = c.actor();
    let b = Backup {
        id: new_id(),
        tenant_id: c.tenant().to_string(),
        whole: true,
        part: if files { FILES.into() } else { String::new() },
        status: "running".into(),
        counts: Any(Bson::Document(Document::new())),
        created_at: now(),
        created_by: u.id.clone(),
        by_name: u.name.clone(),
        ..Default::default()
    };
    let detail = format!("Backup of {what}");
    let (ar, cr, br, dr) = (&a, &c, &b, &detail);
    audit::tx(&a, || async move {
        ar.db.collection("backups").insert_one(crate::m::to_doc(br)).await?;
        audit::change(ar, cr, "created backup", "backups", &br.id, dr, None, Some(&audit::snap(br))).await
    })
    .await
    .map_err(E::from)?;
    let (a2, b2, to_s3) = (a.clone(), b.clone(), make.is_empty());
    tokio::spawn(async move {
        let limit = if to_s3 { AUTO_BACKUP_LIMIT } else { Duration::from_secs(3600) };
        let made = tokio::time::timeout(limit, run_backup(&a2, b2, to_s3)).await;
        // A zip of the files is as large as all of them, so only the newest made here stays.
        if files && made.is_ok_and(|b| b.status == "ready") {
            drop_backups(&a2, doc! {"part": FILES, "status": "ready", "by_n": {"$not": {"$regex": r"\(uploaded\)$"}}}, 1).await;
        }
    });
    ok(202, &format!("Backup of {what} started. It appears as ready in a moment."), &b)
}

/// drop_backups takes the backups of this server that filter names off the list with their files, but for the newest
/// keep.
async fn drop_backups(a: &A, filter: Document, keep: i64) {
    let backups = a.db.collection("backups");
    for o in backups.find_as::<Backup>(filter, FindOpts::new().sort(doc! {"c_at": -1}).skip(keep)).await.unwrap_or_default() {
        if backups.delete_one(doc! {"_id": &o.id}).await.is_ok() {
            let _ = tokio::fs::remove_file(backup_path(a, &o)).await;
        }
    }
}

/// find_backup is a ready backup by its ID.
async fn find_backup(a: &A, id: &str) -> Result<Backup, axum::response::Response> {
    let b: Option<Backup> = a.db.collection("backups").find_one_as(doc! {"_id": id}, FindOpts::new()).await.map_err(|e| super::web::db_error(&e))?;
    let Some(b) = b else { return Err(super::web::db_error(&DbError::NoDocuments)) };
    if b.status != "ready" {
        return Err(fail(409, "This backup is not ready"));
    }
    Ok(b)
}

/// download_backup: GET /backups/:id, the zip.
pub async fn download_backup(a: A, c: Ctx) -> Res {
    require_root(&c)?;
    let b = find_backup(&a, c.param("id")).await?;
    let what = if !b.whole { "company" } else if b.part == FILES { "files" } else { "database" };
    let stamp = b.made_at.unwrap_or(b.created_at).chrono().with_timezone(&ist()).format("%Y-%m-%d-%H%M");
    let headers = [(header::CONTENT_DISPOSITION, format!("attachment; filename=AnnexOne-{what}-backup-{stamp}.zip"))];
    if !b.s3.is_empty() {
        // From the bucket through this server as it arrives, so its keys and its address stay here.
        let gone = |e: anyhow::Error| {
            tracing::error!("backup {}: {e}", b.id);
            fail(502, "S3 did not give the backup; check its keys and try again")
        };
        let s3 = S3::of(&a.cfg, &a.http).ok_or_else(|| fail(409, "This backup is in S3, and .env no longer holds its keys"))?;
        let r = s3.get(&b.s3).await.map_err(gone)?;
        let mut out = axum::response::Response::new(axum::body::Body::empty());
        let h = out.headers_mut();
        for (k, v) in headers {
            h.insert(k, http::HeaderValue::from_str(&v).map_err(|_| fail(500, "The backup could not be sent"))?);
        }
        h.insert(header::CONTENT_TYPE, http::HeaderValue::from_static("application/zip"));
        if let Some(n) = r.content_length() {
            h.insert(header::CONTENT_LENGTH, http::HeaderValue::from(n));
        }
        *out.body_mut() = axum::body::Body::from_stream(futures::stream::try_unfold(r, |mut r| async move { Ok::<_, reqwest::Error>(r.chunk().await?.map(|b| (b, r))) }));
        return Ok(out);
    }
    super::files::serve_content(&c, &backup_path(&a, &b), "application/zip", None, &headers).await.map_err(|_| fail(404, "The backup file is missing from storage"))
}

/// read_manifest reads a backup's manifest: a whole-database backup, or a company's from before.
fn read_manifest(path: &Path) -> anyhow::Result<Manifest> {
    let mut z = zip::ZipArchive::new(std::fs::File::open(path)?)?;
    let f = z.by_name("manifest.json")?;
    let mut raw = Vec::new();
    f.take(1 << 20).read_to_end(&mut raw)?;
    let m: Manifest = serde_json::from_slice(&raw)?;
    if m.version > BACKUP_VERSION {
        anyhow::bail!(Said("This backup is from a newer AnnexOne. Update AnnexOne on this server first, then upload it again.".into()));
    }
    if ![BACKUP_VERSION, DEFLATED_BACKUP, WHOLE_BACKUP, COMPANY_BACKUP].contains(&m.version) {
        anyhow::bail!("unsupported backup version");
    }
    Ok(m)
}

/// holds_files: the backup is of the uploaded files alone.
fn holds_files(m: &Manifest) -> bool {
    m.version >= DEFLATED_BACKUP && m.databases.is_none()
}

/// manifest_time reads the manifest's time as people read it: "2026-12-04 10:30:00".
fn manifest_time(m: &Manifest) -> String {
    chrono::DateTime::parse_from_rfc3339(&m.created_at).map(|t| t.with_timezone(&chrono::Utc).format("%Y-%m-%d %H:%M:%S").to_string()).unwrap_or_else(|_| "0001-01-01 00:00:00".into())
}

/// SendIn is the zip somebody chose: the browser tells its name, its size and when it was last changed.
#[derive(Deserialize, Default)]
#[serde(default)]
struct SendIn {
    name: String,
    size: i64,
    modified: i64,
}

/// coming is where a zip on its way is kept until all of it is here, beside the whole-database backups.
fn coming(a: &A, id: &str) -> PathBuf {
    Path::new(&a.cfg.backup_dir).join("database").join(format!(".upload-{id}"))
}

/// send_backup: POST /backups/uploads {name, size, modified} brings a downloaded backup back to the list, for example on a new
/// server. The zip comes in parts (put_backup_part), as one of the files may be larger than one request carries through a proxy, and
/// a line that breaks should not cost what has come. This answers where to go on: a zip chosen again, after a dropped line or a closed
/// page, is known by its name, size and time, and goes on where it stopped. Asked once all of it is here, it reads what the zip
/// is and puts it in the list (201).
pub async fn send_backup(a: A, c: Ctx) -> Res {
    require_root(&c)?;
    let i: SendIn = c.bind("Send the file's name and size")?;
    if !i.name.to_lowercase().ends_with(".zip") || i.size < 1 {
        return Err(fail(400, "Choose an AnnexOne backup .zip file"));
    }
    if i.size > MAX_BACKUP_UPLOAD {
        return Err(fail(413, "A backup can be up to 64 GB"));
    }
    let u = c.actor();
    let sum = <sha2::Sha256 as sha2::Digest>::digest(format!("{}\0{}\0{}\0{}", u.id, i.name, i.size, i.modified).as_bytes());
    let id = uuid::Uuid::from_slice(&sum[..16]).map_err(|_| fail(500, "The backup could not be stored"))?.to_string();
    let had: Option<Backup> = a.db.collection("backups").find_one_as(doc! {"_id": &id}, FindOpts::new()).await.map_err(E::from)?;
    if let Some(b) = had {
        return ok(201, "This backup is in the list already", &b);
    }
    let part = coming(&a, &id);
    let here = tokio::fs::metadata(&part).await.map_or(0, |m| m.len() as i64);
    if here < i.size {
        let unstored = |_| fail(500, "The backup could not be stored");
        tokio::fs::create_dir_all(part.parent().unwrap_or(Path::new("."))).await.map_err(unstored)?;
        if disk_full(&a.cfg.backup_dir, i.size - here) {
            return Err(fail(507, NO_ROOM));
        }
        tokio::fs::OpenOptions::new().create(true).append(true).open(&part).await.map_err(unstored)?;
        return ok(200, "Send the backup in parts", &json!({"id": id, "chunk": UPLOAD_PART, "received": here}));
    }
    let p2 = part.clone();
    let m = match tokio::task::spawn_blocking(move || read_manifest(&p2)).await {
        Ok(Ok(m)) if here == i.size => m,
        wrong => {
            let _ = tokio::fs::remove_file(&part).await;
            let said = wrong.ok().and_then(Result::err).and_then(|e| e.downcast::<Said>().ok());
            return Err(fail(400, said.map_or_else(|| "This is not an AnnexOne backup, or it did not arrive whole. Download it again on the old server and upload it once more.".to_string(), |s| s.0)));
        }
    };
    let mut b = Backup {
        id,
        tenant_id: c.tenant().to_string(),
        whole: true,
        status: "ready".into(),
        size: here,
        counts: Any(Bson::Document(m.counts.iter().map(|(k, v)| (k.clone(), Bson::Int64(*v))).collect())),
        created_at: now(),
        made_at: chrono::DateTime::parse_from_rfc3339(&m.created_at).ok().map(|t| Time::from_chrono(t.into())),
        created_by: u.id.clone(),
        by_name: format!("{} (uploaded)", u.name),
        ..Default::default()
    };
    if m.version == COMPANY_BACKUP {
        // One company's, from before backups held them all: it is kept beside that company's others.
        if uuid::Uuid::parse_str(&m.company_id).is_err() {
            let _ = tokio::fs::remove_file(&part).await;
            return Err(fail(400, "This is not an AnnexOne backup"));
        }
        (b.whole, b.tenant_id, b.company) = (false, m.company_id.clone(), m.company.clone());
    } else if holds_files(&m) {
        b.part = FILES.into();
    }
    let path = backup_path(&a, &b);
    let moved = async {
        tokio::fs::create_dir_all(path.parent().unwrap_or(Path::new("."))).await?;
        tokio::fs::rename(&part, &path).await
    };
    if let Err(e) = moved.await {
        tracing::error!("backup {}: keeping the uploaded zip failed: {e}", b.id);
        return Err(fail(500, "The backup could not be stored"));
    }
    let detail = format!("Backup from {}", manifest_time(&m));
    let (ar, cr, br, dr) = (&a, &c, &b, &detail);
    let saved = audit::tx(&a, || async move {
        ar.db.collection("backups").insert_one(crate::m::to_doc(br)).await?;
        audit::change(ar, cr, "uploaded backup", "backups", &br.id, dr, None, Some(&audit::snap(br))).await
    })
    .await;
    if let Err(e) = saved {
        // All of it is here still: asking again needs no byte of it sent anew.
        let _ = tokio::fs::rename(&path, &part).await;
        return Err(super::web::db_error(&e));
    }
    ok(201, "Backup uploaded. You can restore it from the list.", &b)
}

/// put_backup_part: PUT /backups/uploads/:id?at=, the next part of a zip on its way: the bytes from at on, UPLOAD_PART at most. at is
/// the end of what is here; anything else answers 409 with where that is (received), and the browser goes on from there.
pub async fn put_backup_part(a: A, c: Ctx) -> Res {
    require_root(&c)?;
    let gone = || fail(404, "This upload has ended; choose the file again");
    let id = uuid::Uuid::parse_str(c.param("id")).map_err(|_| gone())?.to_string();
    let Ok(at) = c.query("at").parse::<u64>() else { return Err(fail(400, "Say where this part begins")) };
    if disk_full(&a.cfg.backup_dir, c.body.len() as i64) {
        return Err(fail(507, NO_ROOM));
    }
    let (path, part) = (coming(&a, &id), c.body.clone());
    match tokio::task::spawn_blocking(move || append(&path, at, &part)).await.map_err(std::io::Error::other).and_then(|r| r) {
        Ok((true, n)) => ok(200, "Received", &json!({"received": n})),
        Ok((false, n)) => Err(reply_resp(409, &json!({"error": "This part does not follow what is here", "received": n}))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(gone()),
        Err(e) => {
            tracing::error!("backup upload {id}: {e}");
            Err(fail(500, "The backup could not be stored"))
        }
    }
}

/// append adds a part to a zip on its way when it begins where that one ends, and answers whether it did and how long the zip is now.
/// The file is locked meanwhile: a part sent again after its line broke may arrive while the first is still being written, here or on
/// another server of the same folder.
fn append(path: &Path, at: u64, part: &[u8]) -> std::io::Result<(bool, u64)> {
    let mut f = std::fs::OpenOptions::new().append(true).open(path)?;
    f.lock()?;
    let end = f.metadata()?.len();
    if at != end {
        return Ok((false, end));
    }
    f.write_all(part).inspect_err(|_| {
        // Half a part is none: it is sent again from its beginning.
        let _ = f.set_len(end);
    })?;
    Ok((true, end + part.len() as u64))
}

/// sweep deletes what was never finished beside the backups: a zip whose rest did not come within UNSENT, and one a server that stopped
/// was writing.
async fn sweep(a: &A) {
    let Ok(mut entries) = tokio::fs::read_dir(Path::new(&a.cfg.backup_dir).join("database")).await else { return };
    while let Ok(Some(e)) = entries.next_entry().await {
        let name = e.file_name().to_string_lossy().to_string();
        let old = e.metadata().await.and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|d| d > UNSENT));
        if old && (name.starts_with(".upload-") || name.starts_with(".backup-")) {
            let _ = tokio::fs::remove_file(e.path()).await;
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RestoreIn {
    confirm: String,
    /// also is a second backup put back in the same go: the files beside the database, or the other way round.
    also: String,
}

/// ONE_RESTORE is held by the restore running: two at once would mix two backups.
static ONE_RESTORE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// CLOSED while a whole database is being put back: the app answers "try again" then (guard.rs). What somebody saved in the
/// meantime would be lost or stop the restore half-way, and a password changed then would come back as it was.
static CLOSED: AtomicBool = AtomicBool::new(false);
/// ELSEWHERE is the same of another server, as Redis tells it (lead.rs share_closed).
static ELSEWHERE: AtomicBool = AtomicBool::new(false);

/// closed_here says this server is putting a backup back.
pub fn closed_here() -> bool {
    CLOSED.load(Ordering::Acquire)
}

/// closed_elsewhere keeps whether another server is putting a backup back, and says whether it has just ended.
pub fn closed_elsewhere(now: bool) -> bool {
    ELSEWHERE.swap(now, Ordering::AcqRel) && !now
}

struct Closed;

impl Closed {
    async fn now() -> Closed {
        CLOSED.store(true, Ordering::Release);
        // What was already being saved ends first; the other servers hear of it within two seconds (lead.rs).
        tokio::time::sleep(Duration::from_secs(5)).await;
        Closed
    }
}

impl Drop for Closed {
    fn drop(&mut self) {
        CLOSED.store(false, Ordering::Release);
    }
}

/// closed says a request has to wait for the restore: all but how the restore goes and the status.
pub fn closed(path: &str) -> bool {
    (closed_here() || ELSEWHERE.load(Ordering::Acquire)) && path != "/api/status" && !path.starts_with("/api/backups/restoring/")
}

/// Restoring is how a restore stands, for the page that waits for it.
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default, rename_all = "camelCase")]
struct Restoring {
    /// key names this restore to the page that began it (restoring).
    key: String,
    /// step is fetch (a zip comes from S3), check (the zips are read through), safety (the database is saved as it is), files, database
    /// or settle, and at the end done or failed.
    step: String,
    /// done of the step's all bytes are behind it; 0 of 0 when it has none to count.
    done: u64,
    all: u64,
    /// message says how it ended.
    message: String,
    /// database: the records were put back too, so an open page is of before.
    database: bool,
}

impl Restoring {
    fn over(&self) -> bool {
        self.step == "done" || self.step == "failed"
    }
}

/// STANDS is that of the restore this server runs.
static STANDS: parking_lot::Mutex<Restoring> = parking_lot::Mutex::new(Restoring { key: String::new(), step: String::new(), done: 0, all: 0, message: String::new(), database: false });

fn step(name: &str, all: u64) {
    let mut s = STANDS.lock();
    (s.step, s.done, s.all) = (name.into(), 0, all);
}

fn went(bytes: usize) {
    STANDS.lock().done += bytes as u64;
}

fn restoring_key(a: &A) -> String {
    format!("annexprime:{}:restoring", a.cfg.database)
}

/// tell keeps a copy of STANDS in Redis (in RAM without one), where whichever server the page asks finds it: anew every second, and an
/// hour longer once the restore is over. The copy of a server that stopped half-way is gone within a minute, and the page knows.
async fn tell(a: A) {
    loop {
        let s = STANDS.lock().clone();
        let _ = a.kv.one(Op::Set(restoring_key(&a), serde_json::to_vec(&s).unwrap_or_default(), Some(Duration::from_secs(if s.over() { 3600 } else { 60 })))).await;
        if s.over() {
            return;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

/// told reads that copy.
async fn told(a: &A) -> anyhow::Result<Option<Restoring>> {
    Ok(a.kv.one(Op::Get(restoring_key(a))).await?.bytes().and_then(|b| serde_json::from_slice(&b).ok()))
}

/// restoring: GET /backups/restoring/:key, how that restore goes. It asks for no sign-in, as the accounts themselves are being
/// replaced meanwhile: the key, which only root's own page was given, says who may ask.
pub async fn restoring(a: A, c: Ctx) -> Res {
    match told(&a).await {
        Ok(Some(r)) if const_eq(r.key.as_bytes(), c.param("key").as_bytes()) => ok(200, "How the restore goes", &r),
        Ok(_) => Err(fail(404, "This restore is not running")),
        Err(_) => Err(fail(503, "The server is busy; trying again")),
    }
}

/// Said is what stopped a restore, in words for the person; any other error is only logged.
#[derive(Debug)]
struct Said(String);

impl std::fmt::Display for Said {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Said {}

/// Zipped is a backup on its way back: its row, where its zip is, what its manifest says, and the copy fetched of one in S3, which goes
/// when the restore is over.
struct Zipped {
    b: Backup,
    path: PathBuf,
    m: Manifest,
    _fetched: Option<Fetched>,
}

/// restore_backup: POST /backups/:id/restore {confirm: "RESTORE", also} puts a backup back: a database backup replaces every collection it
/// holds, every company's; a backup of the files writes each of them back, the installers too, and deletes none; a company backup from
/// before replaces that company's records, images and files. also names the other part, which a server that takes over from another needs
/// with it: the files go first, so everything the records name is there once they are.
///
/// It answers at once (202) with the key the page asks about it by (restoring), and goes on to its end whatever becomes of the page: a large
/// one takes minutes, more than a proxy in front of the server waits for an answer.
///
/// Every zip is read to its end before anything changes, and a safety backup of the database is taken, which stays on this server.
/// Accounts keep their passwords, M-Pins, the request log and the list of backups stay as they are. Not one transaction (a restore can be
/// far larger than one holds); a failed restore is undone by restoring the safety backup.
pub async fn restore_backup(a: A, mut c: Ctx) -> Res {
    require_root(&c)?;
    let i = c.json::<RestoreIn>().unwrap_or_default();
    if i.confirm != "RESTORE" {
        return Err(fail(400, "Type RESTORE to confirm"));
    }
    let Ok(one) = ONE_RESTORE.try_lock() else { return Err(fail(409, "A restore is running already; wait until it ends")) };
    let mut list = vec![find_backup(&a, c.param("id")).await?];
    if !i.also.is_empty() {
        list.push(find_backup(&a, &i.also).await?);
        if list.iter().any(|b| !b.whole) || list.iter().filter(|b| b.part == FILES).count() != 1 {
            return Err(fail(400, "Choose one backup of the database and one of the files"));
        }
        list.sort_by_key(|b| b.part != FILES);
    }
    let key = random_token();
    *STANDS.lock() = Restoring { key: key.clone(), step: "check".into(), database: list.iter().any(|b| b.part != FILES), ..Default::default() };
    let telling = tokio::spawn(tell(a.clone()));
    tokio::spawn(async move {
        let _one = one;
        let ended = futures::FutureExt::catch_unwind(std::panic::AssertUnwindSafe(put_back(&a, &mut c, list))).await;
        let (step, message) = match ended {
            Ok(Ok(words)) => ("done", words),
            Ok(Err(words)) => ("failed", words),
            Err(_) => ("failed", HALF_WAY.to_string()),
        };
        {
            let mut s = STANDS.lock();
            (s.step, s.message) = (step.into(), message);
        }
        // The next restore begins once this one's end is told.
        let _ = telling.await;
    });
    ok(202, "The restore has begun", &json!({"key": key}))
}

/// HALF_WAY is what is said of a restore that stopped after it began to change things.
const HALF_WAY: &str = "The restore stopped part-way. Restore the safety backup made just before it.";

/// put_back does the restore, and answers how it ended in words for the person, well or not.
async fn put_back(a: &A, c: &mut Ctx, list: Vec<Backup>) -> Result<String, String> {
    let mut zips = Vec::new();
    for b in list {
        let path = backup_path(a, &b);
        // One in S3 is fetched beside the others first.
        let fetched = if b.s3.is_empty() {
            None
        } else {
            step("fetch", 0);
            let s3 = S3::of(&a.cfg, &a.http).ok_or("This backup is in S3, and .env no longer holds its keys, so nothing was restored")?;
            fetch(&s3, &b.s3, &path).await.map_err(|e| {
                tracing::error!("backup {}: {e}", b.id);
                "S3 did not give the backup, so nothing was restored; check its keys and try again"
            })?;
            Some(Fetched(path.clone()))
        };
        let (a2, p2, whole, h) = (a.clone(), path.clone(), b.whole, tokio::runtime::Handle::current());
        let checked = tokio::task::spawn_blocking(move || {
            let m = check(&p2, &a2.cfg.upload_dir)?;
            if whole && !holds_files(&m) {
                h.block_on(welcome(&a2, &p2, &m))?;
            }
            anyhow::Ok(m)
        })
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))
        .and_then(|r| r);
        let m = match checked {
            Ok(m) if b.whole || m.company_id == b.tenant_id => m,
            Ok(_) => return Err("This backup is not of the company it is kept under, so nothing was restored".into()),
            Err(e) => {
                tracing::error!("backup {} was not restored: {e}", b.id);
                return Err(e.downcast_ref::<Said>().map_or_else(|| "This backup is damaged, so nothing was restored. Download it again and upload it once more.".into(), |s| s.0.clone()));
            }
        };
        zips.push(Zipped { b, path, m, _fetched: fetched });
    }
    step("safety", 0);
    let u = c.actor().clone();
    let safety = Backup {
        id: new_id(),
        tenant_id: c.tenant().to_string(),
        whole: true,
        status: "running".into(),
        counts: Any(Bson::Document(Document::new())),
        created_at: now(),
        created_by: u.id.clone(),
        by_name: format!("Before restore by {}", u.name),
        ..Default::default()
    };
    let unsaved = "The safety backup failed, so nothing was restored";
    a.db.collection("backups").insert_one(crate::m::to_doc(&safety)).await.map_err(|_| unsaved)?;
    let safety = run_backup(a, safety, false).await;
    if safety.status != "ready" {
        return Err(unsaved.into());
    }
    let mut words = Vec::new();
    for one in &zips {
        words.push(put_one(a, c, one, &safety.id).await.map_err(|e| {
            tracing::error!("restore of backup {} failed: {e}", one.b.id);
            let before = if words.is_empty() { String::new() } else { format!("{}. ", words.join(". ")) };
            before + &e.downcast_ref::<Said>().map_or_else(|| HALF_WAY.to_string(), |s| s.0.clone())
        })?);
    }
    Ok(format!("{}. A safety backup of the database as it was before is in the list.", words.join(". ")))
}

/// put_one puts one backup back, and answers what came.
async fn put_one(a: &A, c: &mut Ctx, one: &Zipped, safety: &str) -> anyhow::Result<String> {
    // The zip is read on a thread of its own: it is plain file work.
    let (a2, path, whole, files, tid, h) = (a.clone(), one.path.clone(), one.b.whole, holds_files(&one.m), one.b.tenant_id.clone(), tokio::runtime::Handle::current());
    let back = tokio::task::spawn_blocking(move || {
        // A record that comes back may name a file deleted since, which a zip still holds.
        archive::keep_deleted(Path::new(&a2.cfg.upload_dir));
        h.block_on(async {
            if files {
                restore_files(&a2, &path).map(|counts| Back { counts, ..Default::default() })
            } else if whole {
                let _closed = Closed::now().await;
                restore_database(&a2, &path).await
            } else {
                step("database", 0);
                restore_from(&a2, &tid, &path).await.map(|counts| Back { counts, companies: vec![tid.clone()], root: None })
            }
        })
    })
    .await
    .map_err(|e| anyhow::anyhow!("{e}"))
    .and_then(|r| r)?;
    if let Err(e) = a.db.collection("backups").update_one(doc! {"_id": &one.b.id}, doc! {"$set": {"back": now().bson()}}).await {
        tracing::warn!("backup {}: saying that it was put back failed: {e}", one.b.id);
    }
    // The person's own account came with the database: from here on the changes are theirs, in their own company.
    if let Some(u) = &back.root {
        let (user_id, tenant_id) = (u.id.clone(), u.tenant_id.clone());
        c.set_session(crate::mdl::Session { user_id, tenant_id, ..c.session().clone() });
        c.set_user(u.clone());
    }
    let what = if files { "the uploaded files".to_string() } else if whole { "the whole database".to_string() } else { format!("company {}", if one.m.company.is_empty() { &one.b.tenant_id } else { &one.m.company }) };
    let detail = format!("Restored {what} from the backup of {}; safety backup {safety}", manifest_time(&one.m));
    if let Err(e) = audit::change(a, c, "restored backup", "backups", &one.b.id, &detail, None, Some(&json!(back.counts))).await {
        tracing::warn!("restore audit failed: {e}");
    }
    let n = |k: &str| back.counts.get(k).copied().unwrap_or(0);
    let of = |n: i64, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let lost = if n("missingFiles") > 0 { format!(", {} could not be written", of(n("missingFiles"), "file", "files")) } else { String::new() };
    if files {
        return Ok(format!("{} and {} are back{lost}", of(n("uploads"), "uploaded file", "uploaded files"), of(n("downloads"), "desktop app", "desktop apps")));
    }
    step("settle", 0);
    settle(a, whole, &back.companies).await;
    super::store::check_low_soon(a, c.tenant());
    Ok(if whole { format!("The database is back, with {}{lost}", of(n("companies"), "company", "companies")) } else { format!("{} is back{lost}", what.replacen("company ", "", 1)) })
}

/// settle makes the server stand on records put back just now: nothing it held in RAM is right any more, and records of an older day get what
/// the start-up gives them (general::start).
async fn settle(a: &A, whole: bool, companies: &[String]) {
    a.lists.clear();
    a.hot.users.clear();
    a.hot.companies.clear();
    a.hot.categories.clear();
    a.old.auth.hot_users.clear();
    a.old.auth.hot_companies.clear();
    super::ram::forget("");
    if whole {
        super::auth::claim_root(a).await;
        super::block::load_blocks(a).await;
        super::loops::sync_company_usernames(a).await;
        super::plans::desktop_parts_once(a).await;
        a.self_emp_seen.lock().clear();
        super::loops::ensure_self_employees(a).await;
    }
    // Storage takes in the designs a backup from before v1.74 keeps apart.
    super::storage::bring_cads(a).await;
    // Records from before phone keys come back without theirs (and the mark that all have them may come back too).
    a.phone_keys_ready.store(false, Ordering::Relaxed);
    if a.db.collection("meta").delete_one(doc! {"_id": "phone-keys-v1"}).await.is_ok() {
        let b = a.clone();
        tokio::spawn(async move { super::loops::fill_phone_keys(&b).await });
    }
    // The search copy is written again: the whole of it, or the company's.
    let (b, tid) = (a.clone(), companies.first().cloned().unwrap_or_default());
    if whole {
        super::search::index(a).set_stale();
        tokio::spawn(async move { super::search::sync_search_index(&b).await });
    } else {
        tokio::spawn(async move { super::search::resync_company(&b, &tid).await });
    }
    // Every company restored reloads its pages.
    for tid in companies {
        super::forget_company(a, tid);
        super::live::changed(a, tid, "all", "");
    }
}

/// Fetched is a copy of a backup in S3, deleted when the restore that needed it is over.
struct Fetched(PathBuf);

impl Drop for Fetched {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// fetch writes a backup in S3 to path, as it arrives.
async fn fetch(s3: &S3, key: &str, path: &Path) -> anyhow::Result<()> {
    use tokio::io::AsyncWriteExt;
    let mut r = s3.get(key).await?;
    tokio::fs::create_dir_all(path.parent().unwrap_or(Path::new("."))).await?;
    let copy = Fetched(path.to_path_buf());
    let mut out = tokio::fs::File::create(path).await?;
    while let Some(b) = r.chunk().await? {
        out.write_all(&b).await?;
    }
    out.flush().await?;
    // Whole: the copy stays for the restore.
    std::mem::forget(copy);
    Ok(())
}

type Archive = zip::ZipArchive<std::fs::File>;

/// check reads a whole backup before anything is changed for it, and answers its manifest. Every file in it has to unpack to what was
/// packed (a zip keeps each one's size and checksum), every line of a collection has to be a document, no upload may leave its company's
/// folder and no installer its own, and the disk needs room for it all. A zip that was cut short, damaged on its way or made up stops here,
/// not half-way through a restore.
fn check(path: &Path, upload_dir: &str) -> anyhow::Result<Manifest> {
    let m = read_manifest(path)?;
    let mut z = zip::ZipArchive::new(std::fs::File::open(path)?)?;
    let mut all = 0u64;
    for i in 0..z.len() {
        all = all.saturating_add(z.by_index_raw(i)?.size());
    }
    if all > MAX_BACKUP_BYTES.max(path.metadata()?.len().saturating_mul(MAX_GROWTH)) {
        anyhow::bail!(Said("This backup unpacks to more than this server accepts, so nothing was restored".into()));
    }
    if disk_full(upload_dir, all as i64) {
        anyhow::bail!(Said(format!("This server's disk has no room for what the backup holds ({} MB, and 10 GB stay free), so nothing was restored", all >> 20)));
    }
    step("check", all);
    uploads_in(&mut z)?;
    downloads_in(&mut z)?;
    let mut buf = vec![0u8; 1 << 20];
    for i in 0..z.len() {
        let mut f = z.by_index(i)?;
        let (name, size) = (f.name()?.to_string(), f.size());
        let mut read = 0u64;
        // A size made up in the zip's list must not let more through than was looked at above.
        let mut count = |n: usize| {
            went(n);
            read += n as u64;
            anyhow::ensure!(read <= size, "{name}: longer than the zip says");
            Ok(())
        };
        // An uploaded file may be called anything, so only a name without a folder is a collection's.
        if let Some(col) = name.strip_suffix(".jsonl").filter(|c| !c.contains('/')) {
            let paths = FILE_COLLECTIONS.contains(&col);
            let mut r = DocReader { r: std::io::BufReader::with_capacity(1 << 20, f), name: col.to_string(), line: String::new() };
            while let Some(d) = r.next_doc()? {
                count(r.line.len())?;
                // An uploaded zip is untrusted: every upload path a record names must stay inside its company's folder.
                let rel = d.get_str("path").unwrap_or_default();
                if paths && !rel.is_empty() && !valid_upload(d.get_str("tid").unwrap_or_default(), rel) {
                    anyhow::bail!("the backup holds an upload outside its company's folder");
                }
            }
        } else {
            loop {
                match f.read(&mut buf)? {
                    0 => break,
                    n => count(n)?,
                }
            }
        }
    }
    Ok(m)
}

/// DocReader reads one collection of a backup line by line, so a large one never sits in memory whole.
struct DocReader<'a> {
    r: std::io::BufReader<zip::read::ZipFile<'a, std::fs::File>>,
    name: String,
    line: String,
}

impl DocReader<'_> {
    /// next_doc is the collection's next document; None at its end.
    fn next_doc(&mut self) -> anyhow::Result<Option<Document>> {
        loop {
            self.line.clear();
            if (&mut self.r).take(MAX_LINE).read_line(&mut self.line)? == 0 {
                return Ok(None);
            }
            if self.line.len() as u64 == MAX_LINE {
                anyhow::bail!("{}: a line is too long", self.name);
            }
            if self.line.trim().is_empty() {
                continue;
            }
            let v: Value = serde_json::from_str(&self.line)?;
            let Bson::Document(d) = Bson::try_from(v)? else { anyhow::bail!("{}: a line is not a document", self.name) };
            return Ok(Some(d));
        }
    }
}

/// open_docs opens one collection of a backup; None: the backup has no such collection.
fn open_docs<'a>(z: &'a mut Archive, name: &str) -> anyhow::Result<Option<DocReader<'a>>> {
    match z.by_name(&format!("{name}.jsonl")) {
        Ok(file) => Ok(Some(DocReader { r: std::io::BufReader::with_capacity(1 << 20, file), name: name.to_string(), line: String::new() })),
        Err(zip::result::ZipError::FileNotFound) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// each_doc gives f every document of one collection of a backup, as it reads them.
fn each_doc(z: &mut Archive, name: &str, mut f: impl FnMut(Document) -> anyhow::Result<()>) -> anyhow::Result<()> {
    if let Some(mut r) = open_docs(z, name)? {
        while let Some(d) = r.next_doc()? {
            f(d)?;
        }
    }
    Ok(())
}

/// unpack writes one upload out of a backup as it reads it, through a file of its own renamed into place, so a large
/// video never sits in memory whole and a reader never sees half a file. Ok(false): the zip's copy could not be read.
pub fn unpack(f: &mut impl Read, dest: &Path) -> std::io::Result<bool> {
    let dir = dest.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o750));
    }
    let tmp = dir.join(format!(".upload-{}", new_id()));
    let mut out = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
    let copied = std::io::copy(f, &mut out).and_then(|_| out.flush());
    drop(out);
    if copied.is_err() {
        let _ = std::fs::remove_file(&tmp);
        return Ok(false);
    }
    std::fs::rename(&tmp, dest).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })?;
    Ok(true)
}

/// valid_collection: a collection name from an uploaded backup is plain letters, digits and _ only.
fn valid_collection(name: &str) -> bool {
    !name.is_empty() && name.len() <= 60 && name.chars().all(|r| r == '_' || r.is_ascii_alphanumeric())
}

/// password_hashes reads the password and M-Pin fields of every document in a collection that has one, by its ID.
async fn password_hashes(a: &A, name: &str) -> Result<HashMap<String, Document>, DbError> {
    let project: Document = SECRET_KEYS.iter().chain(&KEPT_NOW).map(|k| (k.to_string(), Bson::Int32(1))).collect();
    let rows = a.db.collection(name).find(doc! {}, FindOpts::new().projection(project)).await?;
    Ok(rows
        .into_iter()
        .map(|d| {
            let id = id_text(d.get("_id"));
            let kept: Document = d.into_iter().filter(|(k, _)| k != "_id").collect();
            (id, kept)
        })
        .collect())
}

fn id_text(v: Option<&Bson>) -> String {
    match v {
        Some(Bson::String(s)) => s.clone(),
        Some(o) => o.to_string(),
        None => String::new(),
    }
}

/// as_now makes a row of a backup keep what it is today: a backup never sets a password, an M-Pin or a computer's token, and an account
/// or company that is here (now) keeps those it has, and whether it is open.
fn as_now(d: &mut Document, now: Option<&Document>) {
    for k in SECRET_KEYS {
        d.remove(k);
    }
    if let Some(now) = now {
        for k in KEPT_NOW {
            d.remove(k);
        }
        d.extend(now.iter().filter(|(k, _)| SECRET_KEYS.contains(&k.as_str()) || KEPT_NOW.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())));
    }
}

/// Root is the root account as it is once a database is put back, with its company when the backup has none for it. other says it is not
/// the account that is root now.
struct Root {
    user: Document,
    company: Option<Document>,
    other: bool,
}

/// root_after works out who is root after a restore, before anything is changed: the account goes in ahead of everybody else's, so root is
/// never without one, and a restore cut off half-way leaves the way back to Backups open. A backup never says who root is (a claim of
/// its own is left out), but it may hold root's account:
/// - the same account: it comes back as the backup has it, with the password of today;
/// - another account with root's email: the person moved here from another server, and signed in on this one before it held anything
///   (auth.rs open_first) or signed up again. The backup's is their real one, with their company, so it is root from here on, with the
///   password of today, and the one of this server goes, as its records do;
/// - none: root's account and company stay beside what the backup brings. A name, GSTIN, email or company ID that somebody in the backup
///   has too is theirs.
async fn root_after(a: &A, z: &mut Archive, root_id: &str) -> anyhow::Result<Root> {
    let users = a.db.collection("users");
    let Some(mut now) = users.find_one(doc! {"_id": root_id}, FindOpts::new()).await? else { anyhow::bail!("there is no root account") };
    let text = |d: &Document, k: &str| d.get_str(k).unwrap_or_default().to_string();
    let (email, name) = (text(&now, "email"), text(&now, "uname"));
    let (mut same, mut heir, mut name_taken) = (None, None, false);
    each_doc(z, "users", |d| {
        if id_text(d.get("_id")) == root_id {
            same = Some(d);
        } else if !email.is_empty() && text(&d, "email") == email {
            heir = Some(d);
        } else {
            name_taken |= !name.is_empty() && text(&d, "uname") == name;
        }
        Ok(())
    })?;
    let other = same.is_none() && heir.is_some();
    if other && heir.as_ref().is_some_and(|d| text(d, "role") != "owner") {
        anyhow::bail!(Said(format!("In this backup {email} belongs to a team member, who cannot be the root account, so nothing was restored. Change that person's email on the old server, then download its database again.")));
    }
    let had = same.is_some() || heir.is_some();
    let mut user = match same.or(heir) {
        Some(mut d) => {
            as_now(&mut d, Some(&now));
            d
        }
        None => {
            if name_taken {
                now.remove("uname");
            }
            // The other companies it ran here go with their records.
            for k in ["firms", "last_tid"] {
                now.remove(k);
            }
            now
        }
    };
    user.insert("root", true);
    let tid = text(&user, "tid");
    let mut held = false;
    let mut company = a.db.collection("companies").find_one(doc! {"_id": &tid}, FindOpts::new()).await?;
    let mut theirs: Vec<&str> = Vec::new();
    each_doc(z, "companies", |d| {
        held |= id_text(d.get("_id")) == tid;
        if let Some(co) = &company {
            theirs.extend(["slug", "uname", "gstin", "email"].into_iter().filter(|k| !text(co, k).is_empty() && text(co, k) == text(&d, k)));
        }
        Ok(())
    })?;
    if held {
        company = None;
    } else if company.is_none() {
        anyhow::bail!(if had { "the backup has root's account without its company" } else { "root's company is missing" });
    }
    if let Some(co) = &mut company {
        for k in theirs {
            match k {
                "slug" => co.insert(k, format!("{}-{}", text(co, k).chars().take(40).collect::<String>().trim_end_matches('-'), &new_id()[..6])),
                _ => co.remove(k),
            };
            if k == "gstin" {
                co.remove("gstin_ok"); // it says who the GSTIN belongs to, and goes with it
            }
        }
    }
    Ok(Root { user, company, other })
}

/// join_backups keeps the list of backups this server's own while a database is put back: the backup's list is of its own day, and of the
/// server it was made on. A backup it names that is not listed here comes in only when its zip is within reach: on this server, or in the
/// bucket, which a new server shares with the old one when it has its .env.
async fn join_backups(a: &A, z: &mut Archive) -> anyhow::Result<i64> {
    let mut rows = Vec::new();
    each_doc(z, "backups", |d| {
        rows.push(d);
        Ok(())
    })?;
    let list = a.db.collection("backups");
    let mut bucket: Option<Vec<String>> = None;
    let mut n = 0;
    for d in rows {
        let Ok(b) = crate::m::from_doc::<Backup>(d.clone()) else { continue };
        // An uploaded zip is untrusted, and a backup's IDs are its place on the disk.
        let placed = uuid::Uuid::parse_str(&b.id).is_ok() && (b.whole || uuid::Uuid::parse_str(&b.tenant_id).is_ok());
        if !placed || b.status != "ready" || list.count_limit(doc! {"_id": &b.id}, 1).await? > 0 {
            continue;
        }
        let there = if b.s3.is_empty() {
            backup_path(a, &b).is_file()
        } else {
            if bucket.is_none() {
                bucket = Some(match S3::of(&a.cfg, &a.http) {
                    Some(s3) => s3.keys().await.inspect_err(|e| tracing::warn!("backups in S3 could not be listed: {e}")).unwrap_or_default(),
                    None => Vec::new(),
                });
            }
            bucket.as_ref().is_some_and(|keys| keys.contains(&b.s3))
        };
        if there {
            list.insert_one(d).await?;
            n += 1;
        }
    }
    Ok(n)
}

/// Back is what a restore brought: how many of everything, the companies it holds, and root's account when another one is root now.
#[derive(Default)]
struct Back {
    counts: BTreeMap<String, i64>,
    companies: Vec<String>,
    root: Option<User>,
}

/// homes says which database each collection of a backup goes to, names them, and counts the bytes the backup unpacks to.
fn homes(a: &A, m: &Manifest, z: &mut Archive) -> anyhow::Result<(HashMap<String, Database>, Vec<String>, u64)> {
    // A backup from version 5 on names each collection's database; one from before, the main database alone, goes where each
    // collection lives now. A collection of a part this server does not know is left out.
    let mut home: HashMap<String, Database> = HashMap::new();
    if let Some(dbs) = &m.databases {
        for (part, list) in dbs {
            for name in list {
                let db = if part == ONE_STATISTICS { Some(stats_home(a, name)) } else { part_db(a, part) };
                if let Some(db) = db {
                    home.insert(name.clone(), db.clone());
                }
            }
        }
    }
    let mut names = Vec::new();
    let mut all = 0;
    for i in 0..z.len() {
        let f = z.by_index_raw(i)?;
        all += f.size();
        if let Some(name) = f.name()?.strip_suffix(".jsonl") {
            if !name.contains('/') && valid_collection(name) && !NOT_BACKED_UP.contains(&name) {
                if !home.contains_key(name) && m.databases.is_none() {
                    home.insert(name.to_string(), db_of(a, name).clone());
                }
                if home.contains_key(name) {
                    names.push(name.to_string());
                }
            }
        }
    }
    if !names.iter().any(|n| n == "companies") || !names.iter().any(|n| n == "users") {
        anyhow::bail!(Said("This backup holds no companies or accounts, so nothing was restored".into()));
    }
    Ok((home, names, all))
}

/// welcome finds out, before anything changes, what a backup of the database that is whole may still be refused for: it holds no accounts,
/// or nobody in it can be root here. restore_database would find it out too, but the files that go back with it are here by then.
async fn welcome(a: &A, path: &Path, m: &Manifest) -> anyhow::Result<()> {
    let mut z = zip::ZipArchive::new(std::fs::File::open(path)?)?;
    homes(a, m, &mut z)?;
    let root = super::auth::claim_root(a).await;
    root_after(a, &mut z, &root).await.map(|_| ())
}

/// restore_database replaces every collection a whole backup holds with its documents, each in its own database, and
/// writes back the uploads it carries; uploads here that the backup lacks stay. Accounts keep the password hash they
/// have now (a backup holds none); one the backup brings back that is no longer here has none, and signs in after an
/// emailed reset. The zip was read through before (check).
async fn restore_database(a: &A, path: &Path) -> anyhow::Result<Back> {
    let m = read_manifest(path)?;
    let mut z = zip::ZipArchive::new(std::fs::File::open(path)?)?;
    let mut counts: BTreeMap<String, i64> = BTreeMap::new();
    let (home, mut names, all) = homes(a, &m, &mut z)?;
    // The companies, the accounts and the marks go first, one after another: whoever asks meanwhile (root's page) is known all along.
    names.sort_by_key(|n| ["companies", "users", "meta"].iter().position(|x| x == n).unwrap_or(3));
    let uploads = uploads_in(&mut z)?;
    let mut hashes: HashMap<&str, HashMap<String, Document>> = HashMap::new();
    for name in KEPT_HASHES {
        hashes.insert(name, password_hashes(a, name).await?);
    }
    let root_id = super::auth::claim_root(a).await;
    let root = root_after(a, &mut z, &root_id).await?;
    let person: User = crate::m::from_doc(root.user.clone())?;
    let claim = doc! {"_id": "root", "user": &person.id, "email": &person.email, "at": now().bson()};
    // Who may see a Storage file stays as it is now, and no outside link comes back: one ended since the backup, or a
    // one-time download taken since, would open again.
    let mut shown: HashMap<String, Document> = HashMap::new();
    if names.iter().any(|n| n == "storage_items") {
        for d in home["storage_items"].collection("storage_items").find(doc! {}, FindOpts::new().projection(doc! {"priv": 1, "acc": 1})).await? {
            shown.insert(id_text(d.get("_id")), d);
        }
    }
    let mut companies: Vec<String> = root.company.iter().map(|d| id_text(d.get("_id"))).collect();
    step("database", all);
    for name in &names {
        if name == "backups" {
            counts.insert(name.clone(), join_backups(a, &mut z).await?);
            continue;
        }
        let c = home[name].collection(name);
        // The claim is never away, not for a moment: a server without one takes the next person .env names for its root.
        c.delete_many(if name == "meta" { doc! {"_id": {"$ne": "root"}} } else { doc! {} }).await?;
        let own = match name.as_str() {
            "users" => Some(&root.user),
            "companies" => root.company.as_ref(),
            _ => None,
        };
        if let Some(d) = own {
            c.insert_one(d.clone()).await.map_err(|e| anyhow::anyhow!("keeping the root account: {e}"))?;
        }
        if name == "users" {
            a.db.collection("meta").replace_one(doc! {"_id": "root"}, claim.clone(), true).await?;
            if root.other {
                let n = super::auth::carry_sessions(a, &root_id, &person).await?;
                tracing::info!("root account: {} came with the backup and is root now; {n} sessions are theirs", person.id);
            }
            a.forget_user(&[&root_id, &person.id]).await;
        }
        let (mut n, mut batch) = (i64::from(own.is_some()), Vec::with_capacity(500));
        // Read and written 500 documents at a time.
        if let Some(mut r) = open_docs(&mut z, name)? {
            while let Some(mut d) = r.next_doc().map_err(|e| anyhow::anyhow!("{name}: {e}"))? {
                went(r.line.len());
                let id = id_text(d.get("_id"));
                // Root's account is in place already, and so is the claim.
                if (name == "users" && id == person.id) || (name == "meta" && id == "root") {
                    continue;
                }
                as_now(&mut d, hashes.get(name.as_str()).and_then(|m| m.get(&id)));
                match name.as_str() {
                    "users" => {
                        d.remove("root");
                    }
                    "companies" => companies.push(id),
                    "storage_items" => {
                        for k in ["share_tok", "share_one", "links"] {
                            d.remove(k);
                        }
                        if let Some(now) = shown.remove(&id) {
                            for k in ["priv", "acc"] {
                                d.remove(k);
                            }
                            d.extend(now.into_iter().filter(|(k, _)| k != "_id"));
                        }
                    }
                    _ => {}
                }
                n += 1;
                batch.push(d);
                if batch.len() == 500 {
                    c.insert_many(std::mem::take(&mut batch), false).await.map_err(|e| anyhow::anyhow!("{name}: {e}"))?;
                }
            }
        }
        if !batch.is_empty() {
            c.insert_many(batch, false).await.map_err(|e| anyhow::anyhow!("{name}: {e}"))?;
        }
        counts.insert(name.clone(), n);
    }
    put_uploads(a, &mut z, uploads, &mut counts)?;
    // Each company's metals and metal stock follow its restored records.
    for tid in &companies {
        restored_books(a, tid).await?;
    }
    Ok(Back { counts, companies, root: root.other.then_some(person) })
}

/// uploads_in are the places of the uploaded files in a backup. An uploaded zip is untrusted, so a file outside a
/// company's folder refuses the whole backup.
fn uploads_in(z: &mut Archive) -> anyhow::Result<Vec<usize>> {
    let mut uploads = Vec::new();
    for i in 0..z.len() {
        let f = z.by_index_raw(i)?;
        if let Some(rel) = f.name()?.strip_prefix("uploads/") {
            if rel.ends_with('/') {
                continue;
            }
            let tid = rel.split('/').next().unwrap_or_default();
            if uuid::Uuid::parse_str(tid).is_err() || !valid_upload(tid, rel) {
                anyhow::bail!("the backup holds an upload outside its company's folder");
            }
            uploads.push(i);
        }
    }
    Ok(uploads)
}

/// downloads_in are the places of the installers in a backup. One with a name no installer has refuses the whole backup, as a file
/// outside a company's folder does.
fn downloads_in(z: &mut Archive) -> anyhow::Result<Vec<usize>> {
    let mut found = Vec::new();
    for i in 0..z.len() {
        let f = z.by_index_raw(i)?;
        if let Some(name) = f.name()?.strip_prefix("downloads/").filter(|n| !n.is_empty()) {
            anyhow::ensure!(installer_name(name), "the backup holds a download that is no installer");
            found.push(i);
        }
    }
    Ok(found)
}

/// put_downloads writes AnnexOne Desktop's installers back into DOWNLOAD_DIR, each with the day it was published, and counts them.
fn put_downloads(a: &A, z: &mut Archive, published: &BTreeMap<String, String>, counts: &mut BTreeMap<String, i64>) -> anyhow::Result<()> {
    for i in downloads_in(z)? {
        let mut f = z.by_index(i)?;
        went(f.size() as usize);
        let name = f.name()?.trim_start_matches("downloads/").to_string();
        let path = Path::new(&a.cfg.download_dir).join(&name);
        let put = unpack(&mut f, &path)?;
        if let Some(at) = published.get(&name).and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok()).filter(|_| put) {
            std::fs::File::options().write(true).open(&path)?.set_modified(at.into())?;
        }
        *counts.entry(if put { "downloads" } else { "missingFiles" }.into()).or_insert(0) += 1;
    }
    Ok(())
}

/// put_uploads writes those files back under UPLOAD_DIR, and counts them.
fn put_uploads(a: &A, z: &mut Archive, uploads: Vec<usize>, counts: &mut BTreeMap<String, i64>) -> anyhow::Result<()> {
    for i in uploads {
        let mut f = z.by_index(i)?;
        went(f.size() as usize);
        let rel = f.name()?.trim_start_matches("uploads/").to_string();
        let path = upload_path(a, &rel);
        let packed = path.parent().is_some_and(|d| d.ends_with(archive::FOLDER));
        let (key, n) = match unpack(&mut f, &path)? {
            true if packed => ("uploads", std::fs::File::open(&path).map_or(1, |z| archive::holds(&z))),
            true => ("uploads", 1),
            false => ("missingFiles", 1),
        };
        *counts.entry(key.into()).or_insert(0) += n;
    }
    Ok(())
}

/// restore_files writes the files of a backup of the files alone back, and the installers; what is here that it lacks stays.
fn restore_files(a: &A, path: &Path) -> anyhow::Result<BTreeMap<String, i64>> {
    let m = read_manifest(path)?;
    let mut z = zip::ZipArchive::new(std::fs::File::open(path)?)?;
    let mut all = 0;
    for i in 0..z.len() {
        all += z.by_index_raw(i)?.size();
    }
    step("files", all);
    let mut counts = BTreeMap::new();
    let uploads = uploads_in(&mut z)?;
    put_uploads(a, &mut z, uploads, &mut counts)?;
    put_downloads(a, &mut z, &m.downloads, &mut counts)?;
    Ok(counts)
}

/// record_kinds are the collections a company backup from before holds, besides its uploads.
fn record_kinds() -> Vec<&'static str> {
    let mut k: Vec<&str> = RECORD_KINDS.to_vec();
    k.sort();
    k.push("settlements");
    k
}

/// restore_from puts back one company's records, images, files and folders from a company backup made before backups
/// held the whole database. Team accounts, business details and the activity log stay as they are.
async fn restore_from(a: &A, tid: &str, path: &Path) -> anyhow::Result<BTreeMap<String, i64>> {
    let mut z = zip::ZipArchive::new(std::fs::File::open(path)?)?;
    let mut counts = BTreeMap::new();
    let uploads = ["images", "files", "folders"];
    let mut names = record_kinds();
    names.extend(uploads);
    let mut all: Vec<(&str, Vec<Document>)> = Vec::new();
    for name in &names {
        let mut docs = Vec::new();
        each_doc(&mut z, name, |d| {
            if d.get_str("tid").ok() == Some(tid) {
                // An uploaded zip is untrusted: every upload path must stay inside this company's folder.
                let rel = d.get_str("path").unwrap_or_default();
                if uploads.contains(name) && !rel.is_empty() && !valid_upload(tid, rel) {
                    anyhow::bail!("the backup holds an upload outside its company's folder");
                }
                docs.push(d);
            }
            Ok(())
        })?;
        all.push((name, docs));
    }
    for (name, docs) in all {
        let c = col(a, name);
        c.delete_many(doc! {"tid": tid}).await?;
        for chunk in docs.chunks(500) {
            c.insert_many(chunk.to_vec(), false).await?;
        }
        counts.insert(name.to_string(), docs.len() as i64);
        if !uploads.contains(&name) {
            continue;
        }
        for d in &docs {
            let rel = d.get_str("path").unwrap_or_default();
            if rel.is_empty() {
                continue;
            }
            let found = match z.by_name(&format!("uploads/{rel}")) {
                Ok(mut f) => unpack(&mut f, &upload_path(a, rel))?,
                Err(_) => false,
            };
            if !found {
                *counts.entry("missingFiles".into()).or_insert(0) += 1;
            }
        }
    }
    restored_books(a, tid).await?;
    Ok(counts)
}

/// restored_books keeps a company in step with its restored records: its metals, and its metal stock balances, which
/// are the sum of its metal stock entries (stock checks move nothing).
async fn restored_books(a: &A, tid: &str) -> anyhow::Result<()> {
    restored_metals(a, tid).await?;
    let rows = col(a, "commodities").find(doc! {"tid": tid, "dir": {"$ne": "check"}, "is_delete": {"$ne": true}}, FindOpts::new().projection(doc! {"c": 1, "dir": 1, "wt": 1})).await?;
    let mut sums: BTreeMap<String, i64> = BTreeMap::new();
    for r in rows {
        let wt = super::util::bson_i64(r.get("wt"));
        let signed = if r.get_str("dir").ok() == Some("out") { -wt } else { wt };
        *sums.entry(r.get_str("c").unwrap_or_default().to_string()).or_insert(0) += signed;
    }
    let (mut fg, mut fs, mut fx) = (0i64, 0i64, Document::new());
    for (m, wt) in sums {
        match m.as_str() {
            "G" | "Gold" => fg = wt,
            "S" | "Silver" => fs = wt,
            "" => {}
            other => {
                fx.insert(other, wt);
            }
        }
    }
    a.db.collection("companies").update_one(doc! {"_id": tid}, set_fields(doc! {"fg": fg, "fs": fs, "fx": fx})).await?;
    Ok(())
}

/// restored_metals keeps the company's metals in step with restored records: a metal removed since the backup was taken
/// comes back to the list (as precious, its type unknown).
async fn restored_metals(a: &A, tid: &str) -> anyhow::Result<()> {
    let company = read_company(a, tid).await?;
    let mut used: Vec<String> = Vec::new();
    for kind in record_kinds() {
        for v in col(a, kind).distinct("c", doc! {"tid": tid, "c": {"$nin": [Bson::Null, ""]}}).await? {
            if let Some(s) = v.as_str() {
                used.push(crate::mdl::metal_name(s).to_string());
            }
        }
    }
    used.sort();
    used.dedup();
    let mut s = settings_of(&company);
    let mut missing = false;
    for m in used {
        if !known_metal(&s, &m) && valid_metal_name(&m) {
            s.metals.push(MetalSetting { name: m, kind: "precious".into(), unit: "g".into(), decimals: s.weight_decimals, ..Default::default() });
            missing = true;
        }
    }
    if missing && s.metals.len() <= 20 {
        a.db.collection("companies").update_one(doc! {"_id": tid}, doc! {"$set": {"set": crate::m::to_bson(&s)}}).await?;
    }
    Ok(())
}

/// delete_backup: DELETE /backups/:id, any but a running one.
pub async fn delete_backup(a: A, c: Ctx) -> Res {
    require_root(&c)?;
    let (ar, cr, id) = (&a, &c, c.param("id").to_string());
    let idr = &id;
    let b = audit::tx(&a, || async move {
        let Some(d) = ar.db.collection("backups").find_one_and_delete(doc! {"_id": idr, "status": {"$ne": "running"}}, None, None).await? else { return Err(DbError::NoDocuments) };
        let b: Backup = crate::m::from_doc(d).map_err(DbError::db)?;
        let detail = format!("Backup of {}", b.created_at.chrono().format("%Y-%m-%d %H:%M:%S"));
        audit::change(ar, cr, "deleted backup", "backups", &b.id, &detail, Some(&audit::snap(&b)), None).await?;
        Ok(b)
    })
    .await
    .map_err(|e| super::web::db_error(&e))?;
    let _ = tokio::fs::remove_file(backup_path(&a, &b)).await;
    if let (false, Some(s3)) = (b.s3.is_empty(), S3::of(&a.cfg, &a.http)) {
        if let Err(e) = s3.delete(&b.s3).await {
            tracing::warn!("backup {}: deleting it from S3 failed: {e}", b.id);
            return done(200, "Backup taken off the list, but S3 did not delete its file");
        }
    }
    done(200, "Backup deleted")
}

/// AUTO_BACKUP_LIMIT is how long an automatic backup of the database may take, its way to S3 too; AUTO_BACKUP_RETRY how long the next
/// try waits after one that did not finish.
const AUTO_BACKUP_LIMIT: Duration = Duration::from_secs(8 * 3600);
const AUTO_BACKUP_RETRY_MS: i64 = 6 * 3600 * 1000;

/// auto_backups backs the database up once a day, to S3 when .env holds its keys (store_away keeps the newest five
/// there), and keeps the newest five automatic backups that are on this server.
pub fn auto_backups(a: &A) {
    let a = a.clone();
    tokio::spawn(async move {
        tokio::select! {
            _ = a.quit.cancelled() => return,
            _ = tokio::time::sleep(Duration::from_secs(60)) => {}
        }
        loop {
            super::lead::turn().await;
            sweep(&a).await;
            let _ = tokio::time::timeout(AUTO_BACKUP_LIMIT, backup_due(&a)).await;
            tokio::select! {
                _ = a.quit.cancelled() => return,
                _ = tokio::time::sleep(Duration::from_secs(3600)) => {}
            }
        }
    });
}

/// nothing_yet says that this server holds nobody's work: a new one, with its root account at most. A backup of it is worth nothing, and
/// it would do harm: a server that takes over from another has its .env, so both keep their backups in one bucket, where every backup of
/// nothing pushes out one of the old server's five.
async fn nothing_yet(a: &A) -> bool {
    if !matches!(a.db.collection("companies").count_limit(doc! {}, 2).await, Ok(0 | 1)) {
        return false;
    }
    // Every company has the employee Self from its first day.
    for kind in RECORD_KINDS.iter().filter(|k| **k != "employees").chain(&["storage_items", "images"]) {
        if !matches!(col(a, kind).count_limit(doc! {}, 1).await, Ok(0)) {
            return false;
        }
    }
    true
}

async fn backup_due(a: &A) {
    // One made while a restore runs would hold half of each.
    if ONE_RESTORE.try_lock().is_err() || nothing_yet(a).await {
        return;
    }
    let backups = a.db.collection("backups");
    let newest = FindOpts::new().sort(doc! {"c_at": -1});
    let last: Option<Backup> = backups.find_one_as(doc! {"auto": true, "all": true, "status": "ready"}, newest.clone()).await.ok().flatten();
    if last.is_some_and(|l| now().ms() - l.created_at.ms() < 24 * 3600 * 1000) {
        return;
    }
    // A run that failed, ran out of time or was cut off by a restart waits before the next: each reads the whole
    // database, and trying again every hour after one that cannot finish would keep it busy around the clock.
    let tried: Option<Backup> = backups.find_one_as(doc! {"auto": true, "all": true}, newest.clone()).await.ok().flatten();
    if tried.is_some_and(|t| t.status != "ready" && now().ms() - t.created_at.ms() < AUTO_BACKUP_RETRY_MS) {
        return;
    }
    let b = Backup { id: new_id(), whole: true, status: "running".into(), auto: true, counts: Any(Bson::Document(Document::new())), created_at: now(), by_name: "Automatic".into(), ..Default::default() };
    if let Err(e) = backups.insert_one(crate::m::to_doc(&b)).await {
        tracing::warn!("automatic backup: {e}");
        return;
    }
    if run_backup(a, b, true).await.status != "ready" {
        return;
    }
    // Those in S3 are counted there. The daily company backups made before go once one of the whole database is ready,
    // as it holds them all.
    drop_backups(a, doc! {"auto": true, "all": true, "s3": {"$exists": false}}, KEEP_BACKUPS).await;
    drop_backups(a, doc! {"auto": true, "all": {"$ne": true}}, 0).await;
}
