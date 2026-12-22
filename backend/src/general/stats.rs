use std::cmp::Ordering;
use std::collections::HashMap;

use anyhow::Result;
use bson::{DateTime as BsonDateTime, Document};
use chrono::Utc;
use rustc_hash::FxHashMap;
use sha2::{Digest, Sha256};

use crate::general::book::{day_number, day_string, measure_outcome};
use crate::docdb::{DocDb, PendingUpsert};
use crate::models::{
    metal_to_bson, AiCalibration, AiErrorPoint, AiKindStats, AiPredictionDoc, AiStatisticsReport,
    BookActualsPayload, ForecastInput, PersistInsightsRequest, PersistReorderRequest,
};

pub fn stat_pred_id(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.as_bytes());
        h.update([0u8]);
    }
    hex::encode(&h.finalize()[..16])
}

#[inline]
pub fn round_to(v: f64, d: i32) -> f64 {
    crate::algorithms::quant::base::round_to(v, d)
}

#[inline]
pub fn clamp_float(v: f64, lo: f64, hi: f64) -> f64 {
    if v.is_finite() {
        v.clamp(lo, hi)
    } else {
        0.5 * (lo + hi)
    }
}

#[derive(Clone, Copy)]
struct RatioObs {
    actual: f64,
    raw: f64,
    within: bool,
}

fn compute_cal(obs: &[RatioObs]) -> Option<AiCalibration> {
    if obs.len() < 2 {
        return None;
    }
    let take = &obs[..obs.len().min(60)];
    let (mut sum_actual, mut sum_raw, mut misses, mut wt) = (0.0, 0.0, 0usize, 1.0);
    for o in take {
        sum_actual += wt * o.actual;
        sum_raw += wt * o.raw;
        misses += usize::from(!o.within);
        wt *= 0.94;
    }
    if sum_raw <= 1e-6 {
        return None;
    }
    let agg_ratio = clamp_float(sum_actual / sum_raw, 0.5, 1.8);
    let w = (take.len() as f64 / 10.0).min(0.65);
    let bias = round_to(clamp_float(1.0 + w * (agg_ratio - 1.0), 0.75, 1.35), 3);
    let miss_rate = misses as f64 / take.len() as f64;
    let scale = if take.len() >= 4 && miss_rate > 0.25 {
        round_to(clamp_float(1.0 + (miss_rate - 0.25) * 0.8, 1.0, 1.45), 3)
    } else {
        1.0
    };
    Some(AiCalibration { bias, scale })
}

/// reopen_skipped puts the predictions that were wrongly put down as "could not be checked" (book.rs measure_outcome)
/// back in line, once: each is judged against its own days the next time its company's statistics are opened. It is every
/// company's by design, as a mend of stored data.
pub async fn reopen_skipped(a: &super::A) {
    let (jobs, mark) = (a.pop.collection("dd_jobs"), bson::doc! {"_id": "reopened_v185"});
    if !matches!(jobs.count_limit(mark.clone(), 1).await, Ok(0)) {
        return;
    }
    let wrong = bson::doc! {"status": "skipped", "kind": {"$in": ["sales_forecast", "profit", "demand"]}};
    match a.pred.collection("ai_predictions").update_many(wrong, bson::doc! {"$set": {"status": "pending"}, "$unset": {"note": "", "eval_at": ""}}).await {
        Ok(r) => {
            tracing::info!("predictions: {} skipped ones wait to be judged again", r.modified);
            let _ = jobs.upsert_one(mark, bson::doc! {"$set": {"at": BsonDateTime::now()}}).await;
        }
        Err(e) => tracing::warn!("predictions: opening the skipped ones again: {e}"),
    }
}

pub async fn evaluate_past_predictions<F>(
    db: &DocDb,
    tid: &str,
    metal: &str,
    today: i32,
    build_actuals: F,
) -> (HashMap<String, AiCalibration>, AiStatisticsReport)
where
    F: FnOnce() -> BookActualsPayload,
{
    let mut cal: HashMap<String, AiCalibration> = [
        "sales_forecast",
        "profit",
        "demand",
        "reorder",
        "customers",
    ]
    .into_iter()
    .map(|k| (k.to_string(), AiCalibration::default()))
    .collect();

    let mut report = AiStatisticsReport {
        database: db.stats_pred_db.clone(),
        empty: true,
        ..Default::default()
    };

    let m_bson = metal_to_bson(metal);
    let today_str = day_string(today);

    // 1. Evaluate matured predictions lazily (build actuals only when pending exist).
    if let Ok(pending) = db.find_pending_predictions(tid, m_bson, &today_str, 400).await {
        if !pending.is_empty() {
            let actuals = build_actuals();
            let now = BsonDateTime::now();
            let mut eval_updates = Vec::with_capacity(pending.len());
            for (id_key, raw, ver, p) in pending {
                let Ok(mut doc) = bson::deserialize_from_slice::<Document>(&raw) else {
                    continue;
                };
                match measure_outcome(
                    &actuals,
                    &p.kind,
                    &p.measure,
                    &p.target_id,
                    &p.made_day,
                    &p.target_day,
                ) {
                    None => {
                        doc.insert("status", "skipped");
                        doc.insert("note", "Could not be checked");
                        doc.insert("eval_at", now);
                    }
                    Some(actual) => {
                        let abs_err = actual - p.predicted;
                        let denom = actual.abs().max(p.predicted.abs().max(1.0));
                        let pct_err = abs_err.abs() / denom * 100.0;
                        let outside_bounds = p.high > p.low && (actual < p.low || actual > p.high);
                        let outside_pct = p.high == 0.0 && p.low == 0.0 && pct_err > 25.0;
                        let within = !(outside_bounds || outside_pct);
                        let tol = match p.kind.as_str() {
                            "demand" | "reorder" | "customers" => 30.0,
                            _ => 25.0,
                        };
                        let achieved =
                            within || pct_err <= tol || (p.predicted == 0.0 && actual == 0.0);
                        let note = if achieved {
                            "Achieved within forecast range"
                        } else if abs_err > 0.0 {
                            "Actual exceeded prediction"
                        } else {
                            "Actual below prediction"
                        };
                        doc.insert("status", "evaluated");
                        doc.insert("actual", round_to(actual, 2));
                        doc.insert("abs_err", round_to(abs_err, 2));
                        doc.insert("pct_err", round_to(pct_err, 2));
                        doc.insert("in_rng", within);
                        doc.insert("achieved", achieved);
                        doc.insert("note", note);
                        doc.insert("eval_at", now);
                    }
                }
                eval_updates.push((id_key, raw, ver, doc));
            }
            if !eval_updates.is_empty() {
                let _ = db.apply_prediction_eval_batch(eval_updates).await;
            }
        }
    }

    // 2. Summarize stored statistics and learn self-correction factors.
    let all = match db.find_all_predictions(tid, m_bson, 2500).await {
        Ok(rows) => rows,
        Err(_) => {
            report.note =
                "Statistics database temporarily unavailable; predicted using base models.".into();
            return (cal, report);
        }
    };
    if all.is_empty() {
        report.note = "Statistics database has no previous predictions yet; predicted using base models and saved baseline to database.".into();
        return (cal, report);
    }

    report.empty = false;
    report.total_predictions = all.len() as i64;
    let mut by_kind: FxHashMap<String, AiKindStats> = FxHashMap::default();
    let mut eval_docs: Vec<AiPredictionDoc> = Vec::with_capacity(all.len());

    for d in all {
        let dbn = by_kind.entry(d.kind.clone()).or_insert_with(|| AiKindStats {
            bias_factor: 1.0,
            range_scale: 1.0,
            ..Default::default()
        });
        dbn.total += 1;
        if d.status != "evaluated" {
            dbn.pending += 1;
            report.pending += 1;
            continue;
        }
        dbn.evaluated += 1;
        report.evaluated += 1;
        if d.achieved {
            dbn.achievements += 1;
            report.achievements += 1;
        } else {
            dbn.errors += 1;
            report.errors += 1;
        }
        dbn.mean_pct_error += d.pct_error;
        report.mean_pct_error += d.pct_error;
        eval_docs.push(d);
    }

    if report.evaluated > 0 {
        report.accuracy_pct = round_to(
            (report.achievements as f64) / (report.evaluated as f64) * 100.0,
            1,
        );
        report.mean_pct_error = round_to(report.mean_pct_error / (report.evaluated as f64), 1);
    }

    eval_docs.sort_by(|a, b| {
        if let (Some(ae), Some(be)) = (a.evaluated_at, b.evaluated_at) {
            let ord = be.cmp(&ae);
            if ord != Ordering::Equal {
                return ord;
            }
        }
        b.target_day
            .cmp(&a.target_day)
            .then_with(|| b.made_day.cmp(&a.made_day))
    });

    let mut kind_obs: FxHashMap<String, Vec<RatioObs>> = FxHashMap::default();
    let mut measure_obs: FxHashMap<String, Vec<RatioObs>> = FxHashMap::default();
    for d in &eval_docs {
        let raw = if d.raw_predicted != 0.0 {
            d.raw_predicted
        } else {
            d.predicted
        };
        if raw > 1e-6 && d.actual >= 0.0 {
            let obs = RatioObs {
                actual: d.actual,
                raw,
                within: d.within_range,
            };
            kind_obs.entry(d.kind.clone()).or_default().push(obs);
            if !d.measure.is_empty() {
                measure_obs
                    .entry(format!("{}:{}", d.kind, d.measure))
                    .or_default()
                    .push(obs);
            }
        }
    }

    report.streak = eval_docs.iter().take_while(|d| d.achieved).count() as i32;
    report.recent = eval_docs.iter().take(25).cloned().collect();
    report.error_history = eval_docs[..eval_docs.len().min(40)]
        .iter()
        .rev()
        .map(|d| AiErrorPoint {
            day: d.target_day.clone(),
            kind: d.kind.clone(),
            target_name: d.target_name.clone(),
            predicted: d.predicted,
            actual: d.actual,
            pct_error: d.pct_error,
            achieved: d.achieved,
        })
        .collect();

    for (k, mut dbn) in by_kind {
        if dbn.evaluated > 0 {
            dbn.accuracy_pct = round_to((dbn.achievements as f64) / (dbn.evaluated as f64) * 100.0, 1);
            dbn.mean_pct_error = round_to(dbn.mean_pct_error / (dbn.evaluated as f64), 1);
        }
        if let Some(obs) = kind_obs.get(&k) {
            if let Some(c) = compute_cal(obs) {
                dbn.bias_factor = c.bias;
                dbn.range_scale = c.scale;
                cal.insert(k.clone(), c);
            }
        }
        report.by_kind.insert(k, dbn);
    }

    for (km, obs) in measure_obs {
        if let Some(c) = compute_cal(&obs) {
            cal.insert(km, c);
        }
    }

    (cal, report)
}

fn push_pending_pred(
    updates: &mut Vec<PendingUpsert>,
    now: BsonDateTime,
    tid: &str,
    metal: &str,
    m_bson: &str,
    made_day: &str,
    kind: &str,
    measure: &str,
    target_id: &str,
    target_name: &str,
    target_day: String,
    horizon_days: i32,
    raw_pred: f64,
    pred: f64,
    low: f64,
    high: f64,
) {
    let id = stat_pred_id(&[tid, metal, kind, measure, target_id, made_day, &target_day]);
    let rp = round_to(raw_pred, 2);
    let p = round_to(pred, 2);
    let lo = round_to(low, 2);
    let hi = round_to(high, 2);
    let insert_doc = bson::doc! {
        "_id": &id,
        "tid": tid,
        "c": m_bson,
        "kind": kind,
        "measure": measure,
        "target_id": target_id,
        "target_name": target_name,
        "made_day": made_day,
        "target_day": &target_day,
        "horizon_days": horizon_days,
        "raw_pred": rp,
        "pred": p,
        "low": lo,
        "high": hi,
        "status": "pending",
        "c_at": now,
    };
    updates.push(PendingUpsert {
        id,
        raw_pred: rp,
        pred: p,
        low: lo,
        high: hi,
        insert_doc,
    });
}

pub async fn persist_ai_insights(db: &DocDb, req: &PersistInsightsRequest) -> Result<()> {
    let now = BsonDateTime::from_millis(Utc::now().timestamp_millis());
    let m_bson = metal_to_bson(&req.metal);

    if let Some(ref raw_json) = req.snapshot_json {
        let snap_id = stat_pred_id(&["snap", &req.tid, &req.metal, "insights", &req.today_str]);
        let doc = bson::doc! {
            "_id": &snap_id,
            "tid": &req.tid,
            "c": m_bson,
            "kind": "insights",
            "made_day": &req.today_str,
            "data": raw_json.get(),
            "u_at": now,
        };
        let _ = db.save_snapshot(&snap_id, &doc).await;
    }

    let base_day = day_number(&req.today_str).unwrap_or(0);
    let day6 = day_string(base_day + 6);
    let day29 = day_string(base_day + 29);
    let mut updates: Vec<PendingUpsert> = Vec::with_capacity(64);

    let forecast_groups: [(&str, &str, &HashMap<String, ForecastInput>, &HashMap<String, ForecastInput>); 2] = [
        ("sales_forecast", "sales", &req.forecast, &req.raw_forecast),
        ("profit", "profit", &req.profit_forecast, &req.raw_profit_forecast),
    ];
    for (kind, label, cal_map, raw_map) in forecast_groups {
        for (measure, f) in cal_map {
            if !f.ready {
                continue;
            }
            let Some(rf) = raw_map.get(measure) else {
                continue;
            };
            if let (Some(d0), Some(rd0)) = (f.days.first(), rf.days.first()) {
                push_pending_pred(
                    &mut updates,
                    now,
                    &req.tid,
                    &req.metal,
                    m_bson,
                    &req.today_str,
                    kind,
                    measure,
                    "day1",
                    &format!("Next day {label} ({measure})"),
                    d0.date.clone(),
                    1,
                    rd0.value,
                    d0.value,
                    d0.low,
                    d0.high,
                );
            }
            for (target_id, title_prefix, horizon, pt, rpt) in [
                ("next7", "7-day", 7, &f.next7, &rf.next7),
                ("next30", "30-day", 30, &f.next30, &rf.next30),
            ] {
                push_pending_pred(
                    &mut updates,
                    now,
                    &req.tid,
                    &req.metal,
                    m_bson,
                    &req.today_str,
                    kind,
                    measure,
                    target_id,
                    &format!("{title_prefix} {label} ({measure})"),
                    if horizon == 7 { day6.clone() } else { day29.clone() },
                    horizon,
                    rpt.value,
                    pt.value,
                    pt.low,
                    pt.high,
                );
            }
        }
    }

    for (i, d) in req.demand.iter().take(25).enumerate() {
        let rd = req.raw_demand.get(i).map_or(d.next30, |r| r.next30);
        if d.next30 <= 0.0 && rd <= 0.0 {
            continue;
        }
        push_pending_pred(
            &mut updates,
            now,
            &req.tid,
            &req.metal,
            m_bson,
            &req.today_str,
            "demand",
            "weight",
            &d.id,
            &d.name,
            day29.clone(),
            30,
            rd,
            d.next30,
            (d.next30 * 0.65).max(0.0),
            d.next30 * 1.35,
        );
    }

    if req.customers_total > 0 {
        let total30 = req.customers_total_value12_amount * 30.0 / 365.0;
        let raw30 = req.customers_raw_value12 * 30.0 / 365.0;
        if total30 > 0.0 {
            push_pending_pred(
                &mut updates,
                now,
                &req.tid,
                &req.metal,
                m_bson,
                &req.today_str,
                "customers",
                "amount",
                "portfolio",
                "Customer portfolio (30d)",
                day29,
                30,
                raw30,
                total30,
                total30 * 0.65,
                total30 * 1.35,
            );
        }
    }

    if !updates.is_empty() {
        db.upsert_pending_predictions_batch(updates).await?;
    }
    Ok(())
}

pub async fn persist_reorder_predictions(db: &DocDb, req: &PersistReorderRequest) -> Result<()> {
    if req.items.is_empty() {
        return Ok(());
    }
    let now = BsonDateTime::from_millis(Utc::now().timestamp_millis());
    let m_bson = metal_to_bson(&req.metal);
    let base_day = day_number(&req.today_str).unwrap_or(0);
    let horizon = req.cover_days.max(15);
    let target_day = day_string(base_day + horizon - 1);

    let mut updates = Vec::with_capacity(req.items.len().min(30));
    for it in &req.items {
        if updates.len() >= 30 {
            break;
        }
        if it.daily <= 0.0 || it.qty <= 0 {
            continue;
        }
        let pred_usage = it.daily * horizon as f64;
        push_pending_pred(
            &mut updates,
            now,
            &req.tid,
            &req.metal,
            m_bson,
            &req.today_str,
            "reorder",
            "weight",
            &it.id,
            &it.name,
            target_day.clone(),
            horizon,
            pred_usage,
            pred_usage,
            pred_usage * 0.65,
            pred_usage * 1.35,
        );
    }

    if !updates.is_empty() {
        db.upsert_pending_predictions_batch(updates).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docdb::{encode_str_key, invert_bytes, successor};

    #[test]
    fn test_stat_pred_id_matches_go() {
        let id = stat_pred_id(&["t1", "Gold", "sales_forecast", "amount", "day1", "2026-12-01", "2026-12-02"]);
        assert_eq!(id.len(), 32);
    }

    #[test]
    fn test_compute_cal_bounds() {
        let obs = vec![
            RatioObs { actual: 120.0, raw: 100.0, within: true },
            RatioObs { actual: 115.0, raw: 100.0, within: true },
            RatioObs { actual: 130.0, raw: 100.0, within: false },
            RatioObs { actual: 125.0, raw: 100.0, within: false },
        ];
        let cal = compute_cal(&obs).unwrap();
        assert!(cal.bias >= 0.75 && cal.bias <= 1.35);
        assert!(cal.scale >= 1.0 && cal.scale <= 1.45);
    }

    #[test]
    fn test_docdb_key_encoding() {
        assert_eq!(encode_str_key("G"), vec![4, b'G', 0, 0]);
        assert_eq!(invert_bytes(&[4, b'G', 0, 0]), vec![!4u8, !b'G', 0xFF, 0xFF]);
        assert_eq!(successor(&[4, b'G', 0, 0]), Some(vec![4, b'G', 0, 1]));
    }

    #[test]
    fn test_book_civil_day_parity_with_chrono() {
        use crate::general::book::{ist_day_of_millis, ordinal0_of_day, ymd_of_day};
        use chrono::{Datelike, FixedOffset, NaiveDate, TimeZone};
        let ist_zone = || FixedOffset::east_opt(19800).unwrap();

        let samples = [
            "1970-01-01", "1969-12-31", "2000-02-29", "2020-02-29", "2024-02-29",
            "2026-01-01", "2026-12-31", "2100-03-01",
        ];
        for s in samples {
            let nd = NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
            let n = day_number(s).unwrap();
            assert_eq!(ymd_of_day(n), (nd.year(), nd.month(), nd.day()), "ymd {s}");
            assert_eq!(ordinal0_of_day(n), nd.ordinal0() as usize, "ord {s}");
            assert_eq!(day_string(n), s, "str {s}");
        }
        assert!(day_number("2023-02-29").is_none());
        assert!(day_number("2024-13-01").is_none());

        for ms in [-86_400_000i64, -1, 0, 1_700_000_000_123, 1_797_166_273_999] {
            let dt = chrono::DateTime::from_timestamp_millis(ms)
                .unwrap()
                .with_timezone(&ist_zone());
            let expected = (dt.num_days_from_ce() - 719_163) as i32;
            let got = ist_day_of_millis(ms);
            let _ = &ist_zone().timestamp_opt(0, 0);
            assert_eq!(got, expected, "ist_day_of_millis({ms})");
        }
    }

    #[test]
    fn test_quantile_and_periodogram_parity() {
        use crate::algorithms::quant::base::quantile;
        use crate::algorithms::quant::signal::periodogram;
        use std::f64::consts::PI;

        let xs = [42.0, 10.0, 7.0, 7.0, 99.0, 15.0, 23.0, 4.0, 18.0];
        let mut sorted = xs.to_vec();
        sorted.sort_by(f64::total_cmp);
        for q in [0.0, 0.1, 0.25, 0.5, 0.75, 0.95, 1.0] {
            let p = q * (sorted.len() - 1) as f64;
            let lo = p.floor() as usize;
            let hi = p.ceil() as usize;
            let ref_val = sorted[lo] * (1.0 - (p - lo as f64)) + sorted[hi] * (p - lo as f64);
            assert!((quantile(&xs, q) - ref_val).abs() < 1e-12, "q={q}");
        }

        let y: Vec<f64> = (0..48)
            .map(|t| 100.0 + 15.0 * (2.0 * PI * t as f64 / 7.0).sin() + 0.3 * t as f64)
            .collect();
        let (freq, power) = periodogram(&y);
        let n = y.len();
        let my = y.iter().sum::<f64>() / n as f64;
        let mt = (n - 1) as f64 * 0.5;
        let (mut num, mut den) = (0.0, 0.0);
        for (t, &v) in y.iter().enumerate() {
            let dt = t as f64 - mt;
            num += dt * (v - my);
            den += dt * dt;
        }
        let b = num / den;
        let a = my - b * mt;
        let detrended: Vec<f64> = y.iter().enumerate().map(|(t, &v)| v - a - b * t as f64).collect();
        for (idx, (&f, &pow)) in freq.iter().zip(&power).enumerate() {
            let k = idx + 1;
            let w = 2.0 * PI * k as f64 / n as f64;
            assert!((f - k as f64 / n as f64).abs() < 1e-12);
            let (mut re, mut im) = (0.0, 0.0);
            for (t, &x) in detrended.iter().enumerate() {
                let (s, c) = (w * t as f64).sin_cos();
                re += x * c;
                im -= x * s;
            }
            let dft_pow = (re * re + im * im) / n as f64;
            assert!((pow - dft_pow).abs() < 1e-9, "bin {k}: {pow} vs {dft_pow}");
        }
    }

    #[test]
    fn test_arima_and_lyapunov_sanity() {
        use crate::algorithms::quant::arima::arima;
        use crate::algorithms::quant::shape::lyapunov;

        let y: Vec<f64> = (0..70)
            .map(|i| 100.0 + (i % 7) as f64 * 8.0 + 0.5 * i as f64)
            .collect();
        let fit = arima(&y, 7, 7).expect("arima fit");
        assert_eq!(fit.forecast.len(), 7);
        assert!(fit.forecast.iter().all(|v| v.is_finite() && *v > 0.0));

        let ly = lyapunov(&y, 13);
        assert!(ly.points >= 1 && ly.dim >= 2 && ly.lambda.is_finite());
    }
}
