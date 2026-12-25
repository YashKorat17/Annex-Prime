//! Statistics → Layers (v1.85): what the statistics know of a company, built up in three layers. Each layer has a database
//! of its own and is made from the ones below it.
//!
//!   1. Data (statistics_data): what is gathered. A company's own figures (payment days, repeat customers, profit by time
//!      frame, stock running out…) and the market's (prices of every minute, trading days, news).      data.rs, moves.rs
//!   2. Relations (statistics_relations): how that hangs together, which is data of its own. What a customer buys against
//!      what everybody does, what a refill brings, how buying and prices go with each other, what news is worth. relate.rs
//!   3. Predictions (statistics_predictions): what comes next (profit, price, customers), and how wrong the predictions
//!      before were, which corrects the next ones.                                                             predict.rs
//!
//! A method is one entry in its layer's list of METHODS: its id, its words, what it is built from, and the function that
//! works it out. To add one, write the function and its entry; its collection and index, the daily round, its card on the
//! page and its place in the order follow from the entry. A method reads the rows of the methods below it (Cx::rows and
//! Cx::row), so every way of gathering added to a layer is there for all the layers above.
//!
//!   <method id>   one collection a method, in its layer's database, and one document a company and metal: _id
//!                 "<tid>:Gold", tid, c (metal), n (how many rows it found), rows (the first 500: k, the key, as a
//!                 customer's "c:<id>", a product's ID or a month, and the row's cells by the keys of the method's
//!                 columns), facts, chart, note (what is missing yet), h (a hash of it all, so it is written only when it
//!                 changed), at. Customers and products are named by ID alone: the reply takes their names from the books.
//!   predictions   (predictions) see predict.rs.
//!   stock_moves   (data) see moves.rs.
//!
//! A company's layers are worked out when they are opened, at most once a minute and only after something changed, and once
//! a day (after 6 in the morning, IST) for every company that billed in the last 60 days. Methods marked shared are about
//! the market: the same for every company, kept without one, by design.

pub mod news;

mod data;
mod moves;
mod predict;
mod relate;

use std::collections::{BTreeMap, HashMap};
use std::hash::Hasher;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use bson::{doc, Bson, Document};
use dashmap::DashMap;
use rustc_hash::{FxHashMap, FxHasher};
use serde_json::{json, Map, Value};
use tokio::sync::Mutex;

use super::board::{line_profit, live_book, Live};
use super::book::{ist_day_of_millis, sale_sign, today_number, AiBook};
use super::deepdive::{bucket_of, mcx_closes, metal_of, week_move};
use super::guard::{can_read, require_read, server_only};
use super::settle::Payer;
use super::util::now;
use super::web::{fail, ok, Ctx, Res};
use super::A;
use crate::commodities::mcx::mcx_symbol_for_metal;
use crate::db::{Database, FindOpts, IndexModel, WriteModel};

pub use predict::market_daily;

// ---------- a method and what it makes ----------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Layer {
    Data,
    Relations,
    Predictions,
}

impl Layer {
    fn id(self) -> &'static str {
        match self {
            Layer::Data => "data",
            Layer::Relations => "relations",
            Layer::Predictions => "predictions",
        }
    }
    fn database(self, a: &A) -> &Database {
        match self {
            Layer::Data => &a.pop,
            Layer::Relations => &a.rel,
            Layer::Predictions => &a.pred,
        }
    }
}

/// How a method is worked out: from a company's books, or, for one about the market, read from what every company shares
/// (shared_sheet).
#[derive(Clone, Copy)]
enum How {
    Own(fn(&Cx) -> Sheet),
    Shared,
}

/// Method is one way of gathering, relating or predicting.
struct Method {
    /// also its collection's name, so it is no other's in any database (a backup tells collections apart by name)
    id: &'static str,
    layer: Layer,
    name: &'static str,
    about: &'static str,
    /// the methods it is built from
    needs: &'static [&'static str],
    /// what a role must be able to see besides invoices and products
    reads: &'static [&'static str],
    /// only for gold and silver, which have an MCX price
    priced: bool,
    how: How,
}

/// methods are all of them, in the order they are worked out: a method comes after the ones it needs.
fn methods() -> impl Iterator<Item = &'static Method> {
    data::METHODS.iter().chain(relate::METHODS).chain(predict::METHODS)
}

/// Col is a column of a sheet. kind says how its cells are written: text (the app's own words), note (a sentence of them), name (words people or
/// papers gave, never put into another language), status, customer, product, link, count, decimal (an average), days,
/// date, month, time (minutes after midnight), when (a moment), weight and fine (milligrams), money (paise), percent
/// (basis points), move (basis points either way), score (percent either way), chance (basis points), ratio (times),
/// price. A column of a view shows only while that view is chosen.
#[derive(Clone)]
struct Col {
    key: &'static str,
    label: &'static str,
    kind: &'static str,
    view: &'static str,
}

fn col(key: &'static str, label: &'static str, kind: &'static str) -> Col {
    Col { key, label, kind, view: "" }
}

/// Fact is one figure of a sheet's head, shown as a tile. {0} and {1} in its note stand for more, figures the page writes
/// as it writes the others (in grams or kilograms, as the company weighs).
#[derive(Clone)]
struct Fact {
    label: String,
    value: Bson,
    kind: &'static str,
    note: String,
    more: Vec<(Bson, &'static str)>,
}

fn fact(label: &str, value: impl Into<Bson>, kind: &'static str, note: impl Into<String>) -> Fact {
    Fact { label: label.into(), value: value.into(), kind, note: note.into(), more: Vec::new() }
}

impl Fact {
    fn with(mut self, value: impl Into<Bson>, kind: &'static str) -> Fact {
        self.more.push((value.into(), kind));
        self
    }
}

/// counted is a number with its word: "1 bill", "5 bills".
fn counted(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

#[derive(Clone, Default)]
struct Series {
    name: String,
    values: Vec<Option<f64>>,
    dashed: bool,
    bars: bool,
}

/// Chart is a sheet's picture: what each point is (a day, a month, a time) and one or two lines or rows of bars.
#[derive(Clone, Default)]
struct Chart {
    title: String,
    xs: Vec<String>,
    /// what the xs are: date, month, time (minutes after midnight) or text
    x: &'static str,
    /// how its values are written, as a column's kind
    kind: &'static str,
    series: Vec<Series>,
    band: Option<(Vec<Option<f64>>, Vec<Option<f64>>)>,
    /// whether the axis begins at nothing (amounts) or near the values (prices)
    zero: bool,
}

/// Sheet is what a method makes.
#[derive(Clone, Default)]
struct Sheet {
    cols: Vec<Col>,
    rows: Vec<(String, Document)>,
    facts: Vec<Fact>,
    chart: Option<Chart>,
    /// the views its columns can be seen in, the first one first: fine or money, weight or how often right
    views: Vec<(&'static str, &'static str)>,
    /// what is missing, while there is not enough to say anything yet
    note: String,
    /// how a prediction did on the past
    tests: Vec<Test>,
    by_key: FxHashMap<String, usize>,
}

/// Test is how a way of predicting did when it was tried on days that have passed, each predicted from what was known
/// before it: how often it was tried, its usual error, and that of a plain guess (shares of what came).
#[derive(Clone, Copy)]
struct Test {
    /// how many days ahead
    days: i64,
    n: usize,
    err: f64,
    plain: f64,
}

/// MOST_ROWS is how many rows of a sheet are kept and shown; the layers above still read them all.
const MOST_ROWS: usize = 500;

impl Sheet {
    fn new(cols: Vec<Col>) -> Sheet {
        Sheet { cols, ..Default::default() }
    }
    fn row(&mut self, key: impl Into<String>, cells: Document) {
        self.rows.push((key.into(), cells));
    }
    /// not_yet is a sheet that says what it still needs.
    fn not_yet(mut self, note: impl Into<String>) -> Sheet {
        self.note = note.into();
        self
    }
    fn ready(&self) -> bool {
        !self.rows.is_empty()
    }
    /// sort_by puts the rows in order of a cell, the highest first.
    fn sort_by(&mut self, key: &str) {
        self.rows.sort_by(|a, b| num(&b.1, key).total_cmp(&num(&a.1, key)));
    }
}

// ---------- what the methods work from ----------

/// NONE marks a line without a product of the books, a product without a category, or a buyer nobody named.
const NONE: usize = usize::MAX;

/// Item is a bill's line as the layers count it: every figure below zero on a return.
struct Item {
    /// its place in the book's products, or NONE
    product: usize,
    /// its category's place in Cx::cats, or NONE
    cat: usize,
    touch: i64,
    /// the touch of the stock it was taken from
    lot: i64,
    /// what the metal is counted by: fine for gold and silver, money for an imitation metal
    main: i64,
    paise: i64,
    fine_profit: i64,
    paise_profit: i64,
}

/// Bill is a sale or a return, of an invoice or a retail bill, figured as the Statistics page does (board.rs).
struct Bill {
    day: i32,
    /// its buyer's place in Cx::parties, or NONE
    party: usize,
    sale: bool,
    main: i64,
    paise: i64,
    fine: i64,
    /// the fine the wholesale lines sold and cost, whose difference is their profit
    sale_fine: i64,
    cost_fine: i64,
    fine_profit: i64,
    paise_profit: i64,
    /// the minute of its day it was written in, when it was written on its own date
    minute: Option<i32>,
    items: Vec<Item>,
}

/// Party is a buyer: a customer of the books, or a retail buyer known by phone or name.
struct Party {
    key: String,
    name: String,
    href: String,
    /// the days it bought on, in order
    days: Vec<i32>,
}

/// Cx is everything a method may read: one company's books in one metal, digested once for all of them.
struct Cx {
    live: Arc<Live>,
    imit: bool,
    /// MCX's name of the metal, blank for one it does not trade
    sym: &'static str,
    today: i32,
    bills: Vec<Bill>,
    parties: Vec<Party>,
    /// each product's category as a place in cats (by the product's place in the book)
    cat_of: Vec<usize>,
    cats: Vec<String>,
    /// MCX's daily closes of the metal, by day; none for an imitation metal
    closes: BTreeMap<i32, i64>,
    /// how the stock moved, in order; each shelf's running out and refills made of it, and what was sold off each
    moves: Vec<moves::Move>,
    shelves: Vec<moves::Shelf>,
    sold: Vec<Vec<moves::Sale>>,
    /// each customer's payment record, by customer ID
    payers: HashMap<String, Payer>,
    /// how the predictions made before came out, by "method:horizon"
    errors: Arc<HashMap<String, predict::ErrorStat>>,
    price: Option<Arc<predict::Outlook>>,
    made: FxHashMap<&'static str, Arc<Sheet>>,
}

impl Cx {
    fn book(&self) -> &AiBook {
        &self.live.book
    }

    /// rows are every row a method below made.
    fn rows(&self, method: &str) -> &[(String, Document)] {
        self.made.get(method).map(|s| s.rows.as_slice()).unwrap_or(&[])
    }

    /// tests are how a method below did on the past it was tried on.
    fn tests(&self, method: &str) -> &[Test] {
        self.made.get(method).map(|s| s.tests.as_slice()).unwrap_or(&[])
    }

    /// row is one row of a method below, by its key.
    fn row(&self, method: &str, key: &str) -> Option<&Document> {
        let s = self.made.get(method)?;
        s.by_key.get(key).map(|&i| &s.rows[i].1)
    }

    /// make works out the company's own methods that are asked for, in their order, each after the ones it needs.
    fn make(&mut self, which: fn(&Method) -> bool) {
        for m in methods().filter(|m| which(m) && (!self.sym.is_empty() || !m.priced)) {
            let How::Own(run) = m.how else { continue };
            let mut s = run(self);
            s.by_key = s.rows.iter().enumerate().map(|(i, r)| (r.0.clone(), i)).collect();
            self.made.insert(m.id, Arc::new(s));
        }
    }

    /// first_day is the day of the first bill.
    fn first_day(&self) -> i32 {
        self.bills.first().map_or(self.today, |b| b.day)
    }

    /// daily is what was sold each day (sales less returns), in what the metal is counted by.
    fn daily(&self) -> BTreeMap<i32, f64> {
        let mut out = BTreeMap::new();
        for b in &self.bills {
            *out.entry(b.day).or_insert(0.0) += b.main as f64;
        }
        out
    }

    /// profit_of is a bill's whole profit in what the metal is counted by.
    fn profit_of(&self, b: &Bill) -> i64 {
        if self.imit { b.paise_profit } else { b.fine_profit }
    }

    /// bucket is how MCX had moved over the week before a day: fell, held or rose.
    fn bucket(&self, day: i32) -> Option<&'static str> {
        week_move(&self.closes, day).map(bucket_of)
    }

    /// main_kind is how an amount the metal is counted by is written.
    fn main_kind(&self) -> &'static str {
        if self.imit { "money" } else { "fine" }
    }

    fn new(live: Arc<Live>, imit: bool, sym: &'static str, cats: &HashMap<String, String>) -> Cx {
        let book = &live.book;
        let mut names: Vec<String> = Vec::new();
        let mut at: HashMap<String, usize> = HashMap::new();
        let cat_of: Vec<usize> = book
            .products
            .iter()
            .map(|p| match cats.get(&p.id).filter(|c| !c.is_empty()) {
                Some(c) => *at.entry(c.to_lowercase()).or_insert_with(|| {
                    names.push(c.clone());
                    names.len() - 1
                }),
                None => NONE,
            })
            .collect();
        let mut parties: Vec<Party> = Vec::new();
        let mut place: FxHashMap<String, usize> = FxHashMap::default();
        let mut bills: Vec<Bill> = Vec::with_capacity(book.bills.len());
        for r in &book.bills {
            let (Some(day), s) = (r.date_day, sale_sign(r) as i64) else { continue };
            if s == 0 {
                continue;
            }
            let key = book.party_key(r);
            let party = if key.is_empty() {
                NONE
            } else {
                *place.entry(key).or_insert_with_key(|k| {
                    let (_, name, _) = book.party_identity(r);
                    let href = k.strip_prefix("c:").map(|id| format!("/customers/{id}")).unwrap_or_default();
                    parties.push(Party { key: k.clone(), name, href, days: Vec::new() });
                    parties.len() - 1
                })
            };
            let retail = r.kind == "retail";
            // Written on its own date, a bill's time of day is when it was saved.
            let minute = r.created_at.map(|t| t.timestamp_millis()).filter(|ms| ist_day_of_millis(*ms) == day).map(|ms| ((ms / 1000 + 19_800).rem_euclid(86_400) / 60) as i32);
            let mut b = Bill { day, party, sale: s > 0, main: 0, paise: s * r.amount_paise, fine: 0, sale_fine: 0, cost_fine: 0, fine_profit: 0, paise_profit: 0, minute, items: Vec::with_capacity(r.lines.len()) };
            for l in &r.lines {
                let p = line_profit(book, retail, l);
                let product = book.by_product.get(&l.product_id).copied().unwrap_or(NONE);
                let fine = if imit { 0 } else { l.fine_mg_eff() };
                let (fine_profit, paise_profit) = (s * (p.fine + p.retail_fine), s * (p.labour_paise + p.retail_paise));
                b.fine += s * fine;
                if !p.retail {
                    b.sale_fine += s * p.sale_fine;
                    b.cost_fine += s * p.cost_fine;
                }
                b.fine_profit += fine_profit;
                b.paise_profit += paise_profit;
                b.items.push(Item { product, cat: cat_of.get(product).copied().unwrap_or(NONE), touch: l.touch_bps, lot: l.stock_touch(), main: s * if imit { p.amount_paise } else { fine }, paise: s * p.amount_paise, fine_profit, paise_profit });
            }
            b.main = if imit { b.paise } else { b.fine };
            if party != NONE && s > 0 {
                parties[party].days.push(day);
            }
            bills.push(b);
        }
        for p in &mut parties {
            p.days.sort_unstable();
            p.days.dedup();
        }
        bills.sort_by_key(|b| b.day);
        Cx { today: today_number(), imit, sym, bills, parties, cat_of, cats: names, closes: BTreeMap::new(), moves: Vec::new(), shelves: Vec::new(), sold: Vec::new(), payers: HashMap::new(), errors: Default::default(), price: None, made: FxHashMap::default(), live }
    }
}

// ---------- small sums every method uses ----------

/// FRAMES are the time frames figures are given in: the end of their cells' keys, and how many days (0: from the start).
const FRAMES: [(&str, i32); 5] = [("7", 7), ("30", 30), ("90", 90), ("365", 365), ("all", 0)];

/// in_frames calls back with each frame a day falls in.
fn in_frames(today: i32, day: i32, mut f: impl FnMut(usize)) {
    for (i, (_, n)) in FRAMES.iter().enumerate() {
        if *n == 0 || day > today - n {
            f(i);
        }
    }
}

/// frame_cols are a figure's columns, one a time frame, in fine and in money: the two views of a sheet of gold or silver;
/// an imitation metal has money alone.
fn frame_cols(imit: bool) -> Vec<Col> {
    let fine = [("f7", "7 days"), ("f30", "30 days"), ("f90", "90 days"), ("f365", "1 year"), ("fall", "All time")];
    let money = [("m7", "7 days"), ("m30", "30 days"), ("m90", "90 days"), ("m365", "1 year"), ("mall", "All time")];
    let mut out: Vec<Col> = Vec::new();
    if !imit {
        out.extend(fine.map(|(key, label)| Col { key, label, kind: "fine", view: "fine" }));
    }
    out.extend(money.map(|(key, label)| Col { key, label, kind: "money", view: if imit { "" } else { "money" } }));
    out
}

fn frame_views(imit: bool) -> Vec<(&'static str, &'static str)> {
    if imit { Vec::new() } else { vec![("fine", "Fine"), ("money", "Money")] }
}

/// put_frames writes a figure's frames into a row: fine under f…, money under m….
fn put_frames(d: &mut Document, fine: &[i64; 5], money: &[i64; 5], imit: bool) {
    for (i, (k, _)) in FRAMES.iter().enumerate() {
        if !imit {
            d.insert(format!("f{k}"), fine[i]);
        }
        d.insert(format!("m{k}"), money[i]);
    }
}

/// r2 keeps two decimals: ratios are read by eye.
fn r2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// bps is a share (0 to 1, or a move either way) in basis points.
fn bps(x: f64) -> i64 {
    (x * 10_000.0).round() as i64
}

/// share is a part of a whole in basis points, 0 of nothing.
fn share(part: f64, whole: f64) -> i64 {
    if whole > 0.0 { bps(part / whole) } else { 0 }
}

fn median(mut v: Vec<f64>) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 }
}

/// num is a row's cell as a number, 0 without one.
fn num(d: &Document, k: &str) -> f64 {
    match d.get(k) {
        Some(Bson::Double(x)) => *x,
        Some(Bson::Int64(x)) => *x as f64,
        Some(Bson::Int32(x)) => f64::from(*x),
        _ => 0.0,
    }
}

// ---------- working a company's layers out ----------

/// Run is one company's layers in one metal as they were last worked out.
struct Run {
    /// the books' version they were made from, and the day
    ver: String,
    today: i32,
    at: Instant,
    made_at: String,
    sheets: Vec<(&'static Method, Arc<Sheet>)>,
    /// each customer's and product's name and page, for the reply alone
    parties: HashMap<String, (String, String)>,
    products: HashMap<String, String>,
}

type Slot = Arc<Mutex<Option<Arc<Run>>>>;

/// RUNS are the layers in RAM by (company, metal), at most KEEP_RUNS of them; ram.rs lets go of a company nobody uses.
static RUNS: LazyLock<DashMap<(String, String), Slot>> = LazyLock::new(DashMap::new);
const KEEP_RUNS: usize = 64;
/// AGAIN is how long an answer stands though the books changed: a busy counter saves a bill every few seconds.
const AGAIN: Duration = Duration::from_secs(60);
/// STANDS is how long it stands when nothing changed: the market moves on by itself.
const STANDS: Duration = Duration::from_secs(1800);

/// forget lets go of a company's layers, or with no company of all of them.
pub fn forget(tid: &str) {
    RUNS.retain(|k, _| !tid.is_empty() && k.0 != tid);
    moves::forget(tid);
    predict::forget(tid);
}

/// current is a company's layers as of its books now: from RAM, or worked out (once, however many ask) and stored.
async fn current(a: &A, tid: &str, metal: &str, imit: bool) -> anyhow::Result<Arc<Run>> {
    let key = (tid.to_string(), metal.to_string());
    if !RUNS.contains_key(&key) && RUNS.len() >= KEEP_RUNS {
        let oldest = RUNS.iter().filter_map(|e| e.value().try_lock().ok().map(|s| (s.as_ref().map(|r| r.at), e.key().clone()))).min_by_key(|x| x.0).map(|x| x.1);
        if let Some(old) = oldest {
            RUNS.remove(&old);
        }
    }
    let slot = RUNS.entry(key).or_default().value().clone();
    let mut held = slot.lock().await;
    let live = live_book(&a.old, tid, metal, imit).await?;
    // Without Redis there is no version to compare (blank), so nothing says that nothing changed.
    let same = |r: &Run| r.ver == live.ver && !r.ver.is_empty();
    if let Some(r) = held.as_ref().filter(|r| r.today == today_number() && r.at.elapsed() < if same(r) { STANDS } else { AGAIN }) {
        return Ok(r.clone());
    }
    let run = work_out(a, tid, metal, imit, live).await?;
    *held = Some(run.clone());
    Ok(run)
}

/// daily works a company's layers out for the day, judges the predictions whose day has passed and makes today's; a
/// company that has not billed for 60 days is left. deepdive.rs calls it for every company, once a day.
pub async fn daily(a: &A, tid: &str, metal: &str, imit: bool) -> anyhow::Result<()> {
    let live = live_book(&a.old, tid, metal, imit).await?;
    let since = today_number() - 60;
    if live.book.bills.iter().any(|r| r.date_day.is_some_and(|d| d >= since)) {
        work_out(a, tid, metal, imit, live).await?;
    }
    Ok(())
}

/// work_out gathers what the methods read, runs them in order, and stores what they made.
async fn work_out(a: &A, tid: &str, metal: &str, imit: bool, live: Arc<Live>) -> anyhow::Result<Arc<Run>> {
    let sym = if imit { "" } else { mcx_symbol_for_metal(metal) };
    let priced = !sym.is_empty();
    // Each product's category, its spacing tidied.
    let cats: HashMap<String, String> = super::pages::list(&a.old, tid, "products")
        .await
        .map(|rows| rows.iter().map(|d| (d.get_str("_id").unwrap_or_default().to_string(), d.get_str("cat").unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" "))).collect())
        .unwrap_or_default();
    let payers = super::pages::payers(&a.old, tid, metal).await.unwrap_or_default();
    let stock = moves::current(a, tid, metal).await.unwrap_or_else(|e| {
        tracing::warn!("layers: stock moves of {tid}: {e}");
        Vec::new()
    });
    let closes = if priced { mcx_closes(a, sym, today_number() - 800).await } else { BTreeMap::new() };
    let price = if priced { Some(predict::outlook(a, sym).await) } else { None };
    let ver = live.ver.clone();
    let mut cx = tokio::task::spawn_blocking(move || Cx::new(live, imit, sym, &cats)).await?;
    (cx.closes, cx.price, cx.moves, cx.payers) = (closes, price, stock, payers);
    // How the predictions before came out corrects the ones made now.
    cx.errors = predict::judge(a, tid, metal, &cx).await.unwrap_or_else(|e| {
        tracing::warn!("layers: judging the predictions of {tid}: {e}");
        Default::default()
    });
    let mut cx = tokio::task::spawn_blocking(move || {
        cx.shelves = moves::shelves(&cx);
        cx.sold = moves::sales(&cx);
        cx.make(|m| m.id != predict::ERRORS);
        cx
    })
    .await?;
    // What is predicted now is written down before the errors are worked out, so that they count it too.
    match predict::remember(a, tid, metal, &cx).await {
        Ok(Some(e)) => cx.errors = e,
        Ok(None) => {}
        Err(e) => tracing::warn!("layers: keeping the predictions of {tid}: {e}"),
    }
    cx.make(|m| m.id == predict::ERRORS);
    let sheets = methods().filter_map(|m| cx.made.get(m.id).map(|s| (m, s.clone()))).collect();
    let run = Arc::new(Run {
        ver,
        today: cx.today,
        at: Instant::now(),
        made_at: now().chrono().to_rfc3339(),
        parties: cx.book().customers.iter().map(|(id, c)| (format!("c:{id}"), (c.name.clone(), format!("/customers/{id}")))).chain(cx.parties.iter().map(|p| (p.key.clone(), (p.name.clone(), p.href.clone())))).collect(),
        products: cx.book().products.iter().map(|p| (p.id.clone(), p.name.clone())).collect(),
        sheets,
    });
    for (m, s) in &run.sheets {
        if let Err(e) = keep(a, tid, metal, m, s).await {
            tracing::warn!("layers: storing {} of {tid}: {e}", m.id);
        }
    }
    Ok(run)
}

/// keep stores a method's sheet, one document a company and metal, and nothing at all when it says what it said before.
async fn keep(a: &A, tid: &str, metal: &str, m: &Method, s: &Sheet) -> anyhow::Result<()> {
    let col = m.layer.database(a).collection(m.id);
    let rows: Vec<Bson> = s
        .rows
        .iter()
        .take(MOST_ROWS)
        .map(|(k, d)| {
            let mut row = doc! {"k": k};
            row.extend(d.clone());
            Bson::Document(row)
        })
        .collect();
    let facts: Vec<Bson> = s
        .facts
        .iter()
        .map(|f| {
            let mut d = doc! {"label": &f.label, "value": f.value.clone(), "kind": f.kind, "note": &f.note};
            if !f.more.is_empty() {
                d.insert("more", f.more.iter().map(|x| x.0.clone()).collect::<Vec<Bson>>());
            }
            Bson::Document(d)
        })
        .collect();
    let mut set = doc! {"tid": tid, "c": metal, "n": s.rows.len() as i64, "rows": rows, "facts": facts};
    if !s.note.is_empty() {
        set.insert("note", &s.note);
    }
    if let Some(c) = &s.chart {
        let list = |v: &[Option<f64>]| v.iter().map(|x| x.map_or(Bson::Null, Bson::Double)).collect::<Vec<Bson>>();
        let series: Vec<Bson> = c.series.iter().map(|x| Bson::Document(doc! {"name": &x.name, "values": list(&x.values)})).collect();
        set.insert("chart", doc! {"title": &c.title, "xs": c.xs.clone(), "series": series});
    }
    let mut hash = FxHasher::default();
    hash.write(&bson::serialize_to_vec(&set)?);
    let hash = hash.finish() as i64;
    let id = doc! {"_id": format!("{tid}:{metal}")};
    let held = col.find_one(id.clone(), FindOpts::new().projection(doc! {"h": 1})).await?;
    if held.is_some_and(|d| d.get_i64("h").ok() == Some(hash)) {
        return Ok(());
    }
    set.insert("h", hash);
    set.insert("at", now().bson());
    col.replace_one(id, set, true).await?;
    Ok(())
}

/// ensure_indexes gives every method's collection the index its rows are found by, and the predictions and stock moves
/// theirs.
pub async fn ensure_indexes(a: &A) {
    let mut all: Vec<(&Database, &str, IndexModel)> = methods()
        .filter(|m| matches!(m.how, How::Own(_)))
        .map(|m| (m.layer.database(a), m.id, IndexModel::new(doc! {"tid": 1, "c": 1})))
        .collect();
    all.push((&a.pop, "stock_moves", IndexModel::new(doc! {"tid": 1, "at": 1})));
    // What waits to be judged, and how the ones judged came out; the market's own have no company (tid).
    all.push((&a.pred, "predictions", IndexModel::new(doc! {"tid": 1, "c": 1, "st": 1, "due": 1})));
    all.push((&a.pred, "predictions", IndexModel::new(doc! {"exp": 1}).ttl(0)));
    for (db, name, model) in all {
        if let Err(e) = db.collection(name).indexes().create_one(model).await {
            tracing::warn!("layers: index of {name}: {e}");
        }
    }
}

// ---------- the market's own ----------

/// SHARED are the market's sheets in RAM by (method, metal), with when each was made: the same answer for every company.
type SharedSheets = DashMap<(&'static str, String), (Instant, Arc<Sheet>)>;
static SHARED: LazyLock<SharedSheets> = LazyLock::new(DashMap::new);

/// shared_sheet reads one of the market's methods: its data is kept by those who gather it. An answer stands for a minute
/// (the prices are of every minute), the others for five.
async fn shared_sheet(a: &A, id: &'static str, metal: &str, imit: bool) -> Arc<Sheet> {
    let sym = if imit { "" } else { mcx_symbol_for_metal(metal) };
    let key = (id, sym.to_string());
    let life = Duration::from_secs(if id == "prices" { 60 } else { 300 });
    if let Some(s) = SHARED.get(&key).filter(|s| s.0.elapsed() < life).map(|s| s.1.clone()) {
        return s;
    }
    let s = Arc::new(match id {
        "prices" => data::prices(a, sym).await,
        "market_days" => data::market_days(),
        "news" => data::news(a, sym).await,
        "news_price" => relate::news_price(a, sym).await,
        "price_forecast" => predict::price_sheet(a, sym).await,
        _ => Sheet::default(),
    });
    SHARED.insert(key, (Instant::now(), s.clone()));
    s
}

// ---------- the page ----------

/// may says whether the person may see a method: their role what it is made from, and the predictions only root and the
/// people root gave every model. A business's own methods count its retail bills and name their buyers, so those need
/// the right to retail too.
fn may(c: &Ctx, m: &Method) -> bool {
    let who = c.actor();
    (m.layer != Layer::Predictions || who.root || who.ai_full) && (!matches!(m.how, How::Own(_)) || can_read(&who.role, "retail")) && ["invoices", "products"].iter().chain(m.reads).all(|k| can_read(&who.role, k))
}

/// tone is how a status word is coloured: good, warn, bad, or plain.
fn tone(word: &str) -> &'static str {
    match word {
        "Regular" | "New" | "Good payer" | "Back in stock" | "Highest sale" | "Highest sale and purchase" | "Strong" | "Rising" | "Likely" | "Growing" | "Bought" | "Right" => "good",
        "Expected now" | "Expected soon" | "Slow payer" | "Slipping" | "Fair" | "Evening only" | "Short day" | "Special session" | "Maybe" | "Highest purchase" => "warn",
        "Late" | "Late payer" | "Gone quiet" | "Out of stock" | "Closed" | "Falling" | "Shrinking" | "Wrong" => "bad",
        _ => "",
    }
}

/// cell writes one stored value as the page reads it, with the name and page of a customer or product.
fn cell(kind: &str, v: &Bson, run: &Run) -> Value {
    match (kind, v) {
        ("customer", Bson::String(k)) => match run.parties.get(k) {
            Some((name, href)) => json!({ "t": name, "h": href }),
            None => json!({ "t": k.split_once(':').filter(|x| x.0 != "c").map_or("Removed customer", |x| x.1), "h": "" }),
        },
        ("product", Bson::String(id)) => match run.products.get(id) {
            Some(name) => json!({ "t": name, "h": format!("/products/{id}") }),
            None => json!({ "t": "Removed product", "h": "" }),
        },
        ("status", Bson::String(s)) => json!({ "t": s, "tone": tone(s) }),
        (_, Bson::Document(d)) => json!({ "t": d.get_str("t").unwrap_or_default(), "h": d.get_str("h").unwrap_or_default(), "out": true }),
        (_, Bson::String(s)) => json!(s),
        (_, Bson::Int64(n)) => json!(n),
        (_, Bson::Int32(n)) => json!(n),
        (_, Bson::Double(x)) if x.is_finite() => json!(x),
        _ => Value::Null,
    }
}

fn fact_json(f: &Fact, run: &Run) -> Value {
    let more: Vec<Value> = f.more.iter().map(|(v, kind)| json!({ "value": cell(kind, v, run), "kind": kind })).collect();
    json!({ "label": f.label, "value": cell(f.kind, &f.value, run), "kind": f.kind, "note": f.note, "more": more })
}

fn chart_json(c: &Chart) -> Value {
    let list = |v: &[Option<f64>]| v.iter().map(|x| x.filter(|y| y.is_finite()).map_or(Value::Null, |y| json!(y))).collect::<Vec<Value>>();
    json!({
        "title": c.title, "xs": c.xs, "x": c.x, "kind": c.kind, "zero": c.zero,
        "series": c.series.iter().map(|s| json!({ "name": s.name, "values": list(&s.values), "dashed": s.dashed, "bars": s.bars })).collect::<Vec<_>>(),
        "band": c.band.as_ref().map(|(lo, hi)| json!({ "lo": list(lo), "hi": list(hi) })),
    })
}

fn sheet_json(c: &Ctx, m: &Method, s: &Sheet, at: &str, run: &Run) -> Value {
    let rows: Vec<Value> = s
        .rows
        .iter()
        .take(MOST_ROWS)
        .map(|(k, d)| {
            let mut out = Map::new();
            for c in &s.cols {
                if let Some(v) = d.get(c.key) {
                    out.insert(c.key.into(), cell(c.kind, v, run));
                }
            }
            json!({ "key": k, "cells": out })
        })
        .collect();
    let link = |x: &Method| json!({ "id": x.id, "name": x.name });
    json!({
        "id": m.id, "layer": m.layer.id(), "name": m.name, "about": m.about, "ready": s.ready(), "note": s.note, "at": at, "count": s.rows.len(),
        "needs": m.needs.iter().filter_map(|id| methods().find(|x| x.id == *id)).filter(|x| may(c, x)).map(link).collect::<Vec<_>>(),
        "usedBy": methods().filter(|x| x.needs.contains(&m.id) && may(c, x)).map(link).collect::<Vec<_>>(),
        "views": s.views.iter().map(|(id, name)| json!({ "id": id, "name": name })).collect::<Vec<_>>(),
        "cols": s.cols.iter().map(|c| json!({ "key": c.key, "label": c.label, "kind": c.kind, "view": c.view })).collect::<Vec<_>>(),
        "rows": rows,
        "facts": s.facts.iter().map(|f| fact_json(f, run)).collect::<Vec<_>>(),
        "chart": s.chart.as_ref().map(chart_json),
    })
}

/// opened is what both routes begin with: the metal asked for and the company's layers in it.
async fn opened(a: &A, c: &Ctx) -> Result<(String, bool, Arc<Run>), axum::response::Response> {
    server_only(c)?;
    require_read(c, "invoices")?;
    require_read(c, "products")?;
    let (metal, imit) = metal_of(a, c).await?;
    let run = current(a, c.tenant(), &metal, imit).await.map_err(|e| {
        tracing::warn!("layers {} {metal}: {e:#}", c.tenant());
        fail(500, "The statistics could not be worked out; try again shortly")
    })?;
    Ok((metal, imit, run))
}

/// get_layers: GET /api/ai/layers?metal= is the three layers with their methods: each one's words, whether it has enough
/// to say something yet, how many rows it holds, its first fact, and the methods it is made from (needs), by which the
/// page shows how a piece of data goes on through the layers.
pub async fn get_layers(a: A, c: Ctx) -> Res {
    let (metal, imit, run) = opened(&a, &c).await?;
    let priced = !imit && !mcx_symbol_for_metal(&metal).is_empty();
    let full = c.actor().root || c.actor().ai_full;
    let mut layers: Vec<Value> = Vec::new();
    for layer in [Layer::Data, Layer::Relations, Layer::Predictions] {
        let mut list: Vec<Value> = Vec::new();
        for m in methods().filter(|m| m.layer == layer && (priced || !m.priced) && may(&c, m)) {
            let s = match run.sheets.iter().find(|x| x.0.id == m.id) {
                Some((_, s)) => s.clone(),
                None => shared_sheet(&a, m.id, &metal, imit).await,
            };
            list.push(json!({
                "id": m.id, "name": m.name, "about": m.about, "ready": s.ready(), "note": s.note, "count": s.rows.len(),
                "shared": matches!(m.how, How::Shared), "fact": s.facts.first().map(|f| fact_json(f, &run)),
                "needs": m.needs.iter().filter(|id| methods().any(|x| x.id == **id && may(&c, x))).collect::<Vec<_>>(),
            }));
        }
        // Which database a layer is in is for the one who runs the server.
        let database = if c.actor().root { layer.database(&a).name() } else { "" };
        layers.push(json!({ "id": layer.id(), "methods": list, "locked": layer == Layer::Predictions && !full, "database": database }));
    }
    ok(200, "Layers", &json!({ "metal": metal, "imitation": imit, "at": run.made_at, "layers": layers }))
}

/// get_layer: GET /api/ai/layers/:id?metal= is one method's sheet: its columns, rows (the first 500), facts and chart.
pub async fn get_layer(a: A, c: Ctx) -> Res {
    let (metal, imit, run) = opened(&a, &c).await?;
    let priced = !imit && !mcx_symbol_for_metal(&metal).is_empty();
    let Some(m) = methods().find(|m| m.id == c.param("id") && (priced || !m.priced)) else { return Err(fail(404, "Not found")) };
    if !may(&c, m) {
        return Err(fail(403, "Your role does not allow this"));
    }
    let own = run.sheets.iter().find(|x| x.0.id == m.id).map(|x| x.1.clone());
    let (s, at) = match own {
        Some(s) => (s, run.made_at.clone()),
        None => (shared_sheet(&a, m.id, &metal, imit).await, now().chrono().to_rfc3339()),
    };
    ok(200, m.name, &sheet_json(&c, m, &s, &at, &run))
}
