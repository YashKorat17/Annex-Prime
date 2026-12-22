//! The app's paid-state and credit-score rules (frontend/src/lib/algorithms.ts settle and invoiceStates, types.ts
//! creditScore), ported so the server answers a list page with each invoice's Paid / Part paid / Unpaid and each
//! customer's "Pays in" without the app holding every bill. Keep both in step: the same inputs give the same answer.

use std::sync::Arc;

use bson::{Bson, Document};
use rustc_hash::FxHashMap;
use serde_json::{json, Value};

use crate::models::metal_from_bson;
use crate::general::records_ext::{gbool, gi64, gstr};

pub struct Bill {
    pub id: String,
    pub date: String,
    pub amount: i64,
    pub fine: i64,
    pub linked: i64,
    pub paid: bool,
}

pub struct Credit {
    pub date: String,
    pub amount: i64,
    pub fine: i64,
}

#[derive(Clone)]
pub struct Settled {
    pub paid_paise: i64,
    pub paid_fine: i64,
    pub due_paise: i64,
    pub due_fine: i64,
    pub status: &'static str,
}

/// algorithms.ts settle: bills paid by what they link, then credits that match a bill exactly, then oldest first.
pub fn settle(bills: &[Bill], credits: &[Credit], owed: Option<(i64, i64)>) -> Vec<Settled> {
    let mut order: Vec<usize> = (0..bills.len()).collect();
    order.sort_by(|&a, &b| bills[a].date.cmp(&bills[b].date).then(a.cmp(&b)));
    let (mut ask_p, mut ask_f) = (0i64, 0i64);
    let mut out: Vec<Settled> = bills
        .iter()
        .map(|b| {
            let (mut pp, mut pf) = (b.linked.clamp(0, b.amount.max(0)), 0i64);
            if b.paid {
                pp = b.amount.max(0);
                pf = b.fine.max(0);
            }
            let s = Settled { paid_paise: pp, paid_fine: pf, due_paise: b.amount.max(0) - pp, due_fine: b.fine.max(0) - pf, status: "unpaid" };
            ask_p += s.due_paise;
            ask_f += s.due_fine;
            s
        })
        .collect();
    let (mut pool_p, mut pool_f) = (0i64, 0i64);
    match owed {
        Some((op, of)) => {
            pool_p = (ask_p - op.max(0)).max(0) + (-op).max(0);
            pool_f = (ask_f - of.max(0)).max(0) + (-of).max(0);
        }
        None => {
            for c in credits {
                pool_p += c.amount.max(0);
                pool_f += c.fine.max(0);
            }
        }
    }
    let mut cs: Vec<(usize, &Credit)> = credits.iter().enumerate().collect();
    cs.sort_by(|a, b| a.1.date.cmp(&b.1.date).then(a.0.cmp(&b.0)));
    for (_, c) in cs {
        if (c.amount <= 0 && c.fine <= 0) || c.amount < 0 || c.fine < 0 || c.amount > pool_p || c.fine > pool_f {
            continue;
        }
        for &i in &order {
            let s = &mut out[i];
            if s.due_paise == c.amount && s.due_fine == c.fine && (c.date.is_empty() || bills[i].date <= c.date) {
                s.paid_paise += s.due_paise;
                s.paid_fine += s.due_fine;
                s.due_paise = 0;
                s.due_fine = 0;
                pool_p -= c.amount;
                pool_f -= c.fine;
                break;
            }
        }
    }
    for &i in &order {
        let s = &mut out[i];
        let p = s.due_paise.min(pool_p);
        if p > 0 {
            s.paid_paise += p;
            s.due_paise -= p;
            pool_p -= p;
        }
        let f = s.due_fine.min(pool_f);
        if f > 0 {
            s.paid_fine += f;
            s.due_fine -= f;
            pool_f -= f;
        }
    }
    for s in &mut out {
        s.status = if s.due_paise <= 0 && s.due_fine <= 0 { "paid" } else if s.paid_paise > 0 || s.paid_fine > 0 { "partial" } else { "unpaid" };
    }
    out
}

pub fn sign_of(kind_type: &str) -> i64 {
    match if kind_type.is_empty() { "sales" } else { kind_type } {
        "sales" | "retail" | "purchase_return" => 1,
        "purchase" | "sales_return" => -1,
        _ => 0,
    }
}

/// A document's metal name ("Gold"), from its stored code.
pub fn metal(d: &Document) -> String {
    metal_from_bson(&gstr(d, "c"))
}

/// types.ts docFine: the fine of a bill's lines in the bill's own metal.
pub fn doc_fine(d: &Document) -> i64 {
    let m = gstr(d, "c");
    d.get_array("lines").map(|a| a.iter().filter_map(Bson::as_document).filter(|l| gstr(l, "c") == m).map(|l| gi64(l, "fine")).sum()).unwrap_or(0)
}

/// types.ts amountOf and fineOf for a customer: what they owe in a metal (negative: what is owed to them).
pub fn amount_of(c: &Document, metal: &str) -> i64 {
    c.get_document("cl_ax").ok().map(|m| gi64(m, metal)).unwrap_or(0)
}
pub fn fine_of(c: &Document, metal: &str) -> i64 {
    match metal {
        "Gold" => gi64(c, "cl_fg"),
        "Silver" => gi64(c, "cl_fs"),
        _ => c.get_document("cl_fx").ok().map(|m| gi64(m, metal)).unwrap_or(0),
    }
}

fn posted(d: &Document) -> bool {
    !gbool(d, "is_delete") && matches!(gstr(d, "status").as_str(), "issued" | "partial" | "paid")
}

/// algorithms.ts invoiceStates: every posted invoice's settled state, each party's bills of one metal and one side
/// settled against its payments that name no bill and its balance in the books.
pub fn invoice_states(invoices: &[Arc<Document>], payments: &[Arc<Document>], customers: &FxHashMap<String, Arc<Document>>) -> FxHashMap<String, Settled> {
    struct G {
        party: String,
        metal: String,
        sign: i64,
        bills: Vec<Bill>,
        credits: Vec<Credit>,
    }
    let mut groups: FxHashMap<(String, String, i64), G> = FxHashMap::default();
    fn group<'a>(groups: &'a mut FxHashMap<(String, String, i64), G>, party: &str, metal: &str, sign: i64) -> &'a mut G {
        groups.entry((party.to_string(), metal.to_string(), sign)).or_insert_with(|| G { party: party.into(), metal: metal.into(), sign, bills: vec![], credits: vec![] })
    }
    // Bills in the list's order (newest first), as the app's records are.
    for d in invoices {
        let party = gstr(d, "cus_id");
        if !posted(d) || party.is_empty() {
            continue;
        }
        let sign = sign_of(&gstr(d, "type"));
        if sign == 1 || sign == -1 {
            group(&mut groups, &party, &metal(d), sign).bills.push(Bill { id: gstr(d, "_id"), date: gstr(d, "date"), amount: gi64(d, "amt"), fine: doc_fine(d), linked: gi64(d, "paid"), paid: gstr(d, "status") == "paid" });
        }
    }
    for d in payments {
        let party = gstr(d, "cus_id");
        if gbool(d, "is_delete") || gstr(d, "status") != "completed" || party.is_empty() || !gstr(d, "inv_id").is_empty() {
            continue;
        }
        let sign = if gstr(d, "dir") == "paid" { -1 } else { 1 };
        group(&mut groups, &party, &metal(d), sign).credits.push(Credit { date: gstr(d, "date"), amount: gi64(d, "amt"), fine: gi64(d, "fine") });
    }
    let mut out = FxHashMap::default();
    for g in groups.into_values() {
        if g.bills.is_empty() {
            continue;
        }
        let owed = customers.get(&g.party).map(|p| ((g.sign * amount_of(p, &g.metal)).max(0), (g.sign * fine_of(p, &g.metal)).max(0)));
        for (b, s) in g.bills.iter().zip(settle(&g.bills, &g.credits, owed)) {
            out.insert(b.id.clone(), s);
        }
    }
    out
}

/// A settled state in the app's words (algorithms.ts billStatus): unpaid shows as issued.
pub fn bill_status(s: &Settled) -> &'static str {
    if s.status == "unpaid" { "issued" } else { s.status }
}

fn day_count(from: &str, to: &str) -> i64 {
    let p = |s: &str| chrono::NaiveDate::parse_from_str(s.get(..10).unwrap_or(s), "%Y-%m-%d").ok();
    match (p(from), p(to)) {
        (Some(a), Some(b)) => (b - a).num_days().max(0),
        _ => 0,
    }
}

/// Payer is how one customer pays in one metal: the days each bill took to be paid off, in the order they were, and
/// what is still open.
#[derive(Default, Clone)]
pub struct Payer {
    pub took: Vec<i64>,
    pub open: usize,
    pub oldest_open: i64,
    /// days since the last sales bill
    pub last_sale: Option<i64>,
}

impl Payer {
    /// avg is the average days from a sales bill to its last rupee and gram paid.
    pub fn avg(&self) -> Option<i64> {
        if self.took.is_empty() { None } else { Some(((self.took.iter().sum::<i64>() as f64) / self.took.len() as f64).round() as i64) }
    }
    /// tone is green for 30 days or less, black up to 60, red more, by the average or the oldest open bill.
    pub fn tone(&self) -> &'static str {
        let worst = self.avg().unwrap_or(0).max(self.oldest_open);
        if self.took.is_empty() && self.open == 0 { "none" } else if worst <= 30 { "green" } else if worst <= 60 { "black" } else { "red" }
    }
}

/// types.ts creditScore for one customer in one metal: the average days from a sales bill to its last rupee and gram
/// paid, the oldest bill still open, and the tone. `docs` are the customer's invoices (true) and payments (false),
/// oldest saved first.
pub fn credit_score(docs: &[(bool, Arc<Document>)], metal_name: &str, today: &str) -> Value {
    let c = payer(docs, metal_name, today);
    json!({ "avgDays": c.avg(), "paid": c.took.len(), "open": c.open, "oldestOpenDays": c.oldest_open, "lastInvoiceDays": c.last_sale, "tone": c.tone() })
}

/// payer walks a customer's bills and payments in order, each payment paying the oldest bills first.
pub fn payer(docs: &[(bool, Arc<Document>)], metal_name: &str, today: &str) -> Payer {
    struct Open {
        date: String,
        paise: i64,
        fine: FxHashMap<String, i64>,
    }
    let mut list: Vec<&(bool, Arc<Document>)> = docs
        .iter()
        .filter(|(inv, d)| {
            !gbool(d, "is_delete")
                && (metal_name.is_empty() || metal(d) == metal_name)
                && if *inv { matches!(gstr(d, "status").as_str(), "issued" | "partial" | "paid") } else { gstr(d, "status") == "completed" }
        })
        .collect();
    // By date, a bill before a payment of the same day (a stable sort keeps the saved order otherwise).
    list.sort_by(|a, b| gstr(&a.1, "date").cmp(&gstr(&b.1, "date")).then((!a.0).cmp(&!b.0)));
    let mut open: Vec<Open> = Vec::new();
    let mut took: Vec<i64> = Vec::new();
    let (mut spare_p, mut spare_f): (i64, FxHashMap<String, i64>) = (0, FxHashMap::default());
    // Takes up to `left` off the oldest bills' balance (money, or one metal's fine), calling back with each part taken.
    fn pay(open: &mut [Open], mut left: i64, metal: Option<&str>, mut took: impl FnMut(&mut Open, i64)) -> i64 {
        for b in open.iter_mut() {
            if left <= 0 {
                break;
            }
            let have = match metal { None => b.paise, Some(m) => *b.fine.get(m).unwrap_or(&0) };
            let part = have.min(left);
            if part > 0 {
                match metal { None => b.paise -= part, Some(m) => *b.fine.entry(m.to_string()).or_insert(0) -= part };
                left -= part;
                took(b, part);
            }
        }
        left
    }
    let close = |open: &mut Vec<Open>, took: &mut Vec<i64>, date: &str| {
        let mut i = open.len();
        while i > 0 {
            i -= 1;
            if open[i].paise <= 0 && open[i].fine.values().all(|v| *v <= 0) {
                took.push(day_count(&open[i].date, date));
                open.remove(i);
            }
        }
    };
    let mut last_sale = String::new();
    for (inv, d) in list {
        let (date, m) = (gstr(d, "date"), metal(d));
        if *inv {
            let fine = doc_fine(d);
            let amount = gi64(d, "amt");
            if sign_of(&gstr(d, "type")) < 0 {
                spare_p += pay(&mut open, amount, None, |_, _| {});
                if fine != 0 {
                    let left = pay(&mut open, fine, Some(&m), |_, _| {});
                    *spare_f.entry(m.clone()).or_insert(0) += left;
                }
                close(&mut open, &mut took, &date);
                continue;
            }
            last_sale = date.clone();
            // Money or fine paid ahead of the bill pays it at once.
            let use_p = spare_p.min(amount);
            let use_f = (*spare_f.get(&m).unwrap_or(&0)).min(fine.max(0));
            spare_p -= use_p;
            *spare_f.entry(m.clone()).or_insert(0) -= use_f;
            let mut f = FxHashMap::default();
            f.insert(m.clone(), fine - use_f);
            open.push(Open { date: date.clone(), paise: amount - use_p, fine: f });
            close(&mut open, &mut took, &date);
        } else if gstr(d, "dir") != "paid" {
            // A fine cut takes fine off the bills it pays and puts its rupees on those same bills.
            let (cut_f, cut_p) = (gi64(d, "cut_fine"), gi64(d, "cut_amt"));
            let rate = if cut_f != 0 { cut_p as f64 / cut_f as f64 } else { 0.0 };
            let left_cut = pay(&mut open, cut_f, Some(&m), |b, part| b.paise += (part as f64 * rate).round() as i64);
            if left_cut > 0 {
                *spare_f.entry(m.clone()).or_insert(0) += left_cut;
                spare_p -= (left_cut as f64 * rate).round() as i64;
            }
            spare_p += pay(&mut open, gi64(d, "amt"), None, |_, _| {});
            let fine = gi64(d, "fine");
            if fine != 0 {
                let left = pay(&mut open, fine, Some(&m), |_, _| {});
                *spare_f.entry(m.clone()).or_insert(0) += left;
            }
            close(&mut open, &mut took, &date);
        }
    }
    Payer {
        oldest_open: open.first().map(|b| day_count(&b.date, today)).unwrap_or(0),
        open: open.len(),
        took,
        last_sale: if last_sale.is_empty() { None } else { Some(day_count(&last_sale, today)) },
    }
}
