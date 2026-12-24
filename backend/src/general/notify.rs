//! Low stock emails: a product at or under its minimum, a rack at or under its low weight, a product short in a range
//! group. Each is emailed once each time it goes low, and again only after it was back above its limit.

use std::collections::HashSet;
use std::time::Duration;

use bson::doc;

use crate::commodities::metals::{group_path_of, range_held, range_label_of, settings_of};
use super::store::{find_records, read_company};
use super::A;
use crate::db::{DbError, FindOpts};
use crate::kv::Op;
use crate::mdl::{Company, Record, Settings};

/// LowItem is a record that is low and its line in the email.
struct LowItem {
    id: String,
    line: String,
}

/// LowNotice is one kind of low alert: its Redis set and the words of its email.
struct LowNotice {
    name: &'static str,
    title: &'static str,
    noun: &'static str,
    intro: &'static str,
    after: &'static str,
}

const LOW_STOCK: LowNotice = LowNotice { name: "low-stock", title: "Low stock", noun: "product", intro: "These products are at or under their minimum stock:", after: "You get one email each time a product goes low." };
const LOW_RACKS: LowNotice = LowNotice {
    name: "low-racks",
    title: "Low rack alert",
    noun: "rack",
    intro: "These racks are at or under their low weight:",
    after: "Open AnnexOne and press the bell at the top to fill each rack or remove it. You get one email each time a rack goes low.",
};
const LOW_RANGES: LowNotice = LowNotice {
    name: "low-ranges",
    title: "Range group low",
    noun: "product",
    intro: "These products hold their minimum stock or less in a range group, their touches in its range added together:",
    after: "Products, Range groups shows each group's products and touches. You get one email each time a product goes low in a group.",
};

/// low_stock says why a product is low, or nothing: its total stock at or under its minimum. The same test as the
/// app's "Low stock" badge.
fn low_stock(p: &Record, weight: &(dyn Fn(i64) -> String + Sync)) -> Vec<String> {
    let total: i64 = p.stocks.iter().map(|s| s.weight_mg).sum();
    if p.min_stock_mg > 0 && total <= p.min_stock_mg {
        return vec![format!("{} in stock, minimum {}", weight(total), weight(p.min_stock_mg))];
    }
    Vec::new()
}

/// low_rack says why a rack is low, or nothing: its weight at or under its own low weight, or the default in
/// Settings. An empty rack counts. A box (sold whole) and a rack counting pieces alone have no low weight. The same
/// test as the app's isLowRack.
fn low_rack(r: &Record, s: &Settings, weight: &(dyn Fn(i64) -> String + Sync)) -> String {
    if r.is_box || r.rack_qty == "piece" {
        return String::new();
    }
    let limit = if r.min_stock_mg == 0 { s.rack_low_mg } else { r.min_stock_mg };
    if limit <= 0 || r.weight_mg > limit {
        return String::new();
    }
    let held = if r.weight_mg > 0 { weight(r.weight_mg) } else { "Empty".to_string() };
    format!("{held}, low at {}", weight(limit))
}

/// notify_low emails the company about products and racks that have just gone low, in one email for each.
pub async fn notify_low(a: &A, tid: &str) {
    let run = async {
        let Ok(company) = read_company(a, tid).await else { return };
        let set = settings_of(&company);
        if !set.low_stock_mail {
            return;
        }
        let decimals = set.weight_decimals.clamp(0, 9) as usize;
        let weight = move |mg: i64| format!("{:.*} g", decimals, mg as f64 / 1000.0);
        match low_products(a, tid, &weight).await {
            Ok(low) => mail_low(a, &company, &set, &LOW_STOCK, low).await,
            Err(e) => tracing::warn!("low stock: reading products failed: {e}"),
        }
        match low_racks(a, tid, &set, &weight).await {
            Ok(low) => mail_low(a, &company, &set, &LOW_RACKS, low).await,
            Err(e) => tracing::warn!("low racks: reading racks failed: {e}"),
        }
        match low_ranges(a, &company, &weight).await {
            Ok(low) => mail_low(a, &company, &set, &LOW_RANGES, low).await,
            Err(e) => tracing::warn!("low range groups: reading products failed: {e}"),
        }
    };
    let _ = tokio::time::timeout(Duration::from_secs(30), run).await;
}

/// low_products lists the products at or under a minimum.
async fn low_products(a: &A, tid: &str, weight: &(dyn Fn(i64) -> String + Sync)) -> Result<Vec<LowItem>, DbError> {
    let products = find_records(a, "products", doc! {"tid": tid, "is_delete": {"$ne": true}, "min_wt": {"$gt": 0}}, FindOpts::new()).await?;
    Ok(products
        .iter()
        .filter_map(|p| {
            let why = low_stock(p, weight);
            (!why.is_empty()).then(|| LowItem { id: p.id.clone(), line: format!("- {} ({}, {}): {}", p.name, p.code, p.metal, why.join("; ")) })
        })
        .collect())
}

/// low_racks lists the racks at or under their low weight. With no default in Settings, only racks with their own
/// low weight can be.
async fn low_racks(a: &A, tid: &str, set: &Settings, weight: &(dyn Fn(i64) -> String + Sync)) -> Result<Vec<LowItem>, DbError> {
    let mut filter = doc! {"tid": tid, "is_delete": {"$ne": true}};
    if set.rack_low_mg == 0 {
        filter.insert("min_wt", doc! {"$gt": 0});
    }
    let racks = find_records(a, "racks", filter, FindOpts::new()).await?;
    Ok(racks
        .iter()
        .filter_map(|r| {
            let why = low_rack(r, set, weight);
            (!why.is_empty()).then(|| LowItem { id: r.id.clone(), line: format!("- {} ({}): {why}", r.name, r.code) })
        })
        .collect())
}

/// low_ranges lists the products short in a range group they hold a minimum in.
async fn low_ranges(a: &A, company: &Company, weight: &(dyn Fn(i64) -> String + Sync)) -> Result<Vec<LowItem>, DbError> {
    let mut ids: Vec<String> = company.range_groups.iter().flat_map(|g| g.product_ids.iter().filter(|id| g.min_of(id) > 0).cloned()).collect();
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    ids.sort();
    ids.dedup();
    let rows = find_records(a, "products", doc! {"_id": {"$in": ids}, "tid": &company.id, "is_delete": {"$ne": true}}, FindOpts::new()).await?;
    let products: std::collections::HashMap<&str, &Record> = rows.iter().map(|p| (p.id.as_str(), p)).collect();
    let groups = &company.range_groups;
    let mut low = Vec::new();
    for g in groups {
        for id in &g.product_ids {
            let min = g.min_of(id);
            let Some(p) = products.get(id.as_str()) else { continue };
            if min <= 0 {
                continue;
            }
            let held = range_held(groups, g, p);
            if held <= min {
                low.push(LowItem {
                    id: format!("{}:{id}", g.id),
                    line: format!("- {} in {} ({}, {}): {}, minimum {}, short {}", p.name, group_path_of(groups, g), g.metal, range_label_of(groups, g), weight(held), weight(min), weight(min - held)),
                });
            }
        }
    }
    Ok(low)
}

/// LOW_KEEP is how long Redis remembers what is low without a check: each check renews it, so only a company that
/// changed nothing for that long is forgotten (and may get one email again), and a deleted one goes.
const LOW_KEEP: Duration = Duration::from_secs(30 * 24 * 3600);

/// mail_low emails the company (Settings.MailTo, or its business email) about the listed records that have just gone
/// low. Redis remembers which are low, so each one is emailed once each time it drops, and again only after it was
/// back above its limit. The check is one round trip, however many records it covers.
async fn mail_low(a: &A, company: &Company, set: &Settings, n: &LowNotice, items: Vec<LowItem>) {
    let key = format!("annexprime:{}:{}:{}", a.cfg.database, n.name, company.id);
    let known = match a.kv.one(Op::SMembers(key.clone())).await {
        Ok(v) => v.strings(),
        Err(e) => {
            tracing::warn!("{}: {e}", n.name);
            return;
        }
    };
    let low: HashSet<&str> = items.iter().map(|x| x.id.as_str()).collect();
    let mut ops: Vec<Op> = items.iter().map(|x| Op::SAdd(key.clone(), vec![x.id.clone()])).collect();
    // Records back above their limit (or deleted) can be emailed again when they next go low.
    let gone: Vec<String> = known.into_iter().filter(|id| !low.contains(id.as_str())).collect();
    if !gone.is_empty() {
        ops.push(Op::SRem(key.clone(), gone));
    }
    ops.push(Op::Expire(key.clone(), LOW_KEEP));
    let added = match a.kv.run(ops).await {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!("{}: {e}", n.name);
            return;
        }
    };
    let (mut fresh, mut lines) = (Vec::new(), Vec::new());
    for (i, x) in items.iter().enumerate() {
        if added.get(i).is_some_and(|v| v.int() == 1) {
            fresh.push(x.id.clone());
            lines.push(x.line.clone());
        }
    }
    if fresh.is_empty() {
        return;
    }
    let to = if set.mail_to.is_empty() { vec![company.email.clone()] } else { set.mail_to.clone() };
    let subject = format!("{}: {} {}{} at {}", n.title, fresh.len(), n.noun, if fresh.len() == 1 { "" } else { "s" }, company.name.split_whitespace().collect::<Vec<_>>().join(" "));
    let body = format!("{}\r\n\r\n{}\r\n\r\n{} Change who gets these in AnnexOne: Settings, Notifications.\r\n", n.intro, lines.join("\r\n"), n.after);
    let mut sent = 0;
    for addr in to {
        // The addresses are what someone typed in Settings, so a day's emails to them have an end.
        if !super::mail::room(a, "low-mail", &company.id, 60).await {
            return;
        }
        match super::mail::send(a, &addr, &subject, &body).await {
            Ok(()) => sent += 1,
            Err(e) => tracing::warn!("{} email to {addr} failed: {e}", n.name),
        }
    }
    // Emailed to nobody: the next change tries again. Where one address got it, trying again for another that keeps
    // failing would email the first one each time.
    if sent == 0 {
        let _ = a.kv.one(Op::SRem(key.clone(), fresh)).await;
    }
}
