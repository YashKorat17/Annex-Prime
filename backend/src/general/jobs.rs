//! Jobs: the work a request leaves behind, done after it has answered and never lost. A job is a document of the jobs
//! collection, so a restart, a crash or a mail server that is away only delays it: any server takes the jobs that are
//! due, a few at a time, and one that fails is tried again later, each wait longer, TRIES times in all.
//!
//! Taking a job moves its time (at) LEASE ahead: a server that dies with it lets it come due again by itself. A job may so
//! run twice, never not at all, and what it does has to bear that (a second email, a second notice). A done job is
//! deleted; one given up keeps its error for 30 days (indexes.rs), and the server's log says so.
//!
//! One-time codes are not sent from here: a code does not belong in the database, nor in a mail an hour later.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use bson::{doc, Bson, Document};

use super::events::{self, Event};
use super::util::{bson_i64, new_id, now, spawn};
use super::A;
use crate::db::FindAndModify;

/// WORKERS is how many jobs a server does at once.
const WORKERS: usize = 8;
/// LIMIT is how long a job may take, LEASE how long it is one server's.
const LIMIT: Duration = Duration::from_secs(60);
const LEASE: i64 = 120;
/// POLL is how often a server looks for jobs that came due: another server's, or one to try again.
const POLL: Duration = Duration::from_secs(5);
/// WAITS are the seconds between a job's tries.
const WAITS: [i64; 6] = [30, 120, 600, 1800, 7200, 21600];
const TRIES: i64 = WAITS.len() as i64 + 1;
/// KEEP_FAILED is how long a job given up stays, in seconds (the TTL index on end).
pub const KEEP_FAILED: i32 = 30 * 24 * 3600;

const EVENT: &str = "event";
const MAIL: &str = "mail";

/// DOING counts the jobs this server is keeping or doing now.
static DOING: AtomicUsize = AtomicUsize::new(0);

/// Doing is one of them, until it is dropped.
struct Doing;

impl Doing {
    fn one() -> Doing {
        DOING.fetch_add(1, Ordering::AcqRel);
        Doing
    }
}

impl Drop for Doing {
    fn drop(&mut self) {
        DOING.fetch_sub(1, Ordering::AcqRel);
    }
}

/// busy says a job is still being kept or done: the server waits a moment for it before it ends (mod.rs stop).
pub fn busy() -> bool {
    DOING.load(Ordering::Acquire) > 0
}

fn after(secs: i64) -> bson::DateTime {
    bson::DateTime::from_millis(now().ms() + secs * 1000)
}

/// add keeps a job for company tid (blank: none) and wakes a worker. A database that does not take it has it done here
/// at once instead, as well as it can be.
fn add(a: &A, tid: &str, kind: &'static str, body: Document) {
    let (a, tid, doing) = (a.clone(), tid.to_string(), Doing::one());
    spawn("job", async move {
        let _doing = doing;
        let d = doc! {"_id": new_id(), "tid": &tid, "k": kind, "b": body, "n": 0i64, "at": after(0), "c_at": after(0)};
        match a.db.collection("jobs").insert_one(d.clone()).await {
            Ok(_) => a.job_wake.notify_one(),
            Err(e) => {
                tracing::warn!("job {kind} of {tid} was not kept, so it is done now: {e}");
                if let Err(e) = perform(&a, &d).await {
                    tracing::warn!("job {kind} of {tid} failed: {e:#}");
                }
            }
        }
    });
}

/// event has an event handled (events.rs dispatch).
pub fn event(a: &A, e: Event) {
    let tid = e.tid.clone();
    add(a, &tid, EVENT, crate::m::to_doc(&e));
}

/// mail sends one plain-text email of company tid's, now or as soon as the mail server takes it.
pub fn mail(a: &A, tid: &str, to: &str, subject: &str, body: &str) {
    if !to.is_empty() {
        add(a, tid, MAIL, doc! {"to": to, "sub": subject, "text": body});
    }
}

/// mail_later is mail for the modules written before this server, which have no A of their own.
pub fn mail_later(tid: &str, to: &str, subject: &str, body: &str) {
    if let Some(a) = super::live::app() {
        mail(&a, tid, to, subject, body);
    }
}

async fn perform(a: &A, job: &Document) -> anyhow::Result<()> {
    let body = job.get_document("b").cloned().unwrap_or_default();
    match job.get_str("k").unwrap_or_default() {
        EVENT => events::dispatch(a, crate::m::from_doc::<Event>(body)?).await,
        MAIL => {
            let s = |k: &str| body.get_str(k).unwrap_or_default();
            match super::mail::send(a, s("to"), s("sub"), s("text")).await {
                // The address is wrong or takes no mail: it will not take this one later either.
                Err(e) if super::mail::refused(&e) => {
                    tracing::warn!("email to {} was refused: {e}", s("to"));
                    Ok(())
                }
                r => r,
            }
        }
        other => anyhow::bail!("no such job: {other:?}"),
    }
}

/// start has this server's workers wait for jobs, those left by the server before it first.
pub fn start(a: &A) {
    for _ in 0..WORKERS {
        let a = a.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = a.quit.cancelled() => return,
                    _ = a.job_wake.notified() => {}
                }
                while !a.quit.is_cancelled() {
                    let Some(job) = take(&a).await else { break };
                    // There may be more: the next worker looks while this one is busy.
                    a.job_wake.notify_one();
                    // In a task of its own, so a job that panics costs its try and not the worker.
                    let b = a.clone();
                    if let Err(e) = tokio::spawn(async move { run(&b, job).await }).await {
                        tracing::error!("a job stopped: {e}");
                    }
                }
            }
        });
    }
    let a = a.clone();
    tokio::spawn(async move {
        loop {
            a.job_wake.notify_one();
            tokio::select! {
                _ = a.quit.cancelled() => return,
                _ = tokio::time::sleep(POLL) => {}
            }
        }
    });
}

/// take makes the job that has been due the longest this server's for LEASE.
async fn take(a: &A) -> Option<Document> {
    let took = a
        .db
        .collection("jobs")
        .find_one_and_update(doc! {"at": {"$lte": after(0)}}, doc! {"$set": {"at": after(LEASE), "own": new_id()}, "$inc": {"n": 1i64}}, FindAndModify { sort: Some(doc! {"at": 1}), return_after: true, ..Default::default() })
        .await;
    took.unwrap_or_else(|e| {
        tracing::warn!("jobs could not be read: {e}");
        None
    })
}

async fn run(a: &A, job: Document) {
    let _doing = Doing::one();
    let jobs = a.db.collection("jobs");
    let (kind, tid, n) = (job.get_str("k").unwrap_or_default(), job.get_str("tid").unwrap_or_default(), bson_i64(job.get("n")));
    // Only while it is still this server's: past LEASE another may have taken it.
    let mine = doc! {"_id": job.get("_id").cloned().unwrap_or(Bson::Null), "own": job.get("own").cloned().unwrap_or(Bson::Null)};
    // A job that took its server down each time was counted, and never came to say so.
    let res = if n > TRIES {
        Err(anyhow::anyhow!("the server stopped while doing it"))
    } else {
        tokio::time::timeout(LIMIT, perform(a, &job)).await.unwrap_or_else(|_| Err(anyhow::anyhow!("out of time")))
    };
    let kept = match res {
        Ok(()) => jobs.delete_one(mine).await.map(|_| ()),
        Err(e) if n >= TRIES => {
            tracing::error!("job {kind} of {tid} was given up after {n} tries: {e:#}");
            jobs.update_one(mine, doc! {"$set": {"err": format!("{e:#}"), "end": after(0)}, "$unset": {"at": ""}}).await.map(|_| ())
        }
        Err(e) => {
            let wait = WAITS[(n.max(1) - 1) as usize];
            tracing::warn!("job {kind} of {tid} failed, tried again in {wait} seconds: {e:#}");
            jobs.update_one(mine, doc! {"$set": {"err": format!("{e:#}"), "at": after(wait)}}).await.map(|_| ())
        }
    };
    if let Err(e) = kept {
        tracing::warn!("job {kind} of {tid}: {e}");
    }
}
