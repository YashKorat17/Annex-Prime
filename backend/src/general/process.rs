//! Processes, as in Annex Enterprise: the company keeps a catalogue of making steps (process types, each optionally on
//! a work template, with a usual price); a product gets steps from it, in order, each pending, in process or done,
//! and each optionally made for a customer at a price (Enterprise's jobs). A work that names a product's step
//! (Record.process_id) finishes it, or, when the step is split among workers, leaves it in process for the next work.
//! Steps live on the product (Record.processes). A step is given to a group of employees, and its rates are per its
//! template's unit: the works linked to it make its actual cost, and what they did × the customer's rate what the
//! customer pays (step_billed); the difference is the company's actual profit. The works' side (linking a work to its
//! step, charging it) is the older workforce module's; the products' side is here.

use std::collections::{BTreeMap, HashSet};

use bson::doc;
use serde::Deserialize;

use super::aes::aes_target;
use super::audit;
use super::events::notice;
use super::guard::{can_read, can_write, require_write};
use super::ledger::{ch, normalize_rate, post_party, rate_milli_of};
use crate::commodities::metals::MAX_MONEY;
use super::record_ops::{rupees, same_book};
use super::store::{col, find_record, find_records, get_record, named, read_company, set_fields};
use super::util::{new_id, now, spawn, title_words};
use super::web::{biz, fail, ok, Ctx, Res, E};
use super::A;
use crate::db::FindOpts;
use crate::kv::Op;
use crate::mdl::{Company, Notice, Process, Record, NOTICE_PROCESS};

pub const PROCESS_STATUSES: [&str; 3] = ["pending", "in-process", "done"];

/// SELF_CUSTOMER is the customer of a step the company makes for itself (its own work, for its own stock): no customer
/// pays for it, so its rate is only what it is worth; the employee's rate is still paid.
pub const SELF_CUSTOMER: &str = "self";

/// valid_rate checks a customer's or an employee's rate, as paise and as thousandths of a rupee.
fn valid_rate(paise: Option<i64>, milli: Option<i64>) -> bool {
    paise.is_none_or(|v| (0..=MAX_MONEY).contains(&v)) && milli.is_none_or(|v| (0..=MAX_MONEY * 10).contains(&v))
}

/// set_rate puts a rate that is sent on a step. A rate may have a third decimal (₹4.252), which its paise alone do not
/// hold: the thousandths of a rupee hold it, and win over the paise wherever a rate is read, so the two are always
/// written together. An app page that was open before the thousandths were sent sends the paise alone: the same paise as
/// the step has leave its rate whole, any others replace it.
fn set_rate((paise, milli): (&mut i64, &mut i64), sent: (Option<i64>, Option<i64>)) {
    match sent {
        (None, None) => return,
        (Some(p), None) if p == *paise => return,
        (p, m) => (*paise, *milli) = (p.unwrap_or(*paise), m.unwrap_or(0)),
    }
    normalize_rate(paise, milli);
}

/// employees are a step's group: the employees it is given to, or the one employee of a step saved before groups.
pub fn employees(p: &Process) -> Vec<String> {
    if !p.employee_ids.is_empty() || p.employee_id.is_empty() {
        return p.employee_ids.clone();
    }
    vec![p.employee_id.clone()]
}

/// set_employees gives a step to these employees, each once.
pub fn set_employees(p: &mut Process, ids: &[String]) {
    let mut out: Vec<String> = Vec::new();
    for id in ids {
        if !id.is_empty() && !out.contains(id) {
            out.push(id.clone());
        }
    }
    (p.employee_ids, p.employee_id) = (out, String::new());
}

/// has_pieces: a work template of this type pays per piece (pieces, and both: Wax, pieces and weight at once).
pub fn has_pieces(t: &str) -> bool {
    t == "piece" || t == "both"
}

/// rate_basis says what a step's rates are per, from the type of its work template: a gram (net weight; the weight on
/// a difference work) for every type but pieces, and a piece for pieces and both. A step on no template, or on one
/// since removed, has flat rates for the whole step.
pub fn rate_basis(company: &Company, template_id: &str) -> (bool, bool) {
    match company.work_templates.iter().find(|t| t.id == template_id) {
        Some(t) if !template_id.is_empty() => (t.kind != "piece", has_pieces(&t.kind)),
        _ => (false, false),
    }
}

/// work_units are what a work did, that a step's rates are per: its net weight (its weight on a difference work) and
/// its pieces.
pub fn work_units(w: &Record) -> (i64, i64) {
    let mg = if w.kind_type == "diff" { w.weight_mg } else { w.net_mg };
    (mg, w.piece_rows.iter().map(|p| p.pieces).sum())
}

/// per_gram_milli is milligrams × a rate per gram in thousandths of a rupee, returning paise.
pub fn per_gram_milli(mg: i64, rate_milli: i64) -> Result<i64, E> {
    if !(0..=MAX_MONEY * 10).contains(&rate_milli) {
        return Err(biz("Rates are outside the supported range"));
    }
    if rate_milli > 0 && mg as f64 * rate_milli as f64 / 10000.0 > MAX_MONEY as f64 {
        return Err(biz("The amount is outside the supported range"));
    }
    Ok((mg * rate_milli + 5000) / 10000)
}

/// per_piece_milli is pieces × a rate per piece in thousandths of a rupee, returning paise.
pub fn per_piece_milli(pieces: i64, rate_milli: i64) -> Result<i64, E> {
    if !(0..=MAX_MONEY * 10).contains(&rate_milli) {
        return Err(biz("Rates are outside the supported range"));
    }
    if rate_milli > 0 && pieces as f64 * rate_milli as f64 / 10.0 > MAX_MONEY as f64 {
        return Err(biz("The amount is outside the supported range"));
    }
    Ok((pieces * rate_milli + 5) / 10)
}

/// own_charge is what a work with its own prices charges the step's customer, both parts at once when both are
/// priced: each piece row's pieces × its customer's rate (a work with no rows: the pieces typed in the price window ×
/// their rate), plus the net weight (the weight on a difference work) × the rate a gram. ok is false past the
/// supported range.
pub fn own_charge(w: &Record) -> (i64, bool) {
    let mut paise = 0i64;
    let mut add = |pcs: i64, rate: i64, rate_m: i64| match per_piece_milli(pcs, rate_milli_of(rate, rate_m)) {
        Ok(v) => {
            paise += v;
            paise <= MAX_MONEY
        }
        Err(_) => false,
    };
    for p in &w.piece_rows {
        if !add(p.pieces, p.customer_rate, p.customer_rate_milli) {
            return (MAX_MONEY, false);
        }
    }
    if w.piece_rows.is_empty() && !add(w.process_pieces, w.process_piece_rate, w.process_piece_rate_milli) {
        return (MAX_MONEY, false);
    }
    let (mg, _) = work_units(w);
    match per_gram_milli(mg, rate_milli_of(w.process_gram_rate, w.process_gram_rate_milli)) {
        Ok(v) if paise + v <= MAX_MONEY => (paise + v, true),
        _ => (MAX_MONEY, false),
    }
}

/// work_charge is what one work adds to what its step's customer pays: on a template, the customer's rates × what the
/// work did (per gram, per piece); on none, the step's flat price, on the first of its works only. A work with its own
/// prices charges those instead (own_charge), on any step, and never carries a flat step's price.
pub fn work_charge(company: &Company, s: &Process, w: &Record, first: bool) -> i64 {
    if w.process_own {
        return own_charge(w).0;
    }
    let (grams, pieces) = rate_basis(company, &s.template_id);
    if !grams && !pieces {
        return if first { (rate_milli_of(s.rate_paise, s.rate_milli) + 5) / 10 } else { 0 };
    }
    let (mg, pcs) = work_units(w);
    let mut total = 0;
    if grams {
        match per_gram_milli(mg, rate_milli_of(s.rate_paise, s.rate_milli)) {
            Ok(v) => total = v,
            Err(_) => return MAX_MONEY,
        }
    }
    if pieces {
        let pm = rate_milli_of(s.piece_rate, s.piece_rate_milli);
        if pm > 0 {
            match per_piece_milli(pcs, pm) {
                Ok(v) => total += v,
                Err(_) => return MAX_MONEY,
            }
        }
    }
    total.min(MAX_MONEY)
}

/// step_billed is what the customer pays for a step: what its works charge (work_charge), or its flat price while it
/// has none. The company's own steps (Self) bill nobody. A flat step's price goes on its first work without prices of
/// its own.
pub fn step_billed(company: &Company, s: &Process, works: &[Record]) -> i64 {
    if s.customer_id == SELF_CUSTOMER {
        return 0;
    }
    let (mut total, mut carried) = (work_charge(company, s, &Record::default(), works.is_empty()), false);
    for w in works {
        total = (total + work_charge(company, s, w, !carried)).min(MAX_MONEY);
        carried = carried || !w.process_own;
    }
    total
}

/// step_works are the works linked to these steps, by step, with what step_billed needs of them.
pub async fn step_works(a: &A, tid: &str, ids: &[String]) -> Result<BTreeMap<String, Vec<Record>>, E> {
    let mut by: BTreeMap<String, Vec<Record>> = BTreeMap::new();
    if ids.is_empty() {
        return Ok(by);
    }
    // Pending ones have posted nothing yet, so they are no part of what a step comes to.
    let works = find_records(
        a,
        "works",
        doc! {"tid": tid, "prc_id": {"$in": ids}, "status": {"$ne": "draft"}, "is_delete": {"$ne": true}},
        FindOpts::new().projection(doc! {"prc_id": 1, "type": 1, "net": 1, "wt": 1, "w_pcs": 1, "amt": 1, "prc_own": 1, "prc_g_rate": 1, "prc_g_rate_m": 1, "prc_pcs": 1, "prc_p_rate": 1, "prc_p_rate_m": 1}),
    )
    .await?;
    for w in works {
        by.entry(w.process_id.clone()).or_default().push(w);
    }
    Ok(by)
}

/// process_code is a step's code: the product's code and the step's number, one past the highest so far, so a removed
/// step's number is never given again (PRD-1A2B3C4D-P3).
fn process_code(product: &Record) -> String {
    let mut n = product.processes.len() as i64;
    for p in &product.processes {
        if let Some(i) = p.code.rfind("-P") {
            if let Ok(v) = p.code[i + 2..].parse::<i64>() {
                n = n.max(v);
            }
        }
    }
    format!("{}-P{}", product.code, n + 1)
}

/// template_of checks that a process names a work template the company still has (or none).
fn template_of(company: &Company, id: &str, name: &str) -> Result<(), E> {
    if !id.is_empty() && !company.work_templates.iter().any(|t| t.id == id) {
        return Err(biz(format!("The work template of {name} was removed; choose another")));
    }
    Ok(())
}

/// process_customer checks the customer a step is made for and puts them in the product's metal book, as a document
/// of that metal does. The company itself (SELF_CUSTOMER) needs neither.
async fn process_customer(a: &A, c: &Ctx, product: &Record, id: &str) -> Result<(), E> {
    if id.is_empty() || id == SELF_CUSTOMER {
        return Ok(());
    }
    match get_record(a, c.tenant(), "customers", id).await {
        Ok(customer) => same_book(a, c.tenant(), &customer, &product.metal).await,
        Err(e) if e.is_no_docs() => Err(biz("This customer was removed; choose another")),
        Err(e) => Err(e.into()),
    }
}

/// process_employee checks the employee a step is given to, in the product's metal book as a work of that metal is.
async fn process_employee(a: &A, c: &Ctx, product: &Record, id: &str) -> Result<(), E> {
    if id.is_empty() {
        return Ok(());
    }
    match get_record(a, c.tenant(), "employees", id).await {
        Ok(e) if e.is_delete => Err(biz("This employee was removed; choose another")),
        Ok(employee) => same_book(a, c.tenant(), &employee, &product.metal).await,
        Err(e) if e.is_no_docs() => Err(biz("This employee was removed; choose another")),
        Err(e) => Err(e.into()),
    }
}

/// ProcessInput is what adding or changing a step sends. On a change, a field left out stays as it was. rate_paise and
/// piece_rate_paise are the customer's rates, employee_rate_paise and employee_piece_rate_paise the employee's, each in
/// the unit of the step's template (see rate_basis), and each with its …_milli, the rate in thousandths of a rupee when
/// it has a third decimal, else 0 (see set_rate); employee_ids is the step's whole group. id names the step a job's save
/// changes (save_job); blank adds one.
#[derive(Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct ProcessInput {
    id: String,
    process_name: String,
    name: String,
    template_id: Option<String>,
    customer_id: Option<String>,
    rate_paise: Option<i64>,
    rate_milli: Option<i64>,
    piece_rate_paise: Option<i64>,
    piece_rate_milli: Option<i64>,
    employee_ids: Option<Vec<String>>,
    employee_rate_paise: Option<i64>,
    employee_rate_milli: Option<i64>,
    employee_piece_rate_paise: Option<i64>,
    employee_piece_rate_milli: Option<i64>,
    status: String,
}

impl ProcessInput {
    /// rates_ok checks every rate a step's input sends, the size of its group and the length of its process name.
    fn rates_ok(&self) -> bool {
        valid_rate(self.rate_paise, self.rate_milli)
            && valid_rate(self.piece_rate_paise, self.piece_rate_milli)
            && valid_rate(self.employee_rate_paise, self.employee_rate_milli)
            && valid_rate(self.employee_piece_rate_paise, self.employee_piece_rate_milli)
            && self.employee_ids.as_ref().is_none_or(|e| e.len() <= 20)
            && self.process_name.len() <= 80
    }

    /// empty: the input changes nothing on a step.
    fn empty(&self) -> bool {
        self.status.is_empty()
            && self.name.trim().is_empty()
            && self.template_id.is_none()
            && self.customer_id.is_none()
            && self.employee_ids.is_none()
            && [self.rate_paise, self.rate_milli, self.piece_rate_paise, self.piece_rate_milli].iter().all(Option::is_none)
            && [self.employee_rate_paise, self.employee_rate_milli, self.employee_piece_rate_paise, self.employee_piece_rate_milli].iter().all(Option::is_none)
    }
}

/// step_name is a step's name as it is kept: each word with a capital, 2 to 60 characters; None for any other.
fn step_name(s: &str) -> Option<String> {
    Some(title_words(s)).filter(|n| (2..=60).contains(&n.chars().count()))
}

/// apply_process puts what an input sends on a step: a new template, customer or employee is checked first (each once
/// a save: checked).
async fn apply_process(a: &A, c: &Ctx, company: &Company, product: &Record, p: &mut Process, input: &ProcessInput, checked: &mut HashSet<String>) -> Result<(), E> {
    if !input.process_name.is_empty() {
        p.process_name = input.process_name.clone();
    }
    // A blank name leaves the step its own, and so does the one it has: a name saved before names were shaped this way
    // neither changes nor stops a save that does not touch it.
    if !input.name.trim().is_empty() && input.name != p.name {
        p.name = step_name(&input.name).ok_or_else(|| biz("Give each step a name of 2 to 60 characters"))?;
    }
    if let Some(t) = input.template_id.as_ref().filter(|t| **t != p.template_id) {
        template_of(company, t, &p.name)?;
        p.template_id = t.clone();
    }
    if let Some(cid) = input.customer_id.as_ref().filter(|x| **x != p.customer_id) {
        if checked.insert(format!("cus:{cid}")) {
            process_customer(a, c, product, cid).await?;
        }
        p.customer_id = cid.clone();
    }
    // A role that does not read works never saw who makes a step and what they are paid (rowjson::hide_pay), so what it
    // sends for them is blank and changes nothing.
    let pay = can_read(&c.actor().role, "works");
    if let Some(ids) = input.employee_ids.as_ref().filter(|_| pay) {
        let group = employees(p);
        for id in ids {
            if !checked.contains(&format!("emp:{id}")) && !group.contains(id) {
                process_employee(a, c, product, id).await?;
                checked.insert(format!("emp:{id}"));
            }
        }
        set_employees(p, ids);
    }
    set_rate((&mut p.rate_paise, &mut p.rate_milli), (input.rate_paise, input.rate_milli));
    set_rate((&mut p.piece_rate, &mut p.piece_rate_milli), (input.piece_rate_paise, input.piece_rate_milli));
    if pay {
        set_rate((&mut p.emp_rate, &mut p.emp_rate_milli), (input.employee_rate_paise, input.employee_rate_milli));
        set_rate((&mut p.emp_piece_rate, &mut p.emp_piece_rate_milli), (input.employee_piece_rate_paise, input.employee_piece_rate_milli));
    }
    Ok(())
}

/// new_process is a step for the end of a product: its process type's template and usual rates (when the catalogue
/// has its name), then what the input sends.
async fn new_process(a: &A, c: &Ctx, company: &Company, product: &Record, input: &ProcessInput, checked: &mut HashSet<String>) -> Result<Process, E> {
    let mut p = Process { id: new_id(), code: process_code(product), process_name: input.process_name.clone(), name: input.name.clone(), status: "pending".into(), created_at: now(), ..Default::default() };
    if let Some(t) = input.template_id.as_ref().filter(|t| !t.is_empty()) {
        p.template_id = t.clone();
    } else if let Some(t) = company.work_templates.iter().find(|t| t.name.eq_ignore_ascii_case(&input.name)) {
        p.template_id = t.id.clone();
    } else if let Some(t) = company.process_types.iter().find(|t| t.name.eq_ignore_ascii_case(&input.name)) {
        p.template_id = t.template_id.clone();
        (p.rate_paise, p.rate_milli, p.piece_rate, p.piece_rate_milli) = (t.rate_paise, t.rate_milli, t.piece_rate_paise, t.piece_rate_milli);
    }
    apply_process(a, c, company, product, &mut p, input, checked).await?;
    template_of(company, &p.template_id, &p.name)?;
    Ok(p)
}

/// step_names checks the names of the steps an input adds (those without an ID) and every rate.
fn step_names(steps: &mut [ProcessInput]) -> Option<String> {
    for s in steps.iter_mut() {
        if s.id.is_empty() {
            let Some(name) = step_name(&s.name) else {
                return Some("Give each step a name of 2 to 60 characters".into());
            };
            s.name = name;
        }
        if !s.rates_ok() {
            let name = if s.name.is_empty() { "a process" } else { s.name.as_str() };
            return Some(format!("The rates of {name} are outside the supported range, it has over 20 employees, or its process name is over 80 characters"));
        }
    }
    None
}

/// payer is the customer a step's works are charged to: the step's, else the product's; none for the company's own.
fn payer(product: &Record, s: &Process) -> String {
    let id = if s.customer_id.is_empty() { &product.customer_id } else { &s.customer_id };
    if id == SELF_CUSTOMER {
        String::new()
    } else {
        id.clone()
    }
}

/// rebilled are the steps whose works charge their customer differently after a change to a product's steps: those
/// removed, and those with another customer, template or customer's rate.
fn rebilled(before: &Record, after: &Record) -> Vec<String> {
    let rates = |p: &Process| (rate_milli_of(p.rate_paise, p.rate_milli), rate_milli_of(p.piece_rate, p.piece_rate_milli));
    let mut ids = Vec::new();
    for b in &before.processes {
        match after.processes.iter().find(|p| p.id == b.id) {
            Some(p) if payer(after, p) == payer(before, b) && p.template_id == b.template_id && rates(p) == rates(b) => {}
            _ => ids.push(b.id.clone()),
        }
    }
    ids
}

/// charge_work makes a work's charge on a customer's account this much: what it charged before is taken back first, and
/// nothing moves when it already charges that. The work keeps who and how much (prc_cus, prc_c_amt), which the
/// customer's statement lists.
async fn charge_work(a: &A, c: &Ctx, w: &mut Record, customer: &str, paise: i64) -> Result<(), E> {
    let (customer, paise) = if customer.is_empty() || paise == 0 { ("", 0) } else { (customer, paise) };
    if w.process_customer_id == customer && w.process_customer_amount_paise == paise {
        return Ok(());
    }
    if !w.charge_settle.is_empty() {
        return Err(biz(format!("What {} charged its process's customer is settled with them; undo that settlement first", w.code)));
    }
    if !w.process_customer_id.is_empty() && w.process_customer_amount_paise != 0 {
        let label = format!("{} reversed · process work", w.code);
        let undo = post_party(a, c, "customers", &w.process_customer_id, &label, w.metal.as_str(), -w.process_customer_amount_paise, 0).await;
        if undo.is_err() {
            // A customer deleted or settled since has their balance reversed directly, so the change still goes through.
            let tid = if w.tenant_id.is_empty() { c.tenant().to_string() } else { w.tenant_id.clone() };
            if let Ok(before) = find_record(a, "customers", doc! {"_id": &w.process_customer_id, "tid": &tid}, FindOpts::new()).await {
                let mut inc = doc! {"cl_amt": -w.process_customer_amount_paise};
                if !w.metal.is_empty() {
                    inc.insert(format!("cl_ax.{}", w.metal.as_str()), -w.process_customer_amount_paise);
                }
                let at = now();
                col(a, "customers").update_one(doc! {"_id": &w.process_customer_id, "tid": &tid}, doc! {"$inc": inc, "$set": {"u_at": at.bson()}}).await?;
                let mut after = before.clone();
                after.closing_paise -= w.process_customer_amount_paise;
                if !w.metal.is_empty() {
                    after.add_closing_amount(w.metal.as_str(), -w.process_customer_amount_paise);
                }
                after.updated_at = at;
                let _ = ch(a, c, "balance posted", "customers", &w.process_customer_id, &label, Some(&before), Some(&after)).await;
            }
        }
    }
    (w.process_customer_id, w.process_customer_amount_paise) = (customer.to_string(), paise);
    if paise == 0 {
        return Ok(());
    }
    post_party(a, c, "customers", customer, &format!("{} · process work", w.code), w.metal.as_str(), paise, 0).await.map_err(|_| biz("The customer on this process is unavailable"))?;
    Ok(())
}

/// rebill puts the saved works of these steps right with their customers, as the product's steps now are: each charges
/// what work_charge says (a flat step's price on its earliest work), and the works of a step no longer on the product
/// keep their figures and lose the link and the charge. skip is a work being deleted or moved off.
async fn rebill(a: &A, c: &Ctx, product: &Record, ids: &[String], skip: &str) -> Result<(), E> {
    if ids.is_empty() {
        return Ok(());
    }
    let tid = c.tenant();
    let mut works = find_records(a, "works", doc! {"tid": tid, "prc_id": {"$in": ids}, "_id": {"$ne": skip}, "is_delete": {"$ne": true}}, FindOpts::new().sort(doc! {"date": 1, "c_at": 1, "_id": 1})).await?;
    if works.is_empty() {
        return Ok(());
    }
    let company = read_company(a, tid).await?;
    let mut carried: HashSet<String> = HashSet::new();
    for w in works.iter_mut() {
        let was = w.clone();
        let (mut customer, mut paise) = (String::new(), 0);
        match product.processes.iter().find(|p| p.id == w.process_id) {
            None => (w.process_id, w.process_product) = (String::new(), String::new()),
            // A work saved as pending charges nobody until it is finished.
            Some(_) if w.status == "draft" => {}
            Some(step) => {
                customer = payer(product, step);
                if !customer.is_empty() {
                    paise = work_charge(&company, step, w, !carried.contains(&w.process_id));
                    if paise > 0 && !w.process_own {
                        carried.insert(w.process_id.clone());
                    }
                }
            }
        }
        charge_work(a, c, w, &customer, paise).await?;
        if w.process_id == was.process_id && w.process_customer_id == was.process_customer_id && w.process_customer_amount_paise == was.process_customer_amount_paise {
            continue;
        }
        // The change reaches a saved work and a customer's balance, which the right to products alone does not open.
        if !can_write(&c.actor().role, "works") || !can_write(&c.actor().role, "customers") {
            return Err(biz(format!("{} is billed by this step, so changing it moves a customer's balance; someone who may change works and customers can do it", w.code)));
        }
        col(a, "works")
            .update_one(doc! {"_id": &w.id, "tid": tid}, set_fields(doc! {"prc_id": &w.process_id, "prc_pro": &w.process_product, "prc_cus": &w.process_customer_id, "prc_c_amt": w.process_customer_amount_paise}))
            .await?;
    }
    Ok(())
}

/// save_processes writes a product's steps and records the change in the activity log.
async fn save_processes(a: &A, c: &Ctx, before: &Record, after: &mut Record) -> Result<(), E> {
    after.updated_at = now();
    col(a, "products").update_one(doc! {"_id": &after.id, "tid": c.tenant()}, set_fields(doc! {"prc": crate::m::to_bson(&after.processes), "u_at": after.updated_at.bson()})).await?;
    // A customer on AES sees its processes there and hears when one is finished.
    let finished: Vec<String> = after
        .processes
        .iter()
        .filter(|p| p.status == "done" && !p.customer_id.is_empty() && p.customer_id != SELF_CUSTOMER && !before.processes.iter().any(|b| b.id == p.id && b.status == "done"))
        .map(|p| p.id.clone())
        .collect();
    if !finished.is_empty() {
        let (a2, tid, id) = (a.clone(), c.tenant().to_string(), after.id.clone());
        spawn("process notice", async move { process_notice(&a2, &tid, &id, &finished).await });
    }
    ch(a, c, "updated processes", "products", &after.id, &after.code, Some(before), Some(after)).await
}

/// process_notice tells the customer's business on AES that its steps on a product are finished, once each.
pub async fn process_notice(a: &A, tid: &str, product_id: &str, steps: &[String]) {
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    let Ok(product) = get_record(a, tid, "products", product_id).await else { return };
    let Ok(maker) = read_company(a, tid).await else { return };
    let Ok(works) = step_works(a, tid, steps).await else { return };
    for s in &product.processes {
        if s.completed_at.is_none() || !steps.contains(&s.id) || s.status != "done" {
            continue;
        }
        // Once a day for a step, however often it is taken back and finished again.
        let key = format!("annexprime:prc-done:{}", s.id);
        let fresh = a.kv.run(vec![Op::SetNx(key, b"1".to_vec(), Some(std::time::Duration::from_secs(24 * 3600)))]).await;
        if !matches!(fresh.as_deref(), Ok([v]) if v.int() == 1) {
            continue;
        }
        let Ok(party) = get_record(a, tid, "customers", &s.customer_id).await else { continue };
        let Ok((to, sure)) = aes_target(a, tid, &party).await else { continue };
        if !sure || to.id.is_empty() {
            continue;
        }
        let v = step_billed(&maker, s, works.get(&s.id).map(Vec::as_slice).unwrap_or(&[]));
        let cost = if v > 0 { format!(" ({})", rupees(v)) } else { String::new() };
        let text = format!("{} finished {}{cost} on {} {}", maker.name, s.name, product.name, product.code);
        notice(a, &to.id, Notice { kind: NOTICE_PROCESS.into(), text, link: "/aes?tab=processes".into(), from: maker.name.clone(), reference: product.code.clone(), ..Default::default() }, false).await;
    }
}

/// put_in_order puts the steps with these IDs in the order of the IDs. They share the places they have among them, so the
/// steps of the product's other customers stay where they are.
fn put_in_order(steps: &mut [Process], order: &[String]) {
    let places: Vec<usize> = (0..steps.len()).filter(|&i| order.contains(&steps[i].id)).collect();
    let sorted: Vec<Process> = order.iter().filter_map(|id| steps.iter().find(|p| p.id == *id).cloned()).collect();
    for (i, p) in places.into_iter().zip(sorted) {
        steps[i] = p;
    }
}

/// Change is one change to a product's steps.
enum Change {
    Add { process_name: String, steps: Vec<ProcessInput> },
    Job { process_name: String, customer_id: String, steps: Vec<ProcessInput> },
    Update(Box<ProcessInput>),
    Delete,
}

/// apply_change makes one change to a product's steps (product is the copy being changed).
async fn apply_change(a: &A, c: &Ctx, change: &Change, product: &mut Record) -> Result<(), E> {
    match change {
        Change::Add { process_name, steps } => {
            if product.processes.len() + steps.len() > 50 {
                return Err(biz("A product holds up to 50 processes"));
            }
            let company = read_company(a, c.tenant()).await?;
            let mut checked = HashSet::new();
            for s in steps {
                let mut s = s.clone();
                if s.process_name.is_empty() && !process_name.is_empty() {
                    s.process_name = process_name.clone();
                }
                let p = new_process(a, c, &company, product, &s, &mut checked).await?;
                product.processes.push(p);
            }
        }
        Change::Job { process_name, customer_id, steps } => {
            let company = read_company(a, c.tenant()).await?;
            let job: HashSet<String> = product.processes.iter().filter(|p| p.customer_id == *customer_id).map(|p| p.id.clone()).collect();
            let (mut keep, mut checked) = (HashSet::new(), HashSet::new());
            let mut order: Vec<String> = Vec::new();
            for s in steps {
                let mut s = s.clone();
                if s.process_name.is_empty() && !process_name.is_empty() {
                    s.process_name = process_name.clone();
                }
                if s.id.is_empty() {
                    if s.customer_id.is_none() {
                        s.customer_id = Some(customer_id.clone());
                    }
                    let p = new_process(a, c, &company, product, &s, &mut checked).await?;
                    order.push(p.id.clone());
                    product.processes.push(p);
                    continue;
                }
                let Some(i) = product.processes.iter().position(|p| p.id == s.id).filter(|_| job.contains(&s.id) && !keep.contains(&s.id)) else {
                    return Err(biz("A step of this process was changed elsewhere; open it again"));
                };
                keep.insert(s.id.clone());
                order.push(s.id.clone());
                if !process_name.is_empty() {
                    product.processes[i].process_name = process_name.clone();
                }
                let mut p = product.processes[i].clone();
                apply_process(a, c, &company, product, &mut p, &s, &mut checked).await?;
                product.processes[i] = p;
            }
            if product.processes.len() > 50 {
                return Err(biz("A product holds up to 50 processes"));
            }
            product.processes.retain(|p| !job.contains(&p.id) || keep.contains(&p.id));
            put_in_order(&mut product.processes, &order);
        }
        Change::Update(input) => {
            let Some(i) = product.processes.iter().position(|p| p.id == c.param("pid")) else {
                return Err(biz("This process was removed; open the product again"));
            };
            let company = if input.template_id.is_some() { read_company(a, c.tenant()).await? } else { Company::default() };
            let mut p = product.processes[i].clone();
            apply_process(a, c, &company, product, &mut p, input, &mut HashSet::new()).await?;
            if !input.status.is_empty() {
                p.status = input.status.clone();
                if input.status == "done" {
                    if p.completed_at.is_none() {
                        p.completed_at = Some(now());
                    }
                } else {
                    (p.completed_at, p.work_id) = (None, String::new());
                }
            }
            product.processes[i] = p;
        }
        Change::Delete => {
            let Some(i) = product.processes.iter().position(|p| p.id == c.param("pid")) else {
                return Err(biz("This process was already removed"));
            };
            product.processes.remove(i);
        }
    }
    Ok(())
}

/// change_processes runs one change to a product's steps in a transaction and answers with the product.
async fn change_processes(a: A, c: Ctx, message: &str, change: Change) -> Res {
    if c.param("kind") != "products" {
        return Err(fail(404, "Unknown module"));
    }
    require_write(&c, "products")?;
    let (ar, cr, chr) = (&a, &c, &change);
    let after = audit::tx(&a, || async move {
        let (a, c) = (ar, cr);
        let before = get_record(a, c.tenant(), "products", c.param("id")).await?;
        let mut after = before.clone();
        apply_change(a, c, chr, &mut after).await?;
        rebill(a, c, &after, &rebilled(&before, &after), "").await?;
        save_processes(a, c, &before, &mut after).await?;
        Ok::<_, E>(after)
    })
    .await?;
    let after = named(&a, after).await;
    let mut shown = crate::m::json(&after);
    super::rowjson::hide_pay(&c.actor().role, "products", &mut shown);
    ok(200, message, &shown)
}

/// add_process puts steps at the end of a product, in order: POST /records/products/:id/processes {steps: [{name,
/// templateId, customerId, ratePaise, rateMilli, pieceRatePaise, pieceRateMilli, employeeIds, employeeRatePaise,
/// employeeRateMilli, employeePieceRatePaise, employeePieceRateMilli}]}, from the catalogue or typed; a job of several
/// steps for a customer goes in at once. A process type's template and usual rates come with a step from the catalogue
/// that sends none; customerId makes the step for that customer (or "self", the company), employeeIds gives it to that
/// group.
pub async fn add_process(a: A, c: Ctx) -> Res {
    #[derive(Deserialize, Default)]
    #[serde(rename_all = "camelCase", default)]
    struct In {
        process_name: String,
        steps: Vec<ProcessInput>,
    }
    let mut input: In = c.bind("Invalid process")?;
    if input.steps.is_empty() || input.steps.len() > 50 || input.process_name.len() > 80 {
        return Err(fail(400, "Pick a process type to add (up to 50, the process name up to 80 characters)"));
    }
    for s in input.steps.iter_mut() {
        s.id.clear();
    }
    if let Some(m) = step_names(&mut input.steps) {
        return Err(fail(400, m));
    }
    let message = if input.steps.len() > 1 { format!("{} processes added", input.steps.len()) } else { format!("Process {} added", input.steps[0].name) };
    change_processes(a, c, &message, Change::Add { process_name: input.process_name, steps: input.steps }).await
}

/// save_job saves a job, one customer's steps on a product, at once: PUT /records/products/:id/processes {customerId,
/// steps}. customerId names the job as it is ("" for stock, "self" for the company's own); a step with an id changes
/// that step of the job (a customerId moves it to another), one without is added, and the job's steps left out are
/// removed (no steps: the whole job): the works that did them keep their figures and lose the link. The job's steps are
/// kept in the order sent. Statuses change by PATCH and works.
pub async fn save_job(a: A, c: Ctx) -> Res {
    #[derive(Deserialize, Default)]
    #[serde(rename_all = "camelCase", default)]
    struct In {
        process_name: String,
        customer_id: String,
        steps: Vec<ProcessInput>,
    }
    let mut input: In = c.bind("Invalid process")?;
    if input.steps.len() > 50 || input.process_name.len() > 80 {
        return Err(fail(400, "A process holds up to 50 steps, and its name up to 80 characters"));
    }
    if let Some(m) = step_names(&mut input.steps) {
        return Err(fail(400, m));
    }
    let message = if input.steps.is_empty() { "Process deleted" } else { "Process saved" };
    change_processes(a, c, message, Change::Job { process_name: input.process_name, customer_id: input.customer_id, steps: input.steps }).await
}

/// update_process changes a step: PATCH /records/products/:id/processes/:pid {status, name, customerId, templateId,
/// employeeIds and the rates}, each optional. Done stamps when; pending or in process reopens it, so the work that
/// finished it no longer does.
pub async fn update_process(a: A, c: Ctx) -> Res {
    let input: ProcessInput = match c.json::<ProcessInput>() {
        Ok(i) if i.status.is_empty() || PROCESS_STATUSES.contains(&i.status.as_str()) => i,
        _ => return Err(fail(400, "Choose pending, in process or done")),
    };
    if input.empty() {
        return Err(fail(400, "Nothing to change"));
    }
    if !input.rates_ok() {
        return Err(fail(400, "The rates are outside the supported range, the process has over 20 employees, or its name is over 80 characters"));
    }
    change_processes(a, c, "Process updated", Change::Update(Box::new(input))).await
}

/// delete_process removes a step: DELETE /records/products/:id/processes/:pid. The works that did it keep their
/// figures and lose the link.
pub async fn delete_process(a: A, c: Ctx) -> Res {
    change_processes(a, c, "Process removed", Change::Delete).await
}
