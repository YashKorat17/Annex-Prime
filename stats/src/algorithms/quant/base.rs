use std::f64::consts::{FRAC_1_SQRT_2, PI};

/// Pure floating-point error function erf(x) (Abramowitz & Stegun 7.1.26, max err ~1.5e-7).
pub fn erf_approx(x: f64) -> f64 {
    let sign = if x < 0.0 { -1.0 } else { 1.0 };
    let x = x.abs();
    let t = 1.0 / (1.0 + 0.3275911 * x);
    let y = 1.0
        - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t
            + 0.254829592)
            * t
            * (-x * x).exp();
    sign * y
}

/// Natural log of |Gamma(x)| via Lanczos approximation.
pub fn lgamma(x: f64) -> f64 {
    const COEF: [f64; 9] = [
        0.9999999999998099,
        676.5203681218851,
        -1259.1392167224028,
        771.3234287776531,
        -176.6150291621406,
        12.507343278686905,
        -0.13857109526572012,
        9.984369578019572e-6,
        1.5056327351493116e-7,
    ];
    if x < 0.5 {
        let s = (PI * x).sin();
        if s == 0.0 {
            return f64::INFINITY;
        }
        return PI.ln() - s.abs().ln() - lgamma(1.0 - x);
    }
    let z = x - 1.0;
    let mut a = COEF[0];
    for (i, &c) in COEF[1..].iter().enumerate() {
        a += c / (z + (i + 1) as f64);
    }
    let t = z + 7.5;
    0.5 * (2.0 * PI).ln() + (z + 0.5) * t.ln() - t + a.ln()
}

pub fn sum(xs: &[f64]) -> f64 {
    xs.iter().copied().sum()
}

pub fn mean(xs: &[f64]) -> f64 {
    if xs.is_empty() {
        return 0.0;
    }
    sum(xs) / xs.len() as f64
}

pub fn var(xs: &[f64]) -> f64 {
    if xs.len() < 2 {
        return 0.0;
    }
    let m = mean(xs);
    let ss: f64 = xs.iter().map(|&v| (v - m) * (v - m)).sum();
    ss / (xs.len() - 1) as f64
}

pub fn std_dev(xs: &[f64]) -> f64 {
    var(xs).sqrt()
}

pub fn quantile(xs: &[f64], q: f64) -> f64 {
    if xs.is_empty() {
        return 0.0;
    }
    let mut s = xs.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    let pos = q * (s.len() - 1) as f64;
    let lo = pos as usize;
    let hi = (lo + 1).min(s.len() - 1);
    let frac = pos - lo as f64;
    s[lo] + frac * (s[hi] - s[lo])
}

pub fn corr(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len().min(b.len());
    if n < 2 {
        return 0.0;
    }
    let ma = mean(&a[..n]);
    let mb = mean(&b[..n]);
    let (mut num, mut da, mut db) = (0.0, 0.0, 0.0);
    for i in 0..n {
        let xa = a[i] - ma;
        let xb = b[i] - mb;
        num += xa * xb;
        da += xa * xa;
        db += xb * xb;
    }
    let den = (da * db).sqrt();
    if den == 0.0 {
        0.0
    } else {
        num / den
    }
}

pub fn norm_cdf(z: f64) -> f64 {
    0.5 * (1.0 + erf_approx(z * FRAC_1_SQRT_2))
}

pub fn norm_inv(p: f64) -> f64 {
    if p <= 0.0 {
        return f64::NEG_INFINITY;
    }
    if p >= 1.0 {
        return f64::INFINITY;
    }
    const A: [f64; 6] = [
        -3.969683028665376e+01,
        2.209460984245205e+02,
        -2.759285104469687e+02,
        1.38357751867269e+02,
        -3.066479806614716e+01,
        2.506628277459239e+00,
    ];
    const B: [f64; 5] = [
        -5.447609879822406e+01,
        1.615858368580409e+02,
        -1.556989798598866e+02,
        6.680131188771972e+01,
        -1.328068155288572e+01,
    ];
    const C: [f64; 6] = [
        -7.784894002430293e-03,
        -3.223964580411365e-01,
        -2.400758277161838e+00,
        -2.549732539343734e+00,
        4.374664141464968e+00,
        2.938163982698783e+00,
    ];
    const D: [f64; 4] = [
        7.784695709041462e-03,
        3.224671290700398e-01,
        2.445134137142996e+00,
        3.754408661907416e+00,
    ];
    let p_low = 0.02425;
    if p < p_low {
        let q = (-2.0 * p.ln()).sqrt();
        return (((((C[0] * q + C[1]) * q + C[2]) * q + C[3]) * q + C[4]) * q + C[5])
            / ((((D[0] * q + D[1]) * q + D[2]) * q + D[3]) * q + 1.0);
    }
    if p > 1.0 - p_low {
        let q = (-2.0 * (1.0 - p).ln()).sqrt();
        return -(((((C[0] * q + C[1]) * q + C[2]) * q + C[3]) * q + C[4]) * q + C[5])
            / ((((D[0] * q + D[1]) * q + D[2]) * q + D[3]) * q + 1.0);
    }
    let q = p - 0.5;
    let r = q * q;
    (((((A[0] * r + A[1]) * r + A[2]) * r + A[3]) * r + A[4]) * r + A[5]) * q
        / (((((B[0] * r + B[1]) * r + B[2]) * r + B[3]) * r + B[4]) * r + 1.0)
}

pub fn digamma(mut x: f64) -> f64 {
    let mut d = 0.0;
    while x < 6.0 {
        d -= 1.0 / x;
        x += 1.0;
    }
    let r = 1.0 / (x * x);
    d + x.ln() - 0.5 / x - r * (1.0 / 12.0 - r * (1.0 / 120.0 - r / 252.0))
}

#[inline]
pub fn clamp(v: f64, lo: f64, hi: f64) -> f64 {
    v.clamp(lo, hi)
}

pub fn round_to(v: f64, d: i32) -> f64 {
    if v.is_nan() || v.is_infinite() {
        return 0.0;
    }
    let scale = 10f64.powi(d);
    (v * scale).round() / scale
}

pub fn minimize<F>(f: F, start: &[f64], step: f64, max_iter: usize) -> (Vec<f64>, f64)
where
    F: Fn(&[f64]) -> f64,
{
    let n = start.len();
    let mut pts: Vec<Vec<f64>> = Vec::with_capacity(n + 1);
    let mut vals: Vec<f64> = Vec::with_capacity(n + 1);
    pts.push(start.to_vec());
    vals.push(f(start));
    for i in 0..n {
        let mut p = start.to_vec();
        p[i] += step;
        vals.push(f(&p));
        pts.push(p);
    }
    let mut order: Vec<usize> = (0..=n).collect();
    let mut c = vec![0.0; n];
    let mut r = vec![0.0; n];
    let mut e = vec![0.0; n];
    let mut k = vec![0.0; n];

    for _ in 0..max_iter {
        order.sort_by(|&a, &b| vals[a].total_cmp(&vals[b]));
        let best = order[0];
        let worst = order[n];
        let second = order[n - 1];
        if (vals[worst] - vals[best]).abs() < 1e-10 * (1.0 + vals[best].abs()) {
            break;
        }
        c.fill(0.0);
        for &idx in &order[..n] {
            for j in 0..n {
                c[j] += pts[idx][j];
            }
        }
        for cj in &mut c {
            *cj /= n as f64;
        }
        for j in 0..n {
            r[j] = 2.0 * c[j] - pts[worst][j];
        }
        let fr = f(&r);
        if fr < vals[best] {
            for j in 0..n {
                e[j] = 3.0 * c[j] - 2.0 * pts[worst][j];
            }
            let fe = f(&e);
            if fe < fr {
                pts[worst].copy_from_slice(&e);
                vals[worst] = fe;
            } else {
                pts[worst].copy_from_slice(&r);
                vals[worst] = fr;
            }
            continue;
        }
        if fr < vals[second] {
            pts[worst].copy_from_slice(&r);
            vals[worst] = fr;
            continue;
        }
        let mut inside = false;
        if fr < vals[worst] {
            for j in 0..n {
                k[j] = c[j] + 0.5 * (r[j] - c[j]);
            }
        } else {
            inside = true;
            for j in 0..n {
                k[j] = c[j] + 0.5 * (pts[worst][j] - c[j]);
            }
        }
        let fk = f(&k);
        if fk < if inside { vals[worst] } else { fr } {
            pts[worst].copy_from_slice(&k);
            vals[worst] = fk;
            continue;
        }
        for &idx in &order[1..] {
            for j in 0..n {
                pts[idx][j] = pts[best][j] + 0.5 * (pts[idx][j] - pts[best][j]);
            }
            vals[idx] = f(&pts[idx]);
        }
    }
    order.sort_by(|&a, &b| vals[a].total_cmp(&vals[b]));
    (pts[order[0]].clone(), vals[order[0]])
}

pub fn zeros(r: usize, c: usize) -> Vec<Vec<f64>> {
    vec![vec![0.0; c]; r]
}

pub fn identity(n: usize) -> Vec<Vec<f64>> {
    let mut m = zeros(n, n);
    for (i, row) in m.iter_mut().enumerate() {
        row[i] = 1.0;
    }
    m
}

pub fn mat_mul(a: &[Vec<f64>], b: &[Vec<f64>]) -> Vec<Vec<f64>> {
    if a.is_empty() || b.is_empty() {
        return Vec::new();
    }
    let m = a.len();
    let k = b.len();
    let n = b[0].len();
    let mut out = zeros(m, n);
    for i in 0..m {
        for p in 0..k {
            let aip = a[i][p];
            if aip == 0.0 {
                continue;
            }
            for j in 0..n {
                out[i][j] += aip * b[p][j];
            }
        }
    }
    out
}

pub fn mat_vec(a: &[Vec<f64>], x: &[f64]) -> Vec<f64> {
    let mut out = vec![0.0; a.len()];
    for (i, row) in a.iter().enumerate() {
        let mut s = 0.0;
        for (j, &v) in row.iter().enumerate() {
            s += v * x[j];
        }
        out[i] = s;
    }
    out
}

pub fn transpose(a: &[Vec<f64>]) -> Vec<Vec<f64>> {
    if a.is_empty() {
        return Vec::new();
    }
    let m = a.len();
    let n = a[0].len();
    let mut out = zeros(n, m);
    for (i, row) in a.iter().enumerate() {
        for (j, &v) in row.iter().enumerate() {
            out[j][i] = v;
        }
    }
    out
}

pub fn inverse(a: &[Vec<f64>]) -> Option<Vec<Vec<f64>>> {
    let n = a.len();
    let mut aug = vec![vec![0.0; 2 * n]; n];
    for i in 0..n {
        for j in 0..n {
            aug[i][j] = a[i][j];
        }
        aug[i][n + i] = 1.0;
    }
    for col in 0..n {
        let mut piv = col;
        for r in (col + 1)..n {
            if aug[r][col].abs() > aug[piv][col].abs() {
                piv = r;
            }
        }
        if aug[piv][col].abs() < 1e-12 {
            return None;
        }
        aug.swap(col, piv);
        let div = aug[col][col];
        for elem in &mut aug[col] {
            *elem /= div;
        }
        for r in 0..n {
            if r == col {
                continue;
            }
            let f = aug[r][col];
            if f == 0.0 {
                continue;
            }
            let piv_row = aug[col].clone();
            for j in 0..(2 * n) {
                aug[r][j] -= f * piv_row[j];
            }
        }
    }
    let mut out = zeros(n, n);
    for i in 0..n {
        out[i].copy_from_slice(&aug[i][n..]);
    }
    Some(out)
}

pub fn cholesky(a: &[Vec<f64>]) -> Option<Vec<Vec<f64>>> {
    let n = a.len();
    let mut l = zeros(n, n);
    for i in 0..n {
        for j in 0..=i {
            let mut s = a[i][j];
            for k in 0..j {
                s -= l[i][k] * l[j][k];
            }
            if i == j {
                if s <= 0.0 {
                    return None;
                }
                l[i][i] = s.sqrt();
            } else {
                l[i][j] = s / l[j][j];
            }
        }
    }
    Some(l)
}

pub fn chol_solve(l: &[Vec<f64>], b: &[f64]) -> Vec<f64> {
    let n = l.len();
    let mut y = vec![0.0; n];
    for i in 0..n {
        let mut s = b[i];
        for k in 0..i {
            s -= l[i][k] * y[k];
        }
        y[i] = s / l[i][i];
    }
    let mut x = vec![0.0; n];
    for i in (0..n).rev() {
        let mut s = y[i];
        for k in (i + 1)..n {
            s -= l[k][i] * x[k];
        }
        x[i] = s / l[i][i];
    }
    x
}

pub type OlsResult = (Vec<f64>, Vec<f64>, Vec<Vec<f64>>);

pub fn ols(x: &[Vec<f64>], y: &[f64]) -> Option<OlsResult> {
    if x.is_empty() {
        return None;
    }
    let k = x[0].len();
    let mut xtx = zeros(k, k);
    let mut xty = vec![0.0; k];
    for (i, row) in x.iter().enumerate() {
        for a in 0..k {
            xty[a] += row[a] * y[i];
            for b in 0..k {
                xtx[a][b] += row[a] * row[b];
            }
        }
    }
    let xtx_inv = inverse(&xtx)?;
    let beta = mat_vec(&xtx_inv, &xty);
    let mut resid = vec![0.0; y.len()];
    for (i, row) in x.iter().enumerate() {
        let mut p = 0.0;
        for a in 0..k {
            p += row[a] * beta[a];
        }
        resid[i] = y[i] - p;
    }
    Some((beta, resid, xtx_inv))
}

pub fn sym_eigen(a: &[Vec<f64>]) -> (Vec<f64>, Vec<Vec<f64>>) {
    let n = a.len();
    let mut m = a.to_vec();
    let mut v = identity(n);
    for _sweep in 0..100 {
        let mut off = 0.0;
        for (i, row) in m.iter().enumerate() {
            for &val in &row[(i + 1)..n] {
                off += val * val;
            }
        }
        if off < 1e-20 {
            break;
        }
        for p in 0..n {
            for q in (p + 1)..n {
                if m[p][q].abs() < 1e-15 {
                    continue;
                }
                let theta = (m[q][q] - m[p][p]) / (2.0 * m[p][q]);
                let t = 1.0f64.copysign(theta) / (theta.abs() + (theta * theta + 1.0).sqrt());
                let c = 1.0 / (t * t + 1.0).sqrt();
                let s = t * c;
                for row in &mut m {
                    let mkp = row[p];
                    let mkq = row[q];
                    row[p] = c * mkp - s * mkq;
                    row[q] = s * mkp + c * mkq;
                }
                for k in 0..n {
                    let mpk = m[p][k];
                    let mqk = m[q][k];
                    m[p][k] = c * mpk - s * mqk;
                    m[q][k] = s * mpk + c * mqk;
                }
                for row in &mut v {
                    let vkp = row[p];
                    let vkq = row[q];
                    row[p] = c * vkp - s * vkq;
                    row[q] = s * vkp + c * vkq;
                }
            }
        }
    }
    let mut vals: Vec<f64> = (0..n).map(|i| m[i][i]).collect();
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| vals[b].total_cmp(&vals[a]));
    let sorted_vals: Vec<f64> = order.iter().map(|&idx| vals[idx]).collect();
    let mut vecs = zeros(n, n);
    for (col, &idx) in order.iter().enumerate() {
        for r in 0..n {
            vecs[r][col] = v[r][idx];
        }
    }
    vals = sorted_vals;
    (vals, vecs)
}
