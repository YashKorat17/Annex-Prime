//! Live updates: every change a company makes is announced on a channel, and each signed-in page listens on
//! /api/live and reloads the list that changed, so a bill issued on one device shows on the others at once. The
//! announcement names only the list; pages read the rows through the usual API, under their own role.
//!
//! The hub shares one Redis subscription among every live, scan and print stream this server serves: a channel is
//! subscribed while at least one page listens on it, and each message goes to that channel's pages. Without Redis
//! the in-process store hands messages to the hub directly.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, Weak};
use std::time::Duration;

use axum::body::{Body, Bytes, HttpBody};
use axum::http::header::{HeaderValue, CACHE_CONTROL, CONTENT_LENGTH, CONTENT_TYPE};
use axum::response::Response;
use futures::future::BoxFuture;
use futures::StreamExt;
use parking_lot::Mutex;
use tokio::sync::mpsc;

use super::web::{fail, Ctx, Res};
use super::A;
use crate::kv::Op;

/// PAGE_BUFFER is how many messages a page may fall behind before it misses one: a page that far behind (a stalled
/// phone) reloads at the next one anyway.
const PAGE_BUFFER: usize = 64;

/// MAX_STREAMS is how many live and scan streams one person may hold open at once.
pub const MAX_STREAMS: i32 = 30;

type OnMsg = Box<dyn Fn(&str) + Send + Sync>;

pub struct Hub {
    pages: Mutex<HashMap<String, HashMap<u64, mpsc::Sender<String>>>>,
    next: AtomicU64,
    sink: tokio::sync::Mutex<Option<redis::aio::PubSubSink>>,
    redis: Option<redis::Client>,
    on_msg: OnceLock<OnMsg>,
}

/// HUB is the server's one hub, for the in-process store's publishes.
static HUB: OnceLock<Weak<Hub>> = OnceLock::new();

impl Hub {
    pub fn new(redis: Option<redis::Client>) -> Arc<Hub> {
        let h = Arc::new(Hub { pages: Mutex::new(HashMap::new()), next: AtomicU64::new(1), sink: tokio::sync::Mutex::new(None), redis, on_msg: OnceLock::new() });
        let _ = HUB.set(Arc::downgrade(&h));
        let _ = crate::kv::MEM_PUBLISH.set(Box::new(|ch: &str, payload: &str| {
            if let Some(h) = HUB.get().and_then(Weak::upgrade) {
                h.deliver(ch, payload);
            }
        }));
        if h.redis.is_some() {
            let w = Arc::downgrade(&h);
            tokio::spawn(async move { Hub::run(w).await });
        }
        h
    }

    pub fn set_on_msg(&self, f: OnMsg) {
        let _ = self.on_msg.set(f);
    }

    /// run keeps the Redis subscription up: after Redis comes back it subscribes every channel with pages again.
    async fn run(w: Weak<Hub>) {
        loop {
            let Some(h) = w.upgrade() else { return };
            let client = h.redis.clone().expect("redis hub");
            match client.get_async_pubsub().await {
                Ok(ps) => {
                    let (mut sink, mut stream) = ps.split();
                    let channels: Vec<String> = h.pages.lock().keys().cloned().collect();
                    let mut good = true;
                    for ch in channels {
                        if sink.subscribe(&ch).await.is_err() {
                            good = false;
                            break;
                        }
                    }
                    if good {
                        *h.sink.lock().await = Some(sink);
                        drop(h);
                        while let Some(msg) = stream.next().await {
                            let Some(h) = w.upgrade() else { return };
                            let payload: String = msg.get_payload().unwrap_or_default();
                            h.deliver(msg.get_channel_name(), &payload);
                        }
                        let Some(h) = w.upgrade() else { return };
                        *h.sink.lock().await = None;
                        tracing::warn!("live updates: the Redis subscription ended; subscribing again");
                    }
                }
                Err(e) => {
                    tracing::warn!("live updates: Redis subscription failed: {e}");
                    drop(h);
                }
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }

    /// deliver hands a message to the pages of its channel, never waiting for a slow one.
    pub fn deliver(&self, ch: &str, payload: &str) {
        if let Some(pages) = self.pages.lock().get(ch) {
            for tx in pages.values() {
                let _ = tx.try_send(payload.to_string());
            }
        }
        if let Some(f) = self.on_msg.get() {
            f(ch);
        }
    }

    /// join starts listening on a channel for one page; dropping the Page ends it, and the channel's subscription
    /// goes with its last page.
    pub async fn join(self: &Arc<Self>, key: &str) -> Result<(mpsc::Receiver<String>, Page), String> {
        let (tx, rx) = mpsc::channel(PAGE_BUFFER);
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let first = {
            let mut pages = self.pages.lock();
            let e = pages.entry(key.to_string()).or_default();
            e.insert(id, tx);
            e.len() == 1
        };
        if first && self.redis.is_some() {
            let mut sink = self.sink.lock().await;
            match sink.as_mut() {
                Some(s) => {
                    if let Err(e) = s.subscribe(key).await {
                        drop(sink);
                        self.leave(key, id);
                        return Err(e.to_string());
                    }
                }
                None => {
                    drop(sink);
                    self.leave(key, id);
                    return Err("redis subscription is down".into());
                }
            }
        }
        Ok((rx, Page { hub: Arc::downgrade(self), key: key.to_string(), id }))
    }

    fn leave(&self, key: &str, id: u64) -> bool {
        let mut pages = self.pages.lock();
        let Some(e) = pages.get_mut(key) else { return false };
        e.remove(&id);
        if e.is_empty() {
            pages.remove(key);
            return true;
        }
        false
    }
}

/// Page is one page listening on a channel, until dropped.
pub struct Page {
    hub: Weak<Hub>,
    key: String,
    id: u64,
}

impl Drop for Page {
    fn drop(&mut self) {
        let Some(h) = self.hub.upgrade() else { return };
        if h.leave(&self.key, self.id) && h.redis.is_some() {
            let key = std::mem::take(&mut self.key);
            tokio::spawn(async move {
                // A channel joined again meanwhile keeps its subscription.
                if h.pages.lock().contains_key(&key) {
                    return;
                }
                if let Some(s) = h.sink.lock().await.as_mut() {
                    let _ = tokio::time::timeout(Duration::from_secs(2), s.unsubscribe(&key)).await;
                }
            });
        }
    }
}

/// INTEL_QUIET are the live areas that change nothing the lists and AI models read, so they announce without bumping
/// the company's list version.
pub const INTEL_QUIET: [&str; 20] = [
    "intel", "devices", "printing", "planner", "reminders", "notices", "problems", "root", "team", "access", "backups", "signed-out", "contacts", "role", "roles", "storage",
    "apis", "brochures", "dies", "touch",
];

pub struct LiveMsg {
    pub tid: String,
    pub area: String,
    pub tab: String,
    pub bump: bool,
}

pub fn live_key(a: &A, tid: &str) -> String {
    format!("annexprime:{}:live:{tid}", a.cfg.database)
}

pub fn list_ver_key(a: &A, tid: &str) -> String {
    format!("annexprime:{}:lver:{tid}", a.cfg.database)
}

/// APP is the running server, for the older modules' announcements (cache.rs publish_changed).
pub static APP: OnceLock<Weak<super::App>> = OnceLock::new();

/// app is the running server for an older module that needs a newer one's work; none once the server is stopping.
pub fn app() -> Option<A> {
    APP.get().and_then(Weak::upgrade)
}

/// changed forgets the company's cached lists and settings here at once, and announces the change to its open pages.
pub fn changed(a: &A, tid: &str, area: &str, tab: &str) {
    changed_bump(a, tid, area, tab, !INTEL_QUIET.contains(&area));
}

/// changed_bump is changed saying whether the company's list version moves.
pub fn changed_bump(a: &A, tid: &str, area: &str, tab: &str, bump: bool) {
    if tid.is_empty() {
        return;
    }
    if area == "all" {
        a.lists.clear();
        a.hot.companies.clear();
        a.hot.categories.clear();
    } else {
        a.lists.bump(tid);
        a.hot.companies.forget(tid);
    }
    let msg = LiveMsg { tid: tid.to_string(), area: area.to_string(), tab: tab.to_string(), bump };
    if let Err(mpsc::error::TrySendError::Full(msg) | mpsc::error::TrySendError::Closed(msg)) = a.live_q.try_send(msg) {
        let a = a.clone();
        tokio::spawn(async move { publish_changed(&a, msg).await });
    }
}

/// changed_ext is changed for the older modules, which say themselves whether the list version moves.
pub fn changed_ext(tid: &str, area: &str, tab: &str, bump: bool) {
    if let Some(a) = app() {
        changed_bump(&a, tid, area, tab, bump);
    }
}

pub async fn publish_changed(a: &A, msg: LiveMsg) {
    let payload = serde_json::json!({ "area": msg.area, "tab": msg.tab }).to_string();
    let mut ops = Vec::with_capacity(3);
    if msg.bump {
        let k = list_ver_key(a, &msg.tid);
        ops.push(Op::Incr(k.clone()));
        ops.push(Op::Expire(k, Duration::from_secs(30 * 24 * 3600)));
    }
    ops.push(Op::Publish(live_key(a, &msg.tid), payload));
    if let Err(e) = a.kv.run(ops).await {
        tracing::warn!("live update for {} failed: {e}", msg.tid);
    }
}

/// until_sent passes a file on as it is, and tells the company's pages when the last of it is out, or that it was cut
/// short: a browser tells the page that asked for a file neither. They know the download by the name the page gave it.
pub fn until_sent(a: &A, tid: String, name: String, file: Response) -> Response {
    struct Sending {
        a: A,
        msg: Option<LiveMsg>,
        whole: bool,
    }
    impl Drop for Sending {
        fn drop(&mut self) {
            if let Some(mut msg) = self.msg.take() {
                if self.whole {
                    msg.area = "downloaded".into();
                }
                // Nobody waits for it: with the queue full, the page's message goes away by itself.
                let _ = self.a.live_q.try_send(msg);
            }
        }
    }
    let (mut parts, body) = file.into_parts();
    let length = parts.headers.get(CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok()).or_else(|| body.size_hint().exact());
    if let Some(n) = length {
        parts.headers.insert(CONTENT_LENGTH, n.into());
    }
    let going = Sending { a: a.clone(), msg: Some(LiveMsg { tid, area: "download-cut".into(), tab: name, bump: false }), whole: false };
    // A file whose length is known may be let go of right after its last byte, without being asked for more. One that is packed
    // on its way out is asked once more after its end: gzip looks for what may follow the data. unfold panics at that, which cut
    // the download just before its last bytes, so fuse answers every further question with the end again.
    let body = futures::stream::unfold((body.into_data_stream(), going, 0u64), move |(mut body, mut going, mut out)| async move {
        let next = body.next().await;
        match &next {
            Some(Ok(b)) => {
                out += b.len() as u64;
                going.whole = length.is_some_and(|n| out >= n);
            }
            Some(Err(_)) => going.msg = None,
            None => going.whole = length.is_none_or(|n| out >= n),
        }
        next.map(|b| (b, (body, going, out)))
    })
    .fuse();
    Response::from_parts(parts, Body::from_stream(body))
}

/// live_worker publishes queued announcements off the requests' path.
pub async fn live_worker(a: Weak<super::App>, rx: Arc<tokio::sync::Mutex<mpsc::Receiver<LiveMsg>>>) {
    loop {
        let msg = rx.lock().await.recv().await;
        let Some(msg) = msg else { return };
        let Some(a) = a.upgrade() else { return };
        publish_changed(&a, msg).await;
    }
}

/// StreamSlot counts one open stream of a person until dropped.
pub struct StreamSlot {
    a: Weak<super::App>,
    who: String,
}

impl Drop for StreamSlot {
    fn drop(&mut self) {
        if let Some(a) = self.a.upgrade() {
            let mut n = a.streams.lock();
            match n.get_mut(&self.who) {
                Some(c) if *c > 1 => *c -= 1,
                _ => {
                    n.remove(&self.who);
                }
            }
        }
    }
}

/// open_stream counts one more stream for who, unless they hold MAX_STREAMS already.
pub fn open_stream(a: &A, who: &str) -> Option<StreamSlot> {
    let mut n = a.streams.lock();
    let c = n.entry(who.to_string()).or_insert(0);
    if *c >= MAX_STREAMS {
        return None;
    }
    *c += 1;
    Some(StreamSlot { a: Arc::downgrade(a), who: who.to_string() })
}

/// Ended runs after each message and every 25 seconds (payload blank): Some(last words) ends the stream with them.
pub type Ended = Arc<dyn Fn(String) -> BoxFuture<'static, Option<Bytes>> + Send + Sync>;

/// stream sends what is published on key to the page as server-sent events until the page closes.
pub async fn stream(a: &A, who: &str, key: &str, unavailable: &str, ended: Option<Ended>) -> Res {
    let Some(slot) = open_stream(a, who) else {
        return Err(fail(429, "Too many open pages; close some tabs and try again"));
    };
    let (rx, page) = a.live.join(key).await.map_err(|_| fail(503, unavailable))?;
    Ok(sse_response(rx, ended, (slot, page)))
}

/// old_stream is stream for the older modules' handlers, with each message as an event of that name (blank for a plain message). It
/// counts toward the person's MAX_STREAMS, shares the server's one Redis subscription, and ends when the session it was
/// opened with does.
pub async fn old_stream(who: &str, headers: &axum::http::HeaderMap, key: &str, event: &'static str, unavailable: &str) -> Response {
    let Some(a) = app() else { return fail(503, unavailable) };
    let session = super::util::session_key(&super::guard::token_of(headers, &axum::http::Method::GET, "", "").0);
    let a2 = a.clone();
    let ended: Ended = Arc::new(move |payload: String| {
        let (a, session) = (a2.clone(), session.clone());
        Box::pin(async move {
            if !payload.is_empty() {
                return None;
            }
            a.kv.one(Op::Exists(session)).await.is_ok_and(|v| v.int() == 0).then(Bytes::new)
        })
    });
    let Some(slot) = open_stream(&a, who) else { return fail(429, "Too many open pages; close some tabs and try again") };
    let Ok((rx, page)) = a.live.join(key).await else { return fail(503, unavailable) };
    sse_named(rx, event, Some(ended), (slot, page))
}

/// sse_response streams messages from rx as server-sent events, keeping hold of hold until the page goes.
pub fn sse_response<T: Send + 'static>(rx: mpsc::Receiver<String>, ended: Option<Ended>, hold: T) -> Response {
    sse_named(rx, "", ended, hold)
}

/// sse_named is sse_response with every message sent as an event of that name.
fn sse_named<T: Send + 'static>(rx: mpsc::Receiver<String>, event: &'static str, ended: Option<Ended>, hold: T) -> Response {
    struct St<T> {
        rx: mpsc::Receiver<String>,
        ping: tokio::time::Interval,
        ended: Option<Ended>,
        started: bool,
        stop: bool,
        _hold: T,
    }
    let mut ping = tokio::time::interval(Duration::from_secs(25));
    ping.reset();
    let st = St { rx, ping, ended, started: false, stop: false, _hold: hold };
    let name = if event.is_empty() { String::new() } else { format!("event: {event}\n") };
    // fuse, as in until_sent: whatever passes the stream on may ask again after its end, and unfold alone panics at that.
    let body = futures::stream::unfold((st, name), |(mut st, name)| async move {
        if !st.started {
            st.started = true;
            return Some((Ok::<Bytes, std::io::Error>(Bytes::from_static(b": connected\n\n")), (st, name)));
        }
        if st.stop {
            return None;
        }
        // Comments keep proxies and the browser from closing an idle stream.
        let payload = tokio::select! {
            m = st.rx.recv() => m?,
            _ = st.ping.tick() => String::new(),
        };
        let mut out = if payload.is_empty() { b": ping\n\n".to_vec() } else { format!("{name}data: {payload}\n\n").into_bytes() };
        if let Some(f) = &st.ended {
            if let Some(last) = f(payload).await {
                out.extend_from_slice(&last);
                st.stop = true;
            }
        }
        Some((Ok(Bytes::from(out)), (st, name)))
    })
    .fuse();
    let mut r = Response::new(Body::from_stream(body));
    r.headers_mut().insert(CONTENT_TYPE, HeaderValue::from_static("text/event-stream"));
    r.headers_mut().insert("x-accel-buffering", HeaderValue::from_static("no"));
    r.headers_mut().insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

/// live_events: GET /api/live streams the company's changes to one page until it closes or its session ends (signed
/// out, signed out from another device, expired); then it says "signed-out" and the page goes to sign-in.
pub async fn live_events(a: A, c: Ctx) -> Res {
    let (mine, tid, uid) = (c.session_key.clone(), c.tenant().to_string(), c.actor().id.clone());
    let a2 = a.clone();
    let ended: Ended = Arc::new(move |payload: String| {
        let a = a2.clone();
        let mine = mine.clone();
        Box::pin(async move {
            if !payload.is_empty() && !payload.contains("\"area\":\"devices\"") {
                return None;
            }
            match a.kv.one(Op::Exists(mine)).await {
                Ok(v) if v.int() == 0 => Some(Bytes::from_static(b"data: {\"area\":\"signed-out\"}\n\n")),
                _ => None,
            }
        })
    });
    stream(&a, &uid, &live_key(&a, &tid), "Live updates are unavailable", Some(ended)).await
}

/// announce follows every signed-in change that worked: it is announced by the first part of its path (records,
/// files, care…). A restore says it itself, once it is over (backup.rs settle). Scans, sign-outs, photos (until a record uses
/// them) and the account's own password change nothing anyone else lists.
pub fn announce(a: &A, route: &str, tid: &str, tab: &str) {
    let rest = route.strip_prefix("/api/").unwrap_or(route);
    let area = rest.split('/').next().unwrap_or("");
    if matches!(area, "scan" | "auth" | "images" | "account" | "") || route.starts_with("/api/storage/uploads") || route.starts_with("/api/backups/uploads") {
        return;
    }
    // The app's own tabs are 12 characters; anything longer is not one of them.
    let tab = if tab.len() > 32 { "" } else { tab };
    changed(a, tid, area, tab);
}
