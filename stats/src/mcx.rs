use std::time::Duration;

use chrono::{NaiveDate, TimeZone, Utc};
use serde::Deserialize;

use crate::book::{day_number, day_string, ist_zone, today_number};
use crate::docdb::DocDb;
use crate::models::{McxDayBar, McxExpiryDoc, McxTickPoint};

pub const MCX_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

pub fn mcx_symbol_for_metal(metal: &str) -> &'static str {
    match metal {
        "Gold" => "GOLD",
        "Silver" => "SILVER",
        _ => "",
    }
}

pub fn mcx_kg_factor(sym: &str) -> f64 {
    if sym == "GOLD" {
        100.0
    } else {
        1.0
    }
}

fn paise_kg(rupees: f64, factor: f64) -> i64 {
    (rupees * factor * 100.0).round() as i64
}

pub fn pick_active_expiry(doc: &McxExpiryDoc, today: &str) -> String {
    let mut dates: Vec<String> = Vec::new();
    let mut push_if = |s: &str| {
        if s >= today && !doc.removed.iter().any(|r| r == s) && !dates.iter().any(|x| x == s) {
            dates.push(s.to_string());
        }
    };
    for d in &doc.expiries {
        push_if(d);
    }
    for d in &doc.added {
        push_if(d);
    }
    dates.sort();
    if !doc.def.is_empty() && dates.iter().any(|d| d == &doc.def) {
        return doc.def.clone();
    }
    dates.into_iter().next().unwrap_or_default()
}

pub fn mcx_contract_symbol(sym: &str, exp_date: &str) -> Option<String> {
    let d = NaiveDate::parse_from_str(exp_date, "%Y-%m-%d").ok()?;
    let mon = d.format("%b").to_string().to_ascii_uppercase();
    Some(format!("{sym}_{}{mon}{}_MCX", d.format("%d"), d.format("%Y")))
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
    if ch.s != "ok" {
        return None;
    }
    Some(ch)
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

    let (exp_res, days_res, ticks_res) = tokio::join!(
        db.find_mcx_expiry_doc(sym),
        db.find_mcx_days(sym, &from_day),
        db.find_mcx_ticks(sym, Utc::now() - chrono::Duration::days(14)),
    );

    let exp_doc = exp_res.unwrap_or_default();
    let def_exp = pick_active_expiry(&exp_doc, &today_s);
    let factor = mcx_kg_factor(sym);
    let ist = ist_zone();

    let mut days = days_res.unwrap_or_default();
    let mut hours = ticks_res.unwrap_or_default();

    let mut days_for_exp = 0usize;
    for d in &days {
        if d.expiry == def_exp && d.close_paise > 0 {
            days_for_exp += 1;
        }
    }
    if !def_exp.is_empty() && days_for_exp < 15 {
        let now_s = Utc::now().timestamp();
        let from_s = now_s - 400 * 86400;
        if let Some(ch) = fetch_mcx_chart(http, sym, &def_exp, "1D", from_s, now_s).await {
            let mut chart_days = Vec::new();
            for i in 0..ch.t.len().min(ch.c.len()) {
                let c = ch.c[i];
                if c <= 0.0 || !c.is_finite() {
                    continue;
                }
                let dt = Utc
                    .timestamp_opt(ch.t[i], 0)
                    .single()
                    .unwrap_or_else(Utc::now)
                    .with_timezone(&ist);
                if dt.weekday() == chrono::Weekday::Sat || dt.weekday() == chrono::Weekday::Sun {
                    continue;
                }
                let day = dt.format("%Y-%m-%d").to_string();
                chart_days.push(McxDayBar {
                    day,
                    expiry: def_exp.clone(),
                    close_paise: paise_kg(c, factor),
                });
            }
            if !chart_days.is_empty() {
                days = chart_days;
            }
        }
    }

    let mut has_def_hours = false;
    for h in &hours {
        if h.expiry == def_exp && h.price_paise > 0 {
            has_def_hours = true;
            break;
        }
    }
    if !def_exp.is_empty() && !has_def_hours {
        let now_s = Utc::now().timestamp();
        let from_s = now_s - 14 * 86400;
        if let Some(ch) = fetch_mcx_chart(http, sym, &def_exp, "60", from_s, now_s).await {
            let mut chart_hours = Vec::new();
            for i in 0..ch.t.len().min(ch.c.len()) {
                let c = ch.c[i];
                if c <= 0.0 || !c.is_finite() {
                    continue;
                }
                let dt = Utc
                    .timestamp_opt(ch.t[i], 0)
                    .single()
                    .unwrap_or_else(Utc::now);
                chart_hours.push(McxTickPoint {
                    expiry: def_exp.clone(),
                    at: dt,
                    price_paise: paise_kg(c, factor),
                });
            }
            if !chart_hours.is_empty() {
                hours = chart_hours;
            }
        }
    }

    // Filter to weekends-free & sorted
    days.retain(|d| day_number(&d.day).is_some() && d.close_paise > 0);
    days.sort_by(|a, b| a.day.cmp(&b.day));
    hours.retain(|h| h.price_paise > 0);
    hours.sort_by_key(|a| a.at);
    (days, hours)
}

use chrono::Datelike;
