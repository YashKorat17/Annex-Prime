use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use bson::{Bson, Document};
use futures::future::join_all;
use serde::Deserialize;

use crate::auth::{
    authenticate_actor, can_read, enforce_plan, enforce_rate_limit_named, fail_resp, load_company,
    require_read,
};
use crate::cache::SearchEntry;
use crate::docdb::{encode_str_key, successor};
use crate::handlers::AppState;
use crate::models::metal_from_bson;
use crate::ops::{bson_now_ms, ok_val};
use crate::records_ext::{gbool, gstr, load_name_maps, record_to_json};

pub const RECORD_KINDS: &[&str] = &[
    "customers",
    "products",
    "racks",
    "employees",
    "invoices",
    "estimates",
    "payments",
    "works",
    "expenses",
    "retail",
    "wages",
    "commodities",
];

// Keep staff search parity with Go: staff cannot see financial/payroll tabs (commodities stay visible).
const STAFF_HIDDEN: &[&str] = &["expenses", "employees", "wages"];

#[derive(Deserialize)]
pub struct SearchQuery {
    #[serde(default)]
    pub q: String,
    #[serde(default)]
    pub kind: String,
    pub limit: Option<usize>,
}

fn staff_hidden(kind: &str) -> bool {
    STAFF_HIDDEN.contains(&kind)
}

fn escape_rs_tag(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for ch in s.chars() {
        if matches!(
            ch,
            ',' | '.' | '<' | '>' | '{' | '}' | '[' | ']' | '"' | '\'' | ':' | ';' | '!'
                | '@' | '#' | '$' | '%' | '^' | '&' | '*' | '(' | ')' | '-' | '+' | '=' | '~'
                | '/' | '\\' | ' '
        ) {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

fn escape_rs_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if matches!(
            ch,
            ',' | '.' | '<' | '>' | '{' | '}' | '[' | ']' | '"' | '\'' | ':' | ';' | '!'
                | '@' | '#' | '$' | '%' | '^' | '&' | '*' | '(' | ')' | '-' | '+' | '=' | '~'
                | '/' | '\\'
        ) {
            out.push(' ');
        } else {
            out.push(ch);
        }
    }
    out
}

pub(crate) fn is_live_record(doc: &Document) -> bool {
    !gbool(doc, "is_delete") && !gbool(doc, "is_settle")
}

fn matches_literal(doc: &Document, needle_lower: &str) -> bool {
    if !is_live_record(doc) {
        return false;
    }
    for f in [
        "name", "bus_n", "cus_n", "code", "qr", "cat", "grp", "purity", "hsn", "email", "gstin",
        "uname", "method", "addr", "city", "type", "status", "date", "notes",
    ] {
        if let Ok(s) = doc.get_str(f) {
            if s.to_ascii_lowercase().contains(needle_lower) {
                return true;
            }
        }
    }
    if let Ok(c) = doc.get_str("c") {
        let metal = metal_from_bson(c);
        if !metal.is_empty() && metal.to_ascii_lowercase().contains(needle_lower) {
            return true;
        }
    }
    if let Ok(st_grp) = doc.get_document("st_grp") {
        if let Ok(name) = st_grp.get_str("name") {
            if name.to_ascii_lowercase().contains(needle_lower) {
                return true;
            }
        }
    }
    if let Ok(lines) = doc.get_array("lines") {
        for ld in lines.iter().filter_map(Bson::as_document) {
            for lf in ["desc", "rac_name", "pro_name"] {
                if let Ok(s) = ld.get_str(lf) {
                    if s.to_ascii_lowercase().contains(needle_lower) {
                        return true;
                    }
                }
            }
        }
    }
    if let Ok(ritems) = doc.get_array("r_items") {
        for rd in ritems.iter().filter_map(Bson::as_document) {
            if let Ok(s) = rd.get_str("pro_name") {
                if s.to_ascii_lowercase().contains(needle_lower) {
                    return true;
                }
            }
        }
    }
    if let Ok(phones) = doc.get_array("phones") {
        for p in phones.iter().filter_map(Bson::as_str) {
            if p.to_ascii_lowercase().contains(needle_lower) {
                return true;
            }
            let digits: String = p.chars().filter(char::is_ascii_digit).collect();
            if !digits.is_empty() && digits.contains(needle_lower) {
                return true;
            }
        }
    }
    false
}

/// GET /api/search?q=&kind=&limit=
pub async fn search_records(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<SearchQuery>,
) -> Response {
    let actor = match authenticate_actor(&headers, &state.db, &state.redis, &state.auth).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Err(r) = enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await {
        return r;
    }
    if let Err(r) = enforce_plan(&actor, "", &state.db, &state.redis, &state.auth).await {
        return r;
    }
    let tid = &actor.tenant_id;
    let q = query.q.trim();
    if q.is_empty() {
        return ok_val(StatusCode::OK, "Nothing searched", Vec::<serde_json::Value>::new());
    }
    let limit = query.limit.unwrap_or(15).clamp(1, 60);
    let kind_filter = query.kind.trim();
    if !kind_filter.is_empty() {
        if !RECORD_KINDS.contains(&kind_filter) {
            return fail_resp(404, "Unknown record kind");
        }
        if let Err(r) = require_read(&actor, kind_filter) {
            return r;
        }
        if actor.role == "staff" && staff_hidden(kind_filter) {
            return ok_val(StatusCode::OK, "No matches", Vec::<serde_json::Value>::new());
        }
    }

    let searched: Vec<&'static str> = if !kind_filter.is_empty() {
        vec![RECORD_KINDS.iter().copied().find(|k| *k == kind_filter).unwrap()]
    } else {
        RECORD_KINDS
            .iter()
            .copied()
            .filter(|k| can_read(&actor.role, k) && !(actor.role == "staff" && staff_hidden(k)))
            .collect()
    };

    let q_upper = q.to_ascii_uppercase();
    let q_lower = q.to_ascii_lowercase();
    let tid_key = encode_str_key(tid);
    let code_lo = encode_str_key(&q_upper);
    let qr_lo = encode_str_key(&q_lower);
    let qr_hi = successor(&qr_lo);

    // 1. Concurrent exact code / QR lookup in ScyllaDB indexes.
    let exact_futs = searched.iter().map(|&k| {
        let db = state.db.clone();
        let tid_k = tid_key.clone();
        let c_lo = code_lo.clone();
        let q_lo = qr_lo.clone();
        let q_hi = qr_hi.clone();
        async move {
            let (code_res, qr_res) = tokio::join!(
                db.query_idx_docs(
                    &db.main_ks,
                    k,
                    "tid_1_code_1",
                    tid_k.clone(),
                    Some(c_lo.clone()),
                    successor(&c_lo),
                    false,
                    false,
                    Some(5),
                ),
                db.query_idx_docs(
                    &db.main_ks,
                    k,
                    "tid_1_qr_1_is_delete_1",
                    tid_k,
                    Some(q_lo),
                    q_hi,
                    false,
                    false,
                    Some(5),
                )
            );
            (k, code_res, qr_res)
        }
    });

    let mut exact: Vec<(&'static str, Document)> = Vec::new();
    let mut seen_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
    for (k, code_res, qr_res) in join_all(exact_futs).await {
        if let Ok(rows) = code_res {
            for (d, _) in rows {
                if is_live_record(&d) && gstr(&d, "code").eq_ignore_ascii_case(q) {
                    let id = gstr(&d, "_id");
                    if seen_ids.insert(id) {
                        exact.push((k, d));
                    }
                }
            }
        }
        if let Ok(rows) = qr_res {
            for (d, _) in rows {
                if is_live_record(&d) && gstr(&d, "qr").eq_ignore_ascii_case(q) {
                    let id = gstr(&d, "_id");
                    if seen_ids.insert(id) {
                        exact.push((k, d));
                    }
                }
            }
        }
    }

    // 2. RediSearch full-text + prefix search across all allowed kinds.
    let mut similar: Vec<(&'static str, Document)> = Vec::new();
    let mut rs_ok = false;
    let terms: Vec<String> = escape_rs_text(&q_lower)
        .split_whitespace()
        .filter(|t| !t.is_empty())
        .map(|t| format!("({t}* | {t})"))
        .collect();
    if state.redis.enabled && !terms.is_empty() {
        let mut q_str = format!("@tid:{{{}}} {}", escape_rs_tag(tid), terms.join(" "));
        if searched.len() == 1 {
            q_str.push_str(&format!(" @kind:{{{}}}", escape_rs_tag(searched[0])));
        }
        if let Ok(pairs) = state.redis.ft_search_records(&q_str, limit.saturating_mul(2)).await {
            rs_ok = true;
            let mut by_kind: HashMap<&'static str, Vec<Vec<u8>>> = HashMap::new();
            let mut order: Vec<(&'static str, String)> = Vec::new();
            for (k_str, id) in pairs {
                let Some(&k_static) = searched.iter().find(|&&sk| sk == k_str) else {
                    continue;
                };
                if seen_ids.contains(&id) {
                    continue;
                }
                by_kind.entry(k_static).or_default().push(encode_str_key(&id));
                order.push((k_static, id));
            }
            let fetch_futs = by_kind.into_iter().map(|(k, id_keys)| {
                let db = state.db.clone();
                async move {
                    let res = db.batch_get_docs(&db.main_ks, k, &id_keys).await;
                    (k, res)
                }
            });
            let mut fetched: HashMap<String, Document> = HashMap::new();
            for (_k, res) in join_all(fetch_futs).await {
                if let Ok(rows) = res {
                    for (_, raw, _) in rows {
                        if let Ok(doc) = bson::from_slice::<Document>(&raw) {
                            if is_live_record(&doc) {
                                fetched.insert(gstr(&doc, "_id"), doc);
                            }
                        }
                    }
                }
            }
            for (k, id) in order {
                if similar.len() + exact.len() >= limit {
                    break;
                }
                if let Some(doc) = fetched.remove(&id) {
                    if seen_ids.insert(id) {
                        similar.push((k, doc));
                    }
                }
            }
        }
    }

    // 3. Fallback when RediSearch is unavailable/errored (not merely empty results): bounded concurrent tenant scan.
    if !rs_ok && exact.len() < limit {
        let fb_futs = searched.iter().map(|&k| {
            let db = state.db.clone();
            let tid = tid.clone();
            async move {
                let res = db.find_docs_by_tid(&db.main_ks, k, &tid).await;
                (k, res)
            }
        });
        if let Ok(batches) = tokio::time::timeout(Duration::from_millis(800), join_all(fb_futs)).await {
            'outer: for (k, res) in batches {
                let Ok(rows) = res else { continue };
                for (d, _) in rows {
                    if exact.len() + similar.len() >= limit {
                        break 'outer;
                    }
                    if matches_literal(&d, &q_lower) {
                        let id = gstr(&d, "_id");
                        if seen_ids.insert(id) {
                            similar.push((k, d));
                        }
                    }
                }
            }
        }
    }

    let _co = load_company(&state.db, &state.auth, tid).await;
    exact.extend(similar);
    exact.truncate(limit);
    let raw_docs: Vec<Document> = exact.iter().map(|(_, d)| d.clone()).collect();
    let names = load_name_maps(&state, tid, &raw_docs).await;
    let results: Vec<serde_json::Value> = exact
        .into_iter()
        .map(|(k, d)| record_to_json(k, &d, &names))
        .collect();
    ok_val(StatusCode::OK, "OK", results)
}

async fn run_search_sync_inner(state: &AppState, force: bool) {
    if !state.redis.enabled {
        return;
    }
    let mark = format!("annexprime:{}:search-sync-v1", state.redis.database());
    if !force && state.redis.exists(&mark).await {
        return;
    }
    state.redis.ensure_search_index().await;
    let stamp = bson_now_ms().timestamp_millis();
    let mut had_err = false;
    for &k in RECORD_KINDS {
        let batch = Arc::new(tokio::sync::Mutex::new(Vec::<SearchEntry>::with_capacity(256)));
        let batch_ref = batch.clone();
        let redis = state.redis.clone();
        let res = state
            .db
            .stream_col_docs_async(&state.db.main_ks, k, move |doc, _ver| {
                let batch_ref = batch_ref.clone();
                let redis = redis.clone();
                async move {
                    let tid = gstr(&doc, "tid");
                    let id_str = gstr(&doc, "_id");
                    if let Some(entry) = redis.build_search_entry(&tid, k, &id_str, &doc, stamp) {
                        let flush = {
                            let mut guard = batch_ref.lock().await;
                            guard.push(entry);
                            if guard.len() >= 256 {
                                Some(std::mem::take(&mut *guard))
                            } else {
                                None
                            }
                        };
                        if let Some(chunk) = flush {
                            redis.flush_search_entries(chunk).await;
                        }
                    }
                    Ok(())
                }
            })
            .await;
        if let Err(e) = res {
            tracing::warn!("search sync failed for {k}: {e:#}");
            had_err = true;
        }
        let rem = {
            let mut guard = batch.lock().await;
            std::mem::take(&mut *guard)
        };
        if !rem.is_empty() {
            state.redis.flush_search_entries(rem).await;
        }
    }
    if !had_err {
        let _ = state.redis.set_str_ex(&mark, "1", 86_400 * 30).await;
        tracing::info!("RediSearch full index sync completed");
    }
}

/// Spawns one startup RediSearch backfill if the sync marker is absent.
pub fn spawn_search_sync(state: Arc<AppState>) {
    if !state.redis.enabled {
        return;
    }
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(12)).await;
        run_search_sync_inner(&state, false).await;
    });
}

/// Triggers an unconditional background RediSearch rebuild (used after backup restore).
pub(crate) fn spawn_search_resync(state: Arc<AppState>) {
    if !state.redis.enabled {
        return;
    }
    tokio::spawn(async move {
        let mark = format!("annexprime:{}:search-sync-v1", state.redis.database());
        state.redis.del(&mark).await;
        run_search_sync_inner(&state, true).await;
    });
}
