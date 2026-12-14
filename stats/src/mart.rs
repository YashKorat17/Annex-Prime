use std::sync::Arc;

use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;

use crate::auth::{authenticate_actor, fail_resp};
use crate::handlers::AppState;

/// Disabled/migrating stub for AnnexMart endpoints.
pub async fn mart_disabled(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Response {
    if !state.cfg.annex_mart {
        return fail_resp(404, "AnnexMart is currently disabled");
    }
    if let Err(resp) = authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        return resp;
    }
    fail_resp(404, "AnnexMart is migrating to Rust")
}
