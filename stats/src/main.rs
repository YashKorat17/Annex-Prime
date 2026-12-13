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
use axum::http::{HeaderValue, Request};
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::{get, post};
use axum::Router;
use tower_http::compression::CompressionLayer;

use crate::auth::AuthState;
use crate::cache::RedisCache;
use crate::config::Config;
use crate::docdb::DocDb;
use crate::handlers::{
    get_ai_forecast, get_ai_insights, get_ai_models, get_ai_reorder, get_ai_statistics,
    get_ai_statistics_summary, get_ai_works, health, internal_count, internal_evaluate,
    internal_persist_insights, internal_persist_reorder, internal_works_due, AppState,
};

async fn security_headers(
    State(state): State<Arc<AppState>>,
    req: Request<axum::body::Body>,
    next: Next,
) -> Response {
    let mut resp = next.run(req).await;
    let headers = resp.headers_mut();
    headers.insert("X-Content-Type-Options", HeaderValue::from_static("nosniff"));
    headers.insert("X-Frame-Options", HeaderValue::from_static("DENY"));
    headers.insert("Referrer-Policy", HeaderValue::from_static("no-referrer"));
    headers.insert("Cache-Control", HeaderValue::from_static("no-store"));
    headers.insert(
        "Content-Security-Policy",
        HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'"),
    );
    headers.insert(
        "Cross-Origin-Resource-Policy",
        HeaderValue::from_static("same-site"),
    );
    if !state.version.is_empty() {
        if let Ok(hv) = HeaderValue::from_str(&state.version) {
            headers.insert("X-App-Version", hv);
        }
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
        .build()?;

    let state = Arc::new(AppState {
        db,
        redis,
        auth,
        http,
        version: cfg.version.clone(),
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
        .layer(CompressionLayer::new().gzip(true))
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
        if let Ok(mut sig) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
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
