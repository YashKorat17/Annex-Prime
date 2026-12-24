//! M-Pins on the sign-in page: a device's challenge to sign, which companies it keeps M-Pins for, signing in with one,
//! and forgetting them. An M-Pin is six digits a device keeps for one company of an account, hashed under the server's
//! key with the device and the company, and usable only by the browser holding the device key it was saved with: each
//! try signs a one-time challenge with that key. Saving and removing them (Settings → Devices) is settings.rs.

use std::collections::HashMap;
use std::time::Duration;

use axum::response::Response;
use base64::Engine as _;
use bson::doc;
use p256::ecdsa::signature::Verifier as _;
use p256::ecdsa::Signature;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::audit;
use super::auth::{drop_old_session, lock_in, new_session};
use super::block::{self, STRIKE_KEY};
use super::guard::const_eq;
use super::store::read_company;
use super::util::{device_id, device_name, device_of, firm_ids, random_token};
use super::web::{db_error, done, err, ok, Ctx, Res};
use super::A;
use crate::db::{DbError, FindAndModify, FindOpts};
use crate::kv::Op;
use crate::m::Time;
use crate::mdl::{Session, User};

pub const MAX_PIN_TRIES: i32 = 5;
/// PIN_IDLE: an M-Pin unused this long stops opening; PIN_MAX_AGE: and one set this long ago has to be changed.
pub const PIN_IDLE_MS: i64 = 90 * 24 * 3600 * 1000;
pub const PIN_MAX_AGE_MS: i64 = 60 * 24 * 3600 * 1000;
pub const PIN_VERSION: i32 = 2;
const PIN_NONCE_TTL: Duration = Duration::from_secs(90);

/// MPin is one M-Pin a device keeps for one company, as stored.
#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct MPin {
    /// id is pin_key: the device and the company.
    #[serde(rename = "_id")]
    pub id: String,
    /// device is the hash of the device cookie, as sessions store it.
    #[serde(rename = "dev", default)]
    pub device: String,
    /// pin_ref is the ID the devices list shows, so the device's own ID never leaves the server.
    #[serde(rename = "ref", default)]
    pub pin_ref: String,
    #[serde(rename = "uid", default)]
    pub user_id: String,
    /// tenant_id is the company it opens: deleting the company removes its M-Pins.
    #[serde(rename = "tid", default)]
    pub tenant_id: String,
    /// key is the device's public key, SPKI DER in base64.
    #[serde(default)]
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<bson::Binary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub salt: Option<bson::Binary>,
    /// key_id names the server key it was hashed under.
    #[serde(rename = "kid", default)]
    pub key_id: String,
    #[serde(rename = "v", default)]
    pub version: i32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fails: i32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub agent: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ip: String,
    #[serde(rename = "c_at", default)]
    pub at: Time,
    #[serde(default, skip_serializing_if = "no_time")]
    pub used: Time,
}

fn is_zero(n: &i32) -> bool {
    *n == 0
}

fn no_time(t: &Time) -> bool {
    t.is_zero()
}

impl MPin {
    /// last_use: when the M-Pin was last used, or saved.
    pub fn last_use(&self) -> Time {
        if self.used.after(self.at) {
            self.used
        } else {
            self.at
        }
    }
    /// aged: set more than PIN_MAX_AGE ago, so it has to be changed.
    pub fn aged(&self) -> bool {
        Time::now().ms() - self.at.ms() > PIN_MAX_AGE_MS
    }
    /// expires_at: when it stops opening unless changed first: 60 days after it was set, or sooner when it goes
    /// unused for PIN_IDLE.
    pub fn expires_at(&self) -> Time {
        Time::from_ms((self.at.ms() + PIN_MAX_AGE_MS).min(self.last_use().ms() + PIN_IDLE_MS))
    }
    fn bytes(b: &Option<bson::Binary>) -> &[u8] {
        b.as_ref().map(|x| x.bytes.as_slice()).unwrap_or(&[])
    }
}

/// pin_key is the ID of the M-Pin a device keeps for one company.
pub fn pin_key(device: &str, tid: &str) -> String {
    format!("{device}:{tid}")
}

/// pin_live: an M-Pin that still opens: hashed under this server key, set within PIN_MAX_AGE and used within PIN_IDLE.
pub fn pin_live(a: &A, p: &MPin) -> bool {
    p.version == PIN_VERSION && p.key_id == a.pin_secret_id && !p.aged() && Time::now().ms() - p.last_use().ms() <= PIN_IDLE_MS
}

fn pin_hash(a: &A, device: &str, company: &str, pin: &str, salt: &[u8]) -> Vec<u8> {
    crate::general::settings::pin_hash(&a.pin_secret, device, company, pin, salt)
}

fn nonce_key(nonce: &str) -> String {
    format!("annexprime:mpin-nonce:{nonce}")
}

/// pin_challenge: POST /auth/mpin/challenge, a one-time challenge for this device to sign with its key before it uses
/// or saves an M-Pin.
pub async fn pin_challenge(a: A, mut c: Ctx) -> Res {
    let (nonce, device) = (random_token(), device_id(&a, &mut c));
    if a.kv.one(Op::Set(nonce_key(&nonce), device.into_bytes(), Some(PIN_NONCE_TTL))).await.is_err() {
        return err(503, "Could not start the M-Pin check; try again");
    }
    ok(200, "Sign this with the device key", &json!({"nonce": nonce}))
}

/// pin_proof checks that this browser signed challenge nonce, for purpose and subject (the company, or the companies
/// an M-Pin is saved for), with the private half of key. The challenge is used up whatever the answer, and must have
/// been given to this device.
pub async fn pin_proof(a: &A, device: &str, key: &str, purpose: &str, subject: &str, nonce: &str, sig: &str) -> bool {
    if device.is_empty() || nonce.len() != 64 || sig.is_empty() {
        return false;
    }
    let Ok(v) = a.kv.run(vec![Op::Get(nonce_key(nonce)), Op::Del(vec![nonce_key(nonce)])]).await else { return false };
    let Some(owner) = v.into_iter().next().and_then(|x| x.bytes()) else { return false };
    if !const_eq(&owner, device.as_bytes()) {
        return false;
    }
    let Some(pub_key) = crate::general::settings::parse_device_key(key) else { return false };
    let Ok(raw) = base64::engine::general_purpose::STANDARD.decode(sig) else { return false };
    if raw.len() != 64 {
        return false;
    }
    let Ok(sig) = Signature::from_slice(&raw) else { return false };
    pub_key.verify(format!("annexprime-mpin|{purpose}|{nonce}|{subject}").as_bytes(), &sig).is_ok()
}

/// PinTry is what a device sends to use an M-Pin: the digits, and the challenge it signed with its key.
#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub struct PinTry {
    #[serde(rename = "mpin")]
    pub pin: String,
    pub nonce: String,
    pub sig: String,
}

/// drop_pin removes one M-Pin, and records why when the person is known.
pub async fn drop_pin(a: &A, c: &mut Ctx, p: &MPin, why: &str) {
    if let Err(e) = a.db.collection("mpins").delete_one(doc! {"_id": &p.id, "ref": &p.pin_ref}).await {
        tracing::warn!("M-Pin: removing {} failed: {e}", p.pin_ref);
    }
    if why.is_empty() {
        return;
    }
    if c.user.is_none() {
        let Ok(Some(u)) = a.db.collection("users").find_one_as::<User>(doc! {"_id": &p.user_id}, FindOpts::new()).await else { return };
        as_user(c, u);
    }
    let before = json!({"companyId": p.tenant_id, "device": device_name(&p.agent), "mpin": true});
    let _ = audit::change(a, c, "removed M-Pin", "users", &p.user_id, why, Some(&before), Some(&json!({"mpin": false}))).await;
}

/// as_user lets the audit name a person on a call that has no session yet (signing in, the sign-in page).
pub fn as_user(c: &mut Ctx, u: User) {
    c.set_session(Session { user_id: u.id.clone(), tenant_id: u.tenant_id.clone(), ..Default::default() });
    c.set_user(u);
}

/// pin_check checks one M-Pin try of this device for company: the device's signature first (failing it counts no
/// try: whoever sent it has no M-Pin to guess), then the digits, counted before they are checked so tries sent side by
/// side cannot pass the limit. It answers when the M-Pin does not open: 404 none here, 403 the device key did not
/// sign, 410 gone (expired, too many wrong, a new server key), and wrong (401 at sign-in, 422 on a switch, which must
/// not sign out) with the tries left.
pub async fn pin_check(a: &A, c: &mut Ctx, device: &str, company: &str, purpose: &str, t: &PinTry, wrong: u16) -> Result<MPin, Response> {
    if t.pin.len() != 6 || !t.pin.bytes().all(|b| b.is_ascii_digit()) {
        return err(400, "Enter the 6-digit M-Pin");
    }
    if device.is_empty() {
        return err(404, "This device has no M-Pin. Use the password.");
    }
    let pins = a.db.collection("mpins");
    let p: MPin = match pins.find_one_as(doc! {"_id": pin_key(device, company)}, FindOpts::new()).await {
        Ok(Some(p)) => p,
        Ok(None) => return err(404, "This company has no M-Pin on this device. Add it under Settings → Devices."),
        Err(e) => return Err(db_error(&e)),
    };
    if !pin_proof(a, device, &p.key, purpose, company, &t.nonce, &t.sig).await {
        block::strike(a, c.who(), STRIKE_KEY, "an M-Pin not signed by the device's own key".into());
        return err(403, "This browser could not prove it is the device the M-Pin was saved on. Try again; if it keeps failing, use the password and add the M-Pin again.");
    }
    if !pin_live(a, &p) {
        if p.aged() {
            drop_pin(a, c, &p, &format!("The M-Pin on {} expired 60 days after it was set", device_name(&p.agent))).await;
            return err(410, "This M-Pin expired: M-Pins are changed every 60 days. Sign in with the password, then set a new M-Pin under Settings → Devices.");
        }
        drop_pin(a, c, &p, &format!("The M-Pin on {} expired", device_name(&p.agent))).await;
        return err(410, "This M-Pin has expired. Use the password, then add the M-Pin again under Settings → Devices.");
    }
    let after = pins
        .find_one_and_update(doc! {"_id": &p.id, "ref": &p.pin_ref}, doc! {"$inc": {"fails": 1}}, FindAndModify { return_after: true, ..Default::default() })
        .await
        .map_err(|e| db_error(&e))?;
    let Some(after) = after else { return err(410, "This M-Pin was just removed. Use the password.") };
    let p: MPin = crate::m::from_doc(after).map_err(|e| db_error(&DbError::db(e)))?;
    if p.fails > MAX_PIN_TRIES {
        drop_pin(a, c, &p, "").await;
        return err(410, "This M-Pin was removed after too many wrong tries. Use the password.");
    }
    if !const_eq(&pin_hash(a, device, company, &t.pin, MPin::bytes(&p.salt)), MPin::bytes(&p.hash)) {
        let left = MAX_PIN_TRIES - p.fails;
        if left <= 0 {
            drop_pin(a, c, &p, &format!("The M-Pin on {} was removed after {MAX_PIN_TRIES} wrong tries", device_name(&p.agent))).await;
            return err(410, format!("Wrong M-Pin {MAX_PIN_TRIES} times, so it is removed from this device. Use the password."));
        }
        return err(wrong, format!("Wrong M-Pin. {left} {} left before it is removed from this device.", if left == 1 { "try" } else { "tries" }));
    }
    pins.update_one(doc! {"_id": &p.id, "ref": &p.pin_ref}, doc! {"$set": {"fails": 0, "used": Time::now()}}).await.map_err(|e| db_error(&e))?;
    Ok(p)
}

/// device_pin_list reads the live M-Pins a device keeps, the newest used first, and removes those that no longer
/// open. aged: one removed was past PIN_MAX_AGE, so the sign-in page can say why it is gone.
pub async fn device_pin_list(a: &A, device: &str) -> Result<(Vec<MPin>, bool), DbError> {
    let all: Vec<MPin> = a.db.collection("mpins").find_as(doc! {"dev": device}, FindOpts::new().projection(doc! {"hash": 0, "salt": 0})).await?;
    let (mut out, mut dead, mut aged) = (Vec::new(), Vec::new(), false);
    for p in all {
        if pin_live(a, &p) {
            out.push(p);
        } else {
            aged |= p.version == PIN_VERSION && p.key_id == a.pin_secret_id && p.aged();
            dead.push(p.id);
        }
    }
    if !dead.is_empty() {
        let _ = a.db.collection("mpins").delete_many(doc! {"_id": {"$in": dead}}).await;
    }
    out.sort_by_key(|p| std::cmp::Reverse(p.last_use()));
    Ok((out, aged))
}

/// device_pins: the companies of a person's account this device has a live M-Pin for.
pub async fn device_pins(a: &A, user_id: &str, device: &str) -> HashMap<String, MPin> {
    if device.is_empty() {
        return HashMap::new();
    }
    let Ok((pins, _)) = device_pin_list(a, device).await else { return HashMap::new() };
    pins.into_iter().filter(|p| p.user_id == user_id).map(|p| (p.tenant_id.clone(), p)).collect()
}

/// drop_pins removes a person's M-Pins (all of them, or all but those on the device keep) after their password changed.
pub async fn drop_pins(a: &A, user_id: &str, keep: &str) -> Result<(), DbError> {
    let mut f = doc! {"uid": user_id};
    if !keep.is_empty() {
        f.insert("dev", doc! {"$ne": keep});
    }
    a.db.collection("mpins").delete_many(f).await?;
    Ok(())
}

/// PinCompany is one company the sign-in page of a device offers: it has an M-Pin on this device.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PinCompany {
    id: String,
    name: String,
    main: bool,
    /// expires_at: when its M-Pin expires unless changed first.
    expires_at: Time,
}

/// pin_status: GET /auth/mpin, whether this device keeps M-Pins, whose, and the companies they open: the one the
/// account worked in last first, then the account's order.
pub async fn pin_status(a: A, c: Ctx) -> Res {
    let device = device_of(&c);
    let none = |aged: bool| ok(200, "No M-Pin on this device", &json!({"expired": aged, "set": false}));
    if device.is_empty() {
        return none(false);
    }
    let (pins, aged) = match device_pin_list(&a, &device).await {
        Ok((p, aged)) if !p.is_empty() => (p, aged),
        Ok((_, aged)) => return none(aged),
        Err(_) => return none(false),
    };
    let u = match a.db.collection("users").find_one_as::<User>(doc! {"_id": &pins[0].user_id}, FindOpts::new()).await {
        Ok(Some(u)) if u.active => u,
        _ => return none(aged),
    };
    let Ok(companies) = super::auth::firm_companies(&a, &u).await else { return none(aged) };
    let mut list: Vec<PinCompany> = companies
        .iter()
        .filter(|f| !f.private)
        .filter_map(|f| {
            let p = pins.iter().find(|p| p.user_id == u.id && p.tenant_id == f.id)?;
            Some(PinCompany { id: f.id.clone(), name: f.name.clone(), main: f.id == u.tenant_id, expires_at: p.expires_at() })
        })
        .collect();
    // The one worked in last moves to the front.
    if let Some(i) = list.iter().position(|x| x.id == u.last_firm).filter(|&i| i > 0) {
        let first = list.remove(i);
        list.insert(0, first);
    }
    if list.is_empty() {
        return none(aged);
    }
    #[derive(Serialize)]
    struct Out {
        companies: Vec<PinCompany>,
        expired: bool,
        name: String,
        set: bool,
    }
    ok(200, "This device has M-Pins", &Out { companies: list, expired: aged, name: u.name, set: true })
}

/// pin_login: POST /auth/mpin {company, mpin, nonce, sig, keep}, signs in on this device to one company with the
/// M-Pin this device keeps for it, and works there.
pub async fn pin_login(a: A, mut c: Ctx) -> Res {
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct In {
        #[serde(flatten)]
        t: PinTry,
        company: String,
        /// keep stops the deletion of an account in its lock-in, as at sign-in.
        keep: bool,
    }
    let x = match c.json::<In>() {
        Ok(x) if !x.company.is_empty() && x.company.len() <= 64 => x,
        _ => return err(400, "Pick a company and enter its 6-digit M-Pin"),
    };
    // The master console signs in with the password and its emailed code alone.
    if c.master {
        return err(404, "Not found");
    }
    let device = device_of(&c);
    let p = pin_check(&a, &mut c, &device, &x.company, "signin", &x.t, 401).await?;
    let mut u = match a.db.collection("users").find_one_as::<User>(doc! {"_id": &p.user_id}, FindOpts::new()).await {
        Ok(Some(u)) if u.active => u,
        _ => {
            let _ = a.db.collection("mpins").delete_many(doc! {"dev": &device}).await;
            return err(410, "The account of this M-Pin is no longer active. Sign in with your password.");
        }
    };
    as_user(&mut c, u.clone());
    if !firm_ids(&u).contains(&x.company) {
        drop_pin(&a, &mut c, &p, "An M-Pin of a company no longer on the account was removed").await;
        return err(404, "This company is no longer on the account. Pick another one, or sign in with your password.");
    }
    let mut company = read_company(&a, &x.company).await.map_err(|e| db_error(&e))?;
    if company.private {
        drop_pin(&a, &mut c, &p, "An M-Pin of a private company was removed").await;
        return err(423, format!("{} is private: sign in with its own password", company.name));
    }
    if x.keep && (u.delete_at.is_some() || company.delete_at.is_some()) {
        return err(423, "Sign in with your password to keep your account.");
    }
    lock_in(&a, &mut c, &mut u, &mut company, false, x.keep).await?;
    drop_old_session(&a, &c, &u.id).await;
    let home = company.id == u.tenant_id;
    new_session(&a, &mut c, u, company, home).await
}

/// forget_pin: DELETE /auth/mpin, removes every M-Pin of this device from its sign-in page, for whoever holds it.
pub async fn forget_pin(a: A, mut c: Ctx) -> Res {
    let device = device_of(&c);
    if device.is_empty() {
        return done(200, "No M-Pin on this device");
    }
    let pins: Vec<MPin> = match a.db.collection("mpins").find_as(doc! {"dev": &device}, FindOpts::new().projection(doc! {"hash": 0, "salt": 0})).await {
        Ok(p) if !p.is_empty() => p,
        Ok(_) => return done(200, "No M-Pin on this device"),
        Err(e) => return Err(db_error(&e)),
    };
    a.db.collection("mpins").delete_many(doc! {"dev": &device}).await.map_err(|e| db_error(&e))?;
    if let Ok(Some(u)) = a.db.collection("users").find_one_as::<User>(doc! {"_id": &pins[0].user_id}, FindOpts::new()).await {
        let tid = u.tenant_id.clone();
        let (id, name) = (u.id.clone(), u.name.clone());
        as_user(&mut c, u);
        let words = format!("{name} removed {} M-Pin(s) on {} from its sign-in page", pins.len(), device_name(&pins[0].agent));
        let _ = audit::change(&a, &c, "removed M-Pin", "users", &id, &words, Some(&json!({"mpin": true})), Some(&json!({"mpin": false}))).await;
        super::live::changed(&a, &tid, "devices", "");
    }
    done(200, "This device is forgotten: it signs in with the password now")
}
