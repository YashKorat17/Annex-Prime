use std::convert::Infallible;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant, UNIX_EPOCH};

use axum::body::Body;
use axum::extract::{Query, Request, State};
use axum::http::header::{
    ACCEPT_ENCODING, CACHE_CONTROL, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_SECURITY_POLICY,
    CONTENT_TYPE, ETAG, IF_NONE_MATCH, LOCATION, RANGE, VARY,
};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::response::sse::{Event, Sse};
use axum::response::{IntoResponse, Response};
use axum::Json;
use bytes::Bytes;
use dashmap::DashMap;
use futures::stream::StreamExt;
use redis::AsyncCommands;
use serde::Deserialize;
use serde_json::json;
use tokio::sync::{broadcast, mpsc, Notify};
use tokio_stream::wrappers::ReceiverStream;

use crate::auth::{authenticate_actor_live, enforce_rate_limit_named, fail_resp};
use crate::cache::RedisCache;
use crate::handlers::AppState;
use crate::settings::on_master;

const STATUS_FRESH: Duration = Duration::from_secs(3);
const STATIC_HTML_FRESH: Duration = Duration::from_secs(15);
const STATIC_CACHE_CAP: usize = 512;
const STATIC_CACHE_MAX_BYTES: u64 = 2 * 1024 * 1024;
const MAX_STREAMS: usize = 30;
const LIVE_PING_SECS: u64 = 25;
const STATIC_CSP: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; img-src 'self' data: blob:; media-src 'self' blob:; style-src 'self' 'unsafe-inline'; font-src 'self' data:; frame-src 'self' blob:; object-src 'self' blob:; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

static STATUS_STATE: LazyLock<std::sync::Mutex<(Option<(Instant, bool)>, bool)>> =
    LazyLock::new(|| std::sync::Mutex::new((None, false)));
static STATUS_NOTIFY: LazyLock<Notify> = LazyLock::new(Notify::new);
static LIVE_STREAMS: LazyLock<DashMap<String, usize>> = LazyLock::new(DashMap::new);
static LIVE_HUB: LazyLock<DashMap<String, broadcast::Sender<String>>> = LazyLock::new(DashMap::new);
static HUB_STARTED: AtomicBool = AtomicBool::new(false);

struct CachedStatic {
    ctype: &'static str,
    etag: String,
    immutable: bool,
    raw: Bytes,
    gz: Option<Bytes>,
    cached_at: Instant,
}

static STATIC_CACHE: LazyLock<DashMap<String, Arc<CachedStatic>>> = LazyLock::new(DashMap::new);

#[derive(Deserialize, Default)]
pub struct LiveQuery {
    #[serde(default)]
    pub token: Option<String>,
}

struct StreamGuard {
    who: String,
}

impl StreamGuard {
    fn acquire(who: String) -> Option<Self> {
        let mut entry = LIVE_STREAMS.entry(who.clone()).or_insert(0);
        if *entry >= MAX_STREAMS {
            return None;
        }
        *entry += 1;
        Some(Self { who })
    }
}

impl Drop for StreamGuard {
    fn drop(&mut self) {
        let mut remove = false;
        if let Some(mut entry) = LIVE_STREAMS.get_mut(&self.who) {
            if *entry <= 1 {
                remove = true;
            } else {
                *entry -= 1;
            }
        }
        if remove {
            LIVE_STREAMS.remove(&self.who);
        }
    }
}

fn site_base(state: &AppState, headers: &HeaderMap) -> String {
    if !state.cfg.domain.is_empty() {
        return format!("https://{}", state.cfg.domain);
    }
    let host = headers.get("host").and_then(|v| v.to_str().ok()).unwrap_or("localhost");
    let scheme = if headers.get("x-forwarded-proto").and_then(|v| v.to_str().ok()) == Some("https") {
        "https"
    } else {
        "http"
    };
    format!("{scheme}://{host}")
}

fn escape_xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// `GET /api/status` — 3s cached ScyllaDB + Redis health check (singleflight, non-blocking).
pub async fn status(State(state): State<Arc<AppState>>) -> Response {
    let mut is_leader = false;
    let cached_ok = {
        let mut g = STATUS_STATE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, last_ok)) = g.0 {
            if at.elapsed() < STATUS_FRESH {
                Some(last_ok)
            } else if !g.1 {
                g.1 = true;
                is_leader = true;
                None
            } else {
                None
            }
        } else if !g.1 {
            g.1 = true;
            is_leader = true;
            None
        } else {
            None
        }
    };

    let ok = if let Some(v) = cached_ok {
        v
    } else if is_leader {
        let res = tokio::time::timeout(Duration::from_secs(2), async {
            let (db_res, redis_res) = tokio::join!(state.db.ping(), state.redis.ping());
            db_res.is_ok() && redis_res.is_ok()
        })
        .await
        .unwrap_or(false);
        {
            let mut g = STATUS_STATE.lock().unwrap_or_else(|e| e.into_inner());
            g.0 = Some((Instant::now(), res));
            g.1 = false;
        }
        STATUS_NOTIFY.notify_waiters();
        res
    } else {
        let _ = tokio::time::timeout(Duration::from_secs(2), STATUS_NOTIFY.notified()).await;
        STATUS_STATE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .0
            .map(|(_, ok)| ok)
            .unwrap_or(false)
    };

    if ok {
        (StatusCode::OK, Json(json!({ "app": "AnnexOne", "status": "ok" }))).into_response()
    } else {
        (StatusCode::SERVICE_UNAVAILABLE, Json(json!({ "app": "AnnexOne", "status": "down" }))).into_response()
    }
}

/// `GET /robots.txt` — disallows crawling on master host, allows public marketing pages on app host.
pub async fn robots(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let body = if on_master(&state, &headers) {
        "User-agent: *\nDisallow: /\n".to_string()
    } else {
        format!(
            "User-agent: *\nAllow: /$\nAllow: /plans\nAllow: /downloads\nAllow: /privacy\nAllow: /terms\nDisallow: /api/\nDisallow: /login\nDisallow: /register\nDisallow: /s/\nDisallow: /c/\nDisallow: /t/\nDisallow: /pay/\nDisallow: /m\nSitemap: {}/sitemap.xml\n",
            site_base(&state, &headers)
        )
    };
    let mut resp = (StatusCode::OK, body).into_response();
    resp.headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static("text/plain; charset=utf-8"));
    resp
}

/// `GET /sitemap.xml` — public site sitemap (404 on master host).
pub async fn sitemap(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if on_master(&state, &headers) {
        return fail_resp(404, "Not found");
    }
    let base = site_base(&state, &headers);
    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n",
    );
    for p in ["/", "/plans", "/downloads"] {
        xml.push_str("<url><loc>");
        xml.push_str(&escape_xml(&format!("{base}{p}")));
        xml.push_str("</loc></url>\n");
    }
    xml.push_str("</urlset>\n");
    let mut resp = (StatusCode::OK, xml).into_response();
    resp.headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/xml; charset=utf-8"));
    resp
}

async fn session_still_exists(state: &AppState, sess_key: &str) -> bool {
    if !state.redis.enabled {
        return true;
    }
    let Some(mut conn) = state.redis.conn() else {
        return true;
    };
    conn.exists::<_, i64>(sess_key).await.map(|n| n > 0).unwrap_or(true)
}

fn ensure_hub_started(redis: &RedisCache, db: &str) {
    if !redis.enabled
        || HUB_STARTED
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
    {
        return;
    }
    let redis = redis.clone();
    let prefix = format!("annexprime:{db}:live:");
    let pattern = format!("{prefix}*");
    tokio::spawn(async move {
        loop {
            let Ok(mut pubsub) = redis.pubsub().await else {
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            };
            if pubsub.psubscribe(&pattern).await.is_err() {
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            }
            let mut msgs = pubsub.into_on_message();
            while let Some(msg) = msgs.next().await {
                let chan = msg.get_channel_name();
                let Some(tid) = chan.strip_prefix(&prefix) else { continue };
                let Ok(payload) = msg.get_payload::<String>() else { continue };
                let sender = LIVE_HUB.get(tid).map(|s| s.clone());
                if let Some(tx) = sender {
                    if tx.send(payload).is_err() {
                        LIVE_HUB.remove(tid);
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    });
}

/// `GET /api/live` — multiplexed SSE stream backed by a single shared Redis PubSub subscriber.
pub async fn live_events(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<LiveQuery>,
) -> Response {
    let master = on_master(&state, &headers);
    let (actor, sess, sess_key) = match authenticate_actor_live(
        &headers,
        q.token.as_deref(),
        &state.db,
        &state.redis,
        &state.auth,
        true,
    )
    .await
    {
        Ok(v) => v,
        Err(r) => return r,
    };
    if sess.master != master {
        return fail_resp(401, "Please sign in");
    }
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await {
        return r;
    }
    if !state.redis.enabled {
        return fail_resp(503, "Live updates are unavailable");
    }
    let Some(guard) = StreamGuard::acquire(actor.user_id.clone()) else {
        return fail_resp(429, "Too many open pages; close some tabs and try again");
    };
    ensure_hub_started(&state.redis, &state.cfg.database);

    let tid = actor.tenant_id.clone();
    let mut hub_rx = {
        let sender = LIVE_HUB
            .entry(tid.clone())
            .or_insert_with(|| broadcast::channel(128).0)
            .clone();
        sender.subscribe()
    };

    let (tx, rx) = mpsc::channel::<Result<Event, Infallible>>(64);
    let st = Arc::clone(&state);
    tokio::spawn(async move {
        let _guard = guard;
        if tx.send(Ok(Event::default().comment("connected"))).await.is_err() {
            return;
        }
        let mut ping = tokio::time::interval_at(
            tokio::time::Instant::now() + Duration::from_secs(LIVE_PING_SECS),
            Duration::from_secs(LIVE_PING_SECS),
        );
        ping.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

        loop {
            let check_session = tokio::select! {
                _ = tx.closed() => break,
                res = hub_rx.recv() => {
                    match res {
                        Ok(payload) => {
                            let should_check = payload.contains("\"area\":\"devices\"");
                            if tx.send(Ok(Event::default().data(payload))).await.is_err() {
                                break;
                            }
                            should_check
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => {
                            if tx.send(Ok(Event::default().data(r#"{"area":"all"}"#))).await.is_err() {
                                break;
                            }
                            false
                        }
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
                _ = ping.tick() => {
                    if tx.send(Ok(Event::default().comment("ping"))).await.is_err() {
                        break;
                    }
                    true
                }
            };
            if check_session && !session_still_exists(&st, &sess_key).await {
                let _ = tx.send(Ok(Event::default().data(r#"{"area":"signed-out"}"#))).await;
                break;
            }
        }
        if let Some(sender) = LIVE_HUB.get(&tid).map(|s| s.clone()) {
            if sender.receiver_count() == 0 {
                LIVE_HUB.remove(&tid);
            }
        }
    });

    let mut resp = Sse::new(ReceiverStream::new(rx)).into_response();
    resp.headers_mut()
        .insert(HeaderName::from_static("x-accel-buffering"), HeaderValue::from_static("no"));
    resp
}

fn static_content_type(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("html") => "text/html; charset=utf-8",
        Some("js") | Some("mjs") => "application/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("json") => "application/json; charset=utf-8",
        Some("wasm") => "application/wasm",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        Some("ttf") => "font/ttf",
        Some("txt") => "text/plain; charset=utf-8",
        Some("xml") => "application/xml; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn clean_static_rel(raw_path: &str) -> Option<PathBuf> {
    if raw_path.contains('\\') || raw_path.contains(':') || raw_path.contains('\0') {
        return None;
    }
    let decoded = urlencoding::decode(raw_path).ok()?;
    if decoded.contains('\\') || decoded.contains(':') || decoded.contains('\0') {
        return None;
    }
    let mut rel = PathBuf::new();
    for seg in decoded.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." || seg.starts_with('.') {
            return None;
        }
        rel.push(seg);
    }
    if rel.components().all(|c| matches!(c, Component::Normal(_))) {
        Some(rel)
    } else {
        None
    }
}

fn add_static_security_headers(headers: &mut HeaderMap, master: bool, immutable: bool) {
    headers.insert(CONTENT_SECURITY_POLICY, HeaderValue::from_static(STATIC_CSP));
    headers.insert(
        HeaderName::from_static("permissions-policy"),
        HeaderValue::from_static("camera=(self), microphone=(), geolocation=(), payment=()"),
    );
    headers.insert(
        HeaderName::from_static("cross-origin-opener-policy"),
        HeaderValue::from_static("same-origin"),
    );
    headers.insert(
        CACHE_CONTROL,
        if immutable {
            HeaderValue::from_static("public, max-age=31536000, immutable")
        } else {
            HeaderValue::from_static("no-cache")
        },
    );
    if master {
        headers.insert(
            HeaderName::from_static("x-robots-tag"),
            HeaderValue::from_static("noindex, nofollow"),
        );
    }
}

fn etag_for(meta: &std::fs::Metadata) -> String {
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("\"{}-{mtime:x}\"", meta.len())
}

/// Fallback handler serving the built SPA from `state.cfg.static_dir` (`master.html` on `master.*`, `index.html` elsewhere),
/// with path traversal checks, pre-compressed `.gz` support, immutable `/assets/*` caching, and 404 JSON for unmatched `/api/*`.
pub async fn serve_static(State(state): State<Arc<AppState>>, req: Request) -> Response {
    let p = req.uri().path();
    let method = req.method().clone();
    if p.starts_with("/api/") || (method != Method::GET && method != Method::HEAD) {
        return fail_resp(404, "Not found");
    }
    if state.cfg.static_dir.is_empty() {
        return fail_resp(404, "Not found");
    }

    let master = on_master(&state, req.headers());
    if !master && (p == "/m" || p.starts_with("/m/")) {
        let mut resp = StatusCode::MOVED_PERMANENTLY.into_response();
        resp.headers_mut().insert(LOCATION, HeaderValue::from_static("/"));
        return resp;
    }

    let cache_key = format!("{}|{master}|{p}", state.cfg.static_dir);
    let mut entry_opt = STATIC_CACHE
        .get(&cache_key)
        .filter(|e| e.immutable || e.cached_at.elapsed() < STATIC_HTML_FRESH)
        .map(|e| e.clone());

    if entry_opt.is_none() {
        let root = match tokio::fs::canonicalize(&state.cfg.static_dir).await {
            Ok(r) => r,
            Err(_) => return fail_resp(404, "Not found"),
        };
        let page = if master { "master.html" } else { "index.html" };
        let rel_opt = clean_static_rel(p);
        let mut is_asset = false;
        let mut resolved = None;

        if let Some(rel) = rel_opt {
            let rel_str = rel.to_string_lossy();
            let blocked_master = !master && rel_str == "master.html";
            let blocked_index = master && rel_str == "index.html";
            if !rel.as_os_str().is_empty() && !blocked_master && !blocked_index {
                is_asset = rel.starts_with("assets");
                let candidate = root.join(&rel);
                if let Ok(canon) = tokio::fs::canonicalize(&candidate).await {
                    if canon.starts_with(&root) {
                        if let Ok(meta) = tokio::fs::metadata(&canon).await {
                            if meta.is_file() {
                                resolved = Some((canon, meta, is_asset));
                            }
                        }
                    }
                }
            }
        }

        let (file_path, meta, immutable) = match resolved {
            Some(found) => found,
            None => {
                if is_asset {
                    return fail_resp(404, "Not found");
                }
                let fallback = root.join(page);
                let Ok(canon) = tokio::fs::canonicalize(&fallback).await else {
                    return fail_resp(404, "Not found");
                };
                if !canon.starts_with(&root) {
                    return fail_resp(404, "Not found");
                }
                let Ok(meta) = tokio::fs::metadata(&canon).await else {
                    return fail_resp(404, "Not found");
                };
                (canon, meta, false)
            }
        };

        let ctype = static_content_type(&file_path);
        let etag = etag_for(&meta);
        if meta.len() <= STATIC_CACHE_MAX_BYTES {
            if let Ok(raw) = tokio::fs::read(&file_path).await {
                let mut gz = None;
                let mut gz_os = file_path.as_os_str().to_os_string();
                gz_os.push(".gz");
                let gz_candidate = PathBuf::from(gz_os);
                if let Ok(gz_canon) = tokio::fs::canonicalize(&gz_candidate).await {
                    if gz_canon.starts_with(&root) {
                        if let Ok(gz_bytes) = tokio::fs::read(&gz_canon).await {
                            gz = Some(Bytes::from(gz_bytes));
                        }
                    }
                }
                let item = Arc::new(CachedStatic {
                    ctype,
                    etag: etag.clone(),
                    immutable,
                    raw: Bytes::from(raw),
                    gz,
                    cached_at: Instant::now(),
                });
                if STATIC_CACHE.len() >= STATIC_CACHE_CAP {
                    STATIC_CACHE.retain(|_, v| v.immutable);
                    if STATIC_CACHE.len() >= STATIC_CACHE_CAP {
                        STATIC_CACHE.clear();
                    }
                }
                STATIC_CACHE.insert(cache_key, item.clone());
                entry_opt = Some(item);
            }
        }
        if entry_opt.is_none() {
            let if_none_match = req.headers().get(IF_NONE_MATCH).and_then(|v| v.to_str().ok()).unwrap_or("");
            if !if_none_match.is_empty() && if_none_match == etag {
                let mut resp = StatusCode::NOT_MODIFIED.into_response();
                add_static_security_headers(resp.headers_mut(), master, immutable);
                if let Ok(hv) = HeaderValue::from_str(&etag) { resp.headers_mut().insert(ETAG, hv); }
                return resp;
            }
            let body = if method == Method::HEAD {
                Body::empty()
            } else {
                match tokio::fs::read(&file_path).await {
                    Ok(bytes) => Body::from(bytes),
                    Err(_) => return fail_resp(404, "Not found"),
                }
            };
            let mut resp = Response::new(body);
            *resp.status_mut() = StatusCode::OK;
            let h = resp.headers_mut();
            add_static_security_headers(h, master, immutable);
            h.insert(CONTENT_TYPE, HeaderValue::from_static(ctype));
            if let Ok(hv) = HeaderValue::from_str(&etag) { h.insert(ETAG, hv); }
            if let Ok(hv) = HeaderValue::from_str(&meta.len().to_string()) { h.insert(CONTENT_LENGTH, hv); }
            return resp;
        }
    }

    let item = entry_opt.unwrap();
    let if_none_match = req
        .headers()
        .get(IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !if_none_match.is_empty() && if_none_match == item.etag {
        let mut resp = StatusCode::NOT_MODIFIED.into_response();
        add_static_security_headers(resp.headers_mut(), master, item.immutable);
        if let Ok(hv) = HeaderValue::from_str(&item.etag) {
            resp.headers_mut().insert(ETAG, hv);
        }
        return resp;
    }

    let accepts_gzip = req
        .headers()
        .get(ACCEPT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.contains("gzip"));
    let has_range = req.headers().contains_key(RANGE);
    let (bytes, gzipped) = if accepts_gzip && !has_range {
        if let Some(ref g) = item.gz {
            (g.clone(), true)
        } else {
            (item.raw.clone(), false)
        }
    } else {
        (item.raw.clone(), false)
    };

    let len = bytes.len();
    let body = if method == Method::HEAD { Body::empty() } else { Body::from(bytes) };
    let mut resp = Response::new(body);
    *resp.status_mut() = StatusCode::OK;
    let h = resp.headers_mut();
    add_static_security_headers(h, master, item.immutable);
    h.insert(CONTENT_TYPE, HeaderValue::from_static(item.ctype));
    if let Ok(hv) = HeaderValue::from_str(&item.etag) {
        h.insert(ETAG, hv);
    }
    if let Ok(hv) = HeaderValue::from_str(&len.to_string()) {
        h.insert(CONTENT_LENGTH, hv);
    }
    if gzipped {
        h.insert(CONTENT_ENCODING, HeaderValue::from_static("gzip"));
        h.insert(VARY, HeaderValue::from_static("Accept-Encoding"));
    }
    resp
}
