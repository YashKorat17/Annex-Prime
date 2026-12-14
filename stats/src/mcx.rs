use std::sync::LazyLock;
use std::time::{Duration, Instant};

use chrono::{TimeZone, Utc};
use dashmap::DashMap;
use serde::Deserialize;

use crate::book::{day_number, day_string, today_number};
use crate::docdb::DocDb;
use crate::models::{McxDayBar, McxExpiryDoc, McxTickPoint};

pub const MCX_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

static MCX_CHART_CACHE: LazyLock<DashMap<String, (Instant, Vec<McxDayBar>, Vec<McxTickPoint>)>> =
    LazyLock::new(DashMap::new);

pub fn mcx_symbol_for_metal(metal: &str) -> &'static str {
    match metal {
        "Gold" => "GOLD",
        "Silver" => "SILVER",
        _ => "",
    }
}

#[inline]
pub fn mcx_kg_factor(sym: &str) -> f64 {
    if sym == "GOLD" { 100.0 } else { 1.0 }
}

#[inline]
fn paise_kg(rupees: f64, factor: f64) -> i64 {
    (rupees * factor * 100.0).round() as i64
}

pub fn pick_active_expiry(doc: &McxExpiryDoc, today: &str) -> String {
    let mut dates: Vec<String> = Vec::new();
    for s in doc.expiries.iter().chain(&doc.added) {
        let s = s.as_str();
        if s >= today && !doc.removed.iter().any(|r| r == s) && !dates.iter().any(|x| x == s) {
            dates.push(s.to_string());
        }
    }
    dates.sort();
    if !doc.def.is_empty() && dates.iter().any(|d| d == &doc.def) {
        return doc.def.clone();
    }
    dates.into_iter().next().unwrap_or_default()
}

pub fn mcx_contract_symbol(sym: &str, exp_date: &str) -> Option<String> {
    day_number(exp_date)?;
    Some(format!("{sym}_{exp_date}_MCX"))
}

#[derive(Deserialize)]
struct ChartResp {
    s: String,
    #[serde(default)]
    t: Vec<i64>,
    #[serde(default)]
    c: Vec<f64>,
}

async fn fetch_mcx_chart(
    http: &reqwest::Client,
    sym: &str,
    exp: &str,
    res: &str,
    from: i64,
    to: i64,
) -> Option<ChartResp> {
    let contract = mcx_contract_symbol(sym, exp)?;
    let url = format!(
        "https://priceapi.moneycontrol.com/techCharts/commodity/history?symbol={contract}&resolution={res}&from={from}&to={to}"
    );
    let resp = http
        .get(url)
        .timeout(Duration::from_secs(12))
        .header("User-Agent", MCX_USER_AGENT)
        .header("Accept", "application/json")
        .header("Origin", "https://www.moneycontrol.com")
        .header("Referer", "https://www.moneycontrol.com/")
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let ch: ChartResp = resp.json().await.ok()?;
    (ch.s == "ok").then_some(ch)
}

pub async fn load_mcx_prices(
    db: &DocDb,
    http: &reqwest::Client,
    sym: &str,
    want_days: usize,
) -> (Vec<McxDayBar>, Vec<McxTickPoint>) {
    if sym.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let today_n = today_number();
    let today_s = day_string(today_n);
    let from_day = day_string(today_n - (want_days as i32 + 40));
    let now_dt = Utc::now();

    let (exp_res, days_res, ticks_res) = tokio::join!(
        db.find_mcx_expiry_doc(sym),
        db.find_mcx_days(sym, &from_day),
        db.find_mcx_ticks(sym, now_dt - chrono::Duration::days(14)),
    );

    let def_exp = pick_active_expiry(&exp_res.unwrap_or_default(), &today_s);
    let factor = mcx_kg_factor(sym);
    let mut days = days_res.unwrap_or_default();
    let mut hours = ticks_res.unwrap_or_default();

    let days_for_exp = days
        .iter()
        .filter(|d| d.expiry == def_exp && d.close_paise > 0)
        .count();
    let has_def_hours = hours
        .iter()
        .any(|h| h.expiry == def_exp && h.price_paise > 0);
    let need_days = !def_exp.is_empty() && days_for_exp < 15;
    let need_hours = !def_exp.is_empty() && !has_def_hours;
    let now_s = now_dt.timestamp();

    let cache_k = format!("{sym}:{def_exp}");
    let cached_hit = (need_days || need_hours)
        .then(|| {
            MCX_CHART_CACHE.get(&cache_k).and_then(|e| {
                (Instant::now().duration_since(e.0) < Duration::from_secs(60))
                    .then(|| (e.1.clone(), e.2.clone()))
            })
        })
        .flatten();

    if let Some((cd, ch)) = cached_hit {
        if need_days && !cd.is_empty() {
            days = cd;
        }
        if need_hours && !ch.is_empty() {
            hours = ch;
        }
    } else {
        let (ch_d_opt, ch_h_opt) = tokio::join!(
            async {
                if need_days {
                    fetch_mcx_chart(http, sym, &def_exp, "1D", now_s - 400 * 86400, now_s).await
                } else {
                    None
                }
            },
            async {
                if need_hours {
                    fetch_mcx_chart(http, sym, &def_exp, "60", now_s - 14 * 86400, now_s).await
                } else {
                    None
                }
            },
        );

        let mut cached_days = Vec::new();
        if let Some(ch) = ch_d_opt {
            let mut chart_days = Vec::with_capacity(ch.t.len().min(ch.c.len()));
            for (&ts, &c) in ch.t.iter().zip(&ch.c) {
                if c <= 0.0 || !c.is_finite() {
                    continue;
                }
                let day_n = (ts + 19800).div_euclid(86400) as i32;
                // Mon=0..Sun=6; epoch day 0 (1970-01-01) was Thursday (3).
                if (day_n + 3).rem_euclid(7) >= 5 {
                    continue;
                }
                chart_days.push(McxDayBar {
                    day: day_string(day_n),
                    expiry: def_exp.clone(),
                    close_paise: paise_kg(c, factor),
                });
            }
            if !chart_days.is_empty() {
                cached_days = chart_days.clone();
                days = chart_days;
            }
        }

        let mut cached_hours = Vec::new();
        if let Some(ch) = ch_h_opt {
            let mut chart_hours = Vec::with_capacity(ch.t.len().min(ch.c.len()));
            for (&ts, &c) in ch.t.iter().zip(&ch.c) {
                if c <= 0.0 || !c.is_finite() {
                    continue;
                }
                let dt = Utc.timestamp_opt(ts, 0).single().unwrap_or(now_dt);
                chart_hours.push(McxTickPoint {
                    expiry: def_exp.clone(),
                    at: dt,
                    price_paise: paise_kg(c, factor),
                });
            }
            if !chart_hours.is_empty() {
                cached_hours = chart_hours.clone();
                hours = chart_hours;
            }
        }

        if need_days || need_hours {
            MCX_CHART_CACHE.insert(cache_k, (Instant::now(), cached_days, cached_hours));
        }
    }

    days.retain(|d| day_number(&d.day).is_some() && d.close_paise > 0);
    days.sort_by(|a, b| a.day.cmp(&b.day));
    hours.retain(|h| h.price_paise > 0);
    hours.sort_by_key(|a| a.at);
    (days, hours)
}
