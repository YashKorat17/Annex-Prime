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

#[inline]
fn sq_euclid(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(&x, &y)| (x - y) * (x - y)).sum()
}

#[inline]
fn euclid(a: &[f64], b: &[f64]) -> f64 {
    sq_euclid(a, b).sqrt()
}

pub fn landmarks(pts: &[Vec<f64>], k: usize) -> Vec<Vec<f64>> {
    if pts.len() <= k || pts.is_empty() {
        return pts.to_vec();
    }
    let mut out = vec![pts[0].clone()];
    let mut d: Vec<f64> = pts.iter().map(|p| sq_euclid(p, &pts[0])).collect();
    while out.len() < k {
        let mut far = 0usize;
        for i in 1..d.len() {
            if d[i] > d[far] {
                far = i;
            }
        }
        let chosen = pts[far].clone();
        for (i, p) in pts.iter().enumerate() {
            d[i] = d[i].min(sq_euclid(p, &chosen));
        }
        out.push(chosen);
    }
    out
}

fn xor_sorted_into(a: &[usize], b: &[usize], out: &mut Vec<usize>) {
    out.clear();
    let (mut i, mut j) = (0usize, 0usize);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => {
                out.push(a[i]);
                i += 1;
            }
            std::cmp::Ordering::Greater => {
                out.push(b[j]);
                j += 1;
            }
            std::cmp::Ordering::Equal => {
                i += 1;
                j += 1;
            }
        }
    }
    out.extend_from_slice(&a[i..]);
    out.extend_from_slice(&b[j..]);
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
    let mut edge_idx = vec![0usize; n * n];
    for (k, e) in edges.iter().enumerate() {
        edge_idx[e.a * n + e.b] = k;
    }

    let mut parent: Vec<usize> = (0..n).collect();
    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    let mut deaths = Vec::with_capacity(n - 1);
    for e in &edges {
        let ra = find(&mut parent, e.a);
        let rb = find(&mut parent, e.b);
        if ra != rb {
            parent[ra] = rb;
            deaths.push(e.d);
        }
    }
    deaths.sort_by(f64::total_cmp);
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
        let (mut gap, mut at) = (0.0, deaths.len());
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
    let mut tris = Vec::with_capacity(n * n.saturating_sub(1) * n.saturating_sub(2) / 6);
    for i in 0..n {
        for j in (i + 1)..n {
            let e_ij = edge_idx[i * n + j];
            for k in (j + 1)..n {
                let mut cols = [e_ij, edge_idx[i * n + k], edge_idx[j * n + k]];
                cols.sort_unstable();
                tris.push(Tri {
                    cols,
                    d: edges[cols[2]].d,
                });
            }
        }
    }
    tris.sort_by(|x, y| x.d.total_cmp(&y.d).then_with(|| x.cols[2].cmp(&y.cols[2])));

    let mut pivot: Vec<Vec<usize>> = vec![Vec::new(); edges.len()];
    let (mut col, mut scratch) = (Vec::with_capacity(16), Vec::with_capacity(16));
    for t in tris {
        col.clear();
        col.extend_from_slice(&t.cols);
        while let Some(&low) = col.last() {
            if !pivot[low].is_empty() {
                xor_sorted_into(&col, &pivot[low], &mut scratch);
                std::mem::swap(&mut col, &mut scratch);
            } else {
                pivot[low] = std::mem::take(&mut col);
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
    p.h1.truncate(10);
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
        let inv = 1.0 / nrm.sqrt();
        for wi in &mut w {
            *wi *= inv;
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
    let m = n - steps;
    let mut best_d2 = vec![f64::INFINITY; m];
    let mut nb = vec![usize::MAX; m];
    for i in 0..m {
        let ei = &y[i..i + dim];
        for j in (i + theiler + 1)..m {
            let ej = &y[j..j + dim];
            let d2 = sq_euclid(ei, ej);
            if d2 > 0.0 {
                if d2 < best_d2[i] {
                    best_d2[i] = d2;
                    nb[i] = j;
                }
                if d2 < best_d2[j] {
                    best_d2[j] = d2;
                    nb[j] = i;
                }
            }
        }
    }
    let mut sum_log = [0.0; 16];
    let mut cnt = [0.0; 16];
    for i in 0..m {
        let nb_idx = nb[i];
        if nb_idx == usize::MAX {
            continue;
        }
        for k in 0..steps {
            let d2 = sq_euclid(&y[i + k..i + k + dim], &y[nb_idx + k..nb_idx + k + dim]);
            if d2 > 0.0 {
                sum_log[k] += 0.5 * d2.ln();
                cnt[k] += 1.0;
            }
        }
    }
    let (mut sx, mut sy, mut sxx, mut sxy, mut npts) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for k in 0..steps {
        if cnt[k] > 0.0 {
            let fk = k as f64;
            let yk = sum_log[k] / cnt[k];
            sx += fk;
            sy += yk;
            sxx += fk * fk;
            sxy += fk * yk;
            npts += 1.0;
        }
    }
    if npts < 3.0 {
        return 0.0;
    }
    let den = npts * sxx - sx * sx;
    if den == 0.0 { 0.0 } else { (npts * sxy - sx * sy) / den }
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
    let inv_s = 1.0 / s;
    let z: Vec<f64> = y.iter().map(|&v| (v - m) * inv_s).collect();
    let mut f = LyapunovFit {
        dim: DIM,
        points: z.len(),
        lambda: rosenstein(&z, DIM, THEILER, STEPS),
        ..Default::default()
    };
    let mut rng = Rng::new(seed);
    let mut top = f64::NEG_INFINITY;
    let mut shuf_sum = 0.0;
    let mut c = z.clone();
    for _ in 0..5 {
        c.copy_from_slice(&z);
        for i in (1..c.len()).rev() {
            let j = rng.intn(i + 1);
            c.swap(i, j);
        }
        let v = rosenstein(&c, DIM, THEILER, STEPS);
        shuf_sum += v;
        top = top.max(v);
    }
    f.shuffled = round_to(shuf_sum / 5.0, 4);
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
        let inv_s = 1.0 / s;
        let mut out: Vec<Mass> = m
            .iter()
            .filter(|x| x.weight > 0.0)
            .map(|x| Mass {
                at: x.at,
                weight: x.weight * inv_s,
            })
            .collect();
        out.sort_by(|p, q| p.at.total_cmp(&q.at));
        out
    };
    let (x, y) = (norm(a), norm(b));
    let mut t = Transport::default();
    if x.is_empty() || y.is_empty() {
        return t;
    }
    t.shift = y.iter().map(|m| m.at * m.weight).sum::<f64>()
        - x.iter().map(|m| m.at * m.weight).sum::<f64>();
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
    t.moves.truncate(5);
    for m in &mut t.moves {
        m.weight = round_to(m.weight, 4);
    }
    t.w1 = round_to(t.w1, 4);
    t.shift = round_to(t.shift, 4);
    t
}

pub fn linear_complexity(bits: &[u8]) -> (usize, Vec<u8>) {
    let n = bits.len();
    let (mut c, mut b, mut t) = (vec![0u8; n + 1], vec![0u8; n + 1], vec![0u8; n + 1]);
    c[0] = 1;
    b[0] = 1;
    let (mut l, mut m) = (0usize, -1isize);
    for (i, &bi) in bits.iter().enumerate() {
        let mut d = bi;
        for j in 1..=l {
            d ^= c[j] & bits[i - j];
        }
        if d == 0 {
            continue;
        }
        if 2 * l <= i {
            t.copy_from_slice(&c);
        }
        let shift = (i as isize - m) as usize;
        for j in 0..=(n - shift) {
            c[j + shift] ^= b[j];
        }
        if 2 * l <= i {
            l = i + 1 - l;
            m = i as isize;
            std::mem::swap(&mut b, &mut t);
        }
    }
    c.truncate(l + 1);
    (l, c)
}

pub fn next_bit(bits: &[u8]) -> u8 {
    let (l, c) = linear_complexity(bits);
    if l == 0 {
        return 0;
    }
    let n = bits.len();
    (1..=l).fold(0u8, |d, j| d ^ (c[j] & bits[n - j]))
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
        expected: round_to(n as f64 * 0.5 + (4 + (n % 2)) as f64 / 18.0, 2),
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
    r.pattern = bits[n.saturating_sub(16)..]
        .iter()
        .map(|&b| if b != 0 { '1' } else { '0' })
        .collect();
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
    // Of the sets with one sum only the smallest can win. Without the others, the scan below meets at most one set for
    // each paisa of the tolerance, however many invoices are of the same amount.
    right.dedup_by_key(|r| r.sum);

    let (mut best_count, mut found, mut best_l, mut best_r) = (99u32, false, 0u64, 0u64);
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
    let mut out = Vec::with_capacity(best_count as usize);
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
    let mut buf = Vec::with_capacity(paths);
    let mut draws = 0usize;
    let thr = 0.95f64.ln();
    for _ in 0..paths {
        let (mut x, mut low) = (0.0f64, 0.0f64);
        for _ in 0..days {
            x += m + s * rng.norm_float64();
            low = low.min(x);
        }
        buf.push(value * x.exp());
        draws += usize::from(low <= thr);
    }
    f.mean = mean(&buf);
    f.mc_se = std_dev(&buf) / (paths as f64).sqrt();
    for e in &mut buf {
        *e = value - *e;
    }
    f.var95 = quantile(&buf, 0.95);
    let (mut tail, mut nt) = (0.0, 0.0);
    for &l in &buf {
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
    const INV_64: f64 = 1.0 / ((1u64 << 53) as f64);
    let n = (paths / SHIFTS).max(1);
    let mut means = [0.0; SHIFTS];
    let sqrt_days = (days as f64).sqrt();
    let drift = m * days as f64;
    for mean_slot in &mut means {
        let shift = rng.float64();
        let mut tot = 0.0;
        for i in 1..=n {
            // Base-2 Van der Corput sequence via 64-bit reverse.
            let vdc = (((i as u64).reverse_bits() >> 11) as f64) * INV_64;
            let u = (vdc + shift) % 1.0;
            let w_end = sqrt_days * norm_inv(clamp(u, 1e-12, 1.0 - 1e-12));
            tot += value * (drift + s * w_end).exp();
        }
        *mean_slot = tot / n as f64;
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
    let full_weeks = h / 7;
    let rem = h % 7;
    let week_sums: Vec<f64> = (0..weeks)
        .map(|w| {
            let st = n - 7 * (1 + w);
            y[st..st + 7].iter().sum()
        })
        .collect();
    let rem_sums: Vec<f64> = if rem > 0 {
        (0..weeks)
            .map(|w| {
                let st = n - 7 * (1 + w);
                y[st..st + rem].iter().sum()
            })
            .collect()
    } else {
        Vec::new()
    };
    let mut rng = Rng::new(seed);
    let mut sums = Vec::with_capacity(paths);
    let mut beat = 0usize;
    for _ in 0..paths {
        let mut s = 0.0;
        for _ in 0..full_weeks {
            s += week_sums[rng.intn(weeks)];
        }
        if rem > 0 {
            s += rem_sums[rng.intn(weeks)];
        }
        sums.push(s);
        beat += usize::from(s > last);
    }
    (
        quantile(&sums, 0.1),
        quantile(&sums, 0.5),
        quantile(&sums, 0.9),
        beat as f64 / paths as f64,
    )
}
