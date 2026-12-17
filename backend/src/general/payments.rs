//! Payments through PhonePe, and paid straight to a bank account.
//!
//!   - Payment links (Links → Payment links): a business asks a customer for an amount. The link is AnnexOne's own page,
//!     /pay/<token>, and pays straight into the business's bank account or UPI ID (Settings → Business), which it must
//!     give first: its UPI QR code and bank details, and a form for the customer to send the reference (UTR) of what they
//!     paid. While AnnexOne's PhonePe gateway is on, the page also takes UPI, cards and net banking on PhonePe (Standard
//!     Checkout, on AnnexOne's one merchant account: no business has a Client ID of its own), the link turns Paid by
//!     itself, and the payment is split in AnnexOne's books for the business (the splits below).
//!   - Plans: an account owner buys a plan on the Plans page with root's PhonePe gateway (master console → Plans →
//!     Payments; PhonePe Standard Checkout, checkout/v2), or by bank transfer to root's account, which root approves.
//!     A paid plan becomes the account's subscription at once, added on after the days left of the same plan.
//!
//! Nothing PhonePe says is taken on its word: a webhook (/api/public/phonepe/<company or root>) only makes the API ask
//! PhonePe's status API for that order, as the pages do when someone comes back from paying. A gateway's Client Secret is
//! sealed (AES-256-GCM under the server key, MPIN_KEY) and never sent back.
//!
//! Split payments: AnnexOne has one PhonePe merchant account (root's gateway), and every business's online payments go
//! through it. Each completed payment is split in AnnexOne's books (pay_splits): the amount, AnnexOne's fee (root's
//! FeeBps, a percentage of each payment) and the business's share, the net. Shares stay due until root pays the business
//! out to the bank account or UPI ID in its Settings → Business and records the transfer (a settlement,
//! pay_settlements), which turns those shares settled.

use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::Duration;

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use axum::http::{HeaderValue, Method};
use axum::response::Response;
use bson::spec::BinarySubtype;
use bson::{doc, Binary, Bson, Document};
use hmac::{Hmac, Mac};
use parking_lot::Mutex;
use rand_core::{OsRng, RngCore};
use regex::Regex;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::auth::day_label;
use super::events::notice;
use super::plans::{access_changed, owner_of};
use super::record_ops::rupees;
use super::site::site_flags;
use super::statics::site_base;
use super::store::{get_record, read_company};
use super::util::{bson_i64, cmp_or, new_id, now, short_text};
use super::web::{biz, done, fail, ok, Ctx, Res, E};
use super::{audit, live, A};
use crate::db::{DbError, FindOpts};
use crate::m::{json as api_json, to_bson, to_doc, Time};
use crate::mdl::{BankDetails, Company, Notice, PaidBy, Plan, Settlement, Subscription, NOTICE_PAYMENT, NOTICE_PAYOUT, NOTICE_PLAN};
use crate::model;

model! {
    /// PayGateway is a PhonePe merchant's credentials, a company's (ID: its tid) or root's (ID "root", which also holds
    /// the bank account and UPI ID plans may be paid to directly). Set says a Client Secret is stored; it is never sent.
    pub struct PayGateway {
        id: String => "_id", "-";
        client_id: String => "cid" o, "clientId";
        secret: Option<Binary> => "sec" o, "-";
        version: String => "ver" o, "clientVersion";
        /// live: production; false: PhonePe's sandbox (UAT).
        live: bool => "live" o, "live";
        /// Root only: AnnexOne's fee on each business's online payment, in hundredths of a percent.
        fee_bps: i64 => "fee" o, "feeBps";
        bank: Option<BankDetails> => "bank" o, "bank" o;
        upi: String => "upi" o, "upi" o;
        by: String => "by" o, "updatedBy" o;
        updated_at: Time => "u_at" o, "updatedAt" o;
        set: bool => "-", "set";
    }
}

model! {
    /// PayLink is one payment link: an amount a business asks of someone, paid on its page /pay/<token>. Status: open,
    /// claimed (the payer sent a reference of a direct payment, waiting for the business), paid or cancelled; an open
    /// link past its end is expired. A link on AnnexOne's gateway takes PhonePe too: each try is a checkout order of its
    /// own (orders, newest last, the first being order), its page kept a while in url.
    pub struct PayLink {
        id: String => "_id", "id";
        tenant_id: String => "tid", "-";
        token: String => "tok", "token";
        code: String => "code", "code";
        order: String => "ord", "-";
        amount_paise: i64 => "amt", "amountPaise";
        purpose: String => "purp" o, "purpose";
        customer_id: String => "cus_id" o, "customerId" o;
        name: String => "name" o, "name";
        phone: String => "phone" o, "phone" o;
        email: String => "email" o, "email" o;
        expires_at: Time => "exp", "expiresAt";
        status: String => "st", "status";
        gateway: bool => "gw" o, "gateway";
        orders: Vec<String> => "ords" o, "-";
        url: String => "url" o, "-";
        tried_at: Time => "t_at" o, "-";
        phonepe_url: String => "pp_url" o, "-";
        web_order_id: String => "web_id" o, "webOrderId" o;
        paid: Option<PaidBy> => "paid" o, "paid" o;
        claim: Option<PayClaim> => "claim" o, "claim" o;
        by: String => "by" o, "-";
        by_name: String => "by_n" o, "byName";
        checked_at: Time => "chk" o, "-";
        created_at: Time => "c_at", "createdAt";
        updated_at: Time => "u_at", "updatedAt";
    }
}

model! {
    /// PayClaim is what a payer says they paid directly: the reference (UTR) and their name.
    pub struct PayClaim {
        at: Time => "at", "at";
        reference: String => "ref", "ref";
        name: String => "name" o, "name" o;
        note: String => "note" o, "note" o;
    }
}

model! {
    /// PlanOrder is an account owner buying a plan: state pending (on PhonePe), claimed (paid by bank transfer, waiting
    /// for root), paid, failed or rejected. Its ID is PhonePe's merchantOrderId too.
    pub struct PlanOrder {
        id: String => "_id", "id";
        owner: String => "own", "-";
        tenant_id: String => "tid", "-";
        company: String => "co_n" o, "company" o;
        owner_name: String => "own_n" o, "ownerName" o;
        plan_id: String => "plan", "planId";
        plan_name: String => "plan_n", "planName";
        amount_paise: i64 => "amt", "amountPaise";
        days: i64 => "days" o, "days";
        method: String => "m", "method";
        state: String => "st", "state";
        reference: String => "ref" o, "ref" o;
        reason: String => "why" o, "reason" o;
        paid: Option<PaidBy> => "paid" o, "paid" o;
        ends_at: Option<Time> => "to" o, "endsAt" o;
        created_at: Time => "c_at", "createdAt";
        updated_at: Time => "u_at", "updatedAt";
    }
}

model! {
    /// PaySplit is one payment AnnexOne's gateway took for a business, or one refund of it (negative amounts). Its ID is
    /// the PhonePe order (or refund) it is; state due, settled, or refunded on a payment refunded since.
    pub struct PaySplit {
        id: String => "_id", "id";
        tenant_id: String => "tid", "-";
        company: String => "co_n" o, "company" o;
        source: String => "src", "source";
        source_id: String => "src_id", "-";
        code: String => "code", "code";
        name: String => "name" o, "name" o;
        amount_paise: i64 => "amt", "amountPaise";
        fee_bps: i64 => "fee_bps" o, "feeBps";
        fee_paise: i64 => "fee", "feePaise";
        net_paise: i64 => "net", "netPaise";
        reference: String => "ref" o, "ref" o;
        mode: String => "mode" o, "mode" o;
        state: String => "st", "state";
        settlement_id: String => "stl" o, "settlementId" o;
        paid_at: Time => "at", "paidAt";
        settled_at: Option<Time> => "stl_at" o, "settledAt" o;
    }
}

/// MAX_FEE_BPS: AnnexOne's fee is at most 10% of a payment.
const MAX_FEE_BPS: i64 = 1000;

// ----- PhonePe -----

/// PhonePe is one merchant's credentials, as PhonePe's APIs take them.
struct PhonePe {
    client_id: String,
    secret: String,
    version: String,
    live: bool,
}

/// TOKENS keeps each merchant's O-Bearer token until a minute before it ends: the token and its end in milliseconds.
static TOKENS: LazyLock<Mutex<HashMap<String, (String, i64)>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// PHONEPE_WAIT keeps every PhonePe call under the API's own 12 seconds a request.
const PHONEPE_WAIT: Duration = Duration::from_secs(8);

impl PhonePe {
    /// hosts are PhonePe's authorization and API addresses: production, or the sandbox for both.
    fn hosts(&self) -> (&'static str, &'static str) {
        if self.live {
            ("https://api.phonepe.com/apis/identity-manager", "https://api.phonepe.com/apis/pg")
        } else {
            ("https://api-preprod.phonepe.com/apis/pg-sandbox", "https://api-preprod.phonepe.com/apis/pg-sandbox")
        }
    }

    fn key(&self) -> String {
        hex::encode(Sha256::digest(format!("{}\x00{}\x00{}\x00{}", self.client_id, self.secret, self.version, self.live)))
    }

    /// token is an O-Bearer token for these credentials, kept until a minute before it ends.
    async fn token(&self, a: &A) -> Result<String, E> {
        let key = self.key();
        if let Some((t, until)) = TOKENS.lock().get(&key).cloned() {
            if now().ms() + 60_000 < until {
                return Ok(t);
            }
        }
        let (auth, _) = self.hosts();
        let form = [("client_id", self.client_id.as_str()), ("client_secret", self.secret.as_str()), ("client_version", self.version.as_str()), ("grant_type", "client_credentials")]
            .iter()
            .map(|(k, v)| format!("{k}={}", urlencoding::encode(v)))
            .collect::<Vec<_>>()
            .join("&");
        let res = a
            .http
            .post(format!("{auth}/v1/oauth/token"))
            .timeout(PHONEPE_WAIT)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(form)
            .send()
            .await
            .map_err(|_| biz("PhonePe could not be reached; try again in a moment"))?;
        let status = res.status().as_u16();
        let body = res.bytes().await.unwrap_or_default();
        if status / 100 != 2 {
            return Err(phonepe_error(status, &body));
        }
        let out: Value = serde_json::from_slice(&body).unwrap_or_default();
        let token = out["access_token"].as_str().unwrap_or_default().to_string();
        if token.is_empty() {
            return Err(biz("PhonePe gave no token; check the credentials"));
        }
        let ends = out["expires_at"].as_i64().unwrap_or(0) * 1000;
        let until = if ends == 0 || ends < now().ms() { now().ms() + 10 * 60_000 } else { ends };
        TOKENS.lock().insert(key, (token.clone(), until));
        Ok(token)
    }

    /// call sends one JSON call to PhonePe's API (path from /checkout or /payments) and gives its answer.
    async fn call(&self, a: &A, method: Method, path: &str, body: Option<&Value>) -> Result<Value, E> {
        for attempt in 0..2 {
            let tok = self.token(a).await?;
            let (_, api) = self.hosts();
            let mut req = a
                .http
                .request(method.clone(), format!("{api}{path}"))
                .timeout(PHONEPE_WAIT)
                .header("Content-Type", "application/json")
                .header("Accept", "application/json")
                .header("Authorization", format!("O-Bearer {tok}"));
            if let Some(b) = body {
                req = req.body(serde_json::to_vec(b).unwrap_or_default());
            }
            let res = req.send().await.map_err(|_| biz("PhonePe could not be reached; try again in a moment"))?;
            let status = res.status().as_u16();
            let raw = res.bytes().await.unwrap_or_default();
            // A token PhonePe ended early: forget it and ask for a new one, once.
            if status == 401 && attempt == 0 {
                TOKENS.lock().remove(&self.key());
                continue;
            }
            if status / 100 != 2 {
                return Err(phonepe_error(status, &raw));
            }
            return serde_json::from_slice(&raw).map_err(|_| biz("PhonePe's answer could not be read"));
        }
        Err(biz("PhonePe did not accept the credentials"))
    }
}

/// phonepe_error is PhonePe's answer to a call that did not work, in words for the person.
fn phonepe_error(status: u16, body: &[u8]) -> E {
    let e: Value = serde_json::from_slice(body).unwrap_or_default();
    let message = e["message"].as_str().unwrap_or_default();
    if status == 401 || e["code"].as_str() == Some("401") {
        biz("PhonePe did not accept the Client ID, Client Secret and Client Version; check them, and that Sandbox or Live matches them")
    } else if !message.is_empty() {
        biz(format!("PhonePe: {}", short_text(message, 200)))
    } else {
        biz(format!("PhonePe answered {status}; try again in a moment"))
    }
}

/// completed is the payment that completed an order, from PhonePe's status: its time, transaction ID and mode.
fn completed(st: &Value) -> PaidBy {
    let mut paid = PaidBy { at: now(), method: "phonepe".into(), ..Default::default() };
    for d in st["paymentDetails"].as_array().into_iter().flatten() {
        if d["state"].as_str() == Some("COMPLETED") {
            paid.reference = short_text(d["transactionId"].as_str().unwrap_or_default(), 80);
            paid.mode = short_text(d["paymentMode"].as_str().unwrap_or_default(), 30);
            if let Some(ts) = d["timestamp"].as_i64().filter(|t| *t > 0) {
                paid.at = Time::from_ms(ts);
            }
        }
    }
    paid
}

// ----- gateways, sealed -----

fn pay_aead(a: &A) -> Aes256Gcm {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&a.pin_secret).expect("an HMAC takes a key of any length");
    mac.update(b"annexprime payment gateway v1");
    Aes256Gcm::new_from_slice(&mac.finalize().into_bytes()).expect("an HMAC-SHA256 is 32 bytes")
}

/// seal_secret seals a Client Secret under the server key, bound to whose gateway it is: the nonce, then the sealed text.
fn seal_secret(a: &A, id: &str, secret: &str) -> Vec<u8> {
    let mut nonce = [0u8; 12];
    OsRng.fill_bytes(&mut nonce);
    let sealed = pay_aead(a).encrypt(Nonce::from_slice(&nonce), Payload { msg: secret.as_bytes(), aad: id.as_bytes() }).unwrap_or_default();
    [nonce.as_slice(), &sealed].concat()
}

fn open_secret(a: &A, id: &str, sealed: Option<&Binary>) -> String {
    let Some(sealed) = sealed.map(|b| b.bytes.as_slice()).filter(|b| b.len() >= 12) else { return String::new() };
    match pay_aead(a).decrypt(Nonce::from_slice(&sealed[..12]), Payload { msg: &sealed[12..], aad: id.as_bytes() }) {
        Ok(plain) => String::from_utf8(plain).unwrap_or_default(),
        Err(_) => {
            tracing::warn!("payments: the gateway secret of {id} does not open");
            String::new()
        }
    }
}

/// gateway is the stored gateway of id (a company's tid, or "root"); a blank one when there is none.
async fn gateway(a: &A, id: &str) -> Result<PayGateway, DbError> {
    let Some(mut g) = a.db.collection("pay_gateways").find_one_as::<PayGateway>(doc! {"_id": id}, FindOpts::new()).await? else {
        return Ok(PayGateway { id: id.into(), ..Default::default() });
    };
    g.set = g.secret.as_ref().is_some_and(|s| !s.bytes.is_empty()) && !g.client_id.is_empty();
    Ok(g)
}

/// phonepe_of is id's PhonePe credentials, or None when it has none.
async fn phonepe_of(a: &A, id: &str) -> Result<Option<PhonePe>, DbError> {
    let g = gateway(a, id).await?;
    if !g.set {
        return Ok(None);
    }
    let secret = open_secret(a, id, g.secret.as_ref());
    if secret.is_empty() {
        return Ok(None);
    }
    Ok(Some(PhonePe { client_id: g.client_id, secret, version: cmp_or(&[&g.version, "1"]).to_string(), live: g.live }))
}

fn re(s: &str) -> Regex {
    Regex::new(s).expect("a fixed pattern")
}

static CLIENT_ID_WORD: LazyLock<Regex> = LazyLock::new(|| re(r"^[A-Za-z0-9_.-]{4,100}$"));
static VERSION_WORD: LazyLock<Regex> = LazyLock::new(|| re(r"^[0-9]{1,6}$"));
static UPI_WORD: LazyLock<Regex> = LazyLock::new(|| re(r"^[a-zA-Z0-9._-]{2,64}@[a-zA-Z0-9.]{2,64}$"));
static ACCOUNT_WORD: LazyLock<Regex> = LazyLock::new(|| re(r"^[0-9]{6,20}$"));
static IFSC_WORD: LazyLock<Regex> = LazyLock::new(|| re(r"^[A-Z]{4}0[A-Z0-9]{6}$"));
static REF_WORD: LazyLock<Regex> = LazyLock::new(|| re(r"^[A-Za-z0-9 /_-]{6,40}$"));

/// GatewayIn is a gateway as the master console sends it; a blank secret keeps the stored one.
#[derive(Deserialize, Default)]
#[serde(default)]
struct GatewayIn {
    #[serde(rename = "clientId")]
    client_id: String,
    #[serde(rename = "clientSecret")]
    secret: String,
    #[serde(rename = "clientVersion")]
    version: String,
    live: bool,
    bank: Option<BankDetails>,
    upi: Option<String>,
    #[serde(rename = "feeBps")]
    fee_bps: Option<i64>,
}

/// save_gateway checks a gateway (a token from PhonePe proves the credentials) and stores it under id.
async fn save_gateway(a: &A, c: &Ctx, id: &str, with_bank: bool) -> Res {
    let i: GatewayIn = c.bind("Invalid payment settings")?;
    let old = gateway(a, id).await?;
    let (client_id, secret_in, version) = (i.client_id.trim(), i.secret.trim(), cmp_or(&[i.version.trim(), "1"]));
    let mut set = doc! {"by": &c.actor().name, "u_at": now().bson()};
    let mut unset = Document::new();
    if client_id.is_empty() {
        for k in ["cid", "sec", "ver", "live"] {
            unset.insert(k, "");
        }
    } else {
        if !CLIENT_ID_WORD.is_match(client_id) || !VERSION_WORD.is_match(version) || secret_in.len() > 200 {
            return Err(fail(400, "Enter the Client ID, Client Secret and Client Version from PhonePe's dashboard (Developer Settings)"));
        }
        let mut secret = secret_in.to_string();
        if secret.is_empty() && old.client_id == client_id {
            secret = open_secret(a, id, old.secret.as_ref());
        }
        if secret.is_empty() {
            return Err(fail(400, "Enter the Client Secret"));
        }
        let pp = PhonePe { client_id: client_id.into(), secret, version: version.into(), live: i.live };
        pp.token(a).await?;
        set.insert("cid", client_id);
        set.insert("sec", Binary { subtype: BinarySubtype::Generic, bytes: seal_secret(a, id, &pp.secret) });
        set.insert("ver", version);
        set.insert("live", i.live);
    }
    if with_bank {
        if let Some(b) = &i.bank {
            let b = BankDetails { name: short_text(&b.name, 80), holder: short_text(&b.holder, 100), account: b.account.replace(' ', ""), ifsc: b.ifsc.trim().to_uppercase(), branch: short_text(&b.branch, 80) };
            if (!b.account.is_empty() && !ACCOUNT_WORD.is_match(&b.account)) || (!b.ifsc.is_empty() && !IFSC_WORD.is_match(&b.ifsc)) || b.account.is_empty() != b.ifsc.is_empty() {
                return Err(fail(400, "A bank account is its number (6–20 digits) with its IFSC (like SBIN0001234)"));
            }
            if b.account.is_empty() {
                unset.insert("bank", "");
            } else {
                set.insert("bank", to_bson(&b));
            }
        }
        if let Some(fee) = i.fee_bps {
            if !(0..=MAX_FEE_BPS).contains(&fee) {
                return Err(fail(400, "AnnexOne's fee is 0–10% of a payment"));
            }
            set.insert("fee", fee);
        }
        if let Some(upi) = &i.upi {
            let v = upi.trim();
            if v.is_empty() {
                unset.insert("upi", "");
            } else if !UPI_WORD.is_match(v) {
                return Err(fail(400, "Enter a UPI ID like shop@okaxis, or leave it blank"));
            } else {
                set.insert("upi", v);
            }
        }
    }
    let mut update = doc! {"$set": set};
    if !unset.is_empty() {
        update.insert("$unset", unset);
    }
    a.db.collection("pay_gateways").upsert_one(doc! {"_id": id}, update).await?;
    if let Err(e) = audit::change(a, c, "changed payment settings", "pay_gateways", id, cmp_or(&[client_id, "PhonePe removed"]), None, None).await {
        tracing::warn!("activity log: {e}");
    }
    let g = gateway(a, id).await.unwrap_or_default();
    let words = if g.set { format!("PhonePe is connected ({})", if g.live { "live" } else { "sandbox" }) } else { "Payment settings saved".into() };
    ok(200, &words, &g)
}

// ----- payment links -----

const PAY_ALPHABET: &str = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// random_word is n letters drawn evenly from the alphabet with the system's random source.
fn random_word(n: usize, alphabet: &str) -> String {
    let letters = alphabet.as_bytes();
    let len = letters.len() as u32;
    // Draws at or past the last whole run of the alphabet are thrown back, so no letter comes up more often.
    let limit = u32::MAX - u32::MAX % len;
    (0..n)
        .map(|_| loop {
            let v = OsRng.next_u32();
            if v < limit {
                break letters[(v % len) as usize] as char;
            }
        })
        .collect()
}

/// shown is a link as its business reads it: expired when open past its end.
fn shown(mut l: PayLink) -> PayLink {
    if (l.status == "open" || l.status == "claimed") && now().ms() > l.expires_at.ms() && l.paid.is_none() {
        l.status = "expired".into();
    }
    l
}

/// direct_to: false when a company has neither a bank account nor a UPI ID to be paid directly to.
fn direct_to(co: &Company) -> bool {
    !co.upi.is_empty() || co.bank.as_ref().is_some_and(|b| !b.account.is_empty() && !b.ifsc.is_empty())
}

/// list_pay_links: GET /api/paylinks, the newest 300.
pub async fn list_pay_links(a: A, c: Ctx) -> Res {
    let links: Vec<PayLink> = a.db.collection("pay_links").find_as(doc! {"tid": c.tenant()}, FindOpts::new().sort(doc! {"c_at": -1}).limit(300)).await?;
    let links: Vec<PayLink> = links.into_iter().map(shown).collect();
    ok(200, &format!("{} payment links", links.len()), &links)
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct LinkIn {
    amount_paise: i64,
    purpose: String,
    customer_id: String,
    name: String,
    phone: String,
    email: String,
    days: i64,
}

/// create_pay_link: POST /api/paylinks {amountPaise, purpose, customerId, name, phone, email, days}.
pub async fn create_pay_link(a: A, c: Ctx) -> Res {
    let mut i: LinkIn = c.bind("Invalid payment link")?;
    (i.purpose, i.name, i.email) = (short_text(&i.purpose, 200), short_text(&i.name, 100), i.email.trim().to_lowercase());
    i.phone = phone_digits(&i.phone);
    if !(100..=100_000_000).contains(&i.amount_paise) {
        return Err(fail(400, "Ask for ₹1 to ₹10,00,000"));
    } else if !(1..=30).contains(&i.days) {
        return Err(fail(400, "A payment link stays open for 1 to 30 days"));
    } else if !i.phone.is_empty() && i.phone.len() != 10 {
        return Err(fail(400, "A phone number is 10 digits"));
    } else if !i.email.is_empty() && !i.email.contains('@') {
        return Err(fail(400, "Enter a valid email, or leave it blank"));
    }
    let tid = c.tenant().to_string();
    let co = read_company(&a, &tid).await?;
    if !direct_to(&co) {
        return Err(fail(409, "First add the bank account or UPI ID payments go to, in Settings → Business"));
    }
    if !i.customer_id.is_empty() {
        let Ok(cus) = get_record(&a, &tid, "customers", &i.customer_id).await else { return Err(fail(400, "Choose a customer of this company")) };
        if i.name.is_empty() {
            i.name = cus.name.clone();
        }
        if i.phone.is_empty() {
            if let Some(p) = cus.phones.first() {
                let p = p.replace(' ', "");
                i.phone = p.strip_prefix("+91").unwrap_or(&p).to_string();
            }
        }
        if i.email.is_empty() {
            i.email = cus.email.clone();
        }
    }
    let (n, u) = (now(), c.actor());
    let mut l = PayLink {
        id: new_id(),
        tenant_id: tid.clone(),
        token: random_word(22, &format!("{PAY_ALPHABET}abcdefghijkmnopqrstuvwxyz")),
        code: format!("PAY-{}", random_word(6, PAY_ALPHABET)),
        order: format!("AOL{}", random_word(20, PAY_ALPHABET)),
        amount_paise: i.amount_paise,
        purpose: i.purpose,
        customer_id: i.customer_id,
        name: i.name,
        phone: i.phone,
        email: i.email,
        expires_at: Time::from_ms(n.ms() + i.days * 86_400_000),
        status: "open".into(),
        by: u.id.clone(),
        by_name: u.name.clone(),
        created_at: n,
        updated_at: n,
        ..Default::default()
    };
    // PhonePe through AnnexOne's gateway, when it is on: the payer opens a checkout from the link's page.
    l.gateway = online_for(&a, &co).await;
    a.db.collection("pay_links").insert_one(to_doc(&l)).await?;
    let detail = format!("{} · {} · {}", l.code, rupees(l.amount_paise), cmp_or(&[&l.name, "anyone"]));
    if let Err(e) = audit::change(&a, &c, "made payment link", "pay_links", &l.id, &detail, None, Some(&audit::snap(&l))).await {
        tracing::warn!("activity log: {e}");
    }
    live::changed(&a, &tid, "paylinks", "");
    ok(201, &format!("Payment link {} made", l.code), &l)
}

/// phone_digits is an Indian phone number as its last ten digits, without +91 or a leading 0.
fn phone_digits(phone: &str) -> String {
    let d: String = phone.chars().filter(char::is_ascii_digit).collect();
    let d = d.strip_prefix("91").unwrap_or(&d);
    let d = d.strip_prefix('0').unwrap_or(d);
    d[d.len().saturating_sub(10)..].to_string()
}

/// pay_link_of is the company's link the route names.
async fn pay_link_of(a: &A, c: &Ctx) -> Result<PayLink, Response> {
    match a.db.collection("pay_links").find_one_as::<PayLink>(doc! {"_id": c.param("id"), "tid": c.tenant()}, FindOpts::new()).await {
        Ok(Some(l)) => Ok(l),
        _ => Err(fail(404, "This payment link is not there any more")),
    }
}

/// refresh_pay_link asks PhonePe how a link's tries stand, at most every 15 seconds unless forced, and marks it paid
/// when one completed. A link cancelled while a try was open is asked too for 30 minutes, as that try may still be paid.
async fn refresh_pay_link(a: &A, l: &mut PayLink, force: bool) -> Result<(), E> {
    let t = now();
    let recent = t.ms() - l.tried_at.ms() < 30 * 60_000;
    if l.orders.is_empty() || l.status == "paid" || (l.status == "cancelled" && !recent) || (!force && t.ms() - l.checked_at.ms() < 15_000) {
        return Ok(());
    }
    let _ = a.db.collection("pay_links").update_one(doc! {"_id": &l.id}, doc! {"$set": {"chk": t.bson()}}).await;
    l.checked_at = t;
    let Some((order, paid)) = first_paid(a, &l.orders).await? else { return Ok(()) };
    if mark_link_paid(a, l, paid.clone()).await {
        let (tid, id, code, name) = (l.tenant_id.clone(), l.id.clone(), l.code.clone(), l.name.clone());
        record_split(a, &tid, &id, &code, &name, &order, l.amount_paise, &paid).await;
    }
    Ok(())
}

/// mark_link_paid marks a link paid once, and tells the business.
async fn mark_link_paid(a: &A, l: &mut PayLink, paid: PaidBy) -> bool {
    let mut from = vec!["open", "claimed"];
    if paid.method == "phonepe" {
        // Money PhonePe took is paid, whatever the link said meanwhile.
        from.push("cancelled");
    }
    let res = a.db.collection("pay_links").update_one(doc! {"_id": &l.id, "st": {"$in": from}}, doc! {"$set": {"st": "paid", "paid": to_bson(&paid), "u_at": now().bson()}}).await;
    if !res.is_ok_and(|r| r.modified > 0) {
        return false;
    }
    let how = match paid.method.as_str() {
        "phonepe" => "on PhonePe",
        "upi" => "by UPI",
        "bank" => "by bank transfer",
        "cash" => "in cash",
        _ => "",
    };
    l.status = "paid".into();
    l.paid = Some(paid);
    let text = format!("{} paid {} {how} on payment link {}", cmp_or(&[&l.name, "A customer"]), rupees(l.amount_paise), l.code);
    notice(a, &l.tenant_id, Notice { kind: NOTICE_PAYMENT.into(), text, link: "/links?tab=pay".into(), from: l.name.clone(), reference: l.code.clone(), ..Default::default() }, false).await;
    live::changed(a, &l.tenant_id, "paylinks", "");
    true
}

/// check_pay_link: POST /api/paylinks/:id/check asks PhonePe again.
pub async fn check_pay_link(a: A, c: Ctx) -> Res {
    let mut l = pay_link_of(&a, &c).await?;
    refresh_pay_link(&a, &mut l, true).await?;
    let l = shown(l);
    let words = match l.status.as_str() {
        "paid" => "Paid",
        "cancelled" => "Cancelled",
        "claimed" => "The customer says they paid directly; check your bank and mark it paid",
        _ => "Not paid yet",
    };
    ok(200, words, &l)
}

/// cancel_pay_link: POST /api/paylinks/:id/cancel closes an open link.
pub async fn cancel_pay_link(a: A, c: Ctx) -> Res {
    let mut l = pay_link_of(&a, &c).await?;
    if l.status == "paid" || l.status == "cancelled" {
        return Err(fail(409, format!("This link is {} already", l.status)));
    }
    // A try open on PhonePe may have been paid meanwhile: say so rather than cancel.
    if refresh_pay_link(&a, &mut l, true).await.is_ok() && l.status == "paid" {
        return Err(fail(409, "This link was paid meanwhile"));
    }
    a.db.collection("pay_links").update_one(doc! {"_id": &l.id, "st": {"$in": ["open", "claimed"]}}, doc! {"$set": {"st": "cancelled", "u_at": now().bson()}}).await?;
    live::changed(&a, c.tenant(), "paylinks", "");
    done(200, &format!("Payment link {} cancelled", l.code))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct MarkIn {
    method: String,
    #[serde(rename = "ref")]
    reference: String,
}

/// mark_pay_link: POST /api/paylinks/:id/paid {method: upi|bank|cash, ref}: the business got the money directly.
pub async fn mark_pay_link(a: A, c: Ctx) -> Res {
    let i = c.json::<MarkIn>().ok().filter(|i| matches!(i.method.as_str(), "upi" | "bank" | "cash") && i.reference.len() <= 40);
    let Some(i) = i else { return Err(fail(400, "Say how it was paid: UPI, bank transfer or cash, with its reference if any")) };
    let mut l = pay_link_of(&a, &c).await?;
    if l.status != "open" && l.status != "claimed" {
        return Err(fail(409, format!("This link is {} already", l.status)));
    }
    let mut reference = i.reference.trim().to_string();
    if reference.is_empty() {
        if let Some(cl) = &l.claim {
            reference = cl.reference.clone();
        }
    }
    let paid = PaidBy { at: now(), method: i.method, reference, by: c.actor().name.clone(), ..Default::default() };
    if !mark_link_paid(&a, &mut l, paid).await {
        return Err(fail(409, "This link changed meanwhile; reload it"));
    }
    ok(200, &format!("Payment link {} marked paid", l.code), &l)
}

// ----- the payment page, /pay/<token> -----

async fn link_by_token(a: &A, token: &str) -> Option<PayLink> {
    if token.len() < 16 || token.len() > 40 {
        return None;
    }
    a.db.collection("pay_links").find_one_as::<PayLink>(doc! {"tok": token}, FindOpts::new()).await.ok().flatten()
}

/// public_pay_link: GET /api/public/pay/:token, what the payer sees: the business, the amount, and how to pay it.
pub async fn public_pay_link(a: A, c: Ctx) -> Res {
    let Some(mut l) = link_by_token(&a, c.param("token")).await else { return Err(fail(404, "This payment link does not exist")) };
    if let Err(e) = refresh_pay_link(&a, &mut l, false).await {
        tracing::warn!("payments: checking {}: {e}", l.code);
    }
    let co = read_company(&a, &l.tenant_id).await?;
    let l = shown(l);
    let mut page = json!({"code": l.code, "amountPaise": l.amount_paise, "purpose": l.purpose, "name": l.name, "status": l.status,
        "expiresAt": api_json(&l.expires_at), "createdAt": api_json(&l.created_at),
        "business": {"name": co.name, "city": co.city, "state": co.state, "phone": co.phone, "gstin": co.gstin}});
    if let Some(p) = &l.paid {
        page["paid"] = json!({"at": api_json(&p.at), "method": p.method});
    }
    if let Some(cl) = &l.claim {
        page["claim"] = json!({"at": api_json(&cl.at), "ref": cl.reference});
    }
    if l.status == "open" || l.status == "claimed" {
        if l.gateway && online_for(&a, &co).await {
            page["phonepe"] = json!(true);
        }
        if !co.upi.is_empty() {
            let holder = co.bank.as_ref().map(|b| b.holder.as_str()).unwrap_or_default();
            page["upi"] = json!({"vpa": co.upi, "name": cmp_or(&[holder, &co.name])});
        }
        if let Some(b) = co.bank.as_ref().filter(|b| !b.account.is_empty()) {
            page["bank"] = api_json(b);
        }
    }
    let mut r = ok(200, "Payment", &page)?;
    r.headers_mut().insert("cache-control", HeaderValue::from_static("no-store"));
    r.headers_mut().insert("x-robots-tag", HeaderValue::from_static("noindex, nofollow"));
    Ok(r)
}

/// pay_link_checkout: POST /api/public/pay/:token/phonepe opens PhonePe for the link on AnnexOne's gateway and gives
/// its page. A try made in the last 15 minutes is given again, so a second tap does not make a second order; a link
/// takes up to 10 tries.
pub async fn pay_link_checkout(a: A, c: Ctx) -> Res {
    let Some(mut l) = link_by_token(&a, c.param("token")).await else { return Err(fail(404, "This payment link does not exist")) };
    if let Err(e) = refresh_pay_link(&a, &mut l, true).await {
        tracing::warn!("payments: checking {}: {e}", l.code);
    }
    let s = shown(l.clone()).status;
    if s != "open" && s != "claimed" {
        return Err(fail(409, format!("This payment link is {s}")));
    }
    let co = read_company(&a, &l.tenant_id).await?;
    if !l.gateway || !online_for(&a, &co).await {
        return Err(fail(409, format!("This link takes direct payments only; pay {} by UPI or bank transfer", co.name)));
    }
    if !l.url.is_empty() && now().ms() - l.tried_at.ms() < 15 * 60_000 {
        return ok(200, "Opening PhonePe", &json!({"redirectUrl": l.url}));
    }
    if l.orders.len() >= 10 {
        return Err(fail(429, format!("This link was tried many times; pay by UPI or bank transfer, or ask {} for a new one", co.name)));
    }
    let order = if l.orders.is_empty() { l.order.clone() } else { format!("{}-{}", l.order, l.orders.len() + 1) };
    let message = if l.purpose.is_empty() { format!("Payment to {}", co.name) } else { l.purpose.clone() };
    let page = checkout(&a, &order, l.amount_paise, &message, &format!("{}/pay/{}", site_base(&a, &c), l.token), &co).await?;
    a.db.collection("pay_links").update_one(doc! {"_id": &l.id}, doc! {"$push": {"ords": &order}, "$set": {"url": &page, "t_at": now().bson()}}).await?;
    ok(200, "Opening PhonePe", &json!({"redirectUrl": page}))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ClaimIn {
    #[serde(rename = "ref")]
    reference: String,
    name: String,
    note: String,
}

/// claim_pay_link: POST /api/public/pay/:token/claim {ref, name, note}: the payer paid directly and gives the reference.
pub async fn claim_pay_link(a: A, c: Ctx) -> Res {
    let i = c.json::<ClaimIn>().ok().filter(|i| REF_WORD.is_match(i.reference.trim()) && i.name.len() <= 100 && i.note.len() <= 300);
    let Some(i) = i else { return Err(fail(400, "Enter the payment's reference (UTR or UPI reference), 6 to 40 letters and digits")) };
    let Some(l) = link_by_token(&a, c.param("token")).await else { return Err(fail(404, "This payment link does not exist")) };
    let s = shown(l.clone()).status;
    if s != "open" && s != "claimed" {
        return Err(fail(409, format!("This payment link is {s}")));
    }
    let claim = PayClaim { at: now(), reference: i.reference.trim().to_uppercase(), name: short_text(&i.name, 100), note: short_text(&i.note, 300) };
    a.db.collection("pay_links")
        .update_one(doc! {"_id": &l.id, "st": {"$in": ["open", "claimed"]}}, doc! {"$set": {"st": "claimed", "claim": to_bson(&claim), "u_at": claim.at.bson()}})
        .await?;
    let text = format!(
        "{} says they paid {} directly for {} (reference {}); check your bank, then mark it paid",
        cmp_or(&[&claim.name, &l.name, "A customer"]),
        rupees(l.amount_paise),
        l.code,
        claim.reference
    );
    let from = cmp_or(&[&claim.name, &l.name]).to_string();
    notice(&a, &l.tenant_id, Notice { kind: NOTICE_PAYMENT.into(), text, link: "/links?tab=pay".into(), from, reference: l.code.clone(), ..Default::default() }, false).await;
    live::changed(&a, &l.tenant_id, "paylinks", "");
    done(200, "Thank you. The business will confirm your payment once it reaches them.")
}

/// phonepe_webhook: POST /api/public/phonepe/root (AnnexOne's gateway; /phonepe/<a company> from before v1.20 is heard
/// the same), PhonePe telling of an order. Its word is not taken: the order's status is asked of PhonePe's API, so a
/// made-up call changes nothing. The order's ID says what it pays: AOP a plan, AOL a payment link.
pub async fn phonepe_webhook(a: A, c: Ctx) -> Res {
    let empty = || {
        let mut r = Response::default();
        *r.status_mut() = axum::http::StatusCode::OK;
        r
    };
    // At most 64 KB is read, as PhonePe's calls are small.
    let v: Value = if c.body.len() > 1 << 16 { Value::Null } else { c.json().unwrap_or_default() };
    let order = v["payload"]["merchantOrderId"].as_str().unwrap_or_default().trim().to_string();
    if order.is_empty() || order.len() > 63 {
        return Ok(empty());
    }
    // The check goes on for up to 30 seconds even when PhonePe stops waiting for the answer.
    let work = async move {
        if order.starts_with("AOP") {
            if let Ok(Some(mut o)) = a.db.collection("plan_orders").find_one_as::<PlanOrder>(doc! {"_id": &order}, FindOpts::new()).await {
                if let Err(e) = refresh_plan_order(&a, &mut o).await {
                    tracing::warn!("payments: webhook for plan order {order}: {e}");
                }
            }
        } else if order.starts_with("AOL") {
            if let Ok(Some(mut l)) = a.db.collection("pay_links").find_one_as::<PayLink>(doc! {"ords": &order}, FindOpts::new()).await {
                if let Err(e) = refresh_pay_link(&a, &mut l, true).await {
                    tracing::warn!("payments: webhook for link {}: {e}", l.code);
                }
            }
        }
    };
    let _ = tokio::spawn(tokio::time::timeout(Duration::from_secs(30), work)).await;
    Ok(empty())
}

// ----- plans -----

/// plan_pay_info: GET /api/plans/pay, how plans can be paid now and the account's orders.
pub async fn plan_pay_info(a: A, c: Ctx) -> Res {
    let g = gateway(&a, "root").await?;
    let owner = owner_of(&a, c.tenant()).await?;
    let orders: Vec<PlanOrder> = a.db.collection("plan_orders").find_as(doc! {"own": &owner}, FindOpts::new().sort(doc! {"c_at": -1}).limit(30)).await?;
    let mut info = json!({"phonepe": g.set, "sandbox": g.set && !g.live, "orders": api_json(&orders), "owner": c.actor().role == "owner"});
    if let Some(b) = g.bank.as_ref().filter(|b| !b.account.is_empty()) {
        info["bank"] = api_json(b);
    }
    if !g.upi.is_empty() {
        info["upi"] = json!(g.upi);
    }
    ok(200, "Plan payments", &info)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct BuyIn {
    method: String,
    #[serde(rename = "ref")]
    reference: String,
}

/// buy_plan: POST /api/plans/:id/buy {method: phonepe | bank, ref}: the owner pays for a plan. PhonePe answers with the
/// page to pay on; a bank transfer's reference waits for root to approve it.
pub async fn buy_plan(a: A, c: Ctx) -> Res {
    let Some(i) = c.json::<BuyIn>().ok().filter(|i| i.method == "phonepe" || i.method == "bank") else {
        return Err(fail(400, "Pay with PhonePe, or by bank transfer with its reference"));
    };
    let u = c.actor();
    if u.role != "owner" {
        return Err(fail(403, "Only the account's owner buys a plan"));
    }
    if !site_flags(&a).await.plans_page {
        return Err(fail(409, "Plans are not open yet"));
    }
    let p = a.db.collection("plans").find_one_as::<Plan>(doc! {"_id": c.param("id"), "on": true}, FindOpts::new()).await;
    let Ok(Some(p)) = p else { return Err(fail(404, "This plan is not offered now")) };
    if p.price_paise < 100 {
        return Err(fail(409, format!("{} is free; ask AnnexOne for it from Customer care", p.name)));
    }
    let owner = owner_of(&a, c.tenant()).await?;
    let co = read_company(&a, c.tenant()).await.unwrap_or_default();
    let n = now();
    let mut o = PlanOrder {
        id: format!("AOP{}", random_word(20, PAY_ALPHABET)),
        owner,
        tenant_id: c.tenant().into(),
        company: co.name.clone(),
        owner_name: u.name.clone(),
        plan_id: p.id.clone(),
        plan_name: p.name.clone(),
        amount_paise: p.price_paise,
        days: p.days,
        method: i.method.clone(),
        created_at: n,
        updated_at: n,
        ..Default::default()
    };
    let g = gateway(&a, "root").await?;
    if i.method == "bank" {
        let reference = i.reference.trim().to_uppercase();
        if !REF_WORD.is_match(&reference) {
            return Err(fail(400, "Enter the transfer's reference (UTR), 6 to 40 letters and digits"));
        }
        if g.bank.as_ref().is_none_or(|b| b.account.is_empty()) && g.upi.is_empty() {
            return Err(fail(409, "AnnexOne takes no bank transfers for plans now; pay with PhonePe"));
        }
        if a.db.collection("plan_orders").count(doc! {"own": &o.owner, "st": "claimed"}).await.unwrap_or(0) >= 3 {
            return Err(fail(429, "Three transfers already wait for AnnexOne to check them"));
        }
        (o.state, o.reference) = ("claimed".into(), reference);
        a.db.collection("plan_orders").insert_one(to_doc(&o)).await?;
        return ok(201, &format!("Thank you. AnnexOne starts {} once the transfer reaches it; you will see a notice.", p.name), &json!({"order": api_json(&o)}));
    }
    let Some(pp) = phonepe_of(&a, "root").await? else { return Err(fail(409, "AnnexOne takes no online payments for plans yet")) };
    o.state = "pending".into();
    let body = json!({"merchantOrderId": o.id, "amount": o.amount_paise, "expireAfter": 1200, "metaInfo": {"udf1": p.id, "udf2": short_text(&co.name, 200)},
        "paymentFlow": {"type": "PG_CHECKOUT", "message": format!("AnnexOne {}", p.name), "merchantUrls": {"redirectUrl": format!("{}/plans?order={}", site_base(&a, &c), o.id)}}});
    let out = pp.call(&a, Method::POST, "/checkout/v2/pay", Some(&body)).await?;
    let url = out["redirectUrl"].as_str().unwrap_or_default();
    if !url.starts_with("https://") {
        return Err(fail(502, "PhonePe gave no page to pay on; try again"));
    }
    a.db.collection("plan_orders").insert_one(to_doc(&o)).await?;
    ok(201, "Opening PhonePe", &json!({"order": api_json(&o), "redirectUrl": url}))
}

/// plan_order: GET /api/plans/orders/:id, an order of the account's, asked of PhonePe again while it is pending.
pub async fn plan_order(a: A, c: Ctx) -> Res {
    let owner = owner_of(&a, c.tenant()).await?;
    let o = a.db.collection("plan_orders").find_one_as::<PlanOrder>(doc! {"_id": c.param("id"), "own": &owner}, FindOpts::new()).await;
    let Ok(Some(mut o)) = o else { return Err(fail(404, "This order is not there")) };
    refresh_plan_order(&a, &mut o).await?;
    let words = match o.state.as_str() {
        "paid" => format!("{} is on", o.plan_name),
        "failed" => "The payment did not go through".into(),
        "pending" => "Waiting for PhonePe".into(),
        "claimed" => "Waiting for AnnexOne to check the transfer".into(),
        "rejected" => "AnnexOne turned the transfer down".into(),
        _ => String::new(),
    };
    ok(200, &words, &o)
}

/// refresh_plan_order asks PhonePe how a pending order stands, and starts the plan once it is paid.
async fn refresh_plan_order(a: &A, o: &mut PlanOrder) -> Result<(), E> {
    if o.state != "pending" || o.method != "phonepe" {
        return Ok(());
    }
    let Some(pp) = phonepe_of(a, "root").await? else { return Ok(()) };
    let st = pp.call(a, Method::GET, &format!("/checkout/v2/order/{}/status?details=true", urlencoding::encode(&o.id)), None).await?;
    match st["state"].as_str() {
        Some("COMPLETED") => plan_paid(a, o, completed(&st)).await?,
        Some("FAILED") => {
            a.db.collection("plan_orders").update_one(doc! {"_id": &o.id, "st": "pending"}, doc! {"$set": {"st": "failed", "u_at": now().bson()}}).await?;
            o.state = "failed".into();
        }
        _ => {}
    }
    Ok(())
}

/// plan_paid starts (or lengthens) the paid plan as the account's subscription, once per order.
async fn plan_paid(a: &A, o: &mut PlanOrder, paid: PaidBy) -> Result<(), E> {
    let n = now();
    let orders = a.db.collection("plan_orders");
    let res = orders.update_one(doc! {"_id": &o.id, "st": {"$in": ["pending", "claimed"]}}, doc! {"$set": {"st": "paid", "paid": to_bson(&paid), "u_at": n.bson()}}).await?;
    if res.modified == 0 {
        *o = orders.find_one_as(doc! {"_id": &o.id}, FindOpts::new()).await?.ok_or(DbError::NoDocuments)?;
        return Ok(());
    }
    let how = match paid.method.as_str() {
        "phonepe" => "PhonePe",
        "upi" => "UPI",
        "bank" => "bank transfer",
        _ => "",
    };
    let mut sub = Subscription {
        id: o.owner.clone(),
        plan: o.plan_id.clone(),
        from: n,
        note: format!("Paid {} ({how}, order {})", rupees(o.amount_paise), o.id),
        by: cmp_or(&[&paid.by, "Payment"]).to_string(),
        at: n,
        ..Default::default()
    };
    (o.state, o.paid) = ("paid".into(), Some(paid));
    let mut start = n;
    if let Ok(Some(old)) = a.db.collection("subscriptions").find_one_as::<Subscription>(doc! {"_id": &o.owner}, FindOpts::new()).await {
        if old.plan == o.plan_id && !old.full {
            sub.from = old.from;
            // Days left of the same plan come on top.
            if let Some(end) = old.ends_at.filter(|e| e.ms() > n.ms()) {
                start = end;
            }
        }
    }
    if o.days > 0 {
        let end = Time::from_ms(start.ms() + o.days * 86_400_000);
        (sub.ends_at, o.ends_at) = (Some(end), Some(end));
    }
    a.db.collection("subscriptions").replace_one(doc! {"_id": &o.owner}, to_doc(&sub), true).await?;
    let _ = orders.update_one(doc! {"_id": &o.id}, doc! {"$set": {"to": o.ends_at.map(|t| t.bson())}}).await;
    access_changed(a, &o.owner).await;
    let mut text = format!("Thank you for your payment: your account is on {}", o.plan_name);
    if let Some(end) = sub.ends_at {
        text += &format!(" until {}", day_label(Time::from_ms(end.ms() - 1000)));
    }
    notice(a, &o.tenant_id, Notice { kind: NOTICE_PLAN.into(), text, link: "/plans".into(), reference: o.plan_name.clone(), ..Default::default() }, false).await;
    Ok(())
}

// ----- the master console: root's gateway and plan payments -----

/// root_payments: GET /api/root/payments, root's PhonePe gateway, its bank details and every plan order, newest first.
pub async fn root_payments(a: A, c: Ctx) -> Res {
    let g = gateway(&a, "root").await?;
    let orders: Vec<PlanOrder> = a.db.collection("plan_orders").find_as(doc! {}, FindOpts::new().sort(doc! {"c_at": -1}).limit(200)).await?;
    ok(200, "Payments", &json!({"gateway": api_json(&g), "orders": api_json(&orders), "webhook": format!("{}/api/public/phonepe/root", site_base(&a, &c))}))
}

/// save_root_payments: PUT /api/root/payments {clientId, clientSecret, clientVersion, live, bank, upi, feeBps}.
pub async fn save_root_payments(a: A, c: Ctx) -> Res {
    save_gateway(&a, &c, "root", true).await
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct DecideIn {
    approve: bool,
    check: bool,
    reject: Option<String>,
}

/// decide_plan_order: POST /api/root/plan-orders/:id {approve: true} starts the plan of a bank transfer that reached
/// root, {reject: "why"} turns it down; {check: true} asks PhonePe again.
pub async fn decide_plan_order(a: A, c: Ctx) -> Res {
    let i: DecideIn = c.json().map_err(|_| fail(400, "Approve, reject or check the order"))?;
    let o = a.db.collection("plan_orders").find_one_as::<PlanOrder>(doc! {"_id": c.param("id")}, FindOpts::new()).await;
    let Ok(Some(mut o)) = o else { return Err(fail(404, "This order is not there")) };
    if i.check {
        refresh_plan_order(&a, &mut o).await?;
        return ok(200, &format!("The order is {}", o.state), &o);
    }
    if i.approve {
        if o.state != "claimed" && o.state != "pending" {
            return Err(fail(409, format!("This order is {}", o.state)));
        }
        let method = if o.method == "phonepe" { "phonepe" } else { "bank" };
        let paid = PaidBy { at: now(), method: method.into(), reference: o.reference.clone(), by: c.actor().name.clone(), ..Default::default() };
        plan_paid(&a, &mut o, paid).await?;
        let detail = format!("{} · {} · {}", o.company, o.plan_name, rupees(o.amount_paise));
        let _ = audit::change(&a, &c, "approved plan payment", "plan_orders", &o.id, &detail, None, Some(&audit::snap(&o))).await;
        return ok(200, &format!("{} is on {}", o.company, o.plan_name), &o);
    }
    let Some(reject) = i.reject else { return Err(fail(400, "Approve, reject or check the order")) };
    let why = short_text(&reject, 200);
    let res = a.db.collection("plan_orders").update_one(doc! {"_id": &o.id, "st": "claimed"}, doc! {"$set": {"st": "rejected", "why": &why, "u_at": now().bson()}}).await?;
    if res.modified == 0 {
        return Err(fail(409, "Only a bank transfer waiting to be checked can be turned down"));
    }
    let said = format!(": {why}");
    let text = format!("AnnexOne could not find your transfer {} for {}{}", o.reference, o.plan_name, said.strip_suffix(": ").unwrap_or(&said));
    notice(&a, &o.tenant_id, Notice { kind: NOTICE_PLAN.into(), text, link: "/plans".into(), reference: o.reference.clone(), ..Default::default() }, false).await;
    let _ = audit::change(&a, &c, "rejected plan payment", "plan_orders", &o.id, &format!("{} · {}", o.company, o.plan_name), None, None).await;
    done(200, "Turned down")
}

// ----- the one gateway -----

/// online_for says whether a business can be paid online now: AnnexOne's gateway is connected and the business has
/// given the account its shares are paid out to.
async fn online_for(a: &A, co: &Company) -> bool {
    gateway(a, "root").await.is_ok_and(|g| g.set) && direct_to(co)
}

/// checkout opens a PhonePe Standard Checkout order on AnnexOne's account and gives the page to pay on. The order's
/// udf1 names the business it is for, so PhonePe's own reports say it too.
async fn checkout(a: &A, order: &str, amount: i64, message: &str, redirect: &str, co: &Company) -> Result<String, E> {
    let Some(pp) = phonepe_of(a, "root").await? else { return Err(biz("Online payments are not on right now; pay the business directly")) };
    let body = json!({"merchantOrderId": order, "amount": amount, "expireAfter": 1200, "metaInfo": {"udf1": co.id, "udf2": short_text(&co.name, 200)},
        "paymentFlow": {"type": "PG_CHECKOUT", "message": short_text(message, 100), "merchantUrls": {"redirectUrl": redirect}}});
    let out = pp.call(a, Method::POST, "/checkout/v2/pay", Some(&body)).await?;
    match out["redirectUrl"].as_str() {
        Some(url) if url.starts_with("https://") => Ok(url.to_string()),
        _ => Err(biz("PhonePe gave no page to pay on; try again")),
    }
}

/// first_paid asks PhonePe about a payment's tries, newest first, and gives the one that completed.
async fn first_paid(a: &A, orders: &[String]) -> Result<Option<(String, PaidBy)>, E> {
    let Some(pp) = phonepe_of(a, "root").await? else { return Err(biz("Online payments are not on right now")) };
    for order in orders.iter().rev() {
        let st = pp.call(a, Method::GET, &format!("/checkout/v2/order/{}/status?details=true", urlencoding::encode(order)), None).await?;
        if st["state"].as_str() == Some("COMPLETED") {
            return Ok(Some((order.clone(), completed(&st))));
        }
    }
    Ok(None)
}

// ----- the books -----

/// fee_bps is AnnexOne's fee now.
async fn fee_bps(a: &A) -> i64 {
    gateway(a, "root").await.map(|g| g.fee_bps.clamp(0, MAX_FEE_BPS)).unwrap_or(0)
}

/// record_split enters a payment link's completed payment in the books, once per PhonePe order.
#[allow(clippy::too_many_arguments)]
async fn record_split(a: &A, tid: &str, link_id: &str, code: &str, name: &str, order: &str, amount: i64, paid: &PaidBy) {
    let co = read_company(a, tid).await.unwrap_or_default();
    let bps = fee_bps(a).await;
    let fee = (amount * bps + 5000) / 10000;
    let s = PaySplit {
        id: order.into(),
        tenant_id: tid.into(),
        company: co.name,
        source: "paylink".into(),
        source_id: link_id.into(),
        code: code.into(),
        name: name.into(),
        amount_paise: amount,
        fee_bps: bps,
        fee_paise: fee,
        net_paise: amount - fee,
        reference: paid.reference.clone(),
        mode: paid.mode.clone(),
        state: "due".into(),
        paid_at: paid.at,
        ..Default::default()
    };
    if let Err(e) = a.db.collection("pay_splits").insert_one(to_doc(&s)).await {
        if !e.is_dup() {
            tracing::warn!("payments: recording the share of {code} ({order}) failed: {e}");
        }
    }
}

/// payout_to is where a business's shares go: its bank account, else its UPI ID, in words for root.
fn payout_to(co: &Company) -> (&'static str, String) {
    if let Some(b) = co.bank.as_ref().filter(|b| !b.account.is_empty() && !b.ifsc.is_empty()) {
        return ("bank", format!("{} · {} · {}", cmp_or(&[&b.holder, &co.name]), b.account, b.ifsc));
    }
    if !co.upi.is_empty() {
        return ("upi", co.upi.clone());
    }
    ("", String::new())
}

// ----- the business: Settings → Payments -----

/// payouts: GET /api/payouts, online payments through AnnexOne: whether they are on, the fee, where shares go, what is
/// due, and the latest payments and settlements.
pub async fn payouts(a: A, c: Ctx) -> Res {
    let tid = c.tenant();
    let co = read_company(&a, tid).await?;
    let g = gateway(&a, "root").await?;
    let due = a.db.collection("pay_splits").find(doc! {"tid": tid, "st": "due"}, FindOpts::new().projection(doc! {"net": 1})).await?;
    let net: i64 = due.iter().map(|d| bson_i64(d.get("net"))).sum();
    let newest = |n: i64| FindOpts::new().sort(doc! {"at": -1}).limit(n);
    let splits: Vec<PaySplit> = a.db.collection("pay_splits").find_as(doc! {"tid": tid}, newest(200)).await?;
    let settlements: Vec<Settlement> = a.db.collection("pay_settlements").find_as(doc! {"tid": tid}, newest(50)).await?;
    let (method, to) = payout_to(&co);
    ok(
        200,
        "Payments",
        &json!({"online": g.set, "sandbox": g.set && !g.live, "feeBps": g.fee_bps.clamp(0, MAX_FEE_BPS), "bank": api_json(&co.bank), "upi": co.upi,
            "payout": {"method": method, "to": to}, "duePaise": net, "dueCount": due.len(), "splits": api_json(&splits), "settlements": api_json(&settlements)}),
    )
}

// ----- root: master console → Plans → Payments → Settlements -----

/// root_settlements: GET /api/root/settlements, every business with shares due (where they go), and the latest payments
/// and settlements of all.
pub async fn root_settlements(a: A, _c: Ctx) -> Res {
    let rows = a.db.collection("pay_splits").find(doc! {"st": "due"}, FindOpts::new().projection(doc! {"tid": 1, "net": 1, "amt": 1, "fee": 1, "at": 1})).await?;
    // Each business's due shares: net, amount, fee, how many, and the oldest one's time.
    let mut sums: HashMap<String, (i64, i64, i64, i64, i64)> = HashMap::new();
    for r in &rows {
        let at = r.get_datetime("at").map(|t| t.timestamp_millis()).unwrap_or(i64::MAX);
        let s = sums.entry(r.get_str("tid").unwrap_or_default().to_string()).or_insert((0, 0, 0, 0, i64::MAX));
        (s.0, s.1, s.2, s.3, s.4) = (s.0 + bson_i64(r.get("net")), s.1 + bson_i64(r.get("amt")), s.2 + bson_i64(r.get("fee")), s.3 + 1, s.4.min(at));
    }
    let mut sums: Vec<_> = sums.into_iter().collect();
    sums.sort_by_key(|(_, s)| s.4);
    let mut due = Vec::with_capacity(sums.len());
    for (tid, (net, amt, fee, n, first)) in sums {
        let co = read_company(&a, &tid).await.unwrap_or_default();
        let (method, to) = payout_to(&co);
        due.push(json!({"tid": tid, "company": co.name, "phone": co.phone, "netPaise": net, "amountPaise": amt, "feePaise": fee, "count": n,
            "since": api_json(&Time::from_ms(first)), "method": method, "to": to, "upi": co.upi, "bank": api_json(&co.bank)}));
    }
    let newest = |n: i64| FindOpts::new().sort(doc! {"at": -1}).limit(n);
    let splits: Vec<PaySplit> = a.db.collection("pay_splits").find_as(doc! {}, newest(200)).await?;
    let settlements: Vec<Settlement> = a.db.collection("pay_settlements").find_as(doc! {}, newest(100)).await?;
    let words = format!("{} businesses to pay", due.len());
    ok(200, &words, &json!({"due": due, "splits": api_json(&splits), "settlements": api_json(&settlements), "feeBps": fee_bps(&a).await}))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct SettleIn {
    #[serde(rename = "ref")]
    reference: String,
    #[serde(rename = "amountPaise")]
    amount_paise: i64,
}

/// settle: POST /api/root/settlements/:tid {ref, amountPaise}: root paid a business its due shares and gives the
/// transfer's reference. amountPaise is what root saw due; if more came in meanwhile, root is asked to check again. The
/// business is in the path: a body never names a company (guard.rs, own_body).
pub async fn settle(a: A, c: Ctx) -> Res {
    let tid = c.param("tid").to_string();
    let i = c.json::<SettleIn>().ok().filter(|i| !tid.is_empty() && tid.len() <= 64 && REF_WORD.is_match(i.reference.trim()));
    let Some(i) = i else { return Err(fail(400, "Enter the transfer's reference (UTR or UPI reference), 6 to 40 letters and digits")) };
    let Ok(co) = read_company(&a, &tid).await else { return Err(fail(404, "This business is not there")) };
    let (method, to) = payout_to(&co);
    let (ar, cr, tr, ir, cor, tor) = (&a, &c, &tid, &i, &co, &to);
    let st = audit::tx(&a, || async move {
        let rows = ar.db.collection("pay_splits").find(doc! {"tid": tr, "st": "due"}, FindOpts::new().projection(doc! {"_id": 1, "net": 1})).await?;
        let ids: Vec<Bson> = rows.iter().filter_map(|r| r.get("_id").cloned()).collect();
        let total: i64 = rows.iter().map(|r| bson_i64(r.get("net"))).sum();
        if ids.is_empty() {
            return Err(biz(format!("Nothing is due to {}", cor.name)));
        }
        if total != ir.amount_paise {
            return Err(biz(format!("What is due to {} changed to {}; reload and check before marking it paid", cor.name, rupees(total))));
        }
        if total <= 0 {
            return Err(biz(format!("{} owes {} in refunds; it comes off its next payments", cor.name, rupees(-total))));
        }
        let n = now();
        let st = Settlement {
            id: new_id(),
            tenant_id: tr.clone(),
            company: cor.name.clone(),
            amount_paise: total,
            count: ids.len() as i64,
            method: cmp_or(&[method, "bank"]).into(),
            to: tor.clone(),
            reference: ir.reference.trim().to_uppercase(),
            by: cr.actor().name.clone(),
            at: n,
        };
        ar.db.collection("pay_settlements").insert_one(to_doc(&st)).await?;
        ar.db.collection("pay_splits").update_many(doc! {"_id": {"$in": ids}, "st": "due"}, doc! {"$set": {"st": "settled", "stl": &st.id, "stl_at": n.bson()}}).await?;
        Ok::<_, E>(st)
    })
    .await?;
    let detail = format!("{} · {} · {}", co.name, rupees(st.amount_paise), st.reference);
    let _ = audit::change(&a, &c, "settled online payments", "pay_settlements", &st.id, &detail, None, Some(&audit::snap(&st))).await;
    let text = format!("AnnexOne paid you {} for {} online payments (reference {})", rupees(st.amount_paise), st.count, st.reference);
    notice(&a, &tid, Notice { kind: NOTICE_PAYOUT.into(), text, link: "/settings?tab=payments".into(), from: "AnnexOne".into(), reference: st.reference.clone(), ..Default::default() }, false).await;
    ok(200, &format!("{} paid to {}", rupees(st.amount_paise), co.name), &st)
}
