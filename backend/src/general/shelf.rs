//! What a company keeps in Storage, held in RAM, and what each person may do with it (v1.74).
//!
//! The folders and files of a company are read once and kept (SHELVES) while somebody uses them, so a folder opens
//! without reading every item again, and a file's folders are at hand to say who sees it. storage.rs puts every change
//! here as it saves it; it leaves RAM when nobody uses it for a while (ram.rs).
//!
//! A person's role says what they may do in Storage: see it, download from it, add to it and change it. The owner (and
//! AnnexOne's root account) says more, item by item: a private file or folder is seen by them alone and by the people
//! they name on it, and a name on any item decides what that person may do with it, whatever their role opens: see it,
//! download it, download it once, or change it, for good or until a time. What is nearest to a file decides: the file's
//! own names first, then its folder's, up to Home.
//!
//! One folder at Home is the CAD Designer's (cad): a role that opens CAD designs and no Storage sees that folder and
//! what is in it, and nothing else.

use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use bson::{Bson, Document};
use chrono::{DateTime, Utc};
use dashmap::DashMap;
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use super::handlers::AppState;
use super::roles;
use crate::auth::{can_read, can_write};
use crate::kv::Op;
use crate::ops::{set_opt_i64, set_opt_str};

/// A shelf is read whole again after this long, whatever Redis says of it (version_key).
const AGAIN: Duration = Duration::from_secs(900);

/// Level is what a person named on an item may do with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// Looks at its name, details and small copy.
    See,
    /// Downloads it as often as they like.
    Load,
    /// Downloads it one time.
    Once,
    /// Downloads it, adds to it and changes it.
    Edit,
}

impl Level {
    fn word(self) -> &'static str {
        match self {
            Level::See => "see",
            Level::Load => "load",
            Level::Once => "once",
            Level::Edit => "edit",
        }
    }

    fn of(s: &str) -> Level {
        match s {
            "load" => Level::Load,
            "once" => Level::Once,
            "edit" => Level::Edit,
            _ => Level::See,
        }
    }
}

/// Grant is one person named on an item. used is when a one-time download was taken; until is when what they were given
/// ends: from then on the item is closed to them, whatever their role opens, until the owner names them anew.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Grant {
    pub user: String,
    pub level: Level,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub used: Option<DateTime<Utc>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until: Option<DateTime<Utc>>,
}

/// Link is an address that opens an item to whoever has it, without signing in: for one download, until a time, or both,
/// as a pre-signed link of S3 does. An item may have several at once, each ending by itself.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Link {
    pub token: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until: Option<DateTime<Utc>>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub once: bool,
    pub by: String,
    /// The maker's user ID: a link gives what its maker may still give (storage.rs). Blank on links from before v1.92.
    #[serde(skip)]
    pub uid: String,
    pub at: DateTime<Utc>,
}

/// ended is whether a time given to a person or a link has passed.
pub fn ended(until: Option<DateTime<Utc>>) -> bool {
    until.is_some_and(|t| t <= Utc::now())
}

/// Stone is one row of a design's stones: so many pieces of a shape at a size (carat_milli: all of them together, in
/// thousandths of a carat).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Stone {
    pub shape: String,
    pub size: String,
    pub pieces: i64,
    pub carat_milli: i64,
}

/// Specs are a design file's details: its code, category, weight, size, stones, description and pictures. The size is
/// the design's X, Y and Z in micrometres (x_um…), each one optional: 0 is not given.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Specs {
    pub code: String,
    pub category: String,
    pub notes: String,
    pub weight_mg: i64,
    pub x_um: i64,
    pub y_um: i64,
    pub z_um: i64,
    pub stones: Vec<Stone>,
    pub images: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageItem {
    pub id: String,
    #[serde(skip)]
    pub tenant_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub parent_id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub mime: String,
    pub size: i64,
    #[serde(skip)]
    pub path: String,
    #[serde(skip)]
    pub thumb_path: String,
    #[serde(skip)]
    pub med_path: String,
    #[serde(skip)]
    pub low_path: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub has_thumb: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub qualities: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub share_token: String,
    /// Who made the standing link, as Link.uid.
    #[serde(skip)]
    pub share_by: String,
    /// The share link opens one download, then it is gone.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub share_once: bool,
    /// Its links for a time or for one download, those that ended left out.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<Link>,
    /// Links of it are kept, one whose single download is going out at this moment among them (links leaves that out).
    #[serde(skip)]
    pub given: bool,
    /// The folder the CAD Designer page keeps its designs in, and the categories the company made for them.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub cad: bool,
    #[serde(skip)]
    pub cats: Vec<String>,
    /// What a gram of a category costs, in paise, for the categories that have a price (cat_px).
    #[serde(skip)]
    pub cat_prices: Vec<(String, i64)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub specs: Option<Specs>,
    /// When and by whom the file was first taken by somebody who does not add files (the Wax Department, say).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub downloaded_at: Option<DateTime<Utc>>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub downloaded_by: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub private: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub access: Vec<Grant>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub created_by: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub created_by_name: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// What the person asking may do with it (seen fills it).
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    pub may: Option<Can>,
}

/// Can is what one person may do with one item.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Can {
    #[serde(skip)]
    pub see: bool,
    #[serde(rename = "canDownload")]
    pub load: bool,
    /// One download, whole: the file does not open in the page first.
    #[serde(rename = "oneTime", skip_serializing_if = "std::ops::Not::not")]
    pub once: bool,
    #[serde(rename = "canChange")]
    pub write: bool,
}

impl Can {
    const ALL: Can = Can { see: true, load: true, once: false, write: true };
}

impl Grant {
    fn can(&self) -> Can {
        if ended(self.until) {
            return Can::default();
        }
        match self.level {
            Level::See => Can { see: true, ..Can::default() },
            Level::Load => Can { see: true, load: true, ..Can::default() },
            Level::Once => Can { see: true, load: self.used.is_none(), once: true, write: false },
            Level::Edit => Can::ALL,
        }
    }
}

/// Who is the person asking, with what their role opens in Storage, and in the CAD designs' folder where that is all it
/// opens. boss: the company's owner or AnnexOne's root account, who see private items and say who else does.
#[derive(Clone, Debug)]
pub struct Who {
    pub id: String,
    pub see: bool,
    /// Their role downloads what it sees.
    pub load: bool,
    pub write: bool,
    pub cad_see: bool,
    pub cad_write: bool,
    pub boss: bool,
}

impl Who {
    pub fn new(id: &str, role: &str, root: bool) -> Who {
        let see = can_read(role, "storage");
        let designs = roles::level(role, "designs").unwrap_or(0);
        Who {
            id: id.to_string(),
            see,
            load: roles::level(role, "downloads").is_none_or(|n| n > 0),
            write: see && can_write(role, "storage"),
            cad_see: designs > 0,
            cad_write: designs > 1,
            boss: root || role == "owner",
        }
    }
}

fn when(d: &Document, k: &str) -> Option<DateTime<Utc>> {
    d.get_datetime(k).ok().and_then(|t| DateTime::from_timestamp_millis(t.timestamp_millis()))
}

/// int_of reads a whole number however wide it was kept.
pub fn int_of(d: &Document, k: &str) -> i64 {
    d.get_i64(k).or_else(|_| d.get_i32(k).map(i64::from)).unwrap_or(0)
}

fn text(d: &Document, k: &str) -> String {
    d.get_str(k).unwrap_or_default().to_string()
}

/// cat_prices reads the CAD categories' prices, kept as rows of name and paise a gram: a name may hold a dot, which a
/// field's name should not.
pub fn cat_prices(d: &Document) -> Vec<(String, i64)> {
    let rows = d.get_array("cat_px").map(|a| a.as_slice()).unwrap_or_default().iter().filter_map(Bson::as_document);
    rows.map(|r| (text(r, "n"), int_of(r, "p"))).filter(|(n, p)| !n.is_empty() && *p > 0).collect()
}

impl Specs {
    pub fn from_doc(d: &Document) -> Specs {
        let rows = |k: &str| d.get_array(k).map(|a| a.as_slice()).unwrap_or_default().iter();
        Specs {
            code: text(d, "code"),
            category: text(d, "cat"),
            notes: text(d, "notes"),
            weight_mg: int_of(d, "wt"),
            x_um: int_of(d, "x_um"),
            y_um: int_of(d, "y_um"),
            z_um: int_of(d, "z_um"),
            stones: rows("stones").filter_map(Bson::as_document).map(|s| Stone { shape: text(s, "shape"), size: text(s, "size"), pieces: int_of(s, "pcs"), carat_milli: int_of(s, "ct_m") }).collect(),
            images: rows("imgs").filter_map(Bson::as_str).map(String::from).collect(),
        }
    }

    pub fn to_doc(&self) -> Document {
        let mut d = Document::new();
        set_opt_str(&mut d, "code", &self.code);
        set_opt_str(&mut d, "cat", &self.category);
        set_opt_str(&mut d, "notes", &self.notes);
        set_opt_i64(&mut d, "wt", self.weight_mg);
        set_opt_i64(&mut d, "x_um", self.x_um);
        set_opt_i64(&mut d, "y_um", self.y_um);
        set_opt_i64(&mut d, "z_um", self.z_um);
        if !self.stones.is_empty() {
            let rows: Vec<Bson> = self
                .stones
                .iter()
                .map(|s| {
                    let mut r = Document::new();
                    set_opt_str(&mut r, "shape", &s.shape);
                    set_opt_str(&mut r, "size", &s.size);
                    set_opt_i64(&mut r, "pcs", s.pieces);
                    set_opt_i64(&mut r, "ct_m", s.carat_milli);
                    Bson::Document(r)
                })
                .collect();
            d.insert("stones", rows);
        }
        if !self.images.is_empty() {
            d.insert("imgs", self.images.clone());
        }
        d
    }
}

/// grants_doc is the people named on an item, as its document holds them.
pub fn grants_doc(list: &[Grant]) -> Vec<Bson> {
    list.iter()
        .map(|g| {
            let mut d = bson::doc! {"u": &g.user, "lv": g.level.word()};
            if let Some(t) = g.used {
                d.insert("used", bson::DateTime::from_millis(t.timestamp_millis()));
            }
            if let Some(t) = g.until {
                d.insert("to", bson::DateTime::from_millis(t.timestamp_millis()));
            }
            Bson::Document(d)
        })
        .collect()
}

impl Link {
    pub fn from_doc(d: &Document) -> Link {
        Link { token: text(d, "t"), until: when(d, "to"), once: d.get_bool("one").unwrap_or(false), by: text(d, "by"), uid: text(d, "uid"), at: when(d, "at").unwrap_or_else(Utc::now) }
    }

    pub fn to_doc(&self) -> Document {
        let mut d = bson::doc! {"t": &self.token, "by": &self.by, "uid": &self.uid, "at": bson::DateTime::from_millis(self.at.timestamp_millis())};
        if let Some(t) = self.until {
            d.insert("to", bson::DateTime::from_millis(t.timestamp_millis()));
        }
        if self.once {
            d.insert("one", true);
        }
        d
    }
}

impl StorageItem {
    pub fn from_doc(d: &Document) -> StorageItem {
        let mut it = StorageItem {
            id: text(d, "_id"),
            tenant_id: text(d, "tid"),
            parent_id: text(d, "parent"),
            kind: d.get_str("type").unwrap_or("file").into(),
            name: text(d, "name"),
            mime: text(d, "mime"),
            size: int_of(d, "size"),
            path: text(d, "path"),
            thumb_path: text(d, "thumb"),
            med_path: text(d, "med"),
            low_path: text(d, "low"),
            share_token: text(d, "share_tok"),
            share_by: text(d, "share_by"),
            share_once: d.get_bool("share_one").unwrap_or(false),
            links: d.get_array("links").map(|a| a.as_slice()).unwrap_or_default().iter().filter_map(Bson::as_document).filter(|l| !l.contains_key("took")).map(Link::from_doc).collect(),
            given: d.contains_key("share_one") || d.get_array("links").is_ok_and(|l| !l.is_empty()),
            cad: d.get_bool("cad").unwrap_or(false),
            cats: d.get_array("cats").map(|a| a.as_slice()).unwrap_or_default().iter().filter_map(Bson::as_str).map(String::from).collect(),
            cat_prices: cat_prices(d),
            specs: d.get_document("spec").ok().map(Specs::from_doc),
            downloaded_at: when(d, "dl_at"),
            downloaded_by: text(d, "dl_by"),
            private: d.get_bool("priv").unwrap_or(false),
            access: d
                .get_array("acc")
                .map(|a| a.as_slice())
                .unwrap_or_default()
                .iter()
                .filter_map(Bson::as_document)
                .map(|g| Grant { user: text(g, "u"), level: Level::of(g.get_str("lv").unwrap_or_default()), used: when(g, "used"), until: when(g, "to") })
                .collect(),
            created_by: text(d, "c_by"),
            created_by_name: text(d, "c_by_name"),
            created_at: when(d, "c_at").unwrap_or_else(Utc::now),
            updated_at: when(d, "u_at").unwrap_or_else(Utc::now),
            ..Default::default()
        };
        if it.kind == "file" {
            it.has_thumb = !it.thumb_path.is_empty();
            it.qualities.push("original".into());
            if !it.med_path.is_empty() {
                it.qualities.push("medium".into());
            }
            if !it.low_path.is_empty() || !it.thumb_path.is_empty() {
                it.qualities.push("low".into());
            }
        }
        it
    }

    /// seen is the item as one person gets it: what they may do with it, its share link only for who may share it, and
    /// who else is named on it for the owner alone.
    pub fn seen(&self, can: Can, boss: bool) -> StorageItem {
        let mut it = self.clone();
        if !boss {
            it.access.clear();
        }
        if !(can.write && can.load) {
            it.share_token.clear();
            it.share_once = false;
            it.links.clear();
        }
        it.links.retain(|l| !ended(l.until));
        it.may = Some(can);
        it
    }
}

/// Shelf is one company's Storage: every item by its ID, and the bytes its files take.
#[derive(Clone)]
pub struct Shelf {
    items: FxHashMap<String, Arc<StorageItem>>,
    pub bytes: i64,
    read_at: Instant,
}

impl Shelf {
    fn new(rows: impl Iterator<Item = StorageItem>) -> Shelf {
        let mut s = Shelf { items: FxHashMap::default(), bytes: 0, read_at: Instant::now() };
        rows.for_each(|it| s.put(it));
        s
    }

    /// put keeps an item as saved, unless a later save of it got here first.
    pub fn put(&mut self, it: StorageItem) {
        if self.items.get(&it.id).is_some_and(|x| x.updated_at > it.updated_at) {
            return;
        }
        self.bytes += if it.kind == "file" { it.size } else { 0 };
        if let Some(old) = self.items.insert(it.id.clone(), Arc::new(it)) {
            self.bytes -= if old.kind == "file" { old.size } else { 0 };
        }
    }

    pub fn remove(&mut self, id: &str) {
        if let Some(old) = self.items.remove(id) {
            self.bytes -= if old.kind == "file" { old.size } else { 0 };
        }
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn get(&self, id: &str) -> Option<&Arc<StorageItem>> {
        self.items.get(id)
    }

    pub fn all(&self) -> impl Iterator<Item = &Arc<StorageItem>> {
        self.items.values()
    }

    /// trail is an item and the folders holding it, nearest first. It ends even if folders held each other.
    pub fn trail<'a>(&'a self, it: &'a StorageItem) -> impl Iterator<Item = &'a StorageItem> {
        std::iter::successors(Some(it), |x| if x.parent_id.is_empty() { None } else { self.get(&x.parent_id).map(|p| p.as_ref()) }).take(self.items.len() + 1)
    }

    /// can says what a person may do with an item: the nearest thing said about them, or about it being private, decides;
    /// with nothing said, their role does.
    pub fn can(&self, it: &StorageItem, who: &Who) -> Can {
        if who.boss {
            return Can::ALL;
        }
        let mut cad = false;
        for x in self.trail(it) {
            cad |= x.cad;
            if let Some(g) = x.access.iter().find(|g| g.user == who.id) {
                return g.can();
            }
            if x.private {
                return Can::default();
            }
            // Its folder is gone from the shelf (deleted while this was being deleted with it), and with it whether it was
            // private: only the owner sees it.
            if !x.parent_id.is_empty() && self.get(&x.parent_id).is_none() {
                return Can::default();
            }
        }
        let see = who.see || (cad && who.cad_see);
        Can { see, load: see && who.load, once: false, write: who.write || (cad && who.cad_write) }
    }

    /// cad is the folder of the CAD designs, once there is one.
    pub fn cad(&self) -> Option<&Arc<StorageItem>> {
        self.items.values().find(|x| x.cad && x.kind == "folder")
    }

    /// closed is whether an item is private, by itself or by a folder holding it.
    pub fn closed(&self, it: &StorageItem) -> bool {
        self.trail(it).any(|x| x.private)
    }

    /// under is everything inside a folder, however deep.
    pub fn under(&self, id: &str) -> Vec<Arc<StorageItem>> {
        self.items.values().filter(|x| x.id != id && self.trail(x).skip(1).any(|p| p.id == id)).cloned().collect()
    }
}

/// One company's place among the SHELVES: the shelf, once read, and the version it was read at.
type Slot = Mutex<Option<(Arc<Shelf>, Vec<u8>)>>;

static SHELVES: LazyLock<DashMap<String, Arc<Slot>>> = LazyLock::new(DashMap::new);

/// version_key holds the version of a company's Storage: a new random word with every change, by whichever server made
/// it, so each server knows whether the shelf in its RAM is still right. It outlasts AGAIN; missing, the version is blank.
fn version_key(state: &AppState, tid: &str) -> String {
    format!("annexprime:{}:shelf:{tid}", state.cfg.database)
}
const VERSION_KEEP: Duration = Duration::from_secs(24 * 3600);

/// shelf_of is a company's Storage, from RAM or read now; several asking at once read it once.
pub async fn shelf_of(state: &AppState, tid: &str) -> anyhow::Result<Arc<Shelf>> {
    super::ram::touch(tid);
    let slot = SHELVES.entry(tid.to_string()).or_default().value().clone();
    let mut held = slot.lock().await;
    // The version is read before the items: a change saved in between has the shelf read once more, never missed. With
    // Redis away the shelf stays as it was.
    let version = state.redis.one(Op::Get(version_key(state, tid))).await.map(|v| v.bytes().unwrap_or_default()).ok();
    if let Some((s, _)) = held.as_ref().filter(|(s, at)| s.read_at.elapsed() < AGAIN && version.as_ref().is_none_or(|v| v == at)) {
        return Ok(s.clone());
    }
    let rows = state.db.find_docs_by_tid(&state.db.files_db, "storage_items", tid).await?;
    let s = Arc::new(Shelf::new(rows.iter().filter(|(d, _)| !d.get_bool("is_delete").unwrap_or(false)).map(|(d, _)| StorageItem::from_doc(d))));
    *held = Some((s.clone(), version.unwrap_or_default()));
    Ok(s)
}

/// adds is whether a person adds or changes anything in Storage, by their role or by being named on an item.
pub async fn adds(state: &AppState, tid: &str, who: &Who) -> bool {
    who.write || who.boss || shelf_of(state, tid).await.is_ok_and(|s| s.all().any(|x| s.can(x, who).write))
}

/// change puts a saved change on a company's shelf, when it is in RAM, and tells the other servers. Call it after the
/// database has it: a shelf read meanwhile holds the change already, and putting it there again does no harm.
pub async fn change(state: &AppState, tid: &str, f: impl FnOnce(&mut Shelf)) {
    let slot = SHELVES.get(tid).map(|e| e.value().clone());
    let mut held = match &slot {
        Some(s) => Some(s.lock().await),
        None => None,
    };
    let next = super::util::new_id().into_bytes();
    let before = state.redis.one(Op::SetGet(version_key(state, tid), next.clone(), VERSION_KEEP)).await.map(|v| v.bytes().unwrap_or_default());
    let Some(held) = held.as_deref_mut() else { return };
    match (held.as_mut(), before) {
        (Some((s, at)), Ok(before)) if *at == before => {
            f(Arc::make_mut(s));
            *at = next;
        }
        // Another server changed something since this shelf was read: it is read anew.
        _ => *held = None,
    }
}

/// moved has every server read a company's shelf anew, after a change of many items at once.
pub async fn moved(state: &AppState, tid: &str) {
    if let Err(e) = state.redis.one(Op::SetGet(version_key(state, tid), super::util::new_id().into_bytes(), VERSION_KEEP)).await {
        tracing::warn!("storage of {tid}: the other servers were not told of a change: {e}");
    }
    forget(tid);
}

/// forget lets go of one company's shelf, or with no company of all of them.
pub fn forget(tid: &str) {
    if tid.is_empty() {
        SHELVES.clear();
    } else {
        SHELVES.remove(tid);
    }
}
