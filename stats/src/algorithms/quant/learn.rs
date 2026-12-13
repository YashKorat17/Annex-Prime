use serde::Serialize;

use super::base::{clamp, mean, quantile, round_to, zeros};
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
    fn raw(&self, x: &[f64]) -> f64 {
        let mut f = self.base;
        for t in &self.trees {
            let mut i = 0usize;
            while t[i].left >= 0 {
                if x[t[i].feat] <= t[i].thr {
                    i = t[i].left as usize;
                } else {
                    i = t[i].right as usize;
                }
            }
            f += self.rate * t[i].value;
        }
        f
    }

    pub fn prob(&self, x: &[f64]) -> f64 {
        sigmoid(self.raw(x))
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
    let n = x.len();
    let d = x[0].len();
    let p = clamp(mean(y), 1e-3, 1.0 - 1e-3);
    let base = (p / (1.0 - p)).ln();
    let mut m = Gbdt {
        base,
        rate,
        trees: Vec::with_capacity(rounds),
        gain: vec![0.0; d],
    };
    let mut f = vec![base; n];
    let mut g = vec![0.0; n];
    let mut h = vec![0.0; n];
    const LAMBDA: f64 = 1.0;
    const MIN_CHILD: f64 = 1.0;

    let mut sorted = Vec::with_capacity(d);
    for j in 0..d {
        let mut idx: Vec<usize> = (0..n).collect();
        idx.sort_by(|&a, &b| x[a][j].total_cmp(&x[b][j]));
        sorted.push(idx);
    }

    let mut node = vec![0usize; n];
    let size = 1usize << (depth + 1);
    let mut big_g = vec![0.0; size];
    let mut big_h = vec![0.0; size];
    let mut gl = vec![0.0; size];
    let mut hl = vec![0.0; size];
    let mut last = vec![0.0; size];
    let mut seen = vec![false; size];
    let mut is_open = vec![false; size];

    #[derive(Clone, Copy)]
    struct BestSplit {
        gain: f64,
        thr: f64,
        feat: Option<usize>,
    }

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
        let mut open = vec![0usize];
        let mut bests = vec![
            BestSplit {
                gain: 0.0,
                thr: 0.0,
                feat: None,
            };
            size
        ];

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
                bests[nd] = BestSplit {
                    gain: 0.0,
                    thr: 0.0,
                    feat: None,
                };
            }
            for (j, col_idx) in sorted.iter().enumerate() {
                gl.fill(0.0);
                hl.fill(0.0);
                seen.fill(false);
                for &i in col_idx {
                    let nd = node[i];
                    if !is_open[nd] {
                        continue;
                    }
                    let v = x[i][j];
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
                                thr: (last[nd] + v) / 2.0,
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

            let mut next = Vec::new();
            for &nd in &open {
                let b = bests[nd];
                let Some(feat) = b.feat else {
                    continue;
                };
                if b.gain <= 1e-9 {
                    continue;
                }
                m.gain[feat] += b.gain;
                let l = tree.len();
                let r = l + 1;
                tree.push(TreeNode {
                    feat: 0,
                    thr: 0.0,
                    left: -1,
                    right: -1,
                    value: 0.0,
                });
                tree.push(TreeNode {
                    feat: 0,
                    thr: 0.0,
                    left: -1,
                    right: -1,
                    value: 0.0,
                });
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
                    node[i] = if x[i][t.feat] <= t.thr {
                        t.left as usize
                    } else {
                        t.right as usize
                    };
                }
            }
            open = next;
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
    let mut pos = 0.0;
    let mut neg = 0.0;
    let mut rank_sum = 0.0;
    let mut i = 0;
    while i < idx.len() {
        let mut j = i;
        while j < idx.len() && score[idx[j]] == score[idx[i]] {
            j += 1;
        }
        let avg = (i + j + 1) as f64 / 2.0;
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
        (rank_sum - pos * (pos + 1.0) / 2.0) / (pos * neg)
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
    let unit = quantile(&sold, 0.5);
    if unit <= 0.0 || weekly.is_empty() {
        return StockPolicy::default();
    }
    let mut demand = Vec::with_capacity(weekly.len());
    let mut max_d = 0usize;
    for &w in weekly {
        let d = (w / unit).round().max(0.0) as usize;
        max_d = max_d.max(d);
        demand.push(d);
    }
    let s_max = (2 * max_d + 2).max(4);
    let a_max = s_max;
    let mut q = zeros(s_max + 1, a_max + 1);
    let mut rng = Rng::new(seed);
    let step = |s: usize, a: usize, dm: usize| -> (usize, f64) {
        let stock = (s + a).min(s_max);
        let mut cost = if a > 0 { fixed } else { 0.0 };
        let sold_u = stock.min(dm);
        cost += lost * (dm - sold_u) as f64;
        let left = stock - sold_u;
        cost += left as f64;
        (left, -cost)
    };

    const EPISODES: usize = 4000;
    const HORIZON: usize = 52;
    let gamma = 0.95;
    for ep in 0..EPISODES {
        let eps = (1.0 - ep as f64 / (EPISODES as f64 / 2.0)).max(0.05);
        let alpha = (0.5 / (1.0 + ep as f64 / 200.0)).max(0.02);
        let mut s = rng.intn(s_max + 1);
        for _ in 0..HORIZON {
            let mut a = 0usize;
            if rng.float64() < eps {
                a = rng.intn(a_max + 1);
            } else {
                for b in 0..=a_max {
                    if q[s][b] > q[s][a] {
                        a = b;
                    }
                }
            }
            let dm = demand[rng.intn(demand.len())];
            let (s2, r) = step(s, a, dm);
            let best = q[s2].iter().copied().fold(f64::NEG_INFINITY, f64::max);
            q[s][a] += alpha * (r + gamma * best - q[s][a]);
            s = s2;
        }
    }

    let mut policy = vec![0usize; s_max + 1];
    for s in 0..=s_max {
        for b in 0..=a_max {
            if q[s][b] > q[s][policy[s]] {
                policy[s] = b;
            }
        }
    }

    let cr = lost / (lost + 1.0);
    let d_f64: Vec<f64> = demand.iter().map(|&v| v as f64).collect();
    let base = quantile(&d_f64, cr).ceil() as usize;

    let evaluate = |act: &dyn Fn(usize) -> usize| -> (f64, f64) {
        let mut r = Rng::new(seed.wrapping_add(1));
        let mut s = 0usize;
        let mut served = 0.0;
        let mut wanted = 0.0;
        let mut cost = 0.0;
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
        let fill = if wanted > 0.0 { served / wanted } else { 0.0 };
        (cost / WEEKS as f64, fill)
    };

    let (cost, fill_rate) = evaluate(&|s| policy[s]);
    let (base_cost, _) = evaluate(&|s| base.saturating_sub(s));
    let mut reorder_at = 0.0;
    for (s, &a) in policy.iter().enumerate().rev() {
        if a > 0 {
            reorder_at = round_to(s as f64 * unit, 2);
            break;
        }
    }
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
