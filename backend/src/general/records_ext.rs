use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use bson::{doc, Bson, DateTime as BsonDateTime, Document};
use chrono::{DateTime, Utc};
use rustc_hash::{FxHashMap, FxHashSet};
use serde::Deserialize;
use serde_json::{json, Map, Value};

use crate::auth::{
    authenticate_actor, enforce_csrf, enforce_plan, enforce_rate_limit_named, fail_resp,
    load_company, load_company_fresh, require_read, require_write, tab_header, AuthedActor,
};
use crate::docdb::{encode_datetime_key, encode_str_key, successor};
use crate::general::handlers::AppState;
use crate::general::labels::{consume_product_labels, MAX_BILL_LABELS};
use crate::models::{metal_from_bson, metal_to_bson, Company};
use crate::general::industry::valid_hsn;
use crate::ops::{
    bson_now_ms, code_of, half_away, ist_today, new_uuid, ok_val, qty_label, rev_of,
    round_fine, spawn_audit, title_words, touch_label, tx, valid_day, AppErr, MAX_MONEY, MAX_WEIGHT,
};
use crate::general::reminders::{sync_reminder, ReminderLink};
use crate::general::ledger::{rate_milli_of, type_of};
use crate::general::plans::kind_feature;
use crate::general::records::label_tag;

pub const MAX_KEYSET_PAGE: usize = 2000;
/// MAX_REFILLS is how many lines the list of rack refills shows.
const MAX_REFILLS: usize = 1000;
const SYNC_OVERLAP_MS: i64 = 30_000;
pub const MAX_DELTA: usize = 1000;

#[inline] pub fn gi64(d: &Document, k: &str) -> i64 {
    d.get_i64(k).or_else(|_| d.get_i32(k).map(i64::from)).or_else(|_| d.get_f64(k).map(|f| f as i64)).unwrap_or(0)
}
#[inline] pub fn gstr(d: &Document, k: &str) -> String { d.get_str(k).unwrap_or_default().to_string() }
#[inline] pub fn gbool(d: &Document, k: &str) -> bool { d.get_bool(k).unwrap_or(false) }
#[inline] pub fn gdt_ms(d: &Document, k: &str) -> i64 { d.get_datetime(k).ok().map(|t| t.timestamp_millis()).unwrap_or(0) }
#[inline] pub fn is_live(d: &Document) -> bool { !gbool(d, "is_delete") && !gbool(d, "is_settle") }
#[inline] pub fn set_s(d: &mut Document, k: &str, v: &str) { if v.is_empty() { d.remove(k); } else { d.insert(k, v); } }
#[inline] pub fn set_i(d: &mut Document, k: &str, v: i64) { if v == 0 { d.remove(k); } else { d.insert(k, v); } }
#[inline] pub fn set_b(d: &mut Document, k: &str, v: bool) { if v { d.insert(k, true); } else { d.remove(k); } }

pub fn bson_dt_rfc(d: &Document, k: &str) -> Option<String> {
    d.get_datetime(k)
        .ok()
        .and_then(|t| DateTime::from_timestamp_millis(t.timestamp_millis()))
        .map(|dt| dt.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
}

fn kind_label(kind: &str, dir: &str) -> &'static str {
    if kind == "expenses" && dir == "income" {
        return "Income";
    }
    match kind {
        "expenses" => "Expense",
        "commodities" => "Metal stock entry",
        "racks" => "Rack",
        "orders" => "Order",
        "invoices" => "Invoice",
        "estimates" => "Estimate",
        "retail" => "Retail invoice",
        "payments" => "Payment",
        "customers" => "Customer",
        "products" => "Product",
        "employees" => "Employee",
        "works" => "Work",
        "wages" => "Work payment",
        _ => "Record",
    }
}

#[inline]
fn signed_qty(mg: i64, pcs: i64) -> String {
    let sign = if mg >= 0 { "+" } else { "-" };
    let a = mg.unsigned_abs();
    let mut s = format!("{sign}{}.{:03} g", a / 1000, a % 1000);
    if pcs != 0 {
        s.push_str(&format!(" · {pcs:+} pcs"));
    }
    s
}

#[inline]
pub(crate) fn touch_at(bps: i64) -> String {
    if bps == 0 { String::new() } else { format!(" at {}", touch_label(bps)) }
}

#[inline]
fn signed_metal(d: &Document) -> i64 {
    match gstr(d, "dir").as_str() {
        "in" => gi64(d, "wt"),
        "out" => -gi64(d, "wt"),
        _ => 0,
    }
}

fn invoice_sign(t: &str) -> i64 {
    match t {
        "" | "sales" | "retail" | "purchase_return" => 1,
        "purchase" | "sales_return" => -1,
        _ => 0,
    }
}

fn order_type(t: &str) -> &str {
    if t == "purchase" { "purchase" } else { "sales" }
}

fn fine_field(prefix: &str, metal: &str) -> String {
    match metal {
        "Gold" => format!("{prefix}fg"),
        "Silver" => format!("{prefix}fs"),
        other => format!("{prefix}fx.{other}"),
    }
}

pub fn get_metal_i64(d: &Document, prefix: &str, metal: &str) -> i64 {
    match metal {
        "Gold" => gi64(d, &format!("{prefix}fg")),
        "Silver" => gi64(d, &format!("{prefix}fs")),
        other => d.get_document(format!("{prefix}fx")).ok().map(|m| gi64(m, other)).unwrap_or(0),
    }
}

pub fn add_metal_i64(d: &mut Document, prefix: &str, metal: &str, delta: i64) -> i64 {
    if delta == 0 || metal.is_empty() {
        return get_metal_i64(d, prefix, metal);
    }
    match metal {
        "Gold" | "Silver" => {
            let k = fine_field(prefix, metal);
            let nv = gi64(d, &k) + delta;
            set_i(d, &k, nv);
            nv
        }
        other => {
            let mk = format!("{prefix}fx");
            let mut fx = d.get_document(&mk).cloned().unwrap_or_default();
            let nv = gi64(&fx, other) + delta;
            if nv == 0 { fx.remove(other); } else { fx.insert(other, nv); }
            if fx.is_empty() { d.remove(&mk); } else { d.insert(&mk, fx); }
            nv
        }
    }
}

pub fn add_closing_amount_metal(d: &mut Document, metal: &str, delta: i64) -> i64 {
    let mut ax = d.get_document("cl_ax").cloned().unwrap_or_default();
    let nv = gi64(&ax, metal) + delta;
    if nv == 0 { ax.remove(metal); } else { ax.insert(metal, nv); }
    if ax.is_empty() { d.remove("cl_ax"); } else { d.insert("cl_ax", ax); }
    nv
}

fn group_path(raw: &str) -> String {
    raw.split('/')
        .map(|s| title_words(s.trim()))
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" / ")
}

fn rack_holds(rack: &Document, imitation: bool) -> (bool, bool) {
    match gstr(rack, "r_qty").as_str() {
        "piece" => (false, true),
        "both" => (true, true),
        "weight" => (true, false),
        _ => (true, imitation),
    }
}

fn rack_qty_words(weight: bool, pieces: bool) -> &'static str {
    match (weight, pieces) {
        (true, true) => "weight and pieces",
        (false, true) => "pieces",
        _ => "weight",
    }
}

fn valid_touch(imitation: bool, touch_bps: i64) -> bool {
    if imitation { touch_bps == 0 } else { (1..=10_000).contains(&touch_bps) }
}

pub fn sync_cursor() -> i64 { Utc::now().timestamp_millis() - SYNC_OVERLAP_MS }

pub fn page_cursor(d: &Document) -> String {
    let ms = gdt_ms(d, "c_at");
    let id = gstr(d, "_id");
    if ms <= 0 { format!("-.{id}") } else { format!("{ms}.{id}") }
}

fn parse_cursor(after: &str) -> Option<(Option<i64>, &str)> {
    let (ms_s, id) = after.split_once('.')?;
    if id.is_empty() { return None; }
    if ms_s == "-" { return Some((None, id)); }
    Some((ms_s.parse::<i64>().ok(), id))
}

#[derive(Default)]
pub struct NameMaps {
    pub customers: FxHashMap<String, String>,
    pub products: FxHashMap<String, String>,
    pub racks: FxHashMap<String, String>,
    pub employees: FxHashMap<String, String>,
}

pub async fn batch_names(state: &AppState, tid: &str, col: &str, ids: FxHashSet<String>) -> FxHashMap<String, String> {
    let mut out = FxHashMap::default();
    if ids.is_empty() { return out; }
    let keys: Vec<Vec<u8>> = ids.into_iter().map(|id| encode_str_key(&id)).collect();
    if let Ok(rows) = state.db.batch_get_docs(&state.db.main_db, col, &keys).await {
        for (_, raw, _) in rows {
            if let Ok(d) = bson::deserialize_from_slice::<Document>(&raw) {
                if d.get_str("tid").ok() == Some(tid) {
                    out.insert(gstr(&d, "_id"), gstr(&d, "name"));
                }
            }
        }
    }
    out
}

pub async fn load_name_maps<D: std::borrow::Borrow<Document>>(state: &AppState, tid: &str, docs: &[D]) -> NameMaps {
    let (mut c_ids, mut p_ids, mut r_ids, mut e_ids) = (FxHashSet::default(), FxHashSet::default(), FxHashSet::default(), FxHashSet::default());
    for d in docs {
        let d: &Document = d.borrow();
        let cid = gstr(d, "cus_id");
        if !cid.is_empty() { c_ids.insert(cid.clone()); e_ids.insert(cid); }
        if let Ok(arr) = d.get_array("r_items") {
            for it in arr.iter().filter_map(Bson::as_document) {
                let pid = gstr(it, "pro_id");
                if !pid.is_empty() { p_ids.insert(pid); }
            }
        }
        if let Ok(arr) = d.get_array("lines") {
            for ln in arr.iter().filter_map(Bson::as_document) {
                let pid = gstr(ln, "pro_id");
                if !pid.is_empty() { p_ids.insert(pid); }
                let rid = gstr(ln, "rac_id");
                if !rid.is_empty() { r_ids.insert(rid); }
            }
        }
    }
    // From the lists in RAM first, when they are there; settled and deleted records, which RAM leaves out, and lists
    // nobody opened are read by ID.
    let mut ram = NameMaps::default();
    if let Some(t) = super::pages::held(state, tid, &["customers", "products", "racks", "employees"]).await {
        for (kind, ids, out) in [
            ("customers", &mut c_ids, &mut ram.customers),
            ("products", &mut p_ids, &mut ram.products),
            ("racks", &mut r_ids, &mut ram.racks),
            ("employees", &mut e_ids, &mut ram.employees),
        ] {
            ids.retain(|id| match t.doc(kind, id) {
                Some(d) => {
                    out.insert(id.clone(), gstr(d, "name"));
                    false
                }
                None => true,
            });
        }
    }
    let (mut customers, mut products, mut racks, mut employees) = tokio::join!(
        batch_names(state, tid, "customers", c_ids),
        batch_names(state, tid, "products", p_ids),
        batch_names(state, tid, "racks", r_ids),
        batch_names(state, tid, "employees", e_ids),
    );
    customers.extend(ram.customers);
    products.extend(ram.products);
    racks.extend(ram.racks);
    employees.extend(ram.employees);
    NameMaps { customers, products, racks, employees }
}

pub fn bson_map_i64_json(d: &Document) -> Value {
    let mut m = Map::new();
    for (k, v) in d {
        let n = v.as_i64().or_else(|| v.as_i32().map(i64::from)).unwrap_or(0);
        if n != 0 { m.insert(k.clone(), json!(n)); }
    }
    Value::Object(m)
}

pub fn record_to_json(kind: &str, d: &Document, names: &NameMaps) -> Value {
    let mut m = Map::new();
    let id = gstr(d, "_id");
    m.insert("id".into(), json!(id));
    m.insert("kind".into(), json!(kind));

    let push_s = |m: &mut Map<String, Value>, jk: &str, bk: &str| {
        let v = gstr(d, bk);
        if !v.is_empty() { m.insert(jk.into(), json!(v)); }
    };
    let push_i = |m: &mut Map<String, Value>, jk: &str, bk: &str| {
        let v = gi64(d, bk);
        if v != 0 { m.insert(jk.into(), json!(v)); }
    };
    let push_b = |m: &mut Map<String, Value>, jk: &str, bk: &str| {
        if gbool(d, bk) { m.insert(jk.into(), json!(true)); }
    };

    push_s(&mut m, "code", "code");
    push_s(&mut m, "name", "name");
    push_s(&mut m, "businessName", "bus_n");
    push_s(&mut m, "email", "email");
    if let Ok(arr) = d.get_array("phones") {
        let ps: Vec<String> = arr.iter().filter_map(Bson::as_str).map(String::from).collect();
        if !ps.is_empty() { m.insert("phones".into(), json!(ps)); }
    }
    push_s(&mut m, "address", "addr");
    push_s(&mut m, "city", "city");
    push_s(&mut m, "state", "state");
    push_s(&mut m, "gstin", "gstin");
    push_s(&mut m, "category", "cat");
    push_s(&mut m, "group", "grp");
    let c = gstr(d, "c");
    if !c.is_empty() { m.insert("metal".into(), json!(metal_from_bson(&c))); }
    push_s(&mut m, "purity", "purity");
    push_s(&mut m, "hsn", "hsn");
    push_s(&mut m, "qrCode", "qr");
    if let Ok(arr) = d.get_array("imgs") {
        let imgs: Vec<String> = arr.iter().filter_map(Bson::as_str).map(String::from).collect();
        if !imgs.is_empty() { m.insert("images".into(), json!(imgs)); }
    }
    // An order's photos and documents (orderfiles.rs).
    if let Ok(arr) = d.get_array("files") {
        let files: Vec<Value> = arr.iter().filter_map(Bson::as_document).filter_map(|f| crate::m::from_doc::<crate::mdl::OrderFile>(f.clone()).ok()).map(|f| json!(f)).collect();
        if !files.is_empty() { m.insert("files".into(), json!(files)); }
    }
    push_s(&mut m, "notes", "notes");
    push_s(&mut m, "status", "status");
    push_s(&mut m, "date", "date");
    push_s(&mut m, "dueDate", "due");
    push_s(&mut m, "method", "method");
    push_s(&mut m, "type", "type");
    push_s(&mut m, "direction", "dir");
    push_s(&mut m, "paymentId", "pay_id");
    push_s(&mut m, "meltId", "melt_id");
    push_s(&mut m, "reminderId", "rem_id");
    push_s(&mut m, "convertedId", "conv_id");
    push_s(&mut m, "fromOrder", "from_ord");
    push_s(&mut m, "rackQty", "r_qty");
    push_b(&mut m, "box", "box");
    push_i(&mut m, "boxWeightMg", "box_wt");
    push_s(&mut m, "soldIn", "sold");
    push_i(&mut m, "weightMg", "wt");
    push_i(&mut m, "bookMg", "book_wt");
    push_i(&mut m, "minStockMg", "min_wt");
    // A product's own auto-remove weight (productclear.rs); 0 uses Settings' default.
    push_i(&mut m, "clearMg", "clr_wt");
    push_i(&mut m, "amountPaise", "amt");
    push_i(&mut m, "paidPaise", "paid");
    push_i(&mut m, "taxBps", "tax");
    push_b(&mut m, "noTax", "no_tax");
    push_b(&mut m, "igst", "igst");
    push_i(&mut m, "discountPaise", "disc");
    push_b(&mut m, "remind", "rem");
    push_s(&mut m, "aesFrom", "aes_fr");
    push_s(&mut m, "aesTo", "aes_to");
    push_s(&mut m, "aesFromName", "aes_fn");
    push_s(&mut m, "aesToName", "aes_tn");
    push_s(&mut m, "aesStatus", "aes_st");

    let cus_id = gstr(d, "cus_id");
    if !cus_id.is_empty() {
        m.insert("customerId".into(), json!(cus_id));
        let cname = if matches!(kind, "works" | "wages") {
            names.employees.get(&cus_id).cloned()
        } else {
            names.customers.get(&cus_id).cloned()
        };
        if let Some(cn) = cname.filter(|s| !s.is_empty()) {
            m.insert("customerName".into(), json!(cn));
        }
    }

    push_i(&mut m, "openingPaise", "op_amt");
    push_i(&mut m, "closingPaise", "cl_amt");
    push_i(&mut m, "openingFineGoldMg", "op_fg");
    push_i(&mut m, "openingFineSilverMg", "op_fs");
    push_i(&mut m, "closingFineGoldMg", "cl_fg");
    push_i(&mut m, "closingFineSilverMg", "cl_fs");
    if let Ok(fx) = d.get_document("op_fx") { if !fx.is_empty() { m.insert("openingFine".into(), bson_map_i64_json(fx)); } }
    if let Ok(fx) = d.get_document("cl_fx") { if !fx.is_empty() { m.insert("closingFine".into(), bson_map_i64_json(fx)); } }
    if let Ok(ax) = d.get_document("op_ax") { if !ax.is_empty() { m.insert("openingAmounts".into(), bson_map_i64_json(ax)); } }
    if let Ok(ax) = d.get_document("cl_ax") { if !ax.is_empty() { m.insert("closingAmounts".into(), bson_map_i64_json(ax)); } }

    if let Ok(arr) = d.get_array("stk") {
        let stocks: Vec<Value> = arr.iter().filter_map(Bson::as_document).map(|s| {
            let mut sm = Map::new();
            sm.insert("touchBps".into(), json!(gi64(s, "touch")));
            if gi64(s, "wt") != 0 { sm.insert("weightMg".into(), json!(gi64(s, "wt"))); }
            if gi64(s, "pcs") != 0 { sm.insert("pieces".into(), json!(gi64(s, "pcs"))); }
            if let Some(at) = bson_dt_rfc(s, "at") { sm.insert("addedAt".into(), json!(at)); }
            if gbool(s, "unf") { sm.insert("unfinished".into(), json!(true)); }
            Value::Object(sm)
        }).collect();
        if !stocks.is_empty() { m.insert("stocks".into(), Value::Array(stocks)); }
    }

    if let Ok(arr) = d.get_array("r_items") {
        let items: Vec<Value> = arr.iter().filter_map(Bson::as_document).map(|it| {
            let pid = gstr(it, "pro_id");
            let pname = names.products.get(&pid).cloned().unwrap_or_default();
            let mut im = Map::new();
            im.insert("productId".into(), json!(pid));
            im.insert("productName".into(), json!(pname));
            im.insert("touchBps".into(), json!(gi64(it, "touch")));
            if gi64(it, "wt") != 0 { im.insert("weightMg".into(), json!(gi64(it, "wt"))); }
            if gi64(it, "pcs") != 0 { im.insert("pieces".into(), json!(gi64(it, "pcs"))); }
            Value::Object(im)
        }).collect();
        if !items.is_empty() { m.insert("rackItems".into(), Value::Array(items)); }
    }
    // A rack's total is its lines' sum: racks saved before v1.66 by the stats service may hold a stale "wt".
    if kind == "racks" {
        let total: i64 = d.get_array("r_items").map(|a| a.iter().filter_map(Bson::as_document).map(|it| gi64(it, "wt")).sum()).unwrap_or(0);
        if total != 0 { m.insert("weightMg".into(), json!(total)); } else { m.remove("weightMg"); }
    }
    // Orders: the invoices that took their lines (Convert to invoice, a part at a time or all at once).
    if let Ok(arr) = d.get_array("invs") {
        let ids: Vec<Value> = arr.iter().filter_map(Bson::as_str).map(|x| json!(x)).collect();
        if !ids.is_empty() { m.insert("invoiceIds".into(), Value::Array(ids)); }
    }
    // Racks: a temporary rack (overflow stock that refills the others) and the refill marks of a normal rack.
    push_b(&mut m, "temp", "tmp");
    if let Ok(arr) = d.get_array("fill") {
        let fills: Vec<Value> = arr.iter().filter_map(Bson::as_document).map(|f| json!({
            "productId": gstr(f, "pro_id"), "touchBps": gi64(f, "touch"), "weightMg": gi64(f, "wt"), "pieces": gi64(f, "pcs"),
        })).collect();
        if !fills.is_empty() { m.insert("fills".into(), Value::Array(fills)); }
    }

    if let Ok(arr) = d.get_array("lines") {
        let lines: Vec<Value> = arr.iter().filter_map(Bson::as_document).map(|ln| {
            let pid = gstr(ln, "pro_id");
            let rid = gstr(ln, "rac_id");
            let desc = if !pid.is_empty() {
                names.products.get(&pid).cloned().unwrap_or_else(|| gstr(ln, "desc"))
            } else { gstr(ln, "desc") };
            let rname = if !rid.is_empty() { names.racks.get(&rid).cloned().unwrap_or_default() } else { String::new() };
            let bags: Vec<Value> = ln.get_array("bags").ok().map(|bs| {
                bs.iter().filter_map(Bson::as_document).map(|b| {
                    json!({ "count": gi64(b, "cnt"), "bagWeightMg": gi64(b, "bag_wt") })
                }).collect()
            }).unwrap_or_default();
            let mut lm = json!({
                "productId": pid,
                "description": desc,
                "hsn": gstr(ln, "hsn"),
                "metal": metal_from_bson(&gstr(ln, "c")),
                "touchBps": gi64(ln, "touch"),
                "weightMg": gi64(ln, "wt"),
                "bags": bags,
                "bagCount": gi64(ln, "bag_c"),
                "bagWeightMg": gi64(ln, "bag_wt"),
                "netWeightMg": gi64(ln, "net"),
                "wastageBps": gi64(ln, "wst"),
                "fineMg": gi64(ln, "fine"),
                "rateType": gstr(ln, "rate_t"),
                "pieces": gi64(ln, "pcs"),
                "ratePaise": gi64(ln, "rate"),
                "taxBps": gi64(ln, "tax"),
                "amountPaise": gi64(ln, "amt"),
                "taxPaise": gi64(ln, "tax_amt"),
                "rackId": rid,
                "rackName": rname,
            });
            let lo = lm.as_object_mut().unwrap();
            if gi64(ln, "rate_m") != 0 { lo.insert("rateMilli".into(), json!(gi64(ln, "rate_m"))); }
            if gi64(ln, "s_touch") != 0 { lo.insert("stockTouchBps".into(), json!(gi64(ln, "s_touch"))); }
            if gi64(ln, "t_to") != 0 { lo.insert("touchToBps".into(), json!(gi64(ln, "t_to"))); }
            if gi64(ln, "disc") != 0 { lo.insert("discountPaise".into(), json!(gi64(ln, "disc"))); }
            if !gstr(ln, "lbl").is_empty() { lo.insert("label".into(), json!(gstr(ln, "lbl"))); }
            if !gstr(ln, "note").is_empty() { lo.insert("note".into(), json!(gstr(ln, "note"))); }
            if let Ok(low) = ln.get_array("low") {
                let ls: Vec<String> = low.iter().filter_map(Bson::as_str).map(String::from).collect();
                if !ls.is_empty() { lo.insert("lowFor".into(), json!(ls)); }
            }
            if !gstr(ln, "tag").is_empty() { lo.insert("tag".into(), json!(gstr(ln, "tag"))); }
            if let Ok(tags) = ln.get_array("tags") {
                let ts: Vec<String> = tags.iter().filter_map(Bson::as_str).map(String::from).collect();
                if !ts.is_empty() { lo.insert("tags".into(), json!(ts)); }
            }
            if !gstr(ln, "rng_id").is_empty() { lo.insert("rangeId".into(), json!(gstr(ln, "rng_id"))); }
            if gi64(ln, "rng_rm") != 0 { lo.insert("rangeRemoveCount".into(), json!(gi64(ln, "rng_rm"))); }
            lm
        }).collect();
        if !lines.is_empty() { m.insert("lines".into(), Value::Array(lines)); }
    }

    if let Ok(bal) = d.get_document("bal") {
        let mut bm = Map::new();
        bm.insert("beforePaise".into(), json!(gi64(bal, "b_amt")));
        bm.insert("beforeFineMg".into(), json!(gi64(bal, "b_fine")));
        bm.insert("afterPaise".into(), json!(gi64(bal, "a_amt")));
        bm.insert("afterFineMg".into(), json!(gi64(bal, "a_fine")));
        if let Some(at) = bson_dt_rfc(bal, "at") { bm.insert("at".into(), json!(at)); }
        m.insert("balance".into(), Value::Object(bm));
    }

    if let Some(ca) = bson_dt_rfc(d, "c_at") { m.insert("createdAt".into(), json!(ca)); }
    if let Some(ua) = bson_dt_rfc(d, "u_at") { m.insert("updatedAt".into(), json!(ua)); }
    let rev = rev_of(&id, gdt_ms(d, "u_at"));
    if !rev.is_empty() { m.insert("rev".into(), json!(rev)); }
    Value::Object(m)
}

pub async fn get_live_doc(state: &AppState, tid: &str, col: &str, id: &str) -> Result<Option<Document>, AppErr> {
    let Some((d, _)) = state.db.get_doc(&state.db.main_db, col, id).await? else { return Ok(None) };
    if d.get_str("tid").ok() != Some(tid) || !is_live(&d) { return Ok(None); }
    Ok(Some(d))
}

async fn records_by_id_map(state: &AppState, tid: &str, col: &str, ids: &[String]) -> FxHashMap<String, Document> {
    let mut out = FxHashMap::default();
    if ids.is_empty() { return out; }
    let mut seen = FxHashSet::default();
    let keys: Vec<Vec<u8>> = ids.iter().filter(|id| !id.is_empty() && seen.insert((*id).clone())).map(|id| encode_str_key(id)).collect();
    if let Ok(rows) = state.db.batch_get_docs(&state.db.main_db, col, &keys).await {
        for (_, raw, _) in rows {
            if let Ok(d) = bson::deserialize_from_slice::<Document>(&raw) {
                if d.get_str("tid").ok() == Some(tid) && is_live(&d) {
                    out.insert(gstr(&d, "_id"), d);
                }
            }
        }
    }
    out
}

fn match_text(d: &Document, q_low: &str, names: &NameMaps) -> bool {
    for f in ["name", "code", "bus_n", "hsn", "qr", "cat", "grp", "email", "gstin", "uname", "addr", "city", "purity", "notes"] {
        if gstr(d, f).to_ascii_lowercase().contains(q_low) {
            return true;
        }
    }
    if let Ok(phones) = d.get_array("phones") {
        if phones.iter().filter_map(Bson::as_str).any(|p| p.to_ascii_lowercase().contains(q_low)) {
            return true;
        }
    }
    let cid = gstr(d, "cus_id");
    !cid.is_empty()
        && (names.customers.get(&cid).is_some_and(|n| n.to_ascii_lowercase().contains(q_low))
            || names.employees.get(&cid).is_some_and(|n| n.to_ascii_lowercase().contains(q_low)))
}

#[derive(Deserialize)]
pub struct ListQuery {
    pub q: Option<String>,
    pub after: Option<String>,
    pub since: Option<String>,
    pub page: Option<i64>,
    pub limit: Option<i64>,
}

pub(crate) async fn auth_kind(state: &AppState, method: &Method, headers: &HeaderMap, kind: &str, write: bool) -> Result<AuthedActor, Response> {
    let actor = authenticate_actor(headers, &state.db, &state.redis, &state.auth).await?;
    enforce_csrf(method, headers, &actor)?;
    enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await?;
    enforce_plan(&actor, kind_feature(kind), &state.db, &state.redis, &state.auth).await?;
    if write { require_write(&actor, kind)?; } else { require_read(&actor, kind)?; }
    Ok(actor)
}

async fn list_kind_impl(state: &AppState, headers: &HeaderMap, kind: &'static str, q: ListQuery) -> Response {
    let actor = match auth_kind(state, &Method::GET, headers, kind, false).await { Ok(a) => a, Err(r) => return r };
    let tid = &actor.tenant_id;
    let search = q.q.as_deref().unwrap_or("").trim().to_string();
    if search.len() > 100 { return fail_resp(400, "Search is too long"); }

    // Delta sync (?since=<cursor>)
    if let Some(ref since_raw) = q.since {
        if search.is_empty() {
            let Ok(ms) = since_raw.parse::<i64>() else { return fail_resp(400, "This list position is not valid; reload the page") };
            if ms <= 0 { return fail_resp(400, "This list position is not valid; reload the page"); }
            let cursor = sync_cursor();
            let c_lo = encode_datetime_key(BsonDateTime::from_millis(ms));
            let rows = match state.db.query_idx_docs(&state.db.main_db, kind, "tid_1_u_at_1", encode_str_key(tid), Some(c_lo), None, false, false, Some((MAX_DELTA + 1) as i32)).await {
                Ok(r) => r,
                Err(e) => return AppErr::Internal(e).into_response("list_since"),
            };
            if rows.len() > MAX_DELTA {
                return (StatusCode::OK, Json(json!({ "message": "Reload the list", "full": true, "data": [], "cursor": cursor }))).into_response();
            }
            let (mut live, mut gone) = (Vec::new(), Vec::new());
            for (d, _) in rows {
                if is_live(&d) { live.push(d); } else { gone.push(gstr(&d, "_id")); }
            }
            let names = load_name_maps(state, tid, &live).await;
            let data: Vec<Value> = live.iter().map(|d| record_to_json(kind, d, &names)).collect();
            return (StatusCode::OK, Json(json!({ "message": format!("{} {kind} changed", data.len() + gone.len()), "data": data, "gone": gone, "cursor": cursor }))).into_response();
        }
    }

    // Whatever is not a delta walks the whole list: it takes one of the seats for heavy reads, as the other lists do.
    let _seat = match super::live::app() {
        Some(a) => match super::guard::take_seat(&a).await {
            Ok(p) => Some(p),
            Err(r) => return r,
        },
        None => None,
    };
    // Keyset pagination (?after=<cursor>)
    if let Some(ref after) = q.after {
        let limit = q.limit.unwrap_or(15);
        if !(1..=MAX_KEYSET_PAGE as i64).contains(&limit) {
            return fail_resp(400, &format!("Limit must be 1–{MAX_KEYSET_PAGE}"));
        }
        let cursor = sync_cursor();
        // The list in RAM, in the same order as the database's: newest saved first, then by ID.
        let all = match super::pages::list(state, tid, kind).await {
            Ok(v) => v,
            Err(e) => return AppErr::Internal(e).into_response("list_after"),
        };
        let place = parse_cursor(after).map(|(ms, id)| (ms.unwrap_or(0), id));
        let mut rest = all.into_iter().skip_while(|d| place.is_some_and(|(ms, id)| {
            let at = gdt_ms(d, "c_at").max(0);
            at > ms || (at == ms && gstr(d, "_id").as_str() <= id)
        }));
        let want = limit as usize + 1;
        let picked: Vec<_> = if search.is_empty() {
            rest.take(want).collect()
        } else {
            let found: Vec<_> = rest.by_ref().collect();
            let names = load_name_maps(state, tid, &found).await;
            let q_low = search.to_ascii_lowercase();
            found.into_iter().filter(|d| match_text(d, &q_low, &names)).take(want).collect()
        };
        let slice = &picked[..picked.len().min(limit as usize)];
        let names = load_name_maps(state, tid, slice).await;
        let next = if picked.len() >= want { slice.last().map(|d| page_cursor(d)).unwrap_or_default() } else { String::new() };
        let data: Vec<Value> = slice.iter().map(|d| record_to_json(kind, d, &names)).collect();
        return (StatusCode::OK, Json(json!({ "message": format!("{} {kind} found", data.len()), "data": data, "next": next, "limit": limit, "cursor": cursor }))).into_response();
    }

    // Offset pagination (?page=&limit=)
    let page = q.page.unwrap_or(1);
    let limit = q.limit.unwrap_or(15);
    if !(1..=500).contains(&page) || !(1..=200).contains(&limit) {
        return fail_resp(400, "Page must be 1–500 and limit 1–200");
    }
    let mut docs = match super::pages::list(state, tid, kind).await {
        Ok(v) => v,
        Err(e) => return AppErr::Internal(e).into_response("list_paged"),
    };
    if !search.is_empty() {
        let names = load_name_maps(state, tid, &docs).await;
        let q_low = search.to_ascii_lowercase();
        docs.retain(|d| match_text(d, &q_low, &names));
    }
    let total = docs.len() as i64;
    let skip = ((page - 1) * limit) as usize;
    let slice = if skip >= docs.len() { &[] } else { &docs[skip..docs.len().min(skip + limit as usize)] };
    let names = load_name_maps(state, tid, slice).await;
    let data: Vec<Value> = slice.iter().map(|d| record_to_json(kind, d, &names)).collect();
    (StatusCode::OK, Json(json!({ "message": format!("{total} {kind} found"), "data": data, "total": total, "page": page, "limit": limit }))).into_response()
}

fn check_metal_value(co: &Company, metal_in: &str) -> Result<String, AppErr> {
    let m = if metal_in.trim().is_empty() { co.first_metal() } else { metal_in.trim().to_string() };
    if !co.known_metal(&m) {
        return Err(AppErr::Biz(format!("Unknown metal {m}. Add it under Settings → Metal and weights")));
    }
    Ok(m)
}

fn touch_of_line(ln: &Document) -> i64 {
    let st = gi64(ln, "s_touch");
    if st > 0 { st } else { gi64(ln, "touch") }
}

fn stock_at(prod: &Document, touch_bps: i64) -> (i64, i64) {
    prod.get_array("stk")
        .ok()
        .and_then(|arr| {
            arr.iter()
                .filter_map(Bson::as_document)
                .find(|s| gi64(s, "touch") == touch_bps)
                .map(|s| (gi64(s, "wt"), gi64(s, "pcs")))
        })
        .unwrap_or((0, 0))
}

fn held_on_rack(rack: &Document, product_id: &str, touch_bps: i64) -> (i64, i64) {
    rack.get_array("r_items")
        .ok()
        .and_then(|arr| {
            arr.iter()
                .filter_map(Bson::as_document)
                .find(|it| gstr(it, "pro_id") == product_id && gi64(it, "touch") == touch_bps)
                .map(|it| (gi64(it, "wt"), gi64(it, "pcs")))
        })
        .unwrap_or((0, 0))
}

async fn move_stock(
    state: &AppState,
    tid: &str,
    product_id: &str,
    touch_bps: i64,
    delta: i64,
    pcs: i64,
) -> Result<Option<(Document, Document)>, AppErr> {
    if delta == 0 && pcs == 0 {
        let Some(d) = get_live_doc(state, tid, "products", product_id).await? else { return Ok(None) };
        return Ok(Some((d.clone(), d)));
    }
    let now = bson_now_ms();
    let mut short = false;
    let res = state
        .db
        .update_doc_with(&state.db.main_db, "products", product_id, |old| {
            if old.get_str("tid").ok() != Some(tid) || !is_live(old) {
                return Ok(None);
            }
            let mut d = old.clone();
            let mut stk: Vec<Document> = d
                .get_array("stk")
                .ok()
                .map(|a| a.iter().filter_map(Bson::as_document).cloned().collect())
                .unwrap_or_default();
            if let Some(pos) = stk.iter().position(|s| gi64(s, "touch") == touch_bps) {
                let nw = gi64(&stk[pos], "wt") + delta;
                let np = gi64(&stk[pos], "pcs") + pcs;
                if nw < 0 || np < 0 {
                    short = true;
                    return Ok(None);
                }
                if nw == 0 && np == 0 {
                    stk.remove(pos);
                } else {
                    set_i(&mut stk[pos], "wt", nw);
                    set_i(&mut stk[pos], "pcs", np);
                    if delta > 0 || pcs > 0 { stk[pos].insert("at", now); }
                }
            } else {
                if delta < 0 || pcs < 0 {
                    short = true;
                    return Ok(None);
                }
                if stk.len() >= 100 {
                    short = true;
                    return Ok(None);
                }
                let mut line = doc! { "touch": touch_bps, "at": now };
                set_i(&mut line, "wt", delta);
                set_i(&mut line, "pcs", pcs);
                stk.push(line);
                stk.sort_by_key(|s| gi64(s, "touch"));
            }
            if stk.is_empty() { d.remove("stk"); } else { d.insert("stk", stk.into_iter().map(Bson::Document).collect::<Vec<_>>()); }
            d.insert("u_at", now);
            Ok(Some((d, ())))
        })
        .await?;
    if short {
        return Ok(None);
    }
    Ok(res.map(|(b, a, _)| (b, a)))
}

pub(crate) async fn rack_lines_for(state: &AppState, tid: &str, product_id: &str, touch_bps: i64) -> (Vec<(String, i64, i64)>, i64, i64) {
    let c_lo = encode_str_key(product_id);
    let c_hi = successor(&c_lo);
    let rows = state
        .db
        .query_idx_docs(&state.db.main_db, "racks", "tid_1_r_items.pro_id_1", encode_str_key(tid), Some(c_lo), c_hi, false, false, None)
        .await
        .unwrap_or_default();
    let mut lines = Vec::new();
    let (mut tw, mut tp) = (0i64, 0i64);
    for (r, _) in rows {
        if !is_live(&r) { continue; }
        if let Ok(arr) = r.get_array("r_items") {
            for it in arr.iter().filter_map(Bson::as_document) {
                if gstr(it, "pro_id") == product_id && gi64(it, "touch") == touch_bps {
                    let (w, p) = (gi64(it, "wt"), gi64(it, "pcs"));
                    lines.push((gstr(&r, "_id"), w, p));
                    tw += w;
                    tp += p;
                }
            }
        }
    }
    lines.sort_by(|x, y| y.1.cmp(&x.1).then_with(|| y.2.cmp(&x.2)));
    (lines, tw, tp)
}

/// How a rack move treats the rack's refill mark of that product line ("fill": the most a normal rack held of it).
/// Sales and trims leave the mark, so mark − now is what the rack is short and a temporary rack can refill it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fill {
    /// Stock came on (placed, shifted in, a purchase): the mark rises to what the rack now holds, if that is more.
    Raise,
    /// Stock left by hand (removed, shifted away): the mark falls to what the rack now holds; it is not short.
    Lower,
    /// Stock left on a bill or a trim: the mark stays, and is set to what the rack held before if there was none.
    Keep,
}

/// Applies a move to a rack's refill marks. `before` and `after` are the line's (weight, pieces). Temporary racks and
/// boxes keep no marks.
/// A rack's total weight is the sum of its lines. Every write of a rack's lines here
/// totals it again, so lists, low-rack alerts never read a total the lines have moved away from.
fn rack_total(d: &mut Document) {
    let total: i64 = d.get_array("r_items").map(|a| a.iter().filter_map(Bson::as_document).map(|it| gi64(it, "wt")).sum()).unwrap_or(0);
    set_i(d, "wt", total);
}

fn mark_fill(d: &mut Document, product_id: &str, touch_bps: i64, before: (i64, i64), after: (i64, i64), mode: Fill) {
    if gbool(d, "tmp") || gbool(d, "box") {
        d.remove("fill");
        return;
    }
    let mut fills: Vec<Document> = d.get_array("fill").ok().map(|a| a.iter().filter_map(Bson::as_document).cloned().collect()).unwrap_or_default();
    let pos = fills.iter().position(|f| gstr(f, "pro_id") == product_id && gi64(f, "touch") == touch_bps);
    let mark = pos.map(|i| (gi64(&fills[i], "wt"), gi64(&fills[i], "pcs")));
    let next = match (mode, mark) {
        (Fill::Raise, Some((w, p))) => Some((w.max(after.0), p.max(after.1))),
        (Fill::Raise, None) => Some(after),
        (Fill::Lower, Some((w, p))) => Some((w.min(after.0), p.min(after.1))),
        (Fill::Lower, None) => None,
        (Fill::Keep, Some(m)) => Some(m),
        (Fill::Keep, None) => Some(before),
    };
    match (pos, next) {
        (Some(i), Some((w, p))) if w > 0 || p > 0 => { set_i(&mut fills[i], "wt", w); set_i(&mut fills[i], "pcs", p); }
        (Some(i), _) => { fills.remove(i); }
        (None, Some((w, p))) if w > 0 || p > 0 => {
            let mut f = doc! { "pro_id": product_id, "touch": touch_bps };
            set_i(&mut f, "wt", w);
            set_i(&mut f, "pcs", p);
            fills.push(f);
        }
        _ => {}
    }
    // Marks are capped at 200 lines, as rack lines are.
    fills.truncate(200);
    if fills.is_empty() { d.remove("fill"); } else { d.insert("fill", fills.into_iter().map(Bson::Document).collect::<Vec<_>>()); }
}

/// Sets a rack's refill marks to what it holds now: a rack filled or edited by hand is full as it is.
fn reset_fills(d: &mut Document) {
    if gbool(d, "tmp") || gbool(d, "box") {
        d.remove("fill");
        return;
    }
    let fills: Vec<Bson> = d
        .get_array("r_items")
        .ok()
        .map(|a| a.iter().filter_map(Bson::as_document).map(|it| {
            let mut f = doc! { "pro_id": gstr(it, "pro_id"), "touch": gi64(it, "touch") };
            set_i(&mut f, "wt", gi64(it, "wt"));
            set_i(&mut f, "pcs", gi64(it, "pcs"));
            Bson::Document(f)
        }).collect())
        .unwrap_or_default();
    if fills.is_empty() { d.remove("fill"); } else { d.insert("fill", fills); }
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn move_rack(
    state: &AppState,
    actor: &AuthedActor,
    rack_id: &str,
    product_id: &str,
    touch_bps: i64,
    delta: i64,
    pcs: i64,
    detail: &str,
    path: &str,
    mode: Fill,
) -> Result<Document, AppErr> {
    let tid = &actor.tenant_id;
    let now = bson_now_ms();
    let mut err_msg: Option<String> = None;
    let res = state
        .db
        .update_doc_with(&state.db.main_db, "racks", rack_id, |old| {
            if old.get_str("tid").ok() != Some(tid.as_str()) || !is_live(old) {
                err_msg = Some("A selected rack is unavailable".into());
                return Ok(None);
            }
            let mut d = old.clone();
            let rname = gstr(&d, "name");
            let mut items: Vec<Document> = d
                .get_array("r_items")
                .ok()
                .map(|a| a.iter().filter_map(Bson::as_document).cloned().collect())
                .unwrap_or_default();
            let pos = items.iter().position(|x| gstr(x, "pro_id") == product_id && gi64(x, "touch") == touch_bps);
            let (hw, hp) = pos.map(|i| (gi64(&items[i], "wt"), gi64(&items[i], "pcs"))).unwrap_or((0, 0));
            if hw + delta < 0 || hp + pcs < 0 || (pos.is_none() && delta <= 0 && pcs <= 0) {
                err_msg = Some(format!(
                    "Cannot remove {} from {rname}: {rname} only holds {} of that product{}",
                    qty_label((-delta).max(0), (-pcs).max(0)),
                    qty_label(hw, hp),
                    touch_at(touch_bps)
                ));
                return Ok(None);
            }
            // A line whose stock is gone leaves the rack: no weight and no pieces, or no weight left on a line at a
            // touch, whose pieces are not stock on their own (an imitation's, at touch 0, are). ledger.rs does the same.
            match pos {
                Some(i) if hw + delta == 0 && (hp + pcs == 0 || (touch_bps > 0 && hw > 0)) => { items.remove(i); }
                Some(i) => {
                    set_i(&mut items[i], "wt", hw + delta);
                    set_i(&mut items[i], "pcs", hp + pcs);
                    items[i].insert("u_at", now);
                    if delta > 0 || pcs > 0 { items[i].insert("at", now); }
                }
                None => {
                    let mut it = doc! { "pro_id": product_id, "touch": touch_bps, "at": now, "u_at": now };
                    set_i(&mut it, "wt", delta);
                    set_i(&mut it, "pcs", pcs);
                    items.push(it);
                }
            }
            if items.len() > 200 {
                err_msg = Some("One or more fields are too long".into());
                return Ok(None);
            }
            if items.is_empty() { d.remove("r_items"); } else { d.insert("r_items", items.into_iter().map(Bson::Document).collect::<Vec<_>>()); }
            rack_total(&mut d);
            mark_fill(&mut d, product_id, touch_bps, (hw, hp), (hw + delta, hp + pcs), mode);
            d.insert("u_at", now);
            Ok(Some((d, ())))
        })
        .await?;
    if let Some(m) = err_msg { return Err(AppErr::Biz(m)); }
    let Some((before, after, _)) = res else { return Err(AppErr::Biz("A selected rack is unavailable".into())) };
    state.redis.index_record_search(tid, "racks", rack_id, &after);
    let b_items = before.get_array("r_items").cloned().unwrap_or_default();
    let a_items = after.get_array("r_items").cloned().unwrap_or_default();
    spawn_audit(
        &state.db,
        actor,
        "updated racks",
        "racks",
        rack_id,
        detail,
        "POST",
        path,
        Some(&json!({ "rackItems": b_items.iter().filter_map(Bson::as_document).map(rack_item_audit_json).collect::<Vec<_>>() })),
        Some(&json!({ "rackItems": a_items.iter().filter_map(Bson::as_document).map(rack_item_audit_json).collect::<Vec<_>>() })),
    );
    Ok(after)
}

fn rack_item_audit_json(it: &Document) -> Value {
    json!({
        "productId": gstr(it, "pro_id"),
        "touchBps": gi64(it, "touch"),
        "weightMg": gi64(it, "wt"),
        "pieces": gi64(it, "pcs"),
    })
}

async fn trim_racks(state: &AppState, actor: &AuthedActor, prod: &Document, touch_bps: i64, detail: &str, path: &str) -> Result<(), AppErr> {
    let pid = gstr(prod, "_id");
    let (lines, hw, hp) = rack_lines_for(state, &actor.tenant_id, &pid, touch_bps).await;
    let (sw, sp) = stock_at(prod, touch_bps);
    let mut over = hw - sw;
    let mut over_pcs = if touch_bps > 0 { 0 } else { hp - sp };
    for (rid, lw, lp) in lines {
        if over <= 0 && over_pcs <= 0 { break; }
        let take = over.max(0).min(lw);
        let take_p = over_pcs.max(0).min(lp);
        if take == 0 && take_p == 0 { continue; }
        let _ = move_rack(state, actor, &rid, &pid, touch_bps, -take, -take_p, detail, path, Fill::Keep).await?;
        over -= take;
        over_pcs -= take_p;
    }
    Ok(())
}

async fn check_placed(state: &AppState, tid: &str, prod: &Document, touch_bps: i64, delta: i64, pcs: i64) -> Result<(), AppErr> {
    let pid = gstr(prod, "_id");
    let (_, hw, hp) = rack_lines_for(state, tid, &pid, touch_bps).await;
    let (sw, sp) = stock_at(prod, touch_bps);
    let free = sw - hw;
    let free_p = sp - hp;
    if (delta > 0 && delta > free) || (pcs > 0 && pcs > free_p) {
        return Err(AppErr::Biz(format!(
            "Only {} of {}{} is off the racks; add the rest as new stock",
            qty_label(free.max(0), free_p.max(0)),
            gstr(prod, "name"),
            touch_at(touch_bps)
        )));
    }
    Ok(())
}

async fn fill_rack_items(state: &AppState, tid: &str, metal: &str, imitation: bool, raw_items: &[Value], before_items: &[Document]) -> Result<Vec<Document>, AppErr> {
    if raw_items.len() > 200 {
        return Err(AppErr::Biz("One or more fields are too long".into()));
    }
    let pids: Vec<String> = raw_items
        .iter()
        .filter_map(|v| v.get("productId").and_then(Value::as_str).map(String::from))
        .collect();
    let prods = records_by_id_map(state, tid, "products", &pids).await;
    let mut merged: Vec<Document> = Vec::new();
    let now = bson_now_ms();
    for v in raw_items {
        let pid = v.get("productId").and_then(Value::as_str).unwrap_or("").trim();
        let touch = v.get("touchBps").and_then(Value::as_i64).unwrap_or(0);
        let wt = v.get("weightMg").and_then(Value::as_i64).unwrap_or(0);
        let pcs = v.get("pieces").and_then(Value::as_i64).unwrap_or(0);
        if !(0..=10_000).contains(&touch) || !(0..=MAX_WEIGHT).contains(&wt) || !(0..=1_000_000).contains(&pcs) || wt + pcs == 0 {
            return Err(AppErr::Biz("Each rack line needs a purity of 0.01–100% and a weight".into()));
        }
        if !valid_touch(imitation, touch) {
            return Err(AppErr::Biz(if imitation { format!("{metal} has no purity") } else { "Each rack line needs a purity of 0.01–100%".into() }));
        }
        let Some(p) = prods.get(pid) else {
            return Err(AppErr::Biz("A product on this rack is unavailable".into()));
        };
        if metal_from_bson(&gstr(p, "c")) != metal {
            return Err(AppErr::Biz(format!("Rack holds {metal}, not {}", metal_from_bson(&gstr(p, "c")))));
        }
        if let Some(ex) = merged.iter_mut().find(|x| gstr(x, "pro_id") == pid && gi64(x, "touch") == touch) {
            set_i(ex, "wt", gi64(ex, "wt") + wt);
            set_i(ex, "pcs", gi64(ex, "pcs") + pcs);
        } else {
            let mut it = doc! { "pro_id": pid, "touch": touch, "at": now, "u_at": now };
            set_i(&mut it, "wt", wt);
            set_i(&mut it, "pcs", pcs);
            merged.push(it);
        }
    }
    for it in &mut merged {
        let pid = gstr(it, "pro_id");
        let t = gi64(it, "touch");
        if let Some(b) = before_items.iter().find(|x| gstr(x, "pro_id") == pid && gi64(x, "touch") == t) {
            if gi64(it, "wt") <= gi64(b, "wt") && gi64(it, "pcs") <= gi64(b, "pcs") {
                if let Ok(dt) = b.get_datetime("at") { it.insert("at", *dt); }
            }
            if gi64(it, "wt") == gi64(b, "wt") && gi64(it, "pcs") == gi64(b, "pcs") {
                if let Ok(dt) = b.get_datetime("u_at") { it.insert("u_at", *dt); }
            }
        }
    }
    Ok(merged)
}

async fn post_rack_deltas(
    state: &AppState,
    actor: &AuthedActor,
    rack_name: &str,
    before: &[Document],
    after: &[Document],
    keep_stock: bool,
    path: &str,
) -> Result<(), AppErr> {
    let tid = &actor.tenant_id;
    let mut deltas: FxHashMap<(String, i64), (i64, i64)> = FxHashMap::default();
    for it in before {
        let e = deltas.entry((gstr(it, "pro_id"), gi64(it, "touch"))).or_default();
        e.0 -= gi64(it, "wt");
        e.1 -= gi64(it, "pcs");
    }
    for it in after {
        let e = deltas.entry((gstr(it, "pro_id"), gi64(it, "touch"))).or_default();
        e.0 += gi64(it, "wt");
        e.1 += gi64(it, "pcs");
    }
    for ((pid, touch), (dw, dp_raw)) in deltas {
        let dp = if touch > 0 { 0 } else { dp_raw };
        if dw == 0 && dp == 0 { continue; }
        // What a rack takes or gives beyond the stock there is changes the product's stock, which is the products' right.
        if !keep_stock && !crate::auth::can_write(&actor.role, "products") {
            return Err(AppErr::Forbidden("Your role may place stock on racks but not change it; keep the products' stock as it is".into()));
        }
        let Some(p) = get_live_doc(state, tid, "products", &pid).await? else {
            return Err(AppErr::Biz("A product on this rack is unavailable".into()));
        };
        if keep_stock {
            check_placed(state, tid, &p, touch, dw, dp).await?;
            continue;
        }
        let Some((bp, ap)) = move_stock(state, tid, &pid, touch, dw, dp).await? else {
            let (hw, hp) = stock_at(&p, touch);
            return Err(AppErr::Biz(format!(
                "{} holds {}{}, less than what comes off this rack ({}); correct the product's stock first",
                gstr(&p, "name"), qty_label(hw, hp), touch_at(touch), qty_label((-dw).max(0), (-dp).max(0))
            )));
        };
        let detail = format!("{}: {}{} · rack {rack_name} edited", gstr(&p, "code"), signed_qty(dw, dp), touch_at(touch));
        spawn_audit(state.db.as_ref(), actor, "adjusted stock", "products", &pid, &detail, "PATCH", path, Some(&bp), Some(&ap));
        state.redis.index_record_search(tid, "products", &pid, &ap);
    }
    Ok(())
}

// =========================================================================
// Expenses (/api/records/expenses)
// =========================================================================

pub async fn list_expenses(State(state): State<Arc<AppState>>, headers: HeaderMap, Query(q): Query<ListQuery>) -> Response {
    list_kind_impl(&state, &headers, "expenses", q).await
}

pub async fn create_expense(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let actor = match auth_kind(&state, &Method::POST, &headers, "expenses", true).await { Ok(a) => a, Err(r) => return r };
    let tid = &actor.tenant_id;
    let co = match load_company(&state.db, &state.auth, tid).await {
        Ok(c) => c,
        Err(e) => return AppErr::Internal(e).into_response("create_expense_company"),
    };
    let name = title_words(body.get("name").and_then(Value::as_str).unwrap_or(""));
    let cat = title_words(body.get("category").and_then(Value::as_str).unwrap_or(""));
    let amt = body.get("amountPaise").and_then(Value::as_i64).unwrap_or(0);
    let method = body.get("method").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let dir = body.get("direction").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let date_raw = body.get("date").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let date = if date_raw.is_empty() { ist_today() } else { date_raw };
    let notes = body.get("notes").and_then(Value::as_str).unwrap_or("").to_string();
    if name.chars().count() < 2 || name.len() > 160 { return fail_resp(422, "A name or description of at least 2 characters is required"); }
    if cat.len() > 80 || method.len() > 40 || notes.len() > 2000 { return fail_resp(422, "One or more fields are too long"); }
    if !(1..=MAX_MONEY).contains(&amt) { return fail_resp(422, "Amount must be greater than zero"); }
    if !dir.is_empty() && dir != "income" { return fail_resp(422, "Choose expense or income"); }
    if !valid_day(&date) { return fail_resp(422, "Dates must use YYYY-MM-DD"); }
    let metal = match check_metal_value(&co, body.get("metal").and_then(Value::as_str).unwrap_or("")) {
        Ok(m) => m,
        Err(e) => return e.into_response("create_expense_metal"),
    };
    let id = new_uuid();
    let code = code_of("EXP", &id);
    let now = bson_now_ms();
    let mut doc = doc! {
        "_id": &id, "tid": tid, "code": &code, "name": &name, "c": metal_to_bson(&metal),
        "amt": amt, "date": &date, "status": "recorded", "c_at": now, "u_at": now,
    };
    set_s(&mut doc, "cat", &cat);
    set_s(&mut doc, "method", &method);
    set_s(&mut doc, "notes", &notes);
    if dir == "income" { doc.insert("dir", "income"); }
    if let Err(e) = state.db.insert_doc(&state.db.main_db, "expenses", &id, &doc).await {
        return AppErr::from(e).into_response("create_expense");
    }
    state.redis.index_record_search(tid, "expenses", &id, &doc);
    state.redis.publish_changed(tid, "records", &tab_header(&headers), true);
    let lbl = kind_label("expenses", &dir);
    spawn_audit(&state.db, &actor, "created expenses", "expenses", &id, &code, "POST", "/api/records/expenses", None::<&Value>, Some(&record_to_json("expenses", &doc, &NameMaps::default())));
    ok_val(StatusCode::CREATED, &format!("{lbl} {code} saved"), record_to_json("expenses", &doc, &NameMaps::default()))
}

pub async fn update_expense(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>, Json(body): Json<Value>) -> Response {
    let actor = match auth_kind(&state, &Method::PATCH, &headers, "expenses", true).await { Ok(a) => a, Err(r) => return r };
    let tid = &actor.tenant_id;
    let name = title_words(body.get("name").and_then(Value::as_str).unwrap_or(""));
    let cat = title_words(body.get("category").and_then(Value::as_str).unwrap_or(""));
    let amt = body.get("amountPaise").and_then(Value::as_i64).unwrap_or(0);
    let method = body.get("method").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let dir = body.get("direction").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let date_in = body.get("date").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let notes = body.get("notes").and_then(Value::as_str).unwrap_or("").to_string();
    if name.chars().count() < 2 || name.len() > 160 { return fail_resp(422, "A name or description of at least 2 characters is required"); }
    if cat.len() > 80 || method.len() > 40 || notes.len() > 2000 { return fail_resp(422, "One or more fields are too long"); }
    if !(1..=MAX_MONEY).contains(&amt) { return fail_resp(422, "Amount must be greater than zero"); }
    if !dir.is_empty() && dir != "income" { return fail_resp(422, "Choose expense or income"); }
    if !date_in.is_empty() && !valid_day(&date_in) { return fail_resp(422, "Dates must use YYYY-MM-DD"); }

    let now = bson_now_ms();
    let res = state.db.update_doc_with(&state.db.main_db, "expenses", &id, |old| {
        if old.get_str("tid").ok() != Some(tid.as_str()) || !is_live(old) { return Ok(None); }
        let mut d = old.clone();
        d.insert("name", &name);
        set_s(&mut d, "cat", &cat);
        d.insert("amt", amt);
        set_s(&mut d, "method", &method);
        if !date_in.is_empty() { d.insert("date", &date_in); }
        set_s(&mut d, "notes", &notes);
        if dir == "income" { d.insert("dir", "income"); } else { d.remove("dir"); }
        d.insert("u_at", now);
        Ok(Some((d, ())))
    }).await;
    let Some((before, after, _)) = (match res { Ok(v) => v, Err(e) => return AppErr::Internal(e).into_response("update_expense") }) else {
        return fail_resp(404, "Record not found");
    };
    state.redis.index_record_search(tid, "expenses", &id, &after);
    state.redis.publish_changed(tid, "records", &tab_header(&headers), true);
    let code = gstr(&after, "code");
    let lbl = kind_label("expenses", &gstr(&after, "dir"));
    let nm = NameMaps::default();
    spawn_audit(&state.db, &actor, "updated expenses", "expenses", &id, &code, "PATCH", &format!("/api/records/expenses/{id}"), Some(&record_to_json("expenses", &before, &nm)), Some(&record_to_json("expenses", &after, &nm)));
    ok_val(StatusCode::OK, &format!("{lbl} {code} updated"), record_to_json("expenses", &after, &nm))
}

pub async fn delete_expense(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let actor = match auth_kind(&state, &Method::DELETE, &headers, "expenses", true).await { Ok(a) => a, Err(r) => return r };
    let tid = &actor.tenant_id;
    let now = bson_now_ms();
    let res = state.db.update_doc_with(&state.db.main_db, "expenses", &id, |old| {
        if old.get_str("tid").ok() != Some(tid.as_str()) || !is_live(old) { return Ok(None); }
        let mut d = old.clone();
        d.insert("is_delete", true);
        d.insert("d_at", now);
        d.insert("d_by", &actor.user_id);
        d.insert("u_at", now);
        Ok(Some((d, ())))
    }).await;
    let Some((before, after, _)) = (match res { Ok(v) => v, Err(e) => return AppErr::Internal(e).into_response("delete_expense") }) else {
        return fail_resp(404, "Record not found");
    };
    state.redis.index_record_search(tid, "expenses", &id, &after);
    state.redis.publish_changed(tid, "records", &tab_header(&headers), true);
    let code = gstr(&after, "code");
    let lbl = kind_label("expenses", &gstr(&after, "dir"));
    let nm = NameMaps::default();
    spawn_audit(&state.db, &actor, "deleted expenses", "expenses", &id, &format!("{code} · soft deleted"), "DELETE", &format!("/api/records/expenses/{id}"), Some(&record_to_json("expenses", &before, &nm)), Some(&record_to_json("expenses", &after, &nm)));
    ok_val(StatusCode::OK, &format!("{lbl} {code} deleted"), Value::Null)
}

// =========================================================================
// Metal Stocks (/api/records/commodities + /api/company/fine-decimals)
// =========================================================================

async fn book_metal(state: &AppState, tid: &str, metal_b: &str, date: &str) -> Result<i64, AppErr> {
    let mut c_lo = encode_str_key(metal_b);
    let mut c_hi = c_lo.clone();
    c_hi.extend_from_slice(&encode_str_key(date));
    let c_hi = successor(&c_hi);
    c_lo.push(0);
    let rows = state.db.query_idx_docs(&state.db.main_db, "commodities", "tid_1_c_1_date_1", encode_str_key(tid), Some(c_lo), c_hi, false, false, None).await?;
    let mut total = 0i64;
    for (d, _) in rows {
        if !gbool(&d, "is_delete") && gstr(&d, "date").as_str() <= date {
            total += signed_metal(&d);
        }
    }
    Ok(total)
}

pub async fn list_commodities(State(state): State<Arc<AppState>>, headers: HeaderMap, Query(q): Query<ListQuery>) -> Response {
    list_kind_impl(&state, &headers, "commodities", q).await
}

pub async fn create_commodity(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let actor = match auth_kind(&state, &Method::POST, &headers, "commodities", true).await { Ok(a) => a, Err(r) => return r };
    let tid = &actor.tenant_id;
    let co = match load_company(&state.db, &state.auth, tid).await {
        Ok(c) => c,
        Err(e) => return AppErr::Internal(e).into_response("create_commodity_company"),
    };
    let metal = match check_metal_value(&co, body.get("metal").and_then(Value::as_str).unwrap_or("")) {
        Ok(m) => m,
        Err(e) => return e.into_response("create_commodity_metal"),
    };
    let dir = body.get("direction").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let wt = body.get("weightMg").and_then(Value::as_i64).unwrap_or(0);
    let mut name = title_words(body.get("name").and_then(Value::as_str).unwrap_or(""));
    if dir == "check" { name = "Stock Check".into(); }
    let purity = body.get("purity").and_then(Value::as_str).unwrap_or("").to_string();
    let notes = body.get("notes").and_then(Value::as_str).unwrap_or("").to_string();
    let date_raw = body.get("date").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let date = if date_raw.is_empty() { ist_today() } else { date_raw };
    if name.chars().count() < 2 || name.len() > 160 { return fail_resp(422, "A name or description of at least 2 characters is required"); }
    if purity.len() > 20 || notes.len() > 2000 { return fail_resp(422, "One or more fields are too long"); }
    if !valid_day(&date) { return fail_resp(422, "Dates must use YYYY-MM-DD"); }
    if dir != "check" && (wt <= 0 || wt > MAX_WEIGHT || (dir != "in" && dir != "out")) {
        return fail_resp(422, "Choose add or remove, and a weight greater than zero");
    }
    if dir == "check" && !(0..=MAX_WEIGHT).contains(&wt) {
        return fail_resp(422, "Weights and opening balances are outside the supported range");
    }
    let metal_b = metal_to_bson(&metal);
    let book_mg = if dir == "check" {
        match book_metal(&state, tid, metal_b, &date).await { Ok(v) => v, Err(e) => return e.into_response("create_commodity_book") }
    } else {
        let delta = if dir == "in" { wt } else { -wt };
        match state.db.move_metal(tid, &metal, delta, &state.auth).await {
            Ok(Some(_)) => 0,
            Ok(None) => return fail_resp(422, &format!("Not enough {metal} in metal stock")),
            Err(e) => return AppErr::Internal(e).into_response("create_commodity_move"),
        }
    };
    let id = new_uuid();
    let code = code_of("COM", &id);
    let now = bson_now_ms();
    let mut doc = doc! {
        "_id": &id, "tid": tid, "code": &code, "name": &name, "c": metal_b,
        "dir": &dir, "wt": wt, "date": &date, "status": "active", "c_at": now, "u_at": now,
    };
    set_s(&mut doc, "purity", &purity);
    set_s(&mut doc, "notes", &notes);
    if dir == "check" { set_i(&mut doc, "book_wt", book_mg); }
    if let Err(e) = state.db.insert_doc(&state.db.main_db, "commodities", &id, &doc).await {
        if dir != "check" {
            let delta = if dir == "in" { -wt } else { wt };
            let _ = state.db.move_metal(tid, &metal, delta, &state.auth).await;
        }
        return AppErr::from(e).into_response("create_commodity");
    }
    state.redis.index_record_search(tid, "commodities", &id, &doc);
    state.redis.publish_changed(tid, "records", &tab_header(&headers), true);
    state.redis.publish_changed(tid, "company", "", false);
    let nm = NameMaps::default();
    spawn_audit(&state.db, &actor, "created commodities", "commodities", &id, &code, "POST", "/api/records/commodities", None::<&Value>, Some(&record_to_json("commodities", &doc, &nm)));
    ok_val(StatusCode::CREATED, &format!("Metal stock entry {code} saved"), record_to_json("commodities", &doc, &nm))
}

pub async fn update_commodity(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>, Json(body): Json<Value>) -> Response {
    let actor = match auth_kind(&state, &Method::PATCH, &headers, "commodities", true).await { Ok(a) => a, Err(r) => return r };
    let tid = &actor.tenant_id;
    let Some(cur) = (match get_live_doc(&state, tid, "commodities", &id).await {
        Ok(v) => v,
        Err(e) => return e.into_response("update_commodity"),
    }) else {
        return fail_resp(404, "Record not found");
    };
    // Its melting batch keeps the same fine in step: changing the entry alone would count it twice.
    if !gstr(&cur, "melt_id").is_empty() {
        return fail_resp(422, "This metal stock entry belongs to a melting batch; change the batch instead");
    }
    let name = title_words(body.get("name").and_then(Value::as_str).unwrap_or(""));
    let purity = body.get("purity").and_then(Value::as_str).unwrap_or("").to_string();
    let notes = body.get("notes").and_then(Value::as_str).unwrap_or("").to_string();
    let date_in = body.get("date").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let cur_dir = gstr(&cur, "dir");
    let wt_in = body.get("weightMg").and_then(Value::as_i64).unwrap_or(gi64(&cur, "wt"));
    let dir_in = body.get("direction").and_then(Value::as_str).unwrap_or(&cur_dir).trim().to_string();
    if name.chars().count() < 2 || name.len() > 160 { return fail_resp(422, "A name or description of at least 2 characters is required"); }
    if purity.len() > 20 || notes.len() > 2000 { return fail_resp(422, "One or more fields are too long"); }
    if !date_in.is_empty() && !valid_day(&date_in) { return fail_resp(422, "Dates must use YYYY-MM-DD"); }
    if !(0..=MAX_WEIGHT).contains(&wt_in) { return fail_resp(422, "Weights and opening balances are outside the supported range"); }

    let metal = metal_from_bson(&gstr(&cur, "c"));
    let metal_b = gstr(&cur, "c");
    let is_check = cur_dir == "check";
    let pay_id = gstr(&cur, "pay_id");
    let new_date = if date_in.is_empty() { gstr(&cur, "date") } else { date_in };
    let new_book = if is_check && new_date != gstr(&cur, "date") {
        match book_metal(&state, tid, &metal_b, &new_date).await { Ok(v) => Some(v), Err(e) => return e.into_response("update_commodity_book") }
    } else { None };
    let move_delta = if !is_check && pay_id.is_empty() && wt_in > 0 && (dir_in == "in" || dir_in == "out") {
        let next_s = if dir_in == "in" { wt_in } else { -wt_in };
        next_s - signed_metal(&cur)
    } else { 0 };
    if move_delta != 0 {
        match state.db.move_metal(tid, &metal, move_delta, &state.auth).await {
            Ok(Some(_)) => {}
            Ok(None) => return fail_resp(422, &format!("This change would put {metal} metal stock below zero")),
            Err(e) => return AppErr::Internal(e).into_response("update_commodity_move"),
        }
    }
    let now = bson_now_ms();
    let res = state.db.update_doc_with(&state.db.main_db, "commodities", &id, |old| {
        if old.get_str("tid").ok() != Some(tid.as_str()) || !is_live(old) { return Ok(None); }
        let mut d = old.clone();
        d.insert("name", &name);
        set_s(&mut d, "purity", &purity);
        set_s(&mut d, "notes", &notes);
        d.insert("date", &new_date);
        if is_check {
            set_i(&mut d, "wt", wt_in);
            if let Some(bm) = new_book { set_i(&mut d, "book_wt", bm); }
        } else if pay_id.is_empty() && wt_in > 0 && (dir_in == "in" || dir_in == "out") {
            d.insert("wt", wt_in);
            d.insert("dir", &dir_in);
        }
        d.insert("u_at", now);
        Ok(Some((d, ())))
    }).await;
    let Some((before, after, _)) = (match res {
        Ok(v) => v,
        Err(e) => {
            if move_delta != 0 { let _ = state.db.move_metal(tid, &metal, -move_delta, &state.auth).await; }
            return AppErr::Internal(e).into_response("update_commodity");
        }
    }) else {
        if move_delta != 0 { let _ = state.db.move_metal(tid, &metal, -move_delta, &state.auth).await; }
        return fail_resp(404, "Record not found");
    };
    state.redis.index_record_search(tid, "commodities", &id, &after);
    state.redis.publish_changed(tid, "records", &tab_header(&headers), true);
    if move_delta != 0 { state.redis.publish_changed(tid, "company", "", false); }
    let code = gstr(&after, "code");
    let nm = NameMaps::default();
    spawn_audit(&state.db, &actor, "updated commodities", "commodities", &id, &code, "PATCH", &format!("/api/records/commodities/{id}"), Some(&record_to_json("commodities", &before, &nm)), Some(&record_to_json("commodities", &after, &nm)));
    ok_val(StatusCode::OK, &format!("Metal stock entry {code} updated"), record_to_json("commodities", &after, &nm))
}

pub async fn delete_commodity(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let actor = match auth_kind(&state, &Method::DELETE, &headers, "commodities", true).await { Ok(a) => a, Err(r) => return r };
    let tid = &actor.tenant_id;
    let Some(cur) = (match get_live_doc(&state, tid, "commodities", &id).await {
        Ok(v) => v,
        Err(e) => return e.into_response("delete_commodity"),
    }) else {
        return fail_resp(404, "Record not found");
    };
    // Its melting batch keeps the same fine in step: changing the entry alone would count it twice.
    if !gstr(&cur, "melt_id").is_empty() {
        return fail_resp(422, "This metal stock entry belongs to a melting batch; change the batch instead");
    }
    if !gstr(&cur, "pay_id").is_empty() {
        return fail_resp(422, "This metal stock entry was made by a fine payment; delete or edit the payment instead");
    }
    let metal = metal_from_bson(&gstr(&cur, "c"));
    let rev_delta = -signed_metal(&cur);
    if rev_delta != 0 {
        match state.db.move_metal(tid, &metal, rev_delta, &state.auth).await {
            Ok(Some(_)) => {}
            Ok(None) => return fail_resp(422, &format!("Deleting this entry would put {metal} metal stock below zero")),
            Err(e) => return AppErr::Internal(e).into_response("delete_commodity_move"),
        }
    }
    let now = bson_now_ms();
    let res = state.db.update_doc_with(&state.db.main_db, "commodities", &id, |old| {
        if old.get_str("tid").ok() != Some(tid.as_str()) || !is_live(old) { return Ok(None); }
        let mut d = old.clone();
        d.insert("is_delete", true);
        d.insert("d_at", now);
        d.insert("d_by", &actor.user_id);
        d.insert("u_at", now);
        Ok(Some((d, ())))
    }).await;
    let Some((before, after, _)) = (match res {
        Ok(v) => v,
        Err(e) => {
            if rev_delta != 0 { let _ = state.db.move_metal(tid, &metal, -rev_delta, &state.auth).await; }
            return AppErr::Internal(e).into_response("delete_commodity");
        }
    }) else {
        if rev_delta != 0 { let _ = state.db.move_metal(tid, &metal, -rev_delta, &state.auth).await; }
        return fail_resp(404, "Record not found");
    };
    state.redis.index_record_search(tid, "commodities", &id, &after);
    state.redis.publish_changed(tid, "records", &tab_header(&headers), true);
    if rev_delta != 0 { state.redis.publish_changed(tid, "company", "", false); }
    let code = gstr(&after, "code");
    let nm = NameMaps::default();
    spawn_audit(&state.db, &actor, "deleted commodities", "commodities", &id, &format!("{code} · soft deleted"), "DELETE", &format!("/api/records/commodities/{id}"), Some(&record_to_json("commodities", &before, &nm)), Some(&record_to_json("commodities", &after, &nm)));
    ok_val(StatusCode::OK, &format!("Metal stock entry {code} deleted"), Value::Null)
}

/// rework_fine_for_metal rounds the fine of a metal's open bills, payments and balances to its decimals, all of it or
/// none: a bill and its party's balance never disagree, and what someone saves meanwhile is read again, not undone.
pub async fn rework_fine_for_metal(state: &AppState, actor: &AuthedActor, co: &Company, metal: &str) -> Result<usize, AppErr> {
    if co.is_imitation(metal) { return Ok(0); }
    let n = tx(|| rework_fine(state, actor, co, metal)).await;
    // The metal stock kept in memory may have been read while the change was not settled yet.
    state.auth.hot_companies.remove(&actor.tenant_id);
    n
}

async fn rework_fine(state: &AppState, actor: &AuthedActor, co: &Company, metal: &str) -> Result<usize, AppErr> {
    let tid = &actor.tenant_id;
    let step = co.fine_step(metal);
    let metal_b = metal_to_bson(metal);
    let detail = format!("{metal} fine to {} decimals (Settings)", co.decimals_for(metal));
    let mut moves: FxHashMap<String, (i64, i64)> = FxHashMap::default();
    let mut order: Vec<String> = Vec::new();
    let mut changed = 0usize;
    let mut add_mv = |party: String, paise: i64, fine: i64| {
        if party.is_empty() || (paise == 0 && fine == 0) { return; }
        if !moves.contains_key(&party) { order.push(party.clone()); }
        let e = moves.entry(party).or_default();
        e.0 += paise;
        e.1 += fine;
    };

    let now = bson_now_ms();
    for kind in ["invoices", "estimates", "orders"] {
        let rows = state.db.query_idx_docs(&state.db.main_db, kind, "live_1", encode_str_key(tid), None, None, false, false, None).await?;
        for (doc, _) in rows {
            // What the other business accepted on AES stays as it was accepted.
            if !is_live(&doc) || gstr(&doc, "c") != metal_b || doc.contains_key("aes_accept") { continue; }
            let id = gstr(&doc, "_id");
            let mut touched = false;
            let mut diff = 0i64;
            let mut next = doc.clone();
            if let Ok(arr) = next.get_array_mut("lines") {
                for el in arr.iter_mut() {
                    if let Some(ln) = el.as_document_mut() {
                        let exact = if gi64(ln, "net") == 0 {
                            gi64(ln, "fine")
                        } else {
                            let rt = gstr(ln, "rate_t");
                            if rt == "qty" || rt == "retail" { 0 } else { (gi64(ln, "net") * (gi64(ln, "touch") + gi64(ln, "wst")) + 5000) / 10_000 }
                        };
                        let f = round_fine(exact, step);
                        let old_f = gi64(ln, "fine");
                        if f != old_f {
                            diff += f - old_f;
                            set_i(ln, "fine", f);
                            touched = true;
                        }
                    }
                }
            }
            if !touched { continue; }
            next.insert("u_at", now);
            let _ = state.db.update_doc_with(&state.db.main_db, kind, &id, |_| Ok(Some((next.clone(), ())))).await?;
            changed += 1;
            if kind == "invoices" && gstr(&doc, "status") != "draft" && diff != 0 {
                add_mv(gstr(&doc, "cus_id"), 0, invoice_sign(type_of(&gstr(&doc, "type"))) * diff);
            }
        }
    }

    let pay_rows = state.db.query_idx_docs(&state.db.main_db, "payments", "live_1", encode_str_key(tid), None, None, false, false, None).await?;
    for (doc, _) in pay_rows {
        if !is_live(&doc) || gstr(&doc, "c") != metal_b || doc.contains_key("aes_accept") { continue; }
        let id = gstr(&doc, "_id");
        let sign = if gstr(&doc, "dir") == "paid" { -1 } else { 1 };
        let mut next = doc.clone();
        let (mut dfine, mut dcut_f, mut dcut_p) = (0i64, 0i64, 0i64);
        if let Ok(parts) = next.get_array_mut("parts") {
            for el in parts.iter_mut() {
                if let Some(p) = el.as_document_mut() {
                    let mode = gstr(p, "mode");
                    if mode != "fine" && mode != "cut" { continue; }
                    let old_f = gi64(p, "fine");
                    let exact = if gi64(p, "wt") != 0 && gi64(p, "touch") != 0 {
                        half_away(gi64(p, "wt") * gi64(p, "touch"), 10_000)
                    } else { old_f };
                    let f = round_fine(exact, step);
                    if f == 0 || f == old_f { continue; }
                    if mode == "cut" {
                        let amt = if gi64(p, "rate_kg") != 0 {
                            half_away(f * gi64(p, "rate_kg"), 1_000_000)
                        } else {
                            half_away(f * rate_milli_of(gi64(p, "rate"), gi64(p, "rate_m")), 10_000)
                        };
                        dcut_f += f - old_f;
                        dcut_p += amt - gi64(p, "amt");
                        set_i(p, "amt", amt);
                    } else {
                        dfine += f - old_f;
                    }
                    set_i(p, "fine", f);
                }
            }
        }
        if dfine == 0 && dcut_f == 0 && dcut_p == 0 { continue; }
        let old_tot_f = gi64(&doc, "fine");
        if dfine != 0 {
            let after_f = old_tot_f + dfine;
            if after_f == 0 || (after_f < 0) != (old_tot_f < 0) { continue; }
        }
        let new_f = old_tot_f + dfine;
        set_i(&mut next, "fine", new_f);
        set_i(&mut next, "cut_fine", gi64(&doc, "cut_fine") + dcut_f);
        set_i(&mut next, "cut_amt", gi64(&doc, "cut_amt") + dcut_p);
        if dfine != 0 {
            let c_lo = encode_str_key(&id);
            let c_hi = successor(&c_lo);
            // Every stock entry of the payment is read, not the first: one deleted by an earlier edit can come first,
            // and the live one would then be left with the old fine.
            if let Ok(entries) = state.db.query_idx_docs(&state.db.main_db, "commodities", "tid_1_pay_id_1", encode_str_key(tid), Some(c_lo), c_hi, false, false, None).await {
                if let Some((entry, _)) = entries.into_iter().find(|(e, _)| !gbool(e, "is_delete")) {
                    let mut n_ent = entry.clone();
                    n_ent.insert("wt", new_f.abs());
                    let delta = signed_metal(&n_ent) - signed_metal(&entry);
                    if state.db.move_metal(tid, metal, delta, &state.auth).await?.is_none() {
                        return Err(AppErr::Biz(format!("Rounding {}'s fine would put {metal} metal stock below zero", gstr(&doc, "code"))));
                    }
                    let eid = gstr(&entry, "_id");
                    let _ = state.db.update_doc_with(&state.db.main_db, "commodities", &eid, |_| Ok(Some((n_ent.clone(), ())))).await?;
                }
            }
        }
        next.insert("u_at", now);
        let _ = state.db.update_doc_with(&state.db.main_db, "payments", &id, |_| Ok(Some((next.clone(), ())))).await?;
        changed += 1;
        add_mv(gstr(&doc, "cus_id"), sign * dcut_p, -sign * (dfine + dcut_f));
    }

    let cust_rows = state.db.find_docs_by_tid(&state.db.main_db, "customers", tid).await?;
    for (c, _) in cust_rows {
        if gbool(&c, "is_delete") { continue; }
        let was = get_metal_i64(&c, "op_", metal);
        if was == 0 { continue; }
        let f = round_fine(was, step);
        if f != was {
            let cid = gstr(&c, "_id");
            let mut n = c.clone();
            add_metal_i64(&mut n, "op_", metal, f - was);
            let _ = state.db.update_doc_with(&state.db.main_db, "customers", &cid, |_| Ok(Some((n.clone(), ())))).await?;
            add_mv(cid, 0, f - was);
        }
    }

    for cid in order {
        let Some(&(paise, fine)) = moves.get(&cid) else { continue };
        if paise == 0 && fine == 0 { continue; }
        if get_live_doc(state, tid, "customers", &cid).await?.is_some() {
            let _ = post_balance(state, actor, &cid, &detail, metal, paise, fine, "/api/company/fine-decimals").await?;
            changed += 1;
        }
    }
    Ok(changed)
}

/// POST /api/company/fine-decimals
pub async fn round_open_fine(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await { Ok(a) => a, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "fine-decimals", 10, 60, &state.redis).await { return r; }
    if let Err(r) = enforce_plan(&actor, "", &state.db, &state.redis, &state.auth).await { return r; }
    if let Err(r) = require_write(&actor, "team") { return r; }
    let metal = body.get("metal").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let co = match load_company_fresh(&state.db, &state.auth, &actor.tenant_id).await {
        Ok(c) => c,
        Err(e) => return AppErr::Internal(e).into_response("round_open_fine"),
    };
    if !co.known_metal(&metal) || co.is_imitation(&metal) {
        return fail_resp(422, "Choose a metal with fine from Settings → Metal and weights");
    }
    let n = match rework_fine_for_metal(&state, &actor, &co, &metal).await {
        Ok(v) => v,
        Err(e) => return e.into_response("round_open_fine"),
    };
    if n == 0 {
        return ok_val(StatusCode::OK, &format!("Open bills and payments of {metal} already keep fine to its decimals"), json!({ "changed": 0 }));
    }
    state.redis.publish_changed(&actor.tenant_id, "records", "", true);
    ok_val(StatusCode::OK, &format!("{n} open bills, payments and balances of {metal} now keep fine to its decimals"), json!({ "changed": n }))
}

// =========================================================================
// Racks (/api/records/racks)
// =========================================================================

pub async fn list_racks(State(state): State<Arc<AppState>>, headers: HeaderMap, Query(q): Query<ListQuery>) -> Response {
    list_kind_impl(&state, &headers, "racks", q).await
}

/// lean_racks: GET /api/records/racks/lean lists this company's racks WITHOUT their per-placement stock lines (rackItems),
/// so a bill form can offer the rack picker, the "store on a rack" choice and the box options without downloading every
/// rack's whole stock. The form fills in a picked product's placements on demand from the product's related bundle. Racks
/// are bounded by a shop's physical storage, so the whole (names-only) list is light. Read access to racks.
pub async fn lean_racks(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let actor = match auth_kind(&state, &Method::GET, &headers, "racks", false).await { Ok(a) => a, Err(r) => return r };
    let tid = &actor.tenant_id;
    let all = match super::pages::list(&state, tid, "racks").await {
        Ok(v) => v,
        Err(e) => return AppErr::Internal(e).into_response("lean_racks"),
    };
    let names = load_name_maps(&state, tid, &all).await;
    let data: Vec<Value> = all
        .iter()
        .map(|d| {
            let mut v = record_to_json("racks", d, &names);
            // Drop the stock lines; the form reads a product's placements from its related bundle instead.
            if let Some(o) = v.as_object_mut() {
                o.remove("rackItems");
            }
            v
        })
        .collect();
    (StatusCode::OK, Json(json!({ "message": format!("{} racks", data.len()), "data": data }))).into_response()
}

pub async fn create_rack(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let actor = match auth_kind(&state, &Method::POST, &headers, "racks", true).await { Ok(a) => a, Err(r) => return r };
    let tid = &actor.tenant_id;
    let co = match load_company(&state.db, &state.auth, tid).await {
        Ok(c) => c,
        Err(e) => return AppErr::Internal(e).into_response("create_rack_co"),
    };
    let name = title_words(body.get("name").and_then(Value::as_str).unwrap_or(""));
    let metal = match check_metal_value(&co, body.get("metal").and_then(Value::as_str).unwrap_or("")) {
        Ok(m) => m,
        Err(e) => return e.into_response("create_rack_metal"),
    };
    let imitation = co.is_imitation(&metal);
    let grp = group_path(body.get("group").and_then(Value::as_str).unwrap_or(""));
    let notes = body.get("notes").and_then(Value::as_str).unwrap_or("").to_string();
    let min_wt = body.get("minStockMg").and_then(Value::as_i64).unwrap_or(0);
    let r_qty = body.get("rackQty").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let is_box = body.get("box").and_then(Value::as_bool).unwrap_or(false);
    let box_wt = body.get("boxWeightMg").and_then(Value::as_i64).unwrap_or(0);
    let keep_stock = body.get("keepStock").and_then(Value::as_bool).unwrap_or(false);
    // A temporary rack holds overflow stock that refills the others; a box is sold whole, so it cannot be one.
    let temp = body.get("temp").and_then(Value::as_bool).unwrap_or(false) && !is_box;
    if name.chars().count() < 2 || name.len() > 160 || grp.len() > 240 || notes.len() > 2000 {
        return fail_resp(422, "A name or description of at least 2 characters is required");
    }
    if ["code", "qrCode"].iter().any(|k| body.get(*k).and_then(Value::as_str).is_some_and(|s| s.len() > 160)) {
        return fail_resp(422, "A rack's code is too long; shorten it");
    }
    if !(0..=MAX_WEIGHT).contains(&min_wt) || !(0..=MAX_WEIGHT).contains(&box_wt) {
        return fail_resp(422, "Weights and opening balances are outside the supported range");
    }
    if !matches!(r_qty.as_str(), "" | "weight" | "piece" | "both") {
        return fail_resp(422, "Choose weight, pieces or both");
    }
    let raw_items = body.get("rackItems").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
    let items = match fill_rack_items(&state, tid, &metal, imitation, raw_items, &[]).await {
        Ok(v) => v,
        Err(e) => return e.into_response("create_rack_items"),
    };
    let id = new_uuid();
    let code = body.get("code").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(String::from).unwrap_or_else(|| code_of("RAC", &id));
    let qr = body.get("qrCode").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(String::from).unwrap_or_else(|| code.clone());
    let now = bson_now_ms();
    let mut doc = doc! {
        "_id": &id, "tid": tid, "code": &code, "qr": &qr, "name": &name, "c": metal_to_bson(&metal),
        "status": "active", "c_at": now, "u_at": now,
    };
    set_s(&mut doc, "grp", &grp);
    set_s(&mut doc, "notes", &notes);
    set_i(&mut doc, "min_wt", min_wt);
    set_s(&mut doc, "r_qty", &r_qty);
    set_b(&mut doc, "box", is_box);
    set_i(&mut doc, "box_wt", box_wt);
    set_b(&mut doc, "tmp", temp);
    if !items.is_empty() { doc.insert("r_items", items.iter().cloned().map(Bson::Document).collect::<Vec<_>>()); }
    rack_total(&mut doc);
    reset_fills(&mut doc);
    // The stock it takes and the rack itself land together.
    let saved = tx(|| async {
        post_rack_deltas(&state, &actor, &name, &[], &items, keep_stock, "/api/records/racks").await?;
        state.db.insert_doc(&state.db.main_db, "racks", &id, &doc).await?;
        Ok(())
    });
    if let Err(e) = saved.await {
        return e.into_response("create_rack");
    }
    state.redis.index_record_search(tid, "racks", &id, &doc);
    state.redis.publish_changed(tid, "records", &tab_header(&headers), true);
    let names = load_name_maps(&state, tid, std::slice::from_ref(&doc)).await;
    spawn_audit(&state.db, &actor, "created racks", "racks", &id, &code, "POST", "/api/records/racks", None::<&Value>, Some(&record_to_json("racks", &doc, &names)));
    ok_val(StatusCode::CREATED, &format!("Rack {code} saved"), record_to_json("racks", &doc, &names))
}

pub async fn update_rack(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>, Json(body): Json<Value>) -> Response {
    let actor = match auth_kind(&state, &Method::PATCH, &headers, "racks", true).await { Ok(a) => a, Err(r) => return r };
    let tid = &actor.tenant_id;
    let Some(before) = (match get_live_doc(&state, tid, "racks", &id).await {
        Ok(v) => v,
        Err(e) => return e.into_response("update_rack"),
    }) else {
        return fail_resp(404, "Record not found");
    };
    let in_rev = body.get("rev").and_then(Value::as_str).unwrap_or("");
    if !in_rev.is_empty() && in_rev != rev_of(&id, gdt_ms(&before, "u_at")) {
        return fail_resp(422, "This rack changed while you were editing it; open it again");
    }
    let co = match load_company(&state.db, &state.auth, tid).await {
        Ok(c) => c,
        Err(e) => return AppErr::Internal(e).into_response("update_rack_co"),
    };
    let metal = metal_from_bson(&gstr(&before, "c"));
    let imitation = co.is_imitation(&metal);
    let name = title_words(body.get("name").and_then(Value::as_str).unwrap_or(""));
    let grp = group_path(body.get("group").and_then(Value::as_str).unwrap_or(""));
    let notes = body.get("notes").and_then(Value::as_str).unwrap_or("").to_string();
    let min_wt = body.get("minStockMg").and_then(Value::as_i64).unwrap_or(0);
    let r_qty = body.get("rackQty").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let is_box = body.get("box").and_then(Value::as_bool).unwrap_or(false);
    let box_wt = body.get("boxWeightMg").and_then(Value::as_i64).unwrap_or(0);
    let keep_stock = body.get("keepStock").and_then(Value::as_bool).unwrap_or(false);
    let temp = body.get("temp").and_then(Value::as_bool).unwrap_or(false) && !is_box;
    let qr = body.get("qrCode").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(String::from).unwrap_or_else(|| gstr(&before, "code"));
    if name.chars().count() < 2 || name.len() > 160 || grp.len() > 240 || notes.len() > 2000 {
        return fail_resp(422, "A name or description of at least 2 characters is required");
    }
    if qr.len() > 160 {
        return fail_resp(422, "A rack's code is too long; shorten it");
    }
    if !(0..=MAX_WEIGHT).contains(&min_wt) || !(0..=MAX_WEIGHT).contains(&box_wt) {
        return fail_resp(422, "Weights and opening balances are outside the supported range");
    }
    if !matches!(r_qty.as_str(), "" | "weight" | "piece" | "both") {
        return fail_resp(422, "Choose weight, pieces or both");
    }
    let before_items: Vec<Document> = before.get_array("r_items").ok().map(|a| a.iter().filter_map(Bson::as_document).cloned().collect()).unwrap_or_default();
    let raw_items = body.get("rackItems").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
    let next_items = match fill_rack_items(&state, tid, &metal, imitation, raw_items, &before_items).await {
        Ok(v) => v,
        Err(e) => return e.into_response("update_rack_items"),
    };
    let now = bson_now_ms();
    let path = format!("/api/records/racks/{id}");
    let rev = gdt_ms(&before, "u_at");
    // The stock is worked out from the rack as it was read, so a rack changed since then is not overwritten: both land
    // together or neither does.
    let res = tx(|| async {
      post_rack_deltas(&state, &actor, &name, &before_items, &next_items, keep_stock, &path).await?;
      let done = state.db.update_doc_with(&state.db.main_db, "racks", &id, |old| {
        if old.get_str("tid").ok() != Some(tid.as_str()) || !is_live(old) || gdt_ms(old, "u_at") != rev { return Ok(None); }
        let mut d = old.clone();
        d.insert("name", &name);
        d.insert("qr", &qr);
        set_s(&mut d, "grp", &grp);
        set_s(&mut d, "notes", &notes);
        set_i(&mut d, "min_wt", min_wt);
        set_s(&mut d, "r_qty", &r_qty);
        set_b(&mut d, "box", is_box);
        set_i(&mut d, "box_wt", box_wt);
        set_b(&mut d, "tmp", temp);
        let edited = next_items != before_items;
        if next_items.is_empty() { d.remove("r_items"); } else { d.insert("r_items", next_items.iter().cloned().map(Bson::Document).collect::<Vec<_>>()); }
        rack_total(&mut d);
        // Lines edited by hand set the refill marks to what the rack now holds; a rack made temporary drops them.
        if edited || temp { reset_fills(&mut d); }
        d.insert("u_at", now);
        Ok(Some((d, ())))
      }).await?;
      done.map(|(_, after, _)| after).ok_or_else(|| AppErr::Conflict("This rack changed while you were editing it; open it again".into()))
    }).await;
    let after = match res { Ok(v) => v, Err(e) => return e.into_response("update_rack") };
    state.redis.index_record_search(tid, "racks", &id, &after);
    state.redis.publish_changed(tid, "records", &tab_header(&headers), true);
    let names = load_name_maps(&state, tid, &[before.clone(), after.clone()]).await;
    let code = gstr(&after, "code");
    spawn_audit(&state.db, &actor, "updated racks", "racks", &id, &code, "PATCH", &format!("/api/records/racks/{id}"), Some(&record_to_json("racks", &before, &names)), Some(&record_to_json("racks", &after, &names)));
    ok_val(StatusCode::OK, &format!("Rack {code} updated"), record_to_json("racks", &after, &names))
}

pub async fn bulk_update_racks(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let actor = match auth_kind(&state, &Method::PATCH, &headers, "racks", true).await { Ok(a) => a, Err(r) => return r };
    let tid = &actor.tenant_id;
    let mut ids: Vec<String> = body
        .get("ids")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
        .unwrap_or_default();
    ids.sort();
    ids.dedup();
    if ids.is_empty() || ids.len() > 1000 {
        return fail_resp(422, "Choose between 1 and 1,000 racks");
    }
    let grp = body.get("group").and_then(Value::as_str).map(group_path);
    if grp.as_ref().is_some_and(|g| g.len() > 240) {
        return fail_resp(422, "One or more fields are too long");
    }
    let now = bson_now_ms();
    let mut saved = Vec::with_capacity(ids.len());
    for id in &ids {
        let Some((before, after, _)) = (match state.db.update_doc_with(&state.db.main_db, "racks", id, |old| {
            if old.get_str("tid").ok() != Some(tid.as_str()) || !is_live(old) { return Ok(None); }
            let mut d = old.clone();
            if let Some(ref g) = grp { set_s(&mut d, "grp", g); }
            d.insert("u_at", now);
            Ok(Some((d, ())))
        }).await { Ok(v) => v, Err(e) => return AppErr::Internal(e).into_response("bulk_update_racks") }) else {
            return fail_resp(422, "A selected rack is unavailable; reload and try again");
        };
        state.redis.index_record_search(tid, "racks", id, &after);
        let code = gstr(&after, "code");
        spawn_audit(&state.db, &actor, "updated racks", "racks", id, &code, "PATCH", "/api/records/racks", Some(&before), Some(&after));
        saved.push(after);
    }
    state.redis.publish_changed(tid, "records", &tab_header(&headers), true);
    let names = load_name_maps(&state, tid, &saved).await;
    let out: Vec<Value> = saved.iter().map(|d| record_to_json("racks", d, &names)).collect();
    let msg = if saved.len() == 1 { "1 rack updated".into() } else { format!("{} racks updated", saved.len()) };
    ok_val(StatusCode::OK, &msg, out)
}

pub async fn delete_rack(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let actor = match auth_kind(&state, &Method::DELETE, &headers, "racks", true).await { Ok(a) => a, Err(r) => return r };
    let tid = &actor.tenant_id;
    let now = bson_now_ms();
    let res = state.db.update_doc_with(&state.db.main_db, "racks", &id, |old| {
        if old.get_str("tid").ok() != Some(tid.as_str()) || !is_live(old) { return Ok(None); }
        let mut d = old.clone();
        d.insert("is_delete", true);
        d.insert("d_at", now);
        d.insert("d_by", &actor.user_id);
        d.insert("u_at", now);
        Ok(Some((d, ())))
    }).await;
    let Some((before, after, _)) = (match res { Ok(v) => v, Err(e) => return AppErr::Internal(e).into_response("delete_rack") }) else {
        return fail_resp(404, "Record not found");
    };
    state.redis.index_record_search(tid, "racks", &id, &after);
    state.redis.publish_changed(tid, "records", &tab_header(&headers), true);
    let code = gstr(&after, "code");
    spawn_audit(&state.db, &actor, "deleted racks", "racks", &id, &format!("{code} · soft deleted"), "DELETE", &format!("/api/records/racks/{id}"), Some(&before), Some(&after));
    ok_val(StatusCode::OK, &format!("Rack {code} deleted"), Value::Null)
}

/// POST /api/records/racks/{id}/stock
pub async fn rack_stock(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>, Json(body): Json<Value>) -> Response {
    let actor = match auth_kind(&state, &Method::POST, &headers, "racks", true).await { Ok(a) => a, Err(r) => return r };
    if let Err(r) = require_write(&actor, "products") { return r; }
    let tid = &actor.tenant_id;
    let pid = body.get("productId").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let touch = body.get("touchBps").and_then(Value::as_i64).unwrap_or(0);
    let mut wt = body.get("weightMg").and_then(Value::as_i64).unwrap_or(0);
    let mut pcs = body.get("pieces").and_then(Value::as_i64).unwrap_or(0);
    let keep_stock = body.get("keepStock").and_then(Value::as_bool).unwrap_or(false);
    let remove = body.get("remove").and_then(Value::as_bool).unwrap_or(false);
    if pid.is_empty() || !(0..=10_000).contains(&touch) || !(0..=MAX_WEIGHT).contains(&wt) || !(0..=1_000_000).contains(&pcs) || wt + pcs == 0 {
        return fail_resp(400, "Scan a product, then enter a purity of 0.01–100% and a weight");
    }
    let Some(rack) = (match get_live_doc(&state, tid, "racks", &id).await { Ok(v) => v, Err(e) => return e.into_response("rack_stock") }) else {
        return fail_resp(404, "Record not found");
    };
    let Some(prod) = (match get_live_doc(&state, tid, "products", &pid).await { Ok(v) => v, Err(e) => return e.into_response("rack_stock") }) else {
        return fail_resp(422, "The scanned product is unavailable");
    };
    let co = match load_company(&state.db, &state.auth, tid).await {
        Ok(c) => c,
        Err(e) => return AppErr::Internal(e).into_response("rack_stock_co"),
    };
    let metal = metal_from_bson(&gstr(&rack, "c"));
    let imitation = co.is_imitation(&metal);
    let own = metal_from_bson(&gstr(&prod, "c"));
    if own != metal && !remove {
        return fail_resp(422, &format!("Rack {} holds {metal}, not {own}", gstr(&rack, "name")));
    }
    if !valid_touch(imitation, touch) {
        return fail_resp(422, &if imitation { format!("{metal} has no purity") } else { "Each line needs a purity of 0.01–100%".into() });
    }
    let (use_wt, use_pcs) = rack_holds(&rack, imitation);
    if !use_wt { wt = 0; }
    if !use_pcs { pcs = 0; }
    if wt + pcs < 1 || (use_wt && !use_pcs && wt < 1) || (use_pcs && !use_wt && pcs < 1) {
        return fail_resp(422, &format!("Rack {} counts {}; enter that", gstr(&rack, "name"), rack_qty_words(use_wt, use_pcs)));
    }
    let stock_pcs = if imitation { pcs } else { 0 };
    let sign = if remove { -1 } else { 1 };
    let detail = if remove {
        format!("{}: -{}{} · removed from rack {}", gstr(&prod, "code"), qty_label(wt, pcs), touch_at(touch), gstr(&rack, "name"))
    } else {
        format!("{}: +{}{} · placed on rack {}", gstr(&prod, "code"), qty_label(wt, pcs), touch_at(touch), gstr(&rack, "name"))
    };
    let path = format!("/api/records/racks/{id}/stock");
    if keep_stock {
        if !remove {
            if let Err(e) = check_placed(&state, tid, &prod, touch, wt, stock_pcs).await {
                return e.into_response("rack_stock_check");
            }
        }
    } else if wt > 0 || stock_pcs > 0 {
        match move_stock(&state, tid, &pid, touch, sign * wt, sign * stock_pcs).await {
            Ok(Some((bp, ap))) => {
                state.redis.index_record_search(tid, "products", &pid, &ap);
                spawn_audit(&state.db, &actor, "adjusted stock", "products", &pid, &detail, "POST", &path, Some(&bp), Some(&ap));
            }
            Ok(None) => {
                let (hw, hp) = stock_at(&prod, touch);
                return fail_resp(422, &format!(
                    "Cannot remove {} of {}{} from {} and product stock: {} only holds {} in stock{}",
                    qty_label(wt, stock_pcs), gstr(&prod, "name"), touch_at(touch), gstr(&rack, "name"),
                    gstr(&prod, "name"), qty_label(hw, hp), touch_at(touch)
                ));
            }
            Err(e) => return e.into_response("rack_stock_move"),
        }
    }
    let updated = match move_rack(&state, &actor, &id, &pid, touch, sign * wt, sign * pcs, &detail, &path, if remove { Fill::Lower } else { Fill::Raise }).await {
        Ok(r) => r,
        Err(e) => {
            if !keep_stock && (wt > 0 || stock_pcs > 0) {
                let _ = move_stock(&state, tid, &pid, touch, -sign * wt, -sign * stock_pcs).await;
            }
            return e.into_response("rack_stock");
        }
    };
    state.redis.publish_changed(tid, "records", &tab_header(&headers), true);
    let names = load_name_maps(&state, tid, std::slice::from_ref(&updated)).await;
    let pname = gstr(&prod, "name");
    let rname = gstr(&updated, "name");
    let msg = if remove {
        if keep_stock || (wt == 0 && touch > 0) { format!("Removed {} of {pname} from rack {rname}", qty_label(wt, pcs)) }
        else { format!("Removed {} of {pname} from rack {rname} and from stock", qty_label(wt, pcs)) }
    } else if keep_stock || (wt == 0 && touch > 0) {
        format!("Placed {} of {pname} on rack {rname}", qty_label(wt, pcs))
    } else {
        format!("Added {} of {pname} to rack {rname} and to stock", qty_label(wt, pcs))
    };
    ok_val(StatusCode::OK, &msg, record_to_json("racks", &updated, &names))
}

/// Moves product weight at one touch from one rack to another; product stock stays as it is. The rack it leaves
/// lowers its refill mark (moved by hand), the rack it reaches raises it. Returns both racks after the move.
#[allow(clippy::too_many_arguments)]
async fn shift_between(
    state: &AppState,
    actor: &AuthedActor,
    from_id: &str,
    to_id: &str,
    pid: &str,
    touch: i64,
    wt: i64,
    pcs: i64,
    path: &str,
    word: &str,
) -> Result<(Document, Document), Response> {
    let tid = &actor.tenant_id;
    let (Some(from_r), Some(to_r)) = (
        get_live_doc(state, tid, "racks", from_id).await.ok().flatten(),
        get_live_doc(state, tid, "racks", to_id).await.ok().flatten(),
    ) else {
        return Err(fail_resp(422, "The rack to shift to is unavailable"));
    };
    let fm = metal_from_bson(&gstr(&from_r, "c"));
    let tm = metal_from_bson(&gstr(&to_r, "c"));
    if fm != tm {
        return Err(fail_resp(422, &format!("Rack {} holds {tm}, not {fm}", gstr(&to_r, "name"))));
    }
    let co = load_company(&state.db, &state.auth, tid).await.map_err(|e| AppErr::Internal(e).into_response("shift_rack_co"))?;
    let (use_wt, use_pcs) = rack_holds(&to_r, co.is_imitation(&tm));
    if (wt > 0 && !use_wt) || (pcs > 0 && !use_pcs) {
        return Err(fail_resp(422, &format!("Rack {} counts {} only", gstr(&to_r, "name"), rack_qty_words(use_wt, use_pcs))));
    }
    let detail = format!("{word} {}{} from rack {} to rack {}", qty_label(wt, pcs), touch_at(touch), gstr(&from_r, "name"), gstr(&to_r, "name"));
    let after_from = move_rack(state, actor, from_id, pid, touch, -wt, -pcs, &detail, path, Fill::Lower).await.map_err(|e| e.into_response("shift_rack_from"))?;
    match move_rack(state, actor, to_id, pid, touch, wt, pcs, &detail, path, Fill::Raise).await {
        Ok(after_to) => Ok((after_from, after_to)),
        Err(e) => {
            let _ = move_rack(state, actor, from_id, pid, touch, wt, pcs, "shift rollback", path, Fill::Raise).await;
            Err(e.into_response("shift_rack_to"))
        }
    }
}

/// POST /api/records/racks/{id}/shift
pub async fn shift_rack(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>, Json(body): Json<Value>) -> Response {
    let actor = match auth_kind(&state, &Method::POST, &headers, "racks", true).await { Ok(a) => a, Err(r) => return r };
    let tid = &actor.tenant_id;
    let to_id = body.get("toRackId").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let pid = body.get("productId").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let touch = body.get("touchBps").and_then(Value::as_i64).unwrap_or(0);
    let wt = body.get("weightMg").and_then(Value::as_i64).unwrap_or(0);
    let pcs = body.get("pieces").and_then(Value::as_i64).unwrap_or(0);
    if to_id.is_empty() || to_id == id || pid.is_empty() || !(0..=MAX_WEIGHT).contains(&wt) || !(0..=1_000_000).contains(&pcs) || wt + pcs == 0 {
        return fail_resp(400, "Choose a product line, a weight above zero and another rack");
    }
    let path = format!("/api/records/racks/{id}/shift");
    let (after_from, after_to) = match shift_between(&state, &actor, &id, &to_id, &pid, touch, wt, pcs, &path, "Shifted").await {
        Ok(v) => v,
        Err(r) => return r,
    };
    state.redis.publish_changed(tid, "records", &tab_header(&headers), true);
    let names = load_name_maps(&state, tid, std::slice::from_ref(&after_from)).await;
    ok_val(StatusCode::OK, &format!("Shifted {} to rack {}", qty_label(wt, pcs), gstr(&after_to, "name")), record_to_json("racks", &after_from, &names))
}

#[derive(Deserialize)]
pub struct RefillQuery {
    pub metal: Option<String>,
}

/// low_limit is the weight a rack counts as low at: its own, else the company's default. None for a rack that never is
/// low: a box, one that counts pieces alone, or one with no low weight at all.
fn low_limit(rack: &Document, default_mg: i64) -> Option<i64> {
    let own = gi64(rack, "min_wt");
    let limit = if own > 0 { own } else { default_mg };
    (limit > 0 && !gbool(rack, "box") && gstr(rack, "r_qty") != "piece").then_some(limit)
}

/// TempLine is what one temporary rack holds of a product at one touch.
struct TempLine<'a> {
    rack: &'a Document,
    touch: i64,
    wt: i64,
    pcs: i64,
}

impl TempLine<'_> {
    fn json(&self) -> Value {
        json!({ "rackId": gstr(self.rack, "_id"), "rackName": gstr(self.rack, "name"), "rackCode": gstr(self.rack, "code"), "touchBps": self.touch, "weightMg": self.wt, "pieces": self.pcs })
    }
}

/// temp_lines is every line the temporary racks hold, whatever its touch, by metal (as stored) and product. It is made once for
/// a request: each of many racks has many lines to look for in it.
fn temp_lines<'a>(racks: &[&'a Document]) -> FxHashMap<&'a str, FxHashMap<&'a str, Vec<TempLine<'a>>>> {
    let mut out: FxHashMap<&str, FxHashMap<&str, Vec<TempLine>>> = FxHashMap::default();
    for rack in racks.iter().copied().filter(|t| gbool(t, "tmp")) {
        let metal = rack.get_str("c").unwrap_or_default();
        for it in rack.get_array("r_items").ok().into_iter().flatten().filter_map(Bson::as_document) {
            let (touch, wt, pcs) = (gi64(it, "touch"), gi64(it, "wt"), gi64(it, "pcs"));
            if wt > 0 || pcs > 0 {
                out.entry(metal).or_default().entry(it.get_str("pro_id").unwrap_or_default()).or_default().push(TempLine { rack, touch, wt, pcs });
            }
        }
    }
    out
}

/// short_lines are a rack's product lines that hold less than their refill mark (sold on a bill or trimmed since the
/// rack was last full), as (product, touch, mark, now), each a weight and pieces. What the rack holds is read once for all
/// its marks: both can be hundreds of lines, on each of hundreds of racks.
fn short_lines(rack: &Document) -> Vec<(String, i64, (i64, i64), (i64, i64))> {
    let mut out = Vec::new();
    let mut held: FxHashMap<(&str, i64), (i64, i64)> = FxHashMap::default();
    for it in rack.get_array("r_items").ok().into_iter().flatten().filter_map(Bson::as_document) {
        held.entry((it.get_str("pro_id").unwrap_or_default(), gi64(it, "touch"))).or_insert_with(|| (gi64(it, "wt"), gi64(it, "pcs")));
    }
    for f in rack.get_array("fill").ok().into_iter().flatten().filter_map(Bson::as_document) {
        let (pid, touch, mark) = (gstr(f, "pro_id"), gi64(f, "touch"), (gi64(f, "wt"), gi64(f, "pcs")));
        let now = held.get(&(pid.as_str(), touch)).copied().unwrap_or((0, 0));
        if mark.0 > now.0 || mark.1 > now.1 {
            out.push((pid, touch, mark, now));
        }
    }
    out
}

/// refills_of is what temporary racks can refill now, among the racks of one metal: the racks whose whole stock is at or under
/// their low weight, one row for each product line sold down since the rack was last full. Each names the temporary rack
/// with the same product at the same touch, else at the nearest touch within the company's nearest-touch range (default
/// ±3%); with none that near, the product decides and any touch of it will do (near: false). It says how much to move
/// (the shortfall, or what the temporary rack has if less) and how many more temporary lines hold the product (more). A
/// rack that is not low is left out: its own page offers its refills (GET /api/records/racks/{id}/refill).
pub(super) fn refills_of(racks: &[&Document], range_bps: i64, low_mg: i64) -> Vec<Value> {
    // Only the temporary racks can give anything: looking through every rack for each short line took a shop of many racks long.
    let all = temp_lines(racks);
    // The fullest line at the touch nearest to the short one's, for each short line of each low rack.
    let mut found = Vec::new();
    if all.is_empty() {
        return Vec::new();
    }
    for r in racks.iter().filter(|r| !gbool(r, "tmp") && low_limit(r, low_mg).is_some_and(|limit| gi64(r, "wt") <= limit)) {
        let Some(held) = all.get(r.get_str("c").unwrap_or_default()) else { continue };
        for (pid, touch, mark, now) in short_lines(r) {
            let Some(temps) = held.get(pid.as_str()) else { continue };
            let Some(best) = temps.iter().min_by_key(|l| ((l.touch - touch).abs(), std::cmp::Reverse((l.wt, l.pcs)))) else { continue };
            found.push((r, pid, touch, mark, now, best, temps.len() - 1));
        }
    }
    // The shortest come first, and no more than somebody works through.
    found.sort_by_key(|x| std::cmp::Reverse((x.3 .0 - x.4 .0).max(0)));
    found.truncate(MAX_REFILLS);
    let row = |(r, pid, touch, mark, now, best, more): (&&Document, String, i64, (i64, i64), (i64, i64), &TempLine, usize)| {
        let (short_w, short_p) = ((mark.0 - now.0).max(0), (mark.1 - now.1).max(0));
        json!({
            "rackId": gstr(r, "_id"), "rackName": gstr(r, "name"), "rackCode": gstr(r, "code"), "rackQty": gstr(r, "r_qty"),
            "productId": pid, "touchBps": touch,
            "markWeightMg": mark.0, "markPieces": mark.1, "nowWeightMg": now.0, "nowPieces": now.1,
            "shortWeightMg": short_w, "shortPieces": short_p,
            "fromRackId": gstr(best.rack, "_id"), "fromRackName": gstr(best.rack, "name"), "fromRackCode": gstr(best.rack, "code"), "fromWeightMg": best.wt, "fromPieces": best.pcs,
            "fromTouchBps": best.touch, "near": near_touch(range_bps, touch, best.touch), "more": more,
            "moveWeightMg": short_w.min(best.wt), "movePieces": short_p.min(best.pcs),
            "metal": metal_from_bson(&gstr(r, "c")),
        })
    };
    found.into_iter().map(row).collect()
}

/// GET /api/records/racks/refill?metal= — what temporary racks can refill now (refills_of), with the products' names.
pub async fn rack_refills(State(state): State<Arc<AppState>>, headers: HeaderMap, Query(q): Query<RefillQuery>) -> Response {
    let actor = match auth_kind(&state, &Method::GET, &headers, "racks", false).await { Ok(a) => a, Err(r) => return r };
    let _seat = match crate::general::guard::old_seat().await { Ok(s) => s, Err(r) => return r };
    let tid = &actor.tenant_id;
    let racks = match super::pages::list(&state, tid, "racks").await {
        Ok(v) => v,
        Err(e) => return AppErr::Internal(e).into_response("rack_refills"),
    };
    let want = q.metal.as_deref().map(str::trim).filter(|m| !m.is_empty()).map(metal_to_bson).map(String::from);
    let racks: Vec<&Document> = racks.iter().map(|r| r.as_ref()).filter(|r| want.as_deref().is_none_or(|m| gstr(r, "c") == m)).collect();
    let (range_bps, low_mg) = load_company(&state.db, &state.auth, tid).await.map(|c| (c.rack_refill_range_bps_or_default(), c.rack_low_mg)).unwrap_or((300, 0));
    let mut out = refills_of(&racks, range_bps, low_mg);
    // With nothing to refill, which is most of the time, the products are left alone.
    let prods = if out.is_empty() { None } else { super::pages::tenant(&state, tid, &["products"]).await.ok() };
    for v in &mut out {
        if let Some(p) = v["productId"].as_str().and_then(|id| prods.as_ref()?.doc("products", id)).cloned() {
            v["productName"] = json!(gstr(&p, "name"));
            v["productCode"] = json!(gstr(&p, "code"));
        }
    }
    ok_val(StatusCode::OK, "Rack refills", out)
}

/// GET /api/records/racks/{id}/refill — one rack's refills, product by product, low or not: for each product it holds or was
/// sold out of, the lines it holds (holds), the ones short of their refill mark (short), and every line the temporary racks
/// hold of the same product at any touch (temps), the fullest first. low says whether the whole rack is at or under its
/// low weight, limitMg.
pub async fn rack_refill_options(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let actor = match auth_kind(&state, &Method::GET, &headers, "racks", false).await { Ok(a) => a, Err(r) => return r };
    let _seat = match crate::general::guard::old_seat().await { Ok(s) => s, Err(r) => return r };
    let tid = &actor.tenant_id;
    let racks = match super::pages::list(&state, tid, "racks").await {
        Ok(v) => v,
        Err(e) => return AppErr::Internal(e).into_response("rack_refill_options"),
    };
    let racks: Vec<&Document> = racks.iter().map(|r| r.as_ref()).collect();
    let Some(rack) = racks.iter().copied().find(|r| gstr(r, "_id") == id) else { return fail_resp(404, "Record not found") };
    let low_mg = load_company(&state.db, &state.auth, tid).await.map(|c| c.rack_low_mg).unwrap_or(0);
    let limit = low_limit(rack, low_mg);
    let low = limit.is_some_and(|l| gi64(rack, "wt") <= l);
    let mut products: Vec<Value> = Vec::new();
    // A temporary rack fills the others and a box is sold whole: neither is refilled.
    if !gbool(rack, "tmp") && !gbool(rack, "box") {
        let lines = |k: &str| rack.get_array(k).ok().into_iter().flatten().filter_map(Bson::as_document);
        let mut pids: Vec<String> = Vec::new();
        for pid in lines("r_items").chain(lines("fill")).map(|it| gstr(it, "pro_id")).filter(|p| !p.is_empty()) {
            if !pids.contains(&pid) {
                pids.push(pid);
            }
        }
        let short = short_lines(rack);
        let mut held = temp_lines(&racks).remove(rack.get_str("c").unwrap_or_default()).unwrap_or_default();
        let prods = if pids.is_empty() { None } else { super::pages::tenant(&state, tid, &["products"]).await.ok() };
        for pid in pids {
            let holds: Vec<Value> = lines("r_items").filter(|it| gstr(it, "pro_id") == pid).map(|it| json!({ "touchBps": gi64(it, "touch"), "weightMg": gi64(it, "wt"), "pieces": gi64(it, "pcs") })).collect();
            let short: Vec<Value> = short.iter().filter(|s| s.0 == pid).map(|(_, touch, mark, now)| json!({
                "touchBps": touch, "markWeightMg": mark.0, "markPieces": mark.1, "nowWeightMg": now.0, "nowPieces": now.1,
                "shortWeightMg": (mark.0 - now.0).max(0), "shortPieces": (mark.1 - now.1).max(0),
            })).collect();
            let mut temps = held.remove(pid.as_str()).unwrap_or_default();
            temps.sort_by_key(|l| std::cmp::Reverse((l.wt, l.pcs)));
            let p = prods.as_ref().and_then(|t| t.doc("products", &pid));
            products.push(json!({ "productId": pid, "productName": p.map(|p| gstr(p, "name")).unwrap_or_default(), "productCode": p.map(|p| gstr(p, "code")).unwrap_or_default(), "holds": holds, "short": short, "temps": temps.iter().map(TempLine::json).collect::<Vec<_>>() }));
        }
    }
    ok_val(StatusCode::OK, "Refills of the rack", json!({ "low": low, "limitMg": limit.unwrap_or(0), "products": products }))
}

/// POST /api/records/racks/{id}/refill {fromRackId, productId, touchBps, fromTouchBps, weightMg, pieces} refills a normal
/// rack from a temporary one: a shift of the same product, at the same touch or, as fromTouchBps, at any other the
/// temporary rack holds it in; product stock stays. {productId, touchBps, dismiss: true}
/// instead accepts the rack as it is: its refill mark falls to what it holds, so the suggestion goes.
pub async fn refill_rack(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>, Json(body): Json<Value>) -> Response {
    let actor = match auth_kind(&state, &Method::POST, &headers, "racks", true).await { Ok(a) => a, Err(r) => return r };
    let tid = actor.tenant_id.clone();
    let pid = body.get("productId").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let touch = body.get("touchBps").and_then(Value::as_i64).unwrap_or(0);
    if pid.is_empty() {
        return fail_resp(400, "Choose the product line to refill");
    }
    let path = format!("/api/records/racks/{id}/refill");
    if body.get("dismiss").and_then(Value::as_bool) == Some(true) {
        let res = state.db.update_doc_with(&state.db.main_db, "racks", &id, |old| {
            if old.get_str("tid").ok() != Some(tid.as_str()) || !is_live(old) { return Ok(None); }
            let mut d = old.clone();
            let now = d.get_array("r_items").ok().and_then(|a| a.iter().filter_map(Bson::as_document).find(|it| gstr(it, "pro_id") == pid && gi64(it, "touch") == touch)).map(|it| (gi64(it, "wt"), gi64(it, "pcs"))).unwrap_or((0, 0));
            mark_fill(&mut d, &pid, touch, now, now, Fill::Lower);
            d.insert("u_at", bson_now_ms());
            Ok(Some((d, ())))
        }).await;
        let Some((_, after, _)) = (match res { Ok(v) => v, Err(e) => return AppErr::Internal(e).into_response("refill_dismiss") }) else {
            return fail_resp(404, "Record not found");
        };
        state.redis.publish_changed(&tid, "records", &tab_header(&headers), true);
        spawn_audit(&state.db, &actor, "updated racks", "racks", &id, &format!("Refill suggestion dismissed on rack {}", gstr(&after, "name")), "POST", &path, None::<&Value>, None::<&Value>);
        let names = load_name_maps(&state, &tid, std::slice::from_ref(&after)).await;
        return ok_val(StatusCode::OK, &format!("Rack {} is taken as full", gstr(&after, "name")), record_to_json("racks", &after, &names));
    }
    let from_id = body.get("fromRackId").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let wt = body.get("weightMg").and_then(Value::as_i64).unwrap_or(0);
    let pcs = body.get("pieces").and_then(Value::as_i64).unwrap_or(0);
    // The touch taken from the temporary rack: the line's own, or another of the same product. The app offers the nearest
    // touch first and any other when none is near, so the product alone is what must match here.
    let from_touch = body.get("fromTouchBps").and_then(Value::as_i64).unwrap_or(touch);
    if from_id.is_empty() || from_id == id || !(0..=MAX_WEIGHT).contains(&wt) || !(0..=1_000_000).contains(&pcs) || wt + pcs == 0 {
        return fail_resp(400, "Choose the temporary rack and a weight above zero");
    }
    match get_live_doc(&state, &tid, "racks", &from_id).await {
        Ok(Some(t)) if gbool(&t, "tmp") => {}
        Ok(_) => return fail_resp(422, "Refill from a temporary rack"),
        Err(e) => return e.into_response("refill_from"),
    }
    let (_, mut after_to) = match shift_between(&state, &actor, &from_id, &id, &pid, from_touch, wt, pcs, &path, "Refilled").await {
        Ok(v) => v,
        Err(r) => return r,
    };
    // Refilled at another touch: the line sold is no longer short by what came in its place.
    if from_touch != touch {
        match ease_fill(&state, &tid, &id, &pid, touch, wt, pcs).await {
            Ok(Some(d)) => after_to = d,
            Ok(None) => {}
            Err(e) => return e.into_response("refill_ease"),
        }
    }
    state.redis.publish_changed(&tid, "records", &tab_header(&headers), true);
    let names = load_name_maps(&state, &tid, std::slice::from_ref(&after_to)).await;
    ok_val(StatusCode::OK, &format!("Refilled rack {} with {}", gstr(&after_to, "name"), qty_label(wt, pcs)), record_to_json("racks", &after_to, &names))
}

/// near_touch: two touches are near enough for one to stand in for the other when they are within the company's
/// nearest-touch range (basis points, e.g. 200 for ±2% so 55% matches 53%–57%; default 300 for ±3%).
#[inline]
fn near_touch(range_bps: i64, a: i64, b: i64) -> bool {
    (a - b).abs() <= range_bps
}

/// ease_fill lowers a rack's refill mark of a product line by what was refilled at another touch, never below what
/// the line holds, so a rack refilled with 91.7 for its sold 91.6 is no longer short of it. The rack as it is after.
async fn ease_fill(state: &AppState, tid: &str, rack_id: &str, pid: &str, touch: i64, wt: i64, pcs: i64) -> Result<Option<Document>, AppErr> {
    let res = state
        .db
        .update_doc_with(&state.db.main_db, "racks", rack_id, |old| {
            if old.get_str("tid").ok() != Some(tid) || !is_live(old) {
                return Ok(None);
            }
            let mut d = old.clone();
            let mut fills: Vec<Document> = d.get_array("fill").ok().map(|a| a.iter().filter_map(Bson::as_document).cloned().collect()).unwrap_or_default();
            let Some(i) = fills.iter().position(|f| gstr(f, "pro_id") == pid && gi64(f, "touch") == touch) else { return Ok(None) };
            let (hw, hp) = held_on_rack(&d, pid, touch);
            let (w, p) = ((gi64(&fills[i], "wt") - wt).max(hw), (gi64(&fills[i], "pcs") - pcs).max(hp));
            if w > 0 || p > 0 {
                set_i(&mut fills[i], "wt", w);
                set_i(&mut fills[i], "pcs", p);
            } else {
                fills.remove(i);
            }
            if fills.is_empty() { d.remove("fill"); } else { d.insert("fill", fills.into_iter().map(Bson::Document).collect::<Vec<_>>()); }
            d.insert("u_at", bson_now_ms());
            Ok(Some((d, ())))
        })
        .await?;
    Ok(res.map(|(_, after, _)| after))
}

/// loose_of is the product stock of one metal that sits on no rack (temporary racks and boxes count as racks): each product line
/// whose stock is more than every rack holds of it, with the normal rack that already keeps the most of that product, where it
/// can go. Lines kept as unfinished goods stay off racks and are left out.
pub(super) fn loose_of(racks: &[&Document], prods: &[&Document]) -> Vec<Value> {
    // (product, touch) → what all racks hold of it; product → the normal rack holding the most of it.
    let mut held: FxHashMap<(String, i64), (i64, i64)> = FxHashMap::default();
    let mut home: FxHashMap<String, (i64, String, String)> = FxHashMap::default();
    for r in racks {
        let normal = !gbool(r, "tmp") && !gbool(r, "box");
        for it in r.get_array("r_items").ok().into_iter().flatten().filter_map(Bson::as_document) {
            let (pid, w, p) = (gstr(it, "pro_id"), gi64(it, "wt"), gi64(it, "pcs"));
            let e = held.entry((pid.clone(), gi64(it, "touch"))).or_default();
            e.0 += w;
            e.1 += p;
            if normal {
                let h = home.entry(pid).or_insert((0, String::new(), String::new()));
                if h.1.is_empty() || w > h.0 {
                    *h = (w, gstr(r, "_id"), gstr(r, "name"));
                }
            }
        }
    }
    let mut out: Vec<Value> = Vec::new();
    for p in prods {
        let pid = gstr(p, "_id");
        for s in p.get_array("stk").ok().into_iter().flatten().filter_map(Bson::as_document) {
            if gbool(s, "unf") {
                continue;
            }
            let (touch, sw, sp) = (gi64(s, "touch"), gi64(s, "wt"), gi64(s, "pcs"));
            let (hw, hp) = held.get(&(pid.clone(), touch)).copied().unwrap_or((0, 0));
            let (fw, fp) = ((sw - hw).max(0), (sp - hp).max(0));
            // A weight line is free by its weight; pieces alone count where no weight is kept.
            if fw == 0 && (fp == 0 || sw > 0) {
                continue;
            }
            let (rack_id, rack_name) = home.get(&pid).map(|h| (h.1.clone(), h.2.clone())).unwrap_or_default();
            out.push(json!({
                "productId": pid, "productName": gstr(p, "name"), "productCode": gstr(p, "code"), "touchBps": touch,
                "stockWeightMg": sw, "stockPieces": sp, "freeWeightMg": fw, "freePieces": fp,
                "rackId": rack_id, "rackName": rack_name, "metal": metal_from_bson(&gstr(p, "c")),
            }));
        }
    }
    out.sort_by_key(|v| std::cmp::Reverse(v["freeWeightMg"].as_i64().unwrap_or(0)));
    out.truncate(500);
    out
}

/// GET /api/records/racks/unracked?metal= — product stock that sits on no rack (loose_of).
pub async fn rack_unracked(State(state): State<Arc<AppState>>, headers: HeaderMap, Query(q): Query<RefillQuery>) -> Response {
    let actor = match auth_kind(&state, &Method::GET, &headers, "racks", false).await { Ok(a) => a, Err(r) => return r };
    if let Err(r) = require_read(&actor, "products") { return r; }
    let tid = &actor.tenant_id;
    let (racks, prods) = match (super::pages::list(&state, tid, "racks").await, super::pages::list(&state, tid, "products").await) {
        (Ok(r), Ok(p)) => (r, p),
        (Err(e), _) | (_, Err(e)) => return AppErr::Internal(e).into_response("rack_unracked"),
    };
    let want = q.metal.as_deref().map(str::trim).filter(|m| !m.is_empty()).map(metal_to_bson).map(String::from);
    let of_metal = |d: &Document| want.as_deref().is_none_or(|m| gstr(d, "c") == m);
    let racks: Vec<&Document> = racks.iter().map(|r| r.as_ref()).filter(|r| of_metal(r)).collect();
    let prods: Vec<&Document> = prods.iter().map(|p| p.as_ref()).filter(|p| of_metal(p)).collect();
    ok_val(StatusCode::OK, "Stock on no rack", loose_of(&racks, &prods))
}

fn bson_rack_items(val: Option<&Bson>) -> Vec<(String, String, i64, i64, i64)> {
    let Some(Bson::Array(arr)) = val else { return Vec::new() };
    arr.iter()
        .filter_map(Bson::as_document)
        .map(|it| {
            (
                gstr(it, "productId"),
                gstr(it, "productName"),
                gi64(it, "touchBps"),
                gi64(it, "weightMg"),
                gi64(it, "pieces"),
            )
        })
        .collect()
}

/// GET /api/records/racks/{id}/history
pub async fn rack_history(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let actor = match auth_kind(&state, &Method::GET, &headers, "racks", false).await { Ok(a) => a, Err(r) => return r };
    let tid = &actor.tenant_id;
    let Some(rack) = (match get_live_doc(&state, tid, "racks", &id).await { Ok(v) => v, Err(e) => return e.into_response("rack_history") }) else {
        return fail_resp(404, "Record not found");
    };
    let c_lo = encode_str_key(&id);
    let c_hi = successor(&c_lo);
    let rows = match state.db.query_idx_docs(&state.db.main_db, "audit", "tid_1_rec_id_1_at_-1__id_-1", encode_str_key(tid), Some(c_lo), c_hi, false, false, Some(250)).await {
        Ok(r) => r,
        Err(e) => return AppErr::Internal(e).into_response("rack_history"),
    };
    let mut now_map: FxHashMap<(String, i64), (i64, i64)> = FxHashMap::default();
    let mut pids: FxHashSet<String> = FxHashSet::default();
    if let Ok(arr) = rack.get_array("r_items") {
        for it in arr.iter().filter_map(Bson::as_document) {
            let pid = gstr(it, "pro_id");
            now_map.insert((pid.clone(), gi64(it, "touch")), (gi64(it, "wt"), gi64(it, "pcs")));
            if !pid.is_empty() { pids.insert(pid); }
        }
    }
    let mut seen_order: Vec<(String, i64)> = Vec::new();
    let mut seen_prods: FxHashMap<(String, i64), Value> = FxHashMap::default();
    let mut events = Vec::new();
    for (row, _) in rows {
        if gstr(&row, "entity") != "racks" || gbool(&row, "mst") { continue; }
        let at_s = bson_dt_rfc(&row, "at").unwrap_or_default();
        let mut items_out = Vec::new();
        let mut has_diff = false;
        if let Ok(changes) = row.get_array("changes") {
            for ch in changes.iter().filter_map(Bson::as_document) {
                if gstr(ch, "field") != "rackItems" { continue; }
                has_diff = true;
                let b_list = bson_rack_items(ch.get("before"));
                let a_list = bson_rack_items(ch.get("after"));
                let mut b_map: FxHashMap<(String, i64), (String, i64, i64)> = FxHashMap::default();
                let mut a_map: FxHashMap<(String, i64), (String, i64, i64)> = FxHashMap::default();
                let mut keys: Vec<(String, i64)> = Vec::new();
                for (pid, nm, t, w, p) in b_list {
                    let k = (pid.clone(), t);
                    if !pid.is_empty() && !keys.contains(&k) { keys.push(k.clone()); pids.insert(pid); }
                    b_map.insert(k, (nm, w, p));
                }
                for (pid, nm, t, w, p) in a_list {
                    let k = (pid.clone(), t);
                    if !pid.is_empty() && !keys.contains(&k) { keys.push(k.clone()); pids.insert(pid); }
                    a_map.insert(k, (nm, w, p));
                }
                for k in keys {
                    let (bn, bw, bp) = b_map.get(&k).cloned().unwrap_or_default();
                    let (an, aw, ap) = a_map.get(&k).cloned().unwrap_or_default();
                    let nm = if an.is_empty() { bn } else { an };
                    let (dw, dp) = (aw - bw, ap - bp);
                    if dw != 0 || dp != 0 {
                        items_out.push(json!({
                            "productId": k.0, "productName": nm, "touchBps": k.1,
                            "beforeWeightMg": bw, "afterWeightMg": aw, "deltaWeightMg": dw,
                            "beforePieces": bp, "afterPieces": ap, "deltaPieces": dp,
                        }));
                        if !seen_prods.contains_key(&k) {
                            let cur = now_map.get(&k).copied();
                            let (lw, lp) = if aw > 0 || ap > 0 { (aw, ap) } else { (bw, bp) };
                            seen_order.push(k.clone());
                            seen_prods.insert(k.clone(), json!({
                                "productId": k.0, "productName": nm, "touchBps": k.1,
                                "inRackNow": cur.is_some(),
                                "currentWeightMg": cur.map(|c| c.0).unwrap_or(0),
                                "currentPieces": cur.map(|c| c.1).unwrap_or(0),
                                "lastWeightMg": lw, "lastPieces": lp,
                                "lastAction": gstr(&row, "action"),
                                "lastDetail": gstr(&row, "detail"),
                                "lastAt": at_s,
                            }));
                        }
                    }
                }
                break;
            }
        }
        if has_diff || events.is_empty() || !gstr(&row, "action").is_empty() {
            let mut ev = json!({
                "id": gstr(&row, "_id"), "at": at_s, "actor": gstr(&row, "actor"),
                "actorRole": gstr(&row, "act_role"), "action": gstr(&row, "action"), "detail": gstr(&row, "detail"),
            });
            if !items_out.is_empty() { ev.as_object_mut().unwrap().insert("items".into(), Value::Array(items_out)); }
            events.push(ev);
        }
    }
    let pid_list: Vec<String> = pids.into_iter().collect();
    let prods = records_by_id_map(&state, tid, "products", &pid_list).await;
    let products: Vec<Value> = seen_order
        .into_iter()
        .filter_map(|k| {
            let mut hp = seen_prods.remove(&k)?;
            if let Some(p) = prods.get(&k.0) {
                let o = hp.as_object_mut().unwrap();
                o.insert("productName".into(), json!(gstr(p, "name")));
                let code = gstr(p, "code");
                if !code.is_empty() { o.insert("productCode".into(), json!(code)); }
            }
            Some(hp)
        })
        .collect();
    for ev in &mut events {
        if let Some(arr) = ev.get_mut("items").and_then(Value::as_array_mut) {
            for it in arr {
                if let Some(pid) = it.get("productId").and_then(Value::as_str) {
                    if let Some(p) = prods.get(pid) {
                        it.as_object_mut().unwrap().insert("productName".into(), json!(gstr(p, "name")));
                    }
                }
            }
        }
    }
    ok_val(StatusCode::OK, "Rack history", json!({ "products": products, "events": events }))
}

// =========================================================================
// Orders (/api/records/orders + convert)
// =========================================================================

pub(crate) async fn sync_order_reminder(state: &AppState, tid: &str, order: &Document) {
    let want = gbool(order, "rem") && !gbool(order, "is_delete") && !gstr(order, "due").is_empty();
    let status = gstr(order, "status");
    let open = matches!(status.as_str(), "open" | "in_progress" | "ready") && gstr(order, "conv_id").is_empty();
    let cname = {
        let cid = gstr(order, "cus_id");
        if cid.is_empty() { String::new() } else { get_live_doc(state, tid, "customers", &cid).await.ok().flatten().map(|c| gstr(&c, "name")).unwrap_or_default() }
    };
    let title = if cname.is_empty() { format!("Order {}", gstr(order, "code")) } else { format!("Order {} · {cname}", gstr(order, "code")) };
    let link = ReminderLink {
        kind: "orders".into(),
        id: gstr(order, "_id"),
        want,
        open,
        title,
        r_type: "order".into(),
        due: gstr(order, "due"),
        notes: gstr(order, "notes"),
        party_kind: "customers".into(),
        party_id: gstr(order, "cus_id"),
        remind_days: 1,
        set_days: false,
    };
    let _ = sync_reminder(state, tid, link).await;
}

async fn price_order_or_invoice_lines(
    state: &AppState,
    co: &Company,
    tid: &str,
    kind: &str,
    metal: &str,
    party: &Document,
    no_tax: bool,
    discount_paise: i64,
    raw_lines: &[Value],
) -> Result<(Vec<Document>, i64, bool), AppErr> {
    if raw_lines.is_empty() || raw_lines.len() > 100 {
        return Err(AppErr::Biz("Add between 1 and 100 product lines".into()));
    }
    let imitation = co.is_imitation(metal);
    let step = co.fine_step(metal);
    let g_step = co.gram_step(metal);
    let co_doc = state.db.get_doc(&state.db.main_db, "companies", tid).await?.map(|(d, _)| d).unwrap_or_default();
    let co_gstin = gstr(&co_doc, "gstin");
    let co_state = gstr(&co_doc, "state");
    let p_gstin = gstr(party, "gstin");
    let p_state = gstr(party, "state");
    let igst = !no_tax && if co_gstin.len() == 15 && p_gstin.len() == 15 {
        co_gstin.get(..2) != p_gstin.get(..2)
    } else {
        !co_state.is_empty() && !p_state.is_empty() && !co_state.eq_ignore_ascii_case(&p_state)
    };

    let pids: Vec<String> = raw_lines.iter().filter_map(|v| v.get("productId").and_then(Value::as_str).map(String::from)).collect();
    let rids: Vec<String> = raw_lines.iter().filter_map(|v| v.get("rackId").and_then(Value::as_str).map(String::from)).collect();
    let (prods, racks) = tokio::join!(
        records_by_id_map(state, tid, "products", &pids),
        records_by_id_map(state, tid, "racks", &rids),
    );
    let mut lines = Vec::with_capacity(raw_lines.len());
    let mut seen_tags: FxHashSet<String> = FxHashSet::default();
    let mut subtotal = 0i64;
    let metal_b = metal_to_bson(metal);

    for v in raw_lines {
        let mut bags_doc = Vec::new();
        let (mut bag_cnt, mut bag_wt) = (0i64, 0i64);
        if let Some(bs) = v.get("bags").and_then(Value::as_array) {
            if bs.len() > 100 { return Err(AppErr::Biz("A line can have up to 100 bag rows".into())); }
            for b in bs {
                let cnt = b.get("count").and_then(Value::as_i64).unwrap_or(0);
                let bw = b.get("bagWeightMg").and_then(Value::as_i64).unwrap_or(0);
                if !(1..=10_000).contains(&cnt) || !(0..=MAX_WEIGHT / 10_000).contains(&bw) {
                    return Err(AppErr::Biz("Each bag row needs 1–10,000 bags and a valid bag weight".into()));
                }
                bag_cnt += cnt;
                bag_wt += cnt * bw;
                bags_doc.push(Bson::Document(doc! { "cnt": cnt, "bag_wt": bw }));
            }
        }
        let wt = v.get("weightMg").and_then(Value::as_i64).unwrap_or(0);
        let pcs = v.get("pieces").and_then(Value::as_i64).unwrap_or(0).max(0);
        let mut touch = v.get("touchBps").and_then(Value::as_i64).unwrap_or(0);
        let mut wst = v.get("wastageBps").and_then(Value::as_i64).unwrap_or(0);
        let mut s_touch = v.get("stockTouchBps").and_then(Value::as_i64).unwrap_or(0);
        if imitation {
            if !(0..=MAX_WEIGHT).contains(&wt) || wt + pcs == 0 {
                return Err(AppErr::Biz("Each line needs a weight or pieces".into()));
            }
            touch = 0; wst = 0; s_touch = 0;
        } else if !(1..=MAX_WEIGHT).contains(&wt) || !(1..=10_000).contains(&touch) {
            return Err(AppErr::Biz("Each line needs a weight and a purity of 0.01–100%".into()));
        }
        let raw_pid = v.get("productId").and_then(Value::as_str).unwrap_or("").trim();
        let prod = prods.get(raw_pid);
        let (pid, desc, mut hsn, mut tax_bps, rid) = if let Some(p) = prod {
            if metal_from_bson(&gstr(p, "c")) != metal {
                return Err(AppErr::Biz(format!("Every product on a {metal} document must be {metal}; {} is {}", gstr(p, "name"), metal_from_bson(&gstr(p, "c")))));
            }
            (raw_pid.to_string(), gstr(p, "name"), gstr(p, "hsn"), gi64(p, "tax"), v.get("rackId").and_then(Value::as_str).unwrap_or("").trim().to_string())
        } else {
            let d = title_words(v.get("description").and_then(Value::as_str).unwrap_or("Custom Item"));
            // A line of no product keeps what was typed for it, so that is checked as a product's own would be.
            let (h, t) = (v.get("hsn").and_then(Value::as_str).unwrap_or(""), v.get("taxBps").and_then(Value::as_i64).unwrap_or(0));
            if d.len() > 500 || (!h.is_empty() && !valid_hsn(h)) || !(0..=10_000).contains(&t) {
                return Err(AppErr::Biz("A line's description may be up to 500 letters, its HSN code 4–8 digits, and its GST 0 to 100 percent".into()));
            }
            (String::new(), if d.is_empty() { "Custom Item".into() } else { d }, v.get("hsn").and_then(Value::as_str).unwrap_or("").to_string(), v.get("taxBps").and_then(Value::as_i64).unwrap_or(0), String::new())
        };
        if !rid.is_empty() {
            let Some(r) = racks.get(&rid) else { return Err(AppErr::Biz("A selected rack is unavailable".into())); };
            if metal_from_bson(&gstr(r, "c")) != metal {
                return Err(AppErr::Biz(format!("Rack {} holds {}, not {metal}", gstr(r, "name"), metal_from_bson(&gstr(r, "c")))));
            }
        }
        let rate_p = v.get("ratePaise").and_then(Value::as_i64).unwrap_or(0);
        let rate_m = v.get("rateMilli").and_then(Value::as_i64).unwrap_or(0);
        let rm = if rate_m > 0 { rate_m } else { rate_p * 10 };
        if !(0..=10_000).contains(&wst) || !(0..=MAX_MONEY * 10).contains(&rm) || pcs > 1_000_000 {
            return Err(AppErr::Biz("Wastage, rate and pieces are outside the supported range".into()));
        }
        if !(0..=10_000).contains(&tax_bps) || v.get("taxBps").and_then(Value::as_i64).is_some_and(|t| !(0..=10_000).contains(&t)) {
            return Err(AppErr::Biz("Tax must be between 0 and 100 percent".into()));
        }
        let net = wt - bag_wt;
        if net < 0 || (net == 0 && (!imitation || pcs < 1)) {
            return Err(AppErr::Biz("Net weight must be more than zero; check the bags and bag weight".into()));
        }
        let rate_type = v.get("rateType").and_then(Value::as_str).unwrap_or("weight");
        let (units, per, final_rt, mut fine) = match rate_type {
            "piece" => {
                if pcs < 1 { return Err(AppErr::Biz("Enter the number of pieces for a per-piece rate".into())); }
                (pcs, 1i64, "piece", (net * (touch + wst) + 5000) / 10_000)
            }
            "qty" => {
                if no_tax { return Err(AppErr::Biz("A without-tax bill cannot hold With Tax lines".into())); }
                hsn = v.get("hsn").and_then(Value::as_str).unwrap_or(&hsn).to_string();
                tax_bps = v.get("taxBps").and_then(Value::as_i64).unwrap_or(tax_bps);
                if !valid_hsn(&hsn) { return Err(AppErr::Biz("HSN code must be 4–8 digits".into())); }
                if imitation && net == 0 { (pcs, 1i64, "qty", 0) } else { (round_fine(net, g_step), 1000i64, "qty", 0) }
            }
            _ => (round_fine(net, step), 1_000_000i64, "weight", (net * (touch + wst) + 5000) / 10_000),
        };
        fine = round_fine(fine, step);
        let amt = (units as i128 * rm as i128 + per as i128 * 5) / (per as i128 * 10);
        if amt > MAX_MONEY as i128 { return Err(AppErr::Biz("Line total exceeds the supported amount".into())); }
        let amt = amt as i64;
        if s_touch == touch { s_touch = 0; }
        let mut tag = v.get("tag").and_then(Value::as_str).unwrap_or("").trim().to_ascii_uppercase();
        if !tag.is_empty() && (!label_tag(&tag) || pid.is_empty()) { tag.clear(); }
        if !tag.is_empty() && !seen_tags.insert(tag.clone()) {
            return Err(AppErr::Biz(format!("The label {tag} is on this bill twice; remove one of its lines")));
        }
        let mut tags = Vec::new();
        if let Some(ts) = v.get("tags").and_then(Value::as_array) {
            if ts.len() + seen_tags.len() > MAX_BILL_LABELS {
                return Err(AppErr::Biz(format!("A bill takes up to {MAX_BILL_LABELS} labels; make another bill for the rest")));
            }
            for rt in ts.iter().filter_map(Value::as_str) {
                let up = rt.trim().to_ascii_uppercase();
                if !up.is_empty() && label_tag(&up) && !pid.is_empty() && up != tag && !tags.contains(&up) {
                    if !seen_tags.insert(up.clone()) {
                        return Err(AppErr::Biz(format!("The label {up} is on this bill twice; remove one of its lines")));
                    }
                    tags.push(up);
                }
            }
        }
        let mut ln = doc! {
            "c": metal_b, "touch": touch, "wt": wt, "net": net, "rate_t": final_rt,
        };
        set_s(&mut ln, "pro_id", &pid);
        set_s(&mut ln, "desc", &desc);
        set_s(&mut ln, "hsn", &hsn);
        if !bags_doc.is_empty() { ln.insert("bags", bags_doc); }
        set_i(&mut ln, "bag_c", bag_cnt);
        set_i(&mut ln, "bag_wt", bag_wt);
        set_i(&mut ln, "wst", wst);
        set_i(&mut ln, "fine", fine);
        set_i(&mut ln, "pcs", pcs);
        set_i(&mut ln, "rate", (rm + 5) / 10);
        if rm % 10 != 0 { ln.insert("rate_m", rm); }
        set_i(&mut ln, "tax", tax_bps);
        set_i(&mut ln, "amt", amt);
        set_s(&mut ln, "rac_id", &rid);
        set_i(&mut ln, "s_touch", s_touch);
        set_s(&mut ln, "tag", &tag);
        if !tags.is_empty() { ln.insert("tags", tags); }
        let rng_rm = if kind == "invoices" { v.get("rangeRemoveCount").and_then(Value::as_i64).unwrap_or(0).clamp(0, 10_000) } else { 0 };
        if rng_rm > 0 && !pid.is_empty() {
            ln.insert("rng_rm", rng_rm);
            set_s(&mut ln, "rng_id", v.get("rangeId").and_then(Value::as_str).map(str::trim).filter(|s| s.len() <= 64).unwrap_or(""));
        }
        if kind == "orders" {
            let lbl = v.get("label").and_then(Value::as_str).unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
            if !lbl.is_empty() && !lbl.eq_ignore_ascii_case(&desc) && lbl.len() <= 120 { ln.insert("lbl", lbl); }
            let note = v.get("note").and_then(Value::as_str).unwrap_or("").trim().to_string();
            if !note.is_empty() && note.len() <= 300 { ln.insert("note", note); }
            let t_to = v.get("touchToBps").and_then(Value::as_i64).unwrap_or(0);
            if !imitation && t_to > touch && t_to <= 10_000 { ln.insert("t_to", t_to); }
            if let Some(lf) = v.get("lowFor").and_then(Value::as_array) {
                let mut clean_lf = Vec::new();
                for x in lf.iter().filter_map(Value::as_str) {
                    if clean_lf.len() > 50 { break; }
                    let t = x.trim();
                    if !t.is_empty() && t.len() <= 64 && !clean_lf.iter().any(|y: &String| y == t) {
                        clean_lf.push(t.to_string());
                    }
                }
                if !clean_lf.is_empty() && clean_lf.len() <= 50 { ln.insert("low", clean_lf); }
            }
        }
        subtotal += amt;
        if subtotal > MAX_MONEY { return Err(AppErr::Biz("Invoice total is too large".into())); }
        lines.push(ln);
    }

    let disc = discount_paise.clamp(0, subtotal);
    let mut left = disc;
    let mut total = subtotal - disc;
    let n = lines.len();
    for (i, ln) in lines.iter_mut().enumerate() {
        let amt = gi64(ln, "amt");
        let share = if i + 1 < n {
            ((amt as f64) * (disc as f64) / (subtotal.max(1) as f64)).round() as i64
        } else { left }.min(amt);
        left -= share;
        set_i(ln, "disc", share);
        let taxable = amt - share;
        let tax_bps = if no_tax { 0 } else { gi64(ln, "tax") };
        let tax_p = if no_tax {
            0
        } else if igst {
            (taxable * tax_bps + 5000) / 10_000
        } else {
            2 * ((taxable * tax_bps + 10_000) / 20_000)
        };
        set_i(ln, "tax", tax_bps);
        set_i(ln, "tax_amt", tax_p);
        total += tax_p;
    }
    if total > MAX_MONEY { return Err(AppErr::Biz("Invoice total is too large".into())); }
    Ok((lines, total, igst))
}

async fn party_in_metal(state: &AppState, tid: &str, party_id: &str, metal: &str) {
    let mb = metal_to_bson(metal).to_string();
    let _ = state.db.update_doc_with(&state.db.main_db, "customers", party_id, |old| {
        if old.get_str("tid").ok() != Some(tid) { return Ok(None); }
        let mut d = old.clone();
        let mut cs: Vec<Bson> = d.get_array("cs").cloned().unwrap_or_default();
        if cs.iter().any(|x| x.as_str() == Some(mb.as_str())) { return Ok(None); }
        cs.push(Bson::String(mb.clone()));
        d.insert("cs", cs);
        Ok(Some((d, ())))
    }).await;
}

async fn post_balance(
    state: &AppState,
    actor: &AuthedActor,
    customer_id: &str,
    detail: &str,
    metal: &str,
    paise: i64,
    fine_mg: i64,
    path: &str,
) -> Result<Document, AppErr> {
    let tid = &actor.tenant_id;
    let now = bson_now_ms();
    let mut over = false;
    let res = state.db.update_doc_with(&state.db.main_db, "customers", customer_id, |old| {
        if old.get_str("tid").ok() != Some(tid.as_str()) || !is_live(old) { return Ok(None); }
        let mut d = old.clone();
        let of_metal = add_closing_amount_metal(&mut d, metal, paise);
        let next_cl = gi64(&d, "cl_amt") + paise;
        set_i(&mut d, "cl_amt", next_cl);
        let fine = add_metal_i64(&mut d, "cl_", metal, fine_mg);
        // The limits a bill saved on its own keeps to (ledger.rs, post_party).
        over = next_cl.abs() > MAX_MONEY || of_metal.abs() > MAX_MONEY || fine.abs() > MAX_WEIGHT;
        if over { return Ok(None); }
        d.insert("u_at", now);
        Ok(Some((d, ())))
    }).await?;
    if over { return Err(AppErr::Biz("The customer balance would be outside the supported range".into())); }
    let Some((before, after, _)) = res else { return Err(AppErr::Biz("Select a customer from this company".into())) };
    let b_amt = before.get_document("cl_ax").ok().map(|m| gi64(m, metal)).unwrap_or(0);
    let a_amt = after.get_document("cl_ax").ok().map(|m| gi64(m, metal)).unwrap_or(0);
    let b_fine = get_metal_i64(&before, "cl_", metal);
    let a_fine = get_metal_i64(&after, "cl_", metal);
    let nm = NameMaps::default();
    spawn_audit(state.db.as_ref(), actor, "balance posted", "customers", customer_id, detail, "POST", path, Some(&record_to_json("customers", &before, &nm)), Some(&record_to_json("customers", &after, &nm)));
    Ok(doc! { "b_amt": b_amt, "b_fine": b_fine, "a_amt": a_amt, "a_fine": a_fine, "at": now })
}

pub async fn list_orders(State(state): State<Arc<AppState>>, headers: HeaderMap, Query(q): Query<ListQuery>) -> Response {
    list_kind_impl(&state, &headers, "orders", q).await
}

pub async fn create_order(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let actor = match auth_kind(&state, &Method::POST, &headers, "orders", true).await { Ok(a) => a, Err(r) => return r };
    let tid = &actor.tenant_id;
    let co = match load_company(&state.db, &state.auth, tid).await {
        Ok(c) => c,
        Err(e) => return AppErr::Internal(e).into_response("create_order_co"),
    };
    let metal = match check_metal_value(&co, body.get("metal").and_then(Value::as_str).unwrap_or("")) {
        Ok(m) => m,
        Err(e) => return e.into_response("create_order_metal"),
    };
    if order_text_long(&body) {
        return fail_resp(422, "The order's name or notes are too long; shorten them");
    }
    let cus_id = body.get("customerId").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let Some(party) = (match get_live_doc(&state, tid, "customers", &cus_id).await {
        Ok(v) => v,
        Err(e) => return e.into_response("create_order_cus"),
    }) else {
        return fail_resp(422, "Select a customer from this company");
    };
    party_in_metal(&state, tid, &cus_id, &metal).await;
    let raw_lines = body.get("lines").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
    let (lines, total, igst) = match price_order_or_invoice_lines(&state, &co, tid, "orders", &metal, &party, false, 0, raw_lines).await {
        Ok(v) => v,
        Err(e) => return e.into_response("create_order_lines"),
    };
    let date_raw = body.get("date").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let date = if date_raw.is_empty() { ist_today() } else { date_raw };
    let due = body.get("dueDate").and_then(Value::as_str).unwrap_or("").trim().to_string();
    if !valid_day(&date) || (!due.is_empty() && !valid_day(&due)) {
        return fail_resp(422, "Dates must use YYYY-MM-DD");
    }
    let id = new_uuid();
    let code = code_of("ORD", &id);
    let now = bson_now_ms();
    let otype = order_type(body.get("type").and_then(Value::as_str).unwrap_or(""));
    let mut doc = doc! {
        "_id": &id, "tid": tid, "code": &code, "c": metal_to_bson(&metal),
        "cus_id": &cus_id, "type": otype, "status": "open", "date": &date,
        "amt": total, "igst": igst, "lines": lines.into_iter().map(Bson::Document).collect::<Vec<_>>(),
        "c_at": now, "u_at": now,
    };
    set_s(&mut doc, "name", &title_words(body.get("name").and_then(Value::as_str).unwrap_or("")));
    set_s(&mut doc, "due", &due);
    set_s(&mut doc, "notes", body.get("notes").and_then(Value::as_str).unwrap_or(""));
    set_b(&mut doc, "rem", body.get("remind").and_then(Value::as_bool).unwrap_or(false));
    if let Err(e) = state.db.insert_doc(&state.db.main_db, "orders", &id, &doc).await {
        return AppErr::from(e).into_response("create_order");
    }
    sync_order_reminder(&state, tid, &doc).await;
    state.redis.index_record_search(tid, "orders", &id, &doc);
    state.redis.publish_changed(tid, "records", &tab_header(&headers), true);
    let names = load_name_maps(&state, tid, std::slice::from_ref(&doc)).await;
    spawn_audit(&state.db, &actor, "created orders", "orders", &id, &code, "POST", "/api/records/orders", None::<&Value>, Some(&record_to_json("orders", &doc, &names)));
    ok_val(StatusCode::CREATED, &format!("Order {code} saved"), record_to_json("orders", &doc, &names))
}

pub async fn update_order(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>, Json(body): Json<Value>) -> Response {
    let actor = match auth_kind(&state, &Method::PATCH, &headers, "orders", true).await { Ok(a) => a, Err(r) => return r };
    let tid = &actor.tenant_id;
    let Some(before) = (match get_live_doc(&state, tid, "orders", &id).await {
        Ok(v) => v,
        Err(e) => return e.into_response("update_order"),
    }) else {
        return fail_resp(404, "Record not found");
    };
    let cur_status = gstr(&before, "status");
    let new_status = body.get("status").and_then(Value::as_str).unwrap_or("").trim();
    // What the supplier accepted on AES stays as it is until both take the acceptance back; only the order's steps go on.
    if before.contains_key("aes_accept") && (new_status.is_empty() || new_status == cur_status || new_status == "cancelled") {
        return fail_resp(422, &accepted_on_aes(&before));
    }
    if order_text_long(&body) {
        return fail_resp(422, "The order's name or notes are too long; shorten them");
    }
    let now = bson_now_ms();
    let after = if !new_status.is_empty() && new_status != cur_status {
        let ok_move = match cur_status.as_str() {
            "open" => matches!(new_status, "in_progress" | "cancelled"),
            "in_progress" => matches!(new_status, "ready" | "cancelled"),
            "ready" => matches!(new_status, "completed" | "cancelled"),
            _ => false,
        };
        if !ok_move {
            return fail_resp(422, &format!("This order cannot move from {} to {}", cur_status.replace('_', " "), new_status.replace('_', " ")));
        }
        let mut next = before.clone();
        next.insert("status", new_status);
        next.insert("u_at", now);
        next
    } else {
        let co = match load_company(&state.db, &state.auth, tid).await {
            Ok(c) => c,
            Err(e) => return AppErr::Internal(e).into_response("update_order_co"),
        };
        let metal = metal_from_bson(&gstr(&before, "c"));
        let cus_id = body.get("customerId").and_then(Value::as_str).unwrap_or("").trim().to_string();
        let Some(party) = (match get_live_doc(&state, tid, "customers", &cus_id).await {
            Ok(v) => v,
            Err(e) => return e.into_response("update_order_cus"),
        }) else {
            return fail_resp(422, "Select a customer from this company");
        };
        party_in_metal(&state, tid, &cus_id, &metal).await;
        let raw_lines = body.get("lines").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
        let (lines, total, igst) = match price_order_or_invoice_lines(&state, &co, tid, "orders", &metal, &party, false, 0, raw_lines).await {
            Ok(v) => v,
            Err(e) => return e.into_response("update_order_lines"),
        };
        let date_in = body.get("date").and_then(Value::as_str).unwrap_or("").trim();
        let date = if date_in.is_empty() { gstr(&before, "date") } else { date_in.to_string() };
        let due = body.get("dueDate").and_then(Value::as_str).unwrap_or("").trim().to_string();
        if !valid_day(&date) || (!due.is_empty() && !valid_day(&due)) {
            return fail_resp(422, "Dates must use YYYY-MM-DD");
        }
        let mut next = before.clone();
        next.insert("cus_id", &cus_id);
        next.insert("type", order_type(body.get("type").and_then(Value::as_str).unwrap_or("")));
        set_s(&mut next, "name", &title_words(body.get("name").and_then(Value::as_str).unwrap_or("")));
        next.insert("date", &date);
        set_s(&mut next, "due", &due);
        set_s(&mut next, "notes", body.get("notes").and_then(Value::as_str).unwrap_or(""));
        set_b(&mut next, "rem", body.get("remind").and_then(Value::as_bool).unwrap_or(false));
        next.insert("amt", total);
        next.insert("igst", igst);
        next.insert("lines", lines.into_iter().map(Bson::Document).collect::<Vec<_>>());
        next.insert("u_at", now);
        // The business that reads the order on AES is that of its supplier now, not of the one before.
        if let Err(e) = share_again(tid, &mut next).await {
            return e.into_response("update_order_share");
        }
        next
    };
    // The order is written over the one read above alone: one invoiced, accepted or deleted meanwhile stays so.
    let after_c = after.clone();
    let rev = gdt_ms(&before, "u_at");
    match state.db.update_doc_with(&state.db.main_db, "orders", &id, |old| {
        Ok((is_live(old) && gdt_ms(old, "u_at") == rev).then(|| (after_c.clone(), ())))
    }).await {
        Ok(Some(_)) => {}
        Ok(None) => return fail_resp(409, "This order changed while you were editing it; open it again"),
        Err(e) => return AppErr::Internal(e).into_response("update_order"),
    }
    sync_order_reminder(&state, tid, &after).await;
    state.redis.index_record_search(tid, "orders", &id, &after);
    state.redis.publish_changed(tid, "records", &tab_header(&headers), true);
    let names = load_name_maps(&state, tid, &[before.clone(), after.clone()]).await;
    let code = gstr(&after, "code");
    spawn_audit(&state.db, &actor, "updated orders", "orders", &id, &code, "PATCH", &format!("/api/records/orders/{id}"), Some(&record_to_json("orders", &before, &names)), Some(&record_to_json("orders", &after, &names)));
    ok_val(StatusCode::OK, &format!("Order {code} updated"), record_to_json("orders", &after, &names))
}

/// order_text_long says whether an order's own words are longer than a record's may be (see records::validate_record).
fn order_text_long(body: &Value) -> bool {
    [("name", 160), ("notes", 2000)].iter().any(|(k, n)| body.get(*k).and_then(Value::as_str).is_some_and(|s| s.len() > *n))
}

/// accepted_on_aes is why an order its supplier accepted cannot change (record_ops::aes_locked says the same of bills).
fn accepted_on_aes(d: &Document) -> String {
    format!("{} is accepted by the business it was sent to on AES: take the acceptance back first (both businesses agree)", gstr(d, "code"))
}

/// share_again stamps an edited order with the business it reaches now (aes::share_order), or takes the stamp off.
async fn share_again(tid: &str, d: &mut Document) -> Result<(), AppErr> {
    let Some(a) = crate::general::live::app() else { return Ok(()) };
    let mut r: crate::mdl::Record = crate::m::from_doc(d.clone()).map_err(AppErr::Internal)?;
    r.kind = "orders".into();
    let internal = |e: crate::general::web::E| AppErr::Internal(anyhow::anyhow!("sharing an order: {e:?}"));
    crate::general::aes::share_order(&a, tid, &mut r).await.map_err(internal)?;
    let set = crate::m::to_doc(&r);
    for k in ["aes_to", "aes_at", "aes_add", "aes_rem"] {
        match set.get(k) {
            Some(v) => { d.insert(k, v.clone()); }
            None => { d.remove(k); }
        }
    }
    Ok(())
}

pub async fn delete_order(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let actor = match auth_kind(&state, &Method::DELETE, &headers, "orders", true).await { Ok(a) => a, Err(r) => return r };
    let tid = &actor.tenant_id;
    match get_live_doc(&state, tid, "orders", &id).await {
        Ok(Some(d)) if d.contains_key("aes_accept") => return fail_resp(422, &accepted_on_aes(&d)),
        Ok(_) => {}
        Err(e) => return e.into_response("delete_order"),
    }
    let now = bson_now_ms();
    let res = state.db.update_doc_with(&state.db.main_db, "orders", &id, |old| {
        if old.get_str("tid").ok() != Some(tid.as_str()) || !is_live(old) || old.contains_key("aes_accept") { return Ok(None); }
        let mut d = old.clone();
        d.insert("is_delete", true);
        d.insert("d_at", now);
        d.insert("d_by", &actor.user_id);
        d.insert("u_at", now);
        Ok(Some((d, ())))
    }).await;
    let Some((before, after, _)) = (match res { Ok(v) => v, Err(e) => return AppErr::Internal(e).into_response("delete_order") }) else {
        return fail_resp(404, "Record not found");
    };
    sync_order_reminder(&state, tid, &after).await;
    state.redis.index_record_search(tid, "orders", &id, &after);
    state.redis.publish_changed(tid, "records", &tab_header(&headers), true);
    let code = gstr(&after, "code");
    spawn_audit(&state.db, &actor, "deleted orders", "orders", &id, &format!("{code} · soft deleted"), "DELETE", &format!("/api/records/orders/{id}"), Some(&before), Some(&after));
    ok_val(StatusCode::OK, &format!("Order {code} deleted"), Value::Null)
}

/// Converted is an order made into an invoice: the order before and after, the invoice, the products whose stock moved,
/// and how many of the order's lines were taken.
struct Converted {
    order: Document,
    after: Document,
    invoice: Document,
    products: Vec<(String, Document)>,
    taken: usize,
}

/// POST /api/records/orders/{id}/convert issues an invoice from an order. With no body it invoices every line as
/// ordered. Convert to invoice (OrderConvert in the app) sends what was chosen on the way: {type, customerId, date,
/// dueDate, notes, noTax, lines (as the invoice form sends them), orderLines (the order's line numbers taken)}.
/// The invoiced lines leave the order; the lines not taken stay in it as they were, and the order stays open until
/// its last line is invoiced, when it completes.
pub async fn convert_order_to_invoice(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Option<Json<Value>>,
) -> Response {
    let actor = match auth_kind(&state, &Method::POST, &headers, "orders", true).await { Ok(a) => a, Err(r) => return r };
    if let Err(r) = require_write(&actor, "invoices") { return r; }
    if let Err(r) = enforce_plan(&actor, "invoices", &state.db, &state.redis, &state.auth).await { return r; }
    let tid = &actor.tenant_id;
    let body = body.map(|Json(v)| v).unwrap_or(Value::Null);
    let co = match load_company(&state.db, &state.auth, tid).await {
        Ok(c) => c,
        Err(e) => return AppErr::Internal(e).into_response("convert_order_co"),
    };
    let path = format!("/api/records/orders/{id}/convert");
    // The stock, racks, labels and balance the invoice moves, the invoice and the order's change land together, so an
    // order is never half invoiced, nor invoiced twice by two people at once.
    let done = match tx(|| convert_order(&state, &actor, &co, &id, &body, &path)).await {
        Ok(d) => d,
        Err(e) => return e.into_response("convert_order"),
    };
    let Converted { order, after, invoice, products, taken } = done;
    sync_order_reminder(&state, tid, &after).await;
    for (pid, p) in &products {
        state.redis.index_record_search(tid, "products", pid, p);
    }
    let inv_id = gstr(&invoice, "_id");
    let inv_code = gstr(&invoice, "code");
    state.redis.index_record_search(tid, "invoices", &inv_id, &invoice);
    state.redis.index_record_search(tid, "orders", &id, &after);
    state.redis.publish_changed(tid, "records", &tab_header(&headers), true);
    let names = load_name_maps(&state, tid, std::slice::from_ref(&invoice)).await;
    let inv_json = record_to_json("invoices", &invoice, &names);
    let lines = order.get_array("lines").map(Vec::len).unwrap_or(0);
    let partial = taken < lines;
    spawn_audit(&state.db, &actor, "created invoices", "invoices", &inv_id, &format!("{inv_code} · from {}", gstr(&order, "code")), "POST", &path, None::<&Value>, Some(&inv_json));
    spawn_audit(&state.db, &actor, if partial { "partially invoiced order" } else { "converted order" }, "orders", &id, &inv_code, "POST", &path, Some(&order), Some(&after));
    let who = if gstr(&invoice, "type") == "purchase" { "supplier" } else { "customer" };
    let msg = if partial {
        format!("Invoice {inv_code} issued for {taken} of {lines} lines; the other {} stay in order {}.", lines - taken, gstr(&order, "code"))
    } else {
        format!("Invoice {inv_code} issued. Stock and the {who} balance are posted, and order {} is completed.", gstr(&order, "code"))
    };
    ok_val(StatusCode::CREATED, &msg, inv_json)
}

/// convert_order makes the invoice and all it moves, inside convert_order_to_invoice's transaction.
async fn convert_order(state: &AppState, actor: &AuthedActor, co: &Company, id: &str, body: &Value, path: &str) -> Result<Converted, AppErr> {
    let tid = &actor.tenant_id;
    let Some(order) = get_live_doc(state, tid, "orders", id).await? else {
        return Err(AppErr::NotFound("Record not found".into()));
    };
    let st = gstr(&order, "status");
    if !matches!(st.as_str(), "open" | "in_progress" | "ready" | "completed") || !gstr(&order, "conv_id").is_empty() {
        return Err(AppErr::Biz(format!("Only an order not invoiced yet and not cancelled can be invoiced; this one is {}", st.replace('_', " "))));
    }
    let ord_lines: Vec<Document> = order.get_array("lines").ok().map(|a| a.iter().filter_map(Bson::as_document).cloned().collect()).unwrap_or_default();
    if ord_lines.is_empty() {
        return Err(AppErr::Biz("Add product lines before invoicing".into()));
    }
    // The order's lines this invoice takes: those named, else all of them.
    let mut picked: Vec<usize> = match body.get("orderLines").and_then(Value::as_array) {
        Some(a) => a.iter().filter_map(Value::as_u64).map(|x| x as usize).collect(),
        None => (0..ord_lines.len()).collect(),
    };
    picked.sort_unstable();
    picked.dedup();
    if picked.is_empty() || picked.iter().any(|&i| i >= ord_lines.len()) {
        return Err(AppErr::Biz("Choose the order's lines to invoice".into()));
    }
    let partial = picked.len() < ord_lines.len();
    // The rest of the order gets other lines and another total, which is not what the supplier accepted.
    if partial && order.contains_key("aes_accept") {
        return Err(AppErr::Biz(accepted_on_aes(&order)));
    }
    let cus_id = body.get("customerId").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(String::from).unwrap_or_else(|| gstr(&order, "cus_id"));
    let Some(party) = get_live_doc(state, tid, "customers", &cus_id).await? else {
        return Err(AppErr::Biz(format!("The customer of {} is deleted; edit it to choose another first", gstr(&order, "code"))));
    };
    let metal = metal_from_bson(&gstr(&order, "c"));
    let bill_type = match body.get("type").and_then(Value::as_str) {
        Some("purchase") => "purchase",
        Some("sales") => "sales",
        _ => if gstr(&order, "type") == "purchase" { "purchase" } else { "sales" },
    };
    let no_tax = body.get("noTax").and_then(Value::as_bool).unwrap_or(gbool(&order, "no_tax"));
    let date = body.get("date").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(String::from).unwrap_or_else(ist_today);
    let due = body.get("dueDate").and_then(Value::as_str).unwrap_or("").trim().to_string();
    if !valid_day(&date) || (!due.is_empty() && (!valid_day(&due) || due < date)) {
        return Err(AppErr::Biz("Dates must use YYYY-MM-DD, and the due date cannot be before the bill date".into()));
    }
    let notes = body.get("notes").and_then(Value::as_str).map(String::from).unwrap_or_else(|| gstr(&order, "notes"));
    if notes.len() > 2000 {
        return Err(AppErr::Biz("One or more fields are too long".into()));
    }
    // An order line as the invoice form would send it, for lines invoiced as ordered and for the lines left.
    let raw_of = |ln: &Document| -> Value {
        let bags: Vec<Value> = ln.get_array("bags").ok().map(|bs| {
            bs.iter().filter_map(Bson::as_document).map(|b| json!({ "count": gi64(b, "cnt"), "bagWeightMg": gi64(b, "bag_wt") })).collect()
        }).unwrap_or_default();
        json!({
            "productId": gstr(ln, "pro_id"), "description": gstr(ln, "desc"), "hsn": gstr(ln, "hsn"),
            "touchBps": gi64(ln, "touch"), "weightMg": gi64(ln, "wt"), "bags": bags, "wastageBps": gi64(ln, "wst"),
            "rateType": gstr(ln, "rate_t"), "pieces": gi64(ln, "pcs"), "ratePaise": gi64(ln, "rate"), "rateMilli": gi64(ln, "rate_m"),
            "taxBps": gi64(ln, "tax"), "rackId": gstr(ln, "rac_id"), "stockTouchBps": gi64(ln, "s_touch"), "tag": gstr(ln, "tag"),
            "label": gstr(ln, "lbl"), "note": gstr(ln, "note"), "touchToBps": gi64(ln, "t_to"),
            "lowFor": ln.get_array("low").ok().map(|a| a.iter().filter_map(Bson::as_str).map(String::from).collect::<Vec<_>>()).unwrap_or_default(),
        })
    };
    let raw_lines: Vec<Value> = match body.get("lines").and_then(Value::as_array).filter(|a| !a.is_empty()) {
        Some(a) => a.clone(),
        None => picked.iter().map(|&i| raw_of(&ord_lines[i])).collect(),
    };
    let (lines, total, igst) = price_order_or_invoice_lines(state, co, tid, "invoices", &metal, &party, no_tax, 0, &raw_lines).await?;
    // The lines the order keeps, priced again as the order's own (its party, its tax).
    let left: Vec<Value> = (0..ord_lines.len()).filter(|i| !picked.contains(i)).map(|i| raw_of(&ord_lines[i])).collect();
    let kept = if partial {
        let o_party = if gstr(&order, "cus_id") == cus_id { Some(party.clone()) } else { get_live_doc(state, tid, "customers", &gstr(&order, "cus_id")).await? };
        let Some(o_party) = o_party else { return Err(AppErr::Biz("The order's customer is deleted; edit the order first".into())) };
        Some(price_order_or_invoice_lines(state, co, tid, "orders", &metal, &o_party, gbool(&order, "no_tax"), 0, &left).await?)
    } else {
        None
    };
    let sign = invoice_sign(bill_type);
    let imitation = co.is_imitation(&metal);
    let inv_id = new_uuid();
    let inv_code = code_of("INV", &inv_id);
    let mut total_fine = 0i64;
    let mut products: Vec<(String, Document)> = Vec::new();
    for ln in &lines {
        total_fine += gi64(ln, "fine");
        let pid = gstr(ln, "pro_id");
        if pid.is_empty() { continue; }
        let net = if gi64(ln, "net") == 0 && !imitation { gi64(ln, "wt") } else { gi64(ln, "net") };
        let pcs = if imitation { gi64(ln, "pcs") } else { 0 };
        let touch = touch_of_line(ln);
        let Some((_, after_prod)) = move_stock(state, tid, &pid, touch, -sign * net, -sign * pcs).await? else {
            return Err(AppErr::Biz(format!("Insufficient stock for {}{}", gstr(ln, "desc"), touch_at(touch))));
        };
        let rid = gstr(ln, "rac_id");
        if !rid.is_empty() {
            if let Some(rack) = get_live_doc(state, tid, "racks", &rid).await? {
                let (use_wt, use_pcs) = rack_holds(&rack, imitation);
                let r_net = if use_wt { -sign * net } else { 0 };
                let mut r_pcs = if use_pcs { -sign * gi64(ln, "pcs") } else { 0 };
                let (hw, hp) = held_on_rack(&rack, &pid, touch);
                if !imitation && r_pcs < 0 { r_pcs = -(-r_pcs).min(hp); }
                // A sale takes no more off the rack than it holds; the rest of the stock left the racks already.
                let r_net = if r_net < 0 { -(-r_net).min(hw) } else { r_net };
                if r_net != 0 || r_pcs != 0 {
                    let mode = if r_net > 0 || r_pcs > 0 { Fill::Raise } else { Fill::Keep };
                    move_rack(state, actor, &rid, &pid, touch, r_net, r_pcs, &format!("{inv_code} · {}", gstr(&after_prod, "code")), path, mode).await?;
                }
            }
        }
        if sign > 0 {
            trim_racks(state, actor, &after_prod, touch, &format!("{inv_code} · {}", gstr(&after_prod, "code")), path).await?;
        }
        products.push((pid, after_prod));
    }
    if sign > 0 { consume_product_labels(state, tid, &lines).await; }
    let bal = post_balance(state, actor, &cus_id, &format!("{inv_code} · {bill_type}"), &metal, sign * total, sign * total_fine, path).await?;
    let now = bson_now_ms();
    let mut inv_doc = doc! {
        "_id": &inv_id, "tid": tid, "code": &inv_code, "c": metal_to_bson(&metal),
        "cus_id": &cus_id, "type": bill_type, "status": "issued", "date": &date,
        "amt": total, "igst": igst, "no_tax": no_tax, "bal": bal,
        "lines": lines.into_iter().map(Bson::Document).collect::<Vec<_>>(),
        "c_at": now, "u_at": now,
    };
    set_s(&mut inv_doc, "notes", notes.trim());
    set_s(&mut inv_doc, "due", &due);
    state.db.insert_doc(&state.db.main_db, "invoices", &inv_id, &inv_doc).await?;
    let mut after_ord = order.clone();
    // The order remembers every invoice that took its lines, so its page can list them.
    let mut invs: Vec<Bson> = order.get_array("invs").cloned().unwrap_or_default();
    invs.push(Bson::String(inv_id.clone()));
    after_ord.insert("invs", invs);
    if let Some((left_lines, left_total, left_igst)) = kept {
        after_ord.insert("lines", left_lines.into_iter().map(Bson::Document).collect::<Vec<_>>());
        after_ord.insert("amt", left_total);
        after_ord.insert("igst", left_igst);
    } else {
        after_ord.insert("status", "completed");
        after_ord.insert("conv_id", &inv_id);
    }
    after_ord.insert("u_at", now);
    state.db.update_doc_with(&state.db.main_db, "orders", id, |_| Ok(Some((after_ord.clone(), ())))).await?;
    Ok(Converted { order, after: after_ord, invoice: inv_doc, products, taken: picked.len() })
}
