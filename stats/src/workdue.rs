use std::collections::HashMap;

use anyhow::Result;
use serde::Serialize;

use crate::algorithms::aimath::median;
use crate::algorithms::quant::base::quantile;
use crate::auth::{load_company, AuthState};
use crate::book::{day_number, day_string, decode_record_bson, ist_zone, today_number};
use crate::docdb::DocDb;
use crate::models::{Company, Record, WorkTemplate};
use crate::stats::round_to;

const DUE_TRUST: f64 = 6.0;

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
        let est = self.base + w * (raw - self.base);
        est.max(1.0)
    }
}

fn start_days(t: &WorkTemplate) -> i32 {
    if t.days > 0 {
        t.days
    } else {
        3
    }
}

fn work_grams(r: &Record) -> f64 {
    let mut best = r.net_mg.max(r.weight_mg);
    let mut sum_pieces = 0i64;
    for row in &r.piece_rows {
        sum_pieces += row.weight_mg;
    }
    best = best.max(sum_pieces);
    if best > 0 {
        best as f64 / 1000.0
    } else {
        0.0
    }
}

fn fit_due(samples: &[(f64, f64)], base: i32) -> DueFit {
    let base_f = base.max(1) as f64;
    let n = samples.len();
    if n == 0 {
        return DueFit {
            n: 0,
            base: base_f,
            median_d: base_f,
            median_g: 0.0,
            b: 0.0,
        };
    }
    let ds: Vec<f64> = samples.iter().map(|(d, _)| *d).collect();
    let gs: Vec<f64> = samples.iter().map(|(_, g)| *g).collect();
    let median_d = median(&ds);
    let median_g = median(&gs);

    let mut slopes = Vec::new();
    for i in 0..n {
        for j in (i + 1)..n {
            let dg = samples[j].1 - samples[i].1;
            if dg.abs() >= 1.0 {
                let s = ((samples[j].0 - samples[i].0) / dg).clamp(0.0, 2.0);
                slopes.push(s);
            }
        }
    }
    let mut b = if slopes.is_empty() {
        0.0
    } else {
        quantile(&slopes, 0.5)
    };
    if n < 3 {
        b = 0.0;
    }

    DueFit {
        n,
        base: base_f,
        median_d,
        median_g,
        b,
    }
}

fn plural_suffix(n: i32) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

fn format_short_date(day_str: &str) -> String {
    if let Ok(nd) = chrono::NaiveDate::parse_from_str(day_str, "%Y-%m-%d") {
        nd.format("%-d %b").to_string()
    } else {
        day_str.to_string()
    }
}

pub struct DueBook {
    pub today: i32,
    pub templates: Vec<WorkTemplate>,
    by_template: HashMap<String, WorkTemplate>,
    fits: HashMap<String, DueFit>,
    pub works: Vec<Record>,
}

impl DueBook {
    pub async fn load(db: &DocDb, auth: &AuthState, tid: &str) -> Result<Self> {
        let (company, raw_works) = tokio::try_join!(
            load_company(db, auth, tid),
            db.find_by_tid(&db.main_ks, "works", tid),
        )?;
        Ok(Self::from_company_and_rows(company, raw_works))
    }

    pub fn from_company_and_rows(company: Company, raw_works: Vec<(Vec<u8>, Vec<u8>, i64)>) -> Self {
        let today = today_number();
        let templates = company.work_templates;
        let mut by_template = HashMap::with_capacity(templates.len());
        for t in &templates {
            by_template.insert(t.id.clone(), t.clone());
        }

        let mut works = Vec::with_capacity(raw_works.len());
        let mut samples: HashMap<String, Vec<(f64, f64)>> = HashMap::new();
        for (_, raw, _) in raw_works {
            let Ok(r) = decode_record_bson("works", &raw, None) else {
                continue;
            };
            if r.is_delete {
                continue;
            }
            if !r.open && !r.is_settle {
                if let (Some(s_day), Some(d_day)) = (day_number(&r.date), day_number(&r.done_date))
                {
                    if d_day >= s_day {
                        let took = ((d_day - s_day).max(1) as f64).min(180.0);
                        samples
                            .entry(r.template_id.clone())
                            .or_default()
                            .push((took, work_grams(&r)));
                    }
                }
            }
            works.push(r);
        }

        let mut fits = HashMap::new();
        for t in &templates {
            let base = start_days(t);
            let s = samples.get(&t.id).map(|v| v.as_slice()).unwrap_or(&[]);
            fits.insert(t.id.clone(), fit_due(s, base));
        }

        Self {
            today,
            templates,
            by_template,
            fits,
            works,
        }
    }

    pub fn due(&self, r: &Record) -> WorkDue {
        if !r.due.is_empty() {
            if let (Some(start), Some(due_day)) = (day_number(&r.date), day_number(&r.due)) {
                let days = (due_day - start).max(1);
                let late = (self.today - due_day).max(0);
                let learned = self.fits.get(&r.template_id).map(|f| f.n).unwrap_or(0);
                return WorkDue {
                    id: r.id.clone(),
                    days,
                    due_date: r.due.clone(),
                    late,
                    learned,
                    pace: 1.0,
                };
            }
        }

        let fit = self.fits.get(&r.template_id);
        let base = self
            .by_template
            .get(&r.template_id)
            .map(start_days)
            .unwrap_or(3)
            .max(1) as f64;
        let (raw_days, learned) = match fit {
            Some(f) => (f.days(work_grams(r)), f.n),
            None => (base, 0),
        };
        let days = raw_days.round().max(1.0) as i32;
        let start = day_number(&r.date).unwrap_or(self.today);
        let due_day = start + days;
        let due_date = day_string(due_day);
        let late = (self.today - due_day).max(0);
        let pace = round_to(raw_days / base, 2);

        WorkDue {
            id: r.id.clone(),
            days,
            due_date,
            late,
            learned,
            pace,
        }
    }

    pub fn open_report(&self) -> WorkDueReport {
        let mut open_works: Vec<&Record> = self
            .works
            .iter()
            .filter(|r| r.open && !r.is_settle && !r.is_delete)
            .collect();
        open_works.sort_by(|a, b| {
            let ca = a.created_at.as_ref().map(|t| t.timestamp_millis()).unwrap_or(0);
            let cb = b.created_at.as_ref().map(|t| t.timestamp_millis()).unwrap_or(0);
            cb.cmp(&ca)
        });
        open_works.truncate(2000);

        let works = open_works.into_iter().map(|r| self.due(r)).collect();
        let templates = self
            .templates
            .iter()
            .map(|t| {
                let f = self.fits.get(&t.id).cloned().unwrap_or_else(|| fit_due(&[], start_days(t)));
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

        let _ = ist_zone();
        WorkDueReport {
            today: day_string(self.today),
            works,
            templates,
        }
    }

    pub fn late_notice_items(&self, customers: &HashMap<String, String>) -> InternalWorksDueResponse {
        let mut open_works: Vec<&Record> = self
            .works
            .iter()
            .filter(|r| r.open && r.due_sent.is_empty() && !r.is_settle && !r.is_delete)
            .collect();
        open_works.sort_by(|a, b| a.id.cmp(&b.id));
        open_works.truncate(5000);

        let mut late_items = Vec::new();
        for r in open_works {
            let d = self.due(r);
            if d.late < 1 {
                continue;
            }
            let what = self
                .by_template
                .get(&r.template_id)
                .map(|t| t.name.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(r.name.as_str());
            let cust_name = if !r.customer_name.is_empty() {
                r.customer_name.as_str()
            } else if let Some(n) = customers.get(&r.customer_id) {
                n.as_str()
            } else {
                ""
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
            late_items.push(LateNoticeItem {
                work_id: r.id.clone(),
                due: d,
                line,
            });
        }

        InternalWorksDueResponse {
            today: day_string(self.today),
            late_items,
        }
    }
}
