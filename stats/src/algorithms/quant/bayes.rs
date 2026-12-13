use std::f64::consts::{LN_2, PI};

use rustc_hash::FxHashMap;
use serde::Serialize;

use super::base::{
    flat_chol_solve_into, flat_cholesky_into, flat_inverse_into, digamma, mean, minimize,
    norm_cdf, quantile, round_to, std_dev, sum, var,
};
use crate::algorithms::rng::Rng;

#[derive(Clone, Copy, Debug)]
pub struct PayObs {
    pub days: f64,
    pub open: bool,
    pub due: f64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PayFit {
    pub paid: usize,
    pub open: usize,
    pub median: f64,
    pub median_low: f64,
    pub median_high: f64,
    pub within30: f64,
    #[serde(rename = "within30Low")]
    pub within30_lo: f64,
    #[serde(rename = "within30High")]
    pub within30_hi: f64,
    pub collect30: f64,
    pub open_due: f64,
    pub accept: f64,
    #[serde(rename = "rhat")]
    pub r_hat: f64,
    pub samples: usize,
    #[serde(rename = "posteriorMu")]
    pub posterior_m: f64,
    #[serde(rename = "posteriorSigma")]
    pub posterior_s: f64,
}

struct PayStats {
    n: f64,
    s1: f64,
    s2: f64,
    open: Vec<(f64, f64)>,
}

fn pay_log_post(st: &PayStats, mu: f64, ls: f64) -> f64 {
    let s = ls.exp();
    let inv_s = 1.0 / s;
    let dmu = (mu - 15.0f64.ln()) * 0.5;
    let mut lp = -0.5 * dmu * dmu - 0.5 * ls * ls
        - st.n * ls
        - (st.s2 - 2.0 * mu * st.s1 + st.n * mu * mu) / (2.0 * s * s);
    for &(l, c) in &st.open {
        lp += c * (1.0 - norm_cdf((l - mu) * inv_s)).max(1e-300).ln();
    }
    lp
}

fn r_hat(chains: &[Vec<[f64; 2]>]) -> f64 {
    let m = chains.len() as f64;
    let n = chains[0].len() as f64;
    let mut means = Vec::with_capacity(chains.len());
    let mut w = 0.0;
    for ch in chains {
        let mu = ch.iter().map(|d| d[0]).sum::<f64>() / n;
        let ss: f64 = ch.iter().map(|d| (d[0] - mu) * (d[0] - mu)).sum();
        means.push(mu);
        w += ss / (n - 1.0).max(1.0);
    }
    w /= m;
    if w == 0.0 {
        return 1.0;
    }
    let b = n * var(&means);
    let vhat = (n - 1.0) / n * w + b / n;
    (vhat / w).sqrt()
}

pub fn pay_times(obs: &[PayObs], seed: u64) -> PayFit {
    let mut f = PayFit::default();
    let mut logs = Vec::new();
    let mut open_map: FxHashMap<u64, f64> = FxHashMap::default();
    let mut due_map: FxHashMap<u64, f64> = FxHashMap::default();
    let (mut n_paid, mut s1, mut s2) = (0.0, 0.0, 0.0);
    for o in obs {
        let l = (o.days + 1.0).ln();
        if o.open {
            f.open += 1;
            f.open_due += o.due;
            *open_map.entry(l.to_bits()).or_default() += 1.0;
            if o.due > 0.0 {
                *due_map.entry(o.days.to_bits()).or_default() += o.due;
            }
        } else {
            f.paid += 1;
            n_paid += 1.0;
            s1 += l;
            s2 += l * l;
            logs.push(l);
        }
    }
    let st = PayStats {
        n: n_paid,
        s1,
        s2,
        open: open_map
            .into_iter()
            .map(|(k, v)| (f64::from_bits(k), v))
            .collect(),
    };
    let open_due_groups: Vec<(f64, f64, f64)> = due_map
        .into_iter()
        .map(|(k, due)| {
            let days = f64::from_bits(k);
            ((days + 1.0).ln(), (days + 31.0).ln(), due)
        })
        .collect();

    const ITERS: usize = 12000;
    const BURN: usize = 4000;
    const CHAINS: usize = 2;
    let start_mu = mean(&logs);
    let start_ls = std_dev(&logs).max(0.3).ln();
    let mut draws: Vec<Vec<[f64; 2]>> = (0..CHAINS)
        .map(|_| Vec::with_capacity(ITERS - BURN))
        .collect();
    let (mut accepted, mut total) = (0usize, 0usize);

    for ch in 0..CHAINS {
        let mut rng = Rng::new(seed.wrapping_add((ch as u64) * 7919));
        let mut mu = start_mu + ch as f64 * 0.5 - 0.25;
        let mut ls = start_ls;
        let mut lp = pay_log_post(&st, mu, ls);
        let mut step = [0.3, 0.2];
        let mut acc = 0usize;
        for it in 0..ITERS {
            let pm = mu + step[0] * rng.norm_float64();
            let pl = ls + step[1] * rng.norm_float64();
            let np = pay_log_post(&st, pm, pl);
            if rng.float64().ln() < np - lp {
                mu = pm;
                ls = pl;
                lp = np;
                acc += 1;
            }
            if it < BURN && (it + 1) % 200 == 0 {
                let scale = (acc as f64 / 200.0 - 0.35).exp();
                step[0] *= scale;
                step[1] *= scale;
                acc = 0;
            }
            if it >= BURN {
                let cur = [mu, ls];
                draws[ch].push(cur);
                total += 1;
                if it > BURN {
                    let prev = draws[ch][draws[ch].len() - 2];
                    if (cur[0] - prev[0]).abs() > 0.0 || (cur[1] - prev[1]).abs() > 0.0 {
                        accepted += 1;
                    }
                }
            }
        }
    }

    f.accept = round_to(accepted as f64 / total.saturating_sub(CHAINS).max(1) as f64, 3);
    f.r_hat = round_to(r_hat(&draws), 4);
    let ln31 = 31.0f64.ln();
    let mut medians = Vec::with_capacity((ITERS - BURN) * CHAINS / 4 + 2);
    let mut within = Vec::with_capacity(medians.capacity());
    let (mut collect, mut sum_mu, mut sum_sig, mut cnt_all) = (0.0, 0.0, 0.0, 0usize);
    for ch in &draws {
        for (i, &[mu, ls]) in ch.iter().enumerate() {
            let s = ls.exp();
            sum_mu += mu;
            sum_sig += s;
            cnt_all += 1;
            if i % 4 != 0 {
                continue;
            }
            let inv_s = 1.0 / s;
            medians.push(mu.exp() - 1.0);
            within.push(norm_cdf((ln31 - mu) * inv_s));
            for &(l1, l31, due) in &open_due_groups {
                let s_now = 1.0 - norm_cdf((l1 - mu) * inv_s);
                if s_now > 1e-12 {
                    let s_later = 1.0 - norm_cdf((l31 - mu) * inv_s);
                    collect += due * (s_now - s_later) / s_now;
                }
            }
        }
    }
    f.samples = medians.len();
    f.median = round_to(mean(&medians), 2);
    f.median_low = round_to(quantile(&medians, 0.05), 2);
    f.median_high = round_to(quantile(&medians, 0.95), 2);
    f.within30 = round_to(mean(&within), 3);
    f.within30_lo = round_to(quantile(&within, 0.05), 3);
    f.within30_hi = round_to(quantile(&within, 0.95), 3);
    f.collect30 = round_to(collect / f.samples.max(1) as f64, 0);
    let inv_all = if cnt_all > 0 { 1.0 / cnt_all as f64 } else { 0.0 };
    f.posterior_m = round_to(sum_mu * inv_all, 4);
    f.posterior_s = round_to(sum_sig * inv_all, 4);
    f
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RateFit {
    pub days: usize,
    pub events: f64,
    pub rate: f64,
    pub low: f64,
    pub high: f64,
    pub weekday: Vec<f64>,
    pub at_least_one: f64,
    pub week: f64,
    pub week_low: f64,
    pub week_high: f64,
    pub busiest: usize,
    pub busiest_p: f64,
}

fn gamma_draw(rng: &mut Rng, shape: f64, rate: f64) -> f64 {
    if shape < 1.0 {
        return gamma_draw(rng, shape + 1.0, rate) * rng.float64().max(1e-15).powf(1.0 / shape);
    }
    let d = shape - 1.0 / 3.0;
    let c = 1.0 / (9.0 * d).sqrt();
    loop {
        let x = rng.norm_float64();
        let v = 1.0 + c * x;
        if v <= 0.0 {
            continue;
        }
        let v = v * v * v;
        let u = rng.float64().max(1e-15);
        if u.ln() < 0.5 * x * x + d - d * v + d * v.ln() {
            return d * v / rate;
        }
    }
}

fn poisson_draw(rng: &mut Rng, lam: f64) -> f64 {
    if lam > 30.0 {
        return (lam + lam.sqrt() * rng.norm_float64()).round().max(0.0);
    }
    let l = (-lam).exp();
    let (mut k, mut p) = (0.0, 1.0);
    loop {
        p *= rng.float64();
        if p <= l {
            return k;
        }
        k += 1.0;
    }
}

pub fn gamma_poisson(counts: &[f64], weekdays: &[usize], tomorrow: usize, seed: u64) -> RateFit {
    const A0: f64 = 0.5;
    const B0: f64 = 0.1;
    let events = sum(counts);
    let mut f = RateFit {
        days: counts.len(),
        events,
        rate: round_to((A0 + events) / (B0 + counts.len() as f64), 3),
        ..Default::default()
    };
    let (a, b) = (A0 + events, B0 + counts.len() as f64);
    let mut rng = Rng::new(seed);
    let draws: Vec<f64> = (0..4000).map(|_| gamma_draw(&mut rng, a, b)).collect();
    f.low = round_to(quantile(&draws, 0.05), 3);
    f.high = round_to(quantile(&draws, 0.95), 3);

    let (mut wa, mut wb) = ([A0; 7], [B0; 7]);
    for (&c, &wd_raw) in counts.iter().zip(weekdays) {
        let wd = wd_raw % 7;
        wa[wd] += c;
        wb[wd] += 1.0;
    }
    f.weekday = Vec::with_capacity(7);
    for i in 0..7 {
        let r = round_to(wa[i] / wb[i], 3);
        f.weekday.push(r);
        if r > f.weekday[f.busiest] {
            f.busiest = i;
        }
    }
    let tm = tomorrow % 7;
    f.at_least_one = round_to(1.0 - (wb[tm] / (wb[tm] + 1.0)).powf(wa[tm]), 3);
    let mut week = Vec::with_capacity(2000);
    let mut wins = 0usize;
    for _ in 0..2000 {
        let (mut top, mut top_day, mut w_tot) = (-1.0, 0usize, 0.0);
        for d in 0..7 {
            let lam = gamma_draw(&mut rng, wa[d], wb[d]);
            w_tot += poisson_draw(&mut rng, lam);
            if lam > top {
                top = lam;
                top_day = d;
            }
        }
        week.push(w_tot);
        wins += usize::from(top_day == f.busiest);
    }
    f.week = round_to(mean(&week), 2);
    f.week_low = quantile(&week, 0.05);
    f.week_high = quantile(&week, 0.95);
    f.busiest_p = round_to(wins as f64 / 2000.0, 3);
    f
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Segment {
    pub share: f64,
    pub centre: Vec<f64>,
    pub size: usize,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VbFit {
    pub start: usize,
    pub kept: usize,
    pub segments: Vec<Segment>,
    pub bound: f64,
    pub iter: usize,
    #[serde(skip)]
    pub labels: Vec<i32>,
}

fn flat_det(a: &[f64], d: usize, l: &mut [f64]) -> f64 {
    if !flat_cholesky_into(a, d, l) {
        return 0.0;
    }
    let mut p = 1.0;
    for i in 0..d {
        let d_ii = l[i * d + i];
        p *= d_ii * d_ii;
    }
    p
}

fn flat_quad(a: &[f64], v: &[f64], d: usize) -> f64 {
    let mut s = 0.0;
    for i in 0..d {
        let vi = v[i];
        let row = &a[i * d..(i + 1) * d];
        s += vi * row.iter().zip(v).map(|(&aij, &vj)| aij * vj).sum::<f64>();
    }
    s
}

pub fn vbgmm(points: &[Vec<f64>], k: usize, seed: u64) -> VbFit {
    if points.is_empty() || points[0].is_empty() || k == 0 {
        return VbFit::default();
    }
    let (n, d) = (points.len(), points[0].len());
    let mut mean_col = vec![0.0; d];
    let mut sd_col = vec![0.0; d];
    for p in points {
        for j in 0..d {
            mean_col[j] += p[j];
        }
    }
    for j in 0..d {
        mean_col[j] /= n as f64;
    }
    for p in points {
        for j in 0..d {
            let diff = p[j] - mean_col[j];
            sd_col[j] += diff * diff;
        }
    }
    let denom_sd = (n.saturating_sub(1)).max(1) as f64;
    for j in 0..d {
        sd_col[j] = if n < 2 {
            1e-9
        } else {
            (sd_col[j] / denom_sd).sqrt().max(1e-9)
        };
    }

    let mut x = vec![0.0; n * d];
    for (i, p) in points.iter().enumerate() {
        for j in 0..d {
            x[i * d + j] = (p[j] - mean_col[j]) / sd_col[j];
        }
    }
    const ALPHA0: f64 = 1e-3;
    const BETA0: f64 = 1.0;
    let nu0 = d as f64;

    let mut rng = Rng::new(seed);
    let mut r = vec![0.0; n * k];
    let mut centres = Vec::with_capacity(k * d);
    let first = rng.intn(n);
    centres.extend_from_slice(&x[first * d..(first + 1) * d]);
    let mut dist = vec![0.0; n];
    for nc in 1..k {
        let mut tot = 0.0;
        for i in 0..n {
            let xi = &x[i * d..(i + 1) * d];
            let mut best = f64::INFINITY;
            for c in 0..nc {
                let ce = &centres[c * d..(c + 1) * d];
                let s: f64 = xi.iter().zip(ce).map(|(&a, &b)| (a - b) * (a - b)).sum();
                best = best.min(s);
            }
            dist[i] = best;
            tot += best;
        }
        let u = rng.float64() * tot;
        let mut acc = 0.0;
        let mut pick = n - 1;
        for (i, &di) in dist.iter().enumerate() {
            acc += di;
            if acc >= u {
                pick = i;
                break;
            }
        }
        centres.extend_from_slice(&x[pick * d..(pick + 1) * d]);
    }
    for i in 0..n {
        let xi = &x[i * d..(i + 1) * d];
        let (mut best, mut arg) = (f64::INFINITY, 0usize);
        for c in 0..k {
            let ce = &centres[c * d..(c + 1) * d];
            let s: f64 = xi.iter().zip(ce).map(|(&a, &b)| (a - b) * (a - b)).sum();
            if s < best {
                best = s;
                arg = c;
            }
        }
        r[i * k + arg] = 1.0;
    }

    let dd = d * d;
    let mut alpha = vec![0.0; k];
    let mut beta = vec![0.0; k];
    let mut nu = vec![0.0; k];
    let mut m = vec![0.0; k * d];
    let mut w = vec![0.0; k * dd];
    for c in 0..k {
        for j in 0..d {
            w[c * dd + j * d + j] = 1.0;
        }
    }
    let mut fit = VbFit {
        start: k,
        ..Default::default()
    };
    let mut prev_bound = f64::NEG_INFINITY;

    let (mut xbar, mut s_mat, mut w_inv) = (vec![0.0; d], vec![0.0; dd], vec![0.0; dd]);
    let (mut aug, mut chol_buf) = (vec![0.0; 2 * dd], vec![0.0; dd]);
    let (mut log_pi, mut log_lam) = (vec![0.0; k], vec![0.0; k]);
    let (mut lr, mut diff) = (vec![0.0; k], vec![0.0; d]);

    for it in 0..300 {
        fit.iter = it + 1;
        for c in 0..k {
            let mut nk = 0.0;
            xbar.fill(0.0);
            for i in 0..n {
                let ric = r[i * k + c];
                nk += ric;
                let xi = &x[i * d..(i + 1) * d];
                for j in 0..d {
                    xbar[j] += ric * xi[j];
                }
            }
            let inv_nk = 1.0 / nk.max(1e-10);
            for xbj in &mut xbar {
                *xbj *= inv_nk;
            }
            s_mat.fill(0.0);
            for i in 0..n {
                let ric = r[i * k + c];
                let xi = &x[i * d..(i + 1) * d];
                for a in 0..d {
                    let da = ric * (xi[a] - xbar[a]);
                    for b in 0..d {
                        s_mat[a * d + b] += da * (xi[b] - xbar[b]);
                    }
                }
            }
            alpha[c] = ALPHA0 + nk;
            beta[c] = BETA0 + nk;
            nu[c] = nu0 + nk;
            let mc = &mut m[c * d..(c + 1) * d];
            for j in 0..d {
                mc[j] = (nk * xbar[j]) / beta[c];
            }
            let coef = BETA0 * nk / (BETA0 + nk);
            w_inv.copy_from_slice(&s_mat);
            for a in 0..d {
                w_inv[a * d + a] += 1.0;
                for b in 0..d {
                    w_inv[a * d + b] += coef * xbar[a] * xbar[b];
                }
            }
            let wc = &mut w[c * dd..(c + 1) * dd];
            if !flat_inverse_into(&w_inv, d, wc, &mut aug) {
                wc.fill(0.0);
                for j in 0..d {
                    wc[j * d + j] = 1.0;
                }
            }
        }

        let dig_asum = digamma(alpha.iter().sum());
        for c in 0..k {
            log_pi[c] = digamma(alpha[c]) - dig_asum;
            let mut l = d as f64 * LN_2;
            for j in 1..=d {
                l += digamma((nu[c] + 1.0 - j as f64) * 0.5);
            }
            l += flat_det(&w[c * dd..(c + 1) * dd], d, &mut chol_buf)
                .max(1e-300)
                .ln();
            log_lam[c] = l;
        }

        let mut bound = 0.0;
        for i in 0..n {
            let xi = &x[i * d..(i + 1) * d];
            let mut mx = f64::NEG_INFINITY;
            for c in 0..k {
                let mc = &m[c * d..(c + 1) * d];
                for j in 0..d {
                    diff[j] = xi[j] - mc[j];
                }
                let q = flat_quad(&w[c * dd..(c + 1) * dd], &diff, d);
                lr[c] = log_pi[c] + 0.5 * log_lam[c] - d as f64 / (2.0 * beta[c])
                    - nu[c] * 0.5 * q;
                mx = mx.max(lr[c]);
            }
            let mut s = 0.0;
            for lrc in &mut lr {
                *lrc = (*lrc - mx).exp();
                s += *lrc;
            }
            let inv_s = 1.0 / s;
            let ri = &mut r[i * k..(i + 1) * k];
            for c in 0..k {
                ri[c] = lr[c] * inv_s;
            }
            bound += mx + s.ln();
        }
        fit.bound = round_to(bound, 3);
        if (bound - prev_bound).abs() < 1e-6 * bound.abs() {
            break;
        }
        prev_bound = bound;
    }

    let a_sum: f64 = alpha.iter().sum();
    let mut comps: Vec<(usize, f64)> = (0..k)
        .filter_map(|c| {
            let sh = alpha[c] / a_sum;
            (sh > 0.02).then_some((c, sh))
        })
        .collect();
    comps.sort_by(|a, b| b.1.total_cmp(&a.1));

    let mut index_map = vec![usize::MAX; k];
    for (i, &(c, sh)) in comps.iter().enumerate() {
        index_map[c] = i;
        let mc = &m[c * d..(c + 1) * d];
        fit.segments.push(Segment {
            share: round_to(sh, 3),
            centre: (0..d)
                .map(|j| round_to(mc[j] * sd_col[j] + mean_col[j], 3))
                .collect(),
            size: 0,
        });
    }
    fit.kept = comps.len();
    fit.labels = vec![-1; n];
    for i in 0..n {
        let ri = &r[i * k..(i + 1) * k];
        let mut arg = 0usize;
        for c in 1..k {
            if ri[c] > ri[arg] {
                arg = c;
            }
        }
        let s_idx = index_map[arg];
        if s_idx != usize::MAX {
            fit.labels[i] = s_idx as i32;
            fit.segments[s_idx].size += 1;
        }
    }
    fit
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpFit {
    pub n: usize,
    pub length_days: f64,
    pub signal_sd: f64,
    pub noise_sd: f64,
    pub log_ml: f64,
    pub at: Vec<f64>,
    pub mean: Vec<f64>,
    pub low: Vec<f64>,
    pub high: Vec<f64>,
    pub now: f64,
    pub now_sd: f64,
    pub ahead: f64,
    pub ahead_sd: f64,
    pub last_reading: f64,
}

#[inline]
fn gp_kernel(a: f64, b: f64, l: f64, sf2: f64) -> f64 {
    sf2 * (-(a - b) * (a - b) / (2.0 * l * l)).exp()
}

pub fn gp(days: &[f64], values: &[f64], today: f64) -> GpFit {
    let raw_n = days.len().min(values.len());
    let (days, values, n) = if raw_n > 120 {
        let start = raw_n - 120;
        (&days[start..start + 120], &values[start..start + 120], 120)
    } else {
        (&days[..raw_n], &values[..raw_n], raw_n)
    };
    if n == 0 {
        return GpFit::default();
    }
    let ym = mean(values);
    let ys = std_dev(values).max(1e-9);
    let y: Vec<f64> = values.iter().map(|&v| (v - ym) / ys).collect();
    let span = (days[n - 1] - days[0]).max(1.0);

    // Precompute -0.5 * (days[i] - days[j])^2 on the lower triangle used by Cholesky.
    let mut neg_half_d2 = vec![0.0; n * n];
    for i in 0..n {
        for j in 0..=i {
            let d = days[i] - days[j];
            neg_half_d2[i * n + j] = -0.5 * d * d;
        }
    }

    let mut k_mat = vec![0.0; n * n];
    let mut l_mat = vec![0.0; n * n];
    let mut a_buf = vec![0.0; n];
    let mut tmp_y = vec![0.0; n];
    let log2pi_term = 0.5 * n as f64 * (2.0 * PI).ln();

    let build_and_chol = |l: f64,
                          sf2: f64,
                          sn2: f64,
                          k_buf: &mut [f64],
                          l_buf: &mut [f64]|
     -> bool {
        let inv_l2 = 1.0 / (l * l);
        for i in 0..n {
            for j in 0..=i {
                k_buf[i * n + j] = sf2 * (neg_half_d2[i * n + j] * inv_l2).exp();
            }
            k_buf[i * n + i] += sn2;
        }
        flat_cholesky_into(k_buf, n, l_buf)
    };

    let (p, best) = minimize(
        |p| {
            let (l, sf2, sn2) = (p[0].exp(), p[1].exp(), p[2].exp());
            if l < 0.5 || l > 50.0 * span || sn2 < 1e-6 {
                return f64::INFINITY;
            }
            if !build_and_chol(l, sf2, sn2, &mut k_mat, &mut l_mat) {
                return f64::INFINITY;
            }
            flat_chol_solve_into(&l_mat, n, &y, &mut tmp_y, &mut a_buf);
            let mut v = log2pi_term;
            for i in 0..n {
                v += 0.5 * y[i] * a_buf[i] + l_mat[i * n + i].ln();
            }
            v
        },
        &[(span * 0.25).ln(), 0.0, 0.1f64.ln()],
        1.0,
        400,
    );
    let (l, sf2, sn2) = (p[0].exp(), p[1].exp(), p[2].exp());
    if !build_and_chol(l, sf2, sn2, &mut k_mat, &mut l_mat) {
        return GpFit {
            n,
            ..Default::default()
        };
    }
    let mut alpha = vec![0.0; n];
    flat_chol_solve_into(&l_mat, n, &y, &mut tmp_y, &mut alpha);

    let mut ks = vec![0.0; n];
    let mut predict = |t: f64| -> (f64, f64) {
        for (i, ksi) in ks.iter_mut().enumerate() {
            *ksi = gp_kernel(t, days[i], l, sf2);
        }
        let mu: f64 = ks.iter().zip(&alpha).map(|(&a, &b)| a * b).sum();
        // Forward-solve L v = ks so ||v||^2 = ks^T K^-1 ks without back-substitution.
        let mut s = 0.0;
        for i in 0..n {
            let mut val = ks[i];
            for k in 0..i {
                val -= l_mat[i * n + k] * tmp_y[k];
            }
            let vi = val / l_mat[i * n + i];
            tmp_y[i] = vi;
            s += vi * vi;
        }
        (mu * ys + ym, (sf2 - s + sn2).max(0.0).sqrt() * ys)
    };

    let (now, now_sd) = predict(today);
    let (ahead, ahead_sd) = predict(today + 7.0);
    let mut f = GpFit {
        n,
        length_days: round_to(l, 2),
        signal_sd: round_to(sf2.sqrt() * ys, 4),
        noise_sd: round_to(sn2.sqrt() * ys, 4),
        log_ml: round_to(-best, 3),
        now: round_to(now, 2),
        now_sd: round_to(now_sd, 2),
        ahead: round_to(ahead, 2),
        ahead_sd: round_to(ahead_sd, 2),
        last_reading: values[n - 1],
        ..Default::default()
    };

    let from = days[0].max(today - 60.0);
    let step_days = ((today + 7.0 - from) / 30.0).round().max(1.0);
    let mut t = from;
    while t <= today + 7.0 {
        let (mu, sd) = predict(t);
        f.at.push(t - today);
        f.mean.push(round_to(mu, 2));
        f.low.push(round_to(mu - 1.6449 * sd, 2));
        f.high.push(round_to(mu + 1.6449 * sd, 2));
        t += step_days;
    }
    f
}
