//! Files nobody opens take little room. A file that was not opened for three months is packed hard into a zip of its company's,
//! UPLOAD_DIR/<company>/.archive/<time>-<id>.zip, and its own copy goes. Opening it brings it back to its place first, so every
//! page shows it as before, only a moment later the first time. Photos, videos and zips stay where they are: they are packed
//! already, and packing them again saves nothing.
//!
//! The folder says it all, nothing of this is in the database: a copy of the folder, a backup of the files among them, is whole
//! by itself, and a database restored from any day still finds its files.
//!
//! A file always has a whole copy. A new zip is written under a name nobody reads, read back and compared with what went into it,
//! put in place and pushed to the disk; only then do the files go. A zip in place never changes: to put more in or to take a
//! deleted file out a new one is written the same way, and the old one goes after it. A stop at any moment, or two servers at it at
//! once, leaves a file twice at worst.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use anyhow::Context;
use chrono::Timelike;
use tokio_util::sync::CancellationToken;

use super::backup::unpack;
use super::files::write_file;
use super::util::{ist, new_id};
use super::A;
use crate::config::Config;
use crate::ops::{upload_path, valid_upload};

/// FOLDER holds a company's zips, beside the folders of its files; none of those starts with a dot.
pub const FOLDER: &str = ".archive";
/// NOTE starts the name of a list of deleted files that a zip may still hold (forget_uploads).
const NOTE: &str = "deleted-";
/// UNUSED is how long nobody opens a file before it is packed away.
const UNUSED: Duration = Duration::from_secs(90 * 24 * 3600);
/// MARK_AGAIN: a file opened many times a day is marked as used once.
const MARK_AGAIN: Duration = Duration::from_secs(24 * 3600);
/// NIGHT is when files are packed, by the clock in India: nobody waits for the disk then, and it is over before the server's own
/// nightly copy of the folder (annexprime-backup), which would miss a file that moves into a zip while it runs.
const NIGHT: std::ops::Range<u32> = 1..5;
/// ROUND is how many bytes of files one round packs, about half an hour's work; the next one goes on with the rest.
const ROUND: u64 = 2 << 30;
/// FULL: a zip this large takes no more files, so putting a few more in never writes much again.
const FULL: u64 = 128 << 20;
/// SMALL files save nothing worth a zip.
const SMALL: u64 = 16 << 10;
/// PACKED are the kinds of files that are packed already.
const PACKED: [&str; 22] =
    ["jpg", "jpeg", "png", "webp", "gif", "heic", "avif", "mp4", "m4v", "mov", "webm", "mkv", "mp3", "m4a", "ogg", "zip", "gz", "7z", "rar", "docx", "xlsx", "pptx"];

/// TURNS let one file at a time come back for a company (some companies share a turn): a page asks for a file in several pieces at
/// once, which must not unpack it several times, and unpacking never takes the whole server.
static TURNS: [tokio::sync::Mutex<()>; 4] = [const { tokio::sync::Mutex::const_new(()) }; 4];

/// open_upload opens a stored upload to be read, given its path under UPLOAD_DIR, and marks it as used. Everything that reads an
/// upload opens it here, as a file packed away comes back to its place first.
pub async fn open_upload(cfg: &Config, rel: &str) -> io::Result<tokio::fs::File> {
    let path = upload_path(cfg, rel);
    let mut opened = tokio::fs::File::open(&path).await;
    if opened.as_ref().is_err_and(|e| e.kind() == io::ErrorKind::NotFound) {
        let turn = usize::from(rel.as_bytes().first().copied().unwrap_or_default());
        let _turn = TURNS[turn % TURNS.len()].lock().await;
        // Another request may have brought it back while this one waited.
        if !tokio::fs::try_exists(&path).await? {
            let (root, rel) = (PathBuf::from(&cfg.upload_dir), rel.to_string());
            tokio::task::spawn_blocking(move || bring_back(&root, &rel)).await.map_err(io::Error::other)??;
        }
        opened = tokio::fs::File::open(&path).await;
    }
    let f = opened?;
    // When a file was last opened is kept as the time it was last written: what a file holds never changes, so that time says
    // nothing else, and the disk's own time of the last read moves with every copy made of the folder.
    if f.metadata().await?.modified()?.elapsed().is_ok_and(|t| t > MARK_AGAIN) {
        let _ = f.try_clone().await?.into_std().await.set_modified(SystemTime::now());
    }
    Ok(f)
}

/// forget_uploads deletes files of a company from the disk. A zip that holds one is not written again at once, as a folder may be
/// deleted with hundreds of them: a note beside the zips says what goes, and tonight's round takes it out. The note comes first,
/// so a file on its way back out of a zip just now is deleted by one side or the other (bring_back).
pub async fn forget_uploads(cfg: &Config, tid: &str, rels: impl IntoIterator<Item = &String>) {
    let rels: Vec<&String> = rels.into_iter().filter(|r| valid_upload(tid, r)).collect();
    let dir = upload_path(cfg, tid).join(FOLDER);
    if !rels.is_empty() && tokio::fs::try_exists(&dir).await.unwrap_or(false) {
        let names: String = rels.iter().map(|r| format!("{}\n", &r[tid.len() + 1..])).collect();
        if let Err(e) = write_file(&dir.join(format!("{NOTE}{}", new_id())), names.as_bytes()).await {
            tracing::error!("file archive: deleted files of company {tid} stay in its zips: {e}");
        }
    }
    for rel in rels {
        let _ = tokio::fs::remove_file(upload_path(cfg, rel)).await;
    }
}

/// keep_deleted drops the notes of every company: a restore brings records back whose files were deleted since the backup, and
/// what the zips still hold of those files stays.
pub fn keep_deleted(root: &Path) {
    for dir in listed(root).unwrap_or_default() {
        for n in notes(&dir.join(FOLDER)).unwrap_or_default() {
            let _ = std::fs::remove_file(n);
        }
    }
}

/// notes are the lists of deleted files beside a company's zips.
fn notes(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let mut all = listed(folder)?;
    all.retain(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(NOTE)));
    Ok(all)
}

/// deleted are the names in those notes.
fn deleted(notes: &[PathBuf]) -> io::Result<HashSet<String>> {
    let mut names = HashSet::new();
    for n in notes {
        names.extend(std::fs::read_to_string(n)?.lines().map(str::to_string));
    }
    Ok(names)
}

/// zips are a company's in the folder given, the newest first (their names start with the time they were made).
pub fn zips(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut all = listed(dir)?;
    all.retain(|p| p.extension().is_some_and(|x| x == "zip"));
    all.sort_unstable_by(|a, b| b.cmp(a));
    Ok(all)
}

/// holds is how many files a zip holds: a backup and a restore count those, not the zip. One that cannot be read counts as itself.
pub fn holds(zip: &File) -> i64 {
    zip::ZipArchive::new(zip).map_or(1, |z| z.len() as i64)
}

/// listed is what a folder holds; one that is not there holds nothing.
fn listed(dir: &Path) -> io::Result<Vec<PathBuf>> {
    match std::fs::read_dir(dir) {
        Ok(x) => Ok(x.flatten().map(|e| e.path()).collect()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

type Zip = zip::ZipArchive<BufReader<File>>;

fn open_zip(path: &Path) -> anyhow::Result<Zip> {
    Ok(zip::ZipArchive::new(BufReader::new(File::open(path)?))?)
}

/// bring_back unpacks a file to its own place, out of the zip that holds it, which keeps its copy: left alone again, the file goes
/// without being packed anew.
fn bring_back(root: &Path, rel: &str) -> io::Result<()> {
    let (tid, name) = rel.split_once('/').ok_or(io::ErrorKind::NotFound)?;
    let (folder, own) = (root.join(tid).join(FOLDER), root.join(rel));
    // A zip on the list may be replaced before it is opened: the one written in its place is there already, so another look
    // finds it.
    for _ in 0..3 {
        let mut replaced = false;
        for path in zips(&folder)? {
            let mut z = match open_zip(&path) {
                Ok(z) => z,
                Err(_) if !path.exists() => {
                    replaced = true;
                    continue;
                }
                Err(e) => {
                    tracing::error!("file archive: {} cannot be read: {e}", path.display());
                    continue;
                }
            };
            let Some(i) = z.index_for_name(name) else { continue };
            match z.by_index(i).map_err(io::Error::other).and_then(|mut f| unpack(&mut f, &own)) {
                // Deleted while it was on its way: it must not lie there with nothing that names it.
                Ok(true) if notes(&folder).and_then(|n| deleted(&n)).is_ok_and(|names| names.contains(name)) => {
                    let _ = std::fs::remove_file(&own);
                    return Err(io::ErrorKind::NotFound.into());
                }
                Ok(true) => return Ok(()),
                Ok(false) => tracing::error!("file archive: {name} could not be unpacked from {}", path.display()),
                Err(e) => tracing::error!("file archive: {name} did not come back from {}: {e}", path.display()),
            }
        }
        if !replaced {
            break;
        }
    }
    Err(io::ErrorKind::NotFound.into())
}

/// smaller is whether packing makes a file enough smaller to be worth it (a mesh or a drawing does, a photo or a video does not),
/// judged by how it starts.
pub fn smaller(head: &[u8]) -> bool {
    let mut z = flate2::write::GzEncoder::new(Vec::with_capacity(head.len()), flate2::Compression::fast());
    z.write_all(head).is_ok() && z.finish().is_ok_and(|out| out.len() < head.len() * 4 / 5)
}

/// HEAD is how much of a file smaller looks at.
pub const HEAD: usize = 256 << 10;

/// shrinks is smaller for an open file, left at its start.
pub fn shrinks(f: &mut File) -> io::Result<bool> {
    let mut head = Vec::with_capacity(HEAD);
    Read::by_ref(f).take(HEAD as u64).read_to_end(&mut head)?;
    f.rewind()?;
    Ok(smaller(&head))
}

/// packed_kind is whether a file's name says it is packed already.
pub fn packed_kind(path: &Path) -> bool {
    path.extension().and_then(|x| x.to_str()).is_some_and(|x| PACKED.contains(&x.to_ascii_lowercase().as_str()))
}

/// Done is what a round packed away: how many files, their bytes, and what the zips grew by.
#[derive(Default)]
struct Done {
    files: u64,
    bytes: u64,
    zipped: u64,
}

/// pack_unused is the round every hour: at night it packs away what nobody opened for three months and takes deleted files out of
/// the zips. A computer AnnexOne is worked on does it at any hour.
pub async fn pack_unused(a: &A) {
    if a.cfg.production && !NIGHT.contains(&chrono::Utc::now().with_timezone(&ist()).hour()) {
        return;
    }
    let (root, quit) = (PathBuf::from(&a.cfg.upload_dir), a.quit.clone());
    match tokio::task::spawn_blocking(move || round(&root, &quit)).await {
        Ok(d) if d.files > 0 => tracing::info!("file archive: {} files nobody opened for three months packed away, {} KB freed", d.files, d.bytes.saturating_sub(d.zipped) >> 10),
        Ok(_) => {}
        Err(e) => tracing::error!("file archive: {e}"),
    }
}

fn round(root: &Path, quit: &CancellationToken) -> Done {
    let mut done = Done::default();
    // One round at a time of all the servers that share the folder. Two at once would lose no file, but one could put a file that
    // was deleted just now into a new zip after the other took it out. The lock goes with the process that holds it.
    let Ok(lock) = File::open(root) else { return done };
    if lock.try_lock().is_err() {
        return done;
    }
    for dir in listed(root).unwrap_or_default() {
        if done.bytes >= ROUND {
            break;
        }
        if !dir.is_dir() || dir.file_name().and_then(|n| n.to_str()).is_none_or(|n| uuid::Uuid::parse_str(n).is_err()) {
            continue;
        }
        let res = pack_company(&dir, &mut done, quit);
        if quit.is_cancelled() {
            break;
        }
        // One company's trouble holds up no other.
        if let Err(e) = res {
            tracing::error!("file archive: {}: {e:#}", dir.display());
        }
    }
    done
}

/// Unused is a file nobody opened for long, as it was when it was found; name is its path in the company's folder.
struct Unused {
    name: String,
    path: PathBuf,
    size: u64,
    modified: SystemTime,
}

impl Unused {
    /// go deletes the file, now that a zip holds it, unless somebody opened it meanwhile.
    fn go(&self) -> io::Result<()> {
        match std::fs::metadata(&self.path) {
            Ok(m) if m.len() == self.size && m.modified()? == self.modified => std::fs::remove_file(&self.path),
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

/// unused_files are a company's files that are worth packing away.
fn unused_files(dir: &Path) -> io::Result<VecDeque<Unused>> {
    let before = SystemTime::now() - UNUSED;
    let (mut out, mut dirs) = (VecDeque::new(), vec![dir.to_path_buf()]);
    while let Some(d) = dirs.pop() {
        for path in listed(&d)? {
            let Ok(m) = std::fs::symlink_metadata(&path) else { continue };
            let hidden = path.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'));
            // What is still being uploaded lies in tmp.
            if hidden || (d == dir && path.ends_with("tmp")) {
                continue;
            }
            if m.is_dir() {
                dirs.push(path);
                continue;
            }
            let modified = m.modified()?;
            if !m.is_file() || m.len() < SMALL || modified >= before || packed_kind(&path) || !File::open(&path).and_then(|mut f| shrinks(&mut f)).unwrap_or(false) {
                continue;
            }
            let Ok(name) = path.strip_prefix(dir) else { continue };
            let name = name.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
            out.push_back(Unused { name, size: m.len(), modified, path });
        }
    }
    Ok(out)
}

fn pack_company(dir: &Path, done: &mut Done, quit: &CancellationToken) -> anyhow::Result<()> {
    let folder = dir.join(FOLDER);
    // What a stop left half written.
    for p in listed(&folder)?.iter().filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(".upload-"))) {
        if std::fs::metadata(p).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|t| t > MARK_AGAIN)) {
            let _ = std::fs::remove_file(p);
        }
    }
    let cleaned = take_out_deleted(&folder, quit);
    let mut unused = unused_files(dir)?;
    if unused.is_empty() {
        return cleaned;
    }
    // One packed away before, opened since and left alone again is in a zip still.
    let mut held: HashMap<String, PathBuf> = HashMap::new();
    for path in zips(&folder)? {
        // A zip that cannot be read is told of below, where it would take more files.
        let Ok(z) = open_zip(&path) else { continue };
        for name in z.file_names().flatten() {
            held.entry(name.into_owned()).or_insert_with(|| path.clone());
        }
    }
    let mut fresh = VecDeque::new();
    while let Some(f) = unused.pop_front() {
        let Some(path) = held.get(&f.name) else {
            fresh.push_back(f);
            continue;
        };
        let Ok(own) = File::open(&f.path) else { continue };
        let mut z = open_zip(path)?;
        if same(Until(z.by_name(&f.name)?, quit), BufReader::new(own)).is_ok_and(|same| same) {
            f.go()?;
            done.files += 1;
            done.bytes += f.size;
        } else if !quit.is_cancelled() {
            // The disk spoilt the zip's copy: the file's own is the one pages show, and it stays.
            tracing::error!("file archive: {} is not what {} holds of it; both stay", f.path.display(), path.display());
        }
    }
    while !fresh.is_empty() && done.bytes < ROUND {
        let room = zips(&folder)?.into_iter().find(|p| std::fs::metadata(p).is_ok_and(|m| m.len() < FULL) && whole(p, quit));
        write_zip(&folder, room.as_deref(), &HashSet::new(), &mut fresh, done, quit)?;
    }
    cleaned
}

/// whole reads a zip through: one the disk spoilt takes no more files, and stays as it is for what can still be read of it.
fn whole(path: &Path, quit: &CancellationToken) -> bool {
    let read = || {
        let mut z = open_zip(path)?;
        for i in 0..z.len() {
            io::copy(&mut Until(z.by_index(i)?, quit), &mut io::sink())?;
        }
        Ok::<_, anyhow::Error>(())
    };
    read().inspect_err(|e| {
        if !quit.is_cancelled() {
            tracing::error!("file archive: {} is damaged: {e}", path.display());
        }
    }).is_ok()
}

/// take_out_deleted writes the zips that hold files deleted since again without them, as the notes say, and clears the notes.
fn take_out_deleted(folder: &Path, quit: &CancellationToken) -> anyhow::Result<()> {
    let notes = notes(folder)?;
    let gone = deleted(&notes)?;
    let mut res = Ok(());
    for path in if gone.is_empty() { Vec::new() } else { zips(folder)? } {
        let one = open_zip(&path).and_then(|z| {
            let holds = z.file_names().flatten().any(|n| gone.contains(n.as_ref()));
            if holds { write_zip(folder, Some(&path), &gone, &mut VecDeque::new(), &mut Done::default(), quit) } else { Ok(()) }
        });
        if one.is_err() {
            res = one.with_context(|| format!("deleted files stay in {}", path.display()));
        }
    }
    // The notes stay until every zip is without what they name.
    res?;
    for n in notes {
        std::fs::remove_file(n)?;
    }
    Ok(())
}

/// write_zip writes a zip of what the one given holds, without the names in gone, and of the files given until it is full. Once it
/// reads back as it should and is in its place, the zip and the files it was made of go.
fn write_zip(folder: &Path, from: Option<&Path>, gone: &HashSet<String>, files: &mut VecDeque<Unused>, done: &mut Done, quit: &CancellationToken) -> anyhow::Result<()> {
    std::fs::create_dir_all(folder)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o750));
    }
    let tmp = folder.join(format!(".upload-{}", new_id()));
    let written = fill_zip(&tmp, from, gone, files, ROUND.saturating_sub(done.bytes), quit).and_then(|(kept, put)| {
        check_zip(&tmp, kept, &put, quit)?;
        Ok((kept, put))
    });
    let (kept, put) = match written {
        Ok(x) => x,
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
    };
    if kept + put.len() == 0 {
        std::fs::remove_file(&tmp)?;
    } else {
        done.zipped += std::fs::metadata(&tmp)?.len().saturating_sub(from.and_then(|p| std::fs::metadata(p).ok()).map_or(0, |m| m.len()));
        std::fs::rename(&tmp, folder.join(format!("{}-{}.zip", chrono::Utc::now().format("%Y%m%dT%H%M%S%3f"), new_id())))?;
        // The new name must be on the disk before anything it stands for goes: without this a power cut could leave neither.
        File::open(folder)?.sync_all()?;
    }
    if let Some(p) = from {
        std::fs::remove_file(p)?;
    }
    for f in &put {
        f.go()?;
        done.files += 1;
        done.bytes += f.size;
    }
    Ok(())
}

/// fill_zip writes the new zip and pushes it to the disk. It answers how many files it took over from the old one, and which new
/// ones went in, in the order of the zip.
fn fill_zip(tmp: &Path, from: Option<&Path>, gone: &HashSet<String>, files: &mut VecDeque<Unused>, room: u64, quit: &CancellationToken) -> anyhow::Result<(usize, Vec<Unused>)> {
    let mut z = zip::ZipWriter::new(BufWriter::with_capacity(1 << 20, File::create(tmp)?));
    let mut kept = 0;
    if let Some(p) = from {
        let mut old = open_zip(p)?;
        for i in 0..old.len() {
            let f = old.by_index_raw(i)?;
            if !gone.contains(f.name()?.as_ref()) {
                z.raw_copy_file(f)?;
                kept += 1;
            }
        }
    }
    // The smallest there is: it is written once, at night, and read seldom. It unpacks some 30 MB a second.
    let hard = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Xz).compression_level(Some(6)).large_file(true);
    let (mut put, mut bytes): (Vec<Unused>, u64) = (Vec::new(), 0);
    while bytes < room && std::fs::metadata(tmp)?.len() < FULL {
        let Some(f) = files.pop_front() else { break };
        let file = match File::open(&f.path) {
            Ok(x) => x,
            // Deleted meanwhile.
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
        };
        z.start_file(f.name.as_str(), hard)?;
        io::copy(&mut Until(file, quit), &mut z)?;
        bytes += f.size;
        put.push(f);
    }
    z.finish()?.into_inner().map_err(|e| e.into_error())?.sync_all()?;
    Ok((kept, put))
}

/// check_zip reads a new zip back: each file that went in is compared with its own copy byte by byte, and each one taken over from
/// the zip before is read to its end, where its check sum is.
fn check_zip(tmp: &Path, kept: usize, put: &[Unused], quit: &CancellationToken) -> anyhow::Result<()> {
    let mut z = open_zip(tmp)?;
    anyhow::ensure!(z.len() == kept + put.len(), "the new zip holds {} files, not {}", z.len(), kept + put.len());
    for i in 0..z.len() {
        let f = z.by_index(i)?;
        let own = match put.get(i.wrapping_sub(kept)) {
            None => None,
            Some(x) => {
                anyhow::ensure!(f.name()? == x.name, "the new zip holds {} where {} went in", f.name()?, x.name);
                match File::open(&x.path) {
                    Ok(own) => Some(own),
                    // Deleted while it was packed: its note takes it out again.
                    Err(e) if e.kind() == io::ErrorKind::NotFound => None,
                    Err(e) => return Err(e.into()),
                }
            }
        };
        match own {
            Some(own) => anyhow::ensure!(same(Until(f, quit), BufReader::new(own))?, "{} reads back different from the new zip", put[i - kept].name),
            None => {
                io::copy(&mut Until(f, quit), &mut io::sink())?;
            }
        }
    }
    Ok(())
}

/// same is whether two files hold the same, read to the end.
fn same(mut a: impl Read, mut b: impl Read) -> io::Result<bool> {
    let (mut x, mut y) = (vec![0; 64 << 10], vec![0; 64 << 10]);
    loop {
        let n = a.read(&mut x)?;
        if n == 0 {
            return Ok(b.read(&mut y)? == 0);
        }
        if b.read_exact(&mut y[..n]).is_err() || x[..n] != y[..n] {
            return Ok(false);
        }
    }
}

/// Until reads on until the server stops: packing and reading back take minutes, and left half done they are just done again.
struct Until<'a, R>(R, &'a CancellationToken);

impl<R: Read> Read for Until<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.1.is_cancelled() {
            return Err(io::Error::other("the server is stopping"));
        }
        self.0.read(buf)
    }
}
