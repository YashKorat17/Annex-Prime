use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use anyhow::Result;
use bson::raw::{RawBsonRef, RawDocument};
use bson::spec::ElementType;
use chrono::Utc;
use rustc_hash::{FxBuildHasher, FxHashMap, FxHashSet};

use crate::docdb::{encode_datetime_key, encode_str_key, raw_dt, raw_i64, DocDb, DocRow};
use crate::models::{
    metal_from_bson, metal_to_bson, BookActualsPayload, Company, Line, MetalSetting, PayPart,
    ProcessStep, RangeGroup, Record, Stock, WorkPiece,
};

const MAX_MONEY: i64 = 1_000_000_000_000;
pub const SELF_CUSTOMER: &str = "self";

#[inline]
fn is_leap(y: i64) -> bool {
    y.rem_euclid(4) == 0 && (y.rem_euclid(100) != 0 || y.rem_euclid(400) == 0)
}

#[inline]
pub fn day_number(d: &str) -> Option<i32> {
    let b = d.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let dig = |i: usize| -> Option<i64> {
        let c = b[i];
        c.is_ascii_digit().then_some((c - b'0') as i64)
    };
    let y = dig(0)? * 1000 + dig(1)? * 100 + dig(2)? * 10 + dig(3)?;
    let m = dig(5)? * 10 + dig(6)?;
    let day = dig(8)? * 10 + dig(9)?;
    if !(1..=12).contains(&m) {
        return None;
    }
    let max_d = match m {
        2 => if is_leap(y) { 29 } else { 28 },
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    if day < 1 || day > max_d {
        return None;
    }
    let yy = y - i64::from(m <= 2);
    let era = yy.div_euclid(400);
    let yoe = yy.rem_euclid(400);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some((era * 146097 + doe - 719468) as i32)
}

#[inline]
pub fn ymd_of_day(n: i32) -> (i32, u32, u32) {
    let z = n as i64 + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    ((y + i64::from(m <= 2)) as i32, m as u32, d as u32)
}

#[inline]
pub fn ordinal0_of_day(n: i32) -> usize {
    const CUM: [u32; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    let (y, m, d) = ymd_of_day(n);
    let leap = u32::from(m > 2 && is_leap(y as i64));
    (CUM[(m - 1) as usize] + leap + d - 1) as usize
}

#[inline]
pub fn day_string(n: i32) -> String {
    let (y, m, d) = ymd_of_day(n);
    if (0..=9999).contains(&y) {
        let yu = y as u32;
        let bytes = [
            b'0' + (yu / 1000) as u8,
            b'0' + ((yu / 100) % 10) as u8,
            b'0' + ((yu / 10) % 10) as u8,
            b'0' + (yu % 10) as u8,
            b'-',
            b'0' + (m / 10) as u8,
            b'0' + (m % 10) as u8,
            b'-',
            b'0' + (d / 10) as u8,
            b'0' + (d % 10) as u8,
        ];
        // All bytes are ASCII digits and '-'.
        unsafe { String::from_utf8_unchecked(bytes.to_vec()) }
    } else {
        format!("{y:04}-{m:02}-{d:02}")
    }
}

pub fn today_number() -> i32 {
    let ts = Utc::now().timestamp() + 19800;
    ts.div_euclid(86400) as i32
}

#[inline]
pub fn ist_day_of_millis(ms: i64) -> i32 {
    (ms.div_euclid(1000) + 19800).div_euclid(86400) as i32
}

#[inline]
pub fn sale_sign(r: &Record) -> f64 {
    if (r.kind != "invoices" && r.kind != "retail") || r.status == "draft" {
        return 0.0;
    }
    match r.type_field.as_str() {
        "" | "sales" | "retail" => 1.0,
        "sales_return" => -1.0,
        _ => 0.0,
    }
}

#[inline]
pub fn measure_of(r: &Record, measure: &str) -> f64 {
    match measure {
        "weight" => r.lines.iter().map(Line::net_mg).sum::<i64>() as f64,
        "fine" => r.lines.iter().map(Line::fine_mg_eff).sum::<i64>() as f64,
        _ => r.amount_paise as f64,
    }
}

pub fn phone_key(s: &str) -> String {
    let mut digits = String::with_capacity(s.len().min(16));
    for b in s.bytes() {
        if b.is_ascii_digit() {
            digits.push(b as char);
        }
    }
    if digits.len() > 10 {
        digits.split_off(digits.len() - 10)
    } else {
        digits
    }
}

pub fn group_path_of(groups: &[RangeGroup], g: &RangeGroup) -> String {
    let mut parts = vec![g.name.as_str()];
    let mut seen: FxHashSet<&str> = FxHashSet::default();
    seen.insert(&g.id);
    let mut par_id = g.parent.as_str();
    for _ in 0..8 {
        if par_id.is_empty() || seen.contains(par_id) {
            break;
        }
        let Some(pg) = groups.iter().find(|x| x.id == par_id) else { break };
        seen.insert(&pg.id);
        parts.push(pg.name.as_str());
        par_id = pg.parent.as_str();
    }
    parts.reverse();
    parts.join(" / ")
}

pub fn product_group_names(company: &Company) -> FxHashMap<String, String> {
    let mut out: FxHashMap<String, String> = FxHashMap::default();
    for g in &company.range_groups {
        let path = group_path_of(&company.range_groups, g);
        for id in &g.product_ids {
            match out.get(id) {
                Some(was) if path >= *was => {}
                _ => {
                    out.insert(id.clone(), path.clone());
                }
            }
        }
    }
    out
}

pub struct AiBook {
    pub metal: String,
    pub imitation: bool,
    pub today: i32,
    pub company: Company,
    pub metal_def: MetalSetting,
    pub bills: Vec<Arc<Record>>,
    pub purchases: Vec<Arc<Record>>,
    pub products: Vec<Arc<Record>>,
    pub works: Vec<Arc<Record>>,
    pub payments: Vec<Arc<Record>>,
    pub orders: Vec<Arc<Record>>,
    pub racks: Vec<Arc<Record>>,
    pub aes_bills: Vec<Arc<Record>>,
    pub customers: FxHashMap<String, Arc<Record>>,
    pub by_product: FxHashMap<String, usize>,
    pub phone_customer: FxHashMap<String, String>,
    pub invoice_on: FxHashMap<String, i32>,
    pub group_of: FxHashMap<String, String>,
    pub fine_rate: i64,
}

/// Rows is one collection of a company as records, of one metal or of all, in order of their IDs. Read whole once, it
/// keeps current with what changed since: every save stamps u_at, deletes too.
pub struct Rows {
    kind: &'static str,
    metal: Option<String>,
    synced_ms: i64,
    rows: BTreeMap<String, Arc<Record>>,
}

/// More changed records than this since the last look, and the collection is read whole.
const MAX_CHANGED: i32 = 2000;

impl Rows {
    pub fn new(kind: &'static str, metal: Option<&str>) -> Rows {
        Rows { kind, metal: metal.map(String::from), synced_ms: 0, rows: BTreeMap::new() }
    }

    pub fn iter(&self) -> impl Iterator<Item = &Arc<Record>> {
        self.rows.values()
    }

    fn take(&mut self, rows: Vec<DocRow>) {
        for (_, raw, _) in rows {
            match decode_record_bson(self.kind, &raw, self.metal.as_deref()) {
                Ok(r) if !r.is_delete => {
                    self.rows.insert(r.id.clone(), Arc::new(r));
                }
                // Deleted, or of another metal now.
                _ => {
                    if let Some(id) = RawDocument::from_bytes(&raw).ok().and_then(|d| d.get_str("_id").ok()) {
                        self.rows.remove(id);
                    }
                }
            }
        }
    }

    /// sync reads the collection the first time, then what changed, from 30 seconds back for a save that committed late.
    pub async fn sync(&mut self, db: &DocDb, tid: &str) -> Result<()> {
        let (dbn, started) = (&db.main_db, Utc::now().timestamp_millis());
        if self.synced_ms > 0 {
            let since = encode_datetime_key(bson::DateTime::from_millis(self.synced_ms - 30_000));
            let ids = db.query_idx_ids(dbn, self.kind, "tid_1_u_at_1", encode_str_key(tid), Some(since), None, false, false, Some(MAX_CHANGED + 1)).await?;
            if ids.len() <= MAX_CHANGED as usize {
                let rows = db.batch_get_docs(dbn, self.kind, &ids).await?;
                self.take(rows);
                self.synced_ms = started;
                return Ok(());
            }
        }
        let rows = db.find_by_tid(dbn, self.kind, tid).await?;
        self.rows.clear();
        self.take(rows);
        self.synced_ms = started;
        Ok(())
    }
}

/// BookRows is everything a book is made from, kept between saves so the next book reads only what changed.
pub struct BookRows {
    invoices: Rows,
    retail: Rows,
    products: Rows,
    works: Rows,
    customers: Rows,
    orders: Rows,
    payments: Rows,
    racks: Rows,
    /// Bills other companies sent this one, which are theirs: read again each time (a few).
    aes_bills: Vec<Arc<Record>>,
}

impl BookRows {
    pub fn new(metal: &str) -> BookRows {
        let m = Some(metal_to_bson(metal));
        BookRows {
            invoices: Rows::new("invoices", m),
            retail: Rows::new("retail", m),
            products: Rows::new("products", m),
            works: Rows::new("works", m),
            customers: Rows::new("customers", None),
            orders: Rows::new("orders", m),
            payments: Rows::new("payments", m),
            racks: Rows::new("racks", m),
            aes_bills: Vec::new(),
        }
    }

    /// sync brings every collection up to now, side by side.
    pub async fn sync(&mut self, db: &DocDb, tid: &str, metal: &str) -> Result<()> {
        let m = metal_to_bson(metal);
        let (_, _, _, _, _, _, _, _, sent) = tokio::try_join!(
            self.invoices.sync(db, tid),
            self.retail.sync(db, tid),
            self.products.sync(db, tid),
            self.works.sync(db, tid),
            self.customers.sync(db, tid),
            self.orders.sync(db, tid),
            self.payments.sync(db, tid),
            self.racks.sync(db, tid),
            db.find_aes_invoices_to(tid),
        )?;
        self.aes_bills = sent.iter().filter_map(|(_, raw, _)| decode_record_bson("invoices", raw, Some(m)).ok()).filter(|r| !r.is_delete).map(Arc::new).collect();
        Ok(())
    }
}

impl AiBook {
    /// build works a book out from a company's records as they are now.
    pub fn build(from: &BookRows, company: Company, metal: &str, imitation: bool) -> Self {
        let all = |r: &Rows| r.iter().cloned().collect::<Vec<_>>();
        let (inv_recs, ret_recs, prod_recs, cust_recs, pay_recs) = (all(&from.invoices), all(&from.retail), all(&from.products), all(&from.customers), all(&from.payments));

        let mut bills = Vec::with_capacity(inv_recs.len() + ret_recs.len());
        let mut purchases = Vec::new();
        let mut invoice_on = FxHashMap::with_capacity_and_hasher(inv_recs.len(), FxBuildHasher);
        for r in inv_recs {
            if r.status != "draft" {
                if let Some(d) = r.date_day {
                    invoice_on.insert(r.id.clone(), d);
                }
                if r.type_field == "purchase" {
                    purchases.push(r);
                } else if sale_sign(&r) != 0.0 {
                    bills.push(r);
                }
            }
        }

        let mut rate_day = String::new();
        let mut fine_rate = 0i64;
        for r in ret_recs {
            for l in &r.lines {
                if l.fine_rate_paise > 0 && r.date >= rate_day {
                    rate_day = r.date.clone();
                    fine_rate = l.fine_rate_paise;
                }
            }
            if sale_sign(&r) != 0.0 {
                bills.push(r);
            }
        }

        let mut cuts: Vec<(String, i64)> = Vec::new();
        for r in &pay_recs {
            for p in &r.parts {
                if p.mode == "cut" && p.rate_paise > 0 {
                    cuts.push((r.date.clone(), p.rate_paise));
                }
            }
        }
        cuts.sort_by(|a, b| b.0.cmp(&a.0));
        for (d, rp) in cuts.into_iter().take(5) {
            if d > rate_day {
                rate_day = d;
                fine_rate = rp;
            }
        }

        let mut by_product = FxHashMap::with_capacity_and_hasher(prod_recs.len(), FxBuildHasher);
        for (idx, p) in prod_recs.iter().enumerate() {
            by_product.insert(p.id.clone(), idx);
        }

        let mut customers = FxHashMap::with_capacity_and_hasher(cust_recs.len(), FxBuildHasher);
        let mut phone_customer = FxHashMap::default();
        for r in cust_recs {
            for p in &r.phones {
                let pk = phone_key(p);
                if !pk.is_empty() {
                    phone_customer.entry(pk).or_insert_with(|| r.id.clone());
                }
            }
            customers.insert(r.id.clone(), r);
        }

        let metal_def = company.metal_def(metal).unwrap_or_default();
        let group_of = product_group_names(&company);

        Self {
            metal: metal.to_string(),
            imitation,
            today: today_number(),
            company,
            metal_def,
            bills,
            purchases,
            products: prod_recs,
            works: all(&from.works),
            payments: pay_recs,
            orders: all(&from.orders),
            racks: all(&from.racks),
            aes_bills: from.aes_bills.clone(),
            customers,
            by_product,
            phone_customer,
            invoice_on,
            group_of,
            fine_rate,
        }
    }

    pub fn data_start(&self) -> i32 {
        let mut first = self.today;
        for r in self.bills.iter().chain(self.purchases.iter()) {
            if let Some(d) = r.date_day {
                if d < first {
                    first = d;
                }
            }
        }
        first
    }

    pub fn party_identity(&self, r: &Record) -> (String, String, String) {
        if !r.customer_id.is_empty() {
            let c = self.customers.get(&r.customer_id);
            let phone = c.and_then(|cu| cu.phones.first()).cloned().unwrap_or_default();
            let name = c
                .map(|cu| cu.name.as_str())
                .filter(|s| !s.is_empty())
                .or_else(|| (!r.customer_name.is_empty()).then_some(r.customer_name.as_str()))
                .or_else(|| (!r.name.is_empty()).then_some(r.name.as_str()))
                .unwrap_or("Customer")
                .to_string();
            return (format!("c:{}", r.customer_id), name, phone);
        }
        if let Some(first_phone) = r.phones.first() {
            let pk = phone_key(first_phone);
            if !pk.is_empty() {
                if let Some(cid) = self.phone_customer.get(&pk) {
                    let name = self
                        .customers
                        .get(cid)
                        .map(|cu| cu.name.as_str())
                        .filter(|s| !s.is_empty())
                        .or_else(|| (!r.name.is_empty()).then_some(r.name.as_str()))
                        .unwrap_or("Customer")
                        .to_string();
                    return (format!("c:{cid}"), name, first_phone.clone());
                }
                let name = if r.name.is_empty() { "Walk-in buyer" } else { r.name.as_str() }.to_string();
                return (format!("p:{pk}"), name, first_phone.clone());
            }
        }
        let n = r.name.trim();
        if !n.is_empty() {
            return (format!("n:{}", n.to_lowercase()), n.to_string(), String::new());
        }
        (String::new(), String::new(), String::new())
    }

    pub fn party_key(&self, r: &Record) -> String {
        if !r.customer_id.is_empty() {
            return format!("c:{}", r.customer_id);
        }
        if let Some(first_phone) = r.phones.first() {
            let pk = phone_key(first_phone);
            if !pk.is_empty() {
                if let Some(cid) = self.phone_customer.get(&pk) {
                    return format!("c:{cid}");
                }
                return format!("p:{pk}");
            }
        }
        let n = r.name.trim();
        if !n.is_empty() {
            return format!("n:{}", n.to_lowercase());
        }
        String::new()
    }

    pub fn bill_profit(&self, r: &Record) -> (f64, f64, bool) {
        let sgn = sale_sign(r);
        if sgn == 0.0 || r.is_settle {
            return (0.0, 0.0, false);
        }
        let mut amount = 0i64;
        let mut fine = 0i64;
        let mut any = false;
        let cost_by = |rate_type: &str, net_wt: i64, pieces: i64, rate: i64| -> i64 {
            match rate_type {
                "qty" | "piece" if net_wt == 0 && pieces > 0 => pieces * rate,
                "qty" => (net_wt * rate + 500) / 1000,
                _ => (net_wt * rate + 500_000) / 1_000_000,
            }
        };
        for l in &r.lines {
            let Some(&p_idx) = self.by_product.get(&l.product_id) else { continue };
            let p = &self.products[p_idx];
            let net_wt = l.net_mg();
            if self.imitation {
                let s_rate = first_nonzero(&[p.profit_sale_rate_paise, self.metal_def.sale_rate_paise, p.sale_rate_paise]);
                let p_rate = first_nonzero(&[p.profit_purchase_rate_paise, self.metal_def.purchase_rate_paise, p.purchase_rate_paise]);
                let bill_rate = if l.rate_paise != 0 { l.rate_paise } else { s_rate };
                if bill_rate == 0 && p_rate == 0 {
                    continue;
                }
                let sold = if l.amount_paise != 0 { l.amount_paise } else { (net_wt * bill_rate + 500_000) / 1_000_000 } - l.discount_paise;
                let cost = match l.rate_type.as_str() {
                    "qty" | "piece" if net_wt == 0 && l.pieces > 0 => l.pieces * p_rate,
                    "qty" => (net_wt * p_rate + 500) / 1000,
                    _ => (net_wt * p_rate + 500_000) / 1_000_000,
                };
                amount += sold - cost;
                any = true;
            } else if l.rate_type == "retail" {
                let sold_rate = retail_rate(l);
                let p_wst = first_nonzero(&[p.profit_purchase_wastage_bps, self.metal_def.purchase_wastage_bps, p.purchase_wastage_bps]);
                let touch = l.stock_touch();
                let f_rate = rate_milli_of(l.fine_rate_paise, l.fine_rate_milli);
                if touch > 0 && f_rate > 0 {
                    let bought_rate = (f_rate * (touch + p_wst) + 5000) / 10000;
                    let val = if l.retail_unit == "fixed" {
                        l.amount_paise - (net_wt * bought_rate + 5000) / 10000 - l.discount_paise
                    } else {
                        let labour = if l.amount_paise > 0 { l.amount_paise - (net_wt * sold_rate + 5000) / 10000 } else { 0 };
                        ((net_wt * (sold_rate - bought_rate) + 5000) / 10000) + labour - l.discount_paise
                    };
                    amount += val;
                    any = true;
                }
            } else {
                let s_rate = first_nonzero(&[p.profit_sale_rate_paise, self.metal_def.sale_rate_paise, p.sale_rate_paise]);
                let p_rate = first_nonzero(&[p.profit_purchase_rate_paise, self.metal_def.purchase_rate_paise, p.purchase_rate_paise]);
                let s_wst = first_nonzero(&[p.profit_sale_wastage_bps, self.metal_def.sale_wastage_bps, p.sale_wastage_bps]);
                let p_wst = first_nonzero(&[p.profit_purchase_wastage_bps, self.metal_def.purchase_wastage_bps, p.purchase_wastage_bps]);
                if s_rate == 0 && p_rate == 0 && s_wst == 0 && p_wst == 0 {
                    continue;
                }
                let touch = l.stock_touch();
                let bill_rate = if l.rate_paise != 0 { l.rate_paise } else { s_rate };
                let bill_wst = if l.wastage_bps != 0 { l.wastage_bps } else { s_wst };
                let cost_paise = cost_by(&l.rate_type, net_wt, l.pieces, p_rate);
                let sold_amt = if l.amount_paise != 0 { l.amount_paise } else { cost_by(&l.rate_type, net_wt, l.pieces, bill_rate) } - l.discount_paise;
                amount += sold_amt - cost_paise;
                let sold_fine = if l.fine_mg != 0 { l.fine_mg } else { (net_wt * (touch + bill_wst) + 5000) / 10000 };
                fine += sold_fine - (net_wt * (touch + p_wst) + 5000) / 10000;
                any = true;
            }
        }
        (sgn * amount as f64, sgn * fine as f64, any)
    }

    pub fn profit_daily_series(&self) -> (FxHashMap<i32, f64>, FxHashMap<i32, f64>) {
        let mut by_amount: FxHashMap<i32, f64> = FxHashMap::default();
        let mut by_fine: FxHashMap<i32, f64> = FxHashMap::default();

        for r in &self.bills {
            let Some(d) = r.date_day else { continue };
            let (amt, fine, any) = self.bill_profit(r);
            if any {
                *by_amount.entry(d).or_insert(0.0) += amt;
                if !self.imitation {
                    *by_fine.entry(d).or_insert(0.0) += fine;
                }
            }
        }

        let mut step_by_id: FxHashMap<&str, &ProcessStep> = FxHashMap::default();
        for p in &self.products {
            for s in &p.processes {
                step_by_id.insert(s.id.as_str(), s);
            }
        }
        let mut first_non_own: FxHashMap<&str, &str> = FxHashMap::default();
        for w in &self.works {
            if !w.process_id.is_empty() && !w.is_settle && !w.process_own {
                first_non_own.entry(w.process_id.as_str()).or_insert(w.id.as_str());
            }
        }
        for w in &self.works {
            if w.process_id.is_empty() || w.is_settle {
                continue;
            }
            let Some(&s) = step_by_id.get(w.process_id.as_str()) else { continue };
            if s.customer_id == SELF_CUSTOMER {
                continue;
            }
            let Some(d) = w.date_day else { continue };
            let first = first_non_own.get(w.process_id.as_str()).is_some_and(|&fid| fid == w.id);
            let billed = work_charge(&self.company, s, w, first);
            *by_amount.entry(d).or_insert(0.0) += (billed - w.amount_paise) as f64;
        }
        (by_amount, by_fine)
    }

    pub fn build_actual_lookup(&self) -> BookActualsPayload {
        let mut sales_amt: HashMap<i32, f64> = HashMap::new();
        let mut sales_wt: HashMap<i32, f64> = HashMap::new();
        let mut sales_fine: HashMap<i32, f64> = HashMap::new();
        let mut party_sales: HashMap<i32, f64> = HashMap::new();
        let mut prod_daily: HashMap<String, HashMap<i32, f64>> = HashMap::new();
        let mut cust_days_set: FxHashMap<String, FxHashSet<i32>> = FxHashMap::default();

        for r in &self.bills {
            let s = sale_sign(r);
            if s == 0.0 {
                continue;
            }
            let Some(d) = r.date_day else { continue };
            let amt = s * r.amount_paise as f64;
            *sales_amt.entry(d).or_insert(0.0) += amt;
            let (mut w_sum, mut f_sum) = (0i64, 0i64);
            for l in &r.lines {
                let net = l.net_mg();
                w_sum += net;
                if !self.imitation {
                    f_sum += l.fine_mg_eff();
                }
                if !l.product_id.is_empty() {
                    *prod_daily.entry(l.product_id.clone()).or_default().entry(d).or_insert(0.0) += s * net as f64;
                }
            }
            *sales_wt.entry(d).or_insert(0.0) += s * w_sum as f64;
            if !self.imitation {
                *sales_fine.entry(d).or_insert(0.0) += s * f_sum as f64;
            }
            if s > 0.0 && amt > 0.0 {
                let key = self.party_key(r);
                if !key.is_empty() {
                    *party_sales.entry(d).or_insert(0.0) += amt;
                    cust_days_set.entry(key).or_default().insert(d);
                }
            }
        }

        let mut sales_daily = HashMap::with_capacity(3);
        sales_daily.insert("amount".into(), sales_amt);
        sales_daily.insert("weight".into(), sales_wt);
        if !self.imitation {
            sales_daily.insert("fine".into(), sales_fine);
        }

        let (p_amt, p_fine) = self.profit_daily_series();
        let mut profit_daily = HashMap::with_capacity(2);
        profit_daily.insert("amount".into(), p_amt.into_iter().collect());
        if !self.imitation {
            profit_daily.insert("fine".into(), p_fine.into_iter().collect());
        }

        let mut cust_days = HashMap::with_capacity(cust_days_set.len());
        for (k, days_set) in cust_days_set {
            let mut ds: Vec<i32> = days_set.into_iter().collect();
            ds.sort_unstable();
            cust_days.insert(k, ds);
        }

        BookActualsPayload { today: self.today, sales_daily, party_sales, profit_daily, prod_daily, cust_days }
    }
}

pub fn measure_outcome(
    actuals: &BookActualsPayload,
    kind: &str,
    measure: &str,
    target_id: &str,
    made_day: &str,
    target_day: &str,
) -> Option<f64> {
    let to_n = day_number(target_day)?;
    if to_n >= actuals.today {
        return None;
    }
    let from_n = match kind {
        "customers" => day_number(made_day)? + 1,
        "sales_day" | "profit_day" => to_n,
        _ => day_number(made_day)?,
    };
    let sum_window = |m: &HashMap<i32, f64>| -> f64 {
        (from_n..=to_n).filter_map(|d| m.get(&d)).sum()
    };
    match kind {
        "sales_day" | "sales_7" | "sales_30" => actuals.sales_daily.get(measure).map(sum_window),
        "profit_day" | "profit_7" | "profit_30" => actuals.profit_daily.get(measure).map(sum_window),
        "demand_30" | "reorder" => Some(actuals.prod_daily.get(target_id).map(sum_window).unwrap_or(0.0)),
        "customers" => Some(sum_window(&actuals.party_sales)),
        _ => None,
    }
}

#[inline] pub fn first_nonzero(vals: &[i64]) -> i64 { vals.iter().copied().find(|&v| v != 0).unwrap_or(0) }
#[inline] pub fn rate_milli_of(paise: i64, milli: i64) -> i64 { if milli != 0 { milli } else { paise * 10 } }
#[inline] pub fn retail_rate(l: &Line) -> i64 { (rate_milli_of(l.fine_rate_paise, l.fine_rate_milli) * (l.touch_bps + l.wastage_bps) + 5000) / 10000 }

pub fn rate_basis(company: &Company, template_id: &str) -> (bool, bool) {
    company
        .work_templates
        .iter()
        .find(|t| t.id == template_id)
        .map(|t| match t.kind.as_str() {
            "piece" => (false, true),
            "net_weight_piece" => (true, true),
            _ => (true, false),
        })
        .unwrap_or((false, false))
}

pub fn work_units(w: &Record) -> (i64, i64) {
    let mg = if w.type_field == "diff" { w.weight_mg } else { w.net_mg };
    (mg, w.piece_rows.iter().map(|r| r.pieces).sum())
}

fn scaled_milli(qty: i64, rate_milli: i64, div: i128) -> Result<i64, ()> {
    if qty == 0 || rate_milli == 0 {
        return Ok(0);
    }
    let prod = (qty as i128).checked_mul(rate_milli as i128).ok_or(())?;
    let half = div / 2;
    let val = if prod >= 0 { (prod + half) / div } else { (prod - half) / div };
    (val.abs() <= MAX_MONEY as i128).then_some(val as i64).ok_or(())
}

pub fn own_charge(w: &Record) -> i64 {
    let mut sum = 0i64;
    if w.piece_rows.is_empty() {
        sum += scaled_milli(w.process_pieces, rate_milli_of(w.process_piece_rate, w.process_piece_rate_milli), 10).unwrap_or(0);
    } else {
        for r in &w.piece_rows {
            sum += scaled_milli(r.pieces, rate_milli_of(r.customer_rate, r.customer_rate_milli), 10).unwrap_or(0);
        }
    }
    let (mg, _) = work_units(w);
    sum + scaled_milli(mg, rate_milli_of(w.process_gram_rate, w.process_gram_rate_milli), 10_000).unwrap_or(0)
}

pub fn work_charge(company: &Company, s: &ProcessStep, w: &Record, first: bool) -> i64 {
    if w.process_own {
        return own_charge(w);
    }
    let (grams, pieces) = rate_basis(company, &s.template_id);
    if !grams && !pieces {
        return if first { s.rate_paise } else { 0 };
    }
    let (mg, pcs) = work_units(w);
    let mut sum = 0i64;
    if grams {
        sum += scaled_milli(mg, rate_milli_of(s.rate_paise, s.rate_milli), 10_000).unwrap_or(0);
    }
    if pieces {
        sum += scaled_milli(pcs, rate_milli_of(s.piece_rate, s.piece_rate_milli), 10).unwrap_or(0);
    }
    sum
}

pub fn decode_record_bson(kind: &str, raw: &[u8], filter_metal_bson: Option<&str>) -> Result<Record> {
    let rd = RawDocument::from_bytes(raw)?;

    // Fast zero-allocation pre-scan of top-level delete flag and metal before decoding nested arrays.
    let mut rec_m_bson = "";
    for elem in rd.iter_elements() {
        let elem = elem?;
        match elem.key() {
            "is_delete" if elem.element_type() == ElementType::Boolean => {
                if elem.value()?.as_bool().unwrap_or(false) {
                    return Ok(Record { is_delete: true, ..Default::default() });
                }
            }
            "c" if elem.element_type() == ElementType::String => {
                rec_m_bson = elem.value()?.as_str().unwrap_or_default();
            }
            _ => {}
        }
    }
    if let Some(target_m) = filter_metal_bson {
        if rec_m_bson != target_m && metal_from_bson(rec_m_bson) != metal_from_bson(target_m) {
            anyhow::bail!("metal mismatch");
        }
    }

    let mut rec = Record { kind: kind.to_string(), ..Default::default() };
    for elem in rd.iter_elements() {
        let elem = elem?;
        let key = elem.key();
        let val = elem.value()?;
        match key {
            "_id" => if let Some(s) = val.as_str() { rec.id = s.to_string(); },
            "tid" => if let Some(s) = val.as_str() { rec.tenant_id = s.to_string(); },
            "code" => if let Some(s) = val.as_str() { rec.code = s.to_string(); },
            "type" => if let Some(s) = val.as_str() { rec.type_field = s.to_string(); },
            "status" => if let Some(s) = val.as_str() { rec.status = s.to_string(); },
            "date" => if let Some(s) = val.as_str() {
                rec.date_day = day_number(s);
                rec.date = s.to_string();
            },
            "due" => if let Some(s) = val.as_str() { rec.due = s.to_string(); },
            "conv_id" => if let Some(s) = val.as_str() { rec.converted_id = s.to_string(); },
            "inv_id" => if let Some(s) = val.as_str() { rec.invoice_id = s.to_string(); },
            "dir" => if let Some(s) = val.as_str() { rec.direction = s.to_string(); },
            "aes_to" => if let Some(s) = val.as_str() { rec.aes_to = s.to_string(); },
            "aes_ok" => if let Some(s) = val.as_str() { rec.aes_ok = s.to_string(); },
            "gstin" => if let Some(s) = val.as_str() { rec.gstin = s.to_string(); },
            "uname" => if let Some(s) = val.as_str() { rec.uname = s.to_string(); },
            "amt" => rec.amount_paise = raw_i64(val),
            "paid" => rec.paid_paise = raw_i64(val),
            "cus_id" => if let Some(s) = val.as_str() { rec.customer_id = s.to_string(); },
            "cus_name" => if let Some(s) = val.as_str() { rec.customer_name = s.to_string(); },
            "name" => if let Some(s) = val.as_str() { rec.name = s.to_string(); },
            "grp" => if let Some(s) = val.as_str() { rec.group = s.to_string(); },
            "min_wt" => rec.min_stock_mg = raw_i64(val),
            "r_qty" => if let Some(s) = val.as_str() { rec.rack_qty = s.to_string(); },
            "box" => rec.is_box = val.as_bool().unwrap_or(false),
            "s_rate" => rec.sale_rate_paise = raw_i64(val),
            "p_rate" => rec.purchase_rate_paise = raw_i64(val),
            "s_wst" => rec.sale_wastage_bps = raw_i64(val),
            "p_wst" => rec.purchase_wastage_bps = raw_i64(val),
            "pf_s_rate" => rec.profit_sale_rate_paise = raw_i64(val),
            "pf_p_rate" => rec.profit_purchase_rate_paise = raw_i64(val),
            "pf_s_wst" => rec.profit_sale_wastage_bps = raw_i64(val),
            "pf_p_wst" => rec.profit_purchase_wastage_bps = raw_i64(val),
            "wt" => rec.weight_mg = raw_i64(val),
            "net" => rec.net_mg = raw_i64(val),
            "fine" => rec.fine_mg = raw_i64(val),
            "tpl_id" => if let Some(s) = val.as_str() { rec.template_id = s.to_string(); },
            "open" => rec.open = val.as_bool().unwrap_or(false),
            "dn_d" => if let Some(s) = val.as_str() { rec.done_date = s.to_string(); },
            "due_ntf" => if let Some(s) = val.as_str() { rec.due_sent = s.to_string(); },
            "prc_id" => if let Some(s) = val.as_str() { rec.process_id = s.to_string(); },
            "prc_own" => rec.process_own = val.as_bool().unwrap_or(false),
            "prc_g_rate" => rec.process_gram_rate = raw_i64(val),
            "prc_g_rate_m" => rec.process_gram_rate_milli = raw_i64(val),
            "prc_pcs" => rec.process_pieces = raw_i64(val),
            "prc_p_rate" => rec.process_piece_rate = raw_i64(val),
            "prc_p_rate_m" => rec.process_piece_rate_milli = raw_i64(val),
            "c_at" => rec.created_at = raw_dt(val),
            "is_settle" => rec.is_settle = val.as_bool().unwrap_or(false),
            "phones" => if let Some(arr) = val.as_array() {
                for v in arr {
                    if let Ok(RawBsonRef::String(s)) = v {
                        rec.phones.push(s.to_string());
                    }
                }
            },
            "lines" => if let Some(arr) = val.as_array() {
                for item in arr {
                    if let Ok(RawBsonRef::Document(ld)) = item {
                        let mut l = Line::default();
                        for le in ld.iter_elements() {
                            let le = le?;
                            let lv = le.value()?;
                            match le.key() {
                                "pro_id" => if let Some(s) = lv.as_str() { l.product_id = s.to_string(); },
                                "desc" => if let Some(s) = lv.as_str() { l.description = s.to_string(); },
                                "c" => if let Some(s) = lv.as_str() { l.metal = metal_from_bson(s); },
                                "touch" => l.touch_bps = raw_i64(lv),
                                "t_to" => l.touch_to_bps = raw_i64(lv),
                                "wt" => l.weight_mg = raw_i64(lv),
                                "net" => l.net_weight_mg = raw_i64(lv),
                                "wst" => l.wastage_bps = raw_i64(lv),
                                "fine" => l.fine_mg = raw_i64(lv),
                                "rate_t" => if let Some(s) = lv.as_str() { l.rate_type = s.to_string(); },
                                "pcs" => l.pieces = raw_i64(lv),
                                "rate" => l.rate_paise = raw_i64(lv),
                                "amt" => l.amount_paise = raw_i64(lv),
                                "s_touch" => l.stock_touch_bps = raw_i64(lv),
                                "f_rate" => l.fine_rate_paise = raw_i64(lv),
                                "f_rate_m" => l.fine_rate_milli = raw_i64(lv),
                                "r_u" => if let Some(s) = lv.as_str() { l.retail_unit = s.to_string(); },
                                "disc" => l.discount_paise = raw_i64(lv),
                                _ => {}
                            }
                        }
                        rec.lines.push(l);
                    }
                }
            },
            "parts" => if let Some(arr) = val.as_array() {
                push_pay_parts(arr, &mut rec.parts)?;
            },
            "pays" if kind == "retail" => if let Some(arr) = val.as_array() {
                for item in arr {
                    if let Ok(RawBsonRef::Document(rp)) = item {
                        for pe in rp.iter_elements() {
                            let pe = pe?;
                            match pe.key() {
                                "date" => if let Ok(RawBsonRef::String(s)) = pe.value() { rec.pay_dates.push(s.to_string()); },
                                "parts" => if let Ok(RawBsonRef::Array(sp)) = pe.value() { push_pay_parts(sp, &mut rec.parts)?; },
                                _ => {}
                            }
                        }
                    }
                }
            },
            "stk" => if let Some(arr) = val.as_array() {
                for item in arr {
                    if let Ok(RawBsonRef::Document(sd)) = item {
                        let mut st = Stock::default();
                        for se in sd.iter_elements() {
                            let se = se?;
                            let sv = se.value()?;
                            match se.key() {
                                "touch" => st.touch_bps = raw_i64(sv),
                                "wt" => st.weight_mg = raw_i64(sv),
                                "at" => if let Some(dt) = raw_dt(sv) { st.added_at = dt.to_rfc3339(); },
                                _ => {}
                            }
                        }
                        rec.stocks.push(st);
                    }
                }
            },
            "prc" => if let Some(arr) = val.as_array() {
                for item in arr {
                    if let Ok(RawBsonRef::Document(pd)) = item {
                        let mut step = ProcessStep::default();
                        for pe in pd.iter_elements() {
                            let pe = pe?;
                            let pv = pe.value()?;
                            match pe.key() {
                                "id" => if let Some(s) = pv.as_str() { step.id = s.to_string(); },
                                "name" => if let Some(s) = pv.as_str() { step.name = s.to_string(); },
                                "tpl" => if let Some(s) = pv.as_str() { step.template_id = s.to_string(); },
                                "cus_id" => if let Some(s) = pv.as_str() { step.customer_id = s.to_string(); },
                                "rate" => step.rate_paise = raw_i64(pv),
                                "rate_m" => step.rate_milli = raw_i64(pv),
                                "p_rate" => step.piece_rate = raw_i64(pv),
                                "p_rate_m" => step.piece_rate_milli = raw_i64(pv),
                                "status" => if let Some(s) = pv.as_str() { step.status = s.to_string(); },
                                "e_rate" => step.emp_rate = raw_i64(pv),
                                "done_at" => step.completed_at = raw_dt(pv),
                                _ => {}
                            }
                        }
                        rec.processes.push(step);
                    }
                }
            },
            "w_pcs" => if let Some(arr) = val.as_array() {
                for item in arr {
                    if let Ok(RawBsonRef::Document(wd)) = item {
                        let mut wp = WorkPiece::default();
                        for we in wd.iter_elements() {
                            let we = we?;
                            let wv = we.value()?;
                            match we.key() {
                                "pcs" => wp.pieces = raw_i64(wv),
                                "wt" => wp.weight_mg = raw_i64(wv),
                                "c_rate" => wp.customer_rate = raw_i64(wv),
                                "c_rate_m" => wp.customer_rate_milli = raw_i64(wv),
                                _ => {}
                            }
                        }
                        rec.piece_rows.push(wp);
                    }
                }
            },
            _ => {}
        }
    }
    Ok(rec)
}

fn push_pay_parts(arr: &bson::raw::RawArray, parts: &mut Vec<PayPart>) -> Result<()> {
    for item in arr {
        if let Ok(RawBsonRef::Document(pd)) = item {
            let mut p = PayPart::default();
            for pe in pd.iter_elements() {
                let pe = pe?;
                let pv = pe.value()?;
                match pe.key() {
                    "mode" => if let Some(s) = pv.as_str() { p.mode = s.to_string(); },
                    "method" => if let Some(s) = pv.as_str() { p.method = s.to_string(); },
                    "rate" => p.rate_paise = raw_i64(pv),
                    _ => {}
                }
            }
            parts.push(p);
        }
    }
    Ok(())
}
