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
use hmac::{Hmac, Mac};
use p256::ecdsa::signature::Verifier as _;
use p256::ecdsa::{Signature, VerifyingKey};
use p256::pkcs8::DecodePublicKey as _;
use rand_core::{OsRng, RngCore};
use rustc_hash::FxHashSet;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::auth::{
    access_for, authenticate_actor_ex, client_ip, device_of, enforce_csrf,
    enforce_plan, enforce_rate_limit_named, fail_resp, forget_user_cache, load_company,
    load_company_fresh, require_read, require_write, user_sessions_key, AuthedActor,
};
use crate::auth_api::{
    bcrypt_hash_async, bcrypt_verify_async, fail_key, industry_is_gold, secure_cookies, state_of,
    strike, valid_bank_account, valid_gstin, valid_hsn, valid_ifsc, valid_pan, valid_pincode,
    valid_upi, BUSINESS_TYPES,
};
use crate::docdb::{encode_datetime_key, encode_str_key, successor};
use crate::handlers::AppState;
use crate::models::{metal_from_bson, metal_to_bson, Session};
use crate::ops::{
    bson_now_ms, clean_list, new_token, new_uuid, ok_val, send_mail, spawn_audit,
    title_words, valid_day, valid_email, valid_phone, AppErr, MAX_MONEY, MAX_WEIGHT,
};
use crate::records_ext::{bson_dt_rfc, gbool, gdt_ms, gi64, gstr, rework_fine_for_metal, set_i, set_s};
use crate::workforce::ensure_self_employee;

type HmacSha256 = Hmac<Sha256>;

const MAX_FIRMS: usize = 5;
const MAX_CATEGORIES: usize = 200;
const MAX_CATEGORY_NAME: usize = 80;
const MAX_PRIV_DEVICES: usize = 10;
const MAX_PIN_TRIES: i64 = 5;
const PIN_VERSION: i64 = 2;
const PIN_MAX_AGE_SECS: i64 = 60 * 24 * 3600;
const PIN_IDLE_SECS: i64 = 90 * 24 * 3600;
const DELETE_LOCK_IN_SECS: i64 = 15 * 24 * 3600;
const OTP_TTL_SECS: u64 = 600;
const OTP_WAIT_SECS: u64 = 60;
const OTP_DAILY: i64 = 10;
const OTP_ATTEMPTS: i64 = 5;

static PIN_SECRET_CACHE: LazyLock<DashMap<String, (Vec<u8>, String)>> = LazyLock::new(DashMap::new);

const COMMON_PINS: &[&str] = &[
    "112233", "159753", "147258", "258369", "369258", "789456", "456123", "123321",
    "112211", "100200", "102030", "147852", "159357", "963852", "741852", "852963",
    "135790", "246810", "123654", "147369", "159951", "951753", "753951", "110011",
    "001122", "998877", "778899", "123789", "987123", "142536", "102938", "192837",
    "999000", "000999", "123000", "000123", "111222", "222111", "101101", "696969",
    "131313", "520520", "007007", "786786",
];

static OTP_CHECK_SCRIPT: LazyLock<redis::Script> = LazyLock::new(|| {
    redis::Script::new(
        "local h = redis.call('HGET', KEYS[1], 'hash')\n\
         if not h or h == '' then return -1 end\n\
         local tries = redis.call('HINCRBY', KEYS[1], 'tries', 1)\n\
         local maxTries = tonumber(ARGV[2])\n\
         if tries > maxTries then redis.call('DEL', KEYS[1]); return -2 end\n\
         if ARGV[1] ~= '' and h == ARGV[1] then redis.call('DEL', KEYS[1]); return 0 end\n\
         if tries >= maxTries then redis.call('DEL', KEYS[1]); return -2 end\n\
         return 1",
    )
});

// =========================================================================
// Helpers: host check, crypto, OTP, sessions, BSON <-> JSON
// =========================================================================

pub fn bare_host(host: &str) -> String {
    let h = host.split(':').next().unwrap_or(host);
    h.trim_end_matches('.').to_ascii_lowercase()
}

pub fn on_master(state: &AppState, headers: &HeaderMap) -> bool {
    let host = headers.get("host").and_then(|v| v.to_str().ok()).unwrap_or("");
    let want = if state.cfg.domain.is_empty() {
        "master.localhost".to_string()
    } else {
        format!("master.{}", state.cfg.domain)
    };
    bare_host(host) == want
}

pub fn valid_username(u: &str) -> bool {
    (3..=30).contains(&u.len())
        && u.bytes().next().is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && u.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'.' || b == b'-')
}

pub fn valid_password(p: &str) -> bool { (8..=72).contains(&p.len()) }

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

fn hash12(s: &str) -> String {
    let sum = Sha256::digest(s.to_ascii_lowercase().as_bytes());
    hex::encode(&sum[..6])
}

fn otp_key(purpose: &str, email: &str) -> String {
    format!("annexprime:otp:{purpose}:{}", hex::encode(Sha256::digest(email.as_bytes())))
}

fn otp_hash(purpose: &str, email: &str, code: &str) -> String {
    hex::encode(Sha256::digest(format!("{purpose}\0{email}\0{code}").as_bytes()))
}

fn clear_session_cookie(resp: &mut Response, secure: bool) {
    let cookie = if secure {
        "annexprime_session=; Path=/api; Max-Age=0; HttpOnly; Secure; SameSite=Strict"
    } else {
        "annexprime_session=; Path=/api; Max-Age=0; HttpOnly; SameSite=Strict"
    };
    if let Ok(v) = HeaderValue::from_str(cookie) {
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

pub async fn pin_hash_async(secret: Vec<u8>, device: String, company: String, pin: String, salt: Vec<u8>) -> Vec<u8> {
    tokio::task::spawn_blocking(move || pin_hash(&secret, &device, &company, &pin, &salt))
        .await
        .unwrap_or_default()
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

fn parse_device_key(key_b64: &str) -> Option<VerifyingKey> {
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
    let Some((doc, _)) = state.db.get_doc(&state.db.main_ks, "mpins", &pk).await.map_err(|e| AppErr::Internal(e).into_response("pin_check"))? else {
        return Err(fail_resp(404, "This company has no M-Pin on this device. Add it under Settings → Devices."));
    };
    let key_b64 = gstr(&doc, "key");
    if !pin_proof(state, device, &key_b64, purpose, company_id, nonce, sig).await {
        return Err(fail_resp(403, "This browser could not prove it is the device the M-Pin was saved on. Try again; if it keeps failing, use the password and add the M-Pin again."));
    }
    let Ok((secret, kid)) = load_pin_secret(state) else {
        return Err(fail_resp(500, "M-Pin service unavailable"));
    };
    if !pin_live(&doc, &kid) {
        let _ = state.db.delete_doc(&state.db.main_ks, "mpins", &pk).await;
        return Err(fail_resp(410, "This M-Pin expired: M-Pins are changed every 60 days. Sign in with the password, then set a new M-Pin under Settings → Devices."));
    }
    let p_ref = gstr(&doc, "ref");
    let updated = state.db.update_doc_with(&state.db.main_ks, "mpins", &pk, |old| {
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
        let _ = state.db.delete_doc(&state.db.main_ks, "mpins", &pk).await;
        return Err(fail_resp(410, "This M-Pin was removed after too many wrong tries. Use the password."));
    }
    let salt = after.get_binary_generic("salt").map(|b| b.to_vec()).unwrap_or_default();
    let hash = after.get_binary_generic("hash").map(|b| b.to_vec()).unwrap_or_default();
    let computed = pin_hash_async(secret, device.to_string(), company_id.to_string(), pin.to_string(), salt).await;
    if !const_eq(&computed, &hash) {
        let left = MAX_PIN_TRIES - fails;
        if left <= 0 {
            let _ = state.db.delete_doc(&state.db.main_ks, "mpins", &pk).await;
            spawn_audit(&state.db, actor, "removed M-Pin", "users", &actor.user_id, &format!("The M-Pin on {} was removed after {MAX_PIN_TRIES} wrong tries", device_name(&gstr(&after, "agent"))), "POST", "/api/firms/switch", None::<&Value>, Some(&json!({ "mpin": false })));
            return Err(fail_resp(410, &format!("Wrong M-Pin {MAX_PIN_TRIES} times, so it is removed from this device. Use the password.")));
        }
        let word = if left == 1 { "try" } else { "tries" };
        return Err(fail_resp(wrong_status, &format!("Wrong M-Pin. {left} {word} left before it is removed from this device.")));
    }
    let now = bson_now_ms();
    let _ = state.db.update_doc_with(&state.db.main_ks, "mpins", &pk, |old| {
        if gstr(old, "ref") != p_ref { return Ok(None); }
        let mut n = old.clone();
        n.insert("fails", 0i64);
        n.insert("used", now);
        Ok(Some((n, ())))
    }).await;
    Ok(after)
}

async fn send_otp_code(state: &Arc<AppState>, purpose: &str, email: &str) -> Result<String, Response> {
    let key = otp_key(purpose, email);
    let wait_k = format!("{key}:wait");
    if !state.redis.set_nx_ex(&wait_k, "1", OTP_WAIT_SECS).await.unwrap_or(false) {
        return Err(fail_resp(429, "Wait a minute before asking for another code"));
    }
    let day_k = format!("{key}:day");
    if state.redis.incr_rate_limit(&day_k, 24 * 3600).await.unwrap_or(1) > OTP_DAILY {
        return Err(fail_resp(429, "Too many codes for this email today. Try again tomorrow."));
    }
    let code = {
        let mut buf = [0u8; 4];
        OsRng.fill_bytes(&mut buf);
        format!("{:06}", u32::from_be_bytes(buf) % 1_000_000)
    };
    let Some(mut conn) = state.redis.conn() else {
        return Err(fail_resp(503, "Verification service unavailable; try again"));
    };
    let h = otp_hash(purpose, email, &code);
    let mut pipe = redis::pipe();
    pipe.atomic()
        .cmd("DEL").arg(&key).ignore()
        .cmd("HSET").arg(&key).arg("hash").arg(&h).arg("tries").arg(0).ignore()
        .cmd("EXPIRE").arg(&key).arg(OTP_TTL_SECS as i64).ignore();
    let _: () = pipe.query_async(&mut conn).await
        .map_err(|_| fail_resp(503, "Verification service unavailable; try again"))?;

    let what = match purpose {
        "main" => "make a device your main AnnexOne device, the one that signs out your others",
        "delete" => "delete your AnnexOne account",
        "password" => "change your AnnexOne password",
        "firm-new" => "register another company on your AnnexOne account",
        p if p.starts_with("firm-delete:") => "delete a company and all its data from your AnnexOne account",
        _ => "verify your AnnexOne action",
    };
    let st = state.clone();
    let to = email.to_string();
    let subj = format!("Your AnnexOne code: {code}");
    let body = format!("Your code to {what} is {code}.\r\n\r\nIt expires in 10 minutes. If you did not ask for it, ignore this email.\r\n");
    tokio::spawn(async move {
        if send_mail(&st.cfg, &to, &subj, &body).await.is_err() {
            st.redis.del_many(&[key, wait_k]).await;
        }
    });
    Ok(format!("We sent a 6-digit code to {email}. It expires in 10 minutes."))
}

async fn check_otp_code(state: &AppState, purpose: &str, email: &str, code: &str) -> Result<(), Response> {
    let trimmed = code.trim();
    let expected = if trimmed.len() == 6 { otp_hash(purpose, email, trimmed) } else { String::new() };
    let key = otp_key(purpose, email);
    let Some(mut conn) = state.redis.conn() else {
        return Err(fail_resp(503, "Verification service unavailable; try again"));
    };
    let res: i64 = OTP_CHECK_SCRIPT
        .key(&key)
        .arg(&expected)
        .arg(OTP_ATTEMPTS)
        .invoke_async(&mut conn)
        .await
        .map_err(|_| fail_resp(503, "Verification service unavailable; try again"))?;
    match res {
        0 => Ok(()),
        -1 => Err(fail_resp(422, "The code has expired; ask for a new one")),
        -2 => Err(fail_resp(422, "Too many wrong codes; ask for a new one")),
        _ => Err(fail_resp(422, "The code is incorrect")),
    }
}

pub async fn sessions_of(state: &AppState, user_id: &str) -> Result<BTreeMap<String, Session>, AppErr> {
    if state.redis.enabled && state.redis.conn().is_none() {
        return Err(AppErr::Internal(anyhow::anyhow!("Redis unavailable")));
    }
    let skey = user_sessions_key(user_id);
    let keys = state.redis.smembers_str(&skey).await;
    if keys.is_empty() { return Ok(BTreeMap::new()); }
    let vals = state.redis.mget_bytes(&keys).await;
    let mut live = BTreeMap::new();
    let mut ended = Vec::new();
    for (k, v) in keys.into_iter().zip(vals.into_iter()) {
        if let Some(raw) = v {
            if let Ok(s) = serde_json::from_slice::<Session>(&raw) {
                live.insert(k, s);
                continue;
            }
        }
        ended.push(k);
    }
    state.redis.srem_many(&skey, &ended).await;
    Ok(live)
}

async fn end_sessions(state: &AppState, user_id: &str, keep_key: &str) {
    let Ok(map) = sessions_of(state, user_id).await else { return };
    let skey = user_sessions_key(user_id);
    let mut to_del = Vec::new();
    for k in map.keys() {
        if k != keep_key {
            to_del.push(k.clone());
            state.auth.hot_sessions.remove(k);
        }
    }
    state.redis.srem_many(&skey, &to_del).await;
    state.redis.del_many(&to_del).await;
    if keep_key.is_empty() {
        end_printers_for_user(state, user_id).await;
    }
}

async fn end_sessions_in_firm(state: &AppState, user_id: &str, tid: &str, keep_key: &str) {
    let Ok(map) = sessions_of(state, user_id).await else { return };
    let skey = user_sessions_key(user_id);
    let mut to_del = Vec::new();
    for (k, s) in map {
        if k != keep_key && s.tenant_id == tid {
            to_del.push(k.clone());
            state.auth.hot_sessions.remove(&k);
        }
    }
    state.redis.srem_many(&skey, &to_del).await;
    state.redis.del_many(&to_del).await;
}

pub async fn end_printers_for_user(state: &AppState, user_id: &str) {
    let rows = state
        .db
        .query_idx_docs(&state.db.main_ks, "printing_devices", "uid_1", encode_str_key(user_id), None, None, false, false, None)
        .await
        .unwrap_or_default();
    for (d, _) in rows {
        let did = gstr(&d, "_id");
        let tid = gstr(&d, "tid");
        let _ = state.db.update_doc_with(&state.db.main_ks, "printing_devices", &did, |old| {
            let mut n = old.clone();
            n.remove("tok_h");
            Ok(Some((n, ())))
        }).await;
        let chan = format!("annexprime:{}:print:chan:{tid}:{did}", state.cfg.database);
        let payload = json!({ "e": "revoked", "d": { "message": "The account that signed in this computer was signed out everywhere." } }).to_string();
        let _ = state.redis.publish_raw(&chan, &payload).await;
        state.redis.del(&format!("annexprime:{}:print:device:{tid}:{did}", state.cfg.database)).await;
        state.redis.publish_changed(&tid, "printing", "", false);
    }
}

async fn drop_pins(state: &AppState, user_id: &str, keep_dev: &str) {
    let rows = state.db.query_idx_docs(&state.db.main_ks, "mpins", "uid_1_c_at_1", encode_str_key(user_id), None, None, false, false, None).await.unwrap_or_default();
    for (d, _) in rows {
        if !keep_dev.is_empty() && gstr(&d, "dev") == keep_dev { continue; }
        let _ = state.db.delete_doc(&state.db.main_ks, "mpins", &gstr(&d, "_id")).await;
    }
}

async fn drop_pins_in_firm(state: &AppState, tid: &str) {
    let rows = state.db.find_docs_by_tid(&state.db.main_ks, "mpins", tid).await.unwrap_or_default();
    for (d, _) in rows {
        let _ = state.db.delete_doc(&state.db.main_ks, "mpins", &gstr(&d, "_id")).await;
    }
}

async fn save_session_keep_ttl(state: &AppState, key: &str, sess: &Session) -> bool {
    let Ok(data) = serde_json::to_vec(sess) else { return false };
    let Some(mut conn) = state.redis.conn() else { return false };
    let r: Result<Option<String>, _> = redis::cmd("SET").arg(key).arg(data).arg("KEEPTTL").arg("XX").query_async(&mut conn).await;
    if matches!(r, Ok(Some(_))) {
        state.auth.hot_sessions.remove(key);
        return true;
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
    m.insert("active".into(), json!(gbool(d, "active")));
    if gbool(d, "root") { m.insert("root".into(), json!(true)); }
    if gbool(d, "ai_full") { m.insert("aiFull".into(), json!(true)); }
    if gbool(d, "live_rate") { m.insert("liveRate".into(), json!(true)); }
    let st = gi64(d, "st_mb");
    if st != 0 { m.insert("storageMb".into(), json!(st)); }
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
    if gbool(d, "verified") { m.insert("verified".into(), json!(true)); }
    Value::Object(m)
}

fn print_doc_to_json(d: &Document) -> Value {
    let copies: Vec<String> = d.get_array("copies").ok().map(|a| a.iter().filter_map(Bson::as_str).map(String::from).collect()).unwrap_or_default();
    let show: Vec<String> = d.get_array("show").ok().map(|a| a.iter().filter_map(Bson::as_str).map(String::from).collect()).unwrap_or_default();
    let mut m = json!({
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
    if let Ok(st) = d.get_document("stmt") {
        m.as_object_mut().unwrap().insert("statement".into(), json!({
            "pageSize": gstr(st, "size"), "orientation": gstr(st, "orient"),
            "margin": gstr(st, "mrg"), "perPage": gi64(st, "per_pg"), "textSize": gstr(st, "txt"),
        }));
    }
    if let Ok(pgs) = d.get_document("pages") {
        let mut pm = Map::new();
        for (k, v) in pgs {
            if let Some(pd) = v.as_document() {
                let mut pj = Map::new();
                if gbool(pd, "own") { pj.insert("own".into(), json!(true)); }
                for (jk, bk) in [("pageSize", "size"), ("orientation", "orient"), ("signImage", "sign_img"), ("signLabel", "sign_l"), ("accent", "accent"), ("textSize", "txt"), ("margin", "mrg"), ("terms", "terms"), ("footer", "foot"), ("layoutId", "layout"), ("deviceId", "dev"), ("printer", "printer")] {
                    let s = gstr(pd, bk);
                    if !s.is_empty() { pj.insert(jk.into(), json!(s)); }
                }
                if gi64(pd, "per_pg") != 0 { pj.insert("perPage".into(), json!(gi64(pd, "per_pg"))); }
                if gi64(pd, "n") != 0 { pj.insert("prints".into(), json!(gi64(pd, "n"))); }
                if let Ok(c) = pd.get_array("copies") { pj.insert("copies".into(), json!(c.iter().filter_map(Bson::as_str).collect::<Vec<_>>())); }
                if let Ok(sh) = pd.get_array("show") { pj.insert("show".into(), json!(sh.iter().filter_map(Bson::as_str).collect::<Vec<_>>())); }
                pm.insert(k.clone(), Value::Object(pj));
            }
        }
        if !pm.is_empty() { m.as_object_mut().unwrap().insert("pages".into(), Value::Object(pm)); }
    }
    m
}

fn settings_doc_to_json(d: &Document) -> Value {
    let metals: Vec<Value> = d.get_array("metals").ok().map(|a| a.iter().filter_map(Bson::as_document).map(|ms| {
        let mut o = json!({ "name": gstr(ms, "name"), "type": gstr(ms, "type"), "unit": gstr(ms, "unit"), "decimals": gi64(ms, "w_dec") });
        let om = o.as_object_mut().unwrap();
        if !gstr(ms, "qty").is_empty() { om.insert("qty".into(), json!(gstr(ms, "qty"))); }
        for (jk, bk) in [("saleRatePaise", "s_rate"), ("purchaseRatePaise", "p_rate"), ("saleWastageBps", "s_wst"), ("purchaseWastageBps", "p_wst")] {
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
        "rackLowMg": gi64(d, "rl_wt"),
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
    let rows = state.db.query_idx_docs(&state.db.main_ks, "mpins", "dev_1", encode_str_key(device), None, None, false, false, None).await.unwrap_or_default();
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
    let rows = state.db.batch_get_docs(&state.db.main_ks, "companies", &keys).await.unwrap_or_default();
    let mut by_id = BTreeMap::new();
    for (_, raw, _) in rows {
        if let Ok(d) = bson::from_slice::<Document>(&raw) {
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

async fn valid_images(state: &AppState, tid: &str, ids: &[String]) -> Result<(), AppErr> {
    if ids.is_empty() { return Ok(()); }
    let mut uniq = ids.to_vec();
    uniq.sort();
    uniq.dedup();
    if uniq.len() != ids.len() { return Err(AppErr::Biz("An image is missing; upload it again".into())); }
    let keys: Vec<Vec<u8>> = ids.iter().map(|id| encode_str_key(id)).collect();
    let rows = state.db.batch_get_docs(&state.db.files_ks, "images", &keys).await?;
    let cnt = rows.into_iter().filter(|(_, raw, _)| bson::from_slice::<Document>(raw).ok().is_some_and(|d| gstr(&d, "tid") == tid)).count();
    if cnt != ids.len() {
        return Err(AppErr::Biz("An image is missing; upload it again".into()));
    }
    Ok(())
}

async fn password_is(_state: &AppState, user_doc: &Document, password: &str) -> bool {
    bcrypt_verify_async(password.to_string(), gstr(user_doc, "pwd_h")).await
}

async fn taken_check(state: &AppState, username: &str, slug: &str, gstin: &str) -> Result<String, AppErr> {
    if !username.is_empty() {
        let uk = encode_str_key(username);
        if state.db.find_one_unique(&state.db.main_ks, "users", "uname_1", &uk).await?.is_some()
            || state.db.find_one_unique(&state.db.main_ks, "companies", "uname_1", &uk).await?.is_some()
        {
            return Ok("This username is already taken".into());
        }
    }
    if !slug.is_empty() {
        if state.db.find_one_unique(&state.db.main_ks, "companies", "slug_1", &encode_str_key(slug)).await?.is_some() {
            return Ok("This company ID is already taken".into());
        }
    }
    if !gstin.is_empty() {
        if state.db.find_one_unique(&state.db.main_ks, "companies", "gstin_1", &encode_str_key(gstin)).await?.is_some() {
            return Ok("This GSTIN is already registered".into());
        }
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
        state.db.get_doc(&state.db.main_ks, "users", &actor.user_id),
        state.db.get_doc(&state.db.main_ks, "companies", &actor.tenant_id),
        access_for(&state.db, &state.redis, &state.auth, &actor.tenant_id),
    );
    let Some((user_doc, _)) = user_res.ok().flatten() else { return fail_resp(401, "Account unavailable") };
    let Some((co_doc, _)) = co_res.ok().flatten() else { return fail_resp(404, "Company not found") };
    let firms = firm_list_json(&state, &user_doc, &sess).await;
    let access = access_res.ok();
    (
        StatusCode::OK,
        Json(json!({
            "message": "Signed in",
            "user": user_doc_to_json(&user_doc),
            "company": company_doc_to_json(&co_doc),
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
    let img = body.get("image").and_then(Value::as_str).unwrap_or("").trim().to_string();
    if !img.is_empty() {
        if let Err(e) = valid_images(&state, &actor.tenant_id, std::slice::from_ref(&img)).await {
            return e.into_response("save_signature");
        }
    }
    match state.db.update_doc_with(&state.db.main_ks, "users", &actor.user_id, |old| {
        let mut n = old.clone();
        set_s(&mut n, "sign", &img);
        Ok(Some((n, ())))
    }).await {
        Ok(Some((before, after, _))) => {
            spawn_audit(&state.db, &actor, if img.is_empty() { "removed signature" } else { "updated signature" }, "users", &actor.user_id, &actor.name, "PUT", "/api/auth/signature", Some(&user_doc_to_json(&before)), Some(&user_doc_to_json(&after)));
        }
        Ok(None) => return fail_resp(404, "Account not found"),
        Err(e) => return AppErr::Internal(e).into_response("save_signature"),
    }
    forget_user_cache(&state.auth, &state.redis, &state.db, &actor.user_id).await;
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

    // Dispatch matching Go's byPart ordering.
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

const PRINT_PAGES: &[&str] = &[
    "invoice-tax", "invoice", "retail", "delivery", "estimates", "orders",
    "payments", "works", "racks", "products", "statement", "employee",
];
const PRINT_ACCENTS: &[&str] = &["black", "blue", "green", "maroon", "gold", "purple"];
const PRINT_TEXT_SIZES: &[&str] = &["xsmall", "small", "large", "xlarge", "xxlarge"];
const PRINT_PARTS: &[&str] = &[
    "businessType", "companyAddress", "companyPhone", "companyEmail", "companyGstin", "companyPan",
    "partyBusiness", "partyAddress", "partyPhone", "partyEmail", "partyGstin", "hsn", "bags",
    "balance", "notes", "comments", "signature", "amountWords", "upiQr", "slipTouch", "slipRates", "slipReceiver",
];
const PRINT_COPIES: &[&str] = &["Original", "Duplicate", "Triplicate"];

pub(crate) struct CleanedDetails {
    pub name: String,
    pub b_type: String,
    pub email: String,
    pub phone: String,
    pub addr: String,
    pub city: String,
    pub state: String,
    pub pin: String,
    pub gstin: String,
    pub pan: String,
    pub upi: String,
    pub bank: Option<Document>,
}

pub(crate) fn clean_company_details_input(in_v: &Value) -> Result<CleanedDetails, Response> {
    let name = title_words(in_v.get("name").and_then(Value::as_str).unwrap_or(""));
    let b_type = in_v.get("businessType").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let email = in_v.get("email").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
    let phone = in_v.get("phone").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let addr = in_v.get("address").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let city = title_words(in_v.get("city").and_then(Value::as_str).unwrap_or(""));
    let st_raw = title_words(in_v.get("state").and_then(Value::as_str).unwrap_or(""));
    let pin = in_v.get("pincode").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let gstin = in_v.get("gstin").and_then(Value::as_str).unwrap_or("").trim().to_ascii_uppercase();
    let pan = in_v.get("pan").and_then(Value::as_str).unwrap_or("").trim().to_ascii_uppercase();
    let upi = in_v.get("upi").and_then(Value::as_str).unwrap_or("").trim().to_string();

    if !(2..=100).contains(&name.chars().count()) {
        return Err(fail_resp(400, "Business name must be 2–100 characters"));
    }
    if !BUSINESS_TYPES.contains(&b_type.as_str()) {
        return Err(fail_resp(400, "Choose a business type"));
    }
    if !valid_email(&email) {
        return Err(fail_resp(400, "Enter a valid business email"));
    }
    if !valid_phone(&phone) {
        return Err(fail_resp(400, "Enter a valid business phone number"));
    }
    if addr.chars().count() < 5 || addr.chars().count() > 500 {
        return Err(fail_resp(400, "Enter the business address (5–500 characters)"));
    }
    let st_norm = state_of(&st_raw).unwrap_or("");
    if !(2..=80).contains(&city.chars().count()) || st_raw.chars().count() < 2 {
        return Err(fail_resp(400, "Enter the city and state"));
    }
    if st_norm.is_empty() {
        return Err(fail_resp(400, "Choose the state from the list of states"));
    }
    if !valid_pincode(&pin) {
        return Err(fail_resp(400, "Enter a 6-digit PIN code"));
    }
    if !valid_gstin(&gstin) {
        return Err(fail_resp(400, "Enter a valid 15-character GSTIN, or leave it blank"));
    }
    if !valid_pan(&pan) {
        return Err(fail_resp(400, "Enter a valid 10-character PAN, or leave it blank"));
    }
    if !upi.is_empty() && !valid_upi(&upi) {
        return Err(fail_resp(400, "Enter a UPI ID like shop@okaxis, or leave it blank"));
    }
    let bank = if let Some(b) = in_v.get("bank").and_then(Value::as_object) {
        let nm = title_words(b.get("name").and_then(Value::as_str).unwrap_or(""));
        let hl = b.get("holder").and_then(Value::as_str).unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
        let ac = b.get("account").and_then(Value::as_str).unwrap_or("").trim().replace(' ', "");
        let ifsc = b.get("ifsc").and_then(Value::as_str).unwrap_or("").trim().to_ascii_uppercase();
        let br = title_words(b.get("branch").and_then(Value::as_str).unwrap_or(""));
        if nm.is_empty() && hl.is_empty() && ac.is_empty() && ifsc.is_empty() && br.is_empty() {
            None
        } else {
            if nm.chars().count() > 80 || hl.chars().count() > 100 || br.chars().count() > 80 {
                return Err(fail_resp(400, "The bank, account name and branch are up to 80, 100 and 80 characters"));
            }
            if !ac.is_empty() && !valid_bank_account(&ac) {
                return Err(fail_resp(400, "An account number is 6 to 20 digits"));
            }
            if !ifsc.is_empty() && !valid_ifsc(&ifsc) {
                return Err(fail_resp(400, "An IFSC is 11 characters, like SBIN0001234"));
            }
            let mut d = Document::new();
            set_s(&mut d, "name", &nm);
            set_s(&mut d, "holder", &hl);
            set_s(&mut d, "account", &ac);
            set_s(&mut d, "ifsc", &ifsc);
            set_s(&mut d, "branch", &br);
            Some(d)
        }
    } else {
        None
    };
    Ok(CleanedDetails {
        name,
        b_type,
        email,
        phone,
        addr,
        city,
        state: st_norm.to_string(),
        pin,
        gstin,
        pan,
        upi,
        bank,
    })
}

fn clean_print_look_obj(acc_in: &str, txt_in: &str, mrg_in: &str, terms: &str, foot: &str) -> Result<(String, String, String, String, String), Response> {
    let mut acc = acc_in.trim().to_string();
    let mut txt = txt_in.trim().to_string();
    let mut mrg = mrg_in.trim().to_string();
    let t = terms.trim().to_string();
    let f = foot.trim().to_string();
    if acc == "black" { acc.clear(); }
    if txt == "normal" { txt.clear(); }
    if mrg == "normal" { mrg.clear(); }
    if !acc.is_empty() && !PRINT_ACCENTS.contains(&acc.as_str()) {
        return Err(fail_resp(400, "Choose a print colour from the list"));
    }
    if !txt.is_empty() && !PRINT_TEXT_SIZES.contains(&txt.as_str()) {
        return Err(fail_resp(400, "Choose a text size from extra small to huge"));
    }
    if !mrg.is_empty() && mrg != "narrow" && mrg != "wide" {
        return Err(fail_resp(400, "Choose narrow, normal or wide margins"));
    }
    if t.chars().count() > 1500 || t.matches('\n').count() > 15 {
        return Err(fail_resp(400, "Terms and conditions are up to 1500 characters on up to 16 lines"));
    }
    if f.chars().count() > 150 || f.contains(['\r', '\n']) {
        return Err(fail_resp(400, "The footer is one line of up to 150 characters"));
    }
    Ok((acc, txt, mrg, t, f))
}

fn clean_list_unique(arr: Option<&Vec<Value>>, allowed: &[&str]) -> Option<Vec<String>> {
    let mut out = Vec::new();
    if let Some(a) = arr {
        for v in a {
            let s = v.as_str()?;
            if !allowed.contains(&s) || out.iter().any(|x| x == s) {
                return None;
            }
            out.push(s.to_string());
        }
    }
    Some(out)
}

fn valid_metal_name(name: &str) -> bool {
    let b = name.as_bytes();
    (2..=30).contains(&b.len())
        && b[0].is_ascii_alphabetic()
        && b[1..].iter().all(|c| c.is_ascii_alphanumeric() || *c == b' ' || *c == b'-')
}

fn valid_rack_clear(after: i64, unit: &str) -> bool {
    (unit == "months" && matches!(after, 1 | 2 | 6 | 12))
        || (unit == "days" && (1..=3650).contains(&after))
}

async fn update_company_details(state: &AppState, actor: &AuthedActor, in_v: &Value) -> Response {
    let tid = &actor.tenant_id;
    let cd = match clean_company_details_input(in_v) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let ind_in = in_v.get("industry").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
    let Some((before_co_doc, _)) = (match state.db.get_doc(&state.db.main_ks, "companies", tid).await {
        Ok(v) => v,
        Err(e) => return AppErr::Internal(e).into_response("update_company_details"),
    }) else {
        return fail_resp(404, "Company not found");
    };
    let old_email = gstr(&before_co_doc, "email");
    if cd.email != old_email {
        if actor.role != "owner" {
            return fail_resp(422, "Only the company owner can change the business email");
        }
        let Some((owner_doc, _)) = (match state.db.get_doc(&state.db.main_ks, "users", &actor.user_id).await {
            Ok(v) => v,
            Err(e) => return AppErr::Internal(e).into_response("update_company_details_user"),
        }) else {
            return fail_resp(404, "Account not found");
        };
        if let Err(r) = email_free(state, &cd.email, &owner_doc).await {
            return r;
        }
    }
    let old_ind = gstr(&before_co_doc, "ind");
    if !ind_in.is_empty() && ind_in != old_ind {
        let Some(ind_gold) = industry_is_gold(&ind_in) else {
            return fail_resp(400, "Choose what kind of business it is from the list");
        };
        let works_precious = before_co_doc
            .get_document("set")
            .ok()
            .and_then(|st| st.get_array("metals").ok())
            .filter(|a| !a.is_empty())
            .is_none_or(|a| {
                a.iter()
                    .filter_map(Bson::as_document)
                    .any(|m| gstr(m, "type") != "imitation")
            });
        if ind_gold != works_precious {
            let def_m = before_co_doc
                .get_document("set")
                .ok()
                .map(|st| metal_from_bson(&gstr(st, "c")))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Gold".into());
            let msg = if ind_gold {
                format!("Jewellery is for a business that works in gold or silver; this one works in {def_m}")
            } else {
                "This business works in gold or silver, so it stays jewellery".into()
            };
            return fail_resp(422, &msg);
        }
    }

    let mut race_err: Option<&'static str> = None;
    let res = state.db.update_doc_with(&state.db.main_ks, "companies", tid, |old| {
        if gstr(old, "email") != old_email && cd.email != gstr(old, "email") {
            race_err = Some("The business email changed while saving; reload and try again");
            return Ok(None);
        }
        let mut d = old.clone();
        d.insert("name", &cd.name);
        set_s(&mut d, "b_type", &cd.b_type);
        set_s(&mut d, "email", &cd.email);
        set_s(&mut d, "phone", &cd.phone);
        set_s(&mut d, "addr", &cd.addr);
        set_s(&mut d, "city", &cd.city);
        set_s(&mut d, "state", &cd.state);
        set_s(&mut d, "pin", &cd.pin);
        set_s(&mut d, "gstin", &cd.gstin);
        set_s(&mut d, "pan", &cd.pan);
        if !ind_in.is_empty() { d.insert("ind", &ind_in); }
        set_s(&mut d, "upi", &cd.upi);
        if let Some(ref bk) = cd.bank { d.insert("bank", bk.clone()); } else { d.remove("bank"); }
        Ok(Some((d, ())))
    }).await;
    if let Some(msg) = race_err { return fail_resp(409, msg); }
    let Some((before, after, _)) = (match res { Ok(v) => v, Err(e) => return AppErr::from(e).into_response("update_company_details") }) else {
        return fail_resp(404, "Company not found");
    };
    state.auth.hot_companies.remove(tid);
    state.redis.publish_changed(tid, "company", "", false);
    spawn_audit(&state.db, actor, "updated company", "companies", tid, &cd.name, "PATCH", "/api/company", Some(&company_doc_to_json(&before)), Some(&company_doc_to_json(&after)));
    ok_val(StatusCode::OK, "Business details saved", company_doc_to_json(&after))
}

async fn update_company_logo(state: &AppState, actor: &AuthedActor, body: &Value) -> Response {
    let tid = &actor.tenant_id;
    let logo = body.get("logo").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let logo_fit = if logo.is_empty() || body.get("logoFit").is_none_or(Value::is_null) {
        None
    } else if let Some(f) = body.get("logoFit").and_then(Value::as_object) {
        let sz = f.get("size").and_then(Value::as_f64).unwrap_or(0.0);
        let zm = f.get("zoom").and_then(Value::as_f64).unwrap_or(0.0);
        let x = f.get("x").and_then(Value::as_f64).unwrap_or(0.5);
        let y = f.get("y").and_then(Value::as_f64).unwrap_or(0.5);
        let sh = f.get("shape").and_then(Value::as_str).unwrap_or("");
        if !sz.is_finite() || !zm.is_finite() || !x.is_finite() || !y.is_finite() {
            return fail_resp(400, "Invalid logo size");
        }
        if sz != 0.0 && !(10.0..=30.0).contains(&sz) {
            return fail_resp(400, "The logo's height must be 10 to 30 mm");
        }
        if zm != 0.0 && !(1.0..=4.0).contains(&zm) {
            return fail_resp(400, "The logo's zoom must be 1 to 4 times");
        }
        if !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) {
            return fail_resp(400, "Invalid logo position");
        }
        if !matches!(sh, "" | "square" | "wide") {
            return fail_resp(400, "The logo's shape must be its own, square or wide");
        }
        let mut sz_r = (sz * 10.0).round() / 10.0;
        let mut zm_r = (zm * 100.0).round() / 100.0;
        let x_r = (x * 1000.0).round() / 1000.0;
        let y_r = (y * 1000.0).round() / 1000.0;
        if sz_r == 20.0 { sz_r = 0.0; }
        if zm_r == 1.0 { zm_r = 0.0; }
        if sz_r == 0.0 && sh.is_empty() && zm_r == 0.0 && x_r == 0.5 && y_r == 0.5 {
            None
        } else {
            let mut d = Document::new();
            if sz_r != 0.0 { d.insert("size", sz_r); }
            if !sh.is_empty() { d.insert("shape", sh); }
            if zm_r != 0.0 { d.insert("zoom", zm_r); }
            d.insert("x", x_r);
            d.insert("y", y_r);
            Some(d)
        }
    } else {
        return fail_resp(400, "Invalid logo");
    };
    if !logo.is_empty() {
        if let Err(e) = valid_images(state, tid, std::slice::from_ref(&logo)).await {
            return e.into_response("update_logo");
        }
    }
    let res = state.db.update_doc_with(&state.db.main_ks, "companies", tid, |old| {
        let mut d = old.clone();
        if logo.is_empty() { d.remove("logo_img"); d.remove("logo_fit"); } else {
            d.insert("logo_img", &logo);
            if let Some(ref lf) = logo_fit { d.insert("logo_fit", lf.clone()); } else { d.remove("logo_fit"); }
        }
        Ok(Some((d, ())))
    }).await;
    let Some((before, after, _)) = (match res { Ok(v) => v, Err(e) => return AppErr::Internal(e).into_response("update_logo") }) else {
        return fail_resp(404, "Company not found");
    };
    state.auth.hot_companies.remove(tid);
    state.redis.publish_changed(tid, "company", "", false);
    spawn_audit(&state.db, actor, "updated logo", "companies", tid, &gstr(&after, "name"), "PUT", "/api/company/logo", Some(&company_doc_to_json(&before)), Some(&company_doc_to_json(&after)));
    ok_val(StatusCode::OK, if logo.is_empty() { "Logo removed" } else { "Logo saved" }, company_doc_to_json(&after))
}

pub async fn update_company_print(state: &AppState, actor: &AuthedActor, in_v: &Value) -> Response {
    let tid = &actor.tenant_id;
    let page_size = in_v.get("pageSize").and_then(Value::as_str).unwrap_or("");
    let per_page = in_v.get("perPage").and_then(Value::as_i64).unwrap_or(1);
    let mut orient = in_v.get("orientation").and_then(Value::as_str).unwrap_or("").to_string();
    if orient == "portrait" { orient.clear(); }
    if per_page == 2 { orient = "landscape".into(); }
    let sign_l = in_v.get("signLabel").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let Some(copies) = clean_list_unique(in_v.get("copies").and_then(Value::as_array), PRINT_COPIES) else {
        return fail_resp(400, "Choose a page size, portrait or landscape, 1 or 2 copies a sheet, at least one copy and a signature label of up to 60 characters");
    };
    let Some(show) = clean_list_unique(in_v.get("show").and_then(Value::as_array), PRINT_PARTS) else {
        return fail_resp(400, "Choose a page size, portrait or landscape, 1 or 2 copies a sheet, at least one copy and a signature label of up to 60 characters");
    };
    if !matches!(page_size, "A4" | "A5" | "Letter" | "Legal")
        || (!orient.is_empty() && orient != "landscape")
        || !(per_page == 1 || per_page == 2)
        || copies.is_empty()
        || sign_l.chars().count() > 60
    {
        return fail_resp(400, "Choose a page size, portrait or landscape, 1 or 2 copies a sheet, at least one copy and a signature label of up to 60 characters");
    }
    let (acc, txt, mrg, terms, foot) = match clean_print_look_obj(
        in_v.get("accent").and_then(Value::as_str).unwrap_or(""),
        in_v.get("textSize").and_then(Value::as_str).unwrap_or(""),
        in_v.get("margin").and_then(Value::as_str).unwrap_or(""),
        in_v.get("terms").and_then(Value::as_str).unwrap_or(""),
        in_v.get("footer").and_then(Value::as_str).unwrap_or(""),
    ) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let sign_img = in_v.get("signImage").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let legacy_logo = in_v.get("logoImage").and_then(Value::as_str).unwrap_or("").trim().to_string();
    for id in [&sign_img, &legacy_logo] {
        if !id.is_empty() {
            if let Err(e) = valid_images(state, tid, std::slice::from_ref(id)).await {
                return e.into_response("update_print_img");
            }
        }
    }
    let pages_sent = in_v.get("pages").is_some_and(|v| !v.is_null());
    let stmt_sent = in_v.get("statement").is_some_and(|v| !v.is_null());
    let mut pr_doc = doc! { "size": page_size, "per_pg": per_page, "copies": copies, "show": show };
    set_s(&mut pr_doc, "orient", &orient);
    set_s(&mut pr_doc, "sign_img", &sign_img);
    set_s(&mut pr_doc, "sign_l", &sign_l);
    set_s(&mut pr_doc, "accent", &acc);
    set_s(&mut pr_doc, "txt", &txt);
    set_s(&mut pr_doc, "mrg", &mrg);
    set_s(&mut pr_doc, "terms", &terms);
    set_s(&mut pr_doc, "foot", &foot);

    if let Some(st) = in_v.get("statement").and_then(Value::as_object) {
        let s_size = st.get("pageSize").and_then(Value::as_str).unwrap_or("");
        let mut s_orient = st.get("orientation").and_then(Value::as_str).unwrap_or("").to_string();
        if s_orient == "portrait" { s_orient.clear(); }
        let mut s_mrg = st.get("margin").and_then(Value::as_str).unwrap_or("").to_string();
        if s_mrg == "normal" { s_mrg.clear(); }
        let s_per = st.get("perPage").and_then(Value::as_i64).unwrap_or(0);
        if s_per == 2 { s_orient = "landscape".into(); }
        let s_txt = st.get("textSize").and_then(Value::as_str).unwrap_or("");
        if (!s_size.is_empty() && !matches!(s_size, "A4" | "A5" | "Letter" | "Legal"))
            || (!s_orient.is_empty() && s_orient != "landscape")
            || (!s_mrg.is_empty() && s_mrg != "narrow" && s_mrg != "wide")
            || !(0..=2).contains(&s_per)
            || (!s_txt.is_empty() && s_txt != "normal" && !PRINT_TEXT_SIZES.contains(&s_txt))
        {
            return fail_resp(400, "Choose the statements' page size, portrait or landscape, margins, 1 or 2 copies a sheet and a text size");
        }
        let mut sd = Document::new();
        set_s(&mut sd, "size", s_size);
        set_s(&mut sd, "orient", &s_orient);
        set_s(&mut sd, "mrg", &s_mrg);
        if s_txt != "normal" { set_s(&mut sd, "txt", s_txt); }
        if s_per > 0 { sd.insert("per_pg", s_per); }
        if !sd.is_empty() { pr_doc.insert("stmt", sd); }
    }

    if let Some(pgs) = in_v.get("pages").and_then(Value::as_object) {
        let mut pd = Document::new();
        let mut page_imgs = Vec::new();
        let mut page_layouts = Vec::new();
        let mut page_devs: Vec<(String, String)> = Vec::new();
        for (k, v) in pgs {
            if !PRINT_PAGES.contains(&k.as_str()) {
                return fail_resp(400, &format!("Unknown print page {k}"));
            }
            if v.is_null() { continue; }
            let Some(po) = v.as_object() else {
                return fail_resp(400, "Invalid print page settings");
            };
            let prints = po.get("prints").and_then(Value::as_i64).unwrap_or(0);
            if !(0..=99).contains(&prints) {
                return fail_resp(400, "A page prints 1 to 99 times");
            }
            let own = po.get("own").and_then(Value::as_bool).unwrap_or(false);
            let layout_id = po.get("layoutId").and_then(Value::as_str).unwrap_or("").trim().to_string();
            let dev_id = po.get("deviceId").and_then(Value::as_str).unwrap_or("").trim().to_string();
            let printer: String = po.get("printer").and_then(Value::as_str).unwrap_or("").trim().chars().take(200).collect();
            if !layout_id.is_empty() { page_layouts.push(layout_id.clone()); }
            if !dev_id.is_empty() { page_devs.push((dev_id.clone(), printer.clone())); }
            if !own && layout_id.is_empty() && dev_id.is_empty() && prints == 0 {
                continue;
            }
            let mut one = Document::new();
            set_s(&mut one, "layout", &layout_id);
            set_s(&mut one, "dev", &dev_id);
            set_s(&mut one, "printer", &printer);
            if prints > 0 { one.insert("n", prints); }
            if own {
                one.insert("own", true);
                let p_size = po.get("pageSize").and_then(Value::as_str).unwrap_or("");
                let mut p_orient = po.get("orientation").and_then(Value::as_str).unwrap_or("").to_string();
                if p_orient == "portrait" { p_orient.clear(); }
                let p_per = po.get("perPage").and_then(Value::as_i64).unwrap_or(0);
                if p_per == 2 { p_orient = "landscape".into(); }
                let p_sign_l = po.get("signLabel").and_then(Value::as_str).unwrap_or("").trim().to_string();
                let Some(p_copies) = clean_list_unique(po.get("copies").and_then(Value::as_array), PRINT_COPIES) else {
                    return fail_resp(400, "Each page with its own settings needs a page size, portrait or landscape, 1 or 2 copies a sheet, at least one copy and a signature label of up to 60 characters");
                };
                let Some(p_show) = clean_list_unique(po.get("show").and_then(Value::as_array), PRINT_PARTS) else {
                    return fail_resp(400, "Each page with its own settings needs a page size, portrait or landscape, 1 or 2 copies a sheet, at least one copy and a signature label of up to 60 characters");
                };
                if !matches!(p_size, "A4" | "A5" | "Letter" | "Legal")
                    || (!p_orient.is_empty() && p_orient != "landscape")
                    || !(p_per == 1 || p_per == 2)
                    || p_copies.is_empty()
                    || p_sign_l.chars().count() > 60
                {
                    return fail_resp(400, "Each page with its own settings needs a page size, portrait or landscape, 1 or 2 copies a sheet, at least one copy and a signature label of up to 60 characters");
                }
                let (pa, pt, pm, pterms, pfoot) = match clean_print_look_obj(
                    po.get("accent").and_then(Value::as_str).unwrap_or(""),
                    po.get("textSize").and_then(Value::as_str).unwrap_or(""),
                    po.get("margin").and_then(Value::as_str).unwrap_or(""),
                    po.get("terms").and_then(Value::as_str).unwrap_or(""),
                    po.get("footer").and_then(Value::as_str).unwrap_or(""),
                ) {
                    Ok(v) => v,
                    Err(r) => return r,
                };
                let p_sign_img = po.get("signImage").and_then(Value::as_str).unwrap_or("").trim().to_string();
                if !p_sign_img.is_empty() { page_imgs.push(p_sign_img.clone()); }
                one.insert("size", p_size);
                set_s(&mut one, "orient", &p_orient);
                one.insert("per_pg", p_per);
                one.insert("copies", p_copies);
                one.insert("show", p_show);
                set_s(&mut one, "sign_img", &p_sign_img);
                set_s(&mut one, "sign_l", &p_sign_l);
                set_s(&mut one, "accent", &pa);
                set_s(&mut one, "txt", &pt);
                set_s(&mut one, "mrg", &pm);
                set_s(&mut one, "terms", &pterms);
                set_s(&mut one, "foot", &pfoot);
            }
            pd.insert(k.clone(), one);
        }
        page_imgs.sort(); page_imgs.dedup();
        if !page_imgs.is_empty() {
            if let Err(e) = valid_images(state, tid, &page_imgs).await {
                return e.into_response("update_print_page_img");
            }
        }
        for lid in page_layouts {
            if !lid.starts_with("preset-") {
                let Ok(Some((ld, _))) = state.db.get_doc(&state.db.main_ks, "printing_layouts", &lid).await else {
                    return fail_resp(400, "A page names a print layout that is no longer there");
                };
                if gstr(&ld, "tid") != *tid {
                    return fail_resp(400, "A page names a print layout that is no longer there");
                }
            }
        }
        for (did, printer) in page_devs {
            let Ok(Some((dev, _))) = state.db.get_doc(&state.db.main_ks, "printing_devices", &did).await else {
                return fail_resp(400, "A page names a printing computer that is no longer there; choose another");
            };
            if gstr(&dev, "tid") != *tid {
                return fail_resp(400, "A page names a printing computer that is no longer there; choose another");
            }
            if !printer.is_empty() {
                let has_p = dev.get_array("printers").ok().is_some_and(|a| a.iter().filter_map(Bson::as_document).any(|p| gstr(p, "name") == printer));
                if !has_p {
                    return fail_resp(400, &format!("{} has no printer named {printer}", gstr(&dev, "name")));
                }
            }
        }
        if !pd.is_empty() { pr_doc.insert("pages", pd); }
    }

    let res = state.db.update_doc_with(&state.db.main_ks, "companies", tid, |old| {
        let mut d = old.clone();
        let mut p = pr_doc.clone();
        if let Ok(old_p) = old.get_document("print") {
            if !stmt_sent { if let Ok(s) = old_p.get_document("stmt") { p.insert("stmt", s.clone()); } }
            if !pages_sent { if let Ok(pg) = old_p.get_document("pages") { p.insert("pages", pg.clone()); } }
        }
        d.insert("print", p);
        if !legacy_logo.is_empty() { d.insert("logo_img", &legacy_logo); }
        Ok(Some((d, ())))
    }).await;
    let Some((before, after, _)) = (match res { Ok(v) => v, Err(e) => return AppErr::Internal(e).into_response("update_print") }) else {
        return fail_resp(404, "Company not found");
    };
    state.auth.hot_companies.remove(tid);
    state.redis.publish_changed(tid, "company", "", false);
    spawn_audit(&state.db, actor, "updated print settings", "companies", tid, &gstr(&after, "name"), "PATCH", "/api/company", Some(&company_doc_to_json(&before)), Some(&company_doc_to_json(&after)));
    ok_val(StatusCode::OK, "Print settings saved", company_doc_to_json(&after))
}

async fn update_company_print_routes(state: &AppState, actor: &AuthedActor, in_v: &Value) -> Response {
    let tid = &actor.tenant_id;
    let mut rt_doc = Document::new();
    for (jk, bk) in [("invoice", "inv"), ("payment", "pay"), ("statement", "stm"), ("label", "lbl")] {
        let dev_id = in_v.get(jk).and_then(|o| o.get("deviceId")).and_then(Value::as_str).unwrap_or("").trim();
        let printer = in_v.get(jk).and_then(|o| o.get("printer")).and_then(Value::as_str).unwrap_or("").trim();
        if !dev_id.is_empty() {
            let Some((dev, _)) = state.db.get_doc(&state.db.main_ks, "printing_devices", dev_id).await.ok().flatten() else {
                return fail_resp(400, "That printing computer is no longer there; choose another");
            };
            if gstr(&dev, "tid") != *tid { return fail_resp(400, "That printing computer is no longer there; choose another"); }
            if !printer.is_empty() {
                let has_p = dev.get_array("printers").ok().is_some_and(|a| a.iter().filter_map(Bson::as_document).any(|p| gstr(p, "name") == printer));
                if !has_p { return fail_resp(400, &format!("{} has no printer named {printer}", gstr(&dev, "name"))); }
            }
            let mut rd = Document::new();
            set_s(&mut rd, "dev", dev_id);
            set_s(&mut rd, "printer", printer);
            rt_doc.insert(bk, rd);
        }
    }
    let res = state.db.update_doc_with(&state.db.main_ks, "companies", tid, |old| {
        let mut d = old.clone();
        d.insert("p_rt", rt_doc.clone());
        Ok(Some((d, ())))
    }).await;
    let Some((before, after, _)) = (match res { Ok(v) => v, Err(e) => return AppErr::Internal(e).into_response("update_print_routes") }) else {
        return fail_resp(404, "Company not found");
    };
    state.auth.hot_companies.remove(tid);
    state.redis.publish_changed(tid, "company", "", false);
    spawn_audit(&state.db, actor, "updated print routes", "companies", tid, &gstr(&after, "name"), "PATCH", "/api/company", Some(&company_doc_to_json(&before)), Some(&company_doc_to_json(&after)));
    ok_val(StatusCode::OK, "Printing saved", company_doc_to_json(&after))
}

async fn update_company_settings(state: &AppState, actor: &AuthedActor, in_v: &Value) -> Response {
    let tid = &actor.tenant_id;
    let before_co = match load_company_fresh(&state.db, &state.auth, tid).await {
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
    let Some(raw_metals) = in_v.get("metals").and_then(Value::as_array) else {
        return fail_resp(400, "Keep 1 to 20 metals");
    };
    if raw_metals.is_empty() || raw_metals.len() > 20 {
        return fail_resp(400, "Keep 1 to 20 metals");
    }
    let mut metals_bson = Vec::with_capacity(raw_metals.len());
    let mut metal_names: Vec<String> = Vec::with_capacity(raw_metals.len());
    let mut metal_types: Vec<(String, bool)> = Vec::with_capacity(raw_metals.len());
    for m in raw_metals {
        let mut nm = title_words(&m.get("name").and_then(Value::as_str).unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" "));
        let mut m_type = if m.get("type").and_then(Value::as_str).unwrap_or("precious") == "imitation" { "imitation" } else { "precious" };
        if nm.eq_ignore_ascii_case("Gold") {
            nm = "Gold".into();
            m_type = "precious";
        } else if nm.eq_ignore_ascii_case("Silver") {
            nm = "Silver".into();
            m_type = "precious";
        }
        if !valid_metal_name(&nm) {
            return fail_resp(400, "A metal's name is 2–30 letters, digits, spaces or hyphens, starting with a letter");
        }
        if metal_names.iter().any(|x| x.eq_ignore_ascii_case(&nm)) {
            return fail_resp(400, &format!("Two metals are named {nm}"));
        }
        let dec = m.get("decimals").and_then(Value::as_i64).unwrap_or(0);
        if !(0..=3).contains(&dec) {
            return fail_resp(400, "Weights show 0 to 3 decimals");
        }
        let s_rate = m.get("saleRatePaise").and_then(Value::as_i64).unwrap_or(0);
        let p_rate = m.get("purchaseRatePaise").and_then(Value::as_i64).unwrap_or(0);
        let mut s_wst = m.get("saleWastageBps").and_then(Value::as_i64).unwrap_or(0);
        let mut p_wst = m.get("purchaseWastageBps").and_then(Value::as_i64).unwrap_or(0);
        if !(0..=MAX_MONEY).contains(&s_rate) || !(0..=MAX_MONEY).contains(&p_rate) || !(0..=10_000).contains(&s_wst) || !(0..=10_000).contains(&p_wst) {
            return fail_resp(400, &format!("Default rates of {nm} are zero or more, and wastages 0–100%"));
        }
        if m_type == "imitation" {
            s_wst = 0;
            p_wst = 0;
        }
        let unit = if m.get("unit").and_then(Value::as_str) == Some("kg") { "kg" } else { "g" };
        let qty = if m_type == "imitation" && m.get("qty").and_then(Value::as_str) == Some("pcs") { "pcs" } else { "" };
        let mut md = doc! { "name": &nm, "type": m_type };
        set_s(&mut md, "unit", unit);
        set_i(&mut md, "w_dec", dec);
        set_s(&mut md, "qty", qty);
        set_i(&mut md, "s_rate", s_rate);
        set_i(&mut md, "p_rate", p_rate);
        set_i(&mut md, "s_wst", s_wst);
        set_i(&mut md, "p_wst", p_wst);
        metals_bson.push(Bson::Document(md));
        metal_types.push((nm.clone(), m_type == "imitation"));
        metal_names.push(nm);
    }

    let metal = in_v.get("metal").and_then(Value::as_str).unwrap_or("Gold");
    let w_dec = in_v.get("weightDecimals").and_then(Value::as_i64).unwrap_or(3);
    if !metal_names.iter().any(|x| x == metal) || !(0..=3).contains(&w_dec) {
        return fail_resp(400, "Choose a metal from the list, 0 to 3 decimals for weights and up to 5 email addresses");
    }
    let rc_on = in_v.get("rackClear").and_then(Value::as_bool).unwrap_or(false);
    let rc_wt = in_v.get("rackClearMg").and_then(Value::as_i64).unwrap_or(0);
    let rc_n = in_v.get("rackClearAfter").and_then(Value::as_i64).unwrap_or(0);
    let rc_u = in_v.get("rackClearUnit").and_then(Value::as_str).unwrap_or("");
    if rc_on && (!(1..=MAX_WEIGHT).contains(&rc_wt) || !valid_rack_clear(rc_n, rc_u)) {
        return fail_resp(400, "For rack auto-remove, enter a weight above zero and 1, 2, 6 or 12 months, or 1–3650 days");
    }
    let rl_wt = in_v.get("rackLowMg").and_then(Value::as_i64).unwrap_or(0);
    if !(0..=MAX_WEIGHT).contains(&rl_wt) {
        return fail_resp(400, "Enter a low rack weight of zero or more");
    }
    let e_days = in_v.get("workDays").and_then(Value::as_i64).unwrap_or(0);
    let e_mins = in_v.get("workMinutes").and_then(Value::as_i64).unwrap_or(0);
    if !(0..=31).contains(&e_days) || !(0..=24 * 60).contains(&e_mins) || (e_mins > 0 && e_mins < 30) {
        return fail_resp(400, "Working days are 1–31 a month and working hours ½–24 a day");
    }
    let due_on = in_v.get("dueAlert").and_then(Value::as_bool).unwrap_or(false);
    let due_d = in_v.get("dueDays").and_then(Value::as_i64).unwrap_or(0);
    let due_amt = in_v.get("dueMinPaise").and_then(Value::as_i64).unwrap_or(0);
    let due_fine = in_v.get("dueMinFineMg").and_then(Value::as_i64).unwrap_or(0);
    if !(0..=3650).contains(&due_d) || (due_on && due_d < 1) || !(0..=MAX_MONEY).contains(&due_amt) || !(0..=MAX_WEIGHT).contains(&due_fine) {
        return fail_resp(400, "For customer dues, enter 1 to 3650 days and an amount and fine of zero or more");
    }
    let aes_acc = in_v.get("aesAccept").and_then(Value::as_str).unwrap_or("");
    if !matches!(aes_acc, "" | "sign") {
        return fail_resp(400, "Accept received invoices with a click or with a signature");
    }

    let mut st_doc = Document::new();
    set_s(&mut st_doc, "c", metal_to_bson(metal));
    if in_v.get("oneMetal").and_then(Value::as_bool).unwrap_or(false) { st_doc.insert("one_c", true); }
    set_i(&mut st_doc, "w_dec", w_dec);
    if in_v.get("lowStockMail").and_then(Value::as_bool).unwrap_or(false) { st_doc.insert("low_ml", true); }
    if !mail_to.is_empty() { st_doc.insert("ml_to", mail_to); }
    if rc_on { st_doc.insert("rc_on", true); }
    set_i(&mut st_doc, "rc_wt", rc_wt);
    set_i(&mut st_doc, "rc_n", rc_n);
    set_s(&mut st_doc, "rc_u", rc_u);
    set_i(&mut st_doc, "rl_wt", rl_wt);
    if in_v.get("aesSendOff").and_then(Value::as_bool).unwrap_or(false) { st_doc.insert("aes_s_off", true); }
    if in_v.get("aesReceiveOff").and_then(Value::as_bool).unwrap_or(false) { st_doc.insert("aes_r_off", true); }
    set_i(&mut st_doc, "e_days", e_days);
    set_i(&mut st_doc, "e_mins", e_mins);
    if due_on { st_doc.insert("due_on", true); }
    set_i(&mut st_doc, "due_d", due_d);
    set_i(&mut st_doc, "due_amt", due_amt);
    set_i(&mut st_doc, "due_fine", due_fine);
    if in_v.get("dueMail").and_then(Value::as_bool).unwrap_or(false) { st_doc.insert("due_ml", true); }
    if in_v.get("retailNoTax").and_then(Value::as_bool).unwrap_or(false) { st_doc.insert("rt_ntx", true); }
    set_s(&mut st_doc, "aes_acc", aes_acc);
    st_doc.insert("metals", metals_bson);

    if let Some(gst) = in_v.get("gst").and_then(Value::as_object) {
        let scheme = gst.get("scheme").and_then(Value::as_str).unwrap_or("");
        let tax = gst.get("taxBps").and_then(Value::as_i64).unwrap_or(0);
        let hsn = gst.get("hsn").and_then(Value::as_str).unwrap_or("").trim();
        if !matches!(scheme, "" | "composition" | "none") {
            return fail_resp(400, "GST registration is regular, composition or not registered");
        }
        if !(0..=10_000).contains(&tax) || (!hsn.is_empty() && !valid_hsn(hsn)) {
            return fail_resp(400, "The usual GST slab is 0–100%, and the HSN or SAC code 4–8 digits");
        }
        let mut gd = Document::new();
        set_s(&mut gd, "scheme", scheme);
        set_i(&mut gd, "tax", tax);
        set_s(&mut gd, "hsn", hsn);
        if gst.get("itc").and_then(Value::as_bool).unwrap_or(false) { gd.insert("itc", true); }
        if let Some(sl) = gst.get("priceSlab").and_then(Value::as_object) {
            let lim = sl.get("limitPaise").and_then(Value::as_i64).unwrap_or(0);
            let low = sl.get("lowBps").and_then(Value::as_i64).unwrap_or(0);
            let high = sl.get("highBps").and_then(Value::as_i64).unwrap_or(0);
            if !(100..=MAX_MONEY).contains(&lim) || !(0..=10_000).contains(&low) || !(0..=10_000).contains(&high) {
                return fail_resp(400, "The slab by price needs a value a piece above ₹1 and two slabs of 0–100%");
            }
            gd.insert("slab", doc! { "lim": lim, "low": low, "high": high });
        }
        st_doc.insert("gst", gd);
    }

    // Refuse to drop or change type (precious <-> imitation) of any metal with records, balances, or stock.
    let old_metals_list: Vec<(String, String)> = if before_co.metals.is_empty() {
        vec![("Gold".into(), "precious".into()), ("Silver".into(), "precious".into())]
    } else {
        before_co.metals.iter().map(|m| (m.name.clone(), m.kind.clone())).collect()
    };
    for (om_name, om_kind) in &old_metals_list {
        if om_name.is_empty() { continue; }
        let kept_pair = metal_types.iter().find(|(nm, _)| nm == om_name);
        if let Some((_, new_imit)) = kept_pair {
            if *new_imit == (om_kind == "imitation") {
                continue;
            }
        }
        let used = metal_uses(state, tid, om_name).await;
        if used > 0 || before_co.stock_mg(om_name) != 0 {
            if kept_pair.is_some() {
                return fail_resp(409, &format!("{om_name} holds products, documents, balances or metal stock, so it stays {om_kind}"));
            }
            return fail_resp(409, &format!("{om_name} holds products, racks, documents, balances or metal stock, deleted ones too, so it cannot be renamed or removed"));
        }
    }

    let res = state.db.update_doc_with(&state.db.main_ks, "companies", tid, |old| {
        let mut d = old.clone();
        d.insert("set", st_doc.clone());
        Ok(Some((d, ())))
    }).await;
    let Some((before, after, _)) = (match res { Ok(v) => v, Err(e) => return AppErr::Internal(e).into_response("update_settings") }) else {
        return fail_resp(404, "Company not found");
    };
    state.auth.hot_companies.remove(tid);
    let after_co = load_company_fresh(&state.db, &state.auth, tid).await.unwrap_or(before_co.clone());
    let mut reworked = 0usize;
    for nm in metal_names {
        if before_co.known_metal(&nm) && before_co.fine_step(&nm) != after_co.fine_step(&nm) {
            match rework_fine_for_metal(state, actor, &after_co, &nm).await {
                Ok(n) => reworked += n,
                Err(e) => tracing::error!("rework_fine_for_metal {nm} failed: {e:?}"),
            }
        }
    }
    let mut racks_cleared = 0usize;
    if gbool(&st_doc, "rc_on") {
        match crate::bg_jobs::clear_racks_for_company(state, &after).await {
            Ok(n) => racks_cleared = n,
            Err(e) => tracing::error!("clear_racks_for_company {tid} failed: {e:?}"),
        }
    }
    state.redis.publish_changed(tid, "company", "", false);
    if reworked > 0 || racks_cleared > 0 { state.redis.publish_changed(tid, "records", "", true); }
    spawn_audit(&state.db, actor, "updated settings", "companies", tid, &gstr(&after, "name"), "PATCH", "/api/company", Some(&company_doc_to_json(&before)), Some(&company_doc_to_json(&after)));
    let msg = match (reworked > 0, racks_cleared > 0) {
        (true, true) => format!("Settings saved. Fine of open bills, payments and balances is now to the new decimals ({reworked} changed), and {racks_cleared} unused rack line(s) removed"),
        (true, false) => format!("Settings saved. Fine of open bills, payments and balances is now to the new decimals ({reworked} changed)"),
        (false, true) => format!("Settings saved. {racks_cleared} unused rack line(s) removed"),
        (false, false) => "Settings saved".into(),
    };
    ok_val(StatusCode::OK, &msg, company_doc_to_json(&after))
}

async fn save_work_templates(state: &AppState, actor: &AuthedActor, body: &Value) -> Response {
    let tid = &actor.tenant_id;
    let arr = body.get("templates").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
    if arr.len() > 50 { return fail_resp(400, "Up to 50 work templates"); }
    let mut docs = Vec::with_capacity(arr.len());
    let mut ids = Vec::with_capacity(arr.len());
    let mut seen_names: Vec<String> = Vec::with_capacity(arr.len());
    for v in arr {
        let name = title_words(v.get("name").and_then(Value::as_str).unwrap_or(""));
        if !(2..=60).contains(&name.chars().count()) { return fail_resp(400, "A template's name is 2–60 characters"); }
        if seen_names.iter().any(|x| x.eq_ignore_ascii_case(&name)) {
            return fail_resp(400, &format!("Two templates are named {name}"));
        }
        seen_names.push(name.clone());
        let t_raw = match v.get("type").and_then(Value::as_str).unwrap_or("") {
            "multi" => "weight",
            other => other,
        };
        if !matches!(t_raw, "weight" | "piece" | "both" | "diff") {
            return fail_resp(400, &format!("Choose a work type for {name}"));
        }
        let days = v.get("days").and_then(Value::as_i64).unwrap_or(0);
        if !(0..=365).contains(&days) { return fail_resp(400, "A template's days are 1–365"); }
        let raw_id = v.get("id").and_then(Value::as_str).unwrap_or("");
        let id = if uuid::Uuid::parse_str(raw_id).is_ok() { raw_id.to_string() } else { new_uuid() };
        ids.push(id.clone());
        let mut d = doc! { "id": id, "name": name, "type": t_raw };
        set_i(&mut d, "days", days);
        docs.push(Bson::Document(d));
    }
    let res = state.db.update_doc_with(&state.db.main_ks, "companies", tid, |old| {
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
    let Some((before, after, _)) = (match res { Ok(v) => v, Err(e) => return AppErr::Internal(e).into_response("save_work_templates") }) else {
        return fail_resp(404, "Company not found");
    };
    state.auth.hot_companies.remove(tid);
    state.redis.publish_changed(tid, "company", "", false);
    spawn_audit(&state.db, actor, "updated work templates", "companies", tid, &gstr(&after, "name"), "PATCH", "/api/company", Some(&company_doc_to_json(&before)), Some(&company_doc_to_json(&after)));
    ok_val(StatusCode::OK, "Work templates saved", company_doc_to_json(&after))
}

async fn save_process_types(state: &AppState, actor: &AuthedActor, body: &Value) -> Response {
    let tid = &actor.tenant_id;
    let arr = body.get("processTypes").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
    if arr.len() > 100 { return fail_resp(400, "Up to 100 process types"); }
    let mut docs = Vec::with_capacity(arr.len());
    let mut seen_names: Vec<String> = Vec::with_capacity(arr.len());
    let mut tpl_checks: Vec<(String, String)> = Vec::new();
    for v in arr {
        let name = title_words(v.get("name").and_then(Value::as_str).unwrap_or(""));
        if !(2..=60).contains(&name.chars().count()) { return fail_resp(400, "A process type's name is 2–60 characters"); }
        if seen_names.iter().any(|x| x.eq_ignore_ascii_case(&name)) {
            return fail_resp(400, &format!("A process type with this name already exists: {name}"));
        }
        seen_names.push(name.clone());
        let raw_id = v.get("id").and_then(Value::as_str).unwrap_or("");
        let id = if uuid::Uuid::parse_str(raw_id).is_ok() { raw_id.to_string() } else { new_uuid() };
        let mut d = doc! { "id": id, "name": &name };
        let tpl_id = v.get("templateId").and_then(Value::as_str).unwrap_or("").trim();
        if !tpl_id.is_empty() { tpl_checks.push((tpl_id.to_string(), name.clone())); }
        set_s(&mut d, "tpl", tpl_id);
        for (jk, bk, max_v) in [
            ("ratePaise", "rate", MAX_MONEY), ("rateMilli", "rate_m", MAX_MONEY * 1000),
            ("employeeRatePaise", "e_rate", MAX_MONEY), ("employeeRateMilli", "e_rate_m", MAX_MONEY * 1000),
            ("pieceRatePaise", "p_rate", MAX_MONEY), ("pieceRateMilli", "p_rate_m", MAX_MONEY * 1000),
            ("employeePieceRatePaise", "e_p_rate", MAX_MONEY), ("employeePieceRateMilli", "e_p_rate_m", MAX_MONEY * 1000),
        ] {
            let rv = v.get(jk).and_then(Value::as_i64).unwrap_or(0);
            if !(0..=max_v).contains(&rv) {
                return fail_resp(400, &format!("The rates of {name} are outside the supported range"));
            }
            set_i(&mut d, bk, rv);
        }
        docs.push(Bson::Document(d));
    }
    let mut tpl_err: Option<String> = None;
    let res = state.db.update_doc_with(&state.db.main_ks, "companies", tid, |old| {
        for (tpl_id, nm) in &tpl_checks {
            let has_tpl = old.get_array("w_tpl").ok().is_some_and(|a| a.iter().filter_map(Bson::as_document).any(|w| gstr(w, "id") == *tpl_id));
            if !has_tpl {
                tpl_err = Some(format!("Work template for {nm} was removed; choose another"));
                return Ok(None);
            }
        }
        let mut d = old.clone();
        if docs.is_empty() { d.remove("prc_t"); } else { d.insert("prc_t", docs.clone()); }
        Ok(Some((d, ())))
    }).await;
    if let Some(m) = tpl_err { return fail_resp(422, &m); }
    let Some((before, after, _)) = (match res { Ok(v) => v, Err(e) => return AppErr::Internal(e).into_response("save_process_types") }) else {
        return fail_resp(404, "Company not found");
    };
    state.auth.hot_companies.remove(tid);
    state.redis.publish_changed(tid, "company", "", false);
    spawn_audit(&state.db, actor, "updated process types", "companies", tid, &gstr(&after, "name"), "PATCH", "/api/company", Some(&company_doc_to_json(&before)), Some(&company_doc_to_json(&after)));
    ok_val(StatusCode::OK, "Process types saved", company_doc_to_json(&after))
}

const MAX_RANGE_DEPTH: usize = 6;
const MAX_RANGE_GROUPS: usize = 100;
const MAX_RANGE_PRODUCTS: usize = 2000;

fn rg_path(groups: &[Document], g: &Document) -> String {
    let mut parts = vec![gstr(g, "name")];
    let mut cur = g.clone();
    let mut seen = FxHashSet::default();
    seen.insert(gstr(g, "id"));
    for _ in 0..MAX_RANGE_DEPTH * 2 {
        let par = gstr(&cur, "par");
        if par.is_empty() { break; }
        let Some(next) = groups.iter().find(|x| gstr(x, "id") == par) else { break };
        if !seen.insert(gstr(next, "id")) { break; }
        parts.push(gstr(next, "name"));
        cur = next.clone();
    }
    parts.reverse();
    parts.join(" / ")
}

fn rg_nest_products(groups: &mut [Document], at: usize) -> (Vec<(String, usize)>, usize) {
    let g_id = gstr(&groups[at], "id");
    let mut inside_idx = Vec::new();
    let mut stack = vec![(g_id.clone(), 0usize)];
    while let Some((pid, lvl)) = stack.pop() {
        if lvl >= MAX_RANGE_DEPTH * 2 || pid.is_empty() { continue; }
        for (i, x) in groups.iter().enumerate() {
            if gstr(x, "par") == pid && !gstr(x, "id").is_empty() && !inside_idx.contains(&i) {
                inside_idx.push(i);
                stack.push((gstr(x, "id"), lvl + 1));
            }
        }
    }
    let mut below = FxHashSet::default();
    for &i in &inside_idx {
        if let Ok(arr) = groups[i].get_array("pro_ids") {
            for p in arr.iter().filter_map(Bson::as_str) { below.insert(p.to_string()); }
        }
    }
    let mut kept = 0usize;
    let cur_pids: Vec<String> = groups[at].get_array("pro_ids").ok().map(|a| a.iter().filter_map(Bson::as_str).map(String::from).collect()).unwrap_or_default();
    let mut own = Vec::with_capacity(cur_pids.len());
    for pid in cur_pids {
        if below.contains(&pid) {
            kept += 1;
            if let Ok(pm) = groups[at].get_document_mut("p_min") { pm.remove(&pid); }
        } else {
            own.push(pid);
        }
    }
    groups[at].insert("pro_ids", &own);
    let mut above_idx = Vec::new();
    let mut cur = groups[at].clone();
    for _ in 0..MAX_RANGE_DEPTH * 2 {
        let par = gstr(&cur, "par");
        if par.is_empty() { break; }
        let Some(pi) = groups.iter().position(|x| gstr(x, "id") == par) else { break };
        if above_idx.contains(&pi) || gstr(&groups[pi], "id") == g_id { break; }
        above_idx.push(pi);
        cur = groups[pi].clone();
    }
    let own_set: FxHashSet<String> = own.into_iter().collect();
    let snap = groups.to_vec();
    let mut left = Vec::new();
    for pi in above_idx {
        let up_pids: Vec<String> = groups[pi].get_array("pro_ids").ok().map(|a| a.iter().filter_map(Bson::as_str).map(String::from).collect()).unwrap_or_default();
        let mut rest = Vec::with_capacity(up_pids.len());
        let mut removed = 0usize;
        for pid in up_pids {
            if own_set.contains(&pid) {
                removed += 1;
                if let Ok(pm) = groups[pi].get_document_mut("p_min") { pm.remove(&pid); }
            } else {
                rest.push(pid);
            }
        }
        if removed > 0 {
            groups[pi].insert("pro_ids", rest);
            left.push((rg_path(&snap, &snap[pi]), removed));
        }
    }
    (left, kept)
}

async fn save_range_group(state: &AppState, actor: &AuthedActor, body: &Value) -> Response {
    let tid = &actor.tenant_id;
    let drop_id = body.get("dropRangeGroup").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let rg_opt = body.get("rangeGroup").filter(|v| !v.is_null());

    struct ParsedGroup {
        id: String,
        name: String,
        metal_name: String,
        metal_bson: String,
        parent: String,
        min_t: i64,
        max_t: i64,
        min_wt: i64,
        pids: Vec<String>,
        p_min: Document,
    }

    let parsed = if let Some(rg) = rg_opt {
        let name = title_words(rg.get("name").and_then(Value::as_str).unwrap_or(""));
        if !(2..=60).contains(&name.chars().count()) || name.contains('/') {
            return fail_resp(400, "A group's name is 2–60 characters, without /");
        }
        let max_t = rg.get("maxTouchBps").and_then(Value::as_i64).unwrap_or(0);
        let min_t = if max_t == 0 { 0 } else { rg.get("minTouchBps").and_then(Value::as_i64).unwrap_or(0) };
        if max_t != 0 && (min_t < 0 || !(1..=10_000).contains(&max_t) || min_t > max_t) {
            return fail_resp(400, "Enter a touch range from low to high within 0–100%, such as 50 to 60, or none");
        }
        let min_wt = rg.get("minStockMg").and_then(Value::as_i64).unwrap_or(0);
        if !(0..=MAX_WEIGHT).contains(&min_wt) {
            return fail_resp(400, "Enter a valid minimum stock (0 is no alert)");
        }
        let mut pids: Vec<String> = rg.get("productIds").and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
            .unwrap_or_default();
        pids.sort(); pids.dedup();
        if pids.len() > MAX_RANGE_PRODUCTS {
            return fail_resp(400, &format!("Up to {MAX_RANGE_PRODUCTS} products in {name}"));
        }
        let mut p_min = Document::new();
        if let Some(pm) = rg.get("productMins").and_then(Value::as_object) {
            for (k, v) in pm {
                if !pids.contains(k) { continue; }
                let Some(mv) = v.as_i64() else {
                    return fail_resp(400, "Enter a valid minimum stock for each product (0 is no alert)");
                };
                if !(0..=MAX_WEIGHT).contains(&mv) {
                    return fail_resp(400, "Enter a valid minimum stock for each product (0 is no alert)");
                }
                p_min.insert(k.clone(), mv);
            }
        }
        let metal_name = rg.get("metal").and_then(Value::as_str).unwrap_or("Gold").to_string();
        let metal_bson = metal_to_bson(&metal_name).to_string();
        if !pids.is_empty() {
            let keys: Vec<Vec<u8>> = pids.iter().map(|id| encode_str_key(id)).collect();
            let rows = match state.db.batch_get_docs(&state.db.main_ks, "products", &keys).await {
                Ok(r) => r,
                Err(e) => return AppErr::Internal(e).into_response("save_range_group_products"),
            };
            let ok_cnt = rows.into_iter().filter(|(_, raw, _)| {
                bson::from_slice::<Document>(raw).ok().is_some_and(|p| {
                    gstr(&p, "tid") == *tid && gstr(&p, "c") == metal_bson && !gbool(&p, "is_delete")
                })
            }).count();
            if ok_cnt != pids.len() {
                return fail_resp(422, "A chosen product is unavailable or of another metal; reload and try again");
            }
        }
        let raw_id = rg.get("id").and_then(Value::as_str).unwrap_or("").trim().to_string();
        Some(ParsedGroup {
            id: raw_id,
            name,
            metal_name,
            metal_bson,
            parent: rg.get("parent").and_then(Value::as_str).unwrap_or("").trim().to_string(),
            min_t,
            max_t,
            min_wt,
            pids,
            p_min,
        })
    } else if !drop_id.is_empty() {
        None
    } else {
        return fail_resp(400, "Say which range group to save or delete");
    };

    let co_meta = match load_company_fresh(&state.db, &state.auth, tid).await {
        Ok(c) => c,
        Err(e) => return AppErr::Internal(e).into_response("save_range_group_co"),
    };
    if let Some(ref pg) = parsed {
        if !co_meta.known_metal(&pg.metal_name) {
            return fail_resp(422, &format!("Choose a metal of the company for {}", pg.name));
        }
        if co_meta.is_imitation(&pg.metal_name) && pg.max_t != 0 {
            return fail_resp(422, &format!("{} has no touch, so its groups have no touch range", pg.metal_name));
        }
    }

    let mut msg = "Group deleted; its products and stock stay".to_string();
    let mut err_resp: Option<(u16, String)> = None;

    let res = state.db.update_doc_with(&state.db.main_ks, "companies", tid, |old| {
        let mut d = old.clone();
        let mut groups: Vec<Document> = d.get_array("r_grp").ok().map(|a| a.iter().filter_map(Bson::as_document).cloned().collect()).unwrap_or_default();
        if let Some(ref pg) = parsed {
            if !pg.parent.is_empty() {
                let Some(pi) = groups.iter().position(|x| gstr(x, "id") == pg.parent) else {
                    err_resp = Some((422, format!("The group to put {} in was deleted or is of another metal; reload and try again", pg.name)));
                    return Ok(None);
                };
                if gstr(&groups[pi], "c") != pg.metal_bson {
                    err_resp = Some((422, format!("The group to put {} in was deleted or is of another metal; reload and try again", pg.name)));
                    return Ok(None);
                }
                let mut depth = 1usize;
                let mut at = groups[pi].clone();
                loop {
                    if !pg.id.is_empty() && gstr(&at, "id") == pg.id {
                        err_resp = Some((422, format!("{} cannot go inside itself or a group inside it", pg.name)));
                        return Ok(None);
                    }
                    let apar = gstr(&at, "par");
                    let Some(next) = groups.iter().find(|x| !apar.is_empty() && gstr(x, "id") == apar) else {
                        break;
                    };
                    at = next.clone();
                    depth += 1;
                    if depth > MAX_RANGE_DEPTH * 2 { break; }
                }
                let mut below = 0usize;
                if !pg.id.is_empty() {
                    let mut stack = vec![(pg.id.clone(), 0usize)];
                    while let Some((cur_id, lvl)) = stack.pop() {
                        below = below.max(lvl);
                        if lvl < MAX_RANGE_DEPTH * 2 {
                            for x in &groups {
                                if gstr(x, "par") == cur_id && !gstr(x, "id").is_empty() {
                                    stack.push((gstr(x, "id"), lvl + 1));
                                }
                            }
                        }
                    }
                }
                if depth + 1 + below > MAX_RANGE_DEPTH {
                    err_resp = Some((422, format!("Groups go up to {MAX_RANGE_DEPTH} levels deep")));
                    return Ok(None);
                }
            }
            if groups.iter().any(|x| {
                gstr(x, "id") != pg.id
                    && gstr(x, "c") == pg.metal_bson
                    && gstr(x, "par") == pg.parent
                    && gstr(x, "name").eq_ignore_ascii_case(&pg.name)
            }) {
                err_resp = Some((422, format!("Another {} group there is named {}; give this one another name", pg.metal_name, pg.name)));
                return Ok(None);
            }
            let gid = if pg.id.is_empty() { new_uuid() } else { pg.id.clone() };
            let mut gd = doc! { "id": &gid, "name": &pg.name, "c": &pg.metal_bson };
            set_s(&mut gd, "par", &pg.parent);
            if pg.max_t > 0 { set_i(&mut gd, "min_t", pg.min_t); set_i(&mut gd, "max_t", pg.max_t); }
            set_i(&mut gd, "min_wt", pg.min_wt);
            gd.insert("pro_ids", &pg.pids);
            if !pg.p_min.is_empty() { gd.insert("p_min", pg.p_min.clone()); }
            let at = if let Some(pos) = groups.iter().position(|x| !pg.id.is_empty() && gstr(x, "id") == pg.id) {
                groups[pos] = gd;
                pos
            } else {
                if groups.len() >= MAX_RANGE_GROUPS {
                    err_resp = Some((422, format!("Up to {MAX_RANGE_GROUPS} groups")));
                    return Ok(None);
                }
                groups.push(gd);
                groups.len() - 1
            };
            let (left, kept) = rg_nest_products(&mut groups, at);
            let saved_g = &groups[at];
            let range_lbl = if gi64(saved_g, "max_t") > 0 {
                format!("{:.2}–{:.2}%", gi64(saved_g, "min_t") as f64 / 100.0, gi64(saved_g, "max_t") as f64 / 100.0)
            } else {
                "all touches".into()
            };
            let cnt = saved_g.get_array("pro_ids").map(|a| a.len()).unwrap_or(0);
            let plur = if cnt == 1 { "" } else { "s" };
            msg = format!("{} saved: {range_lbl}, {cnt} product{plur}", rg_path(&groups, saved_g));
            for (path, n) in left {
                let p2 = if n == 1 { "" } else { "s" };
                msg.push_str(&format!("; {n} product{p2} moved out of {path}"));
            }
            if kept > 0 {
                let ks = if kept == 1 { "s" } else { "" };
                msg.push_str(&format!("; {kept} already in a group inside it stay{ks} there"));
            }
        } else {
            let Some(pos) = groups.iter().position(|x| gstr(x, "id") == drop_id) else {
                err_resp = Some((422, "This group was already deleted; reload the page".into()));
                return Ok(None);
            };
            let parent = gstr(&groups[pos], "par");
            groups.remove(pos);
            let mut moved = 0usize;
            for g in &mut groups {
                if gstr(g, "par") == drop_id {
                    set_s(g, "par", &parent);
                    moved += 1;
                }
            }
            if moved > 0 {
                let s = if moved == 1 { "" } else { "s" };
                msg.push_str(&format!("; the {moved} group{s} inside it moved up a level"));
            }
        }
        if groups.is_empty() { d.remove("r_grp"); } else { d.insert("r_grp", groups.into_iter().map(Bson::Document).collect::<Vec<_>>()); }
        Ok(Some((d, ())))
    }).await;
    if let Some((code, m)) = err_resp { return fail_resp(code, &m); }
    let Some((before, after, _)) = (match res { Ok(v) => v, Err(e) => return AppErr::Internal(e).into_response("save_range_group") }) else {
        return fail_resp(404, "Company not found");
    };
    state.auth.hot_companies.remove(tid);
    state.redis.publish_changed(tid, "company", "", false);
    spawn_audit(&state.db, actor, "updated range groups", "companies", tid, &gstr(&after, "name"), "PATCH", "/api/company", Some(&company_doc_to_json(&before)), Some(&company_doc_to_json(&after)));
    ok_val(StatusCode::OK, &msg, company_doc_to_json(&after))
}

/// GET /api/categories
pub async fn list_categories(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let (actor, _, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await { return r; }
    let tid = &actor.tenant_id;
    let Ok(co) = load_company(&state.db, &state.auth, tid).await else {
        return ok_val(StatusCode::OK, "0 categories", Vec::<String>::new());
    };
    let saved: Vec<String> = state
        .db
        .get_doc(&state.db.main_ks, "companies", tid)
        .await
        .ok()
        .flatten()
        .map(|(doc, _)| {
            let list: Vec<String> = doc.get_array("cats").ok().map(|a| a.iter().filter_map(Bson::as_str).map(String::from).collect()).unwrap_or_default();
            (gbool(&doc, "cats_set"), list)
        })
        .filter(|(set, list)| *set || !list.is_empty())
        .map(|(_, list)| list)
        .unwrap_or_default();
    let _ = co;
    let list: Vec<String> = if !saved.is_empty() {
        saved
    } else if state.db.get_doc(&state.db.main_ks, "companies", tid).await.ok().flatten().is_some_and(|(d, _)| gbool(&d, "cats_set")) {
        Vec::new()
    } else {
        let mut out = Vec::new();
        if let Ok(rows) = state.db.query_idx_docs(&state.db.main_ks, "products", "tid_1_cat_live", encode_str_key(tid), None, None, false, false, None).await {
            for (p, _) in rows {
                if !gbool(&p, "is_delete") {
                    let c = gstr(&p, "cat").split_whitespace().collect::<Vec<_>>().join(" ");
                    if !c.is_empty() && !out.iter().any(|x: &String| x.eq_ignore_ascii_case(&c)) {
                        out.push(c);
                    }
                }
            }
        }
        out.sort_by_key(|a| a.to_ascii_lowercase());
        out
    };
    ok_val(StatusCode::OK, &format!("{} categories", list.len()), list)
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
            list.push(nm);
        }
    }
    if list.len() > MAX_CATEGORIES { return fail_resp(400, "Keep up to 200 categories"); }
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
    let tid = &actor.tenant_id;
    let now = bson_now_ms();
    let res = state.db.update_doc_with(&state.db.main_ks, "companies", tid, |old| {
        let mut d = old.clone();
        d.insert("cats", list.clone());
        d.insert("cats_set", true);
        d.insert("cats_at", now);
        if colors_doc.is_empty() { d.remove("cat_clr"); } else { d.insert("cat_clr", colors_doc.clone()); }
        Ok(Some((d, ())))
    }).await;
    let Some((before, after, _)) = (match res { Ok(v) => v, Err(e) => return AppErr::Internal(e).into_response("save_categories") }) else {
        return fail_resp(404, "Company not found");
    };
    state.auth.hot_companies.remove(tid);
    state.redis.publish_changed(tid, "company", "", false);
    spawn_audit(&state.db, &actor, "updated categories", "companies", tid, &gstr(&after, "name"), "PUT", "/api/categories", Some(&company_doc_to_json(&before)), Some(&company_doc_to_json(&after)));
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
    if !valid_username(&uname) { return fail_resp(400, "Username must be 3–30 lowercase letters, digits, ., _ or -"); }
    match taken_check(&state, &uname, "", "").await {
        Ok(m) if !m.is_empty() => return fail_resp(409, &m),
        Err(e) => return e.into_response("update_account"),
        _ => {}
    }
    let mut set_err: Option<&'static str> = None;
    let res = state.db.update_doc_with(&state.db.main_ks, "users", &actor.user_id, |old| {
        if !gstr(old, "uname").is_empty() {
            set_err = Some("A username cannot change once it is set");
            return Ok(None);
        }
        let mut n = old.clone(); n.insert("uname", &uname); Ok(Some((n, ())))
    }).await;
    if let Some(m) = set_err { return fail_resp(409, m); }
    let Some((before, after, _)) = (match res { Ok(v) => v, Err(e) => return AppErr::from(e).into_response("update_account") }) else {
        return fail_resp(404, "Account not found");
    };
    if actor.role == "owner" {
        let tid = gstr(&after, "tid");
        if let Err(e) = state.db.update_doc_with(&state.db.main_ks, "companies", &tid, |old| {
            let mut n = old.clone(); n.insert("uname", &uname); Ok(Some((n, ())))
        }).await {
            return AppErr::from(e).into_response("update_account_co");
        }
        state.auth.hot_companies.remove(&tid);
    }
    forget_user_cache(&state.auth, &state.redis, &state.db, &actor.user_id).await;
    spawn_audit(&state.db, &actor, "updated username", "users", &actor.user_id, &uname, "PATCH", "/api/account", Some(&user_doc_to_json(&before)), Some(&user_doc_to_json(&after)));
    ok_val(StatusCode::OK, "Username saved", user_doc_to_json(&after))
}

pub async fn sign_in_safety(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let (actor, _, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await { return r; }
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_ks, "users", &actor.user_id).await.ok().flatten() else {
        return fail_resp(404, "Account not found");
    };
    let mut logins = vec![gstr(&user_doc, "email")];
    if !gstr(&user_doc, "uname").is_empty() { logins.push(gstr(&user_doc, "uname")); }
    let mut wrong = 0i64;
    let mut events = Vec::new();
    for login in &logins {
        let rk = format!("annexprime:risk:login:{}", hash12(login));
        if let Ok(Some(raw)) = state.redis.get_bytes(&rk).await {
            wrong += String::from_utf8_lossy(&raw).trim().parse::<i64>().unwrap_or(0);
        }
        let lh = login_hash(login);
        let rows = state.db.query_idx_docs(&state.db.main_ks, "signins", "lk_1_at_-1", encode_str_key(&lh), None, None, false, false, Some(50)).await.unwrap_or_default();
        for (d, _) in rows { events.push(d); }
    }
    events.sort_by_key(|d| std::cmp::Reverse(gdt_ms(d, "at")));
    events.truncate(50);
    let out: Vec<Value> = events.iter().map(|d| {
        let pick = |a: &str, b: &str| {
            let s = gstr(d, a);
            if s.is_empty() { gstr(d, b) } else { s }
        };
        let reasons: Vec<String> = d.get_array("why")
            .or_else(|_| d.get_array("reasons"))
            .ok()
            .map(|a| a.iter().filter_map(Bson::as_str).map(String::from).collect())
            .unwrap_or_default();
        json!({
            "at": bson_dt_rfc(d, "at").unwrap_or_default(),
            "action": pick("act", "action"), "score": gi64(d, "score"),
            "decision": pick("dec", "decision"), "ip": gstr(d, "ip"),
            "device": pick("dev", "device"), "reasons": reasons,
        })
    }).collect();
    ok_val(StatusCode::OK, &format!("{} sign-in decisions", out.len()), json!({ "events": out, "wrongNow": wrong, "medium": 30, "high": 70, "lockAt": 5 }))
}

pub async fn account_password(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let (actor, sess, sess_key) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "password", 10, 60, &state.redis).await { return r; }
    let current = body.get("current").and_then(Value::as_str).unwrap_or("");
    let new_pw = body.get("password").and_then(Value::as_str).unwrap_or("");
    let code = body.get("code").and_then(Value::as_str).unwrap_or("");
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_ks, "users", &actor.user_id).await.ok().flatten() else {
        return fail_resp(404, "Account not found");
    };
    let main_dev = gstr(&user_doc, "main_dev");
    if !main_dev.is_empty() && sess.device != main_dev {
        return fail_resp(403, "Only your main device can change your password. Reset it by email if you lost that device.");
    }
    if !valid_password(new_pw) {
        return fail_resp(400, "Choose a new password of 8 to 72 characters");
    }
    if new_pw == current {
        return fail_resp(422, "Choose a new password different from the current one");
    }
    if !password_is(&state, &user_doc, current).await {
        return fail_resp(422, "Your current password is not right");
    }
    if password_taken(&state, &user_doc, &gstr(&user_doc, "tid"), new_pw).await {
        return fail_resp(409, "Another company on your account already uses this password. Each company needs its own.");
    }
    if code.trim().is_empty() {
        return match send_otp_code(&state, "password", &actor.email).await {
            Ok(m) => ok_val(StatusCode::OK, &m, Value::Null),
            Err(r) => r,
        };
    }
    if let Err(r) = check_otp_code(&state, "password", &actor.email, code).await { return r; }
    let Some(hash) = bcrypt_hash_async(new_pw.to_string()).await else {
        return fail_resp(500, "Unable to secure password");
    };
    if let Err(e) = state.db.update_doc_with(&state.db.main_ks, "users", &actor.user_id, |old| {
        let mut n = old.clone(); n.insert("pwd_h", &hash); Ok(Some((n, ())))
    }).await {
        return AppErr::Internal(e).into_response("account_password");
    }
    forget_user_cache(&state.auth, &state.redis, &state.db, &actor.user_id).await;
    end_sessions(&state, &actor.user_id, &sess_key).await;
    drop_pins(&state, &actor.user_id, &sess.device).await;
    state.redis.publish_changed(&actor.tenant_id, "devices", "", false);
    spawn_audit(&state.db, &actor, "changed password", "users", &actor.user_id, &actor.name, "POST", "/api/account/password", None::<&Value>, None::<&Value>);
    ok_val(StatusCode::OK, "Password changed. Your other devices are signed out.", Value::Null)
}

pub async fn account_delete(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let (actor, _, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "password", 10, 60, &state.redis).await { return r; }
    if actor.root { return fail_resp(409, "The root account of AnnexOne cannot be deleted"); }
    let pw = body.get("password").and_then(Value::as_str).unwrap_or("");
    let code = body.get("code").and_then(Value::as_str).unwrap_or("");
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_ks, "users", &actor.user_id).await.ok().flatten() else {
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
    let (before_u, after_u) = match state.db.update_doc_with(&state.db.main_ks, "users", &actor.user_id, |old| {
        let mut n = old.clone(); n.insert("del_at", del_bson); Ok(Some((n, ())))
    }).await {
        Ok(Some((b, a, _))) => (b, a),
        Ok(None) => return fail_resp(404, "Account not found"),
        Err(e) => return AppErr::Internal(e).into_response("account_delete"),
    };
    let fids = firm_ids(&user_doc);
    if actor.role == "owner" {
        for fid in &fids {
            if let Err(e) = state.db.update_doc_with(&state.db.main_ks, "companies", fid, |old| {
                let mut n = old.clone(); n.insert("del_at", del_bson); Ok(Some((n, ())))
            }).await {
                return AppErr::Internal(e).into_response("account_delete_firm");
            }
            state.auth.hot_companies.remove(fid);
            if let Ok(members) = state.db.find_docs_by_tid(&state.db.main_ks, "users", fid).await {
                for (m, _) in members {
                    let mid = gstr(&m, "_id");
                    if mid != actor.user_id {
                        end_sessions(&state, &mid, "").await;
                        drop_pins(&state, &mid, "").await;
                        forget_user_cache(&state.auth, &state.redis, &state.db, &mid).await;
                    }
                }
            }
        }
    }
    forget_user_cache(&state.auth, &state.redis, &state.db, &actor.user_id).await;
    end_sessions(&state, &actor.user_id, "").await;
    drop_pins(&state, &actor.user_id, "").await;
    spawn_audit(&state.db, &actor, "requested account deletion", "users", &actor.user_id, &actor.name, "POST", "/api/account/delete", Some(&user_doc_to_json(&before_u)), Some(&user_doc_to_json(&after_u)));
    let when = day_label(del_at);
    let st = state.clone();
    let email = actor.email.clone();
    let name = actor.name.clone();
    let when_c = when.clone();
    tokio::spawn(async move {
        let body_txt = format!("Hello {name},\r\n\r\nYour AnnexOne account is locked and will be permanently deleted on {when_c}.\r\nTo cancel and keep your account, sign in before then and tick Keep my account.\r\n");
        let _ = send_mail(&st.cfg, &email, &format!("Your AnnexOne account will be deleted on {when_c}"), &body_txt).await;
    });
    ok_val(StatusCode::OK, &format!("Your account is locked and will be deleted on {when}. To keep it, sign in before then and tick Keep my account."), json!({ "deleteAt": del_at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true) }))
}

// =========================================================================
// Firms + Privacy
// =========================================================================

pub async fn list_firms(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let (actor, sess, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await { return r; }
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_ks, "users", &actor.user_id).await.ok().flatten() else {
        return fail_resp(404, "Account not found");
    };
    let firms = firm_list_json(&state, &user_doc, &sess).await;
    ok_val(StatusCode::OK, &format!("{} firms", firms.len()), firms)
}

pub async fn switch_firm(State(state): State<Arc<AppState>>, headers: HeaderMap, AxPath(id): AxPath<String>, Json(body): Json<Value>) -> Response {
    let (actor, mut sess, sess_key) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "firm-switch", 30, 60, &state.redis).await { return r; }
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_ks, "users", &actor.user_id).await.ok().flatten() else {
        return fail_resp(404, "Account not found");
    };
    let fids = firm_ids(&user_doc);
    if actor.role != "owner" || !fids.contains(&id) { return fail_resp(404, "This company is not on your account"); }
    if id == sess.tenant_id { return fail_resp(409, "You are already working in this company"); }
    let Some((co_doc, _)) = state.db.get_doc(&state.db.main_ks, "companies", &id).await.ok().flatten() else {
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
            (bcrypt_verify_async(pw.to_string(), fpw).await, format!("That is not the password of {co_name}"))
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
    sess.tenant_id = id.clone();
    if proved { sess.home = true; }
    if !save_session_keep_ttl(&state, &sess_key, &sess).await {
        return fail_resp(503, "Could not switch company; try again");
    }
    let _ = state.db.update_doc_with(&state.db.main_ks, "users", &actor.user_id, |old| {
        let mut n = old.clone(); n.insert("last_tid", &id); Ok(Some((n, ())))
    }).await;
    forget_user_cache(&state.auth, &state.redis, &state.db, &actor.user_id).await;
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
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_ks, "users", &actor.user_id).await.ok().flatten() else {
        return fail_resp(404, "Account not found");
    };
    let main_tid = gstr(&user_doc, "tid");
    let full = sess.home || sess.tenant_id == main_tid;
    if actor.role != "owner" || !firm_ids(&user_doc).contains(&id) || (id != sess.tenant_id && !full) {
        return fail_resp(403, "Only the owner of the account can see this");
    }
    let Some((co, _)) = state.db.get_doc(&state.db.main_ks, "companies", &id).await.ok().flatten() else {
        return fail_resp(404, "Company not found");
    };
    ok_val(StatusCode::OK, &format!("Privacy of {}", gstr(&co, "name")), privacy_of_json(&co, id == main_tid, &sess.device))
}

pub async fn firm_password(State(state): State<Arc<AppState>>, headers: HeaderMap, AxPath(id): AxPath<String>, Json(body): Json<Value>) -> Response {
    let (actor, sess, sess_key) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "password", 10, 60, &state.redis).await { return r; }
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_ks, "users", &actor.user_id).await.ok().flatten() else {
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
    let Some((co, _)) = state.db.get_doc(&state.db.main_ks, "companies", &id).await.ok().flatten() else {
        return fail_resp(404, "Company not found");
    };
    let old_h = gstr(&co, "fpw_h");
    if !old_h.is_empty() && bcrypt_verify_async(new_pw.to_string(), old_h).await {
        return fail_resp(409, &format!("Choose a new password different from the current password of {}", gstr(&co, "name")));
    }
    if password_taken(&state, &user_doc, &id, new_pw).await {
        return fail_resp(409, "Your account or another of its companies has this password. Each company needs its own.");
    }
    let Some(hash) = bcrypt_hash_async(new_pw.to_string()).await else {
        return fail_resp(500, "Could not set the password");
    };
    let res = state.db.update_doc_with(&state.db.main_ks, "companies", &id, |old| {
        let mut n = old.clone(); n.insert("fpw_h", &hash); Ok(Some((n, ())))
    }).await;
    if let Err(e) = res { return AppErr::Internal(e).into_response("firm_password"); }
    end_sessions_in_firm(&state, &actor.user_id, &id, &sess_key).await;
    forget_user_cache(&state.auth, &state.redis, &state.db, &actor.user_id).await;
    state.auth.hot_companies.remove(&id);
    spawn_audit(&state.db, &actor, "changed company password", "companies", &id, &gstr(&co, "name"), "POST", &format!("/api/firms/{id}/password"), None::<&Value>, None::<&Value>);
    let firms = firm_list_json(&state, &user_doc, &sess).await;
    ok_val(StatusCode::OK, &format!("{} opens with its own password now", gstr(&co, "name")), json!({ "firms": firms }))
}

pub async fn firm_privacy_post(State(state): State<Arc<AppState>>, headers: HeaderMap, AxPath(id): AxPath<String>, Json(body): Json<Value>) -> Response {
    let (actor, sess, sess_key) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "password", 10, 60, &state.redis).await { return r; }
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_ks, "users", &actor.user_id).await.ok().flatten() else {
        return fail_resp(404, "Account not found");
    };
    let main_tid = gstr(&user_doc, "tid");
    let full = sess.home || sess.tenant_id == main_tid;
    if actor.role != "owner" || !firm_ids(&user_doc).contains(&id) || (id != sess.tenant_id && !full) {
        return fail_resp(403, "Switch to that company, or to the company you registered, to change this");
    }
    let account = body.get("account").and_then(Value::as_str).unwrap_or("");
    if !password_is(&state, &user_doc, account).await { return fail_resp(422, "Your password is not right"); }
    let priv_on = body.get("private").and_then(Value::as_bool).unwrap_or(false);
    let mode_in = body.get("mode").and_then(Value::as_str).unwrap_or("");
    if !matches!(mode_in, "" | "any" | "selected" | "this") {
        return fail_resp(400, "Choose any device, selected devices or only this device");
    }
    let Some((co, _)) = state.db.get_doc(&state.db.main_ks, "companies", &id).await.ok().flatten() else {
        return fail_resp(404, "Company not found");
    };
    let main = id == main_tid;
    if priv_on && !main && gstr(&co, "fpw_h").is_empty() {
        return fail_resp(409, &format!("Give {} a password of its own first: a private company opens with nothing else", gstr(&co, "name")));
    }
    if !priv_on && gbool(&co, "priv") && sess.tenant_id != id {
        return fail_resp(403, &format!("Sign in to {} to make it open to the company switch again", gstr(&co, "name")));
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
            if sel.len() > MAX_PRIV_DEVICES {
                return fail_resp(400, &format!("Pick at most {MAX_PRIV_DEVICES} devices"));
            }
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
    let res = state.db.update_doc_with(&state.db.main_ks, "companies", &id, |old| {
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
    let Some((before, after, _)) = (match res { Ok(v) => v, Err(e) => return AppErr::Internal(e).into_response("firm_privacy") }) else {
        return fail_resp(404, "Company not found");
    };
    if priv_on {
        drop_pins_in_firm(&state, &id).await;
        let keep = if sess.tenant_id == id && (mode.is_empty() || allowed.contains(&sess.device)) { sess_key.as_str() } else { "" };
        end_sessions_in_firm(&state, &actor.user_id, &id, keep).await;
        if sess.tenant_id == id && keep.is_empty() { state.redis.del(&sess_key).await; }
    }
    state.auth.hot_companies.remove(&id);
    forget_user_cache(&state.auth, &state.redis, &state.db, &actor.user_id).await;
    state.redis.publish_changed(&id, "devices", "", false);
    spawn_audit(&state.db, &actor, "updated privacy", "companies", &id, &gstr(&after, "name"), "POST", &format!("/api/firms/{id}/privacy"), Some(&privacy_of_json(&before, main, &sess.device)), Some(&privacy_of_json(&after, main, &sess.device)));
    let firms = firm_list_json(&state, &user_doc, &sess).await;
    let words = if priv_on { format!("{} is private: it opens only with its password", gstr(&after, "name")) } else { format!("{} is open to the company switch and M-Pins", gstr(&after, "name")) };
    ok_val(StatusCode::OK, &words, json!({ "privacy": privacy_of_json(&after, main, &sess.device), "firms": firms }))
}

pub async fn firm_unblock_device(State(state): State<Arc<AppState>>, headers: HeaderMap, AxPath(id): AxPath<String>, Json(body): Json<Value>) -> Response {
    let (actor, sess, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "password", 10, 60, &state.redis).await { return r; }
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_ks, "users", &actor.user_id).await.ok().flatten() else {
        return fail_resp(404, "Account not found");
    };
    let main_tid = gstr(&user_doc, "tid");
    if actor.role != "owner" || !firm_ids(&user_doc).contains(&id) { return fail_resp(403, "Only the owner can unblock devices"); }
    let account = body.get("account").and_then(Value::as_str).unwrap_or("");
    let r_ref = body.get("ref").and_then(Value::as_str).unwrap_or("").trim();
    if r_ref.is_empty() { return fail_resp(400, "Send your account password and device reference"); }
    if !password_is(&state, &user_doc, account).await { return fail_resp(422, "Your password is not right"); }
    let mut found = false;
    let res = state.db.update_doc_with(&state.db.main_ks, "companies", &id, |old| {
        let mut n = old.clone();
        let orig = n.get_array("block_dev").ok().map(|a| a.len()).unwrap_or(0);
        let nb: Vec<Bson> = n.get_array("block_dev").ok().map(|a| a.iter().filter(|x| x.as_str().is_none_or(|s| dev_ref(s) != r_ref)).cloned().collect()).unwrap_or_default();
        if nb.len() == orig {
            found = false;
            return Ok(None);
        }
        found = true;
        n.insert("block_dev", nb);
        Ok(Some((n, ())))
    }).await;
    let after = match res {
        Ok(Some((_, a, _))) => a,
        Ok(None) if !found => return fail_resp(404, "This device is not blocked"),
        Ok(None) => return fail_resp(404, "Company not found"),
        Err(e) => return AppErr::Internal(e).into_response("firm_unblock"),
    };
    state.auth.hot_companies.remove(&id);
    state.redis.publish_changed(&id, "devices", "", false);
    spawn_audit(&state.db, &actor, "unblocked device", "companies", &id, r_ref, "POST", &format!("/api/firms/{id}/unblock"), None::<&Value>, None::<&Value>);
    ok_val(StatusCode::OK, "Device unblocked", json!({ "privacy": privacy_of_json(&after, id == main_tid, &sess.device) }))
}

pub async fn list_privacy_requests(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let (actor, _, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if actor.role != "owner" { return ok_val(StatusCode::OK, "No pending requests", Vec::<Value>::new()); }
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_ks, "users", &actor.user_id).await.ok().flatten() else {
        return fail_resp(404, "Account not found");
    };
    let mut out = Vec::new();
    for cid in firm_ids(&user_doc) {
        let set_k = format!("priv:reqs:{cid}");
        let ids = state.redis.smembers_str(&set_k).await;
        if ids.is_empty() { continue; }
        let keys: Vec<String> = ids.iter().map(|id| format!("priv:req:{id}")).collect();
        let vals = state.redis.mget_bytes(&keys).await;
        let mut stale = Vec::new();
        for (id, raw_opt) in ids.into_iter().zip(vals.into_iter()) {
            let Some(raw) = raw_opt else {
                stale.push(id);
                continue;
            };
            if let Ok(mut v) = serde_json::from_slice::<Value>(&raw) {
                if v.get("status").and_then(Value::as_str) == Some("pending") {
                    if let Some(o) = v.as_object_mut() { o.remove("secret"); o.remove("deviceId"); }
                    out.push(v);
                }
            }
        }
        state.redis.srem_many(&set_k, &stale).await;
    }
    out.sort_by(|a, b| {
        let at_a = a.get("at").and_then(Value::as_str).unwrap_or("");
        let at_b = b.get("at").and_then(Value::as_str).unwrap_or("");
        at_b.cmp(at_a)
    });
    ok_val(StatusCode::OK, &format!("{} login requests", out.len()), out)
}

pub async fn decide_privacy_request(State(state): State<Arc<AppState>>, headers: HeaderMap, AxPath(id): AxPath<String>, Json(body): Json<Value>) -> Response {
    let (actor, _, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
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
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_ks, "users", &actor.user_id).await.ok().flatten() else {
        return fail_resp(404, "Account not found");
    };
    if !firm_ids(&user_doc).contains(&cid) { return fail_resp(403, "Not allowed for this company"); }
    if req.get("status").and_then(Value::as_str) != Some("pending") { return ok_val(StatusCode::OK, "Already handled", Value::Null); }
    let now = bson_now_ms();
    match state.db.update_doc_with(&state.db.main_ks, "companies", &cid, |old| {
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
    }).await {
        Ok(Some(_)) => {}
        Ok(None) => return fail_resp(404, "Company not found"),
        Err(e) => return AppErr::Internal(e).into_response("decide_privacy_request"),
    }
    if let Some(o) = req.as_object_mut() {
        o.insert("status".into(), json!(if dec == "accept" { "accepted" } else { "blocked" }));
    }
    if let Ok(b) = serde_json::to_vec(&req) { let _ = state.redis.set_bytes_ex(&rk, &b, 300).await; }
    state.redis.srem_str(&format!("priv:reqs:{cid}"), &id).await;
    state.auth.hot_companies.remove(&cid);
    state.redis.publish_changed(&cid, "devices", "", false);
    state.redis.publish_changed(&cid, "priv-requests", "", false);
    spawn_audit(&state.db, &actor, &format!("{dec}ed device"), "companies", &cid, &dev_nm, "POST", &format!("/api/privacy/requests/{id}"), None::<&Value>, None::<&Value>);
    ok_val(StatusCode::OK, &format!("{dev_nm} {}ed", dec), Value::Null)
}

pub async fn create_firm(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let (actor, sess, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "firms", 20, 3600, &state.redis).await { return r; }
    if let Err(r) = enforce_plan(&actor, "firms", &state.db, &state.redis, &state.auth).await { return r; }
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_ks, "users", &actor.user_id).await.ok().flatten() else {
        return fail_resp(404, "Account not found");
    };
    let main_tid = gstr(&user_doc, "tid");
    if actor.role != "owner" { return fail_resp(403, "Only the owner of the account can register another company"); }
    if !(sess.home || sess.tenant_id == main_tid) {
        return fail_resp(403, "Switch to the company you registered (its M-Pin or your account's password) to register another company");
    }
    let cd = match clean_company_details_input(&body) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let uname = body.get("username").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
    let pw = body.get("password").and_then(Value::as_str).unwrap_or("");
    let code = body.get("code").and_then(Value::as_str).unwrap_or("");
    if !valid_username(&uname) { return fail_resp(400, "Username must be 3–30 lowercase letters, digits, ., _ or -"); }
    if !valid_password(pw) { return fail_resp(400, "Give the company a password of 8 to 72 characters"); }
    let setup = match crate::auth_api::build_company_setup(&body, &cd.gstin) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let fids = firm_ids(&user_doc);
    if fids.len() >= MAX_FIRMS { return fail_resp(409, &format!("An account can run up to {MAX_FIRMS} companies")); }
    if let Err(r) = room_for_firm(&state, &actor.tenant_id, fids.len()).await { return r; }
    match taken_check(&state, &uname, "", &cd.gstin).await {
        Ok(m) if !m.is_empty() => return fail_resp(409, &m),
        Err(e) => return e.into_response("create_firm"),
        _ => {}
    }
    if let Err(r) = email_free(&state, &cd.email, &user_doc).await { return r; }
    if password_taken(&state, &user_doc, "", pw).await {
        return fail_resp(409, "Your account or another of its companies has this password. Each company needs its own.");
    }
    if code.trim().is_empty() {
        return match send_otp_code(&state, "firm-new", &actor.email).await {
            Ok(m) => ok_val(StatusCode::OK, &m, Value::Null),
            Err(r) => r,
        };
    }
    if let Err(r) = check_otp_code(&state, "firm-new", &actor.email, code).await { return r; }
    let Some(hash) = bcrypt_hash_async(pw.to_string()).await else {
        return fail_resp(500, "Could not set the password");
    };
    let cid = new_uuid();
    let slug_base: String = cd.name.to_ascii_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect::<String>().trim_matches('-').chars().take(40).collect();
    let slug = format!("{}-{}", if slug_base.len() < 3 { "firm" } else { &slug_base }, &cid[..6]);
    let now = bson_now_ms();
    let cats: Vec<Bson> = setup.categories.iter().map(|s| Bson::String((*s).to_string())).collect();
    let mut co = doc! {
        "_id": &cid, "slug": &slug, "name": &cd.name, "uname": &uname, "cur": "INR",
        "b_type": &cd.b_type, "works_in": &setup.works_in, "ind": setup.ind_key,
        "email": &cd.email, "phone": &cd.phone, "addr": &cd.addr, "city": &cd.city, "state": &cd.state, "pin": &cd.pin,
        "own": &actor.user_id, "fpw_h": &hash, "set": setup.set_doc, "cats": cats, "cats_set": true, "c_at": now,
    };
    set_s(&mut co, "gstin", &cd.gstin);
    set_s(&mut co, "pan", &cd.pan);
    set_s(&mut co, "upi", &cd.upi);
    if let Some(ref bk) = cd.bank { co.insert("bank", bk.clone()); }

    let mut limit_hit = false;
    match state.db.update_doc_with(&state.db.main_ks, "users", &actor.user_id, |old| {
        let mut n = old.clone();
        let mut fs: Vec<Bson> = n.get_array("firms").cloned().unwrap_or_default();
        if fs.len() >= MAX_FIRMS - 1 {
            limit_hit = true;
            return Ok(None);
        }
        fs.push(Bson::String(cid.clone()));
        n.insert("firms", fs);
        Ok(Some((n, ())))
    }).await {
        Ok(Some(_)) => {}
        Ok(None) if limit_hit => return fail_resp(409, &format!("An account can run up to {MAX_FIRMS} companies")),
        Ok(None) => return fail_resp(404, "Account not found"),
        Err(e) => return AppErr::Internal(e).into_response("create_firm_user"),
    }
    if let Err(e) = state.db.insert_doc(&state.db.main_ks, "companies", &cid, &co).await {
        let _ = state.db.update_doc_with(&state.db.main_ks, "users", &actor.user_id, |old| {
            let mut n = old.clone();
            let nf: Vec<Bson> = n.get_array("firms").ok().map(|a| a.iter().filter(|x| x.as_str() != Some(cid.as_str())).cloned().collect()).unwrap_or_default();
            n.insert("firms", nf);
            Ok(Some((n, ())))
        }).await;
        return AppErr::from(e).into_response("create_firm");
    }
    forget_user_cache(&state.auth, &state.redis, &state.db, &actor.user_id).await;
    state.auth.hot_companies.remove(&cid);
    ensure_self_employee(&state, &cid).await;
    let mut logged = co.clone();
    logged.remove("fpw_h");
    spawn_audit(&state.db, &actor, "created firm", "companies", &cid, &format!("{} added to {}'s account, with its own password", cd.name, actor.name), "POST", "/api/firms", None::<&Value>, Some(&company_doc_to_json(&logged)));
    let st = state.clone();
    let uemail = actor.email.clone();
    let co_name = cd.name.clone();
    let uname_c = uname.clone();
    tokio::spawn(async move {
        let subj = format!("{co_name} is on your AnnexOne account");
        let txt = format!("{co_name} (username {uname_c}) was registered on your AnnexOne account today. It opens with its username {uname_c} or your email and its own password.\r\n\r\nIf you did not do this, sign in and change your password at once.\r\n");
        let _ = send_mail(&st.cfg, &uemail, &subj, &txt).await;
    });
    ok_val(StatusCode::CREATED, &format!("{} registered. Switch to it with its own password, add it to this device with an M-Pin under Settings → Devices, or sign in directly with {uname} or your email.", cd.name), company_doc_to_json(&co))
}

pub async fn delete_firm(State(state): State<Arc<AppState>>, headers: HeaderMap, AxPath(id): AxPath<String>, Json(body): Json<Value>) -> Response {
    let (actor, sess, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "password", 10, 60, &state.redis).await { return r; }
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_ks, "users", &actor.user_id).await.ok().flatten() else {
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
    let Some((co, _)) = state.db.get_doc(&state.db.main_ks, "companies", &id).await.ok().flatten() else {
        return fail_resp(404, "Company not found");
    };
    let now = bson_now_ms();
    if let Err(e) = state.db.update_doc_with(&state.db.main_ks, "users", &actor.user_id, |old| {
        let mut n = old.clone();
        let nf: Vec<Bson> = n.get_array("firms").ok().map(|a| a.iter().filter(|x| x.as_str() != Some(id.as_str())).cloned().collect()).unwrap_or_default();
        n.insert("firms", nf);
        if gstr(&n, "last_tid") == id { n.remove("last_tid"); }
        Ok(Some((n, ())))
    }).await {
        return AppErr::Internal(e).into_response("delete_firm_user");
    }
    if let Err(e) = state.db.update_doc_with(&state.db.main_ks, "companies", &id, |old| {
        let mut n = old.clone(); n.insert("del_at", now); Ok(Some((n, ())))
    }).await {
        return AppErr::Internal(e).into_response("delete_firm");
    }
    end_sessions_in_firm(&state, &actor.user_id, &id, "").await;
    drop_pins_in_firm(&state, &id).await;
    if let Ok(members) = state.db.find_docs_by_tid(&state.db.main_ks, "users", &id).await {
        for (m, _) in members {
            let mid = gstr(&m, "_id");
            if mid != actor.user_id {
                end_sessions(&state, &mid, "").await;
                drop_pins(&state, &mid, "").await;
                forget_user_cache(&state.auth, &state.redis, &state.db, &mid).await;
            }
        }
    }
    forget_user_cache(&state.auth, &state.redis, &state.db, &actor.user_id).await;
    state.auth.hot_companies.remove(&id);
    let co_name = gstr(&co, "name");
    spawn_audit(&state.db, &actor, "deleted firm", "companies", &id, &co_name, "POST", &format!("/api/firms/{id}/delete"), Some(&company_doc_to_json(&co)), None::<&Value>);
    let st = state.clone();
    let uemail = actor.email.clone();
    let co_nm = co_name.clone();
    tokio::spawn(async move {
        let subj = format!("{co_nm} was deleted from your AnnexOne account");
        let txt = format!("{co_nm} and its data were removed from your AnnexOne account.\r\n");
        let _ = send_mail(&st.cfg, &uemail, &subj, &txt).await;
    });
    ok_val(StatusCode::OK, &format!("{co_name} is deleted with all its data"), Value::Null)
}

// =========================================================================
// Devices & M-Pins (/api/devices*)
// =========================================================================

pub async fn list_devices(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let (actor, sess, mine_key) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await { return r; }
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_ks, "users", &actor.user_id).await.ok().flatten() else {
        return fail_resp(404, "Account not found");
    };
    let sessions = match sessions_of(&state, &actor.user_id).await {
        Ok(s) => s,
        Err(_) => return fail_resp(503, "Could not load signed-in devices; try again"),
    };
    let companies = firm_companies(&state, &user_doc).await;
    let mut co_names = BTreeMap::new();
    for c in &companies { co_names.insert(gstr(c, "_id"), gstr(c, "name")); }
    let kid = load_pin_secret(&state).map(|(_, k)| k).unwrap_or_default();
    let pin_rows = state.db.query_idx_docs(&state.db.main_ks, "mpins", "uid_1_c_at_1", encode_str_key(&actor.user_id), None, None, false, false, None).await.unwrap_or_default();
    let mut pins_by_dev: BTreeMap<String, Vec<Document>> = BTreeMap::new();
    for (p, _) in pin_rows {
        if !kid.is_empty() && pin_live(&p, &kid) {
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
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_ks, "users", &actor.user_id).await.ok().flatten() else {
        return fail_resp(404, "Account not found");
    };
    let key = format!("annexprime:session:{id}");
    let sessions = match sessions_of(&state, &actor.user_id).await {
        Ok(s) => s,
        Err(_) => return fail_resp(503, "Could not sign out device; try again"),
    };
    let Some(target) = sessions.get(&key) else { return fail_resp(404, "This device is already signed out") };
    let main_dev = gstr(&user_doc, "main_dev");
    if key != mine && !main_dev.is_empty() && sess.device != main_dev {
        return fail_resp(403, "Only your main device can sign out your other devices");
    }
    if let Some(mut conn) = state.redis.conn() {
        let r: Result<i64, _> = redis::cmd("DEL").arg(&key).query_async(&mut conn).await;
        if r.is_err() {
            return fail_resp(503, "Could not sign out device; try again");
        }
    } else if state.redis.enabled {
        return fail_resp(503, "Could not sign out device; try again");
    }
    state.auth.hot_sessions.remove(&key);
    state.redis.srem_str(&user_sessions_key(&actor.user_id), &key).await;
    if !target.device.is_empty() && target.device != sess.device {
        let rows = state.db.query_idx_docs(&state.db.main_ks, "mpins", "dev_1", encode_str_key(&target.device), None, None, false, false, None).await.unwrap_or_default();
        for (p, _) in rows {
            if gstr(&p, "uid") == actor.user_id { let _ = state.db.delete_doc(&state.db.main_ks, "mpins", &gstr(&p, "_id")).await; }
        }
    }
    let dev_nm = device_name(&target.agent);
    for fid in firm_ids(&user_doc) { state.redis.publish_changed(&fid, "devices", "", false); }
    spawn_audit(&state.db, &actor, "signed out device", "users", &actor.user_id, &dev_nm, "DELETE", &format!("/api/devices/{id}"), None::<&Value>, None::<&Value>);
    let mut resp = ok_val(StatusCode::OK, &format!("{dev_nm} signed out"), Value::Null);
    if key == mine { clear_session_cookie(&mut resp, secure_cookies(&state.cfg)); }
    resp
}

pub async fn sign_out_all(State(state): State<Arc<AppState>>, headers: HeaderMap, body: Option<Json<Value>>) -> Response {
    let (actor, sess, mine) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "sign-out-all", 10, 60, &state.redis).await { return r; }
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_ks, "users", &actor.user_id).await.ok().flatten() else {
        return fail_resp(404, "Account not found");
    };
    let main_dev = gstr(&user_doc, "main_dev");
    if !main_dev.is_empty() && sess.device != main_dev {
        return fail_resp(403, "Only your main device can sign out your other devices");
    }
    let keep_this = body.and_then(|Json(v)| v.get("keepThis").and_then(Value::as_bool)).unwrap_or(false);
    let sessions = match sessions_of(&state, &actor.user_id).await {
        Ok(s) => s,
        Err(_) => return fail_resp(503, "Could not sign out devices; try again"),
    };
    let keep = if keep_this { mine.as_str() } else { "" };
    if keep_this { end_printers_for_user(&state, &actor.user_id).await; }
    end_sessions(&state, &actor.user_id, keep).await;
    drop_pins(&state, &actor.user_id, if keep_this { &sess.device } else { "" }).await;
    let others = if keep_this && sessions.contains_key(&mine) { sessions.len().saturating_sub(1) } else { sessions.len() };
    for fid in firm_ids(&user_doc) { state.redis.publish_changed(&fid, "devices", "", false); }
    spawn_audit(&state.db, &actor, "signed out devices", "users", &actor.user_id, &format!("{others} device(s)"), "POST", "/api/devices/sign-out-all", None::<&Value>, Some(&json!({ "keepThis": keep_this, "count": others })));
    let st = state.clone();
    let email = actor.email.clone();
    let name = actor.name.clone();
    tokio::spawn(async move {
        let txt = if keep_this {
            format!("Hello {name},\r\n\r\nYou signed out of {others} other device(s) on your AnnexOne account.\r\n")
        } else {
            format!("Hello {name},\r\n\r\nYou signed out of every device on your AnnexOne account.\r\n")
        };
        let _ = send_mail(&st.cfg, &email, "Devices signed out on AnnexOne", &txt).await;
    });
    let mut resp = if keep_this {
        ok_val(StatusCode::OK, &format!("Signed out of {others} other device(s)"), json!({ "signedOut": others, "keptThis": true }))
    } else {
        ok_val(StatusCode::OK, "Signed out of every device", json!({ "signedOut": others, "keptThis": false }))
    };
    if !keep_this { clear_session_cookie(&mut resp, secure_cookies(&state.cfg)); }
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
    if let Err(e) = state.db.update_doc_with(&state.db.main_ks, "users", &actor.user_id, |old| {
        let mut n = old.clone(); n.insert("main_dev", &sess.device); Ok(Some((n, ())))
    }).await {
        return AppErr::Internal(e).into_response("set_main_device");
    }
    forget_user_cache(&state.auth, &state.redis, &state.db, &actor.user_id).await;
    let dev_nm = device_name(&sess.agent);
    spawn_audit(&state.db, &actor, "set main device", "users", &actor.user_id, &dev_nm, "POST", "/api/devices/main", None::<&Value>, None::<&Value>);
    ok_val(StatusCode::OK, &format!("{dev_nm} is now your main device"), Value::Null)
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
    let fk = fail_key(&client_ip(&headers), &format!("pin:{}", actor.user_id));
    let cur_fails = state.redis.get_bytes(&fk).await.ok().flatten().and_then(|b| String::from_utf8_lossy(&b).trim().parse::<i64>().ok()).unwrap_or(0);
    if cur_fails >= 5 { return fail_resp(429, "Too many wrong passwords. Try again in 15 minutes."); }
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_ks, "users", &actor.user_id).await.ok().flatten() else {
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
    if !password_is(&state, &user_doc, pw).await {
        let _ = state.redis.incr_rate_limit(&fk, 15 * 60).await;
        return fail_resp(422, "Your account's password is not right");
    }
    state.redis.del(&fk).await;
    if !pin_proof(&state, &sess.device, key_b64, "save", &comps.join(","), nonce, sig).await {
        strike(&state, &headers, 25, "invalid device key proof saving M-Pin").await;
        return fail_resp(403, "This browser could not prove it holds its device key. Reload the page and try again.");
    }
    let Ok((secret, kid)) = load_pin_secret(&state) else { return fail_resp(500, "Unable to secure the M-Pin") };
    // Prune stale expired/rotated pins or pins bound to another user or browser key on this device.
    let dev_rows = state.db.query_idx_docs(&state.db.main_ks, "mpins", "dev_1", encode_str_key(&sess.device), None, None, false, false, None).await.unwrap_or_default();
    let mut existing_live = Vec::new();
    for (p, _) in dev_rows {
        if gstr(&p, "uid") != actor.user_id || gstr(&p, "key") != key_b64 || !pin_live(&p, &kid) {
            let _ = state.db.delete_doc(&state.db.main_ks, "mpins", &gstr(&p, "_id")).await;
            continue;
        }
        existing_live.push(p);
    }
    for p_co in &picked {
        let cid = gstr(p_co, "_id");
        let co_nm = gstr(p_co, "name");
        let mut same_firm = false;
        let futs: Vec<_> = existing_live.iter()
            .map(|op| {
                let is_this = gstr(op, "tid") == cid;
                let sec = secret.clone();
                let dev = sess.device.clone();
                let ocid = gstr(op, "tid");
                let pin_s = pin.to_string();
                let salt = op.get_binary_generic("salt").map(|b| b.to_vec()).unwrap_or_default();
                let hash = op.get_binary_generic("hash").map(|b| b.to_vec()).unwrap_or_default();
                async move {
                    let h = pin_hash_async(sec, dev, ocid, pin_s, salt).await;
                    (is_this, const_eq(&h, &hash))
                }
            })
            .collect();
        for (is_this, matched) in futures::future::join_all(futs).await {
            if matched {
                if is_this {
                    same_firm = true;
                } else {
                    return fail_resp(409, "Another company on this device already uses this M-Pin. Each company needs its own.");
                }
            }
        }
        if same_firm {
            return fail_resp(400, &format!("Choose a new M-Pin: that is the M-Pin {co_nm} has now on this device"));
        }
    }
    let now = bson_now_ms();
    let mut names = Vec::new();
    let agent: String = actor.ua.chars().take(300).collect();
    for p_co in &picked {
        let cid = gstr(p_co, "_id");
        let pk = format!("{}:{cid}", sess.device);
        let mut salt = [0u8; 16];
        OsRng.fill_bytes(&mut salt);
        let h = pin_hash_async(secret.clone(), sess.device.clone(), cid.clone(), pin.to_string(), salt.to_vec()).await;
        let pdoc = doc! {
            "_id": &pk, "dev": &sess.device, "ref": new_uuid(), "uid": &actor.user_id, "tid": &cid,
            "key": key_b64, "hash": bson::Binary { subtype: bson::spec::BinarySubtype::Generic, bytes: h },
            "salt": bson::Binary { subtype: bson::spec::BinarySubtype::Generic, bytes: salt.to_vec() },
            "kid": &kid, "v": PIN_VERSION, "agent": &agent, "ip": &actor.ip, "c_at": now,
        };
        let _ = state.db.delete_doc(&state.db.main_ks, "mpins", &pk).await;
        if let Err(e) = state.db.insert_doc(&state.db.main_ks, "mpins", &pk, &pdoc).await {
            return AppErr::from(e).into_response("set_pin");
        }
        names.push(gstr(p_co, "name"));
    }
    state.redis.publish_changed(&actor.tenant_id, "devices", "", false);
    let dev_nm = device_name(&sess.agent);
    let joined = names.join(", ");
    spawn_audit(&state.db, &actor, "saved M-Pin", "users", &actor.user_id, &format!("{dev_nm}: {joined}"), "POST", "/api/devices/mpin", None::<&Value>, None::<&Value>);
    let st = state.clone();
    let email = actor.email.clone();
    let joined_c = joined.clone();
    tokio::spawn(async move {
        let txt = format!("An M-Pin was saved on {dev_nm} for {joined_c}.\r\n\r\nIf this was not you, remove it under Settings → Devices right away.\r\n");
        let _ = send_mail(&st.cfg, &email, "New M-Pin saved on AnnexOne", &txt).await;
    });
    ok_val(StatusCode::OK, &format!("M-Pin saved on this device for {joined}"), Value::Null)
}

pub async fn remove_pin(State(state): State<Arc<AppState>>, headers: HeaderMap, AxPath(p_ref): AxPath<String>) -> Response {
    let (actor, sess, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::DELETE, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "pin-remove", 20, 60, &state.redis).await { return r; }
    let rows = state.db.query_idx_docs(&state.db.main_ks, "mpins", "ref_1_uid_1", encode_str_key(&p_ref), Some(encode_str_key(&actor.user_id)), successor(&encode_str_key(&actor.user_id)), false, false, Some(1)).await.unwrap_or_default();
    let Some((p, _)) = rows.into_iter().next() else { return fail_resp(404, "This M-Pin is already removed") };
    let Some((user_doc, _)) = state.db.get_doc(&state.db.main_ks, "users", &actor.user_id).await.ok().flatten() else {
        return fail_resp(404, "Account not found");
    };
    let main_dev = gstr(&user_doc, "main_dev");
    if gstr(&p, "dev") != sess.device && !main_dev.is_empty() && sess.device != main_dev {
        return fail_resp(403, "Only your main device can remove the M-Pin of another device");
    }
    if let Err(e) = state.db.delete_doc(&state.db.main_ks, "mpins", &gstr(&p, "_id")).await {
        return AppErr::Internal(e).into_response("remove_pin");
    }
    let dev_nm = device_name(&gstr(&p, "agent"));
    state.redis.publish_changed(&actor.tenant_id, "devices", "", false);
    spawn_audit(&state.db, &actor, "removed M-Pin", "users", &actor.user_id, &dev_nm, "DELETE", &format!("/api/devices/mpin/{p_ref}"), None::<&Value>, None::<&Value>);
    ok_val(StatusCode::OK, &format!("Removed from {dev_nm}"), Value::Null)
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
    let limit = q.limit.unwrap_or(crate::records_ext::DEFAULT_LIST_LIMIT).clamp(1, crate::records_ext::MAX_LIST_LIMIT) as usize;
    let tid = &actor.tenant_id;
    let (rows, firms_rows) = tokio::join!(
        state.db.find_docs_by_tid(&state.db.main_ks, "users", tid),
        state.db.query_idx_docs(&state.db.main_ks, "users", "firms_1", encode_str_key(tid), None, None, false, false, None),
    );
    let mut seen = FxHashSet::default();
    let mut all = Vec::new();
    for (d, _) in rows.unwrap_or_default().into_iter().chain(firms_rows.unwrap_or_default().into_iter()) {
        if seen.insert(gstr(&d, "_id")) { all.push(d); }
    }
    all.sort_by_key(|d| gdt_ms(d, "c_at"));
    all.truncate(limit);
    let data: Vec<Value> = all.iter().map(user_doc_to_json).collect();
    ok_val(StatusCode::OK, &format!("{} team members", data.len()), data)
}

pub async fn create_team_user(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let (actor, _, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await { return r; }
    if let Err(r) = enforce_plan(&actor, "team", &state.db, &state.redis, &state.auth).await { return r; }
    if let Err(r) = require_write(&actor, "team") { return r; }
    let name = title_words(body.get("name").and_then(Value::as_str).unwrap_or(""));
    let email = body.get("email").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
    let uname = body.get("username").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
    let pw = body.get("password").and_then(Value::as_str).unwrap_or("");
    let role = body.get("role").and_then(Value::as_str).unwrap_or("");
    if !(2..=100).contains(&name.chars().count()) || !valid_email(&email) || !valid_password(pw) || !matches!(role, "admin" | "manager" | "accountant" | "staff" | "viewer") {
        return fail_resp(400, "Provide name, email, username, role, and a 8–72 character initial password");
    }
    if !valid_username(&uname) { return fail_resp(400, "Username must be 3–30 lowercase letters, digits, ., _ or -"); }
    if actor.role == "admin" && role == "admin" { return fail_resp(403, "Only the company owner can appoint administrators"); }
    if let Err(r) = room_for_member(&state, &actor.tenant_id).await { return r; }
    match taken_check(&state, &uname, "", "").await {
        Ok(m) if !m.is_empty() => return fail_resp(409, &m),
        Err(e) => return e.into_response("create_user"),
        _ => {}
    }
    let Some(hash) = bcrypt_hash_async(pw.to_string()).await else {
        return fail_resp(500, "Cannot secure password");
    };
    let id = new_uuid();
    let udoc = doc! {
        "_id": &id, "tid": &actor.tenant_id, "name": &name, "email": &email,
        "uname": &uname, "role": role, "pwd_h": &hash, "active": true, "c_at": bson_now_ms(),
    };
    if let Err(e) = state.db.insert_doc(&state.db.main_ks, "users", &id, &udoc).await {
        return AppErr::from(e).into_response("create_user");
    }
    state.redis.publish_changed(&actor.tenant_id, "team", "", false);
    spawn_audit(&state.db, &actor, "created team member", "users", &id, &format!("{name} · {role}"), "POST", "/api/team", None::<&Value>, Some(&user_doc_to_json(&udoc)));
    ok_val(StatusCode::CREATED, &format!("{name} can now sign in as {role}"), user_doc_to_json(&udoc))
}

pub async fn update_team_user(State(state): State<Arc<AppState>>, headers: HeaderMap, AxPath(id): AxPath<String>, Json(body): Json<Value>) -> Response {
    let (actor, _, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_csrf(&Method::PATCH, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await { return r; }
    if let Err(r) = enforce_plan(&actor, "", &state.db, &state.redis, &state.auth).await { return r; }
    if let Err(r) = require_write(&actor, "team") { return r; }
    let role = body.get("role").and_then(Value::as_str).unwrap_or("");
    let active = body.get("active").and_then(Value::as_bool).unwrap_or(false);
    if !matches!(role, "admin" | "manager" | "accountant" | "staff" | "viewer") { return fail_resp(400, "Select a valid role"); }
    if active {
        let already_active = state.db.get_doc(&state.db.main_ks, "users", &id).await.ok().flatten()
            .is_some_and(|(d, _)| gstr(&d, "tid") == actor.tenant_id && gbool(&d, "active"));
        if !already_active {
            if let Err(r) = room_for_member(&state, &actor.tenant_id).await { return r; }
        }
    }
    let mut err_out: Option<(u16, &'static str)> = None;
    let res = state.db.update_doc_with(&state.db.main_ks, "users", &id, |old| {
        if gstr(old, "tid") != actor.tenant_id { err_out = Some((404, "Record not found")); return Ok(None); }
        let old_role = gstr(old, "role");
        if old_role == "owner" || id == actor.user_id {
            err_out = Some((422, "The owner and your own account cannot be changed here"));
            return Ok(None);
        }
        if actor.role == "admin" && (old_role == "admin" || role == "admin") {
            err_out = Some((422, "Only the owner can manage administrators"));
            return Ok(None);
        }
        let mut n = old.clone();
        n.insert("role", role);
        n.insert("active", active);
        Ok(Some((n, ())))
    }).await;
    if let Some((code, m)) = err_out { return fail_resp(code, m); }
    let Some((before, after, _)) = (match res { Ok(v) => v, Err(e) => return AppErr::Internal(e).into_response("update_team_user") }) else {
        return fail_resp(404, "Record not found");
    };
    forget_user_cache(&state.auth, &state.redis, &state.db, &id).await;
    if !active {
        end_sessions(&state, &id, "").await;
        drop_pins(&state, &id, "").await;
        state.redis.publish_changed(&actor.tenant_id, "devices", "", false);
    }
    state.redis.publish_changed(&actor.tenant_id, "team", "", false);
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
    });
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
    if q.entity.as_deref() == Some("products") && q.record_id.as_deref().is_some_and(|s| !s.is_empty()) && q.action.as_deref() == Some("adjusted stock") {
        if let Err(r) = require_read(&actor, "products") { return r; }
    } else if let Err(r) = require_write(&actor, "team") { return r; }
    let page = q.page.unwrap_or(1);
    let limit = q.limit.unwrap_or(crate::records_ext::DEFAULT_LIST_LIMIT);
    if !(1..=500).contains(&page) || !(1..=crate::records_ext::MAX_LIST_LIMIT).contains(&limit) { return fail_resp(400, "Audit page must be 1–500 and limit 1–500"); }
    if let Some(ref f) = q.from { if !valid_day(f) { return fail_resp(400, "Audit dates must use YYYY-MM-DD"); } }
    if let Some(ref t) = q.to { if !valid_day(t) { return fail_resp(400, "Audit dates must use YYYY-MM-DD"); } }
    let tid = &actor.tenant_id;
    let from_ms = q.from.as_deref().and_then(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()).and_then(|d| d.and_hms_opt(0, 0, 0)).map(|dt| (dt.and_utc() - chrono::Duration::seconds(19800)).timestamp_millis());
    let to_ms = q.to.as_deref().and_then(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()).map(|d| d + chrono::Duration::days(1)).and_then(|d| d.and_hms_opt(0, 0, 0)).map(|dt| (dt.and_utc() - chrono::Duration::seconds(19800)).timestamp_millis());

    let rec_f = q.record_id.as_deref().filter(|s| !s.is_empty());
    let ent_f = q.entity.as_deref().filter(|s| !s.is_empty());
    let act_f = q.actor_id.as_deref().filter(|s| !s.is_empty());
    let action_f = q.action.as_deref().filter(|s| !s.is_empty());

    let (idx_name, c_lo, c_hi, raw_total_override) = if let Some(v) = rec_f {
        let k = encode_str_key(v);
        let h = successor(&k);
        ("tid_1_rec_id_1_at_-1__id_-1", Some(k), h, None)
    } else if let Some(v) = ent_f {
        let k = encode_str_key(v);
        let h = successor(&k);
        ("tid_1_entity_1_at_-1__id_-1", Some(k), h, None)
    } else if let Some(v) = act_f {
        let k = encode_str_key(v);
        let h = successor(&k);
        ("tid_1_act_id_1_at_-1__id_-1", Some(k), h, None)
    } else if let Some(v) = action_f {
        let k = encode_str_key(v);
        let h = successor(&k);
        ("tid_1_action_1_at_-1__id_-1", Some(k), h, None)
    } else if from_ms.is_some() || to_ms.is_some() {
        let lo = to_ms.map(|t| crate::docdb::invert_bytes(&encode_datetime_key(BsonDateTime::from_millis(t))));
        let hi = from_ms.and_then(|f| successor(&crate::docdb::invert_bytes(&encode_datetime_key(BsonDateTime::from_millis(f)))));
        ("tid_1_at_-1__id_-1", lo, hi, None)
    } else {
        let cnt = state.db.count_idx(&state.db.main_ks, "audit", "tid_1_at_-1__id_-1", encode_str_key(tid), None, None).await.ok().map(|c| c as i64);
        ("tid_1_at_-1__id_-1", None, None, cnt)
    };

    let skip = ((page - 1) * limit) as usize;
    let fetch_lim = if raw_total_override.is_some() { Some((skip + limit as usize + 64) as i32) } else { None };
    let rows = match state.db.query_idx_docs(&state.db.main_ks, "audit", idx_name, encode_str_key(tid), c_lo, c_hi, false, false, fetch_lim).await {
        Ok(r) => r,
        Err(e) => return AppErr::Internal(e).into_response("list_audit"),
    };
    let mut master_skipped = 0i64;
    let filtered: Vec<Document> = rows.into_iter().map(|(d, _)| d).filter(|d| {
        if is_master_audit(d) { master_skipped += 1; return false; }
        if act_f.is_some_and(|v| gstr(d, "act_id") != v) { return false; }
        if ent_f.is_some_and(|v| gstr(d, "entity") != v) { return false; }
        if rec_f.is_some_and(|v| gstr(d, "rec_id") != v) { return false; }
        if action_f.is_some_and(|v| gstr(d, "action") != v) { return false; }
        let at_ms = gdt_ms(d, "at");
        if from_ms.is_some_and(|f| at_ms < f) { return false; }
        if to_ms.is_some_and(|t| at_ms >= t) { return false; }
        true
    }).collect();
    let total = raw_total_override
        .map(|c| (c - master_skipped).max(filtered.len() as i64))
        .unwrap_or(filtered.len() as i64);
    let slice = if skip >= filtered.len() { &[] } else { &filtered[skip..filtered.len().min(skip + limit as usize)] };
    let data: Vec<Value> = slice.iter().map(|d| audit_to_json(d, false)).collect();
    (StatusCode::OK, Json(json!({ "data": data, "total": total, "page": page, "limit": limit }))).into_response()
}

pub async fn get_audit(State(state): State<Arc<AppState>>, headers: HeaderMap, AxPath(id): AxPath<String>) -> Response {
    let (actor, _, _) = match authenticate_actor_ex(&headers, &state.db, &state.redis, &state.auth, false).await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await { return r; }
    if let Err(r) = require_write(&actor, "team") { return r; }
    let Some((doc, _)) = state.db.get_doc(&state.db.main_ks, "audit", &id).await.ok().flatten() else {
        return fail_resp(404, "Record not found");
    };
    if gstr(&doc, "tid") != actor.tenant_id || is_master_audit(&doc) { return fail_resp(404, "Record not found"); }
    ok_val(StatusCode::OK, &gstr(&doc, "action"), audit_to_json(&doc, true))
}

async fn password_taken(state: &AppState, user_doc: &Document, firm: &str, password: &str) -> bool {
    if firm != gstr(user_doc, "tid") && password_is(state, user_doc, password).await {
        return true;
    }
    let keys: Vec<Vec<u8>> = firm_ids(user_doc)
        .into_iter()
        .filter(|fid| fid != firm)
        .map(|fid| encode_str_key(&fid))
        .collect();
    if keys.is_empty() { return false; }
    let Ok(rows) = state.db.batch_get_docs(&state.db.main_ks, "companies", &keys).await else { return false };
    let futs: Vec<_> = rows.into_iter().filter_map(|(_, raw, _)| {
        let co = bson::from_slice::<Document>(&raw).ok()?;
        let h = gstr(&co, "fpw_h");
        if h.is_empty() { None } else { Some(bcrypt_verify_async(password.to_string(), h)) }
    }).collect();
    futures::future::join_all(futs).await.into_iter().any(|m| m)
}

async fn email_free(state: &AppState, email: &str, owner: &Document) -> Result<(), Response> {
    if email == gstr(owner, "email") { return Ok(()); }
    let own_id = gstr(owner, "_id");
    let fids: FxHashSet<String> = firm_ids(owner).into_iter().collect();
    if let Some((u, _)) = state.db.find_one_unique(&state.db.main_ks, "users", "email_1", &encode_str_key(email)).await.ok().flatten() {
        if gstr(&u, "_id") != own_id { return Err(fail_resp(409, "That email is already registered")); }
    }
    let co_hits = state.db.query_idx_docs(
        &state.db.main_ks, "companies", "email_1_own_1", encode_str_key(email), None, None, false, false, Some(20),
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
    let co = load_company(&state.db, &state.auth, tid).await.ok();
    let own_id = co.as_ref().map(|c| c.owner.clone()).unwrap_or_default();
    let owner_doc = if !own_id.is_empty() {
        state.db.get_doc(&state.db.main_ks, "users", &own_id).await.ok().flatten().map(|(d, _)| d)
    } else {
        state.db.find_docs_by_tid(&state.db.main_ks, "users", tid).await.unwrap_or_default()
            .into_iter().find(|(d, _)| gstr(d, "role") == "owner").map(|(d, _)| d)
    };
    let Some(owner) = owner_doc else { return Ok(()); };
    let fids = firm_ids(&owner);
    let futs: Vec<_> = fids.iter().map(|fid| {
        let db = &state.db;
        async move {
            let rows = db.query_idx_docs(&db.main_ks, "users", "tid_1_active_1", encode_str_key(fid), Some(vec![1]), Some(vec![2]), false, false, None).await;
            let list = match rows {
                Ok(r) if !r.is_empty() => r,
                _ => db.find_docs_by_tid(&db.main_ks, "users", fid).await.unwrap_or_default(),
            };
            list.iter().filter(|(d, _)| gstr(d, "role") != "owner" && gbool(d, "active")).count() as i32
        }
    }).collect();
    let active_members: i32 = futures::future::join_all(futs).await.into_iter().sum();
    if active_members >= x.max_users {
        let s = if x.max_users == 1 { "" } else { "s" };
        return Err(fail_resp(402, &format!("Your plan ({}) has room for {} team member{s} besides the owner. Ask AnnexOne to change your plan, or turn off someone who left.", x.plan, x.max_users)));
    }
    Ok(())
}

async fn metal_uses(state: &AppState, tid: &str, metal: &str) -> usize {
    let mb = metal_to_bson(metal).to_string();
    let fine_field = |pfx: &str, m: &str| match m {
        "Gold" => format!("{pfx}fine"),
        "Silver" => format!("{pfx}sfine"),
        other => format!("{pfx}fm.{other}"),
    };
    let cl_k = fine_field("cl_", metal);
    let op_k = fine_field("op_", metal);
    let cl_ax_k = format!("cl_ax.{metal}");
    let op_ax_k = format!("op_ax.{metal}");
    let nz = |d: &Document, path: &str| -> bool {
        let mut cur = d;
        let parts: Vec<&str> = path.split('.').collect();
        for p in &parts[..parts.len() - 1] {
            let Ok(sub) = cur.get_document(p) else { return false };
            cur = sub;
        }
        cur.get(parts[parts.len() - 1]).is_some_and(|v| match v {
            Bson::Int32(n) => *n != 0,
            Bson::Int64(n) => *n != 0,
            Bson::Double(n) => *n != 0.0,
            _ => false,
        })
    };
    let record_cols = ["customers", "products", "racks", "invoices", "retail", "estimates", "orders", "payments", "expenses", "commodities", "employees", "works", "wages"];
    let rec_futs: Vec<_> = record_cols.iter().map(|&col| {
        let db = &state.db;
        let mb_ref = &mb;
        let cl_k_ref = &cl_k;
        let op_k_ref = &op_k;
        let cl_ax_ref = &cl_ax_k;
        let op_ax_ref = &op_ax_k;
        async move {
            let rows = db.find_docs_by_tid(&db.main_ks, col, tid).await.unwrap_or_default();
            rows.iter().filter(|(d, _)| {
                gstr(d, "c") == *mb_ref
                    || d.get_array("cs").is_ok_and(|a| a.iter().any(|x| x.as_str() == Some(mb_ref.as_str())))
                    || nz(d, cl_k_ref)
                    || nz(d, op_k_ref)
                    || nz(d, cl_ax_ref)
                    || nz(d, op_ax_ref)
            }).count()
        }
    }).collect();
    let link_cols = ["links", "web_orders"];
    let link_futs: Vec<_> = link_cols.iter().map(|&col| {
        let db = &state.db;
        let mb_ref = &mb;
        async move {
            let rows = db.find_docs_by_tid(&db.main_ks, col, tid).await.unwrap_or_default();
            rows.iter().filter(|(d, _)| gstr(d, "c") == *mb_ref).count()
        }
    }).collect();
    let (r_counts, l_counts) = tokio::join!(
        futures::future::join_all(rec_futs),
        futures::future::join_all(link_futs),
    );
    r_counts.into_iter().sum::<usize>() + l_counts.into_iter().sum::<usize>()
}
