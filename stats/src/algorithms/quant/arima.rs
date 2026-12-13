use serde::Serialize;

use super::base::{clamp, lgamma, mean, minimize, ols, round_to, sum};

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
    let mut b = x + 1.0 - a;
    let mut c = 1.0 / 1e-300;
    let mut d = 1.0 / b;
    let mut h = d;
    for i in 1..500 {
        let fi = i as f64;
        let an = -fi * (fi - a);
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
        return 1.0;
    }
    clamp(1.0 - gamma_p(k as f64 / 2.0, x / 2.0), 0.0, 1.0)
}

pub fn ljung_box(e: &[f64], h: usize, fitted: usize) -> (f64, f64) {
    let n = e.len() as f64;
    let m = mean(e);
    let den: f64 = e.iter().map(|&v| (v - m) * (v - m)).sum();
    if den == 0.0 {
        return (0.0, 1.0);
    }
    let mut q = 0.0;
    for k in 1..=h {
        if k >= e.len() {
            break;
        }
        let mut num = 0.0;
        for t in k..e.len() {
            num += (e[t] - m) * (e[t - k] - m);
        }
        let r = num / den;
        q += r * r / (n - k as f64);
    }
    q *= n * (n + 2.0);
    let df = if h > fitted { h - fitted } else { 1 };
    (q, chi_sq_sf(q, df))
}

pub fn adf(y: &[f64], lags: usize, constant: bool) -> (f64, bool) {
    let n = y.len();
    if n < lags + 10 {
        return (0.0, false);
    }
    let mut dy = Vec::with_capacity(n - 1);
    for i in 1..n {
        dy.push(y[i] - y[i - 1]);
    }
    let mut x = Vec::with_capacity(dy.len() - lags);
    let mut target = Vec::with_capacity(dy.len() - lags);
    for t in lags..dy.len() {
        let mut row = Vec::with_capacity(lags + 2);
        row.push(y[t]);
        if constant {
            row.push(1.0);
        }
        for i in 1..=lags {
            row.push(dy[t - i]);
        }
        x.push(row);
        target.push(dy[t]);
    }
    let Some((beta, resid, inv)) = ols(&x, &target) else {
        return (0.0, false);
    };
    if resid.len() <= beta.len() {
        return (0.0, false);
    }
    let ss: f64 = resid.iter().map(|&e| e * e).sum();
    let s2 = ss / (resid.len() - beta.len()) as f64;
    let se = (s2 * inv[0][0]).max(0.0).sqrt();
    if se == 0.0 {
        (0.0, false)
    } else {
        (beta[0] / se, true)
    }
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
    fn polys(&self, c: &[f64]) -> (Vec<f64>, Vec<f64>) {
        let phi = &c[..self.p];
        let theta = &c[self.p..self.p + self.q];
        let s_phi = if self.sp > 0 { c[self.p + self.q] } else { 0.0 };
        let s_theta = if self.sq > 0 {
            c[self.p + self.q + self.sp]
        } else {
            0.0
        };
        let mut ar = vec![0.0; self.p + self.s * self.sp + 1];
        for (i, &v) in phi.iter().enumerate() {
            ar[i + 1] += v;
        }
        if self.sp > 0 {
            ar[self.s] += s_phi;
            for (i, &v) in phi.iter().enumerate() {
                ar[self.s + i + 1] -= v * s_phi;
            }
        }
        let mut ma = vec![0.0; self.q + self.s * self.sq + 1];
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

    fn residuals(&self, w: &[f64], c: &[f64], start: usize) -> Vec<f64> {
        let (ar, ma) = self.polys(c);
        let mut e = vec![0.0; w.len()];
        for t in start..w.len() {
            let mut v = w[t];
            for i in 1..ar.len() {
                v -= ar[i] * w[t - i];
            }
            for j in 1..ma.len() {
                if t < j {
                    break;
                }
                v -= ma[j] * e[t - j];
            }
            e[t] = v;
        }
        e[start..].to_vec()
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
    for &v in &c[sp.p + sp.q..] {
        if v.abs() >= 0.99 {
            return false;
        }
    }
    true
}

pub fn arima(y: &[f64], s: usize, h: usize) -> Result<ArimaFit, &'static str> {
    if y.len() < 3 * s + 10 {
        return Err("insufficient days for ARIMA");
    }
    let lags = ((y.len() as f64).cbrt() as usize).min(7);
    let (adf_stat, _) = adf(y, lags, true);
    let d = if adf_stat > -2.86 { 1 } else { 0 };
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
    let mut specs = Vec::new();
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
    let mut tried = 0usize;
    for sp in specs {
        let k = sp.p + sp.q + sp.sp + sp.sq;
        let css = |c: &[f64]| -> f64 {
            if !admissible(c, sp) {
                return f64::INFINITY;
            }
            sp.residuals(&w, c, start)
                .into_iter()
                .map(|e| e * e)
                .sum()
        };
        let mut coef = vec![0.0; k];
        let mut ss = css(&coef);
        if k > 0 {
            coef.fill(0.1);
            (coef, ss) = minimize(css, &coef, 0.2, 300 * k);
        }
        if ss.is_infinite() || ss.is_nan() {
            continue;
        }
        tried += 1;
        let n = (w.len() - start) as f64;
        let sigma2 = (ss / n).max(1e-18);
        let params = k + 1 + usize::from(d == 0);
        let aic = n * sigma2.ln() + 2.0 * params as f64;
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
        format!("SARIMA({},{},{})({},0,{})", sp.p, d, sp.q, sp.sp, sp.sq)
            + &format!("{s}")
    };
    best.coef = best_coef.iter().map(|&c| round_to(c, 4)).collect();
    let resid = sp.residuals(&w, &best_coef, start);
    let (_, lp) = ljung_box(&resid, 14, best_coef.len());
    best.ljung_p = round_to(lp, 4);

    let (ar, ma) = sp.polys(&best_coef);
    let mut full = vec![0.0; w.len() + h];
    full[..w.len()].copy_from_slice(&w);
    let mut e = vec![0.0; w.len() + h];
    e[start..w.len()].copy_from_slice(&resid);
    for t in w.len()..(w.len() + h) {
        let mut v = 0.0;
        for i in 1..ar.len() {
            v += ar[i] * full[t - i];
        }
        for j in 1..ma.len() {
            v += ma[j] * e[t - j];
        }
        full[t] = v;
    }
    let mut last = *y.last().unwrap_or(&0.0);
    for &fv in &full[w.len()..] {
        let v = if d == 1 {
            last += fv;
            last
        } else {
            fv + mu
        };
        best.forecast.push(v);
    }

    let ar_full = if d == 1 {
        let mut b = vec![0.0; ar.len() + 1];
        for i in 1..=ar.len() {
            let ai = if i < ar.len() { ar[i] } else { 0.0 };
            let prev = if i - 1 > 0 { ar[i - 1] } else { -1.0 };
            b[i] = ai - prev;
        }
        b
    } else {
        ar
    };
    let mut psi = vec![0.0; h];
    if h > 0 {
        psi[0] = 1.0;
        for j in 1..h {
            let mut v = if j < ma.len() { ma[j] } else { 0.0 };
            for i in 1..ar_full.len() {
                if i > j {
                    break;
                }
                v += ar_full[i] * psi[j - i];
            }
            psi[j] = v;
        }
    }
    let mut var_sum = 0.0;
    let mut cum = 0.0;
    for &pv in &psi {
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
        let g = arima_with(y, self.s, h, self.d, self.adf, Some(sp))?;
        Ok(g.forecast)
    }
}

pub fn seasonal_naive(y: &[f64], s: usize, h: usize) -> Vec<f64> {
    let mut out = Vec::with_capacity(h);
    let m = mean(y);
    for i in 0..h {
        if s == 0 || y.len() + (i % s) < s {
            out.push(m);
        } else {
            let k = y.len() - s + (i % s);
            out.push(y[k]);
        }
    }
    out
}

pub fn skill(actual: &[f64], forecast: &[f64], naive: &[f64]) -> (f64, f64, f64) {
    let mut mae = 0.0;
    let mut mae_n = 0.0;
    let n = actual.len().min(forecast.len()).min(naive.len());
    if n == 0 {
        return (0.0, 0.0, 0.0);
    }
    for i in 0..n {
        mae += (actual[i] - forecast[i]).abs();
        mae_n += (actual[i] - naive[i]).abs();
    }
    mae /= n as f64;
    mae_n /= n as f64;
    let sk = if mae_n > 0.0 { 1.0 - mae / mae_n } else { 0.0 };
    (round_to(sk, 3), round_to(mae, 2), round_to(mae_n, 2))
}
