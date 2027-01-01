//! Signing in and out, registering a business and resetting a password: the sign-in page's API. A sign-in is a
//! session kept in Redis for SESSION_TTL under the hash of a random token, which the browser holds in an HttpOnly
//! cookie; the session names the person and the company they work in. A private company may ask its owner's open
//! tabs to approve a new device first (private_gate), and the master console takes an emailed code as a second step.

use std::sync::LazyLock;
use std::time::Duration;

use axum::response::Response;
use bson::doc;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::audit;
use super::block::{self, STRIKE_ROOT, STRIKE_ROOT_PASS};
use super::guard::{root_unlock_for, ROOT_UNLOCK_IDLE};
use super::industry::{start_industry, state_of, valid_gstin, valid_pan, valid_phone, valid_pincode, BUSINESS_TYPES, INDIAN_STATES};
use super::mail::{self, CodeError};
use super::pins;
use super::plans;
use super::store::{self, read_company};
use super::util::{
    account_password, bcrypt_hash, bcrypt_ok, cmp_or, device_id, device_name, device_of, firm_ids, new_id, random_token, session_key, spend_dummy,
    title_words, user_sessions_key,
};
use super::web::{biz, db_error, done, err, fail, reply, reply_resp, Ctx, Res, E};
use super::A;
use crate::db::{DbError, FindOpts};
use crate::kv::Op;
use crate::m::Time;
use crate::mdl::{Company, GstSetup, PrivDevice, Session, User};

/// SESSION_TTL is how long a sign-in lasts.
pub const SESSION_TTL: Duration = Duration::from_secs(8 * 3600);
/// IDLE_LIMIT: a session nobody works in ends sooner. The app signs out after 15 minutes without a touch, a key or a
/// scan (frontend idle.ts); the two minutes more cover its last word on the way, and the server ends the session
/// itself when the tab was closed or the computer slept. Use never moves the end that SESSION_TTL sets, so a stolen
/// cookie cannot be kept alive for good.
pub const IDLE_LIMIT: Duration = Duration::from_secs(17 * 60);
pub const IDLE_OUT: &str = "You were signed out after 15 minutes without use. Please sign in.";
/// Wrong passwords for one login from one address before it rests for FAIL_WINDOW; MAX_ACCOUNT_FAILS from every
/// address together, so guessing from many addresses at once stops too (the emailed reset and M-Pins still work).
pub const MAX_FAILS: i64 = 10;
pub const MAX_ACCOUNT_FAILS: i64 = 50;
pub const FAIL_WINDOW: Duration = Duration::from_secs(15 * 60);
pub const SESSION_COOKIE: &str = "annexprime_session";

static SLUG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[a-z0-9]+(?:-[a-z0-9]+)*$").expect("slug pattern"));
/// A username has no @, so it can never read as someone's email at sign-in.
static USERNAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[a-z0-9][a-z0-9._-]{2,29}$").expect("username pattern"));

pub const USERNAME_RULE: &str = "A username is 3–30 letters, numbers, dots, hyphens or underscores, starting with a letter or number, and not a phone number or a GSTIN";

pub fn username_ok(s: &str) -> bool {
    USERNAME.is_match(s)
}

/// phone_like: a username of digits alone, or one that reads as a GSTIN (27abcde1234f1z5). A customer may be looked for by
/// their mobile number or GSTIN, so nobody may take somebody's as a username and receive what is sent to it. People who
/// have one from before v1.92 keep it.
pub fn phone_like(s: &str) -> bool {
    let b = s.as_bytes();
    let gstin = b.len() == 15 && b[..2].iter().all(u8::is_ascii_digit) && b[2..7].iter().all(u8::is_ascii_alphabetic) && b[7..11].iter().all(u8::is_ascii_digit) && b[11].is_ascii_alphabetic();
    gstin || (s.len() >= 7 && b.iter().all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'_')))
}

pub fn slug_ok(s: &str) -> bool {
    (3..=50).contains(&s.len()) && SLUG.is_match(s)
}

pub fn valid_password(p: &str) -> bool {
    (8..=72).contains(&p.len())
}

/// The domains Yahoo and Microsoft give addresses at, by country. Each is named: anybody can register a domain that only
/// begins with a provider's name (live.example), and make as many addresses at it as they like.
const YAHOO: &str = "com in co.in co.uk fr de it es ca ie gr ro pl se no dk fi nl be pt hu at ch com.ar com.au com.br com.co com.hk com.mx com.my com.ph com.sg com.tr com.tw com.vn co.id co.il co.jp co.kr co.nz co.th co.za ne.jp";
const OUTLOOK: &str = "com in co fr de it es at be cl cz dk hu ie jp kr lv my ph pt sa sg sk com.ar com.au com.br com.gr com.tr com.vn co.id co.il co.th";
const HOTMAIL: &str = "com fr de it es be ca ch cl cz dk fi gr hu lt lv my nl no ph rs se sg sk co.id co.il co.in co.jp co.kr co.nz co.th co.uk co.za com.ar com.au com.br com.hk com.tr com.tw com.vn";
const LIVE: &str = "com in fr de it at be ca cl cn dk fi hk ie jp nl no ru se co.kr co.uk co.za com.ar com.au com.mx com.my com.ph com.pk com.pt com.sg";

/// allowed_email_domain: sign-ups and business emails come from the mail providers people really use, so a made-up
/// or throwaway address cannot hold an account.
pub fn allowed_email_domain(domain: &str) -> bool {
    let d = domain.trim().to_lowercase();
    if d.is_empty() {
        return false;
    }
    // Annex ecosystem
    if d == "anxme.in" || d.ends_with(".anxme.in") {
        return true;
    }
    // Google / Gmail
    if matches!(d.as_str(), "gmail.com" | "googlemail.com" | "google.com") {
        return true;
    }
    if d.ends_with(".yahoo.com") {
        return true;
    }
    let by_country = [("yahoo", YAHOO), ("outlook", OUTLOOK), ("hotmail", HOTMAIL), ("live", LIVE)];
    if let Some((name, ending)) = d.split_once('.')
        && by_country.iter().any(|(n, ends)| *n == name && ends.split(' ').any(|e| e == ending))
    {
        return true;
    }
    // Common trusted providers
    matches!(d.as_str(), "ymail.com" | "rocketmail.com" | "msn.com" | "microsoft.com" | "icloud.com" | "me.com" | "mac.com" | "zoho.com" | "zoho.in" | "proton.me" | "protonmail.com")
}

/// atext is a character an address's dot-atom may hold (RFC 5322 3.2.3, and UTF-8).
fn atext(c: char) -> bool {
    (('!'..='~').contains(&c) && !"()<>[]:;@\\,\".".contains(c)) || !c.is_ascii()
}

/// dot_atom: one or more atext runs joined by single dots.
fn dot_atom(s: &str) -> bool {
    !s.is_empty() && s.split('.').all(|p| !p.is_empty() && p.chars().all(atext))
}

/// valid_email is an address alone (no name, no brackets), of an
/// allowed provider, up to 254 characters.
pub fn valid_email(email: &str) -> bool {
    // Letters of other scripts are in no address of the providers taken, and a mail server may refuse to carry them.
    if email.len() > 254 || !email.is_ascii() {
        return false;
    }
    let Some((local, domain)) = email.split_once('@') else { return false };
    if domain.contains('@') || !dot_atom(local) || !dot_atom(domain) {
        return false;
    }
    allowed_email_domain(domain)
}

/// taken says which of a new company's details another account holds, so people hear it before a code is emailed or
/// spent; the unique indexes stay the final word. Email stays out of it: telling who has an account takes the code
/// sent to that address.
pub async fn taken(a: &A, username: &str, slug: &str, gstin: &str) -> Result<String, DbError> {
    if !username.is_empty() {
        for col in ["users", "companies"] {
            if a.db.collection(col).count_limit(doc! {"uname": username}, 1).await? > 0 {
                return Ok(super::web::taken_words("uname").to_string());
            }
        }
    }
    // A GSTIN is another's only once AnnexOne verified it as theirs: one that is merely typed in keeps nobody out.
    for (field, value, held) in [("slug", slug, doc! {"slug": slug}), ("gstin", gstin, doc! {"gstin": gstin, "gstin_ok": true})] {
        if value.is_empty() {
            continue;
        }
        if a.db.collection("companies").count_limit(held, 1).await? > 0 {
            return Ok(super::web::taken_words(field).to_string());
        }
    }
    Ok(String::new())
}

/// clean_company tidies a business's details as typed, and says what is wrong with them.
pub fn clean_company(mut c: Company) -> (Company, &'static str) {
    c.name = title_words(&c.name);
    c.city = title_words(&c.city);
    c.state = state_of(&title_words(&c.state)).0;
    c.email = c.email.trim().to_lowercase();
    c.phone = c.phone.trim().to_string();
    c.address = c.address.trim().to_string();
    c.pincode = c.pincode.trim().to_string();
    c.gstin = c.gstin.trim().to_uppercase();
    c.pan = c.pan.trim().to_uppercase();
    let why = if !(2..=100).contains(&c.name.len()) {
        "Business name must be 2–100 characters"
    } else if !BUSINESS_TYPES.contains(&c.business_type.as_str()) {
        "Choose a business type"
    } else if !valid_email(&c.email) {
        "Enter a valid business email"
    } else if !valid_phone(&c.phone) {
        "Enter a valid business phone number"
    } else if !(5..=500).contains(&c.address.len()) {
        "Enter the business address (5–500 characters)"
    } else if !(2..=80).contains(&c.city.len()) || !(2..=80).contains(&c.state.len()) {
        "Enter the city and state"
    } else if !INDIAN_STATES.contains(&c.state.as_str()) {
        "Choose the state from the list of states"
    } else if !valid_pincode(&c.pincode) {
        "Enter a 6-digit PIN code"
    } else if !valid_gstin(&c.gstin) {
        "Enter a valid 15-character GSTIN, or leave it blank"
    } else if !valid_pan(&c.pan) {
        "Enter a valid 10-character PAN, or leave it blank"
    } else {
        ""
    };
    (c, why)
}

/// born_migrated marks a new company as already past the start-up moves of range groups, which only older companies
/// need.
pub fn born_migrated(c: &mut Company) {
    c.range_moved = true;
    c.range_mins = true;
    c.product_groups_moved = true;
    c.range_nested = true;
}

/// fail_key counts wrong passwords for one login from one address.
pub fn fail_key(ip: &str, login: &str) -> String {
    format!("annexprime:login-fails:{}", super::util::sha256_hex(&format!("{}\0{login}", super::util::net_of(ip))))
}

/// account_fail_key counts wrong passwords for one account from every address.
pub fn account_fail_key(user_id: &str) -> String {
    format!("annexprime:login-fails-account:{user_id}")
}

const WRONG_CODE: &str = "The code is incorrect or has expired; ask for a new one";

/// known_key marks a device that signed in to an account before: a stranger's wrong passwords never lock that device
/// out of the account.
fn known_key(user_id: &str, device: &str) -> String {
    format!("annexprime:login-known:{user_id}:{device}")
}

/// remember_device marks this device as one that signed in to the account (half a year from its last sign-in).
pub async fn remember_device(a: &A, user_id: &str, device: &str) {
    if !device.is_empty() {
        let _ = a.kv.one(Op::Set(known_key(user_id, device), b"1".to_vec(), Some(Duration::from_secs(180 * 86400)))).await;
    }
}

/// account_try_key is the count an account's password tries go on: the account's own, shared by every address, or for a
/// device that signed in to it before, that device's own. So nobody can keep an owner out by trying wrong passwords.
pub async fn account_try_key(a: &A, user_id: &str, device: &str) -> String {
    let known = !device.is_empty() && a.kv.one(Op::Exists(known_key(user_id, device))).await.is_ok_and(|v| v.int() > 0);
    if known { format!("{}:{device}", account_fail_key(user_id)) } else { account_fail_key(user_id) }
}

/// spend_try counts one password try on a key before the password is checked, so tries sent together cannot all pass
/// on the count from before them. False: too many lately, and the key rests for FAIL_WINDOW from the first of them.
/// give_try takes a right password's try back.
pub async fn spend_try(a: &A, key: &str, max: i64) -> bool {
    match a.kv.one(Op::IncrWindow(key.to_string(), 1, FAIL_WINDOW)).await {
        Ok(v) => v.int() <= max,
        Err(e) => {
            tracing::warn!("counting a password try failed: {e}");
            true
        }
    }
}

pub async fn give_try(a: &A, key: &str) {
    let _ = a.kv.one(Op::IncrWindow(key.to_string(), -1, FAIL_WINDOW)).await;
}

/// find_login_target resolves an email or username (the account's, or a company's) into the active person, their
/// company, and the company the login named when it was a company's username.
pub async fn find_login_target(a: &A, login: &str) -> Result<(User, Company, String), DbError> {
    let login = login.trim().to_lowercase();
    let users = a.db.collection("users");
    if let Some(u) = users.find_one_as::<User>(doc! {"$or": [{"email": &login}, {"uname": &login}], "active": true}, FindOpts::new()).await? {
        let company = read_company(a, &u.tenant_id).await?;
        let target = if u.username == login && !login.contains('@') { u.tenant_id.clone() } else { String::new() };
        return Ok((u, company, target));
    }
    if !login.contains('@') && !login.is_empty() {
        let company: Company = a.db.collection("companies").find_one_as(doc! {"uname": &login}, FindOpts::new()).await?.ok_or(DbError::NoDocuments)?;
        let filter = if company.owner.is_empty() {
            doc! {"$or": [{"tid": &company.id}, {"firms": &company.id}], "role": "owner", "active": true}
        } else {
            doc! {"$or": [{"_id": &company.owner}, {"tid": &company.id}, {"firms": &company.id}], "role": "owner", "active": true}
        };
        let u: User = users.find_one_as(filter, FindOpts::new()).await?.ok_or(DbError::NoDocuments)?;
        let target = company.id.clone();
        return Ok((u, company, target));
    }
    Err(DbError::NoDocuments)
}

/// firm_by_password finds the firm of the owner's account whose own password this is.
pub async fn firm_by_password(a: &A, u: &User, password: &str) -> Option<Company> {
    if u.role != "owner" || u.firms.is_empty() || password.is_empty() || password.len() > 72 {
        return None;
    }
    let rows: Vec<Company> = a
        .db
        .collection("companies")
        .find_as(doc! {"_id": {"$in": &u.firms}, "fpw_h": {"$exists": true}}, FindOpts::new().projection(doc! {"fpw_h": 1}))
        .await
        .ok()?;
    for f in rows {
        if !f.firm_password.is_empty() && bcrypt_ok(password, &f.firm_password).await {
            if let Ok(c) = read_company(a, &f.id).await {
                return Some(c);
            }
        }
    }
    None
}

/// password_taken says a new company password is one the account already has on another company: the registered
/// company's (when checking an added firm), or any other firm's.
pub async fn password_taken(a: &A, u: &User, firm: &str, password: &str) -> bool {
    if firm != u.tenant_id {
        let full = super::guard::with_hash(a, u.clone()).await;
        if bcrypt_ok(password, &full.password_hash).await {
            return true;
        }
    }
    let Ok(rows) = a
        .db
        .collection("companies")
        .find_as::<Company>(doc! {"_id": {"$in": &u.firms, "$ne": firm}, "fpw_h": {"$exists": true}}, FindOpts::new().projection(doc! {"fpw_h": 1}))
        .await
    else {
        return false;
    };
    for f in rows {
        if bcrypt_ok(password, &f.firm_password).await {
            return true;
        }
    }
    false
}

/// authenticate_login checks the password against the company the login named (a company's username), or across the
/// owner's companies with passwords of their own (a login by email). It answers the company it opens, whether that
/// is the registered one, and whether the password matched.
pub async fn authenticate_login(a: &A, u: &User, mut company: Company, target: &str, password: &str, allow_firms: bool) -> (Company, bool, bool) {
    if !target.is_empty() {
        if target == u.tenant_id {
            let ok = account_password_async(u, password).await;
            return (company, true, ok);
        }
        if !allow_firms {
            dummy(password).await;
            return (Company::default(), false, false);
        }
        if company.id != target {
            match read_company(a, target).await {
                Ok(c) => company = c,
                Err(_) => return (Company::default(), false, false),
            }
        }
        if company.firm_password.is_empty() {
            dummy(password).await;
            return (company, false, false);
        }
        let ok = bcrypt_ok(password, &company.firm_password).await;
        return (company, false, ok);
    }
    if account_password_async(u, password).await {
        return (company, true, true);
    }
    if allow_firms {
        if let Some(firm) = firm_by_password(a, u, password).await {
            return (firm, false, true);
        }
    }
    (company, false, false)
}

/// account_password_async checks the account's password on a blocking thread, as a check takes a quarter second.
async fn account_password_async(u: &User, password: &str) -> bool {
    if password.is_empty() || password.len() > 72 {
        return false;
    }
    let (u, p) = (u.clone(), password.to_string());
    tokio::task::spawn_blocking(move || account_password(&u, &p)).await.unwrap_or(false)
}

/// dummy spends as long as a real password check, so a wrong name answers no faster than a wrong password.
async fn dummy(password: &str) {
    let p = password.to_string();
    let _ = tokio::task::spawn_blocking(move || spend_dummy(&p)).await;
}

/// WRONG_TAKES is how long a wrong sign-in takes at least. An owner's password is checked against each of their companies
/// too, so without it the wait told how many an email has, and that it has an account at all.
const WRONG_TAKES: Duration = Duration::from_millis(1500);

/// login: POST /auth/login {login, password, keep, code}.
pub async fn login(a: A, mut c: Ctx) -> Res {
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct In {
        login: String,
        password: String,
        /// keep stops the deletion of an account in its lock-in.
        keep: bool,
        /// code is the master console's emailed sign-in code.
        code: String,
    }
    let x = match c.json::<In>() {
        Ok(x) if !(x.password.len() > 72 || x.password.is_empty() || x.login.trim().is_empty() || x.login.len() > 254) => x,
        _ => return err(400, "Enter your email or username, and your password"),
    };
    let started = tokio::time::Instant::now();
    let fails = fail_key(&c.ip, &x.login.trim().to_lowercase());
    if !spend_try(&a, &fails, MAX_FAILS).await {
        return err(429, "Too many wrong passwords. Try again in 15 minutes, or reset your password.");
    }
    let (u, company, target) = match find_login_target(&a, &x.login).await {
        Ok(v) => v,
        // A new server knows one person, the one .env names. There is no password to guess here, so a try is not a wrong one: the
        // code emailed to that address is the check, with limits of its own.
        Err(_) if c.master && x.login.trim().eq_ignore_ascii_case(&a.cfg.root_email) && first_root(&a).await => {
            let _ = a.kv.one(Op::Del(vec![fails])).await;
            return open_first(&a, &mut c, &x.password, &x.code).await;
        }
        Err(_) => {
            dummy(&x.password).await;
            tokio::time::sleep_until(started + WRONG_TAKES).await;
            return err(401, "Email, username or password is incorrect");
        }
    };
    c.locals.lock().login = u.email.clone();
    // The account's password opens the company it registered; a firm opens with its own password or its own username
    // and password, or with its M-Pin on a device. The master console takes the account's password alone.
    let tries = account_try_key(&a, &u.id, &device_of(&c)).await;
    if !spend_try(&a, &tries, MAX_ACCOUNT_FAILS).await {
        dummy(&x.password).await;
        return err(429, "Too many wrong passwords. Try again in 15 minutes, or reset your password.");
    }
    let (company, home, matched) = authenticate_login(&a, &u, company, &target, &x.password, !c.master).await;
    if !matched {
        tokio::time::sleep_until(started + WRONG_TAKES).await;
        return err(401, "Email, username or password is incorrect");
    }
    give_try(&a, &tries).await;
    // The master console signs in the root account alone; anyone else hears what a wrong password hears.
    if c.master && !u.root {
        block::strike(&a, c.who(), STRIKE_ROOT, "tried to sign in to the master console without being root".into());
        return err(401, "Email, username or password is incorrect");
    }
    // The master console's second step: the right password emails a 10-digit code (202, no session yet), and the
    // password with that code signs in.
    let _ = a.kv.one(Op::Del(vec![fails])).await;
    if c.master {
        master_code(&a, &mut c, &u, &x.code).await?;
    }
    private_gate(&a, &mut c, &u, &company, home, x.keep).await?;
    finish_login(&a, &mut c, u, company, home, x.keep).await
}

/// finish_login starts the session of a sign-in that checked out, after the lock-in of an account being deleted.
pub async fn finish_login(a: &A, c: &mut Ctx, mut u: User, mut company: Company, home: bool, keep: bool) -> Res {
    // The company left last, when this device keeps an M-Pin for it: the app asks for it next.
    if home && !c.master && u.role == "owner" && !u.last_firm.is_empty() && u.last_firm != u.tenant_id && firm_ids(&u).contains(&u.last_firm) {
        let device = device_of(c);
        if pins::device_pins(a, &u.id, &device).await.contains_key(&u.last_firm) {
            c.resume = u.last_firm.clone();
        }
    }
    lock_in(a, c, &mut u, &mut company, home, keep).await?;
    remember_device(a, &u.id, &device_of(c)).await;
    drop_old_session(a, c, &u.id).await;
    new_session(a, c, u, company, home).await
}

/// drop_old_session ends the session this browser held before signing in again.
pub async fn drop_old_session(a: &A, c: &Ctx, user_id: &str) {
    if let Some(old) = c.cookie(SESSION_COOKIE).filter(|t| t.len() == 64) {
        let sk = session_key(old);
        a.hot.sessions.forget(&sk);
        let _ = a.kv.run(vec![Op::Del(vec![sk.clone()]), Op::SRem(user_sessions_key(user_id), vec![sk])]).await;
    }
}

/// Firm is one of an account's companies as the account menu lists it.
#[derive(Serialize, Debug, Clone)]
pub struct Firm {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub username: String,
    pub gstin: String,
    pub city: String,
    /// main: the company the account registered, which also opens with the password.
    pub main: bool,
    /// pin: this device keeps an M-Pin for it, so the switch can ask for it.
    pub pin: bool,
    /// password: it has a password of its own, with which the account's email signs in straight to it.
    pub password: bool,
    /// private: it is off the company switch (listed only while working in it) and has no M-Pin.
    pub private: bool,
}

/// firm_companies reads the account's companies in order, the registered one first, with what the menu shows. A
/// team member's account has its one company.
pub async fn firm_companies(a: &A, u: &User) -> Result<Vec<Company>, DbError> {
    let ids = firm_ids(u);
    let rows: Vec<Company> = a
        .db
        .collection("companies")
        .find_as(doc! {"_id": {"$in": &ids}}, FindOpts::new().projection(doc! {"name": 1, "uname": 1, "gstin": 1, "city": 1, "priv": 1, "fpw_h": 1}))
        .await?;
    Ok(ids.iter().filter_map(|id| rows.iter().find(|c| &c.id == id).cloned()).collect())
}

/// firm_list is the account's firms for the menu: an owner's, in order, with which this device keeps an M-Pin for; a
/// team member works in one company and has none.
pub async fn firm_list(a: &A, u: &User, s: &Session) -> Vec<Firm> {
    if u.role != "owner" {
        return Vec::new();
    }
    let Ok(rows) = firm_companies(a, u).await else { return Vec::new() };
    let pins = pins::device_pins(a, &u.id, &s.device).await;
    rows.into_iter()
        // A private company is listed only while the session works in it.
        .filter(|f| !(f.private && f.id != s.tenant_id))
        .map(|f| Firm {
            pin: pins.contains_key(&f.id) && !f.private,
            main: f.id == u.tenant_id,
            password: !f.firm_password.is_empty(),
            private: f.private,
            id: f.id,
            name: f.name,
            username: f.username,
            gstin: f.gstin,
            city: f.city,
        })
        .collect()
}

/// new_session signs a person in to a company: a new session in Redis, its cookie, and the account as the app opens
/// with it.
pub async fn new_session(a: &A, c: &mut Ctx, u: User, company: Company, home: bool) -> Res {
    let token = random_token();
    let now = Time::now();
    let device = device_id(a, c);
    let mut agent = c.ua().to_string();
    if agent.len() > 300 {
        let mut cut = 300;
        while !agent.is_char_boundary(cut) {
            cut -= 1;
        }
        agent.truncate(cut);
    }
    let s = Session { user_id: u.id.clone(), tenant_id: company.id.clone(), csrf: random_token(), device, agent, ip: c.ip.clone(), at: now, seen: now, used: Some(now), home, master: c.master };
    let data = crate::db::mode::with_json(|| serde_json::to_vec(&s)).unwrap_or_default();
    let key = session_key(&token);
    let mut ops = vec![
        Op::Set(key.clone(), data, Some(SESSION_TTL)),
        Op::SAdd(user_sessions_key(&u.id), vec![key.clone()]),
        Op::Expire(user_sessions_key(&u.id), SESSION_TTL),
    ];
    // Signing in to master took the password and the emailed code just now: the root console opens without asking
    // the password again, until it locks.
    if s.master && u.root {
        ops.push(Op::Set(root_unlock_for(a, &key), (now.ms() / 1000).to_string().into_bytes(), Some(ROOT_UNLOCK_IDLE)));
    }
    if a.kv.run(ops).await.is_err() {
        return err(503, "Cannot start a session; try signing in again");
    }
    if !secrets_hold(a, &u.id, &u.password_hash, &company.id, &company.firm_password, company.private).await {
        let _ = a.kv.run(vec![Op::Del(vec![key.clone(), root_unlock_for(a, &key)]), Op::SRem(user_sessions_key(&u.id), vec![key])]).await;
        return err(409, CHANGED_NOW);
    }
    // A private company is open on one device at a time.
    if company.private {
        private_signed_in(a, &u, &company, &key, &s).await;
    }
    c.set_session(s.clone());
    c.set_user(u.clone());
    let after = json!({"userId": u.id, "email": u.email, "role": u.role, "companyId": company.id});
    if let Err(e) = audit::change(a, c, "signed in", "users", &u.id, &format!("{} signed in on {}", u.name, device_name(&s.agent)), None, Some(&after)).await {
        let _ = a.kv.one(Op::Del(vec![key])).await;
        return Err(db_error(&e));
    }
    // resume (set by login): the company worked in last, which the password does not open but this device keeps an
    // M-Pin for. The app asks for it at once, so signing in comes back to it; it stays the company to start in until then.
    let resume = c.resume.clone();
    if u.role == "owner" && u.last_firm != company.id && resume.is_empty() && !company.private {
        if let Err(e) = a.db.collection("users").update_one(doc! {"_id": &u.id}, doc! {"$set": {"last_tid": &company.id}}).await {
            tracing::warn!("sign-in: could not remember the company of {}: {e}", u.id);
        }
        a.forget_user(&[&u.id]).await;
    }
    c.set_cookie(SESSION_COOKIE, &token, SESSION_TTL.as_secs() as i64, a.cfg.secure_cookies);
    let mut message = format!("Welcome, {}", u.name);
    if company.id != u.tenant_id {
        message.push_str(&format!(" · working in {}", company.name));
    }
    let firms = firm_list(a, &u, &s).await;
    let access = plans::access_reply(a, &company.id).await;
    #[derive(Serialize)]
    struct Out<'a> {
        access: Value,
        company: Value,
        #[serde(rename = "csrfToken")]
        csrf_token: &'a str,
        firms: Vec<Firm>,
        message: String,
        #[serde(skip_serializing_if = "str::is_empty")]
        resume: &'a str,
        root: bool,
        user: &'a User,
    }
    // As GET /auth/me answers it: what employees are paid for a process is for people who read works or wages.
    let mut shown = crate::m::json(&company);
    super::rowjson::hide_rates(&u.role, &mut shown);
    reply(200, &Out { access, company: shown, csrf_token: &s.csrf, firms, message, resume: &resume, root: u.root, user: &u })
}

/// secrets_hold reads again what a sign-in was checked against, once its session, token or M-Pin is stored: the person's
/// password, the company's own, whether it is private. A password change saves the new one before it signs everything
/// out, so a sign-in under way at that moment sees it here, and its caller takes back what it stored.
pub async fn secrets_hold(a: &A, user_id: &str, password: &str, tid: &str, firm_password: &str, private: bool) -> bool {
    let (users, companies) = (a.db.collection("users"), a.db.collection("companies"));
    let (u, co) = tokio::join!(
        users.find_one(doc! {"_id": user_id}, FindOpts::new().projection(doc! {"pwd_h": 1, "active": 1})),
        companies.find_one(doc! {"_id": tid}, FindOpts::new().projection(doc! {"fpw_h": 1, "priv": 1})),
    );
    let (Ok(Some(u)), Ok(Some(co))) = (u, co) else { return false };
    u.get_bool("active").unwrap_or(false) && u.get_str("pwd_h").unwrap_or("") == password && co.get_str("fpw_h").unwrap_or("") == firm_password && co.get_bool("priv").unwrap_or(false) == private
}

/// CHANGED_NOW is what a sign-in hears when secrets_hold says no.
pub const CHANGED_NOW: &str = "The password or the company changed a moment ago; sign in again";

/// end_sessions signs a person out everywhere but the session keep (blank: everywhere), after a password change.
/// Everywhere takes in the computers they signed in to AnnexOne Desktop.
pub async fn end_sessions(a: &A, user_id: &str, keep: &str) -> anyhow::Result<()> {
    if keep.is_empty() {
        crate::general::settings::end_printers_for_user(&a.old, user_id).await;
    }
    // Kept on the account first: Redis may have dropped the list below when it was full, and a session the list no longer
    // names must end too (guard.rs and the older auth.rs check it).
    a.db.collection("users").update_one(doc! {"_id": user_id}, doc! {"$set": {"out_at": super::util::now().bson(), "out_keep": keep}}).await?;
    a.forget_user(&[user_id]).await;
    let mut keys: Vec<String> = a.kv.one(Op::SMembers(user_sessions_key(user_id))).await?.strings();
    keys.retain(|k| k != keep);
    let mut ops = Vec::new();
    if keep.is_empty() {
        keys.push(user_sessions_key(user_id));
    } else if !keys.is_empty() {
        ops.push(Op::SRem(user_sessions_key(user_id), keys.clone()));
    }
    if keys.is_empty() {
        return Ok(());
    }
    for k in &keys {
        a.hot.sessions.forget(k);
        a.old.auth.hot_sessions.remove(k);
    }
    ops.push(Op::Del(keys));
    a.kv.run(ops).await?;
    Ok(())
}

/// end_sessions_in signs a person out of one company everywhere but the session keep; with device set, only the
/// sessions on other devices than it.
pub async fn end_sessions_in(a: &A, user_id: &str, tid: &str, keep: &str, device: &str) -> anyhow::Result<()> {
    let ended: Vec<String> = block::sessions_of(a, user_id)
        .await?
        .into_iter()
        .filter(|(k, s)| k != keep && s.tenant_id == tid && (device.is_empty() || s.device != device))
        .map(|(k, _)| k)
        .collect();
    if ended.is_empty() {
        return Ok(());
    }
    for k in &ended {
        a.hot.sessions.forget(k);
        a.old.auth.hot_sessions.remove(k);
    }
    a.kv.run(vec![Op::SRem(user_sessions_key(user_id), ended.clone()), Op::Del(ended)]).await?;
    Ok(())
}

/// day_label writes a day as the app's messages do: 5 Jan 2027, in India's time.
pub fn day_label(t: Time) -> String {
    t.chrono().with_timezone(&super::util::ist()).format("%-d %b %Y").to_string()
}

/// lock_in answers a sign-in to an account waiting to be deleted. keep stops the deletion, for the person who asked
/// (the owner, for a business); anyone else is refused until it goes. home: the account's own password opened this
/// sign-in. One firm's password does not keep the whole account.
pub async fn lock_in(a: &A, c: &mut Ctx, u: &mut User, company: &mut Company, home: bool, keep: bool) -> Result<(), Response> {
    if u.role != "owner" {
        if let Some(at) = company.delete_at {
            return err(403, format!("{} is being deleted on {} and is locked until then. Ask its owner.", company.name, day_label(at)));
        }
    }
    let Some(at) = u.delete_at.or(company.delete_at) else { return Ok(()) };
    if keep && !home {
        return err(423, format!("This account is locked and will be deleted on {}. Sign in with the account's own password to keep it.", day_label(at)));
    }
    if !keep {
        return err(423, format!("This account is locked and will be deleted on {}. Tick Keep my account to stop that and sign in.", day_label(at)));
    }
    c.set_session(Session { user_id: u.id.clone(), tenant_id: u.tenant_id.clone(), ..Default::default() });
    c.set_user(u.clone());
    let (uid, owner, ids, name) = (u.id.clone(), u.role == "owner", firm_ids(u), u.name.clone());
    let cr = &*c;
    let res: Result<(), E> = audit::tx(a, || {
        let (uid, ids, name) = (uid.clone(), ids.clone(), name.clone());
        async move {
            a.db.collection("users").update_one(doc! {"_id": &uid}, doc! {"$unset": {"del_at": ""}}).await?;
            if owner {
                a.db.collection("companies").update_many(doc! {"_id": {"$in": &ids}}, doc! {"$unset": {"del_at": ""}}).await?;
            }
            let before = json!({"deleteAt": at.rfc3339()});
            let after = json!({"deleteAt": null});
            audit::change(a, cr, "kept account", "users", &uid, &format!("{name} stopped the deletion of their account"), Some(&before), Some(&after)).await?;
            Ok(())
        }
    })
    .await;
    if let Err(e) = res {
        return Err(e.into());
    }
    a.forget_user(&[&u.id]).await;
    for id in firm_ids(u) {
        a.hot.companies.forget(&id);
    }
    u.delete_at = None;
    company.delete_at = None;
    Ok(())
}

/// master_code is the master console's second sign-in step, once the password is right: without a code it emails
/// one to the root account (202, code needed) and stops; with one it lets the sign-in go on only when it checks out.
async fn master_code(a: &A, c: &mut Ctx, u: &User, code: &str) -> Result<(), Response> {
    if code.trim().is_empty() {
        let sent = match mail::new_code(a, "master", &u.email).await {
            Ok(s) => s,
            Err(CodeError(status, msg)) => return err(status, msg),
        };
        // No session yet: the entry is the root account's own, in the company it registered.
        c.set_session(Session { user_id: u.id.clone(), tenant_id: u.tenant_id.clone(), master: true, ..Default::default() });
        c.set_user(u.clone());
        if let Err(e) = audit::change(a, c, "master code sent", "users", &u.id, &format!("A master console sign-in code was emailed for {}", device_name(c.ua())), None, None).await {
            tracing::warn!("activity log: {e}");
        }
        return Err(reply_resp(202, &json!({"codeNeeded": true, "digits": mail::code_digits("master"), "message": sent})));
    }
    match mail::check_code(a, "master", &u.email, code).await {
        Ok(()) => Ok(()),
        Err(E::Biz(m)) => {
            block::strike(a, c.who(), STRIKE_ROOT_PASS, "a wrong master console sign-in code".into());
            err(401, m)
        }
        Err(_) => err(503, "Verification service unavailable; try again"),
    }
}

/// first_root says that this server waits for its root account: nobody is root here, and nobody has signed up with the email .env
/// names (ROOT_EMAIL). A new server without data is one, and so is one whose restore was cut off before root was back in it.
async fn first_root(a: &A) -> bool {
    let (email, users) = (&a.cfg.root_email, a.db.collection("users"));
    if email.is_empty() {
        return false;
    }
    match a.db.collection("meta").find_one(doc! {"_id": "root"}, FindOpts::new()).await {
        Ok(Some(d)) if !matches!(users.count_limit(doc! {"_id": d.get_str("user").unwrap_or("")}, 1).await, Ok(0)) => return false,
        Err(_) => return false,
        _ => {}
    }
    matches!(users.count_limit(doc! {"email": email}, 1).await, Ok(0))
}

/// first: GET /auth/first, on the master console alone: {first} is true while the server waits for its root account. Its sign-in page
/// then says whose email opens it and that the password typed is the one they choose (open_first).
pub async fn first(a: A, c: Ctx) -> Res {
    if !c.master {
        return err(404, "Not found");
    }
    let first = first_root(&a).await;
    super::web::ok(200, if first { "This server has no root account yet" } else { "Sign in" }, &json!({"first": first}))
}

/// open_first is the first sign-in to the master console of a server without a root account. .env says whose it is: the password typed
/// is the one that person chooses, a 10-digit code emailed to that address proves it is theirs, and with it their account is made, with
/// a company of its own, as signing up in the app would make them. So a new server opens before it holds anything, and the old one's
/// backups can be put back on it (backup.rs), which brings the person's real account and makes it root in place of this one.
async fn open_first(a: &A, c: &mut Ctx, password: &str, code: &str) -> Res {
    let email = a.cfg.root_email.clone();
    if !valid_password(password) {
        return err(400, "This server is new: choose a password of 8–72 characters for its root account");
    }
    if code.trim().is_empty() {
        // Nobody needs a password to ask for this code, so each asker has as many a day as at sign-up.
        if !mail::room(a, "codes", &format!("{}:{email}", super::util::net_of(&c.ip)), mail::CODES_A_DAY).await {
            return err(429, "Too many codes for this email today. Try again tomorrow.");
        }
        return match mail::new_code(a, "first", &email).await {
            Ok(sent) => reply(202, &json!({"codeNeeded": true, "digits": mail::code_digits("first"), "message": sent})),
            Err(CodeError(status, msg)) => err(status, msg),
        };
    }
    mail::check_public_code(a, c, "first", &email, code).await?;
    let id = format!("root-{}", &random_token()[..8]);
    let mut company = Company { name: "AnnexOne".into(), email, slug: id.clone(), business_type: "Other".into(), ..Default::default() };
    born_migrated(&mut company);
    let wrong = start_industry(&mut company, "other", "", "", Some(GstSetup { scheme: "none".into(), ..Default::default() }));
    if !wrong.is_empty() {
        return err(500, wrong);
    }
    create_company(a, c, company, "Root", &id, password).await
}

/// carry_sessions makes every session of one account another's, in the company that one registered, and answers how many there were. A
/// restore on a new server does it, when the backup brings the person's own account back in place of the one they signed in with there.
pub async fn carry_sessions(a: &A, from: &str, to: &User) -> anyhow::Result<usize> {
    let keys = a.kv.one(Op::SMembers(user_sessions_key(from))).await?.strings();
    let mut carried = Vec::new();
    for key in keys {
        // Written over the session as it stands, as keep does: a request beside this one may have marked it as used just now.
        for _ in 0..4 {
            let Some(old) = a.kv.one(Op::Get(key.clone())).await?.bytes() else { break };
            let Ok(mut s) = crate::db::mode::with_json(|| serde_json::from_slice::<Session>(&old)) else { break };
            (s.user_id, s.tenant_id, s.home) = (to.id.clone(), to.tenant_id.clone(), true);
            let data = crate::db::mode::with_json(|| serde_json::to_vec(&s))?;
            if a.kv.one(Op::Swap(key.clone(), old, data)).await?.int() == 1 {
                a.hot.sessions.forget(&key);
                a.old.auth.hot_sessions.remove(&key);
                carried.push(key.clone());
                break;
            }
        }
    }
    let n = carried.len();
    let mut ops = vec![Op::Del(vec![user_sessions_key(from)])];
    if n > 0 {
        ops.push(Op::SAdd(user_sessions_key(&to.id), carried));
        ops.push(Op::Expire(user_sessions_key(&to.id), SESSION_TTL));
    }
    a.kv.run(ops).await?;
    Ok(n)
}

/// claim_root runs at start-up and after each sign-up: while no account has ever been root, the owner holding
/// ROOT_EMAIL becomes it. It answers the root account's ID, or blank when there is none yet. The flag stays with that
/// account for good: changing ROOT_EMAIL, or the account's own email, gives root to no one else.
pub async fn claim_root(a: &A) -> String {
    for _ in 0..3 {
        let meta = a.db.collection("meta");
        match meta.find_one(doc! {"_id": "root"}, FindOpts::new()).await {
            Ok(Some(d)) => {
                let user = d.get_str("user").unwrap_or("").to_string();
                // The account itself is gone, which only a restore cut off half-way leaves behind: the claim would keep everybody
                // out of the master console for good. It is free again, for the email .env names.
                if matches!(a.db.collection("users").count_limit(doc! {"_id": &user}, 1).await, Ok(0)) {
                    tracing::warn!("root account: the one there was is gone, so ROOT_EMAIL names it again");
                    if meta.delete_one(doc! {"_id": "root", "user": &user}).await.is_err() {
                        return String::new();
                    }
                    continue;
                }
                // Claimed before; the flag is put back should a write have stopped half-way.
                if let Err(e) = a.db.collection("users").update_one(doc! {"_id": &user, "root": {"$ne": true}}, doc! {"$set": {"root": true}}).await {
                    tracing::warn!("root account: {e}");
                }
                return user;
            }
            Ok(None) => {}
            Err(_) => return String::new(),
        }
        let email = a.cfg.root_email.trim().to_lowercase();
        if email.is_empty() {
            return String::new();
        }
        let Ok(Some(u)) = a.db.collection("users").find_one_as::<User>(doc! {"email": &email, "role": "owner"}, FindOpts::new()).await else { return String::new() };
        let res: Result<(), DbError> = audit::tx(a, || {
            let u = u.clone();
            async move {
                a.db.collection("meta").insert_one(doc! {"_id": "root", "user": &u.id, "email": &u.email, "at": Time::now()}).await?;
                a.db.collection("users").update_one(doc! {"_id": &u.id}, doc! {"$set": {"root": true}}).await?;
                Ok(())
            }
        })
        .await;
        match res {
            Ok(()) => {
                tracing::info!("root account: {} ({}) is the root account of this server", u.name, u.email);
                a.forget_user(&[&u.id]).await;
                return u.id;
            }
            // Another start-up or sign-up claimed it at the same moment; that one stands.
            Err(e) if e.is_dup() => continue,
            Err(e) => {
                tracing::warn!("root account: {e}");
                return String::new();
            }
        }
    }
    String::new()
}

/// register: POST /auth/register, a new business and its owner's account, once the emailed code checks out.
pub async fn register(a: A, mut c: Ctx) -> Res {
    #[derive(Deserialize, Default)]
    #[serde(default, rename_all = "camelCase")]
    struct In {
        company: String,
        slug: String,
        business_type: String,
        /// industry: blank from clients before industries.
        industry: String,
        /// works_in: jewellery's gold or silver.
        works_in: String,
        /// count_by: General only: g, kg or pcs; blank: the industry's.
        count_by: String,
        gst: Option<GstSetup>,
        phone: String,
        address: String,
        city: String,
        state: String,
        pincode: String,
        gstin: String,
        pan: String,
        name: String,
        username: String,
        email: String,
        password: String,
        otp: String,
    }
    let x: In = c.bind("Invalid registration")?;
    let username = x.username.trim().to_lowercase();
    let (mut company, mut msg) = clean_company(Company {
        name: x.company,
        business_type: x.business_type,
        email: x.email,
        phone: x.phone,
        address: x.address,
        city: x.city,
        state: x.state,
        pincode: x.pincode,
        gstin: x.gstin,
        pan: x.pan,
        ..Default::default()
    });
    company.slug = x.slug.trim().to_lowercase();
    born_migrated(&mut company);
    let name = title_words(&x.name);
    let mut owned = String::new();
    if msg.is_empty() {
        owned = start_industry(&mut company, &x.industry, &x.works_in, &x.count_by, x.gst);
    }
    if !owned.is_empty() {
        return err(400, owned);
    }
    if msg.is_empty() && company.settings.is_none() {
        msg = "Choose what the business works in: gold, silver or general";
    } else if msg.is_empty() && !slug_ok(&company.slug) {
        msg = "Company ID must be 3–50 lowercase letters, numbers and single hyphens";
    } else if msg.is_empty() && !(2..=100).contains(&name.len()) {
        msg = "Your name must be 2–100 characters";
    } else if msg.is_empty() && (!username_ok(&username) || phone_like(&username)) {
        msg = USERNAME_RULE;
    } else if msg.is_empty() && !valid_password(&x.password) {
        msg = "Password must be 8–72 characters";
    }
    if !msg.is_empty() {
        return err(400, msg);
    }
    // Refused before the emailed code is spent, so going back to change it keeps the code.
    let words = taken(&a, &username, &company.slug, &company.gstin).await?;
    if !words.is_empty() {
        return err(409, words);
    }
    mail::check_public_code(&a, &c, "register", &company.email, &x.otp).await?;
    create_company(&a, &mut c, company, &name, &username, &x.password).await
}

/// create_company saves a new business with its owner, and signs the owner in.
async fn create_company(a: &A, c: &mut Ctx, mut company: Company, name: &str, username: &str, password: &str) -> Res {
    let Ok(hash) = bcrypt_hash(password).await else { return err(500, "Unable to secure password") };
    let now = Time::now();
    company.id = new_id();
    company.username = username.to_string();
    company.currency = "INR".into();
    company.created_at = now;
    let mut u = User {
        id: new_id(),
        tenant_id: company.id.clone(),
        name: name.to_string(),
        username: username.to_string(),
        email: company.email.clone(),
        password_hash: hash,
        role: "owner".into(),
        active: true,
        created_at: now,
        ..Default::default()
    };
    c.set_session(Session { user_id: u.id.clone(), tenant_id: u.tenant_id.clone(), ..Default::default() });
    c.set_user(u.clone());
    let cr = &*c;
    let (co, us) = (&company, &u);
    let res: Result<(), E> = audit::tx(a, || async move {
        // The unique index covers registered companies; a firm may carry its owner's email, never someone else's.
        if a.db.collection("companies").count_limit(doc! {"email": &co.email}, 1).await? > 0 {
            if a.db.collection("users").count_limit(doc! {"email": &co.email}, 1).await? > 0 {
                return Err(biz(super::web::taken_words("email")));
            }
            // Another business only wrote it among its details, and nobody signs in with it. Whoever registers now has
            // proved it theirs with the emailed code, so it goes to them.
            a.db.collection("companies").update_many(doc! {"email": &co.email}, doc! {"$unset": {"email": ""}}).await?;
        }
        a.db.collection("companies").insert_one(crate::m::to_doc(co)).await?;
        a.db.collection("users").insert_one(crate::m::to_doc(us)).await?;
        audit::change(a, cr, "created company", "companies", &co.id, &co.name, None, Some(&super::audit::snap(co))).await?;
        audit::change(a, cr, "created owner", "users", &us.id, &us.name, None, Some(&super::audit::snap(us))).await?;
        Ok(())
    })
    .await;
    res?;
    super::aes::claimed(a, &company).await;
    super::aes::joined_notices(a, &company).await;
    let _ = store::ensure_self_employee(a, &company.id).await;
    // The first owner signed up with ROOT_EMAIL becomes the server's one root account.
    if claim_root(a).await == u.id {
        u.root = true;
        c.set_user(u.clone());
    }
    new_session(a, c, u, company, true).await
}

/// reset_password: POST /auth/reset, a new password once the emailed code checks out; it ends every session of that
/// account. It takes an email or a username (the account's or a company's), so a company with a password of its own
/// resets that one.
pub async fn reset_password(a: A, mut c: Ctx) -> Res {
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct In {
        email: String,
        login: String,
        otp: String,
        password: String,
    }
    let x: In = c.json().unwrap_or_default();
    let login = cmp_or(&[x.login.as_str(), x.email.as_str()]).trim().to_lowercase();
    if login.is_empty() || !valid_password(&x.password) {
        return err(400, "Enter your email or username, the code and a new 8–72 character password");
    }
    // Answered as an expired code would be for an account that exists, so nobody learns which logins exist.
    let Ok((u, company, target)) = find_login_target(&a, &login).await else { return err(422, WRONG_CODE) };
    // One answer for a wrong code, an expired one and a login that has no account, so nobody learns who has one.
    match mail::check_public_code(&a, &c, "reset", &u.email, &x.otp).await {
        Err(E::Biz(_)) => return err(422, WRONG_CODE),
        r => r?,
    };
    let target = if target.is_empty() { u.tenant_id.clone() } else { target };
    let is_firm = target != u.tenant_id;
    // The root account's mailbox receives the master console's codes as well, so an emailed reset from any browser would
    // leave that mailbox the only thing between a stranger and every company. It takes a device that signed in before.
    if u.root && !is_firm && !a.cfg.root_reset {
        let device = device_of(&c);
        if device.is_empty() || (device != u.main_device && !a.kv.one(Op::Exists(known_key(&u.id, &device))).await.is_ok_and(|v| v.int() > 0)) {
            return err(403, "This account's password is reset only on a device that signed in to it before. Use one of those, or ask whoever runs the server.");
        }
    }
    if is_firm {
        if !company.firm_password.is_empty() && bcrypt_ok(&x.password, &company.firm_password).await {
            return err(409, format!("Choose a new password different from the current password of {}", company.name));
        }
    } else if account_password_async(&u, &x.password).await {
        return err(409, "Choose a new password different from your current password");
    }
    if password_taken(&a, &u, &target, &x.password).await {
        return err(409, "Another company on this account already uses this password. Each company needs its own.");
    }
    let Ok(hash) = bcrypt_hash(&x.password).await else { return err(500, "Unable to secure password") };
    c.set_session(Session { user_id: u.id.clone(), tenant_id: target.clone(), ..Default::default() });
    c.set_user(u.clone());
    let cr = &c;
    let (uref, cref, href, ar) = (&u, &company, &hash, &a);
    let res: Result<(), E> = audit::tx(&a, || async move {
        let before = json!({"passwordChanged": false});
        let after = json!({"passwordChanged": true});
        if is_firm {
            ar.db.collection("companies").update_one(doc! {"_id": &cref.id}, doc! {"$set": {"fpw_h": href}}).await?;
            audit::change(ar, cr, "reset firm password", "companies", &cref.id, &format!("{} reset the password of {} with an email code", uref.name, cref.name), Some(&before), Some(&after)).await?;
            return Ok(());
        }
        ar.db.collection("users").update_one(doc! {"_id": &uref.id, "tid": &uref.tenant_id}, doc! {"$set": {"pwd_h": href}}).await?;
        audit::change(ar, cr, "reset password", "users", &uref.id, &format!("{} reset their password with an email code", uref.name), Some(&before), Some(&after)).await?;
        Ok(())
    })
    .await;
    res?;
    a.forget_user(&[&u.id]).await;
    a.hot.companies.forget(&company.id);
    let mut out = true;
    if let Err(e) = end_sessions(&a, &u.id, "").await {
        tracing::warn!("password reset: could not end the old sessions of {}: {e}", u.id);
        out = false;
    }
    if let Err(e) = pins::drop_pins(&a, &u.id, "").await {
        tracing::warn!("password reset: could not remove the M-Pins of {}: {e}", u.id);
        out = false;
    }
    super::live::changed(&a, &target, "devices", "");
    let keys = vec![fail_key(&c.ip, &u.email), fail_key(&c.ip, &u.username), fail_key(&c.ip, &company.username), account_fail_key(&u.id)];
    let _ = a.kv.one(Op::Del(keys)).await;
    if !out {
        return done(200, &format!("Password changed for {}, but the devices signed in before could not all be signed out. Sign in with your new password, then sign them out in Profile → Devices.", company.name));
    }
    done(200, &format!("Password changed for {}. Sign in with your new password.", company.name))
}

/// logout: POST /auth/logout, ends this session with what hangs on it: its place in the person's list and the root
/// console's unlock.
pub async fn logout(a: A, c: Ctx) -> Res {
    let u = c.actor().clone();
    if !c.session_key.is_empty() {
        let key = c.session_key.clone();
        if a.kv.one(Op::Del(vec![key.clone(), root_unlock_for(&a, &key)])).await.is_err() {
            return err(503, "Could not end session; please retry");
        }
        a.hot.sessions.forget(&key);
        a.old.auth.hot_sessions.remove(&key);
        let _ = a.kv.one(Op::SRem(user_sessions_key(&u.id), vec![key])).await;
    }
    let (before, after) = (json!({"signedIn": true}), json!({"signedIn": false}));
    audit::change(&a, &c, "signed out", "users", &u.id, &format!("{} signed out", u.name), Some(&before), Some(&after)).await.map_err(|e| db_error(&e))?;
    c.set_cookie(SESSION_COOKIE, "", -1, a.cfg.secure_cookies);
    super::ram::leave(c.tenant());
    done(200, "Signed out")
}

/// idle tells whether a session was left unused past IDLE_LIMIT. One made before `used` was kept goes by its last
/// request.
pub fn idle(s: &Session) -> bool {
    Time::now().ms() - s.used.unwrap_or(s.seen).ms() > IDLE_LIMIT.as_millis() as i64
}

/// keep: POST /auth/keep, sent by an open tab at most once a minute while the person works in it: the session's 15
/// minutes start again. Written over the session as it stands, so one ended meanwhile stays ended and a company
/// switch is never undone; the token itself stays, as a new one would sign out the tabs and requests still on the old.
pub async fn keep(a: A, c: Ctx) -> Res {
    let key = c.session_key.clone();
    for _ in 0..4 {
        let Ok(v) = a.kv.one(Op::Get(key.clone())).await else { return err(503, "The server is busy; trying again") };
        let Some(old) = v.bytes() else { break };
        let Ok(mut s) = crate::db::mode::with_json(|| serde_json::from_slice::<Session>(&old)) else { break };
        s.used = Some(Time::now());
        let data = crate::db::mode::with_json(|| serde_json::to_vec(&s)).unwrap_or_default();
        if data.is_empty() {
            break;
        }
        match a.kv.one(Op::Swap(key.clone(), old, data)).await {
            Ok(v) if v.int() == 1 => {
                a.hot.sessions.forget(&key);
                a.old.auth.hot_sessions.remove(&key);
                return done(200, "Still signed in");
            }
            Ok(_) => {}
            Err(_) => return err(503, "The server is busy; trying again"),
        }
    }
    err(401, "Session expired. Please sign in.")
}

/// PRIV_REQ_TTL: a private company's device approval waits this long.
const PRIV_REQ_TTL: Duration = Duration::from_secs(5 * 60);

/// PrivLoginRequest is a sign-in to a private company from a device it does not open on yet, waiting for an open
/// tab of its owner to accept or block it.
#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default, rename_all = "camelCase")]
pub struct PrivLoginRequest {
    pub id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub secret: String,
    pub company_id: String,
    pub company_name: String,
    pub user_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub owner_tenant: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub device_id: String,
    pub device_ref: String,
    pub device_name: String,
    pub home: bool,
    pub keep: bool,
    /// proof ties the request to the passwords of its day (password_proof): once one changes, it opens nothing.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub proof: String,
    /// status: pending, accepted or blocked.
    pub status: String,
    pub at: Time,
}

fn password_proof(u: &User, company: &Company) -> String {
    super::util::sha256_hex(&format!("{}\0{}", u.password_hash, company.firm_password))[..24].to_string()
}

pub fn priv_req_key(id: &str) -> String {
    format!("priv:req:{id}")
}

pub fn priv_comp_reqs_key(cid: &str) -> String {
    format!("priv:reqs:{cid}")
}

/// dev_ref names a device to the page without its ID.
pub fn dev_ref(device: &str) -> String {
    super::util::sha256_hex(&format!("priv-device:{device}"))[..16].to_string()
}

/// device_mode is which devices a company opens on, and those devices: an only_device of before v1.21 is one selected.
pub fn device_mode(c: &Company) -> (&'static str, Vec<String>) {
    match c.dev_mode.as_str() {
        "selected" => ("selected", c.allow_devices.clone()),
        "this" => ("this", c.allow_devices.clone()),
        _ if !c.only_device.is_empty() => ("selected", vec![c.only_device.clone()]),
        _ => ("any", Vec::new()),
    }
}

/// device_kept_out says that a private company no longer opens on a device that signed in before: its owner blocked it,
/// or holds the company to devices it is not among. A blank device (a session from before devices had IDs) is one too.
pub fn device_kept_out(c: &Company, device: &str) -> bool {
    let (mode, allowed) = device_mode(c);
    c.private && (c.blocked_devices.iter().any(|d| d == device) || (mode != "any" && !allowed.iter().any(|d| d == device)))
}

/// priv_owner_tenant is the registered company of a private company's owner, whose tabs hear of its requests.
async fn priv_owner_tenant(a: &A, u: &User, company: &Company) -> String {
    if !u.id.is_empty() && !u.tenant_id.is_empty() && u.role == "owner" {
        return u.tenant_id.clone();
    }
    if !company.owner.is_empty() {
        if let Ok(Some(owner)) = a.db.collection("users").find_one_as::<User>(doc! {"_id": &company.owner}, FindOpts::new().projection(doc! {"tid": 1})).await {
            if !owner.tenant_id.is_empty() {
                return owner.tenant_id;
            }
        }
    }
    company.id.clone()
}

pub fn notify_priv_requests(a: &A, company_id: &str, owner_tenant: &str) {
    super::live::changed(a, company_id, "priv-requests", "");
    if !owner_tenant.is_empty() && owner_tenant != company_id {
        super::live::changed(a, owner_tenant, "priv-requests", "");
    }
}

/// private_gate holds a sign-in on the web to a private company's devices (device_gate): one that waits for its owner
/// answers 202 with what the page needs to ask again (login_approval).
async fn private_gate(a: &A, c: &mut Ctx, u: &User, company: &Company, home: bool, keep: bool) -> Result<(), Response> {
    let ask = PrivLoginRequest { id: new_id(), device_id: device_id(a, c), device_name: device_name(c.ua()), home, keep, ..Default::default() };
    let Some(req) = device_gate(a, u, company, ask).await? else { return Ok(()) };
    Err(reply_resp(
        202,
        &json!({
            "approvalRequired": true,
            "companyName": company.name,
            "deviceName": req.device_name,
            "message": "Login approval requested on signed-in devices",
            "requestId": req.id,
            "secret": req.secret,
        }),
    ))
}

/// device_gate says whether a sign-in from ask's device may open a company; every way of signing in passes it (the web,
/// AnnexOne Desktop). None: it may. A private company held to one device refuses every other outright, and one held to
/// selected devices refuses those it blocked and asks its owner's signed-in tabs about a new one: that request, kept
/// under ask's ID, is the answer.
pub async fn device_gate(a: &A, u: &User, company: &Company, ask: PrivLoginRequest) -> Result<Option<PrivLoginRequest>, Response> {
    let (mode, allowed) = device_mode(company);
    if !company.private || mode == "any" || allowed.contains(&ask.device_id) {
        return Ok(None);
    }
    if mode == "this" {
        tracing::info!("private company {}: a sign-in from another device was refused", company.id);
        return err(403, format!("{} opens only on the one device chosen for it under Settings → Companies", company.name));
    }
    if company.blocked_devices.contains(&ask.device_id) {
        tracing::info!("private company {}: a blocked device tried to sign in", company.id);
        return err(403, format!("{} blocked this device from signing in", company.name));
    }
    let owner_tenant = priv_owner_tenant(a, u, company).await;
    let req = PrivLoginRequest {
        secret: random_token(),
        company_id: company.id.clone(),
        company_name: company.name.clone(),
        user_id: u.id.clone(),
        owner_tenant: owner_tenant.clone(),
        proof: password_proof(u, company),
        device_ref: dev_ref(&ask.device_id),
        status: "pending".into(),
        at: Time::now(),
        ..ask
    };
    let raw = crate::db::mode::with_json(|| serde_json::to_vec(&req)).map_err(|_| fail(500, "Could not start device approval"))?;
    if let Err(e) = a.kv.one(Op::Set(priv_req_key(&req.id), raw, Some(PRIV_REQ_TTL))).await {
        return Err(db_error(&DbError::db(e)));
    }
    let _ = a.kv.run(vec![Op::SAdd(priv_comp_reqs_key(&company.id), vec![req.id.clone()]), Op::Expire(priv_comp_reqs_key(&company.id), PRIV_REQ_TTL)]).await;
    notify_priv_requests(a, &company.id, &owner_tenant);
    Ok(Some(req))
}

/// private_signed_in runs once a session starts in a private company: the person's other sessions in it end (one
/// device at a time, unless it opens on selected devices) and the device is remembered for Settings → Companies.
async fn private_signed_in(a: &A, u: &User, company: &Company, keep: &str, s: &Session) {
    // The devices selected for it may each stay signed in; on any device it is open on one at a time.
    if device_mode(company).0 != "selected" {
        if let Err(e) = end_sessions_in(a, &u.id, &company.id, keep, "").await {
            tracing::warn!("private company {}: signing out the other devices failed: {e}", company.id);
        }
    }
    if s.device.is_empty() {
        return;
    }
    let mut list: Vec<PrivDevice> = company.priv_devices.iter().filter(|d| d.id != s.device).cloned().collect();
    list.insert(0, PrivDevice { id: s.device.clone(), name: device_name(&s.agent), at: s.at });
    list.truncate(10);
    let docs: Vec<bson::Bson> = list.iter().map(|d| bson::Bson::Document(crate::m::to_doc(d))).collect();
    if let Err(e) = a.db.collection("companies").update_one(doc! {"_id": &company.id}, doc! {"$set": {"priv_dev": docs}}).await {
        tracing::warn!("private company {}: remembering the device failed: {e}", company.id);
    }
    a.hot.companies.forget(&company.id);
}

/// login_approval: POST /auth/login-approval {requestId, secret}, finishes the sign-in once the owner accepts the
/// device; until then it answers 202 pending.
pub async fn login_approval(a: A, mut c: Ctx) -> Res {
    #[derive(Deserialize, Default)]
    #[serde(default, rename_all = "camelCase")]
    struct In {
        request_id: String,
        secret: String,
    }
    let x = match c.json::<In>() {
        Ok(x) if !x.request_id.trim().is_empty() && !x.secret.trim().is_empty() => x,
        _ => return err(400, "Invalid login approval request"),
    };
    let raw = match a.kv.one(Op::Get(priv_req_key(&x.request_id))).await {
        Ok(v) => v.bytes(),
        Err(e) => return Err(db_error(&DbError::db(e))),
    };
    let Some(req) = raw.and_then(|r| crate::db::mode::with_json(|| serde_json::from_slice::<PrivLoginRequest>(&r)).ok()) else {
        return err(410, "This login request expired. Try signing in again.");
    };
    if !super::guard::const_eq(req.secret.as_bytes(), x.secret.as_bytes()) || req.device_id != device_id(&a, &mut c) {
        return err(403, "This device does not match the login request");
    }
    match req.status.as_str() {
        "pending" => reply(202, &json!({"approvalRequired": true, "message": "Waiting for approval from an open tab", "status": "pending"})),
        "blocked" => {
            let _ = a.kv.one(Op::Del(vec![priv_req_key(&req.id)])).await;
            err(403, format!("{} blocked this device from signing in", req.company_name))
        }
        "accepted" => {
            let _ = a.kv.one(Op::Del(vec![priv_req_key(&req.id)])).await;
            let u = match a.db.collection("users").find_one_as::<User>(doc! {"_id": &req.user_id}, FindOpts::new()).await {
                Ok(Some(u)) if u.active => u,
                _ => return err(401, "Account is not active"),
            };
            let Ok(company) = read_company(&a, &req.company_id).await else { return err(401, "Company not found") };
            if device_kept_out(&company, &req.device_id) {
                return err(403, format!("{} no longer permits this device", company.name));
            }
            if req.proof != password_proof(&u, &company) {
                return err(410, "The password changed since this login request. Sign in again.");
            }
            finish_login(&a, &mut c, u, company, req.home, req.keep).await
        }
        _ => err(410, "Login request is no longer active"),
    }
}

/// is_root: the server's one root account, which alone opens the master console and backups.
pub fn is_root(u: &User) -> bool {
    u.root
}
