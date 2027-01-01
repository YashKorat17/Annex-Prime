//! Product auto-remove (Settings → Racks → Product auto-remove), as rack auto-remove (rackclear.rs) does for
//! racks: a product's stock line of a set weight or less, that no stock came onto and no issued bill sold for a set time
//! (1, 2, 6 or 12 months, or a number of days), comes off the product. A product can set its own weight on its form
//! (clr_wt); the rest use the company's (set.pc_wt). The stock is gone, so the racks holding that product at that touch
//! let it go too. Every removal is written to the product's history as a stock adjustment by "Automatic", so its page
//! shows when each line went and how much. Runs two minutes after start, then every hour, and when Settings is saved.

use std::sync::Arc;
use std::time::Duration;

use bson::{Bson, Document};
use chrono::{Months, Utc};
use rustc_hash::FxHashSet;
use serde_json::{json, Value};

use crate::auth::AuthedActor;
use crate::general::book::{day_string, ist_day_of_millis};
use crate::docdb::{encode_str_key, successor};
use crate::docidx::encode_bson_val;
use crate::general::handlers::AppState;
use crate::ops::{bson_now_ms, grams_label, qty_label, spawn_audit};
use crate::general::records_ext::{gbool, gi64, gstr, is_live, move_rack, rack_lines_for, touch_at, Fill};

const PATH: &str = "/api/auto/product-clear";

/// The times Settings offers: 1, 2, 6 or 12 months, or any number of days up to ten years.
pub fn valid_clear(after: i64, unit: &str) -> bool {
    (unit == "months" && matches!(after, 1 | 2 | 6 | 12)) || (unit == "days" && (1..=3650).contains(&after))
}

/// "6 months", "1 day": the time in words, for the history.
fn period_label(after: i64, unit: &str) -> String {
    let one = if unit == "days" { "day" } else { "month" };
    format!("{after} {one}{}", if after == 1 { "" } else { "s" })
}

/// Who the history names for a change nobody asked for in a request.
fn automatic(tid: &str) -> AuthedActor {
    AuthedActor {
        tenant_id: tid.to_string(),
        user_id: String::new(),
        name: "Automatic".into(),
        email: String::new(),
        role: "system".into(),
        root: false,
        ai_full: false,
        upload_mb: 0,
        csrf: String::new(),
        bearer: false,
        ip: String::new(),
        ua: String::new(),
    }
}

pub fn spawn_product_clear_loop(state: Arc<AppState>) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(120)).await;
        loop {
            super::lead::turn().await;
            clear_due(&state).await;
            tokio::time::sleep(Duration::from_secs(3600)).await;
        }
    });
}

/// Every company that turned it on, read through its partial index (set.pc_on_1), so the hourly check never walks them all.
async fn clear_due(state: &AppState) {
    let p = encode_bson_val(Some(&Bson::Boolean(true)), true);
    let rows = match state.db.query_idx_docs(&state.db.main_db, "companies", "set.pc_on_1", p, None, None, false, false, Some(100_000)).await {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!("product auto-remove: {e:#}");
            return;
        }
    };
    for (co, _) in rows {
        let tid = gstr(&co, "_id");
        match clear_products(state, &co).await {
            Ok(n) if n > 0 => state.redis.publish_changed(&tid, "records", "", true),
            Ok(_) => {}
            Err(e) => tracing::warn!("product auto-remove for {tid}: {e:#}"),
        }
    }
}

/// The stock touches of one product that an issued invoice or retail bill dated since that day sold: that stock is in use.
/// Bills are read through their product index (tid, lines.pro_id, date), so only this product's recent bills are read.
async fn sold_since(state: &AppState, tid: &str, pid: &str, since_day: &str) -> anyhow::Result<FxHashSet<i64>> {
    let mut out = FxHashSet::default();
    let at_product = encode_bson_val(Some(&Bson::String(pid.to_string())), false);
    let mut c_lo = at_product.clone();
    c_lo.extend_from_slice(&encode_bson_val(Some(&Bson::String(since_day.to_string())), false));
    for kind in ["invoices", "retail"] {
        let bills = state.db.query_idx_docs(&state.db.main_db, kind, "tid_1_lines.pro_id_1_date_1", encode_str_key(tid), Some(c_lo.clone()), successor(&at_product), false, false, Some(20_000)).await?;
        for (b, _) in bills {
            if !is_live(&b) || gstr(&b, "status") == "draft" || gstr(&b, "tid") != tid {
                continue;
            }
            for l in b.get_array("lines").map(|a| a.iter().filter_map(Bson::as_document).collect::<Vec<_>>()).unwrap_or_default() {
                if gstr(l, "pro_id") == pid {
                    let st = gi64(l, "s_touch");
                    out.insert(if st > 0 { st } else { gi64(l, "touch") });
                }
            }
        }
    }
    Ok(out)
}

/// Takes one company's small, idle stock lines off its products and says how many went.
pub async fn clear_products(state: &AppState, co: &Document) -> anyhow::Result<usize> {
    let Ok(set) = co.get_document("set") else { return Ok(0) };
    if !gbool(set, "pc_on") || co.contains_key("del_at") {
        return Ok(0);
    }
    let (default_mg, after, unit) = (gi64(set, "pc_wt"), gi64(set, "pc_n"), gstr(set, "pc_u"));
    if !valid_clear(after, &unit) {
        return Ok(0);
    }
    let tid = gstr(co, "_id");
    let now = Utc::now();
    let since = if unit == "days" { now - chrono::Duration::days(after) } else { now.checked_sub_months(Months::new(after as u32)).unwrap_or(now) };
    let since_ms = since.timestamp_millis();
    let since_day = day_string(ist_day_of_millis(since_ms));
    let period = period_label(after, &unit);
    let actor = automatic(&tid);
    let mut removed = 0usize;
    for (p, _) in state.db.find_docs_by_tid(&state.db.main_db, "products", &tid).await? {
        if !is_live(&p) || gstr(&p, "tid") != tid {
            continue;
        }
        // The product's own weight, else the company's; a line counted in pieces alone has no weight to judge by, so it stays.
        let own = gi64(&p, "clr_wt");
        let limit = if own > 0 { own } else { default_mg };
        if limit <= 0 {
            continue;
        }
        let made = p.get_datetime("c_at").map(|d| d.timestamp_millis()).unwrap_or(0);
        // When weight last came onto the line (lines older than that date use the product's own date).
        let idle = |s: &Document| {
            let w = gi64(s, "wt");
            w > 0 && w <= limit && s.get_datetime("at").map(|d| d.timestamp_millis()).unwrap_or(made) < since_ms
        };
        let touches: Vec<i64> = p.get_array("stk").map(|a| a.iter().filter_map(Bson::as_document).filter(|s| idle(s)).map(|s| gi64(s, "touch")).collect()).unwrap_or_default();
        if touches.is_empty() {
            continue;
        }
        let pid = gstr(&p, "_id");
        let sold = sold_since(state, &tid, &pid, &since_day).await?;
        let out: Vec<i64> = touches.into_iter().filter(|t| !sold.contains(t)).collect();
        if out.is_empty() {
            continue;
        }
        // Read again inside the write: a line that moved since the check stays.
        let res = state.db.update_doc_with(&state.db.main_db, "products", &pid, |old| {
            if old.get_str("tid").ok() != Some(tid.as_str()) || !is_live(old) {
                return Ok(None);
            }
            let mut d = old.clone();
            let lines: Vec<Document> = d.get_array("stk").map(|a| a.iter().filter_map(Bson::as_document).cloned().collect()).unwrap_or_default();
            let (gone, keep): (Vec<Document>, Vec<Document>) = lines.into_iter().partition(|s| out.contains(&gi64(s, "touch")) && idle(s));
            if gone.is_empty() {
                return Ok(None);
            }
            if keep.is_empty() { d.remove("stk"); } else { d.insert("stk", keep.into_iter().map(Bson::Document).collect::<Vec<_>>()); }
            d.insert("u_at", bson_now_ms());
            Ok(Some((d, gone)))
        }).await?;
        let Some((before, after, gone)) = res else { continue };
        state.redis.index_record_search(&tid, "products", &pid, &after);
        let name = gstr(&after, "name");
        for s in &gone {
            let touch = gi64(s, "touch");
            let words = format!("{}{}", qty_label(gi64(s, "wt"), gi64(s, "pcs")), touch_at(touch));
            // The racks holding it give it up; their refill marks fall with it, so no refill is suggested for stock that is gone.
            let (racks, _, _) = rack_lines_for(state, &tid, &pid, touch).await;
            for (rid, w, pcs) in racks {
                let _ = move_rack(state, &actor, &rid, &pid, touch, -w, -pcs, &format!("{name} · auto-removed {words}"), PATH, Fill::Lower).await;
            }
            let detail = format!("Auto-removed {words} of {name}: {} or less, not used for {period}", grams_label(limit));
            let snap = |d: &Document| -> Value {
                json!({ "stocks": d.get_array("stk").map(|a| a.iter().filter_map(Bson::as_document).map(|s| json!({ "touchBps": gi64(s, "touch"), "weightMg": gi64(s, "wt"), "pieces": gi64(s, "pcs") })).collect::<Vec<_>>()).unwrap_or_default() })
            };
            // "adjusted stock" is what the product's History tab lists, so the removal shows there beside the hand-made ones.
            spawn_audit(&state.db, &actor, "adjusted stock", "products", &pid, &detail, "POST", PATH, Some(&snap(&before)), Some(&snap(&after)));
        }
        removed += gone.len();
    }
    Ok(removed)
}
