//! The Retail invoices page's part of GET /api/page/retail (pages.rs): a page of the counter's bills, and what the page shows over
//! them: how many are paid, part paid and not paid, what the listed ones come to, the period's sales, weight and discount, what came in
//! over the counter by method, what is still owed on any date, the products sold most, the sales by day or month, and how many buyers
//! there are. GET /api/page/retail/shoppers lists those. The app worked these out from every retail bill before.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::sync::Arc;

use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use bson::{Bson, Document};
use rustc_hash::{FxHashMap, FxHashSet};
use serde_json::{json, Value};

use crate::general::book::day_number;
use crate::general::handlers::AppState;
use crate::general::pages::{in_metal, list_of, tenant, write, Tenant};
use crate::general::records_ext::{auth_kind, batch_names, gi64, gstr};
use crate::ops::{ist_today, AppErr};

/// Asked is what the page asks: words that every bill listed must hold, the period (from and to, days, either may be blank), the tab,
/// the order and how many rows. export: every one of them, for the spreadsheet.
pub(super) struct Asked<'a> {
    pub words: Vec<&'a str>,
    pub from: &'a str,
    pub to: &'a str,
    pub paid: &'a str,
    pub sort: &'a str,
    pub page: usize,
    pub limit: usize,
    pub export: bool,
}

/// The rows a page can hold: the app asks for fifty more each time, from the first.
const MOST_ROWS: usize = 5000;
/// A period of more days than this shows its sales by month.
const BY_DAY: i32 = 62;
const TOP_PRODUCTS: usize = 6;

fn text<'a>(d: &'a Document, k: &str) -> &'a str {
    d.get_str(k).unwrap_or_default()
}

fn docs_in<'a>(d: &'a Document, k: &str) -> impl Iterator<Item = &'a Document> {
    d.get_array(k).ok().into_iter().flatten().filter_map(Bson::as_document)
}

/// owes is what a bill still waits for.
fn owes(d: &Document) -> i64 {
    (gi64(d, "amt") - gi64(d, "paid")).max(0)
}

fn paid_state(d: &Document) -> &'static str {
    let (amount, paid) = (gi64(d, "amt"), gi64(d, "paid"));
    if paid >= amount {
        "paid"
    } else if paid > 0 {
        "part"
    } else {
        "unpaid"
    }
}

/// A line's weight: net of its bags, else as weighed.
fn line_weight(l: &Document) -> i64 {
    Some(gi64(l, "net")).filter(|n| *n != 0).unwrap_or_else(|| gi64(l, "wt"))
}

/// Names is the products on the bills by ID, and the IDs RAM knows no name for (deleted since): None.
type Names = FxHashMap<String, Option<String>>;

/// names reads the names of the products on the bills from the products in RAM.
pub(super) fn names<'a>(t: &Tenant, bills: impl Iterator<Item = &'a Arc<Document>>) -> Names {
    let mut out = Names::default();
    for l in bills.flat_map(|b| docs_in(b, "lines")) {
        let id = text(l, "pro_id");
        if !id.is_empty() && !out.contains_key(id) {
            out.insert(id.to_string(), t.doc("products", id).map(|p| gstr(p, "name")));
        }
    }
    out
}

/// answer is the reply for the Retail invoices page: bills are the metal's, the newest saved first.
pub(super) async fn answer(state: &AppState, tid: &str, bills: &[Arc<Document>], mut names: Names, ask: &Asked<'_>) -> Response {
    let gone: FxHashSet<String> = names.iter().filter(|(_, n)| n.is_none()).map(|(id, _)| id.clone()).collect();
    names.extend(batch_names(state, tid, "products", gone).await.into_iter().map(|(id, n)| (id, Some(n))));
    // A line goes by its product's name today, or as it was typed.
    let called = |l: &Document| -> String { names.get(text(l, "pro_id")).cloned().flatten().unwrap_or_else(|| gstr(l, "desc")) };
    let inside = |date: &str| (ask.from.is_empty() || date >= ask.from) && (ask.to.is_empty() || date <= ask.to);
    let period: Vec<&Arc<Document>> = bills.iter().filter(|b| inside(text(b, "date"))).collect();

    let hay = |b: &Document| -> String {
        let phones: Vec<&str> = b.get_array("phones").ok().into_iter().flatten().filter_map(Bson::as_str).collect();
        let lines: Vec<String> = docs_in(b, "lines").map(called).collect();
        format!("{} {} {} {} {} {} {}", text(b, "code"), text(b, "name"), text(b, "bus_n"), phones.join(" "), text(b, "city"), text(b, "state"), lines.join(" ")).to_lowercase()
    };
    let mut counts: BTreeMap<&str, usize> = ["all", "unpaid", "part", "paid"].into_iter().map(|k| (k, 0)).collect();
    let mut listed: Vec<&Arc<Document>> = Vec::new();
    for b in period.iter().copied().filter(|b| ask.words.is_empty() || { let hay = hay(b); ask.words.iter().all(|w| hay.contains(w)) }) {
        let p = paid_state(b);
        *counts.entry("all").or_default() += 1;
        *counts.entry(p).or_default() += 1;
        if ask.paid == "all" || ask.paid == p {
            listed.push(b);
        }
    }
    let when = |b: &Document| (gstr(b, "date"), gstr(b, "code"));
    match ask.sort {
        "old" => listed.sort_by_cached_key(|b| when(b)),
        "big" => listed.sort_by_key(|b| Reverse(gi64(b, "amt"))),
        "due" => listed.sort_by_key(|b| Reverse(owes(b))),
        _ => listed.sort_by_cached_key(|b| Reverse(when(b))),
    }
    let total = listed.len();
    let limit = if ask.export { 5000 } else { ask.limit.clamp(1, MOST_ROWS) };
    let page = ask.page.clamp(1, total.div_ceil(limit).max(1));
    let rows: Vec<Arc<Document>> = listed.iter().copied().skip((page - 1) * limit).take(limit).cloned().collect();
    let data: Vec<Value> = write(state, tid, "retail", &rows).await.into_iter().map(Value::Object).collect();
    let mut reply = json!({ "message": format!("{total} retail bills found"), "data": data, "total": total, "page": page, "limit": limit, "counts": counts, "statuses": {} });
    if !ask.export {
        reply["retail"] = json!({
            "bills": bills.len(),
            "listed": { "amountPaise": listed.iter().map(|b| gi64(b, "amt")).sum::<i64>(), "paidPaise": listed.iter().map(|b| gi64(b, "paid").min(gi64(b, "amt"))).sum::<i64>(), "duePaise": listed.iter().map(|b| owes(b)).sum::<i64>() },
            "period": {
                "count": period.len(), "salesPaise": period.iter().map(|b| gi64(b, "amt")).sum::<i64>(), "discountPaise": period.iter().map(|b| gi64(b, "disc")).sum::<i64>(),
                "weightMg": period.iter().flat_map(|b| docs_in(b, "lines")).map(line_weight).sum::<i64>(),
            },
            "received": received(bills, inside),
            // What is still owed counts every bill, whatever its date.
            "owed": { "duePaise": bills.iter().map(|b| owes(b)).sum::<i64>(), "count": bills.iter().filter(|b| owes(b) > 0).count() },
            "top": top(&period, called), "trend": trend(&period, ask), "buyers": shoppers(bills).len(),
        });
    }
    (StatusCode::OK, axum::Json(reply)).into_response()
}

/// received is what came in over the counter in the period, from the payments taken on every bill (a later payment of an old bill
/// too): how much, in how many payments, by method (the most first), and the change handed back.
fn received(bills: &[Arc<Document>], inside: impl Fn(&str) -> bool) -> Value {
    let (mut paise, mut count, mut back) = (0, 0, 0);
    let mut methods: Vec<(&str, i64)> = Vec::new();
    for p in bills.iter().flat_map(|b| docs_in(b, "pays")).filter(|p| inside(text(p, "date"))) {
        paise += gi64(p, "amt");
        back += gi64(p, "ret");
        count += 1;
        for x in docs_in(p, "parts") {
            let method = Some(text(x, "method")).filter(|m| !m.is_empty()).unwrap_or("Cash");
            match methods.iter_mut().find(|m| m.0 == method) {
                Some(m) => m.1 += gi64(x, "amt"),
                None => methods.push((method, gi64(x, "amt"))),
            }
        }
    }
    methods.sort_by_key(|m| Reverse(m.1));
    json!({ "paise": paise, "count": count, "backPaise": back, "methods": methods.iter().map(|(method, paise)| json!({ "method": method, "paise": paise })).collect::<Vec<_>>() })
}

/// top is the products sold most in the period, by amount.
fn top(period: &[&Arc<Document>], called: impl Fn(&Document) -> String) -> Value {
    struct Sold {
        name: String,
        mg: i64,
        paise: i64,
        bills: usize,
        last: usize,
    }
    let mut at: FxHashMap<String, usize> = FxHashMap::default();
    let mut sold: Vec<Sold> = Vec::new();
    for (n, l) in period.iter().enumerate().flat_map(|(n, b)| docs_in(b, "lines").map(move |l| (n, l))) {
        let id = text(l, "pro_id");
        let i = *at.entry(if id.is_empty() { called(l) } else { id.to_string() }).or_insert_with(|| {
            sold.push(Sold { name: called(l), mg: 0, paise: 0, bills: 0, last: usize::MAX });
            sold.len() - 1
        });
        let s = &mut sold[i];
        s.mg += line_weight(l);
        s.paise += gi64(l, "amt");
        // A bill with the product on two lines is one bill.
        s.bills += usize::from(s.last != n);
        s.last = n;
    }
    sold.sort_by_key(|s| Reverse(s.paise));
    sold.iter().take(TOP_PRODUCTS).map(|s| json!({ "name": s.name, "weightMg": s.mg, "paise": s.paise, "bills": s.bills })).collect()
}

/// trend is the period's sales by day, or by month when it is longer than two months: from its first day (or its first bill's) to its
/// last (or today), and what each day or month with bills came to, as [day or month, paise, bills].
fn trend(period: &[&Arc<Document>], ask: &Asked) -> Value {
    if period.is_empty() {
        return Value::Null;
    }
    let today = ist_today();
    let first = if ask.from.is_empty() { period.iter().map(|b| text(b, "date")).chain([today.as_str()]).min().unwrap_or_default() } else { ask.from };
    let last = if ask.to.is_empty() { today.as_str() } else { ask.to };
    let days = match (day_number(first), day_number(last)) {
        (Some(a), Some(b)) => b - a + 1,
        _ => 0,
    };
    let monthly = days > BY_DAY;
    let mut sums: BTreeMap<&str, (i64, usize)> = BTreeMap::new();
    for b in period {
        let date = text(b, "date");
        let s = sums.entry(if monthly { date.get(..7).unwrap_or(date) } else { date }).or_default();
        s.0 += gi64(b, "amt");
        s.1 += 1;
    }
    json!({ "first": first, "last": last, "monthly": monthly, "sums": sums.iter().map(|(k, (paise, n))| json!([k, paise, n])).collect::<Vec<_>>() })
}

/// Shopper is one person of the page's Buyers tab: one a name and its phones, with their bills of any date, what they bought and what
/// those still wait for.
struct Shopper<'a> {
    name: &'a str,
    phones: Vec<&'a str>,
    city: &'a str,
    state: &'a str,
    bills: usize,
    bought: i64,
    owes: i64,
    last: &'a str,
}

/// shoppers are those people, the ones who owe most first, then the latest to come.
fn shoppers(bills: &[Arc<Document>]) -> Vec<Shopper<'_>> {
    let mut at: FxHashMap<String, usize> = FxHashMap::default();
    let mut out: Vec<Shopper> = Vec::new();
    for b in bills {
        let phones: Vec<&str> = b.get_array("phones").ok().into_iter().flatten().filter_map(Bson::as_str).collect();
        let i = *at.entry(format!("{}|{}", text(b, "name").to_lowercase(), phones.join(","))).or_insert_with(|| {
            out.push(Shopper { name: text(b, "name"), phones, city: text(b, "city"), state: "", bills: 0, bought: 0, owes: 0, last: "" });
            out.len() - 1
        });
        let s = &mut out[i];
        s.bills += 1;
        s.bought += gi64(b, "amt");
        s.owes += owes(b);
        s.last = s.last.max(text(b, "date"));
        if s.state.is_empty() {
            s.state = text(b, "state");
        }
    }
    out.sort_by(|a, b| b.owes.cmp(&a.owes).then_with(|| b.last.cmp(a.last)));
    out
}

/// GET /api/page/retail/shoppers?metal=&q=&limit=: the Buyers tab of the Retail invoices page, in one metal: those whose name, phones,
/// city and state hold every word of q, and how many there are.
pub(super) async fn get_shoppers(state: &AppState, headers: &HeaderMap, metal: &str, q: &str, limit: usize) -> Response {
    let actor = match auth_kind(state, &Method::GET, headers, "retail", false).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    let mut bills = match tenant(state, &actor.tenant_id, &["retail"]).await {
        Ok(mut t) => list_of(&mut t, "retail"),
        Err(e) => return AppErr::Internal(e).into_response("shoppers_lists"),
    };
    bills.retain(|b| in_metal("retail", b, metal));
    let q = q.to_lowercase();
    let words: Vec<&str> = q.split_whitespace().collect();
    let found: Vec<Shopper> = shoppers(&bills)
        .into_iter()
        .filter(|s| words.is_empty() || { let hay = format!("{} {} {} {}", s.name, s.phones.join(" "), s.city, s.state).to_lowercase(); words.iter().all(|w| hay.contains(w)) })
        .collect();
    let rows: Vec<Value> = found
        .iter()
        .take(limit.clamp(1, MOST_ROWS))
        .map(|s| json!({ "name": s.name, "phones": s.phones, "city": s.city, "state": s.state, "bills": s.bills, "boughtPaise": s.bought, "owesPaise": s.owes, "last": s.last }))
        .collect();
    (StatusCode::OK, axum::Json(json!({ "message": format!("{} buyers", found.len()), "data": rows, "total": found.len() }))).into_response()
}
