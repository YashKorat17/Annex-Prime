//! Purity: samples of an invoice's lines given to a place (an assay office, a refiner) to find their purity, and pieces
//! given for purity that are on no invoice. People read "purity" everywhere. The code and the stored data call the same
//! figure touch, the trade's word, which the app showed too before v2.14.
//!
//! Each sample is a TouchTest on its own line of the invoice: the place, the weight taken for it, photos, and later what
//! the place answered. So one invoice may have many products at many places, and one product several samples at several
//! places; the answers come in any order, and each changes only the line it is for.
//!
//! The weight of a sample leaves stock either way. Taken "before", it comes off what the invoice bills too; taken
//! "after", the invoice keeps its weight (Line::in_stock says what a line moves).
//!
//! An invoice does not wait for the answers. It is saved in one of three ways:
//! - confirmed, at the purity typed on its lines. The answer then corrects the line, the party's balance, the stock and the
//!   rack by the difference alone, so it does not matter that the bill is paid in part or that some of the stock is sold.
//! - Pending, which posts nothing. The answer fills in the line, and somebody confirms the invoice.
//! - after purity: Pending too, and the last answer confirms it by itself.
//!
//! A line given to several places takes its purity once they have all answered: the average, the lowest, the highest or the
//! last answer, as the person entering them chooses, or at once when they do not want to wait for the rest.
//!
//! Goods that come in may be kept in stock at another purity than the one they are billed at: some points above or below
//! it, said when the sample is given (Line::stock_plus_bps), or the stock's purity itself, typed with the answer.
//!
//! A Piece is a sample on no invoice: a customer's own, or goods of the company's stock. Goods of the stock move to the
//! purity they were found to have, as a purchase's do; of a customer's piece the purity is kept, and nothing else changes.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use bson::{doc, Document};
use serde::Deserialize;
use serde_json::{json, Value};

use super::metals::{fine_step, gram_step, is_imitation, known_metal, round_fine, settings_for, touch_at, MAX_WEIGHT};
use crate::db::FindOpts;
use crate::general::aes::{emit_shared, share_invoice};
use crate::general::guard::{require_read, require_write, take_seat};
use crate::general::industry::valid_phone;
use crate::general::ledger::{ch, change_stock, invoice_sign, move_stock, post_balance, price_affiliate, rack_lines, retouch_rack, stock_at, sync_commission, trim_racks, type_of, RackShift};
use crate::general::record_ops::issue;
use crate::general::records::{price_retail, raw_fine, retotal, valid_images, validate_record};
use crate::general::store::{find_records, get_record, index_records, live_scope, merge, mine, records_by_id, rev_of, save_record, with_names};
use crate::general::util::{new_id, now, past, short_text, title_words, today, valid_day};
use crate::general::web::{biz, done, fail, ok, Ctx, Res, E};
use crate::general::{audit, live, A};
use crate::m::{to_doc, Time};
use crate::mdl::{Line, Metal, Record, Settings, TouchTest};
use crate::model;

/// The most samples one line has, answers one request brings, places a company keeps, and invoices a page lists; and the
/// furthest stock is kept from the purity found.
const MAX_TESTS: usize = 10;
const MAX_ANSWERS: usize = 300;
const MAX_PLACES: i64 = 300;
const PAGE: i64 = 200;
const MAX_POINTS: i64 = 5000;
/// What the activity log calls the page a piece's stock moved from, where a bill's change says the bill's code.
const COUNTER: &str = "Purity Counter";

model! {
    /// Place is where a company gives samples for purity: its name, the number to call it at and where it is. low is its name
    /// in small letters: no two of a company differ only by capitals. gone: taken off the list, and kept for the tests it did,
    /// which still show its name.
    pub struct Place {
        id: String => "_id" o, "id";
        tenant_id: String => "tid" o, "-";
        name: String => "name" o, "name";
        low: String => "low" o, "-";
        phone: String => "phone" o, "phone" o;
        location: String => "loc" o, "location" o;
        gone: bool => "gone" o, "gone" o;
        created_at: Time => "c_at" o, "createdAt";
    }
}

model! {
    /// Piece is a sample on no invoice. lines holds one line, as a purchase's would: what was given, its weight, and its one
    /// test, whose ID is the piece's own. One with a product is goods of the company's stock, at the purity stock kept them
    /// at. waits: its answer has not come. date is the day it was given.
    pub struct Piece {
        id: String => "_id" o, "id";
        tenant_id: String => "tid" o, "-";
        metal: Metal => "c" o, "metal";
        customer_id: String => "cus_id" o, "customerId";
        date: String => "date" o, "date";
        waits: bool => "wait", "waits";
        lines: Vec<Line> => "lines" o, "lines";
        created_at: Time => "c_at" o, "createdAt";
    }
}

impl Piece {
    /// as_bill is the piece as a purchase, which is how its answer moves stock (answer_lines): goods of the stock as one
    /// that is posted, and a customer's piece, which is in no stock, as one that is not.
    fn as_bill(&self) -> Record {
        let mut r = Record {
            id: self.id.clone(),
            tenant_id: self.tenant_id.clone(),
            kind: "touch".into(),
            kind_type: "purchase".into(),
            status: if self.is_stock() { "issued" } else { "draft" }.into(),
            code: COUNTER.into(),
            metal: self.metal.clone(),
            customer_id: self.customer_id.clone(),
            date: self.date.clone(),
            lines: self.lines.clone(),
            ..Default::default()
        };
        count_tests(&mut r);
        r
    }

    /// is_stock says the piece is goods of the company's stock.
    fn is_stock(&self) -> bool {
        self.lines.iter().any(|l| !l.product_id.is_empty())
    }

    /// with is the piece with its line as an answer left it.
    fn with(&self, lines: Vec<Line>) -> Piece {
        Piece { waits: lines.iter().any(Line::waits), lines, ..self.clone() }
    }
}

/// comes_in says a bill brings its goods into stock.
fn comes_in(r: &Record) -> bool {
    invoice_sign(type_of(&r.kind_type)) < 0
}

// ----- the samples of an invoice, as its form sends them -----

/// clean_tests readies the samples on a bill's lines before price_lines counts them, and says how many wait. The form says
/// what was given, where and how much was taken. What a place answered is entered on the Purity Counter alone: an answer
/// a form sends counts for nothing, and those the bill has stay. was is the bill before the change, with the revision its
/// form was opened on.
pub async fn clean_tests(a: &A, c: &Ctx, r: &mut Record, was: Option<(&Record, &str)>) -> Result<(), E> {
    let tid = c.tenant();
    (r.touch_wait, r.touch_tests) = (0, 0);
    // Points for stock are for a product that comes in and has samples. Once one of its purities is typed, the line says
    // them itself; until then they are kept as they were given.
    let keeps = r.kind == "invoices" && comes_in(r);
    for l in &mut r.lines {
        if !keeps || l.tests.is_empty() || l.product_id.is_empty() {
            l.stock_plus_bps = 0;
        } else if l.touch_bps > 0 {
            l.stock_plus_bps = l.stock_touch() - l.touch_bps;
        } else if l.stock_touch_bps > 0 {
            l.stock_plus_bps = 0;
        } else if past(l.stock_plus_bps, MAX_POINTS) {
            return Err(biz("Points for stock are up to 50 above or below the purity"));
        }
    }
    // Only invoices are given for touch, of a metal that has one.
    if r.lines.iter().all(|l| l.tests.is_empty()) && was.is_none_or(|(b, _)| b.touch_tests == 0) {
        r.after_touch = false;
        return Ok(());
    }
    if r.kind != "invoices" || is_imitation(&settings_for(a, tid).await?, r.metal.as_str()) {
        for l in &mut r.lines {
            l.tests.clear();
            l.stock_plus_bps = 0;
        }
        r.after_touch = false;
        return Ok(());
    }
    let had: HashMap<&str, &TouchTest> = was.map(|(b, _)| b.lines.iter().flat_map(|l| &l.tests).map(|t| (t.id.as_str(), t)).collect()).unwrap_or_default();
    // An answer that came in while the form was open has changed the bill under it: saving the form would bring the old
    // touch back.
    let sent: HashMap<&str, &TouchTest> = r.lines.iter().flat_map(|l| &l.tests).map(|t| (t.id.as_str(), t)).collect();
    let moved = was.is_some_and(|(b, rev)| !rev.is_empty() && rev != rev_of(b));
    if had.values().any(|t| !t.done.is_empty() && sent.get(t.id.as_str()).map_or(moved, |x| x.done.is_empty())) {
        return Err(E::Http(409, "A purity came in for this invoice while it was open here: open it again, so that its new purity is not lost".into()));
    }
    // Read from the lines and not from sent: new samples have no ID yet, so there only one of them is left.
    let asked: HashSet<String> = r.lines.iter().flat_map(|l| &l.tests).map(|t| t.place_id.clone()).collect();
    let places = places_by_id(a, tid, asked).await?;
    let (mut seen, mut photos): (HashSet<String>, Vec<String>) = (HashSet::new(), Vec::new());
    for l in &mut r.lines {
        if l.tests.len() > MAX_TESTS {
            return Err(biz(format!("A product is given to up to {MAX_TESTS} places at once")));
        }
        for t in &mut l.tests {
            // A line copied with its samples was not given again: the copy's are new ones, still to be answered.
            match had.get(t.id.as_str()).filter(|t| seen.insert(t.id.clone())) {
                Some(old) => {
                    (t.touch_bps, t.done) = (old.touch_bps, old.done.clone());
                    (t.was_bps, t.was_stock_bps, t.was_plus_bps) = (old.was_bps, old.was_stock_bps, old.was_plus_bps);
                    t.stock_only = if old.done.is_empty() { t.stock_only } else { old.stock_only };
                }
                None => {
                    (t.id, t.touch_bps, t.done) = (new_id(), 0, String::new());
                    (t.was_bps, t.was_stock_bps, t.was_plus_bps) = (0, 0, 0);
                }
            }
            // Goods that go out, or are not in products, have no purity of their own in stock.
            t.stock_only &= keeps && !l.product_id.is_empty();
            ready(t, &places)?;
            photos.extend(t.images.iter().cloned());
        }
    }
    photos.sort();
    photos.dedup();
    let old: Vec<String> = had.values().flat_map(|t| &t.images).cloned().collect();
    valid_images(a, c, &photos, &old).await?;
    count_tests(r);
    r.after_touch = r.after_touch && r.touch_wait > 0;
    Ok(())
}

/// ready checks a sample as it was given: its place, its weight, the day, its note and how many photos it has.
fn ready(t: &mut TouchTest, places: &BTreeMap<String, Place>) -> Result<(), E> {
    if !places.contains_key(&t.place_id) {
        return Err(biz("Choose the place each sample was given to for purity"));
    }
    if !(0..=MAX_WEIGHT).contains(&t.weight_mg) {
        return Err(biz("The weight of a purity sample is outside the supported range"));
    }
    if t.given.is_empty() {
        t.given = today();
    }
    if !valid_day(&t.given) {
        return Err(biz("Enter the day the sample was given for purity"));
    }
    t.note = clean_note(&t.note)?;
    t.name = short_text(&t.name, 120);
    check_photos(&t.images)
}

fn clean_note(s: &str) -> Result<String, E> {
    let note = s.trim().to_string();
    if note.chars().count() > 300 {
        return Err(biz("A note about a purity sample is up to 300 characters"));
    }
    Ok(note)
}

fn check_photos(ids: &[String]) -> Result<(), E> {
    if ids.len() > 8 {
        return Err(biz("A purity sample keeps up to 8 photos"));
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

/// Answer is what came of one sample; one without an invoice is a piece's, whose ID is its test's. touch_bps left out
/// changes only its photos and note, and 0 closes it without a purity; undo takes an answer back, and the sample waits
/// again. stock_bps is the purity stock keeps the goods at, when it was typed: without it their points say it (kept_at).
/// stock_only: the purity found is stock's alone, and the invoice keeps the one it is billed at; left out, it is used as the
/// product's purities were used before.
/// name, place_id and given correct how a sample was given: what it is called at any time, where and when while it waits.
#[derive(Deserialize, Default, Clone)]
#[serde(default, rename_all = "camelCase")]
struct Answer {
    invoice_id: String,
    test_id: String,
    touch_bps: Option<i64>,
    stock_bps: Option<i64>,
    done: String,
    note: Option<String>,
    images: Option<Vec<String>>,
    name: Option<String>,
    place_id: Option<String>,
    given: Option<String>,
    stock_only: Option<bool>,
    undo: bool,
}

impl Answer {
    /// says that the row brings a purity, closes a sample or takes an answer back; any other row only corrects the sample.
    fn answers(&self) -> bool {
        self.undo || self.touch_bps.is_some()
    }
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

/// answers_of reads a request's answers, and by_bill sorts them by the invoice or the piece (true) they are for.
fn answers_of(c: &Ctx) -> Result<Answers, axum::response::Response> {
    let input: Answers = c.bind("Send the purities as JSON")?;
    if input.rows.is_empty() || input.rows.len() > MAX_ANSWERS {
        return Err(biz(format!("Enter between 1 and {MAX_ANSWERS} purities at once")).into());
    }
    if !["", "avg", "low", "high", "last"].contains(&input.pick.as_str()) {
        return Err(biz("Choose the average, the lowest, the highest or the last purity").into());
    }
    Ok(input)
}

fn by_bill(input: &Answers) -> Vec<(bool, &str, Vec<&Answer>)> {
    let mut out: Vec<(bool, &str, Vec<&Answer>)> = Vec::new();
    for row in &input.rows {
        let own = row.invoice_id.is_empty();
        let id = if own { row.test_id.as_str() } else { row.invoice_id.as_str() };
        match out.iter_mut().find(|(o, x, _)| *o == own && *x == id) {
            Some((.., rows)) => rows.push(row),
            None => out.push((own, id, vec![row])),
        }
    }
    out
}

/// save_answers: POST /api/touch/results {rows: [{invoiceId, testId, touchBps, stockBps, done, note, images, name, placeId,
/// given, stockOnly, undo}], pick, now} enters what purity places answered, for any number of invoices and pieces at once. Each is saved by itself, so an
/// invoice that refuses (its answer would leave it over-paid) does not hold up the others: the reply says what became of each.
pub async fn save_answers(a: A, c: Ctx) -> Res {
    let input = answers_of(&c)?;
    let (mut words, mut confirmed, mut failed, mut saved): (Vec<String>, Vec<String>, Vec<Value>, usize) = Default::default();
    for (own, id, rows) in by_bill(&input) {
        let _lock = a.lock_record(id).await;
        let (ar, cr, rr, ir) = (&a, &c, &rows, &input);
        let e = match audit::tx(&a, || async move { if own { enter_piece(ar, cr, id, rr, ir).await } else { enter(ar, cr, id, rr, ir).await } }).await {
            Ok(e) => e,
            Err(e) => {
                failed.push(json!({"invoiceId": id, "error": refusal(e)?}));
                continue;
            }
        };
        saved += rows.len();
        words.extend(e.words);
        if own {
            continue;
        }
        index_records(&a, &e.commission);
        if e.changed && e.bill.status != "draft" {
            emit_shared(&a, "", &e.bill);
        }
        // Saved after purity, with nothing left to wait for: the invoice is confirmed now. When it cannot be (stock is
        // short), its purities stay entered and it stays Pending, for somebody to look at.
        if e.bill.after_touch && e.bill.touch_wait == 0 && e.bill.status == "draft" {
            match issue(&a, &c, id).await {
                Ok(()) => confirmed.push(e.bill.code.clone()),
                Err(e2) => words.push(format!("{} stays Pending: {}", e.bill.code, refusal(e2)?)),
            }
        }
    }
    if saved == 0 {
        let first = failed.first().and_then(|f| f["error"].as_str()).unwrap_or("The purities could not be saved").to_string();
        return Err(fail(422, first));
    }
    // The bills, their stock and their parties changed: every open page asks for them again.
    stock_moved(&a, &c);
    let mut message = match saved {
        _ if !input.rows.iter().any(Answer::answers) => "Sample saved".to_string(),
        1 => "Purity saved".to_string(),
        n => format!("{n} purities saved"),
    };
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

/// enter saves one invoice's answers, and gives the lines that are now known their touch. It runs in a transaction.
async fn enter(a: &A, c: &Ctx, id: &str, rows: &[&Answer], how: &Answers) -> Result<Entered, E> {
    let tid = c.tenant();
    let before = get_record(a, tid, "invoices", id).await?;
    let mut r = before.clone();
    let s = settings_for(a, tid).await?;
    let mut words = Vec::new();
    let changed = answer_lines(a, c, &s, &mut r, rows, how, &mut words).await?;
    count_tests(&mut r);
    let commission = settle_change(a, c, &before, &mut r).await?;
    validate_record(&r)?;
    r.updated_at = now();
    save_record(a, &r).await?;
    ch(a, c, action_of(rows), "invoices", &r.id, &detail(&r, &before), Some(&before), Some(&r)).await?;
    Ok(Entered { bill: r, commission, words, changed })
}

/// enter_piece saves what came of a piece on no invoice. It runs in a transaction.
async fn enter_piece(a: &A, c: &Ctx, id: &str, rows: &[&Answer], how: &Answers) -> Result<Entered, E> {
    let before = find_piece(a, c, id).await?;
    let mut r = before.as_bill();
    let s = settings_for(a, c.tenant()).await?;
    let mut words = Vec::new();
    let changed = answer_lines(a, c, &s, &mut r, rows, how, &mut words).await?;
    keep_piece(a, c, action_of(rows), &detail(&r, &before.as_bill()), Some(&before), &before.with(r.lines.clone())).await?;
    Ok(Entered { bill: r, commission: Vec::new(), words, changed })
}

/// action_of is what the activity log calls it.
fn action_of(rows: &[&Answer]) -> &'static str {
    if rows.iter().any(|x| x.answers()) { "entered purity" } else { "changed purity sample" }
}

// ----- what a purity would change, before it is saved -----

/// check_answers: POST /api/touch/check, with the body of /api/touch/results, answers what those purities would change and
/// saves nothing: for each invoice or piece {invoiceId, code, customerName, error} or its effects, one for each record that
/// would be another afterwards: the invoice itself, the party's balance, the stock, the racks, the partner's commission.
/// Each is worked out by entering the purities for real in a transaction that is then given up, so the page says beforehand
/// what saving does, and not what somebody thought it does. What the person's role does not open is left out.
pub async fn check_answers(a: A, c: Ctx) -> Res {
    let input = answers_of(&c)?;
    let mut out: Vec<Value> = Vec::new();
    for (own, id, rows) in by_bill(&input) {
        let _lock = a.lock_record(id).await;
        let (ar, cr, rr, ir) = (&a, &c, &rows, &input);
        let tried = audit::rehearse(&a, || async move {
            let e = if own { enter_piece(ar, cr, id, rr, ir).await? } else { enter(ar, cr, id, rr, ir).await? };
            let after = read_touched(ar, cr, audit::touched()).await?;
            Ok((e, after))
        })
        .await;
        let (e, after) = match tried {
            Ok(x) => x,
            Err(e) => {
                out.push(json!({"invoiceId": id, "error": refusal(e)?}));
                continue;
            }
        };
        let before = read_touched(&a, &c, after.iter().map(|(k, i, _)| (k.clone(), i.clone())).collect()).await?;
        let mut bill = [e.bill];
        with_names(&a, &mut bill).await;
        let [bill] = bill;
        // The other business gets the invoice again only when what it says has changed, and not for stock's own purity.
        let other = before.iter().zip(&after).any(|((_, _, was), (k, _, is))| {
            k == "invoices" && was.as_ref().zip(is.as_ref()).is_some_and(|(b, r)| b.amount_paise != r.amount_paise || r.lines.iter().zip(&b.lines).any(|(l, o)| l.touch_bps != o.touch_bps))
        });
        let effects: Vec<Value> = before.iter().zip(&after).filter_map(|((kind, id, was), (.., is))| effect(kind, id, bill.metal.as_str(), was.as_ref(), is.as_ref())).collect();
        out.push(json!({
            "invoiceId": id, "code": if own { "" } else { bill.code.as_str() }, "name": bill.lines.first().map_or("", |l| l.description.as_str()), "customerName": bill.customer_name,
            "posted": bill.status != "draft", "confirms": bill.after_touch && bill.touch_wait == 0 && bill.status == "draft", "shared": other && bill.status != "draft" && !bill.aes_to.is_empty(),
            "words": e.words, "effects": effects,
        }));
    }
    ok(200, "Nothing is saved yet", &out)
}

/// What a check shows a change of, in the order it is read.
const SHOWN: [&str; 6] = ["invoices", "customers", "products", "racks", "works", "employees"];

type Touched = Vec<(String, String, Option<Record>)>;

/// read_touched reads the records a change touched, of the kinds a check shows and the person may open.
async fn read_touched(a: &A, c: &Ctx, touched: Vec<(String, String)>) -> Result<Touched, E> {
    let mut out = Vec::new();
    for kind in SHOWN.into_iter().filter(|k| require_read(c, k).is_ok()) {
        let ids: Vec<String> = touched.iter().filter(|(k, _)| k == kind).map(|(_, id)| id.clone()).collect();
        let mut found = records_by_id(a, c.tenant(), kind, &ids).await?;
        // A partner's commission is called by the partner, and a rack's goods by their product: both are named for a reply alone.
        if matches!(kind, "works" | "racks") {
            let mut rows: Vec<Record> = found.into_values().collect();
            with_names(a, &mut rows).await;
            found = rows.into_iter().map(|r| (r.id.clone(), r)).collect();
        }
        out.extend(ids.into_iter().map(|id| (kind.to_string(), id.clone(), found.remove(&id))));
    }
    Ok(out)
}

/// effect is what differs of one record, as rows {label, of, touchBps, unit, from, to}; None when nothing a person reads does.
/// unit says how the page writes from and to: bps a purity, mg a weight, paise money, status a bill's state.
fn effect(kind: &str, id: &str, metal: &str, was: Option<&Record>, is: Option<&Record>) -> Option<Value> {
    let none = Record::default();
    let (b, r) = (was.unwrap_or(&none), is.unwrap_or(&none));
    let mut rows: Vec<Value> = Vec::new();
    let mut row = |label: &str, of: &str, touch: i64, unit: &str, from: i64, to: i64| {
        if from != to {
            rows.push(json!({"label": label, "of": of, "touchBps": touch, "unit": unit, "from": from, "to": to}));
        }
    };
    match kind {
        "invoices" => {
            for (l, o) in r.lines.iter().zip(&b.lines) {
                row("Purity", &l.description, 0, "bps", o.touch_bps, l.touch_bps);
                row(if comes_in(r) { "In stock at" } else { "From stock at" }, &l.description, 0, "bps", o.stock_touch(), l.stock_touch());
            }
            let fine = |r: &Record| r.lines.iter().map(|l| l.fine_mg).sum::<i64>();
            row("Fine", "", 0, "mg", fine(b), fine(r));
            row("Amount", "", 0, "paise", b.amount_paise, r.amount_paise);
        }
        "customers" => {
            row("Fine balance", "", 0, "mg", b.closing_fine_of(metal), r.closing_fine_of(metal));
            row("Balance", "", 0, "paise", b.closing_amount_of(metal), r.closing_amount_of(metal));
        }
        "employees" => row("Balance", "", 0, "paise", b.closing_paise, r.closing_paise),
        "works" => row("Commission", "", 0, "paise", b.amount_paise, r.amount_paise),
        "products" => {
            let at: BTreeSet<i64> = b.stocks.iter().chain(&r.stocks).map(|s| s.touch_bps).collect();
            for t in at {
                row("In stock", "", t, "mg", stock_at(b, t).weight_mg, stock_at(r, t).weight_mg);
            }
        }
        _ => {
            let on = |r: &Record, p: &str, t: i64| r.rack_items.iter().filter(|x| x.product_id == p && x.touch_bps == t).map(|x| x.weight_mg).sum::<i64>();
            let at: BTreeMap<(&str, i64), &str> = b.rack_items.iter().chain(&r.rack_items).map(|x| ((x.product_id.as_str(), x.touch_bps), x.product_name.as_str())).collect();
            for ((p, t), name) in at {
                row("On the rack", name, t, "mg", on(b, p, t), on(r, p, t));
            }
        }
    }
    if kind == "invoices" && b.status != r.status {
        rows.push(json!({"label": "Status", "of": "", "touchBps": 0, "unit": "status", "from": b.status, "to": r.status}));
    }
    let named = is.or(was)?;
    let name = match kind {
        "invoices" => &named.code,
        "works" => &named.customer_name,
        _ => &named.name,
    };
    (!rows.is_empty()).then(|| json!({"kind": kind, "id": id, "name": name, "rows": rows}))
}

/// answer_lines enters rows on the samples of r's lines, and gives each line that is now known its touch, on the bill and in
/// stock. It says whether any line changed.
async fn answer_lines(a: &A, c: &Ctx, s: &Settings, r: &mut Record, rows: &[&Answer], how: &Answers, words: &mut Vec<String>) -> Result<bool, E> {
    // Which lines got an answer, and the sample that says what a line goes back to when its answer is taken back.
    let (mut lines, mut back): (Vec<usize>, HashMap<usize, TouchTest>) = Default::default();
    for row in rows {
        let Some((i, j)) = r.lines.iter().enumerate().find_map(|(i, l)| l.tests.iter().position(|t| t.id == row.test_id).map(|j| (i, j))) else {
            return Err(biz(format!("A sample of {} is no longer on the invoice; reload the page", r.code)));
        };
        let t = &mut r.lines[i].tests[j];
        if let Some(note) = &row.note {
            t.note = clean_note(note)?;
        }
        if let Some(name) = &row.name {
            t.name = short_text(name, 120);
        }
        if row.place_id.is_some() || row.given.is_some() {
            if !t.done.is_empty() {
                return Err(biz("Its purity came already: take it back first, and then change where or when the sample was given"));
            }
            (t.place_id, t.given) = (row.place_id.clone().unwrap_or_else(|| t.place_id.clone()), row.given.clone().unwrap_or_else(|| t.given.clone()));
            ready(t, &places_by_id(a, c.tenant(), HashSet::from([t.place_id.clone()])).await?)?;
        }
        if let Some(images) = &row.images {
            check_photos(images)?;
            valid_images(a, c, images, &t.images).await?;
            t.images = images.clone();
        }
        if t.was_bps != 0 && (row.undo || row.touch_bps == Some(0)) {
            back.insert(i, t.clone());
        }
        if row.undo {
            (t.touch_bps, t.done) = (0, String::new());
        } else if let Some(touch) = row.touch_bps {
            if !(0..=10000).contains(&touch) {
                return Err(biz("A purity is between 0.01 and 100%"));
            }
            if !row.done.is_empty() && !valid_day(&row.done) {
                return Err(biz("Enter the day the purity came"));
            }
            (t.touch_bps, t.done) = (touch, if row.done.is_empty() { today() } else { row.done.clone() });
        } else {
            // A sample that waits is corrected: how its product's purity is used is said of all the places that have it.
            if let Some(only) = row.stock_only.filter(|_| t.done.is_empty()) {
                let can = comes_in(r) && !row.invoice_id.is_empty() && !r.lines[i].product_id.is_empty();
                r.lines[i].tests.iter_mut().filter(|t| t.done.is_empty()).for_each(|t| t.stock_only = only && can);
            }
            continue;
        }
        if !lines.contains(&i) {
            lines.push(i);
        }
    }
    let mut changed = false;
    for i in lines {
        let l = &r.lines[i];
        let mine: Vec<&Answer> = rows.iter().rev().filter(|x| l.tests.iter().any(|t| t.id == x.test_id)).copied().collect();
        let last = mine.iter().find_map(|x| x.touch_bps.filter(|t| *t > 0));
        // A line that took its touch before every place had answered goes on doing so: a corrected answer counts at once.
        let early = !back.contains_key(&i) && l.tests.iter().any(|t| t.was_bps != 0);
        // Only a product that comes in is kept at a purity of its own; anything else has the one it is billed at.
        let keeps = comes_in(r) && !l.product_id.is_empty();
        // What is found may be for stock alone. The invoice then stays at the purity it is billed at, or goes back to the one it
        // had before its samples changed it.
        let was_only = l.tests.iter().any(|t| t.stock_only && t.was_bps != 0);
        let only = keeps && mine.iter().any(|x| !x.invoice_id.is_empty()) && mine.iter().find_map(|x| x.stock_only).unwrap_or_else(|| l.tests.iter().any(|t| t.stock_only));
        let billed = l.tests.iter().map(|t| t.was_bps).find(|t| *t > 0).unwrap_or(l.touch_bps);
        // The line remembers how far stock is from its purity, so that a corrected answer keeps the distance. Where the purity
        // was for stock alone, that distance is from the billed one and says nothing of the next answer.
        let (touch, stock, plus, found) = match answered(&l.tests, &how.pick, how.now || early, last) {
            Some(t) if keeps => {
                let stock = mine.iter().find_map(|x| x.stock_bps).unwrap_or_else(|| if was_only { t } else { kept_at(l, t) });
                if !(1..=10000).contains(&stock) {
                    return Err(biz(format!("{} would be in stock at {:.2}%: a purity is between 0.01 and 100%", l.description, stock as f64 / 100.0)));
                }
                if only && billed < 1 {
                    return Err(biz(format!("{} has no purity on the invoice yet, so the one that came cannot be for stock alone", l.description)));
                }
                let touch = if only { billed } else { t };
                (touch, stock, stock - touch, true)
            }
            Some(t) => (t, t, 0, true),
            // Taken back: the line is again as it was saved. One saved without a touch goes back to none while nothing is
            // posted at it.
            None => match back.get(&i) {
                Some(t) if t.was_bps > 0 || r.status == "draft" => {
                    let was = t.was_bps.max(0);
                    (was, if t.was_stock_bps > 0 { t.was_stock_bps } else { was }, t.was_plus_bps, false)
                }
                _ => continue,
            },
        };
        let was = (if l.touch_bps > 0 { l.touch_bps } else { -1 }, l.stock_touch_bps, l.stock_plus_bps);
        let l = &mut r.lines[i];
        l.stock_plus_bps = plus;
        for t in &mut l.tests {
            if !found {
                (t.was_bps, t.was_stock_bps, t.was_plus_bps) = (0, 0, 0);
            } else if t.was_bps == 0 {
                (t.was_bps, t.was_stock_bps, t.was_plus_bps) = was;
            }
            if found {
                t.stock_only = only;
            }
        }
        changed |= retouch(a, c, s, r, i, (touch, stock), words).await?;
    }
    Ok(changed)
}

/// kept_at is the purity a line's goods go into stock at once their samples found touch: the points given with the samples
/// above or below it, or the stock's purity itself where that was typed on the line while its own was not known yet.
fn kept_at(l: &Line, touch: i64) -> i64 {
    if l.stock_plus_bps == 0 && l.touch_bps == 0 && l.stock_touch_bps > 0 {
        l.stock_touch_bps
    } else {
        touch + l.stock_plus_bps
    }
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
    let stock = |l: &Line| if l.stock_touch_bps > 0 { format!(" (in stock {})", percent(l.stock_touch_bps)) } else { String::new() };
    let moved: Vec<String> = r
        .lines
        .iter()
        .zip(&before.lines)
        .filter(|(l, b)| l.touch_bps != b.touch_bps || l.stock_touch() != b.stock_touch())
        .map(|(l, b)| format!("{} {}{} → {}{}", l.description, percent(b.touch_bps), stock(b), percent(l.touch_bps), stock(l)))
        .collect();
    if moved.is_empty() {
        r.code.clone()
    } else {
        format!("{} · {}", r.code, moved.join(", "))
    }
}

fn percent(bps: i64) -> String {
    if bps == 0 {
        return "no purity".into();
    }
    format!("{:.2}", bps as f64 / 100.0)
}

/// retouch gives line i of an invoice the touch it was found to have, and says whether the line changed. On a confirmed one
/// the goods that came in with it move to stock's (the same touch, or some points from it) in stock and on their racks, as
/// far as they are still there: what was sold since went out, and was billed, at the touch it had then.
async fn retouch(a: &A, c: &Ctx, s: &Settings, r: &mut Record, i: usize, (touch, stock): (i64, i64), words: &mut Vec<String>) -> Result<bool, E> {
    let (posted, metal) = (r.status != "draft", r.metal.to_string());
    let line = &r.lines[i];
    let (was, stored) = (line.touch_bps, line.stock_touch());
    let mut next = line.clone();
    if comes_in(r) {
        next.stock_touch_bps = stock;
        if posted && stored != stock {
            move_touch(a, c, r, i, stored, stock, words).await?;
        }
    } else if touch > 0 {
        // Goods sold or sent back left stock at the touch they were kept at; only what is billed changes.
        next.stock_touch_bps = stored;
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
        words.push(format!("{} of {} was used since at {}, and stays at that purity", grams(came - weight), product.name, percent(from)));
    }
    if weight == 0 {
        return Ok(());
    }
    let note = format!("{} · {}{} is{}", r.code, product.code, touch_at(from), touch_at(to));
    // Goods still being made stay so at the touch they move to, unless finished ones are there already.
    let unfinished = stock_at(&product, from).unfinished && !product.stocks.iter().any(|x| x.touch_bps == to);
    move_racks(a, c, line, &product, (from, to), (weight, held), &note).await?;
    if !move_stock(a, tid, &product.id, to, weight, 0).await? || !move_stock(a, tid, &product.id, from, -weight, 0).await? {
        return Err(biz(format!("The stock of {} changed while saving; try again", product.name)));
    }
    if unfinished {
        a.db.collection("products").update_one(doc! {"_id": &product.id, "tid": tid, "stk.touch": to}, doc! {"$set": {"stk.$.unf": true}}).await?;
    }
    let after = get_record(a, tid, "products", &product.id).await?;
    // A piece's goods were moved by hand, which is what a product's History lists; a bill's moved with the bill.
    ch(a, c, if r.kind == "invoices" { "stock moved" } else { "adjusted stock" }, "products", &product.id, &note, Some(&product), Some(&after)).await?;
    trim_racks(a, c, &after, from, &note).await.map(|_| ())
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
        return Err(biz(format!("More is paid on {} than it would come to at this purity: edit or delete its payments first", r.code)));
    }
    if r.paid_paise > 0 && paise != 0 {
        r.status = if r.paid_paise == r.amount_paise { "paid" } else { "partial" }.into();
    }
    if paise != 0 || mg != 0 {
        let sign = invoice_sign(type_of(&r.kind_type));
        let (paise, mg) = (sign * paise, sign * mg);
        post_balance(a, c, &r.customer_id, &format!("{} · purity", r.code), r.metal.as_str(), paise, mg).await?;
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

// ----- the Purity Counter -----

/// list_tests: GET /api/touch?state=waiting|done&metal=&after=&ownAfter= lists the invoices with samples that wait, oldest
/// first, or with answers, newest first and a page at a time: each with the lines that were given for touch, and the places.
/// The pieces on no invoice come beside them the same way, as own and nextOwn. A cursor of "-" leaves its list out: the page
/// has all of that one.
pub async fn list_tests(a: A, c: Ctx) -> Res {
    let waiting = c.query_or("state", "waiting") == "waiting";
    let limit = if waiting { 5 * PAGE } else { PAGE };
    // Whole invoices with all their lines, so it waits for a seat as the invoices' list does.
    let _seat = take_seat(&a).await?;
    let bills = async {
        let of = if waiting { doc! {"t_wait": {"$gt": 0}} } else { doc! {"t_n": {"$gt": 0}, "lines.tests.done": {"$gt": ""}} };
        let Some(filter) = page_of(&c, merge(&live_scope(c.tenant()), of), "after") else { return Ok(Vec::new()) };
        let sort = if waiting { doc! {"date": 1, "_id": 1} } else { doc! {"date": -1, "_id": 1} };
        find_records(&a, "invoices", filter, FindOpts::new().sort(sort).limit(limit)).await
    };
    let own = async {
        let Some(filter) = page_of(&c, doc! {"tid": c.tenant(), "wait": waiting}, "ownAfter") else { return Ok(Vec::new()) };
        // The one index read from either end.
        let sort = if waiting { doc! {"date": 1, "_id": -1} } else { doc! {"date": -1, "_id": 1} };
        a.db.collection("touch_pieces").find_as::<Piece>(filter, FindOpts::new().sort(sort).limit(limit)).await
    };
    let (bills, own, places) = tokio::join!(bills, own, places_of(&a, c.tenant()));
    let (mut bills, own, places) = (bills.map_err(E::from)?, own.map_err(E::from)?, places?);
    let mut own: Vec<Record> = own.iter().map(Piece::as_bill).collect();
    let next = |rows: &[Record]| rows.last().filter(|_| !waiting && rows.len() as i64 == limit).map(|r| format!("{}_{}", r.date, r.id)).unwrap_or_default();
    let (after, own_after) = (next(&bills), next(&own));
    with_names(&a, &mut bills).await;
    with_names(&a, &mut own).await;
    let rows = |rows: &[Record]| rows.iter().map(row_of).collect::<Vec<Value>>();
    ok(200, "Purity Counter", &json!({"bills": rows(&bills), "own": rows(&own), "places": places, "next": after, "nextOwn": own_after}))
}

/// page_of is filter for the metal asked for, from the cursor that the query brings by that name: the date and ID of the
/// last one of the page before. None when that list is not asked for.
fn page_of(c: &Ctx, mut filter: Document, cursor: &str) -> Option<Document> {
    let after = c.query(cursor);
    if after == "-" {
        return None;
    }
    if !c.query("metal").is_empty() {
        filter.insert("c", Metal::from(c.query("metal")).bson());
    }
    if let Some((day, id)) = after.split_once('_').filter(|(d, _)| valid_day(d)) {
        filter.insert("$or", vec![doc! {"date": {"$lt": day}}, doc! {"date": day, "_id": {"$gt": id}}]);
    }
    Some(filter)
}

/// row_of is what the page shows of an invoice, or of a piece (own): its lines given for touch, each by its place on the bill.
fn row_of(r: &Record) -> Value {
    let lines: Vec<Value> = r
        .lines
        .iter()
        .enumerate()
        .filter(|(_, l)| !l.tests.is_empty())
        .map(|(i, l)| {
            json!({
                "at": i, "description": l.description, "productId": l.product_id, "weightMg": l.weight_mg, "netWeightMg": l.net_weight_mg, "fineMg": l.fine_mg, "touchBps": l.touch_bps,
                "stockTouchBps": l.stock_touch_bps, "stockPlusBps": l.stock_plus_bps, "rackName": l.rack_name, "tests": l.tests,
            })
        })
        .collect();
    json!({
        "id": r.id, "code": r.code, "date": r.date, "type": type_of(&r.kind_type), "status": r.status, "metal": r.metal, "customerId": r.customer_id, "customerName": r.customer_name,
        "afterTouch": r.after_touch, "waiting": r.touch_wait, "accepted": r.aes_accept.is_some(), "own": r.kind != "invoices", "lines": lines,
    })
}

// ----- the pieces on no invoice -----

/// PieceIn is a piece as the page sends it. With a product it is goods of the stock, which keeps them at from_bps now;
/// without one it is a customer's, and says what it is. test is its sample, and touch_bps its purity when that is known
/// already, with stock_bps for what stock keeps it at.
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct PieceIn {
    metal: String,
    customer_id: String,
    product_id: String,
    from_bps: i64,
    description: String,
    weight_mg: i64,
    test: TouchTest,
    touch_bps: i64,
    stock_bps: Option<i64>,
}

async fn find_piece(a: &A, c: &Ctx, id: &str) -> Result<Piece, E> {
    a.db.collection("touch_pieces").find_one_as::<Piece>(doc! {"_id": id, "tid": c.tenant()}, FindOpts::new()).await?.ok_or_else(|| E::Http(404, "This sample was removed".into()))
}

/// keep_piece saves a piece and logs what became of it; was is the piece before, or None for a new one.
async fn keep_piece(a: &A, c: &Ctx, action: &str, detail: &str, was: Option<&Piece>, p: &Piece) -> Result<(), E> {
    a.db.collection("touch_pieces").replace_one(doc! {"_id": &p.id, "tid": c.tenant()}, to_doc(p), was.is_none()).await?;
    Ok(audit::change(a, c, action, "touch", &p.id, detail, was.map(audit::snap).as_ref(), Some(&audit::snap(p))).await?)
}

/// add_piece: POST /api/touch/pieces (PieceIn) gives a piece that is on no invoice for purity. What its sample weighs leaves
/// the company's stock at once, as an invoice's does; a customer's piece is in no stock.
pub async fn add_piece(a: A, c: Ctx) -> Res {
    let mut i: PieceIn = c.bind("Send the sample as JSON")?;
    let tid = c.tenant();
    let s = settings_for(&a, tid).await?;
    if !known_metal(&s, &i.metal) || is_imitation(&s, &i.metal) {
        return Err(biz("Choose a metal that has a purity").into());
    }
    i.test = TouchTest { id: new_id(), place_id: i.test.place_id, weight_mg: i.test.weight_mg, given: i.test.given, note: i.test.note, images: i.test.images, ..Default::default() };
    let places = places_by_id(&a, tid, HashSet::from([i.test.place_id.clone()])).await?;
    ready(&mut i.test, &places)?;
    valid_images(&a, &c, &i.test.images, &[]).await?;
    if !(0..=MAX_WEIGHT).contains(&i.weight_mg) {
        return Err(biz("The weight is outside the supported range").into());
    }
    if !(0..=10000).contains(&i.touch_bps) {
        return Err(biz("A purity is between 0.01 and 100%").into());
    }
    let own = !i.product_id.is_empty();
    let description = short_text(&i.description, 120);
    if own {
        require_write(&c, "products")?;
        if i.weight_mg == 0 {
            return Err(biz("Enter how much of the stock was given for purity").into());
        }
    } else if description.is_empty() {
        return Err(biz("Enter what the piece is").into());
    }
    if i.test.weight_mg > i.weight_mg && i.weight_mg > 0 {
        return Err(biz("The sample weighs more than the piece it was taken from").into());
    }
    if !i.customer_id.is_empty() {
        get_record(&a, tid, "customers", &i.customer_id).await?;
    }
    let mut line = Line { description, metal: i.metal.as_str().into(), weight_mg: i.weight_mg, net_weight_mg: i.weight_mg, tests: vec![i.test.clone()], ..Default::default() };
    if own {
        (line.product_id, line.touch_bps) = (i.product_id.clone(), i.from_bps);
        line.fine_mg = round_fine(raw_fine(&line), fine_step(&s, &i.metal));
    }
    let new = Piece { id: i.test.id.clone(), tenant_id: tid.into(), metal: i.metal.as_str().into(), customer_id: i.customer_id.clone(), date: i.test.given.clone(), waits: true, lines: vec![line], created_at: now() };
    let (ar, cr, sr, ir, nr) = (&a, &c, &s, &i, &new);
    audit::tx(&a, || async move {
        let (a, c, i, mut p) = (ar, cr, ir, nr.clone());
        if own {
            let product = get_record(a, c.tenant(), "products", &i.product_id).await?;
            let held = stock_at(&product, i.from_bps).weight_mg;
            if product.metal != p.metal || held < i.weight_mg {
                return Err(biz(format!("Only {} of {} is in stock{}", grams(if product.metal == p.metal { held } else { 0 }), product.name, touch_at(i.from_bps))));
            }
            p.lines[0].description = product.name.clone();
            if i.test.weight_mg > 0 {
                change_stock(a, c, product, i.from_bps, -i.test.weight_mg, 0, "sample given for purity").await?;
            }
        }
        let given = p.as_bill();
        let mut r = given.clone();
        if i.touch_bps > 0 {
            let row = Answer { test_id: p.id.clone(), touch_bps: Some(i.touch_bps), stock_bps: i.stock_bps, ..Default::default() };
            answer_lines(a, c, sr, &mut r, &[&row], &Answers::default(), &mut Vec::new()).await?;
            p = p.with(r.lines.clone());
        }
        let said = if i.touch_bps > 0 { detail(&r, &given) } else { format!("{COUNTER} · {}", p.lines[0].description) };
        keep_piece(a, c, "gave for purity", &said, None, &p).await
    })
    .await?;
    if own {
        stock_moved(&a, &c);
    }
    ok(201, "Sample added", &json!({"id": new.id}))
}

/// edit_piece: PATCH /api/touch/pieces/:id {description, customerId, weightMg, test: {placeId, weightMg, given, note, name}}
/// corrects a piece while its purity is waited for. A customer's piece may be called otherwise or be another customer's; goods
/// of the stock keep their product's name, and their sample takes one of its own. Stock gives or gets back the difference
/// of the sample's weight. The metal, the product and its purity in stock stay: for another one the sample is removed.
pub async fn edit_piece(a: A, c: Ctx) -> Res {
    let i: PieceIn = c.bind("Send the sample as JSON")?;
    let tid = c.tenant();
    let _lock = a.lock_record(c.param("id")).await;
    let was = find_piece(&a, &c, c.param("id")).await?;
    if !was.waits {
        return Err(biz("Take its purity back first; then the sample can be changed").into());
    }
    let own = was.is_stock();
    if own {
        require_write(&c, "products")?;
    }
    if !(0..=MAX_WEIGHT).contains(&i.weight_mg) {
        return Err(biz("The weight is outside the supported range").into());
    }
    let places = places_by_id(&a, tid, HashSet::from([i.test.place_id.clone()])).await?;
    let s = settings_for(&a, tid).await?;
    let mut p = was.clone();
    let Some((line, old)) = p.lines.first_mut().zip(was.lines.first()) else { return Err(biz("This sample was removed").into()) };
    let Some((t, old_test)) = line.tests.first_mut().zip(old.tests.first()) else { return Err(biz("This sample was removed").into()) };
    (t.place_id, t.weight_mg, t.given, t.note) = (i.test.place_id, i.test.weight_mg, i.test.given, i.test.note);
    t.name = if own { i.test.name } else { String::new() };
    ready(t, &places)?;
    let (given, taken) = (t.given.clone(), t.weight_mg - old_test.weight_mg);
    if t.weight_mg > i.weight_mg && i.weight_mg > 0 {
        return Err(biz("The sample weighs more than the piece it was taken from").into());
    }
    (line.weight_mg, line.net_weight_mg) = (i.weight_mg, i.weight_mg);
    if own {
        if i.weight_mg == 0 {
            return Err(biz("Enter how much of the stock was given for purity").into());
        }
        line.fine_mg = round_fine(raw_fine(line), fine_step(&s, was.metal.as_str()));
    } else {
        line.description = short_text(&i.description, 120);
        if line.description.is_empty() {
            return Err(biz("Enter what the piece is").into());
        }
        if !i.customer_id.is_empty() {
            get_record(&a, tid, "customers", &i.customer_id).await?;
        }
        p.customer_id = i.customer_id;
    }
    p.date = given;
    let (ar, cr, pr, wr) = (&a, &c, &p, &was);
    audit::tx(&a, || async move {
        let (a, c, p, l, old) = (ar, cr, pr, &pr.lines[0], &wr.lines[0]);
        let more = l.weight_mg - old.weight_mg;
        if own && (taken != 0 || more > 0) {
            let product = get_record(a, c.tenant(), "products", &l.product_id).await?;
            // What is in stock now, with the sample that left it, is what the piece can be taken from.
            let held = stock_at(&product, l.stock_touch()).weight_mg + old.samples(false);
            if held < l.weight_mg {
                return Err(biz(format!("Only {} of {} is in stock{}", grams(held), product.name, touch_at(l.stock_touch()))));
            }
            if taken != 0 {
                change_stock(a, c, product, l.stock_touch(), -taken, 0, "weight of a purity sample corrected").await?;
            }
        }
        keep_piece(a, c, "changed purity sample", &format!("{COUNTER} · {}", l.description), Some(wr), p).await
    })
    .await?;
    if own && taken != 0 {
        stock_moved(&a, &c);
    } else {
        live::changed(&a, tid, "touch", c.header("x-tab"));
    }
    done(200, "Sample saved")
}

/// drop_piece: DELETE /api/touch/pieces/:id takes a piece off the page while it waits, and puts what its sample weighed back
/// into the stock it came from.
pub async fn drop_piece(a: A, c: Ctx) -> Res {
    let _lock = a.lock_record(c.param("id")).await;
    let p = find_piece(&a, &c, c.param("id")).await?;
    if !p.waits {
        return Err(biz("Take its purity back first; then the sample can be removed").into());
    }
    if p.is_stock() {
        require_write(&c, "products")?;
    }
    let (ar, cr, pr) = (&a, &c, &p);
    audit::tx(&a, || async move {
        let (a, c, p) = (ar, cr, pr);
        // A customer's piece came from no stock, and a product deleted since has none to go back to.
        for l in p.lines.iter().filter(|l| !l.product_id.is_empty() && l.samples(false) > 0) {
            match get_record(a, c.tenant(), "products", &l.product_id).await {
                Ok(product) => change_stock(a, c, product, l.stock_touch(), l.samples(false), 0, "sample for purity removed").await.map(|_| ())?,
                Err(e) if e.is_no_docs() => {}
                Err(e) => return Err(e.into()),
            }
        }
        a.db.collection("touch_pieces").delete_one(doc! {"_id": &p.id, "tid": c.tenant()}).await?;
        let said = format!("{COUNTER} · {}", p.lines.iter().map(|l| l.description.as_str()).collect::<Vec<_>>().join(", "));
        Ok::<_, E>(audit::change(a, c, "removed purity sample", "touch", &p.id, &said, Some(&audit::snap(p)), None).await?)
    })
    .await?;
    if p.is_stock() {
        stock_moved(&a, &c);
    }
    done(200, "Sample removed")
}

/// stock_moved tells every open page that the company's records changed, and has its low stock looked at.
fn stock_moved(a: &A, c: &Ctx) {
    live::changed(a, c.tenant(), "records", c.header("x-tab"));
    crate::general::store::check_low_soon(a, c.tenant());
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

/// list_places: GET /api/touch/places, the company's purity places by name.
pub async fn list_places(a: A, c: Ctx) -> Res {
    let places = places_of(&a, c.tenant()).await?;
    ok(200, &format!("{} places", places.len()), &places)
}

async fn find_place(a: &A, c: &Ctx) -> Result<Place, E> {
    a.db.collection("touch_places").find_one_as::<Place>(mine(c), FindOpts::new()).await?.ok_or_else(|| E::Http(404, "This purity place was deleted".into()))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct PlaceIn {
    name: String,
    phone: Option<String>,
    location: Option<String>,
}

/// save_place: POST /api/touch/places {name, phone, location} adds a place, PATCH /api/touch/places/:id changes one; a number
/// or a location that is not sent stays as it is. A place added again after it was deleted is the same one, with the tests
/// it did.
pub async fn save_place(a: A, c: Ctx) -> Res {
    let i: PlaceIn = c.bind("Send the place as JSON")?;
    let name = title_words(&short_text(&i.name, 81));
    if name.chars().count() > 80 || !name.chars().any(char::is_alphanumeric) {
        return Err(biz("Enter the purity place's name in up to 80 characters").into());
    }
    let phone = i.phone.map(|p| p.trim().to_string());
    if phone.as_ref().is_some_and(|p| !p.is_empty() && !valid_phone(p)) {
        return Err(biz("Enter a valid phone number for the place, or leave it empty").into());
    }
    let location = i.location.map(|l| short_text(&l, 160));
    let low = name.to_lowercase();
    // Two people adding at once must not make the same place twice, or pass the limit together.
    let _lock = a.lock_tenant(c.tenant()).await;
    let col = a.db.collection("touch_places");
    let mut before = if c.param("id").is_empty() { None } else { Some(find_place(&a, &c).await?) };
    let same: Option<Place> = col.find_one_as(doc! {"tid": c.tenant(), "low": &low}, FindOpts::new()).await.map_err(E::from)?;
    match same {
        Some(x) if before.is_none() && x.gone => before = Some(x),
        Some(x) if before.as_ref().is_none_or(|b| b.id != x.id) => return Err(biz(format!("There is a purity place {} already", x.name)).into()),
        _ => {}
    }
    if before.as_ref().is_none_or(|b| b.gone) && col.count(doc! {"tid": c.tenant(), "gone": {"$ne": true}}).await.map_err(E::from)? >= MAX_PLACES {
        return Err(fail(409, format!("A company keeps up to {MAX_PLACES} purity places; delete some first")));
    }
    let r = Place {
        id: before.as_ref().map(|b| b.id.clone()).unwrap_or_else(new_id),
        tenant_id: c.tenant().to_string(),
        name,
        low,
        phone: phone.unwrap_or_else(|| before.as_ref().map(|b| b.phone.clone()).unwrap_or_default()),
        location: location.unwrap_or_else(|| before.as_ref().map(|b| b.location.clone()).unwrap_or_default()),
        gone: false,
        created_at: before.as_ref().map(|b| b.created_at).unwrap_or_else(now),
    };
    let action = if c.param("id").is_empty() { "created purity place" } else { "updated purity place" };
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
    let own = doc! {"tid": c.tenant(), "wait": true, "lines.tests.plc": &r.id};
    if a.db.collection("invoices").count_limit(there, 1).await.map_err(E::from)? > 0 || a.db.collection("touch_pieces").count_limit(own, 1).await.map_err(E::from)? > 0 {
        return Err(biz(format!("{} still has samples of yours: enter their purity, or close them, first", r.name)).into());
    }
    let after = Place { gone: true, ..r.clone() };
    let (ar, cr, rr, nr) = (&a, &c, &r, &after);
    audit::tx(&a, || async move {
        ar.db.collection("touch_places").replace_one(mine(cr), to_doc(nr), false).await?;
        audit::change(ar, cr, "deleted purity place", "touch", &rr.id, &rr.name, Some(&audit::snap(rr)), Some(&audit::snap(nr))).await
    })
    .await?;
    done(200, &format!("{} deleted", r.name))
}
