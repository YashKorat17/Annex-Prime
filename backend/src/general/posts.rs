//! Profiles: every business has one, as on Instagram. It posts photos (up to ten at once, as a carousel), reels
//! (short videos) and stories (a photo or video that shows for 24 hours), each with a caption and hashtags.
//!
//! Who sees them: every business on AnnexOne, unless the profile is private; then its network on AnnexOne (its
//! customers who are AnnexOne businesses, named by their username or by a GSTIN the business confirmed, aes.rs, and
//! the businesses that have it as their customer) and the businesses it follows (follows.rs). Stories show on the
//! overview (a row of rings) from the network and the businesses followed, and on the customer list, by each
//! customer who is in the network; a profile opens from either. Reels are ranked for each viewer (reel_feed).
//!
//! Videos have no length limit and go up in parts (the uploads below), up to MAX_VIDEO_BYTES; a story video longer
//! than STORY_PART is split into parts of STORY_PART, as Instagram does, each its own story playing its part of the
//! one file.
//!
//! Posting takes write access to posts (owners, admins and managers); anyone of the company reads. A new post
//! reaches the network's open pages through an event (events.rs), as does a story seen, which its owner counts, and
//! a reel watched, which ranks it and teaches the viewer's taste.
//!
//! Posts, stories, reels and their views are cross-company by design: a business reads the posts of every business
//! whose profile it may see (follows.rs, Audience::sees), and changes only its own.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use bson::{doc, Bson, Document};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::events::{emit, Event};
use super::files::{serve_content, sniff_image, upload_path, write_file};
use super::follows::{audience_of, can_see, follow_counts, mark_liked, profile_settings, Audience};
use super::guard::{can_write, require_write};
use super::store::col;
use super::util::{new_id, now, random_token};
use super::web::{db_error, done, fail, ok, Ctx, FormFile, Res};
use super::{audit, live, A};
use crate::algorithms::rank;
use crate::db::{DbError, FindOpts};
use crate::kv::Op;
use crate::m::{json as api_json, parse_time, to_doc, Time};
use crate::mdl::{Company, Record, User};
use crate::model;
use crate::ops::{upload_rel, valid_upload};

const STORY_LIFE_MS: i64 = 24 * 3600 * 1000;
/// MAX_VIDEO_BYTES: 2 GB a video, sent in parts.
pub const MAX_VIDEO_BYTES: i64 = 2 << 30;
/// MAX_PHOTO_BYTES: a photo, before the app shrinks it.
const MAX_PHOTO_BYTES: i64 = 20 << 20;
const MAX_POST_IMAGES: usize = 10;
/// MAX_STORY_FILES: photos and videos added to a story at once.
const MAX_STORY_FILES: usize = 10;
/// MAX_STORY_PARTS: stories one upload may become, a long video's parts among them.
const MAX_STORY_PARTS: usize = 100;
const STORY_PART: f64 = 60.0;
/// MAX_CAPTION: Instagram's own limit.
const MAX_CAPTION: usize = 2200;
const MAX_TAGS: usize = 30;
const PAGE_OF_POSTS: usize = 24;
/// MAX_THUMB_BYTES: a file's small copy, or a video's cover.
pub const MAX_THUMB_BYTES: usize = 512 << 10;

const POST_KINDS: [&str; 3] = ["image", "reel", "story"];

model! {
    /// PostMedia is one file of a post: an image (JPEG, PNG or WebP) or a video (MP4, MOV or WebM), and a small copy
    /// (a video's cover, a photo's thumbnail) when the app sent one.
    pub struct PostMedia {
        kind: String => "type", "type";
        path: String => "path", "-";
        size: i64 => "size", "size";
        /// A video's seconds, as the app read them.
        length: f64 => "len" o, "length" o;
        thumb: String => "thumb" o, "-";
        thumb_type: String => "thumb_t" o, "-";
        has_thumb: bool => "-", "thumb";
        video: bool => "-", "video";
    }
}

model! {
    /// PostClip is the part of a video a story plays, in seconds.
    pub struct PostClip {
        from: f64 => "from", "from";
        to: f64 => "to", "to";
    }
}

model! {
    /// Post is one photo post, reel or story. Media are its files, in order; a story or reel has one.
    pub struct Post {
        id: String => "_id", "id";
        tenant_id: String => "tid", "tid";
        by: String => "uid", "-";
        by_name: String => "by_n" o, "byName" o;
        kind: String => "kind", "kind";
        media: Vec<PostMedia> => "media", "media";
        caption: String => "cap" o, "caption";
        tags: Vec<String> => "tags" o, "tags";
        at: Time => "at", "at";
        /// Stories: 24 hours after they were posted.
        expires: Option<Time> => "exp" o, "expiresAt" o;
        edited: Option<Time> => "ed_at" o, "editedAt" o;
        /// Views: how many people of other businesses opened it, counted by the story.seen event; its owner alone
        /// sees it.
        views: i64 => "views" o, "views" o;
        /// Likes: how many businesses like it (post_likes, follows.rs); liked is the reader's own, never stored.
        likes: i64 => "likes" o, "likes" o;
        liked: bool => "-", "liked" o;
        /// A story that is a part of a longer video: the seconds of the file it plays, its place among the parts of
        /// one upload (group), counted from 1.
        clip: Option<PostClip> => "clip" o, "clip" o;
        group: String => "grp" o, "group" o;
        part: i64 => "part" o, "part" o;
        parts: i64 => "parts" o, "parts" o;
        /// Reels' ranking (rank::score): the heat of views, watch time and shares, views watched whole, seconds
        /// watched in all, and shares. Never sent.
        hot: f64 => "hot" o, "-";
        whole: i64 => "whole" o, "-";
        watched: f64 => "watch_s" o, "-";
        shares: i64 => "shares" o, "-";
        /// Filled for the reader, never stored.
        mine: bool => "-", "mine" o;
        seen: bool => "-", "seen" o;
        company: String => "-", "company" o;
        verified: bool => "-", "verified" o;
        slug: String => "-", "slug" o;
        logo: String => "-", "logo" o;
        city: String => "-", "city" o;
        /// Reels: how the reader stands with its business.
        following: bool => "-", "following" o;
        follows_me: bool => "-", "followsYou" o;
    }
}

model! {
    /// CompanyCard is what a ring or a profile shows of a business: its handle (slug, the company ID, the AnnexMart
    /// address /m/<slug>) and its verified badge (follows.rs).
    pub struct CompanyCard {
        id: String => "_id", "id";
        name: String => "name", "name";
        slug: String => "slug" o, "slug" o;
        logo: String => "logo_img" o, "logo" o;
        city: String => "city" o, "city" o;
        state: String => "state" o, "state" o;
        verified: bool => "verified" o, "verified" o;
        owner: String => "own" o, "-";
    }
}

model! {
    /// TagCount is one hashtag of a business and how many of its posts carry it.
    pub struct TagCount {
        tag: String => "tag", "tag";
        n: i64 => "n", "n";
    }
}

model! {
    /// PostUpload is one file going up; its bytes are at path under UPLOAD_DIR until it is posted.
    pub struct PostUpload {
        id: String => "_id", "id";
        tenant_id: String => "tid", "-";
        by: String => "uid", "-";
        size: i64 => "size", "size";
        got: i64 => "got", "received";
        path: String => "path", "-";
        at: Time => "at", "-";
    }
}

pub fn is_video(kind: &str) -> bool {
    kind.starts_with("video/")
}

/// shown is the post as reader sees it: whose it is, and its view count only for its owner.
pub fn shown(mut p: Post, reader: &str) -> Post {
    p.mine = p.tenant_id == reader;
    if !p.mine {
        p.views = 0;
    }
    for m in p.media.iter_mut() {
        (m.has_thumb, m.video) = (!m.thumb.is_empty(), is_video(&m.kind));
    }
    p
}

/// Hashtags: letters (with their marks, so हिन्दी and ગુજરાતી tags read whole), digits and underscores.
static HASHTAG_IN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"#([\p{L}\p{M}\p{N}_]+)").expect("hashtag pattern"));
pub static TAG_WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\p{L}\p{M}\p{N}_]{1,50}$").expect("tag pattern"));

/// post_tags are the hashtags of a caption and of the tags typed beside it, lower case, each once, at most MAX_TAGS.
fn post_tags(caption: &str, extra: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |t: &str| {
        let t = t.trim().to_lowercase();
        if TAG_WORD.is_match(&t) && !out.contains(&t) && out.len() < MAX_TAGS {
            out.push(t);
        }
    };
    for m in HASHTAG_IN.captures_iter(caption) {
        add(&m[1]);
    }
    for t in extra.split(|r: char| r == ',' || r == '#' || r.is_whitespace()).filter(|t| !t.is_empty()) {
        add(t);
    }
    out
}

/// PostNetwork is what network finds for a company: the companies in its network, sorted, which of its own customers
/// is which of them (customer record ID → company), and which companies have it as their customer (known_by, sorted).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PostNetwork {
    pub companies: Vec<String>,
    pub parties: BTreeMap<String, String>,
    pub known_by: Vec<String>,
}

impl PostNetwork {
    pub fn has(&self, tid: &str) -> bool {
        self.companies.binary_search_by(|x| x.as_str().cmp(tid)).is_ok()
    }

    /// known says that company tid itself keeps this one as its customer. A company in the network only because this one
    /// keeps it as a customer has agreed to nothing: anybody can save a customer with anybody's username.
    pub fn known(&self, tid: &str) -> bool {
        self.known_by.binary_search_by(|x| x.as_str().cmp(tid)).is_ok()
    }
}

fn network_key(a: &A, tid: &str) -> String {
    format!("annexprime:{}:network:{tid}", a.cfg.database)
}

/// network is a company's network on AnnexOne (see the top of this file), kept in Redis for two minutes: a customer
/// added or changed reaches it by then. It reads other companies' customers and people by design: the businesses
/// that have this one as their customer are in its network.
pub async fn network(a: &A, tid: &str) -> Result<PostNetwork, DbError> {
    #[derive(Deserialize)]
    struct Kept {
        companies: Vec<String>,
        parties: Option<BTreeMap<String, String>>,
        known_by: Option<Vec<String>>,
    }
    let key = network_key(a, tid);
    if let Some(raw) = a.kv.one(Op::Get(key.clone())).await.ok().and_then(|v| v.bytes()) {
        if let Ok(Kept { companies, parties: Some(parties), known_by: Some(known_by) }) = serde_json::from_slice::<Kept>(&raw) {
            return Ok(PostNetwork { companies, parties, known_by });
        }
    }
    let mut n = PostNetwork::default();
    let mut found: HashSet<String> = HashSet::new();
    // Its customers on AnnexOne, as an invoice to them would reach them (aes_target): by username, or by a GSTIN the
    // business confirmed belongs to that company.
    let filter = doc! {"tid": tid, "is_delete": {"$ne": true}, "$or": [{"uname": {"$gt": ""}}, {"aes_ok": {"$gt": ""}}]};
    let parties: Vec<Record> = col(a, "customers").find_as(filter, FindOpts::new().projection(doc! {"uname": 1, "gstin": 1, "aes_ok": 1}).limit(5000)).await?;
    let names: Vec<String> = parties.iter().filter(|p| !p.username.is_empty()).map(|p| p.username.clone()).collect();
    let confirmed: Vec<String> = parties.iter().filter(|p| !p.aes_ok.is_empty() && !p.gstin.is_empty()).map(|p| p.aes_ok.clone()).collect();
    let mut by_name: HashMap<String, String> = HashMap::new();
    if !names.is_empty() {
        let users: Vec<User> = a.db.collection("users").find_as(doc! {"uname": {"$in": names}, "active": true}, FindOpts::new().projection(doc! {"uname": 1, "tid": 1})).await?;
        by_name.extend(users.into_iter().map(|u| (u.username, u.tenant_id)));
    }
    let mut gstin_of: HashMap<String, String> = HashMap::new();
    if !confirmed.is_empty() {
        let companies: Vec<Company> = a.db.collection("companies").find_as(doc! {"_id": {"$in": confirmed}}, FindOpts::new().projection(doc! {"gstin": 1})).await?;
        gstin_of.extend(companies.into_iter().map(|c| (c.id, c.gstin)));
    }
    for p in &parties {
        let mut to = by_name.get(&p.username).cloned().unwrap_or_default();
        if to.is_empty() && !p.aes_ok.is_empty() && !p.gstin.is_empty() && gstin_of.get(&p.aes_ok) == Some(&p.gstin) {
            to = p.aes_ok.clone();
        }
        if !to.is_empty() && to != tid {
            n.parties.insert(p.id.clone(), to.clone());
            found.insert(to);
        }
    }
    // The businesses that have it as their customer: by the username of one of its people, or its GSTIN confirmed.
    let people: Vec<User> = a.db.collection("users").find_as(doc! {"tid": tid, "uname": {"$gt": ""}, "active": true}, FindOpts::new().projection(doc! {"uname": 1})).await?;
    let own: Option<Company> = a.db.collection("companies").find_one_as(doc! {"_id": tid}, FindOpts::new().projection(doc! {"gstin": 1})).await?;
    let mut either: Vec<Bson> = Vec::new();
    if !people.is_empty() {
        let mine: Vec<String> = people.into_iter().map(|u| u.username).collect();
        either.push(Bson::Document(doc! {"uname": {"$in": mine}}));
    }
    let gstin = own.map(|c| c.gstin).unwrap_or_default();
    if !gstin.is_empty() {
        either.push(Bson::Document(doc! {"gstin": gstin, "aes_ok": tid}));
    }
    if !either.is_empty() {
        let sellers = col(a, "customers").distinct("tid", doc! {"$or": either, "is_delete": {"$ne": true}}).await?;
        for s in sellers.iter().filter_map(Bson::as_str) {
            if s != tid && !s.is_empty() {
                found.insert(s.to_string());
                n.known_by.push(s.to_string());
            }
        }
        n.known_by.sort();
    }
    n.companies = found.into_iter().collect();
    n.companies.sort();
    if let Ok(raw) = serde_json::to_vec(&n) {
        let _ = a.kv.one(Op::Set(key, raw, Some(Duration::from_secs(120)))).await;
    }
    Ok(n)
}

/// ROOTS is the companies of the root account (and "user:<id>" of the root user, for firms it owns), kept a minute.
static ROOTS: LazyLock<parking_lot::Mutex<Option<(Instant, HashSet<String>)>>> = LazyLock::new(|| parking_lot::Mutex::new(None));

/// root_tenants: the root account's own companies carry the verified badge always.
async fn root_tenants(a: &A) -> HashSet<String> {
    if let Some((at, ids)) = ROOTS.lock().as_ref() {
        if at.elapsed() < Duration::from_secs(60) {
            return ids.clone();
        }
    }
    let mut ids = HashSet::new();
    let users: Vec<User> = a.db.collection("users").find_as(doc! {"root": true}, FindOpts::new().projection(doc! {"tid": 1, "firms": 1})).await.unwrap_or_default();
    for u in users {
        ids.insert(u.tenant_id.clone());
        ids.insert(format!("user:{}", u.id));
        ids.extend(u.firms.iter().cloned());
    }
    *ROOTS.lock() = Some((Instant::now(), ids.clone()));
    ids
}

/// company_cards reads how businesses show, by ID; one not found is left out.
pub async fn company_cards(a: &A, ids: &[String]) -> Result<HashMap<String, CompanyCard>, DbError> {
    let mut out = HashMap::new();
    if ids.is_empty() {
        return Ok(out);
    }
    let fields = doc! {"name": 1, "slug": 1, "logo_img": 1, "city": 1, "state": 1, "verified": 1, "own": 1};
    let cards: Vec<CompanyCard> = a.db.collection("companies").find_as(doc! {"_id": {"$in": ids.to_vec()}}, FindOpts::new().projection(fields)).await?;
    let roots = root_tenants(a).await;
    for mut c in cards {
        c.verified = c.verified || roots.contains(&c.id) || (!c.owner.is_empty() && roots.contains(&format!("user:{}", c.owner)));
        out.insert(c.id.clone(), c);
    }
    Ok(out)
}

/// card_or is a business's card, or a stand-in when it is gone.
pub fn card_or(cards: &HashMap<String, CompanyCard>, id: &str) -> CompanyCard {
    cards.get(id).cloned().unwrap_or_else(|| CompanyCard { id: id.to_string(), name: "A business".into(), ..Default::default() })
}

/// seen_by is which of these posts the person opened.
pub async fn seen_by(a: &A, uid: &str, ids: &[String]) -> Result<HashSet<String>, DbError> {
    if ids.is_empty() {
        return Ok(HashSet::new());
    }
    let views = a.mart.collection("post_views").find(doc! {"vu": uid, "pid": {"$in": ids.to_vec()}}, FindOpts::new().projection(doc! {"pid": 1})).await?;
    Ok(views.iter().filter_map(|v| v.get_str("pid").ok().map(str::to_string)).collect())
}

pub async fn find_posts(a: &A, filter: Document, opts: FindOpts) -> Result<Vec<Post>, DbError> {
    a.mart.collection("posts").find_as(filter, opts).await
}

/// with_card puts a business's card and more fields in one object.
pub fn with_card(card: &CompanyCard, more: Value) -> Value {
    let mut v = api_json(card);
    if let (Value::Object(m), Value::Object(extra)) = (&mut v, more) {
        m.extend(extra);
    }
    v
}

/// story_rings: the overview's row. The company's own ring comes first (empty when it has no story), then those of
/// its network and the businesses it follows, the ones with stories not yet opened first, latest first. parties says
/// which customer is which company, so the customer list rings the customers whose stories are live.
pub async fn story_rings(a: A, c: Ctx) -> Res {
    let (me, uid) = (c.tenant().to_string(), c.actor().id.clone());
    let x = audience_of(&a, &me).await?;
    let mut tids = vec![me.clone()];
    tids.extend(x.close());
    let filter = doc! {"tid": {"$in": tids}, "kind": "story", "exp": {"$gt": now().bson()}};
    // The newest are read, so a business with very many cannot push out everybody else's; they show oldest first.
    let mut stories = find_posts(&a, filter, FindOpts::new().sort(doc! {"at": -1, "part": -1}).limit(3000)).await?;
    stories.reverse();
    let (mut ids, mut owners) = (Vec::with_capacity(stories.len()), vec![me.clone()]);
    for s in &stories {
        ids.push(s.id.clone());
        if !owners.contains(&s.tenant_id) {
            owners.push(s.tenant_id.clone());
        }
    }
    let seen = seen_by(&a, &uid, &ids).await?;
    let cards = company_cards(&a, &owners).await?;
    struct Ring {
        card: CompanyCard,
        mine: bool,
        seen: bool,
        latest: Time,
        stories: Vec<Post>,
    }
    let mut rings: HashMap<String, Ring> = owners.iter().map(|id| (id.clone(), Ring { card: card_or(&cards, id), mine: *id == me, seen: true, latest: Time::default(), stories: Vec::new() })).collect();
    for s in stories {
        let Some(r) = rings.get_mut(&s.tenant_id) else { continue };
        let mut s = shown(s, &me);
        s.seen = s.mine || seen.contains(&s.id);
        r.seen = r.seen && s.seen;
        r.latest = s.at;
        r.stories.push(s);
    }
    let ring = |r: &Ring| with_card(&r.card, json!({"mine": r.mine, "seen": r.seen, "latest": api_json(&r.latest), "stories": api_json(&r.stories)}));
    let own = rings.remove(&me);
    let mut others: Vec<Ring> = rings.into_values().filter(|r| !r.stories.is_empty()).collect();
    others.sort_by(|x, y| x.seen.cmp(&y.seen).then(y.latest.ms().cmp(&x.latest.ms())));
    let mut out: Vec<Value> = own.iter().map(ring).collect();
    out.extend(others.iter().map(ring));
    ok(200, "Stories", &json!({"rings": out, "parties": x.network.parties}))
}

/// post_profile is a business's profile: who it is, its counts, live stories, top hashtags and a page of its posts
/// and reels, newest first (?kind=image|reel, ?tag=, ?before=<the last one's time>). :tid is "me" for one's own.
pub async fn post_profile(a: A, c: Ctx) -> Res {
    let me = c.tenant().to_string();
    let tid = match c.param("tid") {
        "me" => me.clone(),
        t => t.to_string(),
    };
    if uuid::Uuid::parse_str(&tid).is_err() {
        return Err(fail(404, "Profile not found"));
    }
    let x = audience_of(&a, &me).await?;
    let cards = company_cards(&a, std::slice::from_ref(&tid)).await?;
    let Some(card) = cards.get(&tid) else { return Err(fail(404, "Profile not found")) };
    let settings = profile_settings(&a, &tid).await?;
    let (followers, following) = follow_counts(&a, &tid).await?;
    let role = c.actor().role.as_str();
    let mut head = serde_json::Map::new();
    head.insert("company".into(), api_json(card));
    head.insert("mine".into(), json!(tid == me));
    head.insert("canPost".into(), json!(tid == me && can_write(role, "posts")));
    head.insert("canFollow".into(), json!(can_write(role, "posts")));
    head.insert("private".into(), json!(settings.private));
    head.insert("bio".into(), json!(settings.bio));
    head.insert("link".into(), json!(settings.link));
    head.insert("followers".into(), json!(followers));
    head.insert("following".into(), json!(following));
    head.insert("relation".into(), json!(x.relation(&tid)));
    head.insert("blocked".into(), json!(super::follows::has(&x.blocking, &tid)));
    if super::follows::has(&x.blocked_by, &tid) {
        return Err(fail(404, "Profile not found"));
    }
    let posts = a.mart.collection("posts");
    // A private profile the reader may not see shows who it is and its counts, as Instagram does: following it asks
    // for a follow back, which opens it.
    if !x.sees(&tid) {
        head.insert("locked".into(), json!(true));
        for (k, name) in [("image", "posts"), ("reel", "reels")] {
            head.insert(name.into(), json!(posts.count(doc! {"tid": &tid, "kind": k}).await?));
        }
        for k in ["stories", "items", "tags"] {
            head.insert(k.into(), json!([]));
        }
        head.insert("next".into(), json!(""));
        return ok(200, &card.name, &head);
    }
    let mut filter = doc! {"tid": &tid, "kind": {"$in": ["image", "reel"]}};
    let k = c.query("kind");
    if k == "image" || k == "reel" {
        filter.insert("kind", k);
    }
    let tag = c.query("tag");
    let tag = tag.strip_prefix('#').unwrap_or(tag).to_lowercase();
    if !tag.is_empty() {
        if !TAG_WORD.is_match(&tag) {
            return Err(fail(400, "A hashtag is letters, digits and underscores"));
        }
        filter.insert("tags", tag);
    }
    if let Some(before) = parse_time(c.query("before")) {
        filter.insert("at", doc! {"$lt": before.bson()});
    }
    let mut items = find_posts(&a, filter, FindOpts::new().sort(doc! {"at": -1, "_id": -1}).limit(PAGE_OF_POSTS as i64 + 1)).await?;
    let mut next = String::new();
    if items.len() > PAGE_OF_POSTS {
        items.truncate(PAGE_OF_POSTS);
        next = items.last().map(|p| p.at.rfc3339()).unwrap_or_default();
    }
    let mut items: Vec<Post> = items.into_iter().map(|p| shown(p, &me)).collect();
    mark_liked(&a, &me, &mut items).await?;
    let stories = find_posts(&a, doc! {"tid": &tid, "kind": "story", "exp": {"$gt": now().bson()}}, FindOpts::new().sort(doc! {"at": 1, "part": 1})).await?;
    let ids: Vec<String> = stories.iter().map(|s| s.id.clone()).collect();
    let seen = seen_by(&a, &c.actor().id, &ids).await?;
    let stories: Vec<Post> = stories
        .into_iter()
        .map(|s| {
            let mut s = shown(s, &me);
            s.seen = s.mine || seen.contains(&s.id);
            s
        })
        .collect();
    let images = posts.count(doc! {"tid": &tid, "kind": "image"}).await?;
    let reels = posts.count(doc! {"tid": &tid, "kind": "reel"}).await?;
    let tags: Vec<TagCount> = a.mart.collection("post_tags").find_as(doc! {"tid": &tid}, FindOpts::new().sort(doc! {"n": -1, "tag": 1}).limit(15)).await?;
    // The products the business shows on its profile, counted: another company's own records, read by design.
    let products = col(&a, "products").count(doc! {"tid": &tid, "on_prof": true, "is_delete": {"$ne": true}}).await?;
    head.insert("posts".into(), json!(images));
    head.insert("reels".into(), json!(reels));
    head.insert("stories".into(), api_json(&stories));
    head.insert("items".into(), api_json(&items));
    head.insert("next".into(), json!(next));
    head.insert("tags".into(), api_json(&tags));
    head.insert("products".into(), json!(products));
    ok(200, &card.name, &head)
}

/// tag_posts: the posts and reels with a hashtag that the company may see (its own, its network's, the businesses
/// it follows and every public profile's), newest first.
pub async fn tag_posts(a: A, c: Ctx) -> Res {
    let me = c.tenant().to_string();
    let tag = c.param("tag");
    let tag = tag.strip_prefix('#').unwrap_or(tag).to_lowercase();
    if !TAG_WORD.is_match(&tag) {
        return Err(fail(400, "A hashtag is letters, digits and underscores"));
    }
    let x = audience_of(&a, &me).await?;
    // The whole visible filter joins the hashtag's: blocked businesses stay out as well.
    let mut filter = doc! {"tags": &tag, "kind": {"$in": ["image", "reel"]}};
    filter.extend(x.visible_filter());
    if let Some(before) = parse_time(c.query("before")) {
        filter.insert("at", doc! {"$lt": before.bson()});
    }
    let mut items = find_posts(&a, filter, FindOpts::new().sort(doc! {"at": -1, "_id": -1}).limit(PAGE_OF_POSTS as i64 + 1)).await?;
    let mut next = String::new();
    if items.len() > PAGE_OF_POSTS {
        items.truncate(PAGE_OF_POSTS);
        next = items.last().map(|p| p.at.rfc3339()).unwrap_or_default();
    }
    let mut owners: Vec<String> = Vec::new();
    for p in &items {
        if !owners.contains(&p.tenant_id) {
            owners.push(p.tenant_id.clone());
        }
    }
    let cards = company_cards(&a, &owners).await?;
    let mut items: Vec<Post> = items
        .into_iter()
        .map(|p| {
            let mut p = shown(p, &me);
            if let Some(card) = cards.get(&p.tenant_id) {
                (p.company, p.logo, p.verified) = (card.name.clone(), card.logo.clone(), card.verified);
            }
            p
        })
        .collect();
    let _ = mark_liked(&a, &me, &mut items).await;
    ok(200, &format!("#{tag}"), &json!({"tag": tag, "items": api_json(&items), "next": next}))
}

/// sniff_media names an upload's type by its first bytes: an image of sniff_image, or a video. HEIC and AVIF photos
/// share the MP4 box format, so their brands are not videos.
pub fn sniff_media(head: &[u8]) -> (&'static str, &'static str) {
    if let Some(found) = sniff_image(head) {
        return found;
    }
    if head.len() >= 12 && &head[4..8] == b"ftyp" {
        return match &head[8..12] {
            b"heic" | b"heix" | b"hevc" | b"mif1" | b"msf1" | b"avif" | b"avis" => ("", ""),
            b"qt  " => ("video/quicktime", ".mov"),
            _ => ("video/mp4", ".mp4"),
        };
    }
    if head.len() >= 4 && head[..4] == [0x1A, 0x45, 0xDF, 0xA3] {
        return ("video/webm", ".webm");
    }
    ("", "")
}

/// media_problem says what is wrong with a file of this kind and size for a post, or "".
fn media_problem(kind: &str, size: i64, video_ok: bool, image_ok: bool) -> &'static str {
    let video = is_video(kind);
    if kind.is_empty() {
        "Upload photos (JPEG, PNG or WebP) or videos (MP4, MOV or WebM)"
    } else if video && !video_ok {
        "This kind of post takes photos only"
    } else if !video && !image_ok {
        "A reel is a video"
    } else if video && size > MAX_VIDEO_BYTES {
        "A video can be up to 2 GB"
    } else if !video && size > MAX_PHOTO_BYTES {
        "A photo must be under 20 MB"
    } else {
        ""
    }
}

/// store_media checks one uploaded file and writes it under the company's folder; the text says what is wrong.
pub async fn store_media(a: &A, f: &FormFile, rel: &(dyn Fn(&str) -> String + Sync), video_ok: bool, image_ok: bool) -> std::io::Result<(PostMedia, &'static str)> {
    let mut m = PostMedia::default();
    if f.data.is_empty() {
        return Ok((m, "A file is empty"));
    }
    let (kind, ext) = sniff_media(&f.data[..f.data.len().min(512)]);
    let problem = media_problem(kind, f.data.len() as i64, video_ok, image_ok);
    if !problem.is_empty() {
        return Ok((m, problem));
    }
    (m.kind, m.size, m.path) = (kind.to_string(), f.data.len() as i64, rel(ext));
    write_file(&upload_path(a, &m.path), &f.data).await?;
    Ok((m, ""))
}

/// remove_files takes a post's files off the disk, when it could not be saved.
fn remove_files(a: &A, media: &[PostMedia]) {
    for m in media {
        let _ = std::fs::remove_file(upload_path(a, &m.path));
        if !m.thumb.is_empty() {
            let _ = std::fs::remove_file(upload_path(a, &m.thumb));
        }
    }
}

fn post_word(kind: &str) -> &'static str {
    match kind {
        "image" => "post",
        "reel" => "reel",
        _ => "story",
    }
}

/// create_post publishes a post, reel or story from a form: kind, caption, tags (typed beside the caption), the files
/// in order (upload: the IDs of uploads in parts; or file: the files themselves, for small ones), seconds (each
/// video's length as the app read it, in the same order) and thumb (each file's small copy or a video's cover;
/// optional). A post takes up to ten photos; a reel one video of any length; a story up to ten photos and videos,
/// each its own story, and a video longer than a minute split into one-minute parts.
pub async fn create_post(a: A, c: Ctx) -> Res {
    require_write(&c, "posts")?;
    let form = c.form().await;
    let kind = form.value("kind").to_string();
    if !POST_KINDS.contains(&kind.as_str()) {
        return Err(fail(400, "Post a photo, a reel or a story"));
    }
    if c.content_type() != "multipart/form-data" {
        return Err(fail(400, "Send the post as a form with its files"));
    }
    let named = |k: &str| form.files.iter().filter(|(n, _)| n == k).map(|(_, f)| f).collect::<Vec<&FormFile>>();
    let (files, thumbs) = (named("file"), named("thumb"));
    let values = |k: &str| form.fields.iter().filter(|(n, _)| n == k).map(|(_, v)| v.as_str()).collect::<Vec<&str>>();
    let (uploads, seconds) = (values("upload"), values("seconds"));
    let count = files.len() + uploads.len();
    let most = match kind.as_str() {
        "image" => MAX_POST_IMAGES,
        "reel" => 1,
        _ => MAX_STORY_FILES,
    };
    if count == 0 || count > most || (!files.is_empty() && !uploads.is_empty()) {
        let words = match kind.as_str() {
            "image" => "Add 1 to 10 photos",
            "reel" => "Add one video",
            _ => "Add 1 to 10 photos or videos",
        };
        return Err(fail(400, words));
    }
    let caption = form.value("caption").trim().to_string();
    if caption.chars().count() > MAX_CAPTION {
        return Err(fail(400, "A caption is at most 2,200 characters"));
    }
    let (u, t) = (c.actor().clone(), now());
    let tags = post_tags(&caption, form.value("tags"));
    let mut p = Post { id: new_id(), tenant_id: c.tenant().to_string(), by: u.id.clone(), by_name: u.name.clone(), kind: kind.clone(), caption: caption.clone(), tags: tags.clone(), at: t, ..Default::default() };
    let (video_ok, image_ok) = (kind != "image", kind != "reel");
    for i in 0..count {
        let name = format!("{}-{i}", p.id);
        let rel = |ext: &str| upload_rel(&p.tenant_id, "posts", &name, ext, t.chrono());
        let res = if uploads.is_empty() { store_media(&a, files[i], &rel, video_ok, image_ok).await } else { take_upload(&a, &c, uploads[i], &rel, video_ok, image_ok).await };
        let mut m = match res {
            Ok((m, "")) => m,
            other => {
                remove_files(&a, &p.media);
                for id in &uploads[(i + 1).min(uploads.len())..] {
                    if let Ok(Some(rest)) = a.files.collection("post_uploads").find_one_as::<PostUpload>(doc! {"_id": *id, "tid": &p.tenant_id}, FindOpts::new()).await {
                        drop_upload(&a, &rest).await;
                    }
                }
                return match other {
                    Ok((_, problem)) => Err(fail(400, problem)),
                    Err(e) => {
                        tracing::error!("storing a post's file failed: {e}");
                        Err(fail(500, "The post could not be stored"))
                    }
                };
            }
        };
        if let Some(s) = seconds.get(i).filter(|_| is_video(&m.kind)).and_then(|s| s.parse::<f64>().ok()) {
            if s > 0.0 && s < 24.0 * 3600.0 {
                m.length = s;
            }
        }
        if let Some(thumb) = thumbs.get(i).filter(|f| f.data.len() <= MAX_THUMB_BYTES) {
            let small_rel = |ext: &str| upload_rel(&p.tenant_id, "posts", &format!("{name}.thumb"), ext, t.chrono());
            if let Ok((small, "")) = store_media(&a, thumb, &small_rel, false, true).await {
                (m.thumb, m.thumb_type) = (small.path, small.kind);
            }
        }
        p.media.push(m);
    }
    // A story is one post a file, a long video's parts each their own, in order a millisecond apart.
    let mut posts = vec![p.clone()];
    if kind == "story" {
        posts.clear();
        let end = t.add_ms(STORY_LIFE_MS);
        for m in &p.media {
            let mut parts = vec![[0.0, 0.0]];
            if is_video(&m.kind) && m.length > STORY_PART + 0.5 {
                parts = rank::story_parts(m.length, STORY_PART, MAX_STORY_PARTS);
            }
            for (j, part) in parts.iter().enumerate() {
                if posts.len() >= MAX_STORY_PARTS {
                    break;
                }
                let mut s = Post {
                    id: new_id(),
                    tenant_id: p.tenant_id.clone(),
                    by: u.id.clone(),
                    by_name: u.name.clone(),
                    kind: kind.clone(),
                    caption: caption.clone(),
                    tags: tags.clone(),
                    media: vec![m.clone()],
                    at: t.add_ms(posts.len() as i64),
                    expires: Some(end),
                    group: p.id.clone(),
                    ..Default::default()
                };
                if parts.len() > 1 {
                    (s.clip, s.part, s.parts) = (Some(PostClip { from: part[0], to: part[1] }), j as i64 + 1, parts.len() as i64);
                }
                posts.push(s);
            }
        }
    }
    let what = post_word(&kind);
    let (ar, cr, pr, all) = (&a, &c, &p, &posts);
    let saved = audit::tx(&a, || async move {
        ar.mart.collection("posts").insert_many(all.iter().map(to_doc).collect(), true).await?;
        let detail = format!("{what} · {} file(s){}", pr.media.len(), tag_line(&pr.tags));
        audit::change(ar, cr, &format!("published {what}"), "posts", &pr.id, &detail, None, Some(&audit::snap(&all[0]))).await
    })
    .await;
    if let Err(e) = saved {
        remove_files(&a, &p.media);
        return Err(db_error(&e));
    }
    let message = match kind.as_str() {
        _ if posts.len() > 1 => format!("Added to your story as {} parts for 24 hours", posts.len()),
        "image" => "Posted".to_string(),
        "reel" => "Reel posted".to_string(),
        _ => "Added to your story for 24 hours".to_string(),
    };
    let first = posts.swap_remove(0);
    emit(&a, Event { kind: "post.published".into(), tid: p.tenant_id.clone(), uid: u.id.clone(), id: first.id.clone(), what: kind.clone(), tags: p.tags.clone(), ..Default::default() });
    ok(201, &message, &shown(first, &p.tenant_id))
}

fn tag_line(tags: &[String]) -> String {
    if tags.is_empty() {
        return String::new();
    }
    format!(" · #{}", tags.join(" #"))
}

/// own_post reads a post of the signed-in company, for its changes; another company's is not found.
async fn own_post(a: &A, c: &Ctx) -> Result<Post, Response> {
    match a.mart.collection("posts").find_one_as::<Post>(doc! {"_id": c.param("id"), "tid": c.tenant()}, FindOpts::new()).await {
        Ok(Some(p)) => Ok(p),
        Ok(None) => Err(fail(404, "Post not found")),
        Err(e) => Err(db_error(&e)),
    }
}

/// edit_post changes a post's caption and hashtags.
pub async fn edit_post(a: A, c: Ctx) -> Res {
    require_write(&c, "posts")?;
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct In {
        caption: String,
        tags: String,
    }
    let mut i: In = c.bind("Invalid caption")?;
    i.caption = i.caption.trim().to_string();
    if i.caption.chars().count() > MAX_CAPTION {
        return Err(fail(400, "A caption is at most 2,200 characters"));
    }
    let mut p = own_post(&a, &c).await?;
    let before = json!({"caption": p.caption, "tags": p.tags});
    let edited = now();
    (p.tags, p.edited) = (post_tags(&i.caption, &i.tags), Some(edited));
    p.caption = i.caption;
    let after = json!({"caption": p.caption, "tags": p.tags});
    let (ar, cr, pr, bf, af) = (&a, &c, &p, &before, &after);
    audit::tx(&a, || async move {
        let set = doc! {"$set": {"cap": &pr.caption, "tags": pr.tags.clone(), "ed_at": edited.bson()}};
        ar.mart.collection("posts").update_one(doc! {"_id": &pr.id, "tid": &pr.tenant_id}, set).await?;
        audit::change(ar, cr, "edited post", "posts", &pr.id, &format!("Caption{}", tag_line(&pr.tags)), Some(bf), Some(af)).await
    })
    .await
    .map_err(|e| db_error(&e))?;
    if *af != *bf {
        emit(&a, Event { kind: "post.published".into(), tid: p.tenant_id.clone(), uid: c.actor().id.clone(), id: p.id.clone(), what: p.kind.clone(), tags: p.tags.clone(), ..Default::default() });
    }
    let tid = p.tenant_id.clone();
    ok(200, "Caption saved", &shown(p, &tid))
}

/// remove_post deletes a post with its files and views. Likes on it are other businesses', removed with it by design.
pub async fn remove_post(a: &A, p: &Post) -> Result<(), DbError> {
    let mart = &a.mart;
    mart.collection("posts").delete_one(doc! {"_id": &p.id, "tid": &p.tenant_id}).await?;
    mart.collection("post_views").delete_many(doc! {"tid": &p.tenant_id, "pid": &p.id}).await?;
    mart.collection("post_likes").delete_many(doc! {"pid": &p.id}).await?;
    for m in &p.media {
        // A long story video's parts share its file: the last part removed takes it.
        if mart.collection("posts").count(doc! {"tid": &p.tenant_id, "media.path": &m.path}).await? > 0 {
            continue;
        }
        for f in [&m.path, &m.thumb] {
            if !f.is_empty() && valid_upload(&p.tenant_id, f) {
                if let Err(e) = std::fs::remove_file(upload_path(a, f)) {
                    if e.kind() != std::io::ErrorKind::NotFound {
                        tracing::warn!("posts: removing {f} failed: {e}");
                    }
                }
            }
        }
    }
    Ok(())
}

pub async fn delete_post(a: A, c: Ctx) -> Res {
    require_write(&c, "posts")?;
    let p = own_post(&a, &c).await?;
    let (ar, cr, pr) = (&a, &c, &p);
    audit::tx(&a, || async move {
        remove_post(ar, pr).await?;
        let detail = format!("{}{}", pr.kind, tag_line(&pr.tags));
        audit::change(ar, cr, &format!("deleted {}", post_word(&pr.kind)), "posts", &pr.id, &detail, Some(&audit::snap(pr)), None).await
    })
    .await
    .map_err(|e| db_error(&e))?;
    emit(&a, Event { kind: "post.deleted".into(), tid: p.tenant_id.clone(), uid: c.actor().id.clone(), id: p.id.clone(), what: p.kind.clone(), ..Default::default() });
    done(200, "Deleted")
}

/// visible_post reads a post the signed-in company may see; any other is not found.
pub async fn visible_post(a: &A, c: &Ctx) -> Result<Post, Response> {
    let gone = || fail(404, "Post not found");
    let p = match a.mart.collection("posts").find_one_as::<Post>(doc! {"_id": c.param("id")}, FindOpts::new()).await {
        Ok(Some(p)) => p,
        Ok(None) => return Err(gone()),
        Err(e) => return Err(db_error(&e)),
    };
    if !can_see(a, c.tenant(), &p.tenant_id).await.map_err(|e| db_error(&e))? {
        return Err(gone());
    }
    // A story past its 24 hours is gone for everyone, though the clean-up may not have removed it yet.
    if p.expires.is_some_and(|e| now().ms() > e.ms()) {
        return Err(gone());
    }
    Ok(p)
}

/// post_media streams one file of a post (?size=thumb: its small copy, when it has one), with ranges, so a video
/// starts playing before it has all arrived.
pub async fn post_media(a: A, c: Ctx) -> Res {
    let p = visible_post(&a, &c).await?;
    let Some(m) = c.param("n").parse::<usize>().ok().and_then(|i| p.media.get(i)) else { return Err(fail(404, "Not found")) };
    let (mut file, mut kind) = (&m.path, &m.kind);
    if c.query("size") == "thumb" && !m.thumb.is_empty() {
        (file, kind) = (&m.thumb, &m.thumb_type);
    }
    if !valid_upload(&p.tenant_id, file) {
        return Err(fail(404, "Not found"));
    }
    let headers = [(header::CACHE_CONTROL, "private, max-age=86400".to_string())];
    serve_content(&c, &upload_path(&a, file), kind, Some(p.at), &headers).await.map_err(|_| fail(404, "The file is missing from storage"))
}

/// see_post counts a post or story as opened by this person (once each), unless it is their own company's.
pub async fn see_post(a: A, c: Ctx) -> Res {
    let p = visible_post(&a, &c).await?;
    if p.tenant_id != c.tenant() {
        emit(&a, Event { kind: "story.seen".into(), tid: p.tenant_id, id: p.id, what: p.kind, viewer_tid: c.tenant().to_string(), viewer_uid: c.actor().id.clone(), ..Default::default() });
    }
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// post_views lists who of other businesses opened one of the company's posts, latest first.
pub async fn post_views(a: A, c: Ctx) -> Res {
    let p = own_post(&a, &c).await?;
    let views = a.mart.collection("post_views").find(doc! {"tid": &p.tenant_id, "pid": &p.id}, FindOpts::new().sort(doc! {"at": -1}).limit(500)).await?;
    let field = |d: &Document, k: &str| d.get_str(k).unwrap_or_default().to_string();
    let companies: Vec<String> = views.iter().map(|v| field(v, "vt")).collect();
    let people: Vec<String> = views.iter().map(|v| field(v, "vu")).collect();
    let cards = company_cards(&a, &companies).await?;
    let mut names: HashMap<String, String> = HashMap::new();
    if !people.is_empty() {
        let users: Vec<User> = a.db.collection("users").find_as(doc! {"_id": {"$in": people}}, FindOpts::new().projection(doc! {"name": 1})).await?;
        names.extend(users.into_iter().map(|u| (u.id, u.name)));
    }
    let out: Vec<Value> = views
        .iter()
        .map(|v| {
            let (tid, uid) = (field(v, "vt"), field(v, "vu"));
            let card = cards.get(&tid);
            let at = v.get_datetime("at").map(|t| Time::from_ms(t.timestamp_millis())).unwrap_or_default();
            let mut row = json!({
                "name": names.get(&uid).filter(|n| !n.is_empty()).cloned().unwrap_or_else(|| "Someone".into()),
                "company": card.map(|c| c.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| "A business".into()),
                "at": api_json(&at),
            });
            if let Some(logo) = card.map(|c| c.logo.clone()).filter(|l| !l.is_empty()) {
                row["logo"] = json!(logo);
            }
            row
        })
        .collect();
    ok(200, &format!("Seen by {}", out.len()), &out)
}

/// post_changed handles post.published and post.deleted (events.rs): the company's hashtag counts are counted again,
/// and the open pages of every business in its network hear of it, so their story rings and feeds load it.
pub async fn post_changed(a: &A, e: &Event) -> anyhow::Result<()> {
    let rows = a.mart.collection("posts").find(doc! {"tid": &e.tid}, FindOpts::new().projection(doc! {"tags": 1})).await?;
    let mut n: HashMap<String, i64> = HashMap::new();
    for r in &rows {
        for t in r.get_array("tags").map(|v| v.as_slice()).unwrap_or_default().iter().filter_map(Bson::as_str) {
            *n.entry(t.to_string()).or_insert(0) += 1;
        }
    }
    let mut counts: Vec<(String, i64)> = n.into_iter().collect();
    counts.sort_by(|x, y| y.1.cmp(&x.1).then_with(|| x.0.cmp(&y.0)));
    counts.truncate(100);
    let (ar, tid, cr) = (a, &e.tid, &counts);
    audit::tx(a, || async move {
        ar.mart.collection("post_tags").delete_many(doc! {"tid": tid}).await?;
        if cr.is_empty() {
            return Ok::<(), DbError>(());
        }
        let docs = cr.iter().map(|(tag, n)| doc! {"_id": format!("{tid}/{tag}"), "tid": tid, "tag": tag, "n": *n}).collect();
        ar.mart.collection("post_tags").insert_many(docs, true).await?;
        Ok::<(), DbError>(())
    })
    .await?;
    let net = network(a, &e.tid).await?;
    for tid in net.companies.iter().chain(std::iter::once(&e.tid)) {
        live::changed(a, tid, "posts", "");
    }
    Ok(())
}

/// story_seen handles story.seen: the view is kept once a person a post, and its owner's count goes up by it.
pub async fn story_seen(a: &A, e: &Event) -> anyhow::Result<()> {
    let set = doc! {"$setOnInsert": {"pid": &e.id, "tid": &e.tid, "vt": &e.viewer_tid, "vu": &e.viewer_uid, "at": e.at.bson()}};
    let res = a.mart.collection("post_views").upsert_one(doc! {"_id": format!("{}/{}", e.id, e.viewer_uid)}, set).await?;
    if res.upserted == 0 {
        return Ok(());
    }
    a.mart.collection("posts").update_one(doc! {"_id": &e.id, "tid": &e.tid}, doc! {"$inc": {"views": 1}}).await?;
    Ok(())
}

/// auto_expire_stories removes stories past their 24 hours, with their files and views, and uploads never posted,
/// every ten minutes.
pub fn auto_expire_stories(a: &A) {
    let a = a.clone();
    tokio::spawn(async move {
        tokio::select! {
            _ = a.quit.cancelled() => return,
            _ = tokio::time::sleep(Duration::from_secs(60)) => {}
        }
        loop {
            let _ = tokio::time::timeout(Duration::from_secs(300), expire_stories(&a)).await;
            let _ = tokio::time::timeout(Duration::from_secs(120), expire_uploads(&a)).await;
            tokio::select! {
                _ = a.quit.cancelled() => return,
                _ = tokio::time::sleep(Duration::from_secs(600)) => {}
            }
        }
    });
}

async fn expire_stories(a: &A) {
    let stories = match find_posts(a, doc! {"kind": "story", "exp": {"$lte": now().bson()}}, FindOpts::new().limit(1000)).await {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!("story clean-up: {e}");
            return;
        }
    };
    let mut done: HashSet<String> = HashSet::new();
    for s in stories {
        if let Err(e) = remove_post(a, &s).await {
            tracing::warn!("story clean-up of {}: {e}", s.id);
            continue;
        }
        if done.insert(s.tenant_id.clone()) {
            emit(a, Event { kind: "post.deleted".into(), tid: s.tenant_id, id: s.id, what: "story".into(), ..Default::default() });
        }
    }
}

// ----- uploads in parts -----
//
// Uploads in parts, for posts' videos and photos of any length up to MAX_VIDEO_BYTES: a request through Cloudflare
// carries at most 100 MB, and a dropped connection should cost one part, not the whole video. The app opens an upload
// with the file's size, sends it in parts of UPLOAD_CHUNK in order (a part sent again is taken once), then names the
// upload when it posts (create_post). An upload not posted within UPLOAD_LIFE is removed.

const UPLOAD_CHUNK: i64 = 8 << 20;
const UPLOAD_LIFE_MS: i64 = 24 * 3600 * 1000;
/// MAX_OPEN_UPLOADS: a company's uploads not yet posted.
const MAX_OPEN_UPLOADS: i64 = 30;

/// start_upload: POST /posts/uploads {size}.
pub async fn start_upload(a: A, c: Ctx) -> Res {
    require_write(&c, "posts")?;
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct In {
        size: i64,
    }
    let Some(i) = c.json::<In>().ok().filter(|i| i.size >= 1) else { return Err(fail(400, "Send the file's size")) };
    if i.size > MAX_VIDEO_BYTES {
        return Err(fail(400, "A file can be up to 2 GB"));
    }
    let tid = c.tenant().to_string();
    let uploads = a.files.collection("post_uploads");
    if uploads.count(doc! {"tid": &tid}).await? >= MAX_OPEN_UPLOADS {
        return Err(fail(429, "Too many uploads are open; post or cancel some first"));
    }
    super::files::room_for(&a, &tid, i.size).await?;
    let id = new_id();
    let u = PostUpload { path: format!("{tid}/tmp/{id}.part"), id, tenant_id: tid, by: c.actor().id.clone(), size: i.size, got: 0, at: now() };
    let path = upload_path(&a, &u.path);
    let made = async {
        if let Some(dir) = path.parent() {
            let mut make = tokio::fs::DirBuilder::new();
            make.recursive(true);
            #[cfg(unix)]
            make.mode(0o750);
            make.create(dir).await?;
        }
        let mut open = tokio::fs::OpenOptions::new();
        open.write(true).create_new(true);
        #[cfg(unix)]
        open.mode(0o640);
        open.open(&path).await.map(|_| ())
    }
    .await;
    if let Err(e) = made {
        tracing::error!("uploads: {e}");
        return Err(fail(500, "The upload could not start"));
    }
    if let Err(e) = uploads.insert_one(to_doc(&u)).await {
        let _ = std::fs::remove_file(&path);
        return Err(db_error(&e));
    }
    ok(201, "Upload started", &json!({"id": u.id, "chunk": UPLOAD_CHUNK}))
}

async fn own_upload(a: &A, c: &Ctx, id: &str) -> Result<PostUpload, Response> {
    match a.files.collection("post_uploads").find_one_as::<PostUpload>(doc! {"_id": id, "tid": c.tenant()}, FindOpts::new()).await {
        Ok(Some(u)) => Ok(u),
        Ok(None) => Err(fail(404, "This upload has ended; send the file again")),
        Err(e) => Err(db_error(&e)),
    }
}

/// put_chunk: PUT /posts/uploads/:id?offset=, one part, the request's body, written to the file as it streams in. A
/// part already received answers with what was received, so a retry after a lost answer goes on from there.
pub async fn put_chunk(a: A, mut c: Ctx) -> Res {
    use http_body_util::BodyExt;
    use tokio::io::{AsyncSeekExt, AsyncWriteExt};
    require_write(&c, "posts")?;
    let u = own_upload(&a, &c, c.param("id")).await?;
    let Some(offset) = c.query("offset").parse::<i64>().ok().filter(|o| (0..=u.size).contains(o)) else { return Err(fail(400, "Invalid offset")) };
    if offset != u.got {
        return super::web::reply(409, &json!({"error": "Send the part from the byte received", "received": u.got}));
    }
    let want = UPLOAD_CHUNK.min(u.size - offset);
    let Ok(mut f) = tokio::fs::OpenOptions::new().write(true).open(upload_path(&a, &u.path)).await else {
        return Err(fail(404, "This upload has ended; send the file again"));
    };
    if f.seek(std::io::SeekFrom::Start(offset as u64)).await.is_err() {
        return Err(fail(500, "The part could not be stored"));
    }
    let mut body = c.stream.get_mut().take().unwrap_or_else(|| axum::body::Body::from(c.body.clone()));
    let mut n: i64 = 0;
    while n < want {
        let frame = match body.frame().await {
            None => break,
            Some(Ok(frame)) => frame,
            Some(Err(_)) => return Err(fail(400, "The part arrived incomplete; send it again")),
        };
        let Ok(data) = frame.into_data() else { continue };
        let take = data.len().min((want - n) as usize);
        if f.write_all(&data[..take]).await.is_err() {
            return Err(fail(400, "The part arrived incomplete; send it again"));
        }
        n += take as i64;
    }
    if f.flush().await.is_err() {
        return Err(fail(500, "The part could not be stored"));
    }
    if n != want {
        return Err(fail(400, format!("Send each part whole: {want} bytes from this offset")));
    }
    let uploads = a.files.collection("post_uploads");
    let res = uploads.update_one(doc! {"_id": &u.id, "got": offset}, doc! {"$set": {"got": offset + n}}).await?;
    let mut got = offset + n;
    if res.matched == 0 {
        got = uploads.find_one_as::<PostUpload>(doc! {"_id": &u.id}, FindOpts::new()).await.ok().flatten().map(|x| x.got).unwrap_or(0);
    }
    ok(200, "Received", &json!({"received": got, "size": u.size}))
}

/// cancel_upload: DELETE /posts/uploads/:id.
pub async fn cancel_upload(a: A, c: Ctx) -> Res {
    let u = own_upload(&a, &c, c.param("id")).await?;
    drop_upload(&a, &u).await;
    done(200, "Cancelled")
}

async fn drop_upload(a: &A, u: &PostUpload) {
    if valid_upload(&u.tenant_id, &u.path) {
        let _ = std::fs::remove_file(upload_path(a, &u.path));
    }
    let _ = a.files.collection("post_uploads").delete_one(doc! {"_id": &u.id}).await;
}

/// take_upload checks a finished upload of the signed-in company as store_media checks a file, and moves it to its
/// place as a post's file; the upload is gone after, whether it was taken or not.
async fn take_upload(a: &A, c: &Ctx, id: &str, rel: &(dyn Fn(&str) -> String + Sync), video_ok: bool, image_ok: bool) -> std::io::Result<(PostMedia, &'static str)> {
    use tokio::io::AsyncReadExt;
    let mut m = PostMedia::default();
    let Ok(Some(u)) = a.files.collection("post_uploads").find_one_as::<PostUpload>(doc! {"_id": id, "tid": c.tenant()}, FindOpts::new()).await else {
        return Ok((m, "An upload has ended; send the file again"));
    };
    let res = async {
        if u.got != u.size {
            return Ok((m, "A file has not finished going up; send it again"));
        }
        let from = upload_path(a, &u.path);
        let mut head = Vec::with_capacity(512);
        tokio::fs::File::open(&from).await?.take(512).read_to_end(&mut head).await?;
        let (kind, ext) = sniff_media(&head);
        let problem = media_problem(kind, u.size, video_ok, image_ok);
        if !problem.is_empty() {
            return Ok((m, problem));
        }
        (m.kind, m.size, m.path) = (kind.to_string(), u.size, rel(ext));
        let dest = upload_path(a, &m.path);
        if let Some(dir) = dest.parent() {
            let mut make = tokio::fs::DirBuilder::new();
            make.recursive(true);
            #[cfg(unix)]
            make.mode(0o750);
            make.create(dir).await?;
        }
        tokio::fs::rename(&from, &dest).await?;
        Ok((m, ""))
    }
    .await;
    drop_upload(a, &u).await;
    res
}

/// expire_uploads removes uploads not posted within UPLOAD_LIFE.
async fn expire_uploads(a: &A) {
    let old = now().add_ms(-UPLOAD_LIFE_MS);
    match a.files.collection("post_uploads").find_as::<PostUpload>(doc! {"at": {"$lt": old.bson()}}, FindOpts::new().limit(500)).await {
        Ok(rows) => {
            for u in rows {
                drop_upload(a, &u).await;
            }
        }
        Err(e) => tracing::warn!("upload clean-up: {e}"),
    }
}

// ----- reels -----

const PAGE_OF_REELS: usize = 6;
const FEED_LIFE: Duration = Duration::from_secs(3600);
/// REEL_CANDS: the reels a ranking weighs, the latest of the close ones and the hottest of the rest.
const REEL_CANDS: i64 = 400;
/// REEL_DAYS: how far back the rest go.
const REEL_DAYS: i64 = 120;
/// REEL_RUN_MOST: one business at most this many reels in a row.
const REEL_RUN_MOST: usize = 2;
const MAX_WATCH_SECS: f64 = 6.0 * 3600.0;

fn feed_key(a: &A, uid: &str, token: &str) -> String {
    format!("annexprime:{}:reels:{uid}:{token}", a.cfg.database)
}

/// reel_feed: GET /posts/reels?cursor=<token>:<offset>&first=<reel>. Without a cursor it ranks afresh (first, a reel
/// sent in a message, leads when the viewer may see it); with one it reads the next page of that ranking.
pub async fn reel_feed(a: A, c: Ctx) -> Res {
    let (me, uid) = (c.tenant().to_string(), c.actor().id.clone());
    let x = audience_of(&a, &me).await?;
    let (mut order, mut token, mut offset): (Vec<String>, String, usize) = (Vec::new(), String::new(), 0);
    let cursor = c.query("cursor");
    if !cursor.is_empty() {
        let (t, o) = cursor.split_once(':').unwrap_or((cursor, ""));
        let off = o.parse::<i64>().unwrap_or(0);
        let kept = a.kv.one(Op::Get(feed_key(&a, &uid, t))).await.ok().and_then(|v| v.bytes()).and_then(|raw| serde_json::from_slice::<Vec<String>>(&raw).ok());
        if let Some(kept) = kept.filter(|_| off >= 0) {
            (order, token, offset) = (kept, t.to_string(), off as usize);
        }
    }
    if token.is_empty() {
        order = rank_reels(&a, &x, &uid, c.query("first")).await?;
        token = random_token().chars().take(16).collect();
        if let Ok(raw) = serde_json::to_vec(&order) {
            let _ = a.kv.one(Op::Set(feed_key(&a, &uid, &token), raw, Some(FEED_LIFE))).await;
        }
    }
    let end = order.len().min(offset.saturating_add(PAGE_OF_REELS));
    let ids = &order[offset.min(end)..end];
    let items = find_posts(&a, doc! {"_id": {"$in": ids.to_vec()}, "kind": "reel"}, FindOpts::new()).await?;
    let mut owners: Vec<String> = Vec::new();
    for p in &items {
        if !owners.contains(&p.tenant_id) {
            owners.push(p.tenant_id.clone());
        }
    }
    let cards = company_cards(&a, &owners).await?;
    let mut by_id: HashMap<String, Post> = HashMap::new();
    for p in items {
        // The business went private since the ranking.
        if !x.sees(&p.tenant_id) {
            continue;
        }
        let mut p = shown(p, &me);
        let card = cards.get(&p.tenant_id).cloned().unwrap_or_default();
        (p.company, p.logo, p.city, p.verified) = (card.name, card.logo, card.city, card.verified);
        let r = x.relation(&p.tenant_id);
        (p.following, p.follows_me) = (r.following, r.follows_me);
        by_id.insert(p.id.clone(), p);
    }
    let mut out: Vec<Post> = ids.iter().filter_map(|id| by_id.remove(id)).collect();
    mark_liked(&a, &me, &mut out).await?;
    let next = if end < order.len() { format!("{token}:{end}") } else { String::new() };
    ok(200, "Reels", &json!({"items": api_json(&out), "next": next, "network": x.close().len()}))
}

/// fnv64a is the 64-bit FNV-1a hash, the seed of a ranking's draws.
fn fnv64a(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf29ce484222325u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100000001b3))
}

/// number reads a stored number of any width.
fn number(v: &Bson) -> Option<f64> {
    match v {
        Bson::Double(f) => Some(*f),
        Bson::Int32(n) => Some(f64::from(*n)),
        Bson::Int64(n) => Some(*n as f64),
        _ => None,
    }
}

/// taste_of reads a company's love zone: heat sums by hashtag and by business.
fn taste_of(d: Option<Document>) -> rank::Taste {
    let mut taste = rank::Taste::default();
    let Some(d) = d else { return taste };
    let sums = |k: &str| -> HashMap<String, f64> {
        d.get_document(k).map(|m| m.iter().filter_map(|(k, v)| number(v).map(|f| (k.clone(), f))).collect()).unwrap_or_default()
    };
    (taste.tags, taste.owners) = (sums("tags"), sums("owners"));
    taste
}

/// rank_reels orders the reels the viewer may see, best first. The rest beyond the viewer's close ones are every
/// public business's reels, read across companies by design.
async fn rank_reels(a: &A, x: &Audience, uid: &str, first: &str) -> Result<Vec<String>, DbError> {
    let t = now();
    let fields = || FindOpts::new().projection(doc! {"media": 0, "cap": 0});
    let mut close_ids = x.close();
    close_ids.push(x.me.clone());
    let mut all = find_posts(a, doc! {"kind": "reel", "tid": {"$in": close_ids}}, fields().sort(doc! {"at": -1}).limit(REEL_CANDS / 2)).await?;
    let since = t.add_ms(-REEL_DAYS * 86_400_000);
    all.extend(find_posts(a, doc! {"kind": "reel", "tid": {"$nin": x.private.clone()}, "at": {"$gt": since.bson()}}, fields().sort(doc! {"hot": -1, "at": -1}).limit(REEL_CANDS)).await?);
    if !first.is_empty() {
        if let Ok(lead) = find_posts(a, doc! {"_id": first, "kind": "reel"}, fields()).await {
            all.splice(0..0, lead);
        }
    }
    let (mut pool, mut ids, mut owners): (Vec<Post>, Vec<String>, Vec<String>) = (Vec::new(), Vec::new(), Vec::new());
    let mut taken: HashSet<String> = HashSet::new();
    for p in all {
        if taken.contains(&p.id) || !x.sees(&p.tenant_id) {
            continue;
        }
        taken.insert(p.id.clone());
        ids.push(p.id.clone());
        if !owners.contains(&p.tenant_id) {
            owners.push(p.tenant_id.clone());
        }
        pool.push(p);
    }
    if pool.is_empty() {
        return Ok(Vec::new());
    }
    owners.push(x.me.clone());
    let cards = company_cards(a, &owners).await?;
    let seen = seen_by(a, uid, &ids).await?;
    let taste = taste_of(a.mart.collection("reel_taste").find_one(doc! {"_id": &x.me}, FindOpts::new()).await.ok().flatten());
    let own = cards.get(&x.me).cloned().unwrap_or_default();
    // The exploration draws are seeded by the viewer and the hour, so a ranking is the same within a visit.
    let mut rng = rank::Pcg::new(fnv64a(format!("{uid}{}", t.chrono().format("%Y%m%d%H")).as_bytes()), 0x5eed);
    let mut draw = || rng.float64();
    let mut ranked = Vec::with_capacity(pool.len());
    for p in &pool {
        let card = cards.get(&p.tenant_id);
        let r = x.relation(&p.tenant_id);
        let same = |mine: &str, theirs: Option<&String>| !mine.is_empty() && theirs.is_some_and(|t| t.to_lowercase() == mine.to_lowercase());
        let sig = rank::ReelSignals {
            owner: &p.tenant_id,
            at_ms: p.at.ms(),
            hot: p.hot,
            views: p.views as f64,
            whole: p.whole as f64,
            tags: &p.tags,
            mine: p.tenant_id == x.me,
            follows: r.following,
            follows_me: r.follows_me,
            network: r.network,
            seen: seen.contains(&p.id),
            state: same(&own.state, card.map(|c| &c.state)),
            city: same(&own.city, card.map(|c| &c.city)),
        };
        ranked.push(rank::Ranked { id: p.id.clone(), owner: p.tenant_id.clone(), score: rank::score(&sig, &taste, t.ms(), Some(&mut draw)) });
    }
    let mut out = Vec::with_capacity(ranked.len());
    if !first.is_empty() && taken.contains(first) {
        out.push(first.to_string());
    }
    out.extend(rank::diversify(&ranked, REEL_RUN_MOST).into_iter().filter(|r| r.id != first).map(|r| r.id));
    Ok(out)
}

/// watch_reel: POST /posts/:id/watch {seconds, whole}, how long a person watched a reel before leaving it.
pub async fn watch_reel(a: A, c: Ctx) -> Res {
    let p = visible_post(&a, &c).await?;
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct In {
        seconds: f64,
        whole: bool,
    }
    let Some(i) = c.json::<In>().ok().filter(|i| (0.0..=MAX_WATCH_SECS).contains(&i.seconds)) else { return Err(fail(400, "Invalid watch time")) };
    if p.kind == "reel" && p.tenant_id != c.tenant() && (i.seconds >= 1.0 || i.whole) {
        let length = p.media.first().map(|m| m.length).unwrap_or(0.0);
        // One watch a person a reel a day, and one more when it is watched whole: the event's ID says which, so the
        // same one sent again and again (reel_watched counts each ID once) does not lift the reel.
        let day = now().chrono().format("%Y%m%d");
        let e = Event {
            kind: "reel.watched".into(),
            event_id: format!("{}/{}/{day}{}", p.id, c.actor().id, if i.whole { "/whole" } else { "" }),
            tid: p.tenant_id,
            id: p.id,
            tags: p.tags,
            viewer_tid: c.tenant().to_string(),
            viewer_uid: c.actor().id.clone(),
            seconds: i.seconds,
            length,
            whole: i.whole,
            ..Default::default()
        };
        emit(&a, e);
    }
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// reel_watched handles reel.watched and reel.shared once each (post_watches keeps the event's ID): the reel's heat
/// and whole views (one a person) go up, and the watching company's taste learns its hashtags and business.
pub async fn reel_watched(a: &A, e: &Event) -> anyhow::Result<()> {
    if e.event_id.is_empty() {
        return Ok(());
    }
    let mart = &a.mart;
    let set = doc! {"$setOnInsert": {"pid": &e.id, "tid": &e.tid, "vt": &e.viewer_tid, "vu": &e.viewer_uid, "s": e.seconds, "whole": e.whole, "at": e.at.bson()}};
    if mart.collection("post_watches").upsert_one(doc! {"_id": &e.event_id}, set).await?.upserted == 0 {
        return Ok(());
    }
    let mut w = if e.whole { rank::WEIGHT_VIEW + rank::WEIGHT_WHOLE } else { rank::watch_weight(e.seconds, e.length) };
    let mut inc = doc! {"hot": rank::heat(w, e.at.ms()), "watch_s": e.seconds};
    if e.kind == "reel.shared" {
        w = rank::WEIGHT_SHARE;
        inc = doc! {"hot": rank::heat(w, e.at.ms()), "shares": 1};
    }
    if e.whole {
        // A whole view counts once a person, on the view the story.seen event kept (a watch heard before its view
        // counts no whole view).
        let view = doc! {"_id": format!("{}/{}", e.id, e.viewer_uid), "whole": {"$ne": true}};
        if mart.collection("post_views").update_one(view, doc! {"$set": {"whole": true}}).await.is_ok_and(|r| r.modified > 0) {
            inc.insert("whole", 1);
        }
    }
    mart.collection("posts").update_one(doc! {"_id": &e.id, "tid": &e.tid}, doc! {"$inc": inc}).await?;
    let mut learn = Document::new();
    learn.insert(format!("owners.{}", e.tid), rank::heat(w, e.at.ms()));
    for t in e.tags.iter().filter(|t| TAG_WORD.is_match(t)) {
        learn.insert(format!("tags.{t}"), rank::heat(w, e.at.ms()));
    }
    mart.collection("reel_taste").upsert_one(doc! {"_id": &e.viewer_tid}, doc! {"$inc": learn}).await?;
    Ok(())
}
