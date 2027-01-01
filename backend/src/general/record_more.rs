//! What else a record answers: a party's recent fine history, a product's cost estimates, settling a party's account
//! (and the settlements made), and emailing a document's PDF.

use std::collections::BTreeMap;

use bson::doc;
use serde::{Deserialize, Serialize};

use super::audit;
use super::guard::{require_read, require_write};
use super::ledger::{ch, normalize_rate};
use crate::commodities::metals::{MAX_MONEY, MAX_WEIGHT};
use super::records::{clean_list, join_keys, label_of, prefix_of};
use super::store::{col, find_record, find_records, get_record, index_records, named, read_company, save_record, set_fields, with_names};
use super::util::{new_id, now, title_words, today};
use super::web::{biz, fail, list_limit, ok, reply, Ctx, Res, E};
use super::A;
use crate::db::FindOpts;
use crate::m::Time;
use crate::mdl::{non_zero, Audit, Marginer, Record};

/// master_entries matches what was done on the master console: marked so since v1.8, and before that known by the
/// path.
pub fn master_entries() -> bson::Array {
    vec![doc! {"mst": true}.into(), doc! {"path": {"$regex": "^/api/(root|backups)(/|$)"}}.into()]
}

/// FineHistoryItem is one move of a party's fine in a metal.
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct FineHistoryItem {
    id: String,
    at: Time,
    #[serde(skip_serializing_if = "String::is_empty")]
    actor: String,
    detail: String,
    before_fine_mg: i64,
    after_fine_mg: i64,
    delta_fine_mg: i64,
}

/// audit_int reads a logged number however it was stored.
fn audit_int(v: &bson::Bson) -> i64 {
    super::util::bson_i64(Some(v))
}

/// audit_fine_delta finds what one log entry did to a party's fine in a metal: Gold and Silver have fields of their
/// own, the other metals a map.
fn audit_fine_delta(row: &Audit, metal: &str) -> Option<(i64, i64)> {
    if metal.is_empty() {
        return None;
    }
    let field = match metal {
        "Gold" => "closingFineGoldMg",
        "Silver" => "closingFineSilverMg",
        _ => "closingFine",
    };
    for change in row.changes.iter().filter(|x| x.field == field) {
        let (b, a) = if field == "closingFine" {
            let of = |v: &bson::Bson| v.as_document().and_then(|d| d.get(metal)).map(audit_int).unwrap_or(0);
            (of(&change.before.0), of(&change.after.0))
        } else {
            (audit_int(&change.before.0), audit_int(&change.after.0))
        };
        if b != a {
            return Some((b, a));
        }
    }
    None
}

/// record_history: GET /records/:kind/:id/history is the recent fine history of a customer, or of the customer of an
/// invoice or payment. A rack's movements are the racks module's (records_ext.rs).
pub async fn record_history(a: A, c: Ctx) -> Res {
    let kind = c.param("kind").to_string();
    if !["customers", "invoices", "payments"].contains(&kind.as_str()) {
        return Err(fail(404, "History is not available for this record kind"));
    }
    // The fine a customer owes, and how it moved, is the customer's.
    require_read(&c, "customers")?;
    let (tid, id) = (c.tenant(), c.param("id"));
    let rec = get_record(&a, tid, &kind, id).await?;
    let customer_id = if kind == "customers" { id.to_string() } else { rec.customer_id.clone() };
    let metal = [c.query("metal"), rec.metal.as_str(), "Gold"].into_iter().find(|m| !m.is_empty()).unwrap_or("Gold").to_string();
    let mut customer = rec.clone();
    if kind != "customers" && !customer_id.is_empty() {
        customer = get_record(&a, tid, "customers", &customer_id).await.unwrap_or_default();
    }
    let rows: Vec<Audit> = col(&a, "audit")
        .find_as(
            doc! {"tid": tid, "entity": "customers", "rec_id": &customer_id, "action": "balance posted", "$nor": master_entries()},
            FindOpts::new().sort(doc! {"at": -1, "_id": -1}).limit(40).projection(doc! {"before": 0, "after": 0}),
        )
        .await?;
    let raw: Vec<(String, FineHistoryItem)> = rows
        .iter()
        .filter_map(|row| {
            let (b, af) = audit_fine_delta(row, &metal)?;
            Some((row.request_id.clone(), FineHistoryItem { id: row.id.clone(), at: row.at, actor: row.actor.clone(), detail: row.detail.clone(), before_fine_mg: b, after_fine_mg: af, delta_fine_mg: af - b }))
        })
        .collect();
    // A reversal and a repost in the same request (editing an invoice or payment) collapse into one net entry.
    let mut items: Vec<FineHistoryItem> = Vec::with_capacity(3);
    let mut i = 0;
    while i < raw.len() && items.len() < 3 {
        let (req, item) = &raw[i];
        if !req.is_empty() && i + 1 < raw.len() && raw[i + 1].0 == *req {
            let mut merged = item.clone();
            merged.before_fine_mg = raw[i + 1].1.before_fine_mg;
            merged.delta_fine_mg = merged.after_fine_mg - merged.before_fine_mg;
            i += 2;
            if merged.delta_fine_mg != 0 {
                items.push(merged);
            }
            continue;
        }
        items.push(item.clone());
        i += 1;
    }
    let fine_at = items.first().map(|x| x.at).unwrap_or(customer.updated_at);
    let doc_fine_at = match &rec.balance {
        Some(b) if !b.at.is_zero() => b.at,
        _ => rec.updated_at,
    };
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Out {
        current_fine_mg: i64,
        doc_fine_at: Time,
        fine_at: Time,
        items: Vec<FineHistoryItem>,
    }
    ok(200, "Fine history", &Out { current_fine_mg: customer.closing_fine_of(&metal), doc_fine_at, fine_at, items })
}

const MARGIN_UNITS: [&str; 4] = ["grams", "kgs", "pieces", "unit"];

/// valid_uuid: an ID the app made (a UUID), which a client may send back.
fn valid_uuid(id: &str) -> bool {
    uuid::Uuid::parse_str(id).is_ok()
}

/// clean_marginers checks a product's cost estimates and makes exactly one of them primary.
fn clean_marginers(mut list: Vec<Marginer>) -> Result<Vec<Marginer>, E> {
    if list.len() > 20 {
        return Err(biz("A product can hold up to 20 estimates"));
    }
    let primary = list.iter().position(|m| m.primary).unwrap_or(0);
    for (i, m) in list.iter_mut().enumerate() {
        if !valid_uuid(&m.id) {
            m.id = new_id();
        }
        m.primary = i == primary;
        m.name = m.name.split_whitespace().collect::<Vec<_>>().join(" ");
        if m.name.is_empty() {
            m.name = format!("Version {}", i + 1);
        }
        if m.name.len() > 80 || m.notes.len() > 2000 || m.groups.len() > 20 {
            return Err(biz("An estimate's name, notes or groups are too long"));
        }
        let money = |v: i64| (0..=MAX_MONEY).contains(&v);
        if !money(m.material_paise) || !money(m.other_paise) || !(0..=100000).contains(&m.cash_bps) || !(0..=100000).contains(&m.debit_bps) || !(0..=10000).contains(&m.gst_bps) || !(0..=10_000_000).contains(&m.pieces_per_kg) {
            return Err(biz("Costs, margins (0–1000%), GST (0–100%) and pieces per kg are outside the supported range"));
        }
        for g in m.groups.iter_mut() {
            if !valid_uuid(&g.id) {
                g.id = new_id();
            }
            g.name = title_words(&g.name);
            if g.name.is_empty() {
                g.name = "Other".into();
            }
            if g.name.len() > 80 || g.lines.len() > 100 {
                return Err(biz("A group's name is up to 80 characters and it holds up to 100 lines"));
            }
            for l in g.lines.iter_mut() {
                if !valid_uuid(&l.id) {
                    l.id = new_id();
                }
                l.name = l.name.split_whitespace().collect::<Vec<_>>().join(" ");
                if l.kind != "piece" {
                    (l.kind, l.pieces) = ("weight".into(), 0);
                }
                if !MARGIN_UNITS.contains(&l.unit.as_str()) {
                    l.unit = "grams".into();
                }
                // A rate's thousandths win over its paise wherever it is read, so the two are made to agree.
                normalize_rate(&mut l.rate_paise, &mut l.rate_milli);
                normalize_rate(&mut l.credit_paise, &mut l.credit_milli);
                if l.name.len() > 120 || !(0..=10_000_000).contains(&l.pieces) || !(0..=MAX_WEIGHT).contains(&l.qty) || !money(l.rate_paise) || !money(l.credit_paise) || !(0..=3650).contains(&l.days) {
                    return Err(biz("A cost line's quantity, rate, pieces or days is outside the supported range"));
                }
            }
        }
    }
    Ok(list)
}

/// save_marginers replaces a product's cost estimates: PUT /records/products/:id/marginers {marginers}. Only this
/// writes them, so a product form left open never undoes an estimate. An estimate keeps its updated time unless
/// something in it changed.
pub async fn save_marginers(a: A, c: Ctx) -> Res {
    if c.param("kind") != "products" {
        return Err(fail(404, "Unknown module"));
    }
    require_write(&c, "products")?;
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct In {
        marginers: Vec<Marginer>,
    }
    let input: In = c.bind("Invalid estimates")?;
    let list = clean_marginers(input.marginers)?;
    let _lock = a.lock_record(c.param("id")).await;
    let (ar, cr, lr) = (&a, &c, &list);
    let after = audit::tx(&a, || async move {
        let (a, c) = (ar, cr);
        let before = get_record(a, c.tenant(), "products", c.param("id")).await?;
        let at = now();
        let mut list = lr.clone();
        for m in list.iter_mut() {
            m.updated_at = at;
            if let Some(was) = before.marginers.iter().find(|x| x.id == m.id) {
                let (mut w, mut i) = (was.clone(), m.clone());
                (w.updated_at, i.updated_at) = (Time::default(), Time::default());
                if w == i {
                    m.updated_at = was.updated_at;
                }
            }
        }
        let mut after = before.clone();
        (after.marginers, after.updated_at) = (list, at);
        col(a, "products").update_one(doc! {"_id": &before.id, "tid": c.tenant()}, set_fields(doc! {"mgn": crate::m::to_bson(&after.marginers), "u_at": at.bson()})).await?;
        ch(a, c, "updated cost estimates", "products", &before.id, &before.code, Some(&before), Some(&after)).await?;
        Ok::<_, E>(after)
    })
    .await?;
    ok(200, "Cost estimates saved", &super::rowjson::seen(&c.actor().role, "products", &after))
}

/// settle_kinds are the documents settling closes, by the kind of party: those that moved its balance.
fn settle_kinds(kind: &str) -> Option<&'static [&'static str]> {
    match kind {
        "customers" => Some(&["invoices", "payments"]),
        "employees" => Some(&["works", "wages"]),
        _ => None,
    }
}

/// can_settle: settling changes the party and closes its documents, so it needs the right to write them all.
fn can_settle(c: &Ctx, kind: &str) -> Result<(), axum::response::Response> {
    require_write(c, kind)?;
    for k in settle_kinds(kind).unwrap_or(&[]) {
        require_write(c, k)?;
    }
    Ok(())
}

/// settle_party closes a party's account: its closing amount and fine become the opening ones, and the documents
/// behind them are marked is_settle, which leaves them out of every list, search and edit. Nothing is removed: they
/// stay in their collections, so in every backup, and are read through a record in settlements, a collection only the
/// handlers here read. Stock and metal stock do not move.
pub async fn settle_party(a: A, c: Ctx) -> Res {
    let kind = c.param("kind").to_string();
    let Some(docs) = settle_kinds(&kind) else { return Err(fail(404, "Unsupported action")) };
    can_settle(&c, &kind)?;
    let (ar, cr) = (&a, &c);
    let (s, closed) = audit::tx(&a, || async move {
        let (a, c) = (ar, cr);
        let tid = c.tenant();
        let kind = c.param("kind");
        let party = get_record(a, tid, kind, c.param("id")).await?;
        // Drafts have moved nothing, so they stay open.
        let open = doc! {"tid": tid, "cus_id": &party.id, "status": {"$ne": "draft"}, "is_delete": {"$ne": true}, "is_settle": {"$ne": true}};
        // A sample still out for touch may change its bill, and the balance with it, so its answer comes first.
        let mut out = open.clone();
        out.insert("t_wait", doc! {"$gt": 0});
        if let Some(x) = if kind == "customers" { find_records(a, "invoices", out, FindOpts::new().limit(1)).await?.pop() } else { None } {
            return Err(biz(format!("{} has samples out for purity: enter their purity on the Purity Counter, or close them, before settling", x.code)));
        }
        let mut closed: Vec<Record> = Vec::new();
        for d in docs {
            closed.extend(find_records(a, d, open.clone(), FindOpts::new().projection(doc! {"_id": 1})).await?);
        }
        // What a customer's processes charged them (works) closes with their bills.
        let charged = doc! {"tid": tid, "prc_cus": &party.id, "prc_c_amt": {"$gt": 0}, "prc_c_stl": {"$exists": false}, "is_delete": {"$ne": true}};
        let charges = if kind == "customers" { col(a, "works").count(charged.clone()).await? } else { 0 };
        if closed.is_empty() && charges == 0 {
            return Err(biz(format!("Nothing to settle: no {} since the last settlement", docs.join(" or "))));
        }
        let at = now();
        let mut s = Record {
            id: new_id(),
            tenant_id: tid.to_string(),
            kind: "settlements".into(),
            kind_type: kind.to_string(),
            customer_id: party.id.clone(),
            customer_name: party.name.clone(),
            status: "completed".into(),
            date: today(),
            settled_docs: closed.len() as i64 + charges,
            created_at: at,
            updated_at: at,
            opening_paise: party.opening_paise,
            opening_fine_gold_mg: party.opening_fine_gold_mg,
            opening_fine_silver_mg: party.opening_fine_silver_mg,
            closing_paise: party.closing_paise,
            closing_fine_gold_mg: party.closing_fine_gold_mg,
            closing_fine_silver_mg: party.closing_fine_silver_mg,
            opening_fine: party.opening_fine.clone(),
            closing_fine: party.closing_fine.clone(),
            opening_amounts: party.opening_amounts.clone(),
            closing_amounts: party.closing_amounts.clone(),
            ..Default::default()
        };
        s.code = format!("STL-{}", s.id[..8].to_uppercase());
        save_record(a, &s).await?;
        for d in docs {
            col(a, d).update_many(open.clone(), doc! {"$set": {"is_settle": true, "stl_id": &s.id, "u_at": at.bson()}}).await?;
        }
        if charges > 0 {
            col(a, "works").update_many(charged, doc! {"$set": {"prc_c_stl": &s.id, "u_at": at.bson()}}).await?;
        }
        let mut after = party.clone();
        (after.opening_paise, after.opening_fine_gold_mg, after.opening_fine_silver_mg) = (party.closing_paise, party.closing_fine_gold_mg, party.closing_fine_silver_mg);
        (after.opening_fine, after.opening_amounts, after.updated_at) = (party.closing_fine.clone(), non_zero(&party.closing_amounts), at);
        col(a, kind)
            .update_one(
                doc! {"_id": &party.id, "tid": tid},
                set_fields(doc! {"op_amt": after.opening_paise, "op_fg": after.opening_fine_gold_mg, "op_fs": after.opening_fine_silver_mg, "op_fx": crate::m::to_bson(&non_zero(&after.opening_fine)), "op_ax": crate::m::to_bson(&after.opening_amounts), "u_at": at.bson()}),
            )
            .await?;
        ch(a, c, &format!("settled {kind}"), kind, &party.id, &format!("{} · {} closed", s.code, closed.len()), Some(&party), Some(&after)).await?;
        Ok::<_, E>((s, closed))
    })
    .await?;
    let closed: Vec<Record> = closed.into_iter().map(|mut r| {
        r.is_settle = true;
        r
    }).collect();
    index_records(&a, &closed);
    ok(200, &format!("{} settled: {} closed. The closing balance is now the opening balance.", s.customer_name, closed.len()), &s)
}

/// list_settlements lists the settlements of customers or of employees, or of one party, newest first.
pub async fn list_settlements(a: A, c: Ctx) -> Res {
    require_read(&c, c.query("type"))?;
    let limit = list_limit(&c, 500)?;
    let mut filter = doc! {"tid": c.tenant(), "type": c.query("type"), "is_delete": {"$ne": true}};
    if !c.query("party").is_empty() {
        filter.insert("cus_id", c.query("party"));
    }
    let mut rows = find_records(&a, "settlements", filter, FindOpts::new().sort(doc! {"c_at": -1, "_id": 1}).limit(limit)).await?;
    with_names(&a, &mut rows).await;
    #[derive(Serialize)]
    struct Out<'x> {
        data: &'x [Record],
        message: String,
    }
    reply(200, &Out { data: &rows, message: format!("{} settlements", rows.len()) })
}

/// settlement finds one settlement; a deleted one was undone.
async fn settlement(a: &A, tid: &str, id: &str) -> Result<Record, E> {
    let s = find_record(a, "settlements", doc! {"_id": id, "tid": tid, "is_delete": {"$ne": true}}, FindOpts::new()).await?;
    Ok(named(a, s).await)
}

/// get_settlement returns a settlement with its party and the documents it closed, for their PDFs.
pub async fn get_settlement(a: A, c: Ctx) -> Res {
    let tid = c.tenant();
    let s = settlement(&a, tid, c.param("id")).await?;
    require_read(&c, &s.kind_type)?;
    // Its bills and payments, or works and wages, are of kinds of their own.
    for kind in settle_kinds(&s.kind_type).unwrap_or(&[]) {
        require_read(&c, kind)?;
    }
    let party = get_record(&a, tid, &s.kind_type, &s.customer_id).await?;
    let mut docs: Vec<Record> = Vec::new();
    for kind in settle_kinds(&s.kind_type).unwrap_or(&[]) {
        docs.extend(find_records(&a, kind, doc! {"tid": tid, "stl_id": &s.id}, FindOpts::new()).await?);
    }
    docs.sort_by(|x, y| x.date.cmp(&y.date).then(x.created_at.ms().cmp(&y.created_at.ms())).then(x.id.cmp(&y.id)));
    with_names(&a, &mut docs).await;
    #[derive(Serialize)]
    struct Out<'x> {
        docs: &'x [Record],
        party: &'x Record,
        settlement: &'x Record,
    }
    ok(200, &s.code, &Out { docs: &docs, party: &party, settlement: &s })
}

/// undo_settlement reopens a party's latest settlement: its documents show again and can be edited, and the opening
/// balance moves back by what they moved it. The closing balance never changed, so documents made since stay right.
pub async fn undo_settlement(a: A, c: Ctx) -> Res {
    let first = settlement(&a, c.tenant(), c.param("id")).await?;
    can_settle(&c, &first.kind_type)?;
    let (ar, cr) = (&a, &c);
    let back = audit::tx(&a, || async move {
        let (a, c) = (ar, cr);
        let tid = c.tenant();
        let s = settlement(a, tid, c.param("id")).await?;
        let newer = col(a, "settlements").count(doc! {"tid": tid, "cus_id": &s.customer_id, "is_delete": {"$ne": true}, "c_at": {"$gt": s.created_at.bson()}}).await?;
        if newer > 0 {
            return Err(biz(format!("Undo the newer settlement of {} first", s.customer_name)));
        }
        let party = get_record(a, tid, &s.kind_type, &s.customer_id).await?;
        let mut back: Vec<Record> = Vec::new();
        let at = now();
        for kind in settle_kinds(&s.kind_type).unwrap_or(&[]) {
            back.extend(find_records(a, kind, doc! {"tid": tid, "stl_id": &s.id}, FindOpts::new()).await?);
            col(a, kind).update_many(doc! {"tid": tid, "stl_id": &s.id}, doc! {"$set": {"u_at": at.bson()}, "$unset": {"is_settle": "", "stl_id": ""}}).await?;
        }
        if s.kind_type == "customers" {
            col(a, "works").update_many(doc! {"tid": tid, "prc_c_stl": &s.id}, doc! {"$set": {"u_at": at.bson()}, "$unset": {"prc_c_stl": ""}}).await?;
        }
        let mut after = party.clone();
        after.opening_paise -= s.closing_paise - s.opening_paise;
        after.opening_fine_gold_mg -= s.closing_fine_gold_mg - s.opening_fine_gold_mg;
        after.opening_fine_silver_mg -= s.closing_fine_silver_mg - s.opening_fine_silver_mg;
        for m in join_keys(&s.opening_fine, &s.closing_fine) {
            *after.opening_fine.entry(m.clone()).or_default() -= s.closing_fine.get(m).copied().unwrap_or(0) - s.opening_fine.get(m).copied().unwrap_or(0);
        }
        let mut amounts: BTreeMap<String, i64> = party.opening_amounts.clone();
        for m in join_keys(&s.opening_amounts, &s.closing_amounts) {
            *amounts.entry(m.clone()).or_default() -= s.closing_amounts.get(m).copied().unwrap_or(0) - s.opening_amounts.get(m).copied().unwrap_or(0);
        }
        (after.opening_amounts, after.updated_at) = (non_zero(&amounts), at);
        col(a, &s.kind_type)
            .update_one(
                doc! {"_id": &party.id, "tid": tid},
                set_fields(doc! {"op_amt": after.opening_paise, "op_fg": after.opening_fine_gold_mg, "op_fs": after.opening_fine_silver_mg, "op_fx": crate::m::to_bson(&non_zero(&after.opening_fine)), "op_ax": crate::m::to_bson(&after.opening_amounts), "u_at": at.bson()}),
            )
            .await?;
        col(a, "settlements").update_one(doc! {"_id": &s.id, "tid": tid}, doc! {"$set": {"is_delete": true, "d_at": at.bson(), "d_by": &c.actor().id, "u_at": at.bson()}}).await?;
        ch(a, c, "undid settlement", &s.kind_type, &party.id, &format!("{} · {} reopened", s.code, back.len()), Some(&party), Some(&after)).await?;
        Ok::<_, E>(back)
    })
    .await?;
    let back: Vec<Record> = back
        .into_iter()
        .map(|mut r| {
            (r.is_settle, r.settle_id) = (false, String::new());
            r
        })
        .collect();
    index_records(&a, &back);
    super::web::done(200, &format!("Settlement {} undone; its documents are back", first.code))
}

/// MAX_SEND_PDF: a bill's PDF is a few hundred kB; 20 MB leaves room for photos.
pub const MAX_SEND_PDF: usize = 20 << 20;

/// read_pdf reads an uploaded PDF of a form; the error says what is wrong with it.
pub fn read_pdf(form: &super::web::Form, field: &str) -> Result<(Vec<u8>, String), &'static str> {
    let Some(f) = form.file(field) else { return Err("Attach the PDF") };
    if f.data.len() < 5 || f.data.len() > MAX_SEND_PDF {
        return Err("The PDF must be up to 20 MB");
    }
    if !f.data.starts_with(b"%PDF-") {
        return Err("Only a PDF can be sent");
    }
    Ok((f.data.to_vec(), pdf_file_name(&f.name)))
}

/// pdf_file_name keeps a file's name to letters, digits, spaces, dots, hyphens and underscores, ending in .pdf.
pub fn pdf_file_name(name: &str) -> String {
    let kept: String = name.chars().filter(|r| matches!(r, '.' | '-' | '_' | ' ' | '0'..='9' | 'a'..='z' | 'A'..='Z')).collect();
    let mut out = kept.trim().to_string();
    out.truncate(100);
    if out.is_empty() || out == ".pdf" {
        out = "document.pdf".into();
    }
    if !out.to_lowercase().ends_with(".pdf") {
        out += ".pdf";
    }
    out
}

/// email_record: POST /records/:kind/:id/email (multipart: to, note, file) sends the PDF the app drew, as the print
/// settings say, to up to five addresses. The record must be the company's own.
pub async fn email_record(a: A, c: Ctx) -> Res {
    let kind = c.param("kind").to_string();
    if prefix_of(&kind).is_none() {
        return Err(fail(404, "Unknown module"));
    }
    require_read(&c, &kind)?;
    let r = match get_record(&a, c.tenant(), &kind, c.param("id")).await {
        Ok(r) if !r.is_delete => r,
        _ => return Err(fail(404, "This record was deleted")),
    };
    let form = c.form().await;
    let mut to: Vec<String> = Vec::new();
    for addr in form.value("to").split(',') {
        let addr = addr.trim().to_lowercase();
        if addr.is_empty() {
            continue;
        }
        if !super::auth::valid_email(&addr) {
            return Err(fail(400, "Enter valid email addresses, separated by commas"));
        }
        if !to.join(",").contains(&addr) {
            to.push(addr);
        }
    }
    if to.is_empty() || to.len() > 5 {
        return Err(fail(400, "Enter 1 to 5 email addresses"));
    }
    let note = form.value("note").trim().to_string();
    if note.chars().count() > 2000 {
        return Err(fail(400, "A message is at most 2,000 characters"));
    }
    let (data, name) = read_pdf(&form, "file").map_err(|m| fail(400, m))?;
    let company = read_company(&a, c.tenant()).await?;
    let business = company.name.split_whitespace().collect::<Vec<_>>().join(" ");
    let what = label_of(&r);
    let subject = format!("{business} · {what} {}", r.code);
    let mut body = note;
    if !body.is_empty() {
        body += "\r\n\r\n";
    }
    body += &format!("Please find {} {} from {business} attached as a PDF.\r\n", what.to_lowercase(), r.code);
    if !company.phone.is_empty() || !company.email.is_empty() {
        body += &format!("\r\n{}\r\n", clean_list(&[business.clone(), company.phone.clone(), company.email.clone()]).join(" · "));
    }
    body += "\r\nSent with AnnexOne.";
    let mut sent = Vec::new();
    for addr in &to {
        if !super::mail::room(&a, "record-mail", c.tenant(), 300).await || !super::mail::room(&a, "record-mail", &format!("{}:{addr}", c.tenant()), 50).await {
            return Err(fail(429, "Too many emails today; send this one tomorrow, or download the PDF and send it yourself"));
        }
        match super::mail::send_file(&a, addr, &subject, &body, &name, "application/pdf", data.clone()).await {
            Ok(()) => sent.push(addr.clone()),
            Err(e) => tracing::warn!("record email to {addr} failed: {e}"),
        }
    }
    if sent.is_empty() {
        return Err(fail(502, "The email could not be sent; try again in a while"));
    }
    let _ = ch(&a, &c, &format!("emailed {}", what.to_lowercase()), &kind, &r.id, &format!("{} to {}", r.code, sent.join(", ")), None, None).await;
    super::web::done(200, &format!("Emailed {} to {}", r.code, sent.join(", ")))
}
