//! Metal rates every minute, kept on the server for the statistics (v1.85; every five minutes before).
//!
//! Three sources are read at every minute:
//!   - Aadinath (adinathtrading.co.in) and Pritam (pritamspot.com): their live-rate pages run a Socket.IO v2 feed
//!     (Engine.IO 3). This module speaks its HTTP long-polling transport by hand: one handshake, the two "join" events
//!     their pages send, then polls until both the spot list (Gold and Silver futures, Gold Comex XAUUSD, Silver Comex
//!     XAGUSD, USD/INR spot, Platinum XPTUSD) and the bullion product list arrived. Pritam sends its lists as zlib
//!     binary attachments, which arrive base64 encoded (b64=1) and are inflated here.
//!   - Moneycontrol: the MCX Gold and Silver futures quote of the active contract (the expiry the master console keeps).
//!
//! The same for every company, so none of it has a tid, by design. In the statistics' data database:
//!
//!   metal_rates  _id "adinath|2026-12-22|1766390000000", src, day (IST), at (the minute, ms), is_trading (MCX was open),
//!                is_global (COMEX was open), px (each symbol's last price), pro (the dealer's own products: n name, m
//!                metal, b bid, a ask), exp. Every minute is stored, day and night: outside the trading hours, on a
//!                weekend or a holiday (calendar.rs) with is_trading false, so nothing reads a still price as a move.
//!                Every minute stays 60 days and every fifth one 400 (a TTL index drops a row at its exp time).
//!   price_days   _id "gold:2026-12-21", sym, day, o h l c (the first, highest, lowest and last price while its own
//!                market was open), n (the minutes seen). Kept for good; a day its market did not open has none.
//!
//! The last two days stay in RAM too, so the page draws today's chart without reading the database.
//! Units are the sources' own: Gold futures a 10 g, Silver futures a kg, Comex in US dollars an ounce, INR a dollar.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use base64::Engine;
use bson::{doc, Bson, Document};
use futures::TryStreamExt;
use rustc_hash::FxHashMap;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use tokio::sync::RwLock;

use super::calendar;
use crate::auth::{authenticate_actor, enforce_rate_limit};
use crate::general::book::{day_number, day_string, ist_day_of_millis, today_number, ymd_of_day};
use crate::general::handlers::AppState;
use crate::general::A;
use crate::commodities::mcx::{pick_active_expiry, MCX_USER_AGENT};
use crate::ops::ok_val;

/// A minute between two reads.
const EVERY_MS: i64 = 60_000;
/// Reads kept in RAM for each source: two days of minutes.
const RAM_KEEP: usize = 2 * 1440;
/// How long one minute's reads may take, so a slow source never holds the next minute up.
const READ_LIMIT: Duration = Duration::from_secs(45);
/// SOURCES are where the prices come from: two bullion dealers' feeds, and MCX's own through Moneycontrol.
const SOURCES: [&str; 3] = ["adinath", "pritam", "moneycontrol"];
/// The symbols every source's spot list is normalised to (lower case), and what the page calls them.
pub const SPOT_KEYS: [(&str, &str); 8] = [
    ("gold", "Gold futures"),
    ("silver", "Silver futures"),
    ("goldnext", "Gold next"),
    ("silvernext", "Silver next"),
    ("xauusd", "Gold Comex"),
    ("xagusd", "Silver Comex"),
    ("inrspot", "USD/INR spot"),
    ("xptusd", "Platinum (XPT/USD)"),
];

/// One source's bullion feed: its Socket.IO host, the Origin its page sends, and the event and room its page joins with.
struct Feed {
    src: &'static str,
    host: &'static str,
    origin: &'static str,
    client_event: &'static str,
    project: &'static str,
}

const FEEDS: [Feed; 2] = [
    Feed { src: "adinath", host: "starlineadmin.co.in:10001", origin: "https://www.adinathtrading.co.in", client_event: "Client", project: "adinathjewellers" },
    Feed { src: "pritam", host: "starlinebuild.co.in:10001", origin: "https://pritamspot.com", client_event: "client", project: "pritam" },
];

/// Tick is one minute's last prices of a source, in SPOT_KEYS' order (NaN where it had none), and whether MCX and the
/// world's market were open that minute.
#[derive(Clone, Copy)]
pub struct Tick {
    pub at: i64,
    pub mcx: bool,
    pub world: bool,
    px: [f64; SPOT_KEYS.len()],
}

/// The last two days' minutes of each source, newest last, and the whole newest snapshot of each (bid, ask, the day's high
/// and low, the dealer's products); read by the rates endpoint and by the statistics.
static RAM: LazyLock<RwLock<FxHashMap<&'static str, VecDeque<Tick>>>> = LazyLock::new(|| RwLock::new(FxHashMap::default()));
static LATEST: LazyLock<RwLock<FxHashMap<&'static str, Value>>> = LazyLock::new(|| RwLock::new(FxHashMap::default()));

/// When Moneycontrol last answered, and the time of MCX's last trade in that answer (ms): a day the calendar does not
/// know of (a halt, a holiday declared overnight) shows as a last trade that stays old.
static ASKED: AtomicI64 = AtomicI64::new(0);
static TRADED: AtomicI64 = AtomicI64::new(0);

/// A number as the feeds send it: "126881", 126881 or "--" (none).
fn num(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().replace(',', "").parse::<f64>().ok(),
        _ => None,
    }.filter(|x| x.is_finite())
}

/// The first of several field spellings that holds a number (the two feeds name fields differently).
fn pick(o: &Value, keys: &[&str]) -> Option<f64> {
    keys.iter().find_map(|k| num(o.get(*k)))
}

/// The spot list (Liverate / refProduct) as { symbol: {bid, ask, ltp, high, low, open, close} }.
fn spot_of(list: &Value) -> Map<String, Value> {
    let mut out = Map::new();
    for it in list.as_array().into_iter().flatten() {
        let sym = it.get("symbol").or_else(|| it.get("Name")).and_then(Value::as_str).unwrap_or("").to_lowercase();
        if !SPOT_KEYS.iter().any(|(k, _)| *k == sym) {
            continue;
        }
        let mut q = Map::new();
        for (field, keys) in [("bid", &["Bid", "bid"][..]), ("ask", &["Ask", "ask"]), ("ltp", &["LTP", "ltp"]), ("high", &["High", "high"]), ("low", &["Low", "low"]), ("open", &["Open", "open"]), ("close", &["Close", "close"])] {
            if let Some(v) = pick(it, keys) {
                q.insert(field.into(), json!(v));
            }
        }
        // A quote with no last price takes the middle of bid and ask, so every symbol has one figure to chart.
        if !q.contains_key("ltp") {
            if let (Some(b), Some(a)) = (q.get("bid").and_then(Value::as_f64), q.get("ask").and_then(Value::as_f64)) {
                q.insert("ltp".into(), json!((a + b) / 2.0));
            }
        }
        if !q.is_empty() {
            out.insert(sym, Value::Object(q));
        }
    }
    out
}

/// The bullion product list (Aadinath's message.Rate, Pritam's mainProduct) as [{name, metal, bid, ask, high, low}].
fn products_of(list: &Value) -> Vec<Value> {
    let arr = list.get("Rate").unwrap_or(list);
    let mut out = Vec::new();
    for it in arr.as_array().into_iter().flatten() {
        if it.get("IsDisplay").and_then(Value::as_str) == Some("False") || it.get("isView") == Some(&Value::Bool(false)) {
            continue;
        }
        let name = it.get("Symbol").or_else(|| it.get("name")).and_then(Value::as_str).unwrap_or("").trim().to_string();
        if name.is_empty() {
            continue;
        }
        let metal = it.get("Source").or_else(|| it.get("src")).and_then(Value::as_str).unwrap_or("").to_string();
        out.push(json!({
            "name": name, "metal": metal,
            "bid": pick(it, &["Bid", "bid", "buy"]), "ask": pick(it, &["Ask", "ask", "sell"]),
            "high": pick(it, &["High", "high"]), "low": pick(it, &["Low", "low"]),
        }));
    }
    out
}

/// Splits an Engine.IO 3 text payload ("<length>:<packet>…", length in characters) into its packets.
fn packets(body: &str) -> Vec<String> {
    let chars: Vec<char> = body.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let mut n = 0usize;
        let start = i;
        while i < chars.len() && chars[i].is_ascii_digit() {
            n = n.saturating_mul(10).saturating_add(chars[i].to_digit(10).unwrap_or(0) as usize);
            i += 1;
        }
        if i >= chars.len() || chars[i] != ':' || i == start {
            break;
        }
        i += 1;
        let end = i.saturating_add(n).min(chars.len());
        out.push(chars[i..end].iter().collect());
        i = end;
    }
    out
}

/// Inflates a zlib attachment (base64 text after "b4") into JSON.
fn inflate_json(b64: &str) -> Option<Value> {
    use std::io::Read;
    let raw = base64::engine::general_purpose::STANDARD.decode(b64.trim()).ok()?;
    let mut s = String::new();
    // A few KB can unpack to gigabytes: past 4 MB it is cut off, and what is left does not parse.
    flate2::read::ZlibDecoder::new(raw.as_slice()).take(4 << 20).read_to_string(&mut s).ok()?;
    serde_json::from_str(&s).ok()
}

/// feed_text is a feed's reply as text, of 1 MB at most.
async fn feed_text(res: reqwest::Response) -> anyhow::Result<String> {
    Ok(String::from_utf8_lossy(&super::market::read_up_to(res, 1 << 20).await?).into_owned())
}

/// Reads one snapshot from a bullion feed over Socket.IO polling: spot list and product list, or what arrived in 20 s.
async fn feed_snapshot(http: &reqwest::Client, f: &Feed) -> anyhow::Result<Value> {
    let base = format!("https://{}/socket.io/?EIO=3&transport=polling&b64=1", f.host);
    let get = |url: String| {
        http.get(url)
            .timeout(Duration::from_secs(15))
            .header("Origin", f.origin)
            .header("User-Agent", MCX_USER_AGENT)
            .send()
    };
    let hello = feed_text(get(base.clone()).await?).await?;
    let sid = hello
        .split("\"sid\":\"")
        .nth(1)
        .and_then(|s| s.split('"').next())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow::anyhow!("{}: no session id in the handshake", f.src))?
        .to_string();
    let url = format!("{base}&sid={sid}");
    let join = [format!("42[\"{}\",\"{}\"]", f.client_event, f.project), format!("42[\"room\",\"{}\"]", f.project)];
    let body: String = join.iter().map(|p| format!("{}:{p}", p.chars().count())).collect();
    http.post(&url)
        .timeout(Duration::from_secs(15))
        .header("Origin", f.origin)
        .header("User-Agent", MCX_USER_AGENT)
        .header("Content-Type", "text/plain;charset=UTF-8")
        .body(body)
        .send()
        .await?;
    let (mut spot, mut products) = (Map::new(), Vec::new());
    let mut pending = String::new();
    let until = tokio::time::Instant::now() + Duration::from_secs(20);
    while tokio::time::Instant::now() < until && (spot.is_empty() || products.is_empty()) {
        let Ok(resp) = get(url.clone()).await else { break };
        let Ok(text) = feed_text(resp).await else { break };
        for pk in packets(&text) {
            // A binary event ("451-[name, placeholder]") names the attachment that follows it ("b4<base64>").
            let (name, data) = if let Some(b64) = pk.strip_prefix("b4") {
                (std::mem::take(&mut pending), inflate_json(b64).unwrap_or(Value::Null))
            } else if let Some(rest) = pk.strip_prefix("451-") {
                pending = serde_json::from_str::<Value>(rest).ok().and_then(|a| a.get(0).and_then(Value::as_str).map(str::to_string)).unwrap_or_default();
                continue;
            } else if let Some(rest) = pk.strip_prefix("42") {
                let a: Value = serde_json::from_str(rest).unwrap_or(Value::Null);
                (a.get(0).and_then(Value::as_str).unwrap_or("").to_string(), a.get(1).cloned().unwrap_or(Value::Null))
            } else {
                continue;
            };
            match name.as_str() {
                "Liverate" | "refProduct" => {
                    let s = spot_of(&data);
                    if !s.is_empty() {
                        spot = s;
                    }
                }
                "message" | "mainProduct" => {
                    let p = products_of(&data);
                    if !p.is_empty() {
                        products = p;
                    }
                }
                _ => {}
            }
        }
    }
    // Leave politely: an Engine.IO close packet ends the session on their side.
    let _ = http.post(&url).timeout(Duration::from_secs(5)).header("Origin", f.origin).body("1:1").send().await;
    if spot.is_empty() && products.is_empty() {
        anyhow::bail!("{}: no rates arrived", f.src);
    }
    Ok(json!({ "spot": spot, "products": products }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct McQuote {
    #[serde(default)]
    last_price: String,
    #[serde(default)]
    open_price: String,
    #[serde(default)]
    high_price: String,
    #[serde(default)]
    low_price: String,
    #[serde(default)]
    prev_close: String,
    #[serde(default, rename = "EXPIRY")]
    expiry: String,
    #[serde(default)]
    lastupd_epoch: Value,
}

#[derive(Deserialize)]
struct McReply {
    #[serde(default)]
    code: String,
    data: Option<McQuote>,
}

/// Moneycontrol's MCX Gold and Silver quotes of the active contract, as { gold: {...}, silver: {...} }, both read at once.
async fn moneycontrol_snapshot(state: &AppState) -> anyhow::Result<Value> {
    let today = day_string(today_number());
    let read = |sym: &'static str| {
        let today = today.clone();
        async move {
            let exp_doc = state.db.find_mcx_expiry_doc(sym).await.ok()?;
            let exp = pick_active_expiry(&exp_doc, &today);
            if exp.is_empty() {
                return None;
            }
            let url = format!("https://priceapi.moneycontrol.com/pricefeed/mcx/commodityfutures/{sym}?expiry={exp}");
            let resp = state.http.get(url).timeout(Duration::from_secs(12)).header("User-Agent", MCX_USER_AGENT).header("Referer", "https://www.moneycontrol.com/").send().await.ok()?;
            let r: McReply = serde_json::from_slice(&super::market::read_up_to(resp, 1 << 20).await.ok()?).ok()?;
            let q = r.data.filter(|_| r.code == "200")?;
            let f = |s: &str| s.trim().replace(',', "").parse::<f64>().ok();
            let ltp = f(&q.last_price)?;
            let traded = num(Some(&q.lastupd_epoch)).unwrap_or(0.0) as i64;
            Some((traded, json!({ "ltp": ltp, "open": f(&q.open_price), "high": f(&q.high_price), "low": f(&q.low_price), "close": f(&q.prev_close), "expiry": if q.expiry.is_empty() { exp } else { q.expiry } })))
        }
    };
    let (gold, silver) = tokio::join!(read("GOLD"), read("SILVER"));
    let mut spot = Map::new();
    let mut traded = 0i64;
    for (key, got) in [("gold", gold), ("silver", silver)] {
        if let Some((at, q)) = got {
            traded = traded.max(at);
            spot.insert(key.into(), q);
        }
    }
    if spot.is_empty() {
        anyhow::bail!("moneycontrol: no MCX quote");
    }
    if traded > 0 {
        TRADED.store(traded, Ordering::Relaxed);
        ASKED.store(chrono::Utc::now().timestamp_millis(), Ordering::Relaxed);
    }
    Ok(json!({ "spot": spot, "products": [] }))
}

/// MINUTES_MS is how long every minute is kept (60 days), KEEP_MS how long every fifth one is (400 days).
const MINUTES_MS: i64 = 60 * 86_400_000;
const KEEP_MS: i64 = 400 * 86_400_000;
/// A last trade older than this says MCX is not trading, whatever its calendar says: gold and silver trade every second.
const STALE_MS: i64 = 15 * 60_000;

/// rates and price_days are the prices' collections in the statistics' data database; general/indexes.rs gives them their
/// indexes, the TTL index on exp too.
fn rates(state: &AppState) -> mongodb::Collection<Document> {
    state.db.mongo.database(&state.db.stats_data_db).collection("metal_rates")
}

fn price_days(state: &AppState) -> mongodb::Collection<Document> {
    state.db.mongo.database(&state.db.stats_data_db).collection("price_days")
}

/// is_trading says whether MCX trades at a minute: its calendar has it open, and its last trade is not an old one.
fn is_trading(at: i64) -> bool {
    let (asked, traded) = (ASKED.load(Ordering::Relaxed), TRADED.load(Ordering::Relaxed));
    let halted = (at - asked).abs() < STALE_MS && at - traded > STALE_MS;
    calendar::mcx_open(at) && !halted
}

/// tick_of is a minute's last prices out of a source's snapshot.
fn tick_of(at: i64, mcx: bool, world: bool, snap: &Value) -> Tick {
    let mut px = [f64::NAN; SPOT_KEYS.len()];
    for (slot, (sym, _)) in px.iter_mut().zip(SPOT_KEYS) {
        if let Some(v) = snap.get("spot").and_then(|s| s.get(sym)).and_then(|q| q.get("ltp")).and_then(Value::as_f64) {
            *slot = v;
        }
    }
    Tick { at, mcx, world, px }
}

/// row_of is a snapshot as metal_rates keeps it (_id src|day|at, so keeping a minute twice replaces it).
fn row_of(src: &str, t: &Tick, snap: &Value) -> Document {
    let day = day_string(ist_day_of_millis(t.at));
    let mut px = Document::new();
    for (v, (sym, _)) in t.px.iter().zip(SPOT_KEYS) {
        if v.is_finite() {
            px.insert(sym, *v);
        }
    }
    let life = if t.at.rem_euclid(300_000) == 0 { KEEP_MS } else { MINUTES_MS };
    let mut d = doc! {"_id": format!("{src}|{day}|{}", t.at), "src": src, "day": day, "at": t.at, "is_trading": t.mcx, "is_global": t.world, "px": px};
    let products: Vec<Bson> = snap
        .get("products")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let mut out = doc! {"n": p.get("name")?.as_str()?};
            if let Some(m) = p.get("metal").and_then(Value::as_str).filter(|m| !m.is_empty()) {
                out.insert("m", m);
            }
            for (k, from) in [("b", "bid"), ("a", "ask")] {
                if let Some(v) = num(p.get(from)) {
                    out.insert(k, v);
                }
            }
            Some(Bson::Document(out))
        })
        .collect();
    if !products.is_empty() {
        d.insert("pro", products);
    }
    d.insert("exp", bson::DateTime::from_millis(t.at + life));
    d
}

/// tick_from reads a kept row back.
fn tick_from(d: &Document) -> Option<Tick> {
    let mut px = [f64::NAN; SPOT_KEYS.len()];
    if let Ok(held) = d.get_document("px") {
        for (slot, (sym, _)) in px.iter_mut().zip(SPOT_KEYS) {
            if let Some(v) = held.get(sym).and_then(|v| v.as_f64().or_else(|| v.as_i64().map(|n| n as f64)).or_else(|| v.as_i32().map(f64::from))) {
                *slot = v;
            }
        }
    }
    Some(Tick { at: d.get_i64("at").ok()?, mcx: d.get_bool("is_trading").unwrap_or(false), world: d.get_bool("is_global").unwrap_or(false), px })
}

/// Keeps one snapshot: in RAM and in the database.
async fn keep(state: &AppState, src: &'static str, at: i64, mut snap: Value) {
    let tick = tick_of(at, is_trading(at), calendar::world_open(at), &snap);
    snap["src"] = json!(src);
    snap["at"] = json!(at);
    snap["isTrading"] = json!(tick.mcx);
    let row = row_of(src, &tick, &snap);
    {
        let mut ram = RAM.write().await;
        let q = ram.entry(src).or_default();
        q.push_back(tick);
        while q.len() > RAM_KEEP {
            q.pop_front();
        }
    }
    LATEST.write().await.insert(src, snap);
    let id = row.get_str("_id").unwrap_or_default().to_string();
    if let Err(e) = rates(state).replace_one(doc! {"_id": id}, row).upsert(true).await {
        tracing::warn!("metal rates: keeping {src} failed: {e}");
    }
}

/// Reads one source's minutes of one IST day from the database, oldest first.
async fn day_rows(state: &AppState, src: &str, day: &str) -> Vec<Tick> {
    let Ok(cur) = rates(state).find(doc! {"src": src, "day": day}).projection(doc! {"at": 1, "px": 1, "is_trading": 1, "is_global": 1}).await else { return Vec::new() };
    let Ok(docs) = cur.try_collect::<Vec<Document>>().await else { return Vec::new() };
    let mut out: Vec<Tick> = docs.iter().filter_map(tick_from).collect();
    out.sort_by_key(|t| t.at);
    out
}

/// Past days never change, so each (source, day) is read from the database once and kept in RAM thinned to its last
/// price of every hour (24 small rows): the market charts then cost no database read after the first.
static PAST: LazyLock<RwLock<FxHashMap<(&'static str, i32), Arc<Vec<Tick>>>>> = LazyLock::new(|| RwLock::new(FxHashMap::default()));

/// past_hourly is a source's last price of every hour of some past days, oldest first. The days not in RAM yet are read
/// in one query, which the database thins itself: a month of minutes never travels here.
async fn past_hourly(state: &AppState, src: &'static str, from: i32, to: i32) -> Vec<Tick> {
    let missing: Vec<i32> = {
        let past = PAST.read().await;
        (from..=to).filter(|d| !past.contains_key(&(src, *d))).collect()
    };
    if let (Some(first), Some(last)) = (missing.first(), missing.last()) {
        let stages = vec![
            doc! {"$match": {"src": src, "day": {"$gte": day_string(*first), "$lte": day_string(*last)}}},
            doc! {"$sort": {"day": 1, "at": -1}},
            doc! {"$group": {"_id": {"$floor": {"$divide": ["$at", 3_600_000]}}, "at": {"$first": "$at"}, "px": {"$first": "$px"}, "is_trading": {"$first": "$is_trading"}, "is_global": {"$first": "$is_global"}}},
        ];
        let rows = match rates(state).aggregate(stages).await {
            Ok(cur) => cur.try_collect::<Vec<Document>>().await.unwrap_or_default(),
            Err(e) => {
                tracing::warn!("metal rates: past hours of {src}: {e}");
                return Vec::new();
            }
        };
        let mut by_day: FxHashMap<i32, Vec<Tick>> = missing.iter().map(|d| (*d, Vec::new())).collect();
        for t in rows.iter().filter_map(tick_from) {
            if let Some(list) = by_day.get_mut(&ist_day_of_millis(t.at)) {
                list.push(t);
            }
        }
        let mut past = PAST.write().await;
        let today = today_number();
        past.retain(|(_, d), _| *d > today - 400);
        for (d, mut list) in by_day {
            list.sort_by_key(|t| t.at);
            past.insert((src, d), Arc::new(list));
        }
    }
    let past = PAST.read().await;
    (from..=to).filter_map(|d| past.get(&(src, d))).flat_map(|l| l.iter().copied()).collect()
}

/// Fills RAM with the last two days from the database after a restart, so charts do not start empty.
async fn warm(state: &AppState) {
    let today = today_number();
    for src in SOURCES {
        let mut all = Vec::new();
        for d in [today - 1, today] {
            all.extend(day_rows(state, src, &day_string(d)).await);
        }
        let mut ram = RAM.write().await;
        let q = ram.entry(src).or_default();
        for v in all {
            q.push_back(v);
        }
        while q.len() > RAM_KEEP {
            q.pop_front();
        }
    }
}

/// reshape_old turns the rows of before v1.85 (the whole snapshot as JSON text in doc, no word on the trading hours) into
/// today's, once.
async fn reshape_old(a: &A) {
    let jobs = a.pop.collection("dd_jobs");
    let mark = doc! {"_id": "rates_v185"};
    if !matches!(jobs.count_limit(mark.clone(), 1).await, Ok(0)) {
        return;
    }
    let col = rates(&a.old);
    let mut done = 0usize;
    let Ok(mut cur) = col.find(doc! {"doc": {"$exists": true}}).await else { return };
    loop {
        let old = match cur.try_next().await {
            Ok(Some(d)) => d,
            Ok(None) => break,
            Err(e) => {
                tracing::warn!("metal rates: reading the older rows: {e}");
                return;
            }
        };
        let (Ok(src), Ok(at)) = (old.get_str("src"), old.get_i64("at")) else { continue };
        let snap: Value = old.get_str("doc").ok().and_then(|t| serde_json::from_str(t).ok()).unwrap_or(Value::Null);
        let row = row_of(src, &tick_of(at, calendar::mcx_open(at), calendar::world_open(at), &snap), &snap);
        if let Err(e) = col.replace_one(doc! {"_id": old.get("_id").cloned().unwrap_or(Bson::Null)}, row).await {
            tracing::warn!("metal rates: rewriting an older row: {e}");
            return;
        }
        done += 1;
    }
    let _ = jobs.upsert_one(mark, doc! {"$set": {"at": bson::DateTime::now()}}).await;
    tracing::info!("metal rates: {done} older rows have their trading hours now");
}

// ---------- each day's prices ----------

/// source_of says where a symbol of the page is read: its sources in order, and its place in a tick.
fn source_of(sym: &str) -> Option<(&'static [&'static str], usize)> {
    match sym {
        "mcxgold" => Some((&["moneycontrol"], 0)),
        "mcxsilver" => Some((&["moneycontrol"], 1)),
        _ => SPOT_KEYS.iter().position(|(k, _)| *k == sym).map(|i| (&["adinath", "pritam"][..], i)),
    }
}

/// symbols are every price the page and the statistics know, by key and name.
pub fn symbols() -> Vec<(&'static str, &'static str)> {
    [("mcxgold", "MCX Gold"), ("mcxsilver", "MCX Silver")].into_iter().chain(SPOT_KEYS).collect()
}

/// follows_world says whether a symbol trades with the world's market rather than in MCX's hours.
fn follows_world(sym: &str) -> bool {
    matches!(sym, "xauusd" | "xagusd" | "xptusd" | "inrspot")
}

/// Bar is a symbol's day: its first, highest, lowest and last price while its market was open, and the minutes seen.
#[derive(Clone, Copy, Debug)]
pub struct Bar {
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub minutes: i64,
}

/// bar_of is a symbol's day out of a source's minutes; None when its market did not open or gave no price.
fn bar_of(ticks: &[Tick], sym: &str, i: usize) -> Option<Bar> {
    let mut out: Option<Bar> = None;
    for t in ticks.iter().filter(|t| if follows_world(sym) { t.world } else { t.mcx }) {
        let v = t.px[i];
        if !v.is_finite() || v <= 0.0 {
            continue;
        }
        match &mut out {
            None => out = Some(Bar { open: v, high: v, low: v, close: v, minutes: 1 }),
            Some(b) => {
                b.high = b.high.max(v);
                b.low = b.low.min(v);
                b.close = v;
                b.minutes += 1;
            }
        }
    }
    out
}

/// roll_day works one past day's prices out from its minutes and keeps them in price_days.
async fn roll_day(state: &AppState, day: i32) {
    let name = day_string(day);
    let mut by_src: FxHashMap<&str, Vec<Tick>> = FxHashMap::default();
    for src in SOURCES {
        by_src.insert(src, day_rows(state, src, &name).await);
    }
    for (sym, _) in symbols() {
        let Some((srcs, i)) = source_of(sym) else { continue };
        let Some(b) = srcs.iter().find_map(|s| bar_of(by_src.get(s).map(Vec::as_slice).unwrap_or(&[]), sym, i)) else { continue };
        let set = doc! {"sym": sym, "day": &name, "o": b.open, "h": b.high, "l": b.low, "c": b.close, "n": b.minutes};
        if let Err(e) = price_days(state).update_one(doc! {"_id": format!("{sym}:{name}")}, doc! {"$set": set}).upsert(true).await {
            tracing::warn!("price days: keeping {sym} of {name}: {e}");
        }
    }
}

/// roll_missing rolls up the past days whose minutes are kept and whose prices are not (the first start, or a day the
/// server was off when it ended). A day on which nothing traded has no row and is looked at again; there are few.
async fn roll_missing(state: &AppState) {
    let today = day_string(today_number());
    let text = |v: Vec<Bson>| -> HashSet<String> { v.into_iter().filter_map(|b| b.as_str().map(String::from)).collect() };
    let have = text(price_days(state).distinct("day", doc! {}).await.unwrap_or_default());
    let mut seen: HashSet<String> = HashSet::new();
    for src in SOURCES {
        seen.extend(text(rates(state).distinct("day", doc! {"src": src}).await.unwrap_or_default()));
    }
    let mut days: Vec<i32> = seen.into_iter().filter(|d| *d < today && !have.contains(d)).filter_map(|d| day_number(&d)).collect();
    days.sort_unstable();
    for d in &days {
        roll_day(state, *d).await;
    }
    if !days.is_empty() {
        tracing::info!("price days: {} days rolled up", days.len());
    }
}

/// Starts the minute loop: each minute reads all three sources at once and keeps what answered. The calendar is read
/// first: without it a holiday's minutes would be stored as trading ones.
pub fn spawn_rate_loop(a: &A) {
    let a = a.clone();
    tokio::spawn(async move {
        calendar::load(&a).await;
        if !calendar::listed(ymd_of_day(today_number()).0) {
            let _ = tokio::time::timeout(Duration::from_secs(60), calendar::refresh(&a)).await;
        }
        reshape_old(&a).await;
        let state = a.old.clone();
        warm(&state).await;
        roll_missing(&state).await;
        // The minutes each source has not answered in a row: said once when it stops and once an hour after, not every
        // minute.
        let mut quiet: FxHashMap<&str, u32> = FxHashMap::default();
        let mut day = today_number();
        loop {
            let now = chrono::Utc::now().timestamp_millis();
            let mark = now - now.rem_euclid(EVERY_MS);
            // Yesterday is over: its prices are rolled up from its minutes.
            let on = ist_day_of_millis(mark);
            if on != day {
                roll_day(&state, day).await;
                day = on;
            }
            // MCX first: whether its last trade is fresh goes with every price of the minute.
            let (m, x, y) = tokio::join!(
                tokio::time::timeout(READ_LIMIT, moneycontrol_snapshot(&state)),
                tokio::time::timeout(READ_LIMIT, feed_snapshot(&state.http, &FEEDS[0])),
                tokio::time::timeout(READ_LIMIT, feed_snapshot(&state.http, &FEEDS[1]))
            );
            for (src, res) in [("moneycontrol", m), ("adinath", x), ("pritam", y)] {
                match res.unwrap_or_else(|_| Err(anyhow::anyhow!("no answer in {} seconds", READ_LIMIT.as_secs()))) {
                    Ok(snap) => {
                        if quiet.remove(src).is_some_and(|n| n >= 5) {
                            tracing::info!("metal rates: {src} answers again");
                        }
                        keep(&state, src, mark, snap).await;
                    }
                    Err(e) => {
                        let n = quiet.entry(src).or_default();
                        *n += 1;
                        if *n == 5 || (*n).is_multiple_of(60) {
                            tracing::info!("metal rates: {src} has not answered for {n} minutes: {e:#}");
                        }
                    }
                }
            }
            let next = mark + EVERY_MS;
            let wait = (next - chrono::Utc::now().timestamp_millis()).max(1_000) as u64;
            tokio::select! {
                _ = a.quit.cancelled() => return,
                _ = tokio::time::sleep(Duration::from_millis(wait)) => {}
            }
        }
    });
}

/// The newest snapshot of every source, from RAM.
pub async fn latest() -> FxHashMap<String, Value> {
    LATEST.read().await.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
}

/// today_ticks are a symbol's minutes of today (India), oldest first: when, the price, and whether its market was open.
pub async fn today_ticks(sym: &str) -> Vec<(i64, f64, bool)> {
    let Some((srcs, i)) = source_of(sym) else { return Vec::new() };
    let today = today_number();
    let ram = RAM.read().await;
    let list = srcs.iter().filter_map(|s| ram.get(s)).find(|q| q.iter().any(|t| t.px[i].is_finite()));
    list.into_iter().flatten().filter(|t| ist_day_of_millis(t.at) == today && t.px[i].is_finite()).map(|t| (t.at, t.px[i], if follows_world(sym) { t.world } else { t.mcx })).collect()
}

/// day_bars are each symbol's days from one on, oldest first: the past from price_days, today's so far from RAM.
pub async fn day_bars(state: &AppState, from: i32) -> FxHashMap<String, BTreeMap<i32, Bar>> {
    let today = today_number();
    let mut out: FxHashMap<String, BTreeMap<i32, Bar>> = FxHashMap::default();
    if let Ok(cur) = price_days(state).find(doc! {"day": {"$gte": day_string(from), "$lt": day_string(today)}}).await {
        for d in cur.try_collect::<Vec<Document>>().await.unwrap_or_default() {
            let (Ok(sym), Some(day)) = (d.get_str("sym"), d.get_str("day").ok().and_then(day_number)) else { continue };
            let f = |k: &str| d.get_f64(k).unwrap_or(0.0);
            out.entry(sym.to_string()).or_default().insert(day, Bar { open: f("o"), high: f("h"), low: f("l"), close: f("c"), minutes: crate::general::util::bson_i64(d.get("n")) });
        }
    }
    let ram = RAM.read().await;
    for (sym, _) in symbols() {
        let Some((srcs, i)) = source_of(sym) else { continue };
        let bar = srcs.iter().find_map(|s| {
            let ticks: Vec<Tick> = ram.get(s)?.iter().filter(|t| ist_day_of_millis(t.at) == today).copied().collect();
            bar_of(&ticks, sym, i)
        });
        if let Some(b) = bar {
            out.entry(sym.to_string()).or_default().insert(today, b);
        }
    }
    out
}

/// Each symbol's last price at the close of each IST day over the last `days` days: { symbol: [(day, price)] }, the days
/// its market traded alone. Bullion symbols prefer Aadinath, then Pritam; MCX quotes come from Moneycontrol as mcxgold
/// and mcxsilver.
pub async fn daily_closes(state: &AppState, days: i32) -> FxHashMap<String, Vec<(i32, f64)>> {
    let from = today_number() - days.clamp(1, 400) + 1;
    day_bars(state, from).await.into_iter().map(|(sym, bars)| (sym, bars.into_iter().map(|(d, b)| (d, b.close)).collect())).collect()
}

#[derive(Deserialize)]
pub struct RatesQuery {
    pub days: Option<i32>,
    pub sym: Option<String>,
}

/// GET /api/ai/rates?days=1..30&sym= — the newest snapshot of each source, how the markets stand (open or not, and the
/// holidays ahead), and prices over time: the asked symbol's every minute for one day, hourly for more, each point with
/// whether its market was open. Without sym, every symbol's, a point each five minutes (an app opened before v1.85).
/// Anyone signed in may read it: market rates hold no company's data.
pub async fn get_rates(State(state): State<Arc<AppState>>, headers: HeaderMap, Query(q): Query<RatesQuery>) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_rate_limit(&actor, &state.redis).await {
        return r;
    }
    let days = q.days.unwrap_or(1).clamp(1, 30);
    let now = chrono::Utc::now().timestamp_millis();
    let since = now - i64::from(days) * 86_400_000;
    let asked = q.sym.as_deref().map(str::trim).filter(|s| source_of(s).is_some());
    let step = match (days, asked) {
        (1, Some(_)) => EVERY_MS,
        (1, None) => 300_000,
        _ => 3_600_000,
    };
    // Today and yesterday are in RAM; older days come from the database.
    let mut ticks: FxHashMap<&'static str, Vec<Tick>> = FxHashMap::default();
    let wanted: Vec<&'static str> = match asked.and_then(source_of) {
        Some((srcs, _)) => srcs.to_vec(),
        None => SOURCES.to_vec(),
    };
    for src in wanted {
        let mut list: Vec<Tick> = RAM.read().await.get(src).map(|q| q.iter().copied().collect()).unwrap_or_default();
        if days > 2 {
            // What RAM holds begins some time yesterday or the day before: the days before its first whole one are read.
            let from_ram = list.first().map_or_else(today_number, |t| ist_day_of_millis(t.at) + 1);
            let mut older = past_hourly(&state, src, today_number() - days, from_ram - 1).await;
            list.retain(|t| ist_day_of_millis(t.at) >= from_ram);
            older.append(&mut list);
            list = older;
        }
        list.retain(|t| t.at >= since);
        ticks.insert(src, list);
    }
    let mut series = Map::new();
    for (sym, _) in symbols() {
        if asked.is_some_and(|s| s != sym) {
            continue;
        }
        let Some((srcs, i)) = source_of(sym) else { continue };
        let list = srcs.iter().filter_map(|s| ticks.get(s)).find(|l| l.iter().any(|t| t.px[i].is_finite()));
        series.insert(sym.into(), Value::Array(list.map(|l| thin(l, i, step, follows_world(sym), asked.is_some())).unwrap_or_default()));
    }
    let names: Map<String, Value> = SPOT_KEYS.iter().map(|(k, n)| (k.to_string(), json!(n))).chain([("mcxgold".to_string(), json!("MCX Gold (Moneycontrol)")), ("mcxsilver".to_string(), json!("MCX Silver (Moneycontrol)"))]).collect();
    let clock = calendar::clock(now);
    let today = today_number();
    let ahead: Vec<Value> = calendar::days(today, today + 120)
        .into_iter()
        .map(|d| json!({ "ex": d.ex, "day": day_string(d.day), "name": d.name, "closed": d.closed, "from": d.from, "to": d.to }))
        .collect();
    ok_val(StatusCode::OK, "Metal rates", json!({
        "latest": latest().await, "series": series, "names": names, "everyMinutes": 1, "days": days,
        "market": { "mcx": is_trading(now), "world": clock.world, "turns": clock.turns, "holiday": clock.holiday, "days": ahead },
    }))
}

/// One symbol's points, one a step (the last of each step), as [at, price], and with `open` whether its market was open
/// as a third value (1 or 0).
fn thin(list: &[Tick], i: usize, step: i64, world: bool, open: bool) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut last_slot = i64::MIN;
    for t in list {
        let v = t.px[i];
        if !v.is_finite() {
            continue;
        }
        let slot = t.at - t.at.rem_euclid(step);
        if slot == last_slot {
            out.pop();
        }
        last_slot = slot;
        out.push(if open { json!([t.at, v, i32::from(if world { t.world } else { t.mcx })]) } else { json!([t.at, v]) });
    }
    out
}
