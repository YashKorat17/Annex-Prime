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
use scylla::statement::batch::{Batch, BatchType};
use scylla::statement::prepared::PreparedStatement;
use scylla::statement::{Consistency, SerialConsistency};

use crate::config::Config;
use crate::models::{metal_from_bson, metal_to_bson, AiPredictionDoc, FcPredDoc, McxDayBar, McxExpiryDoc, McxTickPoint};

pub type DocRow = (Vec<u8>, Vec<u8>, i64);
type IndexEntry = (String, Vec<u8>, Vec<u8>);

pub struct DocDb {
    pub session: Arc<ScyllaSession>,
    pub main_ks: String,
    pub stats_ks: String,
    pub rf: i32,
    stmts: DashMap<String, PreparedStatement, FxBuildHasher>,
    mcx_exp_cache: DashMap<String, (Instant, McxExpiryDoc), FxBuildHasher>,
}

impl DocDb {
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
            stats_ks: cfg.stats_database.clone(),
            rf: cfg.scylla_rf,
            stmts: DashMap::with_hasher_and_shard_amount(FxBuildHasher, 32),
            mcx_exp_cache: DashMap::with_hasher_and_shard_amount(FxBuildHasher, 8),
        };
        db.ensure_stats_schema().await?;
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
        if id_keys.len() <= 80 {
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

        let chunks: Vec<Vec<Vec<u8>>> = id_keys.chunks(80).map(|c| c.to_vec()).collect();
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
            .buffer_unordered(32)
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
        let rows = match (c_lo, c_hi, limit) {
            (Some(lo), Some(hi), Some(lim)) => {
                let op = if lo_strict { ">" } else { ">=" };
                let stmt = self.prep(&format!("SELECT id FROM {ks}.x_{col} WHERE i = ? AND p = ? AND c {op} ? AND c < ? LIMIT ?")).await?;
                self.session.execute_unpaged(&stmt, (idx_name, p, lo, hi, lim)).await?.into_rows_result()?
            }
            (Some(lo), Some(hi), None) => {
                let op = if lo_strict { ">" } else { ">=" };
                let stmt = self.prep(&format!("SELECT id FROM {ks}.x_{col} WHERE i = ? AND p = ? AND c {op} ? AND c < ?")).await?;
                self.session.execute_unpaged(&stmt, (idx_name, p, lo, hi)).await?.into_rows_result()?
            }
            (None, Some(hi), None) => {
                let stmt = self.prep(&format!("SELECT id FROM {ks}.x_{col} WHERE i = ? AND p = ? AND c <= ?")).await?;
                self.session.execute_unpaged(&stmt, (idx_name, p, hi)).await?.into_rows_result()?
            }
            _ => unreachable!(),
        };
        let mut ids = Vec::with_capacity(rows.rows_num());
        let mut seen = FxHashSet::with_capacity_and_hasher(rows.rows_num(), FxBuildHasher);
        for row in rows.rows::<(Vec<u8>,)>()? {
            let (id,) = row?;
            if seen.insert(id.clone()) {
                ids.push(id);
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
        self.stream_index_ids(&self.main_ks, col, idx_name, encode_str_key(sym))
            .await
            .map(|ids| ids.len() as i64)
            .unwrap_or(0)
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
            .range_index_ids(ks, "ai_predictions", "tid_1_c_1_status_1_target_day_1", encode_str_key(tid), Some(c_lo), Some(c_hi), false, Some(limit * 2))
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
                                if self.cas_update_doc(&self.stats_ks, "ai_predictions", &id_key, ver, &new_raw, &old_x, &new_x).await? {
                                    return Ok(());
                                }
                            }
                            None => {
                                let new_raw = bson::to_vec(&u.insert_doc)?;
                                let new_x = prediction_index_entries(&u.insert_doc);
                                if self.cas_insert_doc(&self.stats_ks, "ai_predictions", &id_key, &new_raw, &new_x).await? {
                                    return Ok(());
                                }
                            }
                        }
                    }
                    Ok::<(), anyhow::Error>(())
                }
            })
            .buffer_unordered(24)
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
                let _ = self.cas_update_doc(&self.stats_ks, "ai_predictions", &id_key, ver, &new_raw, &old_x, &new_x).await?;
                Ok::<(), anyhow::Error>(())
            })
            .buffer_unordered(24)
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
                                if self.cas_update_doc(&self.stats_ks, "ai_patterns", &id_key, ver, &new_raw, &old_x, &new_x).await? {
                                    return Ok(());
                                }
                            }
                            None => {
                                set_doc.insert("_id", id.clone());
                                set_doc.insert("first", first_day.clone());
                                let new_raw = bson::to_vec(&set_doc)?;
                                let new_x = pattern_doc_index_entries(&set_doc);
                                if self.cas_insert_doc(&self.stats_ks, "ai_patterns", &id_key, &new_raw, &new_x).await? {
                                    return Ok(());
                                }
                            }
                        }
                    }
                    Ok::<(), anyhow::Error>(())
                }
            })
            .buffer_unordered(16)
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
            .buffer_unordered(16)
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
        c_lo.extend_from_slice(&encode_str_key(status));
        if let Some(hit) = hit_only {
            c_lo.extend_from_slice(&[9u8, u8::from(hit)]);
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
                let _ = self.cas_update_doc(&self.stats_ks, "fc_predictions", &id_key, ver, &new_raw, &old_x, &new_x).await?;
                Ok::<(), anyhow::Error>(())
            })
            .buffer_unordered(16)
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
            .map(|((_id, insert_doc), id_key)| {
                let prefetched = Arc::clone(&prefetched);
                async move {
                    for attempt in 0..4 {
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
                                if self.cas_update_doc(&self.stats_ks, "fc_predictions", &id_key, ver, &new_raw, &old_x, &new_x).await? {
                                    return Ok(());
                                }
                            }
                            None => {
                                let new_raw = bson::to_vec(&insert_doc)?;
                                let new_x = fc_pred_index_entries(&insert_doc);
                                if self.cas_insert_doc(&self.stats_ks, "fc_predictions", &id_key, &new_raw, &new_x).await? {
                                    return Ok(());
                                }
                            }
                        }
                    }
                    Ok::<(), anyhow::Error>(())
                }
            })
            .buffer_unordered(16)
            .collect::<Vec<_>>()
            .await;
        for r in futs {
            r?;
        }
        Ok(())
    }

    // ---------- Internal CAS primitives ----------

    async fn upsert_doc_cas<F>(
        &self,
        ks: &str,
        col: &str,
        id_key: &[u8],
        new_raw: &[u8],
        new_x: &[IndexEntry],
        initial: Option<(Vec<u8>, i64)>,
        index_fn: F,
    ) -> Result<()>
    where
        F: Fn(&Document) -> Vec<IndexEntry>,
    {
        for attempt in 0..4 {
            let existing = if attempt == 0 && initial.is_some() {
                initial.clone()
            } else {
                self.get_doc_raw(ks, col, id_key).await?.map(|(r, v, _)| (r, v))
            };
            match existing {
                Some((old_raw, ver)) => {
                    if old_raw == new_raw {
                        return Ok(());
                    }
                    let old_doc: Document = bson::from_slice(&old_raw)?;
                    let old_x = index_fn(&old_doc);
                    if self.cas_update_doc(ks, col, id_key, ver, new_raw, &old_x, new_x).await? {
                        return Ok(());
                    }
                }
                None => {
                    if self.cas_insert_doc(ks, col, id_key, new_raw, new_x).await? {
                        return Ok(());
                    }
                }
            }
        }
        Ok(())
    }

    async fn cas_insert_doc(&self, ks: &str, col: &str, id_key: &[u8], new_raw: &[u8], new_x: &[IndexEntry]) -> Result<bool> {
        self.mutate_x_entries(ks, col, id_key, new_x, false).await?;
        let stmt = self.prep(&format!("INSERT INTO {ks}.d_{col} (k, doc, v, lk) VALUES (?, ?, ?, ?) IF NOT EXISTS")).await?;
        let res = self.session.execute_unpaged(&stmt, (id_key, new_raw, 1i64, "")).await?.into_rows_result()?;
        let applied = res.first_row::<(bool,)>().map(|(a,)| a).unwrap_or(false);
        if !applied {
            self.mutate_x_entries(ks, col, id_key, new_x, true).await?;
        }
        Ok(applied)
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
    ) -> Result<bool> {
        let to_add: Vec<IndexEntry> = new_x.iter().filter(|e| !old_x.contains(e)).cloned().collect();
        let to_del: Vec<IndexEntry> = old_x.iter().filter(|e| !new_x.contains(e)).cloned().collect();
        if !to_add.is_empty() {
            self.mutate_x_entries(ks, col, id_key, &to_add, false).await?;
        }
        let stmt = self.prep(&format!("UPDATE {ks}.d_{col} SET doc = ?, v = ?, lk = '' WHERE k = ? IF v = ? AND lk = ''")).await?;
        let res = self.session.execute_unpaged(&stmt, (new_raw, expect_ver + 1, id_key, expect_ver)).await?.into_rows_result()?;
        let applied = res.maybe_first_row::<(bool,)>().ok().flatten().map(|(a,)| a).unwrap_or(false);
        if applied {
            if !to_del.is_empty() {
                let _ = self.mutate_x_entries(ks, col, id_key, &to_del, true).await;
            }
        } else if !to_add.is_empty() {
            let _ = self.mutate_x_entries(ks, col, id_key, &to_add, true).await;
        }
        Ok(applied)
    }

    async fn mutate_x_entries(&self, ks: &str, col: &str, id_key: &[u8], entries: &[IndexEntry], delete: bool) -> Result<()> {
        if entries.is_empty() {
            return Ok(());
        }
        let cql = if delete {
            format!("DELETE FROM {ks}.x_{col} WHERE i = ? AND p = ? AND c = ? AND id = ?")
        } else {
            format!("INSERT INTO {ks}.x_{col} (i, p, c, id) VALUES (?, ?, ?, ?)")
        };
        let stmt = self.prep(&cql).await?;
        if entries.len() == 1 {
            let (i, p, c) = &entries[0];
            self.session.execute_unpaged(&stmt, (i.as_str(), p.as_slice(), c.as_slice(), id_key)).await?;
            return Ok(());
        }
        let mut batch = Batch::new(BatchType::Unlogged);
        batch.set_consistency(Consistency::LocalQuorum);
        let mut values = Vec::with_capacity(entries.len());
        for (i, p, c) in entries {
            batch.append_statement(stmt.clone());
            values.push((i.as_str(), p.as_slice(), c.as_slice(), id_key));
        }
        self.session.batch(&batch, values).await?;
        Ok(())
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
    match val {
        Some(Bson::String(s)) => encode_str_key(s),
        Some(Bson::DateTime(dt)) => encode_datetime_key(*dt),
        Some(Bson::Boolean(v)) => vec![9, u8::from(*v)],
        _ => encode_null_key(),
    }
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
