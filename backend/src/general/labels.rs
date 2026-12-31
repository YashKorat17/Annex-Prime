use std::sync::{Arc, LazyLock};

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::Response;
use axum::Json;
use bson::{doc, Bson, DateTime as BsonDateTime, Document};
use dashmap::DashMap;
use futures::stream::{self, StreamExt};
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::auth::{
    authenticate_actor, enforce_csrf, enforce_plan, enforce_rate_limit_named, fail_resp,
    require_read, require_write, AuthedActor,
};
use crate::docdb::{encode_str_key, successor};
use crate::general::handlers::AppState;
use crate::ops::{bson_now_ms, new_uuid, ok_val, AppErr, MAX_WEIGHT};
use crate::general::util::dt_rfc;
use crate::general::records::{clean_range_size, label_tag};

const MAX_WEIGHT_RANGES: usize = 50;
/// MAX_PRODUCT_LABELS is how many labels a product keeps at once: a product's or a batch's labels are read whole.
const MAX_PRODUCT_LABELS: i64 = 10_000;
/// MAX_BILL_LABELS is how many labels one bill sells.
pub const MAX_BILL_LABELS: usize = 1000;

#[inline]
pub fn clean_range_type(raw: &str) -> &'static str {
    match raw.trim() {
        "size_to_weights" => "size_to_weights",
        "weight_to_sizes" => "weight_to_sizes",
        _ => "",
    }
}

fn clean_range_sizes(items: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = Vec::new();
    for raw in items {
        let s = clean_range_size(raw);
        if s.is_empty() {
            continue;
        }
        let low = s.to_ascii_lowercase();
        if seen.contains(&low) {
            continue;
        }
        seen.push(low);
        out.push(s);
        if out.len() >= 50 {
            break;
        }
    }
    out
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WeightRangeInput {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub min_mg: i64,
    #[serde(default)]
    pub max_mg: i64,
    #[serde(default)]
    pub size: String,
    #[serde(default)]
    pub sizes: Vec<String>,
}

#[derive(Clone, Debug)]
struct WeightRangeRec {
    id: String,
    name: String,
    min_mg: i64,
    max_mg: i64,
    size: String,
    sizes: Vec<String>,
}

fn gi64(d: &Document, k: &str) -> i64 {
    d.get_i64(k)
        .or_else(|_| d.get_i32(k).map(i64::from))
        .unwrap_or(0)
}

fn read_product_ranges(prod: &Document) -> (String, Vec<WeightRangeRec>) {
    let rt = clean_range_type(prod.get_str("rng_t").unwrap_or("")).to_string();
    let ranges = prod
        .get_array("w_rng")
        .ok()
        .map(|arr| {
            arr.iter()
                .filter_map(Bson::as_document)
                .map(|r| WeightRangeRec {
                    id: r.get_str("id").unwrap_or_default().to_string(),
                    name: r.get_str("name").unwrap_or_default().to_string(),
                    min_mg: gi64(r, "min_wt"),
                    max_mg: gi64(r, "max_wt"),
                    size: r.get_str("size").unwrap_or_default().to_string(),
                    sizes: r
                        .get_array("sizes")
                        .ok()
                        .map(|a| a.iter().filter_map(Bson::as_str).map(String::from).collect())
                        .unwrap_or_default(),
                })
                .collect()
        })
        .unwrap_or_default();
    (rt, ranges)
}

fn range_to_bson(r: &WeightRangeRec) -> Document {
    let mut d = doc! { "id": &r.id };
    if !r.name.is_empty() { d.insert("name", &r.name); }
    if r.min_mg != 0 { d.insert("min_wt", r.min_mg); }
    if r.max_mg != 0 { d.insert("max_wt", r.max_mg); }
    if !r.size.is_empty() { d.insert("size", &r.size); }
    if !r.sizes.is_empty() { d.insert("sizes", &r.sizes); }
    d
}

fn range_to_json(r: &WeightRangeRec) -> Value {
    let mut m = serde_json::Map::new();
    m.insert("id".into(), json!(r.id));
    if !r.name.is_empty() { m.insert("name".into(), json!(r.name)); }
    m.insert("minMg".into(), json!(r.min_mg));
    m.insert("maxMg".into(), json!(r.max_mg));
    if !r.size.is_empty() { m.insert("size".into(), json!(r.size)); }
    if !r.sizes.is_empty() { m.insert("sizes".into(), json!(r.sizes)); }
    Value::Object(m)
}

pub fn clean_weight_ranges(items: &[WeightRangeInput]) -> Result<Vec<Document>, String> {
    if items.len() > MAX_WEIGHT_RANGES {
        return Err("A product can have up to 50 weight ranges".into());
    }
    let mut out = Vec::with_capacity(items.len());
    for r in items {
        let name = r.name.trim().to_string();
        if name.chars().count() > 80 {
            return Err("Name a weight range in up to 80 characters".into());
        }
        if !(0..=MAX_WEIGHT).contains(&r.min_mg) || !(0..=MAX_WEIGHT).contains(&r.max_mg) {
            return Err("Weight range is outside the supported range".into());
        }
        if r.max_mg > 0 && r.max_mg < r.min_mg {
            return Err("Weight range maximum must be at least its minimum".into());
        }
        let size = clean_range_size(&r.size);
        let sizes = clean_range_sizes(&r.sizes);
        if name.is_empty() && r.min_mg == 0 && r.max_mg == 0 && size.is_empty() && sizes.is_empty() {
            continue;
        }
        let id = if r.id.trim().is_empty() { new_uuid() } else { r.id.trim().to_string() };
        out.push(range_to_bson(&WeightRangeRec {
            id,
            name,
            min_mg: r.min_mg,
            max_mg: r.max_mg,
            size,
            sizes,
        }));
    }
    Ok(out)
}

#[inline]
fn weight_fits(r: &WeightRangeRec, net_mg: i64) -> bool {
    net_mg >= r.min_mg && (r.max_mg == 0 || net_mg <= r.max_mg)
}

fn match_weight_range(rt: &str, ranges: &[WeightRangeRec], net_mg: i64, size: &str) -> String {
    if ranges.is_empty() {
        return String::new();
    }
    let size_norm = size.trim().to_ascii_lowercase();
    if rt == "size_to_weights" {
        if !size_norm.is_empty() {
            for r in ranges {
                if r.size.trim().eq_ignore_ascii_case(&size_norm) && weight_fits(r, net_mg) {
                    return r.id.clone();
                }
            }
            for r in ranges {
                if r.size.trim().is_empty() && weight_fits(r, net_mg) {
                    return r.id.clone();
                }
            }
            return String::new();
        }
        for r in ranges {
            if r.size.trim().is_empty() && weight_fits(r, net_mg) {
                return r.id.clone();
            }
        }
        let matches: Vec<&str> = ranges
            .iter()
            .filter(|r| weight_fits(r, net_mg))
            .map(|r| r.id.as_str())
            .collect();
        return if matches.len() == 1 { matches[0].to_string() } else { String::new() };
    }
    if !size_norm.is_empty() {
        for r in ranges {
            if !weight_fits(r, net_mg) {
                continue;
            }
            if r.sizes.iter().any(|s| s.trim().eq_ignore_ascii_case(&size_norm)) {
                return r.id.clone();
            }
        }
    }
    for r in ranges {
        if weight_fits(r, net_mg) && r.sizes.is_empty() {
            return r.id.clone();
        }
    }
    for r in ranges {
        if weight_fits(r, net_mg) {
            return r.id.clone();
        }
    }
    String::new()
}

fn label_to_json(d: &Document, range_id: &str) -> Value {
    let mut m = serde_json::Map::new();
    m.insert("id".into(), json!(d.get_str("_id").unwrap_or_default()));
    m.insert("productId".into(), json!(d.get_str("pro_id").unwrap_or_default()));
    let rac = d.get_str("rac_id").unwrap_or_default();
    if !rac.is_empty() { m.insert("rackId".into(), json!(rac)); }
    let bat = d.get_str("bat_id").unwrap_or_default();
    if !bat.is_empty() { m.insert("batchId".into(), json!(bat)); }
    m.insert("tag".into(), json!(d.get_str("tag").unwrap_or_default()));
    if !range_id.is_empty() { m.insert("rangeId".into(), json!(range_id)); }
    let touch = gi64(d, "touch");
    if touch != 0 { m.insert("touchBps".into(), json!(touch)); }
    let gross = gi64(d, "gross");
    if gross != 0 { m.insert("grossMg".into(), json!(gross)); }
    let bag = gi64(d, "bag");
    if bag != 0 { m.insert("bagMg".into(), json!(bag)); }
    m.insert("netMg".into(), json!(gi64(d, "net")));
    let size = d.get_str("size").unwrap_or_default();
    if !size.is_empty() { m.insert("size".into(), json!(size)); }
    let by = d.get_str("by").unwrap_or_default();
    if !by.is_empty() { m.insert("by".into(), json!(by)); }
    m.insert("createdAt".into(), json!(dt_rfc(d, "c_at")));
    Value::Object(m)
}

fn batch_to_json(d: &Document) -> Value {
    let mut m = serde_json::Map::new();
    m.insert("id".into(), json!(d.get_str("_id").unwrap_or_default()));
    m.insert("productId".into(), json!(d.get_str("pro_id").unwrap_or_default()));
    m.insert("touchBps".into(), json!(gi64(d, "touch")));
    m.insert("name".into(), json!(d.get_str("name").unwrap_or_default()));
    let rac = d.get_str("rac_id").unwrap_or_default();
    if !rac.is_empty() { m.insert("rackId".into(), json!(rac)); }
    let rac_nm = d.get_str("rac_nm").unwrap_or_default();
    if !rac_nm.is_empty() { m.insert("rackName".into(), json!(rac_nm)); }
    if d.get_bool("unfin").unwrap_or(false) { m.insert("notFinished".into(), json!(true)); }
    m.insert("labelCount".into(), json!(gi64(d, "cnt")));
    m.insert("totalNetMg".into(), json!(gi64(d, "net")));
    let by = d.get_str("by").unwrap_or_default();
    if !by.is_empty() { m.insert("by".into(), json!(by)); }
    m.insert("createdAt".into(), json!(dt_rfc(d, "c_at")));
    Value::Object(m)
}

#[derive(Clone, Copy, Default)]
pub struct BatchDelta {
    pub pieces: i64,
    pub net_mg: i64,
}

async fn get_live_doc(state: &AppState, tid: &str, col: &str, id: &str) -> Result<Option<Document>, AppErr> {
    let Some((d, _)) = state.db.get_doc(&state.db.main_db, col, id).await? else {
        return Ok(None);
    };
    if d.get_str("tid").ok() != Some(tid)
        || d.get_bool("is_delete").unwrap_or(false)
        || d.get_bool("is_settle").unwrap_or(false)
    {
        return Ok(None);
    }
    Ok(Some(d))
}

async fn find_labels_by_tags(state: &AppState, tid: &str, tags: &[String]) -> FxHashMap<String, Document> {
    let mut out = FxHashMap::default();
    if tags.is_empty() {
        return out;
    }
    let futs = stream::iter(tags.iter().cloned())
        .map(|tag| async move {
            let mut uk = encode_str_key(tid);
            uk.extend_from_slice(&encode_str_key(&tag));
            if let Ok(Some((d, _))) = state.db.find_one_unique(&state.db.main_db, "product_labels", "tid_1_tag_1", &uk).await {
                if d.get_str("tid").ok() == Some(tid) {
                    return Some((tag, d));
                }
            }
            None
        })
        .buffer_unordered(24)
        .collect::<Vec<_>>()
        .await;
    for item in futs.into_iter().flatten() {
        out.insert(item.0, item.1);
    }
    out
}

/// room_for refuses labels past what a product keeps (see MAX_PRODUCT_LABELS). It answers with the company's turn to add
/// labels, which the caller holds until they are saved: requests sent at the same moment would otherwise all count the
/// same labels and find the same room, 500 labels each.
async fn room_for(tid: &str, pid: &str, more: usize) -> Result<tokio::sync::OwnedMutexGuard<()>, AppErr> {
    static ADDING: LazyLock<DashMap<String, Arc<tokio::sync::Mutex<()>>>> = LazyLock::new(DashMap::new);
    let turn = ADDING.entry(tid.to_string()).or_default().value().clone();
    let turn = turn.lock_owned().await;
    let Some(a) = crate::general::live::app() else { return Ok(turn) };
    let have = crate::general::store::col(&a, "product_labels").count_limit(doc! {"tid": tid, "pro_id": pid}, MAX_PRODUCT_LABELS).await.map_err(|e| AppErr::Internal(e.into()))?;
    if have + more as i64 > MAX_PRODUCT_LABELS {
        return Err(AppErr::Biz(format!("A product keeps up to {MAX_PRODUCT_LABELS} labels; sell or remove some of them first")));
    }
    Ok(turn)
}

/// note writes a change of labels, batches or weight ranges to the activity log.
fn note(state: &AppState, actor: &AuthedActor, action: &str, id: &str, what: &str, method: &str, path: &str) {
    crate::ops::spawn_audit(&state.db, actor, action, "products", id, what, method, path, None::<&Value>, None::<&Value>);
}

async fn adjust_batch_totals(state: &AppState, tid: &str, deltas: FxHashMap<String, BatchDelta>) {
    if deltas.is_empty() {
        return;
    }
    let futs = stream::iter(deltas)
        .map(|(bid, delta)| async move {
            if bid.is_empty() {
                return;
            }
            let Some((cur, _)) = state.db.get_doc(&state.db.main_db, "label_batches", &bid).await.ok().flatten() else {
                return;
            };
            if cur.get_str("tid").ok() != Some(tid) {
                return;
            }
            let (cnt, net) = if !cur.get_bool("sync").unwrap_or(false) {
                let mut p = encode_str_key(tid);
                p.extend_from_slice(&encode_str_key(&bid));
                let c_lo = encode_str_key(&bid);
                let c_hi = successor(&c_lo);
                let rows = state
                    .db
                    .query_idx_docs(&state.db.main_db, "product_labels", "tid_1_bat_id_1_c_at_1", encode_str_key(tid), Some(c_lo), c_hi, false, false, None)
                    .await
                    .unwrap_or_default();
                let total_net: i64 = rows.iter().map(|(r, _)| gi64(r, "net")).sum();
                (rows.len() as i64, total_net)
            } else {
                ((gi64(&cur, "cnt") + delta.pieces).max(0), (gi64(&cur, "net") + delta.net_mg).max(0))
            };
            let _ = state
                .db
                .update_doc_with(&state.db.main_db, "label_batches", &bid, |old| {
                    if old.get_str("tid").ok() != Some(tid) {
                        return Ok(None);
                    }
                    let mut n = old.clone();
                    n.insert("cnt", cnt);
                    n.insert("net", net);
                    n.insert("sync", true);
                    Ok(Some((n, ())))
                })
                .await;
        })
        .buffer_unordered(8)
        .collect::<Vec<_>>()
        .await;
    let _ = futs;
}

/// Removes scanned or range-selected product labels when an invoice is issued.
pub async fn consume_product_labels(state: &AppState, tid: &str, lines: &[Document]) {
    // Each label with the product its line sells: a label of another product stays where it is.
    let mut sold: FxHashMap<String, String> = FxHashMap::default();
    for l in lines {
        let pid = l.get_str("pro_id").unwrap_or_default();
        let many = l.get_array("tags").map(Vec::as_slice).unwrap_or_default();
        for t in l.get_str("tag").ok().into_iter().chain(many.iter().filter_map(Bson::as_str)) {
            let up = t.trim().to_ascii_uppercase();
            if !up.is_empty() {
                sold.entry(up).or_insert_with(|| pid.to_string());
            }
        }
    }
    let tags: Vec<String> = sold.keys().cloned().collect();
    let mut deltas: FxHashMap<String, BatchDelta> = FxHashMap::default();
    if !tags.is_empty() {
        let found = find_labels_by_tags(state, tid, &tags).await;
        let to_del: Vec<(String, String, i64)> = found
            .into_iter()
            .filter(|(tag, d)| sold.get(tag).is_some_and(|p| d.get_str("pro_id").ok() == Some(p.as_str())))
            .map(|(_, d)| (d.get_str("_id").unwrap_or_default().to_string(), d.get_str("bat_id").unwrap_or_default().to_string(), gi64(&d, "net")))
            .collect();
        for (_, bat, net) in &to_del {
            if !bat.is_empty() {
                let e = deltas.entry(bat.clone()).or_default();
                e.pieces -= 1;
                e.net_mg -= *net;
            }
        }
        let ids: Vec<String> = to_del.into_iter().map(|(id, _, _)| id).collect();
        stream::iter(ids)
            .for_each_concurrent(16, |id| async move {
                let _ = state.db.delete_doc(&state.db.main_db, "product_labels", &id).await;
            })
            .await;
    }

    for l in lines {
        let rm_cnt = gi64(l, "rng_rm");
        let pid = l.get_str("pro_id").unwrap_or("");
        if rm_cnt <= 0 || pid.is_empty() {
            continue;
        }
        let c_lo = encode_str_key(pid);
        let c_hi = successor(&c_lo);
        let rows = state
            .db
            .query_idx_docs(&state.db.main_db, "product_labels", "tid_1_pro_id_1_c_at_-1", encode_str_key(tid), Some(c_lo), c_hi, false, true, Some(500))
            .await
            .unwrap_or_default();
        let rid = l.get_str("rng_id").unwrap_or("");
        let mut candidates: Vec<Document> = if !rid.is_empty() && rid != "_all" {
            let Some(prod) = get_live_doc(state, tid, "products", pid).await.ok().flatten() else {
                continue;
            };
            let (rt, ranges) = read_product_ranges(&prod);
            rows.into_iter()
                .map(|(d, _)| d)
                .filter(|item| {
                    let matched = match_weight_range(&rt, &ranges, gi64(item, "net"), item.get_str("size").unwrap_or(""));
                    if rid == "_other" { matched.is_empty() } else { matched == rid }
                })
                .collect()
        } else {
            rows.into_iter().map(|(d, _)| d).collect()
        };
        if candidates.is_empty() {
            continue;
        }
        let net_target = gi64(l, "net");
        if net_target > 0 {
            candidates.sort_by_key(|item| (gi64(item, "net") - net_target).abs());
        }
        let take = (rm_cnt as usize).min(candidates.len());
        let mut ids = Vec::with_capacity(take);
        for item in candidates.into_iter().take(take) {
            let bat = item.get_str("bat_id").unwrap_or_default().to_string();
            if !bat.is_empty() {
                let e = deltas.entry(bat).or_default();
                e.pieces -= 1;
                e.net_mg -= gi64(&item, "net");
            }
            ids.push(item.get_str("_id").unwrap_or_default().to_string());
        }
        stream::iter(ids)
            .for_each_concurrent(16, |id| async move {
                let _ = state.db.delete_doc(&state.db.main_db, "product_labels", &id).await;
            })
            .await;
    }
    adjust_batch_totals(state, tid, deltas).await;
}

async fn auth_labels(state: &AppState, method: &Method, headers: &HeaderMap, write: bool) -> Result<AuthedActor, Response> {
    let actor = authenticate_actor(headers, &state.db, &state.redis, &state.auth).await?;
    enforce_csrf(method, headers, &actor)?;
    enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await?;
    enforce_plan(&actor, "", &state.db, &state.redis, &state.auth).await?;
    if write {
        require_write(&actor, "products")?;
    } else {
        require_read(&actor, "products")?;
    }
    Ok(actor)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LabelListQuery {
    pub product_id: Option<String>,
    pub range_id: Option<String>,
    pub tag: Option<String>,
    pub limit: Option<i64>,
}

/// GET /api/labels?productId=&rangeId=&tag=&limit=
pub async fn list_product_labels(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<LabelListQuery>,
) -> Response {
    let actor = match auth_labels(&state, &Method::GET, &headers, false).await { Ok(a) => a, Err(r) => return r };
    // A product keeps up to MAX_PRODUCT_LABELS labels, and these read all of one or of a batch: heavy reads, few at a time.
    let _seat = match crate::general::guard::old_seat().await { Ok(s) => s, Err(r) => return r };
    let pid = q.product_id.as_deref().unwrap_or("").trim().to_string();
    let tag = q.tag.as_deref().unwrap_or("").trim().to_ascii_uppercase();
    if pid.is_empty() && tag.is_empty() {
        return fail_resp(400, "Choose a product");
    }
    let rid = q.range_id.as_deref().unwrap_or("").trim().to_string();
    let limit = q.limit.filter(|&n| n > 0 && n <= 5000).unwrap_or(2000) as usize;
    let tid = &actor.tenant_id;

    let (docs_res, prod_res) = if !tag.is_empty() {
        let mut uk = encode_str_key(tid);
        uk.extend_from_slice(&encode_str_key(&tag));
        let found = state.db.find_one_unique(&state.db.main_db, "product_labels", "tid_1_tag_1", &uk).await;
        let prod = if !pid.is_empty() { get_live_doc(&state, tid, "products", &pid).await.ok().flatten() } else { None };
        let list = found
            .map(|o| o.into_iter().filter(|(d, _)| pid.is_empty() || d.get_str("pro_id").ok() == Some(pid.as_str())).collect())
            .map_err(AppErr::from);
        (list, prod)
    } else {
        let c_lo = encode_str_key(&pid);
        let c_hi = successor(&c_lo);
        let q_lim = if rid.is_empty() || rid == "_all" { Some(limit as i32) } else { None };
        let (r1, r2) = tokio::join!(
            state.db.query_idx_docs(&state.db.main_db, "product_labels", "tid_1_pro_id_1_c_at_-1", encode_str_key(tid), Some(c_lo), c_hi, false, false, q_lim),
            get_live_doc(&state, tid, "products", &pid),
        );
        (r1.map_err(AppErr::from), r2.ok().flatten())
    };
    let docs = match docs_res { Ok(d) => d, Err(e) => return e.into_response("list_product_labels") };
    let mut items = Vec::with_capacity(docs.len().min(limit));
    let (rt, ranges) = prod_res.as_ref().map(read_product_ranges).unwrap_or_default();
    for (d, _) in docs {
        let matched = if prod_res.is_some() {
            match_weight_range(&rt, &ranges, gi64(&d, "net"), d.get_str("size").unwrap_or(""))
        } else {
            String::new()
        };
        if prod_res.is_some() {
            if rid == "_other" && !matched.is_empty() { continue; }
            if !rid.is_empty() && rid != "_all" && rid != "_other" && matched != rid { continue; }
        }
        items.push(label_to_json(&d, &matched));
        if items.len() >= limit {
            break;
        }
    }
    ok_val(StatusCode::OK, "Labels", items)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductIdQuery {
    pub product_id: Option<String>,
    pub touch_bps: Option<i64>,
}

/// GET /api/labels/summary?productId=
pub async fn get_product_label_summary(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<ProductIdQuery>,
) -> Response {
    let actor = match auth_labels(&state, &Method::GET, &headers, false).await { Ok(a) => a, Err(r) => return r };
    let _seat = match crate::general::guard::old_seat().await { Ok(s) => s, Err(r) => return r };
    let pid = q.product_id.as_deref().unwrap_or("").trim();
    if pid.is_empty() {
        return fail_resp(400, "Choose a product");
    }
    let tid = &actor.tenant_id;
    let c_lo = encode_str_key(pid);
    let c_hi = successor(&c_lo);
    let (prod_res, rows_res) = tokio::join!(
        get_live_doc(&state, tid, "products", pid),
        state.db.query_idx_docs(&state.db.main_db, "product_labels", "tid_1_pro_id_1_c_at_-1", encode_str_key(tid), Some(c_lo), c_hi, false, false, None),
    );
    let prod = match prod_res {
        Ok(Some(p)) => p,
        Ok(None) => return fail_resp(404, "Record not found"),
        Err(e) => return e.into_response("get_product_label_summary"),
    };
    let rows = match rows_res {
        Ok(r) => r,
        Err(e) => return AppErr::Internal(e).into_response("get_product_label_summary"),
    };
    let (rt, ranges) = read_product_ranges(&prod);
    let mut tot_pcs = 0i64;
    let mut tot_net = 0i64;
    let mut by_range: FxHashMap<String, (i64, i64)> = FxHashMap::default();
    for (d, _) in rows {
        let net = gi64(&d, "net");
        let matched = match_weight_range(&rt, &ranges, net, d.get_str("size").unwrap_or(""));
        let rk = if matched.is_empty() { "_other".to_string() } else { matched };
        let entry = by_range.entry(rk).or_default();
        entry.0 += 1;
        entry.1 += net;
        tot_pcs += 1;
        tot_net += net;
    }
    let mut range_json = serde_json::Map::new();
    for (k, (pcs, net)) in by_range {
        range_json.insert(k, json!({ "pieces": pcs, "netMg": net }));
    }
    ok_val(
        StatusCode::OK,
        "Label summary",
        json!({
            "productId": pid,
            "total": { "pieces": tot_pcs, "netMg": tot_net },
            "ranges": range_json,
        }),
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddWeightRangeBody {
    #[serde(default)] pub product_id: String,
    #[serde(default)] pub range_type: String,
    #[serde(default)] pub name: String,
    #[serde(default)] pub min_mg: i64,
    #[serde(default)] pub max_mg: i64,
    #[serde(default)] pub size: String,
    #[serde(default)] pub sizes: Vec<String>,
    #[serde(default)] pub items: Vec<WeightRangeInput>,
}

/// POST /api/labels/weight-range
pub async fn add_product_weight_range(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<AddWeightRangeBody>,
) -> Response {
    let actor = match auth_labels(&state, &Method::POST, &headers, true).await { Ok(a) => a, Err(r) => return r };
    let pid = body.product_id.trim();
    if pid.is_empty() {
        return fail_resp(400, "Choose a product");
    }
    let tid = &actor.tenant_id;
    let Some(prod) = (match get_live_doc(&state, tid, "products", pid).await {
        Ok(v) => v,
        Err(e) => return e.into_response("add_product_weight_range"),
    }) else {
        return fail_resp(404, "Record not found");
    };
    let (cur_rt, cur_ranges) = read_product_ranges(&prod);
    let rt = if body.range_type.is_empty() { cur_rt } else { clean_range_type(&body.range_type).to_string() };
    let mut next_inputs: Vec<WeightRangeInput> = cur_ranges
        .into_iter()
        .map(|r| WeightRangeInput {
            id: r.id, name: r.name, min_mg: r.min_mg, max_mg: r.max_mg, size: r.size, sizes: r.sizes,
        })
        .collect();
    if !body.items.is_empty() {
        for mut it in body.items {
            it.id = new_uuid();
            next_inputs.push(it);
        }
    } else if !body.name.trim().is_empty() || body.min_mg > 0 || body.max_mg > 0 || !body.size.trim().is_empty() || !body.sizes.is_empty() {
        next_inputs.push(WeightRangeInput {
            id: new_uuid(),
            name: body.name.trim().to_string(),
            min_mg: body.min_mg,
            max_mg: body.max_mg,
            size: body.size.trim().to_string(),
            sizes: body.sizes,
        });
    }
    let cleaned_docs = match clean_weight_ranges(&next_inputs) {
        Ok(d) => d,
        Err(m) => return fail_resp(400, &m),
    };
    let now = bson_now_ms();
    let res = state.db.update_doc_with(&state.db.main_db, "products", pid, |old| {
        if old.get_str("tid").ok() != Some(tid.as_str()) { return Ok(None); }
        let mut n = old.clone();
        if cleaned_docs.is_empty() { n.remove("w_rng"); } else { n.insert("w_rng", cleaned_docs.iter().cloned().map(Bson::Document).collect::<Vec<_>>()); }
        if rt.is_empty() { n.remove("rng_t"); } else { n.insert("rng_t", &rt); }
        n.insert("u_at", now);
        Ok(Some((n, ())))
    }).await;
    let Some((_, updated, _)) = (match res {
        Ok(v) => v,
        Err(e) => return AppErr::Internal(e).into_response("add_product_weight_range"),
    }) else {
        return fail_resp(404, "Record not found");
    };
    state.redis.publish_changed(tid, "records", "", true);
    let (out_rt, out_ranges) = read_product_ranges(&updated);
    let rjson: Vec<Value> = out_ranges.iter().map(range_to_json).collect();
    note(&state, &actor, "saved weight ranges", pid, &format!("{} weight range(s)", rjson.len()), "POST", "/api/labels/weight-range");
    ok_val(StatusCode::OK, "Weight range saved", json!({ "rangeType": out_rt, "weightRanges": if rjson.is_empty() { Value::Null } else { Value::Array(rjson) } }))
}

/// DELETE /api/labels/weight-range/{rid}?productId=
pub async fn delete_product_weight_range(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(rid): Path<String>,
    Query(q): Query<ProductIdQuery>,
) -> Response {
    let actor = match auth_labels(&state, &Method::DELETE, &headers, true).await { Ok(a) => a, Err(r) => return r };
    let pid = q.product_id.as_deref().unwrap_or("").trim();
    let rid = rid.trim();
    if pid.is_empty() || rid.is_empty() {
        return fail_resp(400, "Choose a product and weight range");
    }
    let tid = &actor.tenant_id;
    let now = bson_now_ms();
    let res = state.db.update_doc_with(&state.db.main_db, "products", pid, |old| {
        if old.get_str("tid").ok() != Some(tid.as_str()) || old.get_bool("is_delete").unwrap_or(false) {
            return Ok(None);
        }
        let mut n = old.clone();
        let next: Vec<Bson> = n
            .get_array("w_rng")
            .ok()
            .map(|a| {
                a.iter()
                    .filter(|el| el.as_document().and_then(|d| d.get_str("id").ok()) != Some(rid))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        if next.is_empty() { n.remove("w_rng"); } else { n.insert("w_rng", next); }
        n.insert("u_at", now);
        Ok(Some((n, ())))
    }).await;
    let Some((_, updated, _)) = (match res {
        Ok(v) => v,
        Err(e) => return AppErr::Internal(e).into_response("delete_product_weight_range"),
    }) else {
        return fail_resp(404, "Record not found");
    };
    state.redis.publish_changed(tid, "records", "", true);
    let (out_rt, out_ranges) = read_product_ranges(&updated);
    let rjson: Vec<Value> = out_ranges.iter().map(range_to_json).collect();
    note(&state, &actor, "removed a weight range", pid, &format!("{} weight range(s) left", rjson.len()), "DELETE", "/api/labels/weight-range");
    ok_val(StatusCode::OK, "Weight range removed", json!({ "rangeType": out_rt, "weightRanges": if rjson.is_empty() { Value::Null } else { Value::Array(rjson) } }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateLabelBody {
    #[serde(default)] pub product_id: String,
    #[serde(default)] pub rack_id: String,
    #[serde(default)] pub tag: String,
    #[serde(default)] pub touch_bps: i64,
    #[serde(default)] pub gross_mg: i64,
    #[serde(default)] pub bag_mg: i64,
    #[serde(default)] pub net_mg: i64,
    #[serde(default)] pub size: String,
}

/// POST /api/labels
pub async fn create_product_label(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<CreateLabelBody>,
) -> Response {
    let actor = match auth_labels(&state, &Method::POST, &headers, true).await { Ok(a) => a, Err(r) => return r };
    let pid = body.product_id.trim();
    let mut rack_id = body.rack_id.trim().to_string();
    let tag = body.tag.trim().to_ascii_uppercase();
    let size = clean_range_size(&body.size);
    if pid.is_empty() || !label_tag(&tag) {
        return fail_resp(400, "Send a valid product and label tag");
    }
    if !(1..=MAX_WEIGHT).contains(&body.net_mg) || !(0..=MAX_WEIGHT).contains(&body.gross_mg) || !(0..=MAX_WEIGHT).contains(&body.bag_mg) {
        return fail_resp(400, "Enter a valid label weight");
    }
    if !(0..=10_000).contains(&body.touch_bps) {
        return fail_resp(400, "Enter a purity up to 100%");
    }
    let tid = &actor.tenant_id;
    let Some(prod) = (match get_live_doc(&state, tid, "products", pid).await {
        Ok(v) => v,
        Err(e) => return e.into_response("create_product_label"),
    }) else {
        return fail_resp(404, "Record not found");
    };
    if !rack_id.is_empty() && get_live_doc(&state, tid, "racks", &rack_id).await.ok().flatten().is_none() {
        rack_id.clear();
    }
    let _turn = match room_for(tid, pid, 1).await { Ok(t) => t, Err(e) => return e.into_response("create_product_label") };
    let id = new_uuid();
    let now = bson_now_ms();
    let mut d = doc! {
        "_id": &id, "tid": tid, "pro_id": pid, "tag": &tag, "net": body.net_mg, "c_at": now,
    };
    if !rack_id.is_empty() { d.insert("rac_id", &rack_id); }
    if body.touch_bps != 0 { d.insert("touch", body.touch_bps); }
    if body.gross_mg != 0 { d.insert("gross", body.gross_mg); }
    if body.bag_mg != 0 { d.insert("bag", body.bag_mg); }
    if !size.is_empty() { d.insert("size", &size); }
    if !actor.name.is_empty() { d.insert("by", &actor.name); }
    if let Err(e) = state.db.insert_doc(&state.db.main_db, "product_labels", &id, &d).await {
        return AppErr::from(e).into_response("create_product_label");
    }
    let (rt, ranges) = read_product_ranges(&prod);
    let matched = match_weight_range(&rt, &ranges, body.net_mg, &size);
    ok_val(StatusCode::CREATED, "Label saved", label_to_json(&d, &matched))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LabelItemInput {
    #[serde(default)] pub tag: String,
    #[serde(default)] pub touch_bps: i64,
    #[serde(default)] pub gross_mg: i64,
    #[serde(default)] pub bag_mg: i64,
    #[serde(default)] pub net_mg: i64,
    #[serde(default)] pub size: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BulkLabelsBody {
    #[serde(default)] pub product_id: String,
    #[serde(default)] pub rack_id: String,
    #[serde(default)] pub labels: Vec<LabelItemInput>,
}

/// POST /api/labels/bulk
pub async fn create_product_labels_bulk(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(mut body): Json<BulkLabelsBody>,
) -> Response {
    let actor = match auth_labels(&state, &Method::POST, &headers, true).await { Ok(a) => a, Err(r) => return r };
    let pid = body.product_id.trim();
    let mut rack_id = body.rack_id.trim().to_string();
    if pid.is_empty() || body.labels.is_empty() || body.labels.len() > 500 {
        return fail_resp(400, "Choose a product and 1–500 labels to save");
    }
    let tid = &actor.tenant_id;
    let Some(prod) = (match get_live_doc(&state, tid, "products", pid).await {
        Ok(v) => v,
        Err(e) => return e.into_response("create_product_labels_bulk"),
    }) else {
        return fail_resp(404, "Record not found");
    };
    if !rack_id.is_empty() && get_live_doc(&state, tid, "racks", &rack_id).await.ok().flatten().is_none() {
        rack_id.clear();
    }
    let mut tags = Vec::with_capacity(body.labels.len());
    for l in &mut body.labels {
        l.tag = l.tag.trim().to_ascii_uppercase();
        if !label_tag(&l.tag) { return fail_resp(400, "Each label needs a valid tag"); }
        if !(1..=MAX_WEIGHT).contains(&l.net_mg) || !(0..=MAX_WEIGHT).contains(&l.gross_mg) || !(0..=MAX_WEIGHT).contains(&l.bag_mg) {
            return fail_resp(400, "Enter valid label weights");
        }
        if !(0..=10_000).contains(&l.touch_bps) { return fail_resp(400, "Enter a purity up to 100%"); }
        tags.push(l.tag.clone());
    }
    let existing = find_labels_by_tags(&state, tid, &tags).await;
    let _turn = match room_for(tid, pid, tags.len().saturating_sub(existing.len())).await { Ok(t) => t, Err(e) => return e.into_response("create_product_labels_bulk") };
    let (rt, ranges) = read_product_ranges(&prod);
    let now = bson_now_ms();
    let mut to_insert = Vec::new();
    let mut saved = Vec::with_capacity(body.labels.len());
    for l in &body.labels {
        if let Some(ex) = existing.get(&l.tag) {
            let matched = match_weight_range(&rt, &ranges, gi64(ex, "net"), ex.get_str("size").unwrap_or(""));
            saved.push(label_to_json(ex, &matched));
            continue;
        }
        let id = new_uuid();
        let sz = clean_range_size(&l.size);
        let mut d = doc! { "_id": &id, "tid": tid, "pro_id": pid, "tag": &l.tag, "net": l.net_mg, "c_at": now };
        if !rack_id.is_empty() { d.insert("rac_id", &rack_id); }
        if l.touch_bps != 0 { d.insert("touch", l.touch_bps); }
        if l.gross_mg != 0 { d.insert("gross", l.gross_mg); }
        if l.bag_mg != 0 { d.insert("bag", l.bag_mg); }
        if !sz.is_empty() { d.insert("size", &sz); }
        if !actor.name.is_empty() { d.insert("by", &actor.name); }
        let matched = match_weight_range(&rt, &ranges, l.net_mg, &sz);
        saved.push(label_to_json(&d, &matched));
        to_insert.push((id, d));
    }
    let results = stream::iter(to_insert)
        .map(|(id, d)| {
            let st = state.clone();
            async move { st.db.insert_doc(&st.db.main_db, "product_labels", &id, &d).await }
        })
        .buffer_unordered(16)
        .collect::<Vec<_>>()
        .await;
    for r in results {
        if let Err(e) = r {
            return AppErr::from(e).into_response("create_product_labels_bulk");
        }
    }
    ok_val(StatusCode::CREATED, &format!("{} label(s) saved", saved.len()), saved)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateLabelBody {
    pub touch_bps: Option<i64>,
    pub gross_mg: Option<i64>,
    pub bag_mg: Option<i64>,
    pub net_mg: Option<i64>,
    pub size: Option<String>,
}

/// PATCH /api/labels/{id}
pub async fn update_product_label(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<UpdateLabelBody>,
) -> Response {
    let actor = match auth_labels(&state, &Method::PATCH, &headers, true).await { Ok(a) => a, Err(r) => return r };
    let tid = &actor.tenant_id;
    let id = id.trim();
    if let Some(t) = body.touch_bps { if !(0..=10_000).contains(&t) { return fail_resp(400, "Enter a purity up to 100%"); } }
    if let Some(g) = body.gross_mg { if !(0..=MAX_WEIGHT).contains(&g) { return fail_resp(400, "Enter a valid gross weight"); } }
    if let Some(b) = body.bag_mg { if !(0..=MAX_WEIGHT).contains(&b) { return fail_resp(400, "Enter a valid bag weight"); } }
    if let Some(n) = body.net_mg { if !(1..=MAX_WEIGHT).contains(&n) { return fail_resp(400, "Enter a valid net weight"); } }

    let mut bad_net = false;
    let res = state.db.update_doc_with(&state.db.main_db, "product_labels", id, |old| {
        if old.get_str("tid").ok() != Some(tid.as_str()) { return Ok(None); }
        let mut d = old.clone();
        let old_net = gi64(&d, "net");
        if let Some(t) = body.touch_bps { if t == 0 { d.remove("touch"); } else { d.insert("touch", t); } }
        if let Some(g) = body.gross_mg { if g == 0 { d.remove("gross"); } else { d.insert("gross", g); } }
        if let Some(b) = body.bag_mg { if b == 0 { d.remove("bag"); } else { d.insert("bag", b); } }
        if let Some(n) = body.net_mg {
            d.insert("net", n);
        } else if body.gross_mg.is_some() || body.bag_mg.is_some() {
            let n = gi64(&d, "gross") - gi64(&d, "bag");
            if !(1..=MAX_WEIGHT).contains(&n) {
                bad_net = true;
                return Ok(None);
            }
            d.insert("net", n);
        }
        if let Some(ref s) = body.size {
            let sz = clean_range_size(s);
            if sz.is_empty() { d.remove("size"); } else { d.insert("size", sz); }
        }
        let new_net = gi64(&d, "net");
        Ok(Some((d, old_net - new_net)))
    }).await;
    if bad_net { return fail_resp(400, "Net weight must be above zero"); }
    let Some((_, updated, neg_delta)) = (match res {
        Ok(v) => v,
        Err(e) => return AppErr::Internal(e).into_response("update_product_label"),
    }) else {
        return fail_resp(404, "Label not found");
    };
    let bat = updated.get_str("bat_id").unwrap_or_default().to_string();
    if !bat.is_empty() && neg_delta != 0 {
        let mut map = FxHashMap::default();
        map.insert(bat, BatchDelta { pieces: 0, net_mg: -neg_delta });
        adjust_batch_totals(&state, tid, map).await;
    }
    let matched = match get_live_doc(&state, tid, "products", updated.get_str("pro_id").unwrap_or("")).await.ok().flatten() {
        Some(p) => {
            let (rt, ranges) = read_product_ranges(&p);
            match_weight_range(&rt, &ranges, gi64(&updated, "net"), updated.get_str("size").unwrap_or(""))
        }
        None => String::new(),
    };
    note(&state, &actor, "updated a label", updated.get_str("pro_id").unwrap_or(""), &format!("label {} · {} mg net", updated.get_str("tag").unwrap_or(""), gi64(&updated, "net")), "PATCH", &format!("/api/labels/{id}"));
    ok_val(StatusCode::OK, "Label updated", label_to_json(&updated, &matched))
}

/// DELETE /api/labels/{id}
pub async fn delete_product_label(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let actor = match auth_labels(&state, &Method::DELETE, &headers, true).await { Ok(a) => a, Err(r) => return r };
    let tid = &actor.tenant_id;
    let id = id.trim();
    let Some((item, _)) = (match state.db.get_doc(&state.db.main_db, "product_labels", id).await {
        Ok(v) => v,
        Err(e) => return AppErr::Internal(e).into_response("delete_product_label"),
    }) else {
        return fail_resp(404, "Label not found");
    };
    if item.get_str("tid").ok() != Some(tid.as_str()) {
        return fail_resp(404, "Label not found");
    }
    if let Err(e) = state.db.delete_doc(&state.db.main_db, "product_labels", id).await {
        return AppErr::Internal(e).into_response("delete_product_label");
    }
    let bat = item.get_str("bat_id").unwrap_or_default().to_string();
    if !bat.is_empty() {
        let mut map = FxHashMap::default();
        map.insert(bat, BatchDelta { pieces: -1, net_mg: -gi64(&item, "net") });
        adjust_batch_totals(&state, tid, map).await;
    }
    note(&state, &actor, "removed a label", item.get_str("pro_id").unwrap_or(""), &format!("label {} · {} mg net", item.get_str("tag").unwrap_or(""), gi64(&item, "net")), "DELETE", &format!("/api/labels/{id}"));
    ok_val(StatusCode::OK, "Label removed", Value::Null)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoveLabelsBody {
    #[serde(default)] pub product_id: String,
    #[serde(default)] pub range_id: String,
    #[serde(default)] pub count: i64,
    #[serde(default)] pub ids: Vec<String>,
}

/// POST /api/labels/remove
pub async fn remove_product_labels(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<RemoveLabelsBody>,
) -> Response {
    let actor = match auth_labels(&state, &Method::POST, &headers, true).await { Ok(a) => a, Err(r) => return r };
    let pid = body.product_id.trim();
    let rid = body.range_id.trim();
    if pid.is_empty() || (body.ids.is_empty() && body.count < 1) || body.count > 5000 || body.ids.len() > 500 {
        return fail_resp(400, "Choose a product and the labels or count to remove");
    }
    let tid = &actor.tenant_id;
    let picked: Vec<Document> = if !body.ids.is_empty() {
        let keys: Vec<Vec<u8>> = body.ids.iter().map(|id| encode_str_key(id)).collect();
        state
            .db
            .batch_get_docs(&state.db.main_db, "product_labels", &keys)
            .await
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(_, raw, _)| bson::deserialize_from_slice::<Document>(&raw).ok())
            .filter(|d| d.get_str("tid").ok() == Some(tid.as_str()) && d.get_str("pro_id").ok() == Some(pid))
            .collect()
    } else {
        let c_lo = encode_str_key(pid);
        let c_hi = successor(&c_lo);
        let q_lim = if rid.is_empty() || rid == "_all" { Some(body.count as i32) } else { None };
        let all = state
            .db
            .query_idx_docs(&state.db.main_db, "product_labels", "tid_1_pro_id_1_c_at_-1", encode_str_key(tid), Some(c_lo), c_hi, false, true, q_lim)
            .await
            .unwrap_or_default();
        if !rid.is_empty() && rid != "_all" {
            let Some(prod) = get_live_doc(&state, tid, "products", pid).await.ok().flatten() else {
                return fail_resp(404, "Record not found");
            };
            let (rt, ranges) = read_product_ranges(&prod);
            all.into_iter()
                .map(|(d, _)| d)
                .filter(|item| {
                    let matched = match_weight_range(&rt, &ranges, gi64(item, "net"), item.get_str("size").unwrap_or(""));
                    if rid == "_other" { matched.is_empty() } else { matched == rid }
                })
                .take(body.count as usize)
                .collect()
        } else {
            all.into_iter().map(|(d, _)| d).collect()
        }
    };
    if picked.is_empty() {
        return fail_resp(404, "No matching labels found in that range");
    }
    let mut deltas: FxHashMap<String, BatchDelta> = FxHashMap::default();
    let mut del_ids = Vec::with_capacity(picked.len());
    for item in picked {
        let bat = item.get_str("bat_id").unwrap_or_default().to_string();
        if !bat.is_empty() {
            let e = deltas.entry(bat).or_default();
            e.pieces -= 1;
            e.net_mg -= gi64(&item, "net");
        }
        del_ids.push(item.get_str("_id").unwrap_or_default().to_string());
    }
    let removed = del_ids.len() as i64;
    stream::iter(del_ids)
        .for_each_concurrent(16, |id| {
            let st = state.clone();
            async move {
                let _ = st.db.delete_doc(&st.db.main_db, "product_labels", &id).await;
            }
        })
        .await;
    adjust_batch_totals(&state, tid, deltas).await;
    note(&state, &actor, "removed labels", pid, &format!("{removed} label(s)"), "POST", "/api/labels/remove");
    ok_val(StatusCode::OK, &format!("Removed {removed} label(s)"), json!({ "removed": removed }))
}

/// GET /api/labels/batches?productId=&touchBps=
pub async fn list_label_batches(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<ProductIdQuery>,
) -> Response {
    let actor = match auth_labels(&state, &Method::GET, &headers, false).await { Ok(a) => a, Err(r) => return r };
    let _seat = match crate::general::guard::old_seat().await { Ok(s) => s, Err(r) => return r };
    let pid = q.product_id.as_deref().unwrap_or("").trim();
    if pid.is_empty() {
        return fail_resp(400, "Choose a product");
    }
    let tid = &actor.tenant_id;
    let c_lo = encode_str_key(pid);
    let c_hi = successor(&c_lo);
    let rows = match state
        .db
        .query_idx_docs(&state.db.main_db, "label_batches", "tid_1_pro_id_1_c_at_-1", encode_str_key(tid), Some(c_lo), c_hi, false, false, Some(200))
        .await
    {
        Ok(r) => r,
        Err(e) => return AppErr::Internal(e).into_response("list_label_batches"),
    };
    let mut batches: Vec<Document> = rows
        .into_iter()
        .map(|(d, _)| d)
        .filter(|b| q.touch_bps.is_none_or(|tb| gi64(b, "touch") == tb))
        .collect();
    if batches.iter().any(|b| !b.get_bool("sync").unwrap_or(false)) {
        let p_lo = encode_str_key(pid);
        let p_hi = successor(&p_lo);
        let labels = state
            .db
            .query_idx_docs(&state.db.main_db, "product_labels", "tid_1_pro_id_1_c_at_-1", encode_str_key(tid), Some(p_lo), p_hi, false, false, None)
            .await
            .unwrap_or_default();
        let mut counts: FxHashMap<String, BatchDelta> = FxHashMap::default();
        for (l, _) in labels {
            let bid = l.get_str("bat_id").unwrap_or("");
            if !bid.is_empty() {
                let e = counts.entry(bid.to_string()).or_default();
                e.pieces += 1;
                e.net_mg += gi64(&l, "net");
            }
        }
        for b in &mut batches {
            if b.get_bool("sync").unwrap_or(false) { continue; }
            let bid = b.get_str("_id").unwrap_or_default().to_string();
            let c = counts.get(&bid).copied().unwrap_or_default();
            b.insert("cnt", c.pieces);
            b.insert("net", c.net_mg);
            b.insert("sync", true);
            let _ = state.db.update_doc_with(&state.db.main_db, "label_batches", &bid, |old| {
                if old.get_str("tid").ok() != Some(tid.as_str()) { return Ok(None); }
                let mut n = old.clone();
                n.insert("cnt", c.pieces);
                n.insert("net", c.net_mg);
                n.insert("sync", true);
                Ok(Some((n, ())))
            }).await;
        }
    }
    let out: Vec<Value> = batches.iter().map(batch_to_json).collect();
    ok_val(StatusCode::OK, "Batches", out)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateBatchBody {
    #[serde(default)] pub product_id: String,
    #[serde(default)] pub touch_bps: i64,
    #[serde(default)] pub name: String,
    #[serde(default)] pub rack_id: String,
    #[serde(default)] pub not_finished: bool,
    #[serde(default)] pub labels: Vec<LabelItemInput>,
}

async fn upsert_batch_labels(
    state: &AppState,
    actor: &AuthedActor,
    prod: &Document,
    batch_id: &str,
    rack_id: &str,
    default_touch: i64,
    inputs: &mut [LabelItemInput],
) -> Result<(Vec<Value>, i64, i64), AppErr> {
    let tid = &actor.tenant_id;
    let pid = prod.get_str("_id").unwrap_or_default();
    let mut tags = Vec::with_capacity(inputs.len());
    for l in inputs.iter_mut() {
        l.tag = l.tag.trim().to_ascii_uppercase();
        if !label_tag(&l.tag) { return Err(AppErr::Biz("Each label needs a valid tag".into())); }
        if !(1..=MAX_WEIGHT).contains(&l.net_mg) || !(0..=MAX_WEIGHT).contains(&l.gross_mg) || !(0..=MAX_WEIGHT).contains(&l.bag_mg) {
            return Err(AppErr::Biz("Each label needs a valid net weight".into()));
        }
        if !(0..=10_000).contains(&l.touch_bps) { return Err(AppErr::Biz("Enter a purity up to 100%".into())); }
        tags.push(l.tag.clone());
    }
    let existing = find_labels_by_tags(state, tid, &tags).await;
    let _turn = room_for(tid, pid, tags.len().saturating_sub(existing.len())).await?;
    // Labels that are there already come into the batch too, of any product: the batch has the same limit of its own.
    if let Some(a) = crate::general::live::app() {
        let have = crate::general::store::col(&a, "product_labels").count_limit(doc! {"tid": tid, "bat_id": batch_id}, MAX_PRODUCT_LABELS).await.map_err(|e| AppErr::Internal(e.into()))?;
        let coming = existing.values().filter(|d| d.get_str("bat_id").ok() != Some(batch_id)).count() + tags.len().saturating_sub(existing.len());
        if have + coming as i64 > MAX_PRODUCT_LABELS {
            return Err(AppErr::Biz(format!("A batch keeps up to {MAX_PRODUCT_LABELS} labels; start another one")));
        }
    }
    let (rt, ranges) = read_product_ranges(prod);
    let now: BsonDateTime = bson_now_ms();
    let mut old_deltas: FxHashMap<String, BatchDelta> = FxHashMap::default();
    let mut to_insert = Vec::new();
    let mut to_attach = Vec::new();
    let mut saved = Vec::with_capacity(inputs.len());
    let (mut added_cnt, mut added_net) = (0i64, 0i64);

    for l in inputs.iter() {
        let tb = if l.touch_bps == 0 { default_touch } else { l.touch_bps };
        let sz = clean_range_size(&l.size);
        if let Some(ex) = existing.get(&l.tag) {
            let mut ex_c = ex.clone();
            let old_bat = ex_c.get_str("bat_id").unwrap_or_default().to_string();
            let ex_net = gi64(&ex_c, "net");
            if old_bat != batch_id {
                to_attach.push(ex_c.get_str("_id").unwrap_or_default().to_string());
                if !old_bat.is_empty() {
                    let e = old_deltas.entry(old_bat).or_default();
                    e.pieces -= 1;
                    e.net_mg -= ex_net;
                }
                added_cnt += 1;
                added_net += ex_net;
            }
            ex_c.insert("bat_id", batch_id);
            let matched = match_weight_range(&rt, &ranges, ex_net, ex_c.get_str("size").unwrap_or(""));
            saved.push(label_to_json(&ex_c, &matched));
            continue;
        }
        let id = new_uuid();
        let mut d = doc! { "_id": &id, "tid": tid, "pro_id": pid, "bat_id": batch_id, "tag": &l.tag, "net": l.net_mg, "c_at": now };
        if !rack_id.is_empty() { d.insert("rac_id", rack_id); }
        if tb != 0 { d.insert("touch", tb); }
        if l.gross_mg != 0 { d.insert("gross", l.gross_mg); }
        if l.bag_mg != 0 { d.insert("bag", l.bag_mg); }
        if !sz.is_empty() { d.insert("size", &sz); }
        if !actor.name.is_empty() { d.insert("by", &actor.name); }
        let matched = match_weight_range(&rt, &ranges, l.net_mg, &sz);
        saved.push(label_to_json(&d, &matched));
        to_insert.push((id, d));
        added_cnt += 1;
        added_net += l.net_mg;
    }

    let ins_res = stream::iter(to_insert)
        .map(|(id, d)| async move { state.db.insert_doc(&state.db.main_db, "product_labels", &id, &d).await })
        .buffer_unordered(16)
        .collect::<Vec<_>>()
        .await;
    for r in ins_res {
        if let Err(e) = r { return Err(AppErr::from(e)); }
    }
    let bid_owned = batch_id.to_string();
    stream::iter(to_attach)
        .for_each_concurrent(16, |id| {
            let b = bid_owned.clone();
            async move {
                let _ = state.db.update_doc_with(&state.db.main_db, "product_labels", &id, |old| {
                    if old.get_str("tid").ok() != Some(tid.as_str()) { return Ok(None); }
                    let mut n = old.clone();
                    n.insert("bat_id", &b);
                    Ok(Some((n, ())))
                }).await;
            }
        })
        .await;
    adjust_batch_totals(state, tid, old_deltas).await;
    Ok((saved, added_cnt, added_net))
}

/// POST /api/labels/batches
pub async fn create_label_batch(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(mut body): Json<CreateBatchBody>,
) -> Response {
    let actor = match auth_labels(&state, &Method::POST, &headers, true).await { Ok(a) => a, Err(r) => return r };
    let pid = body.product_id.trim().to_string();
    if pid.is_empty() || body.labels.is_empty() || body.labels.len() > 500 || !(0..=10_000).contains(&body.touch_bps) {
        return fail_resp(400, "Choose a product, purity, and 1–500 labels for the batch");
    }
    let tid = &actor.tenant_id;
    let Some(prod) = (match get_live_doc(&state, tid, "products", &pid).await {
        Ok(v) => v,
        Err(e) => return e.into_response("create_label_batch"),
    }) else {
        return fail_resp(404, "Record not found");
    };
    let mut rack_id = body.rack_id.trim().to_string();
    let rack_name = if !rack_id.is_empty() {
        match get_live_doc(&state, tid, "racks", &rack_id).await.ok().flatten() {
            Some(r) => r.get_str("name").unwrap_or_default().to_string(),
            None => { rack_id.clear(); String::new() }
        }
    } else { String::new() };
    let mut name: String = body.name.trim().chars().take(80).collect();
    if name.is_empty() {
        let mut c_lo = encode_str_key(&pid);
        let mut t_b = Vec::new();
        crate::docidx::encode_number_key(Some(body.touch_bps), None, 2).iter().for_each(|&x| t_b.push(x));
        c_lo.extend_from_slice(&t_b[..t_b.len().min(17)]);
        let c_hi = successor(&c_lo);
        let n = state.db.count_idx(&state.db.main_db, "label_batches", "tid_1_pro_id_1_touch_1_c_at_-1", encode_str_key(tid), Some(c_lo), c_hi).await.unwrap_or(0);
        name = format!("Batch {}", n + 1);
    }
    let batch_id = new_uuid();
    let (saved, added_cnt, added_net) = match upsert_batch_labels(&state, &actor, &prod, &batch_id, &rack_id, body.touch_bps, &mut body.labels).await {
        Ok(v) => v,
        Err(e) => return e.into_response("create_label_batch"),
    };
    let mut bdoc = doc! {
        "_id": &batch_id, "tid": tid, "pro_id": &pid, "touch": body.touch_bps,
        "name": &name, "cnt": added_cnt, "net": added_net, "sync": true, "c_at": bson_now_ms(),
    };
    if !rack_id.is_empty() { bdoc.insert("rac_id", &rack_id); }
    if !rack_name.is_empty() { bdoc.insert("rac_nm", &rack_name); }
    if body.not_finished { bdoc.insert("unfin", true); }
    if !actor.name.is_empty() { bdoc.insert("by", &actor.name); }
    if let Err(e) = state.db.insert_doc(&state.db.main_db, "label_batches", &batch_id, &bdoc).await {
        return AppErr::from(e).into_response("create_label_batch");
    }
    ok_val(StatusCode::CREATED, &format!("Batch {name} saved"), json!({ "batch": batch_to_json(&bdoc), "labels": saved }))
}

/// GET /api/labels/batches/{id}
pub async fn get_label_batch(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let actor = match auth_labels(&state, &Method::GET, &headers, false).await { Ok(a) => a, Err(r) => return r };
    let _seat = match crate::general::guard::old_seat().await { Ok(s) => s, Err(r) => return r };
    let tid = &actor.tenant_id;
    let id = id.trim();
    let c_lo = encode_str_key(id);
    let c_hi = successor(&c_lo);
    let (b_res, l_res) = tokio::join!(
        state.db.get_doc(&state.db.main_db, "label_batches", id),
        state.db.query_idx_docs(&state.db.main_db, "product_labels", "tid_1_bat_id_1_c_at_1", encode_str_key(tid), Some(c_lo), c_hi, false, false, None),
    );
    let Some((mut batch, _)) = (match b_res {
        Ok(v) => v,
        Err(e) => return AppErr::Internal(e).into_response("get_label_batch"),
    }) else {
        return fail_resp(404, "Batch not found");
    };
    if batch.get_str("tid").ok() != Some(tid.as_str()) {
        return fail_resp(404, "Batch not found");
    }
    let rows = match l_res { Ok(r) => r, Err(e) => return AppErr::Internal(e).into_response("get_label_batch") };
    let prod = get_live_doc(&state, tid, "products", batch.get_str("pro_id").unwrap_or("")).await.ok().flatten();
    let (rt, ranges) = prod.as_ref().map(read_product_ranges).unwrap_or_default();
    let mut total_net = 0i64;
    let mut labels = Vec::with_capacity(rows.len());
    for (d, _) in &rows {
        let net = gi64(d, "net");
        total_net += net;
        let matched = if prod.is_some() { match_weight_range(&rt, &ranges, net, d.get_str("size").unwrap_or("")) } else { String::new() };
        labels.push(label_to_json(d, &matched));
    }
    let cnt = rows.len() as i64;
    if !batch.get_bool("sync").unwrap_or(false) || gi64(&batch, "cnt") != cnt || gi64(&batch, "net") != total_net {
        batch.insert("cnt", cnt);
        batch.insert("net", total_net);
        batch.insert("sync", true);
        let _ = state.db.update_doc_with(&state.db.main_db, "label_batches", id, |old| {
            if old.get_str("tid").ok() != Some(tid.as_str()) { return Ok(None); }
            let mut n = old.clone();
            n.insert("cnt", cnt);
            n.insert("net", total_net);
            n.insert("sync", true);
            Ok(Some((n, ())))
        }).await;
    }
    ok_val(StatusCode::OK, "Batch", json!({ "batch": batch_to_json(&batch), "labels": labels }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateBatchBody {
    pub name: Option<String>,
    pub not_finished: Option<bool>,
    pub rack_id: Option<String>,
}

/// PATCH /api/labels/batches/{id}
pub async fn update_label_batch(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<UpdateBatchBody>,
) -> Response {
    let actor = match auth_labels(&state, &Method::PATCH, &headers, true).await { Ok(a) => a, Err(r) => return r };
    let tid = &actor.tenant_id;
    let id = id.trim();
    if let Some(ref raw_name) = body.name {
        if raw_name.trim().is_empty() { return fail_resp(400, "Enter a batch name"); }
    }
    let rack_lookup = match body.rack_id.as_deref().map(str::trim) {
        Some("") => Some((String::new(), String::new())),
        Some(rid) => get_live_doc(&state, tid, "racks", rid).await.ok().flatten().map(|r| (rid.to_string(), r.get_str("name").unwrap_or_default().to_string())),
        None => None,
    };
    let res = state.db.update_doc_with(&state.db.main_db, "label_batches", id, |old| {
        if old.get_str("tid").ok() != Some(tid.as_str()) { return Ok(None); }
        let mut n = old.clone();
        if let Some(ref raw_name) = body.name {
            let clean: String = raw_name.trim().chars().take(80).collect();
            n.insert("name", clean);
        }
        if let Some(unfin) = body.not_finished {
            if unfin { n.insert("unfin", true); } else { n.remove("unfin"); }
        }
        if let Some((ref rid, ref rnm)) = rack_lookup {
            if rid.is_empty() { n.remove("rac_id"); n.remove("rac_nm"); } else { n.insert("rac_id", rid); n.insert("rac_nm", rnm); }
        }
        Ok(Some((n, ())))
    }).await;
    match res {
        Ok(Some((_, updated, _))) => ok_val(StatusCode::OK, "Batch updated", batch_to_json(&updated)),
        Ok(None) => fail_resp(404, "Batch not found"),
        Err(e) => AppErr::Internal(e).into_response("update_label_batch"),
    }
}

#[derive(Deserialize)]
pub struct AddBatchLabelsBody {
    #[serde(default)] pub labels: Vec<LabelItemInput>,
}

/// POST /api/labels/batches/{id}/labels
pub async fn add_labels_to_batch(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(mut body): Json<AddBatchLabelsBody>,
) -> Response {
    let actor = match auth_labels(&state, &Method::POST, &headers, true).await { Ok(a) => a, Err(r) => return r };
    if body.labels.is_empty() || body.labels.len() > 500 {
        return fail_resp(400, "Choose 1–500 labels to add to this batch");
    }
    let tid = &actor.tenant_id;
    let id = id.trim();
    let Some((mut batch, _)) = (match state.db.get_doc(&state.db.main_db, "label_batches", id).await {
        Ok(v) => v,
        Err(e) => return AppErr::Internal(e).into_response("add_labels_to_batch"),
    }) else {
        return fail_resp(404, "Batch not found");
    };
    if batch.get_str("tid").ok() != Some(tid.as_str()) {
        return fail_resp(404, "Batch not found");
    }
    let Some(prod) = (match get_live_doc(&state, tid, "products", batch.get_str("pro_id").unwrap_or("")).await {
        Ok(v) => v,
        Err(e) => return e.into_response("add_labels_to_batch"),
    }) else {
        return fail_resp(404, "Record not found");
    };
    let (saved, added_cnt, added_net) = match upsert_batch_labels(
        &state,
        &actor,
        &prod,
        id,
        batch.get_str("rac_id").unwrap_or(""),
        gi64(&batch, "touch"),
        &mut body.labels,
    )
    .await
    {
        Ok(v) => v,
        Err(e) => return e.into_response("add_labels_to_batch"),
    };
    if !batch.get_bool("sync").unwrap_or(false) {
        let mut map = FxHashMap::default();
        map.insert(id.to_string(), BatchDelta::default());
        adjust_batch_totals(&state, tid, map).await;
        if let Ok(Some((refreshed, _))) = state.db.get_doc(&state.db.main_db, "label_batches", id).await {
            batch = refreshed;
        }
    } else {
        let cnt = gi64(&batch, "cnt") + added_cnt;
        let net = gi64(&batch, "net") + added_net;
        batch.insert("cnt", cnt);
        batch.insert("net", net);
        batch.insert("sync", true);
        let _ = state.db.update_doc_with(&state.db.main_db, "label_batches", id, |old| {
            if old.get_str("tid").ok() != Some(tid.as_str()) { return Ok(None); }
            let mut n = old.clone();
            n.insert("cnt", cnt);
            n.insert("net", net);
            n.insert("sync", true);
            Ok(Some((n, ())))
        }).await;
    }
    let name = batch.get_str("name").unwrap_or("batch").to_string();
    ok_val(StatusCode::OK, &format!("Added {} label(s) to {name}", saved.len()), json!({ "batch": batch_to_json(&batch), "labels": saved }))
}

/// DELETE /api/labels/batches/{id}
pub async fn delete_label_batch(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let actor = match auth_labels(&state, &Method::DELETE, &headers, true).await { Ok(a) => a, Err(r) => return r };
    let _seat = match crate::general::guard::old_seat().await { Ok(s) => s, Err(r) => return r };
    let tid = &actor.tenant_id;
    let id = id.trim();
    let Some((batch, _)) = (match state.db.get_doc(&state.db.main_db, "label_batches", id).await {
        Ok(v) => v,
        Err(e) => return AppErr::Internal(e).into_response("delete_label_batch"),
    }) else {
        return fail_resp(404, "Batch not found");
    };
    if batch.get_str("tid").ok() != Some(tid.as_str()) {
        return fail_resp(404, "Batch not found");
    }
    if let Err(e) = state.db.delete_doc(&state.db.main_db, "label_batches", id).await {
        return AppErr::Internal(e).into_response("delete_label_batch");
    }
    let c_lo = encode_str_key(id);
    let c_hi = successor(&c_lo);
    let rows = state
        .db
        .query_idx_docs(&state.db.main_db, "product_labels", "tid_1_bat_id_1_c_at_1", encode_str_key(tid), Some(c_lo), c_hi, false, false, None)
        .await
        .unwrap_or_default();
    note(&state, &actor, "deleted a label batch", batch.get_str("pro_id").unwrap_or(""), &format!("batch {} · {} label(s)", batch.get_str("name").unwrap_or(""), rows.len()), "DELETE", &format!("/api/labels/batches/{id}"));
    stream::iter(rows)
        .for_each_concurrent(16, |(d, _)| {
            let st = state.clone();
            async move {
                let lid = d.get_str("_id").unwrap_or_default();
                if !lid.is_empty() {
                    let _ = st.db.delete_doc(&st.db.main_db, "product_labels", lid).await;
                }
            }
        })
        .await;
    ok_val(StatusCode::OK, "Batch deleted", Value::Null)
}
