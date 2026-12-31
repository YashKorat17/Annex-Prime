//! Idempotency keys: a change sent twice is made once. The app gives every change to the books a key of its own
//! (Idempotency-Key). When the line drops before the answer is back, it sends the same change again under the same key,
//! and gets the answer of the first one: one bill is saved, not two.
//!
//! The answer is kept in Redis (App.bulk) for KEEP, so any server finds it. Only changes that worked are kept: one that was refused
//! changed nothing, and is worked out again. A change with a key runs to its end even when the browser that sent it is
//! gone (hyper drops an ordinary request then), so there is an answer to give when it asks again.
//!
//! guard.rs (global) calls run for every change that carries a key, of somebody signed in. The key counts for their
//! session alone, in the company it works in: nobody can read another's answer by its key.

use std::time::{Duration, Instant};

use axum::body::{Body, Bytes};
use axum::http::header::{HeaderValue, CONTENT_TYPE, RETRY_AFTER, SET_COOKIE};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::Response;
use futures::future::BoxFuture;
use sha2::{Digest, Sha256};

use super::web::fail;
use super::A;
use crate::kv::{Op, Val};

pub const HEADER: &str = "idempotency-key";
/// KEEP is how long an answer is kept. The app sends a change again within seconds, or when the person presses Save
/// again after the line dropped (api.ts forgets the key a little sooner than this).
const KEEP: Duration = Duration::from_secs(15 * 60);
/// RUNNING marks a change being made. It outlasts any change's own time (guard.rs limits), and ends by itself should the
/// server stop in the middle of one.
const RUNNING: Duration = Duration::from_secs(30);
/// WAIT is how long the same change sent again waits for the first to end.
const WAIT: Duration = Duration::from_secs(10);
/// MOST is the largest answer kept whole; a longer one is only known to have been given.
const MOST: usize = 256 << 10;
/// ROOM is how many bytes of answers a company has kept in KEEP. Past it only that a change was made is kept, so it is still
/// made once: a thousand of the largest answers would otherwise push everybody else's out of Redis.
const ROOM: i64 = 16 << 20;

/// AREAS are the changes a key counts for: those to the business's own books and lists. Sign-in, passwords, devices,
/// companies, API keys and the master console are left out, as their answers hold what must not be kept.
const AREAS: [&str; 12] = ["records", "settlements", "melting", "touch", "labels", "contacts", "planner", "reminders", "aes", "ai", "brochures", "dies"];

/// counts leaves out a bill's email and an order's photos and documents too: they carry a file, which guard.rs hands on
/// without reading it here.
fn counts(path: &str) -> bool {
    !path.ends_with("/email") && !path.ends_with("/files") && path.strip_prefix("/api/").is_some_and(|p| AREAS.contains(&p.split('/').next().unwrap_or("")))
}

/// key_of is a request's idempotency key when it has one that counts: 16 to 64 letters, digits, - or _.
pub fn key_of<'a>(method: &Method, path: &str, headers: &'a HeaderMap) -> Option<&'a str> {
    if method == Method::GET || method == Method::HEAD || !counts(path) {
        return None;
    }
    headers.get(HEADER).and_then(|v| v.to_str().ok()).filter(|k| (16..=64).contains(&k.len()) && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
}

/// who a key counts for: a session, in the company it works in. The same change made again in another company is another
/// change. None: nobody is signed in.
pub fn who(session: &str, raw: Option<&[u8]>) -> Option<String> {
    Some(format!("{session}\0{}", company(raw)?))
}

/// company is the one a session works in. None: nobody is signed in.
pub fn company(raw: Option<&[u8]>) -> Option<String> {
    let s: crate::mdl::Session = serde_json::from_slice(raw?).ok()?;
    Some(s.tenant_id).filter(|t| !t.is_empty())
}

/// What a key says is kept as one line of text, then the answer's body: "run <print>", "big <print>" or
/// "<status> <print> <content type>".
fn line_of(kept: &[u8]) -> (&str, &[u8]) {
    let at = kept.iter().position(|b| *b == b'\n').unwrap_or(kept.len());
    (std::str::from_utf8(&kept[..at]).unwrap_or(""), kept.get(at + 1..).unwrap_or_default())
}

/// again answers a change that was sent before: with the first one's answer, waiting for it when it is still being made.
/// None: the first one ended without an answer to keep, so this one is made.
async fn again(a: &A, key: &str, print: &str, mut kept: Vec<u8>) -> Option<Response> {
    let until = Instant::now() + WAIT;
    loop {
        let (line, body) = line_of(&kept);
        let mut parts = line.splitn(3, ' ');
        let (state, was, kind) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        if was != print {
            return Some(fail(422, "This key was used for another change; reload the page and try again"));
        }
        match state {
            "run" if Instant::now() < until => {}
            "run" => {
                let mut r = fail(409, "This is still being saved; wait a moment, then check whether it is there");
                r.headers_mut().insert(RETRY_AFTER, HeaderValue::from_static("5"));
                return Some(r);
            }
            "big" => return Some(fail(409, "This was saved already; reload the page to see it")),
            status => {
                let mut r = Response::new(Body::from(body.to_vec()));
                *r.status_mut() = status.parse().ok().and_then(|n| StatusCode::from_u16(n).ok()).unwrap_or(StatusCode::OK);
                if let Ok(v) = HeaderValue::from_str(kind) {
                    r.headers_mut().insert(CONTENT_TYPE, v);
                }
                r.headers_mut().insert("idempotency-replayed", HeaderValue::from_static("true"));
                return Some(r);
            }
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        match a.bulk.one(Op::Get(key.to_string())).await {
            Ok(Val::Bytes(b)) => kept = b,
            _ => return None,
        }
    }
}

/// keep stores a change's answer under its key and gives the answer on, or frees the key when there is none to keep. tid is the
/// company the change was made in.
async fn keep(a: &A, tid: &str, key: &str, print: &str, r: Response) -> Response {
    let good = r.status().is_success() && !r.headers().contains_key(SET_COOKIE);
    if !good {
        let _ = a.bulk.one(Op::Del(vec![key.to_string()])).await;
        return r;
    }
    let (parts, body) = r.into_parts();
    let small = axum::body::HttpBody::size_hint(&body).upper().is_some_and(|n| n <= MOST as u64);
    let (kept, body) = if small {
        match axum::body::to_bytes(body, MOST).await {
            Ok(b) => {
                let kind = parts.headers.get(CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("application/json");
                let mut out = format!("{} {print} {kind}\n", parts.status.as_u16()).into_bytes();
                out.extend_from_slice(&b);
                let had = Op::IncrWindow(format!("annexprime:{}:once-size:{tid}", a.cfg.database), out.len() as i64, KEEP);
                if !a.bulk.one(had).await.is_ok_and(|v| v.int() <= ROOM) {
                    out = format!("big {print}").into_bytes();
                }
                (out, Body::from(b))
            }
            Err(_) => (format!("big {print}").into_bytes(), Body::empty()),
        }
    } else {
        (format!("big {print}").into_bytes(), body)
    };
    if let Err(e) = a.bulk.one(Op::Set(key.to_string(), kept, Some(KEEP))).await {
        tracing::warn!("a change's answer was not kept: {e}");
    }
    Response::from_parts(parts, body)
}

/// run makes a change under its key once: go makes it. who is the session's key, body what was sent.
pub async fn run(a: &A, who: &str, key: &str, method: &Method, target: &str, body: &Bytes, go: BoxFuture<'static, Response>) -> Response {
    let key = format!("annexprime:{}:once:{}", a.cfg.database, super::util::sha256_hex(&format!("{who}\0{key}")));
    let mut h = Sha256::new();
    h.update(method.as_str());
    h.update([0]);
    h.update(target);
    h.update([0]);
    h.update(body);
    let print = hex::encode(h.finalize());
    // Twice: a first one that ended without an answer meanwhile has freed the key.
    for _ in 0..2 {
        let mark = format!("run {print}").into_bytes();
        // Redis not answering: the change is made as one without a key is.
        let Ok(vals) = a.bulk.run(vec![Op::SetNx(key.clone(), mark, Some(RUNNING)), Op::Get(key.clone())]).await else { return go.await };
        if vals.first().is_some_and(|v| v.int() == 1) {
            let (b, k, tid) = (a.clone(), key.clone(), who.rsplit('\0').next().unwrap_or("").to_string());
            let made = tokio::spawn(async move {
                let r = go.await;
                keep(&b, &tid, &k, &print, r).await
            });
            return match made.await {
                Ok(r) => r,
                Err(e) => {
                    tracing::error!("a change stopped: {e}");
                    let _ = a.bulk.one(Op::Del(vec![key])).await;
                    fail(500, "Something went wrong on the server; try again")
                }
            };
        }
        let Some(Val::Bytes(kept)) = vals.into_iter().nth(1) else { continue };
        if let Some(r) = again(a, &key, &print, kept).await {
            return r;
        }
    }
    super::guard::busy()
}
