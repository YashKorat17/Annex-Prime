use serde::Serialize;

use super::base::{clamp, mean, quantile, round_to};
use crate::algorithms::rng::Rng;

#[inline]
fn sigmoid(x: f64) -> f64 {
    1.0 / (1.0 + (-x).exp())
}

#[derive(Clone, Debug)]
struct TreeNode {
    feat: usize,
    thr: f64,
    left: i32,
    right: i32,
    value: f64,
}

#[derive(Clone, Debug)]
pub struct Gbdt {
    base: f64,
    rate: f64,
    trees: Vec<Vec<TreeNode>>,
    pub gain: Vec<f64>,
}

impl Gbdt {
    pub fn prob(&self, x: &[f64]) -> f64 {
        let mut f = self.base;
        for t in &self.trees {
            let mut i = 0usize;
            while t[i].left >= 0 {
                i = if x[t[i].feat] <= t[i].thr {
                    t[i].left
                } else {
                    t[i].right
                } as usize;
            }
            f += self.rate * t[i].value;
        }
        sigmoid(f)
    }
}

pub fn fit_gbdt(x: &[Vec<f64>], y: &[f64], rounds: usize, depth: usize, rate: f64) -> Gbdt {
    if x.is_empty() || x[0].is_empty() {
        return Gbdt {
            base: 0.0,
            rate,
            trees: Vec::new(),
            gain: Vec::new(),
        };
    }
    let (n, d) = (x.len(), x[0].len());
    let p = clamp(mean(y), 1e-3, 1.0 - 1e-3);
    let base = (p / (1.0 - p)).ln();
    let mut m = Gbdt {
        base,
        rate,
        trees: Vec::with_capacity(rounds),
        gain: vec![0.0; d],
    };
    let mut x_flat = vec![0.0; n * d];
    for (i, row) in x.iter().enumerate() {
        x_flat[i * d..(i + 1) * d].copy_from_slice(&row[..d]);
    }
    let mut sorted_cols: Vec<Vec<(usize, f64)>> = Vec::with_capacity(d);
    for j in 0..d {
        let mut col: Vec<(usize, f64)> = (0..n).map(|i| (i, x_flat[i * d + j])).collect();
        col.sort_by(|a, b| a.1.total_cmp(&b.1));
        sorted_cols.push(col);
    }

    let (mut f, mut g, mut h) = (vec![base; n], vec![0.0; n], vec![0.0; n]);
    const LAMBDA: f64 = 1.0;
    const MIN_CHILD: f64 = 1.0;

    let size = 1usize << (depth + 1);
    let mut node = vec![0usize; n];
    let (mut big_g, mut big_h) = (vec![0.0; size], vec![0.0; size]);
    let (mut gl, mut hl, mut last) = (vec![0.0; size], vec![0.0; size], vec![0.0; size]);
    let (mut seen, mut is_open) = (vec![false; size], vec![false; size]);

    #[derive(Clone, Copy, Default)]
    struct BestSplit {
        gain: f64,
        thr: f64,
        feat: Option<usize>,
    }
    let mut bests = vec![BestSplit::default(); size];
    let (mut open, mut next) = (Vec::with_capacity(size), Vec::with_capacity(size));

    for _ in 0..rounds {
        for i in 0..n {
            let pi = sigmoid(f[i]);
            g[i] = pi - y[i];
            h[i] = (pi * (1.0 - pi)).max(1e-6);
            node[i] = 0;
        }
        let mut tree = vec![TreeNode {
            feat: 0,
            thr: 0.0,
            left: -1,
            right: -1,
            value: 0.0,
        }];
        open.clear();
        open.push(0);

        for _level in 0..depth {
            if open.is_empty() {
                break;
            }
            big_g.fill(0.0);
            big_h.fill(0.0);
            is_open.fill(false);
            for i in 0..n {
                big_g[node[i]] += g[i];
                big_h[node[i]] += h[i];
            }
            for &nd in &open {
                is_open[nd] = true;
                bests[nd] = BestSplit::default();
            }
            for (j, col) in sorted_cols.iter().enumerate() {
                gl.fill(0.0);
                hl.fill(0.0);
                seen.fill(false);
                for &(i, v) in col {
                    let nd = node[i];
                    if !is_open[nd] {
                        continue;
                    }
                    if seen[nd]
                        && v != last[nd]
                        && hl[nd] >= MIN_CHILD
                        && big_h[nd] - hl[nd] >= MIN_CHILD
                    {
                        let gr = big_g[nd] - gl[nd];
                        let hr = big_h[nd] - hl[nd];
                        let gain = gl[nd] * gl[nd] / (hl[nd] + LAMBDA)
                            + gr * gr / (hr + LAMBDA)
                            - big_g[nd] * big_g[nd] / (big_h[nd] + LAMBDA);
                        if gain > bests[nd].gain {
                            bests[nd] = BestSplit {
                                gain,
                                thr: 0.5 * (last[nd] + v),
                                feat: Some(j),
                            };
                        }
                    }
                    gl[nd] += g[i];
                    hl[nd] += h[i];
                    last[nd] = v;
                    seen[nd] = true;
                }
            }

            next.clear();
            for &nd in &open {
                let b = bests[nd];
                let Some(feat) = b.feat else { continue };
                if b.gain <= 1e-9 {
                    continue;
                }
                m.gain[feat] += b.gain;
                let l = tree.len();
                let r = l + 1;
                let empty = TreeNode {
                    feat: 0,
                    thr: 0.0,
                    left: -1,
                    right: -1,
                    value: 0.0,
                };
                tree.push(empty.clone());
                tree.push(empty);
                tree[nd].feat = feat;
                tree[nd].thr = b.thr;
                tree[nd].left = l as i32;
                tree[nd].right = r as i32;
                next.push(l);
                next.push(r);
            }

            for i in 0..n {
                let t = &tree[node[i]];
                if t.left >= 0 {
                    node[i] = if x_flat[i * d + t.feat] <= t.thr {
                        t.left
                    } else {
                        t.right
                    } as usize;
                }
            }
            std::mem::swap(&mut open, &mut next);
        }

        big_g.fill(0.0);
        big_h.fill(0.0);
        for i in 0..n {
            big_g[node[i]] += g[i];
            big_h[node[i]] += h[i];
        }
        for (k, nd_ref) in tree.iter_mut().enumerate() {
            if nd_ref.left < 0 {
                nd_ref.value = -big_g[k] / (big_h[k] + LAMBDA);
            }
        }
        for i in 0..n {
            f[i] += rate * tree[node[i]].value;
        }
        m.trees.push(tree);
    }
    m
}

pub fn auc(score: &[f64], y: &[f64]) -> f64 {
    let mut idx: Vec<usize> = (0..score.len()).collect();
    idx.sort_by(|&a, &b| score[a].total_cmp(&score[b]));
    let (mut pos, mut neg, mut rank_sum, mut i) = (0.0, 0.0, 0.0, 0usize);
    while i < idx.len() {
        let mut j = i;
        while j < idx.len() && score[idx[j]] == score[idx[i]] {
            j += 1;
        }
        let avg = (i + j + 1) as f64 * 0.5;
        for &k in &idx[i..j] {
            if y[k] > 0.5 {
                rank_sum += avg;
                pos += 1.0;
            } else {
                neg += 1.0;
            }
        }
        i = j;
    }
    if pos == 0.0 || neg == 0.0 {
        0.5
    } else {
        (rank_sum - pos * (pos + 1.0) * 0.5) / (pos * neg)
    }
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StockPolicy {
    pub unit: f64,
    pub order_up_to: f64,
    pub reorder_at: f64,
    pub cost: f64,
    pub base_cost: f64,
    pub base_level: f64,
    pub fill_rate: f64,
    pub episodes: usize,
    pub better: bool,
    pub actions: Vec<usize>,
}

pub fn learn_stock(weekly: &[f64], lost: f64, fixed: f64, seed: u64) -> StockPolicy {
    let sold: Vec<f64> = weekly.iter().copied().filter(|&w| w > 0.0).collect();
    // One unit is a usual week's sale. The table below has a row and a column for every unit of the largest week, so a
    // few huge weeks among tiny ones would ask for more memory than the server has: the largest week is then
    // MOST_UNITS of a larger unit.
    const MOST_UNITS: f64 = 50.0;
    let unit = quantile(&sold, 0.5).max(sold.iter().copied().fold(0.0, f64::max) / MOST_UNITS);
    if unit <= 0.0 || !unit.is_finite() || weekly.is_empty() {
        return StockPolicy::default();
    }
    let mut max_d = 0usize;
    let demand: Vec<usize> = weekly
        .iter()
        .map(|&w| {
            let d = (w / unit).round().max(0.0) as usize;
            max_d = max_d.max(d);
            d
        })
        .collect();
    let s_max = (2 * max_d + 2).max(4);
    let stride = s_max + 1;
    let mut q = vec![0.0; stride * stride];
    let mut rng = Rng::new(seed);
    let step = |s: usize, a: usize, dm: usize| -> (usize, f64) {
        let stock = (s + a).min(s_max);
        let sold_u = stock.min(dm);
        let left = stock - sold_u;
        let cost = if a > 0 { fixed } else { 0.0 } + lost * (dm - sold_u) as f64 + left as f64;
        (left, -cost)
    };

    const EPISODES: usize = 4000;
    const HORIZON: usize = 52;
    const GAMMA: f64 = 0.95;
    for ep in 0..EPISODES {
        let eps = (1.0 - ep as f64 / (EPISODES as f64 * 0.5)).max(0.05);
        let alpha = (0.5 / (1.0 + ep as f64 / 200.0)).max(0.02);
        let mut s = rng.intn(stride);
        for _ in 0..HORIZON {
            let a = if rng.float64() < eps {
                rng.intn(stride)
            } else {
                let row = &q[s * stride..(s + 1) * stride];
                let mut best_a = 0;
                for (b, &qb) in row.iter().enumerate() {
                    if qb > row[best_a] {
                        best_a = b;
                    }
                }
                best_a
            };
            let dm = demand[rng.intn(demand.len())];
            let (s2, r) = step(s, a, dm);
            let best = q[s2 * stride..(s2 + 1) * stride]
                .iter()
                .copied()
                .fold(f64::NEG_INFINITY, f64::max);
            let idx = s * stride + a;
            q[idx] += alpha * (r + GAMMA * best - q[idx]);
            s = s2;
        }
    }

    let policy: Vec<usize> = (0..stride)
        .map(|s| {
            let row = &q[s * stride..(s + 1) * stride];
            let mut best_a = 0;
            for (b, &qb) in row.iter().enumerate() {
                if qb > row[best_a] {
                    best_a = b;
                }
            }
            best_a
        })
        .collect();

    let d_f64: Vec<f64> = demand.iter().map(|&v| v as f64).collect();
    let base = quantile(&d_f64, lost / (lost + 1.0)).ceil() as usize;

    let evaluate = |act: &dyn Fn(usize) -> usize| -> (f64, f64) {
        let mut r = Rng::new(seed.wrapping_add(1));
        let (mut s, mut served, mut wanted, mut cost) = (0usize, 0.0, 0.0, 0.0);
        const WEEKS: usize = 20000;
        for _ in 0..WEEKS {
            let a = act(s);
            let dm = demand[r.intn(demand.len())];
            let stock = (s + a).min(s_max);
            served += stock.min(dm) as f64;
            wanted += dm as f64;
            let (next_s, reward) = step(s, a, dm);
            s = next_s;
            cost -= reward;
        }
        (cost / WEEKS as f64, if wanted > 0.0 { served / wanted } else { 0.0 })
    };

    let (cost, fill_rate) = evaluate(&|s| policy[s]);
    let (base_cost, _) = evaluate(&|s| base.saturating_sub(s));
    let reorder_at = policy
        .iter()
        .enumerate()
        .rev()
        .find(|&(_, &a)| a > 0)
        .map_or(0.0, |(s, _)| round_to(s as f64 * unit, 2));
    StockPolicy {
        unit: round_to(unit, 2),
        order_up_to: round_to(policy[0].min(s_max) as f64 * unit, 2),
        reorder_at,
        cost: round_to(cost, 3),
        base_cost: round_to(base_cost, 3),
        base_level: round_to(base as f64 * unit, 2),
        fill_rate: round_to(fill_rate, 3),
        episodes: EPISODES,
        better: cost <= base_cost * 1.001,
        actions: policy,
    }
}
