//! Touch: samples of an invoice's lines given to a touch place (an assay office, a refiner) to find their purity.
//!
//! Each sample is a TouchTest on its own line of the invoice: the place, the weight taken for it, photos, and later what
//! the place answered. So one invoice may have many products at many places, and one product several samples at several
//! places; the answers come in any order, and each changes only the line it is for.
//!
//! The weight of a sample leaves stock either way. Taken "before", it comes off what the invoice bills too; taken
//! "after", the invoice keeps its weight (Line::in_stock says what a line moves).
//!
//! An invoice does not wait for the answers. It is saved in one of three ways:
//! - confirmed, at the touch typed on its lines. The answer then corrects the line, the party's balance, the stock and the
//!   rack by the difference alone, so it does not matter that the bill is paid in part or that some of the stock is sold.
//! - Pending, which posts nothing. The answer fills in the line, and somebody confirms the invoice.
//! - after touch: Pending too, and the last answer confirms it by itself.
//!
//! A line given to several places takes its touch once they have all answered: the average, the lowest, the highest or the
//! last answer, as the person entering them chooses, or at once when they do not want to wait for the rest.

use std::collections::{BTreeMap, HashMap, HashSet};

use bson::{doc, Document};
use serde::Deserialize;
use serde_json::{json, Value};

use super::metals::{fine_step, gram_step, is_imitation, round_fine, settings_for, touch_at, MAX_WEIGHT};
use crate::db::FindOpts;
use crate::general::aes::{emit_shared, share_invoice};
use crate::general::ledger::{ch, invoice_sign, move_stock, post_balance, price_affiliate, rack_lines, retouch_rack, stock_at, sync_commission, trim_racks, type_of, RackShift};
use crate::general::record_ops::issue;
use crate::general::records::{price_retail, raw_fine, retotal, valid_images, validate_record};
use crate::general::store::{find_records, get_record, index_records, live_scope, merge, rev_of, save_record, with_names};
use crate::general::util::{new_id, now, short_text, title_words, today, valid_day};
use crate::general::web::{biz, done, fail, ok, Ctx, Res, E};
use crate::general::{audit, live, A};
use crate::m::{to_doc, Time};
use crate::mdl::{Line, Metal, Record, Settings, TouchTest};
use crate::model;

/// The most samples one line has, answers one request brings, places a company keeps, and invoices a page lists.
const MAX_TESTS: usize = 10;
const MAX_ANSWERS: usize = 300;
const MAX_PLACES: i64 = 300;
const PAGE: i64 = 200;

model! {
    /// Place is where a company gives samples for touch. low is its name in small letters: no two of a company differ only by
    /// capitals. gone: taken off the list, and kept for the tests it did, which still show its name.
    pub struct Place {
        id: String => "_id" o, "id";
        tenant_id: String => "tid" o, "-";
        name: String => "name" o, "name";
        low: String => "low" o, "-";
        gone: bool => "gone" o, "gone" o;
        created_at: Time => "c_at" o, "createdAt";
    }
}

// ----- the samples of an invoice, as its form sends them -----

/// clean_tests readies the samples on a bill's lines before price_lines counts them, and says how many wait. The form says
/// what was given, where and how much was taken. What a place answered is entered on the Pending touch page alone: an
/// answer a form sends counts for nothing, and those the bill has stay. was is the bill before the change, with the
/// revision its form was opened on.
pub async fn clean_tests(a: &A, tid: &str, r: &mut Record, was: Option<(&Record, &str)>) -> Result<(), E> {
    (r.touch_wait, r.touch_tests) = (0, 0);
    // Only invoices are given for touch, of a metal that has one.
    if r.lines.iter().all(|l| l.tests.is_empty()) && was.is_none_or(|(b, _)| b.touch_tests == 0) {
        r.after_touch = false;
        return Ok(());
    }
    if r.kind != "invoices" || is_imitation(&settings_for(a, tid).await?, r.metal.as_str()) {
        r.lines.iter_mut().for_each(|l| l.tests.clear());
        r.after_touch = false;
        return Ok(());
    }
    let had: HashMap<&str, &TouchTest> = was.map(|(b, _)| b.lines.iter().flat_map(|l| &l.tests).map(|t| (t.id.as_str(), t)).collect()).unwrap_or_default();
    // An answer that came in while the form was open has changed the bill under it: saving the form would bring the old
    // touch back.
    let sent: HashMap<&str, &TouchTest> = r.lines.iter().flat_map(|l| &l.tests).map(|t| (t.id.as_str(), t)).collect();
    let moved = was.is_some_and(|(b, rev)| !rev.is_empty() && rev != rev_of(b));
    if had.values().any(|t| !t.done.is_empty() && sent.get(t.id.as_str()).map_or(moved, |x| x.done.is_empty())) {
        return Err(E::Http(409, "A touch came in for this invoice while it was open here: open it again, so that its new touch is not lost".into()));
    }
    let asked: HashSet<String> = sent.values().map(|t| t.place_id.clone()).collect();
    let places = places_by_id(a, tid, asked).await?;
    let (mut seen, mut photos): (HashSet<String>, Vec<String>) = (HashSet::new(), Vec::new());
    for l in &mut r.lines {
        if l.tests.len() > MAX_TESTS {
            return Err(biz(format!("A product is given to up to {MAX_TESTS} places at once")));
        }
        for t in &mut l.tests {
            // A line copied with its samples was not given again: the copy's are new ones, still to be answered.
            match had.get(t.id.as_str()).filter(|t| seen.insert(t.id.clone())) {
                Some(old) => (t.touch_bps, t.done, t.was_bps) = (old.touch_bps, old.done.clone(), old.was_bps),
                None => (t.id, t.touch_bps, t.done, t.was_bps) = (new_id(), 0, String::new(), 0),
            }
            if !places.contains_key(&t.place_id) {
                return Err(biz("Choose the place each sample was given to for touch"));
            }
            if !(0..=MAX_WEIGHT).contains(&t.weight_mg) {
                return Err(biz("The weight of a touch sample is outside the supported range"));
            }
            if t.given.is_empty() {
                t.given = today();
            }
            if !valid_day(&t.given) {
                return Err(biz("Enter the day the sample was given for touch"));
            }
            t.note = clean_note(&t.note)?;
            check_photos(&t.images)?;
            photos.extend(t.images.iter().cloned());
        }
    }
    photos.sort();
    photos.dedup();
    valid_images(a, tid, &photos).await?;
    count_tests(r);
    r.after_touch = r.after_touch && r.touch_wait > 0;
    Ok(())
}

fn clean_note(s: &str) -> Result<String, E> {
    let note = s.trim().to_string();
    if note.chars().count() > 300 {
        return Err(biz("A note about a touch sample is up to 300 characters"));
    }
    Ok(note)
}

fn check_photos(ids: &[String]) -> Result<(), E> {
    if ids.len() > 8 {
        return Err(biz("A touch sample keeps up to 8 photos"));
    }
    Ok(())
}

/// count_tests keeps how many samples a bill has and how many of them wait.
fn count_tests(r: &mut Record) {
    let all = r.lines.iter().flat_map(|l| &l.tests);
    r.touch_tests = all.clone().count() as i64;
    r.touch_wait = all.filter(|t| t.done.is_empty()).count() as i64;
}

// ----- the answers -----

/// Answer is what came of one sample. touch_bps left out changes only its photos and note, and 0 closes it without a
/// touch; undo takes an answer back, and the sample waits again.
#[derive(Deserialize, Default, Clone)]
#[serde(default, rename_all = "camelCase")]
struct Answer {
    invoice_id: String,
    test_id: String,
    touch_bps: Option<i64>,
    done: String,
    note: Option<String>,
    images: Option<Vec<String>>,
    undo: bool,
}

/// Answers is one request's answers. pick says which touch a line of several samples takes: avg (what is left out means),
/// low, high or last. now takes it from the places that have answered, without waiting for the rest.
#[derive(Deserialize, Default)]
#[serde(default)]
struct Answers {
    rows: Vec<Answer>,
    pick: String,
    now: bool,
}

/// Entered is what an invoice's answers came to: the bill as it now is, its partner's commission, words for the person,
/// and whether what the bill says changed.
struct Entered {
    bill: Record,
    commission: Vec<Record>,
    words: Vec<String>,
    changed: bool,
}

/// save_answers: POST /api/touch/results {rows: [{invoiceId, testId, touchBps, done, note, images, undo}], pick, now} enters
/// what touch places answered, for any number of invoices at once. Each invoice is saved by itself, so one that refuses
/// (its answer would leave it over-paid) does not hold up the others: the reply says what became of each.
pub async fn save_answers(a: A, c: Ctx) -> Res {
    let input: Answers = c.bind("Send the touches as JSON")?;
    if input.rows.is_empty() || input.rows.len() > MAX_ANSWERS {
        return Err(biz(format!("Enter between 1 and {MAX_ANSWERS} touches at once")).into());
    }
    if !["", "avg", "low", "high", "last"].contains(&input.pick.as_str()) {
        return Err(biz("Choose the average, the lowest, the highest or the last touch").into());
    }
    let mut by_bill: Vec<(&str, Vec<&Answer>)> = Vec::new();
    for row in &input.rows {
        match by_bill.iter_mut().find(|(id, _)| *id == row.invoice_id) {
            Some((_, rows)) => rows.push(row),
            None => by_bill.push((&row.invoice_id, vec![row])),
        }
    }
    let (mut words, mut confirmed, mut failed, mut saved): (Vec<String>, Vec<String>, Vec<Value>, usize) = Default::default();
    for (id, rows) in by_bill {
        let _lock = a.lock_record(id).await;
        let e = match enter(&a, &c, id, &rows, &input.pick, input.now).await {
            Ok(e) => e,
            Err(e) => {
                failed.push(json!({"invoiceId": id, "error": refusal(e)?}));
                continue;
            }
        };
        saved += rows.len();
        words.extend(e.words);
        index_records(&a, &e.commission);
        if e.changed && e.bill.status != "draft" {
            emit_shared(&a, "", &e.bill);
        }
        // Saved after touch, with nothing left to wait for: the invoice is confirmed now. When it cannot be (stock is
        // short), its touches stay entered and it stays Pending, for somebody to look at.
        if e.bill.after_touch && e.bill.touch_wait == 0 && e.bill.status == "draft" {
            match issue(&a, &c, id).await {
                Ok(()) => confirmed.push(e.bill.code.clone()),
                Err(e2) => words.push(format!("{} stays Pending: {}", e.bill.code, refusal(e2)?)),
            }
        }
    }
    if saved == 0 {
        let first = failed.first().and_then(|f| f["error"].as_str()).unwrap_or("The touches could not be saved").to_string();
        return Err(fail(422, first));
    }
    // The bills, their stock and their parties changed: every open page asks for them again.
    live::changed(&a, c.tenant(), "records", c.header("x-tab"));
    crate::general::store::check_low_soon(&a, c.tenant());
    let mut message = if saved == 1 { "Touch saved".to_string() } else { format!("{saved} touches saved") };
    if !confirmed.is_empty() {
        message += &format!(". Confirmed: {}", confirmed.join(", "));
    }
    ok(200, &message, &json!({"words": words, "confirmed": confirmed, "failed": failed}))
}

/// refusal is why an invoice's answers were refused, in words; a fault of the server's own goes on as one.
fn refusal(e: E) -> Result<String, axum::response::Response> {
    match e {
        E::Biz(m) | E::Http(_, m) => Ok(m),
        E::Db(d) if d.is_no_docs() => Ok("This invoice was deleted or settled".into()),
        e => Err(e.into()),
    }
}

/// enter saves one invoice's answers, and gives the lines that are now known their touch.
async fn enter(a: &A, c: &Ctx, id: &str, rows: &[&Answer], pick: &str, at_once: bool) -> Result<Entered, E> {
    audit::tx(a, || async move {
        let tid = c.tenant();
        let before = get_record(a, tid, "invoices", id).await?;
        let mut r = before.clone();
        let s = settings_for(a, tid).await?;
        let mut words = Vec::new();
        // Which lines got an answer, and the touch a line goes back to when its answer is taken back.
        let (mut lines, mut back): (Vec<usize>, HashMap<usize, i64>) = Default::default();
        for row in rows {
            let Some((i, j)) = r.lines.iter().enumerate().find_map(|(i, l)| l.tests.iter().position(|t| t.id == row.test_id).map(|j| (i, j))) else {
                return Err(biz(format!("A sample of {} is no longer on the invoice; reload the page", r.code)));
            };
            let t = &mut r.lines[i].tests[j];
            if let Some(note) = &row.note {
                t.note = clean_note(note)?;
            }
            if let Some(images) = &row.images {
                check_photos(images)?;
                valid_images(a, tid, images).await?;
                t.images = images.clone();
            }
            if t.was_bps != 0 && (row.undo || row.touch_bps == Some(0)) {
                back.insert(i, t.was_bps);
            }
            if row.undo {
                (t.touch_bps, t.done) = (0, String::new());
            } else if let Some(touch) = row.touch_bps {
                if !(0..=10000).contains(&touch) {
                    return Err(biz("A touch is between 0.01 and 100%"));
                }
                if !row.done.is_empty() && !valid_day(&row.done) {
                    return Err(biz("Enter the day the touch came"));
                }
                (t.touch_bps, t.done) = (touch, if row.done.is_empty() { today() } else { row.done.clone() });
            } else {
                continue;
            }
            if !lines.contains(&i) {
                lines.push(i);
            }
        }
        let mut changed = false;
        for i in lines {
            let last = rows.iter().rev().find_map(|x| x.touch_bps.filter(|t| *t > 0 && r.lines[i].tests.iter().any(|y| y.id == x.test_id)));
            // A line that took its touch before every place had answered goes on doing so: a corrected answer counts at once.
            let early = !back.contains_key(&i) && r.lines[i].tests.iter().any(|t| t.was_bps != 0);
            let (touch, found) = match answered(&r.lines[i].tests, pick, at_once || early, last) {
                Some(t) => (t, true),
                // Taken back: the line has the touch it was saved with again. One saved without any goes back to none
                // while nothing is posted at it.
                None => match back.get(&i) {
                    Some(&was) if was > 0 || r.status == "draft" => (was.max(0), false),
                    _ => continue,
                },
            };
            let was = if r.lines[i].touch_bps > 0 { r.lines[i].touch_bps } else { -1 };
            for t in &mut r.lines[i].tests {
                t.was_bps = match (found, t.was_bps) {
                    (false, _) => 0,
                    (true, 0) => was,
                    (true, kept) => kept,
                };
            }
            changed |= retouch(a, c, &s, &mut r, i, touch, &mut words).await?;
        }
        count_tests(&mut r);
        let commission = settle_change(a, c, &before, &mut r).await?;
        validate_record(&r)?;
        r.updated_at = now();
        save_record(a, &r).await?;
        ch(a, c, "entered touch", "invoices", &r.id, &detail(&r, &before), Some(&before), Some(&r)).await?;
        Ok::<_, E>(Entered { bill: r, commission, words, changed })
    })
    .await
}

/// answered is the touch a line's samples found, once they have all come back (or at once); None while one is waited for, or
/// when none of them found any.
fn answered(tests: &[TouchTest], pick: &str, at_once: bool, last: Option<i64>) -> Option<i64> {
    if !at_once && tests.iter().any(|t| t.done.is_empty()) {
        return None;
    }
    let found: Vec<i64> = tests.iter().filter(|t| !t.done.is_empty() && t.touch_bps > 0).map(|t| t.touch_bps).collect();
    let n = found.len() as i64;
    match pick {
        _ if n == 0 => None,
        "low" => found.into_iter().min(),
        "high" => found.into_iter().max(),
        "last" if last.is_some() => last,
        _ => Some((found.iter().sum::<i64>() + n / 2) / n),
    }
}

/// detail is what the activity log says of an invoice's answers: each line whose touch changed.
fn detail(r: &Record, before: &Record) -> String {
    let moved: Vec<String> = r.lines.iter().zip(&before.lines).filter(|(l, b)| l.touch_bps != b.touch_bps).map(|(l, b)| format!("{} {} → {}", l.description, percent(b.touch_bps), percent(l.touch_bps))).collect();
    if moved.is_empty() {
        r.code.clone()
    } else {
        format!("{} · {}", r.code, moved.join(", "))
    }
}

fn percent(bps: i64) -> String {
    if bps == 0 {
        return "no touch".into();
    }
    format!("{:.2}", bps as f64 / 100.0)
}

/// retouch gives line i of an invoice the touch it was found to have, and says whether the line changed. On a confirmed one
/// the goods that came in with it move to that touch in stock and on their racks, as far as they are still there: what was
/// sold since went out, and was billed, at the touch it had then.
async fn retouch(a: &A, c: &Ctx, s: &Settings, r: &mut Record, i: usize, touch: i64, words: &mut Vec<String>) -> Result<bool, E> {
    let out = invoice_sign(type_of(&r.kind_type)) > 0;
    let (posted, metal) = (r.status != "draft", r.metal.to_string());
    let line = &r.lines[i];
    let (was, stored) = (line.touch_bps, line.stock_touch());
    let mut next = line.clone();
    if out {
        // Goods sold or sent back left stock at the touch they were kept at; only what is billed changes.
        if touch > 0 {
            next.stock_touch_bps = stored;
        }
    } else {
        next.stock_touch_bps = touch;
        if posted && stored != touch {
            move_touch(a, c, r, i, stored, touch, words).await?;
        }
    }
    // A bill the other business has accepted stays as both agreed on it; the stock is the company's own to correct.
    if r.aes_accept.is_none() {
        next.touch_bps = touch;
        next.fine_mg = round_fine(raw_fine(&next), fine_step(s, &metal));
        if next.rate_type == "retail" {
            price_retail(&mut next, gram_step(s, &metal))?;
        }
    } else if was != touch {
        words.push(format!("{} is accepted on AES, so it keeps {} on the bill", r.code, percent(was)));
    }
    if next.stock_touch_bps == next.touch_bps {
        next.stock_touch_bps = 0;
    }
    let changed = next.touch_bps != was || next.stock_touch_bps != r.lines[i].stock_touch_bps;
    let repriced = next.amount_paise != r.lines[i].amount_paise;
    r.lines[i] = next;
    if repriced {
        retotal(r)?;
    }
    Ok(changed)
}

/// move_touch moves what is left of the goods line i brought in from one touch to another, in stock and on the racks.
async fn move_touch(a: &A, c: &Ctx, r: &Record, i: usize, from: i64, to: i64, words: &mut Vec<String>) -> Result<(), E> {
    let (tid, line) = (c.tenant(), &r.lines[i]);
    // A line only typed, or whose product is gone, has no stock.
    let Ok(product) = get_record(a, tid, "products", &line.product_id).await else { return Ok(()) };
    let came = line.in_stock(line.net_weight_mg, false);
    let held = stock_at(&product, from).weight_mg;
    let weight = came.min(held);
    if weight < came {
        words.push(format!("{} of {} was used since at {}, and stays at that touch", grams(came - weight), product.name, percent(from)));
    }
    if weight == 0 {
        return Ok(());
    }
    let note = format!("{} · {}{} is{}", r.code, product.code, touch_at(from), touch_at(to));
    move_racks(a, c, line, &product, (from, to), (weight, held), &note).await?;
    if !move_stock(a, tid, &product.id, to, weight, 0).await? || !move_stock(a, tid, &product.id, from, -weight, 0).await? {
        return Err(biz(format!("The stock of {} changed while saving; try again", product.name)));
    }
    let after = get_record(a, tid, "products", &product.id).await?;
    ch(a, c, "stock moved", "products", &product.id, &note, Some(&product), Some(&after)).await?;
    trim_racks(a, c, &after, from, &note).await
}

/// move_racks gives the racks' part of those goods the new touch: first what is on the line's own rack, where they were put,
/// then what other racks hold beyond the stock that stays at the old touch.
async fn move_racks(a: &A, c: &Ctx, line: &Line, product: &Record, (from, to): (i64, i64), (weight, held): (i64, i64), note: &str) -> Result<(), E> {
    let (mut racks, racked) = rack_lines(a, c.tenant(), &product.id, from).await?;
    racks.sort_by_key(|x| x.rack_id != line.rack_id);
    let (mut left, mut on_racks) = (weight, racked.weight_mg);
    for x in &racks {
        let own = !line.rack_id.is_empty() && x.rack_id == line.rack_id;
        let take = if own { left } else { left.min(on_racks - (held - weight)) }.min(x.weight_mg).max(0);
        // The pieces of a rack line go with the last of its weight; before that, those of the bill's line do.
        let pieces = if take > 0 && take == x.weight_mg {
            x.pieces
        } else if own {
            line.pieces.min(x.pieces)
        } else {
            0
        };
        if take == 0 && pieces == 0 {
            continue;
        }
        retouch_rack(a, c, &RackShift { rack_id: &x.rack_id, product_id: &product.id, from, to, weight_mg: take, pieces }, note).await?;
        left -= take;
        on_racks -= take;
    }
    Ok(())
}

fn grams(mg: i64) -> String {
    format!("{:.3} g", mg as f64 / 1000.0)
}

/// settle_change posts what an invoice's new touches changed in its fine and amount to its party, and to the partner who
/// earns on it; it answers the partner's entries. The rest of the bill's balance stays as it was posted.
async fn settle_change(a: &A, c: &Ctx, before: &Record, r: &mut Record) -> Result<Vec<Record>, E> {
    let fine = |r: &Record| r.lines.iter().map(|l| l.fine_mg).sum::<i64>();
    let (paise, mg) = (r.amount_paise - before.amount_paise, fine(r) - fine(before));
    if r.status == "draft" || (paise == 0 && mg == 0 && r.lines.iter().zip(&before.lines).all(|(l, b)| l.touch_bps == b.touch_bps)) {
        return Ok(Vec::new());
    }
    if r.paid_paise > r.amount_paise {
        return Err(biz(format!("More is paid on {} than it would come to at this touch: edit or delete its payments first", r.code)));
    }
    if r.paid_paise > 0 && paise != 0 {
        r.status = if r.paid_paise == r.amount_paise { "paid" } else { "partial" }.into();
    }
    if paise != 0 || mg != 0 {
        let sign = invoice_sign(type_of(&r.kind_type));
        let (paise, mg) = (sign * paise, sign * mg);
        post_balance(a, c, &r.customer_id, &format!("{} · touch", r.code), r.metal.as_str(), paise, mg).await?;
        if let Some(b) = &mut r.balance {
            b.after_paise += paise;
            b.after_fine_mg += mg;
        }
    }
    share_invoice(a, c.tenant(), r).await?;
    if paise == 0 || r.affiliate_id.is_empty() {
        return Ok(Vec::new());
    }
    price_affiliate(a, c, r, Some(before)).await?;
    sync_commission(a, c, r, true).await
}

// ----- the Pending touch page -----

/// list_tests: GET /api/touch?state=waiting|done&metal=&after= lists the invoices with samples that wait, oldest first, or
/// with answers, newest first and a page at a time: each with the lines that were given for touch, and the places.
pub async fn list_tests(a: A, c: Ctx) -> Res {
    let waiting = c.query_or("state", "waiting") == "waiting";
    let mut filter = merge(&live_scope(c.tenant()), if waiting { doc! {"t_wait": {"$gt": 0}} } else { doc! {"t_n": {"$gt": 0}, "lines.tests.done": {"$gt": ""}} });
    if !c.query("metal").is_empty() {
        filter.insert("c", Metal::from(c.query("metal")).bson());
    }
    // after is the date and ID of the last invoice of the page before.
    if let Some((day, id)) = c.query("after").split_once('_').filter(|(d, _)| valid_day(d)) {
        filter.insert("$or", vec![doc! {"date": {"$lt": day}}, doc! {"date": day, "_id": {"$gt": id}}]);
    }
    let sort = if waiting { doc! {"date": 1, "_id": 1} } else { doc! {"date": -1, "_id": 1} };
    let limit = if waiting { 5 * PAGE } else { PAGE };
    let (rows, places) = tokio::join!(find_records(&a, "invoices", filter, FindOpts::new().sort(sort).limit(limit)), places_of(&a, c.tenant()));
    let (mut rows, places) = (rows.map_err(E::from)?, places?);
    let next = rows.last().filter(|_| !waiting && rows.len() as i64 == limit).map(|r| format!("{}_{}", r.date, r.id)).unwrap_or_default();
    with_names(&a, &mut rows).await;
    let bills: Vec<Value> = rows.iter().map(row_of).collect();
    ok(200, "Touch", &json!({"bills": bills, "places": places, "next": next}))
}

/// row_of is what the page shows of an invoice: its lines given for touch, each by its place on the bill.
fn row_of(r: &Record) -> Value {
    let lines: Vec<Value> = r
        .lines
        .iter()
        .enumerate()
        .filter(|(_, l)| !l.tests.is_empty())
        .map(|(i, l)| {
            json!({
                "at": i, "description": l.description, "productId": l.product_id, "weightMg": l.weight_mg, "netWeightMg": l.net_weight_mg, "fineMg": l.fine_mg, "touchBps": l.touch_bps,
                "stockTouchBps": l.stock_touch_bps, "rackName": l.rack_name, "tests": l.tests,
            })
        })
        .collect();
    json!({
        "id": r.id, "code": r.code, "date": r.date, "type": type_of(&r.kind_type), "status": r.status, "metal": r.metal, "customerId": r.customer_id, "customerName": r.customer_name,
        "afterTouch": r.after_touch, "waiting": r.touch_wait, "accepted": r.aes_accept.is_some(), "lines": lines,
    })
}

// ----- the places -----

async fn places_of(a: &A, tid: &str) -> Result<Vec<Place>, E> {
    Ok(a.db.collection("touch_places").find_as::<Place>(doc! {"tid": tid}, FindOpts::new().sort(doc! {"low": 1}).limit(2 * MAX_PLACES)).await?)
}

/// places_by_id reads the places samples name. One taken off the list still counts for the samples it has.
async fn places_by_id(a: &A, tid: &str, ids: HashSet<String>) -> Result<BTreeMap<String, Place>, E> {
    if ids.is_empty() {
        return Ok(BTreeMap::new());
    }
    let ids: Vec<String> = ids.into_iter().collect();
    let found: Vec<Place> = a.db.collection("touch_places").find_as(doc! {"tid": tid, "_id": {"$in": ids}}, FindOpts::new()).await?;
    Ok(found.into_iter().map(|p| (p.id.clone(), p)).collect())
}

/// list_places: GET /api/touch/places, the company's touch places by name.
pub async fn list_places(a: A, c: Ctx) -> Res {
    let places = places_of(&a, c.tenant()).await?;
    ok(200, &format!("{} places", places.len()), &places)
}

fn mine(c: &Ctx) -> Document {
    doc! {"_id": c.param("id"), "tid": c.tenant()}
}

async fn find_place(a: &A, c: &Ctx) -> Result<Place, E> {
    a.db.collection("touch_places").find_one_as::<Place>(mine(c), FindOpts::new()).await?.ok_or_else(|| E::Http(404, "This touch place was deleted".into()))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct PlaceIn {
    name: String,
}

/// save_place: POST /api/touch/places {name} adds a place, PATCH /api/touch/places/:id renames one. A place added again after
/// it was deleted is the same one, with the tests it did.
pub async fn save_place(a: A, c: Ctx) -> Res {
    let i: PlaceIn = c.bind("Send the place as JSON")?;
    let name = title_words(&short_text(&i.name, 81));
    if name.chars().count() > 80 || !name.chars().any(char::is_alphanumeric) {
        return Err(biz("Enter the touch place's name in up to 80 characters").into());
    }
    let low = name.to_lowercase();
    // Two people adding at once must not make the same place twice, or pass the limit together.
    let _lock = a.lock_tenant(c.tenant()).await;
    let col = a.db.collection("touch_places");
    let mut before = if c.param("id").is_empty() { None } else { Some(find_place(&a, &c).await?) };
    let same: Option<Place> = col.find_one_as(doc! {"tid": c.tenant(), "low": &low}, FindOpts::new()).await.map_err(E::from)?;
    match same {
        Some(x) if before.is_none() && x.gone => before = Some(x),
        Some(x) if before.as_ref().is_none_or(|b| b.id != x.id) => return Err(biz(format!("There is a touch place {} already", x.name)).into()),
        _ => {}
    }
    if before.as_ref().is_none_or(|b| b.gone) && col.count(doc! {"tid": c.tenant(), "gone": {"$ne": true}}).await.map_err(E::from)? >= MAX_PLACES {
        return Err(fail(409, format!("A company keeps up to {MAX_PLACES} touch places; delete some first")));
    }
    let r = Place {
        id: before.as_ref().map(|b| b.id.clone()).unwrap_or_else(new_id),
        tenant_id: c.tenant().to_string(),
        name,
        low,
        gone: false,
        created_at: before.as_ref().map(|b| b.created_at).unwrap_or_else(now),
    };
    let action = if c.param("id").is_empty() { "created touch place" } else { "renamed touch place" };
    let (ar, cr, rr, br) = (&a, &c, &r, &before);
    audit::tx(&a, || async move {
        ar.db.collection("touch_places").replace_one(doc! {"_id": &rr.id, "tid": cr.tenant()}, to_doc(rr), br.is_none()).await?;
        audit::change(ar, cr, action, "touch", &rr.id, &rr.name, br.as_ref().map(audit::snap).as_ref(), Some(&audit::snap(rr))).await
    })
    .await?;
    ok(if before.is_some() { 200 } else { 201 }, &format!("{} saved", r.name), &r)
}

/// delete_place: DELETE /api/touch/places/:id takes a place off the list, unless a sample is still there.
pub async fn delete_place(a: A, c: Ctx) -> Res {
    let _lock = a.lock_tenant(c.tenant()).await;
    let r = find_place(&a, &c).await?;
    let there = merge(&live_scope(c.tenant()), doc! {"t_wait": {"$gt": 0}, "lines": {"$elemMatch": {"tests": {"$elemMatch": {"plc": &r.id, "done": {"$exists": false}}}}}});
    if a.db.collection("invoices").count_limit(there, 1).await.map_err(E::from)? > 0 {
        return Err(biz(format!("{} still has samples of yours: enter their touch, or close them, first", r.name)).into());
    }
    let after = Place { gone: true, ..r.clone() };
    let (ar, cr, rr, nr) = (&a, &c, &r, &after);
    audit::tx(&a, || async move {
        ar.db.collection("touch_places").replace_one(mine(cr), to_doc(nr), false).await?;
        audit::change(ar, cr, "deleted touch place", "touch", &rr.id, &rr.name, Some(&audit::snap(rr)), Some(&audit::snap(nr))).await
    })
    .await?;
    done(200, &format!("{} deleted", r.name))
}
