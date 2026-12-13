use serde::Serialize;

use super::arima::chi_sq_sf;
use super::base::{mean, minimize, ols, round_to, std_dev, sum, var};

#[derive(Clone, Copy, Debug)]
pub struct Obs {
    pub day: i32,
    pub value: f64,
}

pub fn returns(obs: &[Obs], max_gap: i32) -> (Vec<f64>, Vec<f64>) {
    let mut r = Vec::new();
    let mut gaps = Vec::new();
    for i in 1..obs.len() {
        let g = obs[i].day - obs[i - 1].day;
        if g <= 0 || g > max_gap || obs[i].value <= 0.0 || obs[i - 1].value <= 0.0 {
            continue;
        }
        r.push((obs[i].value / obs[i - 1].value).ln() / (g as f64).sqrt());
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

#[inline]
fn sigmoid(x: f64) -> f64 {
    1.0 / (1.0 + (-x).exp())
}

fn garch_ll(name: &str, r: &[f64], x: &[f64], v0: f64) -> (f64, GarchModel) {
    let mut m = GarchModel {
        name: name.to_string(),
        ..Default::default()
    };
    let mut h = v0;
    let mut logh = v0.ln();
    match name {
        "GARCH(1,1)" => {
            let pi = sigmoid(x[1]);
            let sh = sigmoid(x[2]);
            m.omega = x[0].exp();
            m.alpha = pi * sh;
            m.beta = pi * (1.0 - sh);
            m.pers = pi;
        }
        "GJR-GARCH(1,1)" => {
            let pi = sigmoid(x[1]);
            let ea = x[2].exp();
            let eg = x[3].exp();
            let s = ea + eg + 1.0;
            m.omega = x[0].exp();
            m.alpha = pi * ea / s;
            m.gamma = 2.0 * pi * eg / s;
            m.beta = pi / s;
            m.pers = pi;
        }
        "EGARCH(1,1)" => {
            m.omega = x[0];
            m.alpha = x[1];
            m.gamma = x[2];
            m.beta = x[3].tanh();
            m.pers = m.beta.abs();
        }
        _ => {}
    }

    let mut ll = 0.0;
    for &rt in r {
        if name == "EGARCH(1,1)" {
            h = logh.exp();
        }
        if h <= 1e-300 || h.is_nan() || h.is_infinite() {
            return (f64::NEG_INFINITY, m);
        }
        ll += -0.5 * ((2.0 * std::f64::consts::PI * h).ln() + rt * rt / h);
        match name {
            "GARCH(1,1)" => {
                h = m.omega + m.alpha * rt * rt + m.beta * h;
            }
            "GJR-GARCH(1,1)" => {
                let neg = if rt < 0.0 { 1.0 } else { 0.0 };
                h = m.omega + (m.alpha + m.gamma * neg) * rt * rt + m.beta * h;
            }
            "EGARCH(1,1)" => {
                let z = rt / h.sqrt();
                logh = m.omega
                    + m.alpha * (z.abs() - (2.0 / std::f64::consts::PI).sqrt())
                    + m.gamma * z
                    + m.beta * logh;
                h = logh.exp();
            }
            _ => {}
        }
    }
    m.var1 = h;
    m.lr_var = if name == "EGARCH(1,1)" {
        (m.omega / (1.0 - m.beta)).exp()
    } else {
        m.omega / (1.0 - m.pers).max(1e-9)
    };
    (ll, m)
}

fn arch_lm(x: &[f64], lags: usize) -> f64 {
    if x.len() < lags + 10 {
        return 1.0;
    }
    let sq: Vec<f64> = x.iter().map(|&v| v * v).collect();
    let mut rows = Vec::with_capacity(sq.len() - lags);
    let mut y = Vec::with_capacity(sq.len() - lags);
    for t in lags..sq.len() {
        let mut row = Vec::with_capacity(lags + 1);
        row.push(1.0);
        for i in 1..=lags {
            row.push(sq[t - i]);
        }
        rows.push(row);
        y.push(sq[t]);
    }
    let Some((_, resid, _)) = ols(&rows, &y) else {
        return 1.0;
    };
    let my = mean(&y);
    let mut ssr = 0.0;
    let mut sst = 0.0;
    for i in 0..y.len() {
        ssr += resid[i] * resid[i];
        sst += (y[i] - my) * (y[i] - my);
    }
    if sst == 0.0 {
        return 1.0;
    }
    let r2 = 1.0 - ssr / sst;
    round_to(chi_sq_sf((y.len() as f64) * r2, lags), 4)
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
    fit.arch_lm_p = arch_lm(&x, 5);
    fit.clustering = fit.arch_lm_p < 0.05;

    let starts = [
        ("GARCH(1,1)", vec![(v0 * 0.1).ln(), 2.0, 0.5 - 2.0]),
        ("GJR-GARCH(1,1)", vec![(v0 * 0.1).ln(), 2.0, -1.0, -2.0]),
        (
            "EGARCH(1,1)",
            vec![v0.ln() * 0.1, 0.1, 0.0, 0.9f64.atanh()],
        ),
    ];

    let mut best_idx: Option<usize> = None;
    for (name, st) in starts {
        let nll = |p: &[f64]| -> f64 {
            let (ll, _) = garch_ll(name, &x, p, v0);
            -ll
        };
        let (p, v) = minimize(nll, &st, 0.5, 1500);
        if v.is_infinite() || v.is_nan() {
            continue;
        }
        let (ll, mut mod_fit) = garch_ll(name, &x, &p, v0);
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

    let Some(bi) = best_idx else {
        return fit;
    };
    let b = fit.models[bi].clone();
    fit.best = b.clone();
    fit.daily_vol = round_to(b.var1.max(0.0).sqrt(), 6);
    fit.long_vol = round_to(b.lr_var.max(0.0).sqrt(), 6);
    fit.annual_vol = round_to((b.var1 * 365.0).max(0.0).sqrt(), 4);
    fit.persist = round_to(b.pers, 4);
    if b.pers > 0.0 && b.pers < 1.0 {
        fit.half_life = round_to(0.5f64.ln() / b.pers.ln(), 2);
    }
    let mut v30 = 0.0;
    for k in 0..30 {
        v30 += b.lr_var + b.pers.powi(k) * (b.var1 - b.lr_var);
    }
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
    for i in 1..obs.len() {
        let g = obs[i].day - obs[i - 1].day;
        if g <= 0 || obs[i].value <= 0.0 || obs[i - 1].value <= 0.0 {
            continue;
        }
        f.max_gap_day = f.max_gap_day.max(g);
        r.push((obs[i].value / obs[i - 1].value).ln());
        dt.push(g as f64 / 365.0);
    }
    if r.len() < 2 {
        return f;
    }
    let cap_t = sum(&dt);
    let m = sum(&r) / cap_t;
    let mut s2 = 0.0;
    for i in 0..r.len() {
        let e = r[i] - m * dt[i];
        s2 += e * e / dt[i];
    }
    s2 /= r.len() as f64;
    let sigma = s2.sqrt();
    let mu = m + s2 / 2.0;
    let last = obs.last().map(|o| o.value).unwrap_or(0.0);
    let h = 30.0 / 365.0;
    f.sigma = round_to(sigma, 4);
    f.log_drift = round_to(m, 4);
    f.ito_term = round_to(s2 / 2.0, 6);
    f.mu = round_to(mu, 4);
    f.mu_se = round_to(sigma / cap_t.sqrt(), 4);
    f.years = round_to(cap_t, 3);
    f.last = last;
    f.median30 = round_to(last * (m * h).exp(), 2);
    f.mean30 = round_to(last * (mu * h).exp(), 2);
    f.low30 = round_to(last * (m * h - 1.6449 * sigma * h.sqrt()).exp(), 2);
    f.high30 = round_to(last * (m * h + 1.6449 * sigma * h.sqrt()).exp(), 2);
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
    let mut rows = Vec::new();
    let mut y = Vec::new();
    for t in 1..x.len() {
        rows.push(vec![1.0, x[t - 1]]);
        y.push(x[t]);
    }
    let mut f = OuFit::default();
    if y.len() < 5 {
        return f;
    }
    let Some((beta, resid, _)) = ols(&rows, &y) else {
        return f;
    };
    let (a, b) = (beta[0], beta[1]);
    f.phi = round_to(b, 4);
    f.resid_sd = std_dev(&resid);
    f.last = *x.last().unwrap_or(&0.0);
    if b > 0.0 && b < 1.0 {
        f.reverts = true;
        f.theta = -b.ln();
        f.mu = a / (1.0 - b);
        f.sigma = f.resid_sd * (2.0 * f.theta / (1.0 - b * b)).sqrt();
        f.half_life = std::f64::consts::LN_2 / f.theta;
        f.expected = f.mu + (f.last - f.mu) * b.powi(7);
    } else {
        f.mu = mean(x);
        f.expected = f.mu;
        if b <= 0.0 {
            f.half_life = 0.0;
        }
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
