use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::Response;
use axum::Json;
use bson::{doc, Bson, Document};
use rustc_hash::FxHashMap;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::auth::{
    authenticate_actor, enforce_csrf, enforce_plan, enforce_rate_limit_named, fail_resp,
    load_company, require_read, require_write, tab_header, AuthedActor,
};
use crate::docdb::encode_str_key;
use crate::handlers::AppState;
use crate::labels::consume_product_labels;
use crate::models::{metal_from_bson, metal_to_bson};
use crate::ops::{
    bson_now_ms, code_of, ist_today, new_uuid, ok_val, send_mail, spawn_audit, title_words,
    valid_day, valid_email, AppErr, MAX_MONEY, MAX_WEIGHT,
};
use crate::records_ext::{
    auth_kind, bson_dt_rfc, check_metal_value, clean_i64_map, gbool, gdt_ms, get_kind_impl,
    get_live_doc, gi64, group_path, gstr, invoice_sign, is_live, json_to_bson_doc, list_kind_impl,
    load_name_maps, move_rack, move_stock, party_in_metal, phone_keys_of, post_balance,
    price_order_or_invoice_lines, record_to_json, set_b, set_i, set_s, touch_of_line,
    DEFAULT_LIST_LIMIT, ListQuery, MAX_LIST_LIMIT,
};

const CORE_KINDS: &[&str] = &[
    "customers", "products", "invoices", "retail", "estimates", "payments", "wages",
];

#[inline]
fn valid_core_kind(kind: &str) -> bool { CORE_KINDS.contains(&kind) }

fn prefix_for(kind: &str) -> &'static str {
    match kind {
        "customers" => "CUS",
        "products" => "PRD",
        "invoices" => "INV",
        "retail" => "RTL",
        "estimates" => "EST",
        "payments" => "PAY",
        "wages" => "WGE",
        _ => "REC",
    }
}

fn settle_kinds_for(kind: &str) -> Option<&'static [&'static str]> {
    match kind {
        "customers" => Some(&["invoices", "payments"]),
        "employees" => Some(&["works", "wages"]),
        _ => None,
    }
}

fn sum_lines_fine(lines: &[Document]) -> i64 {
    lines.iter().map(|ln| gi64(ln, "fine")).sum()
}

fn doc_amount(d: &Document) -> i64 {
    let a = gi64(d, "amt");
    if a != 0 { a } else { gi64(d, "total") }
}

fn line_move_wt(ln: &Document) -> i64 {
    let net = gi64(ln, "net");
    if net != 0 { net } else { gi64(ln, "wt") }
}

fn clean_phones(val: Option<&Value>) -> (Vec<String>, Vec<Bson>) {
    let list: Vec<String> = val
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .take(10)
                .collect()
        })
        .unwrap_or_default();
    let phk = phone_keys_of(&list);
    (list, phk)
}

fn clean_party_type(s: &str) -> &'static str {
    match s.trim() {
        "customer" => "customer",
        "vendor" => "vendor",
        "both" => "both",
        _ => "",
    }
}

fn set_i64_map_field(d: &mut Document, k: &str, v: Option<&Value>) {
    match clean_i64_map(v) {
        Some(sub) => { d.insert(k, sub); }
        None => { d.remove(k); }
    }
}

fn sum_i64_map(d: &Document, k: &str) -> i64 {
    d.get_document(k)
        .ok()
        .map(|sub| sub.values().map(|v| v.as_i64().or_else(|| v.as_i32().map(i64::from)).unwrap_or(0)).sum())
        .unwrap_or(0)
}

fn parse_stocks_bson(val: Option<&Value>) -> Vec<Bson> {
    let now = bson_now_ms();
    val.and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .map(|st| {
                    let mut sd = doc! { "touch": st.get("touchBps").and_then(Value::as_i64).unwrap_or(0).clamp(0, 10_000), "at": now };
                    set_i(&mut sd, "wt", st.get("weightMg").and_then(Value::as_i64).unwrap_or(0).clamp(0, MAX_WEIGHT));
                    set_i(&mut sd, "pcs", st.get("pieces").and_then(Value::as_i64).unwrap_or(0).clamp(0, 1_000_000));
                    Bson::Document(sd)
                })
                .collect()
        })
        .unwrap_or_default()
}

fn parse_weight_ranges_bson(val: Option<&Value>) -> Vec<Bson> {
    val.and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .take(100)
                .map(|v| {
                    let id = v.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from).unwrap_or_else(new_uuid);
                    let mut rd = doc! { "id": id };
                    set_s(&mut rd, "name", v.get("name").and_then(Value::as_str).unwrap_or("").trim());
                    set_i(&mut rd, "min_wt", v.get("minMg").and_then(Value::as_i64).unwrap_or(0).clamp(0, MAX_WEIGHT));
                    set_i(&mut rd, "max_wt", v.get("maxMg").and_then(Value::as_i64).unwrap_or(0).clamp(0, MAX_WEIGHT));
                    set_s(&mut rd, "size", v.get("size").and_then(Value::as_str).unwrap_or("").trim());
                    if let Some(sizes) = v.get("sizes").and_then(Value::as_array) {
                        let ss: Vec<Bson> = sizes.iter().filter_map(Value::as_str).map(|s| Bson::String(s.trim().to_string())).filter(|x| x.as_str().is_some_and(|s| !s.is_empty())).collect();
                        if !ss.is_empty() { rd.insert("sizes", ss); }
                    }
                    Bson::Document(rd)
                })
                .collect()
        })
        .unwrap_or_default()
}

fn parse_retail_price_bson(v: &Value) -> Document {
    let mut rd = Document::new();
    set_i(&mut rd, "wst", v.get("wastageBps").and_then(Value::as_i64).unwrap_or(0).clamp(0, 10_000));
    set_i(&mut rd, "rate", v.get("ratePaise").and_then(Value::as_i64).unwrap_or(0).clamp(0, MAX_MONEY));
    set_i(&mut rd, "rate_m", v.get("rateMilli").and_then(Value::as_i64).unwrap_or(0).clamp(0, MAX_MONEY * 10));
    set_s(&mut rd, "u", v.get("unit").and_then(Value::as_str).unwrap_or("").trim());
    if let Some(vars) = v.get("variants").and_then(Value::as_array) {
        let vb: Vec<Bson> = vars.iter().take(50).map(|x| {
            let vid = x.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from).unwrap_or_else(new_uuid);
            let mut vd = doc! { "id": vid };
            set_s(&mut vd, "name", x.get("name").and_then(Value::as_str).unwrap_or("").trim());
            set_i(&mut vd, "wst", x.get("wastageBps").and_then(Value::as_i64).unwrap_or(0).clamp(0, 10_000));
            set_i(&mut vd, "rate", x.get("ratePaise").and_then(Value::as_i64).unwrap_or(0).clamp(0, MAX_MONEY));
            set_i(&mut vd, "rate_m", x.get("rateMilli").and_then(Value::as_i64).unwrap_or(0).clamp(0, MAX_MONEY * 10));
            set_s(&mut vd, "u", x.get("unit").and_then(Value::as_str).unwrap_or("").trim());
            set_i(&mut vd, "wt", x.get("weightMg").and_then(Value::as_i64).unwrap_or(0).clamp(0, MAX_WEIGHT));
            Bson::Document(vd)
        }).collect();
        if !vb.is_empty() { rd.insert("vars", vb); }
    }
    rd
}

fn parse_payment_parts(body: &Value) -> (Vec<Bson>, i64, i64, i64, i64, String) {
    let mut parts_bson = Vec::new();
    let mut cash_amt = 0i64;
    let mut fine_mg = 0i64;
    let mut cut_fine = 0i64;
    let mut cut_amt = 0i64;
    let mut methods: Vec<String> = Vec::new();

    if let Some(arr) = body.get("parts").and_then(Value::as_array) {
        for p in arr.iter().take(50) {
            let mode = p.get("mode").and_then(Value::as_str).unwrap_or("cash").trim();
            let amt = p.get("amountPaise").and_then(Value::as_i64).unwrap_or(0).clamp(0, MAX_MONEY);
            let method = p.get("method").and_then(Value::as_str).unwrap_or("").trim().to_string();
            let fine = p.get("fineMg").and_then(Value::as_i64).unwrap_or(0).clamp(0, MAX_WEIGHT);
            let rate = p.get("ratePaise").and_then(Value::as_i64).unwrap_or(0).clamp(0, MAX_MONEY);
            let rate_m = p.get("rateMilli").and_then(Value::as_i64).unwrap_or(0).clamp(0, MAX_MONEY * 10);
            let rate_kg = p.get("rateKgPaise").and_then(Value::as_i64).unwrap_or(0).clamp(0, MAX_MONEY);
            let wt = p.get("weightMg").and_then(Value::as_i64).unwrap_or(0).clamp(0, MAX_WEIGHT);
            let touch = p.get("touchBps").and_then(Value::as_i64).unwrap_or(0).clamp(0, 10_000);
            match mode {
                "cash" => {
                    cash_amt += amt;
                    let m = if method.is_empty() { "Cash".to_string() } else { method };
                    if !methods.contains(&m) { methods.push(m.clone()); }
                    let mut pd = doc! { "mode": "cash", "amt": amt, "method": m };
                    set_i(&mut pd, "rate", rate);
                    parts_bson.push(Bson::Document(pd));
                }
                "fine" => {
                    fine_mg += fine;
                    let mut pd = doc! { "mode": "fine" };
                    set_i(&mut pd, "fine", fine);
                    set_i(&mut pd, "wt", wt);
                    set_i(&mut pd, "touch", touch);
                    parts_bson.push(Bson::Document(pd));
                }
                "cut" => {
                    cut_fine += fine;
                    cut_amt += amt;
                    let mut pd = doc! { "mode": "cut" };
                    set_i(&mut pd, "fine", fine);
                    set_i(&mut pd, "amt", amt);
                    set_i(&mut pd, "rate", rate);
                    set_i(&mut pd, "rate_m", rate_m);
                    set_i(&mut pd, "rate_kg", rate_kg);
                    set_i(&mut pd, "wt", wt);
                    set_i(&mut pd, "touch", touch);
                    parts_bson.push(Bson::Document(pd));
                }
                _ => {}
            }
        }
    }
    if parts_bson.is_empty() {
        cash_amt = body.get("amountPaise").and_then(Value::as_i64).unwrap_or(0).clamp(-MAX_MONEY, MAX_MONEY);
        fine_mg = body.get("fineMg").and_then(Value::as_i64).unwrap_or(0).clamp(-MAX_WEIGHT, MAX_WEIGHT);
        cut_fine = body.get("cutFineMg").and_then(Value::as_i64).unwrap_or(0).clamp(0, MAX_WEIGHT);
        cut_amt = body.get("cutPaise").and_then(Value::as_i64).unwrap_or(0).clamp(0, MAX_MONEY);
        let m = body.get("method").and_then(Value::as_str).unwrap_or("Cash").trim().to_string();
        if !m.is_empty() { methods.push(m); }
    }
    (parts_bson, cash_amt, fine_mg, cut_fine, cut_amt, methods.join(" + "))
}

fn parse_cash_notes_bson(val: Option<&Value>) -> Vec<Bson> {
    val.and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| {
                    let val_p = v.get("valuePaise").and_then(Value::as_i64).unwrap_or(0);
                    let cnt = v.get("count").and_then(Value::as_i64).unwrap_or(0);
                    (val_p > 0 && cnt > 0).then(|| Bson::Document(doc! { "v": val_p, "n": cnt }))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn apply_product_fields(d: &mut Document, body: &Value) {
    if let Some(s) = body.get("category").and_then(Value::as_str) { set_s(d, "cat", &title_words(s.trim())); }
    if let Some(s) = body.get("group").and_then(Value::as_str) { set_s(d, "grp", &group_path(s)); }
    for (jk, bk) in [("purity", "purity"), ("hsn", "hsn"), ("qrCode", "qr"), ("notes", "notes"), ("rangeType", "rng_t")] {
        if let Some(s) = body.get(jk).and_then(Value::as_str) { set_s(d, bk, s.trim()); }
    }
    for (jk, bk, lo, hi) in [
        ("taxBps", "tax", 0, 10_000),
        ("saleRatePaise", "s_rate", 0, MAX_MONEY),
        ("purchaseRatePaise", "p_rate", 0, MAX_MONEY),
        ("saleWastageBps", "s_wst", 0, 10_000),
        ("purchaseWastageBps", "p_wst", 0, 10_000),
        ("profitSaleRatePaise", "pf_s_rate", 0, MAX_MONEY),
        ("profitPurchaseRatePaise", "pf_p_rate", 0, MAX_MONEY),
        ("profitSaleWastageBps", "pf_s_wst", 0, 10_000),
        ("profitPurchaseWastageBps", "pf_p_wst", 0, 10_000),
        ("ratePaise", "rate", 0, MAX_MONEY),
        ("minStockMg", "min_wt", 0, MAX_WEIGHT),
    ] {
        if let Some(n) = body.get(jk).and_then(Value::as_i64) { set_i(d, bk, n.clamp(lo, hi)); }
    }
    for (jk, bk) in [("taxByPrice", "tax_bp"), ("onProfile", "on_prof")] {
        if let Some(b) = body.get(jk).and_then(Value::as_bool) { set_b(d, bk, b); }
    }
    if body.get("stocks").is_some() {
        let sb = parse_stocks_bson(body.get("stocks"));
        if sb.is_empty() { d.remove("stk"); } else { d.insert("stk", sb); }
    }
    if let Some(imgs) = body.get("images").and_then(Value::as_array) {
        let ib: Vec<Bson> = imgs.iter().filter_map(Value::as_str).filter(|s| !s.is_empty()).map(|s| Bson::String(s.to_string())).collect();
        if ib.is_empty() { d.remove("imgs"); } else { d.insert("imgs", ib); }
    }
    if body.get("weightRanges").is_some() {
        let wr = parse_weight_ranges_bson(body.get("weightRanges"));
        if wr.is_empty() { d.remove("w_rng"); } else { d.insert("w_rng", wr); }
    }
    if let Some(sell) = body.get("sell").and_then(Value::as_object) {
        d.insert("sell", json_to_bson_doc(sell));
    }
    if let Some(rtl) = body.get("retail") {
        if rtl.is_null() { d.remove("rtl"); } else { d.insert("rtl", parse_retail_price_bson(rtl)); }
    }
}

fn payment_dir(d: &Document) -> &str {
    match d.get_str("dir").or_else(|_| d.get_str("type")).unwrap_or("received") {
        "paid" => "paid",
        _ => "received",
    }
}

fn payment_balance_delta(d: &Document) -> (i64, i64) {
    let sign = if payment_dir(d) == "paid" { 1 } else { -1 };
    let amt = gi64(d, "amt") + gi64(d, "cut_amt");
    let fine = gi64(d, "fine") + gi64(d, "cut_fine");
    (sign * amt, sign * fine)
}

async fn apply_doc_stock_and_ledger(
    state: &AppState,
    actor: &AuthedActor,
    kind: &str,
    d: &Document,
    sign: i64, // +1 post, -1 reverse
    path: &str,
) -> Result<Option<Document>, AppErr> {
    let tid = &actor.tenant_id;
    let metal = metal_from_bson(&gstr(d, "c"));
    let code = gstr(d, "code");
    let mut bal_doc: Option<Document> = None;
    match kind {
        "invoices" => {
            if gstr(d, "status") == "draft" { return Ok(None); }
            let dir = invoice_sign(&gstr(d, "type")) * sign;
            let cus_id = gstr(d, "cus_id");
            let total = doc_amount(d);
            let fine = if gi64(d, "fine") != 0 {
                gi64(d, "fine")
            } else {
                d.get_array("lines").ok().map(|ls| ls.iter().filter_map(Bson::as_document).map(|ln| gi64(ln, "fine")).sum()).unwrap_or(0)
            };
            if !cus_id.is_empty() && (total != 0 || fine != 0) {
                bal_doc = Some(post_balance(state, actor, &cus_id, &code, &metal, dir * total, dir * fine, path).await?);
            }
            if let Ok(lines) = d.get_array("lines") {
                for ln in lines.iter().filter_map(Bson::as_document) {
                    let pid = gstr(ln, "pro_id");
                    if pid.is_empty() { continue; }
                    let wt = line_move_wt(ln);
                    let pcs = gi64(ln, "pcs");
                    let touch = touch_of_line(ln);
                    let _ = move_stock(state, tid, &pid, touch, -dir * wt, -dir * pcs).await?;
                    let rid = gstr(ln, "rac_id");
                    if !rid.is_empty() {
                        let _ = move_rack(state, actor, &rid, &pid, touch, -dir * wt, -dir * pcs, &code, path).await;
                    }
                }
                if sign > 0 && dir > 0 {
                    let ldocs: Vec<Document> = lines.iter().filter_map(Bson::as_document).cloned().collect();
                    consume_product_labels(state, tid, &ldocs).await;
                }
            }
        }
        "retail" => {
            let dir = invoice_sign(&gstr(d, "type")) * sign;
            if let Ok(lines) = d.get_array("lines") {
                for ln in lines.iter().filter_map(Bson::as_document) {
                    let pid = gstr(ln, "pro_id");
                    if pid.is_empty() { continue; }
                    let wt = line_move_wt(ln);
                    let pcs = gi64(ln, "pcs");
                    let touch = touch_of_line(ln);
                    let _ = move_stock(state, tid, &pid, touch, -dir * wt, -dir * pcs).await?;
                    let rid = gstr(ln, "rac_id");
                    if !rid.is_empty() {
                        let _ = move_rack(state, actor, &rid, &pid, touch, -dir * wt, -dir * pcs, &code, path).await;
                    }
                }
                if sign > 0 && dir > 0 {
                    let ldocs: Vec<Document> = lines.iter().filter_map(Bson::as_document).cloned().collect();
                    consume_product_labels(state, tid, &ldocs).await;
                }
            }
        }
        "payments" => {
            let cus_id = gstr(d, "cus_id");
            let (amt_d, fine_d) = payment_balance_delta(d);
            if !cus_id.is_empty() && (amt_d != 0 || fine_d != 0) {
                bal_doc = Some(post_balance(state, actor, &cus_id, &code, &metal, sign * amt_d, sign * fine_d, path).await?);
            }
        }
        "wages" => {
            let cus_id = gstr(d, "cus_id");
            let (amt_d, fine_d) = payment_balance_delta(d);
            if !cus_id.is_empty() && (amt_d != 0 || fine_d != 0) {
                let _ = state.db.update_doc_with(&state.db.main_ks, "employees", &cus_id, |old| {
                    if old.get_str("tid").ok() != Some(tid.as_str()) || !is_live(old) { return Ok(None); }
                    let mut n = old.clone();
                    let next_amt = gi64(&n, "cl_amt") + sign * amt_d;
                    set_i(&mut n, "cl_amt", next_amt);
                    let fk = if metal == "Silver" { "cl_fs" } else { "cl_fg" };
                    let next_fine = gi64(&n, fk) + sign * fine_d;
                    set_i(&mut n, fk, next_fine);
                    n.insert("u_at", bson_now_ms());
                    Ok(Some((n, ())))
                }).await?;
            }
        }
        _ => {}
    }
    Ok(bal_doc)
}

/// GET /api/records/{kind}
pub async fn list_core_record(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(kind): Path<String>,
    Query(q): Query<ListQuery>,
) -> Response {
    if !valid_core_kind(&kind) { return fail_resp(404, "Unknown module"); }
    list_kind_impl(&state, &headers, &kind, q).await
}

/// GET /api/records/{kind}/{id}
pub async fn get_core_record(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((kind, id)): Path<(String, String)>,
) -> Response {
    if !valid_core_kind(&kind) { return fail_resp(404, "Unknown module"); }
    get_kind_impl(&state, &headers, &kind, &id).await
}

/// POST /api/records/{kind}
pub async fn create_core_record(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(kind): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    if !valid_core_kind(&kind) { return fail_resp(404, "Unknown module"); }
    let actor = match auth_kind(&state, &Method::POST, &headers, &kind, true).await { Ok(a) => a, Err(r) => return r };
    let tid = actor.tenant_id.clone();
    let co = match load_company(&state.db, &state.auth, &tid).await {
        Ok(c) => c,
        Err(e) => return AppErr::Internal(e).into_response("create_core_co"),
    };
    let id = new_uuid();
    let code = code_of(prefix_for(&kind), &id);
    let now = bson_now_ms();
    let mut d = doc! { "_id": &id, "tid": &tid, "code": &code, "c_at": now, "u_at": now, "c_by": &actor.user_id };

    match kind.as_str() {
        "customers" => {
            let name = title_words(body.get("name").and_then(Value::as_str).unwrap_or(""));
            if name.chars().count() < 2 { return fail_resp(400, "Enter a party name (at least 2 characters)"); }
            let metal = match check_metal_value(&co, body.get("metal").and_then(Value::as_str).unwrap_or(&co.default_metal)) {
                Ok(m) => m,
                Err(e) => return e.into_response("create_customer"),
            };
            d.insert("name", &name);
            let metals_raw: Vec<String> = body
                .get("metals")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(|s| s.trim().to_string()).filter(|s| co.known_metal(s)).collect())
                .unwrap_or_default();
            let cs_vals: Vec<Bson> = if metals_raw.is_empty() {
                vec![Bson::String(metal_to_bson(&metal).to_string())]
            } else {
                metals_raw.iter().map(|m| Bson::String(metal_to_bson(m).to_string())).collect()
            };
            d.insert("cs", cs_vals);
            set_s(&mut d, "bus_n", body.get("businessName").and_then(Value::as_str).unwrap_or("").trim());
            set_s(&mut d, "p_type", clean_party_type(body.get("partyType").or_else(|| body.get("type")).and_then(Value::as_str).unwrap_or("")));
            set_s(&mut d, "email", &body.get("email").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase());
            set_s(&mut d, "gstin", &body.get("gstin").and_then(Value::as_str).unwrap_or("").trim().to_ascii_uppercase());
            set_s(&mut d, "uname", &body.get("username").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase());
            set_s(&mut d, "addr", body.get("address").and_then(Value::as_str).unwrap_or("").trim());
            set_s(&mut d, "city", body.get("city").and_then(Value::as_str).unwrap_or("").trim());
            set_s(&mut d, "state", body.get("state").and_then(Value::as_str).unwrap_or("").trim());
            set_s(&mut d, "notes", body.get("notes").and_then(Value::as_str).unwrap_or("").trim());
            set_s(&mut d, "status", body.get("status").and_then(Value::as_str).unwrap_or("active").trim());
            let (phones, phk) = clean_phones(body.get("phones"));
            if !phones.is_empty() { d.insert("phones", phones); }
            if !phk.is_empty() { d.insert("phk", phk); }

            set_i(&mut d, "cr_lim", body.get("creditLimitPaise").and_then(Value::as_i64).unwrap_or(0).clamp(0, MAX_MONEY));
            set_i(&mut d, "dr_lim", body.get("debitLimitPaise").and_then(Value::as_i64).unwrap_or(0).clamp(0, MAX_MONEY));
            set_i64_map_field(&mut d, "cr_fine", body.get("creditFineMg"));
            set_i64_map_field(&mut d, "dr_fine", body.get("debitFineMg"));

            // Opening & closing amounts per metal (plus sum in op_amt / cl_amt).
            if let Some(op_ax) = clean_i64_map(body.get("openingAmounts")) {
                let sum: i64 = op_ax.values().map(|v| v.as_i64().unwrap_or(0)).sum();
                d.insert("op_ax", op_ax.clone());
                d.insert("cl_ax", op_ax);
                set_i(&mut d, "op_amt", sum);
                set_i(&mut d, "cl_amt", sum);
            } else {
                let op_amt = body.get("openingPaise").or_else(|| body.get("openingAmountPaise")).and_then(Value::as_i64).unwrap_or(0).clamp(-MAX_MONEY, MAX_MONEY);
                if op_amt != 0 {
                    d.insert("op_ax", doc! { &metal: op_amt });
                    d.insert("cl_ax", doc! { &metal: op_amt });
                    set_i(&mut d, "op_amt", op_amt);
                    set_i(&mut d, "cl_amt", op_amt);
                }
            }
            let op_fg = body.get("openingFineGoldMg").and_then(Value::as_i64).unwrap_or(0).clamp(-MAX_WEIGHT, MAX_WEIGHT);
            let op_fs = body.get("openingFineSilverMg").and_then(Value::as_i64).unwrap_or(0).clamp(-MAX_WEIGHT, MAX_WEIGHT);
            set_i(&mut d, "op_fg", op_fg);
            set_i(&mut d, "cl_fg", op_fg);
            set_i(&mut d, "op_fs", op_fs);
            set_i(&mut d, "cl_fs", op_fs);
            if let Some(op_fx) = clean_i64_map(body.get("openingFine")) {
                d.insert("op_fx", op_fx.clone());
                d.insert("cl_fx", op_fx);
            }
            if op_fg == 0 && op_fs == 0 && !d.contains_key("op_fx") {
                if let Some(op_fine) = body.get("openingFineMg").and_then(Value::as_i64).filter(|&x| x != 0) {
                    let f = op_fine.clamp(-MAX_WEIGHT, MAX_WEIGHT);
                    if metal == "Gold" {
                        set_i(&mut d, "op_fg", f); set_i(&mut d, "cl_fg", f);
                    } else if metal == "Silver" {
                        set_i(&mut d, "op_fs", f); set_i(&mut d, "cl_fs", f);
                    } else {
                        d.insert("op_fx", doc! { &metal: f }); d.insert("cl_fx", doc! { &metal: f });
                    }
                }
            }
        }
        "products" => {
            let name = title_words(body.get("name").and_then(Value::as_str).unwrap_or(""));
            if name.chars().count() < 2 { return fail_resp(400, "Enter a product name"); }
            let metal = match check_metal_value(&co, body.get("metal").and_then(Value::as_str).unwrap_or(&co.default_metal)) {
                Ok(m) => m,
                Err(e) => return e.into_response("create_product"),
            };
            d.insert("name", &name);
            d.insert("c", metal_to_bson(&metal));
            apply_product_fields(&mut d, &body);
        }
        "invoices" | "estimates" => {
            let metal = match check_metal_value(&co, body.get("metal").and_then(Value::as_str).unwrap_or(&co.default_metal)) {
                Ok(m) => m,
                Err(e) => return e.into_response("create_inv"),
            };
            let cus_id = body.get("customerId").and_then(Value::as_str).unwrap_or("").trim();
            let Some(party) = get_live_doc(&state, &tid, "customers", cus_id).await.ok().flatten() else {
                return fail_resp(400, "Select a customer from this company");
            };
            let date = body.get("date").and_then(Value::as_str).filter(|s| valid_day(s)).map(ToString::to_string).unwrap_or_else(ist_today);
            let due = body.get("dueDate").and_then(Value::as_str).filter(|s| valid_day(s)).unwrap_or("").to_string();
            let doc_type = body.get("type").and_then(Value::as_str).unwrap_or("sales");
            let status = if kind == "estimates" { "open" } else { body.get("status").and_then(Value::as_str).unwrap_or("issued") };
            let no_tax = body.get("noTax").and_then(Value::as_bool).unwrap_or(false);
            let discount = body.get("discountPaise").and_then(Value::as_i64).unwrap_or(0).clamp(0, MAX_MONEY);
            let raw_lines = body.get("lines").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
            let (lines, total, igst) = match price_order_or_invoice_lines(&state, &co, &tid, &kind, &metal, &party, no_tax, discount, raw_lines).await {
                Ok(v) => v,
                Err(e) => return e.into_response("price_lines"),
            };
            let fine = sum_lines_fine(&lines);
            d.insert("c", metal_to_bson(&metal));
            d.insert("cus_id", cus_id);
            d.insert("type", doc_type);
            d.insert("status", status);
            d.insert("date", &date);
            set_s(&mut d, "due", &due);
            set_b(&mut d, "no_tax", no_tax);
            set_b(&mut d, "igst", igst);
            set_i(&mut d, "disc", discount);
            set_i(&mut d, "amt", total);
            set_i(&mut d, "fine", fine);
            set_s(&mut d, "notes", body.get("notes").and_then(Value::as_str).unwrap_or("").trim());
            d.insert("lines", lines.into_iter().map(Bson::Document).collect::<Vec<_>>());
            party_in_metal(&state, &tid, cus_id, &metal).await;
        }
        "retail" => {
            let metal = match check_metal_value(&co, body.get("metal").and_then(Value::as_str).unwrap_or(&co.default_metal)) {
                Ok(m) => m,
                Err(e) => return e.into_response("create_retail"),
            };
            let date = body.get("date").and_then(Value::as_str).filter(|s| valid_day(s)).map(ToString::to_string).unwrap_or_else(ist_today);
            let no_tax = body.get("noTax").and_then(Value::as_bool).unwrap_or(false);
            let discount = body.get("discountPaise").and_then(Value::as_i64).unwrap_or(0).clamp(0, MAX_MONEY);
            let raw_lines = body.get("lines").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
            let empty_party = Document::new();
            let (lines, total, _) = match price_order_or_invoice_lines(&state, &co, &tid, "retail", &metal, &empty_party, no_tax, discount, raw_lines).await {
                Ok(v) => v,
                Err(e) => return e.into_response("price_retail"),
            };
            let fine = sum_lines_fine(&lines);
            d.insert("c", metal_to_bson(&metal));
            d.insert("type", "retail");
            d.insert("status", "issued");
            d.insert("date", &date);
            set_s(&mut d, "name", &title_words(body.get("name").and_then(Value::as_str).unwrap_or("")));
            set_s(&mut d, "bus_n", body.get("businessName").and_then(Value::as_str).unwrap_or("").trim());
            set_s(&mut d, "city", body.get("city").and_then(Value::as_str).unwrap_or("").trim());
            let (phones, phk) = clean_phones(body.get("phones"));
            if !phones.is_empty() { d.insert("phones", phones); }
            if !phk.is_empty() { d.insert("phk", phk); }
            set_b(&mut d, "no_tax", no_tax);
            set_i(&mut d, "disc", discount);
            set_i(&mut d, "amt", total);
            set_i(&mut d, "fine", fine);
            set_s(&mut d, "notes", body.get("notes").and_then(Value::as_str).unwrap_or("").trim());
            d.insert("lines", lines.into_iter().map(Bson::Document).collect::<Vec<_>>());
        }
        "payments" | "wages" => {
            let metal = match check_metal_value(&co, body.get("metal").and_then(Value::as_str).unwrap_or(&co.default_metal)) {
                Ok(m) => m,
                Err(e) => return e.into_response("create_pay"),
            };
            let party_col = if kind == "wages" { "employees" } else { "customers" };
            let cus_id = body.get("customerId").or_else(|| body.get("employeeId")).and_then(Value::as_str).unwrap_or("").trim();
            if get_live_doc(&state, &tid, party_col, cus_id).await.ok().flatten().is_none() {
                return fail_resp(400, "Select a valid party from this company");
            }
            let (parts, amt, fine, cut_fine, cut_amt, method) = parse_payment_parts(&body);
            if amt == 0 && fine == 0 && cut_fine == 0 && cut_amt == 0 {
                return fail_resp(400, "Enter an amount or fine weight");
            }
            let date = body.get("date").and_then(Value::as_str).filter(|s| valid_day(s)).map(ToString::to_string).unwrap_or_else(ist_today);
            let dir = match body.get("direction").or_else(|| body.get("type")).and_then(Value::as_str).unwrap_or("received") {
                "paid" => "paid",
                _ => "received",
            };
            d.insert("c", metal_to_bson(&metal));
            d.insert("cus_id", cus_id);
            d.insert("dir", dir);
            d.insert("date", &date);
            set_i(&mut d, "amt", amt);
            set_i(&mut d, "fine", fine);
            set_i(&mut d, "cut_fine", cut_fine);
            set_i(&mut d, "cut_amt", cut_amt);
            set_i(&mut d, "rate", body.get("ratePaise").and_then(Value::as_i64).unwrap_or(0).clamp(0, MAX_MONEY));
            set_i(&mut d, "rate_m", body.get("rateMilli").and_then(Value::as_i64).unwrap_or(0).clamp(0, MAX_MONEY * 10));
            set_i(&mut d, "ret", body.get("returnPaise").and_then(Value::as_i64).unwrap_or(0).clamp(0, MAX_MONEY));
            if !parts.is_empty() { d.insert("parts", parts); }
            let cash = parse_cash_notes_bson(body.get("cash"));
            if !cash.is_empty() { d.insert("cash", cash); }
            set_s(&mut d, "method", &method);
            set_s(&mut d, "inv_id", body.get("invoiceId").and_then(Value::as_str).unwrap_or("").trim());
            set_s(&mut d, "notes", body.get("notes").and_then(Value::as_str).unwrap_or("").trim());
            if kind == "payments" { party_in_metal(&state, &tid, cus_id, &metal).await; }
        }
        _ => {}
    }

    if let Err(e) = state.db.insert_doc(&state.db.main_ks, &kind, &id, &d).await {
        return AppErr::from(e).into_response("create_core");
    }
    let path = format!("/api/records/{kind}");
    match apply_doc_stock_and_ledger(&state, &actor, &kind, &d, 1, &path).await {
        Ok(Some(bal)) => {
            d.insert("bal", bal);
            let _ = state.db.upsert_doc_unchecked(&state.db.main_ks, &kind, &id, &d).await;
        }
        Ok(None) => {}
        Err(e) => {
            let _ = state.db.delete_doc(&state.db.main_ks, &kind, &id).await;
            return e.into_response("create_core_post");
        }
    }
    state.redis.index_record_search(&tid, &kind, &id, &d);
    state.redis.publish_changed(&tid, "records", &tab_header(&headers), true);
    let names = load_name_maps(&state, &tid, std::slice::from_ref(&d)).await;
    let out = record_to_json(&kind, &d, &names);
    spawn_audit(&state.db, &actor, &format!("created {kind}"), &kind, &id, &code, "POST", &path, None::<&Value>, Some(&out));
    ok_val(StatusCode::CREATED, &format!("{code} created"), out)
}

/// PATCH /api/records/{kind}/{id}
pub async fn update_core_record(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((kind, id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Response {
    if !valid_core_kind(&kind) { return fail_resp(404, "Unknown module"); }
    let actor = match auth_kind(&state, &Method::PATCH, &headers, &kind, true).await { Ok(a) => a, Err(r) => return r };
    let tid = actor.tenant_id.clone();
    let Some(before) = get_live_doc(&state, &tid, &kind, &id).await.ok().flatten() else {
        return fail_resp(404, "Record not found");
    };
    if before.contains_key("aes_accept") {
        return fail_resp(409, "Accepted on AES: take the acceptance back first");
    }
    let path = format!("/api/records/{kind}/{id}");
    if let Err(e) = apply_doc_stock_and_ledger(&state, &actor, &kind, &before, -1, &path).await {
        return e.into_response("update_core_unpost");
    }

    let mut after = before.clone();
    after.insert("u_at", bson_now_ms());
    match kind.as_str() {
        "customers" => {
            if let Some(s) = body.get("name").and_then(Value::as_str) {
                let n = title_words(s);
                if n.chars().count() < 2 {
                    let _ = apply_doc_stock_and_ledger(&state, &actor, &kind, &before, 1, &path).await;
                    return fail_resp(400, "Enter a party name (at least 2 characters)");
                }
                after.insert("name", n);
            }
            for (jk, bk) in [
                ("businessName", "bus_n"), ("address", "addr"), ("city", "city"),
                ("state", "state"), ("notes", "notes"), ("status", "status"),
            ] {
                if let Some(s) = body.get(jk).and_then(Value::as_str) { set_s(&mut after, bk, s.trim()); }
            }
            if let Some(s) = body.get("email").and_then(Value::as_str) { set_s(&mut after, "email", &s.trim().to_ascii_lowercase()); }
            if let Some(s) = body.get("gstin").and_then(Value::as_str) { set_s(&mut after, "gstin", &s.trim().to_ascii_uppercase()); }
            if let Some(s) = body.get("username").and_then(Value::as_str) { set_s(&mut after, "uname", &s.trim().to_ascii_lowercase()); }
            if let Some(s) = body.get("partyType").and_then(Value::as_str) { set_s(&mut after, "p_type", clean_party_type(s)); }
            if body.get("phones").is_some() {
                let (phones, phk) = clean_phones(body.get("phones"));
                if phones.is_empty() { after.remove("phones"); } else { after.insert("phones", phones); }
                if phk.is_empty() { after.remove("phk"); } else { after.insert("phk", phk); }
            }
            if let Some(n) = body.get("creditLimitPaise").and_then(Value::as_i64) { set_i(&mut after, "cr_lim", n.clamp(0, MAX_MONEY)); }
            if let Some(n) = body.get("debitLimitPaise").and_then(Value::as_i64) { set_i(&mut after, "dr_lim", n.clamp(0, MAX_MONEY)); }
            if body.get("creditFineMg").is_some() { set_i64_map_field(&mut after, "cr_fine", body.get("creditFineMg")); }
            if body.get("debitFineMg").is_some() { set_i64_map_field(&mut after, "dr_fine", body.get("debitFineMg")); }
            // Keep closing = opening + posted delta when opening balances are edited.
            if let Some(new_op_ax) = body.get("openingAmounts") {
                let old_op = before.get_document("op_ax").cloned().unwrap_or_default();
                let mut cl_ax = before.get_document("cl_ax").cloned().unwrap_or_default();
                let new_op = clean_i64_map(Some(new_op_ax)).unwrap_or_default();
                for (k, v) in &old_op {
                    let delta = v.as_i64().unwrap_or(0);
                    let nv = gi64(&cl_ax, k) - delta;
                    if nv == 0 { cl_ax.remove(k); } else { cl_ax.insert(k.clone(), nv); }
                }
                for (k, v) in &new_op {
                    let delta = v.as_i64().unwrap_or(0);
                    let nv = gi64(&cl_ax, k) + delta;
                    if nv == 0 { cl_ax.remove(k); } else { cl_ax.insert(k.clone(), nv); }
                }
                if new_op.is_empty() { after.remove("op_ax"); } else { after.insert("op_ax", new_op); }
                if cl_ax.is_empty() { after.remove("cl_ax"); } else { after.insert("cl_ax", cl_ax); }
                let op_sum = sum_i64_map(&after, "op_ax");
                let cl_sum = sum_i64_map(&after, "cl_ax");
                set_i(&mut after, "op_amt", op_sum);
                set_i(&mut after, "cl_amt", cl_sum);
            }
            if let Some(nf) = body.get("openingFineGoldMg").and_then(Value::as_i64) {
                let dlt = nf.clamp(-MAX_WEIGHT, MAX_WEIGHT) - gi64(&before, "op_fg");
                set_i(&mut after, "op_fg", nf.clamp(-MAX_WEIGHT, MAX_WEIGHT));
                set_i(&mut after, "cl_fg", gi64(&before, "cl_fg") + dlt);
            }
            if let Some(nf) = body.get("openingFineSilverMg").and_then(Value::as_i64) {
                let dlt = nf.clamp(-MAX_WEIGHT, MAX_WEIGHT) - gi64(&before, "op_fs");
                set_i(&mut after, "op_fs", nf.clamp(-MAX_WEIGHT, MAX_WEIGHT));
                set_i(&mut after, "cl_fs", gi64(&before, "cl_fs") + dlt);
            }
            if let Some(new_op_fx) = body.get("openingFine") {
                let old_op = before.get_document("op_fx").cloned().unwrap_or_default();
                let mut cl_fx = before.get_document("cl_fx").cloned().unwrap_or_default();
                let new_op = clean_i64_map(Some(new_op_fx)).unwrap_or_default();
                for (k, v) in &old_op {
                    let nv = gi64(&cl_fx, k) - v.as_i64().unwrap_or(0);
                    if nv == 0 { cl_fx.remove(k); } else { cl_fx.insert(k.clone(), nv); }
                }
                for (k, v) in &new_op {
                    let nv = gi64(&cl_fx, k) + v.as_i64().unwrap_or(0);
                    if nv == 0 { cl_fx.remove(k); } else { cl_fx.insert(k.clone(), nv); }
                }
                if new_op.is_empty() { after.remove("op_fx"); } else { after.insert("op_fx", new_op); }
                if cl_fx.is_empty() { after.remove("cl_fx"); } else { after.insert("cl_fx", cl_fx); }
            }
        }
        "products" => {
            if let Some(s) = body.get("name").and_then(Value::as_str) {
                let n = title_words(s);
                if n.chars().count() >= 2 { after.insert("name", n); }
            }
            apply_product_fields(&mut after, &body);
        }
        "payments" | "wages" => {
            if let Some(s) = body.get("date").and_then(Value::as_str).filter(|s| valid_day(s)) { after.insert("date", s); }
            if let Some(s) = body.get("notes").and_then(Value::as_str) { set_s(&mut after, "notes", s.trim()); }
            if let Some(s) = body.get("direction").or_else(|| body.get("type")).and_then(Value::as_str) {
                after.insert("dir", if s == "paid" { "paid" } else { "received" });
            }
            if body.get("parts").is_some() || body.get("amountPaise").is_some() || body.get("fineMg").is_some() {
                let (parts, amt, fine, cut_fine, cut_amt, method) = parse_payment_parts(&body);
                if !parts.is_empty() { after.insert("parts", parts); } else { after.remove("parts"); }
                set_i(&mut after, "amt", amt);
                set_i(&mut after, "fine", fine);
                set_i(&mut after, "cut_fine", cut_fine);
                set_i(&mut after, "cut_amt", cut_amt);
                if !method.is_empty() { set_s(&mut after, "method", &method); }
            }
            if body.get("cash").is_some() {
                let cash = parse_cash_notes_bson(body.get("cash"));
                if cash.is_empty() { after.remove("cash"); } else { after.insert("cash", cash); }
            }
            if let Some(n) = body.get("returnPaise").and_then(Value::as_i64) { set_i(&mut after, "ret", n.clamp(0, MAX_MONEY)); }
        }
        _ => {
            for (jk, bk) in [
                ("name", "name"), ("businessName", "bus_n"), ("city", "city"), ("notes", "notes"),
                ("date", "date"), ("dueDate", "due"), ("type", "type"), ("status", "status"),
            ] {
                if let Some(s) = body.get(jk).and_then(Value::as_str) { set_s(&mut after, bk, s.trim()); }
            }
            if let Some(n) = body.get("discountPaise").and_then(Value::as_i64) { set_i(&mut after, "disc", n.clamp(0, MAX_MONEY)); }
            if let Some(b) = body.get("noTax").and_then(Value::as_bool) { set_b(&mut after, "no_tax", b); }
            if let Some(raw_lines) = body.get("lines").and_then(Value::as_array) {
                let co = match load_company(&state.db, &state.auth, &tid).await {
                    Ok(c) => c,
                    Err(e) => return AppErr::Internal(e).into_response("update_core_co"),
                };
                let metal = metal_from_bson(&gstr(&after, "c"));
                let party = get_live_doc(&state, &tid, "customers", &gstr(&after, "cus_id")).await.ok().flatten().unwrap_or_default();
                let no_tax = gbool(&after, "no_tax");
                let disc = gi64(&after, "disc");
                let (lines, total, igst) = match price_order_or_invoice_lines(&state, &co, &tid, &kind, &metal, &party, no_tax, disc, raw_lines).await {
                    Ok(v) => v,
                    Err(e) => {
                        let _ = apply_doc_stock_and_ledger(&state, &actor, &kind, &before, 1, &path).await;
                        return e.into_response("update_core_lines");
                    }
                };
                let fine = sum_lines_fine(&lines);
                after.insert("lines", lines.into_iter().map(Bson::Document).collect::<Vec<_>>());
                set_i(&mut after, "amt", total);
                set_i(&mut after, "fine", fine);
                set_b(&mut after, "igst", igst);
                after.remove("total");
                after.remove("inter");
            }
        }
    }

    let _ = state.db.upsert_doc_unchecked(&state.db.main_ks, &kind, &id, &after).await;
    match apply_doc_stock_and_ledger(&state, &actor, &kind, &after, 1, &path).await {
        Ok(Some(bal)) => {
            after.insert("bal", bal);
            let _ = state.db.upsert_doc_unchecked(&state.db.main_ks, &kind, &id, &after).await;
        }
        Ok(None) => {}
        Err(e) => {
            let _ = state.db.upsert_doc_unchecked(&state.db.main_ks, &kind, &id, &before).await;
            let _ = apply_doc_stock_and_ledger(&state, &actor, &kind, &before, 1, &path).await;
            return e.into_response("update_core_repost");
        }
    }
    state.redis.index_record_search(&tid, &kind, &id, &after);
    state.redis.publish_changed(&tid, "records", &tab_header(&headers), true);
    let names = load_name_maps(&state, &tid, std::slice::from_ref(&after)).await;
    let out = record_to_json(&kind, &after, &names);
    spawn_audit(&state.db, &actor, &format!("updated {kind}"), &kind, &id, &gstr(&after, "code"), "PATCH", &path, None::<&Value>, Some(&out));
    ok_val(StatusCode::OK, &format!("{} updated", gstr(&after, "code")), out)
}

/// PATCH /api/records/{kind}
pub async fn bulk_update_core(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(kind): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    if !valid_core_kind(&kind) { return fail_resp(404, "Unknown module"); }
    let actor = match auth_kind(&state, &Method::PATCH, &headers, &kind, true).await { Ok(a) => a, Err(r) => return r };
    let ids: Vec<String> = body
        .get("ids")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(ToString::to_string).collect())
        .unwrap_or_default();
    if ids.is_empty() || ids.len() > 200 { return fail_resp(400, "Select 1 to 200 records"); }
    let mut updated = 0usize;
    for id in ids {
        let res = state
            .db
            .update_doc_with(&state.db.main_ks, &kind, &id, |old| {
                if gstr(old, "tid") != actor.tenant_id || !is_live(old) { return Ok(None); }
                let mut n = old.clone();
                if kind == "products" { apply_product_fields(&mut n, &body); }
                else {
                    if let Some(c) = body.get("category").and_then(Value::as_str) { set_s(&mut n, "cat", c.trim()); }
                    if let Some(g) = body.get("group").and_then(Value::as_str) { set_s(&mut n, "grp", &group_path(g)); }
                    if let Some(t) = body.get("taxBps").and_then(Value::as_i64) { set_i(&mut n, "tax", t.clamp(0, 10_000)); }
                }
                n.insert("u_at", bson_now_ms());
                Ok(Some((n, ())))
            })
            .await;
        if let Ok(Some((_, after, _))) = res {
            state.redis.index_record_search(&actor.tenant_id, &kind, &id, &after);
            updated += 1;
        }
    }
    state.redis.publish_changed(&actor.tenant_id, "records", &tab_header(&headers), true);
    ok_val(StatusCode::OK, &format!("Updated {updated} records"), json!({ "updated": updated }))
}

/// DELETE /api/records/{kind}/{id}
pub async fn delete_core_record(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((kind, id)): Path<(String, String)>,
) -> Response {
    if !valid_core_kind(&kind) { return fail_resp(404, "Unknown module"); }
    let actor = match auth_kind(&state, &Method::DELETE, &headers, &kind, true).await { Ok(a) => a, Err(r) => return r };
    let tid = actor.tenant_id.clone();
    let Some(before) = get_live_doc(&state, &tid, &kind, &id).await.ok().flatten() else {
        return fail_resp(404, "Record not found");
    };
    if before.contains_key("aes_accept") {
        return fail_resp(409, "Accepted on AES: take the acceptance back first");
    }
    let path = format!("/api/records/{kind}/{id}");
    if let Err(e) = apply_doc_stock_and_ledger(&state, &actor, &kind, &before, -1, &path).await {
        return e.into_response("delete_core_reverse");
    }
    let mut del_doc = before.clone();
    del_doc.insert("is_delete", true);
    del_doc.insert("d_at", bson_now_ms());
    del_doc.insert("d_by", &actor.user_id);
    del_doc.insert("u_at", bson_now_ms());
    let _ = state.db.upsert_doc_unchecked(&state.db.main_ks, &kind, &id, &del_doc).await;
    state.redis.remove_record_search(&id).await;
    state.redis.publish_changed(&tid, "records", &tab_header(&headers), true);
    let code = gstr(&before, "code");
    spawn_audit(&state.db, &actor, &format!("deleted {kind}"), &kind, &id, &code, "DELETE", &path, None::<&Value>, None::<&Value>);
    ok_val(StatusCode::OK, &format!("{code} deleted"), Value::Null)
}

/// POST /api/records/invoices/{id}/issue
pub async fn issue_invoice(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let actor = match auth_kind(&state, &Method::POST, &headers, "invoices", true).await { Ok(a) => a, Err(r) => return r };
    let Some(before) = get_live_doc(&state, &actor.tenant_id, "invoices", &id).await.ok().flatten() else {
        return fail_resp(404, "Invoice not found");
    };
    if gstr(&before, "status") != "draft" { return fail_resp(409, "This invoice is already issued"); }
    let mut after = before.clone();
    after.insert("status", "issued");
    after.insert("u_at", bson_now_ms());
    let path = format!("/api/records/invoices/{id}/issue");
    match apply_doc_stock_and_ledger(&state, &actor, "invoices", &after, 1, &path).await {
        Ok(Some(bal)) => { after.insert("bal", bal); }
        Ok(None) => {}
        Err(e) => return e.into_response("issue_invoice"),
    }
    let _ = state.db.upsert_doc_unchecked(&state.db.main_ks, "invoices", &id, &after).await;
    state.redis.index_record_search(&actor.tenant_id, "invoices", &id, &after);
    state.redis.publish_changed(&actor.tenant_id, "records", &tab_header(&headers), true);
    let names = load_name_maps(&state, &actor.tenant_id, std::slice::from_ref(&after)).await;
    ok_val(StatusCode::OK, "Invoice issued", record_to_json("invoices", &after, &names))
}

/// POST /api/records/estimates/{id}/convert
pub async fn convert_estimate(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let actor = match auth_kind(&state, &Method::POST, &headers, "invoices", true).await { Ok(a) => a, Err(r) => return r };
    let tid = actor.tenant_id.clone();
    let Some(est) = get_live_doc(&state, &tid, "estimates", &id).await.ok().flatten() else {
        return fail_resp(404, "Estimate not found");
    };
    if !gstr(&est, "conv_id").is_empty() { return fail_resp(409, "This estimate was already converted"); }
    let inv_id = new_uuid();
    let inv_code = code_of("INV", &inv_id);
    let now = bson_now_ms();
    let mut inv = est.clone();
    inv.insert("_id", &inv_id);
    inv.insert("code", &inv_code);
    inv.insert("status", "issued");
    inv.insert("c_at", now);
    inv.insert("u_at", now);
    inv.remove("conv_id");
    let path = format!("/api/records/estimates/{id}/convert");
    if let Err(e) = state.db.insert_doc(&state.db.main_ks, "invoices", &inv_id, &inv).await {
        return AppErr::from(e).into_response("convert_estimate");
    }
    match apply_doc_stock_and_ledger(&state, &actor, "invoices", &inv, 1, &path).await {
        Ok(Some(bal)) => {
            inv.insert("bal", bal);
            let _ = state.db.upsert_doc_unchecked(&state.db.main_ks, "invoices", &inv_id, &inv).await;
        }
        Ok(None) => {}
        Err(e) => {
            let _ = state.db.delete_doc(&state.db.main_ks, "invoices", &inv_id).await;
            return e.into_response("convert_estimate_post");
        }
    }
    let _ = state
        .db
        .update_doc_with(&state.db.main_ks, "estimates", &id, |old| {
            let mut n = old.clone();
            n.insert("conv_id", &inv_id);
            n.insert("status", "converted");
            n.insert("u_at", now);
            Ok(Some((n, ())))
        })
        .await;
    state.redis.index_record_search(&tid, "invoices", &inv_id, &inv);
    state.redis.publish_changed(&tid, "records", &tab_header(&headers), true);
    let names = load_name_maps(&state, &tid, std::slice::from_ref(&inv)).await;
    ok_val(StatusCode::CREATED, &format!("Converted to {inv_code}"), record_to_json("invoices", &inv, &names))
}

/// POST /api/records/products/{id}/stock
pub async fn adjust_stock(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let actor = match auth_kind(&state, &Method::POST, &headers, "products", true).await { Ok(a) => a, Err(r) => return r };
    let touch = body.get("touchBps").and_then(Value::as_i64).unwrap_or(0);
    let delta = body.get("deltaMg").or_else(|| body.get("weightMg")).and_then(Value::as_i64).unwrap_or(0);
    let pcs = body.get("pieces").or_else(|| body.get("deltaPcs")).and_then(Value::as_i64).unwrap_or(0);
    match move_stock(&state, &actor.tenant_id, &id, touch, delta, pcs).await {
        Ok(Some((_, after))) => {
            state.redis.index_record_search(&actor.tenant_id, "products", &id, &after);
            state.redis.publish_changed(&actor.tenant_id, "records", &tab_header(&headers), true);
            let names = load_name_maps(&state, &actor.tenant_id, std::slice::from_ref(&after)).await;
            ok_val(StatusCode::OK, "Stock updated", record_to_json("products", &after, &names))
        }
        Ok(None) => fail_resp(404, "Product not found"),
        Err(e) => e.into_response("adjust_stock"),
    }
}

#[derive(Deserialize)]
pub struct HistoryQuery { pub limit: Option<i64> }

/// GET /api/records/{kind}/{id}/history?limit=
pub async fn core_history(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((kind, id)): Path<(String, String)>,
    Query(q): Query<HistoryQuery>,
) -> Response {
    if !valid_core_kind(&kind) { return fail_resp(404, "Unknown module"); }
    let actor = match auth_kind(&state, &Method::GET, &headers, &kind, false).await { Ok(a) => a, Err(r) => return r };
    let limit = q.limit.unwrap_or(DEFAULT_LIST_LIMIT).clamp(1, MAX_LIST_LIMIT) as i32;
    let mut rows = state
        .db
        .query_idx_docs(
            &state.db.main_ks,
            "audit",
            "tid_1_rec_id_1_at_-1__id_-1",
            encode_str_key(&actor.tenant_id),
            Some(encode_str_key(&id)),
            None,
            false,
            false,
            Some(limit),
        )
        .await
        .unwrap_or_default();
    rows.sort_by(|a, b| gdt_ms(&b.0, "at").cmp(&gdt_ms(&a.0, "at")));
    let data: Vec<Value> = rows
        .into_iter()
        .map(|(d, _)| json!({
            "id": gstr(&d, "_id"),
            "action": gstr(&d, "action"),
            "actor": gstr(&d, "act_n"),
            "detail": gstr(&d, "detail"),
            "at": bson_dt_rfc(&d, "at"),
        }))
        .collect();
    ok_val(StatusCode::OK, "History", data)
}

fn marginer_json_to_bson(v: &Value) -> Option<Bson> {
    let obj = v.as_object()?;
    let id = obj.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from).unwrap_or_else(new_uuid);
    let mut d = doc! { "id": id, "u_at": bson_now_ms() };
    set_s(&mut d, "name", obj.get("name").and_then(Value::as_str).unwrap_or("").trim());
    set_b(&mut d, "main", obj.get("primary").and_then(Value::as_bool).unwrap_or(false));
    set_i(&mut d, "mat", obj.get("materialPaise").and_then(Value::as_i64).unwrap_or(0));
    set_i(&mut d, "oth", obj.get("otherPaise").and_then(Value::as_i64).unwrap_or(0));
    set_i(&mut d, "cash", obj.get("cashMarginBps").and_then(Value::as_i64).unwrap_or(0));
    set_i(&mut d, "debit", obj.get("debitMarginBps").and_then(Value::as_i64).unwrap_or(0));
    set_i(&mut d, "gst", obj.get("gstBps").and_then(Value::as_i64).unwrap_or(0));
    set_i(&mut d, "pcs_kg", obj.get("piecesPerKg").and_then(Value::as_i64).unwrap_or(0));
    set_s(&mut d, "notes", obj.get("notes").and_then(Value::as_str).unwrap_or(""));
    if let Some(gs) = obj.get("groups").and_then(Value::as_array) {
        let gb: Vec<Bson> = gs.iter().filter_map(|g| {
            let go = g.as_object()?;
            let mut gd = doc! { "id": go.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from).unwrap_or_else(new_uuid) };
            set_s(&mut gd, "name", go.get("name").and_then(Value::as_str).unwrap_or("").trim());
            if let Some(ls) = go.get("lines").and_then(Value::as_array) {
                let lb: Vec<Bson> = ls.iter().filter_map(|l| {
                    let lo = l.as_object()?;
                    let mut ld = doc! { "id": lo.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from).unwrap_or_else(new_uuid) };
                    set_s(&mut ld, "kind", lo.get("kind").and_then(Value::as_str).unwrap_or("weight"));
                    set_s(&mut ld, "name", lo.get("name").and_then(Value::as_str).unwrap_or("").trim());
                    set_i(&mut ld, "pcs", lo.get("pieces").and_then(Value::as_i64).unwrap_or(0));
                    set_i(&mut ld, "qty", lo.get("qty").and_then(Value::as_i64).unwrap_or(0));
                    set_s(&mut ld, "unit", lo.get("unit").and_then(Value::as_str).unwrap_or(""));
                    set_i(&mut ld, "rate", lo.get("ratePaise").and_then(Value::as_i64).unwrap_or(0));
                    set_i(&mut ld, "rate_m", lo.get("rateMilli").and_then(Value::as_i64).unwrap_or(0));
                    set_i(&mut ld, "cr_rate", lo.get("creditPaise").and_then(Value::as_i64).unwrap_or(0));
                    set_i(&mut ld, "cr_rate_m", lo.get("creditMilli").and_then(Value::as_i64).unwrap_or(0));
                    set_i(&mut ld, "days", lo.get("days").and_then(Value::as_i64).unwrap_or(0));
                    Some(Bson::Document(ld))
                }).collect();
                if !lb.is_empty() { gd.insert("lines", lb); }
            }
            Some(Bson::Document(gd))
        }).collect();
        if !gb.is_empty() { d.insert("grps", gb); }
    }
    Some(Bson::Document(d))
}

/// PUT /api/records/products/{id}/marginers
pub async fn save_marginers(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let actor = match auth_kind(&state, &Method::PUT, &headers, "products", true).await { Ok(a) => a, Err(r) => return r };
    let list: Vec<Bson> = body
        .get("marginers")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(marginer_json_to_bson).collect())
        .unwrap_or_default();
    let res = state
        .db
        .update_doc_with(&state.db.main_ks, "products", &id, |old| {
            if gstr(old, "tid") != actor.tenant_id || !is_live(old) { return Ok(None); }
            let mut n = old.clone();
            if list.is_empty() { n.remove("mgn"); } else { n.insert("mgn", list.clone()); }
            n.insert("u_at", bson_now_ms());
            Ok(Some((n, ())))
        })
        .await;
    if !matches!(res, Ok(Some(_))) { return fail_resp(404, "Product not found"); }
    state.redis.publish_changed(&actor.tenant_id, "records", &tab_header(&headers), true);
    ok_val(StatusCode::OK, "Marginers saved", Value::Null)
}

/// POST /api/records/products/{id}/processes
pub async fn add_process(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let actor = match auth_kind(&state, &Method::POST, &headers, "products", true).await { Ok(a) => a, Err(r) => return r };
    let pid = new_uuid();
    let mut step = doc! { "id": &pid, "u_at": bson_now_ms() };
    for (jk, bk) in [("name", "name"), ("type", "type"), ("status", "status"), ("customerId", "cus_id"), ("employeeId", "emp_id"), ("notes", "notes")] {
        set_s(&mut step, bk, body.get(jk).and_then(Value::as_str).unwrap_or("").trim());
    }
    set_i(&mut step, "seq", body.get("seq").and_then(Value::as_i64).unwrap_or(0));
    set_i(&mut step, "rate", body.get("ratePaise").and_then(Value::as_i64).unwrap_or(0));
    let res = state
        .db
        .update_doc_with(&state.db.main_ks, "products", &id, |old| {
            if gstr(old, "tid") != actor.tenant_id || !is_live(old) { return Ok(None); }
            let mut n = old.clone();
            let mut prc = n.get_array("prc").cloned().unwrap_or_default();
            prc.push(Bson::Document(step.clone()));
            n.insert("prc", prc);
            n.insert("u_at", bson_now_ms());
            Ok(Some((n, ())))
        })
        .await;
    if !matches!(res, Ok(Some(_))) { return fail_resp(404, "Product not found"); }
    state.redis.publish_changed(&actor.tenant_id, "records", &tab_header(&headers), true);
    ok_val(StatusCode::CREATED, "Process added", json!({ "id": pid }))
}

/// PUT /api/records/products/{id}/processes
pub async fn save_job(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let actor = match auth_kind(&state, &Method::PUT, &headers, "products", true).await { Ok(a) => a, Err(r) => return r };
    let steps: Vec<Bson> = body
        .get("processes")
        .or_else(|| body.get("steps"))
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| {
                    let obj = v.as_object()?;
                    let mut d = json_to_bson_doc(obj);
                    if gstr(&d, "id").is_empty() { d.insert("id", new_uuid()); }
                    if let Some(s) = obj.get("customerId").and_then(Value::as_str) { d.remove("customerId"); set_s(&mut d, "cus_id", s.trim()); }
                    if let Some(s) = obj.get("employeeId").and_then(Value::as_str) { d.remove("employeeId"); set_s(&mut d, "emp_id", s.trim()); }
                    if let Some(s) = obj.get("employeeIds").and_then(Value::as_array) {
                        d.remove("employeeIds");
                        let es: Vec<Bson> = s.iter().filter_map(Value::as_str).map(|x| Bson::String(x.to_string())).collect();
                        if !es.is_empty() { d.insert("emp_ids", es); }
                    }
                    d.insert("u_at", bson_now_ms());
                    Some(Bson::Document(d))
                })
                .collect()
        })
        .unwrap_or_default();
    let res = state
        .db
        .update_doc_with(&state.db.main_ks, "products", &id, |old| {
            if gstr(old, "tid") != actor.tenant_id || !is_live(old) { return Ok(None); }
            let mut n = old.clone();
            n.insert("prc", steps.clone());
            n.insert("u_at", bson_now_ms());
            Ok(Some((n, ())))
        })
        .await;
    if !matches!(res, Ok(Some(_))) { return fail_resp(404, "Product not found"); }
    state.redis.publish_changed(&actor.tenant_id, "records", &tab_header(&headers), true);
    ok_val(StatusCode::OK, "Processes saved", Value::Null)
}

/// PATCH /api/records/products/{id}/processes/{pid}
pub async fn update_process(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((id, pid)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Response {
    let actor = match auth_kind(&state, &Method::PATCH, &headers, "products", true).await { Ok(a) => a, Err(r) => return r };
    let res = state
        .db
        .update_doc_with(&state.db.main_ks, "products", &id, |old| {
            if gstr(old, "tid") != actor.tenant_id || !is_live(old) { return Ok(None); }
            let mut n = old.clone();
            let mut prc = n.get_array("prc").cloned().unwrap_or_default();
            for item in &mut prc {
                if let Some(d) = item.as_document_mut().filter(|d| gstr(d, "id") == pid) {
                    for (jk, bk) in [("name", "name"), ("notes", "notes"), ("status", "status"), ("customerId", "cus_id"), ("employeeId", "emp_id")] {
                        if let Some(s) = body.get(jk).and_then(Value::as_str) { set_s(d, bk, s.trim()); }
                    }
                    d.insert("u_at", bson_now_ms());
                }
            }
            n.insert("prc", prc);
            n.insert("u_at", bson_now_ms());
            Ok(Some((n, ())))
        })
        .await;
    if !matches!(res, Ok(Some(_))) { return fail_resp(404, "Product not found"); }
    state.redis.publish_changed(&actor.tenant_id, "records", &tab_header(&headers), true);
    ok_val(StatusCode::OK, "Process updated", Value::Null)
}

/// DELETE /api/records/products/{id}/processes/{pid}
pub async fn delete_process(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((id, pid)): Path<(String, String)>,
) -> Response {
    let actor = match auth_kind(&state, &Method::DELETE, &headers, "products", true).await { Ok(a) => a, Err(r) => return r };
    let res = state
        .db
        .update_doc_with(&state.db.main_ks, "products", &id, |old| {
            if gstr(old, "tid") != actor.tenant_id || !is_live(old) { return Ok(None); }
            let mut n = old.clone();
            let prc: Vec<Bson> = n
                .get_array("prc")
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter(|x| x.as_document().is_none_or(|d| gstr(d, "id") != pid))
                .collect();
            n.insert("prc", prc);
            n.insert("u_at", bson_now_ms());
            Ok(Some((n, ())))
        })
        .await;
    if !matches!(res, Ok(Some(_))) { return fail_resp(404, "Product not found"); }
    state.redis.publish_changed(&actor.tenant_id, "records", &tab_header(&headers), true);
    ok_val(StatusCode::OK, "Process removed", Value::Null)
}

fn sub_doc_delta(op: &mut Document, s_op: &Document, s_cl: &Document) {
    let mut keys: Vec<String> = s_op.keys().chain(s_cl.keys()).cloned().collect();
    keys.sort();
    keys.dedup();
    for k in keys {
        let delta = gi64(s_cl, &k) - gi64(s_op, &k);
        let nv = gi64(op, &k) - delta;
        if nv == 0 { op.remove(&k); } else { op.insert(k, nv); }
    }
}

/// POST /api/records/{kind}/{id}/settle
pub async fn settle_party(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((kind, id)): Path<(String, String)>,
) -> Response {
    let Some(docs_cols) = settle_kinds_for(&kind) else {
        return fail_resp(404, "Unsupported action");
    };
    let actor = match auth_kind(&state, &Method::POST, &headers, &kind, true).await { Ok(a) => a, Err(r) => return r };
    for &c in docs_cols {
        if let Err(r) = require_write(&actor, c) { return r; }
    }
    let tid = actor.tenant_id.clone();
    let Some(party) = get_live_doc(&state, &tid, &kind, &id).await.ok().flatten() else {
        return fail_resp(404, "Party not found");
    };
    let mut to_close: Vec<(&'static str, String)> = Vec::new();
    for &col in docs_cols {
        let rows = state
            .db
            .query_idx_docs(&state.db.main_ks, col, "tid_1_cus_id_1", encode_str_key(&tid), Some(encode_str_key(&id)), crate::docdb::successor(&encode_str_key(&id)), false, false, None)
            .await
            .unwrap_or_default();
        for (r, _) in rows {
            if is_live(&r) && gstr(&r, "cus_id") == id && gstr(&r, "status") != "draft" {
                to_close.push((col, gstr(&r, "_id")));
            }
        }
    }
    let mut charges: Vec<String> = Vec::new();
    if kind == "customers" {
        let wrows = state
            .db
            .query_idx_docs(&state.db.main_ks, "works", "tid_1_prc_cus_1", encode_str_key(&tid), Some(encode_str_key(&id)), crate::docdb::successor(&encode_str_key(&id)), false, false, None)
            .await
            .unwrap_or_default();
        for (w, _) in wrows {
            if !gbool(&w, "is_delete") && gi64(&w, "prc_c_amt") > 0 && gstr(&w, "prc_c_stl").is_empty() {
                charges.push(gstr(&w, "_id"));
            }
        }
    }
    if to_close.is_empty() && charges.is_empty() {
        return fail_resp(422, &format!("Nothing to settle: no {} since the last settlement", docs_cols.join(" or ")));
    }
    let sid = new_uuid();
    let scode = code_of("STL", &sid);
    let now = bson_now_ms();
    let mut stl = doc! {
        "_id": &sid, "tid": &tid, "code": &scode, "type": &kind, "cus_id": &id,
        "status": "completed", "date": ist_today(), "stl_n": (to_close.len() + charges.len()) as i64,
        "c_at": now, "u_at": now,
    };
    for k in ["op_amt", "op_fg", "op_fs", "cl_amt", "cl_fg", "cl_fs"] { set_i(&mut stl, k, gi64(&party, k)); }
    for k in ["op_fx", "cl_fx", "op_ax", "cl_ax"] {
        if let Ok(sub) = party.get_document(k) { if !sub.is_empty() { stl.insert(k, sub.clone()); } }
    }
    if let Err(e) = state.db.insert_doc(&state.db.main_ks, "settlements", &sid, &stl).await {
        return AppErr::from(e).into_response("settle_insert");
    }
    for (col, rid) in &to_close {
        let _ = state.db.update_doc_with(&state.db.main_ks, col, rid, |old| {
            let mut n = old.clone();
            n.insert("is_settle", true);
            n.insert("stl_id", &sid);
            n.insert("u_at", now);
            Ok(Some((n, ())))
        }).await;
        state.redis.remove_record_search(rid).await;
    }
    for wid in &charges {
        let _ = state.db.update_doc_with(&state.db.main_ks, "works", wid, |old| {
            let mut n = old.clone();
            n.insert("prc_c_stl", &sid);
            n.insert("u_at", now);
            Ok(Some((n, ())))
        }).await;
    }
    let _ = state.db.update_doc_with(&state.db.main_ks, &kind, &id, |old| {
        let mut n = old.clone();
        set_i(&mut n, "op_amt", gi64(old, "cl_amt"));
        set_i(&mut n, "op_fg", gi64(old, "cl_fg"));
        set_i(&mut n, "op_fs", gi64(old, "cl_fs"));
        match old.get_document("cl_fx") { Ok(s) if !s.is_empty() => { n.insert("op_fx", s.clone()); } _ => { n.remove("op_fx"); } }
        match old.get_document("cl_ax") { Ok(s) if !s.is_empty() => { n.insert("op_ax", s.clone()); } _ => { n.remove("op_ax"); } }
        n.insert("u_at", now);
        Ok(Some((n, ())))
    }).await;
    state.redis.publish_changed(&tid, "records", &tab_header(&headers), true);
    let names = load_name_maps(&state, &tid, std::slice::from_ref(&stl)).await;
    let out = record_to_json("settlements", &stl, &names);
    spawn_audit(&state.db, &actor, &format!("settled {kind}"), &kind, &id, &format!("{scode} · {} closed", to_close.len()), "POST", &format!("/api/records/{kind}/{id}/settle"), None::<&Value>, Some(&out));
    let cname = gstr(&party, "name");
    ok_val(StatusCode::OK, &format!("{cname} settled: {} closed. The closing balance is now the opening balance.", to_close.len()), out)
}

/// POST /api/records/retail/{id}/pay
pub async fn pay_retail(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let actor = match auth_kind(&state, &Method::POST, &headers, "retail", true).await { Ok(a) => a, Err(r) => return r };
    let amt = body.get("amountPaise").and_then(Value::as_i64).unwrap_or(0);
    if amt <= 0 { return fail_resp(400, "Enter a positive payment amount"); }
    let pid = new_uuid();
    let method = body.get("method").and_then(Value::as_str).unwrap_or("Cash").trim();
    let date = body.get("date").and_then(Value::as_str).filter(|s| valid_day(s)).map(ToString::to_string).unwrap_or_else(ist_today);
    let mut part = doc! { "id": &pid, "amt": amt, "method": method, "date": &date, "by": &actor.name, "at": bson_now_ms() };
    set_s(&mut part, "notes", body.get("notes").and_then(Value::as_str).unwrap_or("").trim());
    let res = state
        .db
        .update_doc_with(&state.db.main_ks, "retail", &id, |old| {
            if gstr(old, "tid") != actor.tenant_id || !is_live(old) { return Ok(None); }
            let mut n = old.clone();
            let mut pays = n.get_array("pays").cloned().unwrap_or_default();
            pays.push(Bson::Document(part.clone()));
            let paid: i64 = pays.iter().filter_map(Bson::as_document).map(|p| gi64(p, "amt")).sum();
            n.insert("pays", pays);
            set_i(&mut n, "paid", paid);
            n.insert("u_at", bson_now_ms());
            Ok(Some((n, ())))
        })
        .await;
    if !matches!(res, Ok(Some(_))) { return fail_resp(404, "Retail bill not found"); }
    state.redis.publish_changed(&actor.tenant_id, "records", &tab_header(&headers), true);
    ok_val(StatusCode::CREATED, "Payment added", json!({ "id": pid }))
}

/// DELETE /api/records/retail/{id}/pay/{pid}
pub async fn unpay_retail(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((id, pid)): Path<(String, String)>,
) -> Response {
    let actor = match auth_kind(&state, &Method::DELETE, &headers, "retail", true).await { Ok(a) => a, Err(r) => return r };
    let res = state
        .db
        .update_doc_with(&state.db.main_ks, "retail", &id, |old| {
            if gstr(old, "tid") != actor.tenant_id || !is_live(old) { return Ok(None); }
            let mut n = old.clone();
            let pays: Vec<Bson> = n
                .get_array("pays")
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter(|x| x.as_document().is_none_or(|d| gstr(d, "id") != pid))
                .collect();
            let paid: i64 = pays.iter().filter_map(Bson::as_document).map(|p| gi64(p, "amt")).sum();
            if pays.is_empty() { n.remove("pays"); } else { n.insert("pays", pays); }
            set_i(&mut n, "paid", paid);
            n.insert("u_at", bson_now_ms());
            Ok(Some((n, ())))
        })
        .await;
    if !matches!(res, Ok(Some(_))) { return fail_resp(404, "Retail bill not found"); }
    state.redis.publish_changed(&actor.tenant_id, "records", &tab_header(&headers), true);
    ok_val(StatusCode::OK, "Payment removed", Value::Null)
}

/// POST /api/records/{kind}/{id}/comments
pub async fn add_comment(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((kind, id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await { Ok(a) => a, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = require_read(&actor, &kind) { return r; }
    let text = body.get("text").and_then(Value::as_str).unwrap_or("").trim();
    if text.is_empty() || text.len() > 1000 { return fail_resp(400, "Enter a comment (up to 1000 characters)"); }
    let cid = new_uuid();
    let comment = doc! { "id": &cid, "by": &actor.name, "text": text, "at": bson_now_ms() };
    let res = state
        .db
        .update_doc_with(&state.db.main_ks, &kind, &id, |old| {
            if gstr(old, "tid") != actor.tenant_id || !is_live(old) { return Ok(None); }
            let mut n = old.clone();
            let mut cs = n.get_array("cmts").cloned().unwrap_or_default();
            cs.push(Bson::Document(comment.clone()));
            n.insert("cmts", cs);
            n.insert("u_at", bson_now_ms());
            Ok(Some((n, ())))
        })
        .await;
    if !matches!(res, Ok(Some(_))) { return fail_resp(404, "Record not found"); }
    state.redis.publish_changed(&actor.tenant_id, "records", &tab_header(&headers), true);
    ok_val(StatusCode::CREATED, "Comment added", json!({ "id": cid }))
}

/// POST /api/records/{kind}/{id}/email
pub async fn email_record(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((kind, id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await { Ok(a) => a, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "record-email", 60, 3600, &state.redis).await { return r; }
    if let Err(r) = require_read(&actor, &kind) { return r; }
    let to = body.get("to").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
    if !valid_email(&to) { return fail_resp(400, "Enter a valid email address"); }
    let Some(doc_obj) = get_live_doc(&state, &actor.tenant_id, &kind, &id).await.ok().flatten() else {
        return fail_resp(404, "Record not found");
    };
    let code = gstr(&doc_obj, "code");
    let subject = body.get("subject").and_then(Value::as_str).filter(|s| !s.trim().is_empty()).map(ToString::to_string).unwrap_or_else(|| format!("AnnexOne {kind} {code}"));
    let msg = body.get("message").and_then(Value::as_str).unwrap_or("Please find your document details attached from AnnexOne.");
    if let Err(e) = send_mail(&state.cfg, &to, &subject, msg).await {
        tracing::error!("email_record failed: {e}");
        return fail_resp(500, "Could not send email right now");
    }
    ok_val(StatusCode::OK, &format!("Email sent to {to}"), Value::Null)
}

#[derive(Deserialize)]
pub struct SettlementQuery {
    #[serde(rename = "type")]
    pub kind_type: Option<String>,
    pub party: Option<String>,
    pub limit: Option<i64>,
}

/// GET /api/settlements?type=&party=&limit=
pub async fn list_settlements(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<SettlementQuery>,
) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await { Ok(a) => a, Err(r) => return r };
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await { return r; }
    if let Err(r) = enforce_plan(&actor, "", &state.db, &state.redis, &state.auth).await { return r; }
    let stype = q.kind_type.as_deref().unwrap_or("customers");
    let party = q.party.as_deref().unwrap_or("").trim();
    if let Err(r) = require_read(&actor, if stype == "employees" { "employees" } else { "customers" }) { return r; }
    let limit = q.limit.unwrap_or(DEFAULT_LIST_LIMIT).clamp(1, MAX_LIST_LIMIT) as usize;
    let mut rows = state.db.find_docs_by_tid(&state.db.main_ks, "settlements", &actor.tenant_id).await.unwrap_or_default();
    rows.retain(|(d, _)| {
        !gbool(d, "is_delete")
            && (q.kind_type.is_none() || gstr(d, "type") == stype || (gstr(d, "type").is_empty() && gstr(d, "kind") == stype))
            && (party.is_empty() || gstr(d, "cus_id") == party)
    });
    rows.sort_by(|a, b| gdt_ms(&b.0, "c_at").cmp(&gdt_ms(&a.0, "c_at")).then_with(|| gstr(&a.0, "_id").cmp(&gstr(&b.0, "_id"))));
    let docs: Vec<Document> = rows.into_iter().take(limit).map(|(d, _)| d).collect();
    let names = load_name_maps(&state, &actor.tenant_id, &docs).await;
    let data: Vec<Value> = docs.iter().map(|d| record_to_json("settlements", d, &names)).collect();
    ok_val(StatusCode::OK, &format!("{} settlements", data.len()), data)
}

/// GET /api/settlements/{id}
pub async fn get_settlement(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await { Ok(a) => a, Err(r) => return r };
    let tid = &actor.tenant_id;
    let Some((d, _)) = state.db.get_doc(&state.db.main_ks, "settlements", &id).await.ok().flatten() else {
        return fail_resp(404, "Settlement not found");
    };
    if gstr(&d, "tid") != *tid || gbool(&d, "is_delete") { return fail_resp(404, "Settlement not found"); }
    let stype = {
        let t = gstr(&d, "type");
        if t.is_empty() { gstr(&d, "kind") } else { t }
    };
    let Some(cols) = settle_kinds_for(&stype) else { return fail_resp(404, "Settlement not found"); };
    if let Err(r) = require_read(&actor, &stype) { return r; }
    let party_doc = get_live_doc(&state, tid, &stype, &gstr(&d, "cus_id")).await.ok().flatten();
    let mut closed: Vec<(&'static str, Document)> = Vec::new();
    for &col in cols {
        let rows = state
            .db
            .query_idx_docs(&state.db.main_ks, col, "tid_1_stl_id_1", encode_str_key(tid), Some(encode_str_key(&id)), crate::docdb::successor(&encode_str_key(&id)), false, false, None)
            .await
            .unwrap_or_default();
        for (r, _) in rows {
            if gstr(&r, "stl_id") == id { closed.push((col, r)); }
        }
    }
    closed.sort_by(|a, b| gstr(&a.1, "date").cmp(&gstr(&b.1, "date")).then_with(|| gdt_ms(&a.1, "c_at").cmp(&gdt_ms(&b.1, "c_at"))).then_with(|| gstr(&a.1, "_id").cmp(&gstr(&b.1, "_id"))));
    let raw_docs: Vec<Document> = closed.iter().map(|(_, r)| r.clone()).collect();
    let names = load_name_maps(&state, tid, &raw_docs).await;
    let docs_json: Vec<Value> = closed.iter().map(|(col, r)| record_to_json(col, r, &names)).collect();
    let s_names = load_name_maps(&state, tid, std::slice::from_ref(&d)).await;
    let s_json = record_to_json("settlements", &d, &s_names);
    let party_json = party_doc.as_ref().map(|p| record_to_json(&stype, p, &s_names)).unwrap_or(Value::Null);
    ok_val(StatusCode::OK, &gstr(&d, "code"), json!({ "settlement": s_json, "party": party_json, "docs": docs_json }))
}

/// DELETE /api/settlements/{id}
pub async fn undo_settlement(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await { Ok(a) => a, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::DELETE, &headers, &actor) { return r; }
    let tid = &actor.tenant_id;
    let Some((d, _)) = state.db.get_doc(&state.db.main_ks, "settlements", &id).await.ok().flatten() else {
        return fail_resp(404, "Settlement not found");
    };
    if gstr(&d, "tid") != *tid || gbool(&d, "is_delete") { return fail_resp(404, "Settlement not found"); }
    let stype = {
        let t = gstr(&d, "type");
        if t.is_empty() { gstr(&d, "kind") } else { t }
    };
    let Some(cols) = settle_kinds_for(&stype) else { return fail_resp(404, "Settlement not found"); };
    if let Err(r) = require_write(&actor, &stype) { return r; }
    for &c in cols {
        if let Err(r) = require_write(&actor, c) { return r; }
    }
    let cus_id = gstr(&d, "cus_id");
    let created_ms = gdt_ms(&d, "c_at");
    let others = state
        .db
        .query_idx_docs(&state.db.main_ks, "settlements", "tid_1_cus_id_1_c_at_-1", encode_str_key(tid), Some(encode_str_key(&cus_id)), crate::docdb::successor(&encode_str_key(&cus_id)), false, false, None)
        .await
        .unwrap_or_default();
    if others.iter().any(|(o, _)| !gbool(o, "is_delete") && gdt_ms(o, "c_at") > created_ms) {
        return fail_resp(422, "Undo the newer settlement of this party first");
    }
    let now = bson_now_ms();
    let mut reopened = 0usize;
    for &col in cols {
        let rows = state
            .db
            .query_idx_docs(&state.db.main_ks, col, "tid_1_stl_id_1", encode_str_key(tid), Some(encode_str_key(&id)), crate::docdb::successor(&encode_str_key(&id)), false, false, None)
            .await
            .unwrap_or_default();
        for (r, _) in rows {
            if gstr(&r, "stl_id") != id { continue; }
            let rid = gstr(&r, "_id");
            if let Ok(Some((_, after, _))) = state.db.update_doc_with(&state.db.main_ks, col, &rid, |old| {
                let mut n = old.clone();
                n.remove("is_settle");
                n.remove("stl_id");
                n.insert("u_at", now);
                Ok(Some((n, ())))
            }).await {
                state.redis.index_record_search(tid, col, &rid, &after);
                reopened += 1;
            }
        }
    }
    if stype == "customers" {
        let wrows = state.db.query_idx_docs(&state.db.main_ks, "works", "tid_1_prc_cus_1", encode_str_key(tid), Some(encode_str_key(&cus_id)), crate::docdb::successor(&encode_str_key(&cus_id)), false, false, None).await.unwrap_or_default();
        for (w, _) in wrows {
            if gstr(&w, "prc_c_stl") == id {
                let wid = gstr(&w, "_id");
                let _ = state.db.update_doc_with(&state.db.main_ks, "works", &wid, |old| {
                    let mut n = old.clone();
                    n.remove("prc_c_stl");
                    n.insert("u_at", now);
                    Ok(Some((n, ())))
                }).await;
            }
        }
    }
    let s_op_fx = d.get_document("op_fx").cloned().unwrap_or_default();
    let s_cl_fx = d.get_document("cl_fx").cloned().unwrap_or_default();
    let s_op_ax = d.get_document("op_ax").cloned().unwrap_or_default();
    let s_cl_ax = d.get_document("cl_ax").cloned().unwrap_or_default();
    let _ = state.db.update_doc_with(&state.db.main_ks, &stype, &cus_id, |old| {
        let mut n = old.clone();
        set_i(&mut n, "op_amt", gi64(old, "op_amt") - (gi64(&d, "cl_amt") - gi64(&d, "op_amt")));
        set_i(&mut n, "op_fg", gi64(old, "op_fg") - (gi64(&d, "cl_fg") - gi64(&d, "op_fg")));
        set_i(&mut n, "op_fs", gi64(old, "op_fs") - (gi64(&d, "cl_fs") - gi64(&d, "op_fs")));
        let mut fx = old.get_document("op_fx").cloned().unwrap_or_default();
        sub_doc_delta(&mut fx, &s_op_fx, &s_cl_fx);
        if fx.is_empty() { n.remove("op_fx"); } else { n.insert("op_fx", fx); }
        let mut ax = old.get_document("op_ax").cloned().unwrap_or_default();
        sub_doc_delta(&mut ax, &s_op_ax, &s_cl_ax);
        if ax.is_empty() { n.remove("op_ax"); } else { n.insert("op_ax", ax); }
        n.insert("u_at", now);
        Ok(Some((n, ())))
    }).await;
    let _ = state.db.update_doc_with(&state.db.main_ks, "settlements", &id, |old| {
        let mut n = old.clone();
        n.insert("is_delete", true);
        n.insert("d_at", now);
        n.insert("d_by", &actor.user_id);
        n.insert("u_at", now);
        Ok(Some((n, ())))
    }).await;
    state.redis.publish_changed(tid, "records", &tab_header(&headers), true);
    let scode = gstr(&d, "code");
    spawn_audit(&state.db, &actor, "undid settlement", &stype, &cus_id, &format!("{scode} · {reopened} reopened"), "DELETE", &format!("/api/settlements/{id}"), None::<&Value>, None::<&Value>);
    ok_val(StatusCode::OK, &format!("Settlement {scode} undone; its documents are back"), Value::Null)
}

/// POST /api/ai/reorder (creates purchase orders from AI reorder plan)
pub async fn ai_send_reorder(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await { Ok(a) => a, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "ai-send", 20, 600, &state.redis).await { return r; }
    if let Err(r) = enforce_plan(&actor, "orders", &state.db, &state.redis, &state.auth).await { return r; }
    if let Err(r) = require_write(&actor, "orders") { return r; }
    let items = body.get("items").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
    if items.is_empty() { return fail_resp(400, "Select at least one reorder item"); }
    let mut grouped: FxHashMap<String, Vec<&Value>> = FxHashMap::default();
    for it in items {
        let sup = it.get("supplierId").or_else(|| it.get("customerId")).and_then(Value::as_str).unwrap_or("").trim();
        if !sup.is_empty() { grouped.entry(sup.to_string()).or_default().push(it); }
    }
    let mut created = 0usize;
    let now = bson_now_ms();
    let today = ist_today();
    for (sup_id, lines) in grouped {
        let oid = new_uuid();
        let code = code_of("ORD", &oid);
        let ldocs: Vec<Bson> = lines
            .into_iter()
            .map(|v| Bson::Document(doc! {
                "pro_id": v.get("productId").and_then(Value::as_str).unwrap_or(""),
                "desc": v.get("name").and_then(Value::as_str).unwrap_or("Item"),
                "wt": v.get("weightMg").and_then(Value::as_i64).unwrap_or(0),
                "pcs": v.get("pieces").and_then(Value::as_i64).unwrap_or(1),
            }))
            .collect();
        let odoc = doc! {
            "_id": &oid, "tid": &actor.tenant_id, "code": &code, "type": "purchase",
            "status": "open", "cus_id": &sup_id, "date": &today, "lines": ldocs,
            "c_at": now, "u_at": now, "c_by": &actor.user_id,
        };
        if state.db.insert_doc(&state.db.main_ks, "orders", &oid, &odoc).await.is_ok() {
            state.redis.index_record_search(&actor.tenant_id, "orders", &oid, &odoc);
            created += 1;
        }
    }
    state.redis.publish_changed(&actor.tenant_id, "records", &tab_header(&headers), true);
    ok_val(StatusCode::CREATED, &format!("Created {created} purchase order(s)"), json!({ "created": created }))
}
