use std::f64::consts::{LN_2, PI};

use serde::Serialize;

use super::arima::chi_sq_sf;
use super::base::{flat_inverse_into, mean, minimize, round_to, std_dev, sum, var};

#[derive(Clone, Copy, Debug)]
pub struct Obs {
    pub day: i32,
    pub value: f64,
}

pub fn returns(obs: &[Obs], max_gap: i32) -> (Vec<f64>, Vec<f64>) {
    let mut r = Vec::new();
    let mut gaps = Vec::new();
    for w in obs.windows(2) {
        let g = w[1].day - w[0].day;
        if g <= 0 || g > max_gap || w[1].value <= 0.0 || w[0].value <= 0.0 {
            continue;
        }
        r.push((w[1].value / w[0].value).ln() / (g as f64).sqrt());
        gaps.push(g as f64);
    }
    (r, gaps)
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GarchModel {
    pub name: String,
    pub log_lik: f64,
    pub aic: f64,
    pub omega: f64,
    pub alpha: f64,
    pub beta: f64,
    pub gamma: f64,
    #[serde(skip)]
    pub var1: f64,
    #[serde(skip)]
    pub lr_var: f64,
    #[serde(skip)]
    pub pers: f64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GarchFit {
    pub best: GarchModel,
    pub models: Vec<GarchModel>,
    pub n: usize,
    pub daily_vol: f64,
    pub long_vol: f64,
    pub annual_vol: f64,
    pub persist: f64,
    pub half_life: f64,
    pub vol30: f64,
    pub leverage: bool,
    pub sample_vol: f64,
    pub kurtosis: f64,
    pub arch_lm_p: f64,
    pub clustering: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GarchKind {
    Standard,
    Gjr,
    Egarch,
}

impl GarchKind {
    fn name(self) -> &'static str {
        match self {
            Self::Standard => "GARCH(1,1)",
            Self::Gjr => "GJR-GARCH(1,1)",
            Self::Egarch => "EGARCH(1,1)",
        }
    }
}

#[inline]
fn sigmoid(x: f64) -> f64 {
    1.0 / (1.0 + (-x).exp())
}

fn garch_ll(kind: GarchKind, r: &[f64], x: &[f64], v0: f64) -> (f64, GarchModel) {
    let mut m = GarchModel {
        name: kind.name().to_string(),
        ..Default::default()
    };
    let mut h = v0;
    let mut logh = v0.ln();
    match kind {
        GarchKind::Standard => {
            let (pi, sh) = (sigmoid(x[1]), sigmoid(x[2]));
            m.omega = x[0].exp();
            m.alpha = pi * sh;
            m.beta = pi * (1.0 - sh);
            m.pers = pi;
        }
        GarchKind::Gjr => {
            let (pi, ea, eg) = (sigmoid(x[1]), x[2].exp(), x[3].exp());
            let inv_s = 1.0 / (ea + eg + 1.0);
            m.omega = x[0].exp();
            m.alpha = pi * ea * inv_s;
            m.gamma = 2.0 * pi * eg * inv_s;
            m.beta = pi * inv_s;
            m.pers = pi;
        }
        GarchKind::Egarch => {
            m.omega = x[0];
            m.alpha = x[1];
            m.gamma = x[2];
            m.beta = x[3].tanh();
            m.pers = m.beta.abs();
        }
    }

    let mut ll = 0.0;
    let sqrt_2_pi = (2.0 / PI).sqrt();
    match kind {
        GarchKind::Standard => {
            for &rt in r {
                if h <= 1e-300 || !h.is_finite() {
                    return (f64::NEG_INFINITY, m);
                }
                let r2 = rt * rt;
                ll += -0.5 * ((2.0 * PI * h).ln() + r2 / h);
                h = m.omega + m.alpha * r2 + m.beta * h;
            }
        }
        GarchKind::Gjr => {
            for &rt in r {
                if h <= 1e-300 || !h.is_finite() {
                    return (f64::NEG_INFINITY, m);
                }
                let r2 = rt * rt;
                ll += -0.5 * ((2.0 * PI * h).ln() + r2 / h);
                let c = if rt < 0.0 { m.alpha + m.gamma } else { m.alpha };
                h = m.omega + c * r2 + m.beta * h;
            }
        }
        GarchKind::Egarch => {
            for &rt in r {
                h = logh.exp();
                if h <= 1e-300 || !h.is_finite() {
                    return (f64::NEG_INFINITY, m);
                }
                ll += -0.5 * ((2.0 * PI * h).ln() + rt * rt / h);
                let z = rt / h.sqrt();
                logh = m.omega + m.alpha * (z.abs() - sqrt_2_pi) + m.gamma * z + m.beta * logh;
                h = logh.exp();
            }
        }
    }
    m.var1 = h;
    m.lr_var = if kind == GarchKind::Egarch {
        (m.omega / (1.0 - m.beta)).exp()
    } else {
        m.omega / (1.0 - m.pers).max(1e-9)
    };
    (ll, m)
}

fn arch_lm(x: &[f64]) -> f64 {
    const LAGS: usize = 5;
    const K: usize = LAGS + 1;
    if x.len() < LAGS + 10 {
        return 1.0;
    }
    let sq: Vec<f64> = x.iter().map(|&v| v * v).collect();
    let mut xtx = [0.0; K * K];
    let mut xty = [0.0; K];
    let rows = sq.len() - LAGS;
    let mut sum_y = 0.0;
    for t in LAGS..sq.len() {
        let row = [
            1.0,
            sq[t - 1],
            sq[t - 2],
            sq[t - 3],
            sq[t - 4],
            sq[t - 5],
        ];
        let yt = sq[t];
        sum_y += yt;
        for a in 0..K {
            xty[a] += row[a] * yt;
            for b in 0..K {
                xtx[a * K + b] += row[a] * row[b];
            }
        }
    }
    let (mut inv, mut aug) = ([0.0; K * K], [0.0; 2 * K * K]);
    if !flat_inverse_into(&xtx, K, &mut inv, &mut aug) {
        return 1.0;
    }
    let beta: [f64; K] = std::array::from_fn(|a| {
        inv[a * K..(a + 1) * K]
            .iter()
            .zip(&xty)
            .map(|(&u, &v)| u * v)
            .sum()
    });
    let my = sum_y / rows as f64;
    let (mut ssr, mut sst) = (0.0, 0.0);
    for t in LAGS..sq.len() {
        let pred = beta[0]
            + beta[1] * sq[t - 1]
            + beta[2] * sq[t - 2]
            + beta[3] * sq[t - 3]
            + beta[4] * sq[t - 4]
            + beta[5] * sq[t - 5];
        let r = sq[t] - pred;
        let d = sq[t] - my;
        ssr += r * r;
        sst += d * d;
    }
    if sst == 0.0 {
        return 1.0;
    }
    round_to(chi_sq_sf(rows as f64 * (1.0 - ssr / sst), LAGS), 4)
}

pub fn garch(r: &[f64]) -> GarchFit {
    let m = mean(r);
    let x: Vec<f64> = r.iter().map(|&v| v - m).collect();
    let v0 = var(&x);
    let mut fit = GarchFit {
        n: x.len(),
        sample_vol: v0.sqrt(),
        ..Default::default()
    };
    if v0 == 0.0 || x.is_empty() {
        return fit;
    }
    let m4: f64 = x.iter().map(|&v| v * v * v * v).sum();
    fit.kurtosis = round_to(m4 / x.len() as f64 / (v0 * v0) - 3.0, 3);
    fit.arch_lm_p = arch_lm(&x);
    fit.clustering = fit.arch_lm_p < 0.05;

    let starts: [(GarchKind, &[f64]); 3] = [
        (GarchKind::Standard, &[(v0 * 0.1).ln(), 2.0, -1.5]),
        (GarchKind::Gjr, &[(v0 * 0.1).ln(), 2.0, -1.0, -2.0]),
        (GarchKind::Egarch, &[v0.ln() * 0.1, 0.1, 0.0, 0.9f64.atanh()]),
    ];

    let mut best_idx: Option<usize> = None;
    for (kind, st) in starts {
        let (p, v) = minimize(|p| -garch_ll(kind, &x, p, v0).0, st, 0.5, 1500);
        if !v.is_finite() {
            continue;
        }
        let (ll, mut mod_fit) = garch_ll(kind, &x, &p, v0);
        mod_fit.log_lik = round_to(ll, 3);
        mod_fit.aic = round_to(2.0 * p.len() as f64 - 2.0 * ll, 3);
        mod_fit.omega = round_to(mod_fit.omega, 10);
        mod_fit.alpha = round_to(mod_fit.alpha, 4);
        mod_fit.beta = round_to(mod_fit.beta, 4);
        mod_fit.gamma = round_to(mod_fit.gamma, 4);
        let idx = fit.models.len();
        fit.models.push(mod_fit);
        if best_idx.is_none_or(|bi| fit.models[idx].aic < fit.models[bi].aic) {
            best_idx = Some(idx);
        }
    }

    let Some(bi) = best_idx else { return fit };
    let b = fit.models[bi].clone();
    fit.best = b.clone();
    fit.daily_vol = round_to(b.var1.max(0.0).sqrt(), 6);
    fit.long_vol = round_to(b.lr_var.max(0.0).sqrt(), 6);
    fit.annual_vol = round_to((b.var1 * 365.0).max(0.0).sqrt(), 4);
    fit.persist = round_to(b.pers, 4);
    if b.pers > 0.0 && b.pers < 1.0 {
        fit.half_life = round_to(0.5f64.ln() / b.pers.ln(), 2);
    }
    let v30: f64 = (0..30)
        .map(|k| b.lr_var + b.pers.powi(k) * (b.var1 - b.lr_var))
        .sum();
    fit.vol30 = round_to(v30.max(0.0).sqrt(), 6);
    fit.leverage = (b.name == "GJR-GARCH(1,1)" && b.gamma > 0.02)
        || (b.name == "EGARCH(1,1)" && b.gamma < -0.02);
    fit.sample_vol = round_to(fit.sample_vol, 6);
    fit
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GbmFit {
    pub mu: f64,
    pub log_drift: f64,
    pub ito_term: f64,
    pub sigma: f64,
    pub mu_se: f64,
    pub years: f64,
    pub n: usize,
    pub last: f64,
    pub median30: f64,
    pub mean30: f64,
    pub low30: f64,
    pub high30: f64,
    pub distinct: bool,
    pub max_gap_day: i32,
}

pub fn fit_gbm(obs: &[Obs]) -> GbmFit {
    let mut r = Vec::new();
    let mut dt = Vec::new();
    let mut f = GbmFit {
        n: obs.len(),
        ..Default::default()
    };
    for w in obs.windows(2) {
        let g = w[1].day - w[0].day;
        if g <= 0 || w[1].value <= 0.0 || w[0].value <= 0.0 {
            continue;
        }
        f.max_gap_day = f.max_gap_day.max(g);
        r.push((w[1].value / w[0].value).ln());
        dt.push(g as f64 / 365.0);
    }
    if r.len() < 2 {
        return f;
    }
    let cap_t = sum(&dt);
    let m = sum(&r) / cap_t;
    let mut s2 = 0.0;
    for (&ri, &dti) in r.iter().zip(&dt) {
        let e = ri - m * dti;
        s2 += e * e / dti;
    }
    s2 /= r.len() as f64;
    let sigma = s2.sqrt();
    let mu = m + s2 * 0.5;
    let last = obs.last().map_or(0.0, |o| o.value);
    let h = 30.0 / 365.0;
    let mh = m * h;
    let sh = 1.6449 * sigma * h.sqrt();
    f.sigma = round_to(sigma, 4);
    f.log_drift = round_to(m, 4);
    f.ito_term = round_to(s2 * 0.5, 6);
    f.mu = round_to(mu, 4);
    f.mu_se = round_to(sigma / cap_t.sqrt(), 4);
    f.years = round_to(cap_t, 3);
    f.last = last;
    f.median30 = round_to(last * mh.exp(), 2);
    f.mean30 = round_to(last * (mu * h).exp(), 2);
    f.low30 = round_to(last * (mh - sh).exp(), 2);
    f.high30 = round_to(last * (mh + sh).exp(), 2);
    f.distinct = mu.abs() > 2.0 * (sigma / cap_t.sqrt());
    f
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OuFit {
    pub theta: f64,
    pub mu: f64,
    pub sigma: f64,
    pub half_life: f64,
    pub phi: f64,
    pub reverts: bool,
    pub resid_sd: f64,
    pub last: f64,
    pub expected: f64,
}

pub fn fit_ou(x: &[f64]) -> OuFit {
    let mut f = OuFit::default();
    if x.len() < 6 {
        return f;
    }
    let n = x.len() - 1;
    let (mx, my) = (mean(&x[..n]), mean(&x[1..]));
    let (mut sxx, mut sxy) = (0.0, 0.0);
    for w in x.windows(2) {
        let dx = w[0] - mx;
        sxx += dx * dx;
        sxy += dx * (w[1] - my);
    }
    if sxx.abs() < 1e-12 {
        return f;
    }
    let b = sxy / sxx;
    let a = my - b * mx;
    f.phi = round_to(b, 4);
    let resid: Vec<f64> = x.windows(2).map(|w| w[1] - (a + b * w[0])).collect();
    f.resid_sd = std_dev(&resid);
    f.last = *x.last().unwrap_or(&0.0);
    if b > 0.0 && b < 1.0 {
        f.reverts = true;
        f.theta = -b.ln();
        f.mu = a / (1.0 - b);
        f.sigma = f.resid_sd * (2.0 * f.theta / (1.0 - b * b)).sqrt();
        f.half_life = LN_2 / f.theta;
        f.expected = f.mu + (f.last - f.mu) * b.powi(7);
    } else {
        f.mu = mean(x);
        f.expected = f.mu;
    }
    f.theta = round_to(f.theta, 4);
    f.mu = round_to(f.mu, 2);
    f.sigma = round_to(f.sigma, 2);
    f.half_life = round_to(f.half_life, 2);
    f.resid_sd = round_to(f.resid_sd, 2);
    f.last = round_to(f.last, 2);
    f.expected = round_to(f.expected, 2);
    f
}
