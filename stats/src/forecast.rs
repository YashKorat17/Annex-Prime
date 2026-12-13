use std::collections::{HashMap, HashSet};
use std::time::Instant;

use bson::{doc, Bson, DateTime as BsonDateTime, Document};
use chrono::{DateTime, Datelike, NaiveDate, TimeZone, Timelike, Utc};
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::algorithms::aimath::{mann_kendall, mean_slice, TrendTest};
use crate::algorithms::quant::base::{clamp, erf_approx, quantile, var};
use crate::book::{day_number, day_string, ist_zone, measure_of, sale_sign, today_number, AiBook};
use crate::docdb::{doc_f64, DocDb};
use crate::insights::profit_series_with_summary;
use crate::mcx::{load_mcx_prices, mcx_symbol_for_metal, pick_active_expiry};
use crate::models::{metal_to_bson, FcPredDoc, McxDayBar};

const FC_H: usize = 64;
const Z80: f64 = 1.2816;
const FC_HORIZON_KEYS: [&str; 4] = ["day", "15d", "month", "30d"];

fn fin(v: f64) -> f64 {
    if v.is_finite() {
        v
    } else {
        0.0
    }
}

fn day_time(n: i32) -> DateTime<Utc> {
    Utc.timestamp_opt(n as i64 * 86400, 0)
        .single()
        .unwrap_or_else(Utc::now)
}

fn weekday_of_day(n: i32) -> usize {
    (((n + 3) % 7 + 7) % 7) as usize
}

fn fc_id(parts: &[&str]) -> String {
    let joined = parts.join("|");
    let digest = Sha256::digest(joined.as_bytes());
    hex::encode(&digest[..12])
}

fn fc_window(key: &str, start: i32, o: i32) -> (i32, i32) {
    match key {
        "day" => (o + 2, o + 2),
        "15d" => (o + 2, o + 16),
        "30d" => (o + 2, o + 31),
        _ => {
            let t = day_time(start + o + 1);
            let total = t.year() * 12 + t.month() as i32; // next month zero-based
            let ny = total.div_euclid(12);
            let nm = (total.rem_euclid(12) + 1) as u32;
            let first = NaiveDate::from_ymd_opt(ny, nm, 1).unwrap();
            let last = if nm == 12 {
                NaiveDate::from_ymd_opt(ny + 1, 1, 1).unwrap()
            } else {
                NaiveDate::from_ymd_opt(ny, nm + 1, 1).unwrap()
            }
            .pred_opt()
            .unwrap();
            let epoch = NaiveDate::from_ymd_opt(1970, 1, 1).unwrap();
            (
                (first - epoch).num_days() as i32 - start,
                (last - epoch).num_days() as i32 - start,
            )
        }
    }
}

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
    #[serde(skip_serializing_if = "crate::models::is_zero_f64")]
    pub value: f64,
    #[serde(skip_serializing_if = "crate::models::is_zero_f64")]
    pub low: f64,
    #[serde(skip_serializing_if = "crate::models::is_zero_f64")]
    pub high: f64,
    #[serde(skip_serializing_if = "is_zero_i64")]
    pub price: i64,
}

fn is_zero_i64(v: &i64) -> bool {
    *v == 0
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

// ---------- Small statistics ----------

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
    slice.iter().sum::<f64>() / (slice.len() as f64)
}

fn fc_mean_pos(y: &[f64], from: isize, to: isize) -> f64 {
    if y.is_empty() {
        return 0.0;
    }
    let lo = from.max(0) as usize;
    let hi = to.min(y.len() as isize - 1);
    if hi < lo as isize {
        return 0.0;
    }
    let mut s = 0.0;
    let mut n = 0usize;
    for &v in &y[lo..=hi as usize] {
        if v > 0.0 {
            s += v;
            n += 1;
        }
    }
    if n == 0 {
        0.0
    } else {
        s / (n as f64)
    }
}

fn fc_pearson(x: &[f64], y: &[f64]) -> f64 {
    if x.len() < 3 || x.len() != y.len() {
        return 0.0;
    }
    let mx = mean_slice(x);
    let my = mean_slice(y);
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for i in 0..x.len() {
        sxy += (x[i] - mx) * (y[i] - my);
        sxx += (x[i] - mx) * (x[i] - mx);
        syy += (y[i] - my) * (y[i] - my);
    }
    if sxx <= 0.0 || syy <= 0.0 {
        0.0
    } else {
        sxy / (sxx * syy).sqrt()
    }
}

fn fc_corr_p(r: f64, n: usize) -> f64 {
    if n < 4 || r.abs() >= 1.0 {
        return 1.0;
    }
    let t = r * (((n - 2) as f64) / (1.0 - r * r)).sqrt();
    1.0 - erf_approx(t.abs() / std::f64::consts::SQRT_2)
}

fn fc_solve(a: &[Vec<f64>], b: &[f64]) -> Option<Vec<f64>> {
    let n = b.len();
    let mut m: Vec<Vec<f64>> = a
        .iter()
        .enumerate()
        .map(|(i, row)| {
            let mut r = row.clone();
            r.push(b[i]);
            r
        })
        .collect();
    for col in 0..n {
        let mut p = col;
        for r in (col + 1)..n {
            if m[r][col].abs() > m[p][col].abs() {
                p = r;
            }
        }
        if m[p][col].abs() < 1e-12 {
            return None;
        }
        m.swap(col, p);
        for r in 0..n {
            if r == col {
                continue;
            }
            let f = m[r][col] / m[col][col];
            for c in col..=n {
                m[r][c] -= f * m[col][c];
            }
        }
    }
    Some((0..n).map(|i| m[i][n] / m[i][i]).collect())
}

fn fc_ols(x: &[Vec<f64>], y: &[f64]) -> Option<(Vec<f64>, Vec<f64>, f64)> {
    let n = x.len();
    let k = x.first().map(|r| r.len()).unwrap_or(0);
    if n <= k + 2 || k == 0 {
        return None;
    }
    let mut xtx = vec![vec![0.0; k]; k];
    let mut xty = vec![0.0; k];
    for (r, row) in x.iter().enumerate() {
        for i in 0..k {
            xty[i] += row[i] * y[r];
            for j in 0..k {
                xtx[i][j] += row[i] * row[j];
            }
        }
    }
    let beta = fc_solve(&xtx, &xty)?;
    let my = mean_slice(y);
    let (mut rss, mut tss) = (0.0, 0.0);
    for (r, row) in x.iter().enumerate() {
        let f: f64 = row.iter().zip(&beta).map(|(a, b)| a * b).sum();
        rss += (y[r] - f) * (y[r] - f);
        tss += (y[r] - my) * (y[r] - my);
    }
    let r2 = if tss > 0.0 { 1.0 - rss / tss } else { 0.0 };
    let s2 = rss / ((n - k) as f64);
    let mut p = vec![1.0; k];
    for j in 0..k {
        let mut e = vec![0.0; k];
        e[j] = 1.0;
        if let Some(col) = fc_solve(&xtx, &e) {
            if col[j] > 0.0 && s2 > 0.0 {
                p[j] = 1.0 - erf_approx((beta[j] / (s2 * col[j]).sqrt()).abs() / std::f64::consts::SQRT_2);
            }
        }
    }
    Some((beta, p, r2))
}

// ---------- Sales models ----------

const FC_FEATURES: usize = 16;

struct FcRidge {
    beta: Vec<f64>,
    mean: [f64; FC_FEATURES],
    sd: [f64; FC_FEATURES],
    scale: f64,
    price_coef: f64,
}

impl FcRidge {
    fn standard(&self, x: &mut [f64; FC_FEATURES]) {
        for j in 9..FC_FEATURES {
            if self.sd[j] > 1e-9 {
                x[j] = (x[j] - self.mean[j]) / self.sd[j];
            } else {
                x[j] = 0.0;
            }
        }
    }
}

struct FcCtx<'a> {
    start: i32,
    y: &'a [f64],
    price: &'a [f64],
    f: [f64; 7],
    ridge: Option<FcRidge>,
    beta: f64,
    has_beta: bool,
    ahead: Option<&'a (dyn Fn(i32) -> f64 + Send + Sync)>,
}

impl<'a> FcCtx<'a> {
    fn wf(&self, i: isize) -> f64 {
        self.f[weekday_of_day(self.start + i as i32)]
    }

    fn deseason(&self, o: usize, mut step: impl FnMut(f64)) {
        let lo = (o as isize - 179).max(0) as usize;
        for i in lo..=o {
            let f = self.wf(i as isize);
            if f >= 0.05 {
                step(self.y[i] / f);
            }
        }
    }

    fn features(&self, o: usize, h: usize, x: &mut [f64; FC_FEATURES]) {
        *x = [0.0; FC_FEATURES];
        let t = self.start + o as i32 + h as i32;
        x[0] = 1.0;
        let w = weekday_of_day(t);
        if w < 6 {
            x[1 + w] = 1.0;
        }
        let dom = day_time(t).day();
        if dom > 20 {
            x[8] = 1.0;
        } else if dom > 10 {
            x[7] = 1.0;
        }
        let oi = o as isize;
        x[9] = fc_mean(self.y, oi - 6, oi);
        x[10] = fc_mean(self.y, oi - 27, oi);
        x[11] = fc_mean(self.y, oi - 90, oi);
        x[12] = (h.min(31)) as f64;
        let p = self.price[o];
        if p > 0.0 {
            let pm = fc_mean_pos(self.price, oi - 364, oi);
            if pm > 0.0 {
                x[13] = (p / pm).ln();
            }
            let p7 = self.price[o.saturating_sub(7)];
            if p7 > 0.0 {
                x[14] = (p / p7).ln();
            }
            let p30 = self.price[o.saturating_sub(30)];
            if p30 > 0.0 {
                x[15] = (p / p30).ln();
            }
        }
    }

    fn fit_ridge(&self, until: usize) -> Option<FcRidge> {
        let scale = fc_mean(self.y, 0, until as isize);
        if until < 90 || scale <= 0.0 {
            return None;
        }
        let mut rows: Vec<[f64; FC_FEATURES]> = Vec::new();
        let mut ys: Vec<f64> = Vec::new();
        let mut o = 28usize;
        while o < until {
            let mut h = 1usize;
            while h <= 31 && o + h <= until {
                let mut x = [0.0; FC_FEATURES];
                self.features(o, h, &mut x);
                rows.push(x);
                ys.push(self.y[o + h] / scale);
                h += 2;
            }
            o += 2;
        }
        if rows.len() < 150 {
            return None;
        }
        let mut r = FcRidge {
            beta: Vec::new(),
            mean: [0.0; FC_FEATURES],
            sd: [0.0; FC_FEATURES],
            scale,
            price_coef: 0.0,
        };
        for j in 9..FC_FEATURES {
            let col: Vec<f64> = rows.iter().map(|x| x[j]).collect();
            r.mean[j] = mean_slice(&col);
            r.sd[j] = var(&col).sqrt();
        }
        let mut xtx = vec![vec![0.0; FC_FEATURES]; FC_FEATURES];
        let mut xty = vec![0.0; FC_FEATURES];
        for (i, x) in rows.iter_mut().enumerate() {
            r.standard(x);
            for a in 0..FC_FEATURES {
                xty[a] += x[a] * ys[i];
                for b in 0..FC_FEATURES {
                    xtx[a][b] += x[a] * x[b];
                }
            }
        }
        let lambda = 0.002 * (rows.len() as f64);
        for row in xtx.iter_mut().skip(1) {
            row[1] += 0.0;
        }
        for (j, row) in xtx.iter_mut().enumerate().skip(1) {
            row[j] += lambda;
        }
        r.beta = fc_solve(&xtx, &xty)?;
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
    let mut sum = [0.0; 7];
    let mut cnt = [0.0; 7];
    let mut total = 0.0;
    let mut n = 0.0;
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
    let mut out = vec![0.0; FC_H];
    for h in 1..=FC_H {
        let k = h.div_ceil(7);
        let mut s = 0.0;
        let mut n = 0.0;
        for j in 0..4 {
            let back = 7 * (k + j);
            if o + h >= back {
                s += c.y[o + h - back];
                n += 1.0;
            }
        }
        if n > 0.0 {
            out[h - 1] = s / n;
        }
    }
    out
}

fn fc_average28(c: &FcCtx, o: usize) -> Vec<f64> {
    let oi = o as isize;
    let level = fc_mean(c.y, oi - 27, oi);
    (1..=FC_H).map(|h| level * c.wf(oi + h as isize)).collect()
}

fn fc_smoothed(c: &FcCtx, o: usize) -> Vec<f64> {
    let oi = o as isize;
    let mut level = fc_mean(c.y, oi - 179, oi - 166);
    c.deseason(o, |v| {
        level += 0.08 * (v - level);
    });
    (1..=FC_H)
        .map(|h| (level * c.wf(oi + h as isize)).max(0.0))
        .collect()
}

fn fc_damped_trend(c: &FcCtx, o: usize) -> Vec<f64> {
    const ALPHA: f64 = 0.12;
    const BETA: f64 = 0.02;
    const PHI: f64 = 0.9;
    let oi = o as isize;
    let mut level = fc_mean(c.y, oi - 179, oi - 166);
    let mut trend = 0.0;
    let mut first = true;
    c.deseason(o, |v| {
        if first {
            first = false;
            return;
        }
        let prev = level;
        level = ALPHA * v + (1.0 - ALPHA) * (level + PHI * trend);
        trend = BETA * (level - prev) + (1.0 - BETA) * PHI * trend;
    });
    let mut out = Vec::with_capacity(FC_H);
    let mut damp = 0.0;
    for h in 1..=FC_H {
        damp += PHI.powi(h as i32);
        out.push(((level + damp * trend) * c.wf(oi + h as isize)).max(0.0));
    }
    out
}

fn fc_ridge_path(c: &FcCtx, o: usize) -> Vec<f64> {
    let Some(ref ridge) = c.ridge else {
        return fc_average28(c, o);
    };
    let mut out = Vec::with_capacity(FC_H);
    let mut x = [0.0; FC_FEATURES];
    for h in 1..=FC_H {
        c.features(o, h, &mut x);
        ridge.standard(&mut x);
        let v: f64 = ridge.beta.iter().zip(x.iter()).map(|(b, xi)| b * xi).sum();
        out.push((v * ridge.scale).max(0.0));
    }
    out
}

fn fc_price_adjusted(c: &FcCtx, o: usize) -> Vec<f64> {
    let mut out = fc_average28(c, o);
    let p28 = fc_mean_pos(c.price, o as isize - 27, o as isize);
    if !c.has_beta || p28 <= 0.0 || c.price[o] <= 0.0 {
        return out;
    }
    for h in 1..=FC_H {
        let mut p = c.price[o];
        if let Some(ahead) = c.ahead {
            let v = ahead(c.start + o as i32 + h as i32);
            if v > 0.0 {
                p = v;
            }
        }
        out[h - 1] *= clamp((c.beta * (p / p28).ln()).exp(), 0.6, 1.6);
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
    let mut by_week: HashMap<i32, Wk> = HashMap::new();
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
    let mut x = Vec::new();
    let mut ly = Vec::new();
    for i in 0..keys.len() {
        if sums[i] > 0.0 && prices[i] > 0.0 {
            x.push(vec![
                1.0,
                prices[i].ln(),
                ((keys[i] - keys[0]) as f64) / 52.0,
            ]);
            ly.push(sums[i].ln());
        }
    }
    if x.len() < 12 {
        return None;
    }
    let (b, ps, r2) = fc_ols(&x, &ly)?;
    Some((b[1], ps[1], r2, x.len()))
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
    models: HashMap<String, f64>,
    model_n: HashMap<String, usize>,
}

impl FcLive {
    fn err(&self, kind: &str) -> f64 {
        if kind == "price" {
            self.pct_err / (self.judged.max(1) as f64)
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
            Some((sum / (n as f64), n))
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
        let k = (self.judged as f64) / ((self.judged + 10) as f64);
        if kind == "price" {
            clamp(self.raw / (self.judged as f64) * k, -0.05, 0.05).exp()
        } else if self.raw <= 0.0 {
            1.0
        } else {
            clamp(1.0 + (self.act / self.raw - 1.0) * k, 0.75, 1.33)
        }
    }
}

fn bias_of(live: &HashMap<String, FcLive>, key: &str, kind: &str) -> f64 {
    live.get(key).map(|l| l.bias(kind)).unwrap_or(1.0)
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
    live: &HashMap<String, FcLive>,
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

    let n_m = SALES_MODEL_DEFS.len();
    struct Sample {
        hz: usize,
        sums: Vec<f64>,
        act: f64,
    }
    struct DaySample {
        h: usize,
        vals: Vec<f64>,
        act: f64,
    }

    let mut samples: Vec<Sample> = Vec::new();
    let mut day_samples: Vec<DaySample> = Vec::new();
    let first = (t_len.saturating_sub(3 + 270)).max(56);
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
        let paths: Vec<Vec<f64>> = (0..n_m).map(|m| eval_sales_model(m, c, o)).collect();

        for (hz, &hkey) in FC_HORIZON_KEYS.iter().enumerate() {
            let (wf, wt) = fc_window(hkey, c.start, o as i32);
            if wf < o as i32 + 1 || wt > (t_len as i32 - 1) || (wt - o as i32) > FC_H as i32 {
                continue;
            }
            let mut sums = vec![0.0; n_m];
            let mut act = 0.0;
            for i in wf..=wt {
                let iu = i as usize;
                act += c.y[iu];
                let pidx = (i - o as i32 - 1) as usize;
                for m in 0..n_m {
                    sums[m] += paths[m][pidx];
                }
            }
            samples.push(Sample { hz, sums, act });
        }
        for h in 2..=31 {
            if o + h > t_len - 1 {
                break;
            }
            let vals: Vec<f64> = (0..n_m).map(|m| paths[m][h - 1]).collect();
            day_samples.push(DaySample {
                h,
                vals,
                act: c.y[o + h],
            });
        }
        o += 3;
    }

    let mut weights = vec![vec![0.0; n_m]; FC_HORIZON_KEYS.len()];
    let mut errs = vec![vec![0.0; n_m]; FC_HORIZON_KEYS.len()];
    let mut tests = vec![0usize; FC_HORIZON_KEYS.len()];
    let mut ens_err = vec![0.0; FC_HORIZON_KEYS.len()];
    let mut q10 = vec![0.0; FC_HORIZON_KEYS.len()];
    let mut q90 = vec![0.0; FC_HORIZON_KEYS.len()];

    for (hz, &hkey) in FC_HORIZON_KEYS.iter().enumerate() {
        let mut abs = vec![0.0; n_m];
        let mut act = 0.0;
        for s in samples.iter().filter(|s| s.hz == hz) {
            tests[hz] += 1;
            act += s.act;
            for m in 0..n_m {
                abs[m] += (s.sums[m] - s.act).abs();
            }
        }
        let l = live.get(&format!("{kind}:{measure}:{hkey}"));
        let mut total = 0.0;
        for (m, &(mkey, _)) in SALES_MODEL_DEFS.iter().enumerate() {
            let mut e = -1.0;
            if tests[hz] >= 4 && act.abs() > 0.0 {
                e = abs[m] / act.abs();
            }
            errs[hz][m] = e;
            let mut blended = e;
            if let Some(lv) = l {
                if let Some((le, n)) = lv.model_err(kind, mkey) {
                    let lam = (n as f64) / ((n + 8) as f64);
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
            let ens: f64 = weights[hz].iter().zip(&s.sums).map(|(w, sv)| w * sv).sum();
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

    let mut r10: HashMap<usize, f64> = HashMap::new();
    let mut r90: HashMap<usize, f64> = HashMap::new();
    for &b in &[0usize, 1, 3] {
        let mut res = Vec::new();
        for d in &day_samples {
            if fc_bucket(d.h) != b {
                continue;
            }
            let ens: f64 = weights[b].iter().zip(&d.vals).map(|(w, v)| w * v).sum();
            res.push(d.act - ens);
        }
        if res.len() >= 10 {
            r10.insert(b, quantile(&res, 0.1));
            r90.insert(b, quantile(&res, 0.9));
        }
    }

    let o = t_len - 1;
    c.ahead = saved_ahead;
    c.ridge = c.fit_ridge(o);
    let (b, hb) = c.beta_until(o);
    c.beta = b;
    c.has_beta = hb;
    c.f = fc_weekday_factors(c.y, c.start, o);
    let paths: Vec<Vec<f64>> = (0..n_m).map(|m| eval_sales_model(m, c, o)).collect();
    let blend = |b_idx: usize, h: usize| -> f64 {
        (0..n_m).map(|m| weights[b_idx][m] * paths[m][h - 1]).sum()
    };

    out.today_value = fin(blend(0, 1) * bias_of(live, &format!("{kind}:{measure}:{}", FC_HORIZON_KEYS[0]), kind));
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
            let mut v = 0.0;
            for i in wf..=wt {
                let idx = (i - o as i32 - 1) as usize;
                if idx < paths[m].len() {
                    v += paths[m][idx];
                }
            }
            raw += weights[hz][m] * v;
            let live_val = l.and_then(|lv| lv.model_err(kind, mkey).map(|(le, _)| fin(le)));
            h_row.models.push(FcModel {
                key: mkey.into(),
                name: mname.into(),
                weight: fin(weights[hz][m]),
                error: fin(errs[hz][m]),
                live: live_val,
                value: fin(v),
            });
        }
        h_row.value = fin(raw * bias);
        h_row.low = fin(h_row.value * q10[hz]);
        h_row.high = fin(h_row.value * q90[hz]);
        let ndays = (wt - wf + 1).max(0) as usize;
        h_row.last = fin(c.y[t_len.saturating_sub(ndays)..].iter().sum());
        if let Some(lv) = l {
            if lv.judged > 0 {
                h_row.live = Some(fin(lv.err(kind)));
                h_row.hits = lv.hits;
                h_row.judged = lv.judged;
            }
        }
        out.horizons.push(h_row);
    }

    for h in 2..=31 {
        let b_idx = fc_bucket(h);
        let b_bias = bias_of(live, &format!("{kind}:{measure}:{}", FC_HORIZON_KEYS[b_idx]), kind);
        let v = blend(b_idx, h) * b_bias;
        let (mut lo, mut hi) = (v * q10[0], v * q90[0]);
        if let (Some(&r_lo), Some(&r_hi)) = (r10.get(&b_idx), r90.get(&b_idx)) {
            if kind == "sales" {
                lo = (v + r_lo * b_bias).max(0.0);
                hi = (v + r_hi * b_bias).max(v);
            } else {
                lo = v + r_lo * b_bias;
                hi = (v + r_hi * b_bias).max(v);
            }
        }
        let price = c
            .ahead
            .map(|af| af(c.start + o as i32 + h as i32).round() as i64)
            .unwrap_or(0);
        out.days.push(FcDay {
            day: day_string(c.start + o as i32 + h as i32),
            actual: None,
            value: fin(v),
            low: fin(lo),
            high: fin(hi),
            price,
        });
    }

    for i in t_len.saturating_sub(60)..t_len {
        out.history.push(FcDay {
            day: day_string(c.start + i as i32),
            actual: Some(c.y[i]),
            value: 0.0,
            low: 0.0,
            high: 0.0,
            price: c.price[i].round() as i64,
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
            let mu = (lp[o] - lp[o.saturating_sub(90)]) / (o.clamp(1, 90) as f64);
            (0..FC_H).map(|h| lp[o] + mu * ((h + 1) as f64)).collect()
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
            let mut damp = 0.0;
            (0..FC_H)
                .map(|h| {
                    damp += PHI.powi((h + 1) as i32);
                    level + damp * trend
                })
                .collect()
        }
        _ => {
            let m = fc_mean(lp, o as isize - 59, o as isize);
            let (mut sxy, mut sxx) = (0.0, 0.0);
            for i in o.saturating_sub(119).max(1)..=o {
                sxy += (lp[i] - m) * (lp[i - 1] - m);
                sxx += (lp[i - 1] - m) * (lp[i - 1] - m);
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
        _ => {
            let t = day_time(day);
            let total = t.year() * 12 + t.month() as i32;
            let ny = total.div_euclid(12);
            let nm = (total.rem_euclid(12) + 1) as u32;
            let first = NaiveDate::from_ymd_opt(ny, nm, 1).unwrap();
            let last = if nm == 12 {
                NaiveDate::from_ymd_opt(ny + 1, 1, 1).unwrap()
            } else {
                NaiveDate::from_ymd_opt(ny, nm + 1, 1).unwrap()
            }
            .pred_opt()
            .unwrap();
            let epoch = NaiveDate::from_ymd_opt(1970, 1, 1).unwrap();
            (
                (first - epoch).num_days() as i32,
                (last - epoch).num_days() as i32,
            )
        }
    }
}

type AheadFn = Box<dyn Fn(i32) -> f64 + Send + Sync>;

fn fc_price_for(
    closes: &[McxDayBar],
    sym: &str,
    today: i32,
    live: &HashMap<String, FcLive>,
) -> Option<(FcPrice, AheadFn)> {
    let valid: Vec<McxDayBar> = closes
        .iter()
        .filter(|d| d.close_paise > 0)
        .cloned()
        .collect();
    if valid.len() < 30 {
        return None;
    }
    let first = day_number(&valid[0].day)?;
    let n = (today - first + 1) as usize;
    if n < 30 {
        return None;
    }
    let mut by_day: HashMap<i32, i64> = HashMap::new();
    for d in &valid {
        if let Some(k) = day_number(&d.day) {
            by_day.insert(k, d.close_paise);
        }
    }
    let mut raw = vec![0.0; n];
    let mut lp = vec![0.0; n];
    let mut cur = valid[0].close_paise as f64;
    for i in 0..n {
        if let Some(&v) = by_day.get(&(first + i as i32)) {
            cur = v as f64;
        }
        raw[i] = cur;
        lp[i] = cur.ln();
    }

    let mut rets = Vec::new();
    let mut prev = 0.0;
    for d in &valid[valid.len().saturating_sub(61)..] {
        if prev > 0.0 && d.close_paise > 0 {
            rets.push((d.close_paise as f64 / prev).ln());
        }
        prev = d.close_paise as f64;
    }
    let vol = if rets.len() >= 2 {
        fin(var(&rets).sqrt())
    } else {
        0.0
    };

    let n_m = PRICE_MODEL_DEFS.len();
    struct Sample {
        hz: usize,
        logs: Vec<f64>,
        act: f64,
    }
    let mut samples = Vec::new();
    let o = n - 1;
    let mut oo = o.saturating_sub(365).max(120);
    while oo <= o.saturating_sub(1) {
        let paths: Vec<Vec<f64>> = (0..n_m).map(|m| eval_price_model(m, &lp, oo)).collect();
        for (hz, &hkey) in FC_HORIZON_KEYS.iter().enumerate() {
            let (wf, wt) = fc_price_window(hkey, first + oo as i32);
            if wf <= first + oo as i32 || wt - first > o as i32 || (wt - first - oo as i32) > FC_H as i32 {
                continue;
            }
            let mut logs = vec![0.0; n_m];
            let mut act = 0.0;
            for d in wf..=wt {
                act += raw[(d - first) as usize];
                let pidx = (d - first - oo as i32 - 1) as usize;
                for m in 0..n_m {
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

    let last_bar = valid.last().unwrap();
    let mut out = FcPrice {
        symbol: sym.into(),
        expiry: last_bar.expiry.clone(),
        vol,
        ..Default::default()
    };

    let mut weights = vec![vec![0.0; n_m]; FC_HORIZON_KEYS.len()];
    let paths: Vec<Vec<f64>> = (0..n_m).map(|m| eval_price_model(m, &lp, o)).collect();
    for (hz, &hkey) in FC_HORIZON_KEYS.iter().enumerate() {
        let l = live.get(&format!("price:kg:{hkey}"));
        let mut errs = vec![0.0; n_m];
        let mut cnt = 0usize;
        for s in samples.iter().filter(|s| s.hz == hz) {
            cnt += 1;
            for m in 0..n_m {
                errs[m] += (s.logs[m].exp() / s.act - 1.0).abs();
            }
        }
        let mut total = 0.0;
        for (m, &(mkey, _)) in PRICE_MODEL_DEFS.iter().enumerate() {
            let e = if cnt >= 10 { errs[m] / (cnt as f64) } else { -1.0 };
            errs[m] = e;
            let mut blended = e;
            if let Some(lv) = l {
                if let Some((le, k)) = lv.model_err("price", mkey) {
                    let lam = (k as f64) / ((k + 8) as f64);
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
            let ens: f64 = weights[hz].iter().zip(&s.logs).map(|(w, lv)| w * lv).sum();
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
            error: if cnt >= 10 { fin(ens_err / (cnt as f64)) } else { -1.0 },
            tests: cnt,
            bias: fin(bias),
            ..Default::default()
        };
        let mut log_ens = 0.0;
        for (m, &(mkey, mname)) in PRICE_MODEL_DEFS.iter().enumerate() {
            let mut v = 0.0;
            for d in wf..=wt {
                let idx = (d - today - 1) as usize;
                if idx < paths[m].len() {
                    v += paths[m][idx].exp();
                }
            }
            v /= (wt - wf + 1) as f64;
            log_ens += weights[hz][m] * v.ln();
            let live_val = l.and_then(|lv| lv.model_err("price", mkey).map(|(le, _)| fin(le)));
            h_row.models.push(FcModel {
                key: mkey.into(),
                name: mname.into(),
                weight: fin(weights[hz][m]),
                error: fin(errs[m]),
                live: live_val,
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
        if let Some(lv) = l {
            if lv.judged > 0 {
                h_row.live = Some(fin(lv.err("price")));
                h_row.hits = lv.hits;
                h_row.judged = lv.judged;
            }
        }
        out.horizons.push(h_row);
    }

    let mut path = vec![0.0; FC_H];
    for h in 1..=FC_H {
        let b_idx = fc_bucket(h);
        let mut v = 0.0;
        for m in 0..n_m {
            v += weights[b_idx][m] * paths[m][h - 1];
        }
        path[h - 1] = v.exp() * out.horizons[b_idx].bias;
        if h <= 30 {
            let spread = Z80 * vol * (h as f64).sqrt();
            out.days.push(FcDay {
                day: day_string(today + h as i32),
                actual: None,
                value: fin(path[h - 1]),
                low: fin(path[h - 1] * (-spread).exp()),
                high: fin(path[h - 1] * spread.exp()),
                price: 0,
            });
        }
    }

    out.now = raw[o] as i64;
    out.change7 = fin(raw[o] / raw[o.saturating_sub(7)] - 1.0);
    out.change30 = fin(raw[o] / raw[o.saturating_sub(30)] - 1.0);
    if valid.len() >= 2 && valid[valid.len() - 2].close_paise > 0 {
        out.change1 = fin(
            last_bar.close_paise as f64 / (valid[valid.len() - 2].close_paise as f64) - 1.0,
        );
    }
    for d in &valid {
        if let Some(k) = day_number(&d.day) {
            if k > today - 366 {
                out.past.push(FcPoint {
                    at: d.day.clone(),
                    p: d.close_paise,
                });
            }
        }
    }

    let raw_moved = raw;
    let ahead_fn: Box<dyn Fn(i32) -> f64 + Send + Sync> = Box::new(move |day: i32| -> f64 {
        if day <= today {
            let idx = day - first;
            if idx >= 0 && (idx as usize) < raw_moved.len() {
                raw_moved[idx as usize]
            } else {
                0.0
            }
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
    struct Acc {
        g: FcGroup,
        pw: f64,
        tw: f64,
        ww: f64,
        bills: HashSet<String>,
        weeks: HashMap<i32, f64>,
    }
    struct LineAt<'a> {
        l: &'a crate::models::Line,
        bill: &'a str,
        i: usize,
        sign: f64,
    }

    let mut lines = Vec::new();
    let mut rate_types: HashMap<&str, f64> = HashMap::new();
    for r in &b.bills {
        let s = sale_sign(r);
        let Some(d) = day_number(&r.date) else {
            continue;
        };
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
                *rate_types.entry(l.rate_type.as_str()).or_insert(0.0) += l.net_mg() as f64;
            }
        }
    }

    let mut best = -1.0;
    let mut rate_type = String::new();
    for (t, w) in rate_types {
        if w > best {
            best = w;
            rate_type = t.to_string();
        }
    }

    let mut rs: Vec<f64> = lines
        .iter()
        .filter(|x| x.l.rate_paise > 0 && x.l.rate_type == rate_type)
        .map(|x| x.l.rate_paise as f64)
        .collect();
    rs.sort_by(|a, b| a.total_cmp(b));
    let mut distinct = rs.clone();
    distinct.dedup();
    let exact_rates = distinct.len() <= 8;
    let mut rate_edges = Vec::new();
    if !exact_rates && rs.len() >= 10 {
        for q in 0..=5 {
            rate_edges.push(quantile(&rs, q as f64 / 5.0));
        }
    }

    let mut total_w = 0.0;
    let mut total_pw = 0.0;
    let mut week_total: HashMap<i32, f64> = HashMap::new();
    let mut groups: [HashMap<String, Acc>; 4] = Default::default();

    let mut add = |g_idx: usize, key: String, x: &LineAt, from_v: i64, to_v: i64, label: String| {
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
            bills: HashSet::new(),
            weeks: HashMap::new(),
        });
        let w = (x.l.net_mg() as f64) * x.sign;
        a.g.weight += w;
        a.g.amount += (x.l.amount_paise as f64) * x.sign;
        a.pw += w * price[x.i];
        a.tw += w * (x.l.touch_bps as f64);
        a.ww += w * (x.l.wastage_bps as f64);
        a.bills.insert(x.bill.to_string());
        *a.weeks.entry((start + x.i as i32 + 3).div_euclid(7)).or_insert(0.0) += w;
    };

    for x in &lines {
        let w = (x.l.net_mg() as f64) * x.sign;
        total_w += w;
        total_pw += w * price[x.i];
        *week_total.entry((start + x.i as i32 + 3).div_euclid(7)).or_insert(0.0) += w;
        if x.l.touch_bps > 0 {
            add(0, x.l.touch_bps.to_string(), x, x.l.touch_bps, x.l.touch_bps, String::new());
        }
        add(1, x.l.wastage_bps.to_string(), x, x.l.wastage_bps, x.l.wastage_bps, String::new());
        if exact_rates && x.l.rate_paise > 0 && x.l.rate_type == rate_type {
            add(2, x.l.rate_paise.to_string(), x, x.l.rate_paise, x.l.rate_paise, String::new());
        } else if rate_edges.len() == 6 && x.l.rate_paise > 0 && x.l.rate_type == rate_type {
            let mut k = 4;
            for (q, &edge) in rate_edges.iter().enumerate().take(5).skip(1) {
                if (x.l.rate_paise as f64) < edge {
                    k = q - 1;
                    break;
                }
            }
            add(2, k.to_string(), x, rate_edges[k] as i64, rate_edges[k + 1] as i64, String::new());
        }
        if !x.l.product_id.is_empty() {
            let mut name = x.l.description.clone();
            if let Some(&idx) = b.by_product.get(&x.l.product_id) {
                if !b.products[idx].name.is_empty() {
                    name = b.products[idx].name.clone();
                }
            }
            add(3, x.l.product_id.clone(), x, 0, 0, name);
        }
    }

    if total_w <= 0.0 {
        return (Vec::new(), Vec::new(), Vec::new(), rate_type, Vec::new());
    }
    let avg_price = total_pw / total_w;
    let mut week_price: HashMap<i32, f64> = HashMap::new();
    let (wkeys, _, wprices) = fc_weeks(start, &vec![0.0; price.len()], price, from, t_len.saturating_sub(1));
    for (i, k) in wkeys.into_iter().enumerate() {
        week_price.insert(k, wprices[i]);
    }

    let mut finish = |g_idx: usize, most: usize, by_key: bool| -> Vec<FcGroup> {
        let mut list = Vec::new();
        for (_, mut a) in groups[g_idx].drain() {
            if a.g.weight <= 0.0 {
                continue;
            }
            a.g.share = a.g.weight / total_w;
            a.g.bills = a.bills.len();
            a.g.weeks = a.weeks.len();
            a.g.avg_price = a.pw / a.g.weight;
            a.g.price_gap = a.g.avg_price / avg_price - 1.0;
            a.g.touch = a.tw / a.g.weight;
            a.g.wastage = a.ww / a.g.weight;
            let mut shares = Vec::new();
            let mut lps = Vec::new();
            for (&k, &p) in &week_price {
                if let Some(&t) = week_total.get(&k) {
                    if t > 0.0 {
                        shares.push(a.weeks.get(&k).copied().unwrap_or(0.0) / t);
                        lps.push(p.ln());
                    }
                }
            }
            a.g.corr = fin(fc_pearson(&lps, &shares));
            a.g.p = fin(fc_corr_p(a.g.corr, shares.len()));
            if shares.len() >= 12 && a.g.corr.abs() >= 0.25 && a.g.p < 0.1 {
                a.g.lean = if a.g.corr > 0.0 { "high" } else { "low" }.into();
            }
            list.push(a.g);
        }
        list.sort_by(|p, q| q.weight.total_cmp(&p.weight));
        list.truncate(most);
        if by_key {
            list.sort_by_key(|p| std::cmp::Reverse(p.from));
        }
        list
    };

    let p0 = finish(0, 8, true);
    let p1 = finish(1, 8, true);
    let p2 = finish(2, 8, true);
    let p3 = finish(3, 12, false);
    (p0, p1, p2, rate_type, p3)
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
    let priced = price[from..].iter().filter(|&&p| p > 0.0).count();
    if priced < 30 {
        rel.reason = "The relations start once a month of MCX prices overlaps your sales.".into();
        return rel;
    }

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
    let mut lw = Vec::new();
    let mut lpw = Vec::new();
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
    let index = |y: &[f64], f: &[f64; 7], i: usize| -> Option<f64> {
        if i < 28 {
            return None;
        }
        let base = fc_mean(y, i as isize - 28, i as isize - 1) * f[weekday_of_day(start + i as i32)];
        if base <= 0.0 {
            None
        } else {
            Some(y[i] / base)
        }
    };

    let mut moves_map: HashMap<&str, FcMove> = HashMap::new();
    for k in ["falling", "steady", "rising"] {
        moves_map.insert(k, FcMove { key: k.into(), ..Default::default() });
    }
    for i in from.max(29)..t_len {
        if weekday_of_day(start + i as i32) >= 5 || price[i] <= 0.0 || price[i - 1] <= 0.0 {
            continue;
        }
        let (Some(iw), Some(ia)) = (index(weight, &fw, i), index(amount, &fa, i)) else {
            continue;
        };
        let r = price[i] / price[i - 1] - 1.0;
        let key = if r < -0.004 {
            "falling"
        } else if r > 0.004 {
            "rising"
        } else {
            "steady"
        };
        let m = moves_map.get_mut(key).unwrap();
        m.days += 1;
        m.index += iw;
        m.amount_index += ia;
    }
    for k in ["falling", "steady", "rising"] {
        let mut m = moves_map.remove(k).unwrap();
        if m.days > 0 {
            m.index = fin(m.index / (m.days as f64));
            m.amount_index = fin(m.amount_index / (m.days as f64));
        }
        rel.moves.push(m);
    }

    for k in [1i32, 3, 7, 30] {
        let ku = k as usize;
        let mut xs = Vec::new();
        let mut ys = Vec::new();
        for i in from.max(29 + ku)..t_len {
            if price[i - 1] <= 0.0 || price[i - 1 - ku] <= 0.0 {
                continue;
            }
            if let Some(iw) = index(weight, &fw, i) {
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
    let edges: Vec<f64> = (0..=5).map(|q| quantile(&ps, q as f64 / 5.0)).collect();
    let mut all_w = 0.0;
    let mut all_days = 0usize;
    let mut bands = vec![FcBand::default(); 5];
    for i in from..t_len {
        if price[i] <= 0.0 {
            continue;
        }
        let mut k = 4;
        for (q, &edge) in edges.iter().enumerate().take(5).skip(1) {
            if price[i] < edge {
                k = q - 1;
                break;
            }
        }
        bands[k].days += 1;
        bands[k].weight += weight[i];
        bands[k].amount += amount[i];
        bands[k].bills += bills[i];
        all_w += weight[i];
        all_days += 1;
    }
    for (k, bd) in bands.iter_mut().enumerate() {
        bd.from = edges[k] as i64;
        bd.to = edges[k + 1] as i64;
        if bd.days > 0 {
            bd.weight /= bd.days as f64;
            bd.amount /= bd.days as f64;
            bd.bills /= bd.days as f64;
            if all_w > 0.0 {
                bd.index = bd.weight / (all_w / (all_days as f64));
            }
            rel.bands.push(bd.clone());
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

    let mut part = [0.0; 3];
    let mut part_n = [0.0; 3];
    for (i, &amt) in amount.iter().enumerate().skip(t_len.saturating_sub(365)) {
        let k = (((day_time(start + i as i32).day() as usize).saturating_sub(1)) / 10).min(2);
        part[k] += amt;
        part_n[k] += 1.0;
    }
    for k in 0..3 {
        if part_n[k] > 0.0 {
            p.month_part[k] = part[k] / part_n[k];
        }
    }

    struct Mon {
        m: FcMonth,
        ps: f64,
        pn: f64,
        bills_f: f64,
    }
    let mut by_month: HashMap<String, Mon> = HashMap::new();
    let mut order = Vec::new();
    let today_m = day_time(today_number()).format("%Y-%m").to_string();
    for i in t_len.saturating_sub(400)..=t_len {
        let key = if i == t_len {
            today_m.clone()
        } else {
            day_time(start + i as i32).format("%Y-%m").to_string()
        };
        if !by_month.contains_key(&key) {
            by_month.insert(
                key.clone(),
                Mon {
                    m: FcMonth {
                        month: key.clone(),
                        ..Default::default()
                    },
                    ps: 0.0,
                    pn: 0.0,
                    bills_f: 0.0,
                },
            );
            order.push(key.clone());
        }
        if i < t_len {
            let mon = by_month.get_mut(&key).unwrap();
            mon.m.amount += amount[i];
            mon.m.weight += weight[i];
            mon.bills_f += bills[i];
            if price[i] > 0.0 {
                mon.ps += price[i];
                mon.pn += 1.0;
            }
        }
    }
    let keep_from = order.len().saturating_sub(12);
    for k in &order[keep_from..] {
        let mut mon = by_month.remove(k).unwrap();
        mon.m.bills = mon.bills_f as i64;
        if mon.pn > 0.0 {
            mon.m.price = (mon.ps / mon.pn) as i64;
        }
        p.months.push(mon.m);
    }

    let mut weeks = Vec::new();
    let mut amounts = Vec::new();
    let mut e = t_len;
    while e >= 7 && weeks.len() < 26 {
        let s: f64 = weight[(e - 7)..e].iter().sum();
        let a: f64 = amount[(e - 7)..e].iter().sum();
        weeks.push(s);
        amounts.push(a);
        e -= 7;
    }
    weeks.reverse();
    amounts.reverse();
    p.trend = mann_kendall(&weeks);
    p.trend.tau = fin(p.trend.tau);
    p.trend.p = fin(p.trend.p);
    p.trend.slope = fin(p.trend.slope);
    let m = mean_slice(&weeks);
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
    series: &HashMap<&str, Vec<f64>>,
    price_on: &(dyn Fn(i32) -> f64 + Send + Sync),
) {
    let m_bson = metal_to_bson(metal);
    let today_s = day_string(today);
    let Ok(docs) = db.find_fc_pending(tid, m_bson, &today_s).await else {
        return;
    };
    if docs.is_empty() {
        return;
    }
    let now = BsonDateTime::from_millis(Utc::now().timestamp_millis());
    let mut updates = Vec::new();
    for (id_key, raw, ver, d) in docs {
        let (Some(from), Some(to)) = (day_number(&d.from), day_number(&d.to)) else {
            continue;
        };
        let Ok(mut bdoc) = bson::from_slice::<Document>(&raw) else {
            continue;
        };
        let (act, known) = match d.kind.as_str() {
            "sales" => {
                let Some(y) = series.get(d.measure.as_str()) else {
                    continue;
                };
                let mut a = 0.0;
                for day in from..=to {
                    let i = day - start;
                    if i >= 0 && (i as usize) < y.len() {
                        a += y[i as usize];
                    }
                }
                (a, true)
            }
            "profit" => {
                let k = format!("profit:{}", d.measure);
                let Some(y) = series.get(k.as_str()) else {
                    continue;
                };
                let mut a = 0.0;
                for day in from..=to {
                    let i = day - start;
                    if i >= 0 && (i as usize) < y.len() {
                        a += y[i as usize];
                    }
                }
                (a, true)
            }
            "price" => {
                let mut a = 0.0;
                let mut n = 0.0;
                for day in from..=to {
                    let p = price_on(day);
                    if p > 0.0 {
                        a += p;
                        n += 1.0;
                    }
                }
                if n == 0.0 {
                    (0.0, false)
                } else {
                    (a / n, true)
                }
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

async fn fc_live_stats(db: &DocDb, tid: &str, metal: &str) -> (HashMap<String, FcLive>, FcRecord) {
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
        rec.accuracy = (rec.hits as f64) / (rec.judged as f64);
    }

    let mut live: HashMap<String, FcLive> = HashMap::new();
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
        let key = format!("{}:{}:{}", d.kind, d.measure, d.horizon);
        let l = live.entry(key).or_default();
        l.judged += 1;
        if d.hit {
            l.hits += 1;
        }
        if d.kind == "price" {
            if d.actual > 0.0 && d.raw > 0.0 {
                l.pct_err += (d.predicted / d.actual - 1.0).abs();
                l.raw += (d.actual / d.raw).ln();
            }
            for (m, v) in d.models {
                if d.actual > 0.0 {
                    *l.models.entry(m.clone()).or_insert(0.0) += (v / d.actual - 1.0).abs();
                    *l.model_n.entry(m).or_insert(0) += 1;
                }
            }
            continue;
        }
        l.abs_err += (d.predicted - d.actual).abs();
        l.act += d.actual.abs();
        l.raw += d.raw;
        for (m, v) in d.models {
            *l.models.entry(m.clone()).or_insert(0.0) += (v - d.actual).abs();
            *l.model_n.entry(m).or_insert(0) += 1;
        }
    }

    for (key, l) in &live {
        let mut parts = key.splitn(3, ':');
        let k0 = parts.next().unwrap_or("");
        let k1 = parts.next().unwrap_or("");
        let k2 = parts.next().unwrap_or("");
        rec.rows.push(FcRecordRow {
            kind: k0.into(),
            measure: k1.into(),
            horizon: k2.into(),
            judged: l.judged,
            hits: l.hits,
            error: l.err(k0),
            bias: l.bias(k0),
        });
    }
    rec.rows.sort_by(|a, b| {
        let ha = FC_HORIZON_KEYS.iter().position(|&x| x == a.horizon).unwrap_or(9);
        let hb = FC_HORIZON_KEYS.iter().position(|&x| x == b.horizon).unwrap_or(9);
        format!("{}{}{}", a.kind, a.measure, ha).cmp(&format!("{}{}{}", b.kind, b.measure, hb))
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
    let mut docs: Vec<(String, Document)> = Vec::new();
    let mut put = |kind: &str, measure: &str, h: &FcHorizon| {
        let mut mods = Document::new();
        for m in &h.models {
            mods.insert(&m.key, m.value);
        }
        let raw = if h.bias > 0.0 {
            h.value / h.bias
        } else {
            h.value
        };
        let id = fc_id(&[tid, metal, today, kind, measure, &h.key]);
        let doc = doc! {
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
        };
        docs.push((id, doc));
    };
    for (measure, s) in sales {
        if s.ready {
            for h in &s.horizons {
                put("sales", measure, h);
            }
        }
    }
    for (measure, p) in profit {
        if p.ready {
            for h in &p.horizons {
                put("profit", measure, h);
            }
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
    let sym = if b.imitation {
        ""
    } else {
        mcx_symbol_for_metal(&b.metal)
    };
    let today = b.today;

    let mut start = today;
    for r in &b.bills {
        if let Some(d) = day_number(&r.date) {
            if d < start && d >= today - 1095 {
                start = d;
            }
        }
    }
    let t_len = (today - start).max(0) as usize;
    let mut amount = vec![0.0; t_len];
    let mut weight = vec![0.0; t_len];
    let mut bills = vec![0.0; t_len];
    let (mut today_amt, mut today_wt) = (0.0, 0.0);
    let mut line_count = 0usize;

    for r in &b.bills {
        let s = sale_sign(r);
        let Some(d) = day_number(&r.date) else {
            continue;
        };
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

    let (closes, ticks) = if !sym.is_empty() {
        load_mcx_prices(db, http, sym, t_len.max(400)).await
    } else {
        (Vec::new(), Vec::new())
    };
    let (stats_cnt, mcx_days_cnt, mcx_hours_cnt) = tokio::join!(
        db.count_predictions(tid, metal_to_bson(&b.metal)),
        async {
            if sym.is_empty() {
                0
            } else {
                db.count_mcx_docs("mcx_days", "sym_1_day_-1", sym).await
            }
        },
        async {
            if sym.is_empty() {
                0
            } else {
                db.count_mcx_docs("mcx_ticks", "sym_1_at_-1", sym).await
            }
        }
    );

    let def_exp = if sym.is_empty() {
        String::new()
    } else {
        db.find_mcx_expiry_doc(sym)
            .await
            .ok()
            .map(|d| pick_active_expiry(&d, &day_string(today)))
            .unwrap_or_default()
    };

    let mut price = vec![0.0; t_len];
    if !sym.is_empty() {
        let mut cur = 0.0;
        let mut j = 0usize;
        for (i, pv) in price.iter_mut().enumerate() {
            let ds = day_string(start + i as i32);
            while j < closes.len() && closes[j].day <= ds {
                cur = closes[j].close_paise as f64;
                j += 1;
            }
            *pv = cur;
        }
    }

    let closes_clone = closes.clone();
    let price_on = move |day: i32| -> f64 {
        let s = day_string(day);
        match closes_clone.binary_search_by(|d| d.day.cmp(&s)) {
            Ok(idx) => closes_clone[idx].close_paise as f64,
            Err(_) => 0.0,
        }
    };

    let (p_amt_day, p_fine_day, _, p_today_amt, p_today_fine) = profit_series_with_summary(b);
    let mut profit_amt = vec![0.0; t_len];
    let mut profit_fine = vec![0.0; t_len];
    for i in 0..t_len {
        let d = start + i as i32;
        profit_amt[i] = *p_amt_day.get(&d).unwrap_or(&0.0);
        profit_fine[i] = *p_fine_day.get(&d).unwrap_or(&0.0);
    }

    let mut series: HashMap<&str, Vec<f64>> = HashMap::new();
    series.insert("amount", amount.clone());
    series.insert("weight", weight.clone());
    series.insert("profit:amount", profit_amt);
    if !b.imitation {
        series.insert("profit:fine", profit_fine);
    }

    fc_evaluate(db, tid, &b.metal, today, start, &series, &price_on).await;
    let (live, mut record) = fc_live_stats(db, tid, &b.metal).await;

    let mut mcx_at = String::new();
    let (mut price_out, ahead_fn) = if !sym.is_empty() {
        match fc_price_for(&closes, sym, today, &live) {
            Some((p, af)) => (Some(p), Some(af)),
            None => (None, None),
        }
    } else {
        (None, None)
    };

    let ist = ist_zone();
    if let Some(ref mut pout) = price_out {
        if let Some(latest_t) = ticks.last() {
            let ts = latest_t.at.to_rfc3339();
            pout.now_at = ts.clone();
            mcx_at = ts;
            let tick_day = latest_t.at.with_timezone(&ist).format("%Y-%m-%d").to_string();
            let last_close_day = closes.last().map(|c| c.day.as_str()).unwrap_or("");
            if !last_close_day.is_empty()
                && tick_day.as_str() > last_close_day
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
    let mut sales_map = HashMap::new();
    for measure in ["amount", "weight"] {
        let y = &series[measure];
        let total: f64 = y.iter().map(|v| v.abs()).sum();
        if total == 0.0 && measure == "weight" {
            continue;
        }
        let mut ctx = FcCtx {
            start,
            y,
            price: &price,
            f: [1.0; 7],
            ridge: None,
            beta: 0.0,
            has_beta: false,
            ahead: ahead_ref,
        };
        let mut fs = fc_sales_for(&mut ctx, &live, "sales", measure);
        fs.today_so_far = if measure == "amount" { today_amt } else { today_wt };
        sales_map.insert(measure.into(), fs);
    }

    let mut profit_map = HashMap::new();
    for measure in ["amount", "fine"] {
        if b.imitation && measure == "fine" {
            continue;
        }
        let k = format!("profit:{measure}");
        let y = &series[k.as_str()];
        let total: f64 = y.iter().map(|v| v.abs()).sum();
        if total == 0.0 {
            continue;
        }
        let mut ctx = FcCtx {
            start,
            y,
            price: &price,
            f: [1.0; 7],
            ridge: None,
            beta: 0.0,
            has_beta: false,
            ahead: ahead_ref,
        };
        let mut fp = fc_sales_for(&mut ctx, &live, "profit", measure);
        fp.today_so_far = if measure == "amount" { p_today_amt } else { p_today_fine };
        profit_map.insert(measure.into(), fp);
    }

    let relations = if !sym.is_empty() && t_len > 0 {
        fc_relations_of(b, start, &weight, &amount, &bills, &price)
    } else {
        FcRelations {
            reason: "This metal follows no MCX contract, so there is no price to relate.".into(),
            ..Default::default()
        }
    };

    let patterns = if t_len > 0 {
        fc_patterns_of(start, &amount, &weight, &bills, &price)
    } else {
        FcPatterns::default()
    };

    let today_str = day_string(today);
    fc_save(db, tid, &b.metal, &today_str, &sales_map, &profit_map, price_out.as_ref()).await;

    let m_bson = metal_to_bson(&b.metal);
    let (saved2, pend2) = tokio::join!(
        db.count_fc_by_status_hit(tid, m_bson, "", None),
        db.count_fc_by_status_hit(tid, m_bson, "pending", None),
    );
    record.saved = saved2.unwrap_or(record.saved);
    record.pending = pend2.unwrap_or(record.pending);

    let _ = doc_f64;
    let _ = Bson::Null;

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
