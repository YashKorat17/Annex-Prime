use std::collections::HashMap;
use std::f64::consts::PI;

use serde::Serialize;

use super::base::{mean, round_to, sum};

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Diversity {
    pub n: f64,
    pub k: usize,
    pub entropy: f64,
    pub max_entropy: f64,
    pub evenness: f64,
    pub effective: f64,
    pub ioc: f64,
    pub ioc_random: f64,
    pub top_share: f64,
    pub top: String,
}

pub fn diversity_of(by: &HashMap<String, f64>, counted: bool) -> Diversity {
    let mut d = Diversity::default();
    for (k, &v) in by {
        if v <= 0.0 {
            continue;
        }
        d.n += v;
        d.k += 1;
        if v > d.top_share || (v == d.top_share && *k < d.top) {
            d.top_share = v;
            d.top = k.clone();
        }
    }
    if d.n == 0.0 {
        return d;
    }
    d.top_share /= d.n;
    let mut coinc = 0.0;
    for &v in by.values() {
        if v <= 0.0 {
            continue;
        }
        let p = v / d.n;
        d.entropy -= p * p.log2();
        if counted {
            coinc += v * (v - 1.0);
        } else {
            coinc += p * p;
        }
    }
    d.ioc = if counted {
        if d.n > 1.0 {
            coinc / (d.n * (d.n - 1.0))
        } else {
            0.0
        }
    } else {
        coinc
    };
    d.max_entropy = (d.k as f64).log2();
    d.evenness = if d.k > 1 {
        d.entropy / d.max_entropy
    } else {
        0.0
    };
    d.effective = 2.0f64.powf(d.entropy);
    d.ioc_random = 1.0 / d.k as f64;
    d.entropy = round_to(d.entropy, 3);
    d.max_entropy = round_to(d.max_entropy, 3);
    d.evenness = round_to(d.evenness, 3);
    d.effective = round_to(d.effective, 2);
    d.ioc = round_to(d.ioc, 4);
    d.ioc_random = round_to(d.ioc_random, 4);
    d.top_share = round_to(d.top_share, 3);
    d
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cycle {
    pub period: f64,
    pub share: f64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Spectrum {
    pub n: usize,
    pub cycles: Vec<Cycle>,
    pub g: f64,
    pub p: f64,
}

fn detrend(y: &[f64]) -> Vec<f64> {
    let n = y.len() as f64;
    let (mut st, mut sy, mut stt, mut sty) = (0.0, 0.0, 0.0, 0.0);
    for (t, &v) in y.iter().enumerate() {
        let ft = t as f64;
        st += ft;
        sy += v;
        stt += ft * ft;
        sty += ft * v;
    }
    let den = n * stt - st * st;
    let b = if den != 0.0 {
        (n * sty - st * sy) / den
    } else {
        0.0
    };
    let a = (sy - b * st) / n;
    y.iter()
        .enumerate()
        .map(|(t, &v)| v - a - b * t as f64)
        .collect()
}

pub fn periodogram(y: &[f64]) -> (Vec<f64>, Vec<f64>) {
    let n = y.len();
    let x = detrend(y);
    let mut freq = Vec::with_capacity(n / 2);
    let mut power = Vec::with_capacity(n / 2);
    for k in 1..=(n / 2) {
        let (mut re, mut im) = (0.0, 0.0);
        let w = 2.0 * PI * k as f64 / n as f64;
        for (t, &v) in x.iter().enumerate() {
            let wt = w * t as f64;
            re += v * wt.cos();
            im -= v * wt.sin();
        }
        freq.push(k as f64 / n as f64);
        power.push((re * re + im * im) / n as f64);
    }
    (freq, power)
}

pub fn spectral(y: &[f64], top: usize) -> Spectrum {
    let (freq, power) = periodogram(y);
    let mut s = Spectrum {
        n: y.len(),
        ..Default::default()
    };
    let total = sum(&power);
    if total == 0.0 || power.is_empty() {
        return s;
    }
    let mut idx: Vec<usize> = (0..power.len()).collect();
    idx.sort_by(|&a, &b| power[b].total_cmp(&power[a]));
    for &i in &idx[..top.min(idx.len())] {
        s.cycles.push(Cycle {
            period: round_to(1.0 / freq[i], 2),
            share: round_to(power[i] / total, 3),
        });
    }
    let m = power.len() as f64;
    let g = power[idx[0]] / total;
    s.p = round_to((m * (1.0 - g).powf(m - 1.0)).min(1.0), 4);
    s.g = round_to(g, 4);
    s
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WaveletLevel {
    pub scale: usize,
    pub share: f64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Wavelet {
    pub levels: Vec<WaveletLevel>,
    pub smooth: Vec<f64>,
    pub trend_change: f64,
}

pub fn haar_modwt(y: &[f64], levels: usize) -> Wavelet {
    let n = y.len();
    let mut v = y.to_vec();
    let mut w = Wavelet::default();
    let mut vars = Vec::with_capacity(levels);
    for j in 1..=levels {
        let lag = 1usize << (j - 1);
        let width = 1usize << j;
        if width > n {
            break;
        }
        let mut wj = vec![0.0; n];
        let mut vj = vec![0.0; n];
        for t in 0..n {
            let prev = v[(t + n - lag) % n];
            wj[t] = (v[t] - prev) / 2.0;
            vj[t] = (v[t] + prev) / 2.0;
        }
        let mut s = 0.0;
        let mut c = 0usize;
        for &wjt in &wj[(width - 1)..n] {
            s += wjt * wjt;
            c += 1;
        }
        if c > 0 {
            vars.push(s / c as f64);
        }
        v = vj;
    }
    let total = sum(&vars);
    for (j, &x) in vars.iter().enumerate() {
        let share = if total > 0.0 { x / total } else { 0.0 };
        w.levels.push(WaveletLevel {
            scale: 1usize << j,
            share: round_to(share, 3),
        });
    }
    let from = n.saturating_sub(60);
    for &x in &v[from..] {
        w.smooth.push(round_to(x, 2));
    }
    let span = 1usize << vars.len();
    if n > span && span >= 2 {
        let m = mean(&v);
        if m != 0.0 {
            w.trend_change = round_to((v[n - 1] - v[n - 1 - span / 2]) / m, 3);
        }
    }
    w
}
