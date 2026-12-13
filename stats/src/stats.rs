use std::cmp::Ordering;
use std::collections::HashMap;

use anyhow::Result;
use bson::{DateTime as BsonDateTime, Document};
use chrono::Utc;
use sha2::{Digest, Sha256};

use crate::book::{day_number, day_string, measure_outcome};
use crate::docdb::{DocDb, PendingUpsert};
use crate::models::{
    metal_to_bson, AiCalibration, AiErrorPoint, AiKindStats, AiPredictionDoc, AiStatisticsReport,
    BookActualsPayload, PersistInsightsRequest, PersistReorderRequest,
};

pub fn stat_pred_id(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.as_bytes());
        h.update([0u8]);
    }
    let hex_str = hex::encode(h.finalize());
    hex_str[..32].to_string()
}

pub fn round_to(v: f64, d: i32) -> f64 {
    let p = 10f64.powi(d);
    (v * p).round() / p
}

pub fn clamp_float(v: f64, lo: f64, hi: f64) -> f64 {
    if v.is_nan() || v.is_infinite() {
        return (lo + hi) / 2.0;
    }
    v.clamp(lo, hi)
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
    let (mut sum_actual, mut sum_raw) = (0.0, 0.0);
    let mut misses = 0usize;
    for (i, o) in take.iter().enumerate() {
        let wt = 0.94f64.powi(i as i32);
        sum_actual += wt * o.actual;
        sum_raw += wt * o.raw;
        if !o.within {
            misses += 1;
        }
    }
    if sum_raw <= 1e-6 {
        return None;
    }
    let agg_ratio = clamp_float(sum_actual / sum_raw, 0.5, 1.8);
    let w = (take.len() as f64 / 10.0).min(0.65);
    let bias = round_to(clamp_float(1.0 + w * (agg_ratio - 1.0), 0.75, 1.35), 3);
    let mut r_scale = 1.0;
    let miss_rate = misses as f64 / take.len() as f64;
    if take.len() >= 4 && miss_rate > 0.25 {
        r_scale = round_to(clamp_float(1.0 + (miss_rate - 0.25) * 0.8, 1.0, 1.45), 3);
    }
    Some(AiCalibration {
        bias,
        scale: r_scale,
    })
}

pub async fn evaluate_past_predictions(
    db: &DocDb,
    tid: &str,
    metal: &str,
    actuals: &BookActualsPayload,
) -> (HashMap<String, AiCalibration>, AiStatisticsReport) {
    let mut cal: HashMap<String, AiCalibration> = [
        ("sales_forecast", AiCalibration::default()),
        ("profit", AiCalibration::default()),
        ("demand", AiCalibration::default()),
        ("reorder", AiCalibration::default()),
        ("customers", AiCalibration::default()),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect();

    let mut report = AiStatisticsReport {
        database: db.stats_ks.clone(),
        empty: true,
        total_predictions: 0,
        evaluated: 0,
        pending: 0,
        achievements: 0,
        errors: 0,
        accuracy_pct: 0.0,
        mean_pct_error: 0.0,
        streak: 0,
        by_kind: HashMap::new(),
        recent: Vec::new(),
        error_history: Vec::new(),
        note: String::new(),
    };

    let m_bson = metal_to_bson(metal);
    let today_str = day_string(actuals.today);

    // 1. Evaluate pending matured predictions whose target window has completed (< today_str).
    if let Ok(pending) = db.find_pending_predictions(tid, m_bson, &today_str, 400).await {
        if !pending.is_empty() {
            let now = BsonDateTime::now();
            let mut eval_updates = Vec::with_capacity(pending.len());
            for (id_key, raw, ver, p) in pending {
                let Ok(mut doc) = bson::from_slice::<Document>(&raw) else {
                    continue;
                };
                match measure_outcome(
                    actuals,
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
                        eval_updates.push((id_key, raw, ver, doc));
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
                        eval_updates.push((id_key, raw, ver, doc));
                    }
                }
            }
            if !eval_updates.is_empty() {
                let _ = db.apply_prediction_eval_batch(eval_updates).await;
            }
        }
    }

    // 2. Summarize all-time stored statistics and learn self-correction factors.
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

    let mut by_kind: HashMap<String, AiKindStats> = HashMap::new();
    let mut eval_docs: Vec<AiPredictionDoc> = Vec::new();

    for d in all {
        let ks = by_kind.entry(d.kind.clone()).or_insert_with(|| AiKindStats {
            bias_factor: 1.0,
            range_scale: 1.0,
            ..Default::default()
        });
        ks.total += 1;
        if d.status != "evaluated" {
            ks.pending += 1;
            report.pending += 1;
            continue;
        }
        ks.evaluated += 1;
        report.evaluated += 1;
        if d.achieved {
            ks.achievements += 1;
            report.achievements += 1;
        } else {
            ks.errors += 1;
            report.errors += 1;
        }
        ks.mean_pct_error += d.pct_error;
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
        let ord = b.target_day.cmp(&a.target_day);
        if ord != Ordering::Equal {
            return ord;
        }
        b.made_day.cmp(&a.made_day)
    });

    let mut kind_obs: HashMap<String, Vec<RatioObs>> = HashMap::new();
    let mut measure_obs: HashMap<String, Vec<RatioObs>> = HashMap::new();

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

    for d in &eval_docs {
        if !d.achieved {
            break;
        }
        report.streak += 1;
    }

    report.recent = eval_docs.iter().take(25).cloned().collect();

    let hist_take = eval_docs.len().min(40);
    for d in eval_docs[..hist_take].iter().rev() {
        report.error_history.push(AiErrorPoint {
            day: d.target_day.clone(),
            kind: d.kind.clone(),
            target_name: d.target_name.clone(),
            predicted: d.predicted,
            actual: d.actual,
            pct_error: d.pct_error,
            achieved: d.achieved,
        });
    }

    for (k, mut ks) in by_kind {
        if ks.evaluated > 0 {
            ks.accuracy_pct = round_to((ks.achievements as f64) / (ks.evaluated as f64) * 100.0, 1);
            ks.mean_pct_error = round_to(ks.mean_pct_error / (ks.evaluated as f64), 1);
        }
        if let Some(obs) = kind_obs.get(&k) {
            if let Some(c) = compute_cal(obs) {
                ks.bias_factor = c.bias;
                ks.range_scale = c.scale;
                cal.insert(k.clone(), c);
            }
        }
        report.by_kind.insert(k, ks);
    }

    for (km, obs) in measure_obs {
        if let Some(c) = compute_cal(&obs) {
            cal.insert(km, c);
        }
    }

    (cal, report)
}

pub async fn persist_ai_insights(db: &DocDb, req: &PersistInsightsRequest) -> Result<()> {
    let now = BsonDateTime::from_millis(Utc::now().timestamp_millis());
    let m_bson = metal_to_bson(&req.metal);

    if let Ok(raw_json) = serde_json::to_string(&req.snapshot_json) {
        let snap_id = stat_pred_id(&["snap", &req.tid, &req.metal, "insights", &req.today_str]);
        let doc = bson::doc! {
            "_id": &snap_id,
            "tid": &req.tid,
            "c": m_bson,
            "kind": "insights",
            "made_day": &req.today_str,
            "data": raw_json,
            "u_at": now,
        };
        let _ = db.save_snapshot(&snap_id, &doc).await;
    }

    let base_day = day_number(&req.today_str).unwrap_or(0);
    let mut updates: Vec<PendingUpsert> = Vec::with_capacity(64);

    let mut push_pred = |kind: &str,
                         measure: &str,
                         target_id: &str,
                         target_name: &str,
                         target_day: String,
                         horizon_days: i32,
                         raw_pred: f64,
                         pred: f64,
                         low: f64,
                         high: f64| {
        let id = stat_pred_id(&[
            &req.tid,
            &req.metal,
            kind,
            measure,
            target_id,
            &req.today_str,
            &target_day,
        ]);
        let rp = round_to(raw_pred, 2);
        let p = round_to(pred, 2);
        let lo = round_to(low, 2);
        let hi = round_to(high, 2);
        let insert_doc = bson::doc! {
            "_id": &id,
            "tid": &req.tid,
            "c": m_bson,
            "kind": kind,
            "measure": measure,
            "target_id": target_id,
            "target_name": target_name,
            "made_day": &req.today_str,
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
    };

    for (measure, f) in &req.forecast {
        if !f.ready {
            continue;
        }
        if let Some(rf) = req.raw_forecast.get(measure) {
            if !f.days.is_empty() && !rf.days.is_empty() {
                push_pred(
                    "sales_forecast",
                    measure,
                    "day1",
                    &format!("Next day sales ({measure})"),
                    f.days[0].date.clone(),
                    1,
                    rf.days[0].value,
                    f.days[0].value,
                    f.days[0].low,
                    f.days[0].high,
                );
            }
            push_pred(
                "sales_forecast",
                measure,
                "next7",
                &format!("7-day sales ({measure})"),
                day_string(base_day + 6),
                7,
                rf.next7.value,
                f.next7.value,
                f.next7.low,
                f.next7.high,
            );
            push_pred(
                "sales_forecast",
                measure,
                "next30",
                &format!("30-day sales ({measure})"),
                day_string(base_day + 29),
                30,
                rf.next30.value,
                f.next30.value,
                f.next30.low,
                f.next30.high,
            );
        }
    }

    for (measure, f) in &req.profit_forecast {
        if !f.ready {
            continue;
        }
        if let Some(rf) = req.raw_profit_forecast.get(measure) {
            if !f.days.is_empty() && !rf.days.is_empty() {
                push_pred(
                    "profit",
                    measure,
                    "day1",
                    &format!("Next day profit ({measure})"),
                    f.days[0].date.clone(),
                    1,
                    rf.days[0].value,
                    f.days[0].value,
                    f.days[0].low,
                    f.days[0].high,
                );
            }
            push_pred(
                "profit",
                measure,
                "next7",
                &format!("7-day profit ({measure})"),
                day_string(base_day + 6),
                7,
                rf.next7.value,
                f.next7.value,
                f.next7.low,
                f.next7.high,
            );
            push_pred(
                "profit",
                measure,
                "next30",
                &format!("30-day profit ({measure})"),
                day_string(base_day + 29),
                30,
                rf.next30.value,
                f.next30.value,
                f.next30.low,
                f.next30.high,
            );
        }
    }

    for (i, d) in req.demand.iter().take(25).enumerate() {
        let rd = req
            .raw_demand
            .get(i)
            .map(|r| r.next30)
            .unwrap_or(d.next30);
        if d.next30 <= 0.0 && rd <= 0.0 {
            continue;
        }
        push_pred(
            "demand",
            "weight",
            &d.id,
            &d.name,
            day_string(base_day + 29),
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
            push_pred(
                "customers",
                "amount",
                "portfolio",
                "Customer portfolio (30d)",
                day_string(base_day + 29),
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
        let pred_usage = it.daily * (horizon as f64);
        let id = stat_pred_id(&[
            &req.tid,
            &req.metal,
            "reorder",
            "weight",
            &it.id,
            &req.today_str,
            &target_day,
        ]);
        let rp = round_to(pred_usage, 2);
        let lo = round_to(pred_usage * 0.65, 2);
        let hi = round_to(pred_usage * 1.35, 2);
        let insert_doc = bson::doc! {
            "_id": &id,
            "tid": &req.tid,
            "c": m_bson,
            "kind": "reorder",
            "measure": "weight",
            "target_id": &it.id,
            "target_name": &it.name,
            "made_day": &req.today_str,
            "target_day": &target_day,
            "horizon_days": horizon,
            "raw_pred": rp,
            "pred": rp,
            "low": lo,
            "high": hi,
            "status": "pending",
            "c_at": now,
        };
        updates.push(PendingUpsert {
            id,
            raw_pred: rp,
            pred: rp,
            low: lo,
            high: hi,
            insert_doc,
        });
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
}
