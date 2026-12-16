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

#[inline]
fn weekday_sin_cos() -> [[f64; 2]; 7] {
    let mut t = [[0.0; 2]; 7];
    for (wd, pair) in t.iter_mut().enumerate() {
        let (s, c) = (2.0 * PI * wd as f64 / 7.0).sin_cos();
        *pair = [s, c];
    }
    t
}

const LSTM_H: usize = 8;
const LSTM_IN: usize = 3 + LSTM_H;
const LSTM_STRIDE: usize = LSTM_IN + 1;

struct Lstm {
    w: Vec<f64>,
}

impl Lstm {
    fn new(seed: u64) -> Self {
        let n = 4 * LSTM_H * LSTM_STRIDE + LSTM_H + 1;
        let mut w = vec![0.0; n];
        let mut rng = Rng::new(seed);
        let sc = 1.0 / (LSTM_IN as f64).sqrt();
        for wi in &mut w {
            *wi = sc * (2.0 * rng.float64() - 1.0);
        }
        for u in 0..LSTM_H {
            w[(LSTM_H + u) * LSTM_STRIDE + LSTM_IN] = 1.0;
        }
        Self { w }
    }

    #[inline]
    fn base(g: usize, u: usize) -> usize {
        (g * LSTM_H + u) * LSTM_STRIDE
    }

    fn forward_only(&self, window: &[f64], wds: &[usize], trig: &[[f64; 2]; 7]) -> f64 {
        let (mut h, mut c) = ([0.0; LSTM_H], [0.0; LSTM_H]);
        for (&v, &wd) in window.iter().zip(wds) {
            let [sx, cx] = trig[wd];
            let inp = [
                v, sx, cx, h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7],
            ];
            let (mut nh, mut nc) = ([0.0; LSTM_H], [0.0; LSTM_H]);
            for u in 0..LSTM_H {
                let mut g = [0.0; 4];
                for gate in 0..4 {
                    let b = Self::base(gate, u);
                    let row = &self.w[b..b + LSTM_IN];
                    let mut acc = self.w[b + LSTM_IN];
                    for j in 0..LSTM_IN {
                        acc += row[j] * inp[j];
                    }
                    g[gate] = acc;
                }
                let ig = sigmoid(g[0]);
                let fg = sigmoid(g[1]);
                let og = sigmoid(g[2]);
                let cg = g[3].tanh();
                nc[u] = fg * c[u] + ig * cg;
                nh[u] = og * nc[u].tanh();
            }
            h = nh;
            c = nc;
        }
        let out_off = self.w.len() - LSTM_H - 1;
        let mut out = self.w[self.w.len() - 1];
        for u in 0..LSTM_H {
            out += self.w[out_off + u] * h[u];
        }
        out
    }

    fn forward_backward(
        &self,
        window: &[f64],
        wds: &[usize],
        target: f64,
        trig: &[[f64; 2]; 7],
        cache: &mut LstmCache,
        grad: &mut [f64],
    ) -> f64 {
        let steps = window.len();
        cache.resize(steps);
        cache.h[0] = [0.0; LSTM_H];
        cache.c[0] = [0.0; LSTM_H];

        for t in 0..steps {
            let [sx, cx] = trig[wds[t]];
            let hp = cache.h[t];
            let inp = [
                window[t], sx, cx, hp[0], hp[1], hp[2], hp[3], hp[4], hp[5], hp[6], hp[7],
            ];
            cache.inp[t] = inp;
            for u in 0..LSTM_H {
                let mut g = [0.0; 4];
                for gate in 0..4 {
                    let b = Self::base(gate, u);
                    let row = &self.w[b..b + LSTM_IN];
                    let mut acc = self.w[b + LSTM_IN];
                    for j in 0..LSTM_IN {
                        acc += row[j] * inp[j];
                    }
                    g[gate] = acc;
                }
                let ig = sigmoid(g[0]);
                let fg = sigmoid(g[1]);
                let og = sigmoid(g[2]);
                let cg = g[3].tanh();
                let next_c = fg * cache.c[t][u] + ig * cg;
                let tc = next_c.tanh();
                cache.ig[t][u] = ig;
                cache.fg[t][u] = fg;
                cache.og[t][u] = og;
                cache.cg[t][u] = cg;
                cache.tc[t][u] = tc;
                cache.c[t + 1][u] = next_c;
                cache.h[t + 1][u] = og * tc;
            }
        }

        let out_off = self.w.len() - LSTM_H - 1;
        let h_last = &cache.h[steps];
        let mut pred = self.w[self.w.len() - 1];
        for u in 0..LSTM_H {
            pred += self.w[out_off + u] * h_last[u];
        }
        let diff = pred - target;
        let d_out = 2.0 * diff;
        grad[self.w.len() - 1] += d_out;

        let mut dh = [0.0; LSTM_H];
        for u in 0..LSTM_H {
            grad[out_off + u] += d_out * h_last[u];
            dh[u] = d_out * self.w[out_off + u];
        }
        let mut dc = [0.0; LSTM_H];

        for t in (0..steps).rev() {
            let mut dh_prev = [0.0; LSTM_H];
            let inp = &cache.inp[t];
            for u in 0..LSTM_H {
                let ig = cache.ig[t][u];
                let fg = cache.fg[t][u];
                let og = cache.og[t][u];
                let cg = cache.cg[t][u];
                let tc = cache.tc[t][u];
                let d_tc = dh[u] * og * (1.0 - tc * tc) + dc[u];
                let d_gates = [
                    d_tc * cg * ig * (1.0 - ig),
                    d_tc * cache.c[t][u] * fg * (1.0 - fg),
                    dh[u] * tc * og * (1.0 - og),
                    d_tc * ig * (1.0 - cg * cg),
                ];
                dc[u] = d_tc * fg;
                for gate in 0..4 {
                    let dg = d_gates[gate];
                    let b = Self::base(gate, u);
                    for j in 0..3 {
                        grad[b + j] += dg * inp[j];
                    }
                    for k in 0..LSTM_H {
                        grad[b + 3 + k] += dg * inp[3 + k];
                        dh_prev[k] += dg * self.w[b + 3 + k];
                    }
                    grad[b + LSTM_IN] += dg;
                }
            }
            dh = dh_prev;
        }
        diff * diff
    }
}

#[derive(Default)]
struct LstmCache {
    h: Vec<[f64; LSTM_H]>,
    c: Vec<[f64; LSTM_H]>,
    inp: Vec<[f64; LSTM_IN]>,
    ig: Vec<[f64; LSTM_H]>,
    fg: Vec<[f64; LSTM_H]>,
    og: Vec<[f64; LSTM_H]>,
    cg: Vec<[f64; LSTM_H]>,
    tc: Vec<[f64; LSTM_H]>,
}

impl LstmCache {
    fn resize(&mut self, steps: usize) {
        if self.inp.len() != steps {
            self.h.resize(steps + 1, [0.0; LSTM_H]);
            self.c.resize(steps + 1, [0.0; LSTM_H]);
            self.inp.resize(steps, [0.0; LSTM_IN]);
            self.ig.resize(steps, [0.0; LSTM_H]);
            self.fg.resize(steps, [0.0; LSTM_H]);
            self.og.resize(steps, [0.0; LSTM_H]);
            self.cg.resize(steps, [0.0; LSTM_H]);
            self.tc.resize(steps, [0.0; LSTM_H]);
        }
    }
}

const ATT_D: usize = 8;

struct Attention {
    w: usize,
    p: Vec<f64>,
}

impl Attention {
    fn new(window: usize, seed: u64) -> Self {
        let d = ATT_D;
        let n = d * 3 + d + window * d + 3 * d * d + d * d + d + d + 1;
        let mut p = vec![0.0; n];
        let mut rng = Rng::new(seed);
        let sc = (d as f64).sqrt();
        for pi in &mut p {
            *pi = (2.0 * rng.float64() - 1.0) / sc;
        }
        Self { w: window, p }
    }

    #[inline]
    fn offsets(&self) -> [usize; 10] {
        let d = ATT_D;
        let o0 = 0; // e_mat: 3*d
        let o1 = o0 + 3 * d; // be: d
        let o2 = o1 + d; // pos: w*d
        let o3 = o2 + self.w * d; // wq: d*d
        let o4 = o3 + d * d; // wk: d*d
        let o5 = o4 + d * d; // wv: d*d
        let o6 = o5 + d * d; // w1: d*d
        let o7 = o6 + d * d; // b1: d
        let o8 = o7 + d; // wo: d
        let o9 = o8 + d; // bo: 1
        [o0, o1, o2, o3, o4, o5, o6, o7, o8, o9]
    }

    fn forward_impl(
        &self,
        window: &[f64],
        wds: &[usize],
        trig: &[[f64; 2]; 7],
        cache: &mut AttCache,
    ) -> f64 {
        let d = ATT_D;
        let s_len = window.len();
        cache.resize(s_len);
        let [o_emat, o_be, o_pos, o_wq, o_wk, o_wv, o_w1, o_b1, o_wo, o_bo] = self.offsets();
        let emat = &self.p[o_emat..o_be];
        let be = &self.p[o_be..o_pos];
        let pos = &self.p[o_pos..o_wq];
        let wq = &self.p[o_wq..o_wk];
        let wk = &self.p[o_wk..o_wv];
        let wv = &self.p[o_wv..o_w1];
        let w1 = &self.p[o_w1..o_b1];
        let b1 = &self.p[o_b1..o_wo];
        let wo = &self.p[o_wo..o_bo];
        let bo = self.p[o_bo];

        for s in 0..s_len {
            let [sx, cx] = trig[wds[s]];
            let x = [window[s], sx, cx];
            cache.x[s] = x;
            let ps = &pos[s * d..s * d + d];
            for k in 0..d {
                let er = &emat[k * 3..k * 3 + 3];
                cache.emb[s][k] = be[k] + ps[k] + er[0] * x[0] + er[1] * x[1] + er[2] * x[2];
            }
        }

        let last = cache.emb[s_len - 1];
        for k in 0..d {
            let row = &wq[k * d..k * d + d];
            let mut acc = 0.0;
            for j in 0..d {
                acc += row[j] * last[j];
            }
            cache.q[k] = acc;
        }

        let inv_sqrt_d = 1.0 / (d as f64).sqrt();
        let mut mx = f64::NEG_INFINITY;
        for s in 0..s_len {
            let es = &cache.emb[s];
            let mut sc = 0.0;
            for k in 0..d {
                let row = &wk[k * d..k * d + d];
                let mut kj = 0.0;
                for j in 0..d {
                    kj += row[j] * es[j];
                }
                cache.k[s][k] = kj;
                sc += cache.q[k] * kj;
            }
            sc *= inv_sqrt_d;
            cache.score[s] = sc;
            if sc > mx {
                mx = sc;
            }
        }

        let mut sum_exp = 0.0;
        for s in 0..s_len {
            let e = (cache.score[s] - mx).exp();
            cache.att[s] = e;
            sum_exp += e;
        }
        let inv_sum = 1.0 / sum_exp;
        let mut ctx = [0.0; ATT_D];
        for s in 0..s_len {
            let a = cache.att[s] * inv_sum;
            cache.att[s] = a;
            let es = &cache.emb[s];
            for k in 0..d {
                let row = &wv[k * d..k * d + d];
                let mut vj = 0.0;
                for j in 0..d {
                    vj += row[j] * es[j];
                }
                cache.v[s][k] = vj;
                ctx[k] += a * vj;
            }
        }

        let mut pred = bo;
        for k in 0..d {
            cache.z[k] = last[k] + ctx[k];
        }
        for k in 0..d {
            let row = &w1[k * d..k * d + d];
            let mut lin = b1[k];
            for j in 0..d {
                lin += row[j] * cache.z[j];
            }
            let h = lin.tanh();
            cache.hid[k] = h;
            pred += wo[k] * h;
        }
        pred
    }

    fn forward_backward(
        &self,
        window: &[f64],
        wds: &[usize],
        target: f64,
        trig: &[[f64; 2]; 7],
        cache: &mut AttCache,
        grad: &mut [f64],
    ) -> f64 {
        let pred = self.forward_impl(window, wds, trig, cache);
        let diff = pred - target;
        let d_out = 2.0 * diff;
        let d = ATT_D;
        let s_len = window.len();
        let [o_emat, o_be, o_pos, o_wq, o_wk, o_wv, o_w1, o_b1, o_wo, o_bo] = self.offsets();

        grad[o_bo] += d_out;
        let mut d_lin = [0.0; ATT_D];
        for k in 0..d {
            let hk = cache.hid[k];
            grad[o_wo + k] += d_out * hk;
            d_lin[k] = d_out * self.p[o_wo + k] * (1.0 - hk * hk);
            grad[o_b1 + k] += d_lin[k];
        }

        let mut d_ctx = [0.0; ATT_D];
        for k in 0..d {
            let dl = d_lin[k];
            let row = &self.p[o_w1 + k * d..o_w1 + k * d + d];
            let grow = &mut grad[o_w1 + k * d..o_w1 + k * d + d];
            for j in 0..d {
                grow[j] += dl * cache.z[j];
                d_ctx[j] += dl * row[j];
            }
        }

        cache.d_emb.fill([0.0; ATT_D]);
        cache.d_emb[s_len - 1] = d_ctx;

        let mut dot_da = 0.0;
        for s in 0..s_len {
            let mut da = 0.0;
            for j in 0..d {
                da += d_ctx[j] * cache.v[s][j];
            }
            cache.d_att[s] = da;
            dot_da += cache.att[s] * da;
        }

        let inv_sqrt_d = 1.0 / (d as f64).sqrt();
        let mut d_q = [0.0; ATT_D];
        for s in 0..s_len {
            let d_sc = cache.att[s] * (cache.d_att[s] - dot_da) * inv_sqrt_d;
            let dv_scale = cache.att[s];
            let es = &cache.emb[s];
            for k in 0..d {
                d_q[k] += d_sc * cache.k[s][k];
                let dk = d_sc * cache.q[k];
                let dv = dv_scale * d_ctx[k];
                let wk_row = &self.p[o_wk + k * d..o_wk + k * d + d];
                let wv_row = &self.p[o_wv + k * d..o_wv + k * d + d];
                for j in 0..d {
                    grad[o_wk + k * d + j] += dk * es[j];
                    grad[o_wv + k * d + j] += dv * es[j];
                    cache.d_emb[s][j] += dk * wk_row[j] + dv * wv_row[j];
                }
            }
        }

        let last = &cache.emb[s_len - 1];
        for k in 0..d {
            let dqk = d_q[k];
            let wq_row = &self.p[o_wq + k * d..o_wq + k * d + d];
            for j in 0..d {
                grad[o_wq + k * d + j] += dqk * last[j];
                cache.d_emb[s_len - 1][j] += dqk * wq_row[j];
            }
        }

        for s in 0..s_len {
            let xs = &cache.x[s];
            let de = &cache.d_emb[s];
            for k in 0..d {
                let dek = de[k];
                grad[o_be + k] += dek;
                grad[o_pos + s * d + k] += dek;
                grad[o_emat + k * 3] += dek * xs[0];
                grad[o_emat + k * 3 + 1] += dek * xs[1];
                grad[o_emat + k * 3 + 2] += dek * xs[2];
            }
        }
        diff * diff
    }
}

#[derive(Default)]
struct AttCache {
    x: Vec<[f64; 3]>,
    emb: Vec<[f64; ATT_D]>,
    k: Vec<[f64; ATT_D]>,
    v: Vec<[f64; ATT_D]>,
    score: Vec<f64>,
    att: Vec<f64>,
    d_att: Vec<f64>,
    d_emb: Vec<[f64; ATT_D]>,
    q: [f64; ATT_D],
    z: [f64; ATT_D],
    hid: [f64; ATT_D],
}

impl AttCache {
    fn resize(&mut self, s: usize) {
        if self.x.len() != s {
            self.x.resize(s, [0.0; 3]);
            self.emb.resize(s, [0.0; ATT_D]);
            self.k.resize(s, [0.0; ATT_D]);
            self.v.resize(s, [0.0; ATT_D]);
            self.score.resize(s, 0.0);
            self.att.resize(s, 0.0);
            self.d_att.resize(s, 0.0);
            self.d_emb.resize(s, [0.0; ATT_D]);
        }
    }
}

enum SeqModel {
    Lstm(Lstm),
    Attention(Attention),
}

enum SeqScratch {
    Lstm(LstmCache),
    Attention(AttCache),
}

impl SeqModel {
    fn weights(&self) -> &[f64] {
        match self {
            SeqModel::Lstm(m) => &m.w,
            SeqModel::Attention(m) => &m.p,
        }
    }

    fn weights_mut(&mut self) -> &mut [f64] {
        match self {
            SeqModel::Lstm(m) => &mut m.w,
            SeqModel::Attention(m) => &mut m.p,
        }
    }

    fn forward_only(
        &self,
        window: &[f64],
        wds: &[usize],
        trig: &[[f64; 2]; 7],
        sc: &mut SeqScratch,
    ) -> f64 {
        match (self, sc) {
            (SeqModel::Lstm(m), SeqScratch::Lstm(_)) => m.forward_only(window, wds, trig),
            (SeqModel::Attention(m), SeqScratch::Attention(ac)) => {
                m.forward_impl(window, wds, trig, ac)
            }
            _ => unreachable!(),
        }
    }

    fn forward_backward(
        &self,
        window: &[f64],
        wds: &[usize],
        target: f64,
        trig: &[[f64; 2]; 7],
        sc: &mut SeqScratch,
        grad: &mut [f64],
    ) -> f64 {
        match (self, sc) {
            (SeqModel::Lstm(m), SeqScratch::Lstm(lc)) => {
                m.forward_backward(window, wds, target, trig, lc, grad)
            }
            (SeqModel::Attention(m), SeqScratch::Attention(ac)) => {
                m.forward_backward(window, wds, target, trig, ac, grad)
            }
            _ => unreachable!(),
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
    let trig = weekday_sin_cos();

    let (mut model, mut scratch) = match name {
        "LSTM" => (
            SeqModel::Lstm(Lstm::new(seed)),
            SeqScratch::Lstm(LstmCache::default()),
        ),
        _ => (
            SeqModel::Attention(Attention::new(window, seed)),
            SeqScratch::Attention(AttCache::default()),
        ),
    };

    let param_count = model.weights().len();
    let n_train = train_len - window;
    let cut = (n_train as f64 * 0.85) as usize;
    let mut fit_idx: Vec<usize> = (0..cut).collect();

    let mut m_adam = vec![0.0; param_count];
    let mut v_adam = vec![0.0; param_count];
    let mut grad = vec![0.0; param_count];
    let mut best = model.weights().to_vec();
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
    let mut step = 0i32;

    for epoch in 0..150 {
        for i in (1..fit_idx.len()).rev() {
            let j = rng.intn(i + 1);
            fit_idx.swap(i, j);
        }
        let mut tl = 0.0;
        for chunk in fit_idx.chunks(BATCH) {
            grad.fill(0.0);
            for &i in chunk {
                let target = z[i + window] - z[i + window - 7];
                tl += model.forward_backward(
                    &z[i..i + window],
                    &wds[i..i + window],
                    target,
                    &trig,
                    &mut scratch,
                    &mut grad,
                );
            }
            step += 1;
            let inv_bs = 1.0 / chunk.len() as f64;
            let inv_b1 = 1.0 / (1.0 - B1.powi(step));
            let inv_b2 = 1.0 / (1.0 - B2.powi(step));
            let weights = model.weights_mut();
            for k in 0..param_count {
                let g = clamp(grad[k] * inv_bs, -5.0, 5.0);
                m_adam[k] = B1 * m_adam[k] + (1.0 - B1) * g;
                v_adam[k] = B2 * v_adam[k] + (1.0 - B2) * g * g;
                let mh = m_adam[k] * inv_b1;
                let vh = v_adam[k] * inv_b2;
                weights[k] -= LR * mh / (vh.sqrt() + 1e-8);
            }
        }

        let mut vl = 0.0;
        for i in cut..n_train {
            let pred = model.forward_only(&z[i..i + window], &wds[i..i + window], &trig, &mut scratch);
            let diff = pred - (z[i + window] - z[i + window - 7]);
            vl += diff * diff;
        }
        vl /= (n_train - cut).max(1) as f64;
        fit.epochs = epoch + 1;
        fit.train_loss = round_to(tl / fit_idx.len().max(1) as f64, 5);
        if vl < best_val - 1e-6 {
            best_val = vl;
            patience = 0;
            best.copy_from_slice(model.weights());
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
        let mut buf = Vec::with_capacity(window + n);
        buf.extend_from_slice(&hist[hist.len() - window..]);
        let mut bwd = Vec::with_capacity(window + n);
        bwd.extend_from_slice(&hwd[hwd.len() - window..]);
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            let start = buf.len() - window;
            let pred = model.forward_only(&buf[start..], &bwd[start..], &trig, &mut scratch);
            let v = (buf[buf.len() - 7] + pred).max(floor);
            out.push(v * scale + centre);
            buf.push(v);
            bwd.push((bwd[bwd.len() - 1] + 1) % 7);
        }
        out
    };

    let back = run_ahead(&z[..train_len], &wds[..train_len], holdout);
    let naive = seasonal_naive(train, 7, holdout);
    (fit.skill, fit.mae, fit.mae_naive) = skill(&y[train_len..], &back, &naive);

    fit.forecast = run_ahead(&z, &wds, h)
        .into_iter()
        .map(|v| round_to(v, 2))
        .collect();
    fit.sum = round_to(sum(&fit.forecast), 2);
    fit
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check_grad(mut m: SeqModel, mut sc: SeqScratch, win: &[f64], wds: &[usize], target: f64) {
        let trig = weekday_sin_cos();
        let p0 = m.forward_only(win, wds, &trig, &mut sc);
        let mut grad = vec![0.0; m.weights().len()];
        let loss = m.forward_backward(win, wds, target, &trig, &mut sc, &mut grad);
        assert!(((p0 - target).powi(2) - loss).abs() < 1e-12);

        let eps = 1e-6;
        for i in 0..m.weights().len() {
            let orig = m.weights()[i];
            m.weights_mut()[i] = orig + eps;
            let lp = (m.forward_only(win, wds, &trig, &mut sc) - target).powi(2);
            m.weights_mut()[i] = orig - eps;
            let lm = (m.forward_only(win, wds, &trig, &mut sc) - target).powi(2);
            m.weights_mut()[i] = orig;
            let fd = (lp - lm) / (2.0 * eps);
            assert!(
                (grad[i] - fd).abs() < 1e-6,
                "grad mismatch at idx {i}: analytic={} fd={fd}",
                grad[i]
            );
        }
    }

    #[test]
    fn test_analytic_gradients_match_finite_diff() {
        let win = [0.4, -0.2, 0.7, 0.1, -0.5, 0.9];
        let wds = [0, 1, 2, 3, 4, 5];
        check_grad(
            SeqModel::Lstm(Lstm::new(7)),
            SeqScratch::Lstm(LstmCache::default()),
            &win,
            &wds,
            0.35,
        );
        check_grad(
            SeqModel::Attention(Attention::new(win.len(), 11)),
            SeqScratch::Attention(AttCache::default()),
            &win,
            &wds,
            0.35,
        );
    }
}
