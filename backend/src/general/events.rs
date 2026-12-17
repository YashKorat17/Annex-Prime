//! Events: what happens in the app that other parts react to once the request has answered. A post or story
//! published or deleted reaches the pages of every business in the publisher's network (posts); a story seen is
//! counted for its owner; a reel watched or sent on ranks it and teaches the viewer's taste (reels); a follow tells
//! the business followed (follows); a message, read, reaction or unsend reaches both businesses' pages (chat); an
//! invoice, payment or purchase order sent through the Annex Ecosystem tells the company it reached (aes); every
//! device signed out at once emails the person (devices).
//!
//! Events run on a bounded pool of in-process workers, so requests answer right away.

use std::sync::{Arc, Weak};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

use super::util::{new_id, now, spawn};
use super::A;
use crate::m::Time;
use crate::mdl::{Company, Notice};

pub const WORKERS: usize = 16;

fn no(b: &bool) -> bool {
    !*b
}
fn zero(n: &f64) -> bool {
    *n == 0.0
}
fn zero_i(n: &i64) -> bool {
    *n == 0
}

/// Event is one thing that happened. kind says what; the other fields are what its handler needs.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Event {
    #[serde(rename = "type")]
    pub kind: String,
    /// Events counted once each (reel.watched, reel.shared) carry their own ID.
    #[serde(rename = "eid", skip_serializing_if = "String::is_empty")]
    pub event_id: String,
    pub at: Time,
    /// The company it happened in (a post's owner, a follower, a sender).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub tid: String,
    /// The person who did it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub uid: String,
    /// The post, the business followed, the message or the record.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(rename = "kind", skip_serializing_if = "String::is_empty")]
    pub what: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// story.seen, reel.watched and reel.shared: who saw it; how long a reel was watched, of how long, and whether
    /// whole.
    #[serde(rename = "vtid", skip_serializing_if = "String::is_empty")]
    pub viewer_tid: String,
    #[serde(rename = "vuid", skip_serializing_if = "String::is_empty")]
    pub viewer_uid: String,
    #[serde(rename = "s", skip_serializing_if = "zero")]
    pub seconds: f64,
    #[serde(rename = "len", skip_serializing_if = "zero")]
    pub length: f64,
    #[serde(skip_serializing_if = "no")]
    pub whole: bool,
    /// chat.*: the other business and the conversation; first: the conversation's first message. Text never travels.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub to: String,
    #[serde(rename = "cid", skip_serializing_if = "String::is_empty")]
    pub chat: String,
    #[serde(skip_serializing_if = "no")]
    pub first: bool,
    /// aes.shared: the record's number, the company it reached before (was), and whether it was deleted.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub code: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub was: String,
    #[serde(rename = "del", skip_serializing_if = "no")]
    pub deleted: bool,
    /// devices.signed-out: where to tell the person, and what happened.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub email: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub device: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub ip: String,
    #[serde(skip_serializing_if = "zero_i")]
    pub count: i64,
    #[serde(skip_serializing_if = "no")]
    pub kept: bool,
}

/// worker handles queued events until the server stops.
pub async fn worker(a: Weak<super::App>, rx: Arc<tokio::sync::Mutex<mpsc::Receiver<Event>>>) {
    loop {
        let e = rx.lock().await.recv().await;
        let Some(e) = e else { return };
        let Some(a) = a.upgrade() else { return };
        handle(&a, e).await;
    }
}

/// emit queues an event for the workers, or runs it apart when they are behind.
pub fn emit(a: &A, mut e: Event) {
    if e.at.is_zero() {
        e.at = now();
    }
    if let Err(mpsc::error::TrySendError::Full(e) | mpsc::error::TrySendError::Closed(e)) = a.event_q.try_send(e) {
        let a = a.clone();
        spawn("event", async move { handle(&a, e).await });
    }
}

/// handle runs an event's handler, for a minute at most.
async fn handle(a: &A, e: Event) {
    let (kind, tid) = (e.kind.clone(), e.tid.clone());
    let res: anyhow::Result<()> = match tokio::time::timeout(Duration::from_secs(60), dispatch(a, e)).await {
        Ok(r) => r,
        Err(_) => Err(anyhow::anyhow!("timed out")),
    };
    if let Err(err) = res {
        tracing::warn!("event {kind} of {tid} failed: {err}");
    }
}

async fn dispatch(a: &A, e: Event) -> anyhow::Result<()> {
    match e.kind.as_str() {
        "devices.signed-out" => tell_signed_out(a, &e).await,
        "aes.shared" => super::aes::share_notice(a, &e).await,
        "aes.delivered" => {
            super::aes::sent_notice(a, &e.to, e.count).await;
            Ok(())
        }
        "aes.withdrawn" => super::aes::taken_notice(a, &e.tid, &e.to, e.count).await,
        "post.published" | "post.deleted" => super::posts::post_changed(a, &e).await,
        "story.seen" => super::posts::story_seen(a, &e).await,
        "reel.watched" | "reel.shared" => super::posts::reel_watched(a, &e).await,
        "follow.created" | "follow.removed" => super::follows::follow_changed(a, &e).await,
        "chat.message" | "chat.read" | "chat.reacted" | "chat.unsent" => super::chat::chat_event(a, &e).await,
        other => {
            tracing::warn!("events: no handler for {other:?}");
            Ok(())
        }
    }
}

/// tell_signed_out handles devices.signed-out: an email to the person, so a sign-out they did not do shows at once.
async fn tell_signed_out(a: &A, e: &Event) -> anyhow::Result<()> {
    if e.email.is_empty() {
        return Ok(());
    }
    let where_ = if e.kept { format!("every device except {}", e.device) } else { "every device, this one included".to_string() };
    let when = e.at.chrono().with_timezone(&super::util::ist()).format("%-d %b %Y, %-I:%M %p");
    let body = format!(
        "Hello {},\n\nYour AnnexOne account was just signed out of {where_} ({} device(s)), from {} at {}, on {when}.\nComputers running AnnexOne Desktop with your sign-in were signed out too, and the M-Pins of the other devices were removed.\n\nIf this was not you, reset your password now and make your own device the main one (Settings → Devices and safety).\n",
        e.name, e.count, e.device, e.ip
    );
    super::mail::send(a, &e.email, "Your AnnexOne account was signed out everywhere", &body).await
}

/// notice_title names a notice on AnnexOne Desktop's pop-ups.
pub fn notice_title(n: &Notice) -> &'static str {
    match n.kind.as_str() {
        "reminder" => "Annex Reminder · AnnexOne",
        "due" => "Customer dues · AnnexOne",
        "workdue" => "Works due · AnnexOne",
        "order" => "New order · AnnexOne",
        "payment" => "Payment · AnnexOne",
        "aes" => "Annex Ecosystem · AnnexOne",
        "match" => "GSTIN match · AnnexOne",
        "process" => "Process update · AnnexOne",
        "comment" => "Product comment · AnnexOne",
        "care" => "Customer care · AnnexOne",
        "problem" => "Problem report · AnnexOne",
        "message" => "New message · AnnexOne",
        _ => "Notification · AnnexOne",
    }
}

/// notice adds a notice to company tid's bell, tells its open pages and computers, and with email also mails the
/// company.
pub async fn notice(a: &A, tid: &str, mut n: Notice, email: bool) {
    n.id = new_id();
    n.tenant_id = tid.to_string();
    n.read = false;
    n.archived = false;
    n.at = now();
    if let Err(e) = a.db.collection("notices").insert_one(crate::m::to_doc(&n)).await {
        tracing::warn!("notice for {tid} failed: {e}");
    }
    let text = n.text.clone();
    // A notice may be written inside a transaction, so its pages hear of it a second later, once it has committed.
    let (a2, tid2) = (a.clone(), tid.to_string());
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(1)).await;
        super::live::changed(&a2, &tid2, "notices", "");
        let data = serde_json::json!({"id": n.id, "kind": n.kind, "title": notice_title(&n), "body": n.text, "link": n.link, "from": n.from, "ref": n.reference, "at": n.at});
        let _ = tokio::time::timeout(Duration::from_secs(5), crate::general::desktop::to_printer(&a2.old, &tid2, "", "notice", data)).await;
    });
    if email {
        let (a2, tid2) = (a.clone(), tid.to_string());
        spawn("notice email", async move {
            mail_company(&a2, &tid2, "Annex Ecosystem update on AnnexOne", &format!("{text}.\r\n\r\nSee it in AnnexOne under AES invoices. Turn this off in Settings, Annex Ecosystem.\r\n")).await;
        });
    }
}

/// mail_company emails Settings.MailTo, or the business email. subject must be free of line breaks.
pub async fn mail_company(a: &A, tid: &str, subject: &str, body: &str) {
    let Ok(company) = super::store::read_company(a, tid).await else { return };
    for addr in mail_to(&company) {
        if let Err(e) = super::mail::send(a, &addr, subject, body).await {
            tracing::warn!("email to {addr} failed: {e}");
        }
    }
}

/// mail_to is where a company's emails go: Settings.MailTo, or its business email.
pub fn mail_to(company: &Company) -> Vec<String> {
    let to = company.settings.as_ref().map(|s| s.mail_to.clone()).unwrap_or_default();
    if to.is_empty() {
        vec![company.email.clone()]
    } else {
        to
    }
}

