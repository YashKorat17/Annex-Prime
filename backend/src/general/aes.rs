//! AES, the Annex Ecosystem: an invoice billed to a customer who is also on AnnexOne reaches that company. The
//! customer names it by username or GSTIN. The invoice stays one document in the seller's records, stamped with the
//! company it reached, so a later payment, edit or delete shows there at once; the AES page shows that company only
//! what a printed bill shows.
//!
//! A company's GSTIN is typed at registration, and until AnnexOne has checked it (gstin_verified, root.rs) giving one
//! proves nothing: anyone could register with another business's GSTIN to collect what is billed to it. Several companies
//! may give the same one meanwhile, so it keeps nobody out; once one of them has it verified, that company alone is found
//! by it. Verified or not, a seller's customer reaches a company by GSTIN only once the seller has confirmed that company
//! (aes_ok, on the AES page or with Find). The same holds for a mobile number, which nobody proves at registration either.
//! A username is the seller's own choice of company, so it needs no check; for the same reason the server never writes one
//! into a seller's customer.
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
use crate::kv::Op;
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

/// MOST_HOLDERS is how many companies that give the same GSTIN, none of them verified, a seller chooses among.
const MOST_HOLDERS: usize = 20;

/// gstin_holders are the companies each of these GSTINs may mean: the one it is verified for, alone, or else every company
/// that gives it as its own, the oldest first. They hold only what finding a business shows of it. Companies are read
/// across the server by design: a GSTIN is how a business finds another one.
pub async fn gstin_holders(a: &A, gstins: &[&str]) -> Result<Vec<Company>, DbError> {
    if gstins.is_empty() {
        return Ok(Vec::new());
    }
    let shown = doc! {"name": 1, "uname": 1, "email": 1, "phone": 1, "addr": 1, "city": 1, "state": 1, "gstin": 1, "gstin_ok": 1, "c_at": 1, "set.aes_r_off": 1};
    let mut opts = FindOpts::new().sort(doc! {"gstin": 1, "gstin_ok": -1, "c_at": 1}).projection(shown);
    if gstins.len() == 1 {
        opts = opts.limit(MOST_HOLDERS as i64);
    }
    let mut out: Vec<Company> = Vec::new();
    for co in a.db.collection("companies").find_as::<Company>(doc! {"gstin": {"$in": gstins}}, opts).await? {
        // Sorted by GSTIN, so those of the same one are the last ones, and the verified one comes before the others.
        let same = out.iter().rev().take_while(|h| h.gstin == co.gstin).count();
        if same < MOST_HOLDERS && !(same > 0 && out[out.len() - same].gstin_verified) {
            out.push(co);
        }
    }
    Ok(out)
}

/// aes_companies finds the company behind a username, GSTIN or mobile number; named says the username found it: a GSTIN
/// or a mobile number is only what that company typed about itself. A GSTIN that nobody has verified may lead to several.
pub async fn aes_companies(a: &A, username: &str, gstin: &str) -> Result<(Vec<Company>, bool), DbError> {
    let companies = a.db.collection("companies");
    if !username.is_empty() {
        if let Some(c) = companies.find_one_as::<Company>(doc! {"uname": username}, FindOpts::new()).await? {
            return Ok((vec![c], true));
        }
        if let Some(u) = a.db.collection("users").find_one_as::<User>(doc! {"uname": username, "active": true}, FindOpts::new().projection(doc! {"tid": 1})).await? {
            return match read_company(a, &u.tenant_id).await {
                Ok(c) => Ok((vec![c], true)),
                Err(e) if e.is_no_docs() => Ok((Vec::new(), false)),
                Err(e) => Err(e),
            };
        }
    }
    if !gstin.is_empty() {
        let holders = gstin_holders(a, &[gstin]).await?;
        if !holders.is_empty() {
            return Ok((holders, false));
        }
    }
    // A mobile number finds the business that gave it as its phone. All ten digits must match: fewer would find
    // whichever business's number ends in them.
    if digits_of(username).len() >= 10 {
        let found = companies.find_one_as::<Company>(doc! {"phone": {"$regex": phone_pattern(&last10(username))}}, FindOpts::new()).await?;
        return Ok((found.into_iter().collect(), false));
    }
    Ok((Vec::new(), false))
}

/// turned_down says whether the seller answered that this customer is not that company. aes_no holds the companies turned
/// down, a space between them: several may give the customer's GSTIN.
pub fn turned_down(party: &Record, company: &str) -> bool {
    party.aes_no.split(' ').any(|id| id == company)
}

/// answer_match writes the seller's answer about one company into its customer: yes makes it the customer's one company,
/// no adds it to those turned down. The newest answers stay when there are too many.
pub fn answer_match(party: &mut Record, company: &str, yes: bool) {
    const MOST_ANSWERS: usize = 40;
    let mut no: Vec<String> = party.aes_no.split(' ').filter(|id| !id.is_empty() && *id != company).map(String::from).collect();
    if yes {
        party.aes_ok = company.to_string();
    } else {
        no.push(company.to_string());
        if party.aes_ok == company {
            party.aes_ok.clear();
        }
    }
    party.aes_no = no[no.len().saturating_sub(MOST_ANSWERS)..].join(" ");
}

/// aes_target is the company an invoice to this party would reach; a blank company means none, because the party is
/// not on AnnexOne, is the seller itself, or one of the two has turned this off. sure says it may go now; otherwise a
/// GSTIN or a mobile number found it and the seller has not confirmed that company. Of several that give the GSTIN it is
/// the one confirmed, or else the first the seller has not turned down.
pub async fn aes_target(a: &A, tid: &str, party: &Record) -> Result<(Company, bool), DbError> {
    if party.username.is_empty() && party.gstin.is_empty() {
        return Ok((Company::default(), false));
    }
    let from = read_company(a, tid).await?;
    if settings_of(&from).aes_send_off {
        return Ok((Company::default(), false));
    }
    let (mut found, named) = aes_companies(a, &party.username, &party.gstin).await?;
    if found.iter().any(|to| to.id == tid) {
        return Ok((Company::default(), false));
    }
    found.retain(|to| !settings_of(to).aes_receive_off);
    let at = found.iter().position(|to| to.id == party.aes_ok).or_else(|| found.iter().position(|to| !turned_down(party, &to.id))).unwrap_or(0);
    if at >= found.len() {
        return Ok((Company::default(), false));
    }
    let to = found.swap_remove(at);
    let sure = named || party.aes_ok == to.id;
    Ok((to, sure))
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
pub fn emit_delivered(a: &A, from: &str, to: &str, n: i64) {
    if n > 0 && !to.is_empty() {
        emit(a, Event { kind: "aes.delivered".into(), tid: from.into(), to: to.into(), count: n, ..Default::default() });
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

/// Heard is what a business hears of one more thing another did to it on AES this hour.
struct Heard {
    bell: bool,
    /// The last one the bell shows this hour, which says that there are more.
    last: bool,
    mail: bool,
}

/// heard counts one more thing from does to to. The bell shows the first ones an hour from one sender, and email says so for
/// fewer, so nobody's bell or inbox can be filled by saving, changing and taking back bills to them.
async fn heard(a: &A, from: &str, to: &str, mails: bool) -> Heard {
    const BELLS_AN_HOUR: i64 = 60;
    const MAILS_AN_HOUR: i64 = 10;
    let hour = std::time::Duration::from_secs(3600);
    let mut ops = vec![Op::IncrWindow(format!("annexprime:limit:aes-bell:{from}:{to}"), 1, hour)];
    if mails {
        ops.push(Op::IncrWindow(format!("annexprime:limit:aes-mail:{from}:{to}"), 1, hour));
    }
    match a.kv.run(ops).await {
        Ok(v) => {
            let n = v.first().map_or(0, |v| v.int());
            Heard { bell: n <= BELLS_AN_HOUR, last: n == BELLS_AN_HOUR, mail: v.get(1).is_some_and(|v| v.int() <= MAILS_AN_HOUR) }
        }
        Err(_) => Heard { bell: true, last: false, mail: false },
    }
}

/// tell gives a business a notice of what another did, within what it hears from that one in an hour.
async fn tell(a: &A, from: &str, to: &str, mut n: Notice, mails: bool) {
    let h = heard(a, from, to, mails).await;
    if !h.bell {
        return;
    }
    if h.last {
        n.text.push_str(". There is more from them this hour: see it under AES");
    }
    notice(a, to, n, h.mail).await;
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
        tell(a, &e.tid, &e.was, Notice { kind: NOTICE_AES.into(), text, link: "/aes".into(), from: from.name.clone(), reference: e.code.clone(), ..Default::default() }, false).await;
    }
    if e.to.is_empty() || e.deleted {
        return Ok(());
    }
    if e.was == e.to {
        let text = format!("{} changed {what} {}; check it in your books", from.name, e.code);
        tell(a, &e.tid, &e.to, Notice { kind: NOTICE_AES.into(), text, link: format!("/aes/{}", e.id), from: from.name.clone(), reference: e.code.clone(), ..Default::default() }, false).await;
    } else {
        let text = format!("{} sent you {what} {}", from.name, e.code);
        tell(a, &e.tid, &e.to, Notice { kind: NOTICE_AES.into(), text, link: format!("/aes/{}", e.id), from: from.name.clone(), reference: e.code.clone(), ..Default::default() }, true).await;
    }
    Ok(())
}

/// deliver stamps a seller's saved invoices to these customers, and says how many newly reached the company. One that
/// another company has accepted stays with that company: its acceptance is theirs.
pub async fn deliver(a: &A, tid: &str, customers: &[String], to: &Company) -> Result<i64, DbError> {
    let at = now();
    let mut sent = 0;
    for kind in AES_KINDS {
        let f = aes_only(kind, doc! {"tid": tid, "cus_id": {"$in": customers}, "status": {"$ne": "draft"}, "is_delete": {"$ne": true}, "aes_to": {"$ne": &to.id}, "aes_accept": {"$exists": false}});
        let res = col(a, kind).update_many(f, doc! {"$set": {"aes_to": &to.id, "aes_at": at, "u_at": at}, "$unset": {"aes_add": "", "aes_rem": "", "aes_cv": ""}}).await?;
        sent += res.modified;
    }
    Ok(sent)
}

/// share_customer delivers a customer's saved invoices after what says who they are changed, or takes them back, and
/// says where they went, how many went and how many came back. An accepted one is not taken back (see deliver).
pub async fn share_customer(a: &A, tid: &str, party: &Record) -> Result<(Company, i64, i64), DbError> {
    let (found, sure) = aes_target(a, tid, party).await?;
    if sure {
        let sent = deliver(a, tid, std::slice::from_ref(&party.id), &found).await?;
        return Ok((found, sent, 0));
    }
    let mut taken = 0;
    for kind in AES_KINDS {
        let res = col(a, kind)
            .update_many(doc! {"tid": tid, "cus_id": &party.id, "aes_to": {"$gt": ""}, "aes_accept": {"$exists": false}}, doc! {"$set": {"u_at": now()}, "$unset": {"aes_to": "", "aes_at": "", "aes_add": "", "aes_rem": "", "aes_cv": ""}})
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
        Ok((to, sure)) if !to.id.is_empty() && !sure && !turned_down(party, &to.id) => ask_notice(a, party, &to, false).await,
        Ok(_) => {}
        Err(e) => tracing::warn!("AES: checking customer {} failed: {e}", party.id),
    }
}

/// ask_notice asks a seller to confirm the company holding a customer's GSTIN, and says whether that GSTIN is verified.
pub async fn ask_notice(a: &A, party: &Record, to: &Company, email: bool) {
    let text = if to.gstin_verified && to.gstin == party.gstin {
        format!("{} on AnnexOne has the GSTIN of your customer {}, verified by AnnexOne. Say that it is them and their invoices go there", to.name, party.name)
    } else {
        format!("{} on AnnexOne holds the GSTIN of your customer {}. Check it is them before invoices go there", to.name, party.name)
    };
    notice(a, &party.tenant_id, Notice { kind: NOTICE_MATCH.into(), text, link: "/aes?tab=matches".into(), from: to.name.clone(), ..Default::default() }, email).await;
}

/// claim_invoices gives a company what Annex users have already billed to it: invoices of customers that hold a
/// username in it or, once the seller has confirmed it, its GSTIN. Customers still to be confirmed come back in
/// waiting. It runs when a company joins, and when its GSTIN is verified.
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
    if any.is_empty() {
        return Ok((0, Vec::new()));
    }
    let parties = find_records(a, "customers", doc! {"tid": {"$ne": &company.id}, "is_delete": {"$ne": true}, "$or": any}, FindOpts::new()).await?;
    let mut by_seller: HashMap<String, Vec<String>> = HashMap::new();
    let mut waiting = Vec::new();
    for p in parties {
        // The same search as a save, so a customer with this GSTIN but another company's username stays theirs.
        let (to, sure) = aes_target(a, &p.tenant_id, &p).await?;
        // Another company may give the same GSTIN, and neither has it verified: the seller hears of this one too.
        let beside = !sure && !to.id.is_empty() && !to.gstin_verified && to.gstin == p.gstin && p.gstin == company.gstin && !p.gstin.is_empty();
        if to.id != company.id && !beside {
            continue;
        }
        if sure {
            by_seller.entry(p.tenant_id.clone()).or_default().push(p.id.clone());
        } else if !turned_down(&p, &company.id) {
            waiting.push(p);
        }
    }
    let mut claimed = 0;
    for (seller, ids) in by_seller {
        claimed += deliver(a, &seller, &ids, company).await?;
    }
    Ok((claimed, waiting))
}

/// released takes usernames that are free again off the customers other businesses keep: what they bill would else go to
/// whoever registers such a username next. Other companies' records are changed by design, this field alone.
pub async fn released(a: &A, names: &[String]) -> Result<(), DbError> {
    let names: Vec<&String> = names.iter().filter(|n| !n.is_empty()).collect();
    if names.is_empty() {
        return Ok(());
    }
    col(a, "customers").update_many(doc! {"uname": {"$in": names}}, doc! {"$unset": {"uname": ""}, "$set": {"u_at": now()}}).await?;
    Ok(())
}

/// claimed runs claim_invoices, tells the company in one notice, and asks each seller who has to confirm it. A
/// company holding a customer's GSTIN is news to the seller, so that goes by email too. What started it is already
/// saved, so a failure is only logged.
pub async fn claimed(a: &A, company: &Company) {
    match claim_invoices(a, company).await {
        Ok((n, waiting)) => {
            sent_notice(a, &company.id, &company.id, n).await;
            for p in &waiting {
                // A company that keeps changing its GSTIN asks the same sellers each time: they hear of it a few times.
                let h = heard(a, &company.id, &p.tenant_id, true).await;
                if h.bell {
                    ask_notice(a, p, company, h.mail).await;
                }
            }
        }
        Err(e) => tracing::warn!("AES: finding invoices for {} failed: {e}", company.id),
    }
}

/// MOST_JOINED is how many businesses hear that a customer of theirs may have joined, so one registration cannot send
/// notices without end.
const MOST_JOINED: i64 = 200;

/// joined_notices tells the businesses that keep a customer with this joining business's phone that it is on AnnexOne
/// now. Until v1.91 its username was written into those customers, so their bills went to it at once; but the phone is
/// only what it typed at registration, and may be somebody else's. The seller now looks at who it is and connects them
/// with Find on the customer's own form.
pub async fn joined_notices(a: &A, company: &Company) {
    if digits_of(&company.phone).len() < 10 || settings_of(company).aes_receive_off {
        return;
    }
    let mut filter = phone_match(a, &last10(&company.phone)).await;
    filter.insert("is_delete", doc! {"$ne": true});
    filter.insert("tid", doc! {"$ne": &company.id});
    filter.insert("$or", vec![doc! {"uname": ""}, doc! {"uname": {"$exists": false}}]);
    let parties = match find_records(a, "customers", filter, FindOpts::new().limit(MOST_JOINED)).await {
        Ok(p) => p,
        Err(e) => return tracing::warn!("AES: finding the customers of {} by phone failed: {e}", company.id),
    };
    for p in &parties {
        let text = format!("{} joined AnnexOne with the phone number of your customer {}. If it is them, edit the customer and press Find to connect them", company.name, p.name);
        notice(a, &p.tenant_id, Notice { kind: NOTICE_MATCH.into(), text, link: format!("/customers/{}", p.id), from: company.name.clone(), ..Default::default() }, false).await;
    }
}

/// sent_notice tells a company that invoices reached it together: from one business (from), or, when it is what it changed
/// itself that brought them (from is the company), from all who had billed it.
pub async fn sent_notice(a: &A, from: &str, tid: &str, n: i64) {
    if n > 0 {
        let seller = if from == tid || from.is_empty() { String::new() } else { read_company(a, from).await.map(|c| c.name).unwrap_or_default() };
        let text = format!("{} sent you {n} invoice{}", if seller.is_empty() { "Annex users have" } else { &seller }, if n == 1 { "" } else { "s" });
        tell(a, from, tid, Notice { kind: NOTICE_AES.into(), text, link: "/aes".into(), from: seller, ..Default::default() }, true).await;
    }
}

/// taken_notice tells a company that a seller took its invoices back (the aes.withdrawn event).
pub async fn taken_notice(a: &A, from: &str, to: &str, n: i64) -> anyhow::Result<()> {
    let seller = read_company(a, from).await?;
    let text = format!("{} withdrew {n} invoice{}", seller.name, if n == 1 { "" } else { "s" });
    tell(a, from, to, Notice { kind: NOTICE_AES.into(), text, link: "/aes".into(), from: seller.name, ..Default::default() }, false).await;
    Ok(())
}
