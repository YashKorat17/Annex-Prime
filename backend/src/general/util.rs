//! Small helpers every module uses: tokens and hashes, device cookies and names, text tidying, India's day.

use bson::Document;
use chrono::{DateTime, FixedOffset, NaiveDate, TimeZone, Utc};
use sha2::{Digest, Sha256};

use super::web::Ctx;
use super::A;
use crate::m::Time;
use crate::mdl::User;

/// random_token is 32 random bytes as 64 hex characters: sessions, CSRF tokens, links.
pub fn random_token() -> String {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).expect("the system has random numbers");
    hex::encode(b)
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

pub fn sha256_hex(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}

/// hash12 is the first 6 bytes of a SHA-256, as 12 hex characters.
pub fn hash12(s: &str) -> String {
    hex::encode(&Sha256::digest(s.as_bytes())[..6])
}

pub fn session_key(token: &str) -> String {
    format!("annexprime:session:{}", sha256_hex(token))
}

pub fn user_sessions_key(user_id: &str) -> String {
    format!("annexprime:user-sessions:{user_id}")
}

pub const DEVICE_COOKIE: &str = "annexprime_device";

/// device_of reads this browser's device ID (the hash of its device cookie) without giving it one: blank for none.
pub fn device_of(c: &Ctx) -> String {
    match c.cookie(DEVICE_COOKIE) {
        Some(t) if t.len() == 64 => sha256_hex(t),
        _ => String::new(),
    }
}

/// device_id is device_of, giving a browser without a device cookie one now (kept 400 days).
pub fn device_id(a: &A, c: &mut Ctx) -> String {
    if !c.device_id.is_empty() {
        return c.device_id.clone();
    }
    let token = match c.cookie(DEVICE_COOKIE) {
        Some(t) if t.len() == 64 => t.to_string(),
        _ => {
            let t = random_token();
            c.set_cookie(DEVICE_COOKIE, &t, 400 * 24 * 60 * 60, a.cfg.secure_cookies);
            t
        }
    };
    c.device_id = sha256_hex(&token);
    c.device_id.clone()
}

/// device_name reads a user agent as "Chrome on Windows": enough to tell your own devices apart. AnnexOne Desktop's
/// window is Edge's WebView2, so its own name is read before any browser's.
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
    .find(|(k, _)| agent.contains(k))
    .map(|(_, v)| *v)
    .unwrap_or("Browser");
    // Android names Linux, and iPhones and iPads name Mac OS X, so they come first.
    let system = [("Android", "Android"), ("iPhone", "iPhone"), ("iPad", "iPad"), ("Windows", "Windows"), ("CrOS", "ChromeOS"), ("Mac OS X", "Mac"), ("Linux", "Linux")]
        .iter()
        .find(|(k, _)| agent.contains(k))
        .map(|(_, v)| *v)
        .unwrap_or("an unknown system");
    format!("{browser} on {system}")
}

/// cmp_or is the first value that is not blank.
pub fn cmp_or<'a>(values: &[&'a str]) -> &'a str {
    values.iter().find(|v| !v.is_empty()).copied().unwrap_or("")
}

/// short_text is s on one line, at most n characters.
pub fn short_text(s: &str, n: usize) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(n).collect()
}

/// past is whether v lies beyond max on either side of zero. (abs() of the smallest number there is stays negative, so
/// a check with it lets that one through.)
pub fn past(v: i64, max: i64) -> bool {
    !(-max..=max).contains(&v)
}

/// net_of is what an address counts as in limits and blocks: an IPv4 address itself, an IPv6 one its /64 network. A
/// home or a phone is given a whole /64, so one client could otherwise come from a new address for every try.
pub fn net_of(ip: &str) -> String {
    match ip.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V6(v6)) => match v6.to_ipv4_mapped() {
            Some(v4) => v4.to_string(),
            None => {
                let s = v6.segments();
                format!("{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3])
            }
        },
        _ => ip.to_string(),
    }
}

/// title_words is how every name is stored: single spaces, each word starting with a capital letter while keeping
/// any capitals typed ("silver payal" → "Silver Payal", "RK gold" → "RK Gold").
pub fn title_words(s: &str) -> String {
    s.split_whitespace()
        .map(|w| {
            let mut ch = w.chars();
            match ch.next() {
                Some(f) => f.to_uppercase().chain(ch).collect::<String>(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// group_path tidies a group's place among groups: "shop/front counter" → "Shop / Front Counter".
pub fn group_path(s: &str) -> String {
    s.split('/').map(title_words).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" / ")
}

/// firm_ids are every company an account works in: its own first, then its firms.
pub fn firm_ids(u: &User) -> Vec<String> {
    let mut out = vec![u.tenant_id.clone()];
    out.extend(u.firms.iter().cloned());
    out
}

/// account_password checks a password against the account's hash.
pub fn account_password(u: &User, password: &str) -> bool {
    !password.is_empty() && password.len() <= 72 && bcrypt::verify(password, &u.password_hash).unwrap_or(false)
}

/// DUMMY_HASH is a hash of no password: checking it takes as long as a real one, so a wrong name answers no faster.
pub const DUMMY_HASH: &str = "$2a$12$R9h/cIPz0gi.URNNX3kh2OPST9/PgBkqquzi.Ss7KIUgO2t0jWMUW";

pub fn spend_dummy(password: &str) {
    let _ = bcrypt::verify(password, DUMMY_HASH);
}

/// bcrypt_hash hashes a password at cost 12 on a blocking thread, as hashing takes a quarter second.
pub async fn bcrypt_hash(password: &str) -> Result<String, ()> {
    let p = password.to_string();
    tokio::task::spawn_blocking(move || bcrypt::hash(p, 12).map_err(|_| ())).await.map_err(|_| ())?
}

/// bcrypt_ok checks a password on a blocking thread.
pub async fn bcrypt_ok(password: &str, hash: &str) -> bool {
    if password.is_empty() || password.len() > 72 || hash.is_empty() {
        return false;
    }
    let (p, h) = (password.to_string(), hash.to_string());
    tokio::task::spawn_blocking(move || bcrypt::verify(p, &h).unwrap_or(false)).await.unwrap_or(false)
}

pub fn ist() -> FixedOffset {
    FixedOffset::east_opt(19800).expect("IST")
}

/// ist_day is a time's day in India, YYYY-MM-DD.
pub fn ist_day(t: DateTime<Utc>) -> String {
    t.with_timezone(&ist()).format("%Y-%m-%d").to_string()
}

pub fn today() -> String {
    ist_day(Utc::now())
}

/// ist_start reads YYYY-MM-DD as the start of that day in India.
pub fn ist_start(day: &str) -> Option<Time> {
    let d = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?;
    let t = ist().from_local_datetime(&d.and_hms_opt(0, 0, 0)?).single()?;
    Some(Time::from_chrono(t.with_timezone(&Utc)))
}

/// valid_day: a date written YYYY-MM-DD that exists.
pub fn valid_day(s: &str) -> bool {
    s.len() == 10 && chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok()
}

/// now_ms is now, to the millisecond, as every stored time is.
pub fn now() -> Time {
    Time::now()
}

/// bare_host is host without its port, lowercased.
pub fn bare_host(host: &str) -> String {
    let h = if host.starts_with('[') {
        host.split(']').next().unwrap_or("").trim_start_matches('[').to_string()
    } else {
        match host.rsplit_once(':') {
            Some((h, p)) if !h.contains(':') && p.chars().all(|c| c.is_ascii_digit()) => h.to_string(),
            _ => host.to_string(),
        }
    };
    h.trim_end_matches('.').to_lowercase()
}

/// spawn runs work that outlives its request, logging a panic instead of losing it quietly.
pub fn spawn<F>(name: &'static str, fut: F)
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    tokio::spawn(async move {
        if let Err(e) = tokio::spawn(fut).await {
            if e.is_panic() {
                tracing::error!("{name} stopped: {e}");
            }
        }
    });
}

/// digits_of keeps a text's digits.
pub fn digits_of(s: &str) -> String {
    s.chars().filter(char::is_ascii_digit).collect()
}

/// phone_key is a phone's search key: its last ten digits.
pub fn phone_key(s: &str) -> String {
    let d = digits_of(s);
    if d.len() > 10 {
        d[d.len() - 10..].to_string()
    } else {
        d
    }
}

/// phone_keys are the search keys of a record's phones: each one's last ten digits, numbers of fewer than seven left
/// out. Records store them (phk), so finding a business's phone among every company's customers takes an index.
pub fn phone_keys(phones: &[String]) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for p in phones {
        let k = phone_key(p);
        if k.len() >= 7 && !keys.contains(&k) {
            keys.push(k);
        }
    }
    keys
}

/// bson_i64 reads a stored whole number however it was stored (int32, int64 or a double); 0 when missing.
pub fn bson_i64(v: Option<&bson::Bson>) -> i64 {
    match v {
        Some(bson::Bson::Int64(n)) => *n,
        Some(bson::Bson::Int32(n)) => *n as i64,
        Some(bson::Bson::Double(f)) => *f as i64,
        _ => 0,
    }
}

/// bound cuts text to at most limit bytes, on a character boundary.
pub fn bound(s: &str, limit: usize) -> String {
    if s.len() <= limit {
        return s.to_string();
    }
    let mut end = limit;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

/// dt_rfc reads a time as the app does, 2026-12-30T09:15:00.000Z; blank when there is none.
pub fn dt_rfc(d: &Document, k: &str) -> String {
    d.get_datetime(k)
        .ok()
        .and_then(|dt| DateTime::<Utc>::from_timestamp_millis(dt.timestamp_millis()))
        .map(|dt| dt.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
        .unwrap_or_default()
}

/// date_label writes a YYYY-MM-DD date as people read it, "4 Dec 2026"; anything else stays as it is.
pub fn date_label(d: &str) -> String {
    NaiveDate::parse_from_str(d, "%Y-%m-%d").map(|t| t.format("%-d %b %Y").to_string()).unwrap_or_else(|_| d.to_string())
}
