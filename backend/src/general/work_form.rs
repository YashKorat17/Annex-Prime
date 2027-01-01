//! What the form of a work asks instead of the company's works, products and customers whole (GET /api/page/works/{what}, sent on by
//! related.rs): the figures a new work is filled in with (last), what is suggested while it is typed (hints), and the product steps a
//! work can be for (steps). The app worked these out from its whole lists before; the rules here are the ones it had (workform.svelte.ts).
//!
//! Every answer carries its tag (said), so the form asks again after each change in the company and mostly hears that nothing changed.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::http::{HeaderMap, Method};
use axum::response::Response;
use bson::{Bson, Document};
use rustc_hash::{FxHashMap, FxHashSet};
use serde_json::{json, Value};
use tokio::sync::OwnedMutexGuard;

use crate::general::handlers::AppState;
use crate::general::ledger::rate_milli_of;
use crate::general::pages::{in_metal, list_of, tenant, Tenant};
use crate::general::records_ext::{auth_kind, gbool, gi64, gstr};
use crate::general::related::{opened, said};
use crate::general::rowjson;
use crate::ops::AppErr;

/// As many rates as a rate's box lists, and as many as stand beside it to tap.
const RATES: usize = 8;
const TIPS: usize = 5;
/// As many names as a piece's box lists, and as many pieces as bring their last rate with their name.
const NAMES: usize = 200;
const PIECES: usize = 500;

/// text is a stored text of a document, '' when it has none.
fn text<'a>(d: &'a Document, k: &str) -> &'a str {
    d.get_str(k).unwrap_or_default()
}

fn docs_in<'a>(d: &'a Document, list: &str) -> impl Iterator<Item = &'a Document> {
    d.get_array(list).ok().into_iter().flatten().filter_map(Bson::as_document)
}

/// Lists is the company's lists as one person may see them. RAM can hold more of the company's lists, read for somebody else, so a list
/// is taken through here alone: one that is not open to this person is empty.
struct Lists {
    tenant: OwnedMutexGuard<Tenant>,
    open: Vec<&'static str>,
}

impl Lists {
    /// of reads the lists of these kinds that are open to the person asking, who must be one that may read works.
    async fn of(state: &AppState, headers: &HeaderMap, kinds: &[&'static str]) -> Result<Self, Response> {
        let actor = auth_kind(state, &Method::GET, headers, "works", false).await?;
        let open = opened(state, &actor, kinds).await;
        match tenant(state, &actor.tenant_id, &open).await {
            Ok(tenant) => Ok(Self { tenant, open }),
            Err(e) => Err(AppErr::Internal(e).into_response("work_form_lists")),
        }
    }

    fn rows(&mut self, kind: &str) -> Vec<Arc<Document>> {
        if self.open.contains(&kind) { list_of(&mut self.tenant, kind) } else { Vec::new() }
    }

    fn doc(&self, kind: &str, id: &str) -> Option<&Arc<Document>> {
        if self.open.contains(&kind) { self.tenant.doc(kind, id) } else { None }
    }

    /// works is the works of one metal without the one being edited, the newest saved first.
    fn works(&mut self, metal: &str, except: &str) -> Vec<Arc<Document>> {
        self.rows("works").into_iter().filter(|w| in_metal("works", w, metal) && text(w, "_id") != except).collect()
    }
}

/// by_date puts works in the order of their dates, the latest first; those of one day keep their order.
fn by_date(works: &mut [Arc<Document>]) {
    works.sort_by(|a, b| text(b, "date").cmp(text(a, "date")));
}

fn commission(w: &Document) -> bool {
    text(w, "type") == "commission"
}

/// rate is what a work, or one of its piece rows, is paid at, in thousandths of a rupee, as a rate may have a third decimal; 0 when it
/// has none.
fn rate(d: &Document) -> i64 {
    rate_milli_of(gi64(d, "rate"), gi64(d, "rate_m"))
}

/// paise writes a rate for the form: in paise, with a tenth where it has a third decimal (₹4.252 is 425.2). Nothing is saved from it: the
/// form fills its box with it, or suggests it, and saves what stands in the box.
pub(super) fn paise(rate: i64) -> Value {
    if rate % 10 == 0 { json!(rate / 10) } else { json!(rate as f64 / 10.0) }
}

/// figures is what stays the same from a work to the next one on its template: the rate, the name, and its piece rows' names and
/// rates. Weights and pieces are never copied, so they are not sent.
fn figures(w: &Document) -> Value {
    let rows: Vec<Value> = docs_in(w, "w_pcs").map(|p| json!({ "name": text(p, "name"), "ratePaise": paise(rate(p)) })).collect();
    json!({ "templateId": text(w, "tpl_id"), "ratePaise": paise(rate(w)), "name": text(w, "name"), "pieceRows": rows })
}

/// GET /api/page/works/last?metal=&had=: the last work on every template, which a new work is filled in from: `own`, each employee's,
/// the one of their latest work first, and `any`, whoever did it, for an employee who has not worked on the template yet. A partner's
/// commission is no work to copy.
pub(super) async fn last(state: &AppState, headers: &HeaderMap, metal: &str, had: Option<&str>) -> Response {
    let mut rows = match Lists::of(state, headers, &["works"]).await {
        Ok(mut l) => l.works(metal, ""),
        Err(r) => return r,
    };
    rows.retain(|w| !commission(w) && !text(w, "tpl_id").is_empty());
    by_date(&mut rows);
    let mut any: BTreeMap<&str, Value> = BTreeMap::new();
    let mut own: BTreeMap<&str, Vec<Value>> = BTreeMap::new();
    let mut seen: FxHashSet<(&str, &str)> = FxHashSet::default();
    for w in &rows {
        let (who, template) = (text(w, "cus_id"), text(w, "tpl_id"));
        if seen.insert((who, template)) {
            own.entry(who).or_default().push(figures(w));
        }
        any.entry(template).or_insert_with(|| figures(w));
    }
    said("Last works", &json!({ "own": own, "any": any }), had)
}

/// add puts a value at the end of a short list that has not got it yet, up to `most` of them.
fn add<T: PartialEq>(list: &mut Vec<T>, value: T, most: usize) {
    if list.len() < most && !list.contains(&value) {
        list.push(value);
    }
}

/// GET /api/page/works/hints?metal=&customer=&except=&had=: what the form suggests from the works before this one, those of its
/// employee (customer) first. By template, and by type for a work on no template: `rates`, the last different rates, and `tips`, the
/// few to tap: the employee's own, the latest first, then what others are paid, the most usual first. `pieces`: the last rates of a
/// piece; `named`: the last rate of a piece of each name; `names`: the products' names and those typed on works. except: the work being
/// edited.
pub(super) async fn hints(state: &AppState, headers: &HeaderMap, metal: &str, employee: &str, except: &str, had: Option<&str>) -> Response {
    let (works, products) = match Lists::of(state, headers, &["works", "products"]).await {
        Ok(mut l) => (l.works(metal, except), l.rows("products")),
        Err(r) => return r,
    };
    let (mut own, mut others): (Vec<_>, Vec<_>) = works.into_iter().partition(|w| !employee.is_empty() && text(w, "cus_id") == employee);
    // What a work counts under: its template, and its type.
    let keys = |w: &Document| [gstr(w, "tpl_id"), gstr(w, "type")].into_iter().filter(|k| !k.is_empty()).collect::<Vec<_>>();
    let mut rates: BTreeMap<String, Vec<i64>> = BTreeMap::new();
    let mut pieces: Vec<i64> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    let mut name = |d: &Document| {
        let n = text(d, "name");
        if !n.is_empty() {
            add(&mut names, n.to_string(), NAMES);
        }
    };
    products.iter().filter(|p| in_metal("products", p, metal)).for_each(|p| name(p));
    for w in own.iter().chain(&others) {
        if rate(w) != 0 {
            for k in keys(w) {
                add(rates.entry(k).or_default(), rate(w), RATES);
            }
        }
        for p in docs_in(w, "w_pcs").filter(|p| rate(p) != 0) {
            add(&mut pieces, rate(p), RATES);
        }
        docs_in(w, "w_items").chain(docs_in(w, "w_pcs")).for_each(&mut name);
    }
    // How often others are paid each rate, in the order the rates come up, which decides between two as usual.
    let mut usual: BTreeMap<String, Vec<(i64, usize)>> = BTreeMap::new();
    let mut at: FxHashMap<(String, i64), usize> = FxHashMap::default();
    for w in others.iter().filter(|w| rate(w) != 0 && !commission(w)) {
        for k in keys(w) {
            let list = usual.entry(k.clone()).or_default();
            let i = *at.entry((k, rate(w))).or_insert_with(|| {
                list.push((rate(w), 0));
                list.len() - 1
            });
            list[i].1 += 1;
        }
    }
    by_date(&mut own);
    by_date(&mut others);
    let mut tips: BTreeMap<String, Vec<(i64, bool)>> = BTreeMap::new();
    for w in own.iter().filter(|w| rate(w) != 0 && !commission(w)) {
        for k in keys(w) {
            add(tips.entry(k).or_default(), (rate(w), true), TIPS);
        }
    }
    for (k, mut list) in usual {
        list.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        let tips = tips.entry(k).or_default();
        for (rate, _) in list {
            if !tips.contains(&(rate, true)) {
                add(tips, (rate, false), TIPS);
            }
        }
    }
    let tips: BTreeMap<String, Vec<Value>> = tips.into_iter().map(|(k, list)| (k, list.into_iter().map(|(rate, own)| json!({ "ratePaise": paise(rate), "own": own })).collect())).collect();
    let mut named: BTreeMap<String, Value> = BTreeMap::new();
    for p in own.iter().chain(&others).flat_map(|w| docs_in(w, "w_pcs")).filter(|p| rate(p) != 0) {
        let name = text(p, "name").trim().to_lowercase();
        if !name.is_empty() && (named.len() < PIECES || named.contains_key(&name)) {
            named.entry(name).or_insert_with(|| paise(rate(p)));
        }
    }
    let rates: BTreeMap<String, Vec<Value>> = rates.into_iter().map(|(k, list)| (k, list.into_iter().map(paise).collect())).collect();
    let pieces: Vec<Value> = pieces.into_iter().map(paise).collect();
    said("Suggestions", &json!({ "rates": rates, "tips": tips, "pieces": pieces, "named": named, "names": names }), had)
}

fn done(step: &Document) -> bool {
    text(step, "status") == "done"
}

/// GET /api/page/works/steps?metal=&had=: the products with a step still to finish, which the form offers, the newest first, each with
/// how many of its steps are done. With product=<id> that product's steps instead (steps_of).
pub(super) async fn steps(state: &AppState, headers: &HeaderMap, metal: &str, product: &str, except: &str, had: Option<&str>) -> Response {
    let mut lists = match Lists::of(state, headers, &["works", "products", "customers"]).await {
        Ok(l) => l,
        Err(r) => return r,
    };
    if !product.is_empty() {
        return said("Steps", &steps_of(&mut lists, product, except), had);
    }
    let rows: Vec<Value> = lists
        .rows("products")
        .iter()
        .filter(|p| in_metal("products", p, metal) && docs_in(p, "prc").any(|s| !done(s)))
        .map(|p| json!({ "id": text(p, "_id"), "code": text(p, "code"), "name": text(p, "name"), "done": docs_in(p, "prc").filter(|s| done(s)).count(), "total": docs_in(p, "prc").count() }))
        .collect();
    said("Open steps", &Value::Array(rows), had)
}

/// steps_of is a product with its steps, for the work that is put on one of them, and what the form says of a step: `customers`, the
/// names of who the steps are made for; `works`, by step, how many other works it has, and whether one of them without prices of its
/// own carries the step's one price already; `prices`, by customer, the last price of their own they were given for a piece row of each
/// name. Null when the product is gone or not open to this person. except: the work being edited.
fn steps_of(lists: &mut Lists, product: &str, except: &str) -> Value {
    let Some(p) = lists.doc("products", product).cloned() else { return Value::Null };
    let payers: FxHashSet<String> = docs_in(&p, "prc").map(|s| gstr(s, "cus_id")).chain([gstr(&p, "cus_id")]).filter(|id| !id.is_empty()).collect();
    let customers: BTreeMap<&String, String> = payers.iter().filter_map(|id| lists.doc("customers", id).map(|c| (id, gstr(c, "name")))).collect();
    let steps: FxHashSet<&str> = docs_in(&p, "prc").map(|s| text(s, "id")).filter(|id| !id.is_empty()).collect();
    let mut works = lists.rows("works");
    works.retain(|w| text(w, "_id") != except && (steps.contains(text(w, "prc_id")) || gbool(w, "prc_own") && payers.contains(text(w, "prc_cus"))));
    by_date(&mut works);
    let mut on: BTreeMap<&str, (usize, bool)> = BTreeMap::new();
    let mut prices: BTreeMap<&str, BTreeMap<String, Value>> = BTreeMap::new();
    for w in &works {
        if steps.contains(text(w, "prc_id")) {
            let s = on.entry(text(w, "prc_id")).or_default();
            s.0 += 1;
            s.1 |= !gbool(w, "prc_own");
        }
        if gbool(w, "prc_own") && payers.contains(text(w, "prc_cus")) {
            let last = prices.entry(text(w, "prc_cus")).or_default();
            for (r, price) in docs_in(w, "w_pcs").map(|r| (r, rate_milli_of(gi64(r, "c_rate"), gi64(r, "c_rate_m")))).filter(|(_, price)| *price != 0) {
                let name = text(r, "name").trim().to_lowercase();
                if !name.is_empty() && (last.len() < PIECES || last.contains_key(&name)) {
                    last.entry(name).or_insert_with(|| paise(price));
                }
            }
        }
    }
    let on: BTreeMap<&str, Value> = on.into_iter().map(|(id, (others, carried))| (id, json!({ "others": others, "carried": carried }))).collect();
    let row = rowjson::part("products", &p, &["code", "name", "metal", "customerId", "processes"], &[]);
    json!({ "product": row, "customers": customers, "works": on, "prices": prices })
}
