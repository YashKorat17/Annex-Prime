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
use crate::handlers::AppState;
use crate::labels::{consume_product_labels, valid_label_tag};
use crate::models::{metal_from_bson, metal_to_bson, Company};
use crate::ops::{
    bson_now_ms, code_of, half_away, ist_today, new_uuid, ok_val, qty_label, rev_of,
    round_fine, spawn_audit, title_words, touch_label, valid_day, AppErr, MAX_MONEY, MAX_WEIGHT,
};
use crate::reminders::{sync_reminder, ReminderLink};

const MAX_KEYSET_PAGE: usize = 2000;
pub(crate) const DEFAULT_LIST_LIMIT: i64 = 50;
pub(crate) const MAX_LIST_LIMIT: i64 = 500;
const SYNC_OVERLAP_MS: i64 = 30_000;
const MAX_DELTA: usize = 1000;

#[inline] pub fn gi64(d: &Document, k: &str) -> i64 {
    d.get_i64(k).or_else(|_| d.get_i32(k).map(i64::from)).or_else(|_| d.get_f64(k).map(|f| f as i64)).unwrap_or(0)
}
#[inline] pub fn gstr(d: &Document, k: &str) -> String { d.get_str(k).unwrap_or_default().to_string() }
#[inline] pub fn gbool(d: &Document, k: &str) -> bool { d.get_bool(k).unwrap_or(false) }
#[inline] pub fn gdt_ms(d: &Document, k: &str) -> i64 { d.get_datetime(k).ok().map(|t| t.timestamp_millis()).unwrap_or(0) }
#[inline] pub(crate) fn is_live(d: &Document) -> bool { !gbool(d, "is_delete") && !gbool(d, "is_settle") }
#[inline] pub fn set_s(d: &mut Document, k: &str, v: &str) { if v.is_empty() { d.remove(k); } else { d.insert(k, v); } }
#[inline] pub fn set_i(d: &mut Document, k: &str, v: i64) { if v == 0 { d.remove(k); } else { d.insert(k, v); } }
#[inline] pub fn set_b(d: &mut Document, k: &str, v: bool) { if v { d.insert(k, true); } else { d.remove(k); } }

pub fn bson_dt_rfc(d: &Document, k: &str) -> Option<String> {
    d.get_datetime(k)
        .ok()
        .and_then(|t| DateTime::from_timestamp_millis(t.timestamp_millis()))
        .map(|dt| dt.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
}

fn kind_feature(kind: &str) -> &'static str {
    match kind {
        "invoices" => "invoices",
        "retail" => "retail",
        "estimates" => "estimates",
        "payments" => "payments",
        "orders" => "orders",
        "racks" => "racks",
        "expenses" => "expenses",
        "employees" | "works" | "wages" => "work",
        _ => "",
    }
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
fn touch_at(bps: i64) -> String {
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

pub(crate) fn invoice_sign(t: &str) -> i64 {
    match t {
        "" | "sales" | "retail" | "purchase_return" => 1,
        "purchase" | "sales_return" => -1,
        _ => 0,
    }
}

fn type_of(t: &str) -> &str {
    if t.is_empty() { "sales" } else { t }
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

fn get_metal_i64(d: &Document, prefix: &str, metal: &str) -> i64 {
    match metal {
        "Gold" => gi64(d, &format!("{prefix}fg")),
        "Silver" => gi64(d, &format!("{prefix}fs")),
        other => d.get_document(&format!("{prefix}fx")).ok().map(|m| gi64(m, other)).unwrap_or(0),
    }
}

fn add_metal_i64(d: &mut Document, prefix: &str, metal: &str, delta: i64) -> i64 {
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

fn add_closing_amount_metal(d: &mut Document, metal: &str, delta: i64) -> i64 {
    let mut ax = d.get_document("cl_ax").cloned().unwrap_or_default();
    let nv = gi64(&ax, metal) + delta;
    if nv == 0 { ax.remove(metal); } else { ax.insert(metal, nv); }
    if ax.is_empty() { d.remove("cl_ax"); } else { d.insert("cl_ax", ax); }
    nv
}

pub(crate) fn group_path(raw: &str) -> String {
    raw.split('/')
        .map(|s| title_words(s.trim()))
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" / ")
}

pub(crate) fn phone_keys_of(phones: &[String]) -> Vec<Bson> {
    let mut out = Vec::new();
    let mut seen = FxHashSet::default();
    for raw in phones {
        let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
        if digits.len() >= 10 {
            let k = digits[digits.len() - 10..].to_string();
            if seen.insert(k.clone()) {
                out.push(Bson::String(k));
            }
        }
    }
    out
}

pub(crate) fn clean_i64_map(val: Option<&Value>) -> Option<Document> {
    let obj = val?.as_object()?;
    let mut d = Document::new();
    for (k, v) in obj {
        let key = k.trim();
        let n = v.as_i64().unwrap_or(0);
        if !key.is_empty() && n != 0 {
            d.insert(key, n);
        }
    }
    (!d.is_empty()).then_some(d)
}

pub(crate) fn json_to_bson_doc(obj: &Map<String, Value>) -> Document {
    let mut d = Document::new();
    for (k, v) in obj {
        if let Ok(b) = Bson::try_from(v.clone()) {
            d.insert(k.clone(), b);
        }
    }
    d
}

pub(crate) fn bson_doc_to_json_clean(d: &Document) -> Value {
    serde_json::to_value(d).unwrap_or(Value::Null)
}

fn push_str_arr(m: &mut Map<String, Value>, d: &Document, jk: &str, bk: &str) {
    if let Ok(arr) = d.get_array(bk) {
        let xs: Vec<String> = arr.iter().filter_map(Bson::as_str).map(String::from).collect();
        if !xs.is_empty() { m.insert(jk.into(), json!(xs)); }
    }
}

fn push_i64_map(m: &mut Map<String, Value>, d: &Document, jk: &str, bk: &str) {
    if let Ok(sub) = d.get_document(bk) {
        if !sub.is_empty() {
            let j = bson_map_i64_json(sub);
            if j.as_object().is_some_and(|o| !o.is_empty()) { m.insert(jk.into(), j); }
        }
    }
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

fn sync_cursor() -> i64 { Utc::now().timestamp_millis() - SYNC_OVERLAP_MS }

fn page_cursor(d: &Document) -> String {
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
    if let Ok(rows) = state.db.batch_get_docs(&state.db.main_ks, col, &keys).await {
        for (_, raw, _) in rows {
            if let Ok(d) = bson::from_slice::<Document>(&raw) {
                if d.get_str("tid").ok() == Some(tid) {
                    out.insert(gstr(&d, "_id"), gstr(&d, "name"));
                }
            }
        }
    }
    out
}

pub async fn load_name_maps(state: &AppState, tid: &str, docs: &[Document]) -> NameMaps {
    let (mut c_ids, mut p_ids, mut r_ids, mut e_ids) = (FxHashSet::default(), FxHashSet::default(), FxHashSet::default(), FxHashSet::default());
    for d in docs {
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
    let (customers, products, racks, employees) = tokio::join!(
        batch_names(state, tid, "customers", c_ids),
        batch_names(state, tid, "products", p_ids),
        batch_names(state, tid, "racks", r_ids),
        batch_names(state, tid, "employees", e_ids),
    );
    NameMaps { customers, products, racks, employees }
}

fn bson_map_i64_json(d: &Document) -> Value {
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

    for (jk, bk) in [
        ("code", "code"), ("name", "name"), ("businessName", "bus_n"), ("email", "email"),
        ("address", "addr"), ("city", "city"), ("state", "state"), ("gstin", "gstin"),
        ("username", "uname"), ("aesOk", "aes_ok"), ("partyType", "p_type"), ("aesNo", "aes_no"),
        ("category", "cat"), ("group", "grp"), ("purity", "purity"), ("hsn", "hsn"),
        ("qrCode", "qr"), ("notes", "notes"), ("status", "status"), ("date", "date"),
        ("dueDate", "due"), ("method", "method"), ("type", "type"), ("direction", "dir"),
        ("invoiceId", "inv_id"), ("paymentId", "pay_id"), ("meltId", "melt_id"),
        ("reminderId", "rem_id"), ("convertedId", "conv_id"), ("webOrderId", "web_ord"),
        ("rackQty", "r_qty"), ("soldIn", "sold"), ("rangeType", "rng_t"),
        ("templateId", "tpl_id"), ("employeeType", "e_type"), ("affiliateId", "aff_id"),
        ("affiliateSource", "aff_src"), ("doneDate", "dn_d"),
        ("processId", "prc_id"), ("processProductId", "prc_pro"), ("processCustomerId", "prc_cus"),
        ("processChargeSettled", "prc_c_stl"),
        ("aesTo", "aes_to"), ("aesName", "aes_tn"), ("aesConverted", "aes_cv"),
        ("aesFrom", "aes_from"), ("aesFrom", "aes_fr"), ("aesFromName", "aes_fn"),
        ("aesStatus", "aes_st"),
    ] {
        if jk == "aesFrom" && m.contains_key("aesFrom") { continue; }
        push_s(&mut m, jk, bk);
    }
    for (jk, bk) in [
        ("openingPaise", "op_amt"), ("closingPaise", "cl_amt"),
        ("openingFineGoldMg", "op_fg"), ("openingFineSilverMg", "op_fs"),
        ("closingFineGoldMg", "cl_fg"), ("closingFineSilverMg", "cl_fs"),
        ("creditLimitPaise", "cr_lim"), ("debitLimitPaise", "dr_lim"),
        ("saleRatePaise", "s_rate"), ("purchaseRatePaise", "p_rate"),
        ("saleWastageBps", "s_wst"), ("purchaseWastageBps", "p_wst"),
        ("profitSaleRatePaise", "pf_s_rate"), ("profitPurchaseRatePaise", "pf_p_rate"),
        ("profitSaleWastageBps", "pf_s_wst"), ("profitPurchaseWastageBps", "pf_p_wst"),
        ("boxWeightMg", "box_wt"), ("minTouchBps", "min_t"), ("maxTouchBps", "max_t"),
        ("weightMg", "wt"), ("bookMg", "book_wt"), ("minStockMg", "min_wt"),
        ("returnMg", "ret_wt"), ("netMg", "net"),
        ("affInvoiceBps", "a_inv"), ("affiliateBps", "aff_bps"), ("affiliatePaise", "aff_amt"),
        ("processCustomerAmountPaise", "prc_c_amt"),
        ("processGramRatePaise", "prc_g_rate"), ("processGramRateMilli", "prc_g_rate_m"),
        ("processPieces", "prc_pcs"), ("processPieceRatePaise", "prc_p_rate"),
        ("processPieceRateMilli", "prc_p_rate_m"),
        ("ratePaise", "rate"), ("rateMilli", "rate_m"),
        ("amountPaise", "amt"), ("paidPaise", "paid"), ("taxBps", "tax"),
        ("discountPaise", "disc"), ("returnPaise", "ret"),
        ("fineMg", "fine"), ("cutFineMg", "cut_fine"), ("cutPaise", "cut_amt"),
        ("settledDocs", "stl_n"),
    ] {
        push_i(&mut m, jk, bk);
    }
    for (jk, bk) in [
        ("box", "box"), ("noTax", "no_tax"), ("igst", "igst"), ("remind", "rem"),
        ("onProfile", "on_prof"), ("taxByPrice", "tax_bp"), ("removeStock", "rm_stk"),
        ("open", "open"), ("processOwn", "prc_own"),
    ] {
        push_b(&mut m, jk, bk);
    }

    // Legacy fallback if a record stored amount under "total" instead of "amt".
    if !m.contains_key("amountPaise") && gi64(d, "total") != 0 {
        m.insert("amountPaise".into(), json!(gi64(d, "total")));
    }

    let c = gstr(d, "c");
    if !c.is_empty() { m.insert("metal".into(), json!(metal_from_bson(&c))); }
    if let Ok(arr) = d.get_array("cs") {
        let ms: Vec<String> = arr.iter().filter_map(Bson::as_str).map(metal_from_bson).filter(|s| !s.is_empty()).collect();
        if !ms.is_empty() { m.insert("metals".into(), json!(ms)); }
    }
    push_str_arr(&mut m, d, "phones", "phones");
    push_str_arr(&mut m, d, "images", "imgs");
    push_str_arr(&mut m, d, "templateIds", "tpl_ids");

    push_i64_map(&mut m, d, "openingFine", "op_fx");
    push_i64_map(&mut m, d, "closingFine", "cl_fx");
    push_i64_map(&mut m, d, "openingAmounts", "op_ax");
    push_i64_map(&mut m, d, "closingAmounts", "cl_ax");
    push_i64_map(&mut m, d, "creditFineMg", "cr_fine");
    push_i64_map(&mut m, d, "debitFineMg", "dr_fine");

    let cus_id = gstr(d, "cus_id");
    if !cus_id.is_empty() {
        m.insert("customerId".into(), json!(cus_id));
        let cname = if matches!(kind, "works" | "wages") || (kind == "settlements" && gstr(d, "type") == "employees") {
            names.employees.get(&cus_id).cloned()
        } else {
            names.customers.get(&cus_id).cloned()
        };
        if let Some(cn) = cname.filter(|s| !s.is_empty()) {
            m.insert("customerName".into(), json!(cn));
        }
    }

    if let Ok(arr) = d.get_array("stk") {
        let stocks: Vec<Value> = arr.iter().filter_map(Bson::as_document).map(|s| {
            let mut sm = Map::new();
            sm.insert("touchBps".into(), json!(gi64(s, "touch")));
            if gi64(s, "wt") != 0 { sm.insert("weightMg".into(), json!(gi64(s, "wt"))); }
            if gi64(s, "pcs") != 0 { sm.insert("pieces".into(), json!(gi64(s, "pcs"))); }
            if let Some(at) = bson_dt_rfc(s, "at") { sm.insert("addedAt".into(), json!(at)); }
            Value::Object(sm)
        }).collect();
        if !stocks.is_empty() { m.insert("stocks".into(), Value::Array(stocks)); }
    }

    if let Ok(arr) = d.get_array("r_items") {
        let items: Vec<Value> = arr.iter().filter_map(Bson::as_document).map(|it| {
            let pid = gstr(it, "pro_id");
            let mut im = Map::new();
            im.insert("productId".into(), json!(pid));
            im.insert("productName".into(), json!(names.products.get(&pid).cloned().unwrap_or_default()));
            im.insert("touchBps".into(), json!(gi64(it, "touch")));
            if gi64(it, "wt") != 0 { im.insert("weightMg".into(), json!(gi64(it, "wt"))); }
            if gi64(it, "pcs") != 0 { im.insert("pieces".into(), json!(gi64(it, "pcs"))); }
            Value::Object(im)
        }).collect();
        if !items.is_empty() { m.insert("rackItems".into(), Value::Array(items)); }
    }

    if let Ok(arr) = d.get_array("w_rng") {
        let rs: Vec<Value> = arr.iter().filter_map(Bson::as_document).map(|r| {
            let mut rm = json!({ "id": gstr(r, "id"), "minMg": gi64(r, "min_wt"), "maxMg": gi64(r, "max_wt") });
            let o = rm.as_object_mut().unwrap();
            if !gstr(r, "name").is_empty() { o.insert("name".into(), json!(gstr(r, "name"))); }
            if !gstr(r, "size").is_empty() { o.insert("size".into(), json!(gstr(r, "size"))); }
            push_str_arr(o, r, "sizes", "sizes");
            rm
        }).collect();
        if !rs.is_empty() { m.insert("weightRanges".into(), Value::Array(rs)); }
    }

    if let Ok(sell) = d.get_document("sell") { m.insert("sell".into(), bson_doc_to_json_clean(sell)); }
    if let Ok(rtl) = d.get_document("rtl") {
        let mut ro = json!({ "wastageBps": gi64(rtl, "wst"), "ratePaise": gi64(rtl, "rate"), "unit": gstr(rtl, "u") });
        let o = ro.as_object_mut().unwrap();
        if gi64(rtl, "rate_m") != 0 { o.insert("rateMilli".into(), json!(gi64(rtl, "rate_m"))); }
        let vars: Vec<Value> = rtl.get_array("vars").ok().map(|a| a.iter().filter_map(Bson::as_document).map(|v| {
            let mut vo = json!({ "id": gstr(v, "id"), "name": gstr(v, "name"), "wastageBps": gi64(v, "wst"), "ratePaise": gi64(v, "rate"), "unit": gstr(v, "u"), "weightMg": gi64(v, "wt") });
            if gi64(v, "rate_m") != 0 { vo.as_object_mut().unwrap().insert("rateMilli".into(), json!(gi64(v, "rate_m"))); }
            vo
        }).collect()).unwrap_or_default();
        o.insert("variants".into(), Value::Array(vars));
        m.insert("retail".into(), ro);
    }

    if let Ok(arr) = d.get_array("a_wks") {
        let rules: Vec<Value> = arr.iter().filter_map(Bson::as_document).map(|a| {
            json!({ "templateId": gstr(a, "tpl"), "mode": gstr(a, "mode"), "value": gi64(a, "v") })
        }).collect();
        if !rules.is_empty() { m.insert("affWorks".into(), Value::Array(rules)); }
    }
    if let Ok(arr) = d.get_array("w_pcs") {
        let pcs: Vec<Value> = arr.iter().filter_map(Bson::as_document).map(|p| {
            let mut po = json!({ "name": gstr(p, "name"), "pieces": gi64(p, "pcs"), "ratePaise": gi64(p, "rate"), "amountPaise": gi64(p, "amt") });
            let o = po.as_object_mut().unwrap();
            if gi64(p, "rate_m") != 0 { o.insert("rateMilli".into(), json!(gi64(p, "rate_m"))); }
            if gi64(p, "c_rate") != 0 { o.insert("customerRatePaise".into(), json!(gi64(p, "c_rate"))); }
            if gi64(p, "c_rate_m") != 0 { o.insert("customerRateMilli".into(), json!(gi64(p, "c_rate_m"))); }
            po
        }).collect();
        if !pcs.is_empty() { m.insert("pieceRows".into(), Value::Array(pcs)); }
    }
    if let Ok(arr) = d.get_array("w_items") {
        let items: Vec<Value> = arr.iter().filter_map(Bson::as_document).map(|it| {
            let mut io = json!({ "name": gstr(it, "name"), "weightMg": gi64(it, "wt"), "touchBps": gi64(it, "touch") });
            let o = io.as_object_mut().unwrap();
            if !gstr(it, "pro_id").is_empty() { o.insert("productId".into(), json!(gstr(it, "pro_id"))); }
            if gi64(it, "ret") != 0 { o.insert("returnMg".into(), json!(gi64(it, "ret"))); }
            if gbool(it, "hret") { o.insert("hasReturn".into(), json!(true)); }
            if !gstr(it, "rsn").is_empty() { o.insert("reason".into(), json!(gstr(it, "rsn"))); }
            io
        }).collect();
        if !items.is_empty() { m.insert("workItems".into(), Value::Array(items)); }
    }
    if let Ok(arr) = d.get_array("prc") {
        let prcs: Vec<Value> = arr.iter().filter_map(Bson::as_document).map(process_doc_to_json).collect();
        if !prcs.is_empty() { m.insert("processes".into(), Value::Array(prcs)); }
    }
    if let Ok(arr) = d.get_array("mgn") {
        let mgns: Vec<Value> = arr.iter().filter_map(Bson::as_document).map(marginer_doc_to_json).collect();
        if !mgns.is_empty() { m.insert("marginers".into(), Value::Array(mgns)); }
    }
    if let Ok(arr) = d.get_array("e_cst") {
        let csts: Vec<Value> = arr.iter().filter_map(Bson::as_document).map(empcost_doc_to_json).collect();
        if !csts.is_empty() { m.insert("employeeCosts".into(), Value::Array(csts)); }
    }
    if let Ok(arr) = d.get_array("parts") {
        let parts: Vec<Value> = arr.iter().filter_map(Bson::as_document).map(|p| {
            let mut po = json!({ "mode": gstr(p, "mode"), "amountPaise": gi64(p, "amt"), "method": gstr(p, "method"), "fineMg": gi64(p, "fine"), "ratePaise": gi64(p, "rate") });
            let o = po.as_object_mut().unwrap();
            if gi64(p, "rate_m") != 0 { o.insert("rateMilli".into(), json!(gi64(p, "rate_m"))); }
            if gi64(p, "rate_kg") != 0 { o.insert("rateKgPaise".into(), json!(gi64(p, "rate_kg"))); }
            if gi64(p, "wt") != 0 { o.insert("weightMg".into(), json!(gi64(p, "wt"))); }
            if gi64(p, "touch") != 0 { o.insert("touchBps".into(), json!(gi64(p, "touch"))); }
            po
        }).collect();
        if !parts.is_empty() { m.insert("parts".into(), Value::Array(parts)); }
    }
    if let Ok(arr) = d.get_array("cash") {
        let notes: Vec<Value> = arr.iter().filter_map(Bson::as_document).map(|n| json!({ "valuePaise": gi64(n, "v"), "count": gi64(n, "n") })).collect();
        if !notes.is_empty() { m.insert("cash".into(), Value::Array(notes)); }
    }
    if let Ok(arr) = d.get_array("cmts") {
        let cs: Vec<Value> = arr.iter().filter_map(Bson::as_document).map(|c| {
            json!({ "id": gstr(c, "id"), "text": gstr(c, "text"), "by": gstr(c, "by"), "at": bson_dt_rfc(c, "at") })
        }).collect();
        if !cs.is_empty() { m.insert("comments".into(), Value::Array(cs)); }
    }
    if let Ok(arr) = d.get_array("pays") {
        let ps: Vec<Value> = arr.iter().filter_map(Bson::as_document).map(|p| {
            let mut po = json!({ "id": gstr(p, "id"), "amountPaise": gi64(p, "amt"), "method": if gstr(p, "method").is_empty() { gstr(p, "m") } else { gstr(p, "method") }, "date": gstr(p, "date") });
            let o = po.as_object_mut().unwrap();
            if !gstr(p, "by").is_empty() { o.insert("by".into(), json!(gstr(p, "by"))); }
            if let Some(at) = bson_dt_rfc(p, "at") { o.insert("at".into(), json!(at)); }
            if !gstr(p, "notes").is_empty() { o.insert("notes".into(), json!(gstr(p, "notes"))); }
            po
        }).collect();
        if !ps.is_empty() { m.insert("pays".into(), Value::Array(ps)); }
    }
    if let Some(at) = bson_dt_rfc(d, "aes_add") { m.insert("aesAdded".into(), json!(at)); }
    if let Ok(acc) = d.get_document("aes_accept") { m.insert("aesAccept".into(), bson_doc_to_json_clean(acc)); }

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
                "productId": pid, "description": desc, "hsn": gstr(ln, "hsn"),
                "metal": metal_from_bson(&gstr(ln, "c")), "touchBps": gi64(ln, "touch"),
                "weightMg": gi64(ln, "wt"), "bags": bags, "bagCount": gi64(ln, "bag_c"),
                "bagWeightMg": gi64(ln, "bag_wt"), "netWeightMg": gi64(ln, "net"),
                "wastageBps": gi64(ln, "wst"), "fineMg": gi64(ln, "fine"),
                "rateType": gstr(ln, "rate_t"), "pieces": gi64(ln, "pcs"),
                "ratePaise": gi64(ln, "rate"), "taxBps": gi64(ln, "tax"),
                "amountPaise": gi64(ln, "amt"), "taxPaise": gi64(ln, "tax_amt"),
                "rackId": rid, "rackName": rname,
            });
            let lo = lm.as_object_mut().unwrap();
            if gi64(ln, "rate_m") != 0 { lo.insert("rateMilli".into(), json!(gi64(ln, "rate_m"))); }
            if gi64(ln, "s_touch") != 0 { lo.insert("stockTouchBps".into(), json!(gi64(ln, "s_touch"))); }
            if gi64(ln, "f_rate") != 0 { lo.insert("fineRatePaise".into(), json!(gi64(ln, "f_rate"))); }
            if gi64(ln, "f_rate_m") != 0 { lo.insert("fineRateMilli".into(), json!(gi64(ln, "f_rate_m"))); }
            if !gstr(ln, "r_u").is_empty() { lo.insert("retailUnit".into(), json!(gstr(ln, "r_u"))); }
            if gi64(ln, "t_to") != 0 { lo.insert("touchToBps".into(), json!(gi64(ln, "t_to"))); }
            if gi64(ln, "disc") != 0 { lo.insert("discountPaise".into(), json!(gi64(ln, "disc"))); }
            if !gstr(ln, "lbl").is_empty() { lo.insert("label".into(), json!(gstr(ln, "lbl"))); }
            if !gstr(ln, "note").is_empty() { lo.insert("note".into(), json!(gstr(ln, "note"))); }
            push_str_arr(lo, ln, "lowFor", "low");
            if !gstr(ln, "tag").is_empty() { lo.insert("tag".into(), json!(gstr(ln, "tag"))); }
            push_str_arr(lo, ln, "tags", "tags");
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

    let rev = rev_of(&id, gdt_ms(d, "u_at"));
    if !rev.is_empty() { m.insert("rev".into(), json!(rev)); }
    Value::Object(m)
}

fn marginer_doc_to_json(d: &Document) -> Value {
    let groups: Vec<Value> = d.get_array("grps").ok().map(|gs| gs.iter().filter_map(Bson::as_document).map(|g| {
        let lines: Vec<Value> = g.get_array("lines").ok().map(|ls| ls.iter().filter_map(Bson::as_document).map(|l| {
            let mut lm = json!({
                "id": gstr(l, "id"), "kind": gstr(l, "kind"), "name": gstr(l, "name"),
                "pieces": gi64(l, "pcs"), "qty": gi64(l, "qty"), "unit": gstr(l, "unit"),
                "ratePaise": gi64(l, "rate"), "creditPaise": gi64(l, "cr_rate"), "days": gi64(l, "days"),
            });
            let o = lm.as_object_mut().unwrap();
            if gi64(l, "rate_m") != 0 { o.insert("rateMilli".into(), json!(gi64(l, "rate_m"))); }
            if gi64(l, "cr_rate_m") != 0 { o.insert("creditMilli".into(), json!(gi64(l, "cr_rate_m"))); }
            lm
        }).collect()).unwrap_or_default();
        json!({ "id": gstr(g, "id"), "name": gstr(g, "name"), "lines": lines })
    }).collect()).unwrap_or_default();
    json!({
        "id": gstr(d, "id"), "name": gstr(d, "name"), "primary": gbool(d, "main"),
        "groups": groups, "materialPaise": gi64(d, "mat"), "otherPaise": gi64(d, "oth"),
        "cashMarginBps": gi64(d, "cash"), "debitMarginBps": gi64(d, "debit"),
        "gstBps": gi64(d, "gst"), "piecesPerKg": gi64(d, "pcs_kg"),
        "notes": gstr(d, "notes"), "updatedAt": bson_dt_rfc(d, "u_at"),
    })
}

fn empcost_doc_to_json(d: &Document) -> Value {
    let costs: Vec<Value> = d.get_array("costs").ok().map(|cs| cs.iter().filter_map(Bson::as_document).map(|c| {
        json!({ "id": gstr(c, "id"), "name": gstr(c, "name"), "amountPaise": gi64(c, "amt"), "per": gstr(c, "per") })
    }).collect()).unwrap_or_default();
    let outs: Vec<Value> = d.get_array("outs").ok().map(|os| os.iter().filter_map(Bson::as_document).map(|o| {
        let mut om = json!({
            "id": gstr(o, "id"), "name": gstr(o, "name"), "templateId": gstr(o, "tpl"),
            "unit": gstr(o, "unit"), "qty": gi64(o, "qty"), "shareBps": gi64(o, "share"),
            "payPaise": gi64(o, "pay"), "chargePaise": gi64(o, "chg"),
        });
        let m = om.as_object_mut().unwrap();
        if gi64(o, "pay_m") != 0 { m.insert("payMilli".into(), json!(gi64(o, "pay_m"))); }
        if gi64(o, "chg_m") != 0 { m.insert("chargeMilli".into(), json!(gi64(o, "chg_m"))); }
        om
    }).collect()).unwrap_or_default();
    json!({
        "id": gstr(d, "id"), "name": gstr(d, "name"), "primary": gbool(d, "main"),
        "daysPerMonth": gi64(d, "days"), "minutesPerDay": gi64(d, "mins"),
        "costs": costs, "outputs": outs, "notes": gstr(d, "notes"), "updatedAt": bson_dt_rfc(d, "u_at"),
    })
}

fn process_doc_to_json(d: &Document) -> Value {
    let steps: Vec<Value> = d.get_array("steps").ok().map(|a| a.iter().filter_map(Bson::as_document).map(bson_doc_to_json_clean).collect()).unwrap_or_default();
    let mut pm = json!({ "id": gstr(d, "id"), "name": gstr(d, "name"), "seq": gi64(d, "seq") });
    let o = pm.as_object_mut().unwrap();
    for (jk, bk) in [("type", "type"), ("status", "status"), ("customerId", "cus_id"), ("employeeId", "emp_id"), ("notes", "notes"), ("aesTo", "aes_to"), ("aesFrom", "aes_from")] {
        if !gstr(d, bk).is_empty() { o.insert(jk.into(), json!(gstr(d, bk))); }
    }
    push_str_arr(o, d, "employeeIds", "emp_ids");
    if !steps.is_empty() { o.insert("steps".into(), Value::Array(steps)); }
    if gi64(d, "rate") != 0 { o.insert("ratePaise".into(), json!(gi64(d, "rate"))); }
    if gi64(d, "c_rate") != 0 { o.insert("customerRatePaise".into(), json!(gi64(d, "c_rate"))); }
    if gi64(d, "c_rate_m") != 0 { o.insert("customerRateMilli".into(), json!(gi64(d, "c_rate_m"))); }
    if let Some(at) = bson_dt_rfc(d, "u_at") { o.insert("updatedAt".into(), json!(at)); }
    // Preserve any extra structured fields stored by the process editor.
    for (k, v) in d {
        if matches!(k.as_str(), "id" | "name" | "seq" | "type" | "status" | "cus_id" | "emp_id" | "emp_ids" | "notes" | "steps" | "rate" | "c_rate" | "c_rate_m" | "u_at" | "aes_to" | "aes_from") { continue; }
        if !o.contains_key(k) {
            if let Ok(jv) = serde_json::to_value(v) { o.insert(k.clone(), jv); }
        }
    }
    pm
}

pub async fn get_live_doc(state: &AppState, tid: &str, col: &str, id: &str) -> Result<Option<Document>, AppErr> {
    let Some((d, _)) = state.db.get_doc(&state.db.main_ks, col, id).await? else { return Ok(None) };
    if d.get_str("tid").ok() != Some(tid) || !is_live(&d) { return Ok(None); }
    Ok(Some(d))
}

async fn records_by_id_map(state: &AppState, tid: &str, col: &str, ids: &[String]) -> FxHashMap<String, Document> {
    let mut out = FxHashMap::default();
    if ids.is_empty() { return out; }
    let mut seen = FxHashSet::default();
    let keys: Vec<Vec<u8>> = ids.iter().filter(|id| !id.is_empty() && seen.insert((*id).clone())).map(|id| encode_str_key(id)).collect();
    if let Ok(rows) = state.db.batch_get_docs(&state.db.main_ks, col, &keys).await {
        for (_, raw, _) in rows {
            if let Ok(d) = bson::from_slice::<Document>(&raw) {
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
    if !cid.is_empty() {
        if names.customers.get(&cid).is_some_and(|n| n.to_ascii_lowercase().contains(q_low))
            || names.employees.get(&cid).is_some_and(|n| n.to_ascii_lowercase().contains(q_low))
        {
            return true;
        }
    }
    false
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

pub(crate) async fn list_kind_impl(state: &AppState, headers: &HeaderMap, kind: &str, q: ListQuery) -> Response {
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
            let rows = match state.db.query_idx_docs(&state.db.main_ks, kind, "tid_1_u_at_1", encode_str_key(tid), Some(c_lo), None, false, false, Some((MAX_DELTA + 1) as i32)).await {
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

    // Keyset pagination (?after=<cursor>)
    if let Some(ref after) = q.after {
        let limit = q.limit.unwrap_or(DEFAULT_LIST_LIMIT);
        if !(1..=MAX_KEYSET_PAGE as i64).contains(&limit) {
            return fail_resp(400, &format!("Limit must be 1–{MAX_KEYSET_PAGE}"));
        }
        let cursor = sync_cursor();
        let all_docs = if search.is_empty() {
            let c_lo = if !after.is_empty() {
                if let Some((Some(ms), id)) = parse_cursor(after) {
                    let mut b = crate::docdb::invert_bytes(&encode_datetime_key(BsonDateTime::from_millis(ms)));
                    b.extend_from_slice(&encode_str_key(id));
                    Some(b)
                } else { None }
            } else { None };
            match state.db.query_idx_docs(&state.db.main_ks, kind, "live_1", encode_str_key(tid), c_lo, None, !after.is_empty(), false, Some((limit + 1) as i32)).await {
                Ok(r) => r.into_iter().map(|(d, _)| d).filter(is_live).collect::<Vec<_>>(),
                Err(e) => return AppErr::Internal(e).into_response("list_after"),
            }
        } else {
            let rows = match state.db.find_docs_by_tid(&state.db.main_ks, kind, tid).await {
                Ok(r) => r,
                Err(e) => return AppErr::Internal(e).into_response("list_after_search"),
            };
            let mut docs: Vec<Document> = rows.into_iter().map(|(d, _)| d).filter(is_live).collect();
            docs.sort_by(|a, b| gdt_ms(b, "c_at").cmp(&gdt_ms(a, "c_at")).then_with(|| gstr(a, "_id").cmp(&gstr(b, "_id"))));
            docs
        };
        let names = load_name_maps(state, tid, &all_docs).await;
        let q_low = search.to_ascii_lowercase();
        let mut filtered: Vec<&Document> = all_docs
            .iter()
            .filter(|d| q_low.is_empty() || match_text(d, &q_low, &names))
            .collect();
        if !search.is_empty() && !after.is_empty() {
            if let Some((ms_opt, aid)) = parse_cursor(after) {
                let ams = ms_opt.unwrap_or(0);
                filtered.retain(|d| {
                    let dm = gdt_ms(d, "c_at");
                    dm < ams || (dm == ams && gstr(d, "_id").as_str() > aid)
                });
            }
        }
        let has_more = filtered.len() > limit as usize;
        let slice = &filtered[..filtered.len().min(limit as usize)];
        let next = if has_more { slice.last().map(|d| page_cursor(d)).unwrap_or_default() } else { String::new() };
        let data: Vec<Value> = slice.iter().map(|d| record_to_json(kind, d, &names)).collect();
        return (StatusCode::OK, Json(json!({ "message": format!("{} {kind} found", data.len()), "data": data, "next": next, "limit": limit, "cursor": cursor }))).into_response();
    }

    // Offset pagination (?page=&limit=)
    let page = q.page.unwrap_or(1);
    let limit = q.limit.unwrap_or(DEFAULT_LIST_LIMIT);
    if !(1..=500).contains(&page) || !(1..=MAX_KEYSET_PAGE as i64).contains(&limit) {
        return fail_resp(400, &format!("Page must be 1–500 and limit 1–{MAX_KEYSET_PAGE}"));
    }
    let rows = match state.db.query_idx_docs(&state.db.main_ks, kind, "live_1", encode_str_key(tid), None, None, false, false, None).await {
        Ok(r) => r,
        Err(e) => return AppErr::Internal(e).into_response("list_paged"),
    };
    let mut docs: Vec<Document> = rows.into_iter().map(|(d, _)| d).filter(is_live).collect();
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

pub(crate) async fn get_kind_impl(state: &AppState, headers: &HeaderMap, kind: &str, id: &str) -> Response {
    let actor = match auth_kind(state, &Method::GET, headers, kind, false).await { Ok(a) => a, Err(r) => return r };
    let Some(doc) = (match get_live_doc(state, &actor.tenant_id, kind, id).await {
        Ok(v) => v,
        Err(e) => return e.into_response("get_record"),
    }) else {
        return fail_resp(404, "Record not found");
    };
    let names = load_name_maps(state, &actor.tenant_id, std::slice::from_ref(&doc)).await;
    ok_val(StatusCode::OK, "Record", record_to_json(kind, &doc, &names))
}

pub(crate) fn check_metal_value(co: &Company, metal_in: &str) -> Result<String, AppErr> {
    let m = if metal_in.trim().is_empty() { co.first_metal() } else { metal_in.trim().to_string() };
    if !co.known_metal(&m) {
        return Err(AppErr::Biz(format!("Unknown metal {m}. Add it under Settings → Metal and weights")));
    }
    Ok(m)
}

pub(crate) fn touch_of_line(ln: &Document) -> i64 {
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

pub(crate) async fn move_stock(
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
        .update_doc_with(&state.db.main_ks, "products", product_id, |old| {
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

async fn rack_lines_for(state: &AppState, tid: &str, product_id: &str, touch_bps: i64) -> (Vec<(String, i64, i64)>, i64, i64) {
    let c_lo = encode_str_key(product_id);
    let c_hi = successor(&c_lo);
    let rows = state
        .db
        .query_idx_docs(&state.db.main_ks, "racks", "tid_1_r_items.pro_id_1", encode_str_key(tid), Some(c_lo), c_hi, false, false, None)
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
) -> Result<Document, AppErr> {
    let tid = &actor.tenant_id;
    let now = bson_now_ms();
    let mut err_msg: Option<String> = None;
    let res = state
        .db
        .update_doc_with(&state.db.main_ks, "racks", rack_id, |old| {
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
            match pos {
                Some(i) if hw + delta == 0 && hp + pcs == 0 => { items.remove(i); }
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
        let _ = move_rack(state, actor, &rid, &pid, touch_bps, -take, -take_p, detail, path).await?;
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
            return Err(AppErr::Biz("Each rack line needs a touch of 0.01–100% and a weight".into()));
        }
        if !valid_touch(imitation, touch) {
            return Err(AppErr::Biz(if imitation { format!("{metal} has no touch") } else { "Each rack line needs a touch of 0.01–100%".into() }));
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

pub(crate) async fn post_rack_deltas(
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

pub async fn get_expense(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    get_kind_impl(&state, &headers, "expenses", &id).await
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
    if dir != "" && dir != "income" { return fail_resp(422, "Choose expense or income"); }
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
    if let Err(e) = state.db.insert_doc(&state.db.main_ks, "expenses", &id, &doc).await {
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
    if dir != "" && dir != "income" { return fail_resp(422, "Choose expense or income"); }
    if !date_in.is_empty() && !valid_day(&date_in) { return fail_resp(422, "Dates must use YYYY-MM-DD"); }

    let now = bson_now_ms();
    let res = state.db.update_doc_with(&state.db.main_ks, "expenses", &id, |old| {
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
    let res = state.db.update_doc_with(&state.db.main_ks, "expenses", &id, |old| {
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
    let rows = state.db.query_idx_docs(&state.db.main_ks, "commodities", "tid_1_c_1_date_1", encode_str_key(tid), Some(c_lo), c_hi, false, false, None).await?;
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

pub async fn get_commodity(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    get_kind_impl(&state, &headers, "commodities", &id).await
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
    if let Err(e) = state.db.insert_doc(&state.db.main_ks, "commodities", &id, &doc).await {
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
    let res = state.db.update_doc_with(&state.db.main_ks, "commodities", &id, |old| {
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
    let res = state.db.update_doc_with(&state.db.main_ks, "commodities", &id, |old| {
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

pub async fn rework_fine_for_metal(state: &AppState, actor: &AuthedActor, co: &Company, metal: &str) -> Result<usize, AppErr> {
    if co.is_imitation(metal) { return Ok(0); }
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
        let rows = state.db.query_idx_docs(&state.db.main_ks, kind, "live_1", encode_str_key(tid), None, None, false, false, None).await?;
        for (doc, _) in rows {
            if !is_live(&doc) || gstr(&doc, "c") != metal_b { continue; }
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
            let _ = state.db.update_doc_with(&state.db.main_ks, kind, &id, |_| Ok(Some((next.clone(), ())))).await?;
            changed += 1;
            if kind == "invoices" && gstr(&doc, "status") != "draft" && diff != 0 {
                add_mv(gstr(&doc, "cus_id"), 0, invoice_sign(type_of(&gstr(&doc, "type"))) * diff);
            }
        }
    }

    let pay_rows = state.db.query_idx_docs(&state.db.main_ks, "payments", "live_1", encode_str_key(tid), None, None, false, false, None).await?;
    for (doc, _) in pay_rows {
        if !is_live(&doc) || gstr(&doc, "c") != metal_b { continue; }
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
                            half_away(f * gi64(p, "rate"), 1_000)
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
            if let Ok(entries) = state.db.query_idx_docs(&state.db.main_ks, "commodities", "tid_1_pay_id_1", encode_str_key(tid), Some(c_lo), c_hi, false, false, Some(1)).await {
                if let Some((entry, _)) = entries.into_iter().find(|(e, _)| !gbool(e, "is_delete")) {
                    let mut n_ent = entry.clone();
                    n_ent.insert("wt", new_f.abs());
                    let delta = signed_metal(&n_ent) - signed_metal(&entry);
                    if state.db.move_metal(tid, metal, delta, &state.auth).await?.is_none() {
                        return Err(AppErr::Biz(format!("Rounding {}'s fine would put {metal} metal stock below zero", gstr(&doc, "code"))));
                    }
                    let eid = gstr(&entry, "_id");
                    let _ = state.db.update_doc_with(&state.db.main_ks, "commodities", &eid, |_| Ok(Some((n_ent.clone(), ())))).await?;
                }
            }
        }
        next.insert("u_at", now);
        let _ = state.db.update_doc_with(&state.db.main_ks, "payments", &id, |_| Ok(Some((next.clone(), ())))).await?;
        changed += 1;
        add_mv(gstr(&doc, "cus_id"), sign * dcut_p, -sign * (dfine + dcut_f));
    }

    let cust_rows = state.db.find_docs_by_tid(&state.db.main_ks, "customers", tid).await?;
    for (c, _) in cust_rows {
        if gbool(&c, "is_delete") { continue; }
        let was = get_metal_i64(&c, "op_", metal);
        if was == 0 { continue; }
        let f = round_fine(was, step);
        if f != was {
            let cid = gstr(&c, "_id");
            let mut n = c.clone();
            add_metal_i64(&mut n, "op_", metal, f - was);
            let _ = state.db.update_doc_with(&state.db.main_ks, "customers", &cid, |_| Ok(Some((n.clone(), ())))).await?;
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

pub async fn get_rack(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    get_kind_impl(&state, &headers, "racks", &id).await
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
    if name.chars().count() < 2 || name.len() > 160 || grp.len() > 240 || notes.len() > 2000 {
        return fail_resp(422, "A name or description of at least 2 characters is required");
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
    if let Err(e) = post_rack_deltas(&state, &actor, &name, &[], &items, keep_stock, "/api/records/racks").await {
        return e.into_response("create_rack_stock");
    }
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
    if !items.is_empty() { doc.insert("r_items", items.into_iter().map(Bson::Document).collect::<Vec<_>>()); }
    if let Err(e) = state.db.insert_doc(&state.db.main_ks, "racks", &id, &doc).await {
        return AppErr::from(e).into_response("create_rack");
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
    let qr = body.get("qrCode").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(String::from).unwrap_or_else(|| gstr(&before, "code"));
    if name.chars().count() < 2 || name.len() > 160 || grp.len() > 240 || notes.len() > 2000 {
        return fail_resp(422, "A name or description of at least 2 characters is required");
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
    if let Err(e) = post_rack_deltas(&state, &actor, &name, &before_items, &next_items, keep_stock, &format!("/api/records/racks/{id}")).await {
        return e.into_response("update_rack_stock");
    }
    let now = bson_now_ms();
    let res = state.db.update_doc_with(&state.db.main_ks, "racks", &id, |old| {
        if old.get_str("tid").ok() != Some(tid.as_str()) || !is_live(old) { return Ok(None); }
        let mut d = old.clone();
        d.insert("name", &name);
        d.insert("qr", &qr);
        set_s(&mut d, "grp", &grp);
        set_s(&mut d, "notes", &notes);
        set_i(&mut d, "min_wt", min_wt);
        set_s(&mut d, "r_qty", &r_qty);
        set_b(&mut d, "box", is_box);
        set_i(&mut d, "box_wt", box_wt);
        if next_items.is_empty() { d.remove("r_items"); } else { d.insert("r_items", next_items.iter().cloned().map(Bson::Document).collect::<Vec<_>>()); }
        d.insert("u_at", now);
        Ok(Some((d, ())))
    }).await;
    let Some((_, after, _)) = (match res { Ok(v) => v, Err(e) => return AppErr::Internal(e).into_response("update_rack") }) else {
        return fail_resp(404, "Record not found");
    };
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
    let now = bson_now_ms();
    let mut saved = Vec::with_capacity(ids.len());
    for id in &ids {
        let Some((before, after, _)) = (match state.db.update_doc_with(&state.db.main_ks, "racks", id, |old| {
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
    let res = state.db.update_doc_with(&state.db.main_ks, "racks", &id, |old| {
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
        return fail_resp(400, "Scan a product, then enter a touch of 0.01–100% and a weight");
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
    if !valid_touch(imitation, touch) {
        return fail_resp(422, &if imitation { format!("{metal} has no touch") } else { "Each line needs a touch of 0.01–100%".into() });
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
    let updated = match move_rack(&state, &actor, &id, &pid, touch, sign * wt, sign * pcs, &detail, &path).await {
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
    let (Some(from_r), Some(to_r)) = (
        get_live_doc(&state, tid, "racks", &id).await.ok().flatten(),
        get_live_doc(&state, tid, "racks", &to_id).await.ok().flatten(),
    ) else {
        return fail_resp(422, "The rack to shift to is unavailable");
    };
    let fm = metal_from_bson(&gstr(&from_r, "c"));
    let tm = metal_from_bson(&gstr(&to_r, "c"));
    if fm != tm {
        return fail_resp(422, &format!("Rack {} holds {tm}, not {fm}", gstr(&to_r, "name")));
    }
    let co = match load_company(&state.db, &state.auth, tid).await {
        Ok(c) => c,
        Err(e) => return AppErr::Internal(e).into_response("shift_rack_co"),
    };
    let (use_wt, use_pcs) = rack_holds(&to_r, co.is_imitation(&tm));
    if (wt > 0 && !use_wt) || (pcs > 0 && !use_pcs) {
        return fail_resp(422, &format!("Rack {} counts {} only", gstr(&to_r, "name"), rack_qty_words(use_wt, use_pcs)));
    }
    let detail = format!("Shifted {}{} from rack {} to rack {}", qty_label(wt, pcs), touch_at(touch), gstr(&from_r, "name"), gstr(&to_r, "name"));
    let path = format!("/api/records/racks/{id}/shift");
    let after_from = match move_rack(&state, &actor, &id, &pid, touch, -wt, -pcs, &detail, &path).await {
        Ok(r) => r,
        Err(e) => return e.into_response("shift_rack_from"),
    };
    if let Err(e) = move_rack(&state, &actor, &to_id, &pid, touch, wt, pcs, &detail, &path).await {
        let _ = move_rack(&state, &actor, &id, &pid, touch, wt, pcs, "shift rollback", &path).await;
        return e.into_response("shift_rack_to");
    }
    state.redis.publish_changed(tid, "records", &tab_header(&headers), true);
    let names = load_name_maps(&state, tid, std::slice::from_ref(&after_from)).await;
    ok_val(StatusCode::OK, &format!("Shifted {} to rack {}", qty_label(wt, pcs), gstr(&to_r, "name")), record_to_json("racks", &after_from, &names))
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
    let rows = match state.db.query_idx_docs(&state.db.main_ks, "audit", "tid_1_rec_id_1_at_-1__id_-1", encode_str_key(tid), Some(c_lo), c_hi, false, false, Some(250)).await {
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

async fn sync_order_reminder(state: &AppState, tid: &str, order: &Document) {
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

pub(crate) async fn price_order_or_invoice_lines(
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
    let co_doc = state.db.get_doc(&state.db.main_ks, "companies", tid).await?.map(|(d, _)| d).unwrap_or_default();
    let co_gstin = gstr(&co_doc, "gstin");
    let co_state = gstr(&co_doc, "state");
    let p_gstin = gstr(party, "gstin");
    let p_state = gstr(party, "state");
    let igst = !no_tax && if co_gstin.len() == 15 && p_gstin.len() == 15 {
        co_gstin[..2] != p_gstin[..2]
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
            return Err(AppErr::Biz("Each line needs a weight and a touch of 0.01–100%".into()));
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
        if !(0..=10_000).contains(&wst) || rm < 0 || rm > MAX_MONEY * 10 || pcs > 1_000_000 {
            return Err(AppErr::Biz("Wastage, rate and pieces are outside the supported range".into()));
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
        if !tag.is_empty() && (!valid_label_tag(&tag) || pid.is_empty()) { tag.clear(); }
        if !tag.is_empty() && !seen_tags.insert(tag.clone()) {
            return Err(AppErr::Biz(format!("The label {tag} is on this bill twice; remove one of its lines")));
        }
        let mut tags = Vec::new();
        if let Some(ts) = v.get("tags").and_then(Value::as_array) {
            for rt in ts.iter().filter_map(Value::as_str) {
                let up = rt.trim().to_ascii_uppercase();
                if !up.is_empty() && valid_label_tag(&up) && !pid.is_empty() && up != tag && !tags.contains(&up) {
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
            set_s(&mut ln, "rng_id", v.get("rangeId").and_then(Value::as_str).unwrap_or("").trim());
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

pub(crate) async fn party_in_metal(state: &AppState, tid: &str, party_id: &str, metal: &str) {
    let mb = metal_to_bson(metal).to_string();
    let _ = state.db.update_doc_with(&state.db.main_ks, "customers", party_id, |old| {
        if old.get_str("tid").ok() != Some(tid) { return Ok(None); }
        let mut d = old.clone();
        let mut cs: Vec<Bson> = d.get_array("cs").cloned().unwrap_or_default();
        if cs.iter().any(|x| x.as_str() == Some(mb.as_str())) { return Ok(None); }
        cs.push(Bson::String(mb.clone()));
        d.insert("cs", cs);
        Ok(Some((d, ())))
    }).await;
}

pub(crate) async fn post_balance(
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
    let res = state.db.update_doc_with(&state.db.main_ks, "customers", customer_id, |old| {
        if old.get_str("tid").ok() != Some(tid.as_str()) || !is_live(old) { return Ok(None); }
        let mut d = old.clone();
        add_closing_amount_metal(&mut d, metal, paise);
        let next_cl = gi64(&d, "cl_amt") + paise;
        set_i(&mut d, "cl_amt", next_cl);
        add_metal_i64(&mut d, "cl_", metal, fine_mg);
        d.insert("u_at", now);
        Ok(Some((d, ())))
    }).await?;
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

pub async fn get_order(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    get_kind_impl(&state, &headers, "orders", &id).await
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
    if let Err(e) = state.db.insert_doc(&state.db.main_ks, "orders", &id, &doc).await {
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
        next
    };
    let after_c = after.clone();
    if let Err(e) = state.db.update_doc_with(&state.db.main_ks, "orders", &id, |_| Ok(Some((after_c.clone(), ())))).await {
        return AppErr::Internal(e).into_response("update_order");
    }
    sync_order_reminder(&state, tid, &after).await;
    state.redis.index_record_search(tid, "orders", &id, &after);
    state.redis.publish_changed(tid, "records", &tab_header(&headers), true);
    let names = load_name_maps(&state, tid, &[before.clone(), after.clone()]).await;
    let code = gstr(&after, "code");
    spawn_audit(&state.db, &actor, "updated orders", "orders", &id, &code, "PATCH", &format!("/api/records/orders/{id}"), Some(&record_to_json("orders", &before, &names)), Some(&record_to_json("orders", &after, &names)));
    ok_val(StatusCode::OK, &format!("Order {code} updated"), record_to_json("orders", &after, &names))
}

pub async fn delete_order(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let actor = match auth_kind(&state, &Method::DELETE, &headers, "orders", true).await { Ok(a) => a, Err(r) => return r };
    let tid = &actor.tenant_id;
    let now = bson_now_ms();
    let res = state.db.update_doc_with(&state.db.main_ks, "orders", &id, |old| {
        if old.get_str("tid").ok() != Some(tid.as_str()) || !is_live(old) { return Ok(None); }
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

/// POST /api/records/orders/{id}/convert
pub async fn convert_order_to_invoice(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Option<Json<Value>>,
) -> Response {
    let actor = match auth_kind(&state, &Method::POST, &headers, "orders", true).await { Ok(a) => a, Err(r) => return r };
    if let Err(r) = require_write(&actor, "invoices") { return r; }
    let tid = &actor.tenant_id;
    let Some(order) = (match get_live_doc(&state, tid, "orders", &id).await { Ok(v) => v, Err(e) => return e.into_response("convert_order") }) else {
        return fail_resp(404, "Record not found");
    };
    let st = gstr(&order, "status");
    if !matches!(st.as_str(), "open" | "in_progress" | "ready" | "completed") || !gstr(&order, "conv_id").is_empty() {
        return fail_resp(422, &format!("Only an order not invoiced yet and not cancelled can be invoiced; this one is {}", st.replace('_', " ")));
    }
    let ord_lines: Vec<Document> = order.get_array("lines").ok().map(|a| a.iter().filter_map(Bson::as_document).cloned().collect()).unwrap_or_default();
    if ord_lines.is_empty() {
        return fail_resp(422, "Add product lines before invoicing");
    }
    let cus_id = gstr(&order, "cus_id");
    let Some(party) = get_live_doc(&state, tid, "customers", &cus_id).await.ok().flatten() else {
        return fail_resp(422, &format!("The customer of {} is deleted; edit it to choose another first", gstr(&order, "code")));
    };
    let co = match load_company(&state.db, &state.auth, tid).await {
        Ok(c) => c,
        Err(e) => return AppErr::Internal(e).into_response("convert_order_co"),
    };
    let metal = metal_from_bson(&gstr(&order, "c"));
    let bill_type = if gstr(&order, "type") == "purchase" { "purchase" } else { "sales" };
    let no_tax = body.and_then(|Json(v)| v.get("noTax").and_then(Value::as_bool)).unwrap_or(gbool(&order, "no_tax"));
    let raw_lines: Vec<Value> = ord_lines.iter().map(|ln| {
        let bags: Vec<Value> = ln.get_array("bags").ok().map(|bs| {
            bs.iter().filter_map(Bson::as_document).map(|b| json!({ "count": gi64(b, "cnt"), "bagWeightMg": gi64(b, "bag_wt") })).collect()
        }).unwrap_or_default();
        json!({
            "productId": gstr(ln, "pro_id"),
            "description": gstr(ln, "desc"),
            "hsn": gstr(ln, "hsn"),
            "touchBps": gi64(ln, "touch"),
            "weightMg": gi64(ln, "wt"),
            "bags": bags,
            "wastageBps": gi64(ln, "wst"),
            "rateType": gstr(ln, "rate_t"),
            "pieces": gi64(ln, "pcs"),
            "ratePaise": gi64(ln, "rate"),
            "rateMilli": gi64(ln, "rate_m"),
            "taxBps": gi64(ln, "tax"),
            "rackId": gstr(ln, "rac_id"),
            "stockTouchBps": gi64(ln, "s_touch"),
            "tag": gstr(ln, "tag"),
        })
    }).collect();
    let (lines, total, igst) = match price_order_or_invoice_lines(&state, &co, tid, "invoices", &metal, &party, no_tax, 0, &raw_lines).await {
        Ok(v) => v,
        Err(e) => return e.into_response("convert_order_lines"),
    };
    let sign = invoice_sign(bill_type);
    let imitation = co.is_imitation(&metal);
    let inv_id = new_uuid();
    let inv_code = code_of("INV", &inv_id);
    let path = format!("/api/records/orders/{id}/convert");
    let mut total_fine = 0i64;
    for ln in &lines {
        total_fine += gi64(ln, "fine");
        let pid = gstr(ln, "pro_id");
        if pid.is_empty() { continue; }
        let net = if gi64(ln, "net") == 0 && !imitation { gi64(ln, "wt") } else { gi64(ln, "net") };
        let pcs = if imitation { gi64(ln, "pcs") } else { 0 };
        let touch = touch_of_line(ln);
        let Some((_, after_prod)) = (match move_stock(&state, tid, &pid, touch, -sign * net, -sign * pcs).await {
            Ok(v) => v,
            Err(e) => return e.into_response("convert_order_stock"),
        }) else {
            return fail_resp(422, &format!("Insufficient stock for {}{}", gstr(ln, "desc"), touch_at(touch)));
        };
        state.redis.index_record_search(tid, "products", &pid, &after_prod);
        let rid = gstr(ln, "rac_id");
        if !rid.is_empty() {
            if let Some(rack) = get_live_doc(&state, tid, "racks", &rid).await.ok().flatten() {
                let (use_wt, use_pcs) = rack_holds(&rack, imitation);
                let mut r_net = if use_wt { -sign * net } else { 0 };
                let mut r_pcs = if use_pcs { -sign * gi64(ln, "pcs") } else { 0 };
                let (_, hp) = held_on_rack(&rack, &pid, touch);
                if !imitation && r_pcs < 0 { r_pcs = -(-r_pcs).min(hp); }
                if r_net != 0 || r_pcs != 0 {
                    if let Err(e) = move_rack(&state, &actor, &rid, &pid, touch, r_net, r_pcs, &format!("{inv_code} · {}", gstr(&after_prod, "code")), &path).await {
                        let _ = r_net;
                        return e.into_response("convert_order_rack");
                    }
                    r_net = 0; let _ = r_net;
                }
            }
        }
        if sign > 0 {
            let _ = trim_racks(&state, &actor, &after_prod, touch, &format!("{inv_code} · {}", gstr(&after_prod, "code")), &path).await;
        }
    }
    if sign > 0 { consume_product_labels(&state, tid, &lines).await; }
    let bal = match post_balance(&state, &actor, &cus_id, &format!("{inv_code} · {bill_type}"), &metal, sign * total, sign * total_fine, &path).await {
        Ok(b) => b,
        Err(e) => return e.into_response("convert_order_bal"),
    };
    let now = bson_now_ms();
    let mut inv_doc = doc! {
        "_id": &inv_id, "tid": tid, "code": &inv_code, "c": metal_to_bson(&metal),
        "cus_id": &cus_id, "type": bill_type, "status": "issued", "date": ist_today(),
        "amt": total, "igst": igst, "no_tax": no_tax, "bal": bal,
        "lines": lines.into_iter().map(Bson::Document).collect::<Vec<_>>(),
        "c_at": now, "u_at": now,
    };
    set_s(&mut inv_doc, "notes", &gstr(&order, "notes"));
    if let Err(e) = state.db.insert_doc(&state.db.main_ks, "invoices", &inv_id, &inv_doc).await {
        return AppErr::from(e).into_response("convert_order_inv");
    }
    let mut after_ord = order.clone();
    after_ord.insert("status", "completed");
    after_ord.insert("conv_id", &inv_id);
    after_ord.insert("u_at", now);
    let _ = state.db.update_doc_with(&state.db.main_ks, "orders", &id, |_| Ok(Some((after_ord.clone(), ())))).await;
    sync_order_reminder(&state, tid, &after_ord).await;
    state.redis.index_record_search(tid, "invoices", &inv_id, &inv_doc);
    state.redis.index_record_search(tid, "orders", &id, &after_ord);
    state.redis.publish_changed(tid, "records", &tab_header(&headers), true);
    let names = load_name_maps(&state, tid, std::slice::from_ref(&inv_doc)).await;
    let inv_json = record_to_json("invoices", &inv_doc, &names);
    spawn_audit(&state.db, &actor, "created invoices", "invoices", &inv_id, &format!("{inv_code} · from {}", gstr(&order, "code")), "POST", &path, None::<&Value>, Some(&inv_json));
    spawn_audit(&state.db, &actor, "converted order", "orders", &id, &inv_code, "POST", &path, Some(&order), Some(&after_ord));
    let msg = if bill_type == "purchase" {
        format!("Purchase invoice {inv_code} issued. Stock and the supplier balance are posted.")
    } else {
        format!("Invoice {inv_code} issued. Stock and the customer balance are posted.")
    };
    ok_val(StatusCode::CREATED, &msg, inv_json)
}
