//! How the stock moved (v1.85): every change of a product's stock, taken out of the activity log, and what it says of
//! running out and being filled again.
//!
//!   stock_moves  (statistics data) _id "<log entry>:<touch>", tid, c (metal), pro (product), at, t (touch, basis points),
//!                d (the change, mg), left (what was there at that touch after it), pcs (true: pieces, of a product that
//!                has no weight), how (bill, undo: a bill taken back, hand, new: a new product's first stock), code (the
//!                bill), req (the request it was made by: a bill edited is undone and posted again in one)
//!   dd_jobs      _id "moves:<tid>", tid, at: the log has been read up to here. Only what is newer is read again.
//!
//! The log itself is far larger (whole records before and after) and may be cut one day; this keeps what the statistics
//! need of it.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};

use bson::{doc, Bson, Document};
use dashmap::DashMap;
use rustc_hash::FxHashMap;
use tokio::sync::Mutex;

use super::Cx;
use crate::db::{FindOpts, WriteModel};
use crate::general::book::ist_day_of_millis;
use crate::general::util::now;
use crate::general::A;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Why {
    Bill,
    Undo,
    Hand,
    New,
}

impl Why {
    fn id(self) -> &'static str {
        match self {
            Why::Bill => "bill",
            Why::Undo => "undo",
            Why::Hand => "hand",
            Why::New => "new",
        }
    }
    fn of(id: &str) -> Why {
        match id {
            "bill" => Why::Bill,
            "undo" => Why::Undo,
            "new" => Why::New,
            _ => Why::Hand,
        }
    }
}

/// Move is one change of one product's stock at one touch.
#[derive(Clone)]
pub struct Move {
    pub product: Arc<str>,
    metal: Arc<str>,
    pub at: i64,
    pub touch: i64,
    pub delta: i64,
    pub left: i64,
    /// counted in pieces, not in milligrams
    pcs: bool,
    pub why: Why,
    /// the bill's number, of a bill that put stock in: a purchase, or a customer's return
    pub code: Option<Box<str>>,
    req: Box<str>,
}

/// Held is a company's moves in RAM, in order, how far the log was read, and the entries of its last minutes: the log is
/// read again from a little earlier each time, as a change can be saved a moment after a later one.
#[derive(Default)]
struct Held {
    moves: Vec<Move>,
    upto: i64,
    recent: HashMap<String, i64>,
}

static HELD: LazyLock<DashMap<String, Arc<Mutex<Option<Held>>>>> = LazyLock::new(DashMap::new);
/// KEPT_DAYS is how far back moves are read, OVERLAP_MS how much of the log is read again each time, PAGE how many
/// entries at once.
const KEPT_DAYS: i64 = 400;
const OVERLAP_MS: i64 = 120_000;
const PAGE: i64 = 2000;

pub fn forget(tid: &str) {
    HELD.retain(|k, _| !tid.is_empty() && k != tid);
}

/// current is every move of a company's stock in one metal, in order, caught up with the activity log.
pub async fn current(a: &A, tid: &str, metal: &str) -> anyhow::Result<Vec<Move>> {
    let slot = HELD.entry(tid.to_string()).or_default().value().clone();
    let mut held = slot.lock().await;
    let mut h = match held.take() {
        Some(h) => h,
        None => stored(a, tid).await?,
    };
    // When the log cannot be read, or its moves cannot be written, nothing is put back into RAM: the next time starts from
    // what is stored, so no move is taken for kept that is not.
    catch_up(a, tid, &mut h).await?;
    let out = h.moves.iter().filter(|m| &*m.metal == metal).cloned().collect();
    *held = Some(h);
    Ok(out)
}

/// stored is what stock_moves holds of a company, and how far its log has been read.
async fn stored(a: &A, tid: &str) -> anyhow::Result<Held> {
    let mark = a.pop.collection("dd_jobs").find_one(doc! {"_id": format!("moves:{tid}")}, FindOpts::new()).await?;
    let mut h = Held { upto: mark.and_then(|d| d.get_datetime("at").ok().map(|t| t.timestamp_millis())).unwrap_or(0), ..Default::default() };
    let since = bson::DateTime::from_millis(now().ms() - KEPT_DAYS * 86_400_000);
    let mut names = Names::default();
    for d in a.pop.collection("stock_moves").find(doc! {"tid": tid, "at": {"$gte": since}}, FindOpts::new().sort(doc! {"at": 1})).await? {
        let text = |k: &str| d.get_str(k).unwrap_or_default();
        let int = |k: &str| crate::general::util::bson_i64(d.get(k));
        let at = d.get_datetime("at").map(|t| t.timestamp_millis()).unwrap_or(0);
        if at >= h.upto - OVERLAP_MS {
            h.recent.insert(text("_id").to_string(), at);
        }
        h.moves.push(Move { product: names.of(text("pro")), metal: names.of(text("c")), at, touch: int("t"), delta: int("d"), left: int("left"), pcs: d.get_bool("pcs").unwrap_or(false), why: Why::of(text("how")), code: d.get_str("code").ok().map(Box::from), req: text("req").into() });
    }
    Ok(h)
}

/// Names keeps one copy of each ID: a company's moves name the same few hundred products over and over.
#[derive(Default)]
struct Names(HashMap<String, Arc<str>>);

impl Names {
    fn of(&mut self, s: &str) -> Arc<str> {
        if let Some(x) = self.0.get(s) {
            return x.clone();
        }
        let x: Arc<str> = s.into();
        self.0.insert(s.to_string(), x.clone());
        x
    }
}

/// lots are a snapshot's stock by touch: weight, or pieces when the whole of it has no weight.
fn lots(snap: Option<&Document>) -> (HashMap<i64, i64>, HashMap<i64, i64>) {
    let (mut weight, mut pieces) = (HashMap::new(), HashMap::new());
    for s in snap.and_then(|d| d.get_array("stocks").ok()).into_iter().flatten().filter_map(Bson::as_document) {
        let int = |k: &str| crate::general::util::bson_i64(s.get(k));
        *weight.entry(int("touchBps")).or_insert(0) += int("weightMg");
        *pieces.entry(int("touchBps")).or_insert(0) += int("pieces");
    }
    (weight, pieces)
}

/// catch_up reads the activity log from where it was left, keeps each change of stock in it, and marks how far it got.
async fn catch_up(a: &A, tid: &str, h: &mut Held) -> anyhow::Result<()> {
    let oldest = now().ms() - KEPT_DAYS * 86_400_000;
    let mut from = (h.upto - OVERLAP_MS).max(oldest);
    let mut names = Names::default();
    let mut upto = h.upto;
    let mut fresh: Vec<Move> = Vec::new();
    loop {
        let q = doc! {"tid": tid, "entity": "products", "at": {"$gte": bson::DateTime::from_millis(from)}};
        let what = doc! {"action": 1, "detail": 1, "at": 1, "req_id": 1, "rec_id": 1, "before.stocks": 1, "after.stocks": 1, "after.metal": 1};
        let rows = a.db.collection("audit").find(q, FindOpts::new().sort(doc! {"at": 1, "_id": 1}).projection(what).limit(PAGE)).await?;
        let mut writes: Vec<WriteModel> = Vec::new();
        let full = rows.len() as i64 == PAGE;
        let last = rows.last().and_then(|d| d.get_datetime("at").ok()).map_or(from, |t| t.timestamp_millis());
        for d in rows {
            let text = |k: &str| d.get_str(k).unwrap_or_default();
            let at = d.get_datetime("at").map(|t| t.timestamp_millis()).unwrap_or(0);
            let (before, after) = (d.get_document("before").ok(), d.get_document("after").ok());
            let Some(metal) = after.and_then(|x| x.get_str("metal").ok()).filter(|m| !m.is_empty()) else { continue };
            // An entry that does not change the stock (a new price, a photo) has the same lots before and after.
            let ((w0, p0), (w1, p1)) = (lots(before), lots(after));
            let weighed = w0.values().chain(w1.values()).any(|v| *v != 0);
            let (x0, x1) = if weighed { (w0, w1) } else { (p0, p1) };
            let mut touches: Vec<i64> = x0.keys().chain(x1.keys()).copied().collect();
            touches.sort_unstable();
            touches.dedup();
            let why = match text("action") {
                "stock moved" if text("detail").contains(" reversed ") => Why::Undo,
                "stock moved" => Why::Bill,
                "created products" => Why::New,
                _ => Why::Hand,
            };
            for t in touches {
                let (was, is) = (x0.get(&t).copied().unwrap_or(0), x1.get(&t).copied().unwrap_or(0));
                let id = format!("{}:{t}", text("_id"));
                if was == is || h.recent.insert(id.clone(), at).is_some() {
                    continue;
                }
                let code = if why == Why::Bill && is > was { text("detail").split(" · ").next().map(Box::from) } else { None };
                let m = Move { product: names.of(text("rec_id")), metal: names.of(metal), at, touch: t, delta: is - was, left: is, pcs: !weighed, why, code, req: text("req_id").into() };
                let mut set = doc! {"tid": tid, "c": metal, "pro": text("rec_id"), "at": bson::DateTime::from_millis(at), "t": t, "d": m.delta, "left": is, "how": why.id(), "req": text("req_id")};
                if !weighed {
                    set.insert("pcs", true);
                }
                if let Some(c) = &m.code {
                    set.insert("code", c.to_string());
                }
                writes.push(WriteModel::UpdateOne { filter: doc! {"_id": id}, update: doc! {"$set": set}.into(), upsert: true, array_filters: Vec::new() });
                fresh.push(m);
            }
        }
        for chunk in writes.chunks(500) {
            a.pop.collection("stock_moves").bulk_write(chunk.to_vec(), false).await?;
        }
        upto = upto.max(last);
        // A whole page saved in one and the same moment would come again forever: it is stepped over.
        if !full {
            break;
        }
        from = if last > from { last } else { from + 1 };
    }
    if upto > h.upto {
        a.pop.collection("dd_jobs").upsert_one(doc! {"_id": format!("moves:{tid}")}, doc! {"$set": {"tid": tid, "at": bson::DateTime::from_millis(upto)}}).await?;
        h.upto = upto;
    }
    if !fresh.is_empty() {
        h.moves.append(&mut fresh);
        h.moves.sort_by_key(|m| m.at);
        h.moves.retain(|m| m.at >= oldest);
    }
    // Only the entries that will be read again have to be remembered.
    let again = h.upto - OVERLAP_MS;
    h.recent.retain(|_, at| *at >= again);
    Ok(())
}

// ---------- running out and being filled again ----------

/// NEAR is how far apart (basis points) two touches may be and still stand for one another: a lot is melted a little higher or lower
/// each time, and the next one serves the same customers.
pub const NEAR: i64 = 150;
/// EMPTY is the share of a filled shelf at which it counts as empty: a few grams left over sell to nobody.
const EMPTY: f64 = 0.05;

/// Refill is stock put in where there was some before: bought, made, or added by hand; not a customer's return.
#[derive(Clone)]
pub struct Refill {
    pub day: i32,
    pub touch: i64,
    pub weight: i64,
    /// the days the shelf had been empty; None when it was filled up before it ran out
    pub gap: Option<i32>,
}

/// Shelf is one product's stock at one touch and the ones near it.
pub struct Shelf {
    /// its place in the book's products
    pub product: usize,
    pub touch: i64,
    pub refills: Vec<Refill>,
    /// how often it ran empty, and since when it is empty now
    pub outs: usize,
    pub last_out: Option<i32>,
    pub empty_since: Option<i32>,
    /// what is there now, mg; not known of a product kept in pieces
    pub left: Option<i64>,
}

/// Sale is a line sold off a shelf, in what the metal is counted by.
pub struct Sale {
    pub day: i32,
    /// the buyer's place in Cx::parties, or NONE
    pub party: usize,
    pub main: i64,
}

/// sales are what was sold off each shelf (in the order of Cx::shelves), by day: a line belongs to the shelf nearest to
/// the touch of the stock it was taken from.
pub fn sales(cx: &Cx) -> Vec<Vec<Sale>> {
    let mut of: FxHashMap<usize, Vec<usize>> = FxHashMap::default();
    for (i, f) in cx.shelves.iter().enumerate() {
        of.entry(f.product).or_default().push(i);
    }
    let mut out: Vec<Vec<Sale>> = cx.shelves.iter().map(|_| Vec::new()).collect();
    for b in cx.bills.iter().filter(|b| b.sale) {
        for l in &b.items {
            let away = |i: &usize| (cx.shelves[*i].touch - l.lot).abs();
            if let Some(i) = of.get(&l.product).and_then(|list| list.iter().copied().filter(|i| away(i) <= NEAR).min_by_key(away)) {
                out[i].push(Sale { day: b.day, party: b.party, main: l.main });
            }
        }
    }
    out
}

/// shelves walks a company's moves into shelves: when each ran empty, when it was filled again, and at which touch.
pub fn shelves(cx: &Cx) -> Vec<Shelf> {
    let book = cx.book();
    // The bills that brought goods back: a customer's return is no refill.
    let returns: HashSet<&str> = book.bills.iter().filter(|r| r.type_field == "sales_return").map(|r| r.code.as_str()).collect();
    let mut by_product: FxHashMap<usize, Vec<&Move>> = FxHashMap::default();
    for m in &cx.moves {
        if let Some(&p) = book.by_product.get(&*m.product) {
            by_product.entry(p).or_default().push(m);
        }
    }
    let mut out = Vec::new();
    for (product, list) in by_product {
        let stocks = &book.products[product].stocks;
        // The touches most weight moved at come first, each taking the ones near it.
        let mut moved: FxHashMap<i64, i64> = FxHashMap::default();
        for m in &list {
            *moved.entry(m.touch).or_default() += m.delta.abs();
        }
        let mut order: Vec<(i64, i64)> = moved.iter().map(|(t, w)| (*t, *w)).collect();
        order.sort_by_key(|x| (std::cmp::Reverse(x.1), x.0));
        let mut anchors: Vec<i64> = Vec::new();
        for (t, _) in &order {
            if !anchors.iter().any(|x| (x - t).abs() <= NEAR) {
                anchors.push(*t);
            }
        }
        let nearest = |t: i64| anchors.iter().copied().filter(|x| (x - t).abs() <= NEAR).min_by_key(|x| (x - t).abs());
        for &anchor in &anchors {
            let mine: Vec<&&Move> = list.iter().filter(|m| nearest(m.touch) == Some(anchor)).collect();
            // What each touch held before its first move, and the lots that never moved.
            let mut first: FxHashMap<i64, i64> = FxHashMap::default();
            for m in &mine {
                first.entry(m.touch).or_insert(m.left - m.delta);
            }
            let here: Vec<_> = stocks.iter().filter(|s| nearest(s.touch_bps) == Some(anchor)).collect();
            let still: i64 = here.iter().filter(|s| !first.contains_key(&s.touch_bps)).map(|s| s.weight_mg).sum();
            let mut total = first.values().sum::<i64>() + still;
            let mut level = total;
            let mut shelf = Shelf { product, touch: anchor, refills: Vec::new(), outs: 0, last_out: None, empty_since: None, left: if mine.iter().any(|m| m.pcs) { None } else { Some(here.iter().map(|s| s.weight_mg).sum()) } };
            let mut i = 0;
            while i < mine.len() {
                // One request's moves are one change: an edited bill puts its goods back and takes them again.
                let mut j = i + 1;
                while j < mine.len() && !mine[i].req.is_empty() && mine[j].req == mine[i].req {
                    j += 1;
                }
                let group = &mine[i..j];
                let delta: i64 = group.iter().map(|m| m.delta).sum();
                let day = ist_day_of_millis(group[0].at);
                total += delta;
                let gave_back = group.iter().any(|m| m.why == Why::Undo || m.code.as_deref().is_some_and(|c| returns.contains(c)));
                let fresh = group.iter().any(|m| m.why == Why::New);
                if delta > 0 {
                    if fresh || level <= 0 {
                        // The first stock there ever was is not a refill.
                        level = total;
                        shelf.empty_since = None;
                    } else if gave_back {
                        // Goods brought back, or a sale that was undone: then it had not run out after all.
                        if total as f64 > level as f64 * EMPTY && shelf.empty_since.take().is_some() && group.iter().any(|m| m.why == Why::Undo) {
                            shelf.outs = shelf.outs.saturating_sub(1);
                        }
                    } else if delta as f64 > level as f64 * EMPTY {
                        let touch = group.iter().max_by_key(|m| m.delta).map_or(anchor, |m| m.touch);
                        shelf.refills.push(Refill { day, touch, weight: delta, gap: shelf.empty_since.take().map(|d| (day - d).max(0)) });
                        level = total;
                    }
                } else if delta < 0 && shelf.empty_since.is_none() && level > 0 && total as f64 <= level as f64 * EMPTY {
                    shelf.empty_since = Some(day);
                    shelf.last_out = Some(day);
                    shelf.outs += 1;
                }
                i = j;
            }
            // The book has the last word on what is there now.
            if shelf.left.is_some_and(|w| w as f64 > level as f64 * EMPTY) {
                shelf.empty_since = None;
            }
            out.push(shelf);
        }
    }
    out.sort_by_key(|s| (s.product, s.touch));
    out
}
