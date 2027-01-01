//! The root console (/api/root/*): the root account's view of the whole server. Every user of every company,
//! subscription plans and who is on which, free access, suspending an account, problem reports from every company,
//! every company's data (read only), its activity, usage and the kept activity logs. The guards decide who opens it
//! (guard.rs: root_only, root_unlocked and the root rate limit), never the app; every change is in the root company's
//! activity log with the address it came from.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use axum::http::header;
use axum::response::Response;
use bson::{doc, Bson, Document};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::auth::day_label;
use super::block::{self, sessions_of};
use super::events::notice;
use super::files::serve_content;
use super::guard::{root_unlock_for, root_until, with_hash, KINDS, ROOT_UNLOCK_IDLE};
use super::plans::{access_changed, access_from, default_plan, forget_all_access, known_feature, Access, FEATURES};
use super::shelf::shelf_of;
use super::site::{features_json, read_plans};
use super::storage::erase;
use super::store::{col, find_records, read_company, text_filter, with_names};
use super::util::{account_password, device_name, firm_ids, ist_start, new_id, now, short_text, spawn, valid_day};
use super::web::{biz, db_error, done, fail, ok, reply, Ctx, Res, E};
use super::{audit, live, A};
use crate::db::{DbError, FindAndModify, FindOpts};
use crate::kv::Op;
use crate::m::{from_doc, json as api_json, to_bson, to_doc, Time};
use crate::mdl::{Audit, Company, Notice, Plan, Subscription, Suspension, TicketMessage, User, NOTICE_ACCOUNT, NOTICE_PROBLEM};
use crate::model;
use crate::models::{is_false, is_zero_i64};

/// MAX_FIRMS is how many companies an account may run.
const MAX_FIRMS: i64 = 5;
/// MAX_TICKET_MESSAGES is how many messages one problem report holds.
const MAX_TICKET_MESSAGES: usize = 100;

// ----- the lock -----

/// root_lock_state: GET /root/unlock, whether this session has the console open, and until when.
pub async fn root_lock_state(a: A, c: Ctx) -> Res {
    let until = root_until(&a, &c).await;
    if until == 0 || now().ms() / 1000 > until {
        return ok(200, "Locked", &json!({"unlocked": false}));
    }
    ok(200, "Open", &json!({"unlocked": true, "until": api_json(&Time::from_ms(until * 1000))}))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct PasswordIn {
    password: String,
}

/// unlock_root: POST /root/unlock {password} opens the console for this session.
pub async fn unlock_root(a: A, c: Ctx) -> Res {
    let u = c.actor().clone();
    let given = c.json::<PasswordIn>().ok();
    let right = match given {
        Some(i) => account_password(&with_hash(&a, u.clone()).await, &i.password),
        None => false,
    };
    if !right {
        block::strike(&a, c.who(), block::STRIKE_ROOT_PASS, "a wrong password for the root console".into());
        if let Err(e) = audit::change(&a, &c, "root console refused", "users", &u.id, "A wrong password for the root console", None, None).await {
            tracing::warn!("activity log: {e}");
        }
        return Err(fail(422, "Your password is not right"));
    }
    let t = now();
    let key = root_unlock_for(&a, &c.session_key);
    if a.kv.one(Op::Set(key, (t.ms() / 1000).to_string().into_bytes(), Some(ROOT_UNLOCK_IDLE))).await.is_err() {
        return Err(fail(503, "Could not open the root console; try again"));
    }
    let detail = format!("{} opened the root console on {}", u.name, device_name(c.ua()));
    if let Err(e) = audit::change(&a, &c, "opened root console", "users", &u.id, &detail, None, None).await {
        tracing::warn!("activity log: {e}");
    }
    let until = Time::from_ms(t.ms() + ROOT_UNLOCK_IDLE.as_millis() as i64);
    ok(200, "Root console open", &json!({"unlocked": true, "until": api_json(&until)}))
}

/// lock_root: DELETE /root/unlock closes the console on this session.
pub async fn lock_root(a: A, c: Ctx) -> Res {
    let _ = a.kv.one(Op::Del(vec![root_unlock_for(&a, &c.session_key)])).await;
    ok(200, "Root console locked", &json!({"unlocked": false}))
}

// ----- accounts -----

/// RootAccount is one account as the root console lists it: its owner, its companies, its team and its plan.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RootAccount {
    /// The owner's user ID.
    id: String,
    name: String,
    email: String,
    username: String,
    #[serde(skip_serializing_if = "is_false")]
    root: bool,
    /// Root let the owner use every model of AI insights (ai_access).
    #[serde(skip_serializing_if = "is_false")]
    ai_full: bool,
    /// Root let the owner see live rates (live_rate_access).
    #[serde(skip_serializing_if = "is_false")]
    live_rate: bool,
    #[serde(skip_serializing_if = "is_zero_i64")]
    storage_mb: i64,
    active: bool,
    created_at: Time,
    #[serde(skip_serializing_if = "Option::is_none")]
    delete_at: Option<Time>,
    companies: Vec<RootCompany>,
    team: Vec<RootMember>,
    #[serde(skip_serializing_if = "Option::is_none")]
    subscription: Option<Subscription>,
    access: Access,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RootCompany {
    id: String,
    name: String,
    slug: String,
    gstin: String,
    /// Root checked that the GSTIN is theirs (verify_gstin); gstin_others counts the other companies that give it.
    #[serde(skip_serializing_if = "is_false")]
    gstin_verified: bool,
    gstin_others: usize,
    city: String,
    state: String,
    main: bool,
    created_at: Time,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RootMember {
    id: String,
    #[serde(skip_serializing_if = "is_false")]
    ai_full: bool,
    #[serde(skip_serializing_if = "is_false")]
    live_rate: bool,
    name: String,
    email: String,
    username: String,
    role: String,
    active: bool,
    company: String,
    created_at: Time,
}

/// live_subscription is the filter of subscriptions that have not ended.
fn live_subscription(t: Time) -> Document {
    doc! {"$or": [{"to": Bson::Null}, {"to": {"$gt": t.bson()}}]}
}

/// root_accounts: GET /root/accounts?q=&filter=&limit=&offset=, every account on the server, newest first. q finds an
/// account by its owner, a company (name, company ID, GSTIN) or a team member; filter is subscribed, free, ended, none,
/// default or suspended.
pub async fn root_accounts(a: A, c: Ctx) -> Res {
    let Some(limit) = c.query_or("limit", "50").parse::<usize>().ok().filter(|l| (1..=500).contains(l)) else { return Err(fail(400, "Limit must be 1–500")) };
    let Ok(offset) = c.query_or("offset", "0").parse::<usize>() else { return Err(fail(400, "Offset must be 0 or more")) };
    let filter = c.query("filter");
    if !["", "subscribed", "free", "ended", "none", "default", "suspended"].contains(&filter) {
        return Err(fail(400, "Filter is subscribed, free, ended, none, default or suspended"));
    }
    let mut accounts = read_accounts(&a).await?;
    let q = c.query("q").trim().to_lowercase();
    let t = now().ms();
    accounts.retain(|x| {
        if !q.is_empty() && !account_text(x).contains(&q) {
            return false;
        }
        let live = x.subscription.is_some() && x.access.source == "subscription";
        match filter {
            "subscribed" => live,
            "free" => live && x.subscription.as_ref().is_some_and(|s| s.free),
            "ended" => x.subscription.as_ref().and_then(|s| s.ends_at).is_some_and(|e| e.ms() <= t),
            "none" => x.subscription.is_none() && !x.root,
            "default" => x.access.source == "default" || x.access.source == "open",
            "suspended" => !x.access.suspended.is_empty(),
            _ => true,
        }
    });
    let total = accounts.len();
    let page: Vec<RootAccount> = accounts.into_iter().skip(offset).take(limit).collect();
    reply(200, &json!({"message": format!("{total} accounts"), "data": api_json(&page), "total": total}))
}

/// account_text is what q finds an account by, in lower case.
fn account_text(x: &RootAccount) -> String {
    let mut parts = vec![x.name.as_str(), &x.email, &x.username];
    for co in &x.companies {
        parts.extend([co.name.as_str(), &co.slug, &co.gstin, &co.city]);
    }
    for m in &x.team {
        parts.extend([m.name.as_str(), &m.email, &m.username]);
    }
    parts.join(" ").to_lowercase()
}

/// read_accounts reads every account with its companies, team, subscription and access, newest first.
async fn read_accounts(a: &A) -> Result<Vec<RootAccount>, DbError> {
    let users: Vec<User> = a.db.collection("users").find_as(doc! {}, FindOpts::new().projection(doc! {"pwd_h": 0}).limit(20000)).await?;
    let fields = doc! {"name": 1, "slug": 1, "gstin": 1, "gstin_ok": 1, "city": 1, "state": 1, "own": 1, "c_at": 1};
    let companies: Vec<Company> = a.db.collection("companies").find_as(doc! {}, FindOpts::new().projection(fields).limit(20000)).await?;
    let subs: Vec<Subscription> = a.db.collection("subscriptions").find_as(doc! {}, FindOpts::new()).await?;
    let plans = read_plans(a).await?;
    let mut giving: HashMap<&str, usize> = HashMap::new();
    for co in companies.iter().filter(|co| !co.gstin.is_empty()) {
        *giving.entry(co.gstin.as_str()).or_default() += 1;
    }
    let by_company: HashMap<&str, &Company> = companies.iter().map(|co| (co.id.as_str(), co)).collect();
    let by_sub: HashMap<&str, &Subscription> = subs.iter().map(|s| (s.id.as_str(), s)).collect();
    let by_plan: HashMap<&str, &Plan> = plans.iter().map(|p| (p.id.as_str(), p)).collect();
    let dflt = plans.iter().find(|p| p.default);
    let mut team: HashMap<&str, Vec<&User>> = HashMap::new();
    for u in users.iter().filter(|u| u.role != "owner") {
        team.entry(u.tenant_id.as_str()).or_default().push(u);
    }
    let t = now();
    let mut out = Vec::new();
    for o in users.iter().filter(|u| u.role == "owner") {
        let sub = by_sub.get(o.id.as_str()).copied();
        let plan = sub.and_then(|s| by_plan.get(s.plan.as_str()).copied());
        let mut x = RootAccount {
            id: o.id.clone(),
            name: o.name.clone(),
            email: o.email.clone(),
            username: o.username.clone(),
            root: o.root,
            ai_full: o.ai_full,
            live_rate: o.live_rate,
            storage_mb: o.storage_mb,
            active: o.active,
            created_at: o.created_at,
            delete_at: o.delete_at,
            companies: Vec::new(),
            team: Vec::new(),
            subscription: sub.cloned(),
            access: access_from(o, sub, plan, dflt, t),
        };
        for tid in firm_ids(o) {
            let Some(co) = by_company.get(tid.as_str()) else { continue };
            x.companies.push(RootCompany {
                id: co.id.clone(),
                name: co.name.clone(),
                slug: co.slug.clone(),
                gstin: co.gstin.clone(),
                gstin_verified: co.gstin_verified,
                gstin_others: giving.get(co.gstin.as_str()).map_or(0, |n| n - 1),
                city: co.city.clone(),
                state: co.state.clone(),
                main: tid == o.tenant_id,
                created_at: co.created_at,
            });
            for m in team.get(tid.as_str()).into_iter().flatten() {
                x.team.push(RootMember {
                    id: m.id.clone(),
                    ai_full: m.ai_full,
                    live_rate: m.live_rate,
                    name: m.name.clone(),
                    email: m.email.clone(),
                    username: m.username.clone(),
                    role: super::roles::label(&m.role).into(),
                    active: m.active,
                    company: co.name.clone(),
                    created_at: m.created_at,
                });
            }
        }
        out.push(x);
    }
    out.sort_by_key(|p| std::cmp::Reverse(p.created_at.ms()));
    Ok(out)
}

/// root_overview: GET /root/overview, the server in numbers.
pub async fn root_overview(a: A, _c: Ctx) -> Res {
    let t = now();
    let live = live_subscription(t);
    let mut free = live.clone();
    free.insert("free", true);
    let checks: [(&str, &str, Document); 11] = [
        ("accounts", "users", doc! {"role": "owner"}),
        ("users", "users", doc! {}),
        ("activeUsers", "users", doc! {"active": true}),
        ("companies", "companies", doc! {}),
        ("plans", "plans", doc! {}),
        ("subscriptions", "subscriptions", live),
        ("free", "subscriptions", free),
        ("ended", "subscriptions", doc! {"to": {"$lte": t.bson()}}),
        ("suspended", "users", doc! {"susp": {"$exists": true}}),
        ("problems", "problems", doc! {"status": {"$ne": "resolved"}}),
        ("blocks", "blocked_devices", doc! {"lift_at": Bson::Null, "$or": [{"until": Bson::Null}, {"until": {"$gt": t.bson()}}]}),
    ];
    let mut counts = serde_json::Map::new();
    for (name, coll, filter) in checks {
        counts.insert(name.into(), json!(a.db.collection(coll).count(filter).await?));
    }
    let dflt = default_plan(&a).await?;
    counts.insert("defaultPlan".into(), json!(dflt.map(|p| p.name).unwrap_or_default()));
    ok(200, "AnnexOne", &counts)
}

/// root_account reads the owner a root console route names; root itself, and team members, are no account.
async fn root_account(a: &A, c: &Ctx) -> Result<User, Response> {
    let found = a.db.collection("users").find_one_as::<User>(doc! {"_id": c.param("id"), "role": "owner"}, FindOpts::new().projection(doc! {"pwd_h": 0})).await;
    match found {
        Ok(Some(u)) if u.root => Err(fail(409, "The root account has every feature, and cannot be suspended")),
        Ok(Some(u)) => Ok(u),
        Ok(None) => Err(fail(404, "No such account")),
        Err(e) => Err(db_error(&e)),
    }
}

/// last_day reads YYYY-MM-DD as the end of that day in India.
fn last_day(day: &str) -> Option<Time> {
    if !valid_day(day) {
        return None;
    }
    ist_start(day).map(|t| Time::from_ms(t.ms() + 86_400_000))
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct SubscriptionIn {
    plan_id: String,
    full: bool,
    free: bool,
    ends_at: String,
    note: String,
}

/// give_subscription: PUT /root/accounts/:id/subscription {planId | full, free, endsAt (YYYY-MM-DD, the last day;
/// blank: no end), note} puts an account on a plan, or gives it full access, paid or free of charge.
pub async fn give_subscription(a: A, c: Ctx) -> Res {
    let i: SubscriptionIn = c.bind("Invalid subscription")?;
    let owner = root_account(&a, &c).await?;
    let t = now();
    let mut sub = Subscription { id: owner.id.clone(), full: i.full, free: i.free, from: t, note: short_text(&i.note, 300), by: c.actor().name.clone(), at: t, ..Default::default() };
    let mut name = "Full access".to_string();
    if !i.full {
        let Some(p) = a.db.collection("plans").find_one_as::<Plan>(doc! {"_id": &i.plan_id}, FindOpts::new()).await? else {
            return Err(fail(400, "Choose a plan, or full access"));
        };
        if !p.active {
            return Err(fail(409, format!("{} is turned off; turn it on in Plans to give it", p.name)));
        }
        (sub.plan, name) = (p.id, p.name);
    }
    if !i.ends_at.is_empty() {
        let latest = t.chrono().checked_add_months(chrono::Months::new(360)).map(|d| d.timestamp_millis()).unwrap_or(i64::MAX);
        match last_day(&i.ends_at) {
            Some(end) if end.ms() > t.ms() && end.ms() <= latest => sub.ends_at = Some(end),
            _ => return Err(fail(400, "The last day is a date from today, up to 30 years ahead, or blank for no end")),
        }
    }
    let before = a.db.collection("subscriptions").find_one_as::<Subscription>(doc! {"_id": &owner.id}, FindOpts::new()).await.ok().flatten();
    if let Some(old) = &before {
        // The same plan given again keeps when it started.
        if old.plan == sub.plan && old.full == sub.full {
            sub.from = old.from;
        }
    }
    let (ar, cr, sr, or, br) = (&a, &c, &sub, &owner, &before);
    let detail = format!("{} · {name}", owner.name);
    let dr = &detail;
    audit::tx(&a, || async move {
        ar.db.collection("subscriptions").replace_one(doc! {"_id": &or.id}, to_doc(sr), true).await?;
        audit::change(ar, cr, "gave subscription", "subscriptions", &or.id, dr, br.as_ref().map(audit::snap).as_ref(), Some(&audit::snap(sr))).await
    })
    .await?;
    access_changed(&a, &owner.id).await;
    let mut text = format!("AnnexOne put your account on {name}");
    if sub.free {
        text += ", free of charge";
    }
    if let Some(end) = sub.ends_at {
        text += &format!(", until {}", day_label(Time::from_ms(end.ms() - 1000)));
    }
    notice(&a, &owner.tenant_id, Notice { kind: NOTICE_ACCOUNT.into(), text, link: "/settings?tab=account".into(), from: "AnnexOne".into(), ..Default::default() }, false).await;
    ok(200, &format!("{} is on {name}", owner.name), &sub)
}

/// end_subscription: DELETE /root/accounts/:id/subscription ends an account's subscription now: it goes to the default
/// plan.
pub async fn end_subscription(a: A, c: Ctx) -> Res {
    let owner = root_account(&a, &c).await?;
    let Some(old) = a.db.collection("subscriptions").find_one_as::<Subscription>(doc! {"_id": &owner.id}, FindOpts::new()).await? else {
        return Err(fail(404, format!("{} has no subscription", owner.name)));
    };
    let (ar, cr, or, old_r) = (&a, &c, &owner, &old);
    audit::tx(&a, || async move {
        ar.db.collection("subscriptions").delete_one(doc! {"_id": &or.id}).await?;
        audit::change(ar, cr, "ended subscription", "subscriptions", &or.id, &or.name, Some(&audit::snap(old_r)), None).await
    })
    .await?;
    access_changed(&a, &owner.id).await;
    let n = Notice { kind: NOTICE_ACCOUNT.into(), text: "AnnexOne ended your account's subscription".into(), link: "/settings?tab=account".into(), from: "AnnexOne".into(), ..Default::default() };
    notice(&a, &owner.tenant_id, n, false).await;
    done(200, &format!("{}'s subscription ended", owner.name))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct SuspendIn {
    suspend: bool,
    reason: String,
}

/// suspend_account: POST /root/accounts/:id/suspend {suspend, reason} stops an account (every company, the whole team)
/// or lets it work again. A suspended account signs in only to read why and report a problem.
pub async fn suspend_account(a: A, c: Ctx) -> Res {
    let mut i: SuspendIn = c.bind("Invalid request")?;
    i.reason = short_text(&i.reason, 200);
    if i.suspend && i.reason.len() < 3 {
        return Err(fail(400, "Say why, in 3–200 characters: the account reads it"));
    }
    let owner = root_account(&a, &c).await?;
    let (update, action) = if i.suspend {
        let s = Suspension { at: now(), why: i.reason.clone(), by: c.actor().name.clone() };
        (doc! {"$set": {"susp": to_bson(&s)}}, "suspended account")
    } else {
        (doc! {"$unset": {"susp": ""}}, "resumed account")
    };
    let detail = if i.suspend { format!("{} · {}", owner.name, i.reason) } else { owner.name.clone() };
    let (before, after) = (json!({"suspended": owner.suspended.is_some()}), json!({"suspended": i.suspend, "reason": i.reason}));
    let (ar, cr, or, ur, dr, bf, af) = (&a, &c, &owner, &update, &detail, &before, &after);
    audit::tx(&a, || async move {
        ar.db.collection("users").update_one(doc! {"_id": &or.id}, ur.clone()).await?;
        audit::change(ar, cr, action, "users", &or.id, dr, Some(bf), Some(af)).await
    })
    .await?;
    a.forget_user(&[&owner.id]).await;
    access_changed(&a, &owner.id).await;
    if i.suspend {
        // Every person of the account signs in again, to the page that says why.
        if let Ok(ids) = a.db.collection("users").distinct("_id", doc! {"tid": {"$in": firm_ids(&owner)}}).await {
            let mut ids: Vec<String> = ids.iter().filter_map(|v| v.as_str().map(str::to_string)).collect();
            ids.push(owner.id.clone());
            for id in ids {
                if let Err(e) = super::auth::end_sessions(&a, &id, "").await {
                    tracing::warn!("suspend: signing out {id} failed: {e}");
                }
            }
        }
        return done(200, &format!("{}'s account is suspended", owner.name));
    }
    let n = Notice { kind: NOTICE_ACCOUNT.into(), text: "AnnexOne lifted the suspension of your account".into(), link: "/".into(), from: "AnnexOne".into(), ..Default::default() };
    notice(&a, &owner.tenant_id, n, false).await;
    done(200, &format!("{}'s account works again", owner.name))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct OnIn {
    on: bool,
}

/// PersonFlag is a root-controlled capability of one person: its stored and API names, and the words for it.
struct PersonFlag {
    stored: &'static str,
    api: &'static str,
    root_words: &'static str,
    on_action: &'static str,
    off_action: &'static str,
    on_words: &'static str,
    off_words: &'static str,
}

/// toggle_person_flag sets or clears a root-controlled capability of one person (ai_full or live_rate).
async fn toggle_person_flag(a: A, c: Ctx, f: PersonFlag) -> Res {
    let i: OnIn = c.bind("Invalid request")?;
    let fields = doc! {"name": 1, "tid": 1, "firms": 1, "root": 1, f.stored: 1};
    let u = match a.db.collection("users").find_one_as::<User>(doc! {"_id": c.param("id")}, FindOpts::new().projection(fields)).await {
        Ok(Some(u)) => u,
        Ok(None) => return Err(fail(404, "No such person")),
        Err(e) => return Err(db_error(&e)),
    };
    if u.root {
        return Err(fail(409, f.root_words));
    }
    let was = if f.stored == "live_rate" { u.live_rate } else { u.ai_full };
    let (update, action) = if i.on { (doc! {"$set": {f.stored: true}}, f.on_action) } else { (doc! {"$unset": {f.stored: ""}}, f.off_action) };
    let (before, after) = (json!({f.api: was}), json!({f.api: i.on}));
    let (ar, cr, uu, ur, bf, af) = (&a, &c, &u, &update, &before, &after);
    audit::tx(&a, || async move {
        ar.db.collection("users").update_one(doc! {"_id": &uu.id}, ur.clone()).await?;
        audit::change(ar, cr, action, "users", &uu.id, &uu.name, Some(bf), Some(af)).await
    })
    .await?;
    a.forget_user(&[&u.id]).await;
    // Open pages of the person's companies read who they are again.
    for tid in firm_ids(&u) {
        live::changed(&a, &tid, "access", "");
    }
    done(200, &format!("{} {}", u.name, if i.on { f.on_words } else { f.off_words }))
}

/// live_rate_access: POST /root/people/:id/live-rate {on} lets one person see live rates (MCX and live bullion feeds),
/// or takes it back. The root account always sees live rates without needing permission.
pub async fn live_rate_access(a: A, c: Ctx) -> Res {
    let f = PersonFlag {
        stored: "live_rate",
        api: "liveRate",
        root_words: "The root account always has live rate access",
        on_action: "gave live rates",
        off_action: "took back live rates",
        on_words: "can now view live rates",
        off_words: "no longer has live rate access",
    };
    toggle_person_flag(a, c, f).await
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct StorageIn {
    storage_mb: i64,
}

/// set_storage_limit: PATCH /root/accounts/:id/storage {storageMb} sets an account's storage limit in MB (-1:
/// unlimited, 0: use plan or default 200 MB). Root accounts always have unlimited storage.
pub async fn set_storage_limit(a: A, c: Ctx) -> Res {
    let i: StorageIn = c.bind("Invalid storage limit")?;
    if !(-1..=1_048_576).contains(&i.storage_mb) {
        return Err(fail(400, "Storage limit must be -1 (unlimited), 0 (plan default), or 1–1048576 MB"));
    }
    let u = root_account(&a, &c).await?;
    let update = if i.storage_mb == 0 { doc! {"$unset": {"st_mb": ""}} } else { doc! {"$set": {"st_mb": i.storage_mb}} };
    let (before, after) = (json!({"storageMb": u.storage_mb}), json!({"storageMb": i.storage_mb}));
    let (ar, cr, uu, ur, bf, af) = (&a, &c, &u, &update, &before, &after);
    audit::tx(&a, || async move {
        ar.db.collection("users").update_one(doc! {"_id": &uu.id}, ur.clone()).await?;
        audit::change(ar, cr, "set storage limit", "users", &uu.id, &uu.name, Some(bf), Some(af)).await
    })
    .await?;
    a.forget_user(&[&u.id]).await;
    for tid in firm_ids(&u) {
        live::changed(&a, &tid, "access", "");
    }
    let words = match i.storage_mb {
        n if n < 0 => format!("{} given unlimited storage", u.name),
        0 => format!("{} storage limit set to plan/default (200 MB)", u.name),
        n => format!("{} storage limit set to {n} MB", u.name),
    };
    ok(200, &words, &json!({"storageMb": i.storage_mb}))
}

// ----- plans -----

/// list_plans: GET /root/plans, every plan with how many accounts are on it now, and the features a plan can open.
pub async fn list_plans(a: A, _c: Ctx) -> Res {
    let plans = read_plans(&a).await?;
    let mut filter = live_subscription(now());
    filter.insert("plan", doc! {"$gt": ""});
    let subs = a.db.collection("subscriptions").find(filter, FindOpts::new().projection(doc! {"plan": 1})).await?;
    let mut on: BTreeMap<String, i64> = BTreeMap::new();
    for s in subs {
        *on.entry(s.get_str("plan").unwrap_or_default().to_string()).or_insert(0) += 1;
    }
    ok(200, &format!("{} plans", plans.len()), &json!({"plans": api_json(&plans), "accounts": on, "features": features_json(), "maxCompanies": MAX_FIRMS}))
}

/// clean_plan tidies and checks a plan; the words say what to fix.
fn clean_plan(p: &mut Plan) -> Option<String> {
    p.name = p.name.split_whitespace().collect::<Vec<_>>().join(" ");
    p.about = p.about.trim().to_string();
    if let Some(f) = p.features.iter().find(|f| !known_feature(f)) {
        return Some(format!("Unknown feature {}", short_text(f, 30)));
    }
    p.features = FEATURES.iter().filter(|f| p.features.iter().any(|x| x == f.0)).map(|f| f.0.to_string()).collect();
    let n = p.name.chars().count();
    let words = if !(2..=60).contains(&n) {
        "A plan's name is 2–60 characters".to_string()
    } else if p.about.len() > 300 {
        "Its description is up to 300 characters".into()
    } else if !(0..=10_000_000_000).contains(&p.price_paise) {
        "The price is ₹0 to ₹10 crore".into()
    } else if !(0..=3660).contains(&p.days) {
        "A plan runs 1–3,660 days, or 0 for no end".into()
    } else if !(0..=1000).contains(&p.max_users) {
        "Team members are 0 (any number) to 1,000".into()
    } else if !(0..=MAX_FIRMS).contains(&p.max_firms) {
        format!("Companies are 0 (up to {MAX_FIRMS}) to {MAX_FIRMS}")
    } else if p.default && !p.active {
        "The default plan must be on".into()
    } else {
        return None;
    };
    Some(words)
}

/// save_plan: POST /root/plans makes a plan, PATCH /root/plans/:id changes one. Marking it default takes that from the
/// plan that had it.
pub async fn save_plan(a: A, c: Ctx) -> Res {
    let mut p: Plan = c.bind("Invalid plan")?;
    if let Some(words) = clean_plan(&mut p) {
        return Err(fail(400, words));
    }
    let t = now();
    let plans = read_plans(&a).await?;
    let id = c.param("id");
    let before = if id.is_empty() {
        (p.id, p.created_at) = (new_id(), t);
        None
    } else {
        let Some(b) = plans.iter().find(|x| x.id == id) else { return Err(fail(404, "No such plan")) };
        (p.id, p.created_at) = (id.to_string(), b.created_at);
        Some(b.clone())
    };
    p.updated_at = t;
    let lower = p.name.to_lowercase();
    if plans.iter().any(|x| x.id != p.id && x.name.to_lowercase() == lower) {
        return Err(fail(409, format!("Another plan is called {}", p.name)));
    }
    let action = if before.is_some() { "updated plan" } else { "created plan" };
    let (ar, cr, pr, br) = (&a, &c, &p, &before);
    audit::tx(&a, || async move {
        if pr.default {
            ar.db.collection("plans").update_many(doc! {"dflt": true, "_id": {"$ne": &pr.id}}, doc! {"$unset": {"dflt": ""}}).await?;
        }
        ar.db.collection("plans").replace_one(doc! {"_id": &pr.id}, to_doc(pr), true).await?;
        audit::change(ar, cr, action, "plans", &pr.id, &pr.name, br.as_ref().map(audit::snap).as_ref(), Some(&audit::snap(pr))).await
    })
    .await?;
    forget_all_access(&a).await;
    ok(if before.is_some() { 200 } else { 201 }, &format!("{} saved", p.name), &p)
}

/// delete_plan: DELETE /root/plans/:id, only while no live subscription is on it (an ended one goes to the default).
pub async fn delete_plan(a: A, c: Ctx) -> Res {
    let Some(p) = a.db.collection("plans").find_one_as::<Plan>(doc! {"_id": c.param("id")}, FindOpts::new()).await? else {
        return Err(fail(404, "No such plan"));
    };
    let mut filter = live_subscription(now());
    filter.insert("plan", &p.id);
    let n = a.db.collection("subscriptions").count(filter).await?;
    if n > 0 {
        let are = if n == 1 { " is" } else { "s are" };
        return Err(fail(409, format!("{n} account{are} on {}. Move them to another plan first, or turn it off so nobody new gets it.", p.name)));
    }
    let (ar, cr, pr) = (&a, &c, &p);
    audit::tx(&a, || async move {
        ar.db.collection("plans").delete_one(doc! {"_id": &pr.id}).await?;
        audit::change(ar, cr, "deleted plan", "plans", &pr.id, &pr.name, Some(&audit::snap(pr)), None).await
    })
    .await?;
    forget_all_access(&a).await;
    done(200, &format!("{} deleted", p.name))
}

// ----- problem reports -----

model! {
    /// Problem is one report to AnnexOne, from anyone signed in; the root account answers it here.
    pub struct Problem {
        id: String => "_id" o, "id";
        tenant_id: String => "tid" o, "-";
        code: String => "code" o, "code";
        topic: String => "topic" o, "topic";
        /// open, working or resolved.
        status: String => "status" o, "status";
        user_id: String => "uid" o, "-";
        by: String => "by" o, "by";
        email: String => "email" o, "email";
        company: String => "co" o, "company";
        slug: String => "slug" o, "slug";
        page: String => "page" o, "page";
        device: String => "dev_n" o, "device";
        version: String => "ver" o, "version";
        messages: Vec<TicketMessage> => "msgs" o, "messages";
        created_at: Time => "c_at" o, "createdAt";
        updated_at: Time => "u_at" o, "updatedAt";
    }
}

/// root_problems: GET /root/problems?status=&q=, every company's reports, those waiting first.
pub async fn root_problems(a: A, c: Ctx) -> Res {
    let filter = match c.query("status") {
        "" => doc! {},
        "waiting" => doc! {"status": {"$ne": "resolved"}},
        st @ ("open" | "working" | "resolved") => doc! {"status": st},
        _ => return Err(fail(400, "Status is waiting, open, working or resolved")),
    };
    let mut rows: Vec<Problem> = a.db.collection("problems").find_as(filter, FindOpts::new().sort(doc! {"c_at": -1}).limit(500)).await?;
    let q = c.query("q").trim().to_lowercase();
    if !q.is_empty() {
        rows.retain(|p| {
            let mut text = format!("{} {} {} {} {}", p.code, p.company, p.slug, p.by, p.email);
            if let Some(m) = p.messages.first() {
                text = format!("{text} {}", m.text);
            }
            text.to_lowercase().contains(&q)
        });
    }
    rows.sort_by_key(|p| p.status == "resolved");
    ok(200, &format!("{} problem reports", rows.len()), &rows)
}

/// push_problem adds a message to a report and sets its status, up to MAX_TICKET_MESSAGES messages.
async fn push_problem(a: &A, filter: Document, m: &TicketMessage, status: &str) -> Result<Problem, E> {
    let mut full = filter.clone();
    full.insert(format!("msgs.{}", MAX_TICKET_MESSAGES - 1), doc! {"$exists": false});
    let update = doc! {"$push": {"msgs": to_bson(m)}, "$set": {"status": status, "u_at": m.at.bson()}};
    let problems = a.db.collection("problems");
    match problems.find_one_and_update(full, update, FindAndModify { return_after: true, ..Default::default() }).await? {
        Some(d) => Ok(from_doc(d)?),
        None if problems.count(filter).await.unwrap_or(0) > 0 => Err(biz("This report is full; start a new one")),
        None => Err(DbError::NoDocuments.into()),
    }
}

fn problem_error(e: E) -> Response {
    match e {
        E::Db(d) if d.is_no_docs() => fail(404, "No such problem report"),
        e => e.into(),
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct TextIn {
    text: String,
}

/// answer_problem: PATCH /root/problems/:id {text}, root's answer; the company hears of it and the reporter gets it by
/// email.
pub async fn answer_problem(a: A, c: Ctx) -> Res {
    let Some(i) = c.json::<TextIn>().ok().filter(|i| i.text.trim().len() >= 2 && i.text.len() <= 3000) else {
        return Err(fail(400, "Write an answer of up to 3,000 characters"));
    };
    let m = TicketMessage { id: new_id(), from: "root".into(), by: "AnnexOne".into(), text: i.text.trim().to_string(), at: now() };
    let p = push_problem(&a, doc! {"_id": c.param("id")}, &m, "working").await.map_err(problem_error)?;
    if let Err(e) = audit::change(&a, &c, "answered problem report", "problems", &p.id, &format!("{} · {}", p.code, p.company), None, Some(&json!({"text": m.text}))).await {
        tracing::warn!("activity log for {} failed: {e}", p.code);
    }
    let (a2, p2) = (a.clone(), p.clone());
    super::util::spawn("problem answer", async move {
        let n = Notice { kind: NOTICE_PROBLEM.into(), text: format!("AnnexOne answered your problem report {}", p2.code), link: "/care?tab=problems".into(), from: "AnnexOne".into(), reference: p2.code.clone(), ..Default::default() };
        notice(&a2, &p2.tenant_id, n, false).await;
        live::changed(&a2, &p2.tenant_id, "problems", "");
        if !p2.email.is_empty() {
            let site = a2.cfg.origins.first().map(|o| o.trim_end_matches('/').to_string()).unwrap_or_default();
            let body = format!("AnnexOne answered your problem report {}:\r\n\r\n{}\r\n\r\nRead it and answer in AnnexOne under Customer care, Problems: {site}/care?tab=problems\r\n", p2.code, m.text);
            super::jobs::mail(&a2, &p2.tenant_id, &p2.email, &format!("AnnexOne answered {}", p2.code), &body);
        }
    });
    ok(200, &format!("Answer sent to {}", p.company), &p)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct StatusIn {
    status: String,
}

/// set_problem_status: PATCH /root/problems/:id {status}.
pub async fn set_problem_status(a: A, c: Ctx) -> Res {
    let Some(i) = c.json::<StatusIn>().ok().filter(|i| ["open", "working", "resolved"].contains(&i.status.as_str())) else {
        return Err(fail(400, "Choose open, working or resolved"));
    };
    let found = a
        .db
        .collection("problems")
        .find_one_and_update(doc! {"_id": c.param("id")}, doc! {"$set": {"status": &i.status, "u_at": now().bson()}}, FindAndModify { return_after: true, ..Default::default() })
        .await
        .map_err(|e| problem_error(e.into()))?;
    let Some(d) = found else { return Err(fail(404, "No such problem report")) };
    let p: Problem = from_doc(d).map_err(|e| problem_error(e.into()))?;
    if let Err(e) = audit::change(&a, &c, "updated problem report", "problems", &p.id, &format!("{} · {}", p.code, i.status), None, Some(&json!({"status": i.status}))).await {
        tracing::warn!("activity log for {} failed: {e}", p.code);
    }
    live::changed(&a, &p.tenant_id, "problems", "");
    let state = match i.status.as_str() {
        "open" => "open",
        "working" => "in progress",
        _ => "resolved",
    };
    ok(200, &format!("{} is {state}", p.code), &p)
}

// ----- every company's own data, read only -----

/// ROOT_ACTIVITY: the company's activity log, every person's entries, the master console's too.
const ROOT_ACTIVITY: &str = "activity";

/// root_data_scope is every record of the company that is not deleted.
fn root_data_scope(tid: &str) -> Document {
    doc! {"tid": tid, "is_delete": {"$ne": true}}
}

/// root_tenant reads the company a root data route names.
async fn root_tenant(a: &A, c: &Ctx) -> Result<Company, Response> {
    read_company(a, c.param("tid")).await.map_err(|e| if e.is_no_docs() { fail(404, "No such company") } else { db_error(&e) })
}

/// root_company_data: GET /root/companies/:tid/data, the company and how many of each kind of record it keeps.
pub async fn root_company_data(a: A, c: Ctx) -> Res {
    let co = root_tenant(&a, &c).await?;
    let mut counts = BTreeMap::new();
    for (kind, _) in KINDS {
        counts.insert(kind.to_string(), col(&a, kind).count(root_data_scope(&co.id)).await?);
    }
    if let Ok(n) = a.db.collection("audit").count(doc! {"tid": &co.id}).await {
        counts.insert(ROOT_ACTIVITY.into(), n);
    }
    ok(200, &co.name, &json!({"company": api_json(&co), "counts": counts}))
}

/// root_files: GET /root/companies/:tid/files?q=&sort=size|new&page=&limit=, the files a company keeps in Storage, the
/// largest or the newest first: each one's name, folder, size and who put it there. What is in them root does not see.
pub async fn root_files(a: A, c: Ctx) -> Res {
    let co = root_tenant(&a, &c).await?;
    let (page, limit) = page_of(&c)?;
    let q = c.query("q").trim().to_lowercase();
    let shelf = shelf_of(&a.old, &co.id).await.map_err(|e| files_failed(&e))?;
    let has = |t: &str| t.to_lowercase().contains(&q);
    let mut rows: Vec<_> = shelf.all().filter(|x| x.kind == "file" && (q.is_empty() || has(&x.name) || has(&x.created_by_name))).collect();
    if c.query("sort") == "new" {
        rows.sort_by_key(|x| std::cmp::Reverse(x.created_at));
    } else {
        rows.sort_by_key(|x| std::cmp::Reverse(x.size));
    }
    let data: Vec<Value> = rows
        .iter()
        .skip(((page - 1) * limit) as usize)
        .take(limit as usize)
        .map(|x| {
            let mut folders: Vec<&str> = shelf.trail(x).skip(1).map(|f| f.name.as_str()).collect();
            folders.reverse();
            json!({"id": x.id, "name": x.name, "folder": folders.join(" / "), "size": x.size, "by": x.created_by_name, "createdAt": x.created_at, "private": shelf.closed(x)})
        })
        .collect();
    let total = rows.len();
    reply(200, &json!({"message": format!("{total} files"), "data": data, "total": total, "page": page, "limit": limit, "usedBytes": shelf.bytes}))
}

fn files_failed(e: &impl std::fmt::Display) -> Response {
    tracing::error!("root files: {e}");
    fail(500, "The company's files could not be read or deleted; try again")
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct DeleteFilesIn {
    ids: Vec<String>,
    why: String,
}

/// root_delete_files: POST /root/companies/:tid/files/delete {ids, why} deletes up to 200 files of any company for good,
/// whoever put them there. The company reads which and why in its notifications.
pub async fn root_delete_files(a: A, c: Ctx) -> Res {
    let i: DeleteFilesIn = c.bind("Choose the files to delete")?;
    let why = short_text(i.why.trim(), 200);
    if why.chars().count() < 3 {
        return Err(fail(400, "Say why, in 3–200 characters: the company reads it"));
    }
    if !(1..=200).contains(&i.ids.len()) {
        return Err(fail(400, "Choose 1 to 200 files"));
    }
    let co = root_tenant(&a, &c).await?;
    let shelf = shelf_of(&a.old, &co.id).await.map_err(|e| files_failed(&e))?;
    let picked: HashSet<&String> = i.ids.iter().collect();
    let (mut names, mut bytes) = (Vec::new(), 0);
    // Only files: a folder is the company's own order of things, and an empty one takes no room.
    for it in picked.iter().filter_map(|id| shelf.get(id)).filter(|x| x.kind == "file") {
        match erase(&a.old, &co.id, &shelf, it).await {
            Ok((_, size)) => {
                names.push(it.name.clone());
                bytes += size;
            }
            // What went before it is still written down and told below.
            Err(e) => {
                let failed = files_failed(&format!("{e:?}"));
                if names.is_empty() {
                    return Err(failed);
                }
                break;
            }
        }
    }
    if names.is_empty() {
        return Err(fail(404, "These files are gone already"));
    }
    let n = names.len();
    let s = if n == 1 { "" } else { "s" };
    let listed = short_text(&names.join(", "), 300);
    let (ar, cr, tr, detail) = (&a, &c, &co.id, format!("{n} file{s} of {}: {listed} · {why}", co.name));
    let dr = &detail;
    audit::tx(&a, || async move { audit::change(ar, cr, "deleted a company's files", "storage", tr, dr, None, None).await }).await?;
    let text = format!("AnnexOne deleted {n} file{s} from your Storage: {listed}. Reason: {why}");
    notice(&a, &co.id, Notice { kind: NOTICE_ACCOUNT.into(), text, link: "/storage".into(), from: "AnnexOne".into(), ..Default::default() }, false).await;
    live::changed(&a, &co.id, "storage", "");
    ok(200, &format!("{n} file{s} of {} deleted", co.name), &json!({"files": n, "bytes": bytes}))
}

/// page_of reads ?page= and ?limit= (1–1000, 1–200).
fn page_of(c: &Ctx) -> Result<(i64, i64), Response> {
    let page = c.query_or("page", "1").parse::<i64>().unwrap_or(0);
    let limit = c.query_or("limit", "50").parse::<i64>().unwrap_or(0);
    if !(1..=1000).contains(&page) || !(1..=200).contains(&limit) {
        return Err(fail(400, "Page must be 1–1000 and limit 1–200"));
    }
    Ok((page, limit))
}

/// root_company_records: GET /root/companies/:tid/data/:kind?q=&page=&limit=, one kind of the company's records (or its
/// activity log), newest first, a page at a time; q searches records as the company's own lists do.
pub async fn root_company_records(a: A, c: Ctx) -> Res {
    let co = root_tenant(&a, &c).await?;
    let kind = c.param("kind");
    let (page, limit) = page_of(&c)?;
    let skip = (page - 1) * limit;
    let answer = |rows: Value, total: i64| reply(200, &json!({"message": format!("{total} {kind}"), "data": rows, "total": total, "page": page, "limit": limit}));
    if kind == ROOT_ACTIVITY {
        let (rows, total) = activity_page(&a, &co.id, c.query("q"), skip, limit).await?;
        return answer(api_json(&rows), total);
    }
    if !KINDS.iter().any(|(k, _)| *k == kind) {
        return Err(fail(404, "Unknown module"));
    }
    let mut filter = root_data_scope(&co.id);
    let q = c.query("q").trim();
    if !q.is_empty() {
        if q.len() > 100 {
            return Err(fail(400, "Search is too long"));
        }
        filter.insert("$or", text_filter(&a, &co.id, q).await?);
    }
    let total = col(&a, kind).count(filter.clone()).await?;
    let mut rows = find_records(&a, kind, filter, FindOpts::new().sort(doc! {"c_at": -1, "_id": 1}).skip(skip).limit(limit)).await?;
    with_names(&a, &mut rows).await;
    answer(api_json(&rows), total)
}

/// root_activity_all: GET /root/activity?q=&page=&limit=, every company's activity log in one list, newest first:
/// every person's sign-ins and changes in the app, and what was done on the master console. Each row names its company.
pub async fn root_activity_all(a: A, c: Ctx) -> Res {
    let (page, limit) = page_of(&c)?;
    let (mut rows, total) = activity_page(&a, "", c.query("q"), (page - 1) * limit, limit).await?;
    let mut names: HashMap<String, String> = HashMap::new();
    for r in rows.iter_mut() {
        if r.tenant_id.is_empty() {
            continue;
        }
        if !names.contains_key(&r.tenant_id) {
            let name = read_company(&a, &r.tenant_id).await.map(|co| co.name).unwrap_or_default();
            names.insert(r.tenant_id.clone(), name);
        }
        r.company = names[&r.tenant_id].clone();
    }
    reply(200, &json!({"message": format!("{total} entries"), "data": api_json(&rows), "total": total, "page": page, "limit": limit}))
}

/// activity_page is one page of activity-log entries, newest first, without the records' before and after: one
/// company's (tid) or every company's (tid blank), those whose person, action or details hold q.
async fn activity_page(a: &A, tid: &str, q: &str, skip: i64, limit: i64) -> Result<(Vec<Audit>, i64), E> {
    let mut filter = Document::new();
    if !tid.is_empty() {
        filter.insert("tid", tid);
    }
    let q = q.trim();
    if !q.is_empty() {
        if q.len() > 100 {
            return Err(biz("Search is too long"));
        }
        let pattern = doc! {"$regex": regex::escape(q), "$options": "i"};
        let or: Vec<Bson> = ["actor", "act_em", "action", "detail", "ip"].iter().map(|k| Bson::Document(doc! {*k: pattern.clone()})).chain([Bson::Document(doc! {"rec_id": q})]).collect();
        filter.insert("$or", or);
    }
    let audit = a.db.collection("audit");
    let total = audit.count(filter.clone()).await?;
    let opts = FindOpts::new().sort(doc! {"at": -1, "_id": -1}).skip(skip).limit(limit).projection(doc! {"before": 0, "after": 0});
    Ok((audit.find_as(filter, opts).await?, total))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct VerifyIn {
    /// The GSTIN root's page showed: the company may have typed another since.
    gstin: String,
    verified: bool,
}

/// verify_gstin: POST /root/companies/:tid/gstin {gstin, verified} marks a company's GSTIN as checked, once root has seen that
/// it is theirs (their GST certificate, or the name and phone on the GST portal), or takes the mark off. Anyone can type any
/// GSTIN, so until then several companies may give the same one. A verified one is held by this company alone: others are
/// refused it, and AES finds this company by it and no other. The sellers with a customer of that GSTIN are asked about it.
pub async fn verify_gstin(a: A, c: Ctx) -> Res {
    let i: VerifyIn = c.bind("Invalid GSTIN")?;
    let tid = c.param("tid");
    let mut co = read_company(&a, tid).await?;
    if co.gstin.is_empty() {
        return Err(fail(409, format!("{} has no GSTIN", co.name)));
    }
    if co.gstin != i.gstin {
        return Err(fail(409, "The GSTIN changed meanwhile; look again"));
    }
    if co.gstin_verified == i.verified {
        return done(200, if i.verified { "This GSTIN is verified already" } else { "This GSTIN is not verified" });
    }
    let change = if i.verified { doc! {"$set": {"gstin_ok": true}} } else { doc! {"$unset": {"gstin_ok": ""}} };
    let companies = a.db.collection("companies");
    match companies.update_one(doc! {"_id": tid, "gstin": &co.gstin}, change).await {
        Ok(res) if res.matched == 0 => return Err(fail(409, "The GSTIN changed meanwhile; look again")),
        Ok(_) => {}
        // The unique index lets one company have a GSTIN verified.
        Err(e) if e.is_dup() => {
            let other = companies.find_one_as::<Company>(doc! {"gstin": &co.gstin, "gstin_ok": true}, FindOpts::new().projection(doc! {"name": 1})).await?;
            let name = other.map(|o| o.name).unwrap_or_else(|| "Another company".into());
            return Err(fail(409, format!("{name} has this GSTIN verified. Take the mark off there first, if it is not theirs")));
        }
        Err(e) => return Err(e.into()),
    }
    super::forget_company(&a, tid);
    let _ = audit::change(&a, &c, if i.verified { "verified the GSTIN" } else { "took the GSTIN's verified mark off" }, "companies", tid, &format!("{} · {}", co.name, co.gstin), None, None).await;
    live::changed(&a, tid, "company", "");
    if !i.verified {
        return done(200, &format!("{} is no longer verified for {}", co.gstin, co.name));
    }
    let text = format!("AnnexOne verified your GSTIN {}. No other business can use it here now", co.gstin);
    notice(&a, tid, Notice { kind: NOTICE_ACCOUNT.into(), text, link: "/settings?tab=business".into(), from: "AnnexOne".into(), ..Default::default() }, false).await;
    let message = format!("{} is verified for {}", co.gstin, co.name);
    co.gstin_verified = true;
    // Many sellers may keep a customer with this GSTIN, and root need not wait while they are asked.
    let b = a.clone();
    spawn("asking sellers about a verified GSTIN", async move { super::aes::claimed(&b, &co).await });
    done(200, &message)
}

/// release_gstin: DELETE /root/companies/:tid/gstin takes a company's GSTIN off it, with its verified mark: for one that gives
/// somebody else's. Its real holder can have it verified whether or not others give it (verify_gstin), so this only clears a
/// wrong one away. The company it is taken from keeps everything else.
pub async fn release_gstin(a: A, c: Ctx) -> Res {
    let tid = c.param("tid");
    let co = read_company(&a, tid).await?;
    if co.gstin.is_empty() {
        return Err(fail(409, format!("{} has no GSTIN", co.name)));
    }
    let res = a.db.collection("companies").update_one(doc! {"_id": tid, "gstin": &co.gstin}, doc! {"$unset": {"gstin": "", "gstin_ok": ""}}).await?;
    if res.matched == 0 {
        return Err(fail(409, "The GSTIN changed meanwhile; look again"));
    }
    super::forget_company(&a, tid);
    let _ = audit::change(&a, &c, "took the GSTIN off", "companies", tid, &format!("{} · {}", co.name, co.gstin), None, None).await;
    live::changed(&a, tid, "company", "");
    done(200, &format!("{} is taken off {}", co.gstin, co.name))
}

// ----- usage -----

/// UsageUser is one person's use of AnnexOne in the period.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UsageUser {
    id: String,
    name: String,
    email: String,
    username: String,
    role: String,
    #[serde(skip_serializing_if = "is_false")]
    root: bool,
    active: bool,
    /// The company the person belongs to (an owner's registered one).
    company: String,
    created_at: Time,
    /// Signed in now.
    devices: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_seen: Option<Time>,
    /// Activity-log entries in the period.
    actions: i64,
    sign_ins: i64,
    active_days: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    last_action: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_at: Option<Time>,
    #[serde(rename = "lastIp", skip_serializing_if = "String::is_empty")]
    last_ip: String,
}

/// UsageCompany is one company's size and activity.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UsageCompany {
    id: String,
    name: String,
    owner: String,
    /// Team members, the owner not counted.
    users: i64,
    /// Records not deleted.
    records: i64,
    /// Bytes of its uploads on disk.
    storage: u64,
    /// Activity-log entries in the period.
    actions: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_at: Option<Time>,
}

/// Busy is one person's or company's activity in the period: entries, sign-ins, the days (India's) it was active on,
/// and its latest entry's time, action and address.
#[derive(Default)]
struct Busy {
    n: i64,
    sign_ins: i64,
    days: HashSet<String>,
    last: i64,
    action: String,
    ip: String,
}

/// root_usage: GET /root/usage?days=30, every person's and company's use of AnnexOne in the last days (1–366).
/// ponytail: reads every user's sessions, counts every record collection and walks every company's uploads per load;
/// keep the numbers in a collection, updated hourly, if the server grows past a few thousand users.
pub async fn root_usage(a: A, c: Ctx) -> Res {
    let Some(days) = c.query_or("days", "30").parse::<i64>().ok().filter(|d| (1..=366).contains(d)) else { return Err(fail(400, "Days must be 1–366")) };
    let since = Time::from_ms(now().ms() - days * 86_400_000);
    let fields = doc! {"name": 1, "email": 1, "uname": 1, "role": 1, "tid": 1, "active": 1, "c_at": 1, "root": 1, "firms": 1};
    let users: Vec<User> = a.db.collection("users").find_as(doc! {}, FindOpts::new().projection(fields).limit(20000)).await?;
    let companies: Vec<Company> = a.db.collection("companies").find_as(doc! {}, FindOpts::new().projection(doc! {"name": 1}).limit(20000)).await?;
    // The activity log in the period, by person and by company.
    let entries = a.db.collection("audit").find(doc! {"at": {"$gte": since.bson()}}, FindOpts::new().projection(doc! {"act_id": 1, "tid": 1, "action": 1, "ip": 1, "at": 1})).await?;
    let (mut people, mut busy): (HashMap<String, Busy>, HashMap<String, Busy>) = (HashMap::new(), HashMap::new());
    for e in &entries {
        let at = e.get_datetime("at").map(|t| t.timestamp_millis()).unwrap_or(0);
        let action = e.get_str("action").unwrap_or_default();
        let actor = e.get_str("act_id").unwrap_or_default();
        if !actor.is_empty() {
            let p = people.entry(actor.to_string()).or_default();
            p.n += 1;
            p.sign_ins += i64::from(action == "signed in");
            p.days.insert(super::util::ist_day(Time::from_ms(at).chrono()));
            if at >= p.last {
                (p.last, p.action, p.ip) = (at, action.to_string(), e.get_str("ip").unwrap_or_default().to_string());
            }
        }
        let tid = e.get_str("tid").unwrap_or_default();
        if !tid.is_empty() {
            let b = busy.entry(tid.to_string()).or_default();
            b.n += 1;
            b.last = b.last.max(at);
        }
    }
    drop(entries);
    // Records per company, every kind, deleted ones left out. Every kind's collection is read at once, each as it
    // streams in pages, so no collection is ever held whole in memory.
    let counted = futures::future::try_join_all(KINDS.iter().map(|(kind, _)| {
        let a = a.clone();
        async move {
            let mut n: HashMap<String, i64> = HashMap::new();
            col(&a, kind)
                .scan_each(doc! {}, |d| {
                    if !d.get_bool("is_delete").unwrap_or(false) {
                        *n.entry(d.get_str("tid").unwrap_or_default().to_string()).or_insert(0) += 1;
                    }
                    Ok(())
                })
                .await?;
            Ok::<_, DbError>(n)
        }
    }))
    .await?;
    let mut records: HashMap<String, i64> = HashMap::new();
    for (tid, n) in counted.into_iter().flatten() {
        *records.entry(tid).or_insert(0) += n;
    }
    let names: HashMap<&str, &str> = companies.iter().map(|co| (co.id.as_str(), co.name.as_str())).collect();
    let (mut owners, mut team): (HashMap<String, String>, HashMap<&str, i64>) = (HashMap::new(), HashMap::new());
    for u in &users {
        if u.role == "owner" {
            for id in firm_ids(u) {
                owners.insert(id, u.name.clone());
            }
        } else {
            *team.entry(u.tenant_id.as_str()).or_insert(0) += 1;
        }
    }
    let mut out = Vec::with_capacity(users.len());
    for u in &users {
        let mut x = UsageUser {
            id: u.id.clone(),
            name: u.name.clone(),
            email: u.email.clone(),
            username: u.username.clone(),
            role: super::roles::label(&u.role).into(),
            root: u.root,
            active: u.active,
            company: names.get(u.tenant_id.as_str()).unwrap_or(&"").to_string(),
            created_at: u.created_at,
            devices: 0,
            last_seen: None,
            actions: 0,
            sign_ins: 0,
            active_days: 0,
            last_action: String::new(),
            last_at: None,
            last_ip: String::new(),
        };
        if let Ok(sessions) = sessions_of(&a, &u.id).await {
            x.devices = sessions.len();
            x.last_seen = sessions.iter().map(|(_, s)| s.seen).max_by_key(|t| t.ms());
        }
        if let Some(p) = people.remove(&u.id) {
            (x.actions, x.sign_ins, x.active_days, x.last_action, x.last_ip, x.last_at) = (p.n, p.sign_ins, p.days.len() as i64, p.action, p.ip, Some(Time::from_ms(p.last)));
        }
        out.push(x);
    }
    // Latest used first: a live session's last request, else the last activity-log entry.
    let latest = |x: &UsageUser| x.last_seen.map(|t| t.ms()).unwrap_or(i64::MIN).max(x.last_at.map(|t| t.ms()).unwrap_or(i64::MIN));
    out.sort_by_key(|x| std::cmp::Reverse(latest(x)));
    let ids: Vec<String> = companies.iter().map(|co| co.id.clone()).collect();
    let root = a.cfg.upload_dir.clone();
    let sizes = tokio::task::spawn_blocking(move || ids.iter().map(|id| upload_bytes(&root, id)).collect::<Vec<u64>>()).await.unwrap_or_default();
    let mut cos: Vec<UsageCompany> = companies
        .iter()
        .enumerate()
        .map(|(i, co)| {
            let b = busy.get(&co.id);
            UsageCompany {
                id: co.id.clone(),
                name: co.name.clone(),
                owner: owners.get(&co.id).cloned().unwrap_or_default(),
                users: team.get(co.id.as_str()).copied().unwrap_or(0),
                records: records.get(&co.id).copied().unwrap_or(0),
                storage: sizes.get(i).copied().unwrap_or(0),
                actions: b.map(|b| b.n).unwrap_or(0),
                last_at: b.map(|b| Time::from_ms(b.last)),
            }
        })
        .collect();
    cos.sort_by_key(|x| std::cmp::Reverse(x.storage));
    ok(200, &format!("{} people", out.len()), &json!({"days": days, "since": api_json(&since), "users": api_json(&out), "companies": api_json(&cos)}))
}

/// upload_bytes adds up a company's uploads on disk, UPLOAD_DIR/<company>.
fn upload_bytes(root: &str, tid: &str) -> u64 {
    if uuid::Uuid::parse_str(tid).is_err() {
        // Never a path outside the company's own folder.
        return 0;
    }
    let mut n = 0;
    let mut stack = vec![Path::new(root).join(tid)];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            match e.file_type() {
                Ok(t) if t.is_dir() => stack.push(e.path()),
                Ok(_) => n += e.metadata().map(|m| m.len()).unwrap_or(0),
                Err(_) => {}
            }
        }
    }
    n
}

// ----- kept logs -----

/// root_logs: GET /root/logs, the days whose activity is kept on disk, newest first.
pub async fn root_logs(a: A, _c: Ctx) -> Res {
    let mut files: Vec<(String, u64, Time)> = Vec::new();
    match std::fs::read_dir(&a.cfg.log_dir) {
        Ok(entries) => {
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                let Some(day) = name.strip_suffix(".jsonl") else { continue };
                let Ok(info) = e.metadata() else { continue };
                if !valid_day(day) || info.is_dir() {
                    continue;
                }
                let at = info.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64).unwrap_or(0);
                files.push((day.to_string(), info.len(), Time::from_ms(at)));
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            tracing::error!("kept logs: {e}");
            return Err(fail(500, "The kept logs cannot be read; see the API log"));
        }
    }
    files.sort_by(|p, q| q.0.cmp(&p.0));
    let total: u64 = files.iter().map(|f| f.1).sum();
    let list: Vec<Value> = files.iter().map(|(day, size, at)| json!({"day": day, "size": size, "updated": api_json(at)})).collect();
    ok(200, &format!("{} days", list.len()), &json!({"files": list, "size": total}))
}

/// root_log_file: GET /root/logs/:day downloads one day's file. Each download is in the root company's activity log.
pub async fn root_log_file(a: A, c: Ctx) -> Res {
    let day = c.param("day");
    if !valid_day(day) {
        return Err(fail(400, "A day is YYYY-MM-DD"));
    }
    let path = Path::new(&a.cfg.log_dir).join(format!("{day}.jsonl"));
    if !std::fs::metadata(&path).is_ok_and(|m| !m.is_dir()) {
        return Err(fail(404, format!("No activity is kept for {day}")));
    }
    if let Err(e) = audit::change(&a, &c, "downloaded activity log", "logs", day, &format!("The activity log of {day}"), None, None).await {
        tracing::warn!("activity log: {e}");
    }
    let headers = [(header::CONTENT_DISPOSITION, format!("attachment; filename=AnnexOne-activity-{day}.jsonl"))];
    serve_content(&c, &path, "application/x-ndjson", None, &headers).await.map_err(|_| fail(404, format!("No activity is kept for {day}")))
}
