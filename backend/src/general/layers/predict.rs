//! The third layer: what comes next, and how wrong it was (v1.85). A prediction here is built from the rows of the two
//! layers below, tried on the days that have passed before it is shown, written down once a day, and judged when its days
//! are over. What it was off by corrects the next ones: that is the loop which makes the predictions better by
//! themselves as the shop goes on billing.
//!
//!   predictions  (statistics predictions) _id "<tid>:<metal>:<method>:<slot>:<days>:<key>", tid, c (metal), m (method),
//!                h (how many days it is for), k (whom it is of: a customer's key, blank for the whole business), made and
//!                due (its first and last day, India's), v (what it said), lo and hi (its range), raw (the same before its
//!                correction), p (a plain guess at the time: an average, "no change"), st (wait or done), act (what came),
//!                hit (1 when it was right), exp (when the row goes). Amounts are milligrams of fine or paise, chances
//!                basis points. The slot keeps their number small: a business has one a day, a customer one a week, a
//!                refill one for itself. The market's (price_forecast, the same for every company) have no tid, by design;
//!                their _id begins "market", and there is one a close.
//!
//! How a way of predicting is tried. The days that have passed are walked in order: each is predicted from the days
//! before it alone, then compared with what came. So its error is that of a prediction made at the time, never of one that
//! knew the answer, and it is always shown next to the error of a plain guess.

use std::collections::{BTreeMap, HashMap, HashSet};

use bson::{doc, Bson, Document};

use super::data::month_words;
use super::relate::{chances, mcx_rupees, mcx_unit, AFTER};
use super::*;
use crate::commodities::calendar;
use crate::general::book::{day_number, day_string, ymd_of_day};

const fn pre(id: &'static str, name: &'static str, about: &'static str, needs: &'static [&'static str], run: fn(&Cx) -> Sheet) -> Method {
    Method { id, layer: Layer::Predictions, name, about, needs, reads: &["customers"], priced: false, how: How::Own(run) }
}

/// ERRORS is the method that looks back on the others: it comes last, after what they said is written down.
pub const ERRORS: &str = "errors";

pub static METHODS: &[Method] = &[
    pre("profit_forecast", "Profit forecast", "The profit of the days ahead, from your own past days, and what a fall or a rise of MCX would make of it.", &["profit", "price_moves"], profit_forecast),
    Method { priced: true, reads: &[], how: How::Shared, ..pre("price_forecast", "Price forecast", "Where MCX may close in 1, 5 and 21 trading days, holidays left out, and how far off such forecasts were.", &["prices", "market_days", "news_price"], data::none) },
    pre("customer_forecast", "Customer forecast", "How likely each customer is to buy in the next 7 days, now, and if MCX falls or rises.", &["repeat_customers", "behaviour", "price_buying", "price_forecast"], customer_forecast),
    pre("refill_forecast", "Refill forecast", "Who will buy if you fill an empty product again, and who may still come for one just filled.", &["stock_gaps", "refill_buyers", "repeat_customers"], refill_forecast),
    pre(ERRORS, "Errors and corrections", "How far off each prediction was, against a plain guess, and the correction the next ones get.", &["profit_forecast", "price_forecast", "customer_forecast", "refill_forecast"], errors),
];

// ---------- what was predicted, and how it came out ----------

/// ErrorStat is how one method's predictions for so many days ahead came out.
#[derive(Default, Clone)]
pub struct ErrorStat {
    /// how many were judged, how many of them were right, and how many wait for their day
    pub n: usize,
    pub hits: usize,
    pub waiting: i64,
    /// the usual error, and that of the plain guess: shares of what came (of a chance: how far it was from yes or no)
    pub err: f64,
    pub plain: f64,
    /// what the next ones are multiplied by, and how much wider (or narrower) their range is made
    pub fix: f64,
    pub wide: f64,
    /// each judged one, in order: its last day, what was said and what came
    pub points: Vec<(i32, f64, f64)>,
}

impl ErrorStat {
    /// factors are the correction and the widening in use, 1 while nothing is known.
    fn factors(s: Option<&ErrorStat>) -> (f64, f64) {
        s.filter(|s| s.n > 0).map_or((1.0, 1.0), |s| (s.fix, s.wide))
    }
}

/// SETTLED is how many judged predictions count as much as "it was right": a few misses do not turn a forecast over.
const SETTLED: f64 = 10.0;
/// LOOKED_AT is how many days back the errors look; a judged prediction is kept a little longer.
const LOOKED_AT: i32 = 180;
const KEPT_DAYS: i32 = 200;

fn is_chance(method: &str) -> bool {
    matches!(method, "customer_forecast" | "refill_forecast")
}

/// scope is whose predictions are meant: a company's in a metal, or with no company the market's in a contract.
fn scope(tid: Option<&str>, c: &str) -> Document {
    doc! {"tid": tid.map_or(Bson::Null, |t| t.into()), "c": c}
}

pub type Errors = Arc<HashMap<String, ErrorStat>>;
/// JUDGED are each company's errors as of a day, by company and metal: they change once a day.
static JUDGED: LazyLock<DashMap<String, (i32, Errors)>> = LazyLock::new(DashMap::new);
/// WRITTEN is the day each company's predictions were last written down.
static WRITTEN: LazyLock<DashMap<String, i32>> = LazyLock::new(DashMap::new);

/// forget lets go of a company's errors, or with no company of all of them.
pub fn forget(tid: &str) {
    let other = |k: &String| !tid.is_empty() && !k.starts_with(tid);
    JUDGED.retain(|k, _| other(k));
    WRITTEN.retain(|k, _| other(k));
}

/// judge compares each prediction whose days are over with what came, once a day, and tells how the judged ones did. A
/// day is waited for the bills that are written late.
pub async fn judge(a: &A, tid: &str, metal: &str, cx: &Cx) -> anyhow::Result<Errors> {
    let held = format!("{tid}:{metal}");
    if let Some(e) = JUDGED.get(&held).filter(|e| e.0 == cx.today).map(|e| e.1.clone()) {
        return Ok(e);
    }
    let party: HashMap<&str, usize> = cx.parties.iter().enumerate().map(|(i, p)| (p.key.as_str(), i)).collect();
    let bought = |p: &str, from: i32, to: i32| party.get(p).is_some_and(|i| cx.parties[*i].days.iter().any(|d| (from..=to).contains(d)));
    let errors = settle(a, Some(tid), metal, cx.today - 1, |m, k, from, to| match m {
        "profit_forecast" => Some(cx.bills.iter().filter(|b| (from..=to).contains(&b.day)).map(|b| cx.profit_of(b)).sum()),
        "customer_forecast" => Some(if bought(k, from, to) { 10_000 } else { 0 }),
        "refill_forecast" => {
            // The key is the customer's, the product's ID and the touch: "c:<id>|<product>|9200".
            let mut parts = k.rsplitn(3, '|');
            let (touch, product, who) = (parts.next()?.parse::<i64>().ok()?, parts.next()?, parts.next()?);
            let (i, p) = (*party.get(who)?, *cx.book().by_product.get(product)?);
            let took = |b: &Bill| b.sale && b.party == i && (from..=to).contains(&b.day) && b.items.iter().any(|l| l.product == p && (l.lot - touch).abs() <= moves::NEAR);
            Some(if cx.bills.iter().any(took) { 10_000 } else { 0 })
        }
        _ => None,
    })
    .await?;
    let errors = Arc::new(errors);
    JUDGED.insert(held, (cx.today, errors.clone()));
    Ok(errors)
}

/// count_waiting puts beside each method's errors how many of its predictions wait for their day.
async fn count_waiting(a: &A, tid: Option<&str>, c: &str, out: &mut HashMap<String, ErrorStat>) -> anyhow::Result<()> {
    out.values_mut().for_each(|s| s.waiting = 0);
    let mut waits = scope(tid, c);
    waits.insert("st", "wait");
    for g in a.pred.collection("predictions").aggregate(vec![doc! {"$match": waits}, doc! {"$group": {"_id": {"m": "$m", "h": "$h"}, "n": {"$sum": 1}}}]).await? {
        let int = |d: &Document, k: &str| crate::general::util::bson_i64(d.get(k));
        if let Ok(id) = g.get_document("_id") {
            out.entry(format!("{}:{}", id.get_str("m").unwrap_or_default(), int(id, "h"))).or_default().waiting = int(&g, "n");
        }
    }
    Ok(())
}

/// settle judges what was due before a day (outcome says what came of a method's key between two days; None when that
/// cannot be known) and gathers the errors of the last half year.
async fn settle(a: &A, tid: Option<&str>, c: &str, day: i32, outcome: impl Fn(&str, &str, i32, i32) -> Option<i64>) -> anyhow::Result<HashMap<String, ErrorStat>> {
    let col = a.pred.collection("predictions");
    let mut q = scope(tid, c);
    q.insert("st", "wait");
    q.insert("due", doc! {"$lt": day_string(day)});
    let int = |d: &Document, k: &str| crate::general::util::bson_i64(d.get(k));
    let mut writes: Vec<WriteModel> = Vec::new();
    for d in col.find(q, FindOpts::new().sort(doc! {"due": 1}).limit(2000)).await? {
        let text = |k: &str| d.get_str(k).unwrap_or_default();
        let (Some(from), Some(to)) = (day_number(text("made")), day_number(text("due"))) else { continue };
        let Some(act) = outcome(text("m"), text("k"), from, to) else { continue };
        let hit = if is_chance(text("m")) { (int(&d, "v") >= 5000) == (act > 0) } else { (int(&d, "lo")..=int(&d, "hi")).contains(&act) };
        let exp = bson::DateTime::from_millis((i64::from(to + KEPT_DAYS)) * 86_400_000);
        let set = doc! {"st": "done", "act": act, "hit": i64::from(hit), "exp": exp};
        writes.push(WriteModel::UpdateOne { filter: doc! {"_id": text("_id"), "st": "wait"}, update: doc! {"$set": set}.into(), upsert: false, array_filters: Vec::new() });
    }
    for chunk in writes.chunks(500) {
        col.bulk_write(chunk.to_vec(), false).await?;
    }
    let mut out: HashMap<String, ErrorStat> = HashMap::new();
    count_waiting(a, tid, c, &mut out).await?;
    let mut done = scope(tid, c);
    done.insert("st", "done");
    done.insert("due", doc! {"$gte": day_string(day - LOOKED_AT)});
    let what = doc! {"m": 1, "h": 1, "due": 1, "v": 1, "raw": 1, "p": 1, "act": 1, "hit": 1};
    let mut by: HashMap<String, Vec<Document>> = HashMap::new();
    // The newest of them, put back in order of day.
    for d in col.find(done, FindOpts::new().sort(doc! {"due": -1}).projection(what).limit(5000)).await?.into_iter().rev() {
        by.entry(format!("{}:{}", d.get_str("m").unwrap_or_default(), int(&d, "h"))).or_default().push(d);
    }
    for (key, rows) in by {
        let chance = is_chance(key.split(':').next().unwrap_or_default());
        let s = out.entry(key).or_default();
        s.n = rows.len();
        s.hits = rows.iter().filter(|d| int(d, "hit") > 0).count();
        let sum = |f: &dyn Fn(&Document) -> f64| rows.iter().map(f).sum::<f64>();
        let of = |k: &'static str| move |d: &Document| crate::general::util::bson_i64(d.get(k)) as f64;
        let (act, raw) = (sum(&of("act")), sum(&of("raw")));
        let n = rows.len() as f64;
        if chance {
            let off = |k: &'static str| (rows.iter().map(|d| ((of(k)(d) - of("act")(d)) / 10_000.0).powi(2)).sum::<f64>() / n).sqrt();
            (s.err, s.plain) = (off("v"), off("p"));
        } else {
            let size = rows.iter().map(|d| of("act")(d).abs()).sum::<f64>().max(1.0);
            let off = |k: &'static str| rows.iter().map(|d| (of(k)(d) - of("act")(d)).abs()).sum::<f64>() / size;
            (s.err, s.plain) = (off("v"), off("p"));
        }
        // The correction comes from what was said before any correction, or it would chase its own tail.
        let floor = if chance { 10_000.0 } else { 1.0 };
        let ratio = if raw + floor > 0.0 && act + floor > 0.0 { (act + floor) / (raw + floor) } else { 1.0 };
        s.fix = (ratio.ln() * n / (n + SETTLED)).exp().clamp(0.5, 2.0);
        // Four of five are to fall within the range: it is widened when fewer do.
        let out_of = 1.0 - s.hits as f64 / n;
        s.wide = if chance { 1.0 } else { (1.0 + (out_of - 0.2) * 2.0 * n / (n + SETTLED)).clamp(0.85, 2.0) };
        s.points = rows.iter().filter_map(|d| Some((day_number(d.get_str("due").ok()?)?, of("v")(d), of("act")(d)))).collect();
    }
    Ok(out)
}

/// Said is one prediction to be written down.
struct Said {
    method: &'static str,
    days: i64,
    key: String,
    /// what there is one of: a day, a week, a refill, a close
    slot: String,
    made: i32,
    due: i32,
    v: i64,
    lo: i64,
    hi: i64,
    raw: i64,
    plain: i64,
}

/// write keeps predictions that are not kept yet: what was said first stands.
async fn write(a: &A, tid: Option<&str>, c: &str, list: &[Said]) -> anyhow::Result<()> {
    let mut writes: Vec<WriteModel> = Vec::new();
    for s in list {
        let id = format!("{}:{c}:{}:{}:{}:{}", tid.unwrap_or("market"), s.method, s.slot, s.days, s.key);
        // One that can never be judged (its product was removed) goes by itself.
        let exp = bson::DateTime::from_millis(i64::from(s.due + 60) * 86_400_000);
        let mut set = doc! {"c": c, "m": s.method, "h": s.days, "k": &s.key, "made": day_string(s.made), "due": day_string(s.due), "v": s.v, "lo": s.lo, "hi": s.hi, "raw": s.raw, "p": s.plain, "st": "wait", "exp": exp};
        if let Some(t) = tid {
            set.insert("tid", t);
        }
        writes.push(WriteModel::UpdateOne { filter: doc! {"_id": id}, update: doc! {"$setOnInsert": set}.into(), upsert: true, array_filters: Vec::new() });
    }
    for chunk in writes.chunks(500) {
        a.pred.collection("predictions").bulk_write(chunk.to_vec(), false).await?;
    }
    Ok(())
}

/// MOST_KEPT is how many customers' predictions of a method are written down a day.
const MOST_KEPT: usize = 15;

/// remember writes the day's predictions down, once a day, and tells the errors again with what waits now.
pub async fn remember(a: &A, tid: &str, metal: &str, cx: &Cx) -> anyhow::Result<Option<Errors>> {
    let key = format!("{tid}:{metal}");
    if WRITTEN.get(&key).is_some_and(|d| *d == cx.today) {
        return Ok(None);
    }
    let int = |d: &Document, k: &str| num(d, k).round() as i64;
    let mut list: Vec<Said> = Vec::new();
    for (k, d) in cx.rows("profit_forecast") {
        let Ok(days) = k.parse::<i32>() else { continue };
        list.push(Said { method: "profit_forecast", days: i64::from(days), key: String::new(), slot: day_string(cx.today), made: cx.today, due: cx.today + days - 1, v: int(d, "v"), lo: int(d, "lo"), hi: int(d, "hi"), raw: int(d, "raw"), plain: int(d, "p") });
    }
    // A customer who has bought today already is no prediction any more.
    let new = |k: &str| !cx.parties.iter().any(|p| p.key == k && p.days.last() == Some(&cx.today));
    for (k, d) in cx.rows("customer_forecast").iter().filter(|x| new(&x.0)).take(MOST_KEPT) {
        list.push(Said { method: "customer_forecast", days: i64::from(WEEK), key: k.clone(), slot: format!("w{}", cx.today / WEEK), made: cx.today, due: cx.today + WEEK - 1, v: int(d, "now"), lo: 0, hi: 0, raw: int(d, "raw"), plain: int(d, "p") });
    }
    // Only a refill that has been made can be judged: whether the customer came for it in its 14 days.
    for (k, d) in cx.rows("refill_forecast").iter().filter(|x| x.1.contains_key("due")).take(MOST_KEPT) {
        if let Some(due) = d.get_str("due").ok().and_then(day_number) {
            list.push(Said { method: "refill_forecast", days: i64::from(AFTER), key: k.clone(), slot: day_string(due), made: cx.today, due, v: int(d, "now"), lo: 0, hi: 0, raw: int(d, "raw"), plain: int(d, "p") });
        }
    }
    write(a, Some(tid), metal, &list).await?;
    let mut errors = HashMap::clone(&cx.errors);
    count_waiting(a, Some(tid), metal, &mut errors).await?;
    let errors = Arc::new(errors);
    JUDGED.insert(key.clone(), (cx.today, errors.clone()));
    WRITTEN.insert(key, cx.today);
    Ok(Some(errors))
}

// ---------- a daily series' next days ----------

/// Ahead is what a series is expected to bring in its next days together.
#[derive(Clone, Copy, Default)]
struct Ahead {
    v: f64,
    lo: f64,
    hi: f64,
    /// the plain guess: the average of its last 90 days, that many times
    plain: f64,
    test: Option<Test>,
}

/// smooth walks a series once with a level, a gentle trend that dies out, and a weekly rhythm (Holt-Winters with fixed,
/// slow settings), and gives for each day what it expected of that day and the ones after it, together, before any of
/// them was seen; the last one is for the days ahead.
fn smooth(y: &[f64], days: usize) -> Vec<f64> {
    const LEVEL: f64 = 0.12;
    const TREND: f64 = 0.02;
    const WEEK_X: f64 = 0.12;
    const DAMP: f64 = 0.9;
    let first = y.iter().take(7).sum::<f64>() / y.len().clamp(1, 7) as f64;
    let (mut level, mut trend, mut week) = (first, 0.0, [0.0f64; 7]);
    let mut out = Vec::with_capacity(y.len() + 1);
    for t in 0..=y.len() {
        let (mut damp, mut power, mut sum) = (0.0, 1.0, 0.0);
        for k in 0..days {
            power *= DAMP;
            damp += power;
            sum += level + damp * trend + week[(t + k) % 7];
        }
        out.push(sum);
        if let Some(v) = y.get(t) {
            let was = level;
            level = LEVEL * (v - week[t % 7]) + (1.0 - LEVEL) * (level + DAMP * trend);
            trend = TREND * (level - was) + (1.0 - TREND) * DAMP * trend;
            week[t % 7] = WEEK_X * (v - level) + (1.0 - WEEK_X) * week[t % 7];
        }
    }
    out
}

/// quantile is the value a share of a sorted list lies below.
fn quantile(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let at = q * (sorted.len() - 1) as f64;
    let (i, f) = (at.floor() as usize, at.fract());
    sorted[i] + (sorted[(i + 1).min(sorted.len() - 1)] - sorted[i]) * f
}

/// WAYS is how many ways of looking ahead are mixed: the last 28 days' average, the last 90 days', the same weekdays of
/// the last 8 weeks, and smooth.
const WAYS: usize = 4;

/// ahead mixes the ways of looking ahead, each weighed by how far off it was on the days that have passed: one twice as
/// good counts four times as much. The mix is tried in the same walk, each day with the weights known by then.
fn ahead(y: &[f64], days: usize, wide: f64) -> Ahead {
    let n = y.len();
    let mut sums = Vec::with_capacity(n + 1);
    sums.push(0.0);
    for v in y {
        sums.push(sums[sums.len() - 1] + v);
    }
    let mean = |t: usize, k: usize| {
        let k = k.min(t).max(1);
        (sums[t] - sums[t - k]) / k as f64
    };
    let smoothed = smooth(y, days);
    let ways = |t: usize| -> [f64; WAYS] {
        let weekdays: f64 = (0..days)
            .map(|k| {
                let same: Vec<f64> = (1..=8).filter_map(|w| (t + k % 7).checked_sub(7 * w).filter(|i| *i < t).map(|i| y[i])).collect();
                if same.is_empty() { mean(t, 28) } else { same.iter().sum::<f64>() / same.len() as f64 }
            })
            .sum();
        [mean(t, 28) * days as f64, mean(t, 90) * days as f64, weekdays, smoothed[t]]
    };
    let mix = |w: &[f64; WAYS], off: &[f64; WAYS], tried: usize| -> f64 {
        if tried < 5 {
            return w.iter().sum::<f64>() / WAYS as f64;
        }
        let least = off.iter().copied().fold(f64::MAX, f64::min).max(1e-9);
        let k: Vec<f64> = off.iter().map(|o| 1.0 / (o / least).max(1.0)).collect();
        w.iter().zip(&k).map(|(w, k)| w * k).sum::<f64>() / k.iter().sum::<f64>()
    };
    // The walk: what each day's prediction was, and once its days had passed, how far off each way had been.
    let mut off = [0.0f64; WAYS];
    let mut tried = 0usize;
    let mut made: Vec<([f64; WAYS], f64)> = Vec::new();
    let (mut misses, mut size, mut err, mut plain): (Vec<f64>, f64, f64, f64) = Default::default();
    let begin = 14;
    for t in begin..n {
        // The one made so many days ago is over by now, and teaches.
        if let Some(i) = (t - begin).checked_sub(days) {
            let came = sums[t] - sums[t - days];
            for (o, w) in off.iter_mut().zip(&made[i].0) {
                *o += (w - came).powi(2);
            }
            tried += 1;
        }
        let w = ways(t);
        let m = mix(&w, &off, tried);
        made.push((w, m));
        if t + days <= n {
            let came = sums[t + days] - sums[t];
            misses.push(came - m);
            size += came.abs();
            err += (came - m).abs();
            plain += (came - w[1]).abs();
        }
    }
    let w = ways(n);
    let v = mix(&w, &off, tried);
    let count = misses.len();
    misses.sort_by(f64::total_cmp);
    // Eight of ten times it came within this: how far off it was, and never narrower than the days' own ups and downs make
    // it, as the tries lie over each other and say little while there are few. Too few of them: from nothing to twice as much.
    let days_of = &y[n.saturating_sub(90)..];
    let usual = days_of.iter().sum::<f64>() / days_of.len().max(1) as f64;
    let sway = 1.28 * (days_of.iter().map(|v| (v - usual).powi(2)).sum::<f64>() / days_of.len().max(1) as f64 * days as f64).sqrt();
    let (lo, hi) = if count >= 8 { (v + quantile(&misses, 0.1).min(-sway) * wide, v + quantile(&misses, 0.9).max(sway) * wide) } else { (0.0, v * 2.0) };
    let floor = if y.iter().any(|v| *v < 0.0) { f64::MIN } else { 0.0 };
    let test = (count >= 5 && size > 0.0).then(|| Test { days: days as i64, n: count, err: err / size, plain: plain / size });
    Ahead { v: v.max(floor), lo: lo.min(v).max(floor), hi: hi.max(v), plain: w[1], test }
}

// ---------- the profit ahead ----------

/// drawn is a ratio drawn toward 1 while few days stand behind it.
fn drawn(x: f64, days: f64) -> f64 {
    if x > 0.0 { 1.0 + (x - 1.0) * days / (days + 20.0) } else { 1.0 }
}

fn profit_forecast(cx: &Cx) -> Sheet {
    let mut cols = vec![col("t", "Time", "text"), col("v", "Profit expected", cx.main_kind()), col("lo", "At least", cx.main_kind()), col("hi", "At most", cx.main_kind())];
    if !cx.imit {
        cols.push(col("m", "And in money", "money"));
        cols.extend([col("fall", "If MCX falls", "fine"), col("rise", "If MCX rises", "fine")]);
    }
    cols.extend([col("off", "Usual error", "percent"), col("plain", "Error of a plain average", "percent"), col("fix", "Correction in use", "ratio")]);
    let mut s = Sheet::new(cols);
    let first = cx.first_day().max(cx.today - 730);
    // Up to yesterday: today is not over, and is the first day ahead.
    let n = (cx.today - first).max(0) as usize;
    if n < 14 || cx.bills.len() < 5 {
        return s.not_yet("It needs two weeks of sales and five bills.");
    }
    let (mut main, mut money) = (vec![0.0f64; n], vec![0.0f64; n]);
    for b in &cx.bills {
        if let Some(i) = usize::try_from(b.day - first).ok().filter(|i| *i < n) {
            main[i] += cx.profit_of(b) as f64;
            money[i] += b.paise_profit as f64;
        }
    }
    // How a week's fall or rise of MCX has gone with the sales (price_moves, 7 days).
    let moves = cx.row("price_moves", "7");
    let by = |k: &str, days: &str| moves.map_or(1.0, |d| drawn(num(d, k), num(d, days)));
    let (fall, rise) = (by("fell", "nf"), by("rose", "nr"));
    let (y, m, d) = ymd_of_day(cx.today);
    let next = if m == 12 { format!("{:04}-01-01", y + 1) } else { format!("{y:04}-{:02}-01", m + 1) };
    let left = day_number(&next).map_or(1, |x| x - cx.today) as usize;
    let begun = cx.today - d as i32 + 1;
    let sofar = |of: fn(&Cx, &Bill) -> i64| cx.bills.iter().filter(|b| (begun..cx.today).contains(&b.day)).map(|b| of(cx, b)).sum::<i64>();
    let (made, made_money) = (sofar(|cx, b| cx.profit_of(b)), sofar(|_, b| b.paise_profit));
    let mut week = Ahead::default();
    let mut month = Ahead::default();
    for (key, name, days) in [("1", "Today", 1usize), ("7", "Next 7 days", 7), ("30", "Next 30 days", 30), ("month", "This month, whole", left)] {
        // The month's rest is corrected by how predictions of about as many days did.
        let (fix, wide) = ErrorStat::factors(cx.errors.get(&format!("profit_forecast:{}", if key == "month" { if left > 15 { 30 } else { 7 } } else { days })));
        let f = ahead(&main, days, wide);
        let whole = key == "month";
        let add = |v: f64, had: i64| (v + if whole { had as f64 } else { 0.0 }).round() as i64;
        let mut d = doc! {"t": name, "v": add(f.v * fix, made), "lo": add(f.lo * fix, made), "hi": add(f.hi * fix, made), "raw": add(f.v, made), "p": add(f.plain, made), "fix": r2(fix)};
        if !cx.imit {
            d.insert("m", add(ahead(&money, days, 1.0).v, made_money));
            if moves.is_some() {
                d.insert("fall", add(f.v * fix * fall, made));
                d.insert("rise", add(f.v * fix * rise, made));
            }
        }
        if let Some(t) = f.test {
            d.insert("off", bps(t.err));
            d.insert("plain", bps(t.plain));
            if !whole {
                s.tests.push(t);
            }
        }
        match key {
            "7" => week = f,
            "30" => month = f,
            _ => {}
        }
        let (lo, hi) = (num(&d, "lo") as i64, num(&d, "hi") as i64);
        if key != "1" {
            let head = |note: &str| fact(name, num(&d, "v") as i64, cx.main_kind(), note);
            s.facts.push(if whole { head("{0} until yesterday").with(made, cx.main_kind()) } else { head("between {0} and {1}").with(lo, cx.main_kind()).with(hi, cx.main_kind()) });
        }
        s.row(key, d);
    }
    // The last 12 weeks as they were and the next 4 as expected, in blocks of 7 days that end yesterday.
    let blocks = (n / 7).min(12);
    if blocks >= 2 {
        let was: Vec<f64> = (0..blocks).map(|k| main[n - 7 * (blocks - k)..n - 7 * (blocks - k - 1)].iter().sum()).collect();
        let later = ((month.v - week.v) * 7.0 / 23.0).max(0.0);
        let next = [week.v, later, later, later];
        let spread = |x: f64, edge: f64| if week.v > 0.0 { x * edge / week.v } else { edge };
        let gap = |k: usize| (0..k).map(|_| None).collect::<Vec<Option<f64>>>();
        let line = |f: &dyn Fn(f64) -> f64| gap(blocks).into_iter().chain(next.iter().map(|x| Some(f(*x)))).collect::<Vec<_>>();
        s.chart = Some(Chart {
            title: "Profit by week: the last ones, and the next four".into(),
            x: "date",
            kind: cx.main_kind(),
            xs: (0..blocks + 4).map(|k| day_string(cx.today + 7 * (k as i32 - blocks as i32))).collect(),
            series: vec![
                Series { name: "Profit".into(), values: was.into_iter().map(Some).chain(gap(4)).collect(), bars: true, dashed: false },
                Series { name: "Expected".into(), values: line(&|x| x), dashed: true, bars: false },
            ],
            band: Some((line(&|x| spread(x, week.lo)), line(&|x| spread(x, week.hi)))),
            zero: true,
        });
    }
    s
}

// ---------- the customers ahead ----------

/// WEEK is how many days a customer's chance is for.
const WEEK: i32 = 7;

/// Habits is how customers come back, learned from every pause between two purchases of one customer up to a day.
struct Habits {
    /// everybody's usual pause, in days
    usual: f64,
    /// each pause against its customer's own usual one, and the pauses still going on, both sorted
    pauses: Vec<f64>,
    going: Vec<f64>,
    /// the pause before a second purchase, and the days since the first of those who bought once, sorted
    seconds: Vec<f64>,
    once: Vec<f64>,
}

/// above is how many of a sorted list lie above a value.
fn above(sorted: &[f64], x: f64) -> f64 {
    (sorted.len() - sorted.partition_point(|v| *v <= x)) as f64
}

impl Habits {
    /// own is a customer's usual pause, begun at everybody's while its own are few.
    fn own(&self, gaps: &[f64]) -> f64 {
        ((gaps.iter().map(|g| g.ln()).sum::<f64>() + self.usual.ln()) / (gaps.len() as f64 + 1.0)).exp()
    }

    /// learn takes the purchases before a day.
    fn learn(cx: &Cx, asof: i32) -> Option<Habits> {
        let days = |p: &Party| p.days[..p.days.partition_point(|d| *d < asof)].to_vec();
        let gaps = |d: &[i32]| d.windows(2).map(|w| f64::from(w[1] - w[0])).collect::<Vec<f64>>();
        let known: Vec<Vec<i32>> = cx.parties.iter().map(days).filter(|d| !d.is_empty()).collect();
        let all: Vec<f64> = known.iter().flat_map(|d| gaps(d)).collect();
        if all.len() < 5 {
            return None;
        }
        let mut h = Habits { usual: median(all).max(1.0), pauses: Vec::new(), going: Vec::new(), seconds: Vec::new(), once: Vec::new() };
        for d in &known {
            let since = f64::from(asof - d[d.len() - 1]);
            let g = gaps(d);
            if let Some(first) = g.first() {
                h.seconds.push(*first);
                let u = h.own(&g);
                h.pauses.extend(g.iter().map(|x| x / u));
                h.going.push(since / u);
            } else {
                h.once.push(since);
            }
        }
        for list in [&mut h.pauses, &mut h.going, &mut h.seconds, &mut h.once] {
            list.sort_by(f64::total_cmp);
        }
        Some(h)
    }

    /// chance is how likely a customer buys on one of the next days, by its purchases before a day.
    fn chance(&self, days: &[i32], asof: i32, next: i32) -> f64 {
        let gaps: Vec<f64> = days.windows(2).map(|w| f64::from(w[1] - w[0])).collect();
        // It has not bought for so many days; the pause would end within the next ones.
        let since = f64::from(asof - days[days.len() - 1]) - 1.0;
        let until = since + f64::from(next);
        let within = |list: &[f64], a: f64, b: f64| above(list, a) - above(list, b);
        if gaps.is_empty() {
            let plain = 0.5 * (1.0 - (-f64::from(next) / (self.usual + since)).exp());
            return (within(&self.seconds, since, until) + PULL * plain) / (above(&self.seconds, since) + above(&self.once, since) + PULL);
        }
        let u = self.own(&gaps);
        // A silence far beyond the usual makes a purchase less likely by the day.
        let plain = 1.0 - (-f64::from(next) / (u + since)).exp();
        let (a, b) = (since / u, until / u);
        let shop = (within(&self.pauses, a, b) + PULL * plain) / (above(&self.pauses, a) + above(&self.going, a) + PULL);
        let mut own = gaps;
        own.sort_by(f64::total_cmp);
        (within(&own, since, until) + PULL * shop) / (above(&own, since) + PULL)
    }
}

/// PULL is how many of everybody's stand beside a customer's own.
const PULL: f64 = 3.0;

fn customer_forecast(cx: &Cx) -> Sheet {
    let mut cols = vec![col("cus", "Customer", "customer"), col("way", "In 7 days", "status"), col("now", "Chance", "chance")];
    if !cx.sym.is_empty() {
        cols.extend([col("fall", "If MCX falls", "chance"), col("rise", "If MCX rises", "chance"), col("lean", "Buys more", "status")]);
    }
    cols.extend([
        col("usual", "Usual purchase", cx.main_kind()),
        col("exp", "Expected", cx.main_kind()),
        col("trend", "Its bills are", "status"),
        col("since", "Last bought, days ago", "days"),
        col("gap", "Usual gap", "days"),
        col("why", "Why", "note"),
    ]);
    let mut s = Sheet::new(cols);
    let Some(h) = Habits::learn(cx, cx.today) else { return s.not_yet("It needs five times that a customer came back.") };
    let before = |p: &Party, day: i32| p.days[..p.days.partition_point(|d| *d < day)].to_vec();
    // Tried on the last 12 weeks: each week's chances from what was known before it, against who came.
    let (mut said, mut plain, mut came): (Vec<f64>, Vec<f64>, Vec<f64>) = Default::default();
    for k in 1..=12 {
        let asof = cx.today - WEEK * k;
        let Some(h) = Habits::learn(cx, asof) else { break };
        let known: Vec<(&Party, Vec<i32>)> = cx.parties.iter().map(|p| (p, before(p, asof))).filter(|x| !x.1.is_empty()).collect();
        // The plain guess: as many come as came the week before, whoever they are.
        let last = known.iter().filter(|x| x.1.last().is_some_and(|d| *d >= asof - WEEK)).count() as f64 / known.len().max(1) as f64;
        for (p, d) in known {
            said.push(h.chance(&d, asof, WEEK));
            plain.push(last);
            came.push(f64::from(u8::from(p.days.iter().any(|x| (asof..asof + WEEK).contains(x)))));
        }
    }
    let off = |v: &[f64]| (v.iter().zip(&came).map(|(p, c)| (p - c).powi(2)).sum::<f64>() / v.len().max(1) as f64).sqrt();
    let tries = said.len() as f64;
    let mut level = 1.0;
    if said.len() >= 10 {
        s.tests.push(Test { days: i64::from(WEEK), n: said.len(), err: off(&said), plain: off(&plain) });
        // The chances together should bring as many customers as came.
        level = (((came.iter().sum::<f64>() + 1.0) / (said.iter().sum::<f64>() + 1.0)).ln() * tries / (tries + 30.0)).exp().clamp(0.5, 2.0);
    }
    let (fix, _) = ErrorStat::factors(cx.errors.get(&format!("customer_forecast:{WEEK}")));
    let shop = cx.row("price_buying", "all");
    let now = cx.bucket(cx.today).unwrap_or("held");
    let share_now = plain.iter().take(cx.parties.len()).copied().next().unwrap_or(0.0);
    for p in &cx.parties {
        let days = before(p, cx.today);
        if days.is_empty() {
            continue;
        }
        let raw = (h.chance(&days, cx.today, WEEK) * level).min(0.97);
        let row = cx.row("repeat_customers", &p.key);
        // What MCX's last week does to it: the customer's own leaning, else the shop's (price_buying).
        let leaning = cx.row("price_buying", &p.key).or(shop);
        let by = |k: &str| leaning.map_or(1.0, |d| num(d, k)).clamp(0.4, 2.5);
        let at = |k: &str| bps((raw * fix * by(k)).clamp(0.0, 0.97));
        let chance = at(now);
        let since = cx.today - days[days.len() - 1];
        let habit = cx.row("behaviour", &p.key);
        let usual = row.map(|d| num(d, "usual")).filter(|v| *v > 0.0).or(habit.map(|d| num(d, "bill"))).unwrap_or(0.0);
        let mut d = doc! {"cus": &p.key, "way": if chance >= 6000 { "Likely" } else if chance >= 3000 { "Maybe" } else { "Unlikely" }, "now": chance, "raw": bps(raw), "p": bps(share_now), "usual": usual.round() as i64, "exp": (usual * chance as f64 / 10_000.0).round() as i64, "since": i64::from(since)};
        if leaning.is_some() {
            d.insert("fall", at("fell"));
            d.insert("rise", at("rose"));
        }
        if let Some(l) = cx.row("price_buying", &p.key).and_then(|x| x.get_str("lean").ok()).filter(|l| l.starts_with("When")) {
            d.insert("lean", l);
        }
        if let Some(way) = habit.and_then(|x| x.get_str("way").ok()) {
            d.insert("trend", way);
        }
        let why = match row {
            Some(r) => {
                d.insert("gap", num(r, "gap") as i64);
                match r.get_str("st").unwrap_or_default() {
                    "Expected now" | "Expected soon" => "Its usual gap is up about now",
                    "Late" => "Later than its usual gap",
                    "Gone quiet" => "Has not come for three times its usual gap",
                    _ => "Bought within its usual gap",
                }
            }
            None => "Bought once so far",
        };
        d.insert("why", why);
        s.row(&p.key, d);
    }
    if s.rows.is_empty() {
        return s.not_yet("It needs five times that a customer came back.");
    }
    s.rows.sort_by(|a, b| num(&b.1, "now").total_cmp(&num(&a.1, "now")).then(num(&b.1, "exp").total_cmp(&num(&a.1, "exp"))).then(a.0.cmp(&b.0)));
    let expect = |k: &str| s.rows.iter().map(|(_, d)| num(d, "usual") * num(d, k) / 10_000.0).sum::<f64>().round() as i64;
    let mut facts = vec![
        fact("Customers expected", (s.rows.iter().map(|(_, d)| num(d, "now")).sum::<f64>() / 1000.0).round() / 10.0, "decimal", format!("of {} in the next 7 days", s.rows.len())),
        fact("They would buy", expect("now"), cx.main_kind(), "in the next 7 days"),
    ];
    if shop.is_some() {
        // MCX's last week is one of the two already, or neither.
        let like = |was: &str| if now == was { "as in the last 7 days" } else { "" };
        facts.push(fact("If MCX falls 2%", expect("fall"), cx.main_kind(), like("fell")));
        facts.push(fact("If MCX rises 2%", expect("rise"), cx.main_kind(), like("rose")));
    }
    if let Some(x) = cx.price.as_ref().and_then(|o| o.ahead.iter().find(|x| x.steps == 5)) {
        let v = bps(x.price / x.from - 1.0);
        facts.push(fact("MCX forecast, 5 trading days", v, "move", if x.beats { "from the price forecast" } else if v == 0 { "no change is still the best guess" } else { "from the news alone" }));
    }
    s.facts = facts;
    s
}

// ---------- the refills ahead ----------

/// Tally counts how often someone came for a refill.
#[derive(Default, Clone, Copy)]
struct Tally {
    n: f64,
    came: f64,
}

impl Tally {
    fn add(&mut self, came: bool) {
        self.n += 1.0;
        self.came += f64::from(u8::from(came));
    }
    /// rate is that share, begun at another one while it is seldom seen.
    fn rate(self, from: f64) -> f64 {
        (self.came + PULL * from) / (self.n + PULL)
    }
}

fn refill_forecast(cx: &Cx) -> Sheet {
    let mut s = Sheet::new(vec![
        col("pro", "Product", "product"),
        col("touch", "Purity", "percent"),
        col("st", "Stock", "status"),
        col("cus", "Customer", "customer"),
        col("way", "In 14 days", "status"),
        col("now", "Chance", "chance"),
        col("wt", "Would take", cx.main_kind()),
        col("n", "Times it bought it", "count"),
        col("last", "Bought it last", "date"),
        col("wait", "Usually after", "days"),
    ]);
    // Every past refill in order: each chance is said from the ones whose 14 days were over by then, and then learned.
    let list = chances(cx);
    let (mut all, mut by, mut pair) = (Tally::default(), HashMap::<usize, Tally>::new(), HashMap::<(usize, usize), Tally>::new());
    let (mut said, mut plain, mut came): (Vec<f64>, Vec<f64>, Vec<f64>) = Default::default();
    let rate = |all: &Tally, by: &HashMap<usize, Tally>, pair: &HashMap<(usize, usize), Tally>, party: usize, shelf: usize| {
        let shop = all.rate(0.3);
        let mine = by.get(&party).copied().unwrap_or_default().rate(shop);
        (pair.get(&(party, shelf)).copied().unwrap_or_default().rate(mine), shop)
    };
    let mut learned = 0usize;
    for c in &list {
        while list[learned].day + AFTER <= c.day {
            let x = &list[learned];
            all.add(x.wait.is_some());
            by.entry(x.party).or_default().add(x.wait.is_some());
            pair.entry((x.party, x.shelf)).or_default().add(x.wait.is_some());
            learned += 1;
        }
        if all.n >= 3.0 {
            let (p, shop) = rate(&all, &by, &pair, c.party, c.shelf);
            said.push(p);
            plain.push(shop);
            came.push(f64::from(u8::from(c.wait.is_some())));
        }
    }
    for x in &list[learned..] {
        all.add(x.wait.is_some());
        by.entry(x.party).or_default().add(x.wait.is_some());
        pair.entry((x.party, x.shelf)).or_default().add(x.wait.is_some());
    }
    if said.len() >= 10 {
        let off = |v: &[f64]| (v.iter().zip(&came).map(|(p, c)| (p - c).powi(2)).sum::<f64>() / v.len() as f64).sqrt();
        s.tests.push(Test { days: i64::from(AFTER), n: said.len(), err: off(&said), plain: off(&plain) });
    }
    let (fix, _) = ErrorStat::factors(cx.errors.get(&format!("refill_forecast:{AFTER}")));
    let mut best: Vec<(f64, usize)> = Vec::new();
    let mut waiting: HashSet<usize> = HashSet::new();
    for (i, (f, sold)) in cx.shelves.iter().zip(&cx.sold).enumerate() {
        let filled = f.refills.last().map(|r| r.day).filter(|d| cx.today - d < AFTER);
        let usual_days = f64::from((cx.today - sold.first().map_or(cx.today, |x| x.day)).max(28));
        // What is left in what the metal is counted by; how long it lasts at the shelf's own pace.
        let left = f.left.filter(|_| !cx.imit).map(|w| w as f64 * f.touch as f64 / 10_000.0);
        let pace = sold.iter().map(|x| x.main as f64).sum::<f64>() / usual_days;
        let low = left.is_some_and(|l| pace > 0.0 && l / pace < f64::from(AFTER));
        let st = if f.empty_since.is_some() {
            "Out of stock"
        } else if filled.is_some() {
            "Just filled"
        } else if low {
            "Running low"
        } else {
            continue;
        };
        let mut buyers: BTreeMap<usize, Vec<&moves::Sale>> = BTreeMap::new();
        for x in sold.iter().filter(|x| x.party != NONE) {
            buyers.entry(x.party).or_default().push(x);
        }
        let mut rows: Vec<(f64, usize, Document)> = Vec::new();
        for (p, list) in buyers {
            let party = &cx.parties[p];
            let last = list.iter().map(|x| x.day).max().unwrap_or(0);
            // It came for this refill already.
            if filled.is_some_and(|d| last >= d) {
                continue;
            }
            let (mut chance, shop) = rate(&all, &by, &pair, p, i);
            match cx.row("repeat_customers", &party.key).and_then(|d| d.get_str("st").ok()) {
                Some("Gone quiet") => chance *= 0.3,
                Some("Late") => chance *= 0.8,
                _ => {}
            }
            // Of a refill some days ago only the days left count.
            let part = filled.map_or(1.0, |d| 1.0 - f64::from(cx.today - d) / f64::from(AFTER));
            let raw = chance * part;
            let now = bps((raw * fix).clamp(0.0, 0.97));
            let mut per_day: BTreeMap<i32, i64> = BTreeMap::new();
            for x in &list {
                *per_day.entry(x.day).or_default() += x.main;
            }
            let wt = median(per_day.values().map(|v| *v as f64).collect());
            let mut d = doc! {"pro": &cx.book().products[f.product].id, "st": st, "cus": &party.key, "way": if now >= 6000 { "Likely" } else if now >= 3000 { "Maybe" } else { "Unlikely" }, "now": now, "raw": bps(raw), "p": bps(shop * part), "wt": wt.round() as i64, "n": per_day.len() as i64, "last": day_string(last)};
            if f.touch > 0 {
                d.insert("touch", f.touch);
            }
            if let Some(w) = cx.row("refill_buyers", &party.key).and_then(|x| x.get_i64("wait").ok()) {
                d.insert("wait", w);
            }
            if let Some(x) = filled {
                d.insert("due", day_string(x + AFTER - 1));
            }
            rows.push((now as f64 / 10_000.0 * wt, p, d));
        }
        rows.sort_by(|a, b| num(&b.2, "now").total_cmp(&num(&a.2, "now")).then(b.0.total_cmp(&a.0)).then(a.1.cmp(&b.1)));
        if f.empty_since.is_some() {
            best.push((rows.iter().map(|x| x.0).sum(), i));
        }
        for (_, p, d) in rows.into_iter().take(5) {
            if num(&d, "now") >= 5000.0 {
                waiting.insert(p);
            }
            let key = format!("{}|{}|{}", cx.parties[p].key, cx.book().products[f.product].id, f.touch);
            s.row(key, d);
        }
    }
    if s.rows.is_empty() {
        return s.not_yet("Nothing that customers have bought before is out of stock, running low or just filled again.");
    }
    s.rows.sort_by(|a, b| num(&b.1, "now").total_cmp(&num(&a.1, "now")).then(num(&b.1, "wt").total_cmp(&num(&a.1, "wt"))).then(a.0.cmp(&b.0)));
    if let Some((v, i)) = best.into_iter().filter(|x| x.0 > 0.0).max_by(|a, b| a.0.total_cmp(&b.0)) {
        let f = &cx.shelves[i];
        let first = |note: &str| fact("Fill this first", cx.book().products[f.product].id.clone(), "product", note).with(v.round() as i64, cx.main_kind());
        s.facts.push(if f.touch > 0 { first("at {1} purity, about {0} in 14 days").with(f.touch, "percent") } else { first("about {0} in 14 days") });
    }
    s.facts.push(fact("Customers waiting", waiting.len() as i64, "count", "more likely to buy than not"));
    s.facts.push(fact("Come for a refill", bps(all.rate(0.3)), "chance", format!("{} of {} times so far", all.came, all.n)));
    s
}

// ---------- MCX's price ahead ----------

/// Step is where MCX may close a number of trading days ahead.
#[derive(Clone, Copy)]
pub struct Step {
    pub steps: usize,
    pub day: i32,
    /// the last close it starts from, the price expected and its range, paise a kilogram
    pub from: f64,
    pub price: f64,
    pub lo: f64,
    pub hi: f64,
    /// how it did on the past: how often it was tried, its usual error, that of "no change", and how often its way was
    /// the price's
    pub n: usize,
    pub err: f64,
    pub plain: f64,
    pub right: f64,
    /// whether it did better than "no change"; if not, no change is what it says
    pub beats: bool,
    /// the usual size of a move over so many days
    pub usual: f64,
}

/// Outlook is what is expected of a contract, the same for every company.
#[derive(Default)]
pub struct Outlook {
    pub ahead: Vec<Step>,
    errors: HashMap<String, ErrorStat>,
    /// the closes it was made from, oldest first
    closes: Vec<(i32, f64)>,
    /// what the headlines since the last close point to for the next day, in percent, and how many they were
    news: f64,
    headlines: usize,
}

static OUTLOOKS: LazyLock<DashMap<String, (Instant, Arc<Outlook>)>> = LazyLock::new(DashMap::new);
/// The trading days ahead that are forecast: the next, a week and a month of them.
const STEPS: [(usize, &str); 3] = [(1, "Next trading day"), (5, "5 trading days"), (21, "21 trading days")];

/// closed says whether MCX's price of a day is final: the day is over, or its session is.
fn closed(day: i32) -> bool {
    day < today_number() || calendar::mcx_session(day).is_some_and(|(_, to)| now().ms() >= to)
}

/// outlook is a contract's forecast: from RAM for half an hour (the news of each hour moves it a little).
pub async fn outlook(a: &A, sym: &str) -> Arc<Outlook> {
    if let Some(o) = OUTLOOKS.get(sym).filter(|o| o.0.elapsed() < STANDS).map(|o| o.1.clone()) {
        return o;
    }
    let o = Arc::new(foresee(a, sym).await);
    OUTLOOKS.insert(sym.to_string(), (Instant::now(), o.clone()));
    o
}

/// PriceWay is what one way of reading the past closes says of the move ahead: a slope times what it looks at, the slope
/// learned from the days before.
#[derive(Default, Clone, Copy)]
struct PriceWay {
    xy: f64,
    xx: f64,
    n: f64,
    /// how far off it was, squared, on the days it was tried
    off: f64,
}

/// PRICE_WAYS is how many there are: the slow drift of the last 60 days, the move of the last week and of the last month
/// (it goes on, or turns, as the slope says), and how far the price stands from its 20 days' average.
const PRICE_WAYS: usize = 4;

/// looks are what each way looks at on a day, in logarithms of the price (p, oldest first).
fn looks(p: &[f64], t: usize, steps: usize) -> [f64; PRICE_WAYS] {
    let mean = p[t - 19..=t].iter().sum::<f64>() / 20.0;
    [(p[t] - p[t - 60]) / 60.0 * steps as f64, p[t] - p[t - 5], p[t] - p[t - 20], mean - p[t]]
}

/// price_ahead walks the closes and gives the move expected over the next trading days, its range and how it did. Every
/// way starts at "no change" and has to earn its say: one that was no better than that on the days before has none.
fn price_ahead(p: &[f64], steps: usize) -> Option<(f64, f64, f64, Step)> {
    const LOOK: usize = 60;
    let n = p.len();
    if n < LOOK + steps + 30 {
        return None;
    }
    let mut ways = [PriceWay::default(); PRICE_WAYS];
    let mut none = 0.0;
    let mut tried = 0.0;
    let said = |w: &PriceWay, x: f64| if w.n >= 20.0 { w.xy / (w.xx * (1.0 + 20.0 / w.n)).max(1e-12) * x } else { 0.0 };
    let mix = |ways: &[PriceWay; PRICE_WAYS], none: f64, x: &[f64; PRICE_WAYS]| {
        let say: Vec<f64> = ways.iter().map(|w| if none > 0.0 { (1.0 - w.off / none).max(0.0) } else { 0.0 }).collect();
        let all: f64 = say.iter().sum();
        if all <= 0.0 { 0.0 } else { ways.iter().zip(x).zip(&say).map(|((w, x), k)| said(w, *x) * k).sum::<f64>() / all }
    };
    let mut made: Vec<([f64; PRICE_WAYS], [f64; PRICE_WAYS])> = Vec::new();
    let (mut misses, mut moves): (Vec<f64>, Vec<f64>) = Default::default();
    let (mut err, mut plain, mut right, mut told) = (0.0, 0.0, 0usize, 0usize);
    for t in LOOK..n {
        // The day whose move is known by now teaches each way its slope, and shows how far off it was.
        if let Some(i) = (t - LOOK).checked_sub(steps) {
            let came = p[t] - p[t - steps];
            let (x, guess) = made[i];
            for k in 0..PRICE_WAYS {
                ways[k].off += (guess[k] - came).powi(2);
                ways[k].xy += x[k] * came;
                ways[k].xx += x[k] * x[k];
                ways[k].n += 1.0;
            }
            none += came * came;
            tried += 1.0;
        }
        let x = looks(p, t, steps);
        let m = if tried >= 30.0 { mix(&ways, none, &x) } else { 0.0 };
        made.push((x, std::array::from_fn(|k| said(&ways[k], x[k]))));
        if t + steps < n && tried >= 30.0 {
            let came = p[t + steps] - p[t];
            misses.push(came - m);
            moves.push(came.abs());
            err += (came - m).abs();
            plain += came.abs();
            if m.abs() > 1e-5 {
                told += 1;
                right += usize::from((m > 0.0) == (came > 0.0));
            }
        }
    }
    let count = misses.len();
    if count < 10 {
        return None;
    }
    let m = mix(&ways, none, &looks(p, n - 1, steps));
    let beats = err < plain * 0.995 && count >= 40;
    let mut sorted: Vec<f64> = if beats { misses } else { (0..n - steps).map(|t| p[t + steps] - p[t]).collect() };
    sorted.sort_by(f64::total_cmp);
    let usual = moves.iter().sum::<f64>() / count as f64;
    let k = count as f64;
    let step = Step { steps, day: 0, from: 0.0, price: 0.0, lo: 0.0, hi: 0.0, n: count, err: if beats { err / k } else { plain / k }, plain: plain / k, right: if told > 0 { right as f64 / told as f64 } else { 0.0 }, beats, usual };
    Some((if beats { m } else { 0.0 }, quantile(&sorted, 0.1), quantile(&sorted, 0.9), step))
}

/// foresee makes a contract's outlook from its closes and the news since the last one.
async fn foresee(a: &A, sym: &str) -> Outlook {
    let today = today_number();
    let closes: Vec<(i32, f64)> = mcx_closes(a, sym, today - 800).await.into_iter().filter(|(d, _)| closed(*d) && (!matches!(calendar::weekday(*d), 0 | 6) || calendar::is_trading_day(*d))).map(|(d, c)| (d, c as f64)).collect();
    let mut out = Outlook { errors: settle(a, None, sym, today, |m, _, _, due| (m == "price_forecast").then(|| closes.iter().find(|c| c.0 == due).map(|c| c.1 as i64)).flatten()).await.unwrap_or_default(), ..Default::default() };
    let Some(&(base, from)) = closes.last() else { return out };
    let p: Vec<f64> = closes.iter().map(|c| c.1.ln()).collect();
    // What the headlines since that close point to, as far as such scores came true before (news.rs slope).
    let lines = news::headlines(a, base, today, 3000).await;
    let mut tilt: HashMap<usize, f64> = HashMap::new();
    for (steps, frame) in [(1usize, ""), (5, "7d")] {
        let m = news::model(a, sym, frame).await;
        if !lines.is_empty() && m.checked >= 20 {
            let score = lines.iter().map(|h| m.score(&h.words)).sum::<f64>() / lines.len() as f64;
            tilt.insert(steps, (score * m.slope).clamp(-m.usual / 2.0, m.usual / 2.0));
        }
    }
    out.news = tilt.get(&1).copied().unwrap_or(0.0);
    out.headlines = lines.len();
    for (steps, _) in STEPS {
        let Some((m, lo, hi, mut s)) = price_ahead(&p, steps) else { continue };
        let m = m + tilt.get(&steps).copied().unwrap_or(0.0) / 100.0;
        let (_, wide) = ErrorStat::factors(out.errors.get(&format!("price_forecast:{steps}")));
        s.day = calendar::trading_day(base + 1, steps);
        s.from = from;
        s.price = from * m.exp();
        (s.lo, s.hi) = (from * (m + lo * wide).exp(), from * (m + hi * wide).exp());
        out.ahead.push(s);
    }
    out.closes = closes;
    out
}

/// market_daily makes both contracts' outlooks anew after the morning's reading, and writes what they say down: one
/// prediction a close, however many days (a weekend) it stands.
pub async fn market_daily(a: &A) {
    for sym in ["GOLD", "SILVER"] {
        OUTLOOKS.remove(sym);
        let o = outlook(a, sym).await;
        let Some(&(base, _)) = o.closes.last() else { continue };
        let list: Vec<Said> = o
            .ahead
            .iter()
            .map(|s| Said { method: "price_forecast", days: s.steps as i64, key: String::new(), slot: day_string(base), made: base, due: s.day, v: s.price.round() as i64, lo: s.lo.round() as i64, hi: s.hi.round() as i64, raw: s.price.round() as i64, plain: s.from.round() as i64 })
            .collect();
        if let Err(e) = write(a, None, sym, &list).await {
            tracing::warn!("price forecast: keeping {sym}'s: {e}");
        }
    }
}

/// price_sheet is a contract's outlook as a sheet.
pub async fn price_sheet(a: &A, sym: &str) -> Sheet {
    let unit = mcx_unit(sym);
    let mut s = Sheet::new(vec![
        col("t", "Time ahead", "text"),
        col("day", "Trading day", "date"),
        col("way", "Points to", "status"),
        col("v", "Close expected", "price"),
        col("d", "Expected move", "move"),
        col("lo", "At least", "price"),
        col("hi", "At most", "price"),
        col("off", "Usual error", "percent"),
        col("plain", "Error if nothing changed", "percent"),
        col("right", "Way was right", "percent"),
        col("n", "Times tried", "count"),
    ]);
    let o = outlook(a, sym).await;
    let Some(&(base, from)) = o.closes.last() else { return s.not_yet("MCX's prices have not been read yet.") };
    if o.ahead.is_empty() {
        return s.not_yet("It needs about 100 trading days of MCX's prices.");
    }
    let rs = |x: f64| mcx_rupees(sym, x);
    for (x, (_, name)) in o.ahead.iter().filter_map(|x| STEPS.iter().find(|s| s.0 == x.steps).map(|s| (x, s))) {
        let m = (x.price / x.from).ln();
        let mut d = doc! {"t": *name, "day": day_string(x.day), "way": if m.abs() < x.usual * 0.1 { "No clear way" } else if m > 0.0 { "Rising" } else { "Falling" }, "v": rs(x.price), "d": bps(x.price / x.from - 1.0), "lo": rs(x.lo), "hi": rs(x.hi), "off": bps(x.err), "plain": bps(x.plain), "n": x.n as i64};
        if x.right > 0.0 {
            d.insert("right", bps(x.right));
        }
        s.row(x.steps.to_string(), d);
    }
    s.facts.push(fact("Last close", rs(from), "price", format!("{unit}, {}", day_words(base))));
    let best = o.ahead.iter().filter(|x| x.beats).count();
    s.facts.push(fact("Better than \"no change\"", format!("{best} of {}", o.ahead.len()), "text", if best == 0 { "the past closes foretold nothing: only the news moves the forecast" } else { "time frames in which the past closes foretold the next ones" }));
    s.facts.push(fact("News since the close", (o.news * 1000.0).round() / 1000.0, "score", format!("{}, the next day", counted(o.headlines, "headline", "headlines"))));
    // The last 60 closes and the way ahead, drawn straight between the days forecast.
    let past = &o.closes[o.closes.len().saturating_sub(60)..];
    let last = o.ahead.last().map_or(0, |x| x.steps);
    let mut xs: Vec<String> = past.iter().map(|c| day_string(c.0)).collect();
    let mut was: Vec<Option<f64>> = past.iter().map(|c| Some(rs(c.1))).collect();
    let blank = || vec![None; past.len().saturating_sub(1)];
    let (mut next, mut lo, mut hi) = (blank(), blank(), blank());
    for line in [&mut next, &mut lo, &mut hi] {
        line.push(Some(rs(from)));
    }
    let mut at = (0usize, from, from, from);
    for x in &o.ahead {
        for k in at.0 + 1..=x.steps {
            let part = (k - at.0) as f64 / (x.steps - at.0) as f64;
            let way = |a: f64, b: f64| Some(rs(a + (b - a) * part));
            xs.push(day_string(calendar::trading_day(base + 1, k)));
            was.push(None);
            next.push(way(at.1, x.price));
            lo.push(way(at.2, x.lo));
            hi.push(way(at.3, x.hi));
        }
        at = (x.steps, x.price, x.lo, x.hi);
    }
    s.chart = Some(Chart {
        title: format!("MCX {} and the next {last} trading days, {unit}", if sym == "GOLD" { "gold" } else { "silver" }),
        xs,
        x: "date",
        kind: "price",
        series: vec![Series { name: "Day's close".into(), values: was, ..Default::default() }, Series { name: "Expected".into(), values: next, dashed: true, bars: false }],
        band: Some((lo, hi)),
        zero: false,
    });
    s
}

/// day_words writes a day as 21 Dec 2026.
fn day_words(day: i32) -> String {
    let (_, _, d) = ymd_of_day(day);
    format!("{d} {}", month_words(&day_string(day)[..7]))
}

// ---------- the errors ----------

fn errors(cx: &Cx) -> Sheet {
    let mut s = Sheet::new(vec![
        col("what", "Prediction", "text"),
        col("t", "Time ahead", "text"),
        col("tn", "Tried on the past", "count"),
        col("te", "Error then", "percent"),
        col("tp", "A plain guess then", "percent"),
        col("n", "Judged since", "count"),
        col("hit", "Right", "percent"),
        col("e", "Error since", "percent"),
        col("p", "A plain guess since", "percent"),
        col("fix", "Correction in use", "ratio"),
        col("wide", "Range made wider", "ratio"),
        col("wait", "Waiting for their day", "count"),
    ]);
    const ALL: [(&str, &str, i64, &str); 8] = [
        ("profit_forecast", "Profit forecast", 1, "The day"),
        ("profit_forecast", "Profit forecast", 7, "7 days"),
        ("profit_forecast", "Profit forecast", 30, "30 days"),
        ("customer_forecast", "Customer forecast", 7, "7 days"),
        ("refill_forecast", "Refill forecast", 14, "14 days"),
        ("price_forecast", "Price forecast", 1, "Next trading day"),
        ("price_forecast", "Price forecast", 5, "5 trading days"),
        ("price_forecast", "Price forecast", 21, "21 trading days"),
    ];
    let (mut judged, mut right, mut waiting) = (0usize, 0usize, 0i64);
    for (method, name, days, t) in ALL {
        let key = format!("{method}:{days}");
        let market = method == "price_forecast";
        let stat = if market { cx.price.as_ref().and_then(|o| o.errors.get(&key)) } else { cx.errors.get(&key) };
        let test = if market {
            cx.price.as_ref().and_then(|o| o.ahead.iter().find(|x| x.steps as i64 == days)).map(|x| Test { days, n: x.n, err: x.err, plain: x.plain })
        } else {
            cx.tests(method).iter().find(|x| x.days == days).copied()
        };
        if stat.is_none() && test.is_none() {
            continue;
        }
        let mut d = doc! {"what": name, "t": t};
        if let Some(x) = test {
            d.insert("tn", x.n as i64);
            d.insert("te", bps(x.err));
            d.insert("tp", bps(x.plain));
        }
        if let Some(x) = stat {
            d.insert("wait", x.waiting);
            waiting += x.waiting;
            if x.n > 0 {
                judged += x.n;
                right += x.hits;
                d.insert("n", x.n as i64);
                d.insert("hit", share(x.hits as f64, x.n as f64));
                d.insert("e", bps(x.err));
                d.insert("p", bps(x.plain));
                // A price is not multiplied: only its range is corrected.
                if !market {
                    d.insert("fix", r2(x.fix));
                }
                if !is_chance(method) {
                    d.insert("wide", r2(x.wide));
                }
            }
        }
        s.row(key, d);
    }
    if s.rows.is_empty() {
        return s.not_yet("Nothing has been predicted yet.");
    }
    s.facts.push(fact("Judged so far", judged as i64, "count", "in the last 180 days"));
    if judged > 0 {
        s.facts.push(fact("Right", share(right as f64, judged as f64), "percent", "within their range, or yes and no right"));
    }
    s.facts.push(fact("Waiting for their day", waiting, "count", "each is judged when its days are over"));
    let better = s.rows.iter().filter(|(_, d)| d.contains_key("te") && num(d, "te") < num(d, "tp")).count();
    let tried = s.rows.iter().filter(|(_, d)| d.contains_key("te")).count();
    if tried > 0 {
        s.facts.push(fact("Better than a plain guess", format!("{better} of {tried}"), "text", "tried on the days that have passed"));
    }
    // What was said of each week's profit, against what came.
    if let Some(points) = cx.errors.get("profit_forecast:7").map(|x| &x.points).filter(|p| p.len() >= 3) {
        let points = &points[points.len().saturating_sub(60)..];
        s.chart = Some(Chart {
            title: "Profit of 7 days: what was said, and what came".into(),
            xs: points.iter().map(|p| day_string(p.0)).collect(),
            x: "date",
            kind: cx.main_kind(),
            series: vec![Series { name: "What came".into(), values: points.iter().map(|p| Some(p.2)).collect(), ..Default::default() }, Series { name: "What was said".into(), values: points.iter().map(|p| Some(p.1)).collect(), dashed: true, bars: false }],
            band: None,
            zero: true,
        });
    }
    s
}
