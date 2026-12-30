//! The server's own rounds: customer dues, idle rack stock, late works, AES bills not yet in the books, accounts whose
//! deletion is due, and the start-up backfills (company usernames, Self employees, phone keys).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;

use bson::{doc, Document};
use chrono::{Months, Utc};

use super::audit;
use super::events::{mail_company, notice};
use super::lead;
use crate::commodities::metals::{metals_of, settings_of, touch_label};
use super::record_ops::rupees;
use super::store::{col, find_records, index_records, read_company, records_by_id, set_fields, with_names};
use super::util::{ist, new_id, now, phone_keys, today};
use super::A;
use crate::db::FindOpts;
use crate::m::Time;
use crate::mdl::{User, metal_bson, Audit, Company, Notice, Record, RackItem, Settings, NOTICE_AES, NOTICE_DUE, NOTICE_WORK_DUE};

/// every runs a round after a first wait, then again each period, until the server stops; a round that panics is
/// logged and the next one still runs. Of several servers the leader alone runs them (lead.rs).
fn every<F, Fut>(a: &A, name: &'static str, first: Duration, period: Duration, round: F)
where
    F: Fn(A) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let a = a.clone();
    tokio::spawn(async move {
        tokio::select! {
            _ = a.quit.cancelled() => return,
            _ = tokio::time::sleep(first) => {}
        }
        loop {
            lead::turn().await;
            if let Err(e) = tokio::spawn(round(a.clone())).await {
                tracing::error!("{name}: {e}");
            }
            tokio::select! {
                _ = a.quit.cancelled() => return,
                _ = tokio::time::sleep(period) => {}
            }
        }
    });
}

/// start_loops starts every round.
pub fn start_loops(a: &A) {
    let hour = Duration::from_secs(3600);
    every(a, "rack auto-remove", Duration::from_secs(60), hour, |a| async move { clear_due_racks(&a).await });
    every(a, "account deletion", Duration::from_secs(120), hour, |a| async move { delete_due_accounts(&a).await });
    every(a, "AES reminders", Duration::from_secs(180), hour, |a| async move { remind_aes(&a).await });
    every(a, "late works", Duration::from_secs(360), hour, |a| async move { notice_late_works(&a).await });
    every(a, "customer dues", Duration::from_secs(480), hour, |a| async move { notice_customer_dues(&a).await });
    every(a, "file archive", Duration::from_secs(90), hour, |a| async move { super::archive::pack_unused(&a).await });
    let b = a.clone();
    tokio::spawn(async move { fill_phone_keys(&b).await });
}

/// auto logs a change the app made by itself, with nobody signed in behind it.
pub async fn audit_auto(a: &A, tid: &str, action: &str, entity: &str, id: &str, detail: &str, before: Option<&Record>, after: Option<&Record>) -> Result<(), crate::db::DbError> {
    let snap = |r: Option<&Record>| r.map(audit::rec_snap);
    let (b, af) = (snap(before), snap(after));
    audit::auto(a, tid, action, entity, id, detail, b.as_ref(), af.as_ref()).await
}

// ----- customer dues -----

/// days_between counts whole days from one YYYY-MM-DD date to another (0 when either is not a date or to is earlier).
fn days_between(from: &str, to: &str) -> i64 {
    let day = |s: &str| chrono::NaiveDate::parse_from_str(&s[..s.len().min(10)], "%Y-%m-%d").ok();
    match (day(from), day(to)) {
        (Some(a), Some(b)) if b >= a => (b - a).num_days(),
        _ => 0,
    }
}

/// due_alert says whether a party is due a reminder: it owes at least min_paise and min_fine_mg (0: any; at least one
/// of the two must be owed) and its last payment is more than days old; with no payment yet, its first bill. A new bill
/// does not restart the count: only a payment does. It gives how many days.
#[allow(clippy::too_many_arguments)]
fn due_alert(owed_paise: i64, owed_fine_mg: i64, min_paise: i64, min_fine_mg: i64, last_payment: &str, first_bill: &str, today: &str, days: i64) -> (bool, i64) {
    if days < 1 || (owed_paise <= 0 && owed_fine_mg <= 0) || owed_paise < min_paise || owed_fine_mg < min_fine_mg {
        return (false, 0);
    }
    let since = if last_payment.is_empty() { first_bill } else { last_payment };
    if since.is_empty() {
        return (false, 0);
    }
    let age = days_between(since, today);
    (age > days, age)
}

/// grams_text writes milligrams as grams with three decimals.
fn grams_text(mg: i64) -> String {
    format!("{:.3}", mg as f64 / 1000.0)
}

/// dates_of is the oldest and newest date of a company's posted bills or payments, by customer and stored metal.
async fn dates_of(a: &A, kind: &str, filter: Document) -> Result<HashMap<String, (String, String)>, crate::db::DbError> {
    let rows = col(a, kind).aggregate(vec![doc! {"$match": filter}, doc! {"$group": {"_id": {"p": "$cus_id", "c": "$c"}, "f": {"$min": "$date"}, "d": {"$max": "$date"}}}]).await?;
    let mut out = HashMap::with_capacity(rows.len());
    for r in rows {
        let id = r.get_document("_id").cloned().unwrap_or_default();
        let key = format!("{}|{}", id.get_str("p").unwrap_or_default(), id.get_str("c").unwrap_or_default());
        out.insert(key, (r.get_str("f").unwrap_or_default().to_string(), r.get_str("d").unwrap_or_default().to_string()));
    }
    Ok(out)
}

/// stopped says AnnexOne suspended the company's account: its daily notices and emails rest until it opens again.
async fn stopped(a: &A, tid: &str) -> bool {
    super::plans::access_for(a, tid).await.map_or(true, |x| !x.suspended.is_empty())
}

/// notice_customer_dues looks at every company that asked for customer dues, from 9 in the morning.
async fn notice_customer_dues(a: &A) {
    if Utc::now().with_timezone(&ist()).format("%H").to_string().parse::<u32>().unwrap_or(0) < 9 {
        return;
    }
    let companies: Vec<Company> = match col(a, "companies").find_as(doc! {"set.due_on": true, "del_at": {"$exists": false}}, FindOpts::new()).await {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!("customer dues: {e}");
            return;
        }
    };
    for company in companies {
        if company.delete_at.is_some() || stopped(a, &company.id).await {
            continue;
        }
        if let Err(e) = customer_dues(a, &company).await {
            tracing::warn!("customer dues of {}: {e}", company.id);
        }
    }
}

/// customer_dues notifies one company of its customers' dues: a customer's balance in a metal at least the amounts
/// set, its last payment (with none yet, its first bill) more than the days set ago, and again every that many days.
async fn customer_dues(a: &A, company: &Company) -> Result<(), crate::db::DbError> {
    let set = settings_of(company);
    if !set.due_alert || set.due_days < 1 {
        return Ok(());
    }
    let (tid, at) = (company.id.as_str(), now());
    let today = today();
    let bills = dates_of(a, "invoices", doc! {"tid": tid, "status": {"$in": ["issued", "partial", "paid"]}, "is_delete": {"$ne": true}}).await?;
    // Payments the customer made (not ones the company paid out).
    let pays = dates_of(a, "payments", doc! {"tid": tid, "status": "completed", "dir": {"$ne": "paid"}, "is_delete": {"$ne": true}}).await?;
    let customers = find_records(a, "customers", doc! {"tid": tid, "is_delete": {"$ne": true}, "is_settle": {"$ne": true}}, FindOpts::new().limit(20000)).await?;
    let mut lines = Vec::new();
    let mut link = "/customers".to_string();
    for p in &customers {
        for m in metals_of(&set) {
            let metal = m.name.as_str();
            let owed = p.closing_amount_of(metal);
            let fine = if m.kind == "imitation" { 0 } else { p.closing_fine_of(metal) };
            let key = format!("{}|{}", p.id, metal_bson(metal));
            let (first, last_bill) = bills.get(&key).cloned().unwrap_or_default();
            let last_pay = pays.get(&key).map(|x| x.1.clone()).unwrap_or_default();
            let (on, days) = due_alert(owed, fine, set.due_min_paise, set.due_min_fine_mg, &last_pay, &first, &today, set.due_days);
            if !on {
                continue;
            }
            // Claimed first, so two runs at once send nothing twice; again only once DueDays have gone by.
            let id = format!("{tid}|{}|{metal}", p.id);
            let again = Time::from_ms(at.ms() - set.due_days * 24 * 3600 * 1000);
            let claimed = a
                .db
                .collection("due_notices")
                .upsert_one(doc! {"_id": &id, "$or": [{"at": {"$lte": again.bson()}}, {"at": {"$exists": false}}]}, doc! {"$set": {"tid": tid, "at": at.bson()}})
                .await;
            match claimed {
                Err(e) if e.is_dup() => continue, // notified less than DueDays ago
                Err(e) => return Err(e),
                Ok(r) if r.modified == 0 && r.upserted == 0 => continue,
                Ok(_) => {}
            }
            let mut owes = Vec::new();
            if owed > 0 {
                owes.push(rupees(owed));
            }
            if fine > 0 {
                owes.push(format!("{} g fine {}", grams_text(fine), metal.to_lowercase()));
            }
            let mut when = Vec::new();
            if !last_pay.is_empty() {
                when.push(format!("last payment {last_pay}"));
            } else {
                when.push("no payment yet".to_string());
                when.push(format!("first bill {first}"));
            }
            if !last_bill.is_empty() && last_bill != first {
                when.push(format!("last bill {last_bill}"));
            }
            lines.push(format!("{} owes {} in {metal}, no payment for {days} days ({})", p.name, owes.join(" and "), when.join(", ")));
            link = format!("/customers/{}", p.id);
        }
    }
    if lines.is_empty() {
        return Ok(());
    }
    let mut text = lines[0].clone();
    if lines.len() > 1 {
        link = "/customers".into();
        text = format!("{} customers have not paid for over {} days: {}", lines.len(), set.due_days, lines[..lines.len().min(3)].join("; "));
        if lines.len() > 3 {
            text += "…";
        }
    }
    notice(a, tid, Notice { kind: NOTICE_DUE.into(), text, link, ..Default::default() }, false).await;
    if set.due_mail {
        let body = format!("{}.\r\n\r\nSee them in AnnexOne under Customers. Change this in Settings, Notifications, Customer dues.\r\n", lines.join(".\r\n"));
        let (a2, tid2) = (a.clone(), tid.to_string());
        tokio::spawn(async move { mail_company(&a2, &tid2, "Customer dues on AnnexOne", &body).await });
    }
    Ok(())
}

// ----- idle rack stock -----

/// rack_clear_since is the start of the time a line must have gone unused.
fn rack_clear_since(s: &Settings, at: chrono::DateTime<Utc>) -> chrono::DateTime<Utc> {
    if s.rack_clear_unit == "days" {
        return at - chrono::Duration::days(s.rack_clear_after);
    }
    at.checked_sub_months(Months::new(s.rack_clear_after.max(0) as u32)).unwrap_or(at)
}

/// rack_clear_label words the time for the activity log: "6 months", "1 day".
fn rack_clear_label(s: &Settings) -> String {
    let unit = if s.rack_clear_after == 1 { s.rack_clear_unit.trim_end_matches('s') } else { s.rack_clear_unit.as_str() };
    format!("{} {unit}", s.rack_clear_after)
}

/// last_moved is when a rack line's weight last changed; lines saved before those dates existed use the rack's.
fn last_moved(i: &RackItem, rack: &Record) -> Time {
    if !i.used_at.is_zero() {
        i.used_at
    } else if !i.added_at.is_zero() {
        i.added_at
    } else {
        rack.updated_at
    }
}

/// billed_since lists the products and touches on issued bills dated since then: that stock is in use.
async fn billed_since(a: &A, tid: &str, since: &str) -> Result<HashSet<(String, i64)>, crate::db::DbError> {
    let mut billed = HashSet::new();
    for kind in ["invoices", "retail"] {
        let bills = find_records(
            a,
            kind,
            doc! {"tid": tid, "is_delete": {"$ne": true}, "status": {"$ne": "draft"}, "date": {"$gte": since}},
            FindOpts::new().projection(doc! {"lines.pro_id": 1, "lines.touch": 1, "lines.s_touch": 1}),
        )
        .await?;
        for b in bills {
            for l in &b.lines {
                billed.insert((l.product_id.clone(), l.stock_touch()));
            }
        }
    }
    Ok(billed)
}

/// clear_racks takes a company's small, unused lines off its racks and says how many went. Only the rack changes:
/// product stock stays, so the weight can be placed on a rack again.
async fn clear_racks(a: &A, company: &Company) -> Result<usize, crate::db::DbError> {
    let s = settings_of(company);
    if !s.rack_clear {
        return Ok(0);
    }
    // A box is sold whole, so nothing comes off it by itself.
    let mut racks = find_records(a, "racks", doc! {"tid": &company.id, "is_delete": {"$ne": true}, "box": {"$ne": true}, "r_items.wt": {"$lte": s.rack_clear_mg}}, FindOpts::new()).await?;
    if racks.is_empty() {
        return Ok(0);
    }
    with_names(a, &mut racks).await;
    let at = now();
    let since = rack_clear_since(&s, at.chrono());
    let since_t = Time::from_chrono(since);
    let billed = billed_since(a, &company.id, &since.format("%Y-%m-%d").to_string()).await?;
    let mut removed = 0;
    for rack in racks {
        let (mut keep, mut gone) = (Vec::new(), Vec::new());
        for i in &rack.rack_items {
            // A line counted in pieces alone has no weight to judge by, so it stays.
            if i.weight_mg <= s.rack_clear_mg && (i.weight_mg > 0 || i.pieces == 0) && last_moved(i, &rack).before(since_t) && !billed.contains(&(i.product_id.clone(), i.touch_bps)) {
                gone.push(i.clone());
            } else {
                keep.push(i.clone());
            }
        }
        if gone.is_empty() {
            continue;
        }
        let mut after = rack.clone();
        (after.weight_mg, after.updated_at) = (keep.iter().map(|i| i.weight_mg).sum(), at);
        after.rack_items = keep;
        let names: Vec<String> = gone.iter().map(|i| format!("{} {} {:.3} g", i.product_name, touch_label(i.touch_bps), i.weight_mg as f64 / 1000.0)).collect();
        let detail = format!("Rack {}: {} · {:.3} g or less, not used for {}", rack.name, names.join(", "), s.rack_clear_mg as f64 / 1000.0, rack_clear_label(&s));
        // A rack someone changed since it was read waits for the next check.
        let (ar, rr, afr, dr, tr) = (a, &rack, &after, &detail, company.id.as_str());
        let changed = audit::tx(a, || async move {
            let res = col(ar, "racks")
                .update_one(doc! {"_id": &rr.id, "tid": tr, "u_at": rr.updated_at.bson()}, set_fields(doc! {"r_items": crate::m::to_bson(&afr.rack_items), "wt": afr.weight_mg, "u_at": afr.updated_at.bson()}))
                .await?;
            if res.modified != 1 {
                return Ok::<_, crate::db::DbError>(false);
            }
            audit_auto(ar, tr, "auto-removed rack stock", "racks", &rr.id, dr, Some(rr), Some(afr)).await?;
            Ok(true)
        })
        .await?;
        if changed {
            removed += gone.len();
            index_records(a, &[after]);
        }
    }
    Ok(removed)
}

/// clear_due_racks checks every company that turned the rack auto-remove on.
async fn clear_due_racks(a: &A) {
    let companies: Vec<Company> = match col(a, "companies").find_as(doc! {"set.rc_on": true}, FindOpts::new()).await {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!("rack auto-remove: {e}");
            return;
        }
    };
    for c in companies {
        match clear_racks(a, &c).await {
            Err(e) => tracing::warn!("rack auto-remove for {}: {e}", c.id),
            Ok(n) if n > 0 => {
                // No request behind this change, so the stock watch and the live update are called here.
                super::notify::notify_low(a, &c.id).await;
                super::live::changed(a, &c.id, "records", "");
            }
            Ok(_) => {}
        }
    }
}

// ----- late works -----

/// notice_late_works tells companies of their unfinished works past the days they should take.
async fn notice_late_works(a: &A) {
    let tids = match col(a, "works").distinct("tid", doc! {"open": true, "due_ntf": {"$exists": false}, "is_delete": {"$ne": true}, "is_settle": {"$ne": true}}).await {
        Ok(t) => t,
        Err(e) => {
            tracing::warn!("late works: {e}");
            return;
        }
    };
    for tid in tids.iter().filter_map(|t| t.as_str()) {
        let Ok(company) = read_company(a, tid).await else { continue };
        if company.delete_at.is_some() || stopped(a, tid).await {
            continue;
        }
        if let Err(e) = notice_late(a, &company).await {
            tracing::warn!("late works of {tid}: {e}");
        }
    }
}

async fn notice_late(a: &A, company: &Company) -> anyhow::Result<()> {
    let tid = company.id.as_str();
    let Some(report) = crate::general::handlers::works_due_report(&a.old, tid).await else { return Ok(()) };
    if report.late_items.is_empty() {
        return Ok(());
    }
    let ids: Vec<String> = report.late_items.iter().map(|i| i.work_id.clone()).collect();
    let by_id = records_by_id(a, tid, "works", &ids).await?;
    let mut open: Vec<Record> = report.late_items.iter().filter_map(|i| by_id.get(&i.work_id).cloned()).collect();
    with_names(a, &mut open).await;
    let by_id: HashMap<String, Record> = open.into_iter().map(|r| (r.id.clone(), r)).collect();
    let mut lines = Vec::new();
    let mut link = "/works".to_string();
    let reminders = super::plans::access_for(a, tid).await.is_ok_and(|x| x.has("reminders"));
    for it in &report.late_items {
        let Some(r) = by_id.get(&it.work_id) else { continue };
        let res = col(a, "works").update_one(doc! {"_id": &r.id, "tid": tid, "open": true, "due_ntf": {"$exists": false}}, doc! {"$set": {"due_ntf": &report.today}}).await?;
        if res.modified == 0 {
            continue;
        }
        link = if lines.is_empty() { format!("/works/{}", r.id) } else { "/works".into() };
        lines.push(it.line.clone());
        if reminders {
            sync_work_reminder(a, company, r, &it.due, &it.line).await;
        }
    }
    if lines.len() > 3 {
        let text = format!("{} works are past their due dates and not finished: {}…", lines.len(), lines[..3].join("; "));
        notice(a, tid, Notice { kind: NOTICE_WORK_DUE.into(), text, link: "/works".into(), ..Default::default() }, false).await;
        return Ok(());
    }
    for line in lines {
        notice(a, tid, Notice { kind: NOTICE_WORK_DUE.into(), text: line, link: link.clone(), ..Default::default() }, false).await;
    }
    Ok(())
}

/// sync_work_reminder keeps a late work's reminder (Annex Reminder) in step with it.
async fn sync_work_reminder(a: &A, company: &Company, r: &Record, d: &crate::general::workdue::WorkDue, line: &str) {
    let what = company.work_templates.iter().find(|t| t.id == r.template_id).map(|t| t.name.clone()).unwrap_or_else(|| r.name.clone());
    let mut title = format!("{} {what}", r.code).trim().to_string();
    if !r.customer_name.is_empty() {
        title += &format!(" · {}", r.customer_name);
    }
    let link = crate::general::reminders::ReminderLink {
        kind: "works".into(),
        id: r.id.clone(),
        want: !r.is_delete && r.open && d.late >= 1,
        open: r.open && !r.is_delete,
        title,
        r_type: "work".into(),
        due: d.due_date.clone(),
        notes: line.to_string(),
        party_kind: "employees".into(),
        party_id: r.customer_id.clone(),
        remind_days: 0,
        set_days: false,
    };
    match crate::general::reminders::sync_reminder(&a.old, &r.tenant_id, link).await {
        Ok(true) => super::live::changed(a, &r.tenant_id, "reminders", ""),
        Ok(false) => {}
        Err(_) => tracing::warn!("work reminder {} failed", r.id),
    }
}

// ----- AES bills not in the books -----

/// AES_REMIND_AFTER is how long a received invoice or payment may wait before the company is reminded that it is not
/// in its own books.
const AES_REMIND_AFTER_MS: i64 = 48 * 3600 * 1000;

/// remind_aes tells each company, once per invoice or payment (again after the seller changes it), what other
/// businesses recorded with it two days ago or more that it has not marked as added to its own books.
async fn remind_aes(a: &A) {
    let cutoff = Time::from_ms(now().ms() - AES_REMIND_AFTER_MS).bson();
    let mut due: Vec<Record> = Vec::new();
    for kind in ["invoices", "payments", "orders"] {
        match find_records(
            a,
            kind,
            doc! {"aes_to": {"$gt": ""}, "aes_add": {"$exists": false}, "aes_rem": {"$exists": false}, "is_delete": {"$ne": true}, "aes_at": {"$lte": cutoff}, "u_at": {"$lte": cutoff}},
            FindOpts::new().limit(2000).projection(doc! {"tid": 1, "code": 1, "aes_to": 1}),
        )
        .await
        {
            Ok(rows) => due.extend(rows),
            Err(e) => {
                tracing::warn!("AES reminders: {e}");
                return;
            }
        }
    }
    let mut by_company: BTreeMap<String, Vec<Record>> = BTreeMap::new();
    for r in due {
        by_company.entry(r.aes_to.clone()).or_default().push(r);
    }
    for (to, rows) in by_company {
        // A business that turned receiving off, or is gone, hears nothing, but its rows are marked all the same: left
        // unmarked they would fill every round's read and the businesses after it would never be reminded.
        let quiet = match read_company(a, &to).await {
            Ok(company) => settings_of(&company).aes_receive_off,
            Err(e) if super::records::no_docs(&e) => true,
            Err(_) => continue,
        };
        let mut ids: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut names = Vec::new();
        for r in &rows {
            ids.entry(r.kind.clone()).or_default().push(r.id.clone());
            if names.len() < 5 && !quiet {
                let from = read_company(a, &r.tenant_id).await.unwrap_or_default();
                names.push(format!("{} from {}", r.code, from.name));
            }
        }
        let mut text = format!("{} invoices, payments and purchase orders businesses recorded with you are not in your books yet: {}", rows.len(), names.join(", "));
        if rows.len() > names.len() {
            text += " and more";
        }
        if !quiet {
            notice(a, &to, Notice { kind: NOTICE_AES.into(), text: format!("{text}. Add them, then mark them as added on the AES page"), link: "/aes".into(), ..Default::default() }, true).await;
        }
        for (kind, list) in ids {
            if let Err(e) = col(a, &kind).update_many(doc! {"_id": {"$in": list}}, doc! {"$set": {"aes_rem": now().bson()}}).await {
                tracing::warn!("AES reminders: {e}");
            }
        }
    }
}

// ----- accounts whose deletion is due -----

/// delete_due_accounts deletes the accounts whose lock-in is over: an owner's companies and firms, or a team member's
/// own account.
async fn delete_due_accounts(a: &A) {
    let due = doc! {"del_at": {"$lte": now().bson()}};
    let users: Vec<crate::mdl::User> = match a.db.collection("users").find_as(due.clone(), FindOpts::new()).await {
        Ok(u) => u,
        Err(e) => {
            tracing::warn!("account deletion: {e}");
            return;
        }
    };
    for u in users {
        let mut res: anyhow::Result<()> = Ok(());
        if u.role == "owner" {
            // The firms first (one already gone is skipped): the owner's own record goes with the registered company, last.
            for id in &u.firms {
                if let Err(e) = delete_company(a, id).await {
                    if !e.to_string().contains("no longer due") {
                        res = Err(e);
                        break;
                    }
                }
            }
            if res.is_ok() {
                res = delete_company(a, &u.tenant_id).await;
            }
        } else {
            let _ = super::auth::end_sessions(a, &u.id, "").await;
            let _ = super::pins::drop_pins(a, &u.id, "").await;
            let mut filter = doc! {"_id": &u.id};
            filter.extend(due.clone());
            res = match a.db.collection("users").delete_one(filter).await {
                Ok(n) => {
                    if n == 1 {
                        gone_logins(a, std::slice::from_ref(&u)).await;
                    }
                    a.forget_user(&[u.id.as_str()]).await;
                    let entry = Audit {
                        id: new_id(),
                        tenant_id: u.tenant_id.clone(),
                        actor: "Automatic".into(),
                        action: "deleted account".into(),
                        entity: "users".into(),
                        record_id: u.id.clone(),
                        detail: format!("{}'s account was deleted, as they asked 15 days before", u.name),
                        at: now(),
                        ..Default::default()
                    };
                    let r = audit::save(a, entry).await.map_err(anyhow::Error::from);
                    super::live::changed(a, &u.tenant_id, "team", "");
                    r
                }
                Err(e) => Err(e.into()),
            };
        }
        if let Err(e) = res {
            tracing::warn!("account deletion of {} failed: {e}", u.id);
        }
    }
    // A firm its owner deleted is off the account at once and gone here should its deletion have stopped.
    let mut filter = doc! {"own": {"$exists": true}};
    filter.extend(due);
    let firms = match a.db.collection("companies").distinct("_id", filter).await {
        Ok(f) => f,
        Err(e) => {
            tracing::warn!("firm deletion: {e}");
            return;
        }
    };
    for id in firms.iter().filter_map(|f| f.as_str()) {
        if !matches!(a.db.collection("users").count(doc! {"firms": id}).await, Ok(0)) {
            continue; // still on its owner's account: it goes with the account
        }
        if let Err(e) = delete_company(a, id).await {
            if !e.to_string().contains("no longer due") {
                tracing::warn!("firm deletion of {id} failed: {e}");
            }
        }
    }
}

/// gone_logins forgets what is kept under the emails and usernames of deleted accounts, which anybody may take next: the
/// customers other businesses keep under such a username, and the sign-ins with their addresses.
async fn gone_logins(a: &A, users: &[User]) {
    let names: Vec<String> = users.iter().map(|u| u.username.clone()).collect();
    if let Err(e) = super::aes::released(a, &names).await {
        tracing::warn!("account deletion: releasing usernames failed: {e}");
    }
    let logins: Vec<String> = users.iter().flat_map(|u| [&u.email, &u.username]).filter(|l| !l.is_empty()).map(|l| super::risk::login_hash(l)).collect();
    if let Err(e) = a.db.collection("signins").delete_many(doc! {"lk": {"$in": logins}}).await {
        tracing::warn!("account deletion: removing sign-ins failed: {e}");
    }
}

/// delete_company removes a business for good: every document holding its ID in every collection, its uploads and its
/// backups. Its email, username and GSTIN are free again.
pub async fn delete_company(a: &A, tid: &str) -> anyhow::Result<()> {
    uuid::Uuid::parse_str(tid)?; // never a path outside the company's own folders
    if a.db.collection("companies").find_one(doc! {"_id": tid, "del_at": {"$lte": now().bson()}}, FindOpts::new()).await?.is_none() {
        anyhow::bail!("company {tid} is no longer due for deletion"); // kept meanwhile
    }
    let team: Vec<User> = a.db.collection("users").find_as(doc! {"tid": tid}, FindOpts::new().projection(doc! {"email": 1, "uname": 1})).await?;
    for u in &team {
        let _ = super::auth::end_sessions(a, &u.id, "").await;
    }
    // Before its people go: should this stop halfway, the next round finds them again.
    gone_logins(a, &team).await;
    let firm: Company = a.db.collection("companies").find_one_as(doc! {"_id": tid}, FindOpts::new().projection(doc! {"uname": 1})).await?.unwrap_or_default();
    super::aes::released(a, &[firm.username]).await?;
    // Every database holds some of the company: its books, its uploads and its statistics' layers.
    for (main, db) in [(true, &a.db), (false, &a.files), (false, &a.pop), (false, &a.rel), (false, &a.pred)] {
        for name in db.list_collection_names().await? {
            if main && name == "companies" {
                continue;
            }
            db.collection(&name).delete_many(doc! {"tid": tid}).await?;
        }
    }
    a.db.collection("companies").delete_one(doc! {"_id": tid}).await?;
    for dir in [std::path::Path::new(&a.cfg.upload_dir).join(tid), std::path::Path::new(&a.cfg.backup_dir).join(tid)] {
        if let Err(e) = tokio::fs::remove_dir_all(&dir).await {
            if e.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!("account deletion: removing {} failed: {e}", dir.display());
            }
        }
    }
    tracing::info!("account deletion: company {tid} deleted");
    super::forget_company(a, tid);
    // Its searchable copy goes too; with RediSearch down meanwhile, the next resync removes it.
    let (a2, tid2) = (a.clone(), tid.to_string());
    tokio::spawn(async move {
        if let Err(e) = super::search::drop_company(&a2, &tid2).await {
            tracing::warn!("search: removing company {tid2} failed; the next resync does: {e}");
        }
    });
    Ok(())
}

// ----- start-up backfills -----

const PHONE_KEYS_META: &str = "phone-keys-v1";

/// fill_phone_keys gives the customers and products saved before phone keys theirs, once.
pub async fn fill_phone_keys(a: &A) {
    match a.db.collection("meta").count(doc! {"_id": PHONE_KEYS_META}).await {
        Ok(n) if n > 0 => {
            a.phone_keys_ready.store(true, std::sync::atomic::Ordering::Relaxed);
            return;
        }
        Err(_) => return,
        Ok(_) => {}
    }
    let mut total = 0i64;
    for kind in ["customers", "products"] {
        let rows = match col(a, kind).find(doc! {"phones.0": {"$exists": true}, "phk": {"$exists": false}}, FindOpts::new().projection(doc! {"phones": 1})).await {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!("phone keys: reading {kind} failed: {e}");
                return;
            }
        };
        for chunk in rows.chunks(100) {
            let writes = chunk.iter().map(|d| {
                let id = d.get_str("_id").unwrap_or_default().to_string();
                let phones: Vec<String> = d.get_array("phones").map(|p| p.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
                // Stored empty when there are none, so the next pass does not read it again.
                let keys = phone_keys(&phones);
                async move { col(a, kind).update_one(doc! {"_id": id}, doc! {"$set": {"phk": keys}}).await }
            });
            for r in futures::future::join_all(writes).await {
                if let Err(e) = r {
                    tracing::warn!("phone keys: writing {kind} failed: {e}");
                    return;
                }
                total += 1;
            }
        }
    }
    if let Err(e) = a.db.collection("meta").upsert_one(doc! {"_id": PHONE_KEYS_META}, doc! {"$set": {"at": now().bson(), "n": total}}).await {
        tracing::warn!("phone keys: {e}");
        return;
    }
    a.phone_keys_ready.store(true, std::sync::atomic::Ordering::Relaxed);
    if total > 0 {
        tracing::info!("phone keys: {total} records given theirs");
    }
}

/// sync_company_usernames gives the companies without a username their owner's.
pub async fn sync_company_usernames(a: &A) {
    let blank = doc! {"$or": [{"uname": ""}, {"uname": {"$exists": false}}]};
    let Ok(bare) = a.db.collection("companies").find(blank.clone(), FindOpts::new().projection(doc! {"_id": 1})).await else { return };
    if bare.is_empty() {
        return;
    }
    let ids: Vec<String> = bare.iter().filter_map(|d| d.get_str("_id").ok().map(str::to_string)).collect();
    let Ok(owners) = a.db.collection("users").find(doc! {"tid": {"$in": ids}, "role": "owner", "uname": {"$gt": ""}, "active": true}, FindOpts::new().projection(doc! {"tid": 1, "uname": 1})).await else { return };
    for u in owners {
        let (tid, uname) = (u.get_str("tid").unwrap_or_default(), u.get_str("uname").unwrap_or_default());
        let mut filter = doc! {"_id": tid};
        filter.extend(blank.clone());
        let _ = a.db.collection("companies").update_one(filter, doc! {"$set": {"uname": uname}}).await;
    }
}

/// ensure_self_employees backfills the built-in Self employee for every company and removes duplicates.
pub async fn ensure_self_employees(a: &A) {
    let rows = col(a, "employees")
        .find(doc! {"e_type": "self", "is_delete": {"$ne": true}, "is_settle": {"$ne": true}}, FindOpts::new().projection(doc! {"_id": 1, "tid": 1, "c_at": 1}))
        .await
        .unwrap_or_default();
    let mut by_tid: HashMap<String, Vec<(i64, String)>> = HashMap::new();
    for r in rows {
        let at = r.get_datetime("c_at").map(|t| t.timestamp_millis()).unwrap_or(0);
        by_tid.entry(r.get_str("tid").unwrap_or_default().to_string()).or_default().push((at, r.get_str("_id").unwrap_or_default().to_string()));
    }
    let at = now();
    for (tid, mut list) in by_tid.clone() {
        if !list.is_empty() {
            a.self_emp_seen.lock().insert(tid.clone());
        }
        if list.len() <= 1 {
            continue;
        }
        list.sort();
        let keep = list[0].1.clone();
        for (_, dup) in &list[1..] {
            for k in ["works", "wages"] {
                let _ = col(a, k).update_many(doc! {"tid": &tid, "cus_id": dup}, set_fields(doc! {"cus_id": &keep, "u_at": at.bson()})).await;
            }
            let _ = col(a, "employees").update_one(doc! {"_id": dup, "tid": &tid}, set_fields(doc! {"is_delete": true, "u_at": at.bson()})).await;
        }
        super::live::changed(a, &tid, "records", "");
    }
    let Ok(cos) = a.db.collection("companies").find(doc! {}, FindOpts::new().projection(doc! {"_id": 1})).await else { return };
    for co in cos {
        let id = co.get_str("_id").unwrap_or_default();
        if by_tid.get(id).is_none_or(Vec::is_empty) {
            let _ = super::store::ensure_self_employee(a, id).await;
        }
    }
}
