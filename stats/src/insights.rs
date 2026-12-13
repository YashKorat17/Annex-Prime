use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use chrono::{Datelike, NaiveDate, TimeZone, Utc};
use serde::Serialize;

use crate::algorithms::aimath::{
    croston, demand_class, fit_bgnbd, fit_gamma_gamma, forecast_ensemble, mann_kendall,
    mean_slice, median, no_sale_chance, ses_level, sum_slice, sum_spread, tsb, ModelScore,
    TrendTest,
};
use crate::algorithms::quant::base::{clamp, quantile, round_to, var};
use crate::auth::decode_company_bson;
use crate::book::{
    day_number, day_string, first_nonzero, ist_zone, measure_of, own_charge, rate_basis,
    rate_milli_of, retail_rate, sale_sign, work_charge, AiBook, SELF_CUSTOMER,
};
use crate::docdb::DocDb;
use crate::intel::{
    build_intel_data, EngineBrief, LearnedRule, PayInsight, Rhythm,
};
use crate::models::{
    AiCalibration, AiStatisticsReport, Company, DemandInput, ForecastInput, Line, PersistInsightsRequest,
    PersistReorderRequest, RangeInput, DayInput, Record, ReorderItemInput,
};
use crate::patterns::{ahead, find_patterns, multiplier, pattern_book, Multiplier, Pattern, StoredPattern};
use crate::stats::{
    clamp_float, evaluate_past_predictions, persist_ai_insights, persist_reorder_predictions,
};

const Z80: f64 = 1.2816;

const WEEKDAY_NAMES: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

fn weekday_of_day(n: i32) -> usize {
    (((n + 3) % 7 + 7) % 7) as usize
}

fn day_time(n: i32) -> chrono::DateTime<Utc> {
    Utc.timestamp_opt(n as i64 * 86400, 0)
        .single()
        .unwrap_or_else(Utc::now)
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiDay {
    pub date: String,
    pub value: f64,
    #[serde(default, skip_serializing_if = "crate::models::is_zero_f64")]
    pub low: f64,
    #[serde(default, skip_serializing_if = "crate::models::is_zero_f64")]
    pub high: f64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiRange {
    pub value: f64,
    pub low: f64,
    pub high: f64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiMonth {
    pub month: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actual: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub forecast: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub low: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub high: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SalesForecast {
    pub ready: bool,
    pub early: bool,
    pub festival: bool,
    pub method: String,
    pub days: Vec<AiDay>,
    pub history: Vec<AiDay>,
    pub next7: AiRange,
    pub next30: AiRange,
    pub next90: AiRange,
    pub last30: f64,
    pub change: Option<f64>,
    pub accuracy: Option<f64>,
    pub weekday: Vec<f64>,
    pub months: Vec<AiMonth>,
    pub models: Vec<ModelScore>,
    pub trend: TrendTest,
    pub trend_share: f64,
    #[serde(skip)]
    pub patterns: Vec<Pattern>,
    #[serde(skip)]
    pub mult: Option<Multiplier>,
}

impl Default for SalesForecast {
    fn default() -> Self {
        Self {
            ready: false,
            early: false,
            festival: false,
            method: String::new(),
            days: Vec::new(),
            history: Vec::new(),
            next7: AiRange::default(),
            next30: AiRange::default(),
            next90: AiRange::default(),
            last30: 0.0,
            change: None,
            accuracy: None,
            weekday: vec![0.0; 7],
            months: Vec::new(),
            models: Vec::new(),
            trend: TrendTest {
                tau: 0.0,
                p: 1.0,
                slope: 0.0,
            },
            trend_share: 0.0,
            patterns: Vec::new(),
            mult: None,
        }
    }
}

fn change_on(next30: f64, last30: f64, n: usize) -> Option<f64> {
    let before = last30 / (n.clamp(1, 30) as f64) * 30.0;
    if before <= 0.0 {
        None
    } else {
        Some((next30 - before) / before)
    }
}

fn month_key_offset(base_year: i32, base_month: u32, offset: i32) -> (String, NaiveDate) {
    let total = base_year * 12 + (base_month as i32 - 1) + offset;
    let y = total.div_euclid(12);
    let m = (total.rem_euclid(12) + 1) as u32;
    let nd = NaiveDate::from_ymd_opt(y, m, 1).unwrap_or_else(|| NaiveDate::from_ymd_opt(1970, 1, 1).unwrap());
    (format!("{y:04}-{m:02}"), nd)
}

fn date_to_day_num(nd: NaiveDate) -> i32 {
    let epoch = NaiveDate::from_ymd_opt(1970, 1, 1).unwrap();
    (nd - epoch).num_days() as i32
}

fn early_forecast(
    out: &mut SalesForecast,
    today: i32,
    y: &[f64],
    base_y: i32,
    base_m: u32,
    actual_by: &HashMap<String, f64>,
    today_so_far: f64,
) {
    let n = y.len();
    let level = mean_slice(y).max(0.0);
    let sigma = if n > 1 { var(y).sqrt() } else { level };
    let (_, next4_first) = month_key_offset(base_y, base_m, 4);
    let last_day = date_to_day_num(next4_first);

    let mut forecast_by: HashMap<String, f64> = HashMap::new();
    let mut count_by: HashMap<String, usize> = HashMap::new();
    for h in 1..=(last_day - today).max(0) {
        let date = day_string(today + h - 1);
        out.days.push(AiDay {
            date: date.clone(),
            value: level,
            low: (level - Z80 * sigma).max(0.0),
            high: level + Z80 * sigma,
        });
        let mkey = date[..7].to_string();
        if h == 1 {
            *forecast_by.entry(mkey.clone()).or_insert(0.0) += (level - today_so_far).max(0.0);
        } else {
            *forecast_by.entry(mkey.clone()).or_insert(0.0) += level;
        }
        *count_by.entry(mkey).or_insert(0) += 1;
    }

    let total = |k: usize| -> AiRange {
        let k = k.min(out.days.len());
        let v = level * (k as f64);
        let spread = Z80 * sigma * (k as f64).sqrt();
        AiRange {
            value: v,
            low: (v - spread).max(0.0),
            high: v + spread,
        }
    };
    out.ready = true;
    out.early = true;
    out.next7 = total(7);
    out.next30 = total(30);
    out.next90 = total(90);
    out.change = change_on(out.next30.value, out.last30, n);

    for k in -12..=3 {
        let (key, _) = month_key_offset(base_y, base_m, k);
        let mut row = AiMonth {
            month: key.clone(),
            actual: if k <= 0 {
                Some(*actual_by.get(&key).unwrap_or(&0.0))
            } else {
                None
            },
            forecast: None,
            low: None,
            high: None,
        };
        if let Some(&f) = forecast_by.get(&key) {
            let sold = row.actual.unwrap_or(0.0);
            let cnt = *count_by.get(&key).unwrap_or(&1) as f64;
            let spread = Z80 * sigma * cnt.sqrt();
            row.forecast = Some(sold + f);
            row.low = Some((sold + f - spread).max(sold));
            row.high = Some(sold + f + spread);
        }
        out.months.push(row);
    }

    let sfx = if n == 1 { "" } else { "s" };
    out.method = format!(
        "Early estimate: your average day over the {n} day{sfx} since your first bill. The forecasting models take over after 14 days of sales."
    );
}

pub fn forecast_series(
    today: i32,
    by_day: &HashMap<i32, f64>,
    first: i32,
    today_so_far: f64,
) -> SalesForecast {
    let end = today - 1;
    let t0 = day_time(today);
    let base_y = t0.year();
    let base_m = t0.month();
    let (this_month, _) = month_key_offset(base_y, base_m, 0);

    let mut out = SalesForecast::default();
    let mut actual_by: HashMap<String, f64> = HashMap::new();
    actual_by.insert(this_month, today_so_far);

    let mut y = Vec::new();
    let mut from = end;
    if first > 0 {
        from = first.max(end - 729);
        if end >= from {
            let len = (end - from + 1) as usize;
            y.resize(len, 0.0);
            for (i, v) in y.iter_mut().enumerate() {
                let d = from + i as i32;
                let val = *by_day.get(&d).unwrap_or(&0.0);
                *v = val;
                let ds = day_string(d);
                *actual_by.entry(ds[..7].to_string()).or_insert(0.0) += val;
            }
        }
    }

    let n = y.len();
    for (i, &val) in y.iter().enumerate().skip(n.saturating_sub(182)) {
        out.history.push(AiDay {
            date: day_string(from + i as i32),
            value: val,
            low: 0.0,
            high: 0.0,
        });
    }
    let mut seen = [0.0f64; 7];
    for (i, &val) in y.iter().enumerate().skip(n.saturating_sub(182)) {
        let w = weekday_of_day(from + i as i32);
        out.weekday[w] += val;
        seen[w] += 1.0;
    }
    for w in 0..7 {
        if seen[w] > 0.0 {
            out.weekday[w] /= seen[w];
        }
    }
    out.last30 = sum_slice(&y[n.saturating_sub(30)..]);
    if n >= 28 {
        let mut weeks = Vec::with_capacity(26);
        let mut i = n - (n.min(182) / 7) * 7;
        while i + 7 <= n {
            weeks.push(sum_slice(&y[i..i + 7]));
            i += 7;
        }
        out.trend = mann_kendall(&weeks);
        let avg = mean_slice(&weeks);
        if avg > 0.0 {
            out.trend_share = out.trend.slope / avg;
        }
    }

    if !y.iter().any(|&v| v != 0.0) {
        for k in -12..=0 {
            let (key, _) = month_key_offset(base_y, base_m, k);
            out.months.push(AiMonth {
                month: key.clone(),
                actual: Some(*actual_by.get(&key).unwrap_or(&0.0)),
                forecast: None,
                low: None,
                high: None,
            });
        }
        return out;
    }

    out.patterns = find_patterns(&y, from);
    out.mult = multiplier(&out.patterns);

    if n < 14 {
        early_forecast(&mut out, today, &y, base_y, base_m, &actual_by, today_so_far);
        return out;
    }

    let (_, next4_first) = month_key_offset(base_y, base_m, 4);
    let last_day = date_to_day_num(next4_first);
    let horizon = (last_day - today).max(1) as usize;

    let from_dt = day_time(from);
    let w0 = weekday_of_day(from);
    let doy0 = (from_dt.ordinal0()) as usize;
    let mult_ref = out.mult.as_ref();
    let ens = forecast_ensemble(&y, w0, doy0, horizon, |i| {
        mult_ref.map(|m| m.factor(from + i as i32)).unwrap_or(1.0)
    });

    let mut forecast_by: HashMap<String, f64> = HashMap::new();
    let mut count_by: HashMap<String, usize> = HashMap::new();
    let mut factor_by: HashMap<String, f64> = HashMap::new();
    for h in 1..=horizon {
        let f = mult_ref
            .map(|m| m.factor(from + (n + h - 1) as i32))
            .unwrap_or(1.0);
        let mut v = (ens.path[h - 1] * f).max(0.0);
        let spread = Z80 * ens.sigma * f;
        let date = day_string(today + h as i32 - 1);
        out.days.push(AiDay {
            date: date.clone(),
            value: v,
            low: (v - spread).max(0.0),
            high: v + spread,
        });
        if h == 1 {
            v = (v - today_so_far).max(0.0);
        }
        let mkey = date[..7].to_string();
        *forecast_by.entry(mkey.clone()).or_insert(0.0) += v;
        *count_by.entry(mkey.clone()).or_insert(0) += 1;
        *factor_by.entry(mkey).or_insert(0.0) += f;
    }

    let total_range = |k: usize| -> AiRange {
        let k = k.min(out.days.len());
        let mut v = 0.0;
        for d in &out.days[..k] {
            v += d.value;
        }
        let mut fs = 0.0;
        for h in 1..=k {
            fs += mult_ref
                .map(|m| m.factor(from + (n + h - 1) as i32))
                .unwrap_or(1.0);
        }
        let spread = Z80 * sum_spread(ens.sigma, ens.rho, k) * fs / (k as f64).max(1.0);
        AiRange {
            value: v,
            low: (v - spread).max(0.0),
            high: v + spread,
        }
    };

    out.ready = true;
    out.festival = out.mult.is_some();
    out.accuracy = ens.accuracy;
    out.models = ens.models;
    out.next7 = total_range(7);
    out.next30 = total_range(30);
    out.next90 = total_range(90);
    out.change = change_on(out.next30.value, out.last30, n);

    for k in -12..=3 {
        let (key, _) = month_key_offset(base_y, base_m, k);
        let mut row = AiMonth {
            month: key.clone(),
            actual: if k <= 0 {
                Some(*actual_by.get(&key).unwrap_or(&0.0))
            } else {
                None
            },
            forecast: None,
            low: None,
            high: None,
        };
        if let Some(&f) = forecast_by.get(&key) {
            let cnt = *count_by.get(&key).unwrap_or(&1);
            let f_sum = *factor_by.get(&key).unwrap_or(&(cnt as f64));
            let mf = f_sum / (cnt as f64).max(1.0);
            let spread = Z80 * sum_spread(ens.sigma, ens.rho, cnt) * mf;
            let sold = row.actual.unwrap_or(0.0);
            let v = sold + f;
            row.forecast = Some(v);
            row.low = Some((v - spread).max(sold));
            row.high = Some(v + spread);
        }
        out.months.push(row);
    }

    let parts: Vec<String> = out
        .models
        .iter()
        .map(|m| format!("{} {}%", m.name, (m.weight * 100.0).round() as i64))
        .collect();
    out.method = format!("Ensemble of {}", parts.join(", "));
    let used: Vec<String> = out
        .patterns
        .iter()
        .filter(|p| p.used())
        .map(|p| p.title.to_lowercase())
        .collect();
    if !used.is_empty() {
        out.method.push_str(", with the checked patterns: ");
        out.method.push_str(&used.join(", "));
    }
    out
}

fn calibration_for(cal: &HashMap<String, AiCalibration>, kind: &str, measure: &str) -> AiCalibration {
    if !measure.is_empty() {
        if let Some(c) = cal.get(&format!("{kind}:{measure}")) {
            return *c;
        }
    }
    cal.get(kind).copied().unwrap_or_default()
}

fn apply_forecast_calibration(f: &mut SalesForecast, c: AiCalibration) -> SalesForecast {
    let raw = f.clone();
    if !f.ready || (c.bias == 1.0 && c.scale == 1.0) {
        return raw;
    }
    let scale_range = |r: &mut AiRange| {
        let mid = (r.value * c.bias).max(0.0);
        let half_low = ((r.value - r.low) * c.scale).max(0.0);
        let half_high = ((r.high - r.value) * c.scale).max(0.0);
        r.value = mid;
        r.low = (mid - half_low).max(0.0);
        r.high = mid + half_high;
    };
    scale_range(&mut f.next7);
    scale_range(&mut f.next30);
    scale_range(&mut f.next90);
    if f.last30 > 0.0 {
        f.change = change_on(f.next30.value, f.last30, f.history.len());
    }
    for d in &mut f.days {
        let v = (d.value * c.bias).max(0.0);
        let hl = ((d.value - d.low) * c.scale).max(0.0);
        let hh = ((d.high - d.value) * c.scale).max(0.0);
        d.value = v;
        if d.low > 0.0 || d.high > 0.0 {
            d.low = (v - hl).max(0.0);
            d.high = v + hh;
        }
    }
    for m in &mut f.months {
        let Some(orig_forecast) = m.forecast else {
            continue;
        };
        let sold = m.actual.unwrap_or(0.0);
        let rem = (orig_forecast - sold).max(0.0);
        let cal_forecast = sold + rem * c.bias;
        m.forecast = Some(cal_forecast);
        if let (Some(lo), Some(hi)) = (m.low, m.high) {
            let half_low = ((orig_forecast - lo) * c.scale).max(0.0);
            let half_high = ((hi - orig_forecast) * c.scale).max(0.0);
            m.low = Some((cal_forecast - half_low).max(sold));
            m.high = Some(cal_forecast + half_high);
        }
    }
    raw
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductDemand {
    pub id: String,
    pub name: String,
    pub code: String,
    pub group: String,
    pub stock: i64,
    pub per_day: f64,
    pub next30: f64,
    pub prob7: f64,
    pub prob30: f64,
    pub next_in: Option<i32>,
    pub last_sold: String,
    pub sales: usize,
    pub trend: String,
    pub trend_p: f64,
    pub slope: f64,
    pub class: String,
    pub method: String,
    pub adi: f64,
    pub cv2: f64,
    pub sigma: f64,
    pub cover: Option<f64>,
    pub sold30: f64,
    pub sold90: f64,
    pub sold365: f64,
    pub returned: f64,
    pub committed: i64,
    pub on_order: i64,
    pub waiting: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rhythm: Option<Rhythm>,
    #[serde(skip)]
    pub trend_on: bool,
}

impl ProductDemand {
    pub fn at(&self, t: i32) -> f64 {
        if !self.trend_on {
            self.per_day
        } else {
            (self.per_day + self.slope / 49.0 * (t as f64)).max(0.0)
        }
    }

    pub fn lasting(&self, stock: f64) -> Option<f64> {
        if self.per_day <= 0.0 && !self.trend_on {
            return None;
        }
        let mut left = stock;
        for t in 1..=3650 {
            let u = self.at(t);
            if u >= left {
                return Some((t - 1) as f64 + left / u.max(1e-9));
            }
            left -= u;
        }
        None
    }

    pub fn scale(&mut self, f: f64) {
        let f = f.max(0.0);
        self.per_day *= f;
        self.next30 *= f;
        self.slope *= f;
        if self.cover.is_some() || self.per_day > 0.0 {
            self.cover = self.lasting((self.stock - self.committed) as f64);
        }
    }
}

fn open_order(r: &Record) -> bool {
    r.converted_id.is_empty() && matches!(r.status.as_str(), "open" | "in_progress" | "ready")
}

fn stock_of(p: &Record) -> i64 {
    p.stocks.iter().map(|s| s.weight_mg).sum()
}

pub fn compute_demand(b: &AiBook, season: f64) -> Vec<ProductDemand> {
    let year_ago = b.today - 364;
    let start = b.data_start();
    let mut sold: HashMap<String, HashMap<i32, f64>> = HashMap::new();
    let mut returned: HashMap<String, f64> = HashMap::new();
    let mut sale_days: HashMap<String, HashSet<i32>> = HashMap::new();
    let mut lines: HashMap<String, usize> = HashMap::new();
    let mut last: HashMap<String, String> = HashMap::new();
    let mut first_sale: HashMap<String, i32> = HashMap::new();

    for r in &b.bills {
        let s = sale_sign(r);
        let Some(d) = day_number(&r.date) else {
            continue;
        };
        if s == 0.0 || d < year_ago || d > b.today {
            continue;
        }
        for l in &r.lines {
            if l.product_id.is_empty() {
                continue;
            }
            let net = l.net_mg() as f64;
            *sold
                .entry(l.product_id.clone())
                .or_default()
                .entry(d)
                .or_insert(0.0) += s * net;
            if s > 0.0 {
                *lines.entry(l.product_id.clone()).or_insert(0) += 1;
                sale_days
                    .entry(l.product_id.clone())
                    .or_default()
                    .insert(d);
                let cur_last = last.entry(l.product_id.clone()).or_default();
                if r.date > *cur_last {
                    *cur_last = r.date.clone();
                }
                first_sale
                    .entry(l.product_id.clone())
                    .and_modify(|f| {
                        if d < *f {
                            *f = d;
                        }
                    })
                    .or_insert(d);
            } else {
                *returned.entry(l.product_id.clone()).or_insert(0.0) += net;
            }
        }
    }

    let mut committed: HashMap<String, i64> = HashMap::new();
    let mut on_order: HashMap<String, i64> = HashMap::new();
    for o in &b.orders {
        if !open_order(o) {
            continue;
        }
        for l in &o.lines {
            if o.type_field == "purchase" {
                *on_order.entry(l.product_id.clone()).or_insert(0) += l.net_mg();
            } else {
                *committed.entry(l.product_id.clone()).or_insert(0) += l.net_mg();
            }
        }
    }

    let mut out = Vec::with_capacity(b.products.len());
    for p in &b.products {
        let mut d = ProductDemand {
            id: p.id.clone(),
            name: p.name.clone(),
            code: p.code.clone(),
            group: b.group_of.get(&p.id).cloned().unwrap_or_default(),
            stock: stock_of(p),
            committed: *committed.get(&p.id).unwrap_or(&0),
            on_order: *on_order.get(&p.id).unwrap_or(&0),
            waiting: 0,
            returned: *returned.get(&p.id).unwrap_or(&0.0),
            last_sold: last.get(&p.id).cloned().unwrap_or_default(),
            sales: *lines.get(&p.id).unwrap_or(&0),
            trend_p: 1.0,
            ..Default::default()
        };
        let Some(days) = sold.get(&p.id) else {
            out.push(d);
            continue;
        };
        let within = |nd: i32| -> f64 {
            days.iter()
                .filter(|(&day, _)| day > b.today - nd)
                .map(|(_, &v)| v.max(0.0))
                .sum()
        };
        d.sold30 = within(30);
        d.sold90 = within(90);
        d.sold365 = within(365);

        let mut from = year_ago.max(start);
        if let Some(&f) = first_sale.get(&p.id) {
            let mut began = f;
            if let Some(ref ca) = p.created_at {
                let c_str = ca.with_timezone(&ist_zone()).format("%Y-%m-%d").to_string();
                if let Some(c) = day_number(&c_str) {
                    if c < began {
                        began = c;
                    }
                }
            }
            from = from.max(began);
        }
        let end = if days.get(&b.today).copied().unwrap_or(0.0) > 0.0 {
            b.today
        } else {
            b.today - 1
        };
        if end < from {
            out.push(d);
            continue;
        }
        let len = (end - from + 1) as usize;
        let mut y = vec![0.0; len];
        for (i, v) in y.iter_mut().enumerate() {
            *v = days.get(&(from + i as i32)).copied().unwrap_or(0.0).max(0.0);
        }
        if !y.iter().any(|&v| v > 0.0) {
            out.push(d);
            continue;
        }
        let n = y.len();
        let (cls, adi, cv2) = demand_class(&y);
        d.class = cls.to_string();
        d.adi = adi;
        d.cv2 = cv2;

        let mut since = 0usize;
        for &v in y.iter().rev() {
            if v == 0.0 {
                since += 1;
            } else {
                break;
            }
        }
        let mut alive = 1.0;
        match cls {
            "smooth" | "erratic" => {
                d.method = "Exponential smoothing".to_string();
                d.per_day = ses_level(&y);
            }
            "intermittent" => {
                let (rate, interval, gap, _) = croston(&y, 0.15);
                d.method = "Croston (SBA)".to_string();
                if (gap as f64) > 2.0 * interval && interval > 0.0 {
                    alive = (-((gap as f64) - 2.0 * interval) / interval).exp();
                }
                d.per_day = rate * alive;
            }
            "lumpy" => {
                d.method = "Teunter-Syntetos-Babai".to_string();
                d.per_day = tsb(&y, 0.1, 0.1);
            }
            _ => {}
        }
        if n < 28 {
            d.method.push_str(&format!(", from {n} days of sales"));
        }
        d.per_day *= season;

        let mut weeks = Vec::with_capacity(26);
        let mut wi = n - (n / 7).min(26) * 7;
        while wi + 7 <= n {
            weeks.push(sum_slice(&y[wi..wi + 7]));
            wi += 7;
        }
        let t = mann_kendall(&weeks);
        d.trend_p = t.p;
        d.slope = t.slope;
        if d.sales < 3 {
            // blank
        } else if from - start >= 30 && n <= 30 && d.sold30 > 0.0 {
            d.trend = "new".to_string();
        } else if weeks.len() < 4 {
            // blank
        } else if t.p < 0.1 && t.slope > 0.0 {
            d.trend = "rising".to_string();
            d.trend_on = true;
        } else if t.p < 0.1 && t.slope < 0.0 {
            d.trend = "falling".to_string();
            d.trend_on = true;
        } else {
            d.trend = "steady".to_string();
        }

        for i in 1..=30 {
            d.next30 += d.at(i);
        }

        let wcnt = (((b.today - from + 1 + 6) / 7).max(1) as usize).min(52);
        let mut counts = vec![0.0; wcnt];
        if let Some(sdays) = sale_days.get(&p.id) {
            for &day in sdays {
                let w = ((b.today - day) / 7) as usize;
                if w < wcnt {
                    counts[wcnt - 1 - w] += 1.0;
                }
            }
        }
        let mut scale = alive * season;
        if d.per_day > 0.0 {
            scale *= d.next30 / (d.per_day * 30.0);
        }
        d.prob7 = 1.0 - no_sale_chance(&counts, scale, 1.0);
        d.prob30 = 1.0 - no_sale_chance(&counts, scale, 30.0 / 7.0);
        if alive >= 0.05 && d.adi > 0.0 {
            let nxt = (d.adi.round() as i32 - since as i32).max(0);
            d.next_in = Some(nxt);
        }
        d.sigma = var(&y[n.saturating_sub(90)..]).sqrt();
        d.cover = d.lasting((d.stock - d.committed) as f64);
        out.push(d);
    }

    out.sort_by(|a, b| {
        b.prob7
            .total_cmp(&a.prob7)
            .then_with(|| b.next30.total_cmp(&a.next30))
            .then_with(|| a.name.cmp(&b.name))
    });
    out
}

// `mv` serializes as "move" to match frontend expectations.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupDemandWire {
    pub group: String,
    pub next30: f64,
    pub stock: i64,
    pub products: usize,
    pub rising: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hold: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<f64>,
    #[serde(rename = "move", skip_serializing_if = "Option::is_none")]
    pub mv: Option<f64>,
}

pub fn groups_of(list: &[ProductDemand]) -> Vec<GroupDemandWire> {
    let mut by: HashMap<String, GroupDemandWire> = HashMap::new();
    for d in list {
        if d.per_day <= 0.0 {
            continue;
        }
        let g = if d.group.is_empty() {
            "No group".to_string()
        } else {
            d.group.clone()
        };
        let row = by.entry(g.clone()).or_insert_with(|| GroupDemandWire {
            group: g,
            ..Default::default()
        });
        row.next30 += d.next30;
        row.stock += d.stock;
        row.products += 1;
        if d.trend == "rising" || d.trend == "new" {
            row.rising += 1;
        }
    }
    let mut out: Vec<GroupDemandWire> = by.into_values().collect();
    out.sort_by(|a, b| b.next30.total_cmp(&a.next30));
    out
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomerMeasure {
    pub spend: f64,
    pub avg_bill: f64,
    pub value12: f64,
    pub m: i32,
    pub segment: String,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomerInsight {
    pub key: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub id: String,
    pub name: String,
    pub phone: String,
    pub visits: usize,
    pub first: String,
    pub last: String,
    pub recency: i32,
    pub gap: Option<f64>,
    pub next_date: String,
    pub due: String,
    pub alive: f64,
    pub churn: f64,
    pub expected12: f64,
    pub r: i32,
    pub f: i32,
    pub amount: CustomerMeasure,
    pub fine: CustomerMeasure,
    pub weight: f64,
    pub groups: Vec<String>,
    pub weekday: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub buy30: Option<f64>,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductPair {
    pub a: String,
    pub b: String,
    pub bills: usize,
    pub lift: f64,
    pub confidence: f64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomerReport {
    pub list: Vec<CustomerInsight>,
    pub total: usize,
    pub repeat_rate: f64,
    pub median_gap: Option<f64>,
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    pub total_value12: HashMap<String, f64>,
    pub count: HashMap<String, HashMap<String, usize>>,
    pub pairs: Vec<ProductPair>,
    pub baskets: usize,
    pub model: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub buy_auc: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pay: Option<PayInsight>,
    #[serde(skip)]
    pub raw_value12: f64,
}

fn fifths_scores(values: &[f64], low: bool) -> impl Fn(f64) -> i32 + '_ {
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    move |v: f64| -> i32 {
        if sorted.len() < 5 {
            return 3;
        }
        let lo = sorted.partition_point(|&x| x < v);
        let mut hi = lo;
        while hi < sorted.len() && (sorted[hi] - v).abs() == 0.0 {
            hi += 1;
        }
        let mid = if hi > lo { (lo + hi - 1) / 2 } else { lo.min(sorted.len() - 1) };
        let s = (1 + (mid * 5) / sorted.len()).min(5) as i32;
        if low {
            6 - s
        } else {
            s
        }
    }
}

fn segment_of(r: i32, f: i32, m: i32, visits: usize) -> String {
    if visits == 1 {
        return match r {
            4.. => "new",
            2..=3 => "oneTime",
            _ => "lost",
        }
        .to_string();
    }
    if r >= 4 && f >= 4 && m >= 4 {
        "champions"
    } else if r <= 2 && f >= 4 && m >= 4 {
        "cantLose"
    } else if r <= 2 && f >= 3 {
        "atRisk"
    } else if f >= 4 || (f >= 3 && r >= 3) {
        "loyal"
    } else if r >= 4 {
        "promising"
    } else if r == 3 {
        "attention"
    } else {
        "hibernating"
    }
    .to_string()
}

pub fn compute_customer_report(b: &AiBook, max_rows: usize) -> CustomerReport {
    struct Acc {
        key: String,
        id: String,
        name: String,
        phone: String,
        dates: HashSet<i32>,
        spend: f64,
        fine: f64,
        weight: f64,
        billed: f64,
        billed_fine: f64,
        groups: HashMap<String, f64>,
        days: [usize; 7],
    }

    let mut accs: HashMap<String, Acc> = HashMap::new();
    let mut baskets: Vec<HashSet<String>> = Vec::new();
    for r in &b.bills {
        let s = sale_sign(r);
        let (key, name, phone) = b.party_identity(r);
        let Some(d) = day_number(&r.date) else {
            continue;
        };
        if s == 0.0 || key.is_empty() {
            continue;
        }
        let a = accs.entry(key.clone()).or_insert_with(|| Acc {
            key: key.clone(),
            id: if key.starts_with("c:") {
                r.customer_id.clone()
            } else {
                String::new()
            },
            name,
            phone,
            dates: HashSet::new(),
            spend: 0.0,
            fine: 0.0,
            weight: 0.0,
            billed: 0.0,
            billed_fine: 0.0,
            groups: HashMap::new(),
            days: [0; 7],
        });
        let amount = s * r.amount_paise as f64;
        let fine = s * measure_of(r, "fine");
        a.spend += amount;
        a.fine += fine;
        a.weight += s * measure_of(r, "weight");
        if s > 0.0 {
            if a.dates.insert(d) {
                a.days[weekday_of_day(d)] += 1;
            }
            a.billed += r.amount_paise as f64;
            a.billed_fine += fine;
            let mut basket = HashSet::new();
            for l in &r.lines {
                if let Some(g) = b.group_of.get(&l.product_id) {
                    if !g.is_empty() {
                        *a.groups.entry(g.clone()).or_insert(0.0) += l.net_mg() as f64;
                        basket.insert(g.clone());
                    }
                }
            }
            if !basket.is_empty() {
                baskets.push(basket);
            }
        }
    }

    let mut rows: Vec<Acc> = accs.into_values().filter(|a| !a.dates.is_empty()).collect();
    let mut report = CustomerReport {
        total: rows.len(),
        ..Default::default()
    };
    report.total_value12.insert("amount".into(), 0.0);
    report.total_value12.insert("fine".into(), 0.0);
    report.count.insert("amount".into(), HashMap::new());
    report.count.insert("fine".into(), HashMap::new());
    if rows.is_empty() {
        return report;
    }

    let mut dates_list: Vec<Vec<i32>> = Vec::with_capacity(rows.len());
    let mut recency = Vec::with_capacity(rows.len());
    let mut freq = Vec::with_capacity(rows.len());
    let mut money = Vec::with_capacity(rows.len());
    let mut fine_total = Vec::with_capacity(rows.len());
    for a in &rows {
        let mut ds: Vec<i32> = a.dates.iter().copied().collect();
        ds.sort_unstable();
        recency.push((b.today - *ds.last().unwrap()) as f64);
        freq.push(ds.len() as f64);
        money.push(a.spend.max(0.0));
        fine_total.push(a.fine.max(0.0));
        dates_list.push(ds);
    }

    let r_score = fifths_scores(&recency, true);
    let f_score = fifths_scores(&freq, false);
    let m_score = fifths_scores(&money, false);
    let m_fine = fifths_scores(&fine_total, false);

    let mut triples: BTreeMap<(i64, i64, i64), f64> = BTreeMap::new();
    let mut repeaters = 0usize;
    for ds in &dates_list {
        let x = ds.len() - 1;
        let tx = ds.last().unwrap() - ds[0];
        let cap_t = b.today - ds[0];
        *triples.entry((x as i64, tx as i64, cap_t as i64)).or_insert(0.0) += 1.0;
        if x > 0 {
            repeaters += 1;
        }
    }

    let bgnbd_model = if rows.len() >= 30 && repeaters >= 5 {
        let mut xs = Vec::with_capacity(triples.len());
        let mut txs = Vec::with_capacity(triples.len());
        let mut cts = Vec::with_capacity(triples.len());
        let mut ws = Vec::with_capacity(triples.len());
        for ((x, tx, ct), n) in triples {
            xs.push(x as f64);
            txs.push(tx as f64 / 7.0);
            cts.push(ct as f64 / 7.0);
            ws.push(n);
        }
        fit_bgnbd(&xs, &txs, &cts, &ws)
    } else {
        None
    };

    let (mut gg_n, mut gg_m, mut gg_nf, mut gg_f) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (i, a) in rows.iter().enumerate() {
        let v = dates_list[i].len() as f64;
        if v >= 2.0 && a.billed > 0.0 {
            gg_n.push(v);
            gg_m.push(a.billed / v);
        }
        if v >= 2.0 && a.billed_fine > 0.0 {
            gg_nf.push(v);
            gg_f.push(a.billed_fine / v);
        }
    }
    let gg_amount = fit_gamma_gamma(&gg_n, &gg_m);
    let gg_fine = fit_gamma_gamma(&gg_nf, &gg_f);

    report.model = match &bgnbd_model {
        Some(m) => {
            let mut s = format!("BG/NBD (r {:.2}, α {:.1}, a {:.2}, b {:.2})", m.r, m.alpha, m.a, m.b);
            if let Some(ref g) = gg_amount {
                s.push_str(&format!(" with Gamma-Gamma spend (p {:.2}, q {:.2})", g.p, g.q));
            }
            s
        }
        None => "RFM fifths".to_string(),
    };

    let mut gaps_of_repeat = Vec::new();
    let mut list = Vec::with_capacity(rows.len());
    for (i, a) in rows.iter_mut().enumerate() {
        let ds = &dates_list[i];
        let visits = ds.len();
        let last_day = *ds.last().unwrap();
        let mut c = CustomerInsight {
            key: a.key.clone(),
            id: a.id.clone(),
            name: a.name.clone(),
            phone: a.phone.clone(),
            visits,
            first: day_string(ds[0]),
            last: day_string(last_day),
            recency: b.today - last_day,
            weight: a.weight,
            ..Default::default()
        };
        let mut gap = 0.0;
        if visits > 1 {
            gap = (last_day - ds[0]) as f64 / ((visits - 1) as f64);
            c.gap = Some(gap);
            gaps_of_repeat.push(gap);
            let next = last_day + gap.round() as i32;
            c.next_date = day_string(next);
            if next < b.today && (c.recency as f64) <= 2.5 * gap {
                c.due = "overdue".into();
            } else if next >= b.today && next - b.today <= 14 {
                c.due = "soon".into();
            }
        }
        let avg = a.billed / (visits as f64);
        let avg_fine = a.billed_fine / (visits as f64);
        let mut spend_a = avg;
        let mut spend_f = avg_fine;
        if let Some(ref gg) = gg_amount {
            if visits >= 2 && a.billed > 0.0 {
                let v = gg.spend(visits as f64, avg);
                if v.is_finite() && v >= 0.0 {
                    spend_a = v;
                }
            }
        }
        if let Some(ref gg) = gg_fine {
            if visits >= 2 && a.billed_fine > 0.0 {
                let v = gg.spend(visits as f64, avg_fine);
                if v.is_finite() && v >= 0.0 {
                    spend_f = v;
                }
            }
        }

        if let Some(ref m) = bgnbd_model {
            let x = (visits - 1) as f64;
            let tx = (last_day - ds[0]) as f64 / 7.0;
            let cap_t = (b.today - ds[0]) as f64 / 7.0;
            c.alive = m.alive(x, tx, cap_t);
            c.expected12 = m.expected(x, tx, cap_t, 52.0);
        } else if gap > 0.0 {
            c.alive = (-((c.recency as f64) - gap).max(0.0) / gap).exp();
            c.expected12 = (365.0 / gap.max(7.0)).min(52.0) * c.alive;
        } else {
            c.alive = 1.0 - (c.recency as f64 / 400.0).min(0.95);
            c.expected12 = 0.3 * c.alive;
        }
        if !c.alive.is_finite() {
            c.alive = 0.0;
        }
        c.alive = clamp(c.alive, 0.0, 1.0);
        if !c.expected12.is_finite() || c.expected12 < 0.0 {
            c.expected12 = 0.0;
        }
        c.churn = 1.0 - c.alive;
        c.r = r_score(recency[i]);
        c.f = f_score(freq[i]);
        let val_a = (c.expected12 * spend_a).max(0.0);
        let val_f = (c.expected12 * spend_f).max(0.0);
        *report.total_value12.get_mut("amount").unwrap() += val_a;
        *report.total_value12.get_mut("fine").unwrap() += val_f;

        c.amount = CustomerMeasure {
            spend: a.spend,
            avg_bill: avg,
            value12: val_a,
            m: m_score(money[i]),
            segment: String::new(),
        };
        c.fine = CustomerMeasure {
            spend: a.fine,
            avg_bill: avg_fine,
            value12: val_f,
            m: m_fine(fine_total[i]),
            segment: String::new(),
        };
        c.amount.segment = segment_of(c.r, c.f, c.amount.m, visits);
        c.fine.segment = segment_of(c.r, c.f, c.fine.m, visits);
        *report.count.get_mut("amount").unwrap().entry(c.amount.segment.clone()).or_insert(0) += 1;
        *report.count.get_mut("fine").unwrap().entry(c.fine.segment.clone()).or_insert(0) += 1;

        let mut gs: Vec<(&String, &f64)> = a.groups.iter().collect();
        gs.sort_by(|x, y| y.1.total_cmp(x.1));
        for (gk, _) in gs.into_iter().take(2) {
            c.groups.push(gk.clone());
        }
        let best_w = a.days.iter().copied().max().unwrap_or(0);
        if visits >= 3 && best_w >= 2 {
            if let Some(idx) = a.days.iter().position(|&x| x == best_w) {
                c.weekday = WEEKDAY_NAMES[idx].to_string();
            }
        }
        list.push(c);
    }

    list.sort_by(|a, b| b.amount.value12.total_cmp(&a.amount.value12));
    list.truncate(max_rows);
    report.list = list;
    report.repeat_rate = gaps_of_repeat.len() as f64 / (rows.len() as f64);
    if !gaps_of_repeat.is_empty() {
        report.median_gap = Some(median(&gaps_of_repeat));
    }

    report.baskets = baskets.len();
    let mut single: HashMap<String, usize> = HashMap::new();
    let mut both: HashMap<(String, String), usize> = HashMap::new();
    for basket in &baskets {
        let mut g: Vec<String> = basket.iter().cloned().collect();
        g.sort();
        for (i, x) in g.iter().enumerate() {
            *single.entry(x.clone()).or_insert(0) += 1;
            for y in &g[i + 1..] {
                *both.entry((x.clone(), y.clone())).or_insert(0) += 1;
            }
        }
    }
    let nb_total = baskets.len() as f64;
    for ((ga, gb), c) in both {
        let na = *single.get(&ga).unwrap_or(&0) as f64;
        let nb = *single.get(&gb).unwrap_or(&0) as f64;
        if na > 0.0 && nb > 0.0 {
            let p = ProductPair {
                a: ga,
                b: gb,
                bills: c,
                lift: (c as f64) * nb_total / (na * nb),
                confidence: (c as f64) / na.min(nb),
            };
            if p.bills >= 3 && p.lift >= 1.2 {
                report.pairs.push(p);
            }
        }
    }
    report.pairs.sort_by(|a, b| {
        (b.lift * (1.0 + b.bills as f64).ln()).total_cmp(&(a.lift * (1.0 + a.bills as f64).ln()))
    });
    report.pairs.truncate(8);
    report
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiPatternItem {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub detail: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub metric: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub impact: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiPatterns {
    pub items: Vec<AiPatternItem>,
    pub month_part: Vec<f64>,
    pub month_profit: Vec<f64>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub best_weekday: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub slow_weekday: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub peak_month: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error_trend: String,
}

fn discover_patterns(
    b: &AiBook,
    sales_f: &SalesForecast,
    profit_f: &SalesForecast,
    profit_by_day: &HashMap<i32, f64>,
    demand: &[ProductDemand],
    customers: &CustomerReport,
    stats: &AiStatisticsReport,
) -> AiPatterns {
    let mut out = AiPatterns {
        items: Vec::new(),
        month_part: vec![0.0; 3],
        month_profit: vec![0.0; 3],
        best_weekday: String::new(),
        slow_weekday: String::new(),
        peak_month: String::new(),
        error_trend: "pending".into(),
    };

    if sales_f.weekday.len() == 7 && sales_f.weekday.iter().any(|&v| v > 0.0) {
        let mut best_i = 0;
        let mut slow_i = 0;
        let mut sum = 0.0;
        let mut nonzero = 0;
        for (i, &v) in sales_f.weekday.iter().enumerate() {
            sum += v;
            if v > sales_f.weekday[best_i] {
                best_i = i;
            }
            if v < sales_f.weekday[slow_i] {
                slow_i = i;
            }
            if v > 0.0 {
                nonzero += 1;
            }
        }
        let avg = sum / 7.0;
        if avg > 0.0 && nonzero >= 2 {
            out.best_weekday = WEEKDAY_NAMES[best_i].into();
            out.slow_weekday = WEEKDAY_NAMES[slow_i].into();
            let lift = (sales_f.weekday[best_i] - avg) / avg * 100.0;
            out.items.push(AiPatternItem {
                id: "weekday-peak".into(),
                kind: "weekday".into(),
                title: format!("{} is your peak sales day", WEEKDAY_NAMES[best_i]),
                detail: format!(
                    "Sales on {} average {:+.0}% vs your daily mean; {} is the quietest day.",
                    WEEKDAY_NAMES[best_i], lift, WEEKDAY_NAMES[slow_i]
                ),
                metric: format!("{lift:+.0}%"),
                impact: "positive".into(),
            });
        }
    }

    let mut s_sum = [0.0f64; 3];
    let mut p_sum = [0.0f64; 3];
    let mut s_cnt = [0usize; 3];
    let mut seen_days: HashSet<i32> = HashSet::new();
    let mut day_sales: HashMap<i32, f64> = HashMap::new();
    for r in &b.bills {
        let Some(d) = day_number(&r.date) else {
            continue;
        };
        if d < b.today - 365 || d >= b.today {
            continue;
        }
        *day_sales.entry(d).or_insert(0.0) += sale_sign(r) * r.amount_paise as f64;
        seen_days.insert(d);
    }
    for d in seen_days {
        let dom = day_time(d).day();
        let bucket = if dom > 20 { 2 } else if dom > 10 { 1 } else { 0 };
        s_sum[bucket] += day_sales.get(&d).copied().unwrap_or(0.0);
        p_sum[bucket] += profit_by_day.get(&d).copied().unwrap_or(0.0);
        s_cnt[bucket] += 1;
    }
    let mut best_part: Option<usize> = None;
    for i in 0..3 {
        if s_cnt[i] > 0 {
            out.month_part[i] = round_to(s_sum[i] / (s_cnt[i] as f64), 0);
            out.month_profit[i] = round_to(p_sum[i] / (s_cnt[i] as f64), 0);
            if best_part.map(|bp| out.month_part[i] > out.month_part[bp]).unwrap_or(true) {
                best_part = Some(i);
            }
        }
    }
    if let Some(bp) = best_part {
        if out.month_part.iter().any(|&v| v > 0.0) {
            let part_names = [
                "Early month (1st–10th)",
                "Mid month (11th–20th)",
                "Late month (21st–end)",
            ];
            let avg_p = (out.month_part[0] + out.month_part[1] + out.month_part[2]) / 3.0;
            if avg_p > 0.0 {
                let lift = (out.month_part[bp] - avg_p) / avg_p * 100.0;
                out.items.push(AiPatternItem {
                    id: "month-cycle".into(),
                    kind: "monthly".into(),
                    title: format!("{} drives the strongest daily sales", part_names[bp]),
                    detail: format!(
                        "Across the past year, {} averages {:+.0}% above the overall daily average.",
                        part_names[bp].to_lowercase(),
                        lift
                    ),
                    metric: format!("{lift:+.0}%"),
                    impact: "neutral".into(),
                });
            }
        }
    }

    let mut peak_m = String::new();
    let mut peak_v = 0.0;
    for m in &sales_f.months {
        if let Some(a) = m.actual {
            if a > peak_v {
                peak_v = a;
                peak_m = m.month.clone();
            }
        }
    }
    if !peak_m.is_empty() && peak_v > 0.0 {
        out.peak_month = peak_m.clone();
        if let Ok(nd) = NaiveDate::parse_from_str(&format!("{peak_m}-01"), "%Y-%m-%d") {
            let label = nd.format("%b %Y").to_string();
            out.items.push(AiPatternItem {
                id: "seasonal-peak".into(),
                kind: "seasonal".into(),
                title: format!("{label} recorded your highest monthly volume"),
                detail: if sales_f.festival {
                    "13+ months of history detected; festival and wedding seasonality weights are active in sales and profit forecasts."
                } else {
                    "Seasonal festival weighting joins automatically once 13 full months of bills accumulate."
                }
                .into(),
                metric: label,
                impact: "positive".into(),
            });
        }
    }

    let mut rising = 0usize;
    let mut rhythms = 0usize;
    let mut top_rhythm = String::new();
    for d in demand {
        if d.trend == "rising" || d.trend == "new" {
            rising += 1;
        }
        if let Some(ref r) = d.rhythm {
            if r.regular {
                rhythms += 1;
                if top_rhythm.is_empty() {
                    top_rhythm = d.name.clone();
                }
            }
        }
    }
    if rising > 0 || rhythms > 0 {
        out.items.push(AiPatternItem {
            id: "product-velocity".into(),
            kind: "product".into(),
            title: format!("{rising} rising products · {rhythms} repeating weekly rhythms"),
            detail: if top_rhythm.is_empty() {
                "Mann-Kendall trend detection tracks significant product growth across your weekly sales.".into()
            } else {
                format!("Berlekamp–Massey detected repeating weekly purchase cycles led by {top_rhythm}.")
            },
            metric: format!("{} active", rising + rhythms),
            impact: "positive".into(),
        });
    }

    if profit_f.ready {
        if let Some(chg) = profit_f.change {
            let chg_pct = chg * 100.0;
            out.items.push(AiPatternItem {
                id: "profit-momentum".into(),
                kind: "monthly".into(),
                title: format!(
                    "Profit forecast {} by {:.0}% vs last 30 days",
                    if chg_pct >= 0.0 { "up" } else { "down" },
                    chg_pct.abs()
                ),
                detail: "Computed from your historical sales, retail margins, works profit, and product/general rate & wastage defaults.".into(),
                metric: format!("{chg_pct:+.0}%"),
                impact: if chg_pct >= 0.0 { "positive" } else { "negative" }.into(),
            });
        }
    }

    if let Some(top) = customers.pairs.first() {
        out.items.push(AiPatternItem {
            id: "basket-pair".into(),
            kind: "customer".into(),
            title: format!("{} and {} are bought together {:.1}× more than chance", top.a, top.b, top.lift),
            detail: format!(
                "In {} bills ({:.0}% confidence), buyers of {} also bought {}.",
                top.bills,
                top.confidence * 100.0,
                top.a,
                top.b
            ),
            metric: format!("{:.1}× lift", top.lift),
            impact: "positive".into(),
        });
    }

    if stats.evaluated >= 4 && stats.error_history.len() >= 4 {
        let nh = stats.error_history.len();
        let half = nh / 2;
        let early_avg: f64 = stats.error_history[..half]
            .iter()
            .map(|e| e.pct_error)
            .sum::<f64>()
            / (half as f64);
        let late_avg: f64 = stats.error_history[half..]
            .iter()
            .map(|e| e.pct_error)
            .sum::<f64>()
            / ((nh - half) as f64);
        let diff = late_avg - early_avg;
        out.error_trend = if diff <= -2.0 {
            "improving"
        } else if diff >= 2.0 {
            "widening"
        } else {
            "stable"
        }
        .into();
        out.items.push(AiPatternItem {
            id: "learning-loop".into(),
            kind: "learning".into(),
            title: format!(
                "Self-correction loop: {:.1}% hit rate across {} checks",
                stats.accuracy_pct, stats.evaluated
            ),
            detail: format!(
                "Recent average error is {:.1}% (vs {:.1}% earlier). Learned calibration automatically adjusts future sales, profit, and demand predictions.",
                late_avg, early_avg
            ),
            metric: format!("{late_avg:.1}% err"),
            impact: if late_avg <= early_avg { "positive" } else { "neutral" }.into(),
        });
    } else if !stats.empty {
        out.items.push(AiPatternItem {
            id: "learning-baseline".into(),
            kind: "learning".into(),
            title: format!("{} predictions stored in statistics database", stats.total_predictions),
            detail: "As target windows complete, actual bills and profits are checked against predictions to learn error patterns and calibrate future forecasts.".into(),
            metric: format!("{} pending", stats.pending),
            impact: "neutral".into(),
        });
    }

    out
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiInsightsResponse {
    pub metal: String,
    pub imitation: bool,
    pub today: String,
    pub forecast: HashMap<String, SalesForecast>,
    pub profit_forecast: HashMap<String, SalesForecast>,
    pub demand: Vec<ProductDemand>,
    pub groups: Vec<GroupDemandWire>,
    pub customers: CustomerReport,
    pub engine: EngineBrief,
    pub statistics: AiStatisticsReport,
    pub patterns: AiPatterns,
    pub pattern_book: HashMap<String, Vec<StoredPattern>>,
}

fn to_forecast_input(f: &SalesForecast) -> ForecastInput {
    ForecastInput {
        ready: f.ready,
        days: f
            .days
            .iter()
            .map(|d| DayInput {
                date: d.date.clone(),
                value: d.value,
                low: d.low,
                high: d.high,
            })
            .collect(),
        next7: RangeInput {
            value: f.next7.value,
            low: f.next7.low,
            high: f.next7.high,
        },
        next30: RangeInput {
            value: f.next30.value,
            low: f.next30.low,
            high: f.next30.high,
        },
    }
}

pub fn profit_series_with_summary(b: &AiBook) -> (HashMap<i32, f64>, HashMap<i32, f64>, i32, f64, f64) {
    let (amt_all, fine_all) = b.profit_daily_series();
    let end = b.today - 1;
    let mut amt_day = HashMap::new();
    let mut fine_day = HashMap::new();
    let mut first = 0i32;
    let mut today_amt = 0.0;
    let mut today_fine = 0.0;

    for (d, v) in amt_all {
        if d == b.today {
            today_amt += v;
        } else if d <= end && v != 0.0 {
            amt_day.insert(d, v);
            if first == 0 || d < first {
                first = d;
            }
        }
    }
    for (d, v) in fine_all {
        if d == b.today {
            today_fine += v;
        } else if d <= end && v != 0.0 {
            fine_day.insert(d, v);
            if first == 0 || d < first {
                first = d;
            }
        }
    }
    let _ = (rate_milli_of, retail_rate, rate_basis, own_charge, work_charge, SELF_CUSTOMER);
    (amt_day, fine_day, first, today_amt, today_fine)
}

pub async fn compute_insights(
    db: &Arc<DocDb>,
    tid: &str,
    b: &AiBook,
    unit: &str,
) -> AiInsightsResponse {
    let actuals = b.build_actual_lookup();
    let (cal, stats_report) = evaluate_past_predictions(db, tid, &b.metal, &actuals).await;

    let mut sales_by_day: [HashMap<i32, f64>; 3] = [HashMap::new(), HashMap::new(), HashMap::new()];
    let mut sales_first = [0i32; 3];
    let mut sales_today = [0.0f64; 3];
    let end = b.today - 1;
    for r in &b.bills {
        let Some(d) = day_number(&r.date) else {
            continue;
        };
        let sgn = sale_sign(r);
        if sgn == 0.0 {
            continue;
        }
        let vals = [
            sgn * measure_of(r, "amount"),
            sgn * measure_of(r, "weight"),
            if b.imitation {
                0.0
            } else {
                sgn * measure_of(r, "fine")
            },
        ];
        for i in 0..3 {
            if i == 2 && b.imitation {
                continue;
            }
            if d == b.today {
                sales_today[i] += vals[i];
            } else if d <= end {
                *sales_by_day[i].entry(d).or_insert(0.0) += vals[i];
                if sales_first[i] == 0 || d < sales_first[i] {
                    sales_first[i] = d;
                }
            }
        }
    }

    let (p_amt_day, p_fine_day, p_first, p_today_amt, p_today_fine) = profit_series_with_summary(b);

    let mut f_amt = forecast_series(b.today, &sales_by_day[0], sales_first[0], sales_today[0]);
    let mut f_weight = forecast_series(b.today, &sales_by_day[1], sales_first[1], sales_today[1]);
    let mut pf_amt = forecast_series(b.today, &p_amt_day, p_first, p_today_amt);

    let mut forecast = HashMap::new();
    let mut raw_forecast: HashMap<String, SalesForecast> = HashMap::new();
    let raw_fa = apply_forecast_calibration(&mut f_amt, calibration_for(&cal, "sales_forecast", "amount"));
    let raw_fw = apply_forecast_calibration(&mut f_weight, calibration_for(&cal, "sales_forecast", "weight"));
    raw_forecast.insert("amount".into(), raw_fa);
    raw_forecast.insert("weight".into(), raw_fw);
    forecast.insert("amount".into(), f_amt);
    forecast.insert("weight".into(), f_weight);

    let mut profit_forecast = HashMap::new();
    let mut raw_profit_forecast: HashMap<String, SalesForecast> = HashMap::new();
    let raw_pfa = apply_forecast_calibration(&mut pf_amt, calibration_for(&cal, "profit", "amount"));
    raw_profit_forecast.insert("amount".into(), raw_pfa);
    profit_forecast.insert("amount".into(), pf_amt);

    if !b.imitation {
        let mut f_fine = forecast_series(b.today, &sales_by_day[2], sales_first[2], sales_today[2]);
        let mut pf_fine = forecast_series(b.today, &p_fine_day, p_first, p_today_fine);
        let raw_ff = apply_forecast_calibration(&mut f_fine, calibration_for(&cal, "sales_forecast", "fine"));
        let raw_pff = apply_forecast_calibration(&mut pf_fine, calibration_for(&cal, "profit", "fine"));
        raw_forecast.insert("fine".into(), raw_ff);
        forecast.insert("fine".into(), f_fine);
        raw_profit_forecast.insert("fine".into(), raw_pff);
        profit_forecast.insert("fine".into(), pf_fine);
    }

    let season = ahead(forecast["weight"].mult.as_ref(), b.today, 30, 56);
    let mut demand = compute_demand(b, season);
    let raw_demand = demand.clone();
    if let Some(d_cal) = cal.get("demand") {
        if d_cal.bias != 1.0 {
            for item in &mut demand {
                item.scale(d_cal.bias);
            }
        }
    }

    let d_intel = build_intel_data(b, unit);
    let rhythms = d_intel.rhythms();
    for item in &mut demand {
        if let Some(r) = rhythms.get(&item.id) {
            item.rhythm = Some(r.clone());
        }
    }

    let mut groups = groups_of(&demand);
    let g_inputs: Vec<(String, f64, i64)> = groups
        .iter()
        .map(|g| (g.group.clone(), g.next30, g.stock))
        .collect();
    if let Some(moves) = d_intel.group_mix_moves(&g_inputs) {
        for (i, (hold, target, mv)) in moves.into_iter().enumerate() {
            groups[i].hold = hold;
            groups[i].target = target;
            groups[i].mv = mv;
        }
    }

    let mut customers = compute_customer_report(b, 1000);
    customers.raw_value12 = customers.total_value12.get("amount").copied().unwrap_or(0.0);
    if let Some(c_cal) = cal.get("customers") {
        if c_cal.bias != 1.0 {
            for item in &mut customers.list {
                item.amount.value12 = (item.amount.value12 * c_cal.bias).max(0.0);
                item.fine.value12 = (item.fine.value12 * c_cal.bias).max(0.0);
            }
            for v in customers.total_value12.values_mut() {
                *v = (*v * c_cal.bias).max(0.0);
            }
        }
    }
    if let Some((chances, auc)) = d_intel.buy_chances() {
        customers.buy_auc = Some(auc);
        for item in &mut customers.list {
            if let Some(&p) = chances.get(&item.key) {
                item.buy30 = Some(p);
            }
        }
    }
    customers.pay = d_intel.pay_insight();

    let found_patterns = discover_patterns(
        b,
        &forecast["amount"],
        &profit_forecast["amount"],
        &p_amt_day,
        &demand,
        &customers,
        &stats_report,
    );

    let today_str = day_string(b.today);
    let mut series_patterns: HashMap<String, Vec<Pattern>> = HashMap::new();
    series_patterns.insert("sales:amount".into(), forecast["amount"].patterns.clone());
    series_patterns.insert("sales:weight".into(), forecast["weight"].patterns.clone());
    series_patterns.insert(
        "profit:amount".into(),
        profit_forecast["amount"].patterns.clone(),
    );
    if !b.imitation {
        series_patterns.insert("sales:fine".into(), forecast["fine"].patterns.clone());
        series_patterns.insert(
            "profit:fine".into(),
            profit_forecast["fine"].patterns.clone(),
        );
    }

    let pbook = pattern_book(db, tid, &b.metal, &today_str, &series_patterns).await;
    let engine = d_intel.brief();

    let resp = AiInsightsResponse {
        metal: b.metal.clone(),
        imitation: b.imitation,
        today: today_str.clone(),
        forecast: forecast.clone(),
        profit_forecast: profit_forecast.clone(),
        demand: demand.clone(),
        groups,
        customers: customers.clone(),
        engine,
        statistics: stats_report,
        patterns: found_patterns,
        pattern_book: pbook,
    };

    if let Ok(snapshot_json) = serde_json::to_value(&resp) {
        let req = PersistInsightsRequest {
            tid: tid.to_string(),
            metal: b.metal.clone(),
            today_str,
            forecast: forecast.iter().map(|(k, v)| (k.clone(), to_forecast_input(v))).collect(),
            raw_forecast: raw_forecast.iter().map(|(k, v)| (k.clone(), to_forecast_input(v))).collect(),
            profit_forecast: profit_forecast.iter().map(|(k, v)| (k.clone(), to_forecast_input(v))).collect(),
            raw_profit_forecast: raw_profit_forecast.iter().map(|(k, v)| (k.clone(), to_forecast_input(v))).collect(),
            demand: demand
                .iter()
                .map(|d| DemandInput {
                    id: d.id.clone(),
                    name: d.name.clone(),
                    next30: d.next30,
                })
                .collect(),
            raw_demand: raw_demand
                .iter()
                .map(|d| DemandInput {
                    id: d.id.clone(),
                    name: d.name.clone(),
                    next30: d.next30,
                })
                .collect(),
            customers_total: customers.total as i64,
            customers_total_value12_amount: customers.total_value12.get("amount").copied().unwrap_or(0.0),
            customers_raw_value12: customers.raw_value12,
            snapshot_json,
        };
        if let Err(err) = persist_ai_insights(db, &req).await {
            tracing::warn!("persist_ai_insights failed for {tid}: {err:#}");
        }
    }

    resp
}

pub fn statistics_only(raw_json: &[u8]) -> Option<Vec<u8>> {
    let map: serde_json::Map<String, serde_json::Value> = serde_json::from_slice(raw_json).ok()?;
    let mut out = serde_json::Map::new();
    out.insert("full".into(), serde_json::Value::Bool(false));
    for k in ["metal", "imitation", "today", "demand", "groups", "customers"] {
        if let Some(v) = map.get(k) {
            out.insert(k.into(), v.clone());
        }
    }
    serde_json::to_vec(&serde_json::Value::Object(out)).ok()
}

// ---------- Reordering ----------

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LeadStats {
    pub days: f64,
    pub sigma: f64,
    pub p90: f64,
    pub n: usize,
    pub source: String,
}

fn stats_of(leads: &[f64], source: &str) -> LeadStats {
    LeadStats {
        days: mean_slice(leads),
        sigma: var(leads).sqrt(),
        p90: quantile(leads, 0.9),
        n: leads.len(),
        source: source.to_string(),
    }
}

fn lead_times(b: &AiBook) -> HashMap<String, Vec<f64>> {
    let mut by_seller: HashMap<String, Vec<i32>> = HashMap::new();
    for r in &b.aes_bills {
        if r.type_field != "purchase" {
            if let Some(d) = day_number(&r.date) {
                by_seller.entry(r.tenant_id.clone()).or_default().push(d);
            }
        }
    }
    for days in by_seller.values_mut() {
        days.sort_unstable();
    }
    let mut out: HashMap<String, Vec<f64>> = HashMap::new();
    for o in &b.orders {
        if o.type_field != "purchase" || o.status == "cancelled" {
            continue;
        }
        let Some(placed) = day_number(&o.date) else {
            continue;
        };
        if !o.converted_id.is_empty() {
            if let Some(&got) = b.invoice_on.get(&o.converted_id) {
                out.entry(o.customer_id.clone())
                    .or_default()
                    .push((got - placed).max(0) as f64);
                continue;
            }
        }
        if !o.aes_to.is_empty() {
            if let Some(days) = by_seller.get(&o.aes_to) {
                let idx = days.partition_point(|&d| d < placed);
                if idx < days.len() && days[idx] - placed <= 120 {
                    out.entry(o.customer_id.clone())
                        .or_default()
                        .push((days[idx] - placed) as f64);
                }
            }
        }
    }
    out
}

#[derive(Clone, Default)]
struct Terms {
    fine_pct: f64,
    labour: f64,
    weight: f64,
    net: i64,
    lines: usize,
    last_date: String,
    last_line: Line,
}

impl Terms {
    fn add(&mut self, l: &Line, age: i32, half_life: f64) {
        let net = l.net_mg() as f64;
        if net <= 0.0 {
            return;
        }
        let w = 0.5f64.powf(age as f64 / half_life) * net;
        let mut fine = (l.touch_bps + l.wastage_bps) as f64;
        let labour = match l.rate_type.as_str() {
            "piece" => l.amount_paise as f64 / (net / 1000.0),
            "qty" => {
                fine = 0.0;
                l.rate_paise as f64
            }
            "retail" => l.rate_paise as f64,
            _ => l.rate_paise as f64 / 1000.0,
        };
        let denom = self.weight + w;
        self.fine_pct = (self.fine_pct * self.weight + fine * w) / denom;
        self.labour = (self.labour * self.weight + labour * w) / denom;
        self.weight += w;
        self.net += l.net_mg();
        self.lines += 1;
    }

    fn price(&self, fine_rate: i64) -> f64 {
        self.fine_pct / 10000.0 * (fine_rate as f64) + self.labour
    }
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VendorPick {
    pub id: String,
    pub name: String,
    pub on_aes: bool,
    pub aes_name: String,
    pub source: String,
    pub bought: i64,
    pub buys: usize,
    pub last_date: String,
    pub fine_pct: f64,
    pub labour: f64,
    pub margin: Option<f64>,
    pub fine_margin: f64,
    pub lead: LeadStats,
    pub wastage_bps: i64,
    pub rate_paise: i64,
    pub rate_type: String,
    pub ordered: i64,
    pub orders: usize,
    pub last_order: String,
    pub last_qty: i64,
    pub usual_qty: i64,
    #[serde(skip)]
    score: f64,
    #[serde(skip)]
    habit: f64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PurityShare {
    pub touch_bps: i64,
    pub share: f64,
    pub weight_mg: i64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReorderItem {
    #[serde(flatten)]
    pub demand: ProductDemand,
    pub position: i64,
    pub lead: LeadStats,
    pub daily: f64,
    pub safety: f64,
    pub point: f64,
    pub up_to: f64,
    pub qty: i64,
    pub plan_qty: i64,
    pub order_in: Option<i32>,
    pub order_by: String,
    pub stockout_in: Option<f64>,
    pub urgency: String,
    pub vendor: Option<VendorPick>,
    pub vendors: Vec<VendorPick>,
    pub purity: Vec<PurityShare>,
    pub sales_mix: Vec<PurityShare>,
    pub usual_qty: i64,
    pub qty_basis: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub learned: Option<LearnedRule>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReorderResponse {
    pub metal: String,
    pub imitation: bool,
    pub today: String,
    pub service: i32,
    pub cover: i32,
    pub lead: LeadStats,
    pub default_lead: i32,
    pub fine_rate_paise: i64,
    pub items: Vec<ReorderItem>,
    pub statistics: AiStatisticsReport,
}

fn latest_touch(p: &Record) -> i64 {
    let mut touch = 0i64;
    let mut at = String::new();
    for s in &p.stocks {
        if s.weight_mg > 0 && (touch == 0 || s.added_at > at) {
            touch = s.touch_bps;
            at = s.added_at.clone();
        }
    }
    touch
}

async fn resolve_aes_target(
    db: &DocDb,
    from: &Company,
    party: &Record,
) -> Option<(String, bool)> {
    if from.aes_send_off || (party.uname.is_empty() && party.gstin.is_empty()) {
        return None;
    }
    let Ok(Some((raw, named))) = db.find_aes_company(&party.uname, &party.gstin).await else {
        return None;
    };
    let Ok(to) = decode_company_bson(&raw) else {
        return None;
    };
    if to.id == from.id || to.aes_receive_off {
        return None;
    }
    let sure = named || party.aes_ok == to.id;
    if sure {
        Some((to.name, true))
    } else {
        None
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ReorderOpts {
    pub service: i32,
    pub z: f64,
    pub cover: i32,
    pub def_lead: i32,
    pub every: bool,
}

pub async fn compute_reorder(
    db: &Arc<DocDb>,
    tid: &str,
    b: &AiBook,
    unit: &str,
    opts: ReorderOpts,
) -> ReorderResponse {
    let ReorderOpts {
        service,
        z,
        cover,
        def_lead,
        every,
    } = opts;
    let mut weight_by_day: HashMap<i32, f64> = HashMap::new();
    let mut w_first = 0i32;
    let mut w_today = 0.0;
    let end = b.today - 1;
    for r in &b.bills {
        let Some(d) = day_number(&r.date) else {
            continue;
        };
        let v = sale_sign(r) * measure_of(r, "weight");
        if d == b.today {
            w_today += v;
        } else if d <= end {
            *weight_by_day.entry(d).or_insert(0.0) += v;
            if w_first == 0 || d < w_first {
                w_first = d;
            }
        }
    }
    let weight_fc = forecast_series(b.today, &weight_by_day, w_first, w_today);
    let actuals = b.build_actual_lookup();
    let (cal, stats_report) = evaluate_past_predictions(db, tid, &b.metal, &actuals).await;

    let mut demand = compute_demand(b, ahead(weight_fc.mult.as_ref(), b.today, 30, 56));
    let d_bias = cal.get("demand").map(|c| c.bias).unwrap_or(1.0);
    let r_bias = cal.get("reorder").map(|c| c.bias).unwrap_or(1.0);
    let reorder_bias = clamp_float(0.5 * (d_bias + r_bias), 0.75, 1.35);
    if reorder_bias != 1.0 {
        for item in &mut demand {
            item.scale(reorder_bias);
        }
    }

    let leads = lead_times(b);
    let all_leads: Vec<f64> = leads.values().flat_map(|v| v.iter().copied()).collect();
    let company_lead = if all_leads.len() >= 2 {
        stats_of(&all_leads, "company")
    } else {
        LeadStats {
            days: def_lead as f64,
            sigma: 0.25 * def_lead as f64,
            p90: def_lead as f64,
            n: 0,
            source: "default".into(),
        }
    };
    let lead_of = |vendor: &str| -> LeadStats {
        if let Some(l) = leads.get(vendor) {
            if l.len() >= 2 {
                return stats_of(l, "supplier");
            }
        }
        company_lead.clone()
    };

    let mut bought: HashMap<String, HashMap<String, Terms>> = HashMap::new();
    let mut bought_group: HashMap<String, HashMap<String, Terms>> = HashMap::new();
    for r in &b.purchases {
        let Some(d) = day_number(&r.date) else {
            continue;
        };
        if b.today - d > 730 || r.customer_id.is_empty() {
            continue;
        }
        for l in &r.lines {
            if !b.by_product.contains_key(&l.product_id) {
                continue;
            }
            let pid = &l.product_id;
            let t = bought
                .entry(pid.clone())
                .or_default()
                .entry(r.customer_id.clone())
                .or_default();
            t.add(l, b.today - d, 120.0);
            if r.date >= t.last_date {
                t.last_date = r.date.clone();
                t.last_line = l.clone();
            }
            if let Some(gkey) = b.group_of.get(pid) {
                if !gkey.is_empty() {
                    let tg = bought_group
                        .entry(gkey.clone())
                        .or_default()
                        .entry(r.customer_id.clone())
                        .or_default();
                    tg.add(l, b.today - d, 120.0);
                    if r.date >= tg.last_date {
                        tg.last_date = r.date.clone();
                        tg.last_line = l.clone();
                    }
                }
            }
        }
    }

    let mut sale: HashMap<String, Terms> = HashMap::new();
    let mut mix: HashMap<String, HashMap<i64, f64>> = HashMap::new();
    for r in &b.bills {
        let Some(d) = day_number(&r.date) else {
            continue;
        };
        if sale_sign(r) <= 0.0 || b.today - d > 365 {
            continue;
        }
        for l in &r.lines {
            if l.product_id.is_empty() {
                continue;
            }
            sale.entry(l.product_id.clone())
                .or_default()
                .add(l, b.today - d, 90.0);
            *mix
                .entry(l.product_id.clone())
                .or_default()
                .entry(l.stock_touch())
                .or_insert(0.0) += 0.5f64.powf((b.today - d) as f64 / 60.0) * (l.net_mg() as f64);
        }
    }

    #[derive(Clone, Copy)]
    struct Lot {
        qty: f64,
        w: f64,
    }
    #[derive(Default)]
    struct Habit {
        weight: f64,
        net: i64,
        orders: usize,
        last: String,
        last_qty: i64,
        lots: Vec<Lot>,
        line_terms: Terms,
    }

    let mut ordered: HashMap<String, HashMap<String, Habit>> = HashMap::new();
    let mut order_mix: HashMap<String, HashMap<i64, f64>> = HashMap::new();
    let mut lots: HashMap<String, Vec<Lot>> = HashMap::new();
    for o in &b.orders {
        let Some(d) = day_number(&o.date) else {
            continue;
        };
        if o.type_field != "purchase"
            || o.status == "cancelled"
            || o.customer_id.is_empty()
            || b.today - d > 730
        {
            continue;
        }
        let decay = 0.5f64.powf((b.today - d) as f64 / 120.0);
        let mut per: HashMap<String, i64> = HashMap::new();
        for l in &o.lines {
            if !b.by_product.contains_key(&l.product_id) || l.net_mg() <= 0 {
                continue;
            }
            *per.entry(l.product_id.clone()).or_insert(0) += l.net_mg();
            *order_mix
                .entry(l.product_id.clone())
                .or_default()
                .entry(l.order_touch())
                .or_insert(0.0) += decay * (l.net_mg() as f64);
            let h = ordered
                .entry(l.product_id.clone())
                .or_default()
                .entry(o.customer_id.clone())
                .or_default();
            h.line_terms.add(l, b.today - d, 120.0);
            if o.date >= h.line_terms.last_date {
                h.line_terms.last_date = o.date.clone();
                h.line_terms.last_line = l.clone();
            }
        }
        for (id, qty) in per {
            let h = ordered.entry(id.clone()).or_default().entry(o.customer_id.clone()).or_default();
            h.weight += decay * (qty as f64);
            h.net += qty;
            h.orders += 1;
            h.lots.push(Lot { qty: qty as f64, w: decay });
            lots.entry(id).or_default().push(Lot { qty: qty as f64, w: decay });
            if o.date >= h.last {
                h.last = o.date.clone();
                h.last_qty = qty;
            }
        }
    }

    let usual = |list: &[Lot]| -> i64 {
        if list.is_empty() {
            return 0;
        }
        let mut sorted = list.to_vec();
        sorted.sort_by(|a, b| a.qty.total_cmp(&b.qty));
        let total: f64 = sorted.iter().map(|l| l.w).sum();
        let mut run = 0.0;
        for l in &sorted {
            run += l.w;
            if run >= total / 2.0 {
                return l.qty as i64;
            }
        }
        sorted.last().unwrap().qty as i64
    };

    let shares = |m: &HashMap<i64, f64>| -> HashMap<i64, f64> {
        let total: f64 = m.values().sum();
        let mut out = HashMap::new();
        if total > 0.0 {
            for (&t, &v) in m {
                out.insert(t, v / total);
            }
        }
        out
    };

    let mut aes_cache: HashMap<String, Option<String>> = HashMap::new();
    let mut items = Vec::new();
    let d_intel = build_intel_data(b, unit);

    for d in demand {
        let idle = d.per_day <= 0.0 && d.committed == 0 && !d.trend_on;
        if idle && !every {
            continue;
        }
        let mut candidates: HashMap<String, (Terms, String)> = HashMap::new();
        let mut source = "product";
        if let Some(m) = bought.get(&d.id) {
            if !m.is_empty() {
                for (cid, t) in m {
                    candidates.insert(cid.clone(), (t.clone(), source.to_string()));
                }
            }
        }
        if candidates.is_empty() {
            if let Some(g) = b.group_of.get(&d.id) {
                if !g.is_empty() {
                    if let Some(m) = bought_group.get(g) {
                        source = "group";
                        for (cid, t) in m {
                            candidates.insert(cid.clone(), (t.clone(), source.to_string()));
                        }
                    }
                }
            }
        }
        if let Some(ord_map) = ordered.get(&d.id) {
            for (cid, h) in ord_map {
                candidates
                    .entry(cid.clone())
                    .or_insert_with(|| (h.line_terms.clone(), "orders".into()));
            }
        }

        let sale_terms = sale.get(&d.id);
        let mut vendors = Vec::with_capacity(candidates.len());
        for (cid, (t, src)) in candidates {
            let cname = b
                .customers
                .get(&cid)
                .map(|c| c.name.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or("Supplier")
                .to_string();
            let mut v = VendorPick {
                id: cid.clone(),
                name: cname,
                on_aes: false,
                aes_name: String::new(),
                source: src.clone(),
                bought: if src == "orders" { 0 } else { t.net },
                buys: if src == "orders" { 0 } else { t.lines },
                last_date: if src == "orders" { String::new() } else { t.last_date.clone() },
                fine_pct: round_to(t.fine_pct, 1),
                labour: round_to(t.labour, 2),
                margin: None,
                fine_margin: 0.0,
                lead: lead_of(&cid),
                wastage_bps: t.last_line.wastage_bps,
                rate_paise: t.last_line.rate_paise,
                rate_type: if t.last_line.rate_type.is_empty() {
                    "weight".into()
                } else {
                    t.last_line.rate_type.clone()
                },
                ordered: 0,
                orders: 0,
                last_order: String::new(),
                last_qty: 0,
                usual_qty: 0,
                score: if b.fine_rate > 0 {
                    -t.price(b.fine_rate)
                } else {
                    -(t.fine_pct * 1e6 + t.labour)
                },
                habit: 0.0,
            };
            if let Some(h) = ordered.get(&d.id).and_then(|m| m.get(&cid)) {
                v.ordered = h.net;
                v.orders = h.orders;
                v.last_order = h.last.clone();
                v.last_qty = h.last_qty;
                v.usual_qty = usual(&h.lots);
                v.habit = h.weight;
            }
            if let Some(st) = sale_terms {
                v.fine_margin = round_to(st.fine_pct - t.fine_pct, 1);
                if b.fine_rate > 0 {
                    v.margin = Some(round_to(st.price(b.fine_rate) - t.price(b.fine_rate), 2));
                }
            }
            vendors.push(v);
        }

        vendors.sort_by(|x, y| {
            y.habit
                .total_cmp(&x.habit)
                .then_with(|| y.score.total_cmp(&x.score))
                .then_with(|| x.lead.days.total_cmp(&y.lead.days))
                .then_with(|| x.name.cmp(&y.name))
        });
        vendors.truncate(3);
        for v in &mut vendors {
            let aes_name = if let Some(cached) = aes_cache.get(&v.id) {
                cached.clone()
            } else {
                let res = match b.customers.get(&v.id) {
                    Some(party) => resolve_aes_target(db, &b.company, party).await.map(|x| x.0),
                    None => None,
                };
                aes_cache.insert(v.id.clone(), res.clone());
                res
            };
            if let Some(an) = aes_name {
                v.on_aes = true;
                v.aes_name = an;
            }
        }

        let chosen_vendor = vendors.first().cloned();
        let item_lead = chosen_vendor
            .as_ref()
            .map(|v| v.lead.clone())
            .unwrap_or_else(|| company_lead.clone());

        let position = d.stock - d.committed + d.on_order;
        let big_l = item_lead.days.max(1.0);
        let span = (big_l.ceil() as i32) + cover;
        let mut daily = 0.0;
        for t in 1..=span {
            daily += d.at(t);
        }
        daily /= span as f64;
        let safety = z * (big_l * d.sigma * d.sigma + daily * daily * item_lead.sigma * item_lead.sigma).sqrt();
        let point = daily * big_l + safety;
        let up_to = daily * (big_l + cover as f64) + safety;
        let pos_f = position as f64;
        let stockout_in = d.lasting(pos_f);

        let mut order_in = None;
        if pos_f <= point {
            order_in = Some(0);
        } else {
            let mut left = pos_f;
            for t in 1..=365 {
                left -= d.at(t);
                if left <= point {
                    order_in = Some(t);
                    break;
                }
            }
        }

        let gram = |mg: f64| -> i64 { (mg.max(0.0) / 1000.0).ceil() as i64 * 1000 };
        let mut order_by = String::new();
        let mut plan_qty = 0i64;
        let mut qty = 0i64;
        if let Some(oin) = order_in {
            if !idle {
                order_by = day_string(b.today + oin);
                plan_qty = gram(up_to - point);
                if oin == 0 {
                    qty = gram(up_to - pos_f);
                    plan_qty = qty;
                }
            }
        }

        let mut qty_basis = "demand".to_string();
        let usual_qty = if let Some(ref v) = chosen_vendor {
            if v.orders >= 2 {
                v.usual_qty
            } else {
                lots.get(&d.id).map(|l| usual(l)).unwrap_or(0)
            }
        } else {
            lots.get(&d.id).map(|l| usual(l)).unwrap_or(0)
        };
        let need = if qty != 0 { qty } else { plan_qty };
        if need > 0 && usual_qty > need && (usual_qty as f64) <= 1.5 * daily * (big_l + cover as f64) {
            if qty > 0 {
                qty = gram(usual_qty as f64);
            }
            plan_qty = gram(usual_qty as f64);
            qty_basis = "usual".into();
        }

        let mut urgency = if idle {
            "idle"
        } else if qty > 0 && (stockout_in.map(|so| so <= big_l).unwrap_or(true) || pos_f <= safety) {
            "now"
        } else if qty > 0 {
            "soon"
        } else if order_in.map(|x| x <= 30).unwrap_or(false) {
            "planned"
        } else if d.per_day > 0.0 && (d.stock as f64) > d.per_day * 180.0 {
            "over"
        } else {
            "ok"
        }
        .to_string();
        if urgency == "now" && stockout_in.map(|so| so > big_l).unwrap_or(false) && pos_f > safety {
            urgency = "soon".into();
        }

        let sold_mix = mix.get(&d.id).map(shares).unwrap_or_default();
        let past_mix = order_mix.get(&d.id).map(shares).unwrap_or_default();
        let mut sales_mix: Vec<PurityShare> = sold_mix
            .iter()
            .map(|(&t, &v)| PurityShare {
                touch_bps: t,
                share: round_to(v, 3),
                weight_mg: 0,
            })
            .collect();
        sales_mix.sort_by(|a, b| b.share.total_cmp(&a.share));

        let (sold_part, past_part) = if !sold_mix.is_empty() && !past_mix.is_empty() {
            (0.6, 0.4)
        } else {
            (1.0, 1.0)
        };
        let mut blend: HashMap<i64, f64> = HashMap::new();
        for (&t, &v) in &sold_mix {
            *blend.entry(t).or_insert(0.0) += v * sold_part;
        }
        for (&t, &v) in &past_mix {
            *blend.entry(t).or_insert(0.0) += v * past_part;
        }

        let mut purity = Vec::new();
        let target_qty = if qty != 0 { qty } else { plan_qty };
        if !blend.is_empty() && !b.imitation {
            let mut tv: Vec<(i64, f64)> = blend.into_iter().collect();
            tv.sort_by(|a, b| b.1.total_cmp(&a.1));
            let mut kept = Vec::new();
            let mut sum_s = 0.0;
            for x in tv {
                if sum_s >= 0.9 || kept.len() >= 4 {
                    break;
                }
                sum_s += x.1;
                kept.push(x);
            }
            let mut given = 0i64;
            let klen = kept.len();
            for (i, (t, val)) in kept.into_iter().enumerate() {
                let sh = if sum_s > 0.0 { val / sum_s } else { 0.0 };
                let mut w = ((target_qty as f64 * sh / 1000.0).ceil() as i64) * 1000;
                if i == klen - 1 {
                    w = (target_qty - given).max(0);
                }
                given += w;
                purity.push(PurityShare {
                    touch_bps: t,
                    share: round_to(sh, 3),
                    weight_mg: w,
                });
            }
        } else if !b.imitation {
            if let Some(&idx) = b.by_product.get(&d.id) {
                let touch = latest_touch(&b.products[idx]);
                if touch > 0 {
                    purity.push(PurityShare {
                        touch_bps: touch,
                        share: 1.0,
                        weight_mg: target_qty,
                    });
                }
            }
        }

        items.push(ReorderItem {
            demand: d,
            position,
            lead: item_lead,
            daily,
            safety,
            point,
            up_to,
            qty,
            plan_qty,
            order_in,
            order_by,
            stockout_in,
            urgency,
            vendor: chosen_vendor,
            vendors,
            purity,
            sales_mix,
            usual_qty,
            qty_basis,
            learned: None,
        });
    }

    let rank_of = |u: &str| -> i32 {
        match u {
            "now" => 0,
            "soon" => 1,
            "planned" => 2,
            "ok" => 3,
            "over" => 4,
            _ => 5,
        }
    };
    items.sort_by(|x, y| {
        rank_of(&x.urgency)
            .cmp(&rank_of(&y.urgency))
            .then_with(|| x.order_in.unwrap_or(9999).cmp(&y.order_in.unwrap_or(9999)))
            .then_with(|| x.demand.name.cmp(&y.demand.name))
    });

    let rl_input: Vec<(String, f64)> = items
        .iter()
        .map(|it| (it.demand.id.clone(), it.demand.per_day))
        .collect();
    let mut learned_map = d_intel.learn_rules_for(&rl_input, service);
    for it in &mut items {
        if let Some(lr) = learned_map.remove(&it.demand.id) {
            it.learned = Some(lr);
        }
    }

    let today_str = day_string(b.today);
    let persist_req = PersistReorderRequest {
        tid: tid.to_string(),
        metal: b.metal.clone(),
        today_str: today_str.clone(),
        cover_days: cover,
        items: items
            .iter()
            .map(|it| ReorderItemInput {
                id: it.demand.id.clone(),
                name: it.demand.name.clone(),
                daily: it.daily,
                qty: it.qty,
            })
            .collect(),
    };
    if let Err(err) = persist_reorder_predictions(db, &persist_req).await {
        tracing::warn!("persist_reorder_predictions failed for {tid}: {err:#}");
    }

    let _ = first_nonzero(&[]);
    ReorderResponse {
        metal: b.metal.clone(),
        imitation: b.imitation,
        today: today_str,
        service,
        cover,
        lead: company_lead,
        default_lead: def_lead,
        fine_rate_paise: b.fine_rate,
        items,
        statistics: stats_report,
    }
}
