//! Following, as on Instagram, between businesses. A business follows another from its profile, a reel or a list;
//! the other then sees Follow back. Its feed (reels, stories, hashtags) then carries the businesses it follows beside
//! its network (posts.rs).
//!
//! Who sees a profile: every business on AnnexOne, unless the profile is private (profiles.private, Edit profile). A
//! private profile shows only to the businesses it keeps as customers on AnnexOne and to those it follows: following
//! back opens it. A business that merely saved the private one as its own customer sees nothing. Following, unfollowing and the profile's settings take write access to posts; the follow
//! and its notice go through an event (events.rs).
//!
//! AnnexMart (AM), the businesses' social side of AnnexOne (Profile, Reels, Messages), adds what goes around them:
//!
//! - likes on posts and reels: one a business; a like warms a reel and teaches the liker's taste, as a share does
//! - blocking: a business blocked sees nothing of the blocker (profile, posts, reels, stories), cannot follow or
//!   message it, and the blocker sees nothing of it; blocking ends follows both ways
//! - products on the profile: the ones the business ticks (Products → Show on my AnnexMart profile)
//! - a profile's contact details, to make it a customer in one step (rate-limited, as AES Find is)
//! - trending hashtags, for the reels page
//! - the verified badge, given or taken by the root account on the master console (root.rs set_verified); the root
//!   account's own companies carry it always (posts.rs company_cards)
//!
//! Follows, blocks, likes and profiles are between companies by design: each names the two businesses it joins.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use bson::{doc, Bson, Document};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::chat::can_chat;
use super::events::{emit, notice, Event};
use super::guard::require_write;
use super::posts::{company_cards, network, visible_post, with_card, Post, PostNetwork, TagCount, TAG_WORD};
use super::store::{col, find_records, read_company};
use super::util::now;
use super::web::{db_error, done, fail, ok, Ctx, Res};
use crate::commodities::metals::settings_of;
use super::{audit, live, A};
use crate::algorithms::rank;
use crate::db::{DbError, FindOpts};
use crate::kv::Op;
use crate::m::{json as api_json, to_doc, Time};
use crate::mdl::{Notice, User, NOTICE_SOCIAL};
use crate::model;

const MAX_BIO: usize = 300;
const PAGE_OF_CARDS: usize = 50;
const MAX_LINK: usize = 200;
const TREND_DAYS: i64 = 30;
const TRENDING_TAGS: usize = 20;
/// TREND_POSTS is how many of the newest posts the hashtags are counted from.
const TREND_POSTS: i64 = 5000;

model! {
    /// ProfileSettings is a business's own profile settings; a business without a document is public with no bio.
    pub struct ProfileSettings {
        id: String => "_id", "-";
        private: bool => "private" o, "private";
        bio: String => "bio" o, "bio";
        /// One web address the profile shows under its bio (its website, a catalogue), http or https.
        link: String => "link" o, "link";
        at: Time => "u_at" o, "-";
    }
}

fn follow_id(from: &str, to: &str) -> String {
    format!("{from}/{to}")
}

/// strings reads a list of stored values as text, sorted.
fn sorted_strings(v: Vec<Bson>) -> Vec<String> {
    let mut out: Vec<String> = v.into_iter().filter_map(|b| b.as_str().map(str::to_string)).collect();
    out.sort();
    out
}

/// following is the businesses tid follows, sorted.
async fn following(a: &A, tid: &str) -> Result<Vec<String>, DbError> {
    Ok(sorted_strings(a.mart.collection("follows").distinct("b", doc! {"a": tid}).await?))
}

/// followers is the businesses that follow tid, sorted.
async fn followers(a: &A, tid: &str) -> Result<Vec<String>, DbError> {
    Ok(sorted_strings(a.mart.collection("follows").distinct("a", doc! {"b": tid}).await?))
}

fn private_key(a: &A) -> String {
    format!("annexprime:{}:private-profiles", a.cfg.database)
}

/// private_profiles is every business whose profile is private, sorted; kept a minute in Redis.
async fn private_profiles(a: &A) -> Result<Vec<String>, DbError> {
    let key = private_key(a);
    let round = PRIVATE_ROUND.load(Ordering::Acquire);
    if let Ok(v) = a.kv.one(Op::SMembers(key.clone())).await {
        let raw = v.strings();
        if !raw.is_empty() {
            let mut out: Vec<String> = raw.into_iter().filter(|s| s != "-").collect();
            out.sort();
            return Ok(out);
        }
    }
    let out = sorted_strings(a.mart.collection("profiles").distinct("_id", doc! {"private": true}).await?);
    // "-" marks the set as read, empty or not.
    let mut members = vec!["-".to_string()];
    members.extend(out.iter().cloned());
    let _ = a.kv.run(vec![Op::Del(vec![key.clone()]), Op::SAdd(key.clone(), members), Op::Expire(key, Duration::from_secs(60))]).await;
    // A profile went private while this was read: the list may be the one from before, so it is not kept.
    if PRIVATE_ROUND.load(Ordering::Acquire) != round {
        let _ = a.kv.one(Op::Del(vec![private_key(a)])).await;
    }
    Ok(out)
}

/// PRIVATE_ROUND goes up each time a profile is made private or public again.
static PRIVATE_ROUND: AtomicU64 = AtomicU64::new(0);

async fn forget_private(a: &A) {
    PRIVATE_ROUND.fetch_add(1, Ordering::AcqRel);
    let _ = a.kv.one(Op::Del(vec![private_key(a)])).await;
}

/// has looks an ID up in a sorted list.
pub fn has(sorted: &[String], id: &str) -> bool {
    sorted.binary_search_by(|x| x.as_str().cmp(id)).is_ok()
}

/// Audience is what reader may see: its network, the businesses it follows, those following it back, and the private
/// profiles (any business not among them that is private stays out).
pub struct Audience {
    pub me: String,
    pub network: PostNetwork,
    /// Reader follows them.
    pub following: Vec<String>,
    /// They follow reader.
    pub followers: Vec<String>,
    pub private: Vec<String>,
    /// Reader blocked them.
    pub blocking: Vec<String>,
    /// They blocked reader.
    pub blocked_by: Vec<String>,
}

/// Relation is how the reader stands with a business, for its buttons: it follows the business, the business follows
/// it (Follow back), or the business is a customer or supplier on AnnexOne.
#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct Relation {
    pub following: bool,
    #[serde(rename = "followsYou")]
    pub follows_me: bool,
    pub network: bool,
}

impl Audience {
    /// sees: its own, any public profile's, and a private one's that lets the reader in: one that follows the reader or
    /// has it as its customer. That the reader keeps the private one as a customer lets it see nothing: the reader
    /// alone wrote that. Never a business that blocked it or that it blocked.
    pub fn sees(&self, owner: &str) -> bool {
        if owner != self.me && (has(&self.blocking, owner) || has(&self.blocked_by, owner)) {
            return false;
        }
        owner == self.me || !has(&self.private, owner) || self.network.known(owner) || has(&self.followers, owner)
    }

    /// close is the businesses whose stories and posts reach the reader without searching: its network and those it
    /// follows (that it may see), sorted.
    pub fn close(&self) -> Vec<String> {
        let mut out: Vec<String> = self.network.companies.iter().chain(&self.following).filter(|id| self.sees(id)).cloned().collect();
        out.sort();
        out.dedup();
        out
    }

    /// visible_filter limits a posts query to what the reader may see: its close ones, and every public profile.
    pub fn visible_filter(&self) -> Document {
        let mut close = self.close();
        close.push(self.me.clone());
        let out = doc! {"$or": [{"tid": {"$in": close}}, {"tid": {"$nin": self.private.clone()}}]};
        let hidden: Vec<String> = self.blocking.iter().chain(&self.blocked_by).cloned().collect();
        if hidden.is_empty() {
            return out;
        }
        doc! {"$and": [out, {"tid": {"$nin": hidden}}]}
    }

    pub fn relation(&self, id: &str) -> Relation {
        Relation { following: has(&self.following, id), follows_me: has(&self.followers, id), network: self.network.has(id) }
    }
}

pub async fn audience_of(a: &A, reader: &str) -> Result<Audience, DbError> {
    let network = network(a, reader).await?;
    let following = following(a, reader).await?;
    let followers = followers(a, reader).await?;
    let private = private_profiles(a).await?;
    let (blocking, blocked_by) = blocks_of(a, reader).await?;
    Ok(Audience { me: reader.to_string(), network, following, followers, private, blocking, blocked_by })
}

/// can_see says whether reader's people may see owner's profile and posts.
pub async fn can_see(a: &A, reader: &str, owner: &str) -> Result<bool, DbError> {
    if reader == owner {
        return Ok(true);
    }
    Ok(audience_of(a, reader).await?.sees(owner))
}

/// business_card is a business in a list: who it is and how the reader stands with it.
pub fn business_card(x: &Audience, card: &super::posts::CompanyCard) -> Value {
    let r = x.relation(&card.id);
    let mut more = json!({"following": r.following, "followsYou": r.follows_me, "network": r.network});
    if card.id == x.me {
        more["mine"] = json!(true);
    }
    with_card(card, more)
}

async fn business_cards(a: &A, x: &Audience, ids: &[String]) -> Result<Vec<Value>, DbError> {
    let cards = company_cards(a, ids).await?;
    Ok(ids.iter().filter(|id| x.sees(id)).filter_map(|id| cards.get(id)).map(|card| business_card(x, card)).collect())
}

/// follow_counts is how many follow a business, and how many it follows.
pub async fn follow_counts(a: &A, tid: &str) -> Result<(i64, i64), DbError> {
    let follows = a.mart.collection("follows");
    Ok((follows.count(doc! {"b": tid}).await?, follows.count(doc! {"a": tid}).await?))
}

/// profile_settings reads a business's settings; none is public, no bio.
pub async fn profile_settings(a: &A, tid: &str) -> Result<ProfileSettings, DbError> {
    let found = a.mart.collection("profiles").find_one_as::<ProfileSettings>(doc! {"_id": tid}, FindOpts::new()).await?;
    Ok(found.unwrap_or_else(|| ProfileSettings { id: tid.to_string(), ..Default::default() }))
}

/// clean_link is a profile's link: blank, or an http(s) address (https:// is added when none is typed).
fn clean_link(raw: &str) -> Option<String> {
    let mut raw = raw.trim().to_string();
    if raw.is_empty() {
        return Some(raw);
    }
    if !raw.contains("://") {
        raw = format!("https://{raw}");
    }
    let u = reqwest::Url::parse(&raw).ok()?;
    let host = u.host_str().unwrap_or("");
    let good = (u.scheme() == "http" || u.scheme() == "https") && !host.is_empty() && host.contains('.') && raw.len() <= MAX_LINK && u.username().is_empty() && u.password().is_none();
    good.then_some(raw)
}

/// save_profile_settings: PUT /posts/profile {private, bio, link}.
pub async fn save_profile_settings(a: A, c: Ctx) -> Res {
    require_write(&c, "posts")?;
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct In {
        private: bool,
        bio: String,
        link: String,
    }
    let mut i: In = c.bind("Invalid profile")?;
    i.bio = i.bio.trim().to_string();
    if i.bio.chars().count() > MAX_BIO {
        return Err(fail(400, "A bio is at most 300 characters"));
    }
    let Some(link) = clean_link(&i.link) else { return Err(fail(400, "The link is a web address such as https://example.com, up to 200 characters")) };
    let tid = c.tenant().to_string();
    let before = profile_settings(&a, &tid).await?;
    let after = ProfileSettings { id: tid.clone(), private: i.private, bio: i.bio, link, at: now() };
    let (ar, cr, bf, af) = (&a, &c, &before, &after);
    audit::tx(&a, || async move {
        ar.mart.collection("profiles").replace_one(doc! {"_id": &af.id}, to_doc(af), true).await?;
        let detail = if af.private { "Private profile" } else { "Public profile" };
        audit::change(ar, cr, "edited profile", "posts", &af.id, detail, Some(&audit::snap(bf)), Some(&audit::snap(af))).await
    })
    .await
    .map_err(|e| db_error(&e))?;
    forget_private(&a).await;
    let words = if after.private { "Your profile is private: only your customers, suppliers and the businesses you follow see it" } else { "Your profile is public on AnnexOne" };
    ok(200, words, &after)
}

/// follow: POST /posts/follow/:tid. Any business may be followed; following a private one opens nothing to the
/// follower until it follows back (Audience::sees).
pub async fn follow(a: A, c: Ctx) -> Res {
    require_write(&c, "posts")?;
    let (me, to) = (c.tenant().to_string(), c.param("tid").to_string());
    if uuid::Uuid::parse_str(&to).is_err() || to == me {
        return Err(fail(400, "Choose another business to follow"));
    }
    let cards = company_cards(&a, std::slice::from_ref(&to)).await?;
    let card = match cards.get(&to) {
        Some(card) if !blocked_either(&a, &me, &to).await => card,
        _ => return Err(fail(404, "Business not found")),
    };
    let follows = a.mart.collection("follows");
    if follows.count(doc! {"a": &me}).await? >= 7500 {
        return Err(fail(400, "You follow 7,500 businesses, the most there can be"));
    }
    let u = c.actor();
    let set = doc! {"$setOnInsert": {"a": &me, "b": &to, "by": &u.id, "at": now().bson()}};
    if follows.upsert_one(doc! {"_id": follow_id(&me, &to)}, set).await?.upserted > 0 {
        let _ = audit::change(&a, &c, "followed", "posts", &to, &card.name, None, None).await;
        emit(&a, Event { kind: "follow.created".into(), tid: me.clone(), uid: u.id.clone(), id: to.clone(), ..Default::default() });
    }
    let back = follows.count(doc! {"_id": follow_id(&to, &me)}).await.unwrap_or(0);
    ok(200, &format!("Following {}", card.name), &Relation { following: true, follows_me: back > 0, network: false })
}

/// unfollow: DELETE /posts/follow/:tid.
pub async fn unfollow(a: A, c: Ctx) -> Res {
    require_write(&c, "posts")?;
    let (me, to) = (c.tenant().to_string(), c.param("tid").to_string());
    let follows = a.mart.collection("follows");
    if follows.delete_one(doc! {"_id": follow_id(&me, &to)}).await? > 0 {
        let _ = audit::change(&a, &c, "unfollowed", "posts", &to, "", None, None).await;
        emit(&a, Event { kind: "follow.removed".into(), tid: me.clone(), uid: c.actor().id.clone(), id: to.clone(), ..Default::default() });
    }
    let back = follows.count(doc! {"_id": follow_id(&to, &me)}).await.unwrap_or(0);
    ok(200, "Unfollowed", &Relation { following: false, follows_me: back > 0, network: false })
}

/// remove_follower: DELETE /posts/followers/:tid, a business no longer following this one.
pub async fn remove_follower(a: A, c: Ctx) -> Res {
    require_write(&c, "posts")?;
    let (me, from) = (c.tenant().to_string(), c.param("tid").to_string());
    if a.mart.collection("follows").delete_one(doc! {"_id": follow_id(&from, &me)}).await? > 0 {
        let _ = audit::change(&a, &c, "removed follower", "posts", &from, "", None, None).await;
        emit(&a, Event { kind: "follow.removed".into(), tid: from, id: me, ..Default::default() });
    }
    done(200, "Removed")
}

/// follow_list: GET /posts/profile/:tid/follows?list=followers|following&page=, the businesses on either side, newest
/// first.
pub async fn follow_list(a: A, c: Ctx) -> Res {
    let me = c.tenant().to_string();
    let tid = match c.param("tid") {
        "me" => me.clone(),
        t => t.to_string(),
    };
    let x = audience_of(&a, &me).await?;
    if !x.sees(&tid) {
        return Err(fail(404, "Profile not found"));
    }
    // following: the follows tid made; followers: those made to it.
    let (mine, theirs) = if c.query("list") == "followers" { ("b", "a") } else { ("a", "b") };
    let mut filter = Document::new();
    filter.insert(mine, &tid);
    let rows = a.mart.collection("follows").find(filter, FindOpts::new().sort(doc! {"at": -1}).limit(1000)).await?;
    let ids: Vec<String> = rows.iter().map(|f| f.get_str(theirs).unwrap_or_default().to_string()).collect();
    let cards = business_cards(&a, &x, &ids).await?;
    ok(200, "Businesses", &cards)
}

/// discover: GET /posts/discover?q=. With q, businesses it may see by name or city. Without, suggestions: those
/// following it that it does not follow back first, then its network, then businesses in its state, most followed
/// first. It searches every company on AnnexOne by design.
pub async fn discover(a: A, c: Ctx) -> Res {
    let me = c.tenant().to_string();
    let x = audience_of(&a, &me).await?;
    let own = read_company(&a, &me).await?;
    let q = c.query("q").trim().to_string();
    let mut ids: Vec<String> = Vec::new();
    let add = |ids: &mut Vec<String>, list: &[String]| {
        for id in list {
            if *id != me && !ids.contains(id) && x.sees(id) {
                ids.push(id.clone());
            }
        }
    };
    if !q.is_empty() {
        if q.chars().count() > 60 {
            return Err(fail(400, "Search with up to 60 characters"));
        }
        let pattern = regex::escape(&q);
        // A business by its name, its city, its handle (the company ID, @slug) or its owner's username.
        let lower = q.to_lowercase();
        let handle = regex::escape(lower.strip_prefix('@').unwrap_or(&lower));
        let mut owners: Vec<Bson> = Vec::new();
        if !handle.is_empty() {
            owners = a.db.collection("users").distinct("tid", doc! {"uname": {"$regex": format!("^{handle}"), "$options": "i"}, "role": "owner"}).await.unwrap_or_default();
        }
        let filter = doc! {"$or": [
            {"name": {"$regex": &pattern, "$options": "i"}},
            {"city": {"$regex": format!("^{pattern}"), "$options": "i"}},
            {"slug": {"$regex": format!("^{handle}"), "$options": "i"}},
            {"uname": {"$regex": format!("^{handle}"), "$options": "i"}},
            {"_id": {"$in": owners}},
        ]};
        let rows = a.db.collection("companies").find(filter, FindOpts::new().projection(doc! {"_id": 1}).limit(200)).await?;
        let found: Vec<String> = rows.iter().filter_map(|r| r.get_str("_id").ok().map(str::to_string)).collect();
        add(&mut ids, &found);
    } else {
        let back: Vec<String> = x.followers.iter().filter(|id| !has(&x.following, id)).cloned().collect();
        add(&mut ids, &back);
        let near: Vec<String> = x.network.companies.iter().filter(|id| !has(&x.following, id)).cloned().collect();
        add(&mut ids, &near);
        if !own.state.is_empty() {
            // The most followed businesses of the state, then the newest.
            let top = most_followed(&a).await?;
            let opts = FindOpts::new().projection(doc! {"_id": 1}).sort(doc! {"c_at": -1}).limit(300);
            let rows = a.db.collection("companies").find(doc! {"state": &own.state, "_id": {"$ne": &me}}, opts).await?;
            let in_state: Vec<String> = rows.iter().filter_map(|r| r.get_str("_id").ok().map(str::to_string)).collect();
            let state: HashSet<&String> = in_state.iter().collect();
            let popular: Vec<String> = top.into_iter().filter(|id| state.contains(id) && !has(&x.following, id)).collect();
            add(&mut ids, &popular);
            let newest: Vec<String> = in_state.iter().filter(|id| !has(&x.following, id)).cloned().collect();
            add(&mut ids, &newest);
        }
    }
    ids.truncate(PAGE_OF_CARDS);
    let cards = business_cards(&a, &x, &ids).await?;
    ok(200, "Businesses", &cards)
}

/// most_followed is the 500 most followed businesses on AnnexOne, most first. It counts every follow there is, the
/// same for every reader, so it is worked out once every few minutes (Redis) instead of on each Discover; the follows
/// stream in pages, never held whole.
async fn most_followed(a: &A) -> Result<Vec<String>, DbError> {
    let key = format!("annexprime:{}:most-followed", a.cfg.database);
    if let Some(ids) = a.kv.one(Op::Get(key.clone())).await.ok().and_then(|v| v.bytes()).and_then(|raw| serde_json::from_slice::<Vec<String>>(&raw).ok()) {
        return Ok(ids);
    }
    let mut n: HashMap<String, i64> = HashMap::new();
    a.mart
        .collection("follows")
        .scan_each(doc! {}, |d| {
            if let Ok(b) = d.get_str("b") {
                *n.entry(b.to_string()).or_insert(0) += 1;
            }
            Ok(())
        })
        .await?;
    let mut top: Vec<(String, i64)> = n.into_iter().collect();
    top.sort_by(|x, y| y.1.cmp(&x.1).then_with(|| x.0.cmp(&y.0)));
    let ids: Vec<String> = top.into_iter().take(500).map(|(id, _)| id).collect();
    if let Ok(raw) = serde_json::to_vec(&ids) {
        let _ = a.kv.one(Op::Set(key, raw, Some(Duration::from_secs(300)))).await;
    }
    Ok(ids)
}

/// follow_changed handles follow.created and follow.removed: the followed business hears of a new follower (a notice,
/// once a day per follower), both companies' pages reload, and a follow adds to the follower's taste for reels.
pub async fn follow_changed(a: &A, e: &Event) -> anyhow::Result<()> {
    if e.kind == "follow.created" {
        let names = company_cards(a, &[e.tid.clone(), e.id.clone()]).await?;
        let from = names.get(&e.tid).map(|c| c.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| "A business".into());
        // One notice a day a follower, so following, unfollowing and following again does not flood the bell.
        let key = format!("annexprime:{}:follow-notice:{}:{}", a.cfg.database, e.tid, e.id);
        if a.kv.one(Op::SetNx(key, b"1".to_vec(), Some(Duration::from_secs(86400)))).await.is_ok_and(|v| v.int() == 1) {
            let back = a.mart.collection("follows").count(doc! {"_id": follow_id(&e.id, &e.tid)}).await.unwrap_or(0);
            let text = if back > 0 { format!("{from} followed you back") } else { format!("{from} started following you") };
            notice(a, &e.id, Notice { kind: NOTICE_SOCIAL.into(), text, link: format!("/profile/{}", e.tid), from, ..Default::default() }, false).await;
        }
        let mut learn = Document::new();
        learn.insert(format!("owners.{}", e.id), rank::heat(rank::WEIGHT_FOLLOW, e.at.ms()));
        a.mart.collection("reel_taste").upsert_one(doc! {"_id": &e.tid}, doc! {"$inc": learn}).await?;
    }
    live::changed(a, &e.tid, "follows", "");
    live::changed(a, &e.id, "follows", "");
    Ok(())
}

// ----- blocks -----

/// blocks_of is who reader blocked and who blocked reader, each sorted.
async fn blocks_of(a: &A, reader: &str) -> Result<(Vec<String>, Vec<String>), DbError> {
    let blocks = a.mart.collection("biz_blocks");
    let blocking = sorted_strings(blocks.distinct("b", doc! {"a": reader}).await?);
    let blocked_by = sorted_strings(blocks.distinct("a", doc! {"b": reader}).await?);
    Ok((blocking, blocked_by))
}

/// blocked_either says whether one of the two blocked the other; while that cannot be read, they count as blocked.
pub async fn blocked_either(a: &A, x: &str, y: &str) -> bool {
    let ids = vec![format!("{x}/{y}"), format!("{y}/{x}")];
    a.mart.collection("biz_blocks").count_limit(doc! {"_id": {"$in": ids}}, 1).await.map_or(true, |n| n > 0)
}

/// block_business: POST /posts/block/:tid. Follows between the two end; the other business is not told.
pub async fn block_business(a: A, c: Ctx) -> Res {
    require_write(&c, "posts")?;
    let (me, other) = (c.tenant().to_string(), c.param("tid").to_string());
    if uuid::Uuid::parse_str(&other).is_err() || other == me {
        return Err(fail(400, "Choose another business"));
    }
    let Some(card) = company_cards(&a, std::slice::from_ref(&other)).await.ok().and_then(|mut m| m.remove(&other)) else {
        return Err(fail(404, "Business not found"));
    };
    let set = doc! {"$setOnInsert": {"a": &me, "b": &other, "by": &c.actor().id, "at": now().bson()}};
    a.mart.collection("biz_blocks").upsert_one(doc! {"_id": format!("{me}/{other}")}, set).await?;
    a.mart.collection("follows").delete_many(doc! {"_id": {"$in": [follow_id(&me, &other), follow_id(&other, &me)]}}).await?;
    let _ = audit::change(&a, &c, "blocked a business", "posts", &other, &card.name, None, None).await;
    live::changed(&a, &me, "posts", "");
    live::changed(&a, &other, "posts", "");
    done(200, &format!("You blocked {}: neither of you sees the other on AnnexMart", card.name))
}

/// unblock_business: DELETE /posts/block/:tid.
pub async fn unblock_business(a: A, c: Ctx) -> Res {
    require_write(&c, "posts")?;
    let (me, other) = (c.tenant().to_string(), c.param("tid").to_string());
    if a.mart.collection("biz_blocks").delete_one(doc! {"_id": format!("{me}/{other}")}).await? == 0 {
        return done(200, "Unblocked");
    }
    live::changed(&a, &me, "posts", "");
    live::changed(&a, &other, "posts", "");
    done(200, "Unblocked")
}

/// blocked_list: GET /posts/blocked, the businesses this one blocked.
pub async fn blocked_list(a: A, c: Ctx) -> Res {
    let ids: Vec<String> = a.mart.collection("biz_blocks").distinct("b", doc! {"a": c.tenant()}).await?.into_iter().filter_map(|b| b.as_str().map(str::to_string)).collect();
    let cards = company_cards(&a, &ids).await?;
    let out: Vec<Value> = ids.iter().filter_map(|id| cards.get(id)).map(api_json).collect();
    ok(200, "Blocked businesses", &out)
}

// ----- likes -----

/// mark_liked sets liked on the posts this company likes.
pub async fn mark_liked(a: &A, me: &str, posts: &mut [Post]) -> Result<(), DbError> {
    if posts.is_empty() || me.is_empty() {
        return Ok(());
    }
    let ids: Vec<String> = posts.iter().map(|p| format!("{}/{me}", p.id)).collect();
    let liked: HashSet<String> = a.mart.collection("post_likes").distinct("pid", doc! {"_id": {"$in": ids}}).await?.into_iter().filter_map(|b| b.as_str().map(str::to_string)).collect();
    for p in posts.iter_mut() {
        p.liked = liked.contains(&p.id);
    }
    Ok(())
}

/// like_post: POST /posts/:id/like (on) and DELETE (off): one like a business. Liking another's reel warms it and
/// teaches this company's taste its hashtags and business, as a share does. The post may be another company's: its
/// like count is changed across companies by design.
pub async fn like_post(a: A, c: Ctx) -> Res {
    if !can_chat(&c.actor().role) {
        return Err(fail(403, "Your role does not allow this action"));
    }
    let p = visible_post(&a, &c).await?;
    let (me, t) = (c.tenant().to_string(), now());
    let on = c.method == axum::http::Method::POST;
    let key = format!("{}/{me}", p.id);
    let likes = a.mart.collection("post_likes");
    let mut delta = 0;
    if on {
        let set = doc! {"$setOnInsert": {"pid": &p.id, "tid": &me, "owner": &p.tenant_id, "uid": &c.actor().id, "at": t.bson()}};
        if likes.upsert_one(doc! {"_id": &key}, set).await?.upserted == 1 {
            delta = 1;
        }
    } else if likes.delete_one(doc! {"_id": &key}).await? == 1 {
        delta = -1;
    }
    if delta != 0 {
        let mut inc = doc! {"likes": delta};
        let warm = delta > 0 && p.tenant_id != me;
        if warm {
            let heat = rank::heat(rank::WEIGHT_SHARE, t.ms());
            inc.insert("hot", heat);
            let mut learn = Document::new();
            learn.insert(format!("owners.{}", p.tenant_id), heat);
            for tag in p.tags.iter().filter(|t| TAG_WORD.is_match(t)) {
                learn.insert(format!("tags.{tag}"), heat);
            }
            let _ = a.mart.collection("reel_taste").upsert_one(doc! {"_id": &me}, doc! {"$inc": learn}).await;
        }
        a.mart.collection("posts").update_one(doc! {"_id": &p.id}, doc! {"$inc": inc}).await?;
        // Its owner hears of a like once a day, however often it is taken back and given again.
        let told = format!("annexprime:liked:{key}");
        if warm && a.kv.one(Op::SetNx(told, b"1".to_vec(), Some(Duration::from_secs(24 * 3600)))).await.is_ok_and(|v| v.int() > 0) {
            let cards = company_cards(&a, std::slice::from_ref(&me)).await.unwrap_or_default();
            if let Some(name) = cards.get(&me).map(|c| c.name.clone()).filter(|n| !n.is_empty()) {
                let what = if p.kind == "reel" { "reel" } else { "post" };
                notice(&a, &p.tenant_id, Notice { kind: NOTICE_SOCIAL.into(), text: format!("{name} liked your {what}"), link: "/profile".into(), from: name, ..Default::default() }, false).await;
            }
        }
    }
    let n = (p.likes + delta).max(0);
    ok(200, if on { "Liked" } else { "Like taken back" }, &json!({"liked": on, "likes": n}))
}

// ----- a profile's products and contact, trending hashtags -----

/// profile_products: GET /posts/profile/:tid/products, the products a business shows on its profile.
pub async fn profile_products(a: A, c: Ctx) -> Res {
    let me = c.tenant().to_string();
    let tid = match c.param("tid") {
        "me" => me.clone(),
        t => t.to_string(),
    };
    let x = audience_of(&a, &me).await?;
    if !x.sees(&tid) {
        return Err(fail(404, "Profile not found"));
    }
    let out = shown_products(&a, &tid).await?;
    ok(200, "Products", &out)
}

/// shown_products are the products a business ticked to show on its profile, as a profile shows them: another
/// company's own records, read by design.
async fn shown_products(a: &A, tid: &str) -> Result<Vec<Value>, DbError> {
    let rows = find_records(a, "products", doc! {"tid": tid, "on_prof": true, "is_delete": {"$ne": true}}, FindOpts::new().sort(doc! {"u_at": -1}).limit(200)).await?;
    Ok(rows
        .into_iter()
        .map(|p| {
            let stock: i64 = p.stocks.iter().map(|s| s.weight_mg + s.pieces).sum();
            let mut v = json!({"id": p.id, "name": p.name, "images": p.images, "inStock": stock > 0});
            for (k, val) in [("category", p.category), ("metal", p.metal.0), ("purity", p.purity), ("notes", p.notes)] {
                if !val.is_empty() {
                    v[k] = json!(val);
                }
            }
            v
        })
        .collect())
}

/// profile_contact: GET /posts/profile/:tid/contact, the business's details to make it a customer in one step: its
/// name, phones, email, address, GSTIN and its owner's username (which links its invoices on AES).
pub async fn profile_contact(a: A, c: Ctx) -> Res {
    let (me, tid) = (c.tenant().to_string(), c.param("tid").to_string());
    if tid == me {
        return Err(fail(400, "This is your own business"));
    }
    let x = audience_of(&a, &me).await?;
    if !x.sees(&tid) {
        return Err(fail(404, "Profile not found"));
    }
    let Ok(co) = read_company(&a, &tid).await else { return Err(fail(404, "Profile not found")) };
    // Find on the AES page gives the same details, and none of a business that turned receiving off.
    if settings_of(&co).aes_receive_off {
        return Err(fail(404, "This business does not share its contact details"));
    }
    let mut uname = co.username.clone();
    if uname.is_empty() {
        let owner = a.db.collection("users").find_one_as::<User>(doc! {"tid": &tid, "role": "owner"}, FindOpts::new().projection(doc! {"uname": 1})).await;
        uname = owner.ok().flatten().map(|u| u.username).unwrap_or_default();
    }
    // A customer already made from it (its username or GSTIN) opens instead of a second one.
    let mut existing = String::new();
    let mut or: Vec<Bson> = Vec::new();
    if !uname.is_empty() {
        or.push(Bson::Document(doc! {"uname": &uname}));
    }
    if !co.gstin.is_empty() {
        or.push(Bson::Document(doc! {"gstin": &co.gstin}));
    }
    if !or.is_empty() {
        let filter = doc! {"tid": &me, "is_delete": {"$ne": true}, "is_settle": {"$ne": true}, "$or": or};
        if let Ok(Some(found)) = col(&a, "customers").find_one(filter, FindOpts::new().projection(doc! {"_id": 1})).await {
            existing = found.get_str("_id").unwrap_or_default().to_string();
        }
    }
    let body = json!({"name": co.name, "phone": co.phone, "email": co.email, "address": co.address, "city": co.city, "state": co.state, "pincode": co.pincode, "gstin": co.gstin, "username": uname, "customerId": existing});
    ok(200, &co.name, &body)
}

/// trending_tags: GET /posts/trending, the hashtags most used on posts and reels this company may see in the last 30
/// days, most first.
pub async fn trending_tags(a: A, c: Ctx) -> Res {
    let x = audience_of(&a, c.tenant()).await?;
    let out = trending(&a, x.visible_filter()).await?;
    ok(200, "Trending hashtags", &out)
}

/// trending counts the hashtags of the visible posts and reels of the last TREND_DAYS, most used first, the hotter
/// first among equals.
async fn trending(a: &A, visible: Document) -> Result<Vec<TagCount>, DbError> {
    let since = now().add_ms(-TREND_DAYS * 86_400_000);
    let filter = doc! {"$and": [visible, {"kind": {"$in": ["image", "reel"]}, "at": {"$gt": since.bson()}, "tags.0": {"$exists": true}}]};
    let rows = a.mart.collection("posts").find(filter, FindOpts::new().projection(doc! {"tags": 1, "hot": 1}).sort(doc! {"at": -1}).limit(TREND_POSTS)).await?;
    let mut by_tag: HashMap<String, (i64, f64)> = HashMap::new();
    for r in &rows {
        let hot = r.get_f64("hot").unwrap_or(0.0);
        for t in r.get_array("tags").map(|v| v.as_slice()).unwrap_or_default().iter().filter_map(Bson::as_str) {
            let e = by_tag.entry(t.to_string()).or_insert((0, 0.0));
            (e.0, e.1) = (e.0 + 1, e.1 + hot);
        }
    }
    let mut out: Vec<(String, (i64, f64))> = by_tag.into_iter().collect();
    out.sort_by(|x, y| y.1 .0.cmp(&x.1 .0).then(y.1 .1.partial_cmp(&x.1 .1).unwrap_or(std::cmp::Ordering::Equal)));
    Ok(out.into_iter().take(TRENDING_TAGS).map(|(tag, (n, _))| TagCount { tag, n }).collect())
}
