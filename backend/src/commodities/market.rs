//! MCX Silver and Gold futures: the expiry dates and live quotes from Moneycontrol, and the price history the server
//! keeps. Market data is the same for every company, so these collections hold no tid by design.
//!
//!   mcx_expiries  _id "GOLD", expiries (fetched dates), fetched_at, add (dates root added), del (dates root removed:
//!                 never shown, even when Moneycontrol lists them again), def (root's default; blank or passed: the
//!                 nearest), by and u_at (root's last change)
//!   mcx_quotes    _id "GOLD:2026-12-04:20261127235456" (symbol, contract, Moneycontrol's last-update stamp), sym, exp,
//!                 at (the last trade), d (Moneycontrol's whole quote), f_at and u_at
//!   mcx_ticks     _id "GOLD:2026-11-28T08" (symbol and the UTC hour), sym, exp, at, o h l px (paise a kg), vol, oi,
//!                 src (live or hist), u_at
//!   mcx_days      _id "GOLD:2026-11-27", sym, day (IST date), exp, o h l c (paise a kg), src, u_at
//!
//! At least MIN_EXPIRIES active contracts of each metal are kept. When one passes (or root removes one) and fewer are
//! left, the next read fetches fresh dates from Moneycontrol by itself; the server also fetches them once a day.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{LazyLock, OnceLock};
use std::time::{Duration, Instant};

use bson::{doc, Bson, Document};
use chrono::{Datelike, Months, NaiveDate, TimeZone, Timelike, Utc};
use parking_lot::Mutex;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::calendar;
use crate::general::audit;
use crate::general::book::{day_string, ist_day_of_millis, today_number};
use crate::general::util::{ist, now, today};
use crate::general::web::{fail, ok, Ctx, Res, E};
use crate::general::A;
use crate::db::{FindOpts, WriteModel};
use crate::m::Time;

const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

/// MIN_EXPIRIES is how many active contracts of each metal are kept at least, so the price can roll to the next one.
const MIN_EXPIRIES: usize = 3;

/// SYMBOLS are the MCX contracts kept.
pub const SYMBOLS: [&str; 2] = ["GOLD", "SILVER"];

fn page_url(sym: &str) -> Option<&'static str> {
    match sym {
        "SILVER" => Some("https://www.moneycontrol.com/commodity/mcx-silver-price/?type=futures"),
        "GOLD" => Some("https://www.moneycontrol.com/commodity/mcx-gold-price/?type=futures"),
        _ => None,
    }
}

static SELECT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<select[\s\S]*?</select>").expect("regex"));
static OPTION_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)<option[^>]*value=["'](\d{4}-\d{2}-\d{2})["'][^>]*>"#).expect("regex"));
static UNIT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^\s*(\d*)\s*(GRMS?|GMS?|G|KGS?|KG)\s*$").expect("regex"));

/// ExpiryDoc is a metal's stored expiries; one never fetched yet reads empty.
#[derive(Clone, Default)]
struct ExpiryDoc {
    id: String,
    expiries: Vec<String>,
    fetched_at: Option<Time>,
    added: Vec<String>,
    removed: Vec<String>,
    default: String,
    by: String,
    updated_at: Option<Time>,
}

impl ExpiryDoc {
    fn from_doc(id: &str, d: &Document) -> ExpiryDoc {
        let list = |k: &str| d.get_array(k).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
        let at = |k: &str| d.get_datetime(k).ok().map(|t| Time::from_ms(t.timestamp_millis()));
        ExpiryDoc {
            id: id.to_string(),
            expiries: list("expiries"),
            fetched_at: at("fetched_at"),
            added: list("add"),
            removed: list("del"),
            default: d.get_str("def").unwrap_or_default().to_string(),
            by: d.get_str("by").unwrap_or_default().to_string(),
            updated_at: at("u_at"),
        }
    }
    /// snap is the document as the activity log keeps it, under the field names the log has always used.
    fn snap(&self) -> Value {
        let at = |t: Option<Time>| t.map(|t| t.rfc3339()).unwrap_or_else(|| "0001-01-01T00:00:00Z".into());
        json!({"ID": self.id, "Expiries": self.expiries, "FetchedAt": at(self.fetched_at), "Added": self.added, "Removed": self.removed, "Default": self.default, "By": self.by, "UpdatedAt": at(self.updated_at)})
    }
}

/// ExpiryItem is one active expiry date. Source is "auto" (fetched from Moneycontrol) or "root" (added by root);
/// default marks the contract every company's price follows.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpiryItem {
    commodity: String,
    expiry_date: String,
    fetched_at: String,
    source: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    default: bool,
}

/// Quote is a contract's live futures quote. Prices are rupees a kilogram for both metals (Gold, which MCX quotes a 10
/// grams, is scaled up), so price_unit is always "KG"; quote_unit is MCX's own unit ("10 g", "1 kg").
#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Quote {
    symbol: String,
    expiry: String,
    last_price: String,
    change: String,
    per_change: String,
    prev_close: String,
    price_unit: String,
    quote_unit: String,
    lastupd_time: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    open: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    high: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    low: String,
    // What the hourly store keeps: prices in paise a kilogram, the last trade's time, the day's lots and open interest.
    #[serde(skip)]
    price_paise: i64,
    #[serde(skip)]
    open_paise: i64,
    #[serde(skip)]
    high_paise: i64,
    #[serde(skip)]
    low_paise: i64,
    #[serde(skip)]
    volume: i64,
    #[serde(skip)]
    open_interest: i64,
    #[serde(skip)]
    updated: Option<Time>,
}

/// kg_factor turns a price in the quote's unit into a price a kilogram: 100 for Gold's 10 grams, 1 for Silver's
/// kilogram. Moneycontrol labels Gold's unit a bare "GRMS", so only a unit that names its number or kilograms is read;
/// anything else falls back to the contract's standard unit.
fn kg_factor(sym: &str, unit: &str) -> f64 {
    if let Some(m) = UNIT_RE.captures(unit) {
        let (num, u) = (&m[1], &m[2]);
        let kilos = u.to_uppercase().starts_with('K');
        let n: Option<f64> = num.parse().ok();
        if kilos && (num.is_empty() || n.is_some_and(|n| n > 0.0)) {
            return 1.0 / n.unwrap_or(1.0);
        }
        if !kilos && n.is_some_and(|n| n > 0.0) {
            return 1000.0 / n.unwrap_or(1.0);
        }
    }
    if sym == "GOLD" {
        100.0
    } else {
        1.0
    }
}

/// format_g writes a number the shortest way it reads back.
fn format_g(f: f64) -> String {
    let s = format!("{f}");
    s.strip_suffix(".0").map(str::to_string).unwrap_or(s)
}

/// quote_unit names the unit a factor stands for, as people read it: "10 g", "1 kg".
fn quote_unit(factor: f64) -> String {
    if factor <= 1.0 {
        format!("{} kg", format_g(1.0 / factor))
    } else {
        format!("{} g", format_g(1000.0 / factor))
    }
}

/// paise_kg turns a rupee price in the quote's unit into integer paise a kilogram.
fn paise_kg(rupees: f64, factor: f64) -> i64 {
    (rupees * factor * 100.0).round() as i64
}

/// kg_string turns a price string in the quote's unit into rupees a kilogram, two decimals; text that is not a number
/// stays as it is.
fn kg_string(v: &str, factor: f64) -> String {
    match v.trim().parse::<f64>() {
        Ok(f) => format!("{:.2}", (f * factor * 100.0).round() / 100.0),
        Err(_) => v.to_string(),
    }
}

/// date_label writes a YYYY-MM-DD date as people read it, "4 Dec 2026"; anything else stays as it is.
pub fn date_label(d: &str) -> String {
    NaiveDate::parse_from_str(d, "%Y-%m-%d").map(|t| t.format("%-d %b %Y").to_string()).unwrap_or_else(|_| d.to_string())
}

/// read_up_to reads an outside server's reply and stops with an error once it passes max bytes, so no reply of theirs
/// can fill this server's memory.
pub async fn read_up_to(mut res: reqwest::Response, max: usize) -> anyhow::Result<Vec<u8>> {
    let mut body = Vec::new();
    while let Some(part) = res.chunk().await? {
        if body.len() + part.len() > max {
            anyhow::bail!("the reply is over {max} bytes");
        }
        body.extend_from_slice(&part);
    }
    Ok(body)
}

/// MCX_SITE is Moneycontrol in its circuit breaker (breaker.rs): charts and quotes come from it.
pub const MCX_SITE: &str = "Moneycontrol";

/// get reads a Moneycontrol page or price, as a browser asks for it.
async fn get(a: &A, url: &str) -> anyhow::Result<(Vec<u8>, u16)> {
    let req = a
        .http
        .get(url)
        .timeout(Duration::from_secs(10))
        .header("User-Agent", USER_AGENT)
        .header("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,application/json;q=0.8,*/*;q=0.7")
        .header("Accept-Language", "en-US,en;q=0.9");
    let res = crate::general::breaker::call(MCX_SITE, req).await?;
    let status = res.status().as_u16();
    Ok((read_up_to(res, 2 << 20).await?, status))
}

/// expiries_from_html reads the expiry <select> options from Moneycontrol's commodity futures page.
async fn expiries_from_html(a: &A, url: &str) -> Vec<String> {
    let Ok((body, 200)) = get(a, url).await else { return Vec::new() };
    let (html, today) = (String::from_utf8_lossy(&body), today());
    let mut seen = BTreeSet::new();
    for block in SELECT_RE.find_iter(&html) {
        for m in OPTION_RE.captures_iter(block.as_str()) {
            if m[1] >= *today {
                seen.insert(m[1].to_string());
            }
        }
    }
    seen.into_iter().collect()
}

/// discover_expiries probes Moneycontrol's price feed month by month for active contracts (MCX contracts expire in a
/// month's first days) when the page is gated or lists too few. It looks up to 14 months ahead and stops once it has
/// found MIN_EXPIRIES + 1 that root has not removed (skip).
async fn discover_expiries(a: &A, sym: &str, skip: &[String]) -> Vec<String> {
    let today = today();
    let n = Utc::now().with_timezone(&ist());
    let start = NaiveDate::from_ymd_opt(n.year(), n.month(), 1).unwrap_or_default();
    let mut valid: BTreeSet<String> = BTreeSet::new();
    let days = ["05", "04", "03", "02", "01", "06"];
    let mut offset = 0;
    while offset <= 14 && valid.iter().filter(|d| !skip.contains(d)).count() <= MIN_EXPIRIES {
        let mut batch = Vec::new();
        for o in offset..offset + 2 {
            let ym = start.checked_add_months(Months::new(o)).unwrap_or(start).format("%Y-%m").to_string();
            for d in days {
                let iso = format!("{ym}-{d}");
                if iso >= today {
                    batch.push(iso);
                }
            }
        }
        let tries = batch.iter().map(|exp| async move { (exp.clone(), quote_for(a, sym, exp).await) });
        for (exp, res) in futures::future::join_all(tries).await {
            if res.is_ok() {
                valid.insert(exp);
            }
        }
        offset += 2;
    }
    valid.into_iter().take(6).collect()
}

/// dates joins date lists into one, sorted, each date once.
fn dates(lists: &[&[String]]) -> Vec<String> {
    lists.iter().flat_map(|l| l.iter()).filter(|d| !d.is_empty()).cloned().collect::<BTreeSet<_>>().into_iter().collect()
}

/// active_expiries is a metal's active contracts: the fetched dates and root's own, less the ones root removed, from
/// today (IST) on, nearest first. The default is root's choice while it is active, else the nearest.
fn active_expiries(d: &ExpiryDoc) -> Vec<ExpiryItem> {
    let today = today();
    let fetched_at = d.fetched_at.filter(|t| !t.is_zero()).map(|t| t.chrono().format("%Y-%m-%dT%H:%M:%SZ").to_string()).unwrap_or_default();
    let mut out: Vec<ExpiryItem> = dates(&[&d.expiries, &d.added])
        .into_iter()
        .filter(|x| *x >= today && !d.removed.contains(x))
        .map(|x| ExpiryItem {
            commodity: d.id.clone(),
            source: if d.expiries.contains(&x) { "auto" } else { "root" }.into(),
            default: x == d.default,
            expiry_date: x,
            fetched_at: fetched_at.clone(),
        })
        .collect();
    if !out.is_empty() && !out.iter().any(|i| i.default) {
        out[0].default = true;
    }
    out
}

/// default_expiry is the contract every company's price follows: the one marked default.
fn default_expiry(items: &[ExpiryItem]) -> String {
    items.iter().find(|i| i.default).or(items.first()).map(|i| i.expiry_date.clone()).unwrap_or_default()
}

async fn read_doc(a: &A, sym: &str) -> Result<ExpiryDoc, crate::db::DbError> {
    let d = a.db.collection("mcx_expiries").find_one(doc! {"_id": sym}, FindOpts::new()).await?;
    Ok(d.map(|d| ExpiryDoc::from_doc(sym, &d)).unwrap_or_else(|| ExpiryDoc { id: sym.to_string(), ..Default::default() }))
}

/// refresh_expiries fetches fresh active expiry dates from Moneycontrol and stores them. The futures page comes first;
/// when it lists fewer than MIN_EXPIRIES the price feed is probed for more, and when even that falls short the dates
/// fetched before that have not passed are kept with them. Root's own and removed dates stay as root left them.
async fn refresh_expiries(a: &A, sym: &str) -> anyhow::Result<Vec<ExpiryItem>> {
    let Some(url) = page_url(sym) else { anyhow::bail!("Unsupported commodity: {sym}") };
    let mut d = read_doc(a, sym).await?;
    let enough = |list: &[String]| {
        let mut probe = d.clone();
        probe.expiries = list.to_vec();
        active_expiries(&probe).len() >= MIN_EXPIRIES
    };
    let mut got = expiries_from_html(a, url).await;
    if !enough(&got) {
        let more = discover_expiries(a, sym, &d.removed).await;
        got = dates(&[&got, &more]);
    }
    if !enough(&got) {
        let today = today();
        let kept: Vec<String> = d.expiries.iter().filter(|x| **x >= today).cloned().collect();
        got = dates(&[&got, &kept]);
    }
    if got.is_empty() {
        anyhow::bail!("unable to discover active expiry dates for {sym}");
    }
    let at = now();
    a.db.collection("mcx_expiries").upsert_one(doc! {"_id": sym}, doc! {"$set": {"expiries": &got, "fetched_at": at.bson()}}).await?;
    forget();
    (d.expiries, d.fetched_at) = (got, Some(at));
    Ok(active_expiries(&d))
}

/// TRIED is when each metal's expiries were last fetched because too few were left: while some are, they are asked again
/// at most every 15 minutes, so a Moneycontrol that lists only two is not asked on every quote.
static TRIED: LazyLock<Mutex<HashMap<String, Instant>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn may_try(sym: &str) -> bool {
    let mut t = TRIED.lock();
    if t.get(sym).is_some_and(|at| at.elapsed() < Duration::from_secs(900)) {
        return false;
    }
    t.insert(sym.to_string(), Instant::now());
    true
}

/// ensure_active returns a metal's active expiries. When fewer than MIN_EXPIRIES are left it fetches fresh ones by
/// itself: at once when none is left, else at most every 15 minutes, keeping the ones left should Moneycontrol not answer.
async fn ensure_active(a: &A, sym: &str) -> anyhow::Result<Vec<ExpiryItem>> {
    let d = read_doc(a, sym).await?;
    let items = active_expiries(&d);
    if items.len() >= MIN_EXPIRIES || (!items.is_empty() && !may_try(sym)) {
        return Ok(items);
    }
    match refresh_expiries(a, sym).await {
        Ok(fresh) => Ok(fresh),
        Err(e) if !items.is_empty() => {
            tracing::warn!("mcx expiries {sym}: {e}");
            Ok(items)
        }
        Err(e) => Err(e),
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct PriceResp {
    code: String,
    message: String,
    data: PriceData,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct PriceData {
    symbol: String,
    #[serde(rename = "EXPIRY")]
    expiry: String,
    last_price: String,
    change: String,
    per_change: String,
    prev_close: String,
    price_unit: String,
    lastupd_time: String,
    lastupd_epoch: String,
    open_price: String,
    high_price: String,
    low_price: String,
    traded_vol: String,
    open_int: String,
}

/// QuoteErr is why a quote could not be read; stale: Moneycontrol does not know the contract (it expired or never was).
struct QuoteErr {
    stale: bool,
    err: anyhow::Error,
}

impl<T: Into<anyhow::Error>> From<T> for QuoteErr {
    fn from(e: T) -> Self {
        QuoteErr { stale: false, err: e.into() }
    }
}

/// quote_for reads one contract's live quote from Moneycontrol and keeps its whole reply.
async fn quote_for(a: &A, sym: &str, expiry: &str) -> Result<Quote, QuoteErr> {
    let url = format!("https://priceapi.moneycontrol.com/pricefeed/mcx/commodityfutures/{sym}?expiry={expiry}");
    let (body, status) = get(a, &url).await?;
    if status != 200 {
        return Err(anyhow::anyhow!("Moneycontrol returned HTTP {status} for {sym}").into());
    }
    let parsed: PriceResp = serde_json::from_slice(&body)?;
    if parsed.code != "200" || parsed.data.expiry.is_empty() {
        return Err(QuoteErr { stale: true, err: anyhow::anyhow!("{}", parsed.message) });
    }
    if let Ok(whole) = serde_json::from_slice::<Value>(&body) {
        if let Some(Value::Object(data)) = whole.get("data") {
            keep_quote(a, sym, data).await;
        }
    }
    let d = parsed.data;
    // Every price goes out a kilogram: Gold's "10GRMS" quote is multiplied by 100, Silver's "KGS" stays.
    let factor = kg_factor(sym, &d.price_unit);
    let num = |v: &str| v.trim().parse::<f64>().unwrap_or(0.0);
    let epoch = num(&d.lastupd_epoch) as i64;
    Ok(Quote {
            symbol: d.symbol.clone(),
            expiry: d.expiry.clone(),
            last_price: kg_string(&d.last_price, factor),
            change: kg_string(&d.change, factor),
            per_change: d.per_change.clone(),
            prev_close: kg_string(&d.prev_close, factor),
            price_unit: "KG".into(),
            quote_unit: quote_unit(factor),
            lastupd_time: d.lastupd_time.clone(),
            open: kg_string(&d.open_price, factor),
            high: kg_string(&d.high_price, factor),
            low: kg_string(&d.low_price, factor),
            price_paise: paise_kg(num(&d.last_price), factor),
            open_paise: paise_kg(num(&d.open_price), factor),
            high_paise: paise_kg(num(&d.high_price), factor),
            low_paise: paise_kg(num(&d.low_price), factor),
            volume: num(&d.traded_vol) as i64,
            open_interest: num(&d.open_int) as i64,
            updated: (epoch > 0).then(|| Time::from_ms(epoch)),
        })
}

/// keep_quote stores Moneycontrol's whole quote of a contract in mcx_quotes, every field as Moneycontrol sends it, one
/// document a trade: the same last-update stamp read again keeps the one document.
async fn keep_quote(a: &A, sym: &str, data: &serde_json::Map<String, Value>) {
    let Some(exp) = data.get("EXPIRY").and_then(Value::as_str).filter(|e| !e.is_empty()) else { return };
    let at_now = now();
    let stamp = data.get("lastupd").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string).unwrap_or_else(|| at_now.chrono().format("%Y%m%d%H%M%S").to_string());
    let epoch = match data.get("lastupdEpoch") {
        Some(Value::String(s)) => s.trim().parse::<i64>().unwrap_or(0),
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0),
        _ => 0,
    };
    let at = if epoch > 0 { Time::from_ms(epoch) } else { at_now };
    let d = bson::serialize_to_bson(data).unwrap_or(Bson::Null);
    let res = a
        .db
        .collection("mcx_quotes")
        .upsert_one(doc! {"_id": format!("{sym}:{exp}:{stamp}")}, doc! {"$set": {"sym": sym, "exp": exp, "at": at.bson(), "d": d, "u_at": at_now.bson()}, "$setOnInsert": {"f_at": at_now.bson()}})
        .await;
    if let Err(e) = res {
        tracing::warn!("mcx quote {sym} {exp}: {e}");
    }
}

/// fetch_quote reads a metal's live quote: of the default contract (root's choice, else the nearest), or of the nearest
/// one when asked. A contract Moneycontrol no longer knows has the expiries fetched again once, and the nearest one is
/// tried when root's default still fails.
async fn fetch_quote(a: &A, sym: &str, nearest: bool) -> anyhow::Result<Quote> {
    let mut items = ensure_active(a, sym).await?;
    if items.is_empty() {
        anyhow::bail!("no active {sym} contract");
    }
    let pick = |items: &[ExpiryItem]| if nearest { items[0].expiry_date.clone() } else { default_expiry(items) };
    let mut last = match quote_for(a, sym, &pick(&items)).await {
        Ok(q) => return Ok(q),
        Err(e) if !e.stale => return Err(e.err),
        Err(e) => e.err,
    };
    // Moneycontrol rejected the contract (it rolled over, or root added a day it does not know): fetch again, once.
    if let Ok(fresh) = refresh_expiries(a, sym).await {
        if !fresh.is_empty() {
            items = fresh;
            match quote_for(a, sym, &pick(&items)).await {
                Ok(q) => return Ok(q),
                Err(e) => last = e.err,
            }
        }
    }
    if pick(&items) != items[0].expiry_date {
        return quote_for(a, sym, &items[0].expiry_date).await.map_err(|e| e.err);
    }
    Err(last)
}

/// LIVE keeps the last quotes a minute: every dashboard that opens asks for them, and one read a minute serves all.
static LIVE: Mutex<Option<(Instant, Value)>> = Mutex::new(None);

/// forget drops the kept quotes: the expiries or root's default changed, so the next read follows them.
fn forget() {
    *LIVE.lock() = None;
}

/// can_live_rate: root, and the people root lets in, see live rates.
fn can_live_rate(c: &Ctx) -> bool {
    let u = c.actor();
    u.root || u.live_rate
}

/// mcx_prices: GET /mcx/prices is the default contract's quote of SILVER and GOLD, rupees a kilogram: the dashboard
/// and the Alt+R rates window of every page.
pub async fn mcx_prices(a: A, c: Ctx) -> Res {
    if !can_live_rate(&c) {
        return Err(fail(403, "Live rates are for the root account and the people it lets in"));
    }
    // One request at a time asks Moneycontrol; the ones waiting get what it brought, a failure too for half a minute.
    static ASK: tokio::sync::Mutex<Option<Instant>> = tokio::sync::Mutex::const_new(None);
    let mut failed = ASK.lock().await;
    if let Some((at, data)) = LIVE.lock().clone() {
        if at.elapsed() < Duration::from_secs(60) {
            return ok(200, "MCX prices loaded", &data);
        }
    }
    if failed.is_some_and(|at| at.elapsed() < Duration::from_secs(30)) {
        return Err(fail(502, "Could not fetch MCX live prices right now"));
    }
    *failed = Some(Instant::now());
    let (silver, gold) = tokio::join!(fetch_quote(&a, "SILVER", false), fetch_quote(&a, "GOLD", false));
    let (Ok(silver), Ok(gold)) = (silver, gold) else { return Err(fail(502, "Could not fetch MCX live prices right now")) };
    let data = json!({"fetchedAt": Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string(), "gold": gold, "silver": silver});
    *LIVE.lock() = Some((Instant::now(), data.clone()));
    *failed = None;
    ok(200, "MCX prices loaded", &data)
}

/// mcx_expiries: GET /mcx/expiries is the active expiry dates of SILVER and GOLD, the default marked.
pub async fn mcx_expiries(a: A, c: Ctx) -> Res {
    if !can_live_rate(&c) {
        return Err(fail(403, "Live rates are for the root account and the people it lets in"));
    }
    let (silver, gold) = tokio::join!(ensure_active(&a, "SILVER"), ensure_active(&a, "GOLD"));
    let (Ok(silver), Ok(gold)) = (silver, gold) else { return Err(fail(502, "Could not load MCX expiry dates")) };
    ok(200, "MCX expiries loaded", &json!({"gold": gold, "silver": silver}))
}

// ----- the master console's MCX tab (root only) -----

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Kept {
    last_price: String,
    change: String,
    per_change: String,
    updated: String,
    at: Time,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RootMetal {
    commodity: String,
    expiries: Vec<ExpiryItem>,
    removed: Vec<String>,
    /// Root's choice; blank: the nearest.
    default: String,
    /// The contract every company's price follows now.
    shown: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    fetched_at: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    changed_at: String,
    quotes: BTreeMap<String, Kept>,
    kept: i64,
}

/// root_metal reads a metal's expiries (fetching fresh ones should too few be left) and each active contract's last
/// kept quote.
async fn root_metal(a: &A, sym: &str) -> Result<RootMetal, E> {
    if let Err(e) = ensure_active(a, sym).await {
        tracing::warn!("mcx expiries {sym}: {e}");
    }
    let d = read_doc(a, sym).await?;
    let today = today();
    let expiries = active_expiries(&d);
    let mut removed: Vec<String> = d.removed.iter().filter(|x| **x >= today).cloned().collect();
    removed.sort();
    let iso = |t: Option<Time>| t.filter(|t| !t.is_zero()).map(|t| t.chrono().format("%Y-%m-%dT%H:%M:%SZ").to_string()).unwrap_or_default();
    let mut m = RootMetal {
        commodity: sym.into(),
        default: if expiries.iter().any(|i| i.expiry_date == d.default) { d.default.clone() } else { String::new() },
        shown: default_expiry(&expiries),
        fetched_at: iso(d.fetched_at),
        changed_at: iso(d.updated_at),
        removed,
        quotes: BTreeMap::new(),
        kept: 0,
        expiries,
    };
    for e in &m.expiries {
        let found = a
            .db
            .collection("mcx_quotes")
            .find_one(
                doc! {"sym": sym, "exp": &e.expiry_date},
                FindOpts::new().sort(doc! {"at": -1}).projection(doc! {"at": 1, "d.lastPrice": 1, "d.change": 1, "d.perChange": 1, "d.priceUnit": 1, "d.lastupdTime": 1}),
            )
            .await;
        let Ok(Some(q)) = found else { continue };
        let dd = q.get_document("d").cloned().unwrap_or_default();
        let s = |k: &str| dd.get_str(k).unwrap_or_default().to_string();
        let factor = kg_factor(sym, &s("priceUnit"));
        let at = q.get_datetime("at").map(|t| Time::from_ms(t.timestamp_millis())).unwrap_or_default();
        m.quotes.insert(e.expiry_date.clone(), Kept { last_price: kg_string(&s("lastPrice"), factor), change: kg_string(&s("change"), factor), per_change: s("perChange"), updated: s("lastupdTime"), at });
    }
    m.kept = a.db.collection("mcx_quotes").count(doc! {"sym": sym}).await.unwrap_or(0);
    Ok(m)
}

/// root_state is both metals for the master console.
async fn root_state(a: &A) -> Result<Value, E> {
    let (gold, silver) = tokio::join!(root_metal(a, "GOLD"), root_metal(a, "SILVER"));
    Ok(json!({"gold": crate::m::json(&gold?), "minimum": MIN_EXPIRIES, "silver": crate::m::json(&silver?)}))
}

/// root_mcx: GET /root/mcx is the master console's MCX tab.
pub async fn root_mcx(a: A, _c: Ctx) -> Res {
    let st = root_state(&a).await?;
    ok(200, "MCX expiries", &st)
}

/// root_mcx_refresh: POST /root/mcx/refresh fetches both metals' expiries from Moneycontrol now, and every active
/// contract's quote, so the tab shows each one's price.
pub async fn root_mcx_refresh(a: A, c: Ctx) -> Res {
    let each = SYMBOLS.map(|sym| {
        let a = a.clone();
        async move {
            let items = refresh_expiries(&a, sym).await?;
            let _ = futures::future::join_all(items.iter().map(|e| quote_for(&a, sym, &e.expiry_date))).await;
            Ok::<_, anyhow::Error>(())
        }
    });
    for r in futures::future::join_all(each).await {
        if let Err(e) = r {
            tracing::warn!("mcx refresh: {e}");
            return Err(fail(502, "Moneycontrol did not answer with expiry dates; try again in a few minutes"));
        }
    }
    let st = root_state(&a).await?;
    audit::change(&a, &c, "fetched MCX expiries", "mcx_expiries", "all", "MCX expiry dates were fetched again from Moneycontrol", None, None).await.map_err(E::from)?;
    ok(200, "MCX expiries fetched again", &st)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RootIn {
    commodity: String,
    date: String,
}

/// root_change checks the commodity and date of root's change (a blank date only where blank allows it) and gives the
/// metal's document as it was.
async fn root_change(a: &A, input: &mut RootIn, blank: bool) -> Result<ExpiryDoc, E> {
    input.commodity = input.commodity.trim().to_uppercase();
    input.date = input.date.trim().to_string();
    if !SYMBOLS.contains(&input.commodity.as_str()) {
        return Err(E::Http(400, "Choose GOLD or SILVER".into()));
    }
    if !(blank && input.date.is_empty()) && NaiveDate::parse_from_str(&input.date, "%Y-%m-%d").is_err() {
        return Err(E::Http(400, "Enter the expiry date as YYYY-MM-DD".into()));
    }
    Ok(read_doc(a, &input.commodity).await?)
}

/// root_save writes root's change to a metal's expiries, logs it and replies with the tab's state.
async fn root_save(a: &A, c: &Ctx, input: &RootIn, before: &ExpiryDoc, mut update: Document, words: &str) -> Res {
    let mut set = update.get_document("$set").cloned().unwrap_or_default();
    set.insert("by", c.actor().id.clone());
    set.insert("u_at", now().bson());
    update.insert("$set", set);
    a.db.collection("mcx_expiries").upsert_one(doc! {"_id": &input.commodity}, update).await.map_err(E::from)?;
    forget();
    let after = read_doc(a, &input.commodity).await.map_err(E::from)?;
    audit::change(a, c, "changed MCX expiries", "mcx_expiries", &input.commodity, words, Some(&before.snap()), Some(&after.snap())).await.map_err(E::from)?;
    // Fewer than the minimum left (root removed one): fresh dates are fetched now rather than on the next quote.
    if active_expiries(&after).len() < MIN_EXPIRIES {
        if let Err(e) = refresh_expiries(a, &input.commodity).await {
            tracing::warn!("mcx expiries {}: {e}", input.commodity);
        }
    }
    if words.contains("follows") {
        let b = a.clone();
        tokio::spawn(async move { fill_history(&b).await });
    }
    let st = root_state(a).await?;
    ok(200, words, &st)
}

/// root_mcx_add: POST /root/mcx/expiries {commodity, date} adds an expiry date for every company. Moneycontrol is asked
/// whether the contract exists first; a day it does not know is refused, and one it could not be asked about is added.
pub async fn root_mcx_add(a: A, c: Ctx) -> Res {
    let mut input: RootIn = c.bind("Invalid expiry")?;
    let before = root_change(&a, &mut input, false).await?;
    if input.date < today() {
        return Err(fail(422, "That expiry date has passed"));
    }
    let name = input.commodity.to_lowercase();
    let mut words = format!("MCX {name} expiry {} added", date_label(&input.date));
    match quote_for(&a, &input.commodity, &input.date).await {
        Err(e) if e.stale => return Err(fail(422, format!("Moneycontrol has no MCX {name} contract expiring on {}", date_label(&input.date)))),
        Err(_) => words += "; Moneycontrol could not be asked about it now",
        Ok(_) => {}
    }
    let update = doc! {"$addToSet": {"add": &input.date}, "$pull": {"del": &input.date}};
    root_save(&a, &c, &input, &before, update, &words).await
}

/// root_mcx_remove: DELETE /root/mcx/expiries/:commodity/:date removes an expiry date for every company. It stays
/// removed when Moneycontrol lists it again; adding it again brings it back. Removing the default makes the nearest the
/// default.
pub async fn root_mcx_remove(a: A, c: Ctx) -> Res {
    let mut input = RootIn { commodity: c.param("commodity").to_string(), date: c.param("date").to_string() };
    let before = root_change(&a, &mut input, false).await?;
    let mut update = doc! {"$addToSet": {"del": &input.date}, "$pull": {"add": &input.date}};
    if before.default == input.date {
        update.insert("$unset", doc! {"def": ""});
    }
    let words = format!("MCX {} expiry {} removed", input.commodity.to_lowercase(), date_label(&input.date));
    root_save(&a, &c, &input, &before, update, &words).await
}

/// root_mcx_default: PUT /root/mcx/default {commodity, date} sets the contract every company's MCX price follows; a
/// blank date follows the nearest. The date must be one of the metal's active expiries.
pub async fn root_mcx_default(a: A, c: Ctx) -> Res {
    let mut input: RootIn = c.bind("Invalid default expiry")?;
    let before = root_change(&a, &mut input, true).await?;
    let name = input.commodity.to_lowercase();
    if input.date.is_empty() {
        return root_save(&a, &c, &input, &before, doc! {"$unset": {"def": ""}}, &format!("MCX {name} now follows the nearest expiry")).await;
    }
    if !active_expiries(&before).iter().any(|i| i.expiry_date == input.date) {
        return Err(fail(422, "Add that expiry date first; only an active one can be the default"));
    }
    let words = format!("MCX {name} now follows the {} expiry", date_label(&input.date));
    root_save(&a, &c, &input, &before, doc! {"$set": {"def": &input.date}}, &words).await
}

// ----- the price history -----

/// auto_mcx stores the price every trading hour, and once a day (and at start) fills the history from the charts and
/// fetches the expiries again, so a new contract shows before one is needed.
pub fn auto_mcx(a: &A) {
    let a = a.clone();
    tokio::spawn(async move {
        tokio::select! {
            _ = a.quit.cancelled() => return,
            _ = tokio::time::sleep(Duration::from_secs(40)) => {}
        }
        crate::general::lead::turn().await;
        fill_history(&a).await;
        let (mut last_hour, mut last_fill) = (String::new(), today());
        loop {
            tokio::select! {
                _ = a.quit.cancelled() => return,
                _ = tokio::time::sleep(Duration::from_secs(300)) => {}
            }
            crate::general::lead::turn().await;
            let n = Utc::now();
            let day = today();
            if day != last_fill && n.with_timezone(&ist()).hour() >= 1 {
                last_fill = day;
                for sym in SYMBOLS {
                    if let Err(e) = refresh_expiries(&a, sym).await {
                        tracing::warn!("mcx expiries {sym}: {e}");
                    }
                }
                fill_history(&a).await;
            }
            let hour = n.format("%Y-%m-%dT%H").to_string();
            // calendar.rs knows MCX's hours and holidays; a halt it does not know of is caught by the quote itself, whose
            // last trade stays old.
            if !calendar::mcx_open(n.timestamp_millis()) || hour == last_hour {
                continue;
            }
            if record_hour(&a).await {
                last_hour = hour;
            }
        }
    });
}

/// record_hour stores this hour's live price of each symbol from its default contract; false when a quote could not be
/// read (tried again in five minutes). A quote whose last trade is over two hours old is a holiday or a halt.
async fn record_hour(a: &A) -> bool {
    let mut done = true;
    for sym in SYMBOLS {
        let q = match fetch_quote(a, sym, false).await {
            Ok(q) => q,
            Err(e) => {
                tracing::warn!("mcx hour {sym}: {e}");
                done = false;
                continue;
            }
        };
        // The other active contracts' whole quotes are kept too, so every contract has its hours.
        if let Ok(items) = ensure_active(a, sym).await {
            for e in items.iter().filter(|e| e.expiry_date != q.expiry) {
                let _ = quote_for(a, sym, &e.expiry_date).await;
            }
        }
        let Some(updated) = q.updated else { continue };
        if now().ms() - updated.ms() > 2 * 3600 * 1000 {
            continue;
        }
        let n = Utc::now();
        let at = Utc.with_ymd_and_hms(n.year(), n.month(), n.day(), n.hour(), 0, 0).single().unwrap_or(n);
        let (px, stamp) = (q.price_paise, now());
        let mut set = doc! {"sym": sym, "exp": &q.expiry, "at": Time::from_chrono(at).bson(), "px": px, "src": "live", "u_at": stamp.bson()};
        if q.volume > 0 {
            set.insert("vol", q.volume);
        }
        if q.open_interest > 0 {
            set.insert("oi", q.open_interest);
        }
        let id = format!("{sym}:{}", at.format("%Y-%m-%dT%H"));
        let res = a.db.collection("mcx_ticks").upsert_one(doc! {"_id": id}, doc! {"$set": set, "$max": {"h": px}, "$min": {"l": px}, "$setOnInsert": {"o": px}}).await;
        if let Err(e) = res {
            tracing::warn!("mcx hour {sym}: {e}");
            done = false;
            continue;
        }
        let day = updated.chrono().with_timezone(&ist()).format("%Y-%m-%d").to_string();
        let mut dset = doc! {"sym": sym, "day": &day, "exp": &q.expiry, "c": px, "u_at": stamp.bson()};
        for (k, v) in [("o", q.open_paise), ("h", q.high_paise), ("l", q.low_paise)] {
            if v > 0 {
                dset.insert(k, v);
            }
        }
        if let Err(e) = a.db.collection("mcx_days").upsert_one(doc! {"_id": format!("{sym}:{day}")}, doc! {"$set": dset, "$setOnInsert": {"src": "live"}}).await {
            tracing::warn!("mcx day {sym}: {e}");
        }
    }
    done
}

/// Candle is one bar of Moneycontrol's chart history, its time in Unix seconds and prices in the quote's unit.
#[derive(Clone, Copy)]
struct Candle {
    t: i64,
    o: f64,
    h: f64,
    l: f64,
    c: f64,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ChartResp {
    s: String,
    t: Vec<i64>,
    o: Vec<Option<f64>>,
    h: Vec<Option<f64>>,
    l: Vec<Option<f64>>,
    c: Vec<Option<f64>>,
}

/// chart reads a contract's bars ("60" hourly, "1D" daily) between from and to (Unix seconds). A contract Moneycontrol
/// does not know answers no bars and no error.
async fn chart(a: &A, sym: &str, expiry: &str, resolution: &str, from: i64, to: i64) -> anyhow::Result<Vec<Candle>> {
    let url = format!("https://priceapi.moneycontrol.com/techCharts/commodity/history?symbol={sym}_{expiry}_MCX&resolution={resolution}&from={from}&to={to}");
    let (body, status) = get(a, &url).await?;
    if status != 200 {
        anyhow::bail!("Moneycontrol charts answered HTTP {status}");
    }
    let Ok(r) = serde_json::from_slice::<ChartResp>(&body) else { return Ok(Vec::new()) };
    if r.s != "ok" {
        return Ok(Vec::new());
    }
    let at = |xs: &[Option<f64>], i: usize| xs.get(i).copied().flatten().unwrap_or(0.0);
    Ok(r
        .t
        .iter()
        .enumerate()
        .filter_map(|(i, &t)| {
            let mut c = Candle { t, o: at(&r.o, i), h: at(&r.h, i), l: at(&r.l, i), c: at(&r.c, i) };
            if c.c <= 0.0 {
                return None;
            }
            if c.o <= 0.0 {
                c.o = c.c;
            }
            Some(c)
        })
        .collect())
}

/// Contract is one contract's history: its daily and hourly bars.
struct Contract {
    expiry: String,
    daily: Vec<Candle>,
    hourly: Vec<Candle>,
}

static FILLING: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

/// fill_history fills mcx_days and mcx_ticks from the chart history. The first time (under 200 days stored) it finds
/// every contract of the last two years; afterwards it reads only the active contracts' last weeks. History never
/// overwrites a live hour's volume or open interest.
pub async fn fill_history(a: &A) {
    let Ok(_held) = FILLING.get_or_init(|| tokio::sync::Mutex::new(())).try_lock() else { return };
    for sym in SYMBOLS {
        let stored = match a.db.collection("mcx_days").count(doc! {"sym": sym}).await {
            Ok(n) => n,
            Err(e) => {
                tracing::warn!("mcx history {sym}: {e}");
                continue;
            }
        };
        let active = ensure_active(a, sym).await.unwrap_or_else(|e| {
            tracing::warn!("mcx history {sym}: {e}");
            Vec::new()
        });
        let def = default_expiry(&active);
        let n = Utc::now().timestamp();
        let mut contracts = if stored < 200 { find_contracts(a, sym, n).await } else { Vec::new() };
        for (i, e) in active.iter().enumerate() {
            if (i >= 2 && e.expiry_date != def) || contracts.iter().any(|c| c.expiry == e.expiry_date) {
                continue;
            }
            let from = if stored >= 200 { n - 21 * 86400 } else { n - 400 * 86400 };
            match chart(a, sym, &e.expiry_date, "1D", from, n).await {
                Ok(daily) => contracts.push(Contract { expiry: e.expiry_date.clone(), daily, hourly: Vec::new() }),
                Err(err) => tracing::warn!("mcx history {sym} {}: {err}", e.expiry_date),
            }
        }
        for c in &mut contracts {
            let from = if stored >= 200 { n - 10 * 86400 } else { n - 400 * 86400 };
            match chart(a, sym, &c.expiry, "60", from, n).await {
                Ok(h) => c.hourly = h,
                Err(e) => tracing::warn!("mcx hours {sym} {}: {e}", c.expiry),
            }
        }
        if let Err(e) = store_contracts(a, sym, &def, contracts).await {
            tracing::warn!("mcx history {sym}: {e}");
        }
    }
}

/// find_contracts finds the contracts that expired over the last two years and the ones running now, with their daily
/// bars: a month's first week is tried day by day, four at a time, until one answers.
async fn find_contracts(a: &A, sym: &str, n: i64) -> Vec<Contract> {
    let t = Utc::now().with_timezone(&ist());
    let first = NaiveDate::from_ymd_opt(t.year(), t.month(), 1).unwrap_or_default();
    let mut out = Vec::new();
    for back in (-8i32..=25).rev() {
        let month = if back >= 0 { first.checked_sub_months(Months::new(back as u32)) } else { first.checked_add_months(Months::new((-back) as u32)) }.unwrap_or(first);
        let candidates: Vec<String> = [5, 4, 3, 6, 2, 1, 7].iter().map(|d| (month + chrono::Duration::days(d - 1)).format("%Y-%m-%d").to_string()).collect();
        for chunk in candidates.chunks(4) {
            let tries = chunk.iter().map(|expiry| async move {
                let exp = NaiveDate::parse_from_str(expiry, "%Y-%m-%d").ok()?.and_hms_opt(0, 0, 0)?.and_utc().timestamp();
                let to = (exp + 86400).min(n);
                let daily = chart(a, sym, expiry, "1D", to - 420 * 86400, to).await.ok()?;
                (!daily.is_empty()).then(|| Contract { expiry: expiry.clone(), daily, hourly: Vec::new() })
            });
            out.extend(futures::future::join_all(tries).await.into_iter().flatten());
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    out
}

/// store_contracts stitches the contracts into one series: past trading days come from the contract that was nearest
/// then, while recent trading days prefer def (root's default expiry) when it has them.
async fn store_contracts(a: &A, sym: &str, def: &str, mut contracts: Vec<Contract>) -> anyhow::Result<()> {
    contracts.sort_by(|x, y| x.expiry.cmp(&y.expiry));
    let def_idx = if def.is_empty() { None } else { contracts.iter().position(|c| c.expiry == def) };
    let def_from = (Utc::now().with_timezone(&ist()).date_naive() - chrono::Duration::days(30)).format("%Y-%m-%d").to_string();
    let factor = kg_factor(sym, "");
    let stamp = now();
    // The days MCX holds a session, by its calendar: a weekend's special ones too (Diwali, the Budget).
    let session = |t: i64| calendar::is_trading_day(ist_day_of_millis(t * 1000));
    let ist_day = |t: i64| Utc.timestamp_opt(t, 0).single().unwrap_or_default().with_timezone(&ist()).format("%Y-%m-%d").to_string();
    // pick keeps each key from def in the recent window when available, otherwise the nearest eligible contract.
    let pick = |daily: bool| -> HashMap<String, (Candle, String)> {
        let mut by_contract: Vec<HashMap<String, Candle>> = Vec::with_capacity(contracts.len());
        let mut keys: HashMap<String, String> = HashMap::new();
        for c in &contracts {
            let mut m = HashMap::new();
            for b in if daily { &c.daily } else { &c.hourly } {
                let day = ist_day(b.t);
                let key = if daily { day.clone() } else { Utc.timestamp_opt(b.t, 0).single().unwrap_or_default().format("%Y-%m-%dT%H").to_string() };
                if session(b.t) && day < c.expiry {
                    m.insert(key.clone(), *b);
                    keys.insert(key, day);
                }
            }
            by_contract.push(m);
        }
        let mut out = HashMap::new();
        for (key, day) in keys {
            if let Some(i) = def_idx {
                if day >= def_from && *day < *def {
                    if let Some(b) = by_contract[i].get(&key) {
                        out.insert(key, (*b, def.to_string()));
                        continue;
                    }
                }
            }
            let mut tried = 0;
            for (i, c) in contracts.iter().enumerate() {
                if c.expiry <= day {
                    continue;
                }
                if let Some(b) = by_contract[i].get(&key) {
                    out.insert(key.clone(), (*b, c.expiry.clone()));
                    break;
                }
                tried += 1;
                if tried == 2 {
                    break;
                }
            }
        }
        out
    };
    let low = |l: f64, c: f64| if l <= 0.0 { c } else { l.min(c) };
    let (days, hours) = (pick(true), pick(false));
    let day_models: Vec<WriteModel> = days
        .iter()
        .map(|(day, (b, exp))| WriteModel::UpdateOne {
            filter: doc! {"_id": format!("{sym}:{day}")},
            update: doc! {"$set": {"sym": sym, "day": day, "exp": exp, "o": paise_kg(b.o, factor), "h": paise_kg(b.h.max(b.c), factor), "l": paise_kg(low(b.l, b.c), factor), "c": paise_kg(b.c, factor), "u_at": stamp.bson()}, "$setOnInsert": {"src": "hist"}}.into(),
            upsert: true,
            array_filters: Vec::new(),
        })
        .collect();
    let hour_models: Vec<WriteModel> = hours
        .iter()
        .map(|(hour, (b, exp))| {
            let at = chrono::NaiveDateTime::parse_from_str(&format!("{hour}:00:00"), "%Y-%m-%dT%H:%M:%S").map(|t| t.and_utc()).unwrap_or_default();
            WriteModel::UpdateOne {
                filter: doc! {"_id": format!("{sym}:{hour}")},
                update: doc! {"$set": {"sym": sym, "exp": exp, "at": Time::from_chrono(at).bson(), "o": paise_kg(b.o, factor), "h": paise_kg(b.h.max(b.c), factor), "l": paise_kg(low(b.l, b.c), factor), "px": paise_kg(b.c, factor), "u_at": stamp.bson()}, "$setOnInsert": {"src": "hist"}}.into(),
                upsert: true,
                array_filters: Vec::new(),
            }
        })
        .collect();
    for (name, list) in [("mcx_days", day_models), ("mcx_ticks", hour_models)] {
        for chunk in list.chunks(1000) {
            a.db.collection(name).bulk_write(chunk.to_vec(), false).await?;
        }
    }
    // A weekend day an earlier version stored from a far contract is not a session: drop it.
    let today_n = today_number();
    let weekends: Vec<String> = (today_n - 400..=today_n).filter(|d| matches!(calendar::weekday(*d), 0 | 6) && !calendar::is_trading_day(*d)).map(day_string).collect();
    a.db.collection("mcx_days").delete_many(doc! {"sym": sym, "src": "hist", "day": {"$in": weekends}}).await?;
    if days.len() + hours.len() > 0 {
        tracing::info!("mcx history {sym}: {} days and {} hours stored from {} contracts", days.len(), hours.len(), contracts.len());
    }
    Ok(())
}

/// mcx_history: GET /mcx/history?symbol=GOLD&hours=168&days=365 is the stored hourly prices and daily closes of a
/// symbol, every price in paise a kilogram.
pub async fn mcx_history(a: A, c: Ctx) -> Res {
    if !can_live_rate(&c) {
        return Err(fail(403, "Live rates are for the root account and the people it lets in"));
    }
    let sym = c.query_or("symbol", "GOLD").trim().to_uppercase();
    if !SYMBOLS.contains(&sym.as_str()) {
        return Err(fail(400, "Choose GOLD or SILVER"));
    }
    let hours = c.query_or("hours", "168").parse::<i64>().unwrap_or(0).clamp(1, 24 * 90);
    let days = c.query_or("days", "365").parse::<i64>().unwrap_or(0).clamp(1, 800);
    let since = Time::from_ms(now().ms() - hours * 3600 * 1000);
    let from = (Utc::now().with_timezone(&ist()).date_naive() - chrono::Duration::days(days)).format("%Y-%m-%d").to_string();
    let ticks = a.db.collection("mcx_ticks").find(doc! {"sym": &sym, "at": {"$gte": since.bson()}}, FindOpts::new().sort(doc! {"at": 1})).await.map_err(E::from)?;
    let closes = a.db.collection("mcx_days").find(doc! {"sym": &sym, "day": {"$gte": from}}, FindOpts::new().sort(doc! {"day": 1})).await.map_err(E::from)?;
    let i = |d: &Document, k: &str| crate::general::util::bson_i64(d.get(k));
    let s = |d: &Document, k: &str| d.get_str(k).unwrap_or_default().to_string();
    let put = |m: &mut serde_json::Map<String, Value>, k: &str, v: i64| {
        if v != 0 {
            m.insert(k.into(), v.into());
        }
    };
    let hours_out: Vec<Value> = ticks
        .iter()
        .map(|t| {
            let at = t.get_datetime("at").map(|x| Time::from_ms(x.timestamp_millis())).unwrap_or_default();
            let mut m = serde_json::Map::new();
            m.insert("symbol".into(), s(t, "sym").into());
            m.insert("expiry".into(), s(t, "exp").into());
            m.insert("at".into(), at.rfc3339().into());
            put(&mut m, "openPaise", i(t, "o"));
            put(&mut m, "highPaise", i(t, "h"));
            put(&mut m, "lowPaise", i(t, "l"));
            m.insert("pricePaise".into(), i(t, "px").into());
            put(&mut m, "volume", i(t, "vol"));
            put(&mut m, "openInterest", i(t, "oi"));
            m.insert("source".into(), s(t, "src").into());
            Value::Object(m)
        })
        .collect();
    let days_out: Vec<Value> = closes
        .iter()
        .map(|d| {
            let mut m = serde_json::Map::new();
            m.insert("symbol".into(), s(d, "sym").into());
            m.insert("day".into(), s(d, "day").into());
            m.insert("expiry".into(), s(d, "exp").into());
            put(&mut m, "openPaise", i(d, "o"));
            put(&mut m, "highPaise", i(d, "h"));
            put(&mut m, "lowPaise", i(d, "l"));
            m.insert("closePaise".into(), i(d, "c").into());
            m.insert("source".into(), s(d, "src").into());
            Value::Object(m)
        })
        .collect();
    ok(200, "MCX history", &json!({"days": days_out, "hours": hours_out, "symbol": sym, "unit": "kg"}))
}
