use serde::Serialize;

use super::base::{lgamma, mat_mul, mean, minimize, quantile, round_to, std_dev, transpose};
use crate::algorithms::rng::Rng;

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KalmanFit {
    pub level: f64,
    pub slope: f64,
    pub slope_se: f64,
    pub signal: f64,
    pub next: f64,
    pub next_se: f64,
    pub sum: f64,
    pub sum_se: f64,
    pub h: usize,
    pub log_lik: f64,
    pub path: Vec<f64>,
}

#[derive(Clone, Copy, Default)]
struct KalmanState {
    a: [f64; 2],
    p: [[f64; 2]; 2],
}

fn kalman_run(
    y: &[f64],
    r: f64,
    ql: f64,
    qs: f64,
    trend: bool,
    keep: bool,
) -> (f64, KalmanState, Vec<f64>) {
    let Some(first) = y.iter().position(|v| !v.is_nan()) else {
        return (f64::NEG_INFINITY, KalmanState::default(), Vec::new());
    };
    let big = 1e4;
    let mut st = KalmanState {
        a: [y[first], 0.0],
        p: [[big, 0.0], [0.0, if trend { big } else { 0.0 }]],
    };
    let mut ll = 0.0;
    let mut path = Vec::new();
    let mut seen = 0usize;
    for (idx, &v) in y.iter().enumerate().skip(first) {
        if idx > first {
            let a0 = st.a[0] + st.a[1];
            let a1 = st.a[1];
            let p00 = st.p[0][0] + st.p[0][1] + st.p[1][0] + st.p[1][1] + ql;
            let p01 = st.p[0][1] + st.p[1][1];
            let p11 = st.p[1][1] + if trend { qs } else { 0.0 };
            st.a = [a0, a1];
            st.p = [[p00, p01], [p01, p11]];
        }
        if !v.is_nan() {
            let e = v - st.a[0];
            let f = (st.p[0][0] + r).max(1e-18);
            let k0 = st.p[0][0] / f;
            let k1 = st.p[1][0] / f;
            if seen >= 2 || (!trend && seen >= 1) {
                ll += -0.5 * ((2.0 * std::f64::consts::PI * f).ln() + e * e / f);
            }
            seen += 1;
            st.a[0] += k0 * e;
            st.a[1] += k1 * e;
            let p00 = st.p[0][0];
            let p01 = st.p[0][1];
            let p11 = st.p[1][1];
            st.p = [
                [p00 - k0 * p00, p01 - k0 * p01],
                [p01 - k0 * p01, p11 - k1 * p01],
            ];
        }
        if keep {
            path.push(st.a[0]);
        }
    }
    (ll, st, path)
}

pub fn kalman(y: &[f64], h: usize, trend: bool) -> KalmanFit {
    let obs: Vec<f64> = y.iter().copied().filter(|v| !v.is_nan()).collect();
    let mut scale = std_dev(&obs);
    if scale == 0.0 {
        scale = mean(&obs).abs().max(1.0);
    }
    let z: Vec<f64> = y.iter().map(|&v| v / scale).collect();
    let nll = |p: &[f64]| -> f64 {
        let qs = if trend { p[2].exp() } else { 0.0 };
        let (ll, _, _) = kalman_run(&z, p[0].exp(), p[1].exp(), qs, trend, false);
        -ll
    };
    let start = if trend {
        vec![0.5f64.ln(), 0.05f64.ln(), 1e-4f64.ln()]
    } else {
        vec![0.5f64.ln(), 0.05f64.ln()]
    };
    let (best, _) = minimize(nll, &start, 1.0, 400);
    let r = best[0].exp();
    let ql = best[1].exp();
    let qs = if trend { best[2].exp() } else { 0.0 };
    let (ll, st, path) = kalman_run(&z, r, ql, qs, trend, true);

    let mut l = st.a[0];
    let b = st.a[1];
    let mut p_mat = vec![
        vec![st.p[0][0], st.p[0][1], 0.0],
        vec![st.p[1][0], st.p[1][1], 0.0],
        vec![0.0, 0.0, 0.0],
    ];
    let t_mat = vec![
        vec![1.0, 1.0, 0.0],
        vec![0.0, 1.0, 0.0],
        vec![1.0, 1.0, 1.0],
    ];
    let t_tr = transpose(&t_mat);
    let q_mat = [
        [ql, 0.0, ql],
        [0.0, qs, 0.0],
        [ql, 0.0, ql],
    ];

    let mut cum = 0.0;
    let mut next = l * scale;
    let mut next_se = 0.0;
    for step in 1..=h {
        l += b;
        cum += l;
        p_mat = mat_mul(&mat_mul(&t_mat, &p_mat), &t_tr);
        for i in 0..3 {
            for j in 0..3 {
                p_mat[i][j] += q_mat[i][j];
            }
        }
        if step == 1 {
            next = l * scale;
            next_se = (p_mat[0][0] + r).max(0.0).sqrt() * scale;
        }
    }

    let tail_start = path.len().saturating_sub(60);
    KalmanFit {
        level: round_to(st.a[0] * scale, 2),
        slope: round_to(st.a[1] * scale, 4),
        slope_se: round_to(st.p[1][1].max(0.0).sqrt() * scale, 4),
        signal: round_to(ql / r, 4),
        next: round_to(next, 2),
        next_se: round_to(next_se, 2),
        sum: round_to(cum * scale, 2),
        sum_se: round_to((p_mat[2][2] + h as f64 * r).max(0.0).sqrt() * scale, 2),
        h,
        log_lik: round_to(ll, 3),
        path: path[tail_start..]
            .iter()
            .map(|&v| round_to(v * scale, 2))
            .collect(),
    }
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParticleFit {
    pub rate: f64,
    pub low: f64,
    pub high: f64,
    pub before: f64,
    pub rising_p: f64,
    pub q: f64,
    pub particles: usize,
    pub log_lik: f64,
    pub path: Vec<f64>,
}

fn particle_run(
    counts: &[f64],
    q: f64,
    n: usize,
    seed: u64,
    keep: bool,
) -> (f64, Vec<f64>, Vec<f64>, f64) {
    let mut rng = Rng::new(seed);
    let m = mean(counts).max(0.05).ln();
    let mut x = vec![0.0; n];
    for xi in &mut x {
        *xi = m + rng.norm_float64();
    }
    let mut w = vec![0.0; n];
    let mut next = vec![0.0; n];
    let sd = q.sqrt();
    let mut ll = 0.0;
    let mut path = Vec::new();
    let mut before = 0.0;
    let mark_idx = counts.len().saturating_sub(15);

    for (t, &c) in counts.iter().enumerate() {
        if t > 0 {
            for xi in &mut x {
                *xi += sd * rng.norm_float64();
            }
        }
        let mut max_w = f64::NEG_INFINITY;
        let lg = lgamma(c + 1.0);
        for (i, &xi) in x.iter().enumerate() {
            w[i] = c * xi - xi.exp() - lg;
            if w[i] > max_w {
                max_w = w[i];
            }
        }
        let mut s = 0.0;
        for wi in &mut w {
            *wi = (*wi - max_w).exp();
            s += *wi;
        }
        ll += max_w + (s / n as f64).ln();

        let mut u = rng.float64() / n as f64;
        let mut j = 0usize;
        let mut acc = w[0] / s;
        for ni in &mut next {
            while u > acc && j + 1 < n {
                j += 1;
                acc += w[j] / s;
            }
            *ni = x[j];
            u += 1.0 / n as f64;
        }
        x.copy_from_slice(&next);

        if keep {
            let mean_rate: f64 = x.iter().map(|&xi| xi.exp()).sum::<f64>() / n as f64;
            path.push(mean_rate);
            if t == mark_idx {
                before = mean_rate;
            }
        }
    }
    (ll, x, path, before)
}

pub fn particle(counts: &[f64], seed: u64) -> ParticleFit {
    const N: usize = 1000;
    let mut best = f64::NEG_INFINITY;
    let mut best_q = 0.01;
    for &q in &[0.002, 0.005, 0.01, 0.02, 0.05, 0.1, 0.2] {
        let (ll, _, _, _) = particle_run(counts, q, N, seed, false);
        if ll > best {
            best = ll;
            best_q = q;
        }
    }
    let (ll, x, path, before) = particle_run(counts, best_q, N, seed, true);
    let mut rates = Vec::with_capacity(N);
    let mut above = 0usize;
    for xi in x {
        let r = xi.exp();
        if r > before {
            above += 1;
        }
        rates.push(r);
    }
    let tail_start = path.len().saturating_sub(60);
    ParticleFit {
        rate: round_to(mean(&rates), 3),
        low: round_to(quantile(&rates, 0.05), 3),
        high: round_to(quantile(&rates, 0.95), 3),
        before: round_to(before, 3),
        rising_p: round_to(above as f64 / N as f64, 3),
        q: best_q,
        particles: N,
        log_lik: round_to(ll, 2),
        path: path[tail_start..]
            .iter()
            .map(|&v| round_to(v, 3))
            .collect(),
    }
}
