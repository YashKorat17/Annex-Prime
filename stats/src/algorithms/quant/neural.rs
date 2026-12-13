use std::f64::consts::PI;
use std::time::{Duration, Instant};

use serde::Serialize;

use super::arima::{seasonal_naive, skill};
use super::base::{clamp, mean, round_to, std_dev, sum};
use crate::algorithms::rng::Rng;

#[inline]
fn sigmoid(x: f64) -> f64 {
    1.0 / (1.0 + (-x).exp())
}

#[derive(Default)]
struct Tape {
    val: Vec<f64>,
    grad: Vec<f64>,
    p1: Vec<i32>,
    p2: Vec<i32>,
    d1: Vec<f64>,
    d2: Vec<f64>,
}

impl Tape {
    fn reset(&mut self) {
        self.val.clear();
        self.grad.clear();
        self.p1.clear();
        self.p2.clear();
        self.d1.clear();
        self.d2.clear();
    }

    fn node(&mut self, v: f64, p1: i32, p2: i32, d1: f64, d2: f64) -> usize {
        self.val.push(v);
        self.grad.push(0.0);
        self.p1.push(p1);
        self.p2.push(p2);
        self.d1.push(d1);
        self.d2.push(d2);
        self.val.len() - 1
    }

    fn leaf(&mut self, v: f64) -> usize {
        self.node(v, -1, -1, 0.0, 0.0)
    }

    fn add(&mut self, a: usize, b: usize) -> usize {
        self.node(self.val[a] + self.val[b], a as i32, b as i32, 1.0, 1.0)
    }

    fn sub(&mut self, a: usize, b: usize) -> usize {
        self.node(self.val[a] - self.val[b], a as i32, b as i32, 1.0, -1.0)
    }

    fn mul(&mut self, a: usize, b: usize) -> usize {
        self.node(
            self.val[a] * self.val[b],
            a as i32,
            b as i32,
            self.val[b],
            self.val[a],
        )
    }

    fn scale(&mut self, a: usize, c: f64) -> usize {
        self.node(self.val[a] * c, a as i32, -1, c, 0.0)
    }

    fn shift(&mut self, a: usize, c: f64) -> usize {
        self.node(self.val[a] + c, a as i32, -1, 1.0, 0.0)
    }

    fn div(&mut self, a: usize, b: usize) -> usize {
        let vb = self.val[b];
        self.node(
            self.val[a] / vb,
            a as i32,
            b as i32,
            1.0 / vb,
            -self.val[a] / (vb * vb),
        )
    }

    fn tanh_op(&mut self, a: usize) -> usize {
        let v = self.val[a].tanh();
        self.node(v, a as i32, -1, 1.0 - v * v, 0.0)
    }

    fn sigm(&mut self, a: usize) -> usize {
        let v = sigmoid(self.val[a]);
        self.node(v, a as i32, -1, v * (1.0 - v), 0.0)
    }

    fn exp_op(&mut self, a: usize) -> usize {
        let v = self.val[a].exp();
        self.node(v, a as i32, -1, v, 0.0)
    }

    fn dot(&mut self, w: &[usize], x: &[usize], b: Option<usize>) -> usize {
        let mut s: Option<usize> = b;
        for (&wi, &xi) in w.iter().zip(x.iter()) {
            let m = self.mul(wi, xi);
            s = Some(match s {
                None => m,
                Some(prev) => self.add(prev, m),
            });
        }
        s.unwrap_or_else(|| self.leaf(0.0))
    }

    fn backward(&mut self, out: usize) {
        self.grad[out] = 1.0;
        for i in (0..=out).rev() {
            let g = self.grad[i];
            if g == 0.0 {
                continue;
            }
            let p1 = self.p1[i];
            if p1 >= 0 {
                self.grad[p1 as usize] += self.d1[i] * g;
            }
            let p2 = self.p2[i];
            if p2 >= 0 {
                self.grad[p2 as usize] += self.d2[i] * g;
            }
        }
    }
}

fn day_features(t: &mut Tape, v: f64, wd: usize) -> [usize; 3] {
    let a = 2.0 * PI * (wd as f64) / 7.0;
    [t.leaf(v), t.leaf(a.sin()), t.leaf(a.cos())]
}

struct Lstm {
    h: usize,
    w: Vec<f64>,
}

impl Lstm {
    fn new(h: usize, seed: u64) -> Self {
        let n = 4 * h * (3 + h + 1) + h + 1;
        let mut w = vec![0.0; n];
        let mut rng = Rng::new(seed);
        let sc = 1.0 / ((3 + h) as f64).sqrt();
        for wi in &mut w {
            *wi = sc * (2.0 * rng.float64() - 1.0);
        }
        let mut m = Self { h, w };
        for u in 0..h {
            let idx = m.bias(1, u);
            m.w[idx] = 1.0;
        }
        m
    }

    fn base(&self, g: usize, u: usize) -> usize {
        (g * self.h + u) * (3 + self.h + 1)
    }

    fn bias(&self, g: usize, u: usize) -> usize {
        self.base(g, u) + 3 + self.h
    }

    fn forward(&self, t: &mut Tape, window: &[f64], weekdays: &[usize]) -> usize {
        let p: Vec<usize> = self.w.iter().map(|&v| t.leaf(v)).collect();
        let zero = t.leaf(0.0);
        let mut h_state = vec![zero; self.h];
        let mut c_state = vec![zero; self.h];

        for (&v, &wd) in window.iter().zip(weekdays.iter()) {
            let x = day_features(t, v, wd);
            let mut input = Vec::with_capacity(3 + self.h);
            input.extend_from_slice(&x);
            input.extend_from_slice(&h_state);
            let mut nh = Vec::with_capacity(self.h);
            let mut nc = Vec::with_capacity(self.h);
            for (u, &c_val) in c_state.iter().enumerate() {
                let b0 = self.base(0, u);
                let g0 = t.dot(&p[b0..b0 + 3 + self.h], &input, Some(p[b0 + 3 + self.h]));
                let b1 = self.base(1, u);
                let g1 = t.dot(&p[b1..b1 + 3 + self.h], &input, Some(p[b1 + 3 + self.h]));
                let b2 = self.base(2, u);
                let g2 = t.dot(&p[b2..b2 + 3 + self.h], &input, Some(p[b2 + 3 + self.h]));
                let b3 = self.base(3, u);
                let g3 = t.dot(&p[b3..b3 + 3 + self.h], &input, Some(p[b3 + 3 + self.h]));

                let ig = t.sigm(g0);
                let fg = t.sigm(g1);
                let og = t.sigm(g2);
                let cg = t.tanh_op(g3);

                let f_c = t.mul(fg, c_val);
                let i_g = t.mul(ig, cg);
                let next_c = t.add(f_c, i_g);
                let tc = t.tanh_op(next_c);
                let next_h = t.mul(og, tc);
                nc.push(next_c);
                nh.push(next_h);
            }
            h_state = nh;
            c_state = nc;
        }

        let out = self.w.len() - self.h - 1;
        t.dot(&p[out..out + self.h], &h_state, Some(p[self.w.len() - 1]))
    }
}

struct Attention {
    d: usize,
    w: usize,
    p: Vec<f64>,
}

impl Attention {
    fn new(d: usize, window: usize, seed: u64) -> Self {
        let n = d * 3 + d + window * d + 3 * d * d + d * d + d + d + 1;
        let mut p = vec![0.0; n];
        let mut rng = Rng::new(seed);
        let sc = (d as f64).sqrt();
        for pi in &mut p {
            *pi = (2.0 * rng.float64() - 1.0) / sc;
        }
        Self { d, w: window, p }
    }

    fn forward(&self, t: &mut Tape, window: &[f64], weekdays: &[usize]) -> usize {
        let d = self.d;
        let p: Vec<usize> = self.p.iter().map(|&v| t.leaf(v)).collect();
        let mut at = 0usize;
        let mut take = |n: usize| -> Vec<usize> {
            let s = p[at..at + n].to_vec();
            at += n;
            s
        };
        let e_mat = take(3 * d);
        let be = take(d);
        let pos = take(self.w * d);
        let wq = take(d * d);
        let wk = take(d * d);
        let wv = take(d * d);
        let w1 = take(d * d);
        let b1 = take(d);
        let wo = take(d);
        let bo = take(1);

        let mut emb = Vec::with_capacity(window.len());
        for (s, (&v, &wd)) in window.iter().zip(weekdays.iter()).enumerate() {
            let x = day_features(t, v, wd);
            let mut e = Vec::with_capacity(d);
            for k in 0..d {
                let d_node = t.dot(&e_mat[k * 3..k * 3 + 3], &x, Some(be[k]));
                e.push(t.add(d_node, pos[s * d + k]));
            }
            emb.push(e);
        }

        let proj = |t: &mut Tape, mat: &[usize], e: &[usize]| -> Vec<usize> {
            let mut out = Vec::with_capacity(d);
            for k in 0..d {
                out.push(t.dot(&mat[k * d..k * d + d], e, None));
            }
            out
        };

        let last = emb.last().expect("non-empty window");
        let q = proj(t, &wq, last);
        let mut scores = Vec::with_capacity(emb.len());
        let mut mx = f64::NEG_INFINITY;
        let inv_sqrt_d = 1.0 / (d as f64).sqrt();
        for e in &emb {
            let k_vec = proj(t, &wk, e);
            let dp = t.dot(&q, &k_vec, None);
            let sc = t.scale(dp, inv_sqrt_d);
            if t.val[sc] > mx {
                mx = t.val[sc];
            }
            scores.push(sc);
        }
        let mut exps = Vec::with_capacity(emb.len());
        let mut sum_node: Option<usize> = None;
        for &sc in &scores {
            let sh = t.shift(sc, -mx);
            let ex = t.exp_op(sh);
            sum_node = Some(match sum_node {
                None => ex,
                Some(prev) => t.add(prev, ex),
            });
            exps.push(ex);
        }
        let sum_node = sum_node.unwrap_or_else(|| t.leaf(1.0));
        let mut ctx = vec![0usize; d];
        for (s, e) in emb.iter().enumerate() {
            let a = t.div(exps[s], sum_node);
            let v_vec = proj(t, &wv, e);
            for k in 0..d {
                let term = t.mul(a, v_vec[k]);
                ctx[k] = if s == 0 { term } else { t.add(ctx[k], term) };
            }
        }
        let mut z = Vec::with_capacity(d);
        for k in 0..d {
            z.push(t.add(last[k], ctx[k]));
        }
        let mut hid = Vec::with_capacity(d);
        for k in 0..d {
            let lin = t.dot(&w1[k * d..k * d + d], &z, Some(b1[k]));
            hid.push(t.tanh_op(lin));
        }
        t.dot(&wo, &hid, Some(bo[0]))
    }
}

enum SeqModel {
    Lstm(Lstm),
    Attention(Attention),
}

impl SeqModel {
    fn weights_mut(&mut self) -> &mut [f64] {
        match self {
            SeqModel::Lstm(m) => &mut m.w,
            SeqModel::Attention(m) => &mut m.p,
        }
    }

    fn forward(&self, t: &mut Tape, window: &[f64], weekdays: &[usize]) -> usize {
        match self {
            SeqModel::Lstm(m) => m.forward(t, window, weekdays),
            SeqModel::Attention(m) => m.forward(t, window, weekdays),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NeuralFit {
    pub model: String,
    pub params: usize,
    pub window: usize,
    pub epochs: usize,
    pub train_loss: f64,
    pub val_loss: f64,
    pub holdout: usize,
    pub skill: f64,
    pub mae: f64,
    pub mae_naive: f64,
    pub forecast: Vec<f64>,
    pub sum: f64,
    pub stopped: String,
}

#[allow(clippy::too_many_arguments)]
pub fn train_seq(
    name: &str,
    y: &[f64],
    wd0: usize,
    window: usize,
    holdout: usize,
    h: usize,
    seed: u64,
    budget: Duration,
) -> NeuralFit {
    if y.len() <= holdout + window + 8 {
        return NeuralFit {
            model: name.to_string(),
            window,
            holdout,
            stopped: "converged".into(),
            ..Default::default()
        };
    }
    let deadline = Instant::now() + budget;
    let train_len = y.len() - holdout;
    let train = &y[..train_len];
    let centre = mean(train);
    let scale = std_dev(train).max(1e-9);
    let z: Vec<f64> = y.iter().map(|&v| (v - centre) / scale).collect();
    let wds: Vec<usize> = (0..y.len()).map(|i| (wd0 + i) % 7).collect();
    let floor = -centre / scale;

    let mut model = match name {
        "LSTM" => SeqModel::Lstm(Lstm::new(8, seed)),
        _ => SeqModel::Attention(Attention::new(8, window, seed)),
    };

    let param_count = model.weights_mut().len();
    let n_train = train_len - window;
    let cut = (n_train as f64 * 0.85) as usize;
    let mut fit_idx: Vec<usize> = (0..cut).collect();
    let val_idx: Vec<usize> = (cut..n_train).collect();

    let mut t = Tape::default();
    let mut m_adam = vec![0.0; param_count];
    let mut v_adam = vec![0.0; param_count];
    let mut grad = vec![0.0; param_count];
    let mut best = model.weights_mut().to_vec();
    let mut best_val = f64::INFINITY;
    let mut patience = 0usize;
    let mut rng = Rng::new(seed.wrapping_add(3));
    let mut fit = NeuralFit {
        model: name.to_string(),
        params: param_count,
        window,
        holdout,
        stopped: "converged".to_string(),
        ..Default::default()
    };

    const LR: f64 = 0.01;
    const B1: f64 = 0.9;
    const B2: f64 = 0.999;
    const BATCH: usize = 16;
    let mut step = 0usize;

    for epoch in 0..150 {
        // Fisher-Yates shuffle
        for i in (1..fit_idx.len()).rev() {
            let j = rng.intn(i + 1);
            fit_idx.swap(i, j);
        }
        let mut tl = 0.0;
        let mut s = 0;
        while s < fit_idx.len() {
            let end = fit_idx.len().min(s + BATCH);
            grad.fill(0.0);
            for &i in &fit_idx[s..end] {
                t.reset();
                let out = model.forward(&mut t, &z[i..i + window], &wds[i..i + window]);
                let target = t.leaf(z[i + window] - z[i + window - 7]);
                let diff = t.sub(out, target);
                let loss_node = t.mul(diff, diff);
                t.backward(loss_node);
                for (gk, &tg) in grad.iter_mut().zip(t.grad[..param_count].iter()) {
                    *gk += tg;
                }
                tl += t.val[loss_node];
            }
            step += 1;
            let bs = (end - s) as f64;
            let weights = model.weights_mut();
            let b1_pow = 1.0 - B1.powi(step as i32);
            let b2_pow = 1.0 - B2.powi(step as i32);
            for k in 0..param_count {
                let g = clamp(grad[k] / bs, -5.0, 5.0);
                m_adam[k] = B1 * m_adam[k] + (1.0 - B1) * g;
                v_adam[k] = B2 * v_adam[k] + (1.0 - B2) * g * g;
                let mh = m_adam[k] / b1_pow;
                let vh = v_adam[k] / b2_pow;
                weights[k] -= LR * mh / (vh.sqrt() + 1e-8);
            }
            s += BATCH;
        }

        let mut vl = 0.0;
        for &i in &val_idx {
            t.reset();
            let out = model.forward(&mut t, &z[i..i + window], &wds[i..i + window]);
            let target = t.leaf(z[i + window] - z[i + window - 7]);
            let diff = t.sub(out, target);
            let loss_node = t.mul(diff, diff);
            vl += t.val[loss_node];
        }
        vl /= val_idx.len().max(1) as f64;
        fit.epochs = epoch + 1;
        fit.train_loss = round_to(tl / fit_idx.len().max(1) as f64, 5);
        if vl < best_val - 1e-6 {
            best_val = vl;
            patience = 0;
            best.copy_from_slice(model.weights_mut());
        } else {
            patience += 1;
            if patience >= 15 {
                fit.stopped = "patience".to_string();
                break;
            }
        }
        if Instant::now() >= deadline {
            fit.stopped = "time".to_string();
            break;
        }
    }

    model.weights_mut().copy_from_slice(&best);
    fit.val_loss = round_to(best_val, 5);

    let mut run_ahead = |hist: &[f64], hwd: &[usize], n: usize| -> Vec<f64> {
        let mut buf = hist[hist.len() - window..].to_vec();
        let mut bwd = hwd[hwd.len() - window..].to_vec();
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            t.reset();
            let node = model.forward(
                &mut t,
                &buf[buf.len() - window..],
                &bwd[bwd.len() - window..],
            );
            let v = (buf[buf.len() - 7] + t.val[node]).max(floor);
            out.push(v * scale + centre);
            buf.push(v);
            bwd.push((bwd[bwd.len() - 1] + 1) % 7);
        }
        out
    };

    let back = run_ahead(&z[..train_len], &wds[..train_len], holdout);
    let naive = seasonal_naive(train, 7, holdout);
    let (sk, mae_v, mae_n) = skill(&y[train_len..], &back, &naive);
    fit.skill = sk;
    fit.mae = mae_v;
    fit.mae_naive = mae_n;

    fit.forecast = run_ahead(&z, &wds, h)
        .into_iter()
        .map(|v| round_to(v, 2))
        .collect();
    fit.sum = round_to(sum(&fit.forecast), 2);
    fit
}
