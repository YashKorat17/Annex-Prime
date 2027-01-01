//! AnnexOne AI's one change to the books: POST /api/ai/reorder turns a reorder plan into purchase orders, one per
//! supplier. The insights it plans from (GET /api/ai/*) are worked out by the analytics modules.

use std::collections::HashMap;

use bson::doc;
use serde::{Deserialize, Serialize};

use super::aes::{emit_shared, share_order};
use super::audit;
use super::guard::{require_write, KINDS};
use crate::commodities::metals::{check_metal, known_metal, settings_for, MAX_WEIGHT};
use super::record_ops::same_book;
use super::records::{price_lines, validate_record};
use super::store::{find_records, get_record, index_records, records_by_id, save_record};
use super::util::{new_id, now, today, valid_day};
use super::web::{biz, fail, ok, Ctx, Res, E};
use super::A;
use crate::db::FindOpts;
use crate::mdl::{Line, Metal, Record};

/// ReorderSend is POST /api/ai/reorder's body: the metal and a purchase order for each supplier.
#[derive(Deserialize, Default)]
#[serde(default)]
struct ReorderSend {
    metal: Metal,
    orders: Vec<ReorderOrder>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct ReorderOrder {
    vendor_id: String,
    due_date: String,
    notes: String,
    remind: bool,
    lines: Vec<ReorderLine>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct ReorderLine {
    product_id: String,
    touch_bps: i64,
    touch_to_bps: i64,
    weight_mg: i64,
    pieces: i64,
    label: String,
    note: String,
    low_for: Vec<String>,
}

/// ReorderSent is one purchase order made, as the reply lists it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReorderSent {
    id: String,
    code: String,
    vendor: String,
    on_aes: bool,
    aes_name: String,
    lines: usize,
}

/// line_net is a line's net weight: its net, else its gross.
fn line_net(l: &Line) -> i64 {
    if l.net_weight_mg != 0 {
        l.net_weight_mg
    } else {
        l.weight_mg
    }
}

fn plural(n: usize) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

/// ai_send_reorder: POST /api/ai/reorder creates purchase orders, one per supplier.
pub async fn ai_send_reorder(a: A, c: Ctx) -> Res {
    require_write(&c, "orders")?;
    // The route is the AI's, whose plan feature it needs; what it makes are orders, which a plan has or not of its own.
    let access = super::plans::access_for(&a, c.tenant()).await.map_err(|_| fail(503, "Could not check your plan; try again in a moment"))?;
    if !access.has("orders") {
        return Err(fail(402, format!("Your plan ({}) does not include Orders. Ask AnnexOne to change your plan.", access.plan)));
    }
    let i: ReorderSend = c.bind("Invalid reorder")?;
    if i.orders.is_empty() || i.orders.len() > 20 {
        return Err(fail(400, "Send between 1 and 20 purchase orders at once"));
    }
    let tid = c.tenant().to_string();
    let s = settings_for(&a, &tid).await?;
    if !known_metal(&s, i.metal.as_str()) {
        return Err(fail(400, "Choose a metal from Settings → Metal and weights"));
    }
    let mut every: Vec<String> = Vec::new();
    for o in &i.orders {
        if o.vendor_id.is_empty() || o.lines.is_empty() || o.lines.len() > 100 {
            return Err(fail(400, "Each purchase order needs a supplier and between 1 and 100 lines"));
        }
        if !o.due_date.is_empty() && !valid_day(&o.due_date) {
            return Err(fail(400, "Enter the due date as a date"));
        }
        for l in &o.lines {
            if l.weight_mg < 0 || l.weight_mg > MAX_WEIGHT || l.pieces < 0 || l.pieces > 1_000_000 || l.weight_mg + l.pieces == 0 {
                return Err(fail(400, "Each line needs a weight"));
            }
            every.push(l.product_id.clone());
        }
    }
    let products = records_by_id(&a, &tid, "products", &every).await?;
    for id in &every {
        if !products.get(id).is_some_and(|p| p.metal == i.metal) {
            return Err(fail(400, "A selected product is unavailable"));
        }
    }
    let code = KINDS.iter().find(|(k, _)| *k == "orders").map(|(_, p)| *p).unwrap_or("ORD");
    let day = today();
    let mut sent: Vec<ReorderSent> = Vec::new();
    let mut saved: Vec<Record> = Vec::new();
    for o in &i.orders {
        let ids: Vec<&str> = o.lines.iter().map(|l| l.product_id.as_str()).collect();
        let filter = doc! {"tid": &tid, "cus_id": &o.vendor_id, "type": "purchase", "status": {"$ne": "draft"}, "is_delete": {"$ne": true}, "lines.pro_id": {"$in": ids}};
        let past = find_records(&a, "invoices", filter, FindOpts::new().sort(doc! {"date": -1}).limit(50).projection(doc! {"lines": 1, "date": 1})).await?;
        // The latest purchase of each product from this supplier sets the new line's wastage and rate.
        let mut last_line: HashMap<&str, &Line> = HashMap::new();
        for r in &past {
            for l in &r.lines {
                last_line.entry(l.product_id.as_str()).or_insert(l);
            }
        }
        let notes = o.notes.trim();
        let mut r = Record {
            id: new_id(),
            tenant_id: tid.clone(),
            kind: "orders".into(),
            kind_type: "purchase".into(),
            metal: i.metal.clone(),
            customer_id: o.vendor_id.clone(),
            status: "open".into(),
            date: day.clone(),
            due_date: o.due_date.clone(),
            remind: o.remind && !o.due_date.is_empty(),
            notes: if notes.is_empty() { "Reorder planned by AnnexOne AI".into() } else { notes.to_string() },
            ..Default::default()
        };
        r.code = format!("{code}-{}", r.id[..8].to_uppercase());
        for l in &o.lines {
            let p = &products[&l.product_id];
            let mut line = Line {
                product_id: l.product_id.clone(),
                touch_bps: l.touch_bps,
                weight_mg: l.weight_mg,
                pieces: l.pieces,
                rate_type: "weight".into(),
                wastage_bps: p.purchase_wastage_bps,
                label: l.label.clone(),
                note: l.note.clone(),
                touch_to_bps: l.touch_to_bps,
                low_for: l.low_for.clone(),
                ..Default::default()
            };
            if let Some(last) = last_line.get(l.product_id.as_str()).filter(|x| x.rate_type != "qty" && x.rate_type != "retail") {
                line.wastage_bps = last.wastage_bps;
                (line.rate_paise, line.rate_milli) = (last.rate_paise, last.rate_milli);
                line.rate_type = if last.rate_type.is_empty() { "weight".into() } else { last.rate_type.clone() };
                if line.rate_type == "piece" && line.pieces == 0 {
                    let each = last.pieces as f64 * l.weight_mg as f64 / (line_net(last) as f64).max(1.0);
                    line.pieces = (each.round() as i64).max(1);
                }
            }
            r.lines.push(line);
        }
        r.created_at = now();
        r.updated_at = r.created_at;
        let (ar, cr, r0, tr) = (&a, &c, &r, &tid);
        let made = audit::tx(&a, || async move {
            let (a, c, tid) = (ar, cr, tr.as_str());
            let mut r = r0.clone();
            check_metal(a, tid, &mut r).await?;
            let Ok(vendor) = get_record(a, tid, "customers", &r.customer_id).await else {
                return Err(biz("Select a supplier from this company"));
            };
            same_book(a, tid, &vendor, &r.metal).await?;
            r.customer_name = vendor.name.clone();
            price_lines(a, tid, &mut r).await?;
            validate_record(&r)?;
            share_order(a, tid, &mut r).await?;
            save_record(a, &r).await?;
            audit::change(a, c, "created orders", "orders", &r.id, &format!("{} · AI reorder", r.code), None, Some(&audit::snap(&r))).await?;
            Ok::<_, E>(r)
        })
        .await;
        let r = match made {
            Ok(r) => r,
            Err(E::Biz(m)) if !sent.is_empty() => return Err(biz(format!("{} purchase order{} made, then: {m}", sent.len(), plural(sent.len()))).into()),
            Err(e) => return Err(e.into()),
        };
        sent.push(ReorderSent { id: r.id.clone(), code: r.code.clone(), vendor: r.customer_name.clone(), on_aes: !r.aes_to.is_empty(), aes_name: r.aes_name.clone(), lines: r.lines.len() });
        saved.push(r);
    }
    index_records(&a, &saved);
    for r in &saved {
        emit_shared(&a, "", r);
    }
    let via_aes = sent.iter().filter(|s| s.on_aes).count();
    let mut message = format!("{} purchase order{} made", sent.len(), plural(sent.len()));
    if via_aes > 0 {
        message += &format!("; {via_aes} sent on AES to suppliers on AnnexOne");
    }
    ok(201, &message, &sent)
}
