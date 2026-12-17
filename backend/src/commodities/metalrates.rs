//! Metal rates every five minutes, kept on the server for AI insights.
//!
//! Three sources are read at every five-minute mark:
//!   - Aadinath (adinathtrading.co.in) and Pritam (pritamspot.com): their live-rate pages run a Socket.IO v2 feed
//!     (Engine.IO 3). This module speaks its HTTP long-polling transport by hand: one handshake, the two "join" events
//!     their pages send, then polls until both the spot list (Gold and Silver futures, Gold Comex XAUUSD, Silver Comex
//!     XAGUSD, USD/INR spot, Platinum XPTUSD) and the bullion product list arrived. Pritam sends its lists as zlib
//!     binary attachments, which arrive base64 encoded (b64=1) and are inflated here.
//!   - Moneycontrol: the MCX Gold and Silver futures quote of the active contract (the expiry the master console keeps).
//!
//! Each snapshot is one row of `<stats keyspace>.metal_rates`, partitioned by source and IST day and kept 400 days, and
//! the last two days stay in RAM too, so the AI page draws today's chart without reading the database.
//! Units are the sources' own: Gold futures a 10 g, Silver futures a kg, Comex in US dollars an ounce, INR a dollar.

use std::collections::VecDeque;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use base64::Engine;
use rustc_hash::FxHashMap;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use tokio::sync::RwLock;

use crate::auth::{authenticate_actor, enforce_rate_limit};
use crate::general::book::{day_string, ist_day_of_millis, today_number};
use crate::general::handlers::AppState;
use crate::commodities::mcx::{pick_active_expiry, MCX_USER_AGENT};
use crate::ops::ok_val;

/// Five minutes between snapshots.
const EVERY_MS: i64 = 300_000;
/// Snapshots kept in RAM for each source: two days of five-minute marks.
const RAM_KEEP: usize = 2 * 288;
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

/// The latest snapshots of each source, newest last; read by the rates endpoint and by AI insights.
static RAM: LazyLock<RwLock<FxHashMap<&'static str, VecDeque<Value>>>> = LazyLock::new(|| RwLock::new(FxHashMap::default()));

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
            n = n * 10 + chars[i].to_digit(10).unwrap_or(0) as usize;
            i += 1;
        }
        if i >= chars.len() || chars[i] != ':' || i == start {
            break;
        }
        i += 1;
        let end = (i + n).min(chars.len());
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
    flate2::read::ZlibDecoder::new(raw.as_slice()).read_to_string(&mut s).ok()?;
    serde_json::from_str(&s).ok()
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
    let hello = get(base.clone()).await?.text().await?;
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
        let Ok(text) = resp.text().await else { break };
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
}

#[derive(Deserialize)]
struct McReply {
    #[serde(default)]
    code: String,
    data: Option<McQuote>,
}

/// Moneycontrol's MCX Gold and Silver quotes of the active contract, as { gold: {...}, silver: {...} }.
async fn moneycontrol_snapshot(state: &AppState) -> anyhow::Result<Value> {
    let today = day_string(today_number());
    let mut spot = Map::new();
    for (sym, key) in [("GOLD", "gold"), ("SILVER", "silver")] {
        let exp_doc = state.db.find_mcx_expiry_doc(sym).await?;
        let exp = pick_active_expiry(&exp_doc, &today);
        if exp.is_empty() {
            continue;
        }
        let url = format!("https://priceapi.moneycontrol.com/pricefeed/mcx/commodityfutures/{sym}?expiry={exp}");
        let Ok(resp) = state.http.get(url).timeout(Duration::from_secs(12)).header("User-Agent", MCX_USER_AGENT).header("Referer", "https://www.moneycontrol.com/").send().await else { continue };
        let Ok(r) = resp.json::<McReply>().await else { continue };
        let Some(q) = r.data.filter(|_| r.code == "200") else { continue };
        let f = |s: &str| s.trim().replace(',', "").parse::<f64>().ok();
        let Some(ltp) = f(&q.last_price) else { continue };
        spot.insert(key.into(), json!({ "ltp": ltp, "open": f(&q.open_price), "high": f(&q.high_price), "low": f(&q.low_price), "close": f(&q.prev_close), "expiry": if q.expiry.is_empty() { exp } else { q.expiry } }));
    }
    if spot.is_empty() {
        anyhow::bail!("moneycontrol: no MCX quote");
    }
    Ok(json!({ "spot": spot, "products": [] }))
}

/// Creates the rates table in the statistics keyspace once.
async fn ensure_table(state: &AppState) -> anyhow::Result<()> {
    let ks = &state.db.stats_ks;
    state
        .db
        .session
        .query_unpaged(format!("CREATE TABLE IF NOT EXISTS {ks}.metal_rates (src text, day text, at bigint, doc text, PRIMARY KEY ((src, day), at)) WITH CLUSTERING ORDER BY (at DESC)"), &[])
        .await?;
    Ok(())
}

/// Keeps one snapshot: in RAM and in the database for 400 days.
async fn keep(state: &AppState, src: &'static str, at: i64, mut snap: Value) {
    snap["src"] = json!(src);
    snap["at"] = json!(at);
    {
        let mut ram = RAM.write().await;
        let q = ram.entry(src).or_default();
        q.push_back(snap.clone());
        while q.len() > RAM_KEEP {
            q.pop_front();
        }
    }
    let ks = &state.db.stats_ks;
    let day = day_string(ist_day_of_millis(at));
    if let Err(e) = state
        .db
        .session
        .query_unpaged(format!("INSERT INTO {ks}.metal_rates (src, day, at, doc) VALUES (?, ?, ?, ?) USING TTL 34560000"), (src, day, at, snap.to_string()))
        .await
    {
        tracing::warn!("metal rates: keeping {src} failed: {e}");
    }
}

/// Reads one source's snapshots of one IST day from the database, oldest first.
async fn day_rows(state: &AppState, src: &str, day: &str) -> Vec<Value> {
    let ks = &state.db.stats_ks;
    let Ok(res) = state.db.session.query_unpaged(format!("SELECT doc FROM {ks}.metal_rates WHERE src = ? AND day = ?"), (src, day)).await else { return Vec::new() };
    let Ok(rows) = res.into_rows_result() else { return Vec::new() };
    let Ok(iter) = rows.rows::<(String,)>() else { return Vec::new() };
    let mut out: Vec<Value> = iter.filter_map(|r| r.ok()).filter_map(|(d,)| serde_json::from_str(&d).ok()).collect();
    out.sort_by_key(|v| v.get("at").and_then(Value::as_i64).unwrap_or(0));
    out
}

/// Past days never change, so each (source, day) is read from the database once and kept in RAM thinned to its last
/// snapshot of every hour and to its spot prices only (about 24 small rows): the market charts and the daily closes the
/// predictions use then cost no database read after the first. Days older than 400 days are dropped.
static PAST: LazyLock<RwLock<FxHashMap<(&'static str, i32), Arc<Vec<Value>>>>> = LazyLock::new(|| RwLock::new(FxHashMap::default()));

async fn past_hourly(state: &AppState, src: &'static str, day: i32) -> Arc<Vec<Value>> {
    if let Some(v) = PAST.read().await.get(&(src, day)) {
        return v.clone();
    }
    let mut kept: Vec<Value> = Vec::new();
    let mut last_slot = i64::MIN;
    for s in day_rows(state, src, &day_string(day)).await {
        let Some(at) = s.get("at").and_then(Value::as_i64) else { continue };
        let slot = at - at.rem_euclid(3_600_000);
        if slot == last_slot {
            kept.pop();
        }
        last_slot = slot;
        kept.push(json!({ "at": at, "spot": s.get("spot").cloned().unwrap_or(Value::Null) }));
    }
    let kept = Arc::new(kept);
    let mut past = PAST.write().await;
    let today = today_number();
    past.retain(|(_, d), _| *d > today - 400);
    past.insert((src, day), kept.clone());
    kept
}

/// Fills RAM with the last two days from the database after a restart, so charts do not start empty.
async fn warm(state: &AppState) {
    let today = today_number();
    for src in ["adinath", "pritam", "moneycontrol"] {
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

/// Starts the five-minute loop: each mark reads all three sources at once and keeps what answered.
pub fn spawn_rate_loop(state: Arc<AppState>) {
    tokio::spawn(async move {
        if let Err(e) = ensure_table(&state).await {
            tracing::warn!("metal rates: table not ready, rates are not kept: {e:#}");
            return;
        }
        warm(&state).await;
        loop {
            let now = chrono::Utc::now().timestamp_millis();
            let mark = now - now.rem_euclid(EVERY_MS);
            let (a, p, m) = tokio::join!(
                feed_snapshot(&state.http, &FEEDS[0]),
                feed_snapshot(&state.http, &FEEDS[1]),
                moneycontrol_snapshot(&state)
            );
            for (src, res) in [("adinath", a), ("pritam", p), ("moneycontrol", m)] {
                match res {
                    Ok(snap) => keep(&state, src, mark, snap).await,
                    Err(e) => tracing::info!("metal rates: {src} skipped this mark: {e:#}"),
                }
            }
            let next = mark + EVERY_MS;
            let wait = (next - chrono::Utc::now().timestamp_millis()).max(5_000) as u64;
            tokio::time::sleep(Duration::from_millis(wait)).await;
        }
    });
}

/// A source's figure for one symbol in a snapshot: its last price.
fn ltp_of(snap: &Value, sym: &str) -> Option<f64> {
    snap.get("spot")?.get(sym)?.get("ltp")?.as_f64()
}

/// The newest snapshot of every source, from RAM.
pub async fn latest() -> FxHashMap<String, Value> {
    let ram = RAM.read().await;
    ram.iter().filter_map(|(k, q)| q.back().map(|v| (k.to_string(), v.clone()))).collect()
}

/// Each symbol's last price at the close of each IST day over the last `days` days: { symbol: [(day, price)] }.
/// Bullion symbols prefer Aadinath, then Pritam; MCX quotes come from Moneycontrol as mcxgold and mcxsilver.
pub async fn daily_closes(state: &AppState, days: i32) -> FxHashMap<String, Vec<(i32, f64)>> {
    let today = today_number();
    let mut out: FxHashMap<String, Vec<(i32, f64)>> = FxHashMap::default();
    let now: Vec<Vec<Value>> = {
        let ram = RAM.read().await;
        ["adinath", "pritam", "moneycontrol"].iter().map(|src| ram.get(src).map(|q| q.iter().filter(|x| x.get("at").and_then(Value::as_i64).is_some_and(|at| ist_day_of_millis(at) == today)).cloned().collect()).unwrap_or_default()).collect()
    };
    for d in (today - days.clamp(1, 400) + 1)..=today {
        // Today's close so far is in RAM; a past day's comes from its kept hourly rows.
        let rows: Vec<Vec<Value>> = if d == today {
            now.clone()
        } else {
            futures::future::join_all(["adinath", "pritam", "moneycontrol"].map(|src| past_hourly(state, src, d))).await.into_iter().map(|v| v.as_ref().clone()).collect()
        };
        for (sym, _) in SPOT_KEYS {
            let last = rows[0].iter().rev().find_map(|s| ltp_of(s, sym)).or_else(|| rows[1].iter().rev().find_map(|s| ltp_of(s, sym)));
            if let Some(v) = last {
                out.entry(sym.to_string()).or_default().push((d, v));
            }
        }
        for (sym, key) in [("gold", "mcxgold"), ("silver", "mcxsilver")] {
            if let Some(v) = rows[2].iter().rev().find_map(|s| ltp_of(s, sym)) {
                out.entry(key.to_string()).or_default().push((d, v));
            }
        }
    }
    out
}

#[derive(Deserialize)]
pub struct RatesQuery {
    pub days: Option<i32>,
}

/// GET /api/ai/rates?days=1..30 — the newest snapshot of each source, and each symbol's series: every five minutes for
/// one day, hourly for more. Anyone signed in may read it: market rates hold no company's data.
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
    let since = now - days as i64 * 86_400_000;
    // Today and yesterday are in RAM; older days come from the database.
    let mut snaps: FxHashMap<String, Vec<Value>> = FxHashMap::default();
    {
        let ram = RAM.read().await;
        for (k, v) in ram.iter() {
            snaps.insert(k.to_string(), v.iter().filter(|s| s.get("at").and_then(Value::as_i64).unwrap_or(0) >= since).cloned().collect());
        }
    }
    if days > 2 {
        let today = today_number();
        for src in ["adinath", "pritam", "moneycontrol"] {
            let mut older = Vec::new();
            for d in (today - days)..(today - 1) {
                older.extend(past_hourly(&state, src, d).await.iter().cloned());
            }
            let list = snaps.entry(src.to_string()).or_default();
            older.retain(|s| s.get("at").and_then(Value::as_i64).unwrap_or(0) >= since);
            older.extend(std::mem::take(list));
            *list = older;
        }
    }
    let step = if days <= 1 { EVERY_MS } else { 3_600_000 };
    let mut series = Map::new();
    let bullion = |sym: &str| -> Vec<Value> {
        let src = ["adinath", "pritam"].into_iter().find(|s| snaps.get(*s).is_some_and(|l| l.iter().any(|x| ltp_of(x, sym).is_some()))).unwrap_or("adinath");
        thin(snaps.get(src).map(Vec::as_slice).unwrap_or(&[]), sym, step)
    };
    for (sym, _) in SPOT_KEYS {
        series.insert(sym.into(), Value::Array(bullion(sym)));
    }
    for (sym, key) in [("gold", "mcxgold"), ("silver", "mcxsilver")] {
        series.insert(key.into(), Value::Array(thin(snaps.get("moneycontrol").map(Vec::as_slice).unwrap_or(&[]), sym, step)));
    }
    let names: Map<String, Value> = SPOT_KEYS.iter().map(|(k, n)| (k.to_string(), json!(n))).chain([("mcxgold".to_string(), json!("MCX Gold (Moneycontrol)")), ("mcxsilver".to_string(), json!("MCX Silver (Moneycontrol)"))]).collect();
    ok_val(StatusCode::OK, "Metal rates", json!({ "latest": latest().await, "series": series, "names": names, "everyMinutes": 5, "days": days }))
}

/// One symbol's points, one a step (the last of each step), as [at, price].
fn thin(list: &[Value], sym: &str, step: i64) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut last_slot = i64::MIN;
    for s in list {
        let (Some(at), Some(v)) = (s.get("at").and_then(Value::as_i64), ltp_of(s, sym)) else { continue };
        let slot = at - at.rem_euclid(step);
        if slot == last_slot {
            out.pop();
        }
        last_slot = slot;
        out.push(json!([at, v]));
    }
    out
}
