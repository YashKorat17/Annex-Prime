use std::f64::consts::PI;

use serde::Serialize;

use super::quant::arima::arima;
use super::quant::base::{
    clamp, flat_chol_solve_into, flat_cholesky_into, lgamma, mean, norm_cdf, quantile, var,
};
use super::quant::filters::kalman;

#[inline]
fn log_sum_exp(a: f64, b: f64) -> f64 {
    let (m, d) = if a > b { (a, b - a) } else { (b, a - b) };
    m + (1.0 + d.exp()).ln()
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrendTest {
    pub tau: f64,
    pub p: f64,
    pub slope: f64,
}

pub fn mann_kendall(x: &[f64]) -> TrendTest {
    let n = x.len();
    if n < 4 {
        return TrendTest {
            p: 1.0,
            ..Default::default()
        };
    }
    let mut s = 0i64;
    let mut slopes = Vec::with_capacity(n * (n - 1) / 2);
    for i in 0..(n - 1) {
        let xi = x[i];
        for j in (i + 1)..n {
            let d = x[j] - xi;
            if d > 0.0 {
                s += 1;
            } else if d < 0.0 {
                s -= 1;
            }
            slopes.push(d / (j - i) as f64);
        }
    }
    let mut sorted = x.to_vec();
    sorted.sort_by(f64::total_cmp);
    let mut var_s = (n * (n - 1) * (2 * n + 5)) as f64;
    let mut run = 1usize;
    for w in sorted.windows(2) {
        if w[0].to_bits() == w[1].to_bits() {
            run += 1;
        } else {
            if run > 1 {
                var_s -= (run * (run - 1) * (2 * run + 5)) as f64;
            }
            run = 1;
        }
    }
    if run > 1 {
        var_s -= (run * (run - 1) * (2 * run + 5)) as f64;
    }
    var_s /= 18.0;
    let z = if var_s > 0.0 && s != 0 {
        (s.abs() - 1) as f64 / var_s.sqrt()
    } else {
        0.0
    };
    TrendTest {
        tau: s as f64 / (0.5 * (n * (n - 1)) as f64),
        p: 2.0 * (1.0 - norm_cdf(z)),
        slope: quantile(&slopes, 0.5),
    }
}

#[derive(Clone, Default)]
struct HwFit {
    level: f64,
    trend: f64,
    phi: f64,
    sigma: f64,
    has_season: bool,
    season: [f64; 7],
}

fn hw_pass(
    y: &[f64],
    seasonal: bool,
    init_level: f64,
    init_season: &[f64; 7],
    alpha: f64,
    beta: f64,
    gamma: f64,
    phi: f64,
) -> (f64, HwFit) {
    const M: usize = 7;
    let start = y.len().min(2 * M);
    let (mut level, mut trend, mut sse, mut count) = (init_level, 0.0, 0.0, 0usize);
    let mut season = if seasonal { *init_season } else { [0.0; M] };
    for (t, &yt) in y.iter().enumerate() {
        let idx = t % M;
        let s = if seasonal { season[idx] } else { 0.0 };
        let pred = level + phi * trend;
        let err = yt - (pred + s);
        if t >= start {
            sse += err * err;
            count += 1;
        }
        let next = alpha * (yt - s) + (1.0 - alpha) * pred;
        trend = beta * (next - level) + (1.0 - beta) * phi * trend;
        if seasonal {
            season[idx] = gamma * (yt - next) + (1.0 - gamma) * s;
        }
        level = next;
    }
    (
        sse,
        HwFit {
            level,
            trend,
            phi,
            sigma: (sse / count.max(1) as f64).sqrt(),
            has_season: seasonal,
            season,
        },
    )
}

fn holt_winters(y: &[f64]) -> HwFit {
    const M: usize = 7;
    let seasonal = y.len() >= 4 * M;
    let init_level = mean(&y[..y.len().min(2 * M)]);
    let mut init_season = [0.0; M];
    if seasonal {
        let cycles = y.len().min(4 * M) / M;
        if cycles > 0 {
            let inv_c = 1.0 / cycles as f64;
            for c in 0..cycles {
                let part = &y[c * M..c * M + M];
                let part_mean = mean(part);
                for (j, &v) in part.iter().enumerate() {
                    init_season[j] += (v - part_mean) * inv_c;
                }
            }
        }
    }
    let gammas: &[f64] = if seasonal { &[0.05, 0.15, 0.3] } else { &[0.0] };
    let mut best = HwFit::default();
    let mut least = f64::INFINITY;
    for &alpha in &[0.05, 0.1, 0.2, 0.35, 0.5] {
        for &beta in &[0.0, 0.02, 0.08] {
            for &gamma in gammas {
                for &phi in &[0.9, 0.98] {
                    let (sse, fit) =
                        hw_pass(y, seasonal, init_level, &init_season, alpha, beta, gamma, phi);
                    if sse < least {
                        least = sse;
                        best = fit;
                    }
                }
            }
        }
    }
    best
}

fn hw_ahead(f: &HwFit, n: usize, h: usize) -> f64 {
    let mut damp = 0.0;
    let mut p = 1.0;
    for _ in 1..=h {
        p *= f.phi;
        damp += p;
    }
    let mut v = f.level + damp * f.trend;
    if f.has_season {
        v += f.season[(n + h - 1) % 7];
    }
    v
}

pub fn weekday_index(y: &[f64], w0: usize) -> [f64; 7] {
    let mut idx = [0.0; 7];
    let mut cnt = [0.0; 7];
    let from = y.len().saturating_sub(182);
    let m = mean(&y[from..]);
    for (offset, &v) in y[from..].iter().enumerate() {
        let w = (w0 + from + offset) % 7;
        idx[w] += v - m;
        cnt[w] += 1.0;
    }
    for w in 0..7 {
        if cnt[w] > 0.0 {
            idx[w] /= cnt[w];
        }
    }
    idx
}

fn theta_forecast(y: &[f64], w0: usize, h_steps: usize) -> (Vec<f64>, f64) {
    let n = y.len();
    let idx = weekday_index(y, w0);
    let ds: Vec<f64> = y
        .iter()
        .enumerate()
        .map(|(t, &yt)| yt - idx[(w0 + t) % 7])
        .collect();
    let tm = (n - 1) as f64 * 0.5;
    let ym = mean(&ds);
    let (mut num, mut den) = (0.0, 0.0);
    for (t, &v) in ds.iter().enumerate() {
        let dt = t as f64 - tm;
        num += dt * (v - ym);
        den += dt * dt;
    }
    let b = if den > 0.0 { num / den } else { 0.0 };
    let (mut best_a, mut best_l, mut least) = (0.1, ds[0], f64::INFINITY);
    for &alpha in &[0.05, 0.1, 0.2, 0.3, 0.5, 0.7] {
        let mut level = ds[0];
        let mut sse = 0.0;
        for &dsv in &ds[1..] {
            let e = dsv - level;
            sse += e * e;
            level += alpha * e;
        }
        if sse < least {
            least = sse;
            best_a = alpha;
            best_l = level;
        }
    }
    let decay = (1.0 - best_a).powi(n as i32);
    let inv_a = (1.0 - decay) / best_a;
    let out = (1..=h_steps)
        .map(|h| {
            best_l + 0.5 * b * ((h - 1) as f64 + inv_a) + idx[(w0 + n + h - 1) % 7]
        })
        .collect();
    (out, (least / n.saturating_sub(1).max(1) as f64).sqrt())
}

fn harmonic_forecast(y: &[f64], w0: usize, doy0: usize, h_steps: usize) -> Option<(Vec<f64>, f64)> {
    const MAX_P: usize = 14;
    let n = y.len();
    let fourier = usize::from(n >= 365) * 3;
    let p = 8 + 2 * fourier;
    let inv_n = 1.0 / n as f64;
    const TWO_PI_YR: f64 = 2.0 * PI / 365.25;

    let make_row = |t: f64, day: usize, x: &mut [f64; MAX_P]| {
        x[..p].fill(0.0);
        x[0] = 1.0;
        x[1] = t * inv_n;
        let w = (w0 + day) % 7;
        if w < 6 {
            x[2 + w] = 1.0;
        }
        if fourier > 0 {
            let (s1, c1) = (TWO_PI_YR * (doy0 + day) as f64).sin_cos();
            let c2 = c1 * c1 - s1 * s1;
            let s2 = 2.0 * s1 * c1;
            let c3 = c2 * c1 - s2 * s1;
            let s3 = s2 * c1 + c2 * s1;
            x[8] = c1;
            x[9] = s1;
            x[10] = c2;
            x[11] = s2;
            x[12] = c3;
            x[13] = s3;
        }
    };

    let mut xtx = [0.0; MAX_P * MAX_P];
    let mut xty = [0.0; MAX_P];
    let mut x = [0.0; MAX_P];
    for (t, &yt) in y.iter().enumerate() {
        make_row(t as f64, t, &mut x);
        for i in 0..p {
            xty[i] += x[i] * yt;
            for j in 0..p {
                xtx[i * p + j] += x[i] * x[j];
            }
        }
    }
    let scale: f64 = (0..p).map(|i| xtx[i * p + i]).sum();
    let reg = 1e-4 * scale / p as f64;
    for i in 1..p {
        xtx[i * p + i] += reg;
    }
    let mut l_mat = [0.0; MAX_P * MAX_P];
    if !flat_cholesky_into(&xtx[..p * p], p, &mut l_mat[..p * p]) {
        return None;
    }
    let (mut tmp_y, mut beta) = ([0.0; MAX_P], [0.0; MAX_P]);
    flat_chol_solve_into(&l_mat[..p * p], p, &xty[..p], &mut tmp_y[..p], &mut beta[..p]);

    let dot_beta = |row: &[f64]| -> f64 { row[..p].iter().zip(&beta[..p]).map(|(&a, &b)| a * b).sum() };
    let mut sse = 0.0;
    for (t, &yt) in y.iter().enumerate() {
        make_row(t as f64, t, &mut x);
        let e = yt - dot_beta(&x);
        sse += e * e;
    }
    let mut out = Vec::with_capacity(h_steps);
    let (mut damp, mut pw) = (0.0, 1.0);
    for h in 1..=h_steps {
        pw *= 0.98;
        damp += pw;
        make_row((n - 1) as f64 + damp, n - 1 + h, &mut x);
        out.push(dot_beta(&x));
    }
    let denom = if n > p { (n - p) as f64 } else { 1.0 };
    Some((out, (sse / denom).sqrt()))
}

fn seasonal_naive(y: &[f64], w0: usize, h_steps: usize) -> Vec<f64> {
    let (mut tot, mut cnt) = ([0.0; 7], [0.0; 7]);
    let start = y.len().saturating_sub(28);
    for (off, &yt) in y[start..].iter().enumerate() {
        let w = (w0 + start + off) % 7;
        tot[w] += yt;
        cnt[w] += 1.0;
    }
    (1..=h_steps)
        .map(|h| {
            let w = (w0 + y.len() + h - 1) % 7;
            if cnt[w] > 0.0 { tot[w] / cnt[w] } else { 0.0 }
        })
        .collect()
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelScore {
    pub name: String,
    pub weight: f64,
    pub error: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Ensemble {
    pub path: Vec<f64>,
    pub sigma: f64,
    pub rho: f64,
    pub accuracy: Option<f64>,
    pub models: Vec<ModelScore>,
}

fn kalman_path(y: &[f64], w0: usize, h_steps: usize) -> Vec<f64> {
    let idx = weekday_index(y, w0);
    let adj: Vec<f64> = y
        .iter()
        .enumerate()
        .map(|(i, &v)| v - idx[(w0 + i) % 7])
        .collect();
    let k = kalman(&adj, 1, true);
    let mut out = Vec::with_capacity(h_steps);
    let (mut reach, mut pw) = (0.0, 1.0);
    for h in 0..h_steps {
        pw *= 0.98;
        reach += pw;
        out.push((k.level + k.slope * reach + idx[(w0 + y.len() + h) % 7]).max(0.0));
    }
    out
}

pub fn run_models(
    plain: &[f64],
    raw: &[f64],
    w0: usize,
    doy0: usize,
    h_steps: usize,
) -> (Vec<&'static str>, Vec<Vec<f64>>, Vec<f64>) {
    let mut names = Vec::with_capacity(6);
    let mut paths = Vec::with_capacity(6);
    let mut sigmas = Vec::with_capacity(6);

    let hw = holt_winters(plain);
    names.push("Holt-Winters");
    paths.push((1..=h_steps).map(|h| hw_ahead(&hw, plain.len(), h)).collect());
    sigmas.push(hw.sigma);

    if plain.len() >= 21 {
        let (th, s) = theta_forecast(plain, w0, h_steps);
        names.push("Theta");
        paths.push(th);
        sigmas.push(s);
    }
    if raw.len() >= 56 {
        if let Some((hr, s)) = harmonic_forecast(raw, w0, doy0, h_steps) {
            names.push("Harmonic regression");
            paths.push(hr);
            sigmas.push(s);
        }
    }
    if plain.len() >= 14 {
        names.push("Seasonal naive");
        paths.push(seasonal_naive(plain, w0, h_steps));
        sigmas.push(0.0);
    }
    if plain.len() >= 56 {
        if let Ok(f) = arima(plain, 7, h_steps) {
            names.push("SARIMA");
            paths.push(f.forecast.into_iter().map(|v| v.max(0.0)).collect());
            sigmas.push(f.sigma);
        }
    }
    if plain.len() >= 21 {
        names.push("Kalman filter");
        paths.push(kalman_path(plain, w0, h_steps));
        sigmas.push(0.0);
    }
    (names, paths, sigmas)
}

pub fn forecast_ensemble<F>(
    y: &[f64],
    w0: usize,
    doy0: usize,
    h_steps: usize,
    factor: F,
) -> Ensemble
where
    F: Fn(usize) -> f64,
{
    let n = y.len();
    let plain: Vec<f64> = y.iter().enumerate().map(|(i, &v)| v / factor(i)).collect();
    const HOLD: usize = 28;
    let mut score_map: Vec<(&'static str, f64, f64)> = Vec::new();
    let mut out = Ensemble::default();

    if n >= 84 {
        let cut = n - HOLD;
        let (names, paths, _) = run_models(&plain[..cut], &y[..cut], w0, doy0, HOLD);
        let factors: Vec<f64> = (0..HOLD).map(|i| factor(cut + i)).collect();
        let mut total = 0.0;
        for (k, &name) in names.iter().enumerate() {
            let mut mae = 0.0;
            for i in 0..HOLD {
                let g = if name == "Harmonic regression" {
                    paths[k][i]
                } else {
                    paths[k][i] * factors[i]
                };
                mae += (g.max(0.0) - y[cut + i]).abs();
            }
            mae /= HOLD as f64;
            let w = 1.0 / (mae * mae + 1e-9);
            score_map.push((name, w, mae));
            total += w;
        }
        for (_, w, _) in &mut score_map {
            *w /= total;
        }
        let mut resid = [0.0; HOLD];
        let mut real_sum = 0.0;
        let mut abs_err = 0.0;
        let mut sse = 0.0;
        for i in 0..HOLD {
            let mut v = 0.0;
            for (k, &name) in names.iter().enumerate() {
                let g = if name == "Harmonic regression" {
                    paths[k][i]
                } else {
                    paths[k][i] * factors[i]
                };
                v += score_map[k].1 * g.max(0.0);
            }
            let r = y[cut + i] - v;
            resid[i] = r;
            real_sum += y[cut + i];
            abs_err += r.abs();
            sse += r * r;
        }
        out.sigma = (sse / HOLD as f64).sqrt();
        let rm = mean(&resid);
        let (mut l_num, mut l_den) = (0.0, 0.0);
        for w in resid.windows(2) {
            l_num += (w[1] - rm) * (w[0] - rm);
            l_den += (w[0] - rm) * (w[0] - rm);
        }
        out.rho = clamp(if l_den == 0.0 { 0.0 } else { l_num / l_den }, -0.5, 0.9);
        if real_sum > 0.0 {
            out.accuracy = Some(clamp(1.0 - abs_err / real_sum, 0.0, 1.0));
        }
    }

    let (names, paths, sigmas) = run_models(&plain, y, w0, doy0, h_steps);
    if score_map.is_empty() && !names.is_empty() {
        let eq = 1.0 / names.len() as f64;
        for &name in &names {
            score_map.push((name, eq, 0.0));
        }
        let (mut sig_sum, mut sig_cnt) = (0.0, 0.0);
        for &s in &sigmas {
            if s > 0.0 {
                sig_sum += s;
                sig_cnt += 1.0;
            }
        }
        out.sigma = if sig_cnt > 0.0 {
            sig_sum / sig_cnt
        } else {
            sigmas[0]
        };
    }

    let weight_of = |name: &str| -> (f64, f64) {
        score_map
            .iter()
            .find(|&&(n, _, _)| n == name)
            .map_or((0.0, 0.0), |&(_, w, e)| (w, e))
    };
    let sum_w: f64 = names.iter().map(|&name| weight_of(name).0).sum();
    let inv_sum_w = if sum_w > 0.0 { 1.0 / sum_w } else { 0.0 };
    out.path = vec![0.0; h_steps];
    for (k, &name) in names.iter().enumerate() {
        let (rw, err) = weight_of(name);
        let w = if sum_w > 0.0 {
            rw * inv_sum_w
        } else {
            1.0 / names.len() as f64
        };
        for h in 0..h_steps {
            let v = if name == "Harmonic regression" {
                paths[k][h] / factor(n + h)
            } else {
                paths[k][h]
            };
            out.path[h] += w * v;
        }
        out.models.push(ModelScore {
            name: name.to_string(),
            weight: w,
            error: err,
        });
    }
    out.models.sort_by(|a, b| b.weight.total_cmp(&a.weight));
    out
}

pub fn sum_spread(sigma: f64, rho: f64, n: usize) -> f64 {
    sigma * ((n as f64) * (1.0 + rho) / (1.0 - rho)).sqrt()
}

pub fn demand_class(y: &[f64]) -> (&'static str, f64, f64) {
    const ADI_CUT: f64 = 1.32;
    const CV2_CUT: f64 = 0.49;
    let (mut cnt, mut s) = (0usize, 0.0);
    for &v in y {
        if v > 0.0 {
            cnt += 1;
            s += v;
        }
    }
    if cnt == 0 {
        return ("", 0.0, 0.0);
    }
    let adi = y.len() as f64 / cnt as f64;
    let m = s / cnt as f64;
    let mut cv2 = 0.0;
    if m > 0.0 && cnt > 1 {
        let ss: f64 = y
            .iter()
            .filter(|&&v| v > 0.0)
            .map(|&v| (v - m) * (v - m))
            .sum();
        cv2 = (ss / (cnt - 1) as f64) / (m * m);
    }
    let class = match (adi < ADI_CUT, cv2 < CV2_CUT) {
        (true, true) => "smooth",
        (true, false) => "erratic",
        (false, true) => "intermittent",
        (false, false) => "lumpy",
    };
    (class, adi, cv2)
}

pub fn ses_level(y: &[f64]) -> f64 {
    let (mut best, mut least) = (mean(y), f64::INFINITY);
    let init = mean(&y[..y.len().min(14)]);
    for &alpha in &[0.02, 0.05, 0.1, 0.2, 0.3] {
        let (mut level, mut sse) = (init, 0.0);
        for &v in y {
            let e = v - level;
            sse += e * e;
            level += alpha * e;
        }
        if sse < least {
            least = sse;
            best = level;
        }
    }
    best.max(0.0)
}

pub fn croston(y: &[f64], alpha: f64) -> (f64, f64, usize, bool) {
    let count = y.iter().filter(|&&v| v > 0.0).count();
    if count == 0 {
        return (0.0, 0.0, 0, false);
    }
    let (mut size, mut gap, mut interval, mut ok) = (0.0, 1usize, y.len() as f64 / count as f64, false);
    for &v in y {
        if v > 0.0 {
            if !ok {
                size = v;
                ok = true;
            } else {
                size += alpha * (v - size);
                interval += alpha * (gap as f64 - interval);
            }
            gap = 1;
        } else {
            gap += 1;
        }
    }
    if !ok {
        return (0.0, 0.0, 0, false);
    }
    interval = interval.max(1.0);
    ((1.0 - 0.5 * alpha) * size / interval, interval, gap - 1, true)
}

pub fn tsb(y: &[f64], alpha_p: f64, alpha_z: f64) -> f64 {
    let (mut cnt, mut s) = (0usize, 0.0);
    for &v in y {
        if v > 0.0 {
            cnt += 1;
            s += v;
        }
    }
    if cnt == 0 {
        return 0.0;
    }
    let mut p = cnt as f64 / y.len() as f64;
    let mut z = s / cnt as f64;
    for &v in y {
        if v > 0.0 {
            p += alpha_p * (1.0 - p);
            z += alpha_z * (v - z);
        } else {
            p -= alpha_p * p;
        }
    }
    p * z
}

pub fn no_sale_chance(weekly: &[f64], scale: f64, k: f64) -> f64 {
    let mu = mean(weekly) * scale;
    let v = var(weekly) * scale * scale;
    if mu <= 0.0 {
        return 1.0;
    }
    if v > mu * 1.05 {
        let r = mu * mu / (v - mu);
        (r / (r + mu)).powf(r * k)
    } else {
        (-mu * k).exp()
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct BgNbd {
    pub r: f64,
    pub alpha: f64,
    pub a: f64,
    pub b: f64,
}

fn bgnbd_ll(p: BgNbd, x: &[f64], tx: &[f64], cap_t: &[f64], w: &[f64]) -> f64 {
    let base = -lgamma(p.r) + p.r * p.alpha.ln() + lgamma(p.a + p.b) - lgamma(p.b);
    let ln_a = p.a.ln();
    let mut ll = 0.0;
    for i in 0..x.len() {
        let xi = x[i];
        let r_x = p.r + xi;
        let a12 = base + lgamma(r_x) + lgamma(p.b + xi) - lgamma(p.a + p.b + xi);
        let a3 = -r_x * (p.alpha + cap_t[i]).ln();
        let term = if xi > 0.0 {
            let a4 = ln_a - (p.b + xi - 1.0).ln() - r_x * (p.alpha + tx[i]).ln();
            a12 + log_sum_exp(a3, a4)
        } else {
            a12 + a3
        };
        ll += w[i] * term;
    }
    ll
}

pub fn fit_bgnbd(x: &[f64], tx: &[f64], cap_t: &[f64], w: &[f64]) -> Option<BgNbd> {
    let from = [0.0, (mean(cap_t) * 0.5).max(1.0).ln(), 0.0, 0.0];
    let neg = |v: &[f64]| -> f64 {
        if v.iter().any(|&k| !(-8.0..=8.0).contains(&k)) {
            return f64::INFINITY;
        }
        let ll = bgnbd_ll(
            BgNbd {
                r: v[0].exp(),
                alpha: v[1].exp(),
                a: v[2].exp(),
                b: v[3].exp(),
            },
            x,
            tx,
            cap_t,
            w,
        );
        if ll.is_finite() { -ll } else { f64::INFINITY }
    };
    let (best, _) = super::quant::base::minimize(neg, &from, 0.5, 2000);
    let (best, val) = super::quant::base::minimize(neg, &best, 0.1, 2000);
    val.is_finite().then(|| BgNbd {
        r: best[0].exp(),
        alpha: best[1].exp(),
        a: best[2].exp(),
        b: best[3].exp(),
    })
}

impl BgNbd {
    pub fn alive(&self, x: f64, tx: f64, cap_t: f64) -> f64 {
        if x == 0.0 {
            return 1.0;
        }
        let v = 1.0
            / (1.0
                + self.a / (self.b + x - 1.0)
                    * ((self.alpha + cap_t) / (self.alpha + tx)).powf(self.r + x));
        if v.is_finite() { clamp(v, 0.0, 1.0) } else { 0.0 }
    }

    pub fn expected(&self, x: f64, tx: f64, cap_t: f64, t: f64) -> f64 {
        let fallback = || {
            let v = self.alive(x, tx, cap_t) * t * (self.r + x) / (self.alpha + cap_t).max(1e-6);
            if v.is_finite() && v >= 0.0 { v } else { 0.0 }
        };
        if self.a <= 1.001 {
            return fallback();
        }
        let z = t / (self.alpha + cap_t + t);
        let head = (self.a + self.b + x - 1.0) / (self.a - 1.0);
        let body = 1.0
            - ((self.alpha + cap_t) / (self.alpha + cap_t + t)).powf(self.r + x)
                * hyp2f1(self.r + x, self.b + x, self.a + self.b + x - 1.0, z);
        let mut den = 1.0;
        if x > 0.0 {
            den += self.a / (self.b + x - 1.0)
                * ((self.alpha + cap_t) / (self.alpha + tx)).powf(self.r + x);
        }
        let v = head * body / den;
        if v.is_finite() && v >= 0.0 { v } else { fallback() }
    }
}

fn hyp2f1(a: f64, b: f64, c: f64, z: f64) -> f64 {
    let (mut term, mut s) = (1.0, 1.0);
    for k in 0..20000 {
        let fk = k as f64;
        term *= (a + fk) * (b + fk) / ((c + fk) * (fk + 1.0)) * z;
        s += term;
        if term.abs() < 1e-12 * s.abs() {
            break;
        }
    }
    s
}

#[derive(Clone, Copy, Debug, Default)]
pub struct GammaGamma {
    pub p: f64,
    pub q: f64,
    pub g: f64,
}

pub fn fit_gamma_gamma(n: &[f64], m: &[f64]) -> Option<GammaGamma> {
    let scale = quantile(m, 0.5);
    if scale <= 0.0 || n.len() < 10 {
        return None;
    }
    // A fit on 5,000 customers spread over all of them says what one on every customer would, in a bounded time.
    let every = (n.len() / 5000).max(1);
    let ms_n: Vec<(f64, f64, f64, f64)> = m
        .iter()
        .zip(n)
        .step_by(every)
        .map(|(&mv, &nv)| {
            let ms = mv / scale;
            (nv, ms * nv, ms.ln(), nv.ln())
        })
        .collect();
    let neg = |v: &[f64]| -> f64 {
        if v.iter().any(|&k| !(-12.0..=12.0).contains(&k)) {
            return f64::INFINITY;
        }
        let (p, q, g) = (v[0].exp(), v[1].exp(), v[2].exp());
        let q_term = q * g.ln() - lgamma(q);
        let mut ll = 0.0;
        for &(ni, msn, ln_ms, ln_n) in &ms_n {
            let px = p * ni;
            ll += q_term + lgamma(px + q) - lgamma(px)
                + (px - 1.0) * ln_ms
                + px * ln_n
                - (px + q) * (g + msn).ln();
        }
        if ll.is_nan() { f64::INFINITY } else { -ll }
    };
    let (best, _) = super::quant::base::minimize(neg, &[0.0, 1.0, 0.0], 0.5, 2000);
    let (best, val) = super::quant::base::minimize(neg, &best, 0.1, 2000);
    if !val.is_finite() || best[1].exp() <= 1.0 {
        return None;
    }
    Some(GammaGamma {
        p: best[0].exp(),
        q: best[1].exp(),
        g: best[2].exp() * scale,
    })
}

impl GammaGamma {
    pub fn spend(&self, n: f64, m: f64) -> f64 {
        (self.g + m * n) * self.p / (self.p * n + self.q - 1.0)
    }
}
