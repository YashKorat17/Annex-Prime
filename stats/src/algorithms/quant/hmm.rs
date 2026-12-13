use std::f64::consts::PI;

use serde::Serialize;

use super::base::{quantile, round_to, var, zeros};

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HmmFit {
    pub k: usize,
    pub means: Vec<f64>,
    pub sds: Vec<f64>,
    pub trans: Vec<Vec<f64>>,
    pub duration: Vec<f64>,
    pub share: Vec<f64>,
    pub now: usize,
    pub now_p: Vec<f64>,
    pub next: Vec<f64>,
    pub run_days: usize,
    pub log_lik: f64,
    pub bic: f64,
    pub iter: usize,
    pub path: Vec<usize>,
}

#[inline]
fn gauss(x: f64, m: f64, v: f64) -> f64 {
    (-(x - m) * (x - m) / (2.0 * v)).exp() / (2.0 * PI * v).sqrt()
}

#[derive(Default)]
struct HmmInternal {
    k: usize,
    pi: [f64; 3],
    a: [[f64; 3]; 3],
    mu: [f64; 3],
    v: [f64; 3],
    ll: f64,
    iters: usize,
}

fn baum_welch(x: &[f64], k: usize) -> HmmInternal {
    let n = x.len();
    let mut m = HmmInternal {
        k,
        pi: [1.0 / k as f64; 3],
        ..Default::default()
    };
    let vx = var(x).max(1e-6);
    let floor = vx * 1e-3;
    let off = 0.1 / (k - 1) as f64;
    for i in 0..k {
        m.mu[i] = quantile(x, (i as f64 + 0.5) / k as f64);
        m.v[i] = vx / k as f64;
        for j in 0..k {
            m.a[i][j] = if i == j { 0.9 } else { off };
        }
    }

    let mut alpha = vec![[0.0; 3]; n];
    let mut beta = vec![[0.0; 3]; n];
    let mut b = vec![[0.0; 3]; n];
    let mut c = vec![0.0; n];
    let mut prev = f64::NEG_INFINITY;

    for it in 0..300 {
        m.iters = it + 1;
        for i in 0..k {
            let inv_sd = 1.0 / (2.0 * PI * m.v[i]).sqrt();
            let inv_2v = -0.5 / m.v[i];
            let mui = m.mu[i];
            for (t, &xt) in x.iter().enumerate() {
                let d = xt - mui;
                b[t][i] = ((d * d * inv_2v).exp() * inv_sd).max(1e-300);
            }
        }
        for t in 0..n {
            let mut sum_ct = 0.0;
            for j in 0..k {
                let s = if t == 0 {
                    m.pi[j]
                } else {
                    (0..k).map(|i| alpha[t - 1][i] * m.a[i][j]).sum()
                };
                alpha[t][j] = s * b[t][j];
                sum_ct += alpha[t][j];
            }
            let ct = sum_ct.max(1e-300);
            c[t] = ct;
            let inv_ct = 1.0 / ct;
            for j in 0..k {
                alpha[t][j] *= inv_ct;
            }
        }
        beta[n - 1][..k].fill(1.0);
        for t in (0..n.saturating_sub(1)).rev() {
            let inv_ct1 = 1.0 / c[t + 1];
            for i in 0..k {
                let s: f64 = (0..k)
                    .map(|j| m.a[i][j] * b[t + 1][j] * beta[t + 1][j])
                    .sum();
                beta[t][i] = s * inv_ct1;
            }
        }
        let ll: f64 = c.iter().map(|&ct| ct.ln()).sum();
        m.ll = ll;
        if ll - prev < 1e-7 * ll.abs() {
            break;
        }
        prev = ll;

        let mut gamma_sum = [0.0; 3];
        let mut xi_sum = [[0.0; 3]; 3];
        let mut mu_num = [0.0; 3];
        let mut v_num = [0.0; 3];

        for t in 0..n {
            let inv_ct1 = if t + 1 < n { 1.0 / c[t + 1] } else { 0.0 };
            for i in 0..k {
                let g = alpha[t][i] * beta[t][i];
                if t == 0 {
                    m.pi[i] = g;
                }
                gamma_sum[i] += g;
                mu_num[i] += g * x[t];
                if t + 1 < n {
                    let ai = alpha[t][i] * inv_ct1;
                    for j in 0..k {
                        xi_sum[i][j] += ai * m.a[i][j] * b[t + 1][j] * beta[t + 1][j];
                    }
                }
            }
        }
        for i in 0..k {
            m.mu[i] = mu_num[i] / gamma_sum[i].max(1e-12);
        }
        for t in 0..n {
            let xt = x[t];
            for i in 0..k {
                let g = alpha[t][i] * beta[t][i];
                let d = xt - m.mu[i];
                v_num[i] += g * d * d;
            }
        }
        for i in 0..k {
            m.v[i] = (v_num[i] / gamma_sum[i].max(1e-12)).max(floor);
            let row: f64 = xi_sum[i][..k].iter().sum();
            if row > 0.0 {
                let inv_row = 1.0 / row;
                for j in 0..k {
                    m.a[i][j] = (xi_sum[i][j] * inv_row).max(1e-6);
                }
            }
            let s: f64 = m.a[i][..k].iter().sum();
            let inv_s = 1.0 / s;
            for j in 0..k {
                m.a[i][j] *= inv_s;
            }
        }
    }
    m
}

impl HmmInternal {
    fn viterbi(&self, x: &[f64]) -> Vec<usize> {
        let (n, k) = (x.len(), self.k);
        let mut d = vec![[0.0; 3]; n];
        let mut from = vec![[0usize; 3]; n];
        let mut log_a = [[0.0; 3]; 3];
        for i in 0..k {
            for j in 0..k {
                log_a[i][j] = self.a[i][j].ln();
            }
        }
        for t in 0..n {
            for j in 0..k {
                let e = gauss(x[t], self.mu[j], self.v[j]).max(1e-300).ln();
                if t == 0 {
                    d[t][j] = (self.pi[j] + 1e-300).ln() + e;
                    continue;
                }
                let mut best = f64::NEG_INFINITY;
                let mut arg = 0usize;
                for i in 0..k {
                    let s = d[t - 1][i] + log_a[i][j];
                    if s > best {
                        best = s;
                        arg = i;
                    }
                }
                d[t][j] = best + e;
                from[t][j] = arg;
            }
        }
        let mut path = vec![0usize; n];
        for j in 0..k {
            if d[n - 1][j] > d[n - 1][path[n - 1]] {
                path[n - 1] = j;
            }
        }
        for t in (1..n).rev() {
            path[t - 1] = from[t][path[t]];
        }
        path
    }

    fn filtered(&self, x: &[f64]) -> [f64; 3] {
        let mut p = self.pi;
        for (t, &xt) in x.iter().enumerate() {
            let mut next = [0.0; 3];
            let mut s = 0.0;
            for j in 0..self.k {
                let pr = if t == 0 {
                    p[j]
                } else {
                    (0..self.k).map(|i| p[i] * self.a[i][j]).sum()
                };
                next[j] = pr * gauss(xt, self.mu[j], self.v[j]).max(1e-300);
                s += next[j];
            }
            let inv_s = 1.0 / s.max(1e-300);
            for j in 0..self.k {
                next[j] *= inv_s;
            }
            p = next;
        }
        p
    }
}

pub fn hmm_fit<F>(x: &[f64], back: F) -> HmmFit
where
    F: Fn(f64) -> f64,
{
    let mut best = HmmInternal::default();
    let mut best_bic = f64::INFINITY;
    for k in 2..=3 {
        if x.len() < 30 * k {
            continue;
        }
        let m = baum_welch(x, k);
        let params = (k * k - 1 + 2 * k) as f64;
        let bic = -2.0 * m.ll + params * (x.len() as f64).ln();
        if bic < best_bic {
            best_bic = bic;
            best = m;
        }
    }
    if best.k == 0 {
        return HmmFit::default();
    }
    let m = best;
    let mut order: Vec<usize> = (0..m.k).collect();
    order.sort_by(|&a, &b| m.mu[a].total_cmp(&m.mu[b]));
    let mut rank = [0usize; 3];
    for (r, &o) in order.iter().enumerate() {
        rank[o] = r;
    }

    let mut fit = HmmFit {
        k: m.k,
        log_lik: round_to(m.ll, 3),
        bic: round_to(best_bic, 3),
        iter: m.iters,
        trans: zeros(m.k, m.k),
        ..Default::default()
    };
    for &o in &order {
        fit.means.push(round_to(back(m.mu[o]), 2));
        fit.sds.push(round_to(m.v[o].sqrt(), 4));
        fit.duration.push(round_to(1.0 / (1.0 - m.a[o][o]).max(1e-9), 2));
    }
    for (i, &oi) in order.iter().enumerate() {
        for (j, &oj) in order.iter().enumerate() {
            fit.trans[i][j] = round_to(m.a[oi][oj], 4);
        }
    }
    let mut path = m.viterbi(x);
    let mut share = vec![0.0; m.k];
    for p in &mut path {
        *p = rank[*p];
        share[*p] += 1.0;
    }
    for s in &mut share {
        *s = round_to(*s / path.len() as f64, 3);
    }
    fit.share = share;
    fit.now = *path.last().unwrap_or(&0);
    fit.run_days = path.iter().rev().take_while(|&&p| p == fit.now).count();

    let f = m.filtered(x);
    fit.now_p = Vec::with_capacity(m.k);
    fit.next = Vec::with_capacity(m.k);
    for &oi in &order {
        fit.now_p.push(round_to(f[oi], 4));
        let s: f64 = order.iter().map(|&oj| f[oj] * m.a[oj][oi]).sum();
        fit.next.push(round_to(s, 4));
    }
    let tail_start = path.len().saturating_sub(60);
    fit.path = path[tail_start..].to_vec();
    fit
}
