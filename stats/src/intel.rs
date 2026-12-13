use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::algorithms::quant::{
    arima::{arima, seasonal_naive, skill},
    base::{clamp, mean, quantile, round_to, std_dev, sum, zeros},
    bayes::{gamma_poisson, gp, pay_times, vbgmm, PayObs},
    filters::{kalman, particle},
    hmm::hmm_fit,
    learn::{auc, fit_gbdt, learn_stock},
    neural::train_seq,
    shape::{bootstrap30, homology, landmarks, lyapunov, regular, sliding_window, stock_var, subset_sum, wasserstein1, Mass},
    signal::{diversity_of, haar_modwt, spectral},
    structure::{black_litterman, coint, hrp, kelly, pca},
    volatility::{fit_gbm, fit_ou, garch, returns, GbmFit, Obs},
};
use crate::algorithms::rng::Rng;
use crate::book::{day_number, day_string, measure_of, product_group_names, sale_sign, AiBook};
use crate::models::Record;

type BlMove = (Option<f64>, Option<f64>, Option<f64>);
type ModelEvalOut = (Vec<Need>, Result<(String, Vec<IntelFact>, serde_json::Value), String>);

const WEEKDAY_NAMES: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

fn weekday_of_day(day: i32) -> usize {
    (((day + 3) % 7 + 7) % 7) as usize
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rhythm {
    pub regular: bool,
    pub complexity: usize,
    pub weeks: usize,
    pub next: bool,
    pub hits: usize,
    pub tested: usize,
    pub pattern: String,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LearnedRule {
    pub up_to: i64,
    pub at: i64,
    pub fill: f64,
    pub better: bool,
    pub base_up_to: i64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PayInsight {
    pub median: f64,
    pub low: f64,
    pub high: f64,
    pub within30: f64,
    pub paid: usize,
    pub open: usize,
    pub open_due: i64,
    pub collect30: i64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PaymentMatch {
    pub payment: String,
    pub payment_id: String,
    pub customer: String,
    pub customer_id: String,
    pub invoices: Vec<String>,
    pub by: String,
    #[serde(skip_serializing_if = "is_zero_i64")]
    pub paise: i64,
    #[serde(skip_serializing_if = "is_zero_i64")]
    pub fine_mg: i64,
}

fn is_zero_i64(v: &i64) -> bool {
    *v == 0
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegimeBrief {
    pub state: String,
    pub run_days: usize,
    pub busy_tomorrow: f64,
    pub states: usize,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RateBrief {
    pub now: i64,
    pub now_sd: i64,
    pub ahead: i64,
    pub ahead_sd: i64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineBrief {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub regime: Option<RegimeBrief>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rate: Option<RateBrief>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub matches: Vec<PaymentMatch>,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IntelFact {
    pub label: String,
    pub value: String,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IntelModel {
    pub id: String,
    pub name: String,
    pub covers: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reads: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub answers: String,
    pub status: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub need: Vec<String>,
    pub progress: f64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub summary: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub facts: Vec<IntelFact>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,
    pub ms: i64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IntelCounts {
    pub active: usize,
    pub waiting: usize,
    pub never: usize,
    pub failed: usize,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IntelProfile {
    pub history_days: usize,
    pub sale_days: usize,
    pub bills: usize,
    pub weeks: usize,
    pub products: usize,
    pub products_sold: usize,
    pub customers: usize,
    pub rate_readings: usize,
    pub rate_span_days: i32,
    pub paid_bills: usize,
    pub open_bills: usize,
    #[serde(rename = "unlinkedPayments")]
    pub unlinked: usize,
    pub stock_grams: f64,
    pub stock_fine_grams: f64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub first_day: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IntelReport {
    pub metal: String,
    pub today: String,
    pub version: String,
    pub computed_at: DateTime<Utc>,
    pub ms: i64,
    pub cached: bool,
    pub profile: IntelProfile,
    pub counts: IntelCounts,
    pub models: Vec<IntelModel>,
}

pub struct IntelParty {
    pub name: String,
    pub days: Vec<i32>,
    pub amounts: Vec<f64>,
}

pub struct IntelData<'a> {
    pub b: &'a AiBook,
    pub unit: String,
    pub end: i32,
    pub from: i32,
    pub amount: Vec<f64>,
    pub weight: Vec<f64>,
    pub bills: Vec<f64>,
    pub sale_days: usize,
    pub weeks: usize,
    pub product_weeks: HashMap<String, Vec<f64>>,
    pub group_weeks: HashMap<String, Vec<f64>>,
    pub names: HashMap<String, String>,
    pub group_of_key: HashMap<String, String>,
    pub rates: Vec<Obs>,
    pub pay_obs: Vec<PayObs>,
    pub paid_obs: usize,
    pub parties: BTreeMap<String, IntelParty>,
    pub receipts: Vec<&'a Record>,
    pub open_bills: HashMap<String, Vec<&'a Record>>,
    pub stock_touch: HashMap<i64, f64>,
    pub sold_touch: HashMap<i64, f64>,
    pub group_stock: HashMap<String, f64>,
    pub stock_fine: f64,
    pub sale_lines: usize,
}

pub fn build_intel_data<'a>(b: &'a AiBook, unit: &str) -> IntelData<'a> {
    let end = b.today - 1;
    let from = b.data_start().max(end - 729);
    let n = (end - from + 1).max(0) as usize;
    let weeks = (n / 7).min(52);
    let unit = if unit.is_empty() { "g" } else { unit }.to_string();

    let mut d = IntelData {
        b,
        unit,
        end,
        from,
        amount: vec![0.0; n],
        weight: vec![0.0; n],
        bills: vec![0.0; n],
        sale_days: 0,
        weeks,
        product_weeks: HashMap::new(),
        group_weeks: HashMap::new(),
        names: HashMap::new(),
        group_of_key: HashMap::new(),
        rates: Vec::new(),
        pay_obs: Vec::new(),
        paid_obs: 0,
        parties: BTreeMap::new(),
        receipts: Vec::new(),
        open_bills: HashMap::new(),
        stock_touch: HashMap::new(),
        sold_touch: HashMap::new(),
        group_stock: HashMap::new(),
        stock_fine: 0.0,
        sale_lines: 0,
    };

    let group_map = product_group_names(&b.company);
    let group_of = |key: &str| -> String {
        if let Some(g) = group_map.get(key) {
            if !g.is_empty() {
                return g.clone();
            }
        }
        if let Some(&idx) = b.by_product.get(key) {
            if !b.products[idx].group.is_empty() {
                return b.products[idx].group.clone();
            }
        }
        "Other".into()
    };

    let mut rate_by: BTreeMap<i32, f64> = BTreeMap::new();
    let mut paid_on: HashMap<&str, i32> = HashMap::new();
    for p in &b.payments {
        let Some(day) = day_number(&p.date) else {
            continue;
        };
        for part in &p.parts {
            if part.mode == "cut" && part.rate_paise > 0 {
                rate_by.insert(day, part.rate_paise as f64 / 100.0);
            }
        }
        if p.direction != "received" {
            continue;
        }
        if !p.invoice_id.is_empty() {
            let entry = paid_on.entry(p.invoice_id.as_str()).or_insert(day);
            if day > *entry {
                *entry = day;
            }
        } else if day >= b.today - 180 && (p.amount_paise > 0 || p.fine_mg > 0) {
            d.receipts.push(p);
        }
    }

    for r in &b.bills {
        let Some(day) = day_number(&r.date) else {
            continue;
        };
        let sgn = sale_sign(r);
        for l in &r.lines {
            if l.fine_rate_paise > 0 {
                rate_by.insert(day, l.fine_rate_paise as f64 / 100.0);
            }
        }
        if day >= d.from && day <= d.end {
            let i = (day - d.from) as usize;
            d.amount[i] += sgn * r.amount_paise as f64 / 100.0;
            d.weight[i] += sgn * measure_of(r, "weight") / 1000.0;
            if sgn > 0.0 {
                d.bills[i] += 1.0;
            }
        }
        let week: Option<usize> = if d.weeks > 0 && day <= d.end && day > d.end - 7 * (d.weeks as i32)
        {
            Some(d.weeks - 1 - ((d.end - day) / 7) as usize)
        } else {
            None
        };

        for l in &r.lines {
            let mut key = l.product_id.clone();
            let prod_name = b
                .by_product
                .get(&key)
                .map(|&idx| b.products[idx].name.as_str())
                .unwrap_or("");
            if key.is_empty() {
                key = format!("d:{}", l.description.trim().to_ascii_lowercase());
            }
            let resolved_name = if !prod_name.is_empty() {
                prod_name
            } else if !l.description.is_empty() {
                l.description.as_str()
            } else {
                d.names.get(&key).map(|s| s.as_str()).unwrap_or("Product")
            };
            d.names.insert(key.clone(), resolved_name.to_string());
            let g = group_of(&l.product_id);
            d.group_of_key.insert(key.clone(), g.clone());
            let grams = sgn * (l.net_mg() as f64) / 1000.0;
            if let Some(w_idx) = week {
                let pw = d
                    .product_weeks
                    .entry(key.clone())
                    .or_insert_with(|| vec![0.0; d.weeks]);
                pw[w_idx] += grams;
                let gw = d
                    .group_weeks
                    .entry(g)
                    .or_insert_with(|| vec![0.0; d.weeks]);
                gw[w_idx] += grams;
            }
            if sgn > 0.0 && day > b.today - 365 {
                d.sale_lines += 1;
            }
            if sgn > 0.0 && day > b.today - 90 && l.touch_bps > 0 {
                *d.sold_touch.entry(l.touch_bps).or_insert(0.0) += grams;
            }
        }

        if sgn <= 0.0 || r.is_settle {
            continue;
        }
        let (pkey, pname, _) = b.party_identity(r);
        if !pkey.is_empty() {
            let p = d.parties.entry(pkey).or_insert_with(|| IntelParty {
                name: pname,
                days: Vec::new(),
                amounts: Vec::new(),
            });
            p.days.push(day);
            p.amounts.push(r.amount_paise as f64 / 100.0);
        }

        let due = (r.amount_paise - r.paid_paise) as f64 / 100.0;
        if r.status == "paid" {
            let mut last: Option<i32> = None;
            if r.kind == "retail" {
                for pd_str in &r.pay_dates {
                    if let Some(pd) = day_number(pd_str) {
                        last = Some(last.map_or(pd, |prev| prev.max(pd)));
                    }
                }
            } else if let Some(&pd) = paid_on.get(r.id.as_str()) {
                last = Some(pd);
            }
            if let Some(last_d) = last {
                if !(r.kind == "retail" && last_d <= day) {
                    d.pay_obs.push(PayObs {
                        days: (last_d - day).max(0) as f64,
                        open: false,
                        due: 0.0,
                    });
                    d.paid_obs += 1;
                }
            }
        } else if (r.status == "issued" || r.status == "partial") && due > 0.0 {
            d.pay_obs.push(PayObs {
                days: (b.today - day).max(0) as f64,
                open: true,
                due,
            });
            if r.kind == "invoices" && !r.customer_id.is_empty() {
                d.open_bills
                    .entry(r.customer_id.clone())
                    .or_default()
                    .push(r);
            }
        }
    }

    for &v in &d.amount {
        if v > 0.0 {
            d.sale_days += 1;
        }
    }
    for (day, val) in rate_by {
        d.rates.push(Obs { day, value: val });
    }
    for p in d.parties.values_mut() {
        let mut idx: Vec<usize> = (0..p.days.len()).collect();
        idx.sort_by_key(|&i| p.days[i]);
        let days = idx.iter().map(|&i| p.days[i]).collect();
        let amts = idx.iter().map(|&i| p.amounts[i]).collect();
        p.days = days;
        p.amounts = amts;
    }

    for p in &b.products {
        for s in &p.stocks {
            if s.weight_mg <= 0 {
                continue;
            }
            let g = s.weight_mg as f64 / 1000.0;
            *d.stock_touch.entry(s.touch_bps).or_insert(0.0) += g;
            *d.group_stock.entry(group_of(&p.id)).or_insert(0.0) += g;
            d.stock_fine += g * s.touch_bps as f64 / 10000.0;
        }
    }
    d
}

fn wt_str(unit: &str, grams: f64) -> String {
    if unit == "kg" {
        format!("{:.3} kg", grams / 1000.0)
    } else {
        format!("{grams:.3} g")
    }
}

fn inr(v: f64) -> String {
    let neg = v < 0.0;
    let n = v.abs().round() as i64;
    let s = n.to_string();
    let formatted = if s.len() > 3 {
        let split = s.len() - 3;
        let mut head = &s[..split];
        let tail = &s[split..];
        let mut parts = Vec::new();
        while head.len() > 2 {
            let p = head.len() - 2;
            parts.push(&head[p..]);
            head = &head[..p];
        }
        if !head.is_empty() {
            parts.push(head);
        }
        parts.reverse();
        format!("{},{}", parts.join(","), tail)
    } else {
        s
    };
    if neg {
        format!("−₹{formatted}")
    } else {
        format!("₹{formatted}")
    }
}

fn pct_text(v: f64) -> String {
    if v != 0.0 && v.abs() < 0.01 {
        format!("{:.1}%", v * 100.0)
    } else {
        format!("{:.0}%", v * 100.0)
    }
}

fn num(v: f64, d: usize) -> String {
    format!("{v:.d$}")
}

fn log1p_all(xs: &[f64]) -> Vec<f64> {
    xs.iter().map(|&v| v.max(0.0).ln_1p()).collect()
}

fn rel_cov(series: &[Vec<f64>]) -> Vec<Vec<f64>> {
    let k = series.len();
    let mut rel = Vec::with_capacity(k);
    for s in series {
        let m = mean(s).max(1e-9);
        rel.push(s.iter().map(|&v| v / m).collect::<Vec<f64>>());
    }
    let mut cov = zeros(k, k);
    let mut tr = 0.0;
    for i in 0..k {
        let mi = mean(&rel[i]);
        for j in 0..k {
            let mj = mean(&rel[j]);
            let mut s = 0.0;
            for t in 0..rel[i].len() {
                s += (rel[i][t] - mi) * (rel[j][t] - mj);
            }
            cov[i][j] = s / rel[i].len().saturating_sub(1).max(1) as f64;
        }
        tr += cov[i][i];
    }
    for (i, row) in cov.iter_mut().enumerate() {
        row[i] += 1e-3 * tr / k as f64 + 1e-9;
    }
    cov
}

fn active_keys(weeks: &HashMap<String, Vec<f64>>, min_weeks: usize, top: usize) -> Vec<String> {
    let mut list: Vec<(String, f64)> = Vec::new();
    for (k, w) in weeks {
        let mut s = 0.0;
        let mut c = 0usize;
        for &v in w {
            if v > 0.0 {
                s += v;
                c += 1;
            }
        }
        if c >= min_weeks {
            list.push((k.clone(), s));
        }
    }
    list.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    list.into_iter().take(top).map(|(k, _)| k).collect()
}

fn party_features(days: &[i32], amounts: &[f64], cut: i32) -> Option<Vec<f64>> {
    let mut n = 0usize;
    let mut f365 = 0usize;
    let mut f90 = 0usize;
    let mut f_prev = 0usize;
    let mut spend = 0.0;
    let mut first = None;
    let mut last = 0i32;
    for (&d, &amt) in days.iter().zip(amounts.iter()) {
        if d > cut {
            break;
        }
        if first.is_none() {
            first = Some(d);
        }
        last = d;
        n += 1;
        spend += amt;
        if d > cut - 365 {
            f365 += 1;
        }
        if d > cut - 90 {
            f90 += 1;
        } else if d > cut - 180 {
            f_prev += 1;
        }
    }
    let first_d = first?;
    let rec = (cut - last) as f64;
    let tenure = (cut - first_d) as f64;
    let gap = if n > 1 {
        (last - first_d) as f64 / (n - 1) as f64
    } else {
        tenure + 30.0
    };
    Some(vec![
        rec,
        f365 as f64,
        f90 as f64,
        (f90 as f64) - (f_prev as f64),
        (spend / n as f64).max(0.0).ln_1p(),
        tenure,
        gap,
        rec / gap.max(1.0),
        cut as f64,
    ])
}

struct Need(&'static str, f64, f64);

fn open_gate(list: &[Need], any_gate: bool) -> (bool, Vec<String>, f64) {
    let mut missing = Vec::new();
    let mut prog: f64 = 1.0;
    let mut best: f64 = 0.0;
    let mut met = false;
    for n in list {
        let p = if n.2 > 0.0 {
            (n.1 / n.2).min(1.0)
        } else {
            1.0
        };
        prog = prog.min(p);
        best = best.max(p);
        if n.1 >= n.2 {
            met = true;
        } else {
            missing.push(format!("{}: {:.0} of {:.0}", n.0, n.1, n.2));
        }
    }
    if any_gate {
        (met, missing, round_to(best, 3))
    } else {
        (missing.is_empty(), missing, round_to(prog, 3))
    }
}

impl<'a> IntelData<'a> {
    pub fn days(&self) -> f64 {
        self.amount.len() as f64
    }
    pub fn sold(&self) -> f64 {
        self.sale_days as f64
    }
    pub fn bill_count(&self) -> f64 {
        sum(&self.bills)
    }
    pub fn rate_span(&self) -> f64 {
        if self.rates.len() < 2 {
            0.0
        } else {
            (self.rates[self.rates.len() - 1].day - self.rates[0].day) as f64
        }
    }
    fn gbm(&self) -> GbmFit {
        fit_gbm(&self.rates)
    }
    fn stock_value(&self) -> f64 {
        self.rates
            .last()
            .map(|r| self.stock_fine * r.value)
            .unwrap_or(0.0)
    }
    fn wt(&self, grams: f64) -> String {
        wt_str(&self.unit, grams)
    }

    pub fn profile(&self) -> IntelProfile {
        let open_bills = self.pay_obs.iter().filter(|o| o.open).count();
        let stock_grams: f64 = self.stock_touch.values().sum();
        IntelProfile {
            history_days: self.amount.len(),
            sale_days: self.sale_days,
            bills: self.bill_count() as usize,
            weeks: self.weeks,
            products: self.b.products.len(),
            products_sold: self.product_weeks.len(),
            customers: self.parties.len(),
            rate_readings: self.rates.len(),
            rate_span_days: self.rate_span() as i32,
            paid_bills: self.paid_obs,
            open_bills,
            unlinked: self.receipts.len(),
            stock_grams: round_to(stock_grams, 3),
            stock_fine_grams: round_to(self.stock_fine, 3),
            first_day: if self.amount.is_empty() {
                String::new()
            } else {
                day_string(self.from)
            },
        }
    }

    fn snapshots(&self) -> (Vec<Vec<f64>>, Vec<f64>, Vec<i32>) {
        let mut cuts = Vec::new();
        let mut cut = self.from + 60;
        while cut <= self.end - 30 {
            cuts.push(cut);
            cut += 7;
        }
        if cuts.len() > 80 {
            cuts = cuts[cuts.len() - 80..].to_vec();
        }
        let mut x = Vec::new();
        let mut y = Vec::new();
        for &cut_day in &cuts {
            for p in self.parties.values() {
                let Some(f) = party_features(&p.days, &p.amounts, cut_day) else {
                    continue;
                };
                let bought = p.days.iter().any(|&d| d > cut_day && d <= cut_day + 30);
                x.push(f);
                y.push(if bought { 1.0 } else { 0.0 });
            }
        }
        (x, y, cuts)
    }

    fn party_points(&self) -> Vec<Vec<f64>> {
        self.parties
            .values()
            .map(|p| {
                vec![
                    sum(&p.amounts).ln_1p(),
                    (p.days.len() as f64).ln_1p(),
                    (self.b.today - *p.days.last().unwrap_or(&self.b.today)) as f64,
                ]
            })
            .collect()
    }

    fn bill_windows(&self) -> (Vec<Mass>, Vec<Mass>) {
        let mut recent = Vec::new();
        let mut before = Vec::new();
        for r in &self.b.bills {
            let Some(day) = day_number(&r.date) else {
                continue;
            };
            if sale_sign(r) <= 0.0 {
                continue;
            }
            let m = Mass {
                at: r.amount_paise as f64 / 100.0,
                weight: 1.0,
            };
            if day > self.b.today - 30 {
                recent.push(m);
            } else if day > self.b.today - 120 {
                before.push(m);
            }
        }
        (recent, before)
    }

    pub fn rhythms(&self) -> HashMap<String, Rhythm> {
        let (ok, _, _) = open_gate(
            &[
                Need("weeks of history", self.weeks as f64, 16.0),
                Need(
                    "products sold in 3+ weeks",
                    active_keys(&self.product_weeks, 3, 99).len() as f64,
                    1.0,
                ),
            ],
            false,
        );
        if !ok {
            return HashMap::new();
        }
        let mut out = HashMap::new();
        for (k, w) in &self.product_weeks {
            let mut bits = Vec::with_capacity(w.len());
            let mut sold = 0usize;
            for &v in w {
                if v > 0.0 {
                    bits.push(1);
                    sold += 1;
                } else {
                    bits.push(0);
                }
            }
            if sold < 3 {
                continue;
            }
            let r = regular(&bits);
            out.insert(
                k.clone(),
                Rhythm {
                    regular: r.regular,
                    complexity: r.complexity,
                    weeks: r.weeks,
                    next: r.next == 1,
                    hits: r.hits,
                    tested: r.tested,
                    pattern: r.pattern,
                },
            );
        }
        out
    }

    pub fn group_mix_moves(&self, group_stocks: &[(String, f64, i64)]) -> Option<Vec<BlMove>> {
        if self.weeks < 8 || group_stocks.len() < 3 {
            return None;
        }
        let mut weeks = vec![vec![0.0; self.weeks]; group_stocks.len()];
        for (i, (g_name, _, _)) in group_stocks.iter().enumerate() {
            if let Some(gw) = self.group_weeks.get(g_name) {
                weeks[i] = gw.clone();
            }
        }
        let mut prior = vec![0.0; group_stocks.len()];
        let mut view = vec![0.0; group_stocks.len()];
        let mut conf = vec![0.0; group_stocks.len()];
        let (mut ps, mut vs) = (0.0, 0.0);
        for (i, &(_, s90, stk)) in group_stocks.iter().enumerate() {
            prior[i] = stk.max(0) as f64;
            ps += prior[i];
            view[i] = s90.max(0.0);
            vs += view[i];
            let seen = weeks[i].iter().filter(|&&v| v > 0.0).count() as f64;
            conf[i] = (seen / 12.0).min(1.0);
        }
        if ps == 0.0 || vs == 0.0 {
            return None;
        }
        for i in 0..group_stocks.len() {
            prior[i] /= ps;
            view[i] /= vs;
        }
        let bl = black_litterman(&rel_cov(&weeks), &prior, &view, &conf)?;
        let out = (0..group_stocks.len())
            .map(|i| {
                let hold = round_to(prior[i], 4);
                let target = bl.posterior[i];
                let mv = (target - prior[i]) * ps;
                (Some(hold), Some(target), Some(mv))
            })
            .collect();
        Some(out)
    }

    pub fn learn_rules_for(&self, items: &[(String, f64)], service: i32) -> HashMap<String, LearnedRule> {
        let mut out = HashMap::new();
        if self.weeks < 12 {
            return out;
        }
        let mut candidates: Vec<(usize, &str, f64)> = Vec::new();
        for (idx, (id, per_day)) in items.iter().enumerate() {
            if *per_day <= 0.0 {
                continue;
            }
            if let Some(pw) = self.product_weeks.get(id) {
                if pw.iter().filter(|&&v| v > 0.0).count() >= 6 {
                    candidates.push((idx, id.as_str(), *per_day));
                }
            }
        }
        candidates.sort_by(|a, b| b.2.total_cmp(&a.2));
        let s = service as f64 / 100.0;
        let ratio = s / (1.0 - s).max(1e-6);
        for (n, &(_, id, _)) in candidates.iter().take(15).enumerate() {
            let p = learn_stock(&self.product_weeks[id], ratio, 2.0, 301 + n as u64);
            if p.unit == 0.0 {
                continue;
            }
            out.insert(
                id.to_string(),
                LearnedRule {
                    up_to: (p.order_up_to * 1000.0) as i64,
                    at: (p.reorder_at * 1000.0) as i64,
                    fill: p.fill_rate,
                    better: p.better,
                    base_up_to: (p.base_level * 1000.0) as i64,
                },
            );
        }
        out
    }

    pub fn buy_chances(&self) -> Option<(HashMap<String, f64>, f64)> {
        let (x, y, cuts) = self.snapshots();
        let pos = sum(&y);
        let (ok, _, _) = open_gate(
            &[
                Need("days of history", self.days(), 120.0),
                Need("labelled snapshots", x.len() as f64, 150.0),
                Need("snapshots that bought", pos, 15.0),
                Need("snapshots that did not", y.len() as f64 - pos, 15.0),
            ],
            false,
        );
        if !ok || cuts.is_empty() || x.is_empty() {
            return None;
        }
        let split = cuts[cuts.len() * 3 / 4] as f64;
        let mut xtr = Vec::new();
        let mut ytr = Vec::new();
        let mut xte = Vec::new();
        let mut yte = Vec::new();
        let mut all = Vec::with_capacity(x.len());
        for (row, &yi) in x.iter().zip(y.iter()) {
            let f = row[..row.len() - 1].to_vec();
            all.push(f.clone());
            if row[row.len() - 1] < split {
                xtr.push(f);
                ytr.push(yi);
            } else {
                xte.push(f);
                yte.push(yi);
            }
        }
        let mut auc_val = 0.5;
        if xtr.len() > 20 && xte.len() > 5 {
            let m = fit_gbdt(&xtr, &ytr, 60, 3, 0.15);
            let sc: Vec<f64> = xte.iter().map(|r| m.prob(r)).collect();
            auc_val = auc(&sc, &yte);
        }
        let m = fit_gbdt(&all, &y, 60, 3, 0.15);
        let mut chance = HashMap::new();
        for (k, p) in &self.parties {
            if let Some(f) = party_features(&p.days, &p.amounts, self.end) {
                chance.insert(k.clone(), round_to(m.prob(&f[..f.len() - 1]), 3));
            }
        }
        Some((chance, round_to(auc_val, 3)))
    }

    pub fn pay_insight(&self) -> Option<PayInsight> {
        if (self.paid_obs as f64) < 5.0 {
            return None;
        }
        let p = pay_times(&self.pay_obs, 51);
        Some(PayInsight {
            median: p.median,
            low: p.median_low,
            high: p.median_high,
            within30: p.within30,
            paid: p.paid,
            open: p.open,
            open_due: (p.open_due * 100.0).round() as i64,
            collect30: (p.collect30 * 100.0).round() as i64,
        })
    }

    pub fn payment_matches(&self) -> (Vec<PaymentMatch>, usize) {
        let mut out = Vec::new();
        let mut tried = 0usize;
        for &p in &self.receipts {
            let pd = day_number(&p.date).unwrap_or(0);
            let Some(list) = self.open_bills.get(&p.customer_id) else {
                continue;
            };
            let mut cands: Vec<&Record> = list
                .iter()
                .copied()
                .filter(|r| day_number(&r.date).is_some_and(|rd| rd <= pd))
                .collect();
            if cands.len() < 2 {
                continue;
            }
            cands.sort_by(|a, b| b.date.cmp(&a.date));
            cands.truncate(30);
            tried += 1;
            let (target, tol, by) = if p.amount_paise > 0 {
                (p.amount_paise, 100i64, "amount")
            } else {
                (p.fine_mg, 5i64, "fine")
            };
            let values: Vec<i64> = cands
                .iter()
                .map(|r| {
                    if by == "amount" {
                        r.amount_paise - r.paid_paise
                    } else {
                        r.lines.iter().map(|l| l.fine_mg_eff()).sum()
                    }
                })
                .collect();
            if let Some(idx) = subset_sum(&values, target, tol) {
                let cust_name = self
                    .b
                    .customers
                    .get(&p.customer_id)
                    .map(|c| c.name.clone())
                    .unwrap_or_default();
                out.push(PaymentMatch {
                    payment: p.code.clone(),
                    payment_id: p.id.clone(),
                    customer: cust_name,
                    customer_id: p.customer_id.clone(),
                    invoices: idx.iter().map(|&i| cands[i].code.clone()).collect(),
                    by: by.into(),
                    paise: if by == "amount" { p.amount_paise } else { 0 },
                    fine_mg: if by == "fine" { p.fine_mg } else { 0 },
                });
            }
        }
        (out, tried)
    }

    pub fn brief(&self) -> EngineBrief {
        let mut e = EngineBrief::default();
        if self.days() >= 60.0 && self.sold() >= 20.0 {
            let h = hmm_fit(&log1p_all(&self.amount), f64::exp_m1);
            if h.k > 0 {
                let labels: &[&str] = if h.k == 2 {
                    &["quiet", "busy"]
                } else {
                    &["quiet", "normal", "busy"]
                };
                e.regime = Some(RegimeBrief {
                    state: labels[h.now].to_string(),
                    run_days: h.run_days,
                    busy_tomorrow: h.next[h.k - 1],
                    states: h.k,
                });
            }
        }
        if self.rates.len() >= 5 {
            let first = self.rates[0].day as f64;
            let days: Vec<f64> = self.rates.iter().map(|o| o.day as f64 - first).collect();
            let vals: Vec<f64> = self.rates.iter().map(|o| o.value).collect();
            let g = gp(&days, &vals, self.b.today as f64 - first);
            e.rate = Some(RateBrief {
                now: (g.now * 100.0).round() as i64,
                now_sd: (g.now_sd * 100.0).round() as i64,
                ahead: (g.ahead * 100.0).round() as i64,
                ahead_sd: (g.ahead_sd * 100.0).round() as i64,
            });
        }
        let (matches, _) = self.payment_matches();
        e.matches = matches;
        e
    }
}

fn join_facts(f: &[IntelFact], n: usize) -> String {
    f.iter()
        .take(n)
        .map(|x| format!("{} {}", x.label, x.value))
        .collect::<Vec<_>>()
        .join(", ")
}

struct ModelEntry {
    id: &'static str,
    name: &'static str,
    covers: &'static [&'static str],
    reads: &'static str,
    answers: &'static str,
    never: &'static str,
    any_gate: bool,
}

fn eval_model(
    d: &IntelData<'_>,
    spec: &ModelEntry,
) -> ModelEvalOut {
    match spec.id {
        "entropy" => {
            let needs = vec![Need("product lines sold in a year", d.sale_lines as f64, 10.0)];
            let (ok, _, _) = open_gate(&needs, spec.any_gate);
            if !ok {
                return (needs, Err(String::new()));
            }
            let (mut prods, mut custs, mut wds, mut meths) =
                (HashMap::new(), HashMap::new(), HashMap::new(), HashMap::new());
            let cut = d.b.today - 365;
            for r in &d.b.bills {
                let Some(day) = day_number(&r.date) else {
                    continue;
                };
                if day <= cut || sale_sign(r) <= 0.0 {
                    continue;
                }
                *wds.entry(WEEKDAY_NAMES[weekday_of_day(day)].to_string())
                    .or_insert(0.0) += 1.0;
                for l in &r.lines {
                    let key = if !l.product_id.is_empty() {
                        l.product_id.clone()
                    } else {
                        format!("d:{}", l.description.to_ascii_lowercase())
                    };
                    let pname = d.names.get(&key).cloned().unwrap_or_default();
                    *prods.entry(pname).or_insert(0.0) += 1.0;
                }
                let (k, name, _) = d.b.party_identity(r);
                if !k.is_empty() {
                    let tail = &k[k.len().saturating_sub(4)..];
                    *custs.entry(format!("{name} {tail}")).or_insert(0.0) +=
                        r.amount_paise as f64 / 100.0;
                }
                for part in &r.parts {
                    let m = if part.method.is_empty() {
                        part.mode.clone()
                    } else {
                        part.method.clone()
                    };
                    *meths.entry(m).or_insert(0.0) += 1.0;
                }
            }
            for p in &d.receipts {
                for part in &p.parts {
                    let m = if part.method.is_empty() {
                        part.mode.clone()
                    } else {
                        part.method.clone()
                    };
                    *meths.entry(m).or_insert(0.0) += 1.0;
                }
            }
            let div_p = diversity_of(&prods, true);
            let div_c = diversity_of(&custs, false);
            let div_w = diversity_of(&wds, true);
            let div_m = diversity_of(&meths, true);
            let mut s = format!(
                "Sales spread like {} equally selling products out of {} sold (evenness {}).",
                num(div_p.effective, 1),
                div_p.k,
                num(div_p.evenness, 2)
            );
            let mut facts = vec![
                IntelFact {
                    label: "Products, effective".into(),
                    value: format!("{} of {}", num(div_p.effective, 1), div_p.k),
                },
                IntelFact {
                    label: "Product IoC vs even".into(),
                    value: format!("{} vs {}", num(div_p.ioc, 3), num(div_p.ioc_random, 3)),
                },
            ];
            if div_c.k > 0 {
                s += &format!(
                    " The top customer holds {} of spend; two random rupees come from the same customer {} of the time ({} for an even spread).",
                    pct_text(div_c.top_share),
                    pct_text(div_c.ioc),
                    pct_text(div_c.ioc_random)
                );
                facts.push(IntelFact {
                    label: "Top customer's share".into(),
                    value: pct_text(div_c.top_share),
                });
                facts.push(IntelFact {
                    label: "Customers, effective".into(),
                    value: format!("{} of {}", num(div_c.effective, 1), div_c.k),
                });
            }
            if div_w.k > 0 {
                facts.push(IntelFact {
                    label: "Weekday evenness".into(),
                    value: num(div_w.evenness, 2),
                });
            }
            let res = serde_json::json!({
                "products": div_p,
                "customers": div_c,
                "weekdays": div_w,
                "methods": div_m,
            });
            (needs, Ok((s, facts, res)))
        }
        "fourier" => {
            let needs = vec![
                Need("days of history", d.days(), 28.0),
                Need("days with a sale", d.sold(), 8.0),
            ];
            let (ok, _, _) = open_gate(&needs, spec.any_gate);
            if !ok {
                return (needs, Err(String::new()));
            }
            let sp = spectral(&d.amount, 3);
            let Some(c) = sp.cycles.first() else {
                return (needs, Err("no spectrum cycles".into()));
            };
            let verdict = if sp.p < 0.05 {
                "a real cycle"
            } else {
                "not distinguishable from noise"
            };
            let s = format!(
                "The strongest cycle repeats every {} days and carries {} of the day-to-day variation: {} (p = {}).",
                num(c.period, 1),
                pct_text(c.share),
                verdict,
                num(sp.p, 3)
            );
            let facts = vec![
                IntelFact {
                    label: "Strongest period".into(),
                    value: format!("{} days", num(c.period, 1)),
                },
                IntelFact {
                    label: "Its share".into(),
                    value: pct_text(c.share),
                },
                IntelFact {
                    label: "Fisher's g p-value".into(),
                    value: num(sp.p, 4),
                },
            ];
            (needs, Ok((s, facts, serde_json::to_value(sp).unwrap_or_default())))
        }
        "wavelet" => {
            let needs = vec![
                Need("days of history", d.days(), 32.0),
                Need("days with a sale", d.sold(), 8.0),
            ];
            let (ok, _, _) = open_gate(&needs, spec.any_gate);
            if !ok {
                return (needs, Err(String::new()));
            }
            let w = haar_modwt(&d.amount, 5);
            let Some(mut top) = w.levels.first().cloned() else {
                return (needs, Err("no wavelet levels".into()));
            };
            for l in &w.levels {
                if l.share > top.share {
                    top = l.clone();
                }
            }
            let facts: Vec<IntelFact> = w
                .levels
                .iter()
                .map(|l| IntelFact {
                    label: format!(
                        "Changes over {} day{}",
                        l.scale,
                        if l.scale == 1 { "" } else { "s" }
                    ),
                    value: pct_text(l.share),
                })
                .collect();
            let dir = if w.trend_change > 0.05 {
                "rising"
            } else if w.trend_change < -0.05 {
                "falling"
            } else {
                "flat"
            };
            let s = format!(
                "Most of the movement ({}) is over {}-day spans; the smoothed trend is {} ({}).",
                pct_text(top.share),
                top.scale,
                dir,
                pct_text(w.trend_change)
            );
            (needs, Ok((s, facts, serde_json::to_value(w).unwrap_or_default())))
        }
        "kalman" => {
            let needs = vec![
                Need("days of history", d.days(), 14.0),
                Need("days with a sale", d.sold(), 5.0),
            ];
            let (ok, _, _) = open_gate(&needs, spec.any_gate);
            if !ok {
                return (needs, Err(String::new()));
            }
            let k = kalman(&d.amount, 30, true);
            let dir = if k.slope.abs() > 2.0 * k.slope_se {
                if k.slope > 0.0 {
                    "rising"
                } else {
                    "falling"
                }
            } else {
                "flat"
            };
            let mut facts = vec![
                IntelFact {
                    label: "Sales level a day".into(),
                    value: inr(k.level),
                },
                IntelFact {
                    label: "Slope a day".into(),
                    value: format!("{} ± {}", inr(k.slope), inr(k.slope_se)),
                },
                IntelFact {
                    label: "Next 30 days".into(),
                    value: format!("{} ± {}", inr(k.sum), inr(1.2816 * k.sum_se)),
                },
            ];
            let mut s = format!(
                "Underlying sales are about {} a day and {}; the next 30 days come to about {} (80%: {} – {}).",
                inr(k.level),
                dir,
                inr(k.sum),
                inr((k.sum - 1.2816 * k.sum_se).max(0.0)),
                inr(k.sum + 1.2816 * k.sum_se)
            );
            let mut res = serde_json::json!({ "sales": k });
            if d.rates.len() >= 3 {
                let first = d.rates[0].day;
                let mut y = vec![f64::NAN; (d.b.today - first + 1).max(1) as usize];
                for o in &d.rates {
                    if o.day >= first && ((o.day - first) as usize) < y.len() {
                        y[(o.day - first) as usize] = o.value;
                    }
                }
                let r = kalman(&y, 7, false);
                facts.push(IntelFact {
                    label: "Fine rate today (filtered)".into(),
                    value: format!("{} ± {} a gram", inr(r.level), inr(r.next_se)),
                });
                s += &format!(" The fine rate filtered to today is {} a gram.", inr(r.level));
                res["rate"] = serde_json::to_value(r).unwrap_or_default();
            }
            (needs, Ok((s, facts, res)))
        }
        "particle" => {
            let needs = vec![
                Need("days of history", d.days(), 14.0),
                Need("bills", d.bill_count(), 5.0),
            ];
            let (ok, _, _) = open_gate(&needs, spec.any_gate);
            if !ok {
                return (needs, Err(String::new()));
            }
            let p = particle(&d.bills, 21);
            let s = format!(
                "About {} bills a day now (90%: {} – {}), against {} two weeks ago; {} of the filter's particles sit above that.",
                num(p.rate, 2),
                num(p.low, 2),
                num(p.high, 2),
                num(p.before, 2),
                pct_text(p.rising_p)
            );
            let facts = vec![
                IntelFact {
                    label: "Bills a day now".into(),
                    value: num(p.rate, 2),
                },
                IntelFact {
                    label: "Two weeks ago".into(),
                    value: num(p.before, 2),
                },
                IntelFact {
                    label: "Chance it is higher".into(),
                    value: pct_text(p.rising_p),
                },
            ];
            (needs, Ok((s, facts, serde_json::to_value(p).unwrap_or_default())))
        }
        "arima" => {
            let needs = vec![
                Need("days of history", d.days(), 56.0),
                Need("days with a sale", d.sold(), 20.0),
            ];
            let (ok, _, _) = open_gate(&needs, spec.any_gate);
            if !ok {
                return (needs, Err(String::new()));
            }
            let f = match arima(&d.amount, 7, 30) {
                Ok(fit) => fit,
                Err(e) => return (needs, Err(e.into())),
            };
            let mut facts = vec![
                IntelFact {
                    label: "Model (AIC)".into(),
                    value: f.order.clone(),
                },
                IntelFact {
                    label: "Next 30 days".into(),
                    value: inr(f.sum),
                },
                IntelFact {
                    label: "80% interval".into(),
                    value: format!("{} – {}", inr(f.sum_low.max(0.0)), inr(f.sum_high)),
                },
                IntelFact {
                    label: "Residuals white (Ljung–Box p)".into(),
                    value: num(f.ljung_p, 3),
                },
            ];
            let mut s = format!(
                "{} forecasts {} over the next 30 days (80%: {} – {}).",
                f.order,
                inr(f.sum),
                inr(f.sum_low.max(0.0)),
                inr(f.sum_high)
            );
            let mut res = serde_json::json!({ "fit": &f });
            if d.amount.len() >= 84 {
                let n = d.amount.len();
                if let Ok(fc) = f.refit(&d.amount[..n - 28], 28) {
                    let naive = seasonal_naive(&d.amount[..n - 28], 7, 28);
                    let (sk, mae, mae_n) = skill(&d.amount[n - 28..], &fc, &naive);
                    res["backtest"] = serde_json::json!({ "skill": sk, "mae": mae, "maeNaive": mae_n });
                    facts.push(IntelFact {
                        label: "Skill over last week's repeat".into(),
                        value: pct_text(sk),
                    });
                    s += &format!(
                        " On the last 28 days it was {} {} than repeating the week before.",
                        pct_text(sk.abs()),
                        if sk >= 0.0 { "better" } else { "worse" }
                    );
                }
            }
            (needs, Ok((s, facts, res)))
        }
        "garch" => {
            let (r, _) = returns(&d.rates, 7);
            let needs = vec![Need("fine-rate changes", r.len() as f64, 100.0)];
            let (ok, _, _) = open_gate(&needs, spec.any_gate);
            if !ok {
                return (needs, Err(String::new()));
            }
            let g = garch(&r);
            let v = d.stock_value();
            let mut facts = vec![
                IntelFact {
                    label: "Model (AIC)".into(),
                    value: g.best.name.clone(),
                },
                IntelFact {
                    label: "Daily volatility".into(),
                    value: format!("{}%", num(g.daily_vol * 100.0, 2)),
                },
                IntelFact {
                    label: "A year".into(),
                    value: format!("{}%", num(g.annual_vol * 100.0, 1)),
                },
                IntelFact {
                    label: "Shock half-life".into(),
                    value: format!("{} days", num(g.half_life, 1)),
                },
                IntelFact {
                    label: "Volatility clusters (ARCH-LM p)".into(),
                    value: num(g.arch_lm_p, 3),
                },
            ];
            let mut s = format!(
                "{} fits best: the fine rate moves about {}% a day ({}% a year); a shock to volatility halves in {} days.",
                g.best.name,
                num(g.daily_vol * 100.0, 2),
                num(g.annual_vol * 100.0, 1),
                num(g.half_life, 1)
            );
            if g.leverage {
                s += " Falls raise volatility more than rises.";
            }
            if v > 0.0 {
                facts.push(IntelFact {
                    label: "Stock at risk, 1 day (95%)".into(),
                    value: inr(1.6449 * g.daily_vol * v),
                });
                facts.push(IntelFact {
                    label: "30 days (95%)".into(),
                    value: inr(1.6449 * g.vol30 * v),
                });
                s += &format!(
                    " On {} of stock, a bad day (1 in 20) costs {}.",
                    inr(v),
                    inr(1.6449 * g.daily_vol * v)
                );
            }
            (needs, Ok((s, facts, serde_json::to_value(g).unwrap_or_default())))
        }
        "sde" => {
            let needs = vec![
                Need("fine-rate readings", d.rates.len() as f64, 20.0),
                Need("days of sales history", d.days(), 30.0),
            ];
            let (ok, _, _) = open_gate(&needs, spec.any_gate);
            if !ok {
                return (needs, Err(String::new()));
            }
            let mut res = serde_json::Map::new();
            let mut s = Vec::new();
            let mut facts = Vec::new();
            if d.rates.len() >= 20 && d.rate_span() >= 14.0 {
                let g = d.gbm();
                s.push(format!(
                    "The fine rate drifts {} a year at {} volatility (Itô's correction σ²/2 = {}%); in 30 days it is likely {} – {} a gram, median {}.",
                    pct_text(g.mu),
                    pct_text(g.sigma),
                    num(g.ito_term * 100.0, 2),
                    inr(g.low30),
                    inr(g.high30),
                    inr(g.median30)
                ));
                facts.push(IntelFact {
                    label: "Rate drift a year".into(),
                    value: format!("{} ± {}", pct_text(g.mu), pct_text(g.mu_se)),
                });
                facts.push(IntelFact {
                    label: "Volatility a year".into(),
                    value: pct_text(g.sigma),
                });
                facts.push(IntelFact {
                    label: "Rate in 30 days (90%)".into(),
                    value: format!("{} – {}", inr(g.low30), inr(g.high30)),
                });
                res.insert("gbm".into(), serde_json::to_value(g).unwrap_or_default());
            }
            if d.amount.len() >= 30 {
                let o = fit_ou(&d.amount);
                if o.reverts {
                    s.push(format!(
                        "Daily sales pull back to about {} a day; a busy or slow spell fades by half in {} days.",
                        inr(o.mu),
                        num(o.half_life, 1)
                    ));
                    facts.push(IntelFact {
                        label: "Sales' long-run level".into(),
                        value: inr(o.mu),
                    });
                    facts.push(IntelFact {
                        label: "Spell half-life".into(),
                        value: format!("{} days", num(o.half_life, 1)),
                    });
                } else {
                    s.push("Daily sales carry no memory from one day to the next.".into());
                }
                res.insert("ou".into(), serde_json::to_value(o).unwrap_or_default());
            }
            if s.is_empty() {
                return (needs, Err("the fine-rate readings span under two weeks".into()));
            }
            (needs, Ok((s.join(" "), facts, serde_json::Value::Object(res))))
        }
        "montecarlo" => {
            let needs = vec![
                Need("days of history", d.days(), 28.0),
                Need("days with a sale", d.sold(), 8.0),
            ];
            let (ok, _, _) = open_gate(&needs, spec.any_gate);
            if !ok {
                return (needs, Err(String::new()));
            }
            let y = &d.amount[d.amount.len().saturating_sub(364)..];
            let (p10, p50, p90, beat) = bootstrap30(y, 30, 4000, 31);
            let mut res = serde_json::json!({
                "sales": { "p10": p10, "p50": p50, "p90": p90, "beatLast30": beat }
            });
            let mut facts = vec![
                IntelFact {
                    label: "Next 30 days, median".into(),
                    value: inr(p50),
                },
                IntelFact {
                    label: "10% – 90%".into(),
                    value: format!("{} – {}", inr(p10), inr(p90)),
                },
                IntelFact {
                    label: "Chance to beat the last 30".into(),
                    value: pct_text(beat),
                },
            ];
            let mut s = format!(
                "Across 4,000 simulated months the next 30 days bring {} – {} (median {}), with a {} chance of beating the last 30.",
                inr(p10),
                inr(p90),
                inr(p50),
                pct_text(beat)
            );
            let v = d.stock_value();
            if v > 0.0 && d.rates.len() >= 20 && d.rate_span() >= 14.0 {
                let g = d.gbm();
                let va = stock_var(v, g.log_drift / 365.0, g.sigma / 365.0f64.sqrt(), 30, 16000, 32);
                facts.push(IntelFact {
                    label: "Stock 30-day VaR (95%)".into(),
                    value: inr(va.var95),
                });
                facts.push(IntelFact {
                    label: "Expected shortfall".into(),
                    value: inr(va.cvar95),
                });
                facts.push(IntelFact {
                    label: "QMC error vs MC".into(),
                    value: format!("{}× smaller", num(va.qmc_gain, 1)),
                });
                s += &format!(
                    " The stock ({}) loses more than {} in 30 days 1 time in 20; quasi-Monte Carlo pins the expected value {}× more precisely than plain sampling.",
                    inr(v),
                    inr(va.var95),
                    num(va.qmc_gain, 1)
                );
                res["stock"] = serde_json::to_value(va).unwrap_or_default();
            }
            (needs, Ok((s, facts, res)))
        }
        "hmm" => {
            let needs = vec![
                Need("days of history", d.days(), 60.0),
                Need("days with a sale", d.sold(), 20.0),
            ];
            let (ok, _, _) = open_gate(&needs, spec.any_gate);
            if !ok {
                return (needs, Err(String::new()));
            }
            let h = hmm_fit(&log1p_all(&d.amount), f64::exp_m1);
            if h.k == 0 {
                return (needs, Err("no fit".into()));
            }
            let labels: &[&str] = if h.k == 2 {
                &["quiet", "busy"]
            } else {
                &["quiet", "normal", "busy"]
            };
            let mut facts = Vec::new();
            for i in 0..h.k {
                let cap = {
                    let mut c = labels[i].chars();
                    match c.next() {
                        Some(f) => format!("{}{} regime", f.to_uppercase(), c.as_str()),
                        None => "Regime".into(),
                    }
                };
                facts.push(IntelFact {
                    label: cap,
                    value: format!(
                        "typical {} a day, lasts {} days, {} of days",
                        inr(h.means[i]),
                        num(h.duration[i], 1),
                        pct_text(h.share[i])
                    ),
                });
            }
            facts.push(IntelFact {
                label: "Tomorrow busy".into(),
                value: pct_text(h.next[h.k - 1]),
            });
            let s = format!(
                "Sales switch between {} regimes. The shop has been {} for {} day{} (Viterbi); tomorrow is {} likely to be {}.",
                h.k,
                labels[h.now],
                h.run_days,
                if h.run_days == 1 { "" } else { "s" },
                pct_text(h.next[h.k - 1]),
                labels[h.k - 1]
            );
            (needs, Ok((s, facts, serde_json::to_value(h).unwrap_or_default())))
        }
        "gbdt" => {
            let (x, y, _) = d.snapshots();
            let pos = sum(&y);
            let needs = vec![
                Need("days of history", d.days(), 120.0),
                Need("labelled snapshots", x.len() as f64, 150.0),
                Need("snapshots that bought", pos, 15.0),
                Need("snapshots that did not", y.len() as f64 - pos, 15.0),
            ];
            let (ok, _, _) = open_gate(&needs, spec.any_gate);
            if !ok {
                return (needs, Err(String::new()));
            }
            let Some((chance, auc_val)) = d.buy_chances() else {
                return (needs, Err("insufficient snapshots".into()));
            };
            let mut picks: Vec<(&str, f64)> = chance
                .iter()
                .map(|(k, &p)| (d.parties.get(k).map(|pt| pt.name.as_str()).unwrap_or(""), p))
                .collect();
            picks.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(b.0)));
            let top: Vec<serde_json::Value> = picks
                .iter()
                .take(10)
                .map(|&(name, p)| serde_json::json!({ "name": name, "chance": p }))
                .collect();
            let top_names: Vec<String> = picks
                .iter()
                .take(3)
                .map(|&(name, p)| format!("{name} ({})", pct_text(p)))
                .collect();
            let facts = vec![
                IntelFact {
                    label: "Test AUC (later dates)".into(),
                    value: num(auc_val, 3),
                },
                IntelFact {
                    label: "Base rate".into(),
                    value: pct_text(mean(&y)),
                },
                IntelFact {
                    label: "Customers scored".into(),
                    value: chance.len().to_string(),
                },
            ];
            let s = format!(
                "Ranks customers with AUC {} on dates it was not trained on (0.5 is a coin toss). Most likely to buy in 30 days: {}. Each customer's chance shows on the Customers tab.",
                num(auc_val, 2),
                top_names.join(", ")
            );
            (
                needs,
                Ok((
                    s,
                    facts,
                    serde_json::json!({ "auc": auc_val, "snapshots": y.len(), "top": top }),
                )),
            )
        }
        "rl" => {
            let needs = vec![
                Need("weeks of history", d.weeks as f64, 12.0),
                Need(
                    "products with 6+ weeks of sales",
                    active_keys(&d.product_weeks, 6, 99).len() as f64,
                    1.0,
                ),
            ];
            let (ok, _, _) = open_gate(&needs, spec.any_gate);
            if !ok {
                return (needs, Err(String::new()));
            }
            let keys = active_keys(&d.product_weeks, 6, 5);
            let mut out = Vec::new();
            let mut facts = Vec::new();
            let mut better = 0usize;
            for (i, k) in keys.iter().enumerate() {
                let p = learn_stock(&d.product_weeks[k], 9.0, 2.0, 41 + i as u64);
                if p.unit == 0.0 {
                    continue;
                }
                if p.better {
                    better += 1;
                }
                let pname = d.names.get(k).cloned().unwrap_or_default();
                facts.push(IntelFact {
                    label: pname.clone(),
                    value: format!(
                        "order up to {} when under {}; serves {} of demand",
                        d.wt(p.order_up_to),
                        d.wt(p.reorder_at + p.unit),
                        pct_text(p.fill_rate)
                    ),
                });
                out.push(serde_json::json!({ "product": pname, "policy": p }));
            }
            if out.is_empty() {
                return (needs, Err("no product had a usable week".into()));
            }
            let s = format!(
                "Learned weekly order rules for {} products (costs: a lost sale 9× a week's holding, an order 2×); {} match or beat the base-stock rule in simulation. PPO and DQN's network are not needed: one stock level is a small table, which tabular Q-learning solves exactly.",
                out.len(),
                better
            );
            (needs, Ok((s, facts, serde_json::Value::Array(out))))
        }
        "lstm" | "transformer" => {
            let needs = vec![
                Need("days of history", d.days(), 365.0),
                Need("days with a sale", d.sold(), 120.0),
            ];
            let (ok, _, _) = open_gate(&needs, spec.any_gate);
            if !ok {
                return (needs, Err(String::new()));
            }
            let model_name = if spec.id == "lstm" {
                "LSTM"
            } else {
                "Transformer"
            };
            let f = train_seq(
                model_name,
                &d.amount,
                weekday_of_day(d.from),
                14,
                28,
                30,
                101,
                Duration::from_secs(12),
            );
            let facts = vec![
                IntelFact {
                    label: "Skill over last week's repeat".into(),
                    value: pct_text(f.skill),
                },
                IntelFact {
                    label: "Next 30 days".into(),
                    value: inr(f.sum),
                },
                IntelFact {
                    label: "Parameters".into(),
                    value: f.params.to_string(),
                },
                IntelFact {
                    label: "Epochs".into(),
                    value: format!("{} ({})", f.epochs, f.stopped),
                },
            ];
            let verdict = if f.skill <= 0.0 {
                format!(
                    "did not beat repeating the week before ({}), so its forecast is shown for comparison only",
                    pct_text(f.skill)
                )
            } else {
                format!("beat repeating the week before by {}", pct_text(f.skill))
            };
            let s = format!(
                "On the last 28 days, unseen in training, the {model_name} {verdict}. It forecasts {} for the next 30 days.",
                inr(f.sum)
            );
            (needs, Ok((s, facts, serde_json::to_value(f).unwrap_or_default())))
        }
        "coint" => {
            let needs = vec![
                Need("weeks of history", d.weeks as f64, 26.0),
                Need(
                    "groups with 8+ weeks of sales",
                    active_keys(&d.group_weeks, 8, 99).len() as f64,
                    2.0,
                ),
            ];
            let (ok, _, _) = open_gate(&needs, spec.any_gate);
            if !ok {
                return (needs, Err(String::new()));
            }
            let keys = active_keys(&d.group_weeks, 8, 5);
            let mut pairs = Vec::new();
            let mut facts = Vec::new();
            let mut linked = Vec::new();
            for i in 0..keys.len() {
                for j in (i + 1)..keys.len() {
                    let p = coint(
                        &log1p_all(&d.group_weeks[&keys[i]]),
                        &log1p_all(&d.group_weeks[&keys[j]]),
                    );
                    if p.cointegrate {
                        let lead = match p.leader.as_str() {
                            "a" => format!("{} leads", keys[i]),
                            "b" => format!("{} leads", keys[j]),
                            _ => String::new(),
                        };
                        linked.push(format!("{} & {}", keys[i], keys[j]));
                        let raw_val = format!("{lead}; a gap halves in {} weeks", num(p.half_life, 1));
                        facts.push(IntelFact {
                            label: format!("{} & {}", keys[i], keys[j]),
                            value: raw_val.trim_start_matches("; ").to_string(),
                        });
                    }
                    pairs.push(serde_json::json!({ "a": keys[i], "b": keys[j], "test": p }));
                }
            }
            let s = if linked.is_empty() {
                format!(
                    "Tested {} pairs of groups: none share a long-run link (Engle–Granger at 5%); each group moves on its own, or the weeks are still too few to tell.",
                    pairs.len()
                )
            } else {
                format!(
                    "{} of {} group pairs are cointegrated: {}. When one runs ahead, expect the other to follow.",
                    linked.len(),
                    pairs.len(),
                    linked.join(", ")
                )
            };
            (needs, Ok((s, facts, serde_json::Value::Array(pairs))))
        }
        "pca" => {
            let needs = vec![
                Need("weeks of history", d.weeks as f64, 8.0),
                Need(
                    "products sold in 2+ weeks",
                    active_keys(&d.product_weeks, 2, 99).len() as f64,
                    3.0,
                ),
            ];
            let (ok, _, _) = open_gate(&needs, spec.any_gate);
            if !ok {
                return (needs, Err(String::new()));
            }
            let keys = active_keys(&d.product_weeks, 2, 15);
            let mut x = zeros(d.weeks, keys.len());
            for (j, k) in keys.iter().enumerate() {
                for (i, &v) in log1p_all(&d.product_weeks[k]).iter().enumerate() {
                    x[i][j] = v;
                }
            }
            let p = pca(&x, 3);
            if p.components.is_empty() {
                return (needs, Err("no product varied".into()));
            }
            let top_names = |loadings: &[f64], n: usize| -> Vec<String> {
                let mut idx: Vec<usize> = (0..keys.len()).collect();
                idx.sort_by(|&a, &b| loadings[b].abs().total_cmp(&loadings[a].abs()));
                idx.into_iter()
                    .take(n)
                    .map(|i| d.names.get(&keys[i]).cloned().unwrap_or_default())
                    .collect()
            };
            let mut facts = Vec::new();
            let mut comps = Vec::new();
            for (i, c) in p.components.iter().enumerate() {
                let tn = top_names(&c.loadings, 3);
                facts.push(IntelFact {
                    label: format!("Component {}", i + 1),
                    value: format!("{} of variation: {}", pct_text(c.explained), tn.join(", ")),
                });
                let mut load_map = serde_json::Map::new();
                for (j, k) in keys.iter().enumerate() {
                    let nm = d.names.get(k).cloned().unwrap_or_default();
                    load_map.insert(nm, serde_json::json!(c.loadings[j]));
                }
                comps.push(serde_json::json!({
                    "explained": c.explained,
                    "loadings": load_map,
                }));
            }
            let s = format!(
                "{} independent drivers (eigenvalue > 1) behind {} products; the first explains {} and moves {} together.",
                p.kaiser,
                p.columns,
                pct_text(p.components[0].explained),
                top_names(&p.components[0].loadings, 3).join(", ")
            );
            (
                needs,
                Ok((
                    s,
                    facts,
                    serde_json::json!({ "kaiser": p.kaiser, "components": comps }),
                )),
            )
        }
        "hrp" => {
            let needs = vec![
                Need("weeks of history", d.weeks as f64, 12.0),
                Need(
                    "groups with 4+ weeks of sales",
                    active_keys(&d.group_weeks, 4, 99).len() as f64,
                    3.0,
                ),
            ];
            let (ok, _, _) = open_gate(&needs, spec.any_gate);
            if !ok {
                return (needs, Err(String::new()));
            }
            let keys = active_keys(&d.group_weeks, 4, 8);
            let series: Vec<Vec<f64>> = keys.iter().map(|k| d.group_weeks[k].clone()).collect();
            let h = hrp(&rel_cov(&series));
            let mut w_map = serde_json::Map::new();
            let mut facts = Vec::new();
            for &i in &h.order {
                w_map.insert(keys[i].clone(), serde_json::json!(h.weights[i]));
                facts.push(IntelFact {
                    label: keys[i].clone(),
                    value: pct_text(h.weights[i]),
                });
            }
            let s = format!(
                "A risk-balanced split of the stock budget over {} groups (steadier demand gets more): {}.",
                keys.len(),
                join_facts(&facts, 4)
            );
            (needs, Ok((s, facts, serde_json::json!({ "weights": w_map }))))
        }
        "black_litterman" => {
            let stocked = d.group_stock.values().filter(|&&v| v > 0.0).count() as f64;
            let needs = vec![
                Need("weeks of history", d.weeks as f64, 8.0),
                Need(
                    "groups selling",
                    active_keys(&d.group_weeks, 1, 99).len() as f64,
                    3.0,
                ),
                Need("groups in stock", stocked, 1.0),
            ];
            let (ok, _, _) = open_gate(&needs, spec.any_gate);
            if !ok {
                return (needs, Err(String::new()));
            }
            let keys = active_keys(&d.group_weeks, 1, 6);
            let mut series = Vec::with_capacity(keys.len());
            let mut prior = vec![0.0; keys.len()];
            let mut view = vec![0.0; keys.len()];
            let mut conf = vec![0.0; keys.len()];
            let (mut ps, mut vs) = (0.0, 0.0);
            for (i, k) in keys.iter().enumerate() {
                let w = &d.group_weeks[k];
                series.push(w.clone());
                prior[i] = d.group_stock.get(k).copied().unwrap_or(0.0);
                let tail_start = w.len().saturating_sub(13);
                view[i] = w[tail_start..].iter().map(|&v| v.max(0.0)).sum();
                let seen = w.iter().filter(|&&v| v > 0.0).count() as f64;
                conf[i] = (seen / 12.0).min(1.0);
                ps += prior[i];
                vs += view[i];
            }
            if ps == 0.0 || vs == 0.0 {
                return (needs, Err("no stock or no recent sales in these groups".into()));
            }
            for i in 0..keys.len() {
                prior[i] /= ps;
                view[i] /= vs;
            }
            let Some(bl) = black_litterman(&rel_cov(&series), &prior, &view, &conf) else {
                return (needs, Err("the risk matrix could not be inverted".into()));
            };
            let mut facts = Vec::new();
            let mut moves = Vec::new();
            for (i, k) in keys.iter().enumerate() {
                let g = (bl.posterior[i] - prior[i]) * ps;
                moves.push((k.clone(), g));
                facts.push(IntelFact {
                    label: k.clone(),
                    value: format!(
                        "hold {}, sells {}, target {} ({}{})",
                        pct_text(prior[i]),
                        pct_text(view[i]),
                        pct_text(bl.posterior[i]),
                        if g >= 0.0 { "+" } else { "−" },
                        d.wt(g.abs())
                    ),
                });
            }
            moves.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
            let mut s = format!(
                "Biggest shift for the same total stock: {} {} of {}",
                if moves[0].1 >= 0.0 { "add" } else { "cut" },
                d.wt(moves[0].1.abs()),
                moves[0].0
            );
            if moves.len() > 1 {
                s += &format!(
                    ", {} {} of {}",
                    if moves[1].1 >= 0.0 { "add" } else { "cut" },
                    d.wt(moves[1].1.abs()),
                    moves[1].0
                );
            }
            s.push('.');
            (
                needs,
                Ok((s, facts, serde_json::json!({ "groups": keys, "fit": bl }))),
            )
        }
        "kelly" => {
            let needs = vec![
                Need("fine-rate readings", d.rates.len() as f64, 60.0),
                Need("days the readings span", d.rate_span(), 90.0),
            ];
            let (ok, _, _) = open_gate(&needs, spec.any_gate);
            if !ok {
                return (needs, Err(String::new()));
            }
            let g = d.gbm();
            let k = kelly(g.mu, g.sigma, 0.065, g.mu_se);
            let facts = vec![
                IntelFact {
                    label: "Edge over cash a year".into(),
                    value: pct_text(k.edge),
                },
                IntelFact {
                    label: "Full Kelly".into(),
                    value: pct_text(k.full),
                },
                IntelFact {
                    label: "Half Kelly".into(),
                    value: pct_text(k.half),
                },
                IntelFact {
                    label: "Edge certain (2 SE)".into(),
                    value: if k.sure { "yes" } else { "no" }.into(),
                },
            ];
            let s = if !k.sure {
                format!(
                    "The metal's edge over cash ({} a year) is within its own noise (± {}): the Kelly rule says hold only the metal trade needs.",
                    pct_text(k.edge),
                    pct_text(2.0 * g.mu_se)
                )
            } else {
                format!(
                    "Metal beats cash by {} a year at {} volatility: Kelly would put {} of spare capital in metal; half Kelly ({}) keeps most of the growth with half the swings.",
                    pct_text(k.edge),
                    pct_text(g.sigma),
                    pct_text(clamp(k.full, -1.0, 3.0)),
                    pct_text(clamp(k.half, -1.0, 3.0))
                )
            };
            (
                needs,
                Ok((s, facts, serde_json::json!({ "kelly": k, "gbm": g }))),
            )
        }
        "mcmc" => {
            let needs = vec![Need("paid bills with a payment date", d.paid_obs as f64, 5.0)];
            let (ok, _, _) = open_gate(&needs, spec.any_gate);
            if !ok {
                return (needs, Err(String::new()));
            }
            let p = pay_times(&d.pay_obs, 51);
            let facts = vec![
                IntelFact {
                    label: "Median days to pay".into(),
                    value: format!(
                        "{} (90%: {} – {})",
                        num(p.median, 1),
                        num(p.median_low, 1),
                        num(p.median_high, 1)
                    ),
                },
                IntelFact {
                    label: "Paid within 30 days".into(),
                    value: pct_text(p.within30),
                },
                IntelFact {
                    label: "Open bills owe".into(),
                    value: inr(p.open_due),
                },
                IntelFact {
                    label: "Expected in 30 days".into(),
                    value: inr(p.collect30),
                },
                IntelFact {
                    label: "Chains agree (R̂)".into(),
                    value: num(p.r_hat, 3),
                },
            ];
            let s = format!(
                "A bill on credit is paid in about {} days (90% credible: {} – {}); {} are paid within 30 days. Of {} owed on {} open bills, about {} should come in over the next 30 days.",
                num(p.median, 1),
                num(p.median_low, 1),
                num(p.median_high, 1),
                pct_text(p.within30),
                inr(p.open_due),
                p.open,
                inr(p.collect30)
            );
            (needs, Ok((s, facts, serde_json::to_value(p).unwrap_or_default())))
        }
        "bayes" => {
            let needs = vec![Need("days of history", d.days(), 7.0)];
            let (ok, _, _) = open_gate(&needs, spec.any_gate);
            if !ok {
                return (needs, Err(String::new()));
            }
            let wds: Vec<usize> = (0..d.bills.len())
                .map(|i| weekday_of_day(d.from + i as i32))
                .collect();
            let g = gamma_poisson(&d.bills, &wds, weekday_of_day(d.b.today), 61);
            let facts = vec![
                IntelFact {
                    label: "Bills a day (90%)".into(),
                    value: format!("{} ({} – {})", num(g.rate, 2), num(g.low, 2), num(g.high, 2)),
                },
                IntelFact {
                    label: "Busiest weekday".into(),
                    value: format!("{}, {} sure", WEEKDAY_NAMES[g.busiest], pct_text(g.busiest_p)),
                },
                IntelFact {
                    label: "Next 7 days".into(),
                    value: format!(
                        "{} bills ({} – {})",
                        num(g.week, 0),
                        num(g.week_low, 0),
                        num(g.week_high, 0)
                    ),
                },
                IntelFact {
                    label: "At least one bill today".into(),
                    value: pct_text(g.at_least_one),
                },
            ];
            let s = format!(
                "{} bills a day (90% credible {} – {}). {} is the busiest weekday with {} certainty; the next 7 days should bring {} – {} bills.",
                num(g.rate, 2),
                num(g.low, 2),
                num(g.high, 2),
                WEEKDAY_NAMES[g.busiest],
                pct_text(g.busiest_p),
                num(g.week_low, 0),
                num(g.week_high, 0)
            );
            (needs, Ok((s, facts, serde_json::to_value(g).unwrap_or_default())))
        }
        "vb" => {
            let needs = vec![Need("customers who bought", d.parties.len() as f64, 15.0)];
            let (ok, _, _) = open_gate(&needs, spec.any_gate);
            if !ok {
                return (needs, Err(String::new()));
            }
            let pts = d.party_points();
            let v = vbgmm(&pts, 6, 71);
            let mut facts = Vec::new();
            let mut segs = Vec::new();
            for (i, s) in v.segments.iter().enumerate() {
                let spend = s.centre[0].exp_m1();
                let bills = s.centre[1].exp_m1();
                let rec = s.centre[2];
                facts.push(IntelFact {
                    label: format!("Segment {} ({})", i + 1, pct_text(s.share)),
                    value: format!(
                        "{} customers, ~{} spend, ~{} bills, last bought ~{} days ago",
                        s.size,
                        inr(spend),
                        num(bills, 1),
                        num(rec, 0)
                    ),
                });
                segs.push(serde_json::json!({
                    "share": s.share,
                    "size": s.size,
                    "spend": round_to(spend, 0),
                    "bills": round_to(bills, 2),
                    "recencyDays": round_to(rec, 1),
                }));
            }
            let s = format!("Started with {} segments; the evidence keeps {}.", v.start, v.kept);
            (
                needs,
                Ok((
                    s,
                    facts,
                    serde_json::json!({ "segments": segs, "iterations": v.iter }),
                )),
            )
        }
        "gp" => {
            let needs = vec![
                Need("fine-rate readings", d.rates.len() as f64, 5.0),
                Need("weeks of sales", d.weeks as f64, 6.0),
            ];
            let (ok, _, _) = open_gate(&needs, spec.any_gate);
            if !ok {
                return (needs, Err(String::new()));
            }
            if d.rates.len() >= 5 {
                let first = d.rates[0].day as f64;
                let days: Vec<f64> = d.rates.iter().map(|o| o.day as f64 - first).collect();
                let vals: Vec<f64> = d.rates.iter().map(|o| o.value).collect();
                let g = gp(&days, &vals, d.b.today as f64 - first);
                let s = format!(
                    "The fine rate today is about {} a gram (± {}), and {} in a week (± {}); readings more than {} days apart move independently.",
                    inr(g.now),
                    inr(1.6449 * g.now_sd),
                    inr(g.ahead),
                    inr(1.6449 * g.ahead_sd),
                    num(g.length_days, 0)
                );
                let facts = vec![
                    IntelFact {
                        label: "Rate today".into(),
                        value: format!("{} ± {}", inr(g.now), inr(1.6449 * g.now_sd)),
                    },
                    IntelFact {
                        label: "In 7 days".into(),
                        value: format!("{} ± {}", inr(g.ahead), inr(1.6449 * g.ahead_sd)),
                    },
                    IntelFact {
                        label: "Length scale".into(),
                        value: format!("{} days", num(g.length_days, 0)),
                    },
                    IntelFact {
                        label: "Readings".into(),
                        value: g.n.to_string(),
                    },
                ];
                return (needs, Ok((s, facts, serde_json::json!({ "rate": g }))));
            }
            let mut days = Vec::with_capacity(d.weeks);
            let mut vals = Vec::with_capacity(d.weeks);
            for i in 0..d.weeks {
                let s_val: f64 = d.group_weeks.values().map(|w| w[i]).sum();
                days.push((i * 7) as f64);
                vals.push(s_val);
            }
            let g = gp(&days, &vals, (d.weeks * 7) as f64);
            let s = format!(
                "Weekly sales run at about {} a week now (± {}); next week {} (± {}).",
                d.wt(g.now),
                d.wt(1.6449 * g.now_sd),
                d.wt(g.ahead),
                d.wt(1.6449 * g.ahead_sd)
            );
            let facts = vec![
                IntelFact {
                    label: "A week now".into(),
                    value: d.wt(g.now),
                },
                IntelFact {
                    label: "Next week".into(),
                    value: d.wt(g.ahead),
                },
            ];
            (needs, Ok((s, facts, serde_json::json!({ "weekly": g }))))
        }
        "lyapunov" => {
            let needs = vec![
                Need("days of history", d.days(), 200.0),
                Need("days with a sale", d.sold(), 60.0),
            ];
            let (ok, _, _) = open_gate(&needs, spec.any_gate);
            if !ok {
                return (needs, Err(String::new()));
            }
            let l = lyapunov(&d.amount, 81);
            let verdict_str = match l.verdict.as_str() {
                "stable" => "stable: nearby states do not drift apart".into(),
                "noise" => "noise-like: the exponent is no higher than for the same days shuffled, so the order of days holds no chaos".into(),
                _ => format!(
                    "sensitive (chaotic): small differences grow, so detailed forecasts fade after about {} days",
                    num(l.horizon, 0)
                ),
            };
            let facts = vec![
                IntelFact {
                    label: "λ a day".into(),
                    value: num(l.lambda, 4),
                },
                IntelFact {
                    label: "Shuffled copies".into(),
                    value: num(l.shuffled, 4),
                },
                IntelFact {
                    label: "Verdict".into(),
                    value: l.verdict.clone(),
                },
            ];
            (
                needs,
                Ok((
                    format!("Sales are {verdict_str}."),
                    facts,
                    serde_json::to_value(l).unwrap_or_default(),
                )),
            )
        }
        "tda" => {
            let needs = vec![
                Need("customers who bought", d.parties.len() as f64, 10.0),
                Need("days of history", d.days(), 42.0),
            ];
            let (ok, _, _) = open_gate(&needs, spec.any_gate);
            if !ok {
                return (needs, Err(String::new()));
            }
            let mut res = serde_json::Map::new();
            let mut s = Vec::new();
            let mut facts = Vec::new();
            if d.parties.len() >= 10 {
                let mut pts = d.party_points();
                for j in 0..3 {
                    let col: Vec<f64> = pts.iter().map(|p| p[j]).collect();
                    let m = mean(&col);
                    let sd = std_dev(&col).max(1e-9);
                    for p in &mut pts {
                        p[j] = (p[j] - m) / sd;
                    }
                }
                let h = homology(&landmarks(&pts, 40));
                s.push(format!(
                    "Customers fall into {} well-separated cluster{}.",
                    h.clusters,
                    if h.clusters == 1 { "" } else { "s" }
                ));
                facts.push(IntelFact {
                    label: "Customer clusters (H0)".into(),
                    value: h.clusters.to_string(),
                });
                res.insert("customers".into(), serde_json::to_value(h).unwrap_or_default());
            }
            if d.amount.len() >= 42 && d.sale_days >= 14 {
                let y = &d.amount[d.amount.len().saturating_sub(180)..];
                let h = homology(&landmarks(&sliding_window(y, 7), 40));
                let mut rng = Rng::new(91);
                let mut shuf = Vec::with_capacity(3);
                for _ in 0..3 {
                    let mut c = y.to_vec();
                    for i in (1..c.len()).rev() {
                        let j = rng.intn(i + 1);
                        c.swap(i, j);
                    }
                    shuf.push(homology(&landmarks(&sliding_window(&c, 7), 40)).max_loop);
                }
                let shuf_mean = mean(&shuf);
                let ratio = h.max_loop / shuf_mean.max(1e-9);
                facts.push(IntelFact {
                    label: "Weekly loop (H1)".into(),
                    value: num(h.max_loop, 3),
                });
                facts.push(IntelFact {
                    label: "Same days shuffled".into(),
                    value: num(shuf_mean, 3),
                });
                if ratio > 1.3 {
                    s.push(format!(
                        "The week's sales trace a clear loop, {}× stronger than shuffled days: a real weekly shape.",
                        num(ratio, 1)
                    ));
                } else {
                    s.push("The sales show no loop stronger than shuffled days: no steady weekly shape yet.".into());
                }
                res.insert(
                    "cycle".into(),
                    serde_json::json!({ "homology": h, "shuffled": shuf }),
                );
            }
            if s.is_empty() {
                return (needs, Err("too few sale days for the cycle".into()));
            }
            (needs, Ok((s.join(" "), facts, serde_json::Value::Object(res))))
        }
        "wasserstein" => {
            let touch_sold = d.sold_touch.values().filter(|&&v| v > 0.0).count() as f64;
            let (recent, before) = d.bill_windows();
            let needs = vec![
                Need(
                    "touches both stocked and sold",
                    touch_sold.min(d.stock_touch.len() as f64),
                    1.0,
                ),
                Need("bills in the last 30 days", recent.len() as f64, 5.0),
                Need("bills in the 90 before", before.len() as f64, 5.0),
            ];
            let (ok, _, _) = open_gate(&needs, spec.any_gate);
            if !ok {
                return (needs, Err(String::new()));
            }
            let mut res = serde_json::Map::new();
            let mut s = Vec::new();
            let mut facts = Vec::new();
            if !d.stock_touch.is_empty() && !d.sold_touch.is_empty() {
                let mut a = Vec::new();
                let mut total = 0.0;
                for (&t, &g) in &d.stock_touch {
                    a.push(Mass {
                        at: t as f64 / 100.0,
                        weight: g,
                    });
                    total += g;
                }
                let b: Vec<Mass> = d
                    .sold_touch
                    .iter()
                    .map(|(&t, &g)| Mass {
                        at: t as f64 / 100.0,
                        weight: g.max(0.0),
                    })
                    .collect();
                let w = wasserstein1(&a, &b);
                s.push(format!(
                    "The stock's purity sits {} points of touch from what sells (earth mover's distance).",
                    num(w.w1, 2)
                ));
                facts.push(IntelFact {
                    label: "Touch gap (W1)".into(),
                    value: format!("{} points", num(w.w1, 2)),
                });
                if let Some(m) = w.moves.first() {
                    s.push(format!(
                        "The biggest leg: {} of stock at {}% would better be {}%.",
                        d.wt(m.weight * total),
                        num(m.from, 2),
                        num(m.to, 2)
                    ));
                    facts.push(IntelFact {
                        label: "Biggest move".into(),
                        value: format!(
                            "{} from {}% to {}%",
                            d.wt(m.weight * total),
                            num(m.from, 2),
                            num(m.to, 2)
                        ),
                    });
                }
                res.insert("touch".into(), serde_json::to_value(w).unwrap_or_default());
            }
            if recent.len() >= 5 && before.len() >= 5 {
                let w = wasserstein1(&recent, &before);
                let b_vals: Vec<f64> = before.iter().map(|m| m.at).collect();
                let med = quantile(&b_vals, 0.5);
                let dir = if w.shift < 0.0 { "larger" } else { "smaller" };
                s.push(format!(
                    "Bills this month differ from the three before by {} in size ({} of a median bill), mostly {}.",
                    inr(w.w1),
                    pct_text(w.w1 / med.max(1.0)),
                    dir
                ));
                facts.push(IntelFact {
                    label: "Bill-size drift (W1)".into(),
                    value: inr(w.w1),
                });
                res.insert("bills".into(), serde_json::to_value(w).unwrap_or_default());
            }
            if s.is_empty() {
                return (needs, Err("nothing to compare".into()));
            }
            (needs, Ok((s.join(" "), facts, serde_json::Value::Object(res))))
        }
        "berlekamp_massey" => {
            let needs = vec![
                Need("weeks of history", d.weeks as f64, 16.0),
                Need(
                    "products sold in 3+ weeks",
                    active_keys(&d.product_weeks, 3, 99).len() as f64,
                    1.0,
                ),
            ];
            let (ok, _, _) = open_gate(&needs, spec.any_gate);
            if !ok {
                return (needs, Err(String::new()));
            }
            let mut out = Vec::new();
            let mut facts = Vec::new();
            let mut reg_count = 0usize;
            let mut hits = 0usize;
            let mut tested = 0usize;
            for k in active_keys(&d.product_weeks, 3, 12) {
                let bits: Vec<u8> = d.product_weeks[&k]
                    .iter()
                    .map(|&v| if v > 0.0 { 1 } else { 0 })
                    .collect();
                let r = regular(&bits);
                hits += r.hits;
                tested += r.tested;
                let pname = d.names.get(&k).cloned().unwrap_or_default();
                if r.regular {
                    reg_count += 1;
                    facts.push(IntelFact {
                        label: pname.clone(),
                        value: format!(
                            "pattern {}, complexity {} of ~{}; next week: {}",
                            r.pattern,
                            r.complexity,
                            num(r.expected, 0),
                            if r.next == 1 { "sale" } else { "none" }
                        ),
                    });
                }
                out.push(serde_json::json!({ "product": pname, "test": r }));
            }
            let acc = if tested > 0 {
                hits as f64 / tested as f64
            } else {
                0.0
            };
            let s = format!(
                "{} of {} steady sellers follow a regular weekly rhythm (linear complexity a quarter of the weeks or less). Called week by week, the registers were right {} of the time.",
                reg_count,
                out.len(),
                pct_text(acc)
            );
            (needs, Ok((s, facts, serde_json::Value::Array(out))))
        }
        "subset_sum" => {
            let ready = d
                .receipts
                .iter()
                .filter(|p| {
                    d.open_bills
                        .get(&p.customer_id)
                        .map(|v| v.len() >= 2)
                        .unwrap_or(false)
                })
                .count() as f64;
            let needs = vec![Need("unlinked payments with 2+ open invoices", ready, 1.0)];
            let (ok, _, _) = open_gate(&needs, spec.any_gate);
            if !ok {
                return (needs, Err(String::new()));
            }
            let (out, tried) = d.payment_matches();
            let facts: Vec<IntelFact> = out
                .iter()
                .map(|m| {
                    let what = if m.by == "fine" {
                        format!("{} fine", d.wt(m.fine_mg as f64 / 1000.0))
                    } else {
                        inr(m.paise as f64 / 100.0)
                    };
                    IntelFact {
                        label: format!("{} · {}", m.payment, m.customer),
                        value: format!("{what} = {}", m.invoices.join(" + ")),
                    }
                })
                .collect();
            let s = if out.is_empty() {
                format!(
                    "Checked {tried} unlinked payment{} against every combination of open invoices: none adds up exactly.",
                    if tried == 1 { "" } else { "s" }
                )
            } else {
                format!(
                    "{} of {} unlinked payments equal an exact set of open invoices: link them to close those bills.",
                    out.len(),
                    tried
                )
            };
            (needs, Ok((s, facts, serde_json::to_value(out).unwrap_or_default())))
        }
        _ => (Vec::new(), Err("unknown model".into())),
    }
}

const SPECS: &[ModelEntry] = &[
    ModelEntry {
        id: "entropy",
        name: "Shannon entropy and index of coincidence",
        covers: &["Shannon Entropy & Index of Coincidence"],
        reads: "Products, customers, weekdays and payment methods over the last year",
        answers: "How broad is the business — concentrated in a few items or buyers, or spread wide? IoC is the chance two picks match.",
        never: "",
        any_gate: false,
    },
    ModelEntry {
        id: "fourier",
        name: "Fourier transform (periodogram)",
        covers: &["Fourier & Wavelet Transforms"],
        reads: "Daily sales (₹), up to two years",
        answers: "Do sales repeat on a cycle — weekly, fortnightly, monthly — and is it real or noise (Fisher's g test)?",
        never: "",
        any_gate: false,
    },
    ModelEntry {
        id: "wavelet",
        name: "Wavelet transform (Haar MODWT)",
        covers: &["Fourier & Wavelet Transforms"],
        reads: "Daily sales (₹)",
        answers: "At which time scale do sales move — day to day, weekly or monthly — and where is the smoothed trend heading?",
        never: "",
        any_gate: false,
    },
    ModelEntry {
        id: "kalman",
        name: "Kalman filter (local linear trend)",
        covers: &["Kalman & Particle Filters"],
        reads: "Daily sales (₹); fine-rate readings on the days a bill or fine cut had one",
        answers: "What is the true daily sales level under the noise, which way is it sloping, and what is the fine rate today?",
        never: "",
        any_gate: false,
    },
    ModelEntry {
        id: "particle",
        name: "Particle filter (Poisson bills a day)",
        covers: &["Kalman & Particle Filters"],
        reads: "Sale bills a day",
        answers: "How many bills a day is the shop making right now, and is the pace rising — read as counts, not as a bell curve?",
        never: "",
        any_gate: false,
    },
    ModelEntry {
        id: "arima",
        name: "ARIMA / SARIMA",
        covers: &["ARIMA / SARIMA"],
        reads: "Daily sales (₹), picking differencing by the Dickey–Fuller test and order by AIC",
        answers: "What do the last weeks of sales say the next 30 days bring, and does it beat repeating the last week?",
        never: "",
        any_gate: false,
    },
    ModelEntry {
        id: "garch",
        name: "GARCH, EGARCH and GJR-GARCH",
        covers: &["GARCH Family (GARCH, EGARCH, GJR-GARCH)"],
        reads: "Day-to-day changes of the fine rate (readings no more than a week apart)",
        answers: "How volatile is the metal price now, do calm and wild spells cluster, do falls shake it more than rises, and what could the stock lose?",
        never: "",
        any_gate: false,
    },
    ModelEntry {
        id: "sde",
        name: "Stochastic differential equations (GBM, Ornstein–Uhlenbeck) with Itô's calculus",
        covers: &["Stochastic Differential Equations (SDEs) & Itô's Calculus"],
        reads: "Fine-rate readings (geometric Brownian motion); daily sales (Ornstein–Uhlenbeck)",
        answers: "Where is the fine rate likely to be in 30 days, and how fast does a busy or slow spell of sales fade?",
        never: "",
        any_gate: true,
    },
    ModelEntry {
        id: "montecarlo",
        name: "Monte Carlo and quasi-Monte Carlo simulation",
        covers: &["Monte Carlo & Quasi-Monte Carlo Simulations"],
        reads: "Daily sales (block bootstrap of whole weeks); fine rate and stock (price paths)",
        answers: "What range of sales could the next 30 days bring, and what could the stock lose if the price moves?",
        never: "",
        any_gate: false,
    },
    ModelEntry {
        id: "hmm",
        name: "Hidden Markov model (Baum–Welch fit, Viterbi path)",
        covers: &["Hidden Markov Models (HMM)", "Baum-Welch & Viterbi Algorithms"],
        reads: "Daily sales (₹), modelled in logs",
        answers: "Which hidden regime is the shop in — quiet, normal or busy — how long do regimes last, and what is likely tomorrow?",
        never: "",
        any_gate: false,
    },
    ModelEntry {
        id: "gbdt",
        name: "Gradient-boosted decision trees",
        covers: &["Gradient Boosted Decision Trees (XGBoost, LightGBM, CatBoost)"],
        reads: "Each customer's history as of past dates (recency, frequency, spend, gaps), labelled by whether they bought in the next 30 days",
        answers: "Which customers will buy in the next 30 days? Trained on the past, tested on later dates it never saw.",
        never: "",
        any_gate: false,
    },
    ModelEntry {
        id: "rl",
        name: "Reinforcement learning (Q-learning stock policy)",
        covers: &["Deep Reinforcement Learning (PPO, DQN)"],
        reads: "Each top product's weekly sales, as a simulator of demand",
        answers: "How much of each product should be ordered at each stock level to balance holding cost against lost sales? Learned by trial in a simulator, checked against the textbook base-stock rule.",
        never: "",
        any_gate: false,
    },
    ModelEntry {
        id: "lstm",
        name: "LSTM network",
        covers: &["Transformers & Long Short-Term Memory Networks (LSTM)"],
        reads: "Daily sales (₹) and weekday, trained on the difference from a week before",
        answers: "Does a recurrent network trained from scratch beat repeating last week on the held-out month?",
        never: "",
        any_gate: false,
    },
    ModelEntry {
        id: "transformer",
        name: "Transformer (self-attention)",
        covers: &["Transformers & Long Short-Term Memory Networks (LSTM)"],
        reads: "Daily sales (₹) in 14-day windows, with learned position embeddings and scaled dot-product attention",
        answers: "Does self-attention over recent days beat repeating last week on the held-out month?",
        never: "",
        any_gate: false,
    },
    ModelEntry {
        id: "coint",
        name: "Cointegration and vector error correction (VECM)",
        covers: &["Cointegration & Vector Error Correction Models (VECM)"],
        reads: "Weekly grams sold by product group (up to the 5 busiest groups)",
        answers: "Which groups move together in the long run, and when a gap opens, which group leads and which catches up?",
        never: "",
        any_gate: false,
    },
    ModelEntry {
        id: "pca",
        name: "Principal component analysis",
        covers: &["Principal Component Analysis (PCA)"],
        reads: "Weekly grams sold of the top 15 products",
        answers: "How many independent forces drive product sales, and which products move together?",
        never: "",
        any_gate: false,
    },
    ModelEntry {
        id: "hrp",
        name: "Hierarchical risk parity",
        covers: &["Black-Litterman & Hierarchical Risk Parity (HRP)"],
        reads: "Weekly grams sold by product group (relative to each group's average)",
        answers: "How should a stock budget be split across groups so that no one cluster of similar-moving groups carries the demand risk?",
        never: "",
        any_gate: false,
    },
    ModelEntry {
        id: "black_litterman",
        name: "Black–Litterman stock mix",
        covers: &["Black-Litterman & Hierarchical Risk Parity (HRP)"],
        reads: "Stock on hand by group (the prior) and the last quarter's sales mix (the views), trusted by each group's weeks of evidence",
        answers: "What stock mix blends what you hold with what sells, trusting the sales view as far as its weeks of evidence allow?",
        never: "",
        any_gate: false,
    },
    ModelEntry {
        id: "kelly",
        name: "Kelly criterion (metal versus cash)",
        covers: &["Kelly Criterion"],
        reads: "Fine-rate drift and volatility against a 6.5% cash yield",
        answers: "How much spare capital would optimal log growth put into holding metal rather than cash?",
        never: "",
        any_gate: false,
    },
    ModelEntry {
        id: "mcmc",
        name: "Markov chain Monte Carlo (Metropolis–Hastings)",
        covers: &["Markov Chain Monte Carlo (MCMC) / Metropolis-Hastings"],
        reads: "Days from each credit bill to its payment (counter sales paid the same day left out); open bills count as still waiting (censored)",
        answers: "How long do customers take to pay, how sure is that, and what will the open bills bring in over the next 30 days?",
        never: "",
        any_gate: false,
    },
    ModelEntry {
        id: "bayes",
        name: "Bayesian inference (Gamma–Poisson)",
        covers: &["Bayesian Inference & Variational Bayes"],
        reads: "Sale bills a day, by weekday",
        answers: "How many bills a day, honestly uncertain while the books are young, which weekday is truly busiest, and what will the next week bring?",
        never: "",
        any_gate: false,
    },
    ModelEntry {
        id: "vb",
        name: "Variational Bayes (Gaussian mixture of customers)",
        covers: &["Bayesian Inference & Variational Bayes"],
        reads: "Each customer's total spend, number of bills and days since the last",
        answers: "How many natural customer segments do the books support — learned, not chosen — and what does each look like?",
        never: "",
        any_gate: false,
    },
    ModelEntry {
        id: "gp",
        name: "Gaussian process",
        covers: &["Gaussian Processes"],
        reads: "Fine-rate readings on the days a bill or fine cut had one (irregular), or weekly sales",
        answers: "What is the fine rate today and next week between sparse readings, with error bars that widen where data is thin?",
        never: "",
        any_gate: true,
    },
    ModelEntry {
        id: "lyapunov",
        name: "Dynamical systems (largest Lyapunov exponent)",
        covers: &["Dynamical Systems & Chaos Theory (Lyapunov Exponents)"],
        reads: "Daily sales (₹), delay-embedded in 5 dimensions",
        answers: "Are sales sensitive and chaotic (forecasts decay fast), or just noise around a pattern? Checked against shuffled copies.",
        never: "",
        any_gate: false,
    },
    ModelEntry {
        id: "tda",
        name: "Topological data analysis (persistent homology)",
        covers: &["Topological Data Analysis (TDA) & Persistent Homology"],
        reads: "Customers as points (spend, bills, recency); daily sales as a sliding-window point cloud",
        answers: "How many well-separated customer clusters are there (H0), and does the sales pattern trace a loop, the shape of a repeating cycle (H1)?",
        never: "",
        any_gate: true,
    },
    ModelEntry {
        id: "wasserstein",
        name: "Optimal transport (Wasserstein distance)",
        covers: &["Optimal Transport & Wasserstein Metrics"],
        reads: "Stock weights across touches versus the last 90 days sold; last month's bill amounts versus the three before",
        answers: "What minimum touch-weight shift turns what sits in stock into what sells, and how has the bill-size shape moved?",
        never: "",
        any_gate: true,
    },
    ModelEntry {
        id: "berlekamp_massey",
        name: "Berlekamp–Massey (linear complexity)",
        covers: &["Berlekamp-Massey Algorithm"],
        reads: "Each product's weekly sold / not-sold pattern, as bits",
        answers: "Which products sell on a regular rhythm (short linear feedback register) rather than at random, and will they sell next week?",
        never: "",
        any_gate: false,
    },
    ModelEntry {
        id: "subset_sum",
        name: "Payment matching (exact subset-sum search)",
        covers: &["Groebner Basis & SAT Solvers"],
        reads: "Payments received without a bill named, against that customer's open invoices",
        answers: "Which open invoices does each unlinked payment exactly pay? A satisfiability question solved by exhaustive meet-in-the-middle search.",
        never: "",
        any_gate: false,
    },
    ModelEntry {
        id: "groebner",
        name: "Gröbner bases",
        covers: &["Groebner Basis & SAT Solvers"],
        reads: "",
        answers: "",
        never: "Gröbner bases solve systems of polynomial equations. Every relation in the books is linear and solved directly (fine = net weight × (touch + wastage); amount = weight × rate + labour), so there is no polynomial system to solve. The SAT side of this item is the payment matching above.",
        any_gate: false,
    },
    ModelEntry {
        id: "cryptanalysis",
        name: "Differential and linear cryptanalysis",
        covers: &["Differential & Linear Cryptanalysis"],
        reads: "",
        answers: "",
        never: "These attack block ciphers by tracing how input differences or linear masks pass through rounds. Nothing in the books is ciphertext under an unknown key, so there is nothing for them to attack; the app's own security (passwords, sessions, TLS) is not something to break.",
        any_gate: false,
    },
    ModelEntry {
        id: "lattice",
        name: "Lattice reduction (LLL, BKZ)",
        covers: &["Lattice Reduction Algorithms (LLL / BKZ)"],
        reads: "",
        answers: "",
        never: "LLL and BKZ find short vectors in integer lattices, used for integer relations and low-density subset sums. Payment matching is the one subset-sum in the books, and at book sizes (30 open invoices a payment at most) the exact meet-in-the-middle search above finds every answer that LLL could only approximate.",
        any_gate: false,
    },
    ModelEntry {
        id: "factoring",
        name: "Pollard's rho and Shor's algorithm",
        covers: &["Pollard's Rho & Shor's Algorithm"],
        reads: "",
        answers: "",
        never: "Both factor integers or take discrete logarithms (Shor's needs a quantum computer). No number in the books has factors that mean anything: amounts, weights and codes are measurements and labels, not products of secret primes.",
        any_gate: false,
    },
];

pub fn build_intel_report(book: &AiBook, slot: &str, today: &str, cached: bool) -> IntelReport {
    let t0 = Instant::now();
    let unit = book.company.unit_for(&book.metal);
    let d = build_intel_data(book, &unit);
    let profile = d.profile();

    let mut counts = IntelCounts::default();
    let mut models = Vec::with_capacity(SPECS.len());
    for spec in SPECS {
        let mut m = IntelModel {
            id: spec.id.to_string(),
            name: spec.name.to_string(),
            covers: spec.covers.iter().map(|s| s.to_string()).collect(),
            reads: spec.reads.to_string(),
            answers: spec.answers.to_string(),
            ..Default::default()
        };
        if !spec.never.is_empty() {
            m.status = "never".into();
            m.summary = spec.never.into();
            counts.never += 1;
            models.push(m);
            continue;
        }
        let mt = Instant::now();
        let (needs, res) = eval_model(&d, spec);
        let (ok, missing, prog) = open_gate(&needs, spec.any_gate);
        m.progress = prog;
        if !ok {
            m.status = "waiting".into();
            m.need = missing;
            counts.waiting += 1;
            models.push(m);
            continue;
        }
        match res {
            Ok((summary, facts, val)) => {
                m.status = "active".into();
                m.summary = summary;
                m.facts = facts;
                m.result = Some(val);
                counts.active += 1;
            }
            Err(e) => {
                m.status = "failed".into();
                m.summary = e;
                counts.failed += 1;
            }
        }
        m.ms = mt.elapsed().as_millis() as i64;
        models.push(m);
    }

    IntelReport {
        metal: book.metal.clone(),
        today: today.to_string(),
        version: slot.to_string(),
        computed_at: Utc::now(),
        ms: t0.elapsed().as_millis() as i64,
        cached,
        profile,
        counts,
        models,
    }
}
