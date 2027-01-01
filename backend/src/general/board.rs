//! AI insights, built anew in v1.66: one endpoint, GET /api/ai/board, feeds every tab of the AI page, so a figure or a
//! prediction is the same wherever it shows.
//!
//! Live data: the company's book (bills, purchases, products, customers) stays in RAM, keyed by the Redis list version
//! that every save bumps. A call whose version matches reuses the book, and an answer worked out in the last minute
//! with it; after a save only the records it changed are read, and the book is built again from what RAM holds. So
//! nothing shown is older than the last save.
//!
//! Gold and silver are counted in fine (pure metal), not money:
//!   - Invoice profit (wholesale) = fine sold − fine it cost, a line at a time:
//!     fine sold = net weight × (invoice touch + invoice wastage)   (the line's own fine only when it has no touch)
//!     fine cost = net weight × (touch taken from stock + purchase wastage)
//!     where purchase wastage is the product's purchase wastage, else the one Statistics set for its profit.
//!   - Retail profit (v1.72): a retail bill is priced in rupees, so it is money, in two parts. The metal: net weight
//!     × ((retail touch + retail wastage) − (stock touch taken + product's purchase wastage)) at the bill's fine rate.
//!     The rate: what the line charged besides its metal (its rate a gram or a piece, less its discount) − net weight
//!     × the product's purchase rate. It is also shown as fine at that fine rate, so the two can be added; a charge
//!     billed as a line (labour at ₹1 a gram) has no metal's rate, so it is turned at the usual one (fine_worth).
//!   - A line whose product is not among the products (typed on the bill, or since removed) counts the metal's default
//!     profit (Settings → Metal and weights): net weight × profit wastage (fine, in money at a retail bill's fine rate)
//!     plus net weight × profit rate, less its discount. Those defaults are the profit itself, not sale or purchase
//!     figures.
//!
//! Invoices and retail bills are different bills with different buyers: ranges, products and customers are counted
//! for each apart.
//!
//! General (imitation) metals have no fine: everything is money there.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use dashmap::DashMap;
use rustc_hash::FxHashMap;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::Mutex;

use crate::auth::{authenticate_actor, can_read, enforce_plan, enforce_rate_limit, fail_resp, load_company, require_full_ai, require_read};
use crate::general::book::{day_number, day_string, first_nonzero, rate_milli_of, sale_sign, today_number, AiBook, BookRows, Rows};
use crate::general::handlers::{json_ok_envelope, AppState};
use crate::commodities::metalrates;
use crate::models::{Line, RangeGroup, Record};
use crate::general::workdue::DueBook;

/// Live is a company's book for a metal as of its last save, with the answers worked out from it already: by the days
/// asked for and whether predictions were wanted, each kept a minute (the market's rates move without a save).
pub struct Live {
    pub book: AiBook,
    pub ver: String,
    today: i32,
    at: Instant,
    answers: std::sync::Mutex<Vec<(AnswerKey, Instant, bytes::Bytes)>>,
}

type AnswerKey = (i32, i32, bool, bool, bool);
/// How many answers a book keeps at once, the oldest out first.
const MAX_ANSWERS: usize = 12;
const ANSWER_LIFE: Duration = Duration::from_secs(60);

impl Live {
    fn answer(&self, key: AnswerKey) -> Option<bytes::Bytes> {
        let held = self.answers.lock().unwrap_or_else(|e| e.into_inner());
        held.iter().find(|(k, at, _)| *k == key && at.elapsed() < ANSWER_LIFE).map(|x| x.2.clone())
    }

    fn keep(&self, key: AnswerKey, answer: bytes::Bytes) {
        let mut held = self.answers.lock().unwrap_or_else(|e| e.into_inner());
        held.retain(|(k, at, _)| *k != key && at.elapsed() < ANSWER_LIFE);
        if held.len() >= MAX_ANSWERS {
            held.remove(0);
        }
        held.push((key, Instant::now(), answer));
    }
}

/// Shelf is what RAM holds for one company and metal: the records the book is made from, and the book.
#[derive(Default)]
struct Shelf {
    rows: Option<BookRows>,
    live: Option<Arc<Live>>,
}

/// Books in RAM by (company, metal). Bounded: past 128 the oldest goes, and one nobody uses leaves (ram.rs).
static BOOKS: LazyLock<DashMap<(String, String), Arc<Mutex<Shelf>>>> = LazyLock::new(DashMap::new);

/// live_book is the company's book for a metal, as of its last save. A save since the last one is caught up with by
/// reading what it changed; several people asking together wait for one read. Without Redis (no list version) a book
/// lives 15 seconds.
pub async fn live_book(state: &AppState, tid: &str, metal: &str, imitation: bool) -> anyhow::Result<Arc<Live>> {
    super::ram::touch(tid);
    let key = (tid.to_string(), metal.to_string());
    if !BOOKS.contains_key(&key) && BOOKS.len() >= 128 {
        let oldest = BOOKS.iter().filter_map(|e| e.value().try_lock().ok().map(|s| (s.live.as_ref().map(|l| l.at), e.key().clone()))).min_by_key(|x| x.0).map(|x| x.1);
        if let Some(old) = oldest {
            BOOKS.remove(&old);
        }
    }
    let slot = BOOKS.entry(key).or_default().value().clone();
    let mut held = slot.lock().await;
    let ver = state.redis.list_version(tid).await.unwrap_or_default();
    let today = today_number();
    let max_age = if ver.is_empty() { Duration::from_secs(15) } else { Duration::from_secs(1800) };
    if let Some(l) = held.live.as_ref().filter(|l| l.ver == ver && l.today == today && l.at.elapsed() < max_age) {
        return Ok(l.clone());
    }
    // Out of the slot while it is read: a read that fails half-way starts over next time.
    let mut rows = held.rows.take().unwrap_or_else(|| BookRows::new(metal));
    let (synced, company) = tokio::join!(rows.sync(&state.db, tid, metal), load_company(&state.db, &state.auth, tid));
    synced?;
    let live = Arc::new(Live { book: AiBook::build(&rows, company?, metal, imitation), ver, today, at: Instant::now(), answers: Default::default() });
    *held = Shelf { rows: Some(rows), live: Some(live.clone()) };
    Ok(live)
}

/// Works in RAM by company, every metal's, for when each should be finished (workdue.rs).
static WORKS: LazyLock<DashMap<String, Arc<Mutex<Due>>>> = LazyLock::new(DashMap::new);

/// Due is a company's works, and when each should be finished as last worked out from them: the list version it is as of, and
/// since when.
#[derive(Default)]
struct Due {
    rows: Option<Rows>,
    book: Option<(Option<String>, Instant, Arc<DueBook>)>,
}

/// due_book is when each of a company's works should be finished, as of its last save. Learning the days from the finished works
/// compares every two of them, so the book stands until something is saved, a work template changes or the day does: the Works
/// page asks for it with every page and every search. Without Redis (no list version) it lives 5 seconds, as a list does (pages.rs).
pub async fn due_book(state: &AppState, tid: &str) -> anyhow::Result<Arc<DueBook>> {
    super::ram::touch(tid);
    let slot = WORKS.entry(tid.to_string()).or_default().value().clone();
    let mut held = slot.lock().await;
    let ver = state.redis.list_version(tid).await;
    let company = load_company(&state.db, &state.auth, tid).await?;
    let max_age = if ver.is_none() { Duration::from_secs(5) } else { Duration::from_secs(1800) };
    if let Some((v, at, b)) = &held.book {
        if *v == ver && at.elapsed() < max_age && b.today == today_number() && b.templates == company.work_templates {
            return Ok(b.clone());
        }
    }
    // Out of the slot while they are read: a read that fails half-way starts over next time.
    let mut rows = held.rows.take().unwrap_or_else(|| Rows::new("works", None));
    rows.sync(&state.db, tid).await?;
    let book = Arc::new(DueBook::build(company, &rows));
    *held = Due { rows: Some(rows), book: Some((ver, Instant::now(), book.clone())) };
    Ok(book)
}

/// forget lets go of a company's books and works, or with no company of all of them.
pub fn forget(tid: &str) {
    BOOKS.retain(|k, _| !tid.is_empty() && k.0 != tid);
    WORKS.retain(|k, _| !tid.is_empty() && k != tid);
}

/// One line's profit: fine (wholesale), money (retail and labour), and what it was worked from.
#[derive(Default, Clone, Copy)]
pub(super) struct LineProfit {
    weight: i64,
    pub(super) sale_fine: i64,
    pub(super) cost_fine: i64,
    pub(super) fine: i64,
    pub(super) retail_paise: i64,
    pub(super) retail_fine: i64,
    // A retail line's profit in its two parts: the metal's (in money at the bill's fine rate) and the rate's.
    retail_metal_paise: i64,
    retail_rate_paise: i64,
    pub(super) labour_paise: i64,
    pub(super) amount_paise: i64,
    // A retail line: its fine sold counts in the totals, not in the invoices' fine profit.
    pub(super) retail: bool,
}

#[inline]
fn mul_div(a: i64, b: i64, c: i64, d: i64) -> i64 {
    // a × b × c / d in 128 bits, rounded: weights × rates × touches overflow 64 bits.
    let n = a as i128 * b as i128 * c as i128;
    ((n + (d as i128 / 2) * n.signum()) / d as i128) as i64
}

/// The cost of a quantity at a purchase rate, as the app prices lines: a piece, a gram (qty) or a kilogram.
fn cost_by(rate_type: &str, net: i64, pieces: i64, rate: i64) -> i64 {
    match rate_type {
        "qty" | "piece" if net == 0 && pieces > 0 => pieces * rate,
        "piece" => pieces * rate,
        "qty" => (net * rate + 500) / 1000,
        _ => (net * rate + 500_000) / 1_000_000,
    }
}

/// The money value of a weight at a touch (bps) and a fine rate (thousandths of a rupee a gram of fine).
#[inline]
fn metal_value(net: i64, f_rate: i64, touch: i64) -> i64 {
    if f_rate > 0 && net != 0 && touch != 0 {
        mul_div(net, f_rate, touch, 100_000_000)
    } else {
        0
    }
}

/// The rate a retail line's profit in rupees is turned into fine at: the line's own, unless that is no metal's. A charge
/// billed as a line (250 g of labour at ₹1 a gram) has a rate far below the one the metal is billed at, and turned at it
/// ₹25,000 would be 25 kg of fine; the usual rate stands in for it.
fn fine_worth(book: &AiBook, own: i64) -> i64 {
    if own > 0 && own * 5 < book.usual_rate { book.usual_rate } else { own }
}

/// A line's profit by the rules at the top of this file. `retail` is a retail bill (priced in rupees).
pub(super) fn line_profit(book: &AiBook, retail: bool, l: &Line) -> LineProfit {
    let net = l.net_mg();
    let sold = l.amount_paise - l.discount_paise;
    let mut out = LineProfit { weight: net, amount_paise: sold, ..Default::default() };
    let is_retail = retail || l.rate_type == "retail";
    let f_rate = rate_milli_of(l.fine_rate_paise, l.fine_rate_milli);
    let Some(p) = book.by_product.get(&l.product_id).map(|&i| &book.products[i]) else {
        // Not among the products: the metal's default profit, counted directly (a gram's profit, or a piece's when
        // the line has pieces and no weight).
        let md = &book.metal_def;
        let rate_profit = cost_by("qty", net, l.pieces, md.profit_rate_paise) - l.discount_paise;
        if book.imitation {
            out.labour_paise = rate_profit;
            return out;
        }
        if is_retail {
            out.retail_metal_paise = metal_value(net, f_rate, md.profit_wastage_bps);
            out.retail_rate_paise = rate_profit;
            out.retail_paise = out.retail_metal_paise + out.retail_rate_paise;
            if f_rate > 0 {
                out.retail_fine = mul_div(out.retail_paise, 10_000, 1, fine_worth(book, f_rate));
            }
            out.sale_fine = if l.touch_bps > 0 { mul_div(net, l.touch_bps + l.wastage_bps, 1, 10_000) } else { 0 };
            out.retail = true;
            return out;
        }
        out.labour_paise = rate_profit;
        if l.rate_type == "qty" {
            return out;
        }
        out.fine = mul_div(net, md.profit_wastage_bps, 1, 10_000);
        out.sale_fine = l.fine_mg_eff();
        out.cost_fine = out.sale_fine - out.fine;
        return out;
    };
    // The product's own purchase wastage and rate: its purchase figures first, else those set for Statistics; a rate
    // still missing is its category's default price.
    // v1.80: the product's own figures win. Statistics' figures only fill what the product lacks: a copy saved there
    // once (4.5%) went on hiding the product's later purchase wastage (4%), and the fine profit came out short.
    let p_wst = first_nonzero(&[p.purchase_wastage_bps, p.profit_purchase_wastage_bps]);
    let p_rate = first_nonzero(&[p.purchase_rate_paise, p.profit_purchase_rate_paise, p.category_rate_paise]);
    if book.imitation {
        out.labour_paise = sold - cost_by(&l.rate_type, net, l.pieces, p_rate);
        return out;
    }
    if is_retail {
        let touch = l.stock_touch();
        // A fixed price a piece carries no metal value of its own: all of it is the rate's, and the metal is its cost.
        let metal_sold = if l.retail_unit == "fixed" { 0 } else { metal_value(net, f_rate, l.touch_bps + l.wastage_bps) };
        out.retail_metal_paise = metal_sold - metal_value(net, f_rate, touch + p_wst);
        out.retail_rate_paise = (sold - metal_sold) - cost_by("qty", net, l.pieces, p_rate);
        out.retail_paise = out.retail_metal_paise + out.retail_rate_paise;
        if f_rate > 0 {
            out.retail_fine = mul_div(out.retail_paise, 10_000, 1, fine_worth(book, f_rate));
        }
        out.sale_fine = if touch > 0 { mul_div(net, touch + l.wastage_bps, 1, 10_000) } else { 0 };
        out.retail = true;
        return out;
    }
    if l.rate_type == "qty" {
        // With Tax lines are priced by the gram: money only.
        out.labour_paise = sold - cost_by("qty", net, l.pieces, p_rate);
        return out;
    }
    // Fine sold is the net weight at the line's touch and wastage, as the cost is worked, not the bill's fine rounded
    // to the metal's decimals (half a gram of silver either way a line). A line with no touch keeps its own fine.
    out.sale_fine = if l.touch_bps > 0 { mul_div(net, l.touch_bps + l.wastage_bps, 1, 10_000) } else { l.fine_mg };
    out.cost_fine = mul_div(net, l.stock_touch() + p_wst, 1, 10_000);
    out.fine = out.sale_fine - out.cost_fine;
    // Labour on a wholesale line (a rate a gram or a piece) is money earned beside the fine.
    if sold != 0 {
        out.labour_paise = sold - if p_rate > 0 { cost_by(&l.rate_type, net, l.pieces, p_rate) } else { 0 };
    }
    out
}

/// The range group a line falls in: its product in the group and its stock touch within the group's touch range.
/// The narrowest match wins. Returns the group's id, or "" for none.
fn range_of<'a>(groups: &'a [RangeGroup], metal: &str, product: &str, touch: i64) -> Option<&'a RangeGroup> {
    groups
        .iter()
        .filter(|g| (g.metal.is_empty() || g.metal == metal) && g.product_ids.iter().any(|x| x == product))
        .filter(|g| touch >= g.min_touch_bps && (g.max_touch_bps == 0 || touch <= g.max_touch_bps))
        .min_by_key(|g| if g.max_touch_bps == 0 { 10_000 } else { g.max_touch_bps } - g.min_touch_bps)
}

#[derive(Default)]
struct Tot {
    count: i64,
    amount: i64,
    fine: i64,
    weight: i64,
}

impl Tot {
    fn add(&mut self, r: &Record) {
        self.count += 1;
        self.amount += r.amount_paise;
        self.weight += r.lines.iter().map(Line::net_mg).sum::<i64>();
        self.fine += r.lines.iter().map(Line::fine_mg_eff).sum::<i64>();
    }
    fn json(&self) -> Value {
        json!({ "count": self.count, "amountPaise": self.amount, "fineMg": self.fine, "weightMg": self.weight })
    }
}

#[derive(Default)]
struct Acc {
    name: String,
    extra: String,
    bills: i64,
    weight: i64,
    sale_fine: i64,
    cost_fine: i64,
    fine: i64,
    retail_paise: i64,
    retail_fine: i64,
    retail_metal: i64,
    retail_rate: i64,
    labour_paise: i64,
    amount: i64,
    lines: i64,
    // Invoice lines only (no retail): the fine sold and weight behind the invoices' fine profit.
    inv_sale_fine: i64,
    inv_weight: i64,
}

impl Acc {
    fn add(&mut self, s: i64, lp: &LineProfit) {
        self.weight += s * lp.weight;
        self.sale_fine += s * lp.sale_fine;
        self.cost_fine += s * lp.cost_fine;
        self.fine += s * lp.fine;
        self.retail_paise += s * lp.retail_paise;
        self.retail_fine += s * lp.retail_fine;
        self.retail_metal += s * lp.retail_metal_paise;
        self.retail_rate += s * lp.retail_rate_paise;
        self.labour_paise += s * lp.labour_paise;
        self.amount += s * lp.amount_paise;
        self.lines += 1;
        if !lp.retail {
            self.inv_sale_fine += s * lp.sale_fine;
            self.inv_weight += s * lp.weight;
        }
    }
    fn json(&self, key: &str) -> Value {
        json!({
            "key": key, "name": self.name, "extra": self.extra, "bills": self.bills, "lines": self.lines,
            "weightMg": self.weight, "saleFineMg": self.sale_fine, "costFineMg": self.cost_fine, "profitFineMg": self.fine,
            "retailProfitPaise": self.retail_paise, "retailProfitFineMg": self.retail_fine, "labourPaise": self.labour_paise,
            "retailMetalPaise": self.retail_metal, "retailRatePaise": self.retail_rate,
            "amountPaise": self.amount, "totalFineMg": self.fine + self.retail_fine,
        })
    }
}

/// One kind of bill's figures (invoices, or retail bills): by range group, by customer (with their range groups) and
/// by product.
#[derive(Default)]
struct Side {
    ranges: FxHashMap<String, Acc>,
    customers: FxHashMap<String, (Acc, FxHashMap<String, Acc>)>,
    products: FxHashMap<String, Acc>,
}

impl Side {
    /// The side's rows, biggest profit first: money-only metals rank by money, the others by fine. At most 300
    /// customers and 50 products.
    fn json(&self, groups: &[RangeGroup], imitation: bool) -> Value {
        let score = |a: &Acc| if imitation { a.labour_paise + a.retail_paise } else { a.fine + a.retail_fine };
        let mut ranges: Vec<(i64, Value)> = self
            .ranges
            .iter()
            .map(|(k, a)| {
                let mut v = a.json(k);
                if let Some(g) = groups.iter().find(|g| g.id == *k) {
                    v["minTouchBps"] = json!(g.min_touch_bps);
                    v["maxTouchBps"] = json!(g.max_touch_bps);
                }
                (score(a), v)
            })
            .collect();
        ranges.sort_by_key(|(p, _)| Reverse(*p));
        let mut customers: Vec<(i64, Value)> = self
            .customers
            .iter()
            .map(|(k, (a, rs))| {
                let mut v = a.json(k);
                let mut rr: Vec<Value> = rs.iter().map(|(gk, ga)| ga.json(gk)).collect();
                rr.sort_by_key(|x| Reverse(x["totalFineMg"].as_i64().unwrap_or(0)));
                v["ranges"] = Value::Array(rr);
                if let Some(id) = k.strip_prefix("c:") {
                    v["id"] = json!(id);
                }
                (score(a), v)
            })
            .collect();
        customers.sort_by_key(|(p, _)| Reverse(*p));
        let mut products: Vec<(i64, Value)> = self.products.iter().map(|(k, a)| (score(a), a.json(k))).collect();
        products.sort_by_key(|(p, _)| Reverse(*p));
        json!({
            "ranges": ranges.into_iter().map(|x| x.1).collect::<Vec<_>>(),
            "customers": customers.into_iter().take(300).map(|x| x.1).collect::<Vec<_>>(),
            "products": products.into_iter().take(50).map(|x| x.1).collect::<Vec<_>>(),
        })
    }
}

/// Day is one day's trade. Sales are invoices before returns, a return is counted apart on the day it came back, and
/// retail bills are a figure of their own, so no day's sales look smaller for goods sold on another. Profit is after
/// returns, as the period's total is.
#[derive(Default, Clone, Copy)]
struct Day {
    sales_fine: i64,
    sales_amount: i64,
    return_fine: i64,
    return_amount: i64,
    retail_sold_fine: i64,
    purchase_fine: i64,
    purchase_amount: i64,
    retail_amount: i64,
    profit_fine: i64,
    retail_profit: i64,
    retail_fine: i64,
    labour: i64,
    weight: i64,
}

/// Holt-Winters with a damped trend and a weekly season, fitted by a small grid search on one-step errors.
/// Returns each day's one-step prediction (made before that day was seen) and the state to forecast from.
struct Hw {
    preds: Vec<f64>,
    level: f64,
    trend: f64,
    season: [f64; 7],
    phi: f64,
    n: usize,
}

fn hw_run(y: &[f64], a: f64, b: f64, g: f64, phi: f64) -> (Hw, f64) {
    let n = y.len();
    let first = y.iter().take(7).sum::<f64>() / 7.0;
    let second = if n >= 14 { y[7..14].iter().sum::<f64>() / 7.0 } else { first };
    let (mut level, mut trend) = (first, (second - first) / 7.0);
    let mut season = [0.0; 7];
    for (i, s) in season.iter_mut().enumerate() {
        *s = y.get(i).copied().unwrap_or(first) - first;
    }
    let mut preds = Vec::with_capacity(n);
    let mut sse = 0.0;
    for (t, &v) in y.iter().enumerate() {
        let si = t % 7;
        let pred = (level + phi * trend + season[si]).max(0.0);
        preds.push(pred);
        if t >= 14 {
            sse += (v - pred).powi(2);
        }
        let nl = a * (v - season[si]) + (1.0 - a) * (level + phi * trend);
        trend = b * (nl - level) + (1.0 - b) * phi * trend;
        season[si] = g * (v - nl) + (1.0 - g) * season[si];
        level = nl;
    }
    (Hw { preds, level, trend, season, phi, n }, sse)
}

fn hw_fit(y: &[f64]) -> Hw {
    let mut best: Option<(Hw, f64)> = None;
    for a in [0.05, 0.1, 0.2, 0.3, 0.5] {
        for b in [0.0, 0.02, 0.05, 0.1] {
            for g in [0.05, 0.1, 0.2, 0.35] {
                let (hw, sse) = hw_run(y, a, b, g, 0.9);
                if best.as_ref().is_none_or(|(_, s)| sse < *s) {
                    best = Some((hw, sse));
                }
            }
        }
    }
    best.map(|b| b.0).unwrap_or(Hw { preds: vec![0.0; y.len()], level: 0.0, trend: 0.0, season: [0.0; 7], phi: 0.9, n: y.len() })
}

impl Hw {
    /// The expected value h days after the last day fitted (h from 1).
    fn ahead(&self, h: usize) -> f64 {
        let damp: f64 = (1..=h).map(|i| self.phi.powi(i as i32)).sum();
        (self.level + damp * self.trend + self.season[(self.n + h - 1) % 7]).max(0.0)
    }
}

/// Pearson correlation and least-squares slope of y on x.
pub(super) fn corr_slope(xs: &[f64], ys: &[f64]) -> (f64, f64) {
    let n = xs.len().min(ys.len()) as f64;
    if n < 3.0 {
        return (0.0, 0.0);
    }
    let mx = xs.iter().sum::<f64>() / n;
    let my = ys.iter().sum::<f64>() / n;
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for (x, y) in xs.iter().zip(ys) {
        sxy += (x - mx) * (y - my);
        sxx += (x - mx).powi(2);
        syy += (y - my).powi(2);
    }
    if sxx <= 0.0 || syy <= 0.0 {
        return (0.0, 0.0);
    }
    (sxy / (sxx.sqrt() * syy.sqrt()), sxy / sxx)
}

/// One measured daily series forecast with the one model: history, backtest (one-step predictions over the last 90
/// days and their errors), the next `horizon` days with an 80% band, and the error figures.
fn forecast(days: &[i32], y: &[f64], horizon: usize, nudge: &[f64]) -> Value {
    if y.len() < 21 || y.iter().all(|v| *v == 0.0) {
        return json!({ "ready": false, "daysOfHistory": y.len(), "needDays": 21 });
    }
    let hw = hw_fit(y);
    let n = y.len();
    let from = n.saturating_sub(90).max(14);
    let (mut sae, mut sse, mut sy, mut bias, mut m) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
    let mut backtest = Vec::with_capacity(n - from);
    for t in from..n {
        let e = y[t] - hw.preds[t];
        sae += e.abs();
        sse += e * e;
        sy += y[t].abs();
        bias += e;
        m += 1.0;
        backtest.push(json!({ "day": day_string(days[t]), "actual": y[t], "predicted": hw.preds[t], "error": e }));
    }
    let rmse = (sse / m.max(1.0)).sqrt();
    let wape = if sy > 0.0 { sae / sy * 100.0 } else { 0.0 };
    let last = days[n - 1];
    let future: Vec<Value> = (1..=horizon)
        .map(|h| {
            let v = (hw.ahead(h) + nudge.get(h - 1).copied().unwrap_or(0.0)).max(0.0);
            let sd = rmse * (1.0 + 0.08 * (h as f64 - 1.0)).sqrt();
            json!({ "day": day_string(last + h as i32), "value": v, "low": (v - 1.2816 * sd).max(0.0), "high": v + 1.2816 * sd })
        })
        .collect();
    let sum = |k: usize| future.iter().take(k).map(|f| f["value"].as_f64().unwrap_or(0.0)).sum::<f64>();
    let history: Vec<Value> = (n.saturating_sub(120)..n).map(|t| json!({ "day": day_string(days[t]), "actual": y[t] })).collect();
    // Weekly errors: the one-step predictions and actuals of each of the last weeks, summed, so the page can show how
    // far off a whole week was, not only a day.
    let mut weeks: Vec<Value> = Vec::new();
    let mut t = n;
    while t >= from + 7 && weeks.len() < 12 {
        let (a, p): (f64, f64) = (t - 7..t).fold((0.0, 0.0), |(a, p), i| (a + y[i], p + hw.preds[i]));
        weeks.push(json!({ "from": day_string(days[t - 7]), "to": day_string(days[t - 1]), "actual": a, "predicted": p, "error": a - p }));
        t -= 7;
    }
    weeks.reverse();
    json!({
        "ready": true, "method": "Holt-Winters (damped trend, weekly season) fitted on your own daily history",
        "daysOfHistory": n, "history": history, "backtest": backtest, "weeks": weeks, "future": future,
        "next7": sum(7), "next30": sum(30.min(horizon)),
        "errors": { "mae": sae / m.max(1.0), "rmse": rmse, "wapePct": wape, "accuracyPct": (100.0 - wape).max(0.0), "bias": bias / m.max(1.0), "days": m as i64 },
    })
}

#[derive(Deserialize)]
pub struct BoardQuery {
    pub metal: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
}

/// GET /api/ai/board?metal=&from=YYYY-MM-DD&to=YYYY-MM-DD — every figure of the AI page, live (see the top of the file).
/// For the root account alone since v2.00: people read the Statistics page, which plain.rs answers.
pub async fn get_board(State(state): State<Arc<AppState>>, headers: HeaderMap, Query(q): Query<BoardQuery>) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_rate_limit(&actor, &state.redis).await {
        return r;
    }
    if let Err(r) = enforce_plan(&actor, "ai", &state.db, &state.redis, &state.auth).await {
        return r;
    }
    if let Err(r) = require_full_ai(&actor) {
        return r;
    }
    for kind in ["invoices", "products"] {
        if let Err(r) = require_read(&actor, kind) {
            return r;
        }
    }
    let tid = actor.tenant_id.clone();
    let company = match load_company(&state.db, &state.auth, &tid).await {
        Ok(c) => c,
        Err(_) => return fail_resp(500, "Something went wrong"),
    };
    let mut metal = q.metal.unwrap_or_default().trim().to_string();
    if metal.is_empty() {
        metal = if company.default_metal.is_empty() { "Gold".into() } else { company.default_metal.clone() };
    }
    if !company.known_metal(&metal) {
        return fail_resp(422, "Choose a metal from Settings → Metal and weights");
    }
    let imitation = company.is_imitation(&metal);
    let live = match live_book(&state, &tid, &metal, imitation).await {
        Ok(v) => v,
        Err(e) => {
            tracing::error!("ai board for {tid}: {e:#}");
            return fail_resp(500, "Something went wrong");
        }
    };
    let today = today_number();
    // The period: as asked, else this financial year (from 1 April).
    let fy = {
        let t = day_string(today);
        let (y, m): (i32, i32) = (t[..4].parse().unwrap_or(2026), t[5..7].parse().unwrap_or(1));
        format!("{}-04-01", if m >= 4 { y } else { y - 1 })
    };
    let from = q.from.as_deref().and_then(day_number).unwrap_or_else(|| day_number(&fy).unwrap_or(today - 365));
    let to = q.to.as_deref().and_then(day_number).unwrap_or(today).max(from);
    let full = actor.root || actor.ai_full;
    // A company's own role may read statistics without retail bills or customers: it gets neither here.
    let (see_retail, see_names) = (can_read(&actor.role, "retail"), can_read(&actor.role, "customers"));
    let asked = (from, to, full, see_retail, see_names);
    if let Some(raw) = live.answer(asked) {
        return json_ok_envelope("AI insights", &raw);
    }
    let (book, ver) = (&live.book, &live.ver);

    let mut sales = Tot::default();
    let mut returns = Tot::default();
    let mut retail = Tot::default();
    let mut purchases = Tot::default();
    let mut total = Acc::default();
    // Invoices (0) and retail bills (1) apart: their buyers and what they sold are counted each on its own side.
    let mut sides: [Side; 2] = Default::default();
    let mut daily: BTreeMap<i32, Day> = BTreeMap::new();
    // The whole history's daily sales and profit, for the forecast (not only the period). Returns are left out: one
    // comes back days after its sale, so counted on its own day it reads as a day that sold less than expected.
    let mut hist: FxHashMap<i32, (f64, f64)> = FxHashMap::default();
    let groups = &company.range_groups;

    for r in &book.bills {
        let Some(d) = r.date_day else { continue };
        let s = sale_sign(r) as i64;
        if s == 0 {
            continue;
        }
        let is_retail = r.kind == "retail";
        if is_retail && !see_retail {
            continue;
        }
        let in_period = d >= from && d <= to;
        let mut bill_fine = 0i64;
        let mut bill_profit = 0.0f64;
        let mut day = Day::default();
        let (pkey, pname, pphone) = book.party_identity(r);
        let pkey = if pkey.is_empty() { "walk-in".to_string() } else { pkey };
        let side = &mut sides[usize::from(is_retail)];
        // The range groups and products this bill already counted, so a bill with several lines in one range group
        // or of one product counts once in that row's bills.
        let (mut seen_g, mut seen_p): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
        for l in &r.lines {
            let lp = line_profit(book, is_retail, l);
            bill_fine += s * l.fine_mg_eff();
            bill_profit += if imitation { (s * (lp.labour_paise + lp.retail_paise)) as f64 } else { (s * (lp.fine + lp.retail_fine)) as f64 };
            if !in_period {
                continue;
            }
            day.profit_fine += s * lp.fine;
            day.retail_profit += s * lp.retail_paise;
            day.retail_fine += s * lp.retail_fine;
            day.labour += s * lp.labour_paise;
            day.weight += s * lp.weight;
            total.add(s, &lp);
            let g = range_of(groups, &metal, &l.product_id, l.stock_touch());
            let (gid, gname) = g.map(|g| (g.id.clone(), crate::general::book::group_path_of(groups, g))).unwrap_or_else(|| (String::new(), "No range group".into()));
            let ra = side.ranges.entry(gid.clone()).or_default();
            if ra.name.is_empty() {
                ra.name = gname.clone();
            }
            ra.add(s, &lp);
            let new_g = !seen_g.contains(&gid);
            if new_g {
                ra.bills += 1;
                seen_g.push(gid.clone());
            }
            let (ca, cr) = side.customers.entry(pkey.clone()).or_default();
            ca.add(s, &lp);
            let crr = cr.entry(gid).or_default();
            if crr.name.is_empty() {
                crr.name = gname;
            }
            crr.add(s, &lp);
            crr.bills += i64::from(new_g);
            let pk = if l.product_id.is_empty() { format!("d:{}", l.description) } else { l.product_id.clone() };
            let new_p = !seen_p.contains(&pk);
            let pa = side.products.entry(pk.clone()).or_default();
            if pa.name.is_empty() {
                pa.name = book.by_product.get(&l.product_id).map(|&i| book.products[i].name.clone()).unwrap_or_else(|| l.description.clone());
            }
            pa.add(s, &lp);
            if new_p {
                pa.bills += 1;
                seen_p.push(pk);
            }
        }
        if s > 0 {
            let h = hist.entry(d).or_default();
            h.0 += if imitation { r.amount_paise as f64 } else { bill_fine as f64 };
            h.1 += bill_profit;
        }
        if !in_period {
            continue;
        }
        if s < 0 {
            returns.add(r);
            day.return_amount = r.amount_paise;
            day.return_fine = -bill_fine;
        } else if is_retail {
            retail.add(r);
            day.retail_amount = r.amount_paise;
            day.retail_sold_fine = bill_fine;
        } else {
            sales.add(r);
            day.sales_amount = r.amount_paise;
            day.sales_fine = bill_fine;
        }
        let ca = &mut sides[usize::from(is_retail)].customers.entry(pkey).or_default().0;
        ca.bills += 1;
        if ca.name.is_empty() {
            ca.name = if pname.is_empty() { "Walk-in buyers".into() } else { pname };
            ca.extra = pphone;
        }
        let dd = daily.entry(d).or_default();
        dd.sales_fine += day.sales_fine;
        dd.sales_amount += day.sales_amount;
        dd.return_fine += day.return_fine;
        dd.return_amount += day.return_amount;
        dd.retail_amount += day.retail_amount;
        dd.retail_sold_fine += day.retail_sold_fine;
        dd.profit_fine += day.profit_fine;
        dd.retail_profit += day.retail_profit;
        dd.retail_fine += day.retail_fine;
        dd.labour += day.labour;
        dd.weight += day.weight;
    }
    for r in &book.purchases {
        let Some(d) = r.date_day else { continue };
        if d < from || d > to {
            continue;
        }
        purchases.add(r);
        let dd = daily.entry(d).or_default();
        dd.purchase_fine += r.lines.iter().map(Line::fine_mg_eff).sum::<i64>();
        dd.purchase_amount += r.amount_paise;
    }

    let daily_rows: Vec<Value> = daily
        .iter()
        .map(|(d, x)| json!({
            "day": day_string(*d), "salesFineMg": x.sales_fine, "salesAmountPaise": x.sales_amount,
            "returnsFineMg": x.return_fine, "returnsAmountPaise": x.return_amount,
            "retailAmountPaise": x.retail_amount, "retailSoldFineMg": x.retail_sold_fine,
            "purchaseFineMg": x.purchase_fine, "purchaseAmountPaise": x.purchase_amount, "profitFineMg": x.profit_fine,
            "retailProfitPaise": x.retail_profit, "retailProfitFineMg": x.retail_fine, "labourPaise": x.labour, "weightMg": x.weight,
        }))
        .collect();

    let mut out = json!({
        "metal": metal, "imitation": imitation, "unit": company.unit_for(&metal),
        "from": day_string(from), "to": day_string(to), "today": day_string(today),
        "generatedAt": chrono::Utc::now().to_rfc3339(), "liveVersion": ver, "fullAi": full,
        "measure": if imitation { "amount" } else { "fine" },
        "totals": {
            "sales": sales.json(), "salesReturns": returns.json(), "retail": retail.json(), "purchases": purchases.json(),
            "netSalesFineMg": sales.fine - returns.fine + retail.fine, "netSalesAmountPaise": sales.amount - returns.amount + retail.amount,
        },
        "profit": {
            "invoice": { "saleFineMg": total.inv_sale_fine, "costFineMg": total.cost_fine, "profitFineMg": total.fine, "labourPaise": total.labour_paise, "weightMg": total.inv_weight },
            "retail": { "profitPaise": total.retail_paise, "profitFineMg": total.retail_fine, "metalPaise": total.retail_metal, "ratePaise": total.retail_rate },
            "totalFineMg": total.fine + total.retail_fine,
            "totalPaise": total.labour_paise + total.retail_paise,
        },
        "invoices": sides[0].json(groups, imitation),
        "retailBills": sides[1].json(groups, imitation),
        "daily": daily_rows,
    });

    if !see_names {
        for side in ["invoices", "retailBills"] {
            out[side]["customers"] = json!([]);
        }
    }
    if full {
        out["predictions"] = predictions(&state, book, &metal, imitation, &hist, today).await;
    }
    let Ok(raw) = serde_json::to_vec(&out).map(bytes::Bytes::from) else { return fail_resp(500, "Something went wrong") };
    live.keep(asked, raw.clone());
    json_ok_envelope("AI insights", &raw)
}

/// The predictions part: sales and profit forecasts from one model, nudged by the metal price's measured effect, and
/// the market factors (MCX, Comex, USD/INR, platinum) with how each has moved sales.
async fn predictions(state: &AppState, book: &AiBook, metal: &str, imitation: bool, hist: &FxHashMap<i32, (f64, f64)>, today: i32) -> Value {
    let start = book.data_start().max(today - 730);
    let days: Vec<i32> = (start..today).collect();
    let sales: Vec<f64> = days.iter().map(|d| hist.get(d).map_or(0.0, |x| x.0)).collect();
    let profit: Vec<f64> = days.iter().map(|d| hist.get(d).map_or(0.0, |x| x.1)).collect();

    // The metal's daily price: MCX day closes kept by the app (rupees a kg, years of them), else the five-minute rates.
    let sym = match metal { "Gold" => "GOLD", "Silver" => "SILVER", _ => "" };
    let mut price: Vec<(i32, f64)> = Vec::new();
    let mut price_src = "";
    if !sym.is_empty() {
        if let Ok(bars) = state.db.find_mcx_days(sym, &day_string(start)).await {
            // MCX closes are kept in paise a kilogram; gold is quoted a 10 g, as the bullion feeds and the market rates show it.
            let per = if metal == "Gold" { 10_000.0 } else { 100.0 };
            price = bars.iter().filter_map(|b| day_number(&b.day).map(|d| (d, b.close_paise as f64 / per))).collect();
            price_src = if metal == "Gold" { "MCX day closes, ₹ a 10 g" } else { "MCX day closes, ₹ a kg" };
        }
    }
    let rates = metalrates::daily_closes(state, 120).await;
    if price.len() < 30 && !sym.is_empty() {
        let key = if metal == "Gold" { "gold" } else { "silver" };
        if let Some(p) = rates.get(key).filter(|p| p.len() > price.len()) {
            price = p.clone();
            price_src = if metal == "Gold" { "Gold futures (bullion feed), ₹ a 10 g" } else { "Silver futures (bullion feed), ₹ a kg" };
        }
    }

    // How a day's price move showed in the next day's sales: correlate the day's % change with the next day's sales
    // surprise (actual − what the model expected, as a share of average sales).
    let fit = if sales.len() >= 21 { Some(hw_fit(&sales)) } else { None };
    let mean = sales.iter().sum::<f64>() / sales.len().max(1) as f64;
    let effect = |series: &[(i32, f64)]| -> Value {
        let (Some(hw), true) = (fit.as_ref(), mean > 0.0) else { return json!({ "days": 0 }) };
        let (mut xs, mut ys) = (Vec::new(), Vec::new());
        for w in series.windows(2) {
            let ((d0, p0), (d1, p1)) = (w[0], w[1]);
            if p0 <= 0.0 || d1 - d0 > 4 {
                continue;
            }
            let Some(i) = days.iter().position(|d| *d == d1 + 1) else { continue };
            xs.push((p1 - p0) / p0 * 100.0);
            ys.push((sales[i] - hw.preds[i]) / mean * 100.0);
        }
        let (c, b) = corr_slope(&xs, &ys);
        json!({ "days": xs.len(), "corr": c, "slopePct": b, "strong": xs.len() >= 20 && c.abs() >= 0.2 })
    };
    let price_effect = effect(&price);
    // Nudge the first three forecast days by the last price move, when the effect is measured and clear.
    let mut nudge = vec![0.0; 3];
    if price_effect["strong"].as_bool() == Some(true) {
        if let [.., (_, p0), (_, p1)] = price.as_slice() {
            if *p0 > 0.0 {
                let move_pct = (p1 - p0) / p0 * 100.0;
                let slope = price_effect["slopePct"].as_f64().unwrap_or(0.0);
                for (k, n) in nudge.iter_mut().enumerate() {
                    *n = mean * slope * move_pct / 100.0 * 0.5f64.powi(k as i32);
                }
            }
        }
    }
    let trend = |p: &[(i32, f64)]| -> Value {
        let Some(&(_, last)) = p.last() else { return Value::Null };
        let back = |n: i32| p.iter().rev().find(|(d, _)| *d <= p.last().map_or(0, |x| x.0) - n).map(|x| x.1);
        let ch = |n: i32| back(n).filter(|v| *v > 0.0).map(|v| (last - v) / v * 100.0);
        let sma = |n: usize| if p.len() >= n { Some(p[p.len() - n..].iter().map(|x| x.1).sum::<f64>() / n as f64) } else { None };
        let dir = match (sma(10), sma(30)) {
            (Some(a), Some(b)) if a > b * 1.005 => "rising",
            (Some(a), Some(b)) if a < b * 0.995 => "falling",
            (Some(_), Some(_)) => "flat",
            _ => "",
        };
        json!({ "last": last, "change1Pct": ch(1), "change7Pct": ch(7), "change30Pct": ch(30), "trend": dir })
    };
    let factors: Vec<Value> = metalrates::SPOT_KEYS
        .iter()
        .map(|(k, name)| (k.to_string(), name.to_string()))
        .chain([("mcxgold".to_string(), "MCX Gold".to_string()), ("mcxsilver".to_string(), "MCX Silver".to_string())])
        .map(|(k, name)| {
            let s = rates.get(&k).cloned().unwrap_or_default();
            json!({ "key": k, "name": name, "effect": effect(&s), "move": trend(&s), "days": s.len() })
        })
        .collect();
    let price_points: Vec<Value> = price.iter().rev().take(180).rev().map(|(d, v)| json!({ "day": day_string(*d), "close": v })).collect();

    json!({
        "measure": if imitation { "amount" } else { "fine" },
        "sales": forecast(&days, &sales, 30, &nudge),
        "profit": forecast(&days, &profit, 30, &[]),
        "price": { "metal": metal, "source": price_src, "points": price_points, "move": trend(&price), "effect": price_effect, "nudged": nudge.iter().any(|x| *x != 0.0) },
        "factors": factors,
        "latestRates": metalrates::latest().await,
    })
}
