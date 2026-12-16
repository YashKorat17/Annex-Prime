use serde::Serialize;

use super::base::{clamp, flat_inverse_into, lgamma, mean, minimize, round_to, sum};

pub fn gamma_p(a: f64, x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    let lg = lgamma(a);
    if x < a + 1.0 {
        let mut s = 1.0 / a;
        let mut term = 1.0 / a;
        for n in 1..500 {
            term *= x / (a + n as f64);
            s += term;
            if term.abs() < s.abs() * 1e-14 {
                break;
            }
        }
        return s * (-x + a * x.ln() - lg).exp();
    }
    let (mut b, mut c, mut d) = (x + 1.0 - a, 1e300, 1.0 / (x + 1.0 - a));
    let mut h = d;
    for i in 1..500 {
        let an = -(i as f64) * (i as f64 - a);
        b += 2.0;
        d = an * d + b;
        if d.abs() < 1e-300 {
            d = 1e-300;
        }
        c = b + an / c;
        if c.abs() < 1e-300 {
            c = 1e-300;
        }
        d = 1.0 / d;
        let del = d * c;
        h *= del;
        if (del - 1.0).abs() < 1e-14 {
            break;
        }
    }
    1.0 - (-x + a * x.ln() - lg).exp() * h
}

pub fn chi_sq_sf(x: f64, k: usize) -> f64 {
    if k == 0 {
        1.0
    } else {
        clamp(1.0 - gamma_p(k as f64 * 0.5, x * 0.5), 0.0, 1.0)
    }
}

pub fn ljung_box(e: &[f64], h: usize, fitted: usize) -> (f64, f64) {
    let n = e.len() as f64;
    let m = mean(e);
    let den: f64 = e.iter().map(|&v| (v - m) * (v - m)).sum();
    if den == 0.0 {
        return (0.0, 1.0);
    }
    let mut q = 0.0;
    for k in 1..=h.min(e.len().saturating_sub(1)) {
        let num: f64 = (k..e.len())
            .map(|t| (e[t] - m) * (e[t - k] - m))
            .sum();
        let r = num / den;
        q += r * r / (n - k as f64);
    }
    q *= n * (n + 2.0);
    (q, chi_sq_sf(q, h.saturating_sub(fitted).max(1)))
}

pub fn adf(y: &[f64], lags: usize, constant: bool) -> (f64, bool) {
    let n = y.len();
    if n < lags + 10 {
        return (0.0, false);
    }
    let cols = 1 + usize::from(constant) + lags;
    let rows = (n - 1) - lags;
    if rows <= cols {
        return (0.0, false);
    }
    let mut xtx = vec![0.0; cols * cols];
    let mut xty = vec![0.0; cols];
    let mut row = vec![0.0; cols];
    for t in lags..(n - 1) {
        row[0] = y[t];
        let mut idx = 1;
        if constant {
            row[idx] = 1.0;
            idx += 1;
        }
        for i in 1..=lags {
            row[idx] = y[t + 1 - i] - y[t - i];
            idx += 1;
        }
        let target = y[t + 1] - y[t];
        for a in 0..cols {
            let ra = row[a];
            xty[a] += ra * target;
            for b in 0..cols {
                xtx[a * cols + b] += ra * row[b];
            }
        }
    }
    let mut inv = vec![0.0; cols * cols];
    let mut aug = vec![0.0; 2 * cols * cols];
    if !flat_inverse_into(&xtx, cols, &mut inv, &mut aug) {
        return (0.0, false);
    }
    let beta: Vec<f64> = (0..cols)
        .map(|a| inv[a * cols..(a + 1) * cols].iter().zip(&xty).map(|(&u, &v)| u * v).sum())
        .collect();
    let mut ss = 0.0;
    for t in lags..(n - 1) {
        let mut pred = beta[0] * y[t];
        let mut idx = 1;
        if constant {
            pred += beta[idx];
            idx += 1;
        }
        for i in 1..=lags {
            pred += beta[idx] * (y[t + 1 - i] - y[t - i]);
            idx += 1;
        }
        let e = (y[t + 1] - y[t]) - pred;
        ss += e * e;
    }
    let se = (ss / (rows - cols) as f64 * inv[0]).max(0.0).sqrt();
    if se == 0.0 { (0.0, false) } else { (beta[0] / se, true) }
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArimaFit {
    pub order: String,
    #[serde(skip)]
    pub p: usize,
    #[serde(skip)]
    pub d: usize,
    #[serde(skip)]
    pub q: usize,
    #[serde(skip)]
    pub sp: usize,
    #[serde(skip)]
    pub sq: usize,
    pub s: usize,
    pub coef: Vec<f64>,
    pub sigma: f64,
    pub aic: f64,
    pub adf: f64,
    pub ljung_p: f64,
    pub forecast: Vec<f64>,
    pub sum: f64,
    pub sum_low: f64,
    pub sum_high: f64,
    pub tried: usize,
}

#[derive(Clone, Copy)]
struct ArimaSpec {
    p: usize,
    q: usize,
    sp: usize,
    sq: usize,
    s: usize,
}

impl ArimaSpec {
    fn ar_len(&self) -> usize {
        self.p + self.s * self.sp + 1
    }

    fn ma_len(&self) -> usize {
        self.q + self.s * self.sq + 1
    }

    fn fill_polys<'a>(
        &self,
        c: &[f64],
        ar_buf: &'a mut [f64],
        ma_buf: &'a mut [f64],
    ) -> (&'a [f64], &'a [f64]) {
        let phi = &c[..self.p];
        let theta = &c[self.p..self.p + self.q];
        let s_phi = if self.sp > 0 { c[self.p + self.q] } else { 0.0 };
        let s_theta = if self.sq > 0 {
            c[self.p + self.q + self.sp]
        } else {
            0.0
        };
        let al = self.ar_len();
        let ml = self.ma_len();
        let ar = &mut ar_buf[..al];
        let ma = &mut ma_buf[..ml];
        ar.fill(0.0);
        ma.fill(0.0);
        for (i, &v) in phi.iter().enumerate() {
            ar[i + 1] += v;
        }
        if self.sp > 0 {
            ar[self.s] += s_phi;
            for (i, &v) in phi.iter().enumerate() {
                ar[self.s + i + 1] -= v * s_phi;
            }
        }
        for (i, &v) in theta.iter().enumerate() {
            ma[i + 1] += v;
        }
        if self.sq > 0 {
            ma[self.s] += s_theta;
            for (i, &v) in theta.iter().enumerate() {
                ma[self.s + i + 1] += v * s_theta;
            }
        }
        (ar, ma)
    }

    fn fill_residuals(
        &self,
        w: &[f64],
        c: &[f64],
        start: usize,
        ar_buf: &mut [f64],
        ma_buf: &mut [f64],
        e: &mut [f64],
    ) -> f64 {
        let (ar, ma) = self.fill_polys(c, ar_buf, ma_buf);
        e[..w.len()].fill(0.0);
        let mut ss = 0.0;
        for t in start..w.len() {
            let mut v = w[t];
            for (i, &ari) in ar.iter().enumerate().skip(1) {
                v -= ari * w[t - i];
            }
            for (j, &maj) in ma.iter().enumerate().skip(1) {
                if t < j {
                    break;
                }
                v -= maj * e[t - j];
            }
            e[t] = v;
            ss += v * v;
        }
        ss
    }
}

fn admissible(c: &[f64], sp: ArimaSpec) -> bool {
    let tri = |a1: f64, a2: f64| a2.abs() < 0.99 && a1 + a2 < 0.99 && a2 - a1 < 0.99;
    let phi = &c[..sp.p];
    let theta = &c[sp.p..sp.p + sp.q];
    match sp.p {
        1 if phi[0].abs() >= 0.99 => return false,
        2 if !tri(phi[0], phi[1]) => return false,
        _ => {}
    }
    match sp.q {
        1 if theta[0].abs() >= 0.99 => return false,
        2 if !tri(-theta[0], -theta[1]) => return false,
        _ => {}
    }
    c[sp.p + sp.q..].iter().all(|&v| v.abs() < 0.99)
}

pub fn arima(y: &[f64], s: usize, h: usize) -> Result<ArimaFit, &'static str> {
    if y.len() < 3 * s + 10 {
        return Err("insufficient days for ARIMA");
    }
    let lags = ((y.len() as f64).cbrt() as usize).min(7);
    let (adf_stat, _) = adf(y, lags, true);
    let d = usize::from(adf_stat > -2.86);
    arima_with(y, s, h, d, adf_stat, None)
}

fn arima_with(
    y: &[f64],
    s: usize,
    h: usize,
    d: usize,
    adf_stat: f64,
    only: Option<ArimaSpec>,
) -> Result<ArimaFit, &'static str> {
    let mut w: Vec<f64> = if d == 1 {
        y.windows(2).map(|p| p[1] - p[0]).collect()
    } else {
        y.to_vec()
    };
    let mut mu = 0.0;
    if d == 0 {
        mu = mean(&w);
        for v in &mut w {
            *v -= mu;
        }
    }
    let start = if s == 0 { 2 } else { 2 + s };
    let mut best = ArimaFit {
        aic: f64::INFINITY,
        ..Default::default()
    };
    let mut best_spec = ArimaSpec {
        p: 0,
        q: 0,
        sp: 0,
        sq: 0,
        s,
    };
    let mut best_coef = Vec::new();
    let mut specs = Vec::with_capacity(if only.is_some() { 1 } else { 36 });
    if let Some(sp) = only {
        specs.push(sp);
    } else {
        for p in 0..=2 {
            for q in 0..=2 {
                for sp in 0..=1 {
                    for sq in 0..=1 {
                        if s == 0 && (sp > 0 || sq > 0) {
                            continue;
                        }
                        specs.push(ArimaSpec { p, q, sp, sq, s });
                    }
                }
            }
        }
    }

    let poly_cap = only.map_or(3 + s, |sp| sp.ar_len().max(sp.ma_len()));
    let mut ar_buf = vec![0.0; poly_cap];
    let mut ma_buf = vec![0.0; poly_cap];
    let mut e_buf = vec![0.0; w.len() + h];
    let mut tried = 0usize;
    let n_obs = (w.len() - start) as f64;

    for sp in specs {
        let k = sp.p + sp.q + sp.sp + sp.sq;
        let (coef, ss) = if k == 0 {
            let ss = if admissible(&[], sp) {
                sp.fill_residuals(&w, &[], start, &mut ar_buf, &mut ma_buf, &mut e_buf)
            } else {
                f64::INFINITY
            };
            (Vec::new(), ss)
        } else {
            let init = [0.1; 6];
            minimize(
                |c| {
                    if !admissible(c, sp) {
                        return f64::INFINITY;
                    }
                    sp.fill_residuals(&w, c, start, &mut ar_buf, &mut ma_buf, &mut e_buf)
                },
                &init[..k],
                0.2,
                300 * k,
            )
        };
        if !ss.is_finite() {
            continue;
        }
        tried += 1;
        let sigma2 = (ss / n_obs).max(1e-18);
        let params = k + 1 + usize::from(d == 0);
        let aic = n_obs * sigma2.ln() + 2.0 * params as f64;
        if aic < best.aic {
            best.aic = aic;
            best.sigma = sigma2.sqrt();
            best_spec = sp;
            best_coef = coef;
        }
    }
    if best.aic.is_infinite() {
        return Err("no model fitted");
    }

    let sp = best_spec;
    best.p = sp.p;
    best.d = d;
    best.q = sp.q;
    best.sp = sp.sp;
    best.sq = sp.sq;
    best.s = s;
    best.adf = round_to(adf_stat, 3);
    best.tried = tried;
    best.order = if sp.sp == 0 && sp.sq == 0 {
        format!("ARIMA({},{},{})", sp.p, d, sp.q)
    } else {
        format!("SARIMA({},{},{})({},0,{}){s}", sp.p, d, sp.q, sp.sp, sp.sq)
    };
    best.coef = best_coef.iter().map(|&c| round_to(c, 4)).collect();

    sp.fill_residuals(&w, &best_coef, start, &mut ar_buf, &mut ma_buf, &mut e_buf);
    let (_, lp) = ljung_box(&e_buf[start..w.len()], 14, best_coef.len());
    best.ljung_p = round_to(lp, 4);

    let (ar, ma) = sp.fill_polys(&best_coef, &mut ar_buf, &mut ma_buf);
    let mut full = vec![0.0; w.len() + h];
    full[..w.len()].copy_from_slice(&w);
    e_buf[w.len()..w.len() + h].fill(0.0);
    for t in w.len()..(w.len() + h) {
        let mut v = 0.0;
        for (i, &ari) in ar.iter().enumerate().skip(1) {
            v += ari * full[t - i];
        }
        for (j, &maj) in ma.iter().enumerate().skip(1) {
            v += maj * e_buf[t - j];
        }
        full[t] = v;
    }
    let mut last = *y.last().unwrap_or(&0.0);
    best.forecast = full[w.len()..]
        .iter()
        .map(|&fv| {
            if d == 1 {
                last += fv;
                last
            } else {
                fv + mu
            }
        })
        .collect();

    let ar_full: Vec<f64> = if d == 1 {
        (0..=ar.len())
            .map(|i| {
                if i == 0 {
                    0.0
                } else {
                    let ai = if i < ar.len() { ar[i] } else { 0.0 };
                    let prev = if i - 1 > 0 { ar[i - 1] } else { -1.0 };
                    ai - prev
                }
            })
            .collect()
    } else {
        ar.to_vec()
    };
    let mut psi = vec![0.0; h];
    if h > 0 {
        psi[0] = 1.0;
        for j in 1..h {
            let mut v = if j < ma.len() { ma[j] } else { 0.0 };
            for (i, &afi) in ar_full.iter().enumerate().skip(1) {
                if i > j {
                    break;
                }
                v += afi * psi[j - i];
            }
            psi[j] = v;
        }
    }
    let mut var_sum = 0.0;
    let mut cum = 0.0;
    for pv in psi {
        cum += pv;
        var_sum += cum * cum;
    }
    best.sum = sum(&best.forecast);
    let sd = best.sigma * var_sum.sqrt();
    best.sum_low = round_to(best.sum - 1.2816 * sd, 2);
    best.sum_high = round_to(best.sum + 1.2816 * sd, 2);
    for fv in &mut best.forecast {
        *fv = round_to(*fv, 2);
    }
    best.sum = round_to(best.sum, 2);
    best.sigma = round_to(best.sigma, 4);
    best.aic = round_to(best.aic, 3);
    Ok(best)
}

impl ArimaFit {
    pub fn refit(&self, y: &[f64], h: usize) -> Result<Vec<f64>, &'static str> {
        let sp = ArimaSpec {
            p: self.p,
            q: self.q,
            sp: self.sp,
            sq: self.sq,
            s: self.s,
        };
        Ok(arima_with(y, self.s, h, self.d, self.adf, Some(sp))?.forecast)
    }
}

pub fn seasonal_naive(y: &[f64], s: usize, h: usize) -> Vec<f64> {
    let m = mean(y);
    (0..h)
        .map(|i| {
            if s == 0 || y.len() + (i % s) < s {
                m
            } else {
                y[y.len() - s + (i % s)]
            }
        })
        .collect()
}

pub fn skill(actual: &[f64], forecast: &[f64], naive: &[f64]) -> (f64, f64, f64) {
    let n = actual.len().min(forecast.len()).min(naive.len());
    if n == 0 {
        return (0.0, 0.0, 0.0);
    }
    let (mut mae, mut mae_n) = (0.0, 0.0);
    for i in 0..n {
        mae += (actual[i] - forecast[i]).abs();
        mae_n += (actual[i] - naive[i]).abs();
    }
    mae /= n as f64;
    mae_n /= n as f64;
    let sk = if mae_n > 0.0 { 1.0 - mae / mae_n } else { 0.0 };
    (round_to(sk, 3), round_to(mae, 2), round_to(mae_n, 2))
}
