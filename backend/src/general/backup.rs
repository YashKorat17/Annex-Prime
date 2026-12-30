//! Backups are of every company's data, and only the root account sees them. A backup is a zip holding manifest.json
//! and one of two parts: the database, one <collection>.jsonl per collection of every database (MongoDB canonical
//! extended JSON, so dates survive): the main one, the uploads' and the statistics' three; or the files,
//! uploads/<path> for every file in UPLOAD_DIR, those packed away among them (archive.rs), in the zips they are in. What
//! packing makes smaller is packed hard. The automatic daily backup is of the database alone and goes to S3
//! (s3.rs) when .env holds its keys, the newest five kept; without them it stays on this server. Root downloads either
//! part on its own.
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
use super::files::{upload_path, valid_upload};
use super::s3::S3;
use crate::commodities::metals::{known_metal, settings_of, valid_metal_name, RECORD_KINDS};
use super::store::{col, db_of, read_company, set_fields, stats_home, FILE_COLLECTIONS};
use super::util::{ist, new_id, now};
use super::web::{done, fail, list_limit, ok, reply, Ctx, Res, E};
use super::A;
use crate::db::{Database, DbError, FindOpts};
use crate::m::Time;
use crate::mdl::{Any, Backup, MetalSetting};
use crate::models::is_zero_i64;

const MAX_BACKUP_UPLOAD: u64 = 1 << 30;
const BACKUP_VERSION: i64 = 6;
/// DEFLATED_BACKUP is what backups were before v2.15, but for how they are packed.
const DEFLATED_BACKUP: i64 = 5;
const WHOLE_BACKUP: i64 = 4;
const COMPANY_BACKUP: i64 = 3;
/// KEEP_BACKUPS is how many database backups stay in S3, and how many automatic ones on this server without it.
const KEEP_BACKUPS: i64 = 5;
/// FILES is the part of a backup that holds the uploaded files; a blank part is the database.
const FILES: &str = "files";
/// What a backup may unpack to. An uploaded zip is untrusted: a few MB of zip can claim terabytes.
const MAX_BACKUP_DOCS: u64 = 1 << 30;
const MAX_BACKUP_BYTES: u64 = 8 << 30;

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

/// write_backup writes every collection of every database, or (files) every file in UPLOAD_DIR, to one zip. It reads
/// and writes as it goes, so a collection never sits in memory whole; it runs on a thread of its own (run_backup).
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
        if files {
            pack_uploads(Path::new(&a.cfg.upload_dir), &mut z, packed, &mut counts)?;
        }
        let manifest = Manifest {
            version: BACKUP_VERSION,
            database: a.cfg.database.clone(),
            collections: names,
            databases: (!files).then(|| lists.clone()),
            uploads: counts.get("uploads").copied().unwrap_or(0),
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

/// pack_uploads writes every file in UPLOAD_DIR into a backup, videos too: the records point at them, and without them a restore
/// shows broken pictures. One that is packed already (a photo, a video) goes in as it is, which is quicker and no larger; a mesh or
/// a drawing is packed as packed says.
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
            let name = place(&p)?;
            let added = std::fs::File::open(&p).and_then(|mut f| {
                let hard = !archive::packed_kind(&p) && archive::shrinks(&mut f)?;
                z.start_file(name, if hard { packed } else { stored }).map_err(std::io::Error::other)?;
                std::io::copy(&mut f, z).map(|_| ())
            });
            match added {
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

/// list_backups: GET /backups?limit=, every backup of this server, newest first (15 unless asked, up to 200), and the
/// S3 bucket the automatic ones go to, blank without one.
pub async fn list_backups(a: A, c: Ctx) -> Res {
    require_root(&c)?;
    let limit = list_limit(&c, 200)?;
    let rows: Vec<Backup> = a.db.collection("backups").find_as(doc! {}, FindOpts::new().sort(doc! {"c_at": -1}).limit(limit)).await.map_err(E::from)?;
    let bucket = S3::of(&a.cfg, &a.http).map(|s| s.bucket).unwrap_or_default();
    reply(200, &json!({"data": crate::m::json(&rows), "bucket": bucket, "limit": limit, "message": format!("{} backups", rows.len())}))
}

/// add_backup is POST /backups: a form with a file keeps that uploaded backup; ?make=database or ?make=files writes
/// that part to a zip for root to download; without it the database is backed up now, as every day does.
pub async fn add_backup(a: A, c: Ctx) -> Res {
    if c.content_type().starts_with("multipart/") {
        return upload_backup(a, c).await;
    }
    create_backup(a, c).await
}

/// create_backup starts a backup in the background; the list shows it as running until it is ready.
async fn create_backup(a: A, c: Ctx) -> Res {
    require_root(&c)?;
    let make = c.query("make").to_string();
    if !["", "database", FILES].contains(&make.as_str()) {
        return Err(fail(400, "Back up the database or the files"));
    }
    let files = make == FILES;
    let what = if files { "the uploaded files" } else { "the database" };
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
    let stamp = b.created_at.chrono().with_timezone(&ist()).format("%Y-%m-%d-%H%M");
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

/// upload_backup adds a downloaded backup back to the list, for example on a new server: one of the whole database, or
/// one company's from before.
async fn upload_backup(a: A, mut c: Ctx) -> Res {
    require_root(&c)?;
    // The zip is written as it arrives, never whole in memory, beside the whole-database backups.
    let dir = Path::new(&a.cfg.backup_dir).join("database");
    let file = match c.form_to_disk("file", &dir, MAX_BACKUP_UPLOAD).await {
        Ok((_, Some(f))) => f,
        Ok((_, None)) => return Err(fail(400, "Choose an AnnexOne backup .zip file")),
        Err(r) if r.status() == 500 => return Err(fail(500, "The backup could not be stored")),
        Err(_) => return Err(fail(400, "The file could not be read")),
    };
    let u = c.actor();
    let mut b = Backup {
        id: new_id(),
        tenant_id: c.tenant().to_string(),
        whole: true,
        status: "ready".into(),
        size: file.size as i64,
        counts: Any(Bson::Document(Document::new())),
        created_at: now(),
        created_by: u.id.clone(),
        by_name: format!("{} (uploaded)", u.name),
        ..Default::default()
    };
    // Stored as a whole-database backup until its manifest says otherwise, then moved beside its company's.
    let mut path = backup_path(&a, &b);
    if tokio::fs::rename(&file.path, &path).await.is_err() {
        let _ = tokio::fs::remove_file(&file.path).await;
        return Err(fail(500, "The backup could not be stored"));
    }
    let p2 = path.clone();
    let mut m = tokio::task::spawn_blocking(move || read_manifest(&p2)).await.map_err(|e| anyhow::anyhow!("{e}")).and_then(|r| r);
    if let Ok(man) = &m {
        if man.version == COMPANY_BACKUP {
            (b.whole, b.tenant_id, b.company) = (false, man.company_id.clone(), man.company.clone());
            let moved = backup_path(&a, &b);
            let res = if man.company_id.is_empty() || man.company_id.contains(['/', '\\', '.', ':']) {
                Err(anyhow::anyhow!("no company"))
            } else {
                let dir = moved.parent().map(Path::to_path_buf).unwrap_or_default();
                async { tokio::fs::create_dir_all(&dir).await?; tokio::fs::rename(&path, &moved).await }.await.map_err(anyhow::Error::from)
            };
            match res {
                Ok(()) => path = moved,
                Err(e) => m = Err(e),
            }
        }
    }
    let Ok(m) = m else {
        let _ = tokio::fs::remove_file(&path).await;
        return Err(fail(400, "This is not an AnnexOne backup"));
    };
    if holds_files(&m) {
        b.part = FILES.into();
    }
    b.counts = Any(Bson::Document(m.counts.iter().map(|(k, v)| (k.clone(), Bson::Int64(*v))).collect()));
    let detail = format!("Backup from {}", manifest_time(&m));
    let (ar, cr, br, dr) = (&a, &c, &b, &detail);
    let saved = audit::tx(&a, || async move {
        ar.db.collection("backups").insert_one(crate::m::to_doc(br)).await?;
        audit::change(ar, cr, "uploaded backup", "backups", &br.id, dr, None, Some(&audit::snap(br))).await
    })
    .await;
    if let Err(e) = saved {
        let _ = tokio::fs::remove_file(&path).await;
        return Err(super::web::db_error(&e));
    }
    ok(201, "Backup uploaded. You can restore it from the list.", &b)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RestoreIn {
    confirm: String,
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

/// closed says a request has to wait for the restore: all but the restore's own page and the status.
pub fn closed(path: &str) -> bool {
    (closed_here() || ELSEWHERE.load(Ordering::Acquire)) && path != "/api/status" && !path.starts_with("/api/backups")
}

/// restore_backup puts a backup back: a database backup replaces every collection it holds, every company's; a backup
/// of the files writes each of them back and deletes none; a company backup from before replaces that company's records,
/// images and files. A safety backup of the database is taken first, and stays on this server. Accounts keep their passwords, M-Pins and the request log stay as they are, and the safety backup and restored backup entries stay ready in the list. Not one
/// transaction (a restore can be far larger than one holds); a failed restore is undone by restoring the safety backup.
pub async fn restore_backup(a: A, c: Ctx) -> Res {
    require_root(&c)?;
    if !c.json::<RestoreIn>().is_ok_and(|i| i.confirm == "RESTORE") {
        return Err(fail(400, "Type RESTORE to confirm"));
    }
    let Ok(_one) = ONE_RESTORE.try_lock() else { return Err(fail(409, "A restore is running already; wait until it ends")) };
    let b = find_backup(&a, c.param("id")).await?;
    let path = backup_path(&a, &b);
    // One in S3 is fetched beside the others first, and its copy goes when the restore ends.
    let _fetched = if b.s3.is_empty() {
        None
    } else {
        let s3 = S3::of(&a.cfg, &a.http).ok_or_else(|| fail(409, "This backup is in S3, and .env no longer holds its keys"))?;
        fetch(&s3, &b.s3, &path).await.map_err(|e| {
            tracing::error!("backup {}: {e}", b.id);
            fail(502, "S3 did not give the backup, so nothing was restored; check its keys and try again")
        })?;
        Some(Fetched(path.clone()))
    };
    let p2 = path.clone();
    let m = match tokio::task::spawn_blocking(move || read_manifest(&p2)).await {
        Ok(Ok(m)) if b.whole || m.company_id == b.tenant_id => m,
        _ => return Err(fail(400, "This backup cannot be read")),
    };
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
    a.db.collection("backups").insert_one(crate::m::to_doc(&safety)).await.map_err(E::from)?;
    let safety = run_backup(&a, safety, false).await;
    if safety.status != "ready" {
        return Err(fail(500, "The safety backup failed, so nothing was restored"));
    }
    // The zip is read on a thread of its own: it is plain file work.
    let (a2, p3, whole, files, tid, safety_id, bid, h) = (a.clone(), path.clone(), b.whole, holds_files(&m), b.tenant_id.clone(), safety.id.clone(), b.id.clone(), tokio::runtime::Handle::current());
    let res = tokio::task::spawn_blocking(move || {
        // A record that comes back may name a file deleted since, which a zip still holds.
        archive::keep_deleted(Path::new(&a2.cfg.upload_dir));
        h.block_on(async {
            if files {
                restore_files(&a2, &p3).map(|counts| (counts, Vec::new()))
            } else if whole {
                let _closed = Closed::now().await;
                restore_database(&a2, &p3, &[safety_id.as_str(), bid.as_str()]).await
            } else {
                restore_from(&a2, &tid, &p3).await.map(|counts| (counts, vec![tid.clone()]))
            }
        })
    })
    .await
    .map_err(|e| anyhow::anyhow!("{e}"))
    .and_then(|r| r);
    let (counts, companies) = match res {
        Ok(x) => x,
        Err(e) => {
            tracing::error!("restore of backup {} failed: {e}", b.id);
            return Err(fail(500, "The restore stopped part-way. Restore the safety backup made just before it."));
        }
    };
    let what = if holds_files(&m) { "the uploaded files".to_string() } else if b.whole { "the whole database".to_string() } else { format!("company {}", if m.company.is_empty() { &b.tenant_id } else { &m.company }) };
    let detail = format!("Restored {what} from the backup of {}; safety backup {}", manifest_time(&m), safety.id);
    if let Err(e) = audit::change(&a, &c, "restored backup", "backups", &b.id, &detail, None, Some(&json!(counts))).await {
        tracing::warn!("restore audit failed: {e}");
    }
    if holds_files(&m) {
        return ok(200, "The uploaded files are back", &counts);
    }
    // Nothing RAM held before is right any more; Storage takes in the designs a backup from before v1.74 keeps apart.
    super::ram::forget("");
    super::storage::bring_cads(&a).await;
    // Records from before phone keys come back without theirs (and the mark that all have them may come back too).
    a.phone_keys_ready.store(false, std::sync::atomic::Ordering::Relaxed);
    if a.db.collection("meta").delete_one(doc! {"_id": "phone-keys-v1"}).await.is_ok() {
        let b2 = a.clone();
        tokio::spawn(async move { super::loops::fill_phone_keys(&b2).await });
    }
    if b.whole {
        // The root claim came back with the meta collection, and the whole search copy is rewritten.
        super::auth::claim_root(&a).await;
        super::search::index(&a).set_stale();
        let b2 = a.clone();
        tokio::spawn(async move { super::search::sync_search_index(&b2).await });
    } else {
        let (b2, tid) = (a.clone(), b.tenant_id.clone());
        tokio::spawn(async move { super::search::resync_company(&b2, &tid).await });
    }
    // Every company restored reloads its pages; this one hears it from the reply.
    for tid in companies.iter().filter(|t| t.as_str() != c.tenant()) {
        super::forget_company(&a, tid);
        super::live::changed(&a, tid, "all", "");
    }
    super::forget_company(&a, c.tenant());
    ok(200, "Backup restored. A safety backup of the database was saved first.", &counts)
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

/// backup_size refuses a zip that unpacks to more than this server accepts.
fn backup_size(z: &mut Archive) -> anyhow::Result<()> {
    let mut total = 0u64;
    for i in 0..z.len() {
        let f = z.by_index_raw(i)?;
        total += f.size();
        if total > MAX_BACKUP_BYTES || (f.name()?.ends_with(".jsonl") && f.size() > MAX_BACKUP_DOCS) {
            anyhow::bail!("the backup unpacks to more than this server accepts");
        }
    }
    Ok(())
}

/// DocReader reads one collection of a backup line by line, so a large one never sits in memory whole.
struct DocReader<'a> {
    r: std::io::BufReader<std::io::Take<zip::read::ZipFile<'a, std::fs::File>>>,
    name: String,
    line: String,
}

impl DocReader<'_> {
    /// next_doc is the collection's next document; None at its end.
    fn next_doc(&mut self) -> anyhow::Result<Option<Document>> {
        loop {
            self.line.clear();
            if self.r.read_line(&mut self.line)? == 0 {
                return Ok(None);
            }
            if self.line.trim().is_empty() {
                continue;
            }
            if self.line.len() > 64 << 20 {
                anyhow::bail!("{}: a line is too long", self.name);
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
        Ok(file) => Ok(Some(DocReader { r: std::io::BufReader::with_capacity(1 << 20, file.take(MAX_BACKUP_DOCS)), name: name.to_string(), line: String::new() })),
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

/// restore_database replaces every collection a whole backup holds with its documents, each in its own database, and
/// writes back the uploads it carries; uploads here that the backup lacks stay. Accounts keep the password hash they
/// have now (a backup holds none); one the backup brings back that is no longer here has none, and signs in after an
/// emailed reset. It answers the companies in it.
async fn restore_database(a: &A, path: &Path, keep_backups: &[&str]) -> anyhow::Result<(BTreeMap<String, i64>, Vec<String>)> {
    let m = read_manifest(path)?;
    let mut z = zip::ZipArchive::new(std::fs::File::open(path)?)?;
    let mut counts: BTreeMap<String, i64> = BTreeMap::new();
    backup_size(&mut z)?;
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
    for i in 0..z.len() {
        let f = z.by_index_raw(i)?;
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
        anyhow::bail!("the backup holds no companies or accounts");
    }
    // An uploaded zip is untrusted: every upload path, in a record or of a file in it, must stay inside a company's
    // folder. Checked for every one before anything is replaced.
    for name in FILE_COLLECTIONS {
        each_doc(&mut z, name, |d| {
            let rel = d.get_str("path").unwrap_or_default();
            if !rel.is_empty() && !valid_upload(d.get_str("tid").unwrap_or_default(), rel) {
                anyhow::bail!("the backup holds an upload outside its company's folder");
            }
            Ok(())
        })?;
    }
    let uploads = uploads_in(&mut z)?;
    let mut hashes: HashMap<&str, HashMap<String, Document>> = HashMap::new();
    for name in KEPT_HASHES {
        hashes.insert(name, password_hashes(a, name).await?);
    }
    // The root account, its company and the root claim as they are now: a backup from before root signed up would
    // otherwise take them away, and with them the only way back to Backups and the safety backup.
    let mut keep: Vec<(&str, Document)> = Vec::new();
    let root_id = super::auth::claim_root(a).await;
    if !root_id.is_empty() {
        if let Ok(Some(u)) = a.db.collection("users").find_one(doc! {"_id": &root_id}, FindOpts::new()).await {
            if let Ok(Some(co)) = a.db.collection("companies").find_one(doc! {"_id": u.get_str("tid").unwrap_or_default()}, FindOpts::new()).await {
                keep.push(("companies", co));
            }
            keep.push(("users", u));
        }
        if let Ok(Some(meta)) = a.db.collection("meta").find_one(doc! {"_id": "root"}, FindOpts::new()).await {
            keep.push(("meta", meta));
        }
    }
    // Keep the safety backup and the restored backup as they are now: a zip written with backups inside holds its own
    // row as "running" and predates the safety backup taken just before this restore.
    let mut kept_backups: Vec<Document> = Vec::new();
    if names.iter().any(|n| n == "backups") {
        for id in keep_backups {
            if let Ok(Some(d)) = a.db.collection("backups").find_one(doc! {"_id": *id}, FindOpts::new()).await {
                kept_backups.push(d);
            }
        }
    }
    // Who may see a Storage file stays as it is now, and no outside link comes back: one ended since the backup, or a
    // one-time download taken since, would open again.
    let mut shown: HashMap<String, Document> = HashMap::new();
    if names.iter().any(|n| n == "storage_items") {
        for d in home["storage_items"].collection("storage_items").find(doc! {}, FindOpts::new().projection(doc! {"priv": 1, "acc": 1})).await? {
            shown.insert(id_text(d.get("_id")), d);
        }
    }
    let mut companies = Vec::new();
    for name in &names {
        let c = home[name].collection(name);
        c.delete_many(doc! {}).await?;
        let kept = KEPT_HASHES.contains(&name.as_str());
        let (mut n, mut batch) = (0i64, Vec::with_capacity(500));
        // Read and written 500 documents at a time.
        if let Some(mut r) = open_docs(&mut z, name)? {
            loop {
                let next = r.next_doc().map_err(|e| anyhow::anyhow!("{name}: {e}"))?;
                let end = next.is_none();
                if let Some(mut d) = next {
                    // A backup never sets a password, an M-Pin or a computer's token.
                    for k in SECRET_KEYS {
                        d.remove(k);
                    }
                    if kept {
                        if let Some(h) = hashes.get(name.as_str()).and_then(|m| m.get(&id_text(d.get("_id")))) {
                            for k in KEPT_NOW {
                                d.remove(k);
                            }
                            d.extend(h.clone());
                        }
                    }
                    // Nor does it say who the root account is: that stays as it is here (keep, below).
                    if name == "users" && !root_id.is_empty() && id_text(d.get("_id")) != root_id {
                        d.remove("root");
                    }
                    if name == "meta" && id_text(d.get("_id")) == "root" && !root_id.is_empty() {
                        continue;
                    }
                    if name == "companies" {
                        companies.push(id_text(d.get("_id")));
                    }
                    if name == "storage_items" {
                        for k in ["share_tok", "share_one", "links"] {
                            d.remove(k);
                        }
                        if let Some(now) = shown.remove(&id_text(d.get("_id"))) {
                            for k in ["priv", "acc"] {
                                d.remove(k);
                            }
                            d.extend(now.into_iter().filter(|(k, _)| k != "_id"));
                        }
                    }
                    n += 1;
                    batch.push(d);
                    if batch.len() < 500 {
                        continue;
                    }
                }
                if !batch.is_empty() {
                    c.insert_many(std::mem::take(&mut batch), false).await.map_err(|e| anyhow::anyhow!("{name}: {e}"))?;
                }
                if end {
                    break;
                }
            }
        }
        counts.insert(name.clone(), n);
    }
    put_uploads(a, &mut z, uploads, &mut counts)?;
    for (name, d) in keep {
        let id = d.get("_id").cloned().unwrap_or(Bson::Null);
        if a.db.collection(name).count(doc! {"_id": id.clone()}).await? > 0 {
            continue; // the backup brought it back
        }
        a.db.collection(name).insert_one(d).await.map_err(|e| anyhow::anyhow!("keeping the root account: {e}"))?;
        if let (Bson::String(tid), "companies") = (&id, name) {
            companies.push(tid.clone());
        }
    }
    // Put back the safety backup and restored backup rows so neither vanishes or reverts to "running".
    for d in kept_backups {
        let id = d.get("_id").cloned().unwrap_or(Bson::Null);
        a.db.collection("backups").replace_one(doc! {"_id": id}, d, true).await.map_err(|e| anyhow::anyhow!("keeping backup entries: {e}"))?;
    }
    // Each company's metals and metal stock follow its restored records.
    for tid in &companies {
        restored_books(a, tid).await?;
    }
    Ok((counts, companies))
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

/// put_uploads writes those files back under UPLOAD_DIR, and counts them.
fn put_uploads(a: &A, z: &mut Archive, uploads: Vec<usize>, counts: &mut BTreeMap<String, i64>) -> anyhow::Result<()> {
    for i in uploads {
        let mut f = z.by_index(i)?;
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

/// restore_files writes the files of a backup of the files alone back; uploads here that it lacks stay.
fn restore_files(a: &A, path: &Path) -> anyhow::Result<BTreeMap<String, i64>> {
    let mut z = zip::ZipArchive::new(std::fs::File::open(path)?)?;
    let mut counts = BTreeMap::new();
    backup_size(&mut z)?;
    let uploads = uploads_in(&mut z)?;
    put_uploads(a, &mut z, uploads, &mut counts)?;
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
    backup_size(&mut z)?;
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
            let _ = tokio::time::timeout(AUTO_BACKUP_LIMIT, backup_due(&a)).await;
            tokio::select! {
                _ = a.quit.cancelled() => return,
                _ = tokio::time::sleep(Duration::from_secs(3600)) => {}
            }
        }
    });
}

async fn backup_due(a: &A) {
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
