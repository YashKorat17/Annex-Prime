use std::fmt::Write;
use std::time::{Duration, Instant};

use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use bson::raw::{RawBsonRef, RawDocument};
use bson::spec::ElementType;
use chrono::{DateTime, Utc};
use dashmap::DashMap;
use rustc_hash::{FxBuildHasher, FxHashMap};
use sha2::{Digest, Sha256};

use crate::cache::RedisCache;
use crate::general::roles;
use crate::docdb::{encode_str_key, raw_dt, raw_i64, DocDb};
use crate::models::{metal_from_bson, Access, Company, MetalSetting, RangeGroup, Session, User, WorkTemplate};

const SESSION_CACHE_TTL: Duration = Duration::from_secs(2);
const USER_CACHE_TTL: Duration = Duration::from_secs(20);
const COMPANY_CACHE_TTL: Duration = Duration::from_secs(10);
const ACCESS_CACHE_TTL: Duration = Duration::from_secs(600);
const DEFAULT_PLAN_TTL: Duration = Duration::from_secs(60);

#[derive(Clone)]
pub(crate) struct PlanRec {
    id: String,
    name: String,
    features: Vec<String>,
    max_users: i32,
    max_firms: i32,
    storage_mb: i32,
}

struct SubRec {
    plan: String,
    full: bool,
    free: bool,
    ends_at: Option<DateTime<Utc>>,
}

pub struct AuthState {
    pub hot_sessions: DashMap<String, (Instant, Session), FxBuildHasher>,
    pub hot_users: DashMap<String, (Instant, User), FxBuildHasher>,
    pub hot_companies: DashMap<String, (Instant, Company), FxBuildHasher>,
    pub hot_access: DashMap<String, (Instant, Access), FxBuildHasher>,
    pub default_plan: tokio::sync::Mutex<Option<(Instant, Option<PlanRec>)>>,
}

impl AuthState {
    pub fn new() -> Self {
        Self {
            hot_sessions: DashMap::with_hasher_and_shard_amount(FxBuildHasher, 64),
            hot_users: DashMap::with_hasher_and_shard_amount(FxBuildHasher, 64),
            hot_companies: DashMap::with_hasher_and_shard_amount(FxBuildHasher, 64),
            hot_access: DashMap::with_hasher_and_shard_amount(FxBuildHasher, 64),
            default_plan: tokio::sync::Mutex::new(None),
        }
    }
}

#[derive(Clone, Debug)]
pub struct AuthedActor {
    pub tenant_id: String,
    pub user_id: String,
    pub name: String,
    pub email: String,
    pub role: String,
    pub root: bool,
    pub ai_full: bool,
    /// How many MB of files they may keep in Storage (the Team page); 0: no limit of their own.
    pub upload_mb: i64,
    pub csrf: String,
    pub bearer: bool,
    pub ip: String,
    pub ua: String,
}

pub fn fail_resp(status: u16, msg: &str) -> Response {
    let code = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    (code, Json(serde_json::json!({ "error": msg }))).into_response()
}

pub fn busy_resp(msg: &str) -> Response {
    let mut resp = (StatusCode::SERVICE_UNAVAILABLE, Json(serde_json::json!({ "error": msg }))).into_response();
    resp.headers_mut().insert("Retry-After", HeaderValue::from_static("2"));
    resp
}

pub fn session_key(token: &str) -> String {
    let digest = Sha256::digest(token.as_bytes());
    let mut s = String::with_capacity(19 + 64);
    s.push_str("annexprime:session:");
    for b in digest {
        let _ = write!(s, "{b:02x}");
    }
    s
}

pub fn device_of(headers: &HeaderMap) -> String {
    if let Some(cookie_hdr) = headers.get("cookie").and_then(|h| h.to_str().ok()) {
        for part in cookie_hdr.split(';') {
            if let Some(val) = part.trim().strip_prefix("annexprime_device=") {
                if val.len() == 64 {
                    return hex::encode(Sha256::digest(val.as_bytes()));
                }
            }
        }
    }
    String::new()
}

pub fn desktop_plan(x: &Access) -> serde_json::Value {
    serde_json::json!({
        "name": x.plan,
        "full": x.full,
        "desktop": x.has("printing"),
        "instant": x.has("instant"),
        "layouts": x.has("layouts"),
        "scale": x.has("scale"),
        "barcode": x.has("barcode"),
    })
}

pub fn extract_token(headers: &HeaderMap) -> Option<(&str, bool)> {
    if let Some(cookie_hdr) = headers.get("cookie").and_then(|h| h.to_str().ok()) {
        for part in cookie_hdr.split(';') {
            if let Some(val) = part.trim().strip_prefix("annexprime_session=") {
                if val.len() == 64 {
                    return Some((val, false));
                }
            }
        }
    }
    if let Some(auth) = headers.get("authorization").and_then(|h| h.to_str().ok()) {
        if auth.len() > 7 && auth[..7].eq_ignore_ascii_case("bearer ") {
            let tok = auth[7..].trim();
            if tok.len() == 64 {
                return Some((tok, true));
            }
        }
    }
    None
}

/// can_read: what a role may look at. A custom role only what it names (roles.rs). Staff and viewers cannot read what the
/// company spends and pays its people; every other module stays readable to them, because orders and estimates need
/// products, customers and past documents.
pub fn can_read(role: &str, kind: &str) -> bool {
    if let Some(n) = roles::level(role, kind) {
        return n > 0;
    }
    (role != "staff" && role != "viewer") || !matches!(kind, "expenses" | "employees" | "works" | "wages")
}

/// can_write: what a role may add, change and delete.
pub fn can_write(role: &str, kind: &str) -> bool {
    if let Some(n) = roles::level(role, kind) {
        return n > 1;
    }
    match role {
        "owner" | "admin" => true,
        "manager" => kind != "team",
        "accountant" => matches!(
            kind,
            "invoices" | "retail" | "estimates" | "payments" | "expenses" | "customers" | "employees" | "works" | "wages" | "storage"
        ),
        "staff" => matches!(kind, "customers" | "orders" | "estimates" | "storage"),
        _ => false,
    }
}

pub fn require_read(actor: &AuthedActor, kind: &str) -> Result<(), Response> {
    if !can_read(&actor.role, kind) {
        return Err(fail_resp(403, "Your role does not allow this"));
    }
    Ok(())
}

pub fn require_write(actor: &AuthedActor, kind: &str) -> Result<(), Response> {
    if !can_write(&actor.role, kind) {
        return Err(fail_resp(403, "Your role does not allow this action"));
    }
    Ok(())
}

fn const_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn enforce_csrf(method: &axum::http::Method, headers: &HeaderMap, actor: &AuthedActor) -> Result<(), Response> {
    if actor.bearer || matches!(method.as_str(), "GET" | "HEAD" | "OPTIONS") {
        return Ok(());
    }
    let got = headers.get("x-csrf-token").and_then(|v| v.to_str().ok()).unwrap_or("");
    if actor.csrf.is_empty() || !const_eq(got.as_bytes(), actor.csrf.as_bytes()) {
        return Err(fail_resp(403, "Invalid security token"));
    }
    Ok(())
}

pub fn client_ip(headers: &HeaderMap) -> String {
    headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(',').next())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("127.0.0.1")
        .to_string()
}

pub fn tab_header(headers: &HeaderMap) -> String {
    headers
        .get("x-tab")
        .and_then(|v| v.to_str().ok())
        .filter(|s| s.len() <= 32)
        .unwrap_or("")
        .to_string()
}

/// require_full_ai: the models, their errors and every other piece of the statistics' mathematics are for the root account
/// alone since v2.00.
pub fn require_full_ai(actor: &AuthedActor) -> Result<(), Response> {
    if !actor.root {
        return Err(fail_resp(403, "These figures are for the server only; open Statistics"));
    }
    Ok(())
}

pub async fn authenticate_actor(
    headers: &HeaderMap,
    db: &DocDb,
    redis: &RedisCache,
    auth: &AuthState,
) -> Result<AuthedActor, Response> {
    authenticate_actor_ex(headers, db, redis, auth, false)
        .await
        .map(|(actor, _, _)| actor)
}

pub async fn authenticate_actor_ex(
    headers: &HeaderMap,
    db: &DocDb,
    redis: &RedisCache,
    auth: &AuthState,
    allow_master: bool,
) -> Result<(AuthedActor, Session, String), Response> {
    // AnnexOne Desktop's token reads the API as the person who signed the computer in (guard.rs lets it read alone).
    if let Some(tok) = headers.get("authorization").and_then(|h| h.to_str().ok()).and_then(|a| a.get(7..).filter(|_| a[..7].eq_ignore_ascii_case("bearer "))).map(str::trim).filter(|t| t.starts_with("apt_")) {
        let (tid, uid) = crate::general::desktop::desktop_owner(db, tok).await.ok_or_else(|| fail_resp(401, "This computer was signed out of AnnexOne Desktop. Sign in again."))?;
        let user = active_user(db, redis, auth, &uid, &tid).await?;
        let now = Utc::now();
        let sess = Session { user_id: uid, tenant_id: tid, csrf: String::new(), device: String::new(), agent: "AnnexOne Desktop".into(), ip: client_ip(headers), at: now, seen: now, used: None, home: false, master: false };
        let actor = AuthedActor {
            tenant_id: sess.tenant_id.clone(), user_id: user.id, name: user.name, email: user.email, role: user.role, root: user.root,
            ai_full: user.ai_full, upload_mb: user.upload_mb, csrf: String::new(), bearer: true, ip: client_ip(headers), ua: "AnnexOne Desktop".into(),
        };
        crate::general::reqlog::identify(&actor.tenant_id, &actor.user_id, &actor.name, &actor.role);
        opens(&actor)?;
        // Whatever this token opens, the plan has to have AnnexOne Desktop.
        enforce_plan(&actor, "printing", db, redis, auth).await?;
        return Ok((actor, sess, String::new()));
    }
    let (token, bearer) = extract_token(headers).ok_or_else(|| fail_resp(401, "Please sign in"))?;
    let key = session_key(token);

    let sess: Session = if let Some(entry) = auth.hot_sessions.get(&key) {
        if entry.0.elapsed() < SESSION_CACHE_TTL {
            entry.1.clone()
        } else {
            drop(entry);
            load_session_redis(&key, redis, auth).await?
        }
    } else {
        load_session_redis(&key, redis, auth).await?
    };

    if sess.master && !allow_master {
        return Err(fail_resp(401, "Please sign in"));
    }
    // Left unused too long (general/auth.rs IDLE_LIMIT): refused here as the newer modules' guard refuses it, which
    // also deletes it.
    if Utc::now().timestamp_millis() - sess.used.unwrap_or(sess.seen).timestamp_millis() > crate::general::auth::IDLE_LIMIT.as_millis() as i64 {
        return Err(fail_resp(401, crate::general::auth::IDLE_OUT));
    }
    let user = active_user(db, redis, auth, &sess.user_id, &sess.tenant_id).await?;
    // Signed out everywhere since this session began (general/auth.rs end_sessions).
    if user.out_keep != key && sess.at.timestamp_millis() < user.out_at {
        return Err(fail_resp(401, "Session expired. Please sign in."));
    }
    if let Some(firm) = headers.get("x-firm").and_then(|h| h.to_str().ok()) {
        if !firm.is_empty() && firm != sess.tenant_id {
            return Err(fail_resp(
                412,
                "You switched to another firm in another tab. This page reloads to show it.",
            ));
        }
    }
    let ua = headers.get("user-agent").and_then(|v| v.to_str().ok()).unwrap_or("");
    let ua = if ua.len() > 512 { &ua[..512] } else { ua }.to_string();
    let actor = AuthedActor {
        tenant_id: sess.tenant_id.clone(),
        user_id: user.id,
        name: user.name,
        email: user.email,
        role: user.role,
        root: user.root,
        ai_full: user.ai_full,
        upload_mb: user.upload_mb,
        csrf: sess.csrf.clone(),
        bearer,
        ip: client_ip(headers),
        ua,
    };
    // The request log names who sent this request (the older modules' routes check sign-in here).
    crate::general::reqlog::identify(&actor.tenant_id, &actor.user_id, &actor.name, &actor.role);
    opens(&actor)?;
    Ok((actor, sess, key))
}

/// opens refuses a custom role every address it does not name (roles.rs gate), here for the older modules' routes.
fn opens(actor: &AuthedActor) -> Result<(), Response> {
    if !actor.role.contains('{') || crate::general::reqlog::asked().is_some_and(|(m, p)| roles::gate(&actor.role, &m, &p)) {
        return Ok(());
    }
    Err(fail_resp(403, roles::CLOSED))
}

pub async fn active_user_public(
    db: &DocDb,
    redis: &RedisCache,
    auth: &AuthState,
    id: &str,
    tid: &str,
) -> Result<User, Response> {
    active_user(db, redis, auth, id, tid).await
}

pub fn forget_user_cache(auth: &AuthState, redis: &RedisCache, db: &DocDb, id: &str) {
    let rkey = format!("annexprime:{}:user:{id}", db.main_db);
    auth.hot_users.remove(&rkey);
    let r = redis.clone();
    tokio::spawn(async move {
        r.del(&rkey).await;
    });
    // The newer modules keep a copy of their own.
    if let Some(a) = crate::general::live::app() {
        a.hot.users.forget(&a.user_key(id));
    }
}

pub async fn enforce_rate_limit(actor: &AuthedActor, redis: &RedisCache) -> Result<(), Response> {
    enforce_rate_limit_named(actor, "ai", 30, 60, redis).await
}

pub async fn enforce_rate_limit_named(
    actor: &AuthedActor,
    name: &str,
    limit: i64,
    window_secs: i64,
    redis: &RedisCache,
) -> Result<(), Response> {
    let bucket = Utc::now().timestamp() / window_secs;
    let key = format!("annexprime:limit:{name}:{}:{}:{bucket}", actor.tenant_id, actor.user_id);
    let n = redis
        .incr_rate_limit(&key, window_secs)
        .await
        .map_err(|_| fail_resp(503, "Rate limit service unavailable"))?;
    if n > limit {
        let mut resp = (
            StatusCode::TOO_MANY_REQUESTS,
            Json(serde_json::json!({ "error": "Too many requests. Please try again later." })),
        )
            .into_response();
        if let Ok(v) = HeaderValue::from_str(&window_secs.to_string()) {
            resp.headers_mut().insert("Retry-After", v);
        }
        return Err(resp);
    }
    Ok(())
}

pub async fn enforce_public_rate_limit(
    headers: &HeaderMap,
    name: &str,
    limit: i64,
    window_secs: i64,
    redis: &RedisCache,
) -> Result<(), Response> {
    let bucket = Utc::now().timestamp() / window_secs;
    let key = format!("annexprime:limit:{name}:{}:{bucket}", crate::general::util::net_of(&client_ip(headers)));
    let n = redis
        .incr_rate_limit(&key, window_secs)
        .await
        .map_err(|_| fail_resp(503, "Service temporarily unavailable"))?;
    if n > limit {
        return Err(fail_resp(429, "Too many requests. Please try again later."));
    }
    Ok(())
}

pub async fn enforce_plan(
    actor: &AuthedActor,
    feature: &str,
    db: &DocDb,
    redis: &RedisCache,
    auth: &AuthState,
) -> Result<(), Response> {
    let x = access_for(db, redis, auth, &actor.tenant_id)
        .await
        .map_err(|_| fail_resp(503, "Could not check your plan; try again in a moment"))?;
    if !x.suspended.is_empty() {
        return Err(fail_resp(
            423,
            &format!("AnnexOne suspended this account: {}. Report a problem from Customer care, or contact AnnexOne.", x.suspended),
        ));
    }
    if !x.has(feature) {
        let lbl = match feature {
            "work" => "Works, employees and wages",
            "ai" => "AI Insights and Predictions",
            "reminders" => "Annex Reminder",
            "care" => "Customer care",
            "orders" => "Orders",
            "racks" => "Racks",
            "expenses" => "Expenses & Incomes",
            "scanner" => "Phone scanner",
            "printing" => "AnnexOne Desktop",
            "instant" => "Instant Print",
            "layouts" => "Print layouts",
            "scale" => "Weighing scale",
            "barcode" => "Barcode scanner",
            "team" => "Team members",
            "firms" => "More companies",
            other => other,
        };
        if (feature == "printing" || matches!(feature, "instant" | "layouts" | "scale" | "barcode"))
            && (x.free || x.plan.eq_ignore_ascii_case("free"))
        {
            return Err(fail_resp(
                402,
                "Free plan accounts cannot use AnnexOne Desktop. Please upgrade to a paid plan.",
            ));
        }
        return Err(fail_resp(
            402,
            &format!("Your plan ({}) does not include {lbl}. Ask AnnexOne to change your plan.", x.plan),
        ));
    }
    Ok(())
}

pub async fn access_for(db: &DocDb, redis: &RedisCache, auth: &AuthState, tid: &str) -> anyhow::Result<Access> {
    let key = format!("annexprime:{}:access:{tid}", db.main_db);
    let now = Utc::now();
    if let Some(entry) = auth.hot_access.get(&key) {
        if entry.0.elapsed() < Duration::from_secs(10) && entry.1.ends_at.is_none_or(|e| e > now) {
            return Ok(entry.1.clone());
        }
    }
    if redis.enabled {
        if let Ok(Some(raw)) = redis.get_bytes(&key).await {
            if let Ok(x) = serde_json::from_slice::<Access>(&raw) {
                if x.ends_at.is_none_or(|e| e > now) {
                    auth.hot_access.insert(key.clone(), (Instant::now(), x.clone()));
                    return Ok(x);
                }
            }
        }
    }
    // Kept only when no change (a suspension, another plan) forgot the copies since this was read, as plans.rs does.
    let app = crate::general::live::app();
    let round = app.as_ref().map(|a| a.hot.access.round(&key));
    let x = read_access(db, auth, tid).await?;
    let ttl = x
        .ends_at
        .map(|end| ((end - now).num_seconds().max(1) as u64).min(ACCESS_CACHE_TTL.as_secs()))
        .unwrap_or(ACCESS_CACHE_TTL.as_secs());
    if redis.enabled {
        if let Ok(raw) = serde_json::to_vec(&x) {
            let _ = redis.set_bytes_ex(&key, &raw, ttl).await;
        }
    }
    auth.hot_access.insert(key.clone(), (Instant::now(), x.clone()));
    if app.as_ref().map(|a| a.hot.access.round(&key)) != round {
        auth.hot_access.remove(&key);
        let _ = redis.one(crate::kv::Op::Del(vec![key])).await;
    }
    Ok(x)
}

async fn read_access(db: &DocDb, auth: &AuthState, tid: &str) -> anyhow::Result<Access> {
    let owner_id = owner_of(db, tid).await?;
    let mut owner = User::default();
    if !owner_id.is_empty() {
        if let Some((raw, _, _)) = db.get_doc_raw(&db.main_db, "users", &encode_str_key(&owner_id)).await? {
            owner = decode_user_bson(&raw)?;
        }
    }
    let mut sub: Option<SubRec> = None;
    let mut plan: Option<PlanRec> = None;
    if !owner_id.is_empty() && !owner.root {
        if let Some((raw, _, _)) = db.get_doc_raw(&db.main_db, "subscriptions", &encode_str_key(&owner_id)).await? {
            let rd = RawDocument::from_bytes(&raw)?;
            let mut s = SubRec { plan: String::new(), full: false, free: false, ends_at: None };
            for elem in rd.iter_elements() {
                let elem = elem?;
                match elem.key().as_str() {
                    "plan" => if let Ok(RawBsonRef::String(v)) = elem.value() { s.plan = v.to_string(); },
                    "full" => if let Ok(RawBsonRef::Boolean(v)) = elem.value() { s.full = v; },
                    "free" => if let Ok(RawBsonRef::Boolean(v)) = elem.value() { s.free = v; },
                    "to" => if let Ok(v) = elem.value() { s.ends_at = raw_dt(v); },
                    _ => {}
                }
            }
            if !s.plan.is_empty() {
                if let Some((praw, _, _)) = db.get_doc_raw(&db.main_db, "plans", &encode_str_key(&s.plan)).await? {
                    plan = Some(decode_plan_bson(&praw)?);
                }
            }
            sub = Some(s);
        }
    }
    let dflt = default_plan(db, auth).await?;
    Ok(access_from(&owner, sub.as_ref(), plan.as_ref(), dflt.as_ref(), Utc::now()))
}

async fn owner_of(db: &DocDb, tid: &str) -> anyhow::Result<String> {
    if let Some((raw, _, _)) = db.get_doc_raw(&db.main_db, "companies", &encode_str_key(tid)).await? {
        if let Ok(rd) = RawDocument::from_bytes(&raw) {
            if let Ok(own) = rd.get_str("own") {
                if !own.is_empty() {
                    return Ok(own.to_string());
                }
            }
        }
    }
    for (_k, raw, _v) in db.find_by_tid(&db.main_db, "users", tid).await? {
        if let Ok(rd) = RawDocument::from_bytes(&raw) {
            if rd.get_str("role").ok() == Some("owner") {
                return Ok(rd.get_str("_id").unwrap_or_default().to_string());
            }
        }
    }
    Ok(String::new())
}

async fn default_plan(db: &DocDb, auth: &AuthState) -> anyhow::Result<Option<PlanRec>> {
    {
        let guard = auth.default_plan.lock().await;
        if let Some((at, ref cached)) = *guard {
            if at.elapsed() < DEFAULT_PLAN_TTL {
                return Ok(cached.clone());
            }
        }
    }
    let found = db.find_default_plan().await?.and_then(|raw| decode_plan_bson(&raw).ok());
    let mut guard = auth.default_plan.lock().await;
    *guard = Some((Instant::now(), found.clone()));
    Ok(found)
}

fn decode_plan_bson(raw: &[u8]) -> anyhow::Result<PlanRec> {
    let rd = RawDocument::from_bytes(raw)?;
    let mut out = PlanRec {
        id: String::new(),
        name: String::new(),
        features: Vec::new(),
        max_users: 0,
        max_firms: 0,
        storage_mb: 0,
    };
    for elem in rd.iter_elements() {
        let elem = elem?;
        let key = elem.key().as_str();
        let val = elem.value()?;
        match key {
            "_id" => if let Some(s) = val.as_str() { out.id = s.to_string(); },
            "name" => if let Some(s) = val.as_str() { out.name = s.to_string(); },
            "feat" => if let Some(arr) = val.as_array() {
                for v in arr {
                    if let Ok(RawBsonRef::String(s)) = v {
                        out.features.push(s.to_string());
                    }
                }
            },
            "m_usr" => out.max_users = raw_i64(val) as i32,
            "m_firm" => out.max_firms = raw_i64(val) as i32,
            "st_mb" => out.storage_mb = raw_i64(val) as i32,
            _ => {}
        }
    }
    Ok(out)
}

fn plan_access(p: &PlanRec) -> Access {
    Access {
        plan: p.name.clone(),
        plan_id: p.id.clone(),
        features: p.features.clone(),
        max_users: p.max_users,
        max_firms: p.max_firms,
        storage_mb: p.storage_mb,
        ..Default::default()
    }
}

fn access_from(owner: &User, sub: Option<&SubRec>, plan: Option<&PlanRec>, dflt: Option<&PlanRec>, now: DateTime<Utc>) -> Access {
    if owner.root {
        return Access { plan: "Root".into(), full: true, source: "root".into(), storage_mb: -1, ..Default::default() };
    }
    let mut x = match sub {
        Some(s) if s.ends_at.is_none_or(|e| e > now) && (s.full || plan.is_some()) => {
            let mut acc = if s.full {
                Access { plan: "Full access".into(), full: true, ..Default::default() }
            } else {
                plan.map(plan_access).unwrap_or_default()
            };
            acc.source = "subscription".into();
            acc.ends_at = s.ends_at;
            acc.free = s.free;
            acc
        }
        _ => match dflt {
            Some(p) => {
                let mut acc = plan_access(p);
                acc.source = "default".into();
                acc
            }
            None => Access { plan: "Every feature".into(), full: true, source: "open".into(), ..Default::default() },
        },
    };
    if x.source != "subscription" {
        if let Some(end) = sub.and_then(|s| s.ends_at).filter(|&end| end <= now) {
            x.ended = Some(end);
        }
    }
    if let Some(ref why) = owner.suspended_why {
        x.suspended = if why.is_empty() { "suspended".into() } else { why.clone() };
    }
    x
}

async fn load_session_redis(key: &str, redis: &RedisCache, auth: &AuthState) -> Result<Session, Response> {
    let sess_bytes = match redis.get_bytes(key).await {
        Ok(Some(b)) => b,
        Ok(None) => return Err(fail_resp(401, "Session expired. Please sign in.")),
        Err(_) => return Err(busy_resp("The server is busy; trying again")),
    };
    let sess: Session = serde_json::from_slice(&sess_bytes).map_err(|_| fail_resp(401, "Session expired. Please sign in."))?;
    auth.hot_sessions.insert(key.to_string(), (Instant::now(), sess.clone()));
    Ok(sess)
}

async fn active_user(db: &DocDb, redis: &RedisCache, auth: &AuthState, id: &str, tid: &str) -> Result<User, Response> {
    let rkey = format!("annexprime:{}:user:{id}", db.main_db);
    let mut loaded: Option<User> = auth
        .hot_users
        .get(&rkey)
        .filter(|e| e.0.elapsed() < USER_CACHE_TTL && e.1.id == id)
        .map(|e| e.1.clone());

    if loaded.is_none() {
        if let Ok(Some(raw)) = redis.get_bytes(&rkey).await {
            if let Ok(u) = decode_user_bson(&raw) {
                if u.id == id {
                    auth.hot_users.insert(rkey.clone(), (Instant::now(), u.clone()));
                    loaded = Some(u);
                }
            }
        }
    }

    if loaded.is_none() {
        match db.get_doc_raw(&db.main_db, "users", &encode_str_key(id)).await {
            Ok(Some((raw, _, _))) => match decode_user_bson(&raw) {
                Ok(u) => {
                    let _ = redis.set_bytes_ex(&rkey, &raw, 20).await;
                    auth.hot_users.insert(rkey, (Instant::now(), u.clone()));
                    loaded = Some(u);
                }
                Err(_) => return Err(fail_resp(500, "Something went wrong")),
            },
            Ok(None) => return Err(fail_resp(401, "Account unavailable")),
            Err(_) => return Err(busy_resp("The server is busy; trying again")),
        }
    }

    let u = loaded.ok_or_else(|| fail_resp(401, "Account unavailable"))?;
    if !u.active || u.deleted || (u.tenant_id != tid && !u.firms.iter().any(|f| f == tid)) {
        return Err(fail_resp(401, "Account unavailable"));
    }
    Ok(u)
}

pub async fn load_company(db: &DocDb, auth: &AuthState, tid: &str) -> anyhow::Result<Company> {
    if let Some(entry) = auth.hot_companies.get(tid) {
        if entry.0.elapsed() < COMPANY_CACHE_TTL {
            return Ok(entry.1.clone());
        }
    }
    let Some((raw, _, _)) = db.get_doc_raw(&db.main_db, "companies", &encode_str_key(tid)).await? else {
        anyhow::bail!("company not found");
    };
    let co = decode_company_bson(&raw)?;
    auth.hot_companies.insert(tid.to_string(), (Instant::now(), co.clone()));
    Ok(co)
}

pub async fn load_company_fresh(db: &DocDb, auth: &AuthState, tid: &str) -> anyhow::Result<Company> {
    let Some((raw, _, _)) = db.get_doc_raw(&db.main_db, "companies", &encode_str_key(tid)).await? else {
        anyhow::bail!("company not found");
    };
    let co = decode_company_bson(&raw)?;
    auth.hot_companies.insert(tid.to_string(), (Instant::now(), co.clone()));
    Ok(co)
}

pub async fn storage_owner(db: &DocDb, tid: &str) -> anyhow::Result<User> {
    if let Some((raw, _, _)) = db.get_doc_raw(&db.main_db, "companies", &encode_str_key(tid)).await? {
        if let Ok(rd) = RawDocument::from_bytes(&raw) {
            if let Ok(own) = rd.get_str("own") {
                if !own.is_empty() {
                    if let Some((uraw, _, _)) = db.get_doc_raw(&db.main_db, "users", &encode_str_key(own)).await? {
                        return decode_user_bson(&uraw);
                    }
                    anyhow::bail!("owner not found");
                }
            }
        }
    }
    for (_k, raw, _v) in db.find_by_tid(&db.main_db, "users", tid).await? {
        if let Ok(u) = decode_user_bson(&raw) {
            if u.role == "owner" {
                return Ok(u);
            }
        }
    }
    anyhow::bail!("owner not found")
}

fn decode_user_bson(raw: &[u8]) -> anyhow::Result<User> {
    let rd = RawDocument::from_bytes(raw)?;
    let mut u = User::default();
    for elem in rd.iter_elements() {
        let elem = elem?;
        let key = elem.key().as_str();
        if key == "del_at" {
            u.deleted = elem.element_type() == ElementType::DateTime;
            continue;
        }
        let val = elem.value()?;
        match key {
            "_id" => if let Some(s) = val.as_str() { u.id = s.to_string(); },
            "tid" => if let Some(s) = val.as_str() { u.tenant_id = s.to_string(); },
            "name" => if let Some(s) = val.as_str() { u.name = s.to_string(); },
            "email" => if let Some(s) = val.as_str() { u.email = s.to_string(); },
            "role" => if let Some(s) = val.as_str() { u.role = s.to_string(); },
            "active" => u.active = val.as_bool().unwrap_or(false),
            "root" => u.root = val.as_bool().unwrap_or(false),
            "ai_full" => u.ai_full = val.as_bool().unwrap_or(false),
            "st_mb" => u.storage_mb = raw_i64(val) as i32,
            "up_mb" => u.upload_mb = raw_i64(val),
            "firms" => if let Some(arr) = val.as_array() {
                for v in arr {
                    if let Ok(RawBsonRef::String(s)) = v {
                        u.firms.push(s.to_string());
                    }
                }
            },
            "out_at" => if let Some(t) = val.as_datetime() { u.out_at = t.timestamp_millis(); },
            "out_keep" => if let Some(s) = val.as_str() { u.out_keep = s.to_string(); },
            "susp" => if let Some(s) = val.as_document() {
                u.suspended_why = Some(s.get_str("why").unwrap_or_default().to_string());
            },
            _ => {}
        }
    }
    Ok(u)
}

pub fn decode_company_bson(raw: &[u8]) -> anyhow::Result<Company> {
    let rd = RawDocument::from_bytes(raw)?;
    let mut co = Company::default();
    for elem in rd.iter_elements() {
        let elem = elem?;
        let key = elem.key().as_str();
        match key {
            "_id" => if let Ok(RawBsonRef::String(s)) = elem.value() { co.id = s.to_string(); },
            "name" => if let Ok(RawBsonRef::String(s)) = elem.value() { co.name = s.to_string(); },
            "email" => if let Ok(RawBsonRef::String(s)) = elem.value() { co.email = s.to_string(); },
            "own" => if let Ok(RawBsonRef::String(s)) = elem.value() { co.owner = s.to_string(); },
            "fg" => if let Ok(v) = elem.value() { co.gold_mg = raw_i64(v); },
            "fs" => if let Ok(v) = elem.value() { co.silver_mg = raw_i64(v); },
            "fx" => if let Ok(RawBsonRef::Document(fd)) = elem.value() {
                for fe in fd.iter_elements().flatten() {
                    if let Ok(fv) = fe.value() {
                        co.metals_mg.insert(fe.key().to_string(), raw_i64(fv));
                    }
                }
            },
            "cat_px" => if let Ok(RawBsonRef::Document(px)) = elem.value() {
                for pe in px.iter_elements().flatten() {
                    if let Ok(pv) = pe.value() {
                        co.category_prices.insert(pe.key().as_str().trim().to_lowercase(), raw_i64(pv));
                    }
                }
            },
            "del_at" => co.deleting = elem.element_type() == ElementType::DateTime,
            "set" => if let Ok(RawBsonRef::Document(set)) = elem.value() {
                for se in set.iter_elements() {
                    let se = se?;
                    let sv = se.value()?;
                    match se.key().as_str() {
                        "c" => if let Some(s) = sv.as_str() { co.default_metal = metal_from_bson(s); },
                        "w_dec" => co.weight_decimals = raw_i64(sv) as i32,
                        "rl_wt" => co.rack_low_mg = raw_i64(sv),
                        "rf_bps" => co.rack_refill_range_bps = raw_i64(sv),
                        "aes_s_off" => co.aes_send_off = sv.as_bool().unwrap_or(false),
                        "aes_r_off" => co.aes_receive_off = sv.as_bool().unwrap_or(false),
                        "ml_to" => if let Some(arr) = sv.as_array() {
                            for v in arr {
                                if let Ok(RawBsonRef::String(s)) = v {
                                    co.mail_to.push(s.to_string());
                                }
                            }
                        },
                        "metals" => if let Some(arr) = sv.as_array() {
                            for item in arr {
                                if let Ok(RawBsonRef::Document(md)) = item {
                                    let mut m = MetalSetting::default();
                                    for me in md.iter_elements() {
                                        let me = me?;
                                        let mv = me.value()?;
                                        match me.key().as_str() {
                                            "name" => if let Some(s) = mv.as_str() { m.name = s.to_string(); },
                                            "type" => if let Some(s) = mv.as_str() { m.kind = s.to_string(); },
                                            "unit" => if let Some(s) = mv.as_str() { m.unit = s.to_string(); },
                                            "w_dec" => m.decimals = raw_i64(mv) as i32,
                                            "s_rate" => m.sale_rate_paise = raw_i64(mv),
                                            "p_rate" => m.purchase_rate_paise = raw_i64(mv),
                                            "s_wst" => m.sale_wastage_bps = raw_i64(mv),
                                            "p_wst" => m.purchase_wastage_bps = raw_i64(mv),
                                            "pf_rate" => m.profit_rate_paise = raw_i64(mv),
                                            "pf_wst" => m.profit_wastage_bps = raw_i64(mv),
                                            _ => {}
                                        }
                                    }
                                    co.metals.push(m);
                                }
                            }
                        },
                        _ => {}
                    }
                }
            },
            "w_tpl" => if let Ok(RawBsonRef::Array(arr)) = elem.value() {
                for item in arr {
                    if let Ok(RawBsonRef::Document(td)) = item {
                        let mut t = WorkTemplate::default();
                        for te in td.iter_elements() {
                            let te = te?;
                            let tv = te.value()?;
                            match te.key().as_str() {
                                "id" => if let Some(s) = tv.as_str() { t.id = s.to_string(); },
                                "name" => if let Some(s) = tv.as_str() { t.name = s.to_string(); },
                                "type" => if let Some(s) = tv.as_str() { t.kind = s.to_string(); },
                                "days" => t.days = raw_i64(tv) as i32,
                                _ => {}
                            }
                        }
                        co.work_templates.push(t);
                    }
                }
            },
            "r_grp" => if let Ok(RawBsonRef::Array(arr)) = elem.value() {
                for item in arr {
                    if let Ok(RawBsonRef::Document(gd)) = item {
                        let mut g = RangeGroup::default();
                        for ge in gd.iter_elements() {
                            let ge = ge?;
                            let gv = ge.value()?;
                            match ge.key().as_str() {
                                "id" => if let Some(s) = gv.as_str() { g.id = s.to_string(); },
                                "name" => if let Some(s) = gv.as_str() { g.name = s.to_string(); },
                                "c" => if let Some(s) = gv.as_str() { g.metal = metal_from_bson(s); },
                                "par" => if let Some(s) = gv.as_str() { g.parent = s.to_string(); },
                                "min_t" => g.min_touch_bps = raw_i64(gv),
                                "max_t" => g.max_touch_bps = raw_i64(gv),
                                "min_wt" => g.min_stock_mg = raw_i64(gv),
                                "pro_ids" => if let Some(pids) = gv.as_array() {
                                    for pid in pids {
                                        if let Ok(RawBsonRef::String(s)) = pid {
                                            g.product_ids.push(s.to_string());
                                        }
                                    }
                                },
                                "p_min" => if let Some(pm) = gv.as_document() {
                                    g.product_mins = FxHashMap::default();
                                    for pe in pm.iter_elements() {
                                        let pe = pe?;
                                        g.product_mins.insert(pe.key().to_string(), raw_i64(pe.value()?));
                                    }
                                },
                                _ => {}
                            }
                        }
                        co.range_groups.push(g);
                    }
                }
            },
            _ => {}
        }
    }
    Ok(co)
}
