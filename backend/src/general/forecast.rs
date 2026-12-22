use std::cmp::Reverse;
use std::collections::HashMap;
use std::f64::consts::SQRT_2;
use std::time::Instant;

use bson::{doc, DateTime as BsonDateTime, Document};
use chrono::{DateTime, Timelike, Utc};
use rustc_hash::{FxHashMap, FxHashSet};
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::algorithms::aimath::{mann_kendall, TrendTest};
use crate::algorithms::quant::base::{clamp, erf_approx, flat_inverse_into, mean, quantile, var};
use crate::general::book::{day_number, day_string, measure_of, sale_sign, today_number, ymd_of_day, AiBook};
use crate::docdb::DocDb;
use crate::general::insights::profit_series_with_summary;
use crate::commodities::mcx::{load_mcx_prices, mcx_symbol_for_metal, pick_active_expiry};
use crate::models::{is_zero_f64, is_zero_i64, metal_to_bson, FcPredDoc, McxDayBar};

const FC_H: usize = 64;
const Z80: f64 = 1.2816;
const FC_HORIZON_KEYS: [&str; 4] = ["day", "15d", "month", "30d"];

#[inline]
fn fin(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

#[inline]
const fn civil_day(y: i32, m: i32, d: i32) -> i32 {
    let y = y - if m <= 2 { 1 } else { 0 };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn next_month_bounds(day: i32) -> (i32, i32) {
    let (y, m, _) = ymd_of_day(day);
    let total = y * 12 + m as i32; // next month (0-based)
    let ny = total.div_euclid(12);
    let nm = total.rem_euclid(12) + 1;
    let first = civil_day(ny, nm, 1);
    let (ny2, nm2) = if nm == 12 { (ny + 1, 1) } else { (ny, nm + 1) };
    (first, civil_day(ny2, nm2, 1) - 1)
}

#[inline]
fn weekday_of_day(n: i32) -> usize {
    (n + 3).rem_euclid(7) as usize
}

fn fc_id(parts: &[&str]) -> String {
    hex::encode(&Sha256::digest(parts.join("|").as_bytes())[..12])
}

fn fc_window(key: &str, start: i32, o: i32) -> (i32, i32) {
    match key {
        "day" => (o + 2, o + 2),
        "15d" => (o + 2, o + 16),
        "30d" => (o + 2, o + 31),
        _ => {
            let (first, last) = next_month_bounds(start + o + 1);
            (first - start, last - start)
        }
    }
}

#[inline]
fn fc_bucket(h: usize) -> usize {
    if h <= 8 {
        0
    } else if h <= 16 {
        1
    } else {
        3
    }
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FcModel {
    pub key: String,
    pub name: String,
    pub weight: f64,
    pub error: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub live: Option<f64>,
    pub value: f64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FcHorizon {
    pub key: String,
    pub from: String,
    pub to: String,
    pub value: f64,
    pub low: f64,
    pub high: f64,
    pub last: f64,
    pub error: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub live: Option<f64>,
    pub hits: usize,
    pub judged: usize,
    pub bias: f64,
    pub tests: usize,
    pub models: Vec<FcModel>,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FcDay {
    pub day: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actual: Option<f64>,
    #[serde(skip_serializing_if = "is_zero_f64")]
    pub value: f64,
    #[serde(skip_serializing_if = "is_zero_f64")]
    pub low: f64,
    #[serde(skip_serializing_if = "is_zero_f64")]
    pub high: f64,
    #[serde(skip_serializing_if = "is_zero_i64")]
    pub price: i64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FcSales {
    pub ready: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reason: String,
    pub today_so_far: f64,
    pub today_value: f64,
    pub horizons: Vec<FcHorizon>,
    pub days: Vec<FcDay>,
    pub history: Vec<FcDay>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price_effect: Option<f64>,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FcPoint {
    pub at: String,
    pub p: i64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FcPrice {
    pub symbol: String,
    pub now: i64,
    pub now_at: String,
    pub expiry: String,
    pub change1: f64,
    pub change7: f64,
    pub change30: f64,
    pub vol: f64,
    pub horizons: Vec<FcHorizon>,
    pub days: Vec<FcDay>,
    pub hours: Vec<FcPoint>,
    pub past: Vec<FcPoint>,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FcMove {
    pub key: String,
    pub days: usize,
    pub index: f64,
    pub amount_index: f64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FcLag {
    pub days: i32,
    pub corr: f64,
    pub p: f64,
    pub n: usize,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FcBand {
    pub from: i64,
    pub to: i64,
    pub days: usize,
    pub weight: f64,
    pub amount: f64,
    pub bills: f64,
    pub index: f64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FcGroup {
    pub key: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
    pub from: i64,
    pub to: i64,
    pub weight: f64,
    pub amount: f64,
    pub share: f64,
    pub bills: usize,
    pub avg_price: f64,
    pub price_gap: f64,
    pub corr: f64,
    pub p: f64,
    pub lean: String,
    pub touch: f64,
    pub wastage: f64,
    pub weeks: usize,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FcRelations {
    pub ready: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reason: String,
    pub weeks: usize,
    pub corr: f64,
    pub corr_p: f64,
    pub elasticity: f64,
    pub elasticity_p: f64,
    pub r2: f64,
    pub amount_elasticity: f64,
    pub amount_elasticity_p: f64,
    pub moves: Vec<FcMove>,
    pub lags: Vec<FcLag>,
    pub bands: Vec<FcBand>,
    pub purity: Vec<FcGroup>,
    pub wastage: Vec<FcGroup>,
    pub rates: Vec<FcGroup>,
    pub rate_type: String,
    pub products: Vec<FcGroup>,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FcMonth {
    pub month: String,
    pub amount: f64,
    pub weight: f64,
    pub bills: i64,
    pub price: i64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FcPatterns {
    pub weekday: [f64; 7],
    pub weekday_weight: [f64; 7],
    pub month_part: [f64; 3],
    pub months: Vec<FcMonth>,
    pub trend: TrendTest,
    pub trend_share: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub amount_trend: Option<TrendTest>,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FcData {
    pub bills: usize,
    pub lines: usize,
    pub sale_days: usize,
    pub history_days: usize,
    pub first_day: String,
    pub products: usize,
    pub customers: usize,
    pub mcx_days: i64,
    pub mcx_hours: i64,
    pub saved: i64,
    pub statistics: i64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FcRecordRow {
    pub kind: String,
    pub measure: String,
    pub horizon: String,
    pub judged: usize,
    pub hits: usize,
    pub error: f64,
    pub bias: f64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FcRecord {
    pub saved: i64,
    pub pending: i64,
    pub judged: i64,
    pub hits: i64,
    pub accuracy: f64,
    pub streak: usize,
    pub rows: Vec<FcRecordRow>,
    pub recent: Vec<FcPredDoc>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FcReport {
    pub metal: String,
    pub imitation: bool,
    pub today: String,
    pub symbol: String,
    pub mcx_at: String,
    pub computed_at: DateTime<Utc>,
    pub ms: i64,
    pub data: FcData,
    pub sales: HashMap<String, FcSales>,
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    pub profit: HashMap<String, FcSales>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price: Option<FcPrice>,
    pub relations: FcRelations,
    pub patterns: FcPatterns,
    pub record: FcRecord,
}

struct PrefixSums {
    pref: Vec<f64>,
    pos_pref: Vec<f64>,
    pos_cnt: Vec<u32>,
}

impl PrefixSums {
    fn new(xs: &[f64]) -> Self {
        let mut pref = Vec::with_capacity(xs.len() + 1);
        let mut pos_pref = Vec::with_capacity(xs.len() + 1);
        let mut pos_cnt = Vec::with_capacity(xs.len() + 1);
        pref.push(0.0);
        pos_pref.push(0.0);
        pos_cnt.push(0);
        let (mut s, mut ps, mut pc) = (0.0, 0.0, 0u32);
        for &v in xs {
            s += v;
            if v > 0.0 {
                ps += v;
                pc += 1;
            }
            pref.push(s);
            pos_pref.push(ps);
            pos_cnt.push(pc);
        }
        Self { pref, pos_pref, pos_cnt }
    }

    #[inline]
    fn mean(&self, from: isize, to: isize) -> f64 {
        let len = self.pref.len() as isize - 1;
        if len <= 0 {
            return 0.0;
        }
        let lo = from.max(0) as usize;
        let hi = to.min(len - 1);
        if hi < lo as isize {
            return 0.0;
        }
        let hiu = hi as usize + 1;
        (self.pref[hiu] - self.pref[lo]) / (hiu - lo) as f64
    }

    #[inline]
    fn mean_pos(&self, from: isize, to: isize) -> f64 {
        let len = self.pos_pref.len() as isize - 1;
        if len <= 0 {
            return 0.0;
        }
        let lo = from.max(0) as usize;
        let hi = to.min(len - 1);
        if hi < lo as isize {
            return 0.0;
        }
        let hiu = hi as usize + 1;
        let n = self.pos_cnt[hiu] - self.pos_cnt[lo];
        if n == 0 {
            0.0
        } else {
            (self.pos_pref[hiu] - self.pos_pref[lo]) / n as f64
        }
    }
}

#[inline]
fn fc_mean(y: &[f64], from: isize, to: isize) -> f64 {
    if y.is_empty() {
        return 0.0;
    }
    let lo = from.max(0) as usize;
    let hi = to.min(y.len() as isize - 1);
    if hi < lo as isize {
        return 0.0;
    }
    let slice = &y[lo..=hi as usize];
    slice.iter().sum::<f64>() / slice.len() as f64
}

fn fc_pearson(x: &[f64], y: &[f64]) -> f64 {
    if x.len() < 3 || x.len() != y.len() {
        return 0.0;
    }
    let (mx, my) = (mean(x), mean(y));
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for (&xi, &yi) in x.iter().zip(y) {
        let (dx, dy) = (xi - mx, yi - my);
        sxy += dx * dy;
        sxx += dx * dx;
        syy += dy * dy;
    }
    if sxx <= 0.0 || syy <= 0.0 {
        0.0
    } else {
        sxy / (sxx * syy).sqrt()
    }
}

#[inline]
fn fc_corr_p(r: f64, n: usize) -> f64 {
    if n < 4 || r.abs() >= 1.0 {
        return 1.0;
    }
    let t = r * ((n - 2) as f64 / (1.0 - r * r)).sqrt();
    1.0 - erf_approx(t.abs() / SQRT_2)
}

fn flat_solve_nxn(a: &[f64], b: &[f64], n: usize, out: &mut [f64], inv: &mut [f64], aug: &mut [f64]) -> bool {
    if !flat_inverse_into(a, n, inv, aug) {
        return false;
    }
    for i in 0..n {
        out[i] = inv[i * n..(i + 1) * n]
            .iter()
            .zip(&b[..n])
            .map(|(&u, &v)| u * v)
            .sum();
    }
    true
}

fn fc_ols3(rows: &[[f64; 3]], y: &[f64]) -> Option<(f64, f64, f64)> {
    let n = rows.len();
    if n <= 5 {
        return None;
    }
    let mut xtx = [0.0; 9];
    let mut xty = [0.0; 3];
    for (row, &yi) in rows.iter().zip(y) {
        for i in 0..3 {
            xty[i] += row[i] * yi;
            for j in 0..3 {
                xtx[i * 3 + j] += row[i] * row[j];
            }
        }
    }
    let (mut inv, mut aug) = ([0.0; 9], [0.0; 18]);
    let mut beta = [0.0; 3];
    if !flat_solve_nxn(&xtx, &xty, 3, &mut beta, &mut inv, &mut aug) {
        return None;
    }
    let my = mean(y);
    let (mut rss, mut tss) = (0.0, 0.0);
    for (row, &yi) in rows.iter().zip(y) {
        let f = row[0] * beta[0] + row[1] * beta[1] + row[2] * beta[2];
        rss += (yi - f) * (yi - f);
        tss += (yi - my) * (yi - my);
    }
    let r2 = if tss > 0.0 { 1.0 - rss / tss } else { 0.0 };
    let s2 = rss / (n - 3) as f64;
    let inv11 = inv[4];
    let p1 = if inv11 > 0.0 && s2 > 0.0 {
        1.0 - erf_approx((beta[1] / (s2 * inv11).sqrt()).abs() / SQRT_2)
    } else {
        1.0
    };
    Some((beta[1], p1, r2))
}

// ---------- Sales models ----------

const FC_FEATURES: usize = 16;

struct FcRidge {
    beta: [f64; FC_FEATURES],
    mean: [f64; FC_FEATURES],
    sd: [f64; FC_FEATURES],
    scale: f64,
    price_coef: f64,
}

impl FcRidge {
    #[inline]
    fn standard(&self, x: &mut [f64; FC_FEATURES]) {
        for j in 9..FC_FEATURES {
            x[j] = if self.sd[j] > 1e-9 {
                (x[j] - self.mean[j]) / self.sd[j]
            } else {
                0.0
            };
        }
    }
}

struct FcCtx<'a> {
    start: i32,
    y: &'a [f64],
    price: &'a [f64],
    y_pref: PrefixSums,
    p_pref: PrefixSums,
    f: [f64; 7],
    ridge: Option<FcRidge>,
    beta: f64,
    has_beta: bool,
    ahead: Option<&'a (dyn Fn(i32) -> f64 + Send + Sync)>,
}

impl<'a> FcCtx<'a> {
    #[inline]
    fn wf(&self, i: isize) -> f64 {
        self.f[weekday_of_day(self.start + i as i32)]
    }

    fn deseason(&self, o: usize, mut step: impl FnMut(f64)) {
        let lo = o.saturating_sub(179);
        for i in lo..=o {
            let f = self.wf(i as isize);
            if f >= 0.05 {
                step(self.y[i] / f);
            }
        }
    }

    #[inline]
    fn o_features(&self, o: usize) -> [f64; 7] {
        let oi = o as isize;
        let mut base = [0.0; 7];
        base[0] = self.y_pref.mean(oi - 6, oi);
        base[1] = self.y_pref.mean(oi - 27, oi);
        base[2] = self.y_pref.mean(oi - 90, oi);
        let p = self.price[o];
        if p > 0.0 {
            let pm = self.p_pref.mean_pos(oi - 364, oi);
            if pm > 0.0 {
                base[4] = (p / pm).ln();
            }
            let p7 = self.price[o.saturating_sub(7)];
            if p7 > 0.0 {
                base[5] = (p / p7).ln();
            }
            let p30 = self.price[o.saturating_sub(30)];
            if p30 > 0.0 {
                base[6] = (p / p30).ln();
            }
        }
        base
    }

    #[inline]
    fn fill_h_features(&self, o: usize, h: usize, o_base: &[f64; 7], x: &mut [f64; FC_FEATURES]) {
        *x = [0.0; FC_FEATURES];
        let t = self.start + o as i32 + h as i32;
        x[0] = 1.0;
        let w = weekday_of_day(t);
        if w < 6 {
            x[1 + w] = 1.0;
        }
        let dom = ymd_of_day(t).2;
        if dom > 20 {
            x[8] = 1.0;
        } else if dom > 10 {
            x[7] = 1.0;
        }
        x[9] = o_base[0];
        x[10] = o_base[1];
        x[11] = o_base[2];
        x[12] = h.min(31) as f64;
        x[13] = o_base[4];
        x[14] = o_base[5];
        x[15] = o_base[6];
    }

    fn fit_ridge(&self, until: usize) -> Option<FcRidge> {
        let scale = self.y_pref.mean(0, until as isize);
        if until < 90 || scale <= 0.0 {
            return None;
        }
        let inv_scale = 1.0 / scale;
        let mut rows: Vec<[f64; FC_FEATURES]> = Vec::with_capacity(((until - 28) / 2 + 1) * 16);
        let mut ys: Vec<f64> = Vec::with_capacity(rows.capacity());
        let mut o = 28usize;
        while o < until {
            let o_base = self.o_features(o);
            let mut h = 1usize;
            while h <= 31 && o + h <= until {
                let mut x = [0.0; FC_FEATURES];
                self.fill_h_features(o, h, &o_base, &mut x);
                rows.push(x);
                ys.push(self.y[o + h] * inv_scale);
                h += 2;
            }
            o += 2;
        }
        if rows.len() < 150 {
            return None;
        }
        let mut r = FcRidge {
            beta: [0.0; FC_FEATURES],
            mean: [0.0; FC_FEATURES],
            sd: [0.0; FC_FEATURES],
            scale,
            price_coef: 0.0,
        };
        let n_f = rows.len() as f64;
        for row in &rows {
            for j in 9..FC_FEATURES {
                r.mean[j] += row[j];
            }
        }
        for j in 9..FC_FEATURES {
            r.mean[j] /= n_f;
        }
        for row in &rows {
            for j in 9..FC_FEATURES {
                let d = row[j] - r.mean[j];
                r.sd[j] += d * d;
            }
        }
        for j in 9..FC_FEATURES {
            r.sd[j] = (r.sd[j] / (rows.len() - 1) as f64).sqrt();
        }

        let mut xtx = [0.0; FC_FEATURES * FC_FEATURES];
        let mut xty = [0.0; FC_FEATURES];
        for (x, &yi) in rows.iter_mut().zip(&ys) {
            r.standard(x);
            for a in 0..FC_FEATURES {
                let xa = x[a];
                if xa == 0.0 {
                    continue;
                }
                xty[a] += xa * yi;
                for b in 0..FC_FEATURES {
                    xtx[a * FC_FEATURES + b] += xa * x[b];
                }
            }
        }
        let lambda = 0.002 * n_f;
        for j in 1..FC_FEATURES {
            xtx[j * FC_FEATURES + j] += lambda;
        }
        let (mut inv, mut aug) = (
            [0.0; FC_FEATURES * FC_FEATURES],
            [0.0; 2 * FC_FEATURES * FC_FEATURES],
        );
        if !flat_solve_nxn(&xtx, &xty, FC_FEATURES, &mut r.beta, &mut inv, &mut aug) {
            return None;
        }
        if r.sd[13] > 0.0 {
            r.price_coef = r.beta[13] / r.sd[13];
        }
        Some(r)
    }

    fn beta_until(&self, o: usize) -> (f64, bool) {
        if let Some((b, p, _, _)) =
            fc_elasticity(self.start, self.y, self.price, o.saturating_sub(729), o)
        {
            (clamp(b, -3.0, 3.0) * (1.0f64 - p / 0.5).max(0.0), true)
        } else {
            (0.0, false)
        }
    }
}

fn fc_weekday_factors(y: &[f64], start: i32, o: usize) -> [f64; 7] {
    let (mut sum, mut cnt, mut total, mut n) = ([0.0; 7], [0.0; 7], 0.0, 0.0);
    let lo = o.saturating_sub(181);
    for (i, &val) in y.iter().enumerate().take(o + 1).skip(lo) {
        let w = weekday_of_day(start + i as i32);
        sum[w] += val;
        cnt[w] += 1.0;
        total += val;
        n += 1.0;
    }
    let mut f = [1.0; 7];
    if n == 0.0 || total <= 0.0 {
        return f;
    }
    let mean = total / n;
    for w in 0..7 {
        if cnt[w] > 0.0 {
            let raw = sum[w] / cnt[w] / mean;
            f[w] = 1.0 + (raw - 1.0) * cnt[w] / (cnt[w] + 4.0);
        }
    }
    f
}

fn fc_same_weekday(c: &FcCtx, o: usize) -> Vec<f64> {
    (1..=FC_H)
        .map(|h| {
            let k = h.div_ceil(7);
            let (mut s, mut n) = (0.0, 0.0);
            for j in 0..4 {
                let back = 7 * (k + j);
                if o + h >= back {
                    s += c.y[o + h - back];
                    n += 1.0;
                }
            }
            if n > 0.0 { s / n } else { 0.0 }
        })
        .collect()
}

fn fc_average28(c: &FcCtx, o: usize) -> Vec<f64> {
    let oi = o as isize;
    let level = c.y_pref.mean(oi - 27, oi);
    (1..=FC_H).map(|h| level * c.wf(oi + h as isize)).collect()
}

fn fc_smoothed(c: &FcCtx, o: usize) -> Vec<f64> {
    let oi = o as isize;
    let mut level = c.y_pref.mean(oi - 179, oi - 166);
    c.deseason(o, |v| level += 0.08 * (v - level));
    (1..=FC_H)
        .map(|h| (level * c.wf(oi + h as isize)).max(0.0))
        .collect()
}

fn fc_damped_trend(c: &FcCtx, o: usize) -> Vec<f64> {
    const ALPHA: f64 = 0.12;
    const BETA: f64 = 0.02;
    const PHI: f64 = 0.9;
    let oi = o as isize;
    let mut level = c.y_pref.mean(oi - 179, oi - 166);
    let (mut trend, mut first) = (0.0, true);
    c.deseason(o, |v| {
        if first {
            first = false;
            return;
        }
        let prev = level;
        level = ALPHA * v + (1.0 - ALPHA) * (level + PHI * trend);
        trend = BETA * (level - prev) + (1.0 - BETA) * PHI * trend;
    });
    let (mut damp, mut pw) = (0.0, 1.0);
    (1..=FC_H)
        .map(|h| {
            pw *= PHI;
            damp += pw;
            ((level + damp * trend) * c.wf(oi + h as isize)).max(0.0)
        })
        .collect()
}

fn fc_ridge_path(c: &FcCtx, o: usize) -> Vec<f64> {
    let Some(ref ridge) = c.ridge else {
        return fc_average28(c, o);
    };
    let o_base = c.o_features(o);
    let mut x = [0.0; FC_FEATURES];
    (1..=FC_H)
        .map(|h| {
            c.fill_h_features(o, h, &o_base, &mut x);
            ridge.standard(&mut x);
            let v: f64 = ridge.beta.iter().zip(&x).map(|(&b, &xi)| b * xi).sum();
            (v * ridge.scale).max(0.0)
        })
        .collect()
}

fn fc_price_adjusted(c: &FcCtx, o: usize) -> Vec<f64> {
    let mut out = fc_average28(c, o);
    let p28 = c.p_pref.mean_pos(o as isize - 27, o as isize);
    if !c.has_beta || p28 <= 0.0 || c.price[o] <= 0.0 {
        return out;
    }
    for (h, slot) in out.iter_mut().enumerate() {
        let mut p = c.price[o];
        if let Some(ahead) = c.ahead {
            let v = ahead(c.start + o as i32 + (h + 1) as i32);
            if v > 0.0 {
                p = v;
            }
        }
        *slot *= clamp((c.beta * (p / p28).ln()).exp(), 0.6, 1.6);
    }
    out
}

fn fc_weeks(
    start: i32,
    y: &[f64],
    price: &[f64],
    from: usize,
    to: usize,
) -> (Vec<i32>, Vec<f64>, Vec<f64>) {
    #[derive(Default)]
    struct Wk {
        sum: f64,
        p: f64,
        np: f64,
        days: f64,
    }
    if y.is_empty() || from > to {
        return (Vec::new(), Vec::new(), Vec::new());
    }
    let mut by_week: FxHashMap<i32, Wk> = FxHashMap::default();
    for i in from..=to.min(y.len() - 1) {
        let k = (start + i as i32 + 3).div_euclid(7);
        let w = by_week.entry(k).or_default();
        w.sum += y[i];
        w.days += 1.0;
        if price[i] > 0.0 {
            w.p += price[i];
            w.np += 1.0;
        }
    }
    let mut keys: Vec<i32> = by_week
        .iter()
        .filter(|(_, w)| w.days == 7.0 && w.np >= 5.0)
        .map(|(&k, _)| k)
        .collect();
    keys.sort_unstable();
    let mut sums = Vec::with_capacity(keys.len());
    let mut prices = Vec::with_capacity(keys.len());
    for &k in &keys {
        let w = &by_week[&k];
        sums.push(w.sum);
        prices.push(w.p / w.np);
    }
    (keys, sums, prices)
}

fn fc_elasticity(
    start: i32,
    y: &[f64],
    price: &[f64],
    from: usize,
    to: usize,
) -> Option<(f64, f64, f64, usize)> {
    let (keys, sums, prices) = fc_weeks(start, y, price, from, to);
    let mut rows = Vec::with_capacity(keys.len());
    let mut ly = Vec::with_capacity(keys.len());
    for i in 0..keys.len() {
        if sums[i] > 0.0 && prices[i] > 0.0 {
            rows.push([1.0, prices[i].ln(), (keys[i] - keys[0]) as f64 / 52.0]);
            ly.push(sums[i].ln());
        }
    }
    let (b1, p1, r2) = fc_ols3(&rows, &ly)?;
    Some((b1, p1, r2, rows.len()))
}

// ---------- Live results of saved predictions ----------

#[derive(Default)]
struct FcLive {
    judged: usize,
    hits: usize,
    abs_err: f64,
    act: f64,
    pct_err: f64,
    raw: f64,
    models: FxHashMap<String, f64>,
    model_n: FxHashMap<String, usize>,
}

impl FcLive {
    fn err(&self, kind: &str) -> f64 {
        if kind == "price" {
            self.pct_err / self.judged.max(1) as f64
        } else if self.act <= 0.0 {
            1.0
        } else {
            self.abs_err / self.act
        }
    }

    fn model_err(&self, kind: &str, key: &str) -> Option<(f64, usize)> {
        let n = *self.model_n.get(key)?;
        if n == 0 {
            return None;
        }
        let sum = self.models.get(key).copied().unwrap_or(0.0);
        if kind == "price" {
            Some((sum / n as f64, n))
        } else if self.act <= 0.0 {
            Some((1.0, n))
        } else {
            Some((sum / self.act, n))
        }
    }

    fn bias(&self, kind: &str) -> f64 {
        if self.judged == 0 {
            return 1.0;
        }
        let k = self.judged as f64 / (self.judged + 10) as f64;
        if kind == "price" {
            clamp(self.raw / self.judged as f64 * k, -0.05, 0.05).exp()
        } else if self.raw <= 0.0 {
            1.0
        } else {
            clamp(1.0 + (self.act / self.raw - 1.0) * k, 0.75, 1.33)
        }
    }
}

fn bias_of(live: &FxHashMap<String, FcLive>, key: &str, kind: &str) -> f64 {
    live.get(key).map_or(1.0, |l| l.bias(kind))
}

// ---------- Sales forecast ----------

const SALES_MODEL_DEFS: [(&str, &str); 6] = [
    ("same", "Same weekday, last 4 weeks"),
    ("avg28", "28-day average"),
    ("level", "Smoothed level"),
    ("trend", "Damped trend"),
    ("ridge", "Price regression"),
    ("priceavg", "Price-adjusted average"),
];

fn eval_sales_model(m: usize, c: &FcCtx, o: usize) -> Vec<f64> {
    match m {
        0 => fc_same_weekday(c, o),
        1 => fc_average28(c, o),
        2 => fc_smoothed(c, o),
        3 => fc_damped_trend(c, o),
        4 => fc_ridge_path(c, o),
        _ => fc_price_adjusted(c, o),
    }
}

fn fc_sales_for(
    c: &mut FcCtx,
    live: &FxHashMap<String, FcLive>,
    kind: &str,
    measure: &str,
) -> FcSales {
    let t_len = c.y.len();
    let mut out = FcSales::default();
    let sale_days = c
        .y
        .iter()
        .filter(|&&v| if kind == "profit" { v != 0.0 } else { v > 0.0 })
        .count();
    if t_len < 35 || sale_days < 14 {
        out.reason =
            "Predictions start after five weeks of history with at least 14 days of sales.".into();
        return out;
    }

    const NM: usize = 6;
    struct Sample {
        hz: usize,
        sums: [f64; NM],
        act: f64,
    }
    struct DaySample {
        h: usize,
        vals: [f64; NM],
        act: f64,
    }

    let mut samples = Vec::new();
    let mut day_samples = Vec::new();
    let first = t_len.saturating_sub(273).max(56);
    let saved_ahead = c.ahead;

    let mut k = 0usize;
    let mut o = first;
    while o <= t_len - 3 {
        if k.is_multiple_of(4) {
            c.ridge = c.fit_ridge(o);
            let (b, hb) = c.beta_until(o);
            c.beta = b;
            c.has_beta = hb;
        }
        k += 1;
        c.f = fc_weekday_factors(c.y, c.start, o);
        c.ahead = None;
        let paths: Vec<Vec<f64>> = (0..NM).map(|m| eval_sales_model(m, c, o)).collect();

        for (hz, &hkey) in FC_HORIZON_KEYS.iter().enumerate() {
            let (wf, wt) = fc_window(hkey, c.start, o as i32);
            if wf < o as i32 + 1 || wt > (t_len as i32 - 1) || (wt - o as i32) > FC_H as i32 {
                continue;
            }
            let mut sums = [0.0; NM];
            let mut act = 0.0;
            for i in wf..=wt {
                act += c.y[i as usize];
                let pidx = (i - o as i32 - 1) as usize;
                for m in 0..NM {
                    sums[m] += paths[m][pidx];
                }
            }
            samples.push(Sample { hz, sums, act });
        }
        for h in 2..=31 {
            if o + h > t_len - 1 {
                break;
            }
            let vals = std::array::from_fn(|m| paths[m][h - 1]);
            day_samples.push(DaySample {
                h,
                vals,
                act: c.y[o + h],
            });
        }
        o += 3;
    }

    let mut weights = [[0.0; NM]; 4];
    let mut errs = [[0.0; NM]; 4];
    let mut tests = [0usize; 4];
    let mut ens_err = [0.0; 4];
    let mut q10 = [0.0; 4];
    let mut q90 = [0.0; 4];

    for (hz, &hkey) in FC_HORIZON_KEYS.iter().enumerate() {
        let mut abs = [0.0; NM];
        let mut act = 0.0;
        for s in samples.iter().filter(|s| s.hz == hz) {
            tests[hz] += 1;
            act += s.act;
            for m in 0..NM {
                abs[m] += (s.sums[m] - s.act).abs();
            }
        }
        let l = live.get(&format!("{kind}:{measure}:{hkey}"));
        let mut total = 0.0;
        for (m, &(mkey, _)) in SALES_MODEL_DEFS.iter().enumerate() {
            let e = if tests[hz] >= 4 && act.abs() > 0.0 {
                abs[m] / act.abs()
            } else {
                -1.0
            };
            errs[hz][m] = e;
            let mut blended = e;
            if let Some(lv) = l {
                if let Some((le, n)) = lv.model_err(kind, mkey) {
                    let lam = n as f64 / (n + 8) as f64;
                    blended = if e < 0.0 { le } else { (1.0 - lam) * e + lam * le };
                }
            }
            let w = if blended >= 0.0 {
                1.0 / blended.max(0.03).powi(2)
            } else {
                1.0
            };
            weights[hz][m] = w;
            total += w;
        }
        for w in &mut weights[hz] {
            *w /= total;
        }
        let mut ratios = Vec::new();
        let mut ens_abs = 0.0;
        for s in samples.iter().filter(|s| s.hz == hz) {
            let ens: f64 = weights[hz].iter().zip(&s.sums).map(|(&w, &sv)| w * sv).sum();
            ens_abs += (ens - s.act).abs();
            if ens > 0.0 {
                ratios.push(s.act / ens);
            }
        }
        ens_err[hz] = if tests[hz] >= 4 && act.abs() > 0.0 {
            ens_abs / act.abs()
        } else {
            -1.0
        };
        if ratios.len() >= 8 {
            q10[hz] = quantile(&ratios, 0.1);
            q90[hz] = quantile(&ratios, 0.9);
        } else {
            let e = if ens_err[hz] < 0.0 { 0.5 } else { ens_err[hz] };
            q10[hz] = (1.0 - Z80 * e).max(0.0);
            q90[hz] = 1.0 + Z80 * e;
        }
    }

    let mut r10 = [None; 4];
    let mut r90 = [None; 4];
    for b in [0usize, 1, 3] {
        let res: Vec<f64> = day_samples
            .iter()
            .filter(|d| fc_bucket(d.h) == b)
            .map(|d| d.act - weights[b].iter().zip(&d.vals).map(|(&w, &v)| w * v).sum::<f64>())
            .collect();
        if res.len() >= 10 {
            r10[b] = Some(quantile(&res, 0.1));
            r90[b] = Some(quantile(&res, 0.9));
        }
    }

    let o = t_len - 1;
    c.ahead = saved_ahead;
    c.ridge = c.fit_ridge(o);
    let (b, hb) = c.beta_until(o);
    c.beta = b;
    c.has_beta = hb;
    c.f = fc_weekday_factors(c.y, c.start, o);
    let paths: Vec<Vec<f64>> = (0..NM).map(|m| eval_sales_model(m, c, o)).collect();
    let blend = |b_idx: usize, h: usize| -> f64 {
        (0..NM).map(|m| weights[b_idx][m] * paths[m][h - 1]).sum()
    };

    out.today_value = fin(blend(0, 1) * bias_of(live, &format!("{kind}:{measure}:day"), kind));
    for (hz, &hkey) in FC_HORIZON_KEYS.iter().enumerate() {
        let (wf, wt) = fc_window(hkey, c.start, o as i32);
        let bias = bias_of(live, &format!("{kind}:{measure}:{hkey}"), kind);
        let mut h_row = FcHorizon {
            key: hkey.into(),
            from: day_string(c.start + wf),
            to: day_string(c.start + wt),
            error: fin(ens_err[hz]),
            tests: tests[hz],
            bias: fin(bias),
            ..Default::default()
        };
        let mut raw = 0.0;
        let l = live.get(&format!("{kind}:{measure}:{hkey}"));
        for (m, &(mkey, mname)) in SALES_MODEL_DEFS.iter().enumerate() {
            let v: f64 = (wf..=wt)
                .filter_map(|i| paths[m].get((i - o as i32 - 1) as usize))
                .sum();
            raw += weights[hz][m] * v;
            h_row.models.push(FcModel {
                key: mkey.into(),
                name: mname.into(),
                weight: fin(weights[hz][m]),
                error: fin(errs[hz][m]),
                live: l.and_then(|lv| lv.model_err(kind, mkey).map(|(le, _)| fin(le))),
                value: fin(v),
            });
        }
        h_row.value = fin(raw * bias);
        h_row.low = fin(h_row.value * q10[hz]);
        h_row.high = fin(h_row.value * q90[hz]);
        let ndays = (wt - wf + 1).max(0) as usize;
        h_row.last = fin(c.y[t_len.saturating_sub(ndays)..].iter().sum());
        if let Some(lv) = l.filter(|lv| lv.judged > 0) {
            h_row.live = Some(fin(lv.err(kind)));
            h_row.hits = lv.hits;
            h_row.judged = lv.judged;
        }
        out.horizons.push(h_row);
    }

    for h in 2..=31 {
        let b_idx = fc_bucket(h);
        let b_bias = bias_of(live, &format!("{kind}:{measure}:{}", FC_HORIZON_KEYS[b_idx]), kind);
        let v = blend(b_idx, h) * b_bias;
        let (mut lo, mut hi) = (v * q10[0], v * q90[0]);
        if let (Some(r_lo), Some(r_hi)) = (r10[b_idx], r90[b_idx]) {
            lo = v + r_lo * b_bias;
            if kind == "sales" {
                lo = lo.max(0.0);
            }
            hi = (v + r_hi * b_bias).max(v);
        }
        out.days.push(FcDay {
            day: day_string(c.start + o as i32 + h as i32),
            actual: None,
            value: fin(v),
            low: fin(lo),
            high: fin(hi),
            price: c
                .ahead
                .map_or(0, |af| af(c.start + o as i32 + h as i32).round() as i64),
        });
    }

    for i in t_len.saturating_sub(60)..t_len {
        out.history.push(FcDay {
            day: day_string(c.start + i as i32),
            actual: Some(c.y[i]),
            price: c.price[i].round() as i64,
            ..Default::default()
        });
    }
    if let Some(ref ridge) = c.ridge {
        if c.price[o] > 0.0 && ridge.price_coef != 0.0 {
            out.price_effect = Some(fin(ridge.price_coef * 1.01f64.ln()));
        }
    }
    out.ready = true;
    out
}

// ---------- Price forecast ----------

const PRICE_MODEL_DEFS: [(&str, &str); 4] = [
    ("last", "Last price holds"),
    ("drift", "90-day drift"),
    ("holt", "Damped trend"),
    ("revert", "Pull to 60-day average"),
];

fn eval_price_model(m: usize, lp: &[f64], o: usize) -> Vec<f64> {
    match m {
        0 => vec![lp[o]; FC_H],
        1 => {
            let mu = (lp[o] - lp[o.saturating_sub(90)]) / o.clamp(1, 90) as f64;
            (0..FC_H).map(|h| lp[o] + mu * (h + 1) as f64).collect()
        }
        2 => {
            const ALPHA: f64 = 0.4;
            const BETA: f64 = 0.03;
            const PHI: f64 = 0.97;
            let from = o.saturating_sub(179);
            let mut level = lp[from];
            let mut trend = 0.0;
            for &v in &lp[(from + 1)..=o] {
                let prev = level;
                level = ALPHA * v + (1.0 - ALPHA) * (level + PHI * trend);
                trend = BETA * (level - prev) + (1.0 - BETA) * PHI * trend;
            }
            let (mut damp, mut pw) = (0.0, 1.0);
            (0..FC_H)
                .map(|_| {
                    pw *= PHI;
                    damp += pw;
                    level + damp * trend
                })
                .collect()
        }
        _ => {
            let m = fc_mean(lp, o as isize - 59, o as isize);
            let (mut sxy, mut sxx) = (0.0, 0.0);
            for i in o.saturating_sub(119).max(1)..=o {
                let d0 = lp[i - 1] - m;
                sxy += (lp[i] - m) * d0;
                sxx += d0 * d0;
            }
            let rho = if sxx > 0.0 {
                clamp(sxy / sxx, 0.9, 0.999)
            } else {
                0.97
            };
            (0..FC_H)
                .map(|h| m + (lp[o] - m) * rho.powi((h + 1) as i32))
                .collect()
        }
    }
}

fn fc_price_window(key: &str, day: i32) -> (i32, i32) {
    match key {
        "day" => {
            let mut d = day + 1;
            while weekday_of_day(d) >= 5 {
                d += 1;
            }
            (d, d)
        }
        "15d" => (day + 15, day + 15),
        "30d" => (day + 30, day + 30),
        _ => next_month_bounds(day),
    }
}

type AheadFn = Box<dyn Fn(i32) -> f64 + Send + Sync>;

fn fc_price_for(
    closes: &[McxDayBar],
    parsed_closes: &[(i32, i64)],
    sym: &str,
    today: i32,
    live: &FxHashMap<String, FcLive>,
) -> Option<(FcPrice, AheadFn)> {
    let valid_cnt = parsed_closes.len();
    if valid_cnt < 30 {
        return None;
    }
    let first = parsed_closes[0].0;
    let n = (today - first + 1) as usize;
    if n < 30 {
        return None;
    }
    let mut raw = vec![0.0; n];
    let mut lp = vec![0.0; n];
    let mut cur = parsed_closes[0].1 as f64;
    let mut pi = 0usize;
    for i in 0..n {
        let day_i = first + i as i32;
        while pi < parsed_closes.len() && parsed_closes[pi].0 <= day_i {
            if parsed_closes[pi].0 == day_i {
                cur = parsed_closes[pi].1 as f64;
            }
            pi += 1;
        }
        raw[i] = cur;
        lp[i] = cur.ln();
    }

    let mut rets = Vec::with_capacity(60);
    for w in parsed_closes[valid_cnt.saturating_sub(61)..].windows(2) {
        rets.push((w[1].1 as f64 / w[0].1 as f64).ln());
    }
    let vol = if rets.len() >= 2 { fin(var(&rets).sqrt()) } else { 0.0 };

    const NM: usize = 4;
    struct Sample {
        hz: usize,
        logs: [f64; NM],
        act: f64,
    }
    let mut samples = Vec::new();
    let o = n - 1;
    let mut oo = o.saturating_sub(365).max(120);
    while oo <= o.saturating_sub(1) {
        let paths: Vec<Vec<f64>> = (0..NM).map(|m| eval_price_model(m, &lp, oo)).collect();
        for (hz, &hkey) in FC_HORIZON_KEYS.iter().enumerate() {
            let (wf, wt) = fc_price_window(hkey, first + oo as i32);
            if wf <= first + oo as i32 || wt - first > o as i32 || (wt - first - oo as i32) > FC_H as i32 {
                continue;
            }
            let mut logs = [0.0; NM];
            let mut act = 0.0;
            for d in wf..=wt {
                act += raw[(d - first) as usize];
                let pidx = (d - first - oo as i32 - 1) as usize;
                for m in 0..NM {
                    logs[m] += paths[m][pidx].exp();
                }
            }
            let cnt = (wt - wf + 1) as f64;
            act /= cnt;
            for lv in &mut logs {
                *lv = (*lv / cnt).ln();
            }
            samples.push(Sample { hz, logs, act });
        }
        oo += 2;
    }

    let last_exp = closes
        .iter()
        .rev()
        .find(|d| d.close_paise > 0)
        .map(|d| d.expiry.clone())
        .unwrap_or_default();
    let mut out = FcPrice {
        symbol: sym.into(),
        expiry: last_exp,
        vol,
        ..Default::default()
    };

    let mut weights = [[0.0; NM]; 4];
    let paths: Vec<Vec<f64>> = (0..NM).map(|m| eval_price_model(m, &lp, o)).collect();
    for (hz, &hkey) in FC_HORIZON_KEYS.iter().enumerate() {
        let l = live.get(&format!("price:kg:{hkey}"));
        let (mut errs, mut cnt) = ([0.0; NM], 0usize);
        for s in samples.iter().filter(|s| s.hz == hz) {
            cnt += 1;
            for m in 0..NM {
                errs[m] += (s.logs[m].exp() / s.act - 1.0).abs();
            }
        }
        let mut total = 0.0;
        for (m, &(mkey, _)) in PRICE_MODEL_DEFS.iter().enumerate() {
            let e = if cnt >= 10 { errs[m] / cnt as f64 } else { -1.0 };
            errs[m] = e;
            let mut blended = e;
            if let Some(lv) = l {
                if let Some((le, k)) = lv.model_err("price", mkey) {
                    let lam = k as f64 / (k + 8) as f64;
                    blended = if e < 0.0 { le } else { (1.0 - lam) * e + lam * le };
                }
            }
            let w = if blended >= 0.0 {
                1.0 / blended.max(0.002).powi(2)
            } else {
                1.0
            };
            weights[hz][m] = w;
            total += w;
        }
        for w in &mut weights[hz] {
            *w /= total;
        }
        let mut log_ratios = Vec::new();
        let mut ens_err = 0.0;
        for s in samples.iter().filter(|s| s.hz == hz) {
            let ens: f64 = weights[hz].iter().zip(&s.logs).map(|(&w, &lv)| w * lv).sum();
            log_ratios.push(s.act.ln() - ens);
            ens_err += (s.act / ens.exp() - 1.0).abs();
        }
        let (wf, wt) = fc_price_window(hkey, today);
        let bias = bias_of(live, &format!("price:kg:{hkey}"), "price");
        let mut h_row = FcHorizon {
            key: hkey.into(),
            from: day_string(wf),
            to: day_string(wt),
            last: fin(raw[o]),
            error: if cnt >= 10 { fin(ens_err / cnt as f64) } else { -1.0 },
            tests: cnt,
            bias: fin(bias),
            ..Default::default()
        };
        let mut log_ens = 0.0;
        for (m, &(mkey, mname)) in PRICE_MODEL_DEFS.iter().enumerate() {
            let mut v = 0.0;
            for d in wf..=wt {
                if let Some(&val) = paths[m].get((d - today - 1) as usize) {
                    v += val.exp();
                }
            }
            v /= (wt - wf + 1) as f64;
            log_ens += weights[hz][m] * v.ln();
            h_row.models.push(FcModel {
                key: mkey.into(),
                name: mname.into(),
                weight: fin(weights[hz][m]),
                error: fin(errs[m]),
                live: l.and_then(|lv| lv.model_err("price", mkey).map(|(le, _)| fin(le))),
                value: fin(v),
            });
        }
        h_row.value = fin(log_ens.exp() * bias);
        if log_ratios.len() >= 15 {
            h_row.low = fin(h_row.value * quantile(&log_ratios, 0.1).exp());
            h_row.high = fin(h_row.value * quantile(&log_ratios, 0.9).exp());
        } else {
            let spread = Z80 * vol * ((wt - today).max(0) as f64).sqrt();
            h_row.low = fin(h_row.value * (-spread).exp());
            h_row.high = fin(h_row.value * spread.exp());
        }
        if let Some(lv) = l.filter(|lv| lv.judged > 0) {
            h_row.live = Some(fin(lv.err("price")));
            h_row.hits = lv.hits;
            h_row.judged = lv.judged;
        }
        out.horizons.push(h_row);
    }

    let mut path = vec![0.0; FC_H];
    for h in 1..=FC_H {
        let b_idx = fc_bucket(h);
        let v: f64 = (0..NM).map(|m| weights[b_idx][m] * paths[m][h - 1]).sum();
        path[h - 1] = v.exp() * out.horizons[b_idx].bias;
        if h <= 30 {
            let spread = Z80 * vol * (h as f64).sqrt();
            out.days.push(FcDay {
                day: day_string(today + h as i32),
                value: fin(path[h - 1]),
                low: fin(path[h - 1] * (-spread).exp()),
                high: fin(path[h - 1] * spread.exp()),
                ..Default::default()
            });
        }
    }

    out.now = raw[o] as i64;
    out.change7 = fin(raw[o] / raw[o.saturating_sub(7)] - 1.0);
    out.change30 = fin(raw[o] / raw[o.saturating_sub(30)] - 1.0);
    if valid_cnt >= 2 && parsed_closes[valid_cnt - 2].1 > 0 {
        out.change1 = fin(
            parsed_closes[valid_cnt - 1].1 as f64 / parsed_closes[valid_cnt - 2].1 as f64 - 1.0,
        );
    }
    for (&(dn, p), bar) in parsed_closes.iter().zip(closes.iter().filter(|d| d.close_paise > 0)) {
        if dn > today - 366 {
            out.past.push(FcPoint {
                at: bar.day.clone(),
                p,
            });
        }
    }

    let ahead_fn: AheadFn = Box::new(move |day: i32| -> f64 {
        if day <= today {
            let idx = day - first;
            raw.get(idx as usize).copied().filter(|_| idx >= 0).unwrap_or(0.0)
        } else {
            let idx = ((day - today) as usize).clamp(1, FC_H) - 1;
            path[idx]
        }
    });

    Some((out, ahead_fn))
}

// ---------- Relations ----------

fn fc_groups(
    b: &AiBook,
    start: i32,
    from: usize,
    t_len: usize,
    price: &[f64],
) -> (Vec<FcGroup>, Vec<FcGroup>, Vec<FcGroup>, String, Vec<FcGroup>) {
    struct Acc<'a> {
        g: FcGroup,
        pw: f64,
        tw: f64,
        ww: f64,
        bills: FxHashSet<&'a str>,
        weeks: FxHashMap<i32, f64>,
    }
    struct LineAt<'a> {
        l: &'a crate::models::Line,
        bill: &'a str,
        i: usize,
        sign: f64,
    }

    let mut lines = Vec::new();
    let mut rate_types: FxHashMap<&str, f64> = FxHashMap::default();
    for r in &b.bills {
        let s = sale_sign(r);
        let Some(d) = r.date_day else { continue };
        if s == 0.0 || d < start + from as i32 || d >= start + t_len as i32 {
            continue;
        }
        let idx = (d - start) as usize;
        if price[idx] <= 0.0 {
            continue;
        }
        for l in &r.lines {
            if l.net_mg() == 0 && l.amount_paise == 0 {
                continue;
            }
            lines.push(LineAt {
                l,
                bill: &r.id,
                i: idx,
                sign: s,
            });
            if l.rate_paise > 0 && l.rate_type != "piece" {
                *rate_types.entry(l.rate_type.as_str()).or_default() += l.net_mg() as f64;
            }
        }
    }

    let rate_type = rate_types
        .into_iter()
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(t, _)| t.to_string())
        .unwrap_or_default();

    let mut rs: Vec<f64> = lines
        .iter()
        .filter(|x| x.l.rate_paise > 0 && x.l.rate_type == rate_type)
        .map(|x| x.l.rate_paise as f64)
        .collect();
    rs.sort_by(f64::total_cmp);
    let mut distinct = rs.clone();
    distinct.dedup();
    let exact_rates = distinct.len() <= 8;
    let rate_edges: Vec<f64> = if !exact_rates && rs.len() >= 10 {
        (0..=5).map(|q| quantile(&rs, q as f64 / 5.0)).collect()
    } else {
        Vec::new()
    };

    let (mut total_w, mut total_pw) = (0.0, 0.0);
    let mut week_total: FxHashMap<i32, f64> = FxHashMap::default();
    let mut groups: [FxHashMap<String, Acc<'_>>; 4] = Default::default();

    fn add<'a>(
        groups: &mut [FxHashMap<String, Acc<'a>>; 4],
        g_idx: usize,
        key: String,
        x: &LineAt<'a>,
        price: &[f64],
        start: i32,
        from_v: i64,
        to_v: i64,
        label: String,
    ) {
        let a = groups[g_idx].entry(key.clone()).or_insert_with(|| Acc {
            g: FcGroup {
                key,
                label,
                from: from_v,
                to: to_v,
                ..Default::default()
            },
            pw: 0.0,
            tw: 0.0,
            ww: 0.0,
            bills: FxHashSet::default(),
            weeks: FxHashMap::default(),
        });
        let w = x.l.net_mg() as f64 * x.sign;
        a.g.weight += w;
        a.g.amount += x.l.amount_paise as f64 * x.sign;
        a.pw += w * price[x.i];
        a.tw += w * x.l.touch_bps as f64;
        a.ww += w * x.l.wastage_bps as f64;
        a.bills.insert(x.bill);
        *a.weeks.entry((start + x.i as i32 + 3).div_euclid(7)).or_default() += w;
    }

    for x in &lines {
        let w = x.l.net_mg() as f64 * x.sign;
        total_w += w;
        total_pw += w * price[x.i];
        *week_total.entry((start + x.i as i32 + 3).div_euclid(7)).or_default() += w;
        if x.l.touch_bps > 0 {
            add(&mut groups, 0, x.l.touch_bps.to_string(), x, price, start, x.l.touch_bps, x.l.touch_bps, String::new());
        }
        add(&mut groups, 1, x.l.wastage_bps.to_string(), x, price, start, x.l.wastage_bps, x.l.wastage_bps, String::new());
        if exact_rates && x.l.rate_paise > 0 && x.l.rate_type == rate_type {
            add(&mut groups, 2, x.l.rate_paise.to_string(), x, price, start, x.l.rate_paise, x.l.rate_paise, String::new());
        } else if rate_edges.len() == 6 && x.l.rate_paise > 0 && x.l.rate_type == rate_type {
            let k = (1..5)
                .find(|&q| (x.l.rate_paise as f64) < rate_edges[q])
                .map_or(4, |q| q - 1);
            add(&mut groups, 2, k.to_string(), x, price, start, rate_edges[k] as i64, rate_edges[k + 1] as i64, String::new());
        }
        if !x.l.product_id.is_empty() {
            let name = b
                .by_product
                .get(&x.l.product_id)
                .map(|&idx| b.products[idx].name.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(x.l.description.as_str())
                .to_string();
            add(&mut groups, 3, x.l.product_id.clone(), x, price, start, 0, 0, name);
        }
    }

    if total_w <= 0.0 {
        return (Vec::new(), Vec::new(), Vec::new(), rate_type, Vec::new());
    }
    let avg_price = total_pw / total_w;
    let dummy_y = vec![0.0; price.len()];
    let (wkeys, _, wprices) = fc_weeks(start, &dummy_y, price, from, t_len.saturating_sub(1));
    let week_price: Vec<(i32, f64, f64)> = wkeys
        .into_iter()
        .zip(wprices)
        .filter_map(|(k, p)| week_total.get(&k).filter(|&&t| t > 0.0).map(|&t| (k, t, p.ln())))
        .collect();

    let mut finish = |g_idx: usize, most: usize, by_key: bool| -> Vec<FcGroup> {
        let mut shares = Vec::with_capacity(week_price.len());
        let mut lps = Vec::with_capacity(week_price.len());
        let mut list: Vec<FcGroup> = groups[g_idx]
            .drain()
            .filter_map(|(_, mut a)| {
                if a.g.weight <= 0.0 {
                    return None;
                }
                a.g.share = a.g.weight / total_w;
                a.g.bills = a.bills.len();
                a.g.weeks = a.weeks.len();
                a.g.avg_price = a.pw / a.g.weight;
                a.g.price_gap = a.g.avg_price / avg_price - 1.0;
                a.g.touch = a.tw / a.g.weight;
                a.g.wastage = a.ww / a.g.weight;
                shares.clear();
                lps.clear();
                for &(k, t, lp) in &week_price {
                    shares.push(a.weeks.get(&k).copied().unwrap_or(0.0) / t);
                    lps.push(lp);
                }
                a.g.corr = fin(fc_pearson(&lps, &shares));
                a.g.p = fin(fc_corr_p(a.g.corr, shares.len()));
                if shares.len() >= 12 && a.g.corr.abs() >= 0.25 && a.g.p < 0.1 {
                    a.g.lean = if a.g.corr > 0.0 { "high" } else { "low" }.into();
                }
                Some(a.g)
            })
            .collect();
        list.sort_by(|p, q| q.weight.total_cmp(&p.weight));
        list.truncate(most);
        if by_key {
            list.sort_by_key(|p| Reverse(p.from));
        }
        list
    };

    (
        finish(0, 8, true),
        finish(1, 8, true),
        finish(2, 8, true),
        rate_type,
        finish(3, 12, false),
    )
}

fn fc_relations_of(
    b: &AiBook,
    start: i32,
    weight: &[f64],
    amount: &[f64],
    bills: &[f64],
    price: &[f64],
) -> FcRelations {
    let mut rel = FcRelations::default();
    let t_len = weight.len();
    let from = t_len.saturating_sub(730);
    if price[from..].iter().filter(|&&p| p > 0.0).count() < 30 {
        rel.reason = "The relations start once a month of MCX prices overlaps your sales.".into();
        return rel;
    }

    let w_pref = PrefixSums::new(weight);
    let a_pref = PrefixSums::new(amount);

    if let Some((beta, p, r2, weeks)) =
        fc_elasticity(start, weight, price, from, t_len.saturating_sub(1))
    {
        rel.elasticity = fin(beta);
        rel.elasticity_p = fin(p);
        rel.r2 = fin(r2);
        rel.weeks = weeks;
    }
    if let Some((beta, p, _, _)) =
        fc_elasticity(start, amount, price, from, t_len.saturating_sub(1))
    {
        rel.amount_elasticity = fin(beta);
        rel.amount_elasticity_p = fin(p);
    }

    let (keys, sums, prices) = fc_weeks(start, weight, price, from, t_len.saturating_sub(1));
    let (mut lw, mut lpw) = (Vec::with_capacity(keys.len()), Vec::with_capacity(keys.len()));
    for i in 0..keys.len() {
        if sums[i] > 0.0 {
            lw.push(sums[i].ln());
            lpw.push(prices[i].ln());
        }
    }
    rel.corr = fin(fc_pearson(&lpw, &lw));
    rel.corr_p = fin(fc_corr_p(rel.corr, lw.len()));
    if rel.weeks == 0 {
        rel.weeks = lw.len();
    }

    let fw = fc_weekday_factors(weight, start, t_len - 1);
    let fa = fc_weekday_factors(amount, start, t_len - 1);
    let index = |y: &[f64], pref: &PrefixSums, f: &[f64; 7], i: usize| -> Option<f64> {
        if i < 28 {
            return None;
        }
        let base = pref.mean(i as isize - 28, i as isize - 1) * f[weekday_of_day(start + i as i32)];
        (base > 0.0).then(|| y[i] / base)
    };

    let mut moves = [
        FcMove { key: "falling".into(), ..Default::default() },
        FcMove { key: "steady".into(), ..Default::default() },
        FcMove { key: "rising".into(), ..Default::default() },
    ];
    for i in from.max(29)..t_len {
        if weekday_of_day(start + i as i32) >= 5 || price[i] <= 0.0 || price[i - 1] <= 0.0 {
            continue;
        }
        let (Some(iw), Some(ia)) = (index(weight, &w_pref, &fw, i), index(amount, &a_pref, &fa, i))
        else {
            continue;
        };
        let r = price[i] / price[i - 1] - 1.0;
        let idx = if r < -0.004 { 0 } else if r > 0.004 { 2 } else { 1 };
        moves[idx].days += 1;
        moves[idx].index += iw;
        moves[idx].amount_index += ia;
    }
    for mut m in moves {
        if m.days > 0 {
            m.index = fin(m.index / m.days as f64);
            m.amount_index = fin(m.amount_index / m.days as f64);
        }
        rel.moves.push(m);
    }

    for k in [1i32, 3, 7, 30] {
        let ku = k as usize;
        let (mut xs, mut ys) = (Vec::new(), Vec::new());
        for i in from.max(29 + ku)..t_len {
            if price[i - 1] <= 0.0 || price[i - 1 - ku] <= 0.0 {
                continue;
            }
            if let Some(iw) = index(weight, &w_pref, &fw, i) {
                xs.push(price[i - 1] / price[i - 1 - ku] - 1.0);
                ys.push(iw);
            }
        }
        let r = fin(fc_pearson(&xs, &ys));
        rel.lags.push(FcLag {
            days: k,
            corr: r,
            p: fin(fc_corr_p(r, xs.len())),
            n: xs.len(),
        });
    }

    let ps: Vec<f64> = price[from..].iter().copied().filter(|&p| p > 0.0).collect();
    let edges: [f64; 6] = std::array::from_fn(|q| quantile(&ps, q as f64 / 5.0));
    let (mut all_w, mut all_days) = (0.0, 0usize);
    let mut bands = vec![FcBand::default(); 5];
    for i in from..t_len {
        if price[i] <= 0.0 {
            continue;
        }
        let k = (1..5).find(|&q| price[i] < edges[q]).map_or(4, |q| q - 1);
        bands[k].days += 1;
        bands[k].weight += weight[i];
        bands[k].amount += amount[i];
        bands[k].bills += bills[i];
        all_w += weight[i];
        all_days += 1;
    }
    for (k, mut bd) in bands.into_iter().enumerate() {
        bd.from = edges[k] as i64;
        bd.to = edges[k + 1] as i64;
        if bd.days > 0 {
            bd.weight /= bd.days as f64;
            bd.amount /= bd.days as f64;
            bd.bills /= bd.days as f64;
            if all_w > 0.0 {
                bd.index = bd.weight / (all_w / all_days as f64);
            }
            rel.bands.push(bd);
        }
    }

    let (pu, wa, ra, rt, pr) = fc_groups(b, start, from, t_len, price);
    rel.purity = pu;
    rel.wastage = wa;
    rel.rates = ra;
    rel.rate_type = rt;
    rel.products = pr;
    rel.ready = true;
    rel
}

fn fc_patterns_of(
    today: i32,
    start: i32,
    amount: &[f64],
    weight: &[f64],
    bills: &[f64],
    price: &[f64],
) -> FcPatterns {
    let mut p = FcPatterns::default();
    let t_len = amount.len();
    let mut cnt = [0.0; 7];
    for i in t_len.saturating_sub(182)..t_len {
        let w = weekday_of_day(start + i as i32);
        p.weekday[w] += amount[i];
        p.weekday_weight[w] += weight[i];
        cnt[w] += 1.0;
    }
    for w in 0..7 {
        if cnt[w] > 0.0 {
            p.weekday[w] /= cnt[w];
            p.weekday_weight[w] /= cnt[w];
        }
    }

    let (mut part, mut part_n) = ([0.0; 3], [0.0; 3]);
    for (i, &amt) in amount.iter().enumerate().skip(t_len.saturating_sub(365)) {
        let dom = ymd_of_day(start + i as i32).2 as usize;
        let k = (dom.saturating_sub(1) / 10).min(2);
        part[k] += amt;
        part_n[k] += 1.0;
    }
    for k in 0..3 {
        if part_n[k] > 0.0 {
            p.month_part[k] = part[k] / part_n[k];
        }
    }

    #[derive(Default)]
    struct Mon {
        amount: f64,
        weight: f64,
        ps: f64,
        pn: f64,
        bills_f: f64,
    }
    let mut by_month: FxHashMap<i32, Mon> = FxHashMap::default();
    let mut order = Vec::new();
    let ym_key = |day: i32| {
        let (y, m, _) = ymd_of_day(day);
        y * 12 + (m as i32 - 1)
    };
    let today_ym = ym_key(today);
    for i in t_len.saturating_sub(400)..=t_len {
        let key = if i == t_len { today_ym } else { ym_key(start + i as i32) };
        if let std::collections::hash_map::Entry::Vacant(e) = by_month.entry(key) {
            e.insert(Mon::default());
            order.push(key);
        }
        if i < t_len {
            let mon = by_month.get_mut(&key).unwrap();
            mon.amount += amount[i];
            mon.weight += weight[i];
            mon.bills_f += bills[i];
            if price[i] > 0.0 {
                mon.ps += price[i];
                mon.pn += 1.0;
            }
        }
    }
    let keep_from = order.len().saturating_sub(12);
    for &k in &order[keep_from..] {
        let mon = by_month.remove(&k).unwrap();
        p.months.push(FcMonth {
            month: format!("{:04}-{:02}", k.div_euclid(12), k.rem_euclid(12) + 1),
            amount: mon.amount,
            weight: mon.weight,
            bills: mon.bills_f as i64,
            price: if mon.pn > 0.0 { (mon.ps / mon.pn) as i64 } else { 0 },
        });
    }

    let (mut weeks, mut amounts) = (Vec::with_capacity(26), Vec::with_capacity(26));
    let mut e = t_len;
    while e >= 7 && weeks.len() < 26 {
        weeks.push(weight[(e - 7)..e].iter().sum());
        amounts.push(amount[(e - 7)..e].iter().sum());
        e -= 7;
    }
    weeks.reverse();
    amounts.reverse();
    p.trend = mann_kendall(&weeks);
    p.trend.tau = fin(p.trend.tau);
    p.trend.p = fin(p.trend.p);
    p.trend.slope = fin(p.trend.slope);
    let m = mean(&weeks);
    if m > 0.0 {
        p.trend_share = fin(p.trend.slope / m);
    }
    let mut at = mann_kendall(&amounts);
    at.tau = fin(at.tau);
    at.p = fin(at.p);
    at.slope = fin(at.slope);
    p.amount_trend = Some(at);
    p
}

// ---------- Persistence & Live stats ----------

async fn fc_evaluate(
    db: &DocDb,
    tid: &str,
    metal: &str,
    today: i32,
    start: i32,
    series: &FxHashMap<&str, &[f64]>,
    parsed_closes: &[(i32, i64)],
) {
    let m_bson = metal_to_bson(metal);
    let today_s = day_string(today);
    let Ok(docs) = db.find_fc_pending(tid, m_bson, &today_s).await else {
        return;
    };
    if docs.is_empty() {
        return;
    }
    let price_on = |day: i32| -> f64 {
        parsed_closes
            .binary_search_by_key(&day, |&(d, _)| d)
            .map_or(0.0, |idx| parsed_closes[idx].1 as f64)
    };
    let now = BsonDateTime::from_millis(Utc::now().timestamp_millis());
    let mut updates = Vec::with_capacity(docs.len());
    for (id_key, raw, ver, d) in docs {
        let (Some(from), Some(to)) = (day_number(&d.from), day_number(&d.to)) else {
            continue;
        };
        let Ok(mut bdoc) = bson::deserialize_from_slice::<Document>(&raw) else {
            continue;
        };
        let (act, known) = match d.kind.as_str() {
            "sales" => {
                let Some(&y) = series.get(d.measure.as_str()) else {
                    continue;
                };
                let lo = (from - start).max(0) as usize;
                let hi = (to - start).min(y.len() as i32 - 1);
                let a = if hi >= lo as i32 {
                    y[lo..=hi as usize].iter().sum()
                } else {
                    0.0
                };
                (a, true)
            }
            "profit" => {
                let k = format!("profit:{}", d.measure);
                let Some(&y) = series.get(k.as_str()) else {
                    continue;
                };
                let lo = (from - start).max(0) as usize;
                let hi = (to - start).min(y.len() as i32 - 1);
                let a = if hi >= lo as i32 {
                    y[lo..=hi as usize].iter().sum()
                } else {
                    0.0
                };
                (a, true)
            }
            "price" => {
                let (mut a, mut n) = (0.0, 0.0);
                for day in from..=to {
                    let p = price_on(day);
                    if p > 0.0 {
                        a += p;
                        n += 1.0;
                    }
                }
                if n == 0.0 { (0.0, false) } else { (a / n, true) }
            }
            _ => continue,
        };
        if !known {
            if to < today - 14 {
                bdoc.insert("st", "void");
                bdoc.insert("e_at", now);
                updates.push((id_key, raw, ver, bdoc));
            }
            continue;
        }
        let e = (d.predicted - act).abs() / act.abs().max(1.0);
        let hit = act >= d.low && act <= d.high;
        bdoc.insert("st", "done");
        bdoc.insert("act", act);
        bdoc.insert("err", e);
        bdoc.insert("hit", hit);
        bdoc.insert("e_at", now);
        updates.push((id_key, raw, ver, bdoc));
    }
    if !updates.is_empty() {
        let _ = db.apply_fc_eval_batch(updates).await;
    }
}

async fn fc_live_stats(
    db: &DocDb,
    tid: &str,
    metal: &str,
) -> (FxHashMap<String, FcLive>, FcRecord) {
    let m_bson = metal_to_bson(metal);
    let mut rec = FcRecord::default();
    let (saved_res, pend_res, judg_res, hit_res, docs_res) = tokio::join!(
        db.count_fc_by_status_hit(tid, m_bson, "", None),
        db.count_fc_by_status_hit(tid, m_bson, "pending", None),
        db.count_fc_by_status_hit(tid, m_bson, "done", None),
        db.count_fc_by_status_hit(tid, m_bson, "done", Some(true)),
        db.find_fc_done(tid, m_bson, 800),
    );
    rec.saved = saved_res.unwrap_or(0);
    rec.pending = pend_res.unwrap_or(0);
    rec.judged = judg_res.unwrap_or(0);
    rec.hits = hit_res.unwrap_or(0);
    if rec.judged > 0 {
        rec.accuracy = rec.hits as f64 / rec.judged as f64;
    }

    let mut live: FxHashMap<String, FcLive> = FxHashMap::default();
    let docs = docs_res.unwrap_or_default();
    let mut streak_open = true;
    for (i, d) in docs.into_iter().enumerate() {
        if i < 20 {
            rec.recent.push(d.clone());
        }
        if d.kind == "sales" && d.measure == "amount" && d.horizon == "day" && streak_open {
            if d.hit {
                rec.streak += 1;
            } else {
                streak_open = false;
            }
        }
        let l = live
            .entry(format!("{}:{}:{}", d.kind, d.measure, d.horizon))
            .or_default();
        l.judged += 1;
        l.hits += usize::from(d.hit);
        if d.kind == "price" {
            if d.actual > 0.0 && d.raw > 0.0 {
                l.pct_err += (d.predicted / d.actual - 1.0).abs();
                l.raw += (d.actual / d.raw).ln();
            }
            if d.actual > 0.0 {
                for (m, v) in d.models {
                    *l.models.entry(m.clone()).or_default() += (v / d.actual - 1.0).abs();
                    *l.model_n.entry(m).or_default() += 1;
                }
            }
            continue;
        }
        l.abs_err += (d.predicted - d.actual).abs();
        l.act += d.actual.abs();
        l.raw += d.raw;
        for (m, v) in d.models {
            *l.models.entry(m.clone()).or_default() += (v - d.actual).abs();
            *l.model_n.entry(m).or_default() += 1;
        }
    }

    rec.rows = live
        .iter()
        .map(|(key, l)| {
            let mut parts = key.splitn(3, ':');
            let (k0, k1, k2) = (
                parts.next().unwrap_or(""),
                parts.next().unwrap_or(""),
                parts.next().unwrap_or(""),
            );
            FcRecordRow {
                kind: k0.into(),
                measure: k1.into(),
                horizon: k2.into(),
                judged: l.judged,
                hits: l.hits,
                error: l.err(k0),
                bias: l.bias(k0),
            }
        })
        .collect();
    rec.rows.sort_by_cached_key(|a| {
        let ha = FC_HORIZON_KEYS
            .iter()
            .position(|&x| x == a.horizon)
            .unwrap_or(9);
        format!("{}{}{ha}", a.kind, a.measure)
    });
    (live, rec)
}

async fn fc_save(
    db: &DocDb,
    tid: &str,
    metal: &str,
    today: &str,
    sales: &HashMap<String, FcSales>,
    profit: &HashMap<String, FcSales>,
    price: Option<&FcPrice>,
) {
    let m_bson = metal_to_bson(metal);
    let now = BsonDateTime::from_millis(Utc::now().timestamp_millis());
    let mut docs = Vec::with_capacity(24);
    let mut put = |kind: &str, measure: &str, h: &FcHorizon| {
        let mut mods = Document::new();
        for m in &h.models {
            mods.insert(&m.key, m.value);
        }
        let raw = if h.bias > 0.0 { h.value / h.bias } else { h.value };
        let id = fc_id(&[tid, metal, today, kind, measure, &h.key]);
        docs.push((
            id.clone(),
            doc! {
                "_id": &id,
                "tid": tid,
                "c": m_bson,
                "kind": kind,
                "ms": measure,
                "hz": &h.key,
                "made": today,
                "from": &h.from,
                "to": &h.to,
                "pred": h.value,
                "low": h.low,
                "high": h.high,
                "raw": raw,
                "mods": mods,
                "st": "pending",
                "c_at": now,
            },
        ));
    };
    for (measure, s) in sales.iter().filter(|(_, s)| s.ready) {
        for h in &s.horizons {
            put("sales", measure, h);
        }
    }
    for (measure, p) in profit.iter().filter(|(_, p)| p.ready) {
        for h in &p.horizons {
            put("profit", measure, h);
        }
    }
    if let Some(p) = price {
        for h in &p.horizons {
            put("price", "kg", h);
        }
    }
    if !docs.is_empty() {
        let _ = db.upsert_fc_pending_batch(docs).await;
    }
}

pub async fn active_fc_cache_kind(db: &DocDb, metal: &str, imitation: bool) -> String {
    if imitation {
        return "fc".into();
    }
    let sym = mcx_symbol_for_metal(metal);
    if sym.is_empty() {
        return "fc".into();
    }
    let today_s = day_string(today_number());
    if let Ok(doc) = db.find_mcx_expiry_doc(sym).await {
        let def = pick_active_expiry(&doc, &today_s);
        if !def.is_empty() {
            return format!("fc:{def}");
        }
    }
    "fc".into()
}

pub async fn compute_forecast(
    db: &DocDb,
    http: &reqwest::Client,
    tid: &str,
    b: &AiBook,
) -> FcReport {
    let began = Instant::now();
    let sym = if b.imitation { "" } else { mcx_symbol_for_metal(&b.metal) };
    let today = b.today;

    let mut start = today;
    for r in &b.bills {
        if let Some(d) = r.date_day {
            if d < start && d >= today - 1095 {
                start = d;
            }
        }
    }
    let t_len = (today - start).max(0) as usize;
    let mut amount = vec![0.0; t_len];
    let mut weight = vec![0.0; t_len];
    let mut bills = vec![0.0; t_len];
    let (mut today_amt, mut today_wt, mut line_count) = (0.0, 0.0, 0usize);

    for r in &b.bills {
        let s = sale_sign(r);
        let Some(d) = r.date_day else { continue };
        if d < start || d > today {
            continue;
        }
        line_count += r.lines.len();
        if d == today {
            today_amt += s * measure_of(r, "amount");
            today_wt += s * measure_of(r, "weight");
            continue;
        }
        let idx = (d - start) as usize;
        amount[idx] += s * measure_of(r, "amount");
        weight[idx] += s * measure_of(r, "weight");
        if s > 0.0 {
            bills[idx] += 1.0;
        }
    }
    let sale_days = amount.iter().filter(|&&v| v > 0.0).count();

    let ((closes, ticks), stats_cnt, mcx_days_cnt, mcx_hours_cnt, def_exp) = tokio::join!(
        async {
            if sym.is_empty() {
                (Vec::new(), Vec::new())
            } else {
                load_mcx_prices(db, http, sym, t_len.max(400)).await
            }
        },
        db.count_predictions(tid, metal_to_bson(&b.metal)),
        async {
            if sym.is_empty() { 0 } else { db.count_mcx_docs("mcx_days", "sym_1_day_-1", sym).await }
        },
        async {
            if sym.is_empty() { 0 } else { db.count_mcx_docs("mcx_ticks", "sym_1_at_-1", sym).await }
        },
        async {
            if sym.is_empty() {
                String::new()
            } else {
                db.find_mcx_expiry_doc(sym)
                    .await
                    .ok()
                    .map(|d| pick_active_expiry(&d, &day_string(today)))
                    .unwrap_or_default()
            }
        },
    );

    let parsed_closes: Vec<(i32, i64)> = closes
        .iter()
        .filter(|d| d.close_paise > 0)
        .filter_map(|d| day_number(&d.day).map(|dn| (dn, d.close_paise)))
        .collect();

    let mut price = vec![0.0; t_len];
    if !sym.is_empty() {
        let mut cur = 0.0;
        let mut j = 0usize;
        for (i, pv) in price.iter_mut().enumerate() {
            let day_i = start + i as i32;
            while j < parsed_closes.len() && parsed_closes[j].0 <= day_i {
                cur = parsed_closes[j].1 as f64;
                j += 1;
            }
            *pv = cur;
        }
    }

    let (p_amt_day, p_fine_day, _, p_today_amt, p_today_fine) = profit_series_with_summary(b);
    let mut profit_amt = vec![0.0; t_len];
    let mut profit_fine = vec![0.0; t_len];
    for i in 0..t_len {
        let d = start + i as i32;
        profit_amt[i] = p_amt_day.get(&d).copied().unwrap_or(0.0);
        profit_fine[i] = p_fine_day.get(&d).copied().unwrap_or(0.0);
    }

    let mut series: FxHashMap<&str, &[f64]> = FxHashMap::default();
    series.insert("amount", &amount);
    series.insert("weight", &weight);
    series.insert("profit:amount", &profit_amt);
    if !b.imitation {
        series.insert("profit:fine", &profit_fine);
    }

    fc_evaluate(db, tid, &b.metal, today, start, &series, &parsed_closes).await;
    let (live, mut record) = fc_live_stats(db, tid, &b.metal).await;

    let mut mcx_at = String::new();
    let (mut price_out, ahead_fn) = if !sym.is_empty() {
        match fc_price_for(&closes, &parsed_closes, sym, today, &live) {
            Some((p, af)) => (Some(p), Some(af)),
            None => (None, None),
        }
    } else {
        (None, None)
    };

    if let Some(ref mut pout) = price_out {
        if let Some(latest_t) = ticks.last() {
            let ts = latest_t.at.to_rfc3339();
            pout.now_at = ts.clone();
            mcx_at = ts;
            let tick_day_n = (latest_t.at.timestamp() + 19800).div_euclid(86400) as i32;
            let last_close_dn = parsed_closes.last().map_or(i32::MIN, |&(dn, _)| dn);
            if last_close_dn != i32::MIN
                && tick_day_n > last_close_dn
                && (def_exp.is_empty() || latest_t.expiry == def_exp)
            {
                pout.now = latest_t.price_paise;
            }
            if !latest_t.expiry.is_empty() {
                pout.expiry = latest_t.expiry.clone();
            }
        }
        if !def_exp.is_empty() {
            pout.expiry = def_exp.clone();
        }
        let cutoff = Utc::now() - chrono::Duration::days(7);
        for h in &ticks {
            if h.at >= cutoff && (def_exp.is_empty() || h.expiry == def_exp) {
                let trunc = h
                    .at
                    .with_minute(0)
                    .and_then(|d| d.with_second(0))
                    .and_then(|d| d.with_nanosecond(0))
                    .unwrap_or(h.at);
                pout.hours.push(FcPoint {
                    at: trunc.to_rfc3339(),
                    p: h.price_paise,
                });
            }
        }
    } else if let Some(latest_t) = ticks.last() {
        mcx_at = latest_t.at.to_rfc3339();
    }

    let ahead_ref = ahead_fn.as_deref();
    let run_one = |y: &[f64], kind: &str, measure: &str, today_so_far: f64| -> FcSales {
        let mut ctx = FcCtx {
            start,
            y,
            price: &price,
            y_pref: PrefixSums::new(y),
            p_pref: PrefixSums::new(&price),
            f: [1.0; 7],
            ridge: None,
            beta: 0.0,
            has_beta: false,
            ahead: ahead_ref,
        };
        let mut fs = fc_sales_for(&mut ctx, &live, kind, measure);
        fs.today_so_far = today_so_far;
        fs
    };

    let do_wt = weight.iter().any(|&v| v != 0.0);
    let do_p_amt = profit_amt.iter().any(|&v| v != 0.0);
    let do_p_fine = !b.imitation && profit_fine.iter().any(|&v| v != 0.0);

    let (sales_map, profit_map, relations, patterns) = tokio::task::block_in_place(|| {
        std::thread::scope(|s| {
            let h_sa = s.spawn(|| run_one(&amount, "sales", "amount", today_amt));
            let h_sw = do_wt.then(|| s.spawn(|| run_one(&weight, "sales", "weight", today_wt)));
            let h_pa = do_p_amt.then(|| s.spawn(|| run_one(&profit_amt, "profit", "amount", p_today_amt)));
            let h_pf = do_p_fine.then(|| s.spawn(|| run_one(&profit_fine, "profit", "fine", p_today_fine)));
            let h_rel = s.spawn(|| {
                if !sym.is_empty() && t_len > 0 {
                    fc_relations_of(b, start, &weight, &amount, &bills, &price)
                } else {
                    FcRelations {
                        reason: "This metal follows no MCX contract, so there is no price to relate.".into(),
                        ..Default::default()
                    }
                }
            });
            let pat = if t_len > 0 {
                fc_patterns_of(today, start, &amount, &weight, &bills, &price)
            } else {
                FcPatterns::default()
            };

            let mut sm = HashMap::new();
            sm.insert("amount".into(), h_sa.join().unwrap());
            if let Some(h) = h_sw {
                sm.insert("weight".into(), h.join().unwrap());
            }
            let mut pm = HashMap::new();
            if let Some(h) = h_pa {
                pm.insert("amount".into(), h.join().unwrap());
            }
            if let Some(h) = h_pf {
                pm.insert("fine".into(), h.join().unwrap());
            }
            (sm, pm, h_rel.join().unwrap(), pat)
        })
    });

    let today_str = day_string(today);
    fc_save(db, tid, &b.metal, &today_str, &sales_map, &profit_map, price_out.as_ref()).await;

    let m_bson = metal_to_bson(&b.metal);
    let (saved2, pend2) = tokio::join!(
        db.count_fc_by_status_hit(tid, m_bson, "", None),
        db.count_fc_by_status_hit(tid, m_bson, "pending", None),
    );
    record.saved = saved2.unwrap_or(record.saved);
    record.pending = pend2.unwrap_or(record.pending);

    FcReport {
        metal: b.metal.clone(),
        imitation: b.imitation,
        today: today_str,
        symbol: sym.into(),
        mcx_at,
        computed_at: Utc::now(),
        ms: began.elapsed().as_millis() as i64,
        data: FcData {
            bills: b.bills.len(),
            lines: line_count,
            sale_days,
            history_days: t_len,
            first_day: day_string(start),
            products: b.products.len(),
            customers: b.customers.len(),
            mcx_days: mcx_days_cnt,
            mcx_hours: mcx_hours_cnt,
            saved: record.saved,
            statistics: stats_cnt.unwrap_or(0),
        },
        sales: sales_map,
        profit: profit_map,
        price: price_out,
        relations,
        patterns,
        record,
    }
}
