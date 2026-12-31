//! Saving, changing and deleting records (/records/:kind and /records/:kind/:id), issuing and converting bills,
//! adjusting product stock and taking payments on retail bills. Each change is one transaction with its audit; what
//! it posts (ledger.rs) is in the same one. The older modules answer works, employees, orders, racks, expenses and
//! metal stock entries by their own routes, so their kinds reach these handlers only for what those modules lack.

use std::collections::BTreeMap;

use bson::{doc, Bson, Document};
use serde_json::{json, Value};

use super::aes::{aes_converted, aes_source, ask_customer, emit_delivered, emit_shared, order_type, share_customer, share_invoice, share_order};
use super::audit;
use super::guard::require_write;
use super::ledger::{
    book_metal, ch, change_stock, commission_fixed, held_on, invoice_sign, move_metal, move_rack, post_invoice, post_payment, post_work, price_affiliate, rack_lines, signed_metal, singular, stock_at,
    sync_commission, take_off_racks, type_of, unpost_invoice, unpost_payment, work_stock, StockCut, AFFILIATE_KINDS,
};
use crate::commodities::metals::{check_metal, is_imitation, purity_rules, rack_holds, settings_for, valid_touch, LINE_KINDS, MAX_WEIGHT, METAL_KINDS};
use crate::commodities::touch::clean_tests;
use super::guard::can_write;
use super::records::*;
use super::store::{col, find_records, get_record, index_records, merge, named, save_new_record, save_record, with_names};
use super::util::{group_path, new_id, now, past, spawn, title_words, today};
use super::web::{biz, fail, ok, Ctx, Res, E};
use super::A;
use crate::db::FindOpts;
use crate::mdl::{non_zero, sum_amounts, Line, PayPart, Record, RetailPay};

/// aes_locked refuses to change a bill the business it reached has accepted on AES.
pub fn aes_locked(r: &Record) -> Result<(), E> {
    if r.aes_accept.is_some() {
        return Err(biz(format!("{} is accepted by the business it was sent to on AES: take the acceptance back first (both businesses agree)", r.code)));
    }
    Ok(())
}

/// create_record: POST /records/:kind saves a new record; a bill posts at once.
pub async fn create_record(a: A, c: Ctx) -> Res {
    let kind = c.param("kind").to_string();
    let Some(prefix) = prefix_of(&kind) else { return Err(fail(404, "Unknown module")) };
    // These have handlers of their own with checks of their own (workforce.rs, records_ext.rs), and are reached here only by
    // a path written so that the router does not see the kind.
    if matches!(kind.as_str(), "employees" | "works" | "orders" | "racks" | "expenses" | "commodities") {
        return Err(fail(405, "Method not allowed"));
    }
    require_write(&c, &kind)?;
    let mut r: Record = c.bind("Invalid record")?;
    let tid = c.tenant().to_string();
    r.id = new_id();
    r.tenant_id = tid.clone();
    r.kind = kind.clone();
    (r.is_delete, r.deleted_at, r.deleted_by) = (false, None, String::new());
    r.paid_paise = 0;
    r.converted_id.clear();
    r.comments.clear();
    r.files.clear();
    r.pays.clear(); // a retail bill's payments come only through pay_retail
    r.balance = None;
    (r.igst, r.book_mg) = (false, 0);
    (r.aes_to, r.aes_name, r.aes_at, r.aes_conv) = (String::new(), String::new(), Default::default(), String::new());
    // Only the business a bill was sent to accepts it (accept_aes), and only that adds it to its books.
    (r.aes_accept, r.aes_added, r.aes_remind) = (None, None, None);
    (r.is_settle, r.settle_id, r.settled_docs) = (false, String::new(), 0);
    (r.closing_paise, r.closing_fine_gold_mg, r.closing_fine_silver_mg) = (0, 0, 0);
    r.closing_fine.clear();
    r.closing_amounts.clear();
    r.username = r.username.trim().to_lowercase();
    r.aes_no.clear();
    r.marginers.clear(); // saved only by save_marginers
    r.employee_costs.clear(); // saved only by save_employee_costs
    r.processes.clear(); // changed only through process steps
    r.reminder_id.clear(); // set only by a payment marked on a reminder
    r.remind = r.remind && kind == "orders";
    if kind != "works" {
        r.process_id.clear();
        r.process_product.clear();
    }
    if kind != "customers" {
        r.opening_amounts.clear();
    } else {
        // A customer's opening amount is per metal; opening_paise is their sum.
        r.opening_amounts = non_zero(&r.opening_amounts);
        r.opening_paise = sum_amounts(&r.opening_amounts);
        r.closing_amounts = r.opening_amounts.clone();
    }
    if kind == "customers" || kind == "employees" {
        (r.closing_paise, r.closing_fine_gold_mg, r.closing_fine_silver_mg, r.closing_fine) = (r.opening_paise, r.opening_fine_gold_mg, r.opening_fine_silver_mg, r.opening_fine.clone());
    } else {
        r.opening_fine.clear();
    }
    if kind != "employees" {
        r.template_ids.clear();
        r.employee_type.clear();
        r.aff_invoice_bps = 0;
        r.aff_works.clear();
    }
    // The partner a bill or work names; the commission and a commission entry's source are the API's own.
    if !AFFILIATE_KINDS.contains(&kind.as_str()) {
        r.affiliate_id.clear();
        r.affiliate_bps = 0;
    }
    r.affiliate_paise = 0;
    r.aff_source.clear();
    if kind != "works" {
        r.template_id.clear();
        r.piece_rows.clear();
        r.work_items.clear();
        r.remove_stock = false;
        r.stock_full = false;
    }
    if kind != "customers" {
        r.username.clear();
        r.aes_ok.clear();
        r.party_type.clear();
    } else if !PARTY_TYPES.contains(&r.party_type.as_str()) {
        return Err(fail(400, "Choose customer, vendor or both"));
    } else if r.party_type == "both" {
        r.party_type.clear(); // blank is both, as for customers saved before
    }
    // Who the customer is on AES decides who reads all their bills, so it takes the right to change invoices, as an edit does.
    if !(r.username.is_empty() && r.aes_ok.is_empty()) && !can_write(&c.actor().role, "invoices") {
        return Err(biz("The customer's AnnexOne account decides who reads their bills; someone who may change invoices can set it").into());
    }
    match kind.as_str() {
        "invoices" => {
            r.kind_type = type_of(&r.kind_type).into();
            if invoice_sign(&r.kind_type) == 0 {
                return Err(fail(400, "Choose sales, retail, purchase, sales return or purchase return"));
            }
        }
        "estimates" => {
            r.kind_type = type_of(&r.kind_type).into();
            if r.kind_type == "retail" || invoice_sign(&r.kind_type) == 0 {
                return Err(fail(400, "Choose sales, purchase, sales return or purchase return"));
            }
        }
        "orders" => r.kind_type = order_type(&r.kind_type).into(),
        "retail" => {
            r.kind_type = "retail".into();
            clean_retail(&mut r)?;
        }
        "works" => {}
        _ => r.kind_type.clear(),
    }
    if kind != "works" {
        (r.return_mg, r.net_mg) = (0, 0);
    }
    if kind != "invoices" && kind != "retail" && kind != "estimates" {
        r.no_tax = false;
        r.discount_paise = 0;
    } else if kind != "retail" {
        r.discount_paise = 0;
    }
    // A new form starts with every field's default (GST 3%, Bank transfer); only the kinds that use them keep them.
    if kind != "products" {
        (r.tax_bps, r.tax_by_price) = (0, false);
    }
    if kind != "payments" && kind != "expenses" && kind != "wages" {
        r.method.clear();
    }
    if !METAL_KINDS.contains(&kind.as_str()) {
        r.metal = Default::default();
    }
    if kind != "customers" {
        r.metals.clear();
        if kind != "retail" {
            r.city.clear(); // a retail bill keeps its buyer's city
        }
    } else {
        r.metals.sort();
        r.metals.dedup(); // the metal the form is in
    }
    (r.name, r.business_name, r.category, r.city, r.state, r.group) = (title_words(&r.name), title_words(&r.business_name), title_words(&r.category), title_words(&r.city), title_words(&r.state), group_path(&r.group));
    // A customer's state is picked from the list of states, or left blank.
    if !r.state.is_empty() {
        let (st, known) = super::industry::state_of(&r.state);
        if !known {
            return Err(fail(400, "Choose the state from the list of states"));
        }
        r.state = st;
    }
    // A product's category is one of the company's, in the list's spelling; a new one joins the list.
    if kind == "products" {
        r.category = pick_category(&a, &tid, &r.category).await?;
    }
    if kind != "customers" {
        r.credit_fine_mg.clear();
        r.debit_fine_mg.clear();
    } else {
        (r.credit_fine_mg, r.debit_fine_mg) = (non_zero(&r.credit_fine_mg), non_zero(&r.debit_fine_mg));
    }
    r.gstin = r.gstin.trim().to_uppercase();
    r.email = r.email.trim().to_lowercase();
    r.phones = clean_list(&r.phones);
    r.stocks = sort_stocks(std::mem::take(&mut r.stocks));
    r.stock_groups = clean_groups(std::mem::take(&mut r.stock_groups));
    r.qr_code = r.qr_code.trim().to_string();
    if kind != "products" {
        r.stock_groups.clear();
        r.range_type.clear();
        r.weight_ranges.clear();
    } else {
        r.range_type = clean_range_type(&r.range_type);
        r.weight_ranges = clean_weight_ranges(&r.weight_ranges)?;
    }
    if kind != "racks" {
        r.rack_items.clear();
        r.rack_qty.clear();
        (r.is_box, r.box_weight_mg) = (false, 0);
    }
    if !LINE_KINDS.contains(&kind.as_str()) {
        r.lines.clear();
        (r.touch_wait, r.touch_tests, r.after_touch) = (0, 0, false);
    }
    r.sold_in.clear(); // set only when a sale empties a box
    // Racks keep their rack group. Products' own groups became range groups (2026-11-16): a new product has none.
    if kind != "racks" {
        r.group.clear();
    }
    if kind != "commodities" {
        r.payment_id.clear();
    } else {
        // Manual metal stock entries; fine payments make their own.
        r.payment_id.clear();
        r.customer_id.clear();
        if r.direction == "check" {
            r.name = "Stock Check".into();
        }
    }
    if r.code.is_empty() {
        r.code = format!("{prefix}-{}", r.id[..8].to_uppercase());
    }
    if kind != "products" && kind != "racks" {
        r.qr_code.clear();
    } else if r.qr_code.is_empty() {
        r.qr_code = r.code.clone();
    }
    r.created_at = now();
    r.updated_at = r.created_at;
    for s in &mut r.stocks {
        s.added_at = r.created_at;
    }
    if r.date.is_empty() {
        r.date = today();
    }
    // An invoice saved as Pending (status draft, v1.67) posts nothing: no stock moves and the party's amount and fine
    // stay as they are until it is confirmed (issue_invoice).
    let pending = kind == "invoices" && r.status == "draft";
    r.status = match kind.as_str() {
        // Saving an invoice issues it: stock and the party balance post at once, unless it is saved as Pending.
        // A retail bill posts stock only.
        "invoices" if pending => "draft",
        "invoices" | "retail" => "issued",
        "estimates" => "draft",
        "orders" => "open",
        "payments" => "completed",
        "expenses" | "works" | "wages" => "recorded",
        _ => "active",
    }
    .into();
    validate_record(&r)?;
    let _lock = a.lock_tenant(&tid).await;
    let (ar, cr, r0) = (&a, &c, &r);
    let (r, extra, seller) = audit::tx(&a, || async move {
        let (a, c) = (ar, cr);
        let tid = c.tenant();
        let kind = r0.kind.as_str();
        let mut r = r0.clone();
        let mut extra: Vec<Record> = Vec::new();
        valid_images(a, c, &r.images, &[]).await?;
        if kind == "products" {
            r.sell = clean_sell(a, c, r.sell.take(), None).await?;
            r.retail = clean_retail_price(r.retail.take())?;
        } else {
            (r.sell, r.retail) = (None, None);
        }
        if kind == "wages" {
            price_wage(&mut r)?;
        }
        check_metal(a, tid, &mut r).await?;
        if kind == "customers" || kind == "employees" {
            // without the imitation metals' fine check_metal took out, to the decimals it rounded them to
            r.closing_fine = r.opening_fine.clone();
            (r.closing_fine_gold_mg, r.closing_fine_silver_mg) = (r.opening_fine_gold_mg, r.opening_fine_silver_mg);
        }
        if !r.customer_id.is_empty() {
            let party_kind = super::store::party_of(kind);
            let customer = match get_record(a, tid, party_kind, &r.customer_id).await {
                Ok(x) => x,
                Err(e) if no_docs(&e) => return Err(biz(format!("Select {} from this company", party_words(party_kind)))),
                Err(e) => return Err(e.into()),
            };
            same_book(a, tid, &customer, &r.metal).await?;
            r.customer_name = customer.name.clone();
        } else if ["invoices", "estimates", "orders", "payments", "works", "wages"].contains(&kind) {
            return Err(biz(format!("Select {}", party_words(super::store::party_of(kind)))));
        }
        if LINE_KINDS.contains(&kind) {
            r.after_touch = r.after_touch && pending;
            clean_tests(a, c, &mut r, None).await?;
            price_lines(a, tid, &mut r).await?;
            price_affiliate(a, c, &mut r, None).await?;
        }
        if kind == "retail" {
            post_invoice(a, c, &r).await?;
        }
        if kind == "orders" {
            share_order(a, tid, &mut r).await?;
        }
        aes_source(a, tid, &mut r).await?;
        if kind == "invoices" && !pending {
            r.balance = post_invoice(a, c, &r).await?;
            share_invoice(a, tid, &mut r).await?;
        }
        if kind == "wages" {
            r.balance = Some(post_work(a, c, &r, 1).await?);
        }
        if kind == "payments" {
            if let Some(m) = post_payment(a, c, &mut r).await? {
                extra.push(m);
            }
            share_invoice(a, tid, &mut r).await?;
        } else if kind == "commodities" {
            clear_pay(&mut r);
            if r.direction == "check" {
                r.book_mg = book_metal(a, tid, &r.metal, &r.date).await?;
            } else {
                move_metal(a, tid, r.metal.as_str(), signed_metal(&r)).await?;
            }
        } else {
            // a work payment's weight; Expenses & Incomes keep whether money went out or came in
            let (fine, worth, flow) = (r.fine_mg, r.cut_paise, r.direction.clone());
            clear_pay(&mut r);
            r.direction.clear();
            if kind == "expenses" && flow == "income" {
                r.direction = flow;
            }
            if kind == "works" || kind == "wages" {
                r.fine_mg = fine;
            }
            if kind == "wages" {
                r.cut_paise = worth;
            }
        }
        save_new_record(a, &r).await?;
        invoice_order(a, c, &r).await?;
        let seller = aes_converted(a, tid, &r, true).await?;
        // An affiliate partner's commission on it is their own work entry.
        extra.extend(sync_commission(a, c, &r, true).await?);
        ch(a, c, &format!("created {kind}"), kind, &r.id, &r.code, None, Some(&r)).await?;
        Ok::<_, E>((r, extra, seller))
    })
    .await?;
    a.hot.owners.put(&format!("{kind}|_id|{}", r.id), r.tenant_id.clone());
    a.hot.names.put(&format!("{kind}|{}|{}", r.tenant_id, r.id), r.name.clone());
    let mut all = extra;
    all.push(r.clone());
    index_records(&a, &all);
    emit_shared(&a, "", &r);
    let (a2, r2) = (a.clone(), r.clone());
    spawn("customer check", async move { ask_customer(&a2, &r2).await });
    if !seller.is_empty() {
        super::live::changed(&a, &seller, "records", "");
    }
    let mut message = format!("{} {} saved", label_of(&r), r.code);
    if kind == "invoices" {
        message += ". Stock and the party balance are posted.";
    } else if kind == "retail" {
        message += ". Stock is posted.";
    }
    let r = named(&a, r).await;
    ok(201, &message, &r)
}

/// clear_pay drops what only a payment keeps.
fn clear_pay(r: &mut Record) {
    r.parts.clear();
    r.cash.clear();
    (r.return_paise, r.fine_mg, r.cut_fine_mg, r.cut_paise) = (0, 0, 0, 0);
}

/// price_wage works out a work payment. amount_paise comes as the money paid; a weight given with it goes one of two
/// ways, or both: at a rate a gram its worth (cut_paise) is added to the amount, and when it is fine (fine_mg is sent)
/// it comes off the employee's weight balance. A payment of money alone has neither.
fn price_wage(r: &mut Record) -> Result<(), E> {
    // An entry from before weights were kept (and one typed below zero, which gives fine back) has the fine alone.
    if r.weight_mg == 0 {
        r.weight_mg = r.fine_mg.max(0);
    } else if r.fine_mg != 0 {
        r.fine_mg = r.weight_mg;
    }
    if r.rate_paise < 0 || (r.rate_paise > 0 && r.weight_mg == 0) {
        return Err(biz("Enter the weight the rate is for"));
    }
    if r.weight_mg != 0 && r.fine_mg == 0 && r.rate_paise == 0 {
        return Err(biz("Tick This is fine, or enter the weight's rate a gram"));
    }
    r.cut_paise = super::process::per_gram_milli(r.weight_mg, r.rate_paise * 10)?;
    r.amount_paise += r.cut_paise;
    if r.amount_paise > crate::commodities::metals::MAX_MONEY {
        return Err(biz("The amount is outside the supported range"));
    }
    Ok(())
}

/// same_book holds a document to its party's metal: an employee works in one metal only (except Self, which is the
/// company); a customer joins the document's metal (party_in).
pub async fn same_book(a: &A, tid: &str, party: &Record, m: &crate::mdl::Metal) -> Result<(), E> {
    if party.kind == "customers" {
        if m.is_empty() || party.metals.contains(m) {
            return Ok(());
        }
        return party_in(a, tid, &party.id, m).await;
    }
    if is_self_employee(party) {
        return Ok(());
    }
    if party.metal != *m {
        return Err(biz(format!("{} works in {}; switch to {} in the header", party.name, party.metal, party.metal)));
    }
    Ok(())
}

/// party_in puts a customer in a metal's book when a document of that metal is made for them. Customers are picked
/// within one metal, so this matters for those found another way (a web order, the API).
pub async fn party_in(a: &A, tid: &str, id: &str, m: &crate::mdl::Metal) -> Result<(), E> {
    if m.is_empty() {
        return Ok(());
    }
    col(a, "customers").update_one(doc! {"_id": id, "tid": tid}, doc! {"$addToSet": {"cs": m.bson()}}).await?;
    Ok(())
}

/// invoice_order completes the order a new invoice was made from (from_order: Convert to invoice, step by step, where
/// the party, bill type, products and figures were chosen on the way): the order must still be open, in progress or
/// ready, not invoiced, and in the bill's metal. Deleting the invoice opens it again.
pub async fn invoice_order(a: &A, c: &Ctx, inv: &Record) -> Result<(), E> {
    if inv.kind != "invoices" || inv.from_order.is_empty() {
        return Ok(());
    }
    let tid = c.tenant();
    let o = get_record(a, tid, "orders", &inv.from_order).await.map_err(|_| biz("The order this invoice is made from is deleted"))?;
    if !["open", "in_progress", "ready", "completed"].contains(&o.status.as_str()) || !o.converted_id.is_empty() {
        let state = if o.converted_id.is_empty() { o.status.replace('_', " ") } else { "invoiced".into() };
        return Err(biz(format!("Only an order not invoiced yet and not cancelled can be invoiced; {} is {state}", o.code)));
    }
    if o.metal != inv.metal {
        return Err(biz(format!("{} is in {}: its invoice must be in {} too", o.code, o.metal, o.metal)));
    }
    // Someone who bills but may not change orders completes only the order this bill is of: the same party, bought or sold.
    if !can_write(&c.actor().role, "orders") && (o.customer_id != inv.customer_id || (o.kind_type == "purchase") != (invoice_sign(type_of(&inv.kind_type)) < 0)) {
        return Err(biz(format!("{} is of another party or kind; someone who may change orders can invoice it so", o.code)));
    }
    let mut picked = std::collections::BTreeSet::new();
    for idx in &inv.from_order_lines {
        if *idx < 0 || *idx as usize >= o.lines.len() {
            return Err(biz("Selected order line is out of range"));
        }
        picked.insert(*idx as usize);
    }
    if !picked.is_empty() && picked.len() < o.lines.len() {
        // The rest of the order gets other lines and another total, which is not what the supplier accepted.
        aes_locked(&o)?;
        let mut after = o.clone();
        after.lines = o.lines.iter().enumerate().filter(|(i, _)| !picked.contains(i)).map(|(_, l)| l.clone()).collect();
        after.updated_at = inv.created_at;
        price_lines(a, tid, &mut after).await?;
        col(a, "orders").update_one(doc! {"_id": &o.id, "tid": tid}, doc! {"$set": {"lines": crate::m::to_bson(&after.lines), "amt": after.amount_paise, "igst": after.igst, "u_at": inv.created_at.bson()}}).await?;
        return ch(a, c, "partially invoiced order", "orders", &o.id, &inv.code, Some(&o), Some(&after)).await;
    }
    let mut after = o.clone();
    (after.status, after.converted_id, after.updated_at) = ("completed".into(), inv.id.clone(), inv.created_at);
    col(a, "orders").update_one(doc! {"_id": &o.id, "tid": tid}, doc! {"$set": {"status": "completed", "conv_id": &inv.id, "u_at": inv.created_at.bson()}}).await?;
    // Invoiced, the order is done: its reminder closes.
    crate::general::records_ext::sync_order_reminder(&a.old, tid, &crate::m::to_doc(&after)).await;
    ch(a, c, "converted order", "orders", &o.id, &inv.code, Some(&o), Some(&after)).await
}

/// AffectedTouchDoc is a sale moved to a new in-store touch because a purchase it took stock from changed its touch.
#[derive(serde::Serialize, Clone)]
pub struct AffectedTouchDoc {
    id: String,
    kind: String,
    code: String,
    #[serde(rename = "type")]
    kind_type: String,
    date: String,
    #[serde(rename = "customerName", skip_serializing_if = "String::is_empty")]
    customer_name: String,
    #[serde(rename = "productName")]
    product_name: String,
    #[serde(rename = "fromTouchBps")]
    from_touch_bps: i64,
    #[serde(rename = "toTouchBps")]
    to_touch_bps: i64,
}

/// LinePatch is one sold line a touch migration moves.
struct LinePatch {
    product_id: String,
    net_mg: i64,
    rack_id: String,
    old_touch: i64,
    new_touch: i64,
}

/// TouchPlan is what a touch migration does to one sale: the sale before and after, and the lines it moves.
pub struct TouchPlan {
    before: Record,
    after: Record,
    patches: Vec<LinePatch>,
}

/// prepare_touch_migration updates posted stock-out sales and retail bills when a stock-in invoice changes a product's
/// purchase touch or in-store stock touch (old → new). pre_unpost runs before the edited purchase invoice is unposted,
/// and post_repost after it is posted again, so sales take their stock from the new touch safely.
pub async fn prepare_touch_migration(a: &A, c: &Ctx, before: &Record, in_lines: &[Line]) -> Result<(Vec<AffectedTouchDoc>, Vec<TouchPlan>, BTreeMap<String, String>), E> {
    let none = || Ok((Vec::new(), Vec::new(), BTreeMap::new()));
    if invoice_sign(type_of(&before.kind_type)) >= 0 {
        return none();
    }
    let tid = c.tenant();
    let s = settings_for(a, tid).await?;
    if is_imitation(&s, before.metal.as_str()) {
        return none();
    }
    // Match positional occurrences of each product between old and new lines to detect touch renames.
    let mut old_by: BTreeMap<&str, Vec<&Line>> = BTreeMap::new();
    let mut new_by: BTreeMap<&str, Vec<&Line>> = BTreeMap::new();
    for l in before.lines.iter().filter(|l| !l.product_id.is_empty()) {
        old_by.entry(l.product_id.as_str()).or_default().push(l);
    }
    for l in in_lines.iter().filter(|l| !l.product_id.is_empty()) {
        new_by.entry(l.product_id.as_str()).or_default().push(l);
    }
    let mut moves: Vec<(String, i64, i64)> = Vec::new();
    let mut need: BTreeMap<(String, i64), i64> = BTreeMap::new();
    for (pid, olds) in &old_by {
        let news = new_by.get(pid).cloned().unwrap_or_default();
        for (i, ol) in olds.iter().enumerate() {
            if i >= news.len() {
                break;
            }
            let (ot, nt) = (ol.stock_touch(), news[i].stock_touch());
            if ot > 0 && nt > 0 && ot != nt {
                let k = (pid.to_string(), ot, nt);
                if !moves.contains(&k) {
                    moves.push(k);
                }
                let net = ol.in_stock(if ol.net_weight_mg == 0 { ol.weight_mg } else { ol.net_weight_mg }, false);
                *need.entry((pid.to_string(), ot)).or_default() += net;
            }
        }
    }
    if moves.is_empty() {
        return none();
    }
    let pids: Vec<String> = {
        let mut v: Vec<String> = moves.iter().map(|m| m.0.clone()).collect();
        v.sort();
        v.dedup();
        v
    };
    let prods = super::store::records_by_id(a, tid, "products", &pids).await?;
    let names: BTreeMap<String, String> = prods.iter().map(|(k, p)| (k.clone(), p.name.clone())).collect();
    // Inspect posted stock-out invoices and retail bills of this metal.
    let metal = before.metal.bson();
    let mut candidates = find_records(
        a,
        "invoices",
        doc! {"tid": tid, "c": metal, "is_delete": {"$ne": true}, "status": {"$ne": "draft"}, "type": {"$in": ["", "sales", "purchase_return", "retail"]}, "lines.pro_id": {"$in": &pids}},
        FindOpts::new(),
    )
    .await?;
    candidates.extend(find_records(a, "retail", doc! {"tid": tid, "c": metal, "is_delete": {"$ne": true}, "lines.pro_id": {"$in": &pids}}, FindOpts::new()).await?);
    candidates.sort_by(|x, y| x.date.cmp(&y.date).then(x.created_at.ms().cmp(&y.created_at.ms())));
    with_names(a, &mut candidates).await;
    let mut affected = Vec::new();
    let mut plans: Vec<TouchPlan> = Vec::new();
    for (pid, old_touch, new_touch) in &moves {
        let budget = need.get(&(pid.clone(), *old_touch)).copied().unwrap_or(0);
        // Prefer bills on or after the purchase date; include earlier bills only if stock at the old touch is still short.
        let cur_old = prods.get(pid).map(|p| super::ledger::stock_at(p, *old_touch).weight_mg).unwrap_or(0);
        let short = (budget - cur_old).max(0);
        let (mut on_after, mut earlier) = (Vec::new(), Vec::new());
        for (ci, cand) in candidates.iter().enumerate() {
            if !cand.lines.iter().any(|l| l.product_id == *pid && l.stock_touch() == *old_touch) {
                continue;
            }
            if cand.date >= before.date {
                on_after.push(ci);
            } else {
                earlier.push(ci);
            }
        }
        earlier.reverse();
        on_after.extend(earlier);
        let mut migrated = 0i64;
        for ci in on_after {
            let early = candidates[ci].date < before.date;
            if early && migrated >= short {
                continue;
            }
            if !early && budget > 0 && migrated >= budget && migrated >= short {
                break;
            }
            let d = &candidates[ci];
            let pi = match plans.iter().position(|p| p.before.kind == d.kind && p.before.id == d.id) {
                Some(i) => i,
                None => {
                    plans.push(TouchPlan { before: d.clone(), after: d.clone(), patches: Vec::new() });
                    plans.len() - 1
                }
            };
            let dp = &mut plans[pi];
            let mut line_wt = 0;
            for l in dp.after.lines.iter_mut() {
                if l.product_id == *pid && l.stock_touch() == *old_touch {
                    let net = l.in_stock(if l.net_weight_mg == 0 { l.weight_mg } else { l.net_weight_mg }, true);
                    l.stock_touch_bps = if l.touch_bps == *new_touch { 0 } else { *new_touch };
                    dp.patches.push(LinePatch { product_id: pid.clone(), net_mg: net, rack_id: l.rack_id.clone(), old_touch: *old_touch, new_touch: *new_touch });
                    line_wt += net;
                }
            }
            if line_wt > 0 {
                migrated += line_wt;
                affected.push(AffectedTouchDoc {
                    id: d.id.clone(),
                    kind: d.kind.clone(),
                    code: d.code.clone(),
                    kind_type: type_of(&d.kind_type).into(),
                    date: d.date.clone(),
                    customer_name: d.customer_name.clone(),
                    product_name: names.get(pid).cloned().unwrap_or_default(),
                    from_touch_bps: *old_touch,
                    to_touch_bps: *new_touch,
                });
            }
        }
    }
    Ok((affected, plans, names))
}

/// touch_pre_unpost puts the moved sales' weight back at the old touch, and on their racks, before the purchase that
/// gave it is unposted.
async fn touch_pre_unpost(a: &A, c: &Ctx, plans: &[TouchPlan]) -> Result<(), E> {
    let tid = c.tenant();
    for dp in plans {
        for lp in &dp.patches {
            super::ledger::move_stock(a, tid, &lp.product_id, lp.old_touch, lp.net_mg, 0).await?;
            if !lp.rack_id.is_empty() {
                if let Ok(rack) = get_record(a, tid, "racks", &lp.rack_id).await {
                    if !rack.is_delete {
                        let _ = super::ledger::move_rack(a, c, &lp.rack_id, &lp.product_id, lp.old_touch, lp.net_mg, 0, &format!("{} purity shift reversal", dp.before.code)).await;
                    }
                }
            }
        }
    }
    Ok(())
}

/// touch_post_repost takes the moved sales' weight from the new touch once the purchase is posted again, and saves
/// the sales with their new in-store touch.
async fn touch_post_repost(a: &A, c: &Ctx, plans: Vec<TouchPlan>, from: &Record, names: &BTreeMap<String, String>) -> Result<Vec<Record>, E> {
    let tid = c.tenant();
    let at = now();
    let mut out = Vec::new();
    for mut dp in plans {
        for lp in &dp.patches {
            if !super::ledger::move_stock(a, tid, &lp.product_id, lp.new_touch, -lp.net_mg, 0).await? {
                return Err(biz(format!("Insufficient stock for {}{} when updating {}", names.get(&lp.product_id).cloned().unwrap_or_default(), crate::commodities::metals::touch_at(lp.new_touch), dp.before.code)));
            }
            let shifted = format!("{} purity shifted", dp.before.code);
            if !lp.rack_id.is_empty() {
                if let Ok(rack) = get_record(a, tid, "racks", &lp.rack_id).await {
                    let held = super::ledger::held_on(&rack, &lp.product_id, lp.new_touch);
                    let take = lp.net_mg.min(held.weight_mg);
                    if !rack.is_delete && held.weight_mg > 0 && take > 0 {
                        let _ = super::ledger::move_rack(a, c, &lp.rack_id, &lp.product_id, lp.new_touch, -take, 0, &shifted).await;
                    }
                }
            }
            if let Ok(p) = get_record(a, tid, "products", &lp.product_id).await {
                let _ = super::ledger::trim_racks(a, c, &p, lp.new_touch, &shifted).await;
            }
        }
        dp.after.updated_at = at;
        save_record(a, &dp.after).await?;
        ch(a, c, "updated in-store purity", &dp.after.kind, &dp.after.id, &format!("{} · from {}", dp.after.code, from.code), Some(&dp.before), Some(&dp.after)).await?;
        out.push(dp.after);
    }
    Ok(out)
}

/// update_record: PATCH /records/:kind/:id changes a record; a posted one is reversed and posted again, in one
/// transaction.
pub async fn update_record(a: A, c: Ctx) -> Res {
    let kind = c.param("kind").to_string();
    if prefix_of(&kind).is_none() {
        return Err(fail(404, "Unknown module"));
    }
    require_write(&c, &kind)?;
    let input: Record = c.bind("Invalid update")?;
    let raw: Value = c.json().unwrap_or(Value::Null);
    let _lock = a.lock_record(c.param("id")).await;
    // blocked holds the bills a refused touch change is already on, for the 409 reply.
    let blocked = parking_lot::Mutex::new(Vec::new());
    let (ar, cr, inr, rawr, blockedr) = (&a, &c, &input, &raw, &blocked);
    let done = audit::tx(&a, || async move {
        let (a, c) = (ar, cr);
        let tid = c.tenant();
        let kind = c.param("kind");
        let mut input = inr.clone();
        let mut extra: Vec<Record> = Vec::new();
        let mut affected: Vec<AffectedTouchDoc> = Vec::new();
        let (mut reached, mut sent, mut relinked) = (crate::mdl::Company::default(), 0i64, false);
        let mut r = get_record(a, tid, kind, c.param("id")).await?;
        let before = r.clone();
        let was_to = r.aes_to.clone();
        aes_locked(&r)?;
        (input.name, input.business_name, input.category) = (title_words(&input.name), title_words(&input.business_name), title_words(&input.category));
        // A record keeps its date unless a new one is sent.
        if input.date.is_empty() {
            input.date = r.date.clone();
        }
        match kind {
            "customers" => {
                (r.name, r.business_name, r.email, r.phones, r.address, r.city, r.state, r.gstin, r.notes) = (
                    input.name.clone(),
                    input.business_name.clone(),
                    input.email.trim().to_lowercase(),
                    clean_list(&input.phones),
                    input.address.clone(),
                    title_words(&input.city),
                    title_words(&input.state),
                    input.gstin.trim().to_uppercase(),
                    input.notes.clone(),
                );
                // A corrected opening balance shifts the closing balance by the same difference, metal by metal; an
                // imitation metal holds no fine. An edit without amounts per metal keeps them.
                let s = settings_for(a, tid).await?;
                input.kind = kind.into();
                let _ = purity_rules(&s, &mut input);
                if !raw_has(rawr, "openingAmounts") {
                    input.opening_amounts = r.opening_amounts.clone();
                }
                input.opening_amounts = non_zero(&input.opening_amounts);
                let keys: Vec<String> = join_keys(&r.opening_amounts, &input.opening_amounts).into_iter().cloned().collect();
                for m in keys {
                    let d = input.opening_amounts.get(&m).copied().unwrap_or(0) - r.opening_amounts.get(&m).copied().unwrap_or(0);
                    if d != 0 {
                        r.add_closing_amount(&m, d);
                    }
                }
                r.closing_amounts = non_zero(&r.closing_amounts);
                input.opening_paise = sum_amounts(&input.opening_amounts);
                r.closing_paise += input.opening_paise - r.opening_paise;
                r.closing_fine_gold_mg += input.opening_fine_gold_mg - r.opening_fine_gold_mg;
                r.closing_fine_silver_mg += input.opening_fine_silver_mg - r.opening_fine_silver_mg;
                let keys: Vec<String> = join_keys(&r.opening_fine, &input.opening_fine).into_iter().cloned().collect();
                for m in keys {
                    let d = input.opening_fine.get(&m).copied().unwrap_or(0) - r.opening_fine.get(&m).copied().unwrap_or(0);
                    r.add_closing_fine(&m, d);
                }
                (r.opening_fine_gold_mg, r.opening_fine_silver_mg, r.opening_paise, r.credit_limit_paise, r.debit_limit_paise, r.opening_fine, r.opening_amounts) = (
                    input.opening_fine_gold_mg,
                    input.opening_fine_silver_mg,
                    input.opening_paise,
                    input.credit_limit_paise,
                    input.debit_limit_paise,
                    input.opening_fine.clone(),
                    input.opening_amounts.clone(),
                );
                // Who they are to the business (customer, vendor or both; both is kept as blank, as a new one's is). An edit
                // without it, from a page older than the choice, keeps it.
                if raw_has(rawr, "partyType") {
                    if !PARTY_TYPES.contains(&input.party_type.as_str()) {
                        return Err(biz("Choose customer, vendor or both"));
                    }
                    r.party_type = if input.party_type == "both" { String::new() } else { input.party_type.clone() };
                }
                // Fine limits are per metal: an edit without them keeps them; the form sends every metal's.
                if raw_has(rawr, "creditFineMg") {
                    r.credit_fine_mg = non_zero(&input.credit_fine_mg);
                }
                if raw_has(rawr, "debitFineMg") {
                    r.debit_fine_mg = non_zero(&input.debit_fine_mg);
                }
                // Find confirms a company; an edit without it leaves the answer given on the AES page.
                r.username = input.username.trim().to_lowercase();
                // A blank answer that is sent takes it back: the form's "Not this business".
                if !input.aes_ok.is_empty() || raw_has(rawr, "aesOk") {
                    r.aes_ok = input.aes_ok.clone();
                }
                relinked = r.username != before.username || r.gstin != before.gstin || r.aes_ok != before.aes_ok;
                // Who the customer is on AES decides who reads all their bills, so it takes the right to change invoices.
                if relinked && !can_write(&c.actor().role, "invoices") {
                    if r.username != before.username || r.aes_ok != before.aes_ok {
                        return Err(biz("The customer's AnnexOne account decides who reads their bills; someone who may change invoices can set it"));
                    }
                    relinked = false;
                }
                if relinked {
                    let (to, n, _) = share_customer(a, tid, &r).await?;
                    (reached, sent) = (to, n);
                }
            }
            "wages" => {
                commission_fixed(&r)?;
                // The old entry is reversed and the corrected one posted, in this one transaction.
                post_work(a, c, &r, -1).await?;
                work_stock(a, c, &r, -1).await?;
                let employee = get_record(a, tid, "employees", &input.customer_id).await.map_err(|_| biz("Select an employee from this company"))?;
                same_book(a, tid, &employee, &r.metal).await?;
                (r.customer_id, r.customer_name, r.date, r.notes) = (employee.id, employee.name, input.date.clone(), input.notes.clone());
                (r.amount_paise, r.method, r.fine_mg, r.weight_mg, r.rate_paise) = (input.amount_paise, input.method.clone(), input.fine_mg, input.weight_mg, input.rate_paise);
                price_wage(&mut r)?;
                check_metal(a, tid, &mut r).await?;
                r.balance = Some(post_work(a, c, &r, 1).await?);
            }
            "products" => {
                // Metal never changes here. Stock changes only as moves with a reason, so a sale made while the form
                // was open stays counted.
                valid_images(a, c, &input.images, &before.images).await?;
                if !input.stock_moves.is_empty() && (input.stock_reason.trim().len() < 3 || input.stock_reason.len() > 500) {
                    return Err(biz("Enter a reason of at least 3 characters for the stock change"));
                }
                // Each is a change of its own in stock, on racks and in the history: no more than a product has purities.
                if input.stock_moves.len() > 100 {
                    return Err(biz("Change up to 100 purities at once"));
                }
                let s = settings_for(a, tid).await?;
                let imitation = is_imitation(&s, r.metal.as_str());
                for m in &input.stock_moves {
                    let pcs = if imitation { m.pieces } else { 0 };
                    if !valid_touch(imitation, m.touch_bps) || (m.weight_mg == 0 && pcs == 0) || past(m.weight_mg, MAX_WEIGHT) || past(pcs, 1_000_000) {
                        return Err(biz(if imitation { "Each stock change needs a weight or pieces" } else { "Each stock change needs a purity of 0.01–100% and a weight" }));
                    }
                    r = change_stock(a, c, r, m.touch_bps, m.weight_mg, pcs, &input.stock_reason).await?;
                }
                input.category = pick_category(a, tid, &input.category).await?;
                (r.name, r.category, r.hsn, r.tax_bps, r.qr_code, r.notes, r.images, r.phones) =
                    (input.name.clone(), input.category.clone(), input.hsn.clone(), input.tax_bps, input.qr_code.trim().to_string(), input.notes.clone(), input.images.clone(), clean_list(&input.phones));
                r.tax_by_price = input.tax_by_price;
                (r.sale_rate_paise, r.purchase_rate_paise, r.sale_wastage_bps, r.purchase_wastage_bps, r.min_stock_mg) =
                    (input.sale_rate_paise, input.purchase_rate_paise, input.sale_wastage_bps, input.purchase_wastage_bps, input.min_stock_mg);
                // Its own auto-remove weight (productclear.rs); 0 uses Settings' default.
                r.clear_mg = input.clear_mg.clamp(0, MAX_WEIGHT);
                r.sell = clean_sell(a, c, input.sell.clone(), before.sell.as_ref()).await?;
                r.retail = clean_retail_price(input.retail.clone())?;
                r.range_type = clean_range_type(&input.range_type);
                r.weight_ranges = clean_weight_ranges(&input.weight_ranges)?;
                // Stock groups and the product's own group stay as stored: range groups replaced them both.
                if r.qr_code.is_empty() {
                    r.qr_code = r.code.clone();
                }
                purity_rules(&s, &mut r)?;
            }
            "payments" => {
                // The old payment is reversed and the corrected one posted, in this one transaction.
                if let Some(m) = unpost_payment(a, c, &r).await? {
                    extra.push(m);
                }
                let customer = get_record(a, tid, "customers", &input.customer_id).await.map_err(|_| biz("Select a customer from this company"))?;
                same_book(a, tid, &customer, &r.metal).await?;
                (r.customer_id, r.customer_name, r.direction, r.parts, r.cash, r.return_paise) = (customer.id, customer.name, input.direction.clone(), input.parts.clone(), input.cash.clone(), input.return_paise);
                (r.amount_paise, r.method, r.fine_mg, r.cut_fine_mg, r.rate_paise, r.invoice_id, r.date, r.notes) =
                    (input.amount_paise, input.method.clone(), input.fine_mg, input.cut_fine_mg, input.rate_paise, input.invoice_id.clone(), input.date.clone(), input.notes.clone());
                if let Some(m) = post_payment(a, c, &mut r).await? {
                    extra.push(m);
                }
                share_invoice(a, tid, &mut r).await?;
            }
            "retail" => {
                if !r.pays.is_empty() {
                    return Err(biz(format!("Payments are taken on {}: take them back first to change the bill", r.code)));
                }
                unpost_invoice(a, c, &r).await?;
                input.kind_type = "retail".into();
                clean_retail(&mut input)?;
                (r.name, r.business_name, r.phones, r.city, r.lines, r.date, r.notes, r.discount_paise) =
                    (input.name.clone(), input.business_name.clone(), input.phones.clone(), input.city.clone(), input.lines.clone(), input.date.clone(), input.notes.clone(), input.discount_paise);
                (r.affiliate_id, r.affiliate_bps) = (input.affiliate_id.clone(), input.affiliate_bps);
                clean_tests(a, c, &mut r, None).await?;
                price_lines(a, tid, &mut r).await?;
                price_affiliate(a, c, &mut r, Some(&before)).await?;
                post_invoice(a, c, &r).await?;
            }
            "invoices" | "estimates" => {
                // An issued invoice is reversed (stock and balance) and the corrected one posted again.
                let posted = kind == "invoices" && r.status != "draft";
                let mut plans = Vec::new();
                let mut names = BTreeMap::new();
                if posted {
                    let (aff, p, n) = prepare_touch_migration(a, c, &r, &input.lines).await?;
                    // v1.67: a confirmed purchase whose stock at a touch is already on later bills keeps that touch: the
                    // change is refused and those bills are listed (affectedInvoices), instead of rewriting them. A
                    // Pending one changes freely.
                    if !aff.is_empty() {
                        let words = format!("The stock of {} at that purity is already on {} bill(s), so its purity cannot change", r.code, aff.len());
                        *blockedr.lock() = aff;
                        return Err(biz(words));
                    }
                    (affected, plans, names) = (aff, p, n);
                    if !plans.is_empty() {
                        touch_pre_unpost(a, c, &plans).await?;
                    }
                    unpost_invoice(a, c, &r).await?;
                }
                let customer = get_record(a, tid, "customers", &input.customer_id).await.map_err(|_| biz("Select a customer from this company"))?;
                same_book(a, tid, &customer, &r.metal).await?;
                let t = type_of(&input.kind_type).to_string();
                if invoice_sign(&t) == 0 || (kind == "estimates" && t == "retail") {
                    return Err(biz("Choose sales, purchase, sales return or purchase return"));
                }
                (r.kind_type, r.no_tax) = (t, input.no_tax);
                r.discount_paise = if kind == "invoices" { input.discount_paise } else { 0 };
                (r.affiliate_id, r.affiliate_bps) = (input.affiliate_id.clone(), input.affiliate_bps);
                (r.name, r.customer_id, r.customer_name, r.lines, r.date, r.due_date, r.notes) =
                    (input.name.clone(), customer.id, customer.name, input.lines.clone(), input.date.clone(), input.due_date.clone(), input.notes.clone());
                // A Pending invoice saved as Pending again stays unposted; saved without it, it is confirmed and posts.
                let held = kind == "invoices" && r.status == "draft" && input.status == "draft";
                if kind == "invoices" && r.status == "draft" && !held {
                    r.status = "issued".into();
                }
                r.after_touch = held && input.after_touch;
                clean_tests(a, c, &mut r, Some((&before, &input.rev))).await?;
                price_lines(a, tid, &mut r).await?;
                price_affiliate(a, c, &mut r, Some(&before)).await?;
                if kind == "invoices" && !held {
                    r.balance = post_invoice(a, c, &r).await?;
                    if !plans.is_empty() {
                        extra.extend(touch_post_repost(a, c, plans, &r, &names).await?);
                    }
                    share_invoice(a, tid, &mut r).await?;
                }
            }
            // The older modules answer the other kinds' changes (records_ext.rs, workforce.rs).
            _ => return Err(fail_e(405, "Method not allowed")),
        }
        validate_record(&r)?;
        r.updated_at = now();
        save_record(a, &r).await?;
        extra.extend(sync_commission(a, c, &r, true).await?);
        ch(a, c, &format!("updated {kind}"), kind, &r.id, &r.code, Some(&before), Some(&r)).await?;
        Ok::<_, E>((r, extra, affected, reached, sent, was_to, relinked))
    })
    .await;
    let (saved, extra, affected, reached, sent, was_to, relinked) = match done {
        Ok(v) => v,
        Err(e) => {
            let blocked = blocked.into_inner();
            if !blocked.is_empty() {
                return super::web::reply(409, &json!({"error": e.to_string(), "affectedInvoices": blocked}));
            }
            return Err(e.into());
        }
    };
    a.hot.names.forget(&format!("{kind}|{}|{}", c.tenant(), saved.id));
    let mut all = extra;
    all.push(saved.clone());
    index_records(&a, &all);
    emit_shared(&a, &was_to, &saved);
    emit_delivered(&a, c.tenant(), &reached.id, sent);
    if relinked {
        let (a2, r2) = (a.clone(), saved.clone());
        spawn("customer check", async move { ask_customer(&a2, &r2).await });
    }
    let message = format!("{} {} updated", label_of(&saved), saved.code);
    let shown = super::rowjson::seen(&c.actor().role, &kind, &named(&a, saved).await);
    if !affected.is_empty() {
        return super::web::reply(200, &json!({"message": message, "data": shown, "affectedInvoices": affected}));
    }
    ok(200, &message, &shown)
}

/// fail_e is an HTTP error with words, as a business error's E.
fn fail_e(status: u16, words: &str) -> E {
    E::Http(status, words.into())
}

/// BulkEdit is one change for many products or racks: fields left out stay as they are on each.
#[derive(serde::Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct BulkEdit {
    ids: Vec<String>,
    category: Option<String>,
    /// the product or rack group; blank takes them out of their group
    group: Option<String>,
    hsn: Option<String>,
    tax_bps: Option<i64>,
    sale_rate_paise: Option<i64>,
    purchase_rate_paise: Option<i64>,
    sale_wastage_bps: Option<i64>,
    purchase_wastage_bps: Option<i64>,
    min_stock_mg: Option<i64>,
    // Statistics' own rates and wastages, for its profit only.
    profit_sale_rate_paise: Option<i64>,
    profit_purchase_rate_paise: Option<i64>,
    profit_sale_wastage_bps: Option<i64>,
    profit_purchase_wastage_bps: Option<i64>,
    // Change catalog: whether the products are public (on every shopping link's site).
    public: Option<bool>,
}

impl BulkEdit {
    /// apply changes one product or rack.
    fn apply(&self, r: &mut Record) {
        for (to, from) in [
            (&mut r.tax_bps, self.tax_bps),
            (&mut r.sale_rate_paise, self.sale_rate_paise),
            (&mut r.purchase_rate_paise, self.purchase_rate_paise),
            (&mut r.sale_wastage_bps, self.sale_wastage_bps),
            (&mut r.purchase_wastage_bps, self.purchase_wastage_bps),
            (&mut r.min_stock_mg, self.min_stock_mg),
            (&mut r.profit_sale_rate_paise, self.profit_sale_rate_paise),
            (&mut r.profit_purchase_rate_paise, self.profit_purchase_rate_paise),
            (&mut r.profit_sale_wastage_bps, self.profit_sale_wastage_bps),
            (&mut r.profit_purchase_wastage_bps, self.profit_purchase_wastage_bps),
        ] {
            if let Some(v) = from {
                *to = v;
            }
        }
        if let Some(c) = &self.category {
            r.category = c.clone(); // bulk_update put it in the list's spelling
        }
        if let Some(g) = &self.group {
            r.group = group_path(g);
        }
        if let Some(h) = &self.hsn {
            r.hsn = h.trim().into();
        }
        if let Some(p) = self.public {
            r.sell.get_or_insert_with(Default::default).no_links = !p;
        }
    }
}

/// bulk_update: PATCH /records/:kind applies one edit to many products or racks in one transaction: if any refuses
/// it, none change.
pub async fn bulk_update(a: A, c: Ctx) -> Res {
    let kind = c.param("kind").to_string();
    if kind != "products" && kind != "racks" {
        return Err(fail(404, "Unknown module"));
    }
    require_write(&c, &kind)?;
    let mut input: BulkEdit = c.bind("Invalid update")?;
    if kind == "racks" {
        // a rack takes only its group
        input = BulkEdit { ids: input.ids, group: input.group, ..Default::default() };
    } else if input.group.is_some() {
        // products are grouped in range groups now (Products → Range groups)
        return Err(fail(400, "Products are grouped under Products → Range groups"));
    } else if let Some(cat) = &input.category {
        // a new category for them all is the list's spelling, or joins it; blank clears it
        input.category = Some(pick_category(&a, c.tenant(), cat).await?);
    }
    input.ids.sort();
    input.ids.dedup();
    // 1,000 keeps one transaction inside the request timeout; batch the calls if a company lists more.
    if input.ids.is_empty() || input.ids.len() > 1000 {
        return Err(fail(422, format!("Choose between 1 and 1,000 {kind}")));
    }
    let one = singular(&kind).to_lowercase();
    let (ar, cr, inr, kr, oner) = (&a, &c, &input, &kind, &one);
    let mut saved = audit::tx(&a, || async move {
        let (a, c) = (ar, cr);
        let tid = c.tenant();
        let rows = find_records(a, kr, doc! {"_id": {"$in": &inr.ids}, "tid": tid, "is_delete": {"$ne": true}}, FindOpts::new()).await?;
        if rows.len() != inr.ids.len() {
            return Err(biz(format!("A selected {oner} is unavailable; reload and try again")));
        }
        let s = settings_for(a, tid).await?;
        let mut saved = Vec::with_capacity(rows.len());
        for before in rows {
            let mut r = before.clone();
            inr.apply(&mut r);
            if let Err(e) = purity_rules(&s, &mut r).and_then(|_| validate_record(&r)) {
                return Err(biz(format!("{}: {e}", r.name)));
            }
            r.updated_at = now();
            save_record(a, &r).await?;
            ch(a, c, &format!("updated {kr}"), kr, &r.id, &r.code, Some(&before), Some(&r)).await?;
            saved.push(r);
        }
        Ok::<_, E>(saved)
    })
    .await?;
    for s in &saved {
        a.hot.names.forget(&format!("{kind}|{}|{}", s.tenant_id, s.id));
    }
    index_records(&a, &saved);
    with_names(&a, &mut saved).await;
    ok(200, &format!("{} {one}{} updated", saved.len(), if saved.len() == 1 { "" } else { "s" }), &super::rowjson::seen(&c.actor().role, &kind, &saved))
}

/// archive_record: DELETE /records/:kind/:id deletes a record (softly: it stays in the log and its history); what it
/// posted is reversed first.
pub async fn archive_record(a: A, c: Ctx) -> Res {
    let kind = c.param("kind").to_string();
    if prefix_of(&kind).is_none() {
        return Err(fail(404, "Unknown module"));
    }
    require_write(&c, &kind)?;
    let _lock = a.lock_record(c.param("id")).await;
    let (ar, cr) = (&a, &c);
    let (deleted, extra, message, seller) = audit::tx(&a, || async move {
        let (a, c) = (ar, cr);
        let tid = c.tenant();
        let kind = c.param("kind");
        let mut extra: Vec<Record> = Vec::new();
        let mut message = "";
        let mut r = get_record(a, tid, kind, c.param("id")).await?;
        if !can_soft_delete(&r) {
            if is_self_employee(&r) {
                return Err(biz("Self (Company) is a built-in default employee and cannot be deleted"));
            }
            return Err(biz("This metal stock entry was made by a fine payment; delete or edit the payment instead"));
        }
        aes_locked(&r)?;
        // Posted records are reversed first: an issued invoice's stock and balance, a payment's balance, invoice and
        // metal stock.
        match kind {
            "retail" => {
                if !r.pays.is_empty() {
                    return Err(biz(format!("Payments are taken on {}: take them back first", r.code)));
                }
                unpost_invoice(a, c, &r).await?;
                message = ". Its stock is back.";
            }
            "invoices" if r.status != "draft" => {
                unpost_invoice(a, c, &r).await?;
                // The estimate or order it came from can be invoiced again; the order's reminder opens again.
                let orders = find_records(a, "orders", doc! {"tid": tid, "conv_id": &r.id}, FindOpts::new()).await?;
                for (source, status) in [("estimates", "draft"), ("orders", "ready")] {
                    col(a, source).update_one(doc! {"tid": tid, "conv_id": &r.id, "is_delete": {"$ne": true}}, doc! {"$set": {"status": status}, "$unset": {"conv_id": ""}}).await?;
                }
                for mut o in orders {
                    (o.status, o.converted_id) = ("ready".into(), String::new());
                    crate::general::records_ext::sync_order_reminder(&a.old, tid, &crate::m::to_doc(&o)).await;
                }
                message = ". Its stock and the party balance are reversed.";
            }
            "payments" => {
                if let Some(m) = unpost_payment(a, c, &r).await? {
                    extra.push(m);
                }
                message = ". Everything it posted (balance, invoice, metal stock) is reversed.";
            }
            "wages" => {
                commission_fixed(&r)?;
                post_work(a, c, &r, -1).await?;
                message = ". The employee and customer balances are reversed.";
            }
            "invoices" | "customers" | "products" | "estimates" => {}
            // The older modules answer the other kinds' deletes (records_ext.rs, workforce.rs).
            _ => return Err(fail_e(405, "Method not allowed")),
        }
        if kind == "customers" || kind == "products" {
            // What may point at it, each by an index: a party (cus_id) from any kind of record, a product from the
            // lines of bills, estimates and orders (the only kinds that keep lines) and from racks. One match is enough.
            let mut uses: Vec<(&str, Document)> = Vec::new();
            if kind == "products" {
                for d in LINE_KINDS {
                    uses.push((d, doc! {"lines.pro_id": &r.id}));
                }
                uses.push(("racks", doc! {"r_items.pro_id": &r.id}));
            } else {
                // only documents that can hold a customer's ID or process steps
                for d in ["invoices", "estimates", "orders", "payments"] {
                    uses.push((d, doc! {"cus_id": &r.id}));
                }
                uses.push(("products", doc! {"$or": [{"cus_id": &r.id}, {"prc.cus_id": &r.id}]}));
                uses.push(("works", doc! {"prc_cus": &r.id}));
            }
            let base = doc! {"tid": tid, "is_delete": {"$ne": true}};
            let checks = uses.iter().map(|(k, used)| {
                let filter = merge(&base, used.clone());
                async move { (*k, col(a, k).find(filter, FindOpts::new().projection(doc! {"code": 1, "name": 1}).limit(3)).await) }
            });
            for (k, found) in futures::future::join_all(checks).await {
                let refs = found?;
                if refs.is_empty() {
                    continue;
                }
                let names: Vec<String> = refs
                    .iter()
                    .filter_map(|d| {
                        let code = d.get_str("code").unwrap_or_default();
                        let name = d.get_str("name").unwrap_or_default();
                        if !code.is_empty() {
                            Some(code.to_string())
                        } else if !name.is_empty() {
                            Some(name.to_string())
                        } else {
                            None
                        }
                    })
                    .collect();
                let label = if r.name.is_empty() { r.code.clone() } else { r.name.clone() };
                let what = match singular(k) {
                    "" => k.to_string(),
                    s => format!("{}(s)", s.to_lowercase()),
                };
                let list = if names.is_empty() { String::new() } else { format!(" ({})", names.join(", ")) };
                return Err(biz(format!("Cannot delete {label} because it is still referenced in {what}{list}. Remove or update those records first.")));
            }
        }
        let before = r.clone();
        let (at, by) = (now(), c.actor().id.clone());
        (r.is_delete, r.deleted_at, r.deleted_by, r.updated_at) = (true, Some(at), by.clone(), at);
        col(a, kind).update_one(doc! {"_id": &r.id, "tid": tid}, doc! {"$set": {"is_delete": true, "d_at": at.bson(), "d_by": by, "u_at": at.bson()}}).await?;
        let seller = aes_converted(a, tid, &r, false).await?;
        // Its affiliate partner's commission goes with it (or, settled, is taken back by a new entry).
        if r.kind == "retail" || (r.kind == "invoices" && before.status != "draft") {
            extra.extend(sync_commission(a, c, &r, false).await?);
        }
        ch(a, c, &format!("deleted {kind}"), kind, &r.id, &format!("{} · soft deleted", r.code), Some(&before), Some(&r)).await?;
        Ok::<_, E>((r, extra, message, seller))
    })
    .await?;
    let t = if deleted.tenant_id.is_empty() { seller.clone() } else { deleted.tenant_id.clone() };
    a.hot.names.forget(&format!("{kind}|{t}|{}", deleted.id));
    a.hot.owners.forget(&format!("{kind}|_id|{}", deleted.id));
    let mut all = extra;
    all.push(deleted.clone());
    index_records(&a, &all);
    emit_shared(&a, &deleted.aes_to, &deleted);
    if !seller.is_empty() {
        super::live::changed(&a, &seller, "records", "");
    }
    super::web::done(200, &format!("{} {} deleted{message}", label_of(&deleted), deleted.code))
}

/// issue_invoice: POST /records/invoices/:id/issue posts a draft invoice saved by an earlier version.
pub async fn issue_invoice(a: A, c: Ctx) -> Res {
    if c.param("kind") != "invoices" {
        return Err(fail(404, "Unsupported action"));
    }
    require_write(&c, "invoices")?;
    issue(&a, &c, c.param("id")).await?;
    super::web::done(200, "Invoice issued. Stock and the customer balance are posted.")
}

/// issue confirms a Pending invoice: its stock and the party's balance post. The last answer of a purity place confirms an
/// invoice saved after touch with it too (commodities/touch.rs).
pub async fn issue(a: &A, c: &Ctx, id: &str) -> Result<(), E> {
    let (issued, commission) = audit::tx(a, || async move {
        let tid = c.tenant();
        let r = get_record(a, tid, "invoices", id).await?;
        if r.status != "draft" {
            return Err(biz("Only a draft invoice can be issued"));
        }
        // A touch left blank for a purity place must be known before anything posts at it.
        if !is_imitation(&settings_for(a, tid).await?, r.metal.as_str()) {
            if let Some(l) = r.lines.iter().find(|l| l.touch_bps < 1) {
                return Err(biz(format!("{} has no purity yet: enter what the purity place answered on the Purity Counter, or type a purity on the invoice", l.description)));
            }
        }
        let at = now();
        let res = col(a, "invoices").update_one(doc! {"_id": &r.id, "tid": tid, "status": "draft"}, doc! {"$set": {"status": "issued", "u_at": at.bson()}}).await?;
        if res.modified != 1 {
            return Err(biz("Only a draft invoice can be issued"));
        }
        let balance = post_invoice(a, c, &r).await?;
        let mut after = r.clone();
        (after.status, after.balance, after.updated_at, after.after_touch) = ("issued".into(), balance, at, false);
        share_invoice(a, tid, &mut after).await?;
        price_affiliate(a, c, &mut after, Some(&r)).await?;
        save_record(a, &after).await?;
        let commission = sync_commission(a, c, &after, true).await?;
        ch(a, c, "issued invoice", "invoices", &r.id, &format!("{} · stock and balance posted", r.code), Some(&r), Some(&after)).await?;
        Ok::<_, E>((after, commission))
    })
    .await?;
    index_records(a, &commission);
    emit_shared(a, "", &issued);
    Ok(())
}

/// store_on_rack: POST /records/invoices/:id/rack {lines, rackId} puts the chosen lines (their places on the bill) of a
/// purchase or a sales return on a temporary or normal rack. A Pending invoice only notes the rack: its touches, the
/// stock and the racks stay as they are until it is confirmed (post_invoice). On a confirmed one the stock the line
/// brought in moves to the rack at the touch it is stored at, off the rack it was on; the product's stock and the
/// supplier's balance stay the same, so a bill that is paid or partly sold can still move. What was sold, or sits on
/// another rack, does not move.
pub async fn store_on_rack(a: A, c: Ctx) -> Res {
    if c.param("kind") != "invoices" {
        return Err(fail(404, "Unsupported action"));
    }
    require_write(&c, "invoices")?;
    #[derive(serde::Deserialize, Default)]
    #[serde(rename_all = "camelCase", default)]
    struct In {
        lines: Vec<usize>,
        rack_id: String,
    }
    let mut input: In = c.bind("Invalid rack")?;
    input.lines.sort_unstable();
    input.lines.dedup();
    if input.lines.is_empty() || input.lines.len() > 100 || input.rack_id.is_empty() {
        return Err(fail(400, "Choose the products and the rack they go on"));
    }
    let _lock = a.lock_record(c.param("id")).await;
    let (ar, cr, inr) = (&a, &c, &input);
    let (saved, rack_name, put, left) = audit::tx(&a, || async move {
        let (a, c) = (ar, cr);
        let tid = c.tenant();
        let before = get_record(a, tid, "invoices", c.param("id")).await?;
        if invoice_sign(type_of(&before.kind_type)) >= 0 {
            return Err(biz("Only a purchase or a sales return puts its products on a rack"));
        }
        let rack = get_record(a, tid, "racks", &inr.rack_id).await.map_err(|_| biz("A selected rack is unavailable"))?;
        if rack.metal != before.metal {
            return Err(biz(format!("Rack {} holds {}, not {}", rack.name, rack.metal, before.metal)));
        }
        let s = settings_for(a, tid).await?;
        let imitation = is_imitation(&s, before.metal.as_str());
        let (by_weight, by_pieces) = rack_holds(&rack, imitation);
        let mut after = before.clone();
        let (mut put, mut left) = (0usize, Vec::<String>::new());
        for &i in &inr.lines {
            let Some(line) = before.lines.get(i) else {
                return Err(biz("The invoice changed meanwhile; open it again"));
            };
            // A line only typed, or whose product is gone, has no stock to place.
            let product = match line.product_id.as_str() {
                "" => None,
                id => get_record(a, tid, "products", id).await.ok(),
            };
            let Some(product) = product else {
                left.push(line.description.clone());
                continue;
            };
            if line.rack_id == rack.id {
                continue;
            }
            if before.status != "draft" {
                let touch = line.stock_touch();
                let detail = format!("{} · {} to rack {}", before.code, product.code, rack.name);
                let net = line.in_stock(if line.net_weight_mg == 0 && !imitation { line.weight_mg } else { line.net_weight_mg }, false);
                let (mut wt, mut pcs) = (net, line.pieces);
                // What is still on the rack it was on comes off that one.
                let mut off = None;
                if !line.rack_id.is_empty() {
                    if let Ok(old) = get_record(a, tid, "racks", &line.rack_id).await {
                        let (old_weight, old_pieces) = rack_holds(&old, imitation);
                        let held = held_on(&old, &product.id, touch);
                        if old_weight {
                            wt = wt.min(held.weight_mg);
                        }
                        if old_pieces {
                            pcs = pcs.min(held.pieces);
                        }
                        off = Some((old.id, if old_weight { wt } else { 0 }, if old_pieces { pcs } else { 0 }));
                    }
                }
                let (off_wt, off_pcs) = off.as_ref().map_or((0, 0), |o| (o.1, o.2));
                // Racks never hold more than the stock: only what no other rack holds can go on this one. A precious
                // metal's pieces are the rack's own count, not stock, so they have no such bound.
                let (_, racked) = rack_lines(a, tid, &product.id, touch).await?;
                let stock = stock_at(&product, touch);
                wt = if by_weight { wt.min(stock.weight_mg - racked.weight_mg + off_wt).max(0) } else { 0 };
                pcs = if !by_pieces {
                    0
                } else if imitation {
                    pcs.min(stock.pieces - racked.pieces + off_pcs).max(0)
                } else {
                    pcs
                };
                // Nothing left to place, so the line stays where it is. A precious metal's rack that counts weight takes
                // no pieces of a line whose weight is gone.
                if (wt == 0 && pcs == 0) || (wt == 0 && by_weight && !imitation) {
                    left.push(product.name.clone());
                    continue;
                }
                if let Some((old, w, p)) = &off {
                    if *w > 0 || *p > 0 {
                        move_rack(a, c, old, &product.id, touch, -w, -p, &detail).await?;
                    }
                }
                move_rack(a, c, &rack.id, &product.id, touch, wt, pcs, &detail).await?;
            }
            after.lines[i].rack_id = rack.id.clone();
            put += 1;
        }
        if put == 0 {
            return Err(biz(if left.is_empty() {
                format!("Those products are already on {}", rack.name)
            } else {
                format!("Nothing to put on {}: {} was sold, is on another rack or is not in your products", rack.name, left.join(", "))
            }));
        }
        after.updated_at = now();
        col(a, "invoices").update_one(doc! {"_id": &after.id, "tid": tid}, doc! {"$set": {"lines": crate::m::to_bson(&after.lines), "u_at": after.updated_at.bson()}}).await?;
        ch(a, c, "put on a rack", "invoices", &after.id, &format!("{} · {put} to rack {}", after.code, rack.name), Some(&before), Some(&after)).await?;
        Ok::<_, E>((after, rack.name, put, left))
    })
    .await?;
    let noun = if put == 1 { "product" } else { "products" };
    let mut message = if saved.status == "draft" {
        format!("{put} {noun} will go on {rack_name} when {} is confirmed", saved.code)
    } else {
        format!("{put} {noun} put on {rack_name}")
    };
    if !left.is_empty() {
        message += &format!(". Not moved: {} (sold, on another rack or not in your products)", left.join(", "));
    }
    let saved = named(&a, saved).await;
    ok(200, &message, &saved)
}

/// convert_to_invoice: POST /records/:kind/:id/convert turns a draft estimate, or an order still open (open, in
/// progress or ready), into an invoice, issued like every saved invoice: its stock and the party balance post at
/// once. The order is completed by it.
pub async fn convert_to_invoice(a: A, c: Ctx) -> Res {
    let kind = c.param("kind").to_string();
    // An order completed by hand (its steps on the order's page) can still be invoiced once.
    let from: &[&str] = match kind.as_str() {
        "estimates" => &["draft"],
        "orders" => &["open", "in_progress", "ready", "completed"],
        _ => return Err(fail(404, "Unsupported action")),
    };
    require_write(&c, "invoices")?;
    #[derive(serde::Deserialize, Default)]
    struct Opts {
        #[serde(rename = "noTax")]
        no_tax: Option<bool>,
    }
    let opts: Opts = c.json().unwrap_or_default();
    let (ar, cr, kr, optr) = (&a, &c, &kind, &opts);
    let (result, extra) = audit::tx(&a, || async move {
        let (a, c, kind) = (ar, cr, kr.as_str());
        let tid = c.tenant();
        let r = get_record(a, tid, kind, c.param("id")).await?;
        if !from.contains(&r.status.as_str()) || !r.converted_id.is_empty() {
            return Err(biz(if kind == "estimates" {
                "Only a draft estimate can be converted".to_string()
            } else {
                format!("Only an order not invoiced yet and not cancelled can be invoiced; this one is {}", r.status.replace('_', " "))
            }));
        }
        if r.lines.is_empty() {
            return Err(biz("Add product lines before invoicing"));
        }
        let customer = get_record(a, tid, "customers", &r.customer_id).await.map_err(|_| biz(format!("The customer of {} is deleted; edit it to choose another first", r.code)))?;
        let mut result = r.clone();
        result.id = new_id();
        // Estimates keep their own bill type and tax choice; purchase orders become purchase invoices.
        let mut bill_type = "sales".to_string();
        if kind == "orders" && r.kind_type == "purchase" {
            bill_type = "purchase".into();
        } else if kind == "estimates" && invoice_sign(type_of(&r.kind_type)) != 0 && type_of(&r.kind_type) != "retail" {
            bill_type = type_of(&r.kind_type).into();
        }
        if let Some(n) = optr.no_tax {
            result.no_tax = n;
        }
        (result.kind, result.kind_type, result.status, result.customer_name) = ("invoices".into(), bill_type, "issued".into(), customer.name.clone());
        result.name.clear();
        result.comments.clear();
        // The order keeps its photos and documents; the invoice made of it starts without any.
        result.files.clear();
        // The bill is new: what the other business accepted was the order or estimate, not this.
        (result.aes_accept, result.aes_added, result.aes_remind) = (None, None, None);
        result.aes_conv.clear();
        result.code = format!("INV-{}", result.id[..8].to_uppercase());
        result.created_at = now();
        result.updated_at = result.created_at;
        // The bill is made today, at today's tax: a quote's date and validity are not a bill's date and due date.
        (result.date, result.due_date) = (today(), String::new());
        price_lines(a, tid, &mut result).await?;
        price_affiliate(a, c, &mut result, Some(&r)).await?;
        result.balance = post_invoice(a, c, &result).await?;
        share_invoice(a, tid, &mut result).await?;
        save_record(a, &result).await?;
        let extra = sync_commission(a, c, &result, true).await?;
        let mut after = r.clone();
        after.status = if kind == "estimates" { "converted" } else { "completed" }.into();
        after.converted_id = result.id.clone();
        after.updated_at = result.created_at;
        let mut set = doc! {"status": &after.status, "conv_id": &result.id, "u_at": result.created_at.bson()};
        // Converted estimates leave the estimates list so they don't linger beside the issued invoice.
        if kind == "estimates" {
            let by = c.actor().id.clone();
            (after.is_delete, after.deleted_at, after.deleted_by) = (true, Some(result.created_at), by.clone());
            set.insert("is_delete", true);
            set.insert("d_at", result.created_at.bson());
            set.insert("d_by", by);
        }
        col(a, kind).update_one(doc! {"_id": &r.id, "tid": tid}, doc! {"$set": set}).await?;
        // Invoiced, the order is done: its reminder closes.
        if kind == "orders" {
            crate::general::records_ext::sync_order_reminder(&a.old, tid, &crate::m::to_doc(&after)).await;
        }
        ch(a, c, "created invoices", "invoices", &result.id, &format!("{} · from {}", result.code, r.code), None, Some(&result)).await?;
        ch(a, c, &format!("converted {}", kind.trim_end_matches('s')), kind, &r.id, &result.code, Some(&r), Some(&after)).await?;
        Ok::<_, E>((result, extra))
    })
    .await?;
    let mut all = extra;
    all.push(result.clone());
    index_records(&a, &all);
    emit_shared(&a, "", &result);
    if result.kind_type == "purchase" {
        return ok(201, &format!("Purchase invoice {} issued. Stock and the supplier balance are posted.", result.code), &result);
    }
    ok(201, &format!("Invoice {} issued. Stock and the customer balance are posted.", result.code), &result)
}

/// adjust_stock: POST /records/products/:id/stock {delta, pieces, touchBps, reason, rackId} adds or removes weight
/// (milligrams). Products hold weight per touch; a new touch starts a new stock line. What is removed comes off the racks
/// too: off the one rackId names first; without one, stock on no rack goes before the racks (ledger.rs take_off_racks).
pub async fn adjust_stock(a: A, c: Ctx) -> Res {
    let kind = c.param("kind").to_string();
    if kind != "products" {
        return Err(fail(404, "Unsupported action"));
    }
    require_write(&c, &kind)?;
    #[derive(serde::Deserialize, Default)]
    #[serde(rename_all = "camelCase", default)]
    struct In {
        delta: i64,
        /// imitation metals only
        pieces: i64,
        touch_bps: i64,
        reason: String,
        rack_id: String,
    }
    let input: In = match c.json::<In>() {
        Ok(i)
            if !(i.delta == 0 && i.pieces == 0)
                && !past(i.delta, MAX_WEIGHT)
                && !past(i.pieces, 1_000_000)
                && i.reason.trim().len() >= 3
                && i.reason.len() <= 500
                && (0..=10000).contains(&i.touch_bps) =>
        {
            i
        }
        _ => return Err(fail(400, "Enter a non-zero weight, a purity of 0.01–100% and a reason of at least 3 characters")),
    };
    // Saying which rack gives it up changes that rack, which is the racks' right.
    if !input.rack_id.is_empty() {
        require_write(&c, "racks")?;
    }
    let (ar, cr, ir) = (&a, &c, &input);
    let off = audit::tx(&a, || async move {
        let (a, c) = (ar, cr);
        let tid = c.tenant();
        let r = get_record(a, tid, "products", c.param("id")).await?;
        let s = settings_for(a, tid).await?;
        let imitation = is_imitation(&s, r.metal.as_str());
        let pieces = if imitation { ir.pieces } else { 0 };
        if !valid_touch(imitation, ir.touch_bps) || (ir.delta == 0 && pieces == 0) {
            return Err(crate::commodities::metals::touch_error(r.metal.as_str(), imitation));
        }
        let mut off = Vec::new();
        if ir.delta < 0 || pieces < 0 {
            let cut = StockCut { touch: ir.touch_bps, delta: ir.delta, pieces, rack_id: &ir.rack_id, reason: &ir.reason };
            off = take_off_racks(a, c, &r, &cut).await?;
        }
        change_stock(a, c, r, ir.touch_bps, ir.delta, pieces, &ir.reason).await?;
        Ok::<_, E>(off)
    })
    .await?;
    if off.is_empty() {
        return super::web::done(200, "Stock saved");
    }
    // The first racks by name; a product may sit on many.
    let more = off.len().saturating_sub(3);
    let racks = off.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
    super::web::done(200, &format!("Stock saved. Taken off {racks}{}", if more > 0 { format!(" and {more} more") } else { String::new() }))
}

/// finish_stock: POST /records/products/:id/finish {touchBps, finished} marks a product's stock at one touch finished
/// (it may go on bills) or unfinished (still being made: kept apart, off bills and racks). The weight stays as it is.
pub async fn finish_stock(a: A, c: Ctx) -> Res {
    if c.param("kind") != "products" {
        return Err(fail(404, "Unsupported action"));
    }
    require_write(&c, "products")?;
    #[derive(serde::Deserialize, Default)]
    #[serde(rename_all = "camelCase", default)]
    struct In {
        touch_bps: i64,
        finished: bool,
    }
    let input: In = c.json::<In>().map_err(|_| fail(400, "Choose the purity to mark"))?;
    let (ar, cr, ir) = (&a, &c, &input);
    let r = audit::tx(&a, || async move {
        let (a, c) = (ar, cr);
        let tid = c.tenant();
        let r = get_record(a, tid, "products", c.param("id")).await?;
        if !r.stocks.iter().any(|s| s.touch_bps == ir.touch_bps) {
            return Err(biz("That purity holds no stock now; refresh and try again"));
        }
        let filter = doc! {"_id": &r.id, "tid": tid, "is_delete": {"$ne": true}, "stk.touch": ir.touch_bps};
        let at = now().bson();
        let update = if ir.finished { doc! {"$unset": {"stk.$.unf": ""}, "$set": {"u_at": at}} } else { doc! {"$set": {"stk.$.unf": true, "u_at": at}} };
        col(a, "products").update_one(filter, update).await?;
        let after = get_record(a, tid, "products", &r.id).await?;
        let detail = format!("{}: stock{} marked {}", r.code, crate::commodities::metals::touch_at(ir.touch_bps), if ir.finished { "finished" } else { "unfinished" });
        // Listed with the stock changes, on the product's History tab.
        ch(a, c, "adjusted stock", "products", &r.id, &detail, Some(&r), Some(&after)).await?;
        Ok::<_, E>(after)
    })
    .await?;
    ok(200, if input.finished { "Marked finished" } else { "Marked unfinished" }, &super::rowjson::seen(&c.actor().role, "products", &r))
}

// ----- retail bills' payments -----

/// rupees writes paise as Indian rupees for a message: ₹12,34,567.50.
pub fn rupees(paise: i64) -> String {
    let (sign, p) = if paise < 0 { ("-", -paise) } else { ("", paise) };
    let whole = (p / 100).to_string();
    let grouped = if whole.len() > 3 {
        // the last three digits, then pairs
        let (head, tail) = whole.split_at(whole.len() - 3);
        let mut parts = vec![tail.to_string()];
        let mut h = head.to_string();
        while h.len() > 2 {
            let cut = h.len() - 2;
            parts.insert(0, h[cut..].to_string());
            h.truncate(cut);
        }
        if !h.is_empty() {
            parts.insert(0, h);
        }
        parts.join(",")
    } else {
        whole
    };
    format!("{sign}₹{grouped}.{:02}", p % 100)
}

/// retail_bill reads one of the company's retail bills for a payment change.
async fn retail_bill(a: &A, c: &Ctx) -> Result<Record, E> {
    match get_record(a, c.tenant(), "retail", c.param("id")).await {
        Ok(r) if !r.is_delete => Ok(r),
        _ => Err(biz("This retail bill was deleted")),
    }
}

/// save_retail_pays writes a bill's payments and what they come to, checking nobody changed them meanwhile.
async fn save_retail_pays(a: &A, c: &Ctx, before: &Record, after: &mut Record, action: &str, detail: &str) -> Result<(), E> {
    after.paid_paise = after.pays.iter().map(|p| p.amount_paise).sum();
    after.status = if after.paid_paise == 0 {
        "issued"
    } else if after.paid_paise >= after.amount_paise {
        "paid"
    } else {
        "partial"
    }
    .into();
    after.updated_at = now();
    let res = col(a, "retail")
        .update_one(
            doc! {"_id": &after.id, "tid": c.tenant(), "paid": super::store::held(Bson::Int64(before.paid_paise))},
            super::store::set_fields(doc! {"pays": crate::m::to_bson(&after.pays), "paid": after.paid_paise, "status": &after.status, "u_at": after.updated_at.bson()}),
        )
        .await?;
    if res.modified != 1 {
        return Err(biz("The bill changed meanwhile; try again"));
    }
    ch(a, c, action, "retail", &after.id, &format!("{} · {detail}", after.code), Some(before), Some(after)).await
}

/// pay_retail: POST /records/retail/:id/pay {date, parts: [{mode: "cash", amountPaise, method}], cash, returnPaise}
/// takes a payment on a retail bill: cash, UPI, card or a mix, up to what the bill still owes. The cash counter's
/// notes must equal the Cash rows plus the change given back.
pub async fn pay_retail(a: A, c: Ctx) -> Res {
    if c.param("kind") != "retail" {
        return Err(fail(404, "Only a retail bill takes payment here"));
    }
    require_write(&c, "retail")?;
    #[derive(serde::Deserialize, Default)]
    #[serde(rename_all = "camelCase", default)]
    struct In {
        date: String,
        parts: Vec<PayPart>,
        cash: Vec<crate::mdl::NoteCount>,
        return_paise: i64,
    }
    let mut input: In = c.bind("Invalid payment")?;
    if input.date.is_empty() {
        input.date = today();
    }
    let mut pay = RetailPay { id: new_id(), date: input.date.clone(), cash: input.cash, return_paise: input.return_paise, by: c.actor().name.clone(), at: now(), ..Default::default() };
    if !super::util::valid_day(&input.date) || input.parts.is_empty() || input.parts.len() > 10 {
        return Err(fail(400, "Enter the date and what the buyer paid"));
    }
    for p in &input.parts {
        if p.mode != "cash" || p.amount_paise < 1 || p.amount_paise > crate::commodities::metals::MAX_MONEY || !super::ledger::PAY_METHODS.contains(&p.method.as_str()) {
            return Err(fail(400, format!("Each row needs an amount above zero and a method: {}", super::ledger::PAY_METHODS.join(", "))));
        }
        pay.parts.push(PayPart { mode: "cash".into(), amount_paise: p.amount_paise, method: p.method.clone(), ..Default::default() });
        pay.amount_paise += p.amount_paise;
    }
    let mut counter = Record { parts: pay.parts.clone(), cash: pay.cash.clone(), return_paise: pay.return_paise, ..Default::default() };
    super::ledger::check_counter(&mut counter)?;
    pay.return_paise = counter.return_paise;
    let (ar, cr, pr) = (&a, &c, &pay);
    let after = audit::tx(&a, || async move {
        let (a, c) = (ar, cr);
        let before = retail_bill(a, c).await?;
        if before.status == "paid" || before.paid_paise >= before.amount_paise {
            return Err(biz(format!("{} is paid in full", before.code)));
        }
        if pr.amount_paise > before.amount_paise - before.paid_paise {
            return Err(biz(format!("The payment is more than the {} still due on {}", rupees(before.amount_paise - before.paid_paise), before.code)));
        }
        if before.pays.len() >= 50 {
            return Err(biz("A retail bill holds up to 50 payments"));
        }
        let mut after = before.clone();
        after.pays.push(pr.clone());
        save_retail_pays(a, c, &before, &mut after, "retail payment", &format!("paid {}", rupees(pr.amount_paise))).await?;
        Ok::<_, E>(after)
    })
    .await?;
    let mut message = format!("{} taken on {}", rupees(pay.amount_paise), after.code);
    let due = after.amount_paise - after.paid_paise;
    if due > 0 {
        message += &format!("; {} still due", rupees(due));
    } else {
        message += "; paid in full";
    }
    let after = named(&a, after).await;
    ok(200, &message, &after)
}

/// unpay_retail: DELETE /records/retail/:id/pay/:pid takes back a payment entered by mistake; the bill owes it again.
pub async fn unpay_retail(a: A, c: Ctx) -> Res {
    if c.param("kind") != "retail" {
        return Err(fail(404, "Only a retail bill takes payment here"));
    }
    require_write(&c, "retail")?;
    let (ar, cr) = (&a, &c);
    let (after, gone) = audit::tx(&a, || async move {
        let (a, c) = (ar, cr);
        let before = retail_bill(a, c).await?;
        let Some(i) = before.pays.iter().position(|p| p.id == c.param("pid")) else {
            return Err(biz("This payment was already taken back"));
        };
        let gone = before.pays[i].clone();
        let mut after = before.clone();
        after.pays.remove(i);
        save_retail_pays(a, c, &before, &mut after, "retail payment taken back", &format!("{} of {}", rupees(gone.amount_paise), gone.date)).await?;
        Ok::<_, E>((after, gone))
    })
    .await?;
    let message = format!("{} taken back; {} owes it again", rupees(gone.amount_paise), after.code);
    let after = named(&a, after).await;
    ok(200, &message, &after)
}
