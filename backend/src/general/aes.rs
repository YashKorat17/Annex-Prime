//! AES, the Annex Ecosystem: an invoice billed to a customer who is also on AnnexOne reaches that company. The
//! customer names it by username or GSTIN. The invoice stays one document in the seller's records, stamped with the
//! company it reached, so a later payment, edit or delete shows there at once; the AES page shows that company only
//! what a printed bill shows.
//!
//! A company's GSTIN is typed at registration and not verified, so holding one proves nothing: anyone could register
//! with another business's GSTIN to collect what is billed to it. A seller's customer therefore reaches a company by
//! GSTIN only once the seller has confirmed that company (aes_ok, on the AES page or with Find). A username is the
//! seller's own choice of company, so it needs no check.
//!
//! This file holds the parts records and sign-up use; the AES page's own routes are in aes_page.rs.

use std::collections::HashMap;
use std::sync::atomic::Ordering;

use bson::{doc, Document};

use super::events::{emit, notice, Event};
use crate::commodities::metals::settings_of;
use super::store::{col, find_records, get_record, read_company};
use super::util::{digits_of, now};
use super::web::{biz, E};
use super::A;
use crate::db::{DbError, FindAndModify, FindOpts};
use crate::m::Time;
use crate::mdl::{Company, Notice, Record, User, NOTICE_AES, NOTICE_MATCH};

/// AES_KINDS are what reaches the company a customer is: invoices, payments made with it, and purchase orders to it
/// as a supplier (only orders of type purchase are ever stamped; see share_order and aes_only).
pub const AES_KINDS: [&str; 3] = ["invoices", "payments", "orders"];

/// aes_only narrows a filter to what of a kind may reach another company: of orders, purchase orders alone, and never
/// an invoice converted from one received on AES.
pub fn aes_only(kind: &str, mut f: Document) -> Document {
    if kind == "orders" {
        f.insert("type", "purchase");
    }
    f.insert("aes_from", doc! {"$exists": false});
    f
}

/// PHONE_KEYS_META marks in meta that every record saved before phone keys has its own.
pub const PHONE_KEYS_META: &str = "phone-keys-v1";

/// phone_match is the filter for records holding a phone whose last digits are these: by the phk index once every
/// record has its keys, by the old expression until then.
pub async fn phone_match(a: &A, last10: &str) -> Document {
    if a.phone_keys_ready.load(Ordering::Relaxed) {
        return doc! {"phk": last10};
    }
    if let Ok(n) = a.db.collection("meta").count_limit(doc! {"_id": PHONE_KEYS_META}, 1).await {
        if n > 0 {
            a.phone_keys_ready.store(true, Ordering::Relaxed);
            return doc! {"phk": last10};
        }
    }
    doc! {"phones": {"$regex": phone_pattern(last10)}}
}

/// phone_pattern matches a phone ending in these digits, whatever spaces or dashes sit between them.
fn phone_pattern(last10: &str) -> String {
    let parts: Vec<String> = last10.chars().map(|c| c.to_string()).collect();
    format!("{}$", parts.join("[^0-9]*"))
}

/// last10 is a number's last ten digits.
fn last10(phone: &str) -> String {
    let d = digits_of(phone);
    if d.len() > 10 {
        d[d.len() - 10..].to_string()
    } else {
        d
    }
}

/// aes_company finds the company behind a username, GSTIN or mobile number; named says the username (or the mobile's
/// owner) found it. NoDocuments when none does.
pub async fn aes_company(a: &A, username: &str, gstin: &str) -> Result<(Company, bool), DbError> {
    let companies = a.db.collection("companies");
    let mut last = DbError::NoDocuments;
    if !username.is_empty() {
        if let Some(c) = companies.find_one_as::<Company>(doc! {"uname": username}, FindOpts::new()).await? {
            return Ok((c, true));
        }
        if let Some(u) = a.db.collection("users").find_one_as::<User>(doc! {"uname": username, "active": true}, FindOpts::new().projection(doc! {"tid": 1})).await? {
            return Ok((read_company(a, &u.tenant_id).await?, true));
        }
    }
    if !gstin.is_empty() {
        match companies.find_one_as::<Company>(doc! {"gstin": gstin}, FindOpts::new()).await {
            Ok(Some(c)) => return Ok((c, false)),
            Ok(None) => {}
            Err(e) => last = e,
        }
    }
    // A mobile number finds the business whose phone it is.
    let digits = digits_of(username);
    if digits.len() >= 7 {
        match companies.find_one_as::<Company>(doc! {"phone": {"$regex": phone_pattern(&last10(username))}}, FindOpts::new()).await {
            Ok(Some(c)) => return Ok((c, true)),
            Ok(None) => last = DbError::NoDocuments,
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// aes_target is the company an invoice to this party would reach; a blank company means none, because the party is
/// not on AnnexOne, is the seller itself, or one of the two has turned this off. sure says it may go now; otherwise a
/// GSTIN found it and the seller has not confirmed that company.
pub async fn aes_target(a: &A, tid: &str, party: &Record) -> Result<(Company, bool), DbError> {
    if party.username.is_empty() && party.gstin.is_empty() {
        return Ok((Company::default(), false));
    }
    let from = read_company(a, tid).await?;
    if settings_of(&from).aes_send_off {
        return Ok((Company::default(), false));
    }
    match aes_company(a, &party.username, &party.gstin).await {
        Err(e) if e.is_no_docs() => Ok((Company::default(), false)),
        Err(e) => Err(e),
        Ok((to, _)) if to.id == tid || settings_of(&to).aes_receive_off => Ok((Company::default(), false)),
        Ok((to, named)) => {
            let sure = named || party.aes_ok == to.id;
            Ok((to, sure))
        }
    }
}

/// aes_source checks the invoice a new one says it was converted from: one another company sent this one on AES,
/// still there. Anything else is cleared, so the mark cannot keep an ordinary invoice off AES.
pub async fn aes_source(a: &A, tid: &str, r: &mut Record) -> Result<(), DbError> {
    if r.kind != "invoices" || r.aes_from.is_empty() {
        r.aes_from.clear();
        return Ok(());
    }
    if col(a, "invoices").count_limit(doc! {"_id": &r.aes_from, "aes_to": tid, "is_delete": {"$ne": true}}, 1).await? == 0 {
        r.aes_from.clear();
    }
    Ok(())
}

/// aes_converted marks the invoice a bill was converted from (aes_source) as in this company's books under the bill's
/// code, so the seller's Sent tab shows it; on false (the bill deleted) it takes the mark off, if it still names this
/// bill. It says whose invoice it was, for their pages to hear of it.
pub async fn aes_converted(a: &A, tid: &str, r: &Record, on: bool) -> Result<String, DbError> {
    if r.kind != "invoices" || r.aes_from.is_empty() {
        return Ok(String::new());
    }
    let mut filter = doc! {"_id": &r.aes_from, "aes_to": tid, "is_delete": {"$ne": true}};
    let change = if on {
        doc! {"$set": {"aes_cv": &r.code, "aes_add": now()}, "$unset": {"aes_rem": ""}}
    } else {
        filter.insert("aes_cv", &r.code);
        doc! {"$unset": {"aes_cv": "", "aes_add": ""}}
    };
    let from = col(a, "invoices").find_one_and_update(filter, change, FindAndModify { projection: Some(doc! {"tid": 1}), ..Default::default() }).await?;
    Ok(from.map(|d| d.get_str("tid").unwrap_or("").to_string()).unwrap_or_default())
}

/// order_type is an order's type: purchase (to a supplier), or blank for a customer's order.
pub fn order_type(t: &str) -> &'static str {
    if t == "purchase" {
        "purchase"
    } else {
        ""
    }
}

/// share_order sends a purchase order to its supplier when the supplier is on AnnexOne (as share_invoice does an
/// invoice); a customer's order goes nowhere, so its stamp is cleared.
pub async fn share_order(a: &A, tid: &str, r: &mut Record) -> Result<(), E> {
    if r.kind_type != "purchase" {
        r.aes_to.clear();
        r.aes_name.clear();
        r.aes_at = Time::default();
        r.aes_added = None;
        r.aes_remind = None;
        return Ok(());
    }
    share_invoice(a, tid, r).await
}

/// share_invoice stamps an invoice or payment being saved with the company it reaches, or clears the stamp. It runs
/// on every save, so a changed customer or a setting turned off takes effect with the save.
pub async fn share_invoice(a: &A, tid: &str, r: &mut Record) -> Result<(), E> {
    // Changed: the company it reached checks its books again.
    r.aes_added = None;
    r.aes_remind = None;
    let mut to = Company::default();
    if r.status != "draft" && r.aes_from.is_empty() {
        let party = get_record(a, tid, "customers", &r.customer_id).await.map_err(|_| biz("Select a customer from this company"))?;
        let (found, sure) = aes_target(a, tid, &party).await?;
        if sure {
            to = found;
        }
    }
    if to.id != r.aes_to {
        r.aes_at = Time::default();
        r.aes_conv.clear();
        if !to.id.is_empty() {
            r.aes_at = now();
        }
    }
    r.aes_to = to.id;
    r.aes_name = to.name;
    Ok(())
}

/// emit_shared sends aes.shared for a saved invoice, payment or purchase order, so the company it reached, and any
/// it left, hear of it (share_notice) once the request has answered.
pub fn emit_shared(a: &A, was: &str, r: &Record) {
    if !AES_KINDS.contains(&r.kind.as_str()) || (was.is_empty() && r.aes_to.is_empty()) {
        return;
    }
    emit(a, Event { kind: "aes.shared".into(), tid: r.tenant_id.clone(), id: r.id.clone(), what: r.kind.clone(), code: r.code.clone(), to: r.aes_to.clone(), was: was.into(), deleted: r.is_delete, ..Default::default() });
}

/// emit_delivered sends aes.delivered: n invoices reached a company at once (deliver).
pub fn emit_delivered(a: &A, to: &str, n: i64) {
    if n > 0 && !to.is_empty() {
        emit(a, Event { kind: "aes.delivered".into(), tid: to.into(), to: to.into(), count: n, ..Default::default() });
    }
}

/// what_of names a kind of record AES carries, as its notices say it.
fn what_of(kind: &str) -> &'static str {
    match kind {
        "invoices" => "invoice",
        "payments" => "payment",
        "orders" => "purchase order",
        _ => "",
    }
}

/// share_notice tells the company a saved invoice reached, and any company it left, what happened to it (the
/// aes.shared event).
pub async fn share_notice(a: &A, e: &Event) -> anyhow::Result<()> {
    if !AES_KINDS.contains(&e.what.as_str()) || (e.was.is_empty() && e.to.is_empty()) {
        return Ok(());
    }
    let what = what_of(&e.what);
    let from = read_company(a, &e.tid).await?;
    if !e.was.is_empty() && (e.was != e.to || e.deleted) {
        let text = format!("{} withdrew {what} {}", from.name, e.code);
        notice(a, &e.was, Notice { kind: NOTICE_AES.into(), text, link: "/aes".into(), from: from.name.clone(), reference: e.code.clone(), ..Default::default() }, false).await;
    }
    if e.to.is_empty() || e.deleted {
        return Ok(());
    }
    if e.was == e.to {
        let text = format!("{} changed {what} {}; check it in your books", from.name, e.code);
        notice(a, &e.to, Notice { kind: NOTICE_AES.into(), text, link: format!("/aes/{}", e.id), from: from.name.clone(), reference: e.code.clone(), ..Default::default() }, false).await;
    } else {
        let text = format!("{} sent you {what} {}", from.name, e.code);
        notice(a, &e.to, Notice { kind: NOTICE_AES.into(), text, link: format!("/aes/{}", e.id), from: from.name.clone(), reference: e.code.clone(), ..Default::default() }, true).await;
    }
    Ok(())
}

/// deliver stamps a seller's saved invoices to these customers, and says how many newly reached the company.
pub async fn deliver(a: &A, tid: &str, customers: &[String], to: &Company) -> Result<i64, DbError> {
    let at = now();
    let mut sent = 0;
    for kind in AES_KINDS {
        let f = aes_only(kind, doc! {"tid": tid, "cus_id": {"$in": customers}, "status": {"$ne": "draft"}, "is_delete": {"$ne": true}, "aes_to": {"$ne": &to.id}});
        let res = col(a, kind).update_many(f, doc! {"$set": {"aes_to": &to.id, "aes_at": at, "u_at": at}, "$unset": {"aes_add": "", "aes_rem": "", "aes_cv": ""}}).await?;
        sent += res.modified;
    }
    Ok(sent)
}

/// share_customer delivers a customer's saved invoices after what says who they are changed, or takes them back, and
/// says where they went, how many went and how many came back.
pub async fn share_customer(a: &A, tid: &str, party: &Record) -> Result<(Company, i64, i64), DbError> {
    let (found, sure) = aes_target(a, tid, party).await?;
    if sure {
        let sent = deliver(a, tid, std::slice::from_ref(&party.id), &found).await?;
        return Ok((found, sent, 0));
    }
    let mut taken = 0;
    for kind in AES_KINDS {
        let res = col(a, kind)
            .update_many(doc! {"tid": tid, "cus_id": &party.id, "aes_to": {"$gt": ""}}, doc! {"$set": {"u_at": now()}, "$unset": {"aes_to": "", "aes_at": "", "aes_add": "", "aes_rem": "", "aes_cv": ""}})
            .await?;
        taken += res.modified;
    }
    Ok((Company::default(), 0, taken))
}

/// ask_customer tells a seller that a customer it just saved has a GSTIN a company on AnnexOne holds, so nothing goes
/// to that company until the seller confirms it.
pub async fn ask_customer(a: &A, party: &Record) {
    if party.kind != "customers" || party.gstin.is_empty() {
        return;
    }
    match aes_target(a, &party.tenant_id, party).await {
        Ok((to, sure)) if !to.id.is_empty() && !sure && party.aes_no != to.id => ask_notice(a, party, &to, false).await,
        Ok(_) => {}
        Err(e) => tracing::warn!("AES: checking customer {} failed: {e}", party.id),
    }
}

/// ask_notice asks a seller to confirm the company holding a customer's GSTIN.
pub async fn ask_notice(a: &A, party: &Record, to: &Company, email: bool) {
    let text = format!("{} on AnnexOne holds the GSTIN of your customer {}. Check it is them before invoices go there", to.name, party.name);
    notice(a, &party.tenant_id, Notice { kind: NOTICE_MATCH.into(), text, link: "/aes?tab=matches".into(), from: to.name.clone(), ..Default::default() }, email).await;
}

/// claim_invoices gives a company what Annex users have already billed to it: invoices of customers that hold a
/// username in it or, once the seller has confirmed it, its GSTIN. Customers still to be confirmed come back in
/// waiting. It runs when a company joins, and when its GSTIN, a username or its choice to receive changes.
pub async fn claim_invoices(a: &A, company: &Company) -> Result<(i64, Vec<Record>), DbError> {
    if settings_of(company).aes_receive_off {
        return Ok((0, Vec::new()));
    }
    let members: Vec<User> = a.db.collection("users").find_as(doc! {"tid": &company.id, "active": true, "uname": {"$gt": ""}}, FindOpts::new()).await?;
    let mut any = Vec::new();
    if !company.gstin.is_empty() {
        any.push(doc! {"gstin": &company.gstin});
    }
    if !company.username.is_empty() {
        any.push(doc! {"uname": &company.username});
    }
    for u in &members {
        any.push(doc! {"uname": &u.username});
    }
    if !company.phone.is_empty() && digits_of(&company.phone).len() >= 7 {
        any.push(phone_match(a, &last10(&company.phone)).await);
    }
    if any.is_empty() {
        return Ok((0, Vec::new()));
    }
    let parties = find_records(a, "customers", doc! {"tid": {"$ne": &company.id}, "is_delete": {"$ne": true}, "$or": any}, FindOpts::new()).await?;
    let mut by_seller: HashMap<String, Vec<String>> = HashMap::new();
    let mut waiting = Vec::new();
    for p in parties {
        // The same search as a save, so a customer with this GSTIN but another company's username stays theirs.
        let (to, sure) = aes_target(a, &p.tenant_id, &p).await?;
        if to.id != company.id {
            continue;
        }
        if sure {
            by_seller.entry(p.tenant_id.clone()).or_default().push(p.id.clone());
        } else if p.aes_no != company.id {
            waiting.push(p);
        }
    }
    let mut claimed = 0;
    for (seller, ids) in by_seller {
        claimed += deliver(a, &seller, &ids, company).await?;
    }
    Ok((claimed, waiting))
}

/// claimed runs claim_invoices, tells the company in one notice, and asks each seller who has to confirm it. A
/// company holding a customer's GSTIN is news to the seller, so that goes by email too. What started it is already
/// saved, so a failure is only logged.
pub async fn claimed(a: &A, company: &Company) {
    match claim_invoices(a, company).await {
        Ok((n, waiting)) => {
            sent_notice(a, &company.id, n).await;
            for p in &waiting {
                ask_notice(a, p, company, true).await;
            }
        }
        Err(e) => tracing::warn!("AES: finding invoices for {} failed: {e}", company.id),
    }
}

/// link_by_phone gives the customers and products other businesses keep with this joining business's phone its
/// username, so they are connected on AnnexOne.
pub async fn link_by_phone(a: &A, company: &Company, username: &str) {
    if company.phone.is_empty() || username.is_empty() || digits_of(&company.phone).len() < 7 {
        return;
    }
    let mut filter = phone_match(a, &last10(&company.phone)).await;
    filter.insert("$or", vec![doc! {"uname": ""}, doc! {"uname": {"$exists": false}}]);
    for kind in ["customers", "products"] {
        match a.db.collection(kind).update_many(filter.clone(), doc! {"$set": {"uname": username, "u_at": now()}}).await {
            Err(e) => tracing::warn!("AES: linking {kind} by phone failed: {e}"),
            Ok(res) if res.modified > 0 => tracing::info!("AES: linked {} {kind} record(s) with phone {} to username {username}", res.modified, company.phone),
            Ok(_) => {}
        }
    }
}

/// sent_notice tells a company that invoices reached it together.
pub async fn sent_notice(a: &A, tid: &str, n: i64) {
    if n > 0 {
        let text = format!("Annex users have sent you {n} invoice{}", if n == 1 { "" } else { "s" });
        notice(a, tid, Notice { kind: NOTICE_AES.into(), text, link: "/aes".into(), ..Default::default() }, true).await;
    }
}

/// taken_notice tells a company that a seller took its invoices back (the aes.withdrawn event).
pub async fn taken_notice(a: &A, from: &str, to: &str, n: i64) -> anyhow::Result<()> {
    let seller = read_company(a, from).await?;
    let text = format!("{} withdrew {n} invoice{}", seller.name, if n == 1 { "" } else { "s" });
    notice(a, to, Notice { kind: NOTICE_AES.into(), text, link: "/aes".into(), from: seller.name, ..Default::default() }, false).await;
    Ok(())
}
