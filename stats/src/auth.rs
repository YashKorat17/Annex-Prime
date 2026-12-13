use std::collections::HashMap;
use std::time::{Duration, Instant};

use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use bson::{Bson, Document};
use chrono::{DateTime, Utc};
use dashmap::DashMap;
use sha2::{Digest, Sha256};

use crate::cache::RedisCache;
use crate::docdb::{encode_str_key, DocDb};
use crate::models::{
    metal_from_bson, Access, Company, MetalSetting, RangeGroup, Session, User, WorkTemplate,
};

const SESSION_CACHE_TTL: Duration = Duration::from_secs(2);
const USER_CACHE_TTL: Duration = Duration::from_secs(20);
const COMPANY_CACHE_TTL: Duration = Duration::from_secs(10);
const ACCESS_CACHE_TTL: Duration = Duration::from_secs(600);
const DEFAULT_PLAN_TTL: Duration = Duration::from_secs(60);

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
    pub hot_sessions: DashMap<String, (Instant, Session)>,
    pub hot_users: DashMap<String, (Instant, User)>,
    pub hot_companies: DashMap<String, (Instant, Company)>,
    pub hot_access: DashMap<String, (Instant, Access)>,
    pub default_plan: tokio::sync::Mutex<Option<(Instant, Option<PlanRec>)>>,
}

impl AuthState {
    pub fn new() -> Self {
        Self {
            hot_sessions: DashMap::with_shard_amount(64),
            hot_users: DashMap::with_shard_amount(64),
            hot_companies: DashMap::with_shard_amount(64),
            hot_access: DashMap::with_shard_amount(64),
            default_plan: tokio::sync::Mutex::new(None),
        }
    }
}

#[derive(Clone, Debug)]
pub struct AuthedActor {
    pub tenant_id: String,
    pub user_id: String,
    pub role: String,
    pub root: bool,
    pub ai_full: bool,
}

pub fn fail_resp(status: u16, msg: &str) -> Response {
    let code = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    (code, Json(serde_json::json!({ "error": msg }))).into_response()
}

pub fn busy_resp(msg: &str) -> Response {
    let mut resp = (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(serde_json::json!({ "error": msg })),
    )
        .into_response();
    resp.headers_mut()
        .insert("Retry-After", HeaderValue::from_static("2"));
    resp
}

fn session_key(token: &str) -> String {
    let mut h = Sha256::new();
    h.update(token.as_bytes());
    format!("annexprime:session:{}", hex::encode(h.finalize()))
}

fn extract_token(headers: &HeaderMap) -> Option<String> {
    if let Some(cookie_hdr) = headers.get("cookie").and_then(|h| h.to_str().ok()) {
        for part in cookie_hdr.split(';') {
            let trimmed = part.trim();
            if let Some(val) = trimmed.strip_prefix("annexprime_session=") {
                if val.len() == 64 {
                    return Some(val.to_string());
                }
            }
        }
    }
    if let Some(auth) = headers.get("authorization").and_then(|h| h.to_str().ok()) {
        if auth.len() > 7 && auth[..7].eq_ignore_ascii_case("bearer ") {
            let tok = auth[7..].trim();
            if tok.len() == 64 {
                return Some(tok.to_string());
            }
        }
    }
    None
}

pub fn can_read(role: &str, kind: &str) -> bool {
    if role != "staff" && role != "viewer" {
        return true;
    }
    !matches!(kind, "expenses" | "employees" | "works" | "wages")
}

pub fn require_read(actor: &AuthedActor, kind: &str) -> Result<(), Response> {
    if !can_read(&actor.role, kind) {
        return Err(fail_resp(403, "Your role does not allow this"));
    }
    Ok(())
}

pub fn require_full_ai(actor: &AuthedActor) -> Result<(), Response> {
    if !actor.root && !actor.ai_full {
        return Err(fail_resp(
            403,
            "AI insights' forecasts and models are for the root account and the people it lets in",
        ));
    }
    Ok(())
}

pub async fn authenticate_actor(
    headers: &HeaderMap,
    db: &DocDb,
    redis: &RedisCache,
    auth: &AuthState,
) -> Result<AuthedActor, Response> {
    let token = extract_token(headers).ok_or_else(|| fail_resp(401, "Please sign in"))?;
    let key = session_key(&token);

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

    let user = active_user(db, redis, auth, &sess.user_id, &sess.tenant_id).await?;

    if let Some(firm) = headers.get("x-firm").and_then(|h| h.to_str().ok()) {
        if !firm.is_empty() && firm != sess.tenant_id {
            return Err(fail_resp(
                412,
                "You switched to another firm in another tab. This page reloads to show it.",
            ));
        }
    }

    Ok(AuthedActor {
        tenant_id: sess.tenant_id,
        user_id: user.id,
        role: user.role,
        root: user.root,
        ai_full: user.ai_full,
    })
}

pub async fn enforce_rate_limit(actor: &AuthedActor, redis: &RedisCache) -> Result<(), Response> {
    if !redis.enabled {
        return Ok(());
    }
    let window_secs = 60i64;
    let bucket = Utc::now().timestamp() / window_secs;
    let key = format!(
        "annexprime:limit:ai:{}:{}:{}",
        actor.tenant_id, actor.user_id, bucket
    );
    let n = redis
        .incr_rate_limit(&key, window_secs)
        .await
        .map_err(|_| fail_resp(503, "Authentication service unavailable"))?;
    if n > 30 {
        let mut resp = (
            StatusCode::TOO_MANY_REQUESTS,
            Json(serde_json::json!({ "error": "Too many requests. Please try again later." })),
        )
            .into_response();
        resp.headers_mut()
            .insert("Retry-After", HeaderValue::from_static("60"));
        return Err(resp);
    }
    Ok(())
}

fn feature_label(key: &str) -> &str {
    match key {
        "work" => "Works, employees and wages",
        "ai" => "AI Insights and Predictions",
        other => other,
    }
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
            &format!(
                "AnnexOne suspended this account: {}. Report a problem from Customer care, or contact AnnexOne.",
                x.suspended
            ),
        ));
    }
    if !x.has(feature) {
        return Err(fail_resp(
            402,
            &format!(
                "Your plan ({}) does not include {}. Ask AnnexOne to change your plan.",
                x.plan,
                feature_label(feature)
            ),
        ));
    }
    Ok(())
}

async fn access_for(
    db: &DocDb,
    redis: &RedisCache,
    auth: &AuthState,
    tid: &str,
) -> anyhow::Result<Access> {
    let key = format!("annexprime:{}:access:{}", db.main_ks, tid);
    let now = Utc::now();
    if let Some(entry) = auth.hot_access.get(&key) {
        if entry.0.elapsed() < Duration::from_secs(10)
            && entry.1.ends_at.map(|e| e > now).unwrap_or(true)
        {
            return Ok(entry.1.clone());
        }
    }
    if redis.enabled {
        if let Ok(Some(raw)) = redis.get_bytes(&key).await {
            if let Ok(x) = serde_json::from_slice::<Access>(&raw) {
                if x.ends_at.map(|e| e > now).unwrap_or(true) {
                    auth.hot_access.insert(key.clone(), (Instant::now(), x.clone()));
                    return Ok(x);
                }
            }
        }
    }

    let x = read_access(db, auth, tid).await?;
    let ttl = if let Some(end) = x.ends_at {
        let secs = (end - now).num_seconds().max(1) as u64;
        secs.min(ACCESS_CACHE_TTL.as_secs())
    } else {
        ACCESS_CACHE_TTL.as_secs()
    };
    if redis.enabled {
        if let Ok(raw) = serde_json::to_vec(&x) {
            let _ = redis.set_bytes_ex(&key, &raw, ttl).await;
        }
    }
    auth.hot_access.insert(key, (Instant::now(), x.clone()));
    Ok(x)
}

async fn read_access(db: &DocDb, auth: &AuthState, tid: &str) -> anyhow::Result<Access> {
    let owner_id = owner_of(db, tid).await?;
    let mut owner = User::default();
    if !owner_id.is_empty() {
        let k = encode_str_key(&owner_id);
        if let Some((raw, _, _)) = db.get_doc_raw(&db.main_ks, "users", &k).await? {
            owner = decode_user_bson(&raw)?;
        }
    }
    let mut sub: Option<SubRec> = None;
    let mut plan: Option<PlanRec> = None;
    if !owner_id.is_empty() && !owner.root {
        let k = encode_str_key(&owner_id);
        if let Some((raw, _, _)) = db.get_doc_raw(&db.main_ks, "subscriptions", &k).await? {
            let doc: Document = bson::from_slice(&raw)?;
            let s = SubRec {
                plan: doc.get_str("plan").unwrap_or_default().to_string(),
                full: doc.get_bool("full").unwrap_or(false),
                free: doc.get_bool("free").unwrap_or(false),
                ends_at: match doc.get("to") {
                    Some(Bson::DateTime(dt)) => {
                        DateTime::from_timestamp_millis(dt.timestamp_millis())
                    }
                    _ => None,
                },
            };
            if !s.plan.is_empty() {
                let pk = encode_str_key(&s.plan);
                if let Some((praw, _, _)) = db.get_doc_raw(&db.main_ks, "plans", &pk).await? {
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
    let co_k = encode_str_key(tid);
    if let Some((raw, _, _)) = db.get_doc_raw(&db.main_ks, "companies", &co_k).await? {
        let doc: Document = bson::from_slice(&raw)?;
        if let Ok(own) = doc.get_str("own") {
            if !own.is_empty() {
                return Ok(own.to_string());
            }
        }
    }
    let rows = db.find_by_tid(&db.main_ks, "users", tid).await?;
    for (_k, raw, _v) in rows {
        if let Ok(doc) = bson::from_slice::<Document>(&raw) {
            if doc.get_str("role").ok() == Some("owner") {
                return Ok(doc.get_str("_id").unwrap_or_default().to_string());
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
                return Ok(cached.as_ref().map(|p| PlanRec {
                    id: p.id.clone(),
                    name: p.name.clone(),
                    features: p.features.clone(),
                    max_users: p.max_users,
                    max_firms: p.max_firms,
                    storage_mb: p.storage_mb,
                }));
            }
        }
    }
    let found = db
        .find_default_plan()
        .await?
        .and_then(|raw| decode_plan_bson(&raw).ok());
    let mut guard = auth.default_plan.lock().await;
    let copy = found.as_ref().map(|p| PlanRec {
        id: p.id.clone(),
        name: p.name.clone(),
        features: p.features.clone(),
        max_users: p.max_users,
        max_firms: p.max_firms,
        storage_mb: p.storage_mb,
    });
    *guard = Some((Instant::now(), found));
    Ok(copy)
}

fn decode_plan_bson(raw: &[u8]) -> anyhow::Result<PlanRec> {
    let doc: Document = bson::from_slice(raw)?;
    let feats = match doc.get("feat") {
        Some(Bson::Array(arr)) => arr
            .iter()
            .filter_map(|v| v.as_str().map(ToString::to_string))
            .collect(),
        _ => Vec::new(),
    };
    let get_i32 = |k: &str| match doc.get(k) {
        Some(Bson::Int32(v)) => *v,
        Some(Bson::Int64(v)) => *v as i32,
        _ => 0,
    };
    Ok(PlanRec {
        id: doc.get_str("_id").unwrap_or_default().to_string(),
        name: doc.get_str("name").unwrap_or_default().to_string(),
        features: feats,
        max_users: get_i32("users"),
        max_firms: get_i32("firms"),
        storage_mb: get_i32("mb"),
    })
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

fn access_from(
    owner: &User,
    sub: Option<&SubRec>,
    plan: Option<&PlanRec>,
    dflt: Option<&PlanRec>,
    now: DateTime<Utc>,
) -> Access {
    if owner.root {
        return Access {
            plan: "Root".into(),
            full: true,
            source: "root".into(),
            storage_mb: -1,
            ..Default::default()
        };
    }
    let mut x = match sub {
        Some(s) if s.ends_at.map(|e| e > now).unwrap_or(true) && (s.full || plan.is_some()) => {
            let mut acc = if !s.full {
                plan.map(plan_access).unwrap_or_default()
            } else {
                Access {
                    plan: "Full access".into(),
                    full: true,
                    ..Default::default()
                }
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
            None => Access {
                plan: "Every feature".into(),
                full: true,
                source: "open".into(),
                ..Default::default()
            },
        },
    };
    if x.source != "subscription" {
        if let Some(s) = sub {
            if let Some(end) = s.ends_at {
                if end <= now {
                    x.ended = Some(end);
                }
            }
        }
    }
    if let Some(ref why) = owner.suspended_why {
        x.suspended = if why.is_empty() {
            "suspended".into()
        } else {
            why.clone()
        };
    }
    x
}

async fn load_session_redis(
    key: &str,
    redis: &RedisCache,
    auth: &AuthState,
) -> Result<Session, Response> {
    let sess_bytes = match redis.get_bytes(key).await {
        Ok(Some(b)) => b,
        Ok(None) => return Err(fail_resp(401, "Session expired. Please sign in.")),
        Err(_) => return Err(busy_resp("The server is busy; trying again")),
    };
    let sess: Session = serde_json::from_slice(&sess_bytes)
        .map_err(|_| fail_resp(401, "Session expired. Please sign in."))?;
    auth.hot_sessions
        .insert(key.to_string(), (Instant::now(), sess.clone()));
    Ok(sess)
}

async fn active_user(
    db: &DocDb,
    redis: &RedisCache,
    auth: &AuthState,
    id: &str,
    tid: &str,
) -> Result<User, Response> {
    let rkey = format!("annexprime:{}:user:{}", db.main_ks, id);
    let mut loaded: Option<User> = None;

    if let Some(entry) = auth.hot_users.get(&rkey) {
        if entry.0.elapsed() < USER_CACHE_TTL && entry.1.id == id {
            loaded = Some(entry.1.clone());
        }
    }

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
        let id_key = encode_str_key(id);
        match db.get_doc_raw(&db.main_ks, "users", &id_key).await {
            Ok(Some((raw, _, _))) => {
                if let Ok(u) = decode_user_bson(&raw) {
                    let _ = redis.set_bytes_ex(&rkey, &raw, 20).await;
                    auth.hot_users.insert(rkey, (Instant::now(), u.clone()));
                    loaded = Some(u);
                } else {
                    return Err(fail_resp(500, "Something went wrong"));
                }
            }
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

pub async fn load_company(
    db: &DocDb,
    auth: &AuthState,
    tid: &str,
) -> Result<Company, anyhow::Error> {
    if let Some(entry) = auth.hot_companies.get(tid) {
        if entry.0.elapsed() < COMPANY_CACHE_TTL {
            return Ok(entry.1.clone());
        }
    }
    let id_key = encode_str_key(tid);
    let Some((raw, _, _)) = db.get_doc_raw(&db.main_ks, "companies", &id_key).await? else {
        anyhow::bail!("company not found");
    };
    let co = decode_company_bson(&raw)?;
    auth.hot_companies
        .insert(tid.to_string(), (Instant::now(), co.clone()));
    Ok(co)
}

fn decode_user_bson(raw: &[u8]) -> anyhow::Result<User> {
    let doc: Document = bson::from_slice(raw)?;
    let firms = match doc.get("firms") {
        Some(Bson::Array(arr)) => arr
            .iter()
            .filter_map(|v| v.as_str().map(ToString::to_string))
            .collect(),
        _ => Vec::new(),
    };
    let suspended_why = match doc.get("susp") {
        Some(Bson::Document(s)) => Some(s.get_str("why").unwrap_or_default().to_string()),
        _ => None,
    };
    Ok(User {
        id: doc.get_str("_id").unwrap_or_default().to_string(),
        tenant_id: doc.get_str("tid").unwrap_or_default().to_string(),
        role: doc.get_str("role").unwrap_or_default().to_string(),
        active: doc.get_bool("active").unwrap_or(false),
        root: doc.get_bool("root").unwrap_or(false),
        ai_full: doc.get_bool("ai_full").unwrap_or(false),
        firms,
        deleted: matches!(doc.get("del_at"), Some(Bson::DateTime(_))),
        suspended_why,
    })
}

pub fn decode_company_bson(raw: &[u8]) -> anyhow::Result<Company> {
    let doc: Document = bson::from_slice(raw)?;
    let get_i64 = |d: &Document, k: &str| -> i64 {
        match d.get(k) {
            Some(Bson::Int64(v)) => *v,
            Some(Bson::Int32(v)) => *v as i64,
            Some(Bson::Double(v)) => *v as i64,
            _ => 0,
        }
    };
    let mut default_metal = String::new();
    let mut rack_low_mg = 0i64;
    let mut aes_send_off = false;
    let mut aes_receive_off = false;
    let mut metals = Vec::new();
    if let Ok(set) = doc.get_document("set") {
        default_metal = metal_from_bson(set.get_str("c").unwrap_or_default());
        rack_low_mg = get_i64(set, "rl_wt");
        aes_send_off = set.get_bool("aes_s_off").unwrap_or(false);
        aes_receive_off = set.get_bool("aes_r_off").unwrap_or(false);
        if let Ok(arr) = set.get_array("metals") {
            for item in arr {
                if let Some(m) = item.as_document() {
                    metals.push(MetalSetting {
                        name: m.get_str("name").unwrap_or_default().to_string(),
                        kind: m.get_str("type").unwrap_or_default().to_string(),
                        unit: m.get_str("unit").unwrap_or_default().to_string(),
                        sale_rate_paise: get_i64(m, "s_rate"),
                        purchase_rate_paise: get_i64(m, "p_rate"),
                        sale_wastage_bps: get_i64(m, "s_wst"),
                        purchase_wastage_bps: get_i64(m, "p_wst"),
                    });
                }
            }
        }
    }
    let mut work_templates = Vec::new();
    if let Ok(arr) = doc.get_array("w_tpl") {
        for item in arr {
            if let Some(t) = item.as_document() {
                work_templates.push(WorkTemplate {
                    id: t.get_str("id").unwrap_or_default().to_string(),
                    name: t.get_str("name").unwrap_or_default().to_string(),
                    kind: t.get_str("type").unwrap_or_default().to_string(),
                    days: get_i64(t, "days") as i32,
                });
            }
        }
    }
    let mut range_groups = Vec::new();
    if let Ok(arr) = doc.get_array("r_grp") {
        for item in arr {
            if let Some(g) = item.as_document() {
                let product_ids = match g.get("pro_ids") {
                    Some(Bson::Array(pids)) => pids
                        .iter()
                        .filter_map(|v| v.as_str().map(ToString::to_string))
                        .collect(),
                    _ => Vec::new(),
                };
                let mut product_mins = HashMap::new();
                if let Ok(pmin) = g.get_document("p_min") {
                    for (k, v) in pmin {
                        let val = match v {
                            Bson::Int64(n) => *n,
                            Bson::Int32(n) => *n as i64,
                            Bson::Double(n) => *n as i64,
                            _ => 0,
                        };
                        product_mins.insert(k.clone(), val);
                    }
                }
                range_groups.push(RangeGroup {
                    id: g.get_str("id").unwrap_or_default().to_string(),
                    name: g.get_str("name").unwrap_or_default().to_string(),
                    metal: metal_from_bson(g.get_str("c").unwrap_or_default()),
                    parent: g.get_str("par").unwrap_or_default().to_string(),
                    min_touch_bps: get_i64(g, "min_t"),
                    max_touch_bps: get_i64(g, "max_t"),
                    min_stock_mg: get_i64(g, "min_wt"),
                    product_ids,
                    product_mins,
                });
            }
        }
    }
    Ok(Company {
        id: doc.get_str("_id").unwrap_or_default().to_string(),
        name: doc.get_str("name").unwrap_or_default().to_string(),
        default_metal,
        rack_low_mg,
        aes_send_off,
        aes_receive_off,
        metals,
        work_templates,
        range_groups,
    })
}
