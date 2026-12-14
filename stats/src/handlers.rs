use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::Utc;
use rustc_hash::FxHashMap;
use serde::Deserialize;

use crate::auth::{
    authenticate_actor, enforce_plan, enforce_rate_limit, fail_resp, load_company, require_full_ai,
    require_read, AuthState, AuthedActor,
};
use crate::book::{day_string, decode_record_bson, today_number, AiBook};
use crate::cache::{ai_slot, RedisCache};
use crate::config::Config;
use crate::docdb::DocDb;
use crate::forecast::{active_fc_cache_kind, compute_forecast};
use crate::insights::{compute_insights, compute_reorder, statistics_only, ReorderOpts};
use crate::intel::build_intel_report;
use crate::models::{
    metal_to_bson, Company, EvaluateRequest, EvaluateResponse, PersistInsightsRequest,
    PersistReorderRequest,
};
use crate::stats::{
    evaluate_past_predictions, persist_ai_insights, persist_reorder_predictions,
};
use crate::summary::{build_statistics_summary, SummaryParams};
use crate::workdue::DueBook;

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

#[derive(Deserialize)]
pub struct TidQuery {
    pub tid: String,
}

#[derive(Deserialize)]
pub struct CountQuery {
    pub tid: String,
    pub metal: String,
}

fn json_ok_envelope(message: &str, data_raw: &[u8]) -> Response {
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
) -> Result<(AuthedActor, String, bool, String), Response> {
    let actor = authorize_ai_request(headers, state, "ai", &["invoices", "products"], full_ai_required).await?;
    let (_, metal, imitation, unit) = resolve_metal(state, &actor.tenant_id, requested_metal).await?;
    Ok((actor, metal, imitation, unit))
}

fn err_500(label: &str, tid: &str, err: &anyhow::Error) -> Response {
    tracing::error!("{label} failed for {tid}: {err:#}");
    fail_resp(500, "Something went wrong")
}

pub async fn health(State(state): State<Arc<AppState>>) -> Response {
    if state.db.ping().await.is_err() {
        return (StatusCode::SERVICE_UNAVAILABLE, Json(serde_json::json!({ "status": "down" }))).into_response();
    }
    if state.redis.enabled && state.redis.ping().await.is_err() {
        return (StatusCode::SERVICE_UNAVAILABLE, Json(serde_json::json!({ "status": "down" }))).into_response();
    }
    (StatusCode::OK, Json(serde_json::json!({ "status": "ok" }))).into_response()
}

pub async fn get_ai_insights(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<MetalQuery>,
) -> Response {
    let (actor, metal, imitation, unit) =
        match prepare_ai_call(&state, &headers, query.metal.as_deref(), false).await {
            Ok(v) => v,
            Err(r) => return r,
        };
    let fresh = query.fresh.as_deref() == Some("1");
    let tid = &actor.tenant_id;

    match state
        .redis
        .live_cached_raw("ins", tid, &metal, fresh, |_ver, _today| async {
            let book = AiBook::load(&state.db, &state.auth, tid, &metal, imitation).await?;
            Ok(compute_insights(&state.db, tid, &book, &unit).await)
        })
        .await
    {
        Ok((raw, _)) if !(actor.root || actor.ai_full) => match statistics_only(&raw) {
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
    let (actor, metal, imitation, unit) =
        match prepare_ai_call(&state, &headers, query.metal.as_deref(), false).await {
            Ok(v) => v,
            Err(r) => return r,
        };
    let (service, z) = match query.service.unwrap_or(95) {
        90 => (90, 1.2816),
        99 => (99, 2.3263),
        _ => (95, 1.6449),
    };
    let cover = query.cover.unwrap_or(30).clamp(7, 180);
    let def_lead = query.lead.unwrap_or(7).clamp(1, 120);
    let every = query.all.as_deref() == Some("1");
    let fresh = query.fresh.as_deref() == Some("1");
    let tid = &actor.tenant_id;
    let cache_kind = format!("reo:{service}:{cover}:{def_lead}:{every}");

    match state
        .redis
        .live_cached_raw(&cache_kind, tid, &metal, fresh, |_ver, _today| async {
            let book = AiBook::load(&state.db, &state.auth, tid, &metal, imitation).await?;
            Ok(compute_reorder(
                &state.db,
                tid,
                &book,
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
        Ok((raw, _)) => json_ok_envelope("Reorder plan", &raw),
        Err(err) => err_500("get_ai_reorder", tid, &err),
    }
}

pub async fn get_ai_statistics(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<MetalQuery>,
) -> Response {
    let (actor, metal, imitation, _) =
        match prepare_ai_call(&state, &headers, query.metal.as_deref(), true).await {
            Ok(v) => v,
            Err(r) => return r,
        };
    let fresh = query.fresh.as_deref() == Some("1");
    let tid = &actor.tenant_id;

    match state
        .redis
        .live_cached_raw("stat", tid, &metal, fresh, |_ver, _today| async {
            let book = AiBook::load(&state.db, &state.auth, tid, &metal, imitation).await?;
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
    let (actor, metal, imitation, _) =
        match prepare_ai_call(&state, &headers, query.metal.as_deref(), false).await {
            Ok(v) => v,
            Err(r) => return r,
        };

    let period = query.period.unwrap_or_else(|| "month".into());
    let custom_from = query.from.unwrap_or_default();
    let custom_to = query.to.unwrap_or_default();
    let measure = query.measure.unwrap_or_else(|| "amount".into());
    let profit_kind = query.profit_kind.unwrap_or_else(|| "total".into());
    let missing_scope = query.missing_scope.unwrap_or_else(|| "metal".into());
    let fresh = query.fresh.as_deref() == Some("1");
    let tid = &actor.tenant_id;

    let cache_kind = format!(
        "sum:{period}:{custom_from}:{custom_to}:{measure}:{profit_kind}:{missing_scope}"
    );
    let params = SummaryParams {
        period,
        custom_from,
        custom_to,
        measure,
        profit_kind,
        missing_scope,
    };

    match state
        .redis
        .live_cached_raw(&cache_kind, tid, &metal, fresh, |_ver, _today| async {
            let book = AiBook::load(&state.db, &state.auth, tid, &metal, imitation).await?;
            let rep = tokio::task::spawn_blocking(move || build_statistics_summary(&book, &params))
                .await
                .map_err(|e| anyhow::anyhow!("summary join: {e}"))?;
            Ok(rep)
        })
        .await
    {
        Ok((raw, _)) => json_ok_envelope("Statistics summary", &raw),
        Err(err) => err_500("get_ai_statistics_summary", tid, &err),
    }
}

pub async fn get_ai_forecast(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<MetalQuery>,
) -> Response {
    let (actor, metal, imitation, _) =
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
            let book = AiBook::load(&state.db, &state.auth, tid, &metal, imitation).await?;
            Ok(compute_forecast(&state.db, &state.http, tid, &book).await)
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
    let (actor, metal, imitation, _) =
        match prepare_ai_call(&state, &headers, query.metal.as_deref(), true).await {
            Ok(v) => v,
            Err(r) => return r,
        };
    let fresh = query.fresh.as_deref() == Some("1");
    let tid = &actor.tenant_id;

    match state
        .redis
        .live_cached_raw("rep", tid, &metal, fresh, |_ver, _today| async {
            let book = AiBook::load(&state.db, &state.auth, tid, &metal, imitation).await?;
            let (slot, _) = ai_slot();
            let today_str = day_string(book.today);
            let rep = tokio::task::spawn_blocking(move || {
                build_intel_report(&book, &slot, &today_str, false)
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
    match DueBook::load(&state.db, &state.auth, &actor.tenant_id).await {
        Ok(dbk) => match serde_json::to_vec(&dbk.open_report()) {
            Ok(raw) => json_ok_envelope("Work due dates", &raw),
            Err(_) => fail_resp(500, "Something went wrong"),
        },
        Err(err) => err_500("get_ai_works", &actor.tenant_id, &err),
    }
}

pub async fn internal_works_due(
    State(state): State<Arc<AppState>>,
    Query(query): Query<TidQuery>,
) -> Response {
    let tid = &query.tid;
    let (dbk_res, cust_res) = tokio::join!(
        DueBook::load(&state.db, &state.auth, tid),
        state.db.find_by_tid(&state.db.main_ks, "customers", tid),
    );
    let dbk = match dbk_res {
        Ok(b) => b,
        Err(err) => {
            tracing::error!("internal_works_due load failed for {tid}: {err:#}");
            return fail_resp(500, "Failed to load works");
        }
    };
    let mut customers = FxHashMap::default();
    if let Ok(rows) = cust_res {
        for (_, raw, _) in rows {
            if let Ok(r) = decode_record_bson("customers", &raw, None) {
                if !r.is_delete && !r.name.is_empty() {
                    customers.insert(r.id, r.name);
                }
            }
        }
    }
    let out = dbk.late_notice_items(&customers);
    (StatusCode::OK, Json(out)).into_response()
}

pub async fn internal_evaluate(
    State(state): State<Arc<AppState>>,
    Json(req): Json<EvaluateRequest>,
) -> Response {
    let (calibration, report) = if let Some(actuals) = req.actuals {
        evaluate_past_predictions(&state.db, &req.tid, &req.metal, actuals.today, || actuals).await
    } else {
        let today_n = today_number();
        let m_bson = metal_to_bson(&req.metal);
        let today_s = day_string(today_n);
        let has_pending = state
            .db
            .find_pending_predictions(&req.tid, m_bson, &today_s, 1)
            .await
            .is_ok_and(|p| !p.is_empty());
        if has_pending {
            match AiBook::load(&state.db, &state.auth, &req.tid, &req.metal, req.imitation).await {
                Ok(b) => {
                    evaluate_past_predictions(&state.db, &req.tid, &req.metal, b.today, || {
                        b.build_actual_lookup()
                    })
                    .await
                }
                Err(err) => {
                    tracing::error!("internal_evaluate load failed: {err:#}");
                    return fail_resp(500, "Failed to load books");
                }
            }
        } else {
            evaluate_past_predictions(&state.db, &req.tid, &req.metal, today_n, Default::default)
                .await
        }
    };
    (StatusCode::OK, Json(EvaluateResponse { calibration, report })).into_response()
}

pub async fn internal_persist_insights(
    State(state): State<Arc<AppState>>,
    Json(req): Json<PersistInsightsRequest>,
) -> Response {
    if let Err(err) = persist_ai_insights(&state.db, &req).await {
        tracing::error!("persist_ai_insights failed: {err:#}");
        return fail_resp(500, "Failed to store AI predictions");
    }
    (StatusCode::OK, Json(serde_json::json!({ "ok": true, "at": Utc::now() }))).into_response()
}

pub async fn internal_persist_reorder(
    State(state): State<Arc<AppState>>,
    Json(req): Json<PersistReorderRequest>,
) -> Response {
    if let Err(err) = persist_reorder_predictions(&state.db, &req).await {
        tracing::error!("persist_reorder_predictions failed: {err:#}");
        return fail_resp(500, "Failed to store reorder predictions");
    }
    (StatusCode::OK, Json(serde_json::json!({ "ok": true }))).into_response()
}

pub async fn internal_count(
    State(state): State<Arc<AppState>>,
    Query(query): Query<CountQuery>,
) -> Response {
    let m_bson = metal_to_bson(&query.metal);
    match state.db.count_predictions(&query.tid, m_bson).await {
        Ok(count) => (StatusCode::OK, Json(serde_json::json!({ "count": count }))).into_response(),
        Err(err) => {
            tracing::error!("count_predictions failed: {err:#}");
            (StatusCode::OK, Json(serde_json::json!({ "count": 0 }))).into_response()
        }
    }
}
