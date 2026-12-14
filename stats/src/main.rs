mod algorithms;
mod auth;
mod book;
mod cache;
mod config;
mod docdb;
mod docidx;
mod forecast;
mod handlers;
mod insights;
mod intel;
mod mcx;
mod melting;
mod models;
mod ops;
mod patterns;
mod planner;
mod reminders;
mod stats;
mod storage;
mod summary;
mod workdue;
mod workforce;

use std::sync::Arc;
use std::time::Duration;

use axum::extract::{DefaultBodyLimit, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_SECURITY_POLICY, HeaderName, X_CONTENT_TYPE_OPTIONS, X_FRAME_OPTIONS};
use axum::http::{HeaderValue, Request};
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::{get, patch, post, put};
use axum::Router;
use tower_http::compression::CompressionLayer;
use tower_http::CompressionLevel;

use crate::auth::AuthState;
use crate::cache::RedisCache;
use crate::config::Config;
use crate::docdb::DocDb;
use crate::handlers::{
    get_ai_forecast, get_ai_insights, get_ai_models, get_ai_reorder, get_ai_statistics,
    get_ai_statistics_summary, get_ai_works, health, internal_count, internal_evaluate,
    internal_persist_insights, internal_persist_reorder, internal_works_due, AppState,
};

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

const SEC_HEADERS: [(HeaderName, HeaderValue); 6] = [
    (X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
    (X_FRAME_OPTIONS, HeaderValue::from_static("DENY")),
    (HeaderName::from_static("referrer-policy"), HeaderValue::from_static("no-referrer")),
    (CACHE_CONTROL, HeaderValue::from_static("no-store")),
    (CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'")),
    (HeaderName::from_static("cross-origin-resource-policy"), HeaderValue::from_static("same-site")),
];
const X_APP_VERSION: HeaderName = HeaderName::from_static("x-app-version");

async fn security_headers(
    State(state): State<Arc<AppState>>,
    req: Request<axum::body::Body>,
    next: Next,
) -> Response {
    let mut resp = next.run(req).await;
    let headers = resp.headers_mut();
    for (k, v) in &SEC_HEADERS {
        headers.insert(k, v.clone());
    }
    if let Some(ref hv) = state.version_hdr {
        headers.insert(X_APP_VERSION, hv.clone());
    }
    resp
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "annexprime_stats=info".into()),
        )
        .init();

    let cfg = Config::load();
    tracing::info!(
        "starting annex_stats (axum) on {} (db={}, stats_db={}, files_db={})",
        cfg.addr,
        cfg.database,
        cfg.stats_database,
        cfg.files_database
    );

    let db = Arc::new(DocDb::connect(&cfg).await?);
    let redis = RedisCache::connect(&cfg).await?;
    let auth = AuthState::new();
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .tcp_nodelay(true)
        .pool_max_idle_per_host(8)
        .build()?;

    let version_hdr = (!cfg.version.is_empty())
        .then(|| HeaderValue::from_str(&cfg.version).ok())
        .flatten();
    let state = Arc::new(AppState {
        cfg: cfg.clone(),
        db,
        redis,
        auth,
        http,
        version_hdr,
    });

    // Background cleaners and reminder schedulers (moved from Go).
    storage::spawn_upload_cleaner(state.clone());
    reminders::spawn_reminder_loops(state.clone());

    let upload_routes = Router::new()
        .route("/api/storage/files", post(storage::upload_storage_file))
        .route("/api/storage/uploads/{id}", put(storage::put_upload_chunk).delete(storage::cancel_upload))
        .route("/api/storage/uploads/{id}/finish", post(storage::finish_upload))
        .layer(DefaultBodyLimit::disable());

    let app = Router::new()
        .route("/health", get(health))
        // AI & analytics
        .route("/api/ai", get(get_ai_insights))
        .route("/api/ai/reorder", get(get_ai_reorder))
        .route("/api/ai/statistics", get(get_ai_statistics))
        .route("/api/ai/statistics/summary", get(get_ai_statistics_summary))
        .route("/api/ai/forecast", get(get_ai_forecast))
        .route("/api/ai/models", get(get_ai_models))
        .route("/api/ai/works", get(get_ai_works))
        // Melting Process
        .route("/api/melting", get(melting::list_melting).post(melting::create_melting))
        .route("/api/melting/suggestions", get(melting::melting_suggestions))
        .route("/api/melting/calc", post(melting::calc_melting))
        .route("/api/melting/{id}", get(melting::get_melting).patch(melting::update_melting).delete(melting::delete_melting))
        .route("/api/melting/{id}/add-fine", post(melting::add_melting_fine))
        // Storage (non-streaming routes keep default body limit)
        .route("/api/storage", get(storage::list_storage))
        .route("/api/storage/folders", post(storage::create_folder))
        .route("/api/storage/uploads", post(storage::start_upload))
        .route("/api/storage/{id}", get(storage::get_storage_item).patch(storage::update_storage_item).delete(storage::delete_storage_item))
        .route("/api/storage/{id}/file", get(storage::download_storage_file))
        .route("/api/storage/{id}/share", post(storage::share_storage_item))
        .route("/api/public/storage/{token}", get(storage::public_storage))
        .route("/api/public/storage/{token}/file", get(storage::public_storage_file))
        // Planner
        .route("/api/planner", get(planner::list_planners).post(planner::create_planner))
        .route("/api/planner/{id}", patch(planner::update_planner).delete(planner::delete_planner))
        .route("/api/planner/{id}/milestones/{mid}", post(planner::done_milestone))
        // Reminders
        .route("/api/reminders", get(reminders::list_reminders).post(reminders::create_reminder))
        .route("/api/reminders/{id}", patch(reminders::update_reminder).delete(reminders::delete_reminder))
        .route("/api/reminders/{id}/paid", post(reminders::pay_reminder))
        .route("/api/reminders/{id}/email", post(reminders::email_reminder))
        // Employees & Works
        .route("/api/records/employees", get(workforce::list_employees).post(workforce::create_employee))
        .route("/api/records/employees/{id}", get(workforce::get_employee).patch(workforce::update_employee).delete(workforce::delete_employee))
        .route("/api/records/employees/{id}/costs", put(workforce::save_employee_costs))
        .route("/api/records/works", get(workforce::list_works).post(workforce::create_work))
        .route("/api/records/works/{id}", get(workforce::get_work).patch(workforce::update_work).delete(workforce::delete_work))
        // Internal Go <-> Rust hooks
        .route("/internal/works/due", get(internal_works_due))
        .route("/internal/stats/evaluate", post(internal_evaluate))
        .route("/internal/stats/persist-insights", post(internal_persist_insights))
        .route("/internal/stats/persist-reorder", post(internal_persist_reorder))
        .route("/internal/stats/count", get(internal_count))
        .merge(upload_routes)
        .layer(CompressionLayer::new().gzip(true).quality(CompressionLevel::Fastest))
        .layer(middleware::from_fn_with_state(state.clone(), security_headers))
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(&cfg.addr).await?;
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            sig.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}
