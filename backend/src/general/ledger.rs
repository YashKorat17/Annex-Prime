//! The ledger: what posting a document moves. A bill moves product stock at each touch, on or off its racks, and
//! the party's closing amount and fine; a payment moves the party's balance, the invoice it pays and the company's
//! metal stock; a work or work payment moves the employee's balance; an affiliate partner's commission follows the
//! bill or work it is for. Every move is audited, inside the transaction of the document that made it.

use bson::{doc, Bson};
use std::collections::{BTreeMap, HashMap, HashSet};

use super::audit::{self, rec_snap};
use super::guard::can_write;
use crate::commodities::metals::{fine_step, fine_text, half_away, is_imitation, qty_label, rack_holds, round_fine, settings_for, touch_at, MAX_MONEY, MAX_WEIGHT};
use super::store::{col, find_record, find_records, get_record, held, records_by_id, set_fields};
use super::util::{new_id, now, past, title_words};
use super::web::{biz, Ctx, E};
use super::A;
use crate::db::{DbError, FindOpts};
use crate::m::{to_bson, Time};
use crate::mdl::{fine_field, Comment, Line, Metal, PartyBalance, PayPart, RackItem, Record, Stock};

/// SINGULAR names a kind in messages: "Customer saved".
pub fn singular(kind: &str) -> &'static str {
    match kind {
        "retail" => "Retail invoice",
        "customers" => "Customer",
        "products" => "Product",
        "racks" => "Rack",
        "invoices" => "Invoice",
        "estimates" => "Estimate",
        "payments" => "Payment",
        "orders" => "Order",
        "expenses" => "Expense",
        "commodities" => "Metal stock entry",
        "employees" => "Employee",
        "works" => "Work",
        "wages" => "Work payment",
        _ => "",
    }
}

/// invoice_sign is how a bill of a type moves the party's balance: a sale puts them in debt to us, a purchase us to
/// them; 0 is no bill type.
pub fn invoice_sign(t: &str) -> i64 {
    match t {
        "sales" | "retail" | "purchase_return" => 1,
        "purchase" | "sales_return" => -1,
        _ => 0,
    }
}

/// type_of reads invoices saved before types existed as sales.
pub fn type_of(t: &str) -> &str {
    if t.is_empty() {
        "sales"
    } else {
        t
    }
}

/// ch logs a change of a record by the signed-in person, as audit::change does for any value.
#[allow(clippy::too_many_arguments)]
pub async fn ch(a: &A, c: &Ctx, action: &str, entity: &str, id: &str, detail: &str, before: Option<&Record>, after: Option<&Record>) -> Result<(), E> {
    let (b, x) = (before.map(rec_snap), after.map(rec_snap));
    Ok(audit::change(a, c, action, entity, id, detail, b.as_ref(), x.as_ref()).await?)
}

/// post_balance moves a customer's closing amount and fine; see post_party.
pub async fn post_balance(a: &A, c: &Ctx, customer_id: &str, detail: &str, metal: &str, paise: i64, fine_mg: i64) -> Result<PartyBalance, E> {
    post_party(a, c, "customers", customer_id, detail, metal, paise, fine_mg).await
}

/// post_party moves a party's closing amount and fine in the document's metal (positive = they owe us), audits the
/// change and returns the balance before and after it. A customer's amount is kept per metal too (closing_amounts),
/// and the balance it returns is that metal's; an employee's has no metal.
#[allow(clippy::too_many_arguments)]
pub async fn post_party(a: &A, c: &Ctx, kind: &str, customer_id: &str, detail: &str, metal: &str, paise: i64, fine_mg: i64) -> Result<PartyBalance, E> {
    let tid = c.tenant();
    let before = get_record(a, tid, kind, customer_id).await.map_err(|_| biz(format!("The {} for this entry is unavailable", singular(kind).to_lowercase())))?;
    let mut after = before.clone();
    after.closing_paise += paise;
    let mut inc = doc! {"cl_amt": paise};
    let per_metal = kind == "customers" && !metal.is_empty();
    let amount = |r: &Record| if per_metal { r.closing_amount_of(metal) } else { r.closing_paise };
    if per_metal && paise != 0 {
        after.add_closing_amount(metal, paise);
        inc.insert(format!("cl_ax.{metal}"), paise);
    }
    if !metal.is_empty() && fine_mg != 0 {
        after.add_closing_fine(metal, fine_mg);
        inc.insert(fine_field("cl_", metal), fine_mg);
    }
    if past(after.closing_paise, MAX_MONEY) || past(amount(&after), MAX_MONEY) || past(after.closing_fine_of(metal), MAX_WEIGHT) {
        return Err(biz("The customer balance would be outside the supported range"));
    }
    after.updated_at = now();
    col(a, kind).update_one(doc! {"_id": customer_id, "tid": tid}, doc! {"$inc": inc, "$set": {"u_at": after.updated_at.bson()}}).await?;
    let b = PartyBalance { before_paise: amount(&before), before_fine_mg: before.closing_fine_of(metal), after_paise: amount(&after), after_fine_mg: after.closing_fine_of(metal), at: after.updated_at };
    ch(a, c, "balance posted", kind, customer_id, detail, Some(&before), Some(&after)).await?;
    Ok(b)
}

/// move_stock adds or removes weight and pieces at one touch of a product (pieces only on an imitation metal, whose
/// stock sits at touch 0); false means not enough stock.
pub async fn move_stock(a: &A, tid: &str, product_id: &str, touch: i64, delta: i64, pcs: i64) -> Result<bool, E> {
    move_stock_known(a, tid, product_id, None, touch, delta, pcs).await
}

/// move_stock_known is move_stock for a product already read, which spares reading it again to see whether a line
/// it emptied must go.
pub async fn move_stock_known(a: &A, tid: &str, product_id: &str, cur: Option<&Record>, touch: i64, delta: i64, pcs: i64) -> Result<bool, E> {
    let products = col(a, "products");
    let base = doc! {"_id": product_id, "tid": tid, "is_delete": {"$ne": true}};
    let at = now().bson();
    let mut inc = doc! {"stk.$.wt": delta};
    if pcs != 0 {
        inc.insert("stk.$.pcs", pcs);
    }
    if delta < 0 || pcs < 0 {
        // Something comes off: the line must hold it.
        let mut m = doc! {"touch": touch};
        if delta < 0 {
            m.insert("wt", doc! {"$gte": -delta});
        }
        if pcs < 0 {
            m.insert("pcs", doc! {"$gte": -pcs});
        }
        let mut filter = doc! {"stk": {"$elemMatch": m}};
        filter.extend(base);
        let mut set = doc! {"u_at": at};
        if delta > 0 || pcs > 0 {
            set.insert("stk.$.at", at);
        }
        let res = products.update_one(filter, doc! {"$inc": inc, "$set": set}).await?;
        if res.modified != 1 {
            return Ok(false);
        }
        if let Some(p) = cur {
            let s = stock_at(p, touch);
            if s.weight_mg + delta > 0 || s.pieces + pcs > 0 {
                return Ok(true);
            }
        }
        drop_empty_stock(a, tid, product_id).await?;
        return Ok(true);
    }
    if delta == 0 && pcs == 0 {
        return Ok(true);
    }
    let mut filter = doc! {"stk.touch": touch};
    filter.extend(base.clone());
    let res = products.update_one(filter, doc! {"$inc": inc, "$set": {"u_at": at, "stk.$.at": at}}).await?;
    if res.modified == 1 {
        return Ok(true);
    }
    let mut filter = doc! {"stk.touch": {"$ne": touch}};
    filter.extend(base);
    let line = to_bson(&Stock { touch_bps: touch, weight_mg: delta, pieces: pcs, added_at: Time::from(at), ..Default::default() });
    let res = products.update_one(filter, doc! {"$push": {"stk": {"$each": [line], "$sort": {"touch": 1}}}, "$set": {"u_at": at}}).await?;
    Ok(res.modified == 1)
}

/// drop_empty_stock takes off a product's stock lines that hold nothing.
pub async fn drop_empty_stock(a: &A, tid: &str, id: &str) -> Result<(), DbError> {
    col(a, "products").update_one(doc! {"_id": id, "tid": tid}, doc! {"$pull": {"stk": {"wt": held(Bson::Int64(0)), "pcs": held(Bson::Int64(0))}}}).await?;
    Ok(())
}

/// change_stock moves a product's stock at one touch by hand (Adjust stock, the product form) and keeps the reason.
/// Racks follow when stock falls below what they hold.
pub async fn change_stock(a: &A, c: &Ctx, r: Record, touch: i64, delta: i64, pcs: i64, reason: &str) -> Result<Record, E> {
    let tid = c.tenant();
    let current = match r.stocks.iter().find(|s| s.touch_bps == touch) {
        Some(s) => s.clone(),
        None if r.stocks.len() >= 100 => return Err(biz("A product can hold up to 100 purities")),
        None => Stock::default(),
    };
    if current.weight_mg + delta < 0 || current.pieces + pcs < 0 {
        let mut rack_note = String::new();
        if let Ok((lines, held)) = rack_lines(a, tid, &r.id, touch).await {
            if !lines.is_empty() {
                rack_note = format!(" ({} is currently placed across {} rack{})", qty_label(held.weight_mg, held.pieces), lines.len(), if lines.len() == 1 { "" } else { "s" });
            }
        }
        return Err(biz(format!(
            "Cannot remove {} of {}{}: only {} is currently in stock{}. Part of the stock may have already been billed on an invoice, used in a work, or adjusted elsewhere.",
            qty_label(-delta.min(0), -pcs.min(0)),
            r.name,
            touch_at(touch),
            qty_label(current.weight_mg, current.pieces),
            rack_note
        )));
    }
    if current.weight_mg + delta > MAX_WEIGHT || current.pieces + pcs > 1_000_000 {
        return Err(biz("Adjustment would put stock outside the supported range"));
    }
    if !move_stock(a, tid, &r.id, touch, delta, pcs).await? {
        if delta < 0 || pcs < 0 {
            let held = match get_record(a, tid, "products", &r.id).await {
                Ok(p) => stock_at(&p, touch),
                Err(_) => current,
            };
            return Err(biz(format!(
                "Could not remove {} of {}{}: only {} is in stock now (another invoice, work, or stock change reduced it). Refresh and try again.",
                qty_label(-delta.min(0), -pcs.min(0)),
                r.name,
                touch_at(touch),
                qty_label(held.weight_mg, held.pieces)
            )));
        }
        return Err(biz("Stock changed while saving; retry"));
    }
    let after = get_record(a, tid, "products", &r.id).await?;
    let detail = stock_note(&r, touch, delta, pcs, reason);
    trim_racks(a, c, &after, touch, &detail).await?;
    // The history keeps the product before and after without its cost estimates, which a stock change leaves as they are: they
    // may be thousands of lines, and a save of a hundred purities holds all its entries in memory until it is done.
    let light = |p: &Record| Record { marginers: Vec::new(), ..p.clone() };
    ch(a, c, "adjusted stock", "products", &r.id, &detail, Some(&light(&r)), Some(&light(&after))).await?;
    Ok(after)
}

/// stock_note is a stock change by hand in the history, the product's and that of the racks it touched.
fn stock_note(r: &Record, touch: i64, delta: i64, pcs: i64, reason: &str) -> String {
    format!("{}: {}{} · {}", r.code, signed_qty(delta, pcs), touch_at(touch), reason)
}

/// signed_qty is a change of weight, and of pieces when there are any: "+1.500 g", "-0.200 g · -3 pcs".
pub fn signed_qty(mg: i64, pcs: i64) -> String {
    let mut s = format!("{:+.3} g", mg as f64 / 1000.0);
    if pcs != 0 {
        s += &format!(" · {pcs:+} pcs");
    }
    s
}

/// RackLine is one rack's weight and pieces of a product at one touch.
pub struct RackLine {
    pub rack_id: String,
    pub weight_mg: i64,
    pub pieces: i64,
}

/// rack_lines lists the racks holding a product at one touch, heaviest first, with their totals.
pub async fn rack_lines(a: &A, tid: &str, product_id: &str, touch: i64) -> Result<(Vec<RackLine>, Stock), DbError> {
    let mut total = Stock { touch_bps: touch, ..Default::default() };
    let filter = doc! {"tid": tid, "is_delete": {"$ne": true}, "r_items": {"$elemMatch": {"pro_id": product_id, "touch": touch}}};
    let racks = find_records(a, "racks", filter, FindOpts::new().projection(doc! {"r_items": 1})).await?;
    let mut lines = Vec::new();
    for r in racks {
        for i in &r.rack_items {
            if i.product_id == product_id && i.touch_bps == touch {
                lines.push(RackLine { rack_id: r.id.clone(), weight_mg: i.weight_mg, pieces: i.pieces });
                total.weight_mg += i.weight_mg;
                total.pieces += i.pieces;
            }
        }
    }
    lines.sort_by(|x, y| y.weight_mg.cmp(&x.weight_mg).then(y.pieces.cmp(&x.pieces)));
    Ok((lines, total))
}

/// held_on is what a rack holds of a product at one touch.
pub fn held_on(rack: &Record, product_id: &str, touch: i64) -> RackItem {
    rack.rack_items.iter().find(|x| x.product_id == product_id && x.touch_bps == touch).cloned().unwrap_or_default()
}

/// stock_at is what a product holds at one touch.
pub fn stock_at(p: &Record, touch: i64) -> Stock {
    p.stocks.iter().find(|s| s.touch_bps == touch).cloned().unwrap_or(Stock { touch_bps: touch, ..Default::default() })
}

/// trim_racks keeps racks from holding more of a product than its stock at that touch: when stock has fallen below
/// what they hold, the difference comes off them, the heaviest line first. Answers the racks it changed, as they are now.
pub async fn trim_racks(a: &A, c: &Ctx, p: &Record, touch: i64, detail: &str) -> Result<Vec<Record>, E> {
    let mut trimmed = Vec::new();
    let (lines, held) = rack_lines(a, c.tenant(), &p.id, touch).await?;
    let stock = stock_at(p, touch);
    let (mut over, mut over_pcs) = (held.weight_mg - stock.weight_mg, held.pieces - stock.pieces);
    // A precious metal's pieces on racks are the racks' own count, not stock, so only weight is trimmed.
    if touch > 0 {
        over_pcs = 0;
    }
    for l in lines {
        if over <= 0 && over_pcs <= 0 {
            break;
        }
        let (take, take_pcs) = (over.max(0).min(l.weight_mg), over_pcs.max(0).min(l.pieces));
        if take == 0 && take_pcs == 0 {
            continue;
        }
        trimmed.push(move_rack(a, c, &l.rack_id, &p.id, touch, -take, -take_pcs, detail).await?);
        over -= take;
        over_pcs -= take_pcs;
    }
    Ok(trimmed)
}

/// StockCut is stock taken off a product by hand: its touch, the change of weight and pieces (below zero, as asked), the
/// rack it was picked from (blank: none) and the reason.
pub struct StockCut<'a> {
    pub touch: i64,
    pub delta: i64,
    pub pieces: i64,
    pub rack_id: &'a str,
    pub reason: &'a str,
}

/// take_off_racks takes what is removed from a product's stock by hand off the racks holding it, before the stock itself
/// changes: off the rack picked first; what is more than that rack holds comes off stock on no rack, then off the other
/// racks, the heaviest line first. Once nothing is left at that touch every rack gives up its line, one that counts only
/// pieces too: gold and silver keep no pieces in stock, so trim_racks finds nothing to take there. The racks' refill marks
/// come down as well, as when stock is taken off on a rack's own page, so no rack asks for what was deleted. It answers
/// what came off each rack, in words.
pub async fn take_off_racks(a: &A, c: &Ctx, p: &Record, cut: &StockCut<'_>) -> Result<Vec<String>, E> {
    let stock = stock_at(p, cut.touch);
    let after = (stock.weight_mg + cut.delta, stock.pieces + cut.pieces);
    // More than there is: change_stock refuses it, and says where the stock is.
    if after.0 < 0 || after.1 < 0 {
        return Ok(Vec::new());
    }
    let (mut lines, held) = rack_lines(a, c.tenant(), &p.id, cut.touch).await?;
    let picked = lines.iter().position(|l| l.rack_id == cut.rack_id);
    // The rack was emptied since the page was read: nothing is taken from another one unasked.
    if picked.is_none() && !cut.rack_id.is_empty() {
        return Err(biz("The rack you picked no longer holds this stock. Pick where to take it from again."));
    }
    if let Some(i) = picked {
        let line = lines.remove(i);
        lines.insert(0, line);
    }
    let detail = stock_note(p, cut.touch, cut.delta, cut.pieces, cut.reason);
    let (mut left, mut left_pcs) = ((-cut.delta).max(0), (-cut.pieces).max(0));
    let mut off = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        // Past the rack picked, stock on no rack goes before the other racks.
        if i == usize::from(picked.is_some()) {
            left -= (stock.weight_mg - held.weight_mg).clamp(0, left);
            left_pcs -= (stock.pieces - held.pieces).clamp(0, left_pcs);
        }
        // Pieces of gold and silver are only the rack's own count: they go with the last of their weight.
        let whole = after == (0, 0) || (cut.touch > 0 && l.weight_mg > 0 && left >= l.weight_mg);
        let (take, take_pcs) = if whole { (l.weight_mg, l.pieces) } else { (left.min(l.weight_mg), left_pcs.min(l.pieces)) };
        if take == 0 && take_pcs == 0 {
            continue;
        }
        let rack = move_line(a, c, &l.rack_id, &p.id, cut.touch, (-take, -take_pcs), &detail, true).await?;
        off.push(format!("{} ({})", rack.name, qty_label(take, take_pcs)));
        left = (left - take).max(0);
        left_pcs = (left_pcs - take_pcs).max(0);
    }
    Ok(off)
}

/// fill_rack checks each rack line's product is of the rack's metal, copies its name and totals the rack weight.
pub async fn fill_rack(a: &A, tid: &str, r: &mut Record) -> Result<(), E> {
    fill_rack_known(a, tid, r, &mut HashMap::new()).await
}

/// fill_rack_known is fill_rack for a change that has read some products already: only the others are read, and kept with
/// them for its next rack.
async fn fill_rack_known(a: &A, tid: &str, r: &mut Record, products: &mut HashMap<String, Record>) -> Result<(), E> {
    r.weight_mg = 0;
    // Read at once: a rack may hold hundreds of products.
    let ids: Vec<String> = r.rack_items.iter().map(|x| x.product_id.clone()).filter(|id| !products.contains_key(id)).collect();
    products.extend(records_by_id(a, tid, "products", &ids).await?);
    for item in &mut r.rack_items {
        let p = products.get(&item.product_id).ok_or_else(|| biz("A product on this rack is unavailable"))?;
        if p.metal != r.metal {
            return Err(biz(format!("{} is {}; rack {} holds {} only", p.name, p.metal, r.name, r.metal)));
        }
        item.product_name = p.name.clone();
        r.weight_mg += item.weight_mg;
    }
    if r.weight_mg > MAX_WEIGHT {
        return Err(biz("Rack weight is outside the supported range"));
    }
    Ok(())
}

/// move_rack puts weight and pieces of a product at one touch on a rack, or takes them off it.
#[allow(clippy::too_many_arguments)]
pub async fn move_rack(a: &A, c: &Ctx, rack_id: &str, product_id: &str, touch: i64, delta: i64, pcs: i64, detail: &str) -> Result<Record, E> {
    move_line(a, c, rack_id, product_id, touch, (delta, pcs), detail, false).await
}

/// move_line is move_rack, saying whether a person took the stock off by hand (by_hand: the refill mark comes down with it).
#[allow(clippy::too_many_arguments)]
async fn move_line(a: &A, c: &Ctx, rack_id: &str, product_id: &str, touch: i64, (delta, pcs): (i64, i64), detail: &str, by_hand: bool) -> Result<Record, E> {
    let r = get_record(a, c.tenant(), "racks", rack_id).await.map_err(|_| biz("A selected rack is unavailable"))?;
    move_line_known(a, c, r, &mut HashMap::new(), product_id, touch, (delta, pcs), detail, by_hand).await
}

/// move_line_known is move_line for a rack already read in the same transaction, with the products read there so far.
#[allow(clippy::too_many_arguments)]
async fn move_line_known(a: &A, c: &Ctx, mut r: Record, products: &mut HashMap<String, Record>, product_id: &str, touch: i64, (delta, pcs): (i64, i64), detail: &str, by_hand: bool) -> Result<Record, E> {
    let before = r.clone();
    let at = now();
    let i = r.rack_items.iter().position(|x| x.product_id == product_id && x.touch_bps == touch);
    let held = i.map(|i| r.rack_items[i].clone()).unwrap_or_default();
    if held.weight_mg + delta < 0 || held.pieces + pcs < 0 || (i.is_none() && delta <= 0 && pcs <= 0) {
        return Err(biz(format!(
            "Cannot remove {} from {}: {} only holds {} of that product{} (it may have already been billed on an invoice, shifted to another rack, or trimmed when product stock dropped).",
            qty_label(-delta.min(0), -pcs.min(0)),
            r.name,
            r.name,
            qty_label(held.weight_mg, held.pieces),
            touch_at(touch)
        )));
    }
    match i {
        // A line whose stock is gone leaves the rack: no weight and no pieces, or no weight left on a line at a touch,
        // whose pieces are not stock on their own (an imitation's, at touch 0, are). records_ext.rs does the same.
        Some(i) if held.weight_mg + delta == 0 && (held.pieces + pcs == 0 || (touch > 0 && held.weight_mg > 0)) => {
            r.rack_items.remove(i);
        }
        Some(i) => {
            let item = &mut r.rack_items[i];
            item.weight_mg += delta;
            item.pieces += pcs;
            item.used_at = at;
            if delta > 0 || pcs > 0 {
                item.added_at = at;
            }
        }
        None => r.rack_items.push(RackItem { product_id: product_id.into(), touch_bps: touch, weight_mg: delta, pieces: pcs, added_at: at, used_at: at, ..Default::default() }),
    }
    mark_fill(&mut r, product_id, touch, &held, (delta, pcs), by_hand);
    fill_rack_known(a, c.tenant(), &mut r, products).await?;
    super::records::validate_record(&r)?;
    r.updated_at = at;
    super::store::save_record(a, &r).await?;
    ch(a, c, "updated racks", "racks", &r.id, detail, Some(&before), Some(&r)).await?;
    Ok(r)
}

/// RackShift is weight and pieces of a product on one rack that turned out to be of another touch.
pub struct RackShift<'a> {
    pub rack_id: &'a str,
    pub product_id: &'a str,
    pub from: i64,
    pub to: i64,
    pub weight_mg: i64,
    pub pieces: i64,
}

/// retouch_rack gives goods on a rack the touch they were found to have: they stay where they are, so what the rack was
/// last filled up to moves to the new touch with them, and the rack is no shorter of anything than it was.
pub async fn retouch_rack(a: &A, c: &Ctx, s: &RackShift<'_>, detail: &str) -> Result<(), E> {
    let tid = c.tenant();
    let mut r = get_record(a, tid, "racks", s.rack_id).await.map_err(|_| biz("A selected rack is unavailable"))?;
    let (before, at) = (r.clone(), now());
    let shift = |list: &mut Vec<RackItem>| {
        let Some(i) = list.iter().position(|x| x.product_id == s.product_id && x.touch_bps == s.from) else { return };
        let (weight, pieces) = (s.weight_mg.min(list[i].weight_mg), s.pieces.min(list[i].pieces));
        let added = list[i].added_at;
        list[i].weight_mg -= weight;
        list[i].pieces -= pieces;
        // As in move_rack: a line whose weight is gone holds nothing, whatever pieces it still counts.
        if list[i].weight_mg == 0 && (weight > 0 || list[i].pieces == 0) {
            list.remove(i);
        }
        match list.iter_mut().find(|x| x.product_id == s.product_id && x.touch_bps == s.to) {
            Some(x) => (x.weight_mg, x.pieces, x.used_at) = (x.weight_mg + weight, x.pieces + pieces, at),
            None => list.push(RackItem { product_id: s.product_id.into(), touch_bps: s.to, weight_mg: weight, pieces, added_at: added, used_at: at, ..Default::default() }),
        }
    };
    shift(&mut r.rack_items);
    shift(&mut r.fills);
    fill_rack(a, tid, &mut r).await?;
    super::records::validate_record(&r)?;
    r.updated_at = at;
    super::store::save_record(a, &r).await?;
    ch(a, c, "updated racks", "racks", &r.id, detail, Some(&before), Some(&r)).await
}

/// mark_fill keeps a normal rack's refill marks as records_ext.rs's mark_fill does: stock coming on raises the line's
/// mark to what the rack now holds; stock leaving on a bill or a trim leaves the mark (set to what the rack held
/// before, if it had none), so mark − now is what a temporary rack can refill. Stock taken off by hand brings the mark
/// down to what is left. Temporary racks and boxes keep none.
fn mark_fill(r: &mut Record, product_id: &str, touch: i64, held: &RackItem, (delta, pcs): (i64, i64), by_hand: bool) {
    if r.temp || r.is_box {
        r.fills.clear();
        return;
    }
    let i = r.fills.iter().position(|x| x.product_id == product_id && x.touch_bps == touch);
    let (now_wt, now_pcs) = (held.weight_mg + delta, held.pieces + pcs);
    if by_hand {
        if let Some(i) = i {
            let f = &mut r.fills[i];
            (f.weight_mg, f.pieces) = (f.weight_mg.min(now_wt), f.pieces.min(now_pcs));
            if f.weight_mg <= 0 && f.pieces <= 0 {
                r.fills.remove(i);
            }
        }
        return;
    }
    match i {
        None if delta > 0 || pcs > 0 => r.fills.push(RackItem { product_id: product_id.into(), touch_bps: touch, weight_mg: now_wt, pieces: now_pcs, ..Default::default() }),
        Some(i) if delta > 0 || pcs > 0 => {
            let f = &mut r.fills[i];
            (f.weight_mg, f.pieces) = (f.weight_mg.max(now_wt), f.pieces.max(now_pcs));
        }
        None if held.weight_mg > 0 || held.pieces > 0 => r.fills.push(RackItem { product_id: product_id.into(), touch_bps: touch, weight_mg: held.weight_mg, pieces: held.pieces, ..Default::default() }),
        _ => {}
    }
}

/// pay_parts names the parts a payment holds, for audit details: "cash, fine, fine cut".
pub fn pay_parts(r: &Record) -> String {
    let mut parts = Vec::new();
    for (on, name) in [(r.amount_paise != 0, "cash"), (r.fine_mg != 0, "fine"), (r.cut_fine_mg != 0, "fine cut")] {
        if on {
            parts.push(name);
        }
    }
    parts.join(", ")
}

pub const PAY_METHODS: [&str; 5] = ["Cash", "Bank transfer", "UPI", "Card", "Cheque"];

/// rate_milli_of is a rate in thousandths of a rupee: the exact one when kept, else the paise one.
pub fn rate_milli_of(paise: i64, milli: i64) -> i64 {
    if milli != 0 {
        milli
    } else {
        paise * 10
    }
}

/// normalize_rate keeps paise synced to round(milli / 10) and clears milli when it is a whole paisa.
pub fn normalize_rate(paise: &mut i64, milli: &mut i64) {
    if *milli != 0 {
        *paise = (*milli + 5) / 10;
        if *milli % 10 == 0 {
            *milli = 0;
        }
    }
}

/// sum_payment checks a payment's rows and totals them: cash amount and its methods, fine, and fine cut fine and
/// amount (each row's fine × rate per gram). Requests without rows (older clients) send one total of each, which
/// become rows. A row may be minus: it goes the other way, as when a customer paid too much and part is given back on
/// the same payment (cash received 10,000 and −500). Each fine and fine cut row keeps its fine to the metal's decimals
/// (step, fine_step), as the payment shows it, and a fine cut is priced on that fine.
pub fn sum_payment(r: &mut Record, step: i64) -> Result<(), E> {
    if r.parts.is_empty() {
        if r.amount_paise > 0 {
            let method = if PAY_METHODS.contains(&r.method.as_str()) { r.method.clone() } else { "Cash".into() };
            r.parts.push(PayPart { mode: "cash".into(), amount_paise: r.amount_paise, method, ..Default::default() });
        }
        if r.fine_mg > 0 {
            r.parts.push(PayPart { mode: "fine".into(), fine_mg: r.fine_mg, ..Default::default() });
        }
        if r.cut_fine_mg > 0 {
            r.parts.push(PayPart { mode: "cut".into(), fine_mg: r.cut_fine_mg, rate_paise: r.rate_paise, ..Default::default() });
        }
    }
    if r.parts.is_empty() || r.parts.len() > 20 {
        return Err(biz("Enter 1 to 20 rows of cash, fine or fine cut"));
    }
    (r.amount_paise, r.fine_mg, r.cut_fine_mg, r.cut_paise, r.rate_paise) = (0, 0, 0, 0, 0);
    let (mut methods, mut rates): (Vec<String>, Vec<i64>) = (Vec::new(), Vec::new());
    let metal = r.metal.to_string();
    for p in r.parts.iter_mut() {
        match p.mode.as_str() {
            "cash" => {
                if p.amount_paise == 0 || past(p.amount_paise, MAX_MONEY) || !PAY_METHODS.contains(&p.method.as_str()) {
                    return Err(biz("Each cash row needs an amount and a method"));
                }
                (p.fine_mg, p.rate_paise, p.rate_kg_paise, p.weight_mg, p.touch_bps) = (0, 0, 0, 0, 0);
                r.amount_paise += p.amount_paise;
                if !methods.contains(&p.method) {
                    methods.push(p.method.clone());
                }
            }
            "fine" | "cut" => {
                // Weight and purity given: the fine is worked out from them, as on a bill line (91.6% of 10 g is
                // 9.160 g). The form leaves both off at 100%, sending the weight as the fine.
                if p.weight_mg != 0 || p.touch_bps != 0 {
                    if p.weight_mg == 0 || past(p.weight_mg, MAX_WEIGHT) || p.touch_bps < 1 || p.touch_bps > 10000 {
                        return Err(biz("A fine or fine cut row with a weight needs its purity too, up to 100%"));
                    }
                    p.fine_mg = half_away(p.weight_mg * p.touch_bps, 10000);
                }
                let typed = p.fine_mg;
                if typed != 0 {
                    p.fine_mg = round_fine(typed, step);
                    if p.fine_mg == 0 {
                        return Err(biz(format!("A fine row of {} is less than the smallest fine {metal} keeps ({}, Settings → Metal and weights)", fine_text(typed), fine_text(step))));
                    }
                }
                if p.mode == "cut" {
                    // A rate a kg (metal weighed in kg) prices the row exactly; a rate a gram is the older and gram
                    // metals' way.
                    if p.rate_kg_paise != 0 {
                        if p.fine_mg == 0 || past(p.fine_mg, MAX_WEIGHT) || p.rate_kg_paise < 1 || p.rate_kg_paise > MAX_MONEY * 1_000_000 / p.fine_mg.abs() {
                            return Err(biz("Each fine cut row needs a weight and a rate per kg"));
                        }
                        (p.rate_paise, p.rate_milli, p.amount_paise) = (half_away(p.rate_kg_paise, 1000), 0, half_away(p.fine_mg * p.rate_kg_paise, 1_000_000));
                    } else {
                        normalize_rate(&mut p.rate_paise, &mut p.rate_milli);
                        let rm = rate_milli_of(p.rate_paise, p.rate_milli);
                        if p.fine_mg == 0 || past(p.fine_mg, MAX_WEIGHT) || rm < 1 || (p.fine_mg.abs() as f64) * (rm as f64) / 10000.0 > MAX_MONEY as f64 {
                            return Err(biz("Each fine cut row needs a weight and a rate per gram"));
                        }
                        p.amount_paise = half_away(p.fine_mg * rm, 10000);
                    }
                    p.method.clear();
                    r.cut_fine_mg += p.fine_mg;
                    r.cut_paise += p.amount_paise;
                    rates.push(if p.rate_kg_paise != 0 { p.rate_kg_paise } else { p.rate_paise * 1000 });
                    continue;
                }
                if p.fine_mg == 0 || past(p.fine_mg, MAX_WEIGHT) {
                    return Err(biz("Each fine row needs a weight"));
                }
                (p.amount_paise, p.rate_paise, p.rate_kg_paise) = (0, 0, 0);
                p.method.clear();
                r.fine_mg += p.fine_mg;
            }
            _ => return Err(biz("Choose cash, fine or fine cut for each row")),
        }
    }
    if past(r.amount_paise, MAX_MONEY) || past(r.cut_paise, MAX_MONEY) || past(r.fine_mg, MAX_WEIGHT) || past(r.cut_fine_mg, MAX_WEIGHT) {
        return Err(biz("Cash, fine and fine cut totals are outside the supported range"));
    }
    check_counter(r)?;
    r.method = methods.join(", ");
    // The payment shows one rate (a gram's) when every fine cut uses it; rates are compared a kg.
    if !rates.is_empty() && rates.iter().all(|v| *v == rates[0]) {
        r.rate_paise = half_away(rates[0], 1000);
    }
    Ok(())
}

/// check_counter holds a cash counter to its payment: the notes taken must equal the Cash rows plus the change given back.
pub fn check_counter(r: &mut Record) -> Result<(), E> {
    if r.cash.is_empty() {
        r.return_paise = 0;
        return Ok(());
    }
    if r.cash.len() > 30 || r.return_paise < 0 || r.return_paise > MAX_MONEY {
        return Err(biz("The cash counter is outside the supported range"));
    }
    let (mut counted, mut cash) = (0i64, 0i64);
    for n in &r.cash {
        if n.value_paise < 1 || n.value_paise > MAX_MONEY || n.count < 1 || n.count > 100_000 || counted + n.value_paise * n.count > 10 * MAX_MONEY {
            return Err(biz("Each cash counter row needs a value and a count"));
        }
        counted += n.value_paise * n.count;
    }
    for p in &r.parts {
        if p.mode == "cash" && p.method == "Cash" {
            cash += p.amount_paise;
        }
    }
    if counted != cash + r.return_paise {
        return Err(biz("The notes counted do not match the cash taken and the change returned"));
    }
    Ok(())
}

/// post_payment settles a party's balance. Received payments reduce what they owe us; paid ones (to vendors) reduce
/// what we owe them. One payment holds rows of cash, fine metal and fine cut together: cash moves the amount, fine
/// moves metal, and a fine cut converts fine into an amount at the agreed rate per gram. Fine and fine cut are in the
/// payment's metal. The fine part also moves metal stock: fine received comes in, fine paid goes out.
pub async fn post_payment(a: &A, c: &Ctx, r: &mut Record) -> Result<Option<Record>, E> {
    if r.direction.is_empty() {
        r.direction = "received".into();
    }
    let sign = match r.direction.as_str() {
        "received" => 1,
        "paid" => -1,
        _ => return Err(biz("Choose received or paid")),
    };
    let s = settings_for(a, c.tenant()).await?;
    sum_payment(r, fine_step(&s, r.metal.as_str()))?;
    crate::commodities::metals::purity_rules(&s, r)?;
    if !r.invoice_id.is_empty() {
        allocate_payment(a, c, r).await?;
    }
    let detail = format!("{} · {} {}", r.code, r.direction, pay_parts(r));
    let balance = post_balance(a, c, &r.customer_id.clone(), &detail, r.metal.as_str(), -sign * r.amount_paise + sign * r.cut_paise, -sign * (r.fine_mg + r.cut_fine_mg)).await?;
    r.balance = Some(balance);
    if r.fine_mg == 0 {
        return Ok(None);
    }
    let id = new_id();
    let mut entry = Record {
        code: format!("COM-{}", id[..8].to_uppercase()),
        id,
        tenant_id: r.tenant_id.clone(),
        kind: "commodities".into(),
        metal: r.metal.clone(),
        weight_mg: r.fine_mg.abs(),
        payment_id: r.id.clone(),
        customer_id: r.customer_id.clone(),
        customer_name: r.customer_name.clone(),
        date: r.date.clone(),
        status: "active".into(),
        created_at: r.created_at,
        updated_at: r.created_at,
        ..Default::default()
    };
    // Fine received comes in and fine paid goes out; a minus fine (given back) goes the other way.
    let back = r.fine_mg < 0;
    (entry.direction, entry.name) = match (r.direction == "paid", back) {
        (true, true) => ("in".into(), title_words(&format!("Fine Returned By {}", r.customer_name))),
        (true, false) => ("out".into(), title_words(&format!("Fine Paid To {}", r.customer_name))),
        (false, true) => ("out".into(), title_words(&format!("Fine Returned To {}", r.customer_name))),
        (false, false) => ("in".into(), title_words(&format!("Fine Received From {}", r.customer_name))),
    };
    move_metal(a, &r.tenant_id, r.metal.as_str(), signed_metal(&entry)).await?;
    super::store::save_record(a, &entry).await?;
    ch(a, c, "created commodities", "commodities", &entry.id, &format!("{} · from {}", entry.code, r.code), None, Some(&entry)).await?;
    Ok(Some(entry))
}

/// signed_metal is a metal stock entry's effect on the balance: + for in, − for out, none for a stock check.
pub fn signed_metal(r: &Record) -> i64 {
    match r.direction.as_str() {
        "out" => -r.weight_mg,
        "check" => 0,
        _ => r.weight_mg,
    }
}

/// book_metal is the computer's stock of a metal at the end of a date: the sum of its entries up to then, as the
/// metal stock statement adds them.
pub async fn book_metal(a: &A, tid: &str, metal: &Metal, date: &str) -> Result<i64, DbError> {
    let rows = find_records(a, "commodities", doc! {"tid": tid, "c": metal.bson(), "date": {"$lte": date}, "is_delete": {"$ne": true}}, FindOpts::new().projection(doc! {"dir": 1, "wt": 1})).await?;
    Ok(rows.iter().map(signed_metal).sum())
}

/// move_metal changes the company's stock of one metal; it never lets the balance go below zero.
pub async fn move_metal(a: &A, tid: &str, metal: &str, delta: i64) -> Result<(), E> {
    if metal.is_empty() {
        return Err(biz("Select a metal"));
    }
    let field = fine_field("", metal);
    let mut filter = doc! {"_id": tid};
    if delta < 0 {
        filter.insert(field.clone(), doc! {"$gte": -delta});
    }
    let res = a.db.collection("companies").update_one(filter, doc! {"$inc": {field: delta}}).await?;
    if res.matched != 1 {
        return Err(biz(format!("Not enough {metal} in metal stock")));
    }
    a.hot.companies.forget(tid);
    Ok(())
}

/// allocate_payment marks a payment's cash against an issued invoice of the same party: received money against a
/// sales invoice, paid money against a purchase invoice.
pub async fn allocate_payment(a: &A, c: &Ctx, r: &Record) -> Result<(), E> {
    let tid = c.tenant();
    let inv = match get_record(a, tid, "invoices", &r.invoice_id).await {
        Ok(inv) if inv.customer_id == r.customer_id && inv.metal == r.metal => inv,
        _ => return Err(biz("Invoice not found for this customer and metal")),
    };
    let want = if r.direction == "received" { "sales" } else { "purchase" };
    if r.amount_paise < 1 || type_of(&inv.kind_type).replacen("retail", "sales", 1) != want {
        return Err(biz("Link only cash received against a sales invoice, or paid against a purchase invoice"));
    }
    if inv.status != "issued" && inv.status != "partial" {
        return Err(biz("Only issued, unpaid invoices accept payments"));
    }
    if r.amount_paise > inv.amount_paise - inv.paid_paise {
        return Err(biz("Payment exceeds the remaining balance"));
    }
    let paid = inv.paid_paise + r.amount_paise;
    let status = if paid == inv.amount_paise { "paid" } else { "partial" };
    let at = now();
    let res = col(a, "invoices").update_one(doc! {"_id": &inv.id, "tid": tid, "paid": held(Bson::Int64(inv.paid_paise))}, doc! {"$set": {"paid": paid, "status": status, "u_at": at.bson()}}).await?;
    if res.modified != 1 {
        return Err(biz("Invoice changed; retry payment"));
    }
    let mut after = inv.clone();
    (after.paid_paise, after.status, after.updated_at) = (paid, status.into(), at);
    ch(a, c, "payment allocated", "invoices", &inv.id, &format!("{} · {}", r.code, inv.code), Some(&inv), Some(&after)).await
}

/// post_invoice applies an issued invoice: stock moves at each touch (and on or off each line's rack), and the
/// party's closing amount and fine move by the invoice totals, both signed by the invoice type.
pub async fn post_invoice(a: &A, c: &Ctx, r: &Record) -> Result<Option<PartyBalance>, E> {
    let b = apply_invoice(a, c, r, 1).await?;
    if invoice_sign(type_of(&r.kind_type)) > 0 {
        consume_product_labels(a, c.tenant(), &r.lines).await?;
    }
    Ok(b)
}

/// unpost_invoice reverses an issued invoice before it is edited or deleted: stock goes back at each touch and rack,
/// and the party balance moves back. Cash set against it must be removed first.
pub async fn unpost_invoice(a: &A, c: &Ctx, r: &Record) -> Result<(), E> {
    if r.paid_paise > 0 {
        return Err(biz(format!("Payments are set against {}: edit or delete those payments first", r.code)));
    }
    apply_invoice(a, c, r, -1).await?;
    Ok(())
}

/// ids_of is the IDs the lines name, each once; lines without one name none.
fn ids_of(lines: &[Line], of: impl Fn(&Line) -> &String) -> Vec<String> {
    let mut ids: Vec<String> = lines.iter().map(|l| of(l).clone()).filter(|id| !id.is_empty()).collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// apply_invoice posts an invoice (dir 1) or reverses it (dir −1).
pub async fn apply_invoice(a: &A, c: &Ctx, r: &Record, dir: i64) -> Result<Option<PartyBalance>, E> {
    let tid = c.tenant();
    let sign = invoice_sign(type_of(&r.kind_type)) * dir;
    let label = if dir < 0 { " reversed · " } else { " · " };
    let s = settings_for(a, tid).await?;
    // An imitation metal's stock counts pieces too; a precious metal's pieces only price a line.
    let imitation = is_imitation(&s, r.metal.as_str());
    let mut fine = 0;
    // The lines' products and racks are read at once, and kept here as each line leaves them: a question to the database for
    // every line, each waiting for the one before, made a bill of many lines slow to save whenever the server was busy.
    let mut products = records_by_id(a, tid, "products", &ids_of(&r.lines, |l| &l.product_id)).await?;
    let mut racks = records_by_id(a, tid, "racks", &ids_of(&r.lines, |l| &l.rack_id)).await?;
    for line in &r.lines {
        fine += line.fine_mg; // every line is in the bill's metal (price_lines)
        if line.product_id.is_empty() {
            continue; // Product not in database: do not deduct or add any stock
        }
        let Some(product) = products.get(&line.product_id).cloned() else {
            continue; // Product not found in database: do not deduct or add any stock
        };
        let mut net = line.net_weight_mg;
        if net == 0 && !imitation {
            net = line.weight_mg; // drafts saved before bags existed
        }
        // What was given to a purity place left the stock, billed or not.
        net = line.in_stock(net, invoice_sign(type_of(&r.kind_type)) > 0);
        let pcs = if imitation { line.pieces } else { 0 };
        let touch = line.stock_touch();
        if !move_stock_known(a, tid, &product.id, Some(&product), touch, -sign * net, -sign * pcs).await? {
            return Err(biz(format!("Insufficient stock for {}{}", product.name, touch_at(touch))));
        }
        let after = get_record(a, tid, "products", &product.id).await?;
        products.insert(after.id.clone(), after.clone());
        let detail = format!("{}{label}{}", r.code, product.code);
        ch(a, c, "stock moved", "products", &product.id, &detail, Some(&product), Some(&after)).await?;
        if !line.rack_id.is_empty() {
            // A rack deleted since the invoice was issued has nothing to put back, unless it is a box this invoice sold.
            let mut rack = racks.get(&line.rack_id).cloned();
            if rack.is_none() && dir < 0 {
                rack = revive_box(a, c, &line.rack_id, r).await.ok();
            }
            if dir > 0 || rack.is_some() {
                // The rack moves what it counts: weight, pieces (the line's, on a precious metal too) or both.
                let (mut rack_net, mut rack_pcs) = (net, line.pieces);
                let rack = rack.unwrap_or_default();
                if !rack.id.is_empty() {
                    let (weight, pieces) = rack_holds(&rack, imitation);
                    if !weight {
                        rack_net = 0;
                    }
                    if !pieces {
                        rack_pcs = 0;
                    }
                }
                let (mut mv, mut mv_pcs) = (-sign * rack_net, -sign * rack_pcs);
                let held = held_on(&rack, &product.id, touch);
                // Reversing weight that has since left the rack (auto-removed, shifted): take what is still there.
                if dir < 0 && (mv < 0 || mv_pcs < 0) {
                    if mv < 0 {
                        mv = -rack_net.min(held.weight_mg);
                    }
                    if mv_pcs < 0 {
                        mv_pcs = -rack_pcs.min(held.pieces);
                    }
                }
                // A precious metal's pieces are the rack's own count: a bill takes no more than the rack holds.
                if !imitation && mv_pcs < 0 {
                    mv_pcs = -(-mv_pcs).min(held.pieces);
                }
                // A box that is back stays known without anything put in it, or the next line would look for it among the sold ones.
                let rack = if mv == 0 && mv_pcs == 0 {
                    rack
                } else if rack.id.is_empty() {
                    return Err(biz("A selected rack is unavailable"));
                } else {
                    move_line_known(a, c, rack, &mut products, &product.id, touch, (mv, mv_pcs), &detail, false).await?
                };
                if !rack.id.is_empty() {
                    racks.insert(rack.id.clone(), rack);
                }
            }
        }
        // Stock left: a line without a rack, or a reversal that found less on its rack, trims the racks.
        if sign > 0 {
            racks.extend(trim_racks(a, c, &after, touch, &detail).await?.into_iter().map(|x| (x.id.clone(), x)));
        }
    }
    // A box the bill emptied is sold whole, and goes.
    if dir > 0 && sign > 0 {
        sell_boxes(a, c, r).await?;
    }
    if r.kind == "retail" {
        // its own table: no customer, so no balance; what it still owes stays on the bill
        return Ok(None);
    }
    let detail = format!("{}{label}{}", r.code, type_of(&r.kind_type).replace('_', " "));
    Ok(Some(post_balance(a, c, &r.customer_id, &detail, r.metal.as_str(), sign * r.amount_paise, sign * fine).await?))
}

/// sell_boxes removes the boxes a stock-out bill emptied: a box is sold whole, so once its last line is billed it is
/// gone (soft deleted), marked with the bill (sold_in) so that reversing the bill brings it back.
pub async fn sell_boxes(a: &A, c: &Ctx, bill: &Record) -> Result<(), E> {
    let tid = c.tenant();
    let mut seen: Vec<&str> = Vec::new();
    for l in &bill.lines {
        if l.rack_id.is_empty() || seen.contains(&l.rack_id.as_str()) {
            continue;
        }
        seen.push(&l.rack_id);
        let Ok(mut b) = get_record(a, tid, "racks", &l.rack_id).await else { continue };
        if !b.is_box || !b.rack_items.is_empty() {
            continue;
        }
        let (before, at, by) = (b.clone(), now(), c.actor().id.clone());
        (b.is_delete, b.deleted_at, b.deleted_by, b.sold_in, b.updated_at) = (true, Some(at), by.clone(), bill.id.clone(), at);
        col(a, "racks").update_one(doc! {"_id": &b.id, "tid": tid}, doc! {"$set": {"is_delete": true, "d_at": at.bson(), "d_by": by, "sold": &bill.id, "u_at": at.bson()}}).await?;
        ch(a, c, "sold box", "racks", &b.id, &format!("Box {} sold on {} and removed", b.name, bill.code), Some(&before), Some(&b)).await?;
    }
    Ok(())
}

/// revive_box brings back a box that a bill emptied and removed, as that bill is reversed (edited or deleted), so its
/// lines go back into it. Any other missing rack stays missing.
pub async fn revive_box(a: &A, c: &Ctx, rack_id: &str, bill: &Record) -> Result<Record, DbError> {
    let tid = c.tenant();
    let mut b = find_record(a, "racks", doc! {"_id": rack_id, "tid": tid, "is_delete": true, "sold": &bill.id}, FindOpts::new()).await?;
    let (before, at) = (b.clone(), now());
    (b.is_delete, b.deleted_at, b.deleted_by, b.sold_in, b.updated_at) = (false, None, String::new(), String::new(), at);
    col(a, "racks").update_one(doc! {"_id": &b.id, "tid": tid}, doc! {"$set": {"u_at": at.bson()}, "$unset": {"is_delete": "", "d_at": "", "d_by": "", "sold": ""}}).await?;
    let detail = format!("Box {} is back: {}, which sold it, was reversed", b.name, bill.code);
    ch(a, c, "box back", "racks", &b.id, &detail, Some(&before), Some(&b)).await.map_err(|e| match e {
        E::Db(d) => d,
        o => DbError::msg(o.to_string()),
    })?;
    Ok(b)
}

/// unpost_payment reverses a payment before it is edited or deleted: its cash comes off the invoice, the party
/// balance moves back, and the metal stock entry of its fine is reversed and deleted, which is returned for the
/// search index.
pub async fn unpost_payment(a: &A, c: &Ctx, r: &Record) -> Result<Option<Record>, E> {
    let tid = c.tenant();
    let sign = match r.direction.as_str() {
        "received" => 1,
        "paid" => -1,
        _ => 0,
    };
    if !r.invoice_id.is_empty() && r.amount_paise > 0 {
        if let Ok(inv) = get_record(a, tid, "invoices", &r.invoice_id).await {
            let mut after = inv.clone();
            after.paid_paise = (inv.paid_paise - r.amount_paise).max(0);
            after.status = if after.paid_paise > 0 { "partial" } else { "issued" }.into();
            after.updated_at = now();
            let res = col(a, "invoices")
                .update_one(doc! {"_id": &inv.id, "tid": tid, "paid": held(Bson::Int64(inv.paid_paise))}, set_fields(doc! {"paid": after.paid_paise, "status": &after.status, "u_at": after.updated_at.bson()}))
                .await?;
            if res.modified != 1 {
                return Err(biz("Invoice changed; retry"));
            }
            ch(a, c, "payment removed", "invoices", &inv.id, &format!("{} · {}", r.code, inv.code), Some(&inv), Some(&after)).await?;
        }
    }
    let detail = format!("{} reversed · {} {}", r.code, r.direction, pay_parts(r));
    post_balance(a, c, &r.customer_id, &detail, r.metal.as_str(), sign * r.amount_paise - sign * r.cut_paise, sign * (r.fine_mg + r.cut_fine_mg)).await?;
    let mut entry = match find_record(a, "commodities", doc! {"tid": tid, "pay_id": &r.id, "is_delete": {"$ne": true}}, FindOpts::new()).await {
        Ok(e) => e,
        Err(DbError::NoDocuments) => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    if move_metal(a, tid, entry.metal.as_str(), -signed_metal(&entry)).await.is_err() {
        return Err(biz(format!("Reversing {} would put {} metal stock below zero", r.code, entry.metal)));
    }
    let (before, at, by) = (entry.clone(), now(), c.actor().id.clone());
    (entry.is_delete, entry.deleted_at, entry.deleted_by, entry.updated_at) = (true, Some(at), by.clone(), at);
    col(a, "commodities").update_one(doc! {"_id": &entry.id, "tid": tid}, doc! {"$set": {"is_delete": true, "d_at": at.bson(), "d_by": by, "u_at": at.bson()}}).await?;
    ch(a, c, "deleted commodities", "commodities", &entry.id, &format!("{} · with {}", entry.code, r.code), Some(&before), Some(&entry)).await?;
    Ok(Some(entry))
}

/// consume_product_labels takes off stock the labels a stock-out bill sold: each scanned label (its tag), and for a
/// line taken by range without scanning, that many of the product's labels in the range, nearest the line's weight
/// first. Their batches' counts follow.
pub async fn consume_product_labels(a: &A, tid: &str, lines: &[Line]) -> Result<(), E> {
    // Each label with the product its line sells: a label of another product stays where it is.
    let mut tags: Vec<(String, &str)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for l in lines {
        for t in std::iter::once(&l.tag).chain(l.tags.iter()) {
            let t = t.trim().to_uppercase();
            if !t.is_empty() && seen.insert(t.clone()) {
                tags.push((t, &l.product_id));
            }
        }
    }
    let labels = col(a, "product_labels");
    let mut deltas: BTreeMap<String, (i64, i64)> = BTreeMap::new();
    let take = |deltas: &mut BTreeMap<String, (i64, i64)>, d: &bson::Document| {
        let bid = d.get_str("bat_id").unwrap_or_default();
        if !bid.is_empty() {
            let e = deltas.entry(bid.to_string()).or_default();
            e.0 -= 1;
            e.1 -= super::util::bson_i64(d.get("net"));
        }
    };
    for chunk in tags.chunks(80) {
        let filter = doc! {"tid": tid, "$or": chunk.iter().map(|(t, p)| Bson::Document(doc! {"tag": t, "pro_id": *p})).collect::<Vec<_>>()};
        let found = labels.find(filter, FindOpts::new().projection(doc! {"_id": 1, "bat_id": 1, "net": 1})).await?;
        if found.is_empty() {
            continue;
        }
        let mut ids = Vec::new();
        for d in &found {
            ids.push(d.get("_id").cloned().unwrap_or(Bson::Null));
            take(&mut deltas, d);
        }
        labels.delete_many(doc! {"tid": tid, "_id": {"$in": ids}}).await?;
    }
    // Manual removal by range when the user did not scan individual barcodes.
    for l in lines {
        if l.range_remove_count <= 0 || l.product_id.is_empty() {
            continue;
        }
        let all = labels.find(doc! {"tid": tid, "pro_id": &l.product_id}, FindOpts::new().projection(doc! {"_id": 1, "bat_id": 1, "net": 1, "size": 1, "c_at": 1}).sort(doc! {"c_at": 1}).limit(500)).await?;
        let mut candidates = all;
        if !l.range_id.is_empty() && l.range_id != "_all" {
            let Ok(p) = get_record(a, tid, "products", &l.product_id).await else { continue };
            candidates.retain(|d| {
                let matched = super::records::match_weight_range(&p, super::util::bson_i64(d.get("net")), d.get_str("size").unwrap_or_default());
                if l.range_id == "_other" {
                    matched.is_empty()
                } else {
                    matched == l.range_id
                }
            });
        }
        if candidates.is_empty() {
            continue;
        }
        if l.net_weight_mg > 0 {
            candidates.sort_by_key(|d| (super::util::bson_i64(d.get("net")) - l.net_weight_mg).abs());
        }
        let n = (l.range_remove_count as usize).min(candidates.len());
        let mut ids = Vec::with_capacity(n);
        for d in &candidates[..n] {
            ids.push(d.get("_id").cloned().unwrap_or(Bson::Null));
            take(&mut deltas, d);
        }
        labels.delete_many(doc! {"tid": tid, "_id": {"$in": ids}}).await?;
    }
    adjust_batch_totals(a, tid, deltas).await;
    Ok(())
}

/// adjust_batch_totals keeps label batches' live counts in step with labels taken off; a batch whose counts were
/// never kept is counted again whole.
pub async fn adjust_batch_totals(a: &A, tid: &str, deltas: BTreeMap<String, (i64, i64)>) {
    if deltas.is_empty() {
        return;
    }
    let ids: Vec<&String> = deltas.keys().filter(|k| !k.is_empty()).collect();
    if ids.is_empty() {
        return;
    }
    let Ok(batches) = col(a, "label_batches").find(doc! {"tid": tid, "_id": {"$in": ids}}, FindOpts::new()).await else { return };
    for b in batches {
        let id = b.get_str("_id").unwrap_or_default().to_string();
        let d = deltas.get(&id).copied().unwrap_or_default();
        let (mut cnt, mut net) = (0i64, 0i64);
        if !b.get_bool("sync").unwrap_or(false) {
            if let Ok(rows) = col(a, "product_labels").find(doc! {"tid": tid, "bat_id": &id}, FindOpts::new().projection(doc! {"net": 1})).await {
                cnt = rows.len() as i64;
                net = rows.iter().map(|r| super::util::bson_i64(r.get("net"))).sum();
            }
        } else {
            cnt = (super::util::bson_i64(b.get("cnt")) + d.0).max(0);
            net = (super::util::bson_i64(b.get("net")) + d.1).max(0);
        }
        let _ = col(a, "label_batches").update_one(doc! {"_id": &id, "tid": tid}, doc! {"$set": {"cnt": cnt, "net": net, "sync": true}}).await;
    }
}

/// add_comment appends a note to an invoice or estimate; the document itself stays immutable.
pub async fn add_comment(a: A, c: Ctx) -> super::web::Res {
    let kind = c.param("kind").to_string();
    if kind != "invoices" && kind != "estimates" {
        return Err(super::web::fail(404, "Unsupported action"));
    }
    super::guard::require_write(&c, &kind)?;
    #[derive(serde::Deserialize, Default)]
    struct In {
        #[serde(default)]
        text: String,
    }
    let input: In = c.json().unwrap_or_default();
    if input.text.trim().is_empty() || input.text.len() > 1000 {
        return Err(super::web::fail(400, "Enter a comment of up to 1000 characters"));
    }
    let comment = Comment { id: new_id(), text: input.text.trim().into(), by: c.actor().name.clone(), at: now() };
    let (ar, cr, kr, cm) = (&a, &c, &kind, &comment);
    audit::tx(&a, || async move {
        let r = get_record(ar, cr.tenant(), kr, cr.param("id")).await?;
        let res = col(ar, kr).update_one(doc! {"_id": &r.id, "tid": cr.tenant(), "cmts.199": {"$exists": false}}, doc! {"$push": {"cmts": to_bson(cm)}}).await?;
        if res.modified != 1 {
            return Err(biz("This document already has 200 comments"));
        }
        let mut after = r.clone();
        after.comments.push(cm.clone());
        ch(ar, cr, "commented", kr, &r.id, &r.code, Some(&r), Some(&after)).await
    })
    .await?;
    super::web::ok(201, "Comment added", &comment)
}

// ----- works, work payments and affiliate partners' commissions -----

/// AFFILIATE_KINDS are the documents that can name a partner.
pub const AFFILIATE_KINDS: [&str; 4] = ["invoices", "retail", "estimates", "works"];

/// COMMISSION_TYPE is the type of a partner's commission entry among works.
pub const COMMISSION_TYPE: &str = "commission";

/// affiliate_sale: the invoice types a partner earns on; purchases name none.
fn affiliate_sale(t: &str) -> bool {
    matches!(t, "sales" | "retail" | "sales_return")
}

/// pct_of is paise × bps (hundredths of a percent), to the nearest paisa.
pub fn pct_of(paise: i64, bps: i64) -> i64 {
    (paise * bps + 5000) / 10000
}

/// post_work moves an employee's balance by a work (what the company owes them) or a work payment (what it paid).
pub async fn post_work(a: &A, c: &Ctx, r: &Record, dir: i64) -> Result<PartyBalance, E> {
    let label = if dir < 0 { " reversed · " } else { " · " };
    let (mut metal, mut fine) = (String::new(), 0);
    if r.kind == "works" && r.kind_type == "diff" {
        (metal, fine) = (r.metal.to_string(), dir * r.fine_mg);
    } else if r.kind == "wages" && r.fine_mg != 0 {
        (metal, fine) = (r.metal.to_string(), -dir * r.fine_mg);
    }
    let sign = match r.kind.as_str() {
        "works" => -1,
        "wages" => 1,
        _ => 0,
    };
    let detail = format!("{}{label}{}", r.code, singular(&r.kind).to_lowercase());
    post_party(a, c, "employees", &r.customer_id, &detail, &metal, sign * dir * r.amount_paise, fine).await
}

/// commission_fixed refuses a hand edit or delete of a commission entry: it follows the bill or work it is for.
pub fn commission_fixed(r: &Record) -> Result<(), E> {
    if r.kind_type == COMMISSION_TYPE {
        return Err(biz(format!("{} is an affiliate commission; it follows its bill or work, so change that instead", r.code)));
    }
    Ok(())
}

/// price_affiliate checks the partner a bill or work names and works out their commission, signed as the source moves
/// their balance (a sales return's is negative: it takes commission back). It clears the partner on a document that
/// cannot have one. was is the document before the change: a rate it already had stays as it is.
pub async fn price_affiliate(a: &A, c: &Ctx, r: &mut Record, was: Option<&Record>) -> Result<(), E> {
    let tid = c.tenant();
    if r.affiliate_id.is_empty() || !AFFILIATE_KINDS.contains(&r.kind.as_str()) || r.kind_type == COMMISSION_TYPE || (r.kind == "invoices" && !affiliate_sale(type_of(&r.kind_type))) {
        (r.affiliate_id, r.affiliate_bps, r.affiliate_paise) = (String::new(), 0, 0);
        return Ok(());
    }
    let partner = match get_record(a, tid, "employees", &r.affiliate_id).await {
        Ok(p) if p.employee_type == "affiliate" => p,
        _ => return Err(biz("Select an affiliate partner from this company")),
    };
    if partner.metal != r.metal {
        return Err(biz(format!("{} is a partner in {}; choose a partner of {}", partner.name, partner.metal, r.metal)));
    }
    if r.kind == "works" {
        if partner.id == r.customer_id {
            return Err(biz(format!("{} cannot earn commission on their own work", partner.name)));
        }
        let Some(rule) = partner.aff_works.iter().find(|x| !r.template_id.is_empty() && x.template_id == r.template_id) else {
            return Err(biz(format!("{} has no commission on this work's template; set it on their page first", partner.name)));
        };
        if rule.mode == "amt" {
            (r.affiliate_bps, r.affiliate_paise) = (0, rule.value);
        } else {
            (r.affiliate_bps, r.affiliate_paise) = (rule.value, pct_of(r.amount_paise, rule.value));
        }
        return Ok(());
    }
    if r.affiliate_bps == 0 {
        r.affiliate_bps = partner.aff_invoice_bps;
    }
    if r.affiliate_bps < 1 || r.affiliate_bps > 10000 {
        return Err(biz(format!("Enter the commission of {} on this bill: 0.01–100%", partner.name)));
    }
    // The commission goes to the partner's balance as a work, so a rate other than the agreed one is for those who
    // write works or employees.
    let kept = was.is_some_and(|o| o.affiliate_id == r.affiliate_id && o.affiliate_bps == r.affiliate_bps);
    if r.affiliate_bps != partner.aff_invoice_bps && !kept && !["works", "employees"].iter().any(|k| can_write(&c.actor().role, k)) {
        return Err(biz(format!("The agreed commission of {} is {}.{:02}%; someone who may change works or employees can set another", partner.name, partner.aff_invoice_bps / 100, partner.aff_invoice_bps % 100)));
    }
    // before tax, after the discount
    let value: i64 = r.lines.iter().map(|l| l.amount_paise - l.discount_paise).sum();
    r.affiliate_paise = pct_of(value, r.affiliate_bps);
    if r.kind == "invoices" && invoice_sign(type_of(&r.kind_type)) < 0 {
        r.affiliate_paise = -r.affiliate_paise;
    }
    Ok(())
}

/// commission_name names a partner's commission entry by its source.
fn commission_name(src: &Record) -> String {
    format!("Commission On {}", src.code)
}

/// sync_commission keeps the commission entries of a bill or work (src) in step with it, inside src's transaction:
/// each partner's open (unsettled) entry holds what src earns them now less what their settled entries already
/// counted, and goes when that is nothing. live is false when src is being deleted. It answers the entries it
/// changed, for the search index.
pub async fn sync_commission(a: &A, c: &Ctx, src: &Record, live: bool) -> Result<Vec<Record>, E> {
    if !AFFILIATE_KINDS.contains(&src.kind.as_str()) || src.kind_type == COMMISSION_TYPE {
        return Ok(Vec::new());
    }
    let tid = c.tenant();
    let entries = find_records(a, "works", doc! {"tid": tid, "aff_src": &src.id, "is_delete": {"$ne": true}}, FindOpts::new()).await?;
    let mut want: BTreeMap<String, i64> = BTreeMap::new();
    if live && src.status != "draft" && !src.affiliate_id.is_empty() && src.affiliate_paise != 0 {
        want.insert(src.affiliate_id.clone(), src.affiliate_paise);
    }
    let (mut open, mut changed): (HashMap<String, Record>, Vec<Record>) = (HashMap::new(), Vec::new());
    for w in entries {
        if w.is_settle {
            *want.entry(w.customer_id.clone()).or_insert(0) -= w.amount_paise;
        } else if !open.contains_key(&w.customer_id) {
            open.insert(w.customer_id.clone(), w);
        } else {
            // a second open entry for one partner (a restore may bring one): it goes
            changed.push(drop_commission(a, c, w).await?);
        }
    }
    let at = now();
    let mut partners: Vec<String> = want.keys().cloned().collect();
    let mut unlisted: Vec<String> = open.keys().filter(|id| !want.contains_key(*id)).cloned().collect();
    unlisted.sort();
    partners.extend(unlisted);
    for partner in partners {
        let amount = want.get(&partner).copied().unwrap_or(0);
        match open.remove(&partner) {
            Some(w) if amount == 0 => changed.push(drop_commission(a, c, w).await?),
            Some(mut w) => {
                if w.amount_paise == amount && w.date == src.date && w.name == commission_name(src) && w.affiliate_bps == src.affiliate_bps {
                    continue;
                }
                let before = w.clone();
                post_work(a, c, &w, -1).await?;
                (w.amount_paise, w.affiliate_bps, w.date, w.name, w.updated_at) = (amount, src.affiliate_bps, src.date.clone(), commission_name(src), at);
                w.balance = Some(post_work(a, c, &w, 1).await?);
                super::store::save_record(a, &w).await?;
                ch(a, c, "updated works", "works", &w.id, &format!("{} · follows {}", w.code, src.code), Some(&before), Some(&w)).await?;
                changed.push(w);
            }
            None if amount != 0 => {
                let id = new_id();
                let mut w = Record {
                    code: format!("WRK-{}", id[..8].to_uppercase()),
                    id,
                    tenant_id: tid.into(),
                    kind: "works".into(),
                    kind_type: COMMISSION_TYPE.into(),
                    name: commission_name(src),
                    metal: src.metal.clone(),
                    customer_id: partner.clone(),
                    date: src.date.clone(),
                    status: "recorded".into(),
                    amount_paise: amount,
                    affiliate_bps: src.affiliate_bps,
                    aff_source: src.id.clone(),
                    created_at: at,
                    updated_at: at,
                    ..Default::default()
                };
                w.balance = Some(post_work(a, c, &w, 1).await?);
                super::store::save_record(a, &w).await?;
                ch(a, c, "created works", "works", &w.id, &format!("{} · commission on {}", w.code, src.code), None, Some(&w)).await?;
                changed.push(w);
            }
            None => {}
        }
    }
    Ok(changed)
}

/// drop_commission reverses a commission entry and deletes it, as deleting a work does.
async fn drop_commission(a: &A, c: &Ctx, mut w: Record) -> Result<Record, E> {
    post_work(a, c, &w, -1).await?;
    let (before, at, by) = (w.clone(), now(), c.actor().id.clone());
    (w.is_delete, w.deleted_at, w.deleted_by, w.updated_at) = (true, Some(at), by.clone(), at);
    col(a, "works").update_one(doc! {"_id": &w.id, "tid": c.tenant()}, doc! {"$set": {"is_delete": true, "d_at": at.bson(), "d_by": by, "u_at": at.bson()}}).await?;
    ch(a, c, "deleted works", "works", &w.id, &format!("{} · its source changed", w.code), Some(&before), Some(&w)).await?;
    Ok(w)
}

/// work_stock takes a work's given weight off product stock (and puts it back as the work is reversed), when the work
/// says to remove it from stock.
pub async fn work_stock(a: &A, c: &Ctx, r: &Record, dir: i64) -> Result<(), E> {
    if !r.remove_stock {
        return Ok(());
    }
    let reason = if dir < 0 { "work reversed" } else { "given out for work" };
    for p in &r.work_items {
        if p.product_id.is_empty() || p.weight_mg == 0 {
            continue;
        }
        let (mut take, mut item_reason) = (p.weight_mg, reason.to_string());
        if p.has_return && !r.stock_full {
            // A work saved before v1.83 took only the difference (given weight - return weight) of a product with a
            // return weight, so the same difference is what goes back.
            take = p.weight_mg - p.return_mg;
            if dir > 0 {
                item_reason = format!("work difference (given {}, returned {})", qty_label(p.weight_mg, 0), qty_label(p.return_mg, 0));
            }
        }
        if take == 0 {
            continue;
        }
        if !can_write(&c.actor().role, "products") {
            return Err(biz("Your role cannot change product stock: untick Remove the weight from stock"));
        }
        let product = match get_record(a, c.tenant(), "products", &p.product_id).await {
            Ok(x) => x,
            Err(DbError::NoDocuments) if dir < 0 => continue,
            Err(e) => return Err(e.into()),
        };
        if dir > 0 && take > 0 {
            let i = product.stocks.iter().position(|s| s.touch_bps == p.touch_bps);
            if i.is_none() && p.touch_bps == 0 {
                return Err(biz(format!("Enter the purity of {} to take it off stock", product.name)));
            }
            let held = i.map(|i| product.stocks[i].weight_mg).unwrap_or(0);
            if i.is_none() || held < take {
                return Err(biz(format!("Only {} of {} is in stock{}, less than the {} removed by this work", qty_label(held, 0), product.name, touch_at(p.touch_bps), qty_label(take, 0))));
            }
        }
        change_stock(a, c, product, p.touch_bps, -dir * take, 0, &format!("{} · {item_reason}", r.code)).await?;
    }
    Ok(())
}
