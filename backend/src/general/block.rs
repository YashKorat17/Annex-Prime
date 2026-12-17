//! Device blocks. The guards give suspicious points (strike) to the browser a request came from (its device cookie)
//! and to its client (its address; the TLS fingerprint is blank behind the proxy that ends TLS): a page from another
//! site, a forged security token, someone else's IDs, a role's forbidden routes, floods past the rate limits, sign-ins
//! the risk check dropped or locked, the root console asked for by anyone else. Enough points within an hour block it:
//!
//!   - a browser for DEVICE_BLOCK_FOR, or until root lifts it, and its sessions on that browser end;
//!   - a client for CLIENT_BLOCK_FOR, except for browsers that signed in here before, so one bad device behind a
//!     shop's shared address does not lock its whole team out, while a script dropping its cookies stays out.
//!
//! Every block is kept in blocked_devices for the root console and told to the company whose session it hit. The
//! root account's main device is never blocked automatically.

use std::time::Duration;

use axum::http::HeaderMap;
use bson::doc;

use super::util::{self, hash12, now};
use super::web::{done, err, ok, Ctx, Res};
use super::A;
use crate::db::FindOpts;
use crate::kv::Op;
use crate::m::Time;
use crate::mdl::{Block, Notice, Session, User};

const STRIKE_WINDOW: Duration = Duration::from_secs(3600);
const DEVICE_STRIKES: i64 = 10;
const CLIENT_STRIKES: i64 = 20;
const DEVICE_BLOCK_FOR: i64 = 24 * 3600;
const CLIENT_BLOCK_FOR: i64 = 3600;

/// Points a guard gives, by what it saw.
pub const STRIKE_ORIGIN: i64 = 3;
pub const STRIKE_CSRF: i64 = 2;
pub const STRIKE_NOT_OWN: i64 = 1;
pub const STRIKE_ROLE: i64 = 2;
pub const STRIKE_FLOOD: i64 = 3;
pub const STRIKE_FLOOD_BIG: i64 = 10;
pub const STRIKE_DROPPED: i64 = 5;
pub const STRIKE_LOCKED: i64 = 2;
pub const STRIKE_ROOT: i64 = 5;
pub const STRIKE_ROOT_PASS: i64 = 3;
pub const STRIKE_KEY: i64 = 3;

/// Who is the request a strike is for: its address, browser and, when signed in, person and company.
#[derive(Clone, Default)]
pub struct Who {
    pub ip: String,
    pub agent: String,
    pub dev: String,
    pub user: Option<User>,
    pub tid: String,
}

impl Who {
    pub fn of_headers(ip: &str, h: &HeaderMap) -> Who {
        Who { ip: ip.to_string(), agent: h.get("user-agent").and_then(|v| v.to_str().ok()).unwrap_or("").to_string(), dev: device_of_headers(h), user: None, tid: String::new() }
    }
}

impl Ctx {
    pub fn who(&self) -> Who {
        Who {
            ip: self.ip.clone(),
            agent: self.ua().to_string(),
            dev: util::device_of(self),
            user: self.user.clone(),
            tid: self.session.as_ref().map(|s| s.tenant_id.clone()).unwrap_or_default(),
        }
    }
}

/// device_of_headers is the browser's device ID (the hash of its device cookie), blank without one.
pub fn device_of_headers(h: &HeaderMap) -> String {
    for v in h.get_all("cookie") {
        for part in v.to_str().unwrap_or("").split(';') {
            if let Some(t) = part.trim().strip_prefix("annexprime_device=") {
                if t.len() == 64 {
                    return util::sha256_hex(t);
                }
            }
        }
    }
    String::new()
}

/// client_of is the client a request came from: its address and the TLS fingerprint of its connection, which is
/// blank as TLS ends at the proxy.
pub fn client_of(ip: &str) -> String {
    hash12(&format!("{ip}|"))
}

pub fn block_key(a: &A, kind: &str, id: &str) -> String {
    format!("annexprime:{}:block:{kind}:{id}", a.cfg.database)
}
fn strike_key(a: &A, kind: &str, id: &str) -> String {
    format!("annexprime:{}:strike:{kind}:{id}", a.cfg.database)
}
fn strike_why_key(a: &A, kind: &str, id: &str) -> String {
    format!("annexprime:{}:strike-why:{kind}:{id}", a.cfg.database)
}

fn short_kind(kind: &str) -> &'static str {
    if kind == "device" {
        "dev"
    } else {
        "client"
    }
}

/// strike gives a request's browser and client points for something suspicious; enough of them blocks it. It runs
/// apart from the request, which goes on to its answer at once.
pub fn strike(a: &A, w: Who, points: i64, why: String) {
    let a = a.clone();
    tokio::spawn(async move { strike_now(&a, w, points, why).await });
}

async fn strike_now(a: &A, w: Who, points: i64, why: String) {
    let client = client_of(&w.ip);
    let line = format!("{} {why}", chrono::Utc::now().format("%H:%M"));
    let mut ops = Vec::with_capacity(8);
    if !w.dev.is_empty() {
        ops.push(Op::IncrWindow(strike_key(a, "dev", &w.dev), points, STRIKE_WINDOW));
        ops.push(Op::LPush(strike_why_key(a, "dev", &w.dev), line.clone().into_bytes()));
        ops.push(Op::LTrim(strike_why_key(a, "dev", &w.dev), 0, 9));
        ops.push(Op::Expire(strike_why_key(a, "dev", &w.dev), STRIKE_WINDOW));
    }
    let client_at = ops.len();
    ops.push(Op::IncrWindow(strike_key(a, "client", &client), points, STRIKE_WINDOW));
    ops.push(Op::LPush(strike_why_key(a, "client", &client), line.into_bytes()));
    ops.push(Op::LTrim(strike_why_key(a, "client", &client), 0, 9));
    ops.push(Op::Expire(strike_why_key(a, "client", &client), STRIKE_WINDOW));
    let vals = match a.kv.run(ops).await {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!("suspicious: counting {why:?} from {} failed: {e}", w.ip);
            return;
        }
    };
    tracing::warn!("suspicious: {why} ({points} points) from {}, {}", w.ip, util::device_name(&w.agent));
    if !w.dev.is_empty() {
        let n = vals[0].int();
        if n >= DEVICE_STRIKES {
            block(a, &w, "device", &w.dev.clone(), n).await;
            return;
        }
    }
    let n = vals[client_at].int();
    if n >= CLIENT_STRIKES {
        block(a, &w, "client", &client, n).await;
    }
}

/// block blocks a browser (kind device) or a client, keeps the block for the root console, ends the browser's sessions
/// and tells the company whose session it hit.
async fn block(a: &A, w: &Who, kind: &str, id: &str, points: i64) {
    let short = short_kind(kind);
    if kind == "device" {
        // The root account's main device stays open: root lifts blocks from it.
        if let Ok(n) = a.db.collection("users").count(doc! {"root": true, "main_dev": id}).await {
            if n > 0 {
                tracing::warn!("suspicious: the root account's main device reached {points} points; not blocked");
                return;
            }
        }
    }
    let reasons = a.kv.one(Op::LRange(strike_why_key(a, short, id), 0, 9)).await.map(|v| v.strings()).unwrap_or_default();
    let at = now();
    let until = at.add_secs(if kind == "device" { DEVICE_BLOCK_FOR } else { CLIENT_BLOCK_FOR });
    let mut b = Block {
        id: util::new_id(),
        kind: kind.into(),
        key: id.into(),
        ip: w.ip.clone(),
        device: util::device_name(&w.agent),
        reasons: reasons.clone(),
        points,
        at,
        until: Some(until),
        ..Default::default()
    };
    if let Some(u) = &w.user {
        b.user_id = u.id.clone();
        b.user = format!("{} · {}", u.name, u.email).trim().to_string();
    }
    if !w.tid.is_empty() {
        b.tenant_id = w.tid.clone();
        if let Ok(Some(d)) = a.db.collection("companies").find_one(doc! {"_id": &w.tid}, FindOpts::new().projection(doc! {"name": 1})).await {
            b.company = d.get_str("name").unwrap_or("").to_string();
        }
    }
    // Only the first call over the line blocks; the ones running alongside find it set.
    let ttl = Duration::from_millis((until.ms() - now().ms()).max(1) as u64);
    match a.kv.one(Op::SetNx(block_key(a, short, id), b.id.clone().into_bytes(), Some(ttl))).await {
        Ok(v) if v.int() == 1 => {}
        _ => return,
    }
    if let Err(e) = a.db.collection("blocked_devices").insert_one(crate::m::to_doc(&b)).await {
        tracing::warn!("suspicious: keeping the block of {} failed: {e}", b.ip);
    }
    a.hot.blocks.clear();
    let _ = a.kv.one(Op::Del(vec![strike_key(a, short, id), strike_why_key(a, short, id)])).await;
    tracing::warn!("blocked: {kind} {} ({}) at {} with {points} points: {}", b.device, b.user, b.ip, reasons.join("; "));
    if let (true, Some(u)) = (kind == "device", &w.user) {
        if let Err(e) = end_device_sessions(a, &u.id, id).await {
            tracing::warn!("blocked: ending the sessions of {} on the blocked device failed: {e}", u.id);
        }
    }
    if !b.tenant_id.is_empty() {
        let mut text = format!("A device was blocked after suspicious activity: {} at {}", b.device, b.ip);
        if let Some(u) = &w.user {
            text.push_str(&format!(", signed in as {}", u.name));
        }
        let (a2, tid) = (a.clone(), b.tenant_id.clone());
        let ip = b.ip.clone();
        tokio::spawn(async move {
            let n = Notice { kind: "security".into(), text: format!("{text}. If it was yours, report a problem from Customer care on another device."), link: "/settings?tab=devices".into(), reference: ip, ..Default::default() };
            super::events::notice(&a2, &tid, n, false).await;
        });
    }
    if let Ok(Some(root)) = root_user(a).await {
        super::live::changed(a, &root.tenant_id, "root", "");
    }
}

/// root_user is the server's one root account.
pub async fn root_user(a: &A) -> Result<Option<User>, crate::db::DbError> {
    a.db.collection("users").find_one_as(doc! {"root": true}, FindOpts::new().projection(doc! {"pwd_h": 0})).await
}

/// sessions_of reads a person's live sessions by their keys, dropping the ended ones from their list.
pub async fn sessions_of(a: &A, user_id: &str) -> anyhow::Result<Vec<(String, Session)>> {
    let keys = a.kv.one(Op::SMembers(util::user_sessions_key(user_id))).await?.strings();
    if keys.is_empty() {
        return Ok(Vec::new());
    }
    let vals = a.kv.run(keys.iter().map(|k| Op::Get(k.clone())).collect()).await?;
    let (mut live, mut ended) = (Vec::new(), Vec::new());
    for (k, v) in keys.into_iter().zip(vals) {
        match v.bytes().and_then(|raw| crate::db::mode::with_json(|| serde_json::from_slice::<Session>(&raw)).ok()) {
            Some(s) => live.push((k, s)),
            None => ended.push(k),
        }
    }
    if !ended.is_empty() {
        let _ = a.kv.one(Op::SRem(util::user_sessions_key(user_id), ended)).await;
    }
    Ok(live)
}

/// end_device_sessions signs a person out on one browser.
pub async fn end_device_sessions(a: &A, user_id: &str, device: &str) -> anyhow::Result<()> {
    let keys: Vec<String> = sessions_of(a, user_id).await?.into_iter().filter(|(_, s)| s.device == device).map(|(k, _)| k).collect();
    if keys.is_empty() {
        return Ok(());
    }
    for k in &keys {
        a.hot.sessions.forget(k);
        a.old.auth.hot_sessions.remove(k);
    }
    a.kv.run(vec![Op::Del(keys.clone()), Op::SRem(util::user_sessions_key(user_id), keys)]).await?;
    Ok(())
}

/// load_blocks puts the blocks still running back in Redis at start-up, as a server without a Redis of its own
/// forgets them on every start.
pub async fn load_blocks(a: &A) {
    let t = now();
    let rows: Vec<Block> = match a.db.collection("blocked_devices").find_as(doc! {"lift_at": null, "$or": [{"until": null}, {"until": {"$gt": t.bson()}}]}, FindOpts::new()).await {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!("blocks: reading them failed: {e}");
            return;
        }
    };
    for b in &rows {
        let ttl = match b.until {
            Some(u) if u.ms() <= t.ms() => continue,
            Some(u) => Some(Duration::from_millis((u.ms() - t.ms()) as u64)),
            None => None,
        };
        let _ = a.kv.one(Op::Set(block_key(a, short_kind(&b.kind), &b.key), b.id.clone().into_bytes(), ttl)).await;
    }
    if !rows.is_empty() {
        tracing::info!("blocks: {} running", rows.len());
    }
}

fn running(b: &Block, t: Time) -> bool {
    b.lifted_at.is_none() && b.until.is_none_or(|u| u.ms() > t.ms())
}

/// list_blocks: GET /root/blocks, the blocks still running first, then the last ones that ended.
pub async fn list_blocks(a: A, _c: Ctx) -> Res {
    let rows: Vec<Block> = a.db.collection("blocked_devices").find_as(doc! {}, FindOpts::new().sort(doc! {"at": -1}).limit(300)).await?;
    let t = now();
    let n = rows.iter().filter(|b| running(b, t)).count();
    ok(
        200,
        &format!("{n} blocks running"),
        &serde_json::json!({"blocks": crate::m::json(&rows), "deviceStrikes": DEVICE_STRIKES, "clientStrikes": CLIENT_STRIKES, "deviceHours": DEVICE_BLOCK_FOR / 3600, "clientHours": CLIENT_BLOCK_FOR / 3600}),
    )
}

async fn find_block(a: &A, c: &Ctx) -> Result<Block, axum::response::Response> {
    match a.db.collection("blocked_devices").find_one_as::<Block>(doc! {"_id": c.param("id")}, FindOpts::new()).await? {
        Some(b) => Ok(b),
        None => err(404, "No such block"),
    }
}

/// lift_block: DELETE /root/blocks/:id lets the browser or client in again, its points cleared.
pub async fn lift_block(a: A, c: Ctx) -> Res {
    let b = find_block(&a, &c).await?;
    let short = short_kind(&b.kind);
    a.db.collection("blocked_devices").update_one(doc! {"_id": &b.id}, doc! {"$set": {"lift_at": now().bson(), "lift_by": &c.actor().name}}).await?;
    // Only the block this is: a newer one on the same browser stays.
    let _ = a.kv.run(vec![Op::Release(block_key(&a, short, &b.key), b.id.clone().into_bytes()), Op::Del(vec![strike_key(&a, short, &b.key), strike_why_key(&a, short, &b.key)])]).await;
    a.hot.blocks.clear();
    let detail = format!("{} at {}", b.device, b.ip);
    if let Err(e) = super::audit::change(&a, &c, "lifted device block", "blocked_devices", &b.id, &detail, Some(&serde_json::json!({"blocked": true})), Some(&serde_json::json!({"blocked": false}))).await {
        tracing::warn!("activity log for block {} failed: {e}", b.id);
    }
    done(200, &format!("{detail} can sign in again"))
}

/// keep_block: PATCH /root/blocks/:id {forGood: true} keeps a running block until root lifts it.
pub async fn keep_block(a: A, c: Ctx) -> Res {
    #[derive(serde::Deserialize, Default)]
    #[serde(default, rename_all = "camelCase")]
    struct In {
        for_good: bool,
    }
    let good = c.json::<In>().map(|x| x.for_good).unwrap_or(false);
    if !good {
        return err(400, "Say forGood to keep the block until you lift it");
    }
    let b = find_block(&a, &c).await?;
    if !running(&b, now()) {
        return err(409, "This block has ended; it cannot be kept");
    }
    let short = short_kind(&b.kind);
    a.db.collection("blocked_devices").update_one(doc! {"_id": &b.id}, doc! {"$unset": {"until": ""}}).await?;
    if a.kv.one(Op::Set(block_key(&a, short, &b.key), b.id.clone().into_bytes(), None)).await.is_err() {
        return err(503, "Could not keep the block; try again");
    }
    let detail = format!("{} at {}", b.device, b.ip);
    let until = b.until.map(|u| serde_json::Value::String(u.rfc3339())).unwrap_or(serde_json::Value::Null);
    if let Err(e) = super::audit::change(&a, &c, "kept device block", "blocked_devices", &b.id, &detail, Some(&serde_json::json!({"until": until})), Some(&serde_json::json!({"until": "lifted by root"}))).await {
        tracing::warn!("activity log for block {} failed: {e}", b.id);
    }
    done(200, &format!("{detail} stays blocked until you lift it"))
}
