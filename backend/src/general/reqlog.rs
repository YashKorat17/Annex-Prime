//! The request log (v1.72): every request to the API, reads too, with who sent it, for which company, how it ended
//! and how long it took. guard::global measures each request and queues its entry here; one writer takes the queue in
//! batches and writes them to the requests collection (kept 90 days by its TTL index) by plain appends, and to
//! LOG_DIR/requests/<YYYY-MM-DD>.jsonl (India's day), only ever appended to and kept for good. A request never waits on
//! its log: when the queue is full its entry is dropped, counted, and the count said in the server's log.
//!
//! The activity log (audit.rs) keeps what changed; each of its entries now carries the latency of the request that
//! made it (ms), read from the same request clock.

use std::collections::HashMap;
use std::future::Future;
use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::http::Method;
use bson::doc;
use parking_lot::Mutex;
use serde::Serialize;
use serde_json::json;
use tokio::sync::{mpsc, Semaphore};

use super::guard::require_write;
use super::util::{bound, ist_day, new_id, now};
use super::web::{fail, ok, Ctx, Res};
use super::A;
use crate::db::FindOpts;
use crate::m::Time;
use crate::mdl::ReqLog;

/// How long the database keeps a request (the requests collection's TTL index): 90 days. The day files keep them all.
pub const KEEP_SECS: i32 = 90 * 24 * 3600;
/// The most requests one page of the log lists, and how many it lists unless asked.
const PAGE_MAX: i64 = 50;
const PAGE_DEFAULT: i64 = 50;

/// Who sent a request, once a sign-in check has read the session.
#[derive(Clone, Default)]
struct Who {
    tid: String,
    uid: String,
    name: String,
    role: String,
}

/// Here is the request being answered: when it started, what it asks, and who sent it.
pub struct Here {
    start: Instant,
    method: Method,
    path: String,
    who: Mutex<Option<Who>>,
    /// How many milliseconds of its time the server waited for the rest of the request, which a slow line sends late.
    wait: AtomicU64,
}

impl Here {
    pub fn new(start: Instant, method: &Method, path: &str) -> Arc<Here> {
        Arc::new(Here { start, method: method.clone(), path: path.to_string(), who: Mutex::new(None), wait: AtomicU64::new(0) })
    }

    /// waited notes how long the request's body took to arrive.
    pub fn waited(&self, took: Duration) {
        self.wait.store(took.as_millis() as u64, Ordering::Relaxed);
    }
}

/// asked is the method and path of the request being answered, for the older modules' sign-in check, which is given
/// only its headers; None outside a request.
pub fn asked() -> Option<(Method, String)> {
    REQ.try_with(|h| (h.method.clone(), h.path.clone())).ok()
}

tokio::task_local! {
    /// REQ is the request this task is answering: guard::global sets it around the route's handler, so the sign-in
    /// checks can say who sent it and the activity log can read how long it has taken.
    static REQ: Arc<Here>;
}

/// within runs a request's handling with its clock and identity in reach (REQ).
pub async fn within<F: Future>(here: Arc<Here>, f: F) -> F::Output {
    REQ.scope(here, f).await
}

/// identify notes who sent the request being answered: the company, the person, their name and role. The sign-in
/// checks call it (the app's guard and the older modules' authenticate_actor_ex); outside a request it does nothing.
pub fn identify(tid: &str, uid: &str, name: &str, role: &str) {
    if tid.is_empty() {
        return;
    }
    let _ = REQ.try_with(|h| *h.who.lock() = Some(Who { tid: tid.into(), uid: uid.into(), name: name.into(), role: super::roles::label(role).into() }));
}

/// elapsed_ms is how long the request being answered has taken so far, in milliseconds; None outside a request.
pub fn elapsed_ms() -> Option<i64> {
    REQ.try_with(|h| h.start.elapsed().as_millis() as i64).ok()
}

/// wait_ms is how much of that time the server waited for the request itself to arrive; 0 outside a request.
pub fn wait_ms() -> i64 {
    REQ.try_with(|h| h.wait.load(Ordering::Relaxed) as i64).unwrap_or(0)
}

/// One request as guard::global saw it.
pub struct Seen<'a> {
    pub method: &'a str,
    pub path: &'a str,
    pub route: &'a str,
    pub status: u16,
    pub took: Duration,
    pub ip: &'a str,
    pub agent: &'a str,
    pub req_id: &'a str,
    pub master: bool,
}

/// DROPPED counts the entries a full queue turned away since the last warning about them.
static DROPPED: AtomicU64 = AtomicU64::new(0);

/// record queues a finished request's entry for the log. It never waits: a full queue drops it (and counts it).
pub fn record(a: &A, here: &Here, s: Seen) {
    let who = here.who.lock().clone().unwrap_or_default();
    // A link to a shared file or a care ticket opens for whoever holds its token: the log keeps the route, not the token.
    let path = if s.path.starts_with("/api/public/storage/") || s.path.starts_with("/api/public/care/") { s.route } else { s.path };
    let e = ReqLog {
        id: new_id(),
        tenant_id: who.tid,
        at: now(),
        actor: who.name,
        actor_id: who.uid,
        actor_role: who.role,
        method: s.method.to_string(),
        path: bound(path, 512),
        route: if s.route == path { String::new() } else { bound(s.route, 200) },
        status: s.status as i64,
        ms: s.took.as_millis() as i64,
        wait_ms: here.wait.load(Ordering::Relaxed) as i64,
        ip: s.ip.to_string(),
        user_agent: bound(s.agent, 256),
        request_id: s.req_id.to_string(),
        master: s.master,
    };
    if a.req_q.try_send(e).is_err() {
        DROPPED.fetch_add(1, Ordering::Relaxed);
    }
}

/// The line the day's file keeps of a request: everything the database keeps, the company with it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Line<'a> {
    id: &'a str,
    at: Time,
    #[serde(skip_serializing_if = "str::is_empty")]
    company_id: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    actor: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    actor_id: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    role: &'a str,
    method: &'a str,
    path: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    route: &'a str,
    status: i64,
    ms: i64,
    #[serde(skip_serializing_if = "none")]
    wait_ms: i64,
    #[serde(skip_serializing_if = "str::is_empty")]
    ip: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    agent: &'a str,
    request_id: &'a str,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    master: bool,
}

fn none(n: &i64) -> bool {
    *n == 0
}

/// A day's file and how long it is.
type Files = HashMap<String, (std::io::BufWriter<std::fs::File>, u64)>;

/// MAX_OPEN is how long a day's file grows with requests of nobody signed in: past it, only those of the companies are
/// written, so a flood from outside cannot fill the disk the databases are on.
const MAX_OPEN: u64 = 512 << 20;

/// write_lines appends entries to their day's file in LOG_DIR/requests (mode 600), holding at most four days open.
fn write_lines(dir: &std::path::Path, batch: &[ReqLog], files: &mut Files) {
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    for e in batch {
        let line = Line {
            id: &e.id,
            at: e.at,
            company_id: &e.tenant_id,
            actor: &e.actor,
            actor_id: &e.actor_id,
            role: &e.actor_role,
            method: &e.method,
            path: &e.path,
            route: &e.route,
            status: e.status,
            ms: e.ms,
            wait_ms: e.wait_ms,
            ip: &e.ip,
            agent: &e.user_agent,
            request_id: &e.request_id,
            master: e.master,
        };
        let Ok(mut raw) = crate::db::mode::with_json(|| serde_json::to_vec(&line)) else { continue };
        raw.push(b'\n');
        let day = ist_day(e.at.chrono());
        if !files.contains_key(&day) {
            if files.len() >= 4 {
                for (_, (mut w, _)) in files.drain() {
                    let _ = w.flush();
                }
            }
            let mut o = std::fs::OpenOptions::new();
            o.append(true).create(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
            match o.open(dir.join(format!("{day}.jsonl"))) {
                Ok(f) => {
                    let long = f.metadata().map_or(0, |m| m.len());
                    files.insert(day.clone(), (std::io::BufWriter::with_capacity(64 * 1024, f), long));
                }
                Err(err) => {
                    tracing::warn!("request log file: {err}");
                    continue;
                }
            }
        }
        if let Some((w, long)) = files.get_mut(&day) {
            if e.tenant_id.is_empty() && *long > MAX_OPEN {
                continue;
            }
            *long += raw.len() as u64;
            let _ = w.write_all(&raw);
        }
    }
}

/// worker takes the queue in batches of up to 500: it appends them to the day's file at once and to the database
/// with at most 8 batches in flight, flushing the files four times a second. It ends when the queue closes.
pub async fn worker(a: std::sync::Weak<super::App>, dir: String, mut rx: mpsc::Receiver<ReqLog>) {
    let dir = std::path::Path::new(&dir).join("requests");
    let mut files: Files = HashMap::new();
    let mut tick = tokio::time::interval(Duration::from_millis(250));
    let mut warned = Instant::now();
    let flights = Arc::new(Semaphore::new(8));
    loop {
        let first = tokio::select! {
            got = rx.recv() => match got {
                Some(e) => e,
                None => break,
            },
            _ = tick.tick() => {
                for (w, _) in files.values_mut() {
                    let _ = w.flush();
                }
                let lost = DROPPED.load(Ordering::Relaxed);
                if lost > 0 && warned.elapsed() > Duration::from_secs(60) {
                    DROPPED.fetch_sub(lost, Ordering::Relaxed);
                    warned = Instant::now();
                    tracing::warn!("request log: {lost} requests went unlogged, the queue being full");
                }
                continue;
            }
        };
        let mut batch = vec![first];
        while batch.len() < 500 {
            match rx.try_recv() {
                Ok(e) => batch.push(e),
                Err(_) => break,
            }
        }
        write_lines(&dir, &batch, &mut files);
        // Requests with no company (signed out, public pages) are only in the files: the database's log is read by company.
        let docs: Vec<bson::Document> = batch.iter().filter(|e| !e.tenant_id.is_empty()).map(crate::m::to_doc).collect();
        let Some(app) = a.upgrade() else { break };
        if docs.is_empty() {
            continue;
        }
        let Ok(seat) = flights.clone().acquire_owned().await else { break };
        tokio::spawn(async move {
            if let Err(e) = app.db.collection("requests").append_many(docs).await {
                tracing::warn!("request log write failed: {e}");
            }
            drop(seat);
        });
    }
    for (_, (mut w, _)) in files {
        let _ = w.flush();
    }
}

/// list: GET /api/requests?before=<ms>&beforeId=&limit= — the company's requests, newest first, at most 50 a page
/// (50 unless asked), each with who sent it, what it asked, its status and how long it took (ms). The next page starts
/// before the last one listed (next: {before, beforeId}). Owners and administrators read it, as the activity log.
pub async fn list(a: A, c: Ctx) -> Res {
    require_write(&c, "team")?;
    let limit = c.query_or("limit", "").parse::<i64>().unwrap_or(PAGE_DEFAULT);
    if !(1..=PAGE_MAX).contains(&limit) {
        return Err(fail(400, format!("A page lists 1 to {PAGE_MAX} requests")));
    }
    let mut filter = doc! {"tid": c.tenant()};
    let before = c.query("before").parse::<i64>().ok().filter(|v| *v > 0);
    let before_id = c.query("beforeId").to_string();
    if let Some(ms) = before {
        filter.insert("at", doc! {"$lte": Time::from_ms(ms).bson()});
    }
    // Requests of the same millisecond as the last one listed come after it (by ID, newest first): a few spare rows
    // cover them.
    let rows = a
        .db
        .collection("requests")
        .find_as::<ReqLog>(filter, FindOpts::new().sort(doc! {"at": -1, "_id": -1}).limit(limit + 9))
        .await
        .map_err(|e| {
            tracing::error!("request log: {e}");
            fail(500, "The request log cannot be read just now")
        })?;
    let mut rows: Vec<ReqLog> = rows
        .into_iter()
        .filter(|r| !r.master)
        .filter(|r| match before {
            Some(ms) if r.at.ms() == ms => !before_id.is_empty() && r.id < before_id,
            _ => true,
        })
        .collect();
    let more = rows.len() as i64 > limit;
    rows.truncate(limit as usize);
    let next = if more { rows.last().map(|r| json!({"before": r.at.ms(), "beforeId": r.id})) } else { None };
    ok(200, &format!("{} requests", rows.len()), &json!({"rows": crate::m::json(&rows), "next": next}))
}
