use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::Response;
use axum::Json;
use bson::{doc, Bson, Document};
use rustc_hash::FxHashMap;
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
    auth_kind, bson_dt_rfc, check_metal_value, gbool, gdt_ms, get_kind_impl, get_live_doc, gi64,
    gstr, invoice_sign, is_live, list_kind_impl, load_name_maps, move_rack, move_stock,
    party_in_metal, post_balance, price_order_or_invoice_lines, record_to_json, set_b, set_i,
    set_s, touch_of_line, ListQuery,
};

const CORE_KINDS: &[&str] = &[
    "customers",
    "products",
    "invoices",
    "retail",
    "estimates",
    "payments",
    "wages",
];

fn valid_core_kind(kind: &str) -> bool {
    CORE_KINDS.contains(&kind)
}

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

fn sum_lines(lines: &[Document]) -> (i64, i64, i64) {
    let mut sub = 0i64;
    let mut tax = 0i64;
    let mut fine = 0i64;
    for ln in lines {
        sub += gi64(ln, "amt");
        tax += gi64(ln, "tax_amt");
        fine += gi64(ln, "fine");
    }
    (sub, tax, fine)
}

async fn apply_doc_stock_and_ledger(
    state: &AppState,
    actor: &AuthedActor,
    kind: &str,
    d: &Document,
    sign: i64, // +1 post, -1 reverse
    path: &str,
) -> Result<(), AppErr> {
    let tid = &actor.tenant_id;
    let metal = metal_from_bson(&gstr(d, "c"));
    let code = gstr(d, "code");
    match kind {
        "invoices" => {
            if gstr(d, "status") == "draft" {
                return Ok(());
            }
            let dir = invoice_sign(&gstr(d, "type")) * sign;
            let cus_id = gstr(d, "cus_id");
            let total = gi64(d, "total");
            let fine = gi64(d, "fine");
            if !cus_id.is_empty() && (total != 0 || fine != 0) {
                let _ = post_balance(state, actor, &cus_id, &code, &metal, dir * total, dir * fine, path).await?;
            }
            if let Ok(lines) = d.get_array("lines") {
                for ln in lines.iter().filter_map(Bson::as_document) {
                    let pid = gstr(ln, "pro_id");
                    if pid.is_empty() { continue; }
                    let wt = gi64(ln, "wt");
                    let pcs = gi64(ln, "pcs");
                    let touch = touch_of_line(ln);
                    let stock_delta = -dir * wt;
                    let pcs_delta = -dir * pcs;
                    let _ = move_stock(state, tid, &pid, touch, stock_delta, pcs_delta).await?;
                    let rid = gstr(ln, "rac_id");
                    if !rid.is_empty() {
                        let _ = move_rack(state, actor, &rid, &pid, touch, stock_delta, pcs_delta, &code, path).await;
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
                    let wt = gi64(ln, "wt");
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
            let dir = if gstr(d, "type") == "paid" { 1 } else { -1 } * sign;
            let cus_id = gstr(d, "cus_id");
            let amt = gi64(d, "amt");
            let fine = gi64(d, "fine");
            if !cus_id.is_empty() && (amt != 0 || fine != 0) {
                let _ = post_balance(state, actor, &cus_id, &code, &metal, dir * amt, dir * fine, path).await?;
            }
        }
        "wages" => {
            let dir = if gstr(d, "type") == "paid" { 1 } else { -1 } * sign;
            let cus_id = gstr(d, "cus_id");
            let amt = gi64(d, "amt");
            let fine = gi64(d, "fine");
            if !cus_id.is_empty() && (amt != 0 || fine != 0) {
                let _ = post_balance(state, actor, &cus_id, &code, &metal, dir * amt, dir * fine, path).await?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// GET /api/records/{kind}
pub async fn list_core_record(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(kind): Path<String>,
    Query(q): Query<ListQuery>,
) -> Response {
    if !valid_core_kind(&kind) {
        return fail_resp(404, "Unknown module");
    }
    list_kind_impl(&state, &headers, &kind, q).await
}

/// GET /api/records/{kind}/{id}
pub async fn get_core_record(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((kind, id)): Path<(String, String)>,
) -> Response {
    if !valid_core_kind(&kind) {
        return fail_resp(404, "Unknown module");
    }
    get_kind_impl(&state, &headers, &kind, &id).await
}

/// POST /api/records/{kind}
pub async fn create_core_record(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(kind): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    if !valid_core_kind(&kind) {
        return fail_resp(404, "Unknown module");
    }
    let actor = match auth_kind(&state, &Method::POST, &headers, &kind, true).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    let tid = actor.tenant_id.clone();
    let co = match load_company(&state.db, &state.auth, &tid).await {
        Ok(c) => c,
        Err(e) => return AppErr::Internal(e).into_response("create_core_co"),
    };
    let id = new_uuid();
    let code = code_of(prefix_for(&kind), &id);
    let now = bson_now_ms();
    let mut d = doc! {
        "_id": &id,
        "tid": &tid,
        "code": &code,
        "c_at": now,
        "u_at": now,
        "c_by": &actor.user_id,
    };

    match kind.as_str() {
        "customers" => {
            let name = title_words(body.get("name").and_then(Value::as_str).unwrap_or(""));
            if name.chars().count() < 2 {
                return fail_resp(400, "Enter a party name (at least 2 characters)");
            }
            let metal = match check_metal_value(&co, body.get("metal").and_then(Value::as_str).unwrap_or(&co.default_metal)) {
                Ok(m) => m,
                Err(e) => return e.into_response("create_customer"),
            };
            d.insert("name", &name);
            d.insert("c", metal_to_bson(&metal));
            set_s(&mut d, "bus_n", body.get("businessName").and_then(Value::as_str).unwrap_or("").trim());
            set_s(&mut d, "type", body.get("type").and_then(Value::as_str).unwrap_or("customer"));
            set_s(&mut d, "email", &body.get("email").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase());
            set_s(&mut d, "gstin", &body.get("gstin").and_then(Value::as_str).unwrap_or("").trim().to_ascii_uppercase());
            set_s(&mut d, "uname", &body.get("username").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase());
            set_s(&mut d, "addr", body.get("address").and_then(Value::as_str).unwrap_or("").trim());
            set_s(&mut d, "city", body.get("city").and_then(Value::as_str).unwrap_or("").trim());
            set_s(&mut d, "state", body.get("state").and_then(Value::as_str).unwrap_or("").trim());
            set_s(&mut d, "pin", body.get("pincode").and_then(Value::as_str).unwrap_or("").trim());
            set_s(&mut d, "notes", body.get("notes").and_then(Value::as_str).unwrap_or("").trim());
            if let Some(phones) = body.get("phones").and_then(Value::as_array) {
                let ps: Vec<Bson> = phones.iter().filter_map(Value::as_str).map(|s| Bson::String(s.trim().to_string())).filter(|v| v.as_str().is_some_and(|s| !s.is_empty())).collect();
                if !ps.is_empty() { d.insert("phones", ps); }
            }
            let op_amt = body.get("openingAmountPaise").and_then(Value::as_i64).unwrap_or(0).clamp(-MAX_MONEY, MAX_MONEY);
            let op_fine = body.get("openingFineMg").and_then(Value::as_i64).unwrap_or(0).clamp(-MAX_WEIGHT, MAX_WEIGHT);
            set_i(&mut d, "op_amt", op_amt);
            set_i(&mut d, "cl_amt", op_amt);
            if metal == "Gold" {
                set_i(&mut d, "op_fine", op_fine);
                set_i(&mut d, "cl_fine", op_fine);
            } else if metal == "Silver" {
                set_i(&mut d, "op_sfine", op_fine);
                set_i(&mut d, "cl_sfine", op_fine);
            }
        }
        "products" => {
            let name = title_words(body.get("name").and_then(Value::as_str).unwrap_or(""));
            if name.chars().count() < 2 {
                return fail_resp(400, "Enter a product name");
            }
            let metal = match check_metal_value(&co, body.get("metal").and_then(Value::as_str).unwrap_or(&co.default_metal)) {
                Ok(m) => m,
                Err(e) => return e.into_response("create_product"),
            };
            d.insert("name", &name);
            d.insert("c", metal_to_bson(&metal));
            set_s(&mut d, "cat", body.get("category").and_then(Value::as_str).unwrap_or("").trim());
            set_s(&mut d, "grp", body.get("group").and_then(Value::as_str).unwrap_or("").trim());
            set_s(&mut d, "purity", body.get("purity").and_then(Value::as_str).unwrap_or("").trim());
            set_s(&mut d, "hsn", body.get("hsn").and_then(Value::as_str).unwrap_or("").trim());
            set_s(&mut d, "qr", body.get("qrCode").and_then(Value::as_str).unwrap_or("").trim());
            set_s(&mut d, "notes", body.get("notes").and_then(Value::as_str).unwrap_or("").trim());
            set_i(&mut d, "tax", body.get("taxBps").and_then(Value::as_i64).unwrap_or(0).clamp(0, 10_000));
            set_i(&mut d, "rate", body.get("ratePaise").and_then(Value::as_i64).unwrap_or(0).clamp(0, MAX_MONEY));
            set_i(&mut d, "min_wt", body.get("minStockMg").and_then(Value::as_i64).unwrap_or(0).clamp(0, MAX_WEIGHT));
            set_b(&mut d, "no_wt", body.get("noWeight").and_then(Value::as_bool).unwrap_or(false));
            if let Some(stocks) = body.get("stocks").and_then(Value::as_array) {
                let mut sb = Vec::new();
                for st in stocks {
                    sb.push(Bson::Document(doc! {
                        "touch": st.get("touchBps").and_then(Value::as_i64).unwrap_or(0),
                        "wt": st.get("weightMg").and_then(Value::as_i64).unwrap_or(0),
                        "pcs": st.get("pieces").and_then(Value::as_i64).unwrap_or(0),
                    }));
                }
                if !sb.is_empty() { d.insert("stocks", sb); }
            }
            if let Some(imgs) = body.get("images").and_then(Value::as_array) {
                let ib: Vec<Bson> = imgs.iter().filter_map(Value::as_str).map(|s| Bson::String(s.to_string())).collect();
                if !ib.is_empty() { d.insert("imgs", ib); }
            }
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
            let doc_type = body.get("type").and_then(Value::as_str).unwrap_or("sale");
            let status = if kind == "estimates" {
                "open"
            } else {
                body.get("status").and_then(Value::as_str).unwrap_or("issued")
            };
            let no_tax = body.get("noTax").and_then(Value::as_bool).unwrap_or(false);
            let discount = body.get("discountPaise").and_then(Value::as_i64).unwrap_or(0).clamp(0, MAX_MONEY);
            let raw_lines = body.get("lines").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
            let (lines, total, inter) = match price_order_or_invoice_lines(&state, &co, &tid, &kind, &metal, &party, no_tax, discount, raw_lines).await {
                Ok(v) => v,
                Err(e) => return e.into_response("price_lines"),
            };
            let (sub, tax, fine) = sum_lines(&lines);
            d.insert("c", metal_to_bson(&metal));
            d.insert("cus_id", cus_id);
            d.insert("type", doc_type);
            d.insert("status", status);
            d.insert("date", &date);
            set_b(&mut d, "no_tax", no_tax);
            set_b(&mut d, "inter", inter);
            set_i(&mut d, "disc", discount);
            set_i(&mut d, "sub", sub);
            set_i(&mut d, "tax_amt", tax);
            set_i(&mut d, "total", total);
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
            let doc_type = body.get("type").and_then(Value::as_str).unwrap_or("sale");
            let no_tax = body.get("noTax").and_then(Value::as_bool).unwrap_or(false);
            let discount = body.get("discountPaise").and_then(Value::as_i64).unwrap_or(0).clamp(0, MAX_MONEY);
            let raw_lines = body.get("lines").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
            let empty_party = Document::new();
            let (lines, total, _) = match price_order_or_invoice_lines(&state, &co, &tid, "retail", &metal, &empty_party, no_tax, discount, raw_lines).await {
                Ok(v) => v,
                Err(e) => return e.into_response("price_retail"),
            };
            let (sub, tax, fine) = sum_lines(&lines);
            d.insert("c", metal_to_bson(&metal));
            d.insert("type", doc_type);
            d.insert("status", "issued");
            d.insert("date", &date);
            set_s(&mut d, "name", body.get("name").and_then(Value::as_str).unwrap_or("").trim());
            set_s(&mut d, "cus_id", body.get("customerId").and_then(Value::as_str).unwrap_or("").trim());
            set_s(&mut d, "phone", body.get("phone").and_then(Value::as_str).unwrap_or("").trim());
            set_b(&mut d, "no_tax", no_tax);
            set_i(&mut d, "disc", discount);
            set_i(&mut d, "sub", sub);
            set_i(&mut d, "tax_amt", tax);
            set_i(&mut d, "total", total);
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
            let amt = body.get("amountPaise").and_then(Value::as_i64).unwrap_or(0).clamp(-MAX_MONEY, MAX_MONEY);
            let fine = body.get("fineMg").and_then(Value::as_i64).unwrap_or(0).clamp(-MAX_WEIGHT, MAX_WEIGHT);
            if amt == 0 && fine == 0 {
                return fail_resp(400, "Enter an amount or fine weight");
            }
            let date = body.get("date").and_then(Value::as_str).filter(|s| valid_day(s)).map(ToString::to_string).unwrap_or_else(ist_today);
            d.insert("c", metal_to_bson(&metal));
            d.insert("cus_id", cus_id);
            d.insert("type", body.get("type").and_then(Value::as_str).unwrap_or("received"));
            d.insert("date", &date);
            set_i(&mut d, "amt", amt);
            set_i(&mut d, "fine", fine);
            set_s(&mut d, "method", body.get("method").and_then(Value::as_str).unwrap_or("cash"));
            set_s(&mut d, "notes", body.get("notes").and_then(Value::as_str).unwrap_or("").trim());
        }
        _ => {}
    }

    if let Err(e) = state.db.insert_doc(&state.db.main_ks, &kind, &id, &d).await {
        return AppErr::from(e).into_response("create_core");
    }
    let path = format!("/api/records/{kind}");
    if let Err(e) = apply_doc_stock_and_ledger(&state, &actor, &kind, &d, 1, &path).await {
        let _ = state.db.delete_doc(&state.db.main_ks, &kind, &id).await;
        return e.into_response("create_core_post");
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
    if !valid_core_kind(&kind) {
        return fail_resp(404, "Unknown module");
    }
    let actor = match auth_kind(&state, &Method::PATCH, &headers, &kind, true).await {
        Ok(a) => a,
        Err(r) => return r,
    };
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
    for (jk, bk) in [
        ("name", "name"), ("businessName", "bus_n"), ("category", "cat"), ("group", "grp"),
        ("purity", "purity"), ("hsn", "hsn"), ("qrCode", "qr"), ("email", "email"),
        ("gstin", "gstin"), ("username", "uname"), ("address", "addr"), ("city", "city"),
        ("state", "state"), ("pincode", "pin"), ("notes", "notes"), ("method", "method"),
        ("date", "date"), ("type", "type"), ("status", "status"), ("phone", "phone"),
    ] {
        if let Some(s) = body.get(jk).and_then(Value::as_str) {
            set_s(&mut after, bk, s.trim());
        }
    }
    for (jk, bk) in [
        ("amountPaise", "amt"), ("fineMg", "fine"), ("taxBps", "tax"),
        ("ratePaise", "rate"), ("minStockMg", "min_wt"), ("discountPaise", "disc"),
    ] {
        if let Some(n) = body.get(jk).and_then(Value::as_i64) {
            set_i(&mut after, bk, n);
        }
    }
    if let Some(raw_lines) = body.get("lines").and_then(Value::as_array) {
        let co = match load_company(&state.db, &state.auth, &tid).await {
            Ok(c) => c,
            Err(e) => return AppErr::Internal(e).into_response("update_core_co"),
        };
        let metal = metal_from_bson(&gstr(&after, "c"));
        let party = get_live_doc(&state, &tid, "customers", &gstr(&after, "cus_id")).await.ok().flatten().unwrap_or_default();
        let no_tax = body.get("noTax").and_then(Value::as_bool).unwrap_or_else(|| gbool(&after, "no_tax"));
        let disc = gi64(&after, "disc");
        let (lines, total, inter) = match price_order_or_invoice_lines(&state, &co, &tid, &kind, &metal, &party, no_tax, disc, raw_lines).await {
            Ok(v) => v,
            Err(e) => {
                let _ = apply_doc_stock_and_ledger(&state, &actor, &kind, &before, 1, &path).await;
                return e.into_response("update_core_lines");
            }
        };
        let (sub, tax, fine) = sum_lines(&lines);
        after.insert("lines", lines.into_iter().map(Bson::Document).collect::<Vec<_>>());
        set_i(&mut after, "sub", sub);
        set_i(&mut after, "tax_amt", tax);
        set_i(&mut after, "total", total);
        set_i(&mut after, "fine", fine);
        set_b(&mut after, "inter", inter);
    }
    let _ = state.db.upsert_doc_unchecked(&state.db.main_ks, &kind, &id, &after).await;
    if let Err(e) = apply_doc_stock_and_ledger(&state, &actor, &kind, &after, 1, &path).await {
        let _ = state.db.upsert_doc_unchecked(&state.db.main_ks, &kind, &id, &before).await;
        let _ = apply_doc_stock_and_ledger(&state, &actor, &kind, &before, 1, &path).await;
        return e.into_response("update_core_repost");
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
    if !valid_core_kind(&kind) {
        return fail_resp(404, "Unknown module");
    }
    let actor = match auth_kind(&state, &Method::PATCH, &headers, &kind, true).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    let ids: Vec<String> = body
        .get("ids")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(ToString::to_string).collect())
        .unwrap_or_default();
    if ids.is_empty() || ids.len() > 200 {
        return fail_resp(400, "Select 1 to 200 records");
    }
    let mut updated = 0usize;
    for id in ids {
        let res = state
            .db
            .update_doc_with(&state.db.main_ks, &kind, &id, |old| {
                if gstr(old, "tid") != actor.tenant_id || !is_live(old) {
                    return Ok(None);
                }
                let mut n = old.clone();
                if let Some(c) = body.get("category").and_then(Value::as_str) { set_s(&mut n, "cat", c.trim()); }
                if let Some(g) = body.get("group").and_then(Value::as_str) { set_s(&mut n, "grp", g.trim()); }
                if let Some(t) = body.get("taxBps").and_then(Value::as_i64) { set_i(&mut n, "tax", t.clamp(0, 10_000)); }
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
    if !valid_core_kind(&kind) {
        return fail_resp(404, "Unknown module");
    }
    let actor = match auth_kind(&state, &Method::DELETE, &headers, &kind, true).await {
        Ok(a) => a,
        Err(r) => return r,
    };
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
    let actor = match auth_kind(&state, &Method::POST, &headers, "invoices", true).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    let Some(before) = get_live_doc(&state, &actor.tenant_id, "invoices", &id).await.ok().flatten() else {
        return fail_resp(404, "Invoice not found");
    };
    if gstr(&before, "status") != "draft" {
        return fail_resp(409, "This invoice is already issued");
    }
    let mut after = before.clone();
    after.insert("status", "issued");
    after.insert("u_at", bson_now_ms());
    let path = format!("/api/records/invoices/{id}/issue");
    if let Err(e) = apply_doc_stock_and_ledger(&state, &actor, "invoices", &after, 1, &path).await {
        return e.into_response("issue_invoice");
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
    let actor = match auth_kind(&state, &Method::POST, &headers, "invoices", true).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    let tid = actor.tenant_id.clone();
    let Some(est) = get_live_doc(&state, &tid, "estimates", &id).await.ok().flatten() else {
        return fail_resp(404, "Estimate not found");
    };
    if !gstr(&est, "conv_id").is_empty() {
        return fail_resp(409, "This estimate was already converted");
    }
    let inv_id = new_uuid();
    let inv_code = code_of("INV", &inv_id);
    let mut inv = est.clone();
    inv.insert("_id", &inv_id);
    inv.insert("code", &inv_code);
    inv.insert("status", "issued");
    inv.insert("c_at", bson_now_ms());
    inv.insert("u_at", bson_now_ms());
    inv.remove("conv_id");
    let path = format!("/api/records/estimates/{id}/convert");
    if let Err(e) = state.db.insert_doc(&state.db.main_ks, "invoices", &inv_id, &inv).await {
        return AppErr::from(e).into_response("convert_estimate");
    }
    if let Err(e) = apply_doc_stock_and_ledger(&state, &actor, "invoices", &inv, 1, &path).await {
        let _ = state.db.delete_doc(&state.db.main_ks, "invoices", &inv_id).await;
        return e.into_response("convert_estimate_post");
    }
    let _ = state
        .db
        .update_doc_with(&state.db.main_ks, "estimates", &id, |old| {
            let mut n = old.clone();
            n.insert("conv_id", &inv_id);
            n.insert("status", "converted");
            n.insert("u_at", bson_now_ms());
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
    let actor = match auth_kind(&state, &Method::POST, &headers, "products", true).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    let touch = body.get("touchBps").and_then(Value::as_i64).unwrap_or(0);
    let delta = body.get("deltaMg").or_else(|| body.get("weightMg")).and_then(Value::as_i64).unwrap_or(0);
    let pcs = body.get("pieces").or_else(|| body.get("deltaPcs")).and_then(Value::as_i64).unwrap_or(0);
    match move_stock(&state, &actor.tenant_id, &id, touch, delta, pcs).await {
        Ok(Some((_, after))) => {
            state.redis.publish_changed(&actor.tenant_id, "records", &tab_header(&headers), true);
            let names = load_name_maps(&state, &actor.tenant_id, std::slice::from_ref(&after)).await;
            ok_val(StatusCode::OK, "Stock updated", record_to_json("products", &after, &names))
        }
        Ok(None) => fail_resp(404, "Product not found"),
        Err(e) => e.into_response("adjust_stock"),
    }
}

/// GET /api/records/{kind}/{id}/history
pub async fn core_history(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((kind, id)): Path<(String, String)>,
) -> Response {
    if !valid_core_kind(&kind) {
        return fail_resp(404, "Unknown module");
    }
    let actor = match auth_kind(&state, &Method::GET, &headers, &kind, false).await {
        Ok(a) => a,
        Err(r) => return r,
    };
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
            Some(100),
        )
        .await
        .unwrap_or_default();
    rows.sort_by(|a, b| gdt_ms(&b.0, "at").cmp(&gdt_ms(&a.0, "at")));
    let data: Vec<Value> = rows
        .into_iter()
        .map(|(d, _)| {
            json!({
                "id": gstr(&d, "_id"),
                "action": gstr(&d, "action"),
                "actor": gstr(&d, "act_n"),
                "detail": gstr(&d, "detail"),
                "at": bson_dt_rfc(&d, "at"),
            })
        })
        .collect();
    ok_val(StatusCode::OK, "History", data)
}

/// PUT /api/records/products/{id}/marginers
pub async fn save_marginers(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let actor = match auth_kind(&state, &Method::PUT, &headers, "products", true).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    let list: Vec<Bson> = body
        .get("marginers")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| {
                    let obj = v.as_object()?;
                    let mut d = Document::new();
                    for (k, val) in obj {
                        if let Ok(b) = Bson::try_from(val.clone()) { d.insert(k.clone(), b); }
                    }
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
            n.insert("mgn", list.clone());
            n.insert("u_at", bson_now_ms());
            Ok(Some((n, ())))
        })
        .await;
    if !matches!(res, Ok(Some(_))) {
        return fail_resp(404, "Product not found");
    }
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
    let actor = match auth_kind(&state, &Method::POST, &headers, "products", true).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    let pid = new_uuid();
    let mut step = doc! { "id": &pid };
    for (jk, bk) in [("name", "name"), ("customerId", "cus_id"), ("employeeId", "emp_id"), ("notes", "notes")] {
        set_s(&mut step, bk, body.get(jk).and_then(Value::as_str).unwrap_or("").trim());
    }
    set_i(&mut step, "seq", body.get("seq").and_then(Value::as_i64).unwrap_or(0));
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
    if !matches!(res, Ok(Some(_))) {
        return fail_resp(404, "Product not found");
    }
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
    let actor = match auth_kind(&state, &Method::PUT, &headers, "products", true).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    let steps: Vec<Bson> = body
        .get("processes")
        .or_else(|| body.get("steps"))
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| {
                    let obj = v.as_object()?;
                    let mut d = Document::new();
                    for (k, val) in obj {
                        if let Ok(b) = Bson::try_from(val.clone()) { d.insert(k.clone(), b); }
                    }
                    if gstr(&d, "id").is_empty() { d.insert("id", new_uuid()); }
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
    if !matches!(res, Ok(Some(_))) {
        return fail_resp(404, "Product not found");
    }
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
    let actor = match auth_kind(&state, &Method::PATCH, &headers, "products", true).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    let res = state
        .db
        .update_doc_with(&state.db.main_ks, "products", &id, |old| {
            if gstr(old, "tid") != actor.tenant_id || !is_live(old) { return Ok(None); }
            let mut n = old.clone();
            let mut prc = n.get_array("prc").cloned().unwrap_or_default();
            for item in &mut prc {
                if let Some(d) = item.as_document_mut() {
                    if gstr(d, "id") == pid {
                        if let Some(s) = body.get("name").and_then(Value::as_str) { set_s(d, "name", s.trim()); }
                        if let Some(s) = body.get("notes").and_then(Value::as_str) { set_s(d, "notes", s.trim()); }
                        if let Some(s) = body.get("customerId").and_then(Value::as_str) { set_s(d, "cus_id", s.trim()); }
                        if let Some(s) = body.get("employeeId").and_then(Value::as_str) { set_s(d, "emp_id", s.trim()); }
                    }
                }
            }
            n.insert("prc", prc);
            n.insert("u_at", bson_now_ms());
            Ok(Some((n, ())))
        })
        .await;
    if !matches!(res, Ok(Some(_))) {
        return fail_resp(404, "Product not found");
    }
    state.redis.publish_changed(&actor.tenant_id, "records", &tab_header(&headers), true);
    ok_val(StatusCode::OK, "Process updated", Value::Null)
}

/// DELETE /api/records/products/{id}/processes/{pid}
pub async fn delete_process(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((id, pid)): Path<(String, String)>,
) -> Response {
    let actor = match auth_kind(&state, &Method::DELETE, &headers, "products", true).await {
        Ok(a) => a,
        Err(r) => return r,
    };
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
    if !matches!(res, Ok(Some(_))) {
        return fail_resp(404, "Product not found");
    }
    state.redis.publish_changed(&actor.tenant_id, "records", &tab_header(&headers), true);
    ok_val(StatusCode::OK, "Process removed", Value::Null)
}

/// POST /api/records/{kind}/{id}/settle
pub async fn settle_party(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((kind, id)): Path<(String, String)>,
) -> Response {
    if kind != "customers" && kind != "employees" {
        return fail_resp(400, "Select a customer or employee to settle");
    }
    let actor = match auth_kind(&state, &Method::POST, &headers, &kind, true).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    let tid = actor.tenant_id.clone();
    let Some(party) = get_live_doc(&state, &tid, &kind, &id).await.ok().flatten() else {
        return fail_resp(404, "Party not found");
    };
    let sid = new_uuid();
    let now = bson_now_ms();
    let stl = doc! {
        "_id": &sid,
        "tid": &tid,
        "cus_id": &id,
        "kind": &kind,
        "name": gstr(&party, "name"),
        "c_at": now,
        "by": &actor.user_id,
        "by_n": &actor.name,
    };
    let _ = state.db.insert_doc(&state.db.main_ks, "settlements", &sid, &stl).await;
    for col in ["invoices", "payments", "works", "wages"] {
        let rows = state.db.find_docs_by_tid(&state.db.main_ks, col, &tid).await.unwrap_or_default();
        for (r, _) in rows {
            if gstr(&r, "cus_id") == id && is_live(&r) {
                let rid = gstr(&r, "_id");
                let _ = state
                    .db
                    .update_doc_with(&state.db.main_ks, col, &rid, |old| {
                        let mut n = old.clone();
                        n.insert("is_settle", true);
                        n.insert("stl_id", &sid);
                        n.insert("u_at", now);
                        Ok(Some((n, ())))
                    })
                    .await;
                state.redis.remove_record_search(&rid).await;
            }
        }
    }
    let _ = state
        .db
        .update_doc_with(&state.db.main_ks, &kind, &id, |old| {
            let mut n = old.clone();
            n.insert("op_amt", 0i64);
            n.insert("cl_amt", 0i64);
            n.insert("op_fine", 0i64);
            n.insert("cl_fine", 0i64);
            n.insert("op_sfine", 0i64);
            n.insert("cl_sfine", 0i64);
            n.insert("u_at", now);
            Ok(Some((n, ())))
        })
        .await;
    state.redis.publish_changed(&tid, "records", &tab_header(&headers), true);
    ok_val(StatusCode::CREATED, "Account settled", json!({ "id": sid }))
}

/// POST /api/records/retail/{id}/pay
pub async fn pay_retail(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let actor = match auth_kind(&state, &Method::POST, &headers, "retail", true).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    let amt = body.get("amountPaise").and_then(Value::as_i64).unwrap_or(0);
    if amt <= 0 { return fail_resp(400, "Enter a positive payment amount"); }
    let pid = new_uuid();
    let method = body.get("method").and_then(Value::as_str).unwrap_or("cash");
    let date = body.get("date").and_then(Value::as_str).filter(|s| valid_day(s)).map(ToString::to_string).unwrap_or_else(ist_today);
    let part = doc! { "id": &pid, "amt": amt, "m": method, "date": &date };
    let res = state
        .db
        .update_doc_with(&state.db.main_ks, "retail", &id, |old| {
            if gstr(old, "tid") != actor.tenant_id || !is_live(old) { return Ok(None); }
            let mut n = old.clone();
            let mut pays = n.get_array("pays").cloned().unwrap_or_default();
            pays.push(Bson::Document(part.clone()));
            n.insert("pays", pays);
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
    let actor = match auth_kind(&state, &Method::DELETE, &headers, "retail", true).await {
        Ok(a) => a,
        Err(r) => return r,
    };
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
            n.insert("pays", pays);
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
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = require_read(&actor, &kind) { return r; }
    let text = body.get("text").and_then(Value::as_str).unwrap_or("").trim();
    if text.is_empty() || text.len() > 1000 {
        return fail_resp(400, "Enter a comment (up to 1000 characters)");
    }
    let cid = new_uuid();
    let comment = doc! { "id": &cid, "by": &actor.user_id, "by_n": &actor.name, "text": text, "at": bson_now_ms() };
    let res = state
        .db
        .update_doc_with(&state.db.main_ks, &kind, &id, |old| {
            if gstr(old, "tid") != actor.tenant_id || !is_live(old) { return Ok(None); }
            let mut n = old.clone();
            let mut cs = n.get_array("comments").cloned().unwrap_or_default();
            cs.push(Bson::Document(comment.clone()));
            n.insert("comments", cs);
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
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "record-email", 60, 3600, &state.redis).await { return r; }
    if let Err(r) = require_read(&actor, &kind) { return r; }
    let to = body.get("to").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
    if !valid_email(&to) {
        return fail_resp(400, "Enter a valid email address");
    }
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

/// GET /api/settlements
pub async fn list_settlements(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await { return r; }
    if let Err(r) = enforce_plan(&actor, "", &state.db, &state.redis, &state.auth).await { return r; }
    if let Err(r) = require_read(&actor, "customers") { return r; }
    let mut rows = state.db.find_docs_by_tid(&state.db.main_ks, "settlements", &actor.tenant_id).await.unwrap_or_default();
    rows.sort_by(|a, b| gdt_ms(&b.0, "c_at").cmp(&gdt_ms(&a.0, "c_at")));
    let data: Vec<Value> = rows
        .into_iter()
        .take(200)
        .map(|(d, _)| json!({
            "id": gstr(&d, "_id"),
            "customerId": gstr(&d, "cus_id"),
            "kind": gstr(&d, "kind"),
            "name": gstr(&d, "name"),
            "byName": gstr(&d, "by_n"),
            "createdAt": bson_dt_rfc(&d, "c_at"),
        }))
        .collect();
    ok_val(StatusCode::OK, &format!("{} settlements", data.len()), data)
}

/// GET /api/settlements/{id}
pub async fn get_settlement(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    let Some((d, _)) = state.db.get_doc(&state.db.main_ks, "settlements", &id).await.ok().flatten() else {
        return fail_resp(404, "Settlement not found");
    };
    if gstr(&d, "tid") != actor.tenant_id { return fail_resp(404, "Settlement not found"); }
    ok_val(StatusCode::OK, "Settlement", json!({
        "id": gstr(&d, "_id"),
        "customerId": gstr(&d, "cus_id"),
        "kind": gstr(&d, "kind"),
        "name": gstr(&d, "name"),
        "byName": gstr(&d, "by_n"),
        "createdAt": bson_dt_rfc(&d, "c_at"),
    }))
}

/// DELETE /api/settlements/{id}
pub async fn undo_settlement(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_csrf(&Method::DELETE, &headers, &actor) { return r; }
    if let Err(r) = require_write(&actor, "customers") { return r; }
    let Some((d, _)) = state.db.get_doc(&state.db.main_ks, "settlements", &id).await.ok().flatten() else {
        return fail_resp(404, "Settlement not found");
    };
    if gstr(&d, "tid") != actor.tenant_id { return fail_resp(404, "Settlement not found"); }
    for col in ["invoices", "payments", "works", "wages"] {
        let rows = state.db.find_docs_by_tid(&state.db.main_ks, col, &actor.tenant_id).await.unwrap_or_default();
        for (r, _) in rows {
            if gstr(&r, "stl_id") == id {
                let rid = gstr(&r, "_id");
                if let Ok(Some((_, after, _))) = state
                    .db
                    .update_doc_with(&state.db.main_ks, col, &rid, |old| {
                        let mut n = old.clone();
                        n.remove("is_settle");
                        n.remove("stl_id");
                        n.insert("u_at", bson_now_ms());
                        Ok(Some((n, ())))
                    })
                    .await
                {
                    state.redis.index_record_search(&actor.tenant_id, col, &rid, &after);
                }
            }
        }
    }
    let _ = state.db.delete_doc(&state.db.main_ks, "settlements", &id).await;
    state.redis.publish_changed(&actor.tenant_id, "records", &tab_header(&headers), true);
    ok_val(StatusCode::OK, "Settlement undone", Value::Null)
}

/// POST /api/ai/reorder (creates purchase orders from AI reorder plan)
pub async fn ai_send_reorder(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "ai-send", 20, 600, &state.redis).await { return r; }
    if let Err(r) = enforce_plan(&actor, "orders", &state.db, &state.redis, &state.auth).await { return r; }
    if let Err(r) = require_write(&actor, "orders") { return r; }
    let items = body.get("items").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
    if items.is_empty() {
        return fail_resp(400, "Select at least one reorder item");
    }
    let mut grouped: FxHashMap<String, Vec<&Value>> = FxHashMap::default();
    for it in items {
        let sup = it.get("supplierId").or_else(|| it.get("customerId")).and_then(Value::as_str).unwrap_or("").trim();
        if !sup.is_empty() {
            grouped.entry(sup.to_string()).or_default().push(it);
        }
    }
    let mut created = 0usize;
    let now = bson_now_ms();
    let today = ist_today();
    for (sup_id, lines) in grouped {
        let oid = new_uuid();
        let code = code_of("ORD", &oid);
        let ldocs: Vec<Bson> = lines
            .into_iter()
            .map(|v| {
                Bson::Document(doc! {
                    "pro_id": v.get("productId").and_then(Value::as_str).unwrap_or(""),
                    "desc": v.get("name").and_then(Value::as_str).unwrap_or("Item"),
                    "wt": v.get("weightMg").and_then(Value::as_i64).unwrap_or(0),
                    "pcs": v.get("pieces").and_then(Value::as_i64).unwrap_or(1),
                })
            })
            .collect();
        let odoc = doc! {
            "_id": &oid,
            "tid": &actor.tenant_id,
            "code": &code,
            "type": "purchase",
            "status": "open",
            "cus_id": &sup_id,
            "date": &today,
            "lines": ldocs,
            "c_at": now,
            "u_at": now,
            "c_by": &actor.user_id,
        };
        if state.db.insert_doc(&state.db.main_ks, "orders", &oid, &odoc).await.is_ok() {
            state.redis.index_record_search(&actor.tenant_id, "orders", &oid, &odoc);
            created += 1;
        }
    }
    state.redis.publish_changed(&actor.tenant_id, "records", &tab_header(&headers), true);
    ok_val(StatusCode::CREATED, &format!("Created {created} purchase order(s)"), json!({ "created": created }))
}
