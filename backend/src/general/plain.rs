//! Statistics as a shop reads them every day (v2.00). The mathematics (the layers, the models and their errors, prices
//! against demand, the Deep Dive) stay on the server, which goes on working them out and learning from them; this module
//! asks them and says only what comes of it. GET /api/ai/plain reads the bills alone and answers at once:
//!   - the profit of today, the last 7 days, this month, this financial year or any dates, day by day or month by month;
//!   - the customers who bought the most in that time.
//!
//! GET /api/ai/plain/ahead asks the models, which may work for some seconds the first time in a half day:
//!   - one profit expected, though several ways work it out: forecast.rs weighs each way by how near it came before;
//!   - the products and categories selling well above their usual;
//!   - what runs out next, by when to order it and how much (insights.rs, compute_reorder);
//!   - the weight each product should sell in the next 30 days, from its demand and where MCX is heading.
//!
//! Gold and silver lead with fine, their money beside it; an imitation metal is money alone (board.rs says how a line's
//! profit is counted, and this page counts it the same way).

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};

use super::board::{line_profit, live_book, Live};
use super::book::{day_number, day_string, sale_sign, AiBook};
use super::deepdive::{dive, metal_of, trending, DeepDive};
use super::forecast::{active_fc_cache_kind, compute_forecast};
use super::guard::{can_read, require_read, take_seat};
use super::insights::{compute_insights, compute_reorder, ReorderOpts};
use super::util::spawn;
use super::web::{fail, ok, Ctx, Res};
use super::A;
use crate::models::Record;

/// A longer time than this is shown month by month, a shorter one day by day.
const MOST_DAYS: i32 = 62;
/// How many of each list the page shows.
const TOP_CUSTOMERS: usize = 10;
const MOST_REFILLS: usize = 40;
const MOST_WEIGHTS: usize = 25;

/// Trade is what some days came to. main is the figure the business keeps its books in: fine for gold and silver, money
/// for an imitation metal; labour is the money earned beside the fine.
#[derive(Default, Clone, Copy)]
struct Trade {
    sales: i64,
    amount: i64,
    profit: i64,
    labour: i64,
    bills: i64,
}

impl Trade {
    fn add(&mut self, x: &Trade) {
        self.sales += x.sales;
        self.amount += x.amount;
        self.profit += x.profit;
        self.labour += x.labour;
        self.bills += x.bills;
    }
    fn json(&self) -> Value {
        json!({ "sales": self.sales, "amountPaise": self.amount, "profit": self.profit, "labourPaise": self.labour, "bills": self.bills })
    }
}

/// bill_trade is one bill's part in it, a return taken off.
fn bill_trade(book: &AiBook, r: &Record, s: i64) -> Trade {
    let mut out = Trade { amount: s * r.amount_paise, bills: i64::from(s > 0), ..Default::default() };
    for l in &r.lines {
        let p = line_profit(book, r.kind == "retail", l);
        if book.imitation {
            out.profit += s * (p.labour_paise + p.retail_paise);
        } else {
            out.sales += s * p.sale_fine;
            out.profit += s * (p.fine + p.retail_fine);
            out.labour += s * p.labour_paise;
        }
    }
    if book.imitation {
        out.sales = out.amount;
    }
    out
}

/// span is the trade of the days from..=to.
fn span(days: &BTreeMap<i32, Trade>, from: i32, to: i32) -> Trade {
    let mut out = Trade::default();
    if from <= to {
        days.range(from..=to).for_each(|(_, x)| out.add(x));
    }
    out
}

/// chart is the time asked for day by day, or month by month when it is long; days without a bill are there as nothing, so
/// a gap keeps its width.
fn chart(days: &BTreeMap<i32, Trade>, from: i32, to: i32) -> Vec<Value> {
    let first = days.keys().next().copied().unwrap_or(from).max(from);
    let mut out: Vec<(String, Trade)> = Vec::new();
    let monthly = to - first >= MOST_DAYS;
    for d in first..=to {
        let day = day_string(d);
        let key = if monthly { day[..7].to_string() } else { day };
        if out.last().is_none_or(|x| x.0 != key) {
            out.push((key, Trade::default()));
        }
        if let (Some(x), Some(last)) = (days.get(&d), out.last_mut()) {
            last.1.add(x);
        }
    }
    out.iter().map(|(at, x)| json!({ "at": at, "sales": x.sales, "profit": x.profit })).collect()
}

// ---------- what the models say, read from their own answers ----------

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Ahead {
    key: String,
    from: String,
    to: String,
    value: Option<f64>,
    low: Option<f64>,
    high: Option<f64>,
    last: Option<f64>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Series {
    ready: bool,
    horizons: Vec<Ahead>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Price {
    now: i64,
    horizons: Vec<Ahead>,
}

/// Forecast is the part of forecast.rs's report this page needs.
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Forecast {
    sales: HashMap<String, Series>,
    profit: HashMap<String, Series>,
    price: Option<Price>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Touch {
    touch_bps: i64,
    weight_mg: i64,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Vendor {
    id: String,
    name: String,
}

/// Need is a product of the reorder plan.
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Need {
    id: String,
    name: String,
    code: String,
    stock: i64,
    on_order: i64,
    next30: Option<f64>,
    sold30: Option<f64>,
    stockout_in: Option<f64>,
    order_by: String,
    qty: i64,
    plan_qty: i64,
    urgency: String,
    vendor: Option<Vendor>,
    purity: Vec<Touch>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Plan {
    items: Vec<Need>,
}

/// forecast_of is the company's forecast, the one kept for this half day or worked out now.
async fn forecast_of(a: &A, tid: &str, metal: &str, live: &Live) -> anyhow::Result<Forecast> {
    let kind = active_fc_cache_kind(&a.old.db, metal, live.book.imitation).await;
    let (raw, _) = a.old.redis.live_cached_raw(&kind, tid, metal, false, |_, _| async { Ok(compute_forecast(&a.old.db, &a.old.http, tid, &live.book).await) }).await?;
    Ok(serde_json::from_slice(&raw)?)
}

/// plan_of is what to buy and when: enough for 30 days, seven days for an order to arrive where no past order says
/// better, and stock that lasts 19 times in 20. The same plan, and the same kept answer, as Products → Low stock reads.
async fn plan_of(a: &A, tid: &str, metal: &str, live: &Live) -> anyhow::Result<Plan> {
    let unit = live.book.company.unit_for(metal);
    let opts = ReorderOpts { service: 95, z: 1.6449, cover: 30, def_lead: 7, every: false };
    let (raw, _) = a.old.redis.live_cached_raw("reo:95:30:7:false", tid, metal, false, |_, _| async { Ok(compute_reorder(&a.old.db, tid, &live.book, &unit, opts).await) }).await?;
    Ok(serde_json::from_slice(&raw)?)
}

/// learn keeps the server's own models learning. They save what they expect and check it against what came, and used to
/// run when their pages were opened; those pages are gone, so this page sets them off after its
/// reply, once each half day.
fn learn(a: &A, tid: &str, metal: &str, live: Arc<Live>) {
    if !a.old.redis.enabled {
        return;
    }
    let (a, tid, metal) = (a.clone(), tid.to_string(), metal.to_string());
    spawn("statistics learning", async move {
        let Ok(_seat) = take_seat(&a).await else { return };
        let unit = live.book.company.unit_for(&metal);
        let done = a.old.redis.live_cached_raw("ins", &tid, &metal, false, |_, _| async { Ok(compute_insights(&a.old.db, &tid, &live.book, &unit).await) }).await;
        if let Err(e) = done {
            tracing::warn!("statistics learning {tid} {metal}: {e:#}");
        }
    });
}

/// profit_ahead is the one profit expected for each time ahead (tomorrow, 15 days, 30 days, next month). The models count
/// the profit of listed products alone, the page also that of lines typed by hand; so that the two never disagree on the
/// page, what is expected is brought to the page's own last 30 days.
fn profit_ahead(fc: &Forecast, days: &BTreeMap<i32, Trade>, imit: bool, today: i32) -> Value {
    let Some(s) = fc.profit.get(if imit { "amount" } else { "fine" }).filter(|s| s.ready) else { return Value::Null };
    let shown = span(days, today - 30, today - 1).profit as f64;
    let known = s.horizons.iter().find(|h| h.key == "30d").and_then(|h| h.last).unwrap_or(0.0);
    let fit = if shown > 0.0 && known > 0.0 { (shown / known).clamp(0.5, 2.0) } else { 1.0 };
    let whole = |v: Option<f64>| (v.unwrap_or(0.0) * fit).round() as i64;
    let rows: Vec<Value> = ["day", "15d", "30d", "month"]
        .iter()
        .filter_map(|k| s.horizons.iter().find(|h| h.key == *k))
        .map(|h| {
            // As many days as are ahead, just gone: what to hold the figure against.
            let n = match (day_number(&h.from), day_number(&h.to)) {
                (Some(f), Some(t)) => (t - f + 1).max(1),
                _ => 1,
            };
            json!({ "key": h.key, "from": h.from, "to": h.to, "value": whole(h.value), "low": whole(h.low), "high": whole(h.high), "last": span(days, today - n, today - 1).profit, "days": n })
        })
        .collect();
    if rows.is_empty() { Value::Null } else { Value::Array(rows) }
}

/// weights are the products that should sell the most weight in the next 30 days. Each starts from its own demand; the whole
/// is brought to the shop's expected weight, which already reads MCX, and a product that sells differently when MCX falls or
/// rises leans that way when it is expected to.
fn weights(fc: &Forecast, plan: &Plan, dd: &DeepDive) -> Value {
    let ahead = |s: &[Ahead]| s.iter().find(|h| h.key == "30d").map(|h| (h.value.unwrap_or(0.0), h.last.unwrap_or(0.0)));
    let price = fc.price.as_ref().filter(|p| p.now > 0).and_then(|p| ahead(&p.horizons).filter(|x| x.0 > 0.0).map(|x| (p.now, x.0)));
    let change = price.map_or(0.0, |(now, then)| then / now as f64 - 1.0);
    let lean = |id: &str| {
        let Some(p) = dd.price.products.iter().find(|p| p.product_id == id) else { return 1.0 };
        let x = if change >= 0.02 { p.rising_x } else if change <= -0.02 { p.falling_x } else { 1.0 };
        if x > 0.0 { x.clamp(0.6, 1.6) } else { 1.0 }
    };
    let mut rows: Vec<(&Need, f64)> = plan.items.iter().map(|n| (n, n.next30.unwrap_or(0.0).max(0.0) * lean(&n.id))).filter(|x| x.1 >= 1.0).collect();
    let total: f64 = rows.iter().map(|x| x.1).sum();
    if let Some((next, last)) = fc.sales.get("weight").filter(|s| s.ready).and_then(|s| ahead(&s.horizons)) {
        // The listed products' share of the weight sold: what a line typed by hand sold is nobody's here.
        let sold: f64 = plan.items.iter().map(|n| n.sold30.unwrap_or(0.0)).sum();
        if next > 0.0 && last > 0.0 && sold > 0.0 && total > 0.0 {
            let fit = (next * (sold / last).min(1.0) / total).clamp(0.6, 1.6);
            rows.iter_mut().for_each(|x| x.1 *= fit);
        }
    }
    rows.sort_by(|x, y| y.1.total_cmp(&x.1));
    json!({
        "price": price.map(|(now, then)| json!({ "nowPaise": now, "thenPaise": then.round() as i64, "changePct": (change * 1000.0).round() / 10.0 })),
        "nextMg": rows.iter().map(|x| x.1).sum::<f64>().round() as i64,
        "rows": rows.iter().take(MOST_WEIGHTS).map(|(n, v)| json!({ "id": n.id, "name": n.name, "code": n.code, "nextMg": v.round() as i64, "lastMg": n.sold30.unwrap_or(0.0).round() as i64, "stockMg": n.stock })).collect::<Vec<_>>(),
    })
}

/// refills are the products to buy: at once, soon, or within the next 30 days, the most pressing first.
fn refills(plan: &Plan) -> Vec<Value> {
    plan.items
        .iter()
        .filter(|n| matches!(n.urgency.as_str(), "now" | "soon" | "planned"))
        .take(MOST_REFILLS)
        .map(|n| {
            json!({
                "id": n.id, "name": n.name, "code": n.code, "when": n.urgency, "stockMg": n.stock, "onOrderMg": n.on_order,
                "lastsDays": n.stockout_in.map(|d| d.max(0.0).floor() as i64), "orderBy": n.order_by, "buyMg": if n.qty > 0 { n.qty } else { n.plan_qty },
                "vendor": n.vendor.as_ref().filter(|v| !v.id.is_empty()).map(|v| json!({ "id": v.id, "name": v.name })),
                "touches": n.purity.iter().filter(|t| t.weight_mg > 0).map(|t| json!({ "touchBps": t.touch_bps, "weightMg": t.weight_mg })).collect::<Vec<_>>(),
            })
        })
        .collect()
}

/// read_book is the metal asked for, the company's books in it, and what both requests refuse a role for.
async fn read_book(a: &A, c: &Ctx) -> Result<(String, bool, Arc<Live>), axum::response::Response> {
    require_read(c, "invoices")?;
    require_read(c, "products")?;
    let (metal, imit) = metal_of(a, c).await?;
    let live = live_book(&a.old, c.tenant(), &metal, imit).await.map_err(|e| failed(c, &metal, &e))?;
    Ok((metal, imit, live))
}

fn failed(c: &Ctx, metal: &str, e: &anyhow::Error) -> axum::response::Response {
    tracing::error!("statistics {} {metal}: {e:#}", c.tenant());
    fail(500, "The statistics could not be worked out; try again shortly")
}

/// counted hands over each bill that counts up to today, with its day and what it came to. A company's own role may read
/// statistics without retail bills: it gets none of them here.
fn counted(book: &AiBook, retail: bool) -> impl Iterator<Item = (i32, &Record, Trade)> {
    book.bills.iter().filter_map(move |r| {
        let s = sale_sign(r) as i64;
        let day = r.date_day.filter(|d| *d <= book.today)?;
        (s != 0 && (retail || r.kind != "retail")).then(|| (day, &**r, bill_trade(book, r, s)))
    })
}

/// get_plain: GET /api/ai/plain?metal=&from=&to= is what the business earned and who bought. from and to (YYYY-MM-DD) are
/// the time its chart and customers cover, this month when left out.
pub async fn get_plain(a: A, c: Ctx) -> Res {
    let (metal, imit, live) = read_book(&a, &c).await?;
    let book = &live.book;
    let today = book.today;
    let month = day_number(&format!("{}-01", &day_string(today)[..7])).unwrap_or(today);
    let from = day_number(c.query("from")).unwrap_or(month).clamp(today - 3660, today);
    let to = day_number(c.query("to")).unwrap_or(today).clamp(from, today);
    let role = &c.actor().role;
    let see_names = can_read(role, "customers");

    let mut days: BTreeMap<i32, Trade> = BTreeMap::new();
    let mut buyers: HashMap<String, (String, Trade)> = HashMap::new();
    for (day, r, x) in counted(book, can_read(role, "retail")) {
        days.entry(day).or_default().add(&x);
        if see_names && (from..=to).contains(&day) {
            // A bill to nobody named is no customer's.
            let (key, name, _) = book.party_identity(r);
            if !key.is_empty() && !name.is_empty() {
                buyers.entry(key).or_insert_with(|| (name, Trade::default())).1.add(&x);
            }
        }
    }

    // Each time one press away comes with the profit of as many days before it, to hold it against; none when the books do
    // not reach back that far.
    let first = days.keys().next().copied().unwrap_or(today);
    let frame = |key: &str, from: i32, to: i32| {
        let mut v = span(&days, from, to).json();
        let n = to - from + 1;
        v["key"] = json!(key);
        v["from"] = json!(day_string(from));
        v["to"] = json!(day_string(to));
        v["before"] = if first <= from - n { json!(span(&days, from - n, from - 1).profit) } else { Value::Null };
        v
    };
    let year = {
        let t = day_string(today);
        let (y, m): (i32, i32) = (t[..4].parse().unwrap_or(0), t[5..7].parse().unwrap_or(1));
        day_number(&format!("{}-04-01", if m >= 4 { y } else { y - 1 })).unwrap_or(today - 365)
    };

    let mut top: Vec<(String, (String, Trade))> = buyers.into_iter().filter(|(_, (_, x))| x.sales > 0).collect();
    top.sort_by(|(k, (_, x)), (l, (_, y))| y.sales.cmp(&x.sales).then_with(|| k.cmp(l)));
    let customers: Vec<Value> = top
        .iter()
        .take(TOP_CUSTOMERS)
        .map(|(key, (name, x))| {
            let mut v = x.json();
            v["key"] = json!(key);
            v["name"] = json!(name);
            v["id"] = json!(key.strip_prefix("c:").unwrap_or_default());
            v
        })
        .collect();

    let out = json!({
        "metal": metal, "imitation": imit, "today": day_string(today),
        "frames": [frame("today", today, today), frame("week", today - 6, today), frame("month", month, today), frame("year", year, today)],
        "period": frame("period", from, to),
        "chart": chart(&days, from, to),
        "customers": if see_names { json!(customers) } else { Value::Null },
    });
    learn(&a, c.tenant(), &metal, live.clone());
    ok(200, "Statistics", &out)
}

/// get_ahead: GET /api/ai/plain/ahead?metal= is what to expect and what to do about it: the one profit expected, what is
/// trending, what to refill and the weight each product should sell. A model with too few bills yet leaves its part out.
pub async fn get_ahead(a: A, c: Ctx) -> Res {
    let (metal, imit, live) = read_book(&a, &c).await?;
    let (book, tid) = (&live.book, c.tenant());
    let (dd, fc, plan) = tokio::join!(dive(&a, tid, &metal, imit), forecast_of(&a, tid, &metal, &live), plan_of(&a, tid, &metal, &live));
    let dd = dd.map_err(|e| failed(&c, &metal, &e))?;
    let fc = fc.map_err(|e| failed(&c, &metal, &e))?;
    let plan = plan.map_err(|e| failed(&c, &metal, &e))?;

    // Retail bills are part of what the models learned from, so a role that may not see them gets no profit ahead.
    let ahead = if can_read(&c.actor().role, "retail") {
        let mut days: BTreeMap<i32, Trade> = BTreeMap::new();
        counted(book, true).filter(|x| x.0 >= book.today - 31).for_each(|(day, _, x)| days.entry(day).or_default().add(&x));
        profit_ahead(&fc, &days, imit, book.today)
    } else {
        Value::Null
    };

    // Trending products are found as trending categories are: each product is a category of its own.
    let ids: HashMap<String, String> = book.products.iter().map(|p| (p.id.clone(), p.id.clone())).collect();
    let products: Vec<Value> = trending(book, imit, &ids)
        .iter()
        .filter_map(|t| {
            let p = &book.products[*book.by_product.get(&t.category)?];
            Some(json!({ "id": p.id, "name": p.name, "code": p.code, "times": t.ratio, "sold": t.last_mg, "bills": t.bills }))
        })
        .collect();
    let categories: Vec<Value> = dd.trending.iter().map(|t| json!({ "name": t.category, "times": t.ratio, "sold": t.last_mg, "bills": t.bills })).collect();

    ok(200, "What to expect", &json!({
        "ahead": ahead,
        "trending": { "products": products, "categories": categories },
        "refill": refills(&plan),
        "weights": weights(&fc, &plan, &dd),
    }))
}
