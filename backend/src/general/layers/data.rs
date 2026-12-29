//! The first layer: what is gathered (v1.85). Each method here digests a company's own books, or reads the market's, into
//! one sheet; see mod.rs for how they are run and kept.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};

use bson::{doc, Document};

use super::*;
use crate::commodities::{calendar, metalrates};
use crate::general::book::{day_number, day_string, ymd_of_day};
use crate::models::Record;

const fn own(id: &'static str, name: &'static str, about: &'static str, run: fn(&Cx) -> Sheet) -> Method {
    Method { id, layer: Layer::Data, name, about, needs: &[], reads: &["customers"], priced: false, how: How::Own(run) }
}

pub static METHODS: &[Method] = &[
    Method { reads: &["customers", "payments"], ..own("pay_days", "Payment days", "How many days each customer takes to pay a bill in full, and what is still open.", pay_days) },
    own("repeat_customers", "Repeat customers", "Who comes back, how many days pass between two purchases, and when each is due again.", repeat_customers),
    own("purchases", "Customer purchases", "What each customer bought in the last 7, 30, 90 and 365 days, and in all.", purchases),
    own("customer_products", "Customer's top product and category", "The product and the category each customer buys most.", customer_products),
    own("customer_profit", "Customer profit", "The profit each customer brought in the last 7, 30, 90 and 365 days, and in all.", customer_profit),
    own("behaviour", "Customer behaviour", "How each customer buys: how regularly, on which day and at what time, how much at once, and whether it grows.", behaviour),
    Method { reads: &["customers", "orders"], ..own("order_time", "Time after an order", "How many days pass from an order to its bill, what is late or still open, and when the next order comes.", order_time) },
    own("top_products", "Top selling products", "What each product sold in the last 7, 30, 90 and 365 days, and in all.", top_products),
    own("top_categories", "Top selling categories", "What each category sold in the last 7, 30, 90 and 365 days, and in all.", top_categories),
    own("months", "Best months", "Sales, purchases and profit of every month, with the highest sale and the highest purchase marked.", months),
    own("profit", "Profit", "Sales, cost and profit of today, the last 7, 30, 90 and 365 days, the financial years, and in all.", profit),
    own("stock_gaps", "Out of stock and refills", "When each product ran out at a purity, how many days it stayed empty, and at which nearest purity it was filled again.", stock_gaps),
    Method { how: How::Shared, reads: &[], ..own("prices", "Prices every minute", "MCX and world prices, stored every minute. Outside trading hours they are stored too, marked as not trading.", none) },
    Method { how: How::Shared, reads: &[], ..own("market_days", "Market holidays", "The days MCX and the world's metal markets are closed or open for a part of the day.", none) },
    Method { how: How::Shared, reads: &[], ..own("news", "News", "Headlines read every hour: gold, silver, MCX, markets, business and politics, of India and the world.", none) },
];

/// none stands where a shared method has no function of its own (mod.rs shared_sheet).
pub fn none(_: &Cx) -> Sheet {
    Sheet::default()
}

const NO_SALES: &str = "No sales yet.";

// ---------- customers ----------

fn pay_days(cx: &Cx) -> Sheet {
    let mut s = Sheet::new(vec![
        col("cus", "Customer", "customer"),
        col("tone", "Pays", "status"),
        col("avg", "Average days", "days"),
        col("last3", "Last 3 bills", "days"),
        col("slow", "Slowest", "days"),
        col("paid", "Bills paid", "count"),
        col("open", "Bills open", "count"),
        col("old", "Oldest open", "days"),
        col("since", "Last bill, days ago", "days"),
    ]);
    let (mut days, mut bills, mut late, mut open) = (0i64, 0i64, 0usize, 0i64);
    let mut list: Vec<(&String, &Payer)> = cx.payers.iter().filter(|(_, c)| c.open > 0 || !c.took.is_empty()).collect();
    list.sort_by(|a, b| a.0.cmp(b.0));
    for (id, c) in list {
        let tone = match c.tone() {
            "green" => "Good payer",
            "black" => "Slow payer",
            _ => "Late payer",
        };
        late += usize::from(tone == "Late payer");
        days += c.took.iter().sum::<i64>();
        bills += c.took.len() as i64;
        open += c.open as i64;
        let mut d = doc! {"cus": format!("c:{id}"), "tone": tone, "paid": c.took.len() as i64, "open": c.open as i64};
        if let Some(avg) = c.avg() {
            d.insert("avg", avg);
            d.insert("slow", c.took.iter().copied().max().unwrap_or(0));
        }
        if c.took.len() >= 4 {
            d.insert("last3", c.took.iter().rev().take(3).sum::<i64>() / 3);
        }
        if c.open > 0 {
            d.insert("old", c.oldest_open);
        }
        if let Some(n) = c.last_sale {
            d.insert("since", n);
        }
        s.row(format!("c:{id}"), d);
    }
    if s.rows.is_empty() {
        return s.not_yet("No customer has an invoice to pay yet.");
    }
    // The ones to look after first: the longest over their oldest open bill, then the slowest payers.
    s.rows.sort_by_key(|(_, d)| Reverse((num(d, "old").max(num(d, "avg")) as i64, num(d, "open") as i64)));
    s.facts.push(fact("Average days to pay", if bills > 0 { days / bills } else { 0 }, "days", format!("{} paid in full", counted(bills as usize, "bill", "bills"))));
    s.facts.push(fact("Bills still open", open, "count", ""));
    s.facts.push(fact("Late payers", late as i64, "count", "over 60 days"));
    s
}

/// repeat_customers is how each customer comes back: the usual days between two purchases, how steady they are, and when
/// the next is due.
fn repeat_customers(cx: &Cx) -> Sheet {
    let mut s = Sheet::new(vec![
        col("cus", "Customer", "customer"),
        col("st", "Now", "status"),
        col("n", "Purchases", "count"),
        col("gap", "Usual gap", "days"),
        col("steady", "How steady", "percent"),
        col("last", "Last bought", "date"),
        col("next", "Next expected", "date"),
        col("due", "Expected in", "days"),
        col("usual", "Usual purchase", cx.main_kind()),
    ]);
    if cx.parties.is_empty() {
        return s.not_yet(NO_SALES);
    }
    // What each bought a day, for its usual purchase.
    let mut by_day: HashMap<(usize, i32), i64> = HashMap::new();
    for b in cx.bills.iter().filter(|b| b.party != NONE && b.sale) {
        *by_day.entry((b.party, b.day)).or_default() += b.main;
    }
    let mut gaps_all: Vec<f64> = Vec::new();
    let mut again = 0usize;
    for (i, p) in cx.parties.iter().enumerate() {
        let n = p.days.len();
        let usual = median(p.days.iter().map(|d| by_day.get(&(i, *d)).copied().unwrap_or(0) as f64).collect());
        if n < 2 {
            continue;
        }
        again += 1;
        let gaps: Vec<f64> = p.days.windows(2).map(|w| f64::from(w[1] - w[0])).collect();
        let gap = median(gaps.clone()).max(1.0);
        gaps_all.push(gap);
        let spread = median(gaps.iter().map(|g| (g - gap).abs()).collect());
        let last = p.days[n - 1];
        let next = last + gap.round() as i32;
        let due = next - cx.today;
        let gone = (cx.today - last) as f64;
        let st = if gone > (gap * 3.0).max(60.0) {
            "Gone quiet"
        } else if due < -(gap * 0.5).ceil() as i32 {
            "Late"
        } else if due <= 1 {
            "Expected now"
        } else if due <= 4 {
            "Expected soon"
        } else {
            "Later"
        };
        s.row(&p.key, doc! {"cus": &p.key, "st": st, "n": n as i64, "gap": gap.round() as i64, "steady": bps((1.0 - spread / gap).max(0.0)), "last": day_string(last), "next": day_string(next), "due": i64::from(due), "usual": usual.round() as i64});
    }
    if s.rows.is_empty() {
        return s.not_yet("No customer has bought on two different days yet.");
    }
    let rank = |d: &Document| match d.get_str("st").unwrap_or_default() {
        "Expected now" => 0,
        "Late" => 1,
        "Expected soon" => 2,
        "Later" => 3,
        _ => 4,
    };
    s.rows.sort_by_key(|(_, d)| (rank(d), num(d, "due").abs() as i64));
    // The share of the last 90 days' sales that came from people who had bought before.
    let since = cx.today - 90;
    let (mut old, mut all) = (0.0, 0.0);
    for b in cx.bills.iter().filter(|b| b.sale && b.day > since) {
        all += b.main as f64;
        if b.party != NONE && cx.parties[b.party].days.first().is_some_and(|d| *d < b.day) {
            old += b.main as f64;
        }
    }
    s.facts.push(fact("Customers who come back", share(again as f64, cx.parties.len() as f64), "percent", format!("{again} of {} customers", cx.parties.len())));
    s.facts.push(fact("Usual gap", median(gaps_all).round() as i64, "days", "between two purchases"));
    s.facts.push(fact("Sales to old customers", share(old, all), "percent", "in the last 90 days"));
    s.facts.push(fact("Expected now or late", s.rows.iter().filter(|(_, d)| rank(d) < 2).count() as i64, "count", ""));
    s
}

/// Frames is a figure in the five time frames, in fine and in money.
type Frames = ([i64; 5], [i64; 5]);

fn purchases(cx: &Cx) -> Sheet {
    let mut cols = vec![col("cus", "Customer", "customer")];
    cols.extend(frame_cols(cx.imit));
    cols.extend([col("n", "Bills", "count"), col("last", "Last bought", "date")]);
    let mut s = Sheet { views: frame_views(cx.imit), ..Sheet::new(cols) };
    let mut by: HashMap<usize, (Frames, i64, i32)> = HashMap::new();
    let mut total: Frames = Default::default();
    for b in &cx.bills {
        in_frames(cx.today, b.day, |i| {
            total.0[i] += b.fine;
            total.1[i] += b.paise;
        });
        let e = by.entry(b.party).or_default();
        in_frames(cx.today, b.day, |i| {
            e.0 .0[i] += b.fine;
            e.0 .1[i] += b.paise;
        });
        if b.sale {
            e.1 += 1;
            e.2 = e.2.max(b.day);
        }
    }
    for (p, (f, n, last)) in by {
        let key = if p == NONE { "walk-in".to_string() } else { cx.parties[p].key.clone() };
        let mut d = doc! {"cus": if p == NONE { "n:Walk-in buyers".to_string() } else { key.clone() }, "n": n};
        if last > 0 {
            d.insert("last", day_string(last));
        }
        put_frames(&mut d, &f.0, &f.1, cx.imit);
        s.row(key, d);
    }
    if s.rows.is_empty() {
        return s.not_yet(NO_SALES);
    }
    s.sort_by(if cx.imit { "mall" } else { "fall" });
    for (i, name) in [(1, "Bought in 30 days"), (2, "Bought in 90 days"), (3, "Bought in a year"), (4, "Bought in all")] {
        let (main, money) = (if cx.imit { total.1[i] } else { total.0[i] }, total.1[i]);
        s.facts.push(if cx.imit { fact(name, main, "money", "") } else { fact(name, main, "fine", "{0}").with(money, "money") });
    }
    s
}

fn customer_products(cx: &Cx) -> Sheet {
    let mut s = Sheet::new(vec![
        col("cus", "Customer", "customer"),
        col("pro", "Top product", "product"),
        col("p_sh", "Of its buying", "percent"),
        col("p_v", "Bought", cx.main_kind()),
        col("pro2", "Second product", "product"),
        col("cat", "Top category", "name"),
        col("c_sh", "Of its buying", "percent"),
        col("np", "Products", "count"),
        col("nc", "Categories", "count"),
    ]);
    // (party) → product or category → what it bought of it
    let mut pro: HashMap<usize, HashMap<usize, i64>> = HashMap::new();
    let mut cat: HashMap<usize, HashMap<usize, i64>> = HashMap::new();
    for b in cx.bills.iter().filter(|b| b.party != NONE) {
        for l in &b.items {
            if l.product != NONE {
                *pro.entry(b.party).or_default().entry(l.product).or_default() += l.main;
            }
            if l.cat != NONE {
                *cat.entry(b.party).or_default().entry(l.cat).or_default() += l.main;
            }
        }
    }
    let top = |m: Option<&HashMap<usize, i64>>| -> (Vec<(usize, i64)>, i64) {
        let mut v: Vec<(usize, i64)> = m.into_iter().flatten().map(|(k, x)| (*k, *x)).filter(|x| x.1 > 0).collect();
        v.sort_by_key(|x| (Reverse(x.1), x.0));
        let sum = v.iter().map(|x| x.1).sum();
        (v, sum)
    };
    let (mut fans, mut best): (HashMap<usize, usize>, HashMap<usize, usize>) = Default::default();
    for (i, p) in cx.parties.iter().enumerate() {
        let ((ps, pt), (cs, ct)) = (top(pro.get(&i)), top(cat.get(&i)));
        let Some(first) = ps.first() else { continue };
        *fans.entry(first.0).or_default() += 1;
        let mut d = doc! {"cus": &p.key, "pro": &cx.book().products[first.0].id, "p_sh": share(first.1 as f64, pt as f64), "p_v": first.1, "np": ps.len() as i64, "nc": cs.len() as i64};
        if let Some(x) = ps.get(1) {
            d.insert("pro2", &cx.book().products[x.0].id);
        }
        if let Some(x) = cs.first() {
            *best.entry(x.0).or_default() += 1;
            d.insert("cat", &cx.cats[x.0]);
            d.insert("c_sh", share(x.1 as f64, ct as f64));
        }
        s.row(&p.key, d);
    }
    if s.rows.is_empty() {
        return s.not_yet("No customer has bought a product of your list yet.");
    }
    s.sort_by("p_v");
    if let Some((p, n)) = fans.iter().max_by_key(|x| (*x.1, Reverse(*x.0))) {
        s.facts.push(fact("Most customers' top product", cx.book().products[*p].id.clone(), "product", counted(*n, "customer", "customers")));
    }
    if let Some((c, n)) = best.iter().max_by_key(|x| (*x.1, Reverse(*x.0))) {
        s.facts.push(fact("Most customers' top category", cx.cats[*c].clone(), "name", counted(*n, "customer", "customers")));
    }
    s
}

fn customer_profit(cx: &Cx) -> Sheet {
    let mut cols = vec![col("cus", "Customer", "customer")];
    cols.extend(frame_cols(cx.imit));
    cols.push(col("sh", "Of all profit", "percent"));
    let mut s = Sheet { views: frame_views(cx.imit), ..Sheet::new(cols) };
    let mut by: HashMap<usize, Frames> = HashMap::new();
    let mut all = 0i64;
    for b in &cx.bills {
        all += cx.profit_of(b);
        let e = by.entry(b.party).or_default();
        in_frames(cx.today, b.day, |i| {
            e.0[i] += b.fine_profit;
            e.1[i] += b.paise_profit;
        });
    }
    for (p, f) in by {
        if f.0[4] == 0 && f.1[4] == 0 {
            continue;
        }
        let key = if p == NONE { "walk-in".to_string() } else { cx.parties[p].key.clone() };
        let mut d = doc! {"cus": if p == NONE { "n:Walk-in buyers".to_string() } else { key.clone() }, "sh": share(if cx.imit { f.1[4] } else { f.0[4] } as f64, all as f64)};
        put_frames(&mut d, &f.0, &f.1, cx.imit);
        s.row(key, d);
    }
    if s.rows.is_empty() {
        return s.not_yet("No sale has a profit to count yet. A product's purchase rate and wastage make it known.");
    }
    s.sort_by(if cx.imit { "mall" } else { "fall" });
    let top5: i64 = s.rows.iter().take(5).map(|(_, d)| num(d, "sh") as i64).sum();
    s.facts.push(fact("Best customer", s.rows[0].1.get_str("cus").unwrap_or_default(), "customer", format!("{}% of all profit", (num(&s.rows[0].1, "sh") / 100.0).round())));
    s.facts.push(fact("Top 5 customers", top5, "percent", "of all profit"));
    s
}

const WEEKDAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

fn behaviour(cx: &Cx) -> Sheet {
    let mut s = Sheet::new(vec![
        col("cus", "Customer", "customer"),
        col("seg", "Kind", "status"),
        col("way", "Buying", "status"),
        col("day", "Usual day", "text"),
        col("time", "Usual time", "time"),
        col("bill", "Usual bill", cx.main_kind()),
        col("trend", "Last 3 bills against before", "ratio"),
        col("touch", "Usual purity", "percent"),
        col("lines", "Lines a bill", "decimal"),
        col("ret", "Returned", "percent"),
    ]);
    #[derive(Default)]
    struct Seen {
        bills: Vec<i64>,
        week: [usize; 7],
        minutes: Vec<f64>,
        touch: BTreeMap<i64, i64>,
        lines: usize,
        sold: i64,
        back: i64,
    }
    let mut by: Vec<Seen> = (0..cx.parties.len()).map(|_| Seen::default()).collect();
    for b in cx.bills.iter().filter(|b| b.party != NONE) {
        let e = &mut by[b.party];
        if !b.sale {
            e.back -= b.main;
            continue;
        }
        e.bills.push(b.main);
        e.week[calendar::weekday(b.day) as usize] += 1;
        e.minutes.extend(b.minute.map(f64::from));
        e.lines += b.items.len();
        e.sold += b.main;
        for l in &b.items {
            *e.touch.entry(l.touch).or_default() += l.main;
        }
    }
    let mut kinds: BTreeMap<&str, i64> = BTreeMap::new();
    let mut week = [0usize; 7];
    for (p, e) in cx.parties.iter().zip(&by) {
        let n = e.bills.len();
        if n == 0 {
            continue;
        }
        for (a, b) in week.iter_mut().zip(e.week) {
            *a += b;
        }
        let (first, last) = (p.days[0], p.days[p.days.len() - 1]);
        let gone = cx.today - last;
        let gap = cx.row("repeat_customers", &p.key).map_or(0.0, |d| num(d, "gap"));
        let seg = if p.days.len() == 1 {
            if cx.today - first <= 30 { "New" } else { "Came once" }
        } else if f64::from(gone) > (gap * 3.0).max(60.0) {
            "Gone quiet"
        } else if f64::from(gone) > gap * 1.5 + 3.0 {
            "Slipping"
        } else if p.days.len() >= 3 {
            "Regular"
        } else {
            "Came twice"
        };
        *kinds.entry(seg).or_default() += 1;
        let mut d = doc! {"cus": &p.key, "seg": seg, "bill": median(e.bills.iter().map(|x| *x as f64).collect()).round() as i64, "lines": r2(e.lines as f64 / n as f64), "ret": share(e.back as f64, e.sold as f64)};
        // A day or a time is a habit once a few purchases show it.
        if n >= 4 {
            if let Some((w, k)) = e.week.iter().enumerate().max_by_key(|x| (*x.1, Reverse(x.0))) {
                d.insert("day", if *k * 100 >= n * 35 { WEEKDAYS[w] } else { "Any day" });
            }
        }
        if e.minutes.len() >= 3 {
            d.insert("time", median(e.minutes.clone()).round() as i64);
        }
        if n >= 5 {
            let avg = |v: &[i64]| v.iter().sum::<i64>() as f64 / v.len().max(1) as f64;
            let (before, now) = (avg(&e.bills[..n - 3]), avg(&e.bills[n - 3..]));
            if before > 0.0 {
                let x = now / before;
                d.insert("trend", r2(x));
                d.insert("way", if x >= 1.25 { "Growing" } else if x <= 0.8 { "Shrinking" } else { "Same as before" });
            }
        }
        if let Some((t, _)) = e.touch.iter().filter(|x| *x.0 > 0).max_by_key(|x| *x.1) {
            d.insert("touch", *t);
        }
        s.row(&p.key, d);
    }
    if s.rows.is_empty() {
        return s.not_yet(NO_SALES);
    }
    s.sort_by("bill");
    for (label, note) in [("Regular", "come at their usual time"), ("Slipping", "later than usual"), ("Gone quiet", "three times their usual gap"), ("New", "first bought in the last 30 days")] {
        s.facts.push(fact(label, kinds.get(label).copied().unwrap_or(0), "count", note));
    }
    if let Some((w, n)) = week.iter().enumerate().max_by_key(|x| (*x.1, Reverse(x.0))).filter(|x| *x.1 > 0) {
        s.facts.push(fact("Busiest day", WEEKDAYS[w], "text", counted(*n, "bill", "bills")));
    }
    s
}

/// order_time sets each order against the bill it became. Customers' orders and the ones sent to suppliers are apart.
fn order_time(cx: &Cx) -> Sheet {
    let mut s = Sheet::new(vec![
        col("cus", "Customer or supplier", "customer"),
        col("side", "Orders", "text"),
        col("n", "Orders", "count"),
        col("days", "Usual days to the bill", "days"),
        col("fast", "Quickest", "days"),
        col("slow", "Slowest", "days"),
        col("late", "Late", "count"),
        col("open", "Open now", "count"),
        col("old", "Oldest open", "days"),
        col("again", "Orders again after", "days"),
    ]);
    let book = cx.book();
    #[derive(Default)]
    struct Side<'a> {
        orders: Vec<&'a Record>,
    }
    let mut by: BTreeMap<(bool, String), Side> = BTreeMap::new();
    for o in book.orders.iter().filter(|o| o.status != "cancelled" && o.date_day.is_some()) {
        let key = book.party_key(o);
        if !key.is_empty() {
            by.entry((o.type_field == "purchase", key)).or_default().orders.push(o);
        }
    }
    let mut took_all: [Vec<f64>; 2] = Default::default();
    let (mut open_all, mut late_all) = (0i64, 0i64);
    for ((sent, key), side) in &by {
        let mut took: Vec<f64> = Vec::new();
        let (mut open, mut late, mut old) = (0i64, 0i64, 0i32);
        let mut days: Vec<i32> = Vec::new();
        for o in &side.orders {
            let Some(day) = o.date_day else { continue };
            days.push(day);
            let due = day_number(&o.due);
            match book.invoice_on.get(&o.converted_id) {
                Some(on) => {
                    took.push(f64::from((on - day).max(0)));
                    late += i64::from(due.is_some_and(|d| *on > d));
                }
                None if o.status != "completed" => {
                    open += 1;
                    old = old.max(cx.today - day);
                    late += i64::from(due.is_some_and(|d| cx.today > d));
                }
                None => {}
            }
        }
        days.sort_unstable();
        days.dedup();
        let again: Vec<f64> = days.windows(2).map(|w| f64::from(w[1] - w[0])).collect();
        let mut d = doc! {"cus": key, "side": if *sent { "Sent to a supplier" } else { "From a customer" }, "n": side.orders.len() as i64, "late": late, "open": open};
        if !took.is_empty() {
            d.insert("fast", took.iter().copied().fold(f64::MAX, f64::min) as i64);
            d.insert("slow", took.iter().copied().fold(0.0, f64::max) as i64);
            d.insert("days", median(took.clone()).round() as i64);
        }
        if open > 0 {
            d.insert("old", i64::from(old));
        }
        if !again.is_empty() {
            d.insert("again", median(again).round() as i64);
        }
        took_all[usize::from(*sent)].append(&mut took);
        (open_all, late_all) = (open_all + open, late_all + late);
        s.row(format!("{}:{key}", if *sent { "sent" } else { "got" }), d);
    }
    if s.rows.is_empty() {
        return s.not_yet("No orders yet.");
    }
    s.sort_by("n");
    let [got, sent] = took_all;
    if !got.is_empty() {
        s.facts.push(fact("Customers wait", median(got.clone()).round() as i64, "days", format!("from {} billed", counted(got.len(), "order", "orders"))));
    }
    if !sent.is_empty() {
        s.facts.push(fact("Suppliers take", median(sent.clone()).round() as i64, "days", format!("from {} billed", counted(sent.len(), "order", "orders"))));
    }
    s.facts.push(fact("Open orders", open_all, "count", ""));
    s.facts.push(fact("Late", late_all, "count", "past their due date"));
    s
}

// ---------- products ----------

/// Sold is what one product or category sold.
#[derive(Default)]
struct Sold {
    frames: Frames,
    profit: (i64, i64),
    bills: i64,
    buyers: HashSet<usize>,
    /// the 30 days before the last 30, for what rises and falls
    before: i64,
}

impl Sold {
    fn add(&mut self, cx: &Cx, b: &Bill, l: &Item) {
        in_frames(cx.today, b.day, |i| {
            self.frames.0[i] += if cx.imit { 0 } else { l.main };
            self.frames.1[i] += l.paise;
        });
        self.profit = (self.profit.0 + l.fine_profit, self.profit.1 + l.paise_profit);
        if b.day > cx.today - 60 && b.day <= cx.today - 30 {
            self.before += l.main;
        }
        if b.sale && b.party != NONE {
            self.buyers.insert(b.party);
        }
    }

    fn cells(&self, cx: &Cx, d: &mut Document) {
        put_frames(d, &self.frames.0, &self.frames.1, cx.imit);
        if !cx.imit {
            d.insert("pf", self.profit.0);
        }
        d.insert("pm", self.profit.1);
        d.insert("n", self.bills);
        d.insert("who", self.buyers.len() as i64);
        let last = if cx.imit { self.frames.1[1] } else { self.frames.0[1] };
        if self.before > 0 {
            let x = last as f64 / self.before as f64;
            d.insert("trend", r2(x));
            d.insert("way", if x >= 1.25 { "Rising" } else if x <= 0.8 { "Falling" } else { "Steady" });
        } else if last > 0 {
            d.insert("way", "New");
        }
    }
}

fn sold_cols(cx: &Cx, first: Vec<Col>) -> Vec<Col> {
    let mut cols = first;
    cols.extend(frame_cols(cx.imit));
    if !cx.imit {
        cols.push(Col { key: "pf", label: "Its profit", kind: "fine", view: "fine" });
    }
    cols.push(Col { key: "pm", label: "Its profit", kind: "money", view: if cx.imit { "" } else { "money" } });
    cols.extend([col("way", "Lately", "status"), col("trend", "30 days against the 30 before", "ratio"), col("n", "Bills", "count"), col("who", "Customers", "count")]);
    cols
}

fn top_products(cx: &Cx) -> Sheet {
    let mut s = Sheet { views: frame_views(cx.imit), ..Sheet::new(sold_cols(cx, vec![col("pro", "Product", "product"), col("cat", "Category", "name")])) };
    let mut by: HashMap<usize, Sold> = HashMap::new();
    for b in &cx.bills {
        let mut seen: Vec<usize> = Vec::new();
        for l in b.items.iter().filter(|l| l.product != NONE) {
            let e = by.entry(l.product).or_default();
            e.add(cx, b, l);
            if b.sale && !seen.contains(&l.product) {
                seen.push(l.product);
                e.bills += 1;
            }
        }
    }
    for (p, x) in &by {
        let r = &cx.book().products[*p];
        let mut d = doc! {"pro": &r.id};
        if let Some(c) = cx.cat_of.get(*p).filter(|c| **c != NONE) {
            d.insert("cat", &cx.cats[*c]);
        }
        x.cells(cx, &mut d);
        s.row(&r.id, d);
    }
    if s.rows.is_empty() {
        return s.not_yet("No product of your list has been sold yet.");
    }
    s.sort_by(if cx.imit { "mall" } else { "fall" });
    let best = |k: &str| s.rows.iter().filter(|(_, d)| num(d, k) > 0.0).max_by(|a, b| num(&a.1, k).total_cmp(&num(&b.1, k))).map(|(id, d)| (id.clone(), num(d, k) as i64));
    let mut facts = Vec::new();
    for (k, name) in [("30", "Top in 30 days"), ("365", "Top in a year")] {
        if let Some((id, v)) = best(&format!("{}{k}", if cx.imit { "m" } else { "f" })) {
            facts.push(fact(name, id, "product", "{0}").with(v, cx.main_kind()));
        }
    }
    facts.push(fact("Products sold", s.rows.len() as i64, "count", format!("of {} in your list", cx.book().products.len())));
    s.facts = facts;
    s
}

fn top_categories(cx: &Cx) -> Sheet {
    let mut s = Sheet { views: frame_views(cx.imit), ..Sheet::new(sold_cols(cx, vec![col("cat", "Category", "name"), col("sh", "Of all sales", "percent")])) };
    let mut by: HashMap<usize, Sold> = HashMap::new();
    let mut all = 0i64;
    for b in &cx.bills {
        let mut seen: Vec<usize> = Vec::new();
        for l in b.items.iter().filter(|l| l.product != NONE) {
            all += l.main;
            let e = by.entry(l.cat).or_default();
            e.add(cx, b, l);
            if b.sale && !seen.contains(&l.cat) {
                seen.push(l.cat);
                e.bills += 1;
            }
        }
    }
    if !by.keys().any(|c| *c != NONE) {
        return s.not_yet("Give your products a category to see which sell most.");
    }
    for (c, x) in &by {
        let (key, name) = if *c == NONE { (String::from("none"), "No category") } else { (format!("cat:{}", cx.cats[*c].to_lowercase()), cx.cats[*c].as_str()) };
        let mut d = doc! {"cat": name, "sh": share(if cx.imit { x.frames.1[4] } else { x.frames.0[4] } as f64, all as f64)};
        x.cells(cx, &mut d);
        s.row(key, d);
    }
    s.sort_by(if cx.imit { "mall" } else { "fall" });
    let best = |k: &str| s.rows.iter().filter(|(id, d)| id != "none" && num(d, k) > 0.0).max_by(|a, b| num(&a.1, k).total_cmp(&num(&b.1, k))).map(|(_, d)| (d.get_str("cat").unwrap_or_default().to_string(), num(d, k) as i64));
    let mut facts = Vec::new();
    for (k, name) in [("30", "Top in 30 days"), ("365", "Top in a year")] {
        if let Some((cat, v)) = best(&format!("{}{k}", if cx.imit { "m" } else { "f" })) {
            facts.push(fact(name, cat, "name", "{0}").with(v, cx.main_kind()));
        }
    }
    s.facts = facts;
    s
}

fn stock_gaps(cx: &Cx) -> Sheet {
    let mut s = Sheet::new(vec![
        col("pro", "Product", "product"),
        col("touch", "Purity", "percent"),
        col("st", "Now", "status"),
        col("out", "Empty for", "days"),
        col("left", "In stock", "weight"),
        col("outs", "Ran out", "count"),
        col("gap", "Usual days empty", "days"),
        col("long", "Longest empty", "days"),
        col("last", "Last ran out", "date"),
        col("fill", "Last refill", "date"),
        col("near", "Refilled at purity", "percent"),
        col("off", "Away from the purity", "move"),
        col("wt", "Refill weight", "weight"),
        col("fills", "Refills", "count"),
    ]);
    let (mut gaps_all, mut offs): (Vec<f64>, Vec<f64>) = Default::default();
    let mut out_now = 0i64;
    for f in cx.shelves.iter().filter(|f| f.outs > 0 || !f.refills.is_empty()) {
        let id = &cx.book().products[f.product].id;
        let gaps: Vec<f64> = f.refills.iter().filter_map(|r| r.gap).map(f64::from).collect();
        let mut d = doc! {"pro": id, "outs": f.outs as i64, "fills": f.refills.len() as i64, "st": if f.empty_since.is_some() { "Out of stock" } else if f.outs > 0 { "Back in stock" } else { "Never ran out" }};
        if f.touch > 0 {
            d.insert("touch", f.touch);
        }
        if let Some(x) = f.empty_since {
            out_now += 1;
            d.insert("out", i64::from(cx.today - x));
        }
        if let Some(w) = f.left {
            d.insert("left", w);
        }
        if !gaps.is_empty() {
            d.insert("gap", median(gaps.clone()).round() as i64);
            d.insert("long", gaps.iter().copied().fold(0.0, f64::max) as i64);
        }
        if let Some(x) = f.last_out {
            d.insert("last", day_string(x));
        }
        if let Some(r) = f.refills.last() {
            d.insert("fill", day_string(r.day));
            if f.touch > 0 {
                d.insert("near", r.touch);
                d.insert("off", r.touch - f.touch);
                offs.extend(f.refills.iter().map(|r| (r.touch - f.touch).abs() as f64));
            }
            if f.left.is_some() {
                d.insert("wt", r.weight);
            }
        }
        gaps_all.extend(gaps);
        s.row(format!("{id}:{}", f.touch), d);
    }
    if s.rows.is_empty() {
        return s.not_yet("No product has run out or been filled again yet.");
    }
    s.rows.sort_by_key(|(_, d)| (Reverse(d.contains_key("out")), Reverse(num(d, "outs") as i64), Reverse(num(d, "fills") as i64)));
    s.facts.push(fact("Out of stock now", out_now, "count", "product and purity"));
    if !gaps_all.is_empty() {
        s.facts.push(fact("Usual days empty", median(gaps_all.clone()).round() as i64, "days", format!("over {}", counted(gaps_all.len(), "refill", "refills"))));
    }
    if !offs.is_empty() {
        s.facts.push(fact("Refilled this near", (offs.iter().sum::<f64>() / offs.len() as f64).round() as i64, "percent", "purity away from the one that ran out, on average"));
    }
    s
}

// ---------- the business ----------

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

pub fn month_of(day: i32) -> String {
    let (y, m, _) = ymd_of_day(day);
    format!("{y:04}-{m:02}")
}

/// month_words writes 2026-12 as Dec 2026.
pub fn month_words(m: &str) -> String {
    let (y, n) = m.split_once('-').unwrap_or((m, ""));
    format!("{} {y}", MONTHS.get(n.parse::<usize>().unwrap_or(0).wrapping_sub(1)).copied().unwrap_or(""))
}

fn months(cx: &Cx) -> Sheet {
    #[derive(Default)]
    struct Month {
        sale: (i64, i64),
        buy: (i64, i64),
        profit: (i64, i64),
        bills: i64,
        fresh: i64,
    }
    let mut cols = vec![col("m", "Month", "month"), col("tag", "", "status")];
    if !cx.imit {
        for (key, label) in [("sf", "Sales"), ("bf", "Purchases"), ("pf", "Profit")] {
            cols.push(Col { key, label, kind: "fine", view: "fine" });
        }
    }
    for (key, label) in [("sm", "Sales"), ("bm", "Purchases"), ("pm", "Profit")] {
        cols.push(Col { key, label, kind: "money", view: if cx.imit { "" } else { "money" } });
    }
    cols.extend([col("n", "Bills", "count"), col("new", "New customers", "count")]);
    let mut s = Sheet { views: frame_views(cx.imit), ..Sheet::new(cols) };
    let mut by: BTreeMap<String, Month> = BTreeMap::new();
    for b in &cx.bills {
        let e = by.entry(month_of(b.day)).or_default();
        e.sale = (e.sale.0 + b.fine, e.sale.1 + b.paise);
        e.profit = (e.profit.0 + b.fine_profit, e.profit.1 + b.paise_profit);
        e.bills += i64::from(b.sale);
    }
    for r in &cx.book().purchases {
        if let Some(d) = r.date_day {
            let e = by.entry(month_of(d)).or_default();
            e.buy.0 += if cx.imit { 0 } else { r.lines.iter().map(|l| l.fine_mg_eff()).sum::<i64>() };
            e.buy.1 += r.amount_paise;
        }
    }
    for p in &cx.parties {
        if let Some(d) = p.days.first() {
            by.entry(month_of(*d)).or_default().fresh += 1;
        }
    }
    if by.is_empty() {
        return s.not_yet("No sales or purchases yet.");
    }
    let main = |x: (i64, i64)| if cx.imit { x.1 } else { x.0 };
    let top = |f: fn(&Month) -> (i64, i64)| by.iter().map(|(m, x)| (main(f(x)), m.clone())).filter(|x| x.0 > 0).max();
    let (top_sale, top_buy) = (top(|x| x.sale), top(|x| x.buy));
    let is = |t: &Option<(i64, String)>, m: &String| t.as_ref().is_some_and(|x| x.1 == *m);
    for (m, x) in by.iter().rev() {
        let mut d = doc! {"m": m, "n": x.bills, "new": x.fresh, "sm": x.sale.1, "bm": x.buy.1, "pm": x.profit.1};
        if !cx.imit {
            d.insert("sf", x.sale.0);
            d.insert("bf", x.buy.0);
            d.insert("pf", x.profit.0);
        }
        match (is(&top_sale, m), is(&top_buy, m)) {
            (true, true) => _ = d.insert("tag", "Highest sale and purchase"),
            (true, false) => _ = d.insert("tag", "Highest sale"),
            (false, true) => _ = d.insert("tag", "Highest purchase"),
            _ => {}
        }
        s.row(m, d);
    }
    if let Some((v, m)) = &top_sale {
        s.facts.push(fact("Highest sale", *v, cx.main_kind(), month_words(m)));
    }
    if let Some((v, m)) = &top_buy {
        s.facts.push(fact("Highest purchase", *v, cx.main_kind(), month_words(m)));
    }
    let now = month_of(cx.today);
    let this = by.get(&now);
    s.facts.push(fact("Sales this month", this.map_or(0, |x| main(x.sale)), cx.main_kind(), month_words(&now)));
    s.facts.push(fact("Purchases this month", this.map_or(0, |x| main(x.buy)), cx.main_kind(), month_words(&now)));
    // Every month in between is shown, also one without a bill: the last 24.
    let (y, m, _) = ymd_of_day(cx.today);
    let first = by.keys().next().cloned().unwrap_or(now);
    let list: Vec<String> = (0..24).rev().map(|k| y * 12 + m as i32 - 1 - k).map(|n| format!("{:04}-{:02}", n.div_euclid(12), n.rem_euclid(12) + 1)).filter(|x| *x >= first).collect();
    if list.len() >= 2 {
        let of = |f: fn(&Month) -> (i64, i64)| list.iter().map(|x| Some(by.get(x).map_or(0, |v| main(f(v))) as f64)).collect::<Vec<_>>();
        s.chart = Some(Chart {
            title: "Sales and purchases by month".into(),
            x: "month",
            kind: cx.main_kind(),
            series: vec![Series { name: "Sales".into(), values: of(|x| x.sale), bars: true, dashed: false }, Series { name: "Purchases".into(), values: of(|x| x.buy), bars: true, dashed: false }],
            xs: list,
            band: None,
            zero: true,
        });
    }
    s
}

fn profit(cx: &Cx) -> Sheet {
    let mut cols = vec![col("t", "Time", "text")];
    if !cx.imit {
        cols.extend([col("sf", "Fine sold", "fine"), col("cf", "Its fine cost", "fine"), col("pf", "Fine profit", "fine"), col("mar", "Of fine sold", "percent")]);
    }
    cols.extend([col("sm", "Money billed", "money"), col("pm", "Money profit", "money"), col("n", "Bills", "count")]);
    let mut s = Sheet::new(cols);
    if cx.bills.is_empty() {
        return s.not_yet(NO_SALES);
    }
    let (y, m, _) = ymd_of_day(cx.today);
    let year = |y: i32| day_number(&format!("{y:04}-04-01")).unwrap_or(0);
    let fy = if m >= 4 { y } else { y - 1 };
    let t = cx.today;
    let frames: Vec<(&str, String, i32, i32)> = vec![
        ("today", "Today".into(), t, t),
        ("d7", "Last 7 days".into(), t - 6, t),
        ("d30", "Last 30 days".into(), t - 29, t),
        ("d90", "Last 90 days".into(), t - 89, t),
        ("d365", "Last 365 days".into(), t - 364, t),
        ("fy", format!("This financial year ({fy}–{:02})", (fy + 1) % 100), year(fy), t),
        ("fy1", format!("Last financial year ({}–{:02})", fy - 1, fy % 100), year(fy - 1), year(fy) - 1),
        ("all", "In all".into(), i32::MIN, t),
    ];
    for (key, name, from, to) in frames {
        let (mut sale, mut cost, mut fine, mut paise, mut paise_profit, mut n) = (0i64, 0i64, 0i64, 0i64, 0i64, 0i64);
        for b in cx.bills.iter().filter(|b| (from..=to).contains(&b.day)) {
            sale += b.sale_fine;
            cost += b.cost_fine;
            fine += b.fine_profit;
            paise += b.paise;
            paise_profit += b.paise_profit;
            n += i64::from(b.sale);
        }
        let mut d = doc! {"t": &name, "sm": paise, "pm": paise_profit, "n": n};
        if !cx.imit {
            d.insert("sf", sale);
            d.insert("cf", cost);
            d.insert("pf", fine);
            if sale > 0 {
                d.insert("mar", bps(fine as f64 / sale as f64));
            }
        }
        if matches!(key, "today" | "d7" | "d30" | "fy") {
            s.facts.push(if cx.imit { fact(&name, paise_profit, "money", "") } else { fact(&name, fine, "fine", "and {0} in money").with(paise_profit, "money") });
        }
        s.row(key, d);
    }
    // The profit of each week, the last 26, a week beginning on Monday.
    let monday = |d: i32| d - (calendar::weekday(d) + 6) % 7;
    let mut weeks: BTreeMap<i32, f64> = BTreeMap::new();
    for b in &cx.bills {
        *weeks.entry(monday(b.day)).or_default() += cx.profit_of(b) as f64;
    }
    let first = weeks.keys().next().copied().unwrap_or(t);
    let list: Vec<i32> = (0..26).rev().map(|k| monday(t) - 7 * k).filter(|w| *w >= first).collect();
    if list.len() >= 3 {
        s.chart = Some(Chart {
            title: "Profit by week".into(),
            x: "date",
            kind: cx.main_kind(),
            series: vec![Series { name: "Profit".into(), values: list.iter().map(|w| Some(weeks.get(w).copied().unwrap_or(0.0))).collect(), bars: true, dashed: false }],
            xs: list.into_iter().map(day_string).collect(),
            band: None,
            zero: true,
        });
    }
    s
}

// ---------- the market ----------

/// clock_words is a moment today as 09:05, or with its day when it is another one.
fn clock_words(ms: i64) -> String {
    let t = crate::m::Time::from_ms(ms).chrono().with_timezone(&crate::general::util::ist());
    let day = ist_day_of_millis(ms);
    let hm = t.format("%H:%M");
    if day == today_number() { format!("{hm}") } else { format!("{} {} {hm}", t.format("%-d"), t.format("%b")) }
}

/// prices are every symbol's last price and moves, and today's minutes of the metal's own MCX contract.
pub async fn prices(a: &A, sym: &str) -> Sheet {
    let mut s = Sheet::new(vec![
        col("name", "Price of", "text"),
        col("last", "Last price", "price"),
        col("d1", "Since the last close", "move"),
        col("high", "Highest today", "price"),
        col("low", "Lowest today", "price"),
        col("d7", "In 7 days", "move"),
        col("d30", "In 30 days", "move"),
        col("n", "Minutes traded today", "count"),
        col("days", "Days kept", "count"),
    ]);
    let today = today_number();
    let bars = metalrates::day_bars(&a.old, today - 400).await;
    let mut minutes = 0usize;
    for (key, name) in metalrates::symbols() {
        let ticks = metalrates::today_ticks(key).await;
        minutes = minutes.max(ticks.len());
        let days = bars.get(key);
        let now = ticks.last().map(|t| t.1).or_else(|| days.and_then(|d| d.values().next_back()).map(|b| b.close));
        let Some(now) = now else { continue };
        let mut d = doc! {"name": name, "last": now};
        let since = |n: i32| days.and_then(|x| x.range(..=today - n).next_back()).filter(|x| x.1.close > 0.0).map(|x| bps(now / x.1.close - 1.0));
        for (k, n) in [("d1", 1), ("d7", 7), ("d30", 30)] {
            if let Some(m) = since(n) {
                d.insert(k, m);
            }
        }
        if let Some(b) = days.and_then(|x| x.get(&today)) {
            d.insert("high", b.high);
            d.insert("low", b.low);
            d.insert("n", b.minutes);
        }
        d.insert("days", days.map_or(0, |x| x.len()) as i64);
        s.row(key, d);
    }
    if s.rows.is_empty() {
        return s.not_yet("No price has been read yet.");
    }
    let clock = calendar::clock(now().ms());
    let turns = if clock.turns > 0 { format!("{} {}", if clock.mcx { "until" } else { "opens" }, clock_words(clock.turns)) } else { String::new() };
    s.facts.push(fact("MCX", if clock.mcx { "Trading" } else { "Closed" }, "status", if clock.holiday.is_empty() { turns } else { format!("{turns} · {}", clock.holiday) }));
    s.facts.push(fact("World market", if clock.world { "Trading" } else { "Closed" }, "status", "COMEX, New York"));
    s.facts.push(fact("Minutes stored today", minutes as i64, "count", "trading or not"));
    let key = if sym == "GOLD" { "mcxgold" } else { "mcxsilver" };
    let ticks = metalrates::today_ticks(key).await;
    if ticks.len() >= 5 && !sym.is_empty() {
        // Two lines: the price while MCX traded, and the still one of the minutes it did not.
        let line = |open: bool| ticks.iter().map(|t| (t.2 == open).then_some(t.1)).collect::<Vec<_>>();
        s.chart = Some(Chart {
            title: if sym == "GOLD" { "MCX gold today, every minute" } else { "MCX silver today, every minute" }.into(),
            xs: ticks.iter().map(|t| ((t.0 / 1000 + 19_800).rem_euclid(86_400) / 60).to_string()).collect(),
            x: "time",
            kind: "price",
            series: vec![Series { name: "Trading".into(), values: line(true), ..Default::default() }, Series { name: "Not trading".into(), values: line(false), dashed: true, bars: false }],
            band: None,
            zero: false,
        });
    }
    s
}

/// market_days are the days of the year ahead (and the last month) that a market does not trade as usual.
pub fn market_days() -> Sheet {
    let mut s = Sheet::new(vec![col("day", "Day", "date"), col("ex", "Market", "text"), col("name", "Holiday", "text"), col("st", "Session", "status"), col("open", "Open (India time)", "text")]);
    let today = today_number();
    let hm = |m: i64| format!("{:02}:{:02}", m / 60, m % 60);
    for d in calendar::days(today - 30, today + 400) {
        let weekend = matches!(calendar::weekday(d.day), 0 | 6);
        // A holiday on a weekend changes nothing, but a session held on one does.
        if weekend && (d.closed || d.ex != calendar::MCX) {
            continue;
        }
        let st = match (d.closed, d.ex.as_str()) {
            (true, _) => "Closed",
            (false, calendar::MCX) if weekend => "Special session",
            (false, calendar::MCX) if d.from >= 16 * 60 => "Evening only",
            _ => "Short day",
        };
        let market = match d.ex.as_str() {
            calendar::MCX => "MCX, India",
            calendar::COMEX => "COMEX, New York",
            "LONDON" => "London",
            "SHANGHAI" => "Shanghai",
            x => x,
        };
        let mut row = doc! {"day": day_string(d.day), "ex": market, "name": &d.name, "st": st};
        if d.to > d.from {
            row.insert("open", format!("{} – {}", hm(d.from), hm(d.to)));
        }
        s.row(format!("{}:{}", d.ex, day_string(d.day)), row);
    }
    if s.rows.is_empty() {
        return s.not_yet("The market calendars have not been read yet.");
    }
    // The coming ones first, then the ones that have passed.
    let now = day_string(today);
    s.rows.sort_by_key(|(_, d)| (d.get_str("day").unwrap_or_default() < now.as_str(), d.get_str("day").unwrap_or_default().to_string()));
    let ahead = calendar::days(today + 1, today + 400);
    if let Some(d) = ahead.iter().find(|d| d.ex == calendar::MCX && d.closed && !matches!(calendar::weekday(d.day), 0 | 6)) {
        s.facts.push(fact("MCX closed next on", day_string(d.day), "date", &d.name));
    }
    let (y, m, _) = ymd_of_day(today);
    let end = day_number(&format!("{:04}-{:02}-01", if m == 12 { y + 1 } else { y }, m % 12 + 1)).unwrap_or(today + 1) - 1;
    s.facts.push(fact("Trading days left this month", (today..=end).filter(|d| calendar::is_trading_day(*d)).count() as i64, "count", "MCX, today included"));
    if !calendar::listed(y + 1) {
        s.facts.push(fact("Next year's MCX list", "Not out yet", "text", "its fixed holidays are used until then"));
    }
    s
}

/// news are the last headlines, each with what its words point to for the metal (blank for an imitation one).
pub async fn news(a: &A, sym: &str) -> Sheet {
    let mut cols = vec![col("at", "Time", "when"), col("news", "Headline", "link"), col("src", "Paper", "name"), col("region", "Region", "text"), col("topic", "Subject", "text")];
    if !sym.is_empty() {
        cols.push(col("score", "Points to, next day", "score"));
    }
    let mut s = Sheet::new(cols);
    let today = today_number();
    let list = news::headlines(a, today - 2, today, 1500).await;
    let model = if sym.is_empty() { None } else { Some(news::model(a, sym, "").await) };
    let day_ago = now().ms() - 86_400_000;
    let (mut india, mut world, mut sum) = (0i64, 0i64, 0.0);
    for (i, h) in list.iter().enumerate() {
        let score = model.as_ref().map(|m| m.score(&h.words));
        if h.at >= day_ago {
            *(if h.region == "india" { &mut india } else { &mut world }) += 1;
            sum += score.unwrap_or(0.0);
        }
        if i >= 200 {
            continue;
        }
        let mut d = doc! {"at": h.at, "news": {"t": &h.title, "h": &h.link}, "src": &h.src, "region": if h.region == "india" { "India" } else { "World" }, "topic": topic_words(&h.topic)};
        if let Some(x) = score {
            d.insert("score", (x * 1000.0).round() / 1000.0);
        }
        s.row(format!("{i}"), d);
    }
    if s.rows.is_empty() {
        return s.not_yet("No news has been read yet.");
    }
    s.facts.push(fact("Headlines in 24 hours", india + world, "count", format!("{india} of India, {world} of the world")));
    if !sym.is_empty() && india + world > 0 {
        s.facts.push(fact("They point to", (sum / (india + world) as f64 * 1000.0).round() / 1000.0, "score", "MCX the next day, against its usual move"));
    }
    s
}

pub fn topic_words(t: &str) -> &'static str {
    match t {
        "gold" => "Gold",
        "silver" => "Silver",
        "market" => "Markets",
        "business" => "Business",
        "politics" => "Politics",
        _ => "World",
    }
}
