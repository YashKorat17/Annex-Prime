use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::Json;
use futures::stream::StreamExt;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth::{authenticate_actor, enforce_csrf, enforce_plan, enforce_rate_limit_named, fail_resp};
use crate::general::handlers::AppState;
use crate::ops::{ok_val, MAX_WEIGHT};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanPayload {
    #[serde(default)] pub product_id: String,
    #[serde(default)] pub rack_id: String,
    #[serde(default)] pub touch_bps: i64,
    #[serde(default, skip_serializing_if = "is_zero")] pub gross_mg: i64,
    #[serde(default, skip_serializing_if = "is_zero")] pub bag_mg: i64,
    #[serde(default, skip_serializing_if = "is_zero")] pub weight_mg: i64,
    #[serde(default, skip_serializing_if = "is_zero")] pub pieces: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")] pub tag: String,
    #[serde(default, skip_serializing_if = "String::is_empty")] pub range_id: String,
    #[serde(default)] pub by: String,
    #[serde(default)] pub device: String,
    #[serde(default)] pub bye: bool,
    /// end: the page that shows the pairing code closed, so its link ends for good.
    #[serde(default, skip_serializing)] pub end: bool,
}

/// ENDED_SECS is how long an ended link is remembered, so a phone still paired to it is told; a channel is a random ID
/// of one page, used by no other.
const ENDED_SECS: u64 = 24 * 3600;

#[inline]
fn is_zero(v: &i64) -> bool { *v == 0 }

#[inline]
fn valid_label_tag(tag: &str) -> bool {
    let b = tag.as_bytes();
    (1..=32).contains(&b.len())
        && b.iter().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
}

fn scan_channel_key(tid: &str, channel: &str) -> Result<String, Response> {
    if Uuid::parse_str(channel).is_err() {
        return Err(fail_resp(400, "This pairing code is not valid. Scan the code on the page again."));
    }
    Ok(format!("annexprime:scan:{tid}:{channel}"))
}

/// GET /api/scan/{channel}/events — SSE stream receiving scans published by a paired phone.
pub async fn scan_events(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(channel): Path<String>,
) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await {
        return r;
    }
    if let Err(r) = enforce_plan(&actor, "scanner", &state.db, &state.redis, &state.auth).await {
        return r;
    }
    let key = match scan_channel_key(&actor.tenant_id, &channel) {
        Ok(k) => k,
        Err(r) => return r,
    };
    let mut pubsub = match state.redis.pubsub().await {
        Ok(ps) => ps,
        Err(_) => return fail_resp(503, "Scanning is unavailable; check that Redis is running"),
    };
    if pubsub.subscribe(&key).await.is_err() {
        return fail_resp(503, "Scanning is unavailable; check that Redis is running");
    }

    let stream = futures::stream::once(async {
        Ok::<Event, Infallible>(Event::default().comment("connected"))
    })
    .chain(pubsub.into_on_message().filter_map(|msg| async move {
        let payload = msg.get_payload::<String>().ok()?;
        Some(Ok::<Event, Infallible>(Event::default().data(payload)))
    }));

    let mut resp = Sse::new(stream)
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)).text("ping"))
        .into_response();
    resp.headers_mut().insert(
        axum::http::header::HeaderName::from_static("x-accel-buffering"),
        axum::http::HeaderValue::from_static("no"),
    );
    resp
}

/// POST /api/scan/{channel} — publishes one scanned product or rack payload to the paired browser tab. {end: true} from
/// that tab, as it closes, ends the link: a phone's next call answers 410 and the phone lets go of it.
pub async fn send_scan(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(channel): Path<String>,
    Json(mut body): Json<ScanPayload>,
) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_csrf(&Method::POST, &headers, &actor) {
        return r;
    }
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await {
        return r;
    }
    if let Err(r) = enforce_plan(&actor, "scanner", &state.db, &state.redis, &state.auth).await {
        return r;
    }
    let key = match scan_channel_key(&actor.tenant_id, &channel) {
        Ok(k) => k,
        Err(r) => return r,
    };
    let ended = format!("{key}:ended");
    if body.end {
        return match state.redis.set_str_ex(&ended, "1", ENDED_SECS).await {
            Ok(()) => ok_val(StatusCode::OK, "The link ended", serde_json::Value::Null),
            Err(_) => fail_resp(503, "Scanning is unavailable; check that Redis is running"),
        };
    }
    if state.redis.exists(&ended).await {
        return fail_resp(410, "The paired page is closed, so the link ended. Scan the pairing code on the page again.");
    }
    let invalid = (body.product_id.is_empty() && body.rack_id.is_empty() && body.device.is_empty())
        || body.product_id.len() > 64
        || body.rack_id.len() > 64
        || body.device.len() > 64
        || body.range_id.len() > 64
        || !(0..=10_000).contains(&body.touch_bps)
        || !(0..=MAX_WEIGHT).contains(&body.gross_mg)
        || !(0..=MAX_WEIGHT).contains(&body.bag_mg)
        || !(0..=MAX_WEIGHT).contains(&body.weight_mg)
        || !(0..=1_000_000).contains(&body.pieces)
        || (!body.tag.is_empty() && !valid_label_tag(&body.tag));
    if invalid {
        return fail_resp(400, "Scan a product or a rack");
    }
    body.by = actor.name;
    let payload = match serde_json::to_string(&body) {
        Ok(p) => p,
        Err(_) => return fail_resp(400, "Invalid scan payload"),
    };
    match state.redis.publish_raw(&key, &payload).await {
        Ok(0) => fail_resp(404, "The paired page is closed. Scan the pairing code on the page again."),
        Ok(_) => ok_val(StatusCode::OK, "Sent", serde_json::Value::Null),
        Err(_) => fail_resp(503, "Scanning is unavailable; check that Redis is running"),
    }
}
