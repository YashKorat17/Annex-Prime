use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, LazyLock};

use argon2::{Algorithm, Argon2, Params, Version};
use axum::extract::{Path as AxPath, Query, State};
use axum::http::header::SET_COOKIE;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use base64::Engine as _;
use bson::{doc, Bson, DateTime as BsonDateTime, Document};
use chrono::{DateTime, Utc};
use dashmap::DashMap;
use hmac::{Hmac, KeyInit, Mac};
use p256::ecdsa::signature::Verifier as _;
use p256::ecdsa::{Signature, VerifyingKey};
use p256::pkcs8::DecodePublicKey as _;
use rustc_hash::FxHashSet;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::auth::{
    access_for, authenticate_actor_ex, can_read, client_ip, device_of, enforce_csrf,
    enforce_plan, enforce_rate_limit_named, fail_resp, forget_user_cache, require_read,
    require_write, AuthedActor,
};
use crate::docdb::{encode_str_key, successor};
use crate::general::handlers::AppState;
use crate::models::{metal_from_bson, metal_to_bson, Session};
use crate::ops::{
    bson_now_ms, clean_list, new_token, new_uuid, ok_val, spawn_audit,
    title_words, valid_day, valid_email, AppErr, MAX_MONEY, MAX_WEIGHT,
};
use crate::commodities::metals::valid_metal_name;
use crate::general::industry::{valid_gstin, valid_hsn, valid_pan, valid_phone, valid_pincode};
use crate::general::util::{bcrypt_hash, bcrypt_ok, user_sessions_key};
use crate::general::records_ext::{bson_dt_rfc, gbool, gdt_ms, gi64, gstr, rework_fine_for_metal, set_i, set_s};
use crate::general::auth::valid_password;

type HmacSha256 = Hmac<Sha256>;

const MAX_FIRMS: usize = 5;
const MAX_CATEGORIES: usize = 200;
const MAX_CATEGORY_NAME: usize = 80;
/// The most a gram (or a piece) of a category may cost, in paise.
const MAX_CATEGORY_PRICE: i64 = 100_000_000;
const MAX_PRIV_DEVICES: usize = 10;
const MAX_PIN_TRIES: i64 = 5;
const PIN_VERSION: i64 = 2;
const PIN_MAX_AGE_SECS: i64 = 60 * 24 * 3600;
const PIN_IDLE_SECS: i64 = 90 * 24 * 3600;
const DELETE_LOCK_IN_SECS: i64 = 15 * 24 * 3600;

static PIN_SECRET_CACHE: LazyLock<DashMap<String, (Vec<u8>, String)>> = LazyLock::new(DashMap::new);

const COMMON_PINS: &[&str] = &[
    "112233", "159753", "147258", "258369", "369258", "789456", "456123", "123321",
    "112211", "100200", "102030", "147852", "159357", "963852", "741852", "852963",
    "135790", "246810", "123654", "147369", "159951", "951753", "753951", "110011",
    "001122", "998877", "778899", "123789", "987123", "142536", "102938", "192837",
    "999000", "000999", "123000", "000123", "111222", "222111", "101101", "696969",
    "131313", "520520", "007007", "786786",
];

// =========================================================================
// Helpers: host check, crypto, OTP, sessions, BSON <-> JSON
// =========================================================================

pub fn bare_host(host: &str) -> String {
    let h = host.split(':').next().unwrap_or(host);
    h.trim_end_matches('.').to_ascii_lowercase()
}

pub fn on_master(state: &AppState, headers: &HeaderMap) -> bool {
    let host = headers.get("host").and_then(|v| v.to_str().ok()).unwrap_or("");
    bare_host(host) == state.cfg.master_host
}

pub fn valid_username(u: &str) -> bool {
    (3..=30).contains(&u.len())
        && u.bytes().next().is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && u.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'.' || b == b'-')
        && !super::auth::phone_like(u)
}

pub fn device_name(agent: &str) -> String {
    let browser = [
        ("AnnexOneDesktop/", "AnnexOne Desktop"),
        ("AnnexOne-Desktop/", "AnnexOne Desktop"),
        ("Edg/", "Edge"),
        ("OPR/", "Opera"),
        ("SamsungBrowser/", "Samsung Internet"),
        ("Firefox/", "Firefox"),
        ("FxiOS/", "Firefox"),
        ("CriOS/", "Chrome"),
        ("Chrome/", "Chrome"),
        ("Safari/", "Safari"),
    ]
    .iter()
    .find(|(k, _)| agent.contains(*k))
    .map(|(_, v)| *v)
    .unwrap_or("Browser");
    let os = [
        ("Android", "Android"),
        ("iPhone", "iPhone"),
        ("iPad", "iPad"),
        ("Windows", "Windows"),
        ("CrOS", "ChromeOS"),
        ("Mac OS X", "Mac"),
        ("Linux", "Linux"),
    ]
    .iter()
    .find(|(k, _)| agent.contains(*k))
    .map(|(_, v)| *v)
    .unwrap_or("an unknown system");
    format!("{browser} on {os}")
}

fn day_label(dt: DateTime<Utc>) -> String {
    dt.with_timezone(&crate::ops::ist_offset()).format("%-d %b %Y").to_string()
}

fn dev_ref(device: &str) -> String {
    let sum = Sha256::digest(format!("priv-device:{device}").as_bytes());
    hex::encode(&sum[..8])
}

fn login_hash(login: &str) -> String {
    hex::encode(Sha256::digest(login.to_ascii_lowercase().as_bytes()))
}

fn fail_key(ip: &str, login: &str) -> String {
    format!("annexprime:fail:{}:{}", super::util::net_of(ip), login_hash(login))
}

fn clear_session_cookie(resp: &mut Response) {
    if let Ok(v) = HeaderValue::from_str("annexprime_session=; Path=/api; Max-Age=0; HttpOnly; SameSite=Strict") {
        resp.headers_mut().append(SET_COOKIE, v);
    }
}

pub fn load_pin_secret(state: &AppState) -> anyhow::Result<(Vec<u8>, String)> {
    let cache_k = state.cfg.backup_dir.clone();
    if let Some(v) = PIN_SECRET_CACHE.get(&cache_k) {
        return Ok(v.value().clone());
    }
    let mut text = state.cfg.mpin_key.trim().to_string();
    if text.is_empty() {
        let path = Path::new(&state.cfg.backup_dir)
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("mpin.key");
        if let Ok(s) = std::fs::read_to_string(&path) {
            text = s.trim().to_string();
        } else {
            text = new_token();
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            std::fs::write(&path, format!("{text}\n"))?;
        }
    }
    let key = hex::decode(&text)?;
    if key.len() < 32 {
        anyhow::bail!("MPIN_KEY must be at least 64 hex characters");
    }
    let mut mac = HmacSha256::new_from_slice(&key)?;
    mac.update(b"annexprime-mpin-key-id");
    let kid = hex::encode(&mac.finalize().into_bytes()[..8]);
    PIN_SECRET_CACHE.insert(cache_k, (key.clone(), kid.clone()));
    Ok((key, kid))
}

pub fn pin_hash(secret: &[u8], device: &str, company: &str, pin: &str, salt: &[u8]) -> Vec<u8> {
    let mut mac = HmacSha256::new_from_slice(secret).expect("hmac key");
    mac.update(format!("annexprime-mpin-v2\0{device}\0{company}\0{pin}").as_bytes());
    let digest = mac.finalize().into_bytes();
    let params = Params::new(19 * 1024, 2, 1, Some(32)).expect("argon2 params");
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut out = vec![0u8; 32];
    let _ = argon.hash_password_into(&digest, salt, &mut out);
    out
}

pub fn pin_live(doc: &Document, kid: &str) -> bool {
    if gi64(doc, "v") != PIN_VERSION || gstr(doc, "kid") != kid {
        return false;
    }
    let now_ms = Utc::now().timestamp_millis();
    let at_ms = gdt_ms(doc, "c_at");
    let used_ms = gdt_ms(doc, "used").max(at_ms);
    (now_ms - at_ms) <= PIN_MAX_AGE_SECS * 1000 && (now_ms - used_ms) <= PIN_IDLE_SECS * 1000
}

fn pin_expires_rfc(doc: &Document) -> String {
    let at_ms = gdt_ms(doc, "c_at");
    let used_ms = gdt_ms(doc, "used").max(at_ms);
    let exp_ms = (at_ms + PIN_MAX_AGE_SECS * 1000).min(used_ms + PIN_IDLE_SECS * 1000);
    DateTime::<Utc>::from_timestamp_millis(exp_ms)
        .map(|dt| dt.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
        .unwrap_or_default()
}

fn pin_problem(pin: &str) -> &'static str {
    let b = pin.as_bytes();
    if b.len() != 6 || !b.iter().all(u8::is_ascii_digit) {
        return "The M-Pin must be 6 digits";
    }
    let (mut same, mut up, mut down) = (true, true, true);
    for i in 1..6 {
        let d = b[i] as i32 - b[i - 1] as i32;
        same &= d == 0;
        up &= d == 1 || d == -9;
        down &= d == -1 || d == 9;
    }
    if same || up || down {
        return "Choose an M-Pin that is not a run like 111111 or 123456";
    }
    if (b[0..2] == b[2..4] && b[2..4] == b[4..6]) || b[0..3] == b[3..6] {
        return "Choose an M-Pin that is not a repeat like 121212 or 123123";
    }
    if COMMON_PINS.contains(&pin) {
        return "That M-Pin is among the most guessed; choose another";
    }
    ""
}

fn const_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() { return false; }
    a.iter().zip(b.iter()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

pub(crate) fn parse_device_key(key_b64: &str) -> Option<VerifyingKey> {
    let der = base64::engine::general_purpose::STANDARD.decode(key_b64).ok()?;
    if der.is_empty() || der.len() > 200 { return None; }
    VerifyingKey::from_public_key_der(&der).ok()
}

async fn pin_proof(state: &AppState, device: &str, key_b64: &str, purpose: &str, subject: &str, nonce: &str, sig_b64: &str) -> bool {
    if device.is_empty() || nonce.len() != 64 || sig_b64.is_empty() { return false; }
    let nkey = format!("annexprime:mpin-nonce:{nonce}");
    let owner_opt = state.redis.get_bytes(&nkey).await.ok().flatten();
    state.redis.del(&nkey).await;
    let Some(owner) = owner_opt else { return false };
    if !const_eq(&owner, device.as_bytes()) { return false; }
    let Some(pub_key) = parse_device_key(key_b64) else { return false };
    let Ok(raw) = base64::engine::general_purpose::STANDARD.decode(sig_b64) else { return false };
    if raw.len() != 64 { return false; }
    let Ok(sig) = Signature::from_slice(&raw) else { return false };
    let msg = format!("annexprime-mpin|{purpose}|{nonce}|{subject}");
    pub_key.verify(msg.as_bytes(), &sig).is_ok()
}

async fn pin_check(
    state: &AppState,
    actor: &AuthedActor,
    device: &str,
    company_id: &str,
    purpose: &str,
    pin: &str,
    nonce: &str,
    sig: &str,
    wrong_status: u16,
) -> Result<Document, Response> {
    if pin.len() != 6 || !pin.bytes().all(|b| b.is_ascii_digit()) {
        return Err(fail_resp(400, "Enter the 6-digit M-Pin"));
    }
    if device.is_empty() {
        return Err(fail_resp(404, "This device has no M-Pin. Use the password."));
    }
    let pk = format!("{device}:{company_id}");
    let Some((doc, _)) = state.db.get_doc(&state.db.main_db, "mpins", &pk).await.map_err(|e| AppErr::Internal(e).into_response("pin_check"))? else {
        return Err(fail_resp(404, "This company has no M-Pin on this device. Add it under Settings → Devices."));
    };
    // On a browser two people use, the M-Pin kept for a company may be a team member's: it opens the company for them, as
    // their role, and never for another account.
    if gstr(&doc, "uid") != actor.user_id {
        return Err(fail_resp(404, "This company has no M-Pin on this device. Add it under Settings → Devices."));
    }
    let key_b64 = gstr(&doc, "key");
    if !pin_proof(state, device, &key_b64, purpose, company_id, nonce, sig).await {
        return Err(fail_resp(403, "This browser could not prove it is the device the M-Pin was saved on. Try again; if it keeps failing, use the password and add the M-Pin again."));
    }
    let Ok((secret, kid)) = load_pin_secret(state) else {
        return Err(fail_resp(500, "M-Pin service unavailable"));
    };
    if !pin_live(&doc, &kid) {
        let _ = state.db.delete_doc(&state.db.main_db, "mpins", &pk).await;
        return Err(fail_resp(410, "This M-Pin expired: M-Pins are changed every 60 days. Sign in with the password, then set a new M-Pin under Settings → Devices."));
    }
    let p_ref = gstr(&doc, "ref");
    let updated = state.db.update_doc_with(&state.db.main_db, "mpins", &pk, |old| {
        if gstr(old, "ref") != p_ref { return Ok(None); }
        let mut n = old.clone();
        n.insert("fails", gi64(old, "fails") + 1);
        Ok(Some((n, ())))
    }).await.map_err(|e| AppErr::Internal(e).into_response("pin_check_inc"))?;
    let Some((_, after, _)) = updated else {
        return Err(fail_resp(410, "This M-Pin was just removed. Use the password."));
    };
    let fails = gi64(&after, "fails");
    if fails > MAX_PIN_TRIES {
        let _ = state.db.delete_doc(&state.db.main_db, "mpins", &pk).await;
        return Err(fail_resp(410, "This M-Pin was removed after too many wrong tries. Use the password."));
    }
    let salt = after.get_binary_generic("salt").map(|b| b.as_slice()).unwrap_or(&[]);
    let hash = after.get_binary_generic("hash").map(|b| b.as_slice()).unwrap_or(&[]);
    if !const_eq(&pin_hash(&secret, device, company_id, pin, salt), hash) {
        let left = MAX_PIN_TRIES - fails;
        if left <= 0 {
            let _ = state.db.delete_doc(&state.db.main_db, "mpins", &pk).await;
            spawn_audit(&state.db, actor, "removed M-Pin", "users", &actor.user_id, &format!("The M-Pin on {} was removed after {MAX_PIN_TRIES} wrong tries", device_name(&gstr(&after, "agent"))), "POST", "/api/firms/switch", None::<&Value>, Some(&json!({ "mpin": false })));
            return Err(fail_resp(410, &format!("Wrong M-Pin {MAX_PIN_TRIES} times, so it is removed from this device. Use the password.")));
        }
        let word = if left == 1 { "try" } else { "tries" };
        return Err(fail_resp(wrong_status, &format!("Wrong M-Pin. {left} {word} left before it is removed from this device.")));
    }
    let now = bson_now_ms();
    let _ = state.db.update_doc_with(&state.db.main_db, "mpins", &pk, |old| {
        if gstr(old, "ref") != p_ref { return Ok(None); }
        let mut n = old.clone();
        n.insert("fails", 0i64);
        n.insert("used", now);
        Ok(Some((n, ())))
    }).await;
    Ok(after)
}

/// The emailed codes are mail.rs's: one place makes, limits and checks them, with Redis or without it.
async fn send_otp_code(_: &Arc<AppState>, purpose: &str, email: &str) -> Result<String, Response> {
    let Some(a) = crate::general::live::app() else { return Err(fail_resp(503, "Verification service unavailable; try again")) };
    crate::general::mail::new_code(&a, purpose, email).await.map_err(|e| fail_resp(e.0, e.1))
}

async fn check_otp_code(_: &AppState, purpose: &str, email: &str, code: &str) -> Result<(), Response> {
    let Some(a) = crate::general::live::app() else { return Err(fail_resp(503, "Verification service unavailable; try again")) };
    crate::general::mail::check_code(&a, purpose, email, code).await.map_err(Response::from)
}

pub async fn sessions_of(state: &AppState, user_id: &str) -> Result<BTreeMap<String, Session>, AppErr> {
    let skey = user_sessions_key(user_id);
    let keys = state.redis.smembers_str(&skey).await;
    if keys.is_empty() { return Ok(BTreeMap::new()); }
    let vals = state.redis.mget_bytes(&keys).await;
    let mut live = BTreeMap::new();
    let mut ended = Vec::new();
    for (k, v) in keys.into_iter().zip(vals) {
        if let Some(raw) = v {
            // One left unused past IDLE_LIMIT has ended, though its key may wait for its next request.
            if let Some(s) = serde_json::from_slice::<Session>(&raw).ok().filter(|s| (Utc::now() - s.used.unwrap_or(s.seen)).num_milliseconds() <= crate::general::auth::IDLE_LIMIT.as_millis() as i64) {
                live.insert(k, s);
                continue;
            }
        }
        ended.push(k);
    }
    for k in ended { state.redis.srem_str(&skey, &k).await; }
    Ok(live)
}

/// end_sessions signs a person out everywhere but the session keep_key, computers too when none is kept, and removes
/// their M-Pins but the device keep_dev's. It answers whether all of that was done: a caller who promises it must say so
/// when it was not.
async fn end_sessions(user_id: &str, keep_key: &str, keep_dev: &str) -> bool {
    let Some(a) = super::live::app() else { return false };
    let ended = super::auth::end_sessions(&a, user_id, keep_key).await;
    let pins = super::pins::drop_pins(&a, user_id, keep_dev).await;
    if let Err(e) = &ended {
        tracing::warn!("signing {user_id} out everywhere: {e}");
    }
    if let Err(e) = &pins {
        tracing::warn!("removing the M-Pins of {user_id}: {e}");
    }
    ended.is_ok() && pins.is_ok()
}

/// forget_session drops a session from the memory of both families of modules, so it ends at once in each.
fn forget_session(state: &AppState, key: &str) {
    state.auth.hot_sessions.remove(key);
    if let Some(a) = super::live::app() {
        a.hot.sessions.forget(key);
    }
}

const NOT_ALL_OUT: &str = "but not every other device could be signed out. Try Sign out everywhere again in a minute.";

/// people_in is everyone who can work in a company: its team, and the account that owns it (whose own first company may
/// be another).
async fn people_in(state: &AppState, tid: &str, owner: &str) -> Vec<String> {
    let team = state.db.find_docs_by_tid(&state.db.main_db, "users", tid).await.unwrap_or_default();
    let mut ids: Vec<String> = team.iter().map(|(d, _)| gstr(d, "_id")).filter(|id| id != owner).collect();
    ids.push(owner.to_string());
    ids
}

/// end_in_firm signs these people out of one company, on the web and in AnnexOne Desktop. keep_key is the session of the
/// person doing it, which stays; stays says which other devices may.
async fn end_in_firm(state: &AppState, tid: &str, people: &[String], keep_key: &str, stays: impl Fn(&str) -> bool) {
    for user_id in people {
        let Ok(map) = sessions_of(state, user_id).await else { continue };
        let skey = user_sessions_key(user_id);
        let mut to_del = Vec::new();
        for (k, s) in map {
            if k != keep_key && s.tenant_id == tid && !stays(&s.device) {
                forget_session(state, &k);
                state.redis.srem_str(&skey, &k).await;
                to_del.push(k);
            }
        }
        state.redis.del_many(&to_del).await;
    }
    for (d, _) in state.db.find_docs_by_tid(&state.db.main_db, "printing_devices", tid).await.unwrap_or_default() {
        if people.contains(&gstr(&d, "uid")) && !stays(&super::desktop::device_id_of(&d)) {
            end_printer(state, &d, "This company signed out its computers. Sign in again.").await;
        }
    }
}

pub async fn end_printers_for_user(state: &AppState, user_id: &str) {
    let rows = state
        .db
        .query_idx_docs(&state.db.main_db, "printing_devices", "uid_1", encode_str_key(user_id), None, None, false, false, None)
        .await
        .unwrap_or_default();
    for (d, _) in rows {
        end_printer(state, &d, "The account that signed in this computer was signed out everywhere.").await;
    }
}

/// end_printer signs one computer out of AnnexOne Desktop: its token stops at once, and the app hears why.
pub async fn end_printer(state: &AppState, d: &Document, why: &str) {
    if gstr(d, "tok_h").is_empty() {
        return;
    }
    let (did, tid) = (gstr(d, "_id"), gstr(d, "tid"));
    let _ = state.db.update_doc_with(&state.db.main_db, "printing_devices", &did, |old| {
        let mut n = old.clone();
        n.remove("tok_h");
        Ok(Some((n, ())))
    }).await;
    super::desktop::forget_token(d);
    let chan = format!("annexprime:{}:print:chan:{tid}:{did}", state.cfg.database);
    let _ = state.redis.publish_raw(&chan, &json!({ "e": "revoked", "d": { "message": why } }).to_string()).await;
    state.redis.del(&format!("annexprime:{}:print:device:{tid}:{did}", state.cfg.database)).await;
    state.redis.publish_changed(&tid, "printing", "", false);
}

async fn drop_pins_in_firm(state: &AppState, tid: &str) {
    let rows = state.db.find_docs_by_tid(&state.db.main_db, "mpins", tid).await.unwrap_or_default();
    for (d, _) in rows {
        let _ = state.db.delete_doc(&state.db.main_db, "mpins", &gstr(&d, "_id")).await;
    }
}

async fn save_session_keep_ttl(state: &AppState, key: &str, sess: &Session) -> bool {
    let Ok(data) = serde_json::to_vec(sess) else { return false };
    // Written over the session as it stands, never made anew: one ended meanwhile stays ended.
    for _ in 0..4 {
        let Ok(Some(old)) = state.redis.get_bytes(key).await else { return false };
        match state.redis.one(crate::kv::Op::Swap(key.to_string(), old.to_vec(), data.clone())).await {
            Ok(v) if v.int() == 1 => {
                forget_session(state, key);
                return true;
            }
            Ok(_) => {}
            Err(_) => return false,
        }
    }
    false
}

fn firm_ids(user_doc: &Document) -> Vec<String> {
    let mut out = vec![gstr(user_doc, "tid")];
    if let Ok(arr) = user_doc.get_array("firms") {
        for f in arr.iter().filter_map(Bson::as_str) {
            if !f.is_empty() && !out.iter().any(|x| x == f) {
                out.push(f.to_string());
            }
        }
    }
    out
}

pub fn user_doc_to_json(d: &Document) -> Value {
    let mut m = Map::new();
    m.insert("id".into(), json!(gstr(d, "_id")));
    m.insert("name".into(), json!(gstr(d, "name")));
    m.insert("email".into(), json!(gstr(d, "email")));
    m.insert("username".into(), json!(gstr(d, "uname")));
    let sign = gstr(d, "sign");
    if !sign.is_empty() { m.insert("signature".into(), json!(sign)); }
    m.insert("role".into(), json!(gstr(d, "role")));
    if !gstr(d, "role_id").is_empty() { m.insert("roleId".into(), json!(gstr(d, "role_id"))); }
    m.insert("active".into(), json!(gbool(d, "active")));
    if gbool(d, "root") { m.insert("root".into(), json!(true)); }
    if gbool(d, "ai_full") { m.insert("aiFull".into(), json!(true)); }
    if gbool(d, "live_rate") { m.insert("liveRate".into(), json!(true)); }
    let st = gi64(d, "st_mb");
    if st != 0 { m.insert("storageMb".into(), json!(st)); }
    let up = gi64(d, "up_mb");
    if up != 0 { m.insert("uploadMb".into(), json!(up)); }
    Value::Object(m)
}

pub fn company_doc_to_json(d: &Document) -> Value {
    let mut m = Map::new();
    m.insert("id".into(), json!(gstr(d, "_id")));
    m.insert("name".into(), json!(gstr(d, "name")));
    m.insert("slug".into(), json!(gstr(d, "slug")));
    if !gstr(d, "uname").is_empty() { m.insert("username".into(), json!(gstr(d, "uname"))); }
    m.insert("currency".into(), json!(if gstr(d, "cur").is_empty() { "INR".into() } else { gstr(d, "cur") }));
    m.insert("businessType".into(), json!(gstr(d, "b_type")));
    if !gstr(d, "works_in").is_empty() { m.insert("worksIn".into(), json!(gstr(d, "works_in"))); }
    if !gstr(d, "ind").is_empty() { m.insert("industry".into(), json!(gstr(d, "ind"))); }
    m.insert("email".into(), json!(gstr(d, "email")));
    m.insert("phone".into(), json!(gstr(d, "phone")));
    m.insert("address".into(), json!(gstr(d, "addr")));
    m.insert("city".into(), json!(gstr(d, "city")));
    m.insert("state".into(), json!(gstr(d, "state")));
    m.insert("pincode".into(), json!(gstr(d, "pin")));
    m.insert("gstin".into(), json!(gstr(d, "gstin")));
    if d.get_bool("gstin_ok").unwrap_or(false) { m.insert("gstinVerified".into(), json!(true)); }
    m.insert("pan".into(), json!(gstr(d, "pan")));
    if let Ok(bank) = d.get_document("bank") {
        m.insert("bank".into(), json!({
            "name": gstr(bank, "name"), "holder": gstr(bank, "holder"),
            "account": gstr(bank, "account"), "ifsc": gstr(bank, "ifsc"), "branch": gstr(bank, "branch"),
        }));
    }
    m.insert("upi".into(), json!(gstr(d, "upi")));
    m.insert("logo".into(), json!(gstr(d, "logo_img")));
    if let Ok(lf) = d.get_document("logo_fit") {
        let mut lm = Map::new();
        let sz = lf.get_f64("size").unwrap_or(0.0);
        if sz != 0.0 { lm.insert("size".into(), json!(sz)); }
        if !gstr(lf, "shape").is_empty() { lm.insert("shape".into(), json!(gstr(lf, "shape"))); }
        let z = lf.get_f64("zoom").unwrap_or(0.0);
        if z != 0.0 { lm.insert("zoom".into(), json!(z)); }
        lm.insert("x".into(), json!(lf.get_f64("x").unwrap_or(0.5)));
        lm.insert("y".into(), json!(lf.get_f64("y").unwrap_or(0.5)));
        m.insert("logoFit".into(), Value::Object(lm));
    }
    m.insert("goldMg".into(), json!(gi64(d, "fg")));
    m.insert("silverMg".into(), json!(gi64(d, "fs")));
    if let Ok(fx) = d.get_document("fx") {
        let mut fxm = Map::new();
        for (k, v) in fx { fxm.insert(k.clone(), json!(v.as_i64().or_else(|| v.as_i32().map(i64::from)).unwrap_or(0))); }
        if !fxm.is_empty() { m.insert("metalsMg".into(), Value::Object(fxm)); }
    }
    if let Ok(pr) = d.get_document("print") { m.insert("print".into(), print_doc_to_json(pr)); }
    if let Ok(rt) = d.get_document("p_rt") {
        let rd = |k: &str| {
            let sub = rt.get_document(k).ok();
            json!({
                "deviceId": sub.map(|s| gstr(s, "dev")).unwrap_or_default(),
                "printer": sub.map(|s| gstr(s, "printer")).unwrap_or_default(),
            })
        };
        m.insert("printRoutes".into(), json!({ "invoice": rd("inv"), "payment": rd("pay"), "statement": rd("stm"), "label": rd("lbl") }));
    }
    if let Ok(st) = d.get_document("set") { m.insert("settings".into(), settings_doc_to_json(st)); }
    let wtpl: Vec<Value> = d.get_array("w_tpl").ok().map(|a| a.iter().filter_map(Bson::as_document).map(|t| {
        let mut tm = json!({ "id": gstr(t, "id"), "name": gstr(t, "name"), "type": gstr(t, "type") });
        let days = gi64(t, "days");
        if days != 0 { tm.as_object_mut().unwrap().insert("days".into(), json!(days)); }
        tm
    }).collect()).unwrap_or_default();
    m.insert("workTemplates".into(), Value::Array(wtpl));
    let prct: Vec<Value> = d.get_array("prc_t").ok().map(|a| a.iter().filter_map(Bson::as_document).map(|t| {
        json!({
            "id": gstr(t, "id"), "name": gstr(t, "name"), "templateId": gstr(t, "tpl"),
            "ratePaise": gi64(t, "rate"), "rateMilli": gi64(t, "rate_m"),
            "employeeRatePaise": gi64(t, "e_rate"), "employeeRateMilli": gi64(t, "e_rate_m"),
            "pieceRatePaise": gi64(t, "p_rate"), "pieceRateMilli": gi64(t, "p_rate_m"),
            "employeePieceRatePaise": gi64(t, "e_p_rate"), "employeePieceRateMilli": gi64(t, "e_p_rate_m"),
        })
    }).collect()).unwrap_or_default();
    m.insert("processTypes".into(), Value::Array(prct));
    let rgrp: Vec<Value> = d.get_array("r_grp").ok().map(|a| a.iter().filter_map(Bson::as_document).map(|g| {
        let pids: Vec<String> = g.get_array("pro_ids").ok().map(|p| p.iter().filter_map(Bson::as_str).map(String::from).collect()).unwrap_or_default();
        let mut gm = json!({
            "id": gstr(g, "id"), "name": gstr(g, "name"), "metal": metal_from_bson(&gstr(g, "c")),
            "minTouchBps": gi64(g, "min_t"), "maxTouchBps": gi64(g, "max_t"), "minStockMg": gi64(g, "min_wt"),
            "productIds": pids,
        });
        if !gstr(g, "par").is_empty() { gm.as_object_mut().unwrap().insert("parent".into(), json!(gstr(g, "par"))); }
        if let Ok(pm) = g.get_document("p_min") {
            let mut pmm = Map::new();
            for (k, v) in pm { pmm.insert(k.clone(), json!(v.as_i64().or_else(|| v.as_i32().map(i64::from)).unwrap_or(0))); }
            if !pmm.is_empty() { gm.as_object_mut().unwrap().insert("productMins".into(), Value::Object(pmm)); }
        }
        gm
    }).collect()).unwrap_or_default();
    m.insert("rangeGroups".into(), Value::Array(rgrp));
    if gbool(d, "priv") { m.insert("private".into(), json!(true)); }
    if let Ok(cc) = d.get_document("cat_clr") {
        let mut cm = Map::new();
        for (k, v) in cc { if let Some(s) = v.as_str() { cm.insert(k.clone(), json!(s)); } }
        if !cm.is_empty() { m.insert("categoryColors".into(), Value::Object(cm)); }
    }
    if let Some(tc) = trending_categories_json(d) {
        m.insert("trendingCategories".into(), tc);
    }
    Value::Object(m)
}

/// CODE_LOOK: how the company's barcodes and QR codes print (Settings → Printing → Barcodes and QR codes, v1.71): the
/// API's name of each choice, its stored name and the values it takes (none listed: a #rrggbb colour). A choice left out
/// is the app's own.
const CODE_LOOK: [(&str, &str, &[&str]); 10] = [
    ("barFormat", "bar", &["CODE128", "CODE39", "EAN13", "EAN8", "UPC", "ITF14", "codabar"]),
    ("barText", "bar_t", &["show", "hide"]),
    ("barHeight", "bar_h", &["short", "normal", "tall"]),
    ("barWidth", "bar_w", &["thin", "normal", "bold"]),
    ("qrLevel", "qr_l", &["L", "M", "Q", "H"]),
    ("qrStyle", "qr_s", &["square", "rounded", "dots"]),
    ("qrText", "qr_t", &["show", "hide"]),
    ("quiet", "quiet", &["0", "1", "2", "4"]),
    ("dark", "dark", &[]),
    ("light", "light", &[]),
];

/// FINE are the small settings of a printout (Settings → Printing → Fine settings, v1.74), for the general settings, each
/// page and the PDF's own: the API's name, the stored name and the least and most each takes. Paper, margins, the room left
/// for a printed letterhead, the signature and the UPI QR code are in millimetres; text and rows in per cent.
const FINE: [(&str, &str, f64, f64); 11] = [
    ("widthMm", "w", 50.0, 900.0),
    ("heightMm", "h", 50.0, 1500.0),
    ("topMm", "t", 0.0, 80.0),
    ("rightMm", "r", 0.0, 80.0),
    ("bottomMm", "b", 0.0, 80.0),
    ("leftMm", "l", 0.0, 80.0),
    ("textPct", "txt", 60.0, 160.0),
    ("rowPct", "row", 30.0, 250.0),
    ("letterheadMm", "lh", 0.0, 120.0),
    ("signMm", "sign", 6.0, 50.0),
    ("qrMm", "qr", 12.0, 70.0),
];

/// FINE_PICKS are the small settings chosen from a list: the table lines, the line saying when it was made, the page
/// numbers, and a colour of the company's own in place of the named ones.
const FINE_PICKS: [(&str, &str, &[&str]); 4] = [
    ("lines", "ln", &["none", "grid", "bold"]),
    ("stamp", "st", &["hide"]),
    ("pageNo", "pn", &["hide"]),
    ("colour", "clr", &[]),
];

/// picked keeps the choices that are one of their values (a table as CODE_LOOK's).
fn picked(table: &[(&str, &str, &[&str])], v: &Value) -> Document {
    let mut d = Document::new();
    let colour = |s: &str| s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit());
    for (jk, bk, ok) in table {
        let s = v.get(jk).and_then(Value::as_str).unwrap_or("").trim();
        if ok.is_empty() {
            if colour(s) { d.insert(*bk, s.to_ascii_lowercase()); }
        } else if ok.contains(&s) {
            d.insert(*bk, s);
        }
    }
    d
}

fn picked_json(table: &[(&str, &str, &[&str])], d: &Document) -> Map<String, Value> {
    table.iter().filter(|(_, bk, _)| !gstr(d, bk).is_empty()).map(|(jk, bk, _)| (jk.to_string(), json!(gstr(d, bk)))).collect()
}

/// fine_doc keeps the small settings, each brought within its limits; one left out follows the rest of the settings.
fn fine_doc(v: &Value) -> Document {
    let mut d = picked(&FINE_PICKS, v);
    for (jk, bk, min, max) in FINE {
        if let Some(n) = v.get(jk).and_then(Value::as_f64).filter(|n| *n > 0.0 || (*n == 0.0 && min == 0.0)) {
            d.insert(bk, (n.clamp(min, max) * 10.0).round() / 10.0);
        }
    }
    d
}

fn fine_json(d: &Document) -> Value {
    let mut m = picked_json(&FINE_PICKS, d);
    for (jk, bk, ..) in FINE {
        if let Ok(n) = d.get_f64(bk) { m.insert(jk.into(), json!(n)); }
    }
    Value::Object(m)
}

/// LOOK are a page's own settings that are words: the API's name, the stored one and how long it may be.
const LOOK: [(&str, &str, usize); 12] = [
    ("pageSize", "size", 20), ("orientation", "orient", 20), ("signImage", "sign_img", 80), ("signLabel", "sign_l", 60), ("accent", "accent", 20), ("textSize", "txt", 20),
    ("margin", "mrg", 20), ("terms", "terms", 1500), ("footer", "foot", 150), ("layoutId", "layout", 80), ("deviceId", "dev", 80), ("printer", "printer", 200),
];

/// look_doc is how one page prints (or the PDF's general settings): only what was chosen is kept.
fn look_doc(v: &Value) -> Document {
    let mut one = Document::new();
    if v.get("own").and_then(Value::as_bool).unwrap_or(false) { one.insert("own", true); }
    for (jk, bk, most) in LOOK {
        let s: String = v.get(jk).and_then(Value::as_str).unwrap_or("").trim().chars().take(most).collect();
        if !s.is_empty() { one.insert(bk, s); }
    }
    for (jk, bk) in [("perPage", "per_pg"), ("prints", "n")] {
        let n = v.get(jk).and_then(Value::as_i64).unwrap_or(0);
        if n > 0 { one.insert(bk, n); }
    }
    for k in ["copies", "show"] {
        if let Some(c) = v.get(k).and_then(Value::as_array) { one.insert(k, c.iter().filter_map(Value::as_str).collect::<Vec<_>>()); }
    }
    if let Some(f) = v.get("fine") {
        let f = fine_doc(f);
        if !f.is_empty() { one.insert("fine", f); }
    }
    one
}

fn look_json(d: &Document) -> Map<String, Value> {
    let mut m = Map::new();
    if gbool(d, "own") { m.insert("own".into(), json!(true)); }
    for (jk, bk, _) in LOOK {
        let s = gstr(d, bk);
        if !s.is_empty() { m.insert(jk.into(), json!(s)); }
    }
    for (jk, bk) in [("perPage", "per_pg"), ("prints", "n")] {
        if gi64(d, bk) != 0 { m.insert(jk.into(), json!(gi64(d, bk))); }
    }
    for k in ["copies", "show"] {
        if let Ok(c) = d.get_array(k) { m.insert(k.into(), json!(c.iter().filter_map(Bson::as_str).collect::<Vec<_>>())); }
    }
    if let Ok(f) = d.get_document("fine") { m.insert("fine".into(), fine_json(f)); }
    m
}

/// parts_doc adds what both the printouts and the PDFs hold beside their general look: the statements' sheet, each page's
/// own settings and the look of barcodes and QR codes. What was not sent is not touched here.
fn parts_doc(d: &mut Document, v: &Value) {
    if let Some(st) = v.get("statement").and_then(Value::as_object) {
        let mut sd = Document::new();
        for (jk, bk) in [("pageSize", "size"), ("orientation", "orient"), ("margin", "mrg"), ("textSize", "txt")] {
            let s = st.get(jk).and_then(Value::as_str).unwrap_or("");
            // The statements' text size "normal" is a choice: it stays normal whatever the invoices use.
            if !s.is_empty() && s != "portrait" && (s != "normal" || bk == "txt") { sd.insert(bk, s); }
        }
        let sp = st.get("perPage").and_then(Value::as_i64).unwrap_or(0);
        if sp > 0 { sd.insert("per_pg", sp); }
        if !sd.is_empty() { d.insert("stmt", sd); }
    }
    if let Some(pgs) = v.get("pages").and_then(Value::as_object) {
        let pd: Document = pgs.iter().filter(|(k, _)| k.len() <= 20).take(40).map(|(k, v)| (k.clone(), look_doc(v))).filter(|(_, one)| !one.is_empty()).map(|(k, one)| (k, Bson::Document(one))).collect();
        if !pd.is_empty() { d.insert("pages", pd); }
    }
    if let Some(cv) = v.get("codes").filter(|v| v.is_object()) {
        let cd = picked(&CODE_LOOK, cv);
        if !cd.is_empty() { d.insert("codes", cd); }
    }
}

fn parts_json(m: &mut Map<String, Value>, d: &Document) {
    if let Ok(cd) = d.get_document("codes") { m.insert("codes".into(), Value::Object(picked_json(&CODE_LOOK, cd))); }
    if let Ok(st) = d.get_document("stmt") {
        m.insert("statement".into(), json!({
            "pageSize": gstr(st, "size"), "orientation": gstr(st, "orient"),
            "margin": gstr(st, "mrg"), "perPage": gi64(st, "per_pg"), "textSize": gstr(st, "txt"),
        }));
    }
    if let Ok(pgs) = d.get_document("pages") {
        let pm: Map<String, Value> = pgs.iter().filter_map(|(k, v)| Some((k.clone(), Value::Object(look_json(v.as_document()?))))).collect();
        if !pm.is_empty() { m.insert("pages".into(), Value::Object(pm)); }
    }
}

/// print_codes_json is the company's look of barcodes and QR codes, for AnnexOne Desktop (a company's stored document).
pub fn print_codes_json(company: &Document) -> Value {
    Value::Object(company.get_document("print").and_then(|p| p.get_document("codes")).map(|d| picked_json(&CODE_LOOK, d)).unwrap_or_default())
}

fn print_doc_to_json(d: &Document) -> Value {
    let copies: Vec<String> = d.get_array("copies").ok().map(|a| a.iter().filter_map(Bson::as_str).map(String::from).collect()).unwrap_or_default();
    let show: Vec<String> = d.get_array("show").ok().map(|a| a.iter().filter_map(Bson::as_str).map(String::from).collect()).unwrap_or_default();
    let mut v = json!({
        "pageSize": gstr(d, "size"),
        "orientation": gstr(d, "orient"),
        "perPage": gi64(d, "per_pg"),
        "copies": copies,
        "show": show,
        "signImage": gstr(d, "sign_img"),
        "signLabel": gstr(d, "sign_l"),
        "accent": gstr(d, "accent"),
        "textSize": gstr(d, "txt"),
        "margin": gstr(d, "mrg"),
        "terms": gstr(d, "terms"),
        "footer": gstr(d, "foot"),
    });
    let m = v.as_object_mut().unwrap();
    if let Ok(f) = d.get_document("fine") { m.insert("fine".into(), fine_json(f)); }
    parts_json(m, d);
    // The PDF's own settings: its general look, statements' sheet, pages and codes.
    if let Ok(p) = d.get_document("pdf") {
        let mut pm = look_json(p);
        parts_json(&mut pm, p);
        m.insert("pdf".into(), Value::Object(pm));
    }
    v
}

fn settings_doc_to_json(d: &Document) -> Value {
    let metals: Vec<Value> = d.get_array("metals").ok().map(|a| a.iter().filter_map(Bson::as_document).map(|ms| {
        let mut o = json!({ "name": gstr(ms, "name"), "type": gstr(ms, "type"), "unit": gstr(ms, "unit"), "decimals": gi64(ms, "w_dec") });
        let om = o.as_object_mut().unwrap();
        if !gstr(ms, "qty").is_empty() { om.insert("qty".into(), json!(gstr(ms, "qty"))); }
        // Statistics' default profit a gram and profit wastage (v1.72); the sale and purchase defaults before them are
        // no longer offered and leave with the next save.
        for (jk, bk) in [("profitRatePaise", "pf_rate"), ("profitWastageBps", "pf_wst")] {
            let v = gi64(ms, bk);
            if v != 0 { om.insert(jk.into(), json!(v)); }
        }
        o
    }).collect()).unwrap_or_default();
    let mail_to: Vec<String> = d.get_array("ml_to").ok().map(|a| a.iter().filter_map(Bson::as_str).map(String::from).collect()).unwrap_or_default();
    let mut o = json!({
        "metal": metal_from_bson(&gstr(d, "c")),
        "oneMetal": gbool(d, "one_c"),
        "weightDecimals": gi64(d, "w_dec"),
        "lowStockMail": gbool(d, "low_ml"),
        "mailTo": mail_to,
        "rackClear": gbool(d, "rc_on"),
        "rackClearMg": gi64(d, "rc_wt"),
        "rackClearAfter": gi64(d, "rc_n"),
        "rackClearUnit": gstr(d, "rc_u"),
        "productClear": gbool(d, "pc_on"),
        "productClearMg": gi64(d, "pc_wt"),
        "productClearAfter": gi64(d, "pc_n"),
        "productClearUnit": gstr(d, "pc_u"),
        "rackLowMg": gi64(d, "rl_wt"),
        "rackRefillRangeBps": gi64(d, "rf_bps"),
        "aesSendOff": gbool(d, "aes_s_off"),
        "aesReceiveOff": gbool(d, "aes_r_off"),
        "metals": metals,
        "workDays": gi64(d, "e_days"),
        "workMinutes": gi64(d, "e_mins"),
        "dueAlert": gbool(d, "due_on"),
        "dueDays": gi64(d, "due_d"),
        "dueMinPaise": gi64(d, "due_amt"),
        "dueMinFineMg": gi64(d, "due_fine"),
        "dueMail": gbool(d, "due_ml"),
        "retailNoTax": gbool(d, "rt_ntx"),
        "aesAccept": gstr(d, "aes_acc"),
    });
    if let Ok(gst) = d.get_document("gst") {
        let mut gj = json!({ "scheme": gstr(gst, "scheme"), "taxBps": gi64(gst, "tax"), "hsn": gstr(gst, "hsn") });
        if gbool(gst, "itc") { gj.as_object_mut().unwrap().insert("itc".into(), json!(true)); }
        if let Ok(sl) = gst.get_document("slab") {
            gj.as_object_mut().unwrap().insert("priceSlab".into(), json!({ "limitPaise": gi64(sl, "lim"), "lowBps": gi64(sl, "low"), "highBps": gi64(sl, "high") }));
        }
        o.as_object_mut().unwrap().insert("gst".into(), gj);
    }
    o
}

async fn device_pins_map(state: &AppState, user_id: &str, device: &str) -> BTreeMap<String, Document> {
    let mut out = BTreeMap::new();
    if device.is_empty() { return out; }
    let Ok((_, kid)) = load_pin_secret(state) else { return out };
    let rows = state.db.query_idx_docs(&state.db.main_db, "mpins", "dev_1", encode_str_key(device), None, None, false, false, None).await.unwrap_or_default();
    for (p, _) in rows {
        if gstr(&p, "uid") == user_id && pin_live(&p, &kid) {
            out.insert(gstr(&p, "tid"), p);
        }
    }
    out
}

pub async fn firm_companies(state: &AppState, user_doc: &Document) -> Vec<Document> {
    let ids = firm_ids(user_doc);
    let keys: Vec<Vec<u8>> = ids.iter().map(|id| encode_str_key(id)).collect();
    let rows = state.db.batch_get_docs(&state.db.main_db, "companies", &keys).await.unwrap_or_default();
    let mut by_id = BTreeMap::new();
    for (_, raw, _) in rows {
        if let Ok(d) = bson::deserialize_from_slice::<Document>(&raw) {
            by_id.insert(gstr(&d, "_id"), d);
        }
    }
    ids.into_iter().filter_map(|id| by_id.remove(&id)).collect()
}

async fn firm_list_json(state: &AppState, user_doc: &Document, sess: &Session) -> Vec<Value> {
    if gstr(user_doc, "role") != "owner" { return Vec::new(); }
    let rows = firm_companies(state, user_doc).await;
    let pins = device_pins_map(state, &gstr(user_doc, "_id"), &sess.device).await;
    let main_tid = gstr(user_doc, "tid");
    let mut out = Vec::new();
    for f in rows {
        let id = gstr(&f, "_id");
        let priv_on = gbool(&f, "priv");
        if priv_on && id != sess.tenant_id { continue; }
        let mut fm = json!({
            "id": id, "name": gstr(&f, "name"), "gstin": gstr(&f, "gstin"), "city": gstr(&f, "city"),
            "main": id == main_tid, "pin": pins.contains_key(&id) && !priv_on,
            "password": !gstr(&f, "fpw_h").is_empty(), "private": priv_on,
        });
        if !gstr(&f, "uname").is_empty() { fm.as_object_mut().unwrap().insert("username".into(), json!(gstr(&f, "uname"))); }
        out.push(fm);
    }
    out
}

fn privacy_of_json(co: &Document, main: bool, device: &str) -> Value {
    let dm = gstr(co, "dev_mode");
    let (mode, allowed): (&str, Vec<String>) = if dm == "selected" || dm == "this" {
        let a = co.get_array("allow_dev").ok().map(|arr| arr.iter().filter_map(Bson::as_str).map(String::from).collect()).unwrap_or_default();
        (if dm == "selected" { "selected" } else { "this" }, a)
    } else if !gstr(co, "only_dev").is_empty() {
        ("selected", vec![gstr(co, "only_dev")])
    } else {
        ("any", Vec::new())
    };
    let blocked: FxHashSet<String> = co.get_array("block_dev").ok().map(|arr| arr.iter().filter_map(Bson::as_str).map(String::from).collect()).unwrap_or_default();
    let selected: Vec<String> = allowed.iter().map(|d| dev_ref(d)).collect();
    let devices: Vec<Value> = co.get_array("priv_dev").ok().map(|arr| arr.iter().filter_map(Bson::as_document).map(|pd| {
        let id = gstr(pd, "id");
        let mut o = json!({ "ref": dev_ref(&id), "name": gstr(pd, "name"), "at": bson_dt_rfc(pd, "at").unwrap_or_default(), "current": id == device });
        if blocked.contains(&id) { o.as_object_mut().unwrap().insert("blocked".into(), json!(true)); }
        o
    }).collect()).unwrap_or_default();
    json!({
        "private": gbool(co, "priv"),
        "password": main || !gstr(co, "fpw_h").is_empty(),
        "mode": mode,
        "selected": selected,
        "devices": devices,
    })
}

/// valid_images checks a logo or signature: the company's own image, and none that belongs to a CAD design, an order or a
/// purity sample, which not everybody may see, while a logo and a signature go out on every bill.
async fn valid_images(state: &AppState, tid: &str, ids: &[String]) -> Result<(), AppErr> {
    if ids.is_empty() { return Ok(()); }
    let mut uniq = ids.to_vec();
    uniq.sort();
    uniq.dedup();
    if uniq.len() != ids.len() { return Err(AppErr::Biz("An image is missing; upload it again".into())); }
    let keys: Vec<Vec<u8>> = ids.iter().map(|id| encode_str_key(id)).collect();
    let rows = state.db.batch_get_docs(&state.db.files_db, "images", &keys).await?;
    let cnt = rows.into_iter().filter(|(_, raw, _)| bson::deserialize_from_slice::<Document>(raw).ok().is_some_and(|d| gstr(&d, "tid") == tid && !matches!(gstr(&d, "use").as_str(), "cad" | "orders" | "touch"))).count();
    if cnt != ids.len() {
        return Err(AppErr::Biz("An image is missing; upload it again".into()));
    }
    Ok(())
}

/// password_is checks the account's password before a change that asks for it again. After 30 wrong ones in 15 minutes
/// it takes none, so a session left open somewhere is no way to guess the password.
async fn password_is(state: &AppState, user_doc: &Document, password: &str) -> bool {
    let key = format!("annexprime:password-check:{}", gstr(user_doc, "_id"));
    let wrong = state.redis.get_bytes(&key).await.ok().flatten().and_then(|n| String::from_utf8_lossy(&n).parse::<i64>().ok()).unwrap_or(0);
    if wrong >= 30 {
        return false;
    }
    let right = bcrypt_ok(password, &gstr(user_doc, "pwd_h")).await;
    if !right && !password.is_empty() {
        let _ = state.redis.incr_rate_limit(&key, 900).await;
    }
    right
}

async fn taken_check(state: &AppState, username: &str, slug: &str, gstin: &str) -> Result<String, AppErr> {
    if !username.is_empty() {
        let uk = encode_str_key(username);
        if state.db.find_one_unique(&state.db.main_db, "users", "uname_1", &uk).await?.is_some()
            || state.db.find_one_unique(&state.db.main_db, "companies", "uname_1", &uk).await?.is_some()
        {
            return Ok("This username is already taken".into());
        }
    }
    if !slug.is_empty()
        && state.db.find_one_unique(&state.db.main_db, "companies", "slug_1", &encode_str_key(slug)).await?.is_some() {
            return Ok("This company ID is already taken".into());
        }
    if !gstin.is_empty() && state.db.gstin_verified_for(gstin, "").await? {
        return Ok(crate::general::web::taken_words("gstin").into());
    }
    Ok(String::new())
}

// =========================================================================
// Auth me + Signature
// =========================================================================

/// GET /api/auth/me
pub async fn me(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let master = on_master(&state, &headers);
    let (actor, sess, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, master).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    if sess.master != master { return fail_resp(401, "Please sign in"); }
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await { return r; }
    let (user_res, co_res, access_res) = tokio::join!(
        state.db.get_doc(&state.db.main_db, "users", &actor.user_id),
        state.db.get_doc(&state.db.main_db, "companies", &actor.tenant_id),
        access_for(&state.db, &state.redis, &state.auth, &actor.tenant_id),
    );
    let Some((user_doc, _)) = user_res.ok().flatten() else { return fail_resp(401, "Account unavailable") };
    let Some((co_doc, _)) = co_res.ok().flatten() else { return fail_resp(404, "Company not found") };
    let firms = firm_list_json(&state, &user_doc, &sess).await;
    let access = access_res.ok();
    let mut company = company_doc_to_json(&co_doc);
    // What employees are paid for a process is for people who read works or wages.
    super::rowjson::hide_rates(&actor.role, &mut company);
    (
        StatusCode::OK,
        Json(json!({
            "message": "Signed in",
            "user": user_doc_to_json(&user_doc),
            "company": company,
            "csrfToken": sess.csrf,
            "root": gbool(&user_doc, "root"),
            "firms": firms,
            "access": access,
        })),
    ).into_response()
}

/// PUT /api/auth/signature
pub async fn save_signature(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let (actor, _, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::PUT, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await { return r; }
    if let Err(r) = enforce_plan(&actor, "", &state.db, &state.redis, &state.auth).await { return r; }
    let img = body.get("image").and_then(Value::as_str).unwrap_or("").trim().to_string();
    if !img.is_empty() {
        if let Err(e) = valid_images(&state, &actor.tenant_id, std::slice::from_ref(&img)).await {
            return e.into_response("save_signature");
        }
    }
    let _ = state.db.update_doc_with(&state.db.main_db, "users", &actor.user_id, |old| {
        let mut n = old.clone();
        set_s(&mut n, "sign", &img);
        Ok(Some((n, ())))
    }).await;
    forget_user_cache(&state.auth, &state.redis, &state.db, &actor.user_id);
    let msg = if img.is_empty() { "Your signature is removed" } else { "Your signature is saved" };
    ok_val(StatusCode::OK, msg, json!({ "signature": img }))
}

// =========================================================================
// Company (PATCH /api/company byPart) + Categories
// =========================================================================

/// PATCH /api/company
pub async fn patch_company(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let (actor, _, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::PATCH, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await { return r; }
    if let Err(r) = enforce_plan(&actor, "", &state.db, &state.redis, &state.auth).await { return r; }
    let tid = &actor.tenant_id;

    // Dispatch by the part of the settings the request names.
    if let Some(details) = body.get("details") {
        if let Err(r) = require_write(&actor, "team") { return r; }
        return update_company_details(&state, &actor, details).await;
    }
    if body.get("logo").is_some() {
        if let Err(r) = require_write(&actor, "team") { return r; }
        return update_company_logo(&state, &actor, &body).await;
    }
    if let Some(pr) = body.get("print") {
        if let Err(r) = require_write(&actor, "team") { return r; }
        return update_company_print(&state, &actor, pr).await;
    }
    if let Some(rt) = body.get("printRoutes") {
        if let Err(r) = require_write(&actor, "printing") { return r; }
        return update_company_print_routes(&state, &actor, rt).await;
    }
    if let Some(st) = body.get("settings") {
        if let Err(r) = require_write(&actor, "team") { return r; }
        return update_company_settings(&state, &actor, st).await;
    }
    if body.get("templates").is_some() {
        if let Err(r) = require_write(&actor, "works") { return r; }
        return save_work_templates(&state, &actor, &body).await;
    }
    if body.get("processTypes").is_some() {
        if let Err(r) = require_write(&actor, "products") { return r; }
        return save_process_types(&state, &actor, &body).await;
    }
    if body.get("rangeGroup").is_some() || body.get("dropRangeGroup").is_some() {
        if let Err(r) = require_write(&actor, "products") { return r; }
        return save_range_group(&state, &actor, &body).await;
    }
    let _ = tid;
    fail_resp(400, "Choose what company setting to save")
}

/// details_wrong says what is wrong with a business's details, as registering checks them (auth.rs, clean_company); one left
/// blank passes, for companies older than the rule. A GSTIN above all is held to its form: its state decides a bill's tax,
/// and other businesses' bills find the company by it.
fn details_wrong(phone: &str, addr: &str, city: &str, state: &str, pin: &str, gstin: &str, pan: &str) -> Option<&'static str> {
    if !phone.is_empty() && !valid_phone(phone) { return Some("Enter a valid business phone number: 7–15 digits"); }
    if addr.chars().count() > 500 { return Some("Keep the address to 500 characters"); }
    if city.chars().count() > 80 || state.chars().count() > 80 { return Some("Keep the city and the state to 80 characters"); }
    if !pin.is_empty() && !valid_pincode(pin) { return Some("Enter a 6-digit PIN code"); }
    if !valid_gstin(gstin) { return Some("Enter a valid 15-character GSTIN, or leave it blank"); }
    if !valid_pan(pan) { return Some("Enter a valid 10-character PAN, or leave it blank"); }
    None
}

async fn update_company_details(state: &AppState, actor: &AuthedActor, in_v: &Value) -> Response {
    let tid = &actor.tenant_id;
    let name = title_words(in_v.get("name").and_then(Value::as_str).unwrap_or(""));
    let b_type = title_words(in_v.get("businessType").and_then(Value::as_str).unwrap_or(""));
    let email = in_v.get("email").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
    let phone = in_v.get("phone").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let addr = in_v.get("address").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let city = title_words(in_v.get("city").and_then(Value::as_str).unwrap_or(""));
    let st = title_words(in_v.get("state").and_then(Value::as_str).unwrap_or(""));
    let pin = in_v.get("pincode").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let gstin = in_v.get("gstin").and_then(Value::as_str).unwrap_or("").trim().to_ascii_uppercase();
    let pan = in_v.get("pan").and_then(Value::as_str).unwrap_or("").trim().to_ascii_uppercase();
    let upi = in_v.get("upi").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let ind = in_v.get("industry").and_then(Value::as_str).unwrap_or("").trim().to_string();
    if name.chars().count() < 2 || name.len() > 160 { return fail_resp(400, "Enter a business name of 2–160 characters"); }
    if !email.is_empty() && !valid_email(&email) { return fail_resp(400, "Enter a valid business email"); }
    if !upi.is_empty() && (!upi.contains('@') || upi.len() > 130) { return fail_resp(400, "Enter a UPI ID like shop@okaxis, or leave it blank"); }
    if let Some(why) = details_wrong(&phone, &addr, &city, &st, &pin, &gstin, &pan) { return fail_resp(400, why); }
    if b_type.chars().count() > 40 || ind.len() > 40 { return fail_resp(400, "Choose the kind of business from the list"); }

    let mut bank_ok = true;
    let bank_doc = in_v.get("bank").and_then(Value::as_object).and_then(|b| {
        let nm = title_words(b.get("name").and_then(Value::as_str).unwrap_or(""));
        let hl = b.get("holder").and_then(Value::as_str).unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
        let ac = b.get("account").and_then(Value::as_str).unwrap_or("").replace(' ', "");
        let ifsc = b.get("ifsc").and_then(Value::as_str).unwrap_or("").trim().to_ascii_uppercase();
        let br = title_words(b.get("branch").and_then(Value::as_str).unwrap_or(""));
        // A bank account number is digits (letters at some banks), an IFSC 11 letters and digits.
        let word = |s: &str, most: usize| s.len() <= most && s.bytes().all(|b| b.is_ascii_alphanumeric());
        bank_ok = nm.chars().count() <= 100 && hl.chars().count() <= 160 && br.chars().count() <= 100 && word(&ac, 34) && (ifsc.is_empty() || (ifsc.len() == 11 && word(&ifsc, 11)));
        if nm.is_empty() && hl.is_empty() && ac.is_empty() && ifsc.is_empty() && br.is_empty() { return None; }
        let mut d = Document::new();
        set_s(&mut d, "name", &nm); set_s(&mut d, "holder", &hl); set_s(&mut d, "account", &ac);
        set_s(&mut d, "ifsc", &ifsc); set_s(&mut d, "branch", &br);
        Some(d)
    });

    if !bank_ok { return fail_resp(400, "Check the bank details: an account number of letters and digits, and an 11-character IFSC"); }

    // Another account's email is not taken over by writing it here.
    if actor.role == "owner" && !email.is_empty() {
        let (Ok(Some((co, _))), Ok(Some((owner, _)))) = (state.db.get_doc(&state.db.main_db, "companies", tid).await, state.db.get_doc(&state.db.main_db, "users", &actor.user_id).await) else {
            return fail_resp(503, "Could not check the email; try again in a moment");
        };
        if email != gstr(&co, "email") {
            if let Err(r) = email_free(state, &email, &owner).await { return r; }
        }
    }
    // A GSTIN verified for another company is theirs; one nobody has verified may be typed by several. A company that gave it
    // before it was verified for the other keeps it, and can go on saving its other details.
    if !gstin.is_empty() {
        let held = match state.db.gstin_verified_for(&gstin, tid).await {
            Ok(true) => state.db.get_doc(&state.db.main_db, "companies", tid).await.map(|co| co.is_some_and(|(co, _)| gstr(&co, "gstin") != gstin)),
            other => other,
        };
        match held {
            Ok(false) => {}
            Ok(true) => return fail_resp(409, crate::general::web::taken_words("gstin")),
            Err(e) => return AppErr::Internal(e).into_response("update_company_details"),
        }
    }
    let mut email_err: Option<&'static str> = None;
    let res = state.db.update_doc_with(&state.db.main_db, "companies", tid, |old| {
        if email != gstr(old, "email") && actor.role != "owner" {
            email_err = Some("Only the company owner can change the business email");
            return Ok(None);
        }
        let mut d = old.clone();
        d.insert("name", &name);
        set_s(&mut d, "b_type", &b_type);
        set_s(&mut d, "email", &email);
        set_s(&mut d, "phone", &phone);
        set_s(&mut d, "addr", &addr);
        set_s(&mut d, "city", &city);
        set_s(&mut d, "state", &st);
        set_s(&mut d, "pin", &pin);
        // The mark is for the GSTIN that was checked, so another one starts without it.
        if gstin != gstr(old, "gstin") { d.remove("gstin_ok"); }
        set_s(&mut d, "gstin", &gstin);
        set_s(&mut d, "pan", &pan);
        if !ind.is_empty() { d.insert("ind", &ind); }
        set_s(&mut d, "upi", &upi);
        if let Some(ref bk) = bank_doc { d.insert("bank", bk.clone()); } else { d.remove("bank"); }
        Ok(Some((d, ())))
    }).await;
    if let Some(msg) = email_err { return fail_resp(422, msg); }
    let Some((before, after, _)) = (match res { Ok(v) => v, Err(e) => return AppErr::Internal(e).into_response("update_company_details") }) else {
        return fail_resp(404, "Company not found");
    };
    state.auth.hot_companies.remove(tid);
    state.redis.publish_changed(tid, "company", "", false);
    spawn_audit(&state.db, actor, "updated company", "companies", tid, &name, "PATCH", "/api/company", Some(&company_doc_to_json(&before)), Some(&company_doc_to_json(&after)));
    ok_val(StatusCode::OK, "Business details saved", company_doc_to_json(&after))
}

async fn update_company_logo(state: &AppState, actor: &AuthedActor, body: &Value) -> Response {
    let tid = &actor.tenant_id;
    let logo = body.get("logo").and_then(Value::as_str).unwrap_or("").trim().to_string();
    if !logo.is_empty() {
        if let Err(e) = valid_images(state, tid, std::slice::from_ref(&logo)).await {
            return e.into_response("update_logo");
        }
    }
    let logo_fit = if logo.is_empty() { None } else {
        body.get("logoFit").and_then(Value::as_object).map(|f| {
            let mut d = Document::new();
            let sz = f.get("size").and_then(Value::as_f64).unwrap_or(0.0);
            let zm = f.get("zoom").and_then(Value::as_f64).unwrap_or(0.0);
            let x = f.get("x").and_then(Value::as_f64).unwrap_or(0.5).clamp(0.0, 1.0);
            let y = f.get("y").and_then(Value::as_f64).unwrap_or(0.5).clamp(0.0, 1.0);
            let (sz, zm) = (sz.clamp(0.0, 200.0), zm.clamp(0.0, 20.0));
            let sh = f.get("shape").and_then(Value::as_str).unwrap_or("");
            if sz != 0.0 && (sz - 20.0).abs() > 0.01 { d.insert("size", sz); }
            if !sh.is_empty() { d.insert("shape", sh); }
            if zm != 0.0 && (zm - 1.0).abs() > 0.01 { d.insert("zoom", zm); }
            d.insert("x", x); d.insert("y", y);
            d
        })
    };
    let res = state.db.update_doc_with(&state.db.main_db, "companies", tid, |old| {
        let mut d = old.clone();
        if logo.is_empty() { d.remove("logo_img"); d.remove("logo_fit"); } else {
            d.insert("logo_img", &logo);
            if let Some(ref lf) = logo_fit { d.insert("logo_fit", lf.clone()); } else { d.remove("logo_fit"); }
        }
        Ok(Some((d, ())))
    }).await;
    let Some((_, after, _)) = (match res { Ok(v) => v, Err(e) => return AppErr::Internal(e).into_response("update_logo") }) else {
        return fail_resp(404, "Company not found");
    };
    state.auth.hot_companies.remove(tid);
    state.redis.publish_changed(tid, "company", "", false);
    ok_val(StatusCode::OK, if logo.is_empty() { "Logo removed" } else { "Logo saved" }, company_doc_to_json(&after))
}

pub async fn update_company_print(state: &AppState, actor: &AuthedActor, in_v: &Value) -> Response {
    let tid = &actor.tenant_id;
    let page_size = in_v.get("pageSize").and_then(Value::as_str).unwrap_or("");
    let per_page = in_v.get("perPage").and_then(Value::as_i64).unwrap_or(1);
    let mut orient = in_v.get("orientation").and_then(Value::as_str).unwrap_or("").to_string();
    if orient == "portrait" { orient.clear(); }
    if per_page == 2 { orient = "landscape".into(); }
    let copies: Vec<String> = in_v.get("copies").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect()).unwrap_or_default();
    let show: Vec<String> = in_v.get("show").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect()).unwrap_or_default();
    let fits = |k: &str, most: usize| in_v.get(k).and_then(Value::as_str).unwrap_or("").trim().chars().count() <= most;
    if !matches!(page_size, "A4" | "A5" | "Letter" | "Legal" | "Custom") || !(per_page == 1 || per_page == 2) || copies.is_empty() || copies.len() > 10
        || copies.iter().any(|c| c.chars().count() > 40) || !fits("signLabel", 60) || !fits("orientation", 20) {
        return fail_resp(400, "Choose a page size, portrait or landscape, 1 or 2 copies a sheet, at least one copy and a signature label of up to 60 characters");
    }
    let sign_img = in_v.get("signImage").and_then(Value::as_str).unwrap_or("").to_string();
    if !sign_img.is_empty() {
        if let Err(e) = valid_images(state, tid, std::slice::from_ref(&sign_img)).await {
            return e.into_response("update_print_sign");
        }
    }
    if !fits("terms", 1500) || !fits("footer", 150) || !["accent", "textSize", "margin"].iter().all(|k| fits(k, 20)) || show.len() > 60 || show.iter().any(|s| s.len() > 40) {
        return fail_resp(400, "Keep the terms to 1,500 characters and the footer to 150");
    }
    let pages_sent = in_v.get("pages").is_some();
    let stmt_sent = in_v.get("statement").is_some();
    let codes_sent = in_v.get("codes").is_some();
    let mut pr_doc = doc! { "size": page_size, "per_pg": per_page, "copies": copies, "show": show };
    set_s(&mut pr_doc, "orient", &orient);
    set_s(&mut pr_doc, "sign_img", &sign_img);
    set_s(&mut pr_doc, "sign_l", in_v.get("signLabel").and_then(Value::as_str).unwrap_or("").trim());
    let acc = in_v.get("accent").and_then(Value::as_str).unwrap_or("");
    if acc != "black" { set_s(&mut pr_doc, "accent", acc); }
    let txt = in_v.get("textSize").and_then(Value::as_str).unwrap_or("");
    if txt != "normal" { set_s(&mut pr_doc, "txt", txt); }
    let mrg = in_v.get("margin").and_then(Value::as_str).unwrap_or("");
    if mrg != "normal" { set_s(&mut pr_doc, "mrg", mrg); }
    set_s(&mut pr_doc, "terms", in_v.get("terms").and_then(Value::as_str).unwrap_or("").trim());
    set_s(&mut pr_doc, "foot", in_v.get("footer").and_then(Value::as_str).unwrap_or("").trim());
    if let Some(f) = in_v.get("fine") {
        let f = fine_doc(f);
        if !f.is_empty() { pr_doc.insert("fine", f); }
    }
    parts_doc(&mut pr_doc, in_v);
    // The PDFs' own settings (v1.74), apart from what prints: kept whole even while the PDFs follow the print settings.
    let pdf_sent = in_v.get("pdf").is_some();
    if let Some(v) = in_v.get("pdf").filter(|v| v.is_object()) {
        let mut pd = look_doc(v);
        parts_doc(&mut pd, v);
        let sign = gstr(&pd, "sign_img");
        if !sign.is_empty() && sign != sign_img {
            if let Err(e) = valid_images(state, tid, std::slice::from_ref(&sign)).await {
                return e.into_response("update_print_sign");
            }
        }
        if !pd.is_empty() { pr_doc.insert("pdf", pd); }
    }

    let res = state.db.update_doc_with(&state.db.main_db, "companies", tid, |old| {
        let mut d = old.clone();
        let mut p = pr_doc.clone();
        if let Ok(old_p) = old.get_document("print") {
            if !stmt_sent { if let Ok(s) = old_p.get_document("stmt") { p.insert("stmt", s.clone()); } }
            if !pages_sent { if let Ok(pg) = old_p.get_document("pages") { p.insert("pages", pg.clone()); } }
            if !codes_sent { if let Ok(cd) = old_p.get_document("codes") { p.insert("codes", cd.clone()); } }
            if !pdf_sent { if let Ok(pd) = old_p.get_document("pdf") { p.insert("pdf", pd.clone()); } }
        }
        d.insert("print", p);
        Ok(Some((d, ())))
    }).await;
    let Some((_, after, _)) = (match res { Ok(v) => v, Err(e) => return AppErr::Internal(e).into_response("update_print") }) else {
        return fail_resp(404, "Company not found");
    };
    state.auth.hot_companies.remove(tid);
    state.redis.publish_changed(tid, "company", "", false);
    // AnnexOne Desktop's labels follow the company's look of barcodes and QR codes: its computers read it again.
    if codes_sent { super::desktop::to_printer(state, tid, "", "layouts", json!({})).await; }
    ok_val(StatusCode::OK, "Print settings saved", company_doc_to_json(&after))
}

async fn update_company_print_routes(state: &AppState, actor: &AuthedActor, in_v: &Value) -> Response {
    let tid = &actor.tenant_id;
    let mut rt_doc = Document::new();
    for (jk, bk) in [("invoice", "inv"), ("payment", "pay"), ("statement", "stm"), ("label", "lbl")] {
        let dev_id = in_v.get(jk).and_then(|o| o.get("deviceId")).and_then(Value::as_str).unwrap_or("").trim();
        let printer = in_v.get(jk).and_then(|o| o.get("printer")).and_then(Value::as_str).unwrap_or("").trim();
        if !dev_id.is_empty() {
            let Some((dev, _)) = state.db.get_doc(&state.db.main_db, "printing_devices", dev_id).await.ok().flatten() else {
                return fail_resp(400, "That printing computer is no longer there; choose another");
            };
            if gstr(&dev, "tid") != *tid { return fail_resp(400, "That printing computer is no longer there; choose another"); }
            if !printer.is_empty() {
                let has_p = dev.get_array("printers").ok().is_some_and(|a| a.iter().filter_map(Bson::as_document).any(|p| gstr(p, "name") == printer));
                if !has_p { return fail_resp(400, &format!("{} has no printer named {printer}", gstr(&dev, "name"))); }
            }
        }
        let mut rd = Document::new();
        set_s(&mut rd, "dev", dev_id);
        set_s(&mut rd, "printer", printer);
        if !rd.is_empty() { rt_doc.insert(bk, rd); }
    }
    let res = state.db.update_doc_with(&state.db.main_db, "companies", tid, |old| {
        let mut d = old.clone();
        d.insert("p_rt", rt_doc.clone());
        Ok(Some((d, ())))
    }).await;
    let Some((_, after, _)) = (match res { Ok(v) => v, Err(e) => return AppErr::Internal(e).into_response("update_print_routes") }) else {
        return fail_resp(404, "Company not found");
    };
    state.auth.hot_companies.remove(tid);
    state.redis.publish_changed(tid, "company", "", false);
    ok_val(StatusCode::OK, "Printing saved", company_doc_to_json(&after))
}

async fn update_company_settings(state: &AppState, actor: &AuthedActor, in_v: &Value) -> Response {
    let tid = &actor.tenant_id;
    let before_co = match crate::auth::load_company_fresh(&state.db, &state.auth, tid).await {
        Ok(c) => c,
        Err(e) => return AppErr::Internal(e).into_response("update_settings_co"),
    };
    let mail_to: Vec<String> = in_v
        .get("mailTo")
        .and_then(Value::as_array)
        .map(|a| clean_list(a.iter().filter_map(Value::as_str).map(|s| s.to_ascii_lowercase()).collect()))
        .unwrap_or_default();
    if mail_to.len() > 5 || mail_to.iter().any(|e| !valid_email(e)) {
        return fail_resp(400, "Enter valid email addresses for low-stock emails");
    }
    // Each number within what the settings page offers, so no bill, alert or clean-up later works with a wrong one.
    for (k, most) in [
        ("rackClearMg", MAX_WEIGHT), ("rackClearAfter", 3650), ("rackLowMg", MAX_WEIGHT), ("productClearMg", MAX_WEIGHT), ("productClearAfter", 3650), ("workDays", 31),
        ("workMinutes", 1440), ("dueDays", 3650), ("dueMinPaise", MAX_MONEY), ("dueMinFineMg", MAX_WEIGHT),
    ] {
        if in_v.get(k).is_some_and(|v| !v.is_null() && !v.as_i64().is_some_and(|n| (0..=most).contains(&n))) {
            return fail_resp(400, "One of the numbers in the settings is outside its range");
        }
    }
    let word = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    if !["", "days", "months"].contains(&word(in_v, "rackClearUnit").as_str()) || !["", "sign"].contains(&word(in_v, "aesAccept").as_str()) {
        return fail_resp(400, "Choose the settings from their lists");
    }
    if let Some(gst) = in_v.get("gst").filter(|v| v.is_object()) {
        let bps = |v: Option<&Value>| v.is_none_or(|v| v.is_null() || v.as_i64().is_some_and(|n| (0..=10_000).contains(&n)));
        let slab = gst.get("priceSlab").filter(|v| v.is_object());
        let slab_ok = slab.is_none_or(|s| bps(s.get("lowBps")) && bps(s.get("highBps")) && s.get("limitPaise").and_then(Value::as_i64).is_none_or(|n| (0..=MAX_MONEY).contains(&n)));
        if !["", "composition", "none"].contains(&word(gst, "scheme").as_str()) || !bps(gst.get("taxBps")) || !slab_ok || !valid_hsn(&word(gst, "hsn")) {
            return fail_resp(400, "Check the GST settings: a tax of 0 to 100% and an HSN code of 4–8 digits");
        }
    }
    let mut st_doc = Document::new();
    let metal = in_v.get("metal").and_then(Value::as_str).unwrap_or("Gold");
    set_s(&mut st_doc, "c", metal_to_bson(metal));
    if in_v.get("oneMetal").and_then(Value::as_bool).unwrap_or(false) { st_doc.insert("one_c", true); }
    set_i(&mut st_doc, "w_dec", in_v.get("weightDecimals").and_then(Value::as_i64).unwrap_or(3).clamp(0, 3));
    if in_v.get("lowStockMail").and_then(Value::as_bool).unwrap_or(false) { st_doc.insert("low_ml", true); }
    if !mail_to.is_empty() { st_doc.insert("ml_to", mail_to); }
    if in_v.get("rackClear").and_then(Value::as_bool).unwrap_or(false) { st_doc.insert("rc_on", true); }
    set_i(&mut st_doc, "rc_wt", in_v.get("rackClearMg").and_then(Value::as_i64).unwrap_or(0));
    set_i(&mut st_doc, "rc_n", in_v.get("rackClearAfter").and_then(Value::as_i64).unwrap_or(0));
    set_s(&mut st_doc, "rc_u", in_v.get("rackClearUnit").and_then(Value::as_str).unwrap_or(""));
    // Product auto-remove (productclear.rs): its switch, the weight a line must be at or under, and how long it is unused.
    let pc_on = in_v.get("productClear").and_then(Value::as_bool).unwrap_or(false);
    let pc_wt = in_v.get("productClearMg").and_then(Value::as_i64).unwrap_or(0);
    let pc_n = in_v.get("productClearAfter").and_then(Value::as_i64).unwrap_or(0);
    let pc_u = in_v.get("productClearUnit").and_then(Value::as_str).unwrap_or("");
    if pc_on && (!(1..=MAX_WEIGHT).contains(&pc_wt) || !crate::general::productclear::valid_clear(pc_n, pc_u)) {
        return fail_resp(400, "Product auto-remove: enter a weight above zero and 1, 2, 6 or 12 months, or 1 to 3650 days");
    }
    if pc_on { st_doc.insert("pc_on", true); }
    set_i(&mut st_doc, "pc_wt", pc_wt);
    set_i(&mut st_doc, "pc_n", pc_n);
    set_s(&mut st_doc, "pc_u", pc_u);
    set_i(&mut st_doc, "rl_wt", in_v.get("rackLowMg").and_then(Value::as_i64).unwrap_or(0));
    // Nearest-touch range (bps) for temporary-rack refills; 0 means the 3% (300 bps) default.
    let rf_bps = in_v.get("rackRefillRangeBps").and_then(Value::as_i64).unwrap_or(0);
    if !(0..=5000).contains(&rf_bps) {
        return fail_resp(400, "Nearest purity range must be between 0% and 50%");
    }
    set_i(&mut st_doc, "rf_bps", rf_bps);
    if in_v.get("aesSendOff").and_then(Value::as_bool).unwrap_or(false) { st_doc.insert("aes_s_off", true); }
    if in_v.get("aesReceiveOff").and_then(Value::as_bool).unwrap_or(false) { st_doc.insert("aes_r_off", true); }
    set_i(&mut st_doc, "e_days", in_v.get("workDays").and_then(Value::as_i64).unwrap_or(0));
    set_i(&mut st_doc, "e_mins", in_v.get("workMinutes").and_then(Value::as_i64).unwrap_or(0));
    if in_v.get("dueAlert").and_then(Value::as_bool).unwrap_or(false) { st_doc.insert("due_on", true); }
    set_i(&mut st_doc, "due_d", in_v.get("dueDays").and_then(Value::as_i64).unwrap_or(0));
    set_i(&mut st_doc, "due_amt", in_v.get("dueMinPaise").and_then(Value::as_i64).unwrap_or(0));
    set_i(&mut st_doc, "due_fine", in_v.get("dueMinFineMg").and_then(Value::as_i64).unwrap_or(0));
    if in_v.get("dueMail").and_then(Value::as_bool).unwrap_or(false) { st_doc.insert("due_ml", true); }
    if in_v.get("retailNoTax").and_then(Value::as_bool).unwrap_or(false) { st_doc.insert("rt_ntx", true); }
    set_s(&mut st_doc, "aes_acc", in_v.get("aesAccept").and_then(Value::as_str).unwrap_or(""));
    let mut metals_bson = Vec::new();
    let mut metal_names = Vec::new();
    if let Some(arr) = in_v.get("metals").and_then(Value::as_array) {
        for m in arr {
            let nm = m.get("name").and_then(Value::as_str).unwrap_or("").trim();
            if nm.is_empty() { continue; }
            // The name is a field of every balance kept by metal, so it is letters, digits, spaces and dashes alone. One the
            // company has already stays as it is.
            if !valid_metal_name(nm) && !before_co.known_metal(nm) { return fail_resp(400, "A metal's name is 2 to 30 letters, digits, spaces or dashes, starting with a letter"); }
            if metal_names.len() >= 30 || ["type", "unit", "qty"].iter().any(|k| m.get(k).and_then(Value::as_str).is_some_and(|s| s.chars().count() > 20)) {
                return fail_resp(400, "Keep up to 30 metals, each with its unit from the list");
            }
            let mut md = doc! { "name": nm, "type": m.get("type").and_then(Value::as_str).unwrap_or("precious") };
            set_s(&mut md, "unit", m.get("unit").and_then(Value::as_str).unwrap_or("g"));
            set_i(&mut md, "w_dec", m.get("decimals").and_then(Value::as_i64).unwrap_or(3).clamp(0, 3));
            set_s(&mut md, "qty", m.get("qty").and_then(Value::as_str).unwrap_or(""));
            // The profit a gram (paise, 0 to ₹1,00,000) and profit wastage (0 to 100%) Statistics counts on a line whose
            // product is not among the products.
            set_i(&mut md, "pf_rate", m.get("profitRatePaise").and_then(Value::as_i64).unwrap_or(0).clamp(0, 10_000_000));
            set_i(&mut md, "pf_wst", m.get("profitWastageBps").and_then(Value::as_i64).unwrap_or(0).clamp(0, 10_000));
            metals_bson.push(Bson::Document(md));
            metal_names.push(nm.to_string());
        }
    }
    if !metals_bson.is_empty() { st_doc.insert("metals", metals_bson); }
    // Refuse to drop a metal that is still referenced by any record, balance, link, or web order.
    let kept: FxHashSet<String> = metal_names.iter().cloned().collect();
    // A company that never saved its metals has Gold and Silver.
    let had = if before_co.metals.is_empty() && kept.is_empty() { Vec::new() } else { metal_names_of(&before_co) };
    for name in had.iter().filter(|n| !kept.contains(*n)) {
        if metal_used(tid, name).await {
            return fail_resp(409, &format!("Cannot remove {name} because records or balances use it"));
        }
    }
    if let Some(gst) = in_v.get("gst").and_then(Value::as_object) {
        let mut gd = Document::new();
        set_s(&mut gd, "scheme", gst.get("scheme").and_then(Value::as_str).unwrap_or(""));
        set_i(&mut gd, "tax", gst.get("taxBps").and_then(Value::as_i64).unwrap_or(0));
        set_s(&mut gd, "hsn", gst.get("hsn").and_then(Value::as_str).unwrap_or(""));
        if gst.get("itc").and_then(Value::as_bool).unwrap_or(false) { gd.insert("itc", true); }
        if let Some(sl) = gst.get("priceSlab").and_then(Value::as_object) {
            gd.insert("slab", doc! {
                "lim": sl.get("limitPaise").and_then(Value::as_i64).unwrap_or(0),
                "low": sl.get("lowBps").and_then(Value::as_i64).unwrap_or(0),
                "high": sl.get("highBps").and_then(Value::as_i64).unwrap_or(0),
            });
        }
        st_doc.insert("gst", gd);
    }
    let res = state.db.update_doc_with(&state.db.main_db, "companies", tid, |old| {
        let mut d = old.clone();
        d.insert("set", st_doc.clone());
        Ok(Some((d, ())))
    }).await;
    let Some((_, after, _)) = (match res { Ok(v) => v, Err(e) => return AppErr::Internal(e).into_response("update_settings") }) else {
        return fail_resp(404, "Company not found");
    };
    state.auth.hot_companies.remove(tid);
    let after_co = crate::auth::load_company_fresh(&state.db, &state.auth, tid).await.unwrap_or(before_co.clone());
    let (mut reworked, mut left) = (0usize, String::new());
    for nm in metal_names {
        if before_co.known_metal(&nm) && before_co.fine_step(&nm) != after_co.fine_step(&nm) {
            match rework_fine_for_metal(state, actor, &after_co, &nm).await {
                Ok(n) => reworked += n,
                Err(e) => {
                    let why = if let AppErr::Biz(w) | AppErr::Conflict(w) = &e { format!(" ({w})") } else { String::new() };
                    tracing::warn!("rounding the fine of {nm} for {tid}: {e:?}");
                    left.push_str(&format!(". The fine of open {nm} entries could not be rounded{why}: round it again here"));
                }
            }
        }
    }
    // Product auto-remove applies at once when it is saved on, as rack auto-remove does, then every hour.
    let cleared = if pc_on { crate::general::productclear::clear_products(state, &after).await.unwrap_or(0) } else { 0 };
    state.redis.publish_changed(tid, "company", "", false);
    if reworked > 0 || cleared > 0 { state.redis.publish_changed(tid, "records", "", true); }
    let mut msg = if reworked > 0 {
        format!("Settings saved. Fine of open bills, payments and balances is now to the new decimals ({reworked} changed)")
    } else { "Settings saved".to_string() };
    msg.push_str(&left);
    if cleared > 0 { msg.push_str(&format!(". {cleared} small unused stock line{} came off products", if cleared == 1 { "" } else { "s" })); }
    ok_val(StatusCode::OK, &msg, company_doc_to_json(&after))
}

async fn save_work_templates(state: &AppState, actor: &AuthedActor, body: &Value) -> Response {
    let tid = &actor.tenant_id;
    let arr = body.get("templates").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
    if arr.len() > 50 { return fail_resp(400, "Up to 50 work templates"); }
    let mut docs = Vec::with_capacity(arr.len());
    let mut ids = Vec::with_capacity(arr.len());
    for v in arr {
        let name = title_words(v.get("name").and_then(Value::as_str).unwrap_or(""));
        if !(2..=60).contains(&name.chars().count()) { return fail_resp(400, "A template's name is 2–60 characters"); }
        let t_raw = v.get("type").and_then(Value::as_str).unwrap_or("");
        let days = v.get("days").and_then(Value::as_i64).unwrap_or(0);
        if !(0..=365).contains(&days) { return fail_resp(400, "A template's days are 1–365"); }
        let raw_id = v.get("id").and_then(Value::as_str).unwrap_or("");
        let id = if uuid::Uuid::parse_str(raw_id).is_ok() { raw_id.to_string() } else { new_uuid() };
        ids.push(id.clone());
        let mut d = doc! { "id": id, "name": name, "type": t_raw };
        set_i(&mut d, "days", days);
        docs.push(Bson::Document(d));
    }
    let res = state.db.update_doc_with(&state.db.main_db, "companies", tid, |old| {
        let mut d = old.clone();
        d.insert("w_tpl", docs.clone());
        if let Ok(pt) = d.get_array_mut("prc_t") {
            for el in pt.iter_mut() {
                if let Some(td) = el.as_document_mut() {
                    let tpl = gstr(td, "tpl");
                    if !tpl.is_empty() && !ids.contains(&tpl) { td.remove("tpl"); }
                }
            }
        }
        Ok(Some((d, ())))
    }).await;
    let Some((_, after, _)) = (match res { Ok(v) => v, Err(e) => return AppErr::Internal(e).into_response("save_work_templates") }) else {
        return fail_resp(404, "Company not found");
    };
    state.auth.hot_companies.remove(tid);
    state.redis.publish_changed(tid, "company", "", false);
    ok_val(StatusCode::OK, "Work templates saved", company_doc_to_json(&after))
}

async fn save_process_types(state: &AppState, actor: &AuthedActor, body: &Value) -> Response {
    let tid = &actor.tenant_id;
    let arr = body.get("processTypes").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
    if arr.len() > 100 { return fail_resp(400, "Up to 100 process types"); }
    let mut docs = Vec::with_capacity(arr.len());
    for v in arr {
        let name = title_words(v.get("name").and_then(Value::as_str).unwrap_or(""));
        if !(2..=60).contains(&name.chars().count()) { return fail_resp(400, "A process type's name is 2–60 characters"); }
        let raw_id = v.get("id").and_then(Value::as_str).unwrap_or("");
        let id = if uuid::Uuid::parse_str(raw_id).is_ok() { raw_id.to_string() } else { new_uuid() };
        let mut d = doc! { "id": id, "name": name };
        set_s(&mut d, "tpl", v.get("templateId").and_then(Value::as_str).unwrap_or(""));
        for (jk, bk) in [("ratePaise", "rate"), ("rateMilli", "rate_m"), ("employeeRatePaise", "e_rate"), ("employeeRateMilli", "e_rate_m"), ("pieceRatePaise", "p_rate"), ("pieceRateMilli", "p_rate_m"), ("employeePieceRatePaise", "e_p_rate"), ("employeePieceRateMilli", "e_p_rate_m")] {
            let n = v.get(jk).and_then(Value::as_i64).unwrap_or(0);
            if !(0..=MAX_MONEY * 10).contains(&n) { return fail_resp(400, "A process type's rate is outside the supported range"); }
            set_i(&mut d, bk, n);
        }
        docs.push(Bson::Document(d));
    }
    let res = state.db.update_doc_with(&state.db.main_db, "companies", tid, |old| {
        let mut d = old.clone();
        if docs.is_empty() { d.remove("prc_t"); } else { d.insert("prc_t", docs.clone()); }
        Ok(Some((d, ())))
    }).await;
    let Some((_, after, _)) = (match res { Ok(v) => v, Err(e) => return AppErr::Internal(e).into_response("save_process_types") }) else {
        return fail_resp(404, "Company not found");
    };
    state.auth.hot_companies.remove(tid);
    state.redis.publish_changed(tid, "company", "", false);
    ok_val(StatusCode::OK, "Process types saved", company_doc_to_json(&after))
}

const MAX_RANGE_GROUPS: usize = 300;
const MAX_GROUP_PRODUCTS: usize = 2000;

async fn save_range_group(state: &AppState, actor: &AuthedActor, body: &Value) -> Response {
    let tid = &actor.tenant_id;
    let drop_id = body.get("dropRangeGroup").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let rg_opt = body.get("rangeGroup").filter(|v| !v.is_null());
    let mut msg = "Group saved".to_string();
    let mut err_msg: Option<String> = None;

    let res = state.db.update_doc_with(&state.db.main_db, "companies", tid, |old| {
        let mut d = old.clone();
        let mut groups: Vec<Document> = d.get_array("r_grp").ok().map(|a| a.iter().filter_map(Bson::as_document).cloned().collect()).unwrap_or_default();
        if let Some(rg) = rg_opt {
            let name = title_words(rg.get("name").and_then(Value::as_str).unwrap_or(""));
            if !(2..=60).contains(&name.chars().count()) || name.contains('/') {
                err_msg = Some("A group's name is 2–60 characters, without /".into());
                return Ok(None);
            }
            let min_t = rg.get("minTouchBps").and_then(Value::as_i64).unwrap_or(0);
            let max_t = rg.get("maxTouchBps").and_then(Value::as_i64).unwrap_or(0);
            let min_wt = rg.get("minStockMg").and_then(Value::as_i64).unwrap_or(0);
            if !(0..=MAX_WEIGHT).contains(&min_wt) { err_msg = Some("Enter a valid minimum stock (0 is no alert)".into()); return Ok(None); }
            let raw_id = rg.get("id").and_then(Value::as_str).unwrap_or("").trim();
            // The groups are kept in the company's own document, read with every request: how many and how large is limited.
            if raw_id.is_empty() && groups.len() >= MAX_RANGE_GROUPS {
                err_msg = Some(format!("A company keeps up to {MAX_RANGE_GROUPS} range groups"));
                return Ok(None);
            }
            if !raw_id.is_empty() && !groups.iter().any(|x| gstr(x, "id") == raw_id) {
                err_msg = Some("This group was deleted meanwhile; reload the page".into());
                return Ok(None);
            }
            let id = if raw_id.is_empty() { new_uuid() } else { raw_id.to_string() };
            let parent = rg.get("parent").and_then(Value::as_str).unwrap_or("");
            if !parent.is_empty() && (parent == id || !groups.iter().any(|x| gstr(x, "id") == parent)) {
                err_msg = Some("The group it goes inside is not there; reload the page".into());
                return Ok(None);
            }
            let mut pids: Vec<String> = rg.get("productIds").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).filter(|s| uuid::Uuid::parse_str(s).is_ok()).map(String::from).collect()).unwrap_or_default();
            pids.sort(); pids.dedup();
            if pids.len() > MAX_GROUP_PRODUCTS {
                err_msg = Some(format!("A group takes up to {MAX_GROUP_PRODUCTS} products"));
                return Ok(None);
            }
            let mut gd = doc! { "id": &id, "name": &name, "c": metal_to_bson(rg.get("metal").and_then(Value::as_str).unwrap_or("Gold")) };
            set_s(&mut gd, "par", parent);
            if max_t > 0 { set_i(&mut gd, "min_t", min_t); set_i(&mut gd, "max_t", max_t); }
            set_i(&mut gd, "min_wt", min_wt);
            if !pids.is_empty() { gd.insert("pro_ids", &pids); }
            if let Some(pm) = rg.get("productMins").and_then(Value::as_object) {
                let mut pmd = Document::new();
                for (k, v) in pm {
                    if pids.contains(k) {
                        let mv = v.as_i64().unwrap_or(0);
                        if (0..=MAX_WEIGHT).contains(&mv) { pmd.insert(k.clone(), mv); }
                    }
                }
                if !pmd.is_empty() { gd.insert("p_min", pmd); }
            }
            if let Some(pos) = groups.iter().position(|x| gstr(x, "id") == id) { groups[pos] = gd; } else { groups.push(gd); }
            msg = format!("{name} saved");
        } else if !drop_id.is_empty() {
            let Some(pos) = groups.iter().position(|x| gstr(x, "id") == drop_id) else {
                err_msg = Some("This group was already deleted; reload the page".into());
                return Ok(None);
            };
            let parent = gstr(&groups[pos], "par");
            groups.remove(pos);
            for g in &mut groups {
                if gstr(g, "par") == drop_id { set_s(g, "par", &parent); }
            }
            msg = "Group deleted; its products and stock stay".into();
        } else {
            err_msg = Some("Say which range group to save or delete".into());
            return Ok(None);
        }
        if groups.is_empty() { d.remove("r_grp"); } else { d.insert("r_grp", groups.into_iter().map(Bson::Document).collect::<Vec<_>>()); }
        Ok(Some((d, ())))
    }).await;
    if let Some(m) = err_msg { return fail_resp(422, &m); }
    let Some((_, after, _)) = (match res { Ok(v) => v, Err(e) => return AppErr::Internal(e).into_response("save_range_group") }) else {
        return fail_resp(404, "Company not found");
    };
    state.auth.hot_companies.remove(tid);
    state.redis.publish_changed(tid, "company", "", false);
    ok_val(StatusCode::OK, &msg, company_doc_to_json(&after))
}

/// trending_categories_json reads the background-updated trending categories map from a company document
/// (`cat_trend`: metal -> category -> ratio).
pub fn trending_categories_json(d: &Document) -> Option<Value> {
    let ct = d.get_document("cat_trend").ok()?;
    let mut metals = Map::new();
    for (metal, mv) in ct {
        let Some(md) = mv.as_document() else { continue };
        let mut cats = Map::new();
        for (cat, cv) in md {
            let ratio = cv.as_f64().or_else(|| cv.as_i64().map(|n| n as f64)).or_else(|| cv.as_i32().map(f64::from)).unwrap_or(0.0);
            if ratio > 0.0 {
                cats.insert(cat.clone(), json!(ratio));
            }
        }
        if !cats.is_empty() {
            metals.insert(metal.clone(), Value::Object(cats));
        }
    }
    (!metals.is_empty()).then_some(Value::Object(metals))
}

/// GET /api/categories — returns the company's categories and the trending categories updated daily in the background.
pub async fn list_categories(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let (actor, _, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await { return r; }
    let tid = &actor.tenant_id;
    let co_doc = state.db.get_doc(&state.db.main_db, "companies", tid).await.ok().flatten().map(|(d, _)| d);
    let list: Vec<String> = if let Some(co) = co_doc.as_ref() {
        let saved: Vec<String> = co.get_array("cats").ok().map(|a| a.iter().filter_map(Bson::as_str).map(String::from).collect()).unwrap_or_default();
        if gbool(co, "cats_set") || !saved.is_empty() {
            saved
        } else {
            let mut out = Vec::new();
            // A set of the names had, as a company may have as many categories as products.
            let mut had = std::collections::HashSet::new();
            if let Ok(rows) = state.db.find_docs_by_tid(&state.db.main_db, "products", tid).await {
                for (p, _) in rows {
                    if !gbool(&p, "is_delete") {
                        let c = gstr(&p, "cat").split_whitespace().collect::<Vec<_>>().join(" ");
                        if !c.is_empty() && had.insert(c.to_ascii_lowercase()) {
                            out.push(c);
                        }
                    }
                }
            }
            out.sort_by_key(|a| a.to_ascii_lowercase());
            out
        }
    } else { Vec::new() };
    let trending = co_doc.as_ref().and_then(trending_categories_json).unwrap_or_else(|| json!({}));
    // What a category costs is for who sees what the products cost.
    let mut prices = Map::new();
    if can_read(&actor.role, "products") {
        for (k, v) in co_doc.as_ref().and_then(|d| d.get_document("cat_px").ok()).into_iter().flatten() {
            prices.insert(k.clone(), json!(v.as_i64().or_else(|| v.as_i32().map(i64::from)).unwrap_or(0)));
        }
    }
    (StatusCode::OK, Json(json!({ "message": format!("{} categories", list.len()), "data": list, "trending": trending, "prices": prices }))).into_response()
}

/// PUT /api/categories
pub async fn save_categories(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let (actor, _, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::PUT, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await { return r; }
    if let Err(r) = enforce_plan(&actor, "", &state.db, &state.redis, &state.auth).await { return r; }
    if let Err(r) = require_write(&actor, "products") { return r; }
    let mut list = Vec::new();
    if let Some(arr) = body.get("categories").and_then(Value::as_array) {
        for raw in arr.iter().filter_map(Value::as_str) {
            let nm = raw.split_whitespace().collect::<Vec<_>>().join(" ");
            if nm.is_empty() || list.iter().any(|x: &String| x.eq_ignore_ascii_case(&nm)) { continue; }
            if nm.chars().count() > MAX_CATEGORY_NAME { return fail_resp(400, "A category name is at most 80 characters"); }
            if list.len() == MAX_CATEGORIES { return fail_resp(400, "Keep up to 200 categories"); }
            list.push(nm);
        }
    }
    let mut colors_doc = Document::new();
    if let Some(cm) = body.get("colors").and_then(Value::as_object) {
        for (k, v) in cm {
            if let Some(canonical) = list.iter().find(|x| x.eq_ignore_ascii_case(k.trim())) {
                let clr = v.as_str().unwrap_or("").trim().to_ascii_lowercase();
                if clr.len() == 7 && clr.starts_with('#') && clr[1..].bytes().all(|b| b.is_ascii_hexdigit()) {
                    colors_doc.insert(canonical.clone(), clr);
                }
            }
        }
    }
    // prices: what a gram (or a piece) of each costs, in paise. A form that only adds a category sends none, and what is
    // kept stays, for the categories still on the list.
    let mut prices: Option<Document> = None;
    if let Some(px) = body.get("prices").and_then(Value::as_object) {
        let mut kept = Document::new();
        for (k, v) in px {
            let Some(name) = list.iter().find(|x| x.eq_ignore_ascii_case(k.trim())) else { continue };
            let paise = v.as_i64().unwrap_or(-1);
            if !(0..=MAX_CATEGORY_PRICE).contains(&paise) { return fail_resp(400, "Enter a category's price in rupees, up to ₹10,00,000"); }
            if paise > 0 { kept.insert(name.clone(), paise); }
        }
        prices = Some(kept);
    }
    let tid = &actor.tenant_id;
    let now = bson_now_ms();
    let _ = state.db.update_doc_with(&state.db.main_db, "companies", tid, |old| {
        let mut d = old.clone();
        let px = prices.clone().unwrap_or_else(|| old.get_document("cat_px").cloned().unwrap_or_default().into_iter().filter(|(k, _)| list.iter().any(|x| x.eq_ignore_ascii_case(k))).collect());
        if px.is_empty() { d.remove("cat_px"); } else { d.insert("cat_px", px); }
        d.insert("cats", list.clone());
        d.insert("cats_set", true);
        d.insert("cats_at", now);
        if colors_doc.is_empty() { d.remove("cat_clr"); } else { d.insert("cat_clr", colors_doc.clone()); }
        Ok(Some((d, ())))
    }).await;
    state.auth.hot_companies.remove(tid);
    // Statistics works its profit from the categories' prices too, so it starts afresh with them.
    if prices.is_some() { crate::general::board::forget(tid); }
    state.redis.publish_changed(tid, "company", "", false);
    ok_val(StatusCode::OK, "Categories saved", list)
}

// =========================================================================
// Account (/api/account*)
// =========================================================================

pub async fn update_account(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let (actor, _, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::PATCH, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await { return r; }
    let uname = body.get("username").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
    if !valid_username(&uname) { return fail_resp(400, "Username must be 3–30 lowercase letters, digits, ., _ or -, and not a phone number or a GSTIN"); }
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_db, "users", &actor.user_id).await.ok().flatten() else {
        return fail_resp(404, "Account not found");
    };
    if !gstr(&user_doc, "uname").is_empty() { return fail_resp(409, "A username cannot change once it is set"); }
    match taken_check(&state, &uname, "", "").await {
        Ok(m) if !m.is_empty() => return fail_resp(409, &m),
        Err(e) => return e.into_response("update_account"),
        _ => {}
    }
    let res = state.db.update_doc_with(&state.db.main_db, "users", &actor.user_id, |old| {
        let mut n = old.clone(); n.insert("uname", &uname); Ok(Some((n, ())))
    }).await;
    let Some((_, after, _)) = (match res { Ok(v) => v, Err(e) => return AppErr::from(e).into_response("update_account") }) else {
        return fail_resp(404, "Account not found");
    };
    if actor.role == "owner" {
        let _ = state.db.update_doc_with(&state.db.main_db, "companies", &gstr(&after, "tid"), |old| {
            let mut n = old.clone(); n.insert("uname", &uname); Ok(Some((n, ())))
        }).await;
    }
    forget_user_cache(&state.auth, &state.redis, &state.db, &actor.user_id);
    ok_val(StatusCode::OK, "Username saved", user_doc_to_json(&after))
}

/// told writes a change of somebody's own sign-in, or of who opens a company, to that company's activity log: what was done,
/// never the password, the M-Pin or a hash.
fn told(state: &AppState, actor: &AuthedActor, tid: &str, action: &str, detail: &str) {
    let mut by = actor.clone();
    by.tenant_id = tid.to_string();
    spawn_audit(&state.db, &by, action, "users", &actor.user_id, detail, "POST", "/api/account", None::<&Value>, None::<&Value>);
}

pub async fn account_password(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let (actor, sess, sess_key) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "password", 10, 60, &state.redis).await { return r; }
    let current = body.get("current").and_then(Value::as_str).unwrap_or("");
    let new_pw = body.get("password").and_then(Value::as_str).unwrap_or("");
    let code = body.get("code").and_then(Value::as_str).unwrap_or("");
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_db, "users", &actor.user_id).await.ok().flatten() else {
        return fail_resp(404, "Account not found");
    };
    let main_dev = gstr(&user_doc, "main_dev");
    if !main_dev.is_empty() && sess.device != main_dev {
        return fail_resp(403, "Only your main device can change your password. Reset it by email if you lost that device.");
    }
    if !valid_password(new_pw) || new_pw == current {
        return fail_resp(400, "Choose a new password of 8 to 72 characters");
    }
    if !password_is(&state, &user_doc, current).await {
        return fail_resp(422, "Your current password is not right");
    }
    if password_taken(&state, &user_doc, &gstr(&user_doc, "tid"), new_pw).await {
        return fail_resp(409, "One of your companies already has this password. Each needs its own.");
    }
    if code.trim().is_empty() {
        return match send_otp_code(&state, "password", &actor.email).await {
            Ok(m) => ok_val(StatusCode::OK, &m, Value::Null),
            Err(r) => r,
        };
    }
    if let Err(r) = check_otp_code(&state, "password", &actor.email, code).await { return r; }
    let Ok(hash) = bcrypt_hash(new_pw).await else { return fail_resp(500, "Unable to secure password") };
    let saved = state.db.update_doc_with(&state.db.main_db, "users", &actor.user_id, |old| {
        let mut n = old.clone(); n.insert("pwd_h", &hash); Ok(Some((n, ())))
    }).await;
    if !matches!(saved, Ok(Some(_))) { return fail_resp(503, "Your password could not be saved, so it is still the old one. Try again in a minute."); }
    told(&state, &actor, &actor.tenant_id, "changed account password", &format!("{} changed their own password", actor.name));
    forget_user_cache(&state.auth, &state.redis, &state.db, &actor.user_id);
    let out = end_sessions(&actor.user_id, &sess_key, &sess.device).await;
    // Computers in AnnexOne Desktop too: whoever knew the old password may have signed one in.
    end_printers_for_user(&state, &actor.user_id).await;
    state.redis.publish_changed(&actor.tenant_id, "devices", "", false);
    if !out { return ok_val(StatusCode::OK, &format!("Password changed, {NOT_ALL_OUT}"), Value::Null); }
    ok_val(StatusCode::OK, "Password changed. Your other devices are signed out.", Value::Null)
}

pub async fn account_delete(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let (actor, _, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "password", 10, 60, &state.redis).await { return r; }
    if actor.root { return fail_resp(409, "The root account of AnnexOne cannot be deleted"); }
    let pw = body.get("password").and_then(Value::as_str).unwrap_or("");
    let code = body.get("code").and_then(Value::as_str).unwrap_or("");
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_db, "users", &actor.user_id).await.ok().flatten() else {
        return fail_resp(404, "Account not found");
    };
    if !password_is(&state, &user_doc, pw).await { return fail_resp(422, "Your password is not right"); }
    if code.trim().is_empty() {
        return match send_otp_code(&state, "delete", &actor.email).await {
            Ok(m) => ok_val(StatusCode::OK, &m, Value::Null),
            Err(r) => r,
        };
    }
    if let Err(r) = check_otp_code(&state, "delete", &actor.email, code).await { return r; }
    let del_at = Utc::now() + chrono::Duration::seconds(DELETE_LOCK_IN_SECS);
    let del_bson = BsonDateTime::from_millis(del_at.timestamp_millis());
    let locked = state.db.update_doc_with(&state.db.main_db, "users", &actor.user_id, |old| {
        let mut n = old.clone(); n.insert("del_at", del_bson); Ok(Some((n, ())))
    }).await;
    if !matches!(locked, Ok(Some(_))) { return fail_resp(503, "Your account could not be locked, so nothing changed. Try again in a minute."); }
    let fids = firm_ids(&user_doc);
    if actor.role == "owner" {
        for fid in &fids {
            let _ = state.db.update_doc_with(&state.db.main_db, "companies", fid, |old| {
                let mut n = old.clone(); n.insert("del_at", del_bson); Ok(Some((n, ())))
            }).await;
            state.auth.hot_companies.remove(fid);
            // Its team is locked out with it.
            end_in_firm(&state, fid, &people_in(&state, fid, &actor.user_id).await, "", |_| false).await;
        }
    }
    told(&state, &actor, &actor.tenant_id, "asked to delete account", &format!("{} asked to delete their account", actor.name));
    forget_user_cache(&state.auth, &state.redis, &state.db, &actor.user_id);
    end_sessions(&actor.user_id, "", "").await;
    let when = day_label(del_at);
    ok_val(StatusCode::OK, &format!("Your account is locked and will be deleted on {when}. To keep it, sign in before then and tick Keep my account."), json!({ "deleteAt": del_at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true) }))
}

// =========================================================================
// Firms + Privacy
// =========================================================================

pub async fn list_firms(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let (actor, sess, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await { return r; }
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_db, "users", &actor.user_id).await.ok().flatten() else {
        return fail_resp(404, "Account not found");
    };
    let firms = firm_list_json(&state, &user_doc, &sess).await;
    ok_val(StatusCode::OK, &format!("{} firms", firms.len()), firms)
}

pub async fn switch_firm(State(state): State<Arc<AppState>>, headers: HeaderMap, AxPath(id): AxPath<String>, Json(body): Json<Value>) -> Response {
    let (actor, mut sess, sess_key) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "firm-switch", 30, 60, &state.redis).await { return r; }
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_db, "users", &actor.user_id).await.ok().flatten() else {
        return fail_resp(404, "Account not found");
    };
    let fids = firm_ids(&user_doc);
    if actor.role != "owner" || !fids.contains(&id) { return fail_resp(404, "This company is not on your account"); }
    if id == sess.tenant_id { return fail_resp(409, "You are already working in this company"); }
    let Some((co_doc, _)) = state.db.get_doc(&state.db.main_db, "companies", &id).await.ok().flatten() else {
        return fail_resp(404, "Company not found");
    };
    let co_name = gstr(&co_doc, "name");
    if gbool(&co_doc, "priv") {
        return fail_resp(423, &format!("{co_name} is private: sign out, then sign in with its own password"));
    }
    let main_tid = gstr(&user_doc, "tid");
    let has_pin = device_pins_map(&state, &actor.user_id, &sess.device).await.contains_key(&id);
    let pin = body.get("mpin").and_then(Value::as_str).unwrap_or("");
    let pw = body.get("password").and_then(Value::as_str).unwrap_or("");
    let nonce = body.get("nonce").and_then(Value::as_str).unwrap_or("");
    let sig = body.get("sig").and_then(Value::as_str).unwrap_or("");
    let mut proved = id == main_tid;
    if !pin.is_empty() {
        if sess.device.is_empty() || device_of(&headers) != sess.device {
            return fail_resp(409, "Sign out and in again on this device first");
        }
        let dev = sess.device.clone();
        if let Err(r) = pin_check(&state, &actor, &dev, &id, "switch", pin, nonce, sig, 422).await {
            return r;
        }
    } else if !pw.is_empty() && (id == main_tid || !has_pin) {
        let fk = fail_key(&client_ip(&headers), &format!("firm:{}", actor.user_id));
        let cur_fails = state.redis.get_bytes(&fk).await.ok().flatten().and_then(|b| String::from_utf8_lossy(&b).trim().parse::<i64>().ok()).unwrap_or(0);
        if cur_fails >= 5 { return fail_resp(429, "Too many wrong passwords. Try again in 15 minutes."); }
        let fpw = gstr(&co_doc, "fpw_h");
        let (valid, msg) = if id == main_tid {
            (password_is(&state, &user_doc, pw).await, "That is not your account's password".to_string())
        } else if !fpw.is_empty() {
            (bcrypt_ok(pw, &fpw).await, format!("That is not the password of {co_name}"))
        } else {
            let ok = password_is(&state, &user_doc, pw).await;
            proved = ok;
            (ok, format!("That is not the password of {co_name}"))
        };
        if !valid {
            let _ = state.redis.incr_rate_limit(&fk, 15 * 60).await;
            return fail_resp(422, &msg);
        }
        state.redis.del(&fk).await;
    } else if id == main_tid {
        return fail_resp(423, &format!("{co_name} opens with its M-Pin on this device or your account's password."));
    } else if !has_pin {
        return fail_resp(423, &format!("{co_name} is not on this device yet: it opens with your account's password."));
    } else {
        return fail_resp(423, &format!("Enter the M-Pin of {co_name} to switch to it."));
    }
    let from = sess.clone();
    sess.tenant_id = id.clone();
    if proved { sess.home = true; }
    if !save_session_keep_ttl(&state, &sess_key, &sess).await {
        return fail_resp(503, "Could not switch company; try again");
    }
    // Made private while this switch was under way: the sessions in it are being ended, and this one goes back.
    let holds = match crate::general::live::app() {
        Some(a) => crate::general::auth::secrets_hold(&a, &actor.user_id, &gstr(&user_doc, "pwd_h"), &id, &gstr(&co_doc, "fpw_h"), false).await,
        None => false,
    };
    if !holds {
        if !save_session_keep_ttl(&state, &sess_key, &from).await { state.redis.del(&sess_key).await; forget_session(&state, &sess_key); }
        return fail_resp(409, &format!("{co_name} changed a moment ago; try again"));
    }
    let _ = state.db.update_doc_with(&state.db.main_db, "users", &actor.user_id, |old| {
        let mut n = old.clone(); n.insert("last_tid", &id); Ok(Some((n, ())))
    }).await;
    forget_user_cache(&state.auth, &state.redis, &state.db, &actor.user_id);
    let firms = firm_list_json(&state, &user_doc, &sess).await;
    let access = access_for(&state.db, &state.redis, &state.auth, &id).await.ok();
    (
        StatusCode::OK,
        Json(json!({
            "message": format!("Working in {co_name}"),
            "user": user_doc_to_json(&user_doc),
            "company": company_doc_to_json(&co_doc),
            "csrfToken": sess.csrf,
            "root": gbool(&user_doc, "root"),
            "firms": firms,
            "access": access,
        })),
    ).into_response()
}

pub async fn firm_privacy_get(State(state): State<Arc<AppState>>, headers: HeaderMap, AxPath(id): AxPath<String>) -> Response {
    let (actor, sess, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await { return r; }
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_db, "users", &actor.user_id).await.ok().flatten() else {
        return fail_resp(404, "Account not found");
    };
    let main_tid = gstr(&user_doc, "tid");
    let full = sess.home || sess.tenant_id == main_tid;
    if actor.role != "owner" || !firm_ids(&user_doc).contains(&id) || (id != sess.tenant_id && !full) {
        return fail_resp(403, "Only the owner of the account can see this");
    }
    let Some((co, _)) = state.db.get_doc(&state.db.main_db, "companies", &id).await.ok().flatten() else {
        return fail_resp(404, "Company not found");
    };
    ok_val(StatusCode::OK, &format!("Privacy of {}", gstr(&co, "name")), privacy_of_json(&co, id == main_tid, &sess.device))
}

pub async fn firm_password(State(state): State<Arc<AppState>>, headers: HeaderMap, AxPath(id): AxPath<String>, Json(body): Json<Value>) -> Response {
    let (actor, sess, sess_key) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "password", 10, 60, &state.redis).await { return r; }
    if let Err(r) = enforce_plan(&actor, "", &state.db, &state.redis, &state.auth).await { return r; }
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_db, "users", &actor.user_id).await.ok().flatten() else {
        return fail_resp(404, "Account not found");
    };
    let main_tid = gstr(&user_doc, "tid");
    if id == main_tid { return fail_resp(409, "The company you registered opens with your account's password: change it under Settings → Your account"); }
    let full = sess.home || sess.tenant_id == main_tid;
    if actor.role != "owner" || !firm_ids(&user_doc).contains(&id) || (id != sess.tenant_id && !full) {
        return fail_resp(403, "Switch to that company, or to the company you registered, to change this");
    }
    let account = body.get("account").and_then(Value::as_str).unwrap_or("");
    let new_pw = body.get("password").and_then(Value::as_str).unwrap_or("");
    if !password_is(&state, &user_doc, account).await { return fail_resp(422, "Your password is not right"); }
    if !valid_password(new_pw) { return fail_resp(400, "A password is 8 to 72 characters"); }
    let Some((co, _)) = state.db.get_doc(&state.db.main_db, "companies", &id).await.ok().flatten() else {
        return fail_resp(404, "Company not found");
    };
    let old_h = gstr(&co, "fpw_h");
    // A private company opens with nothing but its own password, so the account's alone does not replace it from outside: that
    // takes a code sent to the owner's email as well.
    if gbool(&co, "priv") && sess.tenant_id != id {
        let purpose = format!("firm-password:{id}");
        let code = body.get("code").and_then(Value::as_str).unwrap_or("");
        if code.trim().is_empty() {
            return match send_otp_code(&state, &purpose, &actor.email).await {
                Ok(m) => ok_val(StatusCode::OK, &m, json!({ "codeNeeded": true })),
                Err(r) => r,
            };
        }
        if let Err(r) = check_otp_code(&state, &purpose, &actor.email, code).await { return r; }
    }
    if bcrypt_ok(new_pw, &old_h).await {
        return fail_resp(409, &format!("Choose a new password different from the current password of {}", gstr(&co, "name")));
    }
    if password_taken(&state, &user_doc, &id, new_pw).await {
        return fail_resp(409, "Your account or another of its companies has this password. Each company needs its own.");
    }
    let Ok(hash) = bcrypt_hash(new_pw).await else { return fail_resp(500, "Could not set the password") };
    let saved = state.db.update_doc_with(&state.db.main_db, "companies", &id, |old| {
        let mut n = old.clone(); n.insert("fpw_h", &hash); Ok(Some((n, ())))
    }).await;
    if !matches!(saved, Ok(Some(_))) { return fail_resp(503, "The password could not be saved, so it is still the old one. Try again in a minute."); }
    // Whoever opened it with the old password goes: the account's sessions in it, its computers and its M-Pins there.
    end_in_firm(&state, &id, std::slice::from_ref(&actor.user_id), &sess_key, |_| false).await;
    drop_pins_in_firm(&state, &id).await;
    told(&state, &actor, &id, "changed company password", &format!("{} changed the password this company opens with", actor.name));
    forget_user_cache(&state.auth, &state.redis, &state.db, &actor.user_id);
    let firms = firm_list_json(&state, &user_doc, &sess).await;
    ok_val(StatusCode::OK, &format!("{} opens with its own password now", gstr(&co, "name")), json!({ "firms": firms }))
}

pub async fn firm_privacy_post(State(state): State<Arc<AppState>>, headers: HeaderMap, AxPath(id): AxPath<String>, Json(body): Json<Value>) -> Response {
    let (actor, sess, sess_key) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "password", 10, 60, &state.redis).await { return r; }
    if let Err(r) = enforce_plan(&actor, "", &state.db, &state.redis, &state.auth).await { return r; }
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_db, "users", &actor.user_id).await.ok().flatten() else {
        return fail_resp(404, "Account not found");
    };
    let main_tid = gstr(&user_doc, "tid");
    let full = sess.home || sess.tenant_id == main_tid;
    if actor.role != "owner" || !firm_ids(&user_doc).contains(&id) || (id != sess.tenant_id && !full) {
        return fail_resp(403, "Switch to that company, or to the company you registered, to change this");
    }
    let account = body.get("account").and_then(Value::as_str).unwrap_or("");
    if !password_is(&state, &user_doc, account).await { return fail_resp(422, "Your password is not right"); }
    // It signs other devices out and says which may come back, so it is the main device's, as signing out and the password are.
    let main_dev = gstr(&user_doc, "main_dev");
    if !main_dev.is_empty() && sess.device != main_dev {
        return fail_resp(403, "Only your main device can change who may open a company");
    }
    let priv_on = body.get("private").and_then(Value::as_bool).unwrap_or(false);
    let mode_in = body.get("mode").and_then(Value::as_str).unwrap_or("");
    if !matches!(mode_in, "" | "any" | "selected" | "this") {
        return fail_resp(400, "Choose any device, selected devices or only this device");
    }
    let Some((co, _)) = state.db.get_doc(&state.db.main_db, "companies", &id).await.ok().flatten() else {
        return fail_resp(404, "Company not found");
    };
    let main = id == main_tid;
    if priv_on && !main && gstr(&co, "fpw_h").is_empty() {
        return fail_resp(409, &format!("Give {} a password of its own first: a private company opens with nothing else", gstr(&co, "name")));
    }
    if gbool(&co, "priv") && sess.tenant_id != id {
        return fail_resp(403, &format!("{} is private: sign in to it to change its privacy", gstr(&co, "name")));
    }
    let (mode, allowed): (&str, Vec<String>) = if !priv_on || mode_in.is_empty() || mode_in == "any" {
        ("", Vec::new())
    } else if mode_in == "this" {
        if sess.device.is_empty() || device_of(&headers) != sess.device {
            return fail_resp(409, "Sign out and in again on this device first");
        }
        ("this", vec![sess.device.clone()])
    } else {
        let pds: Vec<Document> = co.get_array("priv_dev").ok().map(|a| a.iter().filter_map(Bson::as_document).cloned().collect()).unwrap_or_default();
        let mut out = Vec::new();
        if let Some(sel) = body.get("selected").and_then(Value::as_array) {
            for r in sel.iter().filter_map(Value::as_str) {
                let Some(pd) = pds.iter().find(|x| dev_ref(&gstr(x, "id")) == r) else {
                    return fail_resp(404, &format!("A device you picked has not signed in to {} lately", gstr(&co, "name")));
                };
                let did = gstr(pd, "id");
                if !out.contains(&did) { out.push(did); }
            }
        }
        if out.is_empty() { return fail_resp(400, "Select at least one device"); }
        ("selected", out)
    };
    let res = state.db.update_doc_with(&state.db.main_db, "companies", &id, |old| {
        let mut n = old.clone();
        n.insert("priv", priv_on);
        n.remove("only_dev");
        if mode.is_empty() { n.remove("dev_mode"); n.remove("allow_dev"); } else {
            n.insert("dev_mode", mode);
            n.insert("allow_dev", &allowed);
            if mode == "selected" {
                if let Ok(bd) = n.get_array("block_dev") {
                    let nb: Vec<Bson> = bd.iter().filter(|x| x.as_str().is_none_or(|s| !allowed.iter().any(|a| a == s))).cloned().collect();
                    n.insert("block_dev", nb);
                }
            }
        }
        Ok(Some((n, ())))
    }).await;
    let Some((_, after, _)) = (match res { Ok(v) => v, Err(e) => return AppErr::Internal(e).into_response("firm_privacy") }) else {
        return fail_resp(404, "Company not found");
    };
    if priv_on {
        drop_pins_in_firm(&state, &id).await;
        let keep = if sess.tenant_id == id && (mode.is_empty() || allowed.contains(&sess.device)) { sess_key.as_str() } else { "" };
        // Everyone in it signs in again, unless it was private already and still opens on their device.
        let was = gbool(&co, "priv");
        end_in_firm(&state, &id, &people_in(&state, &id, &actor.user_id).await, keep, |dev| was && (mode.is_empty() || allowed.iter().any(|a| a == dev))).await;
        if sess.tenant_id == id && keep.is_empty() { state.redis.del(&sess_key).await; }
    }
    state.auth.hot_companies.remove(&id);
    told(&state, &actor, &id, "changed who may open the company", &format!("{} made it {}", actor.name, if gbool(&after, "priv") { "private, or changed which devices open it" } else { "open to its other devices again" }));
    forget_user_cache(&state.auth, &state.redis, &state.db, &actor.user_id);
    state.redis.publish_changed(&id, "devices", "", false);
    let firms = firm_list_json(&state, &user_doc, &sess).await;
    let words = if priv_on { format!("{} is private: it opens only with its password", gstr(&after, "name")) } else { format!("{} is open to the company switch and M-Pins", gstr(&after, "name")) };
    ok_val(StatusCode::OK, &words, json!({ "privacy": privacy_of_json(&after, main, &sess.device), "firms": firms }))
}

pub async fn firm_unblock_device(State(state): State<Arc<AppState>>, headers: HeaderMap, AxPath(id): AxPath<String>, Json(body): Json<Value>) -> Response {
    let (actor, sess, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "password", 10, 60, &state.redis).await { return r; }
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_db, "users", &actor.user_id).await.ok().flatten() else {
        return fail_resp(404, "Account not found");
    };
    let main_tid = gstr(&user_doc, "tid");
    if actor.role != "owner" || !firm_ids(&user_doc).contains(&id) { return fail_resp(403, "Only the owner can unblock devices"); }
    let account = body.get("account").and_then(Value::as_str).unwrap_or("");
    let r_ref = body.get("ref").and_then(Value::as_str).unwrap_or("").trim();
    if r_ref.is_empty() { return fail_resp(400, "Send your account password and device reference"); }
    if !password_is(&state, &user_doc, account).await { return fail_resp(422, "Your password is not right"); }
    let res = state.db.update_doc_with(&state.db.main_db, "companies", &id, |old| {
        let mut n = old.clone();
        let nb: Vec<Bson> = n.get_array("block_dev").ok().map(|a| a.iter().filter(|x| x.as_str().is_none_or(|s| dev_ref(s) != r_ref)).cloned().collect()).unwrap_or_default();
        n.insert("block_dev", nb);
        Ok(Some((n, ())))
    }).await;
    let Some((_, after, _)) = (match res { Ok(v) => v, Err(e) => return AppErr::Internal(e).into_response("firm_unblock") }) else {
        return fail_resp(404, "Company not found");
    };
    state.auth.hot_companies.remove(&id);
    state.redis.publish_changed(&id, "devices", "", false);
    told(&state, &actor, &id, "unblocked device", "A blocked device may ask to open this company again");
    ok_val(StatusCode::OK, "Device unblocked", json!({ "privacy": privacy_of_json(&after, id == main_tid, &sess.device) }))
}

/// whole_account says this session was opened with the account's own password, or works in the company it registered:
/// one opened with a single firm's password answers for that firm alone.
async fn whole_account(state: &AppState, actor: &AuthedActor, sess: &Session) -> bool {
    sess.home || state.db.get_doc(&state.db.main_db, "users", &actor.user_id).await.ok().flatten().is_some_and(|(u, _)| gstr(&u, "tid") == sess.tenant_id)
}

pub async fn list_privacy_requests(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let (actor, sess, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if actor.role != "owner" { return ok_val(StatusCode::OK, "No pending requests", Vec::<Value>::new()); }
    let whole = whole_account(&state, &actor, &sess).await;
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_db, "users", &actor.user_id).await.ok().flatten() else {
        return fail_resp(404, "Account not found");
    };
    let mut out = Vec::new();
    for cid in firm_ids(&user_doc).into_iter().filter(|cid| whole || *cid == sess.tenant_id) {
        let set_k = format!("priv:reqs:{cid}");
        for id in state.redis.smembers_str(&set_k).await {
            let rk = format!("priv:req:{id}");
            let Some(raw) = state.redis.get_bytes(&rk).await.ok().flatten() else {
                state.redis.srem_str(&set_k, &id).await;
                continue;
            };
            if let Ok(mut v) = serde_json::from_slice::<Value>(&raw) {
                if v.get("status").and_then(Value::as_str) == Some("pending") {
                    if let Some(o) = v.as_object_mut() { o.remove("secret"); o.remove("deviceId"); o.remove("proof"); }
                    out.push(v);
                }
            }
        }
    }
    ok_val(StatusCode::OK, &format!("{} login requests", out.len()), out)
}

pub async fn decide_privacy_request(State(state): State<Arc<AppState>>, headers: HeaderMap, AxPath(id): AxPath<String>, Json(body): Json<Value>) -> Response {
    let (actor, sess, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "privacy-decide", 30, 60, &state.redis).await { return r; }
    if actor.role != "owner" { return fail_resp(403, "Only the company owner can accept or block devices"); }
    let dec = body.get("decision").and_then(Value::as_str).unwrap_or("");
    if dec != "accept" && dec != "block" { return fail_resp(400, "Choose accept or block"); }
    let rk = format!("priv:req:{id}");
    let Some(raw) = state.redis.get_bytes(&rk).await.ok().flatten() else {
        return fail_resp(404, "This login request expired");
    };
    let Ok(mut req) = serde_json::from_slice::<Value>(&raw) else { return fail_resp(404, "Invalid login request") };
    let cid = req.get("companyId").and_then(Value::as_str).unwrap_or("").to_string();
    let dev_id = req.get("deviceId").and_then(Value::as_str).unwrap_or("").to_string();
    let dev_nm = req.get("deviceName").and_then(Value::as_str).unwrap_or("").to_string();
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_db, "users", &actor.user_id).await.ok().flatten() else {
        return fail_resp(404, "Account not found");
    };
    if !firm_ids(&user_doc).contains(&cid) || (cid != sess.tenant_id && !whole_account(&state, &actor, &sess).await) { return fail_resp(403, "Not allowed for this company"); }
    if req.get("status").and_then(Value::as_str) != Some("pending") { return ok_val(StatusCode::OK, "Already handled", Value::Null); }
    // A device is let in from one that opens the company already, or from the account's main one: a sign-in with the account's
    // password on any other could let itself in, or its neighbour. Anyone the company is of may keep a device out.
    if dec == "accept" {
        let co = state.db.get_doc(&state.db.main_db, "companies", &cid).await.ok().flatten().map(|(d, _)| d).unwrap_or_default();
        let opens = cid == sess.tenant_id || co.get_array("allow_dev").is_ok_and(|a| a.iter().any(|x| x.as_str() == Some(sess.device.as_str())));
        let main = gstr(&user_doc, "main_dev") == sess.device;
        if sess.device.is_empty() || sess.device == dev_id || !(opens || main) {
            return fail_resp(403, "Accept it on a device that already opens this company, or on your main device");
        }
    }
    let now = bson_now_ms();
    let decided = state.db.update_doc_with(&state.db.main_db, "companies", &cid, |old| {
        // The company changed to one device only, or is private no longer, since this device asked: that took the account's
        // password, and an answer to an old question does not undo it.
        if dec == "accept" && (!gbool(old, "priv") || gstr(old, "dev_mode") == "this") { return Ok(None); }
        let mut n = old.clone();
        let mut pds: Vec<Document> = n.get_array("priv_dev").ok().map(|a| a.iter().filter_map(Bson::as_document).filter(|d| gstr(d, "id") != dev_id).cloned().collect()).unwrap_or_default();
        pds.insert(0, doc! { "id": &dev_id, "name": &dev_nm, "at": now });
        pds.truncate(MAX_PRIV_DEVICES);
        n.insert("priv_dev", pds.into_iter().map(Bson::Document).collect::<Vec<_>>());
        let mut allow: Vec<String> = n.get_array("allow_dev").ok().map(|a| a.iter().filter_map(Bson::as_str).filter(|s| *s != dev_id).map(String::from).collect()).unwrap_or_default();
        let mut block: Vec<String> = n.get_array("block_dev").ok().map(|a| a.iter().filter_map(Bson::as_str).filter(|s| *s != dev_id).map(String::from).collect()).unwrap_or_default();
        if dec == "accept" { allow.push(dev_id.clone()); } else { block.push(dev_id.clone()); }
        n.insert("allow_dev", allow);
        n.insert("block_dev", block);
        Ok(Some((n, ())))
    }).await;
    if !matches!(decided, Ok(Some(_))) { return fail_resp(409, "Who may open this company changed since the device asked; reload the page"); }
    req.as_object_mut().unwrap().insert("status".into(), json!(if dec == "accept" { "accepted" } else { "blocked" }));
    if let Ok(b) = serde_json::to_vec(&req) { let _ = state.redis.set_bytes_ex(&rk, &b, 300).await; }
    state.redis.srem_str(&format!("priv:reqs:{cid}"), &id).await;
    state.auth.hot_companies.remove(&cid);
    state.redis.publish_changed(&cid, "devices", "", false);
    state.redis.publish_changed(&cid, "priv-requests", "", false);
    told(&state, &actor, &cid, "decided on a device", &format!("{} {}ed {dev_nm}", actor.name, dec));
    ok_val(StatusCode::OK, &format!("{dev_nm} {}ed", dec), Value::Null)
}

pub async fn create_firm(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let (actor, sess, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "firms", 20, 3600, &state.redis).await { return r; }
    if let Err(r) = enforce_plan(&actor, "firms", &state.db, &state.redis, &state.auth).await { return r; }
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_db, "users", &actor.user_id).await.ok().flatten() else {
        return fail_resp(404, "Account not found");
    };
    let main_tid = gstr(&user_doc, "tid");
    if actor.role != "owner" { return fail_resp(403, "Only the owner of the account can register another company"); }
    if !(sess.home || sess.tenant_id == main_tid) {
        return fail_resp(403, "Switch to the company you registered (its M-Pin or your account's password) to register another company");
    }
    let fids = firm_ids(&user_doc);
    if fids.len() >= MAX_FIRMS { return fail_resp(409, &format!("An account can run up to {MAX_FIRMS} companies")); }
    if let Err(r) = room_for_firm(&state, &actor.tenant_id, fids.len()).await { return r; }
    let name = title_words(body.get("name").and_then(Value::as_str).unwrap_or(""));
    let uname = body.get("username").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
    let email = body.get("email").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
    let gstin = body.get("gstin").and_then(Value::as_str).unwrap_or("").trim().to_ascii_uppercase();
    let pw = body.get("password").and_then(Value::as_str).unwrap_or("");
    let code = body.get("code").and_then(Value::as_str).unwrap_or("");
    if name.chars().count() < 2 || !valid_username(&uname) || !valid_password(pw) {
        return fail_resp(400, "Enter a company name, valid username, and password of 8 to 72 characters");
    }
    if !email.is_empty() {
        if !valid_email(&email) { return fail_resp(400, "Enter a valid business email address"); }
        if let Err(r) = email_free(&state, &email, &user_doc).await { return r; }
    }
    let given = |k: &str| body.get(k).and_then(Value::as_str).unwrap_or("").trim();
    if name.chars().count() > 160 { return fail_resp(400, "Enter a business name of 2–160 characters"); }
    if let Some(why) = details_wrong(given("phone"), given("address"), given("city"), given("state"), given("pincode"), &gstin, &given("pan").to_ascii_uppercase()) { return fail_resp(400, why); }
    if ["businessType", "worksIn", "industry"].iter().any(|k| given(k).chars().count() > 40) { return fail_resp(400, "Choose the kind of business from the list"); }
    if password_taken(&state, &user_doc, "", pw).await {
        return fail_resp(409, "Your account or another of its companies has this password. Each company needs its own.");
    }
    match taken_check(&state, &uname, "", &gstin).await {
        Ok(m) if !m.is_empty() => return fail_resp(409, &m),
        Err(e) => return e.into_response("create_firm"),
        _ => {}
    }
    if code.trim().is_empty() {
        return match send_otp_code(&state, "firm-new", &actor.email).await {
            Ok(m) => ok_val(StatusCode::OK, &m, Value::Null),
            Err(r) => r,
        };
    }
    if let Err(r) = check_otp_code(&state, "firm-new", &actor.email, code).await { return r; }
    let Ok(hash) = bcrypt_hash(pw).await else { return fail_resp(500, "Could not set the password") };
    let cid = new_uuid();
    let slug_base: String = name.to_ascii_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect::<String>().trim_matches('-').chars().take(40).collect();
    let slug = format!("{}-{}", if slug_base.len() < 3 { "firm" } else { &slug_base }, &cid[..6]);
    let now = bson_now_ms();
    let mut co = doc! {
        "_id": &cid, "slug": &slug, "name": &name, "uname": &uname, "cur": "INR",
        "email": &email, "own": &actor.user_id, "fpw_h": &hash, "c_at": now,
    };
    for (jk, bk) in [("businessType", "b_type"), ("phone", "phone"), ("address", "addr"), ("city", "city"), ("state", "state"), ("pincode", "pin"), ("gstin", "gstin"), ("pan", "pan"), ("worksIn", "works_in"), ("industry", "ind")] {
        let v = given(jk);
        // Kept in capitals, as they were checked: the GSTIN is looked up as it is written.
        set_s(&mut co, bk, &if matches!(jk, "gstin" | "pan") { v.to_ascii_uppercase() } else { v.to_string() });
    }
    if let Err(e) = state.db.insert_doc(&state.db.main_db, "companies", &cid, &co).await {
        return AppErr::from(e).into_response("create_firm");
    }
    let _ = state.db.update_doc_with(&state.db.main_db, "users", &actor.user_id, |old| {
        let mut n = old.clone();
        let mut fs: Vec<Bson> = n.get_array("firms").cloned().unwrap_or_default();
        if fs.len() >= MAX_FIRMS - 1 { return Ok(None); }
        fs.push(Bson::String(cid.clone()));
        n.insert("firms", fs);
        Ok(Some((n, ())))
    }).await;
    told(&state, &actor, &actor.tenant_id, "created company", &format!("{} registered {name} on the same account", actor.name));
    forget_user_cache(&state.auth, &state.redis, &state.db, &actor.user_id);
    ok_val(StatusCode::CREATED, &format!("{name} registered. Switch to it with its own password."), company_doc_to_json(&co))
}

pub async fn delete_firm(State(state): State<Arc<AppState>>, headers: HeaderMap, AxPath(id): AxPath<String>, Json(body): Json<Value>) -> Response {
    let (actor, sess, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "password", 10, 60, &state.redis).await { return r; }
    if let Err(r) = enforce_plan(&actor, "", &state.db, &state.redis, &state.auth).await { return r; }
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_db, "users", &actor.user_id).await.ok().flatten() else {
        return fail_resp(404, "Account not found");
    };
    let main_tid = gstr(&user_doc, "tid");
    if actor.role != "owner" { return fail_resp(403, "Only the owner of the account can delete a company"); }
    if id == main_tid { return fail_resp(409, "The company you registered goes only with your account: Settings → Your account → Delete account"); }
    if !firm_ids(&user_doc).contains(&id) { return fail_resp(404, "This company is not on your account"); }
    if !(sess.home || sess.tenant_id == main_tid) { return fail_resp(403, "Switch to the company you registered to delete a company"); }
    if sess.tenant_id == id { return fail_resp(409, "You are working in this company: switch to another one first"); }
    let pw = body.get("password").and_then(Value::as_str).unwrap_or("");
    let code = body.get("code").and_then(Value::as_str).unwrap_or("");
    if !password_is(&state, &user_doc, pw).await { return fail_resp(422, "Your password is not right"); }
    let purpose = format!("firm-delete:{id}");
    if code.trim().is_empty() {
        return match send_otp_code(&state, &purpose, &actor.email).await {
            Ok(m) => ok_val(StatusCode::OK, &m, Value::Null),
            Err(r) => r,
        };
    }
    if let Err(r) = check_otp_code(&state, &purpose, &actor.email, code).await { return r; }
    let Some((co, _)) = state.db.get_doc(&state.db.main_db, "companies", &id).await.ok().flatten() else {
        return fail_resp(404, "Company not found");
    };
    let now = bson_now_ms();
    let _ = state.db.update_doc_with(&state.db.main_db, "users", &actor.user_id, |old| {
        let mut n = old.clone();
        let nf: Vec<Bson> = n.get_array("firms").ok().map(|a| a.iter().filter(|x| x.as_str() != Some(id.as_str())).cloned().collect()).unwrap_or_default();
        n.insert("firms", nf);
        if gstr(&n, "last_tid") == id { n.remove("last_tid"); }
        Ok(Some((n, ())))
    }).await;
    let _ = state.db.update_doc_with(&state.db.main_db, "companies", &id, |old| {
        let mut n = old.clone(); n.insert("del_at", now); Ok(Some((n, ())))
    }).await;
    told(&state, &actor, &actor.tenant_id, "deleted company", &format!("{} deleted {}", actor.name, gstr(&co, "name")));
    forget_user_cache(&state.auth, &state.redis, &state.db, &actor.user_id);
    state.auth.hot_companies.remove(&id);
    end_in_firm(&state, &id, &people_in(&state, &id, &actor.user_id).await, "", |_| false).await;
    ok_val(StatusCode::OK, &format!("{} is deleted with all its data", gstr(&co, "name")), Value::Null)
}

// =========================================================================
// Devices & M-Pins (/api/devices*)
// =========================================================================

pub async fn list_devices(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let (actor, sess, mine_key) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await { return r; }
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_db, "users", &actor.user_id).await.ok().flatten() else {
        return fail_resp(404, "Account not found");
    };
    let full = whole_account(&state, &actor, &sess).await;
    let mut sessions = sessions_of(&state, &actor.user_id).await.unwrap_or_default();
    sessions.retain(|_, s| full || s.tenant_id == sess.tenant_id);
    let mut companies = firm_companies(&state, &user_doc).await;
    companies.retain(|c| full || gstr(c, "_id") == sess.tenant_id);
    let mut co_names = BTreeMap::new();
    for c in &companies { co_names.insert(gstr(c, "_id"), gstr(c, "name")); }
    let kid = load_pin_secret(&state).map(|(_, k)| k).unwrap_or_default();
    let pin_rows = state.db.query_idx_docs(&state.db.main_db, "mpins", "uid_1_c_at_1", encode_str_key(&actor.user_id), None, None, false, false, None).await.unwrap_or_default();
    let mut pins_by_dev: BTreeMap<String, Vec<Document>> = BTreeMap::new();
    for (p, _) in pin_rows {
        if !kid.is_empty() && pin_live(&p, &kid) && (full || gstr(&p, "tid") == sess.tenant_id) {
            pins_by_dev.entry(gstr(&p, "dev")).or_default().push(p);
        }
    }
    let pin_json = |p: &Document| {
        let tid = gstr(p, "tid");
        let nm = co_names.get(&tid).cloned().unwrap_or_else(|| "A removed company".into());
        json!({
            "id": gstr(p, "ref"), "company": nm, "companyId": tid,
            "savedAt": bson_dt_rfc(p, "c_at").unwrap_or_default(),
            "usedAt": bson_dt_rfc(p, "used").unwrap_or_default(),
            "expiresAt": pin_expires_rfc(p),
        })
    };
    let main_dev = gstr(&user_doc, "main_dev");
    let mut devices = Vec::new();
    let mut listed = FxHashSet::default();
    for (k, s) in &sessions {
        listed.insert(s.device.clone());
        let dp: Vec<Value> = pins_by_dev.get(&s.device).map(|v| v.iter().map(pin_json).collect()).unwrap_or_default();
        devices.push((s.seen.timestamp_millis(), json!({
            "id": k.strip_prefix("annexprime:session:").unwrap_or(k),
            "name": device_name(&s.agent), "ip": s.ip,
            "signedInAt": s.at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            "lastSeen": s.seen.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            "current": *k == mine_key,
            "main": !main_dev.is_empty() && s.device == main_dev,
            "pins": dp,
        })));
    }
    for (dev, list) in &pins_by_dev {
        if listed.contains(dev) || list.is_empty() { continue; }
        let last = list.last().unwrap();
        let seen_ms = list.iter().map(|p| gdt_ms(p, "used").max(gdt_ms(p, "c_at"))).max().unwrap_or(0);
        let seen_s = DateTime::<Utc>::from_timestamp_millis(seen_ms).map(|dt| dt.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)).unwrap_or_default();
        let dp: Vec<Value> = list.iter().map(pin_json).collect();
        devices.push((seen_ms, json!({
            "id": "", "name": device_name(&gstr(last, "agent")), "ip": gstr(last, "ip"),
            "signedInAt": bson_dt_rfc(last, "c_at").unwrap_or_default(), "lastSeen": seen_s,
            "current": false, "main": *dev == main_dev, "pins": dp, "signedOut": true,
        })));
    }
    devices.sort_by_key(|(ts, _)| std::cmp::Reverse(*ts));
    let main_tid = gstr(&user_doc, "tid");
    let places: Vec<Value> = companies.iter().filter(|c| !gbool(c, "priv")).map(|c| {
        let cid = gstr(c, "_id");
        let mut o = json!({ "id": cid, "name": gstr(c, "name"), "main": cid == main_tid });
        if let Some(p) = pins_by_dev.get(&sess.device).and_then(|v| v.iter().find(|x| gstr(x, "tid") == cid)) {
            o.as_object_mut().unwrap().insert("pin".into(), pin_json(p));
        }
        o
    }).collect();
    ok_val(StatusCode::OK, "Signed-in devices", json!({
        "devices": devices.into_iter().map(|(_, v)| v).collect::<Vec<_>>(),
        "mainSet": !main_dev.is_empty(),
        "thisIsMain": !main_dev.is_empty() && sess.device == main_dev,
        "email": actor.email,
        "canPin": !sess.device.is_empty() && device_of(&headers) == sess.device,
        "companies": places,
    }))
}

pub async fn remove_device(State(state): State<Arc<AppState>>, headers: HeaderMap, AxPath(id): AxPath<String>) -> Response {
    let (actor, sess, mine) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::DELETE, &headers, &actor) { return r; }
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_db, "users", &actor.user_id).await.ok().flatten() else {
        return fail_resp(404, "Account not found");
    };
    let key = format!("annexprime:session:{id}");
    let sessions = sessions_of(&state, &actor.user_id).await.unwrap_or_default();
    let full = whole_account(&state, &actor, &sess).await;
    let Some(target) = sessions.get(&key).filter(|s| full || s.tenant_id == sess.tenant_id) else { return fail_resp(404, "This device is already signed out") };
    let main_dev = gstr(&user_doc, "main_dev");
    if key != mine && !main_dev.is_empty() && sess.device != main_dev {
        return fail_resp(403, "Only your main device can sign out your other devices");
    }
    state.redis.del(&key).await;
    forget_session(&state, &key);
    if state.redis.exists(&key).await { return fail_resp(503, "That device could not be signed out; try again in a minute"); }
    state.redis.srem_str(&user_sessions_key(&actor.user_id), &key).await;
    if !target.device.is_empty() && target.device != sess.device {
        let rows = state.db.query_idx_docs(&state.db.main_db, "mpins", "dev_1", encode_str_key(&target.device), None, None, false, false, None).await.unwrap_or_default();
        for (p, _) in rows {
            if gstr(&p, "uid") == actor.user_id && (full || gstr(&p, "tid") == sess.tenant_id) { let _ = state.db.delete_doc(&state.db.main_db, "mpins", &gstr(&p, "_id")).await; }
        }
    }
    told(&state, &actor, &actor.tenant_id, "signed out device", &format!("{} signed out {}", actor.name, device_name(&target.agent)));
    let mut resp = ok_val(StatusCode::OK, &format!("{} signed out", device_name(&target.agent)), Value::Null);
    if key == mine { clear_session_cookie(&mut resp); }
    resp
}

pub async fn sign_out_all(State(state): State<Arc<AppState>>, headers: HeaderMap, body: Option<Json<Value>>) -> Response {
    let (actor, sess, mine) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "sign-out-all", 10, 60, &state.redis).await { return r; }
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_db, "users", &actor.user_id).await.ok().flatten() else {
        return fail_resp(404, "Account not found");
    };
    let main_dev = gstr(&user_doc, "main_dev");
    if !main_dev.is_empty() && sess.device != main_dev {
        return fail_resp(403, "Only your main device can sign out your other devices");
    }
    let keep_this = body.and_then(|Json(v)| v.get("keepThis").and_then(Value::as_bool)).unwrap_or(false);
    if !whole_account(&state, &actor, &sess).await {
        end_in_firm(&state, &sess.tenant_id, std::slice::from_ref(&actor.user_id), if keep_this { &mine } else { "" }, |_| false).await;
        for (dev, p) in state.db.find_docs_by_tid(&state.db.main_db, "mpins", &sess.tenant_id).await.unwrap_or_default().into_iter().map(|(p, _)| (gstr(&p, "dev"), p)) {
            if gstr(&p, "uid") == actor.user_id && !(keep_this && dev == sess.device) { let _ = state.db.delete_doc(&state.db.main_db, "mpins", &gstr(&p, "_id")).await; }
        }
        state.redis.publish_changed(&sess.tenant_id, "devices", "", false);
        told(&state, &actor, &actor.tenant_id, "signed out devices", &format!("{} signed out of this company on their other devices", actor.name));
        let mut resp = ok_val(StatusCode::OK, "Signed out of this company on your other devices. Your other companies stay signed in: sign them out with your account's password.", json!({ "keptThis": keep_this }));
        if !keep_this { clear_session_cookie(&mut resp); }
        return resp;
    }
    let sessions = sessions_of(&state, &actor.user_id).await.unwrap_or_default();
    let keep = if keep_this { mine.as_str() } else { "" };
    if keep_this { end_printers_for_user(&state, &actor.user_id).await; }
    if !end_sessions(&actor.user_id, keep, if keep_this { &sess.device } else { "" }).await {
        return fail_resp(503, "Not every device could be signed out; try again in a minute");
    }
    let others = if keep_this && sessions.contains_key(&mine) { sessions.len().saturating_sub(1) } else { sessions.len() };
    for fid in firm_ids(&user_doc) { state.redis.publish_changed(&fid, "devices", "", false); }
    let mut resp = if keep_this {
        told(&state, &actor, &actor.tenant_id, "signed out devices", &format!("{} signed out of their {others} other device(s)", actor.name));
        ok_val(StatusCode::OK, &format!("Signed out of {others} other device(s)"), json!({ "signedOut": others, "keptThis": true }))
    } else {
        told(&state, &actor, &actor.tenant_id, "signed out devices", &format!("{} signed out of every device", actor.name));
        ok_val(StatusCode::OK, "Signed out of every device", json!({ "signedOut": others, "keptThis": false }))
    };
    if !keep_this { clear_session_cookie(&mut resp); }
    resp
}

pub async fn set_main_device(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let (actor, sess, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "main-device", 10, 60, &state.redis).await { return r; }
    let code = body.get("code").and_then(Value::as_str).unwrap_or("");
    if code.trim().is_empty() {
        return match send_otp_code(&state, "main", &actor.email).await {
            Ok(m) => ok_val(StatusCode::OK, &m, Value::Null),
            Err(r) => r,
        };
    }
    if sess.device.is_empty() { return fail_resp(409, "Sign out and in again on this device first"); }
    if let Err(r) = check_otp_code(&state, "main", &actor.email, code).await { return r; }
    let _ = state.db.update_doc_with(&state.db.main_db, "users", &actor.user_id, |old| {
        let mut n = old.clone(); n.insert("main_dev", &sess.device); Ok(Some((n, ())))
    }).await;
    told(&state, &actor, &actor.tenant_id, "changed main device", &format!("{} made {} the main device", actor.name, device_name(&sess.agent)));
    forget_user_cache(&state.auth, &state.redis, &state.db, &actor.user_id);
    ok_val(StatusCode::OK, &format!("{} is now your main device", device_name(&sess.agent)), Value::Null)
}

pub async fn set_pin(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let (actor, sess, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "password", 10, 60, &state.redis).await { return r; }
    let pin = body.get("mpin").and_then(Value::as_str).unwrap_or("");
    let pw = body.get("password").and_then(Value::as_str).unwrap_or("");
    let key_b64 = body.get("key").and_then(Value::as_str).unwrap_or("");
    let nonce = body.get("nonce").and_then(Value::as_str).unwrap_or("");
    let sig = body.get("sig").and_then(Value::as_str).unwrap_or("");
    let comps: Vec<String> = body.get("companies").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect()).unwrap_or_default();
    if pw.is_empty() || pw.len() > 72 || comps.is_empty() || comps.len() > MAX_FIRMS {
        return fail_resp(400, "Pick the companies, and enter your account's password and a new M-Pin");
    }
    let problem = pin_problem(pin);
    if !problem.is_empty() { return fail_resp(400, problem); }
    if sess.device.is_empty() || device_of(&headers) != sess.device {
        return fail_resp(409, "Sign out and in again on this device first");
    }
    if parse_device_key(key_b64).is_none() {
        return fail_resp(400, "This browser's device key is not valid. Reload the page and try again.");
    }
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_db, "users", &actor.user_id).await.ok().flatten() else {
        return fail_resp(404, "Account not found");
    };
    let all_cos = firm_companies(&state, &user_doc).await;
    let mut picked = Vec::new();
    for cid in &comps {
        let Some(c) = all_cos.iter().find(|x| gstr(x, "_id") == *cid) else { return fail_resp(404, "A company you picked is not on your account") };
        if gbool(c, "priv") { return fail_resp(409, &format!("{} is private: it has no M-Pin and opens only with its own password", gstr(c, "name"))); }
        if *cid != sess.tenant_id { return fail_resp(409, &format!("Switch to {} first: a company is added to this device from inside it", gstr(c, "name"))); }
        if !picked.iter().any(|x: &Document| gstr(x, "_id") == *cid) { picked.push(c.clone()); }
    }
    if !password_is(&state, &user_doc, pw).await { return fail_resp(422, "Your account's password is not right"); }
    if !pin_proof(&state, &sess.device, key_b64, "save", &comps.join(","), nonce, sig).await {
        return fail_resp(403, "This browser could not prove it holds its device key. Reload the page and try again.");
    }
    let Ok((secret, kid)) = load_pin_secret(&state) else { return fail_resp(500, "Unable to secure the M-Pin") };
    let existing = device_pins_map(&state, &actor.user_id, &sess.device).await;
    for p_co in &picked {
        let cid = gstr(p_co, "_id");
        for (ocid, op) in &existing {
            if *ocid == cid { continue; }
            let salt = op.get_binary_generic("salt").map(|b| b.as_slice()).unwrap_or(&[]);
            let hash = op.get_binary_generic("hash").map(|b| b.as_slice()).unwrap_or(&[]);
            if const_eq(&pin_hash(&secret, &sess.device, ocid, pin, salt), hash) {
                return fail_resp(409, "Another company on this device already uses this M-Pin. Each company needs its own.");
            }
        }
    }
    let now = bson_now_ms();
    let mut names = Vec::new();
    let agent: String = actor.ua.chars().take(300).collect();
    for p_co in &picked {
        let cid = gstr(p_co, "_id");
        let pk = format!("{}:{cid}", sess.device);
        let mut salt = [0u8; 16];
        getrandom::fill(&mut salt).expect("the system has random numbers");
        let h = pin_hash(&secret, &sess.device, &cid, pin, &salt);
        let pdoc = doc! {
            "_id": &pk, "dev": &sess.device, "ref": new_uuid(), "uid": &actor.user_id, "tid": &cid,
            "key": key_b64, "hash": bson::Binary { subtype: bson::spec::BinarySubtype::Generic, bytes: h },
            "salt": bson::Binary { subtype: bson::spec::BinarySubtype::Generic, bytes: salt.to_vec() },
            "kid": &kid, "v": PIN_VERSION, "agent": &agent, "ip": &actor.ip, "c_at": now,
        };
        let _ = state.db.delete_doc(&state.db.main_db, "mpins", &pk).await;
        if let Err(e) = state.db.insert_doc(&state.db.main_db, "mpins", &pk, &pdoc).await {
            return AppErr::from(e).into_response("set_pin");
        }
        let holds = match crate::general::live::app() {
            Some(a) => crate::general::auth::secrets_hold(&a, &actor.user_id, &gstr(&user_doc, "pwd_h"), &cid, &gstr(p_co, "fpw_h"), false).await,
            None => false,
        };
        if !holds {
            let _ = state.db.delete_doc(&state.db.main_db, "mpins", &pk).await;
            return fail_resp(409, crate::general::auth::CHANGED_NOW);
        }
        names.push(gstr(p_co, "name"));
    }
    state.redis.publish_changed(&actor.tenant_id, "devices", "", false);
    told(&state, &actor, &actor.tenant_id, "saved M-Pin", &format!("{} saved an M-Pin on {}", actor.name, device_name(&sess.agent)));
    ok_val(StatusCode::OK, &format!("M-Pin saved on this device for {}", names.join(", ")), Value::Null)
}

pub async fn remove_pin(State(state): State<Arc<AppState>>, headers: HeaderMap, AxPath(p_ref): AxPath<String>) -> Response {
    let (actor, sess, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::DELETE, &headers, &actor) { return r; }
    let mut c_lo = encode_str_key(&p_ref);
    c_lo.extend_from_slice(&encode_str_key(&actor.user_id));
    let rows = state.db.query_idx_docs(&state.db.main_db, "mpins", "ref_1_uid_1", encode_str_key(&p_ref), Some(encode_str_key(&actor.user_id)), successor(&encode_str_key(&actor.user_id)), false, false, Some(1)).await.unwrap_or_default();
    let Some((p, _)) = rows.into_iter().next() else { return fail_resp(404, "This M-Pin is already removed") };
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_db, "users", &actor.user_id).await.ok().flatten() else {
        return fail_resp(404, "Account not found");
    };
    if !whole_account(&state, &actor, &sess).await && gstr(&p, "tid") != sess.tenant_id { return fail_resp(404, "This M-Pin is already removed"); }
    let main_dev = gstr(&user_doc, "main_dev");
    if gstr(&p, "dev") != sess.device && !main_dev.is_empty() && sess.device != main_dev {
        return fail_resp(403, "Only your main device can remove the M-Pin of another device");
    }
    let _ = state.db.delete_doc(&state.db.main_db, "mpins", &gstr(&p, "_id")).await;
    state.redis.publish_changed(&actor.tenant_id, "devices", "", false);
    told(&state, &actor, &actor.tenant_id, "removed M-Pin", &format!("{} removed the M-Pin on {}", actor.name, device_name(&gstr(&p, "agent"))));
    ok_val(StatusCode::OK, &format!("Removed from {}", device_name(&gstr(&p, "agent"))), Value::Null)
}

// =========================================================================
// Team (/api/team*)
// =========================================================================

#[derive(Deserialize)]
pub struct LimitQuery { pub limit: Option<i64> }

pub async fn list_team(State(state): State<Arc<AppState>>, headers: HeaderMap, Query(q): Query<LimitQuery>) -> Response {
    let (actor, _, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await { return r; }
    if let Err(r) = enforce_plan(&actor, "", &state.db, &state.redis, &state.auth).await { return r; }
    if let Err(r) = require_write(&actor, "team") { return r; }
    let limit = q.limit.unwrap_or(15).clamp(1, 200) as usize;
    let tid = &actor.tenant_id;
    let (rows, firms_rows) = tokio::join!(
        state.db.find_docs_by_tid(&state.db.main_db, "users", tid),
        state.db.query_idx_docs(&state.db.main_db, "users", "firms_1", encode_str_key(tid), None, None, false, false, None),
    );
    let mut seen = FxHashSet::default();
    let mut all = Vec::new();
    for (d, _) in rows.unwrap_or_default().into_iter().chain(firms_rows.unwrap_or_default()) {
        if seen.insert(gstr(&d, "_id")) { all.push(d); }
    }
    all.sort_by_key(|d| gdt_ms(d, "c_at"));
    all.truncate(limit);
    let mut data: Vec<Value> = all.iter().map(user_doc_to_json).collect();
    // What each one's files in Storage take, beside the limit they are given here. The list does not wait on Storage: without
    // it the page shows the limits alone.
    if let Ok(shelf) = crate::general::shelf::shelf_of(&state, tid).await {
        for (d, m) in all.iter().zip(&mut data) {
            m["uploadedBytes"] = json!(shelf.added_by(&gstr(d, "_id")));
        }
    }
    ok_val(StatusCode::OK, &format!("{} team members", data.len()), data)
}

/// upload_limit is the MB of files a member may keep in Storage, as the Team page sends it: 0 is no limit of their own, and
/// None is a page from before v2.36, which sends none and changes nothing.
fn upload_limit(body: &Value) -> Result<Option<i64>, Response> {
    match body.get("uploadMb") {
        None => Ok(None),
        Some(v) => match v.as_i64() {
            Some(mb) if (0..=1_048_576).contains(&mb) => Ok(Some(mb)),
            _ => Err(fail_resp(400, "An upload limit is 1 to 1,048,576 MB; leave it blank for none")),
        },
    }
}

/// team_role is the role a member is given, as their document keeps it, with the custom role's ID ("" for a built-in one).
/// given is a built-in role's name or one of the company's own roles' ID; None when it is neither.
async fn team_role(state: &AppState, tid: &str, given: &str) -> Option<(String, String)> {
    if crate::general::roles::BUILT_IN.contains(&given) { return Some((given.to_string(), String::new())); }
    let (d, _) = state.db.get_doc(&state.db.main_db, "roles", given).await.ok().flatten()?;
    if given.is_empty() || gstr(&d, "tid") != tid { return None; }
    let r: crate::general::roles::Role = crate::m::from_doc(d).ok()?;
    Some((r.written(), r.id))
}

/// TEAM_ROOM is held from the count of a plan's members to the save of one more, so two added at once cannot both take the
/// last place.
static TEAM_ROOM: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub async fn create_team_user(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let (actor, _, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_plan(&actor, "team", &state.db, &state.redis, &state.auth).await { return r; }
    if let Err(r) = require_write(&actor, "team") { return r; }
    let name = title_words(body.get("name").and_then(Value::as_str).unwrap_or(""));
    let email = body.get("email").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
    let uname = body.get("username").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
    let pw = body.get("password").and_then(Value::as_str).unwrap_or("");
    let upload_mb = match upload_limit(&body) { Ok(v) => v.unwrap_or(0), Err(r) => return r };
    let Some(a) = crate::general::live::app() else { return fail_resp(503, "The server is restarting; try again in a moment") };
    // A role of the company's own is copied to the member: it must not change between the read and the save (roles.rs).
    let _lock = a.lock_tenant(&actor.tenant_id).await;
    let found = team_role(&state, &actor.tenant_id, body.get("role").and_then(Value::as_str).unwrap_or("")).await;
    let (role, role_id) = found.clone().unwrap_or_default();
    if !(2..=100).contains(&name.chars().count()) || !valid_email(&email) || !valid_password(pw) || found.is_none() {
        return fail_resp(400, "Provide name, email, username, role, and a 8–72 character initial password");
    }
    if !valid_username(&uname) { return fail_resp(400, "Username must be 3–30 lowercase letters, digits, ., _ or -, and not a phone number or a GSTIN"); }
    if actor.role == "admin" && role == "admin" { return fail_resp(403, "Only the company owner can appoint administrators"); }
    let Ok(hash) = bcrypt_hash(pw).await else { return fail_resp(500, "Cannot secure password") };
    let _room = TEAM_ROOM.lock().await;
    if let Err(r) = room_for_member(&state, &actor.tenant_id).await { return r; }
    match taken_check(&state, &uname, "", "").await {
        Ok(m) if !m.is_empty() => return fail_resp(409, &m),
        Err(e) => return e.into_response("create_user"),
        _ => {}
    }
    let id = new_uuid();
    let mut udoc = doc! {
        "_id": &id, "tid": &actor.tenant_id, "name": &name, "email": &email,
        "uname": &uname, "role": &role, "pwd_h": &hash, "active": true, "c_at": bson_now_ms(),
    };
    set_s(&mut udoc, "role_id", &role_id);
    if upload_mb > 0 { udoc.insert("up_mb", upload_mb); }
    let role = crate::general::roles::label(&role);
    if let Err(e) = state.db.insert_doc(&state.db.main_db, "users", &id, &udoc).await {
        return AppErr::from(e).into_response("create_user");
    }
    spawn_audit(&state.db, &actor, "created team member", "users", &id, &format!("{name} · {role}"), "POST", "/api/team", None::<&Value>, Some(&user_doc_to_json(&udoc)));
    ok_val(StatusCode::CREATED, &format!("{name} can now sign in as {role}"), user_doc_to_json(&udoc))
}

pub async fn update_team_user(State(state): State<Arc<AppState>>, headers: HeaderMap, AxPath(id): AxPath<String>, Json(body): Json<Value>) -> Response {
    let (actor, _, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::PATCH, &headers, &actor) { return r; }
    if let Err(r) = enforce_plan(&actor, "", &state.db, &state.redis, &state.auth).await { return r; }
    if let Err(r) = require_write(&actor, "team") { return r; }
    let Some(a) = crate::general::live::app() else { return fail_resp(503, "The server is restarting; try again in a moment") };
    let _lock = a.lock_tenant(&actor.tenant_id).await;
    let Some((role, role_id)) = team_role(&state, &actor.tenant_id, body.get("role").and_then(Value::as_str).unwrap_or("")).await else { return fail_resp(400, "Select a valid role"); };
    let active = body.get("active").and_then(Value::as_bool).unwrap_or(false);
    let upload_mb = match upload_limit(&body) { Ok(v) => v, Err(r) => return r };
    let _room = if active { Some(TEAM_ROOM.lock().await) } else { None };
    if active {
        let now_is = state.db.get_doc(&state.db.main_db, "users", &id).await.ok().flatten().map(|(d, _)| d).filter(|d| gstr(d, "tid") == actor.tenant_id);
        let already_active = now_is.as_ref().is_some_and(|d| gbool(d, "active"));
        // Letting somebody in again, or giving them a role of the company's own, is what the plan's team part is for; taking
        // rights away is open to every plan.
        if !already_active || (!role_id.is_empty() && now_is.as_ref().is_none_or(|d| gstr(d, "role_id") != role_id)) {
            if let Err(r) = enforce_plan(&actor, "team", &state.db, &state.redis, &state.auth).await { return r; }
        }
        if !already_active {
            if let Err(r) = room_for_member(&state, &actor.tenant_id).await { return r; }
        }
    }
    let mut err_msg: Option<&'static str> = None;
    let res = state.db.update_doc_with(&state.db.main_db, "users", &id, |old| {
        if gstr(old, "tid") != actor.tenant_id { err_msg = Some("Record not found"); return Ok(None); }
        let old_role = gstr(old, "role");
        if old_role == "owner" || id == actor.user_id {
            err_msg = Some("The owner and your own account cannot be changed here");
            return Ok(None);
        }
        if actor.role == "admin" && (old_role == "admin" || role == "admin") {
            err_msg = Some("Only the owner can manage administrators");
            return Ok(None);
        }
        let mut n = old.clone();
        n.insert("role", &role);
        if role_id.is_empty() { n.remove("role_id"); } else { n.insert("role_id", &role_id); }
        n.insert("active", active);
        match upload_mb {
            Some(0) => { n.remove("up_mb"); }
            Some(mb) => { n.insert("up_mb", mb); }
            None => {}
        }
        Ok(Some((n, ())))
    }).await;
    if let Some(m) = err_msg { return fail_resp(422, m); }
    let Some((before, after, _)) = (match res { Ok(v) => v, Err(e) => return AppErr::Internal(e).into_response("update_team_user") }) else {
        return fail_resp(404, "Record not found");
    };
    forget_user_cache(&state.auth, &state.redis, &state.db, &id);
    if !active {
        end_sessions(&id, "", "").await;
        crate::general::storage::end_uploads(&state, &actor.tenant_id, &id).await;
    }
    let role = crate::general::roles::label(&role);
    // A new upload limit alone opens and closes no page: Storage reads its room again, and nobody is started over.
    let same = |k: &str| before.get(k) == after.get(k);
    if upload_mb.is_some() && same("role") && same("role_id") && same("active") {
        for area in ["team", "storage"] { state.redis.publish_changed(&actor.tenant_id, area, "", false); }
        spawn_audit(&state.db, &actor, "updated upload limit", "users", &id, &format!("{} · {}", gstr(&after, "name"), match gi64(&after, "up_mb") { 0 => "no limit of their own".to_string(), mb => format!("{mb} MB") }), "PATCH", &format!("/api/team/{id}"), Some(&user_doc_to_json(&before)), Some(&user_doc_to_json(&after)));
        return ok_val(StatusCode::OK, "Upload limit saved", Value::Null);
    }
    // Their open pages start again with what the new role opens.
    state.redis.publish_changed(&actor.tenant_id, "role", &id, false);
    spawn_audit(&state.db, &actor, "updated team access", "users", &id, &format!("{} · {role}", gstr(&after, "name")), "PATCH", &format!("/api/team/{id}"), Some(&user_doc_to_json(&before)), Some(&user_doc_to_json(&after)));
    ok_val(StatusCode::OK, "Team access updated", Value::Null)
}

// =========================================================================
// Audit (/api/audit*)
// =========================================================================

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditQuery {
    pub page: Option<i64>,
    pub limit: Option<i64>,
    pub actor_id: Option<String>,
    pub entity: Option<String>,
    pub record_id: Option<String>,
    pub action: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
}

fn is_master_audit(d: &Document) -> bool {
    if gbool(d, "mst") { return true; }
    let p = gstr(d, "path");
    p.starts_with("/api/root") || p.starts_with("/api/backups")
}

fn audit_to_json(d: &Document, full: bool) -> Value {
    let mut m = json!({
        "id": gstr(d, "_id"), "actor": gstr(d, "actor"), "actorId": gstr(d, "act_id"),
        "actorEmail": gstr(d, "act_em"), "actorRole": gstr(d, "act_role"),
        "action": gstr(d, "action"), "entity": gstr(d, "entity"), "recordId": gstr(d, "rec_id"),
        "detail": gstr(d, "detail"), "at": bson_dt_rfc(d, "at").unwrap_or_default(),
        "ip": gstr(d, "ip"), "userAgent": gstr(d, "ua"), "method": gstr(d, "method"), "path": gstr(d, "path"),
        "ms": gi64(d, "ms"),
    });
    // How much of that time the server waited for the request itself to arrive, over the sender's own line.
    if gi64(d, "w_ms") > 0 { m.as_object_mut().unwrap().insert("waitMs".into(), json!(gi64(d, "w_ms"))); }
    if let Ok(changes) = d.get_array("changes") {
        let cs: Vec<Value> = changes.iter().filter_map(Bson::as_document).map(|ch| {
            json!({
                "field": gstr(ch, "field"),
                "before": bson_to_json_val(ch.get("before")),
                "after": bson_to_json_val(ch.get("after")),
            })
        }).collect();
        if !cs.is_empty() { m.as_object_mut().unwrap().insert("changes".into(), Value::Array(cs)); }
    }
    if full {
        if let Some(b) = d.get("before") { m.as_object_mut().unwrap().insert("before".into(), bson_to_json_val(Some(b))); }
        if let Some(a) = d.get("after") { m.as_object_mut().unwrap().insert("after".into(), bson_to_json_val(Some(a))); }
    }
    m
}

fn bson_to_json_val(v: Option<&Bson>) -> Value {
    match v {
        None | Some(Bson::Null) => Value::Null,
        Some(Bson::Boolean(b)) => json!(b),
        Some(Bson::Int32(n)) => json!(n),
        Some(Bson::Int64(n)) => json!(n),
        Some(Bson::Double(f)) => json!(f),
        Some(Bson::String(s)) => json!(s),
        Some(Bson::DateTime(dt)) => json!(DateTime::<Utc>::from_timestamp_millis(dt.timestamp_millis()).map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)).unwrap_or_default()),
        Some(Bson::Array(a)) => Value::Array(a.iter().map(|x| bson_to_json_val(Some(x))).collect()),
        Some(Bson::Document(d)) => {
            let mut m = Map::new();
            for (k, val) in d { m.insert(k.clone(), bson_to_json_val(Some(val))); }
            Value::Object(m)
        }
        Some(other) => json!(other.to_string()),
    }
}

pub async fn list_audit(State(state): State<Arc<AppState>>, headers: HeaderMap, Query(q): Query<AuditQuery>) -> Response {
    let (actor, _, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await { return r; }
    if let Err(r) = enforce_plan(&actor, "", &state.db, &state.redis, &state.auth).await { return r; }
    if q.entity.as_deref() == Some("products") && q.record_id.as_deref().is_some_and(|s| !s.is_empty()) && q.action.as_deref() == Some("adjusted stock") {
        if let Err(r) = require_read(&actor, "products") { return r; }
    } else if let Err(r) = require_write(&actor, "team") { return r; }
    let page = q.page.unwrap_or(1);
    let limit = q.limit.unwrap_or(15);
    if !(1..=500).contains(&page) || !(1..=200).contains(&limit) { return fail_resp(400, "Audit page must be 1–500"); }
    if let Some(ref f) = q.from { if !valid_day(f) { return fail_resp(400, "Audit dates must use YYYY-MM-DD"); } }
    if let Some(ref t) = q.to { if !valid_day(t) { return fail_resp(400, "Audit dates must use YYYY-MM-DD"); } }
    let tid = &actor.tenant_id;
    // Read only what the page needs, from the index of its filter (each holds the log's whole order), not 2000
    // entries a call: the Overview and every catch-up ask for the first 15. A record, kind, person or action filter
    // reads its own index; a second filter or dates still sift in memory, so those read up to 2000 as before.
    let pick = |v: &Option<String>| v.as_deref().filter(|s| !s.is_empty()).map(str::to_string);
    let by: Vec<(&str, String)> = [("tid_1_rec_id_1_at_-1__id_-1", pick(&q.record_id)), ("tid_1_entity_1_at_-1__id_-1", pick(&q.entity)), ("tid_1_act_id_1_at_-1__id_-1", pick(&q.actor_id)), ("tid_1_action_1_at_-1__id_-1", pick(&q.action))]
        .into_iter()
        .filter_map(|(i, v)| v.map(|v| (i, v)))
        .collect();
    let sifted = by.len() > 1 || q.from.is_some() || q.to.is_some();
    // A few spare entries cover the master console's, which the list leaves out.
    let need = if sifted { 2000 } else { (page * limit + 1 + 10).min(2000) as i32 };
    let (idx, lo, hi) = match by.first() {
        Some((i, v)) => {
            let lo = encode_str_key(v);
            let hi = successor(&lo);
            (*i, Some(lo), hi)
        }
        None => ("tid_1_at_-1__id_-1", None, None),
    };
    let rows = match state.db.query_idx_docs(&state.db.main_db, "audit", idx, encode_str_key(tid), lo, hi, false, false, Some(need)).await {
        Ok(r) => r,
        Err(e) => return AppErr::Internal(e).into_response("list_audit"),
    };
    let read_all = (rows.len() as i32) < need;
    let from_ms = q.from.as_deref().and_then(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()).and_then(|d| d.and_hms_opt(0, 0, 0)).map(|dt| (dt.and_utc() - chrono::Duration::seconds(19800)).timestamp_millis());
    let to_ms = q.to.as_deref().and_then(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()).map(|d| d + chrono::Duration::days(1)).and_then(|d| d.and_hms_opt(0, 0, 0)).map(|dt| (dt.and_utc() - chrono::Duration::seconds(19800)).timestamp_millis());
    let filtered: Vec<Document> = rows.into_iter().map(|(d, _)| d).filter(|d| {
        if is_master_audit(d) { return false; }
        if q.actor_id.as_deref().is_some_and(|v| !v.is_empty() && gstr(d, "act_id") != v) { return false; }
        if q.entity.as_deref().is_some_and(|v| !v.is_empty() && gstr(d, "entity") != v) { return false; }
        if q.record_id.as_deref().is_some_and(|v| !v.is_empty() && gstr(d, "rec_id") != v) { return false; }
        if q.action.as_deref().is_some_and(|v| !v.is_empty() && gstr(d, "action") != v) { return false; }
        let at_ms = gdt_ms(d, "at");
        if from_ms.is_some_and(|f| at_ms < f) { return false; }
        if to_ms.is_some_and(|t| at_ms >= t) { return false; }
        true
    }).collect();
    let skip = ((page - 1) * limit) as usize;
    let slice = if skip >= filtered.len() { &[] } else { &filtered[skip..filtered.len().min(skip + limit as usize)] };
    // more: a later page has entries. total counts what was read: every entry when the read reached the end, else
    // those up to this page and one more.
    let more = filtered.len() > skip + limit as usize;
    let total = if read_all { filtered.len() as i64 } else { (skip + slice.len()) as i64 + i64::from(more) };
    let mut data: Vec<Value> = slice.iter().map(|d| audit_to_json(d, false)).collect();
    let files: Vec<String> = slice.iter().filter(|d| gstr(d, "entity") == "storage").map(|d| gstr(d, "rec_id")).collect();
    let hidden = crate::general::storage::hidden_from(&state, tid, &actor.user_id, &actor.role, actor.root, &files).await;
    for m in data.iter_mut().filter_map(Value::as_object_mut).filter(|m| m.get("entity") == Some(&json!("storage")) && m.get("recordId").and_then(Value::as_str).is_some_and(|id| hidden.iter().any(|h| h == id))) {
        m.insert("detail".into(), json!("A file that is not open to you"));
        m.remove("changes");
    }
    // The same for a design's pictures: the entry of one sent up names it, and its ID is all it takes to show it elsewhere.
    let who = crate::general::shelf::Who::new(&actor.user_id, &actor.role, actor.root);
    let pictures: Vec<String> = slice.iter().filter(|d| others_picture(d, &who)).map(|d| gstr(d, "rec_id")).collect();
    let hidden = crate::general::storage::pictures_hidden_from(&state, tid, &who, &pictures).await;
    for m in data.iter_mut().filter_map(Value::as_object_mut).filter(|m| m.get("entity") == Some(&json!("images")) && m.get("recordId").and_then(Value::as_str).is_some_and(|id| hidden.iter().any(|h| h == id))) {
        m.insert("detail".into(), json!("A picture that is not open to you"));
        m.insert("recordId".into(), json!(""));
        m.remove("changes");
    }
    // A product's stock history says who changed it; where from and with what is for who runs the team.
    if !crate::auth::can_write(&actor.role, "team") {
        for m in data.iter_mut().filter_map(Value::as_object_mut) {
            for k in ["actorEmail", "ip", "userAgent"] { m.insert(k.into(), json!("")); }
        }
    }
    (StatusCode::OK, Json(json!({ "data": data, "total": total, "more": more, "page": page, "limit": limit }))).into_response()
}

pub async fn get_audit(State(state): State<Arc<AppState>>, headers: HeaderMap, AxPath(id): AxPath<String>) -> Response {
    let (actor, _, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await { return r; }
    if let Err(r) = enforce_plan(&actor, "", &state.db, &state.redis, &state.auth).await { return r; }
    if let Err(r) = require_write(&actor, "team") { return r; }
    let Some((doc, _)) = state.db.get_doc(&state.db.main_db, "audit", &id).await.ok().flatten() else {
        return fail_resp(404, "Record not found");
    };
    if gstr(&doc, "tid") != actor.tenant_id || is_master_audit(&doc) { return fail_resp(404, "Record not found"); }
    if gstr(&doc, "entity") == "storage" && !crate::general::storage::hidden_from(&state, &actor.tenant_id, &actor.user_id, &actor.role, actor.root, &[gstr(&doc, "rec_id")]).await.is_empty() {
        return fail_resp(403, "This file is not open to you");
    }
    let who = crate::general::shelf::Who::new(&actor.user_id, &actor.role, actor.root);
    if others_picture(&doc, &who) && !crate::general::storage::pictures_hidden_from(&state, &actor.tenant_id, &who, &[gstr(&doc, "rec_id")]).await.is_empty() {
        return fail_resp(403, "This picture is not open to you");
    }
    ok_val(StatusCode::OK, &gstr(&doc, "action"), audit_to_json(&doc, true))
}

/// others_picture says an entry of the activity log is of a CAD design's picture somebody else sent up (files.rs writes what
/// an image is for first in its words).
fn others_picture(d: &Document, who: &crate::general::shelf::Who) -> bool {
    gstr(d, "entity") == "images" && gstr(d, "detail").starts_with("cad ") && gstr(d, "act_id") != who.id
}

async fn password_taken(state: &AppState, user_doc: &Document, firm: &str, password: &str) -> bool {
    if firm != gstr(user_doc, "tid") && password_is(state, user_doc, password).await {
        return true;
    }
    for fid in firm_ids(user_doc) {
        if fid == firm { continue; }
        if let Some((co, _)) = state.db.get_doc(&state.db.main_db, "companies", &fid).await.ok().flatten() {
            let h = gstr(&co, "fpw_h");
            if bcrypt_ok(password, &h).await {
                return true;
            }
        }
    }
    false
}

async fn email_free(state: &AppState, email: &str, owner: &Document) -> Result<(), Response> {
    if email == gstr(owner, "email") { return Ok(()); }
    let own_id = gstr(owner, "_id");
    let fids: FxHashSet<String> = firm_ids(owner).into_iter().collect();
    if let Some((u, _)) = state.db.find_one_unique(&state.db.main_db, "users", "email_1", &encode_str_key(email)).await.ok().flatten() {
        if gstr(&u, "_id") != own_id { return Err(fail_resp(409, "That email is already registered")); }
    }
    let co_hits = state.db.query_idx_docs(
        &state.db.main_db, "companies", "email_1_own_1", encode_str_key(email), None, None, false, false, Some(20),
    ).await.unwrap_or_default();
    if co_hits.iter().any(|(d, _)| !fids.contains(&gstr(d, "_id"))) {
        return Err(fail_resp(409, "That email is already registered"));
    }
    Ok(())
}

async fn room_for_firm(state: &AppState, tid: &str, have: usize) -> Result<(), Response> {
    let x = access_for(&state.db, &state.redis, &state.auth, tid).await.map_err(|e| AppErr::Internal(e).into_response("room_for_firm"))?;
    if !x.full && x.max_firms > 0 && have as i32 >= x.max_firms {
        let suf = if x.max_firms == 1 { "y" } else { "ies" };
        return Err(fail_resp(402, &format!("Your plan ({}) runs up to {} compan{suf}. Ask AnnexOne to change your plan.", x.plan, x.max_firms)));
    }
    Ok(())
}

async fn room_for_member(state: &AppState, tid: &str) -> Result<(), Response> {
    let x = access_for(&state.db, &state.redis, &state.auth, tid).await.map_err(|e| AppErr::Internal(e).into_response("room_for_member"))?;
    if x.full || x.max_users <= 0 { return Ok(()); }
    let co = state.db.get_doc(&state.db.main_db, "companies", tid).await.ok().flatten().map(|(d, _)| d);
    let own_id = co.as_ref().map(|d| gstr(d, "own")).unwrap_or_default();
    let owner_doc = if !own_id.is_empty() {
        state.db.get_doc(&state.db.main_db, "users", &own_id).await.ok().flatten().map(|(d, _)| d)
    } else {
        state.db.find_docs_by_tid(&state.db.main_db, "users", tid).await.unwrap_or_default()
            .into_iter().find(|(d, _)| gstr(d, "role") == "owner").map(|(d, _)| d)
    };
    let Some(owner) = owner_doc else { return Ok(()); };
    let mut active_members = 0i32;
    for fid in firm_ids(&owner) {
        let rows = state.db.find_docs_by_tid(&state.db.main_db, "users", &fid).await.unwrap_or_default();
        active_members += rows.iter().filter(|(d, _)| gstr(d, "role") != "owner" && gbool(d, "active")).count() as i32;
    }
    if active_members >= x.max_users {
        let s = if x.max_users == 1 { "" } else { "s" };
        return Err(fail_resp(402, &format!("Your plan ({}) has room for {} team member{s} besides the owner. Ask AnnexOne to change your plan, or turn off someone who left.", x.plan, x.max_users)));
    }
    Ok(())
}

/// metal_names_of lists a company's metals; one that never saved its own has Gold and Silver.
fn metal_names_of(co: &crate::models::Company) -> Vec<String> {
    let names: Vec<String> = co.metals.iter().map(|m| m.name.clone()).filter(|n| !n.is_empty()).collect();
    if names.is_empty() { vec!["Gold".into(), "Silver".into()] } else { names }
}

/// metal_used says whether anything of the company holds a metal: a record in it (a deleted one too), or a party's opening or
/// closing fine or amount. Every list is asked at once for one such record, so none is sent here to be looked through. A list
/// that cannot be asked counts as holding it: a metal is let go only when nothing is known to need it.
async fn metal_used(tid: &str, metal: &str) -> bool {
    let Some(a) = super::live::app() else { return true };
    let mb = metal_to_bson(metal);
    let fine = match metal {
        "Gold" => "fine".to_string(),
        "Silver" => "sfine".to_string(),
        other => format!("fm.{other}"),
    };
    let held = |field: String| doc! { field: { "$nin": [0, Bson::Null] } };
    let any = vec![
        doc! { "c": mb },
        doc! { "cs": mb },
        held(format!("cl_{fine}")),
        held(format!("op_{fine}")),
        held(format!("cl_ax.{metal}")),
        held(format!("op_ax.{metal}")),
    ];
    let lists = ["customers", "products", "racks", "invoices", "retail", "estimates", "orders", "payments", "expenses", "commodities", "employees", "works", "wages"];
    let asked = lists.map(|k| {
        let filter = doc! { "tid": tid, "$or": any.clone() };
        let a = a.clone();
        async move { a.db.collection(k).count_limit(filter, 1).await.unwrap_or(1) > 0 }
    });
    futures::future::join_all(asked).await.into_iter().any(|used| used)
}

/// GET /api/company/metals: the names of the company's metals that something holds. Settings lets the others be renamed or
/// removed; what it saves is checked again (patch_company).
pub async fn company_metals(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let (actor, _, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await { return r; }
    let tid = &actor.tenant_id;
    let names = match crate::auth::load_company(&state.db, &state.auth, tid).await {
        Ok(co) => metal_names_of(&co),
        Err(_) => return fail_resp(503, "Could not read your company. Try again."),
    };
    let used = futures::future::join_all(names.iter().map(|n| metal_used(tid, n))).await;
    let data: Vec<&String> = names.iter().zip(used).filter(|(_, u)| *u).map(|(n, _)| n).collect();
    ok_val(StatusCode::OK, "Metals in use", data)
}
