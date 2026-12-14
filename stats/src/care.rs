use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::Response;
use axum::Json;
use bson::{doc, Bson, DateTime as BsonDateTime, Document};
use chrono::{DateTime, Utc};
use dashmap::DashMap;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

static SAFETY_CACHE: LazyLock<DashMap<String, ((i64, i64), Instant)>> = LazyLock::new(DashMap::new);

fn invalidate_safety_cache(tid: &str) {
    SAFETY_CACHE.remove(tid);
}

use crate::auth::{
    authenticate_actor, enforce_csrf, enforce_plan, enforce_public_rate_limit,
    enforce_rate_limit_named, fail_resp, load_company, require_write, AuthedActor,
};
use crate::docdb::{encode_str_key, DocDb};
use crate::handlers::AppState;
use crate::ops::{
    bson_now_ms, code_of, create_notice, new_token, new_uuid, ok_val, send_mail, spawn_audit,
    title_words, valid_email, valid_phone, AppErr,
};

const CARE_TOPICS: &[&str] = &["bill", "order", "payment", "account", "fraud", "privacy", "other"];
const SAFETY_TOPICS: &[&str] = &["fraud", "privacy"];
const PROBLEM_TOPICS: &[&str] = &["bug", "data", "slow", "print", "account", "plan", "idea", "other"];
const MAX_MESSAGES: usize = 100;

#[inline]
fn is_hex_32(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

#[inline]
fn short_text(s: &str, max_chars: usize) -> String {
    let flat = s.split_whitespace().collect::<Vec<_>>().join(" ");
    flat.chars().take(max_chars).collect()
}

fn dt_rfc3339(d: &Document, k: &str) -> String {
    d.get_datetime(k)
        .ok()
        .and_then(|dt| DateTime::<Utc>::from_timestamp_millis(dt.timestamp_millis()))
        .map(|dt| dt.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
        .unwrap_or_default()
}

#[derive(Clone, Debug, Serialize)]
struct TicketMsgJson {
    id: String,
    from: String,
    by: String,
    text: String,
    at: String,
}

fn decode_msgs(d: &Document) -> Vec<TicketMsgJson> {
    d.get_array("msgs")
        .ok()
        .map(|arr| {
            arr.iter()
                .filter_map(Bson::as_document)
                .map(|m| TicketMsgJson {
                    id: m.get_str("id").unwrap_or_default().into(),
                    from: m.get_str("from").unwrap_or_default().into(),
                    by: m.get_str("by").unwrap_or_default().into(),
                    text: m.get_str("text").unwrap_or_default().into(),
                    at: dt_rfc3339(m, "at"),
                })
                .collect()
        })
        .unwrap_or_default()
}

fn ticket_to_json(d: &Document) -> Value {
    json!({
        "id": d.get_str("_id").unwrap_or_default(),
        "code": d.get_str("code").unwrap_or_default(),
        "topic": d.get_str("topic").unwrap_or_default(),
        "status": d.get_str("status").unwrap_or_default(),
        "name": d.get_str("name").unwrap_or_default(),
        "phone": d.get_str("phone").unwrap_or_default(),
        "email": d.get_str("email").unwrap_or_default(),
        "messages": decode_msgs(d),
        "createdAt": dt_rfc3339(d, "c_at"),
        "updatedAt": dt_rfc3339(d, "u_at"),
    })
}

pub(crate) fn problem_to_json(d: &Document) -> Value {
    json!({
        "id": d.get_str("_id").unwrap_or_default(),
        "code": d.get_str("code").unwrap_or_default(),
        "topic": d.get_str("topic").unwrap_or_default(),
        "status": d.get_str("status").unwrap_or_default(),
        "by": d.get_str("by").unwrap_or_default(),
        "email": d.get_str("email").unwrap_or_default(),
        "company": d.get_str("co").unwrap_or_default(),
        "slug": d.get_str("slug").unwrap_or_default(),
        "page": d.get_str("page").unwrap_or_default(),
        "device": d.get_str("dev_n").unwrap_or_default(),
        "version": d.get_str("ver").unwrap_or_default(),
        "messages": decode_msgs(d),
        "createdAt": dt_rfc3339(d, "c_at"),
        "updatedAt": dt_rfc3339(d, "u_at"),
    })
}

fn public_ticket_json(d: &Document, seller: &str) -> Value {
    json!({
        "code": d.get_str("code").unwrap_or_default(),
        "topic": d.get_str("topic").unwrap_or_default(),
        "status": d.get_str("status").unwrap_or_default(),
        "name": d.get_str("name").unwrap_or_default(),
        "messages": decode_msgs(d),
        "seller": seller,
        "createdAt": dt_rfc3339(d, "c_at"),
    })
}

fn public_url(state: &AppState) -> &str {
    state.cfg.origins.first().map(String::as_str).unwrap_or("https://one.anxme.in")
}

fn device_name(ua: &str) -> String {
    let low = ua.to_ascii_lowercase();
    let browser = if low.contains("edg/") { "Edge" }
        else if low.contains("opr/") || low.contains("opera") { "Opera" }
        else if low.contains("chrome/") { "Chrome" }
        else if low.contains("firefox/") { "Firefox" }
        else if low.contains("safari/") { "Safari" }
        else { "Browser" };
    let os = if low.contains("android") { "Android" }
        else if low.contains("iphone") { "iPhone" }
        else if low.contains("ipad") { "iPad" }
        else if low.contains("windows") { "Windows" }
        else if low.contains("mac os") { "Mac" }
        else if low.contains("linux") { "Linux" }
        else { "" };
    if os.is_empty() { browser.into() } else { format!("{browser} on {os}") }
}

async fn find_ticket_by_track(db: &DocDb, track: &str) -> Result<Option<(Document, i64)>, AppErr> {
    if !is_hex_32(track) {
        return Ok(None);
    }
    Ok(db.find_one_unique(&db.main_ks, "tickets", "trk_1", &encode_str_key(track)).await?)
}

async fn find_root_tid(db: &DocDb) -> Option<String> {
    let docs = db.query_idx_docs(&db.main_ks, "users", "root_1", vec![9u8, 1u8], None, None, false, false, Some(1)).await.ok()?;
    docs.into_iter().next().and_then(|(d, _)| d.get_str("tid").ok().map(String::from))
}

#[derive(Deserialize)]
pub struct OpenTicketBody {
    #[serde(default)] pub company: String,
    #[serde(default)] pub link: String,
    #[serde(default)] pub topic: String,
    #[serde(default)] pub name: String,
    #[serde(default)] pub phone: String,
    #[serde(default)] pub email: String,
    #[serde(default)] pub text: String,
}

#[derive(Deserialize)]
pub struct CheckLinkBody {
    #[serde(default)] pub link: String,
}

fn extract_link_token_and_host(raw: &str) -> (Option<String>, String) {
    let s = raw.trim();
    if s.is_empty() {
        return (None, String::new());
    }
    if let Some(after_scheme) = s.strip_prefix("https://").or_else(|| s.strip_prefix("http://")) {
        let (host_port, path_q) = after_scheme.split_once('/').unwrap_or((after_scheme, ""));
        let host = host_port.split(':').next().unwrap_or(host_port).trim().to_ascii_lowercase();
        return (Some(host), format!("/{path_q}"));
    }
    (None, s.to_string())
}

fn host_is_ours(host: &str, cfg: &crate::config::Config, req_host: &str) -> bool {
    if host.is_empty() {
        return true;
    }
    let req_h = req_host.split(':').next().unwrap_or(req_host).trim().to_ascii_lowercase();
    if !req_h.is_empty() && host == req_h {
        return true;
    }
    if !cfg.domain.is_empty() && (host == cfg.domain || host.ends_with(&format!(".{}", cfg.domain))) {
        return true;
    }
    cfg.origins.iter().any(|o| {
        let h = o
            .strip_prefix("https://")
            .or_else(|| o.strip_prefix("http://"))
            .unwrap_or(o)
            .split('/')
            .next()
            .unwrap_or("")
            .split(':')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        !h.is_empty() && host == h
    })
}

fn token_from_path(path: &str) -> (&'static str, &str) {
    let p = path.split(['?', '#']).next().unwrap_or(path).trim();
    for (kind, pfx) in [
        ("pay", "/pay/"),
        ("share", "/share/"),
        ("any", "/s/"),
        ("any", "/c/"),
    ] {
        if let Some(rest) = p.strip_prefix(pfx) {
            let tok = rest.split('/').next().unwrap_or("").trim();
            if !tok.is_empty() {
                return (kind, tok);
            }
        }
    }
    ("any", p.trim_matches('/'))
}

async fn seller_summary(db: &DocDb, tid: &str) -> Option<Value> {
    let (co, _) = db.get_doc(&db.main_ks, "companies", tid).await.ok().flatten()?;
    Some(json!({
        "name": co.get_str("name").unwrap_or_default(),
        "city": co.get_str("city").unwrap_or_default(),
        "state": co.get_str("state").unwrap_or_default(),
        "gstin": co.get_str("gstin").unwrap_or_default(),
    }))
}

/// POST /api/public/care/check
pub async fn check_link(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<CheckLinkBody>,
) -> Response {
    if let Err(r) = enforce_public_rate_limit(&headers, "public", 600, 60, &state.redis).await {
        return r;
    }
    let raw = body.link.trim();
    if raw.is_empty() || raw.chars().count() > 500 {
        return fail_resp(400, "Paste a link to check");
    }
    let (opt_host, path) = extract_link_token_and_host(raw);
    let req_host = headers.get("host").and_then(|v| v.to_str().ok()).unwrap_or("");
    if let Some(host) = opt_host {
        if !host_is_ours(&host, &state.cfg, req_host) {
            return ok_val(StatusCode::OK, "Checked", json!({ "state": "other-site", "host": host }));
        }
    }
    let (hint, tok) = token_from_path(&path);
    if tok.is_empty() || tok.len() > 128 {
        return ok_val(StatusCode::OK, "Checked", json!({ "state": "unknown" }));
    }
    let now_ms = Utc::now().timestamp_millis();

    if hint != "share" {
        if let Ok(Some((doc, _))) = state.db.find_one_unique(&state.db.main_ks, "pay_links", "tok_1", &encode_str_key(tok)).await {
            let st = doc.get_str("st").unwrap_or("open");
            let exp = doc.get_datetime("exp").ok().map(|d| d.timestamp_millis());
            let link_state = if st == "cancelled" {
                "paused"
            } else if exp.is_some_and(|e| e <= now_ms) && st != "paid" {
                "expired"
            } else {
                "active"
            };
            let tid = doc.get_str("tid").unwrap_or_default();
            let seller = seller_summary(&state.db, tid).await;
            let mut out = json!({ "state": link_state, "type": "payment" });
            if let Some(m) = out.as_object_mut() {
                let exp_iso = dt_rfc3339(&doc, "exp");
                if !exp_iso.is_empty() { m.insert("expiresAt".into(), json!(exp_iso)); }
                if let Some(s) = seller { m.insert("seller".into(), s); }
            }
            return ok_val(StatusCode::OK, "Checked", out);
        }
    }

    if hint != "pay" {
        if let Ok(Some((doc, _))) = state.db.find_one_unique(&state.db.files_ks, "storage_items", "share_tok_1", &encode_str_key(tok)).await {
            let exp = doc.get_datetime("share_exp").ok().map(|d| d.timestamp_millis());
            let link_state = if exp.is_some_and(|e| e <= now_ms) { "expired" } else { "active" };
            let tid = doc.get_str("tid").unwrap_or_default();
            let seller = seller_summary(&state.db, tid).await;
            let mut out = json!({ "state": link_state, "type": "share" });
            if let Some(m) = out.as_object_mut() {
                let exp_iso = dt_rfc3339(&doc, "share_exp");
                if !exp_iso.is_empty() { m.insert("expiresAt".into(), json!(exp_iso)); }
                if let Some(s) = seller { m.insert("seller".into(), s); }
            }
            return ok_val(StatusCode::OK, "Checked", out);
        }
    }

    ok_val(StatusCode::OK, "Checked", json!({ "state": "unknown" }))
}

#[derive(Deserialize)]
pub struct TextBody {
    #[serde(default)] pub text: String,
}

#[derive(Deserialize)]
pub struct LimitQuery {
    pub limit: Option<i64>,
}

/// POST /api/public/care
pub async fn open_ticket(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<OpenTicketBody>,
) -> Response {
    if let Err(r) = enforce_public_rate_limit(&headers, "public", 600, 60, &state.redis).await { return r; }
    if let Err(r) = enforce_public_rate_limit(&headers, "care-new", 5, 60, &state.redis).await { return r; }
    let name = title_words(&body.name);
    let phone = body.phone.trim().to_string();
    let email = body.email.trim().to_ascii_lowercase();
    let text = body.text.trim().to_string();
    if !CARE_TOPICS.contains(&body.topic.as_str()) {
        return fail_resp(400, "Choose what this is about");
    }
    if !(2..=100).contains(&name.chars().count()) {
        return fail_resp(400, "Enter your name");
    }
    if phone.is_empty() && email.is_empty() {
        return fail_resp(400, "Enter a phone number or an email, so the business can reach you");
    }
    if !phone.is_empty() && !valid_phone(&phone) {
        return fail_resp(400, "Enter a valid phone number");
    }
    if !email.is_empty() && !valid_email(&email) {
        return fail_resp(400, "Enter a valid email");
    }
    if !(10..=2000).contains(&text.chars().count()) {
        return fail_resp(400, "Tell us what happened in 10–2,000 characters");
    }
    let slug = body.company.trim().to_ascii_lowercase();
    let link_tok = token_from_path(body.link.trim()).1.to_string();
    let mut co_doc = if !link_tok.is_empty() {
        let mut resolved = None;
        if let Ok(Some((pl, _))) = state.db.find_one_unique(&state.db.main_ks, "pay_links", "tok_1", &encode_str_key(&link_tok)).await {
            let tid = pl.get_str("tid").unwrap_or_default();
            if !tid.is_empty() {
                resolved = state.db.get_doc(&state.db.main_ks, "companies", tid).await.ok().flatten().map(|(d, _)| d);
            }
        }
        if resolved.is_none() {
            if let Ok(Some((si, _))) = state.db.find_one_unique(&state.db.files_ks, "storage_items", "share_tok_1", &encode_str_key(&link_tok)).await {
                let tid = si.get_str("tid").unwrap_or_default();
                if !tid.is_empty() {
                    resolved = state.db.get_doc(&state.db.main_ks, "companies", tid).await.ok().flatten().map(|(d, _)| d);
                }
            }
        }
        resolved
    } else {
        None
    };
    if co_doc.is_none() && !slug.is_empty() {
        co_doc = match state.db.find_one_unique(&state.db.main_ks, "companies", "slug_1", &encode_str_key(&slug)).await {
            Ok(Some((d, _))) => Some(d),
            Ok(None) => None,
            Err(e) => return AppErr::Internal(e).into_response("open_ticket_company"),
        };
    }
    let Some(co_doc) = co_doc else {
        return fail_resp(404, "We could not find this business. Check its company ID.");
    };
    let tid = co_doc.get_str("_id").unwrap_or_default().to_string();
    let co_name = co_doc.get_str("name").unwrap_or_default().to_string();
    let co_email = co_doc.get_str("email").unwrap_or_default().to_string();
    let id = new_uuid();
    let track = new_token()[..32].to_string();
    let code = code_of("CARE", &id);
    let now = bson_now_ms();
    let msg = doc! { "id": new_uuid(), "from": "customer", "by": &name, "text": &text, "at": now };
    let mut doc = doc! {
        "_id": &id, "tid": &tid, "code": &code, "trk": &track,
        "topic": &body.topic, "status": "open", "name": &name,
        "msgs": vec![Bson::Document(msg)], "c_at": now, "u_at": now,
    };
    if !phone.is_empty() { doc.insert("phone", &phone); }
    if !email.is_empty() { doc.insert("email", &email); }
    if let Err(e) = state.db.insert_doc(&state.db.main_ks, "tickets", &id, &doc).await {
        return AppErr::from(e).into_response("open_ticket");
    }
    invalidate_safety_cache(&tid);

    let st = state.clone();
    let topic = body.topic;
    let code_c = code.clone();
    let name_c = name.clone();
    let tid_c = tid.clone();
    tokio::spawn(async move {
        let notice_txt = format!("New customer care report {code_c} from {name_c}");
        create_notice(&st.db, &tid_c, "care", &notice_txt, "/care", &name_c, &code_c).await;
        st.redis.publish_changed(&tid_c, "notices", "", false);
        if !co_email.is_empty() {
            let body_txt = format!("{notice_txt}:\r\n\r\n{text}\r\n\r\nAnswer it in AnnexOne under Customer care.\r\n");
            let _ = send_mail(&st.cfg, &co_email, &format!("New customer care report {code_c}"), &body_txt).await;
        }
        if !st.cfg.care_email.is_empty() && SAFETY_TOPICS.contains(&topic.as_str()) {
            let body_txt = format!("Business: {co_name} ({slug})\r\nTopic: {topic}\r\nFrom: {name_c}, {phone} {email}\r\n\r\n{text}\r\n");
            let _ = send_mail(&st.cfg, &st.cfg.care_email, &format!("Customer safety report {code_c}"), &body_txt).await;
        }
    });
    ok_val(StatusCode::CREATED, &format!("Report {code} sent"), json!({ "code": code, "track": track }))
}

/// GET /api/public/care/{track}
pub async fn show_ticket(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(track): Path<String>,
) -> Response {
    if let Err(r) = enforce_public_rate_limit(&headers, "public", 600, 60, &state.redis).await { return r; }
    let Some((doc, _)) = (match find_ticket_by_track(&state.db, &track).await {
        Ok(v) => v,
        Err(e) => return e.into_response("show_ticket"),
    }) else {
        return fail_resp(404, "We could not find this report. Check the address you were given.");
    };
    let tid = doc.get_str("tid").unwrap_or_default();
    let seller = load_company(&state.db, &state.auth, tid).await.map(|c| c.name).unwrap_or_default();
    let code = doc.get_str("code").unwrap_or_default().to_string();
    ok_val(StatusCode::OK, &code, public_ticket_json(&doc, &seller))
}

/// POST /api/public/care/{track}
pub async fn answer_ticket(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(track): Path<String>,
    Json(body): Json<TextBody>,
) -> Response {
    if let Err(r) = enforce_public_rate_limit(&headers, "public", 600, 60, &state.redis).await { return r; }
    if let Err(r) = enforce_public_rate_limit(&headers, "care-reply", 10, 60, &state.redis).await { return r; }
    let Some((t_doc, _)) = (match find_ticket_by_track(&state.db, &track).await {
        Ok(v) => v,
        Err(e) => return e.into_response("answer_ticket"),
    }) else {
        return fail_resp(404, "We could not find this report. Check the address you were given.");
    };
    let text = body.text.trim().to_string();
    if !(2..=2000).contains(&text.chars().count()) {
        return fail_resp(400, "Write a message of up to 2,000 characters");
    }
    let id = t_doc.get_str("_id").unwrap_or_default().to_string();
    let name = t_doc.get_str("name").unwrap_or_default().to_string();
    let now = bson_now_ms();
    let msg = doc! { "id": new_uuid(), "from": "customer", "by": &name, "text": &text, "at": now };
    let res = state.db.update_doc_with(&state.db.main_ks, "tickets", &id, |old| {
        let mut msgs = old.get_array("msgs").cloned().unwrap_or_default();
        if msgs.len() >= MAX_MESSAGES { return Ok(None); }
        msgs.push(Bson::Document(msg.clone()));
        let mut next = old.clone();
        next.insert("msgs", msgs);
        next.insert("status", "open");
        next.insert("u_at", now);
        Ok(Some((next, ())))
    }).await;
    let updated = match res {
        Ok(Some((_, next, ()))) => next,
        Ok(None) => return fail_resp(422, "This report is full. Please start a new one."),
        Err(e) => return AppErr::Internal(e).into_response("answer_ticket"),
    };
    let tid = updated.get_str("tid").unwrap_or_default().to_string();
    let code = updated.get_str("code").unwrap_or_default().to_string();
    let st = state.clone();
    let tid_c = tid.clone();
    tokio::spawn(async move {
        create_notice(&st.db, &tid_c, "care", &format!("{name} replied on {code}"), "/care", &name, &code).await;
        st.redis.publish_changed(&tid_c, "notices", "", false);
    });
    let seller = load_company(&state.db, &state.auth, &tid).await.map(|c| c.name).unwrap_or_default();
    ok_val(StatusCode::OK, "Message sent", public_ticket_json(&updated, &seller))
}

async fn auth_care(state: &AppState, method: &Method, headers: &HeaderMap, need_customer_write: bool) -> Result<AuthedActor, Response> {
    let actor = authenticate_actor(headers, &state.db, &state.redis, &state.auth).await?;
    enforce_csrf(method, headers, &actor)?;
    enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await?;
    enforce_plan(&actor, "care", &state.db, &state.redis, &state.auth).await?;
    if need_customer_write {
        require_write(&actor, "customers")?;
    }
    Ok(actor)
}

/// GET /api/care?limit=
pub async fn list_tickets(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<LimitQuery>,
) -> Response {
    let actor = match auth_care(&state, &Method::GET, &headers, true).await { Ok(a) => a, Err(r) => return r };
    let limit = q.limit.unwrap_or(crate::records_ext::DEFAULT_LIST_LIMIT);
    if !(1..=500).contains(&limit) {
        return fail_resp(400, "Limit must be 1–500");
    }
    let docs = match state.db.query_idx_docs(&state.db.main_ks, "tickets", "tid_1_c_at_-1", encode_str_key(&actor.tenant_id), None, None, false, false, Some(limit as i32)).await {
        Ok(d) => d,
        Err(e) => return AppErr::Internal(e).into_response("list_tickets"),
    };
    let rows: Vec<Value> = docs.into_iter().map(|(d, _)| ticket_to_json(&d)).collect();
    ok_val(StatusCode::OK, &format!("{} reports", rows.len()), rows)
}

/// GET /api/care/safety
pub async fn safety_report(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let actor = match auth_care(&state, &Method::GET, &headers, true).await { Ok(a) => a, Err(r) => return r };
    if let Some(entry) = SAFETY_CACHE.get(&actor.tenant_id) {
        if Instant::now() < entry.1 {
            let (waiting, safety) = entry.0;
            return ok_val(StatusCode::OK, "Safety report", json!({ "waiting": waiting, "safety": safety }));
        }
    }
    let docs = match state.db.find_docs_by_tid(&state.db.main_ks, "tickets", &actor.tenant_id).await {
        Ok(d) => d,
        Err(e) => return AppErr::Internal(e).into_response("safety_report"),
    };
    let mut waiting = 0i64;
    let mut safety = 0i64;
    for (d, _) in docs {
        if d.get_str("status").ok() != Some("resolved") {
            waiting += 1;
            if d.get_str("topic").is_ok_and(|t| SAFETY_TOPICS.contains(&t)) {
                safety += 1;
            }
        }
    }
    if SAFETY_CACHE.len() > 8192 {
        SAFETY_CACHE.clear();
    }
    SAFETY_CACHE.insert(
        actor.tenant_id.clone(),
        ((waiting, safety), Instant::now() + Duration::from_secs(15)),
    );
    ok_val(StatusCode::OK, "Safety report", json!({ "waiting": waiting, "safety": safety }))
}

/// PATCH /api/care/{id} — `{text}` replies to customer, `{status}` updates status.
pub async fn patch_ticket(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let actor = match auth_care(&state, &Method::PATCH, &headers, true).await { Ok(a) => a, Err(r) => return r };
    let tid = &actor.tenant_id;
    let Some((cur, _)) = (match state.db.get_doc(&state.db.main_ks, "tickets", &id).await {
        Ok(v) => v,
        Err(e) => return AppErr::Internal(e).into_response("patch_ticket"),
    }) else {
        return fail_resp(404, "Record not found");
    };
    if cur.get_str("tid").ok() != Some(tid.as_str()) {
        return fail_resp(404, "Record not found");
    }
    if let Some(txt_val) = body.get("text").and_then(Value::as_str) {
        let text = txt_val.trim().to_string();
        if !(2..=2000).contains(&text.chars().count()) {
            return fail_resp(400, "Write a reply of up to 2,000 characters");
        }
        let now = bson_now_ms();
        let msg = doc! { "id": new_uuid(), "from": "team", "by": &actor.name, "text": &text, "at": now };
        let res = state.db.update_doc_with(&state.db.main_ks, "tickets", &id, |old| {
            if old.get_str("tid").ok() != Some(tid.as_str()) { return Ok(None); }
            let mut msgs = old.get_array("msgs").cloned().unwrap_or_default();
            if msgs.len() >= MAX_MESSAGES { return Ok(None); }
            msgs.push(Bson::Document(msg.clone()));
            let mut next = old.clone();
            next.insert("msgs", msgs);
            next.insert("status", "working");
            next.insert("u_at", now);
            Ok(Some((next, ())))
        }).await;
        let updated = match res {
            Ok(Some((_, next, ()))) => next,
            Ok(None) => return fail_resp(422, "This report is full; ask the customer to start a new one"),
            Err(e) => return AppErr::Internal(e).into_response("reply_ticket"),
        };
        let code = updated.get_str("code").unwrap_or_default().to_string();
        let email = updated.get_str("email").unwrap_or_default().to_string();
        let track = updated.get_str("trk").unwrap_or_default().to_string();
        spawn_audit(&state.db, &actor, "replied to report", "tickets", &id, &code, "PATCH", &format!("/api/care/{id}"), None::<&Value>, Some(&json!({ "text": text })));
        invalidate_safety_cache(tid);
        if !email.is_empty() {
            let st = state.clone();
            let pub_u = public_url(&state).to_string();
            tokio::spawn(async move {
                let mail_body = format!("There is a reply to your report {code}:\r\n\r\n{text}\r\n\r\nRead it and answer here: {pub_u}/help/{track}\r\n\r\nThis address is private to you; do not share it.\r\n");
                let _ = send_mail(&st.cfg, &email, &format!("A reply to your report {code}"), &mail_body).await;
            });
        }
        return ok_val(StatusCode::OK, "Reply sent", ticket_to_json(&updated));
    }

    let status = body.get("status").and_then(Value::as_str).unwrap_or("");
    if !matches!(status, "open" | "working" | "resolved") {
        return fail_resp(400, "Choose open, working or resolved");
    }
    let now: BsonDateTime = bson_now_ms();
    let res = state.db.update_doc_with(&state.db.main_ks, "tickets", &id, |old| {
        if old.get_str("tid").ok() != Some(tid.as_str()) { return Ok(None); }
        let mut next = old.clone();
        next.insert("status", status);
        next.insert("u_at", now);
        Ok(Some((next, ())))
    }).await;
    match res {
        Ok(Some((_, next, ()))) => {
            invalidate_safety_cache(tid);
            let code = next.get_str("code").unwrap_or_default().to_string();
            ok_val(StatusCode::OK, &format!("{code} updated"), ticket_to_json(&next))
        }
        Ok(None) => fail_resp(404, "Record not found"),
        Err(e) => AppErr::Internal(e).into_response("set_ticket_status"),
    }
}

#[derive(Deserialize)]
pub struct ReportProblemBody {
    #[serde(default)] pub topic: String,
    #[serde(default)] pub text: String,
    #[serde(default)] pub page: String,
    #[serde(default)] pub version: String,
}

/// POST /api/problems (allowed even when suspended!)
pub async fn report_problem(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<ReportProblemBody>,
) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "problem-new", 5, 3600, &state.redis).await { return r; }
    let text = body.text.trim().to_string();
    if !PROBLEM_TOPICS.contains(&body.topic.as_str()) {
        return fail_resp(400, "Choose what the problem is about");
    }
    if !(10..=3000).contains(&text.chars().count()) {
        return fail_resp(400, "Tell us what happened in 10–3,000 characters");
    }
    let co = match load_company(&state.db, &state.auth, &actor.tenant_id).await {
        Ok(c) => c,
        Err(e) => return AppErr::Internal(e).into_response("report_problem_company"),
    };
    let slug = co.slug.clone();
    let id = new_uuid();
    let code = code_of("PRB", &id);
    let now = bson_now_ms();
    let page = short_text(&body.page, 200);
    let dev_n = device_name(&actor.ua);
    let ver = short_text(&body.version, 30);
    let msg = doc! { "id": new_uuid(), "from": "user", "by": &actor.name, "text": &text, "at": now };
    let mut doc = doc! {
        "_id": &id, "tid": &actor.tenant_id, "code": &code, "topic": &body.topic, "status": "open",
        "uid": &actor.user_id, "by": &actor.name, "email": &actor.email, "co": &co.name, "slug": &slug,
        "msgs": vec![Bson::Document(msg)], "c_at": now, "u_at": now,
    };
    if !page.is_empty() { doc.insert("page", &page); }
    if !dev_n.is_empty() { doc.insert("dev_n", &dev_n); }
    if !ver.is_empty() { doc.insert("ver", &ver); }
    if let Err(e) = state.db.insert_doc(&state.db.main_ks, "problems", &id, &doc).await {
        return AppErr::from(e).into_response("report_problem");
    }
    spawn_audit(&state.db, &actor, "reported a problem", "problems", &id, &format!("{code} · {}", body.topic), "POST", "/api/problems", None::<&Value>, Some(&json!({ "topic": body.topic, "text": text })));

    let st = state.clone();
    let code_c = code.clone();
    let co_name = co.name;
    let by_name = actor.name;
    let by_email = actor.email;
    let topic = body.topic;
    tokio::spawn(async move {
        if let Some(root_tid) = find_root_tid(&st.db).await {
            create_notice(&st.db, &root_tid, "problem", &format!("New problem report {code_c} from {co_name}"), "/root?tab=problems", &co_name, &code_c).await;
            st.redis.publish_changed(&root_tid, "root", "", false);
        }
        if !st.cfg.care_email.is_empty() {
            let body_txt = format!("Company: {co_name} ({slug})\r\nFrom: {by_name} <{by_email}>\r\nTopic: {topic}\r\nPage: {page}\r\nDevice: {dev_n}, app {ver}\r\n\r\n{text}\r\n\r\nAnswer it in AnnexOne's root console.\r\n");
            let _ = send_mail(&st.cfg, &st.cfg.care_email, &format!("Problem report {code_c} from {}", short_text(&co_name, 80)), &body_txt).await;
        }
    });
    ok_val(StatusCode::CREATED, &format!("Report {code} sent to AnnexOne. Its answer shows under Customer care → Problems."), problem_to_json(&doc))
}

/// GET /api/problems?limit=
pub async fn list_problems(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<LimitQuery>,
) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await { return r; }
    let limit = q.limit.unwrap_or(crate::records_ext::DEFAULT_LIST_LIMIT);
    if !(1..=500).contains(&limit) {
        return fail_resp(400, "Limit must be 1–500");
    }
    let docs = if actor.role == "owner" || actor.role == "admin" {
        state.db.query_idx_docs(&state.db.main_ks, "problems", "tid_1_c_at_-1", encode_str_key(&actor.tenant_id), None, None, false, false, Some(limit as i32)).await
    } else {
        let c_lo = encode_str_key(&actor.user_id);
        let c_hi = crate::docdb::successor(&c_lo);
        state.db.query_idx_docs(&state.db.main_ks, "problems", "tid_1_uid_1_c_at_-1", encode_str_key(&actor.tenant_id), Some(c_lo), c_hi, false, false, Some(limit as i32)).await
    };
    let docs = match docs {
        Ok(d) => d,
        Err(e) => return AppErr::Internal(e).into_response("list_problems"),
    };
    let rows: Vec<Value> = docs.into_iter().map(|(d, _)| problem_to_json(&d)).collect();
    ok_val(StatusCode::OK, &format!("{} problem reports", rows.len()), rows)
}

/// POST /api/problems/{id}
pub async fn add_problem_message(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<TextBody>,
) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "problem-more", 30, 3600, &state.redis).await { return r; }
    let text = body.text.trim().to_string();
    if !(2..=3000).contains(&text.chars().count()) {
        return fail_resp(400, "Write up to 3,000 characters");
    }
    let Some((cur, _)) = (match state.db.get_doc(&state.db.main_ks, "problems", &id).await {
        Ok(v) => v,
        Err(e) => return AppErr::Internal(e).into_response("add_problem_message"),
    }) else {
        return fail_resp(404, "No such problem report");
    };
    let is_mgr = actor.role == "owner" || actor.role == "admin";
    if cur.get_str("tid").ok() != Some(actor.tenant_id.as_str()) || (!is_mgr && cur.get_str("uid").ok() != Some(actor.user_id.as_str())) {
        return fail_resp(404, "No such problem report");
    }
    let now = bson_now_ms();
    let msg = doc! { "id": new_uuid(), "from": "user", "by": &actor.name, "text": &text, "at": now };
    let res = state.db.update_doc_with(&state.db.main_ks, "problems", &id, |old| {
        if old.get_str("tid").ok() != Some(actor.tenant_id.as_str()) { return Ok(None); }
        let mut msgs = old.get_array("msgs").cloned().unwrap_or_default();
        if msgs.len() >= MAX_MESSAGES { return Ok(None); }
        msgs.push(Bson::Document(msg.clone()));
        let mut next = old.clone();
        next.insert("msgs", msgs);
        next.insert("status", "open");
        next.insert("u_at", now);
        Ok(Some((next, ())))
    }).await;
    let updated = match res {
        Ok(Some((_, next, ()))) => next,
        Ok(None) => return fail_resp(422, "This report is full; start a new one"),
        Err(e) => return AppErr::Internal(e).into_response("add_problem_message"),
    };
    let code = updated.get_str("code").unwrap_or_default().to_string();
    let co_name = updated.get_str("co").unwrap_or_default().to_string();
    let st = state.clone();
    tokio::spawn(async move {
        if let Some(root_tid) = find_root_tid(&st.db).await {
            create_notice(&st.db, &root_tid, "problem", &format!("{co_name} wrote more on {code}"), "/root?tab=problems", &co_name, &code).await;
            st.redis.publish_changed(&root_tid, "root", "", false);
        }
    });
    ok_val(StatusCode::OK, "Sent to AnnexOne", problem_to_json(&updated))
}
