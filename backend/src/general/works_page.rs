//! The Works page's part of GET /api/page/works (pages.rs): beside one page of works, what the page shows over all of them: how many
//! are on each template's tab, everyone with works and how many of theirs are unfinished, the unfinished ones with the day each should
//! be back, each work's job (the product and step it is for, and what the customer pays for it), and the grouped view, one row a job and
//! employee. The app worked these out from four whole lists before.
//!
//! view=records (the default) answers a page of works, unfinished ones first; view=grouped a page of groups; view=open the unfinished
//! works alone, for those past the first sixty; group=<keys> the works of those groups, the newest first, when one is opened or ticked.

use std::cmp::Ordering;
use std::sync::Arc;

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use bson::{Bson, Document};
use rustc_hash::{FxHashMap, FxHashSet};
use serde_json::{json, Value};

use crate::general::board::due_book;
use crate::general::book::day_string;
use crate::general::handlers::AppState;
use crate::general::pages::{in_metal, write, PageQuery, Tenant};
use crate::general::process::SELF_CUSTOMER;
use crate::general::records_ext::{gbool, gi64, gstr, load_name_maps};
use crate::general::workdue::WorkDue;
use crate::general::workforce::{rate_basis, work_charge};
use crate::models::Company;

/// How many unfinished works come with the page itself; the rest come as many at a time, when asked for.
const OPEN_ROWS: usize = 60;

/// text is a stored text of a document, '' when it has none.
fn text<'a>(d: &'a Document, k: &str) -> &'a str {
    d.get_str(k).unwrap_or_default()
}

/// Jobs is what the works are done for, as far as the role and the plan open it: the products and customers their steps name, and
/// what the works of every step come to.
pub(super) struct Jobs {
    products: FxHashMap<String, Arc<Document>>,
    customers: FxHashMap<String, Arc<Document>>,
    /// Each step's works that share its one price (those without prices of their own, not pending): their amounts, and how many.
    shares: FxHashMap<String, (i64, usize)>,
}

impl Jobs {
    pub(super) fn of<'a>(t: &Tenant, open: &[&str], works: impl Iterator<Item = &'a Arc<Document>>, metal: &str) -> Jobs {
        let mut jobs = Jobs { products: FxHashMap::default(), customers: FxHashMap::default(), shares: FxHashMap::default() };
        let of_metal = |kind: &str, id: &str| t.doc(kind, id).filter(|d| in_metal(kind, d, metal)).cloned();
        for w in works {
            let (step, product) = (text(w, "prc_id"), text(w, "prc_pro"));
            if !step.is_empty() && !gbool(w, "prc_own") && text(w, "status") != "draft" {
                let s = jobs.shares.entry(step.to_string()).or_default();
                s.0 += gi64(w, "amt");
                s.1 += 1;
            }
            if product.is_empty() || !open.contains(&"products") || jobs.products.contains_key(product) {
                continue;
            }
            let Some(p) = of_metal("products", product) else { continue };
            for s in steps(&p) {
                let id = text(s, "cus_id");
                if open.contains(&"customers") && !id.is_empty() && !jobs.customers.contains_key(id) {
                    if let Some(c) = of_metal("customers", id) {
                        jobs.customers.insert(id.to_string(), c);
                    }
                }
            }
            jobs.products.insert(product.to_string(), p);
        }
        jobs
    }

    /// job is the product a work is for and its step there, each when there is one.
    fn job(&self, w: &Document) -> (Option<&Document>, Option<&Document>) {
        let product = self.products.get(text(w, "prc_pro")).map(|p| p.as_ref());
        (product, product.and_then(|p| steps(p).find(|s| text(s, "id") == text(w, "prc_id"))))
    }

    /// customer is the name of who a step is made for; the company itself, and one who is not open here, have none (the app has its own
    /// word for the company).
    fn customer(&self, id: &str) -> String {
        self.customers.get(id).map(|c| gstr(c, "name")).unwrap_or_default()
    }

    /// billed is what a step's customer pays for one work: by the work's own prices or the step's rates as the bill does it
    /// (workforce.rs work_charge), and of a step with one price the work's share by its amount among the step's works. None for a work
    /// on no step, a pending one and the company's own steps (Self), which bill nobody. Mirrors the app's workBilled (types.ts).
    fn billed(&self, co: &Company, w: &Document, step: Option<&Document>) -> Option<i64> {
        let step = step.filter(|s| text(s, "cus_id") != SELF_CUSTOMER && text(w, "status") != "draft")?;
        if gbool(w, "prc_own") || rate_basis(co, text(step, "tpl")) != (false, false) {
            return Some(work_charge(co, step, w, false));
        }
        let amount = gi64(w, "amt");
        let (total, count) = self.shares.get(text(step, "id")).copied().unwrap_or((amount, 1));
        let share = if total != 0 { amount as f64 / total as f64 } else { 1.0 / count as f64 };
        Some((gi64(step, "rate") as f64 * share).round() as i64)
    }
}

/// steps are a product's steps, in order.
fn steps(product: &Document) -> impl Iterator<Item = &Document> {
    product.get_array("prc").ok().into_iter().flatten().filter_map(Bson::as_document)
}

fn pieces(w: &Document) -> i64 {
    w.get_array("w_pcs").ok().into_iter().flatten().filter_map(Bson::as_document).map(|p| gi64(p, "pcs")).sum()
}

/// The weight a work is billed on: its net weight, else the weight given (difference work).
fn weight(w: &Document) -> i64 {
    Some(gi64(w, "net")).filter(|n| *n != 0).unwrap_or_else(|| gi64(w, "wt"))
}

fn commission(w: &Document) -> bool {
    text(w, "type") == "commission"
}

/// on_tab says whether a work is on a tab: a template's, commissions, those on no template there is, or all.
fn on_tab(co: &Company, w: &Document, tab: &str) -> bool {
    match tab {
        "all" => true,
        "commission" => commission(w),
        "none" => !commission(w) && !co.work_templates.iter().any(|t| t.id == text(w, "tpl_id")),
        id => !commission(w) && text(w, "tpl_id") == id,
    }
}

/// Sum is what works come to together. earned is what those with a profit cost, which their profit is counted from.
#[derive(Default)]
struct Sum {
    weight: i64,
    pieces: i64,
    amount: i64,
    billed: i64,
    earned: i64,
}

impl Sum {
    fn add(&mut self, w: &Document, billed: Option<i64>) {
        self.weight += weight(w);
        self.pieces += pieces(w);
        self.amount += gi64(w, "amt");
        if let Some(b) = billed {
            self.billed += b;
            self.earned += gi64(w, "amt");
        }
    }
    fn json(&self) -> Value {
        json!({ "weightMg": self.weight, "pieces": self.pieces, "amountPaise": self.amount, "billedPaise": self.billed, "earnedPaise": self.earned })
    }
}

/// Group is the works one employee does on one product for one customer (or on no product), the newest first. running and done: how
/// many of the steps they are on are in process and done, each once.
struct Group<'a> {
    key: String,
    product: Option<&'a Document>,
    customer: &'a str,
    works: Vec<&'a Document>,
    sum: Sum,
    running: usize,
    done: usize,
}

/// group_key names a work's group, as the app reads it off a work's row too (WorksBoard.svelte).
fn group_key(product: Option<&Document>, step: Option<&Document>, w: &Document) -> String {
    format!("{}|{}|{}", product.map_or("", |p| text(p, "_id")), step.map_or("", |s| text(s, "cus_id")), text(w, "cus_id"))
}

impl Group<'_> {
    /// settle puts the newest work first and counts the steps, once every work is in.
    fn settle(&mut self, jobs: &Jobs) {
        self.works.sort_by(|a, b| text(b, "date").cmp(text(a, "date")));
        let mut seen: FxHashSet<&str> = FxHashSet::default();
        for s in self.works.iter().filter_map(|w| jobs.job(w).1).filter(|s| seen.insert(text(s, "id"))) {
            self.running += usize::from(text(s, "status") == "in-process");
            self.done += usize::from(text(s, "status") == "done");
        }
    }

    /// Every step it is on is done.
    fn finished(&self) -> bool {
        self.done > 0 && self.running == 0
    }

    fn last(&self) -> &str {
        text(self.works[0], "date")
    }

    fn json(&self, jobs: &Jobs, names: &FxHashMap<String, String>) -> Value {
        let latest = self.works[0];
        let employee = text(latest, "cus_id");
        let mut g = json!({
            "key": self.key, "customer": jobs.customer(self.customer), "customerId": self.customer, "employeeId": employee, "employee": names.get(employee), "count": self.works.len(),
            "running": self.running, "done": self.done, "first": self.works.iter().map(|w| text(w, "date")).min(), "last": self.last(), "sum": self.sum.json(),
            // The works that can be ticked: a commission follows its bill or work.
            "loose": self.works.iter().filter(|w| !commission(w)).count(),
            // What the group's next work starts with: its latest work's template, and its step while that is not done.
            "templateId": if commission(latest) { "" } else { text(latest, "tpl_id") },
            "processId": jobs.job(latest).1.filter(|s| text(s, "status") != "done").map_or("", |s| text(s, "id")),
        });
        if let Some(p) = self.product {
            g["product"] = json!({ "id": text(p, "_id"), "name": text(p, "name"), "code": text(p, "code") });
        }
        g
    }
}

/// Shown writes works as the page's rows, each with its job and, unfinished, the day it should be back.
struct Shown<'a> {
    state: &'a AppState,
    tid: &'a str,
    co: &'a Company,
    jobs: &'a Jobs,
    due: FxHashMap<&'a str, WorkDue>,
}

impl Shown<'_> {
    async fn rows(&self, works: impl Iterator<Item = &Arc<Document>>) -> Vec<Value> {
        let docs: Vec<Arc<Document>> = works.cloned().collect();
        let rows = write(self.state, self.tid, "works", &docs).await;
        docs.iter()
            .zip(rows)
            .map(|(w, mut m)| {
                let (product, step) = self.jobs.job(w);
                let mut job = json!({});
                if let Some(p) = product {
                    job["product"] = json!({ "id": text(p, "_id"), "name": text(p, "name"), "code": text(p, "code") });
                }
                if let Some(s) = step {
                    let to = text(s, "cus_id");
                    job["step"] = json!({ "code": text(s, "code"), "name": text(s, "name"), "status": text(s, "status"), "customerId": to, "customer": self.jobs.customer(to), "here": text(s, "w_id") == text(w, "_id") });
                    job["billedPaise"] = json!(self.jobs.billed(self.co, w, step));
                }
                if let Some(d) = self.due.get(text(w, "_id")) {
                    job["due"] = json!({ "days": d.days, "dueDate": d.due_date, "late": d.late, "learned": d.learned, "pace": d.pace });
                }
                m.insert("job".into(), job);
                Value::Object(m)
            })
            .collect()
    }

    fn late(&self, w: &Document) -> i32 {
        self.due.get(text(w, "_id")).map_or(0, |d| d.late)
    }

    fn by(&self, w: &Document) -> &str {
        self.due.get(text(w, "_id")).map_or("", |d| d.due_date.as_str())
    }
}

/// answer is the reply for the Works page: rows are the works the page's search and filter leave, in the list's order.
pub(super) async fn answer(state: &AppState, tid: &str, co: &Company, rows: &[Arc<Document>], jobs: &Jobs, q: &PageQuery, statuses: Value) -> Response {
    let tab = q.template.as_deref().filter(|t| !t.is_empty()).unwrap_or("all");
    // Everyone with works here: how many are unfinished, and how many there are.
    let mut people: FxHashMap<&str, (usize, usize)> = FxHashMap::default();
    for w in rows {
        let id = text(w, "cus_id");
        if !id.is_empty() {
            let p = people.entry(id).or_default();
            p.0 += usize::from(gbool(w, "open"));
            p.1 += 1;
        }
    }
    // An employee with no works among these (their last one was deleted, or a search leaves none) gives way to all of them.
    let who = q.employee.as_deref().filter(|id| people.contains_key(id)).unwrap_or("all");
    let mut list: Vec<&Arc<Document>> = rows.iter().filter(|w| on_tab(co, w, tab) && (who == "all" || text(w, "cus_id") == who)).collect();

    // When each unfinished work should be back, learned from the finished ones (workdue.rs). The page shows without it if it fails.
    let mut due: FxHashMap<&str, WorkDue> = FxHashMap::default();
    let mut today = String::new();
    if list.iter().any(|w| gbool(w, "open")) {
        match due_book(state, tid).await {
            Ok(book) => {
                today = day_string(book.today);
                let here: FxHashSet<&str> = list.iter().filter(|w| gbool(w, "open")).map(|w| text(w, "_id")).collect();
                due = book.works.iter().filter_map(|r| here.get(r.id.as_str()).map(|id| (*id, book.due(r)))).collect();
            }
            Err(e) => tracing::error!("works page: the due dates of {tid} failed: {e:#}"),
        }
    }
    let shown = Shown { state, tid, co, jobs, due };
    // Unfinished works first, the latest due first among them; the rest as the list has them.
    list.sort_by(|a, b| {
        let (x, y) = (gbool(a, "open"), gbool(b, "open"));
        y.cmp(&x).then_with(|| if x && y { shown.late(b).cmp(&shown.late(a)).then_with(|| shown.by(a).cmp(shown.by(b))).then_with(|| text(a, "date").cmp(text(b, "date"))) } else { Ordering::Equal })
    });
    let open: Vec<&Arc<Document>> = list.iter().copied().filter(|w| gbool(w, "open")).collect();

    // The works of a group and the unfinished ones come in one answer however many of them are shown, so they are all as of one moment.
    let limit = q.limit.unwrap_or(15).clamp(1, if q.group.is_some() || q.view.as_deref() == Some("open") { 1000 } else { 100 });
    let paged = |total: usize| {
        let page = q.page.unwrap_or(1).clamp(1, total.div_ceil(limit).max(1));
        (page, (page - 1) * limit)
    };
    let reply = |data: Vec<Value>, total: usize, page: usize, what: &str| json!({ "message": format!("{total} {what} found"), "data": data, "total": total, "page": page, "limit": limit, "counts": {}, "statuses": statuses });

    // The works of some groups alone, or the unfinished ones past the first sixty.
    if let Some(keys) = q.group.as_deref() {
        let keys: FxHashSet<&str> = keys.split(',').collect();
        let mut works: Vec<&Arc<Document>> = list.into_iter().filter(|w| { let (product, step) = jobs.job(w); keys.contains(group_key(product, step, w).as_str()) }).collect();
        works.sort_by(|a, b| text(b, "date").cmp(text(a, "date")));
        let (page, from) = paged(works.len());
        let data = shown.rows(works.iter().copied().skip(from).take(limit)).await;
        return (StatusCode::OK, axum::Json(reply(data, works.len(), page, "works"))).into_response();
    }
    let view = q.view.as_deref().unwrap_or("records");
    if view == "open" {
        let (page, from) = paged(open.len());
        let data = shown.rows(open.iter().copied().skip(from).take(limit)).await;
        return (StatusCode::OK, axum::Json(reply(data, open.len(), page, "unfinished works"))).into_response();
    }

    // The employees' names: those of the tabs, also of one who left.
    let who_docs: Vec<Document> = people.keys().map(|id| bson::doc! { "cus_id": *id }).collect();
    let names = load_name_maps(state, tid, &who_docs).await.employees;
    let mut tabs: Vec<Value> = people.iter().map(|(id, (open, count))| json!({ "id": id, "name": names.get(*id), "open": open, "count": count })).collect();
    // Those with unfinished works first, then by name.
    tabs.sort_by_key(|p| (p["open"] == 0, p["name"].as_str().unwrap_or_default().to_lowercase()));
    let mut on: serde_json::Map<String, Value> = ["all", "commission", "none"].into_iter().chain(co.work_templates.iter().map(|t| t.id.as_str())).map(|t| (t.to_string(), json!(rows.iter().filter(|w| on_tab(co, w, t)).count()))).collect();
    on.retain(|_, n| *n != 0);
    let mut works = json!({
        "today": today, "template": tab, "employee": who, "tabs": on, "people": tabs, "open": rows.iter().filter(|w| gbool(w, "open")).count(), "amountPaise": list.iter().map(|w| gi64(w, "amt")).sum::<i64>(),
        "unfinished": {
            "rows": shown.rows(open.iter().copied().take(OPEN_ROWS)).await, "total": open.len(),
            "late": open.iter().filter(|w| text(w, "status") != "draft" && shown.late(w) > 0).count(), "pending": open.iter().filter(|w| text(w, "status") == "draft").count(),
        },
    });

    if view != "grouped" {
        let (page, from) = paged(list.len());
        let data = shown.rows(list.iter().copied().skip(from).take(limit)).await;
        let mut r = reply(data, list.len(), page, "works");
        r["works"] = works;
        return (StatusCode::OK, axum::Json(r)).into_response();
    }
    let mut at: FxHashMap<String, usize> = FxHashMap::default();
    let mut groups: Vec<Group> = Vec::new();
    let mut total = Sum::default();
    for w in list.iter().map(|w| w.as_ref()) {
        let (product, step) = jobs.job(w);
        let billed = jobs.billed(co, w, step);
        let i = *at.entry(group_key(product, step, w)).or_insert_with_key(|key| {
            groups.push(Group { key: key.clone(), product, customer: step.map_or("", |s| text(s, "cus_id")), works: Vec::new(), sum: Sum::default(), running: 0, done: 0 });
            groups.len() - 1
        });
        groups[i].works.push(w);
        groups[i].sum.add(w, billed);
        total.add(w, billed);
    }
    for g in &mut groups {
        g.settle(jobs);
    }
    // Groups still at work first, the latest work first within.
    groups.sort_by(|a, b| a.finished().cmp(&b.finished()).then_with(|| b.last().cmp(a.last())));
    let (page, from) = paged(groups.len());
    works["groups"] = groups.iter().skip(from).take(limit).map(|g| g.json(jobs, &names)).collect();
    works["sum"] = total.json();
    works["listed"] = json!(list.len());
    let mut r = reply(Vec::new(), groups.len(), page, "groups");
    r["works"] = works;
    (StatusCode::OK, axum::Json(r)).into_response()
}
