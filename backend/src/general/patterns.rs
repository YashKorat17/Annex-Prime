use std::collections::HashMap;
use std::sync::Arc;

use bson::{doc, Bson, DateTime as BsonDateTime, Document};
use chrono::Utc;
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::algorithms::quant::base::{clamp, round_to};
use crate::general::book::{day_number, day_string, ymd_of_day};
use crate::docdb::DocDb;
use crate::models::{is_zero_usize, metal_to_bson};

pub const STATUS_ACTIVE: &str = "active";
pub const STATUS_WEAK: &str = "weak";
pub const STATUS_FAILED: &str = "error";
pub const STATUS_LEARNING: &str = "learning";

const GAIN_TO_USE: f64 = 0.03;
const LOSS_TO_BLAME: f64 = -0.03;
const LEVEL_DAYS: usize = 28;

const fn civil_day(y: i32, m: i32, d: i32) -> i32 {
    let y = y - if m <= 2 { 1 } else { 0 };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn month_bounds(y: i32, m: u32) -> (i32, i32) {
    let first = civil_day(y, m as i32, 1);
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m as i32 + 1) };
    (first, civil_day(ny, nm, 1) - 1)
}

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
    yr_fest_month_avg: Vec<(i32, f64)>,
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
            let mut e = self.fest.iter().map(|p| p.factor(day)).product::<f64>();
            if self.yr.is_some() {
                let (y, m, _) = ymd_of_day(day);
                let ym = y * 12 + m as i32;
                if let Ok(idx) = self.yr_fest_month_avg.binary_search_by_key(&ym, |&(k, _)| k) {
                    e /= self.yr_fest_month_avg[idx].1;
                }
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
        return None;
    }
    let mut yr_fest_month_avg = Vec::new();
    if yr.is_some() && !fest.is_empty() {
        let mut months = Vec::new();
        for p in &fest {
            if let SlotFn::Festival(fi) = p.slot {
                let def = &FESTIVALS[fi];
                for fd in days_of(fi) {
                    for edge in [fd + def.from, fd + def.to] {
                        let (y, m, _) = ymd_of_day(edge);
                        months.push((y * 12 + m as i32, y, m));
                    }
                }
            }
        }
        months.sort_unstable_by_key(|x| x.0);
        months.dedup_by_key(|x| x.0);
        for (ym, y, m) in months {
            let (first_n, last_n) = month_bounds(y, m);
            let mut s = 0.0;
            for d in first_n..=last_n {
                s += fest.iter().map(|p| p.factor(d)).product::<f64>();
            }
            let avg = (s / (last_n - first_n + 1) as f64).max(1e-6);
            yr_fest_month_avg.push((ym, avg));
        }
    }
    Some(Multiplier {
        yr,
        md,
        fest,
        yr_fest_month_avg,
    })
}

pub fn ahead(mult: Option<&Multiplier>, day: i32, n: i32, m: i32) -> f64 {
    let Some(mult) = mult else { return 1.0 };
    if n <= 0 || m <= 0 {
        return 1.0;
    }
    let next: f64 = (day..day + n).map(|d| mult.factor(d)).sum();
    let past: f64 = (day - m..day).map(|d| mult.factor(d)).sum();
    if past <= 1e-9 {
        1.0
    } else {
        clamp((next / n as f64) / (past / m as f64), 0.25, 4.0)
    }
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
                if let Some(o) = festival_offset(fi, day) {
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

#[inline]
fn weekday_of(day: i32) -> usize {
    (day + 3).rem_euclid(7) as usize
}

#[inline]
fn month_of(day: i32) -> usize {
    (ymd_of_day(day).1 - 1) as usize
}

#[inline]
fn monthday_slot(day: i32) -> usize {
    let d = ymd_of_day(day).2;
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
    days: &'static [i32],
}

const FESTIVALS: [FestivalDef; 12] = [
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
        days: &[
            civil_day(2021, 11, 4),
            civil_day(2022, 10, 24),
            civil_day(2023, 11, 12),
            civil_day(2024, 10, 31),
            civil_day(2025, 10, 20),
            civil_day(2026, 11, 8),
            civil_day(2027, 10, 29),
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
        days: &[
            civil_day(2021, 5, 14),
            civil_day(2022, 5, 3),
            civil_day(2023, 4, 22),
            civil_day(2024, 5, 10),
            civil_day(2025, 4, 30),
            civil_day(2026, 4, 19),
            civil_day(2027, 5, 9),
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
        days: &[
            civil_day(2021, 10, 7),
            civil_day(2022, 9, 26),
            civil_day(2023, 10, 15),
            civil_day(2024, 10, 3),
            civil_day(2025, 9, 22),
            civil_day(2026, 10, 11),
            civil_day(2027, 9, 30),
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
        days: &[
            civil_day(2021, 10, 24),
            civil_day(2022, 10, 13),
            civil_day(2023, 11, 1),
            civil_day(2024, 10, 20),
            civil_day(2025, 10, 10),
            civil_day(2026, 10, 29),
            civil_day(2027, 10, 18),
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
        days: &[
            civil_day(2021, 8, 22),
            civil_day(2022, 8, 11),
            civil_day(2023, 8, 30),
            civil_day(2024, 8, 19),
            civil_day(2025, 8, 9),
            civil_day(2026, 8, 28),
            civil_day(2027, 8, 17),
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
        days: &[
            civil_day(2021, 4, 13),
            civil_day(2022, 4, 2),
            civil_day(2023, 3, 22),
            civil_day(2024, 4, 9),
            civil_day(2025, 3, 30),
            civil_day(2026, 3, 19),
            civil_day(2027, 4, 7),
        ],
    },
    // v1.76: festivals whose dates come from the public India holiday calendar the server reads once a day
    // (deepdive.rs, set_fetched_festivals); those of a fixed date are in the table too.
    FestivalDef { id: "holi", name: "Holi", from: -2, to: 0, dates: &[], days: &[] },
    FestivalDef { id: "ganesh-chaturthi", name: "Ganesh Chaturthi", from: -2, to: 1, dates: &[], days: &[] },
    FestivalDef { id: "onam", name: "Onam", from: -3, to: 0, dates: &[], days: &[] },
    FestivalDef { id: "eid", name: "Eid ul-Fitr", from: -3, to: 0, dates: &[], days: &[] },
    FestivalDef {
        id: "sankranti",
        name: "Makar Sankranti and Pongal",
        from: -1,
        to: 1,
        dates: &[],
        days: &[],
    },
    FestivalDef {
        id: "christmas",
        name: "Christmas and New Year",
        from: -4,
        to: 7,
        dates: &["2021-12-25", "2022-12-25", "2023-12-25", "2024-12-25", "2025-12-25", "2026-12-25", "2027-12-25", "2028-12-25", "2029-12-25"],
        days: &[
            civil_day(2021, 12, 25),
            civil_day(2022, 12, 25),
            civil_day(2023, 12, 25),
            civil_day(2024, 12, 25),
            civil_day(2025, 12, 25),
            civil_day(2026, 12, 25),
            civil_day(2027, 12, 25),
            civil_day(2028, 12, 25),
            civil_day(2029, 12, 25),
        ],
    },
];

/// FETCHED holds each festival's dates read from the public India holiday calendar (deepdive.rs, once a day), by
/// its place in FESTIVALS: they add the years and the festivals the table above does not hold, so the forecast
/// keeps seeing the festivals ahead.
static FETCHED: std::sync::LazyLock<parking_lot::RwLock<Vec<Vec<i32>>>> = std::sync::LazyLock::new(|| parking_lot::RwLock::new(vec![Vec::new(); FESTIVALS.len()]));

/// festival_for names the festival a holiday calendar's entry is, and how many days its own date is from the date
/// the festival counts from: Dussehra closes Navratri, 9 days after its first; Dhanteras is 2 days before Diwali.
pub fn festival_for(summary: &str) -> Option<(&'static str, i32)> {
    let s = summary.to_lowercase();
    let has = |w: &[&str]| w.iter().any(|x| s.contains(x));
    Some(if has(&["dhanteras"]) {
        ("diwali", 2)
    } else if has(&["diwali", "deepavali"]) && !has(&["day after", "bhai"]) {
        ("diwali", 0)
    } else if has(&["akshaya tritiya", "akha teej"]) {
        ("akshaya-tritiya", 0)
    } else if has(&["dussehra", "vijaya dashami", "vijayadashami"]) {
        ("navratri", -9)
    } else if has(&["karva chauth", "karwa chauth", "karaka chaturthi"]) {
        ("karva-chauth", 0)
    } else if has(&["raksha bandhan", "rakhi"]) {
        ("raksha-bandhan", 0)
    } else if has(&["ugadi", "gudi padwa"]) {
        ("gudi-padwa", 0)
    } else if has(&["holi"]) && !has(&["holika"]) {
        ("holi", 0)
    } else if has(&["ganesh chaturthi", "vinayaka chaturthi", "ganesha chaturthi"]) {
        ("ganesh-chaturthi", 0)
    } else if has(&["onam"]) {
        ("onam", 0)
    } else if has(&["eid ul-fitr", "id-ul-fitr", "eid al-fitr", "ramzan id", "eid-ul-fitr"]) {
        ("eid", 0)
    } else if has(&["makar sankranti", "pongal"]) {
        ("sankranti", 0)
    } else {
        return None;
    })
}

/// set_fetched_festivals keeps the dates read from the holiday calendar: (festival id, day number of the date it
/// counts from). An unknown id is left out.
pub fn set_fetched_festivals(dates: &[(String, i32)]) {
    let mut next = vec![Vec::new(); FESTIVALS.len()];
    for (id, d) in dates {
        if let Some(fi) = FESTIVALS.iter().position(|f| f.id == id) {
            next[fi].push(*d);
        }
    }
    *FETCHED.write() = next;
}

/// days_of is every date of a festival, the table's and the fetched, each once, in order. Dates within a week of
/// one another are the same festival (calendars differ by a day).
pub fn days_of(fi: usize) -> Vec<i32> {
    let mut all: Vec<i32> = FESTIVALS[fi].days.to_vec();
    if let Some(more) = FETCHED.read().get(fi) {
        for &d in more {
            if !all.iter().any(|x| (x - d).abs() <= 7) {
                all.push(d);
            }
        }
    }
    all.sort_unstable();
    all
}

/// festival_days is every festival's id, name, window and dates, for the Deep Dive's calendar.
pub fn festival_days() -> Vec<(&'static str, &'static str, i32, i32, Vec<i32>)> {
    FESTIVALS.iter().enumerate().map(|(fi, f)| (f.id, f.name, f.from, f.to, days_of(fi))).collect()
}

#[inline]
fn festival_offset(fi: usize, day: i32) -> Option<i32> {
    let f = &FESTIVALS[fi];
    days_of(fi)
        .iter()
        .map(|&d| day - d)
        .find(|&o| o >= f.from && o <= f.to)
}

#[inline]
fn festival_on(day: i32) -> bool {
    (0..FESTIVALS.len()).any(|fi| festival_offset(fi, day).is_some())
}

struct Series<'a> {
    y: &'a [f64],
    start: i32,
    prefix: Vec<f64>,
}

impl<'a> Series<'a> {
    fn new(y: &'a [f64], start: i32) -> Self {
        let mut prefix = Vec::with_capacity(y.len() + 1);
        prefix.push(0.0);
        let mut acc = 0.0;
        for &v in y {
            acc += v;
            prefix.push(acc);
        }
        Self { y, start, prefix }
    }

    #[inline]
    fn level(&self, i: usize) -> f64 {
        if i < LEVEL_DAYS || i > self.y.len() {
            0.0
        } else {
            (self.prefix[i] - self.prefix[i - LEVEL_DAYS]) / LEVEL_DAYS as f64
        }
    }

    fn rel(&self, base: Option<&Pattern>, i: usize) -> f64 {
        let Some(p) = base else { return 1.0 };
        if i < LEVEL_DAYS {
            return 1.0;
        }
        let m: f64 = ((i - LEVEL_DAYS)..i)
            .map(|j| p.factor(self.start + j as i32))
            .sum::<f64>()
            / LEVEL_DAYS as f64;
        if m <= 1e-9 {
            1.0
        } else {
            p.factor(self.start + i as i32) / m
        }
    }

    fn check(
        &self,
        from: usize,
        to: usize,
        base: Option<&Pattern>,
        p: &Pattern,
    ) -> PatternCheck {
        let from = from.max(LEVEL_DAYS);
        let to = to.min(self.y.len());
        let (mut e0, mut e1, mut n) = (0.0, 0.0, 0usize);
        for i in from..to {
            let l = self.level(i);
            if l <= 0.0 {
                continue;
            }
            let r = self.rel(Some(p), i);
            if (r - 1.0).abs() < 0.02 {
                continue;
            }
            let p0 = l * self.rel(base, i);
            e0 += (self.y[i] - p0).abs();
            e1 += (self.y[i] - p0 * r).abs();
            n += 1;
        }
        let mut c = PatternCheck {
            from: day_string(self.start + from as i32),
            to: day_string(self.start + from.max(to.saturating_sub(1)) as i32),
            days: n,
            ..Default::default()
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

fn judge(p: &mut Pattern, c: PatternCheck, min_days: usize) {
    let (gain, days) = (c.gain, c.days);
    p.check = Some(c);
    if p.factors.is_empty() || p.factors.iter().any(|x| !x.is_finite()) || !gain.is_finite() {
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
    let mid = pos.len() / 2;
    let (_, &mut med, _) = pos.select_nth_unstable_by(mid, f64::total_cmp);
    let ceiling = 8.0 * med;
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

fn extreme_indices(fs: &[f64]) -> (usize, usize) {
    let (mut best, mut slow) = (0usize, 0usize);
    for (k, &f) in fs.iter().enumerate() {
        if f > fs[best] {
            best = k;
        }
        if f < fs[slow] {
            slow = k;
        }
    }
    (best, slow)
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
    let (mut s, mut cnt) = ([0.0; 7], [0.0; 7]);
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
        *o = if avg <= 0.0 { 1.0 } else { clamp(*o / avg, 0.05, 5.0) };
    }
    out
}

fn weekday_pattern(s: &Series<'_>) -> Pattern {
    let mut p = Pattern {
        id: "weekday".into(),
        kind: "weekday".into(),
        title: "Days of the week".into(),
        labels: WEEKDAY_LABELS.iter().map(|x| (*x).to_string()).collect(),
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
    let check = s.check(train, n, None, &p);
    judge(&mut p, check, 14);
    p.factors = weekday_factors(s.y, s.start);
    p.support = n;
    let (best, slow) = extreme_indices(&p.factors);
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

fn monthday_factors(s: &Series<'_>, upto: usize, base: Option<&Pattern>) -> Vec<f64> {
    let (mut sums, mut cnt) = ([0.0; 4], [0.0; 4]);
    for i in 0..upto {
        let day = s.start + i as i32;
        let b = base.map_or(1.0, |p| p.factor(day));
        let v = if b > 1e-6 { s.y[i] / b } else { s.y[i] };
        let k = monthday_slot(day);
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
        *o = if avg <= 0.0 { 1.0 } else { clamp(*o / avg, 0.2, 5.0) };
    }
    out
}

fn monthday_pattern(s: &Series<'_>, base: Option<&Pattern>) -> Pattern {
    let mut p = Pattern {
        id: "monthday".into(),
        kind: "monthday".into(),
        title: "Weeks of the month".into(),
        labels: MONTHDAY_LABELS.iter().map(|x| (*x).to_string()).collect(),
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
    let check = s.check(train, n, base, &p);
    judge(&mut p, check, 20);
    p.factors = monthday_factors(s, n, base);
    p.support = n;
    let (best, slow) = extreme_indices(&p.factors);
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
    "January", "February", "March", "April", "May", "June",
    "July", "August", "September", "October", "November", "December",
];
const DAYS_IN_MONTH: [f64; 12] = [
    31.0, 28.0, 31.0, 30.0, 31.0, 30.0, 31.0, 31.0, 30.0, 31.0, 30.0, 31.0,
];

fn yearly_factors(s: &Series<'_>, upto: usize, base: Option<&Pattern>) -> (Vec<f64>, bool) {
    let y: Vec<f64> = (0..upto)
        .map(|i| {
            let b = base.map_or(1.0, |p| p.factor(s.start + i as i32));
            if b > 1e-6 { s.y[i] / b } else { s.y[i] }
        })
        .collect();
    let n = upto as f64;
    let mx = (n - 1.0) * 0.5;
    let my = crate::algorithms::quant::base::mean(&y);
    let (mut num, mut den) = (0.0, 0.0);
    for (i, &v) in y.iter().enumerate() {
        let di = i as f64 - mx;
        num += di * (v - my);
        den += di * di;
    }
    let slope = if den > 0.0 { num / den } else { 0.0 };
    let (mut sums, mut refs, mut cnt) = ([0.0; 12], [0.0; 12], [0.0f64; 12]);
    for (i, &v) in y.iter().enumerate() {
        let m = month_of(s.start + i as i32);
        let t = my + slope * (i as f64 - mx);
        sums[m] += v;
        refs[m] += if t < 0.05 * my { my } else { t };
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
    let avg: f64 = out
        .iter()
        .enumerate()
        .map(|(m, &f)| f * DAYS_IN_MONTH[m] / 365.0)
        .sum();
    if avg > 0.0 {
        for o in &mut out {
            *o /= avg;
        }
    }
    (out, ok)
}

fn yearly_pattern(s: &Series<'_>, base: Option<&Pattern>) -> Pattern {
    let mut p = Pattern {
        id: "yearly".into(),
        kind: "yearly".into(),
        title: "Months of the year".into(),
        labels: MONTH_LABELS.iter().map(|x| (*x).to_string()).collect(),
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
    let check = s.check(train, n, base, &p);
    judge(&mut p, check, 10);
    let (all, full) = yearly_factors(s, n, base);
    if full {
        p.factors = all;
    }
    p.support = n;
    let (best, slow) = extreme_indices(&p.factors);
    p.detail = format!(
        "{} sells most ({:.1}× an ordinary month's day, growth taken out), {} least ({:.1}×).",
        MONTH_LABELS[best], p.factors[best], MONTH_LABELS[slow], p.factors[slow]
    );
    p
}

fn offset_label(o: i32) -> String {
    match o {
        0 => "The day".into(),
        -1 => "Day before".into(),
        1 => "Day after".into(),
        ..0 => format!("{} days before", -o),
        _ => format!("Day {}", o + 1),
    }
}

fn festivals_pattern(s: &Series<'_>, base: Option<&Pattern>) -> Vec<Pattern> {
    let mut out = Vec::new();
    let end = s.start + s.y.len() as i32;
    for (fi, f) in FESTIVALS.iter().enumerate() {
        let mut seen = Vec::new();
        let mut years = Vec::new();
        let mut next = String::new();
        for d in days_of(fi) {
            // The table's own spelling of a date it holds; a fetched one is written out.
            let ds = f.dates.iter().zip(f.days).find(|&(_, &x)| x == d).map_or_else(|| day_string(d), |(s, _)| (*s).to_string());
            if d + f.to >= end {
                if next.is_empty() {
                    next = ds;
                }
                continue;
            }
            let i = d - s.start;
            if i + f.from < LEVEL_DAYS as i32 || s.level((i + f.from) as usize) <= 0.0 {
                continue;
            }
            seen.push(i);
            years.push(ds[..4].to_string());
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

        let factors = |list: &[i32]| -> Vec<f64> {
            (f.from..=f.to)
                .map(|o| {
                    let r: f64 = list
                        .iter()
                        .map(|&i| {
                            let l = s.level((i + f.from) as usize) * s.rel(base, (i + o) as usize);
                            if l <= 0.0 { 1.0 } else { s.y[(i + o) as usize] / l }
                        })
                        .sum();
                    clamp(r / list.len() as f64, 0.2, 10.0)
                })
                .collect()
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
            let (mut e0, mut e1) = (0.0, 0.0);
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
        let (peak, _) = extreme_indices(&p.factors);
        p.detail = format!(
            "Sales were {:.1}× an ordinary day at the most ({}), seen {} time{}: {}.",
            p.factors[peak],
            labels[peak].to_ascii_lowercase(),
            seen.len(),
            if seen.len() == 1 { "" } else { "s" },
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
    let base_ref = (wk.status == STATUS_ACTIVE).then_some(&wk);

    let mut md = monthday_pattern(&s, base_ref);
    md.capped = held;
    let mut yr = yearly_pattern(&s, base_ref);
    yr.capped = held;
    let raw_s = Series::new(y, start);
    let mut fests = festivals_pattern(&raw_s, base_ref);

    let mut out = Vec::with_capacity(3 + fests.len());
    out.push(wk);
    out.push(md);
    out.push(yr);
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
    let m_bson = metal_to_bson(metal);
    let now = BsonDateTime::from_millis(Utc::now().timestamp_millis());
    let mut latest = Vec::new();
    let mut checks = Vec::new();

    for (series, list) in found {
        let mut rows = Vec::with_capacity(list.len());
        for p in list {
            rows.push(StoredPattern {
                pattern: p.clone(),
                history: PatternHistory::default(),
            });
            let pid = stat_pred_id(&["pattern", tid, metal, series, &p.id]);
            latest.push((
                pid,
                doc! {
                    "tid": tid,
                    "c": m_bson,
                    "series": series,
                    "pid": &p.id,
                    "day": today,
                    "p": pattern_to_bson(p),
                    "u_at": Bson::DateTime(now),
                },
                today.to_string(),
            ));

            let gain = p.check.as_ref().map_or(0.0, |c| round_to(c.gain, 4));
            let cid = stat_pred_id(&["pattern-check", tid, metal, series, &p.id, today]);
            checks.push((
                cid.clone(),
                doc! {
                    "_id": &cid,
                    "tid": tid,
                    "c": m_bson,
                    "series": series,
                    "pid": &p.id,
                    "day": today,
                    "status": &p.status,
                    "gain": gain,
                },
            ));
        }
        out.insert(series.clone(), rows);
    }

    if !latest.is_empty() {
        let (r1, r2) = tokio::join!(
            db.upsert_pattern_docs_batch(latest),
            db.upsert_pattern_checks_batch(checks),
        );
        if let Err(e) = r1 {
            tracing::warn!("storing patterns failed: {e:#}");
        }
        if let Err(e) = r2 {
            tracing::warn!("storing pattern checks failed: {e:#}");
        }
    }

    let from_n = day_number(today).unwrap_or(0);
    let after_day = day_string(from_n - 90);
    let (pats_res, checks_res) = tokio::join!(
        db.find_patterns(tid, m_bson),
        db.find_pattern_checks(tid, m_bson, &after_day),
    );

    let mut since: FxHashMap<String, String> = FxHashMap::default();
    if let Ok(rows) = pats_res {
        for (s, pid, first) in rows {
            since.insert(format!("{s}|{pid}"), first);
        }
    }

    let mut hist: FxHashMap<String, PatternHistory> = FxHashMap::default();
    if let Ok(rows) = checks_res {
        for (s, pid, day, status, gain) in rows {
            let h = hist.entry(format!("{s}|{pid}")).or_default();
            h.checks += 1;
            match status.as_str() {
                STATUS_ACTIVE => h.used += 1,
                STATUS_FAILED => h.errors += 1,
                STATUS_WEAK => h.weak += 1,
                _ => {}
            }
            h.recent.push(PatternDayCheck { day, status, gain });
        }
    }

    for (series, rows) in &mut out {
        for row in rows {
            let key = format!("{series}|{}", row.pattern.id);
            if let Some(h) = hist.get(&key) {
                let mut cloned = h.clone();
                if cloned.recent.len() > 14 {
                    let drop_n = cloned.recent.len() - 14;
                    cloned.recent.drain(..drop_n);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_const_festival_days_match_date_strings() {
        for f in &FESTIVALS {
            for (d_str, &day_val) in f.dates.iter().zip(f.days) {
                assert_eq!(
                    day_number(d_str),
                    Some(day_val),
                    "festival {} date {d_str} mismatch",
                    f.id
                );
            }
        }
    }
}
