use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::extract::{Request, State};
use axum::http::header::{CONNECTION, RETRY_AFTER, SET_COOKIE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Json;
use bson::{doc, Bson, DateTime as BsonDateTime, Document};
use chrono::{DateTime, Utc};
use dashmap::DashMap;
use p256::ecdsa::signature::Verifier as _;
use p256::ecdsa::{Signature, VerifyingKey};
use p256::pkcs8::DecodePublicKey as _;
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::auth::{
    access_for, authenticate_actor_logout, client_ip, device_of, enforce_csrf,
    enforce_public_rate_limit, enforce_rate_limit_named, fail_resp, forget_user_cache,
    session_key, user_sessions_key, AuthedActor,
};
use crate::config::Config;
use crate::docdb::encode_str_key;
use crate::handlers::AppState;
use crate::models::Session;
use crate::ops::{
    bson_now_ms, create_notice, ist_offset, new_token, new_uuid, ok_val, send_mail, spawn_audit,
    title_words, valid_email, valid_phone,
};
use crate::records_ext::{gbool, gdt_ms, gi64, gstr, set_s};
use crate::settings::{
    company_doc_to_json, device_name, end_printers_for_user, firm_companies, load_pin_secret,
    on_master, pin_hash, pin_live, sessions_of, user_doc_to_json, valid_password, valid_username,
};

const SESSION_TTL_SECS: i64 = 8 * 3600;
const DEVICE_COOKIE_MAX_AGE: i64 = 400 * 24 * 3600;
const DUMMY_HASH: &str = "$2a$12$R9h/cIPz0gi.URNNX3kh2OPST9/PgBkqquzi.Ss7KIUgO2t0jWMUW";
const MAX_FAILS: i64 = 10;
const MAX_ACCOUNT_FAILS: i64 = 50;
const FAIL_WINDOW_SECS: i64 = 15 * 60;

const OTP_TTL_SECS: i64 = 600;
const OTP_WAIT_SECS: u64 = 60;
const OTP_DAILY: i64 = 10;
const OTP_ATTEMPTS: i64 = 5;

const MAX_PIN_TRIES: i64 = 5;
const PIN_NONCE_TTL_SECS: u64 = 90;

const PRIV_REQ_TTL_SECS: u64 = 5 * 60;
const MAX_PRIV_DEVICES: usize = 10;

const ROOT_UNLOCK_IDLE_SECS: u64 = 15 * 60;

const RISK_MEDIUM: i64 = 30;
const RISK_HIGH: i64 = 70;
const RISK_LOCK_AT: i64 = 5;
const RISK_WIDE_TTL_SECS: i64 = 3600;
const PROOF_TTL_SECS: u64 = 120;
const KNOWN_TTL_SECS: u64 = 90 * 24 * 3600;

const STRIKE_WINDOW_SECS: i64 = 3600;
pub(crate) const DEVICE_STRIKES: i64 = 10;
pub(crate) const CLIENT_STRIKES: i64 = 20;
const DEVICE_BLOCK_SECS: i64 = 24 * 3600;
const CLIENT_BLOCK_SECS: i64 = 3600;

const STRIKE_DROPPED: i64 = 5;
const STRIKE_LOCKED: i64 = 2;
const STRIKE_ROOT: i64 = 5;
const STRIKE_ROOT_PASS: i64 = 3;
const STRIKE_KEY: i64 = 3;

const HOT_BLOCKS_TTL: Duration = Duration::from_secs(2);
const HOT_BLOCKS_CAP: usize = 65_536;

const USERNAME_RULE: &str =
    "A username is 3–30 letters, numbers, dots, hyphens or underscores, starting with a letter or number";

pub(crate) const BUSINESS_TYPES: &[&str] = &[
    "Retailer",
    "Wholesaler",
    "Manufacturer",
    "Refiner",
    "Trader",
    "Other",
];

const INDIAN_STATES: &[&str] = &[
    "Andhra Pradesh",
    "Arunachal Pradesh",
    "Assam",
    "Bihar",
    "Chhattisgarh",
    "Goa",
    "Gujarat",
    "Haryana",
    "Himachal Pradesh",
    "Jharkhand",
    "Karnataka",
    "Kerala",
    "Madhya Pradesh",
    "Maharashtra",
    "Manipur",
    "Meghalaya",
    "Mizoram",
    "Nagaland",
    "Odisha",
    "Punjab",
    "Rajasthan",
    "Sikkim",
    "Tamil Nadu",
    "Telangana",
    "Tripura",
    "Uttar Pradesh",
    "Uttarakhand",
    "West Bengal",
    "Andaman And Nicobar Islands",
    "Chandigarh",
    "Dadra And Nagar Haveli And Daman And Diu",
    "Delhi",
    "Jammu And Kashmir",
    "Ladakh",
    "Lakshadweep",
    "Puducherry",
];

struct IndustrySpec {
    key: &'static str,
    gold: bool,
    count: &'static str,
    tax_bps: i64,
    hsn: &'static str,
    apparel_slab: bool,
    categories: &'static [&'static str],
}

const INDUSTRIES: &[IndustrySpec] = &[
    IndustrySpec {
        key: "jewellery",
        gold: true,
        count: "g",
        tax_bps: 300,
        hsn: "7113",
        apparel_slab: false,
        categories: &["Rings", "Chains", "Bangles", "Earrings", "Necklaces", "Pendants", "Bracelets", "Coins"],
    },
    IndustrySpec {
        key: "clothing",
        gold: false,
        count: "pcs",
        tax_bps: 500,
        hsn: "6109",
        apparel_slab: true,
        categories: &["Shirts", "T-Shirts", "Trousers", "Jeans", "Kurtas", "Sarees", "Kurtis", "Dresses", "Kids Wear", "Fabrics"],
    },
    IndustrySpec {
        key: "footwear",
        gold: false,
        count: "pcs",
        tax_bps: 500,
        hsn: "6403",
        apparel_slab: true,
        categories: &["Men's Shoes", "Women's Footwear", "Kids' Footwear", "Sandals", "Slippers", "Sports Shoes"],
    },
    IndustrySpec {
        key: "catering",
        gold: false,
        count: "pcs",
        tax_bps: 500,
        hsn: "996337",
        apparel_slab: false,
        categories: &["Veg Menu", "Non-Veg Menu", "Starters", "Main Course", "Desserts", "Beverages", "Live Counters", "Services"],
    },
    IndustrySpec {
        key: "restaurant",
        gold: false,
        count: "pcs",
        tax_bps: 500,
        hsn: "996331",
        apparel_slab: false,
        categories: &["Starters", "Main Course", "Breads", "Rice", "Desserts", "Beverages", "Combos"],
    },
    IndustrySpec {
        key: "grocery",
        gold: false,
        count: "kg",
        tax_bps: 500,
        hsn: "2106",
        apparel_slab: false,
        categories: &["Staples", "Packaged Food", "Snacks", "Beverages", "Dairy", "Personal Care", "Household"],
    },
    IndustrySpec {
        key: "electronics",
        gold: false,
        count: "pcs",
        tax_bps: 1800,
        hsn: "8516",
        apparel_slab: false,
        categories: &["Televisions", "Air Conditioners", "Refrigerators", "Washing Machines", "Kitchen Appliances", "Accessories"],
    },
    IndustrySpec {
        key: "mobile",
        gold: false,
        count: "pcs",
        tax_bps: 1800,
        hsn: "8517",
        apparel_slab: false,
        categories: &["Smartphones", "Feature Phones", "Chargers", "Cases & Covers", "Earphones", "Screen Guards"],
    },
    IndustrySpec {
        key: "pharmacy",
        gold: false,
        count: "pcs",
        tax_bps: 500,
        hsn: "3004",
        apparel_slab: false,
        categories: &["Tablets", "Syrups", "Injections", "Ointments", "Medical Devices", "Wellness"],
    },
    IndustrySpec {
        key: "cosmetics",
        gold: false,
        count: "pcs",
        tax_bps: 1800,
        hsn: "3304",
        apparel_slab: false,
        categories: &["Skin Care", "Hair Care", "Makeup", "Fragrances", "Bath & Body"],
    },
    IndustrySpec {
        key: "hardware",
        gold: false,
        count: "pcs",
        tax_bps: 1800,
        hsn: "8205",
        apparel_slab: false,
        categories: &["Tools", "Fasteners", "Paints", "Plumbing", "Electricals", "Building Material"],
    },
    IndustrySpec {
        key: "furniture",
        gold: false,
        count: "pcs",
        tax_bps: 1800,
        hsn: "9403",
        apparel_slab: false,
        categories: &["Sofas", "Beds", "Tables", "Chairs", "Wardrobes", "Home Decor"],
    },
    IndustrySpec {
        key: "stationery",
        gold: false,
        count: "pcs",
        tax_bps: 1800,
        hsn: "9608",
        apparel_slab: false,
        categories: &["Books", "Notebooks", "Pens", "Office Supplies", "Art & Craft"],
    },
    IndustrySpec {
        key: "automobile",
        gold: false,
        count: "pcs",
        tax_bps: 1800,
        hsn: "8708",
        apparel_slab: false,
        categories: &["Engine Parts", "Brakes", "Lubricants", "Tyres", "Batteries", "Accessories", "Service"],
    },
    IndustrySpec {
        key: "other",
        gold: false,
        count: "g",
        tax_bps: 1800,
        hsn: "",
        apparel_slab: false,
        categories: &[],
    },
];

static LIMIT_SCRIPT: LazyLock<redis::Script> = LazyLock::new(|| {
    redis::Script::new(
        "local n=redis.call('INCR',KEYS[1]); if redis.call('TTL',KEYS[1])<0 then redis.call('EXPIRE',KEYS[1],ARGV[1]) end; return n",
    )
});

static STRIKE_SCRIPT: LazyLock<redis::Script> = LazyLock::new(|| {
    redis::Script::new(
        "local n=redis.call('INCRBY',KEYS[1],ARGV[1]); if redis.call('TTL',KEYS[1])<0 then redis.call('EXPIRE',KEYS[1],ARGV[2]) end; return n",
    )
});

static CHECK_OTP_SCRIPT: LazyLock<redis::Script> = LazyLock::new(|| {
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

static HOT_BLOCKS: LazyLock<DashMap<String, Instant>> = LazyLock::new(DashMap::new);
static BLOCKS_LOADED: AtomicBool = AtomicBool::new(false);
static BLOCKS_LOAD_LOCK: LazyLock<tokio::sync::Mutex<()>> = LazyLock::new(|| tokio::sync::Mutex::new(()));

// =========================================================================
// Cookies, keys, validation & shared helpers
// =========================================================================

pub fn secure_cookies(cfg: &Config) -> bool {
    cfg.secure_cookies
}

pub fn session_cookie_header(token: &str, secure: bool, max_age_secs: i64) -> HeaderValue {
    let mut s = format!(
        "annexprime_session={token}; Path=/api; Max-Age={max_age_secs}; HttpOnly; SameSite=Strict"
    );
    if secure {
        s.push_str("; Secure");
    }
    HeaderValue::from_str(&s).unwrap_or_else(|_| {
        HeaderValue::from_static(
            "annexprime_session=; Path=/api; Max-Age=0; HttpOnly; SameSite=Strict",
        )
    })
}

fn device_cookie_header(raw_token: &str, secure: bool) -> HeaderValue {
    let mut s = format!(
        "annexprime_device={raw_token}; Path=/api; Max-Age={DEVICE_COOKIE_MAX_AGE}; HttpOnly; SameSite=Strict"
    );
    if secure {
        s.push_str("; Secure");
    }
    HeaderValue::from_str(&s).unwrap_or_else(|_| HeaderValue::from_static(""))
}

fn attach_device_cookie(resp: &mut Response, cfg: &Config, new_dev_tok: Option<&str>) {
    if let Some(tok) = new_dev_tok {
        let hv = device_cookie_header(tok, secure_cookies(cfg));
        if !hv.is_empty() {
            resp.headers_mut().append(SET_COOKIE, hv);
        }
    }
}

fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    let hdr = headers.get("cookie")?.to_str().ok()?;
    let prefix = format!("{name}=");
    for part in hdr.split(';') {
        if let Some(val) = part.trim().strip_prefix(&prefix) {
            return Some(val.to_string());
        }
    }
    None
}

fn ensure_device(headers: &HeaderMap) -> (String, Option<String>) {
    let existing = device_of(headers);
    if !existing.is_empty() {
        return (existing, None);
    }
    let raw = new_token();
    let id = hex::encode(Sha256::digest(raw.as_bytes()));
    (id, Some(raw))
}

pub fn root_unlock_key(cfg: &Config, sess_key: &str) -> String {
    let suffix = sess_key.strip_prefix("annexprime:session:").unwrap_or(sess_key);
    format!("annexprime:{}:root-ok:{suffix}", cfg.database)
}

pub fn fail_key(ip: &str, login: &str) -> String {
    let sum = Sha256::digest(format!("{ip}\0{login}").as_bytes());
    format!("annexprime:login-fails:{}", hex::encode(sum))
}

fn account_fail_key(user_id: &str) -> String {
    format!("annexprime:login-fails-account:{user_id}")
}

fn otp_key(purpose: &str, email: &str) -> String {
    format!(
        "annexprime:otp:{purpose}:{}",
        hex::encode(Sha256::digest(email.as_bytes()))
    )
}

fn otp_hash(purpose: &str, email: &str, code: &str) -> String {
    hex::encode(Sha256::digest(format!("{purpose}\0{email}\0{code}").as_bytes()))
}

fn code_digits(purpose: &str) -> usize {
    if purpose == "master" { 10 } else { 6 }
}

fn mask_email(email: &str) -> String {
    let Some(at) = email.rfind('@') else {
        return email.to_string();
    };
    if at < 1 {
        return email.to_string();
    }
    let name = &email[..at];
    let domain = &email[at..];
    let mut chars = name.chars();
    let first = chars.next().unwrap_or_default();
    if name.chars().count() <= 2 {
        format!("{first}****{domain}")
    } else {
        let last = name.chars().last().unwrap_or_default();
        format!("{first}****{last}{domain}")
    }
}

fn hash12(s: &str) -> String {
    let sum = Sha256::digest(s.as_bytes());
    hex::encode(&sum[..6])
}

fn login_hash(login: &str) -> String {
    hex::encode(Sha256::digest(login.trim().to_ascii_lowercase().as_bytes()))
}

fn risk_key(a: &str, b: &str) -> String {
    format!("annexprime:risk:{a}:{b}")
}

fn block_key(cfg: &Config, kind: &str, id: &str) -> String {
    format!("annexprime:{}:block:{kind}:{id}", cfg.database)
}

fn strike_key(cfg: &Config, kind: &str, id: &str) -> String {
    format!("annexprime:{}:strike:{kind}:{id}", cfg.database)
}

fn strike_why_key(cfg: &Config, kind: &str, id: &str) -> String {
    format!("annexprime:{}:strike-why:{kind}:{id}", cfg.database)
}

fn client_of(headers: &HeaderMap) -> String {
    hash12(&format!("{}|", client_ip(headers)))
}

fn day_label(dt: DateTime<Utc>) -> String {
    dt.with_timezone(&ist_offset()).format("%-d %b %Y").to_string()
}

fn const_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b.iter()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn is_allowed_email_domain(domain: &str) -> bool {
    let d = domain.trim().to_ascii_lowercase();
    if d.is_empty() {
        return false;
    }
    if d == "anxme.in" || d.ends_with(".anxme.in") {
        return true;
    }
    if matches!(d.as_str(), "gmail.com" | "googlemail.com" | "google.com") {
        return true;
    }
    if d == "yahoo.com" || d == "ymail.com" || d.starts_with("yahoo.") || d.ends_with(".yahoo.com") {
        return true;
    }
    if matches!(
        d.as_str(),
        "outlook.com" | "hotmail.com" | "live.com" | "msn.com" | "microsoft.com"
    ) || d.starts_with("outlook.")
        || d.starts_with("hotmail.")
        || d.starts_with("live.")
    {
        return true;
    }
    matches!(
        d.as_str(),
        "icloud.com" | "me.com" | "mac.com" | "zoho.com" | "zoho.in" | "proton.me" | "protonmail.com"
    )
}

fn valid_auth_email(email: &str) -> bool {
    if !valid_email(email) {
        return false;
    }
    let Some((_, dom)) = email.split_once('@') else {
        return false;
    };
    is_allowed_email_domain(dom)
}

fn valid_slug(slug: &str) -> bool {
    if !(3..=50).contains(&slug.len()) {
        return false;
    }
    let bytes = slug.as_bytes();
    if !bytes[0].is_ascii_lowercase() && !bytes[0].is_ascii_digit() {
        return false;
    }
    if !bytes[bytes.len() - 1].is_ascii_lowercase() && !bytes[bytes.len() - 1].is_ascii_digit() {
        return false;
    }
    let mut prev_hyphen = false;
    for &b in bytes {
        if b == b'-' {
            if prev_hyphen {
                return false;
            }
            prev_hyphen = true;
        } else if b.is_ascii_lowercase() || b.is_ascii_digit() {
            prev_hyphen = false;
        } else {
            return false;
        }
    }
    true
}

pub(crate) fn valid_pincode(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 6 && (b'1'..=b'9').contains(&b[0]) && b[1..].iter().all(u8::is_ascii_digit)
}

pub(crate) fn valid_upi(s: &str) -> bool {
    let Some((user, bank)) = s.split_once('@') else {
        return false;
    };
    !user.is_empty()
        && user.len() >= 2
        && user.len() <= 256
        && user.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
        && (2..=64).contains(&bank.len())
        && bank.bytes().all(|b| b.is_ascii_alphabetic())
}

pub(crate) fn valid_ifsc(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 11
        && b[0..4].iter().all(u8::is_ascii_uppercase)
        && b[4] == b'0'
        && b[5..11].iter().all(u8::is_ascii_alphanumeric)
}

pub(crate) fn valid_bank_account(s: &str) -> bool {
    (6..=20).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
}

pub(crate) fn valid_gstin(s: &str) -> bool {
    if s.is_empty() {
        return true;
    }
    let b = s.as_bytes();
    if b.len() != 15 {
        return false;
    }
    b[0..2].iter().all(u8::is_ascii_digit)
        && b[2..7].iter().all(u8::is_ascii_uppercase)
        && b[7..11].iter().all(u8::is_ascii_digit)
        && b[11].is_ascii_uppercase()
        && ((b'1'..=b'9').contains(&b[12]) || b[12].is_ascii_uppercase())
        && b[13] == b'Z'
        && b[14].is_ascii_alphanumeric()
}

pub(crate) fn valid_pan(s: &str) -> bool {
    if s.is_empty() {
        return true;
    }
    let b = s.as_bytes();
    b.len() == 10
        && b[0..5].iter().all(u8::is_ascii_uppercase)
        && b[5..9].iter().all(u8::is_ascii_digit)
        && b[9].is_ascii_uppercase()
}

pub(crate) fn valid_hsn(s: &str) -> bool {
    (4..=8).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
}

pub(crate) fn state_of(raw: &str) -> Option<&'static str> {
    let norm = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    INDIAN_STATES.iter().copied().find(|st| st.eq_ignore_ascii_case(&norm))
}

pub(crate) struct CompanySetup {
    pub ind_key: &'static str,
    pub works_in: String,
    pub set_doc: Document,
    pub categories: &'static [&'static str],
}

pub(crate) fn build_company_setup(v: &Value, gstin: &str) -> Result<CompanySetup, Response> {
    let industry_in = v.get("industry").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
    let works_in_raw = v.get("worksIn").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
    let count_by = v.get("countBy").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
    let ind_key = if industry_in.is_empty() {
        match works_in_raw.as_str() {
            "gold" | "silver" => "jewellery",
            "general" | "" => "other",
            _ => "",
        }
    } else {
        industry_in.as_str()
    };
    let Some(ind) = INDUSTRIES.iter().find(|i| i.key == ind_key) else {
        return Err(fail_resp(400, "Choose what kind of business it is: jewellery, clothing, catering…"));
    };
    let (works_in, count) = if ind.gold {
        if works_in_raw != "gold" && works_in_raw != "silver" {
            return Err(fail_resp(400, "A jewellery business works in gold or silver: choose one"));
        }
        (works_in_raw.as_str(), "")
    } else {
        let c = if count_by.is_empty() { ind.count } else { count_by.as_str() };
        ("general", c)
    };
    let (metal_name, metal_type, metal_bson, unit, qty) = match works_in {
        "gold" => ("Gold", "precious", "G", "g", ""),
        "silver" => ("Silver", "precious", "S", "g", ""),
        "general" => (
            "General",
            "imitation",
            "General",
            if count == "kg" { "kg" } else { "g" },
            if count == "pcs" { "pcs" } else { "" },
        ),
        _ => return Err(fail_resp(400, "Choose what the business works in: gold, silver or general")),
    };
    let gst_doc = if let Some(gv) = v.get("gst").and_then(Value::as_object) {
        let scheme = gv.get("scheme").and_then(Value::as_str).unwrap_or("");
        let tax_bps = gv.get("taxBps").and_then(Value::as_i64).unwrap_or(0);
        let hsn = gv.get("hsn").and_then(Value::as_str).unwrap_or("").trim();
        if !matches!(scheme, "" | "composition" | "none") {
            return Err(fail_resp(400, "GST registration is regular, composition or not registered"));
        }
        if !(0..=10_000).contains(&tax_bps) || (!hsn.is_empty() && !valid_hsn(hsn)) {
            return Err(fail_resp(400, "The usual GST slab is 0–100%, and the HSN or SAC code 4–8 digits"));
        }
        let mut gd = doc! { "scheme": scheme, "tax": tax_bps, "hsn": hsn };
        if gv.get("itc").and_then(Value::as_bool).unwrap_or(false) {
            gd.insert("itc", true);
        }
        if let Some(sl) = gv.get("priceSlab").and_then(Value::as_object) {
            let lim = sl.get("limitPaise").and_then(Value::as_i64).unwrap_or(0);
            let low = sl.get("lowBps").and_then(Value::as_i64).unwrap_or(0);
            let high = sl.get("highBps").and_then(Value::as_i64).unwrap_or(0);
            if !(100..=crate::ops::MAX_MONEY).contains(&lim) || !(0..=10_000).contains(&low) || !(0..=10_000).contains(&high) {
                return Err(fail_resp(400, "The slab by price needs a value a piece above ₹1 and two slabs of 0–100%"));
            }
            gd.insert("slab", doc! { "lim": lim, "low": low, "high": high });
        }
        gd
    } else {
        let mut gd = doc! { "scheme": "", "tax": ind.tax_bps, "hsn": ind.hsn };
        if ind.apparel_slab {
            gd.insert("slab", doc! { "lim": 250_000i64, "low": 500i64, "high": 1800i64 });
        }
        gd
    };
    let scheme = gstr(&gst_doc, "scheme");
    if gstin.is_empty() && scheme != "none" {
        return Err(fail_resp(400, "Enter the GSTIN, or set GST registration to Not registered"));
    }
    if !gstin.is_empty() && scheme == "none" {
        return Err(fail_resp(400, "A business with a GSTIN is registered for GST: choose regular or composition"));
    }
    let mut metal_doc = doc! {
        "name": metal_name,
        "type": metal_type,
        "unit": unit,
        "w_dec": 3i32,
    };
    set_s(&mut metal_doc, "qty", qty);
    let set_doc = doc! {
        "c": metal_bson,
        "one_c": true,
        "w_dec": 3i32,
        "low_ml": true,
        "ml_to": Vec::<String>::new(),
        "metals": vec![Bson::Document(metal_doc)],
        "gst": gst_doc,
    };
    Ok(CompanySetup {
        ind_key: ind.key,
        works_in: works_in.to_string(),
        set_doc,
        categories: ind.categories,
    })
}

pub(crate) fn industry_is_gold(key: &str) -> Option<bool> {
    INDUSTRIES.iter().find(|i| i.key == key).map(|i| i.gold)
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

fn taken_word(field: &str) -> &'static str {
    match field {
        "uname" => "This username is taken; choose another",
        "gstin" => "This GSTIN already belongs to another company",
        "slug" => "This company ID is taken; choose another",
        "email" => "This email already belongs to another account",
        _ => "This value is already taken",
    }
}

fn dup_message(err: &anyhow::Error) -> String {
    let msg = err.to_string();
    for field in ["uname", "gstin", "slug", "email"] {
        if msg.contains(&format!("{field}_1")) {
            return taken_word(field).to_string();
        }
    }
    "This code or QR code already exists".to_string()
}

fn db_err_resp(err: &anyhow::Error) -> Response {
    let msg = err.to_string();
    if msg.contains("duplicate key") {
        fail_resp(409, &dup_message(err))
    } else {
        tracing::error!("auth db error: {err:#}");
        fail_resp(500, "The operation could not be saved")
    }
}

fn dummy_actor(headers: &HeaderMap, user_doc: &Document, tenant_id: &str) -> AuthedActor {
    let ua = headers.get("user-agent").and_then(|v| v.to_str().ok()).unwrap_or("");
    let ua = if ua.len() > 512 { &ua[..512] } else { ua }.to_string();
    AuthedActor {
        tenant_id: tenant_id.to_string(),
        user_id: gstr(user_doc, "_id"),
        name: gstr(user_doc, "name"),
        email: gstr(user_doc, "email"),
        role: gstr(user_doc, "role"),
        root: gbool(user_doc, "root"),
        ai_full: gbool(user_doc, "ai_full"),
        live_rate: gbool(user_doc, "live_rate"),
        csrf: String::new(),
        bearer: false,
        ip: client_ip(headers),
        ua,
    }
}

pub(crate) async fn bcrypt_verify_async(password: String, hash: String) -> bool {
    if password.is_empty() || password.len() > 72 || hash.is_empty() {
        return false;
    }
    tokio::task::spawn_blocking(move || bcrypt::verify(password, &hash).unwrap_or(false))
        .await
        .unwrap_or(false)
}

pub(crate) async fn bcrypt_hash_async(password: String) -> Option<String> {
    tokio::task::spawn_blocking(move || bcrypt::hash(password, 12).ok())
        .await
        .ok()
        .flatten()
}

async fn redis_conn(state: &AppState) -> Option<redis::aio::ConnectionManager> {
    state.redis.conn()
}

async fn bump_window(state: &AppState, key: &str, window_secs: i64) -> Option<i64> {
    let mut conn = redis_conn(state).await?;
    LIMIT_SCRIPT.key(key).arg(window_secs).invoke_async(&mut conn).await.ok()
}

async fn count_fail(state: &AppState, key: &str) {
    let Some(mut conn) = redis_conn(state).await else {
        return;
    };
    let mut pipe = redis::pipe();
    pipe.atomic()
        .cmd("INCR")
        .arg(key)
        .ignore()
        .cmd("EXPIRE")
        .arg(key)
        .arg(FAIL_WINDOW_SECS)
        .ignore();
    let _: Result<(), _> = pipe.query_async(&mut conn).await;
}

async fn redis_get_i64(state: &AppState, key: &str) -> i64 {
    state
        .redis
        .get_bytes(key)
        .await
        .ok()
        .flatten()
        .and_then(|b| String::from_utf8_lossy(&b).trim().parse::<i64>().ok())
        .unwrap_or(0)
}

// =========================================================================
// Master console host gate + blocked devices middleware
// =========================================================================

fn master_api(method: &str, p: &str) -> bool {
    match p {
        "/api/status" | "/api/auth/me" | "/api/live" => method == "GET",
        "/api/auth/login" | "/api/auth/logout" => method == "POST",
        "/api/public/downloads" | "/api/backups" | "/api/root" => {
            if p == "/api/public/downloads" { method == "GET" } else { true }
        }
        _ if p.starts_with("/api/public/downloads/") => method == "GET",
        _ if p.starts_with("/api/backups/") || p.starts_with("/api/root/") => true,
        _ => false,
    }
}

fn master_only(p: &str) -> bool {
    p == "/api/root"
        || p.starts_with("/api/root/")
        || p == "/api/backups"
        || p.starts_with("/api/backups/")
}

/// Host-gate middleware matching Go's `master.go`.
pub async fn host_gate(
    State(state): State<Arc<AppState>>,
    req: Request,
    next: Next,
) -> Response {
    let p = req.uri().path();
    if !p.starts_with("/api/") && p != "/api" {
        return next.run(req).await;
    }
    let master = on_master(&state, req.headers());
    let method = req.method().as_str();
    if (master && !master_api(method, p)) || (!master && master_only(p)) {
        return fail_resp(404, "Not found");
    }
    next.run(req).await
}

async fn ensure_blocks_loaded(state: &AppState) {
    if BLOCKS_LOADED.load(Ordering::Acquire) {
        return;
    }
    let _guard = BLOCKS_LOAD_LOCK.lock().await;
    if BLOCKS_LOADED.load(Ordering::Acquire) {
        return;
    }
    let now_ms = Utc::now().timestamp_millis();
    let null_k = crate::docdb::encode_null_key();
    let hi = crate::docdb::successor(&null_k);
    let Ok(rows) = state
        .db
        .query_idx_docs_bucketed(
            &state.db.main_ks,
            "blocked_devices",
            "lift_at_1_until_1",
            Some(null_k),
            hi,
            Some(500),
        )
        .await
    else {
        return;
    };
    if !state.redis.enabled {
        BLOCKS_LOADED.store(true, Ordering::Release);
        return;
    }
    let Some(mut conn) = state.redis.conn() else {
        return;
    };
    let mut loaded = 0usize;
    let mut all_ok = true;
    for (d, _) in rows {
        if d.get("lift_at").is_some_and(|v| !matches!(v, Bson::Null)) {
            continue;
        }
        let ttl_secs = match d.get_datetime("until") {
            Ok(dt) => {
                let rem = (dt.timestamp_millis() - now_ms) / 1000;
                if rem <= 0 {
                    continue;
                }
                Some(rem as u64)
            }
            Err(_) => None,
        };
        let short = if gstr(&d, "kind") == "device" { "dev" } else { "client" };
        let key = block_key(&state.cfg, short, &gstr(&d, "key"));
        let id = gstr(&d, "_id");
        let res: Result<(), _> = if let Some(ttl) = ttl_secs {
            redis::cmd("SET")
                .arg(&key)
                .arg(&id)
                .arg("EX")
                .arg(ttl)
                .query_async(&mut conn)
                .await
        } else {
            redis::cmd("SET")
                .arg(&key)
                .arg(&id)
                .query_async(&mut conn)
                .await
        };
        if res.is_ok() {
            loaded += 1;
        } else {
            all_ok = false;
        }
    }
    if all_ok {
        BLOCKS_LOADED.store(true, Ordering::Release);
    }
    if loaded > 0 {
        tracing::info!("blocks: {loaded} running");
    }
}

/// Middleware blocking devices/clients that accumulated too many suspicious strikes (except `/api/status`).
pub async fn blocked_device(
    State(state): State<Arc<AppState>>,
    req: Request,
    next: Next,
) -> Response {
    let p = req.uri().path();
    if !p.starts_with("/api/") || p == "/api/status" {
        return next.run(req).await;
    }
    ensure_blocks_loaded(&state).await;

    let dev = device_of(req.headers());
    let client = client_of(req.headers());
    let cache_key = format!("{client}|{dev}");

    // Drop DashMap read guard immediately before awaiting next handler (prevents shard deadlock).
    let is_hot = HOT_BLOCKS
        .get(&cache_key)
        .is_some_and(|at| at.elapsed() < HOT_BLOCKS_TTL);
    if is_hot {
        return next.run(req).await;
    }

    let dev_or_dash = if dev.is_empty() { "-" } else { dev.as_str() };
    let keys = [
        block_key(&state.cfg, "client", &client),
        block_key(&state.cfg, "dev", dev_or_dash),
        risk_key("known", dev_or_dash),
    ];
    let Some(mut conn) = state.redis.conn() else {
        return next.run(req).await;
    };
    let vals: Result<Vec<Option<String>>, _> =
        redis::cmd("MGET").arg(&keys).query_async(&mut conn).await;
    let Ok(vals) = vals else {
        return next.run(req).await;
    };
    let client_blocked = vals.first().and_then(Option::as_ref).is_some();
    let dev_blocked = vals.get(1).and_then(Option::as_ref).is_some();
    let known = vals.get(2).and_then(Option::as_ref).is_some();

    if (!dev.is_empty() && dev_blocked) || (client_blocked && (dev.is_empty() || !known)) {
        let mut resp = (
            StatusCode::FORBIDDEN,
            Json(json!({
                "error": "This device is blocked after suspicious activity. Try again later, or ask AnnexOne to lift the block.",
                "blocked": true
            })),
        )
            .into_response();
        resp.headers_mut().insert(CONNECTION, HeaderValue::from_static("close"));
        return resp;
    }

    if HOT_BLOCKS.len() >= HOT_BLOCKS_CAP {
        HOT_BLOCKS.retain(|_, at| at.elapsed() < HOT_BLOCKS_TTL);
        if HOT_BLOCKS.len() >= HOT_BLOCKS_CAP {
            HOT_BLOCKS.clear();
        }
    }
    HOT_BLOCKS.insert(cache_key, Instant::now());
    next.run(req).await
}

pub(crate) fn clear_hot_blocks() {
    HOT_BLOCKS.clear();
}

pub async fn strike_csrf(state: &Arc<AppState>, headers: &HeaderMap) {
    strike(state, headers, 2, "a change without the session's security token").await;
}

pub(crate) async fn strike(state: &Arc<AppState>, headers: &HeaderMap, points: i64, why: &str) {
    let Some(mut conn) = redis_conn(state).await else {
        return;
    };
    let dev = device_of(headers);
    let client = client_of(headers);
    let ip = client_ip(headers);
    let ua = headers.get("user-agent").and_then(|v| v.to_str().ok()).unwrap_or("");
    let line = format!("{} {why}", Utc::now().format("%H:%M"));

    let mut dev_n = 0i64;
    if !dev.is_empty() {
        let sk = strike_key(&state.cfg, "dev", &dev);
        let wk = strike_why_key(&state.cfg, "dev", &dev);
        dev_n = STRIKE_SCRIPT
            .key(&sk)
            .arg(points)
            .arg(STRIKE_WINDOW_SECS)
            .invoke_async(&mut conn)
            .await
            .unwrap_or(0);
        let mut pipe = redis::pipe();
        pipe.atomic()
            .cmd("LPUSH").arg(&wk).arg(&line).ignore()
            .cmd("LTRIM").arg(&wk).arg(0).arg(9).ignore()
            .cmd("EXPIRE").arg(&wk).arg(STRIKE_WINDOW_SECS).ignore();
        let _: Result<(), _> = pipe.query_async(&mut conn).await;
    }

    let csk = strike_key(&state.cfg, "client", &client);
    let cwk = strike_why_key(&state.cfg, "client", &client);
    let client_n: i64 = STRIKE_SCRIPT
        .key(&csk)
        .arg(points)
        .arg(STRIKE_WINDOW_SECS)
        .invoke_async(&mut conn)
        .await
        .unwrap_or(0);
    let mut pipe = redis::pipe();
    pipe.atomic()
        .cmd("LPUSH").arg(&cwk).arg(&line).ignore()
        .cmd("LTRIM").arg(&cwk).arg(0).arg(9).ignore()
        .cmd("EXPIRE").arg(&cwk).arg(STRIKE_WINDOW_SECS).ignore();
    let _: Result<(), _> = pipe.query_async(&mut conn).await;

    tracing::warn!("suspicious: {why} ({points} points) from {ip}, {}", device_name(ua));
    if !dev.is_empty() && dev_n >= DEVICE_STRIKES {
        record_block(state, headers, "device", &dev, dev_n).await;
        return;
    }
    if client_n >= CLIENT_STRIKES {
        record_block(state, headers, "client", &client, client_n).await;
    }
}

async fn record_block(
    state: &Arc<AppState>,
    headers: &HeaderMap,
    kind: &str,
    id: &str,
    points: i64,
) {
    let short = if kind == "device" { "dev" } else { "client" };
    if kind == "device" {
        if let Ok(Some((meta, _))) = state.db.get_doc(&state.db.main_ks, "meta", "root").await {
            let root_uid = gstr(&meta, "user");
            if let Ok(Some((ru, _))) = state.db.get_doc(&state.db.main_ks, "users", &root_uid).await {
                if gstr(&ru, "main_dev") == id {
                    tracing::warn!("suspicious: root account's main device reached {points} points; not blocked");
                    return;
                }
            }
        }
    }
    let Some(mut conn) = redis_conn(state).await else {
        return;
    };
    let dur_secs = if kind == "device" { DEVICE_BLOCK_SECS } else { CLIENT_BLOCK_SECS };
    let block_id = new_uuid();
    let bk = block_key(&state.cfg, short, id);
    let set_res: Result<Option<String>, _> = redis::cmd("SET")
        .arg(&bk)
        .arg(&block_id)
        .arg("NX")
        .arg("EX")
        .arg(dur_secs)
        .query_async(&mut conn)
        .await;
    if !matches!(set_res, Ok(Some(_))) {
        return;
    }

    let wk = strike_why_key(&state.cfg, short, id);
    let reasons: Vec<String> = redis::cmd("LRANGE")
        .arg(&wk)
        .arg(0)
        .arg(9)
        .query_async(&mut conn)
        .await
        .unwrap_or_default();
    let now = Utc::now();
    let until = now + chrono::Duration::seconds(dur_secs);
    let ip = client_ip(headers);
    let ua = headers.get("user-agent").and_then(|v| v.to_str().ok()).unwrap_or("");
    let dev_nm = device_name(ua);

    let bdoc = doc! {
        "_id": &block_id,
        "kind": kind,
        "key": id,
        "ip": &ip,
        "dev_n": &dev_nm,
        "why": reasons.clone(),
        "pts": points,
        "at": BsonDateTime::from_millis(now.timestamp_millis()),
        "until": BsonDateTime::from_millis(until.timestamp_millis()),
    };
    if let Err(e) = state.db.insert_doc(&state.db.main_ks, "blocked_devices", &block_id, &bdoc).await {
        tracing::warn!("suspicious: keeping block of {ip} failed: {e:#}");
    }
    clear_hot_blocks();
    let sk = strike_key(&state.cfg, short, id);
    state.redis.del_many(&[sk, wk]).await;
    tracing::warn!("blocked: {kind} {dev_nm} at {ip} with {points} points: {}", reasons.join("; "));

    if let Ok(Some((meta, _))) = state.db.get_doc(&state.db.main_ks, "meta", "root").await {
        let root_uid = gstr(&meta, "user");
        if let Ok(Some((ru, _))) = state.db.get_doc(&state.db.main_ks, "users", &root_uid).await {
            let root_tid = gstr(&ru, "tid");
            if !root_tid.is_empty() {
                let text = format!("A device was blocked after suspicious activity: {dev_nm} at {ip}.");
                create_notice(&state.db, &root_tid, "security", &text, "/settings?tab=devices", "", &ip).await;
                state.redis.publish_changed(&root_tid, "root", "", false);
            }
        }
    }
}

// =========================================================================
// Sign-in risk check (risk.go)
// =========================================================================

struct RiskCtx {
    keys: [String; 4],
    login: String,
    device: String,
    action: &'static str,
    path: &'static str,
    level: &'static str,
    score: i64,
    reasons: Vec<String>,
    ip: String,
    device_nm: String,
}

fn is_tool_agent(lower: &str) -> bool {
    const TOKENS: &[&str] = &[
        "curl", "wget", "python", "httpie", "go-http-client", "okhttp", "java/",
        "libwww", "scrapy", "node-fetch", "axios", "undici", "postman", "insomnia",
        "headless", "phantomjs", "selenium", "puppeteer", "playwright", "spider", "crawler",
    ];
    if TOKENS.iter().any(|t| lower.contains(t)) {
        return true;
    }
    if let Some(pos) = lower.find("bot") {
        let after = lower.as_bytes().get(pos + 3);
        return after.is_none_or(|b| !b.is_ascii_alphanumeric() && *b != b'_');
    }
    false
}

fn is_browser_agent(agent: &str) -> bool {
    agent.starts_with("Mozilla/5.0 ")
        && ["Chrome/", "Firefox/", "Safari/", "Edg/", "OPR/"]
            .iter()
            .any(|t| agent.contains(t))
}

fn leading_zero_bits(bytes: &[u8]) -> u32 {
    let mut n = 0u32;
    for &b in bytes {
        if b != 0 {
            return n + b.leading_zeros();
        }
        n += 8;
    }
    n
}

async fn new_risk_challenge(state: &AppState, client: &str, score: i64) -> Option<Value> {
    let id = new_token()[..32].to_string();
    let salt = new_token()[..32].to_string();
    let bits = if score >= (RISK_MEDIUM + RISK_HIGH) / 2 { 18 } else { 16 };
    let val = format!("{client}|{salt}|{bits}");
    state.redis.set_str_ex(&risk_key("proof", &id), &val, PROOF_TTL_SECS).await.ok()?;
    Some(json!({ "id": id, "salt": salt, "bits": bits }))
}

async fn risk_proof_ok(state: &AppState, proof: &str, client: &str) -> bool {
    let Some((id, nonce)) = proof.split_once(':') else {
        return false;
    };
    if id.len() != 32 || nonce.is_empty() || nonce.len() > 20 {
        return false;
    }
    let key = risk_key("proof", id);
    let Some(mut conn) = redis_conn(state).await else {
        return false;
    };
    let stored: Option<String> = redis::cmd("GET").arg(&key).query_async(&mut conn).await.ok().flatten();
    let Some(stored) = stored else {
        return false;
    };
    let deleted: i64 = redis::cmd("DEL").arg(&key).query_async(&mut conn).await.unwrap_or(0);
    if deleted != 1 {
        return false;
    }
    let parts: Vec<&str> = stored.split('|').collect();
    if parts.len() != 3 || parts[0] != client {
        return false;
    }
    let Ok(need) = parts[2].parse::<u32>() else {
        return false;
    };
    let sum = Sha256::digest(format!("{}{nonce}", parts[1]).as_bytes());
    leading_zero_bits(&sum) >= need
}

fn log_risk(state: &Arc<AppState>, ctx: &RiskCtx, decision: &str, fallback_login: &str) {
    let login = if ctx.login.is_empty() { fallback_login } else { ctx.login.as_str() };
    if login.is_empty() {
        return;
    }
    let mut doc_out = doc! {
        "_id": new_uuid(),
        "lk": login_hash(login),
        "at": bson_now_ms(),
        "action": ctx.action,
        "decision": decision,
        "level": ctx.level,
        "score": ctx.score,
        "ip": &ctx.ip,
        "device": &ctx.device_nm,
    };
    if !ctx.reasons.is_empty() {
        doc_out.insert("reasons", ctx.reasons.clone());
    }
    let db = state.db.clone_arc_fields();
    let id = gstr(&doc_out, "_id");
    tokio::spawn(async move {
        if let Err(e) = db.insert_doc(&db.main_ks, "signins", &id, &doc_out).await {
            tracing::warn!("sign-in log failed: {e:#}");
        }
    });
}

async fn risk_check_pre(
    state: &Arc<AppState>,
    headers: &HeaderMap,
    action: &'static str,
    path: &'static str,
    login_raw: &str,
) -> Result<RiskCtx, Response> {
    let ip = client_ip(headers);
    let agent = headers.get("user-agent").and_then(|v| v.to_str().ok()).unwrap_or("");
    let lower = agent.to_ascii_lowercase();
    let login = {
        let t = login_raw.trim().to_ascii_lowercase();
        if t.len() > 254 { String::new() } else { t }
    };
    let device = device_of(headers);
    let client = hash12(&format!("{ip}|"));
    let keys = [
        risk_key("client", &client),
        risk_key("ip", &ip),
        risk_key("login", &hash12(&login)),
        risk_key("known", &device),
    ];
    let Some(mut conn) = redis_conn(state).await else {
        return Err(fail_resp(503, "Authentication service unavailable"));
    };
    let vals: Vec<Option<String>> = redis::cmd("MGET")
        .arg(&keys)
        .query_async(&mut conn)
        .await
        .map_err(|_| fail_resp(503, "Authentication service unavailable"))?;
    let parse_n = |idx: usize| -> i64 {
        vals.get(idx)
            .and_then(Option::as_deref)
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(0)
    };
    let client_fails = parse_n(0);
    let ip_fails = parse_n(1);
    let login_fails = if login.is_empty() { 0 } else { parse_n(2) };
    let known = !device.is_empty() && vals.get(3).and_then(Option::as_ref).is_some();

    let mut ctx = RiskCtx {
        keys,
        login,
        device,
        action,
        path,
        level: "low",
        score: 0,
        reasons: Vec::new(),
        ip,
        device_nm: device_name(agent),
    };

    if client_fails >= RISK_LOCK_AT {
        let ttl: i64 = redis::cmd("TTL").arg(&ctx.keys[0]).query_async(&mut conn).await.unwrap_or(60);
        ctx.level = "high";
        ctx.reasons = vec![format!("{client_fails} wrong tries from this device and network")];
        log_risk(state, &ctx, "locked", "");
        strike(state, headers, STRIKE_LOCKED, &format!("another {action} while locked after wrong tries")).await;
        let retry = ttl.max(60);
        let mins = ((ttl + 30) / 60).max(1);
        let mut resp = fail_resp(
            429,
            &format!("Too many wrong tries from this device. It is locked for {mins} minutes; you can reset your password by email meanwhile."),
        );
        if let Ok(hv) = HeaderValue::from_str(&retry.to_string()) {
            resp.headers_mut().insert(RETRY_AFTER, hv);
        }
        return Err(resp);
    }

    let mut score = 0i64;
    let mut reasons = Vec::new();
    let mut add = |pts: i64, why: String| {
        score += pts;
        reasons.push(why);
    };
    if agent.is_empty() {
        add(40, "no browser name".into());
    } else if is_tool_agent(&lower) {
        add(45, "a script, not a browser".into());
    }
    if headers.get("accept-language").and_then(|v| v.to_str().ok()).unwrap_or("").is_empty() {
        add(10, "no language".into());
    }
    if is_browser_agent(agent)
        && headers.get("sec-fetch-mode").and_then(|v| v.to_str().ok()).unwrap_or("").is_empty()
    {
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
    if known {
        score = (score - 25).max(0);
        reasons.push("a device that signed in here before".into());
    }
    ctx.score = score;
    ctx.reasons = reasons;

    if score >= RISK_HIGH {
        ctx.level = "high";
        log_risk(state, &ctx, "dropped", "");
        let joined = ctx.reasons.join(", ");
        strike(state, headers, STRIKE_DROPPED, &format!("{action} dropped by the risk check: {joined}")).await;
        let mut resp = fail_resp(
            403,
            "This sign-in was stopped by the safety check. Use a current browser on your own device, or try again later.",
        );
        resp.headers_mut().insert(CONNECTION, HeaderValue::from_static("close"));
        return Err(resp);
    }

    if score >= RISK_MEDIUM {
        ctx.level = "medium";
        let proof = headers.get("x-risk-proof").and_then(|v| v.to_str().ok()).unwrap_or("");
        if !risk_proof_ok(state, proof, &client).await {
            let Some(ch) = new_risk_challenge(state, &client, score).await else {
                return Err(fail_resp(503, "Authentication service unavailable"));
            };
            log_risk(state, &ctx, "challenged", "");
            return Err((
                StatusCode::PRECONDITION_REQUIRED,
                Json(json!({
                    "error": "Checking that this is a person signing in…",
                    "challenge": ch
                })),
            )
                .into_response());
        }
        ctx.reasons.push("passed the check".into());
    }

    Ok(ctx)
}

async fn risk_outcome(state: &Arc<AppState>, ctx: &RiskCtx, status: u16, fallback_login: &str) {
    if matches!(status, 401 | 422 | 410) {
        count_fail(state, &ctx.keys[0]).await;
        let _ = bump_window(state, &ctx.keys[1], RISK_WIDE_TTL_SECS).await;
        if !ctx.login.is_empty() {
            let _ = bump_window(state, &ctx.keys[2], FAIL_WINDOW_SECS).await;
        }
        log_risk(state, ctx, "wrong", fallback_login);
    } else if status == 200 || status == 201 {
        state.redis.del(&ctx.keys[0]).await;
        if !ctx.device.is_empty() && ctx.path != "/api/auth/otp" {
            let _ = state.redis.set_str_ex(&ctx.keys[3], "1", KNOWN_TTL_SECS).await;
        }
        if ctx.level != "low" || ctx.path != "/api/auth/otp" {
            let dec = if ctx.path == "/api/auth/login" || ctx.path == "/api/auth/mpin" {
                "signed in"
            } else {
                "went through"
            };
            log_risk(state, ctx, dec, fallback_login);
        }
    }
}

fn peek_login_from_json(v: Option<&Value>) -> String {
    let Some(v) = v else { return String::new() };
    let l = v.get("login").and_then(Value::as_str).unwrap_or("");
    if !l.is_empty() {
        l.to_string()
    } else {
        v.get("email").and_then(Value::as_str).unwrap_or("").to_string()
    }
}

// =========================================================================
// OTP helpers (otp.go)
// =========================================================================

enum CodeErr {
    Http(u16, &'static str),
}

async fn new_otp_code(state: &Arc<AppState>, purpose: &str, email: &str) -> Result<String, CodeErr> {
    let key = otp_key(purpose, email);
    let wait_k = format!("{key}:wait");
    let digits = code_digits(purpose);

    match state.redis.set_nx_ex(&wait_k, "1", OTP_WAIT_SECS).await {
        Ok(true) => {}
        Ok(false) => return Err(CodeErr::Http(429, "Wait a minute before asking for another code")),
        Err(_) => return Err(CodeErr::Http(503, "Verification service unavailable; try again")),
    }
    let Some(used) = bump_window(state, &format!("{key}:day"), 24 * 3600).await else {
        return Err(CodeErr::Http(503, "Verification service unavailable; try again"));
    };
    if used > OTP_DAILY {
        return Err(CodeErr::Http(429, "Too many codes for this email today. Try again tomorrow."));
    }

    let sent = if purpose == "master" {
        format!("We sent a {digits}-digit code to {}. It expires in 10 minutes.", mask_email(email))
    } else if purpose == "reset" {
        format!("If an account uses {email}, we sent it a 6-digit code. It expires in 10 minutes.")
    } else {
        format!("We sent a {digits}-digit code to {email}. It expires in 10 minutes.")
    };

    if purpose == "reset" {
        let active_exists = state
            .db
            .find_one_unique(&state.db.main_ks, "users", "email_1", &encode_str_key(email))
            .await
            .ok()
            .flatten()
            .is_some_and(|(d, _)| gbool(&d, "active"));
        if !active_exists {
            return Ok(sent);
        }
    }

    let mut buf = [0u8; 8];
    OsRng.fill_bytes(&mut buf);
    let raw_n = u64::from_be_bytes(buf);
    let modulus = 10u64.pow(digits as u32);
    let code = format!("{:0width$}", raw_n % modulus, width = digits);

    let Some(mut conn) = redis_conn(state).await else {
        return Err(CodeErr::Http(503, "Verification service unavailable; try again"));
    };
    let h = otp_hash(purpose, email, &code);
    let mut pipe = redis::pipe();
    pipe.atomic()
        .cmd("DEL").arg(&key).ignore()
        .cmd("HSET").arg(&key).arg("hash").arg(&h).arg("tries").arg(0i64).ignore()
        .cmd("EXPIRE").arg(&key).arg(OTP_TTL_SECS).ignore();
    if pipe.query_async::<()>(&mut conn).await.is_err() {
        return Err(CodeErr::Http(503, "Verification service unavailable; try again"));
    }

    let what = match purpose {
        "register" => "create your AnnexOne company",
        "reset" => "reset your AnnexOne password",
        "master" => "sign in to the AnnexOne master console",
        _ => "verify your AnnexOne action",
    };
    let (subject, body) = if purpose == "master" {
        (
            "Your AnnexOne master console sign-in code".to_string(),
            format!(
                "Your code to {what} is {code}.\r\n\r\nIt expires in 10 minutes. If you did not ask for it, ignore this email.\r\n\r\nIf this was not you, change your password at once: the password was right.\r\n"
            ),
        )
    } else {
        (
            format!("Your AnnexOne code: {code}"),
            format!(
                "Your code to {what} is {code}.\r\n\r\nIt expires in 10 minutes. If you did not ask for it, ignore this email.\r\n"
            ),
        )
    };

    let st = Arc::clone(state);
    let to = email.to_string();
    tokio::spawn(async move {
        if let Err(e) = send_mail(&st.cfg, &to, &subject, &body).await {
            tracing::warn!("verification email to {to} failed: {e:#}");
            st.redis.del_many(&[key, wait_k]).await;
        }
    });
    Ok(sent)
}

async fn check_otp_code(state: &AppState, purpose: &str, email: &str, code: &str) -> Result<(), (u16, &'static str)> {
    let trimmed = code.trim();
    let expected = if trimmed.len() == code_digits(purpose) {
        otp_hash(purpose, email, trimmed)
    } else {
        String::new()
    };
    let key = otp_key(purpose, email);
    let Some(mut conn) = redis_conn(state).await else {
        return Err((503, "Verification service unavailable; try again"));
    };
    let res: i64 = CHECK_OTP_SCRIPT
        .key(&key)
        .arg(&expected)
        .arg(OTP_ATTEMPTS)
        .invoke_async(&mut conn)
        .await
        .map_err(|_| (503, "Verification service unavailable; try again"))?;
    match res {
        0 => Ok(()),
        -1 => Err((422, "The code has expired; ask for a new one")),
        -2 => Err((422, "Too many wrong codes; ask for a new one")),
        _ => Err((422, "The code is incorrect")),
    }
}

// =========================================================================
// Lookup, password, taken, industry, privacy & session helpers
// =========================================================================

async fn taken_check(
    state: &AppState,
    username: &str,
    slug: &str,
    gstin: &str,
) -> anyhow::Result<&'static str> {
    if !username.is_empty() {
        let uk = encode_str_key(username);
        if state.db.find_one_unique(&state.db.main_ks, "users", "uname_1", &uk).await?.is_some()
            || state.db.find_one_unique(&state.db.main_ks, "companies", "uname_1", &uk).await?.is_some()
        {
            return Ok(taken_word("uname"));
        }
    }
    if !slug.is_empty()
        && state
            .db
            .find_one_unique(&state.db.main_ks, "companies", "slug_1", &encode_str_key(slug))
            .await?
            .is_some()
    {
        return Ok(taken_word("slug"));
    }
    if !gstin.is_empty()
        && state
            .db
            .find_one_unique(&state.db.main_ks, "companies", "gstin_1", &encode_str_key(gstin))
            .await?
            .is_some()
    {
        return Ok(taken_word("gstin"));
    }
    Ok("")
}

async fn find_login_target(
    state: &AppState,
    login_raw: &str,
) -> anyhow::Result<Option<(Document, Document, String)>> {
    let login = login_raw.trim().to_ascii_lowercase();
    if login.is_empty() {
        return Ok(None);
    }
    let user_opt = if login.contains('@') {
        state
            .db
            .find_one_unique(&state.db.main_ks, "users", "email_1", &encode_str_key(&login))
            .await?
    } else {
        state
            .db
            .find_one_unique(&state.db.main_ks, "users", "uname_1", &encode_str_key(&login))
            .await?
    };
    if let Some((u, _)) = user_opt {
        if gbool(&u, "active") {
            let tid = gstr(&u, "tid");
            let Some((co, _)) = state.db.get_doc(&state.db.main_ks, "companies", &tid).await? else {
                return Ok(None);
            };
            let target = if !login.contains('@') && gstr(&u, "uname") == login {
                tid
            } else {
                String::new()
            };
            return Ok(Some((u, co, target)));
        }
    }
    if !login.contains('@') {
        if let Some((co, _)) = state
            .db
            .find_one_unique(&state.db.main_ks, "companies", "uname_1", &encode_str_key(&login))
            .await?
        {
            let cid = gstr(&co, "_id");
            let own_id = gstr(&co, "own");
            let mut owner = None;
            if !own_id.is_empty() {
                if let Some((u, _)) = state.db.get_doc(&state.db.main_ks, "users", &own_id).await? {
                    if gstr(&u, "role") == "owner" && gbool(&u, "active") {
                        owner = Some(u);
                    }
                }
            }
            if owner.is_none() {
                for (u, _) in state.db.find_docs_by_tid(&state.db.main_ks, "users", &cid).await? {
                    if gstr(&u, "role") == "owner" && gbool(&u, "active") {
                        owner = Some(u);
                        break;
                    }
                }
            }
            if owner.is_none() {
                for (u, _) in state
                    .db
                    .query_idx_docs(
                        &state.db.main_ks,
                        "users",
                        "firms_1",
                        encode_str_key(&cid),
                        None,
                        None,
                        false,
                        false,
                        Some(5),
                    )
                    .await?
                {
                    if gstr(&u, "role") == "owner" && gbool(&u, "active") {
                        owner = Some(u);
                        break;
                    }
                }
            }
            if let Some(u) = owner {
                return Ok(Some((u, co, cid)));
            }
        }
    }
    Ok(None)
}

async fn authenticate_login(
    state: &AppState,
    user_doc: &Document,
    mut company_doc: Document,
    target_company_id: &str,
    password: &str,
    allow_firms: bool,
) -> (Document, bool, bool) {
    let user_tid = gstr(user_doc, "tid");
    if !target_company_id.is_empty() {
        if target_company_id == user_tid {
            let ok = bcrypt_verify_async(password.to_string(), gstr(user_doc, "pwd_h")).await;
            return (company_doc, true, ok);
        }
        if !allow_firms {
            let _ = bcrypt_verify_async(password.to_string(), DUMMY_HASH.to_string()).await;
            return (Document::new(), false, false);
        }
        if gstr(&company_doc, "_id") != target_company_id {
            match state.db.get_doc(&state.db.main_ks, "companies", target_company_id).await {
                Ok(Some((co, _))) => company_doc = co,
                _ => return (Document::new(), false, false),
            }
        }
        let fpw = gstr(&company_doc, "fpw_h");
        if fpw.is_empty() {
            let _ = bcrypt_verify_async(password.to_string(), DUMMY_HASH.to_string()).await;
            return (company_doc, false, false);
        }
        let ok = bcrypt_verify_async(password.to_string(), fpw).await;
        return (company_doc, false, ok);
    }

    if bcrypt_verify_async(password.to_string(), gstr(user_doc, "pwd_h")).await {
        return (company_doc, true, true);
    }
    if allow_firms && gstr(user_doc, "role") == "owner" {
        if let Ok(firms) = user_doc.get_array("firms") {
            let keys: Vec<Vec<u8>> = firms
                .iter()
                .filter_map(Bson::as_str)
                .filter(|s| !s.is_empty())
                .map(encode_str_key)
                .collect();
            if let Ok(rows) = state.db.batch_get_docs(&state.db.main_ks, "companies", &keys).await {
                for (_, raw, _) in rows {
                    if let Ok(f) = bson::from_slice::<Document>(&raw) {
                        let fpw = gstr(&f, "fpw_h");
                        if !fpw.is_empty()
                            && bcrypt_verify_async(password.to_string(), fpw).await
                        {
                            return (f, false, true);
                        }
                    }
                }
            }
        }
    }
    (company_doc, false, false)
}

async fn password_taken(state: &AppState, user_doc: &Document, firm_id: &str, password: &str) -> bool {
    if firm_id != gstr(user_doc, "tid")
        && bcrypt_verify_async(password.to_string(), gstr(user_doc, "pwd_h")).await
    {
        return true;
    }
    for fid in firm_ids(user_doc) {
        if fid == firm_id {
            continue;
        }
        if let Ok(Some((co, _))) = state.db.get_doc(&state.db.main_ks, "companies", &fid).await {
            let fpw = gstr(&co, "fpw_h");
            if !fpw.is_empty() && bcrypt_verify_async(password.to_string(), fpw).await {
                return true;
            }
        }
    }
    false
}

fn device_mode(company: &Document) -> (&'static str, Vec<String>) {
    let dm = gstr(company, "dev_mode");
    if dm == "selected" || dm == "this" {
        let allowed = company
            .get_array("allow_dev")
            .ok()
            .map(|a| a.iter().filter_map(Bson::as_str).map(String::from).collect())
            .unwrap_or_default();
        return (if dm == "selected" { "selected" } else { "this" }, allowed);
    }
    let only = gstr(company, "only_dev");
    if !only.is_empty() {
        return ("selected", vec![only]);
    }
    ("any", Vec::new())
}

fn dev_ref(device: &str) -> String {
    let sum = Sha256::digest(format!("priv-device:{device}").as_bytes());
    hex::encode(&sum[..8])
}

async fn device_pins_map(state: &AppState, user_id: &str, device: &str) -> BTreeMap<String, Document> {
    let mut out = BTreeMap::new();
    if device.is_empty() {
        return out;
    }
    let Ok((_, kid)) = load_pin_secret(state) else {
        return out;
    };
    let rows = state
        .db
        .query_idx_docs(&state.db.main_ks, "mpins", "dev_1", encode_str_key(device), None, None, false, false, None)
        .await
        .unwrap_or_default();
    for (p, _) in rows {
        if gstr(&p, "uid") == user_id && pin_live(&p, &kid) {
            out.insert(gstr(&p, "tid"), p);
        }
    }
    out
}

async fn device_pin_list(state: &AppState, device: &str) -> (Vec<Document>, bool) {
    let rows = state
        .db
        .query_idx_docs(&state.db.main_ks, "mpins", "dev_1", encode_str_key(device), None, None, false, false, None)
        .await
        .unwrap_or_default();
    let Ok((_, kid)) = load_pin_secret(state) else {
        return (Vec::new(), false);
    };
    let now_ms = Utc::now().timestamp_millis();
    let max_age_ms = 60 * 24 * 3600 * 1000i64;
    let mut out = Vec::new();
    let mut aged = false;
    for (p, _) in rows {
        if pin_live(&p, &kid) {
            out.push(p);
        } else {
            let at_ms = gdt_ms(&p, "c_at");
            if gi64(&p, "v") == 2 && gstr(&p, "kid") == kid && (now_ms - at_ms) > max_age_ms {
                aged = true;
            }
            let _ = state.db.delete_doc(&state.db.main_ks, "mpins", &gstr(&p, "_id")).await;
        }
    }
    out.sort_by_key(|p| std::cmp::Reverse(gdt_ms(p, "used").max(gdt_ms(p, "c_at"))));
    (out, aged)
}

async fn firm_list_json(state: &AppState, user_doc: &Document, sess: &Session) -> Vec<Value> {
    if gstr(user_doc, "role") != "owner" {
        return Vec::new();
    }
    let rows = firm_companies(state, user_doc).await;
    let pins = device_pins_map(state, &gstr(user_doc, "_id"), &sess.device).await;
    let main_tid = gstr(user_doc, "tid");
    let mut out = Vec::new();
    for f in rows {
        let id = gstr(&f, "_id");
        let priv_on = gbool(&f, "priv");
        if priv_on && id != sess.tenant_id {
            continue;
        }
        let mut fm = json!({
            "id": id,
            "name": gstr(&f, "name"),
            "gstin": gstr(&f, "gstin"),
            "city": gstr(&f, "city"),
            "main": id == main_tid,
            "pin": pins.contains_key(&id) && !priv_on,
            "password": !gstr(&f, "fpw_h").is_empty(),
            "private": priv_on,
        });
        let uname = gstr(&f, "uname");
        if !uname.is_empty() {
            fm.as_object_mut().unwrap().insert("username".into(), json!(uname));
        }
        out.push(fm);
    }
    out
}

async fn end_sessions(state: &AppState, user_id: &str, keep_key: &str) {
    if keep_key.is_empty() {
        end_printers_for_user(state, user_id).await;
    }
    let skey = user_sessions_key(user_id);
    let keys = state.redis.smembers_str(&skey).await;
    let mut to_del = Vec::new();
    let mut srem_keys = Vec::new();
    for k in keys {
        if k != keep_key {
            to_del.push(k.clone());
            srem_keys.push(k.clone());
            state.auth.hot_sessions.remove(&k);
        }
    }
    state.redis.srem_many(&skey, &srem_keys).await;
    if keep_key.is_empty() {
        to_del.push(skey);
    }
    state.redis.del_many(&to_del).await;
}

async fn end_sessions_in(state: &AppState, user_id: &str, tid: &str, keep_key: &str) {
    let Ok(map) = sessions_of(state, user_id).await else {
        return;
    };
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

async fn drop_pins(state: &AppState, user_id: &str) {
    let rows = state
        .db
        .query_idx_docs(
            &state.db.main_ks,
            "mpins",
            "uid_1_c_at_1",
            encode_str_key(user_id),
            None,
            None,
            false,
            false,
            None,
        )
        .await
        .unwrap_or_default();
    for (d, _) in rows {
        let _ = state.db.delete_doc(&state.db.main_ks, "mpins", &gstr(&d, "_id")).await;
    }
}

async fn claim_root(state: &AppState) -> String {
    if let Ok(Some((meta, _))) = state.db.get_doc(&state.db.main_ks, "meta", "root").await {
        let uid = gstr(&meta, "user");
        if !uid.is_empty() {
            let _ = state
                .db
                .update_doc_with(&state.db.main_ks, "users", &uid, |old| {
                    if gbool(old, "root") {
                        return Ok(None);
                    }
                    let mut n = old.clone();
                    n.insert("root", true);
                    Ok(Some((n, ())))
                })
                .await;
        }
        return uid;
    }
    let email = state.cfg.root_email.trim().to_ascii_lowercase();
    if email.is_empty() {
        return String::new();
    }
    let Ok(Some((u, _))) = state
        .db
        .find_one_unique(&state.db.main_ks, "users", "email_1", &encode_str_key(&email))
        .await
    else {
        return String::new();
    };
    if gstr(&u, "role") != "owner" {
        return String::new();
    }
    let uid = gstr(&u, "_id");
    let claim = doc! {
        "_id": "root",
        "user": &uid,
        "email": &email,
        "at": bson_now_ms(),
    };
    if state.db.insert_doc(&state.db.main_ks, "meta", "root", &claim).await.is_err() {
        if let Ok(Some((meta, _))) = state.db.get_doc(&state.db.main_ks, "meta", "root").await {
            return gstr(&meta, "user");
        }
        return String::new();
    }
    let _ = state
        .db
        .update_doc_with(&state.db.main_ks, "users", &uid, |old| {
            let mut n = old.clone();
            n.insert("root", true);
            Ok(Some((n, ())))
        })
        .await;
    tracing::info!("root account: {} ({email}) is the root account of this server", gstr(&u, "name"));
    uid
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PrivLoginRequest {
    id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    secret: String,
    company_id: String,
    company_name: String,
    user_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    owner_tenant: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    device_id: String,
    device_ref: String,
    device_name: String,
    home: bool,
    keep: bool,
    status: String,
    at: DateTime<Utc>,
}

async fn private_owner_tenant(state: &AppState, user_doc: &Document, company_doc: &Document) -> String {
    let tid = gstr(user_doc, "tid");
    if !gstr(user_doc, "_id").is_empty() && !tid.is_empty() && gstr(user_doc, "role") == "owner" {
        return tid;
    }
    let own_id = gstr(company_doc, "own");
    if !own_id.is_empty() {
        if let Ok(Some((owner, _))) = state.db.get_doc(&state.db.main_ks, "users", &own_id).await {
            let otid = gstr(&owner, "tid");
            if !otid.is_empty() {
                return otid;
            }
        }
    }
    gstr(company_doc, "_id")
}

async fn private_gate(
    state: &AppState,
    headers: &HeaderMap,
    user_doc: &Document,
    company_doc: &Document,
    device_id: &str,
    home: bool,
    keep: bool,
) -> Option<Response> {
    if !gbool(company_doc, "priv") {
        return None;
    }
    let (mode, allowed) = device_mode(company_doc);
    if mode == "any" || allowed.iter().any(|d| d == device_id) {
        return None;
    }
    let co_name = gstr(company_doc, "name");
    let cid = gstr(company_doc, "_id");
    if mode == "this" {
        return Some(fail_resp(
            403,
            &format!("{co_name} opens only on the one device chosen for it under Settings → Companies"),
        ));
    }
    let blocked = company_doc
        .get_array("block_dev")
        .ok()
        .is_some_and(|a| a.iter().filter_map(Bson::as_str).any(|d| d == device_id));
    if blocked {
        return Some(fail_resp(
            403,
            &format!("{co_name} blocked this device from signing in"),
        ));
    }
    let owner_tenant = private_owner_tenant(state, user_doc, company_doc).await;
    let ua = headers.get("user-agent").and_then(|v| v.to_str().ok()).unwrap_or("");
    let req = PrivLoginRequest {
        id: new_uuid(),
        secret: new_token(),
        company_id: cid.clone(),
        company_name: co_name.clone(),
        user_id: gstr(user_doc, "_id"),
        owner_tenant: owner_tenant.clone(),
        device_id: device_id.to_string(),
        device_ref: dev_ref(device_id),
        device_name: device_name(ua),
        home,
        keep,
        status: "pending".into(),
        at: Utc::now(),
    };
    let Ok(raw) = serde_json::to_vec(&req) else {
        return Some(fail_resp(500, "Could not start device approval"));
    };
    let rk = format!("priv:req:{}", req.id);
    if state.redis.set_bytes_ex(&rk, &raw, PRIV_REQ_TTL_SECS).await.is_err() {
        return Some(fail_resp(503, "Could not start device approval; try again"));
    }
    let set_k = format!("priv:reqs:{cid}");
    state.redis.sadd_str(&set_k, &req.id).await;
    if let Some(mut conn) = redis_conn(state).await {
        let _: Result<(), _> = redis::cmd("EXPIRE")
            .arg(&set_k)
            .arg(PRIV_REQ_TTL_SECS as i64)
            .query_async(&mut conn)
            .await;
    }
    state.redis.publish_changed(&cid, "priv-requests", "", false);
    if !owner_tenant.is_empty() && owner_tenant != cid {
        state.redis.publish_changed(&owner_tenant, "priv-requests", "", false);
    }
    Some(
        (
            StatusCode::ACCEPTED,
            Json(json!({
                "approvalRequired": true,
                "requestId": req.id,
                "secret": req.secret,
                "companyName": co_name,
                "deviceName": req.device_name,
                "message": "Login approval requested on signed-in devices"
            })),
        )
            .into_response(),
    )
}

async fn private_signed_in(
    state: &AppState,
    user_doc: &Document,
    company_doc: &Document,
    keep_key: &str,
    sess: &Session,
) {
    let cid = gstr(company_doc, "_id");
    let uid = gstr(user_doc, "_id");
    let (mode, _) = device_mode(company_doc);
    if mode != "selected" {
        end_sessions_in(state, &uid, &cid, keep_key).await;
    }
    if sess.device.is_empty() {
        return;
    }
    let dev = sess.device.clone();
    let nm = device_name(&sess.agent);
    let now = BsonDateTime::from_millis(sess.at.timestamp_millis());
    let _ = state
        .db
        .update_doc_with(&state.db.main_ks, "companies", &cid, |old| {
            let mut n = old.clone();
            let mut list: Vec<Document> = n
                .get_array("priv_dev")
                .ok()
                .map(|a| {
                    a.iter()
                        .filter_map(Bson::as_document)
                        .filter(|d| gstr(d, "id") != dev)
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            list.insert(0, doc! { "id": &dev, "name": &nm, "at": now });
            list.truncate(MAX_PRIV_DEVICES);
            n.insert("priv_dev", list.into_iter().map(Bson::Document).collect::<Vec<_>>());
            Ok(Some((n, ())))
        })
        .await;
    state.auth.hot_companies.remove(&cid);
}

async fn lock_in(
    state: &AppState,
    headers: &HeaderMap,
    user_doc: &mut Document,
    company_doc: &mut Document,
    keep: bool,
) -> Result<(), Response> {
    let u_del = user_doc.get_datetime("del_at").ok().and_then(|d| DateTime::from_timestamp_millis(d.timestamp_millis()));
    let c_del = company_doc.get_datetime("del_at").ok().and_then(|d| DateTime::from_timestamp_millis(d.timestamp_millis()));
    if u_del.is_none() && c_del.is_some() && gstr(user_doc, "role") != "owner" {
        let when = day_label(c_del.unwrap());
        return Err(fail_resp(
            403,
            &format!("{} is being deleted on {when} and is locked until then. Ask its owner.", gstr(company_doc, "name")),
        ));
    }
    let Some(at) = u_del.or(c_del) else {
        return Ok(());
    };
    if !keep {
        let when = day_label(at);
        return Err(fail_resp(
            423,
            &format!("This account is locked and will be deleted on {when}. Tick Keep my account to stop that and sign in."),
        ));
    }
    let uid = gstr(user_doc, "_id");
    let _ = state
        .db
        .update_doc_with(&state.db.main_ks, "users", &uid, |old| {
            let mut n = old.clone();
            n.remove("del_at");
            Ok(Some((n, ())))
        })
        .await;
    if gstr(user_doc, "role") == "owner" {
        for fid in firm_ids(user_doc) {
            let _ = state
                .db
                .update_doc_with(&state.db.main_ks, "companies", &fid, |old| {
                    let mut n = old.clone();
                    n.remove("del_at");
                    Ok(Some((n, ())))
                })
                .await;
            state.auth.hot_companies.remove(&fid);
        }
    }
    let actor = dummy_actor(headers, user_doc, &gstr(user_doc, "tid"));
    spawn_audit(
        &state.db,
        &actor,
        "kept account",
        "users",
        &uid,
        &format!("{} stopped the deletion of their account", gstr(user_doc, "name")),
        "POST",
        "/api/auth/login",
        Some(&json!({ "deleteAt": at.to_rfc3339() })),
        Some(&json!({ "deleteAt": Value::Null })),
    );
    forget_user_cache(&state.auth, &state.redis, &state.db, &uid).await;
    user_doc.remove("del_at");
    company_doc.remove("del_at");
    Ok(())
}

/// Creates a Redis session, handles private company single-device eviction, updates `last_tid`,
/// writes the sign-in audit event, and attaches host-only `HttpOnly; SameSite=Strict` cookies.
#[allow(clippy::too_many_arguments)]
pub async fn create_session(
    state: &AppState,
    headers: &HeaderMap,
    user_doc: &Document,
    company_doc: &Document,
    home: bool,
    resume: Option<&str>,
    new_device_token: Option<&str>,
    device_id: &str,
) -> Response {
    let token = new_token();
    let skey = session_key(&token);
    let now = Utc::now();
    let uid = gstr(user_doc, "_id");
    let cid = gstr(company_doc, "_id");
    let master = on_master(state, headers);
    let ua_raw = headers.get("user-agent").and_then(|v| v.to_str().ok()).unwrap_or("");
    let agent: String = ua_raw.chars().take(300).collect();

    let sess = Session {
        user_id: uid.clone(),
        tenant_id: cid.clone(),
        csrf: new_token(),
        device: device_id.to_string(),
        agent: agent.clone(),
        ip: client_ip(headers),
        at: now,
        seen: now,
        home,
        master,
    };
    let Ok(data) = serde_json::to_vec(&sess) else {
        return fail_resp(503, "Cannot start a session; try signing in again");
    };
    let Some(mut conn) = redis_conn(state).await else {
        return fail_resp(503, "Cannot start a session; try signing in again");
    };
    let us_key = user_sessions_key(&uid);
    let mut pipe = redis::pipe();
    pipe.atomic()
        .cmd("SET").arg(&skey).arg(&data).arg("EX").arg(SESSION_TTL_SECS).ignore()
        .cmd("SADD").arg(&us_key).arg(&skey).ignore()
        .cmd("EXPIRE").arg(&us_key).arg(SESSION_TTL_SECS).ignore();
    if sess.master && gbool(user_doc, "root") {
        let rk = root_unlock_key(&state.cfg, &skey);
        pipe.cmd("SET").arg(&rk).arg(now.timestamp()).arg("EX").arg(ROOT_UNLOCK_IDLE_SECS as i64).ignore();
    }
    if pipe.query_async::<()>(&mut conn).await.is_err() {
        return fail_resp(503, "Cannot start a session; try signing in again");
    }

    if gbool(company_doc, "priv") {
        private_signed_in(state, user_doc, company_doc, &skey, &sess).await;
    }

    let actor = dummy_actor(headers, user_doc, &cid);
    spawn_audit(
        &state.db,
        &actor,
        "signed in",
        "users",
        &uid,
        &format!("{} signed in on {}", gstr(user_doc, "name"), device_name(&agent)),
        "POST",
        "/api/auth/login",
        None::<&Value>,
        Some(&json!({
            "userId": uid,
            "email": gstr(user_doc, "email"),
            "role": gstr(user_doc, "role"),
            "companyId": cid,
            "master": master
        })),
    );

    if gstr(user_doc, "role") == "owner"
        && gstr(user_doc, "last_tid") != cid
        && resume.is_none()
        && !gbool(company_doc, "priv")
    {
        let cid_copy = cid.clone();
        let _ = state
            .db
            .update_doc_with(&state.db.main_ks, "users", &uid, |old| {
                let mut n = old.clone();
                n.insert("last_tid", &cid_copy);
                Ok(Some((n, ())))
            })
            .await;
        forget_user_cache(&state.auth, &state.redis, &state.db, &uid).await;
    }

    let mut message = format!("Welcome, {}", gstr(user_doc, "name"));
    if cid != gstr(user_doc, "tid") {
        message.push_str(&format!(" · working in {}", gstr(company_doc, "name")));
    }
    let firms = firm_list_json(state, user_doc, &sess).await;
    let access = access_for(&state.db, &state.redis, &state.auth, &cid).await.ok();
    let mut reply = json!({
        "message": message,
        "user": user_doc_to_json(user_doc),
        "company": company_doc_to_json(company_doc),
        "csrfToken": sess.csrf,
        "root": gbool(user_doc, "root"),
        "firms": firms,
        "access": access,
    });
    if let Some(r) = resume {
        reply.as_object_mut().unwrap().insert("resume".into(), json!(r));
    }

    let mut resp = (StatusCode::OK, Json(reply)).into_response();
    let secure = secure_cookies(&state.cfg);
    resp.headers_mut()
        .append(SET_COOKIE, session_cookie_header(&token, secure, SESSION_TTL_SECS));
    attach_device_cookie(&mut resp, &state.cfg, new_device_token);
    resp
}

async fn finish_login(
    state: &AppState,
    headers: &HeaderMap,
    mut user_doc: Document,
    mut company_doc: Document,
    home: bool,
    keep: bool,
    device_id: &str,
    new_device_token: Option<&str>,
) -> Response {
    let master = on_master(state, headers);
    let user_tid = gstr(&user_doc, "tid");
    let last_tid = gstr(&user_doc, "last_tid");
    let resume = if home
        && !master
        && gstr(&user_doc, "role") == "owner"
        && !last_tid.is_empty()
        && last_tid != user_tid
        && firm_ids(&user_doc).contains(&last_tid)
        && device_pins_map(state, &gstr(&user_doc, "_id"), device_id)
            .await
            .contains_key(&last_tid)
    {
        Some(last_tid)
    } else {
        None
    };

    if let Err(r) = lock_in(state, headers, &mut user_doc, &mut company_doc, keep).await {
        return r;
    }

    if let Some(old) = cookie_value(headers, "annexprime_session") {
        if old.len() == 64 {
            let sk = session_key(&old);
            state.redis.del(&sk).await;
            state.auth.hot_sessions.remove(&sk);
            state.redis.srem_str(&user_sessions_key(&gstr(&user_doc, "_id")), &sk).await;
        }
    }

    create_session(
        state,
        headers,
        &user_doc,
        &company_doc,
        home,
        resume.as_deref(),
        new_device_token,
        device_id,
    )
    .await
}

async fn pin_check_signin(
    state: &Arc<AppState>,
    headers: &HeaderMap,
    device: &str,
    company_id: &str,
    pin: &str,
    nonce: &str,
    sig_b64: &str,
) -> Result<Document, Response> {
    if pin.len() != 6 || !pin.bytes().all(|b| b.is_ascii_digit()) {
        return Err(fail_resp(400, "Enter the 6-digit M-Pin"));
    }
    if device.is_empty() {
        return Err(fail_resp(404, "This device has no M-Pin. Use the password."));
    }
    let pk = format!("{device}:{company_id}");
    let Some((doc, _)) = state
        .db
        .get_doc(&state.db.main_ks, "mpins", &pk)
        .await
        .map_err(|e| db_err_resp(&e))?
    else {
        return Err(fail_resp(404, "This company has no M-Pin on this device. Add it under Settings → Devices."));
    };
    let key_b64 = gstr(&doc, "key");
    let proof_ok = 'proof: {
        if nonce.len() != 64 || sig_b64.is_empty() {
            break 'proof false;
        }
        let nkey = format!("annexprime:mpin-nonce:{nonce}");
        let owner_opt = state.redis.get_bytes(&nkey).await.ok().flatten();
        state.redis.del(&nkey).await;
        let Some(owner) = owner_opt else { break 'proof false };
        if !const_eq(&owner, device.as_bytes()) {
            break 'proof false;
        }
        use base64::Engine as _;
        let Ok(der) = base64::engine::general_purpose::STANDARD.decode(&key_b64) else {
            break 'proof false;
        };
        if der.is_empty() || der.len() > 200 {
            break 'proof false;
        }
        let Ok(pub_key) = VerifyingKey::from_public_key_der(&der) else {
            break 'proof false;
        };
        let Ok(raw) = base64::engine::general_purpose::STANDARD.decode(sig_b64) else {
            break 'proof false;
        };
        if raw.len() != 64 {
            break 'proof false;
        }
        let Ok(sig) = Signature::from_slice(&raw) else {
            break 'proof false;
        };
        let msg = format!("annexprime-mpin|signin|{nonce}|{company_id}");
        pub_key.verify(msg.as_bytes(), &sig).is_ok()
    };
    if !proof_ok {
        strike(state, headers, STRIKE_KEY, "an M-Pin not signed by the device's own key").await;
        return Err(fail_resp(
            403,
            "This browser could not prove it is the device the M-Pin was saved on. Try again; if it keeps failing, use the password and add the M-Pin again.",
        ));
    }

    let Ok((secret, kid)) = load_pin_secret(state) else {
        return Err(fail_resp(500, "M-Pin service unavailable"));
    };
    if !pin_live(&doc, &kid) {
        let _ = state.db.delete_doc(&state.db.main_ks, "mpins", &pk).await;
        let now_ms = Utc::now().timestamp_millis();
        let aged = (now_ms - gdt_ms(&doc, "c_at")) > 60 * 24 * 3600 * 1000;
        let msg = if aged {
            "This M-Pin expired: M-Pins are changed every 60 days. Sign in with the password, then set a new M-Pin under Settings → Devices."
        } else {
            "This M-Pin has expired. Use the password, then add the M-Pin again under Settings → Devices."
        };
        return Err(fail_resp(410, msg));
    }

    let p_ref = gstr(&doc, "ref");
    let updated = state
        .db
        .update_doc_with(&state.db.main_ks, "mpins", &pk, |old| {
            if gstr(old, "ref") != p_ref {
                return Ok(None);
            }
            let mut n = old.clone();
            n.insert("fails", gi64(old, "fails") + 1);
            Ok(Some((n, ())))
        })
        .await
        .map_err(|e| db_err_resp(&e))?;
    let Some((_, after, _)) = updated else {
        return Err(fail_resp(410, "This M-Pin was just removed. Use the password."));
    };
    let fails = gi64(&after, "fails");
    if fails > MAX_PIN_TRIES {
        let _ = state.db.delete_doc(&state.db.main_ks, "mpins", &pk).await;
        let uid_pin = gstr(&doc, "uid");
        if let Ok(Some((u, _))) = state.db.get_doc(&state.db.main_ks, "users", &uid_pin).await {
            let actor = dummy_actor(headers, &u, company_id);
            spawn_audit(
                &state.db,
                &actor,
                "removed M-Pin",
                "users",
                &uid_pin,
                "M-Pin auto-removed after too many wrong tries",
                "POST",
                "/api/auth/mpin",
                Some(&json!({ "mpin": true })),
                Some(&json!({ "mpin": false, "reason": "max tries exceeded" })),
            );
        }
        return Err(fail_resp(410, "This M-Pin was removed after too many wrong tries. Use the password."));
    }

    let salt = after.get_binary_generic("salt").map(|b| b.as_slice().to_vec()).unwrap_or_default();
    let hash = after.get_binary_generic("hash").map(|b| b.as_slice().to_vec()).unwrap_or_default();
    let dev_c = device.to_string();
    let cid_c = company_id.to_string();
    let pin_c = pin.to_string();
    let matched = tokio::task::spawn_blocking(move || {
        let got = pin_hash(&secret, &dev_c, &cid_c, &pin_c, &salt);
        const_eq(&got, &hash)
    })
    .await
    .unwrap_or(false);

    if !matched {
        let left = MAX_PIN_TRIES - fails;
        if left <= 0 {
            let _ = state.db.delete_doc(&state.db.main_ks, "mpins", &pk).await;
            let uid_pin = gstr(&doc, "uid");
            if let Ok(Some((u, _))) = state.db.get_doc(&state.db.main_ks, "users", &uid_pin).await {
                let actor = dummy_actor(headers, &u, company_id);
                spawn_audit(
                    &state.db,
                    &actor,
                    "removed M-Pin",
                    "users",
                    &uid_pin,
                    &format!("M-Pin auto-removed after {MAX_PIN_TRIES} wrong tries"),
                    "POST",
                    "/api/auth/mpin",
                    Some(&json!({ "mpin": true })),
                    Some(&json!({ "mpin": false, "reason": "wrong mpin tries exhausted" })),
                );
            }
            return Err(fail_resp(
                410,
                &format!("Wrong M-Pin {MAX_PIN_TRIES} times, so it is removed from this device. Use the password."),
            ));
        }
        let word = if left == 1 { "try" } else { "tries" };
        return Err(fail_resp(
            401,
            &format!("Wrong M-Pin. {left} {word} left before it is removed from this device."),
        ));
    }

    let now = bson_now_ms();
    let _ = state
        .db
        .update_doc_with(&state.db.main_ks, "mpins", &pk, |old| {
            if gstr(old, "ref") != p_ref {
                return Ok(None);
            }
            let mut n = old.clone();
            n.insert("fails", 0i64);
            n.insert("used", now);
            Ok(Some((n, ())))
        })
        .await;
    Ok(after)
}

// =========================================================================
// HTTP Handlers
// =========================================================================

/// `POST /api/auth/otp`
pub async fn send_otp(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if let Err(r) = enforce_public_rate_limit(&headers, "auth", 15, 60, &state.redis).await {
        return r;
    }
    let parsed = serde_json::from_slice::<Value>(&body).ok();
    let login_hint = peek_login_from_json(parsed.as_ref());
    let risk_ctx = match risk_check_pre(&state, &headers, "code", "/api/auth/otp", &login_hint).await {
        Ok(c) => c,
        Err(r) => return r,
    };

    let resp = 'resp: {
        let v = parsed.as_ref().unwrap_or(&Value::Null);
        let email = v.get("email").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
        let login = v.get("login").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
        let purpose = v.get("purpose").and_then(Value::as_str).unwrap_or("");
        if purpose == "reset" {
            let target = if !email.is_empty() { email.as_str() } else { login.as_str() };
            if target.is_empty() {
                break 'resp fail_resp(400, "Enter your email or username");
            }
            if !valid_auth_email(target) {
                if target.contains('@') || !valid_username(target) {
                    break 'resp fail_resp(400, "Enter a valid email or username");
                }
                let wk = format!("{}:wait", otp_key("reset-name", target));
                match state.redis.set_nx_ex(&wk, "1", OTP_WAIT_SECS).await {
                    Ok(true) => {}
                    Ok(false) => break 'resp fail_resp(429, "Wait a minute before asking for another code"),
                    Err(_) => break 'resp fail_resp(503, "Verification service unavailable; try again"),
                }
                if let Ok(Some((u, _, _))) = find_login_target(&state, target).await {
                    let u_email = gstr(&u, "email");
                    if !u_email.is_empty() {
                        if let Err(CodeErr::Http(_, msg)) = new_otp_code(&state, "reset", &u_email).await {
                            tracing::warn!("reset code for username {target}: {msg}");
                        }
                    }
                }
                break 'resp ok_val(
                    StatusCode::OK,
                    &format!("If an account uses {target}, we sent a 6-digit code to its email. It expires in 10 minutes."),
                    Value::Null,
                );
            }
            break 'resp match new_otp_code(&state, "reset", target).await {
                Ok(msg) => ok_val(StatusCode::OK, &msg, Value::Null),
                Err(CodeErr::Http(st, msg)) => fail_resp(st, msg),
            };
        }
        if !valid_auth_email(&email) || purpose != "register" {
            break 'resp fail_resp(400, "Enter a valid email");
        }
        let uname = v.get("username").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
        let slug = v.get("slug").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
        let gstin = v.get("gstin").and_then(Value::as_str).unwrap_or("").trim().to_ascii_uppercase();
        match taken_check(&state, &uname, &slug, &gstin).await {
            Ok(w) if !w.is_empty() => break 'resp fail_resp(409, w),
            Err(e) => break 'resp db_err_resp(&e),
            _ => {}
        }
        match new_otp_code(&state, "register", &email).await {
            Ok(msg) => ok_val(StatusCode::OK, &msg, Value::Null),
            Err(CodeErr::Http(st, msg)) => fail_resp(st, msg),
        }
    };

    risk_outcome(&state, &risk_ctx, resp.status().as_u16(), "").await;
    resp
}

/// `POST /api/auth/register`
pub async fn register(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if let Err(r) = enforce_public_rate_limit(&headers, "auth", 15, 60, &state.redis).await {
        return r;
    }
    let parsed = serde_json::from_slice::<Value>(&body).ok();
    let login_hint = peek_login_from_json(parsed.as_ref());
    let risk_ctx = match risk_check_pre(&state, &headers, "register", "/api/auth/register", &login_hint).await {
        Ok(c) => c,
        Err(r) => return r,
    };

    let (device_id, new_dev_tok) = ensure_device(&headers);
    let mut resp = 'resp: {
        let Some(v) = parsed.as_ref() else {
            break 'resp fail_resp(400, "Invalid registration: it is not valid JSON");
        };
        let co_name = title_words(v.get("company").and_then(Value::as_str).unwrap_or(""));
        let slug = v.get("slug").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
        let b_type = v.get("businessType").and_then(Value::as_str).unwrap_or("");
        let phone = v.get("phone").and_then(Value::as_str).unwrap_or("").trim().to_string();
        let addr = v.get("address").and_then(Value::as_str).unwrap_or("").trim().to_string();
        let city = title_words(v.get("city").and_then(Value::as_str).unwrap_or(""));
        let state_raw = title_words(v.get("state").and_then(Value::as_str).unwrap_or(""));
        let pincode = v.get("pincode").and_then(Value::as_str).unwrap_or("").trim().to_string();
        let gstin = v.get("gstin").and_then(Value::as_str).unwrap_or("").trim().to_ascii_uppercase();
        let pan = v.get("pan").and_then(Value::as_str).unwrap_or("").trim().to_ascii_uppercase();
        let name = title_words(v.get("name").and_then(Value::as_str).unwrap_or(""));
        let uname = v.get("username").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
        let email = v.get("email").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
        let password = v.get("password").and_then(Value::as_str).unwrap_or("");
        let otp = v.get("otp").and_then(Value::as_str).unwrap_or("");

        let state_norm = state_of(&state_raw);
        if !(2..=100).contains(&co_name.chars().count()) {
            break 'resp fail_resp(400, "Business name must be 2–100 characters");
        }
        if !BUSINESS_TYPES.contains(&b_type) {
            break 'resp fail_resp(400, "Choose a business type");
        }
        if !valid_auth_email(&email) {
            break 'resp fail_resp(400, "Enter a valid business email");
        }
        if !valid_phone(&phone) {
            break 'resp fail_resp(400, "Enter a valid business phone number");
        }
        if !(5..=500).contains(&addr.chars().count()) {
            break 'resp fail_resp(400, "Enter the business address (5–500 characters)");
        }
        if !(2..=80).contains(&city.chars().count()) || !(2..=80).contains(&state_raw.chars().count()) {
            break 'resp fail_resp(400, "Enter the city and state");
        }
        let Some(state_val) = state_norm else {
            break 'resp fail_resp(400, "Choose the state from the list of states");
        };
        if !valid_pincode(&pincode) {
            break 'resp fail_resp(400, "Enter a 6-digit PIN code");
        }
        if !valid_gstin(&gstin) {
            break 'resp fail_resp(400, "Enter a valid 15-character GSTIN, or leave it blank");
        }
        if !valid_pan(&pan) {
            break 'resp fail_resp(400, "Enter a valid 10-character PAN, or leave it blank");
        }

        let setup = match build_company_setup(v, &gstin) {
            Ok(s) => s,
            Err(r) => break 'resp r,
        };

        if !valid_slug(&slug) {
            break 'resp fail_resp(400, "Company ID must be 3–50 lowercase letters, numbers and single hyphens");
        }
        if !(2..=100).contains(&name.chars().count()) {
            break 'resp fail_resp(400, "Your name must be 2–100 characters");
        }
        if !valid_username(&uname) {
            break 'resp fail_resp(400, USERNAME_RULE);
        }
        if !valid_password(password) {
            break 'resp fail_resp(400, "Password must be 8–72 characters");
        }

        match taken_check(&state, &uname, &slug, &gstin).await {
            Ok(w) if !w.is_empty() => break 'resp fail_resp(409, w),
            Err(e) => break 'resp db_err_resp(&e),
            _ => {}
        }
        if let Err((st, msg)) = check_otp_code(&state, "register", &email, otp).await {
            break 'resp fail_resp(st, msg);
        }

        let Some(hash) = bcrypt_hash_async(password.to_string()).await else {
            break 'resp fail_resp(500, "Unable to secure password");
        };

        let existing_email = state
            .db
            .find_one_unique(&state.db.main_ks, "companies", "email_1", &encode_str_key(&email))
            .await;
        if matches!(existing_email, Ok(Some(_))) {
            break 'resp fail_resp(409, taken_word("email"));
        }

        let cid = new_uuid();
        let uid = new_uuid();
        let now = bson_now_ms();
        let mut co_doc = doc! {
            "_id": &cid,
            "name": &co_name,
            "slug": &slug,
            "uname": &uname,
            "b_type": b_type,
            "ind": setup.ind_key,
            "works_in": &setup.works_in,
            "email": &email,
            "phone": &phone,
            "addr": &addr,
            "city": &city,
            "state": state_val,
            "pin": &pincode,
            "cur": "INR",
            "set": setup.set_doc,
            "c_at": now,
        };
        set_s(&mut co_doc, "gstin", &gstin);
        set_s(&mut co_doc, "pan", &pan);
        if !setup.categories.is_empty() {
            let cats: Vec<Bson> = setup.categories.iter().map(|c| Bson::String((*c).to_string())).collect();
            co_doc.insert("cats", cats);
            co_doc.insert("cats_set", true);
        }
        let mut u_doc = doc! {
            "_id": &uid,
            "tid": &cid,
            "name": &name,
            "uname": &uname,
            "email": &email,
            "pwd_h": &hash,
            "role": "owner",
            "active": true,
            "c_at": now,
        };

        if let Err(e) = state.db.insert_doc(&state.db.main_ks, "companies", &cid, &co_doc).await {
            break 'resp db_err_resp(&e);
        }
        if let Err(e) = state.db.insert_doc(&state.db.main_ks, "users", &uid, &u_doc).await {
            let _ = state.db.delete_doc(&state.db.main_ks, "companies", &cid).await;
            break 'resp db_err_resp(&e);
        }

        let actor = dummy_actor(&headers, &u_doc, &cid);
        spawn_audit(
            &state.db,
            &actor,
            "created company",
            "companies",
            &cid,
            &co_name,
            "POST",
            "/api/auth/register",
            None::<&Value>,
            Some(&company_doc_to_json(&co_doc)),
        );
        spawn_audit(
            &state.db,
            &actor,
            "created owner",
            "users",
            &uid,
            &name,
            "POST",
            "/api/auth/register",
            None::<&Value>,
            Some(&user_doc_to_json(&u_doc)),
        );

        if claim_root(&state).await == uid {
            u_doc.insert("root", true);
        }

        create_session(
            &state,
            &headers,
            &u_doc,
            &co_doc,
            true,
            None,
            new_dev_tok.as_deref(),
            &device_id,
        )
        .await
    };

    attach_device_cookie(&mut resp, &state.cfg, new_dev_tok.as_deref());
    risk_outcome(&state, &risk_ctx, resp.status().as_u16(), "").await;
    resp
}

/// `POST /api/auth/login`
pub async fn login(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if let Err(r) = enforce_public_rate_limit(&headers, "auth", 15, 60, &state.redis).await {
        return r;
    }
    let parsed = serde_json::from_slice::<Value>(&body).ok();
    let login_hint = peek_login_from_json(parsed.as_ref());
    let risk_ctx = match risk_check_pre(&state, &headers, "sign-in", "/api/auth/login", &login_hint).await {
        Ok(c) => c,
        Err(r) => return r,
    };

    let (device_id, new_dev_tok) = ensure_device(&headers);
    let mut resp = 'resp: {
        let Some(v) = parsed.as_ref() else {
            break 'resp fail_resp(400, "Enter your email or username, and your password");
        };
        let login_raw = v.get("login").and_then(Value::as_str).unwrap_or("");
        let password = v.get("password").and_then(Value::as_str).unwrap_or("");
        let keep = v.get("keep").and_then(Value::as_bool).unwrap_or(false);
        let code = v.get("code").and_then(Value::as_str).unwrap_or("");

        if password.is_empty()
            || password.len() > 72
            || login_raw.trim().is_empty()
            || login_raw.len() > 254
        {
            break 'resp fail_resp(400, "Enter your email or username, and your password");
        }
        let ip = client_ip(&headers);
        let fails = fail_key(&ip, &login_raw.trim().to_ascii_lowercase());
        if redis_get_i64(&state, &fails).await >= MAX_FAILS {
            break 'resp fail_resp(
                429,
                "Too many wrong passwords. Try again in 15 minutes, or reset your password.",
            );
        }

        let target = match find_login_target(&state, login_raw).await {
            Ok(Some(t)) => t,
            Ok(None) | Err(_) => {
                let _ = bcrypt_verify_async(password.to_string(), DUMMY_HASH.to_string()).await;
                count_fail(&state, &fails).await;
                break 'resp fail_resp(401, "Email, username or password is incorrect");
            }
        };
        let (user_doc, company_doc, target_company_id) = target;
        let uid = gstr(&user_doc, "_id");
        if redis_get_i64(&state, &account_fail_key(&uid)).await >= MAX_ACCOUNT_FAILS {
            let _ = bcrypt_verify_async(password.to_string(), DUMMY_HASH.to_string()).await;
            break 'resp fail_resp(
                429,
                "Too many wrong passwords. Try again in 15 minutes, or reset your password.",
            );
        }

        let master = on_master(&state, &headers);
        let (company_doc, home, matched) = authenticate_login(
            &state,
            &user_doc,
            company_doc,
            &target_company_id,
            password,
            !master,
        )
        .await;
        if !matched {
            count_fail(&state, &fails).await;
            count_fail(&state, &account_fail_key(&uid)).await;
            break 'resp fail_resp(401, "Email, username or password is incorrect");
        }

        if master && !gbool(&user_doc, "root") {
            count_fail(&state, &fails).await;
            strike(
                &state,
                &headers,
                STRIKE_ROOT,
                "tried to sign in to the master console without being root",
            )
            .await;
            break 'resp fail_resp(401, "Email, username or password is incorrect");
        }

        if master {
            let u_email = gstr(&user_doc, "email");
            if code.trim().is_empty() {
                match new_otp_code(&state, "master", &u_email).await {
                    Ok(sent) => {
                        let actor = dummy_actor(&headers, &user_doc, &gstr(&user_doc, "tid"));
                        let ua = headers.get("user-agent").and_then(|v| v.to_str().ok()).unwrap_or("");
                        spawn_audit(
                            &state.db,
                            &actor,
                            "master code sent",
                            "users",
                            &uid,
                            &format!("A master console sign-in code was emailed for {}", device_name(ua)),
                            "POST",
                            "/api/auth/login",
                            None::<&Value>,
                            Some(&json!({ "master": true })),
                        );
                        break 'resp (
                            StatusCode::ACCEPTED,
                            Json(json!({
                                "message": sent,
                                "codeNeeded": true,
                                "digits": code_digits("master")
                            })),
                        )
                            .into_response();
                    }
                    Err(CodeErr::Http(st, msg)) => break 'resp fail_resp(st, msg),
                }
            }
            if let Err((st, msg)) = check_otp_code(&state, "master", &u_email, code).await {
                if st != 503 {
                    strike(&state, &headers, STRIKE_ROOT_PASS, "a wrong master console sign-in code").await;
                    break 'resp fail_resp(401, msg);
                }
                break 'resp fail_resp(503, msg);
            }
        }

        state.redis.del(&fails).await;
        if let Some(gate_resp) = private_gate(&state, &headers, &user_doc, &company_doc, &device_id, home, keep).await {
            break 'resp gate_resp;
        }
        finish_login(
            &state,
            &headers,
            user_doc,
            company_doc,
            home,
            keep,
            &device_id,
            new_dev_tok.as_deref(),
        )
        .await
    };

    attach_device_cookie(&mut resp, &state.cfg, new_dev_tok.as_deref());
    risk_outcome(&state, &risk_ctx, resp.status().as_u16(), "").await;
    resp
}

/// `POST /api/auth/reset`
pub async fn reset_password(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if let Err(r) = enforce_public_rate_limit(&headers, "auth", 15, 60, &state.redis).await {
        return r;
    }
    let parsed = serde_json::from_slice::<Value>(&body).ok();
    let login_hint = peek_login_from_json(parsed.as_ref());
    let risk_ctx = match risk_check_pre(&state, &headers, "reset", "/api/auth/reset", &login_hint).await {
        Ok(c) => c,
        Err(r) => return r,
    };

    let resp = 'resp: {
        let v = parsed.as_ref().unwrap_or(&Value::Null);
        let raw_login = v.get("login").and_then(Value::as_str).unwrap_or("");
        let raw_email = v.get("email").and_then(Value::as_str).unwrap_or("");
        let login = (if !raw_login.is_empty() { raw_login } else { raw_email })
            .trim()
            .to_ascii_lowercase();
        let otp = v.get("otp").and_then(Value::as_str).unwrap_or("");
        let new_pw = v.get("password").and_then(Value::as_str).unwrap_or("");

        if login.is_empty() || !valid_password(new_pw) {
            break 'resp fail_resp(400, "Enter your email or username, the code and a new 8–72 character password");
        }
        let Ok(Some((user_doc, company_doc, mut target_company_id))) =
            find_login_target(&state, &login).await
        else {
            break 'resp fail_resp(400, "The code has expired; ask for a new one");
        };
        let u_email = gstr(&user_doc, "email");
        if let Err((st, msg)) = check_otp_code(&state, "reset", &u_email, otp).await {
            break 'resp fail_resp(st, msg);
        }
        let user_tid = gstr(&user_doc, "tid");
        if target_company_id.is_empty() {
            target_company_id = user_tid.clone();
        }
        let is_firm = target_company_id != user_tid;
        let co_name = gstr(&company_doc, "name");
        if is_firm {
            let fpw = gstr(&company_doc, "fpw_h");
            if !fpw.is_empty() && bcrypt_verify_async(new_pw.to_string(), fpw).await {
                break 'resp fail_resp(
                    409,
                    &format!("Choose a new password different from the current password of {co_name}"),
                );
            }
        } else if bcrypt_verify_async(new_pw.to_string(), gstr(&user_doc, "pwd_h")).await {
            break 'resp fail_resp(409, "Choose a new password different from your current password");
        }
        if password_taken(&state, &user_doc, &target_company_id, new_pw).await {
            break 'resp fail_resp(
                409,
                "Another company on this account already uses this password. Each company needs its own.",
            );
        }
        let Some(hash) = bcrypt_hash_async(new_pw.to_string()).await else {
            break 'resp fail_resp(500, "Unable to secure password");
        };
        let uid = gstr(&user_doc, "_id");
        let actor = dummy_actor(&headers, &user_doc, &target_company_id);
        if is_firm {
            let cid = gstr(&company_doc, "_id");
            if let Err(e) = state
                .db
                .update_doc_with(&state.db.main_ks, "companies", &cid, |old| {
                    let mut n = old.clone();
                    n.insert("fpw_h", &hash);
                    Ok(Some((n, ())))
                })
                .await
            {
                break 'resp db_err_resp(&e);
            }
            spawn_audit(
                &state.db,
                &actor,
                "reset firm password",
                "companies",
                &cid,
                &format!("{} reset the password of {co_name} with an email code", gstr(&user_doc, "name")),
                "POST",
                "/api/auth/reset",
                Some(&json!({ "passwordChanged": false })),
                Some(&json!({ "passwordChanged": true })),
            );
        } else {
            if let Err(e) = state
                .db
                .update_doc_with(&state.db.main_ks, "users", &uid, |old| {
                    let mut n = old.clone();
                    n.insert("pwd_h", &hash);
                    Ok(Some((n, ())))
                })
                .await
            {
                break 'resp db_err_resp(&e);
            }
            spawn_audit(
                &state.db,
                &actor,
                "reset password",
                "users",
                &uid,
                &format!("{} reset their password with an email code", gstr(&user_doc, "name")),
                "POST",
                "/api/auth/reset",
                Some(&json!({ "passwordChanged": false })),
                Some(&json!({ "passwordChanged": true })),
            );
        }

        forget_user_cache(&state.auth, &state.redis, &state.db, &uid).await;
        end_sessions(&state, &uid, "").await;
        drop_pins(&state, &uid).await;
        state.redis.publish_changed(&target_company_id, "devices", "", false);

        let ip = client_ip(&headers);
        state
            .redis
            .del_many(&[
                fail_key(&ip, &u_email),
                fail_key(&ip, &gstr(&user_doc, "uname")),
                fail_key(&ip, &gstr(&company_doc, "uname")),
                account_fail_key(&uid),
            ])
            .await;

        ok_val(
            StatusCode::OK,
            &format!("Password changed for {co_name}. Sign in with your new password."),
            Value::Null,
        )
    };

    risk_outcome(&state, &risk_ctx, resp.status().as_u16(), "").await;
    resp
}

/// `POST /api/auth/logout`
pub async fn logout(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let master = on_master(&state, &headers);
    let (actor, sess, sess_key) =
        match authenticate_actor_logout(&headers, &state.db, &state.redis, &state.auth, master).await {
            Ok(v) => v,
            Err(r) => return r,
        };
    if sess.master != master {
        return fail_resp(401, "Please sign in");
    }
    if let Err(r) = enforce_csrf(&axum::http::Method::POST, &headers, &actor) {
        return r;
    }
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await {
        return r;
    }
    if let Some(mut conn) = redis_conn(&state).await {
        let rk = root_unlock_key(&state.cfg, &sess_key);
        let res: Result<(), _> = redis::cmd("DEL").arg(&sess_key).arg(&rk).query_async(&mut conn).await;
        if res.is_err() {
            return fail_resp(503, "Could not end session; please retry");
        }
        state.auth.hot_sessions.remove(&sess_key);
        state.redis.srem_str(&user_sessions_key(&actor.user_id), &sess_key).await;
    }
    spawn_audit(
        &state.db,
        &actor,
        "signed out",
        "users",
        &actor.user_id,
        &format!("{} signed out", actor.name),
        "POST",
        "/api/auth/logout",
        Some(&json!({ "signedIn": true })),
        Some(&json!({ "signedIn": false })),
    );
    let mut resp = ok_val(StatusCode::OK, "Signed out", Value::Null);
    resp.headers_mut()
        .append(SET_COOKIE, session_cookie_header("", secure_cookies(&state.cfg), -1));
    resp
}

/// `POST /api/auth/mpin/challenge`
pub async fn pin_challenge(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = enforce_public_rate_limit(&headers, "mpin-challenge", 60, 60, &state.redis).await {
        return r;
    }
    let (device_id, new_dev_tok) = ensure_device(&headers);
    let nonce = new_token();
    if state
        .redis
        .set_str_ex(&format!("annexprime:mpin-nonce:{nonce}"), &device_id, PIN_NONCE_TTL_SECS)
        .await
        .is_err()
    {
        return fail_resp(503, "Could not start the M-Pin check; try again");
    }
    let mut resp = ok_val(
        StatusCode::OK,
        "Sign this with the device key",
        json!({ "nonce": nonce }),
    );
    attach_device_cookie(&mut resp, &state.cfg, new_dev_tok.as_deref());
    resp
}

/// `GET /api/auth/mpin`
pub async fn pin_status(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = enforce_public_rate_limit(&headers, "auth", 15, 60, &state.redis).await {
        return r;
    }
    let device = device_of(&headers);
    if device.is_empty() {
        return ok_val(
            StatusCode::OK,
            "No M-Pin on this device",
            json!({ "set": false, "expired": false }),
        );
    }
    let (pins, aged) = device_pin_list(&state, &device).await;
    if pins.is_empty() {
        return ok_val(
            StatusCode::OK,
            "No M-Pin on this device",
            json!({ "set": false, "expired": aged }),
        );
    }
    let uid = gstr(&pins[0], "uid");
    let Ok(Some((user_doc, _))) = state.db.get_doc(&state.db.main_ks, "users", &uid).await else {
        return ok_val(
            StatusCode::OK,
            "No M-Pin on this device",
            json!({ "set": false, "expired": aged }),
        );
    };
    if !gbool(&user_doc, "active") {
        return ok_val(
            StatusCode::OK,
            "No M-Pin on this device",
            json!({ "set": false, "expired": aged }),
        );
    }
    let companies = firm_companies(&state, &user_doc).await;
    let main_tid = gstr(&user_doc, "tid");
    let last_tid = gstr(&user_doc, "last_tid");
    let max_age_ms = 60 * 24 * 3600 * 1000i64;
    let idle_ms = 90 * 24 * 3600 * 1000i64;
    let mut list = Vec::new();
    for f in companies {
        if gbool(&f, "priv") {
            continue;
        }
        let cid = gstr(&f, "_id");
        if let Some(p) = pins.iter().find(|p| gstr(p, "uid") == uid && gstr(p, "tid") == cid) {
            let at_ms = gdt_ms(p, "c_at");
            let used_ms = gdt_ms(p, "used").max(at_ms);
            let exp_ms = (at_ms + max_age_ms).min(used_ms + idle_ms);
            let expires_at = DateTime::<Utc>::from_timestamp_millis(exp_ms)
                .map(|dt| dt.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
                .unwrap_or_default();
            list.push(json!({
                "id": cid,
                "name": gstr(&f, "name"),
                "main": cid == main_tid,
                "expiresAt": expires_at,
            }));
        }
    }
    if let Some(pos) = list.iter().position(|x| x.get("id").and_then(Value::as_str) == Some(last_tid.as_str())) {
        if pos > 0 {
            let item = list.remove(pos);
            list.insert(0, item);
        }
    }
    if list.is_empty() {
        return ok_val(
            StatusCode::OK,
            "No M-Pin on this device",
            json!({ "set": false, "expired": aged }),
        );
    }
    ok_val(
        StatusCode::OK,
        "This device has M-Pins",
        json!({
            "set": true,
            "name": gstr(&user_doc, "name"),
            "companies": list,
            "expired": aged,
        }),
    )
}

/// `POST /api/auth/mpin`
pub async fn pin_login(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if let Err(r) = enforce_public_rate_limit(&headers, "auth", 15, 60, &state.redis).await {
        return r;
    }
    let parsed = serde_json::from_slice::<Value>(&body).ok();
    let risk_ctx = match risk_check_pre(&state, &headers, "M-Pin sign-in", "/api/auth/mpin", "").await {
        Ok(c) => c,
        Err(r) => return r,
    };

    let mut fallback_email = String::new();
    let resp = 'resp: {
        let Some(v) = parsed.as_ref() else {
            break 'resp fail_resp(400, "Pick a company and enter its 6-digit M-Pin");
        };
        let company_id = v.get("company").and_then(Value::as_str).unwrap_or("");
        let keep = v.get("keep").and_then(Value::as_bool).unwrap_or(false);
        let pin = v.get("mpin").and_then(Value::as_str).unwrap_or("");
        let nonce = v.get("nonce").and_then(Value::as_str).unwrap_or("");
        let sig = v.get("sig").and_then(Value::as_str).unwrap_or("");

        if company_id.is_empty() || company_id.len() > 64 {
            break 'resp fail_resp(400, "Pick a company and enter its 6-digit M-Pin");
        }
        if on_master(&state, &headers) {
            break 'resp fail_resp(404, "Not found");
        }
        let device = device_of(&headers);
        let p = match pin_check_signin(&state, &headers, &device, company_id, pin, nonce, sig).await {
            Ok(doc) => doc,
            Err(r) => break 'resp r,
        };
        let uid = gstr(&p, "uid");
        let Ok(Some((mut user_doc, _))) = state.db.get_doc(&state.db.main_ks, "users", &uid).await else {
            let (all, _) = device_pin_list(&state, &device).await;
            for dp in all {
                let _ = state.db.delete_doc(&state.db.main_ks, "mpins", &gstr(&dp, "_id")).await;
            }
            break 'resp fail_resp(410, "The account of this M-Pin is no longer active. Sign in with your password.");
        };
        if !gbool(&user_doc, "active") {
            break 'resp fail_resp(410, "The account of this M-Pin is no longer active. Sign in with your password.");
        }
        fallback_email = gstr(&user_doc, "email");
        if !firm_ids(&user_doc).iter().any(|f| f == company_id) {
            let _ = state.db.delete_doc(&state.db.main_ks, "mpins", &gstr(&p, "_id")).await;
            break 'resp fail_resp(404, "This company is no longer on the account. Pick another one, or sign in with your password.");
        }
        let Ok(Some((mut company_doc, _))) = state.db.get_doc(&state.db.main_ks, "companies", company_id).await else {
            break 'resp fail_resp(404, "Company not found");
        };
        if gbool(&company_doc, "priv") {
            let _ = state.db.delete_doc(&state.db.main_ks, "mpins", &gstr(&p, "_id")).await;
            break 'resp fail_resp(423, &format!("{} is private: sign in with its own password", gstr(&company_doc, "name")));
        }
        if keep && (user_doc.get_datetime("del_at").is_ok() || company_doc.get_datetime("del_at").is_ok()) {
            break 'resp fail_resp(423, "Sign in with your password to keep your account.");
        }
        if let Err(r) = lock_in(&state, &headers, &mut user_doc, &mut company_doc, keep).await {
            break 'resp r;
        }
        if let Some(old) = cookie_value(&headers, "annexprime_session") {
            if old.len() == 64 {
                let sk = session_key(&old);
                state.redis.del(&sk).await;
                state.auth.hot_sessions.remove(&sk);
                state.redis.srem_str(&user_sessions_key(&uid), &sk).await;
            }
        }
        let home = gstr(&company_doc, "_id") == gstr(&user_doc, "tid");
        create_session(&state, &headers, &user_doc, &company_doc, home, None, None, &device).await
    };

    risk_outcome(&state, &risk_ctx, resp.status().as_u16(), &fallback_email).await;
    resp
}

/// `DELETE /api/auth/mpin`
pub async fn forget_pin(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = enforce_public_rate_limit(&headers, "auth", 15, 60, &state.redis).await {
        return r;
    }
    let device = device_of(&headers);
    if device.is_empty() {
        return ok_val(StatusCode::OK, "No M-Pin on this device", Value::Null);
    }
    let rows = state
        .db
        .query_idx_docs(&state.db.main_ks, "mpins", "dev_1", encode_str_key(&device), None, None, false, false, None)
        .await
        .unwrap_or_default();
    if rows.is_empty() {
        return ok_val(StatusCode::OK, "No M-Pin on this device", Value::Null);
    }
    let first_uid = gstr(&rows[0].0, "uid");
    let first_agent = gstr(&rows[0].0, "agent");
    let count = rows.len();
    for (p, _) in rows {
        let _ = state.db.delete_doc(&state.db.main_ks, "mpins", &gstr(&p, "_id")).await;
    }
    if let Ok(Some((u, _))) = state.db.get_doc(&state.db.main_ks, "users", &first_uid).await {
        let tid = gstr(&u, "tid");
        let actor = dummy_actor(&headers, &u, &tid);
        spawn_audit(
            &state.db,
            &actor,
            "removed M-Pin",
            "users",
            &first_uid,
            &format!("{} removed {count} M-Pin(s) on {} from its sign-in page", gstr(&u, "name"), device_name(&first_agent)),
            "DELETE",
            "/api/auth/mpin",
            Some(&json!({ "mpin": true })),
            Some(&json!({ "mpin": false })),
        );
        state.redis.publish_changed(&tid, "devices", "", false);
    }
    ok_val(
        StatusCode::OK,
        "This device is forgotten: it signs in with the password now",
        Value::Null,
    )
}

/// `POST /api/auth/login-approval`
pub async fn login_approval(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if let Err(r) = enforce_public_rate_limit(&headers, "login-approval", 60, 60, &state.redis).await {
        return r;
    }
    let Ok(v) = serde_json::from_slice::<Value>(&body) else {
        return fail_resp(400, "Invalid login approval request");
    };
    let req_id = v.get("requestId").and_then(Value::as_str).unwrap_or("").trim();
    let secret = v.get("secret").and_then(Value::as_str).unwrap_or("").trim();
    if req_id.is_empty() || secret.is_empty() {
        return fail_resp(400, "Invalid login approval request");
    }
    let rk = format!("priv:req:{req_id}");
    let Some(raw) = state.redis.get_bytes(&rk).await.ok().flatten() else {
        return fail_resp(410, "This login request expired. Try signing in again.");
    };
    let Ok(req) = serde_json::from_slice::<PrivLoginRequest>(&raw) else {
        return fail_resp(410, "This login request expired. Try signing in again.");
    };
    let (device_id, new_dev_tok) = ensure_device(&headers);
    if !const_eq(req.secret.as_bytes(), secret.as_bytes()) || req.device_id != device_id {
        return fail_resp(403, "This device does not match the login request");
    }
    match req.status.as_str() {
        "pending" => (
            StatusCode::ACCEPTED,
            Json(json!({
                "approvalRequired": true,
                "status": "pending",
                "message": "Waiting for approval from an open tab"
            })),
        )
            .into_response(),
        "blocked" => {
            state.redis.del(&rk).await;
            fail_resp(403, &format!("{} blocked this device from signing in", req.company_name))
        }
        "accepted" => {
            state.redis.del(&rk).await;
            let Ok(Some((user_doc, _))) = state.db.get_doc(&state.db.main_ks, "users", &req.user_id).await else {
                return fail_resp(401, "Account is not active");
            };
            if !gbool(&user_doc, "active") {
                return fail_resp(401, "Account is not active");
            }
            let Ok(Some((company_doc, _))) = state.db.get_doc(&state.db.main_ks, "companies", &req.company_id).await else {
                return fail_resp(401, "Company not found");
            };
            let (mode, allowed) = device_mode(&company_doc);
            if gbool(&company_doc, "priv") && mode == "selected" && !allowed.iter().any(|d| d == &req.device_id) {
                return fail_resp(403, &format!("{} no longer permits this device", gstr(&company_doc, "name")));
            }
            let mut resp = finish_login(
                &state,
                &headers,
                user_doc,
                company_doc,
                req.home,
                req.keep,
                &device_id,
                new_dev_tok.as_deref(),
            )
            .await;
            attach_device_cookie(&mut resp, &state.cfg, new_dev_tok.as_deref());
            resp
        }
        _ => fail_resp(410, "Login request is no longer active"),
    }
}
