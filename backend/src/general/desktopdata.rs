//! AnnexOne Desktop's data (v1.71): what a layout, a label or the Studio may show of a company's records. Every module the
//! person's role reads is a source; a record comes with every variable its layout type prints (the business, the party,
//! lines and totals, balances), the record as the records API sends it (`record`, so any field of it can be printed), and
//! what it relates to: a customer's bills, payments, orders, estimates and works, a bill's party and products, a rack's
//! products, a work's employee. A label or page can then show a customer with their invoices. The desktop's token also
//! reads any other GET of the API (guard.rs desktop_reads); these are the ones made for it.
//!
//! Instant Print of a layout fills its job from here too (desktop.rs submit_print_job), so a printed label and the
//! designer's preview show the same values. Weights are grams with 3 decimals, touch a percent with 2 and money rupees,
//! as the web app's own layout variables (frontend layoutvars.ts) write them.

use std::sync::Arc;

use bson::Document;
use rustc_hash::FxHashMap;
use serde_json::{json, Map, Value};

use crate::auth::{can_read, AuthedActor};
use crate::general::apis;
use crate::general::handlers::AppState;
use crate::general::ledger::rate_milli_of;
use crate::mdl::{Company, Record};
use crate::ops::{ist_now, AppErr};
use crate::general::records_ext::gstr;
use crate::general::util::date_label;

/// SOURCES are the modules AnnexOne Desktop reads: kind, name and the layout types a record of it fills.
pub const SOURCES: [(&str, &str, &[&str]); 13] = [
    ("products", "Products", &["product", "rack", "custom"]),
    ("racks", "Racks", &["rack", "custom"]),
    ("customers", "Customers", &["customer", "statement", "custom"]),
    ("employees", "Employees", &["customer", "employee", "custom"]),
    ("invoices", "Invoices", &["invoice", "retail", "custom"]),
    ("retail", "Retail bills", &["retail", "invoice", "custom"]),
    ("estimates", "Estimates", &["invoice", "retail", "custom"]),
    ("orders", "Orders", &["invoice", "retail", "custom"]),
    ("payments", "Payments", &["payment", "custom"]),
    ("works", "Works", &["work", "custom"]),
    ("wages", "Wages", &["custom"]),
    ("expenses", "Expenses", &["custom"]),
    ("commodities", "Commodities", &["custom"]),
];

/// relations names what a record of a kind relates to: the key it comes under in the record's data, its name, the kind of
/// the records there and whether it is one record (an object) or a list.
pub fn relations(kind: &str) -> &'static [(&'static str, &'static str, &'static str, bool)] {
    match kind {
        "customers" => &[
            ("invoices", "Invoices", "invoices", true),
            ("retail", "Retail bills", "retail", true),
            ("estimates", "Estimates", "estimates", true),
            ("orders", "Orders", "orders", true),
            ("payments", "Payments", "payments", true),
            ("works", "Works charged to them", "works", true),
        ],
        "products" => &[("racks", "Racks holding it", "racks", true), ("invoices", "Invoices with it", "invoices", true), ("works", "Works on it", "works", true)],
        "racks" => &[("products", "Products on it", "products", true)],
        "invoices" | "retail" | "estimates" | "orders" => &[("party", "Party", "customers", false), ("products", "Products on it", "products", true), ("payments", "Payments set against it", "payments", true)],
        "payments" => &[("party", "Party", "customers", false), ("invoice", "Invoice it pays", "invoices", false)],
        "works" => &[("employee", "Employee", "employees", false), ("party", "Customer charged", "customers", false), ("products", "Products", "products", true)],
        "wages" => &[("employee", "Employee", "employees", false)],
        "employees" => &[("works", "Works", "works", true), ("wages", "Wages", "wages", true)],
        _ => &[],
    }
}

/// The kind a record's own type of layout is, when none is asked for.
pub fn type_of(kind: &str) -> &'static str {
    SOURCES.iter().find(|s| s.0 == kind).and_then(|s| s.2.first().copied()).unwrap_or("custom")
}

pub fn is_source(kind: &str) -> bool {
    SOURCES.iter().any(|s| s.0 == kind)
}

// ----- how values read -----

fn wt(mg: i64) -> String {
    if mg == 0 { String::new() } else { format!("{:.3}", mg as f64 / 1000.0) }
}
fn pct(bps: i64) -> String {
    if bps == 0 { String::new() } else { format!("{:.2}", bps as f64 / 100.0) }
}
/// money writes paise as the app does (en-IN, two decimals): ₹1,23,456.78.
pub fn money(paise: i64) -> String {
    let a = paise.unsigned_abs();
    let s = (a / 100).to_string();
    let grouped = if s.len() <= 3 {
        s
    } else {
        let (head, tail) = s.split_at(s.len() - 3);
        let mut parts = Vec::new();
        let mut i = head.len();
        while i > 2 {
            parts.push(&head[i - 2..i]);
            i -= 2;
        }
        parts.push(&head[..i]);
        parts.reverse();
        format!("{},{tail}", parts.join(","))
    };
    format!("{}₹{grouped}.{:02}", if paise < 0 { "-" } else { "" }, a % 100)
}
fn rs(paise: i64) -> String {
    if paise == 0 { String::new() } else { money(paise) }
}
/// rate writes a rate whole to its third decimal where it has one (₹4.252), as the app does; blank for none.
fn rate(paise: i64, milli: i64) -> String {
    let m = rate_milli_of(paise, milli);
    if m % 10 == 0 { rs(m / 10) } else { format!("{}{}", money(m / 10), m.unsigned_abs() % 10) }
}
fn grams(mg: i64) -> String {
    format!("{:.3} g", mg.unsigned_abs() as f64 / 1000.0)
}
/// owed reads a balance as the app does: receivable (they owe the business), payable, or Nil.
fn owed(v: i64, f: fn(i64) -> String) -> String {
    if v > 0 {
        format!("{} receivable", f(v))
    } else if v < 0 {
        format!("{} payable", f(-v))
    } else {
        "Nil".into()
    }
}
fn status(s: &str) -> String {
    match s {
        "paid" => "Paid",
        "partial" => "Part paid",
        "issued" => "Unpaid",
        "draft" => "Pending",
        "open" => "Open",
        "in_progress" | "working" => "In progress",
        "ready" => "Ready",
        "completed" => "Completed",
        "converted" => "Converted",
        "cancelled" => "Cancelled",
        "recorded" => "Recorded",
        "unpaid" => "Awaiting payment",
        o => o,
    }
    .to_string()
}
fn title_of(kind: &str, r: &Record) -> String {
    match kind {
        "estimates" => "ESTIMATE",
        "orders" => "ORDER",
        "payments" => if r.direction == "paid" { "PAYMENT VOUCHER" } else { "PAYMENT RECEIPT" },
        "works" => "WORK ENTRY",
        "retail" => "RETAIL INVOICE",
        "wages" => "WAGE",
        "expenses" => "EXPENSE",
        _ => match r.kind_type.as_str() {
            "purchase" => "PURCHASE INVOICE",
            "sales_return" => "SALES RETURN",
            "purchase_return" => "PURCHASE RETURN",
            _ if r.no_tax => "SALES INVOICE",
            _ => "TAX INVOICE",
        },
    }
    .to_string()
}

fn put(m: &mut Map<String, Value>, k: &str, v: impl Into<Value>) {
    m.insert(k.to_string(), v.into());
}

// ----- the company's records, as the page cache holds them -----

/// Records is a company's live records of the kinds asked for, by kind and ID, decoded once each when used.
pub struct Records {
    docs: FxHashMap<&'static str, Vec<Arc<Document>>>,
    /// The kinds whose people the person asking does not open: a bill still names its party, and no more than a bill has to.
    named_only: Vec<&'static str>,
}

impl Records {
    pub async fn load(state: &AppState, tid: &str, kinds: &[&'static str]) -> anyhow::Result<Self> {
        Ok(Records { docs: crate::general::pages::docs_of(state, tid, kinds).await?, named_only: Vec::new() })
    }
    /// for_role keeps the contacts of customers and employees from a role that does not open them.
    pub fn for_role(mut self, role: &str) -> Self {
        self.named_only = ["customers", "employees"].into_iter().filter(|k| !can_read(role, k)).collect();
        self
    }
    pub fn of(&self, kind: &str) -> &[Arc<Document>] {
        self.docs.get(kind).map(Vec::as_slice).unwrap_or(&[])
    }
    pub fn doc(&self, kind: &str, id: &str) -> Option<&Arc<Document>> {
        if id.is_empty() {
            return None;
        }
        self.of(kind).iter().find(|d| gstr(d, "_id") == id)
    }
    pub fn record(&self, kind: &str, id: &str) -> Option<Record> {
        let r = self.doc(kind, id).and_then(|d| decode(d))?;
        if !self.named_only.contains(&kind) {
            return Some(r);
        }
        Some(Record { id: r.id, kind: r.kind, code: r.code, name: r.name, business_name: r.business_name, city: r.city, state: r.state, gstin: r.gstin, ..Default::default() })
    }
}

pub fn decode(d: &Document) -> Option<Record> {
    crate::m::from_doc::<Record>(d.clone()).ok()
}

/// The kinds a record's data reads besides its own.
fn kinds_for(kind: &'static str) -> Vec<&'static str> {
    let mut k: Vec<&'static str> = vec![kind];
    for (_, _, other, _) in relations(kind) {
        if !k.contains(other) {
            k.push(other);
        }
    }
    // Bills name their products; a rack's lines and a work's items do too; payments find their bills by party.
    for extra in ["products", "customers", "employees"] {
        if !k.contains(&extra) {
            k.push(extra);
        }
    }
    k
}

// ----- the variables -----

fn company_vars(m: &mut Map<String, Value>, co: &Company, actor: &AuthedActor) {
    put(m, "companyName", co.name.clone());
    put(m, "companyPhone", co.phone.clone());
    put(m, "companyEmail", co.email.clone());
    put(m, "companyAddress", co.address.clone());
    put(m, "companyCity", co.city.clone());
    put(m, "companyState", co.state.clone());
    put(m, "companyPincode", co.pincode.clone());
    put(m, "companyGstin", co.gstin.clone());
    put(m, "companyPan", co.pan.clone());
    put(m, "companyUpi", co.upi.clone());
    let bank = co.bank.clone().unwrap_or_default();
    put(m, "bankName", bank.name);
    put(m, "bankHolder", bank.holder);
    put(m, "bankAccount", bank.account);
    put(m, "bankIfsc", bank.ifsc);
    put(m, "bankBranch", bank.branch);
    put(m, "printedAt", ist_now().format("%-d %b %Y, %-I:%M %P").to_string());
    put(m, "printedBy", actor.name.clone());
}

/// A customer's or employee's details under a prefix: partyName, partyPhone… (no prefix: name, phone…).
fn party_vars(m: &mut Map<String, Value>, pre: &str, p: &Record) {
    let k = |s: &str| if pre.is_empty() { let mut c = s.chars(); c.next().map(|f| f.to_lowercase().chain(c).collect()).unwrap_or_default() } else { format!("{pre}{s}") };
    put(m, &k("Name"), p.name.clone());
    put(m, &k("Business"), p.business_name.clone());
    put(m, &k("Code"), p.code.clone());
    put(m, &k("Phone"), p.phones.first().cloned().unwrap_or_default());
    put(m, &k("Phones"), p.phones.join(", "));
    put(m, &k("Email"), p.email.clone());
    put(m, &k("Address"), p.address.clone());
    put(m, &k("City"), p.city.clone());
    put(m, &k("State"), p.state.clone());
    put(m, &k("Gstin"), p.gstin.clone());
    put(m, &k("Username"), p.username.clone());
    // The designer's customer card has always called the business name businessName.
    if pre.is_empty() {
        put(m, "businessName", p.business_name.clone());
    }
}

/// The party's balance: the amount over every metal, and each metal's fine.
fn balance_vars(m: &mut Map<String, Value>, p: &Record) {
    let amount = p.closing_amounts.values().sum::<i64>() + p.closing_paise;
    put(m, "balance", owed(amount, money));
    put(m, "balancePaise", amount);
    put(m, "fineGold", owed(p.closing_fine_gold_mg, grams));
    put(m, "fineSilver", owed(p.closing_fine_silver_mg, grams));
    let fines: Vec<String> = [("Gold", p.closing_fine_gold_mg), ("Silver", p.closing_fine_silver_mg)]
        .into_iter()
        .map(|(n, v)| (n.to_string(), v))
        .chain(p.closing_fine.iter().map(|(k, v)| (k.clone(), *v)))
        .filter(|(_, v)| *v != 0)
        .map(|(n, v)| format!("{n} {}", owed(v, grams)))
        .collect();
    put(m, "fines", fines.join(" · "));
}

fn product_vars(m: &mut Map<String, Value>, p: &Record) {
    let total: i64 = p.stocks.iter().map(|s| s.weight_mg).sum();
    let pieces: i64 = p.stocks.iter().map(|s| s.pieces).sum();
    let mut touches: Vec<i64> = p.stocks.iter().map(|s| s.touch_bps).filter(|t| *t > 0).collect();
    touches.sort_unstable();
    touches.dedup();
    put(m, "name", p.name.clone());
    put(m, "code", p.code.clone());
    put(m, "qrCode", if p.qr_code.is_empty() { p.code.clone() } else { p.qr_code.clone() });
    put(m, "group", p.group.clone());
    put(m, "category", p.category.clone());
    put(m, "metal", p.metal.to_string());
    put(m, "purity", p.purity.clone());
    put(m, "hsn", p.hsn.clone());
    put(m, "touch", touches.iter().map(|t| pct(*t)).collect::<Vec<_>>().join(", "));
    put(m, "touches", touches.iter().map(|t| pct(*t)).collect::<Vec<_>>().join(", "));
    put(m, "wastage", pct(p.sale_wastage_bps));
    put(m, "saleRate", rs(p.sale_rate_paise));
    put(m, "purchaseRate", rs(p.purchase_rate_paise));
    put(m, "stockWeight", format!("{:.3}", total as f64 / 1000.0));
    put(m, "weight", wt(total));
    // A whole product's label: its stock as the weights; a label's own weights (Generate barcodes) come with its job.
    put(m, "grossWeight", wt(total));
    put(m, "lessWeight", "");
    put(m, "netWeight", wt(total));
    put(m, "pieces", if pieces == 0 { String::new() } else { pieces.to_string() });
    put(m, "size", "");
    put(m, "mark", "");
    put(m, "price", p.retail.as_ref().map(|r| rate(r.rate_paise, r.rate_milli)).filter(|v| !v.is_empty()).unwrap_or_else(|| rs(p.sale_rate_paise)));
    put(m, "minStock", wt(p.min_stock_mg));
    put(m, "image", p.images.first().map(|i| format!("/api/images/{i}")).unwrap_or_default());
    put(m, "images", p.images.iter().map(|i| format!("/api/images/{i}")).collect::<Vec<_>>());
    let stocks: Vec<Value> = p.stocks.iter().map(|s| json!({ "touch": pct(s.touch_bps), "weight": wt(s.weight_mg), "pieces": if s.pieces == 0 { String::new() } else { s.pieces.to_string() } })).collect();
    put(m, "stocks", stocks);
}

fn rack_vars(m: &mut Map<String, Value>, r: &Record, recs: &Records) {
    let total: i64 = r.rack_items.iter().map(|x| x.weight_mg).sum();
    let pieces: i64 = r.rack_items.iter().map(|x| x.pieces).sum();
    let touches: Vec<i64> = r.rack_items.iter().map(|x| x.touch_bps).filter(|t| *t > 0).collect();
    let (low, high) = (touches.iter().min().copied().unwrap_or(0), touches.iter().max().copied().unwrap_or(0));
    put(m, "name", r.name.clone());
    put(m, "code", r.code.clone());
    put(m, "qrCode", if r.qr_code.is_empty() { r.code.clone() } else { r.qr_code.clone() });
    put(m, "group", r.group.clone());
    put(m, "location", if r.group.is_empty() { r.address.clone() } else { r.group.clone() });
    put(m, "metal", r.metal.to_string());
    put(m, "capacity", wt(r.weight_mg));
    put(m, "totalWeight", format!("{:.3}", total as f64 / 1000.0));
    put(m, "weight", format!("{:.3}", total as f64 / 1000.0));
    put(m, "boxWeight", wt(r.box_weight_mg));
    put(m, "pieces", if pieces == 0 { String::new() } else { pieces.to_string() });
    put(m, "touchRange", if high > low { format!("{} – {}", pct(low), pct(high)) } else { pct(low) });
    put(m, "notes", r.notes.clone());
    // One row a product, with every touch it is kept at here.
    let mut rows: Vec<(String, Vec<i64>, i64, i64)> = Vec::new();
    for it in &r.rack_items {
        match rows.iter_mut().find(|x| x.0 == it.product_id) {
            Some(row) => {
                if it.touch_bps > 0 { row.1.push(it.touch_bps) }
                row.2 += it.weight_mg;
                row.3 += it.pieces;
            }
            None => rows.push((it.product_id.clone(), if it.touch_bps > 0 { vec![it.touch_bps] } else { vec![] }, it.weight_mg, it.pieces)),
        }
    }
    put(m, "count", if rows.is_empty() { String::new() } else { rows.len().to_string() });
    let products: Vec<Value> = rows
        .iter()
        .enumerate()
        .map(|(i, (pid, ts, w, pcs))| {
            let p = recs.record("products", pid);
            let (name, code, qr, group) = p.map(|p| (p.name.clone(), p.code.clone(), if p.qr_code.is_empty() { p.code.clone() } else { p.qr_code.clone() }, p.group.clone())).unwrap_or_default();
            json!({ "no": (i + 1).to_string(), "name": name, "code": code, "qrCode": qr, "group": group, "touch": ts.iter().map(|t| pct(*t)).collect::<Vec<_>>().join(", "), "weight": wt(*w), "pieces": if *pcs == 0 { String::new() } else { pcs.to_string() } })
        })
        .collect();
    put(m, "products", products);
}

/// An invoice, retail bill, estimate or order: its lines, totals, GST, payments and the party's balance before and after.
fn bill_vars(m: &mut Map<String, Value>, kind: &str, r: &Record, co: &Company, recs: &Records) {
    let subtotal: i64 = r.lines.iter().map(|l| l.amount_paise).sum();
    let tax: i64 = r.lines.iter().map(|l| l.tax_paise).sum();
    // Tax by slab: IGST whole, else CGST and SGST each half (the second takes the odd paisa), as gstRows.
    let mut slabs: Vec<(i64, i64)> = Vec::new();
    for l in r.lines.iter().filter(|l| l.tax_paise != 0) {
        match slabs.iter_mut().find(|s| s.0 == l.tax_bps) {
            Some(s) => s.1 += l.tax_paise,
            None => slabs.push((l.tax_bps, l.tax_paise)),
        }
    }
    let (mut cgst, mut sgst, mut igst) = (0, 0, 0);
    for (_, paise) in &slabs {
        if r.igst {
            igst += paise;
        } else {
            let half = (*paise as f64 / 2.0).round() as i64;
            cgst += half;
            sgst += paise - half;
        }
    }
    let total = if r.amount_paise != 0 { r.amount_paise } else { subtotal + tax };
    let paid = if kind == "retail" { r.pays.iter().map(|p| p.amount_paise).sum::<i64>().max(r.paid_paise) } else { r.paid_paise };
    let fine: i64 = r.lines.iter().filter(|l| l.metal.as_str() == r.metal.as_str() || r.metal.is_empty()).map(|l| l.fine_mg).sum();
    let pieces: i64 = r.lines.iter().map(|l| l.pieces).sum();
    put(m, "title", title_of(kind, r));
    put(m, "number", r.code.clone());
    put(m, "code", r.code.clone());
    put(m, "qrCode", if r.qr_code.is_empty() { r.code.clone() } else { r.qr_code.clone() });
    put(m, "date", date_label(&r.date));
    put(m, "dueDate", if r.due_date.is_empty() { String::new() } else { date_label(&r.due_date) });
    put(m, "status", status(&r.status));
    put(m, "copy", "Original");
    put(m, "metal", r.metal.to_string());
    put(m, "notes", r.notes.clone());
    let lines: Vec<Value> = r
        .lines
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let desc = if !l.label.is_empty() { l.label.clone() } else if !l.description.is_empty() { l.description.clone() } else { recs.record("products", &l.product_id).map(|p| p.name).unwrap_or_default() };
            json!({
                "no": (i + 1).to_string(), "description": desc, "hsn": l.hsn, "metal": l.metal.to_string(), "touch": pct(l.touch_bps),
                "weight": wt(l.weight_mg), "bagWeight": wt(l.bag_weight_mg), "less": wt(l.bag_weight_mg + l.samples(true)), "netWeight": wt(l.net_weight_mg),
                "net": wt(l.net_weight_mg), "wastage": pct(l.wastage_bps), "fine": wt(l.fine_mg), "pieces": if l.pieces == 0 { String::new() } else { l.pieces.to_string() },
                "rate": rate(l.rate_paise, l.rate_milli), "making": rs(l.discount_paise), "amount": rs(l.amount_paise), "tax": rs(l.tax_paise), "rack": l.rack_name, "note": l.note,
            })
        })
        .collect();
    put(m, "lines", lines);
    put(m, "totalWeight", format!("{:.3}", r.lines.iter().map(|l| l.weight_mg).sum::<i64>() as f64 / 1000.0));
    put(m, "totalNet", format!("{:.3}", r.lines.iter().map(|l| l.net_weight_mg).sum::<i64>() as f64 / 1000.0));
    put(m, "totalLess", wt(r.lines.iter().map(|l| l.bag_weight_mg + l.samples(true)).sum()));
    put(m, "totalFine", format!("{:.3}", fine as f64 / 1000.0));
    put(m, "totalPieces", if pieces == 0 { String::new() } else { pieces.to_string() });
    put(m, "lineCount", r.lines.len().to_string());
    put(m, "subtotal", money(subtotal));
    put(m, "discount", rs(r.discount_paise));
    put(m, "tax", rs(tax));
    put(m, "taxTotal", rs(tax));
    put(m, "cgst", rs(cgst));
    put(m, "sgst", rs(sgst));
    put(m, "igst", rs(igst));
    put(m, "total", money(total));
    put(m, "totalPaise", total);
    put(m, "paid", money(paid));
    put(m, "due", money((total - paid).max(0)));
    if let Some(b) = &r.balance {
        put(m, "balanceBefore", owed(b.before_paise, money));
        put(m, "balanceAfter", owed(b.after_paise, money));
        put(m, "fineBefore", owed(b.before_fine_mg, grams));
        put(m, "fineAfter", owed(b.after_fine_mg, grams));
        put(m, "openingBalance", owed(b.before_paise, money));
        put(m, "closingBalance", owed(b.after_paise, money));
    }
    let terms = co.print.as_ref().map(|p| p.terms.clone()).unwrap_or_default();
    put(m, "terms", terms);
    // A UPI link for what is still due, for a QR code that pays the bill.
    let due = (total - paid).max(0);
    if !co.upi.is_empty() && due > 0 {
        let name: String = co.name.chars().filter(|c| c.is_alphanumeric() || *c == ' ').collect();
        put(m, "upiQr", format!("upi://pay?pa={}&pn={}&am={}.{:02}&cu=INR&tn={}", co.upi, urlencoding::encode(name.trim()), due / 100, due % 100, urlencoding::encode(&r.code)));
    } else {
        put(m, "upiQr", "");
    }
    if kind == "retail" {
        put(m, "payments", r.pays.iter().map(|p| json!({ "date": date_label(&p.date), "method": p.parts.iter().map(|x| x.method.clone()).filter(|x| !x.is_empty()).collect::<Vec<_>>().join(", "), "amount": money(p.amount_paise) })).collect::<Vec<_>>());
    }
    // The buyer as the bill names them (a retail bill keeps its own), else the party's.
    let party = recs.record("customers", &r.customer_id);
    match &party {
        Some(p) => {
            party_vars(m, "party", p);
            party_vars(m, "buyer", p);
        }
        None => {
            for pre in ["party", "buyer"] {
                put(m, &format!("{pre}Name"), if r.name.is_empty() { r.customer_name.clone() } else { r.name.clone() });
                put(m, &format!("{pre}Phone"), r.phones.first().cloned().unwrap_or_default());
                put(m, &format!("{pre}Phones"), r.phones.join(", "));
                put(m, &format!("{pre}Address"), r.address.clone());
                put(m, &format!("{pre}City"), r.city.clone());
                put(m, &format!("{pre}State"), r.state.clone());
                put(m, &format!("{pre}Gstin"), r.gstin.clone());
                put(m, &format!("{pre}Business"), r.business_name.clone());
            }
        }
    }
    if kind == "retail" && !r.name.is_empty() {
        put(m, "buyerName", r.name.clone());
        if let Some(ph) = r.phones.first() {
            put(m, "buyerPhone", ph.clone());
        }
    }
}

fn payment_vars(m: &mut Map<String, Value>, r: &Record, recs: &Records) {
    put(m, "title", title_of("payments", r));
    put(m, "number", r.code.clone());
    put(m, "code", r.code.clone());
    put(m, "qrCode", if r.qr_code.is_empty() { r.code.clone() } else { r.qr_code.clone() });
    put(m, "date", date_label(&r.date));
    put(m, "status", status(&r.status));
    put(m, "notes", r.notes.clone());
    put(m, "metal", r.metal.to_string());
    put(m, "direction", if r.direction == "paid" { "Paid" } else { "Received" });
    put(m, "amount", money(r.amount_paise));
    put(m, "received", if r.direction == "received" { money(r.amount_paise) } else { String::new() });
    put(m, "paid", if r.direction == "paid" { money(r.amount_paise) } else { String::new() });
    put(m, "method", r.method.clone());
    put(m, "methods", r.parts.iter().filter(|p| p.amount_paise != 0).map(|p| format!("{} {}", if p.method.is_empty() { &p.mode } else { &p.method }, money(p.amount_paise))).collect::<Vec<_>>().join(" · "));
    put(m, "fine", wt(r.fine_mg));
    if r.kind == "wages" {
        // The weight given to the employee, its rate a gram, and the worth that rate added to the amount (cutAmount).
        put(m, "weight", wt(r.weight_mg));
        put(m, "rate", rs(r.rate_paise));
    }
    put(m, "cutFine", wt(r.cut_fine_mg));
    put(m, "cutAmount", rs(r.cut_paise));
    put(m, "parts", r.parts.iter().map(|p| json!({ "kind": p.mode, "method": p.method, "amount": rs(p.amount_paise), "fine": wt(p.fine_mg), "weight": wt(p.weight_mg), "touch": pct(p.touch_bps), "rate": rate(p.rate_paise, p.rate_milli) })).collect::<Vec<_>>());
    if let Some(b) = &r.balance {
        put(m, "balanceBefore", owed(b.before_paise, money));
        put(m, "balanceAfter", owed(b.after_paise, money));
        put(m, "fineBefore", owed(b.before_fine_mg, grams));
        put(m, "fineAfter", owed(b.after_fine_mg, grams));
    }
    if let Some(p) = recs.record("customers", &r.customer_id).or_else(|| recs.record("employees", &r.customer_id)) {
        party_vars(m, "party", &p);
    }
}

fn work_vars(m: &mut Map<String, Value>, kind: &str, r: &Record, co: &Company, recs: &Records) {
    put(m, "title", title_of(kind, r));
    put(m, "number", r.code.clone());
    put(m, "code", r.code.clone());
    put(m, "qrCode", if r.qr_code.is_empty() { r.code.clone() } else { r.qr_code.clone() });
    put(m, "date", date_label(&r.date));
    put(m, "returnDate", if r.due_date.is_empty() { date_label(&r.done_date) } else { date_label(&r.due_date) });
    put(m, "status", status(&r.status));
    put(m, "notes", r.notes.clone());
    put(m, "metal", r.metal.to_string());
    let template = co.work_templates.iter().find(|t| t.id == r.template_id).map(|t| t.name.clone()).unwrap_or_else(|| r.kind_type.clone());
    put(m, "workType", template.clone());
    put(m, "work", template);
    put(m, "weight", wt(r.weight_mg));
    put(m, "returnWeight", wt(r.return_mg));
    put(m, "netWeight", wt(r.net_mg));
    put(m, "fine", wt(r.fine_mg));
    let pcs: i64 = r.piece_rows.iter().map(|p| p.pieces).sum();
    put(m, "pieces", if pcs == 0 { String::new() } else { pcs.to_string() });
    put(m, "rate", rate(r.rate_paise, r.rate_milli));
    put(m, "amount", money(r.amount_paise));
    let items: Vec<Value> = r
        .work_items
        .iter()
        .map(|i| {
            let name = if i.name.is_empty() { recs.record("products", &i.product_id).map(|p| p.name).unwrap_or_default() } else { i.name.clone() };
            json!({ "name": name, "weight": wt(i.weight_mg), "returnWeight": wt(i.return_mg), "touch": pct(i.touch_bps) })
        })
        .collect();
    put(m, "items", items.clone());
    put(m, "products", items);
    if let Some(e) = recs.record("employees", &r.customer_id) {
        party_vars(m, "employee", &e);
    }
    if let Some(c) = recs.record("customers", &r.process_customer_id) {
        party_vars(m, "party", &c);
    }
}

/// A short row of a record for a relation's list: what a table of a customer's invoices or a rack's products shows.
fn row_of(kind: &str, r: &Record) -> Value {
    let qr = if r.qr_code.is_empty() { r.code.clone() } else { r.qr_code.clone() };
    match kind {
        "invoices" | "retail" | "estimates" | "orders" => {
            let subtotal: i64 = r.lines.iter().map(|l| l.amount_paise).sum();
            let tax: i64 = r.lines.iter().map(|l| l.tax_paise).sum();
            let total = if r.amount_paise != 0 { r.amount_paise } else { subtotal + tax };
            json!({
                "id": r.id, "number": r.code, "qrCode": qr, "date": date_label(&r.date), "status": status(&r.status), "metal": r.metal.to_string(),
                "weight": wt(r.lines.iter().map(|l| l.weight_mg).sum()), "net": wt(r.lines.iter().map(|l| l.net_weight_mg).sum()),
                "fine": wt(r.lines.iter().map(|l| l.fine_mg).sum()), "pieces": r.lines.iter().map(|l| l.pieces).sum::<i64>().to_string(),
                "total": money(total), "paid": money(r.paid_paise), "due": money((total - r.paid_paise).max(0)), "notes": r.notes,
            })
        }
        "payments" | "wages" | "expenses" => {
            // A payment shows the one rate that all its fine cuts share; its third decimal is kept in those rows alone.
            let cuts: Vec<_> = r.parts.iter().filter(|p| r.rate_paise != 0 && p.mode == "cut").collect();
            let cut_rate = match cuts.split_first() {
                Some((p, rest)) if p.rate_kg_paise == 0 && rest.iter().all(|x| x.rate_milli == p.rate_milli) => rate(p.rate_paise, p.rate_milli),
                _ => money(r.rate_paise),
            };
            json!({
                "id": r.id, "number": r.code, "qrCode": qr, "date": date_label(&r.date), "direction": if r.direction == "paid" { "Paid" } else { "Received" },
                "amount": money(r.amount_paise), "fine": wt(r.fine_mg), "weight": wt(r.weight_mg), "rate": cut_rate, "method": r.method, "category": r.category, "notes": r.notes,
            })
        }
        "works" => json!({
            "id": r.id, "number": r.code, "qrCode": qr, "date": date_label(&r.date), "status": status(&r.status), "weight": wt(r.weight_mg),
            "returnWeight": wt(r.return_mg), "netWeight": wt(r.net_mg), "fine": wt(r.fine_mg), "amount": money(r.amount_paise), "notes": r.notes,
        }),
        "products" => {
            let w: i64 = r.stocks.iter().map(|s| s.weight_mg).sum();
            json!({ "id": r.id, "name": r.name, "code": r.code, "qrCode": qr, "group": r.group, "category": r.category, "metal": r.metal.to_string(), "weight": wt(w),
                "pieces": r.stocks.iter().map(|s| s.pieces).sum::<i64>().to_string(), "image": r.images.first().map(|i| format!("/api/images/{i}")).unwrap_or_default() })
        }
        "racks" => json!({ "id": r.id, "name": r.name, "code": r.code, "qrCode": qr, "group": r.group, "weight": wt(r.rack_items.iter().map(|x| x.weight_mg).sum()) }),
        _ => {
            let mut m = Map::new();
            put(&mut m, "id", r.id.clone());
            party_vars(&mut m, "", r);
            put(&mut m, "qrCode", qr);
            if matches!(kind, "customers" | "employees") {
                balance_vars(&mut m, r);
            }
            Value::Object(m)
        }
    }
}

/// The records a relation holds: newest first, at most 200.
fn related(kind: &str, id: &str, r: &Record, key: &str, other: &str, recs: &Records) -> Vec<Record> {
    let all = || recs.of(other).iter().filter_map(|d| decode(d));
    let mut out: Vec<Record> = match (kind, key) {
        ("customers", "works") => all().filter(|w| w.process_customer_id == id || w.customer_id == id).collect(),
        ("customers", _) => all().filter(|x| x.customer_id == id).collect(),
        ("products", "racks") => all().filter(|x| x.rack_items.iter().any(|i| i.product_id == id)).collect(),
        ("products", "invoices") => all().filter(|x| x.lines.iter().any(|l| l.product_id == id)).collect(),
        ("products", "works") => all().filter(|x| x.process_product == id || x.work_items.iter().any(|i| i.product_id == id)).collect(),
        ("racks", "products") => r.rack_items.iter().filter_map(|i| recs.record("products", &i.product_id)).fold(Vec::new(), |mut v, p| { if !v.iter().any(|x: &Record| x.id == p.id) { v.push(p) } v }),
        (_, "products") if !r.lines.is_empty() => r.lines.iter().filter_map(|l| recs.record("products", &l.product_id)).fold(Vec::new(), |mut v, p| { if !v.iter().any(|x: &Record| x.id == p.id) { v.push(p) } v }),
        ("works", "products") => r.work_items.iter().filter_map(|i| recs.record("products", &i.product_id)).collect(),
        (_, "payments") => all().filter(|p| p.invoice_id == id || (!r.customer_id.is_empty() && p.customer_id == r.customer_id && p.date >= r.date)).take(50).collect(),
        ("employees", _) => all().filter(|x| x.customer_id == id).collect(),
        (_, "party") => recs.record("customers", &r.customer_id).or_else(|| recs.record("customers", &r.process_customer_id)).into_iter().collect(),
        (_, "employee") => recs.record("employees", &r.customer_id).into_iter().collect(),
        (_, "invoice") => recs.record("invoices", &r.invoice_id).into_iter().collect(),
        _ => Vec::new(),
    };
    if !matches!(key, "products" | "racks") {
        out.sort_by(|a, b| b.date.cmp(&a.date).then_with(|| b.code.cmp(&a.code)));
    }
    out.truncate(200);
    out
}

/// record_data is what a layout of type_key prints for a record: base_data, or the answer of one of the company's own
/// APIs when the layout is of its type (api:<slug>, see apis.rs), read at this moment.
pub async fn record_data(state: &AppState, actor: &AuthedActor, type_key: &str, kind: &str, id: &str, with: &[String]) -> Result<(Map<String, Value>, Vec<Value>), AppErr> {
    if let Some(slug) = type_key.strip_prefix(apis::TYPE) {
        let Some(api) = apis::apis_of(state, &actor.tenant_id).await.into_iter().find(|x| x.slug == slug) else {
            return Err(AppErr::NotFound("This layout's API was deleted; open the layout in AnnexOne Desktop and choose another type".into()));
        };
        return apis::run(state, actor, &api, kind, id).await;
    }
    base_data(state, actor, type_key, kind, id, with).await
}

/// What a record of a kind shows, for a layout of type_key: the business's details, the variables of the record's own
/// type, the record as the API sends it, and the relations asked for (with: keys; empty: all of them).
pub async fn base_data(state: &AppState, actor: &AuthedActor, type_key: &str, kind: &str, id: &str, with: &[String]) -> Result<(Map<String, Value>, Vec<Value>), AppErr> {
    let Some(kind) = SOURCES.iter().map(|s| s.0).find(|k| *k == kind) else { return Err(AppErr::NotFound("Layouts do not print this module".into())) };
    let tid = &actor.tenant_id;
    let Some((co_doc, _)) = state.db.get_doc(&state.db.main_db, "companies", tid).await? else { return Err(AppErr::NotFound("Company not found".into())) };
    let co: Company = crate::m::from_doc(co_doc).unwrap_or_default();
    let recs = Records::load(state, tid, &kinds_for(kind)).await.map_err(AppErr::Internal)?.for_role(&actor.role);
    let Some(doc) = recs.doc(kind, id).cloned() else { return Err(AppErr::NotFound("Record not found".into())) };
    let Some(r) = decode(&doc) else { return Err(AppErr::NotFound("Record not found".into())) };
    let mut m = Map::new();
    company_vars(&mut m, &co, actor);
    match kind {
        "products" => product_vars(&mut m, &r),
        "racks" => rack_vars(&mut m, &r, &recs),
        "customers" | "employees" => {
            party_vars(&mut m, "", &r);
            party_vars(&mut m, "party", &r);
            put(&mut m, "number", r.code.clone());
            put(&mut m, "qrCode", if r.qr_code.is_empty() { r.code.clone() } else { r.qr_code.clone() });
            put(&mut m, "title", if type_key == "statement" || type_key == "employee" { "Account statement" } else { "" });
            put(&mut m, "employeeType", r.employee_type.clone());
            balance_vars(&mut m, &r);
        }
        "invoices" | "retail" | "estimates" | "orders" => bill_vars(&mut m, kind, &r, &co, &recs),
        "payments" | "wages" | "expenses" => payment_vars(&mut m, &r, &recs),
        "works" => work_vars(&mut m, kind, &r, &co, &recs),
        _ => {
            party_vars(&mut m, "", &r);
            put(&mut m, "number", r.code.clone());
            put(&mut m, "date", date_label(&r.date));
            put(&mut m, "amount", rs(r.amount_paise));
            put(&mut m, "qrCode", if r.qr_code.is_empty() { r.code.clone() } else { r.qr_code.clone() });
        }
    }
    if matches!(kind, "expenses" | "commodities") {
        put(&mut m, "category", r.category.clone());
    }
    // A customer's statement: their bills and payments, oldest first, with the closing balance the books keep.
    if kind == "customers" && (type_key == "statement" || type_key == "custom") {
        let mut entries: Vec<(String, Value)> = Vec::new();
        for k in ["invoices", "payments"].into_iter().filter(|k| can_read(&actor.role, k)) {
            for x in recs.of(k).iter().filter_map(|d| decode(d)).filter(|x| x.customer_id == r.id) {
                let (debit, credit) = if k == "payments" {
                    if x.direction == "paid" { (x.amount_paise, 0) } else { (0, x.amount_paise) }
                } else if x.kind_type.starts_with("purchase") || x.kind_type == "sales_return" {
                    (0, x.amount_paise)
                } else {
                    (x.amount_paise, 0)
                };
                let fine = if k == "payments" { x.fine_mg } else { x.lines.iter().map(|l| l.fine_mg).sum() };
                entries.push((x.date.clone(), json!({ "date": date_label(&x.date), "reference": x.code, "description": title_of(k, &x), "fine": wt(fine), "debit": rs(debit), "credit": rs(credit) })));
            }
        }
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        put(&mut m, "entries", entries.into_iter().map(|e| e.1).collect::<Vec<_>>());
        let bal = m.get("balance").cloned().unwrap_or(Value::Null);
        put(&mut m, "closing", bal.clone());
        put(&mut m, "closingBalance", bal);
    }
    // The record as the records API sends it: any field of it prints (record.weightMg, record.lines…).
    let mut record = Value::Object(crate::general::rowjson::record(kind, &doc));
    crate::general::rowjson::hide_pay(&actor.role, kind, &mut record);
    put(&mut m, "record", record);
    let mut rels = Vec::new();
    for (key, label, other, many) in relations(kind) {
        if !can_read(&actor.role, other) {
            continue;
        }
        let list = related(kind, id, &r, key, other, &recs);
        rels.push(json!({ "key": key, "label": label, "kind": other, "many": many, "count": list.len() }));
        if !with.is_empty() && !with.iter().any(|w| w == key) {
            continue;
        }
        if *many {
            put(&mut m, key, list.iter().map(|x| row_of(other, x)).collect::<Vec<_>>());
        } else if let Some(x) = list.first() {
            put(&mut m, key, row_of(other, x));
        }
    }
    Ok((m, rels))
}

/// The records of a module, newest first, that hold q in their name, code, party, phone or city: the designer's pick list.
pub async fn records_of(state: &AppState, actor: &AuthedActor, kind: &str, q: &str, limit: usize) -> anyhow::Result<Vec<Value>> {
    let Some(kind) = SOURCES.iter().map(|s| s.0).find(|k| *k == kind) else { return Ok(Vec::new()) };
    let recs = Records::load(state, &actor.tenant_id, &[kind, "customers", "employees"]).await?;
    let q: String = q.trim().to_lowercase().chars().take(100).collect();
    let mut rows: Vec<Record> = recs.of(kind).iter().filter_map(|d| decode(d)).collect();
    rows.sort_by(|a, b| b.date.cmp(&a.date).then_with(|| b.code.cmp(&a.code)));
    // The names are looked up by ID once, not searched for again for every record.
    let of = if matches!(kind, "works" | "wages") { "employees" } else { "customers" };
    let names: FxHashMap<&str, &str> = recs.of(of).iter().filter_map(|d| Some((d.get_str("_id").ok()?, d.get_str("name").unwrap_or_default()))).collect();
    let party = |r: &Record| -> String { names.get(r.customer_id.as_str()).map_or_else(|| r.name.clone(), |n| n.to_string()) };
    let out = rows
        .into_iter()
        .filter(|r| {
            q.is_empty()
                || [r.name.as_str(), r.code.as_str(), r.qr_code.as_str(), r.city.as_str(), r.group.as_str(), r.category.as_str()].iter().any(|s| s.to_lowercase().contains(&q))
                || r.phones.iter().any(|p| p.contains(&q))
                || party(r).to_lowercase().contains(&q)
        })
        .take(limit)
        .map(|r| {
            let name = if matches!(kind, "products" | "racks" | "customers" | "employees" | "commodities") { r.name.clone() } else { party(&r) };
            let mut sub: Vec<String> = Vec::new();
            for s in [date_label(&r.date), r.metal.to_string(), r.group.clone(), r.city.clone()] {
                if !s.is_empty() {
                    sub.push(s);
                }
            }
            if matches!(kind, "invoices" | "retail" | "estimates" | "orders" | "payments" | "works" | "wages" | "expenses") && r.amount_paise != 0 {
                sub.push(money(r.amount_paise));
            }
            json!({ "id": r.id, "code": r.code, "name": if name.is_empty() { r.code.clone() } else { name }, "sub": sub.join(" · "), "image": r.images.first().map(|i| format!("/api/images/{i}")).unwrap_or_default() })
        })
        .collect();
    Ok(out)
}

// ----- what each layout type prints -----

const fn v(key: &'static str, label: &'static str, kind: &'static str) -> (&'static str, &'static str, &'static str) {
    (key, label, kind)
}

type Var = (&'static str, &'static str, &'static str);

const BUSINESS: &[Var] = &[
    v("companyName", "Business name", "text"),
    v("companyPhone", "Business phone", "text"),
    v("companyEmail", "Business email", "text"),
    v("companyAddress", "Business address", "text"),
    v("companyCity", "Business city", "text"),
    v("companyState", "Business state", "text"),
    v("companyPincode", "Business PIN code", "text"),
    v("companyGstin", "Business GSTIN", "text"),
    v("companyPan", "Business PAN", "text"),
    v("companyUpi", "Business UPI ID", "text"),
    v("bankName", "Bank", "text"),
    v("bankHolder", "Account holder", "text"),
    v("bankAccount", "Bank account", "text"),
    v("bankIfsc", "IFSC", "text"),
    v("printedAt", "Printed at", "date"),
    v("printedBy", "Printed by", "text"),
];

const PARTY: &[Var] = &[
    v("partyName", "Party name", "text"),
    v("partyBusiness", "Party business", "text"),
    v("partyCode", "Party code", "text"),
    v("partyPhone", "Party phone", "text"),
    v("partyPhones", "Party phones", "text"),
    v("partyEmail", "Party email", "text"),
    v("partyAddress", "Party address", "text"),
    v("partyCity", "Party city", "text"),
    v("partyState", "Party state", "text"),
    v("partyGstin", "Party GSTIN", "text"),
];

const PRODUCT: &[Var] = &[
    v("name", "Name", "text"),
    v("code", "Code", "text"),
    v("qrCode", "QR code", "qr"),
    v("group", "Group", "text"),
    v("category", "Category", "text"),
    v("metal", "Metal", "text"),
    // The purity as a product's own words say it (22K, 916), which older products still have.
    v("purity", "Purity (text)", "text"),
    v("hsn", "HSN", "text"),
    v("touch", "Purity", "percent"),
    v("grossWeight", "Gross weight", "weight"),
    v("lessWeight", "Less weight", "weight"),
    v("netWeight", "Net weight", "weight"),
    v("pieces", "Pieces", "number"),
    v("size", "Size", "text"),
    v("mark", "Mark", "text"),
    v("wastage", "Wastage", "percent"),
    v("saleRate", "Sale rate", "money"),
    v("price", "Price", "money"),
    v("stockWeight", "Stock weight", "weight"),
    v("image", "Photo", "image"),
];

const RACK: &[Var] = &[
    v("name", "Rack name", "text"),
    v("code", "Rack code", "text"),
    v("qrCode", "QR code", "qr"),
    v("group", "Rack group", "text"),
    v("location", "Location", "text"),
    v("metal", "Metal", "text"),
    v("capacity", "Capacity", "weight"),
    v("totalWeight", "Current weight", "weight"),
    v("boxWeight", "Box weight", "weight"),
    v("pieces", "Pieces", "number"),
    v("count", "Product lines", "number"),
    v("touchRange", "Purity range", "text"),
    v("notes", "Notes", "text"),
];

const CUSTOMER: &[Var] = &[
    v("name", "Name", "text"),
    v("business", "Business name", "text"),
    v("code", "Code", "text"),
    v("qrCode", "QR code", "qr"),
    v("phone", "Phone", "text"),
    v("phones", "Phones", "text"),
    v("email", "Email", "text"),
    v("address", "Address", "text"),
    v("city", "City", "text"),
    v("state", "State", "text"),
    v("gstin", "GSTIN", "text"),
    v("username", "Username", "text"),
    v("balance", "Balance", "money"),
    v("fines", "Fine balances", "text"),
];

const BILL: &[Var] = &[
    v("title", "Title", "text"),
    v("number", "Number", "text"),
    v("qrCode", "QR code", "qr"),
    v("date", "Date", "date"),
    v("dueDate", "Due date", "date"),
    v("status", "Status", "text"),
    v("metal", "Metal", "text"),
    v("totalWeight", "Total weight", "weight"),
    v("totalLess", "Total less", "weight"),
    v("totalNet", "Total net", "weight"),
    v("totalFine", "Total fine", "weight"),
    v("totalPieces", "Total pieces", "number"),
    v("subtotal", "Subtotal", "money"),
    v("discount", "Discount", "money"),
    v("tax", "Tax", "money"),
    v("cgst", "CGST", "money"),
    v("sgst", "SGST", "money"),
    v("igst", "IGST", "money"),
    v("total", "Total", "money"),
    v("paid", "Paid", "money"),
    v("due", "Due", "money"),
    v("balanceBefore", "Balance before", "money"),
    v("balanceAfter", "Balance after", "money"),
    v("fineBefore", "Fine before", "weight"),
    v("fineAfter", "Fine after", "weight"),
    v("notes", "Notes", "text"),
    v("terms", "Terms", "text"),
    v("upiQr", "UPI QR (pay what is due)", "qr"),
    v("buyerName", "Buyer name", "text"),
    v("buyerPhone", "Buyer phone", "text"),
    v("buyerCity", "Buyer city", "text"),
];

const PAYMENT: &[Var] = &[
    v("title", "Title", "text"),
    v("number", "Number", "text"),
    v("qrCode", "QR code", "qr"),
    v("date", "Date", "date"),
    v("direction", "Direction", "text"),
    v("amount", "Amount", "money"),
    v("methods", "Methods", "text"),
    v("fine", "Fine", "weight"),
    v("cutFine", "Cut fine", "weight"),
    v("cutAmount", "Cut amount", "money"),
    v("notes", "Notes", "text"),
    v("balanceBefore", "Balance before", "money"),
    v("balanceAfter", "Balance after", "money"),
    v("fineBefore", "Fine before", "weight"),
    v("fineAfter", "Fine after", "weight"),
];

const WORK: &[Var] = &[
    v("title", "Title", "text"),
    v("number", "Number", "text"),
    v("qrCode", "QR code", "qr"),
    v("date", "Date", "date"),
    v("returnDate", "Return date", "date"),
    v("employeeName", "Employee name", "text"),
    v("employeePhone", "Employee phone", "text"),
    v("workType", "Work type", "text"),
    v("weight", "Weight", "weight"),
    v("returnWeight", "Return weight", "weight"),
    v("netWeight", "Net weight", "weight"),
    v("fine", "Fine", "weight"),
    v("pieces", "Pieces", "number"),
    v("rate", "Rate", "money"),
    v("amount", "Amount", "money"),
    v("notes", "Notes", "text"),
];

const STATEMENT: &[Var] = &[
    v("title", "Title", "text"),
    v("number", "Number", "text"),
    v("qrCode", "QR code", "qr"),
    v("balance", "Balance", "money"),
    v("closing", "Closing", "money"),
    v("fines", "Fine balances", "text"),
];

/// A list variable: its key, name and the columns of each row.
type List = (&'static str, &'static str, &'static [Var]);

const LINES: List = (
    "lines",
    "Lines",
    &[
        v("no", "No.", "text"),
        v("description", "Description", "text"),
        v("hsn", "HSN", "text"),
        v("touch", "Purity", "text"),
        v("weight", "Weight", "text"),
        v("less", "Less", "text"),
        v("net", "Net", "text"),
        v("wastage", "Wastage", "text"),
        v("fine", "Fine", "text"),
        v("pieces", "Pieces", "text"),
        v("rate", "Rate", "text"),
        v("amount", "Amount", "text"),
        v("tax", "Tax", "text"),
    ],
);
const RACK_PRODUCTS: List = ("products", "Products", &[v("no", "No.", "number"), v("name", "Product", "text"), v("code", "Code", "text"), v("qrCode", "QR code", "qr"), v("group", "Group", "text"), v("touch", "Purity %", "percent"), v("weight", "Weight", "weight"), v("pieces", "Pieces", "number")]);
const STOCKS: List = ("stocks", "Stock by purity", &[v("touch", "Purity", "percent"), v("weight", "Weight", "weight"), v("pieces", "Pieces", "number")]);
const ENTRIES: List = ("entries", "Entries", &[v("date", "Date", "text"), v("reference", "Reference", "text"), v("description", "Description", "text"), v("fine", "Fine", "text"), v("debit", "Debit", "text"), v("credit", "Credit", "text")]);
const ITEMS: List = ("products", "Products", &[v("name", "Name", "text"), v("weight", "Weight", "text"), v("returnWeight", "Return weight", "text"), v("touch", "Purity", "text")]);
const PARTS: List = ("parts", "Parts", &[v("kind", "Kind", "text"), v("method", "Method", "text"), v("amount", "Amount", "text"), v("fine", "Fine", "text"), v("weight", "Weight", "text"), v("touch", "Purity", "text")]);
const BILLS: List = ("invoices", "Invoices", &[v("number", "Number", "text"), v("date", "Date", "text"), v("status", "Status", "text"), v("weight", "Weight", "text"), v("fine", "Fine", "text"), v("total", "Total", "text"), v("due", "Due", "text")]);
const PAYMENTS: List = ("payments", "Payments", &[v("number", "Number", "text"), v("date", "Date", "text"), v("direction", "Direction", "text"), v("amount", "Amount", "text"), v("fine", "Fine", "text"), v("method", "Method", "text")]);

fn vars_json(list: &[&[Var]], lists: &[List]) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for group in list {
        for (k, l, kind) in group.iter() {
            if !out.iter().any(|x| x["key"] == *k) {
                out.push(json!({ "key": k, "label": l, "kind": kind, "sample": "" }));
            }
        }
    }
    for (k, l, cols) in lists {
        let items: Vec<Value> = cols.iter().map(|(ck, cl, ckind)| json!({ "key": ck, "label": cl, "kind": ckind, "sample": "" })).collect();
        out.push(json!({ "key": k, "label": l, "kind": "list", "sample": "", "items": items }));
    }
    out
}

/// The variables a layout type's jobs carry (GET /api/desktop/layout-types): the designer offers these and no others.
pub fn type_variables(key: &str) -> Vec<Value> {
    match key {
        "product" => vars_json(&[PRODUCT, BUSINESS], &[STOCKS]),
        "rack" => vars_json(&[RACK, BUSINESS], &[RACK_PRODUCTS]),
        "customer" => vars_json(&[CUSTOMER, BUSINESS], &[BILLS, PAYMENTS]),
        "invoice" | "retail" => vars_json(&[BILL, PARTY, BUSINESS], &[LINES, PAYMENTS]),
        "payment" => vars_json(&[PAYMENT, PARTY, BUSINESS], &[PARTS]),
        "work" => vars_json(&[WORK, PARTY, BUSINESS], &[ITEMS]),
        "statement" | "employee" => vars_json(&[STATEMENT, CUSTOMER, PARTY, BUSINESS], &[ENTRIES]),
        _ => vars_json(&[BUSINESS], &[]),
    }
}

/// The business's own details: every layout may print them, whatever its type.
pub fn business_variables() -> Vec<Value> {
    vars_json(&[BUSINESS], &[])
}

const EXPENSE: &[Var] = &[v("category", "Category", "text")];
const ENTRY: &[Var] = &[v("name", "Name", "text"), v("number", "Number", "text"), v("qrCode", "QR code", "qr"), v("date", "Date", "date"), v("amount", "Amount", "money"), v("category", "Category", "text")];
const WAGE: &[Var] = &[v("weight", "Weight given", "weight"), v("rate", "Rate a gram", "money")];
const BILL_ROW: &[Var] = &[
    v("number", "Number", "text"),
    v("qrCode", "QR code", "qr"),
    v("date", "Date", "date"),
    v("status", "Status", "text"),
    v("metal", "Metal", "text"),
    v("weight", "Weight", "weight"),
    v("net", "Net", "weight"),
    v("fine", "Fine", "weight"),
    v("pieces", "Pieces", "number"),
    v("total", "Total", "money"),
    v("paid", "Paid", "money"),
    v("due", "Due", "money"),
    v("notes", "Notes", "text"),
];
const PAYMENT_ROW: &[Var] = &[
    v("number", "Number", "text"),
    v("date", "Date", "date"),
    v("direction", "Direction", "text"),
    v("amount", "Amount", "money"),
    v("fine", "Fine", "weight"),
    v("weight", "Weight", "weight"),
    v("method", "Method", "text"),
    v("category", "Category", "text"),
    v("notes", "Notes", "text"),
];
const WORK_ROW: &[Var] = &[
    v("number", "Number", "text"),
    v("date", "Date", "date"),
    v("status", "Status", "text"),
    v("weight", "Weight", "weight"),
    v("returnWeight", "Return weight", "weight"),
    v("netWeight", "Net weight", "weight"),
    v("fine", "Fine", "weight"),
    v("amount", "Amount", "money"),
    v("notes", "Notes", "text"),
];
const PRODUCT_ROW: &[Var] = &[
    v("name", "Name", "text"),
    v("code", "Code", "text"),
    v("qrCode", "QR code", "qr"),
    v("group", "Group", "text"),
    v("category", "Category", "text"),
    v("metal", "Metal", "text"),
    v("weight", "Weight", "weight"),
    v("pieces", "Pieces", "number"),
    v("image", "Photo", "image"),
];
const RACK_ROW: &[Var] = &[v("name", "Name", "text"), v("code", "Code", "text"), v("qrCode", "QR code", "qr"), v("group", "Group", "text"), v("weight", "Weight", "weight")];

/// The values row_of gives of a related record.
fn row_vars(kind: &str) -> &'static [Var] {
    match kind {
        "invoices" | "retail" | "estimates" | "orders" => BILL_ROW,
        "payments" | "wages" | "expenses" => PAYMENT_ROW,
        "works" => WORK_ROW,
        "products" => PRODUCT_ROW,
        "racks" => RACK_ROW,
        _ => CUSTOMER,
    }
}

/// catalog is what one of the company's own APIs can stand on: each module the person may read, with every value a field
/// can take from a record of it (key: the path), its own first and then each relation's. One related record gives its
/// values one by one (party.phone); a list of them is a table of rows, and its values one by one join over the rows.
pub fn catalog(actor: &AuthedActor) -> Vec<Value> {
    SOURCES
        .iter()
        .filter(|(k, _, _)| can_read(&actor.role, k))
        .map(|(k, label, _)| {
            let own = match *k {
                "wages" => vars_json(&[PAYMENT, WAGE, PARTY], &[]),
                "expenses" => vars_json(&[PAYMENT, EXPENSE], &[]),
                "commodities" => vars_json(&[ENTRY], &[]),
                "employees" => vars_json(&[CUSTOMER], &[]),
                // A type's lists of relations come below with the relation, by the same key.
                k => type_variables(type_of(k)).into_iter().filter(|x| !relations(k).iter().any(|r| x["key"] == r.0)).collect(),
            };
            let mut vars: Vec<Value> = own.into_iter().map(|mut x| { x["group"] = json!(if BUSINESS.iter().any(|b| x["key"] == b.0) { "Your business" } else { *label }); x }).collect();
            for (key, name, other, many) in relations(k).iter().filter(|r| can_read(&actor.role, r.2)) {
                if *many {
                    let mut row = vars_json(&[], &[(*key, *name, row_vars(other))]).remove(0);
                    row["group"] = json!(name);
                    vars.push(row);
                }
                for (ck, cl, ckind) in row_vars(other) {
                    vars.push(json!({ "key": format!("{key}.{ck}"), "label": format!("{name}: {}", cl.to_lowercase()), "kind": if *many { "text" } else { ckind }, "sample": "", "group": name }));
                }
            }
            for x in business_variables() {
                if !vars.iter().any(|y| y["key"] == x["key"]) {
                    let mut x = x;
                    x["group"] = json!("Your business");
                    vars.push(x);
                }
            }
            json!({ "kind": k, "label": label, "variables": vars })
        })
        .collect()
}

/// The modules a person may read, with the layout types each fills and what each relates to (GET /api/desktop/data).
pub fn sources_json(actor: &AuthedActor, own: &[apis::LabelApi]) -> Vec<Value> {
    SOURCES
        .iter()
        .filter(|(k, _, _)| can_read(&actor.role, k))
        .map(|(k, label, types)| {
            let rels: Vec<Value> = relations(k).iter().filter(|r| can_read(&actor.role, r.2)).map(|(key, l, other, many)| json!({ "key": key, "label": l, "kind": other, "many": many })).collect();
            let types: Vec<String> = types.iter().map(|t| t.to_string()).chain(own.iter().filter(|x| x.kind == *k).map(|x| x.type_key())).collect();
            json!({ "kind": k, "label": label, "types": types, "path": format!("/api/desktop/data/{k}"), "relations": rels, "api": format!("/api/records/{k}") })
        })
        .collect()
}
