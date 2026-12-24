use std::collections::HashMap;
use std::hash::BuildHasher;
use std::sync::Arc;

use rustc_hash::FxHashMap;
use serde::Serialize;

use crate::algorithms::quant::base::quantile;
use crate::general::book::{day_number, day_string, today_number, ymd_of_day, Rows};
use crate::models::{Company, Record, WorkTemplate};
use crate::general::stats::round_to;

const DUE_TRUST: f64 = 6.0;
const SHORT_MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkDue {
    pub id: String,
    pub days: i32,
    pub due_date: String,
    pub late: i32,
    pub learned: usize,
    pub pace: f64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateDue {
    pub template_id: String,
    pub start: i32,
    pub learned: usize,
    pub days: f64,
    pub usual_grams: f64,
    pub per_ten_grams: f64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkDueReport {
    pub today: String,
    pub works: Vec<WorkDue>,
    pub templates: Vec<TemplateDue>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LateNoticeItem {
    pub work_id: String,
    pub due: WorkDue,
    pub line: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InternalWorksDueResponse {
    pub today: String,
    pub late_items: Vec<LateNoticeItem>,
}

#[derive(Clone, Debug, Default)]
struct DueFit {
    n: usize,
    base: f64,
    median_d: f64,
    median_g: f64,
    b: f64,
}

impl DueFit {
    fn days(&self, grams: f64) -> f64 {
        let g = if grams > 0.0 { grams } else { self.median_g };
        let w = self.n as f64 / (DUE_TRUST + self.n as f64);
        let raw = self.median_d + self.b * (g - self.median_g);
        (self.base + w * (raw - self.base)).max(1.0)
    }
}

/// DUE_SAMPLES is how many finished works of a template, the newest, say how long the next one takes: the fit looks at
/// every pair of them, so their number must have an end.
const DUE_SAMPLES: usize = 300;

#[inline]
fn start_days(t: &WorkTemplate) -> i32 {
    if t.days > 0 { t.days } else { 3 }
}

fn work_grams(r: &Record) -> f64 {
    let sum_pieces: i64 = r.piece_rows.iter().map(|row| row.weight_mg).sum();
    let best = r.net_mg.max(r.weight_mg).max(sum_pieces);
    if best > 0 { best as f64 / 1000.0 } else { 0.0 }
}

fn fit_due(samples: &[(f64, f64)], base: i32) -> DueFit {
    let base_f = base.max(1) as f64;
    let n = samples.len();
    if n == 0 {
        return DueFit {
            base: base_f,
            median_d: base_f,
            ..Default::default()
        };
    }
    let ds: Vec<f64> = samples.iter().map(|&(d, _)| d).collect();
    let gs: Vec<f64> = samples.iter().map(|&(_, g)| g).collect();
    let median_d = quantile(&ds, 0.5);
    let median_g = quantile(&gs, 0.5);

    let b = if n < 3 {
        0.0
    } else {
        let mut slopes = Vec::new();
        for i in 0..n {
            for j in (i + 1)..n {
                let dg = samples[j].1 - samples[i].1;
                if dg.abs() >= 1.0 {
                    slopes.push(((samples[j].0 - samples[i].0) / dg).clamp(0.0, 2.0));
                }
            }
        }
        if slopes.is_empty() { 0.0 } else { quantile(&slopes, 0.5) }
    };

    DueFit {
        n,
        base: base_f,
        median_d,
        median_g,
        b,
    }
}

#[inline]
fn plural_suffix(n: i32) -> &'static str {
    if n == 1 { "" } else { "s" }
}

fn format_short_date(day_str: &str) -> String {
    if let Some(dn) = day_number(day_str) {
        let (_, m, d) = ymd_of_day(dn);
        format!("{d} {}", SHORT_MONTHS[(m - 1) as usize])
    } else {
        day_str.to_string()
    }
}

pub struct DueBook {
    pub today: i32,
    pub templates: Vec<WorkTemplate>,
    by_template: FxHashMap<String, WorkTemplate>,
    fits: FxHashMap<String, DueFit>,
    pub works: Vec<Arc<Record>>,
}

impl DueBook {
    pub fn build(company: Company, rows: &Rows) -> Self {
        let today = today_number();
        let templates = company.work_templates;
        let by_template: FxHashMap<String, WorkTemplate> = templates
            .iter()
            .map(|t| (t.id.clone(), t.clone()))
            .collect();

        let mut works = Vec::new();
        let mut samples: FxHashMap<String, Vec<(i32, f64, f64)>> = FxHashMap::default();
        for r in rows.iter() {
            if !r.open && !r.is_settle {
                if let (Some(s_day), Some(d_day)) = (r.date_day, day_number(&r.done_date)) {
                    if d_day >= s_day {
                        let took = ((d_day - s_day).max(1) as f64).min(180.0);
                        samples
                            .entry(r.template_id.clone())
                            .or_default()
                            .push((d_day, took, work_grams(r)));
                    }
                }
            }
            works.push(r.clone());
        }

        let fits = templates
            .iter()
            .map(|t| {
                let mut s = samples.remove(&t.id).unwrap_or_default();
                s.sort_unstable_by_key(|x| std::cmp::Reverse(x.0));
                let newest: Vec<(f64, f64)> = s.iter().take(DUE_SAMPLES).map(|x| (x.1, x.2)).collect();
                (t.id.clone(), fit_due(&newest, start_days(t)))
            })
            .collect();

        Self {
            today,
            templates,
            by_template,
            fits,
            works,
        }
    }

    pub fn due(&self, r: &Record) -> WorkDue {
        let fit = self.fits.get(&r.template_id);
        let learned = fit.map_or(0, |f| f.n);
        if !r.due.is_empty() {
            if let (Some(start), Some(due_day)) = (r.date_day, day_number(&r.due)) {
                return WorkDue {
                    id: r.id.clone(),
                    days: (due_day - start).max(1),
                    due_date: r.due.clone(),
                    late: (self.today - due_day).max(0),
                    learned,
                    pace: 1.0,
                };
            }
        }

        let base = self
            .by_template
            .get(&r.template_id)
            .map_or(3, start_days)
            .max(1) as f64;
        let raw_days = fit.map_or(base, |f| f.days(work_grams(r)));
        let days = raw_days.round().max(1.0) as i32;
        let due_day = r.date_day.unwrap_or(self.today) + days;
        WorkDue {
            id: r.id.clone(),
            days,
            due_date: day_string(due_day),
            late: (self.today - due_day).max(0),
            learned,
            pace: round_to(raw_days / base, 2),
        }
    }

    pub fn open_report(&self) -> WorkDueReport {
        let mut open_works: Vec<&Record> = self
            .works
            .iter()
            .map(Arc::as_ref)
            .filter(|r| r.open && !r.is_settle && !r.is_delete)
            .collect();
        open_works.sort_by(|a, b| {
            let ca = a.created_at.as_ref().map_or(0, |t| t.timestamp_millis());
            let cb = b.created_at.as_ref().map_or(0, |t| t.timestamp_millis());
            cb.cmp(&ca)
        });
        open_works.truncate(2000);

        let works = open_works.into_iter().map(|r| self.due(r)).collect();
        let templates = self
            .templates
            .iter()
            .map(|t| {
                let fallback;
                let f = match self.fits.get(&t.id) {
                    Some(f) => f,
                    None => {
                        fallback = fit_due(&[], start_days(t));
                        &fallback
                    }
                };
                TemplateDue {
                    template_id: t.id.clone(),
                    start: start_days(t),
                    learned: f.n,
                    days: round_to(f.days(f.median_g), 1),
                    usual_grams: round_to(f.median_g, 3),
                    per_ten_grams: round_to(
                        10.0 * f.b * f.n as f64 / (DUE_TRUST + f.n as f64),
                        2,
                    ),
                }
            })
            .collect();

        WorkDueReport {
            today: day_string(self.today),
            works,
            templates,
        }
    }

    pub fn late_notice_items<S: BuildHasher>(
        &self,
        customers: &HashMap<String, String, S>,
    ) -> InternalWorksDueResponse {
        let mut open_works: Vec<&Record> = self
            .works
            .iter()
            .map(Arc::as_ref)
            .filter(|r| r.open && r.due_sent.is_empty() && !r.is_settle && !r.is_delete)
            .collect();
        open_works.sort_by(|a, b| a.id.cmp(&b.id));
        open_works.truncate(5000);

        let late_items = open_works
            .into_iter()
            .filter_map(|r| {
                let d = self.due(r);
                if d.late < 1 {
                    return None;
                }
                let what = self
                    .by_template
                    .get(&r.template_id)
                    .map(|t| t.name.as_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or(r.name.as_str());
                let cust_name = if !r.customer_name.is_empty() {
                    r.customer_name.as_str()
                } else {
                    customers.get(&r.customer_id).map_or("", String::as_str)
                };
                let who = if cust_name.is_empty() {
                    String::new()
                } else {
                    format!(" with {cust_name}")
                };
                let due_fmt = format_short_date(&d.due_date);
                let line = format!(
                    "{} {}{} is not finished: expected in {} day{}, by {} ({} day{} late)",
                    r.code,
                    what,
                    who,
                    d.days,
                    plural_suffix(d.days),
                    due_fmt,
                    d.late,
                    plural_suffix(d.late)
                );
                Some(LateNoticeItem {
                    work_id: r.id.clone(),
                    due: d,
                    line,
                })
            })
            .collect();

        InternalWorksDueResponse {
            today: day_string(self.today),
            late_items,
        }
    }
}
