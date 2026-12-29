//! Subscription plans. The root account makes plans in its root console, each opening some of AnnexOne's features
//! (FEATURES) with limits on team members and companies, and gives an account one: for a time or for good, paid or
//! free of charge, or full access to everything. An account is its owner's: every company it runs and its whole team
//! share the owner's plan. Without a live subscription an account is on the default plan; while no plan is marked
//! default, it keeps every feature, as before plans existed.
//!
//! The server alone decides: entitled (guard.rs) runs on every signed-in call and refuses a feature the plan does not
//! open, whatever a page shows or sends. The app only hides what the plan leaves out.

use std::time::{Duration, Instant};

use bson::doc;
use serde::{Deserialize, Serialize};

use super::util::{cmp_or, firm_ids};
use super::A;
use crate::db::{DbError, FindOpts};
use crate::kv::Op;
use crate::m::Time;
use crate::mdl::{Plan, Subscription, User};

/// Feature is one part of AnnexOne a plan can open: key, label, group, about.
pub type Feature = (&'static str, &'static str, &'static str, &'static str);

/// FEATURES is every feature a plan can open, in the order the root console lists them. Customers, products, metal
/// stock, settlements, settings, devices, search and the account itself are in every plan.
pub const FEATURES: [Feature; 22] = [
    ("invoices", "Invoices", "Sales", "Wholesale invoices, issuing them and turning estimates into them"),
    ("retail", "Retail invoices", "Sales", "Counter bills and the payments taken on them"),
    ("estimates", "Estimates", "Sales", "Quotes that become invoices"),
    ("payments", "Payments", "Sales", "Cash, fine and fine-cut payments"),
    ("orders", "Orders", "Sales", "Customer orders to make or deliver"),
    ("racks", "Racks", "Inventory", "What sits on each rack, low rack alerts"),
    ("processes", "Processes", "Inventory", "Making steps on products and jobs for customers"),
    ("marginer", "Cost marginer", "Inventory", "Product cost estimates and employee costs"),
    ("expenses", "Expenses & Incomes", "Finance", "What the business spends and takes in"),
    ("reminders", "Annex Reminder", "Finance", "Salaries, vendor bills and payments due"),
    ("work", "Employees and works", "Work", "Workers, work given out and work payments"),
    ("aes", "Annex Ecosystem", "Online", "Invoices between companies on AnnexOne"),
    ("care", "Customer care", "Online", "Reports from customers and the safety report"),
    ("ai", "Statistics", "Insights", "Profit, what to expect, trends, top customers and what to refill"),
    ("scanner", "Phone scanner", "Insights", "Scanning products with a phone"),
    ("printing", "AnnexOne Desktop", "Workspace", "Signing a Windows PC in to AnnexOne Desktop, its print queue and printers"),
    // AnnexOne Desktop's parts (DESKTOP_PARTS): each also needs AnnexOne Desktop itself.
    ("instant", "Instant Print", "Workspace", "Bills, statements and labels sent to AnnexOne Desktop, printed at once without a dialog"),
    ("layouts", "Print layouts", "Workspace", "Creating and changing print layouts in AnnexOne Desktop's designer"),
    ("scale", "Weighing scale", "Workspace", "A weighing scale on AnnexOne Desktop's COM port, read into forms"),
    ("barcode", "Barcode scanner", "Workspace", "A barcode scanner on AnnexOne Desktop's COM port, read into forms"),
    ("team", "Team members", "Workspace", "People besides the owner who sign in"),
    ("firms", "More companies", "Workspace", "Registering more companies on one account"),
];

pub fn known_feature(key: &str) -> bool {
    FEATURES.iter().any(|f| f.0 == key)
}

pub fn feature_label(key: &str) -> &str {
    FEATURES.iter().find(|f| f.0 == key).map(|f| f.1).unwrap_or(key)
}

/// DESKTOP_PARTS are the features of AnnexOne Desktop a plan opens one by one; each also needs "printing".
pub const DESKTOP_PARTS: [&str; 4] = ["instant", "layouts", "scale", "barcode"];

fn is_zero(n: &i64) -> bool {
    *n == 0
}
fn is_false(b: &bool) -> bool {
    !*b
}

/// Access is what an account may use now. Every sign-in reply carries it, for the app to hide what it leaves out,
/// and entitled checks every signed-in call against it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Access {
    pub plan: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub plan_id: String,
    pub full: bool,
    pub features: Option<Vec<String>>,
    #[serde(skip_serializing_if = "is_zero")]
    pub max_users: i64,
    #[serde(rename = "maxCompanies", skip_serializing_if = "is_zero")]
    pub max_firms: i64,
    #[serde(skip_serializing_if = "is_zero")]
    pub storage_mb: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ends_at: Option<Time>,
    #[serde(skip_serializing_if = "is_false")]
    pub free: bool,
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended: Option<Time>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub suspended: String,
}

impl Access {
    /// has: the access opens feature f ("" is in every plan).
    pub fn has(&self, f: &str) -> bool {
        if f.is_empty() {
            return true;
        }
        let desktop_part = DESKTOP_PARTS.contains(&f);
        if (f == "printing" || desktop_part) && (self.free || self.plan.eq_ignore_ascii_case("free")) {
            return false;
        }
        if desktop_part && !self.has("printing") {
            return false;
        }
        self.full || self.features.as_ref().is_some_and(|l| l.iter().any(|x| x == f))
    }
}

fn plan_access(p: &Plan) -> Access {
    Access { plan: p.name.clone(), plan_id: p.id.clone(), features: Some(p.features.clone()), max_users: p.max_users, max_firms: p.max_firms, storage_mb: p.storage_mb, ..Default::default() }
}

/// access_from works out an account's access from its owner, its subscription and that subscription's plan (None
/// when none, or deleted) and the default plan at now.
pub fn access_from(owner: &User, sub: Option<&Subscription>, plan: Option<&Plan>, dflt: Option<&Plan>, now: Time) -> Access {
    if owner.root {
        return Access { plan: "Root".into(), full: true, source: "root".into(), storage_mb: -1, ..Default::default() };
    }
    let live = |s: &Subscription| s.ends_at.is_none_or(|e| e.ms() > now.ms());
    let mut x = match (sub, plan, dflt) {
        (Some(s), p, _) if live(s) && (s.full || p.is_some()) => {
            let mut x = if s.full { Access { plan: "Full access".into(), full: true, ..Default::default() } } else { plan_access(p.expect("plan")) };
            x.source = "subscription".into();
            x.ends_at = s.ends_at;
            x.free = s.free;
            x
        }
        (_, _, Some(d)) => {
            let mut x = plan_access(d);
            x.source = "default".into();
            x
        }
        _ => Access { plan: "Every feature".into(), full: true, source: "open".into(), ..Default::default() },
    };
    if x.source != "subscription" {
        if let Some(e) = sub.and_then(|s| s.ends_at) {
            if e.ms() <= now.ms() {
                x.ended = Some(e);
            }
        }
    }
    if let Some(s) = &owner.suspended {
        x.suspended = cmp_or(&[&s.why, "suspended"]).to_string();
    }
    x
}

/// ACCESS_TTL is how long Redis keeps an account's access. Every change forgets it at once (access_changed,
/// forget_all_access), and a subscription's end shortens it.
const ACCESS_TTL: Duration = Duration::from_secs(600);

pub fn access_key(a: &A, tid: &str) -> String {
    format!("annexprime:{}:access:{tid}", a.cfg.database)
}

/// access_for is the access of the account that runs company tid, never past the end of a subscription.
pub async fn access_for(a: &A, tid: &str) -> Result<Access, DbError> {
    let key = access_key(a, tid);
    let now = Time::now();
    let fresh = |x: &Access| x.ends_at.is_none_or(|e| e.ms() > now.ms());
    if let Some(x) = a.hot.access.get(&key) {
        if fresh(&x) {
            return Ok(x);
        }
    }
    let round = a.hot.access.round(&key);
    if let Ok(v) = a.kv.one(Op::Get(key.clone())).await {
        if let Some(raw) = v.bytes() {
            if let Ok(x) = crate::db::mode::with_json(|| serde_json::from_slice::<Access>(&raw)) {
                if fresh(&x) {
                    a.hot.access.put_since(&key, x.clone(), round);
                    return Ok(x);
                }
            }
        }
    }
    let x = read_access(a, tid).await?;
    let mut ttl = ACCESS_TTL;
    if let Some(e) = x.ends_at {
        ttl = ttl.min(Duration::from_millis((e.ms() - now.ms()).max(1000) as u64));
    }
    // Kept only when no change (a suspension, another plan) forgot the copies since this was read.
    if a.hot.access.put_since(&key, x.clone(), round) {
        if let Ok(raw) = crate::db::mode::with_json(|| serde_json::to_vec(&x)) {
            let _ = a.kv.one(Op::Set(key.clone(), raw, Some(ttl))).await;
            if a.hot.access.round(&key) != round {
                let _ = a.kv.one(Op::Del(vec![key])).await;
            }
        }
    }
    Ok(x)
}

/// read_access reads the access of the account that runs company tid from the database.
async fn read_access(a: &A, tid: &str) -> Result<Access, DbError> {
    let owner_id = match owner_of(a, tid).await {
        Ok(id) => id,
        Err(e) if e.is_no_docs() => String::new(),
        Err(e) => return Err(e),
    };
    let mut owner = User::default();
    if !owner_id.is_empty() {
        if let Some(u) = a.db.collection("users").find_one_as::<User>(doc! {"_id": &owner_id}, FindOpts::new().projection(doc! {"root": 1, "susp": 1})).await? {
            owner = u;
        }
    }
    let (mut sub, mut plan) = (None, None);
    if !owner_id.is_empty() && !owner.root {
        if let Some(s) = a.db.collection("subscriptions").find_one_as::<Subscription>(doc! {"_id": &owner_id}, FindOpts::new()).await? {
            if !s.plan.is_empty() {
                plan = a.db.collection("plans").find_one_as::<Plan>(doc! {"_id": &s.plan}, FindOpts::new()).await?;
            }
            sub = Some(s);
        }
    }
    let dflt = default_plan(a).await?;
    Ok(access_from(&owner, sub.as_ref(), plan.as_ref(), dflt.as_ref(), Time::now()))
}

/// default_plan is the plan accounts without a live subscription are on, or None when root marked none. It is the
/// same for every account, so it is kept here for a minute; a plan saved or deleted forgets it.
pub async fn default_plan(a: &A) -> Result<Option<Plan>, DbError> {
    if let Some((at, p)) = a.dflt.lock().as_ref() {
        if at.elapsed() < Duration::from_secs(60) {
            return Ok(p.clone());
        }
    }
    let p = a.db.collection("plans").find_one_as::<Plan>(doc! {"dflt": true}, FindOpts::new()).await?;
    *a.dflt.lock() = Some((Instant::now(), p.clone()));
    Ok(p)
}

/// owner_of is the user ID of the account that runs company tid: a firm names its owner, a registered company is its
/// owner's own.
pub async fn owner_of(a: &A, tid: &str) -> Result<String, DbError> {
    let co = a.db.collection("companies").find_one(doc! {"_id": tid}, FindOpts::new().projection(doc! {"own": 1})).await?.ok_or(DbError::NoDocuments)?;
    let own = co.get_str("own").unwrap_or("");
    if !own.is_empty() {
        return Ok(own.to_string());
    }
    let u = a.db.collection("users").find_one(doc! {"tid": tid, "role": "owner"}, FindOpts::new().projection(doc! {"_id": 1})).await?.ok_or(DbError::NoDocuments)?;
    Ok(u.get_str("_id").unwrap_or("").to_string())
}

/// access_changed forgets the access of every company an account runs and tells their open pages, which reload.
pub async fn access_changed(a: &A, owner_id: &str) {
    let owner: User = match a.db.collection("users").find_one_as(doc! {"_id": owner_id}, FindOpts::new().projection(doc! {"tid": 1, "firms": 1})).await {
        Ok(Some(u)) => u,
        Ok(None) => return,
        Err(e) => {
            tracing::warn!("plans: reading account {owner_id} failed: {e}");
            return;
        }
    };
    let tids = firm_ids(&owner);
    let keys: Vec<String> = tids.iter().map(|t| access_key(a, t)).collect();
    for (k, t) in keys.iter().zip(&tids) {
        a.hot.access.forget(k);
        a.old.auth.hot_access.remove(t);
        a.old.auth.hot_access.remove(k);
    }
    let _ = a.kv.one(Op::Del(keys)).await;
    for t in &tids {
        super::live::changed(a, t, "access", "");
    }
}

/// forget_all_access drops every account's access after a plan changes, so it applies at once.
pub async fn forget_all_access(a: &A) {
    a.hot.access.clear();
    a.old.auth.hot_access.clear();
    *a.old.auth.default_plan.lock().await = None;
    *a.dflt.lock() = None;
    if let Ok(keys) = a.kv.scan_keys(&access_key(a, "*")).await {
        if !keys.is_empty() {
            let _ = a.kv.one(Op::Del(keys)).await;
        }
    }
}

/// access_reply is the access a sign-in reply carries; null when it cannot be read now (the server still checks).
pub async fn access_reply(a: &A, tid: &str) -> serde_json::Value {
    match access_for(a, tid).await {
        Ok(x) => crate::m::json(&x),
        Err(e) => {
            tracing::warn!("plans: reading the access of {tid} failed: {e}");
            serde_json::Value::Null
        }
    }
}

/// KIND_FEATURES: the feature each kind of record needs; customers, products and metal stock need none.
pub fn kind_feature(kind: &str) -> &'static str {
    match kind {
        "invoices" => "invoices",
        "retail" => "retail",
        "estimates" => "estimates",
        "payments" => "payments",
        "orders" => "orders",
        "racks" => "racks",
        "expenses" => "expenses",
        "employees" | "works" | "wages" => "work",
        _ => "",
    }
}

/// ROUTE_FEATURES: the feature a route needs, by its path; the first that matches says. exact matches that route
/// alone, else every route under it; method blank is any.
const ROUTE_FEATURES: [(&str, &str, &str, bool); 18] = [
    ("", "/api/reminders", "reminders", false),
    ("", "/api/planner", "reminders", false),
    ("", "/api/aes", "aes", false),
    // Samples of an invoice's products at purity places are part of the invoice.
    ("", "/api/touch", "invoices", false),
    ("", "/api/care", "care", false),
    ("", "/api/ai/works", "work", true),
    ("", "/api/ai", "ai", false),
    ("", "/api/scan/", "scanner", false),
    // AnnexOne Desktop's parts before the app itself.
    ("POST", "/api/printing/jobs", "instant", true),
    ("POST", "/api/desktop/layouts", "layouts", true),
    ("PUT", "/api/desktop/layouts/:id", "layouts", true),
    ("DELETE", "/api/desktop/layouts/:id", "layouts", true),
    ("", "/api/apis", "layouts", false),
    ("", "/api/printing/", "printing", false),
    ("", "/api/desktop/", "printing", false),
    ("POST", "/api/team", "team", true),
    ("POST", "/api/roles", "team", true),
    ("POST", "/api/firms", "firms", true),
];

/// feature_of is the feature a request needs, from its route; "" for what every plan has.
pub fn feature_of(route: &str, method: &str, kind: &str) -> &'static str {
    let route = super::guard::as_desktop(route);
    if route.starts_with("/api/records/:kind") {
        if route.contains("/processes") {
            return "processes";
        }
        if route.ends_with("/marginers") || route.ends_with("/costs") {
            return "marginer";
        }
        // Converting makes an invoice, whatever it is made from.
        if route.ends_with("/convert") {
            return "invoices";
        }
        return kind_feature(kind);
    }
    for (m, r, f, exact) in ROUTE_FEATURES {
        if (m.is_empty() || m == method) && (route == r || (!exact && route.starts_with(r))) {
            return f;
        }
    }
    ""
}

/// suspended_may: what a suspended account still opens, to read why and report a problem.
pub fn suspended_may(route: &str) -> bool {
    route == "/api/auth/me" || route == "/api/auth/logout" || route == "/api/auth/keep" || route == "/api/live" || route.starts_with("/api/problems") || route.starts_with("/api/account") || route.starts_with("/api/devices")
}

/// desktop_parts_once gives every plan that opened AnnexOne Desktop before its parts were split the four parts, once
/// (marked in meta), so their accounts keep Instant Print, layouts, the scale and the scanner.
pub async fn desktop_parts_once(a: &A) {
    let meta = a.db.collection("meta");
    if !matches!(meta.count(doc! {"_id": "plans-desktop-parts"}).await, Ok(0)) {
        return;
    }
    let res = match a.db.collection("plans").update_many(doc! {"feat": "printing"}, doc! {"$addToSet": {"feat": {"$each": DESKTOP_PARTS.to_vec()}}}).await {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!("plans: giving AnnexOne Desktop's parts to its plans failed: {e}");
            return;
        }
    };
    if let Err(e) = meta.insert_one(doc! {"_id": "plans-desktop-parts", "at": Time::now().bson(), "plans": res.modified}).await {
        tracing::warn!("plans: marking AnnexOne Desktop's parts given failed: {e}");
    }
    if res.modified > 0 {
        tracing::info!("plans: {} plans with AnnexOne Desktop got Instant Print, Print layouts, Weighing scale and Barcode scanner", res.modified);
    }
}
