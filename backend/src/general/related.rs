//! A record's page, in parts (v2.09). GET /api/related/{kind}/{id} answers the record whole and, of the records its page
//! shows beside it, only the fields that page shows: a customer's page gets its latest bills and payments, the orders
//! still open and what is owed (worked out here), not the party's whole history. What a page opens only on a click has
//! an address of its own and is asked for then: a customer's statement (…/statement), the bills a product went on
//! (…/bills). A form asks for hints made from the old bills (/api/page/{kind}/hints, /api/page/retail/buyers,
//! …/unpaid) instead of every old bill, and a work's form for those of the old works (work_form.rs).
//!
//! The rows beside the record are cut (rowjson::part) and say so ("part"): the app shows them and never saves one. All of
//! it is read from the lists in RAM (pages.rs), each part only for a role and a plan that open it.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use bson::{doc, Bson, Document};
use rustc_hash::{FxHashMap, FxHashSet};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::auth::{fail_resp, load_company, AuthedActor};
use crate::db::FindOpts;
use crate::general::handlers::AppState;
use crate::general::ledger::rate_milli_of;
use crate::general::pages::{by_party, c_at, company_names, list_of, settled, tenant, Tenant, KINDS};
use crate::general::records_ext::{auth_kind, gbool, gi64, gstr, load_name_maps, NameMaps};
use crate::general::rowjson;
use crate::general::settle;
use crate::general::work_form;
use crate::ops::{ist_today, AppErr};

/// The bills and payments a customer's page lists of each metal, newest first.
const LATEST: usize = 8;
/// A product's bills: the rows of one page, and the bills of a kind its totals are added up from.
const BILLS: usize = 30;
const SUMMED: i64 = 2000;
/// The rates a form suggests for a product.
const RATES: usize = 8;

/// Cut is what a page shows of a record that is not its own: its fields by their JSON names, and those of its lines.
struct Cut {
    fields: &'static [&'static str],
    lines: &'static [&'static str],
}

/// Who or what it is, for a link and a name.
static NAMED: Cut = Cut { fields: &["code", "name", "metal"], lines: &[] };
static BILL: Cut = Cut { fields: &["code", "name", "date", "dueDate", "type", "noTax", "status", "metal", "customerId", "amountPaise", "paidPaise"], lines: &[] };
static PAYMENT: Cut = Cut {
    fields: &["code", "date", "direction", "status", "metal", "customerId", "invoiceId", "amountPaise", "returnPaise", "fineMg", "cutPaise", "cutFineMg", "ratePaise", "method", "parts"],
    lines: &[],
};
static ORDER: Cut = Cut { fields: &["code", "date", "dueDate", "type", "status", "metal", "customerId", "invoiceIds", "convertedId", "lines"], lines: &["metal", "weightMg", "netWeightMg", "fineMg"] };
/// A work: its row in an employee's list and statement, and what it did for the process step it is on.
static WORK: Cut = Cut {
    fields: &[
        "code", "name", "date", "metal", "type", "templateId", "status", "open", "customerId", "amountPaise", "weightMg", "returnMg", "netMg", "fineMg", "ratePaise", "rateMilli", "pieceRows", "notes",
        "processId", "processProductId", "processCustomerId", "processCustomerAmountPaise", "processChargeSettled", "processOwn", "processPieces", "processPieceRatePaise",
        "processPieceRateMilli", "processGramRatePaise", "processGramRateMilli",
    ],
    lines: &[],
};
static WAGE: Cut = Cut { fields: &["code", "date", "method", "metal", "customerId", "amountPaise", "weightMg", "fineMg", "ratePaise", "cutPaise"], lines: &[] };
static STEPS: Cut = Cut { fields: &["code", "name", "metal", "processes"], lines: &[] };
static STOCK: Cut = Cut { fields: &["code", "name", "metal", "stocks"], lines: &[] };
static HOLDS: Cut = Cut { fields: &["code", "name", "metal", "rackQty", "rackItems"], lines: &[] };
/// A bill on a customer's statement: what each line was, its rate and its tax (statement.ts statementLines).
static ENTRY: Cut = Cut {
    fields: &["code", "date", "type", "noTax", "igst", "status", "metal", "customerId", "amountPaise", "discountPaise", "lines"],
    lines: &[
        "productId", "description", "label", "metal", "touchBps", "weightMg", "bagWeightMg", "netWeightMg", "wastageBps", "fineMg", "rateType", "pieces", "ratePaise", "rateMilli", "taxBps", "taxPaise",
        "amountPaise", "fineRatePaise", "fineRateMilli", "retailUnit",
    ],
};

/// What a request may say: had, the tag of the answer the app holds; metal; customer (an employee, of a work's form); product;
/// except and also, a record's ID to leave out or to put in; page; q, a search, and limit, how many rows.
#[derive(Deserialize, Default)]
pub struct Ask {
    had: Option<String>,
    metal: Option<String>,
    customer: Option<String>,
    product: Option<String>,
    except: Option<String>,
    exact: Option<String>,
    also: Option<String>,
    page: Option<usize>,
    q: Option<String>,
    limit: Option<usize>,
}

/// said answers `data` with its tag (a hash of it), or only that nothing changed to an app that holds that very answer:
/// every save anywhere in the company makes the page on screen ask again, and most of them change nothing on it.
pub(super) fn said(message: &str, data: &Value, had: Option<&str>) -> Response {
    let body = data.to_string();
    let tag = hex::encode(&Sha256::digest(body.as_bytes())[..9]);
    if had == Some(tag.as_str()) {
        return (StatusCode::OK, axum::Json(json!({ "message": "Nothing changed", "same": true, "tag": tag }))).into_response();
    }
    ([(header::CONTENT_TYPE, "application/json")], format!("{{\"message\":{},\"tag\":\"{tag}\",\"data\":{body}}}", json!(message))).into_response()
}

/// Near gathers the records that go with a page: whole ones (the party, which its PDF, its email and a payment read) and cut
/// ones, each record once.
#[derive(Default)]
struct Near {
    whole: Vec<(&'static str, Arc<Document>)>,
    part: Vec<(&'static str, Arc<Document>, &'static Cut)>,
    seen: FxHashSet<String>,
}

impl Near {
    fn part(&mut self, kind: &'static str, d: &Arc<Document>, cut: &'static Cut) {
        if self.seen.insert(gstr(d, "_id")) {
            self.part.push((kind, d.clone(), cut));
        }
    }
    /// The party of a record: a customer, or on works and wages an employee.
    fn party(&mut self, t: &Tenant, rec: &Document, kinds: &[&'static str]) {
        let id = gstr(rec, "cus_id");
        if let Some((k, d)) = kinds.iter().find_map(|k| t.doc(k, &id).map(|d| (*k, d.clone()))) {
            if self.seen.insert(id) {
                self.whole.push((k, d));
            }
        }
    }
    /// A record by its ID, in whichever of these lists holds it.
    fn by_id(&mut self, t: &Tenant, kinds: &[&'static str], id: &str, cut: &'static Cut) {
        if id.is_empty() {
            return;
        }
        if let Some((k, d)) = kinds.iter().find_map(|k| t.doc(k, id).map(|d| (*k, d.clone()))) {
            self.part(k, &d, cut);
        }
    }
    /// The products of a record's lines (lines, rack lines) by their IDs.
    fn products(&mut self, t: &Tenant, rec: &Document, list: &str, cut: &'static Cut) -> FxHashSet<String> {
        let ids: FxHashSet<String> = ids_in(rec, list, "pro_id").collect();
        for id in ids_in(rec, list, "pro_id") {
            self.by_id(t, &["products"], &id, cut);
        }
        ids
    }
    /// Process steps' own people: the works done on them, and the names of who they are for and who makes them.
    fn steps(&mut self, t: &mut Tenant, products: &[Arc<Document>], theirs: impl Fn(&Document) -> bool) {
        let mut steps: FxHashSet<String> = FxHashSet::default();
        let (mut parties, mut makers): (FxHashSet<String>, FxHashSet<String>) = Default::default();
        for p in products {
            for s in docs_in(p, "prc").filter(|s| theirs(s)) {
                steps.insert(gstr(s, "id"));
                parties.insert(gstr(s, "cus_id"));
                makers.insert(gstr(s, "emp_id"));
                makers.extend(s.get_array("emp_ids").ok().into_iter().flatten().filter_map(Bson::as_str).map(String::from));
            }
            self.part("products", p, &STEPS);
        }
        if steps.is_empty() {
            return;
        }
        for w in list_of(t, "works").iter().filter(|w| steps.contains(&gstr(w, "prc_id"))) {
            makers.insert(gstr(w, "cus_id"));
            self.part("works", w, &WORK);
        }
        for (kind, ids) in [("customers", parties), ("employees", makers)] {
            let mut ids: Vec<String> = ids.into_iter().collect();
            ids.sort_unstable();
            for id in ids {
                self.by_id(t, &[kind], &id, &NAMED);
            }
        }
    }
}

fn docs_in<'a>(d: &'a Document, list: &'a str) -> impl Iterator<Item = &'a Document> {
    d.get_array(list).ok().into_iter().flatten().filter_map(Bson::as_document)
}

fn ids_in<'a>(d: &'a Document, list: &'a str, field: &'a str) -> impl Iterator<Item = String> + 'a {
    docs_in(d, list).map(move |l| gstr(l, field)).filter(|s| !s.is_empty())
}

fn posted(d: &Document) -> bool {
    matches!(gstr(d, "status").as_str(), "issued" | "partial" | "paid")
}

/// The works a customer is charged for on their own account, not settled with them yet.
fn charged(d: &Document, party: &str) -> bool {
    gstr(d, "prc_cus") == party && !gbool(d, "prc_c_stl") && gi64(d, "prc_c_amt") > 0
}

/// opened is which of these kinds the person's role and the company's plan open.
pub(super) async fn opened(state: &AppState, actor: &AuthedActor, kinds: &[&'static str]) -> Vec<&'static str> {
    let mut out = Vec::with_capacity(kinds.len());
    for k in kinds {
        if crate::auth::can_read(&actor.role, k) && crate::auth::enforce_plan(actor, crate::general::plans::kind_feature(k), &state.db, &state.redis, &state.auth).await.is_ok() {
            out.push(*k);
        }
    }
    out
}

/// The lists a kind's page reads: only these are read into RAM when it is the first page opened.
fn lists_of(kind: &str) -> &'static [&'static str] {
    match kind {
        "customers" => &["customers", "invoices", "payments", "orders", "works", "products", "employees"],
        "invoices" => &["invoices", "payments", "customers", "employees"],
        "payments" => &["payments", "customers", "invoices"],
        "orders" => &["orders", "customers", "invoices", "employees", "products"],
        "estimates" => &["estimates", "customers", "invoices", "employees", "products"],
        "retail" => &["retail", "employees"],
        "products" => &["products", "racks"],
        "racks" => &["racks", "products"],
        "employees" => &["employees", "works", "wages", "products", "customers"],
        "works" => &["works", "employees", "customers", "products"],
        "wages" => &["wages", "employees"],
        "expenses" => &["expenses", "customers", "employees"],
        _ => &["commodities", "payments"],
    }
}

/// more is the lists only some records of a kind need: a pending invoice shows what its lines would take that is not in
/// stock, and a commission the bill or work it was earned on.
fn more(kind: &str, rec: &Document) -> &'static [&'static str] {
    match kind {
        "invoices" if gstr(rec, "status") == "draft" => &["products", "racks"],
        "works" if !gstr(rec, "aff_src").is_empty() => &["invoices", "retail"],
        _ => &[],
    }
}

/// GET /api/related/{kind}/{id}: a record's page (see the top of the file): `{record, related, beside, sums}`, related the
/// whole records it reads, beside the cut ones, sums what is worked out from records it does not send. ?had=<tag> answers
/// `{same: true}` when nothing on it changed.
pub async fn get_related(State(state): State<Arc<AppState>>, headers: HeaderMap, Path((kind, id)): Path<(String, String)>, Query(q): Query<Ask>) -> Response {
    let Some(kind) = KINDS.iter().copied().find(|k| *k == kind) else { return fail_resp(404, "Unknown module") };
    let actor = match auth_kind(&state, &Method::GET, &headers, kind, false).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    let tid = actor.tenant_id.clone();
    // It walks the company's lists: one of the seats for heavy reads.
    let _seat = match super::live::app() {
        Some(a) => match super::guard::take_seat(&a).await {
            Ok(p) => Some(p),
            Err(r) => return r,
        },
        None => None,
    };
    let co = match load_company(&state.db, &state.auth, &tid).await {
        Ok(c) => c,
        Err(e) => return AppErr::Internal(e).into_response("related_company"),
    };
    let mut need: Vec<&'static str> = lists_of(kind).to_vec();
    let mut t = match tenant(&state, &tid, &need).await {
        Ok(t) => t,
        Err(e) => return AppErr::Internal(e).into_response("related_lists"),
    };
    let also = t.doc(kind, &id).map(|d| more(kind, d)).unwrap_or_default();
    if !also.is_empty() {
        drop(t);
        need.extend(also);
        t = match tenant(&state, &tid, &need).await {
            Ok(t) => t,
            Err(e) => return AppErr::Internal(e).into_response("related_lists"),
        };
    }
    let Some(rec) = t.doc(kind, &id).cloned() else { drop(t); return fail_resp(404, "Record not found") };
    let mut near = Near::default();
    near.seen.insert(id.clone());
    let mut sums = Map::new();
    // Rack lines of other products are not this page's: a rack beside a record shows what it holds of these alone.
    let mut own: Option<FxHashSet<String>> = None;
    let metal = settle::metal(&rec);
    let partner = gstr(&rec, "aff_id");
    match kind {
        "customers" => {
            let mine = by_party(&mut t).get(&id).cloned().unwrap_or_default();
            let states = settled(&mut t);
            let works: Vec<Arc<Document>> = list_of(&mut t, "works").into_iter().filter(|w| charged(w, &id)).collect();
            let mut metals: Vec<String> = rec.get_array("cs").ok().into_iter().flatten().filter_map(Bson::as_str).map(crate::models::metal_from_bson).collect();
            metals.extend(mine.iter().map(|(_, d)| settle::metal(d)));
            metals.extend(works.iter().map(|d| settle::metal(d)));
            metals.sort_unstable();
            metals.dedup();
            let today = ist_today();
            let mut by_metal = Map::new();
            for m in metals.into_iter().filter(|m| !m.is_empty()) {
                let docs: Vec<&(bool, Arc<Document>)> = mine.iter().filter(|(_, d)| settle::metal(d) == m).collect();
                let bills: Vec<&Arc<Document>> = docs.iter().filter(|(inv, d)| *inv && posted(d)).map(|(_, d)| d).collect();
                let open: Vec<String> = bills
                    .iter()
                    .filter(|d| settle::sign_of(&gstr(d, "type")) == 1 && states.get(&gstr(d, "_id")).is_some_and(|s| s.status != "paid"))
                    .map(|d| gstr(d, "date"))
                    .collect();
                let paid = docs.iter().filter(|(inv, d)| !*inv && gstr(d, "status") == "completed" && gstr(d, "dir") != "paid").map(|(_, d)| gstr(d, "date")).max();
                by_metal.insert(
                    m.clone(),
                    json!({
                        "credit": settle::credit_score(&mine, &m, &today),
                        "firstBill": bills.iter().map(|d| gstr(d, "date")).min().unwrap_or_default(),
                        "lastBill": bills.iter().map(|d| gstr(d, "date")).max().unwrap_or_default(),
                        "lastPayment": paid.unwrap_or_default(),
                        "open": open.len(),
                        "oldest": open.into_iter().min().unwrap_or_default(),
                    }),
                );
                let mut latest: Vec<(&'static str, &Arc<Document>)> = docs
                    .iter()
                    .filter(|(_, d)| gstr(d, "status") != "draft")
                    .map(|(inv, d)| (if *inv { "invoices" } else { "payments" }, d))
                    .chain(works.iter().filter(|w| settle::metal(w) == m).map(|w| ("works", w)))
                    .collect();
                latest.sort_by(|a, b| gstr(b.1, "date").cmp(&gstr(a.1, "date")).then_with(|| c_at(b.1).cmp(&c_at(a.1))));
                for (k, d) in latest.into_iter().take(LATEST) {
                    near.part(k, d, match k { "invoices" => &BILL, "payments" => &PAYMENT, _ => &WORK });
                }
            }
            // What a settlement would close, in every metal.
            let count = |bills: bool| mine.iter().filter(|(inv, d)| *inv == bills && gstr(d, "status") != "draft").count();
            sums.insert("metals".into(), Value::Object(by_metal));
            sums.insert("docs".into(), json!({ "invoices": count(true), "payments": count(false) }));
            for o in list_of(&mut t, "orders").iter().filter(|o| gstr(o, "cus_id") == id && !matches!(gstr(o, "status").as_str(), "completed" | "cancelled") && gstr(o, "conv_id").is_empty()) {
                near.part("orders", o, &ORDER);
            }
            let made: Vec<Arc<Document>> = list_of(&mut t, "products").into_iter().filter(|p| docs_in(p, "prc").any(|s| gstr(s, "cus_id") == id)).collect();
            near.steps(&mut t, &made, |s| gstr(s, "cus_id") == id);
        }
        "invoices" => {
            near.party(&t, &rec, &["customers"]);
            if let Some(s) = settled(&mut t).get(&id).filter(|_| posted(&rec)) {
                sums.insert("settled".into(), json!({ "paidPaise": s.paid_paise, "paidFineMg": s.paid_fine, "duePaise": s.due_paise, "dueFineMg": s.due_fine, "status": s.status }));
            }
            for p in list_of(&mut t, "payments").iter().filter(|p| gstr(p, "inv_id") == id) {
                near.part("payments", p, &PAYMENT);
            }
            if !more(kind, &rec).is_empty() {
                let ids = near.products(&t, &rec, "lines", &STOCK);
                for r in list_of(&mut t, "racks").iter().filter(|r| ids_in(r, "r_items", "pro_id").any(|p| ids.contains(&p))) {
                    near.part("racks", r, &HOLDS);
                }
                own = Some(ids);
            }
        }
        "payments" => {
            near.party(&t, &rec, &["customers"]);
            near.by_id(&t, &["invoices"], &gstr(&rec, "inv_id"), &BILL);
        }
        "orders" | "estimates" => {
            near.party(&t, &rec, &["customers"]);
            for i in rec.get_array("invs").ok().into_iter().flatten().filter_map(Bson::as_str).chain([gstr(&rec, "conv_id").as_str()]) {
                near.by_id(&t, &["invoices"], i, &BILL);
            }
            // Its slip names each product and its code.
            near.products(&t, &rec, "lines", &NAMED);
        }
        "products" => {
            // Every product of the range groups it is in, with its stock: the page shows what each group holds.
            for g in co.range_groups.iter().filter(|g| g.metal == metal && g.product_ids.contains(&id)) {
                for p in &g.product_ids {
                    near.by_id(&t, &["products"], p, &STOCK);
                }
            }
            for r in list_of(&mut t, "racks").iter().filter(|r| ids_in(r, "r_items", "pro_id").any(|p| p == id)) {
                near.part("racks", r, &HOLDS);
            }
            own = Some([id.clone()].into_iter().collect());
        }
        "racks" => {
            near.products(&t, &rec, "r_items", &NAMED);
        }
        "employees" => {
            let mut worked: FxHashSet<String> = FxHashSet::default();
            for w in list_of(&mut t, "works").iter().filter(|w| gstr(w, "cus_id") == id) {
                worked.insert(gstr(w, "prc_id"));
                near.part("works", w, &WORK);
            }
            for w in list_of(&mut t, "wages").iter().filter(|w| gstr(w, "cus_id") == id) {
                near.part("wages", w, &WAGE);
            }
            worked.remove("");
            let theirs = |s: &Document| gstr(s, "emp_id") == id || s.get_array("emp_ids").is_ok_and(|a| a.iter().any(|e| e.as_str() == Some(&id))) || worked.contains(&gstr(s, "id"));
            let given: Vec<Arc<Document>> = list_of(&mut t, "products").into_iter().filter(|p| docs_in(p, "prc").any(theirs)).collect();
            near.steps(&mut t, &given, theirs);
        }
        "works" => {
            near.party(&t, &rec, &["employees"]);
            near.by_id(&t, &["products"], &gstr(&rec, "prc_pro"), &STEPS);
            let step = gstr(&rec, "prc_id");
            if !step.is_empty() {
                for w in list_of(&mut t, "works").iter().filter(|w| gstr(w, "prc_id") == step) {
                    near.part("works", w, &WORK);
                }
            }
            near.by_id(&t, &["customers"], &gstr(&rec, "prc_cus"), &NAMED);
            near.by_id(&t, &["works", "invoices", "retail"], &gstr(&rec, "aff_src"), &NAMED);
        }
        "wages" => near.party(&t, &rec, &["employees"]),
        "expenses" => near.party(&t, &rec, &["customers", "employees"]),
        "commodities" => near.by_id(&t, &["payments"], &gstr(&rec, "pay_id"), &NAMED),
        _ => {}
    }
    near.by_id(&t, &["employees"], &partner, &NAMED);
    drop(t);
    // What the person's role or the plan does not open stays out: the record alone, without the works or pay behind it.
    let open = opened(&state, &actor, &need).await;
    near.whole.retain(|(k, _)| open.contains(k));
    near.part.retain(|(k, _, _)| open.contains(k));
    if kind == "customers" && !["invoices", "payments"].iter().all(|k| open.contains(k)) {
        sums.clear();
    }
    let mut docs: Vec<Document> = vec![(*rec).clone()];
    docs.extend(near.whole.iter().map(|(_, d)| (**d).clone()));
    let names = load_name_maps(&state, &tid, &docs).await;
    let companies = company_names(&state, &docs).await;
    let whole = |k: &str, d: &Document| {
        let mut m = rowjson::record(k, d);
        rowjson::name(k, d, &mut m, &names, &companies);
        let mut v = Value::Object(m);
        rowjson::hide_pay(&actor.role, k, &mut v);
        v
    };
    let beside: Vec<Value> = near
        .part
        .iter()
        .map(|(k, d, cut)| {
            let mut m = rowjson::part(k, d, cut.fields, cut.lines);
            if let (Some(ids), Some(Value::Array(items))) = (&own, m.get_mut("rackItems")) {
                items.retain(|i| i.get("productId").and_then(Value::as_str).is_some_and(|p| ids.contains(p)));
            }
            let mut v = Value::Object(m);
            rowjson::hide_pay(&actor.role, k, &mut v);
            v
        })
        .collect();
    let related: Vec<Value> = near.whole.iter().map(|(k, d)| whole(k, d)).collect();
    said("Record", &json!({ "record": whole(kind, &rec), "related": related, "beside": beside, "sums": sums }), q.had.as_deref())
}

/// GET /api/related/{kind}/{id}/{what}: what a record's page opens on a click, or a form asks about a party.
pub async fn get_opened(State(state): State<Arc<AppState>>, headers: HeaderMap, Path((kind, id, what)): Path<(String, String, String)>, Query(q): Query<Ask>) -> Response {
    match (kind.as_str(), what.as_str()) {
        ("customers", "statement") => statement(&state, &headers, &id, q).await,
        ("customers", "unpaid") => unpaid(&state, &headers, &id, q).await,
        ("products", "bills") => product_bills(&state, &headers, &id, q).await,
        _ => fail_resp(404, "Unknown address"),
    }
}

/// GET /api/related/customers/{id}/statement?metal=: what a customer's statement is made of (statement.ts
/// buildCustomerStatement): the customer whole, their posted bills and completed payments in the metal, payments that
/// name one of those bills, and the works charged to them, newest saved first. Asked for when a statement is opened,
/// printed or sent, not with the page.
async fn statement(state: &AppState, headers: &HeaderMap, id: &str, q: Ask) -> Response {
    let actor = match auth_kind(state, &Method::GET, headers, "customers", false).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    let open = opened(state, &actor, &["invoices", "payments", "works"]).await;
    if !["invoices", "payments"].iter().all(|k| open.contains(k)) {
        return fail_resp(403, "Your role does not open bills and payments, which a statement lists");
    }
    // It carries a party's whole history: one of the seats for heavy reads.
    let _seat = match super::live::app() {
        Some(a) => match super::guard::take_seat(&a).await {
            Ok(p) => Some(p),
            Err(r) => return r,
        },
        None => None,
    };
    let tid = actor.tenant_id.clone();
    let mut need = vec!["customers"];
    need.extend(&open);
    let mut t = match tenant(state, &tid, &need).await {
        Ok(t) => t,
        Err(e) => return AppErr::Internal(e).into_response("statement_lists"),
    };
    let Some(rec) = t.doc("customers", id).cloned() else { drop(t); return fail_resp(404, "Record not found") };
    let metal = q.metal.unwrap_or_default();
    let mut near = Near::default();
    for d in list_of(&mut t, "invoices").iter().filter(|d| gstr(d, "cus_id") == id && posted(d) && settle::metal(d) == metal) {
        near.part("invoices", d, &ENTRY);
    }
    for d in list_of(&mut t, "payments").iter().filter(|d| gstr(d, "status") == "completed" && settle::metal(d) == metal) {
        if gstr(d, "cus_id") == id || near.seen.contains(&gstr(d, "inv_id")) {
            near.part("payments", d, &PAYMENT);
        }
    }
    // The lists in RAM may hold works another person's page read: only for a role that opens them.
    for d in list_of(&mut t, "works").iter().filter(|d| open.contains(&"works") && charged(d, id) && settle::metal(d) == metal) {
        near.part("works", d, &WORK);
    }
    drop(t);
    let docs: Vec<Document> = near.part.iter().filter(|(k, _, _)| *k == "invoices").map(|(_, d, _)| (**d).clone()).collect();
    let names = load_name_maps(state, &tid, &docs).await;
    let rows: Vec<Value> = near.part.iter().map(|(k, d, cut)| Value::Object(row(k, d, cut, &names))).collect();
    said("Statement", &json!({ "record": rowjson::record("customers", &rec), "rows": rows }), q.had.as_deref())
}

/// A cut row with the names of its party, products and racks.
fn row(kind: &str, d: &Document, cut: &Cut, names: &NameMaps) -> Map<String, Value> {
    let mut m = rowjson::part(kind, d, cut.fields, cut.lines);
    rowjson::name(kind, d, &mut m, names, &FxHashMap::default());
    m
}

/// GET /api/related/customers/{id}/unpaid?metal=&also=: the party's posted bills in the metal with something still to pay on
/// them, newest first, for a payment that names one; also: the bill a saved payment is on, whatever it still asks.
async fn unpaid(state: &AppState, headers: &HeaderMap, id: &str, q: Ask) -> Response {
    let actor = match auth_kind(state, &Method::GET, headers, "invoices", false).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    let mut t = match tenant(state, &actor.tenant_id, &["invoices"]).await {
        Ok(t) => t,
        Err(e) => return AppErr::Internal(e).into_response("unpaid_lists"),
    };
    let (metal, also) = (q.metal.unwrap_or_default(), q.also.unwrap_or_default());
    let rows: Vec<Value> = list_of(&mut t, "invoices")
        .iter()
        .filter(|d| gstr(d, "cus_id") == id && posted(d) && settle::metal(d) == metal && (gi64(d, "paid") < gi64(d, "amt") || gstr(d, "_id") == also))
        .map(|d| Value::Object(rowjson::part("invoices", d, BILL.fields, BILL.lines)))
        .collect();
    drop(t);
    (StatusCode::OK, axum::Json(json!({ "message": format!("{} open", rows.len()), "data": rows }))).into_response()
}

/// GET /api/page/{kind}/{what}: what a form asks of the bills or works before it, instead of every one of them.
pub async fn get_hints(State(state): State<Arc<AppState>>, headers: HeaderMap, Path((kind, what)): Path<(String, String)>, Query(q): Query<Ask>) -> Response {
    match (kind.as_str(), what.as_str()) {
        // A work's form asks the works before it, not bills (work_form.rs).
        ("works", "last") => work_form::last(&state, &headers, &q.metal.unwrap_or_default(), q.had.as_deref()).await,
        ("works", "hints") => work_form::hints(&state, &headers, &q.metal.unwrap_or_default(), &q.customer.unwrap_or_default(), &q.except.unwrap_or_default(), q.had.as_deref()).await,
        ("works", "steps") => work_form::steps(&state, &headers, &q.metal.unwrap_or_default(), &q.product.unwrap_or_default(), &q.except.unwrap_or_default(), q.had.as_deref()).await,
        (_, "hints") => hints(&state, &headers, &kind, q).await,
        ("retail", "buyers") => buyers(&state, &headers, q).await,
        ("retail", "shoppers") => super::retail_page::get_shoppers(&state, &headers, q.metal.as_deref().unwrap_or_default(), q.q.as_deref().unwrap_or_default(), q.limit.unwrap_or(50)).await,
        ("products", "pending") => super::onhold::pending(&state, &headers, q.metal.as_deref().unwrap_or_default(), q.had.as_deref()).await,
        _ => fail_resp(404, "Unknown address"),
    }
}

/// GET /api/page/{kind}/hints?metal=&customer=&except=&exact=: what a bill's form suggests from the bills before it, in one metal:
/// `{rates: {product: {rateType: [paise…]}}, billed: {product: lines}}`, each product's last few rates of every rate type,
/// the newest first, and how many lines it is on. customer: the rates of that party's bills alone (the form puts them
/// first); except: the bill being edited. exact: a rate's third decimal too, as a tenth of a paisa (₹4.252 is 425.2); an app page
/// that was open before v2.36 sends a rate on as whole paise, so it does not ask for it and gets them rounded.
async fn hints(state: &AppState, headers: &HeaderMap, kind: &str, q: Ask) -> Response {
    let bills: [&'static str; 4] = ["invoices", "retail", "estimates", "orders"];
    let Some(kind) = bills.iter().copied().find(|k| *k == kind) else { return fail_resp(404, "Unknown module") };
    let actor = match auth_kind(state, &Method::GET, headers, kind, false).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    let need = opened(state, &actor, &bills).await;
    let mut t = match tenant(state, &actor.tenant_id, &need).await {
        Ok(t) => t,
        Err(e) => return AppErr::Internal(e).into_response("hints_lists"),
    };
    let (metal, customer, except, exact) = (q.metal.unwrap_or_default(), q.customer.unwrap_or_default(), q.except.unwrap_or_default(), q.exact.is_some());
    let mut rows: Vec<Arc<Document>> = Vec::new();
    for k in &need {
        rows.extend(list_of(&mut t, k).into_iter().filter(|d| settle::metal(d) == metal && (customer.is_empty() || gstr(d, "cus_id") == customer) && gstr(d, "_id") != except));
    }
    drop(t);
    rows.sort_by_key(|d| std::cmp::Reverse(c_at(d)));
    let mut rates: std::collections::BTreeMap<String, std::collections::BTreeMap<String, Vec<i64>>> = Default::default();
    let mut billed: std::collections::BTreeMap<String, usize> = Default::default();
    for l in rows.iter().flat_map(|d| docs_in(d, "lines")) {
        let product = gstr(l, "pro_id");
        if product.is_empty() {
            continue;
        }
        *billed.entry(product.clone()).or_default() += 1;
        let mut rate = rate_milli_of(gi64(l, "rate"), gi64(l, "rate_m"));
        if !exact {
            rate = (rate + 5) / 10 * 10;
        }
        if rate == 0 {
            continue;
        }
        let kind = Some(gstr(l, "rate_t")).filter(|s| !s.is_empty()).unwrap_or_else(|| "weight".into());
        let known = rates.entry(product).or_default().entry(kind).or_default();
        if known.len() < RATES && !known.contains(&rate) {
            known.push(rate);
        }
    }
    let rates: std::collections::BTreeMap<String, std::collections::BTreeMap<String, Vec<Value>>> =
        rates.into_iter().map(|(id, of)| (id, of.into_iter().map(|(kind, known)| (kind, known.into_iter().map(work_form::paise).collect())).collect())).collect();
    (StatusCode::OK, axum::Json(json!({ "message": "Hints", "data": { "rates": rates, "billed": billed } }))).into_response()
}

/// GET /api/page/retail/buyers?except=: the counter's earlier buyers, read back from the retail bills of every metal
/// (retailbuyers.ts): one phone number, its last 10 digits, is one buyer; a bill without a phone counts by its name; the newest
/// bill's name, business, city and state stand. except: the bill being edited.
async fn buyers(state: &AppState, headers: &HeaderMap, q: Ask) -> Response {
    let actor = match auth_kind(state, &Method::GET, headers, "retail", false).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    let bills = match tenant(state, &actor.tenant_id, &["retail"]).await {
        Ok(mut t) => list_of(&mut t, "retail"),
        Err(e) => return AppErr::Internal(e).into_response("buyers_lists"),
    };
    let rows: Vec<Value> = buyers_of(&bills, &q.except.unwrap_or_default())
        .into_iter()
        .map(|b| json!({ "key": b.key, "name": b.name, "businessName": b.business, "phones": b.phones, "city": b.city, "state": b.state, "bills": b.bills, "boughtPaise": b.bought, "owesPaise": b.owes, "last": b.last }))
        .collect();
    (StatusCode::OK, axum::Json(json!({ "message": format!("{} buyers", rows.len()), "data": rows }))).into_response()
}

/// Buyer is one buyer of the retail counter, as the bills tell them. key: the last ten digits of their first number, or n: and
/// the name of one without a number.
#[derive(Default)]
pub(super) struct Buyer {
    pub key: String,
    pub name: String,
    pub business: String,
    pub phones: Vec<String>,
    pub city: String,
    pub state: String,
    pub bills: usize,
    bought: i64,
    owes: i64,
    last: String,
    at: String,
}

/// buyers_of reads the buyers back from the retail bills, leaving out the bill `except`.
pub(super) fn buyers_of(bills: &[Arc<Document>], except: &str) -> Vec<Buyer> {
    let last10 = |p: &str| {
        let digits: String = p.chars().filter(char::is_ascii_digit).collect();
        digits[digits.len().saturating_sub(10)..].to_string()
    };
    let mut buyers: Vec<Buyer> = Vec::new();
    // Every phone number of a buyer, and a buyer without one by name, points at that buyer.
    let mut known: FxHashMap<String, usize> = FxHashMap::default();
    for d in bills.iter().filter(|d| !gstr(d, "name").trim().is_empty() && gstr(d, "_id") != except) {
        let name = gstr(d, "name");
        let phones: Vec<String> = d.get_array("phones").ok().into_iter().flatten().filter_map(Bson::as_str).filter(|p| !p.is_empty()).map(String::from).collect();
        let keys: Vec<String> = phones.iter().map(|p| last10(p)).filter(|k| k.len() >= 7).collect();
        let first = keys.first().cloned().unwrap_or_else(|| format!("n:{}", name.trim().to_lowercase()));
        let i = keys.iter().chain([&first]).find_map(|k| known.get(k)).copied().unwrap_or_else(|| {
            buyers.push(Buyer { key: first.clone(), ..Buyer::default() });
            known.insert(first.clone(), buyers.len() - 1);
            buyers.len() - 1
        });
        let at = format!("{}|{}", gstr(d, "date"), gstr(d, "code"));
        let b = &mut buyers[i];
        b.bills += 1;
        b.bought += gi64(d, "amt");
        b.owes += (gi64(d, "amt") - gi64(d, "paid")).max(0);
        let newest = at >= b.at;
        // The newest bill's numbers first, then any other the buyer gave on an older bill.
        let (lead, rest) = if newest { (phones, std::mem::take(&mut b.phones)) } else { (std::mem::take(&mut b.phones), phones) };
        let has: FxHashSet<String> = lead.iter().map(|p| last10(p)).collect();
        b.phones = lead;
        b.phones.extend(rest.into_iter().filter(|p| !has.contains(&last10(p))));
        if newest {
            b.at = at;
            b.last = gstr(d, "date");
            b.name = name;
            b.business = gstr(d, "bus_n");
            b.city = gstr(d, "city");
            b.state = gstr(d, "state");
        }
        for k in keys {
            known.insert(k, i);
        }
    }
    buyers
}

/// GET /api/related/products/{id}/bills?page=: the invoices and retail bills a product is on, newest first, 30 rows a page (one
/// a bill and touch): where it went (sales, retail bills, purchase returns) and where it came from (purchases, sales returns),
/// settled bills too, which are in no list. The first page adds up both ways and the parties most of it went to, over the
/// latest 2,000 bills of each kind. Read from MongoDB by the index on a line's product and the bill's date.
async fn product_bills(state: &AppState, headers: &HeaderMap, id: &str, q: Ask) -> Response {
    let actor = match auth_kind(state, &Method::GET, headers, "products", false).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    let kinds = opened(state, &actor, &["invoices", "retail"]).await;
    if kinds.is_empty() {
        return fail_resp(403, "Your role does not open invoices");
    }
    let Some(app) = super::live::app() else { return fail_resp(503, "The server is starting. Try again.") };
    let _seat = match super::guard::take_seat(&app).await {
        Ok(p) => p,
        Err(r) => return r,
    };
    let tid = actor.tenant_id.clone();
    let page = q.page.unwrap_or(1).clamp(1, 60);
    let limit = if page == 1 { SUMMED } else { (page * BILLS + 1) as i64 };
    let fields = doc! { "tid": 1, "code": 1, "name": 1, "date": 1, "c_at": 1, "type": 1, "cus_id": 1, "is_settle": 1, "lines.pro_id": 1, "lines.touch": 1, "lines.wt": 1, "lines.net": 1, "lines.pcs": 1, "lines.fine": 1, "lines.amt": 1 };
    let mut bills: Vec<(&'static str, Document)> = Vec::new();
    let mut cut = false;
    for k in kinds {
        let filter = doc! { "tid": &tid, "lines.pro_id": &id, "is_delete": { "$ne": true }, "status": { "$ne": "draft" } };
        match app.db.collection(k).find(filter, FindOpts::new().sort(doc! { "date": -1 }).projection(fields.clone()).limit(limit)).await {
            Ok(rows) => {
                cut |= rows.len() as i64 == limit;
                bills.extend(rows.into_iter().map(|d| (k, d)));
            }
            Err(e) => return AppErr::Internal(anyhow::anyhow!("{e}")).into_response("product_bills"),
        }
    }
    bills.sort_by(|a, b| gstr(&b.1, "date").cmp(&gstr(&a.1, "date")).then_with(|| c_at(&b.1).cmp(&c_at(&a.1))));
    // What of the product each bill moved, touch by touch.
    #[derive(Default, Clone, Copy)]
    struct Went {
        mg: i64,
        pcs: i64,
        fine: i64,
        paise: i64,
    }
    impl Went {
        fn add(&mut self, w: Went) {
            self.mg += w.mg;
            self.pcs += w.pcs;
            self.fine += w.fine;
            self.paise += w.paise;
        }
        fn json(&self, bills: usize) -> Value {
            json!({ "weightMg": self.mg, "pieces": self.pcs, "fineMg": self.fine, "amountPaise": self.paise, "bills": bills })
        }
    }
    let mut rows: Vec<(usize, i64, Went)> = Vec::new();
    let (mut out, mut back) = ((Went::default(), 0usize), (Went::default(), 0usize));
    let mut parties: FxHashMap<String, (Went, usize)> = FxHashMap::default();
    for (i, (k, d)) in bills.iter().enumerate() {
        let mut touches: std::collections::BTreeMap<std::cmp::Reverse<i64>, Went> = Default::default();
        for l in docs_in(d, "lines").filter(|l| gstr(l, "pro_id") == id) {
            let mg = Some(gi64(l, "net")).filter(|n| *n != 0).unwrap_or_else(|| gi64(l, "wt"));
            touches.entry(std::cmp::Reverse(gi64(l, "touch"))).or_default().add(Went { mg, pcs: gi64(l, "pcs"), fine: gi64(l, "fine"), paise: gi64(l, "amt") });
        }
        let went = *k == "retail" || settle::sign_of(&gstr(d, "type")) > 0;
        let side = if went { &mut out } else { &mut back };
        side.1 += 1;
        for (touch, w) in touches {
            side.0.add(w);
            if went && *k == "invoices" {
                parties.entry(gstr(d, "cus_id")).or_default().0.add(w);
            }
            rows.push((i, touch.0, w));
        }
        if went && *k == "invoices" {
            parties.entry(gstr(d, "cus_id")).or_default().1 += 1;
        }
    }
    parties.remove("");
    let mut top: Vec<(String, (Went, usize))> = parties.into_iter().collect();
    top.sort_by(|a, b| (b.1 .0.mg, b.1 .0.pcs, &a.0).cmp(&(a.1 .0.mg, a.1 .0.pcs, &b.0)));
    top.truncate(5);
    let from = (page - 1) * BILLS;
    let shown: Vec<(usize, i64, Went)> = rows.iter().skip(from).take(BILLS).copied().collect();
    let mut named: Vec<Document> = shown.iter().map(|(i, _, _)| doc! { "cus_id": gstr(&bills[*i].1, "cus_id") }).collect();
    named.extend(top.iter().map(|(p, _)| doc! { "cus_id": p }));
    let names = load_name_maps(state, &tid, &named).await;
    let party = |p: &str| names.customers.get(p).cloned().unwrap_or_default();
    let data: Vec<Value> = shown
        .iter()
        .map(|(i, touch, w)| {
            let (k, d) = &bills[*i];
            let customer = gstr(d, "cus_id");
            json!({
                "id": gstr(d, "_id"), "kind": k, "code": gstr(d, "code"), "date": gstr(d, "date"), "type": if *k == "retail" { "retail".into() } else { gstr(d, "type") },
                "settled": gbool(d, "is_settle"), "party": if *k == "retail" { gstr(d, "name") } else { party(&customer) }, "partyId": customer,
                "out": *k == "retail" || settle::sign_of(&gstr(d, "type")) > 0, "touchBps": touch, "weightMg": w.mg, "pieces": w.pcs, "fineMg": w.fine, "amountPaise": w.paise,
            })
        })
        .collect();
    let mut reply = json!({ "message": "Bills", "data": data, "page": page, "next": rows.len() > from + BILLS });
    if page == 1 {
        reply["out"] = out.0.json(out.1);
        reply["in"] = back.0.json(back.1);
        reply["top"] = top.iter().map(|(p, (w, n))| { let mut v = w.json(*n); v["id"] = json!(p); v["name"] = json!(party(p)); v }).collect();
        reply["cut"] = json!(cut);
    }
    (StatusCode::OK, axum::Json(reply)).into_response()
}
