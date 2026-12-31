//! Records: every kind of record (/records/:kind): customers, products, racks, invoices, retail bills, estimates,
//! payments, orders, expenses, metal stock entries, employees, works and work payments. This file checks and prices
//! them and lists them; record_ops.rs saves, changes and deletes them. The older module records_ext.rs (and
//! workforce.rs) answers works, employees, orders, racks, expenses and metal stock entries by their own routes.

use std::collections::{BTreeMap, BTreeSet};

use bson::{doc, Bson, Document};
use bytes::Bytes;
use serde_json::{json, Value};

use super::guard::{require_read, take_seat};
use super::labels::MAX_BILL_LABELS;
use super::industry::{gst_of, slab_for, tax_free, valid_gstin, valid_hsn, valid_phone};
use super::ledger::{normalize_rate, rate_milli_of, type_of, PAY_METHODS};
use crate::commodities::metals::{fine_step, gram_step, is_imitation, round_fine, settings_of, valid_metal_name, MAX_MONEY, MAX_WEIGHT, METAL_KINDS};
use super::shelf::{shelf_of, Who};
use super::store::{col, find_records, page_after, read_company, records_by_id, text_filter, with_names};
use super::util::{new_id, past, title_words, valid_day};
use super::web::{biz, fail, Ctx, Res, E};
use super::A;
use crate::db::{DbError, FindOpts};
use crate::m::Time;
use crate::mdl::{Company, Image, Line, ProductSell, Record, RetailPrice, SellBlock, SellVariant, Stock, StockGroup, WeightRange};

/// PARTY_TYPES: who a customer record is to the business (Record.party_type); blank is both.
pub const PARTY_TYPES: [&str; 4] = ["", "customer", "vendor", "both"];

pub const PHONE_REQUIRED: &str = "Enter at least one phone number for the customer";

/// prefix_of is a kind's code prefix: CUS, PRD…; None for no kind.
pub fn prefix_of(kind: &str) -> Option<&'static str> {
    super::guard::KINDS.iter().find(|(k, _)| *k == kind).map(|(_, p)| *p)
}

/// is_self_employee: Self, the employee who is the company itself.
pub fn is_self_employee(r: &Record) -> bool {
    r.kind == "employees" && r.employee_type == "self"
}

/// label_of is a record's kind in words: an expense entry that came in is an Income.
pub fn label_of(r: &Record) -> &'static str {
    if r.kind == "expenses" && r.direction == "income" {
        "Income"
    } else {
        super::ledger::singular(&r.kind)
    }
}

/// party_words names a party in messages: "Select an employee".
pub fn party_words(kind: &str) -> &'static str {
    if kind == "employees" {
        "an employee"
    } else {
        "a customer"
    }
}

/// label_tag says a product label's own ID is one (scan.ts labelCode *N): 4 to 12 capital letters and digits.
pub fn label_tag(s: &str) -> bool {
    (4..=12).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

/// can_soft_delete: a fine payment's metal stock entry follows its payment, and Self stays.
pub fn can_soft_delete(r: &Record) -> bool {
    (r.kind != "commodities" || r.payment_id.is_empty()) && !is_self_employee(r)
}

/// validate_record holds a record to the sizes and ranges every kind keeps. Monetary values are integer paise;
/// weights are integer milligrams; touch, wastage and tax are integer hundredths of a percent (9160 = 91.60%).
pub fn validate_record(r: &Record) -> Result<(), E> {
    if r.name.len() > 160
        || r.business_name.len() > 160
        || r.code.len() > 50
        || r.notes.len() > 2000
        || r.address.len() > 500
        || r.city.len() > 80
        || r.state.len() > 80
        || r.gstin.len() > 30
        || r.category.len() > 80
        || r.group.len() > 240
        || r.purity.len() > 20
        || r.method.len() > 40
        || r.hsn.len() > 20
        || r.qr_code.len() > 100
        || r.phones.len() > 10
        || r.images.len() > 8
        || r.stocks.len() > 100
        || r.stock_groups.len() > 30
        || r.rack_items.len() > 200
    {
        return Err(biz("One or more fields are too long"));
    }
    if r.phones.iter().any(|p| !valid_phone(p)) {
        return Err(biz("Each phone number needs 7–15 digits; use only digits, spaces, +, - and brackets"));
    }
    // Every customer has a number to reach them by (2026-11-16, for safety). Older customers without one keep it
    // until they are next edited; that edit asks for it.
    if r.kind == "customers" && r.phones.is_empty() {
        return Err(biz(PHONE_REQUIRED));
    }
    if !valid_gstin(&r.gstin) {
        return Err(biz("GSTIN must be 15 characters, like 24ABCDE1234F1Z5"));
    }
    if !r.username.is_empty() && !super::auth::username_ok(&r.username) {
        return Err(biz(super::auth::USERNAME_RULE));
    }
    if !valid_hsn(&r.hsn) {
        return Err(biz("HSN code must be 4–8 digits"));
    }
    if !r.email.is_empty() && !super::auth::valid_email(&r.email) {
        return Err(biz("Enter a valid email with a supported domain (Gmail, Yahoo, Microsoft, anxme.in)"));
    }
    for v in [r.amount_paise, r.rate_paise, r.sale_rate_paise, r.purchase_rate_paise, r.profit_sale_rate_paise, r.profit_purchase_rate_paise, r.credit_limit_paise, r.debit_limit_paise] {
        if !(0..=MAX_MONEY).contains(&v) {
            return Err(biz("Amounts and rates are outside the supported range"));
        }
    }
    if r.credit_fine_mg.len() > 20 || r.debit_fine_mg.len() > 20 {
        return Err(biz("Fine limits are kept for up to 20 metals"));
    }
    for by in [&r.credit_fine_mg, &r.debit_fine_mg] {
        if by.iter().any(|(m, v)| m.len() > 40 || *v < 0 || *v > MAX_WEIGHT) {
            return Err(biz("Fine limits cannot be negative or past the supported weight"));
        }
    }
    if r.weight_mg < 0
        || r.weight_mg > MAX_WEIGHT
        || r.box_weight_mg < 0
        || r.box_weight_mg > MAX_WEIGHT
        || r.min_stock_mg < 0
        || r.min_stock_mg > MAX_WEIGHT
        || past(r.opening_paise, MAX_MONEY)
        || past(r.opening_fine_gold_mg, MAX_WEIGHT)
        || past(r.opening_fine_silver_mg, MAX_WEIGHT)
    {
        return Err(biz("Weights and opening balances are outside the supported range"));
    }
    for v in [r.tax_bps, r.sale_wastage_bps, r.purchase_wastage_bps, r.profit_sale_wastage_bps, r.profit_purchase_wastage_bps, r.min_touch_bps, r.max_touch_bps] {
        if !(0..=10000).contains(&v) {
            return Err(biz("Tax, wastage and purity must be between 0 and 100 percent"));
        }
    }
    // Touch 0 is an imitation metal's stock; purity_rules holds each metal to its own.
    let mut touches = BTreeSet::new();
    for s in &r.stocks {
        if s.touch_bps < 0 || s.touch_bps > 10000 || s.weight_mg < 0 || s.weight_mg > MAX_WEIGHT || s.pieces < 0 || s.pieces > 1_000_000 || !touches.insert(s.touch_bps) {
            return Err(biz("Each stock line needs a different purity of 0.01–100% and a valid weight"));
        }
    }
    for g in &r.stock_groups {
        if g.name.trim().is_empty() || g.name.len() > 80 || g.min_touch_bps < 0 || g.max_touch_bps < 1 || g.max_touch_bps > 10000 || g.min_touch_bps > g.max_touch_bps || g.min_stock_mg < 0 || g.min_stock_mg > MAX_WEIGHT {
            return Err(biz("Each stock group needs a name, a purity range from low to high within 0–100% and a valid minimum"));
        }
    }
    for i in &r.rack_items {
        if i.touch_bps < 0 || i.touch_bps > 10000 || i.weight_mg < 0 || i.weight_mg > MAX_WEIGHT || i.pieces < 0 || i.pieces > 1_000_000 || i.weight_mg + i.pieces == 0 {
            return Err(biz("Each rack line needs a purity of 0.01–100% and a weight"));
        }
    }
    if ["customers", "products", "racks", "expenses", "commodities", "employees", "works"].contains(&r.kind.as_str()) && r.name.len() < 2 {
        return Err(biz("A name or description of at least 2 characters is required"));
    }
    // Which metals exist is the company's (check_metal); here only that one is chosen.
    if METAL_KINDS.contains(&r.kind.as_str()) && r.metal.is_empty() {
        return Err(biz("Select a metal"));
    }
    if r.opening_fine.len() > 30 || r.opening_amounts.len() > 30 || r.metals.len() > 30 {
        return Err(biz("Too many metals in the opening balance"));
    }
    if r.opening_fine.iter().any(|(m, mg)| !valid_metal_name(m) || past(*mg, MAX_WEIGHT)) || r.opening_amounts.iter().any(|(m, p)| !valid_metal_name(m) || past(*p, MAX_MONEY)) {
        return Err(biz("Opening balances are outside the supported range"));
    }
    if r.kind == "commodities" && r.direction != "check" && (r.weight_mg <= 0 || (r.direction != "in" && r.direction != "out")) {
        return Err(biz("Choose add or remove, and a weight greater than zero"));
    }
    if r.kind == "expenses" && r.amount_paise <= 0 {
        return Err(biz("Amount must be greater than zero"));
    }
    if r.kind == "wages" && (r.amount_paise < 0 || past(r.fine_mg, MAX_WEIGHT) || (r.amount_paise == 0 && r.fine_mg == 0 && r.weight_mg == 0)) {
        return Err(biz("Enter an amount or a weight"));
    }
    // Expenses & Incomes: an entry is money spent (direction "", or "expense") or money that came in ("income").
    if r.kind == "expenses" && !r.direction.is_empty() && r.direction != "income" {
        return Err(biz("Choose expense or income"));
    }
    if r.kind == "wages" && !PAY_METHODS.contains(&r.method.as_str()) {
        return Err(biz("Choose how it was paid"));
    }
    for s in [&r.date, &r.due_date] {
        if !s.is_empty() && !valid_day(s) {
            return Err(biz("Dates must use YYYY-MM-DD"));
        }
    }
    Ok(())
}

/// low_places cleans an order line's low_for: trimmed, blanks and repeats dropped; up to 50 places of up to 64 characters.
pub fn low_places(places: &[String]) -> Result<Vec<String>, E> {
    let mut out: Vec<String> = Vec::new();
    for p in places {
        let p = p.trim();
        if !p.is_empty() && !out.iter().any(|x| x == p) {
            // Past the limit it stops at once, as each place is compared with all those kept.
            if out.len() == 50 || p.len() > 64 {
                return Err(biz("A line was ordered for too many low stock rows"));
            }
            out.push(p.to_string());
        }
    }
    Ok(out)
}

/// clean_list trims entries and drops blanks, e.g. phone numbers typed with spare commas.
pub fn clean_list(values: &[String]) -> Vec<String> {
    values.iter().map(|v| v.trim()).filter(|v| !v.is_empty()).map(String::from).collect()
}

/// sum_bags totals a line's bags (count × bag weight per row); price_line deducts the total bag weight from the
/// line's weight. A line without bags has no bag weight.
pub fn sum_bags(line: &mut Line) -> Result<(), E> {
    if line.bags.len() > 100 {
        return Err(biz("A line can have up to 100 bag rows"));
    }
    (line.bag_count, line.bag_weight_mg) = (0, 0);
    for b in &line.bags {
        if b.count < 1 || b.count > 10000 || b.bag_weight_mg < 0 || b.bag_weight_mg > MAX_WEIGHT / 10000 {
            return Err(biz("Each bag row needs 1–10,000 bags and a valid bag weight"));
        }
        line.bag_count += b.count;
        line.bag_weight_mg += b.count * b.bag_weight_mg;
    }
    Ok(())
}

/// raw_fine is a line's fine to the milligram: net weight × (touch + wastage). With Tax and retail lines are priced in
/// rupees and hold none, and an imitation metal's line has no touch. A line whose touch is still to come from a touch
/// place has no fine yet. price_lines rounds it to the metal's decimals.
pub fn raw_fine(l: &Line) -> i64 {
    if l.rate_type == "qty" || l.rate_type == "retail" || l.touch_bps == 0 {
        return 0;
    }
    (l.net_weight_mg * (l.touch_bps + l.wastage_bps) + 5000) / 10000
}

/// retail_rate_milli is what one gram of a retail line costs before labour: fine rate × (touch + wastage), in
/// thousandths of ₹; nothing while the touch is still to come.
pub fn retail_rate_milli(l: &Line) -> i64 {
    if l.touch_bps == 0 {
        return 0;
    }
    (rate_milli_of(l.fine_rate_paise, l.fine_rate_milli) * (l.touch_bps + l.wastage_bps) + 5000) / 10000
}

/// price_line fills a line from its product and the entered weight, bags, wastage and labour rate (per kg of net
/// weight, or per piece), or the rates of a With Tax or retail line (see Line); the API always works out net weight,
/// fine, amount and tax itself. An imitation metal's line has no touch, wastage or fine, and may be counted in pieces
/// alone.
pub fn price_line(line: &mut Line, p: &Record, imitation: bool, step: i64, g_step: i64) -> Result<(), E> {
    let (hsn, gst) = (line.hsn.clone(), line.tax_bps);
    if !p.id.is_empty() {
        (line.description, line.hsn, line.metal, line.tax_bps) = (p.name.clone(), p.hsn.clone(), p.metal.clone(), p.tax_bps);
    } else {
        if line.description.trim().is_empty() {
            line.description = "Custom Item".into();
        }
        if line.description.len() > 500 {
            return Err(biz("A line's description is too long; shorten it"));
        }
        // A line of no product keeps the HSN and GST sent for it, so they are checked here for every rate.
        if (!hsn.is_empty() && !valid_hsn(&hsn)) || !(0..=10000).contains(&gst) {
            return Err(biz("HSN code must be 4–8 digits, and GST between 0 and 100 percent"));
        }
        line.description = title_words(&line.description);
    }
    normalize_rate(&mut line.rate_paise, &mut line.rate_milli);
    normalize_rate(&mut line.fine_rate_paise, &mut line.fine_rate_milli);
    let rm = rate_milli_of(line.rate_paise, line.rate_milli);
    let fm = rate_milli_of(line.fine_rate_paise, line.fine_rate_milli);
    if line.wastage_bps < 0 || line.wastage_bps > 10000 || !(0..=MAX_MONEY * 10).contains(&rm) || !(0..=MAX_MONEY * 10).contains(&fm) || line.pieces < 0 || line.pieces > 1_000_000 {
        return Err(biz("Wastage, rate and pieces are outside the supported range"));
    }
    if imitation {
        if line.rate_type == "retail" {
            return Err(biz(format!("{} has no purity, so it has no retail lines; use a sales invoice", line.metal)));
        }
        (line.touch_bps, line.wastage_bps, line.stock_touch_bps) = (0, 0, 0);
    }
    // A sample taken for a touch test before billing is no part of what is billed.
    line.net_weight_mg = line.weight_mg - line.bag_weight_mg - line.samples(true);
    if line.net_weight_mg < 0 || (line.net_weight_mg == 0 && (!imitation || line.pieces < 1)) {
        return Err(biz(if line.tests.is_empty() { "Net weight must be more than zero; check the bags and bag weight" } else { "Net weight must be more than zero; check the bags, the bag weight and the purity samples" }));
    }
    if line.samples(false) > line.net_weight_mg {
        return Err(biz(format!("The purity samples of {} weigh more than the line itself", line.description)));
    }
    line.fine_mg = raw_fine(line);
    if line.rate_type != "retail" {
        (line.fine_rate_paise, line.fine_rate_milli) = (0, 0);
        line.retail_unit.clear();
    }
    // rate is per kg; weight is in mg
    let (mut units, mut per) = (round_fine(line.net_weight_mg, step), 1_000_000i64);
    match line.rate_type.as_str() {
        "piece" => {
            if line.pieces < 1 {
                return Err(biz("Enter the number of pieces for a per-piece rate"));
            }
            (units, per) = (line.pieces, 1);
        }
        "qty" => {
            if !valid_hsn(&hsn) || !(0..=10000).contains(&gst) {
                return Err(biz("HSN code must be 4–8 digits, and GST between 0 and 100 percent"));
            }
            (line.hsn, line.tax_bps, line.fine_mg, per) = (hsn, gst, 0, 1000);
            units = round_fine(line.net_weight_mg, g_step);
            if imitation && line.net_weight_mg == 0 {
                // a metal counted in pieces (General): its rate is a piece's
                (units, per) = (line.pieces, 1);
            }
        }
        "retail" => {
            line.fine_mg = 0;
            return price_retail(line, g_step);
        }
        _ => {
            line.rate_type = "weight".into();
            line.pieces = line.pieces.max(0);
        }
    }
    if rm > 0 && (units as f64) * (rm as f64) / ((per * 10) as f64) > MAX_MONEY as f64 {
        return Err(biz("Line total exceeds the supported amount"));
    }
    line.amount_paise = (units * rm + per * 5) / (per * 10);
    Ok(())
}

/// price_retail prices a retail line: the metal's value (net × fine rate × (touch + wastage), none on a fixed price)
/// and its rate by the gram, the piece or a fixed price a piece (retail_unit). Weight is rounded to g_step (Settings
/// decimals).
pub fn price_retail(line: &mut Line, g_step: i64) -> Result<(), E> {
    if !valid_retail_unit(&line.retail_unit) {
        line.retail_unit.clear();
    }
    let calc = round_fine(line.net_weight_mg, g_step);
    let rate_m = retail_rate_milli(line);
    let rm = rate_milli_of(line.rate_paise, line.rate_milli);
    let metal = || -> Result<i64, E> {
        if rate_m > 0 && (calc as f64) * (rate_m as f64) / 10000.0 > MAX_MONEY as f64 {
            return Err(biz("Line total exceeds the supported amount"));
        }
        Ok((calc * rate_m + 5000) / 10000)
    };
    match line.retail_unit.as_str() {
        "pc" | "fixed" => {
            if line.pieces < 1 {
                return Err(biz("Enter the number of pieces for a rate a piece"));
            }
            let value = if line.retail_unit == "pc" { metal()? } else { 0 };
            if rm > 0 && (line.pieces as f64) * (rm as f64) / 10.0 > (MAX_MONEY - value) as f64 {
                return Err(biz("Line total exceeds the supported amount"));
            }
            line.amount_paise = value + (line.pieces * rm + 5) / 10;
        }
        _ => {
            if rate_m + rm > 0 && (calc as f64) * ((rate_m + rm) as f64) / 10000.0 > MAX_MONEY as f64 {
                return Err(biz("Line total exceeds the supported amount"));
            }
            line.pieces = line.pieces.max(0);
            line.amount_paise = (calc * rate_m + 5000) / 10000 + (calc * rm + 5000) / 10000;
        }
    }
    Ok(())
}

/// share_discount spreads a bill's discount over its lines by their amounts, the last line taking the rounding, so
/// tax falls on what is left. The product, which can pass i64, is worked in f64 and rounded to a paisa like the app's
/// own sum.
pub fn share_discount(lines: &mut [Line], discount: i64, subtotal: i64) {
    let mut left = discount;
    let n = lines.len();
    for (i, l) in lines.iter_mut().enumerate() {
        let mut share = left;
        if i < n - 1 {
            share = ((l.amount_paise as f64) * (discount as f64) / (subtotal.max(1) as f64)).round() as i64;
        }
        l.discount_paise = share.min(l.amount_paise);
        left -= share;
    }
}

/// inter_state says the party is outside the company's state, so a bill charges IGST instead of CGST and SGST. A
/// GSTIN starts with its state's code, which decides when both have one; otherwise the state names do, and a party
/// without a state counts as local.
pub fn inter_state(company: &Company, party: &Record) -> bool {
    if company.gstin.len() == 15 && party.gstin.len() == 15 {
        return company.gstin.get(..2) != party.gstin.get(..2);
    }
    !company.state.is_empty() && !party.state.is_empty() && !company.state.eq_ignore_ascii_case(&party.state)
}

/// tax_line works out a line's tax at its slab, on what is left of it after the discount.
fn tax_line(line: &mut Line, no_tax: bool, igst: bool) {
    let taxable = line.amount_paise - line.discount_paise;
    if no_tax {
        (line.tax_bps, line.tax_paise) = (0, 0);
    } else if igst {
        line.tax_paise = (taxable * line.tax_bps + 5000) / 10000;
    } else {
        // Inside the state, CGST and SGST are each half the slab, in equal rupees.
        line.tax_paise = 2 * ((taxable * line.tax_bps + 10000) / 20000);
    }
}

/// retotal totals a bill again after a touch test changed the amount of a line that is priced by its touch. The bill may
/// be given out already, so its lines keep the GST they were billed at, whatever their products say today.
pub fn retotal(r: &mut Record) -> Result<(), E> {
    let subtotal: i64 = r.lines.iter().map(|l| l.amount_paise).sum();
    if r.discount_paise > subtotal {
        return Err(biz("The discount cannot be more than the bill"));
    }
    share_discount(&mut r.lines, r.discount_paise, subtotal);
    let (no_tax, igst) = (r.no_tax, r.igst);
    r.lines.iter_mut().for_each(|l| tax_line(l, no_tax, igst));
    let total = subtotal - r.discount_paise + r.lines.iter().map(|l| l.tax_paise).sum::<i64>();
    if total > MAX_MONEY {
        return Err(biz("Invoice total is too large"));
    }
    r.amount_paise = total;
    Ok(())
}

/// price_lines checks and prices a bill's, estimate's or order's lines and totals it: discount, tax and amount.
pub async fn price_lines(a: &A, tid: &str, r: &mut Record) -> Result<(), E> {
    if r.lines.is_empty() || r.lines.len() > 100 {
        return Err(biz("Add between 1 and 100 product lines"));
    }
    let company = read_company(a, tid).await?;
    // A retail bill (its own table) has no customer: a counter sale, taxed within the state (CGST + SGST).
    let mut party = Record::default();
    if r.kind != "retail" {
        party = super::store::get_record(a, tid, "customers", &r.customer_id).await.map_err(|_| biz("Select a customer from this company"))?;
    }
    // A business under the composition scheme, or not registered, charges no GST: what it sells goes without tax (its
    // purchases still carry their seller's).
    let gst = gst_of(&company);
    let t = type_of(&r.kind_type).to_string();
    if tax_free(&gst) && (r.kind == "retail" || ((r.kind == "invoices" || r.kind == "estimates") && (t == "sales" || t == "sales_return"))) {
        r.no_tax = true;
    }
    r.igst = !r.no_tax && r.kind != "retail" && inter_state(&company, &party);
    let s = settings_of(&company);
    let metal = r.metal.to_string();
    let (imitation, step, g_step) = (is_imitation(&s, &metal), fine_step(&s, &metal), gram_step(&s, &metal));
    if imitation && r.kind_type == "retail" {
        return Err(biz(format!("{metal} has no purity, so it has no retail invoices; use a sales invoice")));
    }
    // One query for all of a bill's products and racks, not one for each of up to 100 lines inside a transaction.
    let product_ids: Vec<String> = r.lines.iter().filter(|l| !l.product_id.is_empty()).map(|l| l.product_id.clone()).collect();
    let rack_ids: Vec<String> = r.lines.iter().filter(|l| !l.rack_id.is_empty()).map(|l| l.rack_id.clone()).collect();
    let products = records_by_id(a, tid, "products", &product_ids).await?;
    let racks = records_by_id(a, tid, "racks", &rack_ids).await?;
    let mut subtotal = 0i64;
    let mut labels = 0usize;
    // A Pending invoice may leave a touch blank that a purity place is to give (commodities/touch.rs); it posts nothing yet.
    let held = r.kind == "invoices" && r.status == "draft";
    for i in 0..r.lines.len() {
        let (done, rest) = r.lines.split_at_mut(i);
        let line = &mut rest[0];
        sum_bags(line)?;
        if imitation {
            if line.weight_mg < 0 || line.weight_mg > MAX_WEIGHT || line.weight_mg + line.pieces == 0 {
                return Err(biz("Each line needs a weight or pieces"));
            }
            line.touch_bps = 0;
        } else if line.weight_mg < 1 || line.weight_mg > MAX_WEIGHT || line.touch_bps < i64::from(!(held && line.waits())) || line.touch_bps > 10000 {
            return Err(biz("Each line needs a weight and a purity of 0.01–100%"));
        }
        let p = match products.get(&line.product_id) {
            Some(p) => {
                if p.metal != r.metal {
                    return Err(biz(format!("Every product on a {metal} document must be {metal}; {} is {}", p.name, p.metal)));
                }
                p.clone()
            }
            None => {
                line.product_id.clear();
                line.metal = r.metal.clone();
                line.stock_touch_bps = 0;
                line.rack_id.clear();
                Record { metal: r.metal.clone(), ..Default::default() }
            }
        };
        // An order's line may carry the name the party knows the product by and a comment for them; other documents none.
        line.label = line.label.split_whitespace().collect::<Vec<_>>().join(" ");
        line.note = line.note.trim().to_string();
        if r.kind != "orders" || line.label.eq_ignore_ascii_case(&p.name) {
            line.label.clear();
        }
        if r.kind != "orders" {
            line.note.clear();
        }
        if line.label.len() > 120 || line.note.len() > 300 || line.note.matches('\n').count() > 5 {
            return Err(biz("A line's name for the party is up to 120 characters, and its comment up to 300 on up to 6 lines"));
        }
        // An order's line may ask for a touch range (touch up to touch_to_bps) and remember the low stock rows it was
        // made for.
        if r.kind != "orders" || imitation || line.touch_to_bps == line.touch_bps {
            line.touch_to_bps = 0;
        }
        if line.touch_to_bps != 0 && (line.touch_to_bps < line.touch_bps || line.touch_to_bps > 10000) {
            return Err(biz("A purity range runs from the line's purity up to at most 100%"));
        }
        if r.kind != "orders" {
            line.low_for.clear();
        }
        line.low_for = low_places(&line.low_for)?;
        // A label scanned twice is one piece on the bill twice: each label's tag goes on a document once.
        line.tag = line.tag.trim().to_uppercase();
        if !line.tag.is_empty() && (!label_tag(&line.tag) || line.product_id.is_empty()) {
            line.tag.clear();
        }
        // Every label is compared with the others of the bill, so a bill names a bounded number of them.
        labels += line.tags.len();
        if labels > MAX_BILL_LABELS {
            return Err(biz(format!("A bill takes up to {MAX_BILL_LABELS} labels; make another bill for the rest")));
        }
        let mut clean_tags: Vec<String> = Vec::new();
        for raw in &line.tags {
            let t = raw.trim().to_uppercase();
            if !t.is_empty() && label_tag(&t) && !line.product_id.is_empty() && t != line.tag && !clean_tags.contains(&t) {
                clean_tags.push(t);
            }
        }
        line.tags = clean_tags;
        for prev in done.iter() {
            if !line.tag.is_empty() && (prev.tag == line.tag || prev.tags.contains(&line.tag)) {
                return Err(biz(format!("The label {} of {} is on this bill twice; remove one of its lines", line.tag, p.name)));
            }
            for t in &line.tags {
                if prev.tag == *t || prev.tags.contains(t) {
                    return Err(biz(format!("The label {t} of {} is on this bill twice; remove one of its lines", p.name)));
                }
            }
        }
        line.range_id = line.range_id.trim().to_string();
        if line.range_id.len() > 64 || line.product_id.is_empty() || (r.kind != "invoices" && r.kind != "retail" && r.kind != "estimates") {
            line.range_id.clear();
            line.range_remove_count = 0;
        }
        if line.range_remove_count < 0 {
            line.range_remove_count = 0;
        } else if line.range_remove_count > 10000 {
            return Err(biz("Range removal count is too large"));
        }
        if line.range_remove_count == 0 {
            line.range_id.clear();
        }
        // A metal without touch (General) has no retail lines (fine rate × touch + wastage): its retail bills take
        // lines by weight or by piece, priced as on any other bill.
        let retail_line = line.rate_type == "retail" || (imitation && r.kind_type == "retail" && (line.rate_type == "weight" || line.rate_type == "piece"));
        if (r.kind_type == "retail") != retail_line {
            return Err(biz("A retail invoice takes retail lines, and only a retail invoice does"));
        }
        if r.no_tax && line.rate_type == "qty" {
            return Err(biz("A without-tax bill cannot hold With Tax lines"));
        }
        price_line(line, &p, imitation, step, g_step)?;
        // The fine kept is the one the bill shows: to the metal's decimals, so its lines add up to its total and the
        // party's balance moves by what they see.
        line.fine_mg = round_fine(line.fine_mg, step);
        if line.stock_touch_bps < 0 || line.stock_touch_bps > 10000 {
            return Err(biz("Stock purity must be between 0.01 and 100%"));
        }
        if line.stock_touch_bps == line.touch_bps {
            line.stock_touch_bps = 0;
        }
        line.rack_name.clear();
        if !line.rack_id.is_empty() {
            let Some(rack) = racks.get(&line.rack_id) else { return Err(biz("A selected rack is unavailable")) };
            if rack.metal != r.metal {
                return Err(biz(format!("Rack {} holds {}, not {metal}", rack.name, rack.metal)));
            }
            line.rack_name = rack.name.clone();
        }
        subtotal += line.amount_paise;
        if subtotal > MAX_MONEY {
            return Err(biz("Invoice total is too large"));
        }
    }
    if r.kind_type != "retail" {
        r.discount_paise = 0;
    }
    if r.discount_paise < 0 || r.discount_paise > subtotal {
        return Err(biz("The discount cannot be more than the bill"));
    }
    share_discount(&mut r.lines, r.discount_paise, subtotal);
    let mut total = subtotal - r.discount_paise;
    let (no_tax, igst) = (r.no_tax, r.igst);
    for line in r.lines.iter_mut() {
        let taxable = line.amount_paise - line.discount_paise;
        if !line.product_id.is_empty() && line.rate_type != "qty" {
            line.tax_bps = slab_for(&gst, line, products.get(&line.product_id).is_some_and(|p| p.tax_by_price), taxable);
        }
        tax_line(line, no_tax, igst);
        total += line.tax_paise;
    }
    if total > MAX_MONEY {
        return Err(biz("Invoice total is too large"));
    }
    // A fine-only bill (rate 0) is valid: the party owes metal, not money.
    r.tax_bps = 0;
    r.amount_paise = total;
    Ok(())
}

/// valid_images holds a record's photos to the company's own, each once.
/// A CAD design's picture is as private as the design, and what it is put on shows it to others: one that is not there yet
/// (was) is taken from who sent it up, or of a design they see that is not private.
pub async fn valid_images(a: &A, c: &Ctx, ids: &[String], was: &[String]) -> Result<(), E> {
    if ids.is_empty() {
        return Ok(());
    }
    let tid = c.tenant();
    let n = a.files.collection("images").count(doc! {"_id": {"$in": ids}, "tid": tid}).await?;
    let unique: BTreeSet<&String> = ids.iter().collect();
    if n as usize != ids.len() || unique.len() != ids.len() {
        return Err(biz("An image is missing; upload it again"));
    }
    let new: Vec<&String> = ids.iter().filter(|i| !was.contains(i)).collect();
    if new.is_empty() {
        return Ok(());
    }
    let cad: Vec<Image> = a.files.collection("images").find_as(doc! {"_id": {"$in": new}, "tid": tid, "use": "cad", "c_by": {"$ne": &c.actor().id}}, FindOpts::new()).await?;
    if !cad.is_empty() {
        let who = Who::new(&c.actor().id, &c.actor().role, c.actor().root);
        let shelf = shelf_of(&a.old, tid).await?;
        if !cad.iter().all(|i| shelf.carrying(&i.id).any(|x| who.boss || (shelf.can(x, &who).see && !shelf.closed(x)))) {
            return Err(biz("One of these pictures is a CAD design's that is private, or not open to you: choose another"));
        }
    }
    Ok(())
}

/// sort_stocks drops empty stock lines and orders the rest by touch.
pub fn sort_stocks(mut stocks: Vec<Stock>) -> Vec<Stock> {
    stocks.retain(|s| !(s.weight_mg == 0 && s.pieces == 0));
    stocks.sort_by_key(|s| s.touch_bps);
    stocks
}

/// clean_groups gives product stock group names capital first letters and gives new groups an ID.
pub fn clean_groups(mut groups: Vec<StockGroup>) -> Vec<StockGroup> {
    for g in &mut groups {
        g.name = title_words(&g.name);
        if g.id.is_empty() {
            g.id = new_id();
        }
    }
    groups
}

// ----- a product's retail price, shopping-link page, weight ranges and category -----

pub fn valid_retail_unit(u: &str) -> bool {
    u.is_empty() || u == "pc" || u == "fixed"
}

/// clean_retail_price checks a product's retail price; nothing set is none.
pub fn clean_retail_price(input: Option<RetailPrice>) -> Result<Option<RetailPrice>, E> {
    let Some(input) = input else { return Ok(None) };
    let mut out = RetailPrice { wastage_bps: input.wastage_bps, rate_paise: input.rate_paise, rate_milli: input.rate_milli, unit: input.unit.clone(), variants: Vec::new() };
    normalize_rate(&mut out.rate_paise, &mut out.rate_milli);
    let check = |wst: i64, rate_m: i64, wt: i64, unit: &str| -> Result<(), E> {
        if !(0..=10000).contains(&wst) || !(0..=MAX_MONEY * 10).contains(&rate_m) || !(0..=MAX_WEIGHT).contains(&wt) || !valid_retail_unit(unit) {
            return Err(biz("Retail price: wastage is 0–100%, a rate and weight zero or more, by the gram, the piece or a fixed price"));
        }
        Ok(())
    };
    check(out.wastage_bps, rate_milli_of(out.rate_paise, out.rate_milli), 0, &out.unit)?;
    if input.variants.len() > 50 {
        return Err(biz("A product has up to 50 retail variants"));
    }
    let mut names = BTreeSet::new();
    for mut v in input.variants {
        v.name = v.name.split_whitespace().collect::<Vec<_>>().join(" ");
        if v.name.is_empty() && v.rate_paise == 0 && v.rate_milli == 0 && v.wastage_bps == 0 && v.weight_mg == 0 {
            continue;
        }
        if v.name.is_empty() || v.name.chars().count() > 60 {
            return Err(biz("Name each retail variant, in up to 60 characters"));
        }
        if !names.insert(v.name.to_lowercase()) {
            return Err(biz(format!("Two retail variants are named {}", v.name)));
        }
        normalize_rate(&mut v.rate_paise, &mut v.rate_milli);
        check(v.wastage_bps, rate_milli_of(v.rate_paise, v.rate_milli), v.weight_mg, &v.unit)?;
        if uuid::Uuid::parse_str(&v.id).is_err() {
            v.id = new_id();
        }
        out.variants.push(v);
    }
    if out.wastage_bps == 0 && out.rate_paise == 0 && out.rate_milli == 0 && out.unit.is_empty() && out.variants.is_empty() {
        return Ok(None);
    }
    Ok(Some(out))
}

/// clean_blocks tidies a description's parts and checks their length; it gives the parts kept and their photos.
fn clean_blocks(input: &[SellBlock]) -> Result<(Vec<SellBlock>, Vec<String>), String> {
    if input.len() > 20 {
        return Err("A description has up to 20 parts".into());
    }
    let (mut blocks, mut images) = (Vec::new(), Vec::new());
    for b in input {
        let (text, image) = (b.text.trim().to_string(), b.image.trim().to_string());
        if text.is_empty() && image.is_empty() {
            continue;
        }
        if text.len() > 2000 {
            return Err("Keep each part of the description under 2000 characters".into());
        }
        if !image.is_empty() {
            images.push(image.clone());
        }
        blocks.push(SellBlock { text, image });
    }
    Ok((blocks, images))
}

/// clean_variants tidies variants (names, IDs, units, quantity prices lowest first) and checks them; the error is for
/// the person.
fn clean_variants(vs: &mut [SellVariant]) -> Result<(), String> {
    let mut ids = BTreeSet::new();
    for x in vs.iter_mut() {
        x.name = x.name.split_whitespace().collect::<Vec<_>>().join(" ");
        // A variant keeps its ID across edits, so orders still name it; a new or repeated one gets its own.
        if x.id.is_empty() || x.id.len() > 64 || ids.contains(&x.id) {
            x.id = new_id();
        }
        ids.insert(x.id.clone());
        if x.name.is_empty() || x.name.len() > 80 {
            return Err("Name each variant in 1–80 characters, such as 92.5 purity · 10 g".into());
        }
        if !(0..=10000).contains(&x.touch_bps) || !(0..=10000).contains(&x.wastage_bps) {
            return Err(format!("{}: purity and wastage run 0–100%", x.name));
        }
        if !(0..=MAX_MONEY).contains(&x.rate_paise) || !(0..=MAX_MONEY).contains(&x.price_paise) {
            return Err(format!("{}: the rate or price is outside the supported range", x.name));
        }
        if !(0..=100_000_000).contains(&x.weight_mg) {
            return Err(format!("{}: the weight is outside 0–100 kg", x.name));
        }
        if !(0..=1_000_000).contains(&x.min_qty) {
            return Err(format!("{}: the least order is outside the supported range", x.name));
        }
        if !["", "g", "kg", "pc"].contains(&x.rate_unit.as_str()) {
            return Err(format!("{}: a rate is a gram, a kilogram or a piece", x.name));
        }
        if x.tiers.len() > 10 {
            return Err(format!("{}: up to 10 quantity prices", x.name));
        }
        if x.rate_unit == "g" {
            x.rate_unit.clear(); // the default, as products saved before units
        }
        // Quantity prices: each from a quantity above the least order, once, lowest first.
        let mut seen = BTreeSet::new();
        for t in &x.tiers {
            if t.min_qty < 2 || t.min_qty > 1_000_000 || t.min_qty <= x.min_qty || seen.contains(&t.min_qty) {
                return Err(format!("{}: each quantity price starts at its own quantity, above the least order", x.name));
            }
            if !(0..=10000).contains(&t.wastage_bps) {
                return Err(format!("{}: wastage runs 0–100%", x.name));
            }
            if !(0..=MAX_MONEY).contains(&t.rate_paise) {
                return Err(format!("{}: a quantity rate is outside the supported range", x.name));
            }
            seen.insert(t.min_qty);
        }
        x.tiers.sort_by_key(|t| t.min_qty);
    }
    Ok(())
}

/// clean_sell tidies and checks a product's shopping-link settings; nothing set is none. Its description's photos must
/// be the company's own (valid_images).
pub async fn clean_sell(a: &A, c: &Ctx, input: Option<ProductSell>, was: Option<&ProductSell>) -> Result<Option<ProductSell>, E> {
    let Some(mut input) = input else { return Ok(None) };
    let (blocks, images) = clean_blocks(&input.blocks).map_err(biz)?;
    if input.variants.len() > 20 {
        return Err(biz("A product shows up to 20 variants"));
    }
    clean_variants(&mut input.variants).map_err(biz)?;
    let had: Vec<String> = was.iter().flat_map(|s| &s.blocks).map(|b| b.image.clone()).collect();
    valid_images(a, c, &images, &had).await?;
    let mut photos = BTreeMap::new();
    for (k, v) in input.photos {
        let k = k.trim().to_string();
        if !k.is_empty() && k.len() <= 64 && v.len() <= 64 && !v.is_empty() && photos.len() < 40 {
            photos.insert(k, v);
        }
    }
    if !(0..=MAX_MONEY).contains(&input.piece_paise) {
        return Err(biz("The RS price (retail site) a piece is outside the supported range"));
    }
    let out = ProductSell { no_links: input.no_links, piece_paise: input.piece_paise, blocks, variants: input.variants, photos };
    if !out.no_links && out.piece_paise == 0 && out.blocks.is_empty() && out.variants.is_empty() && out.photos.is_empty() {
        return Ok(None);
    }
    Ok(Some(out))
}

/// clean_range_type is a product's way of reading its weight ranges: by size first, by weight first, or the default.
pub fn clean_range_type(raw: &str) -> String {
    match raw.trim() {
        "size_to_weights" => "size_to_weights".into(),
        "weight_to_sizes" => "weight_to_sizes".into(),
        _ => String::new(),
    }
}

pub fn clean_range_size(raw: &str) -> String {
    raw.trim().chars().take(24).collect()
}

fn clean_range_sizes(input: &[String]) -> Vec<String> {
    let (mut out, mut seen): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
    for raw in input {
        let s = clean_range_size(raw);
        if s.is_empty() || seen.contains(&s.to_lowercase()) {
            continue;
        }
        seen.push(s.to_lowercase());
        out.push(s);
        if out.len() >= 50 {
            break;
        }
    }
    out
}

/// clean_weight_ranges checks a product's weight ranges, the brackets its labelled pieces are grouped in.
pub fn clean_weight_ranges(input: &[WeightRange]) -> Result<Vec<WeightRange>, E> {
    if input.len() > 50 {
        return Err(biz("A product can have up to 50 weight ranges"));
    }
    let mut out = Vec::new();
    for r in input {
        let name = r.name.trim().to_string();
        if name.chars().count() > 80 {
            return Err(biz("Name a weight range in up to 80 characters"));
        }
        if r.min_mg < 0 || r.min_mg > MAX_WEIGHT || r.max_mg < 0 || r.max_mg > MAX_WEIGHT {
            return Err(biz("Weight range is outside the supported range"));
        }
        if r.max_mg > 0 && r.max_mg < r.min_mg {
            return Err(biz("Weight range maximum must be at least its minimum"));
        }
        let (size, sizes) = (clean_range_size(&r.size), clean_range_sizes(&r.sizes));
        if name.is_empty() && r.min_mg == 0 && r.max_mg == 0 && size.is_empty() && sizes.is_empty() {
            continue;
        }
        let id = if r.id.trim().is_empty() { new_id() } else { r.id.trim().to_string() };
        out.push(WeightRange { id, name, min_mg: r.min_mg, max_mg: r.max_mg, size, sizes });
    }
    Ok(out)
}

fn weight_fits(r: &WeightRange, net: i64) -> bool {
    net >= r.min_mg && (r.max_mg == 0 || net <= r.max_mg)
}

/// match_weight_range is the weight range a labelled piece of a product falls in ("" for none).
pub fn match_weight_range(p: &Record, net: i64, size: &str) -> String {
    let ranges = &p.weight_ranges;
    if ranges.is_empty() {
        return String::new();
    }
    let size = size.trim().to_lowercase();
    if clean_range_type(&p.range_type) == "size_to_weights" {
        if !size.is_empty() {
            if let Some(r) = ranges.iter().find(|r| r.size.trim().eq_ignore_ascii_case(&size) && weight_fits(r, net)) {
                return r.id.clone();
            }
            return ranges.iter().find(|r| r.size.trim().is_empty() && weight_fits(r, net)).map(|r| r.id.clone()).unwrap_or_default();
        }
        if let Some(r) = ranges.iter().find(|r| r.size.trim().is_empty() && weight_fits(r, net)) {
            return r.id.clone();
        }
        let matches: Vec<&WeightRange> = ranges.iter().filter(|r| weight_fits(r, net)).collect();
        return if matches.len() == 1 { matches[0].id.clone() } else { String::new() };
    }
    // weight_to_sizes (default): prefer a range whose sizes include size when size is provided.
    if !size.is_empty() {
        if let Some(r) = ranges.iter().find(|r| weight_fits(r, net) && r.sizes.iter().any(|s| s.trim().eq_ignore_ascii_case(&size))) {
            return r.id.clone();
        }
    }
    if let Some(r) = ranges.iter().find(|r| weight_fits(r, net) && r.sizes.is_empty()) {
        return r.id.clone();
    }
    ranges.iter().find(|r| weight_fits(r, net)).map(|r| r.id.clone()).unwrap_or_default()
}

pub const MAX_CATEGORIES: usize = 200;
pub const MAX_CATEGORY_NAME: usize = 80;

/// clean_category is a category name with its spaces tidied.
pub fn clean_category(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// category_of is the list's own spelling of a category ("ear-rings" → "Ear-Rings"); "" when it is not on the list.
pub fn category_of(list: &[String], name: &str) -> String {
    let name = name.trim();
    list.iter().find(|c| c.eq_ignore_ascii_case(name)).cloned().unwrap_or_default()
}

/// categories is the company's list, in its order: the saved one, or the categories of its products, sorted.
pub async fn categories(a: &A, tid: &str) -> Vec<String> {
    if let Ok(co) = read_company(a, tid).await {
        if co.categories_set || !co.categories.is_empty() {
            return co.categories.clone();
        }
    }
    let used = col(a, "products").distinct("cat", doc! {"tid": tid, "is_delete": {"$ne": true}, "cat": {"$gt": ""}}).await.unwrap_or_default();
    let mut out: Vec<String> = Vec::new();
    for c in used {
        if let Bson::String(c) = c {
            let c = clean_category(&c);
            if !c.is_empty() && category_of(&out, &c).is_empty() {
                out.push(c);
            }
        }
    }
    out.sort_by_key(|x| x.to_lowercase());
    out
}

/// pick_category is a product's category in the list's spelling; one not on the list yet is added to it, as typed.
pub async fn pick_category(a: &A, tid: &str, name: &str) -> Result<String, E> {
    let name = clean_category(name);
    if name.is_empty() {
        return Ok(String::new());
    }
    if name.len() > MAX_CATEGORY_NAME {
        return Err(biz(format!("A category name is at most {MAX_CATEGORY_NAME} characters")));
    }
    let mut list = categories(a, tid).await;
    let found = category_of(&list, &name);
    if !found.is_empty() {
        return Ok(found);
    }
    if list.len() >= MAX_CATEGORIES {
        return Err(biz(format!("Keep up to {MAX_CATEGORIES} categories; remove some under Settings first")));
    }
    list.push(name.clone());
    a.db.collection("companies").update_one(doc! {"_id": tid}, doc! {"$set": {"cats": list, "cats_set": true}}).await?;
    super::forget_company(a, tid);
    Ok(name)
}

/// clean_retail tidies a retail bill's buyer and fixes what a retail bill is: no customer, type retail, no due date;
/// with tax or without (no_tax, the bill's own choice). The buyer's name and at least one phone number are required;
/// a business name and city are optional.
pub fn clean_retail(r: &mut Record) -> Result<(), E> {
    (r.name, r.business_name, r.city, r.state) = (title_words(&r.name), title_words(&r.business_name), title_words(&r.city), title_words(&r.state));
    if !r.state.is_empty() {
        let (st, known) = super::industry::state_of(&r.state);
        if !known {
            return Err(biz("State: choose the state from the list, or leave it blank"));
        }
        r.state = st;
    }
    r.phones = clean_list(&r.phones);
    r.customer_id.clear();
    r.kind_type = "retail".into();
    r.due_date.clear();
    r.invoice_id.clear();
    if r.name.len() < 2 || r.name.len() > 160 {
        return Err(biz("Enter the buyer's name"));
    }
    if r.phones.is_empty() {
        return Err(biz("Enter the buyer's phone number"));
    }
    if r.phones.iter().any(|p| !valid_phone(p)) {
        return Err(biz("Each phone number needs 7–15 digits; separate numbers with commas"));
    }
    Ok(())
}

// ----- lists -----

/// MAX_KEYSET_PAGE is the most records one keyset page holds. The app loads whole lists, and from far away (a phone
/// in India on a server in Europe) every page in turn costs a round trip, so a list of a few thousand comes in one.
const MAX_KEYSET_PAGE: i64 = 2000;

/// Delta loads. The app keeps every list in memory; after a save, a live update from another device or a reconnect
/// it asks each list only for what changed since its last load: every save stamps u_at (a balance or stock moved by a
/// bill too), deletes and settlements included, and the (tid, u_at) index finds those at once.
///
/// SYNC_OVERLAP goes back before the time a load started, so a save whose transaction began before that time and
/// committed after it still comes in the next delta; records it sends twice are replaced by themselves. Past
/// MAX_DELTA, the app loads the list whole instead.
const SYNC_OVERLAP_MS: i64 = 30_000;
const MAX_DELTA: i64 = 1000;

/// sync_cursor is where the next delta starts, for a load that began now: Unix milliseconds.
fn sync_cursor() -> i64 {
    super::util::now().ms() - SYNC_OVERLAP_MS
}

/// scope matches the company's live records.
fn scope(c: &Ctx) -> Document {
    super::store::live_scope(c.tenant())
}

/// list_records: GET /records/:kind, a page of a kind's live records, newest first, with the names they point at.
pub async fn list_records(a: A, c: Ctx) -> Res {
    let kind = c.param("kind").to_string();
    if prefix_of(&kind).is_none() {
        return Err(fail(404, "Unknown module"));
    }
    require_read(&c, &kind)?;
    let (q, after, since) = (c.query("q").trim().to_string(), c.query_opt("after"), c.query_opt("since"));
    if kind == "employees" && after.as_deref().unwrap_or("").is_empty() && since.as_deref().unwrap_or("").is_empty() && q.is_empty() {
        let _ = super::store::ensure_self_employee(&a, c.tenant()).await;
    }
    let role = c.actor().role.as_str();
    let mut filter = scope(&c);
    if q.len() > 100 {
        return Err(fail(400, "Search is too long"));
    }
    // A text search looks the names up first, so it takes its seat here; a plain list takes it where it reads.
    let mut early = None;
    if !q.is_empty() {
        early = Some(take_seat(&a).await?);
        let or = text_filter(&a, c.tenant(), &q).await.map_err(super::web::E::from)?;
        filter.insert("$or", or);
    }
    let page: i64 = c.query_opt("page").map_or(Ok(1), |p| p.parse()).unwrap_or(0);
    // 15 a page unless the request asks for more (DEFAULT_LIMIT); the app asks for 2000 and follows next.
    let limit: i64 = c.query_opt("limit").map_or(Ok(super::web::DEFAULT_LIMIT), |p| p.parse()).unwrap_or(0);
    // since: what changed after the app's last load of this list (its reply's cursor), see changed_since.
    if let Some(since) = since {
        if q.is_empty() {
            return changed_since(&a, &c, &kind, &since).await;
        }
    }
    // after: where the page before ended (its reply's next), blank for the first. The app loads whole lists so: a
    // page starts where the last one ended, never stepping over the records before it, and needs no count.
    if let Some(after) = after {
        if !(1..=MAX_KEYSET_PAGE).contains(&limit) {
            return Err(fail(400, format!("Limit must be 1–{MAX_KEYSET_PAGE}")));
        }
        if after.is_empty() && q.is_empty() {
            let key = list_key(&c, &kind, &format!("{kind}|{limit}"));
            if let Some(r) = held_list(&a, &c, &key, &kind, || first_page(&a, role, &kind, &filter, limit)).await {
                return r;
            }
        }
        let seat = match early {
            Some(s) => s,
            None => take_seat(&a).await?,
        };
        // Taken before the read, so a save that lands while the pages load comes again in the first delta.
        let cursor = sync_cursor();
        let (mut rows, next) = page_after(&a, &kind, &filter, &after, limit).await?;
        with_names(&a, &mut rows).await;
        drop(seat); // the seat covers the reading, not the sending
        return super::web::reply(200, &json!({"message": format!("{} {kind} found", rows.len()), "data": shown(role, &kind, &rows), "next": next, "limit": limit, "cursor": cursor}));
    }
    if !(1..=500).contains(&page) || !(1..=200).contains(&limit) {
        return Err(fail(400, "Page must be 1–500 and limit 1–200"));
    }
    if page == 1 && q.is_empty() {
        let key = list_key(&c, &kind, &format!("p|{kind}|{page}|{limit}"));
        if let Some(r) = held_list(&a, &c, &key, &kind, || paged(&a, role, &kind, &filter, page, limit)).await {
            return r;
        }
    }
    let seat = match early {
        Some(s) => s,
        None => take_seat(&a).await?,
    };
    let body = paged(&a, role, &kind, &filter, page, limit).await?;
    drop(seat);
    super::web::reply(200, &body)
}

/// records_by_ids: GET /api/records/:kind/by-ids?ids=a,b,c answers the whole rows of the records named, this company's
/// alone. A form that picks from the server's search instead of holding the whole list still needs a few whole records:
/// the products on a bill it is editing, the party it already has. Live records only (not deleted or settled), in the
/// order asked, up to 500. Read access to the kind, as the list needs.
pub async fn records_by_ids(a: A, c: Ctx) -> Res {
    let kind = c.param("kind").to_string();
    if prefix_of(&kind).is_none() {
        return Err(fail(404, "Unknown module"));
    }
    require_read(&c, &kind)?;
    let ids: Vec<String> = c.query("ids").split(',').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect();
    if ids.len() > 500 {
        return Err(fail(400, "Up to 500 records at a time"));
    }
    let role = c.actor().role.as_str();
    // Up to 500 whole records are as heavy as a page of the list, so they wait for a seat as that does.
    let _seat = take_seat(&a).await?;
    let map = super::store::records_by_id(&a, c.tenant(), &kind, &ids).await?;
    // In the order asked, each named record that is still live.
    let mut rows: Vec<Record> = ids.iter().filter_map(|id| map.get(id).cloned()).filter(|r| !r.is_delete && !r.is_settle).collect();
    with_names(&a, &mut rows).await;
    super::web::reply(200, &json!({"message": format!("{} found", rows.len()), "data": shown(role, &kind, &rows)}))
}

/// shown is a list as a role reads it: products without who makes their steps and what they are paid, for a role that
/// does not read works.
fn shown(role: &str, kind: &str, rows: &[Record]) -> Value {
    let mut v = crate::m::json(&rows);
    super::rowjson::hide_pay(role, kind, &mut v);
    v
}

/// list_key names a kept first page: products read otherwise by a role that does not read works (see shown).
fn list_key(c: &Ctx, kind: &str, rest: &str) -> String {
    let pay = if kind == "products" && !super::guard::can_read(&c.actor().role, "works") { "|nopay" } else { "" };
    format!("{}|{rest}{pay}", c.tenant())
}

/// first_page is a keyset list's first page as the app loads it.
async fn first_page(a: &A, role: &str, kind: &str, filter: &Document, limit: i64) -> Result<Value, E> {
    let cursor = sync_cursor();
    let (mut rows, next) = page_after(a, kind, filter, "", limit).await?;
    with_names(a, &mut rows).await;
    Ok(json!({"message": format!("{} {kind} found", rows.len()), "data": shown(role, kind, &rows), "next": next, "limit": limit, "cursor": cursor}))
}

/// paged is one page of a list by its number, newest first, with the list's total.
async fn paged(a: &A, role: &str, kind: &str, filter: &Document, page: i64, limit: i64) -> Result<Value, E> {
    let mut rows = find_records(a, kind, filter.clone(), FindOpts::new().sort(doc! {"c_at": -1, "_id": 1}).skip((page - 1) * limit).limit(limit)).await?;
    with_names(a, &mut rows).await;
    // Only a full page can have more after it; a short one is the end of the list, so its total needs no count.
    let mut total = (page - 1) * limit + rows.len() as i64;
    if rows.len() as i64 == limit {
        total = col(a, kind).count(filter.clone()).await?;
    }
    Ok(json!({"message": format!("{total} {kind} found"), "data": shown(role, kind, &rows), "total": total, "page": page, "limit": limit}))
}

/// changed_since answers ?since=<cursor>: the live records of the kind changed at or after it (data, with their
/// names), the IDs of those deleted or settled since (gone), and the cursor of the next delta; or {full: true} when
/// more changed than a delta holds (a restore, a bulk edit), and the app reloads the list.
async fn changed_since(a: &A, c: &Ctx, kind: &str, since: &str) -> Res {
    let ms: i64 = since.parse().unwrap_or(0);
    if ms <= 0 {
        return Err(fail(400, "This list position is not valid; reload the page"));
    }
    let cursor = sync_cursor();
    let _seat = take_seat(a).await?;
    let rows = find_records(a, kind, doc! {"tid": c.tenant(), "u_at": {"$gte": Time::from_ms(ms).bson()}}, FindOpts::new().sort(doc! {"u_at": 1}).limit(MAX_DELTA + 1)).await?;
    if rows.len() as i64 > MAX_DELTA {
        return super::web::reply(200, &json!({"message": "Reload the list", "full": true, "data": [], "cursor": cursor}));
    }
    let (mut live, mut gone) = (Vec::with_capacity(rows.len()), Vec::new());
    for r in rows {
        if r.is_delete || r.is_settle {
            gone.push(r.id);
        } else {
            live.push(r);
        }
    }
    with_names(a, &mut live).await;
    super::web::reply(200, &json!({"message": format!("{} {kind} changed", live.len() + gone.len()), "data": shown(&c.actor().role, kind, &live), "gone": gone, "cursor": cursor}))
}

/// NAME_SOURCES are the kinds a list's names come from, whose changes change the list too.
fn name_sources(kind: &str) -> &'static [&'static str] {
    match kind {
        "invoices" | "retail" | "estimates" | "orders" => &["customers", "products", "racks"],
        "racks" => &["products"],
        "works" | "wages" => &["employees"],
        "customers" | "employees" | "products" => &[],
        _ => &["customers"],
    }
}

/// list_stamp is the company's list version: the counter every change bumps in Redis (lver), read through a local copy
/// a quarter of a second old at most; without Redis, the newest change of the list and its name sources.
async fn list_stamp(a: &A, tid: &str, kind: &str) -> Result<(String, u64, Time), E> {
    if let Some((v, g)) = a.lists.cached_stamp(tid) {
        return Ok((v, g, Time::default()));
    }
    let generation = a.lists.current_gen(tid);
    let key = super::live::list_ver_key(a, tid);
    use crate::kv::Op;
    if let Ok(v) = a.kv.run(vec![Op::Get(key.clone())]).await {
        let got = v.into_iter().next().and_then(|x| x.string()).unwrap_or_default();
        if !got.is_empty() {
            let stamp = format!("v:{got}");
            a.lists.store_stamp(tid, &stamp, generation);
            return Ok((stamp, generation, Time::default()));
        }
        if let Ok(v) = a.kv.run(vec![Op::SetNx(key.clone(), b"1".to_vec(), Some(std::time::Duration::from_secs(30 * 24 * 3600))), Op::Get(key)]).await {
            let got = v.into_iter().nth(1).and_then(|x| x.string()).unwrap_or_default();
            if !got.is_empty() {
                let stamp = format!("v:{got}");
                a.lists.store_stamp(tid, &stamp, generation);
                return Ok((stamp, generation, Time::default()));
            }
        }
    }
    let mut parts = Vec::new();
    let mut newest = Time::default();
    for k in std::iter::once(kind).chain(name_sources(kind).iter().copied()) {
        let last = col(a, k).find_one(doc! {"tid": tid}, FindOpts::new().sort(doc! {"u_at": -1}).projection(doc! {"u_at": 1})).await?;
        let (id, at) = match last {
            Some(d) => (d.get_str("_id").unwrap_or_default().to_string(), d.get_datetime("u_at").map(|t| Time::from(*t)).unwrap_or_default()),
            None => (String::new(), Time::default()),
        };
        parts.push(format!("{k}:{}:{id}", if at.is_zero() { Time::default().ms() } else { at.ms() }));
        if at.ms() > newest.ms() {
            newest = at;
        }
    }
    Ok((format!("[{}]", parts.join(" ")), generation, newest))
}

/// held_list answers a list's first page from the copy held, gzipped, until the company's lists change: the app asks
/// for it on every load. One build at a time per page; a request that does not take gzip goes the usual way (None).
async fn held_list<F, Fut>(a: &A, c: &Ctx, key: &str, kind: &str, build: F) -> Option<Res>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<Value, E>>,
{
    if !c.header("accept-encoding").contains("gzip") || !c.header("range").is_empty() {
        return None;
    }
    let tid = c.tenant();
    let (stamp, generation, newest) = list_stamp(a, tid, kind).await.ok()?;
    if let Some(gz) = a.lists.get(key, &stamp) {
        return Some(Ok(gz_reply(gz)));
    }
    let _one = a.record_locks[super::hot::shard_of_wide(&format!("{key}|{stamp}")) % a.record_locks.len()].lock().await;
    if let Some(gz) = a.lists.get(key, &stamp) {
        return Some(Ok(gz_reply(gz)));
    }
    let seat = match take_seat(a).await {
        Ok(s) => s,
        Err(r) => return Some(Err(r)),
    };
    let body = match build().await {
        Ok(b) => b,
        Err(e) => return Some(Err(e.into())),
    };
    drop(seat);
    let raw = serde_json::to_vec(&body).unwrap_or_default();
    let mut z = flate2::write::GzEncoder::new(Vec::with_capacity(raw.len() / 4 + 64), flate2::Compression::fast());
    use std::io::Write;
    let _ = z.write_all(&raw);
    let gz = Bytes::from(z.finish().unwrap_or_default());
    if a.lists.current_gen(tid) == generation && (newest.is_zero() || super::util::now().ms() - newest.ms() > SYNC_OVERLAP_MS) {
        a.lists.put(key, &stamp, gz.clone());
    }
    Some(Ok(gz_reply(gz)))
}

/// gz_reply sends a held, already gzipped JSON reply as it is.
fn gz_reply(gz: Bytes) -> axum::response::Response {
    use axum::http::{header, HeaderValue};
    let mut r = axum::response::Response::new(axum::body::Body::from(gz));
    let h = r.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json; charset=utf-8"));
    h.insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
    h.insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
    r.extensions_mut().insert(super::guard::NoGzip);
    r
}

/// join_keys is every key of two maps, once each.
pub fn join_keys<'x>(x: &'x BTreeMap<String, i64>, y: &'x BTreeMap<String, i64>) -> BTreeSet<&'x String> {
    x.keys().chain(y.keys()).collect()
}

/// raw_has says the request body names a field with a value (not null).
pub fn raw_has(raw: &Value, key: &str) -> bool {
    raw.get(key).is_some_and(|v| !v.is_null())
}

/// no_docs says a read found nothing.
pub fn no_docs(e: &DbError) -> bool {
    matches!(e, DbError::NoDocuments)
}
