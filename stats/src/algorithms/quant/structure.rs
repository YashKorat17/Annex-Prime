use serde::Serialize;

use super::arima::adf;
use super::base::{clamp, corr, inverse, mat_vec, mean, ols, round_to, std_dev, sum, sym_eigen, zeros};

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
    #[serde(skip)]
    pub dropped: Vec<usize>,
}

pub fn pca(x: &[Vec<f64>], keep: usize) -> PcaFit {
    if x.is_empty() || x[0].is_empty() {
        return PcaFit::default();
    }
    let rows = x.len();
    let cols = x[0].len();
    let mut use_cols = Vec::new();
    let mut stds = vec![0.0; cols];
    let mut means = vec![0.0; cols];
    for j in 0..cols {
        let col: Vec<f64> = x.iter().map(|r| r[j]).collect();
        means[j] = mean(&col);
        stds[j] = std_dev(&col);
        if stds[j] > 0.0 {
            use_cols.push(j);
        }
    }
    let mut fit = PcaFit {
        rows,
        columns: use_cols.len(),
        ..Default::default()
    };
    for (j, &s) in stds.iter().enumerate() {
        if s == 0.0 {
            fit.dropped.push(j);
        }
    }
    let k = use_cols.len();
    if k < 2 {
        return fit;
    }
    let mut c = zeros(k, k);
    for a in 0..k {
        for b in 0..k {
            let mut s = 0.0;
            for row in x {
                s += ((row[use_cols[a]] - means[use_cols[a]]) / stds[use_cols[a]])
                    * ((row[use_cols[b]] - means[use_cols[b]]) / stds[use_cols[b]]);
            }
            c[a][b] = s / (rows - 1) as f64;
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
    let mut corr_m = zeros(n, n);
    for i in 0..n {
        for j in 0..n {
            let d = (cov[i][i] * cov[j][j]).sqrt();
            if d > 0.0 {
                corr_m[i][j] = cov[i][j] / d;
            }
        }
    }
    let mut dist = zeros(n, n);
    for i in 0..n {
        for j in 0..n {
            dist[i][j] = ((1.0 - corr_m[i][j]) / 2.0).max(0.0).sqrt();
        }
    }
    let mut clusters: Vec<Vec<usize>> = (0..n).map(|i| vec![i]).collect();
    while clusters.len() > 1 {
        let mut ba = 0usize;
        let mut bb = 1usize;
        let mut bd = f64::INFINITY;
        for a in 0..clusters.len() {
            for b in (a + 1)..clusters.len() {
                let mut d = f64::INFINITY;
                for &i in &clusters[a] {
                    for &j in &clusters[b] {
                        if dist[i][j] < d {
                            d = dist[i][j];
                        }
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
        let iv: Vec<f64> = items
            .iter()
            .map(|&i| 1.0 / cov[i][i].max(1e-12))
            .collect();
        let s: f64 = iv.iter().sum();
        let mut v = 0.0;
        for (a, &i) in items.iter().enumerate() {
            for (b, &j) in items.iter().enumerate() {
                v += (iv[a] / s) * (iv[b] / s) * cov[i][j];
            }
        }
        v
    };

    fn split_cluster(
        items: &[usize],
        w: &mut [f64],
        cluster_var: &dyn Fn(&[usize]) -> f64,
    ) {
        if items.len() < 2 {
            return;
        }
        let half = items.len() / 2;
        let (l, r) = items.split_at(half);
        let vl = cluster_var(l);
        let vr = cluster_var(r);
        let alpha = 1.0 - vl / (vl + vr).max(1e-18);
        for &i in l {
            w[i] *= alpha;
        }
        for &i in r {
            w[i] *= 1.0 - alpha;
        }
        split_cluster(l, w, cluster_var);
        split_cluster(r, w, cluster_var);
    }

    split_cluster(&order, &mut w, &cluster_var);
    for wi in &mut w {
        *wi = round_to(*wi, 4);
    }
    HrpFit {
        weights: w,
        order,
    }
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
        let c = clamp(conf[i], 0.01, 1.0);
        omega_inv[i][i] = c / tau_cov[i][i].max(1e-12);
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
    let rhs: Vec<f64> = a_pi.iter().zip(ov.iter()).map(|(x, y)| x + y).collect();
    let mu = mat_vec(&m_inv, &rhs);
    let cov_inv = inverse(cov)?;
    let mut w = mat_vec(&cov_inv, &mu);
    let mut s = 0.0;
    for wi in &mut w {
        *wi = (*wi / DELTA).max(0.0);
        s += *wi;
    }
    if s == 0.0 {
        return None;
    }
    Some(BlFit {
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
    let f = edge / (sigma * sigma);
    KellyFit {
        full: round_to(f, 4),
        half: round_to(f / 2.0, 4),
        edge: round_to(edge, 4),
        growth: round_to(edge * edge / (2.0 * sigma * sigma), 4),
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
    let a = &a[..n];
    let b = &b[..n];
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

    let rows: Vec<Vec<f64>> = b.iter().map(|&bi| vec![1.0, bi]).collect();
    let Some((beta, resid, _)) = ols(&rows, a) else {
        return p;
    };
    p.beta = round_to(beta[1], 4);
    let (adf_val, ok_r) = adf(&resid, lags, false);
    if !ok_r {
        return p;
    }
    p.adf = round_to(adf_val, 3);
    p.cointegrate = p.ia && p.ib && adf_val < -3.34;

    let mut x = Vec::new();
    let mut da = Vec::new();
    let mut db = Vec::new();
    for t in 2..n {
        x.push(vec![
            1.0,
            resid[t - 1],
            a[t - 1] - a[t - 2],
            b[t - 1] - b[t - 2],
        ]);
        da.push(a[t] - a[t - 1]);
        db.push(b[t] - b[t - 1]);
    }
    let Some((ca, ra, ia)) = ols(&x, &da) else {
        return p;
    };
    let Some((cb, rb, ib)) = ols(&x, &db) else {
        return p;
    };
    p.alpha_a = round_to(ca[1], 4);
    p.alpha_b = round_to(cb[1], 4);
    let speed = ca[1] - beta[1] * cb[1];
    if speed < 0.0 && speed > -2.0 {
        p.half_life = round_to(0.5f64.ln() / (1.0 + speed).ln(), 2);
    }

    let t_stat = |c: &[f64], r: &[f64], inv: &[Vec<f64>]| -> f64 {
        if r.len() <= c.len() {
            return 0.0;
        }
        let ss: f64 = r.iter().map(|&e| e * e).sum();
        let se = (ss / (r.len() - c.len()) as f64 * inv[1][1]).max(0.0).sqrt();
        if se == 0.0 {
            0.0
        } else {
            c[1] / se
        }
    };
    let sa = t_stat(&ca, &ra, &ia).abs() > 1.96;
    let sb = t_stat(&cb, &rb, &ib).abs() > 1.96;
    if sa && !sb {
        p.leader = "b".into();
    } else if sb && !sa {
        p.leader = "a".into();
    }
    p
}
