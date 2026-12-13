use serde::Serialize;

use super::arima::adf;
use super::base::{
    clamp, corr, flat_inverse_into, inverse, mat_vec, mean, round_to, sum, sym_eigen,
    zeros,
};

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Component {
    pub explained: f64,
    pub loadings: Vec<f64>,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PcaFit {
    pub components: Vec<Component>,
    pub kaiser: usize,
    pub columns: usize,
    pub rows: usize,
}

pub fn pca(x: &[Vec<f64>], keep: usize) -> PcaFit {
    if x.is_empty() || x[0].is_empty() {
        return PcaFit::default();
    }
    let (rows, cols) = (x.len(), x[0].len());
    let mut means = vec![0.0; cols];
    let mut stds = vec![0.0; cols];
    for row in x {
        for (j, &v) in row.iter().enumerate() {
            means[j] += v;
        }
    }
    for m in &mut means {
        *m /= rows as f64;
    }
    for row in x {
        for (j, &v) in row.iter().enumerate() {
            let d = v - means[j];
            stds[j] += d * d;
        }
    }
    let denom = (rows.saturating_sub(1)).max(1) as f64;
    let mut use_cols = Vec::with_capacity(cols);
    for (j, s) in stds.iter_mut().enumerate() {
        *s = if rows < 2 { 0.0 } else { (*s / denom).sqrt() };
        if *s > 0.0 {
            use_cols.push(j);
        }
    }
    let k = use_cols.len();
    let mut fit = PcaFit {
        rows,
        columns: k,
        ..Default::default()
    };
    if k < 2 {
        return fit;
    }
    let mut c = zeros(k, k);
    for a in 0..k {
        let ca = use_cols[a];
        let (ma, inv_sa) = (means[ca], 1.0 / stds[ca]);
        for b in a..k {
            let cb = use_cols[b];
            let (mb, inv_sb) = (means[cb], 1.0 / stds[cb]);
            let mut s = 0.0;
            for row in x {
                s += (row[ca] - ma) * inv_sa * ((row[cb] - mb) * inv_sb);
            }
            let val = s / denom;
            c[a][b] = val;
            c[b][a] = val;
        }
    }
    let (vals, vecs) = sym_eigen(&c);
    let total = sum(&vals).max(1e-12);
    for (i, &v) in vals.iter().enumerate() {
        if v > 1.0 {
            fit.kaiser += 1;
        }
        if i >= keep {
            continue;
        }
        let mut load = vec![0.0; cols];
        let mut big = 0usize;
        for a in 1..k {
            if vecs[a][i].abs() > vecs[big][i].abs() {
                big = a;
            }
        }
        let sign = if vecs[big][i] < 0.0 { -1.0 } else { 1.0 };
        for (a, &j) in use_cols.iter().enumerate() {
            load[j] = round_to(sign * vecs[a][i], 4);
        }
        fit.components.push(Component {
            explained: round_to(v / total, 4),
            loadings: load,
        });
    }
    fit
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HrpFit {
    pub weights: Vec<f64>,
    pub order: Vec<usize>,
}

pub fn hrp(cov: &[Vec<f64>]) -> HrpFit {
    let n = cov.len();
    if n == 0 {
        return HrpFit::default();
    }
    let mut dist = vec![0.0; n * n];
    for i in 0..n {
        for j in 0..n {
            let d = (cov[i][i] * cov[j][j]).sqrt();
            let corr_ij = if d > 0.0 { cov[i][j] / d } else { 0.0 };
            dist[i * n + j] = ((1.0 - corr_ij) * 0.5).max(0.0).sqrt();
        }
    }
    let mut clusters: Vec<Vec<usize>> = (0..n).map(|i| vec![i]).collect();
    while clusters.len() > 1 {
        let (mut ba, mut bb, mut bd) = (0usize, 1usize, f64::INFINITY);
        for a in 0..clusters.len() {
            for b in (a + 1)..clusters.len() {
                let mut d = f64::INFINITY;
                for &i in &clusters[a] {
                    for &j in &clusters[b] {
                        d = d.min(dist[i * n + j]);
                    }
                }
                if d < bd {
                    ba = a;
                    bb = b;
                    bd = d;
                }
            }
        }
        let right = clusters.remove(bb);
        clusters[ba].extend(right);
    }
    let order = clusters.into_iter().next().unwrap_or_default();
    let mut w = vec![1.0; n];

    let cluster_var = |items: &[usize]| -> f64 {
        let iv: Vec<f64> = items.iter().map(|&i| 1.0 / cov[i][i].max(1e-12)).collect();
        let inv_s = 1.0 / iv.iter().sum::<f64>();
        let mut v = 0.0;
        for (a, &i) in items.iter().enumerate() {
            for (b, &j) in items.iter().enumerate() {
                v += (iv[a] * inv_s) * (iv[b] * inv_s) * cov[i][j];
            }
        }
        v
    };

    fn split_cluster(items: &[usize], w: &mut [f64], cv: &dyn Fn(&[usize]) -> f64) {
        if items.len() < 2 {
            return;
        }
        let (l, r) = items.split_at(items.len() / 2);
        let (vl, vr) = (cv(l), cv(r));
        let alpha = 1.0 - vl / (vl + vr).max(1e-18);
        for &i in l {
            w[i] *= alpha;
        }
        for &i in r {
            w[i] *= 1.0 - alpha;
        }
        split_cluster(l, w, cv);
        split_cluster(r, w, cv);
    }

    split_cluster(&order, &mut w, &cluster_var);
    for wi in &mut w {
        *wi = round_to(*wi, 4);
    }
    HrpFit { weights: w, order }
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlFit {
    pub prior: Vec<f64>,
    pub view: Vec<f64>,
    pub posterior: Vec<f64>,
    pub tau: f64,
    pub delta: f64,
}

pub fn black_litterman(
    cov: &[Vec<f64>],
    prior: &[f64],
    view: &[f64],
    conf: &[f64],
) -> Option<BlFit> {
    let n = cov.len();
    if n == 0 {
        return None;
    }
    const TAU: f64 = 0.05;
    const DELTA: f64 = 2.5;
    let mut pi = mat_vec(cov, prior);
    let mut q = mat_vec(cov, view);
    for i in 0..n {
        pi[i] *= DELTA;
        q[i] *= DELTA;
    }
    let mut tau_cov = zeros(n, n);
    for i in 0..n {
        for j in 0..n {
            tau_cov[i][j] = TAU * cov[i][j];
        }
    }
    let a = inverse(&tau_cov)?;
    let mut omega_inv = zeros(n, n);
    for i in 0..n {
        omega_inv[i][i] = clamp(conf[i], 0.01, 1.0) / tau_cov[i][i].max(1e-12);
    }
    let mut m = zeros(n, n);
    for i in 0..n {
        for j in 0..n {
            m[i][j] = a[i][j] + omega_inv[i][j];
        }
    }
    let m_inv = inverse(&m)?;
    let a_pi = mat_vec(&a, &pi);
    let ov = mat_vec(&omega_inv, &q);
    let rhs: Vec<f64> = a_pi.iter().zip(&ov).map(|(x, y)| x + y).collect();
    let mu = mat_vec(&m_inv, &rhs);
    let cov_inv = inverse(cov)?;
    let mut w = mat_vec(&cov_inv, &mu);
    let mut s = 0.0;
    for wi in &mut w {
        *wi = (*wi / DELTA).max(0.0);
        s += *wi;
    }
    (s > 0.0).then(|| BlFit {
        prior: prior.iter().map(|&v| round_to(v, 4)).collect(),
        view: view.iter().map(|&v| round_to(v, 4)).collect(),
        posterior: w.iter().map(|&v| round_to(v / s, 4)).collect(),
        tau: TAU,
        delta: DELTA,
    })
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KellyFit {
    pub full: f64,
    pub half: f64,
    pub edge: f64,
    pub growth: f64,
    pub sure: bool,
}

pub fn kelly(mu: f64, sigma: f64, rf: f64, mu_se: f64) -> KellyFit {
    if sigma <= 0.0 {
        return KellyFit::default();
    }
    let edge = mu - rf;
    let s2 = sigma * sigma;
    let f = edge / s2;
    KellyFit {
        full: round_to(f, 4),
        half: round_to(f * 0.5, 4),
        edge: round_to(edge, 4),
        growth: round_to(edge * edge / (2.0 * s2), 4),
        sure: edge.abs() > 2.0 * mu_se,
    }
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CointPair {
    pub beta: f64,
    pub adf: f64,
    pub cointegrate: bool,
    pub alpha_a: f64,
    pub alpha_b: f64,
    pub half_life: f64,
    pub leader: String,
    #[serde(skip)]
    pub ia: bool,
    #[serde(skip)]
    pub ib: bool,
    pub corr: f64,
}

pub fn coint(a: &[f64], b: &[f64]) -> CointPair {
    let n = a.len().min(b.len());
    let (a, b) = (&a[..n], &b[..n]);
    let mut p = CointPair {
        corr: round_to(corr(a, b), 3),
        ..Default::default()
    };
    if n < 6 {
        return p;
    }
    let lags = ((n as f64).cbrt() as usize).min(4);
    let (ta, ok_a) = adf(a, lags, true);
    let (tb, ok_b) = adf(b, lags, true);
    p.ia = ok_a && ta > -2.86;
    p.ib = ok_b && tb > -2.86;

    // Closed-form simple OLS: a = b0 + b1 * b.
    let (mb, ma) = (mean(b), mean(a));
    let (mut sxx, mut sxy) = (0.0, 0.0);
    for (&bi, &ai) in b.iter().zip(a) {
        let xb = bi - mb;
        sxx += xb * xb;
        sxy += xb * (ai - ma);
    }
    if sxx.abs() < 1e-12 {
        return p;
    }
    let b1 = sxy / sxx;
    let b0 = ma - b1 * mb;
    p.beta = round_to(b1, 4);
    let resid: Vec<f64> = a.iter().zip(b).map(|(&ai, &bi)| ai - b0 - b1 * bi).collect();
    let (adf_val, ok_r) = adf(&resid, lags, false);
    if !ok_r {
        return p;
    }
    p.adf = round_to(adf_val, 3);
    p.cointegrate = p.ia && p.ib && adf_val < -3.34;

    let rows = n - 2;
    let mut xtx = [0.0; 16];
    let (mut xty_a, mut xty_b) = ([0.0; 4], [0.0; 4]);
    for t in 2..n {
        let row = [1.0, resid[t - 1], a[t - 1] - a[t - 2], b[t - 1] - b[t - 2]];
        let da = a[t] - a[t - 1];
        let db = b[t] - b[t - 1];
        for i in 0..4 {
            xty_a[i] += row[i] * da;
            xty_b[i] += row[i] * db;
            for j in 0..4 {
                xtx[i * 4 + j] += row[i] * row[j];
            }
        }
    }
    let (mut inv, mut aug) = ([0.0; 16], [0.0; 32]);
    if !flat_inverse_into(&xtx, 4, &mut inv, &mut aug) {
        return p;
    }
    let solve4 = |rhs: &[f64; 4]| -> [f64; 4] {
        std::array::from_fn(|i| inv[i * 4..(i + 1) * 4].iter().zip(rhs).map(|(&u, &v)| u * v).sum())
    };
    let (ca, cb) = (solve4(&xty_a), solve4(&xty_b));
    p.alpha_a = round_to(ca[1], 4);
    p.alpha_b = round_to(cb[1], 4);
    let speed = ca[1] - b1 * cb[1];
    if speed < 0.0 && speed > -2.0 {
        p.half_life = round_to(0.5f64.ln() / (1.0 + speed).ln(), 2);
    }

    if rows > 4 {
        let (mut ssa, mut ssb) = (0.0, 0.0);
        for t in 2..n {
            let row = [1.0, resid[t - 1], a[t - 1] - a[t - 2], b[t - 1] - b[t - 2]];
            let pa: f64 = row.iter().zip(&ca).map(|(&u, &v)| u * v).sum();
            let pb: f64 = row.iter().zip(&cb).map(|(&u, &v)| u * v).sum();
            let ea = (a[t] - a[t - 1]) - pa;
            let eb = (b[t] - b[t - 1]) - pb;
            ssa += ea * ea;
            ssb += eb * eb;
        }
        let inv_df = 1.0 / (rows - 4) as f64;
        let sea = (ssa * inv_df * inv[5]).max(0.0).sqrt();
        let seb = (ssb * inv_df * inv[5]).max(0.0).sqrt();
        let sa = sea > 0.0 && (ca[1] / sea).abs() > 1.96;
        let sb = seb > 0.0 && (cb[1] / seb).abs() > 1.96;
        if sa && !sb {
            p.leader = "b".into();
        } else if sb && !sa {
            p.leader = "a".into();
        }
    }
    p
}
