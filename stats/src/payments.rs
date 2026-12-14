use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use axum::extract::{Path as AxPath, State};
use axum::http::header::{CACHE_CONTROL, HeaderName};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::Response;
use axum::Json;
use bson::{doc, Bson, DateTime as BsonDateTime, Document};
use chrono::{DateTime, Utc};
use dashmap::DashMap;
use futures::future::join_all;
use hmac::{Hmac, Mac};
use rand_core::{OsRng, RngCore};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::auth::{
    authenticate_actor, enforce_csrf, enforce_plan, enforce_public_rate_limit,
    enforce_rate_limit_named, fail_resp, require_read, require_write,
};
use crate::docdb::{encode_str_key, successor};
use crate::handlers::AppState;
use crate::ops::{
    bson_now_ms, create_notice, half_away, new_token, new_uuid, ok_val, rupees, spawn_audit,
    valid_email, AppErr,
};
use crate::records_ext::{bson_dt_rfc, gbool, gdt_ms, gi64, gstr, set_i, set_s};
use crate::root_console::{firm_ids_of, invalidate_access_for_firms};
use crate::settings::{bare_host, load_pin_secret};

type HmacSha256 = Hmac<Sha256>;

pub const MAX_FEE_BPS: i64 = 1000;
const LINK_DEFAULT_DAYS: i64 = 30;
const LINK_MAX_DAYS: i64 = 30;
const MAX_LINK_AMOUNT: i64 = 10_00_000_00; // ₹10,00,000

static PP_TOKENS: LazyLock<DashMap<String, (String, Instant)>> = LazyLock::new(DashMap::new);
static PP_TOKEN_LOCK: LazyLock<tokio::sync::Mutex<()>> = LazyLock::new(|| tokio::sync::Mutex::new(()));
static GATEWAY_CACHE: LazyLock<DashMap<String, (Instant, Option<Document>)>> = LazyLock::new(DashMap::new);

pub(crate) fn invalidate_gateway_cache(id: &str) {
    GATEWAY_CACHE.remove(id);
}

fn phone_last10(raw: &str) -> String {
    let mut d: String = raw.chars().filter(char::is_ascii_digit).collect();
    if let Some(s) = d.strip_prefix("91").filter(|s| s.len() >= 10) {
        d = s.to_string();
    } else if let Some(s) = d.strip_prefix('0').filter(|s| s.len() >= 10) {
        d = s.to_string();
    }
    if d.len() > 10 {
        d = d[d.len() - 10..].to_string();
    }
    d
}

#[derive(Clone)]
pub struct PhonePeCreds {
    pub client_id: String,
    pub secret: String,
    pub version: String,
    pub live: bool,
}

impl PhonePeCreds {
    fn hosts(&self) -> (&'static str, &'static str) {
        if self.live {
            (
                "https://api.phonepe.com/apis/identity-manager",
                "https://api.phonepe.com/apis/pg",
            )
        } else {
            (
                "https://api-preprod.phonepe.com/apis/pg-sandbox",
                "https://api-preprod.phonepe.com/apis/pg-sandbox",
            )
        }
    }

    fn cache_key(&self) -> String {
        let mut h = Sha256::new();
        h.update(self.client_id.as_bytes());
        h.update([0]);
        h.update(self.secret.as_bytes());
        h.update([0]);
        h.update(self.version.as_bytes());
        h.update([0, u8::from(self.live)]);
        hex::encode(h.finalize())
    }

    pub async fn oauth_token(&self, http: &reqwest::Client) -> Result<String, String> {
        let ck = self.cache_key();
        if let Some(entry) = PP_TOKENS.get(&ck) {
            if Instant::now() + Duration::from_secs(60) < entry.1 {
                return Ok(entry.0.clone());
            }
        }
        let _guard = PP_TOKEN_LOCK.lock().await;
        if let Some(entry) = PP_TOKENS.get(&ck) {
            if Instant::now() + Duration::from_secs(60) < entry.1 {
                return Ok(entry.0.clone());
            }
        }
        let (auth_host, _) = self.hosts();
        let resp = http
            .post(format!("{auth_host}/v1/oauth/token"))
            .form(&[
                ("client_id", self.client_id.as_str()),
                ("client_version", self.version.as_str()),
                ("client_secret", self.secret.as_str()),
                ("grant_type", "client_credentials"),
            ])
            .timeout(Duration::from_secs(8))
            .send()
            .await
            .map_err(|_| "PhonePe could not be reached; try again in a moment".to_string())?;
        let status = resp.status().as_u16();
        let body: Value = resp
            .json()
            .await
            .map_err(|_| "PhonePe's answer could not be read".to_string())?;
        if !(200..300).contains(&status) {
            return Err(phonepe_err(status, &body));
        }
        let tok = body.get("access_token").and_then(Value::as_str).unwrap_or("");
        if tok.is_empty() {
            return Err("PhonePe gave no token; check the credentials".into());
        }
        let exp = body.get("expires_at").and_then(Value::as_i64).unwrap_or(0);
        let now_unix = Utc::now().timestamp();
        let ttl_secs = if exp > now_unix + 60 {
            (exp - now_unix) as u64
        } else {
            600
        };
        PP_TOKENS.insert(ck, (tok.to_string(), Instant::now() + Duration::from_secs(ttl_secs)));
        Ok(tok.to_string())
    }

    pub async fn call(
        &self,
        http: &reqwest::Client,
        method: reqwest::Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, String> {
        let (_, api_host) = self.hosts();
        for attempt in 0..2 {
            let tok = self.oauth_token(http).await?;
            let mut req = http
                .request(method.clone(), format!("{api_host}{path}"))
                .header("Accept", "application/json")
                .header("Authorization", format!("O-Bearer {tok}"))
                .timeout(Duration::from_secs(8));
            if let Some(b) = body {
                req = req.json(b);
            }
            let resp = req
                .send()
                .await
                .map_err(|_| "PhonePe could not be reached; try again in a moment".to_string())?;
            let status = resp.status().as_u16();
            if status == 401 && attempt == 0 {
                PP_TOKENS.remove(&self.cache_key());
                continue;
            }
            let val: Value = resp
                .json()
                .await
                .unwrap_or_else(|_| Value::Object(Default::default()));
            if !(200..300).contains(&status) {
                return Err(phonepe_err(status, &val));
            }
            return Ok(val);
        }
        Err("PhonePe did not accept the credentials".into())
    }
}

fn phonepe_err(status: u16, body: &Value) -> String {
    let code = body.get("code").and_then(Value::as_str).unwrap_or("");
    let msg = body.get("message").and_then(Value::as_str).unwrap_or("");
    if status == 401 || code == "401" {
        return "PhonePe did not accept the Client ID, Client Secret and Client Version; check them, and that Sandbox or Live matches them".into();
    }
    if !msg.is_empty() {
        let short: String = msg.chars().take(200).collect();
        return format!("PhonePe: {short}");
    }
    format!("PhonePe answered {status}; try again in a moment")
}

fn cipher_for(state: &AppState) -> Result<Aes256Gcm, String> {
    let (secret, _) = load_pin_secret(state).map_err(|e| e.to_string())?;
    let mut mac = <HmacSha256 as Mac>::new_from_slice(&secret).map_err(|e| e.to_string())?;
    mac.update(b"annexprime payment gateway v1");
    let key = mac.finalize().into_bytes();
    Aes256Gcm::new_from_slice(&key).map_err(|e| e.to_string())
}

pub fn seal_secret(state: &AppState, id: &str, secret: &str) -> Result<Vec<u8>, String> {
    let aead = cipher_for(state)?;
    let mut nonce_bytes = [0u8; 12];
    OsRng.fill_bytes(&mut nonce_bytes);
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ct = aead
        .encrypt(
            nonce,
            Payload {
                msg: secret.as_bytes(),
                aad: id.as_bytes(),
            },
        )
        .map_err(|e| e.to_string())?;
    let mut out = Vec::with_capacity(12 + ct.len());
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&ct);
    Ok(out)
}

pub fn open_secret(state: &AppState, id: &str, sealed: &[u8]) -> Option<String> {
    if sealed.len() < 12 {
        return None;
    }
    let aead = cipher_for(state).ok()?;
    let nonce = Nonce::from_slice(&sealed[..12]);
    let pt = aead
        .decrypt(
            nonce,
            Payload {
                msg: &sealed[12..],
                aad: id.as_bytes(),
            },
        )
        .ok()?;
    String::from_utf8(pt).ok()
}

pub async fn load_gateway(state: &AppState, id: &str) -> Option<Document> {
    if let Some(hit) = GATEWAY_CACHE.get(id) {
        if Instant::now().duration_since(hit.0) < Duration::from_secs(15) {
            return hit.1.clone();
        }
    }
    let val = state
        .db
        .get_doc(&state.db.main_ks, "pay_gateways", id)
        .await
        .ok()
        .flatten()
        .map(|(d, _)| d);
    GATEWAY_CACHE.insert(id.to_string(), (Instant::now(), val.clone()));
    val
}

pub fn gateway_is_set(d: Option<&Document>) -> bool {
    d.is_some_and(|doc| {
        !gstr(doc, "cid").is_empty() && doc.get_binary_generic("sec").is_ok_and(|b| !b.is_empty())
    })
}

pub async fn root_phonepe(state: &AppState) -> Option<PhonePeCreds> {
    let doc = load_gateway(state, "root").await?;
    let cid = gstr(&doc, "cid");
    let sealed = doc.get_binary_generic("sec").ok()?;
    let secret = open_secret(state, "root", sealed)?;
    if cid.is_empty() || secret.is_empty() {
        return None;
    }
    let ver = {
        let v = gstr(&doc, "ver");
        if v.is_empty() { "1".to_string() } else { v }
    };
    Some(PhonePeCreds {
        client_id: cid,
        secret,
        version: ver,
        live: gbool(&doc, "live"),
    })
}

pub fn bank_doc_to_json(d: Option<&Document>) -> Value {
    let Some(b) = d else { return Value::Null };
    json!({
        "name": gstr(b, "name"),
        "holder": gstr(b, "holder"),
        "account": gstr(b, "acc"),
        "ifsc": gstr(b, "ifsc"),
        "branch": gstr(b, "branch"),
    })
}

pub fn company_bank_and_upi(co: &Document) -> (Option<&Document>, String) {
    let bank = co.get_document("bank").ok();
    let upi = gstr(co, "upi");
    (bank, upi)
}

pub fn payout_to(co: &Document) -> (&'static str, String) {
    let (bank, upi) = company_bank_and_upi(co);
    if let Some(b) = bank {
        let acc = gstr(b, "acc");
        let ifsc = gstr(b, "ifsc");
        if !acc.is_empty() && !ifsc.is_empty() {
            let holder = {
                let h = gstr(b, "holder");
                if h.is_empty() { gstr(co, "name") } else { h }
            };
            return ("bank", format!("{holder} · {acc} · {ifsc}"));
        }
    }
    if !upi.is_empty() {
        return ("upi", upi);
    }
    ("", String::new())
}

fn direct_to(co: &Document) -> bool {
    !payout_to(co).0.is_empty()
}

pub fn valid_ref_word(s: &str) -> bool {
    let t = s.trim();
    (6..=40).contains(&t.len())
        && t.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b' ' | b'/' | b'_' | b'-'))
}

fn site_base(state: &AppState, headers: &HeaderMap) -> String {
    if !state.cfg.domain.is_empty() {
        return format!("https://{}", state.cfg.domain);
    }
    let host = headers
        .get("host")
        .and_then(|v| v.to_str().ok())
        .map(bare_host)
        .unwrap_or_else(|| "localhost".into());
    let proto = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("http");
    format!("{proto}://{host}")
}

fn paid_to_json(d: &Document) -> Value {
    let Ok(p) = d.get_document("paid") else { return Value::Null };
    json!({
        "at": bson_dt_rfc(p, "at"),
        "method": gstr(p, "m"),
        "ref": gstr(p, "ref"),
        "mode": gstr(p, "mode"),
        "by": gstr(p, "by"),
    })
}

fn claim_to_json(d: &Document) -> Value {
    let Ok(c) = d.get_document("claim") else { return Value::Null };
    json!({
        "at": bson_dt_rfc(c, "at"),
        "ref": gstr(c, "ref"),
        "name": gstr(c, "name"),
        "note": gstr(c, "note"),
    })
}

fn effective_link_status(d: &Document) -> String {
    let st = gstr(d, "st");
    if (st == "open" || st == "claimed")
        && gdt_ms(d, "exp") > 0
        && Utc::now().timestamp_millis() > gdt_ms(d, "exp")
    {
        return "expired".to_string();
    }
    st
}

fn pay_link_to_json(d: &Document) -> Value {
    let mut obj = json!({
        "id": gstr(d, "_id"),
        "token": gstr(d, "tok"),
        "code": gstr(d, "code"),
        "amountPaise": gi64(d, "amt"),
        "purpose": gstr(d, "purp"),
        "name": gstr(d, "name"),
        "status": effective_link_status(d),
        "gateway": gbool(d, "gw"),
        "byName": gstr(d, "by_n"),
        "expiresAt": bson_dt_rfc(d, "exp"),
        "createdAt": bson_dt_rfc(d, "c_at"),
        "updatedAt": bson_dt_rfc(d, "u_at"),
    });
    if let Some(m) = obj.as_object_mut() {
        let cus = gstr(d, "cus_id");
        if !cus.is_empty() { m.insert("customerId".into(), json!(cus)); }
        let ph = gstr(d, "phone");
        if !ph.is_empty() { m.insert("phone".into(), json!(ph)); }
        let em = gstr(d, "email");
        if !em.is_empty() { m.insert("email".into(), json!(em)); }
        let web = gstr(d, "web_id");
        if !web.is_empty() { m.insert("webOrderId".into(), json!(web)); }
        let paid = paid_to_json(d);
        if !paid.is_null() { m.insert("paid".into(), paid); }
        let claim = claim_to_json(d);
        if !claim.is_null() { m.insert("claim".into(), claim); }
    }
    obj
}

pub fn split_to_json(d: &Document) -> Value {
    json!({
        "id": gstr(d, "_id"),
        "company": gstr(d, "co_n"),
        "source": gstr(d, "src"),
        "code": gstr(d, "code"),
        "name": gstr(d, "name"),
        "amountPaise": gi64(d, "amt"),
        "feeBps": gi64(d, "fee_bps"),
        "feePaise": gi64(d, "fee"),
        "netPaise": gi64(d, "net"),
        "ref": gstr(d, "ref"),
        "mode": gstr(d, "mode"),
        "state": gstr(d, "st"),
        "settlementId": gstr(d, "stl"),
        "paidAt": bson_dt_rfc(d, "at"),
        "settledAt": bson_dt_rfc(d, "stl_at"),
    })
}

pub fn settlement_to_json(d: &Document) -> Value {
    json!({
        "id": gstr(d, "_id"),
        "company": gstr(d, "co_n"),
        "amountPaise": gi64(d, "amt"),
        "count": gi64(d, "n"),
        "method": gstr(d, "m"),
        "to": gstr(d, "to"),
        "ref": gstr(d, "ref"),
        "by": gstr(d, "by"),
        "at": bson_dt_rfc(d, "at"),
    })
}

pub fn plan_order_to_json(d: &Document) -> Value {
    let mut obj = json!({
        "id": gstr(d, "_id"),
        "company": gstr(d, "co_n"),
        "ownerName": gstr(d, "own_n"),
        "planId": gstr(d, "plan"),
        "planName": gstr(d, "plan_n"),
        "amountPaise": gi64(d, "amt"),
        "days": gi64(d, "days"),
        "method": gstr(d, "m"),
        "state": gstr(d, "st"),
        "ref": gstr(d, "ref"),
        "reason": gstr(d, "why"),
        "endsAt": bson_dt_rfc(d, "to"),
        "createdAt": bson_dt_rfc(d, "c_at"),
        "updatedAt": bson_dt_rfc(d, "u_at"),
    });
    let paid = paid_to_json(d);
    if !paid.is_null() {
        obj.as_object_mut().unwrap().insert("paid".into(), paid);
    }
    obj
}

async fn fee_bps(state: &AppState) -> i64 {
    load_gateway(state, "root")
        .await
        .map(|d| gi64(&d, "fee").clamp(0, MAX_FEE_BPS))
        .unwrap_or(0)
}

fn completed_from_status(st: &Value) -> Document {
    let mut paid = doc! { "at": bson_now_ms(), "m": "phonepe" };
    if let Some(arr) = st.get("paymentDetails").and_then(Value::as_array) {
        for item in arr {
            if item.get("state").and_then(Value::as_str) == Some("COMPLETED") {
                if let Some(tx) = item.get("transactionId").and_then(Value::as_str) {
                    set_s(&mut paid, "ref", &tx.chars().take(80).collect::<String>());
                }
                if let Some(mode) = item.get("paymentMode").and_then(Value::as_str) {
                    set_s(&mut paid, "mode", &mode.chars().take(30).collect::<String>());
                }
                if let Some(ts) = item.get("timestamp").and_then(Value::as_i64) {
                    if ts > 0 {
                        paid.insert("at", BsonDateTime::from_millis(ts));
                    }
                }
            }
        }
    }
    paid
}

async fn checkout_phonepe(
    state: &AppState,
    order: &str,
    amount: i64,
    message: &str,
    redirect: &str,
    co_id: &str,
    co_name: &str,
) -> Result<String, String> {
    let Some(pp) = root_phonepe(state).await else {
        return Err("Online payments are not on right now; pay the business directly".into());
    };
    let payload = json!({
        "merchantOrderId": order,
        "amount": amount,
        "expireAfter": 1200,
        "metaInfo": {
            "udf1": co_id,
            "udf2": co_name.chars().take(200).collect::<String>(),
        },
        "paymentFlow": {
            "type": "PG_CHECKOUT",
            "message": message.chars().take(100).collect::<String>(),
            "merchantUrls": { "redirectUrl": redirect },
        },
    });
    let out = pp
        .call(&state.http, reqwest::Method::POST, "/checkout/v2/pay", Some(&payload))
        .await?;
    let url = out.get("redirectUrl").and_then(Value::as_str).unwrap_or("");
    if !url.starts_with("https://") {
        return Err("PhonePe gave no page to pay on; try again".into());
    }
    Ok(url.to_string())
}

pub async fn checkout_state(state: &AppState, order: &str) -> Result<Value, String> {
    let Some(pp) = root_phonepe(state).await else {
        return Err("Online payments are not on right now".into());
    };
    let path = format!("/checkout/v2/order/{}/status?details=true", urlencoding::encode(order));
    pp.call(&state.http, reqwest::Method::GET, &path, None).await
}

async fn record_split(
    state: &AppState,
    tid: &str,
    source: &str,
    source_id: &str,
    code: &str,
    name: &str,
    order: &str,
    amount: i64,
    paid: &Document,
) {
    let co_name = state
        .db
        .get_doc(&state.db.main_ks, "companies", tid)
        .await
        .ok()
        .flatten()
        .map(|(d, _)| gstr(&d, "name"))
        .unwrap_or_default();
    let bps = fee_bps(state).await;
    let fee = half_away(amount * bps, 10_000);
    let mut s = doc! {
        "_id": order,
        "tid": tid,
        "co_n": co_name,
        "src": source,
        "src_id": source_id,
        "code": code,
        "amt": amount,
        "fee_bps": bps,
        "fee": fee,
        "net": amount - fee,
        "st": "due",
        "at": paid.get_datetime("at").copied().unwrap_or_else(|_| bson_now_ms()),
    };
    set_s(&mut s, "name", name);
    set_s(&mut s, "ref", &gstr(paid, "ref"));
    set_s(&mut s, "mode", &gstr(paid, "mode"));
    let _ = state.db.insert_doc(&state.db.main_ks, "pay_splits", order, &s).await;
}

async fn mark_link_paid(
    state: &AppState,
    link_id: &str,
    paid: Document,
    allow_cancelled: bool,
) -> Option<Document> {
    let now = bson_now_ms();
    let res = state
        .db
        .update_doc_with(&state.db.main_ks, "pay_links", link_id, |old| {
            let st = gstr(old, "st");
            if st == "paid" || (st != "open" && st != "claimed" && !(allow_cancelled && st == "cancelled")) {
                return Ok(None);
            }
            let mut n = old.clone();
            n.insert("st", "paid");
            n.insert("paid", paid.clone());
            n.insert("u_at", now);
            Ok(Some((n, ())))
        })
        .await
        .ok()
        .flatten()?;
    let after = res.1;
    let tid = gstr(&after, "tid");
    let code = gstr(&after, "code");
    let amt = gi64(&after, "amt");
    let method = gstr(&paid, "m");
    let db_c = state.db.clone();
    let tid_c = tid.clone();
    let msg = format!("{} received via {method} for {code}", rupees(amt));
    tokio::spawn(async move {
        create_notice(&db_c, &tid_c, "payment", &msg, "/links?tab=pay", "", &code).await;
    });
    state.redis.publish_changed(&tid, "paylinks", "", false);
    Some(after)
}

async fn refresh_pay_link(state: &AppState, doc: &mut Document, force: bool) {
    let st = gstr(doc, "st");
    let orders: Vec<String> = doc
        .get_array("ords")
        .map(|a| a.iter().filter_map(Bson::as_str).map(ToString::to_string).collect())
        .unwrap_or_default();
    if orders.is_empty() || st == "paid" {
        return;
    }
    let tried_at = gdt_ms(doc, "t_at");
    let recent = tried_at > 0 && Utc::now().timestamp_millis() - tried_at < 30 * 60_000;
    if st == "cancelled" && !recent {
        return;
    }
    let last_chk = gdt_ms(doc, "chk");
    if !force && last_chk > 0 && Utc::now().timestamp_millis() - last_chk < 15_000 {
        return;
    }
    let id = gstr(doc, "_id");
    let now = bson_now_ms();
    let _ = state
        .db
        .update_doc_with(&state.db.main_ks, "pay_links", &id, |old| {
            let mut n = old.clone();
            n.insert("chk", now);
            Ok(Some((n, ())))
        })
        .await;
    let rev_orders: Vec<String> = orders.into_iter().rev().collect();
    let results = join_all(rev_orders.iter().map(|order| checkout_state(state, order))).await;
    for (order, res) in rev_orders.into_iter().zip(results) {
        if let Ok(resp) = res {
            if resp.get("state").and_then(Value::as_str) == Some("COMPLETED") {
                let paid = completed_from_status(&resp);
                if let Some(after) = mark_link_paid(state, &id, paid.clone(), true).await {
                    record_split(
                        state,
                        &gstr(&after, "tid"),
                        "paylink",
                        &id,
                        &gstr(&after, "code"),
                        &gstr(&after, "name"),
                        &order,
                        gi64(&after, "amt"),
                        &paid,
                    )
                    .await;
                    *doc = after;
                }
                return;
            }
        }
    }
}

pub async fn activate_plan_order(state: &AppState, order_id: &str, paid: Document) -> Option<Document> {
    let (ord, _) = state
        .db
        .get_doc(&state.db.main_ks, "plan_orders", order_id)
        .await
        .ok()
        .flatten()?;
    let cur_st = gstr(&ord, "st");
    if cur_st == "paid" {
        return Some(ord);
    }
    let own = gstr(&ord, "own");
    let plan_id = gstr(&ord, "plan");
    let days = gi64(&ord, "days").max(1);
    let now_utc = Utc::now();
    let prev_sub = state
        .db
        .get_doc(&state.db.main_ks, "subscriptions", &own)
        .await
        .ok()
        .flatten()
        .map(|(d, _)| d);
    let base_ms = prev_sub
        .as_ref()
        .filter(|s| gstr(s, "plan") == plan_id && gdt_ms(s, "to") > now_utc.timestamp_millis())
        .map(|s| gdt_ms(s, "to"))
        .unwrap_or_else(|| now_utc.timestamp_millis());
    let ends_ms = base_ms + days * 86_400_000;
    let ends_dt = BsonDateTime::from_millis(ends_ms);
    let now = bson_now_ms();

    // Claim the order transition atomically FIRST so concurrent webhook/poll calls cannot double-credit days.
    let res = state
        .db
        .update_doc_with(&state.db.main_ks, "plan_orders", order_id, |old| {
            let st = gstr(old, "st");
            if st != "pending" && st != "claimed" {
                return Ok(None);
            }
            let mut n = old.clone();
            n.insert("st", "paid");
            n.insert("paid", paid.clone());
            n.insert("to", ends_dt);
            n.insert("u_at", now);
            Ok(Some((n, ())))
        })
        .await
        .ok()
        .flatten()?;

    let sub_doc = doc! {
        "_id": &own,
        "plan": &plan_id,
        "to": ends_dt,
        "by": "payment",
        "at": now,
    };
    let _ = state.db.upsert_doc_unchecked(&state.db.main_ks, "subscriptions", &own, &sub_doc).await;

    let tid = gstr(&ord, "tid");
    let mut fids = state
        .db
        .get_doc(&state.db.main_ks, "users", &own)
        .await
        .ok()
        .flatten()
        .map(|(u, _)| firm_ids_of(&u))
        .unwrap_or_default();
    if !tid.is_empty() && !fids.contains(&tid) {
        fids.push(tid.clone());
    }
    invalidate_access_for_firms(state, &fids).await;

    if !tid.is_empty() {
        let plan_name = gstr(&ord, "plan_n");
        let end_day = DateTime::from_timestamp_millis(ends_ms)
            .map(|d| d.format("%Y-%m-%d").to_string())
            .unwrap_or_default();
        create_notice(
            &state.db,
            &tid,
            "plan",
            &format!("{plan_name} plan active until {end_day}"),
            "/settings",
            "",
            order_id,
        )
        .await;
        state.redis.publish_changed(&tid, "company", "", false);
    }
    Some(res.1)
}

pub async fn refresh_plan_order(state: &AppState, ord: &mut Document) {
    if gstr(ord, "st") != "pending" || gstr(ord, "m") != "phonepe" {
        return;
    }
    let id = gstr(ord, "_id");
    let Ok(resp) = checkout_state(state, &id).await else { return };
    match resp.get("state").and_then(Value::as_str).unwrap_or("") {
        "COMPLETED" => {
            let paid = completed_from_status(&resp);
            if let Some(after) = activate_plan_order(state, &id, paid).await {
                *ord = after;
            }
        }
        "FAILED" => {
            let now = bson_now_ms();
            if let Ok(Some((_, after, _))) = state
                .db
                .update_doc_with(&state.db.main_ks, "plan_orders", &id, |old| {
                    if gstr(old, "st") != "pending" {
                        return Ok(None);
                    }
                    let mut n = old.clone();
                    n.insert("st", "failed");
                    n.insert("u_at", now);
                    Ok(Some((n, ())))
                })
                .await
            {
                *ord = after;
            }
        }
        _ => {}
    }
}

/// GET /api/paylinks
pub async fn list_pay_links(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await { return r; }
    if let Err(r) = enforce_plan(&actor, "payments", &state.db, &state.redis, &state.auth).await { return r; }
    if let Err(r) = require_read(&actor, "payments") { return r; }
    let rows = state
        .db
        .query_idx_docs(
            &state.db.main_ks,
            "pay_links",
            "tid_1_c_at_-1",
            encode_str_key(&actor.tenant_id),
            None,
            None,
            false,
            false,
            Some(300),
        )
        .await
        .unwrap_or_default();
    let data: Vec<Value> = rows.into_iter().map(|(d, _)| pay_link_to_json(&d)).collect();
    ok_val(StatusCode::OK, &format!("{} payment links", data.len()), data)
}

/// POST /api/paylinks
pub async fn create_pay_link(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "paylink-new", 60, 3600, &state.redis).await { return r; }
    if let Err(r) = enforce_plan(&actor, "payments", &state.db, &state.redis, &state.auth).await { return r; }
    if let Err(r) = require_write(&actor, "payments") { return r; }

    let amount = body.get("amountPaise").and_then(Value::as_i64).unwrap_or(0);
    if !(100..=MAX_LINK_AMOUNT).contains(&amount) {
        return fail_resp(400, "Ask for ₹1 to ₹10,00,000");
    }
    let purpose: String = body.get("purpose").and_then(Value::as_str).unwrap_or("").trim().chars().take(200).collect();
    let days = body.get("days").and_then(Value::as_i64).unwrap_or(LINK_DEFAULT_DAYS);
    if !(1..=LINK_MAX_DAYS).contains(&days) {
        return fail_resp(400, "A payment link stays open for 1 to 30 days");
    }
    let mut name: String = body.get("name").and_then(Value::as_str).unwrap_or("").trim().chars().take(100).collect();
    let raw_phone = body.get("phone").and_then(Value::as_str).unwrap_or("");
    let mut phone = if raw_phone.trim().is_empty() { String::new() } else { phone_last10(raw_phone) };
    if !phone.is_empty() && phone.len() != 10 {
        return fail_resp(400, "A phone number is 10 digits");
    }
    let mut email = body.get("email").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
    if !email.is_empty() && !valid_email(&email) {
        return fail_resp(400, "Enter a valid email, or leave it blank");
    }
    let cus_id = body.get("customerId").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let web_id = body.get("webOrderId").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let Some((co, _)) = state.db.get_doc(&state.db.main_ks, "companies", &actor.tenant_id).await.ok().flatten() else {
        return fail_resp(404, "Company not found");
    };
    if !direct_to(&co) {
        return fail_resp(409, "First add the bank account or UPI ID payments go to, in Settings → Business");
    }
    if !cus_id.is_empty() {
        let Some((cus, _)) = state.db.get_doc(&state.db.main_ks, "customers", &cus_id).await.ok().flatten() else {
            return fail_resp(400, "Choose a customer of this company");
        };
        if gstr(&cus, "tid") != actor.tenant_id || gbool(&cus, "is_delete") || gbool(&cus, "is_settle") {
            return fail_resp(400, "Choose a customer of this company");
        }
        if name.is_empty() { name = gstr(&cus, "name"); }
        if phone.is_empty() {
            if let Ok(arr) = cus.get_array("phones") {
                if let Some(p0) = arr.first().and_then(Bson::as_str) {
                    phone = phone_last10(p0);
                }
            }
        }
        if email.is_empty() { email = gstr(&cus, "email"); }
    }
    let id = new_uuid();
    let tok = new_token()[..24].to_string();
    let code = format!("PAY-{}", &id[..8].to_ascii_uppercase());
    let order = format!("AOL{}", id.replace('-', "")[..20].to_ascii_uppercase());
    let now = bson_now_ms();
    let exp = BsonDateTime::from_millis(now.timestamp_millis() + days * 86_400_000);
    let gw = gateway_is_set(load_gateway(&state, "root").await.as_ref());
    let mut doc_obj = doc! {
        "_id": &id,
        "tid": &actor.tenant_id,
        "tok": &tok,
        "code": &code,
        "ord": &order,
        "amt": amount,
        "exp": exp,
        "st": "open",
        "gw": gw,
        "by": &actor.user_id,
        "by_n": &actor.name,
        "c_at": now,
        "u_at": now,
    };
    set_s(&mut doc_obj, "purp", &purpose);
    set_s(&mut doc_obj, "cus_id", &cus_id);
    set_s(&mut doc_obj, "name", &name);
    set_s(&mut doc_obj, "phone", &phone);
    set_s(&mut doc_obj, "email", &email);
    set_s(&mut doc_obj, "web_id", &web_id);

    if let Err(e) = state.db.insert_doc(&state.db.main_ks, "pay_links", &id, &doc_obj).await {
        return AppErr::from(e).into_response("create_pay_link");
    }
    let link_json = pay_link_to_json(&doc_obj);
    let detail = format!("{code} · {} · {}", rupees(amount), if name.is_empty() { "anyone" } else { &name });
    spawn_audit(&state.db, &actor, "made payment link", "pay_links", &id, &detail, "POST", "/api/paylinks", None::<&Value>, Some(&link_json));
    state.redis.publish_changed(&actor.tenant_id, "paylinks", "", false);
    ok_val(StatusCode::CREATED, &format!("Payment link {code} created"), link_json)
}

/// POST /api/paylinks/{id}/check
pub async fn check_pay_link(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(id): AxPath<String>,
) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "paylink-check", 30, 60, &state.redis).await { return r; }
    if let Err(r) = enforce_plan(&actor, "payments", &state.db, &state.redis, &state.auth).await { return r; }
    if let Err(r) = require_write(&actor, "payments") { return r; }
    let Some((mut d, _)) = state.db.get_doc(&state.db.main_ks, "pay_links", &id).await.ok().flatten() else {
        return fail_resp(404, "Payment link not found");
    };
    if gstr(&d, "tid") != actor.tenant_id { return fail_resp(404, "Payment link not found"); }
    refresh_pay_link(&state, &mut d, true).await;
    ok_val(StatusCode::OK, &format!("Payment link {}", gstr(&d, "code")), pay_link_to_json(&d))
}

/// POST /api/paylinks/{id}/cancel
pub async fn cancel_pay_link(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(id): AxPath<String>,
) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_plan(&actor, "payments", &state.db, &state.redis, &state.auth).await { return r; }
    if let Err(r) = require_write(&actor, "payments") { return r; }
    let Some((mut d, _)) = state.db.get_doc(&state.db.main_ks, "pay_links", &id).await.ok().flatten() else {
        return fail_resp(404, "Payment link not found");
    };
    if gstr(&d, "tid") != actor.tenant_id { return fail_resp(404, "Payment link not found"); }
    let st = gstr(&d, "st");
    if st == "paid" || st == "cancelled" {
        return fail_resp(409, &format!("This link is {st} already"));
    }
    refresh_pay_link(&state, &mut d, true).await;
    if gstr(&d, "st") == "paid" {
        return fail_resp(409, "This link was paid meanwhile");
    }
    let now = bson_now_ms();
    let _ = state
        .db
        .update_doc_with(&state.db.main_ks, "pay_links", &id, |old| {
            let s = gstr(old, "st");
            if s != "open" && s != "claimed" { return Ok(None); }
            let mut n = old.clone();
            n.insert("st", "cancelled");
            n.insert("u_at", now);
            Ok(Some((n, ())))
        })
        .await;
    state.redis.publish_changed(&actor.tenant_id, "paylinks", "", false);
    ok_val(StatusCode::OK, &format!("Payment link {} cancelled", gstr(&d, "code")), Value::Null)
}

/// POST /api/paylinks/{id}/paid
pub async fn mark_pay_link(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(id): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_plan(&actor, "payments", &state.db, &state.redis, &state.auth).await { return r; }
    if let Err(r) = require_write(&actor, "payments") { return r; }
    let method = body.get("method").and_then(Value::as_str).unwrap_or("");
    let ref_in = body.get("ref").and_then(Value::as_str).unwrap_or("").trim();
    if !matches!(method, "upi" | "bank" | "cash") || ref_in.len() > 40 {
        return fail_resp(400, "Say how it was paid: UPI, bank transfer or cash, with its reference if any");
    }
    let Some((d, _)) = state.db.get_doc(&state.db.main_ks, "pay_links", &id).await.ok().flatten() else {
        return fail_resp(404, "Payment link not found");
    };
    if gstr(&d, "tid") != actor.tenant_id { return fail_resp(404, "Payment link not found"); }
    let st = gstr(&d, "st");
    if st != "open" && st != "claimed" {
        return fail_resp(409, &format!("This link is {st} already"));
    }
    let mut ref_use = ref_in.to_string();
    if ref_use.is_empty() {
        if let Ok(c) = d.get_document("claim") {
            ref_use = gstr(c, "ref");
        }
    }
    let mut paid = doc! { "at": bson_now_ms(), "m": method, "by": &actor.name };
    set_s(&mut paid, "ref", &ref_use);
    let Some(after) = mark_link_paid(&state, &id, paid, false).await else {
        return fail_resp(409, "This link changed meanwhile; reload it");
    };
    ok_val(StatusCode::OK, &format!("Payment link {} marked paid", gstr(&after, "code")), pay_link_to_json(&after))
}

/// GET /api/payouts
pub async fn payouts(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await { return r; }
    if let Err(r) = enforce_plan(&actor, "payments", &state.db, &state.redis, &state.auth).await { return r; }
    if let Err(r) = require_read(&actor, "payments") { return r; }
    let tid = &actor.tenant_id;
    let Some((co, _)) = state.db.get_doc(&state.db.main_ks, "companies", tid).await.ok().flatten() else {
        return fail_resp(404, "Company not found");
    };
    let gw = load_gateway(&state, "root").await;
    let online = gateway_is_set(gw.as_ref());
    let live = gw.as_ref().is_some_and(|g| gbool(g, "live"));
    let fee = gw.as_ref().map(|g| gi64(g, "fee").clamp(0, MAX_FEE_BPS)).unwrap_or(0);
    let due_lo = encode_str_key("due");
    let (all_splits, due_splits) = tokio::join!(
        state.db.query_idx_docs(&state.db.main_ks, "pay_splits", "tid_1_at_-1", encode_str_key(tid), None, None, false, false, Some(200)),
        state.db.query_idx_docs(&state.db.main_ks, "pay_splits", "tid_1_st_1_at_1", encode_str_key(tid), Some(due_lo.clone()), successor(&due_lo), false, false, None),
    );
    let all_splits = all_splits.unwrap_or_default();
    let due_splits = due_splits.unwrap_or_default();
    let (mut due_paise, mut due_count) = (0i64, 0i64);
    for (s, _) in &due_splits {
        due_paise += gi64(s, "net");
        due_count += 1;
    }
    let stls = state
        .db
        .query_idx_docs(&state.db.main_ks, "pay_settlements", "tid_1_at_-1", encode_str_key(tid), None, None, false, false, Some(50))
        .await
        .unwrap_or_default();
    let (method, to) = payout_to(&co);
    let (bank, upi) = company_bank_and_upi(&co);
    ok_val(
        StatusCode::OK,
        "Payments",
        json!({
            "online": online,
            "sandbox": online && !live,
            "feeBps": fee,
            "bank": bank_doc_to_json(bank),
            "upi": upi,
            "payout": { "method": method, "to": to },
            "duePaise": due_paise,
            "dueCount": due_count,
            "splits": all_splits.into_iter().map(|(d, _)| split_to_json(&d)).collect::<Vec<_>>(),
            "settlements": stls.into_iter().map(|(d, _)| settlement_to_json(&d)).collect::<Vec<_>>(),
        }),
    )
}

async fn find_link_by_token(state: &AppState, token: &str) -> Option<Document> {
    if !(16..=40).contains(&token.len()) {
        return None;
    }
    state
        .db
        .find_one_unique(&state.db.main_ks, "pay_links", "tok_1", &encode_str_key(token))
        .await
        .ok()
        .flatten()
        .map(|(d, _)| d)
}

/// GET /api/public/pay/{token}
pub async fn public_pay_link(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(token): AxPath<String>,
) -> Response {
    if let Err(r) = enforce_public_rate_limit(&headers, "pay-page", 120, 60, &state.redis).await { return r; }
    let Some(mut d) = find_link_by_token(&state, &token).await else {
        return fail_resp(404, "This payment link does not exist");
    };
    refresh_pay_link(&state, &mut d, false).await;
    let tid = gstr(&d, "tid");
    let Some((co, _)) = state.db.get_doc(&state.db.main_ks, "companies", &tid).await.ok().flatten() else {
        return fail_resp(404, "This payment link does not exist");
    };
    let status = effective_link_status(&d);
    let open = status == "open" || status == "claimed";
    let (bank, upi) = company_bank_and_upi(&co);
    let mut page = json!({
        "code": gstr(&d, "code"),
        "amountPaise": gi64(&d, "amt"),
        "purpose": gstr(&d, "purp"),
        "name": gstr(&d, "name"),
        "status": status,
        "expiresAt": bson_dt_rfc(&d, "exp"),
        "createdAt": bson_dt_rfc(&d, "c_at"),
        "business": {
            "name": gstr(&co, "name"),
            "city": gstr(&co, "city"),
            "state": gstr(&co, "state"),
            "phone": gstr(&co, "phone"),
            "gstin": gstr(&co, "gstin"),
        },
    });
    if let Some(m) = page.as_object_mut() {
        if let Ok(p) = d.get_document("paid") {
            m.insert("paid".into(), json!({ "at": bson_dt_rfc(p, "at"), "method": gstr(p, "m") }));
        }
        if let Ok(c) = d.get_document("claim") {
            m.insert("claim".into(), json!({ "at": bson_dt_rfc(c, "at"), "ref": gstr(c, "ref") }));
        }
        if open {
            let root_on = gateway_is_set(load_gateway(&state, "root").await.as_ref());
            if gbool(&d, "gw") && root_on && direct_to(&co) {
                m.insert("phonepe".into(), json!(true));
            }
            if !upi.is_empty() {
                let holder = bank.map(|b| gstr(b, "holder")).filter(|h| !h.is_empty()).unwrap_or_else(|| gstr(&co, "name"));
                m.insert("upi".into(), json!({ "vpa": upi, "name": holder }));
            }
            if let Some(b) = bank.filter(|b| !gstr(b, "acc").is_empty()) {
                m.insert("bank".into(), bank_doc_to_json(Some(b)));
            }
        }
    }
    let mut r = ok_val(StatusCode::OK, "Payment", page);
    r.headers_mut().insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r.headers_mut().insert(HeaderName::from_static("x-robots-tag"), HeaderValue::from_static("noindex, nofollow"));
    r
}

/// POST /api/public/pay/{token}/phonepe
pub async fn pay_link_checkout(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(token): AxPath<String>,
) -> Response {
    if let Err(r) = enforce_public_rate_limit(&headers, "pay-try", 20, 3600, &state.redis).await { return r; }
    let Some(mut d) = find_link_by_token(&state, &token).await else {
        return fail_resp(404, "This payment link does not exist");
    };
    refresh_pay_link(&state, &mut d, true).await;
    let status = effective_link_status(&d);
    if status != "open" && status != "claimed" {
        return fail_resp(409, &format!("This payment link is {status}"));
    }
    let tid = gstr(&d, "tid");
    let Some((co, _)) = state.db.get_doc(&state.db.main_ks, "companies", &tid).await.ok().flatten() else {
        return fail_resp(404, "This payment link does not exist");
    };
    let root_on = gateway_is_set(load_gateway(&state, "root").await.as_ref());
    if !gbool(&d, "gw") || !root_on || !direct_to(&co) {
        return fail_resp(409, &format!("This link takes direct payments only; pay {} by UPI or bank transfer", gstr(&co, "name")));
    }
    let cached_url = gstr(&d, "url");
    let tried_at = gdt_ms(&d, "t_at");
    if !cached_url.is_empty() && tried_at > 0 && Utc::now().timestamp_millis() - tried_at < 15 * 60_000 {
        return ok_val(StatusCode::OK, "Opening PhonePe", json!({ "redirectUrl": cached_url }));
    }
    let mut orders: Vec<String> = d
        .get_array("ords")
        .map(|a| a.iter().filter_map(Bson::as_str).map(ToString::to_string).collect())
        .unwrap_or_default();
    if orders.len() >= 10 {
        return fail_resp(429, &format!("This link was tried many times; pay by UPI or bank transfer, or ask {} for a new one", gstr(&co, "name")));
    }
    let base_ord = gstr(&d, "ord");
    let order = if orders.is_empty() { base_ord } else { format!("{base_ord}-{}", orders.len() + 1) };
    let purpose = gstr(&d, "purp");
    let msg = if purpose.is_empty() { format!("Payment to {}", gstr(&co, "name")) } else { purpose };
    let redirect = format!("{}/pay/{}", site_base(&state, &headers), gstr(&d, "tok"));
    let page = match checkout_phonepe(&state, &order, gi64(&d, "amt"), &msg, &redirect, &tid, &gstr(&co, "name")).await {
        Ok(u) => u,
        Err(e) => return fail_resp(422, &e),
    };
    orders.push(order);
    let now = bson_now_ms();
    let id = gstr(&d, "_id");
    let _ = state
        .db
        .update_doc_with(&state.db.main_ks, "pay_links", &id, |old| {
            let mut n = old.clone();
            n.insert("ords", orders.clone());
            n.insert("url", &page);
            n.insert("t_at", now);
            Ok(Some((n, ())))
        })
        .await;
    ok_val(StatusCode::OK, "Opening PhonePe", json!({ "redirectUrl": page }))
}

/// POST /api/public/pay/{token}/claim
pub async fn claim_pay_link(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(token): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    if let Err(r) = enforce_public_rate_limit(&headers, "pay-claim", 10, 3600, &state.redis).await { return r; }
    let ref_str = body.get("ref").and_then(Value::as_str).unwrap_or("").trim();
    let name: String = body.get("name").and_then(Value::as_str).unwrap_or("").trim().chars().take(100).collect();
    let note: String = body.get("note").and_then(Value::as_str).unwrap_or("").trim().chars().take(300).collect();
    if !valid_ref_word(ref_str) {
        return fail_resp(400, "Enter the payment's reference (UTR or UPI reference), 6 to 40 letters and digits");
    }
    let Some(d) = find_link_by_token(&state, &token).await else {
        return fail_resp(404, "This payment link does not exist");
    };
    let status = effective_link_status(&d);
    if status != "open" && status != "claimed" {
        return fail_resp(409, &format!("This payment link is {status}"));
    }
    let now = bson_now_ms();
    let mut claim = doc! { "at": now, "ref": ref_str.to_ascii_uppercase() };
    set_s(&mut claim, "name", &name);
    set_s(&mut claim, "note", &note);
    let id = gstr(&d, "_id");
    let res = state
        .db
        .update_doc_with(&state.db.main_ks, "pay_links", &id, |old| {
            let s = gstr(old, "st");
            if s != "open" && s != "claimed" { return Ok(None); }
            let mut n = old.clone();
            n.insert("st", "claimed");
            n.insert("claim", claim.clone());
            n.insert("u_at", now);
            Ok(Some((n, ())))
        })
        .await;
    if !matches!(res, Ok(Some(_))) {
        return fail_resp(409, "This payment link changed meanwhile; reload the page");
    }
    let tid = gstr(&d, "tid");
    let code = gstr(&d, "code");
    let who = if !name.is_empty() { name } else { gstr(&d, "name") };
    let who_label = if who.is_empty() { "A customer".into() } else { who };
    let txt = format!(
        "{who_label} says they paid {} directly for {code} (reference {}); check your bank, then mark it paid",
        rupees(gi64(&d, "amt")),
        ref_str.to_ascii_uppercase()
    );
    create_notice(&state.db, &tid, "payment", &txt, "/links?tab=pay", &who_label, &code).await;
    state.redis.publish_changed(&tid, "paylinks", "", false);
    ok_val(StatusCode::OK, "Thank you. The business will confirm your payment once it reaches them.", Value::Null)
}

/// POST /api/public/phonepe/{scope}
pub async fn phonepe_webhook(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(_scope): AxPath<String>,
    Json(body): Json<Value>,
) -> StatusCode {
    if enforce_public_rate_limit(&headers, "phonepe-hook", 120, 60, &state.redis).await.is_err() {
        return StatusCode::OK;
    }
    let order = body
        .get("payload")
        .and_then(|p| p.get("merchantOrderId"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if order.is_empty() || order.len() > 63 {
        return StatusCode::OK;
    }
    if order.starts_with("AOP") {
        if let Some((mut ord, _)) = state.db.get_doc(&state.db.main_ks, "plan_orders", order).await.ok().flatten() {
            refresh_plan_order(&state, &mut ord).await;
        }
    } else if order.starts_with("AOL") {
        let lo = encode_str_key(order);
        if let Ok(hits) = state
            .db
            .query_idx_docs(&state.db.main_ks, "pay_links", "ords_1", lo, None, None, false, false, Some(1))
            .await
        {
            if let Some((mut d, _)) = hits.into_iter().next() {
                refresh_pay_link(&state, &mut d, true).await;
            }
        }
    }
    StatusCode::OK
}

/// GET /api/plans/pay
pub async fn plan_pay_info(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await { return r; }
    let gw = load_gateway(&state, "root").await;
    let online = gateway_is_set(gw.as_ref());
    let live = gw.as_ref().is_some_and(|g| gbool(g, "live"));
    let bank = gw.as_ref().and_then(|g| g.get_document("bank").ok());
    let upi = gw.as_ref().map(|g| gstr(g, "upi")).unwrap_or_default();
    let own_id = if actor.role == "owner" {
        actor.user_id.clone()
    } else {
        state
            .db
            .get_doc(&state.db.main_ks, "companies", &actor.tenant_id)
            .await
            .ok()
            .flatten()
            .map(|(c, _)| gstr(&c, "own"))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| actor.user_id.clone())
    };
    let orders = state
        .db
        .query_idx_docs(&state.db.main_ks, "plan_orders", "own_1_c_at_-1", encode_str_key(&own_id), None, None, false, false, Some(30))
        .await
        .unwrap_or_default();
    ok_val(
        StatusCode::OK,
        "Plan payments",
        json!({
            "phonepe": online,
            "sandbox": online && !live,
            "owner": actor.role == "owner",
            "bank": bank_doc_to_json(bank),
            "upi": upi,
            "orders": orders.into_iter().map(|(d, _)| plan_order_to_json(&d)).collect::<Vec<_>>(),
        }),
    )
}

/// POST /api/plans/{id}/buy
pub async fn buy_plan(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(plan_id): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) { return r; }
    if let Err(r) = enforce_rate_limit_named(&actor, "plan-buy", 10, 3600, &state.redis).await { return r; }
    if actor.role != "owner" {
        return fail_resp(403, "Only the account owner can buy a plan");
    }
    let plans_open = state
        .db
        .get_doc(&state.db.main_ks, "meta", "site")
        .await
        .ok()
        .flatten()
        .is_some_and(|(d, _)| gbool(&d, "plans"));
    if !plans_open {
        return fail_resp(409, "Plans are not open yet");
    }
    let method = body.get("method").and_then(Value::as_str).unwrap_or("");
    let ref_in = body.get("ref").and_then(Value::as_str).unwrap_or("").trim();
    if method != "phonepe" && method != "bank" {
        return fail_resp(400, "Choose PhonePe or bank transfer");
    }
    if method == "bank" && !valid_ref_word(ref_in) {
        return fail_resp(400, "Enter the transfer's reference (UTR or UPI reference), 6 to 40 letters and digits");
    }
    let Some((plan, _)) = state.db.get_doc(&state.db.main_ks, "plans", &plan_id).await.ok().flatten() else {
        return fail_resp(404, "Plan not found");
    };
    if !gbool(&plan, "on") {
        return fail_resp(404, "Plan not available");
    }
    let amount = gi64(&plan, "price");
    if amount < 100 {
        return fail_resp(409, &format!("{} is free; ask AnnexOne for it from Customer care", gstr(&plan, "name")));
    }
    let days = gi64(&plan, "days").max(1);
    let plan_name = gstr(&plan, "name");
    let co_name = state
        .db
        .get_doc(&state.db.main_ks, "companies", &actor.tenant_id)
        .await
        .ok()
        .flatten()
        .map(|(d, _)| gstr(&d, "name"))
        .unwrap_or_default();
    let gw = load_gateway(&state, "root").await;
    let id = format!("AOP{}", new_uuid().replace('-', "")[..20].to_ascii_uppercase());
    let now = bson_now_ms();
    let mut ord = doc! {
        "_id": &id,
        "own": &actor.user_id,
        "tid": &actor.tenant_id,
        "co_n": &co_name,
        "own_n": &actor.name,
        "plan": &plan_id,
        "plan_n": &plan_name,
        "amt": amount,
        "days": days,
        "m": method,
        "st": if method == "bank" { "claimed" } else { "pending" },
        "c_at": now,
        "u_at": now,
    };
    if method == "bank" {
        let bank_ok = gw
            .as_ref()
            .and_then(|g| g.get_document("bank").ok())
            .is_some_and(|b| !gstr(b, "acc").is_empty());
        let upi_ok = gw.as_ref().is_some_and(|g| !gstr(g, "upi").is_empty());
        if !bank_ok && !upi_ok {
            return fail_resp(409, "AnnexOne takes no bank transfers for plans now; pay with PhonePe");
        }
        let claimed_n = state
            .db
            .query_idx_docs(&state.db.main_ks, "plan_orders", "own_1_c_at_-1", encode_str_key(&actor.user_id), None, None, false, false, Some(50))
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(|(d, _)| gstr(d, "st") == "claimed")
            .count();
        if claimed_n >= 3 {
            return fail_resp(429, "Three transfers already wait for AnnexOne to check them");
        }
        set_s(&mut ord, "ref", &ref_in.to_ascii_uppercase());
        if let Err(e) = state.db.insert_doc(&state.db.main_ks, "plan_orders", &id, &ord).await {
            return AppErr::from(e).into_response("buy_plan");
        }
        return ok_val(StatusCode::CREATED, "Thank you. AnnexOne will turn your plan on once the payment is confirmed.", json!({ "order": plan_order_to_json(&ord) }));
    }
    if !gateway_is_set(gw.as_ref()) {
        return fail_resp(409, "AnnexOne takes no online payments for plans yet");
    }
    set_i(&mut ord, "days", days);
    // Insert pending order BEFORE calling PhonePe so immediate webhooks always find it.
    if let Err(e) = state.db.insert_doc(&state.db.main_ks, "plan_orders", &id, &ord).await {
        return AppErr::from(e).into_response("buy_plan");
    }
    let redirect = format!("{}/plans?order={id}", site_base(&state, &headers));
    let url = match checkout_phonepe(&state, &id, amount, &format!("AnnexOne {plan_name} plan"), &redirect, &actor.tenant_id, &co_name).await {
        Ok(u) if u.starts_with("https://") => u,
        Ok(_) => {
            let _ = state.db.delete_doc(&state.db.main_ks, "plan_orders", &id).await;
            return fail_resp(502, "PhonePe gave no page to pay on; try again");
        }
        Err(e) => {
            let _ = state.db.delete_doc(&state.db.main_ks, "plan_orders", &id).await;
            return fail_resp(422, &e);
        }
    };
    ok_val(StatusCode::CREATED, "Opening PhonePe", json!({ "order": plan_order_to_json(&ord), "redirectUrl": url }))
}

/// GET /api/plans/orders/{id}
pub async fn plan_order(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxPath(id): AxPath<String>,
) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_rate_limit_named(&actor, "plan-order", 60, 60, &state.redis).await { return r; }
    if actor.role != "owner" {
        return fail_resp(403, "Only the account owner can check plan orders");
    }
    let Some((mut ord, _)) = state.db.get_doc(&state.db.main_ks, "plan_orders", &id).await.ok().flatten() else {
        return fail_resp(404, "Order not found");
    };
    if gstr(&ord, "own") != actor.user_id {
        return fail_resp(404, "Order not found");
    }
    refresh_plan_order(&state, &mut ord).await;
    ok_val(StatusCode::OK, "Order", plan_order_to_json(&ord))
}
