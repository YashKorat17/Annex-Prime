use std::cmp::Ordering;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use bson::Document;
use rustc_hash::{FxHashMap, FxHashSet};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::auth::{
    authenticate_actor, enforce_plan, enforce_rate_limit_named, fail_resp, require_read,
};
use crate::docdb::encode_str_key;
use crate::handlers::AppState;
use crate::records_ext::{gbool, gdt_ms, gstr, load_name_maps, record_to_json};

pub const RECORD_KINDS: &[&str] = &[
    "customers",
    "products",
    "racks",
    "invoices",
    "retail",
    "estimates",
    "orders",
    "payments",
    "expenses",
    "commodities",
    "employees",
    "works",
    "wages",
];

const STAFF_HIDDEN: &[&str] = &["expenses", "commodities", "employees", "wages"];

#[derive(Deserialize)]
pub struct SearchQuery {
    pub q: Option<String>,
    pub kind: Option<String>,
    pub limit: Option<i64>,
}

/// Escapes RediSearch TAG punctuation so tenant IDs, codes, and QR strings match literally.
fn escape_tag(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for ch in s.chars() {
        if matches!(
            ch,
            ',' | '.' | '<' | '>' | '{' | '}' | '[' | ']' | '"' | '\'' | ':' | ';' | '!' | '@'
                | '#' | '$' | '%' | '^' | '&' | '*' | '(' | ')' | '-' | '+' | '=' | '~' | '|'
                | '\\' | '/' | ' '
        ) {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

fn build_search_terms(text: &str) -> Vec<String> {
    let mut clauses = Vec::new();
    let mut seen = FxHashSet::default();
    for w in text
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
    {
        if !seen.insert(w.to_string()) {
            continue;
        }
        let n = w.chars().count();
        let clause = if n >= 7 {
            format!("({w}*|%%{w}%%)")
        } else if n >= 4 {
            format!("({w}*|%{w}%)")
        } else if n >= 2 {
            format!("{w}*")
        } else {
            w.to_string()
        };
        clauses.push(clause);
        if clauses.len() >= 12 {
            break;
        }
    }
    clauses
}

fn is_live(d: &Document) -> bool {
    !gbool(d, "is_delete") && !gbool(d, "is_settle")
}

fn matches_literal(d: &Document, q_lower: &str, digits: &str) -> bool {
    for f in [
        "name", "bus_n", "code", "qr", "cat", "grp", "purity", "hsn", "email", "gstin", "uname",
        "method", "addr", "city", "type", "status", "date", "notes",
    ] {
        if let Ok(s) = d.get_str(f) {
            if s.to_lowercase().contains(q_lower) {
                return true;
            }
        }
    }
    if let Ok(phones) = d.get_array("phones") {
        for p in phones.iter().filter_map(bson::Bson::as_str) {
            if p.to_lowercase().contains(q_lower) {
                return true;
            }
            if !digits.is_empty() {
                let pd: String = p.chars().filter(char::is_ascii_digit).collect();
                if pd.contains(digits) {
                    return true;
                }
            }
        }
    }
    false
}

/// GET /api/search?q=&kind=&limit=
/// Combines exact QR/code lookup (ScyllaDB index) with Redis 8.10 RediSearch BM25/fuzzy search
/// and a bounded ScyllaDB literal fallback.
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
    let limit = query.limit.unwrap_or(crate::records_ext::DEFAULT_LIST_LIMIT).clamp(1, 200) as usize;
    let q = query.q.unwrap_or_default().trim().to_string();
    let kind = query.kind.unwrap_or_default().trim().to_string();
    if q.is_empty() || q.len() > 100 {
        return fail_resp(400, "Enter a search of up to 100 characters");
    }
    if !kind.is_empty() && !RECORD_KINDS.contains(&kind.as_str()) {
        return fail_resp(404, "Unknown module");
    }
    if !kind.is_empty() {
        if let Err(r) = require_read(&actor, &kind) {
            return r;
        }
    }

    let tid = &actor.tenant_id;
    let searched: Vec<&'static str> = if !kind.is_empty() {
        RECORD_KINDS.iter().copied().filter(|&k| k == kind).collect()
    } else {
        RECORD_KINDS
            .iter()
            .copied()
            .filter(|&k| !(matches!(actor.role.as_str(), "staff" | "viewer") && STAFF_HIDDEN.contains(&k)))
            .collect()
    };

    // Build RediSearch query with strict tenant TAG isolation.
    let q_lower = q.to_lowercase();
    let digits: String = q.chars().filter(char::is_ascii_digit).collect();
    let terms = build_search_terms(&q);
    let mut rs_filter = format!("@tid:{{{}}}", escape_tag(tid));
    if !kind.is_empty() {
        rs_filter.push_str(&format!(" @kind:{{{}}}", escape_tag(&kind)));
    }
    let mut match_parts = Vec::new();
    if !q_lower.is_empty() && !q_lower.contains(char::is_whitespace) {
        let esc = escape_tag(&q_lower);
        match_parts.push(format!("@code:{{{esc}}}"));
        match_parts.push(format!("@qr:{{{esc}}}"));
    }
    if !terms.is_empty() {
        let joined = terms.join("|");
        match_parts.push(format!("@name:({joined})"));
        match_parts.push(format!("@txt:({joined})"));
    }
    let rs_query = if match_parts.is_empty() {
        String::new()
    } else {
        format!("{rs_filter} ({})", match_parts.join(" | "))
    };

    // 1. Exact QR/code lookup on ScyllaDB unique/index tables.
    let mut exact: Vec<(String, Document)> = Vec::new();
    let q_key = encode_str_key(&q);
    for &k in &searched {
        if let Ok(Some((d, _))) = state
            .db
            .find_one_unique(&state.db.main_ks, k, "tid_1_code_1", &{
                let mut uk = encode_str_key(tid);
                uk.extend_from_slice(&q_key);
                uk
            })
            .await
        {
            if is_live(&d) {
                exact.push((k.to_string(), d));
            }
        }
        if matches!(k, "products" | "racks") {
            let qr_hits = state
                .db
                .query_idx_docs(
                    &state.db.main_ks,
                    k,
                    "tid_1_qr_1_is_delete_1",
                    encode_str_key(tid),
                    Some(q_key.clone()),
                    None,
                    false,
                    false,
                    Some(5),
                )
                .await
                .unwrap_or_default();
            for (d, _) in qr_hits {
                if gstr(&d, "qr") == q && is_live(&d) {
                    exact.push((k.to_string(), d));
                }
            }
        }
    }

    // 2. Redis 8.10 RediSearch query.
    let mut engine = "redis";
    let mut similar: Vec<(String, Document)> = Vec::new();
    let mut rs_ok = false;
    let mut rank_map: FxHashMap<String, usize> = FxHashMap::default();
    if !rs_query.is_empty() {
        match state.redis.ft_search_records(&rs_query, limit.max(30)).await {
            Ok(hits) => {
                rs_ok = true;
                let mut by_kind: FxHashMap<String, Vec<Vec<u8>>> = FxHashMap::default();
                for (idx, (id, hkind)) in hits.into_iter().enumerate() {
                    if !searched.contains(&hkind.as_str()) {
                        continue;
                    }
                    rank_map.insert(id.clone(), idx + 1);
                    by_kind.entry(hkind).or_default().push(encode_str_key(&id));
                }
                for (k, id_keys) in by_kind {
                    let rows = state
                        .db
                        .batch_get_docs(&state.db.main_ks, &k, &id_keys)
                        .await
                        .unwrap_or_default();
                    for (_, raw, _) in rows {
                        if let Ok(d) = bson::from_slice::<Document>(&raw) {
                            if gstr(&d, "tid") == *tid && is_live(&d) {
                                similar.push((k.clone(), d));
                            }
                        }
                    }
                }
                similar.sort_by_key(|(_, d)| rank_map.get(&gstr(d, "_id")).copied().unwrap_or(usize::MAX));
            }
            Err(_) => {
                engine = "scylladb";
            }
        }
    }

    // 3. ScyllaDB literal fallback when RediSearch is unavailable or returns fewer matches than limit.
    let mut literal: Vec<(String, Document)> = Vec::new();
    if !rs_ok || exact.len() + similar.len() < limit {
        for &k in &searched {
            let rows = state
                .db
                .find_docs_by_tid(&state.db.main_ks, k, tid)
                .await
                .unwrap_or_default();
            for (d, _) in rows {
                if is_live(&d) && matches_literal(&d, &q_lower, &digits) {
                    literal.push((k.to_string(), d));
                }
            }
        }
        literal.sort_by(|(_, a), (_, b)| {
            let score = |d: &Document| {
                let nm = gstr(d, "name").to_lowercase();
                if nm.starts_with(&q_lower) {
                    0
                } else if nm.contains(&q_lower) {
                    1
                } else {
                    2
                }
            };
            score(a)
                .cmp(&score(b))
                .then_with(|| match (gdt_ms(b, "c_at"), gdt_ms(a, "c_at")) {
                    (x, y) => x.cmp(&y),
                })
                .then_with(|| Ordering::Equal)
        });
    }

    // Deduplicate in exact -> Redis rank -> literal order.
    let mut seen = FxHashSet::default();
    let mut merged: Vec<(String, Document)> = Vec::with_capacity(limit);
    for pair in exact.into_iter().chain(similar).chain(literal) {
        let id = gstr(&pair.1, "_id");
        if id.is_empty() || !seen.insert(id) {
            continue;
        }
        merged.push(pair);
        if merged.len() >= limit {
            break;
        }
    }

    // Hydrate party/product/rack names per tenant.
    let mut grouped: FxHashMap<String, Vec<Document>> = FxHashMap::default();
    for (k, d) in &merged {
        grouped.entry(k.clone()).or_default().push(d.clone());
    }
    let all_docs: Vec<Document> = merged.iter().map(|(_, d)| d.clone()).collect();
    let names = load_name_maps(&state, tid, &all_docs).await;
    let data: Vec<Value> = merged
        .into_iter()
        .map(|(k, d)| {
            let mut v = record_to_json(&k, &d, &names);
            if let Some(obj) = v.as_object_mut() {
                obj.entry("kind".to_string()).or_insert_with(|| Value::String(k));
            }
            v
        })
        .collect();

    (
        StatusCode::OK,
        Json(json!({
            "message": format!("{} matches", data.len()),
            "data": data,
            "engine": engine,
        })),
    )
        .into_response()
}

/// Ensures the RediSearch index exists and performs a startup sync of all live records.
pub fn spawn_search_sync(state: Arc<AppState>) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(2)).await;
        state.redis.ensure_search_index().await;
        let mut synced = 0usize;
        for &kind in RECORD_KINDS {
            match state.db.scan_col_docs(&state.db.main_ks, kind).await {
                Ok(rows) => {
                    for (doc, _) in rows {
                        let id = gstr(&doc, "_id");
                        let tid = gstr(&doc, "tid");
                        if id.len() != 36 || tid.is_empty() {
                            continue;
                        }
                        if !is_live(&doc) {
                            state.redis.remove_record_search(&id).await;
                        } else {
                            state.redis.index_record_search(&tid, kind, &id, &doc);
                            synced += 1;
                        }
                    }
                }
                Err(e) => {
                    tracing::warn!("search sync {kind}: {e}");
                }
            }
        }
        tracing::info!("search: synced {synced} live records to Redis 8.10 RediSearch");
    });
}
