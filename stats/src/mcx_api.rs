use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use bson::{doc, Bson};
use chrono::{DateTime, NaiveDate, Utc};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::auth::{authenticate_actor, enforce_plan, enforce_rate_limit_named, fail_resp};
use crate::handlers::AppState;
use crate::ops::{bson_now_ms, ist_today, ok_val};
use crate::records_ext::gstr;

const MCX_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

fn mc_url_for(sym: &str) -> &'static str {
    if sym.eq_ignore_ascii_case("GOLD") {
        "https://www.moneycontrol.com/commodity/mcx-gold-price/?type=futures"
    } else {
        "https://www.moneycontrol.com/commodity/mcx-silver-price/?type=futures"
    }
}

fn extract_expiries_from_html(html: &str) -> Vec<String> {
    let mut out = Vec::new();
    let today = ist_today();
    let mut rest = html;
    while let Some(idx) = rest.find("value=\"") {
        let after = &rest[idx + 7..];
        if after.len() >= 10 {
            let cand = &after[..10];
            if NaiveDate::parse_from_str(cand, "%Y-%m-%d").is_ok()
                && cand >= today.as_str()
                && !out.contains(&cand.to_string())
            {
                out.push(cand.to_string());
            }
        }
        rest = after;
    }
    out.sort();
    out
}

pub async fn active_expiries_for(state: &AppState, sym: &str) -> (Vec<String>, String, String) {
    let sym_u = sym.to_ascii_uppercase();
    let today = ist_today();
    let doc_obj = state.db.find_mcx_expiry_doc(&sym_u).await.ok();
    let (mut auto_list, added, removed, def) = match doc_obj {
        Some(d) => (d.expiries, d.added, d.removed, d.def),
        None => (Vec::new(), Vec::new(), Vec::new(), String::new()),
    };
    let mut all: Vec<String> = auto_list
        .drain(..)
        .chain(added.clone())
        .filter(|e| e.as_str() >= today.as_str() && !removed.contains(e))
        .collect();
    all.sort();
    all.dedup();
    if all.len() < 3 {
        if let Ok(fresh) = refresh_mcx_expiries(state, &sym_u).await {
            all = fresh;
        }
    }
    let chosen = if !def.is_empty() && all.contains(&def) {
        def
    } else {
        all.first().cloned().unwrap_or_default()
    };
    (all, chosen, today)
}

pub async fn refresh_mcx_expiries(state: &AppState, sym: &str) -> anyhow::Result<Vec<String>> {
    let sym_u = sym.to_ascii_uppercase();
    let html = state
        .http
        .get(mc_url_for(&sym_u))
        .header("User-Agent", MCX_UA)
        .timeout(Duration::from_secs(10))
        .send()
        .await?
        .text()
        .await?;
    let found = extract_expiries_from_html(&html);
    if !found.is_empty() {
        let now = bson_now_ms();
        let existing = state.db.get_doc(&state.db.main_ks, "mcx_expiries", &sym_u).await.ok().flatten().map(|(d, _)| d);
        let mut d = existing.unwrap_or_else(|| doc! { "_id": &sym_u });
        d.insert("expiries", found.iter().map(|s| Bson::String(s.clone())).collect::<Vec<_>>());
        d.insert("fetched_at", now);
        let _ = state.db.upsert_doc_unchecked(&state.db.main_ks, "mcx_expiries", &sym_u, &d).await;
    }
    Ok(found)
}

async fn fetch_mcx_quote(state: &AppState, sym: &str, expiry: &str) -> Option<Value> {
    let sym_u = sym.to_ascii_uppercase();
    let url = format!(
        "https://priceapi.moneycontrol.com/pricefeed/mcx/commodityfuture/{sym_u}?expiry={expiry}"
    );
    let body: Value = state
        .http
        .get(&url)
        .header("User-Agent", MCX_UA)
        .timeout(Duration::from_secs(8))
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    let d = body.get("data")?;
    let unit = d.get("priceUnit").and_then(Value::as_str).unwrap_or("");
    let factor = if sym_u == "GOLD" || unit.to_lowercase().contains("10") {
        100.0
    } else {
        1.0
    };
    let scale = |k: &str| -> String {
        let raw = d.get(k).and_then(Value::as_str).unwrap_or("");
        raw.trim()
            .parse::<f64>()
            .map(|f| format!("{:.2}", (f * factor * 100.0).round() / 100.0))
            .unwrap_or_else(|_| raw.to_string())
    };
    Some(json!({
        "symbol": sym_u,
        "expiry": expiry,
        "lastPrice": scale("lastPrice"),
        "change": scale("change"),
        "perChange": d.get("perChange").and_then(Value::as_str).unwrap_or(""),
        "prevClose": scale("prevClose"),
        "priceUnit": "KG",
        "quoteUnit": if sym_u == "GOLD" { "10 g" } else { "1 kg" },
        "lastupdTime": d.get("lastupdTime").and_then(Value::as_str).unwrap_or(""),
        "open": scale("openPrice"),
        "high": scale("highPrice"),
        "low": scale("lowPrice"),
    }))
}

/// GET /api/mcx/prices
pub async fn mcx_prices(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await { return r; }
    if let Err(r) = enforce_plan(&actor, "liveRate", &state.db, &state.redis, &state.auth).await { return r; }

    let cache_key = format!("annexprime:{}:mcx:prices", state.redis.database());
    if let Ok(Some(bytes)) = state.redis.get_bytes(&cache_key).await {
        if let Ok(v) = serde_json::from_slice::<Value>(&bytes) {
            return ok_val(StatusCode::OK, "MCX prices", v);
        }
    }
    let mut quotes = Vec::new();
    for sym in ["GOLD", "SILVER"] {
        let (_, chosen, _) = active_expiries_for(&state, sym).await;
        if !chosen.is_empty() {
            if let Some(q) = fetch_mcx_quote(&state, sym, &chosen).await {
                quotes.push(q);
            }
        }
    }
    let out = json!({ "quotes": quotes });
    if let Ok(b) = serde_json::to_vec(&out) {
        let _ = state.redis.set_bytes_ex(&cache_key, &b, 15).await;
    }
    ok_val(StatusCode::OK, "MCX prices", out)
}

#[derive(Deserialize)]
pub struct McxHistoryQuery {
    pub symbol: Option<String>,
    pub days: Option<i64>,
}

/// GET /api/mcx/history
pub async fn mcx_history(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<McxHistoryQuery>,
) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await { return r; }
    if let Err(r) = enforce_plan(&actor, "liveRate", &state.db, &state.redis, &state.auth).await { return r; }
    let sym = q.symbol.unwrap_or_else(|| "GOLD".into()).to_ascii_uppercase();
    if sym != "GOLD" && sym != "SILVER" {
        return fail_resp(400, "Select GOLD or SILVER");
    }
    let days = q.days.unwrap_or(30).clamp(1, 365);
    let from_day = (Utc::now() - chrono::Duration::days(days)).format("%Y-%m-%d").to_string();
    let since = DateTime::<Utc>::from_timestamp(Utc::now().timestamp() - 86_400, 0).unwrap_or_else(Utc::now);
    let bars = state.db.find_mcx_days(&sym, &from_day).await.unwrap_or_default();
    let ticks = state.db.find_mcx_ticks(&sym, since).await.unwrap_or_default();
    ok_val(StatusCode::OK, "MCX history", json!({ "symbol": sym, "days": bars, "ticks": ticks }))
}

/// GET /api/mcx/expiries
pub async fn mcx_expiries(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await { return r; }
    let mut items = Vec::new();
    for sym in ["GOLD", "SILVER"] {
        let (all, def, _) = active_expiries_for(&state, sym).await;
        let fetched = state
            .db
            .get_doc(&state.db.main_ks, "mcx_expiries", sym)
            .await
            .ok()
            .flatten()
            .map(|(d, _)| gstr(&d, "fetched_at"))
            .unwrap_or_default();
        for exp in all {
            items.push(json!({
                "commodity": sym,
                "expiryDate": exp,
                "fetchedAt": fetched,
                "source": "auto",
                "default": exp == def,
            }));
        }
    }
    ok_val(StatusCode::OK, "MCX expiries", items)
}

/// Periodically refreshes MCX expiries and caches live quotes in Redis.
pub fn spawn_mcx_poller(state: Arc<AppState>) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(3600));
        loop {
            tick.tick().await;
            for sym in ["GOLD", "SILVER"] {
                let _ = refresh_mcx_expiries(&state, sym).await;
            }
        }
    });
}
