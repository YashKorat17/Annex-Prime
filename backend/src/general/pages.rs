//! Paged lists (v1.68): GET /api/page/{kind} answers one page of a list (15 rows by default, at most 100; all=1 for
//! an export, at most 5000) with its total and the counts its tabs show, filtered, searched and sorted here, so the
//! app no longer downloads every record of a list (pages of 2000) to page it itself.
//!
//! Each company's lists are held in RAM (TENANTS): read whole from MongoDB the first time, then kept current with what
//! changed since (the tid_1_u_at_1 index, as the app's own delta loads), checked when the company's list version
//! (Redis lver, moved by every save in this server) changes or every 5 seconds. A request waits only for the lists it
//! needs, read side by side. A list is read whole again every 6 hours; a company nobody uses leaves RAM (ram.rs), and
//! the ones used least recently do past MAX_DOCS documents. Rows answer as the
//! records API's JSON (rowjson.rs) plus what the app worked out from other lists: an invoice's paid state (settle.rs), a
//! customer's credit score, a product's low flag and the racks holding it.

use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use bson::{Bson, DateTime as BsonDateTime, Document};
use dashmap::DashMap;
use rustc_hash::FxHashMap;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use tokio::sync::{Mutex, OwnedMutexGuard};

use crate::auth::{fail_resp, load_company};
use crate::docdb::{encode_datetime_key, encode_str_key};
use crate::models::RangeGroup;
use crate::general::contact_list::Book;
use crate::general::rowjson;
use crate::general::handlers::AppState;
use crate::models::metal_from_bson;
use crate::ops::{ist_today, AppErr};
use crate::general::records_ext::{auth_kind, gbool, gi64, gstr, load_name_maps};
use crate::general::settle::{self, Settled};

/// The lists a page can ask for (the app's record kinds).
pub(super) const KINDS: [&str; 13] = ["customers", "products", "racks", "invoices", "retail", "estimates", "orders", "payments", "expenses", "commodities", "employees", "works", "wages"];
/// Every save stamps u_at, deletes and settlements too, so catching up misses nothing; this is only for a change made in
/// the database by hand.
const WHOLE_AGAIN: Duration = Duration::from_secs(6 * 3600);
/// The documents RAM holds for all companies together before the least recently used companies leave.
const MAX_DOCS: usize = 400_000;

#[derive(Default)]
pub(crate) struct Table {
    docs: FxHashMap<String, Arc<Document>>,
    sorted: Vec<Arc<Document>>,
    dirty: bool,
    synced_ms: i64,
    full_at: Option<Instant>,
    lver: Option<String>,
    checked: Option<Instant>,
    /// The company's `ver` as this list last changed.
    moved: u64,
}

#[derive(Default)]
pub(crate) struct Tenant {
    tables: FxHashMap<&'static str, Table>,
    used: Option<Instant>,
    ver: u64,
    held: usize,
    settled: Option<(u64, Arc<FxHashMap<String, Settled>>)>,
    by_party: Option<(u64, Arc<FxHashMap<String, Vec<(bool, Arc<Document>)>>>)>,
    /// The Contacts page's joined list (contact_list.rs), one for each set of lists a role may read.
    people: FxHashMap<Vec<&'static str>, Arc<Book>>,
}

static TENANTS: LazyLock<DashMap<String, Arc<Mutex<Tenant>>>> = LazyLock::new(DashMap::new);

fn live(d: &Document, tid: &str) -> bool {
    gstr(d, "tid") == tid && !gbool(d, "is_delete") && !gbool(d, "is_settle")
}

pub(super) fn c_at(d: &Document) -> i64 {
    d.get_datetime("c_at").map(|t| t.timestamp_millis()).unwrap_or(0)
}

async fn read_whole(state: &AppState, tid: &str, kind: &str) -> anyhow::Result<Table> {
    let started = chrono::Utc::now().timestamp_millis();
    let rows = state.db.find_docs_by_tid(&state.db.main_db, kind, tid).await?;
    let docs = rows.into_iter().filter(|(d, _)| live(d, tid)).map(|(d, _)| (gstr(&d, "_id"), Arc::new(d))).collect();
    Ok(Table { docs, sorted: Vec::new(), dirty: true, synced_ms: started, full_at: Some(Instant::now()), ..Default::default() })
}

/// What changed in a list since it was last read, 30 seconds back so a save that committed late still comes in.
async fn catch_up(state: &AppState, tid: &str, kind: &str, t: &mut Table) -> anyhow::Result<bool> {
    let started = chrono::Utc::now().timestamp_millis();
    let since = encode_datetime_key(BsonDateTime::from_millis(t.synced_ms - 30_000));
    let rows = state.db.query_idx_docs(&state.db.main_db, kind, "tid_1_u_at_1", encode_str_key(tid), Some(since), None, false, false, Some(2001)).await?;
    if rows.len() > 2000 {
        *t = read_whole(state, tid, kind).await?;
        return Ok(true);
    }
    let mut changed = false;
    for (d, _) in rows {
        if gstr(&d, "tid") != tid {
            continue;
        }
        let id = gstr(&d, "_id");
        if live(&d, tid) {
            t.docs.insert(id, Arc::new(d));
        } else {
            t.docs.remove(&id);
        }
        changed = true;
    }
    t.synced_ms = started;
    t.dirty |= changed;
    Ok(changed)
}

/// current is a list as of the list version lver: as held, caught up, or read whole. Says whether it changed, and
/// whether it was read whole.
async fn current(state: &AppState, tid: &str, kind: &'static str, held: Option<Table>, lver: &Option<String>) -> anyhow::Result<(&'static str, Table, bool, bool)> {
    let held = held.filter(|t| t.full_at.is_some_and(|f| f.elapsed() < WHOLE_AGAIN));
    let whole = held.is_none();
    let mut changed = whole;
    let mut t = match held {
        Some(t) => t,
        None => read_whole(state, tid, kind).await?,
    };
    if !whole {
        if (lver.is_none() || *lver == t.lver) && t.checked.is_some_and(|c| c.elapsed() < Duration::from_secs(5)) {
            return Ok((kind, t, false, false));
        }
        changed = catch_up(state, tid, kind, &mut t).await?;
    }
    t.lver.clone_from(lver);
    t.checked = Some(Instant::now());
    Ok((kind, t, changed, whole))
}

/// The company's lists in RAM, current, with those `need` names loaded; locked while the request reads them.
pub(crate) async fn tenant(state: &AppState, tid: &str, need: &[&'static str]) -> anyhow::Result<OwnedMutexGuard<Tenant>> {
    super::ram::touch(tid);
    let slot = TENANTS.entry(tid.to_string()).or_default().value().clone();
    let mut t = slot.lock_owned().await;
    let lver = state.redis.list_version(tid).await;
    let mut reads = Vec::with_capacity(need.len());
    for k in need {
        let held = t.tables.remove(k);
        reads.push(current(state, tid, k, held, &lver));
    }
    let mut read = false;
    for done in futures::future::join_all(reads).await {
        // A list that could not be read is out of RAM, and read whole when next asked for.
        let (k, mut tb, changed, whole) = done?;
        t.ver += u64::from(changed);
        if changed {
            tb.moved = t.ver;
        }
        t.tables.insert(k, tb);
        read |= whole;
    }
    t.used = Some(Instant::now());
    t.held = t.tables.values().map(|x| x.docs.len()).sum();
    if read {
        evict();
    }
    Ok(t)
}

/// held is the company's lists in RAM, current, of those kinds that are there already; None when none is. It reads no
/// list whole: for names, which are read one by one otherwise.
pub(crate) async fn held(state: &AppState, tid: &str, kinds: &[&'static str]) -> Option<OwnedMutexGuard<Tenant>> {
    let slot = TENANTS.get(tid).map(|e| e.value().clone())?;
    let have: Vec<&'static str> = {
        let t = slot.lock().await;
        kinds.iter().copied().filter(|k| t.tables.contains_key(k)).collect()
    };
    if have.is_empty() { None } else { tenant(state, tid, &have).await.ok() }
}

impl Tenant {
    /// doc is one live record of a list in RAM.
    pub(crate) fn doc(&self, kind: &str, id: &str) -> Option<&Arc<Document>> {
        self.tables.get(kind).and_then(|t| t.docs.get(id))
    }

    /// moved is a number that grows whenever one of these lists changes: what is worked out from them stands while it is the same.
    pub(super) fn moved(&self, kinds: &[&'static str]) -> u64 {
        kinds.iter().filter_map(|k| self.tables.get(k)).map(|t| t.moved).max().unwrap_or(0)
    }

    /// people is the Contacts page's list as last made from these lists, and keep_people puts a new one in its place.
    pub(super) fn people(&self, kinds: &[&'static str]) -> Option<&Arc<Book>> {
        self.people.get(kinds)
    }
    pub(super) fn keep_people(&mut self, kinds: Vec<&'static str>, list: Arc<Book>) {
        self.people.insert(kinds, list);
    }
}

/// drop_people lets go of a company's Contacts lists held here.
pub(super) async fn drop_people(tid: &str) {
    let slot = TENANTS.get(tid).map(|e| e.value().clone());
    if let Some(slot) = slot {
        slot.lock().await.people.clear();
    }
}

/// list is every live record of one kind, newest first, as the records API sorts them.
pub(crate) async fn list(state: &AppState, tid: &str, kind: &'static str) -> anyhow::Result<Vec<Arc<Document>>> {
    Ok(list_of(&mut *tenant(state, tid, &[kind]).await?, kind))
}

/// payers is how each customer pays in one metal, by customer ID, as the customer list shows it (settle.rs payer).
pub(crate) async fn payers(state: &AppState, tid: &str, metal: &str) -> anyhow::Result<std::collections::HashMap<String, settle::Payer>> {
    let parties = by_party(&mut *tenant(state, tid, &["invoices", "payments"]).await?);
    let today = ist_today();
    Ok(parties.iter().map(|(id, docs)| (id.clone(), settle::payer(docs, metal, &today))).collect())
}

/// forget lets go of a company's lists, or with no company of all of them.
pub(crate) fn forget(tid: &str) {
    if tid.is_empty() {
        TENANTS.clear();
    } else {
        TENANTS.remove(tid);
    }
}

/// docs_of hands another module (desktopdata.rs, AnnexOne Desktop's data) a company's live records of some kinds as this
/// cache holds them, caught up like a list page's, without holding the company's lock while they are read.
pub(crate) async fn docs_of(state: &AppState, tid: &str, kinds: &[&'static str]) -> anyhow::Result<FxHashMap<&'static str, Vec<Arc<Document>>>> {
    let t = tenant(state, tid, kinds).await?;
    Ok(kinds.iter().map(|k| (*k, t.tables.get(k).map(|x| x.docs.values().cloned().collect()).unwrap_or_default())).collect())
}

/// Past MAX_DOCS, the companies used least recently leave RAM (one in use now stays; it is read again when asked).
fn evict() {
    let mut list: Vec<(Instant, String, usize)> = TENANTS
        .iter()
        .filter_map(|e| e.value().try_lock().ok().map(|t| (t.used.unwrap_or_else(Instant::now), e.key().clone(), t.held)))
        .collect();
    let mut total: usize = list.iter().map(|x| x.2).sum();
    if total <= MAX_DOCS {
        return;
    }
    list.sort_by_key(|x| x.0);
    for (_, tid, n) in list {
        if total <= MAX_DOCS * 3 / 4 {
            break;
        }
        TENANTS.remove(&tid);
        total = total.saturating_sub(n);
    }
}

/// A list in the records API's order: newest saved first, then by ID.
pub(crate) fn rows(tb: &mut Table) -> Vec<Arc<Document>> {
    if tb.dirty {
        let mut v: Vec<(i64, Arc<Document>)> = tb.docs.values().map(|d| (c_at(d), d.clone())).collect();
        v.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| gstr(&a.1, "_id").cmp(&gstr(&b.1, "_id"))));
        tb.sorted = v.into_iter().map(|x| x.1).collect();
        tb.dirty = false;
    }
    tb.sorted.clone()
}

pub(super) fn list_of(t: &mut Tenant, kind: &str) -> Vec<Arc<Document>> {
    t.tables.get_mut(kind).map(rows).unwrap_or_default()
}

/// Every posted invoice's paid state, worked out again only when a list changed.
pub(crate) fn settled(t: &mut Tenant) -> Arc<FxHashMap<String, Settled>> {
    if let Some((v, s)) = &t.settled {
        if *v == t.ver {
            return s.clone();
        }
    }
    let (invoices, payments) = (list_of(t, "invoices"), list_of(t, "payments"));
    let customers: FxHashMap<String, Arc<Document>> = t.tables.get("customers").map(|x| x.docs.clone()).unwrap_or_default();
    let s = Arc::new(settle::invoice_states(&invoices, &payments, &customers));
    t.settled = Some((t.ver, s.clone()));
    s
}

/// Each customer's invoices and payments, oldest saved first, for their credit score.
pub(super) fn by_party(t: &mut Tenant) -> Arc<FxHashMap<String, Vec<(bool, Arc<Document>)>>> {
    if let Some((v, s)) = &t.by_party {
        if *v == t.ver {
            return s.clone();
        }
    }
    let mut out: FxHashMap<String, Vec<(bool, Arc<Document>)>> = FxHashMap::default();
    for (inv, kind) in [(true, "invoices"), (false, "payments")] {
        for d in list_of(t, kind).into_iter().rev() {
            let party = gstr(&d, "cus_id");
            if !party.is_empty() {
                out.entry(party).or_default().push((inv, d));
            }
        }
    }
    let s = Arc::new(out);
    t.by_party = Some((t.ver, s.clone()));
    s
}

#[derive(Deserialize, Default)]
pub struct PageQuery {
    page: Option<usize>,
    limit: Option<usize>,
    q: Option<String>,
    metal: Option<String>,
    filter: Option<String>,
    stage: Option<String>,
    from: Option<String>,
    to: Option<String>,
    category: Option<String>,
    sort: Option<String>,
    progress: Option<String>,
    side: Option<String>,
    customer: Option<String>,
    all: Option<String>,
}

/// types.ts inMetal: the records of the metal the app works in (a customer who deals in it; anything of no metal).
fn in_metal(kind: &str, d: &Document, metal: &str) -> bool {
    match kind {
        "customers" => d.get_array("cs").map(|a| a.iter().filter_map(Bson::as_str).any(|m| metal_from_bson(m) == metal)).unwrap_or(false),
        "employees" if gstr(d, "e_type") == "self" => true,
        "products" | "racks" | "invoices" | "retail" | "estimates" | "orders" | "payments" | "commodities" | "expenses" | "employees" | "works" | "wages" => settle::metal(d) == metal,
        _ => true,
    }
}

fn stock_total(d: &Document) -> i64 {
    d.get_array("stk").map(|a| a.iter().filter_map(Bson::as_document).map(|s| gi64(s, "wt")).sum()).unwrap_or(0)
}

/// types.ts limitState: a customer past a credit or debit limit, in money or in this metal's fine, near one (four fifths
/// of it used) or neither. As there, a customer's credit limits count and a vendor's debit limits; blank is both, which
/// has the two.
fn limit_state(c: &Document, metal: &str) -> &'static str {
    let (paise, fine) = (settle::amount_of(c, metal), settle::fine_of(c, metal));
    let per = |k: &str| c.get_document(k).ok().map(|m| gi64(m, metal)).unwrap_or(0);
    let (cr, dr, crf, drf) = (gi64(c, "cr_lim"), gi64(c, "dr_lim"), per("cr_fine"), per("dr_fine"));
    let kind = gstr(c, "p_type");
    let mut limits = Vec::with_capacity(4);
    if kind != "vendor" {
        limits.extend([(paise, cr), (fine, crf)]);
    }
    if kind != "customer" {
        limits.extend([(-paise, dr), (-fine, drf)]);
    }
    limits.retain(|(_, limit)| *limit > 0);
    if limits.iter().any(|(used, limit)| used > limit) {
        "over"
    } else if limits.iter().any(|(used, limit)| i128::from(*used) * 5 >= i128::from(*limit) * 4) {
        "near"
    } else {
        "active"
    }
}

/// listed_fields names what a list's row holds: what its table and its card on a phone show, search highlights (types.ts
/// searchWords), and its menu, export and bulk edit read (Records.svelte, rowmenu.ts). A row comes with these alone (v2.09) and says so
/// (rowjson::part): opening, editing, printing or converting it asks for the record itself. The second list is what each line of
/// a bill holds here: its fine, which the row adds up. None: a list the app reads whole.
fn listed_fields(kind: &str) -> Option<(&'static [&'static str], &'static [&'static str])> {
    let fine: &'static [&'static str] = &["metal", "fineMg"];
    Some(match kind {
        "customers" => (
            &[
                "code", "name", "businessName", "email", "phones", "address", "city", "gstin", "username", "category", "group", "qrCode", "metal", "metals", "status", "date", "partyType", "creditLimitPaise",
                "debitLimitPaise", "creditFineMg", "debitFineMg", "closingAmounts", "closingFine", "closingFineGoldMg", "closingFineSilverMg",
            ],
            &[],
        ),
        "products" => (&["code", "name", "category", "group", "purity", "hsn", "qrCode", "metal", "status", "date", "images", "stocks", "minStockMg", "saleRatePaise", "sell"], &[]),
        "invoices" => (&["code", "name", "date", "dueDate", "type", "noTax", "status", "metal", "customerId", "weightMg", "amountPaise", "paidPaise", "balance", "aesTo", "touchWait", "afterTouch", "lines"], fine),
        "payments" => (
            &["code", "name", "date", "direction", "method", "status", "metal", "customerId", "weightMg", "amountPaise", "fineMg", "cutFineMg", "cutPaise", "ratePaise", "parts", "balance", "aesTo"],
            &[],
        ),
        "orders" => (&["code", "name", "date", "dueDate", "type", "status", "metal", "customerId", "weightMg", "amountPaise", "invoiceIds", "convertedId", "aesTo", "lines"], fine),
        "estimates" => (&["code", "name", "date", "dueDate", "type", "noTax", "status", "metal", "customerId", "weightMg", "amountPaise", "convertedId", "lines"], fine),
        "expenses" => (&["code", "name", "category", "date", "direction", "method", "status", "metal", "customerId", "weightMg", "amountPaise"], &[]),
        // The header's low racks (RackAlerts.svelte).
        "racks" => (&["code", "name", "group", "qrCode", "metal", "status", "box", "temp", "rackQty", "minStockMg", "weightMg", "rackItems"], &[]),
        _ => return None,
    })
}

/// GET /api/page/{kind}: one page of a list, as the list page of the app shows it (Records.svelte).
pub async fn get_page(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(kind): Path<String>, Query(q): Query<PageQuery>) -> Response {
    let Some(kind) = KINDS.iter().copied().find(|k| *k == kind) else { return fail_resp(404, "Unknown module") };
    let actor = match auth_kind(&state, &Method::GET, &headers, kind, false).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    // A whole list (an export, labels of all listed) is heavy work: it takes one of the seats for heavy reads while it is
    // written, and a person asks for thirty a minute at most.
    let export = q.all.as_deref() == Some("1");
    let mut _seat = None;
    if export {
        if let Err(r) = crate::auth::enforce_rate_limit_named(&actor, "page-all", 30, 60, &state.redis).await {
            return r;
        }
        if let Some(a) = super::live::app() {
            _seat = match super::guard::take_seat(&a).await {
                Ok(p) => Some(p),
                Err(r) => return r,
            };
        }
    }
    let tid = actor.tenant_id.clone();
    let co = match load_company(&state.db, &state.auth, &tid).await {
        Ok(c) => c,
        Err(e) => return AppErr::Internal(e).into_response("page_company"),
    };
    let metal = q.metal.as_deref().map(str::trim).filter(|m| !m.is_empty()).map(String::from).unwrap_or_else(|| if co.default_metal.is_empty() { "Gold".into() } else { co.default_metal.clone() });
    let imitation = co.is_imitation(&metal);
    let text = q.q.as_deref().unwrap_or("").trim().to_lowercase();
    if text.chars().count() > 100 {
        return fail_resp(400, "Search is too long");
    }
    // The lists a page's figures come from: an invoice's paid state reads payments and customers' balances, a
    // customer's credit score their bills and payments, a product its racks, a bill or work its party's name.
    let need: Vec<&'static str> = match kind {
        "invoices" | "customers" => vec!["invoices", "payments", "customers"],
        "payments" | "retail" | "estimates" | "orders" => vec![kind, "customers"],
        "products" => vec!["products", "racks"],
        "works" | "wages" => vec![kind, "employees"],
        _ => vec![kind],
    };
    let mut t = match tenant(&state, &tid, &need).await {
        Ok(t) => t,
        Err(e) => return AppErr::Internal(e).into_response("page_lists"),
    };
    let states = if kind == "invoices" { Some(settled(&mut t)) } else { None };
    let parties = if kind == "customers" { Some(by_party(&mut t)) } else { None };
    // Names to search by: the party of a bill or payment, the employee of a work.
    let party_names: FxHashMap<String, String> = {
        let of = if kind == "works" || kind == "wages" { "employees" } else { "customers" };
        if text.is_empty() || !matches!(kind, "invoices" | "retail" | "estimates" | "orders" | "payments" | "works" | "wages") {
            FxHashMap::default()
        } else {
            t.tables.get(of).map(|x| x.docs.iter().map(|(id, d)| (id.clone(), gstr(d, "name"))).collect()).unwrap_or_default()
        }
    };
    let racks = if kind == "products" { list_of(&mut t, "racks") } else { Vec::new() };
    let all_rows = list_of(&mut t, kind);
    drop(t);

    let settings_low = co.rack_low_mg;
    let status_of = |d: &Document| -> String {
        match kind {
            "products" => if gi64(d, "min_wt") > 0 && stock_total(d) <= gi64(d, "min_wt") { "low".into() } else { "ok".into() },
            "customers" => limit_state(d, &metal).into(),
            "commodities" => gstr(d, "dir"),
            "invoices" => match states.as_ref().and_then(|s| s.get(&gstr(d, "_id"))) {
                Some(s) if matches!(gstr(d, "status").as_str(), "issued" | "partial" | "paid") => settle::bill_status(s).into(),
                _ => gstr(d, "status"),
            },
            "racks" => {
                let limit = if gi64(d, "min_wt") > 0 { gi64(d, "min_wt") } else { settings_low };
                if !gbool(d, "box") && gstr(d, "r_qty") != "piece" && limit > 0 && gi64(d, "wt") <= limit { "low".into() } else { gstr(d, "status") }
            }
            _ => gstr(d, "status"),
        }
    };
    let main_bal = |c: &Document| if imitation { settle::amount_of(c, &metal) } else { settle::fine_of(c, &metal) };
    let done = |d: &Document| gstr(d, "status") == "completed" || !gstr(d, "conv_id").is_empty();
    let progress_of = |d: &Document| if done(d) { "completed" } else if gstr(d, "status") == "cancelled" { "cancelled" } else { "unfinished" };

    // The metal the app works in, then the side of orders (received or sent).
    let scoped: Vec<Arc<Document>> = all_rows.into_iter().filter(|d| in_metal(kind, d, &metal)).collect();
    let mut counts = Map::new();
    if kind == "orders" {
        let sent = scoped.iter().filter(|d| gstr(d, "type") == "purchase").count();
        counts.insert("received".into(), json!(scoped.len() - sent));
        counts.insert("sent".into(), json!(sent));
    }
    let side_sent = q.side.as_deref() == Some("sent");
    let side: Vec<Arc<Document>> = scoped.into_iter().filter(|d| kind != "orders" || (gstr(d, "type") == "purchase") == side_sent).collect();
    if kind == "orders" {
        for p in ["unfinished", "completed", "cancelled"] {
            counts.insert(p.into(), json!(side.iter().filter(|d| progress_of(d) == p).count()));
        }
    }
    if kind == "invoices" {
        let pending = side.iter().filter(|d| gstr(d, "status") == "draft").count();
        counts.insert("pending".into(), json!(pending));
        counts.insert("confirmed".into(), json!(side.len() - pending));
    }
    // The list's tab: orders by progress, invoices by stage.
    let progress = q.progress.as_deref().unwrap_or("all");
    let stage = q.stage.as_deref().unwrap_or("all");
    let tabbed: Vec<Arc<Document>> = side
        .into_iter()
        .filter(|d| match kind {
            "orders" if progress != "all" => progress_of(d) == progress,
            "invoices" if stage != "all" => (gstr(d, "status") == "draft") == (stage == "pending"),
            _ => true,
        })
        .collect();
    if kind == "customers" {
        let (mut rec, mut pay) = (0, 0);
        for d in &tabbed {
            let v = main_bal(d);
            if v > 0 {
                rec += 1;
            } else if v < 0 {
                pay += 1;
            }
        }
        counts.insert("receivable".into(), json!(rec));
        counts.insert("payable".into(), json!(pay));
    }
    // Products: each category's count (as first spelled), and those with none.
    let mut categories: Vec<(String, usize)> = Vec::new();
    if kind == "products" {
        let mut at: FxHashMap<String, usize> = FxHashMap::default();
        let mut none = 0;
        for d in &tabbed {
            let c = gstr(d, "cat").split_whitespace().collect::<Vec<_>>().join(" ");
            if c.is_empty() {
                none += 1;
                continue;
            }
            match at.get(&c.to_lowercase()) {
                Some(&i) => categories[i].1 += 1,
                None => {
                    at.insert(c.to_lowercase(), categories.len());
                    categories.push((c, 1));
                }
            }
        }
        counts.insert("uncategorized".into(), json!(none));
    }
    let category = q.category.as_deref().unwrap_or("all");
    let cat_rows: Vec<Arc<Document>> = tabbed
        .iter()
        .filter(|d| kind != "products" || category == "all" || if category == "__none__" { gstr(d, "cat").trim().is_empty() } else { gstr(d, "cat").trim().eq_ignore_ascii_case(category.trim()) })
        .cloned()
        .collect();
    // The statuses the filter offers, over the list as the tabs leave it.
    let mut statuses: FxHashMap<String, usize> = FxHashMap::default();
    for d in &cat_rows {
        *statuses.entry(status_of(d)).or_default() += 1;
    }
    let from = q.from.as_deref().unwrap_or("");
    let to = q.to.as_deref().unwrap_or("");
    let filter = q.filter.as_deref().unwrap_or("all");
    let customer = q.customer.as_deref().unwrap_or("");
    let search_of = |d: &Document| -> String {
        let items: Vec<String> = d.get_array("r_items").map(|a| a.iter().filter_map(Bson::as_document).map(|i| gstr(i, "pro_id")).collect()).unwrap_or_default();
        let phones: Vec<String> = d.get_array("phones").map(|a| a.iter().filter_map(Bson::as_str).map(String::from).collect()).unwrap_or_default();
        let party = party_names.get(&gstr(d, "cus_id")).cloned().unwrap_or_default();
        format!("{} {} {} {} {} {} {} {} {} {} {} {}", gstr(d, "name"), gstr(d, "code"), items.join(" "), party, gstr(d, "bus_n"), phones.join(" "), gstr(d, "email"), gstr(d, "cat"), gstr(d, "grp"), gstr(d, "hsn"), gstr(d, "qr"), gstr(d, "city")).to_lowercase()
    };
    // Every word of a search must be in the row, in any order, so a name typed in another order still finds it.
    let words: Vec<&str> = text.split_whitespace().collect();
    let months = if kind == "expenses" && !export { expense_months(&cat_rows) } else { Value::Null };
    let mut picked: Vec<Arc<Document>> = cat_rows
        .into_iter()
        .filter(|d| {
            (filter == "all"
                || status_of(d) == filter
                || (kind == "invoices" && ((filter == "tax" && !gbool(d, "no_tax")) || (filter == "notax" && gbool(d, "no_tax"))))
                || (kind == "expenses" && ((filter == "income" && gstr(d, "dir") == "income") || (filter == "expense" && gstr(d, "dir") != "income")))
                || (kind == "customers" && ((filter == "receivable" && main_bal(d) > 0) || (filter == "payable" && main_bal(d) < 0))))
                && (from.is_empty() || gstr(d, "date").as_str() >= from)
                && (to.is_empty() || gstr(d, "date").as_str() <= to)
                && (customer.is_empty() || gstr(d, "cus_id") == customer)
                && (words.is_empty() || { let hay = search_of(d); words.iter().all(|w| hay.contains(w)) })
        })
        .collect();
    // Order: a search puts an exact code or QR first, then names starting with it; customers by fine (or name);
    // low racks first, lightest on top; anything else newest first, as the records API lists it.
    if !text.is_empty() {
        let rank = |d: &Document| if gstr(d, "code").to_lowercase() == text || gstr(d, "qr").to_lowercase() == text { 0 } else if gstr(d, "name").to_lowercase().starts_with(&text) { 1 } else { 2 };
        picked.sort_by_key(|d| rank(d));
    } else if kind == "customers" {
        if q.sort.as_deref() == Some("name") {
            picked.sort_by_key(|d| gstr(d, "name").to_lowercase());
        } else {
            picked.sort_by(|a, b| {
                let (x, y) = (main_bal(a), main_bal(b));
                match filter {
                    "payable" => x.cmp(&y),
                    "receivable" => y.cmp(&x),
                    _ => y.abs().cmp(&x.abs()).then(y.cmp(&x)),
                }
            });
        }
    } else if kind == "racks" {
        picked.sort_by_key(|d| {
            let low = status_of(d) == "low";
            (!low, if low { gi64(d, "wt") } else { 0 })
        });
    }
    // Expenses and incomes: money in and out of what is listed.
    if kind == "expenses" {
        let (mut inn, mut out) = (0i64, 0i64);
        for d in &picked {
            if gstr(d, "dir") == "income" { inn += gi64(d, "amt") } else { out += gi64(d, "amt") }
        }
        counts.insert("inPaise".into(), json!(inn));
        counts.insert("outPaise".into(), json!(out));
    }
    // Products: what the stock of those listed costs, each at its purchase rate, or its category's default price without
    // one. Stock counted in pieces has no weight, and its rate is for a piece.
    if kind == "products" {
        let (mut cost, mut unpriced) = (0i128, 0usize);
        for d in &picked {
            let rate = Some(gi64(d, "p_rate")).filter(|r| *r != 0).unwrap_or_else(|| co.category_price(&gstr(d, "cat")));
            let stocks = d.get_array("stk").ok().into_iter().flatten().filter_map(Bson::as_document);
            let (wt, pcs) = stocks.fold((0i64, 0i64), |(w, p), s| (w + gi64(s, "wt"), p + gi64(s, "pcs")));
            if rate == 0 {
                unpriced += usize::from(wt > 0 || pcs > 0);
            } else if wt > 0 {
                cost += i128::from(wt) * i128::from(rate) / 1000;
            } else {
                cost += i128::from(pcs.max(0)) * i128::from(rate);
            }
        }
        counts.insert("costPaise".into(), json!(i64::try_from(cost).unwrap_or(i64::MAX)));
        counts.insert("unpriced".into(), json!(unpriced));
    }
    let total = picked.len();
    let limit = if export { 5000 } else { q.limit.unwrap_or(15).clamp(1, 100) };
    let last = total.div_ceil(limit).max(1);
    let page = q.page.unwrap_or(1).clamp(1, last);
    let docs: Vec<Arc<Document>> = picked.into_iter().skip((page - 1) * limit).take(limit).collect();

    // The page's rows as the records API answers them, with their names and what the app works out for them.
    // Of a row cut to its fields only the party and what lies on a rack have a name to find.
    let shown = listed_fields(kind);
    let plain: Vec<Document> = docs
        .iter()
        .map(|d| match shown {
            Some(_) => ["cus_id", "aes_to", "r_items"].iter().filter_map(|k| d.get(*k).map(|v| (k.to_string(), v.clone()))).collect(),
            None => (**d).clone(),
        })
        .collect();
    let names = load_name_maps(&state, &tid, &plain).await;
    let companies = company_names(&state, &plain).await;
    let today = ist_today();
    // What each product of the page lies on, from one walk over the racks: looking through every rack's lines for each of
    // an export's 5,000 products held a thread for minutes.
    let mut on_racks: FxHashMap<String, Vec<Value>> = FxHashMap::default();
    if kind == "products" && crate::auth::can_read(&actor.role, "racks") {
        let mut here: FxHashMap<String, (i64, i64)> = docs.iter().map(|d| (gstr(d, "_id"), (0, 0))).collect();
        for r in &racks {
            let mut touched: Vec<String> = Vec::new();
            for i in r.get_array("r_items").ok().into_iter().flatten().filter_map(Bson::as_document) {
                let Ok(pid) = i.get_str("pro_id") else { continue };
                let Some(e) = here.get_mut(pid) else { continue };
                e.0 += gi64(i, "wt");
                e.1 += gi64(i, "pcs");
                touched.push(pid.to_string());
            }
            for pid in touched {
                let Some(e) = here.get_mut(&pid) else { continue };
                let (w, p) = std::mem::take(e);
                if w > 0 || p > 0 {
                    on_racks.entry(pid).or_default().push(json!({ "rack": { "id": gstr(r, "_id"), "name": gstr(r, "name"), "code": gstr(r, "code") }, "weightMg": w, "pieces": p }));
                }
            }
        }
    }
    let credit = ["invoices", "payments"].iter().all(|k| crate::auth::can_read(&actor.role, k));
    let mut data = Vec::with_capacity(docs.len());
    for d in &docs {
        let mut m = match shown {
            Some((fields, lines)) => rowjson::part(kind, d, fields, lines),
            None => rowjson::record(kind, d),
        };
        rowjson::name(kind, d, &mut m, &names, &companies);
        match kind {
            "invoices" => {
                m.insert("payState".into(), json!(status_of(d)));
            }
            // How a customer pays is read off their bills and payments, so it takes the right to those.
            "customers" if credit => {
                let mine = parties.as_ref().and_then(|p| p.get(&gstr(d, "_id"))).map(Vec::as_slice).unwrap_or(&[]);
                m.insert("credit".into(), settle::credit_score(mine, &metal, &today));
            }
            "products" => {
                m.insert("racksHeld".into(), Value::Array(on_racks.remove(&gstr(d, "_id")).unwrap_or_default()));
            }
            _ => {}
        }
        data.push(Value::Object(m));
    }
    let mut data = Value::Array(data);
    rowjson::hide_pay(&actor.role, kind, &mut data);
    let mut reply = json!({
        "message": format!("{total} {kind} found"), "data": data, "total": total, "page": page, "limit": limit,
        "counts": counts, "statuses": statuses,
    });
    if !months.is_null() {
        reply["months"] = months;
    }
    if kind == "products" {
        reply["categories"] = Value::Array(categories.into_iter().map(|(n, c)| json!({ "name": n, "count": c })).collect());
    }
    (StatusCode::OK, axum::Json(reply)).into_response()
}

/// expense_months is every month's money in and out over all the expenses and incomes, whatever is searched for or picked in
/// the list, newest first: `{month: "2026-12", inPaise, outPaise, count, cats: [{name, inPaise, outPaise, count}]}`, its
/// categories by the money that went through them.
fn expense_months(rows: &[Arc<Document>]) -> Value {
    #[derive(Default)]
    struct Sum {
        inn: i64,
        out: i64,
        count: usize,
    }
    impl Sum {
        fn add(&mut self, income: bool, amount: i64) {
            if income { self.inn += amount } else { self.out += amount }
            self.count += 1;
        }
    }
    // A category goes by its name in small letters, and shows as it was first typed.
    #[derive(Default)]
    struct Month {
        sum: Sum,
        cats: BTreeMap<String, (String, Sum)>,
    }
    let mut months: BTreeMap<String, Month> = BTreeMap::new();
    for d in rows {
        let date = gstr(d, "date");
        let Some(month) = date.get(..7) else { continue };
        let (income, amount) = (gstr(d, "dir") == "income", gi64(d, "amt"));
        let cat = gstr(d, "cat").split_whitespace().collect::<Vec<_>>().join(" ");
        let m = months.entry(month.to_string()).or_default();
        m.sum.add(income, amount);
        m.cats.entry(cat.to_lowercase()).or_insert_with(|| (cat, Sum::default())).1.add(income, amount);
    }
    let list = months.into_iter().rev().map(|(month, Month { sum, cats })| {
        let mut cats: Vec<(String, Sum)> = cats.into_values().collect();
        cats.sort_by_key(|(_, s)| std::cmp::Reverse(s.inn + s.out));
        let cats: Vec<Value> = cats.iter().map(|(name, s)| json!({ "name": name, "inPaise": s.inn, "outPaise": s.out, "count": s.count })).collect();
        json!({ "month": month, "inPaise": sum.inn, "outPaise": sum.out, "count": sum.count, "cats": cats })
    });
    Value::Array(list.collect())
}

/// The names of the companies AES bills went to (aes_to), which belong to no one company.
pub(super) async fn company_names(state: &AppState, docs: &[Document]) -> FxHashMap<String, String> {
    let ids: Vec<Vec<u8>> = docs.iter().map(|d| gstr(d, "aes_to")).filter(|s| !s.is_empty()).map(|s| encode_str_key(&s)).collect();
    let mut out = FxHashMap::default();
    if ids.is_empty() {
        return out;
    }
    if let Ok(rows) = state.db.batch_get_docs(&state.db.main_db, "companies", &ids).await {
        for (_, raw, _) in rows {
            if let Ok(d) = bson::deserialize_from_slice::<Document>(&raw) {
                out.insert(gstr(&d, "_id"), gstr(&d, "name"));
            }
        }
    }
    out
}

/// low_product: whether this product is low in the overview's sense, the same test as the app's lowList. It is low when
/// its total stock is at or under its own minimum, or when in some range group of this metal it holds its minimum there
/// or less (its stock lines whose touch is in the group's range, added together). The dashboard is sent only the low
/// products, so it shows the low list without downloading every product; it still loads them all for the low-stock PDF,
/// which needs each group's full membership. mine is the range groups of this metal that hold the product (groups_by_product).
fn low_product(d: &Document, mine: &[&RangeGroup], groups: &[RangeGroup]) -> bool {
    let min = gi64(d, "min_wt");
    if min > 0 && stock_total(d) <= min {
        return true;
    }
    let id = gstr(d, "_id");
    let stocks = d.get_array("stk").ok();
    mine.iter().any(|g| {
        let m = g.min_of(&id);
        if m <= 0 {
            return false;
        }
        let (lo, hi) = group_touch_range(groups, g);
        let held: i64 = stocks.map(|a| a.iter().filter_map(Bson::as_document).filter(|s| { let t = gi64(s, "touch"); t >= lo && t <= hi }).map(|s| gi64(s, "wt")).sum()).unwrap_or(0);
        held <= m
    })
}

/// groups_by_product: the range groups of a metal that each product is in. It is made once for all products: looking through
/// every group again for each of them took a big shop's overview seconds.
fn groups_by_product<'a>(metal: &str, groups: &'a [RangeGroup]) -> FxHashMap<&'a str, Vec<&'a RangeGroup>> {
    let mut of: FxHashMap<&str, Vec<&RangeGroup>> = FxHashMap::default();
    for g in groups.iter().filter(|g| g.metal == metal) {
        for id in &g.product_ids {
            of.entry(id).or_default().push(g);
        }
    }
    of
}

/// group_touch_range: a range group's touch range in basis points, inherited from the nearest ancestor that sets one (a
/// group with no touch of its own counts every touch within its parent's). The whole range when none sets one, matching
/// the app's groupRange and the server's metals.rs. Six levels at most (MAX_RANGE_DEPTH), so a cycle cannot loop here.
fn group_touch_range(groups: &[RangeGroup], g: &RangeGroup) -> (i64, i64) {
    let mut cur = g;
    for _ in 0..=6 {
        if cur.max_touch_bps > 0 {
            return (cur.min_touch_bps, cur.max_touch_bps);
        }
        match groups.iter().find(|p| !cur.parent.is_empty() && p.id == cur.parent) {
            Some(p) => cur = p,
            None => break,
        }
    }
    (0, i64::MAX)
}

/// GET /api/overview?metal=: the Dashboard's figures, so the first page after sign-in needs no whole list: sales and
/// what is still owed on them, what customers owe in money and fine, product stock, the latest invoices and the open
/// orders (5 of each, with their counts), and the products of the metal that are low — on their own or in a range group —
/// as name, minimum and stock alone, so the app shows the low list without downloading every product. The whole product
/// list is still loaded only for the low-stock PDF. Each part only for a role that reads it.
pub async fn get_overview(State(state): State<Arc<AppState>>, headers: HeaderMap, Query(q): Query<PageQuery>) -> Response {
    let actor = match crate::auth::authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = crate::auth::enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await {
        return r;
    }
    if let Err(r) = crate::auth::enforce_plan(&actor, "", &state.db, &state.redis, &state.auth).await {
        return r;
    }
    // Each part for a role that reads it, on a plan that has it.
    let mut open: Vec<&str> = Vec::new();
    for k in ["invoices", "retail", "customers", "products", "orders"] {
        if crate::auth::can_read(&actor.role, k) && crate::auth::enforce_plan(&actor, crate::general::plans::kind_feature(k), &state.db, &state.redis, &state.auth).await.is_ok() {
            open.push(k);
        }
    }
    let can = |k: &str| open.contains(&k);
    let tid = actor.tenant_id.clone();
    let co = match load_company(&state.db, &state.auth, &tid).await {
        Ok(c) => c,
        Err(e) => return AppErr::Internal(e).into_response("overview_company"),
    };
    let metal = q.metal.as_deref().map(str::trim).filter(|m| !m.is_empty()).map(String::from).unwrap_or_else(|| if co.default_metal.is_empty() { "Gold".into() } else { co.default_metal.clone() });
    let mut need: Vec<&'static str> = Vec::new();
    if can("invoices") {
        need.extend(["invoices", "payments", "customers"]);
    }
    if can("invoices") && can("retail") {
        need.push("retail");
    }
    if can("customers") && !need.contains(&"customers") {
        need.push("customers");
    }
    if can("products") {
        need.push("products");
    }
    if can("orders") {
        need.push("orders");
    }
    let mut t = match tenant(&state, &tid, &need).await {
        Ok(t) => t,
        Err(e) => return AppErr::Internal(e).into_response("overview_lists"),
    };
    let states = if can("invoices") { Some(settled(&mut t)) } else { None };
    let of = |t: &mut Tenant, k: &str| -> Vec<Arc<Document>> { if need.contains(&k) { list_of(t, k).into_iter().filter(|d| in_metal(k, d, &metal)).collect() } else { Vec::new() } };
    let (invoices, retail, customers, products, orders) = (of(&mut t, "invoices"), of(&mut t, "retail"), of(&mut t, "customers"), of(&mut t, "products"), of(&mut t, "orders"));
    drop(t);
    let mut out = Map::new();
    if can("invoices") {
        let sales: Vec<&Arc<Document>> = invoices.iter().chain(retail.iter()).filter(|d| gstr(d, "status") != "draft" && matches!(if gstr(d, "type").is_empty() { "sales".to_string() } else { gstr(d, "type") }.as_str(), "sales" | "retail")).collect();
        let amount: i64 = sales.iter().map(|d| gi64(d, "amt")).sum();
        let due: i64 = sales.iter().map(|d| gi64(d, "amt") - gi64(d, "paid")).sum();
        let unpaid = sales.iter().filter(|d| gi64(d, "paid") < gi64(d, "amt")).count();
        out.insert("sales".into(), json!({ "amountPaise": amount, "count": sales.len(), "duePaise": due, "unpaid": unpaid }));
        let latest: Vec<Document> = invoices.iter().take(5).map(|d| (**d).clone()).collect();
        out.insert("invoiceCount".into(), json!(invoices.len()));
        let names = load_name_maps(&state, &tid, &latest).await;
        let companies = company_names(&state, &latest).await;
        let rows: Vec<Value> = latest
            .iter()
            .map(|d| {
                let mut m = rowjson::record("invoices", d);
                rowjson::name("invoices", d, &mut m, &names, &companies);
                let posted = matches!(gstr(d, "status").as_str(), "issued" | "partial" | "paid");
                let st = match states.as_ref().and_then(|s| s.get(&gstr(d, "_id"))) {
                    Some(s) if posted => settle::bill_status(s).to_string(),
                    _ => gstr(d, "status"),
                };
                m.insert("payState".into(), json!(st));
                Value::Object(m)
            })
            .collect();
        out.insert("invoices".into(), Value::Array(rows));
    }
    if can("customers") {
        let owed: i64 = customers.iter().map(|c| settle::amount_of(c, &metal).max(0)).sum();
        let fine: i64 = customers.iter().map(|c| settle::fine_of(c, &metal).max(0)).sum();
        out.insert("customers".into(), json!({ "owedPaise": owed, "fineDueMg": fine, "count": customers.len() }));
    }
    if can("products") {
        let weight: i64 = products.iter().map(|p| stock_total(p)).sum();
        let pieces: i64 = products.iter().map(|p| p.get_array("stk").map(|a| a.iter().filter_map(Bson::as_document).map(|s| gi64(s, "pcs")).sum::<i64>()).unwrap_or(0)).sum();
        // Only the low products go to the browser: it runs the same lowList over them and draws the dashboard's low list.
        // The counts and totals above are over every product, so the stock tiles stay right.
        let grouped = groups_by_product(&metal, &co.range_groups);
        let slim: Vec<Value> = products
            .iter()
            .filter(|p| low_product(p, grouped.get(gstr(p, "_id").as_str()).map(Vec::as_slice).unwrap_or_default(), &co.range_groups))
            .map(|p| {
                let stocks: Vec<Value> = p.get_array("stk").map(|a| a.iter().filter_map(Bson::as_document).map(|s| json!({ "touchBps": gi64(s, "touch"), "weightMg": gi64(s, "wt"), "pieces": gi64(s, "pcs") })).collect()).unwrap_or_default();
                json!({ "id": gstr(p, "_id"), "kind": "products", "name": gstr(p, "name"), "code": gstr(p, "code"), "metal": metal, "minStockMg": gi64(p, "min_wt"), "stocks": stocks })
            })
            .collect();
        out.insert("products".into(), json!({ "count": products.len(), "weightMg": weight, "pieces": pieces, "list": slim }));
    }
    if can("orders") {
        let mut open: Vec<&Arc<Document>> = orders.iter().filter(|d| matches!(gstr(d, "status").as_str(), "open" | "in_progress" | "ready")).collect();
        open.sort_by_key(|d| { let due = gstr(d, "due"); if due.is_empty() { "9".to_string() } else { due } });
        let first: Vec<Document> = open.iter().take(5).map(|d| (***d).clone()).collect();
        let names = load_name_maps(&state, &tid, &first).await;
        let rows: Vec<Value> = first.iter().map(|d| { let mut m = rowjson::record("orders", d); rowjson::name("orders", d, &mut m, &names, &FxHashMap::default()); Value::Object(m) }).collect();
        out.insert("orders".into(), json!({ "count": open.len(), "list": rows }));
    }
    (StatusCode::OK, axum::Json(json!({ "message": "Overview", "data": out }))).into_response()
}
