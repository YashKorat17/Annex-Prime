//! The activity log: every change is kept in audit with who, when, from where and what changed, and, once it is
//! committed, as one JSON line in LOG_DIR/<YYYY-MM-DD>.jsonl (India's day). The files are only ever appended to:
//! deleting a company or restoring a backup takes its entries out of the database but never out of them.

use std::collections::{BTreeSet, HashMap};
use std::future::Future;
use std::io::Write;
use std::sync::{Arc, Weak};
use std::time::Duration;

use bson::{Bson, Document};
use parking_lot::Mutex;
use serde::Serialize;
use serde_json::{Map, Value};
use tokio::sync::mpsc;

use super::util::{bound, ist_day, new_id, now};
use super::web::{Ctx, E};
use super::A;
use crate::db::DbError;
use crate::m::Time;
use crate::mdl::{Any, Audit, AuditChange, Record};
use crate::models::is_zero_i64;

tokio::task_local! {
    /// BATCH holds a transaction's entries until it commits; a retry starts over.
    static BATCH: Arc<Mutex<Vec<Audit>>>;
}

/// snap is a value's snapshot for the log: its public JSON, which leaves out password hashes and session secrets.
pub fn snap<T: Serialize>(v: &T) -> Value {
    crate::m::json(v)
}

/// rec_snap is a record's snapshot: replies leave out its deletion and settlement, the log keeps them as changes.
pub fn rec_snap(r: &Record) -> Value {
    let mut v = snap(r);
    if let Value::Object(m) = &mut v {
        if r.is_delete {
            m.insert("is_delete".into(), Value::Bool(true));
        }
        if r.is_settle {
            m.insert("is_settle".into(), Value::Bool(true));
        }
    }
    v
}

/// sanitize takes out every key that names a password, secret, token, cookie or authorization, at any depth.
fn sanitize(m: &mut Map<String, Value>) {
    m.retain(|k, _| {
        let n = k.replace(['_', '-'], "").to_lowercase();
        !(n.contains("password") || n.contains("secret") || n.contains("token") || n.contains("cookie") || n == "authorization")
    });
    for v in m.values_mut() {
        match v {
            Value::Object(o) => sanitize(o),
            Value::Array(items) => {
                for x in items {
                    if let Value::Object(o) = x {
                        sanitize(o);
                    }
                }
            }
            _ => {}
        }
    }
}

fn snapshot(v: Option<&Value>) -> Map<String, Value> {
    let mut m = match v {
        Some(Value::Object(o)) => o.clone(),
        _ => Map::new(),
    };
    sanitize(&mut m);
    m
}

/// to_bson is a snapshot value as the log stores it: numbers as doubles, as JSON read them.
pub fn to_bson(v: &Value) -> Bson {
    match v {
        Value::Null => Bson::Null,
        Value::Bool(b) => Bson::Boolean(*b),
        Value::Number(n) => Bson::Double(n.as_f64().unwrap_or(0.0)),
        Value::String(s) => Bson::String(s.clone()),
        Value::Array(a) => Bson::Array(a.iter().map(to_bson).collect()),
        Value::Object(o) => Bson::Document(o.iter().map(|(k, v)| (k.clone(), to_bson(v))).collect::<Document>()),
    }
}

/// changes are the fields that differ between two snapshots, by name.
fn changes(before: &Map<String, Value>, after: &Map<String, Value>) -> Vec<AuditChange> {
    let keys: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    let mut out = Vec::new();
    for k in keys {
        let (old, next) = (before.get(k), after.get(k));
        if old != next {
            out.push(AuditChange { field: k.clone(), before: Any(old.map(to_bson).unwrap_or(Bson::Null)), after: Any(next.map(to_bson).unwrap_or(Bson::Null)) });
        }
    }
    out
}

/// change logs one change by the signed-in person: action, the entity and record, a line for people, and the whole
/// record before and after (Some(snap(&x))).
#[allow(clippy::too_many_arguments)]
pub async fn change(a: &A, c: &Ctx, action: &str, entity: &str, id: &str, detail: &str, before: Option<&Value>, after: Option<&Value>) -> Result<(), DbError> {
    let (old, next) = (snapshot(before), snapshot(after));
    let ch = changes(&old, &next);
    let u = c.user.clone().unwrap_or_default();
    let e = Audit {
        id: new_id(),
        tenant_id: c.tenant().to_string(),
        actor: u.name,
        actor_id: u.id,
        actor_email: u.email,
        actor_role: super::roles::label(&u.role).into(),
        action: action.into(),
        entity: entity.into(),
        record_id: id.into(),
        detail: detail.into(),
        at: now(),
        request_id: c.req_id.clone(),
        ip: c.ip.clone(),
        user_agent: bound(c.ua(), 512),
        method: c.method.to_string(),
        path: bound(&c.path, 1024),
        before: Any(Bson::Document(old.iter().map(|(k, v)| (k.clone(), to_bson(v))).collect())),
        after: Any(Bson::Document(next.iter().map(|(k, v)| (k.clone(), to_bson(v))).collect())),
        changes: ch,
        master: c.master,
        company: String::new(),
        ms: 0,
        wait_ms: 0,
    };
    save(a, e).await
}

/// auto logs a change the app made by itself, with nobody signed in behind it.
#[allow(clippy::too_many_arguments)]
pub async fn auto(a: &A, tid: &str, action: &str, entity: &str, id: &str, detail: &str, before: Option<&Value>, after: Option<&Value>) -> Result<(), DbError> {
    let (old, next) = (snapshot(before), snapshot(after));
    let ch = changes(&old, &next);
    let e = Audit {
        id: new_id(),
        tenant_id: tid.to_string(),
        actor: "Automatic".into(),
        action: action.into(),
        entity: entity.into(),
        record_id: id.into(),
        detail: bound(detail, 2000),
        at: now(),
        before: Any(Bson::Document(old.iter().map(|(k, v)| (k.clone(), to_bson(v))).collect())),
        after: Any(Bson::Document(next.iter().map(|(k, v)| (k.clone(), to_bson(v))).collect())),
        changes: ch,
        ..Default::default()
    };
    save(a, e).await
}

/// save adds one entry to the activity log, and to the day's file: now, or when its transaction commits.
pub async fn save(a: &A, e: Audit) -> Result<(), DbError> {
    if crate::db::in_tx() {
        let mut e = Some(e);
        if BATCH.try_with(|b| b.lock().push(e.take().expect("entry"))).is_ok() {
            return Ok(());
        }
        if let Some(e) = e {
            return save_now(a, e).await;
        }
        return Ok(());
    }
    save_now(a, e).await
}

/// hold keeps an older module's entry (ops::spawn_audit) with its transaction's, to be written once that commits, and
/// gives it back when no transaction is running.
pub fn hold(entry: Document) -> Option<Document> {
    let Ok(batch) = BATCH.try_with(Arc::clone) else { return Some(entry) };
    match crate::m::from_doc::<Audit>(entry.clone()) {
        Ok(e) => {
            batch.lock().push(e);
            None
        }
        Err(_) => Some(entry),
    }
}

async fn save_now(a: &A, mut e: Audit) -> Result<(), DbError> {
    // Its latency: how long the request that made the change had taken when it was saved.
    (e.ms, e.wait_ms) = (super::reqlog::elapsed_ms().unwrap_or(0), super::reqlog::wait_ms());
    a.db.collection("audit").insert_one(crate::m::to_doc(&e)).await?;
    a.audit_gen.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    keep_logs(a, vec![e]);
    Ok(())
}

/// tx runs f in a transaction: its writes commit together, and the activity-log entries it made reach the log and
/// its files only once it has.
pub async fn tx<T, E, F, Fut>(a: &A, mut f: F) -> Result<T, E>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, E>>,
    E: From<DbError>,
{
    let batch = Arc::new(Mutex::new(Vec::new()));
    let b2 = batch.clone();
    let res = BATCH
        .scope(batch.clone(), async move {
            a.dbc
                .with_transaction(move || {
                    b2.lock().clear();
                    f()
                })
                .await
        })
        .await;
    if res.is_ok() {
        let mut entries = std::mem::take(&mut *batch.lock());
        // Each entry's latency: how long its request had taken when the change committed.
        if let Some(ms) = super::reqlog::elapsed_ms() {
            let wait = super::reqlog::wait_ms();
            entries.iter_mut().for_each(|e| (e.ms, e.wait_ms) = (ms, wait));
        }
        if !entries.is_empty() {
            keep_logs(a, entries.clone());
            a.audit_gen.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if let Err(mpsc::error::TrySendError::Full(b) | mpsc::error::TrySendError::Closed(b)) = a.audit_q.try_send(entries) {
                let a = a.clone();
                tokio::spawn(async move { write_batch(&a, b).await });
            }
        }
    }
    res
}

/// rehearse runs f in a transaction as tx does, and then takes all of it back: nothing is saved or logged. It answers what f
/// answered, so a person can be shown what a change would do, worked out by the very code that makes it.
pub async fn rehearse<T, F, Fut>(a: &A, f: F) -> Result<T, E>
where
    F: Fn() -> Fut,
    Fut: Future<Output = Result<T, E>>,
{
    let batch = Arc::new(Mutex::new(Vec::new()));
    let kept = Mutex::new(None);
    let (logged, out, f) = (batch.clone(), &kept, &f);
    let res = BATCH
        .scope(batch, async move {
            a.dbc
                .with_transaction(move || {
                    logged.lock().clear();
                    *out.lock() = None;
                    async move {
                        let v = f().await?;
                        *out.lock() = Some(v);
                        // An error is what ends a transaction without writing anything.
                        Err::<(), E>(E::Biz("Only a rehearsal".into()))
                    }
                })
                .await
        })
        .await;
    match (kept.into_inner(), res) {
        (Some(v), _) => Ok(v),
        (None, Err(e)) => Err(e),
        (None, Ok(())) => Err(E::Biz("Try again".into())),
    }
}

/// touched is every record the running transaction has changed so far, as the log names it: its kind and its ID.
pub fn touched() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let _ = BATCH.try_with(|b| {
        for e in b.lock().iter() {
            if !out.iter().any(|(k, id)| *k == e.entity && *id == e.record_id) {
                out.push((e.entity.clone(), e.record_id.clone()));
            }
        }
    });
    out
}

/// audit_worker writes committed transactions' entries off the requests' path.
pub async fn audit_worker(a: Weak<super::App>, rx: Arc<tokio::sync::Mutex<mpsc::Receiver<Vec<Audit>>>>) {
    loop {
        let batch = rx.lock().await.recv().await;
        let Some(batch) = batch else { return };
        let Some(a) = a.upgrade() else { return };
        write_batch(&a, batch).await;
    }
}

async fn write_batch(a: &A, batch: Vec<Audit>) {
    if batch.is_empty() {
        return;
    }
    let docs = batch.iter().map(crate::m::to_doc).collect();
    if let Err(e) = a.db.collection("audit").insert_many(docs, false).await {
        tracing::warn!("audit write failed: {e}");
    }
}

/// keep_logs queues entries for the day's file.
/// keep_doc is keep_logs for an entry of the older modules, which build theirs as a document.
pub fn keep_doc(a: &A, entry: Document) {
    match crate::m::from_doc::<Audit>(entry) {
        Ok(e) => keep_logs(a, vec![e]),
        Err(e) => tracing::warn!("activity log file: {e}"),
    }
}

pub fn keep_logs(a: &A, entries: Vec<Audit>) {
    if entries.is_empty() {
        return;
    }
    if let Err(mpsc::error::TrySendError::Full(b) | mpsc::error::TrySendError::Closed(b)) = a.log_q.try_send(entries) {
        let dir = a.cfg.log_dir.clone();
        tokio::task::spawn_blocking(move || {
            let mut files = HashMap::new();
            write_lines(&dir, &b, &mut files);
            for (_, mut w) in files {
                let _ = w.flush();
            }
        });
    }
}

/// LogLine is what the files keep of an entry: who, which company, what, when, from where and what changed. The
/// record's whole before and after stay in the database alone.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LogLine<'a> {
    id: &'a str,
    at: Time,
    #[serde(skip_serializing_if = "str::is_empty")]
    company_id: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    actor: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    actor_id: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    email: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    role: &'a str,
    action: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    entity: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    record_id: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    detail: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    ip: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    agent: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    method: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    path: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    request_id: &'a str,
    #[serde(skip_serializing_if = "<[AuditChange]>::is_empty")]
    changes: &'a [AuditChange],
    #[serde(skip_serializing_if = "is_zero_i64")]
    ms: i64,
    #[serde(skip_serializing_if = "is_zero_i64")]
    wait_ms: i64,
}

type Files = HashMap<String, std::io::BufWriter<std::fs::File>>;

fn write_lines(dir: &str, events: &[Audit], files: &mut Files) {
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    for e in events {
        let line = LogLine {
            id: &e.id,
            at: e.at,
            company_id: &e.tenant_id,
            actor: &e.actor,
            actor_id: &e.actor_id,
            email: &e.actor_email,
            role: &e.actor_role,
            action: &e.action,
            entity: &e.entity,
            record_id: &e.record_id,
            detail: &e.detail,
            ip: &e.ip,
            agent: &e.user_agent,
            method: &e.method,
            path: &e.path,
            request_id: &e.request_id,
            changes: &e.changes,
            ms: e.ms,
            wait_ms: e.wait_ms,
        };
        let Ok(mut raw) = crate::db::mode::with_json(|| serde_json::to_vec(&line)) else { continue };
        raw.push(b'\n');
        let day = ist_day(e.at.chrono());
        if !files.contains_key(&day) {
            if files.len() >= 4 {
                for (_, mut w) in files.drain() {
                    let _ = w.flush();
                }
            }
            let path = std::path::Path::new(dir).join(format!("{day}.jsonl"));
            let mut o = std::fs::OpenOptions::new();
            o.append(true).create(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
            match o.open(path) {
                Ok(f) => {
                    files.insert(day.clone(), std::io::BufWriter::with_capacity(64 * 1024, f));
                }
                Err(err) => {
                    tracing::warn!("activity log file: {err}");
                    continue;
                }
            }
        }
        if let Some(w) = files.get_mut(&day) {
            let _ = w.write_all(&raw);
        }
    }
}

/// log_worker appends queued entries to the day's file, flushing four times a second.
pub async fn log_worker(dir: String, mut rx: mpsc::Receiver<Vec<Audit>>) {
    let mut files: Files = HashMap::new();
    let mut tick = tokio::time::interval(Duration::from_millis(250));
    loop {
        tokio::select! {
            got = rx.recv() => match got {
                Some(b) => write_lines(&dir, &b, &mut files),
                None => break,
            },
            _ = tick.tick() => {
                for w in files.values_mut() {
                    let _ = w.flush();
                }
            }
        }
    }
    for (_, mut w) in files {
        let _ = w.flush();
    }
}

