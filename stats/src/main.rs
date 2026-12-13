mod algorithms;
mod auth;
mod book;
mod cache;
mod config;
mod docdb;
mod forecast;
mod handlers;
mod insights;
mod intel;
mod mcx;
mod models;
mod patterns;
mod stats;
mod summary;
mod workdue;

use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::http::header::{CACHE_CONTROL, CONTENT_SECURITY_POLICY, HeaderName, X_CONTENT_TYPE_OPTIONS, X_FRAME_OPTIONS};
use axum::http::{HeaderValue, Request};
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::{get, post};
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
        "starting annex_stats (axum) on {} (db={}, stats_db={})",
        cfg.addr,
        cfg.database,
        cfg.stats_database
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
        db,
        redis,
        auth,
        http,
        version_hdr,
    });

    let app = Router::new()
        .route("/health", get(health))
        .route("/api/ai", get(get_ai_insights))
        .route("/api/ai/reorder", get(get_ai_reorder))
        .route("/api/ai/statistics", get(get_ai_statistics))
        .route("/api/ai/statistics/summary", get(get_ai_statistics_summary))
        .route("/api/ai/forecast", get(get_ai_forecast))
        .route("/api/ai/models", get(get_ai_models))
        .route("/api/ai/works", get(get_ai_works))
        .route("/internal/works/due", get(internal_works_due))
        .route("/internal/stats/evaluate", post(internal_evaluate))
        .route("/internal/stats/persist-insights", post(internal_persist_insights))
        .route("/internal/stats/persist-reorder", post(internal_persist_reorder))
        .route("/internal/stats/count", get(internal_count))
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
