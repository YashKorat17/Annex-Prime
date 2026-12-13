use std::collections::HashMap;
use std::f64::consts::LN_2;

use serde::Serialize;

use super::base::{
    cholesky, chol_solve, digamma, identity, inverse, mean, minimize, norm_cdf, quantile,
    round_to, std_dev, sum, var, zeros,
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

fn pay_stats_of(obs: &[PayObs]) -> PayStats {
    let mut open_map: HashMap<u64, f64> = HashMap::new();
    let mut n = 0.0;
    let mut s1 = 0.0;
    let mut s2 = 0.0;
    for o in obs {
        let l = (o.days + 1.0).ln();
        if o.open {
            *open_map.entry(l.to_bits()).or_insert(0.0) += 1.0;
        } else {
            n += 1.0;
            s1 += l;
            s2 += l * l;
        }
    }
    let open = open_map
        .into_iter()
        .map(|(k, v)| (f64::from_bits(k), v))
        .collect();
    PayStats { n, s1, s2, open }
}

fn pay_log_post(st: &PayStats, mu: f64, ls: f64) -> f64 {
    let s = ls.exp();
    let mut lp = -0.5 * ((mu - 15.0f64.ln()) / 2.0).powi(2) - 0.5 * ls * ls;
    lp += -st.n * ls - (st.s2 - 2.0 * mu * st.s1 + st.n * mu * mu) / (2.0 * s * s);
    for &(l, c) in &st.open {
        lp += c * (1.0 - norm_cdf((l - mu) / s)).max(1e-300).ln();
    }
    lp
}

fn r_hat(chains: &[Vec<[f64; 2]>]) -> f64 {
    let m = chains.len() as f64;
    let n = chains[0].len() as f64;
    let mut means = Vec::with_capacity(chains.len());
    let mut w = 0.0;
    for ch in chains {
        let xs: Vec<f64> = ch.iter().map(|d| d[0]).collect();
        means.push(mean(&xs));
        w += var(&xs);
    }
    w /= m;
    let b = n * var(&means);
    if w == 0.0 {
        return 1.0;
    }
    let vhat = (n - 1.0) / n * w + b / n;
    (vhat / w).sqrt()
}

pub fn pay_times(obs: &[PayObs], seed: u64) -> PayFit {
    let mut f = PayFit::default();
    let mut logs = Vec::new();
    for o in obs {
        if o.open {
            f.open += 1;
            f.open_due += o.due;
        } else {
            f.paid += 1;
            logs.push((o.days + 1.0).ln());
        }
    }
    let st = pay_stats_of(obs);
    const ITERS: usize = 12000;
    const BURN: usize = 4000;
    const CHAINS: usize = 2;
    let start_mu = mean(&logs);
    let start_ls = std_dev(&logs).max(0.3).ln();
    let mut draws: Vec<Vec<[f64; 2]>> = (0..CHAINS)
        .map(|_| Vec::with_capacity(ITERS - BURN))
        .collect();
    let mut accepted = 0usize;
    let mut total = 0usize;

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
                let rate = acc as f64 / 200.0;
                let scale = (rate - 0.35).exp();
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
    let mut medians = Vec::new();
    let mut within = Vec::new();
    let mut collect = 0.0;
    for ch in &draws {
        for (i, d) in ch.iter().enumerate() {
            if i % 4 != 0 {
                continue;
            }
            let mu = d[0];
            let s = d[1].exp();
            medians.push(mu.exp() - 1.0);
            within.push(norm_cdf((31.0f64.ln() - mu) / s));
            for o in obs {
                if !o.open || o.due <= 0.0 {
                    continue;
                }
                let s_now = 1.0 - norm_cdf(((o.days + 1.0).ln() - mu) / s);
                let s_later = 1.0 - norm_cdf(((o.days + 31.0).ln() - mu) / s);
                if s_now > 1e-12 {
                    collect += o.due * (s_now - s_later) / s_now;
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
    f.collect30 = round_to(collect / (f.samples.max(1) as f64), 0);

    let mut mus = Vec::new();
    let mut sigs = Vec::new();
    for ch in &draws {
        for d in ch {
            mus.push(d[0]);
            sigs.push(d[1].exp());
        }
    }
    f.posterior_m = round_to(mean(&mus), 4);
    f.posterior_s = round_to(mean(&sigs), 4);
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
    let mut k = 0.0;
    let mut p = 1.0;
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
        ..Default::default()
    };
    let a = A0 + events;
    let b = B0 + counts.len() as f64;
    f.rate = a / b;
    let mut rng = Rng::new(seed);
    let mut draws = Vec::with_capacity(4000);
    for _ in 0..4000 {
        draws.push(gamma_draw(&mut rng, a, b));
    }
    f.low = quantile(&draws, 0.05);
    f.high = quantile(&draws, 0.95);

    let mut wa = [A0; 7];
    let mut wb = [B0; 7];
    for (i, &c) in counts.iter().enumerate() {
        let wd = weekdays[i] % 7;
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
        let mut top = -1.0;
        let mut top_day = 0usize;
        let mut w_tot = 0.0;
        for d in 0..7 {
            let lam = gamma_draw(&mut rng, wa[d], wb[d]);
            w_tot += poisson_draw(&mut rng, lam);
            if lam > top {
                top = lam;
                top_day = d;
            }
        }
        week.push(w_tot);
        if top_day == f.busiest {
            wins += 1;
        }
    }
    f.week = round_to(mean(&week), 2);
    f.week_low = quantile(&week, 0.05);
    f.week_high = quantile(&week, 0.95);
    f.busiest_p = round_to(wins as f64 / 2000.0, 3);
    f.rate = round_to(f.rate, 3);
    f.low = round_to(f.low, 3);
    f.high = round_to(f.high, 3);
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

fn det(a: &[Vec<f64>]) -> f64 {
    let Some(l) = cholesky(a) else {
        return 0.0;
    };
    let mut p = 1.0;
    for (i, row) in l.iter().enumerate() {
        p *= row[i] * row[i];
    }
    p
}

fn quad(a: &[Vec<f64>], v: &[f64]) -> f64 {
    let mut s = 0.0;
    for i in 0..v.len() {
        for j in 0..v.len() {
            s += v[i] * a[i][j] * v[j];
        }
    }
    s
}

pub fn vbgmm(points: &[Vec<f64>], k: usize, seed: u64) -> VbFit {
    if points.is_empty() || points[0].is_empty() || k == 0 {
        return VbFit::default();
    }
    let n = points.len();
    let d = points[0].len();
    let mut mean_col = vec![0.0; d];
    let mut sd_col = vec![0.0; d];
    for j in 0..d {
        let col: Vec<f64> = points.iter().map(|p| p[j]).collect();
        mean_col[j] = mean(&col);
        sd_col[j] = std_dev(&col).max(1e-9);
    }
    let mut x = zeros(n, d);
    for i in 0..n {
        for j in 0..d {
            x[i][j] = (points[i][j] - mean_col[j]) / sd_col[j];
        }
    }
    const ALPHA0: f64 = 1e-3;
    const BETA0: f64 = 1.0;
    let nu0 = d as f64;
    let w0_inv = identity(d);

    let mut rng = Rng::new(seed);
    let mut r = zeros(n, k);
    let mut centres = vec![x[rng.intn(n)].clone()];
    while centres.len() < k {
        let mut dist = vec![0.0; n];
        let mut tot = 0.0;
        for i in 0..n {
            let mut best = f64::INFINITY;
            for c in &centres {
                let s: f64 = (0..d).map(|j| (x[i][j] - c[j]).powi(2)).sum();
                if s < best {
                    best = s;
                }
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
        centres.push(x[pick].clone());
    }
    for i in 0..n {
        let mut best = f64::INFINITY;
        let mut arg = 0usize;
        for (c, ce) in centres.iter().enumerate() {
            let s: f64 = (0..d).map(|j| (x[i][j] - ce[j]).powi(2)).sum();
            if s < best {
                best = s;
                arg = c;
            }
        }
        r[i][arg] = 1.0;
    }

    let mut alpha = vec![0.0; k];
    let mut beta = vec![0.0; k];
    let mut nu = vec![0.0; k];
    let mut m = zeros(k, d);
    let mut w = vec![identity(d); k];
    let mut fit = VbFit {
        start: k,
        ..Default::default()
    };
    let mut prev_bound = f64::NEG_INFINITY;

    for it in 0..300 {
        fit.iter = it + 1;
        for c in 0..k {
            let mut nk = 0.0;
            let mut xbar = vec![0.0; d];
            for i in 0..n {
                nk += r[i][c];
                for j in 0..d {
                    xbar[j] += r[i][c] * x[i][j];
                }
            }
            let nk_safe = nk.max(1e-10);
            for xbj in &mut xbar {
                *xbj /= nk_safe;
            }
            let mut s_mat = zeros(d, d);
            for i in 0..n {
                for a in 0..d {
                    for b in 0..d {
                        s_mat[a][b] += r[i][c] * (x[i][a] - xbar[a]) * (x[i][b] - xbar[b]);
                    }
                }
            }
            alpha[c] = ALPHA0 + nk;
            beta[c] = BETA0 + nk;
            nu[c] = nu0 + nk;
            for j in 0..d {
                m[c][j] = (nk * xbar[j]) / beta[c];
            }
            let mut w_inv = zeros(d, d);
            for a in 0..d {
                for b in 0..d {
                    w_inv[a][b] = w0_inv[a][b]
                        + s_mat[a][b]
                        + BETA0 * nk / (BETA0 + nk) * xbar[a] * xbar[b];
                }
            }
            w[c] = inverse(&w_inv).unwrap_or_else(|| identity(d));
        }

        let a_sum: f64 = alpha.iter().sum();
        let mut log_pi = vec![0.0; k];
        let mut log_lam = vec![0.0; k];
        for c in 0..k {
            log_pi[c] = digamma(alpha[c]) - digamma(a_sum);
            let mut l = d as f64 * LN_2;
            for j in 1..=d {
                l += digamma((nu[c] + 1.0 - j as f64) / 2.0);
            }
            l += det(&w[c]).max(1e-300).ln();
            log_lam[c] = l;
        }

        let mut bound = 0.0;
        for i in 0..n {
            let mut lr = vec![0.0; k];
            let mut mx = f64::NEG_INFINITY;
            for c in 0..k {
                let diff: Vec<f64> = (0..d).map(|j| x[i][j] - m[c][j]).collect();
                let q = quad(&w[c], &diff);
                lr[c] = log_pi[c] + 0.5 * log_lam[c] - d as f64 / (2.0 * beta[c]) - nu[c] / 2.0 * q;
                if lr[c] > mx {
                    mx = lr[c];
                }
            }
            let mut s = 0.0;
            for lrc in &mut lr {
                *lrc = (*lrc - mx).exp();
                s += *lrc;
            }
            for c in 0..k {
                r[i][c] = lr[c] / s;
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
            if sh > 0.02 {
                Some((c, sh))
            } else {
                None
            }
        })
        .collect();
    comps.sort_by(|a, b| b.1.total_cmp(&a.1));

    let mut index_map = HashMap::new();
    for (i, &(c, sh)) in comps.iter().enumerate() {
        index_map.insert(c, i);
        let centre = (0..d)
            .map(|j| round_to(m[c][j] * sd_col[j] + mean_col[j], 3))
            .collect();
        fit.segments.push(Segment {
            share: round_to(sh, 3),
            centre,
            size: 0,
        });
    }
    fit.kept = comps.len();
    fit.labels = vec![-1; n];
    for i in 0..n {
        let mut arg = 0usize;
        for c in 1..k {
            if r[i][c] > r[i][arg] {
                arg = c;
            }
        }
        if let Some(&s_idx) = index_map.get(&arg) {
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
    let mut n = days.len().min(values.len());
    let (days, values) = if n > 120 {
        let start = n - 120;
        n = 120;
        (&days[start..start + 120], &values[start..start + 120])
    } else {
        (&days[..n], &values[..n])
    };
    if n == 0 {
        return GpFit::default();
    }
    let ym = mean(values);
    let ys = std_dev(values).max(1e-9);
    let y: Vec<f64> = values.iter().map(|&v| (v - ym) / ys).collect();
    let span = (days[n - 1] - days[0]).max(1.0);

    let build_k = |l: f64, sf2: f64, sn2: f64| -> Vec<Vec<f64>> {
        let mut k_mat = zeros(n, n);
        for i in 0..n {
            for j in 0..n {
                k_mat[i][j] = gp_kernel(days[i], days[j], l, sf2);
            }
            k_mat[i][i] += sn2;
        }
        k_mat
    };

    let nlml = |p: &[f64]| -> f64 {
        let l = p[0].exp();
        let sf2 = p[1].exp();
        let sn2 = p[2].exp();
        if l < 0.5 || l > 50.0 * span || sn2 < 1e-6 {
            return f64::INFINITY;
        }
        let k_mat = build_k(l, sf2, sn2);
        let Some(l_mat) = cholesky(&k_mat) else {
            return f64::INFINITY;
        };
        let a = chol_solve(&l_mat, &y);
        let mut v = 0.0;
        for i in 0..n {
            v += 0.5 * y[i] * a[i] + l_mat[i][i].ln();
        }
        v + 0.5 * n as f64 * (2.0 * std::f64::consts::PI).ln()
    };

    let (p, best) = minimize(
        nlml,
        &[(span / 4.0).ln(), 0.0, 0.1f64.ln()],
        1.0,
        400,
    );
    let l = p[0].exp();
    let sf2 = p[1].exp();
    let sn2 = p[2].exp();
    let k_mat = build_k(l, sf2, sn2);
    let Some(l_mat) = cholesky(&k_mat) else {
        return GpFit {
            n,
            ..Default::default()
        };
    };
    let alpha = chol_solve(&l_mat, &y);

    let predict = |t: f64| -> (f64, f64) {
        let ks: Vec<f64> = (0..n).map(|i| gp_kernel(t, days[i], l, sf2)).collect();
        let mu: f64 = ks.iter().zip(alpha.iter()).map(|(a, b)| a * b).sum();
        let v = chol_solve(&l_mat, &ks);
        let s: f64 = ks.iter().zip(v.iter()).map(|(a, b)| a * b).sum();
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
