use std::f64::consts::PI;

use serde::Serialize;

use super::base::{lgamma, mean, minimize, quantile, round_to, std_dev};
use crate::algorithms::rng::Rng;

#[derive(Clone, Copy, Debug, Default)]
struct KalmanState {
    a: [f64; 2],
    p: [[f64; 2]; 2],
}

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
    const BIG: f64 = 1e4;
    let mut st = KalmanState {
        a: [y[first], 0.0],
        p: [[BIG, 0.0], [0.0, if trend { BIG } else { 0.0 }]],
    };
    let (mut ll, mut seen) = (0.0, 0usize);
    let mut path = if keep {
        Vec::with_capacity(y.len() - first)
    } else {
        Vec::new()
    };
    let dqs = if trend { qs } else { 0.0 };
    for (idx, &v) in y.iter().enumerate().skip(first) {
        if idx > first {
            st.a[0] += st.a[1];
            let p00 = st.p[0][0] + st.p[0][1] + st.p[1][0] + st.p[1][1] + ql;
            let p01 = st.p[0][1] + st.p[1][1];
            let p11 = st.p[1][1] + dqs;
            st.p = [[p00, p01], [p01, p11]];
        }
        if !v.is_nan() {
            let e = v - st.a[0];
            let f = (st.p[0][0] + r).max(1e-18);
            let k0 = st.p[0][0] / f;
            let k1 = st.p[1][0] / f;
            if seen >= 2 || (!trend && seen >= 1) {
                ll += -0.5 * ((2.0 * PI * f).ln() + e * e / f);
            }
            seen += 1;
            st.a[0] += k0 * e;
            st.a[1] += k1 * e;
            let (p00, p01, p11) = (st.p[0][0], st.p[0][1], st.p[1][1]);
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

#[inline]
fn mat3_mul(a: &[[f64; 3]; 3], b: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut out = [[0.0; 3]; 3];
    for i in 0..3 {
        for p in 0..3 {
            let aip = a[i][p];
            if aip == 0.0 {
                continue;
            }
            for j in 0..3 {
                out[i][j] += aip * b[p][j];
            }
        }
    }
    out
}

pub fn kalman(y: &[f64], h: usize, trend: bool) -> KalmanFit {
    let obs: Vec<f64> = y.iter().copied().filter(|v| !v.is_nan()).collect();
    let mut scale = std_dev(&obs);
    if scale == 0.0 {
        scale = mean(&obs).abs().max(1.0);
    }
    let inv_scale = 1.0 / scale;
    let z: Vec<f64> = y.iter().map(|&v| v * inv_scale).collect();
    let start: &[f64] = if trend {
        &[0.5f64.ln(), 0.05f64.ln(), 1e-4f64.ln()]
    } else {
        &[0.5f64.ln(), 0.05f64.ln()]
    };
    let (best, _) = minimize(
        |p| {
            let qs = if trend { p[2].exp() } else { 0.0 };
            -kalman_run(&z, p[0].exp(), p[1].exp(), qs, trend, false).0
        },
        start,
        1.0,
        400,
    );
    let r = best[0].exp();
    let ql = best[1].exp();
    let qs = if trend { best[2].exp() } else { 0.0 };
    let (ll, st, path) = kalman_run(&z, r, ql, qs, trend, true);

    let mut l = st.a[0];
    let b = st.a[1];
    let mut p_mat = [
        [st.p[0][0], st.p[0][1], 0.0],
        [st.p[1][0], st.p[1][1], 0.0],
        [0.0, 0.0, 0.0],
    ];
    const T_MAT: [[f64; 3]; 3] = [[1.0, 1.0, 0.0], [0.0, 1.0, 0.0], [1.0, 1.0, 1.0]];
    const T_TR: [[f64; 3]; 3] = [[1.0, 0.0, 1.0], [1.0, 1.0, 1.0], [0.0, 0.0, 1.0]];
    let q_mat = [[ql, 0.0, ql], [0.0, qs, 0.0], [ql, 0.0, ql]];

    let mut cum = 0.0;
    let mut next = l * scale;
    let mut next_se = 0.0;
    for step in 1..=h {
        l += b;
        cum += l;
        p_mat = mat3_mul(&mat3_mul(&T_MAT, &p_mat), &T_TR);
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

struct ParticleScratch {
    x: Vec<f64>,
    w: Vec<f64>,
    next: Vec<f64>,
}

fn particle_run(
    counts: &[f64],
    lgs: &[f64],
    q: f64,
    n: usize,
    seed: u64,
    keep: bool,
    sc: &mut ParticleScratch,
) -> (f64, Vec<f64>, f64) {
    let mut rng = Rng::new(seed);
    let m = mean(counts).max(0.05).ln();
    for xi in &mut sc.x {
        *xi = m + rng.norm_float64();
    }
    let sd = q.sqrt();
    let inv_n = 1.0 / n as f64;
    let mut ll = 0.0;
    let mut path = if keep {
        Vec::with_capacity(counts.len())
    } else {
        Vec::new()
    };
    let mut before = 0.0;
    let mark_idx = counts.len().saturating_sub(15);

    for (t, (&c, &lg)) in counts.iter().zip(lgs).enumerate() {
        if t > 0 {
            for xi in &mut sc.x {
                *xi += sd * rng.norm_float64();
            }
        }
        let mut max_w = f64::NEG_INFINITY;
        for (wi, &xi) in sc.w.iter_mut().zip(&sc.x) {
            let val = c * xi - xi.exp() - lg;
            *wi = val;
            if val > max_w {
                max_w = val;
            }
        }
        let mut s = 0.0;
        for wi in &mut sc.w {
            *wi = (*wi - max_w).exp();
            s += *wi;
        }
        ll += max_w + (s * inv_n).ln();

        let inv_s = 1.0 / s;
        let mut u = rng.float64() * inv_n;
        let mut j = 0usize;
        let mut acc = sc.w[0] * inv_s;
        for ni in &mut sc.next {
            while u > acc && j + 1 < n {
                j += 1;
                acc += sc.w[j] * inv_s;
            }
            *ni = sc.x[j];
            u += inv_n;
        }
        sc.x.copy_from_slice(&sc.next);

        if keep {
            let mean_rate = sc.x.iter().map(|&xi| xi.exp()).sum::<f64>() * inv_n;
            path.push(mean_rate);
            if t == mark_idx {
                before = mean_rate;
            }
        }
    }
    (ll, path, before)
}

pub fn particle(counts: &[f64], seed: u64) -> ParticleFit {
    const N: usize = 1000;
    let lgs: Vec<f64> = counts.iter().map(|&c| lgamma(c + 1.0)).collect();
    let mut sc = ParticleScratch {
        x: vec![0.0; N],
        w: vec![0.0; N],
        next: vec![0.0; N],
    };
    let mut best = f64::NEG_INFINITY;
    let mut best_q = 0.01;
    for &q in &[0.002, 0.005, 0.01, 0.02, 0.05, 0.1, 0.2] {
        let (ll, _, _) = particle_run(counts, &lgs, q, N, seed, false, &mut sc);
        if ll > best {
            best = ll;
            best_q = q;
        }
    }
    let (ll, path, before) = particle_run(counts, &lgs, best_q, N, seed, true, &mut sc);
    let mut rates = Vec::with_capacity(N);
    let mut above = 0usize;
    for &xi in &sc.x {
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
