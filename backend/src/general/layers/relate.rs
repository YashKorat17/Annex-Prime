//! The second layer: how what was gathered hangs together (v1.85), which is new data of its own. Each method here sets
//! two or more of the first layer's against each other: what a customer buys against what everybody does, a refill
//! against the sales after it, buying against MCX's price, news against what the price did next. The third layer reads
//! these rows to predict; see mod.rs for how they are run and kept.
//!
//! A shop's own numbers are small: a customer with three bills says little alone. So a customer's figure begins at the
//! whole shop's and is drawn to its own as its bills add up (PULL is how many of its own count as much as the shop's).

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};

use bson::{doc, Document};

use super::data::{month_of, topic_words};
use super::*;
use crate::general::board::corr_slope;
use crate::general::book::{day_string, ymd_of_day};
use crate::general::deepdive::{open_days, price_at};

const PULL: f64 = 3.0;
/// MAX_REFILLS is how many days a shelf was filled on are learnt from, the latest ones.
const MAX_REFILLS: usize = 100;

const fn rel(id: &'static str, name: &'static str, about: &'static str, needs: &'static [&'static str], run: fn(&Cx) -> Sheet) -> Method {
    Method { id, layer: Layer::Relations, name, about, needs, reads: &["customers"], priced: false, how: How::Own(run) }
}

pub static METHODS: &[Method] = &[
    rel("customer_taste", "Customer and category", "The category each customer goes for more than everyone does, and the product it takes of it.", &["customer_products", "top_categories"], customer_taste),
    rel("refill_effect", "Refill and sales", "What a product sells in the 14 days after it is filled again, against its usual 14 days.", &["stock_gaps", "top_products"], refill_effect),
    rel("refill_buyers", "Refill and customers", "Which customers come back when what they buy is filled again, and how many days they take.", &["stock_gaps", "customer_products"], refill_buyers),
    Method { priced: true, ..rel("price_moves", "MCX price and sales", "What you sell after MCX fell, held or rose, over 1 to 30 days: which move matters most.", &["prices", "market_days", "profit"], price_moves) },
    Method { priced: true, ..rel("price_buying", "MCX price and customers", "Who buys more after MCX fell in a week, who after it rose, and who at any price.", &["prices", "repeat_customers"], price_buying) },
    Method { priced: true, ..rel("hype_price", "Buying rush and price", "The days your customers bought twice as much as usual, and what MCX did in the 1 to 30 days after.", &["prices", "purchases"], hype_price) },
    Method { priced: true, ..rel("price_newcomers", "MCX price and new customers", "How many new customers came each month, and whether more come after MCX falls or rises.", &["prices", "repeat_customers"], price_newcomers) },
    Method { priced: true, reads: &[], how: How::Shared, ..rel("news_price", "News and price", "What each kind of news and each word was worth: the MCX move that came after it, from 1 hour to a week.", &["news", "prices"], data::none) },
];

/// strength names how sure a link is.
fn strength(strong: bool, fair: bool, seen: bool) -> &'static str {
    if strong {
        "Strong"
    } else if fair {
        "Fair"
    } else if seen {
        "Weak"
    } else {
        "Too few yet"
    }
}

fn rank(d: &Document) -> i64 {
    match d.get_str("link").unwrap_or_default() {
        "Strong" => 0,
        "Fair" => 1,
        "Weak" => 2,
        _ => 3,
    }
}

// ---------- customers and what they buy ----------

fn customer_taste(cx: &Cx) -> Sheet {
    let mut s = Sheet::new(vec![
        col("cus", "Customer", "customer"),
        col("cat", "Category", "name"),
        col("link", "How strong", "status"),
        col("sh", "Of its buying", "percent"),
        col("all", "Of everyone's buying", "percent"),
        col("x", "Against everyone", "ratio"),
        col("pro", "Product it takes most", "product"),
        col("p_sh", "Of that category", "percent"),
        col("n", "Bills", "count"),
    ]);
    #[derive(Default)]
    struct Taste {
        main: i64,
        bills: i64,
        products: HashMap<usize, i64>,
    }
    let mut by: HashMap<usize, HashMap<usize, Taste>> = HashMap::new();
    let mut cats: HashMap<usize, i64> = HashMap::new();
    let mut bills: Vec<f64> = Vec::new();
    for b in cx.bills.iter().filter(|b| b.party != NONE) {
        if b.sale {
            bills.push(b.main as f64);
        }
        let mut seen: Vec<usize> = Vec::new();
        for l in b.items.iter().filter(|l| l.cat != NONE && l.product != NONE) {
            *cats.entry(l.cat).or_default() += l.main;
            let t = by.entry(b.party).or_default().entry(l.cat).or_default();
            t.main += l.main;
            *t.products.entry(l.product).or_default() += l.main;
            if b.sale && !seen.contains(&l.cat) {
                seen.push(l.cat);
                t.bills += 1;
            }
        }
    }
    let all: i64 = cats.values().filter(|v| **v > 0).sum();
    if by.len() < 2 || cats.values().filter(|v| **v > 0).count() < 2 || all <= 0 {
        return s.not_yet("It needs two customers or more and two categories or more that sell.");
    }
    // As much of everybody's buying as two usual bills stands beside a customer's own.
    let pull = median(bills) * 2.0;
    let mut same = 0usize;
    let mut compared = 0usize;
    for (p, tastes) in &by {
        let key = &cx.parties[*p].key;
        let total: i64 = tastes.values().map(|t| t.main.max(0)).sum();
        if total <= 0 {
            continue;
        }
        let mut list: Vec<(&usize, &Taste)> = tastes.iter().filter(|(_, t)| t.main > 0).collect();
        list.sort_by_key(|(c, t)| (Reverse(t.main), **c));
        // Whether the product a customer buys most is also of the category it buys most (customer_products).
        if let Some(top) = cx.row("customer_products", key).and_then(|d| d.get_str("pro").ok()).and_then(|id| cx.book().by_product.get(id)) {
            compared += 1;
            same += usize::from(list.first().is_some_and(|x| *x.0 == cx.cat_of[*top]));
        }
        for (c, t) in list.into_iter().take(3) {
            let usual = cats[c].max(0) as f64 / all as f64;
            if usual <= 0.0 {
                continue;
            }
            let x = (t.main as f64 + pull * usual) / (total as f64 + pull) / usual;
            let mut d = doc! {"cus": key, "cat": &cx.cats[*c], "link": strength(x >= 1.5 && t.bills >= 3, x >= 1.2 && t.bills >= 2, t.bills >= 2), "sh": share(t.main as f64, total as f64), "all": bps(usual), "x": r2(x), "n": t.bills};
            if let Some((pro, v)) = t.products.iter().max_by_key(|x| (*x.1, Reverse(*x.0))) {
                d.insert("pro", &cx.book().products[*pro].id);
                d.insert("p_sh", share(*v as f64, t.main as f64).min(10_000));
            }
            s.row(format!("{key}|{}", cx.cats[*c].to_lowercase()), d);
        }
    }
    if s.rows.is_empty() {
        return s.not_yet("It needs two customers or more and two categories or more that sell.");
    }
    s.rows.sort_by(|a, b| rank(&a.1).cmp(&rank(&b.1)).then(num(&b.1, "x").total_cmp(&num(&a.1, "x"))).then(a.0.cmp(&b.0)));
    s.facts.push(fact("Strong links", s.rows.iter().filter(|(_, d)| rank(d) == 0).count() as i64, "count", "a customer who goes for a category far more than others"));
    if compared > 0 {
        s.facts.push(fact("Top product is of the top category", share(same as f64, compared as f64), "percent", format!("{same} of {compared} customers")));
    }
    if let Some((_, d)) = s.rows.first().filter(|(_, d)| rank(d) < 2) {
        s.facts.push(fact("Strongest", d.get_str("cus").unwrap_or_default(), "customer", "{0} · {1} everyone").with(d.get_str("cat").unwrap_or_default(), "name").with(num(d, "x"), "ratio"));
    }
    s
}

// ---------- refills ----------

/// AFTER is how many days after a refill its sales are counted.
pub const AFTER: i32 = 14;

fn refill_effect(cx: &Cx) -> Sheet {
    let mut s = Sheet::new(vec![
        col("pro", "Product", "product"),
        col("touch", "Purity", "percent"),
        col("link", "How strong", "status"),
        col("x", "After a refill, against usual", "ratio"),
        col("after", "Sold in the 14 days after", cx.main_kind()),
        col("usual", "Usual 14 days", cx.main_kind()),
        col("who", "Buyers after a refill", "decimal"),
        col("first", "First sale after", "days"),
        col("n", "Refills", "count"),
    ]);
    let (mut sum_after, mut sum_usual, mut refills) = (0.0, 0.0, 0usize);
    let (mut firsts, mut buyers): (Vec<f64>, Vec<f64>) = Default::default();
    for (f, sold) in cx.shelves.iter().zip(&cx.sold).filter(|(f, _)| !f.refills.is_empty()) {
        let begin = sold.iter().map(|x| x.day).chain(f.refills.iter().map(|r| r.day)).min().unwrap_or(cx.today);
        let span = cx.today - begin + 1;
        if span < 28 {
            continue;
        }
        let usual = sold.iter().map(|x| x.main as f64).sum::<f64>() / f64::from(span) * f64::from(AFTER);
        let (mut after, mut n, mut who, mut first): (f64, usize, Vec<f64>, Vec<f64>) = Default::default();
        for r in &f.refills {
            // A refill of the last days is counted for the days it has had, once half of them have passed.
            let had = (cx.today - r.day + 1).min(AFTER);
            if had < AFTER / 2 {
                continue;
            }
            let window = || sold.iter().filter(|x| (r.day..r.day + had).contains(&x.day));
            after += window().map(|x| x.main as f64).sum::<f64>() * f64::from(AFTER) / f64::from(had);
            who.push(window().map(|x| x.party).collect::<HashSet<_>>().len() as f64);
            n += 1;
            if let Some(x) = sold.iter().filter(|x| x.day >= r.day).map(|x| x.day - r.day).min().filter(|d| *d <= 60) {
                first.push(f64::from(x));
            }
        }
        if n == 0 || usual <= 0.0 {
            continue;
        }
        let after = after / n as f64;
        // Drawn toward "no change" while there are few refills to go by.
        let x = (after * n as f64 + usual * PULL) / (usual * (n as f64 + PULL));
        let mean_who = who.iter().sum::<f64>() / n as f64;
        sum_after += after * n as f64;
        sum_usual += usual * n as f64;
        refills += n;
        buyers.append(&mut who);
        let id = &cx.book().products[f.product].id;
        let mut d = doc! {"pro": id, "link": strength(x >= 1.4 && n >= 3, x >= 1.15 && n >= 2, n >= 2), "x": r2(x), "after": after.round() as i64, "usual": usual.round() as i64, "who": r2(mean_who), "n": n as i64};
        if f.touch > 0 {
            d.insert("touch", f.touch);
        }
        if !first.is_empty() {
            d.insert("first", median(first.clone()).round() as i64);
        }
        firsts.append(&mut first);
        s.row(format!("{id}:{}", f.touch), d);
    }
    if s.rows.is_empty() {
        return s.not_yet("It needs a product that was filled again, four weeks of its sales and a week after the refill.");
    }
    s.rows.sort_by(|a, b| rank(&a.1).cmp(&rank(&b.1)).then(num(&b.1, "x").total_cmp(&num(&a.1, "x"))).then(a.0.cmp(&b.0)));
    s.facts.push(fact("Sales after a refill", r2(sum_after / sum_usual), "ratio", format!("of a usual 14 days, over {}", counted(refills, "refill", "refills"))));
    if !firsts.is_empty() {
        s.facts.push(fact("First sale after a refill", median(firsts).round() as i64, "days", ""));
    }
    s.facts.push(fact("Buyers after a refill", r2(buyers.iter().sum::<f64>() / buyers.len().max(1) as f64), "decimal", "customers in 14 days, on average"));
    s
}

/// Chance is one time a customer could have come back for a refill: the refill of something it had bought before.
pub struct Chance {
    pub day: i32,
    pub shelf: usize,
    pub party: usize,
    /// the days it took to buy it again; None when it did not within AFTER days
    pub wait: Option<i32>,
    /// how likely it was to buy it in any AFTER days, by how often it had until then
    pub usual: f64,
}

/// chances are every such time whose AFTER days have passed, in order.
pub fn chances(cx: &Cx) -> Vec<Chance> {
    let mut out = Vec::new();
    for (shelf, (f, sold)) in cx.shelves.iter().zip(&cx.sold).enumerate() {
        let mut days: BTreeMap<usize, Vec<i32>> = BTreeMap::new();
        for x in sold.iter().filter(|x| x.party != NONE) {
            let d = days.entry(x.party).or_default();
            if d.last() != Some(&x.day) {
                d.push(x.day);
            }
        }
        // A shelf filled several times a day was filled once that day, and its latest hundred are enough to learn from: a shop
        // that fills a shelf thousands of times would else hold every one of them against every buyer it ever had.
        let mut filled: Vec<i32> = f.refills.iter().map(|r| r.day).filter(|d| d + AFTER <= cx.today).collect();
        filled.sort_unstable();
        filled.dedup();
        for &day in &filled[filled.len().saturating_sub(MAX_REFILLS)..] {
            for (party, d) in &days {
                let before = d.partition_point(|x| *x < day);
                if before == 0 {
                    continue;
                }
                let wait = d.get(before).map(|x| x - day).filter(|w| *w < AFTER);
                // Its own pace until then, the first purchase itself not counted, half a purchase added for a new one.
                let known = f64::from(day - d[0]).max(f64::from(AFTER));
                let pace = (before as f64 - 1.0 + 0.5) / known;
                out.push(Chance { day, shelf, party: *party, wait, usual: 1.0 - (-pace * f64::from(AFTER)).exp() });
            }
        }
    }
    out.sort_by_key(|c| (c.day, c.shelf, c.party));
    out
}

fn refill_buyers(cx: &Cx) -> Sheet {
    let mut s = Sheet::new(vec![
        col("cus", "Customer", "customer"),
        col("link", "How strong", "status"),
        col("rate", "Comes after a refill", "chance"),
        col("usual", "In any 14 days", "chance"),
        col("wait", "Usually after", "days"),
        col("got", "Times it came", "count"),
        col("n", "Refills of what it buys", "count"),
        col("pro", "Mostly for", "product"),
    ]);
    let list = chances(cx);
    if list.is_empty() {
        return s.not_yet("It needs a product that a customer had bought before, filled again two weeks ago or more.");
    }
    let came = list.iter().filter(|c| c.wait.is_some()).count();
    let pooled = came as f64 / list.len() as f64;
    let mut by: BTreeMap<usize, Vec<&Chance>> = BTreeMap::new();
    for c in &list {
        by.entry(c.party).or_default().push(c);
    }
    let mut waits: Vec<f64> = Vec::new();
    for (p, cs) in &by {
        let n = cs.len() as f64;
        let mine: Vec<f64> = cs.iter().filter_map(|c| c.wait).map(f64::from).collect();
        let rate = (mine.len() as f64 + PULL * pooled) / (n + PULL);
        let usual = cs.iter().map(|c| c.usual).sum::<f64>() / n;
        let x = rate / usual.max(0.01);
        let key = &cx.parties[*p].key;
        let mut d = doc! {"cus": key, "link": strength(cs.len() >= 3 && rate >= 0.5 && x >= 1.3, cs.len() >= 2 && rate >= 0.3 && x >= 1.1, cs.len() >= 2), "rate": bps(rate), "usual": bps(usual), "got": mine.len() as i64, "n": cs.len() as i64};
        if !mine.is_empty() {
            d.insert("wait", median(mine.clone()).round() as i64);
        }
        let mut most: HashMap<usize, usize> = HashMap::new();
        for c in cs.iter().filter(|c| c.wait.is_some()) {
            *most.entry(cx.shelves[c.shelf].product).or_default() += 1;
        }
        if let Some((pro, _)) = most.iter().max_by_key(|x| (*x.1, Reverse(*x.0))) {
            d.insert("pro", &cx.book().products[*pro].id);
        }
        waits.extend(mine);
        s.row(key, d);
    }
    s.rows.sort_by(|a, b| rank(&a.1).cmp(&rank(&b.1)).then(num(&b.1, "rate").total_cmp(&num(&a.1, "rate"))).then(a.0.cmp(&b.0)));
    s.facts.push(fact("Come back within 14 days", bps(pooled), "chance", format!("{came} of {} times", list.len())));
    if !waits.is_empty() {
        s.facts.push(fact("Usually after", median(waits).round() as i64, "days", "from the refill to the purchase"));
    }
    s.facts.push(fact("Customers who follow refills", s.rows.iter().filter(|(_, d)| rank(d) < 2).count() as i64, "count", ""));
    s
}

// ---------- MCX's price and buying ----------

/// range is the days that sales can be set against MCX's price on: both known, today left out (it is not over).
fn range(cx: &Cx) -> Option<(i32, i32)> {
    let from = cx.first_day().max(cx.closes.keys().next()? + 7).max(cx.today - 730);
    (cx.today - 1 - from >= 27).then_some((from, cx.today - 1))
}

const NEEDS_WEEKS: &str = "It needs four weeks of sales next to MCX's prices.";
const NEEDS_MOVES: &str = "MCX has not moved enough both ways next to your sales yet.";

/// SPANS are the time frames a price move is looked at over: how many days, and the move (basis points) that counts as
/// a fall or a rise in so many.
const SPANS: [(i32, i64, &str); 5] = [(1, 100, "1 day"), (3, 150, "3 days"), (7, 200, "7 days"), (14, 300, "14 days"), (30, 500, "30 days")];

/// move_over is MCX's move over a number of days up to one, in basis points.
fn move_over(cx: &Cx, day: i32, span: i32) -> Option<i64> {
    let (now, then) = (price_at(&cx.closes, day)?, price_at(&cx.closes, day - span)?);
    (then > 0.0).then(|| bps(now / then - 1.0))
}

fn price_moves(cx: &Cx) -> Sheet {
    let mut s = Sheet::new(vec![
        col("t", "MCX's move over", "text"),
        col("link", "How strong", "status"),
        col("way", "You sell more", "text"),
        col("fell", "After a fall", "ratio"),
        col("held", "While it holds", "ratio"),
        col("rose", "After a rise", "ratio"),
        col("big", "Counts from", "percent"),
        col("nf", "Days after a fall", "count"),
        col("nh", "Days it held", "count"),
        col("nr", "Days after a rise", "count"),
    ]);
    let Some((from, to)) = range(cx) else { return s.not_yet(NEEDS_WEEKS) };
    let daily = cx.daily();
    let days = open_days(&daily, from, to);
    let val = |d: i32| daily.get(&d).copied().unwrap_or(0.0).max(0.0);
    let usual = days.iter().map(|d| val(*d)).sum::<f64>() / days.len().max(1) as f64;
    if usual <= 0.0 {
        return s.not_yet("No sales yet.");
    }
    let mut best: Option<(f64, &str, &str)> = None;
    for (span, big, name) in SPANS {
        let (mut sum, mut n) = ([0.0f64; 3], [0usize; 3]);
        let (mut xs, mut ys): (Vec<f64>, Vec<f64>) = Default::default();
        for &d in &days {
            let Some(m) = move_over(cx, d, span) else { continue };
            let k = if m <= -big { 0 } else if m >= big { 2 } else { 1 };
            sum[k] += val(d);
            n[k] += 1;
            xs.push(m as f64);
            // A single huge day would decide the whole: sales are compared by their logarithm.
            ys.push((1.0 + val(d) / usual).ln());
        }
        let (corr, _) = corr_slope(&xs, &ys);
        let sure = corr.abs() * (xs.len() as f64).sqrt();
        let link = strength(sure >= 3.0, sure >= 2.0, xs.len() >= 28);
        let way = if sure < 2.0 { "Either way" } else if corr < 0.0 { "When it falls" } else { "When it rises" };
        let mut d = doc! {"t": name, "link": link, "way": way, "big": big, "nf": n[0] as i64, "nh": n[1] as i64, "nr": n[2] as i64};
        for (i, k) in ["fell", "held", "rose"].into_iter().enumerate() {
            // Fewer than 5 days say nothing of a way it moved.
            if n[i] >= 5 {
                d.insert(k, r2(sum[i] / n[i] as f64 / usual));
            }
        }
        if best.is_none_or(|b| sure > b.0) {
            best = Some((sure, name, link));
        }
        s.row(span.to_string(), d);
    }
    if let Some((_, name, link)) = best {
        s.facts.push(fact("Matters most over", name, "text", match link {
            "Strong" => "a strong link with your sales",
            "Fair" => "a fair link with your sales",
            _ => "but the link is weak so far",
        }));
    }
    let now = move_over(cx, cx.today, 7);
    if let Some(m) = now {
        s.facts.push(fact("MCX in the last 7 days", m, "move", match cx.bucket(cx.today) {
            Some("fell") => "counts as a fall",
            Some("rose") => "counts as a rise",
            _ => "counts as holding",
        }));
    }
    s.facts.push(fact("Days compared", days.len() as i64, "count", "days you are open, since MCX's prices are known"));
    s
}

/// Leaning is how much one buyer, or the whole shop, buys in a week after a fall, while MCX holds, and after a rise,
/// against what the number of such days would give.
#[derive(Clone, Copy, Default)]
struct Leaning {
    x: [f64; 3],
    n: usize,
}

fn price_buying(cx: &Cx) -> Sheet {
    let mut s = Sheet::new(vec![
        col("cus", "Customer", "customer"),
        col("lean", "Buys more", "status"),
        col("fell", "After a fall", "ratio"),
        col("held", "While it holds", "ratio"),
        col("rose", "After a rise", "ratio"),
        col("at", "MCX when it buys, against its 30 days", "move"),
        col("n", "Purchases compared", "count"),
    ]);
    let Some((from, to)) = range(cx) else { return s.not_yet(NEEDS_WEEKS) };
    let place = |d: i32| cx.bucket(d).map(|b| match b {
        "fell" => 0usize,
        "rose" => 2,
        _ => 1,
    });
    // How many open days of each kind there were up to each one.
    let open = open_days(&cx.daily(), from, to);
    let mut upto: Vec<(i32, [f64; 3])> = Vec::with_capacity(open.len());
    let mut run = [0.0; 3];
    for d in open {
        if let Some(k) = place(d) {
            run[k] += 1.0;
            upto.push((d, run));
        }
    }
    let kinds = upto.last().map_or([0.0; 3], |x| x.1);
    if (kinds[0] < 5.0 && kinds[2] < 5.0) || kinds.iter().sum::<f64>() < 20.0 {
        return s.not_yet(NEEDS_MOVES);
    }
    let count = |d: i32| upto.partition_point(|x| x.0 <= d).checked_sub(1).map_or([0.0; 3], |i| upto[i].1);
    // The purchases after a customer's first one, against the open days since it: a customer who came in a falling week
    // has not chosen it over the weeks before.
    let seen = |days: &[i32]| -> Option<([f64; 3], [f64; 3])> {
        let mine: Vec<i32> = days.iter().copied().filter(|d| (from..=to).contains(d)).collect();
        let first = *mine.first()?;
        let (a, b) = (count(first), count(to));
        let had: [f64; 3] = std::array::from_fn(|i| b[i] - a[i]);
        let all: f64 = had.iter().sum();
        let mut came = [0.0; 3];
        for k in mine.iter().skip(1).filter_map(|d| place(*d)) {
            came[k] += 1.0;
        }
        let n: f64 = came.iter().sum();
        (all >= 10.0 && n > 0.0).then(|| (came, had.map(|h| h / all * n)))
    };
    let per: Vec<(usize, [f64; 3], [f64; 3])> = cx.parties.iter().enumerate().filter_map(|(i, p)| seen(&p.days).map(|x| (i, x.0, x.1))).collect();
    if per.is_empty() {
        return s.not_yet("It needs customers who have bought twice or more.");
    }
    let mut shop = Leaning::default();
    let (mut came, mut due) = ([0.0; 3], [0.0; 3]);
    for (_, a, b) in &per {
        for i in 0..3 {
            came[i] += a[i];
            due[i] += b[i];
        }
    }
    shop.n = came.iter().sum::<f64>() as usize;
    for i in 0..3 {
        shop.x[i] = (came[i] + PULL) / (due[i] + PULL);
    }
    let words = |l: &Leaning| {
        let x = l.x[0] / l.x[2].max(0.01);
        if l.n < 4 { "Too few yet" } else if x >= 1.3 { "When it falls" } else if x <= 0.77 { "When it rises" } else { "At any price" }
    };
    let cells = |l: &Leaning| {
        let mut d = doc! {"lean": words(l), "n": l.n as i64};
        for (i, k) in ["fell", "held", "rose"].into_iter().enumerate() {
            d.insert(k, r2(l.x[i]));
        }
        d
    };
    // MCX on a day against the average of its 30 days before.
    let against = |d: i32| -> Option<f64> {
        let now = price_at(&cx.closes, d)?;
        let v: Vec<i64> = cx.closes.range(d - 30..d).map(|x| *x.1).collect();
        (v.len() >= 10).then(|| now / (v.iter().sum::<i64>() as f64 / v.len() as f64) - 1.0)
    };
    for (p, a, b) in &per {
        let mut l = Leaning { n: a.iter().sum::<f64>() as usize, ..Default::default() };
        for i in 0..3 {
            l.x[i] = (a[i] + PULL * shop.x[i]) / (b[i] + PULL);
        }
        let party = &cx.parties[*p];
        let mut d = cells(&l);
        d.insert("cus", &party.key);
        let at: Vec<f64> = party.days.iter().filter(|d| (from..=to).contains(*d)).filter_map(|d| against(*d)).collect();
        if !at.is_empty() {
            d.insert("at", bps(median(at)));
        }
        s.row(&party.key, d);
    }
    let falls = s.rows.iter().filter(|(_, d)| d.get_str("lean").is_ok_and(|v| v == "When it falls")).count();
    let rises = s.rows.iter().filter(|(_, d)| d.get_str("lean").is_ok_and(|v| v == "When it rises")).count();
    s.rows.sort_by(|a, b| (num(&b.1, "n") >= 4.0).cmp(&(num(&a.1, "n") >= 4.0)).then((num(&b.1, "fell") / num(&b.1, "rose").max(0.01)).total_cmp(&(num(&a.1, "fell") / num(&a.1, "rose").max(0.01)))).then(a.0.cmp(&b.0)));
    // The whole shop first: every customer's own figure begins at it.
    let mut d = cells(&shop);
    d.insert("cus", "n:All customers");
    s.rows.insert(0, ("all".into(), d));
    for (i, name, note) in [(0, "After a fall", "MCX down 2% or more in a week"), (1, "While it holds", "MCX moved less than 2% in a week"), (2, "After a rise", "MCX up 2% or more in a week")] {
        s.facts.push(fact(name, r2(shop.x[i]), "ratio", format!("{} · {note}", counted(kinds[i] as usize, "day", "days"))));
    }
    s.facts.push(fact("Buy when it falls", falls as i64, "count", format!("customers; {rises} buy when it rises")));
    s
}

fn hype_price(cx: &Cx) -> Sheet {
    let mut s = Sheet::new(vec![
        col("day", "Began", "date"),
        col("x", "Against usual", "ratio"),
        col("main", "Bought in 3 days", cx.main_kind()),
        col("who", "Customers", "count"),
        col("b7", "MCX in the 7 days before", "move"),
        col("a1", "1 day after", "move"),
        col("a3", "3 days after", "move"),
        col("a7", "7 days after", "move"),
        col("a14", "14 days after", "move"),
        col("a30", "30 days after", "move"),
    ]);
    let Some((from, to)) = range(cx) else { return s.not_yet(NEEDS_WEEKS) };
    let daily = cx.daily();
    let sum = |a: i32, b: i32| daily.range(a..=b).map(|x| x.1.max(0.0)).sum::<f64>();
    let mut day = from + 20;
    while day <= to {
        // The three days that end here against a usual three of the 60 before them.
        let (begin, before) = (day - 2, (day - 62).max(cx.first_day()));
        let usual = sum(before, begin - 1) / f64::from(begin - before).max(1.0) * 3.0;
        let got = sum(begin, day);
        let bills: Vec<&Bill> = cx.bills.iter().filter(|b| b.sale && (begin..=day).contains(&b.day)).collect();
        if usual <= 0.0 || got < usual * 2.0 || bills.len() < 2 {
            day += 1;
            continue;
        }
        let who = bills.iter().map(|b| b.party).collect::<HashSet<_>>().len();
        let mut d = doc! {"day": day_string(begin), "x": r2(got / usual), "main": got.round() as i64, "who": who as i64};
        if let Some(m) = move_over(cx, begin, 7) {
            d.insert("b7", m);
        }
        // What MCX did from the rush's last day on, once so many days have passed.
        for (span, _, _) in SPANS {
            if day + span <= cx.today {
                if let Some(m) = move_over(cx, day + span, span) {
                    d.insert(format!("a{span}"), m);
                }
            }
        }
        s.row(day_string(begin), d);
        // One rush is one row: the next is looked for after it.
        day += 3;
    }
    if s.rows.is_empty() {
        return s.not_yet("No three days have brought twice your usual sales yet.");
    }
    s.rows.reverse();
    s.facts.push(fact("Buying rushes", s.rows.len() as i64, "count", "three days with twice the usual sales or more"));
    let trading: Vec<i32> = cx.closes.range(from..).map(|x| *x.0).collect();
    for (span, _, name) in SPANS.iter().filter(|x| x.0 >= 3) {
        let after: Vec<i64> = s.rows.iter().filter_map(|(_, d)| d.get_i64(format!("a{span}")).ok()).collect();
        if after.is_empty() {
            continue;
        }
        let all: Vec<i64> = trading.iter().filter(|d| **d + span <= cx.today).filter_map(|d| move_over(cx, d + span, *span)).collect();
        let mean = |v: &[i64]| v.iter().sum::<i64>() / v.len().max(1) as i64;
        let up = after.iter().filter(|m| **m > 0).count();
        s.facts.push(fact(&format!("MCX {name} after"), mean(&after), "move", format!("up {up} of {} times; usually {:+.1}%", after.len(), mean(&all) as f64 / 100.0)));
    }
    s
}

/// mcx_rupees is an MCX price as the market says it: rupees for 10 grams of gold, for a kilogram of silver.
pub fn mcx_rupees(sym: &str, paise_a_kg: f64) -> f64 {
    let x = if sym == "GOLD" { paise_a_kg / 10_000.0 } else { paise_a_kg / 100.0 };
    x.round()
}

/// mcx_unit is what mcx_rupees counts.
pub fn mcx_unit(sym: &str) -> &'static str {
    if sym == "GOLD" { "₹ for 10 g" } else { "₹ a kg" }
}

fn price_newcomers(cx: &Cx) -> Sheet {
    let mut s = Sheet::new(vec![
        col("m", "Month", "month"),
        col("new", "New customers", "count"),
        col("main", "They bought", cx.main_kind()),
        col("mv", "MCX in the month", "move"),
        col("px", "MCX's average", "price"),
        col("nf", "Came after a fall", "count"),
        col("nh", "While it held", "count"),
        col("nr", "Came after a rise", "count"),
    ]);
    let Some((from, to)) = range(cx) else { return s.not_yet(NEEDS_WEEKS) };
    let place = |d: i32| cx.bucket(d).map(|b| match b {
        "fell" => 0usize,
        "rose" => 2,
        _ => 1,
    });
    #[derive(Default)]
    struct Month {
        new: i64,
        main: i64,
        n: [i64; 3],
    }
    let mut by: BTreeMap<String, Month> = BTreeMap::new();
    let mut d = from;
    while d <= cx.today {
        by.entry(month_of(d)).or_default();
        d += 28;
    }
    by.entry(month_of(cx.today)).or_default();
    let mut first: Vec<i32> = vec![i32::MAX; cx.parties.len()];
    let mut came = [0.0f64; 3];
    for (i, p) in cx.parties.iter().enumerate() {
        let Some(&f) = p.days.first() else { continue };
        first[i] = f;
        if !(from..=cx.today).contains(&f) {
            continue;
        }
        let m = by.entry(month_of(f)).or_default();
        m.new += 1;
        if let Some(k) = place(f) {
            m.n[k] += 1;
            came[k] += f64::from(i32::from(f <= to));
        }
    }
    for b in cx.bills.iter().filter(|b| b.party != NONE && b.sale) {
        if month_of(b.day) == month_of(first[b.party].min(cx.today)) {
            if let Some(m) = by.get_mut(&month_of(b.day)) {
                m.main += b.main;
            }
        }
    }
    let total: f64 = came.iter().sum();
    if total < 1.0 {
        return s.not_yet("No new customer has come since MCX's prices are known.");
    }
    let mut had = [0.0f64; 3];
    for k in open_days(&cx.daily(), from, to).into_iter().filter_map(place) {
        had[k] += 1.0;
    }
    for (m, x) in by.iter().rev() {
        let mut d = doc! {"m": m, "new": x.new, "main": x.main, "nf": x.n[0], "nh": x.n[1], "nr": x.n[2]};
        let days: Vec<(i32, i64)> = cx.closes.iter().filter(|c| month_of(*c.0) == *m).map(|c| (*c.0, *c.1)).collect();
        if let (Some(a), Some(z)) = (days.first(), days.last()) {
            d.insert("px", mcx_rupees(cx.sym, days.iter().map(|c| c.1 as f64).sum::<f64>() / days.len() as f64));
            // From the last close of the month before, or the first one known.
            let before = cx.closes.range(..a.0).next_back().map_or(a.1, |c| *c.1);
            d.insert("mv", bps(z.1 as f64 / before as f64 - 1.0));
        }
        s.row(m, d);
    }
    let days: f64 = had.iter().sum();
    let rate = total / days.max(1.0);
    for (i, name) in [(0, "After a fall"), (1, "While it holds"), (2, "After a rise")] {
        if had[i] >= 5.0 {
            // As many as usual stands beside the few new customers there were.
            s.facts.push(fact(name, r2((came[i] + PULL) / (had[i] * rate + PULL)), "ratio", format!("{} in {}", counted(came[i] as usize, "new customer", "new customers"), counted(had[i] as usize, "day", "days"))));
        }
    }
    let (y, m, _) = ymd_of_day(cx.today);
    let this = format!("{y:04}-{m:02}");
    s.facts.push(fact("New this month", by.get(&this).map_or(0, |x| x.new), "count", ""));
    s
}

// ---------- news and the price ----------

/// FRAME_KEYS are the cells of each time frame (news::FRAMES, in its order): its weight, and how often it was right.
const FRAME_KEYS: [(&str, &str); 5] = [("w1h", "r1h"), ("w4h", "r4h"), ("w1d", "r1d"), ("w3d", "r3d"), ("w7d", "r7d")];

/// news_price is what the news was worth for a contract in every time frame: each kind of news, then the words that say
/// the most either way.
pub async fn news_price(a: &A, sym: &str) -> Sheet {
    let mut cols = vec![col("what", "News of", "text"), col("kind", "Kind", "text")];
    for ((w, r), f) in FRAME_KEYS.into_iter().zip(&news::FRAMES) {
        cols.push(Col { key: w, label: f.name, kind: "score", view: "weight" });
        cols.push(Col { key: r, label: f.name, kind: "percent", view: "right" });
    }
    cols.push(col("n", "Times seen", "count"));
    let mut s = Sheet { views: vec![("weight", "Weight"), ("right", "How often right")], ..Sheet::new(cols) };
    let mut models = Vec::new();
    for f in &news::FRAMES {
        models.push(news::model(a, sym, f.id).await);
    }
    let r3 = |x: f64| (x * 1000.0).round() / 1000.0;
    let mut topics: BTreeMap<(bool, String), Document> = BTreeMap::new();
    for (m, (w, r)) in models.iter().zip(FRAME_KEYS) {
        for t in &m.topics {
            let d = topics.entry((t.region != "india", t.topic.clone())).or_default();
            d.insert("n", t.periods.max(num(d, "n") as i64));
            if t.checked > 0 {
                d.insert(w, r3(t.gain));
                d.insert(r, share(t.hits as f64, t.checked as f64));
            }
        }
    }
    for ((abroad, topic), mut d) in topics {
        d.insert("what", format!("{} · {}", if abroad { "World" } else { "India" }, topic_words(&topic)));
        d.insert("kind", "Subject");
        s.row(format!("{}:{topic}", if abroad { "global" } else { "india" }), d);
    }
    // The words that say the most of the next day, half of them up and half down, seen three times or more. They are sent
    // as names are, for they stand in English headlines and are not put into another language.
    if let Some(day) = models.get(2) {
        let mut words: Vec<(&String, f64, usize)> = day.words.iter().filter(|x| x.1 .1 >= 3 && news::tells(x.0)).map(|x| (x.0, x.1 .0, x.1 .1)).collect();
        words.sort_by(|x, y| y.1.total_cmp(&x.1).then(x.0.cmp(y.0)));
        let up = words.iter().take(75).filter(|x| x.1 > 0.0);
        let down = words.iter().rev().take(75).filter(|x| x.1 < 0.0);
        for (word, _, n) in up.chain(down) {
            let mut d = doc! {"what": {"t": *word}, "kind": "Word", "n": *n as i64};
            for (m, (w, _)) in models.iter().zip(FRAME_KEYS) {
                if let Some(x) = m.words.get(*word) {
                    d.insert(w, r3(x.0));
                }
            }
            s.row(format!("w:{word}"), d);
        }
    }
    if s.rows.is_empty() {
        return s.not_yet("The news has not been weighed yet; it is once a day.");
    }
    for (m, f) in models.iter().zip(&news::FRAMES).filter(|x| x.0.checked > 0) {
        s.facts.push(fact(&format!("Right about {}", f.name), bps(m.hit), "percent", format!("of {} times checked", m.checked)));
    }
    s
}
