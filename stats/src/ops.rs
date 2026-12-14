use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use bson::{doc, Bson, DateTime as BsonDateTime, Document};
use chrono::{DateTime, FixedOffset, NaiveDate, Utc};
use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::auth::AuthedActor;
use crate::cache::RedisCache;
use crate::config::Config;
use crate::docdb::DocDb;

pub const MAX_MONEY: i64 = 1_000_000_000_000;
pub const MAX_WEIGHT: i64 = 100_000_000_000;

pub fn ist_offset() -> FixedOffset {
    FixedOffset::east_opt(19800).unwrap()
}

pub fn ist_now() -> DateTime<FixedOffset> {
    Utc::now().with_timezone(&ist_offset())
}

pub fn ist_today() -> String {
    ist_now().format("%Y-%m-%d").to_string()
}

pub fn bson_now_ms() -> BsonDateTime {
    BsonDateTime::from_millis(Utc::now().timestamp_millis())
}

pub fn new_uuid() -> String {
    Uuid::new_v4().to_string()
}

pub fn new_token() -> String {
    let mut s = String::with_capacity(64);
    for _ in 0..2 {
        for b in Uuid::new_v4().as_bytes() {
            use std::fmt::Write;
            let _ = write!(s, "{b:02x}");
        }
    }
    s
}

pub fn code_of(prefix: &str, id: &str) -> String {
    let short: String = id.chars().take(8).collect();
    format!("{prefix}-{}", short.to_ascii_uppercase())
}

pub fn rev_of(id: &str, updated_at_ms: i64) -> String {
    if updated_at_ms <= 0 {
        return String::new();
    }
    let mut h = Sha256::new();
    h.update(id.as_bytes());
    h.update(b"|");
    h.update(updated_at_ms.to_string().as_bytes());
    hex::encode(&h.finalize()[..6])
}

#[derive(Debug)]
pub enum AppErr {
    Bad(String),
    NotFound(String),
    Conflict(String),
    TooLarge(String),
    Biz(String),
    TooMany(String),
    BadGateway(String),
    Internal(anyhow::Error),
}

impl From<anyhow::Error> for AppErr {
    fn from(e: anyhow::Error) -> Self {
        let msg = e.to_string();
        if msg.contains("duplicate key") {
            AppErr::Conflict("A record with this value already exists".into())
        } else {
            AppErr::Internal(e)
        }
    }
}

impl AppErr {
    pub fn into_response(self, label: &str) -> Response {
        let (code, msg) = match self {
            AppErr::Bad(m) => (StatusCode::BAD_REQUEST, m),
            AppErr::NotFound(m) => (StatusCode::NOT_FOUND, m),
            AppErr::Conflict(m) => (StatusCode::CONFLICT, m),
            AppErr::TooLarge(m) => (StatusCode::PAYLOAD_TOO_LARGE, m),
            AppErr::Biz(m) => (StatusCode::UNPROCESSABLE_ENTITY, m),
            AppErr::TooMany(m) => (StatusCode::TOO_MANY_REQUESTS, m),
            AppErr::BadGateway(m) => (StatusCode::BAD_GATEWAY, m),
            AppErr::Internal(e) => {
                tracing::error!("{label}: {e:#}");
                (StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong".to_string())
            }
        };
        (code, Json(serde_json::json!({ "error": msg }))).into_response()
    }
}

pub fn ok_val<T: Serialize>(status: StatusCode, message: &str, data: T) -> Response {
    (status, Json(serde_json::json!({ "message": message, "data": data }))).into_response()
}

pub fn ok_json_bytes(status: StatusCode, bytes: Vec<u8>) -> Response {
    let mut resp = Response::new(axum::body::Body::from(bytes));
    *resp.status_mut() = status;
    resp.headers_mut().insert(
        axum::http::header::CONTENT_TYPE,
        HeaderValue::from_static("application/json; charset=utf-8"),
    );
    resp
}

pub fn valid_day(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b[0..4].iter().chain(&b[5..7]).chain(&b[8..10]).all(u8::is_ascii_digit)
        && NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok()
}

pub fn title_words(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for (i, w) in s.split_whitespace().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        let mut chars = w.chars();
        if let Some(first) = chars.next() {
            for c in first.to_uppercase() {
                out.push(c);
            }
            out.extend(chars);
        }
    }
    out
}

pub fn clean_list(items: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    for it in items {
        let t = it.trim();
        if !t.is_empty() && !out.iter().any(|x: &String| x == t) {
            out.push(t.to_string());
        }
    }
    out
}

pub fn half_away(num: i64, den: i64) -> i64 {
    if den <= 0 || num == 0 {
        return 0;
    }
    let abs = num.unsigned_abs() as u128;
    let d = den as u128;
    let q = ((abs + d / 2) / d) as i64;
    if num < 0 { -q } else { q }
}

pub fn round_fine(mg: i64, step: i64) -> i64 {
    if step <= 1 { mg } else { half_away(mg, step) * step }
}

pub fn touch_label(touch_bps: i64) -> String {
    let whole = touch_bps / 100;
    let frac = (touch_bps % 100).abs();
    if frac == 0 {
        format!("{whole}%")
    } else if frac % 10 == 0 {
        format!("{whole}.{}%", frac / 10)
    } else {
        format!("{whole}.{frac:02}%")
    }
}

pub fn grams_label(mg: i64) -> String {
    let sign = if mg < 0 { "-" } else { "" };
    let a = mg.unsigned_abs();
    format!("{sign}{}.{:03} g", a / 1000, a % 1000)
}

pub fn qty_label(mg: i64, pcs: i64) -> String {
    if mg == 0 && pcs != 0 {
        return format!("{pcs} pcs");
    }
    let mut s = grams_label(mg);
    if pcs != 0 {
        s.push_str(&format!(" · {pcs} pcs"));
    }
    s
}

pub fn rupees(paise: i64) -> String {
    let sign = if paise < 0 { "-" } else { "" };
    let a = paise.unsigned_abs();
    format!("{sign}₹{}.{:02}", a / 100, a % 100)
}

pub fn valid_phone(p: &str) -> bool {
    let bytes = p.as_bytes();
    if bytes.len() < 7 || bytes.len() > 20 {
        return false;
    }
    let start = if bytes[0] == b'+' { 1 } else { 0 };
    if start >= bytes.len() || !(bytes[start].is_ascii_digit() || bytes[start] == b'(') {
        return false;
    }
    if !bytes[bytes.len() - 1].is_ascii_digit() {
        return false;
    }
    let mut digits = 0usize;
    for &b in &bytes[start..] {
        if b.is_ascii_digit() {
            digits += 1;
        } else if !matches!(b, b' ' | b'(' | b')' | b'-') {
            return false;
        }
    }
    (7..=15).contains(&digits)
}

pub fn valid_email(e: &str) -> bool {
    let e = e.trim();
    if e.len() < 5 || e.len() > 254 || e.contains(char::is_whitespace) {
        return false;
    }
    let Some((local, dom)) = e.split_once('@') else { return false };
    if local.is_empty() || dom.is_empty() || dom.contains('@') || !dom.contains('.') {
        return false;
    }
    !dom.starts_with('.') && !dom.ends_with('.')
}

pub fn clean_storage_name(name: &str) -> String {
    let collapsed: String = name
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        .collect();
    collapsed.trim().to_string()
}

pub fn clean_file_name(name: &str) -> String {
    let norm = name.replace('\\', "/");
    let base = norm.rsplit('/').next().unwrap_or(&norm);
    let mut clean: String = base
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        .collect();
    if clean.len() > 200 {
        let ext = file_ext(&clean);
        let keep = 200usize.saturating_sub(ext.len());
        let mut prefix = clean;
        prefix.truncate(prefix.floor_char_boundary(keep));
        prefix.push_str(&ext);
        clean = prefix;
    }
    clean.trim().to_string()
}

pub fn file_ext(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() && ext.len() <= 15 => {
            format!(".{}", ext.to_ascii_lowercase())
        }
        _ => String::new(),
    }
}

pub fn upload_rel(tid: &str, use_dir: &str, id: &str, ext: &str, at: DateTime<Utc>) -> String {
    format!("{tid}/{use_dir}/{}/{}/{id}{ext}", at.format("%Y"), at.format("%m"))
}

pub fn upload_path(cfg: &Config, rel: &str) -> PathBuf {
    let mut p = PathBuf::from(&cfg.upload_dir);
    for seg in rel.split('/') {
        if !seg.is_empty() {
            p.push(seg);
        }
    }
    p
}

pub fn valid_upload(tid: &str, rel: &str) -> bool {
    if tid.is_empty() || !rel.starts_with(&format!("{tid}/")) || rel.contains('\\') || rel.contains(':') {
        return false;
    }
    let path = Path::new(rel);
    if path.is_absolute() {
        return false;
    }
    path.components().all(|c| matches!(c, Component::Normal(_)))
}

pub fn set_opt_str(d: &mut Document, k: &str, v: &str) {
    if !v.is_empty() {
        d.insert(k, v);
    }
}

pub fn set_opt_i64(d: &mut Document, k: &str, v: i64) {
    if v != 0 {
        d.insert(k, v);
    }
}

pub fn set_opt_bool(d: &mut Document, k: &str, v: bool) {
    if v {
        d.insert(k, true);
    }
}

fn json_to_bson(v: &serde_json::Value) -> Bson {
    match v {
        serde_json::Value::Null => Bson::Null,
        serde_json::Value::Bool(b) => Bson::Boolean(*b),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() { Bson::Int64(i) } else { Bson::Double(n.as_f64().unwrap_or(0.0)) }
        }
        serde_json::Value::String(s) => Bson::String(s.clone()),
        serde_json::Value::Array(a) => Bson::Array(a.iter().map(json_to_bson).collect()),
        serde_json::Value::Object(m) => {
            let mut d = Document::new();
            for (k, val) in m {
                d.insert(k.clone(), json_to_bson(val));
            }
            Bson::Document(d)
        }
    }
}

fn sanitize_map(m: &mut serde_json::Map<String, serde_json::Value>) {
    let drop_keys: Vec<String> = m
        .keys()
        .filter(|k| {
            let norm: String = k.chars().filter(|c| *c != '_' && *c != '-').flat_map(|c| c.to_lowercase()).collect();
            norm.contains("password") || norm.contains("secret") || norm.contains("token") || norm.contains("cookie") || norm == "authorization"
        })
        .cloned()
        .collect();
    for k in drop_keys {
        m.remove(&k);
    }
    for v in m.values_mut() {
        match v {
            serde_json::Value::Object(obj) => sanitize_map(obj),
            serde_json::Value::Array(arr) => {
                for item in arr {
                    if let serde_json::Value::Object(obj) = item {
                        sanitize_map(obj);
                    }
                }
            }
            _ => {}
        }
    }
}

fn to_sanitized_map<T: Serialize>(val: Option<&T>) -> serde_json::Map<String, serde_json::Value> {
    let Some(v) = val else { return serde_json::Map::new() };
    let mut j = serde_json::to_value(v).unwrap_or(serde_json::Value::Null);
    if let serde_json::Value::Object(mut m) = j.take() {
        sanitize_map(&mut m);
        m
    } else {
        serde_json::Map::new()
    }
}

static RUNTIME_LOG_DIR: OnceLock<String> = OnceLock::new();
static RUNTIME_REDIS: OnceLock<RedisCache> = OnceLock::new();

pub fn init_runtime(cfg: &Config, redis: &RedisCache) {
    let _ = RUNTIME_LOG_DIR.set(cfg.log_dir.clone());
    let _ = RUNTIME_REDIS.set(redis.clone());
}

struct AuditJob {
    db: DocDb,
    id: String,
    ev: Document,
    jsonl_line: String,
}

fn audit_tx() -> &'static mpsc::Sender<AuditJob> {
    static TX: OnceLock<mpsc::Sender<AuditJob>> = OnceLock::new();
    TX.get_or_init(|| {
        let (tx, mut rx) = mpsc::channel::<AuditJob>(4096);
        tokio::spawn(async move {
            let mut batch: Vec<AuditJob> = Vec::with_capacity(32);
            while let Some(first) = rx.recv().await {
                batch.push(first);
                while batch.len() < 32 {
                    match rx.try_recv() {
                        Ok(j) => batch.push(j),
                        Err(_) => break,
                    }
                }
                let mut log_buf = String::new();
                for j in batch.drain(..) {
                    if let Err(e) = j.db.insert_doc_append(&j.db.main_ks, "audit", &j.id, &j.ev).await {
                        tracing::warn!("audit write failed: {e:#}");
                    }
                    log_buf.push_str(&j.jsonl_line);
                    log_buf.push('\n');
                }
                if let Some(dir) = RUNTIME_LOG_DIR.get() {
                    if !dir.is_empty() && !log_buf.is_empty() {
                        let day = ist_today();
                        let dir_p = Path::new(dir);
                        let _ = tokio::fs::create_dir_all(dir_p).await;
                        let fp = dir_p.join(format!("{day}.jsonl"));
                        if let Ok(mut f) = tokio::fs::OpenOptions::new().create(true).append(true).open(&fp).await {
                            let _ = f.write_all(log_buf.as_bytes()).await;
                        }
                    }
                }
            }
        });
        tx
    })
}

/// Persists an audit log entry via a bounded async queue (DB + daily JSONL log).
#[allow(clippy::too_many_arguments)]
pub fn spawn_audit<B: Serialize, A: Serialize>(
    db: &DocDb,
    actor: &AuthedActor,
    action: &str,
    entity: &str,
    rec_id: &str,
    detail: &str,
    method: &str,
    path: &str,
    before: Option<&B>,
    after: Option<&A>,
) {
    let b_map = to_sanitized_map(before);
    let a_map = to_sanitized_map(after);
    let mut keys: Vec<String> = b_map.keys().chain(a_map.keys()).cloned().collect();
    keys.sort();
    keys.dedup();
    let mut changes = Vec::new();
    for k in keys {
        let bv = b_map.get(&k);
        let av = a_map.get(&k);
        if bv != av {
            let mut ch = doc! { "field": &k };
            if let Some(x) = bv {
                ch.insert("before", json_to_bson(x));
            }
            if let Some(x) = av {
                ch.insert("after", json_to_bson(x));
            }
            changes.push(Bson::Document(ch));
        }
    }
    let id = new_uuid();
    let now_dt = Utc::now();
    let mut ev = doc! {
        "_id": &id,
        "tid": &actor.tenant_id,
        "actor": &actor.name,
        "act_id": &actor.user_id,
        "act_em": &actor.email,
        "act_role": &actor.role,
        "action": action,
        "entity": entity,
        "rec_id": rec_id,
        "detail": detail,
        "at": BsonDateTime::from_millis(now_dt.timestamp_millis()),
        "ip": &actor.ip,
        "ua": &actor.ua,
        "method": method,
        "path": path,
    };
    if !b_map.is_empty() {
        ev.insert("before", json_to_bson(&serde_json::Value::Object(b_map)));
    }
    if !a_map.is_empty() {
        ev.insert("after", json_to_bson(&serde_json::Value::Object(a_map)));
    }
    if !changes.is_empty() {
        ev.insert("changes", changes);
    }
    let jsonl_line = serde_json::json!({
        "id": &id,
        "at": now_dt.to_rfc3339(),
        "tid": &actor.tenant_id,
        "actor": &actor.name,
        "actorId": &actor.user_id,
        "action": action,
        "entity": entity,
        "recordId": rec_id,
        "detail": detail,
        "ip": &actor.ip,
        "method": method,
        "path": path,
    })
    .to_string();
    let job = AuditJob {
        db: db.clone_arc_fields(),
        id,
        ev,
        jsonl_line,
    };
    if let Err(mpsc::error::TrySendError::Full(job)) = audit_tx().try_send(job) {
        tracing::warn!("audit queue full; flushing {}/{} directly", job.ev.get_str("entity").unwrap_or(""), job.id);
        tokio::spawn(async move {
            let _ = job.db.insert_doc_append(&job.db.main_ks, "audit", &job.id, &job.ev).await;
        });
    }
}

/// Inserts a topbar notification into `notices` matching Go's `a.notice` and publishes live update.
pub async fn create_notice(
    db: &DocDb,
    tid: &str,
    kind: &str,
    text: &str,
    link: &str,
    from: &str,
    ref_code: &str,
) {
    let id = new_uuid();
    let mut d = doc! {
        "_id": &id,
        "tid": tid,
        "kind": kind,
        "text": text,
        "link": link,
        "at": bson_now_ms(),
    };
    set_opt_str(&mut d, "from", from);
    set_opt_str(&mut d, "ref", ref_code);
    if let Err(e) = db.insert_doc_append(&db.main_ks, "notices", &id, &d).await {
        tracing::warn!("notice insert failed for {tid}: {e:#}");
    } else if let Some(r) = RUNTIME_REDIS.get() {
        r.publish_changed(tid, "notices", "", false);
    }
}

/// Sends a plain-text email over pooled SMTP (STARTTLS or implicit TLS on port 465).
pub async fn send_mail(cfg: &Config, to: &str, subject: &str, body: &str) -> Result<(), anyhow::Error> {
    if cfg.smtp_host.is_empty() {
        tracing::info!("SMTP not configured; email to {to}: {subject}");
        return Ok(());
    }
    use lettre::message::header::ContentType;
    use lettre::transport::smtp::authentication::Credentials;
    use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};

    let raw_from = cfg.smtp_from.trim();
    if raw_from.is_empty() {
        anyhow::bail!("SMTP_FROM is empty");
    }
    let from_addr = if raw_from.contains('<') {
        raw_from.to_string()
    } else {
        format!("AnnexOne <{raw_from}>")
    };
    let email = Message::builder()
        .from(from_addr.parse()?)
        .to(to.parse()?)
        .subject(subject)
        .header(ContentType::TEXT_PLAIN)
        .body(body.to_string())?;

    static MAILER_CACHE: OnceLock<Mutex<Option<(String, AsyncSmtpTransport<Tokio1Executor>)>>> = OnceLock::new();
    let cache_key = format!("{}:{}:{}", cfg.smtp_host, cfg.smtp_port, cfg.smtp_user);
    let cache = MAILER_CACHE.get_or_init(|| Mutex::new(None));
    let mailer = {
        let guard = cache.lock().unwrap_or_else(|e| e.into_inner());
        guard.as_ref().filter(|(k, _)| k == &cache_key).map(|(_, t)| t.clone())
    };
    let mailer = match mailer {
        Some(m) => m,
        None => {
            let mut builder = if cfg.smtp_port == 465 {
                AsyncSmtpTransport::<Tokio1Executor>::relay(&cfg.smtp_host)?.port(cfg.smtp_port)
            } else {
                AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&cfg.smtp_host)?.port(cfg.smtp_port)
            };
            builder = builder.timeout(Some(Duration::from_secs(15)));
            if !cfg.smtp_user.is_empty() {
                builder = builder.credentials(Credentials::new(cfg.smtp_user.clone(), cfg.smtp_password.clone()));
            }
            let built = builder.build();
            let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
            *guard = Some((cache_key, built.clone()));
            built
        }
    };
    mailer.send(email).await?;
    Ok(())
}
