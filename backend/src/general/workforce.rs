use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use bson::{doc, Bson, DateTime as BsonDateTime, Document};
use dashmap::DashSet;
use rustc_hash::{FxBuildHasher, FxHashMap};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::auth::{
    authenticate_actor, can_read, can_write, enforce_csrf, enforce_plan, enforce_rate_limit_named,
    load_company, require_read, require_write, tab_header, AuthedActor,
};
use crate::docdb::{encode_datetime_key, encode_str_key, successor};
use crate::general::handlers::AppState;
use crate::models::{metal_from_bson, metal_to_bson, Company};
use crate::ops::{
    bson_now_ms, clean_list, code_of, ist_today, new_uuid, ok_val, qty_label, rev_of, round_fine,
    spawn_audit, title_words, tx, valid_day, valid_email, valid_phone, AppErr, MAX_MONEY,
    MAX_WEIGHT,
};
use crate::general::reminders::{sync_reminder, ReminderLink};
use crate::general::records_ext::{MAX_DELTA, MAX_KEYSET_PAGE, add_closing_amount_metal, add_metal_i64, bson_dt_rfc, bson_map_i64_json, gbool, gdt_ms, get_metal_i64, gi64, gstr, is_live, page_cursor, set_i, set_s, sync_cursor};
use crate::general::ledger::{normalize_rate, rate_milli_of};


static SELF_EMP_SEEN: std::sync::LazyLock<DashSet<String, FxBuildHasher>> =
    std::sync::LazyLock::new(|| DashSet::with_hasher(FxBuildHasher));

#[derive(Deserialize)]
pub struct ListQuery {
    pub q: Option<String>,
    pub after: Option<String>,
    pub since: Option<String>,
    pub page: Option<i64>,
    pub limit: Option<i64>,
}

// ---------- Compact Document helpers ----------

#[inline]
fn set_b(d: &mut Document, k: &str, v: bool) { if v { d.insert(k, true); } else { d.remove(k); } }

// ---------- BSON Record -> the JSON /api/records answers ----------

fn record_to_json(kind: &str, d: &Document, emp_names: &FxHashMap<String, String>) -> Value {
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
    push_s(&mut m, "email", "email");
    if let Ok(arr) = d.get_array("phones") {
        let ps: Vec<String> = arr.iter().filter_map(Bson::as_str).map(String::from).collect();
        if !ps.is_empty() { m.insert("phones".into(), json!(ps)); }
    }
    push_s(&mut m, "address", "addr");
    push_s(&mut m, "notes", "notes");
    push_s(&mut m, "status", "status");
    push_s(&mut m, "date", "date");
    push_s(&mut m, "method", "method");
    push_s(&mut m, "type", "type");
    push_s(&mut m, "doneDate", "dn_d");
    let c = gstr(d, "c");
    if !c.is_empty() { m.insert("metal".into(), json!(metal_from_bson(&c))); }

    push_i(&mut m, "openingPaise", "op_amt");
    push_i(&mut m, "openingFineGoldMg", "op_fg");
    push_i(&mut m, "openingFineSilverMg", "op_fs");
    push_i(&mut m, "closingPaise", "cl_amt");
    push_i(&mut m, "closingFineGoldMg", "cl_fg");
    push_i(&mut m, "closingFineSilverMg", "cl_fs");
    if let Ok(fx) = d.get_document("op_fx") { if !fx.is_empty() { m.insert("openingFine".into(), bson_map_i64_json(fx)); } }
    if let Ok(fx) = d.get_document("cl_fx") { if !fx.is_empty() { m.insert("closingFine".into(), bson_map_i64_json(fx)); } }

    push_s(&mut m, "employeeType", "e_type");
    push_i(&mut m, "affInvoiceBps", "a_inv");
    if let Ok(arr) = d.get_array("tpl_ids") {
        let ids: Vec<String> = arr.iter().filter_map(Bson::as_str).map(String::from).collect();
        if !ids.is_empty() { m.insert("templateIds".into(), json!(ids)); }
    }
    if let Ok(arr) = d.get_array("a_wks") {
        let rules: Vec<Value> = arr.iter().filter_map(Bson::as_document).map(|r| {
            json!({ "templateId": gstr(r, "tpl"), "mode": gstr(r, "mode"), "value": gi64(r, "v") })
        }).collect();
        if !rules.is_empty() { m.insert("affWorks".into(), Value::Array(rules)); }
    }
    if let Ok(arr) = d.get_array("e_cst") {
        let costs: Vec<Value> = arr.iter().filter_map(Bson::as_document).map(|e| {
            let cs: Vec<Value> = e.get_array("costs").ok().map(|a| a.iter().filter_map(Bson::as_document).map(|c| {
                json!({ "id": gstr(c, "id"), "name": gstr(c, "name"), "amountPaise": gi64(c, "amt"), "per": gstr(c, "per") })
            }).collect()).unwrap_or_default();
            let outs: Vec<Value> = e.get_array("outs").ok().map(|a| a.iter().filter_map(Bson::as_document).map(|o| {
                let mut om = json!({
                    "id": gstr(o, "id"), "name": gstr(o, "name"), "templateId": gstr(o, "tpl"),
                    "unit": gstr(o, "unit"), "qty": gi64(o, "qty"), "shareBps": gi64(o, "share"),
                    "payPaise": gi64(o, "pay"), "chargePaise": gi64(o, "chg"),
                });
                if let Some(obj) = om.as_object_mut() {
                    if gi64(o, "pay_m") != 0 { obj.insert("payMilli".into(), json!(gi64(o, "pay_m"))); }
                    if gi64(o, "chg_m") != 0 { obj.insert("chargeMilli".into(), json!(gi64(o, "chg_m"))); }
                }
                om
            }).collect()).unwrap_or_default();
            json!({
                "id": gstr(e, "id"), "name": gstr(e, "name"), "primary": gbool(e, "main"),
                "daysPerMonth": gi64(e, "days"), "minutesPerDay": gi64(e, "mins"),
                "costs": cs, "outputs": outs, "notes": gstr(e, "notes"),
                "updatedAt": bson_dt_rfc(e, "u_at").unwrap_or_default(),
            })
        }).collect();
        if !costs.is_empty() { m.insert("employeeCosts".into(), Value::Array(costs)); }
    }

    // Work-specific fields
    let cid = gstr(d, "cus_id");
    if !cid.is_empty() {
        m.insert("customerId".into(), json!(cid));
        if let Some(cn) = emp_names.get(&cid) { m.insert("customerName".into(), json!(cn)); }
    }
    push_s(&mut m, "templateId", "tpl_id");
    push_i(&mut m, "weightMg", "wt");
    push_i(&mut m, "returnMg", "ret_wt");
    push_i(&mut m, "netMg", "net");
    push_i(&mut m, "fineMg", "fine");
    push_i(&mut m, "ratePaise", "rate");
    push_i(&mut m, "rateMilli", "rate_m");
    push_i(&mut m, "amountPaise", "amt");
    push_b(&mut m, "removeStock", "rm_stk");
    push_b(&mut m, "stockFull", "stk_full");
    push_b(&mut m, "open", "open");
    push_s(&mut m, "affiliateId", "aff_id");
    push_i(&mut m, "affiliateBps", "aff_bps");
    push_i(&mut m, "affiliatePaise", "aff_amt");
    push_s(&mut m, "affiliateSource", "aff_src");
    push_s(&mut m, "processId", "prc_id");
    push_s(&mut m, "processProductId", "prc_pro");
    push_s(&mut m, "processCustomerId", "prc_cus");
    push_i(&mut m, "processCustomerAmountPaise", "prc_c_amt");
    push_s(&mut m, "processChargeSettled", "prc_c_stl");
    push_b(&mut m, "processOwn", "prc_own");
    push_i(&mut m, "processGramRatePaise", "prc_g_rate");
    push_i(&mut m, "processGramRateMilli", "prc_g_rate_m");
    push_i(&mut m, "processPieces", "prc_pcs");
    push_i(&mut m, "processPieceRatePaise", "prc_p_rate");
    push_i(&mut m, "processPieceRateMilli", "prc_p_rate_m");
    if let Ok(arr) = d.get_array("w_pcs") {
        let rows: Vec<Value> = arr.iter().filter_map(Bson::as_document).map(|p| {
            let mut pm = Map::new();
            pm.insert("name".into(), json!(gstr(p, "name")));
            pm.insert("pieces".into(), json!(gi64(p, "pcs")));
            pm.insert("ratePaise".into(), json!(gi64(p, "rate")));
            pm.insert("amountPaise".into(), json!(gi64(p, "amt")));
            if gi64(p, "rate_m") != 0 { pm.insert("rateMilli".into(), json!(gi64(p, "rate_m"))); }
            if gi64(p, "c_rate") != 0 { pm.insert("customerRatePaise".into(), json!(gi64(p, "c_rate"))); }
            if gi64(p, "c_rate_m") != 0 { pm.insert("customerRateMilli".into(), json!(gi64(p, "c_rate_m"))); }
            Value::Object(pm)
        }).collect();
        if !rows.is_empty() { m.insert("pieceRows".into(), Value::Array(rows)); }
    }
    if let Ok(arr) = d.get_array("w_items") {
        let rows: Vec<Value> = arr.iter().filter_map(Bson::as_document).map(|it| {
            let mut im = Map::new();
            if !gstr(it, "pro_id").is_empty() { im.insert("productId".into(), json!(gstr(it, "pro_id"))); }
            im.insert("name".into(), json!(gstr(it, "name")));
            im.insert("weightMg".into(), json!(gi64(it, "wt")));
            im.insert("touchBps".into(), json!(gi64(it, "touch")));
            if gbool(it, "hret") {
                im.insert("hasReturn".into(), json!(true));
                im.insert("returnMg".into(), json!(gi64(it, "ret")));
                if !gstr(it, "rsn").is_empty() { im.insert("reason".into(), json!(gstr(it, "rsn"))); }
            }
            Value::Object(im)
        }).collect();
        if !rows.is_empty() { m.insert("workItems".into(), Value::Array(rows)); }
    }
    if let Ok(arr) = d.get_array("mrg") {
        let rows: Vec<Value> = arr.iter().filter_map(Bson::as_document).map(|w| json!({
            "id": gstr(w, "id"), "code": gstr(w, "code"), "date": gstr(w, "date"), "weightMg": gi64(w, "wt"), "returnMg": gi64(w, "ret"),
            "netMg": gi64(w, "net"), "pieces": gi64(w, "pcs"), "amountPaise": gi64(w, "amt"),
        })).collect();
        if !rows.is_empty() { m.insert("merged".into(), Value::Array(rows)); }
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

async fn batch_emp_names(state: &AppState, tid: &str, docs: &[Document]) -> FxHashMap<String, String> {
    let mut keys: Vec<Vec<u8>> = Vec::new();
    let mut seen: FxHashMap<String, ()> = FxHashMap::default();
    for d in docs {
        let cid = gstr(d, "cus_id");
        if !cid.is_empty() && seen.insert(cid.clone(), ()).is_none() {
            keys.push(encode_str_key(&cid));
        }
    }
    let mut out = FxHashMap::default();
    if keys.is_empty() { return out; }
    if let Ok(rows) = state.db.batch_get_docs(&state.db.main_db, "employees", &keys).await {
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

async fn ensure_self_employee(state: &AppState, tid: &str) {
    if tid.is_empty() || SELF_EMP_SEEN.contains(tid) { return; }
    let c_lo = encode_str_key("self");
    let c_hi = successor(&c_lo);
    // Every Self employee of the company is read, not the first: duplicates removed at start-up stay as deleted
    // documents, and reading only one found a deleted one first and made a new Self on every restart.
    if let Ok(rows) = state.db.query_idx_docs(&state.db.main_db, "employees", "tid_1_e_type_1", encode_str_key(tid), Some(c_lo.clone()), c_hi, false, false, None).await {
        if rows.iter().any(|(d, _)| is_live(d)) {
            SELF_EMP_SEEN.insert(tid.to_string());
            return;
        }
    }
    let id = new_uuid();
    let now = bson_now_ms();
    let d = doc! {
        "_id": &id, "tid": tid, "code": code_of("EMP", &id), "name": "Self",
        "e_type": "self", "notes": "Company", "status": "active", "c_at": now, "u_at": now,
    };
    if state.db.insert_doc(&state.db.main_db, "employees", &id, &d).await.is_ok() {
        SELF_EMP_SEEN.insert(tid.to_string());
        state.redis.publish_changed(tid, "records", "", true);
    }
}

async fn auth_wf(state: &AppState, method: &Method, headers: &HeaderMap, kind: &str, write: bool) -> Result<AuthedActor, Response> {
    let actor = authenticate_actor(headers, &state.db, &state.redis, &state.auth).await?;
    enforce_csrf(method, headers, &actor)?;
    enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await?;
    enforce_plan(&actor, "work", &state.db, &state.redis, &state.auth).await?;
    if write { require_write(&actor, kind)?; } else { require_read(&actor, kind)?; }
    Ok(actor)
}

fn match_text(d: &Document, q_low: &str, emp_names: &FxHashMap<String, String>) -> bool {
    if q_low.is_empty() { return true; }
    for f in ["name", "code", "email", "notes", "addr"] {
        if gstr(d, f).to_lowercase().contains(q_low) { return true; }
    }
    if let Ok(arr) = d.get_array("phones") {
        if arr.iter().filter_map(Bson::as_str).any(|p| p.to_lowercase().contains(q_low)) { return true; }
    }
    if let Some(cn) = emp_names.get(&gstr(d, "cus_id")) {
        if cn.to_lowercase().contains(q_low) { return true; }
    }
    false
}

async fn list_kind(state: &AppState, kind: &str, headers: &HeaderMap, q: ListQuery) -> Response {
    let actor = match auth_wf(state, &Method::GET, headers, kind, false).await { Ok(a) => a, Err(r) => return r };
    let tid = &actor.tenant_id;
    let search = q.q.unwrap_or_default().trim().to_string();
    if search.len() > 100 { return AppErr::Bad("Search is too long".into()).into_response("list"); }
    if kind == "employees" && q.after.as_deref().unwrap_or("").is_empty() && q.since.is_none() && search.is_empty() {
        ensure_self_employee(state, tid).await;
    }

    // Delta load (?since=)
    if let Some(since_str) = q.since.filter(|_| search.is_empty()) {
        let Ok(ms) = since_str.parse::<i64>() else {
            return AppErr::Bad("This list position is not valid; reload the page".into()).into_response("delta");
        };
        if ms <= 0 {
            return AppErr::Bad("This list position is not valid; reload the page".into()).into_response("delta");
        }
        let cursor = sync_cursor();
        let c_lo = encode_datetime_key(BsonDateTime::from_millis(ms));
        let docs = match state.db.query_idx_docs(&state.db.main_db, kind, "tid_1_u_at_1", encode_str_key(tid), Some(c_lo), None, false, false, Some((MAX_DELTA + 1) as i32)).await {
            Ok(v) => v,
            Err(e) => return AppErr::from(e).into_response("delta"),
        };
        if docs.len() > MAX_DELTA {
            return Json(json!({ "message": "Reload the list", "full": true, "data": [], "cursor": cursor })).into_response();
        }
        let mut live = Vec::new();
        let mut gone = Vec::new();
        for (d, _) in docs {
            if is_live(&d) { live.push(d); } else { gone.push(gstr(&d, "_id")); }
        }
        let names = if kind == "works" { batch_emp_names(state, tid, &live).await } else { FxHashMap::default() };
        let data: Vec<Value> = live.iter().map(|d| record_to_json(kind, d, &names)).collect();
        return Json(json!({ "message": format!("{} {kind} changed", data.len() + gone.len()), "data": data, "gone": gone, "cursor": cursor })).into_response();
    }

    // Every list below reads the company's whole module and sorts it, so it takes one of the places for heavy reads: the
    // outer guard leaves these out of its lanes because of that (guard.rs heavy_read).
    let _seat = match crate::general::live::app() {
        Some(a) => match crate::general::guard::take_seat(&a).await {
            Ok(s) => Some(s),
            Err(r) => return r,
        },
        None => None,
    };

    // Keyset pagination (?after=)
    if let Some(after) = q.after {
        let limit = q.limit.unwrap_or(15).clamp(1, MAX_KEYSET_PAGE as i64) as usize;
        let cursor = sync_cursor();
        let mut all: Vec<Document> = match state.db.query_idx_docs(&state.db.main_db, kind, "live_1", encode_str_key(tid), None, None, false, false, if search.is_empty() && after.is_empty() { Some((limit + 1) as i32) } else { None }).await {
            Ok(rows) => rows.into_iter().map(|(d, _)| d).filter(is_live).collect(),
            Err(e) => return AppErr::from(e).into_response("keyset"),
        };
        // Ensure exact (c_at DESC, _id ASC) order, as page_after pages.
        all.sort_by(|a, b| gdt_ms(b, "c_at").cmp(&gdt_ms(a, "c_at")).then_with(|| gstr(a, "_id").cmp(&gstr(b, "_id"))));
        if !after.is_empty() {
            let (ms_part, id_part) = after.split_once('.').unwrap_or(("", ""));
            let after_ms = if ms_part == "-" { 0 } else { ms_part.parse::<i64>().unwrap_or(i64::MAX) };
            all.retain(|d| {
                let dm = gdt_ms(d, "c_at");
                dm < after_ms || (dm == after_ms && gstr(d, "_id").as_str() > id_part)
            });
        }
        let names = if kind == "works" { batch_emp_names(state, tid, &all).await } else { FxHashMap::default() };
        if !search.is_empty() {
            let ql = search.to_lowercase();
            all.retain(|d| match_text(d, &ql, &names));
        }
        let next = if all.len() > limit {
            all.truncate(limit);
            all.last().map(page_cursor).unwrap_or_default()
        } else {
            String::new()
        };
        let data: Vec<Value> = all.iter().map(|d| record_to_json(kind, d, &names)).collect();
        return Json(json!({ "message": format!("{} {kind} found", data.len()), "data": data, "next": next, "limit": limit, "cursor": cursor })).into_response();
    }

    // Standard page/limit
    let page = q.page.unwrap_or(1).clamp(1, 500) as usize;
    let limit = q.limit.unwrap_or(15).clamp(1, 200) as usize;
    let mut all: Vec<Document> = match state.db.query_idx_docs(&state.db.main_db, kind, "live_1", encode_str_key(tid), None, None, false, false, None).await {
        Ok(rows) => rows.into_iter().map(|(d, _)| d).filter(is_live).collect(),
        Err(e) => return AppErr::from(e).into_response("paged"),
    };
    all.sort_by(|a, b| gdt_ms(b, "c_at").cmp(&gdt_ms(a, "c_at")).then_with(|| gstr(a, "_id").cmp(&gstr(b, "_id"))));
    let names = if kind == "works" { batch_emp_names(state, tid, &all).await } else { FxHashMap::default() };
    if !search.is_empty() {
        let ql = search.to_lowercase();
        all.retain(|d| match_text(d, &ql, &names));
    }
    let total = all.len();
    let start = (page - 1) * limit;
    let slice = if start < all.len() { &all[start..(start + limit).min(all.len())] } else { &[] };
    let data: Vec<Value> = slice.iter().map(|d| record_to_json(kind, d, &names)).collect();
    Json(json!({ "message": format!("{total} {kind} found"), "data": data, "total": total, "page": page, "limit": limit })).into_response()
}

pub async fn list_employees(State(state): State<Arc<AppState>>, headers: HeaderMap, Query(q): Query<ListQuery>) -> Response {
    list_kind(&state, "employees", &headers, q).await
}

pub async fn list_works(State(state): State<Arc<AppState>>, headers: HeaderMap, Query(q): Query<ListQuery>) -> Response {
    list_kind(&state, "works", &headers, q).await
}

// ---------- Employees input, validation, CRUD & cost estimator ----------

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AffRuleIn { #[serde(default)] pub template_id: String, #[serde(default)] pub mode: String, #[serde(default)] pub value: i64 }

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmpBody {
    #[serde(default)] pub name: String,
    #[serde(default)] pub email: String,
    #[serde(default)] pub phones: Vec<String>,
    #[serde(default)] pub address: String,
    #[serde(default)] pub notes: String,
    #[serde(default)] pub metal: String,
    #[serde(default)] pub opening_paise: i64,
    #[serde(default)] pub opening_fine_gold_mg: i64,
    #[serde(default)] pub opening_fine_silver_mg: i64,
    pub opening_fine: Option<FxHashMap<String, i64>>,
    #[serde(default)] pub template_ids: Vec<String>,
    #[serde(default)] pub employee_type: String,
    #[serde(default)] pub aff_invoice_bps: i64,
    #[serde(default)] pub aff_works: Vec<AffRuleIn>,
}

fn clean_emp_opening(co: &Company, body: &mut EmpBody) -> Result<FxHashMap<String, i64>, AppErr> {
    let weighs = |v: i64| (-MAX_WEIGHT..=MAX_WEIGHT).contains(&v);
    if !(-MAX_MONEY..=MAX_MONEY).contains(&body.opening_paise) || !weighs(body.opening_fine_gold_mg) || !weighs(body.opening_fine_silver_mg) {
        return Err(AppErr::Biz("Opening balances are outside the supported range".into()));
    }
    body.opening_fine_gold_mg = round_fine(body.opening_fine_gold_mg, co.fine_step("Gold"));
    body.opening_fine_silver_mg = round_fine(body.opening_fine_silver_mg, co.fine_step("Silver"));
    let mut out = FxHashMap::default();
    if let Some(ref map) = body.opening_fine {
        for (m, &v) in map {
            // Gold and Silver have fields of their own, and a metal the business does not keep has no balance.
            if matches!(m.as_str(), "Gold" | "Silver") || !co.known_metal(m) {
                continue;
            }
            if !co.is_imitation(m) && v != 0 {
                if !weighs(v) { return Err(AppErr::Biz("Opening balances are outside the supported range".into())); }
                let rv = round_fine(v, co.fine_step(m));
                if rv != 0 { out.insert(m.clone(), rv); }
            }
        }
    }
    Ok(out)
}

/// emp_too_long is whether an employee's details are longer than a record keeps (validate_record's limits).
fn emp_too_long(b: &EmpBody) -> bool {
    b.notes.len() > 2000 || b.address.len() > 500 || b.phones.len() > 10 || b.email.len() > 160
}

fn clean_aff_rules(co: &Company, etype: &str, inv_bps: i64, rules: Vec<AffRuleIn>) -> Result<(String, i64, Vec<Bson>), AppErr> {
    if etype == "self" { return Ok(("self".into(), 0, Vec::new())); }
    if etype != "affiliate" { return Ok((String::new(), 0, Vec::new())); }
    if !(0..=10_000).contains(&inv_bps) { return Err(AppErr::Biz("Invoice commission must be between 0 and 100 percent".into())); }
    if rules.len() > 50 { return Err(AppErr::Biz("Up to 50 work commissions".into())); }
    let mut out = Vec::new();
    let mut seen: FxHashMap<String, ()> = FxHashMap::default();
    for r in rules {
        let Some(t) = co.work_templates.iter().find(|t| t.id == r.template_id) else { continue };
        if seen.insert(r.template_id.clone(), ()).is_some() {
            return Err(AppErr::Biz(format!("{} has two commissions; keep one", t.name)));
        }
        match r.mode.as_str() {
            "pct" if !(0..=10_000).contains(&r.value) => return Err(AppErr::Biz(format!("The commission on {} must be between 0 and 100 percent", t.name))),
            "amt" if !(0..=MAX_MONEY).contains(&r.value) => return Err(AppErr::Biz(format!("The commission on {} is outside the supported range", t.name))),
            "pct" | "amt" => {}
            _ => return Err(AppErr::Biz(format!("Choose percent or amount for the commission on {}", t.name))),
        }
        if r.value > 0 {
            out.push(Bson::Document(doc! { "tpl": &r.template_id, "mode": &r.mode, "v": r.value }));
        }
    }
    Ok(("affiliate".into(), inv_bps, out))
}

fn clean_emp_templates(co: &Company, ids: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    for id in ids {
        if !out.contains(&id) && co.work_templates.iter().any(|t| t.id == id) {
            out.push(id);
        }
    }
    out
}

/// POST /api/records/employees
pub async fn create_employee(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(mut body): Json<EmpBody>) -> Response {
    let actor = match auth_wf(&state, &Method::POST, &headers, "employees", true).await { Ok(a) => a, Err(r) => return r };
    let tab = tab_header(&headers);
    let tid = &actor.tenant_id;
    let co = match load_company(&state.db, &state.auth, tid).await { Ok(c) => c, Err(e) => return AppErr::Internal(e).into_response("create_emp") };
    body.name = title_words(&body.name);
    body.email = body.email.trim().to_lowercase();
    body.phones = clean_list(body.phones);
    if body.name.chars().count() < 2 || body.name.len() > 160 { return AppErr::Biz("A name of at least 2 characters is required".into()).into_response("create_emp"); }
    if emp_too_long(&body) { return AppErr::Biz("One or more fields are too long".into()).into_response("create_emp"); }
    if !body.email.is_empty() && !valid_email(&body.email) { return AppErr::Biz("Enter a valid email".into()).into_response("create_emp"); }
    if body.phones.iter().any(|p| !valid_phone(p)) { return AppErr::Biz("Each phone number needs 7–15 digits".into()).into_response("create_emp"); }
    if !co.known_metal(&body.metal) { return AppErr::Biz("Select a metal from Settings → Metal and weights".into()).into_response("create_emp"); }
    let op_fx = match clean_emp_opening(&co, &mut body) { Ok(m) => m, Err(e) => return e.into_response("create_emp") };
    let etype_in = if body.employee_type == "self" { "" } else { body.employee_type.as_str() };
    let (etype, inv_bps, aff_wks) = match clean_aff_rules(&co, etype_in, body.aff_invoice_bps, body.aff_works) { Ok(v) => v, Err(e) => return e.into_response("create_emp") };
    let tpls = clean_emp_templates(&co, body.template_ids);

    let id = new_uuid();
    let code = code_of("EMP", &id);
    let now = bson_now_ms();
    let mut d = doc! {
        "_id": &id, "tid": tid, "code": &code, "name": &body.name, "c": metal_to_bson(&body.metal),
        "status": "active", "date": ist_today(), "c_at": now, "u_at": now,
    };
    set_s(&mut d, "email", &body.email);
    set_s(&mut d, "addr", &body.address);
    set_s(&mut d, "notes", &body.notes);
    if !body.phones.is_empty() { d.insert("phones", body.phones); }
    set_i(&mut d, "op_amt", body.opening_paise); set_i(&mut d, "cl_amt", body.opening_paise);
    set_i(&mut d, "op_fg", body.opening_fine_gold_mg); set_i(&mut d, "cl_fg", body.opening_fine_gold_mg);
    set_i(&mut d, "op_fs", body.opening_fine_silver_mg); set_i(&mut d, "cl_fs", body.opening_fine_silver_mg);
    if !op_fx.is_empty() {
        let mut fxd = Document::new();
        for (k, v) in &op_fx { fxd.insert(k, *v); }
        d.insert("op_fx", fxd.clone());
        d.insert("cl_fx", fxd);
    }
    if !tpls.is_empty() { d.insert("tpl_ids", tpls); }
    set_s(&mut d, "e_type", &etype);
    set_i(&mut d, "a_inv", inv_bps);
    if !aff_wks.is_empty() { d.insert("a_wks", aff_wks); }
    if let Err(e) = state.db.insert_doc(&state.db.main_db, "employees", &id, &d).await {
        return AppErr::from(e).into_response("create_emp");
    }
    let out = record_to_json("employees", &d, &FxHashMap::default());
    state.redis.publish_changed(tid, "records", &tab, true);
    spawn_audit(&state.db, &actor, "created employees", "employees", &id, &code, "POST", "/api/records/employees", None::<&Value>, Some(&out));
    ok_val(StatusCode::CREATED, &format!("Employee {code} saved"), out)
}

/// PATCH /api/records/employees/:id
pub async fn update_employee(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>, Json(mut body): Json<EmpBody>) -> Response {
    let actor = match auth_wf(&state, &Method::PATCH, &headers, "employees", true).await { Ok(a) => a, Err(r) => return r };
    let tab = tab_header(&headers);
    let tid = &actor.tenant_id;
    let co = match load_company(&state.db, &state.auth, tid).await { Ok(c) => c, Err(e) => return AppErr::Internal(e).into_response("upd_emp") };
    let Ok(Some((old_doc, ver))) = state.db.get_doc(&state.db.main_db, "employees", &id).await else {
        return AppErr::NotFound("Employee not found".into()).into_response("upd_emp");
    };
    if old_doc.get_str("tid").ok() != Some(tid.as_str()) || !is_live(&old_doc) {
        return AppErr::NotFound("Employee not found".into()).into_response("upd_emp");
    }
    body.name = title_words(&body.name);
    body.phones = clean_list(body.phones);
    if body.name.chars().count() < 2 || body.name.len() > 160 { return AppErr::Biz("A name of at least 2 characters is required".into()).into_response("upd_emp"); }
    if emp_too_long(&body) { return AppErr::Biz("One or more fields are too long".into()).into_response("upd_emp"); }
    if body.phones.iter().any(|p| !valid_phone(p)) { return AppErr::Biz("Each phone number needs 7–15 digits".into()).into_response("upd_emp"); }
    let op_fx = match clean_emp_opening(&co, &mut body) { Ok(m) => m, Err(e) => return e.into_response("upd_emp") };

    let was_type = gstr(&old_doc, "e_type");
    let target_type = if was_type == "self" { "self" } else if body.employee_type == "self" { "" } else { body.employee_type.as_str() };
    let (etype, inv_bps, aff_wks) = match clean_aff_rules(&co, target_type, body.aff_invoice_bps, body.aff_works) { Ok(v) => v, Err(e) => return e.into_response("upd_emp") };
    if was_type == "affiliate" && etype != "affiliate" {
        for k in ["invoices", "retail", "estimates", "works"] {
            let docs = state.db.query_idx_docs(&state.db.main_db, k, "tid_1_aff_id_1", encode_str_key(tid), Some(encode_str_key(&id)), successor(&encode_str_key(&id)), false, false, None).await;
            let docs = match docs { Ok(d) => d, Err(e) => return AppErr::from(e).into_response("upd_emp") };
            if docs.iter().any(|(d, _)| !gbool(d, "is_delete")) {
                return AppErr::Biz(format!("{} earns commission on bills or works; take them off those first", body.name)).into_response("upd_emp");
            }
        }
    }

    let mut next = old_doc.clone();
    next.insert("name", &body.name);
    if body.phones.is_empty() { next.remove("phones"); } else { next.insert("phones", body.phones); }
    set_s(&mut next, "addr", &body.address);
    set_s(&mut next, "notes", &body.notes);
    let cl_amt = gi64(&next, "cl_amt") + body.opening_paise - gi64(&old_doc, "op_amt");
    set_i(&mut next, "cl_amt", cl_amt);
    set_i(&mut next, "op_amt", body.opening_paise);
    let cl_fg = gi64(&next, "cl_fg") + body.opening_fine_gold_mg - gi64(&old_doc, "op_fg");
    set_i(&mut next, "cl_fg", cl_fg);
    set_i(&mut next, "op_fg", body.opening_fine_gold_mg);
    let cl_fs = gi64(&next, "cl_fs") + body.opening_fine_silver_mg - gi64(&old_doc, "op_fs");
    set_i(&mut next, "cl_fs", cl_fs);
    set_i(&mut next, "op_fs", body.opening_fine_silver_mg);
    if body.opening_fine.is_some() {
        let old_fx = old_doc.get_document("op_fx").cloned().unwrap_or_default();
        for (m, v) in &op_fx {
            let diff = *v - gi64(&old_fx, m);
            if diff != 0 { add_metal_i64(&mut next, "cl_", m, diff); }
        }
        for (m, ov) in &old_fx {
            if !op_fx.contains_key(m) {
                add_metal_i64(&mut next, "cl_", m, -ov.as_i64().unwrap_or(0));
            }
        }
        if op_fx.is_empty() { next.remove("op_fx"); } else {
            let mut fxd = Document::new();
            for (k, v) in &op_fx { fxd.insert(k, *v); }
            next.insert("op_fx", fxd);
        }
    }
    let tpls = clean_emp_templates(&co, body.template_ids);
    if tpls.is_empty() { next.remove("tpl_ids"); } else { next.insert("tpl_ids", tpls); }
    set_s(&mut next, "e_type", &etype);
    if etype == "self" { next.remove("c"); }
    set_i(&mut next, "a_inv", inv_bps);
    if aff_wks.is_empty() { next.remove("a_wks"); } else { next.insert("a_wks", aff_wks); }
    next.insert("u_at", bson_now_ms());

    match state.db.replace_doc_cas(&state.db.main_db, "employees", &id, ver, &old_doc, &next).await {
        Ok(true) => {}
        Ok(false) => return AppErr::Conflict("Employee changed meanwhile; try again".into()).into_response("upd_emp"),
        Err(e) => return AppErr::from(e).into_response("upd_emp"),
    }
    let before_j = record_to_json("employees", &old_doc, &FxHashMap::default());
    let after_j = record_to_json("employees", &next, &FxHashMap::default());
    state.redis.publish_changed(tid, "records", &tab, true);
    spawn_audit(&state.db, &actor, "updated employees", "employees", &id, &gstr(&next, "code"), "PATCH", &format!("/api/records/employees/{id}"), Some(&before_j), Some(&after_j));
    ok_val(StatusCode::OK, &format!("Employee {} saved", gstr(&next, "code")), after_j)
}

/// DELETE /api/records/employees/:id
pub async fn delete_employee(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let actor = match auth_wf(&state, &Method::DELETE, &headers, "employees", true).await { Ok(a) => a, Err(r) => return r };
    let tab = tab_header(&headers);
    let tid = &actor.tenant_id;
    let Ok(Some((old_doc, ver))) = state.db.get_doc(&state.db.main_db, "employees", &id).await else {
        return AppErr::NotFound("Employee not found".into()).into_response("del_emp");
    };
    if old_doc.get_str("tid").ok() != Some(tid.as_str()) || !is_live(&old_doc) {
        return AppErr::NotFound("Employee not found".into()).into_response("del_emp");
    }
    if gstr(&old_doc, "e_type") == "self" {
        return AppErr::Biz("Self (Company) is a built-in default employee and cannot be deleted".into()).into_response("del_emp");
    }
    let label = gstr(&old_doc, "name");
    let c_lo = encode_str_key(&id);
    let c_hi = successor(&c_lo);
    let (w_ref, wg_ref, prc1, prc2, inv_aff, rtl_aff, est_aff, w_aff) = tokio::join!(
        state.db.query_idx_docs(&state.db.main_db, "works", "tid_1_cus_id_1", encode_str_key(tid), Some(c_lo.clone()), c_hi.clone(), false, false, None),
        state.db.query_idx_docs(&state.db.main_db, "wages", "tid_1_cus_id_1", encode_str_key(tid), Some(c_lo.clone()), c_hi.clone(), false, false, None),
        state.db.query_idx_docs(&state.db.main_db, "products", "tid_1_prc.emp_id_1", encode_str_key(tid), Some(c_lo.clone()), c_hi.clone(), false, false, None),
        state.db.query_idx_docs(&state.db.main_db, "products", "tid_1_prc.emp_ids_1", encode_str_key(tid), Some(c_lo.clone()), c_hi.clone(), false, false, None),
        state.db.query_idx_docs(&state.db.main_db, "invoices", "tid_1_aff_id_1", encode_str_key(tid), Some(c_lo.clone()), c_hi.clone(), false, false, None),
        state.db.query_idx_docs(&state.db.main_db, "retail", "tid_1_aff_id_1", encode_str_key(tid), Some(c_lo.clone()), c_hi.clone(), false, false, None),
        state.db.query_idx_docs(&state.db.main_db, "estimates", "tid_1_aff_id_1", encode_str_key(tid), Some(c_lo.clone()), c_hi.clone(), false, false, None),
        state.db.query_idx_docs(&state.db.main_db, "works", "tid_1_aff_id_1", encode_str_key(tid), Some(c_lo.clone()), c_hi.clone(), false, false, None),
    );
    for (what, res) in [
        ("work(s)", w_ref), ("work payment(s)", wg_ref), ("product(s)", prc1), ("product(s)", prc2),
        ("invoice(s)", inv_aff), ("retail invoice(s)", rtl_aff), ("estimate(s)", est_aff), ("work(s)", w_aff),
    ] {
        // One that could not be read may hold the employee, so nothing is deleted on a guess.
        let rows = match res { Ok(r) => r, Err(e) => return AppErr::from(e).into_response("del_emp") };
        let live_codes: Vec<String> = rows.iter().filter(|(d, _)| !gbool(d, "is_delete")).map(|(d, _)| { let c = gstr(d, "code"); if c.is_empty() { gstr(d, "name") } else { c } }).take(3).collect();
        if !live_codes.is_empty() {
            return AppErr::Biz(format!("Cannot delete {label} because it is still referenced in {what} ({}). Remove or update those records first.", live_codes.join(", "))).into_response("del_emp");
        }
    }
    let now = bson_now_ms();
    let mut del = old_doc.clone();
    del.insert("is_delete", true); del.insert("d_at", now); del.insert("d_by", &actor.user_id); del.insert("u_at", now);
    match state.db.replace_doc_cas(&state.db.main_db, "employees", &id, ver, &old_doc, &del).await {
        Ok(true) => {}
        Ok(false) => return AppErr::Conflict("Employee changed meanwhile; try again".into()).into_response("del_emp"),
        Err(e) => return AppErr::from(e).into_response("del_emp"),
    }
    state.redis.publish_changed(tid, "records", &tab, true);
    let code = gstr(&old_doc, "code");
    spawn_audit(&state.db, &actor, "deleted employees", "employees", &id, &format!("{code} · soft deleted"), "DELETE", &format!("/api/records/employees/{id}"), None::<&Value>, None::<&Value>);
    ok_val(StatusCode::OK, &format!("Employee {code} deleted"), Value::Null)
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CostLineIn { #[serde(default)] pub id: String, #[serde(default)] pub name: String, #[serde(default)] pub amount_paise: i64, #[serde(default)] pub per: String }

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmpOutputIn {
    #[serde(default)] pub id: String, #[serde(default)] pub name: String, #[serde(default)] pub template_id: String,
    #[serde(default)] pub unit: String, #[serde(default)] pub qty: i64, #[serde(default)] pub share_bps: i64,
    #[serde(default)] pub pay_paise: i64, #[serde(default)] pub pay_milli: i64,
    #[serde(default)] pub charge_paise: i64, #[serde(default)] pub charge_milli: i64,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmpCostIn {
    #[serde(default)] pub id: String, #[serde(default)] pub name: String, #[serde(default)] pub primary: bool,
    #[serde(default)] pub days_per_month: i64, #[serde(default)] pub minutes_per_day: i64,
    #[serde(default)] pub costs: Vec<CostLineIn>, #[serde(default)] pub outputs: Vec<EmpOutputIn>,
    #[serde(default)] pub notes: String, #[serde(default)] pub updated_at: String,
}

#[derive(Deserialize)]
pub struct CostsBody { #[serde(default)] pub costs: Vec<EmpCostIn> }

/// PUT /api/records/employees/:id/costs
pub async fn save_employee_costs(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>, Json(mut body): Json<CostsBody>) -> Response {
    let actor = match auth_wf(&state, &Method::PUT, &headers, "employees", true).await { Ok(a) => a, Err(r) => return r };
    let tab = tab_header(&headers);
    let tid = &actor.tenant_id;
    let co = match load_company(&state.db, &state.auth, tid).await { Ok(c) => c, Err(e) => return AppErr::Internal(e).into_response("emp_costs") };
    if body.costs.len() > 10 { return AppErr::Biz("An employee can hold up to 10 cost estimates".into()).into_response("emp_costs"); }
    let prim_idx = body.costs.iter().position(|e| e.primary).unwrap_or(0);
    let mut bdocs = Vec::with_capacity(body.costs.len());
    let now = bson_now_ms();
    for (i, e) in body.costs.iter_mut().enumerate() {
        if uuid::Uuid::parse_str(&e.id).is_err() { e.id = new_uuid(); }
        e.primary = i == prim_idx;
        e.name = e.name.split_whitespace().collect::<Vec<_>>().join(" ");
        if e.name.is_empty() { e.name = format!("Version {}", i + 1); }
        if e.name.len() > 80 || e.notes.len() > 2000 || e.costs.len() > 40 || e.outputs.len() > 40 {
            return AppErr::Biz("An estimate holds up to 40 costs and 40 works".into()).into_response("emp_costs");
        }
        if !(1..=31).contains(&e.days_per_month) || !(30..=1440).contains(&e.minutes_per_day) {
            return AppErr::Biz("Working days are 1–31 a month and working hours ½–24 a day".into()).into_response("emp_costs");
        }
        let mut cs = Vec::new();
        for c in &mut e.costs {
            if uuid::Uuid::parse_str(&c.id).is_err() { c.id = new_uuid(); }
            c.name = c.name.split_whitespace().collect::<Vec<_>>().join(" ");
            if !matches!(c.per.as_str(), "month" | "year" | "day") { c.per = "month".into(); }
            if c.name.len() > 80 || !(0..=MAX_MONEY).contains(&c.amount_paise) {
                return AppErr::Biz("A cost's name is up to 80 characters and its amount cannot be negative".into()).into_response("emp_costs");
            }
            cs.push(Bson::Document(doc! { "id": &c.id, "name": &c.name, "amt": c.amount_paise, "per": &c.per }));
        }
        let mut outs = Vec::new();
        let mut share = 0i64;
        for o in &mut e.outputs {
            if uuid::Uuid::parse_str(&o.id).is_err() { o.id = new_uuid(); }
            o.name = o.name.split_whitespace().collect::<Vec<_>>().join(" ");
            if !matches!(o.unit.as_str(), "grams" | "pieces" | "hours") { o.unit = "grams".into(); }
            if !o.template_id.is_empty() && !co.work_templates.iter().any(|t| t.id == o.template_id) { o.template_id.clear(); }
            // A rate's thousandths win over its paise wherever it is read, so the two are made to agree.
            normalize_rate(&mut o.pay_paise, &mut o.pay_milli);
            normalize_rate(&mut o.charge_paise, &mut o.charge_milli);
            if o.name.len() > 80 || !(0..=MAX_WEIGHT).contains(&o.qty) || !(0..=10_000).contains(&o.share_bps) || !(0..=MAX_MONEY).contains(&o.pay_paise) || !(0..=MAX_MONEY).contains(&o.charge_paise) {
                return AppErr::Biz("A work's quantity, share of time, pay or charge is outside the supported range".into()).into_response("emp_costs");
            }
            share += o.share_bps;
            let mut od = doc! { "id": &o.id, "name": &o.name, "unit": &o.unit };
            set_s(&mut od, "tpl", &o.template_id);
            set_i(&mut od, "qty", o.qty); set_i(&mut od, "share", o.share_bps);
            set_i(&mut od, "pay", o.pay_paise); set_i(&mut od, "pay_m", o.pay_milli);
            set_i(&mut od, "chg", o.charge_paise); set_i(&mut od, "chg_m", o.charge_milli);
            outs.push(Bson::Document(od));
        }
        if share > 10_000 { return AppErr::Biz(format!("The works of {} take more than 100% of the working time", e.name)).into_response("emp_costs"); }
        let mut ed = doc! { "id": &e.id, "name": &e.name, "days": e.days_per_month, "mins": e.minutes_per_day, "u_at": now };
        set_b(&mut ed, "main", e.primary);
        if !cs.is_empty() { ed.insert("costs", cs); }
        if !outs.is_empty() { ed.insert("outs", outs); }
        set_s(&mut ed, "notes", &e.notes);
        bdocs.push(Bson::Document(ed));
    }
    let res = state.db.update_doc_with(&state.db.main_db, "employees", &id, |old| {
        if old.get_str("tid").ok() != Some(tid.as_str()) || !is_live(old) { return Ok(None); }
        let mut next = old.clone();
        if bdocs.is_empty() { next.remove("e_cst"); } else { next.insert("e_cst", bdocs.clone()); }
        next.insert("u_at", now);
        Ok(Some((next, ())))
    }).await;
    match res {
        Ok(Some((before, after, _))) => {
            state.redis.publish_changed(tid, "records", &tab, true);
            let was = record_to_json("employees", &before, &FxHashMap::default());
            let out = record_to_json("employees", &after, &FxHashMap::default());
            spawn_audit(&state.db, &actor, "updated cost estimates", "employees", &id, &gstr(&after, "code"), "PUT", &format!("/api/records/employees/{id}/costs"), Some(&was), Some(&out));
            ok_val(StatusCode::OK, "Cost estimates saved", out)
        }
        Ok(None) => AppErr::NotFound("Employee not found".into()).into_response("emp_costs"),
        Err(e) => AppErr::from(e).into_response("emp_costs"),
    }
}

// ---------- Works pricing, stock, process linking, affiliate commissions ----------

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkPieceIn {
    #[serde(default)] pub name: String,
    #[serde(default)] pub pieces: i64,
    #[serde(default)] pub rate_paise: i64,
    #[serde(default)] pub rate_milli: i64,
    #[serde(default)] pub amount_paise: i64,
    #[serde(default)] pub customer_rate_paise: i64,
    #[serde(default)] pub customer_rate_milli: i64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkItemIn {
    #[serde(default)] pub product_id: String,
    #[serde(default)] pub name: String,
    #[serde(default)] pub weight_mg: i64,
    #[serde(default)] pub return_mg: i64,
    #[serde(default)] pub has_return: bool,
    #[serde(default)] pub reason: String,
    #[serde(default)] pub touch_bps: i64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkBody {
    #[serde(default)] pub name: String,
    #[serde(default)] pub metal: String,
    #[serde(default)] pub customer_id: String,
    #[serde(default)] pub date: String,
    #[serde(default)] pub done_date: String,
    #[serde(default)] pub notes: String,
    #[serde(default, rename = "type")] pub w_type: String,
    #[serde(default)] pub template_id: String,
    #[serde(default)] pub weight_mg: i64,
    #[serde(default)] pub return_mg: i64,
    #[serde(default)] pub net_mg: i64,
    #[serde(default)] pub rate_paise: i64,
    #[serde(default)] pub rate_milli: i64,
    #[serde(default)] pub piece_rows: Vec<WorkPieceIn>,
    #[serde(default)] pub work_items: Vec<WorkItemIn>,
    #[serde(default)] pub remove_stock: bool,
    #[serde(default)] pub affiliate_id: String,
    #[serde(default)] pub process_id: String,
    #[serde(default)] pub process_product_id: String,
    pub mark_done: Option<bool>,
    #[serde(default)] pub process_own: bool,
    #[serde(default)] pub process_gram_rate_paise: i64,
    #[serde(default)] pub process_gram_rate_milli: i64,
    #[serde(default)] pub process_pieces: i64,
    #[serde(default)] pub process_piece_rate_paise: i64,
    #[serde(default)] pub process_piece_rate_milli: i64,
    /// Save as pending (v2.13): the work is kept with status draft, as a Pending invoice is. Nothing is posted for it (no amount, no
    /// stock, no commission, no charge to a process's customer) until it is saved in the ordinary way, which works it all out.
    #[serde(default)] pub pending: bool,
}

/// is_pending is whether a work is kept as Pending: it has moved nothing yet.
fn is_pending(wdoc: &Document) -> bool { gstr(wdoc, "status") == "draft" }

fn per_gram_milli(mg: i64, rm: i64) -> Result<i64, AppErr> {
    if !(0..=MAX_MONEY * 10).contains(&rm) { return Err(AppErr::Biz("Rates are outside the supported range".into())); }
    let amt = ((mg as i128) * (rm as i128) + 5_000) / 10_000;
    if amt > MAX_MONEY as i128 { return Err(AppErr::Biz("The amount is outside the supported range".into())); }
    Ok(amt as i64)
}
fn per_piece_milli(pcs: i64, rm: i64) -> Result<i64, AppErr> {
    if !(0..=MAX_MONEY * 10).contains(&rm) { return Err(AppErr::Biz("Rates are outside the supported range".into())); }
    let amt = ((pcs as i128) * (rm as i128) + 5) / 10;
    if amt > MAX_MONEY as i128 { return Err(AppErr::Biz("The amount is outside the supported range".into())); }
    Ok(amt as i64)
}

fn price_work(co: &Company, metal: &str, b: &mut WorkBody) -> Result<(i64, i64, bool), AppErr> {
    if !b.template_id.is_empty() {
        let Some(t) = co.work_templates.iter().find(|t| t.id == b.template_id) else {
            return Err(AppErr::Biz("This work template was removed; choose another".into()));
        };
        b.w_type = t.kind.clone();
    }
    if b.w_type == "multi" { b.w_type = "weight".into(); }
    if !matches!(b.w_type.as_str(), "weight" | "piece" | "both" | "diff") {
        return Err(AppErr::Biz("Choose a work template".into()));
    }
    if !matches!(b.w_type.as_str(), "piece" | "both") { b.piece_rows.clear(); }
    // The work's own prices for its step's customer may have a third decimal too: kept as the work's rate is, paise and thousandths that agree.
    normalize_rate(&mut b.process_gram_rate_paise, &mut b.process_gram_rate_milli);
    normalize_rate(&mut b.process_piece_rate_paise, &mut b.process_piece_rate_milli);
    let step = co.fine_step(metal);
    let gstep = co.gram_step(metal);
    let need_w = matches!(b.w_type.as_str(), "weight" | "both" | "diff");
    // A pending work may be saved before anything is weighed; what is typed must still be in range.
    if (need_w && b.weight_mg < 1 && !b.pending) || !(0..=MAX_WEIGHT).contains(&b.weight_mg) || !(0..=MAX_WEIGHT).contains(&b.return_mg) {
        return Err(AppErr::Biz("Enter a weight and return weight within the supported range".into()));
    }
    if !(0..=MAX_WEIGHT).contains(&b.net_mg) {
        return Err(AppErr::Biz("Enter a net weight within the supported range".into()));
    }

    let mut amt = 0i64;
    let mut fine = 0i64;
    if b.w_type == "piece" || b.w_type == "both" {
        if b.piece_rows.len() > 50 { return Err(AppErr::Biz("Up to 50 rows of pieces × rate".into())); }
        for p in &mut b.piece_rows {
            p.name = title_words(&p.name);
            normalize_rate(&mut p.rate_paise, &mut p.rate_milli);
            normalize_rate(&mut p.customer_rate_paise, &mut p.customer_rate_milli);
            let rm = rate_milli_of(p.rate_paise, p.rate_milli);
            if p.name.len() > 80 || !(0..=1_000_000).contains(&p.pieces) || rm < 0 {
                return Err(AppErr::Biz("Each row takes 0–1,000,000 pieces and a rate in range".into()));
            }
            p.amount_paise = per_piece_milli(p.pieces, rm)?;
            amt += p.amount_paise;
            if amt > MAX_MONEY { return Err(AppErr::Biz("The amount is outside the supported range".into())); }
        }
    }
    match b.w_type.as_str() {
        "weight" => {
            normalize_rate(&mut b.rate_paise, &mut b.rate_milli);
            amt = per_gram_milli(round_fine(b.net_mg, gstep), rate_milli_of(b.rate_paise, b.rate_milli))?;
        }
        "both" => {
            normalize_rate(&mut b.rate_paise, &mut b.rate_milli);
            amt += per_gram_milli(round_fine(b.net_mg, gstep), rate_milli_of(b.rate_paise, b.rate_milli))?;
            if amt > MAX_MONEY { return Err(AppErr::Biz("The amount is outside the supported range".into())); }
        }
        "diff" => {
            normalize_rate(&mut b.rate_paise, &mut b.rate_milli);
            b.net_mg = 0;
            if b.return_mg > 0 { fine = round_fine(b.weight_mg - b.return_mg, step); }
            amt = per_gram_milli(round_fine(b.weight_mg, gstep), rate_milli_of(b.rate_paise, b.rate_milli))?;
        }
        _ => { b.rate_paise = 0; b.rate_milli = 0; }
    }
    if b.work_items.len() > 100 { return Err(AppErr::Biz("Up to 100 products on a work".into())); }
    let mut tot_wt = 0i64;
    for it in &mut b.work_items {
        it.name = title_words(&it.name);
        it.reason = it.reason.trim().to_string();
        let least = i64::from(!b.pending);
        if it.name.is_empty() || it.name.len() > 80 || !(least..=MAX_WEIGHT).contains(&it.weight_mg) || !(0..=10_000).contains(&it.touch_bps) {
            return Err(AppErr::Biz("Each product needs a name, a weight and a purity of 0–100%".into()));
        }
        if !it.has_return { it.return_mg = 0; it.reason.clear(); }
        else if !(0..=MAX_WEIGHT).contains(&it.return_mg) { return Err(AppErr::Biz("Each product return weight must be in the supported range".into())); }
        tot_wt += it.weight_mg;
        if tot_wt > MAX_WEIGHT { return Err(AppErr::Biz("The total weight is outside the supported range".into())); }
    }
    if b.pending { return Ok((0, 0, true)); }
    let pcs: i64 = b.piece_rows.iter().map(|p| p.pieces).sum();
    let open = match b.w_type.as_str() {
        "weight" => b.net_mg == 0,
        "piece" => pcs == 0,
        "both" => b.net_mg == 0 || pcs == 0,
        "diff" => b.return_mg == 0,
        _ => false,
    };
    Ok((amt, fine, open))
}

/// Takes each picked product's given weight off its stock at the row's touch (dir 1), or puts it back (dir -1), when the
/// work says to remove it from stock. Only the weight typed on the row moves: a return weight is kept on the work and
/// never changes stock. Works saved before v1.83 (no stk_full) took given − returned on a row with a return weight, so
/// undoing one of those puts back that difference and not the whole weight. A pending work has taken nothing.
async fn apply_work_stock(state: &AppState, actor: &AuthedActor, wdoc: &Document, dir: i64) -> Result<(), AppErr> {
    if !gbool(wdoc, "rm_stk") || is_pending(wdoc) { return Ok(()); }
    let full = gbool(wdoc, "stk_full");
    let tid = &actor.tenant_id;
    let Ok(items) = wdoc.get_array("w_items") else { return Ok(()) };
    for iv in items {
        let Some(it) = iv.as_document() else { continue };
        let pid = gstr(it, "pro_id");
        if pid.is_empty() { continue; }
        let wt = gi64(it, "wt");
        let touch = gi64(it, "touch");
        let take = if !full && gbool(it, "hret") { wt - gi64(it, "ret") } else { wt };
        if take == 0 { continue; }
        if !can_write(&actor.role, "products") {
            let how = if dir > 0 { "untick Remove the weight from stock" } else { "this work took its products off stock, so ask someone who may change them" };
            return Err(AppErr::Biz(format!("Your role cannot change product stock: {how}")));
        }
        let delta = -dir * take;
        let now = bson_now_ms();
        let res = state.db.update_doc_with(&state.db.main_db, "products", &pid, |old| {
            if old.get_str("tid").ok() != Some(tid.as_str()) || !is_live(old) { return Ok(None); }
            let mut stk: Vec<Document> = old.get_array("stk").ok().map(|a| a.iter().filter_map(Bson::as_document).cloned().collect()).unwrap_or_default();
            if let Some(pos) = stk.iter().position(|s| gi64(s, "touch") == touch) {
                let nv = gi64(&stk[pos], "wt") + delta;
                if nv < 0 {
                    anyhow::bail!("insufficient_stock:{}:{}", gstr(old, "name"), gi64(&stk[pos], "wt"));
                }
                if nv == 0 && gi64(&stk[pos], "pcs") == 0 { stk.remove(pos); }
                else { stk[pos].insert("wt", nv); stk[pos].insert("at", now); }
            } else if delta < 0 {
                anyhow::bail!("insufficient_stock:{}:0", gstr(old, "name"));
            } else {
                stk.push(doc! { "touch": touch, "wt": delta, "at": now });
                stk.sort_by_key(|s| gi64(s, "touch"));
            }
            let mut next = old.clone();
            if stk.is_empty() { next.remove("stk"); } else { next.insert("stk", stk.into_iter().map(Bson::Document).collect::<Vec<_>>()); }
            next.insert("u_at", now);
            Ok(Some((next, ())))
        }).await;
        match res {
            Ok(Some(_)) => {}
            Ok(None) => if dir > 0 { return Err(AppErr::Biz("Product not found for stock deduction".into())); },
            Err(e) => {
                let s = e.to_string();
                if let Some(rest) = s.strip_prefix("insufficient_stock:") {
                    let (pname, held) = rest.split_once(':').unwrap_or((rest, "0"));
                    return Err(AppErr::Biz(format!("Only {} of {pname} is in stock{}, less than the {} removed by this work", qty_label(held.parse().unwrap_or(0), 0), crate::general::records_ext::touch_at(touch), qty_label(take, 0))));
                }
                return Err(e.into());
            }
        }
    }
    Ok(())
}

async fn post_employee_bal(state: &AppState, tid: &str, emp_id: &str, metal: &str, paise_delta: i64, fine_delta: i64) -> Result<Document, AppErr> {
    let now = bson_now_ms();
    let res = state.db.update_doc_with(&state.db.main_db, "employees", emp_id, |old| {
        if old.get_str("tid").ok() != Some(tid) || !is_live(old) { return Ok(None); }
        let b_amt = gi64(old, "cl_amt");
        let b_fine = get_metal_i64(old, "cl_", metal);
        let mut next = old.clone();
        let a_amt = b_amt + paise_delta;
        set_i(&mut next, "cl_amt", a_amt);
        let a_fine = add_metal_i64(&mut next, "cl_", metal, fine_delta);
        if a_amt.abs() > MAX_MONEY || a_fine.abs() > MAX_WEIGHT {
            anyhow::bail!("balance_out_of_range");
        }
        next.insert("u_at", now);
        Ok(Some((next, doc! { "b_amt": b_amt, "b_fine": b_fine, "a_amt": a_amt, "a_fine": a_fine, "at": now })))
    }).await?;
    res.map(|(_, _, bal)| bal).ok_or_else(|| AppErr::Biz("The employee for this entry is unavailable".into()))
}

async fn post_work_bal(state: &AppState, tid: &str, wdoc: &Document, dir: i64) -> Result<Document, AppErr> {
    let metal = metal_from_bson(&gstr(wdoc, "c"));
    let fine = if gstr(wdoc, "type") == "diff" { dir * gi64(wdoc, "fine") } else { 0 };
    post_employee_bal(state, tid, &gstr(wdoc, "cus_id"), &metal, -dir * gi64(wdoc, "amt"), fine).await
}

/// post_commission is post_work_bal for a partner's commission. A partner since removed has no balance left to move, so
/// their entry changes without one instead of holding up the work it follows.
async fn post_commission(state: &AppState, tid: &str, wdoc: &Document, dir: i64) -> Result<Option<Document>, AppErr> {
    match post_work_bal(state, tid, wdoc, dir).await {
        Ok(bal) => Ok(Some(bal)),
        Err(AppErr::Biz(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

/// sync_commission keeps the commission entries of a work in step with it, inside the work's transaction.
async fn sync_commission(state: &AppState, tid: &str, wdoc: &Document, live: bool) -> Result<(), AppErr> {
    if gstr(wdoc, "type") == "commission" { return Ok(()); }
    let src_id = gstr(wdoc, "_id");
    let c_lo = encode_str_key(&src_id);
    let existing = state.db.query_idx_docs(&state.db.main_db, "works", "tid_1_aff_src_1", encode_str_key(tid), Some(c_lo.clone()), successor(&c_lo), false, false, Some(20)).await?;
    let mut want: FxHashMap<String, i64> = FxHashMap::default();
    let aff_id = gstr(wdoc, "aff_id");
    let aff_amt = gi64(wdoc, "aff_amt");
    if live && !aff_id.is_empty() && aff_amt != 0 {
        want.insert(aff_id.clone(), aff_amt);
    }
    let mut open: FxHashMap<String, (Document, i64)> = FxHashMap::default();
    for (ed, ver) in existing {
        if gbool(&ed, "is_delete") { continue; }
        let p = gstr(&ed, "cus_id");
        if gbool(&ed, "is_settle") {
            *want.entry(p).or_insert(0) -= gi64(&ed, "amt");
        } else {
            open.entry(p).or_insert((ed, ver));
        }
    }
    let now = bson_now_ms();
    let name = format!("Commission On {}", gstr(wdoc, "code"));
    let metal_b = gstr(wdoc, "c");
    let date = gstr(wdoc, "date");
    let bps = gi64(wdoc, "aff_bps");

    let mut partners: Vec<String> = want.keys().cloned().collect();
    for k in open.keys() { if !partners.contains(k) { partners.push(k.clone()); } }

    for partner in partners {
        let amt = want.get(&partner).copied().unwrap_or(0);
        if let Some((old, ver)) = open.remove(&partner) {
            if amt == 0 {
                post_commission(state, tid, &old, -1).await?;
                let mut del = old.clone();
                del.insert("is_delete", true); del.insert("d_at", now); del.insert("u_at", now);
                state.db.replace_doc_cas(&state.db.main_db, "works", &gstr(&old, "_id"), ver, &old, &del).await?;
            } else if gi64(&old, "amt") != amt || gstr(&old, "date") != date || gstr(&old, "name") != name {
                post_commission(state, tid, &old, -1).await?;
                let mut next = old.clone();
                next.insert("amt", amt); next.insert("date", &date); next.insert("name", &name);
                set_i(&mut next, "aff_bps", bps); next.insert("u_at", now);
                if let Some(bal) = post_commission(state, tid, &next, 1).await? { next.insert("bal", bal); }
                state.db.replace_doc_cas(&state.db.main_db, "works", &gstr(&old, "_id"), ver, &old, &next).await?;
            }
        } else if amt != 0 {
            let cid = new_uuid();
            let mut nd = doc! {
                "_id": &cid, "tid": tid, "code": code_of("WRK", &cid), "type": "commission",
                "name": &name, "c": &metal_b, "cus_id": &partner, "date": &date,
                "status": "recorded", "amt": amt, "aff_src": &src_id, "c_at": now, "u_at": now,
            };
            set_i(&mut nd, "aff_bps", bps);
            if let Some(bal) = post_commission(state, tid, &nd, 1).await? { nd.insert("bal", bal); }
            state.db.insert_doc(&state.db.main_db, "works", &cid, &nd).await?;
        }
    }
    Ok(())
}

/// may_link refuses what a work would change beyond works to somebody whose role does not open it: linking it to a product's
/// step takes the right to see products (an accountant books works on steps without the right to change products), and a
/// change to what the step's customer owes takes the right to change customers.
fn may_link(role: &str, before: Option<&Document>, after: &Document) -> Result<(), AppErr> {
    let of = |k: &str| (before.map(|b| gstr(b, k)).unwrap_or_default(), gstr(after, k));
    let (step, customer) = (of("prc_id"), of("prc_cus"));
    if !step.1.is_empty() && step.0 != step.1 && !can_read(role, "products") {
        return Err(AppErr::Biz("Your role does not open products, so it cannot put a work on a product's process".into()));
    }
    if (customer.0 != customer.1 || before.map_or(0, |b| gi64(b, "prc_c_amt")) != gi64(after, "prc_c_amt")) && !can_write(role, "customers") {
        return Err(AppErr::Biz("This work's process is charged to a customer, so saving it changes what they owe; someone who may change customers can do it".into()));
    }
    Ok(())
}

async fn apply_process_link(state: &AppState, tid: &str, wdoc: &mut Document, before: Option<&Document>, mark_done: Option<bool>) -> Result<(), AppErr> {
    let old_pid = before.map(|b| gstr(b, "prc_id")).unwrap_or_default();
    let old_pro = before.map(|b| gstr(b, "prc_pro")).unwrap_or_default();
    let new_pid = gstr(wdoc, "prc_id");
    if !old_pid.is_empty() && old_pid != new_pid {
        state.db.update_doc_with(&state.db.main_db, "products", &old_pro, |pold| {
            if pold.get_str("tid").ok() != Some(tid) { return Ok(None); }
            let mut prc: Vec<Document> = pold.get_array("prc").ok().map(|a| a.iter().filter_map(Bson::as_document).cloned().collect()).unwrap_or_default();
            if let Some(step) = prc.iter_mut().find(|s| gstr(s, "id") == old_pid) {
                if gstr(step, "status") == "done" && gstr(step, "w_id") != before.map(|b| gstr(b, "_id")).unwrap_or_default() {
                    return Ok(None);
                }
                step.insert("status", "pending"); step.remove("w_id"); step.remove("done_at");
                let mut next = pold.clone();
                next.insert("prc", prc.into_iter().map(Bson::Document).collect::<Vec<_>>());
                next.insert("u_at", bson_now_ms());
                return Ok(Some((next, ())));
            }
            Ok(None)
        }).await?;
    }
    if new_pid.is_empty() {
        wdoc.remove("prc_pro");
        return Ok(());
    }
    let pro_id = if !gstr(wdoc, "prc_pro").is_empty() { gstr(wdoc, "prc_pro") } else { old_pro };
    let emp_id = gstr(wdoc, "cus_id");
    let work_id = gstr(wdoc, "_id");
    let open = gbool(wdoc, "open");
    // Without mark_done a new work finishes its step, and so does one put on another step or one that was unfinished until now, as a
    // caller that never says counts on. On a finished work whose step stays the same it means that nobody said anything of the step
    // (untold), which keeps its status, its work and its date: whoever changes a work may have a role without products, and their form
    // cannot tell whether the work finished its step.
    let untold = mark_done.is_none() && !open && old_pid == new_pid && before.is_some_and(|b| !gbool(b, "open"));
    let done_flag = !open && mark_done.unwrap_or(true);
    let now = bson_now_ms();
    state.db.update_doc_with(&state.db.main_db, "products", &pro_id, |pold| {
        if pold.get_str("tid").ok() != Some(tid) || !is_live(pold) { return Ok(None); }
        let mut prc: Vec<Document> = pold.get_array("prc").ok().map(|a| a.iter().filter_map(Bson::as_document).cloned().collect()).unwrap_or_default();
        let Some(step) = prc.iter_mut().find(|s| gstr(s, "id") == new_pid) else { return Ok(None); };
        let mut eids: Vec<String> = step.get_array("emp_ids").ok().map(|a| a.iter().filter_map(Bson::as_str).map(String::from).collect()).unwrap_or_default();
        if !eids.contains(&emp_id) { eids.push(emp_id.clone()); }
        step.insert("emp_ids", eids); step.remove("emp_id");
        if untold {
            // Its status, its work and its date stay.
        } else if done_flag {
            step.insert("status", "done"); step.insert("w_id", &work_id); step.insert("done_at", now);
        } else if gstr(step, "w_id") == work_id {
            step.insert("status", "in-process"); step.remove("w_id"); step.remove("done_at");
        } else if gstr(step, "status") != "done" {
            step.insert("status", "in-process");
        }
        let mut next = pold.clone();
        next.insert("prc", prc.into_iter().map(Bson::Document).collect::<Vec<_>>());
        next.insert("u_at", now);
        Ok(Some((next, ())))
    }).await?;
    Ok(())
}

async fn charge_process_customer(state: &AppState, tid: &str, wdoc: &mut Document, target_cus: &str, target_paise: i64) -> Result<(), AppErr> {
    let (new_c, new_p) = if target_cus.is_empty() || target_paise == 0 { ("", 0) } else { (target_cus, target_paise) };
    let old_c = gstr(wdoc, "prc_cus");
    let old_p = gi64(wdoc, "prc_c_amt");
    if old_c == new_c && old_p == new_p { return Ok(()); }
    if !gstr(wdoc, "prc_c_stl").is_empty() {
        return Err(AppErr::Biz("What this work charged its process's customer is settled with them; undo that settlement first".into()));
    }
    let metal = metal_from_bson(&gstr(wdoc, "c"));
    if !old_c.is_empty() && old_p != 0 {
        state.db.update_doc_with(&state.db.main_db, "customers", &old_c, |cold| {
            if cold.get_str("tid").ok() != Some(tid) { return Ok(None); }
            let mut next = cold.clone();
            let cur_amt = gi64(&next, "cl_amt");
            set_i(&mut next, "cl_amt", cur_amt - old_p);
            if !metal.is_empty() { add_closing_amount_metal(&mut next, &metal, -old_p); }
            next.insert("u_at", bson_now_ms());
            Ok(Some((next, ())))
        }).await?;
    }
    set_s(wdoc, "prc_cus", new_c);
    set_i(wdoc, "prc_c_amt", new_p);
    if !new_c.is_empty() && new_p != 0 {
        state.db.update_doc_with(&state.db.main_db, "customers", new_c, |cold| {
            if cold.get_str("tid").ok() != Some(tid) { return Ok(None); }
            let mut next = cold.clone();
            let cur_amt = gi64(&next, "cl_amt");
            set_i(&mut next, "cl_amt", cur_amt + new_p);
            if !metal.is_empty() { add_closing_amount_metal(&mut next, &metal, new_p); }
            next.insert("u_at", bson_now_ms());
            Ok(Some((next, ())))
        }).await?;
    }
    Ok(())
}

pub(super) fn rate_basis(co: &Company, template_id: &str) -> (bool, bool) {
    if template_id.is_empty() { return (false, false); }
    let Some(t) = co.work_templates.iter().find(|t| t.id == template_id) else { return (false, false); };
    let grams = t.kind != "piece";
    let pieces = matches!(t.kind.as_str(), "piece" | "both");
    (grams, pieces)
}

fn work_units(wdoc: &Document) -> (i64, i64) {
    let mg = if gstr(wdoc, "type") == "diff" { gi64(wdoc, "wt") } else { gi64(wdoc, "net") };
    let pcs = wdoc.get_array("w_pcs").ok()
        .map(|a| a.iter().filter_map(Bson::as_document).map(|p| gi64(p, "pcs")).sum())
        .unwrap_or(0);
    (mg, pcs)
}

fn own_charge(wdoc: &Document) -> (i64, bool) {
    let mut paise = 0i64;
    let mut has_rows = false;
    if let Ok(rows) = wdoc.get_array("w_pcs") {
        for pv in rows {
            if let Some(p) = pv.as_document() {
                has_rows = true;
                let rm = rate_milli_of(gi64(p, "c_rate"), gi64(p, "c_rate_m"));
                let Ok(v) = per_piece_milli(gi64(p, "pcs"), rm) else { return (MAX_MONEY, false); };
                paise += v;
                if paise > MAX_MONEY { return (MAX_MONEY, false); }
            }
        }
    }
    if !has_rows {
        let rm = rate_milli_of(gi64(wdoc, "prc_p_rate"), gi64(wdoc, "prc_p_rate_m"));
        let Ok(v) = per_piece_milli(gi64(wdoc, "prc_pcs"), rm) else { return (MAX_MONEY, false); };
        paise += v;
        if paise > MAX_MONEY { return (MAX_MONEY, false); }
    }
    let (mg, _) = work_units(wdoc);
    let gm = rate_milli_of(gi64(wdoc, "prc_g_rate"), gi64(wdoc, "prc_g_rate_m"));
    let Ok(by_wt) = per_gram_milli(mg, gm) else { return (MAX_MONEY, false); };
    if paise + by_wt > MAX_MONEY { return (MAX_MONEY, false); }
    (paise + by_wt, true)
}

pub(super) fn work_charge(co: &Company, step: &Document, wdoc: &Document, first: bool) -> i64 {
    if gbool(wdoc, "prc_own") {
        return own_charge(wdoc).0;
    }
    let (grams, pieces) = rate_basis(co, &gstr(step, "tpl"));
    if !grams && !pieces {
        return if first { (rate_milli_of(gi64(step, "rate"), gi64(step, "rate_m")) + 5) / 10 } else { 0 };
    }
    let (mg, pcs) = work_units(wdoc);
    let mut total = 0i64;
    if grams {
        total = per_gram_milli(mg, rate_milli_of(gi64(step, "rate"), gi64(step, "rate_m"))).unwrap_or(MAX_MONEY);
    }
    if pieces {
        let pm = rate_milli_of(gi64(step, "p_rate"), gi64(step, "p_rate_m"));
        if pm > 0 {
            total += per_piece_milli(pcs, pm).unwrap_or(MAX_MONEY);
        }
    }
    total.min(MAX_MONEY)
}

fn clear_own_prices(wdoc: &mut Document) {
    wdoc.remove("prc_own");
    wdoc.remove("prc_g_rate"); wdoc.remove("prc_g_rate_m");
    wdoc.remove("prc_pcs"); wdoc.remove("prc_p_rate"); wdoc.remove("prc_p_rate_m");
    if let Ok(rows) = wdoc.get_array_mut("w_pcs") {
        for pv in rows {
            if let Some(p) = pv.as_document_mut() {
                p.remove("c_rate"); p.remove("c_rate_m");
            }
        }
    }
}

async fn bill_work(state: &AppState, tid: &str, co: &Company, wdoc: &mut Document) -> Result<(), AppErr> {
    // A pending work charges its process's customer nothing yet; the prices typed for them stay on it.
    if is_pending(wdoc) { return charge_process_customer(state, tid, wdoc, "", 0).await; }
    let mut customer = String::new();
    let mut paise = 0i64;
    let pid = gstr(wdoc, "prc_id");
    let pro_id = gstr(wdoc, "prc_pro");
    if !pid.is_empty() && !pro_id.is_empty() {
        if let Ok(Some((pd, _))) = state.db.get_doc(&state.db.main_db, "products", &pro_id).await {
            if pd.get_str("tid").ok() == Some(tid) && is_live(&pd) {
                if let Some(step) = pd.get_array("prc").ok().and_then(|a| a.iter().filter_map(Bson::as_document).find(|s| gstr(s, "id") == pid)) {
                    let c_id = {
                        let s = gstr(step, "cus_id");
                        if !s.is_empty() { s } else { gstr(&pd, "cus_id") }
                    };
                    if !c_id.is_empty() && c_id != "self" {
                        customer = c_id;
                        if gbool(wdoc, "prc_own") {
                            let has_rows = wdoc.get_array("w_pcs").ok().is_some_and(|a| !a.is_empty());
                            if has_rows {
                                wdoc.remove("prc_pcs"); wdoc.remove("prc_p_rate"); wdoc.remove("prc_p_rate_m");
                            }
                            let (_, ok) = own_charge(wdoc);
                            if !ok || gi64(wdoc, "prc_pcs") < 0 || gi64(wdoc, "prc_pcs") > 1_000_000 {
                                return Err(AppErr::Biz("The customer's prices on this work are outside the supported range".into()));
                            }
                        } else {
                            clear_own_prices(wdoc);
                        }
                        let wid = gstr(wdoc, "_id");
                        let c_lo = encode_str_key(&pid);
                        let peers = state.db.query_idx_docs(&state.db.main_db, "works", "tid_1_prc_id_1", encode_str_key(tid), Some(c_lo.clone()), successor(&c_lo), false, false, Some(20)).await?;
                        let carried = peers.iter().any(|(d, _)| !gbool(d, "is_delete") && gstr(d, "_id") != wid && gi64(d, "prc_c_amt") > 0 && !gbool(d, "prc_own"));
                        paise = work_charge(co, step, wdoc, !carried);
                    }
                }
            }
        }
    }
    if customer.is_empty() { clear_own_prices(wdoc); }
    charge_process_customer(state, tid, wdoc, &customer, paise).await
}

async fn fill_work_doc(state: &AppState, tid: &str, co: &Company, d: &mut Document, body: &mut WorkBody) -> Result<(), AppErr> {
    if body.name.chars().count() < 2 || body.name.len() > 160 {
        return Err(AppErr::Biz("A name or description of at least 2 characters is required".into()));
    }
    if body.notes.len() > 2000 || body.process_id.len() > 64 || body.process_product_id.len() > 64 || body.work_items.iter().any(|i| i.reason.len() > 500 || i.product_id.len() > 64) {
        return Err(AppErr::Biz("One or more fields are too long".into()));
    }
    if body.work_items.len() > 100 { return Err(AppErr::Biz("Up to 100 products on a work".into())); }
    if !co.known_metal(&body.metal) { return Err(AppErr::Biz("Select a metal from Settings → Metal and weights".into())); }
    if body.customer_id.is_empty() { return Err(AppErr::Biz("Select an employee".into())); }
    let Some((emp, _)) = state.db.get_doc(&state.db.main_db, "employees", &body.customer_id).await? else {
        return Err(AppErr::Biz("Select an employee from this company".into()));
    };
    if emp.get_str("tid").ok() != Some(tid) || !is_live(&emp) {
        return Err(AppErr::Biz("Select an employee from this company".into()));
    }
    if gstr(&emp, "e_type") != "self" && metal_from_bson(&gstr(&emp, "c")) != body.metal {
        return Err(AppErr::Biz(format!("{} works in {}; switch metal in the header", gstr(&emp, "name"), metal_from_bson(&gstr(&emp, "c")))));
    }

    // Resolve product names on workItems.
    let mut has_prod = false;
    for it in &mut body.work_items {
        if !it.product_id.is_empty() {
            if let Some((pd, _)) = state.db.get_doc(&state.db.main_db, "products", &it.product_id).await? {
                if pd.get_str("tid").ok() == Some(tid) && is_live(&pd) {
                    if metal_from_bson(&gstr(&pd, "c")) != body.metal {
                        return Err(AppErr::Biz(format!("{} is {}; this work is {}", gstr(&pd, "name"), metal_from_bson(&gstr(&pd, "c")), body.metal)));
                    }
                    it.name = gstr(&pd, "name");
                    has_prod = true;
                } else {
                    it.product_id.clear();
                }
            } else {
                it.product_id.clear();
            }
        }
    }
    if !has_prod { body.remove_stock = false; }

    let metal = body.metal.clone();
    let (amt, fine, open) = price_work(co, &metal, body)?;

    // Affiliate pricing.
    let mut aff_id = body.affiliate_id.clone();
    let mut aff_bps = 0i64;
    let mut aff_amt = 0i64;
    if !aff_id.is_empty() {
        let Some((partner, _)) = state.db.get_doc(&state.db.main_db, "employees", &aff_id).await? else {
            return Err(AppErr::Biz("Select an affiliate partner from this company".into()));
        };
        if partner.get_str("tid").ok() != Some(tid) || !is_live(&partner) || gstr(&partner, "e_type") != "affiliate" {
            return Err(AppErr::Biz("Select an affiliate partner from this company".into()));
        }
        if metal_from_bson(&gstr(&partner, "c")) != body.metal {
            return Err(AppErr::Biz(format!("{} is a partner in {}", gstr(&partner, "name"), metal_from_bson(&gstr(&partner, "c")))));
        }
        if aff_id == body.customer_id {
            return Err(AppErr::Biz(format!("{} cannot earn commission on their own work", gstr(&partner, "name"))));
        }
        let rule = partner.get_array("a_wks").ok().and_then(|a| a.iter().filter_map(Bson::as_document).find(|r| !body.template_id.is_empty() && gstr(r, "tpl") == body.template_id));
        let Some(r) = rule else {
            return Err(AppErr::Biz(format!("{} has no commission on this work's template; set it on their page first", gstr(&partner, "name"))));
        };
        if gstr(r, "mode") == "amt" {
            aff_amt = gi64(r, "v");
        } else {
            aff_bps = gi64(r, "v");
            aff_amt = (amt * aff_bps + 5_000) / 10_000;
        }
        if body.pending { aff_amt = 0; }
    } else {
        aff_id.clear();
    }

    let date = if body.date.is_empty() { ist_today() } else if valid_day(&body.date) { body.date.clone() } else { return Err(AppErr::Biz("Invalid work date".into())); };
    if !body.done_date.is_empty() && !valid_day(&body.done_date) { return Err(AppErr::Biz("Invalid work date".into())); }
    let done_date = if open { String::new() } else if !body.done_date.is_empty() { body.done_date.clone() } else { ist_today() };

    d.insert("status", if body.pending { "draft" } else { "recorded" });
    d.insert("name", title_words(&body.name));
    d.insert("c", metal_to_bson(&body.metal));
    d.insert("cus_id", &body.customer_id);
    d.insert("type", &body.w_type);
    d.insert("date", &date);
    set_s(d, "dn_d", &done_date);
    set_s(d, "notes", &body.notes);
    set_s(d, "tpl_id", &body.template_id);
    set_i(d, "wt", body.weight_mg);
    set_i(d, "ret_wt", body.return_mg);
    set_i(d, "net", body.net_mg);
    set_i(d, "fine", fine);
    set_i(d, "rate", body.rate_paise);
    set_i(d, "rate_m", body.rate_milli);
    set_i(d, "amt", amt);
    set_b(d, "rm_stk", body.remove_stock);
    set_b(d, "stk_full", body.remove_stock);
    set_b(d, "open", open);
    set_s(d, "aff_id", &aff_id);
    set_i(d, "aff_bps", aff_bps);
    set_i(d, "aff_amt", aff_amt);
    set_s(d, "prc_id", &body.process_id);
    set_s(d, "prc_pro", &body.process_product_id);
    set_b(d, "prc_own", body.process_own);
    set_i(d, "prc_g_rate", body.process_gram_rate_paise);
    set_i(d, "prc_g_rate_m", body.process_gram_rate_milli);
    set_i(d, "prc_pcs", body.process_pieces);
    set_i(d, "prc_p_rate", body.process_piece_rate_paise);
    set_i(d, "prc_p_rate_m", body.process_piece_rate_milli);

    if body.piece_rows.is_empty() { d.remove("w_pcs"); } else {
        d.insert("w_pcs", body.piece_rows.iter().map(|p| {
            let mut pd = doc! { "name": &p.name, "pcs": p.pieces, "rate": p.rate_paise, "amt": p.amount_paise };
            set_i(&mut pd, "rate_m", p.rate_milli);
            set_i(&mut pd, "c_rate", p.customer_rate_paise);
            set_i(&mut pd, "c_rate_m", p.customer_rate_milli);
            Bson::Document(pd)
        }).collect::<Vec<_>>());
    }
    if body.work_items.is_empty() { d.remove("w_items"); } else {
        d.insert("w_items", body.work_items.iter().map(|it| {
            let mut id = doc! { "name": &it.name, "wt": it.weight_mg };
            set_s(&mut id, "pro_id", &it.product_id);
            set_i(&mut id, "touch", it.touch_bps);
            if it.has_return {
                id.insert("hret", true);
                set_i(&mut id, "ret", it.return_mg);
                set_s(&mut id, "rsn", &it.reason);
            }
            Bson::Document(id)
        }).collect::<Vec<_>>());
    }
    Ok(())
}

/// POST /api/records/works
pub async fn create_work(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<WorkBody>) -> Response {
    let actor = match auth_wf(&state, &Method::POST, &headers, "works", true).await { Ok(a) => a, Err(r) => return r };
    let tab = tab_header(&headers);
    let tid = &actor.tenant_id;
    let co = match load_company(&state.db, &state.auth, tid).await { Ok(c) => c, Err(e) => return AppErr::Internal(e).into_response("create_work") };
    let id = new_uuid();
    let code = code_of("WRK", &id);
    // The work, the balances, stock and process step it moves, and its commission land together.
    let (sr, ar, cr, br, ir, code_r) = (&state, &actor, &co, &body, &id, &code);
    let saved = tx(|| async move {
        let (state, tid, mut body, now) = (sr, &ar.tenant_id, br.clone(), bson_now_ms());
        let mut d = doc! { "_id": ir, "tid": tid, "code": code_r, "status": "recorded", "c_at": now, "u_at": now };
        fill_work_doc(state, tid, cr, &mut d, &mut body).await?;
        apply_work_stock(state, ar, &d, 1).await?;
        apply_process_link(state, tid, &mut d, None, body.mark_done).await?;
        bill_work(state, tid, cr, &mut d).await?;
        may_link(&ar.role, None, &d)?;
        let bal = post_work_bal(state, tid, &d, 1).await?;
        d.insert("bal", bal);
        state.db.insert_doc(&state.db.main_db, "works", ir, &d).await?;
        sync_commission(state, tid, &d, true).await?;
        Ok(d)
    }).await;
    let d = match saved { Ok(d) => d, Err(e) => return e.into_response("create_work") };
    if !gbool(&d, "open") {
        let _ = sync_reminder(&state, tid, ReminderLink { kind: "works".into(), id: id.clone(), want: false, ..Default::default() }).await;
    }
    let names = batch_emp_names(&state, tid, std::slice::from_ref(&d)).await;
    let out = record_to_json("works", &d, &names);
    state.redis.publish_changed(tid, "records", &tab, true);
    spawn_audit(&state.db, &actor, "created works", "works", &id, &code, "POST", "/api/records/works", None::<&Value>, Some(&out));
    ok_val(StatusCode::CREATED, &saved_line(&d, &code), out)
}

/// saved_line is what the app says once a work is saved.
fn saved_line(wdoc: &Document, code: &str) -> String {
    if is_pending(wdoc) { format!("Work {code} saved as pending: nothing is posted until you finish it") } else { format!("Work {code} saved") }
}

/// own_work reads a work a request changes: the company's, not deleted or settled, and not a commission, which follows
/// the bill or work it came from.
async fn own_work(state: &AppState, tid: &str, id: &str) -> Result<(Document, i64), AppErr> {
    let found = state.db.get_doc(&state.db.main_db, "works", id).await?;
    let Some((d, ver)) = found.filter(|(d, _)| d.get_str("tid").ok() == Some(tid) && is_live(d)) else {
        return Err(AppErr::NotFound("Work not found".into()));
    };
    if gstr(&d, "type") == "commission" {
        return Err(AppErr::Biz(format!("{} is an affiliate commission; it follows its bill or work, so change that instead", gstr(&d, "code"))));
    }
    Ok((d, ver))
}

/// PATCH /api/records/works/:id
pub async fn update_work(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>, Json(body): Json<WorkBody>) -> Response {
    let actor = match auth_wf(&state, &Method::PATCH, &headers, "works", true).await { Ok(a) => a, Err(r) => return r };
    let tab = tab_header(&headers);
    let tid = &actor.tenant_id;
    let co = match load_company(&state.db, &state.auth, tid).await { Ok(c) => c, Err(e) => return AppErr::Internal(e).into_response("upd_work") };
    // What the work posted is taken back and the new figures posted, together with the work itself.
    let (sr, ar, cr, br, ir) = (&state, &actor, &co, &body, &id);
    let saved = tx(|| async move {
        let (state, tid, mut body) = (sr, &ar.tenant_id, br.clone());
        let (old, ver) = own_work(state, tid, ir).await?;
        if body.metal.is_empty() { body.metal = metal_from_bson(&gstr(&old, "c")); }
        if body.date.is_empty() { body.date = gstr(&old, "date"); }
        if body.w_type.is_empty() { body.w_type = gstr(&old, "type"); }
        let mut next = old.clone();
        fill_work_doc(state, tid, cr, &mut next, &mut body).await?;
        post_work_bal(state, tid, &old, -1).await?;
        apply_work_stock(state, ar, &old, -1).await?;
        apply_work_stock(state, ar, &next, 1).await?;
        apply_process_link(state, tid, &mut next, Some(&old), body.mark_done).await?;
        bill_work(state, tid, cr, &mut next).await?;
        may_link(&ar.role, Some(&old), &next)?;
        next.insert("u_at", bson_now_ms());
        let bal = post_work_bal(state, tid, &next, 1).await?;
        next.insert("bal", bal);
        if !state.db.replace_doc_cas(&state.db.main_db, "works", ir, ver, &old, &next).await? {
            return Err(AppErr::Conflict("Work changed meanwhile; try again".into()));
        }
        sync_commission(state, tid, &next, true).await?;
        Ok((old, next))
    }).await;
    let (old_doc, next) = match saved { Ok(v) => v, Err(e) => return e.into_response("upd_work") };
    if !gbool(&next, "open") {
        let _ = sync_reminder(&state, tid, ReminderLink { kind: "works".into(), id: id.clone(), want: false, ..Default::default() }).await;
    }
    let names = batch_emp_names(&state, tid, &[old_doc.clone(), next.clone()]).await;
    let before_j = record_to_json("works", &old_doc, &names);
    let after_j = record_to_json("works", &next, &names);
    state.redis.publish_changed(tid, "records", &tab, true);
    let code = gstr(&next, "code");
    spawn_audit(&state.db, &actor, "updated works", "works", &id, &code, "PATCH", &format!("/api/records/works/{id}"), Some(&before_j), Some(&after_j));
    ok_val(StatusCode::OK, &saved_line(&next, &code), after_j)
}

/// MergeBody is what merge_works is sent: the works, and the day the merged one counts on ("" for the earliest of theirs).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MergeBody {
    pub ids: Vec<String>,
    pub date: String,
}

fn work_rows<'a>(d: &'a Document, list: &str) -> impl Iterator<Item = &'a Document> {
    d.get_array(list).ok().into_iter().flatten().filter_map(Bson::as_document)
}

/// unlike is why two works cannot become one, None when they can. One work holds one employee, one template, one rate and one
/// process step, and is finished or not as a whole; a difference in any of them would be lost, or would change what the
/// employee is owed or what is still out with them. The app checks the same (mergeworks.ts) to say so before it asks.
fn unlike(a: &Document, b: &Document) -> Option<&'static str> {
    let same = |fields: &[&str]| fields.iter().all(|f| gstr(a, f) == gstr(b, f));
    let rate = |d: &Document, r: &str, m: &str| rate_milli_of(gi64(d, r), gi64(d, m));
    let same_rate = |r: &str, m: &str| rate(a, r, m) == rate(b, r, m);
    // Only a work with a picked product can take stock, so one without any goes with either kind.
    let picks = |d: &Document| work_rows(d, "w_items").any(|i| !gstr(i, "pro_id").is_empty());
    if !same(&["cus_id"]) {
        return Some("are of different employees");
    }
    if !same(&["c"]) {
        return Some("are of different metals");
    }
    if is_pending(a) != is_pending(b) {
        return Some("are not both pending: finish the pending one first");
    }
    if !same(&["tpl_id", "type"]) {
        return Some("are of different templates");
    }
    if gbool(a, "open") != gbool(b, "open") {
        return Some("are not both finished: fill in what came back on the unfinished one first");
    }
    if !same_rate("rate", "rate_m") {
        return Some("have different rates: give them one rate first");
    }
    if !same(&["prc_id", "prc_pro", "prc_cus"]) {
        return Some("are for different processes");
    }
    if gbool(a, "prc_own") != gbool(b, "prc_own") || !same_rate("prc_g_rate", "prc_g_rate_m") || !same_rate("prc_p_rate", "prc_p_rate_m") {
        return Some("have different customer's prices");
    }
    if !same(&["aff_id"]) || gi64(a, "aff_bps") != gi64(b, "aff_bps") {
        return Some("have different affiliate commissions");
    }
    if picks(a) && picks(b) && (gbool(a, "rm_stk") != gbool(b, "rm_stk") || gbool(a, "stk_full") != gbool(b, "stk_full")) {
        return Some("take their products off stock in different ways");
    }
    None
}

/// joined_work is works (the oldest first) as one: the first with every figure added up and the rows of all. Nothing is worked
/// out anew, so to the paisa and the milligram it holds what they held together. Piece rows of one name and rate become one.
fn joined_work(works: &[Document], date: &str) -> Result<Document, AppErr> {
    let mut d = works[0].clone();
    for f in ["wt", "ret_wt", "net", "fine", "amt", "aff_amt", "prc_c_amt", "prc_pcs"] {
        set_i(&mut d, f, works.iter().map(|w| gi64(w, f)).sum());
    }
    if ["wt", "ret_wt", "net"].iter().any(|f| gi64(&d, f) > MAX_WEIGHT) || gi64(&d, "amt").abs() > MAX_MONEY {
        return Err(AppErr::Biz("Together these works are outside the supported range".into()));
    }
    let too_many = || AppErr::Biz("One work holds up to 50 rows of pieces and 100 products: merge fewer works at a time".into());
    let mut pieces: Vec<Document> = Vec::new();
    for p in works.iter().flat_map(|w| work_rows(w, "w_pcs")) {
        // Past the limit it stops at once, as each row is compared with all those kept.
        if pieces.len() > 50 {
            return Err(too_many());
        }
        let key = |x: &Document| (gstr(x, "name").to_lowercase(), rate_milli_of(gi64(x, "rate"), gi64(x, "rate_m")), rate_milli_of(gi64(x, "c_rate"), gi64(x, "c_rate_m")));
        match pieces.iter_mut().find(|x| key(x) == key(p)) {
            Some(x) => {
                x.insert("pcs", gi64(x, "pcs") + gi64(p, "pcs"));
                x.insert("amt", gi64(x, "amt") + gi64(p, "amt"));
            }
            None => pieces.push(p.clone()),
        }
    }
    let items: Vec<Document> = works.iter().flat_map(|w| work_rows(w, "w_items")).cloned().collect();
    if pieces.len() > 50 || items.len() > 100 {
        return Err(too_many());
    }
    let picks = |w: &&Document| work_rows(w, "w_items").any(|i| !gstr(i, "pro_id").is_empty());
    let stock = works.iter().find(picks).unwrap_or(&works[0]);
    set_b(&mut d, "rm_stk", gbool(stock, "rm_stk"));
    set_b(&mut d, "stk_full", gbool(stock, "stk_full"));
    // What the works were called and what was noted on them, each once.
    let each = |f: &str| {
        let mut out: Vec<String> = Vec::new();
        for s in works.iter().map(|w| gstr(w, f).trim().to_string()).filter(|s| !s.is_empty()) {
            if !out.contains(&s) {
                out.push(s);
            }
        }
        out
    };
    let (name, notes) = (each("name").join(", "), each("notes").join("\n"));
    if notes.len() > 2000 {
        return Err(AppErr::Biz("Their notes are too long for one work: shorten them first".into()));
    }
    // Names too long for one stay the first work's.
    if name.len() <= 160 {
        d.insert("name", name);
    }
    set_s(&mut d, "notes", &notes);
    d.insert("date", date);
    // Finished on the last day one of them was, and never before the day the merged work counts on.
    let finished = works.iter().map(|w| gstr(w, "dn_d")).max().unwrap_or_default();
    let finished = if gbool(&d, "open") { finished } else { finished.max(date.to_string()) };
    set_s(&mut d, "dn_d", &finished);
    let mut comments: Vec<Document> = works.iter().flat_map(|w| work_rows(w, "cmts")).cloned().collect();
    comments.sort_by_key(|c| c.get_datetime("at").map(|t| t.timestamp_millis()).unwrap_or(0));
    // What it is made of. A work that was itself merged brings its own list instead of itself.
    let made_of: Vec<Document> = works
        .iter()
        .flat_map(|w| {
            let own: Vec<Document> = work_rows(w, "mrg").cloned().collect();
            if own.is_empty() {
                let mut m = doc! { "id": gstr(w, "_id"), "code": gstr(w, "code"), "date": gstr(w, "date") };
                for (to, from) in [("wt", "wt"), ("ret", "ret_wt"), ("net", "net"), ("amt", "amt")] {
                    set_i(&mut m, to, gi64(w, from));
                }
                set_i(&mut m, "pcs", work_rows(w, "w_pcs").map(|p| gi64(p, "pcs")).sum());
                vec![m]
            } else {
                own
            }
        })
        .collect();
    for (f, rows) in [("w_pcs", pieces), ("w_items", items), ("cmts", comments), ("mrg", made_of)] {
        if rows.is_empty() {
            d.remove(f);
        } else {
            d.insert(f, rows.into_iter().map(Bson::Document).collect::<Vec<_>>());
        }
    }
    Ok(d)
}

/// merge_works: POST /api/records/works/merge {ids, date} makes one work of 2 to 50 works of one employee. The oldest stays
/// (of works on one day, the first in ids), with the figures and rows of all (joined_work); the others are deleted. What they
/// posted stays posted as it is: the employee's balance, the products' stock and what a process's customer is charged come to
/// the same before and after, so only the works themselves, their commissions and the process step one of them finished are
/// written.
pub async fn merge_works(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<MergeBody>) -> Response {
    let actor = match auth_wf(&state, &Method::POST, &headers, "works", true).await { Ok(a) => a, Err(r) => return r };
    let tab = tab_header(&headers);
    let tid = &actor.tenant_id;
    let few = || AppErr::Biz("Choose 2 to 50 works to merge".into()).into_response("merge_works");
    // How many were sent is looked at first: each is compared with all before it, which for the hundred thousand that fit in a
    // request would hold up the whole server for a minute.
    if body.ids.len() > 50 {
        return few();
    }
    let mut ids: Vec<String> = Vec::new();
    for id in &body.ids {
        if !ids.contains(id) {
            ids.push(id.clone());
        }
    }
    if ids.len() < 2 {
        return few();
    }
    let (sr, ar, ir, day) = (&state, &actor, &ids, &body.date);
    let saved = tx(|| async move {
        let (state, tid) = (sr, &ar.tenant_id);
        let mut works: Vec<(Document, i64)> = Vec::with_capacity(ir.len());
        for id in ir {
            works.push(own_work(state, tid, id).await?);
        }
        // The first of them by date stays; of works on one day, the one sent first, as the window that asked has named it.
        works.sort_by_key(|(d, _)| gstr(d, "date"));
        let docs: Vec<Document> = works.iter().map(|(d, _)| d.clone()).collect();
        let main = &docs[0];
        for w in &docs {
            if let Some(why) = unlike(main, w) {
                return Err(AppErr::Biz(format!("{} and {} {why}", gstr(main, "code"), gstr(w, "code"))));
            }
            if !gstr(w, "prc_c_stl").is_empty() {
                return Err(AppErr::Biz(format!("What {} charged its process's customer is settled with them; undo that settlement first", gstr(w, "code"))));
            }
        }
        let (first, last) = (gstr(main, "date"), docs.iter().map(|d| gstr(d, "date")).max().unwrap_or_default());
        let date = if day.is_empty() { first.clone() } else { day.clone() };
        if !valid_day(&date) || date < first || date > last {
            return Err(AppErr::Biz("Choose a date from the first of these works to the last".into()));
        }
        let mut next = joined_work(&docs, &date)?;
        let (main_id, now) = (gstr(main, "_id"), bson_now_ms());
        next.insert("u_at", now);
        // Taken off and put on again, which comes to nothing: it says where the employee's balance stands with this work on it.
        post_work_bal(state, tid, &next, -1).await?;
        let bal = post_work_bal(state, tid, &next, 1).await?;
        next.insert("bal", bal);
        let mut gone = Vec::with_capacity(docs.len() - 1);
        for (old, ver) in &works[1..] {
            let id = gstr(old, "_id");
            // A commission already settled with its partner stays as it is and counts for the merged work from now on; an open one
            // goes with its work, and the merged work's own (sync_commission below) takes its place.
            let lo = encode_str_key(&id);
            for (c, cver) in state.db.query_idx_docs(&state.db.main_db, "works", "tid_1_aff_src_1", encode_str_key(tid), Some(lo.clone()), successor(&lo), false, false, None).await? {
                if gbool(&c, "is_delete") || !gbool(&c, "is_settle") {
                    continue;
                }
                let mut moved = c.clone();
                moved.insert("aff_src", &main_id);
                moved.insert("u_at", now);
                state.db.replace_doc_cas(&state.db.main_db, "works", &gstr(&c, "_id"), cver, &c, &moved).await?;
            }
            let mut del = old.clone();
            del.insert("is_delete", true);
            del.insert("d_at", now);
            del.insert("d_by", &ar.user_id);
            del.insert("u_at", now);
            // Its share of what the customer is charged is on the merged work now, so nothing may count it here again.
            del.remove("prc_c_amt");
            if !state.db.replace_doc_cas(&state.db.main_db, "works", &id, *ver, old, &del).await? {
                return Err(AppErr::Conflict("One of these works changed meanwhile; try again".into()));
            }
            sync_commission(state, tid, &del, false).await?;
            gone.push(old.clone());
        }
        if !state.db.replace_doc_cas(&state.db.main_db, "works", &main_id, works[0].1, main, &next).await? {
            return Err(AppErr::Conflict("One of these works changed meanwhile; try again".into()));
        }
        sync_commission(state, tid, &next, true).await?;
        // The process step one of the others finished is finished by the merged work now.
        let step = gstr(main, "prc_id");
        if !step.is_empty() {
            let others: Vec<String> = gone.iter().map(|d| gstr(d, "_id")).collect();
            state.db.update_doc_with(&state.db.main_db, "products", &gstr(main, "prc_pro"), |old| {
                if old.get_str("tid").ok() != Some(tid.as_str()) { return Ok(None); }
                let mut prc: Vec<Document> = work_rows(old, "prc").cloned().collect();
                let Some(s) = prc.iter_mut().find(|s| gstr(s, "id") == step && others.contains(&gstr(s, "w_id"))) else { return Ok(None) };
                s.insert("w_id", &main_id);
                let mut next = old.clone();
                next.insert("prc", prc.into_iter().map(Bson::Document).collect::<Vec<_>>());
                next.insert("u_at", now);
                Ok(Some((next, ())))
            }).await?;
        }
        Ok((main.clone(), next, gone))
    }).await;
    let (before, next, gone) = match saved { Ok(v) => v, Err(e) => return e.into_response("merge_works") };
    let names = batch_emp_names(&state, tid, std::slice::from_ref(&next)).await;
    let (before_j, after_j) = (record_to_json("works", &before, &names), record_to_json("works", &next, &names));
    let (id, code) = (gstr(&next, "_id"), gstr(&next, "code"));
    let codes = gone.iter().map(|d| gstr(d, "code")).collect::<Vec<_>>().join(", ");
    let path = "/api/records/works/merge";
    spawn_audit(&state.db, &actor, "updated works", "works", &id, &format!("{code} · merged with {codes}"), "POST", path, Some(&before_j), Some(&after_j));
    for old in &gone {
        let old_id = gstr(old, "_id");
        let _ = sync_reminder(&state, tid, ReminderLink { kind: "works".into(), id: old_id.clone(), want: false, ..Default::default() }).await;
        spawn_audit(&state.db, &actor, "deleted works", "works", &old_id, &format!("{} · merged into {code}", gstr(old, "code")), "POST", path, Some(&record_to_json("works", old, &names)), None::<&Value>);
    }
    state.redis.publish_changed(tid, "records", &tab, true);
    ok_val(StatusCode::OK, &format!("{} works merged into {code}", gone.len() + 1), after_j)
}

/// DELETE /api/records/works/:id
pub async fn delete_work(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let actor = match auth_wf(&state, &Method::DELETE, &headers, "works", true).await { Ok(a) => a, Err(r) => return r };
    let tab = tab_header(&headers);
    let tid = &actor.tenant_id;
    // Everything the work posted is taken back with it, or it stays as it was and the reply says why.
    let (sr, ar, ir) = (&state, &actor, &id);
    let gone = tx(|| async move {
        let (state, tid) = (sr, &ar.tenant_id);
        let (old, ver) = own_work(state, tid, ir).await?;
        post_work_bal(state, tid, &old, -1).await?;
        apply_work_stock(state, ar, &old, -1).await?;
        let mut del = old.clone();
        charge_process_customer(state, tid, &mut del, "", 0).await?;
        del.remove("prc_id");
        may_link(&ar.role, Some(&old), &del)?;
        apply_process_link(state, tid, &mut del, Some(&old), None).await?;
        let now = bson_now_ms();
        del.insert("is_delete", true); del.insert("d_at", now); del.insert("d_by", &ar.user_id); del.insert("u_at", now);
        if !state.db.replace_doc_cas(&state.db.main_db, "works", ir, ver, &old, &del).await? {
            return Err(AppErr::Conflict("Work changed meanwhile; try again".into()));
        }
        sync_commission(state, tid, &del, false).await?;
        Ok(old)
    }).await;
    let old_doc = match gone { Ok(d) => d, Err(e) => return e.into_response("del_work") };
    let _ = sync_reminder(&state, tid, ReminderLink { kind: "works".into(), id: id.clone(), want: false, ..Default::default() }).await;
    state.redis.publish_changed(tid, "records", &tab, true);
    let code = gstr(&old_doc, "code");
    spawn_audit(&state.db, &actor, "deleted works", "works", &id, &format!("{code} · soft deleted"), "DELETE", &format!("/api/records/works/{id}"), None::<&Value>, None::<&Value>);
    ok_val(StatusCode::OK, &format!("Work {code} deleted. The employee and customer balances are reversed."), Value::Null)
}
