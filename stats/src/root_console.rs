use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Multipart, Path as AxPath, Query, State};
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use bson::{doc, Bson, DateTime as BsonDateTime, Document};
use chrono::{DateTime, NaiveDate, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::auth::{
    authenticate_actor_ex, enforce_csrf, enforce_rate_limit_named, fail_resp, session_key,
    AuthedActor,
};
use crate::handlers::AppState;
use crate::mcx_api::{active_expiries_for, refresh_mcx_expiries};
use crate::ops::{bson_now_ms, create_notice, new_uuid, ok_val, spawn_audit, valid_day};
use crate::payments::{
    activate_plan_order, bank_doc_to_json, gateway_is_set, load_gateway, open_secret, payout_to,
    plan_order_to_json, refresh_plan_order, seal_secret, settlement_to_json, split_to_json,
    valid_ref_word, MAX_FEE_BPS,
};
use crate::records_ext::{bson_dt_rfc, gbool, gdt_ms, gi64, gstr, load_name_maps, record_to_json, set_s};
use crate::search::RECORD_KINDS;
use crate::settings::{company_doc_to_json, on_master};
use crate::site::{extract_semver, invalidate_site_cache, invalidate_sum_cache, valid_installer_name};

const ROOT_UNLOCK_IDLE_SECS: u64 = 15 * 60;
const ROOT_UNLOCK_MAX_SECS: i64 = 2 * 3600;

fn unlock_key(state: &AppState, headers: &HeaderMap) -> String {
    let tok = crate::auth::extract_token(headers).map(|(t, _)| t).unwrap_or("");
    let sk = session_key(tok);
    format!("annexprime:{}:root-ok:{}", state.redis.database(), sk)
}

async fn root_only(
    state: &AppState,
    headers: &HeaderMap,
    csrf: Option<Method>,
) -> Result<(AuthedActor, Document, String), Response> {
    if !on_master(state, headers) {
        return Err(fail_resp(404, "Not found"));
    }
    let (actor, sess, _) = authenticate_actor_ex(headers, &state.db, &state.redis, &state.auth, true).await?;
    if let Some(m) = csrf {
        enforce_csrf(&m, headers, &actor)?;
    }
    enforce_rate_limit_named(&actor, "root", 120, 60, &state.redis).await?;
    let Some((u, _)) = state.db.get_doc(&state.db.main_ks, "users", &actor.user_id).await.ok().flatten() else {
        return Err(fail_resp(404, "Not found"));
    };
    if !gbool(&u, "root") || !sess.master {
        return Err(fail_resp(404, "Not found"));
    }
    let root_tid = gstr(&u, "tid");
    if sess.tenant_id != root_tid {
        return Err(fail_resp(403, "Switch to the company you registered to open the root console"));
    }
    Ok((actor, u, root_tid))
}

async fn root_unlocked(
    state: &AppState,
    headers: &HeaderMap,
    csrf: Option<Method>,
) -> Result<(AuthedActor, Document, String), Response> {
    let res = root_only(state, headers, csrf).await?;
    let uk = unlock_key(state, headers);
    let Some(raw) = state.redis.get_bytes(&uk).await.ok().flatten() else {
        return Err(fail_resp(428, "Confirm your password to open the root console"));
    };
    let at: i64 = String::from_utf8_lossy(&raw).parse().unwrap_or(0);
    if Utc::now().timestamp() - at > ROOT_UNLOCK_MAX_SECS {
        return Err(fail_resp(428, "Confirm your password to open the root console"));
    }
    let _ = state.redis.set_str_ex(&uk, &at.to_string(), ROOT_UNLOCK_IDLE_SECS).await;
    Ok(res)
}

/// GET /api/root/unlock
pub async fn root_lock_state(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = root_only(&state, &headers, None).await { return r; }
    let uk = unlock_key(&state, &headers);
    if let Some(raw) = state.redis.get_bytes(&uk).await.ok().flatten() {
        let at: i64 = String::from_utf8_lossy(&raw).parse().unwrap_or(0);
        if Utc::now().timestamp() - at <= ROOT_UNLOCK_MAX_SECS {
            let until = DateTime::from_timestamp((Utc::now().timestamp() + ROOT_UNLOCK_IDLE_SECS as i64).min(at + ROOT_UNLOCK_MAX_SECS), 0);
            return ok_val(StatusCode::OK, "Open", json!({ "unlocked": true, "until": until.map(|d| d.to_rfc3339()) }));
        }
    }
    ok_val(StatusCode::OK, "Locked", json!({ "unlocked": false }))
}

/// POST /api/root/unlock
pub async fn unlock_root(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let (actor, u, _) = match root_only(&state, &headers, Some(Method::POST)).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    if let Err(r) = enforce_rate_limit_named(&actor, "root-unlock", 5, 900, &state.redis).await { return r; }
    let pw = body.get("password").and_then(Value::as_str).unwrap_or("");
    let hash = gstr(&u, "pwd_h");
    if pw.is_empty() || hash.is_empty() || !bcrypt::verify(pw, &hash).unwrap_or(false) {
        return fail_resp(422, "Your password is not right");
    }
    let now = Utc::now().timestamp();
    let uk = unlock_key(&state, &headers);
    if state.redis.set_str_ex(&uk, &now.to_string(), ROOT_UNLOCK_IDLE_SECS).await.is_err() {
        return fail_resp(503, "Could not open the root console; try again");
    }
    let until = DateTime::from_timestamp(now + ROOT_UNLOCK_IDLE_SECS as i64, 0);
    ok_val(StatusCode::OK, "Root console open", json!({ "unlocked": true, "until": until.map(|d| d.to_rfc3339()) }))
}

/// DELETE /api/root/unlock
pub async fn lock_root(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = root_only(&state, &headers, Some(Method::DELETE)).await { return r; }
    state.redis.del(&unlock_key(&state, &headers)).await;
    ok_val(StatusCode::OK, "Root console locked", Value::Null)
}

async fn load_accounts_list(state: &AppState) -> Vec<Value> {
    let users = state.db.scan_col_docs(&state.db.main_ks, "users").await.unwrap_or_default();
    let companies = state.db.scan_col_docs(&state.db.main_ks, "companies").await.unwrap_or_default();
    let subs = state.db.scan_col_docs(&state.db.main_ks, "subscriptions").await.unwrap_or_default();
    let plans = state.db.scan_col_docs(&state.db.main_ks, "plans").await.unwrap_or_default();

    let co_map: BTreeMap<String, Document> = companies.into_iter().map(|(d, _)| (gstr(&d, "_id"), d)).collect();
    let sub_map: BTreeMap<String, Document> = subs.into_iter().map(|(d, _)| (gstr(&d, "_id"), d)).collect();
    let plan_map: BTreeMap<String, Document> = plans.into_iter().map(|(d, _)| (gstr(&d, "_id"), d)).collect();

    let mut out = Vec::new();
    for (u, _) in &users {
        if gstr(u, "role") != "owner" {
            continue;
        }
        let uid = gstr(u, "_id");
        let tid = gstr(u, "tid");
        let co = co_map.get(&tid);
        let sub = sub_map.get(&uid);
        let plan_id = sub.map(|s| gstr(s, "plan")).unwrap_or_default();
        let plan_name = plan_map.get(&plan_id).map(|p| gstr(p, "name")).unwrap_or_default();
        let mut firms = vec![tid.clone()];
        if let Ok(arr) = u.get_array("firms") {
            for f in arr.iter().filter_map(Bson::as_str) {
                if !firms.contains(&f.to_string()) { firms.push(f.to_string()); }
            }
        }
        let team_count = users.iter().filter(|(m, _)| gstr(m, "role") != "owner" && firms.contains(&gstr(m, "tid"))).count();
        out.push(json!({
            "id": uid,
            "tenantId": tid,
            "name": gstr(u, "name"),
            "email": gstr(u, "email"),
            "username": gstr(u, "uname"),
            "company": co.map(|c| gstr(c, "name")).unwrap_or_default(),
            "phone": co.map(|c| gstr(c, "phone")).unwrap_or_default(),
            "city": co.map(|c| gstr(c, "city")).unwrap_or_default(),
            "verified": co.is_some_and(|c| gbool(c, "ver")),
            "root": gbool(u, "root"),
            "active": gbool(u, "active"),
            "suspended": gstr(u, "susp"),
            "fullAi": gbool(u, "ai_all"),
            "liveRate": gbool(u, "lr_on"),
            "storageLimitMb": gi64(u, "st_lim"),
            "firmsCount": firms.len(),
            "teamCount": team_count,
            "firms": firms.iter().filter_map(|fid| co_map.get(fid).map(|c| json!({
                "id": fid,
                "name": gstr(c, "name"),
                "verified": gbool(c, "ver"),
            }))).collect::<Vec<_>>(),
            "subscription": sub.map(|s| json!({
                "planId": plan_id,
                "plan": plan_name,
                "full": gbool(s, "full"),
                "free": gbool(s, "free"),
                "endsAt": bson_dt_rfc(s, "to"),
                "note": gstr(s, "note"),
            })),
            "createdAt": bson_dt_rfc(u, "c_at"),
        }));
    }
    out
}

/// GET /api/root/overview
pub async fn root_overview(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, None).await { return r; }
    let accounts = load_accounts_list(&state).await;
    let plans = state.db.scan_col_docs(&state.db.main_ks, "plans").await.unwrap_or_default().len();
    let problems = state.db.scan_col_docs(&state.db.main_ks, "problems").await.unwrap_or_default();
    let open_problems = problems.iter().filter(|(p, _)| gstr(p, "status") != "closed").count();
    let blocks = state.db.scan_col_docs(&state.db.main_ks, "blocked_devices").await.unwrap_or_default().len();
    ok_val(
        StatusCode::OK,
        "Overview",
        json!({
            "accounts": accounts.len(),
            "companies": accounts.iter().map(|a| a.get("firmsCount").and_then(Value::as_u64).unwrap_or(1)).sum::<u64>(),
            "plans": plans,
            "openProblems": open_problems,
            "blocks": blocks,
        }),
    )
}

#[derive(Deserialize)]
pub struct SearchQ {
    pub q: Option<String>,
}

/// GET /api/root/accounts
pub async fn root_accounts(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<SearchQ>,
) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, None).await { return r; }
    let mut list = load_accounts_list(&state).await;
    if let Some(term) = q.q.map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()) {
        list.retain(|a| a.to_string().to_lowercase().contains(&term));
    }
    ok_val(StatusCode::OK, &format!("{} accounts", list.len()), list)
}

/// PUT /api/root/accounts/{id}/subscription
pub async fn give_subscription(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(id): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let (actor, _, _) = match root_unlocked(&state, &headers, Some(Method::PUT)).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    let Some((u, _)) = state.db.get_doc(&state.db.main_ks, "users", &id).await.ok().flatten() else {
        return fail_resp(404, "Account not found");
    };
    let plan_id = body.get("planId").and_then(Value::as_str).unwrap_or("").trim();
    let full = body.get("full").and_then(Value::as_bool).unwrap_or(false);
    let free = body.get("free").and_then(Value::as_bool).unwrap_or(false);
    let note = body.get("note").and_then(Value::as_str).unwrap_or("").trim();
    let ends_at = body
        .get("endsAt")
        .and_then(Value::as_str)
        .and_then(|s| NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok())
        .and_then(|d| d.and_hms_opt(23, 59, 59))
        .map(|dt| BsonDateTime::from_millis(dt.and_utc().timestamp_millis()));

    let mut sub = doc! { "_id": &id, "by": &actor.user_id, "at": bson_now_ms() };
    if !plan_id.is_empty() { sub.insert("plan", plan_id); }
    if full { sub.insert("full", true); }
    if free { sub.insert("free", true); }
    if !note.is_empty() { sub.insert("note", note); }
    if let Some(to) = ends_at { sub.insert("to", to); }
    let _ = state.db.upsert_doc_unchecked(&state.db.main_ks, "subscriptions", &id, &sub).await;
    let tid = gstr(&u, "tid");
    state.redis.del(&format!("annexprime:{}:access:{tid}", state.redis.database())).await;
    ok_val(StatusCode::OK, "Subscription updated", Value::Null)
}

/// DELETE /api/root/accounts/{id}/subscription
pub async fn end_subscription(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(id): AxPath<String>,
) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, Some(Method::DELETE)).await { return r; }
    let _ = state.db.delete_doc(&state.db.main_ks, "subscriptions", &id).await;
    if let Some((u, _)) = state.db.get_doc(&state.db.main_ks, "users", &id).await.ok().flatten() {
        let tid = gstr(&u, "tid");
        state.redis.del(&format!("annexprime:{}:access:{tid}", state.redis.database())).await;
    }
    ok_val(StatusCode::OK, "Subscription ended", Value::Null)
}

/// POST /api/root/accounts/{id}/suspend
pub async fn suspend_account(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(id): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, Some(Method::POST)).await { return r; }
    let reason = body.get("reason").and_then(Value::as_str).unwrap_or("").trim();
    let _ = state
        .db
        .update_doc_with(&state.db.main_ks, "users", &id, |old| {
            let mut n = old.clone();
            if reason.is_empty() { n.remove("susp"); } else { n.insert("susp", reason); }
            Ok(Some((n, ())))
        })
        .await;
    state.auth.hot_users.remove(&id);
    if let Some((u, _)) = state.db.get_doc(&state.db.main_ks, "users", &id).await.ok().flatten() {
        let tid = gstr(&u, "tid");
        state.redis.del(&format!("annexprime:{}:access:{tid}", state.redis.database())).await;
    }
    ok_val(StatusCode::OK, if reason.is_empty() { "Account restored" } else { "Account suspended" }, Value::Null)
}

async fn toggle_person_flag(
    state: Arc<AppState>,
    headers: HeaderMap,
    id: String,
    body: Value,
    bson_key: &'static str,
    on_msg: &'static str,
    off_msg: &'static str,
) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, Some(Method::POST)).await { return r; }
    let on = body.get("enabled").or_else(|| body.get("on")).and_then(Value::as_bool).unwrap_or(false);
    let _ = state
        .db
        .update_doc_with(&state.db.main_ks, "users", &id, |old| {
            let mut n = old.clone();
            if on { n.insert(bson_key, true); } else { n.remove(bson_key); }
            Ok(Some((n, ())))
        })
        .await;
    state.auth.hot_users.remove(&id);
    ok_val(StatusCode::OK, if on { on_msg } else { off_msg }, json!({ "on": on }))
}

/// POST /api/root/people/{id}/ai
pub async fn ai_access(State(s): State<Arc<AppState>>, h: HeaderMap, AxPath(id): AxPath<String>, Json(b): Json<Value>) -> Response {
    toggle_person_flag(s, h, id, b, "ai_all", "Full AI enabled", "Full AI turned off").await
}

/// POST /api/root/people/{id}/live-rate
pub async fn live_rate_access(State(s): State<Arc<AppState>>, h: HeaderMap, AxPath(id): AxPath<String>, Json(b): Json<Value>) -> Response {
    toggle_person_flag(s, h, id, b, "lr_on", "Live rates enabled", "Live rates turned off").await
}

/// PATCH /api/root/accounts/{id}/storage
pub async fn set_storage_limit(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(id): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, Some(Method::PATCH)).await { return r; }
    let mb = body.get("storageMb").or_else(|| body.get("limitMb")).and_then(Value::as_i64).unwrap_or(0).clamp(0, 1_000_000);
    let _ = state
        .db
        .update_doc_with(&state.db.main_ks, "users", &id, |old| {
            let mut n = old.clone();
            if mb == 0 { n.remove("st_lim"); } else { n.insert("st_lim", mb); }
            Ok(Some((n, ())))
        })
        .await;
    state.auth.hot_users.remove(&id);
    ok_val(StatusCode::OK, "Storage limit updated", json!({ "storageMb": mb }))
}

fn plan_to_json(d: &Document) -> Value {
    let feats: Vec<String> = d
        .get_array("feat")
        .map(|a| a.iter().filter_map(Bson::as_str).map(ToString::to_string).collect())
        .unwrap_or_default();
    json!({
        "id": gstr(d, "_id"),
        "name": gstr(d, "name"),
        "about": gstr(d, "about"),
        "pricePaise": gi64(d, "price"),
        "days": gi64(d, "days"),
        "features": feats,
        "maxUsers": gi64(d, "m_u"),
        "maxCompanies": gi64(d, "m_f"),
        "storageMb": gi64(d, "st_mb"),
        "active": gbool(d, "on"),
        "default": gbool(d, "dflt"),
    })
}

/// GET /api/root/plans
pub async fn list_plans(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, None).await { return r; }
    let mut rows = state.db.scan_col_docs(&state.db.main_ks, "plans").await.unwrap_or_default();
    rows.sort_by_key(|(d, _)| gi64(d, "price"));
    let data: Vec<Value> = rows.into_iter().map(|(d, _)| plan_to_json(&d)).collect();
    ok_val(StatusCode::OK, &format!("{} plans", data.len()), data)
}

/// POST /api/root/plans
pub async fn create_plan(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    save_plan_inner(state, headers, Method::POST, None, body).await
}

/// PATCH /api/root/plans/{id}
pub async fn update_plan(State(state): State<Arc<AppState>>, headers: HeaderMap, AxPath(id): AxPath<String>, Json(body): Json<Value>) -> Response {
    save_plan_inner(state, headers, Method::PATCH, Some(id), body).await
}

async fn save_plan_inner(
    state: Arc<AppState>,
    headers: HeaderMap,
    method: Method,
    id_opt: Option<String>,
    body: Value,
) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, Some(method)).await { return r; }
    let name = body.get("name").and_then(Value::as_str).unwrap_or("").trim();
    if name.len() < 2 || name.len() > 80 {
        return fail_resp(400, "Enter a plan name (2–80 characters)");
    }
    let id = id_opt.unwrap_or_else(new_uuid);
    let feats: Vec<Bson> = body
        .get("features")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(|s| Bson::String(s.to_string())).collect())
        .unwrap_or_default();
    let d = doc! {
        "_id": &id,
        "name": name,
        "about": body.get("about").and_then(Value::as_str).unwrap_or("").trim(),
        "price": body.get("pricePaise").and_then(Value::as_i64).unwrap_or(0).max(0),
        "days": body.get("days").and_then(Value::as_i64).unwrap_or(30).max(1),
        "feat": feats,
        "m_u": body.get("maxUsers").and_then(Value::as_i64).unwrap_or(0).max(0),
        "m_f": body.get("maxCompanies").and_then(Value::as_i64).unwrap_or(0).max(0),
        "st_mb": body.get("storageMb").and_then(Value::as_i64).unwrap_or(0).max(0),
        "on": body.get("active").and_then(Value::as_bool).unwrap_or(true),
        "dflt": body.get("default").and_then(Value::as_bool).unwrap_or(false),
        "u_at": bson_now_ms(),
    };
    let _ = state.db.upsert_doc_unchecked(&state.db.main_ks, "plans", &id, &d).await;
    ok_val(StatusCode::OK, "Plan saved", plan_to_json(&d))
}

/// DELETE /api/root/plans/{id}
pub async fn delete_plan(State(state): State<Arc<AppState>>, headers: HeaderMap, AxPath(id): AxPath<String>) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, Some(Method::DELETE)).await { return r; }
    let _ = state.db.delete_doc(&state.db.main_ks, "plans", &id).await;
    ok_val(StatusCode::OK, "Plan deleted", Value::Null)
}

/// GET /api/root/payments
pub async fn root_payments(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, None).await { return r; }
    let gw = load_gateway(&state, "root").await;
    let mut orders = state.db.scan_col_docs(&state.db.main_ks, "plan_orders").await.unwrap_or_default();
    orders.sort_by(|a, b| gdt_ms(&b.0, "c_at").cmp(&gdt_ms(&a.0, "c_at")));
    ok_val(
        StatusCode::OK,
        "Payments",
        json!({
            "gateway": {
                "clientId": gw.as_ref().map(|g| gstr(g, "cid")).unwrap_or_default(),
                "clientVersion": gw.as_ref().map(|g| gstr(g, "ver")).unwrap_or_else(|| "1".into()),
                "live": gw.as_ref().is_some_and(|g| gbool(g, "live")),
                "set": gateway_is_set(gw.as_ref()),
                "feeBps": gw.as_ref().map(|g| gi64(g, "fee").clamp(0, MAX_FEE_BPS)).unwrap_or(0),
                "upi": gw.as_ref().map(|g| gstr(g, "upi")).unwrap_or_default(),
                "bank": bank_doc_to_json(gw.as_ref().and_then(|g| g.get_document("bank").ok())),
            },
            "orders": orders.into_iter().take(200).map(|(d, _)| plan_order_to_json(&d)).collect::<Vec<_>>(),
        }),
    )
}

/// PUT /api/root/payments
pub async fn save_root_payments(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let (actor, _, _) = match root_unlocked(&state, &headers, Some(Method::PUT)).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    let old = load_gateway(&state, "root").await;
    let mut next = old.clone().unwrap_or_else(|| doc! { "_id": "root" });
    let cid = body.get("clientId").and_then(Value::as_str).unwrap_or("").trim();
    if cid.is_empty() {
        next.remove("cid");
        next.remove("sec");
        next.remove("ver");
        next.remove("live");
    } else {
        let ver = body.get("clientVersion").and_then(Value::as_str).unwrap_or("1").trim();
        let live = body.get("live").and_then(Value::as_bool).unwrap_or(false);
        let secret_in = body.get("clientSecret").and_then(Value::as_str).unwrap_or("").trim();
        let secret = if !secret_in.is_empty() {
            secret_in.to_string()
        } else {
            old.as_ref()
                .filter(|g| gstr(g, "cid") == cid)
                .and_then(|g| g.get_binary_generic("sec").ok())
                .and_then(|b| open_secret(&state, "root", b))
                .unwrap_or_default()
        };
        if secret.is_empty() {
            return fail_resp(400, "Enter the Client Secret");
        }
        let Ok(sealed) = seal_secret(&state, "root", &secret) else {
            return fail_resp(500, "Could not seal payment secret");
        };
        next.insert("cid", cid);
        next.insert("sec", bson::Binary { subtype: bson::spec::BinarySubtype::Generic, bytes: sealed });
        next.insert("ver", ver);
        next.insert("live", live);
    }
    if let Some(fee) = body.get("feeBps").and_then(Value::as_i64) {
        if !(0..=MAX_FEE_BPS).contains(&fee) {
            return fail_resp(400, "AnnexOne's fee is 0–10% of a payment");
        }
        next.insert("fee", fee);
    }
    if let Some(upi) = body.get("upi").and_then(Value::as_str) {
        set_s(&mut next, "upi", upi.trim());
    }
    if let Some(bank) = body.get("bank").and_then(Value::as_object) {
        let acc = bank.get("account").and_then(Value::as_str).unwrap_or("").replace(' ', "");
        let ifsc = bank.get("ifsc").and_then(Value::as_str).unwrap_or("").trim().to_ascii_uppercase();
        if acc.is_empty() {
            next.remove("bank");
        } else {
            next.insert("bank", doc! {
                "name": bank.get("name").and_then(Value::as_str).unwrap_or("").trim(),
                "holder": bank.get("holder").and_then(Value::as_str).unwrap_or("").trim(),
                "acc": acc,
                "ifsc": ifsc,
                "branch": bank.get("branch").and_then(Value::as_str).unwrap_or("").trim(),
            });
        }
    }
    next.insert("by", &actor.name);
    next.insert("u_at", bson_now_ms());
    let _ = state.db.upsert_doc_unchecked(&state.db.main_ks, "pay_gateways", "root", &next).await;
    ok_val(StatusCode::OK, "Payment settings saved", Value::Null)
}

/// POST /api/root/plan-orders/{id}
pub async fn decide_plan_order(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(id): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let (actor, _, _) = match root_unlocked(&state, &headers, Some(Method::POST)).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    let action = body.get("action").and_then(Value::as_str).unwrap_or("");
    let Some((mut ord, _)) = state.db.get_doc(&state.db.main_ks, "plan_orders", &id).await.ok().flatten() else {
        return fail_resp(404, "Order not found");
    };
    match action {
        "check" => {
            refresh_plan_order(&state, &mut ord).await;
            ok_val(StatusCode::OK, "Checked", plan_order_to_json(&ord))
        }
        "approve" => {
            let paid = doc! { "at": bson_now_ms(), "m": "bank", "ref": gstr(&ord, "ref"), "by": &actor.name };
            match activate_plan_order(&state, &id, paid).await {
                Some(after) => ok_val(StatusCode::OK, "Plan activated", plan_order_to_json(&after)),
                None => fail_resp(409, "Could not activate order"),
            }
        }
        "reject" => {
            let why = body.get("reason").and_then(Value::as_str).unwrap_or("").trim();
            let _ = state
                .db
                .update_doc_with(&state.db.main_ks, "plan_orders", &id, |old| {
                    let mut n = old.clone();
                    n.insert("st", "rejected");
                    set_s(&mut n, "why", why);
                    n.insert("u_at", bson_now_ms());
                    Ok(Some((n, ())))
                })
                .await;
            ok_val(StatusCode::OK, "Turned down", Value::Null)
        }
        _ => fail_resp(400, "Approve, reject or check the order"),
    }
}

/// GET /api/root/settlements
pub async fn root_settlements(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, None).await { return r; }
    let mut splits = state.db.scan_col_docs(&state.db.main_ks, "pay_splits").await.unwrap_or_default();
    let mut stls = state.db.scan_col_docs(&state.db.main_ks, "pay_settlements").await.unwrap_or_default();
    let mut due_map: BTreeMap<String, (i64, i64, i64, i64, i64)> = BTreeMap::new();
    for (s, _) in &splits {
        if gstr(s, "st") == "due" {
            let tid = gstr(s, "tid");
            let at = gdt_ms(s, "at");
            let e = due_map.entry(tid).or_insert((0, 0, 0, 0, at));
            e.0 += gi64(s, "net");
            e.1 += gi64(s, "amt");
            e.2 += gi64(s, "fee");
            e.3 += 1;
            if at < e.4 { e.4 = at; }
        }
    }
    let mut due = Vec::new();
    for (tid, (net, amt, fee, cnt, first)) in due_map {
        let co = state.db.get_doc(&state.db.main_ks, "companies", &tid).await.ok().flatten().map(|(d, _)| d);
        let (method, to) = co.as_ref().map(payout_to).unwrap_or(("", String::new()));
        due.push(json!({
            "tid": tid,
            "company": co.as_ref().map(|c| gstr(c, "name")).unwrap_or_default(),
            "phone": co.as_ref().map(|c| gstr(c, "phone")).unwrap_or_default(),
            "netPaise": net,
            "amountPaise": amt,
            "feePaise": fee,
            "count": cnt,
            "since": DateTime::from_timestamp_millis(first).map(|d| d.to_rfc3339()),
            "method": method,
            "to": to,
        }));
    }
    splits.sort_by(|a, b| gdt_ms(&b.0, "at").cmp(&gdt_ms(&a.0, "at")));
    stls.sort_by(|a, b| gdt_ms(&b.0, "at").cmp(&gdt_ms(&a.0, "at")));
    let fee_bps = load_gateway(&state, "root").await.map(|g| gi64(&g, "fee").clamp(0, MAX_FEE_BPS)).unwrap_or(0);
    ok_val(
        StatusCode::OK,
        &format!("{} businesses to pay", due.len()),
        json!({
            "due": due,
            "splits": splits.into_iter().take(200).map(|(d, _)| split_to_json(&d)).collect::<Vec<_>>(),
            "settlements": stls.into_iter().take(100).map(|(d, _)| settlement_to_json(&d)).collect::<Vec<_>>(),
            "feeBps": fee_bps,
        }),
    )
}

/// POST /api/root/settlements/{tid}
pub async fn settle(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(tid): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let (actor, _, _) = match root_unlocked(&state, &headers, Some(Method::POST)).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    let ref_str = body.get("ref").and_then(Value::as_str).unwrap_or("").trim();
    let seen_amt = body.get("amountPaise").and_then(Value::as_i64).unwrap_or(0);
    if !valid_ref_word(ref_str) {
        return fail_resp(400, "Enter the transfer's reference (UTR or UPI reference), 6 to 40 letters and digits");
    }
    let Some((co, _)) = state.db.get_doc(&state.db.main_ks, "companies", &tid).await.ok().flatten() else {
        return fail_resp(404, "This business is not there");
    };
    let splits = state.db.find_docs_by_tid(&state.db.main_ks, "pay_splits", &tid).await.unwrap_or_default();
    let due_ids: Vec<(String, i64)> = splits
        .into_iter()
        .filter(|(d, _)| gstr(d, "st") == "due")
        .map(|(d, _)| (gstr(&d, "_id"), gi64(&d, "net")))
        .collect();
    let total: i64 = due_ids.iter().map(|(_, n)| n).sum();
    if due_ids.is_empty() || total <= 0 {
        return fail_resp(409, "Nothing due for this business");
    }
    if seen_amt > 0 && seen_amt != total {
        return fail_resp(409, "The due amount changed meanwhile; reload and check again");
    }
    let sid = new_uuid();
    let now = bson_now_ms();
    let (method, to) = payout_to(&co);
    let stl = doc! {
        "_id": &sid,
        "tid": &tid,
        "co_n": gstr(&co, "name"),
        "amt": total,
        "n": due_ids.len() as i64,
        "m": method,
        "to": &to,
        "ref": ref_str.to_ascii_uppercase(),
        "by": &actor.name,
        "at": now,
    };
    let _ = state.db.insert_doc(&state.db.main_ks, "pay_settlements", &sid, &stl).await;
    for (sp_id, _) in due_ids {
        let _ = state
            .db
            .update_doc_with(&state.db.main_ks, "pay_splits", &sp_id, |old| {
                let mut n = old.clone();
                n.insert("st", "settled");
                n.insert("stl", &sid);
                n.insert("stl_at", now);
                Ok(Some((n, ())))
            })
            .await;
    }
    ok_val(StatusCode::OK, "Settlement recorded", settlement_to_json(&stl))
}

/// PUT /api/root/site
pub async fn save_site_flags(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let (actor, _, _) = match root_unlocked(&state, &headers, Some(Method::PUT)).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    let plans_page = body.get("plansPage").and_then(Value::as_bool).unwrap_or(false);
    let d = doc! { "_id": "site", "plans": plans_page, "at": bson_now_ms(), "by": &actor.user_id };
    let _ = state.db.upsert_doc_unchecked(&state.db.main_ks, "meta", "site", &d).await;
    invalidate_site_cache().await;
    let words = if plans_page { "The Plans page is shown" } else { "The Plans page is hidden" };
    ok_val(StatusCode::OK, words, json!({ "plansPage": plans_page }))
}

/// GET /api/root/problems
pub async fn root_problems(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, None).await { return r; }
    let mut rows = state.db.scan_col_docs(&state.db.main_ks, "problems").await.unwrap_or_default();
    rows.sort_by(|a, b| gdt_ms(&b.0, "c_at").cmp(&gdt_ms(&a.0, "c_at")));
    let data: Vec<Value> = rows
        .into_iter()
        .take(200)
        .map(|(d, _)| {
            let msgs: Vec<Value> = d
                .get_array("msgs")
                .map(|a| a.iter().filter_map(Bson::as_document).map(|m| json!({
                    "by": gstr(m, "by"),
                    "from": gstr(m, "from"),
                    "text": gstr(m, "text"),
                    "at": bson_dt_rfc(m, "at"),
                })).collect())
                .unwrap_or_default();
            json!({
                "id": gstr(&d, "_id"),
                "tenantId": gstr(&d, "tid"),
                "company": gstr(&d, "co_n"),
                "userName": gstr(&d, "u_n"),
                "subject": gstr(&d, "subj"),
                "status": gstr(&d, "status"),
                "messages": msgs,
                "createdAt": bson_dt_rfc(&d, "c_at"),
                "updatedAt": bson_dt_rfc(&d, "u_at"),
            })
        })
        .collect();
    ok_val(StatusCode::OK, &format!("{} reports", data.len()), data)
}

/// PATCH /api/root/problems/{id}
pub async fn patch_problem(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(id): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let (actor, _, _) = match root_unlocked(&state, &headers, Some(Method::PATCH)).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    let text = body.get("text").and_then(Value::as_str).unwrap_or("").trim();
    let status = body.get("status").and_then(Value::as_str).unwrap_or("").trim();
    if !text.is_empty() {
        let now = bson_now_ms();
        let res = state
            .db
            .update_doc_with(&state.db.main_ks, "problems", &id, |old| {
                let mut n = old.clone();
                let mut msgs = n.get_array("msgs").cloned().unwrap_or_default();
                msgs.push(Bson::Document(doc! { "by": &actor.name, "from": "root", "text": text, "at": now }));
                n.insert("msgs", msgs);
                n.insert("u_at", now);
                Ok(Some((n, ())))
            })
            .await;
        if let Ok(Some((_, after, _))) = res {
            let tid = gstr(&after, "tid");
            create_notice(&state.db, &tid, "care", "AnnexOne replied to your problem report", "/care", "AnnexOne", &id).await;
        }
        return ok_val(StatusCode::OK, "Reply sent", Value::Null);
    }
    if !status.is_empty() {
        let _ = state
            .db
            .update_doc_with(&state.db.main_ks, "problems", &id, |old| {
                let mut n = old.clone();
                n.insert("status", status);
                n.insert("u_at", bson_now_ms());
                Ok(Some((n, ())))
            })
            .await;
        return ok_val(StatusCode::OK, "Status updated", Value::Null);
    }
    fail_resp(400, "Provide status or text")
}

/// GET /api/root/usage
pub async fn root_usage(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, None).await { return r; }
    let audit = state.db.scan_col_docs(&state.db.main_ks, "audit").await.unwrap_or_default();
    let mut by_co: BTreeMap<String, i64> = BTreeMap::new();
    for (d, _) in &audit {
        *by_co.entry(gstr(d, "tid")).or_insert(0) += 1;
    }
    let companies: Vec<Value> = by_co
        .into_iter()
        .map(|(tid, cnt)| json!({ "tid": tid, "events": cnt }))
        .collect();
    ok_val(StatusCode::OK, "Usage", json!({ "totalEvents": audit.len(), "companies": companies }))
}

/// GET /api/root/logs
pub async fn root_logs(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, None).await { return r; }
    let mut days = Vec::new();
    if let Ok(mut rd) = tokio::fs::read_dir(&state.cfg.log_dir).await {
        while let Ok(Some(e)) = rd.next_entry().await {
            let name = e.file_name().to_string_lossy().into_owned();
            if let Some(day) = name.strip_suffix(".jsonl") {
                if valid_day(day) {
                    let size = e.metadata().await.map(|m| m.len() as i64).unwrap_or(0);
                    days.push(json!({ "day": day, "size": size }));
                }
            }
        }
    }
    days.sort_by(|a, b| b["day"].as_str().cmp(&a["day"].as_str()));
    ok_val(StatusCode::OK, &format!("{} log files", days.len()), days)
}

/// GET /api/root/logs/{day}
pub async fn root_log_file(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(day): AxPath<String>,
) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, None).await { return r; }
    if !valid_day(&day) {
        return fail_resp(400, "Invalid day");
    }
    let path = Path::new(&state.cfg.log_dir).join(format!("{day}.jsonl"));
    let Ok(bytes) = tokio::fs::read(&path).await else {
        return fail_resp(404, "Log file not found");
    };
    let mut resp = (StatusCode::OK, Body::from(bytes)).into_response();
    resp.headers_mut().insert(CONTENT_TYPE, HeaderValue::from_static("application/x-ndjson"));
    if let Ok(cd) = HeaderValue::from_str(&format!("attachment; filename=\"{day}.jsonl\"")) {
        resp.headers_mut().insert(CONTENT_DISPOSITION, cd);
    }
    resp
}

/// GET /api/root/activity
pub async fn root_activity_all(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, None).await { return r; }
    let mut rows = state.db.scan_col_docs(&state.db.main_ks, "audit").await.unwrap_or_default();
    rows.sort_by(|a, b| gdt_ms(&b.0, "at").cmp(&gdt_ms(&a.0, "at")));
    let data: Vec<Value> = rows
        .into_iter()
        .take(200)
        .map(|(d, _)| {
            json!({
                "id": gstr(&d, "_id"),
                "tenantId": gstr(&d, "tid"),
                "actor": gstr(&d, "act_n"),
                "action": gstr(&d, "action"),
                "entity": gstr(&d, "entity"),
                "detail": gstr(&d, "detail"),
                "ip": gstr(&d, "ip"),
                "at": bson_dt_rfc(&d, "at"),
            })
        })
        .collect();
    ok_val(StatusCode::OK, "Activity", data)
}

/// GET /api/root/blocks
pub async fn list_blocks(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, None).await { return r; }
    let mut rows = state.db.scan_col_docs(&state.db.main_ks, "blocked_devices").await.unwrap_or_default();
    rows.sort_by(|a, b| gdt_ms(&b.0, "at").cmp(&gdt_ms(&a.0, "at")));
    let data: Vec<Value> = rows
        .into_iter()
        .take(200)
        .map(|(d, _)| {
            json!({
                "id": gstr(&d, "_id"),
                "ip": gstr(&d, "ip"),
                "why": gstr(&d, "why"),
                "forGood": gbool(&d, "perm"),
                "at": bson_dt_rfc(&d, "at"),
                "until": bson_dt_rfc(&d, "until"),
                "liftedAt": bson_dt_rfc(&d, "lift_at"),
            })
        })
        .collect();
    ok_val(StatusCode::OK, &format!("{} blocks", data.len()), data)
}

/// PATCH /api/root/blocks/{id}
pub async fn keep_block(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(id): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, Some(Method::PATCH)).await { return r; }
    let perm = body.get("forGood").and_then(Value::as_bool).unwrap_or(true);
    let _ = state
        .db
        .update_doc_with(&state.db.main_ks, "blocked_devices", &id, |old| {
            let mut n = old.clone();
            n.insert("perm", perm);
            Ok(Some((n, ())))
        })
        .await;
    ok_val(StatusCode::OK, if perm { "Block kept permanently" } else { "Block updated" }, Value::Null)
}

/// DELETE /api/root/blocks/{id}
pub async fn lift_block(State(state): State<Arc<AppState>>, headers: HeaderMap, AxPath(id): AxPath<String>) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, Some(Method::DELETE)).await { return r; }
    let _ = state
        .db
        .update_doc_with(&state.db.main_ks, "blocked_devices", &id, |old| {
            let mut n = old.clone();
            n.insert("lift_at", bson_now_ms());
            Ok(Some((n, ())))
        })
        .await;
    ok_val(StatusCode::OK, "Block lifted", Value::Null)
}

/// POST /api/root/downloads
pub async fn upload_download(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    mut mp: Multipart,
) -> Response {
    let (actor, _, _) = match root_unlocked(&state, &headers, Some(Method::POST)).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    let mut version_in = String::new();
    let mut orig_name = String::new();
    let mut data: Option<Vec<u8>> = None;
    while let Ok(Some(field)) = mp.next_field().await {
        match field.name() {
            Some("version") => {
                if let Ok(t) = field.text().await {
                    version_in = t.trim().trim_start_matches(['v', 'V']).to_string();
                }
            }
            Some("file") => {
                orig_name = field.file_name().unwrap_or("").to_string();
                if let Ok(b) = field.bytes().await {
                    if !b.is_empty() { data = Some(b.to_vec()); }
                }
            }
            _ => {}
        }
    }
    let Some(bytes) = data else {
        return fail_resp(400, "Choose an AnnexOne Desktop installer file (.msi or .exe)");
    };
    let ext = Path::new(&orig_name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| format!(".{}", s.to_ascii_lowercase()))
        .unwrap_or_default();
    if ext != ".msi" && ext != ".exe" {
        return fail_resp(400, "The installer must be a .msi or .exe file");
    }
    let version = if !version_in.is_empty() {
        extract_semver(&version_in).map(|(v, _, _)| v)
    } else {
        extract_semver(&orig_name).map(|(v, _, _)| v)
    };
    let Some(ver) = version else {
        return fail_resp(400, "Enter the version (e.g. 1.4.0) or include it in the installer filename");
    };
    let name = format!("AnnexOne-Desktop-{ver}-x64{ext}");
    let target = Path::new(&state.cfg.download_dir).join(&name);
    if let Some(p) = target.parent() {
        let _ = tokio::fs::create_dir_all(p).await;
    }
    if tokio::fs::write(&target, &bytes).await.is_err() {
        return fail_resp(500, "The installer could not be written");
    }
    let sum = hex::encode(Sha256::digest(&bytes));
    invalidate_sum_cache(&target);
    spawn_audit(&state.db, &actor, &format!("uploaded printing installer {name}"), "system", "downloads", &name, "POST", "/api/root/downloads", None::<&Value>, None::<&Value>);
    ok_val(
        StatusCode::OK,
        &format!("AnnexOne Desktop {ver} uploaded successfully"),
        json!({
            "file": name,
            "app": "AnnexOne Desktop",
            "version": ver,
            "kind": ext.trim_start_matches('.'),
            "size": bytes.len() as i64,
            "sha256": sum,
            "url": format!("/api/public/downloads/{name}"),
        }),
    )
}

/// DELETE /api/root/downloads/{file}
pub async fn delete_download(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(name): AxPath<String>,
) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, Some(Method::DELETE)).await { return r; }
    if !valid_installer_name(&name) {
        return fail_resp(400, "Invalid installer filename");
    }
    let path = Path::new(&state.cfg.download_dir).join(&name);
    if tokio::fs::remove_file(&path).await.is_err() {
        return fail_resp(404, "Installer not found");
    }
    invalidate_sum_cache(&path);
    ok_val(StatusCode::OK, "Installer removed", json!({ "file": name }))
}

/// GET /api/root/companies/{tid}/data
pub async fn root_company_data(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(tid): AxPath<String>,
) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, None).await { return r; }
    let Some((co, _)) = state.db.get_doc(&state.db.main_ks, "companies", &tid).await.ok().flatten() else {
        return fail_resp(404, "No such company");
    };
    let mut counts = serde_json::Map::new();
    for &k in RECORD_KINDS {
        let n = state.db.find_docs_by_tid(&state.db.main_ks, k, &tid).await.unwrap_or_default()
            .into_iter().filter(|(d, _)| !gbool(d, "is_delete")).count();
        counts.insert(k.to_string(), json!(n));
    }
    let aud = state.db.find_docs_by_tid(&state.db.main_ks, "audit", &tid).await.unwrap_or_default().len();
    counts.insert("activity".into(), json!(aud));
    ok_val(StatusCode::OK, &gstr(&co, "name"), json!({ "company": company_doc_to_json(&co), "counts": counts }))
}

#[derive(Deserialize)]
pub struct RootPageQuery {
    pub q: Option<String>,
    pub page: Option<i64>,
    pub limit: Option<i64>,
}

/// GET /api/root/companies/{tid}/data/{kind}
pub async fn root_company_records(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath((tid, kind)): AxPath<(String, String)>,
    Query(q): Query<RootPageQuery>,
) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, None).await { return r; }
    let page = q.page.unwrap_or(1).clamp(1, 1000);
    let limit = q.limit.unwrap_or(crate::records_ext::DEFAULT_LIST_LIMIT).clamp(1, crate::records_ext::MAX_LIST_LIMIT);
    let skip = ((page - 1) * limit) as usize;
    let term = q.q.unwrap_or_default().trim().to_lowercase();

    if kind == "activity" {
        let mut rows = state.db.find_docs_by_tid(&state.db.main_ks, "audit", &tid).await.unwrap_or_default();
        rows.sort_by(|a, b| gdt_ms(&b.0, "at").cmp(&gdt_ms(&a.0, "at")));
        let data: Vec<Value> = rows
            .into_iter()
            .map(|(d, _)| json!({
                "id": gstr(&d, "_id"),
                "actor": gstr(&d, "act_n"),
                "action": gstr(&d, "action"),
                "entity": gstr(&d, "entity"),
                "detail": gstr(&d, "detail"),
                "at": bson_dt_rfc(&d, "at"),
            }))
            .filter(|v| term.is_empty() || v.to_string().to_lowercase().contains(&term))
            .collect();
        let total = data.len();
        let page_rows: Vec<Value> = data.into_iter().skip(skip).take(limit as usize).collect();
        return (StatusCode::OK, Json(json!({ "message": format!("{total} activity"), "data": page_rows, "total": total, "page": page, "limit": limit }))).into_response();
    }
    if !RECORD_KINDS.contains(&kind.as_str()) {
        return fail_resp(404, "Unknown module");
    }
    let mut rows: Vec<Document> = state
        .db
        .find_docs_by_tid(&state.db.main_ks, &kind, &tid)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|(d, _)| d)
        .filter(|d| !gbool(d, "is_delete"))
        .collect();
    rows.sort_by(|a, b| gdt_ms(b, "c_at").cmp(&gdt_ms(a, "c_at")));
    let names = load_name_maps(&state, &tid, &rows).await;
    let mapped: Vec<Value> = rows
        .iter()
        .map(|d| record_to_json(&kind, d, &names))
        .filter(|v| term.is_empty() || v.to_string().to_lowercase().contains(&term))
        .collect();
    let total = mapped.len();
    let page_rows: Vec<Value> = mapped.into_iter().skip(skip).take(limit as usize).collect();
    (StatusCode::OK, Json(json!({ "message": format!("{total} {kind}"), "data": page_rows, "total": total, "page": page, "limit": limit }))).into_response()
}

/// PUT /api/root/companies/{tid}/verified
pub async fn set_verified(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(tid): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, Some(Method::PUT)).await { return r; }
    let ver = body.get("verified").and_then(Value::as_bool).unwrap_or(false);
    let _ = state
        .db
        .update_doc_with(&state.db.main_ks, "companies", &tid, |old| {
            let mut n = old.clone();
            if ver { n.insert("ver", true); } else { n.remove("ver"); }
            Ok(Some((n, ())))
        })
        .await;
    state.auth.hot_companies.remove(&tid);
    ok_val(StatusCode::OK, if ver { "Badge granted" } else { "Badge removed" }, json!({ "verified": ver }))
}

/// GET /api/root/mcx
pub async fn root_mcx(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, None).await { return r; }
    let mut out = serde_json::Map::new();
    for sym in ["GOLD", "SILVER"] {
        let (all, def, _) = active_expiries_for(&state, sym).await;
        out.insert(sym.to_string(), json!({ "expiries": all, "default": def }));
    }
    ok_val(StatusCode::OK, "MCX expiries", Value::Object(out))
}

/// POST /api/root/mcx/refresh
pub async fn root_mcx_refresh(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let (actor, _, _) = match root_unlocked(&state, &headers, Some(Method::POST)).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    if let Err(r) = enforce_rate_limit_named(&actor, "mcx-refresh", 6, 600, &state.redis).await { return r; }
    let mut out = serde_json::Map::new();
    for sym in ["GOLD", "SILVER"] {
        let found = refresh_mcx_expiries(&state, sym).await.unwrap_or_default();
        out.insert(sym.to_string(), json!(found));
    }
    ok_val(StatusCode::OK, "MCX expiries refreshed", Value::Object(out))
}

/// POST /api/root/mcx/expiries
pub async fn root_mcx_add(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, Some(Method::POST)).await { return r; }
    let sym = body.get("commodity").and_then(Value::as_str).unwrap_or("").to_ascii_uppercase();
    let date = body.get("date").or_else(|| body.get("expiryDate")).and_then(Value::as_str).unwrap_or("").trim();
    if (sym != "GOLD" && sym != "SILVER") || !valid_day(date) {
        return fail_resp(400, "Select GOLD or SILVER and a valid YYYY-MM-DD expiry date");
    }
    let existing = state.db.get_doc(&state.db.main_ks, "mcx_expiries", &sym).await.ok().flatten().map(|(d, _)| d);
    let mut d = existing.unwrap_or_else(|| doc! { "_id": &sym });
    let mut add = d.get_array("add").cloned().unwrap_or_default();
    if !add.iter().any(|x| x.as_str() == Some(date)) { add.push(Bson::String(date.to_string())); }
    d.insert("add", add);
    let del: Vec<Bson> = d.get_array("del").cloned().unwrap_or_default().into_iter().filter(|x| x.as_str() != Some(date)).collect();
    d.insert("del", del);
    let _ = state.db.upsert_doc_unchecked(&state.db.main_ks, "mcx_expiries", &sym, &d).await;
    ok_val(StatusCode::OK, "Expiry added", Value::Null)
}

/// DELETE /api/root/mcx/expiries/{commodity}/{date}
pub async fn root_mcx_remove(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath((commodity, date)): AxPath<(String, String)>,
) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, Some(Method::DELETE)).await { return r; }
    let sym = commodity.to_ascii_uppercase();
    if (sym != "GOLD" && sym != "SILVER") || !valid_day(&date) {
        return fail_resp(400, "Invalid commodity or date");
    }
    let existing = state.db.get_doc(&state.db.main_ks, "mcx_expiries", &sym).await.ok().flatten().map(|(d, _)| d);
    let mut d = existing.unwrap_or_else(|| doc! { "_id": &sym });
    let mut del = d.get_array("del").cloned().unwrap_or_default();
    if !del.iter().any(|x| x.as_str() == Some(date.as_str())) { del.push(Bson::String(date.clone())); }
    d.insert("del", del);
    let add: Vec<Bson> = d.get_array("add").cloned().unwrap_or_default().into_iter().filter(|x| x.as_str() != Some(date.as_str())).collect();
    d.insert("add", add);
    let _ = state.db.upsert_doc_unchecked(&state.db.main_ks, "mcx_expiries", &sym, &d).await;
    ok_val(StatusCode::OK, "Expiry removed", Value::Null)
}

/// PUT /api/root/mcx/default
pub async fn root_mcx_default(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, Some(Method::PUT)).await { return r; }
    let sym = body.get("commodity").and_then(Value::as_str).unwrap_or("").to_ascii_uppercase();
    let date = body.get("expiryDate").or_else(|| body.get("date")).and_then(Value::as_str).unwrap_or("").trim();
    if sym != "GOLD" && sym != "SILVER" {
        return fail_resp(400, "Select GOLD or SILVER");
    }
    let existing = state.db.get_doc(&state.db.main_ks, "mcx_expiries", &sym).await.ok().flatten().map(|(d, _)| d);
    let mut d = existing.unwrap_or_else(|| doc! { "_id": &sym });
    set_s(&mut d, "def", date);
    let _ = state.db.upsert_doc_unchecked(&state.db.main_ks, "mcx_expiries", &sym, &d).await;
    ok_val(StatusCode::OK, "Default contract updated", Value::Null)
}
