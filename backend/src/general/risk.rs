//! Sign-in risk check: every call that tries a password, code or M-Pin before signing in is scored first, from what
//! costs almost nothing to read, so a script guessing passwords costs the server a few Redis reads, not a bcrypt hash
//! each: the request's headers (no User-Agent, a tool's, no Accept-Language, a browser's name without a browser's
//! Sec-Fetch headers), how the client failed lately (wrong tries from its address and on the login it tries), and a
//! browser that signed in here before counts in its favour. The TLS fingerprint is blank: TLS ends at the proxy.
//!
//! Low risk goes through. Medium risk is challenged (428): the reply holds a small proof of work, which the app solves
//! in a fraction of a second and sends back in X-Risk-Proof. High risk is dropped at once (403, connection closed).
//! Five wrong tries from one client lock it for 15 minutes. Each decision on a login is kept in signins for 30 days for
//! its account to read (Settings → Devices and safety → Sign-in safety).

use std::time::Duration;

use axum::http::header::{HeaderValue, CONNECTION, RETRY_AFTER};
use axum::response::Response;
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::block::{self, STRIKE_DROPPED, STRIKE_LOCKED};
use super::util::{self, hash12, now, random_token};
use super::web::{fail, reply_resp, Ctx};
use super::A;
use crate::kv::Op;
use crate::m::Time;
use crate::model;

const RISK_MEDIUM: i64 = 30;
const RISK_HIGH: i64 = 70;
const RISK_LOCK_AT: i64 = 5;
const RISK_WIDE_TTL: Duration = Duration::from_secs(3600);
const FAIL_WINDOW: Duration = Duration::from_secs(15 * 60);
const PROOF_TTL: Duration = Duration::from_secs(120);
const KNOWN_TTL: Duration = Duration::from_secs(90 * 24 * 3600);

model! {
    /// SignIn is one decision on a sign-in, kept under the hash of the login it named (lk), so the collection never
    /// lists people's emails; removed 30 days after it happened (the TTL index on at).
    pub struct SignIn {
        id: String => "_id", "-";
        login: String => "lk", "-";
        at: Time => "at", "at";
        action: String => "action", "action";
        decision: String => "decision", "decision";
        level: String => "level", "level";
        score: i64 => "score", "score";
        ip: String => "ip", "ip";
        device: String => "device", "device";
        reasons: Vec<String> => "reasons" o, "reasons" o;
    }
}

pub fn risk_key(parts: &[&str]) -> String {
    format!("annexprime:risk:{}", parts.join(":"))
}

/// login_hash hides the login a decision is kept under.
pub fn login_hash(login: &str) -> String {
    util::sha256_hex(&login.trim().to_lowercase())
}

/// After is what the check keeps for counting how the call went.
pub struct After {
    keys: Vec<String>,
    login: String,
    device: String,
    path: String,
    event: SignIn,
}

/// peek_login reads the email or username a sign-in call names.
fn peek_login(c: &Ctx) -> String {
    // Read field by field, so a wrong type in one does not hide the other from the count.
    let x: serde_json::Value = serde_json::from_slice(&c.body).unwrap_or_default();
    let of = |k: &str| x.get(k).and_then(serde_json::Value::as_str).unwrap_or("").trim().to_lowercase();
    let login = Some(of("login")).filter(|s| !s.is_empty()).unwrap_or_else(|| of("email"));
    if login.len() > 254 {
        return String::new();
    }
    login
}

fn tool_agent(lower: &str) -> bool {
    const TOOLS: [&str; 22] = [
        "curl", "wget", "python", "httpie", "go-http-client", "okhttp", "java/", "libwww", "scrapy", "node-fetch", "axios", "undici", "postman", "insomnia", "headless", "phantomjs", "selenium",
        "puppeteer", "playwright", "spider", "crawler", "bot",
    ];
    TOOLS.iter().any(|t| {
        if *t == "bot" {
            // bot\b: "bot" at the end of a word.
            lower.match_indices("bot").any(|(i, _)| lower[i + 3..].chars().next().is_none_or(|ch| !ch.is_alphanumeric() && ch != '_'))
        } else {
            lower.contains(t)
        }
    })
}

/// browser_agent: a current browser's User-Agent, ^Mozilla/5.0 .*(Chrome|Firefox|Safari|Edg|OPR)/.
fn browser_agent(agent: &str) -> bool {
    agent.strip_prefix("Mozilla/5.0 ").is_some_and(|rest| ["Chrome/", "Firefox/", "Safari/", "Edg/", "OPR/"].iter().any(|b| rest.contains(b)))
}

fn record(a: &A, login: &str, mut e: SignIn, decision: &str) {
    if login.is_empty() {
        return;
    }
    e.decision = decision.to_string();
    e.id = util::new_id();
    e.login = login_hash(login);
    // Written apart from the request, so a dropped sign-in is not held while it is kept.
    let a = a.clone();
    tokio::spawn(async move {
        if let Err(err) = a.db.collection("signins").insert_one(crate::m::to_doc(&e)).await {
            tracing::warn!("sign-in log: {err}");
        }
    });
}

#[derive(Serialize)]
struct Challenge {
    id: String,
    salt: String,
    bits: i64,
}

/// check scores a sign-in call and lets it through (Ok), challenges it or drops it (Err: the answer).
pub async fn check(a: &A, c: &Ctx, action: &str) -> Result<After, Response> {
    let (ip, agent) = (c.ip.clone(), c.ua().to_string());
    let (login, device) = (peek_login(c), util::device_of(c));
    let net = util::net_of(&ip);
    let client = hash12(&format!("{net}|"));
    let keys = vec![risk_key(&["client", &client]), risk_key(&["ip", &net]), risk_key(&["fp", ""]), risk_key(&["login", &hash12(&login)]), risk_key(&["known", &hash12(&format!("{device}|{login}"))]), risk_key(&["client", &client, &hash12(&login)])];
    let vals = a.kv.run(keys.iter().map(|k| Op::Get(k.clone())).collect()).await.map_err(|_| fail(503, "Authentication service unavailable"))?;
    let count = |i: usize| vals.get(i).map(|v| v.int()).unwrap_or(0);
    let client_fails = count(0);
    let ip_fails = count(1);
    // Without TLS of its own every client shares the blank fingerprint, so it never counts.
    let login_fails = if login.is_empty() { 0 } else { count(3) };
    let mut event = SignIn { at: now(), action: action.to_string(), ip: ip.clone(), device: util::device_name(&agent), ..Default::default() };
    let path = c.path.clone();
    if client_fails >= RISK_LOCK_AT {
        let ttl = a.kv.one(Op::Ttl(keys[0].clone())).await.map(|v| v.int()).unwrap_or(0).max(0);
        event.level = "high".into();
        event.reasons = vec![format!("{client_fails} wrong tries from this device and network")];
        record(a, &login, event, "locked");
        block::strike(a, c.who(), STRIKE_LOCKED, format!("another {action} while locked after wrong tries"));
        let mins = ((ttl + 30) / 60).max(1);
        let mut r = fail(429, format!("Too many wrong tries from this device. It is locked for {mins} minutes; you can reset your password by email meanwhile."));
        r.headers_mut().insert(RETRY_AFTER, HeaderValue::from(ttl.max(60)));
        return Err(r);
    }
    let mut score = 0;
    let mut reasons: Vec<String> = Vec::new();
    let mut add = |points: i64, why: String| {
        score += points;
        reasons.push(why);
    };
    let lower = agent.to_lowercase();
    if agent.is_empty() {
        add(40, "no browser name".into());
    } else if tool_agent(&lower) {
        add(45, "a script, not a browser".into());
    }
    if c.header("accept-language").is_empty() {
        add(10, "no language".into());
    }
    if browser_agent(&agent) && c.header("sec-fetch-mode").is_empty() {
        add(15, "a browser's name without a browser's headers".into());
    }
    if ip_fails >= 10 {
        add(25, format!("{ip_fails} wrong tries from this network in the last hour"));
    } else if ip_fails >= 3 {
        add(10, format!("{ip_fails} wrong tries from this network in the last hour"));
    }
    if login_fails >= 10 {
        add(30, format!("{login_fails} wrong tries on this login in 15 minutes"));
    } else if login_fails >= 3 {
        add(15, format!("{login_fails} wrong tries on this login in 15 minutes"));
    }
    if client_fails >= 2 {
        add(10, format!("{client_fails} wrong tries from this device"));
    }
    if !device.is_empty() && vals.get(4).is_some_and(|v| !v.is_nil()) {
        score = (score - 25).max(0);
        reasons.push("a device that signed in here before".into());
    }
    event.score = score;
    event.reasons = reasons;
    event.level = "low".into();
    if score >= RISK_HIGH {
        event.level = "high".into();
        let why = format!("{action} dropped by the risk check: {}", event.reasons.join(", "));
        record(a, &login, event, "dropped");
        block::strike(a, c.who(), STRIKE_DROPPED, why);
        let mut r = fail(403, "This sign-in was stopped by the safety check. Use a current browser on your own device, or try again later.");
        r.headers_mut().insert(CONNECTION, HeaderValue::from_static("close"));
        return Err(r);
    }
    if score >= RISK_MEDIUM {
        event.level = "medium".into();
        if !proof_ok(a, c.header("x-risk-proof"), &client).await {
            let ch = Challenge { id: random_token()[..32].to_string(), salt: random_token()[..32].to_string(), bits: if score >= (RISK_MEDIUM + RISK_HIGH) / 2 { 18 } else { 16 } };
            let stored = format!("{client}|{}|{}", ch.salt, ch.bits);
            if a.kv.one(Op::Set(risk_key(&["proof", &ch.id]), stored.into_bytes(), Some(PROOF_TTL))).await.is_err() {
                return Err(fail(503, "Authentication service unavailable"));
            }
            record(a, &login, event, "challenged");
            return Err(reply_resp(428, &serde_json::json!({"error": "Checking that this is a person signing in…", "challenge": ch})));
        }
        event.reasons.push("passed the check".into());
    }
    Ok(After { keys, login, device, path, event })
}

/// proof_ok checks X-Risk-Proof (<challenge ID>:<nonce>) once: the challenge must be this client's, unused and solved.
async fn proof_ok(a: &A, proof: &str, client: &str) -> bool {
    let Some((id, nonce)) = proof.split_once(':') else { return false };
    if id.len() != 32 || nonce.is_empty() || nonce.len() > 20 {
        return false;
    }
    let key = risk_key(&["proof", id]);
    let Ok(stored) = a.kv.one(Op::Get(key.clone())).await else { return false };
    let Some(stored) = stored.string() else { return false };
    // Only the call that removes it may use it, so one proof never passes twice.
    match a.kv.one(Op::Del(vec![key])).await {
        Ok(v) if v.int() == 1 => {}
        _ => return false,
    }
    let parts: Vec<&str> = stored.split('|').collect();
    if parts.len() != 3 || parts[0] != client {
        return false;
    }
    let need: u32 = parts[2].parse().unwrap_or(0);
    let sum = Sha256::digest(format!("{}{nonce}", parts[1]).as_bytes());
    zero_bits(&sum) >= need
}

fn zero_bits(b: &[u8]) -> u32 {
    let mut n = 0;
    for x in b {
        if *x != 0 {
            return n + x.leading_zeros();
        }
        n += 8;
    }
    n
}

/// outcome counts a wrong try (401, 422 or 410: a password, code or M-Pin that was not right) on the client, its
/// address and the login; a success clears the client's count and remembers the device.
pub async fn outcome(a: &A, x: After, status: u16, _route: &str, user_login: &str) {
    // Filed under the account the call was about, when its handler found one: what the body says is only what was typed, and
    // may name somebody else or a company's username.
    let login = if user_login.is_empty() { x.login.clone() } else { user_login.to_lowercase() };
    if status == 401 || status == 422 || status == 410 {
        // The client's count rests a full 15 minutes from its last wrong try; the wider ones count in windows.
        let mut ops = vec![Op::Incr(x.keys[0].clone()), Op::Expire(x.keys[0].clone(), FAIL_WINDOW), Op::IncrWindow(x.keys[5].clone(), 1, FAIL_WINDOW), Op::IncrWindow(x.keys[1].clone(), 1, RISK_WIDE_TTL)];
        if !x.login.is_empty() {
            ops.push(Op::IncrWindow(x.keys[3].clone(), 1, FAIL_WINDOW));
        }
        let _ = a.kv.run(ops).await;
        record(a, &login, x.event, "wrong");
    } else if status < 300 {
        // Asking for a code proves nothing. A sign-in takes back the wrong tries on its own login alone: signing in to
        // one's own account must not wipe the tries on somebody else's.
        if x.path != "/api/auth/otp" {
            let mine = a.kv.one(Op::Get(x.keys[5].clone())).await.map(|v| v.int()).unwrap_or(0);
            let mut ops = vec![Op::Del(vec![x.keys[5].clone()])];
            if mine > 0 {
                ops.push(Op::IncrWindow(x.keys[0].clone(), -mine, FAIL_WINDOW));
            }
            if !x.device.is_empty() {
                ops.push(Op::Set(x.keys[4].clone(), b"1".to_vec(), Some(KNOWN_TTL)));
                // And without the login, as guard.rs `blocked` asks: a browser that signed in here stays open when somebody
                // else behind the same address gets it blocked.
                ops.push(Op::Set(risk_key(&["known", &x.device]), b"1".to_vec(), Some(KNOWN_TTL)));
            }
            let _ = a.kv.run(ops).await;
        }
        if x.event.level != "low" || x.path != "/api/auth/otp" {
            let signed = x.path == "/api/auth/login" || x.path == "/api/auth/mpin" || super::guard::as_desktop(&x.path) == "/api/desktop/login";
            record(a, &login, x.event, if signed { "signed in" } else { "went through" });
        }
    }
}
