//! Search: a searchable copy of every live record in Redis 8.12 RediSearch hashes (rs:rec:<db>:<id>), for BM25/fuzzy
//! search. It lies in the Redis for what companies can fill (App.bulk), apart from the sessions. Saves reach it through a
//! queue after the request; a company whose update failed is resynced later (heal_dirty), and the whole index when it went
//! stale. Without Redis (USE_REDIS=no) every search reads MongoDB.
//!
//! The index has room for so much. What each company's records take is counted (rs:size:<db>), and when Redis fills up those
//! that take the most go out of it (ease) and are noted in rs:out:<db>: their searches read MongoDB, and a day later their
//! records are tried again (let_in). So a company with endless records slows down its own search alone.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

use bson::{doc, Bson, Document};
use redis::Value as RV;
use serde::Serialize;
use tokio::sync::mpsc;

use super::guard::{known_kind, require_read, KINDS};
use super::store::{col, find_records, live_scope, merge, page_after, text_filter, with_names};
use super::util::now;
use super::web::{fail, list_limit, reply, Ctx, Res};
use super::A;
use crate::db::FindOpts;
use crate::kv::Op;
use crate::mdl::Record;

const SEARCH_SYNC_META: &str = "search-sync-redis-v2";

/// SearchIndex is the RediSearch index's state: down is the Unix time until which it rests after a failure, stale
/// asks for a full resync, gate orders a sync's stamp before the writes that carry it.
pub struct SearchIndex {
    idx_name: String,
    prefix: String,
    /// sizes counts each company's records in bytes, out holds the companies out of the index and since when; wrote is how
    /// much was written since the room left was last looked at.
    sizes: String,
    out: String,
    wrote: AtomicI64,
    off: bool,
    down: AtomicI64,
    stamp: AtomicI64,
    gate: tokio::sync::RwLock<()>,
    stale: AtomicBool,
    syncing: tokio::sync::Mutex<()>,
    q: mpsc::Sender<Vec<Record>>,
    rx: parking_lot::Mutex<Option<mpsc::Receiver<Vec<Record>>>>,
}

static INDEX: OnceLock<SearchIndex> = OnceLock::new();

impl SearchIndex {
    /// set_stale marks the whole copy as out of step (a restored backup): the next sync rewrites it all.
    pub fn set_stale(&self) {
        self.stale.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// index is the server's search index.
pub fn index(a: &A) -> &'static SearchIndex {
    INDEX.get_or_init(|| {
        let (q, rx) = mpsc::channel(256);
        SearchIndex {
            idx_name: format!("idx:annexprime:{}:records", a.cfg.database),
            prefix: format!("rs:rec:{}:", a.cfg.database),
            sizes: format!("rs:size:{}", a.cfg.database),
            out: format!("rs:out:{}", a.cfg.database),
            wrote: AtomicI64::new(0),
            off: !a.kv.enabled,
            down: AtomicI64::new(0),
            stamp: AtomicI64::new(0),
            gate: tokio::sync::RwLock::new(()),
            stale: AtomicBool::new(false),
            syncing: tokio::sync::Mutex::new(()),
            q,
            rx: parking_lot::Mutex::new(Some(rx)),
        }
    })
}

/// SearchDown is a search refused while RediSearch rests after a failure, or for a company out of the index.
#[derive(Debug)]
struct SearchDown;

impl std::fmt::Display for SearchDown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("redis search is resting after a failure or holds nothing of this company")
    }
}

impl std::error::Error for SearchDown {}

fn unix() -> i64 {
    chrono::Utc::now().timestamp()
}

impl SearchIndex {
    fn resting(&self) -> bool {
        self.off || unix() < self.down.load(Ordering::Relaxed)
    }
    fn failed(&self) {
        self.down.store(unix() + 30, Ordering::Relaxed);
    }
    async fn next_stamp(&self) -> i64 {
        let _g = self.gate.write().await;
        let next = chrono::Utc::now().timestamp_millis().max(self.stamp.load(Ordering::Relaxed) + 1);
        self.stamp.store(next, Ordering::Relaxed);
        next
    }
}

/// conn is a Redis connection for the index's commands.
fn conn(a: &A) -> anyhow::Result<redis::aio::ConnectionManager> {
    a.bulk.pick().ok_or_else(|| anyhow::anyhow!("redis unavailable"))
}

/// run_cmd sends one command with a time limit.
async fn run_cmd(a: &A, cmd: &redis::Cmd, secs: u64) -> anyhow::Result<RV> {
    let mut c = conn(a)?;
    Ok(tokio::time::timeout(Duration::from_secs(secs), cmd.query_async::<RV>(&mut c)).await.map_err(|_| anyhow::anyhow!("redis timed out"))??)
}

/// run_pipe sends a pipeline with a time limit and reads every answer.
async fn run_pipe(a: &A, p: &redis::Pipeline, secs: u64) -> anyhow::Result<Vec<RV>> {
    let mut c = conn(a)?;
    Ok(tokio::time::timeout(Duration::from_secs(secs), p.query_async::<Vec<RV>>(&mut c)).await.map_err(|_| anyhow::anyhow!("redis timed out"))??)
}

/// counts reads a hash of companies and numbers.
async fn counts(a: &A, key: &str) -> anyhow::Result<Vec<(String, i64)>> {
    let v = run_cmd(a, redis::cmd("HGETALL").arg(key), 5).await?;
    Ok(redis::from_redis_value::<HashMap<String, i64>>(v)?.into_iter().collect())
}

/// ensure makes the index when Redis has none; made says it was just made (so everything must be synced).
async fn ensure(a: &A) -> anyhow::Result<bool> {
    let ix = index(a);
    if ix.off {
        return Ok(false);
    }
    if let Ok(info) = run_cmd(a, redis::cmd("FT.INFO").arg(&ix.idx_name), 5).await {
        if !gave_up(&info) {
            return Ok(false);
        }
        tracing::warn!("search: RediSearch gave its index up when the memory was full; it is made anew");
        // The records' hashes stay; the new index reads them, and the sync that follows writes them again.
        run_cmd(a, redis::cmd("FT.DROPINDEX").arg(&ix.idx_name), 10).await?;
    }
    let mut create = redis::cmd("FT.CREATE");
    create.arg(&ix.idx_name).arg("ON").arg("HASH").arg("PREFIX").arg("1").arg(&ix.prefix).arg("NOOFFSETS").arg("NOHL").arg("SCHEMA");
    for a in ["tid", "TAG", "kind", "TAG", "code", "TAG", "qr", "TAG", "name", "TEXT", "WEIGHT", "5.0", "txt", "TEXT", "WEIGHT", "1.0", "sync", "NUMERIC"] {
        create.arg(a);
    }
    match run_cmd(a, &create, 10).await {
        Ok(_) => Ok(true),
        Err(e) if e.to_string().to_lowercase().contains("already exists") => Ok(false),
        Err(e) => Err(e),
    }
}

/// escape_tag escapes RediSearch TAG punctuation so company IDs, codes and QR strings match literally.
fn escape_tag(s: &str) -> String {
    let mut b = String::with_capacity(s.len() + 8);
    for r in s.chars() {
        // A control character cannot be escaped there and is in no code or name, so it is left out.
        if r.is_ascii_control() {
            continue;
        }
        if r.is_ascii() && !r.is_ascii_alphanumeric() {
            b.push('\\');
        }
        b.push(r);
    }
    b
}

/// MAX_TEXT is the most of a record's text that is searched, in bytes, and MAX_WORDS how many different words: every record of
/// every company lies in Redis's RAM, where a word that nobody else uses takes far more than its letters (WORD_COST).
const MAX_TEXT: usize = 20_000;
const MAX_WORDS: usize = 600;
/// What a record takes in Redis beside its text, and what each word new to the index takes, in bytes, as measured.
const RECORD_COST: i64 = 1000;
const WORD_COST: i64 = 270;
/// Past FULL hundredths of Redis's memory companies go out of the index, until those left take at most EASED of it. The rest is
/// for the kept answers and statistics, and for what is written meanwhile. The room is looked at each EVERY bytes written.
const FULL: i64 = 70;
const EASED: i64 = 50;
const EVERY: i64 = 16 << 20;
/// OUT_FOR is how long a company stays out of the index, in seconds.
const OUT_FOR: i64 = 24 * 3600;

/// PUT_LUA writes a record's hash and counts its size for its company; 0 when the company is out of the index.
/// KEYS: the record, the sizes, those out. ARGV: the company, the size, the hash's fields and values.
const PUT_LUA: &str = r"
if redis.call('HEXISTS', KEYS[3], ARGV[1]) == 1 then return 0 end
local was = tonumber(redis.call('HGET', KEYS[1], 'size') or '0')
redis.call('HSET', KEYS[1], 'tid', ARGV[1], 'size', ARGV[2], unpack(ARGV, 3))
redis.call('HINCRBY', KEYS[2], ARGV[1], tonumber(ARGV[2]) - was)
return 1
";
/// TAKE_LUA deletes a record's hash and takes its size off its company's. KEYS: the record, the sizes.
const TAKE_LUA: &str = r"
local was = redis.call('HMGET', KEYS[1], 'tid', 'size')
redis.call('DEL', KEYS[1])
if was[1] and was[2] and redis.call('HINCRBY', KEYS[2], was[1], -tonumber(was[2])) <= 0 then redis.call('HDEL', KEYS[2], was[1]) end
return 1
";
/// OUT_LUA notes since when a company is out of the index. A full Redis refuses a script's first write when it could take memory, so
/// a delete goes first. KEYS: those out. ARGV: the company, the time.
const OUT_LUA: &str = "redis.call('HDEL', KEYS[1], ARGV[1]) return redis.call('HSET', KEYS[1], ARGV[1], ARGV[2])";

/// few_words cuts a text before the word that would be one more than most different ones, and says how many it has.
fn few_words(text: &str, most: usize) -> (&str, usize) {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut at = 0;
    for part in text.split_inclusive(|c: char| !c.is_alphanumeric()) {
        let word = part.trim_end_matches(|c: char| !c.is_alphanumeric());
        if !word.is_empty() && !seen.contains(word) {
            if seen.len() == most {
                return (&text[..at], most);
            }
            seen.insert(word);
        }
        at += part.len();
    }
    (text, seen.len())
}

/// record_text is what a record is found by: its names, codes and details, its phones (also as bare digits), its
/// lines' descriptions and racks, a rack's products and a product's stock groups.
fn record_text(r: &Record) -> String {
    let mut parts: Vec<&str> = vec![
        &r.name, &r.name, &r.customer_name, &r.customer_name, &r.business_name, &r.code, &r.category, r.metal.as_str(), &r.purity, &r.hsn, &r.email, &r.gstin, &r.username, &r.method, &r.address,
        &r.city, &r.kind_type, &r.status, &r.date, &r.notes,
    ];
    if r.qr_code != r.code {
        parts.push(&r.qr_code);
    }
    let digits: Vec<String> = r.phones.iter().map(|p| p.chars().filter(|c| c.is_ascii_digit()).collect()).collect();
    for (p, d) in r.phones.iter().zip(&digits) {
        parts.push(p);
        parts.push(d);
    }
    for l in &r.lines {
        parts.push(&l.description);
        parts.push(&l.rack_name);
    }
    for i in &r.rack_items {
        parts.push(&i.product_name);
    }
    for g in &r.stock_groups {
        parts.push(&g.name);
    }
    parts.push(&r.group);
    let mut text = parts.join(" ");
    text.truncate(text.floor_char_boundary(MAX_TEXT));
    text
}

/// send runs a pipeline of PUT_LUA and TAKE_LUA; false when a record's company is out of the index.
async fn send(a: &A, p: &redis::Pipeline) -> anyhow::Result<bool> {
    match run_pipe(a, p, 5).await {
        Ok(v) => Ok(!v.contains(&RV::Int(0))),
        Err(e) => {
            if e.to_string().contains("OOM") {
                // Full to the last byte, it takes no more records but still finds them: room is made now, and the company of these is
                // resynced later.
                index(a).wrote.store(EVERY, Ordering::Relaxed);
                ease(a, 0).await;
            } else {
                index(a).failed();
            }
            Err(e)
        }
    }
}

/// upsert writes records as compact Redis hashes, in one pipeline round trip for all but the longest. False when the company of
/// one of them is out of the index, which then holds nothing of it.
async fn upsert(a: &A, rows: &[Record]) -> anyhow::Result<bool> {
    let ix = index(a);
    if ix.resting() {
        return Err(SearchDown.into());
    }
    let _g = ix.gate.read().await;
    let stamp = ix.stamp.load(Ordering::Relaxed);
    let mut p = redis::pipe();
    let (mut ops, mut wrote, mut held) = (0, 0, true);
    for r in rows {
        if r.id.len() != 36 || uuid::Uuid::parse_str(&r.id).is_err() {
            continue;
        }
        let key = format!("{}{}", ix.prefix, r.id);
        let txt = record_text(r);
        let txt = txt.trim().to_lowercase();
        let (txt, words) = few_words(&txt, MAX_WORDS);
        if r.is_delete || r.is_settle || txt.is_empty() {
            p.cmd("EVAL").arg(TAKE_LUA).arg(2).arg(&key).arg(&ix.sizes);
            ops += 1;
            continue;
        }
        let size = RECORD_COST + txt.len() as i64 + WORD_COST * words as i64;
        let name = [&r.name, &r.customer_name, &r.business_name].into_iter().find(|s| !s.is_empty()).map(|s| s.trim()).unwrap_or("");
        p.cmd("EVAL")
            .arg(PUT_LUA)
            .arg(3)
            .arg(&key)
            .arg(&ix.sizes)
            .arg(&ix.out)
            .arg(&r.tenant_id)
            .arg(size)
            .arg("kind")
            .arg(&r.kind)
            .arg("code")
            .arg(r.code.trim().to_lowercase())
            .arg("qr")
            .arg(r.qr_code.trim().to_lowercase())
            .arg("name")
            .arg(name)
            .arg("txt")
            .arg(txt)
            .arg("sync")
            .arg(stamp);
        (ops, wrote) = (ops + 1, wrote + size);
        if wrote >= EVERY {
            held &= send(a, &p).await?;
            ease(a, wrote).await;
            (p, ops, wrote) = (redis::pipe(), 0, 0);
        }
    }
    if ops > 0 {
        held &= send(a, &p).await?;
        ease(a, wrote).await;
    }
    Ok(held)
}

/// ease keeps room in Redis: when it is nearly full and the records take most of it, the companies whose records take the most go
/// out of the index, until the others' take at most half of the memory. wrote is how much was just written.
async fn ease(a: &A, wrote: i64) {
    let ix = index(a);
    if ix.wrote.fetch_add(wrote, Ordering::Relaxed) + wrote < EVERY {
        return;
    }
    ix.wrote.store(0, Ordering::Relaxed);
    let eased = async {
        let info = value_str(&run_cmd(a, redis::cmd("INFO").arg("memory"), 5).await?).unwrap_or_default();
        let read = |name: &str| info.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix(':')?.trim().parse::<i64>().ok()).unwrap_or(0);
        let (used, most) = (read("used_memory"), read("maxmemory"));
        if most == 0 || used < most / 100 * FULL {
            return Ok(());
        }
        // The counted sizes are looked at too: memory filled with kept answers makes room by itself (volatile-lru), and that of
        // records just taken out comes back only within a minute.
        let mut sizes = counts(a, &ix.sizes).await?;
        let mut all: i64 = sizes.iter().map(|x| x.1).sum();
        if all < most / 100 * FULL {
            return Ok(());
        }
        sizes.sort_unstable_by_key(|x| std::cmp::Reverse(x.1));
        for (tid, size) in sizes {
            if all <= most / 100 * EASED {
                break;
            }
            tracing::warn!("search: Redis is {} of {} MB full; company {tid} with {} MB of records is searched in MongoDB for a day", used >> 20, most >> 20, size >> 20);
            // Noted first, so that nothing more of it is written while it is deleted.
            run_cmd(a, redis::cmd("EVAL").arg(OUT_LUA).arg(1).arg(&ix.out).arg(&tid).arg(unix()), 5).await?;
            delete_by_query(a, &format!("@tid:{{{}}}", escape_tag(&tid))).await?;
            all -= size;
        }
        anyhow::Ok(())
    };
    if let Err(e) = eased.await {
        tracing::warn!("search: making room in Redis failed: {e}");
    }
}

/// let_in tries the companies again that have been out of the index for a day: their records are written anew, and those that
/// still take too much go out once more.
async fn let_in(a: &A) {
    let ix = index(a);
    let Ok(out) = counts(a, &ix.out).await else { return };
    for (tid, since) in out {
        if unix() - since >= OUT_FOR && run_cmd(a, redis::cmd("HDEL").arg(&ix.out).arg(&tid), 5).await.is_ok() {
            search_dirty(a, &[tid]).await;
        }
    }
}

/// leave_main takes the search copy out of the Redis of the sessions, where it was until v2.22, once it has one of its own. Most
/// starts find nothing left to take out.
pub async fn leave_main(a: &A) {
    if index(a).off || a.cfg.redis_bulk_addr.is_empty() {
        return;
    }
    let ix = index(a);
    let Some(mut c) = a.kv.pick() else { return };
    // An index that is not there is what is wanted.
    let _ = tokio::time::timeout(Duration::from_secs(10), redis::cmd("FT.DROPINDEX").arg(&ix.idx_name).query_async::<RV>(&mut c)).await;
    let Ok(mut keys) = a.kv.scan_keys(&format!("{}*", ix.prefix)).await else { return };
    let n = keys.len();
    keys.extend([ix.sizes.clone(), ix.out.clone()]);
    for part in keys.chunks(1000) {
        if let Err(e) = a.kv.one(Op::Del(part.to_vec())).await {
            tracing::warn!("search: the old copy in the main Redis is left for the next start: {e}");
            return;
        }
    }
    if n > 0 {
        tracing::info!("search: the old copy of {n} records left the main Redis");
    }
}

/// gave_up says from an FT.INFO whether RediSearch gave the index up. It does when the memory runs full while it reads the records
/// again, as after a restart: from then on it takes no new record, and searches would miss them without a word.
fn gave_up(info: &RV) -> bool {
    match info {
        RV::Array(v) => v.iter().any(gave_up),
        RV::Map(m) => m.iter().any(|(_, v)| gave_up(v)),
        v => value_str(v).as_deref() == Some("OOM failure"),
    }
}

/// still_reads says from an FT.INFO whether the index is still reading the records that were there before it.
fn still_reads(info: &RV) -> bool {
    let is = |k: &RV, v: &RV| value_str(k).as_deref() == Some("indexing") && value_score(v) == Some(1.0);
    match info {
        RV::Array(v) => v.as_chunks::<2>().0.iter().any(|[k, x]| is(k, x)),
        RV::Map(m) => m.iter().any(|(k, v)| is(k, v)),
        _ => false,
    }
}

/// value_str reads a reply's text.
fn value_str(v: &RV) -> Option<String> {
    match v {
        RV::BulkString(b) => String::from_utf8(b.clone()).ok(),
        RV::SimpleString(s) => Some(s.clone()),
        RV::VerbatimString { text, .. } => Some(text.clone()),
        _ => None,
    }
}

/// value_score reads a score, sent as text on RESP2 and as a number on RESP3.
fn value_score(v: &RV) -> Option<f64> {
    match v {
        RV::Double(f) => Some(*f),
        RV::Int(n) => Some(*n as f64),
        _ => value_str(v).and_then(|s| s.parse().ok()),
    }
}

/// parse_ft reads FT.SEARCH's keys (with strip taken off) and scores, on RESP2 and RESP3.
fn parse_ft(raw: &RV, strip: &str) -> (Vec<String>, Vec<f64>) {
    let trim = |k: String| if strip.is_empty() { k } else { k.strip_prefix(strip).map(str::to_string).unwrap_or(k) };
    match raw {
        RV::Map(m) => {
            let results = m.iter().find(|(k, _)| value_str(k).as_deref() == Some("results")).map(|(_, v)| v);
            let (mut ids, mut scores) = (Vec::new(), Vec::new());
            if let Some(RV::Array(items)) = results {
                for item in items {
                    let RV::Map(fields) = item else { continue };
                    let get = |name: &str| fields.iter().find(|(k, _)| value_str(k).as_deref() == Some(name)).map(|(_, v)| v);
                    let Some(id) = get("id").and_then(value_str).filter(|s| !s.is_empty()) else { continue };
                    ids.push(trim(id));
                    if let Some(s) = get("score") {
                        scores.push(value_score(s).unwrap_or(0.0));
                    }
                }
            }
            (ids, scores)
        }
        RV::Array(r) if r.len() > 1 => {
            let has_scores = r.len() >= 3 && value_score(&r[2]).is_some() && !matches!(&r[2], RV::Array(_));
            let step = if has_scores { 2 } else { 1 };
            let (mut ids, mut scores) = (Vec::new(), Vec::new());
            let mut i = 1;
            while i < r.len() {
                if let Some(id) = value_str(&r[i]).filter(|s| !s.is_empty()) {
                    ids.push(trim(id));
                    if has_scores && i + 1 < r.len() {
                        scores.push(value_score(&r[i + 1]).unwrap_or(0.0));
                    }
                }
                i += step;
            }
            (ids, scores)
        }
        _ => (Vec::new(), Vec::new()),
    }
}

/// delete_by_query deletes the matching hashes in batches of 1,000.
async fn delete_by_query(a: &A, query: &str) -> anyhow::Result<()> {
    let ix = index(a);
    loop {
        let res = match run_cmd(a, redis::cmd("FT.SEARCH").arg(&ix.idx_name).arg(query).arg("NOCONTENT").arg("LIMIT").arg("0").arg("1000"), 10).await {
            Ok(r) => r,
            Err(e) => {
                ix.failed();
                return Err(e);
            }
        };
        let (ids, _) = parse_ft(&res, "");
        if ids.is_empty() {
            return Ok(());
        }
        let mut p = redis::pipe();
        for k in &ids {
            p.cmd("EVAL").arg(TAKE_LUA).arg(2).arg(k).arg(&ix.sizes);
        }
        if let Err(e) = run_pipe(a, &p, 10).await {
            ix.failed();
            return Err(e);
        }
        if ids.len() < 1000 {
            return Ok(());
        }
    }
}

/// prune deletes what a sync stamped before stamp did not write again: records gone since.
async fn prune(a: &A, stamp: i64, tid: &str) -> anyhow::Result<()> {
    let mut query = format!("@sync:[-inf ({stamp}]");
    if !tid.is_empty() {
        query = format!("@tid:{{{}}} {query}", escape_tag(tid));
    }
    delete_by_query(a, &query).await
}

/// drop_company takes a deleted company's records out of the index.
pub async fn drop_company(a: &A, tid: &str) -> anyhow::Result<()> {
    let ix = index(a);
    if ix.off {
        return Ok(());
    }
    if ix.resting() {
        ix.stale.store(true, Ordering::Relaxed);
        return Err(SearchDown.into());
    }
    let r = delete_by_query(a, &format!("@tid:{{{}}}", escape_tag(tid))).await;
    if r.is_err() {
        ix.stale.store(true, Ordering::Relaxed);
    }
    let _ = run_cmd(a, redis::cmd("HDEL").arg(&ix.out).arg(tid), 5).await;
    r
}

/// build_search_terms makes RediSearch clauses of a search's words: prefixes, and fuzzy matches for longer words.
fn build_search_terms(text: &str) -> Vec<String> {
    let mut clauses = Vec::new();
    let mut seen = HashSet::new();
    for w in text.to_lowercase().split(|r: char| !r.is_alphanumeric()) {
        if w.is_empty() || !seen.insert(w.to_string()) {
            continue;
        }
        let n = w.chars().count();
        // Longer words forgive one wrong letter; short ones match as typed or as the start of a word, so a search
        // does not find records by a stray letter.
        clauses.push(match n {
            7.. => format!("({w}*|%{w}%)"),
            2..=6 => format!("{w}*"),
            _ => w.to_string(),
        });
        if clauses.len() >= 12 {
            break;
        }
    }
    clauses
}

/// search finds a company's records (of one kind, or of every kind) in RediSearch, best first, keeping the matches
/// that score at least a quarter of the best.
async fn search(a: &A, tid: &str, kind: &str, text: &str, limit: i64) -> anyhow::Result<Vec<String>> {
    let ix = index(a);
    if ix.resting() {
        return Err(SearchDown.into());
    }
    let terms = build_search_terms(text);
    let clean = text.trim().to_lowercase();
    if terms.is_empty() && clean.is_empty() {
        return Ok(Vec::new());
    }
    // A company out of the index has nothing in it: MongoDB answers for it.
    match run_cmd(a, redis::cmd("HEXISTS").arg(&ix.out).arg(tid), 1).await {
        Ok(RV::Int(1)) => return Err(SearchDown.into()),
        Ok(_) => {}
        Err(e) => {
            ix.failed();
            return Err(e);
        }
    }
    let mut filter = format!("@tid:{{{}}}", escape_tag(tid));
    if !kind.is_empty() {
        filter += &format!(" @kind:{{{}}}", escape_tag(kind));
    }
    let mut parts = Vec::new();
    if clean.chars().any(char::is_alphanumeric) && !clean.contains([' ', '\t', '\r', '\n']) {
        let esc = escape_tag(&clean);
        parts.push(format!("@code:{{{esc}}}"));
        parts.push(format!("@qr:{{{esc}}}"));
    }
    if !terms.is_empty() {
        // Every word must match (RediSearch intersects words separated by a space), in any order: "milan chain 1
        // line 24m" finds "24m 1 Line Milan Chain", and one word in common no longer brings every record.
        let joined = terms.join(" ");
        parts.push(format!("@name:({joined})"));
        parts.push(format!("@txt:({joined})"));
    }
    if parts.is_empty() {
        return Ok(Vec::new());
    }
    let query = format!("{filter} ({})", parts.join(" | "));
    let res = match run_cmd(a, redis::cmd("FT.SEARCH").arg(&ix.idx_name).arg(&query).arg("NOCONTENT").arg("WITHSCORES").arg("LIMIT").arg("0").arg(limit.to_string()).arg("DIALECT").arg("2"), 2).await {
        Ok(r) => r,
        Err(e) => {
            // The index rests, for every company, when Redis does not answer. An answer that refuses this one query says
            // nothing about the next.
            if e.downcast_ref::<redis::RedisError>().is_none_or(|r| r.is_io_error() || r.is_connection_dropped() || r.is_timeout()) {
                ix.failed();
            }
            return Err(e);
        }
    };
    let (ids, scores) = parse_ft(&res, &ix.prefix);
    if ids.is_empty() {
        return Ok(ids);
    }
    if scores.len() == ids.len() && scores[0] > 0.0 {
        let least = scores[0] * 0.25;
        return Ok(ids.into_iter().zip(scores).filter(|(_, s)| *s >= least).map(|(id, _)| id).collect());
    }
    Ok(ids)
}

fn dirty_key(a: &A) -> String {
    format!("annexprime:{}:search-dirty", a.cfg.database)
}

/// search_dirty queues companies for a resync of their records.
async fn search_dirty(a: &A, tids: &[String]) {
    let mut members: Vec<String> = Vec::new();
    for t in tids {
        if !t.is_empty() && !members.contains(t) {
            members.push(t.clone());
        }
    }
    if members.is_empty() {
        return;
    }
    if a.kv.run(vec![Op::SAdd(dirty_key(a), members)]).await.is_err() {
        index(a).stale.store(true, Ordering::Relaxed);
    }
}

fn tids_of(rows: &[Record]) -> Vec<String> {
    rows.iter().map(|r| r.tenant_id.clone()).collect()
}

/// sync_kind writes a company's live records of one kind to the index, a page at a time. False: the company is out of the index,
/// and the rest need not be read.
async fn sync_kind(a: &A, kind: &str, tid: &str, total: &mut usize) -> anyhow::Result<bool> {
    let filter = live_scope(tid);
    let mut after = String::new();
    loop {
        let (mut rows, next) = page_after(a, kind, &filter, &after, 500).await.map_err(|_| anyhow::anyhow!("reading {kind} failed"))?;
        if rows.is_empty() {
            return Ok(true);
        }
        with_names(a, &mut rows).await;
        if !upsert(a, &rows).await? {
            return Ok(false);
        }
        *total += rows.len();
        if next.is_empty() {
            return Ok(true);
        }
        after = next;
    }
}

/// sorted_kinds are the record kinds in name order.
fn sorted_kinds() -> Vec<&'static str> {
    let mut k: Vec<&str> = KINDS.iter().map(|(k, _)| *k).collect();
    k.sort();
    k
}

/// sync_company writes every live record of a company; the caller holds the sync lock.
async fn sync_company(a: &A, tid: &str, total: &mut usize) -> anyhow::Result<()> {
    for kind in sorted_kinds() {
        if !sync_kind(a, kind, tid, total).await.map_err(|e| anyhow::anyhow!("syncing {kind} of {tid}: {e}"))? {
            break;
        }
    }
    Ok(())
}

/// sync_search_index makes sure the index exists and, when it was just made or went stale, writes every live record
/// to it and deletes what is gone; otherwise it only resyncs the companies queued.
pub async fn sync_search_index(a: &A) {
    let ix = index(a);
    if ix.off {
        tracing::info!("search: Redis 8.12 RediSearch is off (USE_REDIS=no), using MongoDB search");
        return;
    }
    let Ok(_lock) = ix.syncing.try_lock() else {
        ix.stale.store(true, Ordering::Relaxed);
        return;
    };
    let made = match ensure(a).await {
        Ok(m) => m,
        Err(e) => {
            ix.failed();
            ix.stale.store(true, Ordering::Relaxed);
            tracing::warn!("search: Redis 8.12 RediSearch unavailable, using MongoDB search: {e}");
            return;
        }
    };
    if !made && !ix.stale.load(Ordering::Relaxed) && matches!(a.db.collection("meta").count(doc! {"_id": SEARCH_SYNC_META}).await, Ok(n) if n > 0) {
        drop(_lock);
        heal_dirty(a).await;
        return;
    }
    ix.stale.store(false, Ordering::Relaxed);
    let stamp = ix.next_stamp().await;
    let mut total = 0usize;
    let companies = match col(a, "companies").find(doc! {}, FindOpts::new().projection(doc! {"_id": 1})).await {
        Ok(c) => c,
        Err(e) => {
            ix.stale.store(true, Ordering::Relaxed);
            tracing::warn!("search: listing companies failed: {e}");
            return;
        }
    };
    for co in companies {
        let tid = co.get_str("_id").unwrap_or_default().to_string();
        if let Err(e) = sync_company(a, &tid, &mut total).await {
            ix.stale.store(true, Ordering::Relaxed);
            tracing::warn!("search: syncing to Redis failed: {e}");
            return;
        }
    }
    // A new index is still reading the records that were there before it, and finds those gone since only when it is done.
    for _ in 0..if made { 120 } else { 0 } {
        match run_cmd(a, redis::cmd("FT.INFO").arg(&ix.idx_name), 5).await {
            Ok(info) if still_reads(&info) => tokio::time::sleep(Duration::from_millis(500)).await,
            _ => break,
        }
    }
    if let Err(e) = prune(a, stamp, "").await {
        ix.stale.store(true, Ordering::Relaxed);
        tracing::warn!("search: pruning old records from Redis failed: {e}");
        return;
    }
    let _ = a.db.collection("meta").upsert_one(doc! {"_id": SEARCH_SYNC_META}, doc! {"$set": {"at": now().bson(), "n": total as i64}}).await;
    tracing::info!("search: {total} records synced to Redis 8.12 RediSearch");
}

/// heal_dirty resyncs the companies whose updates failed, twenty at a time, while RediSearch answers.
async fn heal_dirty(a: &A) {
    while !index(a).resting() {
        let tids = match a.kv.run(vec![Op::SPop(dirty_key(a), 20)]).await {
            Ok(v) => v.into_iter().next().map(|x| x.strings()).unwrap_or_default(),
            Err(_) => return,
        };
        if tids.is_empty() {
            return;
        }
        for tid in tids {
            resync_company(a, &tid).await;
        }
    }
}

/// resync_company writes a company's live records again and deletes its records gone since.
pub async fn resync_company(a: &A, tid: &str) {
    let ix = index(a);
    if ix.off {
        return;
    }
    let _lock = ix.syncing.lock().await;
    if ix.resting() {
        search_dirty(a, &[tid.to_string()]).await;
        return;
    }
    let stamp = ix.next_stamp().await;
    let mut total = 0;
    if let Err(e) = sync_company(a, tid, &mut total).await {
        search_dirty(a, &[tid.to_string()]).await;
        tracing::warn!("search: {e}");
        return;
    }
    if let Err(e) = prune(a, stamp, tid).await {
        search_dirty(a, &[tid.to_string()]).await;
        tracing::warn!("search: pruning old records of {tid} from Redis failed: {e}");
    }
}

/// heal_loop resyncs every five minutes: the whole index when it went stale, else the companies queued.
pub async fn heal_loop(a: A) {
    if index(&a).off {
        return;
    }
    let mut tick = tokio::time::interval(Duration::from_secs(300));
    tick.tick().await;
    loop {
        tokio::select! {
            _ = a.quit.cancelled() => return,
            _ = tick.tick() => {}
        }
        let ix = index(&a);
        if ix.resting() {
            continue;
        }
        // An index that is gone or given up is made anew too (ensure).
        let whole = matches!(run_cmd(&a, redis::cmd("FT.INFO").arg(&ix.idx_name), 5).await, Ok(info) if !gave_up(&info));
        if !whole || ix.stale.load(Ordering::Relaxed) {
            sync_search_index(&a).await;
        } else {
            let_in(&a).await;
            heal_dirty(&a).await;
        }
    }
}

/// enqueue sends saved records to the index's worker, after the request; a full queue marks their companies for a
/// resync instead.
pub fn enqueue(a: &A, rows: Vec<Record>) {
    let ix = index(a);
    if ix.off || rows.is_empty() {
        return;
    }
    if let Err(e) = ix.q.try_send(rows) {
        let rows = match e {
            mpsc::error::TrySendError::Full(r) | mpsc::error::TrySendError::Closed(r) => r,
        };
        tracing::warn!("search: the queue is full; {} records wait for their companies' resync", rows.len());
        let a2 = a.clone();
        tokio::spawn(async move { search_dirty(&a2, &tids_of(&rows)).await });
    }
}

/// enqueue_ext is enqueue for the older modules, which hand over a stored document.
pub fn enqueue_ext(kind: &str, d: &Document) {
    if let Some(a) = super::live::app() {
        let mut r: Record = crate::m::from_doc(d.clone()).unwrap_or_default();
        if r.id.is_empty() {
            return;
        }
        r.kind = kind.to_string();
        enqueue(&a, vec![r]);
    }
}

/// worker writes queued records to the index, with their names.
pub async fn worker(a: A) {
    let ix = index(&a);
    let Some(mut rx) = ix.rx.lock().take() else { return };
    while let Some(mut rows) = rx.recv().await {
        if ix.resting() {
            search_dirty(&a, &tids_of(&rows)).await;
            continue;
        }
        // Each command to Redis has a limit of its own. This one leaves time to take a large company out of the index (ease).
        let done = tokio::time::timeout(Duration::from_secs(30), async {
            with_names(&a, &mut rows).await;
            upsert(&a, &rows).await
        })
        .await;
        let failed = match done {
            Ok(Ok(_)) => continue,
            Ok(Err(e)) => e.to_string(),
            Err(_) => "it took too long".to_string(),
        };
        search_dirty(&a, &tids_of(&rows)).await;
        tracing::warn!("search: Redis index update failed ({failed}); company queued for resync");
    }
}

const QR_KINDS: [&str; 2] = ["products", "racks"];

/// NAMED_KINDS are the records found by a name, whose spelling a search forgives (nearest).
const NAMED_KINDS: [&str; 4] = ["customers", "products", "racks", "employees"];

/// words_of are a text's words, lower case, as chars.
fn words_of(text: &str) -> Vec<Vec<char>> {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(|w| w.chars().collect()).collect()
}

/// edits is how many letters change one word into the other (Levenshtein).
fn edits(a: &[char], b: &[char]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            cur[j + 1] = (prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + usize::from(ca != cb));
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// near is how near a text is to a search's words, 0 to 1, as the app measures it (types.ts, nearness): a word the
/// text holds counts in full, any other by the start of the text's nearest word, the share of its letters left
/// unchanged; the words' average.
fn near(searched: &[Vec<char>], text: &str) -> f64 {
    if searched.is_empty() {
        return 1.0;
    }
    let hay = text.to_lowercase();
    let words = words_of(text);
    let sum: f64 = searched
        .iter()
        .map(|w| {
            if hay.contains(&w.iter().collect::<String>()) {
                return 1.0;
            }
            words.iter().map(|t| {
                let cut = &t[..t.len().min(w.len() + 1)];
                1.0 - edits(w, cut) as f64 / w.len().max(cut.len()) as f64
            }).fold(0.0, f64::max)
        })
        .sum();
    sum / searched.len() as f64
}

/// nearest finds the named records nearest a search, for one the other ways found too few by: a misspelt name, a
/// letter missing or swapped. Each kind's newest 4,000 names, codes and QR codes are read within a time budget and
/// measured by near; those at least 60% near come back whole, nearest first, at most want of them, none of skip.
async fn nearest(a: &A, searched: &[&str], base: &Document, q: &str, want: usize, skip: &HashSet<String>) -> Result<Vec<Record>, crate::db::DbError> {
    let words = words_of(q);
    let kinds: Vec<&str> = searched.iter().copied().filter(|k| NAMED_KINDS.contains(k)).collect();
    if words.is_empty() || want == 0 || kinds.is_empty() {
        return Ok(Vec::new());
    }
    let reads = kinds.iter().map(|k| {
        let opts = FindOpts::new().sort(doc! {"c_at": -1}).limit(4000).projection(doc! {"name": 1, "code": 1, "qr": 1, "bus_n": 1});
        let (c, filter) = (col(a, k), base.clone());
        async move { tokio::time::timeout(Duration::from_millis(700), c.find(filter, opts)).await.ok().and_then(Result::ok).unwrap_or_default() }
    });
    let mut scored: Vec<(f64, String)> = Vec::new();
    for docs in futures::future::join_all(reads).await {
        for d in docs {
            let Ok(id) = d.get_str("_id") else { continue };
            if skip.contains(id) {
                continue;
            }
            let text = ["name", "code", "qr", "bus_n"].iter().filter_map(|f| d.get_str(f).ok()).collect::<Vec<_>>().join(" ");
            let n = near(&words, &text);
            // At least 60% near: a looser match finds records by a stray letter or two.
            if n >= 0.6 {
                scored.push((n, id.to_string()));
            }
        }
    }
    scored.sort_by(|x, y| y.0.total_cmp(&x.0));
    scored.truncate(want);
    if scored.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<&str> = scored.iter().map(|(_, id)| id.as_str()).collect();
    let mut rows = find_in(a, &kinds, base, |_| doc! {"_id": {"$in": &ids}}, 0, Some(Duration::from_millis(600))).await?;
    let order: HashMap<&str, usize> = ids.iter().enumerate().map(|(i, id)| (*id, i)).collect();
    rows.sort_by_key(|r| order.get(r.id.as_str()).copied().unwrap_or(usize::MAX));
    Ok(rows)
}

/// close_to is the records of a kind that come near a search nothing holds as it was typed (pages.rs): what the index forgives a
/// letter for, then the named records spelt nearest to it. Their IDs, the best first.
pub(super) async fn close_to(a: &A, tid: &str, kind: &str, q: &str) -> Vec<String> {
    let mut ids = match tokio::time::timeout(Duration::from_millis(1500), search(a, tid, kind, q, 60)).await {
        Ok(found) => found.unwrap_or_default(),
        Err(_) => {
            // Too slow for everybody: the next ones do not wait for it.
            index(a).failed();
            Vec::new()
        }
    };
    if ids.len() < 12 {
        let have: HashSet<String> = ids.iter().cloned().collect();
        ids.extend(nearest(a, &[kind], &live_scope(tid), q, 12 - ids.len(), &have).await.unwrap_or_default().into_iter().map(|r| r.id));
    }
    ids
}

/// find_in reads matching live records of the kinds searched, at once, newest first; limit 0 reads them all. With a
/// budget a kind that runs out of time counts as no matches.
async fn find_in<F: Fn(&str) -> Document>(a: &A, searched: &[&str], base: &Document, extra: F, limit: i64, budget: Option<Duration>) -> Result<Vec<Record>, crate::db::DbError> {
    let reads = searched.iter().map(|k| {
        let mut opts = FindOpts::new().sort(doc! {"c_at": -1});
        if limit > 0 {
            opts = opts.limit(limit);
        }
        let filter = merge(base, extra(k));
        async move {
            let read = find_records(a, k, filter, opts);
            match budget {
                None => read.await,
                Some(b) => match tokio::time::timeout(b, read).await {
                    Ok(Err(e)) if e.is_timeout() => Ok(Vec::new()),
                    Ok(r) => r,
                    Err(_) => Ok(Vec::new()),
                },
            }
        }
    });
    let mut rows = Vec::new();
    for found in futures::future::join_all(reads).await {
        rows.extend(found?);
    }
    if limit > 0 {
        rows.sort_by_key(|x| std::cmp::Reverse(x.created_at.ms()));
        rows.truncate(limit as usize);
    }
    Ok(rows)
}

/// search_records: GET /search?q&kind combines exact QR and code lookups (MongoDB's index) with RediSearch's
/// BM25/fuzzy search, and a MongoDB scan of the text, within a time budget, when those find too few; the named records
/// nearest what was typed (nearest) fill what is still missing.
pub async fn search_records(a: A, c: Ctx) -> Res {
    let limit = list_limit(&c, 60)?;
    let (q, kind) = (c.query("q").trim().to_string(), c.query("kind").to_string());
    if q.is_empty() || q.len() > 100 {
        return Err(fail(400, "Enter a search of up to 100 characters"));
    }
    if !kind.is_empty() && !known_kind(&kind) {
        return Err(fail(404, "Unknown module"));
    }
    if !kind.is_empty() {
        require_read(&c, &kind)?;
    }
    let tid = c.tenant().to_string();
    let base = live_scope(&tid);
    let role = c.actor().role.clone();
    let searched: Vec<&str> = if kind.is_empty() { sorted_kinds().into_iter().filter(|k| super::guard::can_read(&role, k)).collect() } else { vec![kind.as_str()] };
    let rs = {
        let (a2, tid2, kind2, q2) = (a.clone(), tid.clone(), kind.clone(), q.clone());
        tokio::spawn(async move {
            match tokio::time::timeout(Duration::from_millis(1500), search(&a2, &tid2, &kind2, &q2, limit.max(30))).await {
                Ok(r) => r,
                Err(_) => {
                    // Too slow for everybody: the next ones do not wait for it.
                    index(&a2).failed();
                    Err(anyhow::anyhow!("search timed out"))
                }
            }
        })
    };
    let exact = find_in(&a, &searched, &base, |k| if QR_KINDS.contains(&k) { doc! {"$or": [{"qr": &q}, {"code": &q}]} } else { doc! {"code": &q} }, 0, None).await?;
    let mut engine = "redis";
    let mut rank: HashMap<String, usize> = HashMap::new();
    let mut similar = Vec::new();
    let hit = rs.await.unwrap_or_else(|e| Err(anyhow::anyhow!("search stopped: {e}")));
    let ids = match &hit {
        Ok(ids) => ids.clone(),
        Err(e) => {
            if !e.is::<SearchDown>() {
                tracing::warn!("search: Redis 8.12 RediSearch failed, using MongoDB fallback: {e}");
            }
            engine = "mongodb";
            Vec::new()
        }
    };
    if hit.is_ok() && !ids.is_empty() {
        for (i, id) in ids.iter().enumerate() {
            rank.insert(id.clone(), i + 1);
        }
        similar = find_in(&a, &searched, &base, |_| doc! {"_id": {"$in": &ids}}, 0, None).await?;
        similar.sort_by_key(|r| rank.get(&r.id).copied().unwrap_or(0));
    }
    // MongoDB's scan of the text runs only when RediSearch failed or found fewer than asked for.
    let mut literal = Vec::new();
    if hit.is_err() || ((exact.len() + similar.len()) as i64) < limit {
        // The names of parties, products and racks are looked through within the same time as the scan below; past it the
        // records' own fields alone are searched.
        let or: Vec<Bson> = match tokio::time::timeout(Duration::from_millis(800), text_filter(&a, &tid, &q)).await {
            Ok(r) => r?,
            Err(_) => super::store::text_match(&q),
        };
        literal = find_in(&a, &searched, &base, |_| doc! {"$or": or.clone()}, limit.max(30), Some(Duration::from_millis(800))).await?;
    }
    // Nearest matches: when every way above found fewer than a screenful (12), the named records nearest what was typed
    // fill it, so a misspelt name still shows its record (the app dims those under 60% near).
    let have: HashSet<String> = exact.iter().chain(&similar).chain(&literal).map(|r| r.id.clone()).collect();
    let room = limit.clamp(0, 12) as usize;
    let mut close = Vec::new();
    if have.len() < room {
        close = nearest(&a, &searched, &base, &q, room - have.len(), &have).await.unwrap_or_default();
    }
    let text = q.to_lowercase();
    let named = |r: &Record| {
        let name = r.name.to_lowercase();
        if name.starts_with(&text) {
            0
        } else if name.contains(&text) {
            1
        } else {
            2
        }
    };
    let last = ids.len() + 1;
    literal.sort_by_key(|r| (named(r), rank.get(&r.id).copied().unwrap_or(last)));
    let mut rows: Vec<Record> = Vec::new();
    let mut seen = HashSet::new();
    for m in exact.into_iter().chain(similar).chain(literal).chain(close) {
        if (rows.len() as i64) < limit && seen.insert(m.id.clone()) {
            rows.push(m);
        }
    }
    with_names(&a, &mut rows).await;
    #[derive(Serialize)]
    struct Out<'x> {
        data: serde_json::Value,
        engine: &'x str,
        message: String,
    }
    // Products among them come without who makes their steps and what they are paid, for a role that does not read works.
    reply(200, &Out { data: super::rowjson::seen(&role, "products", &rows), engine, message: format!("{} matches", rows.len()) })
}
