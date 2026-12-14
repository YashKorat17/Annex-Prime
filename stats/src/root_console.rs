use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Multipart, Path as AxPath, Query, State};
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_TYPE};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use bson::{doc, Bson, DateTime as BsonDateTime, Document};
use chrono::{DateTime, NaiveDate, Utc};
use futures::future::join_all;
use rustc_hash::{FxHashMap, FxHashSet};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use tokio_util::io::ReaderStream;

use crate::auth::{
    authenticate_actor_ex, enforce_csrf, enforce_rate_limit_named, fail_resp, forget_user_cache,
    session_key, user_sessions_key, AuthedActor,
};
use crate::auth_api::{
    bcrypt_verify_async, clear_hot_blocks, root_unlock_key, strike, valid_bank_account, valid_ifsc,
    valid_upi, CLIENT_STRIKES, DEVICE_STRIKES,
};
use crate::care::problem_to_json;
use crate::docdb::{encode_datetime_key, encode_str_key, invert_bytes, successor};
use crate::handlers::AppState;
use crate::mcx_api::{active_expiry_items, invalidate_mcx_live_cache, refresh_mcx_expiries};
use crate::ops::{bson_now_ms, create_notice, ist_offset, new_uuid, ok_val, spawn_audit, valid_day};
use crate::payments::{
    activate_plan_order, bank_doc_to_json, gateway_is_set, invalidate_gateway_cache, load_gateway,
    open_secret, payout_to, plan_order_to_json, refresh_plan_order, seal_secret,
    settlement_to_json, split_to_json, valid_ref_word, MAX_FEE_BPS,
};
use crate::records_ext::{bson_dt_rfc, gbool, gdt_ms, gi64, gstr, load_name_maps, record_to_json, set_s};
use crate::search::RECORD_KINDS;
use crate::settings::{company_doc_to_json, on_master, sessions_of};
use crate::site::{
    extract_semver, features_json, invalidate_downloads_cache, invalidate_plans_cache,
    invalidate_site_cache, invalidate_sum_cache, known_feature, valid_installer_name,
};

const ROOT_UNLOCK_IDLE_SECS: u64 = 15 * 60;
const ROOT_UNLOCK_MAX_SECS: i64 = 2 * 3600;
const MAX_INSTALLER_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_FIRMS: i64 = 5;

fn unlock_key(state: &AppState, headers: &HeaderMap) -> String {
    let tok = crate::auth::extract_token(headers).map(|(t, _)| t).unwrap_or("");
    let sk = session_key(tok);
    root_unlock_key(&state.cfg, &sk)
}

pub(crate) fn firm_ids_of(u: &Document) -> Vec<String> {
    let mut out = Vec::new();
    let tid = gstr(u, "tid");
    if !tid.is_empty() {
        out.push(tid);
    }
    if let Ok(arr) = u.get_array("firms") {
        for f in arr.iter().filter_map(Bson::as_str) {
            if !f.is_empty() && !out.iter().any(|x| x == f) {
                out.push(f.to_string());
            }
        }
    }
    out
}

pub(crate) async fn invalidate_access_for_firms(state: &AppState, fids: &[String]) {
    let mut redis_keys = Vec::with_capacity(fids.len());
    for fid in fids {
        state.auth.hot_access.remove(fid);
        redis_keys.push(format!("annexprime:{}:access:{fid}", state.redis.database()));
        state.redis.publish_changed(fid, "access", "", false);
    }
    if !redis_keys.is_empty() {
        state.redis.del_many(&redis_keys).await;
    }
}

pub(crate) async fn invalidate_all_access(state: &AppState) {
    *state.auth.default_plan.lock().await = None;
    state.auth.hot_access.clear();
    if let Some(mut conn) = state.redis.conn() {
        let pattern = format!("annexprime:{}:access:*", state.redis.database());
        let mut cursor: u64 = 0;
        let mut keys = Vec::new();
        loop {
            let res: redis::RedisResult<(u64, Vec<String>)> = redis::cmd("SCAN")
                .arg(cursor)
                .arg("MATCH")
                .arg(&pattern)
                .arg("COUNT")
                .arg(1000)
                .query_async(&mut conn)
                .await;
            let Ok((next, batch)) = res else { break };
            keys.extend(batch);
            cursor = next;
            if cursor == 0 || keys.len() >= 10_000 {
                break;
            }
        }
        if !keys.is_empty() {
            state.redis.del_many(&keys).await;
        }
    }
    invalidate_plans_cache().await;
}

pub(crate) async fn root_only(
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

async fn root_until_ts(state: &AppState, headers: &HeaderMap) -> Option<DateTime<Utc>> {
    let uk = unlock_key(state, headers);
    let raw = state.redis.get_bytes(&uk).await.ok().flatten()?;
    let at: i64 = String::from_utf8_lossy(&raw).trim().parse().ok()?;
    let ttl = state.redis.ttl_secs(&uk).await.ok()?;
    if ttl <= 0 {
        return None;
    }
    let now = Utc::now().timestamp();
    let hard = at + ROOT_UNLOCK_MAX_SECS;
    if now >= hard {
        return None;
    }
    let until_ts = (now + ttl).min(hard);
    DateTime::from_timestamp(until_ts, 0)
}

async fn root_unlocked(
    state: &AppState,
    headers: &HeaderMap,
    csrf: Option<Method>,
) -> Result<(AuthedActor, Document, String), Response> {
    let res = root_only(state, headers, csrf).await?;
    let uk = unlock_key(state, headers);
    let Some(until) = root_until_ts(state, headers).await else {
        return Err(fail_resp(428, "Confirm your password to open the root console"));
    };
    let _ = until;
    if let Some(raw) = state.redis.get_bytes(&uk).await.ok().flatten() {
        let _ = state.redis.set_bytes_ex(&uk, &raw, ROOT_UNLOCK_IDLE_SECS).await;
    }
    Ok(res)
}

/// GET /api/root/unlock
pub async fn root_lock_state(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = root_only(&state, &headers, None).await { return r; }
    if let Some(until) = root_until_ts(&state, &headers).await {
        return ok_val(StatusCode::OK, "Open", json!({ "unlocked": true, "until": until.to_rfc3339() }));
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
    if !bcrypt_verify_async(pw.to_string(), hash).await {
        strike(&state, &headers, 25, "a wrong password for the root console").await;
        spawn_audit(&state.db, &actor, "root console refused", "users", &actor.user_id, "A wrong password for the root console", "POST", "/api/root/unlock", None::<&Value>, None::<&Value>);
        return fail_resp(422, "Your password is not right");
    }
    let now = Utc::now().timestamp();
    let uk = unlock_key(&state, &headers);
    if state.redis.set_str_ex(&uk, &now.to_string(), ROOT_UNLOCK_IDLE_SECS).await.is_err() {
        return fail_resp(503, "Could not open the root console; try again");
    }
    spawn_audit(&state.db, &actor, "opened root console", "users", &actor.user_id, &format!("{} opened the root console", actor.name), "POST", "/api/root/unlock", None::<&Value>, None::<&Value>);
    let until = DateTime::from_timestamp(now + ROOT_UNLOCK_IDLE_SECS as i64, 0);
    ok_val(StatusCode::OK, "Root console open", json!({ "unlocked": true, "until": until.map(|d| d.to_rfc3339()) }))
}

/// DELETE /api/root/unlock
pub async fn lock_root(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = root_only(&state, &headers, Some(Method::DELETE)).await { return r; }
    state.redis.del(&unlock_key(&state, &headers)).await;
    ok_val(StatusCode::OK, "Root console locked", json!({ "unlocked": false }))
}

fn plan_m_usr(d: &Document) -> i64 {
    if d.contains_key("m_usr") { gi64(d, "m_usr") } else { gi64(d, "m_u") }
}

fn plan_m_firm(d: &Document) -> i64 {
    if d.contains_key("m_firm") { gi64(d, "m_firm") } else { gi64(d, "m_f") }
}

fn owner_susp_reason(u: &Document) -> String {
    if let Ok(sd) = u.get_document("susp") {
        let w = gstr(sd, "why");
        if w.is_empty() { "Suspended by AnnexOne".into() } else { w }
    } else {
        gstr(u, "susp")
    }
}

fn sub_to_json(s: &Document) -> Value {
    let mut o = json!({
        "accountId": gstr(s, "_id"),
        "planId": gstr(s, "plan"),
        "full": gbool(s, "full"),
        "free": gbool(s, "free"),
        "startsAt": bson_dt_rfc(s, "from").or_else(|| bson_dt_rfc(s, "at")).unwrap_or_default(),
        "note": gstr(s, "note"),
        "by": gstr(s, "by"),
        "updatedAt": bson_dt_rfc(s, "at").unwrap_or_default(),
    });
    if let Some(ends) = bson_dt_rfc(s, "to") {
        o.as_object_mut().unwrap().insert("endsAt".into(), json!(ends));
    }
    o
}

fn compute_account_access(
    u: &Document,
    sub: Option<&Document>,
    plan_map: &FxHashMap<String, Document>,
    dflt_plan: Option<&Document>,
    now_ms: i64,
) -> Value {
    let susp = owner_susp_reason(u);
    if gbool(u, "root") {
        return json!({
            "plan": "Root",
            "full": true,
            "features": [],
            "source": "root",
            "suspended": susp,
        });
    }
    let mut ended_rfc: Option<String> = None;
    if let Some(s) = sub {
        let to_ms = gdt_ms(s, "to");
        let expired = to_ms > 0 && to_ms <= now_ms;
        if !expired {
            let full = gbool(s, "full");
            let free = gbool(s, "free");
            let ends_rfc = bson_dt_rfc(s, "to");
            if full {
                let mut o = json!({
                    "plan": "Full access",
                    "full": true,
                    "features": [],
                    "free": free,
                    "source": "subscription",
                    "suspended": susp,
                });
                if let Some(er) = ends_rfc {
                    o.as_object_mut().unwrap().insert("endsAt".into(), json!(er));
                }
                return o;
            }
            let pid = gstr(s, "plan");
            if let Some(p) = plan_map.get(&pid) {
                let feats: Vec<String> = p.get_array("feat").ok()
                    .map(|a| a.iter().filter_map(Bson::as_str).map(String::from).collect())
                    .unwrap_or_default();
                let mut o = json!({
                    "plan": gstr(p, "name"),
                    "planId": pid,
                    "full": false,
                    "features": feats,
                    "maxUsers": plan_m_usr(p),
                    "maxCompanies": plan_m_firm(p),
                    "storageMb": gi64(p, "st_mb"),
                    "free": free,
                    "source": "subscription",
                    "suspended": susp,
                });
                if let Some(er) = ends_rfc {
                    o.as_object_mut().unwrap().insert("endsAt".into(), json!(er));
                }
                return o;
            }
        } else {
            ended_rfc = bson_dt_rfc(s, "to");
        }
    }
    if let Some(dp) = dflt_plan {
        let feats: Vec<String> = dp.get_array("feat").ok()
            .map(|a| a.iter().filter_map(Bson::as_str).map(String::from).collect())
            .unwrap_or_default();
        let mut o = json!({
            "plan": gstr(dp, "name"),
            "planId": gstr(dp, "_id"),
            "full": false,
            "features": feats,
            "maxUsers": plan_m_usr(dp),
            "maxCompanies": plan_m_firm(dp),
            "storageMb": gi64(dp, "st_mb"),
            "source": "default",
            "suspended": susp,
        });
        if let Some(er) = ended_rfc {
            o.as_object_mut().unwrap().insert("ended".into(), json!(er));
        }
        return o;
    }
    let mut o = json!({
        "plan": "Every feature",
        "full": true,
        "features": [],
        "source": "open",
        "suspended": susp,
    });
    if let Some(er) = ended_rfc {
        o.as_object_mut().unwrap().insert("ended".into(), json!(er));
    }
    o
}

async fn load_accounts_list(state: &AppState) -> anyhow::Result<Vec<(String, Option<Document>, Value, Value)>> {
    let (u_res, c_res, s_res, p_res) = tokio::join!(
        state.db.scan_col_docs(&state.db.main_ks, "users"),
        state.db.scan_col_docs(&state.db.main_ks, "companies"),
        state.db.scan_col_docs(&state.db.main_ks, "subscriptions"),
        state.db.scan_col_docs(&state.db.main_ks, "plans"),
    );
    let users = u_res?;
    let companies = c_res?;
    let subs = s_res?;
    let plans = p_res?;

    let co_map: FxHashMap<String, Document> = companies.into_iter().map(|(d, _)| (gstr(&d, "_id"), d)).collect();
    let sub_map: FxHashMap<String, Document> = subs.into_iter().map(|(d, _)| (gstr(&d, "_id"), d)).collect();
    let plan_map: FxHashMap<String, Document> = plans.into_iter().map(|(d, _)| (gstr(&d, "_id"), d)).collect();
    let dflt_plan = plan_map.values().find(|p| gbool(p, "dflt"));
    let mut team_by_tid: FxHashMap<String, Vec<&Document>> = FxHashMap::default();
    for (m, _) in &users {
        if gstr(m, "role") != "owner" {
            team_by_tid.entry(gstr(m, "tid")).or_default().push(m);
        }
    }

    let now_ms = Utc::now().timestamp_millis();
    let mut owners: Vec<(&Document, i64)> = users
        .iter()
        .filter(|(u, _)| gstr(u, "role") == "owner")
        .map(|(u, _)| (u, gdt_ms(u, "c_at")))
        .collect();
    owners.sort_by(|a, b| b.1.cmp(&a.1));

    let mut out = Vec::with_capacity(owners.len());
    for (u, _) in owners {
        let uid = gstr(u, "_id");
        let main_tid = gstr(u, "tid");
        let fids = firm_ids_of(u);
        let sub = sub_map.get(&uid);
        let access = compute_account_access(u, sub, &plan_map, dflt_plan, now_ms);
        let is_root = gbool(u, "root");

        let mut root_cos = Vec::new();
        let mut team_rows = Vec::new();
        let mut search_parts = vec![gstr(u, "name"), gstr(u, "email"), gstr(u, "uname")];
        for fid in &fids {
            if let Some(c) = co_map.get(fid) {
                let verified = gbool(c, "verified") || gbool(c, "ver") || is_root;
                search_parts.push(gstr(c, "name"));
                search_parts.push(gstr(c, "slug"));
                search_parts.push(gstr(c, "gstin"));
                search_parts.push(gstr(c, "city"));
                root_cos.push(json!({
                    "id": fid,
                    "name": gstr(c, "name"),
                    "slug": gstr(c, "slug"),
                    "gstin": gstr(c, "gstin"),
                    "city": gstr(c, "city"),
                    "state": gstr(c, "state"),
                    "main": *fid == main_tid,
                    "createdAt": bson_dt_rfc(c, "c_at").unwrap_or_default(),
                    "verified": verified,
                }));
                if let Some(members) = team_by_tid.get(fid) {
                    for m in members {
                        search_parts.push(gstr(m, "name"));
                        search_parts.push(gstr(m, "email"));
                        search_parts.push(gstr(m, "uname"));
                        team_rows.push(json!({
                            "id": gstr(m, "_id"),
                            "aiFull": gbool(m, "ai_full") || gbool(m, "ai_all"),
                            "liveRate": gbool(m, "live_rate") || gbool(m, "lr_on"),
                            "name": gstr(m, "name"),
                            "email": gstr(m, "email"),
                            "username": gstr(m, "uname"),
                            "role": gstr(m, "role"),
                            "active": gbool(m, "active"),
                            "company": gstr(c, "name"),
                            "createdAt": bson_dt_rfc(m, "c_at").unwrap_or_default(),
                        }));
                    }
                }
            }
        }
        let st_mb = if u.contains_key("st_mb") { gi64(u, "st_mb") } else { gi64(u, "st_lim") };
        let mut acct = json!({
            "id": uid,
            "name": gstr(u, "name"),
            "email": gstr(u, "email"),
            "username": gstr(u, "uname"),
            "active": gbool(u, "active"),
            "createdAt": bson_dt_rfc(u, "c_at").unwrap_or_default(),
            "companies": root_cos,
            "team": team_rows,
            "access": access,
        });
        let ao = acct.as_object_mut().unwrap();
        if is_root { ao.insert("root".into(), json!(true)); }
        if gbool(u, "ai_full") || gbool(u, "ai_all") { ao.insert("aiFull".into(), json!(true)); }
        if gbool(u, "live_rate") || gbool(u, "lr_on") { ao.insert("liveRate".into(), json!(true)); }
        if st_mb != 0 { ao.insert("storageMb".into(), json!(st_mb)); }
        if let Some(del_at) = bson_dt_rfc(u, "del_at") { ao.insert("deleteAt".into(), json!(del_at)); }
        if let Some(s) = sub { ao.insert("subscription".into(), sub_to_json(s)); }
        let hay = search_parts.join(" ").to_ascii_lowercase();
        out.push((hay, sub.cloned(), access, acct));
    }
    Ok(out)
}

/// GET /api/root/overview
pub async fn root_overview(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, None).await { return r; }
    let now_ms = Utc::now().timestamp_millis();
    let (u_r, c_r, p_r, s_r, pr_r, b_r) = tokio::join!(
        state.db.scan_col_docs(&state.db.main_ks, "users"),
        state.db.scan_col_docs(&state.db.main_ks, "companies"),
        state.db.scan_col_docs(&state.db.main_ks, "plans"),
        state.db.scan_col_docs(&state.db.main_ks, "subscriptions"),
        state.db.scan_col_docs(&state.db.main_ks, "problems"),
        state.db.scan_col_docs(&state.db.main_ks, "blocked_devices"),
    );
    let users = u_r.unwrap_or_default();
    let companies = c_r.unwrap_or_default();
    let plans = p_r.unwrap_or_default();
    let subs = s_r.unwrap_or_default();
    let problems = pr_r.unwrap_or_default();
    let blocks_docs = b_r.unwrap_or_default();

    let mut accounts = 0i64;
    let mut active_users = 0i64;
    let mut suspended = 0i64;
    for (u, _) in &users {
        if gstr(u, "role") == "owner" { accounts += 1; }
        if gbool(u, "active") { active_users += 1; }
        if u.contains_key("susp") && !owner_susp_reason(u).is_empty() {
            suspended += 1;
        }
    }
    let mut live_subs = 0i64;
    let mut free_subs = 0i64;
    let mut ended_subs = 0i64;
    for (s, _) in &subs {
        let to_ms = gdt_ms(s, "to");
        if to_ms == 0 || to_ms > now_ms {
            live_subs += 1;
            if gbool(s, "free") { free_subs += 1; }
        } else {
            ended_subs += 1;
        }
    }
    let open_problems = problems.iter().filter(|(p, _)| gstr(p, "status") != "resolved").count() as i64;
    let live_blocks = blocks_docs.iter().filter(|(b, _)| {
        let lifted = gdt_ms(b, "lift_at") > 0;
        let until_ms = gdt_ms(b, "until");
        !lifted && (until_ms == 0 || until_ms > now_ms)
    }).count() as i64;
    let default_plan = plans.iter().find(|(p, _)| gbool(p, "dflt")).map(|(p, _)| gstr(p, "name")).unwrap_or_default();

    ok_val(
        StatusCode::OK,
        "AnnexOne",
        json!({
            "accounts": accounts,
            "users": users.len(),
            "activeUsers": active_users,
            "companies": companies.len(),
            "plans": plans.len(),
            "subscriptions": live_subs,
            "free": free_subs,
            "ended": ended_subs,
            "suspended": suspended,
            "problems": open_problems,
            "blocks": live_blocks,
            "defaultPlan": default_plan,
        }),
    )
}

#[derive(Deserialize)]
pub struct AccountsQuery {
    pub q: Option<String>,
    pub filter: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

/// GET /api/root/accounts
pub async fn root_accounts(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<AccountsQuery>,
) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, None).await { return r; }
    let limit = q.limit.unwrap_or(50);
    if !(1..=500).contains(&limit) {
        return fail_resp(400, "Limit must be 1–500");
    }
    let offset = q.offset.unwrap_or(0);
    if offset < 0 {
        return fail_resp(400, "Offset must be 0 or more");
    }
    let filter = q.filter.as_deref().unwrap_or("");
    if !matches!(filter, "" | "subscribed" | "free" | "ended" | "none" | "default" | "suspended") {
        return fail_resp(400, "Filter is subscribed, free, ended, none, default or suspended");
    }
    let rows = match load_accounts_list(&state).await {
        Ok(r) => r,
        Err(e) => {
            tracing::error!("load_accounts_list: {e:#}");
            return fail_resp(500, "Could not load accounts");
        }
    };
    let term = q.q.map(|s| s.trim().to_ascii_lowercase()).unwrap_or_default();
    let now_ms = Utc::now().timestamp_millis();
    let filtered: Vec<Value> = rows
        .into_iter()
        .filter(|(hay, sub, access, acct)| {
            if !term.is_empty() && !hay.contains(&term) {
                return false;
            }
            let src = access.get("source").and_then(Value::as_str).unwrap_or("");
            let live = sub.is_some() && src == "subscription";
            let is_free = sub.as_ref().is_some_and(|s| gbool(s, "free"));
            let is_ended = sub.as_ref().is_some_and(|s| {
                let to = gdt_ms(s, "to");
                to > 0 && to <= now_ms
            });
            let is_root = acct.get("root").and_then(Value::as_bool).unwrap_or(false);
            let is_susp = !access.get("suspended").and_then(Value::as_str).unwrap_or("").is_empty();
            match filter {
                "subscribed" => live,
                "free" => live && is_free,
                "ended" => is_ended,
                "none" => sub.is_none() && !is_root,
                "default" => src == "default" || src == "open",
                "suspended" => is_susp,
                _ => true,
            }
        })
        .map(|(_, _, _, acct)| acct)
        .collect();
    let total = filtered.len();
    let start = (offset as usize).min(total);
    let end = (start + limit as usize).min(total);
    let page_rows = filtered[start..end].to_vec();
    (
        StatusCode::OK,
        Json(json!({
            "message": format!("{total} accounts"),
            "data": page_rows,
            "total": total,
        })),
    )
        .into_response()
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
        return fail_resp(404, "No such account");
    };
    if gstr(&u, "role") != "owner" {
        return fail_resp(404, "No such account");
    }
    if gbool(&u, "root") {
        return fail_resp(409, "The root account has every feature, and cannot be suspended");
    }
    let plan_id = body.get("planId").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let full = body.get("full").and_then(Value::as_bool).unwrap_or(false);
    let free = body.get("free").and_then(Value::as_bool).unwrap_or(false);
    let note: String = body.get("note").and_then(Value::as_str).unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ").chars().take(300).collect();

    let mut plan_name = "Full access".to_string();
    if !full {
        let Some((p, _)) = state.db.get_doc(&state.db.main_ks, "plans", &plan_id).await.ok().flatten() else {
            return fail_resp(400, "Choose a plan, or full access");
        };
        if !gbool(&p, "on") {
            return fail_resp(409, &format!("{} is turned off; turn it on in Plans to give it", gstr(&p, "name")));
        }
        plan_name = gstr(&p, "name");
    }

    let now_dt = Utc::now();
    let now_ms = now_dt.timestamp_millis();
    let ends_str = body.get("endsAt").and_then(Value::as_str).unwrap_or("").trim();
    let ends_bson = if ends_str.is_empty() {
        None
    } else {
        let Ok(d) = NaiveDate::parse_from_str(ends_str, "%Y-%m-%d") else {
            return fail_resp(400, "The last day is a date from today, up to 30 years ahead, or blank for no end");
        };
        let end_naive = (d + chrono::Duration::days(1)).and_hms_opt(0, 0, 0).unwrap();
        let end_utc = end_naive.and_utc() - chrono::Duration::seconds(19800);
        let max_utc = now_dt + chrono::Duration::days(30 * 365 + 10);
        if end_utc <= now_dt || end_utc > max_utc {
            return fail_resp(400, "The last day is a date from today, up to 30 years ahead, or blank for no end");
        }
        Some(BsonDateTime::from_millis(end_utc.timestamp_millis()))
    };

    let now_bson = BsonDateTime::from_millis(now_ms);
    let mut sub = doc! {
        "_id": &id,
        "full": full,
        "free": free,
        "from": now_bson,
        "by": &actor.name,
        "at": now_bson,
    };
    if !full { sub.insert("plan", &plan_id); }
    if !note.is_empty() { sub.insert("note", &note); }
    if let Some(to) = ends_bson { sub.insert("to", to); }

    let write_res = match state.db.get_doc(&state.db.main_ks, "subscriptions", &id).await {
        Ok(Some(_)) => state.db.update_doc_with(&state.db.main_ks, "subscriptions", &id, |_| Ok(Some((sub.clone(), ())))).await.map(|_| ()),
        Ok(None) => state.db.insert_doc(&state.db.main_ks, "subscriptions", &id, &sub).await,
        Err(e) => Err(e),
    };
    if let Err(e) = write_res {
        tracing::error!("give_subscription {id}: {e:#}");
        return fail_resp(500, "Could not update subscription");
    }

    let fids = firm_ids_of(&u);
    invalidate_access_for_firms(&state, &fids).await;
    let tid = gstr(&u, "tid");
    spawn_audit(&state.db, &actor, "updated subscription", "subscriptions", &id, &format!("{} · {plan_name}", gstr(&u, "name")), "PUT", &format!("/api/root/accounts/{id}/subscription"), None::<&Value>, Some(&sub_to_json(&sub)));
    if !tid.is_empty() {
        create_notice(&state.db, &tid, "account", &format!("Your AnnexOne plan is now {plan_name}"), "/settings", "AnnexOne", &id).await;
    }
    ok_val(StatusCode::OK, &format!("{} given {plan_name}", gstr(&u, "name")), sub_to_json(&sub))
}

/// DELETE /api/root/accounts/{id}/subscription
pub async fn end_subscription(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(id): AxPath<String>,
) -> Response {
    let (actor, _, _) = match root_unlocked(&state, &headers, Some(Method::DELETE)).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    if let Err(e) = state.db.delete_doc(&state.db.main_ks, "subscriptions", &id).await {
        tracing::error!("end_subscription {id}: {e:#}");
        return fail_resp(500, "Could not end subscription");
    }
    if let Some((u, _)) = state.db.get_doc(&state.db.main_ks, "users", &id).await.ok().flatten() {
        invalidate_access_for_firms(&state, &firm_ids_of(&u)).await;
        spawn_audit(&state.db, &actor, "ended subscription", "subscriptions", &id, &gstr(&u, "name"), "DELETE", &format!("/api/root/accounts/{id}/subscription"), None::<&Value>, None::<&Value>);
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
    let (actor, _, _) = match root_unlocked(&state, &headers, Some(Method::POST)).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    let Some((u, _)) = state.db.get_doc(&state.db.main_ks, "users", &id).await.ok().flatten() else {
        return fail_resp(404, "No such account");
    };
    if gstr(&u, "role") != "owner" {
        return fail_resp(404, "No such account");
    }
    if gbool(&u, "root") {
        return fail_resp(409, "The root account has every feature, and cannot be suspended");
    }
    let reason = body.get("reason").and_then(Value::as_str).unwrap_or("").trim();
    let suspend = body.get("suspend").and_then(Value::as_bool).unwrap_or(!reason.is_empty());
    let susp_why: String = if suspend {
        let s: String = reason.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(300).collect();
        if s.is_empty() { "Suspended by AnnexOne".into() } else { s }
    } else {
        String::new()
    };

    let now = bson_now_ms();
    match state
        .db
        .update_doc_with(&state.db.main_ks, "users", &id, |old| {
            let mut n = old.clone();
            if suspend {
                n.insert("susp", doc! { "at": now, "why": &susp_why, "by": &actor.name });
            } else {
                n.remove("susp");
            }
            Ok(Some((n, ())))
        })
        .await
    {
        Ok(Some(_)) => {}
        Ok(None) => return fail_resp(404, "No such account"),
        Err(e) => {
            tracing::error!("suspend_account {id}: {e:#}");
            return fail_resp(500, "Could not update account status");
        }
    }

    let fids = firm_ids_of(&u);
    forget_user_cache(&state.auth, &state.redis, &state.db, &id).await;
    invalidate_access_for_firms(&state, &fids).await;

    let name = gstr(&u, "name");
    if suspend {
        let mut uids = FxHashSet::default();
        uids.insert(id.clone());
        for fid in &fids {
            if let Ok(members) = state.db.find_docs_by_tid(&state.db.main_ks, "users", fid).await {
                for (m, _) in members {
                    let mid = gstr(&m, "_id");
                    if !mid.is_empty() {
                        uids.insert(mid);
                    }
                }
            }
        }
        for uid in uids {
            forget_user_cache(&state.auth, &state.redis, &state.db, &uid).await;
            if let Ok(map) = sessions_of(&state, &uid).await {
                let to_del: Vec<String> = map.keys().cloned().collect();
                for k in &to_del {
                    state.auth.hot_sessions.remove(k);
                }
                state.redis.srem_many(&user_sessions_key(&uid), &to_del).await;
                state.redis.del_many(&to_del).await;
            }
        }
        spawn_audit(&state.db, &actor, "suspended account", "users", &id, &format!("{name}: {susp_why}"), "POST", &format!("/api/root/accounts/{id}/suspend"), None::<&Value>, None::<&Value>);
        return ok_val(StatusCode::OK, &format!("{name}'s account is suspended"), Value::Null);
    }

    let tid = gstr(&u, "tid");
    if !tid.is_empty() {
        create_notice(&state.db, &tid, "account", "AnnexOne lifted the suspension of your account", "/", "AnnexOne", &id).await;
    }
    spawn_audit(&state.db, &actor, "unsuspended account", "users", &id, &name, "POST", &format!("/api/root/accounts/{id}/suspend"), None::<&Value>, None::<&Value>);
    ok_val(StatusCode::OK, &format!("{name}'s account works again"), Value::Null)
}

async fn toggle_person_flag(
    state: Arc<AppState>,
    headers: HeaderMap,
    id: String,
    body: Value,
    bson_key: &'static str,
    legacy_key: &'static str,
    action_on: &'static str,
    action_off: &'static str,
    on_msg: &'static str,
    off_msg: &'static str,
) -> Response {
    let (actor, _, _) = match root_unlocked(&state, &headers, Some(Method::POST)).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    let on = body.get("enabled").or_else(|| body.get("on")).and_then(Value::as_bool).unwrap_or(false);
    let mut is_root = false;
    let res = state
        .db
        .update_doc_with(&state.db.main_ks, "users", &id, |old| {
            if gbool(old, "root") {
                is_root = true;
                return Ok(None);
            }
            let mut n = old.clone();
            n.remove(legacy_key);
            if on { n.insert(bson_key, true); } else { n.remove(bson_key); }
            Ok(Some((n, ())))
        })
        .await;
    if is_root {
        return fail_resp(409, "The root account has every feature always");
    }
    let Some((_, after, _)) = (match res {
        Ok(v) => v,
        Err(e) => {
            tracing::error!("toggle_person_flag {id}: {e:#}");
            return fail_resp(500, "Could not update person access");
        }
    }) else {
        return fail_resp(404, "No such person");
    };
    forget_user_cache(&state.auth, &state.redis, &state.db, &id).await;
    invalidate_access_for_firms(&state, &firm_ids_of(&after)).await;
    let u_name = gstr(&after, "name");
    spawn_audit(&state.db, &actor, if on { action_on } else { action_off }, "users", &id, &u_name, "POST", &headers.get("host").and_then(|v| v.to_str().ok()).unwrap_or(""), None::<&Value>, Some(&json!({ "on": on })));
    ok_val(StatusCode::OK, &format!("{u_name} {}", if on { on_msg } else { off_msg }), json!({ "on": on }))
}

/// POST /api/root/people/{id}/ai
pub async fn ai_access(State(s): State<Arc<AppState>>, h: HeaderMap, AxPath(id): AxPath<String>, Json(b): Json<Value>) -> Response {
    toggle_person_flag(
        s, h, id, b, "ai_full", "ai_all", "gave AI insights", "took back AI insights",
        "can use every model of AI insights", "sees Statistics, Demand and Customers",
    ).await
}

/// POST /api/root/people/{id}/live-rate
pub async fn live_rate_access(State(s): State<Arc<AppState>>, h: HeaderMap, AxPath(id): AxPath<String>, Json(b): Json<Value>) -> Response {
    toggle_person_flag(
        s, h, id, b, "live_rate", "lr_on", "gave live rates", "took back live rates",
        "can now view live rates", "no longer has live rate access",
    ).await
}

/// PATCH /api/root/accounts/{id}/storage
pub async fn set_storage_limit(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(id): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let (actor, _, _) = match root_unlocked(&state, &headers, Some(Method::PATCH)).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    let Some(mb) = body.get("storageMb").or_else(|| body.get("limitMb")).and_then(Value::as_i64) else {
        return fail_resp(400, "Storage limit must be -1 (unlimited), 0 (plan default), or 1–1048576 MB");
    };
    if !(-1..=1_048_576).contains(&mb) {
        return fail_resp(400, "Storage limit must be -1 (unlimited), 0 (plan default), or 1–1048576 MB");
    }
    let mut is_root = false;
    let res = state
        .db
        .update_doc_with(&state.db.main_ks, "users", &id, |old| {
            if gbool(old, "root") {
                is_root = true;
                return Ok(None);
            }
            let mut n = old.clone();
            n.remove("st_lim");
            if mb == 0 { n.remove("st_mb"); } else { n.insert("st_mb", mb); }
            Ok(Some((n, ())))
        })
        .await;
    if is_root {
        return fail_resp(409, "The root account has unlimited storage always");
    }
    let Some((_, after, _)) = (match res {
        Ok(v) => v,
        Err(e) => {
            tracing::error!("set_storage_limit {id}: {e:#}");
            return fail_resp(500, "Could not save storage limit");
        }
    }) else {
        return fail_resp(404, "No such account");
    };
    forget_user_cache(&state.auth, &state.redis, &state.db, &id).await;
    invalidate_access_for_firms(&state, &firm_ids_of(&after)).await;
    let u_name = gstr(&after, "name");
    spawn_audit(&state.db, &actor, "set storage limit", "users", &id, &u_name, "PATCH", &format!("/api/root/accounts/{id}/storage"), None::<&Value>, Some(&json!({ "storageMb": mb })));
    let msg = if mb < 0 {
        format!("{u_name} given unlimited storage")
    } else if mb > 0 {
        format!("{u_name} storage limit set to {mb} MB")
    } else {
        format!("{u_name} storage limit set to plan/default (200 MB)")
    };
    ok_val(StatusCode::OK, &msg, json!({ "storageMb": mb }))
}

fn plan_to_json(d: &Document) -> Value {
    let feats: Vec<String> = d
        .get_array("feat")
        .map(|a| a.iter().filter_map(Bson::as_str).map(ToString::to_string).collect())
        .unwrap_or_default();
    let mut o = json!({
        "id": gstr(d, "_id"),
        "name": gstr(d, "name"),
        "about": gstr(d, "about"),
        "pricePaise": gi64(d, "price"),
        "days": gi64(d, "days"),
        "features": feats,
        "maxUsers": plan_m_usr(d),
        "maxCompanies": plan_m_firm(d),
        "storageMb": gi64(d, "st_mb"),
        "active": gbool(d, "on"),
        "default": gbool(d, "dflt"),
    });
    if let Some(c) = bson_dt_rfc(d, "c_at") { o.as_object_mut().unwrap().insert("createdAt".into(), json!(c)); }
    if let Some(u) = bson_dt_rfc(d, "u_at") { o.as_object_mut().unwrap().insert("updatedAt".into(), json!(u)); }
    o
}

/// GET /api/root/plans
pub async fn list_plans(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, None).await { return r; }
    let (p_res, s_res) = tokio::join!(
        state.db.scan_col_docs(&state.db.main_ks, "plans"),
        state.db.scan_col_docs(&state.db.main_ks, "subscriptions"),
    );
    let mut rows = match p_res {
        Ok(r) => r,
        Err(e) => {
            tracing::error!("list_plans: {e:#}");
            return fail_resp(500, "Could not load plans");
        }
    };
    rows.sort_by(|a, b| gi64(&a.0, "price").cmp(&gi64(&b.0, "price")).then_with(|| gstr(&a.0, "name").cmp(&gstr(&b.0, "name"))));
    let now_ms = Utc::now().timestamp_millis();
    let mut on: FxHashMap<String, i64> = FxHashMap::default();
    for (s, _) in s_res.unwrap_or_default() {
        let pid = gstr(&s, "plan");
        let to = gdt_ms(&s, "to");
        if !pid.is_empty() && (to == 0 || to > now_ms) {
            *on.entry(pid).or_insert(0) += 1;
        }
    }
    let data: Vec<Value> = rows.into_iter().map(|(d, _)| plan_to_json(&d)).collect();
    let count = data.len();
    ok_val(
        StatusCode::OK,
        &format!("{count} plans"),
        json!({
            "plans": data,
            "accounts": on,
            "features": features_json(),
            "maxCompanies": MAX_FIRMS,
        }),
    )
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
    let (actor, _, _) = match root_unlocked(&state, &headers, Some(method)).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    let name: String = body.get("name").and_then(Value::as_str).unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
    let about = body.get("about").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let price = body.get("pricePaise").and_then(Value::as_i64).unwrap_or(0);
    let days = body.get("days").and_then(Value::as_i64).unwrap_or(30);
    let max_users = body.get("maxUsers").and_then(Value::as_i64).unwrap_or(0);
    let max_firms = body.get("maxCompanies").and_then(Value::as_i64).unwrap_or(0);
    let st_mb = body.get("storageMb").and_then(Value::as_i64).unwrap_or(0);
    let active = body.get("active").and_then(Value::as_bool).unwrap_or(true);
    let dflt = body.get("default").and_then(Value::as_bool).unwrap_or(false);

    if !(2..=60).contains(&name.chars().count()) {
        return fail_resp(400, "A plan's name is 2–60 characters");
    }
    if about.chars().count() > 300 {
        return fail_resp(400, "Its description is up to 300 characters");
    }
    if !(0..=100_000_000_00).contains(&price) {
        return fail_resp(400, "The price is ₹0 to ₹10 crore");
    }
    if !(0..=3660).contains(&days) {
        return fail_resp(400, "A plan runs 1–3,660 days, or 0 for no end");
    }
    if !(0..=1000).contains(&max_users) {
        return fail_resp(400, "Team members are 0 (any number) to 1,000");
    }
    if !(0..=MAX_FIRMS).contains(&max_firms) {
        return fail_resp(400, &format!("Companies are 0 (up to {MAX_FIRMS}) to {MAX_FIRMS}"));
    }
    if !(-1..=1_048_576).contains(&st_mb) {
        return fail_resp(400, "Storage limit must be -1 (unlimited), 0 (default), or 1–1048576 MB");
    }
    if dflt && !active {
        return fail_resp(400, "The default plan must be on");
    }

    let raw_feats: Vec<String> = body
        .get("features")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(ToString::to_string).collect())
        .unwrap_or_default();
    let mut feats: Vec<Bson> = Vec::new();
    for f in &raw_feats {
        if !known_feature(f) {
            let short: String = f.chars().take(30).collect();
            return fail_resp(400, &format!("Unknown feature {short}"));
        }
        if !feats.iter().any(|x| x.as_str() == Some(f.as_str())) {
            feats.push(Bson::String(f.clone()));
        }
    }

    let existing_plans = match state.db.scan_col_docs(&state.db.main_ks, "plans").await {
        Ok(r) => r,
        Err(e) => {
            tracing::error!("save_plan_inner scan: {e:#}");
            return fail_resp(500, "Could not save plan");
        }
    };
    let is_edit = id_opt.is_some();
    let id = id_opt.unwrap_or_else(new_uuid);
    let mut before_doc: Option<Document> = None;
    for (p, _) in &existing_plans {
        let pid = gstr(p, "_id");
        if pid == id {
            before_doc = Some(p.clone());
        } else if gstr(p, "name").eq_ignore_ascii_case(&name) {
            return fail_resp(409, &format!("Another plan is called {name}"));
        }
    }
    if is_edit && before_doc.is_none() {
        return fail_resp(404, "No such plan");
    }
    let now = bson_now_ms();
    let c_at = before_doc
        .as_ref()
        .and_then(|b| b.get("c_at").cloned())
        .unwrap_or(Bson::DateTime(now));

    let mut d = doc! {
        "_id": &id,
        "name": &name,
        "about": &about,
        "price": price,
        "days": days,
        "feat": feats,
        "m_usr": max_users,
        "m_firm": max_firms,
        "st_mb": st_mb,
        "on": active,
        "dflt": dflt,
        "c_at": c_at,
        "u_at": now,
    };
    if !dflt {
        d.remove("dflt");
    }

    if dflt {
        for (p, _) in &existing_plans {
            let pid = gstr(p, "_id");
            if pid != id && gbool(p, "dflt") {
                if let Err(e) = state.db.update_doc_with(&state.db.main_ks, "plans", &pid, |old| {
                    let mut n = old.clone();
                    n.remove("dflt");
                    Ok(Some((n, ())))
                }).await {
                    tracing::error!("clear default plan {pid}: {e:#}");
                    return fail_resp(500, "Could not save plan");
                }
            }
        }
    }

    let res = if is_edit {
        state.db.update_doc_with(&state.db.main_ks, "plans", &id, |_| Ok(Some((d.clone(), ())))).await.map(|_| ())
    } else {
        state.db.insert_doc(&state.db.main_ks, "plans", &id, &d).await
    };
    if let Err(e) = res {
        tracing::error!("save_plan_inner write {id}: {e:#}");
        return fail_resp(500, "Could not save plan");
    }

    invalidate_all_access(&state).await;
    spawn_audit(
        &state.db, &actor,
        if is_edit { "updated plan" } else { "created plan" },
        "plans", &id, &name,
        if is_edit { "PATCH" } else { "POST" },
        "/api/root/plans",
        before_doc.as_ref().map(plan_to_json).as_ref(),
        Some(&plan_to_json(&d)),
    );
    ok_val(if is_edit { StatusCode::OK } else { StatusCode::CREATED }, &format!("{name} saved"), plan_to_json(&d))
}

/// DELETE /api/root/plans/{id}
pub async fn delete_plan(State(state): State<Arc<AppState>>, headers: HeaderMap, AxPath(id): AxPath<String>) -> Response {
    let (actor, _, _) = match root_unlocked(&state, &headers, Some(Method::DELETE)).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    let Some((p, _)) = (match state.db.get_doc(&state.db.main_ks, "plans", &id).await {
        Ok(v) => v,
        Err(e) => {
            tracing::error!("delete_plan get {id}: {e:#}");
            return fail_resp(500, "Could not delete plan");
        }
    }) else {
        return fail_resp(404, "No such plan");
    };
    let now_ms = Utc::now().timestamp_millis();
    let subs = match state.db.scan_col_docs(&state.db.main_ks, "subscriptions").await {
        Ok(r) => r,
        Err(e) => {
            tracing::error!("delete_plan subs: {e:#}");
            return fail_resp(500, "Could not check plan subscribers");
        }
    };
    let active_cnt = subs.iter().filter(|(s, _)| {
        gstr(s, "plan") == id && { let to = gdt_ms(s, "to"); to == 0 || to > now_ms }
    }).count();
    let pname = gstr(&p, "name");
    if active_cnt > 0 {
        let verb = if active_cnt == 1 { "is" } else { "s are" };
        return fail_resp(409, &format!("{active_cnt} account{verb} on {pname}. Move them to another plan first, or turn it off so nobody new gets it."));
    }
    if let Err(e) = state.db.delete_doc(&state.db.main_ks, "plans", &id).await {
        tracing::error!("delete_plan del {id}: {e:#}");
        return fail_resp(500, "Could not delete plan");
    }
    invalidate_all_access(&state).await;
    spawn_audit(&state.db, &actor, "deleted plan", "plans", &id, &pname, "DELETE", &format!("/api/root/plans/{id}"), Some(&plan_to_json(&p)), None::<&Value>);
    ok_val(StatusCode::OK, &format!("{pname} deleted"), Value::Null)
}

/// GET /api/root/payments
pub async fn root_payments(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, None).await { return r; }
    let (gw, ord_res) = tokio::join!(
        load_gateway(&state, "root"),
        state.db.scan_col_docs(&state.db.main_ks, "plan_orders"),
    );
    let mut orders = ord_res.unwrap_or_default();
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
        if ver.is_empty() || ver.len() > 16 || !ver.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.') {
            return fail_resp(400, "Invalid Client Version");
        }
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
        let u = upi.trim();
        if !u.is_empty() && !valid_upi(u) {
            return fail_resp(400, "Enter a valid UPI ID");
        }
        set_s(&mut next, "upi", u);
    }
    if let Some(bank) = body.get("bank").and_then(Value::as_object) {
        let acc = bank.get("account").and_then(Value::as_str).unwrap_or("").trim().replace(' ', "");
        let ifsc = bank.get("ifsc").and_then(Value::as_str).unwrap_or("").trim().to_ascii_uppercase();
        if acc.is_empty() && ifsc.is_empty() {
            next.remove("bank");
        } else {
            if !valid_bank_account(&acc) {
                return fail_resp(400, "An account number is 6 to 20 digits");
            }
            if !valid_ifsc(&ifsc) {
                return fail_resp(400, "An IFSC is 11 characters, like SBIN0001234");
            }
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
    let write_res = if old.is_some() {
        state.db.update_doc_with(&state.db.main_ks, "pay_gateways", "root", |_| Ok(Some((next.clone(), ())))).await.map(|_| ())
    } else {
        state.db.insert_doc(&state.db.main_ks, "pay_gateways", "root", &next).await
    };
    if let Err(e) = write_res {
        tracing::error!("save_root_payments: {e:#}");
        return fail_resp(500, "Could not save payment settings");
    }
    invalidate_gateway_cache("root");
    spawn_audit(&state.db, &actor, "updated payment settings", "pay_gateways", "root", &actor.name, "PUT", "/api/root/payments", None::<&Value>, None::<&Value>);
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
            let mut already_paid = false;
            let res = state
                .db
                .update_doc_with(&state.db.main_ks, "plan_orders", &id, |old| {
                    if gstr(old, "st") == "paid" {
                        already_paid = true;
                        return Ok(None);
                    }
                    let mut n = old.clone();
                    n.insert("st", "rejected");
                    set_s(&mut n, "why", why);
                    n.insert("u_at", bson_now_ms());
                    Ok(Some((n, ())))
                })
                .await;
            if already_paid {
                return fail_resp(409, "This order is already paid and activated");
            }
            match res {
                Ok(Some(_)) => ok_val(StatusCode::OK, "Turned down", Value::Null),
                Ok(None) => fail_resp(404, "Order not found"),
                Err(e) => {
                    tracing::error!("decide_plan_order reject {id}: {e:#}");
                    fail_resp(500, "Could not turn down order")
                }
            }
        }
        _ => fail_resp(400, "Approve, reject or check the order"),
    }
}

/// GET /api/root/settlements
pub async fn root_settlements(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, None).await { return r; }
    let (sp_res, st_res, gw) = tokio::join!(
        state.db.scan_col_docs(&state.db.main_ks, "pay_splits"),
        state.db.scan_col_docs(&state.db.main_ks, "pay_settlements"),
        load_gateway(&state, "root"),
    );
    let mut splits = sp_res.unwrap_or_default();
    let mut stls = st_res.unwrap_or_default();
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
    let tid_keys: Vec<Vec<u8>> = due_map.keys().map(|tid| encode_str_key(tid)).collect();
    let co_rows = if tid_keys.is_empty() {
        Vec::new()
    } else {
        state.db.batch_get_docs(&state.db.main_ks, "companies", &tid_keys).await.unwrap_or_default()
    };
    let co_map: FxHashMap<String, Document> = co_rows
        .into_iter()
        .filter_map(|(_, raw, _)| bson::from_slice::<Document>(&raw).ok().map(|d| (gstr(&d, "_id"), d)))
        .collect();
    let due: Vec<Value> = due_map
        .into_iter()
        .map(|(tid, (net, amt, fee, cnt, first))| {
            let co = co_map.get(&tid);
            let (method, to) = co.map(payout_to).unwrap_or(("", String::new()));
            json!({
                "tid": tid,
                "company": co.map(|c| gstr(c, "name")).unwrap_or_default(),
                "phone": co.map(|c| gstr(c, "phone")).unwrap_or_default(),
                "netPaise": net,
                "amountPaise": amt,
                "feePaise": fee,
                "count": cnt,
                "since": DateTime::from_timestamp_millis(first).map(|d| d.to_rfc3339()),
                "method": method,
                "to": to,
            })
        })
        .collect();
    splits.sort_by(|a, b| gdt_ms(&b.0, "at").cmp(&gdt_ms(&a.0, "at")));
    stls.sort_by(|a, b| gdt_ms(&b.0, "at").cmp(&gdt_ms(&a.0, "at")));
    let fee_bps = gw.map(|g| gi64(&g, "fee").clamp(0, MAX_FEE_BPS)).unwrap_or(0);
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
    let c_lo = encode_str_key("due");
    let c_hi = successor(&c_lo);
    let splits = state.db
        .query_idx_docs(&state.db.main_ks, "pay_splits", "tid_1_st_1_at_1", encode_str_key(&tid), Some(c_lo), c_hi, false, false, None)
        .await
        .unwrap_or_default();
    let due_ids: Vec<(String, i64)> = splits
        .into_iter()
        .filter(|(d, _)| gstr(d, "st") == "due")
        .map(|(d, _)| (gstr(&d, "_id"), gi64(&d, "net")))
        .collect();
    let expected_total: i64 = due_ids.iter().map(|(_, n)| n).sum();
    if due_ids.is_empty() || expected_total <= 0 {
        return fail_resp(409, "Nothing due for this business");
    }
    if seen_amt > 0 && seen_amt != expected_total {
        return fail_resp(409, "The due amount changed meanwhile; reload and check again");
    }

    let sid = new_uuid();
    let now = bson_now_ms();
    let mut claimed: Vec<(String, i64)> = Vec::with_capacity(due_ids.len());
    for (sp_id, _) in due_ids {
        match state
            .db
            .update_doc_with(&state.db.main_ks, "pay_splits", &sp_id, |old| {
                if gstr(old, "st") != "due" {
                    return Ok(None);
                }
                let mut n = old.clone();
                n.insert("st", "settled");
                n.insert("stl", &sid);
                n.insert("stl_at", now);
                Ok(Some((n, gi64(old, "net"))))
            })
            .await
        {
            Ok(Some((_, _, net))) => claimed.push((sp_id, net)),
            Ok(None) => {}
            Err(e) => {
                tracing::error!("settle split claim {sp_id}: {e:#}");
            }
        }
    }
    let total: i64 = claimed.iter().map(|(_, n)| *n).sum();
    if claimed.is_empty() || total <= 0 {
        return fail_resp(409, "Nothing due for this business");
    }
    let (method, to) = payout_to(&co);
    let stl = doc! {
        "_id": &sid,
        "tid": &tid,
        "co_n": gstr(&co, "name"),
        "amt": total,
        "n": claimed.len() as i64,
        "m": method,
        "to": &to,
        "ref": ref_str.to_ascii_uppercase(),
        "by": &actor.name,
        "at": now,
    };
    if let Err(e) = state.db.insert_doc(&state.db.main_ks, "pay_settlements", &sid, &stl).await {
        for (sp_id, _) in claimed {
            let _ = state.db.update_doc_with(&state.db.main_ks, "pay_splits", &sp_id, |old| {
                if gstr(old, "stl") != sid { return Ok(None); }
                let mut n = old.clone();
                n.insert("st", "due");
                n.remove("stl");
                n.remove("stl_at");
                Ok(Some((n, ())))
            }).await;
        }
        tracing::error!("settle insert {sid}: {e:#}");
        return fail_resp(500, "Could not record settlement");
    }
    spawn_audit(&state.db, &actor, "settled payments", "pay_settlements", &sid, &format!("{} · {total}", gstr(&co, "name")), "POST", &format!("/api/root/settlements/{tid}"), None::<&Value>, Some(&settlement_to_json(&stl)));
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
    let write_res = match state.db.get_doc(&state.db.main_ks, "meta", "site").await {
        Ok(Some(_)) => state.db.update_doc_with(&state.db.main_ks, "meta", "site", |_| Ok(Some((d.clone(), ())))).await.map(|_| ()),
        Ok(None) => state.db.insert_doc(&state.db.main_ks, "meta", "site", &d).await,
        Err(e) => Err(e),
    };
    if let Err(e) = write_res {
        tracing::error!("save_site_flags: {e:#}");
        return fail_resp(500, "Could not save site flags");
    }
    invalidate_site_cache().await;
    spawn_audit(&state.db, &actor, "updated site flags", "meta", "site", if plans_page { "plans shown" } else { "plans hidden" }, "PUT", "/api/root/site", None::<&Value>, Some(&json!({ "plansPage": plans_page })));
    let words = if plans_page { "The Plans page is shown" } else { "The Plans page is hidden" };
    ok_val(StatusCode::OK, words, json!({ "plansPage": plans_page }))
}

#[derive(Deserialize)]
pub struct ProblemsQuery {
    pub status: Option<String>,
    pub q: Option<String>,
}

/// GET /api/root/problems
pub async fn root_problems(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<ProblemsQuery>,
) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, None).await { return r; }
    let status_f = q.status.as_deref().unwrap_or("");
    if !matches!(status_f, "" | "waiting" | "open" | "working" | "resolved") {
        return fail_resp(400, "Filter problems by open, working, resolved or waiting");
    }
    let rows = if matches!(status_f, "open" | "working" | "resolved") {
        let p_key = encode_str_key(status_f);
        state.db
            .query_idx_docs(&state.db.main_ks, "problems", "status_1_c_at_-1", p_key, None, None, false, false, Some(200))
            .await
            .unwrap_or_default()
    } else {
        state.db
            .query_idx_docs_bucketed_ex(&state.db.main_ks, "problems", "c_at_-1", None, None, false, Some(500))
            .await
            .unwrap_or_default()
    };
    let term = q.q.unwrap_or_default().trim().to_ascii_lowercase();
    let mut list: Vec<Document> = rows
        .into_iter()
        .map(|(d, _)| d)
        .filter(|d| {
            if status_f == "waiting" && gstr(d, "status") == "resolved" {
                return false;
            }
            if !term.is_empty() {
                let hay = format!(
                    "{} {} {} {} {} {}",
                    gstr(d, "code"), gstr(d, "co"), gstr(d, "co_n"), gstr(d, "by"), gstr(d, "u_n"), gstr(d, "email")
                )
                .to_ascii_lowercase();
                if !hay.contains(&term) {
                    return false;
                }
            }
            true
        })
        .collect();
    list.sort_by(|a, b| gdt_ms(b, "c_at").cmp(&gdt_ms(a, "c_at")));
    list.truncate(200);
    let data: Vec<Value> = list.iter().map(problem_to_json).collect();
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
    if text.is_empty() && status.is_empty() {
        return fail_resp(400, "Provide status or text");
    }
    if !status.is_empty() && !matches!(status, "open" | "working" | "resolved") {
        return fail_resp(400, "Choose open, working or resolved");
    }
    if !text.is_empty() && !(2..=2000).contains(&text.chars().count()) {
        return fail_resp(400, "Write a reply of up to 2,000 characters");
    }
    let now = bson_now_ms();
    let res = state
        .db
        .update_doc_with(&state.db.main_ks, "problems", &id, |old| {
            let mut n = old.clone();
            if !text.is_empty() {
                let mut msgs = n.get_array("msgs").cloned().unwrap_or_default();
                msgs.push(Bson::Document(doc! {
                    "id": new_uuid(),
                    "by": &actor.name,
                    "from": "root",
                    "text": text,
                    "at": now,
                }));
                n.insert("msgs", msgs);
                if status.is_empty() && gstr(&n, "status") == "open" {
                    n.insert("status", "working");
                }
            }
            if !status.is_empty() {
                n.insert("status", status);
            }
            n.insert("u_at", now);
            Ok(Some((n, ())))
        })
        .await;
    let Some((_, after, _)) = (match res {
        Ok(v) => v,
        Err(e) => {
            tracing::error!("patch_problem {id}: {e:#}");
            return fail_resp(500, "Could not update problem report");
        }
    }) else {
        return fail_resp(404, "No such report");
    };
    if !text.is_empty() {
        let tid = gstr(&after, "tid");
        create_notice(&state.db, &tid, "problem", &format!("AnnexOne replied to problem report {}", gstr(&after, "code")), "/care?tab=problems", "AnnexOne", &id).await;
    }
    spawn_audit(&state.db, &actor, "replied to problem", "problems", &id, &gstr(&after, "code"), "PATCH", &format!("/api/root/problems/{id}"), None::<&Value>, Some(&json!({ "status": status, "replied": !text.is_empty() })));
    ok_val(StatusCode::OK, if !text.is_empty() { "Reply sent" } else { "Status updated" }, problem_to_json(&after))
}

#[derive(Deserialize)]
pub struct UsageQuery {
    pub days: Option<i64>,
}

async fn upload_bytes_async(base: &str, tid: &str) -> i64 {
    if uuid::Uuid::parse_str(tid).is_err() {
        return 0;
    }
    let root = Path::new(base).join(tid);
    tokio::task::spawn_blocking(move || {
        fn walk(p: &Path) -> i64 {
            let Ok(rd) = std::fs::read_dir(p) else { return 0 };
            let mut sum = 0i64;
            for ent in rd.flatten() {
                let Ok(m) = ent.metadata() else { continue };
                if m.is_dir() {
                    sum += walk(&ent.path());
                } else if m.is_file() {
                    sum += m.len() as i64;
                }
            }
            sum
        }
        walk(&root)
    })
    .await
    .unwrap_or(0)
}

/// GET /api/root/usage
pub async fn root_usage(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<UsageQuery>,
) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, None).await { return r; }
    let days = q.days.unwrap_or(30).clamp(1, 366);
    let since_dt = Utc::now() - chrono::Duration::days(days);
    let since_ms = since_dt.timestamp_millis();
    let c_hi = successor(&invert_bytes(&encode_datetime_key(BsonDateTime::from_millis(since_ms))));

    let (u_r, c_r, a_r) = tokio::join!(
        state.db.scan_col_docs(&state.db.main_ks, "users"),
        state.db.scan_col_docs(&state.db.main_ks, "companies"),
        state.db.query_idx_docs_bucketed_ex(&state.db.main_ks, "audit", "at_-1", None, c_hi, false, Some(20_000)),
    );
    let users = u_r.unwrap_or_default();
    let companies = c_r.unwrap_or_default();
    let audits = a_r.unwrap_or_default();

    struct PersonStats {
        n: i64,
        sign_ins: i64,
        days: FxHashSet<String>,
        last_ms: i64,
        last_action: String,
        last_ip: String,
    }
    struct CoStats {
        n: i64,
        last_ms: i64,
    }
    let mut by_person: FxHashMap<String, PersonStats> = FxHashMap::default();
    let mut by_co: FxHashMap<String, CoStats> = FxHashMap::default();
    let ist = ist_offset();
    for (d, _) in audits {
        let at_ms = gdt_ms(&d, "at");
        if at_ms < since_ms {
            continue;
        }
        let act_id = gstr(&d, "act_id");
        let action = gstr(&d, "action");
        if !act_id.is_empty() {
            let entry = by_person.entry(act_id).or_insert_with(|| PersonStats {
                n: 0, sign_ins: 0, days: FxHashSet::default(), last_ms: 0, last_action: String::new(), last_ip: String::new(),
            });
            entry.n += 1;
            if action == "signed in" { entry.sign_ins += 1; }
            if let Some(dt) = DateTime::from_timestamp_millis(at_ms) {
                entry.days.insert(dt.with_timezone(&ist).format("%Y-%m-%d").to_string());
            }
            if at_ms >= entry.last_ms {
                entry.last_ms = at_ms;
                entry.last_action = action;
                entry.last_ip = gstr(&d, "ip");
            }
        }
        let tid = gstr(&d, "tid");
        if !tid.is_empty() {
            let c_entry = by_co.entry(tid).or_insert(CoStats { n: 0, last_ms: 0 });
            c_entry.n += 1;
            if at_ms > c_entry.last_ms { c_entry.last_ms = at_ms; }
        }
    }

    let mut co_names: FxHashMap<String, String> = FxHashMap::default();
    for (c, _) in &companies {
        co_names.insert(gstr(c, "_id"), gstr(c, "name"));
    }
    let mut co_owners: FxHashMap<String, String> = FxHashMap::default();
    let mut co_team_cnt: FxHashMap<String, usize> = FxHashMap::default();
    for (u, _) in &users {
        if gstr(u, "role") == "owner" {
            let unm = gstr(u, "name");
            for fid in firm_ids_of(u) {
                co_owners.insert(fid, unm.clone());
            }
        } else {
            *co_team_cnt.entry(gstr(u, "tid")).or_insert(0) += 1;
        }
    }

    let sess_futs: Vec<_> = users
        .iter()
        .map(|(u, _)| {
            let st_c = state.clone();
            let uid = gstr(u, "_id");
            async move {
                let s = sessions_of(&st_c, &uid).await.unwrap_or_default();
                let devices = s.len();
                let last_seen = s.values().map(|x| x.seen.timestamp_millis()).max().unwrap_or(0);
                (uid, devices, last_seen)
            }
        })
        .collect();
    let sess_results = join_all(sess_futs).await;
    let sess_map: FxHashMap<String, (usize, i64)> = sess_results
        .into_iter()
        .map(|(uid, dev, seen)| (uid, (dev, seen)))
        .collect();

    let mut out_users: Vec<(i64, Value)> = Vec::with_capacity(users.len());
    for (u, _) in &users {
        let uid = gstr(u, "_id");
        let (dev_cnt, last_seen_ms) = sess_map.get(&uid).copied().unwrap_or((0, 0));
        let ps = by_person.get(&uid);
        let last_at_ms = ps.map(|x| x.last_ms).unwrap_or(0);
        let sort_ts = last_seen_ms.max(last_at_ms);
        let mut o = json!({
            "id": uid,
            "name": gstr(u, "name"),
            "email": gstr(u, "email"),
            "username": gstr(u, "uname"),
            "role": gstr(u, "role"),
            "active": gbool(u, "active"),
            "company": co_names.get(&gstr(u, "tid")).cloned().unwrap_or_default(),
            "createdAt": bson_dt_rfc(u, "c_at").unwrap_or_default(),
            "devices": dev_cnt,
            "actions": ps.map(|x| x.n).unwrap_or(0),
            "signIns": ps.map(|x| x.sign_ins).unwrap_or(0),
            "activeDays": ps.map(|x| x.days.len()).unwrap_or(0),
        });
        let om = o.as_object_mut().unwrap();
        if gbool(u, "root") { om.insert("root".into(), json!(true)); }
        if last_seen_ms > 0 {
            if let Some(dt) = DateTime::from_timestamp_millis(last_seen_ms) {
                om.insert("lastSeen".into(), json!(dt.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)));
            }
        }
        if let Some(p) = ps {
            if !p.last_action.is_empty() { om.insert("lastAction".into(), json!(p.last_action)); }
            if !p.last_ip.is_empty() { om.insert("lastIp".into(), json!(p.last_ip)); }
            if let Some(dt) = DateTime::from_timestamp_millis(p.last_ms) {
                om.insert("lastAt".into(), json!(dt.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)));
            }
        }
        out_users.push((sort_ts, o));
    }
    out_users.sort_by(|a, b| b.0.cmp(&a.0));

    let co_futs: Vec<_> = companies
        .iter()
        .map(|(c, _)| {
            let tid = gstr(c, "_id");
            let name = gstr(c, "name");
            let db = &state.db;
            let upload_dir = &state.cfg.upload_dir;
            let cnt_map = &co_team_cnt;
            let own_map = &co_owners;
            let busy_map = &by_co;
            async move {
                let rec_futs = RECORD_KINDS.iter().map(|&k| db.count_idx(&db.main_ks, k, "live_1", encode_str_key(&tid), None, None));
                let (rec_counts, storage) = tokio::join!(join_all(rec_futs), upload_bytes_async(upload_dir, &tid));
                let records: i64 = rec_counts.into_iter().filter_map(|r| r.ok()).map(|n| n as i64).sum();
                let busy = busy_map.get(&tid);
                let mut o = json!({
                    "id": tid,
                    "name": name,
                    "owner": own_map.get(&tid).cloned().unwrap_or_default(),
                    "users": cnt_map.get(&tid).copied().unwrap_or(0),
                    "records": records,
                    "storage": storage,
                    "actions": busy.map(|b| b.n).unwrap_or(0),
                });
                if let Some(b) = busy {
                    if let Some(dt) = DateTime::from_timestamp_millis(b.last_ms) {
                        o.as_object_mut().unwrap().insert("lastAt".into(), json!(dt.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)));
                    }
                }
                (storage, o)
            }
        })
        .collect();
    let mut out_cos = join_all(co_futs).await;
    out_cos.sort_by(|a, b| b.0.cmp(&a.0));

    ok_val(
        StatusCode::OK,
        &format!("{} people", out_users.len()),
        json!({
            "days": days,
            "since": since_dt.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            "users": out_users.into_iter().map(|(_, v)| v).collect::<Vec<_>>(),
            "companies": out_cos.into_iter().map(|(_, v)| v).collect::<Vec<_>>(),
        }),
    )
}

/// GET /api/root/logs
pub async fn root_logs(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, None).await { return r; }
    let mut files = Vec::new();
    let mut total_size = 0i64;
    if let Ok(mut rd) = tokio::fs::read_dir(&state.cfg.log_dir).await {
        while let Ok(Some(e)) = rd.next_entry().await {
            let name = e.file_name().to_string_lossy().into_owned();
            if let Some(day) = name.strip_suffix(".jsonl") {
                if valid_day(day) {
                    if let Ok(m) = e.metadata().await {
                        if m.is_file() {
                            let sz = m.len() as i64;
                            let updated: DateTime<Utc> = m.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH).into();
                            total_size += sz;
                            files.push((
                                day.to_string(),
                                json!({
                                    "day": day,
                                    "size": sz,
                                    "updated": updated.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
                                }),
                            ));
                        }
                    }
                }
            }
        }
    }
    files.sort_by(|a, b| b.0.cmp(&a.0));
    let out: Vec<Value> = files.into_iter().map(|(_, v)| v).collect();
    ok_val(StatusCode::OK, &format!("{} days", out.len()), json!({ "files": out, "size": total_size }))
}

/// GET /api/root/logs/{day}
pub async fn root_log_file(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(day): AxPath<String>,
) -> Response {
    let (actor, _, _) = match root_unlocked(&state, &headers, None).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    if !valid_day(&day) {
        return fail_resp(400, "A day is YYYY-MM-DD");
    }
    let path = Path::new(&state.cfg.log_dir).join(format!("{day}.jsonl"));
    let Ok(file) = tokio::fs::File::open(&path).await else {
        return fail_resp(404, &format!("No activity is kept for {day}"));
    };
    let size = file.metadata().await.map(|m| m.len()).ok();
    spawn_audit(&state.db, &actor, "downloaded activity log", "logs", &day, &format!("The activity log of {day}"), "GET", &format!("/api/root/logs/{day}"), None::<&Value>, None::<&Value>);
    let stream = ReaderStream::with_capacity(file, 65_536);
    let mut resp = (StatusCode::OK, Body::from_stream(stream)).into_response();
    let h = resp.headers_mut();
    h.insert(CONTENT_TYPE, HeaderValue::from_static("application/x-ndjson"));
    if let Some(len) = size {
        if let Ok(lv) = HeaderValue::from_str(&len.to_string()) { h.insert(CONTENT_LENGTH, lv); }
    }
    if let Ok(cd) = HeaderValue::from_str(&format!("attachment; filename=\"AnnexOne-activity-{day}.jsonl\"")) {
        h.insert(CONTENT_DISPOSITION, cd);
    }
    resp
}

/// GET /api/root/activity
pub async fn root_activity_all(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<RootPageQuery>,
) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, None).await { return r; }
    let page = q.page.unwrap_or(1).clamp(1, 500);
    let limit = q.limit.unwrap_or(crate::records_ext::DEFAULT_LIST_LIMIT).clamp(1, crate::records_ext::MAX_LIST_LIMIT);
    let skip = ((page - 1) * limit) as usize;
    let term = q.q.unwrap_or_default().trim().to_ascii_lowercase();

    let fetch_lim = if term.is_empty() { Some(skip + limit as usize + 50) } else { Some(5000) };
    let rows = state
        .db
        .query_idx_docs_bucketed_ex(&state.db.main_ks, "audit", "at_-1", None, None, false, fetch_lim)
        .await
        .unwrap_or_default();

    let tids: FxHashSet<String> = rows.iter().map(|(d, _)| gstr(d, "tid")).filter(|t| !t.is_empty()).collect();
    let co_keys: Vec<Vec<u8>> = tids.into_iter().map(|t| encode_str_key(&t)).collect();
    let co_rows = if co_keys.is_empty() {
        Vec::new()
    } else {
        state.db.batch_get_docs(&state.db.main_ks, "companies", &co_keys).await.unwrap_or_default()
    };
    let co_names: FxHashMap<String, String> = co_rows
        .into_iter()
        .filter_map(|(_, raw, _)| bson::from_slice::<Document>(&raw).ok().map(|d| (gstr(&d, "_id"), gstr(&d, "name"))))
        .collect();

    let mapped: Vec<Value> = rows
        .into_iter()
        .map(|(d, _)| {
            let actor_s = {
                let s = gstr(&d, "actor");
                if s.is_empty() { gstr(&d, "act_n") } else { s }
            };
            let tid = gstr(&d, "tid");
            json!({
                "id": gstr(&d, "_id"),
                "tenantId": tid,
                "company": co_names.get(&tid).cloned().unwrap_or_default(),
                "actor": actor_s,
                "actorId": gstr(&d, "act_id"),
                "actorEmail": gstr(&d, "act_em"),
                "actorRole": gstr(&d, "act_role"),
                "action": gstr(&d, "action"),
                "entity": gstr(&d, "entity"),
                "recordId": gstr(&d, "rec_id"),
                "detail": gstr(&d, "detail"),
                "ip": gstr(&d, "ip"),
                "at": bson_dt_rfc(&d, "at").unwrap_or_default(),
            })
        })
        .filter(|v| term.is_empty() || v.to_string().to_ascii_lowercase().contains(&term))
        .collect();
    let total = mapped.len();
    let page_rows: Vec<Value> = mapped.into_iter().skip(skip).take(limit as usize).collect();
    (StatusCode::OK, Json(json!({ "message": "Activity", "data": page_rows, "total": total }))).into_response()
}

/// GET /api/root/blocks
pub async fn list_blocks(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, None).await { return r; }
    let rows = state
        .db
        .query_idx_docs_bucketed_ex(&state.db.main_ks, "blocked_devices", "at_-1", None, None, false, Some(200))
        .await
        .unwrap_or_default();
    let blocks: Vec<Value> = rows
        .into_iter()
        .map(|(d, _)| {
            let reasons: Vec<String> = match d.get("why") {
                Some(Bson::Array(a)) => a.iter().filter_map(Bson::as_str).map(String::from).collect(),
                Some(Bson::String(s)) if !s.is_empty() => vec![s.clone()],
                _ => Vec::new(),
            };
            let kind_val = {
                let k = gstr(&d, "kind");
                if k.is_empty() { "device".into() } else { k }
            };
            let dev_val = {
                let v = gstr(&d, "dev_n");
                if v.is_empty() { gstr(&d, "device") } else { v }
            };
            let co_val = {
                let c = gstr(&d, "co");
                if c.is_empty() { gstr(&d, "company") } else { c }
            };
            let pts_val = {
                let p = gi64(&d, "pts");
                if p > 0 { p } else { gi64(&d, "points") }
            };
            let mut o = json!({
                "id": gstr(&d, "_id"),
                "kind": kind_val,
                "ip": gstr(&d, "ip"),
                "device": dev_val,
                "user": gstr(&d, "user"),
                "company": co_val,
                "reasons": reasons,
                "points": pts_val,
                "at": bson_dt_rfc(&d, "at").unwrap_or_default(),
            });
            let om = o.as_object_mut().unwrap();
            if let Some(u) = bson_dt_rfc(&d, "until") { om.insert("until".into(), json!(u)); }
            if let Some(l) = bson_dt_rfc(&d, "lift_at") { om.insert("liftedAt".into(), json!(l)); }
            let lb = gstr(&d, "lift_by");
            if !lb.is_empty() { om.insert("liftedBy".into(), json!(lb)); }
            o
        })
        .collect();
    let cnt = blocks.len();
    ok_val(
        StatusCode::OK,
        &format!("{cnt} blocks"),
        json!({
            "blocks": blocks,
            "deviceStrikes": DEVICE_STRIKES,
            "clientStrikes": CLIENT_STRIKES,
            "deviceHours": 24,
            "clientHours": 1,
        }),
    )
}

/// PATCH /api/root/blocks/{id}
pub async fn keep_block(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(id): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let (actor, _, _) = match root_unlocked(&state, &headers, Some(Method::PATCH)).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    let perm = body.get("forGood").and_then(Value::as_bool).unwrap_or(true);
    let Some((_, after, _)) = (match state
        .db
        .update_doc_with(&state.db.main_ks, "blocked_devices", &id, |old| {
            let mut n = old.clone();
            if perm { n.remove("until"); }
            Ok(Some((n, ())))
        })
        .await
    {
        Ok(v) => v,
        Err(e) => {
            tracing::error!("keep_block {id}: {e:#}");
            return fail_resp(500, "Could not update block");
        }
    }) else {
        return fail_resp(404, "Block not found");
    };
    if perm {
        let kind = gstr(&after, "kind");
        let short = if kind == "client" { "client" } else { "dev" };
        let key = gstr(&after, "key");
        if !key.is_empty() {
            let rkey = format!("annexprime:{}:block:{short}:{key}", state.cfg.database);
            let _ = state.redis.set_str_ex(&rkey, &id, 10 * 365 * 24 * 3600).await;
            clear_hot_blocks();
        }
    }
    spawn_audit(&state.db, &actor, "kept block for good", "blocked_devices", &id, &gstr(&after, "ip"), "PATCH", &format!("/api/root/blocks/{id}"), None::<&Value>, None::<&Value>);
    ok_val(StatusCode::OK, if perm { "Block kept permanently" } else { "Block updated" }, Value::Null)
}

/// DELETE /api/root/blocks/{id}
pub async fn lift_block(State(state): State<Arc<AppState>>, headers: HeaderMap, AxPath(id): AxPath<String>) -> Response {
    let (actor, _, _) = match root_unlocked(&state, &headers, Some(Method::DELETE)).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    let Some((_, after, _)) = (match state
        .db
        .update_doc_with(&state.db.main_ks, "blocked_devices", &id, |old| {
            let mut n = old.clone();
            n.insert("lift_at", bson_now_ms());
            n.insert("lift_by", &actor.name);
            Ok(Some((n, ())))
        })
        .await
    {
        Ok(v) => v,
        Err(e) => {
            tracing::error!("lift_block {id}: {e:#}");
            return fail_resp(500, "Could not lift block");
        }
    }) else {
        return fail_resp(404, "Block not found");
    };
    let kind = gstr(&after, "kind");
    let short = if kind == "client" { "client" } else { "dev" };
    let key = gstr(&after, "key");
    if !key.is_empty() {
        state.redis.del(&format!("annexprime:{}:block:{short}:{key}", state.cfg.database)).await;
    }
    clear_hot_blocks();
    spawn_audit(&state.db, &actor, "lifted block", "blocked_devices", &id, &gstr(&after, "ip"), "DELETE", &format!("/api/root/blocks/{id}"), None::<&Value>, None::<&Value>);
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
    let tmp_path = Path::new(&state.cfg.download_dir).join(format!(".tmp-{}", new_uuid()));
    if let Some(p) = tmp_path.parent() {
        if tokio::fs::create_dir_all(p).await.is_err() {
            return fail_resp(500, "Could not prepare downloads directory");
        }
    }
    let mut wrote_size = 0u64;
    let mut sha_hex = String::new();
    let mut has_file = false;

    loop {
        let field = match mp.next_field().await {
            Ok(Some(f)) => f,
            Ok(None) => break,
            Err(_) => {
                let _ = tokio::fs::remove_file(&tmp_path).await;
                return fail_resp(400, "Upload did not complete; send the installer again");
            }
        };
        match field.name() {
            Some("version") => {
                if let Ok(t) = field.text().await {
                    version_in = t.trim().trim_start_matches(['v', 'V']).to_string();
                }
            }
            Some("file") => {
                orig_name = field.file_name().unwrap_or("").to_string();
                let Ok(mut f) = tokio::fs::File::create(&tmp_path).await else {
                    return fail_resp(500, "The installer could not be written");
                };
                let mut hasher = Sha256::new();
                let mut f_stream = field;
                loop {
                    match f_stream.chunk().await {
                        Ok(Some(chunk)) => {
                            wrote_size = wrote_size.saturating_add(chunk.len() as u64);
                            if wrote_size > MAX_INSTALLER_BYTES {
                                drop(f);
                                let _ = tokio::fs::remove_file(&tmp_path).await;
                                return fail_resp(400, "Installer is too large (max 1 GB)");
                            }
                            hasher.update(&chunk);
                            if f.write_all(&chunk).await.is_err() {
                                drop(f);
                                let _ = tokio::fs::remove_file(&tmp_path).await;
                                return fail_resp(500, "The installer could not be written");
                            }
                        }
                        Ok(None) => break,
                        Err(_) => {
                            drop(f);
                            let _ = tokio::fs::remove_file(&tmp_path).await;
                            return fail_resp(400, "Upload interrupted; try again");
                        }
                    }
                }
                if f.flush().await.is_err() {
                    drop(f);
                    let _ = tokio::fs::remove_file(&tmp_path).await;
                    return fail_resp(500, "The installer could not be written");
                }
                sha_hex = hex::encode(hasher.finalize());
                has_file = wrote_size > 0;
            }
            _ => {}
        }
    }
    if !has_file {
        let _ = tokio::fs::remove_file(&tmp_path).await;
        return fail_resp(400, "Choose an AnnexOne Desktop installer file (.msi or .exe)");
    }
    let ext = Path::new(&orig_name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| format!(".{}", s.to_ascii_lowercase()))
        .unwrap_or_default();
    if ext != ".msi" && ext != ".exe" {
        let _ = tokio::fs::remove_file(&tmp_path).await;
        return fail_resp(400, "The installer must be a .msi or .exe file");
    }
    let version = if !version_in.is_empty() {
        extract_semver(&version_in).map(|(v, _, _)| v)
    } else {
        extract_semver(&orig_name).map(|(v, _, _)| v)
    };
    let Some(ver) = version else {
        let _ = tokio::fs::remove_file(&tmp_path).await;
        return fail_resp(400, "Enter the version (e.g. 1.4.0) or include it in the installer filename");
    };
    let name = format!("AnnexOne-Desktop-{ver}-x64{ext}");
    let target = Path::new(&state.cfg.download_dir).join(&name);
    if tokio::fs::rename(&tmp_path, &target).await.is_err() {
        let _ = tokio::fs::remove_file(&tmp_path).await;
        return fail_resp(500, "The installer could not be written");
    }
    invalidate_sum_cache(&target);
    invalidate_downloads_cache().await;
    spawn_audit(&state.db, &actor, &format!("uploaded printing installer {name}"), "system", "downloads", &name, "POST", "/api/root/downloads", None::<&Value>, None::<&Value>);
    ok_val(
        StatusCode::OK,
        &format!("AnnexOne Desktop {ver} uploaded successfully"),
        json!({
            "file": name,
            "app": "AnnexOne Desktop",
            "version": ver,
            "kind": ext.trim_start_matches('.'),
            "size": wrote_size as i64,
            "sha256": sha_hex,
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
    let (actor, _, _) = match root_unlocked(&state, &headers, Some(Method::DELETE)).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    if !valid_installer_name(&name) {
        return fail_resp(400, "Invalid installer filename");
    }
    let path = Path::new(&state.cfg.download_dir).join(&name);
    if tokio::fs::remove_file(&path).await.is_err() {
        return fail_resp(404, "Installer not found");
    }
    invalidate_sum_cache(&path);
    invalidate_downloads_cache().await;
    spawn_audit(&state.db, &actor, &format!("removed printing installer {name}"), "system", "downloads", &name, "DELETE", &format!("/api/root/downloads/{name}"), None::<&Value>, None::<&Value>);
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
    let rec_futs = RECORD_KINDS.iter().map(|&k| {
        let db = &state.db;
        let t = &tid;
        async move { (k, db.count_idx(&db.main_ks, k, "live_1", encode_str_key(t), None, None).await.unwrap_or(0)) }
    });
    let aud_fut = state.db.count_idx(&state.db.main_ks, "audit", "tid_1_at_-1__id_-1", encode_str_key(&tid), None, None);
    let (rec_res, aud_res) = tokio::join!(join_all(rec_futs), aud_fut);
    let mut counts = serde_json::Map::new();
    for (k, n) in rec_res {
        counts.insert(k.to_string(), json!(n));
    }
    counts.insert("activity".into(), json!(aud_res.unwrap_or(0)));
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
    let term = q.q.unwrap_or_default().trim().to_ascii_lowercase();

    if kind == "activity" {
        let fetch_lim = if term.is_empty() { Some(skip + limit as usize + 50) } else { None };
        let rows = state
            .db
            .query_idx_docs(&state.db.main_ks, "audit", "tid_1_at_-1__id_-1", encode_str_key(&tid), None, None, false, false, fetch_lim.map(|n| n as i32))
            .await
            .unwrap_or_default();
        let data: Vec<Value> = rows
            .into_iter()
            .map(|(d, _)| {
                let actor_s = {
                    let s = gstr(&d, "actor");
                    if s.is_empty() { gstr(&d, "act_n") } else { s }
                };
                json!({
                    "id": gstr(&d, "_id"),
                    "actor": actor_s,
                    "action": gstr(&d, "action"),
                    "entity": gstr(&d, "entity"),
                    "detail": gstr(&d, "detail"),
                    "at": bson_dt_rfc(&d, "at").unwrap_or_default(),
                })
            })
            .filter(|v| term.is_empty() || v.to_string().to_ascii_lowercase().contains(&term))
            .collect();
        let total: usize = if term.is_empty() {
            let fallback = data.len() as i64;
            state
                .db
                .count_idx(&state.db.main_ks, "audit", "tid_1_at_-1__id_-1", encode_str_key(&tid), None, None)
                .await
                .unwrap_or(fallback)
                .max(0) as usize
        } else {
            data.len()
        };
        let page_rows: Vec<Value> = data.into_iter().skip(skip).take(limit as usize).collect();
        return (StatusCode::OK, Json(json!({ "message": format!("{total} activity"), "data": page_rows, "total": total, "page": page, "limit": limit }))).into_response();
    }
    if !RECORD_KINDS.contains(&kind.as_str()) {
        return fail_resp(404, "Unknown module");
    }
    let fetch_lim = if term.is_empty() { Some((skip + limit as usize + 50) as i32) } else { None };
    let rows: Vec<Document> = state
        .db
        .query_idx_docs(&state.db.main_ks, &kind, "tid_1_c_at_-1__id_1", encode_str_key(&tid), None, None, false, false, fetch_lim)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|(d, _)| d)
        .filter(|d| !gbool(d, "is_delete"))
        .collect();
    let names = load_name_maps(&state, &tid, &rows).await;
    let total: usize = if term.is_empty() {
        let fallback = rows.len() as i64;
        state
            .db
            .count_idx(&state.db.main_ks, &kind, "live_1", encode_str_key(&tid), None, None)
            .await
            .unwrap_or(fallback)
            .max(0) as usize
    } else {
        0
    };
    let mut mapped: Vec<Value> = rows
        .iter()
        .map(|d| record_to_json(&kind, d, &names))
        .filter(|v| term.is_empty() || v.to_string().to_ascii_lowercase().contains(&term))
        .collect();
    let actual_total = if term.is_empty() { total.max(mapped.len()) } else { mapped.len() };
    let page_rows: Vec<Value> = if skip >= mapped.len() { Vec::new() } else { mapped.drain(skip..mapped.len().min(skip + limit as usize)).collect() };
    (StatusCode::OK, Json(json!({ "message": format!("{actual_total} {kind}"), "data": page_rows, "total": actual_total, "page": page, "limit": limit }))).into_response()
}

/// PUT /api/root/companies/{tid}/verified
pub async fn set_verified(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(tid): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let (actor, _, _) = match root_unlocked(&state, &headers, Some(Method::PUT)).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    let ver = body.get("verified").and_then(Value::as_bool).unwrap_or(false);
    let Some((_, after, _)) = (match state
        .db
        .update_doc_with(&state.db.main_ks, "companies", &tid, |old| {
            let mut n = old.clone();
            n.remove("ver");
            if ver { n.insert("verified", true); } else { n.remove("verified"); }
            Ok(Some((n, ())))
        })
        .await
    {
        Ok(v) => v,
        Err(e) => {
            tracing::error!("set_verified {tid}: {e:#}");
            return fail_resp(500, "Could not update verified badge");
        }
    }) else {
        return fail_resp(404, "Company not found");
    };
    state.auth.hot_companies.remove(&tid);
    spawn_audit(&state.db, &actor, if ver { "granted verified badge" } else { "removed verified badge" }, "companies", &tid, &gstr(&after, "name"), "PUT", &format!("/api/root/companies/{tid}/verified"), None::<&Value>, Some(&json!({ "verified": ver })));
    ok_val(StatusCode::OK, if ver { "Badge granted" } else { "Badge removed" }, json!({ "verified": ver }))
}

async fn mcx_metal_state_json(state: &AppState, sym: &str) -> Value {
    let expiries_json = active_expiry_items(state, sym).await;
    let doc_opt = state.db.get_doc(&state.db.main_ks, "mcx_expiries", sym).await.ok().flatten().map(|(d, _)| d);
    let exp_doc = state.db.find_mcx_expiry_doc(sym).await.ok();
    let fetched_at = doc_opt.as_ref().and_then(|d| bson_dt_rfc(d, "fetched_at"));
    let changed_at = doc_opt.as_ref().and_then(|d| bson_dt_rfc(d, "u_at"));
    let today = crate::ops::ist_today();
    let removed: Vec<String> = exp_doc
        .as_ref()
        .map(|d| d.removed.iter().filter(|x| x.as_str() >= today.as_str()).cloned().collect())
        .unwrap_or_default();
    let active_dates: Vec<String> = expiries_json
        .iter()
        .filter_map(|v| v.get("expiryDate").and_then(Value::as_str).map(ToString::to_string))
        .collect();
    let chosen = expiries_json
        .iter()
        .find(|v| v.get("default").and_then(Value::as_bool) == Some(true))
        .and_then(|v| v.get("expiryDate").and_then(Value::as_str))
        .unwrap_or("")
        .to_string();
    let def_raw = exp_doc.as_ref().map(|d| d.def.clone()).unwrap_or_default();
    let def = if !def_raw.is_empty() && active_dates.contains(&def_raw) { def_raw } else { String::new() };

    let kept = state.db.count_mcx_docs("mcx_quotes", "sym_1_exp_1_at_-1", sym).await;
    json!({
        "commodity": sym,
        "expiries": expiries_json,
        "removed": removed,
        "default": def,
        "shown": chosen,
        "fetchedAt": fetched_at,
        "changedAt": changed_at,
        "quotes": {},
        "kept": kept,
    })
}

async fn mcx_state_json(state: &AppState) -> Value {
    let (gold, silver) = tokio::join!(
        mcx_metal_state_json(state, "GOLD"),
        mcx_metal_state_json(state, "SILVER"),
    );
    json!({ "gold": gold, "silver": silver, "minimum": 3 })
}

/// GET /api/root/mcx
pub async fn root_mcx(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = root_unlocked(&state, &headers, None).await { return r; }
    ok_val(StatusCode::OK, "MCX expiries", mcx_state_json(&state).await)
}

/// POST /api/root/mcx/refresh
pub async fn root_mcx_refresh(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let (actor, _, _) = match root_unlocked(&state, &headers, Some(Method::POST)).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    if let Err(r) = enforce_rate_limit_named(&actor, "mcx-refresh", 6, 600, &state.redis).await { return r; }
    let (g_res, s_res) = tokio::join!(
        refresh_mcx_expiries(&state, "GOLD"),
        refresh_mcx_expiries(&state, "SILVER"),
    );
    if g_res.is_err() || s_res.is_err() {
        return fail_resp(502, "Moneycontrol did not answer with expiry dates; try again in a few minutes");
    }
    state.db.invalidate_mcx_exp_cache();
    invalidate_mcx_live_cache().await;
    spawn_audit(&state.db, &actor, "fetched MCX expiries", "mcx_expiries", "all", "MCX expiry dates refreshed from Moneycontrol", "POST", "/api/root/mcx/refresh", None::<&Value>, None::<&Value>);
    ok_val(StatusCode::OK, "MCX expiries fetched again", mcx_state_json(&state).await)
}

/// POST /api/root/mcx/expiries
pub async fn root_mcx_add(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let (actor, _, _) = match root_unlocked(&state, &headers, Some(Method::POST)).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    let sym = body.get("commodity").and_then(Value::as_str).unwrap_or("").trim().to_ascii_uppercase();
    let date = body.get("date").or_else(|| body.get("expiryDate")).and_then(Value::as_str).unwrap_or("").trim();
    if (sym != "GOLD" && sym != "SILVER") || !valid_day(date) {
        return fail_resp(400, "Choose GOLD or SILVER and a valid YYYY-MM-DD expiry date");
    }
    let now = bson_now_ms();
    let write_res = match state.db.get_doc(&state.db.main_ks, "mcx_expiries", &sym).await {
        Ok(Some(_)) => state.db.update_doc_with(&state.db.main_ks, "mcx_expiries", &sym, |old| {
            let mut n = old.clone();
            let mut add = n.get_array("add").cloned().unwrap_or_default();
            if !add.iter().any(|x| x.as_str() == Some(date)) { add.push(Bson::String(date.to_string())); }
            let del: Vec<Bson> = n.get_array("del").cloned().unwrap_or_default().into_iter().filter(|x| x.as_str() != Some(date)).collect();
            n.insert("add", add);
            n.insert("del", del);
            n.insert("by", &actor.user_id);
            n.insert("u_at", now);
            Ok(Some((n, ())))
        }).await.map(|_| ()),
        Ok(None) => state.db.insert_doc(&state.db.main_ks, "mcx_expiries", &sym, &doc! {
            "_id": &sym, "add": vec![date], "del": Vec::<String>::new(), "by": &actor.user_id, "u_at": now,
        }).await,
        Err(e) => Err(e),
    };
    if let Err(e) = write_res {
        tracing::error!("root_mcx_add {sym}: {e:#}");
        return fail_resp(500, "Could not add expiry");
    }
    state.db.invalidate_mcx_exp_cache();
    invalidate_mcx_live_cache().await;
    spawn_audit(&state.db, &actor, "changed MCX expiries", "mcx_expiries", &sym, &format!("Added {date}"), "POST", "/api/root/mcx/expiries", None::<&Value>, None::<&Value>);
    ok_val(StatusCode::OK, "Expiry added", mcx_state_json(&state).await)
}

/// DELETE /api/root/mcx/expiries/{commodity}/{date}
pub async fn root_mcx_remove(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath((commodity, date)): AxPath<(String, String)>,
) -> Response {
    let (actor, _, _) = match root_unlocked(&state, &headers, Some(Method::DELETE)).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    let sym = commodity.trim().to_ascii_uppercase();
    if (sym != "GOLD" && sym != "SILVER") || !valid_day(&date) {
        return fail_resp(400, "Invalid commodity or date");
    }
    let now = bson_now_ms();
    let write_res = match state.db.get_doc(&state.db.main_ks, "mcx_expiries", &sym).await {
        Ok(Some(_)) => state.db.update_doc_with(&state.db.main_ks, "mcx_expiries", &sym, |old| {
            let mut n = old.clone();
            let mut del = n.get_array("del").cloned().unwrap_or_default();
            if !del.iter().any(|x| x.as_str() == Some(date.as_str())) { del.push(Bson::String(date.clone())); }
            let add: Vec<Bson> = n.get_array("add").cloned().unwrap_or_default().into_iter().filter(|x| x.as_str() != Some(date.as_str())).collect();
            n.insert("del", del);
            n.insert("add", add);
            if gstr(&n, "def") == date { n.remove("def"); }
            n.insert("by", &actor.user_id);
            n.insert("u_at", now);
            Ok(Some((n, ())))
        }).await.map(|_| ()),
        Ok(None) => state.db.insert_doc(&state.db.main_ks, "mcx_expiries", &sym, &doc! {
            "_id": &sym, "del": vec![&date], "add": Vec::<String>::new(), "by": &actor.user_id, "u_at": now,
        }).await,
        Err(e) => Err(e),
    };
    if let Err(e) = write_res {
        tracing::error!("root_mcx_remove {sym}: {e:#}");
        return fail_resp(500, "Could not remove expiry");
    }
    state.db.invalidate_mcx_exp_cache();
    invalidate_mcx_live_cache().await;
    spawn_audit(&state.db, &actor, "changed MCX expiries", "mcx_expiries", &sym, &format!("Removed {date}"), "DELETE", &format!("/api/root/mcx/expiries/{sym}/{date}"), None::<&Value>, None::<&Value>);
    ok_val(StatusCode::OK, "Expiry removed", mcx_state_json(&state).await)
}

/// PUT /api/root/mcx/default
pub async fn root_mcx_default(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let (actor, _, _) = match root_unlocked(&state, &headers, Some(Method::PUT)).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    let sym = body.get("commodity").and_then(Value::as_str).unwrap_or("").trim().to_ascii_uppercase();
    let date = body.get("expiryDate").or_else(|| body.get("date")).and_then(Value::as_str).unwrap_or("").trim();
    if sym != "GOLD" && sym != "SILVER" {
        return fail_resp(400, "Choose GOLD or SILVER");
    }
    if !date.is_empty() && !valid_day(date) {
        return fail_resp(400, "Enter the expiry date as YYYY-MM-DD");
    }
    if !date.is_empty() {
        let items = active_expiry_items(&state, &sym).await;
        if !items.iter().any(|x| x.get("expiryDate").and_then(Value::as_str) == Some(date)) {
            return fail_resp(422, "Add that expiry date first; only an active one can be the default");
        }
    }
    let now = bson_now_ms();
    let write_res = match state.db.get_doc(&state.db.main_ks, "mcx_expiries", &sym).await {
        Ok(Some(_)) => state.db.update_doc_with(&state.db.main_ks, "mcx_expiries", &sym, |old| {
            let mut n = old.clone();
            set_s(&mut n, "def", date);
            n.insert("by", &actor.user_id);
            n.insert("u_at", now);
            Ok(Some((n, ())))
        }).await.map(|_| ()),
        Ok(None) => {
            let mut d = doc! { "_id": &sym, "by": &actor.user_id, "u_at": now };
            set_s(&mut d, "def", date);
            state.db.insert_doc(&state.db.main_ks, "mcx_expiries", &sym, &d).await
        }
        Err(e) => Err(e),
    };
    if let Err(e) = write_res {
        tracing::error!("root_mcx_default {sym}: {e:#}");
        return fail_resp(500, "Could not update default contract");
    }
    state.db.invalidate_mcx_exp_cache();
    invalidate_mcx_live_cache().await;
    spawn_audit(&state.db, &actor, "changed MCX expiries", "mcx_expiries", &sym, if date.is_empty() { "default nearest" } else { date }, "PUT", "/api/root/mcx/default", None::<&Value>, None::<&Value>);
    ok_val(StatusCode::OK, "Default contract updated", mcx_state_json(&state).await)
}
