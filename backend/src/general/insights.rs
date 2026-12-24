use std::collections::{BTreeMap, HashMap};
use std::hash::BuildHasher;
use std::sync::Arc;

use futures::{stream, StreamExt};
use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize};

use crate::algorithms::aimath::{
    croston, demand_class, fit_bgnbd, fit_gamma_gamma, forecast_ensemble, mann_kendall,
    no_sale_chance, ses_level, sum_spread, tsb, ModelScore, TrendTest,
};
use crate::algorithms::quant::base::{clamp, mean, quantile, round_to, sum, var};
use crate::auth::decode_company_bson;
use crate::general::book::{
    day_string, ist_day_of_millis, measure_of, ordinal0_of_day, sale_sign, ymd_of_day, AiBook,
};
use crate::docdb::DocDb;
use crate::general::intel::{build_intel_data, EngineBrief, LearnedRule, PayInsight, Rhythm};
use crate::models::{
    is_zero_f64, AiCalibration, AiStatisticsReport, Company, DayInput, DemandInput, ForecastInput,
    Line, PersistInsightsRequest, PersistReorderRequest, RangeInput, Record, ReorderItemInput,
};
use crate::general::patterns::{
    ahead, find_patterns, multiplier, pattern_book, Multiplier, Pattern, StoredPattern,
};
use crate::general::stats::{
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
const SHORT_MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

#[inline]
const fn civil_day(y: i32, m: i32, d: i32) -> i32 {
    let y = y - if m <= 2 { 1 } else { 0 };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

#[inline]
fn weekday_of_day(n: i32) -> usize {
    (n + 3).rem_euclid(7) as usize
}

#[inline]
fn ym_id(day: i32) -> i32 {
    let (y, m, _) = ymd_of_day(day);
    y * 12 + (m as i32 - 1)
}

#[inline]
fn ym_str(ym: i32) -> String {
    format!("{:04}-{:02}", ym.div_euclid(12), ym.rem_euclid(12) + 1)
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiDay {
    pub date: String,
    pub value: f64,
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub low: f64,
    #[serde(default, skip_serializing_if = "is_zero_f64")]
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
    let before = last30 / n.clamp(1, 30) as f64 * 30.0;
    (before > 0.0).then(|| (next30 - before) / before)
}

fn early_forecast(
    out: &mut SalesForecast,
    today: i32,
    y: &[f64],
    base_ym: i32,
    actual_by: &FxHashMap<i32, f64>,
    today_so_far: f64,
) {
    let n = y.len();
    let level = mean(y).max(0.0);
    let sigma = if n > 1 { var(y).sqrt() } else { level };
    let next4_ym = base_ym + 4;
    let last_day = civil_day(next4_ym.div_euclid(12), next4_ym.rem_euclid(12) + 1, 1);

    let mut forecast_by: FxHashMap<i32, (f64, usize)> = FxHashMap::default();
    for h in 1..=(last_day - today).max(0) {
        let day = today + h - 1;
        out.days.push(AiDay {
            date: day_string(day),
            value: level,
            low: (level - Z80 * sigma).max(0.0),
            high: level + Z80 * sigma,
        });
        let e = forecast_by.entry(ym_id(day)).or_insert((0.0, 0));
        e.0 += if h == 1 { (level - today_so_far).max(0.0) } else { level };
        e.1 += 1;
    }

    let total = |k: usize| -> AiRange {
        let k = k.min(out.days.len());
        let v = level * k as f64;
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
        let ym = base_ym + k;
        let actual = (k <= 0).then(|| actual_by.get(&ym).copied().unwrap_or(0.0));
        let (forecast, low, high) = if let Some(&(f, cnt)) = forecast_by.get(&ym) {
            let sold = actual.unwrap_or(0.0);
            let spread = Z80 * sigma * (cnt as f64).sqrt();
            (Some(sold + f), Some((sold + f - spread).max(sold)), Some(sold + f + spread))
        } else {
            (None, None, None)
        };
        out.months.push(AiMonth {
            month: ym_str(ym),
            actual,
            forecast,
            low,
            high,
        });
    }

    let sfx = if n == 1 { "" } else { "s" };
    out.method = format!(
        "Early estimate: your average day over the {n} day{sfx} since your first bill. The forecasting models take over after 14 days of sales."
    );
}

pub fn forecast_series<S: BuildHasher>(
    today: i32,
    by_day: &HashMap<i32, f64, S>,
    first: i32,
    today_so_far: f64,
) -> SalesForecast {
    let end = today - 1;
    let base_ym = ym_id(today);

    let mut out = SalesForecast::default();
    let mut actual_by: FxHashMap<i32, f64> = FxHashMap::default();
    actual_by.insert(base_ym, today_so_far);

    let mut y = Vec::new();
    let mut from = end;
    if first > 0 {
        from = first.max(end - 729);
        if end >= from {
            let len = (end - from + 1) as usize;
            y.resize(len, 0.0);
            for (i, v) in y.iter_mut().enumerate() {
                let d = from + i as i32;
                let val = by_day.get(&d).copied().unwrap_or(0.0);
                *v = val;
                *actual_by.entry(ym_id(d)).or_default() += val;
            }
        }
    }

    let n = y.len();
    let mut seen = [0.0f64; 7];
    for (i, &val) in y.iter().enumerate().skip(n.saturating_sub(182)) {
        let day = from + i as i32;
        out.history.push(AiDay {
            date: day_string(day),
            value: val,
            low: 0.0,
            high: 0.0,
        });
        let w = weekday_of_day(day);
        out.weekday[w] += val;
        seen[w] += 1.0;
    }
    for w in 0..7 {
        if seen[w] > 0.0 {
            out.weekday[w] /= seen[w];
        }
    }
    out.last30 = sum(&y[n.saturating_sub(30)..]);
    if n >= 28 {
        let mut weeks = Vec::with_capacity(26);
        let mut i = n - (n.min(182) / 7) * 7;
        while i + 7 <= n {
            weeks.push(sum(&y[i..i + 7]));
            i += 7;
        }
        out.trend = mann_kendall(&weeks);
        let avg = mean(&weeks);
        if avg > 0.0 {
            out.trend_share = out.trend.slope / avg;
        }
    }

    if !y.iter().any(|&v| v != 0.0) {
        for k in -12..=0 {
            let ym = base_ym + k;
            out.months.push(AiMonth {
                month: ym_str(ym),
                actual: Some(actual_by.get(&ym).copied().unwrap_or(0.0)),
                ..Default::default()
            });
        }
        return out;
    }

    out.patterns = find_patterns(&y, from);
    out.mult = multiplier(&out.patterns);

    if n < 14 {
        early_forecast(&mut out, today, &y, base_ym, &actual_by, today_so_far);
        return out;
    }

    let next4_ym = base_ym + 4;
    let last_day = civil_day(next4_ym.div_euclid(12), next4_ym.rem_euclid(12) + 1, 1);
    let horizon = (last_day - today).max(1) as usize;

    let w0 = weekday_of_day(from);
    let doy0 = ordinal0_of_day(from);
    let mult_ref = out.mult.as_ref();
    let ens = forecast_ensemble(&y, w0, doy0, horizon, |i| {
        mult_ref.map_or(1.0, |m| m.factor(from + i as i32))
    });

    let mut forecast_by: FxHashMap<i32, (f64, usize, f64)> = FxHashMap::default();
    for h in 1..=horizon {
        let f = mult_ref.map_or(1.0, |m| m.factor(from + (n + h - 1) as i32));
        let mut v = (ens.path[h - 1] * f).max(0.0);
        let spread = Z80 * ens.sigma * f;
        let day = today + h as i32 - 1;
        out.days.push(AiDay {
            date: day_string(day),
            value: v,
            low: (v - spread).max(0.0),
            high: v + spread,
        });
        if h == 1 {
            v = (v - today_so_far).max(0.0);
        }
        let e = forecast_by.entry(ym_id(day)).or_insert((0.0, 0, 0.0));
        e.0 += v;
        e.1 += 1;
        e.2 += f;
    }

    let total_range = |k: usize| -> AiRange {
        let k = k.min(out.days.len());
        let v: f64 = out.days[..k].iter().map(|d| d.value).sum();
        let fs: f64 = (1..=k)
            .map(|h| mult_ref.map_or(1.0, |m| m.factor(from + (n + h - 1) as i32)))
            .sum();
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
        let ym = base_ym + k;
        let actual = (k <= 0).then(|| actual_by.get(&ym).copied().unwrap_or(0.0));
        let (forecast, low, high) = if let Some(&(f, cnt, f_sum)) = forecast_by.get(&ym) {
            let mf = f_sum / (cnt as f64).max(1.0);
            let spread = Z80 * sum_spread(ens.sigma, ens.rho, cnt) * mf;
            let sold = actual.unwrap_or(0.0);
            let v = sold + f;
            (Some(v), Some((v - spread).max(sold)), Some(v + spread))
        } else {
            (None, None, None)
        };
        out.months.push(AiMonth {
            month: ym_str(ym),
            actual,
            forecast,
            low,
            high,
        });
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
        if let Some(&c) = cal.get(&format!("{kind}:{measure}")) {
            return c;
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
        let hl = ((r.value - r.low) * c.scale).max(0.0);
        let hh = ((r.high - r.value) * c.scale).max(0.0);
        r.value = mid;
        r.low = (mid - hl).max(0.0);
        r.high = mid + hh;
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
        let cal_forecast = sold + (orig_forecast - sold).max(0.0) * c.bias;
        m.forecast = Some(cal_forecast);
        if let (Some(lo), Some(hi)) = (m.low, m.high) {
            let hl = ((orig_forecast - lo) * c.scale).max(0.0);
            let hh = ((hi - orig_forecast) * c.scale).max(0.0);
            m.low = Some((cal_forecast - hl).max(sold));
            m.high = Some(cal_forecast + hh);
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
    #[inline]
    pub fn at(&self, t: i32) -> f64 {
        if !self.trend_on {
            self.per_day
        } else {
            (self.per_day + self.slope / 49.0 * t as f64).max(0.0)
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

#[inline]
fn open_order(r: &Record) -> bool {
    r.converted_id.is_empty() && matches!(r.status.as_str(), "open" | "in_progress" | "ready")
}

#[inline]
fn stock_of(p: &Record) -> i64 {
    p.stocks.iter().map(|s| s.weight_mg).sum()
}

pub fn compute_demand(b: &AiBook, season: f64) -> Vec<ProductDemand> {
    let year_ago = b.today - 364;
    let start = b.data_start();
    let mut sold: FxHashMap<&str, FxHashMap<i32, f64>> = FxHashMap::default();
    let mut returned: FxHashMap<&str, f64> = FxHashMap::default();
    let mut sale_days: FxHashMap<&str, FxHashSet<i32>> = FxHashMap::default();
    let mut lines: FxHashMap<&str, usize> = FxHashMap::default();
    let mut last: FxHashMap<&str, &str> = FxHashMap::default();
    let mut first_sale: FxHashMap<&str, i32> = FxHashMap::default();

    for r in &b.bills {
        let s = sale_sign(r);
        let Some(d) = r.date_day else { continue };
        if s == 0.0 || d < year_ago || d > b.today {
            continue;
        }
        for l in &r.lines {
            if l.product_id.is_empty() {
                continue;
            }
            let pid = l.product_id.as_str();
            let net = l.net_mg() as f64;
            *sold.entry(pid).or_default().entry(d).or_default() += s * net;
            if s > 0.0 {
                *lines.entry(pid).or_default() += 1;
                sale_days.entry(pid).or_default().insert(d);
                let cur_last = last.entry(pid).or_default();
                if r.date.as_str() > *cur_last {
                    *cur_last = r.date.as_str();
                }
                first_sale
                    .entry(pid)
                    .and_modify(|f| *f = (*f).min(d))
                    .or_insert(d);
            } else {
                *returned.entry(pid).or_default() += net;
            }
        }
    }

    let mut committed: FxHashMap<&str, i64> = FxHashMap::default();
    let mut on_order: FxHashMap<&str, i64> = FxHashMap::default();
    for o in &b.orders {
        if !open_order(o) {
            continue;
        }
        let target = if o.type_field == "purchase" { &mut on_order } else { &mut committed };
        for l in &o.lines {
            *target.entry(l.product_id.as_str()).or_default() += l.net_mg();
        }
    }

    let mut out = Vec::with_capacity(b.products.len());
    for p in &b.products {
        let pid = p.id.as_str();
        let mut d = ProductDemand {
            id: p.id.clone(),
            name: p.name.clone(),
            code: p.code.clone(),
            group: b.group_of.get(pid).cloned().unwrap_or_default(),
            stock: stock_of(p),
            committed: committed.get(pid).copied().unwrap_or(0),
            on_order: on_order.get(pid).copied().unwrap_or(0),
            returned: returned.get(pid).copied().unwrap_or(0.0),
            last_sold: last.get(pid).map(|&s| s.to_string()).unwrap_or_default(),
            sales: lines.get(pid).copied().unwrap_or(0),
            trend_p: 1.0,
            ..Default::default()
        };
        let Some(days) = sold.get(pid) else {
            out.push(d);
            continue;
        };
        for (&day, &val) in days {
            let pos = val.max(0.0);
            if day > b.today - 365 {
                d.sold365 += pos;
                if day > b.today - 90 {
                    d.sold90 += pos;
                    if day > b.today - 30 {
                        d.sold30 += pos;
                    }
                }
            }
        }

        let mut from = year_ago.max(start);
        if let Some(&f) = first_sale.get(pid) {
            let mut began = f;
            if let Some(ref ca) = p.created_at {
                began = began.min(ist_day_of_millis(ca.timestamp_millis()));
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
        let mut any_pos = false;
        for (&day, &val) in days {
            if day >= from && day <= end && val > 0.0 {
                y[(day - from) as usize] = val;
                any_pos = true;
            }
        }
        if !any_pos {
            out.push(d);
            continue;
        }
        let n = y.len();
        let (cls, adi, cv2) = demand_class(&y);
        d.class = cls.to_string();
        d.adi = adi;
        d.cv2 = cv2;

        let since = y.iter().rev().take_while(|&&v| v == 0.0).count();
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
            weeks.push(sum(&y[wi..wi + 7]));
            wi += 7;
        }
        let t = mann_kendall(&weeks);
        d.trend_p = t.p;
        d.slope = t.slope;
        if d.sales < 3 {
            // blank
        } else if from - start >= 30 && n <= 30 && d.sold30 > 0.0 {
            d.trend = "new".to_string();
        } else if weeks.len() >= 4 && t.p < 0.1 && t.slope > 0.0 {
            d.trend = "rising".to_string();
            d.trend_on = true;
        } else if weeks.len() >= 4 && t.p < 0.1 && t.slope < 0.0 {
            d.trend = "falling".to_string();
            d.trend_on = true;
        } else if weeks.len() >= 4 {
            d.trend = "steady".to_string();
        }

        for i in 1..=30 {
            d.next30 += d.at(i);
        }

        let wcnt = (((b.today - from + 7) / 7).max(1) as usize).min(52);
        let mut counts = vec![0.0; wcnt];
        if let Some(sdays) = sale_days.get(pid) {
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
            d.next_in = Some((d.adi.round() as i32 - since as i32).max(0));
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
    let mut by: FxHashMap<&str, GroupDemandWire> = FxHashMap::default();
    for d in list {
        if d.per_day <= 0.0 {
            continue;
        }
        let g = if d.group.is_empty() { "No group" } else { d.group.as_str() };
        let row = by.entry(g).or_insert_with(|| GroupDemandWire {
            group: g.to_string(),
            ..Default::default()
        });
        row.next30 += d.next30;
        row.stock += d.stock;
        row.products += 1;
        row.rising += usize::from(d.trend == "rising" || d.trend == "new");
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
    sorted.sort_by(f64::total_cmp);
    move |v: f64| -> i32 {
        if sorted.len() < 5 {
            return 3;
        }
        let lo = sorted.partition_point(|&x| x < v);
        // Searched, not walked: with every customer at the same value a walk for each is the square of them.
        let hi = sorted.partition_point(|&x| x <= v);
        let mid = if hi > lo { (lo + hi - 1) / 2 } else { lo.min(sorted.len() - 1) };
        let s = (1 + (mid * 5) / sorted.len()).min(5) as i32;
        if low { 6 - s } else { s }
    }
}

fn segment_of(r: i32, f: i32, m: i32, visits: usize) -> &'static str {
    if visits == 1 {
        return match r {
            4.. => "new",
            2..=3 => "oneTime",
            _ => "lost",
        };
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
}

pub fn compute_customer_report(b: &AiBook, max_rows: usize) -> CustomerReport {
    struct Acc<'a> {
        key: String,
        id: String,
        name: String,
        phone: String,
        dates: FxHashSet<i32>,
        spend: f64,
        fine: f64,
        weight: f64,
        billed: f64,
        billed_fine: f64,
        groups: FxHashMap<&'a str, f64>,
        days: [usize; 7],
    }

    let mut accs: FxHashMap<String, Acc<'_>> = FxHashMap::default();
    let mut group_names: Vec<&str> = Vec::new();
    let mut group_id_of: FxHashMap<&str, u16> = FxHashMap::default();
    let mut baskets: Vec<Vec<u16>> = Vec::new();

    for r in &b.bills {
        let s = sale_sign(r);
        let pkey_ref = b.party_key(r);
        let Some(d) = r.date_day else { continue };
        if s == 0.0 || pkey_ref.is_empty() {
            continue;
        }
        let a = if let Some(existing) = accs.get_mut(&pkey_ref) {
            existing
        } else {
            let (key, name, phone) = b.party_identity(r);
            let id = if key.starts_with("c:") { r.customer_id.clone() } else { String::new() };
            accs.entry(key.clone()).or_insert_with(|| Acc {
                key,
                id,
                name,
                phone,
                dates: FxHashSet::default(),
                spend: 0.0,
                fine: 0.0,
                weight: 0.0,
                billed: 0.0,
                billed_fine: 0.0,
                groups: FxHashMap::default(),
                days: [0; 7],
            })
        };
        let fine = s * measure_of(r, "fine");
        a.spend += s * r.amount_paise as f64;
        a.fine += fine;
        a.weight += s * measure_of(r, "weight");
        if s > 0.0 {
            if a.dates.insert(d) {
                a.days[weekday_of_day(d)] += 1;
            }
            a.billed += r.amount_paise as f64;
            a.billed_fine += fine;
            let mut basket = Vec::new();
            for l in &r.lines {
                if let Some(g) = b.group_of.get(&l.product_id).filter(|g| !g.is_empty()) {
                    let gs = g.as_str();
                    *a.groups.entry(gs).or_default() += l.net_mg() as f64;
                    let gid = *group_id_of.entry(gs).or_insert_with(|| {
                        let id = group_names.len() as u16;
                        group_names.push(gs);
                        id
                    });
                    basket.push(gid);
                }
            }
            if !basket.is_empty() {
                basket.sort_unstable();
                basket.dedup();
                baskets.push(basket);
            }
        }
    }

    let mut rows: Vec<Acc<'_>> = accs.into_values().filter(|a| !a.dates.is_empty()).collect();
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

    let mut dates_list = Vec::with_capacity(rows.len());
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
        repeaters += usize::from(x > 0);
    }

    let bgnbd_model = if rows.len() >= 30 && repeaters >= 5 {
        let (mut xs, mut txs, mut cts, mut ws) = (
            Vec::with_capacity(triples.len()),
            Vec::with_capacity(triples.len()),
            Vec::with_capacity(triples.len()),
            Vec::with_capacity(triples.len()),
        );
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
    let (mut tot_val_a, mut tot_val_f) = (0.0, 0.0);
    for (i, a) in rows.iter_mut().enumerate() {
        let ds = &dates_list[i];
        let visits = ds.len();
        let last_day = *ds.last().unwrap();
        let mut c = CustomerInsight {
            key: std::mem::take(&mut a.key),
            id: std::mem::take(&mut a.id),
            name: std::mem::take(&mut a.name),
            phone: std::mem::take(&mut a.phone),
            visits,
            first: day_string(ds[0]),
            last: day_string(last_day),
            recency: b.today - last_day,
            weight: a.weight,
            ..Default::default()
        };
        let mut gap = 0.0;
        if visits > 1 {
            gap = (last_day - ds[0]) as f64 / (visits - 1) as f64;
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
        let avg = a.billed / visits as f64;
        let avg_fine = a.billed_fine / visits as f64;
        let spend_a = gg_amount
            .as_ref()
            .filter(|_| visits >= 2 && a.billed > 0.0)
            .map(|gg| gg.spend(visits as f64, avg))
            .filter(|v| v.is_finite() && *v >= 0.0)
            .unwrap_or(avg);
        let spend_f = gg_fine
            .as_ref()
            .filter(|_| visits >= 2 && a.billed_fine > 0.0)
            .map(|gg| gg.spend(visits as f64, avg_fine))
            .filter(|v| v.is_finite() && *v >= 0.0)
            .unwrap_or(avg_fine);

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
        c.alive = if c.alive.is_finite() { clamp(c.alive, 0.0, 1.0) } else { 0.0 };
        if !c.expected12.is_finite() || c.expected12 < 0.0 {
            c.expected12 = 0.0;
        }
        c.churn = 1.0 - c.alive;
        c.r = r_score(recency[i]);
        c.f = f_score(freq[i]);
        let val_a = (c.expected12 * spend_a).max(0.0);
        let val_f = (c.expected12 * spend_f).max(0.0);
        tot_val_a += val_a;
        tot_val_f += val_f;

        let seg_a = segment_of(c.r, c.f, m_score(money[i]), visits);
        let seg_f = segment_of(c.r, c.f, m_fine(fine_total[i]), visits);
        c.amount = CustomerMeasure {
            spend: a.spend,
            avg_bill: avg,
            value12: val_a,
            m: m_score(money[i]),
            segment: seg_a.to_string(),
        };
        c.fine = CustomerMeasure {
            spend: a.fine,
            avg_bill: avg_fine,
            value12: val_f,
            m: m_fine(fine_total[i]),
            segment: seg_f.to_string(),
        };
        *report.count.get_mut("amount").unwrap().entry(seg_a.to_string()).or_default() += 1;
        *report.count.get_mut("fine").unwrap().entry(seg_f.to_string()).or_default() += 1;

        let mut gs: Vec<(&str, f64)> = a.groups.iter().map(|(&k, &v)| (k, v)).collect();
        gs.sort_by(|x, y| y.1.total_cmp(&x.1));
        c.groups = gs.into_iter().take(2).map(|(k, _)| k.to_string()).collect();
        if visits >= 3 {
            if let Some((idx, &bw)) = a.days.iter().enumerate().max_by_key(|&(_, &v)| v) {
                if bw >= 2 {
                    c.weekday = WEEKDAY_NAMES[idx].to_string();
                }
            }
        }
        list.push(c);
    }

    report.total_value12.insert("amount".into(), tot_val_a);
    report.total_value12.insert("fine".into(), tot_val_f);
    list.sort_by(|a, b| b.amount.value12.total_cmp(&a.amount.value12));
    list.truncate(max_rows);
    report.list = list;
    report.repeat_rate = gaps_of_repeat.len() as f64 / rows.len() as f64;
    if !gaps_of_repeat.is_empty() {
        report.median_gap = Some(quantile(&gaps_of_repeat, 0.5));
    }

    report.baskets = baskets.len();
    let mut single = vec![0usize; group_names.len()];
    let mut both: FxHashMap<u32, usize> = FxHashMap::default();
    for g in &baskets {
        for (i, &ga) in g.iter().enumerate() {
            single[ga as usize] += 1;
            for &gb in &g[i + 1..] {
                let (lo, hi) = if group_names[ga as usize] <= group_names[gb as usize] {
                    (ga, gb)
                } else {
                    (gb, ga)
                };
                *both.entry(((lo as u32) << 16) | hi as u32).or_default() += 1;
            }
        }
    }
    let nb_total = baskets.len() as f64;
    for (pair, c) in both {
        let (ga, gb) = ((pair >> 16) as usize, (pair & 0xffff) as usize);
        let (na, nb) = (single[ga] as f64, single[gb] as f64);
        if na > 0.0 && nb > 0.0 {
            let p = ProductPair {
                a: group_names[ga].to_string(),
                b: group_names[gb].to_string(),
                bills: c,
                lift: c as f64 * nb_total / (na * nb),
                confidence: c as f64 / na.min(nb),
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

fn discover_patterns<S: BuildHasher>(
    b: &AiBook,
    sales_f: &SalesForecast,
    profit_f: &SalesForecast,
    profit_by_day: &HashMap<i32, f64, S>,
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
        let (mut best_i, mut slow_i, mut total, mut nonzero) = (0, 0, 0.0, 0);
        for (i, &v) in sales_f.weekday.iter().enumerate() {
            total += v;
            if v > sales_f.weekday[best_i] {
                best_i = i;
            }
            if v < sales_f.weekday[slow_i] {
                slow_i = i;
            }
            nonzero += usize::from(v > 0.0);
        }
        let avg = total / 7.0;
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

    let (mut s_sum, mut p_sum, mut s_cnt) = ([0.0f64; 3], [0.0f64; 3], [0usize; 3]);
    let mut day_sales: FxHashMap<i32, f64> = FxHashMap::default();
    for r in &b.bills {
        let Some(d) = r.date_day else { continue };
        if d < b.today - 365 || d >= b.today {
            continue;
        }
        *day_sales.entry(d).or_default() += sale_sign(r) * r.amount_paise as f64;
    }
    for (d, ds) in day_sales {
        let dom = ymd_of_day(d).2;
        let bucket = if dom > 20 { 2 } else if dom > 10 { 1 } else { 0 };
        s_sum[bucket] += ds;
        p_sum[bucket] += profit_by_day.get(&d).copied().unwrap_or(0.0);
        s_cnt[bucket] += 1;
    }
    let mut best_part: Option<usize> = None;
    for i in 0..3 {
        if s_cnt[i] > 0 {
            out.month_part[i] = round_to(s_sum[i] / s_cnt[i] as f64, 0);
            out.month_profit[i] = round_to(p_sum[i] / s_cnt[i] as f64, 0);
            if best_part.is_none_or(|bp| out.month_part[i] > out.month_part[bp]) {
                best_part = Some(i);
            }
        }
    }
    if let Some(bp) = best_part.filter(|_| out.month_part.iter().any(|&v| v > 0.0)) {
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

    let (mut peak_m, mut peak_v) = (String::new(), 0.0);
    for m in &sales_f.months {
        if let Some(a) = m.actual.filter(|&a| a > peak_v) {
            peak_v = a;
            peak_m = m.month.clone();
        }
    }
    if !peak_m.is_empty() && peak_v > 0.0 {
        out.peak_month = peak_m.clone();
        if peak_m.len() >= 7 {
            if let (Ok(y), Ok(mo)) = (peak_m[..4].parse::<i32>(), peak_m[5..7].parse::<usize>()) {
                if (1..=12).contains(&mo) {
                    let label = format!("{} {y:04}", SHORT_MONTHS[mo - 1]);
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
        }
    }

    let (mut rising, mut rhythms, mut top_rhythm) = (0usize, 0usize, "");
    for d in demand {
        rising += usize::from(d.trend == "rising" || d.trend == "new");
        if d.rhythm.as_ref().is_some_and(|r| r.regular) {
            rhythms += 1;
            if top_rhythm.is_empty() {
                top_rhythm = &d.name;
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
        let early_avg = stats.error_history[..half].iter().map(|e| e.pct_error).sum::<f64>() / half as f64;
        let late_avg = stats.error_history[half..].iter().map(|e| e.pct_error).sum::<f64>() / (nh - half) as f64;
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

/// past_margin is profit over sales of the last 180 days, both in money; None when either is not above zero.
fn past_margin(profit: &FxHashMap<i32, f64>, sales: &FxHashMap<i32, f64>, today: i32) -> Option<f64> {
    let since = today - 180;
    let p: f64 = profit.iter().filter(|(d, _)| **d >= since).map(|(_, v)| *v).sum();
    let s: f64 = sales.iter().filter(|(d, _)| **d >= since).map(|(_, v)| *v).sum();
    (p > 0.0 && s > 0.0).then(|| (p / s).min(1.0))
}

/// cap_profit scales a profit forecast down wherever it is above the sales forecast times the margin (and 25%):
/// each day, the next 7, 30 and 90 days and the months ahead. Without a margin it is left as it is.
fn cap_profit(pf: &mut SalesForecast, sales: &SalesForecast, margin: Option<f64>) {
    let Some(m) = margin else { return };
    let room = m * 1.25;
    let by_date: FxHashMap<&str, f64> = sales.days.iter().map(|d| (d.date.as_str(), d.value)).collect();
    for d in &mut pf.days {
        if let Some(&sv) = by_date.get(d.date.as_str()) {
            let top = (sv * room).max(0.0);
            if d.value > top {
                let k = if d.value > 0.0 { top / d.value } else { 0.0 };
                (d.value, d.low, d.high) = (top, d.low * k, d.high * k);
            }
        }
    }
    for (r, s) in [(&mut pf.next7, &sales.next7), (&mut pf.next30, &sales.next30), (&mut pf.next90, &sales.next90)] {
        let top = (s.value * room).max(0.0);
        if r.value > top {
            let k = if r.value > 0.0 { top / r.value } else { 0.0 };
            (r.value, r.low, r.high) = (top, r.low * k, r.high * k);
        }
    }
    let months: FxHashMap<&str, f64> = sales.months.iter().filter_map(|x| Some((x.month.as_str(), x.forecast?))).collect();
    for x in &mut pf.months {
        if let (Some(f), Some(&sv)) = (x.forecast, months.get(x.month.as_str())) {
            let top = (sv * room).max(0.0);
            if f > top {
                let k = if f > 0.0 { top / f } else { 0.0 };
                x.forecast = Some(top);
                x.low = x.low.map(|v| v * k);
                x.high = x.high.map(|v| v * k);
            }
        }
    }
}

pub fn profit_series_with_summary(b: &AiBook) -> (FxHashMap<i32, f64>, FxHashMap<i32, f64>, i32, f64, f64) {
    let (amt_all, fine_all) = b.profit_daily_series();
    let end = b.today - 1;
    let mut amt_day = FxHashMap::default();
    let mut fine_day = FxHashMap::default();
    let (mut first, mut today_amt, mut today_fine) = (0i32, 0.0, 0.0);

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
    (amt_day, fine_day, first, today_amt, today_fine)
}

pub async fn compute_insights(
    db: &Arc<DocDb>,
    tid: &str,
    b: &AiBook,
    unit: &str,
) -> AiInsightsResponse {
    let (cal, stats_report) =
        evaluate_past_predictions(db, tid, &b.metal, b.today, || b.build_actual_lookup()).await;

    let mut sales_by_day: [FxHashMap<i32, f64>; 3] = Default::default();
    let mut sales_first = [0i32; 3];
    let mut sales_today = [0.0f64; 3];
    let end = b.today - 1;
    for r in &b.bills {
        let Some(d) = r.date_day else { continue };
        let sgn = sale_sign(r);
        if sgn == 0.0 {
            continue;
        }
        let vals = [
            sgn * measure_of(r, "amount"),
            sgn * measure_of(r, "weight"),
            if b.imitation { 0.0 } else { sgn * measure_of(r, "fine") },
        ];
        for i in 0..3 {
            if i == 2 && b.imitation {
                continue;
            }
            if d == b.today {
                sales_today[i] += vals[i];
            } else if d <= end {
                *sales_by_day[i].entry(d).or_default() += vals[i];
                if sales_first[i] == 0 || d < sales_first[i] {
                    sales_first[i] = d;
                }
            }
        }
    }

    let (p_amt_day, p_fine_day, p_first, p_today_amt, p_today_fine) = profit_series_with_summary(b);

    let (
        mut f_amt,
        mut f_weight,
        mut pf_amt,
        f_fine_opt,
        pf_fine_opt,
        d_intel,
        mut customers,
    ) = tokio::task::block_in_place(|| {
        std::thread::scope(|s| {
            let h_fa = s.spawn(|| forecast_series(b.today, &sales_by_day[0], sales_first[0], sales_today[0]));
            let h_fw = s.spawn(|| forecast_series(b.today, &sales_by_day[1], sales_first[1], sales_today[1]));
            let h_pa = s.spawn(|| forecast_series(b.today, &p_amt_day, p_first, p_today_amt));
            let h_ff = (!b.imitation).then(|| s.spawn(|| forecast_series(b.today, &sales_by_day[2], sales_first[2], sales_today[2])));
            let h_pf = (!b.imitation).then(|| s.spawn(|| forecast_series(b.today, &p_fine_day, p_first, p_today_fine)));
            let h_in = s.spawn(|| build_intel_data(b, unit));
            let h_cu = s.spawn(|| compute_customer_report(b, 1000));
            (
                h_fa.join().unwrap(),
                h_fw.join().unwrap(),
                h_pa.join().unwrap(),
                h_ff.map(|h| h.join().unwrap()),
                h_pf.map(|h| h.join().unwrap()),
                h_in.join().unwrap(),
                h_cu.join().unwrap(),
            )
        })
    });

    // v1.76: the profit forecast is held to the shop's own margin. Its series is learned alone and can run away from
    // the sales it comes from (a few rich days, a trend carried too far); profit cannot be more of the sales than it
    // has been, so wherever it goes past the sales forecast times the margin of the last 180 days (with 25% room)
    // it is scaled back to it.
    let margin = past_margin(&p_amt_day, &sales_by_day[0], b.today);
    cap_profit(&mut pf_amt, &f_amt, margin);
    let season = ahead(f_weight.mult.as_ref(), b.today, 30, 56);
    let (mut demand, rhythms, pay_ins, buy_chances, brief) = tokio::task::block_in_place(|| {
        std::thread::scope(|s| {
            let h_dm = s.spawn(|| compute_demand(b, season));
            let h_rh = s.spawn(|| d_intel.rhythms());
            let h_py = s.spawn(|| d_intel.pay_insight());
            let h_bc = s.spawn(|| d_intel.buy_chances());
            let eng = d_intel.brief();
            (
                h_dm.join().unwrap(),
                h_rh.join().unwrap(),
                h_py.join().unwrap(),
                h_bc.join().unwrap(),
                eng,
            )
        })
    });

    let mut forecast = HashMap::new();
    let mut raw_forecast: HashMap<String, SalesForecast> = HashMap::new();
    raw_forecast.insert("amount".into(), apply_forecast_calibration(&mut f_amt, calibration_for(&cal, "sales_forecast", "amount")));
    raw_forecast.insert("weight".into(), apply_forecast_calibration(&mut f_weight, calibration_for(&cal, "sales_forecast", "weight")));
    forecast.insert("amount".into(), f_amt);
    forecast.insert("weight".into(), f_weight);

    let mut profit_forecast = HashMap::new();
    let mut raw_profit_forecast: HashMap<String, SalesForecast> = HashMap::new();
    raw_profit_forecast.insert("amount".into(), apply_forecast_calibration(&mut pf_amt, calibration_for(&cal, "profit", "amount")));
    profit_forecast.insert("amount".into(), pf_amt);

    if let (Some(mut f_fine), Some(mut pf_fine)) = (f_fine_opt, pf_fine_opt) {
        cap_profit(&mut pf_fine, &f_fine, past_margin(&p_fine_day, &sales_by_day[2], b.today));
        raw_forecast.insert("fine".into(), apply_forecast_calibration(&mut f_fine, calibration_for(&cal, "sales_forecast", "fine")));
        forecast.insert("fine".into(), f_fine);
        raw_profit_forecast.insert("fine".into(), apply_forecast_calibration(&mut pf_fine, calibration_for(&cal, "profit", "fine")));
        profit_forecast.insert("fine".into(), pf_fine);
    }

    let raw_demand_inputs: Vec<DemandInput> = demand
        .iter()
        .map(|d| DemandInput {
            id: d.id.clone(),
            name: d.name.clone(),
            next30: d.next30,
        })
        .collect();
    if let Some(d_cal) = cal.get("demand").filter(|c| c.bias != 1.0) {
        for item in &mut demand {
            item.scale(d_cal.bias);
        }
    }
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

    customers.raw_value12 = customers.total_value12.get("amount").copied().unwrap_or(0.0);
    if let Some(c_cal) = cal.get("customers").filter(|c| c.bias != 1.0) {
        for item in &mut customers.list {
            item.amount.value12 = (item.amount.value12 * c_cal.bias).max(0.0);
            item.fine.value12 = (item.fine.value12 * c_cal.bias).max(0.0);
        }
        for v in customers.total_value12.values_mut() {
            *v = (*v * c_cal.bias).max(0.0);
        }
    }
    if let Some((chances, auc)) = buy_chances {
        customers.buy_auc = Some(auc);
        for item in &mut customers.list {
            if let Some(&p) = chances.get(&item.key) {
                item.buy30 = Some(p);
            }
        }
    }
    customers.pay = pay_ins;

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
    series_patterns.insert("profit:amount".into(), profit_forecast["amount"].patterns.clone());
    if !b.imitation {
        series_patterns.insert("sales:fine".into(), forecast["fine"].patterns.clone());
        series_patterns.insert("profit:fine".into(), profit_forecast["fine"].patterns.clone());
    }

    let pbook = pattern_book(db, tid, &b.metal, &today_str, &series_patterns).await;

    let resp = AiInsightsResponse {
        metal: b.metal.clone(),
        imitation: b.imitation,
        today: today_str.clone(),
        forecast,
        profit_forecast,
        demand,
        groups,
        customers,
        engine: brief,
        statistics: stats_report,
        patterns: found_patterns,
        pattern_book: pbook,
    };

    let snapshot_json = serde_json::value::to_raw_value(&resp).ok();
    let req = PersistInsightsRequest {
        tid: tid.to_string(),
        metal: b.metal.clone(),
        today_str,
        forecast: resp.forecast.iter().map(|(k, v)| (k.clone(), to_forecast_input(v))).collect(),
        raw_forecast: raw_forecast.iter().map(|(k, v)| (k.clone(), to_forecast_input(v))).collect(),
        profit_forecast: resp.profit_forecast.iter().map(|(k, v)| (k.clone(), to_forecast_input(v))).collect(),
        raw_profit_forecast: raw_profit_forecast.iter().map(|(k, v)| (k.clone(), to_forecast_input(v))).collect(),
        demand: resp
            .demand
            .iter()
            .map(|d| DemandInput {
                id: d.id.clone(),
                name: d.name.clone(),
                next30: d.next30,
            })
            .collect(),
        raw_demand: raw_demand_inputs,
        customers_total: resp.customers.total as i64,
        customers_total_value12_amount: resp.customers.total_value12.get("amount").copied().unwrap_or(0.0),
        customers_raw_value12: resp.customers.raw_value12,
        snapshot_json,
    };
    if let Err(err) = persist_ai_insights(db, &req).await {
        tracing::warn!("persist_ai_insights failed for {tid}: {err:#}");
    }

    resp
}

/// statistics_only is the insights as a person without the full AI reads them; buyers: their role opens customers.
pub fn statistics_only(raw_json: &[u8], buyers: bool) -> Option<Vec<u8>> {
    #[derive(Deserialize)]
    struct View<'a> {
        #[serde(borrow)]
        metal: Option<&'a serde_json::value::RawValue>,
        #[serde(borrow)]
        imitation: Option<&'a serde_json::value::RawValue>,
        #[serde(borrow)]
        today: Option<&'a serde_json::value::RawValue>,
        #[serde(borrow)]
        demand: Option<&'a serde_json::value::RawValue>,
        #[serde(borrow)]
        groups: Option<&'a serde_json::value::RawValue>,
        #[serde(borrow)]
        customers: Option<&'a serde_json::value::RawValue>,
    }
    #[derive(Serialize)]
    struct Out<'a> {
        full: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        metal: Option<&'a serde_json::value::RawValue>,
        #[serde(skip_serializing_if = "Option::is_none")]
        imitation: Option<&'a serde_json::value::RawValue>,
        #[serde(skip_serializing_if = "Option::is_none")]
        today: Option<&'a serde_json::value::RawValue>,
        #[serde(skip_serializing_if = "Option::is_none")]
        demand: Option<&'a serde_json::value::RawValue>,
        #[serde(skip_serializing_if = "Option::is_none")]
        groups: Option<&'a serde_json::value::RawValue>,
        #[serde(skip_serializing_if = "Option::is_none")]
        customers: Option<&'a serde_json::value::RawValue>,
    }
    let v: View<'_> = serde_json::from_slice(raw_json).ok()?;
    serde_json::to_vec(&Out {
        full: false,
        metal: v.metal,
        imitation: v.imitation,
        today: v.today,
        demand: v.demand,
        groups: v.groups,
        customers: v.customers.filter(|_| buyers),
    })
    .ok()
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
        days: mean(leads),
        sigma: var(leads).sqrt(),
        p90: quantile(leads, 0.9),
        n: leads.len(),
        source: source.to_string(),
    }
}

fn lead_times(b: &AiBook) -> FxHashMap<String, Vec<f64>> {
    let mut by_seller: FxHashMap<&str, Vec<i32>> = FxHashMap::default();
    for r in &b.aes_bills {
        if r.type_field != "purchase" {
            if let Some(d) = r.date_day {
                by_seller.entry(r.tenant_id.as_str()).or_default().push(d);
            }
        }
    }
    for days in by_seller.values_mut() {
        days.sort_unstable();
    }
    let mut out: FxHashMap<String, Vec<f64>> = FxHashMap::default();
    for o in &b.orders {
        if o.type_field != "purchase" || o.status == "cancelled" {
            continue;
        }
        let Some(placed) = o.date_day else { continue };
        if !o.converted_id.is_empty() {
            if let Some(&got) = b.invoice_on.get(&o.converted_id) {
                out.entry(o.customer_id.clone())
                    .or_default()
                    .push((got - placed).max(0) as f64);
                continue;
            }
        }
        if !o.aes_to.is_empty() {
            if let Some(days) = by_seller.get(o.aes_to.as_str()) {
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

    #[inline]
    fn price(&self, fine_rate: i64) -> f64 {
        self.fine_pct / 10000.0 * fine_rate as f64 + self.labour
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
    let (mut touch, mut at) = (0i64, "");
    for s in &p.stocks {
        if s.weight_mg > 0 && (touch == 0 || s.added_at.as_str() > at) {
            touch = s.touch_bps;
            at = s.added_at.as_str();
        }
    }
    touch
}

async fn resolve_aes_target(db: &DocDb, from: &Company, party: &Record) -> Option<String> {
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
    (named || party.aes_ok == to.id).then_some(to.name)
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
    let mut weight_by_day: FxHashMap<i32, f64> = FxHashMap::default();
    let (mut w_first, mut w_today) = (0i32, 0.0);
    let end = b.today - 1;
    for r in &b.bills {
        let Some(d) = r.date_day else { continue };
        let v = sale_sign(r) * measure_of(r, "weight");
        if d == b.today {
            w_today += v;
        } else if d <= end {
            *weight_by_day.entry(d).or_default() += v;
            if w_first == 0 || d < w_first {
                w_first = d;
            }
        }
    }

    let ((cal, stats_report), weight_fc) = tokio::join!(
        evaluate_past_predictions(db, tid, &b.metal, b.today, || b.build_actual_lookup()),
        async {
            tokio::task::block_in_place(|| forecast_series(b.today, &weight_by_day, w_first, w_today))
        },
    );

    let season = ahead(weight_fc.mult.as_ref(), b.today, 30, 56);
    let (mut demand, leads, d_intel) = tokio::task::block_in_place(|| {
        std::thread::scope(|s| {
            let h_dm = s.spawn(|| compute_demand(b, season));
            let h_ld = s.spawn(|| lead_times(b));
            let intel = build_intel_data(b, unit);
            (h_dm.join().unwrap(), h_ld.join().unwrap(), intel)
        })
    });

    let d_bias = cal.get("demand").map_or(1.0, |c| c.bias);
    let r_bias = cal.get("reorder").map_or(1.0, |c| c.bias);
    let reorder_bias = clamp_float(0.5 * (d_bias + r_bias), 0.75, 1.35);
    if reorder_bias != 1.0 {
        for item in &mut demand {
            item.scale(reorder_bias);
        }
    }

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
        leads
            .get(vendor)
            .filter(|l| l.len() >= 2)
            .map_or_else(|| company_lead.clone(), |l| stats_of(l, "supplier"))
    };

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

    let usual = |list: &[Lot]| -> i64 {
        if list.is_empty() {
            return 0;
        }
        let mut sorted = list.to_vec();
        sorted.sort_by(|a, b| a.qty.total_cmp(&b.qty));
        let half = sorted.iter().map(|l| l.w).sum::<f64>() * 0.5;
        let mut run = 0.0;
        for l in &sorted {
            run += l.w;
            if run >= half {
                return l.qty as i64;
            }
        }
        sorted.last().unwrap().qty as i64
    };

    let shares = |m: &FxHashMap<i64, f64>| -> FxHashMap<i64, f64> {
        let total: f64 = m.values().sum();
        if total <= 0.0 {
            return FxHashMap::default();
        }
        m.iter().map(|(&t, &v)| (t, v / total)).collect()
    };

    let (items_raw, candidate_vendors) = tokio::task::block_in_place(|| {
        let mut bought: FxHashMap<&str, FxHashMap<&str, Terms>> = FxHashMap::default();
        let mut bought_group: FxHashMap<&str, FxHashMap<&str, Terms>> = FxHashMap::default();
        for r in &b.purchases {
            let Some(d) = r.date_day else { continue };
            if b.today - d > 730 || r.customer_id.is_empty() {
                continue;
            }
            for l in &r.lines {
                if !b.by_product.contains_key(&l.product_id) {
                    continue;
                }
                let pid = l.product_id.as_str();
                let cid = r.customer_id.as_str();
                let t = bought.entry(pid).or_default().entry(cid).or_default();
                t.add(l, b.today - d, 120.0);
                if r.date >= t.last_date {
                    t.last_date = r.date.clone();
                    t.last_line = l.clone();
                }
                if let Some(gkey) = b.group_of.get(pid).filter(|g| !g.is_empty()) {
                    let tg = bought_group
                        .entry(gkey.as_str())
                        .or_default()
                        .entry(cid)
                        .or_default();
                    tg.add(l, b.today - d, 120.0);
                    if r.date >= tg.last_date {
                        tg.last_date = r.date.clone();
                        tg.last_line = l.clone();
                    }
                }
            }
        }

        let mut sale: FxHashMap<&str, Terms> = FxHashMap::default();
        let mut mix: FxHashMap<&str, FxHashMap<i64, f64>> = FxHashMap::default();
        for r in &b.bills {
            let Some(d) = r.date_day else { continue };
            if sale_sign(r) <= 0.0 || b.today - d > 365 {
                continue;
            }
            let age_w = 0.5f64.powf((b.today - d) as f64 / 60.0);
            for l in &r.lines {
                if l.product_id.is_empty() {
                    continue;
                }
                sale.entry(l.product_id.as_str())
                    .or_default()
                    .add(l, b.today - d, 90.0);
                *mix.entry(l.product_id.as_str())
                    .or_default()
                    .entry(l.stock_touch())
                    .or_default() += age_w * l.net_mg() as f64;
            }
        }

        let mut ordered: FxHashMap<&str, FxHashMap<&str, Habit>> = FxHashMap::default();
        let mut order_mix: FxHashMap<&str, FxHashMap<i64, f64>> = FxHashMap::default();
        let mut lots: FxHashMap<&str, Vec<Lot>> = FxHashMap::default();
        for o in &b.orders {
            let Some(d) = o.date_day else { continue };
            if o.type_field != "purchase"
                || o.status == "cancelled"
                || o.customer_id.is_empty()
                || b.today - d > 730
            {
                continue;
            }
            let decay = 0.5f64.powf((b.today - d) as f64 / 120.0);
            let mut per: FxHashMap<&str, i64> = FxHashMap::default();
            for l in &o.lines {
                let net = l.net_mg();
                if !b.by_product.contains_key(&l.product_id) || net <= 0 {
                    continue;
                }
                let pid = l.product_id.as_str();
                *per.entry(pid).or_default() += net;
                *order_mix
                    .entry(pid)
                    .or_default()
                    .entry(l.order_touch())
                    .or_default() += decay * net as f64;
                let h = ordered
                    .entry(pid)
                    .or_default()
                    .entry(o.customer_id.as_str())
                    .or_default();
                h.line_terms.add(l, b.today - d, 120.0);
                if o.date >= h.line_terms.last_date {
                    h.line_terms.last_date = o.date.clone();
                    h.line_terms.last_line = l.clone();
                }
            }
            for (pid, qty) in per {
                let h = ordered
                    .entry(pid)
                    .or_default()
                    .entry(o.customer_id.as_str())
                    .or_default();
                h.weight += decay * qty as f64;
                h.net += qty;
                h.orders += 1;
                h.lots.push(Lot { qty: qty as f64, w: decay });
                lots.entry(pid).or_default().push(Lot { qty: qty as f64, w: decay });
                if o.date >= h.last {
                    h.last = o.date.clone();
                    h.last_qty = qty;
                }
            }
        }

        let mut vendor_ids: FxHashSet<String> = FxHashSet::default();
        let mut items = Vec::with_capacity(demand.len());
        let gram = |mg: f64| -> i64 { (mg.max(0.0) / 1000.0).ceil() as i64 * 1000 };

        for d in demand {
            let idle = d.per_day <= 0.0 && d.committed == 0 && !d.trend_on;
            if idle && !every {
                continue;
            }
            let pid = d.id.as_str();
            let mut candidates: FxHashMap<&str, (Terms, &'static str)> = FxHashMap::default();
            if let Some(m) = bought.get(pid).filter(|m| !m.is_empty()) {
                for (&cid, t) in m {
                    candidates.insert(cid, (t.clone(), "product"));
                }
            } else if let Some(g) = b.group_of.get(pid).filter(|g| !g.is_empty()) {
                if let Some(m) = bought_group.get(g.as_str()) {
                    for (&cid, t) in m {
                        candidates.insert(cid, (t.clone(), "group"));
                    }
                }
            }
            if let Some(ord_map) = ordered.get(pid) {
                for (&cid, h) in ord_map {
                    candidates
                        .entry(cid)
                        .or_insert_with(|| (h.line_terms.clone(), "orders"));
                }
            }

            let sale_terms = sale.get(pid);
            let mut vendors: Vec<VendorPick> = candidates
                .into_iter()
                .map(|(cid, (t, src))| {
                    let cname = b
                        .customers
                        .get(cid)
                        .map(|c| c.name.as_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or("Supplier")
                        .to_string();
                    let mut v = VendorPick {
                        id: cid.to_string(),
                        name: cname,
                        source: src.into(),
                        bought: if src == "orders" { 0 } else { t.net },
                        buys: if src == "orders" { 0 } else { t.lines },
                        last_date: if src == "orders" { String::new() } else { t.last_date.clone() },
                        fine_pct: round_to(t.fine_pct, 1),
                        labour: round_to(t.labour, 2),
                        lead: lead_of(cid),
                        wastage_bps: t.last_line.wastage_bps,
                        rate_paise: t.last_line.rate_paise,
                        rate_type: if t.last_line.rate_type.is_empty() {
                            "weight".into()
                        } else {
                            t.last_line.rate_type.clone()
                        },
                        score: if b.fine_rate > 0 {
                            -t.price(b.fine_rate)
                        } else {
                            -(t.fine_pct * 1e6 + t.labour)
                        },
                        ..Default::default()
                    };
                    if let Some(h) = ordered.get(pid).and_then(|m| m.get(cid)) {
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
                    v
                })
                .collect();

            vendors.sort_by(|x, y| {
                y.habit
                    .total_cmp(&x.habit)
                    .then_with(|| y.score.total_cmp(&x.score))
                    .then_with(|| x.lead.days.total_cmp(&y.lead.days))
                    .then_with(|| x.name.cmp(&y.name))
            });
            vendors.truncate(3);
            for v in &vendors {
                vendor_ids.insert(v.id.clone());
            }

            let chosen_vendor = vendors.first().cloned();
            let item_lead = chosen_vendor
                .as_ref()
                .map_or_else(|| company_lead.clone(), |v| v.lead.clone());
            let position = d.stock - d.committed + d.on_order;
            let big_l = item_lead.days.max(1.0);
            let span = (big_l.ceil() as i32) + cover;
            let daily = (1..=span).map(|t| d.at(t)).sum::<f64>() / span as f64;
            let safety =
                z * (big_l * d.sigma * d.sigma + daily * daily * item_lead.sigma * item_lead.sigma).sqrt();
            let point = daily * big_l + safety;
            let up_to = daily * (big_l + cover as f64) + safety;
            let pos_f = position as f64;
            let stockout_in = d.lasting(pos_f);

            let order_in = if pos_f <= point {
                Some(0)
            } else {
                let mut left = pos_f;
                (1..=365).find(|&t| {
                    left -= d.at(t);
                    left <= point
                })
            };

            let (mut order_by, mut plan_qty, mut qty) = (String::new(), 0i64, 0i64);
            if let Some(oin) = order_in.filter(|_| !idle) {
                order_by = day_string(b.today + oin);
                plan_qty = gram(up_to - point);
                if oin == 0 {
                    qty = gram(up_to - pos_f);
                    plan_qty = qty;
                }
            }

            let mut qty_basis = "demand".to_string();
            let usual_qty = chosen_vendor
                .as_ref()
                .filter(|v| v.orders >= 2)
                .map(|v| v.usual_qty)
                .unwrap_or_else(|| lots.get(pid).map_or(0, |l| usual(l)));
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
            } else if qty > 0 && (stockout_in.is_none_or(|so| so <= big_l) || pos_f <= safety) {
                "now"
            } else if qty > 0 {
                "soon"
            } else if order_in.is_some_and(|x| x <= 30) {
                "planned"
            } else if d.per_day > 0.0 && (d.stock as f64) > d.per_day * 180.0 {
                "over"
            } else {
                "ok"
            }
            .to_string();
            if urgency == "now" && stockout_in.is_some_and(|so| so > big_l) && pos_f > safety {
                urgency = "soon".into();
            }

            let sold_mix = mix.get(pid).map(shares).unwrap_or_default();
            let past_mix = order_mix.get(pid).map(shares).unwrap_or_default();
            let mut sales_mix: Vec<PurityShare> = sold_mix
                .iter()
                .map(|(&t, &v)| PurityShare {
                    touch_bps: t,
                    share: round_to(v, 3),
                    weight_mg: 0,
                })
                .collect();
            sales_mix.sort_by(|a, b| b.share.total_cmp(&a.share));

            let (sold_part, past_part) =
                if !sold_mix.is_empty() && !past_mix.is_empty() { (0.6, 0.4) } else { (1.0, 1.0) };
            let mut blend: FxHashMap<i64, f64> = FxHashMap::default();
            for (&t, &v) in &sold_mix {
                *blend.entry(t).or_default() += v * sold_part;
            }
            for (&t, &v) in &past_mix {
                *blend.entry(t).or_default() += v * past_part;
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
                let (mut given, klen) = (0i64, kept.len());
                for (i, (t, val)) in kept.into_iter().enumerate() {
                    let sh = if sum_s > 0.0 { val / sum_s } else { 0.0 };
                    let w = if i == klen - 1 {
                        (target_qty - given).max(0)
                    } else {
                        ((target_qty as f64 * sh / 1000.0).ceil() as i64) * 1000
                    };
                    given += w;
                    purity.push(PurityShare {
                        touch_bps: t,
                        share: round_to(sh, 3),
                        weight_mg: w,
                    });
                }
            } else if !b.imitation {
                if let Some(&idx) = b.by_product.get(pid) {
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

        let rank_of = |u: &str| match u {
            "now" => 0,
            "soon" => 1,
            "planned" => 2,
            "ok" => 3,
            "over" => 4,
            _ => 5,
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
        (items, vendor_ids)
    });

    // Resolve all candidate AES targets concurrently rather than per vendor sequentially.
    let aes_resolved: FxHashMap<String, String> = stream::iter(candidate_vendors)
        .map(|cid| async move {
            let party = b.customers.get(&cid)?;
            let an = resolve_aes_target(db, &b.company, party).await?;
            Some((cid, an))
        })
        .buffer_unordered(16)
        .filter_map(std::future::ready)
        .collect()
        .await;

    let mut items = items_raw;
    for it in &mut items {
        for v in &mut it.vendors {
            if let Some(an) = aes_resolved.get(&v.id) {
                v.on_aes = true;
                v.aes_name = an.clone();
            }
        }
        if let Some(ref mut v) = it.vendor {
            if let Some(an) = aes_resolved.get(&v.id) {
                v.on_aes = true;
                v.aes_name = an.clone();
            }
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
