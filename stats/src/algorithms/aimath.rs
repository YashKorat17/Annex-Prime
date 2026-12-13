use std::collections::HashMap;
use std::f64::consts::PI;

use serde::Serialize;

use super::quant::arima::arima;
use super::quant::base::{chol_solve, cholesky, lgamma, mean, norm_cdf, quantile, sum, var};
use super::quant::filters::kalman;

pub fn median(xs: &[f64]) -> f64 {
    quantile(xs, 0.5)
}

pub fn clamp(v: f64, lo: f64, hi: f64) -> f64 {
    v.clamp(lo, hi)
}

fn log_sum_exp(a: f64, b: f64) -> f64 {
    let (m, d) = if a > b { (a, b - a) } else { (b, a - b) };
    m + (1.0 + d.exp()).ln()
}

fn lag1(xs: &[f64]) -> f64 {
    if xs.len() < 3 {
        return 0.0;
    }
    let m = mean(xs);
    let mut num = 0.0;
    let mut den = 0.0;
    for i in 1..xs.len() {
        num += (xs[i] - m) * (xs[i - 1] - m);
        den += (xs[i - 1] - m) * (xs[i - 1] - m);
    }
    if den == 0.0 {
        0.0
    } else {
        num / den
    }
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
        for j in (i + 1)..n {
            let d = x[j] - x[i];
            if d > 0.0 {
                s += 1;
            } else if d < 0.0 {
                s -= 1;
            }
            slopes.push(d / (j - i) as f64);
        }
    }
    let mut ties: HashMap<u64, usize> = HashMap::new();
    for &v in x {
        *ties.entry(v.to_bits()).or_insert(0) += 1;
    }
    let mut var_s = (n * (n - 1) * (2 * n + 5)) as f64;
    for &t in ties.values() {
        if t > 1 {
            var_s -= (t * (t - 1) * (2 * t + 5)) as f64;
        }
    }
    var_s /= 18.0;
    let z = if var_s > 0.0 {
        if s > 0 {
            (s - 1) as f64 / var_s.sqrt()
        } else if s < 0 {
            (s + 1) as f64 / var_s.sqrt()
        } else {
            0.0
        }
    } else {
        0.0
    };
    TrendTest {
        tau: s as f64 / (0.5 * (n * (n - 1)) as f64),
        p: 2.0 * (1.0 - norm_cdf(z.abs())),
        slope: median(&slopes),
    }
}

fn nelder_mead<F>(f: F, start: &[f64], step: f64, max_iter: usize) -> (Vec<f64>, f64)
where
    F: Fn(&[f64]) -> f64,
{
    super::quant::base::minimize(f, start, step, max_iter)
}

#[derive(Clone, Default)]
struct HwFit {
    level: f64,
    trend: f64,
    phi: f64,
    sigma: f64,
    season: Vec<f64>,
}

fn hw_pass(
    y: &[f64],
    m: usize,
    seasonal: bool,
    alpha: f64,
    beta: f64,
    gamma: f64,
    phi: f64,
) -> (f64, HwFit) {
    let n = y.len();
    let start = n.min(2 * m);
    let mut level = mean(&y[..start]);
    let mut trend = 0.0;
    let mut sse = 0.0;
    let mut count = 0usize;
    let mut season = vec![0.0; m];
    if seasonal {
        let cycles = n.min(4 * m) / m;
        if cycles > 0 {
            for c in 0..cycles {
                let part = &y[c * m..c * m + m];
                let part_mean = mean(part);
                for (j, &v) in part.iter().enumerate() {
                    season[j] += (v - part_mean) / cycles as f64;
                }
            }
        }
    }
    for (t, &yt) in y.iter().enumerate() {
        let s = if seasonal { season[t % m] } else { 0.0 };
        let err = yt - (level + phi * trend + s);
        if t >= start {
            sse += err * err;
            count += 1;
        }
        let next = alpha * (yt - s) + (1.0 - alpha) * (level + phi * trend);
        trend = beta * (next - level) + (1.0 - beta) * phi * trend;
        if seasonal {
            season[t % m] = gamma * (yt - next) + (1.0 - gamma) * s;
        }
        level = next;
    }
    let fit = HwFit {
        level,
        trend,
        phi,
        sigma: (sse / (count.max(1) as f64)).sqrt(),
        season: if seasonal { season } else { Vec::new() },
    };
    (sse, fit)
}

fn holt_winters(y: &[f64]) -> HwFit {
    const M: usize = 7;
    let seasonal = y.len() >= 4 * M;
    let gammas: &[f64] = if seasonal { &[0.05, 0.15, 0.3] } else { &[0.0] };
    let mut best = HwFit::default();
    let mut least = f64::INFINITY;
    for &alpha in &[0.05, 0.1, 0.2, 0.35, 0.5] {
        for &beta in &[0.0, 0.02, 0.08] {
            for &gamma in gammas {
                for &phi in &[0.9, 0.98] {
                    let (sse, fit) = hw_pass(y, M, seasonal, alpha, beta, gamma, phi);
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
    if !f.season.is_empty() {
        v += f.season[(n + h - 1) % f.season.len()];
    }
    v
}

pub fn weekday_index(y: &[f64], w0: usize) -> [f64; 7] {
    let mut idx = [0.0; 7];
    let mut cnt = [0.0; 7];
    let from = y.len().saturating_sub(182);
    let m = mean(&y[from..]);
    for (offset, &v) in y[from..].iter().enumerate() {
        let t = from + offset;
        let w = (w0 + t) % 7;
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
    let mut ds = Vec::with_capacity(n);
    for (t, &yt) in y.iter().enumerate() {
        ds.push(yt - idx[(w0 + t) % 7]);
    }
    let tm = (n - 1) as f64 / 2.0;
    let ym = mean(&ds);
    let mut num = 0.0;
    let mut den = 0.0;
    for (t, &v) in ds.iter().enumerate() {
        let dt = t as f64 - tm;
        num += dt * (v - ym);
        den += dt * dt;
    }
    let b = if den > 0.0 { num / den } else { 0.0 };
    let mut best_a = 0.1;
    let mut best_l = ds[0];
    let mut least = f64::INFINITY;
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
    let mut out = Vec::with_capacity(h_steps);
    let decay = (1.0 - best_a).powi(n as i32);
    for h in 1..=h_steps {
        let val = best_l
            + (b / 2.0) * ((h - 1) as f64 + 1.0 / best_a - decay / best_a)
            + idx[(w0 + n + h - 1) % 7];
        out.push(val);
    }
    (out, (least / ((n.saturating_sub(1)).max(1) as f64)).sqrt())
}

fn harmonic_forecast(y: &[f64], w0: usize, doy0: usize, h_steps: usize) -> Option<(Vec<f64>, f64)> {
    let n = y.len();
    let fourier = if n >= 365 { 3 } else { 0 };
    let p = 2 + 6 + 2 * fourier;
    let make_row = |t: f64, day: usize| -> Vec<f64> {
        let mut x = vec![0.0; p];
        x[0] = 1.0;
        x[1] = t / n as f64;
        let w = (w0 + day) % 7;
        if w < 6 {
            x[2 + w] = 1.0;
        }
        for k in 1..=fourier {
            let a = 2.0 * PI * k as f64 * (doy0 + day) as f64 / 365.25;
            x[6 + 2 * k] = a.cos();
            x[7 + 2 * k] = a.sin();
        }
        x
    };
    let mut xtx = vec![vec![0.0; p]; p];
    let mut xty = vec![0.0; p];
    for (t, &yt) in y.iter().enumerate() {
        let x = make_row(t as f64, t);
        for i in 0..p {
            xty[i] += x[i] * yt;
            for j in 0..p {
                xtx[i][j] += x[i] * x[j];
            }
        }
    }
    let scale: f64 = (0..p).map(|i| xtx[i][i]).sum();
    for (i, row) in xtx.iter_mut().enumerate().skip(1) {
        row[i] += 1e-4 * scale / p as f64;
    }
    let l_mat = cholesky(&xtx)?;
    let beta = chol_solve(&l_mat, &xty);
    let fitted = |x: &[f64]| -> f64 { x.iter().zip(beta.iter()).map(|(a, b)| a * b).sum() };

    let mut sse = 0.0;
    for (t, &yt) in y.iter().enumerate() {
        let e = yt - fitted(&make_row(t as f64, t));
        sse += e * e;
    }
    let mut out = Vec::with_capacity(h_steps);
    let mut damp = 0.0;
    let mut pw = 1.0;
    for h in 1..=h_steps {
        pw *= 0.98;
        damp += pw;
        out.push(fitted(&make_row((n - 1) as f64 + damp, n - 1 + h)));
    }
    let denom = if n > p { (n - p) as f64 } else { 1.0 };
    Some((out, (sse / denom).sqrt()))
}

fn seasonal_naive(y: &[f64], w0: usize, h_steps: usize) -> Vec<f64> {
    let mut tot = [0.0; 7];
    let mut cnt = [0.0; 7];
    let start = y.len().saturating_sub(28);
    for (off, &yt) in y[start..].iter().enumerate() {
        let t = start + off;
        let w = (w0 + t) % 7;
        tot[w] += yt;
        cnt[w] += 1.0;
    }
    let mut out = Vec::with_capacity(h_steps);
    for h in 1..=h_steps {
        let w = (w0 + y.len() + h - 1) % 7;
        out.push(if cnt[w] > 0.0 { tot[w] / cnt[w] } else { 0.0 });
    }
    out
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
    let mut reach = 0.0;
    for h in 0..h_steps {
        reach += 0.98f64.powi((h + 1) as i32);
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
    let mut names = Vec::new();
    let mut paths = Vec::new();
    let mut sigmas = Vec::new();

    let hw = holt_winters(plain);
    let mut p = Vec::with_capacity(h_steps);
    for h in 1..=h_steps {
        p.push(hw_ahead(&hw, plain.len(), h));
    }
    names.push("Holt-Winters");
    paths.push(p);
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
            let p: Vec<f64> = f.forecast.into_iter().map(|v| v.max(0.0)).collect();
            names.push("SARIMA");
            paths.push(p);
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
    let mut weights: HashMap<&'static str, f64> = HashMap::new();
    let mut errs: HashMap<&'static str, f64> = HashMap::new();
    let mut out = Ensemble::default();

    if n >= 84 {
        let cut = n - HOLD;
        let (names, paths, _) = run_models(&plain[..cut], &y[..cut], w0, doy0, HOLD);
        let mut total = 0.0;
        for (k, &name) in names.iter().enumerate() {
            let mut mae = 0.0;
            for i in 0..HOLD {
                let f = factor(cut + i);
                let g = if name == "Harmonic regression" {
                    paths[k][i]
                } else {
                    paths[k][i] * f
                };
                mae += (g.max(0.0) - y[cut + i]).abs();
            }
            mae /= HOLD as f64;
            errs.insert(name, mae);
            let w = 1.0 / (mae * mae + 1e-9);
            weights.insert(name, w);
            total += w;
        }
        for w in weights.values_mut() {
            *w /= total;
        }
        let mut resid = vec![0.0; HOLD];
        let mut real_sum = 0.0;
        for i in 0..HOLD {
            let mut v = 0.0;
            for (k, &name) in names.iter().enumerate() {
                let g = if name == "Harmonic regression" {
                    paths[k][i]
                } else {
                    paths[k][i] * factor(cut + i)
                };
                v += weights[name] * g.max(0.0);
            }
            resid[i] = y[cut + i] - v;
            real_sum += y[cut + i];
        }
        let mse: f64 = resid.iter().map(|&r| r * r).sum::<f64>() / HOLD as f64;
        out.sigma = mse.sqrt();
        out.rho = clamp(lag1(&resid), -0.5, 0.9);
        if real_sum > 0.0 {
            let abs_err: f64 = resid.iter().map(|&r| r.abs()).sum();
            out.accuracy = Some(clamp(1.0 - abs_err / real_sum, 0.0, 1.0));
        }
    }

    let (names, paths, sigmas) = run_models(&plain, y, w0, doy0, h_steps);
    if weights.is_empty() && !names.is_empty() {
        let eq = 1.0 / names.len() as f64;
        for &name in &names {
            weights.insert(name, eq);
        }
        let mut sig_sum = 0.0;
        let mut sig_cnt = 0.0;
        for &s in &sigmas {
            if s > 0.0 {
                sig_sum += s;
                sig_cnt += 1.0;
            }
        }
        if sig_cnt > 0.0 {
            out.sigma = sig_sum / sig_cnt;
        } else if !sigmas.is_empty() {
            out.sigma = sigmas[0];
        }
    }

    let sum_w: f64 = names.iter().map(|name| weights[name]).sum();
    out.path = vec![0.0; h_steps];
    for (k, &name) in names.iter().enumerate() {
        let w = weights[name] / sum_w;
        for h in 0..h_steps {
            let mut v = paths[k][h];
            if name == "Harmonic regression" {
                v /= factor(n + h);
            }
            out.path[h] += w * v;
        }
        out.models.push(ModelScore {
            name: name.to_string(),
            weight: w,
            error: errs.get(name).copied().unwrap_or(0.0),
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
    let sizes: Vec<f64> = y.iter().copied().filter(|&v| v > 0.0).collect();
    if sizes.is_empty() {
        return ("", 0.0, 0.0);
    }
    let adi = y.len() as f64 / sizes.len() as f64;
    let mut cv2 = 0.0;
    let m = mean(&sizes);
    if m > 0.0 && sizes.len() > 1 {
        cv2 = var(&sizes) / (m * m);
    }
    let class = if adi < ADI_CUT && cv2 < CV2_CUT {
        "smooth"
    } else if adi < ADI_CUT {
        "erratic"
    } else if cv2 < CV2_CUT {
        "intermittent"
    } else {
        "lumpy"
    };
    (class, adi, cv2)
}

pub fn ses_level(y: &[f64]) -> f64 {
    let mut best = mean(y);
    let mut least = f64::INFINITY;
    let init = mean(&y[..y.len().min(14)]);
    for &alpha in &[0.02, 0.05, 0.1, 0.2, 0.3] {
        let mut level = init;
        let mut sse = 0.0;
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
    let mut size = 0.0;
    let mut gap = 1usize;
    let mut interval = y.len() as f64 / count as f64;
    let mut ok = false;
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
    ((1.0 - alpha / 2.0) * size / interval, interval, gap - 1, true)
}

pub fn tsb(y: &[f64], alpha_p: f64, alpha_z: f64) -> f64 {
    let sizes: Vec<f64> = y.iter().copied().filter(|&v| v > 0.0).collect();
    if sizes.is_empty() {
        return 0.0;
    }
    let mut p = sizes.len() as f64 / y.len() as f64;
    let mut z = mean(&sizes);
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
    let mut ll = 0.0;
    let base = -lgamma(p.r) + p.r * p.alpha.ln() + lgamma(p.a + p.b) - lgamma(p.b);
    for i in 0..x.len() {
        let a12 = base + lgamma(p.r + x[i]) + lgamma(p.b + x[i]) - lgamma(p.a + p.b + x[i]);
        let a3 = -(p.r + x[i]) * (p.alpha + cap_t[i]).ln();
        if x[i] > 0.0 {
            let a4 = p.a.ln()
                - (p.b + x[i] - 1.0).ln()
                - (p.r + x[i]) * (p.alpha + tx[i]).ln();
            ll += w[i] * (a12 + log_sum_exp(a3, a4));
        } else {
            ll += w[i] * (a12 + a3);
        }
    }
    ll
}

pub fn fit_bgnbd(x: &[f64], tx: &[f64], cap_t: &[f64], w: &[f64]) -> Option<BgNbd> {
    let from = [0.0, (mean(cap_t) / 2.0).max(1.0).ln(), 0.0, 0.0];
    let neg = |v: &[f64]| -> f64 {
        for &k in v {
            if !(-8.0..=8.0).contains(&k) {
                return f64::INFINITY;
            }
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
        if ll.is_nan() || ll.is_infinite() {
            f64::INFINITY
        } else {
            -ll
        }
    };
    let (best, _) = nelder_mead(neg, &from, 0.5, 2000);
    let (best, val) = nelder_mead(neg, &best, 0.1, 2000);
    if val.is_infinite() || val.is_nan() {
        return None;
    }
    Some(BgNbd {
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
        if v.is_nan() || v.is_infinite() {
            0.0
        } else {
            clamp(v, 0.0, 1.0)
        }
    }

    pub fn expected(&self, x: f64, tx: f64, cap_t: f64, t: f64) -> f64 {
        let fallback = || -> f64 {
            let v = self.alive(x, tx, cap_t) * t * (self.r + x) / (self.alpha + cap_t).max(1e-6);
            if v.is_nan() || v.is_infinite() || v < 0.0 {
                0.0
            } else {
                v
            }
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
        if v.is_nan() || v.is_infinite() || v < 0.0 {
            fallback()
        } else {
            v
        }
    }
}

fn hyp2f1(a: f64, b: f64, c: f64, z: f64) -> f64 {
    let mut term = 1.0;
    let mut s = 1.0;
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
    let scale = median(m);
    if scale <= 0.0 || n.len() < 10 {
        return None;
    }
    let ms: Vec<f64> = m.iter().map(|&v| v / scale).collect();
    let neg = |v: &[f64]| -> f64 {
        for &k in v {
            if !(-12.0..=12.0).contains(&k) {
                return f64::INFINITY;
            }
        }
        let p = v[0].exp();
        let q = v[1].exp();
        let g = v[2].exp();
        let mut ll = 0.0;
        for i in 0..n.len() {
            let px = p * n[i];
            ll += lgamma(px + q) - lgamma(px) - lgamma(q)
                + q * g.ln()
                + (px - 1.0) * ms[i].ln()
                + px * n[i].ln()
                - (px + q) * (g + ms[i] * n[i]).ln();
        }
        if ll.is_nan() {
            f64::INFINITY
        } else {
            -ll
        }
    };
    let (best, _) = nelder_mead(neg, &[0.0, 1.0, 0.0], 0.5, 2000);
    let (best, val) = nelder_mead(neg, &best, 0.1, 2000);
    if val.is_infinite() || val.is_nan() || best[1].exp() <= 1.0 {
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

#[allow(dead_code)]
pub fn mean_slice(xs: &[f64]) -> f64 {
    mean(xs)
}

#[allow(dead_code)]
pub fn sum_slice(xs: &[f64]) -> f64 {
    sum(xs)
}
