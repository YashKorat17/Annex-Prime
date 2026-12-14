use std::collections::{BTreeSet, HashSet};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use bson::{doc, Bson, DateTime as BsonDateTime, Document};
use chrono::{Datelike, NaiveDate, Timelike, Utc};
use dashmap::DashMap;
use futures::future::join_all;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::auth::{authenticate_actor, enforce_rate_limit_named, fail_resp};
use crate::handlers::AppState;
use crate::mcx::{load_mcx_prices, mcx_symbol_for_metal, MCX_USER_AGENT};
use crate::ops::{bson_now_ms, ist_offset, ist_today, ok_val};
use crate::records_ext::{bson_dt_rfc, gstr};

const MIN_MCX_EXPIRIES: usize = 3;

static MCX_LIVE_CACHE: LazyLock<tokio::sync::RwLock<Option<(Instant, Value)>>> =
    LazyLock::new(|| tokio::sync::RwLock::new(None));
static MCX_LIVE_FLIGHT: LazyLock<tokio::sync::Mutex<()>> =
    LazyLock::new(|| tokio::sync::Mutex::new(()));
static MCX_TRY_TIMES: LazyLock<DashMap<String, Instant>> = LazyLock::new(DashMap::new);

pub async fn invalidate_mcx_live_cache() {
    *MCX_LIVE_CACHE.write().await = None;
}

fn mcx_page_url(sym: &str) -> Option<&'static str> {
    match sym {
        "SILVER" => Some("https://www.moneycontrol.com/commodity/mcx-silver-price/?type=futures"),
        "GOLD" => Some("https://www.moneycontrol.com/commodity/mcx-gold-price/?type=futures"),
        _ => None,
    }
}

fn valid_iso_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b[..4].iter().all(u8::is_ascii_digit)
        && b[5..7].iter().all(u8::is_ascii_digit)
        && b[8..10].iter().all(u8::is_ascii_digit)
        && NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok()
}

fn find_ascii_ci(hay: &str, needle: &str, from: usize) -> Option<usize> {
    let hb = hay.as_bytes();
    let nb = needle.as_bytes();
    if nb.is_empty() || from + nb.len() > hb.len() {
        return None;
    }
    for i in from..=hb.len() - nb.len() {
        if hb[i..i + nb.len()].eq_ignore_ascii_case(nb) {
            return Some(i);
        }
    }
    None
}

/// Parses expiry dates only from `<select>...</select>` `<option ... value="YYYY-MM-DD">` blocks.
fn parse_select_option_dates(html: &str, today: &str) -> Vec<String> {
    let mut dates = BTreeSet::new();
    let mut pos = 0usize;
    while let Some(sel_start) = find_ascii_ci(html, "<select", pos) {
        let Some(sel_end) = find_ascii_ci(html, "</select>", sel_start) else {
            break;
        };
        let block = &html[sel_start..sel_end];
        let mut opt_pos = 0usize;
        while let Some(opt_start) = find_ascii_ci(block, "<option", opt_pos) {
            let Some(tag_end) = block[opt_start..].find('>') else {
                break;
            };
            let tag = &block[opt_start..opt_start + tag_end];
            if let Some(vi) = find_ascii_ci(tag, "value=", 0) {
                let rest = tag[vi + 6..].trim_start();
                let candidate = if let Some(q) = rest.strip_prefix('"').or_else(|| rest.strip_prefix('\'')) {
                    let quote = if rest.starts_with('"') { '"' } else { '\'' };
                    q.split(quote).next().unwrap_or("")
                } else {
                    rest.split(|c: char| c.is_ascii_whitespace() || c == '>').next().unwrap_or("")
                };
                let c = candidate.trim();
                if valid_iso_date(c) && c >= today {
                    dates.insert(c.to_string());
                }
            }
            opt_pos = opt_start + tag_end + 1;
        }
        pos = sel_end + 9;
    }
    dates.into_iter().collect()
}

/// Computes kg scale factor matching Go's `mcxKgFactor` regex `^\s*(\d*)\s*(GRMS?|GMS?|G|KGS?|KG)\s*$`.
fn mcx_kg_factor_unit(sym: &str, unit: &str) -> f64 {
    let s = unit.trim();
    let num_end = s.bytes().take_while(u8::is_ascii_digit).count();
    let num_str = &s[..num_end];
    let unit_str = s[num_end..].trim().to_ascii_uppercase();
    let is_kg = matches!(unit_str.as_str(), "KG" | "KGS");
    let is_g = matches!(unit_str.as_str(), "G" | "GM" | "GMS" | "GRM" | "GRMS");
    if is_kg {
        if num_str.is_empty() {
            return 1.0;
        }
        if let Ok(n) = num_str.parse::<f64>() {
            if n > 0.0 {
                return 1.0 / n;
            }
        }
    } else if is_g && !num_str.is_empty() {
        if let Ok(n) = num_str.parse::<f64>() {
            if n > 0.0 {
                return 1000.0 / n;
            }
        }
    }
    if sym == "GOLD" { 100.0 } else { 1.0 }
}

fn mcx_quote_unit(factor: f64) -> String {
    if factor <= 1.0 {
        let k = 1.0 / factor;
        if (k - k.round()).abs() < 1e-6 {
            format!("{} kg", k.round() as i64)
        } else {
            format!("{k} kg")
        }
    } else {
        let g = 1000.0 / factor;
        if (g - g.round()).abs() < 1e-6 {
            format!("{} g", g.round() as i64)
        } else {
            format!("{g} g")
        }
    }
}

fn scale_num_str(s: &str, factor: f64) -> String {
    match s.trim().parse::<f64>() {
        Ok(f) if f.is_finite() => format!("{:.2}", (f * factor * 100.0).round() / 100.0),
        _ => s.trim().to_string(),
    }
}

fn parse_f64(v: &str) -> f64 {
    v.trim().parse::<f64>().ok().filter(|f| f.is_finite()).unwrap_or(0.0)
}

fn str_list(d: &Document, field: &str) -> Vec<String> {
    d.get_array(field)
        .ok()
        .map(|a| a.iter().filter_map(Bson::as_str).map(ToString::to_string).collect())
        .unwrap_or_default()
}

fn build_active_expiries(sym: &str, doc: &Document, today: &str) -> Vec<Value> {
    let fetched_at = bson_dt_rfc(doc, "fetched_at").unwrap_or_default();
    let expiries = str_list(doc, "expiries");
    let added = str_list(doc, "add");
    let removed = str_list(doc, "del");
    let def = gstr(doc, "def");

    let exp_set: HashSet<&str> = expiries.iter().map(String::as_str).collect();
    let rem_set: HashSet<&str> = removed.iter().map(String::as_str).collect();
    let mut all_dates = BTreeSet::new();
    for d in expiries.iter().chain(&added) {
        if d.as_str() >= today && !rem_set.contains(d.as_str()) {
            all_dates.insert(d.clone());
        }
    }

    let dates: Vec<String> = all_dates.into_iter().collect();
    let has_def = !def.is_empty() && dates.iter().any(|d| d == &def);
    dates
        .into_iter()
        .enumerate()
        .map(|(i, d)| {
            let source = if exp_set.contains(d.as_str()) { "auto" } else { "root" };
            let is_default = if has_def { d == def } else { i == 0 };
            let mut obj = json!({
                "commodity": sym,
                "expiryDate": d,
                "fetchedAt": fetched_at,
                "source": source,
            });
            if is_default {
                obj.as_object_mut().unwrap().insert("default".into(), json!(true));
            }
            obj
        })
        .collect()
}

fn pick_default_expiry(items: &[Value]) -> String {
    for it in items {
        if it.get("default").and_then(Value::as_bool) == Some(true) {
            if let Some(d) = it.get("expiryDate").and_then(Value::as_str) {
                return d.to_string();
            }
        }
    }
    items
        .first()
        .and_then(|v| v.get("expiryDate").and_then(Value::as_str))
        .unwrap_or("")
        .to_string()
}

fn pick_nearest_expiry(items: &[Value]) -> String {
    items
        .first()
        .and_then(|v| v.get("expiryDate").and_then(Value::as_str))
        .unwrap_or("")
        .to_string()
}

async fn fetch_mcx_expiries_from_html(http: &reqwest::Client, sym: &str) -> Vec<String> {
    let Some(url) = mcx_page_url(sym) else {
        return Vec::new();
    };
    let Ok(resp) = http
        .get(url)
        .timeout(Duration::from_secs(10))
        .header("User-Agent", MCX_USER_AGENT)
        .header("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8")
        .header("Accept-Language", "en-US,en;q=0.9")
        .send()
        .await
    else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(html) = resp.text().await else {
        return Vec::new();
    };
    parse_select_option_dates(&html, &ist_today())
}

#[derive(Clone)]
struct FetchedQuote {
    json: Value,
    expiry: String,
    price_paise: i64,
    open_paise: i64,
    high_paise: i64,
    low_paise: i64,
    volume: i64,
    open_interest: i64,
    updated: Option<chrono::DateTime<Utc>>,
}

async fn persist_mcx_quote(db: Arc<crate::docdb::DocDb>, sym: String, data_val: Value) {
    let exp = data_val.get("EXPIRY").and_then(Value::as_str).unwrap_or("").trim().to_string();
    if exp.is_empty() {
        return;
    }
    let now = Utc::now();
    let stamp = data_val
        .get("lastupd")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .unwrap_or_else(|| now.format("%Y%m%d%H%M%S").to_string());
    let at_dt = data_val
        .get("lastupdEpoch")
        .and_then(|v| v.as_str().and_then(|s| s.trim().parse::<i64>().ok()).or_else(|| v.as_i64()))
        .filter(|&ms| ms > 0)
        .map(BsonDateTime::from_millis)
        .unwrap_or_else(bson_now_ms);
    let Ok(Bson::Document(d_bson)) = Bson::try_from(data_val) else {
        return;
    };
    let qid = format!("{sym}:{exp}:{stamp}");
    let _ = db
        .upsert_doc_with(&db.main_ks, "mcx_quotes", &qid, |old| {
            let mut next = old.cloned().unwrap_or_else(|| doc! { "_id": &qid, "f_at": bson_now_ms() });
            next.insert("sym", &sym);
            next.insert("exp", &exp);
            next.insert("at", at_dt);
            next.insert("d", d_bson.clone());
            next.insert("u_at", bson_now_ms());
            Ok(Some((next, ())))
        })
        .await;
}

/// Fetches a single contract from Moneycontrol's `/pricefeed/mcx/commodityfutures/{sym}`.
/// Returns `Ok((quote, stale))` where `stale == true` means Moneycontrol rejected/expired the contract.
async fn fetch_mcx_quote_contract(
    state: &AppState,
    sym: &str,
    exp: &str,
) -> anyhow::Result<(Option<FetchedQuote>, bool)> {
    let url = format!(
        "https://priceapi.moneycontrol.com/pricefeed/mcx/commodityfutures/{sym}?expiry={exp}"
    );
    let resp = state
        .http
        .get(&url)
        .timeout(Duration::from_secs(10))
        .header("User-Agent", MCX_USER_AGENT)
        .header("Accept", "application/json, text/plain, */*")
        .header("Origin", "https://www.moneycontrol.com")
        .header("Referer", "https://www.moneycontrol.com/")
        .send()
        .await?;
    if !resp.status().is_success() {
        anyhow::bail!("Moneycontrol returned HTTP {}", resp.status().as_u16());
    }
    let parsed: Value = resp.json().await?;
    let code = parsed.get("code").and_then(Value::as_str).unwrap_or("");
    let Some(data) = parsed.get("data") else {
        return Ok((None, true));
    };
    let got_exp = data.get("EXPIRY").and_then(Value::as_str).unwrap_or("").trim();
    if code != "200" || got_exp.is_empty() {
        return Ok((None, true));
    }

    let db_c = state.db.clone();
    let sym_c = sym.to_string();
    let data_c = data.clone();
    tokio::spawn(async move {
        persist_mcx_quote(db_c, sym_c, data_c).await;
    });

    let price_unit = data.get("priceUnit").and_then(Value::as_str).unwrap_or("");
    let factor = mcx_kg_factor_unit(sym, price_unit);
    let lp_raw = data.get("lastPrice").and_then(Value::as_str).unwrap_or("");
    let chg_raw = data.get("change").and_then(Value::as_str).unwrap_or("");
    let pchg_raw = data.get("perChange").and_then(Value::as_str).unwrap_or("");
    let prev_raw = data.get("prevClose").and_then(Value::as_str).unwrap_or("");
    let open_raw = data.get("openPrice").and_then(Value::as_str).unwrap_or("");
    let high_raw = data.get("highPrice").and_then(Value::as_str).unwrap_or("");
    let low_raw = data.get("lowPrice").and_then(Value::as_str).unwrap_or("");

    let to_paise = |raw: &str| (parse_f64(raw) * factor * 100.0).round() as i64;
    let epoch_ms = data
        .get("lastupdEpoch")
        .and_then(|v| v.as_str().and_then(|s| s.trim().parse::<i64>().ok()).or_else(|| v.as_i64()))
        .unwrap_or(0);
    let updated = (epoch_ms > 0).then(|| chrono::DateTime::from_timestamp_millis(epoch_ms)).flatten();

    let mut q_json = json!({
        "symbol": data.get("symbol").and_then(Value::as_str).unwrap_or(sym),
        "expiry": got_exp,
        "lastPrice": scale_num_str(lp_raw, factor),
        "change": scale_num_str(chg_raw, factor),
        "perChange": pchg_raw,
        "prevClose": scale_num_str(prev_raw, factor),
        "priceUnit": "KG",
        "quoteUnit": mcx_quote_unit(factor),
        "lastupdTime": data.get("lastupdTime").and_then(Value::as_str).unwrap_or(""),
    });
    if !open_raw.is_empty() {
        q_json["open"] = json!(scale_num_str(open_raw, factor));
    }
    if !high_raw.is_empty() {
        q_json["high"] = json!(scale_num_str(high_raw, factor));
    }
    if !low_raw.is_empty() {
        q_json["low"] = json!(scale_num_str(low_raw, factor));
    }

    let q = FetchedQuote {
        json: q_json,
        expiry: got_exp.to_string(),
        price_paise: to_paise(lp_raw),
        open_paise: to_paise(open_raw),
        high_paise: to_paise(high_raw),
        low_paise: to_paise(low_raw),
        volume: parse_f64(data.get("tradedVol").and_then(Value::as_str).unwrap_or("")) as i64,
        open_interest: parse_f64(data.get("openInt").and_then(Value::as_str).unwrap_or("")) as i64,
        updated,
    };
    Ok((Some(q), false))
}

/// Probes Moneycontrol pricefeed across months 0..=14 when HTML scraping finds fewer than 3 contracts.
async fn discover_mcx_expiries(state: &AppState, sym: &str, skip: &[String]) -> Vec<String> {
    let today = ist_today();
    let now_ist = Utc::now().with_timezone(&ist_offset()).date_naive();
    let base_yr = now_ist.year();
    let base_mo = now_ist.month() as i32 - 1;
    let skip_set: HashSet<&str> = skip.iter().map(String::as_str).collect();
    let mut valid: BTreeSet<String> = BTreeSet::new();

    for offset in (0..=14i32).step_by(2) {
        let non_skipped = valid.iter().filter(|d| !skip_set.contains(d.as_str())).count();
        if non_skipped > MIN_MCX_EXPIRIES {
            break;
        }
        let mut batch = Vec::new();
        for o in offset..offset + 2 {
            let tm = base_yr * 12 + base_mo + o;
            let yr = tm.div_euclid(12);
            let mo = (tm.rem_euclid(12) + 1) as u32;
            for day in ["05", "04", "03", "02", "01", "06"] {
                let iso = format!("{yr:04}-{mo:02}-{day}");
                if iso >= today && !valid.contains(&iso) {
                    batch.push(iso);
                }
            }
        }
        let futs = batch.into_iter().map(|exp| async move {
            let ok = matches!(fetch_mcx_quote_contract(state, sym, &exp).await, Ok((Some(_), false)));
            (exp, ok)
        });
        for (exp, ok) in join_all(futs).await {
            if ok {
                valid.insert(exp);
            }
        }
    }
    valid.into_iter().take(6).collect()
}

pub async fn refresh_mcx_expiries(state: &AppState, sym: &str) -> anyhow::Result<Vec<Value>> {
    let sym = sym.to_ascii_uppercase();
    if mcx_page_url(&sym).is_none() {
        anyhow::bail!("Unsupported MCX symbol");
    }
    let today = ist_today();
    let existing = state
        .db
        .get_doc(&state.db.main_ks, "mcx_expiries", &sym)
        .await?
        .map(|(d, _)| d)
        .unwrap_or_else(|| doc! { "_id": &sym });
    let old_expiries = str_list(&existing, "expiries");
    let added = str_list(&existing, "add");
    let removed = str_list(&existing, "del");

    let mut date_set: BTreeSet<String> = fetch_mcx_expiries_from_html(&state.http, &sym)
        .await
        .into_iter()
        .collect();

    let count_active = |cand: &BTreeSet<String>| -> usize {
        cand.iter()
            .chain(added.iter())
            .filter(|d| d.as_str() >= today.as_str() && !removed.iter().any(|r| r == *d))
            .collect::<HashSet<_>>()
            .len()
    };

    if count_active(&date_set) < MIN_MCX_EXPIRIES {
        for d in discover_mcx_expiries(state, &sym, &removed).await {
            date_set.insert(d);
        }
    }
    if count_active(&date_set) < MIN_MCX_EXPIRIES {
        for d in old_expiries {
            if d >= today {
                date_set.insert(d);
            }
        }
    }
    let dates: Vec<String> = date_set.into_iter().collect();
    if dates.is_empty() {
        anyhow::bail!("Unable to discover active expiry dates for {sym}");
    }

    let now = bson_now_ms();
    let date_bsons: Vec<Bson> = dates.into_iter().map(Bson::String).collect();
    let saved = state
        .db
        .upsert_doc_with(&state.db.main_ks, "mcx_expiries", &sym, |old| {
            let mut next = old.cloned().unwrap_or_else(|| doc! { "_id": &sym });
            next.insert("expiries", date_bsons.clone());
            next.insert("fetched_at", now);
            Ok(Some((next, ())))
        })
        .await?
        .map(|(d, _)| d)
        .unwrap_or(existing);

    state.db.invalidate_mcx_exp_cache();
    invalidate_mcx_live_cache().await;
    Ok(build_active_expiries(&sym, &saved, &today))
}

pub async fn active_expiry_items(state: &AppState, sym: &str) -> Vec<Value> {
    let sym = sym.to_ascii_uppercase();
    let today = ist_today();
    let doc_opt = state
        .db
        .get_doc(&state.db.main_ks, "mcx_expiries", &sym)
        .await
        .ok()
        .flatten()
        .map(|(d, _)| d);

    let active = doc_opt
        .as_ref()
        .map(|d| build_active_expiries(&sym, d, &today))
        .unwrap_or_default();

    if active.len() < MIN_MCX_EXPIRIES {
        let should_try = MCX_TRY_TIMES
            .get(&sym)
            .map(|t| Instant::now().duration_since(*t) >= Duration::from_secs(900))
            .unwrap_or(true);
        if should_try {
            MCX_TRY_TIMES.insert(sym.clone(), Instant::now());
            if let Ok(fresh) = refresh_mcx_expiries(state, &sym).await {
                if !fresh.is_empty() {
                    return fresh;
                }
            }
        }
    }
    active
}

async fn fetch_mcx_quote(state: &AppState, sym: &str, nearest: bool) -> anyhow::Result<FetchedQuote> {
    let mut items = active_expiry_items(state, sym).await;
    if items.is_empty() {
        anyhow::bail!("No active {sym} contract");
    }
    let chosen = if nearest {
        pick_nearest_expiry(&items)
    } else {
        pick_default_expiry(&items)
    };
    if chosen.is_empty() {
        anyhow::bail!("No active {sym} contract");
    }

    match fetch_mcx_quote_contract(state, sym, &chosen).await {
        Ok((Some(q), false)) => return Ok(q),
        Ok((_, _)) => {}
        Err(e) => return Err(e),
    }

    // Contract rolled over / rejected by Moneycontrol: force refresh once and retry.
    if let Ok(fresh) = refresh_mcx_expiries(state, sym).await {
        if !fresh.is_empty() {
            items = fresh;
            let retry_exp = if nearest {
                pick_nearest_expiry(&items)
            } else {
                pick_default_expiry(&items)
            };
            if !retry_exp.is_empty() {
                if let Ok((Some(q), false)) = fetch_mcx_quote_contract(state, sym, &retry_exp).await {
                    return Ok(q);
                }
            }
        }
    }

    let nearest_exp = pick_nearest_expiry(&items);
    if !nearest_exp.is_empty() && nearest_exp != chosen {
        if let Ok((Some(q), false)) = fetch_mcx_quote_contract(state, sym, &nearest_exp).await {
            return Ok(q);
        }
    }
    anyhow::bail!("Could not fetch {sym} contract")
}

/// GET /api/mcx/prices
pub async fn mcx_prices(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await {
        return r;
    }
    if !actor.root && !actor.live_rate {
        return fail_resp(403, "Live rates are for the root account and the people it lets in");
    }

    {
        let cache = MCX_LIVE_CACHE.read().await;
        if let Some((at, ref val)) = *cache {
            if Instant::now().duration_since(at) < Duration::from_secs(60) {
                return ok_val(StatusCode::OK, "MCX prices loaded", val.clone());
            }
        }
    }

    let _flight = MCX_LIVE_FLIGHT.lock().await;
    {
        let cache = MCX_LIVE_CACHE.read().await;
        if let Some((at, ref val)) = *cache {
            if Instant::now().duration_since(at) < Duration::from_secs(60) {
                return ok_val(StatusCode::OK, "MCX prices loaded", val.clone());
            }
        }
    }

    let (silver_res, gold_res) = tokio::join!(
        fetch_mcx_quote(&state, "SILVER", false),
        fetch_mcx_quote(&state, "GOLD", false),
    );
    let (Ok(silver), Ok(gold)) = (silver_res, gold_res) else {
        return fail_resp(502, "Could not fetch MCX live prices right now");
    };

    let data = json!({
        "silver": silver.json,
        "gold": gold.json,
        "fetchedAt": Utc::now().to_rfc3339(),
    });
    *MCX_LIVE_CACHE.write().await = Some((Instant::now(), data.clone()));
    ok_val(StatusCode::OK, "MCX prices loaded", data)
}

#[derive(Deserialize)]
pub struct McxHistoryQuery {
    pub metal: Option<String>,
    pub days: Option<usize>,
    pub hours: Option<i64>,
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
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await {
        return r;
    }
    if !actor.root && !actor.live_rate {
        return fail_resp(403, "Live rates are for the root account and the people it lets in");
    }

    let metal = q.metal.as_deref().unwrap_or("Gold");
    let sym = mcx_symbol_for_metal(metal);
    if sym.is_empty() {
        return fail_resp(400, "Choose Gold or Silver");
    }
    let want_days = q.days.unwrap_or(30).clamp(1, 800);
    let want_hours = q.hours.unwrap_or(168).clamp(1, 90 * 24);

    let (mut day_bars, mut tick_pts) = load_mcx_prices(&state.db, &state.http, sym, want_days).await;
    if day_bars.len() > want_days {
        day_bars = day_bars.split_off(day_bars.len() - want_days);
    }
    let since_dt = Utc::now() - chrono::Duration::hours(want_hours);
    tick_pts.retain(|t| t.at >= since_dt);

    ok_val(
        StatusCode::OK,
        "MCX history loaded",
        json!({
            "metal": metal,
            "symbol": sym,
            "unit": "kg",
            "days": day_bars,
            "hours": tick_pts,
        }),
    )
}

/// GET /api/mcx/expiries
pub async fn mcx_expiries(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await {
        return r;
    }
    if !actor.root && !actor.live_rate {
        return fail_resp(403, "Live rates are for the root account and the people it lets in");
    }
    let (silver, gold) = tokio::join!(
        active_expiry_items(&state, "SILVER"),
        active_expiry_items(&state, "GOLD"),
    );
    ok_val(
        StatusCode::OK,
        "MCX expiries loaded",
        json!({
            "silver": silver,
            "gold": gold,
        }),
    )
}

async fn record_mcx_hour(state: &AppState) {
    let now_utc = Utc::now();
    let hour_stamp = now_utc.format("%Y-%m-%dT%H").to_string();
    let at_hour = now_utc
        .date_naive()
        .and_hms_opt(now_utc.time().hour(), 0, 0)
        .map(|ndt| chrono::DateTime::<Utc>::from_naive_utc_and_offset(ndt, Utc))
        .unwrap_or(now_utc);
    let at_bson = BsonDateTime::from_millis(at_hour.timestamp_millis());
    let now_bson = bson_now_ms();

    for sym in ["SILVER", "GOLD"] {
        let Ok(q) = fetch_mcx_quote(state, sym, false).await else {
            continue;
        };
        if q.price_paise <= 0 {
            continue;
        }
        let tick_id = format!("{sym}:{hour_stamp}");
        let px = q.price_paise;
        let _ = state
            .db
            .upsert_doc_with(&state.db.main_ks, "mcx_ticks", &tick_id, |old| {
                let mut next = old.cloned().unwrap_or_else(|| {
                    doc! {
                        "_id": &tick_id,
                        "sym": sym,
                        "o": px,
                        "h": px,
                        "l": px,
                        "src": "live",
                    }
                });
                let cur_h = next.get_i64("h").unwrap_or(px);
                let cur_l = next.get_i64("l").unwrap_or(px);
                next.insert("exp", &q.expiry);
                next.insert("at", at_bson);
                next.insert("px", px);
                next.insert("h", cur_h.max(px));
                next.insert("l", cur_l.min(px));
                if q.volume > 0 {
                    next.insert("vol", q.volume);
                }
                if q.open_interest > 0 {
                    next.insert("oi", q.open_interest);
                }
                next.insert("u_at", now_bson);
                Ok(Some((next, ())))
            })
            .await;

        let day = q
            .updated
            .unwrap_or(now_utc)
            .with_timezone(&ist_offset())
            .format("%Y-%m-%d")
            .to_string();
        let day_id = format!("{sym}:{day}");
        let _ = state
            .db
            .upsert_doc_with(&state.db.main_ks, "mcx_days", &day_id, |old| {
                let mut next = old.cloned().unwrap_or_else(|| doc! { "_id": &day_id, "src": "live" });
                next.insert("sym", sym);
                next.insert("day", &day);
                next.insert("exp", &q.expiry);
                next.insert("c", px);
                if q.open_paise > 0 { next.insert("o", q.open_paise); }
                if q.high_paise > 0 { next.insert("h", q.high_paise); }
                if q.low_paise > 0 { next.insert("l", q.low_paise); }
                next.insert("u_at", now_bson);
                Ok(Some((next, ())))
            })
            .await;
    }
}

pub fn spawn_mcx_poller(state: Arc<AppState>) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(20)).await;
        let mut ticks = 0u64;
        loop {
            if ticks % 24 == 0 {
                let _ = tokio::join!(
                    refresh_mcx_expiries(&state, "SILVER"),
                    refresh_mcx_expiries(&state, "GOLD"),
                );
            }
            record_mcx_hour(&state).await;
            ticks = ticks.wrapping_add(1);
            tokio::time::sleep(Duration::from_secs(3600)).await;
        }
    });
}
