//! Storage: a company's files and folders, up to 2 GB a file, with their details, who may see and take each, and links
//! that share them. What it holds is kept in RAM (shelf.rs), which also answers what a person may do with an item.
//!
//! CAD designs live here since v1.74 (they had pages of their own): a file may carry specs (its code, category, weight,
//! size X, Y and Z, stones, description and pictures), and is new until somebody who adds no files, the Wax Department
//! say, takes it. The app makes a design's PDF sheet from its pictures and specs.
//!
//! The CAD Designer page (/cad) works in one folder of Storage at Home, "CAD designs" (its document says cad): every file
//! put there is a design with a code, in one of the company's own CAD categories, which the folder's document keeps.
//!
//! What is given may end by itself: a person's right to an item, and a link (Link in shelf.rs), after a time or, for a
//! file, after one download.
//!
//! A large file goes up in parts of 8 MB, several at once and in any order, each written to its place in the file as it
//! arrives; one that failed is sent again alone.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{SeekFrom, Write as _};
use std::pin::Pin;
use std::sync::{Arc, LazyLock};
use std::task::{Context, Poll};
use std::time::Duration;

use axum::body::Body;
use axum::extract::{Multipart, Path, Query, State};
use axum::http::header::{ACCEPT_ENCODING, ACCEPT_RANGES, CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, ETAG, IF_NONE_MATCH, IF_RANGE, RANGE};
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

use super::archive::{forget_uploads, open_upload, smaller, HEAD};
use super::guard::Zip;
use super::util::hash12;
use super::shelf::{self, grants_doc, int_of, shelf_of, Can, Grant, Level, Link, Shelf, Specs, Stone, StorageItem, Who};
use super::A;
use crate::auth::{
    access_for, authenticate_actor, can_write, enforce_csrf, enforce_plan, enforce_public_rate_limit,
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
/// The largest file taken in one request; a larger one comes in parts. Cloudflare, in front of the server, lets 100 MB through.
pub const MAX_SINGLE_UPLOAD: u64 = 95 << 20;
const MAX_UPLOAD_SIZE: u64 = 2 << 30;
/// A part of a file sent in parts.
const UPLOAD_CHUNK: u64 = 8 << 20;
const MAX_OPEN_UPLOADS: usize = 30;
/// One person's share of them, so nobody keeps the rest of the company from uploading.
const MAX_OWN_UPLOADS: usize = 12;
/// How deep folders go. What a person may do with an item is read up its folders to Home, for every item of a list.
const MAX_DEPTH: usize = 30;
/// MAX_SMALL_COMING is how many small files one person sends at the same time. The app sends four.
const MAX_SMALL_COMING: usize = 16;
/// DISK_ASKED is after how many bytes of a file being sent the disk is asked again whether it still has room.
const DISK_ASKED: i64 = 16 << 20;
/// The longest text field of an upload's form: a folder's ID, or a 1.
const MAX_FORM_TEXT: usize = 100;
/// The kinds of video ffmpeg may read, by its own names. It judges a file by what is in it, and some formats it knows are
/// lists of other files and addresses to read, which nobody's upload may have it open.
const VIDEO_KINDS: &str = "mov,mp4,m4a,3gp,3g2,mj2,matroska,webm,avi,asf,flv,mpeg,mpegts,mpegvideo,m4v,ogg";
/// The largest smaller copy of a video.
const MAX_COPY: u64 = 1 << 30;
const MAX_THUMB_BYTES: usize = 512 << 10;
const UPLOAD_LIFE_SECS: i64 = 24 * 3600;
/// What is read from the disk at a time for a file going out, and gathered before a part coming in is written.
const DISK_BUF: usize = 512 << 10;
/// People named on one item at most.
const MAX_PEOPLE: usize = 200;
/// Links for a time or for one download that one item has at once, and the longest such a time is (a year), in minutes.
const MAX_LINKS: usize = 20;
const MAX_MINUTES: i64 = 365 * 24 * 60;
/// The CAD Designer's folder at Home, and the categories a company makes for its designs.
const CAD_FOLDER: &str = "CAD designs";
const MAX_CAD_CATEGORIES: usize = 200;
/// The most a gram of a category may cost, in paise.
const MAX_GRAM_PAISE: i64 = 100_000_000;
/// How many items one request may open to people (storage_access_many).
const MAX_AT_ONCE: usize = 200;
/// A whole download of these sizes is sent packed when that saves enough (packs). A larger file goes as it is, so one that
/// stopped part-way carries on from there.
const PACK_SIZES: std::ops::RangeInclusive<u64> = (64 << 10)..=(64 << 20);

/// The videos no smaller copy could be made of, by their path: opening one does not start the same work again.
static UNMADE: LazyLock<DashSet<String, FxBuildHasher>> = LazyLock::new(|| DashSet::with_hasher(FxBuildHasher));
static TRANSCODING: LazyLock<DashSet<String, FxBuildHasher>> = LazyLock::new(|| DashSet::with_hasher(FxBuildHasher));
/// One video is made smaller at a time: ffmpeg on every core made the whole app wait.
static ONE_VIDEO: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

const NOT_HERE: &str = "Item not found";
const TAKEN: &str = "You have downloaded this file once already. Ask the owner to let you take it again.";
const ONCE_INLINE: &str = "This file is yours to download once; it does not open here first";

/// storage_mime is a file's kind: what the browser says, when that reads as one (two words around a slash, nothing after
/// it), else by the file's ending.
fn storage_mime(name: &str, raw: &str) -> String {
    let r = raw.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
    let word = |s: &str| (1..=100).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$&^_.+-".contains(&b));
    if r != "application/octet-stream" && r.split_once('/').is_some_and(|(a, b)| word(a) && word(b)) {
        return r;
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
    /// A folder: what is searched for, the categories and the new ones are those in it, however deep.
    pub within: Option<String>,
    pub q: Option<String>,
    pub category: Option<String>,
    pub state: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderBody {
    pub parent_id: Option<String>,
    pub name: String,
    /// Private from its first moment (hide).
    #[serde(default)]
    pub private: bool,
}

/// StartUploadBody: replace names the file this one takes the place of. private keeps a new file private from its first
/// moment (hide).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartUploadBody {
    pub name: String,
    pub mime: Option<String>,
    pub parent_id: Option<String>,
    pub size: i64,
    pub replace: Option<String>,
    #[serde(default)]
    pub private: bool,
}

#[derive(Deserialize)]
pub struct OffsetQuery {
    pub offset: Option<i64>,
    /// 1: the part comes packed with gzip.
    pub gz: Option<u8>,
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

/// LinkBody makes a link for so many minutes (none: no end), for one download, or both; remove is a link's token to end.
#[derive(Deserialize)]
pub struct LinkBody {
    pub minutes: Option<i64>,
    #[serde(default)]
    pub once: bool,
    pub remove: Option<String>,
}

/// CategoryBody adds a CAD category, or renames it (to), or takes it off the list (remove). price is what a gram of its
/// designs costs, in paise, for the total cost the CAD Designer shows; 0 takes the price off.
#[derive(Deserialize)]
pub struct CategoryBody {
    pub name: String,
    pub to: Option<String>,
    pub price: Option<i64>,
    #[serde(default)]
    pub remove: bool,
}

/// PersonIn names one person on an item. again lets a one-time download be taken another time. What they are given ends
/// after minutes from now, or at until, the end it had already; without either it has none.
#[derive(Deserialize)]
pub struct PersonIn {
    pub user: String,
    pub level: Level,
    #[serde(default)]
    pub again: bool,
    pub minutes: Option<i64>,
    pub until: Option<DateTime<Utc>>,
}

#[derive(Deserialize)]
pub struct AccessBody {
    #[serde(default)]
    pub private: bool,
    #[serde(default)]
    pub people: Vec<PersonIn>,
}

/// AccessManyBody says who sees several items at once. The people named are given that beside those named already (one
/// named already gets the new right in place of the old), or lose their name with remove. private is left as it is
/// unless it is sent.
#[derive(Deserialize)]
pub struct AccessManyBody {
    pub ids: Vec<String>,
    #[serde(default)]
    pub people: Vec<PersonIn>,
    #[serde(default)]
    pub remove: bool,
    pub private: Option<bool>,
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
    /// 1: a CAD file opened in the app's 3D viewer, or read to draw its picture.
    pub view: Option<String>,
}

/// auth_storage is the person asking. Any role gets in: a person sees the files and folders they are named on, and the
/// owner every one.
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

/// Own is a member's own upload limit, set on the Team page: the files they added may take `limit` bytes together, and take
/// `had` now. The company's limit holds beside it.
struct Own {
    limit: i64,
    had: i64,
}

impl Own {
    /// of is the limit of the person asking; None for one who has none, and for the owner and the root account.
    fn of(shelf: &Shelf, actor: &AuthedActor, who: &Who) -> Option<Own> {
        (actor.upload_mb > 0 && !who.boss).then(|| Own { limit: actor.upload_mb << 20, had: shelf.added_by(&who.id) })
    }

    /// room refuses what would go past it.
    fn room(own: &Option<Own>, more: i64) -> Result<(), AppErr> {
        match own {
            Some(o) if o.had + more > o.limit => {
                Err(AppErr::TooLarge(format!("Your upload limit is {} MB, and your files take {} MB of it. Delete some of your files, or ask the owner for more.", o.limit >> 20, (o.had + (1 << 20) - 1) >> 20)))
            }
            _ => Ok(()),
        }
    }
}

/// ends is when something given for so many minutes ends.
fn ends(minutes: Option<i64>) -> Result<Option<DateTime<Utc>>, AppErr> {
    match minutes {
        None | Some(0) => Ok(None),
        Some(m) if (1..=MAX_MINUTES).contains(&m) => Ok(Some(Utc::now() + chrono::Duration::minutes(m))),
        Some(_) => Err(AppErr::Bad("Choose a time from one minute to one year".into())),
    }
}

/// items is the collection of Storage's items, for what docdb does not do: a link's token among several, and many at once.
fn items(state: &AppState) -> crate::db::Collection {
    crate::db::Client::new(state.db.mongo.clone(), &state.cfg.database).database(&state.cfg.files_database).collection("storage_items")
}

/// dies is the collection of the company's dies (dies.rs), which are in the CAD Designer's categories too.
fn dies(state: &AppState) -> crate::db::Collection {
    crate::db::Client::new(state.db.mongo.clone(), &state.cfg.database).database(&state.cfg.database).collection("dies")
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

/// deep refuses a folder that would lie deeper than MAX_DEPTH: the folder it goes in, and how many levels of folders go
/// with it (itself, and when one is moved the folders inside it).
fn deep(shelf: &Shelf, parent: &str, levels: usize) -> Result<(), AppErr> {
    let above = shelf.get(parent).map_or(0, |p| shelf.trail(p).count());
    if above + levels > MAX_DEPTH {
        return Err(AppErr::Bad(format!("Folders go up to {MAX_DEPTH} deep; choose a place nearer to Home")));
    }
    Ok(())
}

/// levels is how many levels of folders an item is: none for a file, one for a folder with no folder in it.
fn levels(shelf: &Shelf, it: &StorageItem) -> usize {
    if it.kind != "folder" {
        return 0;
    }
    let inside = shelf.under(&it.id);
    1 + inside.iter().filter(|x| x.kind == "folder").map(|x| shelf.trail(x).take_while(|p| p.id != it.id).count()).max().unwrap_or(0)
}

/// end_links ends every outside link of an item, and of what is in it.
async fn end_links(state: &AppState, tid: &str, shelf: &Shelf, it: &Arc<StorageItem>) -> Result<(), AppErr> {
    for x in shelf.under(&it.id).iter().chain([it]).filter(|x| !x.share_token.is_empty() || x.given) {
        alter(state, tid, &x.id, |d| {
            for k in ["share_tok", "share_one", "links"] {
                d.remove(k);
            }
            true
        })
        .await?;
    }
    Ok(())
}

/// one_at_a_time is a company's turn to add files. The room left and the number of items are read and then used up, and
/// several uploads doing that at the same moment would all find the same room.
async fn one_at_a_time(tid: &str) -> tokio::sync::OwnedMutexGuard<()> {
    static ADDING: LazyLock<DashMap<String, Arc<tokio::sync::Mutex<()>>>> = LazyLock::new(DashMap::new);
    let turn = ADDING.entry(tid.to_string()).or_default().value().clone();
    turn.lock_owned().await
}

/// COMING is what the small files being sent now take, by company: their bytes on the disk so far, and who sends them. No item
/// counts them yet, so without this each of many sent together would find all the room for itself.
static COMING: LazyLock<DashMap<String, (i64, Vec<String>)>> = LazyLock::new(DashMap::new);

/// Coming is one small file under way. It stops counting when it is dropped: saved, refused or broken off.
struct Coming {
    tid: String,
    uid: String,
    bytes: i64,
}

impl Coming {
    fn open(tid: &str, uid: &str) -> Result<Coming, AppErr> {
        let mut all = COMING.entry(tid.to_string()).or_default();
        if all.1.iter().filter(|u| *u == uid).count() >= MAX_SMALL_COMING {
            return Err(AppErr::TooMany("Too many files are on their way at once; wait until some have arrived".into()));
        }
        all.1.push(uid.to_string());
        Ok(Coming { tid: tid.to_string(), uid: uid.to_string(), bytes: 0 })
    }

    /// more counts bytes that arrived, and answers what the company's other files under way hold.
    fn more(&mut self, bytes: i64) -> i64 {
        self.bytes += bytes;
        COMING.get_mut(&self.tid).map_or(0, |mut all| {
            all.0 += bytes;
            all.0 - self.bytes
        })
    }
}

impl Drop for Coming {
    fn drop(&mut self) {
        if let Some(mut all) = COMING.get_mut(&self.tid) {
            all.0 -= self.bytes;
            if let Some(i) = all.1.iter().position(|u| *u == self.uid) {
                all.1.swap_remove(i);
            }
        }
        COMING.remove_if(&self.tid, |_, all| all.1.is_empty());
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
    shelf::change(state, tid, |s| s.put(put)).await;
    Ok(Some((old, new)))
}

/// settle says who sees a new item as it is saved, so it is never open for a moment to who should not see it. A private
/// one follows no folder, and neither does one at Home, so its maker, when not the owner, is named on it: they go on
/// seeing and changing what they added. Opening it to others is the owner's, as for any item.
fn settle(d: &mut Document, actor: &AuthedActor, who: &Who, parent: &str, private: bool) {
    if private {
        d.insert("priv", true);
    }
    if !who.boss && (private || parent.is_empty()) {
        d.insert("acc", grants_doc(&[Grant { user: actor.user_id.clone(), level: Level::Edit, used: None, until: None }]));
    }
}

/// GET /api/storage?parent=&within=&q=&category=&state=new|done|all|folders — a folder, or what is searched for in all of them
/// (state=all: everything in them, for the PDF Maker's list of designs; folders: only those, to choose where an upload goes).
/// "cad" as a folder is the CAD Designer's.
pub async fn list_storage(State(state): State<Arc<AppState>>, headers: HeaderMap, Query(q): Query<ListQuery>) -> Response {
    let (actor, who) = match auth_storage(&state, &Method::GET, &headers, "api", 600, 60).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    match list_storage_inner(&state, &actor, &who, q).await {
        Ok((n, v)) => ok_val(StatusCode::OK, &format!("{n} items"), v),
        Err(e) => e.into_response("list_storage"),
    }
}

async fn list_storage_inner(state: &AppState, actor: &AuthedActor, who: &Who, q: ListQuery) -> Result<(usize, serde_json::Value), AppErr> {
    let tid = &actor.tenant_id;
    let needle = q.q.unwrap_or_default().trim().to_lowercase();
    let category = q.category.unwrap_or_default().trim().to_lowercase();
    let want = q.state.unwrap_or_default();
    let anywhere = !needle.is_empty() || !category.is_empty() || matches!(want.as_str(), "new" | "done" | "all" | "folders");
    let (shelf, limit) = tokio::join!(shelf_of(state, tid), limit_of(state, tid));
    let (shelf, limit) = (shelf?, limit?);
    let cad = shelf.cad().map(|f| f.id.clone()).unwrap_or_else(|| "cad".into());
    let folder = |v: Option<String>| match v.unwrap_or_default().trim() {
        "cad" => cad.clone(),
        v => v.to_string(),
    };
    let (parent, within) = (folder(q.parent), folder(q.within));
    // Who is given only some folders of the CAD designs finds those on its page, as at Home.
    let top = parent.is_empty() || (parent == cad && found(&shelf, who, &parent).is_err());
    let mut crumbs = Vec::new();
    if !top {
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
        if !can.see || (!within.is_empty() && !shelf.trail(it).skip(1).any(|x| x.id == within)) {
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
            (needle.is_empty() || has(&it.name) || has_code(it, &needle) || spec.is_some_and(|s| has(&s.category) || has(&s.notes) || s.stones.iter().any(|t| has(&t.shape) || has(&t.size))))
                && (category.is_empty() || spec.is_some_and(|s| s.category.to_lowercase() == category))
                && match want.as_str() {
                    "new" => spec.is_some() && it.downloaded_at.is_none(),
                    "done" => it.downloaded_at.is_some(),
                    "folders" => it.kind == "folder",
                    _ => true,
                }
        } else if top {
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
    // Who has an upload limit of their own is told that one, or what is left of the company's when that is less: the page
    // measures their files against it before it sends them.
    let own = Own::of(&shelf, actor, who);
    let (used, limit) = match &own {
        Some(o) if limit < 0 => (o.had, o.limit),
        Some(o) => (o.had, o.limit.min(o.had + (limit - shelf.bytes).max(0))),
        None => (shelf.bytes, limit),
    };
    Ok((
        items.len(),
        serde_json::json!({
            "items": items,
            "breadcrumbs": crumbs,
            "usedBytes": used,
            "limitBytes": limit,
            "unlimited": limit < 0,
            "ownLimit": own.is_some(),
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
    deep(&shelf, &parent_id, 1)?;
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
    settle(&mut d, actor, who, &parent_id, body.private);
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
    shelf::change(state, tid, |s| s.put(put)).await;
    Ok(it)
}

/// cad_folder makes the CAD Designer's folder, once for each company. The folder v1.74 made for its designs becomes it.
async fn cad_folder(state: &AppState, actor: &AuthedActor) -> Result<(), AppErr> {
    let tid = &actor.tenant_id;
    let shelf = shelf_of(state, tid).await?;
    if shelf.cad().is_some() {
        return Ok(());
    }
    let now = bson_now_ms();
    if let Some(f) = shelf.all().find(|x| x.kind == "folder" && x.parent_id.is_empty() && x.name == CAD_FOLDER) {
        alter(state, tid, &f.id, |d| {
            d.extend(doc! {"cad": true, "u_at": now});
            true
        })
        .await?;
        return Ok(());
    }
    // One ID for each company, so two people opening the page together make one folder.
    let d = doc! {
        "_id": format!("cad-{tid}"), "tid": tid, "type": "folder", "name": CAD_FOLDER, "cad": true,
        "c_by": &actor.user_id, "c_by_name": &actor.name, "c_at": now, "u_at": now,
    };
    if let Err(e) = add_item(state, tid, &d).await {
        shelf::forget(tid);
        if shelf_of(state, tid).await?.cad().is_none() {
            return Err(e);
        }
    }
    Ok(())
}

/// in_cad is every item in the CAD Designer's folder, however deep.
fn in_cad(shelf: &Shelf) -> impl Iterator<Item = &Arc<StorageItem>> {
    shelf.all().filter(|x| !x.cad && shelf.trail(x).any(|f| f.cad))
}

/// cad_categories is the company's CAD categories by name, with how many designs the person sees in each: those made on
/// the page and those the designs name.
fn cad_categories(shelf: &Shelf, who: &Who) -> Vec<serde_json::Value> {
    let saved = shelf.cad().map(|f| f.cats.as_slice()).unwrap_or_default();
    let mut all: BTreeMap<String, (String, usize)> = saved.iter().map(|c| (c.to_lowercase(), (c.clone(), 0))).collect();
    for it in in_cad(shelf).filter(|x| shelf.can(x, who).see) {
        if let Some(s) = it.specs.as_ref().filter(|s| !s.category.is_empty()) {
            all.entry(s.category.to_lowercase()).or_insert_with(|| (s.category.clone(), 0)).1 += 1;
        }
    }
    // What a gram costs is for who works on the designs, not for who is given one to look at.
    let priced = shelf.cad().filter(|f| shelf.can(f, who).write).map(|f| f.cat_prices.as_slice()).unwrap_or_default();
    all.into_iter()
        .map(|(key, (name, count))| match priced.iter().find(|(c, _)| c.to_lowercase() == key) {
            Some((_, paise)) => serde_json::json!({ "name": name, "count": count, "pricePaise": paise }),
            None => serde_json::json!({ "name": name, "count": count }),
        })
        .collect()
}

/// cad_design is a design of the CAD Designer: a file in its folder, however deep.
pub fn cad_design<'a>(shelf: &'a Shelf, id: &str) -> Option<&'a Arc<StorageItem>> {
    shelf.get(id).filter(|x| x.kind == "file" && shelf.trail(x).any(|f| f.cad))
}

/// design_by_code is the design that has a code (CAD-…, in capitals).
pub fn design_by_code<'a>(shelf: &'a Shelf, code: &str) -> Option<&'a Arc<StorageItem>> {
    in_cad(shelf).find(|x| x.kind == "file" && x.specs.as_ref().map(|s| s.code.as_str()).filter(|c| !c.is_empty()).map_or_else(|| design_code(&x.id) == code, |c| c == code))
}

/// cad_category_named is a CAD category as the company writes it, whatever the case it is asked for in.
pub fn cad_category_named(shelf: &Shelf, name: &str) -> Option<String> {
    let want = name.trim().to_lowercase();
    let saved = shelf.cad().map(|f| f.cats.as_slice()).unwrap_or_default().iter();
    let used = in_cad(shelf).filter_map(|x| x.specs.as_ref().map(|s| &s.category));
    saved.chain(used).find(|c| !c.is_empty() && c.to_lowercase() == want).cloned()
}

/// GET /api/storage/cad — the CAD Designer page: its folder (made when the owner first opens the page), its categories, and
/// what the person may do there.
pub async fn cad_home(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let (actor, who) = match auth_storage(&state, &Method::GET, &headers, "api", 600, 60).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    match cad_home_inner(&state, &actor, &who).await {
        Ok(v) => ok_val(StatusCode::OK, "CAD designs", v),
        Err(e) => e.into_response("cad_home"),
    }
}

async fn cad_home_inner(state: &AppState, actor: &AuthedActor, who: &Who) -> Result<serde_json::Value, AppErr> {
    if who.boss {
        cad_folder(state, actor).await?;
    }
    let shelf = shelf_of(state, &actor.tenant_id).await?;
    let folder = shelf.cad().and_then(|f| found(&shelf, who, &f.id).ok());
    Ok(serde_json::json!({
        "folderId": folder.as_ref().map(|(f, _)| f.id.as_str()).unwrap_or_default(),
        "designs": in_cad(&shelf).filter(|x| x.kind == "file" && shelf.can(x, who).see).count(),
        "categories": cad_categories(&shelf, who),
        "canEdit": folder.is_some_and(|(_, can)| can.write),
        "canManage": who.boss,
        "canTeam": who.boss || can_write(&actor.role, "team"),
    }))
}

/// PUT /api/storage/cad/categories {name, to, remove, price} adds a CAD category, renames it with every design in it (onto a
/// name that is there: the two become one, at the price that one has), takes one no design is in off the list, or sets what
/// a gram of it costs. Answers the list.
pub async fn cad_category(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<CategoryBody>) -> Response {
    let (actor, who) = match auth_storage(&state, &Method::PUT, &headers, "api", 600, 60).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    match cad_category_inner(&state, &actor, &who, body, &tab_header(&headers)).await {
        Ok(v) => ok_val(StatusCode::OK, "Categories saved", v),
        Err(e) => e.into_response("cad_category"),
    }
}

async fn cad_category_inner(state: &AppState, actor: &AuthedActor, who: &Who, body: CategoryBody, tab: &str) -> Result<Vec<serde_json::Value>, AppErr> {
    let tid = &actor.tenant_id;
    let shelf = shelf_of(state, tid).await?;
    let cad = changeable(&shelf, who, &shelf.cad().ok_or_else(not_here)?.id)?;
    let clean = |s: &str| title_words(&clean_storage_name(s));
    let (name, to) = (clean(&body.name), body.to.as_deref().map(clean));
    if [Some(&name), to.as_ref()].into_iter().flatten().any(|n| !(1..=60).contains(&n.chars().count())) {
        return Err(AppErr::Bad("Name the category in 1 to 60 characters".into()));
    }
    let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
    let of_it: Vec<&StorageItem> = in_cad(&shelf).map(|x| x.as_ref()).filter(|x| x.specs.as_ref().is_some_and(|s| same(&s.category, &name))).collect();
    // The new name goes on every design of the category, the ones the owner keeps to some people too.
    if of_it.iter().any(|x| !shelf.can(x, who).write) {
        return Err(AppErr::Forbidden("This category has designs you may not change; ask the owner".into()));
    }
    let held: Vec<&str> = of_it.iter().map(|x| x.id.as_str()).collect();
    if body.remove && !held.is_empty() {
        return Err(AppErr::Biz(format!("{} in {name}. Rename the category, or give them another one first.", if held.len() == 1 { "1 design is".into() } else { format!("{} designs are", held.len()) })));
    }
    // The dies in the category follow it: they keep it from being removed, and take its new name.
    let of_dies = dies(state).distinct("cat", doc! {"tid": tid}).await.map_err(|e| AppErr::Internal(e.into()))?;
    if body.remove && of_dies.iter().filter_map(Bson::as_str).any(|c| same(c, &name)) {
        return Err(AppErr::Biz(format!("Dies are in {name}. Rename the category, or give them another one first.")));
    }
    if body.price.is_some_and(|p| !(0..=MAX_GRAM_PAISE).contains(&p)) {
        return Err(AppErr::Bad("Enter the price of a gram, up to ₹10,00,000".into()));
    }
    if !body.remove && to.is_none() && cad.cats.len() >= MAX_CAD_CATEGORIES && !cad.cats.iter().any(|c| same(c, &name)) {
        return Err(AppErr::Conflict(format!("Keep up to {MAX_CAD_CATEGORIES} categories")));
    }
    let now = bson_now_ms();
    alter(state, tid, &cad.id, |d| {
        let mut cats: Vec<String> = d.get_array("cats").ok().into_iter().flatten().filter_map(Bson::as_str).map(String::from).collect();
        cats.retain(|c| !same(c, &name) && !to.as_ref().is_some_and(|t| same(c, t)));
        if !body.remove {
            cats.push(to.as_ref().unwrap_or(&name).clone());
        }
        cats.sort_by_key(|c| c.to_lowercase());
        d.extend(doc! {"cats": cats, "u_at": now});
        // Its price goes with it to the new name, and away with the category.
        let mut prices = shelf::cat_prices(d);
        let had = prices.iter().find(|(c, _)| same(c, &name)).map(|(_, p)| *p);
        prices.retain(|(c, _)| !same(c, &name));
        let named = to.as_ref().unwrap_or(&name);
        let price = body.price.or(had).unwrap_or(0);
        if !body.remove && price > 0 && !prices.iter().any(|(c, _)| same(c, named)) {
            prices.push((named.clone(), price));
        }
        if prices.is_empty() {
            d.remove("cat_px");
        } else {
            d.insert("cat_px", prices.into_iter().map(|(n, p)| Bson::Document(doc! {"n": n, "p": p})).collect::<Vec<_>>());
        }
        true
    })
    .await?;
    if let Some(to) = to.as_ref().filter(|_| !held.is_empty()) {
        items(state).update_many(doc! {"_id": {"$in": &held}, "tid": tid}, doc! {"$set": {"spec.cat": to, "u_at": now}}).await.map_err(|e| AppErr::Internal(e.into()))?;
        shelf::moved(state, tid).await;
    }
    if let Some(to) = &to {
        let moving: Vec<&str> = of_dies.iter().filter_map(Bson::as_str).filter(|c| c != to && (same(c, &name) || same(c, to))).collect();
        if !moving.is_empty() {
            dies(state).update_many(doc! {"tid": tid, "cat": {"$in": &moving}}, doc! {"$set": {"cat": to, "u_at": now}}).await.map_err(|e| AppErr::Internal(e.into()))?;
            state.redis.publish_changed(tid, "dies", tab, false);
        }
    }
    state.redis.publish_changed(tid, "storage", tab, false);
    let did = match &to {
        Some(to) => format!("{name} is now {to}"),
        None => name.clone(),
    };
    let action = if body.remove { "removed CAD category" } else if to.is_some() { "renamed CAD category" } else if body.price.is_some() { "priced CAD category" } else { "added CAD category" };
    spawn_audit(&state.db, actor, action, "storage", &cad.id, &did, "PUT", "/api/storage/cad/categories", None::<&StorageItem>, None::<&StorageItem>);
    Ok(cad_categories(shelf_of(state, tid).await?.as_ref(), who))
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
    private: bool,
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
            // Answered as the person sees it: one who may change a file without sharing it gets no links with the reply.
            let can = shelf_of(state, tid).await.map(|s| s.can(&it, who)).unwrap_or_default();
            Ok(it.seen(can, who.boss))
        }
        Err(e) => {
            forget_uploads(&state.cfg, tid, [&f.rel, &thumb_rel]).await;
            Err(e)
        }
    }
}

async fn save_file(state: &AppState, actor: &AuthedActor, who: &Who, tab: &str, path: &str, f: &Arrived, thumb_rel: &str) -> Result<StorageItem, AppErr> {
    let tid = &actor.tenant_id;
    let _turn = one_at_a_time(tid).await;
    // Checked again now that the file is here: the folder may have gone, or the space been filled, meanwhile.
    let (shelf, limit) = tokio::join!(shelf_of(state, tid), limit_of(state, tid));
    let (shelf, limit) = (shelf?, limit?);
    let own = Own::of(&shelf, actor, who);
    let now = bson_now_ms();
    if !f.replace.is_empty() {
        let before = changeable(&shelf, who, &f.replace)?;
        room(shelf.bytes - before.size, f.size, limit)?;
        Own::room(&own, f.size - if before.created_by == who.id { before.size } else { 0 })?;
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
        forget_uploads(&state.cfg, tid, [&old.path, &old.thumb_path, &old.med_path, &old.low_path]).await;
        state.redis.publish_changed(tid, "storage", tab, false);
        spawn_audit(&state.db, actor, "replaced file", "storage", &new.id, &new.name, "POST", path, Some(&old), Some(&new));
        return Ok(new);
    }
    place(&shelf, who, &f.parent)?;
    room(shelf.bytes, f.size, limit)?;
    Own::room(&own, f.size)?;
    if shelf.len() >= MAX_STORAGE_ITEMS {
        return Err(AppErr::Conflict("Storage item limit reached".into()));
    }
    let mut d = doc! {
        "_id": &f.id, "tid": tid, "type": "file", "name": &f.name, "mime": &f.mime, "size": f.size,
        "path": &f.rel, "c_by": &actor.user_id, "c_by_name": &actor.name, "c_at": now, "u_at": now,
    };
    set_opt_str(&mut d, "parent", &f.parent);
    set_opt_str(&mut d, "thumb", thumb_rel);
    // A file put among the CAD designs is one: it has its code, and is new until somebody takes it.
    if shelf.get(&f.parent).is_some_and(|p| shelf.trail(p).any(|x| x.cad)) {
        d.insert("spec", Specs { code: free_code(&shelf, &f.id), ..Default::default() }.to_doc());
    }
    settle(&mut d, actor, who, &f.parent, f.private);
    let it = add_item(state, tid, &d).await?;
    state.redis.publish_changed(tid, "storage", tab, false);
    spawn_audit(&state.db, actor, "uploaded file", "storage", &it.id, &it.name, "POST", path, None::<&StorageItem>, Some(&it));
    Ok(it)
}

/// design_code is the code a design gets, from its ID.
fn design_code(id: &str) -> String {
    format!("CAD-{}", id.chars().take(8).collect::<String>().to_uppercase())
}

/// free_code is the code of a new design. Every design has one of its own, as it is printed on its die as a QR code: when
/// another item of the company has the short one already, more of the ID goes into it.
fn free_code(shelf: &Shelf, id: &str) -> String {
    let short = design_code(id);
    if shelf.all().any(|x| x.id != id && x.kind == "file" && (x.specs.as_ref().is_some_and(|s| s.code == short) || design_code(&x.id) == short)) {
        return format!("CAD-{}", id.chars().filter(|c| *c != '-').take(20).collect::<String>().to_uppercase());
    }
    short
}

/// has_code finds an item by its design code, a file among the designs without details too: its code comes from its ID.
fn has_code(it: &StorageItem, needle: &str) -> bool {
    match it.specs.as_ref().filter(|s| !s.code.is_empty()) {
        Some(s) => s.code.to_lowercase().contains(needle),
        None => it.kind == "file" && needle.starts_with("cad-") && design_code(&it.id).to_lowercase().contains(needle),
    }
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

/// form_text reads a short text field of a form.
async fn form_text(field: &mut axum::extract::multipart::Field<'_>) -> Result<String, AppErr> {
    let mut buf = Vec::new();
    while let Some(ch) = field.chunk().await.map_err(broken)? {
        if buf.len() + ch.len() > MAX_FORM_TEXT {
            return Err(AppErr::Bad("The upload's form is not one of the app's; send the file again".into()));
        }
        buf.extend_from_slice(&ch);
    }
    Ok(String::from_utf8_lossy(&buf).trim().to_string())
}

fn broken(_: axum::extract::multipart::MultipartError) -> AppErr {
    AppErr::Bad("The file arrived incomplete; send it again".into())
}

/// Unkept is a file being written that no item has yet: it is deleted when the request ends first, however it ends. A
/// request that takes too long is dropped where it stands, and no code after that point runs.
struct Unkept(Option<std::path::PathBuf>);

impl Drop for Unkept {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Unpack undoes the gzip a browser packed a part or a small file with, to send fewer bytes over a slow line; anything else
/// passes as it came. What comes out is at most `left` bytes, so a small body cannot grow without end.
struct Unpack {
    gz: Option<flate2::write::GzDecoder<Vec<u8>>>,
    left: usize,
}

impl Unpack {
    fn new(gz: bool, most: u64) -> Unpack {
        Unpack { gz: gz.then(|| flate2::write::GzDecoder::new(Vec::new())), left: most as usize }
    }

    fn feed(&mut self, chunk: bytes::Bytes) -> Result<bytes::Bytes, AppErr> {
        let Some(gz) = &mut self.gz else { return Ok(chunk) };
        let mut out = Vec::new();
        for piece in chunk.chunks(4096) {
            gz.write_all(piece).map_err(|_| unpacked_badly())?;
            out.append(gz.get_mut());
            if out.len() > self.left {
                return Err(unpacked_badly());
            }
        }
        self.left -= out.len();
        Ok(out.into())
    }

    /// end gives the last bytes, once the packed ones are checked to have arrived whole.
    fn end(&mut self) -> Result<bytes::Bytes, AppErr> {
        let Some(gz) = &mut self.gz else { return Ok(bytes::Bytes::new()) };
        gz.try_finish().map_err(|_| unpacked_badly())?;
        let out = std::mem::take(gz.get_mut());
        if out.len() > self.left {
            return Err(unpacked_badly());
        }
        Ok(out.into())
    }
}

fn unpacked_badly() -> AppErr {
    AppErr::Bad("The file arrived damaged; send it again".into())
}

/// POST /api/storage/files (multipart form: parentId, optional gz=1 (the file comes packed with gzip), optional private=1,
/// optional thumb, file; parentId and gz before the file, which is refused at once when the person may not add to that folder)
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
    let (shelf, limit) = (shelf?, limit?);
    let used = shelf.bytes;
    let own = Own::of(&shelf, actor, who);
    let too_big = || AppErr::TooLarge("Send large files using chunked upload (up to 2 GB)".into());
    if let Some(cl) = headers.get(CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|s| s.parse::<u64>().ok()) {
        if cl > MAX_SINGLE_UPLOAD + (1 << 20) {
            return Err(too_big());
        }
        // The form itself takes a little beside the file.
        room(used, (cl as i64 - (2 << 20)).max(0), limit)?;
        Own::room(&own, (cl as i64 - (2 << 20)).max(0))?;
    }
    if super::files::disk_full(&state.cfg.upload_dir, MAX_SINGLE_UPLOAD as i64) {
        return Err(AppErr::TooLarge(super::files::NO_ROOM.into()));
    }
    let mut coming = Coming::open(tid, &actor.user_id)?;
    let mut f = Arrived { id: new_uuid(), name: String::new(), mime: String::new(), size: 0, rel: String::new(), parent: String::new(), replace: String::new(), private: false, thumb: None, at: Utc::now() };
    let disk = |e: std::io::Error| AppErr::Internal(e.into());
    let mut gz = false;
    let mut unkept = Unkept(None);
    let read: Result<(), AppErr> = async {
        while let Some(mut field) = mp.next_field().await.map_err(broken)? {
            match field.name().unwrap_or("") {
                "parentId" => f.parent = form_text(&mut field).await?,
                "gz" => gz = form_text(&mut field).await? == "1",
                "private" => f.private = form_text(&mut field).await? == "1",
                "thumb" => f.thumb = read_thumb(&mut field).await,
                "file" if f.rel.is_empty() => {
                    place(&shelf, who, &f.parent)?;
                    let name = clean_file_name(field.file_name().unwrap_or("file"));
                    f.name = if name.is_empty() { "file".into() } else { name };
                    f.mime = storage_mime(&f.name, field.content_type().unwrap_or(""));
                    f.rel = upload_rel(tid, "storage", &f.id, &file_ext(&f.name), f.at);
                    let dst = upload_path(&state.cfg, &f.rel);
                    if let Some(dir) = dst.parent() {
                        tokio::fs::create_dir_all(dir).await.map_err(disk)?;
                    }
                    let mut out = BufWriter::with_capacity(DISK_BUF, tokio::fs::File::create(&dst).await.map_err(disk)?);
                    unkept.0 = Some(dst);
                    let (mut unpack, mut asked) = (Unpack::new(gz, MAX_SINGLE_UPLOAD), 0);
                    loop {
                        let next = field.chunk().await.map_err(broken)?;
                        let last = next.is_none();
                        // A packed piece grows up to a thousand times, so each small one is counted and written before the next
                        // is unpacked: the file is never in memory whole.
                        let pieces: Vec<bytes::Bytes> = match next {
                            Some(c) if gz => (0..c.len()).step_by(4096).map(|i| c.slice(i..c.len().min(i + 4096))).collect(),
                            Some(c) => vec![c],
                            None => vec![bytes::Bytes::new()],
                        };
                        for piece in pieces {
                            let chunk = if last { unpack.end()? } else { unpack.feed(piece)? };
                            f.size += chunk.len() as i64;
                            if f.size as u64 > MAX_SINGLE_UPLOAD {
                                return Err(too_big());
                            }
                            room(used + coming.more(chunk.len() as i64), f.size, limit)?;
                            Own::room(&own, f.size)?;
                            if f.size - asked > DISK_ASKED {
                                asked = f.size;
                                if super::files::disk_full(&state.cfg.upload_dir, 0) {
                                    return Err(AppErr::TooLarge(super::files::NO_ROOM.into()));
                                }
                            }
                            out.write_all(&chunk).await.map_err(disk)?;
                        }
                        if last {
                            break;
                        }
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
    read?;
    // From here keep_file deletes it, unless an item has it. It runs as a task of its own: a sender who goes away now, or a
    // request that takes too long, would else end it between the file and its item, and leave a file nobody counts.
    unkept.0 = None;
    let (state, actor, who, tab) = (state.clone(), actor.clone(), who.clone(), tab_header(headers));
    carried(tokio::spawn(async move {
        let kept = keep_file(&state, &actor, &who, &tab, "/api/storage/files", f).await;
        drop(coming);
        kept
    }))
    .await
}

/// carried waits for a task that finishes whatever becomes of its request.
async fn carried<T>(task: tokio::task::JoinHandle<Result<T, AppErr>>) -> Result<T, AppErr> {
    task.await.unwrap_or_else(|e| Err(AppErr::Internal(e.into())))
}

/// Parts is one file being sent in parts: which of them are on the disk. Its document keeps the same for a server that
/// starts again meanwhile.
struct Parts {
    tid: String,
    uid: String,
    size: u64,
    path: String,
    got: std::sync::Mutex<BTreeSet<u64>>,
    /// Said once the file is taken over: held to read while a part is written, so no part writes into a finished file.
    shut: tokio::sync::RwLock<bool>,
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
                shut: Default::default(),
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
    let _turn = one_at_a_time(tid).await;
    let (shelf, limit, open) = tokio::join!(shelf_of(state, tid), limit_of(state, tid), state.db.find_docs_by_tid(&state.db.files_db, "storage_uploads", tid));
    let shelf = shelf?;
    // What a corrected file frees, and how much of that was the person's own.
    let (freed, own_freed) = if replace.is_empty() {
        place(&shelf, who, &parent_id)?;
        (0, 0)
    } else {
        let before = changeable(&shelf, who, &replace)?;
        (before.size, if before.created_by == who.id { before.size } else { 0 })
    };
    // The files still on their way take their room already, so several sent together do not pass the limit between them.
    let open = open?;
    let coming: i64 = open.iter().map(|(d, _)| int_of(d, "size")).sum::<i64>() + COMING.get(tid).map_or(0, |all| all.0);
    room(shelf.bytes - freed + coming, body.size, limit?)?;
    let own_coming: i64 = open.iter().filter(|(d, _)| d.get_str("uid").ok() == Some(actor.user_id.as_str())).map(|(d, _)| int_of(d, "size")).sum();
    Own::room(&Own::of(&shelf, actor, who), body.size + own_coming - own_freed)?;
    if super::files::disk_full(&state.cfg.upload_dir, body.size) {
        return Err(AppErr::TooLarge(super::files::NO_ROOM.into()));
    }
    if open.len() >= MAX_OPEN_UPLOADS || open.iter().filter(|(d, _)| d.get_str("uid").ok() == Some(actor.user_id.as_str())).count() >= MAX_OWN_UPLOADS {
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
    if body.private {
        d.insert("priv", true);
    }
    if let Err(e) = state.db.insert_doc(&state.db.files_db, "storage_uploads", &id, &d).await {
        let _ = tokio::fs::remove_file(&full).await;
        return Err(e.into());
    }
    OPEN.insert(id.clone(), Arc::new(Parts { tid: tid.clone(), uid: actor.user_id.clone(), size: body.size as u64, path: rel, got: Default::default(), shut: Default::default() }));
    Ok(serde_json::json!({ "id": id, "chunk": UPLOAD_CHUNK }))
}

/// PUT /api/storage/uploads/:id?offset=&gz=1 — one part, any of them, packed with gzip or not; several may arrive at once.
pub async fn put_upload_chunk(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>, Query(q): Query<OffsetQuery>, body: Body) -> Response {
    let (actor, _) = match auth_storage(&state, &Method::PUT, &headers, "storage-upload-part", 2000, 60).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    match put_part(&state, &actor, &id, q.offset.unwrap_or(-1), q.gz == Some(1), body).await {
        Ok(v) => ok_val(StatusCode::OK, "Received", v),
        Err(e) => e.into_response("put_upload_chunk"),
    }
}

async fn put_part(state: &Arc<AppState>, actor: &AuthedActor, id: &str, offset: i64, gz: bool, body: Body) -> Result<serde_json::Value, AppErr> {
    let p = parts_of(state, actor, id).await?;
    let at = u64::try_from(offset).ok().filter(|o| *o < p.size && o % UPLOAD_CHUNK == 0).ok_or_else(|| AppErr::Bad("Invalid offset".into()))?;
    let want = UPLOAD_CHUNK.min(p.size - at);
    let shut = p.shut.read().await;
    if *shut {
        return Err(ended());
    }
    let file = tokio::fs::OpenOptions::new().write(true).open(upload_path(&state.cfg, &p.path)).await.map_err(|_| ended())?;
    let mut out = BufWriter::with_capacity(DISK_BUF, file);
    let disk = |e: std::io::Error| AppErr::Internal(e.into());
    let whole = || AppErr::Bad(format!("Send each part whole: {want} bytes from this offset"));
    out.seek(SeekFrom::Start(at)).await.map_err(disk)?;
    let (mut body, mut unpack, mut n) = (body.into_data_stream(), Unpack::new(gz, want), 0u64);
    loop {
        let next = body.next().await;
        let last = next.is_none();
        let chunk = match next {
            Some(c) => unpack.feed(c.map_err(|_| AppErr::Bad("The part arrived incomplete; send it again".into()))?)?,
            None => unpack.end()?,
        };
        n += chunk.len() as u64;
        if n > want {
            return Err(whole());
        }
        out.write_all(&chunk).await.map_err(disk)?;
        if last {
            break;
        }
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
    let p = match parts_of(&state, &actor, &id).await {
        Ok(p) => p,
        Err(e) => return e.into_response("finish_upload"),
    };
    let Ok(mut shut) = tokio::time::timeout(Duration::from_secs(30), p.shut.write()).await else {
        return AppErr::Conflict("A part of this file is still arriving; try again in a moment".into()).into_response("finish_upload");
    };
    let missing = p.missing();
    // Parts that never arrived are named, so the sender sends those alone.
    if !missing.is_empty() {
        return (StatusCode::CONFLICT, Json(serde_json::json!({ "error": "Upload is incomplete; send the missing parts first", "missing": missing }))).into_response();
    }
    *shut = true;
    drop(shut);
    // A task of its own, as in upload_inner: the file has no document any more until its item is saved.
    let tab = tab_header(&headers);
    match carried(tokio::spawn(async move { finish_upload_inner(&state, &actor, &who, &id, &tab, thumb).await })).await {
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
        forget_uploads(&state.cfg, tid, [&part]).await;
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
        private: d.get_bool("priv").unwrap_or(false),
        thumb,
        at,
    };
    keep_file(state, actor, who, tab, &format!("/api/storage/uploads/{id}/finish"), f).await
}

/// end_uploads ends what a person was still sending when their access ended, so it holds no room or place any more.
pub async fn end_uploads(state: &AppState, tid: &str, user_id: &str) {
    let Ok(open) = state.db.find_docs_by_tid(&state.db.files_db, "storage_uploads", tid).await else { return };
    for (d, _) in open.iter().filter(|(d, _)| d.get_str("uid").ok() == Some(user_id)) {
        let id = d.get_str("_id").unwrap_or_default();
        OPEN.remove(id);
        forget_uploads(&state.cfg, tid, [&d.get_str("path").unwrap_or_default().to_string()]).await;
        let _ = state.db.delete_doc(&state.db.files_db, "storage_uploads", id).await;
    }
}

/// DELETE /api/storage/uploads/:id
pub async fn cancel_upload(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let (actor, _) = match auth_storage(&state, &Method::DELETE, &headers, "api", 600, 60).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Ok(p) = parts_of(&state, &actor, &id).await {
        OPEN.remove(&id);
        forget_uploads(&state.cfg, &actor.tenant_id, [&p.path]).await;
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

/// code_of is a file's design code: the one it has, else the one it gets now.
fn code_of(shelf: &Shelf, it: &StorageItem) -> String {
    it.specs.as_ref().map(|s| s.code.clone()).filter(|c| !c.is_empty()).unwrap_or_else(|| free_code(shelf, &it.id))
}

/// clean_specs tidies and checks a file's details. Its code is given once and stays.
async fn clean_specs(state: &AppState, shelf: &Shelf, who: &Who, it: &StorageItem, s: Specs) -> Result<Specs, AppErr> {
    let code = code_of(shelf, it);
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
        // A picture is seen by whoever sees a file that carries it, so one this file does not have yet is the person's own
        // upload or on a file they see: the ID of another design's, read somewhere, opens nothing.
        let held = it.specs.as_ref().is_some_and(|s| s.images.contains(id));
        if !found.is_some_and(|(d, _)| d.get_str("tid").ok() == Some(it.tenant_id.as_str()) && (held || d.get_str("c_by").ok() == Some(who.id.as_str()) || shelf.carrying(id).any(|x| shelf.can(x, who).see))) {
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
    // Moves wait for each other: two folders moved into one another at the same moment would each pass the check below, and
    // then hold each other.
    let _turn = if body.parent_id.is_some() { Some(one_at_a_time(tid).await) } else { None };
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
    let mut hides = false;
    if let Some(pid) = parent.filter(|p| *p != it.parent_id) {
        if it.cad {
            return Err(AppErr::Biz("The CAD Designer keeps its designs in this folder; it stays at Home".into()));
        }
        if shelf.closed(&it) && !who.boss {
            return Err(AppErr::Forbidden("Only the owner moves a private file".into()));
        }
        place(&shelf, who, pid)?;
        if shelf.get(pid).is_some_and(|f| shelf.trail(f).any(|x| x.id == id)) {
            return Err(AppErr::Bad("Cannot move a folder into itself or a folder inside it".into()));
        }
        deep(&shelf, pid, levels(&shelf, &it))?;
        // Moved into a folder where they were given more, it would open to them further than it was given. Moved Home it
        // would leave their sight, unless it names them itself: a person sees what they were given and no more.
        let there = shelf.can(&StorageItem { parent_id: pid.to_string(), ..it.as_ref().clone() }, who);
        if !there.see {
            return Err(AppErr::Forbidden("You would not see it there any more, so the owner has to move it".into()));
        }
        if (there.load && !can.load) || (there.write && !can.write) || (can.once && !there.once) {
            return Err(AppErr::Forbidden("You may do more in that folder than with this file, so someone who manages it has to move it".into()));
        }
        hides = !shelf.closed(&it) && shelf.get(pid).is_some_and(|f| shelf.closed(f));
    }
    let specs = match body.specs {
        Some(_) if it.kind != "file" => return Err(AppErr::Bad("Details are kept on files, not folders".into())),
        Some(s) => Some(clean_specs(state, &shelf, who, &it, s).await?.to_doc()),
        None => None,
    };
    // A file among the CAD designs always has its code, one moved there and one whose details are taken off too.
    let designs = it.kind == "file" && shelf.get(parent.unwrap_or(&it.parent_id)).is_some_and(|p| shelf.trail(p).any(|x| x.cad));
    let bare = designs.then(|| Specs { code: code_of(&shelf, &it), ..Default::default() }.to_doc());
    // What goes into a private folder is closed to outside links, as it is when it is made private itself.
    if hides {
        end_links(state, tid, &shelf, &it).await?;
    }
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
        if let Some(b) = bare.as_ref().filter(|_| !d.contains_key("spec")) {
            d.insert("spec", b.clone());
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

/// PUT /api/storage/:id/access {private, people: [{user, level: see|load|once|edit, again, minutes, until}]} — the owner says
/// who may see and take an item, and for how long. One made private is no longer open to outside links either.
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
    let mut again: Vec<String> = Vec::new();
    for p in body.people {
        if !team.iter().any(|(d, _)| d.get_str("_id").ok() == Some(p.user.as_str())) {
            return Err(AppErr::Bad("Choose people of your team".into()));
        }
        if list.iter().any(|g| g.user == p.user) {
            return Err(AppErr::Bad("Name each person once".into()));
        }
        let until = ends(p.minutes)?.or(p.until);
        if p.again { again.push(p.user.clone()); }
        list.push(Grant { user: p.user, level: p.level, used: None, until });
    }
    let hides = body.private && !it.private;
    let out = alter(state, tid, id, |d| {
        d.insert("u_at", bson_now_ms());
        // A one-time download already taken stays taken unless the owner gives it again, also one taken this moment.
        let now = StorageItem::from_doc(d);
        for g in list.iter_mut().filter(|g| g.level == Level::Once && !again.contains(&g.user)) {
            g.used = now.access.iter().find(|x| x.user == g.user && x.level == Level::Once).and_then(|x| x.used);
        }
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
    // The links end once it is private, so one made in between is found too.
    if hides {
        end_links(state, tid, shelf_of(state, tid).await?.as_ref(), &it).await?;
    }
    state.redis.publish_changed(tid, "storage", tab, false);
    spawn_audit(&state.db, actor, "changed who sees a file", "storage", id, &new.name, "PUT", &format!("/api/storage/{id}/access"), Some(&old), Some(&new));
    Ok(new.seen(can, who.boss))
}

/// PUT /api/storage/access {ids, people: [{user, level, minutes}], remove, private} — the owner opens several designs, files
/// or folders to people at once, or takes those names off them again. Whoever else is named on them stays.
pub async fn storage_access_many(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<AccessManyBody>) -> Response {
    let (actor, who) = match auth_storage(&state, &Method::PUT, &headers, "api", 600, 60).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    match access_many_inner(&state, &actor, &who, body, &tab_header(&headers)).await {
        Ok(n) => ok_val(StatusCode::OK, &format!("Access saved on {n} {}", if n == 1 { "item" } else { "items" }), n),
        Err(e) => e.into_response("storage_access_many"),
    }
}

async fn access_many_inner(state: &AppState, actor: &AuthedActor, who: &Who, body: AccessManyBody, tab: &str) -> Result<usize, AppErr> {
    if !who.boss {
        return Err(AppErr::Forbidden("Only the owner says who sees a file".into()));
    }
    let tid = &actor.tenant_id;
    let ids: BTreeSet<&str> = body.ids.iter().map(String::as_str).collect();
    if ids.is_empty() || ids.len() > MAX_AT_ONCE {
        return Err(AppErr::Bad(format!("Choose 1 to {MAX_AT_ONCE} items at a time")));
    }
    if body.people.len() > MAX_PEOPLE || (body.people.is_empty() && body.private.is_none()) {
        return Err(AppErr::Bad("Choose who gets access".into()));
    }
    let shelf = shelf_of(state, tid).await?;
    // Everything is checked before the first item changes, so a refusal changes none of them.
    let mut list = Vec::with_capacity(ids.len());
    for id in ids {
        list.push(found(&shelf, who, id)?.0);
    }
    if !body.remove && body.people.iter().any(|p| p.level == Level::Once) && list.iter().any(|x| x.kind == "folder") {
        return Err(AppErr::Bad("A one-time download is given file by file; leave the folders out".into()));
    }
    let team = state.db.find_docs_by_tid(&state.db.main_db, "users", tid).await?;
    let mut given: Vec<Grant> = Vec::new();
    for p in &body.people {
        if !team.iter().any(|(d, _)| d.get_str("_id").ok() == Some(p.user.as_str())) {
            return Err(AppErr::Bad("Choose people of your team".into()));
        }
        if given.iter().any(|g| g.user == p.user) {
            return Err(AppErr::Bad("Name each person once".into()));
        }
        // Given here a one-time download may be taken anew: the owner has just given it.
        given.push(Grant { user: p.user.clone(), level: p.level, used: None, until: ends(p.minutes)? });
    }
    let named = |g: &Grant| given.iter().any(|n| n.user == g.user);
    if !body.remove && list.iter().any(|x| x.access.iter().filter(|g| !named(g)).count() + given.len() > MAX_PEOPLE) {
        return Err(AppErr::Bad(format!("Name up to {MAX_PEOPLE} people on one item")));
    }
    let mut done = 0;
    for it in &list {
        let out = alter(state, tid, &it.id, |d| {
            // Read from the document as it is now, so a download taken this moment stays taken for whoever else is named.
            let mut people = StorageItem::from_doc(d).access;
            people.retain(|g| !named(g));
            if !body.remove {
                people.extend(given.iter().cloned());
            }
            d.insert("u_at", bson_now_ms());
            if people.is_empty() {
                d.remove("acc");
            } else {
                d.insert("acc", grants_doc(&people));
            }
            match body.private {
                Some(true) => {
                    d.insert("priv", true);
                }
                Some(false) => {
                    d.remove("priv");
                }
                None => {}
            }
            true
        })
        .await?;
        let Some((old, new)) = out else { continue };
        // One made private is no longer open to outside links, as in storage_access_inner.
        if new.private && !old.private {
            end_links(state, tid, shelf_of(state, tid).await?.as_ref(), it).await?;
        }
        spawn_audit(&state.db, actor, "changed who sees a file", "storage", &new.id, &new.name, "PUT", "/api/storage/access", Some(&old), Some(&new));
        done += 1;
    }
    state.redis.publish_changed(tid, "storage", tab, false);
    Ok(done)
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
    if root.cad {
        return Err(AppErr::Biz("The CAD Designer keeps its designs in this folder; delete what is in it instead".into()));
    }
    if shelf.under(id).iter().any(|x| !shelf.can(x, who).write) {
        return Err(AppErr::Forbidden("This folder holds files you may not change; ask the owner to delete it".into()));
    }
    erase(state, tid, &shelf, &root).await?;
    state.redis.publish_changed(tid, "storage", tab, false);
    spawn_audit(&state.db, actor, "deleted storage item", "storage", &root.id, &root.name, "DELETE", &format!("/api/storage/{id}"), Some(root.as_ref()), None::<&StorageItem>);
    Ok(())
}

/// erase deletes an item for good, and with a folder everything in it: their documents, then their files on the disk. Who
/// may do so is the caller's to check. Answers how many files went and the bytes they took.
pub async fn erase(state: &AppState, tid: &str, shelf: &Shelf, it: &Arc<StorageItem>) -> Result<(usize, i64), AppErr> {
    // The deepest first, so what is still there always has its folders, and with them whether it is private.
    let mut gone = shelf.under(&it.id);
    gone.push(it.clone());
    gone.sort_by_cached_key(|x| std::cmp::Reverse(shelf.trail(x).count()));
    for part in gone.chunks(50) {
        let mut going = Vec::with_capacity(part.len());
        for x in part {
            going.push(state.db.delete_doc(&state.db.files_db, "storage_items", &x.id));
        }
        for r in futures::future::join_all(going).await {
            r?;
        }
        shelf::change(state, tid, |s| part.iter().for_each(|x| s.remove(&x.id))).await;
        let paths: Vec<&String> = part.iter().flat_map(|x| [&x.path, &x.thumb_path, &x.med_path, &x.low_path]).collect();
        forget_uploads(&state.cfg, tid, paths).await;
    }
    let files = gone.iter().filter(|x| x.kind == "file");
    Ok(files.fold((0, 0), |(n, size), x| (n + 1, size + x.size)))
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

/// shareable is what the person may do with an item they may open to people outside.
fn shareable(shelf: &Shelf, who: &Who, id: &str, once: bool) -> Result<Can, AppErr> {
    let (it, can) = found(shelf, who, id)?;
    if !(can.write && can.load) {
        return Err(AppErr::Forbidden("Your role does not share files outside".into()));
    }
    if shelf.closed(&it) && !who.boss {
        return Err(AppErr::Forbidden("Only the owner shares a private file".into()));
    }
    // A folder's link gives every file in it, so it asks for the same right to each of them.
    if it.kind == "folder" && !who.boss && shelf.under(id).iter().map(|x| shelf.can(x, who)).any(|c| !(c.write && c.load) || c.once) {
        return Err(AppErr::Forbidden("This folder holds files you may not share; share the others one by one, or ask the owner".into()));
    }
    if once && it.kind != "file" {
        return Err(AppErr::Bad("A one-time link opens one file, not a folder".into()));
    }
    Ok(can)
}

/// POST /api/storage/:id/links {minutes, once} makes one more link of an item, which ends after so many minutes, after one
/// download, or at whichever comes first; {remove: token} ends one now. The token comes in the body, so no log keeps it.
pub async fn storage_links(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>, Json(body): Json<LinkBody>) -> Response {
    let (actor, who) = match auth_storage(&state, &Method::POST, &headers, "api", 600, 60).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    let ending = body.remove.is_some();
    match links_inner(&state, &actor, &who, &id, body).await {
        Ok(it) => ok_val(StatusCode::OK, if ending { "Link ended" } else { "Link ready" }, it),
        Err(e) => e.into_response("storage_links"),
    }
}

async fn links_inner(state: &AppState, actor: &AuthedActor, who: &Who, id: &str, body: LinkBody) -> Result<StorageItem, AppErr> {
    let tid = &actor.tenant_id;
    let shelf = shelf_of(state, tid).await?;
    let can = shareable(&shelf, who, id, body.once)?;
    let link = Link { token: new_token(), until: ends(body.minutes)?, once: body.once, by: actor.name.clone(), uid: actor.user_id.clone(), at: Utc::now() };
    let mut full = false;
    let out = alter(state, tid, id, |d| {
        let held = d.get_array("links").ok().into_iter().flatten().filter_map(Bson::as_document).filter(|l| !l.contains_key("took")).map(Link::from_doc);
        let mut list: Vec<Link> = held.filter(|l| !shelf::ended(l.until) && body.remove.as_ref() != Some(&l.token)).collect();
        if body.remove.is_none() {
            full = list.len() >= MAX_LINKS;
            if full {
                return false;
            }
            list.push(link.clone());
        }
        d.insert("links", list.iter().map(Link::to_doc).collect::<Vec<_>>());
        d.insert("u_at", bson_now_ms());
        true
    })
    .await?;
    if full {
        return Err(AppErr::Conflict(format!("This has {MAX_LINKS} links open; end one first")));
    }
    let Some((_, new)) = out else { return Err(not_here()) };
    // Made private while this link was being made: the owner's change ends the links, this one too.
    if !who.boss && body.remove.is_none() && shelf_of(state, tid).await?.get(id).is_none_or(|x| x.private) {
        alter(state, tid, id, |d| d.remove("links").is_some()).await?;
        return Err(AppErr::Forbidden("Only the owner shares a private file".into()));
    }
    let kind = match (link.once, body.minutes.unwrap_or(0)) {
        (true, 0) => "one download".to_string(),
        (true, m) => format!("one download within {m} minutes"),
        (false, 0) => "no end".to_string(),
        (false, m) => format!("{m} minutes"),
    };
    let (action, detail) = if body.remove.is_some() { ("ended a link", new.name.clone()) } else { ("made a link", format!("{} · {kind}", new.name)) };
    spawn_audit(&state.db, actor, action, "storage", id, &detail, "POST", &format!("/api/storage/{id}/links"), None::<&StorageItem>, None::<&StorageItem>);
    Ok(new.seen(can, who.boss))
}

async fn share_inner(state: &AppState, actor: &AuthedActor, who: &Who, id: &str, body: ShareBody) -> Result<StorageItem, AppErr> {
    let tid = &actor.tenant_id;
    let shelf = shelf_of(state, tid).await?;
    let can = shareable(&shelf, who, id, body.once)?;
    let out = alter(state, tid, id, |d| {
        d.insert("u_at", bson_now_ms());
        d.remove("share_one");
        if !body.enabled {
            d.remove("share_tok");
            d.remove("share_by");
            return true;
        }
        if d.get_str("share_tok").unwrap_or("").is_empty() {
            d.insert("share_tok", new_token());
            d.insert("share_by", &actor.user_id);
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
/// what it gets (an address that changes with the file). view: for the app's 3D viewer, which is showing it too.
struct Want {
    inline: bool,
    view: bool,
    quality: String,
    chunk: Option<i64>,
    keep: bool,
}

impl Want {
    fn of(q: FileQuery) -> Want {
        let view = q.view.as_deref() == Some("1");
        Want { inline: view || q.inline.as_deref() == Some("1"), view, quality: q.quality.or(q.size).unwrap_or_default(), chunk: q.chunk, keep: q.v.is_some() }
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

/// only_picture is whether what is asked for is the small picture of a photo alone. A video's smaller copy is the video,
/// whole, and takes the same right as the file.
fn only_picture(it: &StorageItem, quality: &str) -> bool {
    small_copy(it, quality).is_some_and(|(_, kind)| kind.starts_with("image/"))
}

/// told is whether somebody's taking of a file is news: the first in an hour. A download asked for in pieces from its
/// second byte on is one all the same, and each piece of it is not.
fn told(uid: &str, id: &str) -> bool {
    static TOLD: LazyLock<DashMap<(String, String), std::time::Instant>> = LazyLock::new(DashMap::new);
    const HOUR: Duration = Duration::from_secs(3600);
    if TOLD.len() > 20_000 {
        TOLD.retain(|_, at| at.elapsed() < HOUR);
    }
    TOLD.insert((uid.to_string(), id.to_string()), std::time::Instant::now()).is_none_or(|at| at.elapsed() >= HOUR)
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
    let full = !only_picture(&it, &want.quality);
    // What does not open in the page goes out as a download, whatever it was asked for as.
    let inline = want.inline && opens_here(small_copy(&it, &want.quality).map_or(it.mime.as_str(), |(_, kind)| kind));
    if full && !can.load {
        return Err(AppErr::Forbidden(if can.once { TAKEN } else { "You may see this file, but not download it" }.into()));
    }
    let once = full && can.once;
    if once && want.inline {
        return Err(AppErr::Forbidden(ONCE_INLINE.into()));
    }
    let taking = full && !inline && method != Method::HEAD && (once || {
        // Noted either way, so a download carried on after its start was logged is not logged again.
        let news = told(&who.id, id);
        news || whole(headers)
    });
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
        // Looked at in 3D, a design is not yet taken to be made: the log says who opened it, and it is not marked downloaded.
        let looked = want.view && !once;
        // Taken by somebody who adds no files here: the file is marked downloaded.
        if !can.write && !looked && it.downloaded_at.is_none() {
            alter(state, tid, id, |d| {
                d.extend(doc! {"dl_at": bson_now_ms(), "dl_by": &actor.name});
                true
            })
            .await?;
        }
        if once || (!can.write && !looked) {
            state.redis.publish_changed(tid, "storage", "", false);
        }
        spawn_audit(&state.db, actor, if looked { "opened file in 3D" } else { "downloaded file" }, "storage", id, &it.name, "GET", &format!("/api/storage/{id}/file"), None::<&StorageItem>, None::<&StorageItem>);
    }
    Ok(resp)
}

/// Opened is what a share link opens: the item, whether for one download, until when, and the link itself unless it is the
/// item's standing one.
struct Opened {
    shelf: Arc<Shelf>,
    item: Arc<StorageItem>,
    once: bool,
    link: Option<Link>,
    /// Who made the link; None for one from before links kept it.
    maker: Option<Who>,
}

impl Opened {
    /// gives says the link's maker may still give this item to people outside: someone who left the team, or whose role no
    /// longer opens it, leaves no way in behind.
    fn gives(&self, x: &StorageItem) -> bool {
        self.maker.as_ref().is_none_or(|w| {
            let can = self.shelf.can(x, w);
            can.write && can.load && (w.boss || !(can.once || self.shelf.closed(x)))
        })
    }
}

/// hidden_from is which of these items a person may not see, as they were not given them. The activity log names no such
/// file to them (settings.rs).
pub async fn hidden_from(state: &AppState, tid: &str, user_id: &str, role: &str, root: bool, ids: &[String]) -> Vec<String> {
    let who = Who::new(user_id, role, root);
    if who.boss || ids.is_empty() {
        return Vec::new();
    }
    let Ok(shelf) = shelf_of(state, tid).await else { return ids.to_vec() };
    ids.iter().filter(|id| shelf.get(id).is_some_and(|x| !shelf.can(x, &who).see)).cloned().collect()
}

/// pictures_hidden_from is which of these pictures belong to designs a person does not see: of a design's, those no file
/// open to them carries and somebody else sent up. The activity log names no such picture to them (settings.rs).
pub async fn pictures_hidden_from(state: &AppState, tid: &str, who: &Who, ids: &[String]) -> Vec<String> {
    if who.boss || ids.is_empty() {
        return Vec::new();
    }
    let Ok(shelf) = shelf_of(state, tid).await else { return ids.to_vec() };
    ids.iter().filter(|id| !shelf.carrying(id).any(|x| shelf.can(x, who).see)).cloned().collect()
}

/// maker_of is what a link's maker may do in the company now. Err: they are no longer of it.
pub async fn maker_of(state: &AppState, tid: &str, uid: &str) -> Result<Option<Who>, ()> {
    if uid.is_empty() {
        return Ok(None);
    }
    let Ok(Some((u, _))) = state.db.get_doc(&state.db.main_db, "users", uid).await else { return Err(()) };
    let theirs = u.get_str("tid").ok() == Some(tid) || u.get_array("firms").is_ok_and(|f| f.iter().any(|x| x.as_str() == Some(tid)));
    if !theirs || !u.get_bool("active").unwrap_or(false) {
        return Err(());
    }
    Ok(Some(Who::new(uid, u.get_str("role").unwrap_or(""), u.get_bool("root").unwrap_or(false))))
}

/// shared finds what a share link opens. The token is looked up across companies: it is the whole right to the item.
async fn shared(state: &AppState, headers: &HeaderMap, token: &str) -> Result<Opened, Response> {
    enforce_public_rate_limit(headers, "public", 600, 60, &state.redis).await?;
    let token = token.trim();
    let gone = || AppErr::NotFound("This link has ended, or sharing was turned off".into()).into_response("public_storage");
    if !(16..=100).contains(&token.len()) {
        return Err(gone());
    }
    let row = match state.db.find_one_unique(&state.db.files_db, "storage_items", "share_tok_1", &encode_str_key(token)).await {
        Ok(Some((d, _))) => Some(d),
        _ => items(state).find_one(doc! {"links.t": token}, FindOpts::new().projection(doc! {"tid": 1})).await.ok().flatten(),
    };
    let Some(d) = row else { return Err(gone()) };
    let Ok(shelf) = shelf_of(state, d.get_str("tid").unwrap_or_default()).await else { return Err(gone()) };
    let Some(item) = shelf.get(d.get_str("_id").unwrap_or_default()).cloned() else { return Err(gone()) };
    // A business AnnexOne suspended gives out nothing, as its people open nothing.
    if !access_for(&state.db, &state.redis, &state.auth, &item.tenant_id).await.is_ok_and(|x| x.suspended.is_empty()) {
        return Err(gone());
    }
    let link = item.links.iter().find(|l| l.token == token && !shelf::ended(l.until)).cloned();
    let standing = item.share_token == token;
    if !standing && link.is_none() {
        return Err(gone());
    }
    let Ok(maker) = maker_of(state, &item.tenant_id, link.as_ref().map_or(&item.share_by, |l| &l.uid)).await else { return Err(gone()) };
    let once = if standing { item.share_once } else { link.as_ref().is_some_and(|l| l.once) };
    let open = Opened { once, link: link.filter(|_| !standing), shelf, item, maker };
    if open.gives(&open.item) { Ok(open) } else { Err(gone()) }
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
        created_at: it.created_at,
        updated_at: it.updated_at,
        ..Default::default()
    }
}

/// GET /api/public/storage/:token
pub async fn public_storage(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(token): Path<String>) -> Response {
    let open = match shared(&state, &headers, &token).await {
        Ok(x) => x,
        Err(r) => return r,
    };
    // A private file inside a shared folder stays private, and so does one the link's maker may not share.
    let mut children: Vec<StorageItem> = open.shelf.all().filter(|x| open.item.kind == "folder" && x.parent_id == open.item.id && !x.private && open.gives(x)).map(|x| outside(x)).collect();
    let Opened { item, once, link, .. } = open;
    children.sort_by(by_name);
    children.truncate(500);
    let owner = load_company(&state.db, &state.auth, &item.tenant_id).await.map(|c| c.name).unwrap_or_default();
    ok_val(StatusCode::OK, "Shared item", serde_json::json!({ "item": StorageItem { share_once: once, ..outside(&item) }, "children": children, "owner": owner, "until": link.and_then(|l| l.until) }))
}

/// GET /api/public/storage/:token/file
pub async fn public_storage_file(State(state): State<Arc<AppState>>, method: Method, headers: HeaderMap, Path(token): Path<String>, Query(q): Query<FileQuery>) -> Response {
    let open = match shared(&state, &headers, &token).await {
        Ok(x) => x,
        Err(r) => return r,
    };
    let mut target = open.item.clone();
    if let Some(sub) = q.item.as_deref().map(str::trim).filter(|s| !s.is_empty() && *s != open.item.id) {
        let root = &open.item;
        let Some(ch) = open.shelf.get(sub).filter(|x| root.kind == "folder" && x.parent_id == root.id && x.kind == "file" && !x.private && open.gives(x)) else {
            return AppErr::NotFound("File not found".into()).into_response("public_storage_file");
        };
        target = ch.clone();
    }
    let Opened { once, link, item: root, .. } = open;
    let want = Want::of(q);
    let mut back: Option<GiveBack> = None;
    if once && !only_picture(&target, &want.quality) {
        if want.inline {
            return AppErr::Forbidden(ONCE_INLINE.into()).into_response("public_storage_file");
        }
        if method != Method::HEAD {
            let (tid, id, token) = (root.tenant_id.clone(), root.id.clone(), token.trim().to_string());
            // The link ends as its download starts, and comes back if the file did not go out whole.
            let took = alter(&state, &tid, &id, |d| {
                if link.is_none() {
                    return d.get_str("share_tok").ok() == Some(token.as_str()) && d.remove("share_tok").is_some();
                }
                let Ok(list) = d.get_array_mut("links") else { return false };
                // Marked and not removed, so it can only come back while it is still on the list: ending the link, or making
                // the file private, takes the mark with it.
                match list.iter_mut().filter_map(Bson::as_document_mut).find(|l| l.get_str("t").ok() == Some(token.as_str()) && !l.contains_key("took")) {
                    Some(l) => l.insert("took", true).is_none(),
                    None => false,
                }
            })
            .await;
            if !matches!(took, Ok(Some(_))) {
                return AppErr::NotFound("This link was for one download, and it has been used".into()).into_response("public_storage_file");
            }
            let state = state.clone();
            back = Some(Box::new(move || {
                tokio::spawn(async move {
                    let _ = alter(&state, &tid, &id, |d| {
                        if link.is_none() {
                            return d.get_bool("share_one").unwrap_or(false) && !d.contains_key("share_tok") && d.insert("share_tok", &token).is_none();
                        }
                        let Ok(list) = d.get_array_mut("links") else { return false };
                        list.iter_mut().filter_map(Bson::as_document_mut).any(|l| l.get_str("t").ok() == Some(token.as_str()) && l.remove("took").is_some())
                    })
                    .await;
                });
            }));
        }
    }
    serve_storage_file(&state, &headers, &target, &want, back).await
}

/// brochure_design is a design as the PDF Maker's links may show it: a file of the company that is not private, by itself
/// or by a folder holding it.
pub fn brochure_design<'a>(shelf: &'a Shelf, id: &str) -> Option<&'a Arc<StorageItem>> {
    shelf.get(id).filter(|x| x.kind == "file" && !shelf.closed(x))
}

/// is_picture says a file is itself a picture a page can show.
pub fn is_picture(it: &StorageItem) -> bool {
    it.mime.to_ascii_lowercase().starts_with("image/") && opens_here(&it.mime)
}

/// may_give says whether a person may show a design outside the company, as a share link of it asks (shareable).
pub fn may_give(shelf: &Shelf, who: &Who, id: &str) -> bool {
    shareable(shelf, who, id, false).is_ok()
}

/// send_picture shows a picture file in the page, its small copy when small is asked for and it has one.
pub async fn send_picture(state: &AppState, headers: &HeaderMap, it: &StorageItem, small: bool) -> Response {
    let want = Want { inline: true, view: false, quality: if small { "low".into() } else { String::new() }, chunk: None, keep: false };
    serve_storage_file(state, headers, it, &want, None).await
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

/// OneGo is a one-time download going out: when it ends before half of it went, the right to it is given back. Later than
/// that it stays used, or somebody could stop each time just before the end and keep both the file and the right.
struct OneGo<S> {
    inner: S,
    /// What is still to go out before the right is used for good.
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
pub fn opens_here(kind: &str) -> bool {
    // However the kind is written (IMAGE/SVG+XML, or with something after it), a picture that holds scripts is no picture.
    let kind = kind.to_ascii_lowercase();
    let runs = kind.contains("svg") || kind.contains("xml") || kind.contains("html");
    !runs && (kind.starts_with("image/") || kind.starts_with("video/") || kind.starts_with("audio/") || kind == "application/pdf" || kind == "text/plain")
}

/// packs is whether gzip makes a file enough smaller to be worth it, judged by how it starts.
async fn packs(f: &mut tokio::fs::File) -> bool {
    let mut head = Vec::with_capacity(HEAD);
    let read = (&mut *f).take(HEAD as u64).read_to_end(&mut head).await.is_ok();
    f.seek(SeekFrom::Start(0)).await.is_ok() && read && smaller(&head)
}

async fn serve_storage_file(state: &AppState, headers: &HeaderMap, item: &StorageItem, want: &Want, back: Option<GiveBack>) -> Response {
    let (rel, ctype) = small_copy(item, &want.quality).unwrap_or((&item.path, &item.mime));
    let opened = async {
        if item.kind != "file" || !valid_upload(&item.tenant_id, rel) {
            return Err(std::io::Error::from(std::io::ErrorKind::NotFound));
        }
        let f = open_upload(&state.cfg, rel).await?;
        let total = f.metadata().await?.len();
        Ok((f, total))
    };
    let (mut f, total) = match opened.await {
        Ok(x) => x,
        Err(_) => {
            if let Some(back) = back {
                back();
            }
            return AppErr::NotFound("File not found".into()).into_response("serve_file");
        }
    };
    // What a file holds never changes: a new one has a path of its own. Its time on the disk says when it was last opened (archive.rs).
    let tag = format!("\"{total:x}-{}\"", hash12(rel));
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
    // Only a picture, video, sound, PDF or plain text goes out as what it is. Anything else is nameless bytes: a file sent
    // up as a script would else load as one of the app's own (its pages run scripts of this address alone).
    let kind = if opens_here(ctype) { ctype } else { "application/octet-stream" };
    for (k, v) in [(CONTENT_TYPE, kind), (CONTENT_DISPOSITION, &named), (CACHE_CONTROL, cache), (ETAG, &tag)] {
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
    // A whole download that gzip makes smaller goes out packed, and the browser unpacks it as it saves it; so does a mesh on
    // its way to the 3D viewer. It then has no
    // tag and takes no ranges: a piece of the packed bytes would not continue the file.
    let zips = asked(ACCEPT_ENCODING).split(',').any(|e| e.trim().split(';').next() == Some("gzip"));
    if back.is_none() && (!want.inline || want.view) && zips && asked(RANGE).is_empty() && PACK_SIZES.contains(&total) && !ctype.starts_with("video/") && !ctype.starts_with("image/") && packs(&mut f).await {
        h.remove(ETAG);
        h.remove(ACCEPT_RANGES);
        *resp.body_mut() = Body::from_stream(ReaderStream::with_capacity(f, DISK_BUF));
        resp.extensions_mut().insert(Zip);
        return resp;
    }
    h.insert(CONTENT_LENGTH, HeaderValue::from(total));
    let out = ReaderStream::with_capacity(f, DISK_BUF);
    *resp.body_mut() = match back {
        Some(back) => Body::from_stream(OneGo { inner: out, left: total.div_ceil(2), back: Some(back) }),
        None => Body::from_stream(out),
    };
    resp
}

fn spawn_transcode(state: Arc<AppState>, id: String, tid: String, rel: String, now: DateTime<Utc>) {
    if UNMADE.contains(&rel) || !TRANSCODING.insert(id.clone()) {
        return;
    }
    tokio::spawn(async move {
        let _guard = scopeguard_remove(&id);
        let Ok(_turn) = ONE_VIDEO.acquire().await else { return };
        // ffmpeg reads it from its own place.
        if open_upload(&state.cfg, &rel).await.is_err() {
            return;
        }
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
                        .args(["-nostdin", "-v", "error", "-y", "-protocol_whitelist", "file", "-format_whitelist", VIDEO_KINDS, "-i"])
                        .arg(&src)
                        .args(["-vf", &format!("scale='trunc(min({scale},iw)/2)*2':-2"), "-pix_fmt", "yuv420p", "-c:v", "libx264", "-preset", "veryfast", "-threads", "2", "-crf", &crf, "-c:a", "aac", "-b:a", &ab, "-movflags", "+faststart", "-fs", &MAX_COPY.to_string()])
                        .arg(&dst)
                        // When the time is up the wait for it is dropped, and ffmpeg is stopped with it.
                        .kill_on_drop(true)
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .status(),
                )
                .await;
                // One that reached the largest size was cut off there, and half a video is no copy of it.
                let size = tokio::fs::metadata(&dst).await.map_or(0, |m| m.len());
                match status {
                    Ok(Ok(out)) if out.success() && (1..MAX_COPY - (1 << 20)).contains(&size) => dst_rel,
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
            UNMADE.insert(rel);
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
            forget_uploads(&state.cfg, &tid, [&med_rel, &low_rel]).await;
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
            let held = shelf_of(state, tid).await?.all().find(|x| x.kind == "folder" && x.parent_id.is_empty() && x.name == CAD_FOLDER).map(|x| x.id.clone());
            let folder = match held {
                Some(f) => f,
                None => {
                    let f = new_uuid();
                    let row = doc! {"_id": &f, "tid": tid, "type": "folder", "name": CAD_FOLDER, "c_at": now, "u_at": now};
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
        a.db.collection("cads").drop().await?;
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
            super::lead::turn().await;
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
