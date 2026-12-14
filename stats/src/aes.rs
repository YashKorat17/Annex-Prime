use std::sync::Arc;

use axum::extract::{Path as AxPath, Query, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::Response;
use axum::Json;
use bson::{doc, Document};
use rustc_hash::FxHashMap;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::auth::{
    authenticate_actor, enforce_csrf, enforce_plan, enforce_rate_limit_named, fail_resp,
    require_read, require_write,
};
use crate::docdb::encode_str_key;
use crate::handlers::AppState;
use crate::ops::{bson_now_ms, create_notice, ok_val, spawn_audit};
use crate::records_ext::{bson_dt_rfc, gbool, gdt_ms, gstr, load_name_maps, record_to_json};

const AES_KINDS: &[&str] = &["invoices", "orders", "payments"];

fn shared_company_json(co: &Document) -> Value {
    json!({
        "id": gstr(co, "_id"),
        "name": gstr(co, "name"),
        "username": gstr(co, "uname"),
        "gstin": gstr(co, "gstin"),
        "phone": gstr(co, "phone"),
        "city": gstr(co, "city"),
        "state": gstr(co, "state"),
        "logoImage": gstr(co, "logo_img"),
        "verified": gbool(co, "ver"),
    })
}

async fn find_aes_company_by_query(state: &AppState, uname: &str, gstin: &str) -> Option<Document> {
    if !uname.is_empty() {
        let u = uname.trim().to_ascii_lowercase();
        if let Ok(Some((co, _))) = state
            .db
            .find_one_unique(&state.db.main_ks, "companies", "uname_1", &encode_str_key(&u))
            .await
        {
            return Some(co);
        }
    }
    if !gstin.is_empty() {
        let g = gstin.trim().to_ascii_uppercase();
        if let Ok(Some((co, _))) = state
            .db
            .find_one_unique(&state.db.main_ks, "companies", "gstin_1", &encode_str_key(&g))
            .await
        {
            return Some(co);
        }
    }
    None
}

async fn find_aes_record(state: &AppState, tid: &str, id: &str) -> Result<(String, Document, bool), Response> {
    for &kind in AES_KINDS {
        if let Some((d, _)) = state.db.get_doc(&state.db.main_ks, kind, id).await.ok().flatten() {
            if gbool(&d, "is_delete") {
                continue;
            }
            let own_tid = gstr(&d, "tid");
            let to_tid = gstr(&d, "aes_to");
            if own_tid != tid && to_tid != tid {
                continue;
            }
            if to_tid.is_empty() {
                return Err(fail_resp(422, "This was not sent on AES"));
            }
            return Ok((kind.to_string(), d, own_tid == tid));
        }
    }
    Err(fail_resp(422, "This was withdrawn by the business that sent it"))
}

#[derive(Deserialize)]
pub struct AesQuery {
    pub kind: Option<String>,
    pub limit: Option<i64>,
}

/// GET /api/aes
pub async fn list_aes(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<AesQuery>,
) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await { return r; }
    if let Err(r) = enforce_plan(&actor, "aes", &state.db, &state.redis, &state.auth).await { return r; }
    if let Err(r) = require_read(&actor, "invoices") { return r; }
    let limit = q.limit.unwrap_or(crate::records_ext::DEFAULT_LIST_LIMIT).clamp(1, crate::records_ext::MAX_LIST_LIMIT) as usize;
    let tid = &actor.tenant_id;
    let kinds_list: Vec<&'static str> = match q.kind.as_deref() {
        Some(k) if AES_KINDS.contains(&k) => AES_KINDS.iter().copied().filter(|&x| x == k).collect(),
        _ => AES_KINDS.to_vec(),
    };

    let mut received: Vec<(String, Document)> = Vec::new();
    let mut co_cache: FxHashMap<String, Value> = FxHashMap::default();
    for k in kinds_list {
        let rows = state
            .db
            .query_idx_docs(
                &state.db.main_ks,
                k,
                "aes_to_1_aes_at_-1__id_1",
                encode_str_key(tid),
                None,
                None,
                false,
                false,
                Some(limit as i32),
            )
            .await
            .unwrap_or_default();
        for (d, _) in rows {
            if !gbool(&d, "is_delete") {
                let from = gstr(&d, "tid");
                if !from.is_empty() && !co_cache.contains_key(&from) {
                    if let Some((co, _)) = state.db.get_doc(&state.db.main_ks, "companies", &from).await.ok().flatten() {
                        co_cache.insert(from, shared_company_json(&co));
                    }
                }
                received.push((k.to_string(), d));
            }
        }
    }
    received.sort_by(|a, b| gdt_ms(&b.1, "aes_at").cmp(&gdt_ms(&a.1, "aes_at")));
    received.truncate(limit);

    let mut items = Vec::with_capacity(received.len());
    for (k, d) in received {
        let from_tid = gstr(&d, "tid");
        let names = load_name_maps(&state, &from_tid, std::slice::from_ref(&d)).await;
        let mut v = record_to_json(&k, &d, &names);
        if let Some(m) = v.as_object_mut() {
            m.insert("kind".into(), json!(k));
            if let Some(from_co) = co_cache.get(&from_tid) {
                m.insert("fromCompany".into(), from_co.clone());
            }
            if let Ok(acc) = d.get_document("aes_accept") {
                m.insert(
                    "aesAccept".into(),
                    json!({
                        "at": bson_dt_rfc(acc, "at"),
                        "byName": gstr(acc, "by_n"),
                        "sign": gstr(acc, "sign"),
                        "undoBy": gstr(acc, "undo_by"),
                        "undoByName": gstr(acc, "undo_n"),
                        "undoAt": bson_dt_rfc(acc, "undo_at"),
                    }),
                );
            }
        }
        items.push(v);
    }
    ok_val(StatusCode::OK, &format!("{} AES items", items.len()), items)
}

#[derive(Deserialize)]
pub struct FindAesQuery {
    pub q: Option<String>,
    pub username: Option<String>,
    pub gstin: Option<String>,
}

/// GET /api/aes/find
pub async fn find_aes(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<FindAesQuery>,
) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_rate_limit_named(&actor, "aes-find", 60, 3600, &state.redis).await { return r; }
    if let Err(r) = enforce_plan(&actor, "aes", &state.db, &state.redis, &state.auth).await { return r; }
    let raw = q.q.unwrap_or_default().trim().to_string();
    let uname = q.username.unwrap_or_else(|| raw.clone());
    let gstin = q.gstin.unwrap_or_else(|| raw.clone());
    if uname.is_empty() && gstin.is_empty() {
        return fail_resp(400, "Enter a username or GSTIN");
    }
    let Some(co) = find_aes_company_by_query(&state, &uname, &gstin).await else {
        return fail_resp(404, "No business found on AnnexOne with that username or GSTIN");
    };
    if gstr(&co, "_id") == actor.tenant_id {
        return fail_resp(400, "That is your own company");
    }
    ok_val(StatusCode::OK, "Business found", shared_company_json(&co))
}

/// GET /api/aes/matches
pub async fn list_matches(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await { return r; }
    if let Err(r) = enforce_plan(&actor, "aes", &state.db, &state.redis, &state.auth).await { return r; }
    if let Err(r) = require_read(&actor, "customers") { return r; }
    let tid = &actor.tenant_id;
    let Some((my_co, _)) = state.db.get_doc(&state.db.main_ks, "companies", tid).await.ok().flatten() else {
        return fail_resp(404, "Company not found");
    };
    let my_gstin = gstr(&my_co, "gstin");
    let my_uname = gstr(&my_co, "uname");
    let mut matches: Vec<Value> = Vec::new();
    let mut seen = FxHashMap::default();
    if !my_gstin.is_empty() {
        let rows = state
            .db
            .query_idx_docs(&state.db.main_ks, "customers", "gstin_1", encode_str_key(&my_gstin), None, None, false, false, Some(50))
            .await
            .unwrap_or_default();
        for (d, _) in rows {
            let from = gstr(&d, "tid");
            if from == *tid || gbool(&d, "is_delete") || gbool(&d, "aes_no") || seen.contains_key(&from) {
                continue;
            }
            if let Some((co, _)) = state.db.get_doc(&state.db.main_ks, "companies", &from).await.ok().flatten() {
                seen.insert(from.clone(), true);
                matches.push(json!({ "customerId": gstr(&d, "_id"), "company": shared_company_json(&co) }));
            }
        }
    }
    if !my_uname.is_empty() {
        let rows = state
            .db
            .query_idx_docs(&state.db.main_ks, "customers", "uname_1", encode_str_key(&my_uname), None, None, false, false, Some(50))
            .await
            .unwrap_or_default();
        for (d, _) in rows {
            let from = gstr(&d, "tid");
            if from == *tid || gbool(&d, "is_delete") || gbool(&d, "aes_no") || seen.contains_key(&from) {
                continue;
            }
            if let Some((co, _)) = state.db.get_doc(&state.db.main_ks, "companies", &from).await.ok().flatten() {
                seen.insert(from.clone(), true);
                matches.push(json!({ "customerId": gstr(&d, "_id"), "company": shared_company_json(&co) }));
            }
        }
    }
    ok_val(StatusCode::OK, &format!("{} matches", matches.len()), matches)
}

/// POST /api/aes/matches
pub async fn decide_match(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_plan(&actor, "aes", &state.db, &state.redis, &state.auth).await { return r; }
    if let Err(r) = require_write(&actor, "customers") { return r; }
    let cus_id = body.get("customerId").and_then(Value::as_str).unwrap_or("").trim();
    let allow = body.get("allow").and_then(Value::as_bool).unwrap_or(false);
    if cus_id.is_empty() {
        return fail_resp(400, "Select a match to update");
    }
    let _ = state
        .db
        .update_doc_with(&state.db.main_ks, "customers", cus_id, |old| {
            if gstr(old, "tid") != actor.tenant_id {
                return Ok(None);
            }
            let mut n = old.clone();
            n.insert("aes_no", !allow);
            n.insert("u_at", bson_now_ms());
            Ok(Some((n, ())))
        })
        .await;
    state.redis.publish_changed(&actor.tenant_id, "aes", "", false);
    ok_val(StatusCode::OK, if allow { "Connection accepted" } else { "Connection declined" }, Value::Null)
}

/// POST /api/aes/added/{id}
pub async fn mark_added(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(id): AxPath<String>,
) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_plan(&actor, "aes", &state.db, &state.redis, &state.auth).await { return r; }
    if let Err(r) = require_write(&actor, "invoices") { return r; }
    let (kind, _, mine) = match find_aes_record(&state, &actor.tenant_id, &id).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    if mine {
        return fail_resp(403, "Only the business it was sent to marks it added");
    }
    let now = bson_now_ms();
    let _ = state
        .db
        .update_doc_with(&state.db.main_ks, &kind, &id, |old| {
            let mut n = old.clone();
            n.insert("aes_added", now);
            Ok(Some((n, ())))
        })
        .await;
    state.redis.publish_changed(&actor.tenant_id, "aes", "", false);
    ok_val(StatusCode::OK, "Marked added", Value::Null)
}

async fn valid_company_image(state: &AppState, tid: &str, img_id: &str) -> bool {
    state
        .db
        .get_doc(&state.db.files_ks, "images", img_id)
        .await
        .ok()
        .flatten()
        .is_some_and(|(d, _)| gstr(&d, "tid") == tid)
}

/// POST /api/aes/accept/{id}
pub async fn accept_aes(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(id): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "aes-accept", 120, 60, &state.redis).await { return r; }
    if let Err(r) = enforce_plan(&actor, "aes", &state.db, &state.redis, &state.auth).await { return r; }
    if let Err(r) = require_write(&actor, "invoices") { return r; }
    let (kind, rec, mine) = match find_aes_record(&state, &actor.tenant_id, &id).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    if mine || gstr(&rec, "aes_to") != actor.tenant_id {
        return fail_resp(403, "Only the business it was sent to accepts it");
    }
    if let Ok(acc) = rec.get_document("aes_accept") {
        return fail_resp(409, &format!("Already accepted by {}", gstr(acc, "by_n")));
    }
    let sign = body.get("sign").and_then(Value::as_str).unwrap_or("").trim();
    let aes_mode = state
        .db
        .get_doc(&state.db.main_ks, "companies", &actor.tenant_id)
        .await
        .ok()
        .flatten()
        .and_then(|(c, _)| c.get_document("set").ok().map(|s| gstr(s, "aes_acc")))
        .unwrap_or_default();
    if aes_mode == "sign" && sign.is_empty() {
        return fail_resp(400, "Sign to accept: your business accepts with a signature");
    }
    if !sign.is_empty() && !valid_company_image(&state, &actor.tenant_id, sign).await {
        return fail_resp(400, "Select a signature saved in this company");
    }
    let now = bson_now_ms();
    let mut acc = doc! { "at": now, "by": &actor.user_id, "by_n": &actor.name };
    if !sign.is_empty() {
        acc.insert("sign", sign);
    }
    let res = state
        .db
        .update_doc_with(&state.db.main_ks, &kind, &id, |old| {
            if gstr(old, "aes_to") != actor.tenant_id || old.contains_key("aes_accept") {
                return Ok(None);
            }
            let mut n = old.clone();
            n.insert("aes_accept", acc.clone());
            Ok(Some((n, ())))
        })
        .await;
    if !matches!(res, Ok(Some(_))) {
        return fail_resp(409, "It changed meanwhile; reload and try again");
    }
    let sender = gstr(&rec, "tid");
    let code = gstr(&rec, "code");
    let txt = format!("{} accepted {code}{}", actor.name, if sign.is_empty() { "" } else { " with a signature" });
    create_notice(&state.db, &sender, "aes", &txt, &format!("/{kind}/{id}"), &actor.name, &code).await;
    state.redis.publish_changed(&sender, "records", "", false);
    state.redis.publish_changed(&actor.tenant_id, "records", "", false);
    let out = json!({ "at": bson_dt_rfc(&acc, "at"), "byName": actor.name, "sign": sign });
    spawn_audit(&state.db, &actor, "accepted on AES", &kind, &id, &code, "POST", &format!("/api/aes/accept/{id}"), None::<&Value>, Some(&out));
    ok_val(StatusCode::OK, &format!("Accepted {code}"), out)
}

/// POST /api/aes/unaccept/{id}
pub async fn unaccept_aes(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(id): AxPath<String>,
) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "aes-accept", 120, 60, &state.redis).await { return r; }
    if let Err(r) = enforce_plan(&actor, "aes", &state.db, &state.redis, &state.auth).await { return r; }
    if let Err(r) = require_write(&actor, "invoices") { return r; }
    let (kind, rec, _) = match find_aes_record(&state, &actor.tenant_id, &id).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    let code = gstr(&rec, "code");
    let Ok(acc) = rec.get_document("aes_accept") else {
        return fail_resp(409, &format!("{code} is not accepted"));
    };
    let undo_by = gstr(acc, "undo_by");
    if undo_by == actor.tenant_id {
        return fail_resp(409, "You asked already: the other business approves it");
    }
    let sender = gstr(&rec, "tid");
    let receiver = gstr(&rec, "aes_to");
    let other = if actor.tenant_id == receiver { sender.clone() } else { receiver.clone() };
    let link = if other == sender { format!("/{kind}/{id}") } else { format!("/aes/{id}") };

    if undo_by.is_empty() {
        let now = bson_now_ms();
        let _ = state
            .db
            .update_doc_with(&state.db.main_ks, &kind, &id, |old| {
                let mut n = old.clone();
                if let Ok(a) = n.get_document_mut("aes_accept") {
                    a.insert("undo_by", &actor.tenant_id);
                    a.insert("undo_n", &actor.name);
                    a.insert("undo_at", now);
                }
                Ok(Some((n, ())))
            })
            .await;
        create_notice(&state.db, &other, "aes", &format!("{} asks to take back the acceptance of {code}: approve it on AES", actor.name), &link, &actor.name, &code).await;
        state.redis.publish_changed(&sender, "records", "", false);
        state.redis.publish_changed(&receiver, "records", "", false);
        ok_val(StatusCode::OK, "Asked: the other business approves it to take the acceptance back", Value::Null)
    } else {
        let _ = state
            .db
            .update_doc_with(&state.db.main_ks, &kind, &id, |old| {
                let mut n = old.clone();
                n.remove("aes_accept");
                Ok(Some((n, ())))
            })
            .await;
        create_notice(&state.db, &other, "aes", &format!("{} approved: {code} is no longer accepted", actor.name), &link, &actor.name, &code).await;
        state.redis.publish_changed(&sender, "records", "", false);
        state.redis.publish_changed(&receiver, "records", "", false);
        ok_val(StatusCode::OK, &format!("{code} is no longer accepted"), Value::Null)
    }
}

/// DELETE /api/aes/unaccept/{id}
pub async fn keep_accepted(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(id): AxPath<String>,
) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_csrf(&Method::DELETE, &headers, &actor) { return r; }
    if let Err(r) = enforce_plan(&actor, "aes", &state.db, &state.redis, &state.auth).await { return r; }
    if let Err(r) = require_write(&actor, "invoices") { return r; }
    let (kind, rec, _) = match find_aes_record(&state, &actor.tenant_id, &id).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    let code = gstr(&rec, "code");
    let undo_by = rec.get_document("aes_accept").ok().map(|a| gstr(a, "undo_by")).unwrap_or_default();
    if undo_by.is_empty() {
        return fail_resp(409, "Nobody asked to take it back");
    }
    let _ = state
        .db
        .update_doc_with(&state.db.main_ks, &kind, &id, |old| {
            let mut n = old.clone();
            if let Ok(a) = n.get_document_mut("aes_accept") {
                a.remove("undo_by");
                a.remove("undo_n");
                a.remove("undo_at");
            }
            Ok(Some((n, ())))
        })
        .await;
    if undo_by != actor.tenant_id {
        let sender = gstr(&rec, "tid");
        let link = if undo_by == sender { format!("/{kind}/{id}") } else { format!("/aes/{id}") };
        create_notice(&state.db, &undo_by, "aes", &format!("{} kept {code} accepted", actor.name), &link, &actor.name, &code).await;
    }
    ok_val(StatusCode::OK, &format!("{code} stays accepted"), Value::Null)
}

#[derive(Deserialize)]
pub struct NoticesQuery {
    pub archived: Option<bool>,
    pub limit: Option<i64>,
}

/// GET /api/notices
pub async fn list_notices(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<NoticesQuery>,
) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await { return r; }
    let limit = q.limit.unwrap_or(crate::records_ext::DEFAULT_LIST_LIMIT).clamp(1, crate::records_ext::MAX_LIST_LIMIT) as usize;
    let archived = q.archived.unwrap_or(false);
    let rows = state
        .db
        .query_idx_docs(
            &state.db.main_ks,
            "notices",
            "tid_1_at_-1__id_1",
            encode_str_key(&actor.tenant_id),
            None,
            None,
            false,
            false,
            Some(200),
        )
        .await
        .unwrap_or_default();
    let mut out = Vec::new();
    let mut unread = 0i64;
    for (d, _) in rows {
        let is_arch = gbool(&d, "arch");
        if !is_arch && !gbool(&d, "read") {
            unread += 1;
        }
        if is_arch != archived || out.len() >= limit {
            continue;
        }
        out.push(json!({
            "id": gstr(&d, "_id"),
            "kind": gstr(&d, "kind"),
            "text": gstr(&d, "text"),
            "link": gstr(&d, "link"),
            "from": gstr(&d, "from"),
            "ref": gstr(&d, "ref"),
            "read": gbool(&d, "read"),
            "archived": is_arch,
            "at": bson_dt_rfc(&d, "at"),
        }));
    }
    ok_val(StatusCode::OK, "Notices", json!({ "items": out, "unread": unread }))
}

/// POST /api/notices/read
pub async fn read_notices(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    let ids: Vec<String> = body
        .get("ids")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(ToString::to_string).collect())
        .unwrap_or_default();
    let all = body.get("all").and_then(Value::as_bool).unwrap_or(ids.is_empty());
    let rows = state
        .db
        .find_docs_by_tid(&state.db.main_ks, "notices", &actor.tenant_id)
        .await
        .unwrap_or_default();
    for (d, _) in rows {
        let id = gstr(&d, "_id");
        if gbool(&d, "read") { continue; }
        if all || ids.contains(&id) {
            let _ = state
                .db
                .update_doc_with(&state.db.main_ks, "notices", &id, |old| {
                    let mut n = old.clone();
                    n.insert("read", true);
                    Ok(Some((n, ())))
                })
                .await;
        }
    }
    state.redis.publish_changed(&actor.tenant_id, "notices", "", false);
    ok_val(StatusCode::OK, "Marked read", Value::Null)
}

/// POST /api/notices/archive
pub async fn archive_notices(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    let ids: Vec<String> = body
        .get("ids")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(ToString::to_string).collect())
        .unwrap_or_default();
    let all = body.get("all").and_then(Value::as_bool).unwrap_or(false);
    let restore = body.get("restore").and_then(Value::as_bool).unwrap_or(false);
    let rows = state
        .db
        .find_docs_by_tid(&state.db.main_ks, "notices", &actor.tenant_id)
        .await
        .unwrap_or_default();
    for (d, _) in rows {
        let id = gstr(&d, "_id");
        if all || ids.contains(&id) {
            let _ = state
                .db
                .update_doc_with(&state.db.main_ks, "notices", &id, |old| {
                    let mut n = old.clone();
                    n.insert("arch", !restore);
                    if !restore { n.insert("read", true); }
                    Ok(Some((n, ())))
                })
                .await;
        }
    }
    state.redis.publish_changed(&actor.tenant_id, "notices", "", false);
    ok_val(StatusCode::OK, if restore { "Restored" } else { "Archived" }, Value::Null)
}
