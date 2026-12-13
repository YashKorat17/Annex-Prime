use serde::Serialize;

use super::base::{clamp, mean, norm_inv, quantile, round_to, std_dev, sum};
use crate::algorithms::rng::Rng;

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bar {
    pub birth: f64,
    pub death: f64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Persistence {
    pub points: usize,
    pub h0: Vec<Bar>,
    pub h1: Vec<Bar>,
    pub clusters: usize,
    pub max_loop: f64,
}

fn euclid(a: &[f64], b: &[f64]) -> f64 {
    a.iter()
        .zip(b.iter())
        .map(|(x, y)| (x - y) * (x - y))
        .sum::<f64>()
        .sqrt()
}

pub fn landmarks(pts: &[Vec<f64>], k: usize) -> Vec<Vec<f64>> {
    if pts.len() <= k || pts.is_empty() {
        return pts.to_vec();
    }
    let mut out = vec![pts[0].clone()];
    let mut d: Vec<f64> = pts.iter().map(|p| euclid(p, &pts[0])).collect();
    while out.len() < k {
        let mut far = 0usize;
        for i in 1..d.len() {
            if d[i] > d[far] {
                far = i;
            }
        }
        let chosen = pts[far].clone();
        for (i, p) in pts.iter().enumerate() {
            d[i] = d[i].min(euclid(p, &chosen));
        }
        out.push(chosen);
    }
    out
}

fn xor_sorted(a: &[usize], b: &[usize]) -> Vec<usize> {
    let mut out = Vec::with_capacity(a.len() + b.len());
    let (mut i, mut j) = (0usize, 0usize);
    while i < a.len() || j < b.len() {
        if j >= b.len() || (i < a.len() && a[i] < b[j]) {
            out.push(a[i]);
            i += 1;
        } else if i >= a.len() || b[j] < a[i] {
            out.push(b[j]);
            j += 1;
        } else {
            i += 1;
            j += 1;
        }
    }
    out
}

pub fn homology(pts: &[Vec<f64>]) -> Persistence {
    let n = pts.len();
    let mut p = Persistence {
        points: n,
        ..Default::default()
    };
    if n < 2 {
        return p;
    }
    #[derive(Clone, Copy)]
    struct Edge {
        a: usize,
        b: usize,
        d: f64,
    }
    let mut edges = Vec::with_capacity(n * (n - 1) / 2);
    for i in 0..n {
        for j in (i + 1)..n {
            edges.push(Edge {
                a: i,
                b: j,
                d: euclid(&pts[i], &pts[j]),
            });
        }
    }
    edges.sort_by(|x, y| x.d.total_cmp(&y.d));
    let mut edge_idx = std::collections::HashMap::with_capacity(edges.len());
    for (k, e) in edges.iter().enumerate() {
        edge_idx.insert((e.a, e.b), k);
    }

    let mut parent: Vec<usize> = (0..n).collect();
    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    let mut deaths = Vec::new();
    for e in &edges {
        let ra = find(&mut parent, e.a);
        let rb = find(&mut parent, e.b);
        if ra != rb {
            parent[ra] = rb;
            deaths.push(e.d);
        }
    }
    deaths.sort_by(|a, b| a.total_cmp(b));
    for &d in deaths.iter().rev() {
        p.h0.push(Bar {
            birth: 0.0,
            death: round_to(d, 4),
        });
    }
    p.h0.push(Bar {
        birth: 0.0,
        death: -1.0,
    });
    p.clusters = 1;
    if deaths.len() >= 2 {
        let mut gap = 0.0;
        let mut at = deaths.len();
        for i in 1..deaths.len() {
            let g = deaths[i] - deaths[i - 1];
            if g > gap {
                gap = g;
                at = i;
            }
        }
        if gap > 0.5 * deaths[deaths.len() - 1] || gap > 2.0 * mean(&deaths) {
            p.clusters = deaths.len() - at + 1;
        }
    }

    struct Tri {
        cols: [usize; 3],
        d: f64,
    }
    let mut tris = Vec::new();
    for i in 0..n {
        for j in (i + 1)..n {
            for k in (j + 1)..n {
                let mut cols = [edge_idx[&(i, j)], edge_idx[&(i, k)], edge_idx[&(j, k)]];
                cols.sort_unstable();
                let d = edges[cols[2]].d;
                tris.push(Tri { cols, d });
            }
        }
    }
    tris.sort_by(|x, y| {
        x.d.total_cmp(&y.d)
            .then_with(|| x.cols[2].cmp(&y.cols[2]))
    });

    let mut pivot: std::collections::HashMap<usize, Vec<usize>> = std::collections::HashMap::new();
    for t in tris {
        let mut col = t.cols.to_vec();
        while let Some(&low) = col.last() {
            if let Some(other) = pivot.get(&low) {
                col = xor_sorted(&col, other);
            } else {
                pivot.insert(low, col);
                let pers = t.d - edges[low].d;
                if pers > 1e-9 {
                    p.h1.push(Bar {
                        birth: round_to(edges[low].d, 4),
                        death: round_to(t.d, 4),
                    });
                }
                break;
            }
        }
    }
    p.h1.sort_by(|a, b| (b.death - b.birth).total_cmp(&(a.death - a.birth)));
    if let Some(first) = p.h1.first() {
        p.max_loop = round_to(first.death - first.birth, 4);
    }
    if p.h1.len() > 10 {
        p.h1.truncate(10);
    }
    if p.h0.len() > 10 {
        let last = p.h0.last().cloned().unwrap();
        p.h0.truncate(9);
        p.h0.push(last);
    }
    p
}

pub fn sliding_window(y: &[f64], m: usize) -> Vec<Vec<f64>> {
    let mut pts = Vec::new();
    if m == 0 || y.len() < m {
        return pts;
    }
    for t in 0..=(y.len() - m) {
        let mut w = y[t..t + m].to_vec();
        let mu = mean(&w);
        let mut nrm = 0.0;
        for wi in &mut w {
            *wi -= mu;
            nrm += *wi * *wi;
        }
        if nrm == 0.0 {
            continue;
        }
        let nrm = nrm.sqrt();
        for wi in &mut w {
            *wi /= nrm;
        }
        pts.push(w);
    }
    pts
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LyapunovFit {
    pub lambda: f64,
    pub horizon: f64,
    pub shuffled: f64,
    pub verdict: String,
    pub dim: usize,
    pub points: usize,
}

fn rosenstein(y: &[f64], dim: usize, theiler: usize, steps: usize) -> f64 {
    if y.len() < dim {
        return 0.0;
    }
    let n = y.len() - dim + 1;
    if n < 3 * steps {
        return 0.0;
    }
    let emb: Vec<&[f64]> = (0..n).map(|i| &y[i..i + dim]).collect();
    let mut sum_log = vec![0.0; steps];
    let mut cnt = vec![0.0; steps];
    for i in 0..(n - steps) {
        let mut best = f64::INFINITY;
        let mut nb: Option<usize> = None;
        for j in 0..(n - steps) {
            if i.abs_diff(j) <= theiler {
                continue;
            }
            let d = euclid(emb[i], emb[j]);
            if d > 0.0 && d < best {
                best = d;
                nb = Some(j);
            }
        }
        let Some(nb_idx) = nb else {
            continue;
        };
        for k in 0..steps {
            let d = euclid(emb[i + k], emb[nb_idx + k]);
            if d > 0.0 {
                sum_log[k] += d.ln();
                cnt[k] += 1.0;
            }
        }
    }
    let mut xs = Vec::new();
    let mut ys = Vec::new();
    for k in 0..steps {
        if cnt[k] > 0.0 {
            xs.push(k as f64);
            ys.push(sum_log[k] / cnt[k]);
        }
    }
    if xs.len() < 3 {
        return 0.0;
    }
    let mx = mean(&xs);
    let my = mean(&ys);
    let mut sxy = 0.0;
    let mut sxx = 0.0;
    for i in 0..xs.len() {
        sxy += (xs[i] - mx) * (ys[i] - my);
        sxx += (xs[i] - mx) * (xs[i] - mx);
    }
    if sxx == 0.0 {
        0.0
    } else {
        sxy / sxx
    }
}

pub fn lyapunov(y: &[f64], seed: u64) -> LyapunovFit {
    const DIM: usize = 5;
    const THEILER: usize = 7;
    const STEPS: usize = 8;
    let m = mean(y);
    let s = std_dev(y);
    if s == 0.0 {
        return LyapunovFit {
            verdict: "stable".into(),
            ..Default::default()
        };
    }
    let z: Vec<f64> = y.iter().map(|&v| (v - m) / s).collect();
    let mut f = LyapunovFit {
        dim: DIM,
        points: z.len(),
        lambda: rosenstein(&z, DIM, THEILER, STEPS),
        ..Default::default()
    };
    let mut rng = Rng::new(seed);
    let mut top = f64::NEG_INFINITY;
    let mut shuffled = Vec::with_capacity(5);
    for _ in 0..5 {
        let mut c = z.clone();
        for i in (1..c.len()).rev() {
            let j = rng.intn(i + 1);
            c.swap(i, j);
        }
        let v = rosenstein(&c, DIM, THEILER, STEPS);
        shuffled.push(v);
        if v > top {
            top = v;
        }
    }
    f.shuffled = round_to(mean(&shuffled), 4);
    f.verdict = if f.lambda <= 0.01 {
        "stable".into()
    } else if f.lambda > top {
        "chaotic".into()
    } else {
        "noise".into()
    };
    if f.lambda > 0.0 {
        f.horizon = round_to(1.0 / f.lambda, 2);
    }
    f.lambda = round_to(f.lambda, 4);
    f
}

#[derive(Clone, Copy, Debug)]
pub struct Mass {
    pub at: f64,
    pub weight: f64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Move {
    pub from: f64,
    pub to: f64,
    pub weight: f64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Transport {
    pub w1: f64,
    pub moves: Vec<Move>,
    pub shift: f64,
}

pub fn wasserstein1(a: &[Mass], b: &[Mass]) -> Transport {
    let norm = |m: &[Mass]| -> Vec<Mass> {
        let s: f64 = m.iter().filter(|x| x.weight > 0.0).map(|x| x.weight).sum();
        if s <= 0.0 {
            return Vec::new();
        }
        let mut out: Vec<Mass> = m
            .iter()
            .filter(|x| x.weight > 0.0)
            .map(|x| Mass {
                at: x.at,
                weight: x.weight / s,
            })
            .collect();
        out.sort_by(|p, q| p.at.total_cmp(&q.at));
        out
    };
    let x = norm(a);
    let y = norm(b);
    let mut t = Transport::default();
    if x.is_empty() || y.is_empty() {
        return t;
    }
    for m in &y {
        t.shift += m.at * m.weight;
    }
    for m in &x {
        t.shift -= m.at * m.weight;
    }
    let (mut i, mut j) = (0usize, 0usize);
    let (mut ri, mut rj) = (x[0].weight, y[0].weight);
    while i < x.len() && j < y.len() {
        let w = ri.min(rj);
        if w > 1e-12 {
            t.w1 += w * (x[i].at - y[j].at).abs();
            if x[i].at != y[j].at {
                t.moves.push(Move {
                    from: x[i].at,
                    to: y[j].at,
                    weight: w,
                });
            }
        }
        ri -= w;
        rj -= w;
        if ri <= 1e-12 {
            i += 1;
            if i < x.len() {
                ri = x[i].weight;
            }
        }
        if rj <= 1e-12 {
            j += 1;
            if j < y.len() {
                rj = y[j].weight;
            }
        }
    }
    t.moves.sort_by(|p, q| {
        (q.weight * (q.to - q.from).abs()).total_cmp(&(p.weight * (p.to - p.from).abs()))
    });
    if t.moves.len() > 5 {
        t.moves.truncate(5);
    }
    for m in &mut t.moves {
        m.weight = round_to(m.weight, 4);
    }
    t.w1 = round_to(t.w1, 4);
    t.shift = round_to(t.shift, 4);
    t
}

pub fn linear_complexity(bits: &[u8]) -> (usize, Vec<u8>) {
    let n = bits.len();
    let mut c = vec![0u8; n + 1];
    let mut b = vec![0u8; n + 1];
    c[0] = 1;
    b[0] = 1;
    let mut l = 0usize;
    let mut m: isize = -1;
    for i in 0..n {
        let mut d = bits[i];
        for j in 1..=l {
            d ^= c[j] & bits[i - j];
        }
        if d == 0 {
            continue;
        }
        let t = c.clone();
        let shift = (i as isize - m) as usize;
        for j in 0..=(n - shift) {
            c[j + shift] ^= b[j];
        }
        if 2 * l <= i {
            l = i + 1 - l;
            m = i as isize;
            b = t;
        }
    }
    (l, c[..=l].to_vec())
}

pub fn next_bit(bits: &[u8]) -> u8 {
    let (l, c) = linear_complexity(bits);
    if l == 0 {
        return 0;
    }
    let mut d = 0u8;
    let n = bits.len();
    for j in 1..=l {
        d ^= c[j] & bits[n - j];
    }
    d
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Regularity {
    pub weeks: usize,
    pub complexity: usize,
    pub expected: f64,
    pub regular: bool,
    pub next: usize,
    pub hits: usize,
    pub tested: usize,
    pub pattern: String,
}

pub fn regular(bits: &[u8]) -> Regularity {
    let n = bits.len();
    let (l, _) = linear_complexity(bits);
    let mut r = Regularity {
        weeks: n,
        complexity: l,
        expected: round_to(n as f64 / 2.0 + (4 + (n % 2)) as f64 / 18.0, 2),
        regular: n >= 16 && l * 4 <= n,
        next: next_bit(bits) as usize,
        ..Default::default()
    };
    for k in n.saturating_sub(8).max(8)..n {
        r.tested += 1;
        if next_bit(&bits[..k]) == bits[k] {
            r.hits += 1;
        }
    }
    let from = n.saturating_sub(16);
    for &b in &bits[from..] {
        r.pattern.push(if b != 0 { '1' } else { '0' });
    }
    r
}

pub fn subset_sum(values: &[i64], target: i64, tol: i64) -> Option<Vec<usize>> {
    let n = values.len();
    if n == 0 || n > 30 {
        return None;
    }
    let half = n / 2;
    #[derive(Clone, Copy)]
    struct Sub {
        sum: i64,
        mask: u64,
    }
    let make_list = |vals: &[i64]| -> Vec<Sub> {
        let count = 1usize << vals.len();
        let mut out = Vec::with_capacity(count);
        for mask in 0..count {
            let mut s = 0i64;
            for (i, &v) in vals.iter().enumerate() {
                if (mask & (1usize << i)) != 0 {
                    s += v;
                }
            }
            out.push(Sub {
                sum: s,
                mask: mask as u64,
            });
        }
        out
    };
    let left = make_list(&values[..half]);
    let mut right = make_list(&values[half..]);
    right.sort_by(|a, b| {
        a.sum
            .cmp(&b.sum)
            .then_with(|| a.mask.count_ones().cmp(&b.mask.count_ones()))
    });

    let mut best_count = 99u32;
    let mut found = false;
    let (mut best_l, mut best_r) = (0u64, 0u64);
    for l in &left {
        let want = target - l.sum;
        let lo = right.partition_point(|r| r.sum < want - tol);
        for r in &right[lo..] {
            if r.sum > want + tol {
                break;
            }
            let c = l.mask.count_ones() + r.mask.count_ones();
            if c > 0 && c < best_count {
                best_count = c;
                best_l = l.mask;
                best_r = r.mask;
                found = true;
            }
        }
    }
    if !found {
        return None;
    }
    let mut out = Vec::new();
    for i in 0..half {
        if (best_l & (1u64 << i)) != 0 {
            out.push(i);
        }
    }
    for i in 0..(n - half) {
        if (best_r & (1u64 << i)) != 0 {
            out.push(half + i);
        }
    }
    Some(out)
}

fn radical_inverse(mut i: usize, b: usize) -> f64 {
    let mut f = 1.0;
    let mut r = 0.0;
    while i > 0 {
        f /= b as f64;
        r += f * (i % b) as f64;
        i /= b;
    }
    r
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VarFit {
    pub value: f64,
    pub mean: f64,
    pub var95: f64,
    pub cvar95: f64,
    pub max_draw_p: f64,
    pub mc_se: f64,
    pub qmc_mean: f64,
    pub qmc_se: f64,
    pub qmc_gain: f64,
    pub paths: usize,
    pub steps: usize,
    pub simulated: String,
}

pub fn stock_var(value: f64, m: f64, s: f64, days: usize, paths: usize, seed: u64) -> VarFit {
    let mut f = VarFit {
        value,
        paths,
        steps: days,
        simulated: "geometric Brownian motion, exact log-normal steps".into(),
        ..Default::default()
    };
    let mut rng = Rng::new(seed);
    let mut ends = Vec::with_capacity(paths);
    let mut draws = 0usize;
    let thr = 0.95f64.ln();
    for _ in 0..paths {
        let mut x = 0.0;
        let mut low = 0.0;
        for _ in 0..days {
            x += m + s * rng.norm_float64();
            if x < low {
                low = x;
            }
        }
        ends.push(value * x.exp());
        if low <= thr {
            draws += 1;
        }
    }
    f.mean = mean(&ends);
    f.mc_se = std_dev(&ends) / (paths as f64).sqrt();
    let losses: Vec<f64> = ends.iter().map(|&e| value - e).collect();
    f.var95 = quantile(&losses, 0.95);
    let mut tail = 0.0;
    let mut nt = 0.0;
    for &l in &losses {
        if l >= f.var95 {
            tail += l;
            nt += 1.0;
        }
    }
    if nt > 0.0 {
        f.cvar95 = tail / nt;
    }
    f.max_draw_p = draws as f64 / paths as f64;

    const SHIFTS: usize = 16;
    let n = (paths / SHIFTS).max(1);
    let mut means = Vec::with_capacity(SHIFTS);
    let sqrt_days = (days as f64).sqrt();
    for _ in 0..SHIFTS {
        let shift = rng.float64();
        let mut tot = 0.0;
        for i in 1..=n {
            let u = (radical_inverse(i, 2) + shift) % 1.0;
            let w_end = sqrt_days * norm_inv(clamp(u, 1e-12, 1.0 - 1e-12));
            tot += value * (m * days as f64 + s * w_end).exp();
        }
        means.push(tot / n as f64);
    }
    f.qmc_mean = mean(&means);
    f.qmc_se = std_dev(&means) / (SHIFTS as f64).sqrt();
    if f.qmc_se > 0.0 {
        f.qmc_gain = round_to(f.mc_se / f.qmc_se, 1);
    }
    f.mean = round_to(f.mean, 0);
    f.var95 = round_to(f.var95, 0);
    f.cvar95 = round_to(f.cvar95, 0);
    f.mc_se = round_to(f.mc_se, 2);
    f.qmc_mean = round_to(f.qmc_mean, 0);
    f.qmc_se = round_to(f.qmc_se, 2);
    f.max_draw_p = round_to(f.max_draw_p, 4);
    f
}

pub fn bootstrap30(y: &[f64], h: usize, paths: usize, seed: u64) -> (f64, f64, f64, f64) {
    let n = y.len();
    let weeks = n.saturating_sub(7) / 7;
    if weeks < 2 {
        return (0.0, 0.0, 0.0, 0.0);
    }
    let last = sum(&y[n.saturating_sub(h)..]);
    let mut rng = Rng::new(seed);
    let mut sums = Vec::with_capacity(paths);
    let mut beat = 0usize;
    for _ in 0..paths {
        let mut s = 0.0;
        let mut d = 0;
        while d < h {
            let start = n - 7 * (1 + rng.intn(weeks));
            for k in 0..7 {
                if d + k >= h {
                    break;
                }
                s += y[start + k];
            }
            d += 7;
        }
        sums.push(s);
        if s > last {
            beat += 1;
        }
    }
    (
        quantile(&sums, 0.1),
        quantile(&sums, 0.5),
        quantile(&sums, 0.9),
        beat as f64 / paths as f64,
    )
}
