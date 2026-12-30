//! Products on hold (v2.20): what bills and works saved as Pending would move once they are confirmed or finished. A Pending
//! invoice or work posts nothing, so the stock it was made for still counts as there and could be sold or given out a
//! second time. The product therefore carries a Pending tag wherever it is listed or picked, with the documents it waits on.
//!
//! Nothing is stored for it: it is worked out from the lists in RAM (pages.rs) each time, so confirming, finishing or
//! deleting the document takes the tag away by itself.

use std::sync::Arc;

use axum::http::{HeaderMap, Method};
use axum::response::Response;
use bson::{Bson, Document};
use rustc_hash::FxHashMap;
use serde_json::{json, Value};

use crate::auth::load_company;
use crate::general::handlers::AppState;
use crate::general::ledger::{invoice_sign, type_of};
use crate::general::pages::{list_of, tenant};
use crate::general::records_ext::{auth_kind, gbool, gi64, gstr, load_name_maps};
use crate::general::related::{opened, said};
use crate::general::settle;
use crate::ops::AppErr;

fn docs_in<'a>(d: &'a Document, list: &str) -> impl Iterator<Item = &'a Document> {
    d.get_array(list).ok().into_iter().flatten().filter_map(Bson::as_document)
}

/// Move is what one pending document would do to one product's stock at one purity. counts: its stock really moves then; a work
/// that leaves stock alone only says where the product is.
struct Move {
    product: String,
    touch: i64,
    mg: i64,
    pcs: i64,
    out: bool,
    counts: bool,
}

/// of_bill is what confirming a Pending invoice moves, as apply_invoice (ledger.rs) works it out: the net weight, with the
/// samples given for purity, at the line's stock purity; pieces on an imitation metal alone.
fn of_bill(d: &Document, imitation: bool) -> Vec<Move> {
    let out = invoice_sign(type_of(&gstr(d, "type"))) > 0;
    let lines = docs_in(d, "lines").filter(|l| !gstr(l, "pro_id").is_empty());
    lines
        .map(|l| {
            let samples = |before: bool| docs_in(l, "tests").filter(|t| gbool(t, "bef") == before).map(|t| gi64(t, "wt")).sum::<i64>();
            let mut net = gi64(l, "net");
            if net == 0 && !imitation {
                net = gi64(l, "wt");
            }
            let mg = if out { net + samples(true) + samples(false) } else { (net - samples(false)).max(0) };
            let touch = Some(gi64(l, "s_touch")).filter(|t| *t > 0).unwrap_or_else(|| gi64(l, "touch"));
            Move { product: gstr(l, "pro_id"), touch, mg, pcs: if imitation { gi64(l, "pcs") } else { 0 }, out, counts: true }
        })
        .collect()
}

/// of_work is what finishing a Pending work takes: the weight given of each picked product, when the work takes them off stock.
fn of_work(d: &Document) -> Vec<Move> {
    let counts = gbool(d, "rm_stk");
    let items = docs_in(d, "w_items").filter(|i| !gstr(i, "pro_id").is_empty());
    items.map(|i| Move { product: gstr(i, "pro_id"), touch: gi64(i, "touch"), mg: gi64(i, "wt"), pcs: 0, out: true, counts }).collect()
}

/// pending: GET /api/page/products/pending?metal=&had= is the products of a metal on Pending invoices and works, by product ID:
/// `{outMg, outPcs, inMg, inPcs, docs: [{kind, id, code, date, party, touchBps, weightMg, pieces, out, counts}]}`. out is what
/// would leave stock, in what would come. Who may not open invoices or works still sees the weight held, without the document.
pub(super) async fn pending(state: &AppState, headers: &HeaderMap, metal: &str, had: Option<&str>) -> Response {
    let actor = match auth_kind(state, &Method::GET, headers, "products", false).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    let tid = &actor.tenant_id;
    let kinds: [&'static str; 2] = ["invoices", "works"];
    let see = opened(state, &actor, &kinds).await;
    let mut held: Vec<(&'static str, Arc<Document>)> = match tenant(state, tid, &kinds).await {
        Ok(mut t) => {
            let mut all = Vec::new();
            for k in kinds {
                all.extend(list_of(&mut t, k).into_iter().filter(|d| gstr(d, "status") == "draft" && settle::metal(d) == metal).map(|d| (k, d)));
            }
            all
        }
        Err(e) => return AppErr::Internal(e).into_response("pending_lists"),
    };
    // The oldest first: it has waited the longest.
    held.sort_by_cached_key(|(_, d)| gstr(d, "date"));
    let imitation = match load_company(&state.db, &state.auth, tid).await {
        Ok(co) => co.is_imitation(metal),
        Err(e) => return AppErr::Internal(e).into_response("pending_company"),
    };
    let docs: Vec<Arc<Document>> = held.iter().map(|(_, d)| d.clone()).collect();
    let names = load_name_maps(state, tid, &docs).await;
    let mut by_product: FxHashMap<String, (i64, i64, i64, i64, Vec<Value>)> = FxHashMap::default();
    for (kind, d) in &held {
        // One row a product and purity, however many lines of the document hold it.
        let mut rows: Vec<Move> = Vec::new();
        for m in if *kind == "invoices" { of_bill(d, imitation) } else { of_work(d) } {
            match rows.iter_mut().find(|r| r.product == m.product && r.touch == m.touch) {
                Some(r) => (r.mg, r.pcs) = (r.mg + m.mg, r.pcs + m.pcs),
                None => rows.push(m),
            }
        }
        let open = see.contains(kind);
        let party = gstr(d, "cus_id");
        let party = if *kind == "works" { names.employees.get(&party) } else { names.customers.get(&party) };
        for m in rows {
            let p = by_product.entry(m.product).or_default();
            if m.counts && m.out {
                (p.0, p.1) = (p.0 + m.mg, p.1 + m.pcs);
            } else if m.counts {
                (p.2, p.3) = (p.2 + m.mg, p.3 + m.pcs);
            }
            let shown = |s: String| if open { s } else { String::new() };
            p.4.push(json!({
                "kind": kind, "id": shown(gstr(d, "_id")), "code": shown(gstr(d, "code")), "date": gstr(d, "date"), "party": shown(party.cloned().unwrap_or_default()),
                "touchBps": m.touch, "weightMg": m.mg, "pieces": m.pcs, "out": m.out, "counts": m.counts,
            }));
        }
    }
    // By product ID, so the same answer always has the same tag (said).
    let data: std::collections::BTreeMap<String, Value> =
        by_product.into_iter().map(|(id, (out, out_pcs, inn, in_pcs, docs))| (id, json!({ "outMg": out, "outPcs": out_pcs, "inMg": inn, "inPcs": in_pcs, "docs": docs }))).collect();
    said(&format!("{} products pending", data.len()), &json!(data), had)
}
