//! The AES pages: what other businesses on AnnexOne sent this company (invoices, payments, purchase orders and the
//! product processes they make for it), the customers found by GSTIN, accepting what arrived, and the company's
//! notifications. These look across companies by design (AES), so each handler checks every match itself.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use bson::{doc, Bson, Document};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::aes::{aes_companies, aes_target, answer_match, emit_delivered, gstin_holders, share_customer, turned_down};
use super::audit;
use super::events::{emit, notice, Event};
use super::guard::require_write;
use super::ledger::{ch, invoice_sign, type_of};
use crate::commodities::metals::{settings_for, settings_of};
use super::process::{rate_basis, step_billed, step_works};
use super::records::valid_images;
use super::store::{col, find_records, get_record, read_company, rev_of, save_record, with_names};
use super::util::{bson_i64, ist, now};
use super::web::{biz, done, fail, list_limit, ok, reply, Ctx, Res, E};
use super::A;
use crate::db::{FindAndModify, FindOpts};
use crate::m::{is_zero_time, Time};
use crate::mdl::{metal_bson, AesAcceptance, Company, Notice, Record, NOTICE_AES};
use crate::models::is_zero_i64;

/// AES_KINDS are the records AES carries from one business to another.
const AES_KINDS: [&str; 3] = ["invoices", "payments", "orders"];

// ----- settling a party's bills -----

/// SettleBill is one posted bill of a party: its date (YYYY-MM-DD; one day keeps the order sent), what it asks, what
/// payments that name it paid, and whether it was marked paid outright.
struct SettleBill {
    id: String,
    date: String,
    amount_paise: i64,
    fine_mg: i64,
    linked_paise: i64,
    paid: bool,
}

/// SettledBill is what a bill shows once settled: paid (linked and settled together) and its state.
struct SettledBill {
    id: String,
    paid_paise: i64,
    status: &'static str,
}

/// settle settles a party's bills, oldest first, against what the party still owes: what the bills ask beyond that
/// balance was paid. A bill never shows less paid than the payments that name it. Only the rules a received bill
/// needs are here: no unlinked payments are matched one by one, as nothing reads them on these pages.
fn settle(bills: &[SettleBill], owed_paise: i64, owed_fine: i64) -> Vec<SettledBill> {
    let mut order: Vec<usize> = (0..bills.len()).collect();
    order.sort_by(|&x, &y| bills[x].date.cmp(&bills[y].date));
    let mut out: Vec<(i64, i64, i64, i64)> = Vec::with_capacity(bills.len());
    let (mut ask_paise, mut ask_fine) = (0i64, 0i64);
    for b in bills {
        let (amount, fine) = (b.amount_paise.max(0), b.fine_mg.max(0));
        let (mut paid, mut paid_fine) = (b.linked_paise.clamp(0, amount), 0);
        if b.paid {
            (paid, paid_fine) = (amount, fine);
        }
        let (due, due_fine) = (amount - paid, fine - paid_fine);
        ask_paise += due;
        ask_fine += due_fine;
        out.push((paid, paid_fine, due, due_fine));
    }
    // What the payments paid: what the bills ask beyond the balance, and an advance on top when paid ahead.
    let mut pool_paise = (ask_paise - owed_paise.max(0)).max(0);
    let mut pool_fine = (ask_fine - owed_fine.max(0)).max(0);
    if owed_paise < 0 {
        pool_paise -= owed_paise;
    }
    if owed_fine < 0 {
        pool_fine -= owed_fine;
    }
    for &i in &order {
        let s = &mut out[i];
        let p = s.2.min(pool_paise);
        if p > 0 {
            (s.0, s.2, pool_paise) = (s.0 + p, s.2 - p, pool_paise - p);
        }
        let f = s.3.min(pool_fine);
        if f > 0 {
            (s.1, s.3, pool_fine) = (s.1 + f, s.3 - f, pool_fine - f);
        }
    }
    bills
        .iter()
        .zip(out)
        .map(|(b, (paid, paid_fine, due, due_fine))| {
            // A settled bill's state in the app's words: paid, partial, or issued (posted and unpaid).
            let status = if due <= 0 && due_fine <= 0 {
                "paid"
            } else if paid > 0 || paid_fine > 0 {
                "partial"
            } else {
                "issued"
            };
            SettledBill { id: b.id.clone(), paid_paise: paid, status }
        })
        .collect()
}

// ----- what the receiving business sees -----

/// shared_copy keeps what a printed bill shows. Which product and rack a line came from, the stock it moved at, the
/// low stock rows it was ordered for, its touch tests and the seller's comments stay with the seller.
fn shared_copy(r: &Record) -> Record {
    let mut lines = r.lines.clone();
    for l in &mut lines {
        l.product_id.clear();
        l.rack_id.clear();
        l.rack_name.clear();
        l.stock_touch_bps = 0;
        l.stock_plus_bps = 0;
        l.low_for = Vec::new();
        l.tests = Vec::new();
    }
    Record {
        id: r.id.clone(),
        kind: r.kind.clone(),
        code: r.code.clone(),
        metal: r.metal.clone(),
        kind_type: r.kind_type.clone(),
        status: r.status.clone(),
        date: r.date.clone(),
        due_date: r.due_date.clone(),
        notes: r.notes.clone(),
        no_tax: r.no_tax,
        igst: r.igst,
        discount_paise: r.discount_paise,
        amount_paise: r.amount_paise,
        paid_paise: r.paid_paise,
        customer_id: r.customer_id.clone(),
        customer_name: r.customer_name.clone(),
        lines,
        balance: r.balance.clone(),
        aes_at: r.aes_at,
        aes_accept: r.aes_accept.clone(),
        created_at: r.created_at,
        updated_at: r.updated_at,
        ..Default::default()
    }
}

/// shared_payment keeps what a payment receipt shows.
fn shared_payment(r: &Record) -> Record {
    Record {
        id: r.id.clone(),
        kind: r.kind.clone(),
        code: r.code.clone(),
        metal: r.metal.clone(),
        status: r.status.clone(),
        direction: r.direction.clone(),
        date: r.date.clone(),
        method: r.method.clone(),
        notes: r.notes.clone(),
        parts: r.parts.clone(),
        amount_paise: r.amount_paise,
        fine_mg: r.fine_mg,
        cut_fine_mg: r.cut_fine_mg,
        cut_paise: r.cut_paise,
        rate_paise: r.rate_paise,
        invoice_id: r.invoice_id.clone(),
        customer_id: r.customer_id.clone(),
        customer_name: r.customer_name.clone(),
        balance: r.balance.clone(),
        created_at: r.created_at,
        updated_at: r.updated_at,
        ..Default::default()
    }
}

/// shared_company is the seller as its bills show it, with its logo (any signed-in business may read a logo). Its
/// signature image is readable only inside its company, so a received copy prints the line to sign on instead.
pub fn shared_company(c: &Company) -> Company {
    let mut out = Company {
        id: c.id.clone(),
        name: c.name.clone(),
        business_type: c.business_type.clone(),
        email: c.email.clone(),
        phone: c.phone.clone(),
        address: c.address.clone(),
        city: c.city.clone(),
        state: c.state.clone(),
        pincode: c.pincode.clone(),
        gstin: c.gstin.clone(),
        gstin_verified: c.gstin_verified,
        pan: c.pan.clone(),
        bank: c.bank.clone(),
        upi: c.upi.clone(),
        logo: c.logo.clone(),
        logo_fit: c.logo_fit.clone(),
        ..Default::default()
    };
    if let Some(p) = &c.print {
        let mut p = p.clone();
        p.sign_image.clear();
        // The looks of one kind of page, and the PDF's own, may name a signature too.
        for page in p.pages.values_mut().flatten() {
            page.sign_image.clear();
        }
        if let Some(pdf) = &mut p.pdf {
            pdf.sign_image.clear();
            for page in pdf.pages.values_mut().flatten() {
                page.sign_image.clear();
            }
        }
        out.print = Some(p);
    }
    out
}

/// fair_bills are the newest bills others sent a company, up to limit. Once there are more than that, every sender has the same
/// claim on the places, its newest first: whoever sends hundreds would else push out what everybody else sent.
async fn fair_bills(a: &A, tid: &str, limit: i64) -> Result<Vec<Record>, E> {
    let (mut all, mut have): (Vec<Record>, HashSet<String>) = (Vec::new(), HashSet::new());
    let mut cut = false;
    for kind in AES_KINDS {
        let rows = find_records(a, kind, doc! {"aes_to": tid, "is_delete": {"$ne": true}}, FindOpts::new().sort(doc! {"aes_at": -1, "_id": 1}).limit(limit)).await?;
        // A short list is one page of the newest; the whole one, when it is full, asks each sender's newest on its own too. Both
        // looks read by index as much as they give, however many bills one sender has there.
        let full = rows.len() as i64 == limit && limit >= 100;
        cut |= full;
        let mut found = rows;
        if full {
            let each = doc! {"$match": {"aes_to": tid, "is_delete": {"$ne": true}, "$expr": {"$eq": ["$tid", "$$sender"]}}};
            let stages = vec![
                doc! {"$match": {"aes_to": tid}},
                doc! {"$group": {"_id": "$tid"}},
                doc! {"$limit": 200},
                doc! {"$lookup": {"from": kind, "let": {"sender": "$_id"}, "pipeline": [each, {"$sort": {"aes_at": -1, "_id": 1}}, {"$limit": limit / 10}], "as": "rows"}},
                doc! {"$unwind": "$rows"},
                doc! {"$replaceRoot": {"newRoot": "$rows"}},
            ];
            for d in col(a, kind).aggregate(stages).await? {
                let mut r: Record = crate::m::from_doc(d).map_err(|e| E::Db(crate::db::DbError::db(e)))?;
                r.kind = kind.to_string();
                found.push(r);
            }
        }
        all.extend(found.into_iter().filter(|r| have.insert(r.id.clone())));
    }
    let newest = |x: &Record, y: &Record| y.aes_at.ms().cmp(&x.aes_at.ms()).then_with(|| x.id.cmp(&y.id));
    all.sort_by(newest);
    if cut {
        // Every sender's newest, then everyone's second, and so on until the places are taken.
        let mut turn: HashMap<String, usize> = HashMap::new();
        let mut turns: Vec<(usize, Record)> = all
            .into_iter()
            .map(|r| {
                let n = turn.entry(r.tenant_id.clone()).or_default();
                *n += 1;
                (*n, r)
            })
            .collect();
        turns.sort_by_key(|x| x.0);
        turns.truncate(limit as usize);
        all = turns.into_iter().map(|x| x.1).collect();
        all.sort_by(newest);
    }
    all.truncate(limit as usize);
    Ok(all)
}

/// list_aes lists the invoices, payments and purchase orders Annex users have sent this company, newest first (limit:
/// 15 unless asked, up to 500), and the processes they make for it.
pub async fn list_aes(a: A, c: Ctx) -> Res {
    let limit = list_limit(&c, 500)?;
    let tid = c.tenant().to_string();
    let mut bills = fair_bills(&a, &tid, limit).await?;
    with_names(&a, &mut bills).await;
    // Sellers and their customers in one query each, not one per bill.
    let seller_ids: Vec<&str> = bills.iter().map(|b| b.tenant_id.as_str()).collect();
    let party_ids: Vec<&str> = bills.iter().map(|b| b.customer_id.as_str()).collect();
    let seller_rows: Vec<Company> = a.db.collection("companies").find_as(doc! {"_id": {"$in": seller_ids}}, FindOpts::new()).await.map_err(E::from)?;
    let party_rows = find_records(&a, "customers", doc! {"_id": {"$in": party_ids}, "is_delete": {"$ne": true}, "is_settle": {"$ne": true}}, FindOpts::new()).await.map_err(E::from)?;
    let sellers: HashMap<String, Company> = seller_rows.iter().map(|s| (s.id.clone(), shared_company(s))).collect();
    let mut parties: HashMap<String, Record> = HashMap::new();
    let mut books: HashMap<String, Record> = HashMap::new();
    for p in party_rows {
        let shown = Record {
            id: p.id.clone(),
            kind: p.kind.clone(),
            name: p.name.clone(),
            business_name: p.business_name.clone(),
            email: p.email.clone(),
            phones: p.phones.clone(),
            address: p.address.clone(),
            city: p.city.clone(),
            state: p.state.clone(),
            gstin: p.gstin.clone(),
            ..Default::default()
        };
        parties.insert(p.id.clone(), shown);
        books.insert(p.id.clone(), p);
    }
    let settled = aes_paid(&a, &bills, &books).await?;
    let mut rows = Vec::with_capacity(bills.len());
    for b in &bills {
        let mut shared = shared_copy(b);
        if let Some((paid, status)) = settled.get(&b.id) {
            shared.paid_paise = *paid;
            shared.status = status.to_string();
        }
        if b.kind == "payments" {
            shared = shared_payment(b);
            shared.aes_at = b.aes_at;
        }
        shared.aes_added = b.aes_added;
        shared.rev = b.rev.clone();
        shared.aes_accept = b.aes_accept.clone();
        let mut v = crate::m::json(&shared);
        if let Value::Object(m) = &mut v {
            m.insert("from".into(), crate::m::json(&sellers.get(&b.tenant_id).cloned().unwrap_or_default()));
            m.insert("party".into(), crate::m::json(&parties.get(&b.customer_id).cloned().unwrap_or_default()));
        }
        rows.push(v);
    }
    let processes = aes_processes(&a, &tid, limit).await?;
    reply(200, &json!({"data": rows, "limit": limit, "message": format!("{} invoices", rows.len()), "processes": crate::m::json(&processes)}))
}

/// aes_paid is what each received invoice shows as paid, and its status. The seller may take a payment without setting
/// it against an invoice, so the invoice itself would still read issued after the buyer paid all of it. What the buyer
/// still owes the seller in the invoice's metal is held by the newest of the seller's posted bills to it, and every
/// older bill is paid. books are the seller's customers by ID, with their balances. It only reads.
async fn aes_paid(a: &A, bills: &[Record], books: &HashMap<String, Record>) -> Result<HashMap<String, (i64, &'static str)>, E> {
    let mut groups: HashSet<(String, String, String, i64)> = HashSet::new();
    for b in bills {
        let sign = invoice_sign(type_of(&b.kind_type));
        if b.kind == "invoices" && books.contains_key(&b.customer_id) && (sign == 1 || sign == -1) {
            groups.insert((b.tenant_id.clone(), b.customer_id.clone(), b.metal.as_str().to_string(), sign));
        }
    }
    let mut out = HashMap::new();
    for (tid, party_id, metal, sign) in groups {
        let party = &books[&party_id];
        // Saved before amounts were kept per metal: the one balance.
        let owed = if party.closing_amounts.is_empty() { party.closing_paise } else { party.closing_amount_of(&metal) };
        let (owed, fine) = ((sign * owed).max(0), (sign * party.closing_fine_of(&metal)).max(0));
        let rows = find_records(
            a,
            "invoices",
            doc! {"tid": &tid, "cus_id": &party_id, "c": metal_bson(&metal), "status": {"$in": ["issued", "partial", "paid"]}, "is_delete": {"$ne": true}},
            FindOpts::new().sort(doc! {"date": 1, "c_at": 1, "_id": 1}).projection(doc! {"type": 1, "date": 1, "amt": 1, "paid": 1, "status": 1, "lines.fine": 1}),
        )
        .await?;
        // The bills of this side, oldest first, settled against what the party still owes.
        let input: Vec<SettleBill> = rows
            .iter()
            .filter(|r| invoice_sign(type_of(&r.kind_type)) == sign)
            .map(|r| SettleBill { id: r.id.clone(), date: r.date.clone(), amount_paise: r.amount_paise, fine_mg: r.lines.iter().map(|l| l.fine_mg).sum(), linked_paise: r.paid_paise, paid: r.status == "paid" })
            .collect();
        for s in settle(&input, owed, fine) {
            out.insert(s.id, (s.paid_paise, s.status));
        }
    }
    Ok(out)
}

/// AesJob is one product process (step) another company on AnnexOne makes for this one, which is its customer on AES:
/// the step, how far it is, its rates and what it costs so far, and when it finished. Unit says what the rates are per:
/// g, piece, both or blank, the whole step; place is its place among the product's steps, in the order the maker put
/// them. Who does it and what that worker is paid stay with the maker.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AesJob {
    id: String,
    code: String,
    name: String,
    status: String,
    rate_paise: i64,
    /// The rate in thousandths of a rupee, where it has a third decimal; so for a piece.
    #[serde(skip_serializing_if = "is_zero_i64")]
    rate_milli: i64,
    #[serde(skip_serializing_if = "is_zero_i64")]
    piece_rate_paise: i64,
    #[serde(skip_serializing_if = "is_zero_i64")]
    piece_rate_milli: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    unit: String,
    place: usize,
    amount_paise: i64,
    #[serde(skip_serializing_if = "is_zero_time")]
    created_at: Time,
    #[serde(skip_serializing_if = "Option::is_none")]
    completed_at: Option<Time>,
    product: Record,
    from: Company,
}

/// aes_parties are the customers of other companies that are this company on AES, as their invoices would reach it:
/// by a team member's username, or by its GSTIN once the seller confirmed it.
async fn aes_parties(a: &A, company: &Company) -> Result<Vec<Record>, E> {
    if settings_of(company).aes_receive_off {
        return Ok(Vec::new());
    }
    let members = a
        .db
        .collection("users")
        .find(doc! {"$or": [{"tid": &company.id}, {"firms": &company.id}], "active": true, "uname": {"$gt": ""}}, FindOpts::new().projection(doc! {"uname": 1}))
        .await?;
    let mut matches: Vec<Bson> = Vec::new();
    if !company.gstin.is_empty() {
        matches.push(Bson::Document(doc! {"gstin": &company.gstin}));
    }
    if !company.username.is_empty() {
        matches.push(Bson::Document(doc! {"uname": &company.username}));
    }
    for u in &members {
        matches.push(Bson::Document(doc! {"uname": u.get_str("uname").unwrap_or_default()}));
    }
    if matches.is_empty() {
        return Ok(Vec::new());
    }
    let found = find_records(a, "customers", doc! {"tid": {"$ne": &company.id}, "is_delete": {"$ne": true}, "$or": matches}, FindOpts::new()).await?;
    let mut parties = Vec::new();
    for p in found {
        let (to, sure) = aes_target(a, &p.tenant_id, &p).await?;
        if sure && to.id == company.id {
            parties.push(p);
        }
    }
    Ok(parties)
}

/// aes_processes are the product processes other companies make for this one, newest first, up to limit. They live on
/// the makers' products, so a step the maker finishes or reprices shows here at once.
async fn aes_processes(a: &A, tid: &str, limit: i64) -> Result<Vec<AesJob>, E> {
    let company = read_company(a, tid).await?;
    let parties = aes_parties(a, &company).await?;
    let mut jobs = Vec::new();
    let mut makers: HashMap<String, (Company, Company)> = HashMap::new();
    for p in &parties {
        if !makers.contains_key(&p.tenant_id) {
            let c = read_company(a, &p.tenant_id).await?;
            makers.insert(p.tenant_id.clone(), (shared_company(&c), c));
        }
        let (maker, full) = &makers[&p.tenant_id];
        let products = find_records(a, "products", doc! {"tid": &p.tenant_id, "prc.cus_id": &p.id, "is_delete": {"$ne": true}}, FindOpts::new().projection(doc! {"code": 1, "name": 1, "c": 1, "prc": 1})).await?;
        let ids: Vec<String> = products.iter().flat_map(|x| x.processes.iter().filter(|s| s.customer_id == p.id).map(|s| s.id.clone())).collect();
        let works = step_works(a, &p.tenant_id, &ids).await?;
        for product in &products {
            let shown = Record { id: product.id.clone(), kind: "products".into(), code: product.code.clone(), name: product.name.clone(), metal: product.metal.clone(), ..Default::default() };
            for (place, s) in product.processes.iter().enumerate().filter(|(_, s)| s.customer_id == p.id) {
                let (grams, pieces) = rate_basis(full, &s.template_id);
                let unit = match (grams, pieces) {
                    (true, false) => "g",
                    (false, true) => "piece",
                    (true, true) => "both",
                    _ => "",
                };
                jobs.push(AesJob {
                    id: s.id.clone(),
                    code: s.code.clone(),
                    name: s.name.clone(),
                    status: s.status.clone(),
                    rate_paise: s.rate_paise,
                    rate_milli: s.rate_milli,
                    piece_rate_paise: if pieces { s.piece_rate } else { 0 },
                    piece_rate_milli: if pieces { s.piece_rate_milli } else { 0 },
                    unit: unit.into(),
                    place,
                    amount_paise: step_billed(full, s, works.get(&s.id).map(Vec::as_slice).unwrap_or(&[])),
                    created_at: s.created_at,
                    completed_at: s.completed_at,
                    product: shown.clone(),
                    from: maker.clone(),
                });
            }
        }
    }
    jobs.sort_by(|x, y| match y.created_at.ms().cmp(&x.created_at.ms()) {
        Ordering::Equal => x.code.cmp(&y.code),
        o => o,
    });
    jobs.truncate(limit.max(0) as usize);
    Ok(jobs)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct AddedIn {
    added: bool,
}

/// mark_added records that a received invoice or payment is in this company's own books, or takes that back: POST
/// /aes/added/:id {added}. Until it is, the hourly AES round reminds the company.
pub async fn mark_added(a: A, c: Ctx) -> Res {
    require_write(&c, "invoices")?;
    let input: AddedIn = c.bind("Invalid answer")?;
    let (change, message) = if input.added {
        (doc! {"$set": {"aes_add": now().bson()}}, "Marked as added to your books")
    } else {
        (doc! {"$unset": {"aes_add": "", "aes_cv": ""}}, "Marked as not in your books yet")
    };
    for kind in AES_KINDS {
        let found = col(&a, kind)
            .find_one_and_update(
                doc! {"_id": c.param("id"), "aes_to": c.tenant(), "is_delete": {"$ne": true}},
                change.clone(),
                FindAndModify { projection: Some(doc! {"tid": 1}), ..Default::default() },
            )
            .await
            .map_err(E::from)?;
        if let Some(from) = found {
            // The seller's Sent tab.
            super::live::changed(&a, from.get_str("tid").unwrap_or_default(), "records", "");
            return done(200, message);
        }
    }
    Err(fail(404, "This was withdrawn by the business that sent it"))
}

/// find_aes finds a business to add as a customer, by the exact username, GSTIN or mobile number. A company that has
/// turned receiving off cannot be found. The answer says whether the GSTIN shown is verified; of several businesses that
/// give the same one unverified none is picked, as any of them may have typed somebody else's.
pub async fn find_aes(a: A, c: Ctx) -> Res {
    let q = c.query("q").trim().to_string();
    if q.is_empty() || q.len() > 30 {
        return Err(fail(400, "Enter a username, GSTIN or mobile number"));
    }
    let (mut companies, named) = aes_companies(&a, &q.to_lowercase(), &q.to_uppercase()).await.map_err(E::from)?;
    if companies.iter().any(|co| co.id == c.tenant()) {
        return Err(fail(422, "This is your own business"));
    }
    companies.retain(|co| !settings_of(co).aes_receive_off);
    if companies.len() > 1 {
        return Err(fail(409, format!("{} businesses on AnnexOne give this GSTIN, and it is verified for none of them. Ask your customer for their username and find them by it", companies.len())));
    }
    let Some(company) = companies.pop() else { return Err(fail(404, "No business on AnnexOne has this username, GSTIN or mobile number")) };
    // The seller sees these details before saving the customer, which confirms the company.
    let mut found = Record {
        name: company.name.clone(),
        gstin: company.gstin.clone(),
        email: company.email.clone(),
        phones: vec![company.phone.clone()],
        address: company.address.clone(),
        city: company.city.clone(),
        state: company.state.clone(),
        aes_ok: company.id.clone(),
        ..Default::default()
    };
    if !company.username.is_empty() {
        found.username = company.username.clone();
    } else {
        let owner = a.db.collection("users").find_one(doc! {"tid": &company.id, "role": "owner", "active": true}, FindOpts::new()).await.ok().flatten();
        match owner.as_ref().and_then(|u| u.get_str("uname").ok()).filter(|u| !u.is_empty()) {
            Some(u) => found.username = u.to_string(),
            // The company was found by its mobile number: that stays what finds it, and aes_ok above says it is the one.
            None if !named && company.gstin != q.to_uppercase() => found.username = q.to_lowercase(),
            None => {}
        }
    }
    let proof = match (company.gstin.is_empty(), company.gstin_verified) {
        (true, _) => "",
        (_, true) => ". AnnexOne has verified their GSTIN",
        _ => ". Their GSTIN is not verified: anyone could have typed it",
    };
    ok(200, &format!("Found {}{proof}", company.name), &found)
}

/// AesMatch is a customer whose GSTIN a company on AnnexOne holds, and what the seller said about it: ask (nothing
/// yet), yes or no.
#[derive(Serialize)]
struct AesMatch {
    customer: Record,
    company: Company,
    /// The day that company registered, which helps tell a look-alike.
    joined: String,
    state: String,
    invoices: i64,
}

/// list_matches lists this company's customers found only by GSTIN, with what the seller needs to tell whether that
/// company really is them. A company with receiving off cannot be found, so it is left out. Every company that gives an
/// unverified GSTIN is a row of its own, until the seller confirms one of them.
pub async fn list_matches(a: A, c: Ctx) -> Res {
    require_write(&c, "invoices")?;
    let limit = list_limit(&c, 500)?;
    let tid = c.tenant();
    let parties = find_records(&a, "customers", doc! {"tid": tid, "is_delete": {"$ne": true}, "gstin": {"$gt": ""}}, FindOpts::new()).await.map_err(E::from)?;
    let gstins: Vec<&str> = parties.iter().map(|p| p.gstin.as_str()).collect();
    let holders = gstin_holders(&a, &gstins).await.map_err(E::from)?;
    let mut by_gstin: HashMap<&str, Vec<&Company>> = HashMap::new();
    for h in &holders {
        by_gstin.entry(h.gstin.as_str()).or_default().push(h);
    }
    // This company's own GSTIN on a customer leads nowhere, as in aes_target.
    by_gstin.retain(|_, of| of.iter().all(|h| h.id != tid));
    let mut held: Vec<(&Record, &Company)> = Vec::new();
    for p in &parties {
        let Some(of) = by_gstin.get(p.gstin.as_str()) else { continue };
        let of = of.iter().copied().filter(|h| !settings_of(h).aes_receive_off);
        match of.clone().find(|h| h.id == p.aes_ok) {
            Some(theirs) => held.push((p, theirs)),
            None => held.extend(of.map(|h| (p, h))),
        }
    }
    // Whose usernames say who they are, a company's or one of its people's (of any company, as aes_company finds them).
    let names: Vec<&str> = held.iter().map(|(p, _)| p.username.as_str()).filter(|n| !n.is_empty()).collect();
    let mut named: HashSet<String> = HashSet::new();
    if !names.is_empty() {
        let only = || FindOpts::new().projection(doc! {"uname": 1});
        let (companies, users) = (a.db.collection("companies"), a.db.collection("users"));
        let (x, y) = tokio::join!(companies.find(doc! {"uname": {"$in": &names}}, only()), users.find(doc! {"uname": {"$in": &names}, "active": true}, only()));
        named.extend(x.map_err(E::from)?.iter().chain(&y.map_err(E::from)?).filter_map(|d| d.get_str("uname").ok().map(String::from)));
    }
    let held: Vec<(&Record, &Company)> = held.into_iter().filter(|(p, _)| !named.contains(&p.username)).take(limit.max(0) as usize).collect();
    let ids: Vec<&str> = held.iter().map(|(p, _)| p.id.as_str()).collect();
    let counted = col(&a, "invoices").aggregate(vec![doc! {"$match": {"tid": tid, "cus_id": {"$in": ids}, "status": {"$ne": "draft"}, "is_delete": {"$ne": true}}}, doc! {"$group": {"_id": "$cus_id", "n": {"$sum": 1}}}]).await.map_err(E::from)?;
    let counts: HashMap<&str, i64> = counted.iter().filter_map(|d| Some((d.get_str("_id").ok()?, bson_i64(d.get("n"))))).collect();
    let mut rows = Vec::new();
    for (p, to) in held {
        let state = if p.aes_ok == to.id {
            "yes"
        } else if turned_down(p, &to.id) {
            "no"
        } else {
            "ask"
        };
        rows.push(AesMatch {
            customer: Record { id: p.id.clone(), kind: p.kind.clone(), code: p.code.clone(), name: p.name.clone(), gstin: p.gstin.clone(), ..Default::default() },
            company: Company {
                id: to.id.clone(),
                name: to.name.clone(),
                email: to.email.clone(),
                phone: to.phone.clone(),
                city: to.city.clone(),
                state: to.state.clone(),
                gstin: to.gstin.clone(),
                gstin_verified: to.gstin_verified,
                ..Default::default()
            },
            joined: to.created_at.chrono().with_timezone(&ist()).format("%Y-%m-%d").to_string(),
            state: state.into(),
            invoices: counts.get(p.id.as_str()).copied().unwrap_or(0),
        });
    }
    reply(200, &json!({"data": crate::m::json(&rows), "message": format!("{} GSTIN matches", rows.len())}))
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct MatchIn {
    customer_id: String,
    company_id: String,
    send: bool,
}

/// decide_match records the seller's answer about a company holding a customer's GSTIN: yes sends the customer's
/// saved invoices there, and no takes back any that went. The answer holds for that company only; another company
/// taking the GSTIN later is asked about again.
pub async fn decide_match(a: A, c: Ctx) -> Res {
    require_write(&c, "invoices")?;
    let input: MatchIn = match c.json::<MatchIn>() {
        Ok(i) if !i.customer_id.is_empty() && !i.company_id.is_empty() => i,
        _ => return Err(fail(400, "Choose a customer and a business")),
    };
    let (ar, cr, ir) = (&a, &c, &input);
    let (to, sent, was, taken) = audit::tx(&a, || async move {
        let tid = cr.tenant();
        let mut party = get_record(ar, tid, "customers", &ir.customer_id).await.map_err(|_| biz("This customer is unavailable"))?;
        let before = party.clone();
        let holders = gstin_holders(ar, &[party.gstin.as_str()]).await?;
        let Some(holder) = holders.into_iter().find(|h| h.id == ir.company_id && !party.gstin.is_empty()) else {
            return Err(biz("This match has changed; reload and try again"));
        };
        answer_match(&mut party, &holder.id, ir.send);
        party.updated_at = now();
        save_record(ar, &party).await?;
        let (to, sent, taken) = share_customer(ar, tid, &party).await?;
        let word = if ir.send { "confirmed" } else { "turned down" };
        ch(ar, cr, "updated customers", "customers", &party.id, &format!("{} · {word} {}", party.code, holder.name), Some(&before), Some(&party)).await?;
        // What came back came from the company confirmed until now, which need not be the one just turned down.
        let was = if before.aes_ok.is_empty() { holder.id } else { before.aes_ok };
        Ok::<_, E>((to, sent, was, taken))
    })
    .await?;
    emit_delivered(&a, c.tenant(), &to.id, sent);
    if taken > 0 {
        emit(&a, Event { kind: "aes.withdrawn".into(), tid: c.tenant().into(), to: was, count: taken, ..Default::default() });
    }
    done(200, if input.send { "Their invoices go to them now" } else { "Nothing goes to this business" })
}

// ----- accepting what arrived -----

/// aes_record finds a record that one side of AES may act on: the sender's own (tid), or one sent to this company
/// (aes_to). mine says which side the company is on.
async fn aes_record(a: &A, tid: &str, id: &str) -> Result<(Record, bool), E> {
    for kind in AES_KINDS {
        let Some(d) = col(a, kind).find_one(doc! {"_id": id, "is_delete": {"$ne": true}, "$or": [{"tid": tid}, {"aes_to": tid}]}, FindOpts::new()).await? else { continue };
        let mut r: Record = crate::m::from_doc(d).map_err(|e| E::Db(crate::db::DbError::db(e)))?;
        // Records do not store their kind; their collection is it.
        r.kind = kind.to_string();
        if r.aes_to.is_empty() {
            return Err(biz("This was not sent on AES"));
        }
        let mine = r.tenant_id == tid;
        return Ok((r, mine));
    }
    Err(biz("This was withdrawn by the business that sent it"))
}

/// accept_notice tells the other business, and both pages reload the record.
async fn accept_notice(a: &A, r: &Record, from: &str, text: String) {
    let other = if from == r.aes_to { &r.tenant_id } else { &r.aes_to };
    let link = if *other == r.tenant_id { format!("/{}/{}", r.kind, r.id) } else { format!("/aes/{}", r.id) };
    notice(a, other, Notice { kind: NOTICE_AES.into(), text, link, reference: r.code.clone(), ..Default::default() }, false).await;
    super::live::changed(a, &r.tenant_id, "records", "");
    super::live::changed(a, &r.aes_to, "records", "");
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct AcceptIn {
    sign: String,
    /// The revision its page showed.
    rev: String,
}

/// accept_aes: POST /aes/accept/:id {sign, rev}: the receiving business accepts. A business that accepts with a
/// signature sends the signature image (one of its own: the person's saved one, or one just drawn and uploaded). rev is
/// the revision its page showed: what the sender changed meanwhile was never looked at, so it is not accepted.
pub async fn accept_aes(a: A, c: Ctx) -> Res {
    require_write(&c, "invoices")?;
    let input: AcceptIn = c.bind("Invalid acceptance")?;
    let (tid, u) = (c.tenant().to_string(), c.actor().clone());
    let (r, mine) = aes_record(&a, &tid, c.param("id")).await?;
    if mine || r.aes_to != tid {
        return Err(fail(403, "Only the business it was sent to accepts it"));
    }
    if let Some(acc) = &r.aes_accept {
        return Err(fail(409, format!("Already accepted by {}", acc.by_name)));
    }
    if !input.rev.is_empty() && input.rev != rev_of(&r) {
        return Err(fail(409, format!("{} was changed by the business that sent it; look at it again, then accept", r.code)));
    }
    let set = settings_for(&a, &tid).await.map_err(E::from)?;
    if set.aes_accept == "sign" && input.sign.is_empty() {
        return Err(fail(400, "Sign to accept: your business accepts with a signature"));
    }
    if !input.sign.is_empty() {
        valid_images(&a, &c, std::slice::from_ref(&input.sign), &[]).await?;
    }
    let acc = AesAcceptance { at: now(), by: u.id.clone(), by_name: u.name.clone(), sign: input.sign.clone(), ..Default::default() };
    let res = col(&a, &r.kind)
        .update_one(doc! {"_id": &r.id, "aes_to": &tid, "aes_accept": {"$exists": false}, "u_at": r.updated_at}, doc! {"$set": {"aes_accept": crate::m::to_bson(&acc)}})
        .await
        .map_err(E::from)?;
    if res.modified != 1 {
        return Err(fail(409, "It changed meanwhile; reload and try again"));
    }
    let how = if input.sign.is_empty() { "" } else { " with a signature" };
    accept_notice(&a, &r, &tid, format!("{} accepted {}{how}", u.name, r.code)).await;
    let _ = audit::change(&a, &c, "accepted on AES", &r.kind, &r.id, &r.code, None, Some(&audit::snap(&acc))).await;
    ok(200, &format!("Accepted {}", r.code), &acc)
}

/// unaccept_aes: POST /aes/unaccept/:id: either business asks to take the acceptance back; the other business's same
/// call approves the asking, and the acceptance goes.
pub async fn unaccept_aes(a: A, c: Ctx) -> Res {
    require_write(&c, "invoices")?;
    let (tid, u) = (c.tenant().to_string(), c.actor().clone());
    let (r, _) = aes_record(&a, &tid, c.param("id")).await?;
    let Some(acc) = r.aes_accept.clone() else { return Err(fail(409, format!("{} is not accepted", r.code))) };
    if acc.undo_by == tid {
        return Err(fail(409, "You asked already: the other business approves it"));
    }
    // Only the acceptance read above is asked back or taken away, never one made or ended meanwhile.
    let this = doc! {"_id": &r.id, "aes_accept.at": acc.at, "aes_accept.by": &acc.by};
    let meanwhile = || fail(409, "It changed meanwhile; reload and try again");
    if acc.undo_by.is_empty() {
        let mut open = this.clone();
        open.insert("aes_accept.undo_by", doc! {"$exists": false});
        let res = col(&a, &r.kind)
            .update_one(open, doc! {"$set": {"aes_accept.undo_by": &tid, "aes_accept.undo_n": &u.name, "aes_accept.undo_at": now().bson()}})
            .await
            .map_err(E::from)?;
        if res.modified != 1 {
            return Err(meanwhile());
        }
        // Told once a day about one bill, however often the asking is called off and made again.
        let told = format!("annexprime:unaccept:{}:{tid}", r.id);
        if a.kv.one(crate::kv::Op::SetNx(told, b"1".to_vec(), Some(std::time::Duration::from_secs(24 * 3600)))).await.is_ok_and(|v| v.int() > 0) {
            accept_notice(&a, &r, &tid, format!("{} asks to take back the acceptance of {}: approve it on AES", u.name, r.code)).await;
        }
        let _ = audit::change(&a, &c, "asked to take back an AES acceptance", &r.kind, &r.id, &r.code, None, None).await;
        return done(200, "Asked: the other business approves it to take the acceptance back");
    }
    // The other side asked; this one approves.
    let mut asked = this;
    asked.insert("aes_accept.undo_by", &acc.undo_by);
    if col(&a, &r.kind).update_one(asked, doc! {"$unset": {"aes_accept": ""}}).await.map_err(E::from)?.modified != 1 {
        return Err(meanwhile());
    }
    accept_notice(&a, &r, &tid, format!("{} approved: {} is no longer accepted", u.name, r.code)).await;
    let _ = audit::change(&a, &c, "took back an AES acceptance", &r.kind, &r.id, &r.code, Some(&audit::snap(&acc)), None).await;
    done(200, &format!("{} is no longer accepted", r.code))
}

/// keep_accepted: DELETE /aes/unaccept/:id: the asking business calls its asking off, or the other one declines it.
pub async fn keep_accepted(a: A, c: Ctx) -> Res {
    require_write(&c, "invoices")?;
    let (tid, u) = (c.tenant().to_string(), c.actor().clone());
    let (r, _) = aes_record(&a, &tid, c.param("id")).await?;
    let asked = r.aes_accept.as_ref().map(|x| x.undo_by.clone()).unwrap_or_default();
    if asked.is_empty() {
        return Err(fail(409, "Nobody asked to take it back"));
    }
    col(&a, &r.kind).update_one(doc! {"_id": &r.id, "aes_accept.undo_by": &asked}, doc! {"$unset": {"aes_accept.undo_by": "", "aes_accept.undo_n": "", "aes_accept.undo_at": ""}}).await.map_err(E::from)?;
    if asked != tid {
        accept_notice(&a, &r, &tid, format!("{} kept {} accepted", u.name, r.code)).await;
    }
    done(200, &format!("{} stays accepted", r.code))
}

// ----- notifications -----

/// list_notices is the company's latest notifications (limit: 15 unless asked, up to 100): the inbox, or with
/// ?archived=1 the archived ones. The app filters by kind itself: notices from before kinds have none.
pub async fn list_notices(a: A, c: Ctx) -> Res {
    let limit = list_limit(&c, 100)?;
    let mut filter = doc! {"tid": c.tenant(), "arch": {"$ne": true}};
    if c.query("archived") == "1" {
        filter.insert("arch", true);
    }
    let mut rows: Vec<Notice> = a.db.collection("notices").find_as(filter, FindOpts::new().sort(doc! {"at": -1, "_id": 1}).limit(limit)).await.map_err(E::from)?;
    rows.retain(|n| super::roles::notice_opens(&c.actor().role, &n.link));
    reply(200, &json!({"data": crate::m::json(&rows), "message": format!("{} notifications", rows.len())}))
}

/// own_notices narrows a change to every notification to those a custom role is shown (the latest 200), so what it was
/// not shown stays unread for the others. Built-in roles see them all.
async fn own_notices(a: &A, c: &Ctx, filter: &mut Document) -> Result<(), E> {
    if c.actor().role.contains('{') {
        let mut rows: Vec<Notice> = a.db.collection("notices").find_as(filter.clone(), FindOpts::new().sort(doc! {"at": -1, "_id": 1}).limit(200)).await?;
        rows.retain(|n| super::roles::notice_opens(&c.actor().role, &n.link));
        filter.insert("_id", doc! {"$in": rows.into_iter().map(|n| n.id).collect::<Vec<_>>()});
    }
    Ok(())
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ReadIn {
    id: String,
}

/// read_notices marks one notification read, or all of them when no id is sent.
pub async fn read_notices(a: A, c: Ctx) -> Res {
    let input: ReadIn = c.bind("Invalid notification")?;
    let mut filter = doc! {"tid": c.tenant(), "read": {"$ne": true}};
    if input.id.is_empty() {
        own_notices(&a, &c, &mut filter).await?;
    } else {
        filter.insert("_id", input.id);
    }
    a.db.collection("notices").update_many(filter, doc! {"$set": {"read": true}}).await.map_err(E::from)?;
    done(200, "Marked as read")
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ArchiveIn {
    ids: Vec<String>,
    read: bool,
    archived: bool,
}

/// archive_notices moves notifications out of the inbox (archived true; archiving reads them too) or back into it. ids
/// picks them (up to 100); read: true with no ids archives every read one in the inbox.
pub async fn archive_notices(a: A, c: Ctx) -> Res {
    let input: ArchiveIn = c.bind("Invalid notifications")?;
    if input.ids.len() > 100 || input.ids.iter().any(|i| i.len() > 64) {
        return Err(fail(400, "Invalid notifications: it could not be read"));
    }
    let mut filter = doc! {"tid": c.tenant()};
    if !input.ids.is_empty() {
        filter.insert("_id", doc! {"$in": &input.ids});
    } else if input.read && input.archived {
        filter.insert("read", true);
        filter.insert("arch", doc! {"$ne": true});
        own_notices(&a, &c, &mut filter).await?;
    } else {
        return Err(fail(400, "Pick the notifications to archive"));
    }
    let update = if input.archived { doc! {"$set": {"arch": true, "read": true}} } else { doc! {"$unset": {"arch": ""}} };
    let res = a.db.collection("notices").update_many(filter, update).await.map_err(E::from)?;
    let word = if input.archived { "Archived" } else { "Moved back to the inbox" };
    let s = if res.modified == 1 { "" } else { "s" };
    ok(200, &format!("{word} {} notification{s}", res.modified), &json!({"count": res.modified}))
}
