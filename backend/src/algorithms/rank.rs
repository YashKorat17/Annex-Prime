//! Ranking reels for one viewer: what the feed shows first. Every part is plain arithmetic over counts the app keeps,
//! so the same counts always rank the same way:
//!
//! - trend: heat, views, watch time and shares lately, each counting half as much every RANK_HALF_LIFE (the decayed
//!   sum kept with one $inc, the trick the AnnexOne Shop ranked by)
//! - quality: bayes, the share of views watched to the end, pulled toward a prior until a reel has many views, so one
//!   view watched whole does not beat forty mostly watched
//! - interest: the viewer's own taste ("love zone"): heat it gave each hashtag and business it watched, read at
//!   today's weight, through ln_1p so one obsession does not drown the rest
//! - relation: following, followed back, customer or supplier
//! - place: the same state as the viewer, more for the same city
//! - fresh: age, halving every FRESH_HALF_LIFE
//! - explore: Thompson sampling, a draw from Beta(watched whole + 1, not whole + 1), so new reels get a fair try
//!
//! Seen reels sink; then diversify keeps one business from filling the screen.

use std::collections::HashMap;

/// RANK_HALF_LIFE_MS: a view counts half as much toward a reel's trend after three days.
pub const RANK_HALF_LIFE_MS: f64 = 72.0 * 3600.0 * 1000.0;
/// FRESH_HALF_LIFE_HOURS: a reel's freshness halves every two days.
pub const FRESH_HALF_LIFE_HOURS: f64 = 48.0;
/// RANK_EPOCH_MS is where heat starts (2026-01-01 UTC); see heat.
pub const RANK_EPOCH_MS: i64 = 1_767_225_600_000;

/// heat is what something of weight w done at t (unix milliseconds) adds to a decayed score. Every score decays at the
/// same rate, so instead of decaying each one, later events weigh more: Σ w·2^((t−epoch)/halfLife) sorts exactly as
/// the decayed sums do, and one $inc keeps it current. heat_now turns a sum back into today's decayed value.
/// ponytail: f64 holds up to 2^1023, which this reaches about 8 years after RANK_EPOCH; before then rebase every stored
/// heat by 2^-k and move RANK_EPOCH k half-lives on.
pub fn heat(w: f64, t_ms: i64) -> f64 {
    w * ((t_ms - RANK_EPOCH_MS) as f64 / RANK_HALF_LIFE_MS).exp2()
}

/// heat_now is a heat sum as it stands at now: the decayed total of what went into it.
pub fn heat_now(sum: f64, now_ms: i64) -> f64 {
    if sum <= 0.0 {
        return 0.0;
    }
    sum / ((now_ms - RANK_EPOCH_MS) as f64 / RANK_HALF_LIFE_MS).exp2()
}

/// What each thing a viewer does with a reel weighs, before time does: opened it, watched it to the end, sent it to
/// another business, followed the business from it.
pub const WEIGHT_VIEW: f64 = 1.0;
pub const WEIGHT_WHOLE: f64 = 2.0;
pub const WEIGHT_SHARE: f64 = 4.0;
pub const WEIGHT_FOLLOW: f64 = 6.0;

/// watch_weight is how much a watch counts: a view, plus up to WEIGHT_WHOLE by the share of the reel watched (a loop
/// counts once). A reel without a known length counts as a view. The length is what the poster's browser said, so one of
/// under five seconds counts as five: a made-up length of a moment would make every glance a whole view.
pub fn watch_weight(seconds: f64, length: f64) -> f64 {
    if length <= 0.0 || seconds <= 0.0 {
        return WEIGHT_VIEW;
    }
    WEIGHT_VIEW + WEIGHT_WHOLE * clamp_float(seconds / length.max(5.0), 0.0, 1.0)
}

/// The share watched whole every reel starts from, and how many views that prior counts as.
const PRIOR_WHOLE: f64 = 0.35;
const PRIOR_VIEWS: f64 = 8.0;

/// bayes is a reel's share of views watched to the end, pulled toward PRIOR_WHOLE until it has many views.
pub fn bayes(whole: f64, views: f64) -> f64 {
    (whole + PRIOR_WHOLE * PRIOR_VIEWS) / (views + PRIOR_VIEWS)
}

/// ReelSignals is what the app knows of one reel and the viewer.
#[derive(Default)]
pub struct ReelSignals<'a> {
    pub owner: &'a str,
    /// When it was posted, unix milliseconds.
    pub at_ms: i64,
    /// The reel's heat sum (heat).
    pub hot: f64,
    /// Views by other businesses' people, and of them, those watched to the end.
    pub views: f64,
    pub whole: f64,
    pub tags: &'a [String],
    /// The viewer's own business posted it.
    pub mine: bool,
    /// The viewer follows the business, and the business follows the viewer.
    pub follows: bool,
    pub follows_me: bool,
    /// A customer or supplier on AnnexOne.
    pub network: bool,
    /// The business is in the viewer's state, and its city.
    pub state: bool,
    pub city: bool,
    /// The viewer's people watched it already.
    pub seen: bool,
}

/// Taste is the viewer's love zone: heat sums by hashtag and by business, from what its people watched.
#[derive(Default)]
pub struct Taste {
    pub tags: HashMap<String, f64>,
    pub owners: HashMap<String, f64>,
}

/// How much each part of the score counts. Scores are logs of odds, roughly: a part worth 1 doubles-and-a-half a
/// reel's chance against an equal one. One's own reels show, but below others'.
const W_TREND: f64 = 0.9;
const W_QUALITY: f64 = 2.2;
const W_TAG: f64 = 0.8;
const W_OWNER: f64 = 0.6;
const W_FOLLOW: f64 = 1.6;
const W_MUTUAL: f64 = 0.4;
const W_NETWORK: f64 = 1.0;
const W_STATE: f64 = 0.7;
const W_CITY: f64 = 0.5;
const W_MINE: f64 = -0.6;
const W_SEEN: f64 = -3.0;
const W_EXPLORE: f64 = 0.9;

/// score is one reel's rank for the viewer at now; higher shows first. rnd is a uniform draw source for exploration.
pub fn score(r: &ReelSignals, taste: &Taste, now_ms: i64, rnd: Option<&mut dyn FnMut() -> f64>) -> f64 {
    let mut s = W_TREND * heat_now(r.hot, now_ms).ln_1p();
    s += W_QUALITY * (bayes(r.whole, r.views) - PRIOR_WHOLE);
    let tag: f64 = r.tags.iter().map(|t| heat_now(taste.tags.get(t).copied().unwrap_or(0.0), now_ms)).sum();
    s += W_TAG * tag.ln_1p();
    s += W_OWNER * heat_now(taste.owners.get(r.owner).copied().unwrap_or(0.0), now_ms).ln_1p();
    if r.follows {
        s += W_FOLLOW;
        if r.follows_me {
            s += W_MUTUAL;
        }
    }
    if r.network {
        s += W_NETWORK;
    }
    if r.state {
        s += W_STATE;
        if r.city {
            s += W_CITY;
        }
    }
    if r.mine {
        s += W_MINE;
    }
    // Freshness: minus ln 2 for each half-life of age, the log of halving.
    let age = ((now_ms - r.at_ms) as f64 / 3_600_000.0).max(0.0);
    s -= std::f64::consts::LN_2 * age / FRESH_HALF_LIFE_HOURS;
    if r.seen {
        s += W_SEEN;
    }
    if let Some(rnd) = rnd {
        s += W_EXPLORE * (beta_draw(r.whole + 1.0, (r.views - r.whole).max(0.0) + 1.0, rnd) - PRIOR_WHOLE);
    }
    s
}

/// beta_draw draws from Beta(a, b) as X/(X+Y) of two Gamma draws (Marsaglia–Tsang), from a uniform source.
pub fn beta_draw(a: f64, b: f64, rnd: &mut dyn FnMut() -> f64) -> f64 {
    let (x, y) = (gamma_draw(a, rnd), gamma_draw(b, rnd));
    if x + y == 0.0 {
        return 0.5;
    }
    x / (x + y)
}

fn gamma_draw(k: f64, rnd: &mut dyn FnMut() -> f64) -> f64 {
    if k < 1.0 {
        // Gamma(k) = Gamma(k+1)·U^(1/k)
        return gamma_draw(k + 1.0, rnd) * rnd().max(1e-12).powf(1.0 / k);
    }
    let d = k - 1.0 / 3.0;
    let c = 1.0 / (9.0 * d).sqrt();
    for _ in 0..64 {
        let z = normal_draw(rnd);
        let mut v = 1.0 + c * z;
        if v <= 0.0 {
            continue;
        }
        v = v * v * v;
        let u = rnd().max(1e-12);
        if u.ln() < 0.5 * z * z + d - d * v + d * v.ln() {
            return d * v;
        }
    }
    // The mean, should the loop run out.
    k
}

/// normal_draw: Box–Muller.
fn normal_draw(rnd: &mut dyn FnMut() -> f64) -> f64 {
    let (u1, u2) = (rnd().max(1e-12), rnd());
    (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
}

/// Ranked is a reel and its score.
#[derive(Clone, Debug)]
pub struct Ranked {
    pub id: String,
    pub owner: String,
    pub score: f64,
}

/// diversify orders by score, best first, but never lets one business hold more than run reels in a row while another
/// is waiting: the next best of another business goes first (a greedy re-rank, as maximal marginal relevance does).
pub fn diversify(input: &[Ranked], run: usize) -> Vec<Ranked> {
    let mut rest = input.to_vec();
    rest.sort_by(|x, y| cmp_float(y.score, x.score));
    let mut out = Vec::with_capacity(rest.len());
    let (mut streak, mut last) = (0, String::new());
    while !rest.is_empty() {
        let mut pick = 0;
        if streak >= run {
            if let Some(i) = rest.iter().position(|r| r.owner != last) {
                pick = i;
            }
        }
        let r = rest.remove(pick);
        if r.owner == last {
            streak += 1;
        } else {
            (last, streak) = (r.owner.clone(), 1);
        }
        out.push(r);
    }
    out
}

/// story_parts splits a video of length seconds into parts of at most part seconds, as Instagram splits a long video
/// into stories: [from, to) of each, the last one shorter. most caps how many; nothing for a length unknown.
pub fn story_parts(length: f64, part: f64, most: usize) -> Vec<[f64; 2]> {
    let mut out = Vec::new();
    if length <= 0.0 || part <= 0.0 || most < 1 {
        return out;
    }
    let mut from = 0.0;
    while from < length - 0.5 && out.len() < most {
        out.push([from, (from + part).min(length)]);
        from += part;
    }
    out
}

fn clamp_float(v: f64, lo: f64, hi: f64) -> f64 {
    if v.is_nan() || v.is_infinite() {
        return (lo + hi) / 2.0;
    }
    v.max(lo).min(hi)
}

/// cmp_float orders floats with NaN last.
fn cmp_float(a: f64, b: f64) -> std::cmp::Ordering {
    match (a.is_nan(), b.is_nan()) {
        (true, true) => std::cmp::Ordering::Equal,
        (true, false) => std::cmp::Ordering::Greater,
        (false, true) => std::cmp::Ordering::Less,
        _ => a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal),
    }
}

/// Pcg is PCG-DXSM (a 128-bit LCG with the DXSM output), so a ranking draws the same numbers every time for
/// the same seeds.
pub struct Pcg {
    state: u128,
}

impl Pcg {
    const MUL: u128 = (2549297995355413924u128 << 64) | 4865540595714422341u128;
    const INC: u128 = (6364136223846793005u128 << 64) | 1442695040888963407u128;

    pub fn new(seed1: u64, seed2: u64) -> Self {
        Pcg { state: (u128::from(seed1) << 64) | u128::from(seed2) }
    }

    pub fn uint64(&mut self) -> u64 {
        self.state = self.state.wrapping_mul(Self::MUL).wrapping_add(Self::INC);
        let (mut hi, lo) = ((self.state >> 64) as u64, self.state as u64);
        // DXSM, "double xorshift multiply".
        hi ^= hi >> 32;
        hi = hi.wrapping_mul(0xda942042e4dd58b5);
        hi ^= hi >> 48;
        hi.wrapping_mul(lo | 1)
    }

    /// float64 is uniform in [0, 1).
    pub fn float64(&mut self) -> f64 {
        ((self.uint64() << 11) >> 11) as f64 / (1u64 << 53) as f64
    }
}
