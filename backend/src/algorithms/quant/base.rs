use std::f64::consts::{FRAC_1_SQRT_2, PI};

pub fn erf_approx(x: f64) -> f64 {
    let sign = if x < 0.0 { -1.0 } else { 1.0 };
    let ax = x.abs();
    let t = 1.0 / (1.0 + 0.3275911 * ax);
    let y = 1.0
        - (((((1.061405429 * t - 1.453152027) * t + 1.421413741) * t - 0.284496736) * t
            + 0.254829592)
            * t)
            * (-ax * ax).exp();
    sign * y
}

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
        return if s == 0.0 {
            f64::INFINITY
        } else {
            PI.ln() - s.abs().ln() - lgamma(1.0 - x)
        };
    }
    let z = x - 1.0;
    let a = COEF[0]
        + COEF[1..]
            .iter()
            .enumerate()
            .map(|(i, &c)| c / (z + (i + 1) as f64))
            .sum::<f64>();
    let t = z + 7.5;
    0.5 * (2.0 * PI).ln() + (z + 0.5) * t.ln() - t + a.ln()
}

#[inline]
pub fn sum(xs: &[f64]) -> f64 {
    xs.iter().copied().sum()
}

#[inline]
pub fn mean(xs: &[f64]) -> f64 {
    if xs.is_empty() {
        0.0
    } else {
        sum(xs) / xs.len() as f64
    }
}

#[inline]
pub fn var(xs: &[f64]) -> f64 {
    if xs.len() < 2 {
        return 0.0;
    }
    let m = mean(xs);
    xs.iter().map(|&v| (v - m) * (v - m)).sum::<f64>() / (xs.len() - 1) as f64
}

#[inline]
pub fn std_dev(xs: &[f64]) -> f64 {
    var(xs).sqrt()
}

pub fn quantile(xs: &[f64], q: f64) -> f64 {
    let n = xs.len();
    if n == 0 {
        return 0.0;
    }
    let mut s = xs.to_vec();
    let pos = q * (n - 1) as f64;
    let lo = pos as usize;
    let hi = (lo + 1).min(n - 1);
    let (_, &mut lo_v, right) = s.select_nth_unstable_by(lo, f64::total_cmp);
    if hi == lo {
        return lo_v;
    }
    let hi_v = right.iter().copied().min_by(f64::total_cmp).unwrap_or(lo_v);
    lo_v + (pos - lo as f64) * (hi_v - lo_v)
}

pub fn corr(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len().min(b.len());
    if n < 2 {
        return 0.0;
    }
    let (ma, mb) = (mean(&a[..n]), mean(&b[..n]));
    let (mut num, mut da, mut db) = (0.0, 0.0, 0.0);
    for (&av, &bv) in a[..n].iter().zip(&b[..n]) {
        let (xa, xb) = (av - ma, bv - mb);
        num += xa * xb;
        da += xa * xa;
        db += xb * xb;
    }
    let den = (da * db).sqrt();
    if den == 0.0 { 0.0 } else { num / den }
}

#[inline]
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
    const P_LOW: f64 = 0.02425;
    if !(P_LOW..=1.0 - P_LOW).contains(&p) {
        let q = (-2.0 * (if p < P_LOW { p } else { 1.0 - p }).ln()).sqrt();
        let v = (((((C[0] * q + C[1]) * q + C[2]) * q + C[3]) * q + C[4]) * q + C[5])
            / ((((D[0] * q + D[1]) * q + D[2]) * q + D[3]) * q + 1.0);
        return if p < P_LOW { v } else { -v };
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

#[inline]
pub fn round_to(v: f64, d: i32) -> f64 {
    if !v.is_finite() {
        return 0.0;
    }
    let scale = 10f64.powi(d);
    (v * scale).round() / scale
}

pub fn minimize<F>(mut f: F, start: &[f64], step: f64, max_iter: usize) -> (Vec<f64>, f64)
where
    F: FnMut(&[f64]) -> f64,
{
    let n = start.len();
    let mut pts = vec![0.0; (n + 1) * n];
    let mut vals = Vec::with_capacity(n + 1);
    pts[..n].copy_from_slice(start);
    vals.push(f(start));
    for i in 0..n {
        let base = (i + 1) * n;
        pts[base..base + n].copy_from_slice(start);
        pts[base + i] += step;
        vals.push(f(&pts[base..base + n]));
    }
    let mut order: Vec<usize> = (0..=n).collect();
    let mut work = vec![0.0; 4 * n];
    let (c, rest) = work.split_at_mut(n);
    let (r, rest) = rest.split_at_mut(n);
    let (e, k) = rest.split_at_mut(n);

    for _ in 0..max_iter {
        order.sort_by(|&a, &b| vals[a].total_cmp(&vals[b]));
        let (best, second, worst) = (order[0], order[n - 1], order[n]);
        if (vals[worst] - vals[best]).abs() < 1e-10 * (1.0 + vals[best].abs()) {
            break;
        }
        c.fill(0.0);
        for &idx in &order[..n] {
            let p = &pts[idx * n..(idx + 1) * n];
            for j in 0..n {
                c[j] += p[j];
            }
        }
        let inv_n = 1.0 / n as f64;
        for cj in c.iter_mut() {
            *cj *= inv_n;
        }
        let wb = worst * n;
        for j in 0..n {
            r[j] = 2.0 * c[j] - pts[wb + j];
        }
        let fr = f(r);
        if fr < vals[best] {
            for j in 0..n {
                e[j] = 3.0 * c[j] - 2.0 * pts[wb + j];
            }
            let fe = f(e);
            if fe < fr {
                pts[wb..wb + n].copy_from_slice(e);
                vals[worst] = fe;
            } else {
                pts[wb..wb + n].copy_from_slice(r);
                vals[worst] = fr;
            }
            continue;
        }
        if fr < vals[second] {
            pts[wb..wb + n].copy_from_slice(r);
            vals[worst] = fr;
            continue;
        }
        let inside = fr >= vals[worst];
        if inside {
            for j in 0..n {
                k[j] = c[j] + 0.5 * (pts[wb + j] - c[j]);
            }
        } else {
            for j in 0..n {
                k[j] = c[j] + 0.5 * (r[j] - c[j]);
            }
        }
        let fk = f(k);
        if fk < if inside { vals[worst] } else { fr } {
            pts[wb..wb + n].copy_from_slice(k);
            vals[worst] = fk;
            continue;
        }
        let bb = best * n;
        for &idx in &order[1..] {
            let ib = idx * n;
            for j in 0..n {
                pts[ib + j] = pts[bb + j] + 0.5 * (pts[ib + j] - pts[bb + j]);
            }
            vals[idx] = f(&pts[ib..ib + n]);
        }
    }
    order.sort_by(|&a, &b| vals[a].total_cmp(&vals[b]));
    let best = order[0];
    (pts[best * n..(best + 1) * n].to_vec(), vals[best])
}

#[inline]
pub fn zeros(r: usize, c: usize) -> Vec<Vec<f64>> {
    vec![vec![0.0; c]; r]
}

#[inline]
pub fn unflatten(flat: &[f64], rows: usize, cols: usize) -> Vec<Vec<f64>> {
    (0..rows)
        .map(|i| flat[i * cols..(i + 1) * cols].to_vec())
        .collect()
}

pub fn mat_vec(a: &[Vec<f64>], x: &[f64]) -> Vec<f64> {
    a.iter()
        .map(|row| row.iter().zip(x).map(|(&v, &xv)| v * xv).sum())
        .collect()
}

/// Invert `n x n` matrix stored row-major in `a` into `inv_out`, reusing `aug` (len >= `2 * n * n`).
pub fn flat_inverse_into(a: &[f64], n: usize, inv_out: &mut [f64], aug: &mut [f64]) -> bool {
    let w = 2 * n;
    aug[..n * w].fill(0.0);
    for i in 0..n {
        aug[i * w..i * w + n].copy_from_slice(&a[i * n..(i + 1) * n]);
        aug[i * w + n + i] = 1.0;
    }
    for col in 0..n {
        let mut piv = col;
        let mut piv_val = aug[col * w + col].abs();
        for r in (col + 1)..n {
            let v = aug[r * w + col].abs();
            if v > piv_val {
                piv_val = v;
                piv = r;
            }
        }
        if piv_val < 1e-12 {
            return false;
        }
        if piv != col {
            let (lo, hi) = aug.split_at_mut(piv * w);
            lo[col * w..col * w + w].swap_with_slice(&mut hi[..w]);
        }
        let inv_diag = 1.0 / aug[col * w + col];
        for elem in &mut aug[col * w..col * w + w] {
            *elem *= inv_diag;
        }
        let (before, after) = aug.split_at_mut((col + 1) * w);
        let (before_rows, piv_row) = before.split_at_mut(col * w);
        for row in before_rows.chunks_exact_mut(w).chain(after.chunks_exact_mut(w)) {
            let f = row[col];
            if f == 0.0 {
                continue;
            }
            for (rj, &pj) in row.iter_mut().zip(piv_row.iter()) {
                *rj -= f * pj;
            }
        }
    }
    for i in 0..n {
        inv_out[i * n..(i + 1) * n].copy_from_slice(&aug[i * w + n..(i + 1) * w]);
    }
    true
}

pub fn inverse(a: &[Vec<f64>]) -> Option<Vec<Vec<f64>>> {
    let n = a.len();
    let mut flat = vec![0.0; n * n];
    for (i, row) in a.iter().enumerate() {
        flat[i * n..(i + 1) * n].copy_from_slice(&row[..n]);
    }
    let mut inv = vec![0.0; n * n];
    let mut aug = vec![0.0; 2 * n * n];
    flat_inverse_into(&flat, n, &mut inv, &mut aug).then(|| unflatten(&inv, n, n))
}

/// Cholesky decomposition `L L^T = A` into pre-zeroed `l` (len >= `n * n`).
pub fn flat_cholesky_into(a: &[f64], n: usize, l: &mut [f64]) -> bool {
    l[..n * n].fill(0.0);
    for i in 0..n {
        for j in 0..=i {
            let mut s = a[i * n + j];
            for k in 0..j {
                s -= l[i * n + k] * l[j * n + k];
            }
            if i == j {
                if s <= 0.0 {
                    return false;
                }
                l[i * n + i] = s.sqrt();
            } else {
                l[i * n + j] = s / l[j * n + j];
            }
        }
    }
    true
}

pub fn flat_chol_solve_into(l: &[f64], n: usize, b: &[f64], y: &mut [f64], x: &mut [f64]) {
    for i in 0..n {
        let mut s = b[i];
        for k in 0..i {
            s -= l[i * n + k] * y[k];
        }
        y[i] = s / l[i * n + i];
    }
    for i in (0..n).rev() {
        let mut s = y[i];
        for k in (i + 1)..n {
            s -= l[k * n + i] * x[k];
        }
        x[i] = s / l[i * n + i];
    }
}

pub fn sym_eigen(a: &[Vec<f64>]) -> (Vec<f64>, Vec<Vec<f64>>) {
    let n = a.len();
    let mut m = vec![0.0; n * n];
    let mut v = vec![0.0; n * n];
    for i in 0..n {
        m[i * n..(i + 1) * n].copy_from_slice(&a[i][..n]);
        v[i * n + i] = 1.0;
    }
    for _sweep in 0..100 {
        let mut off = 0.0;
        for i in 0..n {
            for &val in &m[i * n + i + 1..(i + 1) * n] {
                off += val * val;
            }
        }
        if off < 1e-20 {
            break;
        }
        for p in 0..n {
            for q in (p + 1)..n {
                let mpq = m[p * n + q];
                if mpq.abs() < 1e-15 {
                    continue;
                }
                let theta = (m[q * n + q] - m[p * n + p]) / (2.0 * mpq);
                let t = 1.0f64.copysign(theta) / (theta.abs() + (theta * theta + 1.0).sqrt());
                let c = 1.0 / (t * t + 1.0).sqrt();
                let s = t * c;
                for row in m.chunks_exact_mut(n) {
                    let (mp, mq) = (row[p], row[q]);
                    row[p] = c * mp - s * mq;
                    row[q] = s * mp + c * mq;
                }
                for k in 0..n {
                    let (mpk, mqk) = (m[p * n + k], m[q * n + k]);
                    m[p * n + k] = c * mpk - s * mqk;
                    m[q * n + k] = s * mpk + c * mqk;
                }
                for row in v.chunks_exact_mut(n) {
                    let (vp, vq) = (row[p], row[q]);
                    row[p] = c * vp - s * vq;
                    row[q] = s * vp + c * vq;
                }
            }
        }
    }
    let vals: Vec<f64> = (0..n).map(|i| m[i * n + i]).collect();
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| vals[b].total_cmp(&vals[a]));
    let sorted_vals = order.iter().map(|&idx| vals[idx]).collect();
    let mut vecs = zeros(n, n);
    for (col, &idx) in order.iter().enumerate() {
        for r in 0..n {
            vecs[r][col] = v[r * n + idx];
        }
    }
    (sorted_vals, vecs)
}

#[inline]
pub fn sigmoid(x: f64) -> f64 {
    1.0 / (1.0 + (-x).exp())
}
