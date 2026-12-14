use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use bson::raw::{RawBsonRef, RawDocument};
use bson::{Bson, DateTime as BsonDateTime, Document};
use chrono::{DateTime, Utc};
use dashmap::DashMap;
use futures::stream::{self, StreamExt};
use rustc_hash::{FxBuildHasher, FxHashMap, FxHashSet};
use scylla::client::execution_profile::ExecutionProfile;
use scylla::client::session::Session as ScyllaSession;
use scylla::client::session_builder::SessionBuilder;
use scylla::response::query_result::QueryRowsResult;
use scylla::statement::batch::{Batch, BatchType};
use scylla::statement::prepared::PreparedStatement;
use scylla::statement::{Consistency, SerialConsistency};
use scylla::value::{CqlValue, Row};

/// Extracts the leading `[applied]` boolean from any ScyllaDB LWT result row.
/// Scylla returns `[applied]` followed by the remaining table columns, so fixed
/// `(bool,)` tuple decoding fails even when the conditional write succeeded.
#[inline]
fn lwt_applied(rows: QueryRowsResult) -> bool {
    let Ok(Some(row)) = rows.maybe_first_row::<Row>() else {
        return false;
    };
    matches!(row.columns.first().and_then(|c| c.as_ref()), Some(CqlValue::Boolean(true)))
}

use crate::auth::AuthState;
use crate::config::Config;
use crate::docidx::{build_doc_indexes, encode_bson_val, index_meta_doc, MELTING_IDX, UEntry};
use crate::models::{metal_from_bson, metal_to_bson, AiPredictionDoc, FcPredDoc, McxDayBar, McxExpiryDoc, McxTickPoint};

pub type DocRow = (Vec<u8>, Vec<u8>, i64);
type IndexEntry = (String, Vec<u8>, Vec<u8>);

#[derive(Clone)]
pub struct DocDb {
    pub session: Arc<ScyllaSession>,
    pub main_ks: String,
    pub files_ks: String,
    pub stats_ks: String,
    pub rf: i32,
    stmts: Arc<DashMap<String, PreparedStatement, FxBuildHasher>>,
    mcx_exp_cache: Arc<DashMap<String, (Instant, McxExpiryDoc), FxBuildHasher>>,
}

impl DocDb {
    pub fn clone_arc_fields(&self) -> Self { self.clone() }
    pub async fn connect(cfg: &Config) -> Result<Self> {
        let profile = ExecutionProfile::builder()
            .consistency(Consistency::LocalQuorum)
            .serial_consistency(Some(SerialConsistency::LocalSerial))
            .request_timeout(Some(Duration::from_secs(10)))
            .build()
            .into_handle();

        let mut builder = SessionBuilder::new()
            .connection_timeout(Duration::from_secs(8))
            .tcp_nodelay(true)
            .tcp_keepalive_interval(Duration::from_secs(15))
            .default_execution_profile_handle(profile);

        for host in &cfg.scylla_hosts {
            let node = if host.contains(':') { host.clone() } else { format!("{host}:{}", cfg.scylla_port) };
            builder = builder.known_node(node);
        }
        if !cfg.scylla_user.is_empty() {
            builder = builder.user(&cfg.scylla_user, &cfg.scylla_password);
        }
        let session = builder.build().await.context("connect scylladb")?;
        let db = Self {
            session: Arc::new(session),
            main_ks: cfg.database.clone(),
            files_ks: cfg.files_database.clone(),
            stats_ks: cfg.stats_database.clone(),
            rf: cfg.scylla_rf,
            stmts: Arc::new(DashMap::with_hasher_and_shard_amount(FxBuildHasher, 32)),
            mcx_exp_cache: Arc::new(DashMap::with_hasher_and_shard_amount(FxBuildHasher, 8)),
        };
        db.ensure_stats_schema().await?;
        db.ensure_melting_schema().await?;
        Ok(db)
    }

    pub async fn ping(&self) -> Result<()> {
        self.session.query_unpaged("SELECT now() FROM system.local", &[]).await?;
        Ok(())
    }

    async fn prep(&self, cql: &str) -> Result<PreparedStatement> {
        if let Some(s) = self.stmts.get(cql) {
            return Ok(s.clone());
        }
        let mut stmt = self.session.prepare(cql).await?;
        stmt.set_consistency(Consistency::LocalQuorum);
        self.stmts.insert(cql.to_string(), stmt.clone());
        Ok(stmt)
    }

    pub async fn ensure_stats_schema(&self) -> Result<()> {
        let (ks, rf) = (&self.stats_ks, self.rf);
        for cql in [
            format!("CREATE KEYSPACE IF NOT EXISTS {ks} WITH replication = {{'class': 'NetworkTopologyStrategy', 'replication_factor': {rf}}}"),
            format!("CREATE TABLE IF NOT EXISTS {ks}.z_tx (id text PRIMARY KEY, state text, ops blob, exp timestamp)"),
            format!("CREATE TABLE IF NOT EXISTS {ks}.z_meta (k text PRIMARY KEY, v blob)"),
        ] {
            self.session.query_unpaged(cql, &[]).await?;
        }
        for col in ["ai_predictions", "ai_snapshots", "ai_patterns", "ai_pattern_checks", "fc_predictions"] {
            for cql in [
                format!("CREATE TABLE IF NOT EXISTS {ks}.d_{col} (k blob PRIMARY KEY, doc blob, v bigint, lk text)"),
                format!("CREATE TABLE IF NOT EXISTS {ks}.x_{col} (i text, p blob, c blob, id blob, PRIMARY KEY ((i, p), c, id))"),
                format!("CREATE TABLE IF NOT EXISTS {ks}.u_{col} (i text, k blob, id blob, PRIMARY KEY ((i, k)))"),
            ] {
                self.session.query_unpaged(cql, &[]).await?;
            }
            self.session
                .query_unpaged(format!("INSERT INTO {ks}.z_meta (k, v) VALUES (?, ?)"), (format!("col:{col}"), vec![1u8]))
                .await?;
        }
        self.ensure_stats_index_meta().await
    }

    pub async fn ensure_melting_schema(&self) -> Result<()> {
        let (ks, rf) = (&self.main_ks, self.rf);
        for cql in [
            format!("CREATE KEYSPACE IF NOT EXISTS {ks} WITH replication = {{'class': 'NetworkTopologyStrategy', 'replication_factor': {rf}}}"),
            format!("CREATE TABLE IF NOT EXISTS {ks}.z_meta (k text PRIMARY KEY, v blob)"),
            format!("CREATE TABLE IF NOT EXISTS {ks}.d_melting (k blob PRIMARY KEY, doc blob, v bigint, lk text)"),
            format!("CREATE TABLE IF NOT EXISTS {ks}.x_melting (i text, p blob, c blob, id blob, PRIMARY KEY ((i, p), c, id))"),
            format!("CREATE TABLE IF NOT EXISTS {ks}.u_melting (i text, k blob, id blob, PRIMARY KEY ((i, k)))"),
        ] {
            self.session.query_unpaged(cql, &[]).await?;
        }
        self.session
            .query_unpaged(format!("INSERT INTO {ks}.z_meta (k, v) VALUES (?, ?)"), ("col:melting", vec![1u8]))
            .await?;
        let idx_raw = bson::to_vec(&index_meta_doc(MELTING_IDX))?;
        self.session
            .query_unpaged(format!("INSERT INTO {ks}.z_meta (k, v) VALUES (?, ?)"), ("idx:melting", idx_raw))
            .await?;
        self.repair_melting_indexes().await?;
        Ok(())
    }

    /// One-time repair for `d_melting` rows whose `x_melting` / `u_melting` entries were dropped
    /// by the old `(bool,)` LWT decoding bug before v1.64.
    async fn repair_melting_indexes(&self) -> Result<()> {
        let ks = &self.main_ks;
        let mark = "repair:melting-idx-v1";
        let check = self.prep(&format!("SELECT v FROM {ks}.z_meta WHERE k = ?")).await?;
        let exists = self.session.execute_unpaged(&check, (mark,)).await?.into_rows_result()?;
        if exists.rows_num() > 0 {
            return Ok(());
        }
        let scan_stmt = self.prep(&format!("SELECT k, doc FROM {ks}.d_melting")).await?;
        let pager = self.session.execute_iter(scan_stmt, &[]).await?;
        let mut stream = pager.rows_stream::<(Vec<u8>, Vec<u8>)>()?;
        let mut repaired = 0usize;
        while let Some(row) = stream.next().await {
            let (id_key, raw) = row?;
            if raw.is_empty() {
                continue;
            }
            if let Ok(doc) = bson::from_slice::<Document>(&raw) {
                let (xs, us) = build_doc_indexes("melting", &doc, &id_key);
                if !xs.is_empty() {
                    self.mutate_x_entries(ks, "melting", &id_key, &xs, false, None).await?;
                }
                for (idx_name, uk) in &us {
                    let ok = self.acquire_unique(ks, "melting", idx_name, uk, &id_key, None).await?;
                    if !ok {
                        tracing::warn!("melting repair unique conflict on {idx_name}");
                    }
                }
                repaired += 1;
            }
        }
        self.session
            .query_unpaged(format!("INSERT INTO {ks}.z_meta (k, v) VALUES (?, ?)"), (mark, vec![1u8]))
            .await?;
        if repaired > 0 {
            tracing::info!("repaired indexes for {repaired} existing melting rows");
        }
        Ok(())
    }

    async fn ensure_stats_index_meta(&self) -> Result<()> {
        let ks = &self.stats_ks;
        let check_stmt = self.prep(&format!("SELECT v FROM {ks}.z_meta WHERE k = ?")).await?;
        let idx = |name: &str, keys: Document| bson::doc! { "name": name, "keys": keys };
        let entries: [(&str, Vec<Document>); 5] = [
            ("idx:ai_predictions", vec![
                idx("tid_1_c_1_status_1_target_day_1", bson::doc! { "tid": 1, "c": 1, "status": 1, "target_day": 1 }),
                idx("tid_1_c_1_eval_at_-1", bson::doc! { "tid": 1, "c": 1, "eval_at": -1 }),
                idx("tid_1_c_1_kind_1_made_day_-1", bson::doc! { "tid": 1, "c": 1, "kind": 1, "made_day": -1 }),
                idx("tid_1_c_1_c_at_-1", bson::doc! { "tid": 1, "c": 1, "c_at": -1 }),
            ]),
            ("idx:ai_snapshots", vec![idx("tid_1_c_1_kind_1_made_day_-1", bson::doc! { "tid": 1, "c": 1, "kind": 1, "made_day": -1 })]),
            ("idx:ai_patterns", vec![idx("tid_1_c_1", bson::doc! { "tid": 1, "c": 1 })]),
            ("idx:ai_pattern_checks", vec![idx("tid_1_c_1_day_1", bson::doc! { "tid": 1, "c": 1, "day": 1 })]),
            ("idx:fc_predictions", vec![
                idx("tid_1_c_1_st_1_to_1", bson::doc! { "tid": 1, "c": 1, "st": 1, "to": 1 }),
                idx("tid_1_c_1_st_1_e_at_-1", bson::doc! { "tid": 1, "c": 1, "st": 1, "e_at": -1 }),
                idx("tid_1_c_1_st_1_hit_1", bson::doc! { "tid": 1, "c": 1, "st": 1, "hit": 1 }),
            ]),
        ];
        for (meta_key, list) in entries {
            let res = self.session.execute_unpaged(&check_stmt, (meta_key,)).await?.into_rows_result()?;
            if res.rows_num() == 0 {
                let raw = bson::to_vec(&bson::doc! { "list": list })?;
                self.session
                    .query_unpaged(format!("INSERT INTO {ks}.z_meta (k, v) VALUES (?, ?)"), (meta_key, raw))
                    .await?;
            }
        }
        Ok(())
    }

    pub async fn get_doc_raw(&self, ks: &str, col: &str, id_key: &[u8]) -> Result<Option<(Vec<u8>, i64, String)>> {
        let stmt = self.prep(&format!("SELECT doc, v, lk FROM {ks}.d_{col} WHERE k = ?")).await?;
        let rows = self.session.execute_unpaged(&stmt, (id_key,)).await?.into_rows_result()?;
        Ok(rows.maybe_first_row::<(Vec<u8>, i64, String)>()?.filter(|r| !r.0.is_empty()))
    }

    pub async fn batch_get_docs(&self, ks: &str, col: &str, id_keys: &[Vec<u8>]) -> Result<Vec<DocRow>> {
        if id_keys.is_empty() {
            return Ok(Vec::new());
        }
        let stmt = self.prep(&format!("SELECT k, doc, v FROM {ks}.d_{col} WHERE k IN ?")).await?;
        if id_keys.len() <= 40 {
            let rows = self.session.execute_unpaged(&stmt, (id_keys,)).await?.into_rows_result()?;
            let mut map: FxHashMap<Vec<u8>, (Vec<u8>, i64)> = FxHashMap::with_capacity_and_hasher(rows.rows_num(), FxBuildHasher);
            for row in rows.rows::<DocRow>()? {
                let (k, doc, v) = row?;
                if !doc.is_empty() {
                    map.insert(k, (doc, v));
                }
            }
            return Ok(id_keys
                .iter()
                .filter_map(|k| map.remove_entry(k).map(|(ko, (doc, v))| (ko, doc, v)))
                .collect());
        }

        let chunks: Vec<Vec<Vec<u8>>> = id_keys.chunks(40).map(|c| c.to_vec()).collect();
        let results: Vec<Result<Vec<DocRow>>> = stream::iter(chunks)
            .map(|chunk| {
                let session = Arc::clone(&self.session);
                let stmt = stmt.clone();
                async move {
                    let rows = session.execute_unpaged(&stmt, (chunk,)).await?.into_rows_result()?;
                    let mut out = Vec::with_capacity(rows.rows_num());
                    for row in rows.rows::<DocRow>()? {
                        let (k, doc, v) = row?;
                        if !doc.is_empty() {
                            out.push((k, doc, v));
                        }
                    }
                    Ok(out)
                }
            })
            .buffer_unordered(16)
            .collect()
            .await;

        let mut map: FxHashMap<Vec<u8>, (Vec<u8>, i64)> = FxHashMap::with_capacity_and_hasher(id_keys.len(), FxBuildHasher);
        for res in results {
            for (k, doc, v) in res? {
                map.insert(k, (doc, v));
            }
        }
        Ok(id_keys
            .iter()
            .filter_map(|k| map.remove_entry(k).map(|(ko, (doc, v))| (ko, doc, v)))
            .collect())
    }

    async fn prefetch_docs(&self, ks: &str, col: &str, keys: &[Vec<u8>]) -> Result<FxHashMap<Vec<u8>, (Vec<u8>, i64)>> {
        let docs = self.batch_get_docs(ks, col, keys).await?;
        let mut map = FxHashMap::with_capacity_and_hasher(docs.len(), FxBuildHasher);
        for (k, doc, v) in docs {
            map.insert(k, (doc, v));
        }
        Ok(map)
    }

    async fn stream_index_ids(&self, ks: &str, col: &str, idx_name: &str, p: Vec<u8>) -> Result<Vec<Vec<u8>>> {
        let stmt = self.prep(&format!("SELECT id FROM {ks}.x_{col} WHERE i = ? AND p = ?")).await?;
        let pager = self.session.execute_iter(stmt, (idx_name, p)).await?;
        let mut stream = pager.rows_stream::<(Vec<u8>,)>()?;
        let mut ids = Vec::new();
        let mut seen = FxHashSet::default();
        while let Some(row) = stream.next().await {
            let (id,) = row?;
            if seen.insert(id.clone()) {
                ids.push(id);
            }
        }
        Ok(ids)
    }

    async fn range_index_ids(
        &self,
        ks: &str,
        col: &str,
        idx_name: &str,
        p: Vec<u8>,
        c_lo: Option<Vec<u8>>,
        c_hi: Option<Vec<u8>>,
        lo_strict: bool,
        limit: Option<i32>,
    ) -> Result<Vec<Vec<u8>>> {
        let mut cql = format!("SELECT id FROM {ks}.x_{col} WHERE i = ? AND p = ?");
        if c_lo.is_some() {
            cql.push_str(if lo_strict { " AND c > ?" } else { " AND c >= ?" });
        }
        if c_hi.is_some() {
            cql.push_str(" AND c < ?");
        }
        if limit.is_some() {
            cql.push_str(" LIMIT ?");
        }
        let stmt = self.prep(&cql).await?;
        let mut ids = Vec::new();
        let mut seen = FxHashSet::default();
        if let Some(lim) = limit {
            let rows = match (c_lo, c_hi) {
                (Some(lo), Some(hi)) => self.session.execute_unpaged(&stmt, (idx_name, p, lo, hi, lim)).await?.into_rows_result()?,
                (Some(lo), None) => self.session.execute_unpaged(&stmt, (idx_name, p, lo, lim)).await?.into_rows_result()?,
                (None, Some(hi)) => self.session.execute_unpaged(&stmt, (idx_name, p, hi, lim)).await?.into_rows_result()?,
                (None, None) => self.session.execute_unpaged(&stmt, (idx_name, p, lim)).await?.into_rows_result()?,
            };
            ids.reserve(rows.rows_num());
            seen.reserve(rows.rows_num());
            for row in rows.rows::<(Vec<u8>,)>()? {
                let (id,) = row?;
                if seen.insert(id.clone()) {
                    ids.push(id);
                }
            }
        } else {
            let pager = match (c_lo, c_hi) {
                (Some(lo), Some(hi)) => self.session.execute_iter(stmt, (idx_name, p, lo, hi)).await?,
                (Some(lo), None) => self.session.execute_iter(stmt, (idx_name, p, lo)).await?,
                (None, Some(hi)) => self.session.execute_iter(stmt, (idx_name, p, hi)).await?,
                (None, None) => self.session.execute_iter(stmt, (idx_name, p)).await?,
            };
            let mut stream = pager.rows_stream::<(Vec<u8>,)>()?;
            while let Some(row) = stream.next().await {
                let (id,) = row?;
                if seen.insert(id.clone()) {
                    ids.push(id);
                }
            }
        }
        Ok(ids)
    }

    pub async fn find_by_tid(&self, ks: &str, col: &str, tid: &str) -> Result<Vec<DocRow>> {
        let ids = self.stream_index_ids(ks, col, "_tid", encode_str_key(tid)).await?;
        self.batch_get_docs(ks, col, &ids).await
    }

    pub async fn find_default_plan(&self) -> Result<Option<Vec<u8>>> {
        let ks = &self.main_ks;
        let stmt = self.prep(&format!("SELECT id FROM {ks}.x_plans WHERE i = ? AND p = ? LIMIT 1")).await?;
        let rows = self.session.execute_unpaged(&stmt, ("dflt_1", vec![9u8, 1u8])).await?.into_rows_result()?;
        if let Some((id,)) = rows.maybe_first_row::<(Vec<u8>,)>()? {
            if let Some((raw, _, _)) = self.get_doc_raw(ks, "plans", &id).await? {
                return Ok(Some(raw));
            }
        }
        Ok(None)
    }

    pub async fn find_aes_invoices_to(&self, tid: &str) -> Result<Vec<DocRow>> {
        let ids = self
            .stream_index_ids(&self.main_ks, "invoices", "aes_to_1_aes_at_-1__id_1", encode_str_key(tid))
            .await?;
        self.batch_get_docs(&self.main_ks, "invoices", &ids).await
    }

    pub async fn find_mcx_expiry_doc(&self, commodity: &str) -> Result<McxExpiryDoc> {
        if let Some(entry) = self.mcx_exp_cache.get(commodity) {
            if entry.0.elapsed() < Duration::from_secs(30) {
                return Ok(entry.1.clone());
            }
        }
        let k = encode_str_key(commodity);
        let doc_out = match self.get_doc_raw(&self.main_ks, "mcx_expiries", &k).await? {
            None => McxExpiryDoc::default(),
            Some((raw, _, _)) => {
                let rd = RawDocument::from_bytes(&raw)?;
                let mut out = McxExpiryDoc::default();
                let push_strs = |arr: &bson::raw::RawArray, dst: &mut Vec<String>| {
                    for it in arr {
                        if let Ok(RawBsonRef::String(s)) = it {
                            dst.push(s.to_string());
                        }
                    }
                };
                for elem in rd.iter_elements() {
                    let elem = elem?;
                    match elem.key() {
                        "expiries" => if let Ok(RawBsonRef::Array(a)) = elem.value() { push_strs(a, &mut out.expiries); },
                        "add" => if let Ok(RawBsonRef::Array(a)) = elem.value() { push_strs(a, &mut out.added); },
                        "del" => if let Ok(RawBsonRef::Array(a)) = elem.value() { push_strs(a, &mut out.removed); },
                        "def" => if let Ok(RawBsonRef::String(s)) = elem.value() { out.def = s.to_string(); },
                        _ => {}
                    }
                }
                out
            }
        };
        self.mcx_exp_cache.insert(commodity.to_string(), (Instant::now(), doc_out.clone()));
        Ok(doc_out)
    }

    pub fn invalidate_mcx_exp_cache(&self) {
        self.mcx_exp_cache.clear();
    }

    pub async fn find_mcx_days(&self, sym: &str, from_day: &str) -> Result<Vec<McxDayBar>> {
        let ks = &self.main_ks;
        let ids = self
            .range_index_ids(ks, "mcx_days", "sym_1_day_-1", encode_str_key(sym), None, Some(invert_bytes(&encode_str_key(from_day))), false, None)
            .await?;
        let docs = self.batch_get_docs(ks, "mcx_days", &ids).await?;
        let mut out = Vec::with_capacity(docs.len());
        for (_, raw, _) in docs {
            if let Ok(rd) = RawDocument::from_bytes(&raw) {
                let (mut day, mut expiry, mut close_paise) = (String::new(), String::new(), 0i64);
                for elem in rd.iter_elements().flatten() {
                    match elem.key() {
                        "day" => if let Ok(RawBsonRef::String(s)) = elem.value() { day = s.to_string(); },
                        "exp" => if let Ok(RawBsonRef::String(s)) = elem.value() { expiry = s.to_string(); },
                        "c" => if let Ok(v) = elem.value() { close_paise = raw_i64(v); },
                        _ => {}
                    }
                }
                if day.as_str() >= from_day {
                    out.push(McxDayBar { day, expiry, close_paise });
                }
            }
        }
        out.sort_by(|a, b| a.day.cmp(&b.day));
        Ok(out)
    }

    pub async fn find_mcx_ticks(&self, sym: &str, since: DateTime<Utc>) -> Result<Vec<McxTickPoint>> {
        let ks = &self.main_ks;
        let c_max = invert_bytes(&encode_datetime_key(BsonDateTime::from_millis(since.timestamp_millis())));
        let ids = self
            .range_index_ids(ks, "mcx_ticks", "sym_1_at_-1", encode_str_key(sym), None, Some(c_max), false, None)
            .await?;
        let docs = self.batch_get_docs(ks, "mcx_ticks", &ids).await?;
        let mut out = Vec::with_capacity(docs.len());
        for (_, raw, _) in docs {
            if let Ok(rd) = RawDocument::from_bytes(&raw) {
                let (mut expiry, mut at, mut price_paise) = (String::new(), None, 0i64);
                for elem in rd.iter_elements().flatten() {
                    match elem.key() {
                        "exp" => if let Ok(RawBsonRef::String(s)) = elem.value() { expiry = s.to_string(); },
                        "at" => if let Ok(v) = elem.value() { at = raw_dt(v); },
                        "px" => if let Ok(v) = elem.value() { price_paise = raw_i64(v); },
                        _ => {}
                    }
                }
                if let Some(at) = at.filter(|&t| t >= since) {
                    out.push(McxTickPoint { expiry, at, price_paise });
                }
            }
        }
        out.sort_by_key(|a| a.at);
        Ok(out)
    }

    pub async fn count_mcx_docs(&self, col: &str, idx_name: &str, sym: &str) -> i64 {
        let Ok(stmt) = self.prep(&format!("SELECT COUNT(*) FROM {}.x_{col} WHERE i = ? AND p = ?", self.main_ks)).await else {
            return 0;
        };
        let Ok(res) = self.session.execute_unpaged(&stmt, (idx_name, encode_str_key(sym))).await else {
            return 0;
        };
        let Ok(rows) = res.into_rows_result() else { return 0; };
        rows.maybe_first_row::<(i64,)>().ok().flatten().map(|(c,)| c).unwrap_or(0)
    }

    pub async fn find_aes_company(&self, username: &str, gstin: &str) -> Result<Option<(Vec<u8>, bool)>> {
        let ks = &self.main_ks;
        let co_stmt = self.prep(&format!("SELECT id FROM {ks}.x_companies WHERE i = ? AND p = ? LIMIT 1")).await?;
        if !username.is_empty() {
            let p = encode_str_key(username);
            let rows = self.session.execute_unpaged(&co_stmt, ("uname_1", p.clone())).await?.into_rows_result()?;
            if let Some((id,)) = rows.maybe_first_row::<(Vec<u8>,)>()? {
                if let Some((raw, _, _)) = self.get_doc_raw(ks, "companies", &id).await? {
                    return Ok(Some((raw, true)));
                }
            }
            let u_stmt = self.prep(&format!("SELECT id FROM {ks}.x_users WHERE i = ? AND p = ? LIMIT 1")).await?;
            let u_rows = self.session.execute_unpaged(&u_stmt, ("uname_1", p)).await?.into_rows_result()?;
            if let Some((uid,)) = u_rows.maybe_first_row::<(Vec<u8>,)>()? {
                if let Some((uraw, _, _)) = self.get_doc_raw(ks, "users", &uid).await? {
                    if let Ok(rd) = RawDocument::from_bytes(&uraw) {
                        if rd.get_bool("active").unwrap_or(false) {
                            if let Ok(utid) = rd.get_str("tid") {
                                if let Some((raw, _, _)) = self.get_doc_raw(ks, "companies", &encode_str_key(utid)).await? {
                                    return Ok(Some((raw, true)));
                                }
                            }
                        }
                    }
                }
            }
        }
        if !gstin.is_empty() {
            let rows = self.session.execute_unpaged(&co_stmt, ("gstin_1", encode_str_key(gstin))).await?.into_rows_result()?;
            if let Some((id,)) = rows.maybe_first_row::<(Vec<u8>,)>()? {
                if let Some((raw, _, _)) = self.get_doc_raw(ks, "companies", &id).await? {
                    return Ok(Some((raw, false)));
                }
            }
        }
        Ok(None)
    }

    pub async fn find_pending_predictions(
        &self,
        tid: &str,
        metal_bson: &str,
        today_str: &str,
        limit: i32,
    ) -> Result<Vec<(Vec<u8>, Vec<u8>, i64, AiPredictionDoc)>> {
        let ks = &self.stats_ks;
        let mut prefix = encode_str_key(metal_bson);
        prefix.extend_from_slice(&encode_str_key("pending"));
        let mut c_lo = prefix.clone();
        c_lo.push(4);
        let mut c_hi = prefix;
        c_hi.extend_from_slice(&encode_str_key(today_str));

        let ids = self
            .range_index_ids(ks, "ai_predictions", "tid_1_c_1_status_1_target_day_1", encode_str_key(tid), Some(c_lo), Some(c_hi), false, Some(limit.saturating_mul(2)))
            .await?;
        let docs = self.batch_get_docs(ks, "ai_predictions", &ids).await?;
        let mut out = Vec::new();
        for (k, raw, ver) in docs {
            if let Ok(doc) = decode_prediction_bson(&raw) {
                if doc.tenant_id == tid && metal_to_bson(&doc.metal) == metal_bson && doc.status == "pending" && doc.target_day.as_str() < today_str {
                    out.push((k, raw, ver, doc));
                    if out.len() >= limit as usize {
                        break;
                    }
                }
            }
        }
        Ok(out)
    }

    pub async fn find_all_predictions(&self, tid: &str, metal_bson: &str, limit: i32) -> Result<Vec<AiPredictionDoc>> {
        let ks = &self.stats_ks;
        let c_lo = encode_str_key(metal_bson);
        let c_hi = successor(&c_lo).unwrap_or_else(|| vec![0xFF; 4]);
        let ids = self
            .range_index_ids(ks, "ai_predictions", "tid_1_c_1_c_at_-1", encode_str_key(tid), Some(c_lo), Some(c_hi), false, Some(limit))
            .await?;
        let docs = self.batch_get_docs(ks, "ai_predictions", &ids).await?;
        let mut out = Vec::with_capacity(docs.len());
        for (_, raw, _) in docs {
            if let Ok(doc) = decode_prediction_bson(&raw) {
                if doc.tenant_id == tid && metal_to_bson(&doc.metal) == metal_bson {
                    out.push(doc);
                }
            }
        }
        Ok(out)
    }

    pub async fn count_predictions(&self, tid: &str, metal_bson: &str) -> Result<i64> {
        let ks = &self.stats_ks;
        let stmt = self.prep(&format!("SELECT COUNT(*) FROM {ks}.x_ai_predictions WHERE i = ? AND p = ? AND c >= ? AND c < ?")).await?;
        let c_lo = encode_str_key(metal_bson);
        let c_hi = successor(&c_lo).unwrap_or_else(|| vec![0xFF; 4]);
        let rows = self
            .session
            .execute_unpaged(&stmt, ("tid_1_c_1_c_at_-1", encode_str_key(tid), c_lo, c_hi))
            .await?
            .into_rows_result()?;
        Ok(rows.maybe_first_row::<(i64,)>()?.map(|(c,)| c).unwrap_or(0))
    }

    pub async fn save_snapshot(&self, snap_id: &str, doc: &Document) -> Result<()> {
        let id_key = encode_str_key(snap_id);
        let new_raw = bson::to_vec(doc)?;
        let new_x = snapshot_index_entries(doc);
        self.upsert_doc_cas(&self.stats_ks, "ai_snapshots", &id_key, &new_raw, &new_x, None, snapshot_index_entries).await
    }

    pub async fn upsert_pending_predictions_batch(&self, updates: Vec<PendingUpsert>) -> Result<()> {
        if updates.is_empty() {
            return Ok(());
        }
        let keys: Vec<Vec<u8>> = updates.iter().map(|u| encode_str_key(&u.id)).collect();
        let prefetched = Arc::new(self.prefetch_docs(&self.stats_ks, "ai_predictions", &keys).await?);
        let futs = stream::iter(updates.into_iter().zip(keys))
            .map(|(u, id_key)| {
                let prefetched = Arc::clone(&prefetched);
                async move {
                    for attempt in 0..4 {
                        let existing = if attempt == 0 {
                            prefetched.get(&id_key).map(|(r, v)| (r.clone(), *v))
                        } else {
                            self.get_doc_raw(&self.stats_ks, "ai_predictions", &id_key).await?.map(|(r, v, _)| (r, v))
                        };
                        match existing {
                            Some((old_raw, ver)) => {
                                let mut doc: Document = bson::from_slice(&old_raw)?;
                                if doc.get_str("status").ok() == Some("evaluated") {
                                    return Ok(());
                                }
                                let old_x = prediction_index_entries(&doc);
                                doc.insert("raw_pred", u.raw_pred);
                                doc.insert("pred", u.pred);
                                doc.insert("low", u.low);
                                doc.insert("high", u.high);
                                let new_raw = bson::to_vec(&doc)?;
                                if new_raw == old_raw {
                                    return Ok(());
                                }
                                let new_x = prediction_index_entries(&doc);
                                if self.cas_update_doc(&self.stats_ks, "ai_predictions", &id_key, ver, &new_raw, &old_x, &new_x, None, Some(prediction_index_entries)).await? {
                                    return Ok(());
                                }
                            }
                            None => {
                                let new_raw = bson::to_vec(&u.insert_doc)?;
                                let new_x = prediction_index_entries(&u.insert_doc);
                                if self.cas_insert_doc(&self.stats_ks, "ai_predictions", &id_key, &new_raw, &new_x, None, Some(prediction_index_entries)).await? {
                                    return Ok(());
                                }
                            }
                        }
                    }
                    anyhow::bail!("conflict updating ai_predictions/{}", u.id)
                }
            })
            .buffer_unordered(8)
            .collect::<Vec<_>>()
            .await;
        for r in futs {
            r?;
        }
        Ok(())
    }

    pub async fn apply_prediction_eval_batch(&self, updates: Vec<(Vec<u8>, Vec<u8>, i64, Document)>) -> Result<()> {
        if updates.is_empty() {
            return Ok(());
        }
        let futs = stream::iter(updates)
            .map(|(id_key, old_raw, ver, new_doc)| async move {
                let old_doc: Document = bson::from_slice(&old_raw)?;
                let old_x = prediction_index_entries(&old_doc);
                let new_x = prediction_index_entries(&new_doc);
                let new_raw = bson::to_vec(&new_doc)?;
                let applied = self.cas_update_doc(&self.stats_ks, "ai_predictions", &id_key, ver, &new_raw, &old_x, &new_x, None, Some(prediction_index_entries)).await?;
                if !applied {
                    anyhow::bail!("conflict evaluating prediction");
                }
                Ok::<(), anyhow::Error>(())
            })
            .buffer_unordered(8)
            .collect::<Vec<_>>()
            .await;
        for r in futs {
            r?;
        }
        Ok(())
    }

    // ---------- Patterns storage (ai_patterns, ai_pattern_checks) ----------

    pub async fn upsert_pattern_docs_batch(&self, items: Vec<(String, Document, String)>) -> Result<()> {
        if items.is_empty() {
            return Ok(());
        }
        let keys: Vec<Vec<u8>> = items.iter().map(|(id, _, _)| encode_str_key(id)).collect();
        let prefetched = Arc::new(self.prefetch_docs(&self.stats_ks, "ai_patterns", &keys).await?);
        let futs = stream::iter(items.into_iter().zip(keys))
            .map(|((id, mut set_doc, first_day), id_key)| {
                let prefetched = Arc::clone(&prefetched);
                async move {
                    for attempt in 0..4 {
                        let existing = if attempt == 0 {
                            prefetched.get(&id_key).map(|(r, v)| (r.clone(), *v))
                        } else {
                            self.get_doc_raw(&self.stats_ks, "ai_patterns", &id_key).await?.map(|(r, v, _)| (r, v))
                        };
                        match existing {
                            Some((old_raw, ver)) => {
                                let mut doc: Document = bson::from_slice(&old_raw)?;
                                let old_x = pattern_doc_index_entries(&doc);
                                for (k, v) in &set_doc {
                                    doc.insert(k.clone(), v.clone());
                                }
                                let new_raw = bson::to_vec(&doc)?;
                                if new_raw == old_raw {
                                    return Ok(());
                                }
                                let new_x = pattern_doc_index_entries(&doc);
                                if self.cas_update_doc(&self.stats_ks, "ai_patterns", &id_key, ver, &new_raw, &old_x, &new_x, None, Some(pattern_doc_index_entries)).await? {
                                    return Ok(());
                                }
                            }
                            None => {
                                set_doc.insert("_id", id.clone());
                                set_doc.insert("first", first_day.clone());
                                let new_raw = bson::to_vec(&set_doc)?;
                                let new_x = pattern_doc_index_entries(&set_doc);
                                if self.cas_insert_doc(&self.stats_ks, "ai_patterns", &id_key, &new_raw, &new_x, None, Some(pattern_doc_index_entries)).await? {
                                    return Ok(());
                                }
                            }
                        }
                    }
                    anyhow::bail!("conflict updating ai_patterns/{id}")
                }
            })
            .buffer_unordered(8)
            .collect::<Vec<_>>()
            .await;
        for r in futs {
            r?;
        }
        Ok(())
    }

    pub async fn upsert_pattern_checks_batch(&self, items: Vec<(String, Document)>) -> Result<()> {
        if items.is_empty() {
            return Ok(());
        }
        let keys: Vec<Vec<u8>> = items.iter().map(|(id, _)| encode_str_key(id)).collect();
        let prefetched = Arc::new(self.prefetch_docs(&self.stats_ks, "ai_pattern_checks", &keys).await?);
        let futs = stream::iter(items.into_iter().zip(keys))
            .map(|((_id, doc), id_key)| {
                let prefetched = Arc::clone(&prefetched);
                async move {
                    let new_raw = bson::to_vec(&doc)?;
                    let new_x = pattern_check_index_entries(&doc);
                    let initial = prefetched.get(&id_key).cloned();
                    self.upsert_doc_cas(&self.stats_ks, "ai_pattern_checks", &id_key, &new_raw, &new_x, initial, pattern_check_index_entries).await
                }
            })
            .buffer_unordered(8)
            .collect::<Vec<_>>()
            .await;
        for r in futs {
            r?;
        }
        Ok(())
    }

    pub async fn find_patterns(&self, tid: &str, metal_bson: &str) -> Result<Vec<(String, String, String)>> {
        let ks = &self.stats_ks;
        let c_lo = encode_str_key(metal_bson);
        let c_hi = successor(&c_lo).unwrap_or_else(|| vec![0xFF; 4]);
        let ids = self
            .range_index_ids(ks, "ai_patterns", "tid_1_c_1", encode_str_key(tid), Some(c_lo), Some(c_hi), false, None)
            .await?;
        let docs = self.batch_get_docs(ks, "ai_patterns", &ids).await?;
        let mut out = Vec::with_capacity(docs.len());
        for (_, raw, _) in docs {
            if let Ok(rd) = RawDocument::from_bytes(&raw) {
                let (mut doc_tid, mut doc_c, mut series, mut pid, mut first) = ("", "", "", "", "");
                for elem in rd.iter_elements().flatten() {
                    if let Ok(RawBsonRef::String(s)) = elem.value() {
                        match elem.key() {
                            "tid" => doc_tid = s,
                            "c" => doc_c = s,
                            "series" => series = s,
                            "pid" => pid = s,
                            "first" => first = s,
                            _ => {}
                        }
                    }
                }
                if doc_tid == tid && doc_c == metal_bson {
                    out.push((series.to_string(), pid.to_string(), first.to_string()));
                }
            }
        }
        Ok(out)
    }

    pub async fn find_pattern_checks(&self, tid: &str, metal_bson: &str, after_day: &str) -> Result<Vec<(String, String, String, String, f64)>> {
        let ks = &self.stats_ks;
        let mut c_lo = encode_str_key(metal_bson);
        let c_hi = successor(&c_lo).unwrap_or_else(|| vec![0xFF; 4]);
        c_lo.extend_from_slice(&encode_str_key(after_day));
        let ids = self
            .range_index_ids(ks, "ai_pattern_checks", "tid_1_c_1_day_1", encode_str_key(tid), Some(c_lo), Some(c_hi), true, None)
            .await?;
        let docs = self.batch_get_docs(ks, "ai_pattern_checks", &ids).await?;
        let mut out = Vec::with_capacity(docs.len());
        for (_, raw, _) in docs {
            if let Ok(rd) = RawDocument::from_bytes(&raw) {
                let (mut doc_tid, mut doc_c, mut series, mut pid, mut day, mut status, mut gain) = ("", "", "", "", "", "", 0.0);
                for elem in rd.iter_elements().flatten() {
                    match elem.key() {
                        "tid" => if let Ok(RawBsonRef::String(s)) = elem.value() { doc_tid = s; },
                        "c" => if let Ok(RawBsonRef::String(s)) = elem.value() { doc_c = s; },
                        "series" => if let Ok(RawBsonRef::String(s)) = elem.value() { series = s; },
                        "pid" => if let Ok(RawBsonRef::String(s)) = elem.value() { pid = s; },
                        "day" => if let Ok(RawBsonRef::String(s)) = elem.value() { day = s; },
                        "status" => if let Ok(RawBsonRef::String(s)) = elem.value() { status = s; },
                        "gain" => if let Ok(v) = elem.value() { gain = raw_f64(v); },
                        _ => {}
                    }
                }
                if doc_tid == tid && doc_c == metal_bson && day > after_day {
                    out.push((series.to_string(), pid.to_string(), day.to_string(), status.to_string(), gain));
                }
            }
        }
        out.sort_by(|a, b| a.2.cmp(&b.2));
        Ok(out)
    }

    // ---------- Forecast predictions storage (fc_predictions) ----------

    pub async fn find_fc_pending(&self, tid: &str, metal_bson: &str, today: &str) -> Result<Vec<(Vec<u8>, Vec<u8>, i64, FcPredDoc)>> {
        let ks = &self.stats_ks;
        let mut prefix = encode_str_key(metal_bson);
        prefix.extend_from_slice(&encode_str_key("pending"));
        let mut c_lo = prefix.clone();
        c_lo.push(4);
        let mut c_hi = prefix;
        c_hi.extend_from_slice(&encode_str_key(today));
        let ids = self
            .range_index_ids(ks, "fc_predictions", "tid_1_c_1_st_1_to_1", encode_str_key(tid), Some(c_lo), Some(c_hi), false, None)
            .await?;
        let docs = self.batch_get_docs(ks, "fc_predictions", &ids).await?;
        let mut out = Vec::new();
        for (k, raw, ver) in docs {
            if let Ok(doc) = decode_fc_pred_bson(&raw) {
                if doc.tenant_id == tid && metal_to_bson(&doc.metal) == metal_bson && doc.status == "pending" && doc.to.as_str() < today {
                    out.push((k, raw, ver, doc));
                }
            }
        }
        Ok(out)
    }

    pub async fn find_fc_done(&self, tid: &str, metal_bson: &str, limit: i32) -> Result<Vec<FcPredDoc>> {
        let ks = &self.stats_ks;
        let mut c_lo = encode_str_key(metal_bson);
        c_lo.extend_from_slice(&encode_str_key("done"));
        let c_hi = successor(&c_lo).unwrap_or_else(|| vec![0xFF; 4]);
        let ids = self
            .range_index_ids(ks, "fc_predictions", "tid_1_c_1_st_1_e_at_-1", encode_str_key(tid), Some(c_lo), Some(c_hi), false, Some(limit))
            .await?;
        let docs = self.batch_get_docs(ks, "fc_predictions", &ids).await?;
        let mut out = Vec::with_capacity(docs.len());
        for (_, raw, _) in docs {
            if let Ok(doc) = decode_fc_pred_bson(&raw) {
                if doc.tenant_id == tid && metal_to_bson(&doc.metal) == metal_bson && doc.status == "done" {
                    out.push(doc);
                }
            }
        }
        Ok(out)
    }

    pub async fn count_fc_by_status_hit(&self, tid: &str, metal_bson: &str, status: &str, hit_only: Option<bool>) -> Result<i64> {
        let ks = &self.stats_ks;
        let mut c_lo = encode_str_key(metal_bson);
        if !status.is_empty() {
            c_lo.extend_from_slice(&encode_str_key(status));
            if let Some(hit) = hit_only {
                c_lo.extend_from_slice(&[9u8, u8::from(hit)]);
            }
        }
        let c_hi = successor(&c_lo).unwrap_or_else(|| vec![0xFF; 4]);
        let stmt = self.prep(&format!("SELECT COUNT(*) FROM {ks}.x_fc_predictions WHERE i = ? AND p = ? AND c >= ? AND c < ?")).await?;
        let rows = self
            .session
            .execute_unpaged(&stmt, ("tid_1_c_1_st_1_hit_1", encode_str_key(tid), c_lo, c_hi))
            .await?
            .into_rows_result()?;
        Ok(rows.maybe_first_row::<(i64,)>()?.map(|(c,)| c).unwrap_or(0))
    }

    pub async fn apply_fc_eval_batch(&self, updates: Vec<(Vec<u8>, Vec<u8>, i64, Document)>) -> Result<()> {
        if updates.is_empty() {
            return Ok(());
        }
        let futs = stream::iter(updates)
            .map(|(id_key, old_raw, ver, new_doc)| async move {
                let old_doc: Document = bson::from_slice(&old_raw)?;
                let old_x = fc_pred_index_entries(&old_doc);
                let new_x = fc_pred_index_entries(&new_doc);
                let new_raw = bson::to_vec(&new_doc)?;
                let applied = self.cas_update_doc(&self.stats_ks, "fc_predictions", &id_key, ver, &new_raw, &old_x, &new_x, None, Some(fc_pred_index_entries)).await?;
                if !applied {
                    anyhow::bail!("conflict evaluating forecast prediction");
                }
                Ok::<(), anyhow::Error>(())
            })
            .buffer_unordered(8)
            .collect::<Vec<_>>()
            .await;
        for r in futs {
            r?;
        }
        Ok(())
    }

    pub async fn upsert_fc_pending_batch(&self, items: Vec<(String, Document)>) -> Result<()> {
        if items.is_empty() {
            return Ok(());
        }
        let keys: Vec<Vec<u8>> = items.iter().map(|(id, _)| encode_str_key(id)).collect();
        let prefetched = Arc::new(self.prefetch_docs(&self.stats_ks, "fc_predictions", &keys).await?);
        let futs = stream::iter(items.into_iter().zip(keys))
            .map(|((id, insert_doc), id_key)| {
                let prefetched = Arc::clone(&prefetched);
                async move {
                    for attempt in 0..8 {
                        let existing = if attempt == 0 {
                            prefetched.get(&id_key).map(|(r, v)| (r.clone(), *v))
                        } else {
                            self.get_doc_raw(&self.stats_ks, "fc_predictions", &id_key).await?.map(|(r, v, _)| (r, v))
                        };
                        match existing {
                            Some((old_raw, ver)) => {
                                let mut doc: Document = bson::from_slice(&old_raw)?;
                                if doc.get_str("st").ok() == Some("done") {
                                    return Ok(());
                                }
                                let old_x = fc_pred_index_entries(&doc);
                                for k in ["pred", "low", "high", "raw", "mods"] {
                                    if let Some(v) = insert_doc.get(k) {
                                        doc.insert(k, v.clone());
                                    }
                                }
                                let new_raw = bson::to_vec(&doc)?;
                                if new_raw == old_raw {
                                    return Ok(());
                                }
                                let new_x = fc_pred_index_entries(&doc);
                                if self.cas_update_doc(&self.stats_ks, "fc_predictions", &id_key, ver, &new_raw, &old_x, &new_x, None, Some(fc_pred_index_entries)).await? {
                                    return Ok(());
                                }
                            }
                            None => {
                                let new_raw = bson::to_vec(&insert_doc)?;
                                let new_x = fc_pred_index_entries(&insert_doc);
                                if self.cas_insert_doc(&self.stats_ks, "fc_predictions", &id_key, &new_raw, &new_x, None, Some(fc_pred_index_entries)).await? {
                                    return Ok(());
                                }
                            }
                        }
                        tokio::time::sleep(Duration::from_millis(((attempt + 1) * 5) as u64)).await;
                    }
                    anyhow::bail!("conflict updating fc_predictions/{id}")
                }
            })
            .buffer_unordered(8)
            .collect::<Vec<_>>()
            .await;
        for r in futs {
            r?;
        }
        Ok(())
    }

    // ---------- Internal CAS primitives ----------

    fn col_ttl_secs(col: &str, doc: Option<&Document>) -> Option<i32> {
        let base_ttl = match col {
            "printing_jobs" => 90 * 24 * 3600i64,
            "printing_files" => 2 * 24 * 3600i64,
            "signins" => 30 * 24 * 3600i64,
            _ => return None,
        };
        let Some(d) = doc else {
            return Some(base_ttl as i32);
        };
        let field = if col == "signins" { "at" } else { "c_at" };
        let ts_ms = d.get_datetime(field).ok().map(|dt| dt.timestamp_millis()).unwrap_or_else(|| Utc::now().timestamp_millis());
        let elapsed_s = (Utc::now().timestamp_millis() - ts_ms) / 1000;
        let rem = (base_ttl - elapsed_s).clamp(60, i32::MAX as i64);
        Some(rem as i32)
    }

    fn diff_index_entries(a: &[IndexEntry], b: &[IndexEntry]) -> Vec<IndexEntry> {
        if b.is_empty() {
            return a.to_vec();
        }
        let b_set: FxHashSet<(&str, &[u8], &[u8])> = b.iter().map(|(i, p, c)| (i.as_str(), p.as_slice(), c.as_slice())).collect();
        a.iter()
            .filter(|(i, p, c)| !b_set.contains(&(i.as_str(), p.as_slice(), c.as_slice())))
            .cloned()
            .collect()
    }

    fn diff_unique_entries(a: &[UEntry], b: &[UEntry]) -> Vec<UEntry> {
        if b.is_empty() {
            return a.to_vec();
        }
        let b_set: FxHashSet<(&str, &[u8])> = b.iter().map(|(i, u)| (i.as_str(), u.as_slice())).collect();
        a.iter()
            .filter(|(i, u)| !b_set.contains(&(i.as_str(), u.as_slice())))
            .cloned()
            .collect()
    }

    async fn upsert_doc_cas(
        &self,
        ks: &str,
        col: &str,
        id_key: &[u8],
        new_raw: &[u8],
        new_x: &[IndexEntry],
        initial: Option<(Vec<u8>, i64)>,
        index_fn: fn(&Document) -> Vec<IndexEntry>,
    ) -> Result<()> {
        let ttl = if let Some(d) = bson::from_slice::<Document>(new_raw).ok() {
            Self::col_ttl_secs(col, Some(&d))
        } else {
            Self::col_ttl_secs(col, None)
        };
        let new_doc_opt = bson::from_slice::<Document>(new_raw).ok();
        for attempt in 0..8 {
            let existing = if attempt == 0 && initial.is_some() {
                initial.clone()
            } else {
                self.get_doc_raw(ks, col, id_key).await?.map(|(r, v, _)| (r, v))
            };
            match existing {
                Some((old_raw, ver)) => {
                    let same = old_raw == new_raw
                        || new_doc_opt.as_ref().is_some_and(|nd| {
                            bson::from_slice::<Document>(&old_raw).ok().is_some_and(|od| od == *nd)
                        });
                    if same {
                        return Ok(());
                    }
                    let old_doc: Document = bson::from_slice(&old_raw)?;
                    let old_x = index_fn(&old_doc);
                    if self.cas_update_doc(ks, col, id_key, ver, new_raw, &old_x, new_x, ttl, Some(index_fn)).await? {
                        return Ok(());
                    }
                }
                None => {
                    if self.cas_insert_doc(ks, col, id_key, new_raw, new_x, ttl, Some(index_fn)).await? {
                        return Ok(());
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(((attempt + 1) * 5) as u64)).await;
        }
        anyhow::bail!("conflict updating {col}")
    }

    #[allow(clippy::too_many_arguments)]
    async fn cas_insert_doc(
        &self,
        ks: &str,
        col: &str,
        id_key: &[u8],
        new_raw: &[u8],
        new_x: &[IndexEntry],
        ttl_secs: Option<i32>,
        alt_idx_fn: Option<fn(&Document) -> Vec<IndexEntry>>,
    ) -> Result<bool> {
        self.mutate_x_entries(ks, col, id_key, new_x, false, ttl_secs).await?;
        let applied = match ttl_secs.filter(|&t| t > 0) {
            Some(ttl) => {
                let stmt = self.prep(&format!("INSERT INTO {ks}.d_{col} (k, doc, v, lk) VALUES (?, ?, ?, ?) IF NOT EXISTS USING TTL ?")).await?;
                lwt_applied(self.session.execute_unpaged(&stmt, (id_key, new_raw, 1i64, "", ttl)).await?.into_rows_result()?)
            }
            None => {
                let stmt = self.prep(&format!("INSERT INTO {ks}.d_{col} (k, doc, v, lk) VALUES (?, ?, ?, ?) IF NOT EXISTS")).await?;
                lwt_applied(self.session.execute_unpaged(&stmt, (id_key, new_raw, 1i64, "")).await?.into_rows_result()?)
            }
        };
        if !applied {
            let safe_del = self.filter_unneeded_x(ks, col, id_key, new_x, alt_idx_fn).await;
            let _ = self.mutate_x_entries(ks, col, id_key, &safe_del, true, None).await;
        }
        Ok(applied)
    }

    async fn filter_unneeded_x(
        &self,
        ks: &str,
        col: &str,
        id_key: &[u8],
        candidates: &[IndexEntry],
        alt_idx_fn: Option<fn(&Document) -> Vec<IndexEntry>>,
    ) -> Vec<IndexEntry> {
        if candidates.is_empty() {
            return Vec::new();
        }
        let Ok(Some((win_raw, _, _))) = self.get_doc_raw(ks, col, id_key).await else {
            return candidates.to_vec();
        };
        let Ok(win_doc) = bson::from_slice::<Document>(&win_raw) else {
            return candidates.to_vec();
        };
        let win_x = match alt_idx_fn {
            Some(f) => f(&win_doc),
            None => build_doc_indexes(col, &win_doc, id_key).0,
        };
        Self::diff_index_entries(candidates, &win_x)
    }

    #[allow(clippy::too_many_arguments)]
    async fn cas_update_doc(
        &self,
        ks: &str,
        col: &str,
        id_key: &[u8],
        expect_ver: i64,
        new_raw: &[u8],
        old_x: &[IndexEntry],
        new_x: &[IndexEntry],
        ttl_secs: Option<i32>,
        alt_idx_fn: Option<fn(&Document) -> Vec<IndexEntry>>,
    ) -> Result<bool> {
        let to_add = Self::diff_index_entries(new_x, old_x);
        let to_del = Self::diff_index_entries(old_x, new_x);
        if !to_add.is_empty() {
            self.mutate_x_entries(ks, col, id_key, &to_add, false, ttl_secs).await?;
        }
        let res = match ttl_secs.filter(|&t| t > 0) {
            Some(ttl) => {
                let stmt = self.prep(&format!("UPDATE {ks}.d_{col} USING TTL ? SET doc = ?, v = ?, lk = '' WHERE k = ? IF v = ? AND lk = ''")).await?;
                self.session.execute_unpaged(&stmt, (ttl, new_raw, expect_ver + 1, id_key, expect_ver)).await
            }
            None => {
                let stmt = self.prep(&format!("UPDATE {ks}.d_{col} SET doc = ?, v = ?, lk = '' WHERE k = ? IF v = ? AND lk = ''")).await?;
                self.session.execute_unpaged(&stmt, (new_raw, expect_ver + 1, id_key, expect_ver)).await
            }
        };
        let res = match res {
            Ok(r) => r.into_rows_result()?,
            Err(e) => {
                if !to_add.is_empty() {
                    let safe_del = self.filter_unneeded_x(ks, col, id_key, &to_add, alt_idx_fn).await;
                    let _ = self.mutate_x_entries(ks, col, id_key, &safe_del, true, None).await;
                }
                return Err(e.into());
            }
        };
        let applied = lwt_applied(res);
        if applied {
            if !to_del.is_empty() {
                let _ = self.mutate_x_entries(ks, col, id_key, &to_del, true, None).await;
            }
        } else if !to_add.is_empty() {
            let safe_del = self.filter_unneeded_x(ks, col, id_key, &to_add, alt_idx_fn).await;
            let _ = self.mutate_x_entries(ks, col, id_key, &safe_del, true, None).await;
        }
        Ok(applied)
    }

    async fn mutate_x_entries(
        &self,
        ks: &str,
        col: &str,
        id_key: &[u8],
        entries: &[IndexEntry],
        delete: bool,
        ttl_secs: Option<i32>,
    ) -> Result<()> {
        if entries.is_empty() {
            return Ok(());
        }
        let ttl = ttl_secs.filter(|&t| t > 0 && !delete);
        let cql = if delete {
            format!("DELETE FROM {ks}.x_{col} WHERE i = ? AND p = ? AND c = ? AND id = ?")
        } else if ttl.is_some() {
            format!("INSERT INTO {ks}.x_{col} (i, p, c, id) VALUES (?, ?, ?, ?) USING TTL ?")
        } else {
            format!("INSERT INTO {ks}.x_{col} (i, p, c, id) VALUES (?, ?, ?, ?)")
        };
        let stmt = self.prep(&cql).await?;
        let exec_chunk = |chunk: Vec<IndexEntry>| {
            let session = Arc::clone(&self.session);
            let stmt = stmt.clone();
            let id_key = id_key.to_vec();
            async move {
                if chunk.len() == 1 {
                    let (i, p, c) = &chunk[0];
                    if let Some(t) = ttl {
                        session.execute_unpaged(&stmt, (i.as_str(), p.as_slice(), c.as_slice(), id_key.as_slice(), t)).await?;
                    } else {
                        session.execute_unpaged(&stmt, (i.as_str(), p.as_slice(), c.as_slice(), id_key.as_slice())).await?;
                    }
                    return Ok::<(), anyhow::Error>(());
                }
                let mut batch = Batch::new(BatchType::Unlogged);
                batch.set_consistency(Consistency::LocalQuorum);
                if let Some(t) = ttl {
                    let mut values = Vec::with_capacity(chunk.len());
                    for (i, p, c) in &chunk {
                        batch.append_statement(stmt.clone());
                        values.push((i.as_str(), p.as_slice(), c.as_slice(), id_key.as_slice(), t));
                    }
                    session.batch(&batch, values).await?;
                } else {
                    let mut values = Vec::with_capacity(chunk.len());
                    for (i, p, c) in &chunk {
                        batch.append_statement(stmt.clone());
                        values.push((i.as_str(), p.as_slice(), c.as_slice(), id_key.as_slice()));
                    }
                    session.batch(&batch, values).await?;
                }
                Ok::<(), anyhow::Error>(())
            }
        };

        if entries.len() <= 32 {
            return exec_chunk(entries.to_vec()).await;
        }
        // Group by (i, p) and chunk <= 32 rows per partition to stay well below Scylla batch limits.
        let mut by_part: FxHashMap<(&str, &[u8]), Vec<IndexEntry>> = FxHashMap::default();
        for e in entries {
            by_part.entry((e.0.as_str(), e.1.as_slice())).or_default().push(e.clone());
        }
        let mut chunks: Vec<Vec<IndexEntry>> = Vec::new();
        for (_, grp) in by_part {
            for c in grp.chunks(32) {
                chunks.push(c.to_vec());
            }
        }
        let results: Vec<Result<()>> = stream::iter(chunks)
            .map(exec_chunk)
            .buffer_unordered(8)
            .collect()
            .await;
        for r in results {
            r?;
        }
        Ok(())
    }

    // ---------- Generic Go-compatible docdb CRUD & index query API ----------

    pub async fn get_doc(&self, ks: &str, col: &str, id: &str) -> Result<Option<(Document, i64)>> {
        let Some((raw, ver, _)) = self.get_doc_raw(ks, col, &encode_str_key(id)).await? else {
            return Ok(None);
        };
        Ok(Some((bson::from_slice(&raw)?, ver)))
    }

    pub async fn insert_doc(&self, ks: &str, col: &str, id: &str, doc: &Document) -> Result<()> {
        let id_key = encode_str_key(id);
        let raw = bson::to_vec(doc)?;
        let (xs, us) = build_doc_indexes(col, doc, &id_key);
        let ttl = Self::col_ttl_secs(col, Some(doc));
        let mut locked_u: Vec<UEntry> = Vec::with_capacity(us.len());
        for (idx_name, uk) in &us {
            match self.acquire_unique(ks, col, idx_name, uk, &id_key, ttl).await {
                Ok(true) => locked_u.push((idx_name.clone(), uk.clone())),
                Ok(false) => {
                    self.release_uniques(ks, col, &locked_u, &id_key).await;
                    anyhow::bail!("duplicate key error on {col}.{idx_name}");
                }
                Err(e) => {
                    self.release_uniques(ks, col, &locked_u, &id_key).await;
                    return Err(e);
                }
            }
        }
        if let Err(e) = self.mutate_x_entries(ks, col, &id_key, &xs, false, ttl).await {
            self.release_uniques(ks, col, &locked_u, &id_key).await;
            return Err(e);
        }
        let ins_res = match ttl.filter(|&t| t > 0) {
            Some(t) => {
                let stmt = self.prep(&format!("INSERT INTO {ks}.d_{col} (k, doc, v, lk) VALUES (?, ?, ?, ?) IF NOT EXISTS USING TTL ?")).await?;
                self.session.execute_unpaged(&stmt, (id_key.as_slice(), raw.as_slice(), 1i64, "", t)).await
            }
            None => {
                let stmt = self.prep(&format!("INSERT INTO {ks}.d_{col} (k, doc, v, lk) VALUES (?, ?, ?, ?) IF NOT EXISTS")).await?;
                self.session.execute_unpaged(&stmt, (id_key.as_slice(), raw.as_slice(), 1i64, "")).await
            }
        };
        let applied = match ins_res {
            Ok(r) => lwt_applied(r.into_rows_result()?),
            Err(e) => {
                let safe_del = self.filter_unneeded_x(ks, col, &id_key, &xs, None).await;
                let _ = self.mutate_x_entries(ks, col, &id_key, &safe_del, true, None).await;
                self.release_uniques(ks, col, &locked_u, &id_key).await;
                return Err(e.into());
            }
        };
        if !applied {
            let safe_del = self.filter_unneeded_x(ks, col, &id_key, &xs, None).await;
            let _ = self.mutate_x_entries(ks, col, &id_key, &safe_del, true, None).await;
            self.release_uniques(ks, col, &locked_u, &id_key).await;
            anyhow::bail!("duplicate key error on {col}._id");
        }
        Ok(())
    }

    /// Direct non-LWT insert for append-only fresh-UUID documents (e.g. `audit`, `notices`).
    pub async fn insert_doc_append(&self, ks: &str, col: &str, id: &str, doc: &Document) -> Result<()> {
        let id_key = encode_str_key(id);
        let raw = bson::to_vec(doc)?;
        let (xs, _) = build_doc_indexes(col, doc, &id_key);
        let ttl = Self::col_ttl_secs(col, Some(doc));
        self.mutate_x_entries(ks, col, &id_key, &xs, false, ttl).await?;
        match ttl.filter(|&t| t > 0) {
            Some(t) => {
                let stmt = self.prep(&format!("INSERT INTO {ks}.d_{col} (k, doc, v, lk) VALUES (?, ?, ?, ?) USING TTL ?")).await?;
                self.session.execute_unpaged(&stmt, (id_key.as_slice(), raw.as_slice(), 1i64, "", t)).await?;
            }
            None => {
                let stmt = self.prep(&format!("INSERT INTO {ks}.d_{col} (k, doc, v, lk) VALUES (?, ?, ?, ?)")).await?;
                self.session.execute_unpaged(&stmt, (id_key.as_slice(), raw.as_slice(), 1i64, "")).await?;
            }
        }
        Ok(())
    }

    pub async fn replace_doc_cas(&self, ks: &str, col: &str, id: &str, expect_ver: i64, old_doc: &Document, new_doc: &Document) -> Result<bool> {
        let id_key = encode_str_key(id);
        let (old_x, old_u) = build_doc_indexes(col, old_doc, &id_key);
        let (new_x, new_u) = build_doc_indexes(col, new_doc, &id_key);
        let add_u = Self::diff_unique_entries(&new_u, &old_u);
        let del_u = Self::diff_unique_entries(&old_u, &new_u);
        let ttl = Self::col_ttl_secs(col, Some(new_doc));
        let mut locked_u: Vec<UEntry> = Vec::with_capacity(add_u.len());
        for (idx_name, uk) in &add_u {
            match self.acquire_unique(ks, col, idx_name, uk, &id_key, ttl).await {
                Ok(true) => locked_u.push((idx_name.clone(), uk.clone())),
                Ok(false) => {
                    self.release_uniques(ks, col, &locked_u, &id_key).await;
                    anyhow::bail!("duplicate key error on {col}.{idx_name}");
                }
                Err(e) => {
                    self.release_uniques(ks, col, &locked_u, &id_key).await;
                    return Err(e);
                }
            }
        }
        let new_raw = match bson::to_vec(new_doc) {
            Ok(r) => r,
            Err(e) => {
                self.release_uniques(ks, col, &locked_u, &id_key).await;
                return Err(e.into());
            }
        };
        let applied = match self.cas_update_doc(ks, col, &id_key, expect_ver, &new_raw, &old_x, &new_x, ttl, None).await {
            Ok(a) => a,
            Err(e) => {
                self.release_uniques(ks, col, &locked_u, &id_key).await;
                return Err(e);
            }
        };
        if applied {
            if !del_u.is_empty() {
                self.release_uniques(ks, col, &del_u, &id_key).await;
            }
        } else {
            self.release_uniques(ks, col, &locked_u, &id_key).await;
        }
        Ok(applied)
    }

    pub async fn update_doc_with<F, R>(&self, ks: &str, col: &str, id: &str, mut f: F) -> Result<Option<(Document, Document, R)>>
    where
        F: FnMut(&Document) -> Result<Option<(Document, R)>>,
    {
        for _ in 0..10 {
            let Some((old_doc, ver)) = self.get_doc(ks, col, id).await? else {
                return Ok(None);
            };
            let Some((new_doc, out)) = f(&old_doc)? else {
                return Ok(None);
            };
            if self.replace_doc_cas(ks, col, id, ver, &old_doc, &new_doc).await? {
                return Ok(Some((old_doc, new_doc, out)));
            }
        }
        anyhow::bail!("conflict updating {col}/{id}; try again")
    }

    pub async fn upsert_doc_with<F, R>(&self, ks: &str, col: &str, id: &str, mut f: F) -> Result<Option<(Document, R)>>
    where
        F: FnMut(Option<&Document>) -> Result<Option<(Document, R)>>,
    {
        for _ in 0..10 {
            match self.get_doc(ks, col, id).await? {
                Some((old_doc, ver)) => {
                    let Some((new_doc, out)) = f(Some(&old_doc))? else {
                        return Ok(None);
                    };
                    if self.replace_doc_cas(ks, col, id, ver, &old_doc, &new_doc).await? {
                        return Ok(Some((new_doc, out)));
                    }
                }
                None => {
                    let Some((new_doc, out)) = f(None)? else {
                        return Ok(None);
                    };
                    match self.insert_doc(ks, col, id, &new_doc).await {
                        Ok(()) => return Ok(Some((new_doc, out))),
                        Err(e) if e.to_string().contains("duplicate key error") => continue,
                        Err(e) => return Err(e),
                    }
                }
            }
        }
        anyhow::bail!("conflict upserting {col}/{id}; try again")
    }

    pub async fn delete_doc(&self, ks: &str, col: &str, id: &str) -> Result<Option<Document>> {
        let id_key = encode_str_key(id);
        let stmt = self.prep(&format!("DELETE FROM {ks}.d_{col} WHERE k = ? IF v = ? AND lk = ''")).await?;
        for attempt in 0..10 {
            let Some((raw, ver, lk)) = self.get_doc_raw(ks, col, &id_key).await? else {
                return Ok(None);
            };
            if !lk.is_empty() {
                tokio::time::sleep(Duration::from_millis(((attempt + 1) * 10) as u64)).await;
                continue;
            }
            let doc: Document = bson::from_slice(&raw)?;
            let res = self.session.execute_unpaged(&stmt, (id_key.as_slice(), ver)).await?.into_rows_result()?;
            if lwt_applied(res) {
                let (xs, us) = build_doc_indexes(col, &doc, &id_key);
                if !xs.is_empty() {
                    let _ = self.mutate_x_entries(ks, col, &id_key, &xs, true, None).await;
                }
                if !us.is_empty() {
                    self.release_uniques(ks, col, &us, &id_key).await;
                }
                return Ok(Some(doc));
            }
            tokio::time::sleep(Duration::from_millis(((attempt + 1) * 5) as u64)).await;
        }
        anyhow::bail!("conflict deleting {col}/{id}; try again")
    }

    async fn acquire_unique(
        &self,
        ks: &str,
        col: &str,
        idx_name: &str,
        uk: &[u8],
        id_key: &[u8],
        ttl_secs: Option<i32>,
    ) -> Result<bool> {
        let rows = match ttl_secs.filter(|&t| t > 0) {
            Some(ttl) => {
                let ins = self.prep(&format!("INSERT INTO {ks}.u_{col} (i, k, id) VALUES (?, ?, ?) IF NOT EXISTS USING TTL ?")).await?;
                self.session.execute_unpaged(&ins, (idx_name, uk, id_key, ttl)).await?.into_rows_result()?
            }
            None => {
                let ins = self.prep(&format!("INSERT INTO {ks}.u_{col} (i, k, id) VALUES (?, ?, ?) IF NOT EXISTS")).await?;
                self.session.execute_unpaged(&ins, (idx_name, uk, id_key)).await?.into_rows_result()?
            }
        };
        if lwt_applied(rows) {
            return Ok(true);
        }
        let sel_cql = format!("SELECT id FROM {ks}.u_{col} WHERE i = ? AND k = ?");
        let mut sel = if let Some(s) = self.stmts.get(&format!("serial:{sel_cql}")) {
            s.clone()
        } else {
            let mut s = self.session.prepare(sel_cql.as_str()).await?;
            s.set_consistency(Consistency::LocalQuorum);
            s.set_serial_consistency(Some(SerialConsistency::LocalSerial));
            self.stmts.insert(format!("serial:{sel_cql}"), s.clone());
            s
        };
        let _ = &mut sel;
        let r = self.session.execute_unpaged(&sel, (idx_name, uk)).await?.into_rows_result()?;
        Ok(r.maybe_first_row::<(Vec<u8>,)>()?.is_some_and(|(cur_id,)| cur_id == id_key))
    }

    async fn release_uniques(&self, ks: &str, col: &str, entries: &[UEntry], id_key: &[u8]) {
        if entries.is_empty() {
            return;
        }
        let Ok(stmt) = self.prep(&format!("DELETE FROM {ks}.u_{col} WHERE i = ? AND k = ? IF id = ?")).await else {
            return;
        };
        if entries.len() == 1 {
            let (idx_name, uk) = &entries[0];
            let _ = self.session.execute_unpaged(&stmt, (idx_name.as_str(), uk.as_slice(), id_key)).await;
            return;
        }
        stream::iter(entries.iter())
            .for_each_concurrent(8, |(idx_name, uk)| {
                let session = Arc::clone(&self.session);
                let stmt = stmt.clone();
                async move {
                    let _ = session.execute_unpaged(&stmt, (idx_name.as_str(), uk.as_slice(), id_key)).await;
                }
            })
            .await;
    }

    pub async fn find_one_unique(&self, ks: &str, col: &str, idx_name: &str, uk: &[u8]) -> Result<Option<(Document, i64)>> {
        let stmt = self.prep(&format!("SELECT id FROM {ks}.u_{col} WHERE i = ? AND k = ?")).await?;
        let rows = self.session.execute_unpaged(&stmt, (idx_name, uk)).await?.into_rows_result()?;
        let Some((id_key,)) = rows.maybe_first_row::<(Vec<u8>,)>()? else {
            return Ok(None);
        };
        let Some((raw, ver, _)) = self.get_doc_raw(ks, col, &id_key).await? else {
            return Ok(None);
        };
        Ok(Some((bson::from_slice(&raw)?, ver)))
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn query_idx_ids(
        &self,
        ks: &str,
        col: &str,
        idx_name: &str,
        p: Vec<u8>,
        c_lo: Option<Vec<u8>>,
        c_hi: Option<Vec<u8>>,
        lo_strict: bool,
        reverse: bool,
        limit: Option<i32>,
    ) -> Result<Vec<Vec<u8>>> {
        let mut cql = format!("SELECT id FROM {ks}.x_{col} WHERE i = ? AND p = ?");
        let mut has_lo = false;
        let mut has_hi = false;
        if c_lo.is_some() {
            cql.push_str(if lo_strict { " AND c > ?" } else { " AND c >= ?" });
            has_lo = true;
        }
        if c_hi.is_some() {
            cql.push_str(" AND c < ?");
            has_hi = true;
        }
        if reverse {
            cql.push_str(" ORDER BY c DESC, id DESC");
        }
        if limit.is_some() {
            cql.push_str(" LIMIT ?");
        }
        let stmt = self.prep(&cql).await?;
        let mut ids = Vec::new();
        let mut seen = FxHashSet::default();
        if let Some(lim) = limit {
            let rows = match (has_lo, has_hi) {
                (false, false) => self.session.execute_unpaged(&stmt, (idx_name, p, lim)).await?.into_rows_result()?,
                (true, false) => self.session.execute_unpaged(&stmt, (idx_name, p, c_lo.unwrap(), lim)).await?.into_rows_result()?,
                (false, true) => self.session.execute_unpaged(&stmt, (idx_name, p, c_hi.unwrap(), lim)).await?.into_rows_result()?,
                (true, true) => self.session.execute_unpaged(&stmt, (idx_name, p, c_lo.unwrap(), c_hi.unwrap(), lim)).await?.into_rows_result()?,
            };
            ids.reserve(rows.rows_num());
            seen.reserve(rows.rows_num());
            for row in rows.rows::<(Vec<u8>,)>()? {
                let (id,) = row?;
                if seen.insert(id.clone()) {
                    ids.push(id);
                }
            }
        } else {
            let pager = match (has_lo, has_hi) {
                (false, false) => self.session.execute_iter(stmt, (idx_name, p)).await?,
                (true, false) => self.session.execute_iter(stmt, (idx_name, p, c_lo.unwrap())).await?,
                (false, true) => self.session.execute_iter(stmt, (idx_name, p, c_hi.unwrap())).await?,
                (true, true) => self.session.execute_iter(stmt, (idx_name, p, c_lo.unwrap(), c_hi.unwrap())).await?,
            };
            let mut stream = pager.rows_stream::<(Vec<u8>,)>()?;
            while let Some(row) = stream.next().await {
                let (id,) = row?;
                if seen.insert(id.clone()) {
                    ids.push(id);
                }
            }
        }
        Ok(ids)
    }

    #[allow(clippy::too_many_arguments)]
    async fn query_idx_c_ids(
        &self,
        ks: &str,
        col: &str,
        idx_name: &str,
        p: Vec<u8>,
        c_lo: Option<Vec<u8>>,
        c_hi: Option<Vec<u8>>,
        reverse: bool,
        limit: Option<i32>,
    ) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
        let mut cql = format!("SELECT c, id FROM {ks}.x_{col} WHERE i = ? AND p = ?");
        let has_lo = c_lo.is_some();
        let has_hi = c_hi.is_some();
        if has_lo { cql.push_str(" AND c >= ?"); }
        if has_hi { cql.push_str(" AND c < ?"); }
        if reverse { cql.push_str(" ORDER BY c DESC, id DESC"); }
        if limit.is_some() { cql.push_str(" LIMIT ?"); }
        let stmt = self.prep(&cql).await?;
        let mut pairs = Vec::new();
        if let Some(lim) = limit {
            let rows = match (has_lo, has_hi) {
                (false, false) => self.session.execute_unpaged(&stmt, (idx_name, p, lim)).await?.into_rows_result()?,
                (true, false) => self.session.execute_unpaged(&stmt, (idx_name, p, c_lo.unwrap(), lim)).await?.into_rows_result()?,
                (false, true) => self.session.execute_unpaged(&stmt, (idx_name, p, c_hi.unwrap(), lim)).await?.into_rows_result()?,
                (true, true) => self.session.execute_unpaged(&stmt, (idx_name, p, c_lo.unwrap(), c_hi.unwrap(), lim)).await?.into_rows_result()?,
            };
            pairs.reserve(rows.rows_num());
            for row in rows.rows::<(Vec<u8>, Vec<u8>)>()? {
                pairs.push(row?);
            }
        } else {
            let pager = match (has_lo, has_hi) {
                (false, false) => self.session.execute_iter(stmt, (idx_name, p)).await?,
                (true, false) => self.session.execute_iter(stmt, (idx_name, p, c_lo.unwrap())).await?,
                (false, true) => self.session.execute_iter(stmt, (idx_name, p, c_hi.unwrap())).await?,
                (true, true) => self.session.execute_iter(stmt, (idx_name, p, c_lo.unwrap(), c_hi.unwrap())).await?,
            };
            let mut stream = pager.rows_stream::<(Vec<u8>, Vec<u8>)>()?;
            while let Some(row) = stream.next().await {
                pairs.push(row?);
            }
        }
        Ok(pairs)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn query_idx_docs_bucketed_ex(
        &self,
        ks: &str,
        col: &str,
        idx_name: &str,
        c_lo: Option<Vec<u8>>,
        c_hi: Option<Vec<u8>>,
        reverse: bool,
        total_limit: Option<usize>,
    ) -> Result<Vec<(Document, i64)>> {
        let per_bucket = total_limit.map(|l| l.min(i32::MAX as usize) as i32);
        let futs = (0u8..8u8).map(|b| {
            let c_lo = c_lo.clone();
            let c_hi = c_hi.clone();
            async move {
                self.query_idx_c_ids(ks, col, idx_name, vec![b], c_lo, c_hi, reverse, per_bucket).await
            }
        });
        let lists = futures::future::join_all(futs).await;
        let mut all_pairs: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
        for res in lists {
            all_pairs.extend(res?);
        }
        if reverse {
            all_pairs.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
        } else {
            all_pairs.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        }
        let mut ids = Vec::new();
        let mut seen = FxHashSet::default();
        for (_, id) in all_pairs {
            if seen.insert(id.clone()) {
                ids.push(id);
                if let Some(lim) = total_limit {
                    if ids.len() >= lim {
                        break;
                    }
                }
            }
        }
        let rows = self.batch_get_docs(ks, col, &ids).await?;
        let mut out = Vec::with_capacity(rows.len());
        for (_, raw, ver) in rows {
            if let Ok(doc) = bson::from_slice::<Document>(&raw) {
                out.push((doc, ver));
            }
        }
        Ok(out)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn query_idx_docs(
        &self,
        ks: &str,
        col: &str,
        idx_name: &str,
        p: Vec<u8>,
        c_lo: Option<Vec<u8>>,
        c_hi: Option<Vec<u8>>,
        lo_strict: bool,
        reverse: bool,
        limit: Option<i32>,
    ) -> Result<Vec<(Document, i64)>> {
        let ids = self.query_idx_ids(ks, col, idx_name, p, c_lo, c_hi, lo_strict, reverse, limit).await?;
        let rows = self.batch_get_docs(ks, col, &ids).await?;
        let mut out = Vec::with_capacity(rows.len());
        for (_, raw, ver) in rows {
            if let Ok(doc) = bson::from_slice::<Document>(&raw) {
                out.push((doc, ver));
            }
        }
        Ok(out)
    }

    pub async fn query_idx_docs_bucketed(
        &self,
        ks: &str,
        col: &str,
        idx_name: &str,
        c_lo: Option<Vec<u8>>,
        c_hi: Option<Vec<u8>>,
        limit_per_bucket: Option<i32>,
    ) -> Result<Vec<(Document, i64)>> {
        let futs = (0u8..8u8).map(|b| {
            let c_lo = c_lo.clone();
            let c_hi = c_hi.clone();
            async move {
                self.query_idx_ids(ks, col, idx_name, vec![b], c_lo, c_hi, false, false, limit_per_bucket).await
            }
        });
        let lists = futures::future::join_all(futs).await;
        let mut ids = Vec::new();
        let mut seen = FxHashSet::default();
        for res in lists {
            for id in res? {
                if seen.insert(id.clone()) {
                    ids.push(id);
                }
            }
        }
        let rows = self.batch_get_docs(ks, col, &ids).await?;
        let mut out = Vec::with_capacity(rows.len());
        for (_, raw, ver) in rows {
            if let Ok(doc) = bson::from_slice::<Document>(&raw) {
                out.push((doc, ver));
            }
        }
        Ok(out)
    }

    pub async fn count_idx(&self, ks: &str, col: &str, idx_name: &str, p: Vec<u8>, c_lo: Option<Vec<u8>>, c_hi: Option<Vec<u8>>) -> Result<i64> {
        let mut cql = format!("SELECT COUNT(*) FROM {ks}.x_{col} WHERE i = ? AND p = ?");
        let has_lo = c_lo.is_some();
        let has_hi = c_hi.is_some();
        if has_lo { cql.push_str(" AND c >= ?"); }
        if has_hi { cql.push_str(" AND c < ?"); }
        let stmt = self.prep(&cql).await?;
        let rows = match (has_lo, has_hi) {
            (false, false) => self.session.execute_unpaged(&stmt, (idx_name, p)).await?.into_rows_result()?,
            (true, false) => self.session.execute_unpaged(&stmt, (idx_name, p, c_lo.unwrap())).await?.into_rows_result()?,
            (false, true) => self.session.execute_unpaged(&stmt, (idx_name, p, c_hi.unwrap())).await?.into_rows_result()?,
            (true, true) => self.session.execute_unpaged(&stmt, (idx_name, p, c_lo.unwrap(), c_hi.unwrap())).await?.into_rows_result()?,
        };
        Ok(rows.maybe_first_row::<(i64,)>()?.map(|(c,)| c).unwrap_or(0))
    }

    pub async fn find_docs_by_tid(&self, ks: &str, col: &str, tid: &str) -> Result<Vec<(Document, i64)>> {
        let rows = self.find_by_tid(ks, col, tid).await?;
        let mut out = Vec::with_capacity(rows.len());
        for (_, raw, ver) in rows {
            if let Ok(doc) = bson::from_slice::<Document>(&raw) {
                out.push((doc, ver));
            }
        }
        Ok(out)
    }

    /// Streams every live document in a collection table (`d_<col>`) in chunks without accumulating an unbounded Vec.
    pub async fn stream_col_docs_with<F>(&self, ks: &str, col: &str, mut f: F) -> Result<()>
    where
        F: FnMut(Document, i64) -> Result<()>,
    {
        let stmt = self.prep(&format!("SELECT doc, v FROM {ks}.d_{col}")).await?;
        let pager = self.session.execute_iter(stmt, &[]).await?;
        let mut stream = pager.rows_stream::<(Vec<u8>, i64)>()?;
        while let Some(row) = stream.next().await {
            let (raw, ver) = row?;
            if raw.is_empty() {
                continue;
            }
            if let Ok(doc) = bson::from_slice::<Document>(&raw) {
                f(doc, ver)?;
            }
        }
        Ok(())
    }

    /// Async-callback variant of `stream_col_docs_with` for streaming directly into bounded channels.
    pub async fn stream_col_docs_async<F, Fut>(&self, ks: &str, col: &str, mut f: F) -> Result<()>
    where
        F: FnMut(Document, i64) -> Fut,
        Fut: std::future::Future<Output = Result<()>>,
    {
        let stmt = self.prep(&format!("SELECT doc, v FROM {ks}.d_{col}")).await?;
        let pager = self.session.execute_iter(stmt, &[]).await?;
        let mut stream = pager.rows_stream::<(Vec<u8>, i64)>()?;
        while let Some(row) = stream.next().await {
            let (raw, ver) = row?;
            if raw.is_empty() {
                continue;
            }
            if let Ok(doc) = bson::from_slice::<Document>(&raw) {
                f(doc, ver).await?;
            }
        }
        Ok(())
    }
    pub async fn scan_col_docs(&self, ks: &str, col: &str) -> Result<Vec<(Document, i64)>> {
        let mut out = Vec::new();
        self.stream_col_docs_with(ks, col, |doc, ver| {
            out.push((doc, ver));
            Ok(())
        }).await?;
        Ok(out)
    }

    /// Removes every row and index entry from a collection (used exclusively during full backup restore).
    pub async fn clear_col(&self, ks: &str, col: &str) -> Result<()> {
        for pfx in ["d_", "x_", "u_"] {
            let cql = format!("TRUNCATE TABLE {ks}.{pfx}{col}");
            self.session.query_unpaged(cql, &[]).await?;
        }
        Ok(())
    }

    /// Writes a document and its index/unique entries directly without version checking (used exclusively by backup restore after truncate).
    pub async fn upsert_doc_unchecked(&self, ks: &str, col: &str, id: &str, doc: &Document) -> Result<()> {
        let id_key = encode_str_key(id);
        let raw = bson::to_vec(doc)?;
        let (xs, us) = build_doc_indexes(col, doc, &id_key);
        let ttl = Self::col_ttl_secs(col, Some(doc));
        self.mutate_x_entries(ks, col, &id_key, &xs, false, ttl).await?;
        for (idx_name, uk) in &us {
            match ttl.filter(|&t| t > 0) {
                Some(t) => {
                    let stmt = self.prep(&format!("INSERT INTO {ks}.u_{col} (i, k, id) VALUES (?, ?, ?) USING TTL ?")).await?;
                    self.session.execute_unpaged(&stmt, (idx_name.as_str(), uk.as_slice(), id_key.as_slice(), t)).await?;
                }
                None => {
                    let stmt = self.prep(&format!("INSERT INTO {ks}.u_{col} (i, k, id) VALUES (?, ?, ?)")).await?;
                    self.session.execute_unpaged(&stmt, (idx_name.as_str(), uk.as_slice(), id_key.as_slice())).await?;
                }
            }
        }
        match ttl.filter(|&t| t > 0) {
            Some(t) => {
                let stmt = self.prep(&format!("INSERT INTO {ks}.d_{col} (k, doc, v, lk) VALUES (?, ?, ?, ?) USING TTL ?")).await?;
                self.session.execute_unpaged(&stmt, (id_key.as_slice(), raw.as_slice(), 1i64, "", t)).await?;
            }
            None => {
                let stmt = self.prep(&format!("INSERT INTO {ks}.d_{col} (k, doc, v, lk) VALUES (?, ?, ?, ?)")).await?;
                self.session.execute_unpaged(&stmt, (id_key.as_slice(), raw.as_slice(), 1i64, "")).await?;
            }
        }
        Ok(())
    }

    /// Ensures the document, index, and unique tables exist for a collection (no-op if already present).
    pub async fn ensure_col(&self, ks: &str, col: &str) -> Result<()> {
        for cql in [
            format!("CREATE TABLE IF NOT EXISTS {ks}.d_{col} (k blob PRIMARY KEY, doc blob, v bigint, lk text)"),
            format!("CREATE TABLE IF NOT EXISTS {ks}.x_{col} (i text, p blob, c blob, id blob, PRIMARY KEY ((i, p), c, id))"),
            format!("CREATE TABLE IF NOT EXISTS {ks}.u_{col} (i text, k blob, id blob, PRIMARY KEY ((i, k)))"),
        ] {
            self.session.query_unpaged(cql, &[]).await?;
        }
        let meta = self.prep(&format!("INSERT INTO {ks}.z_meta (k, v) VALUES (?, ?)")).await?;
        self.session.execute_unpaged(&meta, (format!("col:{col}"), vec![1u8])).await?;
        Ok(())
    }

    /// Lists all document collection names present in `ks` (combining Scylla schema `d_*` tables and `z_meta` `col:*`).
    pub async fn list_collections(&self, ks: &str) -> Result<Vec<String>> {
        let mut cols = std::collections::BTreeSet::new();
        let schema_stmt = self.prep("SELECT table_name FROM system_schema.tables WHERE keyspace_name = ?").await?;
        let rows = self.session.execute_unpaged(&schema_stmt, (ks,)).await?.into_rows_result()?;
        for row in rows.rows::<(String,)>()? {
            let (tbl,) = row?;
            if let Some(col) = tbl.strip_prefix("d_") {
                if !col.is_empty() && col.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                    cols.insert(col.to_string());
                }
            }
        }
        let meta_stmt = self.prep(&format!("SELECT k FROM {ks}.z_meta")).await?;
        if let Ok(res) = self.session.execute_unpaged(&meta_stmt, &[]).await {
            if let Ok(rrows) = res.into_rows_result() {
                if let Ok(iter) = rrows.rows::<(String,)>() {
                    for row in iter.flatten() {
                        if let Some(col) = row.0.strip_prefix("col:") {
                            if !col.is_empty() && col.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                                cols.insert(col.to_string());
                            }
                        }
                    }
                }
            }
        }
        Ok(cols.into_iter().collect())
    }

    /// Atomically adjusts a company's fine metal stock (`fg`, `fs`, or `fx.<metal>`) with CAS protection.
    /// Returns `Ok(Some(new_stock_mg))`, or `Ok(None)` if deducting would put stock below zero.
    pub async fn move_metal(&self, tid: &str, metal: &str, delta_mg: i64, auth: &AuthState) -> Result<Option<i64>> {
        if metal.is_empty() {
            anyhow::bail!("Select a metal");
        }
        for _ in 0..10 {
            let Some((old_doc, ver)) = self.get_doc(&self.main_ks, "companies", tid).await? else {
                anyhow::bail!("Company not found");
            };
            let mut next = old_doc.clone();
            let cur = match metal {
                "Gold" => next.get_i64("fg").or_else(|_| next.get_i32("fg").map(i64::from)).unwrap_or(0),
                "Silver" => next.get_i64("fs").or_else(|_| next.get_i32("fs").map(i64::from)).unwrap_or(0),
                other => next
                    .get_document("fx")
                    .ok()
                    .and_then(|fx| fx.get_i64(other).or_else(|_| fx.get_i32(other).map(i64::from)).ok())
                    .unwrap_or(0),
            };
            let Some(nv) = cur.checked_add(delta_mg) else {
                anyhow::bail!("Metal stock overflow");
            };
            if delta_mg < 0 && nv < 0 {
                return Ok(None);
            }
            if delta_mg == 0 {
                return Ok(Some(cur));
            }
            match metal {
                "Gold" => {
                    if nv == 0 { next.remove("fg"); } else { next.insert("fg", nv); }
                }
                "Silver" => {
                    if nv == 0 { next.remove("fs"); } else { next.insert("fs", nv); }
                }
                other => {
                    let mut fx = next.get_document("fx").cloned().unwrap_or_default();
                    if nv == 0 { fx.remove(other); } else { fx.insert(other, nv); }
                    if fx.is_empty() { next.remove("fx"); } else { next.insert("fx", fx); }
                }
            }
            if self.replace_doc_cas(&self.main_ks, "companies", tid, ver, &old_doc, &next).await? {
                auth.hot_companies.remove(tid);
                return Ok(Some(nv));
            }
        }
        anyhow::bail!("Metal stock changed meanwhile; try again")
    }
}

pub struct PendingUpsert {
    pub id: String,
    pub raw_pred: f64,
    pub pred: f64,
    pub low: f64,
    pub high: f64,
    pub insert_doc: Document,
}

#[inline]
pub fn raw_i64(v: RawBsonRef<'_>) -> i64 {
    match v {
        RawBsonRef::Int64(n) => n,
        RawBsonRef::Int32(n) => n as i64,
        RawBsonRef::Double(n) => n as i64,
        _ => 0,
    }
}

#[inline]
pub fn raw_f64(v: RawBsonRef<'_>) -> f64 {
    match v {
        RawBsonRef::Double(n) => n,
        RawBsonRef::Int64(n) => n as f64,
        RawBsonRef::Int32(n) => n as f64,
        _ => 0.0,
    }
}

#[inline]
pub fn raw_dt(v: RawBsonRef<'_>) -> Option<DateTime<Utc>> {
    match v {
        RawBsonRef::DateTime(dt) => DateTime::from_timestamp_millis(dt.timestamp_millis()),
        _ => None,
    }
}

// ---------- docdb key encoding ----------

pub fn encode_str_key(s: &str) -> Vec<u8> {
    let mut b = Vec::with_capacity(s.len() + 3);
    b.push(4);
    for &byte in s.as_bytes() {
        if byte == 0 {
            b.extend_from_slice(&[0, 0xFF]);
        } else {
            b.push(byte);
        }
    }
    b.extend_from_slice(&[0, 0]);
    b
}

pub fn encode_null_key() -> Vec<u8> { vec![2, 0x10] }

pub fn encode_datetime_key(dt: BsonDateTime) -> Vec<u8> {
    let millis = dt.timestamp_millis() as u64 ^ (1u64 << 63);
    let mut b = Vec::with_capacity(9);
    b.push(10);
    b.extend_from_slice(&millis.to_be_bytes());
    b
}

pub fn encode_bson_key(val: Option<&Bson>) -> Vec<u8> {
    encode_bson_val(val, false)
}

pub fn invert_bytes(b: &[u8]) -> Vec<u8> { b.iter().map(|&x| !x).collect() }

pub fn successor(p: &[u8]) -> Option<Vec<u8>> {
    let mut out = p.to_vec();
    for i in (0..out.len()).rev() {
        if out[i] < 0xFF {
            out[i] += 1;
            out.truncate(i + 1);
            return Some(out);
        }
    }
    None
}

fn concat_keys(parts: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::with_capacity(parts.iter().map(|p| p.len()).sum());
    for p in parts {
        out.extend_from_slice(p);
    }
    out
}

fn push_tid(doc: &Document, out: &mut Vec<IndexEntry>) -> Vec<u8> {
    let tid_b = encode_bson_key(doc.get("tid"));
    if doc.get_str("tid").is_ok_and(|t| !t.is_empty()) {
        out.push(("_tid".into(), tid_b.clone(), Vec::new()));
    }
    tid_b
}

fn prediction_index_entries(doc: &Document) -> Vec<IndexEntry> {
    let mut out = Vec::with_capacity(5);
    let tid_b = push_tid(doc, &mut out);
    let c_b = encode_bson_key(doc.get("c"));
    let status_b = encode_bson_key(doc.get("status"));
    let target_day_b = encode_bson_key(doc.get("target_day"));
    let eval_at_b = invert_bytes(&encode_bson_key(doc.get("eval_at")));
    let kind_b = encode_bson_key(doc.get("kind"));
    let made_day_b = invert_bytes(&encode_bson_key(doc.get("made_day")));
    let c_at_b = invert_bytes(&encode_bson_key(doc.get("c_at")));

    out.push(("tid_1_c_1_status_1_target_day_1".into(), tid_b.clone(), concat_keys(&[&c_b, &status_b, &target_day_b])));
    out.push(("tid_1_c_1_eval_at_-1".into(), tid_b.clone(), concat_keys(&[&c_b, &eval_at_b])));
    out.push(("tid_1_c_1_kind_1_made_day_-1".into(), tid_b.clone(), concat_keys(&[&c_b, &kind_b, &made_day_b])));
    out.push(("tid_1_c_1_c_at_-1".into(), tid_b, concat_keys(&[&c_b, &c_at_b])));
    out
}

fn snapshot_index_entries(doc: &Document) -> Vec<IndexEntry> {
    let mut out = Vec::with_capacity(2);
    let tid_b = push_tid(doc, &mut out);
    let c = concat_keys(&[
        &encode_bson_key(doc.get("c")),
        &encode_bson_key(doc.get("kind")),
        &invert_bytes(&encode_bson_key(doc.get("made_day"))),
    ]);
    out.push(("tid_1_c_1_kind_1_made_day_-1".into(), tid_b, c));
    out
}

fn pattern_doc_index_entries(doc: &Document) -> Vec<IndexEntry> {
    let mut out = Vec::with_capacity(2);
    let tid_b = push_tid(doc, &mut out);
    out.push(("tid_1_c_1".into(), tid_b, encode_bson_key(doc.get("c"))));
    out
}

fn pattern_check_index_entries(doc: &Document) -> Vec<IndexEntry> {
    let mut out = Vec::with_capacity(2);
    let tid_b = push_tid(doc, &mut out);
    let c = concat_keys(&[&encode_bson_key(doc.get("c")), &encode_bson_key(doc.get("day"))]);
    out.push(("tid_1_c_1_day_1".into(), tid_b, c));
    out
}

pub fn fc_pred_index_entries(doc: &Document) -> Vec<IndexEntry> {
    let mut out = Vec::with_capacity(4);
    let tid_b = push_tid(doc, &mut out);
    let c_b = encode_bson_key(doc.get("c"));
    let st_b = encode_bson_key(doc.get("st"));
    let to_b = encode_bson_key(doc.get("to"));
    let e_at_b = invert_bytes(&encode_bson_key(doc.get("e_at")));
    let hit_b = encode_bson_key(doc.get("hit"));

    out.push(("tid_1_c_1_st_1_to_1".into(), tid_b.clone(), concat_keys(&[&c_b, &st_b, &to_b])));
    out.push(("tid_1_c_1_st_1_e_at_-1".into(), tid_b.clone(), concat_keys(&[&c_b, &st_b, &e_at_b])));
    out.push(("tid_1_c_1_st_1_hit_1".into(), tid_b, concat_keys(&[&c_b, &st_b, &hit_b])));
    out
}

pub fn decode_prediction_bson(raw: &[u8]) -> Result<AiPredictionDoc> {
    let rd = RawDocument::from_bytes(raw)?;
    let mut out = AiPredictionDoc {
        id: String::new(),
        tenant_id: String::new(),
        metal: String::new(),
        kind: String::new(),
        measure: String::new(),
        target_id: String::new(),
        target_name: String::new(),
        made_day: String::new(),
        target_day: String::new(),
        horizon_days: 0,
        raw_predicted: 0.0,
        predicted: 0.0,
        low: 0.0,
        high: 0.0,
        status: String::new(),
        actual: 0.0,
        abs_error: 0.0,
        pct_error: 0.0,
        within_range: false,
        achieved: false,
        note: String::new(),
        evaluated_at: None,
        created_at: DateTime::UNIX_EPOCH,
    };
    let mut has_cat = false;
    for elem in rd.iter_elements() {
        let elem = elem?;
        let key = elem.key();
        let val = elem.value()?;
        match key {
            "_id" => if let Some(s) = val.as_str() { out.id = s.to_string(); },
            "tid" => if let Some(s) = val.as_str() { out.tenant_id = s.to_string(); },
            "c" => if let Some(s) = val.as_str() { out.metal = metal_from_bson(s); },
            "kind" => if let Some(s) = val.as_str() { out.kind = s.to_string(); },
            "measure" => if let Some(s) = val.as_str() { out.measure = s.to_string(); },
            "target_id" => if let Some(s) = val.as_str() { out.target_id = s.to_string(); },
            "target_name" => if let Some(s) = val.as_str() { out.target_name = s.to_string(); },
            "made_day" => if let Some(s) = val.as_str() { out.made_day = s.to_string(); },
            "target_day" => if let Some(s) = val.as_str() { out.target_day = s.to_string(); },
            "horizon_days" => out.horizon_days = raw_i64(val) as i32,
            "raw_pred" => out.raw_predicted = raw_f64(val),
            "pred" => out.predicted = raw_f64(val),
            "low" => out.low = raw_f64(val),
            "high" => out.high = raw_f64(val),
            "status" => if let Some(s) = val.as_str() { out.status = s.to_string(); },
            "actual" => out.actual = raw_f64(val),
            "abs_err" => out.abs_error = raw_f64(val),
            "pct_err" => out.pct_error = raw_f64(val),
            "in_rng" => out.within_range = val.as_bool().unwrap_or(false),
            "achieved" => out.achieved = val.as_bool().unwrap_or(false),
            "note" => if let Some(s) = val.as_str() { out.note = s.to_string(); },
            "eval_at" => out.evaluated_at = raw_dt(val),
            "c_at" => if let Some(dt) = raw_dt(val) { out.created_at = dt; has_cat = true; },
            _ => {}
        }
    }
    if !has_cat {
        out.created_at = Utc::now();
    }
    Ok(out)
}

pub fn decode_fc_pred_bson(raw: &[u8]) -> Result<FcPredDoc> {
    let rd = RawDocument::from_bytes(raw)?;
    let mut out = FcPredDoc {
        id: String::new(),
        tenant_id: String::new(),
        metal: String::new(),
        kind: String::new(),
        measure: String::new(),
        horizon: String::new(),
        made: String::new(),
        from: String::new(),
        to: String::new(),
        predicted: 0.0,
        low: 0.0,
        high: 0.0,
        raw: 0.0,
        models: std::collections::HashMap::new(),
        status: String::new(),
        actual: 0.0,
        error: 0.0,
        hit: false,
        judged_at: None,
    };
    for elem in rd.iter_elements() {
        let elem = elem?;
        let key = elem.key();
        let val = elem.value()?;
        match key {
            "_id" => if let Some(s) = val.as_str() { out.id = s.to_string(); },
            "tid" => if let Some(s) = val.as_str() { out.tenant_id = s.to_string(); },
            "c" => if let Some(s) = val.as_str() { out.metal = metal_from_bson(s); },
            "kind" => if let Some(s) = val.as_str() { out.kind = s.to_string(); },
            "ms" => if let Some(s) = val.as_str() { out.measure = s.to_string(); },
            "hz" => if let Some(s) = val.as_str() { out.horizon = s.to_string(); },
            "made" => if let Some(s) = val.as_str() { out.made = s.to_string(); },
            "from" => if let Some(s) = val.as_str() { out.from = s.to_string(); },
            "to" => if let Some(s) = val.as_str() { out.to = s.to_string(); },
            "pred" => out.predicted = raw_f64(val),
            "low" => out.low = raw_f64(val),
            "high" => out.high = raw_f64(val),
            "raw" => out.raw = raw_f64(val),
            "mods" => if let Some(m) = val.as_document() {
                for me in m.iter_elements() {
                    let me = me?;
                    out.models.insert(me.key().to_string(), raw_f64(me.value()?));
                }
            },
            "st" => if let Some(s) = val.as_str() { out.status = s.to_string(); },
            "act" => out.actual = raw_f64(val),
            "err" => out.error = raw_f64(val),
            "hit" => out.hit = val.as_bool().unwrap_or(false),
            "e_at" => out.judged_at = raw_dt(val),
            _ => {}
        }
    }
    Ok(out)
}
