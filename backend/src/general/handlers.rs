use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::Response;
use rustc_hash::FxHashMap;
use serde::Deserialize;

use crate::auth::{
    authenticate_actor, enforce_plan, enforce_rate_limit, fail_resp, load_company, require_full_ai,
    require_read, AuthState, AuthedActor,
};
use crate::general::book::{day_string, Rows};
use crate::cache::{ai_slot, RedisCache};
use crate::config::Config;
use crate::docdb::DocDb;
use crate::general::forecast::{active_fc_cache_kind, compute_forecast};
use crate::general::insights::{compute_insights, compute_reorder, statistics_only, ReorderOpts};
use crate::general::intel::build_intel_report;
use crate::models::Company;
use crate::general::stats::evaluate_past_predictions;
use crate::general::summary::{build_statistics_summary, SummaryParams};
use crate::general::board::{due_book, live_book};
use crate::general::workdue::DueBook;

pub struct AppState {
    pub cfg: Config,
    pub db: Arc<DocDb>,
    pub redis: RedisCache,
    pub auth: AuthState,
    pub http: reqwest::Client,
    pub version_hdr: Option<HeaderValue>,
}

#[derive(Deserialize)]
pub struct MetalQuery {
    pub metal: Option<String>,
    pub fresh: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReorderQuery {
    pub metal: Option<String>,
    pub fresh: Option<String>,
    pub service: Option<i32>,
    pub cover: Option<i32>,
    pub lead: Option<i32>,
    pub all: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SummaryQuery {
    pub metal: Option<String>,
    pub fresh: Option<String>,
    pub period: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub measure: Option<String>,
    #[serde(alias = "profit_kind")]
    pub profit_kind: Option<String>,
    #[serde(alias = "missing_scope")]
    pub missing_scope: Option<String>,
}

pub fn json_ok_envelope(message: &str, data_raw: &[u8]) -> Response {
    let mut body = Vec::with_capacity(data_raw.len() + message.len() + 32);
    let msg_json = serde_json::to_string(message).unwrap_or_else(|_| "\"OK\"".to_string());
    body.extend_from_slice(br#"{"message":"#);
    body.extend_from_slice(msg_json.as_bytes());
    body.extend_from_slice(br#","data":"#);
    body.extend_from_slice(data_raw);
    body.push(b'}');

    let mut resp = Response::new(axum::body::Body::from(body));
    *resp.status_mut() = StatusCode::OK;
    resp.headers_mut().insert(
        axum::http::header::CONTENT_TYPE,
        HeaderValue::from_static("application/json; charset=utf-8"),
    );
    resp
}

async fn authorize_ai_request(
    headers: &HeaderMap,
    state: &AppState,
    feature: &str,
    reads: &[&str],
    full_ai_required: bool,
) -> Result<AuthedActor, Response> {
    let actor = authenticate_actor(headers, &state.db, &state.redis, &state.auth).await?;
    enforce_rate_limit(&actor, &state.redis).await?;
    enforce_plan(&actor, feature, &state.db, &state.redis, &state.auth).await?;
    for &kind in reads {
        require_read(&actor, kind)?;
    }
    if full_ai_required {
        require_full_ai(&actor)?;
    }
    Ok(actor)
}

/// seat is one of the places for heavy reads, held while an AI answer is worked out: the outer guard leaves /api/ai out
/// of its lanes because its handlers take one (guard.rs heavy_read).
async fn seat() -> Result<Option<tokio::sync::OwnedSemaphorePermit>, Response> {
    match crate::general::live::app() {
        Some(a) => crate::general::guard::take_seat(&a).await.map(Some),
        None => Ok(None),
    }
}

async fn resolve_metal(
    state: &AppState,
    tid: &str,
    requested: Option<&str>,
) -> Result<(Company, String, bool, String), Response> {
    let company = load_company(&state.db, &state.auth, tid)
        .await
        .map_err(|_| fail_resp(500, "Something went wrong"))?;

    let mut metal = requested.unwrap_or("").trim().to_string();
    if metal.is_empty() {
        metal = if company.default_metal.is_empty() {
            "Gold".to_string()
        } else {
            company.default_metal.clone()
        };
    }
    if !company.known_metal(&metal) {
        return Err(fail_resp(422, "Choose a metal from Settings → Metal and weights"));
    }
    let imitation = company.is_imitation(&metal);
    let unit = company.unit_for(&metal);
    Ok((company, metal, imitation, unit))
}

async fn prepare_ai_call(
    state: &AppState,
    headers: &HeaderMap,
    requested_metal: Option<&str>,
    full_ai_required: bool,
) -> Result<(AuthedActor, String, bool, String, Option<tokio::sync::OwnedSemaphorePermit>), Response> {
    let actor = authorize_ai_request(headers, state, "ai", &["invoices", "products"], full_ai_required).await?;
    let (_, metal, imitation, unit) = resolve_metal(state, &actor.tenant_id, requested_metal).await?;
    Ok((actor, metal, imitation, unit, seat().await?))
}

fn err_500(label: &str, tid: &str, err: &anyhow::Error) -> Response {
    tracing::error!("{label} failed for {tid}: {err:#}");
    fail_resp(500, "Something went wrong")
}

pub async fn get_ai_insights(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<MetalQuery>,
) -> Response {
    let (actor, metal, imitation, unit, _seat) =
        match prepare_ai_call(&state, &headers, query.metal.as_deref(), false).await {
            Ok(v) => v,
            Err(r) => return r,
        };
    let fresh = query.fresh.as_deref() == Some("1");
    let tid = &actor.tenant_id;

    match state
        .redis
        .live_cached_raw("ins", tid, &metal, fresh, |_ver, _today| async {
            let live = live_book(&state, tid, &metal, imitation).await?;
            let book = &live.book;
            Ok(compute_insights(&state.db, tid, book, &unit).await)
        })
        .await
    {
        // Who buys, with their phones, needs the right to customers and to retail bills, which name buyers too.
        Ok((raw, _)) if !(actor.root || actor.ai_full) => match statistics_only(&raw, crate::auth::can_read(&actor.role, "customers") && crate::auth::can_read(&actor.role, "retail")) {
            Some(stripped) => json_ok_envelope("Statistics", &stripped),
            None => fail_resp(500, "Something went wrong"),
        },
        Ok((raw, _)) => json_ok_envelope("AI insights", &raw),
        Err(err) => err_500("get_ai_insights", tid, &err),
    }
}

pub async fn get_ai_reorder(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<ReorderQuery>,
) -> Response {
    let (actor, metal, imitation, unit, _seat) =
        match prepare_ai_call(&state, &headers, query.metal.as_deref(), false).await {
            Ok(v) => v,
            Err(r) => return r,
        };
    let (service, z) = match query.service.unwrap_or(95) {
        90 => (90, 1.2816),
        99 => (99, 2.3263),
        _ => (95, 1.6449),
    };
    // Each plan is kept for the day, so the days asked for go up to the next step and a company has a few of them, not one
    // for every number somebody sends.
    let step = |v: i32, steps: &[i32]| steps.iter().copied().find(|s| v <= *s).unwrap_or(steps[steps.len() - 1]);
    let cover = step(query.cover.unwrap_or(30), &[7, 15, 30, 45, 60, 90, 120, 180]);
    let def_lead = step(query.lead.unwrap_or(7), &[1, 3, 7, 10, 15, 21, 30, 45, 60, 90, 120]);
    let every = query.all.as_deref() == Some("1");
    let fresh = query.fresh.as_deref() == Some("1");
    let tid = &actor.tenant_id;
    let cache_kind = format!("reo:{service}:{cover}:{def_lead}:{every}");

    match state
        .redis
        .live_cached_raw(&cache_kind, tid, &metal, fresh, |_ver, _today| async {
            let live = live_book(&state, tid, &metal, imitation).await?;
            let book = &live.book;
            Ok(compute_reorder(
                &state.db,
                tid,
                book,
                &unit,
                ReorderOpts {
                    service,
                    z,
                    cover,
                    def_lead,
                    every,
                },
            )
            .await)
        })
        .await
    {
        // How past predictions came out, with sales and profit, is part of the full AI alone, as in the insights.
        Ok((raw, _)) if !(actor.root || actor.ai_full) => match serde_json::from_slice::<HashMap<String, Box<serde_json::value::RawValue>>>(&raw) {
            Ok(mut plan) => {
                plan.remove("statistics");
                match serde_json::to_vec(&plan) {
                    Ok(stripped) => json_ok_envelope("Reorder plan", &stripped),
                    Err(_) => fail_resp(500, "Something went wrong"),
                }
            }
            Err(_) => fail_resp(500, "Something went wrong"),
        },
        Ok((raw, _)) => json_ok_envelope("Reorder plan", &raw),
        Err(err) => err_500("get_ai_reorder", tid, &err),
    }
}

pub async fn get_ai_statistics(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<MetalQuery>,
) -> Response {
    let (actor, metal, imitation, _, _seat) =
        match prepare_ai_call(&state, &headers, query.metal.as_deref(), true).await {
            Ok(v) => v,
            Err(r) => return r,
        };
    let fresh = query.fresh.as_deref() == Some("1");
    let tid = &actor.tenant_id;

    match state
        .redis
        .live_cached_raw("stat", tid, &metal, fresh, |_ver, _today| async {
            let live = live_book(&state, tid, &metal, imitation).await?;
            let book = &live.book;
            let (_cal, rep) =
                evaluate_past_predictions(&state.db, tid, &metal, book.today, || {
                    book.build_actual_lookup()
                })
                .await;
            Ok(rep)
        })
        .await
    {
        Ok((raw, _)) => json_ok_envelope("AI statistics", &raw),
        Err(err) => err_500("get_ai_statistics", tid, &err),
    }
}

pub async fn get_ai_statistics_summary(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<SummaryQuery>,
) -> Response {
    let (actor, metal, imitation, _, _seat) =
        match prepare_ai_call(&state, &headers, query.metal.as_deref(), false).await {
            Ok(v) => v,
            Err(r) => return r,
        };

    // Each choice is one of a few words and each day a real one: they name the kept answer, and free text there would
    // fill Redis with reports nobody reads again, pushing out other businesses' sessions.
    let one_of = |v: Option<String>, known: &[&str]| {
        let v = v.unwrap_or_default();
        known.iter().find(|k| **k == v).unwrap_or(&known[0]).to_string()
    };
    let period = one_of(query.period, &["1m", "2m", "6m", "12m", "all", "custom"]);
    let custom = period == "custom";
    let day = |v: Option<String>| v.filter(|d| custom && crate::general::util::valid_day(d)).unwrap_or_default();
    let (custom_from, custom_to) = (day(query.from), day(query.to));
    let measure = one_of(query.measure, &["amount", "weight", "fine"]);
    let profit_kind = one_of(query.profit_kind, &["amount", "fine"]);
    let missing_scope = one_of(query.missing_scope, &["sold", "all"]);
    let fresh = query.fresh.as_deref() == Some("1");
    let tid = &actor.tenant_id;
    // What the person's role does not open stays out of the report: what works cost, who buys, and the racks.
    let see = |k: &str| crate::auth::can_read(&actor.role, k);
    let (works, customers, racks) = (see("works") && see("wages"), see("customers"), see("racks"));

    let cache_kind = format!("sum:{period}:{measure}:{profit_kind}:{missing_scope}:{}{}{}", works as u8, customers as u8, racks as u8);
    let params = SummaryParams {
        period,
        custom_from,
        custom_to,
        measure,
        profit_kind,
        missing_scope,
        works,
        customers,
        racks,
    };

    let work_out = || async {
        let live = live_book(&state, tid, &metal, imitation).await?;
        let rep = tokio::task::spawn_blocking(move || build_statistics_summary(&live.book, &params))
            .await
            .map_err(|e| anyhow::anyhow!("summary join: {e}"))?;
        anyhow::Ok(rep)
    };
    // A range someone typed is worked out each time: kept a day in Redis, its answer would be there for one look.
    if custom {
        return match work_out().await.and_then(|rep| Ok(serde_json::to_vec(&rep)?)) {
            Ok(raw) => json_ok_envelope("Statistics summary", &raw),
            Err(err) => err_500("get_ai_statistics_summary", tid, &err),
        };
    }
    match state.redis.live_cached_raw(&cache_kind, tid, &metal, fresh, |_ver, _today| work_out()).await {
        Ok((raw, _)) => json_ok_envelope("Statistics summary", &raw),
        Err(err) => err_500("get_ai_statistics_summary", tid, &err),
    }
}

pub async fn get_ai_forecast(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<MetalQuery>,
) -> Response {
    let (actor, metal, imitation, _, _seat) =
        match prepare_ai_call(&state, &headers, query.metal.as_deref(), true).await {
            Ok(v) => v,
            Err(r) => return r,
        };
    let fresh = query.fresh.as_deref() == Some("1");
    let tid = &actor.tenant_id;
    let cache_kind = active_fc_cache_kind(&state.db, &metal, imitation).await;

    match state
        .redis
        .live_cached_raw(&cache_kind, tid, &metal, fresh, |_ver, _today| async {
            let live = live_book(&state, tid, &metal, imitation).await?;
            let book = &live.book;
            Ok(compute_forecast(&state.db, &state.http, tid, book).await)
        })
        .await
    {
        Ok((raw, _)) => json_ok_envelope("Predictions", &raw),
        Err(err) => err_500("get_ai_forecast", tid, &err),
    }
}

pub async fn get_ai_models(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<MetalQuery>,
) -> Response {
    let (actor, metal, imitation, _, _seat) =
        match prepare_ai_call(&state, &headers, query.metal.as_deref(), true).await {
            Ok(v) => v,
            Err(r) => return r,
        };
    let fresh = query.fresh.as_deref() == Some("1");
    let tid = &actor.tenant_id;

    match state
        .redis
        .live_cached_raw("rep", tid, &metal, fresh, |_ver, _today| async {
            let live = live_book(&state, tid, &metal, imitation).await?;
            let (slot, _) = ai_slot();
            let today_str = day_string(live.book.today);
            let rep = tokio::task::spawn_blocking(move || {
                build_intel_report(&live.book, &slot, &today_str, false)
            })
            .await
            .map_err(|e| anyhow::anyhow!("intel join: {e}"))?;
            Ok(rep)
        })
        .await
    {
        Ok((raw, true)) => {
            // Patch the deterministic `"cached":false,"profile":` header slice without JSON reparsing.
            const NEEDLE: &[u8] = br#""cached":false,"profile":"#;
            if let Some(pos) = raw.windows(NEEDLE.len()).position(|w| w == NEEDLE) {
                let mut patched = Vec::with_capacity(raw.len().saturating_sub(1));
                patched.extend_from_slice(&raw[..pos + 9]);
                patched.extend_from_slice(b"true");
                patched.extend_from_slice(&raw[pos + 14..]);
                return json_ok_envelope("Analytics models", &patched);
            }
            if let Ok(mut v) = serde_json::from_slice::<serde_json::Value>(&raw) {
                if let Some(obj) = v.as_object_mut() {
                    obj.insert("cached".into(), serde_json::Value::Bool(true));
                    if let Ok(patched) = serde_json::to_vec(&v) {
                        return json_ok_envelope("Analytics models", &patched);
                    }
                }
            }
            json_ok_envelope("Analytics models", &raw)
        }
        Ok((raw, false)) => json_ok_envelope("Analytics models", &raw),
        Err(err) => err_500("get_ai_models", tid, &err),
    }
}

pub async fn get_ai_works(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Response {
    let actor = match authorize_ai_request(&headers, &state, "work", &["works"], false).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    let _seat = match seat().await {
        Ok(s) => s,
        Err(r) => return r,
    };
    match due_book(&state, &actor.tenant_id).await {
        Ok(dbk) => match serde_json::to_vec(&dbk.open_report()) {
            Ok(raw) => json_ok_envelope("Work due dates", &raw),
            Err(_) => fail_resp(500, "Something went wrong"),
        },
        Err(err) => err_500("get_ai_works", &actor.tenant_id, &err),
    }
}

/// works_due_report is a company's unfinished works past the days they should take, with the line a notice says of
/// each (app/loops.rs).
pub async fn works_due_report(state: &AppState, tid: &str) -> Option<crate::general::workdue::InternalWorksDueResponse> {
    // Asked for every company in turn, so it reads for itself and keeps nothing in RAM.
    let (mut works, mut customers) = (Rows::new("works", None), Rows::new("customers", None));
    let (company, works_read, _) = tokio::join!(load_company(&state.db, &state.auth, tid), works.sync(&state.db, tid), customers.sync(&state.db, tid));
    let dbk = match works_read.and(company) {
        Ok(company) => DueBook::build(company, &works),
        Err(err) => {
            tracing::error!("works due: loading the works of {tid} failed: {err:#}");
            return None;
        }
    };
    let customers: FxHashMap<String, String> = customers.iter().filter(|r| !r.name.is_empty()).map(|r| (r.id.clone(), r.name.clone())).collect();
    Some(dbk.late_notice_items(&customers))
}

