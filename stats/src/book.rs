use std::collections::{HashMap, HashSet};

use anyhow::Result;
use bson::{Bson, Document};
use chrono::{DateTime, FixedOffset, Utc};

use crate::auth::{load_company, AuthState};
use crate::docdb::{doc_dt, doc_i64, DocDb};
use crate::models::{
    metal_from_bson, metal_to_bson, BookActualsPayload, Company, Line, MetalSetting, PayPart,
    ProcessStep, RangeGroup, Record, Stock, WorkPiece,
};

const MAX_MONEY: i64 = 1_000_000_000_000;
pub const SELF_CUSTOMER: &str = "self";

pub fn ist_zone() -> FixedOffset {
    FixedOffset::east_opt(19800).unwrap()
}

pub fn day_number(d: &str) -> Option<i32> {
    let nd = chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()?;
    let epoch = chrono::NaiveDate::from_ymd_opt(1970, 1, 1).unwrap();
    Some((nd - epoch).num_days() as i32)
}

pub fn day_string(n: i32) -> String {
    DateTime::from_timestamp(n as i64 * 86400, 0)
        .unwrap_or_else(Utc::now)
        .format("%Y-%m-%d")
        .to_string()
}

pub fn today_number() -> i32 {
    let today_str = Utc::now()
        .with_timezone(&ist_zone())
        .format("%Y-%m-%d")
        .to_string();
    day_number(&today_str).unwrap_or(0)
}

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

pub fn measure_of(r: &Record, measure: &str) -> f64 {
    let mut s = 0i64;
    match measure {
        "weight" => {
            for l in &r.lines {
                s += l.net_mg();
            }
        }
        "fine" => {
            for l in &r.lines {
                s += l.fine_mg_eff();
            }
        }
        _ => s = r.amount_paise,
    }
    s as f64
}

pub fn phone_key(s: &str) -> String {
    let digits: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() > 10 {
        digits[digits.len() - 10..].to_string()
    } else {
        digits
    }
}

pub fn group_path_of(groups: &[RangeGroup], g: &RangeGroup) -> String {
    let mut parts = vec![g.name.clone()];
    let mut seen: HashSet<&str> = HashSet::new();
    seen.insert(&g.id);
    let mut par_id = g.parent.as_str();
    for _ in 0..8 {
        if par_id.is_empty() || seen.contains(par_id) {
            break;
        }
        if let Some(pg) = groups.iter().find(|x| x.id == par_id) {
            seen.insert(&pg.id);
            parts.push(pg.name.clone());
            par_id = pg.parent.as_str();
        } else {
            break;
        }
    }
    parts.reverse();
    parts.join(" / ")
}

pub fn product_group_names(company: &Company) -> HashMap<String, String> {
    let mut out: HashMap<String, String> = HashMap::new();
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
    pub bills: Vec<Record>,
    pub purchases: Vec<Record>,
    pub products: Vec<Record>,
    pub works: Vec<Record>,
    pub payments: Vec<Record>,
    pub orders: Vec<Record>,
    pub racks: Vec<Record>,
    pub aes_bills: Vec<Record>,
    pub customers: HashMap<String, Record>,
    pub by_product: HashMap<String, usize>,
    pub phone_customer: HashMap<String, String>,
    pub invoice_on: HashMap<String, i32>,
    pub group_of: HashMap<String, String>,
    pub fine_rate: i64,
}

impl AiBook {
    pub async fn load(
        db: &DocDb,
        auth: &AuthState,
        tid: &str,
        metal: &str,
        imitation: bool,
    ) -> Result<Self> {
        let m_bson = metal_to_bson(metal).to_string();
        let ks = &db.main_ks;

        let (
            inv_raw,
            ret_raw,
            prod_raw,
            work_raw,
            cust_raw,
            ord_raw,
            pay_raw,
            rack_raw,
            aes_raw,
            company,
        ) = tokio::try_join!(
            db.find_by_tid(ks, "invoices", tid),
            db.find_by_tid(ks, "retail", tid),
            db.find_by_tid(ks, "products", tid),
            db.find_by_tid(ks, "works", tid),
            db.find_by_tid(ks, "customers", tid),
            db.find_by_tid(ks, "orders", tid),
            db.find_by_tid(ks, "payments", tid),
            db.find_by_tid(ks, "racks", tid),
            db.find_aes_invoices_to(tid),
            load_company(db, auth, tid),
        )?;

        let mut bills = Vec::with_capacity(inv_raw.len() + ret_raw.len());
        let mut purchases = Vec::new();
        let mut invoice_on = HashMap::new();
        for (_, raw, _) in inv_raw {
            if let Ok(r) = decode_record_bson("invoices", &raw, Some(&m_bson)) {
                if !r.is_delete && r.status != "draft" {
                    if let Some(d) = day_number(&r.date) {
                        invoice_on.insert(r.id.clone(), d);
                    }
                    if r.type_field == "purchase" {
                        purchases.push(r);
                    } else if sale_sign(&r) != 0.0 {
                        bills.push(r);
                    }
                }
            }
        }

        let mut rate_day = String::new();
        let mut fine_rate = 0i64;
        for (_, raw, _) in ret_raw {
            if let Ok(r) = decode_record_bson("retail", &raw, Some(&m_bson)) {
                if !r.is_delete {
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
            }
        }

        let mut payments = Vec::with_capacity(pay_raw.len());
        let mut cuts: Vec<(String, i64)> = Vec::new();
        for (_, raw, _) in pay_raw {
            if let Ok(r) = decode_record_bson("payments", &raw, Some(&m_bson)) {
                if !r.is_delete {
                    for p in &r.parts {
                        if p.mode == "cut" && p.rate_paise > 0 {
                            cuts.push((r.date.clone(), p.rate_paise));
                        }
                    }
                    payments.push(r);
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

        let mut products = Vec::with_capacity(prod_raw.len());
        let mut by_product = HashMap::with_capacity(prod_raw.len());
        for (_, raw, _) in prod_raw {
            if let Ok(r) = decode_record_bson("products", &raw, Some(&m_bson)) {
                if !r.is_delete {
                    let idx = products.len();
                    by_product.insert(r.id.clone(), idx);
                    products.push(r);
                }
            }
        }

        let mut works = Vec::with_capacity(work_raw.len());
        for (_, raw, _) in work_raw {
            if let Ok(r) = decode_record_bson("works", &raw, Some(&m_bson)) {
                if !r.is_delete {
                    works.push(r);
                }
            }
        }

        let mut customers = HashMap::with_capacity(cust_raw.len());
        let mut phone_customer = HashMap::new();
        for (_, raw, _) in cust_raw {
            if let Ok(r) = decode_record_bson("customers", &raw, None) {
                if !r.is_delete {
                    for p in &r.phones {
                        let pk = phone_key(p);
                        if !pk.is_empty() {
                            phone_customer.entry(pk).or_insert_with(|| r.id.clone());
                        }
                    }
                    customers.insert(r.id.clone(), r);
                }
            }
        }

        let mut orders = Vec::with_capacity(ord_raw.len());
        for (_, raw, _) in ord_raw {
            if let Ok(r) = decode_record_bson("orders", &raw, Some(&m_bson)) {
                if !r.is_delete {
                    orders.push(r);
                }
            }
        }

        let mut racks = Vec::with_capacity(rack_raw.len());
        for (_, raw, _) in rack_raw {
            if let Ok(r) = decode_record_bson("racks", &raw, Some(&m_bson)) {
                if !r.is_delete {
                    racks.push(r);
                }
            }
        }

        let mut aes_bills = Vec::new();
        for (_, raw, _) in aes_raw {
            if let Ok(r) = decode_record_bson("invoices", &raw, Some(&m_bson)) {
                if !r.is_delete {
                    aes_bills.push(r);
                }
            }
        }

        let metal_def = company.metal_def(metal).unwrap_or_default();
        let group_of = product_group_names(&company);

        Ok(Self {
            metal: metal.to_string(),
            imitation,
            today: today_number(),
            company,
            metal_def,
            bills,
            purchases,
            products,
            works,
            payments,
            orders,
            racks,
            aes_bills,
            customers,
            by_product,
            phone_customer,
            invoice_on,
            group_of,
            fine_rate,
        })
    }

    pub fn data_start(&self) -> i32 {
        let mut first = self.today;
        for r in self.bills.iter().chain(self.purchases.iter()) {
            if let Some(d) = day_number(&r.date) {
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
            let phone = c
                .and_then(|cu| cu.phones.first())
                .cloned()
                .unwrap_or_default();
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
                let name = if r.name.is_empty() {
                    "Walk-in buyer".to_string()
                } else {
                    r.name.clone()
                };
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
        self.party_identity(r).0
    }

    pub fn bill_profit(&self, r: &Record) -> (f64, f64, bool) {
        let sgn = sale_sign(r);
        if sgn == 0.0 || r.is_settle {
            return (0.0, 0.0, false);
        }
        let mut amount = 0i64;
        let mut fine = 0i64;
        let mut any = false;
        for l in &r.lines {
            let Some(&p_idx) = self.by_product.get(&l.product_id) else {
                continue;
            };
            let p = &self.products[p_idx];
            if self.imitation {
                let s_rate = first_nonzero(&[p.profit_sale_rate_paise, self.metal_def.sale_rate_paise, p.sale_rate_paise]);
                let p_rate = first_nonzero(&[p.profit_purchase_rate_paise, self.metal_def.purchase_rate_paise, p.purchase_rate_paise]);
                let bill_rate = if l.rate_paise != 0 { l.rate_paise } else { s_rate };
                if bill_rate == 0 && p_rate == 0 {
                    continue;
                }
                let net_wt = if l.net_weight_mg != 0 { l.net_weight_mg } else { l.weight_mg };
                let sold = if l.amount_paise != 0 {
                    l.amount_paise - l.discount_paise
                } else {
                    (net_wt * bill_rate + 500_000) / 1_000_000 - l.discount_paise
                };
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
                let touch = if l.stock_touch_bps > 0 { l.stock_touch_bps } else { l.touch_bps };
                let f_rate = rate_milli_of(l.fine_rate_paise, l.fine_rate_milli);
                let net_wt = if l.net_weight_mg != 0 { l.net_weight_mg } else { l.weight_mg };
                if touch > 0 && f_rate > 0 {
                    let bought_rate = (f_rate * (touch + p_wst) + 5000) / 10000;
                    let labour = if l.amount_paise > 0 && l.retail_unit != "fixed" {
                        let metal_paise = (net_wt * sold_rate + 5000) / 10000;
                        l.amount_paise - metal_paise
                    } else {
                        l.amount_paise
                    };
                    let val = if l.retail_unit == "fixed" {
                        l.amount_paise - (net_wt * bought_rate + 5000) / 10000 - l.discount_paise
                    } else {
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
                let touch = if l.stock_touch_bps > 0 { l.stock_touch_bps } else { l.touch_bps };
                let net_wt = if l.net_weight_mg != 0 { l.net_weight_mg } else { l.weight_mg };
                let bill_rate = if l.rate_paise != 0 { l.rate_paise } else { s_rate };
                let bill_wst = if l.wastage_bps != 0 { l.wastage_bps } else { s_wst };
                let cost_paise = match l.rate_type.as_str() {
                    "qty" | "piece" if net_wt == 0 && l.pieces > 0 => l.pieces * p_rate,
                    "qty" => (net_wt * p_rate + 500) / 1000,
                    _ => (net_wt * p_rate + 500_000) / 1_000_000,
                };
                let sold_amt = if l.amount_paise != 0 {
                    l.amount_paise - l.discount_paise
                } else {
                    match l.rate_type.as_str() {
                        "qty" | "piece" if net_wt == 0 && l.pieces > 0 => l.pieces * bill_rate - l.discount_paise,
                        "qty" => (net_wt * bill_rate + 500) / 1000 - l.discount_paise,
                        _ => (net_wt * bill_rate + 500_000) / 1_000_000 - l.discount_paise,
                    }
                };
                amount += sold_amt - cost_paise;
                let sold_fine = if l.fine_mg != 0 {
                    l.fine_mg
                } else {
                    (net_wt * (touch + bill_wst) + 5000) / 10000
                };
                let cost_fine = (net_wt * (touch + p_wst) + 5000) / 10000;
                fine += sold_fine - cost_fine;
                any = true;
            }
        }
        (sgn * amount as f64, sgn * fine as f64, any)
    }

    pub fn profit_daily_series(&self) -> (HashMap<i32, f64>, HashMap<i32, f64>) {
        let mut by_amount: HashMap<i32, f64> = HashMap::new();
        let mut by_fine: HashMap<i32, f64> = HashMap::new();

        for r in &self.bills {
            let Some(d) = day_number(&r.date) else {
                continue;
            };
            let (amt, fine, any) = self.bill_profit(r);
            if any {
                *by_amount.entry(d).or_insert(0.0) += amt;
                if !self.imitation {
                    *by_fine.entry(d).or_insert(0.0) += fine;
                }
            }
        }

        // Work profit (only works tied to a non-self process step)
        let mut step_by_id: HashMap<&str, &ProcessStep> = HashMap::new();
        for p in &self.products {
            for s in &p.processes {
                step_by_id.insert(s.id.as_str(), s);
            }
        }
        let mut works_by_step: HashMap<&str, Vec<&Record>> = HashMap::new();
        for w in &self.works {
            if !w.process_id.is_empty() && !w.is_settle {
                works_by_step.entry(w.process_id.as_str()).or_default().push(w);
            }
        }

        for w in &self.works {
            if w.process_id.is_empty() || w.is_settle {
                continue;
            }
            let Some(&s) = step_by_id.get(w.process_id.as_str()) else {
                continue;
            };
            if s.customer_id == SELF_CUSTOMER {
                continue;
            }
            let Some(d) = day_number(&w.date) else {
                continue;
            };
            let step_works = works_by_step
                .get(w.process_id.as_str())
                .map(|v| v.as_slice())
                .unwrap_or(&[]);
            let mut non_own = 0usize;
            let mut first = false;
            for x in step_works {
                if !x.process_own {
                    if non_own == 0 && x.id == w.id {
                        first = true;
                    }
                    non_own += 1;
                }
            }
            let billed = work_charge(&self.company, s, w, first);
            *by_amount.entry(d).or_insert(0.0) += (billed - w.amount_paise) as f64;
        }

        (by_amount, by_fine)
    }

    pub fn build_actual_lookup(&self) -> BookActualsPayload {
        let mut sales_daily: HashMap<String, HashMap<i32, f64>> = HashMap::new();
        sales_daily.insert("amount".into(), HashMap::new());
        sales_daily.insert("weight".into(), HashMap::new());
        if !self.imitation {
            sales_daily.insert("fine".into(), HashMap::new());
        }
        let mut party_sales: HashMap<i32, f64> = HashMap::new();
        let mut prod_daily: HashMap<String, HashMap<i32, f64>> = HashMap::new();
        let mut cust_days_set: HashMap<String, HashMap<i32, ()>> = HashMap::new();

        for r in &self.bills {
            let s = sale_sign(r);
            if s == 0.0 {
                continue;
            }
            let Some(d) = day_number(&r.date) else {
                continue;
            };
            let amt = s * measure_of(r, "amount");
            *sales_daily.get_mut("amount").unwrap().entry(d).or_insert(0.0) += amt;
            *sales_daily.get_mut("weight").unwrap().entry(d).or_insert(0.0) +=
                s * measure_of(r, "weight");
            if !self.imitation {
                *sales_daily.get_mut("fine").unwrap().entry(d).or_insert(0.0) +=
                    s * measure_of(r, "fine");
            }
            let key = self.party_key(r);
            if !key.is_empty() && s > 0.0 && amt > 0.0 {
                *party_sales.entry(d).or_insert(0.0) += amt;
                cust_days_set.entry(key).or_default().insert(d, ());
            }
            for l in &r.lines {
                if !l.product_id.is_empty() {
                    let entry = prod_daily.entry(l.product_id.clone()).or_default();
                    *entry.entry(d).or_insert(0.0) += s * l.net_mg() as f64;
                }
            }
        }

        let (p_amt, p_fine) = self.profit_daily_series();
        let mut profit_daily: HashMap<String, HashMap<i32, f64>> = HashMap::new();
        profit_daily.insert("amount".into(), p_amt);
        if !self.imitation {
            profit_daily.insert("fine".into(), p_fine);
        }

        let mut cust_days: HashMap<String, Vec<i32>> = HashMap::with_capacity(cust_days_set.len());
        for (k, days_map) in cust_days_set {
            let mut ds: Vec<i32> = days_map.into_keys().collect();
            ds.sort_unstable();
            cust_days.insert(k, ds);
        }

        BookActualsPayload {
            today: self.today,
            sales_daily,
            party_sales,
            profit_daily,
            prod_daily,
            cust_days,
        }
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

    let mut sum_window = |m: &HashMap<i32, f64>| -> f64 {
        let mut s = 0.0;
        for d in from_n..=to_n {
            if let Some(&v) = m.get(&d) {
                s += v;
            }
        }
        s
    };

    match kind {
        "sales_day" | "sales_7" | "sales_30" => {
            actuals.sales_daily.get(measure).map(&mut sum_window)
        }
        "profit_day" | "profit_7" | "profit_30" => {
            actuals.profit_daily.get(measure).map(&mut sum_window)
        }
        "demand_30" | "reorder" => {
            let m = prod_daily_get(&actuals.prod_daily, target_id);
            Some(m.map(sum_window).unwrap_or(0.0))
        }
        "customers" => Some(sum_window(&actuals.party_sales)),
        _ => None,
    }
}

fn prod_daily_get<'a>(
    prod_daily: &'a HashMap<String, HashMap<i32, f64>>,
    target_id: &str,
) -> Option<&'a HashMap<i32, f64>> {
    prod_daily.get(target_id)
}

pub fn first_nonzero(vals: &[i64]) -> i64 {
    vals.iter().copied().find(|&v| v != 0).unwrap_or(0)
}

pub fn rate_milli_of(paise: i64, milli: i64) -> i64 {
    if milli != 0 {
        milli
    } else {
        paise * 10
    }
}

pub fn retail_rate(l: &Line) -> i64 {
    let f = rate_milli_of(l.fine_rate_paise, l.fine_rate_milli);
    (f * (l.touch_bps + l.wastage_bps) + 5000) / 10000
}

pub fn rate_basis(company: &Company, template_id: &str) -> (bool, bool) {
    for t in &company.work_templates {
        if t.id == template_id {
            return match t.kind.as_str() {
                "piece" => (false, true),
                "net_weight_piece" => (true, true),
                _ => (true, false),
            };
        }
    }
    (false, false)
}

pub fn work_units(w: &Record) -> (i64, i64) {
    let mg = if w.type_field == "diff" { w.weight_mg } else { w.net_mg };
    let pcs: i64 = w.piece_rows.iter().map(|r| r.pieces).sum();
    (mg, pcs)
}

fn per_gram_milli(mg: i64, rate_milli: i64) -> Result<i64, ()> {
    if mg == 0 || rate_milli == 0 {
        return Ok(0);
    }
    let prod = (mg as i128).checked_mul(rate_milli as i128).ok_or(())?;
    let val = if prod >= 0 { (prod + 5000) / 10000 } else { (prod - 5000) / 10000 };
    if val.abs() > MAX_MONEY as i128 {
        Err(())
    } else {
        Ok(val as i64)
    }
}

fn per_piece_milli(pieces: i64, rate_milli: i64) -> Result<i64, ()> {
    if pieces == 0 || rate_milli == 0 {
        return Ok(0);
    }
    let prod = (pieces as i128).checked_mul(rate_milli as i128).ok_or(())?;
    let val = if prod >= 0 { (prod + 5) / 10 } else { (prod - 5) / 10 };
    if val.abs() > MAX_MONEY as i128 {
        Err(())
    } else {
        Ok(val as i64)
    }
}

pub fn own_charge(w: &Record) -> i64 {
    let mut sum = 0i64;
    if w.piece_rows.is_empty() {
        if let Ok(a) = per_piece_milli(w.process_pieces, rate_milli_of(w.process_piece_rate, w.process_piece_rate_milli)) {
            sum += a;
        }
    } else {
        for r in &w.piece_rows {
            if let Ok(a) = per_piece_milli(r.pieces, rate_milli_of(r.customer_rate, r.customer_rate_milli)) {
                sum += a;
            }
        }
    }
    let (mg, _) = work_units(w);
    if let Ok(a) = per_gram_milli(mg, rate_milli_of(w.process_gram_rate, w.process_gram_rate_milli)) {
        sum += a;
    }
    sum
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
        if let Ok(a) = per_gram_milli(mg, rate_milli_of(s.rate_paise, s.rate_milli)) {
            sum += a;
        }
    }
    if pieces {
        if let Ok(a) = per_piece_milli(pcs, rate_milli_of(s.piece_rate, s.piece_rate_milli)) {
            sum += a;
        }
    }
    sum
}

pub fn decode_record_bson(kind: &str, raw: &[u8], filter_metal_bson: Option<&str>) -> Result<Record> {
    let doc: Document = bson::from_slice(raw)?;
    let is_delete = doc.get_bool("is_delete").unwrap_or(false);
    if is_delete {
        return Ok(Record {
            is_delete: true,
            ..Default::default()
        });
    }
    let rec_m_bson = doc.get_str("c").unwrap_or_default();
    if let Some(target_m) = filter_metal_bson {
        if rec_m_bson != target_m && metal_from_bson(rec_m_bson) != metal_from_bson(target_m) {
            anyhow::bail!("metal mismatch");
        }
    }

    let phones = match doc.get("phones") {
        Some(Bson::Array(arr)) => arr
            .iter()
            .filter_map(|v| v.as_str().map(ToString::to_string))
            .collect(),
        _ => Vec::new(),
    };

    let mut lines = Vec::new();
    if let Ok(arr) = doc.get_array("lines") {
        lines.reserve(arr.len());
        for item in arr {
            if let Some(ld) = item.as_document() {
                lines.push(Line {
                    product_id: ld.get_str("pro_id").unwrap_or_default().to_string(),
                    description: ld.get_str("desc").unwrap_or_default().to_string(),
                    metal: metal_from_bson(ld.get_str("c").unwrap_or_default()),
                    touch_bps: doc_i64(ld, "touch"),
                    touch_to_bps: doc_i64(ld, "t_to"),
                    weight_mg: doc_i64(ld, "wt"),
                    net_weight_mg: doc_i64(ld, "net"),
                    wastage_bps: doc_i64(ld, "wst"),
                    fine_mg: doc_i64(ld, "fine"),
                    rate_type: ld.get_str("rate_t").unwrap_or_default().to_string(),
                    pieces: doc_i64(ld, "pcs"),
                    rate_paise: doc_i64(ld, "rate"),
                    amount_paise: doc_i64(ld, "amt"),
                    stock_touch_bps: doc_i64(ld, "s_touch"),
                    fine_rate_paise: doc_i64(ld, "f_rate"),
                    fine_rate_milli: doc_i64(ld, "f_rate_m"),
                    retail_unit: ld.get_str("r_u").unwrap_or_default().to_string(),
                    discount_paise: doc_i64(ld, "disc"),
                });
            }
        }
    }

    let mut parts = Vec::new();
    if let Ok(arr) = doc.get_array("parts") {
        for item in arr {
            if let Some(pd) = item.as_document() {
                parts.push(PayPart {
                    mode: pd.get_str("mode").unwrap_or_default().to_string(),
                    method: pd.get_str("method").unwrap_or_default().to_string(),
                    rate_paise: doc_i64(pd, "rate"),
                });
            }
        }
    }
    let mut pay_dates = Vec::new();
    if kind == "retail" {
        if let Ok(pays) = doc.get_array("pays") {
            for item in pays {
                if let Some(rp) = item.as_document() {
                    if let Ok(pd) = rp.get_str("date") {
                        pay_dates.push(pd.to_string());
                    }
                    if let Ok(sub_parts) = rp.get_array("parts") {
                        for sp in sub_parts {
                            if let Some(pd) = sp.as_document() {
                                parts.push(PayPart {
                                    mode: pd.get_str("mode").unwrap_or_default().to_string(),
                                    method: pd.get_str("method").unwrap_or_default().to_string(),
                                    rate_paise: doc_i64(pd, "rate"),
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    let mut stocks = Vec::new();
    if let Ok(arr) = doc.get_array("stk") {
        for item in arr {
            if let Some(sd) = item.as_document() {
                let added_at = match sd.get("at") {
                    Some(Bson::DateTime(dt)) => DateTime::from_timestamp_millis(dt.timestamp_millis())
                        .map(|d| d.to_rfc3339())
                        .unwrap_or_default(),
                    _ => String::new(),
                };
                stocks.push(Stock {
                    touch_bps: doc_i64(sd, "touch"),
                    weight_mg: doc_i64(sd, "wt"),
                    added_at,
                });
            }
        }
    }

    let mut processes = Vec::new();
    if let Ok(arr) = doc.get_array("prc") {
        for item in arr {
            if let Some(pd) = item.as_document() {
                processes.push(ProcessStep {
                    id: pd.get_str("id").unwrap_or_default().to_string(),
                    name: pd.get_str("name").unwrap_or_default().to_string(),
                    template_id: pd.get_str("tpl").unwrap_or_default().to_string(),
                    customer_id: pd.get_str("cus_id").unwrap_or_default().to_string(),
                    rate_paise: doc_i64(pd, "rate"),
                    rate_milli: doc_i64(pd, "rate_m"),
                    piece_rate: doc_i64(pd, "p_rate"),
                    piece_rate_milli: doc_i64(pd, "p_rate_m"),
                    status: pd.get_str("status").unwrap_or_default().to_string(),
                    emp_rate: doc_i64(pd, "e_rate"),
                    completed_at: doc_dt(pd, "done_at"),
                });
            }
        }
    }

    let mut piece_rows = Vec::new();
    if let Ok(arr) = doc.get_array("w_pcs") {
        for item in arr {
            if let Some(wd) = item.as_document() {
                piece_rows.push(WorkPiece {
                    pieces: doc_i64(wd, "pcs"),
                    weight_mg: doc_i64(wd, "wt"),
                    customer_rate: doc_i64(wd, "c_rate"),
                    customer_rate_milli: doc_i64(wd, "c_rate_m"),
                });
            }
        }
    }

    Ok(Record {
        id: doc.get_str("_id").unwrap_or_default().to_string(),
        tenant_id: doc.get_str("tid").unwrap_or_default().to_string(),
        kind: kind.to_string(),
        code: doc.get_str("code").unwrap_or_default().to_string(),
        type_field: doc.get_str("type").unwrap_or_default().to_string(),
        status: doc.get_str("status").unwrap_or_default().to_string(),
        date: doc.get_str("date").unwrap_or_default().to_string(),
        due: doc.get_str("due").unwrap_or_default().to_string(),
        converted_id: doc.get_str("conv_id").unwrap_or_default().to_string(),
        invoice_id: doc.get_str("inv_id").unwrap_or_default().to_string(),
        direction: doc.get_str("dir").unwrap_or_default().to_string(),
        aes_to: doc.get_str("aes_to").unwrap_or_default().to_string(),
        aes_ok: doc.get_str("aes_ok").unwrap_or_default().to_string(),
        gstin: doc.get_str("gstin").unwrap_or_default().to_string(),
        uname: doc.get_str("uname").unwrap_or_default().to_string(),
        amount_paise: doc_i64(&doc, "amt"),
        paid_paise: doc_i64(&doc, "paid"),
        customer_id: doc.get_str("cus_id").unwrap_or_default().to_string(),
        customer_name: doc.get_str("cus_name").unwrap_or_default().to_string(),
        name: doc.get_str("name").unwrap_or_default().to_string(),
        phones,
        lines,
        parts,
        pay_dates,
        group: doc.get_str("grp").unwrap_or_default().to_string(),
        stocks,
        min_stock_mg: doc_i64(&doc, "min_wt"),
        rack_qty: doc.get_str("r_qty").unwrap_or_default().to_string(),
        is_box: doc.get_bool("box").unwrap_or(false),
        sale_rate_paise: doc_i64(&doc, "s_rate"),
        purchase_rate_paise: doc_i64(&doc, "p_rate"),
        sale_wastage_bps: doc_i64(&doc, "s_wst"),
        purchase_wastage_bps: doc_i64(&doc, "p_wst"),
        profit_sale_rate_paise: doc_i64(&doc, "pf_s_rate"),
        profit_purchase_rate_paise: doc_i64(&doc, "pf_p_rate"),
        profit_sale_wastage_bps: doc_i64(&doc, "pf_s_wst"),
        profit_purchase_wastage_bps: doc_i64(&doc, "pf_p_wst"),
        processes,
        weight_mg: doc_i64(&doc, "wt"),
        net_mg: doc_i64(&doc, "net"),
        fine_mg: doc_i64(&doc, "fine"),
        piece_rows,
        template_id: doc.get_str("tpl_id").unwrap_or_default().to_string(),
        open: doc.get_bool("open").unwrap_or(false),
        done_date: doc.get_str("dn_d").unwrap_or_default().to_string(),
        due_sent: doc.get_str("due_ntf").unwrap_or_default().to_string(),
        process_id: doc.get_str("prc_id").unwrap_or_default().to_string(),
        process_own: doc.get_bool("prc_own").unwrap_or(false),
        process_gram_rate: doc_i64(&doc, "prc_g_rate"),
        process_gram_rate_milli: doc_i64(&doc, "prc_g_rate_m"),
        process_pieces: doc_i64(&doc, "prc_pcs"),
        process_piece_rate: doc_i64(&doc, "prc_p_rate"),
        process_piece_rate_milli: doc_i64(&doc, "prc_p_rate_m"),
        created_at: doc_dt(&doc, "c_at"),
        is_settle: doc.get_bool("is_settle").unwrap_or(false),
        is_delete: false,
    })
}
