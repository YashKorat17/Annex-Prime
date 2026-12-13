use std::collections::HashMap;
use std::sync::Arc;

use bson::{doc, Bson, DateTime as BsonDateTime, Document};
use chrono::{DateTime, Datelike, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::algorithms::quant::base::{clamp, mean, round_to};
use crate::book::{day_number, day_string};
use crate::docdb::{doc_f64, DocDb};
use crate::models::metal_to_bson;

pub const STATUS_ACTIVE: &str = "active";
pub const STATUS_WEAK: &str = "weak";
pub const STATUS_FAILED: &str = "error";
pub const STATUS_LEARNING: &str = "learning";

const GAIN_TO_USE: f64 = 0.03;
const LOSS_TO_BLAME: f64 = -0.03;
const LEVEL_DAYS: usize = 28;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatternCheck {
    pub from: String,
    pub to: String,
    pub days: usize,
    pub base_error: f64,
    pub with_error: f64,
    pub gain: f64,
}

#[derive(Clone, Copy, Debug, Default)]
pub enum SlotFn {
    #[default]
    None,
    Weekday,
    Monthday,
    Yearly,
    Festival(usize),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pattern {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub detail: String,
    pub labels: Vec<String>,
    pub factors: Vec<f64>,
    pub support: usize,
    pub strength: f64,
    pub status: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub problem: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<PatternCheck>,
    pub uses: Vec<String>,
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub capped: usize,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub next: String,
    #[serde(skip)]
    pub slot: SlotFn,
}

fn is_zero_usize(v: &usize) -> bool {
    *v == 0
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatternDayCheck {
    pub day: String,
    pub status: String,
    pub gain: f64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatternHistory {
    pub checks: usize,
    pub used: usize,
    pub errors: usize,
    pub weak: usize,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub since: String,
    pub recent: Vec<PatternDayCheck>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredPattern {
    #[serde(flatten)]
    pub pattern: Pattern,
    pub history: PatternHistory,
}

#[derive(Clone, Debug)]
pub struct Multiplier {
    yr: Option<Pattern>,
    md: Option<Pattern>,
    fest: Vec<Pattern>,
}

impl Multiplier {
    pub fn factor(&self, day: i32) -> f64 {
        let mut f = 1.0;
        if let Some(ref yr) = self.yr {
            f *= yr.factor(day);
        }
        if let Some(ref md) = self.md {
            f *= md.factor(day);
        }
        if !self.fest.is_empty() {
            let fest_on = |d: i32| -> f64 {
                let mut ff = 1.0;
                for p in &self.fest {
                    ff *= p.factor(d);
                }
                ff
            };
            let mut e = fest_on(day);
            if self.yr.is_some() {
                let dt = date_of(day);
                let y = dt.year();
                let m = dt.month();
                let first_d = NaiveDate::from_ymd_opt(y, m, 1).unwrap();
                let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
                let last_d = NaiveDate::from_ymd_opt(ny, nm, 1)
                    .unwrap()
                    .pred_opt()
                    .unwrap();
                let epoch = NaiveDate::from_ymd_opt(1970, 1, 1).unwrap();
                let first_n = (first_d - epoch).num_days() as i32;
                let last_n = (last_d - epoch).num_days() as i32;
                let mut s = 0.0;
                for d in first_n..=last_n {
                    s += fest_on(d);
                }
                let avg = s / (last_n - first_n + 1) as f64;
                e /= avg.max(1e-6);
            }
            f *= e;
        }
        clamp(f, 0.05, 20.0)
    }
}

pub fn multiplier(list: &[Pattern]) -> Option<Multiplier> {
    let mut yr = None;
    let mut md = None;
    let mut fest = Vec::new();
    for p in list {
        if !p.used() || !p.uses.iter().any(|u| u == "forecast") {
            continue;
        }
        match p.kind.as_str() {
            "yearly" => yr = Some(p.clone()),
            "monthday" => md = Some(p.clone()),
            "festival" => fest.push(p.clone()),
            _ => {}
        }
    }
    if yr.is_none() && md.is_none() && fest.is_empty() {
        None
    } else {
        Some(Multiplier { yr, md, fest })
    }
}

pub fn ahead(mult: Option<&Multiplier>, day: i32, n: i32, m: i32) -> f64 {
    let Some(mult) = mult else {
        return 1.0;
    };
    if n <= 0 || m <= 0 {
        return 1.0;
    }
    let mut next = 0.0;
    for d in day..(day + n) {
        next += mult.factor(d);
    }
    let mut past = 0.0;
    for d in (day - m)..day {
        past += mult.factor(d);
    }
    if past <= 1e-9 {
        return 1.0;
    }
    clamp((next / n as f64) / (past / m as f64), 0.25, 4.0)
}

impl Pattern {
    pub fn used(&self) -> bool {
        self.status == STATUS_ACTIVE && !self.uses.is_empty()
    }

    pub fn factor(&self, day: i32) -> f64 {
        let k = match self.slot {
            SlotFn::None => return 1.0,
            SlotFn::Weekday => weekday_of(day) as isize,
            SlotFn::Monthday => monthday_slot(day) as isize,
            SlotFn::Yearly => month_of(day) as isize,
            SlotFn::Festival(fi) => {
                let f = &FESTIVALS[fi];
                if let Some(o) = festival_offset(f, day) {
                    (o - f.from) as isize
                } else {
                    -1
                }
            }
        };
        if k < 0 || (k as usize) >= self.factors.len() {
            1.0
        } else {
            self.factors[k as usize]
        }
    }
}

fn date_of(day: i32) -> DateTime<Utc> {
    DateTime::from_timestamp(day as i64 * 86400, 0).unwrap_or_else(Utc::now)
}

fn weekday_of(day: i32) -> usize {
    (((day + 3) % 7 + 7) % 7) as usize
}

fn month_of(day: i32) -> usize {
    (date_of(day).month() - 1) as usize
}

fn monthday_slot(day: i32) -> usize {
    let d = date_of(day).day();
    if d <= 5 {
        0
    } else if d <= 15 {
        1
    } else if d <= 25 {
        2
    } else {
        3
    }
}

struct FestivalDef {
    id: &'static str,
    name: &'static str,
    from: i32,
    to: i32,
    dates: &'static [&'static str],
}

const FESTIVALS: [FestivalDef; 6] = [
    FestivalDef {
        id: "diwali",
        name: "Dhanteras and Diwali",
        from: -3,
        to: 1,
        dates: &[
            "2021-11-04",
            "2022-10-24",
            "2023-11-12",
            "2024-10-31",
            "2025-10-20",
            "2026-11-08",
            "2027-10-29",
        ],
    },
    FestivalDef {
        id: "akshaya-tritiya",
        name: "Akshaya Tritiya",
        from: -2,
        to: 1,
        dates: &[
            "2021-05-14",
            "2022-05-03",
            "2023-04-22",
            "2024-05-10",
            "2025-04-30",
            "2026-04-19",
            "2027-05-09",
        ],
    },
    FestivalDef {
        id: "navratri",
        name: "Navratri and Dussehra",
        from: 0,
        to: 9,
        dates: &[
            "2021-10-07",
            "2022-09-26",
            "2023-10-15",
            "2024-10-03",
            "2025-09-22",
            "2026-10-11",
            "2027-09-30",
        ],
    },
    FestivalDef {
        id: "karva-chauth",
        name: "Karva Chauth",
        from: -3,
        to: 0,
        dates: &[
            "2021-10-24",
            "2022-10-13",
            "2023-11-01",
            "2024-10-20",
            "2025-10-10",
            "2026-10-29",
            "2027-10-18",
        ],
    },
    FestivalDef {
        id: "raksha-bandhan",
        name: "Raksha Bandhan",
        from: -3,
        to: 0,
        dates: &[
            "2021-08-22",
            "2022-08-11",
            "2023-08-30",
            "2024-08-19",
            "2025-08-09",
            "2026-08-28",
            "2027-08-17",
        ],
    },
    FestivalDef {
        id: "gudi-padwa",
        name: "Gudi Padwa and Ugadi",
        from: -1,
        to: 0,
        dates: &[
            "2021-04-13",
            "2022-04-02",
            "2023-03-22",
            "2024-04-09",
            "2025-03-30",
            "2026-03-19",
            "2027-04-07",
        ],
    },
];

fn festival_offset(f: &FestivalDef, day: i32) -> Option<i32> {
    for &ds in f.dates {
        if let Some(d) = day_number(ds) {
            let o = day - d;
            if o >= f.from && o <= f.to {
                return Some(o);
            }
        }
    }
    None
}

fn festival_on(day: i32) -> bool {
    FESTIVALS
        .iter()
        .any(|f| festival_offset(f, day).is_some())
}

struct Series<'a> {
    y: &'a [f64],
    start: i32,
    prefix: Vec<f64>,
}

impl<'a> Series<'a> {
    fn new(y: &'a [f64], start: i32) -> Self {
        let mut prefix = vec![0.0; y.len() + 1];
        for (i, &v) in y.iter().enumerate() {
            prefix[i + 1] = prefix[i] + v;
        }
        Self { y, start, prefix }
    }

    fn level(&self, i: usize) -> f64 {
        if i < LEVEL_DAYS || i > self.y.len() {
            return 0.0;
        }
        (self.prefix[i] - self.prefix[i - LEVEL_DAYS]) / LEVEL_DAYS as f64
    }

    fn rel<F: Fn(i32) -> f64>(&self, f: Option<&F>, i: usize) -> f64 {
        let Some(func) = f else {
            return 1.0;
        };
        if i < LEVEL_DAYS {
            return 1.0;
        }
        let mut m = 0.0;
        for j in (i - LEVEL_DAYS)..i {
            m += func(self.start + j as i32);
        }
        m /= LEVEL_DAYS as f64;
        if m <= 1e-9 {
            1.0
        } else {
            func(self.start + i as i32) / m
        }
    }

    fn check<F1: Fn(i32) -> f64, F2: Fn(i32) -> f64>(
        &self,
        from: usize,
        to: usize,
        base: Option<&F1>,
        f: &F2,
    ) -> PatternCheck {
        let from = from.max(LEVEL_DAYS);
        let to = to.min(self.y.len());
        let mut e0 = 0.0;
        let mut e1 = 0.0;
        let mut n = 0usize;
        for i in from..to {
            let l = self.level(i);
            if l <= 0.0 {
                continue;
            }
            let r = self.rel(Some(f), i);
            if (r - 1.0).abs() < 0.02 {
                continue;
            }
            let p0 = l * self.rel(base, i);
            let p1 = p0 * r;
            e0 += (self.y[i] - p0).abs();
            e1 += (self.y[i] - p1).abs();
            n += 1;
        }
        let mut c = PatternCheck {
            from: day_string(self.start + from as i32),
            to: day_string(self.start + from.max(to.saturating_sub(1)) as i32),
            days: n,
            base_error: 0.0,
            with_error: 0.0,
            gain: 0.0,
        };
        if n == 0 {
            return c;
        }
        c.base_error = e0 / n as f64;
        c.with_error = e1 / n as f64;
        if c.base_error > 1e-9 {
            c.gain = 1.0 - c.with_error / c.base_error;
        }
        c
    }
}

fn finite(xs: &[f64]) -> bool {
    !xs.is_empty() && xs.iter().all(|x| !x.is_nan() && !x.is_infinite())
}

fn judge(p: &mut Pattern, c: PatternCheck, min_days: usize) {
    let gain = c.gain;
    let days = c.days;
    p.check = Some(c);
    if !finite(&p.factors) || gain.is_nan() || gain.is_infinite() {
        p.status = STATUS_FAILED.into();
        p.problem = "Its factors could not be measured from these days (a division by nothing).".into();
    } else if days < min_days {
        p.status = STATUS_LEARNING.into();
        p.problem = "Too few days to check it on yet.".into();
    } else if gain >= GAIN_TO_USE {
        p.status = STATUS_ACTIVE.into();
        p.problem.clear();
    } else if gain <= LOSS_TO_BLAME {
        p.status = STATUS_FAILED.into();
        p.problem = "On the days it was checked on it made predictions worse, so it is not used.".into();
    } else {
        p.status = STATUS_WEAK.into();
        p.problem = "No clear effect on the days it was checked on, so it is not used.".into();
    }
}

fn strength(fs: &[f64]) -> f64 {
    fs.iter().map(|&f| (f - 1.0).abs()).fold(0.0, f64::max)
}

fn capped(y: &[f64], start: i32) -> (Vec<f64>, usize) {
    let mut pos: Vec<f64> = y.iter().copied().filter(|&v| v > 0.0).collect();
    if pos.len() < 20 {
        return (y.to_vec(), 0);
    }
    pos.sort_by(|a, b| a.total_cmp(b));
    let ceiling = 8.0 * pos[pos.len() / 2];
    let mut out = y.to_vec();
    let mut n = 0usize;
    for (i, v) in out.iter_mut().enumerate() {
        if *v > ceiling && !festival_on(start + i as i32) {
            *v = ceiling;
            n += 1;
        }
    }
    (out, n)
}

const WEEKDAY_LABELS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

fn weekday_factors(y: &[f64], start: i32) -> Vec<f64> {
    let skip = y.len() % 7;
    let mut s = [0.0; 7];
    let mut cnt = [0.0; 7];
    for (i, &yi) in y.iter().enumerate().skip(skip) {
        let w = weekday_of(start + i as i32);
        s[w] += yi;
        cnt[w] += 1.0;
    }
    let mut out = vec![0.0; 7];
    let mut avg = 0.0;
    for w in 0..7 {
        if cnt[w] > 0.0 {
            out[w] = s[w] / cnt[w];
        }
        avg += out[w] / 7.0;
    }
    for o in &mut out {
        *o = if avg <= 0.0 {
            1.0
        } else {
            clamp(*o / avg, 0.05, 5.0)
        };
    }
    out
}

fn weekday_pattern(s: &Series<'_>) -> Pattern {
    let mut p = Pattern {
        id: "weekday".into(),
        kind: "weekday".into(),
        title: "Days of the week".into(),
        labels: WEEKDAY_LABELS.iter().map(|x| x.to_string()).collect(),
        uses: Vec::new(),
        slot: SlotFn::Weekday,
        ..Default::default()
    };
    let n = s.y.len();
    let test = (n / 4).min(56);
    let train = n - test;
    if train < 56 || test < 21 {
        p.status = STATUS_LEARNING.into();
        p.problem = format!(
            "Needs {} more days of sales before it can be checked.",
            77usize.saturating_sub(n).max(1)
        );
        if n >= 14 {
            p.factors = weekday_factors(s.y, s.start);
            p.support = n;
        }
        return p;
    }
    p.factors = weekday_factors(&s.y[..train], s.start);
    let no_base: Option<&fn(i32) -> f64> = None;
    let check = s.check(train, n, no_base, &|d| p.factor(d));
    judge(&mut p, check, 14);
    p.factors = weekday_factors(s.y, s.start);
    p.support = n;
    let (mut best, mut slow) = (0usize, 0usize);
    for (w, &f) in p.factors.iter().enumerate() {
        if f > p.factors[best] {
            best = w;
        }
        if f < p.factors[slow] {
            slow = w;
        }
    }
    p.detail = format!(
        "{} sells most ({:+.0}% on an average day), {} least ({:+.0}%). The forecast models follow this rhythm themselves.",
        WEEKDAY_LABELS[best],
        (p.factors[best] - 1.0) * 100.0,
        WEEKDAY_LABELS[slow],
        (p.factors[slow] - 1.0) * 100.0
    );
    p
}

const MONTHDAY_LABELS: [&str; 4] = ["1st–5th", "6th–15th", "16th–25th", "26th–end"];
const MONTHDAY_WEIGHTS: [f64; 4] = [5.0 / 30.44, 10.0 / 30.44, 10.0 / 30.44, 5.44 / 30.44];

fn monthday_factors<F: Fn(i32) -> f64>(s: &Series<'_>, upto: usize, base: Option<&F>) -> Vec<f64> {
    let mut sums = [0.0; 4];
    let mut cnt = [0.0; 4];
    for i in 0..upto {
        let mut v = s.y[i];
        if let Some(bf) = base {
            let b = bf(s.start + i as i32);
            if b > 1e-6 {
                v /= b;
            }
        }
        let k = monthday_slot(s.start + i as i32);
        sums[k] += v;
        cnt[k] += 1.0;
    }
    let mut out = vec![0.0; 4];
    let mut avg = 0.0;
    for k in 0..4 {
        if cnt[k] > 0.0 {
            out[k] = sums[k] / cnt[k];
        }
        avg += out[k] * MONTHDAY_WEIGHTS[k];
    }
    for o in &mut out {
        *o = if avg <= 0.0 {
            1.0
        } else {
            clamp(*o / avg, 0.2, 5.0)
        };
    }
    out
}

fn monthday_pattern<F: Fn(i32) -> f64>(s: &Series<'_>, base: Option<&F>) -> Pattern {
    let mut p = Pattern {
        id: "monthday".into(),
        kind: "monthday".into(),
        title: "Weeks of the month".into(),
        labels: MONTHDAY_LABELS.iter().map(|x| x.to_string()).collect(),
        uses: vec!["forecast".into(), "demand".into()],
        slot: SlotFn::Monthday,
        ..Default::default()
    };
    let n = s.y.len();
    let test = (n / 4).min(90);
    let train = n - test;
    if train < 90 || test < 28 {
        p.status = STATUS_LEARNING.into();
        p.problem = format!(
            "Needs {} more days of sales (four months) before it can be checked.",
            120usize.saturating_sub(n).max(1)
        );
        if n >= 60 {
            p.factors = monthday_factors(s, n, base);
            p.support = n;
        }
        return p;
    }
    p.factors = monthday_factors(s, train, base);
    let check = s.check(train, n, base, &|d| p.factor(d));
    judge(&mut p, check, 20);
    p.factors = monthday_factors(s, n, base);
    p.support = n;
    let (mut best, mut slow) = (0usize, 0usize);
    for (k, &f) in p.factors.iter().enumerate() {
        if f > p.factors[best] {
            best = k;
        }
        if f < p.factors[slow] {
            slow = k;
        }
    }
    p.detail = format!(
        "The {} sell most ({:+.0}% on an average day), the {} least ({:+.0}%).",
        MONTHDAY_LABELS[best],
        (p.factors[best] - 1.0) * 100.0,
        MONTHDAY_LABELS[slow],
        (p.factors[slow] - 1.0) * 100.0
    );
    p
}

const MONTH_LABELS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const DAYS_IN_MONTH: [f64; 12] = [
    31.0, 28.0, 31.0, 30.0, 31.0, 30.0, 31.0, 31.0, 30.0, 31.0, 30.0, 31.0,
];

fn yearly_factors<F: Fn(i32) -> f64>(
    s: &Series<'_>,
    upto: usize,
    base: Option<&F>,
) -> (Vec<f64>, bool) {
    let mut y = vec![0.0; upto];
    for (i, yi) in y.iter_mut().enumerate() {
        let mut v = s.y[i];
        if let Some(bf) = base {
            let b = bf(s.start + i as i32);
            if b > 1e-6 {
                v /= b;
            }
        }
        *yi = v;
    }
    let n = upto as f64;
    let mx = (n - 1.0) / 2.0;
    let my = mean(&y);
    let mut num = 0.0;
    let mut den = 0.0;
    for (i, &v) in y.iter().enumerate() {
        let di = i as f64 - mx;
        num += di * (v - my);
        den += di * di;
    }
    let slope = if den > 0.0 { num / den } else { 0.0 };
    let trend = |i: usize| -> f64 {
        let t = my + slope * (i as f64 - mx);
        if t < 0.05 * my {
            my
        } else {
            t
        }
    };
    let mut sums = [0.0; 12];
    let mut refs = [0.0; 12];
    let mut cnt = [0.0f64; 12];
    for (i, &v) in y.iter().enumerate() {
        let m = month_of(s.start + i as i32);
        sums[m] += v;
        refs[m] += trend(i);
        cnt[m] += 1.0;
    }
    let mut out = vec![1.0; 12];
    let mut ok = my > 0.0;
    for m in 0..12 {
        if cnt[m] < 20.0 {
            ok = false;
            continue;
        }
        if refs[m] > 0.0 {
            let raw = clamp(sums[m] / refs[m], 0.2, 5.0);
            out[m] = 1.0 + (raw - 1.0) * (cnt[m] / 60.0).min(1.0);
        }
    }
    let mut avg = 0.0;
    for (m, &f) in out.iter().enumerate() {
        avg += f * DAYS_IN_MONTH[m] / 365.0;
    }
    if avg > 0.0 {
        for o in &mut out {
            *o /= avg;
        }
    }
    (out, ok)
}

fn yearly_pattern<F: Fn(i32) -> f64>(s: &Series<'_>, base: Option<&F>) -> Pattern {
    let mut p = Pattern {
        id: "yearly".into(),
        kind: "yearly".into(),
        title: "Months of the year".into(),
        labels: MONTH_LABELS.iter().map(|x| x.to_string()).collect(),
        uses: vec!["forecast".into(), "demand".into()],
        slot: SlotFn::Yearly,
        ..Default::default()
    };
    let n = s.y.len();
    const TEST: usize = 60;
    let train = n.saturating_sub(TEST);
    let (f, ok) = if train >= 380 {
        yearly_factors(s, train, base)
    } else {
        (Vec::new(), false)
    };
    if !ok {
        p.status = STATUS_LEARNING.into();
        p.problem = format!(
            "Needs {} more days of sales (13 months to learn it, 2 more to check it).",
            440usize.saturating_sub(n).max(1)
        );
        let (all, full) = yearly_factors(s, n, base);
        if full {
            p.factors = all;
            p.support = n;
        }
        return p;
    }
    p.factors = f;
    let check = s.check(train, n, base, &|d| p.factor(d));
    judge(&mut p, check, 10);
    let (all, full) = yearly_factors(s, n, base);
    if full {
        p.factors = all;
    }
    p.support = n;
    let (mut best, mut slow) = (0usize, 0usize);
    for (m, &v) in p.factors.iter().enumerate() {
        if v > p.factors[best] {
            best = m;
        }
        if v < p.factors[slow] {
            slow = m;
        }
    }
    p.detail = format!(
        "{} sells most ({:.1}× an ordinary month's day, growth taken out), {} least ({:.1}×).",
        MONTH_LABELS[best], p.factors[best], MONTH_LABELS[slow], p.factors[slow]
    );
    p
}

fn offset_label(o: i32) -> String {
    if o == 0 {
        "The day".into()
    } else if o == -1 {
        "Day before".into()
    } else if o == 1 {
        "Day after".into()
    } else if o < 0 {
        format!("{} days before", -o)
    } else {
        format!("Day {}", o + 1)
    }
}

fn festivals_pattern<F: Fn(i32) -> f64>(s: &Series<'_>, base: Option<&F>) -> Vec<Pattern> {
    let mut out = Vec::new();
    let end = s.start + s.y.len() as i32;
    for (fi, f) in FESTIVALS.iter().enumerate() {
        let mut seen = Vec::new();
        let mut years = Vec::new();
        let mut next = String::new();
        for &ds in f.dates {
            let Some(d) = day_number(ds) else {
                continue;
            };
            if d + f.to >= end {
                if next.is_empty() {
                    next = ds.to_string();
                }
                continue;
            }
            let i = d - s.start;
            if i + f.from < LEVEL_DAYS as i32 {
                continue;
            }
            let idx_from = (i + f.from) as usize;
            if s.level(idx_from) <= 0.0 {
                continue;
            }
            seen.push(i);
            years.push(&ds[..4]);
        }
        if seen.is_empty() {
            continue;
        }
        let width = (f.to - f.from + 1) as usize;
        let labels: Vec<String> = (f.from..=f.to).map(offset_label).collect();
        let mut p = Pattern {
            id: format!("festival:{}", f.id),
            kind: "festival".into(),
            title: f.name.into(),
            labels: labels.clone(),
            uses: vec!["forecast".into(), "demand".into()],
            next,
            slot: SlotFn::Festival(fi),
            ..Default::default()
        };

        let ratio = |i: i32, o: i32| -> f64 {
            let idx_from = (i + f.from) as usize;
            let idx_o = (i + o) as usize;
            let l = s.level(idx_from) * s.rel(base, idx_o);
            if l <= 0.0 {
                1.0
            } else {
                s.y[idx_o] / l
            }
        };
        let factors = |list: &[i32]| -> Vec<f64> {
            let mut fs = vec![0.0; width];
            for o in f.from..=f.to {
                let mut r = 0.0;
                for &i in list {
                    r += ratio(i, o);
                }
                fs[(o - f.from) as usize] = clamp(r / list.len() as f64, 0.2, 10.0);
            }
            fs
        };

        if seen.len() < 2 {
            p.factors = factors(&seen);
            p.support = 1;
            p.status = STATUS_LEARNING.into();
            p.problem = format!(
                "Seen once in your sales ({}): it is checked after the next one.",
                years[0]
            );
        } else {
            p.factors = factors(&seen[..seen.len() - 1]);
            let last = seen[seen.len() - 1];
            let mut e0 = 0.0;
            let mut e1 = 0.0;
            let l = s.level((last + f.from) as usize);
            for o in f.from..=f.to {
                let idx_o = (last + o) as usize;
                let b = l * s.rel(base, idx_o);
                e0 += (s.y[idx_o] - b).abs();
                e1 += (s.y[idx_o] - b * p.factors[(o - f.from) as usize]).abs();
            }
            let base_err = e0 / width as f64;
            let with_err = e1 / width as f64;
            let c = PatternCheck {
                from: day_string(s.start + last + f.from),
                to: day_string(s.start + last + f.to),
                days: width,
                base_error: base_err,
                with_error: with_err,
                gain: if base_err > 1e-9 {
                    1.0 - with_err / base_err
                } else {
                    0.0
                },
            };
            judge(&mut p, c, 1);
            p.factors = factors(&seen);
            p.support = seen.len();
        }
        let mut peak = 0usize;
        for (k, &v) in p.factors.iter().enumerate() {
            if v > p.factors[peak] {
                peak = k;
            }
        }
        let suffix = if seen.len() == 1 { "" } else { "s" };
        p.detail = format!(
            "Sales were {:.1}× an ordinary day at the most ({}), seen {} time{}: {}.",
            p.factors[peak],
            labels[peak].to_ascii_lowercase(),
            seen.len(),
            suffix,
            years.join(", ")
        );
        out.push(p);
    }
    out
}

pub fn find_patterns(y: &[f64], start: i32) -> Vec<Pattern> {
    if y.is_empty() {
        return Vec::new();
    }
    let (clean, held) = capped(y, start);
    let s = Series::new(&clean, start);
    let mut wk = weekday_pattern(&s);
    wk.capped = held;
    let base_fn: Option<Box<dyn Fn(i32) -> f64>> = if wk.status == STATUS_ACTIVE {
        let wk_clone = wk.clone();
        Some(Box::new(move |d| wk_clone.factor(d)))
    } else {
        None
    };
    let base_ref = base_fn.as_deref();

    let mut md = if let Some(ref b) = base_ref {
        monthday_pattern(&s, Some(b))
    } else {
        let no_b: Option<&fn(i32) -> f64> = None;
        monthday_pattern(&s, no_b)
    };
    md.capped = held;

    let mut yr = if let Some(ref b) = base_ref {
        yearly_pattern(&s, Some(b))
    } else {
        let no_b: Option<&fn(i32) -> f64> = None;
        yearly_pattern(&s, no_b)
    };
    yr.capped = held;

    let raw_s = Series::new(y, start);
    let mut fests = if let Some(ref b) = base_ref {
        festivals_pattern(&raw_s, Some(b))
    } else {
        let no_b: Option<&fn(i32) -> f64> = None;
        festivals_pattern(&raw_s, no_b)
    };

    let mut out = vec![wk, md, yr];
    out.append(&mut fests);
    for p in &mut out {
        p.strength = strength(&p.factors);
    }
    out
}

fn stat_pred_id(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.as_bytes());
        h.update([0u8]);
    }
    hex::encode(&h.finalize()[..16])
}

fn pattern_to_bson(p: &Pattern) -> Document {
    let mut doc = doc! {
        "id": &p.id,
        "kind": &p.kind,
        "title": &p.title,
        "detail": &p.detail,
        "labels": &p.labels,
        "factors": &p.factors,
        "support": p.support as i32,
        "strength": p.strength,
        "status": &p.status,
        "uses": &p.uses,
    };
    if !p.problem.is_empty() {
        doc.insert("problem", &p.problem);
    }
    if let Some(ref c) = p.check {
        doc.insert(
            "check",
            doc! {
                "from": &c.from,
                "to": &c.to,
                "days": c.days as i32,
                "base": c.base_error,
                "with": c.with_error,
                "gain": c.gain,
            },
        );
    }
    if p.capped > 0 {
        doc.insert("capped", p.capped as i32);
    }
    if !p.next.is_empty() {
        doc.insert("next", &p.next);
    }
    doc
}

pub async fn pattern_book(
    db: &Arc<DocDb>,
    tid: &str,
    metal: &str,
    today: &str,
    found: &HashMap<String, Vec<Pattern>>,
) -> HashMap<String, Vec<StoredPattern>> {
    let mut out: HashMap<String, Vec<StoredPattern>> = HashMap::with_capacity(found.len());
    for (series, list) in found {
        let rows = list
            .iter()
            .cloned()
            .map(|p| StoredPattern {
                pattern: p,
                history: PatternHistory::default(),
            })
            .collect();
        out.insert(series.clone(), rows);
    }

    let m_bson = metal_to_bson(metal);
    let now = BsonDateTime::from_millis(Utc::now().timestamp_millis());
    let mut latest = Vec::new();
    let mut checks = Vec::new();

    for (series, list) in found {
        for p in list {
            let pid = stat_pred_id(&["pattern", tid, metal, series, &p.id]);
            let p_doc = doc! {
                "tid": tid,
                "c": m_bson,
                "series": series,
                "pid": &p.id,
                "day": today,
                "p": pattern_to_bson(p),
                "u_at": Bson::DateTime(now),
            };
            latest.push((pid, p_doc, today.to_string()));

            let gain = p
                .check
                .as_ref()
                .map(|c| round_to(c.gain, 4))
                .unwrap_or(0.0);
            let cid = stat_pred_id(&["pattern-check", tid, metal, series, &p.id, today]);
            let c_doc = doc! {
                "_id": &cid,
                "tid": tid,
                "c": m_bson,
                "series": series,
                "pid": &p.id,
                "day": today,
                "status": &p.status,
                "gain": gain,
            };
            checks.push((cid, c_doc));
        }
    }

    if !latest.is_empty() {
        if let Err(e) = db.upsert_pattern_docs_batch(latest).await {
            tracing::warn!("storing patterns failed: {e:#}");
        }
        if let Err(e) = db.upsert_pattern_checks_batch(checks).await {
            tracing::warn!("storing pattern checks failed: {e:#}");
        }
    }

    let mut since: HashMap<String, String> = HashMap::new();
    if let Ok(docs) = db.find_patterns(tid, m_bson).await {
        for d in docs {
            let s = d.get_str("series").unwrap_or_default();
            let pid = d.get_str("pid").unwrap_or_default();
            let first = d.get_str("first").unwrap_or_default().to_string();
            since.insert(format!("{s}|{pid}"), first);
        }
    }

    let from_n = day_number(today).unwrap_or(0);
    let after_day = day_string(from_n - 90);
    let mut hist: HashMap<String, PatternHistory> = HashMap::new();
    if let Ok(docs) = db.find_pattern_checks(tid, m_bson, &after_day).await {
        for d in docs {
            let s = d.get_str("series").unwrap_or_default();
            let pid = d.get_str("pid").unwrap_or_default();
            let key = format!("{s}|{pid}");
            let h = hist.entry(key).or_default();
            h.checks += 1;
            let status = d.get_str("status").unwrap_or_default().to_string();
            match status.as_str() {
                STATUS_ACTIVE => h.used += 1,
                STATUS_FAILED => h.errors += 1,
                STATUS_WEAK => h.weak += 1,
                _ => {}
            }
            h.recent.push(PatternDayCheck {
                day: d.get_str("day").unwrap_or_default().to_string(),
                status,
                gain: doc_f64(&d, "gain"),
            });
        }
    }

    for (series, rows) in &mut out {
        for row in rows {
            let key = format!("{series}|{}", row.pattern.id);
            if let Some(h) = hist.get(&key) {
                let mut cloned = h.clone();
                if cloned.recent.len() > 14 {
                    let start_i = cloned.recent.len() - 14;
                    cloned.recent = cloned.recent[start_i..].to_vec();
                }
                row.history = cloned;
            }
            if let Some(s) = since.get(&key) {
                row.history.since = s.clone();
            }
        }
    }
    out
}
