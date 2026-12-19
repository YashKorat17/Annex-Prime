//! Statistics → Deep Dive (v1.76): what a company's own sales show over time, worked out in the background and kept in
//! the statistics database, so the page reads stored answers and only the live fine is worked out as it is asked for.
//!
//!   deepdive       _id "tid:Gold", tid, c (metal), slot (the IST date and half day it was worked out for), at, data
//!                  (DeepDive as JSON text). Worked out when first asked for, then again in the background each half
//!                  day (morning and afternoon) for the companies that use it.
//!   festival_days  _id "diwali:2026-11-08", id, day, name (the calendar's own words), at: India's festival dates as the
//!                  public holiday calendar gives them, read once a day. The same for every company: no tid, by design.
//!   news           _id (a hash of the link), title, src, link, region (india or global), topic (gold, silver, market,
//!                  business, politics, world), day (IST), at, words (every word of the headline and every two-word
//!                  phrase): headlines read once a day, of bullion and of the whole market, business and politics, in
//!                  India and the world. The same for every company, by design.
//!   news_model     _id "GOLD" or "SILVER": each word's weight (how much the next-day MCX move was above or below the
//!                  usual one, in percent, after the days it was in the news, drawn toward a starting guess while it is
//!                  seldom seen), worked out once a day from every word of every headline.
//!   dd_jobs        _id "daily": the IST day the once-a-day round last ran, so a restart does not run it again.
//!
//! What it finds, for one metal:
//!   - repeat orders: a customer buys a product at a touch, sells it on, and comes back for the same product and touch.
//!     Each such line's usual gap and weight say when the next order is due.
//!   - MCX price and demand: how much the shop sells after MCX fell, held or rose over a week, the demand's elasticity
//!     to the price (weekly, trend taken out), buying after a sharp fall, the products most moved by price, and whether
//!     repeat buyers come back sooner after a fall.
//!   - festivals: each festival's past lift in sales and what it may bring next time.
//!   - trending categories: categories selling well above their own last 12 weeks (the product list marks them).
//!   - news: the news of the last days (bullion, markets, business, politics), each headline scored by its words'
//!     weights, and what they point to.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;
use std::time::Duration;

use bson::{doc, Bson};
use chrono::{DateTime, Timelike, Utc};
use regex::Regex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::board::live_book;
use super::guard::require_read;
use super::book::{day_number, day_string, sale_sign, today_number, AiBook};
use super::patterns::{festival_days, festival_for, set_fetched_festivals};
use super::util::{ist, now};
use super::web::{fail, ok, Ctx, Res};
use super::A;
use crate::commodities::metals::{is_imitation, known_metal, metals_of, settings_for};
use crate::db::FindOpts;

const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

// ---------- what the page gets ----------

/// DeepDive is one company's and metal's Deep Dive, as stored and as sent (news is added as it is read).
#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct DeepDive {
    pub metal: String,
    pub at: String,
    pub slot: String,
    /// fine (gold, silver) or weight (an imitation metal): what the weights below count
    pub measure: String,
    pub repeats: Repeats,
    pub price: PriceDemand,
    pub festivals: Vec<FestivalRow>,
    pub trending: Vec<TrendCat>,
    pub news: Option<NewsView>,
}

/// RepeatLine is one customer's repeat orders of one product at one touch.
#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct RepeatLine {
    pub party: String,
    pub href: String,
    pub product_id: String,
    pub product: String,
    pub touch_bps: i64,
    pub orders: usize,
    pub first: String,
    pub last: String,
    /// the usual (median) days between two orders
    pub gap_days: i32,
    /// how steady the gaps are, 0–10000: 10000 every gap the same
    pub steady_bps: i64,
    pub next: String,
    /// days until the next order is due; below zero it is late
    pub due_in: i32,
    /// the usual (median) weight of one order
    pub usual_mg: i64,
    /// late, due (within 7 days), soon (within 30), later
    pub status: String,
}

/// TouchRepeat is how often the customers of one touch come back.
#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct TouchRepeat {
    pub touch_bps: i64,
    pub parties: usize,
    pub repeat_parties: usize,
    pub gap_days: i32,
    pub weight_mg: i64,
}

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct Repeats {
    pub parties: usize,
    pub repeat_parties: usize,
    pub gap_days: i32,
    pub lines: Vec<RepeatLine>,
    pub touches: Vec<TouchRepeat>,
    /// a repeat order's gap against the customer's usual one, when MCX had fallen 2% or more over the week before
    /// it (below 1: they came back sooner) and when it had risen as much; 0: not seen
    pub falling_gap_x: f64,
    pub rising_gap_x: f64,
    pub priced: usize,
}

/// PriceBucket is the shop's sales on the days MCX had moved one way over the week before.
#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct PriceBucket {
    pub name: String,
    pub days: usize,
    pub per_day_mg: f64,
    /// against an ordinary open day: 1.2 sells 20% more
    pub ratio: f64,
}

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct ProductPrice {
    pub product_id: String,
    pub product: String,
    pub falling_x: f64,
    pub rising_x: f64,
    pub weight_mg: i64,
}

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct PriceDemand {
    pub ready: bool,
    pub sym: String,
    pub days: usize,
    pub buckets: Vec<PriceBucket>,
    /// weekly demand's change for a 1% higher MCX price, in percent (trend taken out of both)
    pub elasticity: f64,
    pub corr: f64,
    pub weeks: usize,
    /// sales in the 5 days after MCX fell 1.5% or more in a day, against an ordinary day
    pub dip_x: f64,
    pub dips: usize,
    /// MCX's move over the last 7 days, in basis points, the bucket it puts today in and that bucket's ratio
    pub now_change_bps: i64,
    pub now_bucket: String,
    pub now_ratio: f64,
    pub last_close_paise: i64,
    pub last_day: String,
    pub products: Vec<ProductPrice>,
    pub note: String,
}

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct FestivalRow {
    pub id: String,
    pub name: String,
    pub next: String,
    /// days until its window opens; 0 or less: on now
    pub days_away: i32,
    pub from: i32,
    pub to: i32,
    /// sales in its window against the 4 weeks before, the years seen averaged; 0: not seen yet
    pub uplift: f64,
    pub seen: usize,
    pub years: Vec<String>,
    pub base_per_day_mg: f64,
    pub expect_mg: f64,
}

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct TrendCat {
    pub category: String,
    /// the last 14 days' sales against an ordinary 14 days of the 12 weeks before
    pub ratio: f64,
    pub last_mg: i64,
    pub bills: usize,
}

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct NewsItem {
    pub title: String,
    pub src: String,
    pub link: String,
    pub region: String,
    pub topic: String,
    pub day: String,
    /// the next-day MCX move its words point to, in percent
    pub score: f64,
    /// up, down or flat
    pub mood: String,
}

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct NewsWord {
    pub word: String,
    pub weight: f64,
    pub seen: usize,
}

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct NewsView {
    pub sym: String,
    pub at: String,
    /// news days the weights learned from
    pub days: usize,
    pub score: f64,
    pub mood: String,
    /// what the mood means for the shop's sales, from its own price and demand
    pub demand: String,
    pub items: Vec<NewsItem>,
    pub up_words: Vec<NewsWord>,
    pub down_words: Vec<NewsWord>,
    /// of the last news days checked, the share whose score had the next day's move right
    pub hit_rate: f64,
    pub checked: usize,
}

// ---------- the page's reads ----------

/// metal_of is the metal asked for (?metal=), if the company keeps it.
async fn metal_of(a: &A, c: &Ctx) -> Result<(String, bool), axum::response::Response> {
    let s = settings_for(a, c.tenant()).await?;
    let m = c.query("metal").trim().to_string();
    if m.is_empty() || !known_metal(&s, &m) {
        return Err(fail(400, "Choose one of your metals"));
    }
    let imit = is_imitation(&s, &m);
    Ok((m, imit))
}

/// get_deep_dive: GET /api/ai/deepdive?metal= is the company's Deep Dive of that metal: as stored for this half day,
/// or worked out now (once) and stored; the market news of the last days is added as it is read.
pub async fn get_deep_dive(a: A, c: Ctx) -> Res {
    // Like the other statistics, it reads the company's bills and products.
    require_read(&c, "invoices")?;
    require_read(&c, "products")?;
    let (metal, imit) = metal_of(&a, &c).await?;
    let tid = c.tenant().to_string();
    let mut dd = match stored(&a, &tid, &metal).await {
        Some(d) => d,
        None => {
            let d = work_out(&a, &tid, &metal, imit).await.map_err(|e| {
                tracing::warn!("deep dive {tid} {metal}: {e}");
                fail(500, "The Deep Dive could not be worked out; try again shortly")
            })?;
            keep(&a, &tid, &metal, &d).await;
            d
        }
    };
    if !imit {
        dd.news = news_view(&a, &metal, dd.price.elasticity).await;
    }
    ok(200, "Deep Dive", &dd)
}

/// get_trending: GET /api/page/products/trending?metal= reads the trending categories stored on the company document
/// by the daily background job (kept alongside /api/categories for compatibility; the app reads /api/categories).
pub async fn get_trending(a: A, c: Ctx) -> Res {
    let (metal, _) = metal_of(&a, &c).await?;
    let tid = c.tenant().to_string();
    let mut out: Vec<TrendCat> = Vec::new();
    if let Ok(Some(co)) = a.db.collection("companies").find_one(doc! {"_id": &tid}, FindOpts::new().projection(doc! {"cat_trend": 1})).await {
        if let Some(md) = co.get_document("cat_trend").ok().and_then(|ct| ct.get_document(&metal).ok()) {
            for (cat, v) in md {
                let ratio = v.as_f64().or_else(|| v.as_i64().map(|n| n as f64)).or_else(|| v.as_i32().map(f64::from)).unwrap_or(0.0);
                if ratio > 0.0 {
                    out.push(TrendCat { category: cat.clone(), ratio, ..Default::default() });
                }
            }
        }
    }
    out.sort_by(|x, y| y.ratio.total_cmp(&x.ratio));
    ok(200, "Trending categories", &out)
}

fn key_of(tid: &str, metal: &str) -> String {
    format!("{tid}:{metal}")
}

/// stored is the Deep Dive stored for this half day, if there is one.
async fn stored(a: &A, tid: &str, metal: &str) -> Option<DeepDive> {
    let (_, slot) = crate::cache::ai_slot();
    let d = a.stats.collection("deepdive").find_one(doc! {"_id": key_of(tid, metal)}, FindOpts::new()).await.ok()??;
    if d.get_str("slot").ok() != Some(slot.as_str()) {
        return None;
    }
    serde_json::from_str(d.get_str("data").ok()?).ok()
}

/// keep stores a Deep Dive (its news left out: that is read fresh) and syncs trending categories onto the company.
async fn keep(a: &A, tid: &str, metal: &str, d: &DeepDive) {
    let mut d = d.clone();
    d.news = None;
    let Ok(data) = serde_json::to_string(&d) else { return };
    let set = doc! {"tid": tid, "c": metal, "slot": &d.slot, "at": now().bson(), "data": data};
    if let Err(e) = a.stats.collection("deepdive").upsert_one(doc! {"_id": key_of(tid, metal)}, doc! {"$set": set}).await {
        tracing::warn!("deep dive store {tid}: {e}");
    }
    save_trending(a, tid, metal, &d.trending).await;
}

/// save_trending writes one metal's trending categories directly onto `companies.cat_trend` so GET /api/categories
/// and company payloads serve them with zero extra API calls. Skips the write when nothing changed.
async fn save_trending(a: &A, tid: &str, metal: &str, rows: &[TrendCat]) {
    let col = a.db.collection("companies");
    let Ok(Some(co)) = col.find_one(doc! {"_id": tid}, FindOpts::new().projection(doc! {"cat_trend": 1})).await else { return };
    let mut all = co.get_document("cat_trend").cloned().unwrap_or_default();
    let mut next = bson::Document::new();
    for t in rows {
        if !t.category.is_empty() && t.ratio > 0.0 {
            next.insert(&t.category, t.ratio);
        }
    }
    let prev = all.get_document(metal).ok();
    let same = match prev {
        Some(p) => *p == next,
        None => next.is_empty(),
    };
    if same {
        return;
    }
    if next.is_empty() {
        all.remove(metal);
    } else {
        all.insert(metal, next);
    }
    let update = if all.is_empty() {
        doc! {"$unset": {"cat_trend": ""}, "$set": {"cat_trend_at": now().bson()}}
    } else {
        doc! {"$set": {"cat_trend": all, "cat_trend_at": now().bson()}}
    };
    if let Err(e) = col.update_one(doc! {"_id": tid}, update).await {
        tracing::warn!("trending store {tid} {metal}: {e}");
        return;
    }
    a.old.auth.hot_companies.remove(tid);
    a.old.redis.publish_changed(tid, "company", "", false);
}

/// update_trending_for computes a single company and metal's trending categories and saves them to the company doc.
async fn update_trending_for(a: &A, tid: &str, metal: &str, imit: bool) -> anyhow::Result<()> {
    let live = live_book(&a.old, tid, metal, imit).await?;
    let cats: HashMap<String, String> = super::pages::list(&a.old, tid, "products")
        .await
        .map(|rows| rows.iter().map(|d| (d.get_str("_id").unwrap_or_default().to_string(), d.get_str("cat").unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" "))).collect())
        .unwrap_or_default();
    let rows = trending(&live.book, imit, &cats);
    save_trending(a, tid, metal, &rows).await;
    Ok(())
}

/// refresh_all_trending walks every active company once a day and updates `companies.cat_trend` for each metal it keeps.
async fn refresh_all_trending(a: &A) {
    let Ok(cos) = a.db.collection("companies").find(doc! {"del_at": {"$exists": false}}, FindOpts::new().projection(doc! {"_id": 1}).limit(50_000)).await else { return };
    for co in cos {
        if a.quit.is_cancelled() {
            return;
        }
        let Ok(tid) = co.get_str("_id") else { continue };
        let Ok(s) = settings_for(a, tid).await else { continue };
        for m in metals_of(&s) {
            if a.quit.is_cancelled() {
                return;
            }
            if let Err(e) = update_trending_for(a, tid, &m.name, is_imitation(&s, &m.name)).await {
                tracing::warn!("trending {tid} {}: {e}", m.name);
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
    tracing::info!("trending categories: daily refresh done");
}

/// work_out works a company's Deep Dive out from its books, the MCX closes and the festival calendar.
async fn work_out(a: &A, tid: &str, metal: &str, imit: bool) -> anyhow::Result<DeepDive> {
    let live = live_book(&a.old, tid, metal, imit).await?;
    let sym = match metal {
        "Gold" => "GOLD",
        "Silver" => "SILVER",
        _ => "",
    };
    let closes = if sym.is_empty() || imit { BTreeMap::new() } else { mcx_closes(a, sym, today_number() - 800).await };
    // Each product's category, for the trending categories.
    let cats: HashMap<String, String> = super::pages::list(&a.old, tid, "products")
        .await
        .map(|rows| rows.iter().map(|d| (d.get_str("_id").unwrap_or_default().to_string(), d.get_str("cat").unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" "))).collect())
        .unwrap_or_default();
    let book = &live.book;
    let (_, slot) = crate::cache::ai_slot();
    let mut dd = DeepDive {
        metal: metal.to_string(),
        at: now().chrono().to_rfc3339(),
        slot,
        measure: if imit { "weight".into() } else { "fine".into() },
        ..Default::default()
    };
    let daily = daily_demand(book, imit);
    dd.repeats = repeats(book, &closes);
    dd.price = price_demand(book, imit, &daily, &closes, sym);
    dd.festivals = festivals(&daily);
    dd.trending = trending(book, imit, &cats);
    Ok(dd)
}

/// mcx_closes are a contract's daily closes from a day on (paise a kg), by day number.
async fn mcx_closes(a: &A, sym: &str, from: i32) -> BTreeMap<i32, i64> {
    let rows = a.db.collection("mcx_days").find(doc! {"sym": sym, "day": {"$gte": day_string(from)}}, FindOpts::new().projection(doc! {"day": 1, "c": 1})).await.unwrap_or_default();
    let mut out = BTreeMap::new();
    for d in rows {
        let c = d.get_i64("c").or_else(|_| d.get_i32("c").map(i64::from)).unwrap_or(0);
        if let (Some(n), true) = (d.get_str("day").ok().and_then(day_number), c > 0) {
            out.insert(n, c);
        }
    }
    out
}

/// line_value is what a sale line counts: its fine on gold and silver, its weight on an imitation metal.
fn line_value(l: &crate::models::Line, imit: bool) -> i64 {
    if imit { l.net_mg() } else { l.fine_mg_eff() }
}

/// daily_demand is what was sold each day (sales less returns), by day number.
fn daily_demand(book: &AiBook, imit: bool) -> BTreeMap<i32, f64> {
    let mut out: BTreeMap<i32, f64> = BTreeMap::new();
    for r in &book.bills {
        let s = sale_sign(r);
        let Some(d) = r.date_day else { continue };
        if s == 0.0 || r.is_settle {
            continue;
        }
        let v: i64 = r.lines.iter().map(|l| line_value(l, imit)).sum();
        *out.entry(d).or_default() += s * v as f64;
    }
    out
}

fn median_i(mut v: Vec<i64>) -> i64 {
    if v.is_empty() {
        return 0;
    }
    v.sort_unstable();
    v[v.len() / 2]
}

/// price_at is the last close on or before a day, if it is at most 7 days old.
fn price_at(closes: &BTreeMap<i32, i64>, day: i32) -> Option<f64> {
    closes.range(..=day).next_back().filter(|(d, _)| day - **d <= 7).map(|(_, c)| *c as f64)
}

/// week_move is MCX's move over the 7 days before a day, in basis points.
fn week_move(closes: &BTreeMap<i32, i64>, day: i32) -> Option<i64> {
    let (now, then) = (price_at(closes, day)?, price_at(closes, day - 7)?);
    if then > 0.0 {
        Some(((now / then - 1.0) * 10000.0).round() as i64)
    } else {
        None
    }
}

/// bucket_of names a week's move: fell (2% or more down), held, rose (2% or more up).
fn bucket_of(bps: i64) -> &'static str {
    if bps <= -200 {
        "fell"
    } else if bps >= 200 {
        "rose"
    } else {
        "held"
    }
}

// ---------- repeat orders ----------

/// TouchAcc gathers one touch's customers while the repeat orders are counted: who bought it, who came back for it,
/// their usual gaps and the weight sold.
#[derive(Default)]
struct TouchAcc<'a> {
    parties: HashSet<&'a str>,
    repeats: HashSet<&'a str>,
    gaps: Vec<i64>,
    weight: i64,
}

fn repeats(book: &AiBook, closes: &BTreeMap<i32, i64>) -> Repeats {
    let today = today_number();
    // (party, product, touch) → day → weight
    let mut by_key: HashMap<(String, String, i64), BTreeMap<i32, i64>> = HashMap::new();
    let mut names: HashMap<String, (String, String)> = HashMap::new();
    for r in &book.bills {
        if sale_sign(r) <= 0.0 || r.is_settle {
            continue;
        }
        let Some(d) = r.date_day else { continue };
        let pk = book.party_key(r);
        if pk.is_empty() {
            continue;
        }
        names.entry(pk.clone()).or_insert_with(|| {
            if r.customer_id.is_empty() {
                (if r.name.is_empty() { r.customer_name.clone() } else { r.name.clone() }, String::new())
            } else {
                let n = book.customers.get(&r.customer_id).map(|c| c.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| r.customer_name.clone());
                (n, format!("/customers/{}", r.customer_id))
            }
        });
        for l in &r.lines {
            if l.product_id.is_empty() || l.net_mg() <= 0 {
                continue;
            }
            *by_key.entry((pk.clone(), l.product_id.clone(), l.touch_bps)).or_default().entry(d).or_default() += l.net_mg();
        }
    }
    let mut out = Repeats::default();
    let mut parties: HashSet<&str> = HashSet::new();
    let mut repeaters: HashSet<&str> = HashSet::new();
    let mut all_gaps: Vec<i64> = Vec::new();
    let mut touches: BTreeMap<i64, TouchAcc> = BTreeMap::new();
    let (mut fell, mut rose): (Vec<f64>, Vec<f64>) = (Vec::new(), Vec::new());
    for ((pk, pid, touch), days) in &by_key {
        parties.insert(pk.as_str());
        let t = touches.entry(*touch).or_default();
        t.parties.insert(pk.as_str());
        t.weight += days.values().sum::<i64>();
        if days.len() < 2 {
            continue;
        }
        repeaters.insert(pk.as_str());
        t.repeats.insert(pk.as_str());
        let ds: Vec<i32> = days.keys().copied().collect();
        let gaps: Vec<i64> = ds.windows(2).map(|w| i64::from(w[1] - w[0])).collect();
        let g = median_i(gaps.clone()).max(1);
        t.gaps.push(g);
        all_gaps.push(g);
        // A repeat order's gap against the usual one, by how MCX had moved the week before it.
        for (i, w) in ds.windows(2).enumerate() {
            if let Some(m) = week_move(closes, w[1]) {
                let x = gaps[i] as f64 / g as f64;
                match bucket_of(m) {
                    "fell" => fell.push(x),
                    "rose" => rose.push(x),
                    _ => {}
                }
            }
        }
        let spread = median_i(gaps.iter().map(|x| (x - g).abs()).collect());
        let steady = (10000 - spread * 10000 / g).clamp(0, 10000);
        let last = *ds.last().unwrap_or(&today);
        let next = last + g as i32;
        let due_in = next - today;
        // A customer gone twice their usual gap (and at least 60 days) has likely stopped: counted, not listed.
        if due_in < -(2 * g as i32).max(60) {
            continue;
        }
        let status = if due_in < 0 {
            "late"
        } else if due_in <= 7 {
            "due"
        } else if due_in <= 30 {
            "soon"
        } else {
            "later"
        };
        let (party, href) = names.get(pk).cloned().unwrap_or_default();
        let product = book.by_product.get(pid).map(|&i| book.products[i].name.clone()).unwrap_or_default();
        out.lines.push(RepeatLine {
            party,
            href,
            product_id: pid.clone(),
            product,
            touch_bps: *touch,
            orders: ds.len(),
            first: day_string(ds[0]),
            last: day_string(last),
            gap_days: g as i32,
            steady_bps: steady,
            next: day_string(next),
            due_in,
            usual_mg: median_i(days.values().copied().collect()),
            status: status.into(),
        });
    }
    let rank = |s: &str| match s {
        "late" => 0,
        "due" => 1,
        "soon" => 2,
        _ => 3,
    };
    out.lines.sort_by(|x, y| rank(&x.status).cmp(&rank(&y.status)).then(x.due_in.cmp(&y.due_in)).then(y.usual_mg.cmp(&x.usual_mg)));
    out.lines.truncate(120);
    out.parties = parties.len();
    out.repeat_parties = repeaters.len();
    out.gap_days = median_i(all_gaps) as i32;
    out.touches = touches
        .into_iter()
        .map(|(t, x)| TouchRepeat { touch_bps: t, parties: x.parties.len(), repeat_parties: x.repeats.len(), gap_days: median_i(x.gaps) as i32, weight_mg: x.weight })
        .filter(|t| t.weight_mg > 0)
        .collect();
    out.touches.sort_by_key(|t| std::cmp::Reverse(t.weight_mg));
    out.touches.truncate(12);
    let avg = |v: &[f64]| if v.len() >= 3 { v.iter().sum::<f64>() / v.len() as f64 } else { 0.0 };
    out.falling_gap_x = avg(&fell);
    out.rising_gap_x = avg(&rose);
    out.priced = fell.len() + rose.len();
    out
}

// ---------- MCX price and demand ----------

/// open_days are the days of a range the shop sells on: a weekday that holds under a tenth of an ordinary day's sales
/// (a weekly holiday) is left out, so closed days do not read as days nobody bought.
fn open_days(daily: &BTreeMap<i32, f64>, from: i32, to: i32) -> Vec<i32> {
    let mut sum = [0.0f64; 7];
    let mut n = [0usize; 7];
    for d in from..=to {
        let w = d.rem_euclid(7) as usize;
        sum[w] += daily.get(&d).copied().unwrap_or(0.0).max(0.0);
        n[w] += 1;
    }
    let avg: Vec<f64> = (0..7).map(|w| if n[w] > 0 { sum[w] / n[w] as f64 } else { 0.0 }).collect();
    let all = avg.iter().sum::<f64>() / 7.0;
    (from..=to).filter(|d| avg[d.rem_euclid(7) as usize] >= all * 0.1).collect()
}

fn price_demand(book: &AiBook, imit: bool, daily: &BTreeMap<i32, f64>, closes: &BTreeMap<i32, i64>, sym: &str) -> PriceDemand {
    let mut out = PriceDemand { sym: sym.to_string(), ..Default::default() };
    if imit || closes.is_empty() || daily.is_empty() {
        out.note = if imit { "An imitation metal has no MCX price.".into() } else { "MCX prices or sales are not there yet.".into() };
        return out;
    }
    let today = today_number();
    let first = *daily.keys().next().unwrap_or(&today);
    let first_close = *closes.keys().next().unwrap_or(&today);
    let from = first.max(first_close + 7).max(today - 730);
    let to = today - 1;
    if to - from < 60 {
        out.note = "Two months of sales next to MCX prices are needed; it fills in as days pass.".into();
        return out;
    }
    let days = open_days(daily, from, to);
    let val = |d: i32| daily.get(&d).copied().unwrap_or(0.0).max(0.0);
    let avg_all = days.iter().map(|&d| val(d)).sum::<f64>() / days.len().max(1) as f64;
    if avg_all <= 0.0 {
        out.note = "No sales in the last two years.".into();
        return out;
    }
    out.days = days.len();
    // Sales by how MCX had moved over the week before each day.
    let mut b: BTreeMap<&str, (usize, f64)> = BTreeMap::new();
    for &d in &days {
        if let Some(m) = week_move(closes, d) {
            let e = b.entry(bucket_of(m)).or_default();
            e.0 += 1;
            e.1 += val(d);
        }
    }
    for name in ["fell", "held", "rose"] {
        let (n, s) = b.get(name).copied().unwrap_or_default();
        if n > 0 {
            let per = s / n as f64;
            out.buckets.push(PriceBucket { name: name.into(), days: n, per_day_mg: per, ratio: per / avg_all });
        }
    }
    // Weekly elasticity: the log of a week's sales against the log of its average price, each with its straight-line
    // trend taken out, so a shop that grows while prices rise is not read as buying because of the price.
    let mut weeks: Vec<(f64, f64)> = Vec::new();
    let mut w0 = from;
    while w0 + 6 <= to {
        let ps: Vec<f64> = (w0..w0 + 7).filter_map(|d| price_at(closes, d)).collect();
        let s: f64 = (w0..w0 + 7).map(val).sum();
        if ps.len() >= 3 {
            weeks.push(((ps.iter().sum::<f64>() / ps.len() as f64).ln(), (1.0 + s / 1000.0).ln()));
        }
        w0 += 7;
    }
    out.weeks = weeks.len();
    if weeks.len() >= 12 {
        let detrend = |v: Vec<f64>| -> Vec<f64> {
            let n = v.len() as f64;
            let mx = (n - 1.0) / 2.0;
            let my = v.iter().sum::<f64>() / n;
            let (mut num, mut den) = (0.0, 0.0);
            for (i, y) in v.iter().enumerate() {
                num += (i as f64 - mx) * (y - my);
                den += (i as f64 - mx).powi(2);
            }
            let k = if den > 0.0 { num / den } else { 0.0 };
            v.iter().enumerate().map(|(i, y)| y - my - k * (i as f64 - mx)).collect()
        };
        let x = detrend(weeks.iter().map(|w| w.0).collect());
        let y = detrend(weeks.iter().map(|w| w.1).collect());
        let (sxy, sxx, syy) = x.iter().zip(&y).fold((0.0, 0.0, 0.0), |(a, b, c), (p, q)| (a + p * q, b + p * p, c + q * q));
        if sxx > 0.0 && syy > 0.0 {
            out.elasticity = ((sxy / sxx) * 100.0).round() / 100.0;
            out.corr = ((sxy / (sxx * syy).sqrt()) * 100.0).round() / 100.0;
        }
    }
    // Buying on dips: the 5 days after MCX fell 1.5% or more in a day.
    let (mut dips, mut dip_sum, mut dip_days) = (0usize, 0.0, 0usize);
    for &d in &days {
        if let (Some(p), Some(q)) = (price_at(closes, d), price_at(closes, d - 1)) {
            if q > 0.0 && p / q - 1.0 <= -0.015 && closes.contains_key(&d) {
                dips += 1;
                for k in 1..=5 {
                    if d + k <= to {
                        dip_sum += val(d + k);
                        dip_days += 1;
                    }
                }
            }
        }
    }
    out.dips = dips;
    out.dip_x = if dip_days >= 5 { dip_sum / dip_days as f64 / avg_all } else { 0.0 };
    // Now: MCX's last week, and what such weeks have meant.
    if let Some((&ld, &lc)) = closes.iter().next_back() {
        out.last_day = day_string(ld);
        out.last_close_paise = lc;
    }
    if let Some(m) = week_move(closes, today) {
        out.now_change_bps = m;
        out.now_bucket = bucket_of(m).into();
        out.now_ratio = out.buckets.iter().find(|x| x.name == out.now_bucket).map_or(1.0, |x| x.ratio);
    }
    // The products most moved by the price: the 10 that sold most, each against its own ordinary day.
    let mut per_product: HashMap<&str, BTreeMap<i32, f64>> = HashMap::new();
    for r in &book.bills {
        let s = sale_sign(r);
        let Some(d) = r.date_day else { continue };
        if s == 0.0 || r.is_settle || !(from..=to).contains(&d) {
            continue;
        }
        for l in &r.lines {
            if !l.product_id.is_empty() {
                *per_product.entry(l.product_id.as_str()).or_default().entry(d).or_default() += s * l.fine_mg_eff() as f64;
            }
        }
    }
    let mut tops: Vec<(&str, f64)> = per_product.iter().map(|(k, v)| (*k, v.values().sum::<f64>())).filter(|x| x.1 > 0.0).collect();
    tops.sort_by(|x, y| y.1.total_cmp(&x.1));
    for (pid, total) in tops.into_iter().take(10) {
        let series = &per_product[pid];
        let avg = total / days.len().max(1) as f64;
        let (mut f, mut nf, mut r, mut nr) = (0.0, 0usize, 0.0, 0usize);
        for &d in &days {
            if let Some(m) = week_move(closes, d) {
                let v = series.get(&d).copied().unwrap_or(0.0).max(0.0);
                match bucket_of(m) {
                    "fell" => { f += v; nf += 1; }
                    "rose" => { r += v; nr += 1; }
                    _ => {}
                }
            }
        }
        if avg <= 0.0 || nf < 5 || nr < 5 {
            continue;
        }
        let product = book.by_product.get(pid).map(|&i| book.products[i].name.clone()).unwrap_or_default();
        out.products.push(ProductPrice { product_id: pid.to_string(), product, falling_x: f / nf as f64 / avg, rising_x: r / nr as f64 / avg, weight_mg: total.round() as i64 });
    }
    out.products.sort_by(|x, y| (y.falling_x - y.rising_x).total_cmp(&(x.falling_x - x.rising_x)));
    out.ready = out.buckets.len() >= 2;
    if !out.ready {
        out.note = "MCX has not moved enough both ways yet to compare.".into();
    }
    out
}

// ---------- festivals ----------

fn festivals(daily: &BTreeMap<i32, f64>) -> Vec<FestivalRow> {
    let today = today_number();
    let first = daily.keys().next().copied().unwrap_or(today);
    let val = |d: i32| daily.get(&d).copied().unwrap_or(0.0).max(0.0);
    let avg = |a: i32, b: i32| if b >= a { (a..=b).map(val).sum::<f64>() / f64::from(b - a + 1) } else { 0.0 };
    let base_now = avg(today - 28, today - 1);
    let mut out = Vec::new();
    for (id, name, from, to, dates) in festival_days() {
        let mut ratios = Vec::new();
        let mut years = Vec::new();
        for &d in &dates {
            if d + to >= today || d + from - 28 < first {
                continue;
            }
            let base = avg(d + from - 28, d + from - 1);
            let win = avg(d + from, d + to);
            if base > 0.0 {
                ratios.push((win / base).clamp(0.2, 10.0));
                years.push(day_string(d)[..4].to_string());
            }
        }
        let Some(&next) = dates.iter().find(|&&d| d + to >= today) else { continue };
        let days_away = next + from - today;
        if days_away > 365 {
            continue;
        }
        let uplift = if ratios.is_empty() { 0.0 } else { ratios.iter().sum::<f64>() / ratios.len() as f64 };
        let width = f64::from(to - from + 1);
        out.push(FestivalRow {
            id: id.into(),
            name: name.into(),
            next: day_string(next),
            days_away,
            from,
            to,
            uplift,
            seen: ratios.len(),
            years,
            base_per_day_mg: base_now,
            expect_mg: base_now * if uplift > 0.0 { uplift } else { 1.0 } * width,
        });
    }
    out.sort_by_key(|f| f.days_away);
    out
}

// ---------- trending categories ----------

fn trending(book: &AiBook, imit: bool, cats: &HashMap<String, String>) -> Vec<TrendCat> {
    let today = today_number();
    // category → (last 14 days, the 84 days before, bills in the last 14)
    let mut by: HashMap<String, (f64, f64, HashSet<String>)> = HashMap::new();
    for r in &book.bills {
        let s = sale_sign(r);
        let Some(d) = r.date_day else { continue };
        if s == 0.0 || r.is_settle || !(today - 98..today).contains(&d) {
            continue;
        }
        for l in &r.lines {
            let Some(cat) = cats.get(&l.product_id).filter(|c| !c.is_empty()) else { continue };
            let e = by.entry(cat.to_lowercase()).or_insert_with(|| (0.0, 0.0, HashSet::new()));
            let v = s * line_value(l, imit) as f64;
            if d >= today - 14 {
                e.0 += v;
                if s > 0.0 {
                    e.2.insert(r.id.clone());
                }
            } else {
                e.1 += v;
            }
        }
    }
    // The category's own spelling, as products hold it.
    let spelled: HashMap<String, String> = cats.values().map(|c| (c.to_lowercase(), c.clone())).collect();
    let mut out: Vec<TrendCat> = by
        .into_iter()
        .filter_map(|(k, (last, before, bills))| {
            let usual = before / 6.0;
            if last <= 0.0 || bills.len() < 2 {
                return None;
            }
            let ratio = if usual > 0.0 { last / usual } else { 9.99 };
            (ratio >= 1.3).then(|| TrendCat { category: spelled.get(&k).cloned().unwrap_or(k), ratio: (ratio * 100.0).round() / 100.0, last_mg: last.round() as i64, bills: bills.len() })
        })
        .collect();
    out.sort_by(|x, y| y.ratio.total_cmp(&x.ratio));
    out.truncate(12);
    out
}

// ---------- news ----------

/// FEEDS are the news read once a day: region, topic and the address of the public news feed. Bullion first, then the
/// whole market, business and politics of India and the world: every headline's words are indexed and weighed, so
/// news that is not about gold (a war, an election, a budget, the dollar) still counts as far as it moved the price.
const FEEDS: [(&str, &str, &str); 22] = [
    ("india", "gold", "https://news.google.com/rss/search?q=gold+price+india&hl=en-IN&gl=IN&ceid=IN:en"),
    ("india", "gold", "https://news.google.com/rss/search?q=MCX+gold&hl=en-IN&gl=IN&ceid=IN:en"),
    ("india", "silver", "https://news.google.com/rss/search?q=silver+price+india&hl=en-IN&gl=IN&ceid=IN:en"),
    ("india", "market", "https://news.google.com/rss/search?q=sensex+nifty+stock+market&hl=en-IN&gl=IN&ceid=IN:en"),
    ("india", "market", "https://news.google.com/rss/search?q=rupee+RBI+inflation&hl=en-IN&gl=IN&ceid=IN:en"),
    ("india", "business", "https://news.google.com/rss/headlines/section/topic/BUSINESS?hl=en-IN&gl=IN&ceid=IN:en"),
    ("india", "business", "https://news.google.com/rss/search?q=india+economy+budget+GST&hl=en-IN&gl=IN&ceid=IN:en"),
    ("india", "politics", "https://news.google.com/rss/headlines/section/topic/NATION?hl=en-IN&gl=IN&ceid=IN:en"),
    ("india", "politics", "https://news.google.com/rss/search?q=india+government+election+policy&hl=en-IN&gl=IN&ceid=IN:en"),
    ("india", "world", "https://news.google.com/rss/headlines/section/topic/WORLD?hl=en-IN&gl=IN&ceid=IN:en"),
    ("global", "gold", "https://news.google.com/rss/search?q=gold+prices+comex&hl=en-US&gl=US&ceid=US:en"),
    ("global", "silver", "https://news.google.com/rss/search?q=silver+prices+comex&hl=en-US&gl=US&ceid=US:en"),
    ("global", "market", "https://news.google.com/rss/search?q=stock+market+wall+street&hl=en-US&gl=US&ceid=US:en"),
    ("global", "market", "https://news.google.com/rss/search?q=federal+reserve+dollar+inflation&hl=en-US&gl=US&ceid=US:en"),
    ("global", "market", "https://news.google.com/rss/search?q=oil+prices+opec&hl=en-US&gl=US&ceid=US:en"),
    ("global", "market", "https://news.google.com/rss/search?q=bond+yields+treasury&hl=en-US&gl=US&ceid=US:en"),
    ("global", "business", "https://news.google.com/rss/headlines/section/topic/BUSINESS?hl=en-US&gl=US&ceid=US:en"),
    ("global", "business", "https://news.google.com/rss/search?q=world+economy+recession+tariffs&hl=en-US&gl=US&ceid=US:en"),
    ("global", "politics", "https://news.google.com/rss/headlines/section/topic/NATION?hl=en-US&gl=US&ceid=US:en"),
    ("global", "politics", "https://news.google.com/rss/search?q=geopolitical+tension+war+sanctions&hl=en-US&gl=US&ceid=US:en"),
    ("global", "world", "https://news.google.com/rss/headlines/section/topic/WORLD?hl=en-US&gl=US&ceid=US:en"),
    ("global", "world", "https://news.google.com/rss/search?q=china+economy+trade&hl=en-US&gl=US&ceid=US:en"),
];

/// HOLIDAYS is the public India holiday calendar the festival dates come from.
const HOLIDAYS: &str = "https://calendar.google.com/calendar/ical/en.indian%23holiday%40group.v.calendar.google.com/public/basic.ics";

static ITEM_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<item>(.*?)</item>").expect("regex"));
static TAG_RE: LazyLock<HashMap<&'static str, Regex>> = LazyLock::new(|| {
    ["title", "link", "pubDate", "source"].into_iter().map(|t| (t, Regex::new(&format!(r"(?s)<{t}[^>]*>(.*?)</{t}>")).expect("regex"))).collect()
});

/// PRIOR is each word's starting weight (the next-day move it points to, in percent) before the shop's market has
/// shown its own: what moves bullion as generally understood. The data then draws each away from it.
const PRIOR: [(&str, f64); 52] = [
    ("rate cut", 0.4), ("cut", 0.1), ("war", 0.3), ("tension", 0.3), ("tensions", 0.3), ("geopolitical", 0.3), ("safe haven", 0.4),
    ("haven", 0.3), ("inflation", 0.2), ("weak dollar", 0.3), ("dollar weaken", 0.3), ("rally", 0.3), ("surge", 0.3), ("record", 0.2),
    ("high", 0.15), ("rise", 0.2), ("gain", 0.2), ("jump", 0.3), ("soar", 0.3), ("buying", 0.2), ("demand", 0.15), ("stimulus", 0.2),
    ("recession", 0.2), ("crisis", 0.3), ("uncertainty", 0.2), ("duty hike", 0.3), ("central bank", 0.1), ("conflict", 0.3),
    ("sanction", 0.2), ("attack", 0.3), ("hike", -0.2), ("rate hike", -0.4), ("strong dollar", -0.3), ("dollar strengthen", -0.3),
    ("selloff", -0.3), ("sell", -0.1), ("slump", -0.3), ("fall", -0.2), ("drop", -0.2), ("plunge", -0.4), ("decline", -0.2),
    ("profit booking", -0.3), ("ceasefire", -0.3), ("peace", -0.2), ("yield", -0.1), ("tumble", -0.3), ("low", -0.1),
    ("weak demand", -0.3), ("duty cut", -0.4), ("slip", -0.2), ("ease", -0.1), ("dip", -0.15),
];

/// SHRINK is how many news days a word's own record counts as much as its starting weight.
const SHRINK: f64 = 4.0;

fn prior_of(w: &str) -> f64 {
    PRIOR.iter().find(|(k, _)| *k == w).map_or(0.0, |(_, v)| *v)
}

/// decode turns a feed's text into plain words: its CDATA, entities and tags gone.
fn decode(s: &str) -> String {
    let s = s.trim().trim_start_matches("<![CDATA[").trim_end_matches("]]>");
    let s = s.replace("&amp;", "&").replace("&quot;", "\"").replace("&#39;", "'").replace("&apos;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&nbsp;", " ");
    static TAGS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]+>").expect("regex"));
    TAGS.replace_all(&s, " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// stem cuts a plural or a third-person s: "falls" is "fall", "rallies" "rally".
fn stem(w: &str) -> String {
    if w.len() > 4 && w.ends_with("ies") {
        return format!("{}y", &w[..w.len() - 3]);
    }
    if w.len() > 3 && w.ends_with('s') && !w.ends_with("ss") {
        return w[..w.len() - 1].to_string();
    }
    w.to_string()
}

/// words_of indexes every word of a headline (a bare number is no word) and every two-word phrase ("rate cut"), each
/// once. No word is left out by a list: what a word says is learned from the price moves that followed it, and a word
/// that is in every headline ("the", "gold") learns a weight of about nothing.
fn words_of(title: &str) -> Vec<String> {
    let raw: Vec<String> = title.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().any(char::is_alphabetic)).map(stem).collect();
    let mut out: Vec<String> = Vec::new();
    for w in &raw {
        if !out.contains(w) {
            out.push(w.clone());
        }
    }
    for p in raw.windows(2) {
        let pair = format!("{} {}", p[0], p[1]);
        if !out.contains(&pair) {
            out.push(pair);
        }
    }
    out.truncate(80);
    out
}

/// read_news reads the news feeds and keeps the headlines not kept yet; headlines over 400 days old go.
async fn read_news(a: &A) -> anyhow::Result<usize> {
    let mut kept = 0usize;
    let col = a.stats.collection("news");
    for (region, topic, url) in FEEDS {
        let text = match a.http.get(url).header("User-Agent", USER_AGENT).timeout(Duration::from_secs(20)).send().await {
            Ok(r) => match r.error_for_status() {
                Ok(r) => r.text().await.unwrap_or_default(),
                Err(e) => {
                    tracing::warn!("news {url}: {e}");
                    continue;
                }
            },
            Err(e) => {
                tracing::warn!("news {url}: {e}");
                continue;
            }
        };
        for item in ITEM_RE.captures_iter(&text).take(100) {
            let body = &item[1];
            let get = |t: &str| TAG_RE.get(t).and_then(|re| re.captures(body)).map(|c| decode(&c[1])).unwrap_or_default();
            let (title, link, src) = (get("title"), get("link"), get("source"));
            if title.len() < 10 || link.is_empty() {
                continue;
            }
            let at: DateTime<Utc> = DateTime::parse_from_rfc2822(&get("pubDate")).map(|t| t.with_timezone(&Utc)).unwrap_or_else(|_| Utc::now());
            let day = at.with_timezone(&ist()).format("%Y-%m-%d").to_string();
            let id = hex::encode(&Sha256::digest(link.as_bytes())[..12]);
            let words: Vec<Bson> = words_of(&title).into_iter().map(Bson::String).collect();
            let set = doc! {"title": &title, "src": &src, "link": &link, "region": region, "topic": topic, "day": &day, "at": bson::DateTime::from_millis(at.timestamp_millis()), "words": words};
            match col.update_one_opts(doc! {"_id": &id}, doc! {"$setOnInsert": set}, crate::db::UpdateOpts::upsert()).await {
                Ok(r) if r.upserted > 0 => kept += 1,
                Ok(_) => {}
                Err(e) => tracing::warn!("news store: {e}"),
            }
        }
    }
    let old = Utc::now() - chrono::Duration::days(400);
    let _ = col.delete_many(doc! {"at": {"$lt": bson::DateTime::from_millis(old.timestamp_millis())}}).await;
    Ok(kept)
}

/// learn_news works each word's weight out for a contract, one news day at a time (so a year of headlines is never
/// in memory at once): for every news day, the move from that day's close to the next trading day's, less the usual
/// daily move, is added to each word in the day's headlines (every topic); a word's weight is its average, drawn
/// toward its starting weight while it has been seen on few days. The last 60 news days are then checked: did the
/// day's score have the next day's move (above or below the usual) right?
async fn learn_news(a: &A, sym: &str) -> anyhow::Result<()> {
    let today = today_number();
    let closes = mcx_closes(a, sym, today - 400).await;
    let next_move = |d: i32| -> Option<f64> {
        let (_, &p0) = closes.range(..=d).next_back().filter(|(x, _)| d - **x <= 4)?;
        let (_, &p1) = closes.range(d + 1..=d + 5).next()?;
        if p0 > 0 {
            Some((p1 as f64 / p0 as f64 - 1.0) * 100.0)
        } else {
            None
        }
    };
    let days: Vec<(i32, f64)> = (today - 370..today).filter_map(|d| next_move(d).map(|m| (d, m))).collect();
    if days.is_empty() {
        return Ok(());
    }
    // The usual daily move over the year, so a word is weighed by what it adds to it (a rising year does not make
    // every word read as good).
    let base = days.iter().map(|x| x.1).sum::<f64>() / days.len() as f64;
    let news = a.stats.collection("news");
    let mut sum: HashMap<String, (f64, usize)> = HashMap::new();
    let mut recent: Vec<(f64, HashSet<String>)> = Vec::new();
    let mut seen = 0usize;
    for (i, &(d, m)) in days.iter().enumerate() {
        let rows = news.find(doc! {"day": day_string(d)}, FindOpts::new().projection(doc! {"words": 1})).await?;
        let mut words: HashSet<String> = HashSet::new();
        for r in &rows {
            if let Ok(ws) = r.get_array("words") {
                words.extend(ws.iter().filter_map(Bson::as_str).map(String::from));
            }
        }
        if words.is_empty() {
            continue;
        }
        seen += 1;
        for w in &words {
            let e = sum.entry(w.clone()).or_default();
            e.0 += m - base;
            e.1 += 1;
        }
        if i + 60 >= days.len() {
            recent.push((m - base, words));
        }
    }
    let weight = |w: &str, s: f64, n: usize| (s + prior_of(w) * SHRINK) / (n as f64 + SHRINK);
    let mut words: Vec<(String, f64, usize)> = sum.iter().filter(|(_, (_, n))| *n >= 2).map(|(w, (s, n))| (w.clone(), weight(w.as_str(), *s, *n), *n)).collect();
    for (w, p) in PRIOR {
        if !sum.contains_key(w) {
            words.push((w.to_string(), p, 0));
        }
    }
    words.sort_by(|x, y| (y.1.abs() * ((y.2 + 1) as f64).sqrt()).total_cmp(&(x.1.abs() * ((x.2 + 1) as f64).sqrt())));
    words.truncate(5000);
    let table: HashMap<&str, f64> = words.iter().map(|(w, x, _)| (w.as_str(), *x)).collect();
    // The check: each of the last 60 news days scored by its words, against the move that followed (less the usual).
    let (mut hits, mut checked) = (0usize, 0usize);
    for (m, ws) in &recent {
        let xs: Vec<f64> = ws.iter().filter_map(|w| table.get(w.as_str()).copied()).collect();
        if xs.is_empty() || m.abs() < 0.05 {
            continue;
        }
        let score = xs.iter().sum::<f64>() / xs.len() as f64;
        checked += 1;
        if (score > 0.0) == (*m > 0.0) {
            hits += 1;
        }
    }
    let list: Vec<Bson> = words.iter().map(|(w, x, n)| Bson::Document(doc! {"w": w, "x": (x * 10000.0).round() / 10000.0, "n": *n as i64})).collect();
    let set = doc! {"words": list, "days": seen as i64, "base": base, "hit": if checked > 0 { hits as f64 / checked as f64 } else { 0.0 }, "checked": checked as i64, "at": now().bson()};
    a.stats.collection("news_model").upsert_one(doc! {"_id": sym}, doc! {"$set": set}).await?;
    Ok(())
}

/// news_view is the news of the last 3 days (every topic), each headline scored by the metal's word weights: what it
/// points to against the usual next-day move. The most telling headlines are listed first.
async fn news_view(a: &A, metal: &str, elasticity: f64) -> Option<NewsView> {
    let sym = match metal {
        "Gold" => "GOLD",
        "Silver" => "SILVER",
        _ => return None,
    };
    let model = a.stats.collection("news_model").find_one(doc! {"_id": sym}, FindOpts::new()).await.ok().flatten();
    let mut table: HashMap<String, (f64, usize)> = HashMap::new();
    let mut view = NewsView { sym: sym.into(), ..Default::default() };
    if let Some(m) = &model {
        for w in m.get_array("words").map(|a| a.iter().filter_map(Bson::as_document).cloned().collect::<Vec<_>>()).unwrap_or_default() {
            let n = w.get_i64("n").unwrap_or(0) as usize;
            table.insert(w.get_str("w").unwrap_or_default().to_string(), (w.get_f64("x").unwrap_or(0.0), n));
        }
        view.days = m.get_i64("days").unwrap_or(0) as usize;
        view.hit_rate = m.get_f64("hit").unwrap_or(0.0);
        view.checked = m.get_i64("checked").unwrap_or(0) as usize;
        view.at = m.get_datetime("at").map(|t| t.to_chrono().to_rfc3339()).unwrap_or_default();
    }
    for (w, p) in PRIOR {
        table.entry(w.to_string()).or_insert((p, 0));
    }
    let since = day_string(today_number() - 3);
    let rows = a.stats.collection("news").find(doc! {"day": {"$gte": &since}}, FindOpts::new().sort(doc! {"day": -1}).limit(400)).await.ok()?;
    let mut scores = Vec::new();
    for d in rows {
        let words: Vec<String> = d.get_array("words").map(|a| a.iter().filter_map(Bson::as_str).map(String::from).collect()).unwrap_or_default();
        // A headline says what its most telling words say: the 5 weighed most, either way (the many words that say
        // little would otherwise wash every headline out to nothing).
        let mut xs: Vec<f64> = words.iter().filter_map(|w| table.get(w).map(|x| x.0)).collect();
        xs.sort_by(|x, y| y.abs().total_cmp(&x.abs()));
        xs.truncate(5);
        let score = if xs.is_empty() { 0.0 } else { xs.iter().sum::<f64>() / xs.len() as f64 };
        scores.push(score);
        view.items.push(NewsItem {
            title: d.get_str("title").unwrap_or_default().into(),
            src: d.get_str("src").unwrap_or_default().into(),
            link: d.get_str("link").unwrap_or_default().into(),
            region: d.get_str("region").unwrap_or_default().into(),
            topic: d.get_str("topic").unwrap_or_default().into(),
            day: d.get_str("day").unwrap_or_default().into(),
            score: (score * 1000.0).round() / 1000.0,
            mood: mood(score).into(),
        });
    }
    view.score = if scores.is_empty() { 0.0 } else { (scores.iter().sum::<f64>() / scores.len() as f64 * 1000.0).round() / 1000.0 };
    view.items.sort_by(|x, y| y.score.abs().total_cmp(&x.score.abs()));
    view.items.truncate(40);
    view.mood = mood(view.score).into();
    // What the price's way means for the shop, by its own elasticity (sales fall as the price rises when it is below 0).
    view.demand = match (view.mood.as_str(), elasticity < -0.05, elasticity > 0.05) {
        ("up", true, _) => "News points to a higher price: your sales have gone down when the price rose, so expect fewer sales and keep stock lean.".into(),
        ("up", _, true) => "News points to a higher price: your customers have bought more as prices rose (buying before it goes higher).".into(),
        ("down", true, _) => "News points to a lower price: your sales have gone up when the price fell, so expect more buying; keep stock ready.".into(),
        ("down", _, true) => "News points to a lower price: your customers have bought less when prices fell (waiting for lower).".into(),
        ("flat", _, _) => "News is mixed: no strong pull on the price either way.".into(),
        _ => "Your sales have not followed the price either way yet.".into(),
    };
    let mut ws: Vec<NewsWord> = table.into_iter().filter(|(_, (_, n))| *n >= 3).map(|(w, (x, n))| NewsWord { word: w, weight: (x * 1000.0).round() / 1000.0, seen: n }).collect();
    ws.sort_by(|x, y| y.weight.total_cmp(&x.weight));
    view.up_words = ws.iter().filter(|w| w.weight > 0.0).take(12).cloned().collect();
    view.down_words = ws.iter().rev().filter(|w| w.weight < 0.0).take(12).cloned().collect();
    Some(view)
}

fn mood(score: f64) -> &'static str {
    if score >= 0.05 {
        "up"
    } else if score <= -0.05 {
        "down"
    } else {
        "flat"
    }
}

// ---------- festivals' dates ----------

/// read_holidays reads the India holiday calendar and keeps each festival date it names.
async fn read_holidays(a: &A) -> anyhow::Result<usize> {
    let text = a.http.get(HOLIDAYS).header("User-Agent", USER_AGENT).timeout(Duration::from_secs(20)).send().await?.error_for_status()?.text().await?;
    // A long line goes on in the next one, which starts with a space.
    let text = text.replace("\r\n ", "").replace("\n ", "");
    let col = a.stats.collection("festival_days");
    let mut kept = 0usize;
    for ev in text.split("BEGIN:VEVENT").skip(1) {
        let mut day = String::new();
        let mut name = String::new();
        for line in ev.lines() {
            if let Some(rest) = line.strip_prefix("DTSTART") {
                let v = rest.rsplit(':').next().unwrap_or("").trim();
                if v.len() >= 8 && v[..8].chars().all(|c| c.is_ascii_digit()) {
                    day = format!("{}-{}-{}", &v[..4], &v[4..6], &v[6..8]);
                }
            } else if let Some(rest) = line.strip_prefix("SUMMARY") {
                name = rest.split_once(':').map(|x| x.1).unwrap_or("").trim().to_string();
            }
        }
        let (Some(n), Some((id, off))) = (day_number(&day), festival_for(&name)) else { continue };
        let at = day_string(n + off);
        let set = doc! {"id": id, "day": &at, "name": &name, "at": now().bson()};
        if col.upsert_one(doc! {"_id": format!("{id}:{at}")}, doc! {"$set": set}).await.is_ok() {
            kept += 1;
        }
    }
    Ok(kept)
}

/// load_holidays hands the stored festival dates to the forecast (patterns.rs).
async fn load_holidays(a: &A) {
    let Ok(rows) = a.stats.collection("festival_days").find(doc! {}, FindOpts::new().projection(doc! {"id": 1, "day": 1})).await else { return };
    let dates: Vec<(String, i32)> = rows.iter().filter_map(|d| Some((d.get_str("id").ok()?.to_string(), day_number(d.get_str("day").ok()?)?))).collect();
    set_fetched_festivals(&dates);
}

// ---------- the background rounds ----------

/// start begins the Deep Dive's background work: the stored festival dates now; then every 30 minutes, once a day
/// (after 6 in the morning, IST) the holiday calendar, the news and the news weights, and each half day the stored
/// Deep Dives worked out again for the half day.
pub fn start(a: &A) {
    let a = a.clone();
    tokio::spawn(async move {
        load_holidays(&a).await;
        tokio::select! {
            _ = a.quit.cancelled() => return,
            _ = tokio::time::sleep(Duration::from_secs(150)) => {}
        }
        loop {
            if let Err(e) = tokio::spawn(round(a.clone())).await {
                tracing::error!("deep dive round: {e}");
            }
            tokio::select! {
                _ = a.quit.cancelled() => return,
                _ = tokio::time::sleep(Duration::from_secs(1800)) => {}
            }
        }
    });
}

async fn round(a: A) {
    let n = Utc::now().with_timezone(&ist());
    let today = n.format("%Y-%m-%d").to_string();
    let jobs = a.stats.collection("dd_jobs");
    let last = jobs.find_one(doc! {"_id": "daily"}, FindOpts::new()).await.ok().flatten().and_then(|d| d.get_str("day").ok().map(String::from)).unwrap_or_default();
    if last != today && n.hour() >= 6 {
        // Taken first, so two servers (or a restart) do not run the day's round twice.
        let _ = jobs.upsert_one(doc! {"_id": "daily"}, doc! {"$set": {"day": &today, "at": now().bson()}}).await;
        match read_holidays(&a).await {
            Ok(k) => tracing::info!("festival dates: {k} kept"),
            Err(e) => tracing::warn!("festival dates: {e}"),
        }
        load_holidays(&a).await;
        match read_news(&a).await {
            Ok(k) => tracing::info!("market news: {k} new headlines"),
            Err(e) => tracing::warn!("market news: {e}"),
        }
        for sym in ["GOLD", "SILVER"] {
            if let Err(e) = learn_news(&a, sym).await {
                tracing::warn!("news weights {sym}: {e}");
            }
        }
    }
    // Trending categories: updated directly on each company document once a day (first run starts at once if never run).
    let last_t = jobs.find_one(doc! {"_id": "trending_daily"}, FindOpts::new()).await.ok().flatten().and_then(|d| d.get_str("day").ok().map(String::from)).unwrap_or_default();
    if last_t != today && (n.hour() >= 6 || last_t.is_empty()) {
        let _ = jobs.upsert_one(doc! {"_id": "trending_daily"}, doc! {"$set": {"day": &today, "at": now().bson()}}).await;
        refresh_all_trending(&a).await;
    }
    // The Deep Dives stored for an earlier half day, worked out again one company at a time; one not asked for in
    // 30 days is left (it is worked out when next asked for).
    let (_, slot) = crate::cache::ai_slot();
    let month = Utc::now() - chrono::Duration::days(30);
    let Ok(rows) = a.stats.collection("deepdive").find(doc! {"slot": {"$ne": &slot}, "at": {"$gte": bson::DateTime::from_millis(month.timestamp_millis())}}, FindOpts::new().projection(doc! {"tid": 1, "c": 1}).limit(2000)).await else { return };
    for d in rows {
        if a.quit.is_cancelled() {
            return;
        }
        let (Ok(tid), Ok(metal)) = (d.get_str("tid"), d.get_str("c")) else { continue };
        let Ok(s) = settings_for(&a, tid).await else { continue };
        if !known_metal(&s, metal) {
            continue;
        }
        match work_out(&a, tid, metal, is_imitation(&s, metal)).await {
            Ok(dd) => keep(&a, tid, metal, &dd).await,
            Err(e) => tracing::warn!("deep dive {tid} {metal}: {e}"),
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}
