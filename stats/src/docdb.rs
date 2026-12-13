use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::{Context, Result};
use bson::{Bson, DateTime as BsonDateTime, Document};
use chrono::{DateTime, Utc};
use futures::stream::{self, StreamExt};
use scylla::client::session::Session as ScyllaSession;
use scylla::client::session_builder::SessionBuilder;
use scylla::statement::batch::{Batch, BatchType};
use scylla::statement::prepared::PreparedStatement;
use scylla::statement::Consistency;
use tokio::sync::RwLock;

use crate::config::Config;
use crate::models::{metal_from_bson, metal_to_bson, AiPredictionDoc, FcPredDoc, McxDayBar, McxExpiryDoc, McxTickPoint};

type DocRowVec = Vec<(Vec<u8>, Vec<u8>, i64)>;

pub struct DocDb {
    pub session: Arc<ScyllaSession>,
    pub main_ks: String,
    pub stats_ks: String,
    pub rf: i32,
    stmts: RwLock<HashMap<String, PreparedStatement>>,
}

impl DocDb {
    pub async fn connect(cfg: &Config) -> Result<Self> {
        let mut builder = SessionBuilder::new();
        for host in &cfg.scylla_hosts {
            let node = if host.contains(':') {
                host.clone()
            } else {
                format!("{}:{}", host, cfg.scylla_port)
            };
            builder = builder.known_node(node);
        }
        if !cfg.scylla_user.is_empty() {
            builder = builder.user(&cfg.scylla_user, &cfg.scylla_password);
        }
        let session = builder
            .connection_timeout(std::time::Duration::from_secs(8))
            .build()
            .await
            .context("connect scylladb")?;

        let db = Self {
            session: Arc::new(session),
            main_ks: cfg.database.clone(),
            stats_ks: cfg.stats_database.clone(),
            rf: cfg.scylla_rf,
            stmts: RwLock::new(HashMap::new()),
        };
        db.ensure_stats_schema().await?;
        Ok(db)
    }

    pub async fn ping(&self) -> Result<()> {
        self.session
            .query_unpaged("SELECT now() FROM system.local", &[])
            .await?;
        Ok(())
    }

    async fn prep(&self, cql: &str, consistency: Option<Consistency>) -> Result<PreparedStatement> {
        {
            let guard = self.stmts.read().await;
            if let Some(s) = guard.get(cql) {
                return Ok(s.clone());
            }
        }
        let mut stmt = self.session.prepare(cql).await?;
        if let Some(c) = consistency {
            stmt.set_consistency(c);
        } else {
            stmt.set_consistency(Consistency::LocalQuorum);
        }
        let mut guard = self.stmts.write().await;
        guard.insert(cql.to_string(), stmt.clone());
        Ok(stmt)
    }

    pub async fn ensure_stats_schema(&self) -> Result<()> {
        let ks = &self.stats_ks;
        let rf = self.rf;
        self.session
            .query_unpaged(
                format!(
                    "CREATE KEYSPACE IF NOT EXISTS {ks} WITH replication = {{'class': 'NetworkTopologyStrategy', 'replication_factor': {rf}}}"
                ),
                &[],
            )
            .await?;
        self.session
            .query_unpaged(
                format!("CREATE TABLE IF NOT EXISTS {ks}.z_tx (id text PRIMARY KEY, state text, ops blob, exp timestamp)"),
                &[],
            )
            .await?;
        self.session
            .query_unpaged(
                format!("CREATE TABLE IF NOT EXISTS {ks}.z_meta (k text PRIMARY KEY, v blob)"),
                &[],
            )
            .await?;
        for col in [
            "ai_predictions",
            "ai_snapshots",
            "ai_patterns",
            "ai_pattern_checks",
            "fc_predictions",
        ] {
            self.session
                .query_unpaged(
                    format!("CREATE TABLE IF NOT EXISTS {ks}.d_{col} (k blob PRIMARY KEY, doc blob, v bigint, lk text)"),
                    &[],
                )
                .await?;
            self.session
                .query_unpaged(
                    format!("CREATE TABLE IF NOT EXISTS {ks}.x_{col} (i text, p blob, c blob, id blob, PRIMARY KEY ((i, p), c, id))"),
                    &[],
                )
                .await?;
            self.session
                .query_unpaged(
                    format!("CREATE TABLE IF NOT EXISTS {ks}.u_{col} (i text, k blob, id blob, PRIMARY KEY ((i, k)))"),
                    &[],
                )
                .await?;
            self.session
                .query_unpaged(
                    format!("INSERT INTO {ks}.z_meta (k, v) VALUES (?, ?)"),
                    (format!("col:{col}"), vec![1u8]),
                )
                .await?;
        }
        self.ensure_stats_index_meta().await?;
        Ok(())
    }

    async fn ensure_stats_index_meta(&self) -> Result<()> {
        let ks = &self.stats_ks;
        let check_stmt = self
            .prep(&format!("SELECT v FROM {ks}.z_meta WHERE k = ?"), None)
            .await?;

        let entries: &[(&str, Vec<Document>)] = &[
            (
                "idx:ai_predictions",
                vec![
                    bson::doc! {
                        "name": "tid_1_c_1_status_1_target_day_1",
                        "keys": bson::doc! { "tid": 1, "c": 1, "status": 1, "target_day": 1 }
                    },
                    bson::doc! {
                        "name": "tid_1_c_1_eval_at_-1",
                        "keys": bson::doc! { "tid": 1, "c": 1, "eval_at": -1 }
                    },
                    bson::doc! {
                        "name": "tid_1_c_1_kind_1_made_day_-1",
                        "keys": bson::doc! { "tid": 1, "c": 1, "kind": 1, "made_day": -1 }
                    },
                    bson::doc! {
                        "name": "tid_1_c_1_c_at_-1",
                        "keys": bson::doc! { "tid": 1, "c": 1, "c_at": -1 }
                    },
                ],
            ),
            (
                "idx:ai_snapshots",
                vec![bson::doc! {
                    "name": "tid_1_c_1_kind_1_made_day_-1",
                    "keys": bson::doc! { "tid": 1, "c": 1, "kind": 1, "made_day": -1 }
                }],
            ),
            (
                "idx:ai_patterns",
                vec![bson::doc! {
                    "name": "tid_1_c_1",
                    "keys": bson::doc! { "tid": 1, "c": 1 }
                }],
            ),
            (
                "idx:ai_pattern_checks",
                vec![bson::doc! {
                    "name": "tid_1_c_1_day_1",
                    "keys": bson::doc! { "tid": 1, "c": 1, "day": 1 }
                }],
            ),
            (
                "idx:fc_predictions",
                vec![
                    bson::doc! {
                        "name": "tid_1_c_1_st_1_to_1",
                        "keys": bson::doc! { "tid": 1, "c": 1, "st": 1, "to": 1 }
                    },
                    bson::doc! {
                        "name": "tid_1_c_1_st_1_e_at_-1",
                        "keys": bson::doc! { "tid": 1, "c": 1, "st": 1, "e_at": -1 }
                    },
                    bson::doc! {
                        "name": "tid_1_c_1_st_1_hit_1",
                        "keys": bson::doc! { "tid": 1, "c": 1, "st": 1, "hit": 1 }
                    },
                ],
            ),
        ];

        for (meta_key, list) in entries {
            let res = self
                .session
                .execute_unpaged(&check_stmt, (*meta_key,))
                .await?
                .into_rows_result()?;
            if res.rows_num() == 0 {
                let raw = bson::to_vec(&bson::doc! { "list": list.clone() })?;
                self.session
                    .query_unpaged(
                        format!("INSERT INTO {ks}.z_meta (k, v) VALUES (?, ?)"),
                        (*meta_key, raw),
                    )
                    .await?;
            }
        }
        Ok(())
    }

    pub async fn get_doc_raw(&self, ks: &str, col: &str, id_key: &[u8]) -> Result<Option<(Vec<u8>, i64, String)>> {
        let stmt = self
            .prep(&format!("SELECT doc, v, lk FROM {ks}.d_{col} WHERE k = ?"), None)
            .await?;
        let rows = self
            .session
            .execute_unpaged(&stmt, (id_key,))
            .await?
            .into_rows_result()?;
        if let Some(row) = rows.maybe_first_row::<(Vec<u8>, i64, String)>()? {
            if !row.0.is_empty() {
                return Ok(Some(row));
            }
        }
        Ok(None)
    }

    pub async fn batch_get_docs(&self, ks: &str, col: &str, id_keys: &[Vec<u8>]) -> Result<Vec<(Vec<u8>, Vec<u8>, i64)>> {
        if id_keys.is_empty() {
            return Ok(Vec::new());
        }
        let stmt = self
            .prep(&format!("SELECT k, doc, v FROM {ks}.d_{col} WHERE k IN ?"), None)
            .await?;
        let chunks: Vec<Vec<Vec<u8>>> = id_keys.chunks(80).map(|c| c.to_vec()).collect();
        let results: Vec<Result<DocRowVec>> = stream::iter(chunks)
            .map(|chunk| {
                let session = Arc::clone(&self.session);
                let stmt = stmt.clone();
                async move {
                    let rows = session
                        .execute_unpaged(&stmt, (chunk,))
                        .await?
                        .into_rows_result()?;
                    let mut out = Vec::with_capacity(rows.rows_num());
                    for row in rows.rows::<(Vec<u8>, Vec<u8>, i64)>()? {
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

        let mut map: HashMap<Vec<u8>, (Vec<u8>, i64)> = HashMap::with_capacity(id_keys.len());
        for res in results {
            for (k, doc, v) in res? {
                map.insert(k, (doc, v));
            }
        }
        let mut ordered = Vec::with_capacity(map.len());
        for k in id_keys {
            if let Some((doc, v)) = map.remove(k) {
                ordered.push((k.clone(), doc, v));
            }
        }
        Ok(ordered)
    }

    pub async fn find_by_tid(&self, ks: &str, col: &str, tid: &str) -> Result<Vec<(Vec<u8>, Vec<u8>, i64)>> {
        let stmt = self
            .prep(&format!("SELECT id FROM {ks}.x_{col} WHERE i = ? AND p = ?"), None)
            .await?;
        let p = encode_str_key(tid);
        let pager = self.session.execute_iter(stmt, ("_tid", p)).await?;
        let mut stream = pager.rows_stream::<(Vec<u8>,)>()?;
        let mut ids = Vec::new();
        let mut seen = HashSet::new();
        while let Some(row) = stream.next().await {
            let (id,) = row?;
            if seen.insert(id.clone()) {
                ids.push(id);
            }
        }
        self.batch_get_docs(ks, col, &ids).await
    }

    pub async fn find_default_plan(&self) -> Result<Option<Vec<u8>>> {
        let ks = &self.main_ks;
        let stmt = self
            .prep(
                &format!("SELECT id FROM {ks}.x_plans WHERE i = ? AND p = ? LIMIT 1"),
                None,
            )
            .await?;
        let p = vec![9u8, 1u8];
        let rows = self
            .session
            .execute_unpaged(&stmt, ("dflt_1", p))
            .await?
            .into_rows_result()?;
        if let Some((id,)) = rows.maybe_first_row::<(Vec<u8>,)>()? {
            if let Some((raw, _, _)) = self.get_doc_raw(ks, "plans", &id).await? {
                return Ok(Some(raw));
            }
        }
        Ok(None)
    }

    pub async fn find_aes_invoices_to(&self, tid: &str) -> Result<Vec<(Vec<u8>, Vec<u8>, i64)>> {
        let ks = &self.main_ks;
        let stmt = self
            .prep(
                &format!("SELECT id FROM {ks}.x_invoices WHERE i = ? AND p = ?"),
                None,
            )
            .await?;
        let p = encode_str_key(tid);
        let pager = self
            .session
            .execute_iter(stmt, ("aes_to_1_aes_at_-1__id_1", p))
            .await?;
        let mut stream = pager.rows_stream::<(Vec<u8>,)>()?;
        let mut ids = Vec::new();
        let mut seen = HashSet::new();
        while let Some(row) = stream.next().await {
            let (id,) = row?;
            if seen.insert(id.clone()) {
                ids.push(id);
            }
        }
        self.batch_get_docs(ks, "invoices", &ids).await
    }

    pub async fn find_mcx_expiry_doc(&self, commodity: &str) -> Result<McxExpiryDoc> {
        let k = encode_str_key(commodity);
        let Some((raw, _, _)) = self.get_doc_raw(&self.main_ks, "mcx_expiries", &k).await? else {
            return Ok(McxExpiryDoc::default());
        };
        let doc: Document = bson::from_slice(&raw)?;
        let str_arr = |name: &str| -> Vec<String> {
            match doc.get(name) {
                Some(Bson::Array(arr)) => arr
                    .iter()
                    .filter_map(|v| v.as_str().map(ToString::to_string))
                    .collect(),
                _ => Vec::new(),
            }
        };
        Ok(McxExpiryDoc {
            expiries: str_arr("expiries"),
            added: str_arr("add"),
            removed: str_arr("del"),
            def: doc.get_str("def").unwrap_or_default().to_string(),
        })
    }

    pub async fn find_mcx_days(&self, sym: &str, from_day: &str) -> Result<Vec<McxDayBar>> {
        let ks = &self.main_ks;
        let stmt = self
            .prep(
                &format!("SELECT id FROM {ks}.x_mcx_days WHERE i = ? AND p = ? AND c <= ?"),
                None,
            )
            .await?;
        let p = encode_str_key(sym);
        let c_max = invert_bytes(&encode_str_key(from_day));
        let rows = self
            .session
            .execute_unpaged(&stmt, ("sym_1_day_-1", p, c_max))
            .await?
            .into_rows_result()?;
        let mut ids = Vec::new();
        let mut seen = HashSet::new();
        for row in rows.rows::<(Vec<u8>,)>()? {
            let (id,) = row?;
            if seen.insert(id.clone()) {
                ids.push(id);
            }
        }
        let docs = self.batch_get_docs(ks, "mcx_days", &ids).await?;
        let mut out = Vec::with_capacity(docs.len());
        for (_, raw, _) in docs {
            if let Ok(doc) = bson::from_slice::<Document>(&raw) {
                let day = doc.get_str("day").unwrap_or_default().to_string();
                if day.as_str() < from_day {
                    continue;
                }
                out.push(McxDayBar {
                    day,
                    expiry: doc.get_str("exp").unwrap_or_default().to_string(),
                    close_paise: doc_i64(&doc, "c"),
                });
            }
        }
        out.sort_by(|a, b| a.day.cmp(&b.day));
        Ok(out)
    }

    pub async fn find_mcx_ticks(&self, sym: &str, since: DateTime<Utc>) -> Result<Vec<McxTickPoint>> {
        let ks = &self.main_ks;
        let stmt = self
            .prep(
                &format!("SELECT id FROM {ks}.x_mcx_ticks WHERE i = ? AND p = ? AND c <= ?"),
                None,
            )
            .await?;
        let p = encode_str_key(sym);
        let c_max = invert_bytes(&encode_datetime_key(BsonDateTime::from_millis(
            since.timestamp_millis(),
        )));
        let rows = self
            .session
            .execute_unpaged(&stmt, ("sym_1_at_-1", p, c_max))
            .await?
            .into_rows_result()?;
        let mut ids = Vec::new();
        let mut seen = HashSet::new();
        for row in rows.rows::<(Vec<u8>,)>()? {
            let (id,) = row?;
            if seen.insert(id.clone()) {
                ids.push(id);
            }
        }
        let docs = self.batch_get_docs(ks, "mcx_ticks", &ids).await?;
        let mut out = Vec::with_capacity(docs.len());
        for (_, raw, _) in docs {
            if let Ok(doc) = bson::from_slice::<Document>(&raw) {
                if let Some(at) = doc_dt(&doc, "at") {
                    if at >= since {
                        out.push(McxTickPoint {
                            expiry: doc.get_str("exp").unwrap_or_default().to_string(),
                            at,
                            price_paise: doc_i64(&doc, "px"),
                        });
                    }
                }
            }
        }
        out.sort_by_key(|a| a.at);
        Ok(out)
    }

    pub async fn count_mcx_docs(&self, col: &str, idx_name: &str, sym: &str) -> i64 {
        let ks = &self.main_ks;
        let Ok(stmt) = self
            .prep(
                &format!("SELECT id FROM {ks}.x_{col} WHERE i = ? AND p = ?"),
                None,
            )
            .await
        else {
            return 0;
        };
        let p = encode_str_key(sym);
        let Ok(pager) = self.session.execute_iter(stmt, (idx_name, p)).await else {
            return 0;
        };
        let Ok(mut stream) = pager.rows_stream::<(Vec<u8>,)>() else {
            return 0;
        };
        let mut seen = HashSet::new();
        while let Some(Ok((id,))) = stream.next().await {
            seen.insert(id);
        }
        seen.len() as i64
    }

    pub async fn find_aes_company(&self, username: &str, gstin: &str) -> Result<Option<(Vec<u8>, bool)>> {
        let ks = &self.main_ks;
        if !username.is_empty() {
            let stmt = self
                .prep(&format!("SELECT id FROM {ks}.x_companies WHERE i = ? AND p = ? LIMIT 1"), None)
                .await?;
            let p = encode_str_key(username);
            let rows = self
                .session
                .execute_unpaged(&stmt, ("uname_1", p.clone()))
                .await?
                .into_rows_result()?;
            if let Some((id,)) = rows.maybe_first_row::<(Vec<u8>,)>()? {
                if let Some((raw, _, _)) = self.get_doc_raw(ks, "companies", &id).await? {
                    return Ok(Some((raw, true)));
                }
            }
            let u_stmt = self
                .prep(&format!("SELECT id FROM {ks}.x_users WHERE i = ? AND p = ? LIMIT 1"), None)
                .await?;
            let u_rows = self
                .session
                .execute_unpaged(&u_stmt, ("uname_1", p))
                .await?
                .into_rows_result()?;
            if let Some((uid,)) = u_rows.maybe_first_row::<(Vec<u8>,)>()? {
                if let Some((uraw, _, _)) = self.get_doc_raw(ks, "users", &uid).await? {
                    if let Ok(udoc) = bson::from_slice::<Document>(&uraw) {
                        if udoc.get_bool("active").unwrap_or(false) {
                            if let Ok(utid) = udoc.get_str("tid") {
                                let cid = encode_str_key(utid);
                                if let Some((raw, _, _)) = self.get_doc_raw(ks, "companies", &cid).await? {
                                    return Ok(Some((raw, true)));
                                }
                            }
                        }
                    }
                }
            }
        }
        if !gstin.is_empty() {
            let stmt = self
                .prep(&format!("SELECT id FROM {ks}.x_companies WHERE i = ? AND p = ? LIMIT 1"), None)
                .await?;
            let p = encode_str_key(gstin);
            let rows = self
                .session
                .execute_unpaged(&stmt, ("gstin_1", p))
                .await?
                .into_rows_result()?;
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
        let stmt = self
            .prep(
                &format!(
                    "SELECT id FROM {ks}.x_ai_predictions WHERE i = ? AND p = ? AND c >= ? AND c < ? LIMIT ?"
                ),
                None,
            )
            .await?;
        let p = encode_str_key(tid);
        let mut prefix = encode_str_key(metal_bson);
        prefix.extend_from_slice(&encode_str_key("pending"));
        let mut c_lo = prefix.clone();
        c_lo.push(4);
        let mut c_hi = prefix;
        c_hi.extend_from_slice(&encode_str_key(today_str));

        let rows = self
            .session
            .execute_unpaged(
                &stmt,
                ("tid_1_c_1_status_1_target_day_1", p, c_lo, c_hi, limit * 2),
            )
            .await?
            .into_rows_result()?;

        let mut ids = Vec::new();
        let mut seen = HashSet::new();
        for row in rows.rows::<(Vec<u8>,)>()? {
            let (id,) = row?;
            if seen.insert(id.clone()) {
                ids.push(id);
            }
        }
        let docs = self.batch_get_docs(ks, "ai_predictions", &ids).await?;
        let mut out = Vec::new();
        for (k, raw, ver) in docs {
            if let Ok(doc) = decode_prediction_bson(&raw) {
                if doc.tenant_id == tid
                    && metal_to_bson(&doc.metal) == metal_bson
                    && doc.status == "pending"
                    && doc.target_day.as_str() < today_str
                {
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
        let stmt = self
            .prep(
                &format!(
                    "SELECT id FROM {ks}.x_ai_predictions WHERE i = ? AND p = ? AND c >= ? AND c < ? LIMIT ?"
                ),
                None,
            )
            .await?;
        let p = encode_str_key(tid);
        let c_lo = encode_str_key(metal_bson);
        let c_hi = successor(&c_lo).unwrap_or_else(|| vec![0xFF; 4]);

        let rows = self
            .session
            .execute_unpaged(&stmt, ("tid_1_c_1_c_at_-1", p, c_lo, c_hi, limit))
            .await?
            .into_rows_result()?;

        let mut ids = Vec::new();
        let mut seen = HashSet::new();
        for row in rows.rows::<(Vec<u8>,)>()? {
            let (id,) = row?;
            if seen.insert(id.clone()) {
                ids.push(id);
            }
        }
        let docs = self.batch_get_docs(ks, "ai_predictions", &ids).await?;
        let mut out = Vec::with_capacity(docs.len());
        for (_k, raw, _ver) in docs {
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
        let stmt = self
            .prep(
                &format!(
                    "SELECT COUNT(*) FROM {ks}.x_ai_predictions WHERE i = ? AND p = ? AND c >= ? AND c < ?"
                ),
                None,
            )
            .await?;
        let p = encode_str_key(tid);
        let c_lo = encode_str_key(metal_bson);
        let c_hi = successor(&c_lo).unwrap_or_else(|| vec![0xFF; 4]);
        let rows = self
            .session
            .execute_unpaged(&stmt, ("tid_1_c_1_c_at_-1", p, c_lo, c_hi))
            .await?
            .into_rows_result()?;
        if let Some((cnt,)) = rows.maybe_first_row::<(i64,)>()? {
            return Ok(cnt);
        }
        Ok(0)
    }

    pub async fn save_snapshot(&self, snap_id: &str, doc: &Document) -> Result<()> {
        let id_key = encode_str_key(snap_id);
        let new_raw = bson::to_vec(doc)?;
        let new_x = snapshot_index_entries(doc);
        self.upsert_doc_cas(
            &self.stats_ks,
            "ai_snapshots",
            &id_key,
            &new_raw,
            &new_x,
            snapshot_index_entries,
        )
        .await
    }

    pub async fn upsert_pending_predictions_batch(
        &self,
        updates: Vec<PendingUpsert>,
    ) -> Result<()> {
        if updates.is_empty() {
            return Ok(());
        }
        let futs = stream::iter(updates)
            .map(|u| async move {
                let id_key = encode_str_key(&u.id);
                for _attempt in 0..4 {
                    let existing = self.get_doc_raw(&self.stats_ks, "ai_predictions", &id_key).await?;
                    match existing {
                        Some((old_raw, ver, _lk)) => {
                            let mut doc: Document = bson::from_slice(&old_raw)?;
                            if doc.get_str("status").ok() == Some("evaluated") {
                                return Ok(());
                            }
                            doc.insert("raw_pred", u.raw_pred);
                            doc.insert("pred", u.pred);
                            doc.insert("low", u.low);
                            doc.insert("high", u.high);
                            let new_raw = bson::to_vec(&doc)?;
                            if new_raw == old_raw {
                                return Ok(());
                            }
                            let old_doc: Document = bson::from_slice(&old_raw)?;
                            let old_x = prediction_index_entries(&old_doc);
                            let new_x = prediction_index_entries(&doc);
                            if self
                                .cas_update_doc(&self.stats_ks, "ai_predictions", &id_key, ver, &new_raw, &old_x, &new_x)
                                .await?
                            {
                                return Ok(());
                            }
                        }
                        None => {
                            let new_raw = bson::to_vec(&u.insert_doc)?;
                            let new_x = prediction_index_entries(&u.insert_doc);
                            if self
                                .cas_insert_doc(&self.stats_ks, "ai_predictions", &id_key, &new_raw, &new_x)
                                .await?
                            {
                                return Ok(());
                            }
                        }
                    }
                }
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

    pub async fn apply_prediction_eval_batch(
        &self,
        updates: Vec<(Vec<u8>, Vec<u8>, i64, Document)>,
    ) -> Result<()> {
        if updates.is_empty() {
            return Ok(());
        }
        let futs = stream::iter(updates)
            .map(|(id_key, old_raw, ver, new_doc)| async move {
                let old_doc: Document = bson::from_slice(&old_raw)?;
                let old_x = prediction_index_entries(&old_doc);
                let new_x = prediction_index_entries(&new_doc);
                let new_raw = bson::to_vec(&new_doc)?;
                let _ = self
                    .cas_update_doc(&self.stats_ks, "ai_predictions", &id_key, ver, &new_raw, &old_x, &new_x)
                    .await?;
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
        let futs = stream::iter(items)
            .map(|(id, mut set_doc, first_day)| async move {
                let id_key = encode_str_key(&id);
                for _attempt in 0..4 {
                    match self.get_doc_raw(&self.stats_ks, "ai_patterns", &id_key).await? {
                        Some((old_raw, ver, _)) => {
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
                            if self
                                .cas_update_doc(&self.stats_ks, "ai_patterns", &id_key, ver, &new_raw, &old_x, &new_x)
                                .await?
                            {
                                return Ok(());
                            }
                        }
                        None => {
                            set_doc.insert("_id", id.clone());
                            set_doc.insert("first", first_day.clone());
                            let new_raw = bson::to_vec(&set_doc)?;
                            let new_x = pattern_doc_index_entries(&set_doc);
                            if self
                                .cas_insert_doc(&self.stats_ks, "ai_patterns", &id_key, &new_raw, &new_x)
                                .await?
                            {
                                return Ok(());
                            }
                        }
                    }
                }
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

    pub async fn upsert_pattern_checks_batch(&self, items: Vec<(String, Document)>) -> Result<()> {
        if items.is_empty() {
            return Ok(());
        }
        let futs = stream::iter(items)
            .map(|(id, doc)| async move {
                let id_key = encode_str_key(&id);
                let new_raw = bson::to_vec(&doc)?;
                let new_x = pattern_check_index_entries(&doc);
                self.upsert_doc_cas(
                    &self.stats_ks,
                    "ai_pattern_checks",
                    &id_key,
                    &new_raw,
                    &new_x,
                    pattern_check_index_entries,
                )
                .await
            })
            .buffer_unordered(16)
            .collect::<Vec<_>>()
            .await;
        for r in futs {
            r?;
        }
        Ok(())
    }

    pub async fn find_patterns(&self, tid: &str, metal_bson: &str) -> Result<Vec<Document>> {
        let ks = &self.stats_ks;
        let stmt = self
            .prep(
                &format!("SELECT id FROM {ks}.x_ai_patterns WHERE i = ? AND p = ? AND c >= ? AND c < ?"),
                None,
            )
            .await?;
        let p = encode_str_key(tid);
        let c_lo = encode_str_key(metal_bson);
        let c_hi = successor(&c_lo).unwrap_or_else(|| vec![0xFF; 4]);
        let rows = self
            .session
            .execute_unpaged(&stmt, ("tid_1_c_1", p, c_lo, c_hi))
            .await?
            .into_rows_result()?;
        let mut ids = Vec::new();
        let mut seen = HashSet::new();
        for row in rows.rows::<(Vec<u8>,)>()? {
            let (id,) = row?;
            if seen.insert(id.clone()) {
                ids.push(id);
            }
        }
        let docs = self.batch_get_docs(ks, "ai_patterns", &ids).await?;
        let mut out = Vec::with_capacity(docs.len());
        for (_, raw, _) in docs {
            if let Ok(doc) = bson::from_slice::<Document>(&raw) {
                if doc.get_str("tid").ok() == Some(tid) && doc.get_str("c").ok() == Some(metal_bson) {
                    out.push(doc);
                }
            }
        }
        Ok(out)
    }

    pub async fn find_pattern_checks(&self, tid: &str, metal_bson: &str, after_day: &str) -> Result<Vec<Document>> {
        let ks = &self.stats_ks;
        let stmt = self
            .prep(
                &format!("SELECT id FROM {ks}.x_ai_pattern_checks WHERE i = ? AND p = ? AND c > ? AND c < ?"),
                None,
            )
            .await?;
        let p = encode_str_key(tid);
        let mut c_lo = encode_str_key(metal_bson);
        let c_hi = successor(&c_lo).unwrap_or_else(|| vec![0xFF; 4]);
        c_lo.extend_from_slice(&encode_str_key(after_day));
        let rows = self
            .session
            .execute_unpaged(&stmt, ("tid_1_c_1_day_1", p, c_lo, c_hi))
            .await?
            .into_rows_result()?;
        let mut ids = Vec::new();
        let mut seen = HashSet::new();
        for row in rows.rows::<(Vec<u8>,)>()? {
            let (id,) = row?;
            if seen.insert(id.clone()) {
                ids.push(id);
            }
        }
        let docs = self.batch_get_docs(ks, "ai_pattern_checks", &ids).await?;
        let mut out = Vec::with_capacity(docs.len());
        for (_, raw, _) in docs {
            if let Ok(doc) = bson::from_slice::<Document>(&raw) {
                if doc.get_str("tid").ok() == Some(tid)
                    && doc.get_str("c").ok() == Some(metal_bson)
                    && doc.get_str("day").unwrap_or_default() > after_day
                {
                    out.push(doc);
                }
            }
        }
        out.sort_by(|a, b| a.get_str("day").unwrap_or_default().cmp(b.get_str("day").unwrap_or_default()));
        Ok(out)
    }

    // ---------- Forecast predictions storage (fc_predictions) ----------

    pub async fn find_fc_pending(&self, tid: &str, metal_bson: &str, today: &str) -> Result<Vec<(Vec<u8>, Vec<u8>, i64, FcPredDoc)>> {
        let ks = &self.stats_ks;
        let stmt = self
            .prep(
                &format!("SELECT id FROM {ks}.x_fc_predictions WHERE i = ? AND p = ? AND c >= ? AND c < ?"),
                None,
            )
            .await?;
        let p = encode_str_key(tid);
        let mut prefix = encode_str_key(metal_bson);
        prefix.extend_from_slice(&encode_str_key("pending"));
        let mut c_lo = prefix.clone();
        c_lo.push(4);
        let mut c_hi = prefix;
        c_hi.extend_from_slice(&encode_str_key(today));
        let rows = self
            .session
            .execute_unpaged(&stmt, ("tid_1_c_1_st_1_to_1", p, c_lo, c_hi))
            .await?
            .into_rows_result()?;
        let mut ids = Vec::new();
        let mut seen = HashSet::new();
        for row in rows.rows::<(Vec<u8>,)>()? {
            let (id,) = row?;
            if seen.insert(id.clone()) {
                ids.push(id);
            }
        }
        let docs = self.batch_get_docs(ks, "fc_predictions", &ids).await?;
        let mut out = Vec::new();
        for (k, raw, ver) in docs {
            if let Ok(doc) = decode_fc_pred_bson(&raw) {
                if doc.tenant_id == tid
                    && metal_to_bson(&doc.metal) == metal_bson
                    && doc.status == "pending"
                    && doc.to.as_str() < today
                {
                    out.push((k, raw, ver, doc));
                }
            }
        }
        Ok(out)
    }

    pub async fn find_fc_done(&self, tid: &str, metal_bson: &str, limit: i32) -> Result<Vec<FcPredDoc>> {
        let ks = &self.stats_ks;
        let stmt = self
            .prep(
                &format!("SELECT id FROM {ks}.x_fc_predictions WHERE i = ? AND p = ? AND c >= ? AND c < ? LIMIT ?"),
                None,
            )
            .await?;
        let p = encode_str_key(tid);
        let mut c_lo = encode_str_key(metal_bson);
        c_lo.extend_from_slice(&encode_str_key("done"));
        let c_hi = successor(&c_lo).unwrap_or_else(|| vec![0xFF; 4]);
        let rows = self
            .session
            .execute_unpaged(&stmt, ("tid_1_c_1_st_1_e_at_-1", p, c_lo, c_hi, limit))
            .await?
            .into_rows_result()?;
        let mut ids = Vec::new();
        let mut seen = HashSet::new();
        for row in rows.rows::<(Vec<u8>,)>()? {
            let (id,) = row?;
            if seen.insert(id.clone()) {
                ids.push(id);
            }
        }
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
        let p = encode_str_key(tid);
        let mut c_lo = encode_str_key(metal_bson);
        c_lo.extend_from_slice(&encode_str_key(status));
        if let Some(hit) = hit_only {
            c_lo.extend_from_slice(&[9u8, if hit { 1 } else { 0 }]);
        }
        let c_hi = successor(&c_lo).unwrap_or_else(|| vec![0xFF; 4]);
        let stmt = self
            .prep(
                &format!("SELECT COUNT(*) FROM {ks}.x_fc_predictions WHERE i = ? AND p = ? AND c >= ? AND c < ?"),
                None,
            )
            .await?;
        let rows = self
            .session
            .execute_unpaged(&stmt, ("tid_1_c_1_st_1_hit_1", p, c_lo, c_hi))
            .await?
            .into_rows_result()?;
        if let Some((cnt,)) = rows.maybe_first_row::<(i64,)>()? {
            return Ok(cnt);
        }
        Ok(0)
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
                let _ = self
                    .cas_update_doc(&self.stats_ks, "fc_predictions", &id_key, ver, &new_raw, &old_x, &new_x)
                    .await?;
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
        let futs = stream::iter(items)
            .map(|(id, insert_doc)| async move {
                let id_key = encode_str_key(&id);
                for _attempt in 0..4 {
                    match self.get_doc_raw(&self.stats_ks, "fc_predictions", &id_key).await? {
                        Some((old_raw, ver, _)) => {
                            let mut doc: Document = bson::from_slice(&old_raw)?;
                            if doc.get_str("st").ok() == Some("done") {
                                return Ok(());
                            }
                            for k in ["pred", "low", "high", "raw", "mods"] {
                                if let Some(v) = insert_doc.get(k) {
                                    doc.insert(k, v.clone());
                                }
                            }
                            let new_raw = bson::to_vec(&doc)?;
                            if new_raw == old_raw {
                                return Ok(());
                            }
                            let old_doc: Document = bson::from_slice(&old_raw)?;
                            let old_x = fc_pred_index_entries(&old_doc);
                            let new_x = fc_pred_index_entries(&doc);
                            if self
                                .cas_update_doc(&self.stats_ks, "fc_predictions", &id_key, ver, &new_raw, &old_x, &new_x)
                                .await?
                            {
                                return Ok(());
                            }
                        }
                        None => {
                            let new_raw = bson::to_vec(&insert_doc)?;
                            let new_x = fc_pred_index_entries(&insert_doc);
                            if self
                                .cas_insert_doc(&self.stats_ks, "fc_predictions", &id_key, &new_raw, &new_x)
                                .await?
                            {
                                return Ok(());
                            }
                        }
                    }
                }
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

    // ---------- Internal CAS primitives ----------

    async fn upsert_doc_cas<F>(
        &self,
        ks: &str,
        col: &str,
        id_key: &[u8],
        new_raw: &[u8],
        new_x: &[(String, Vec<u8>, Vec<u8>)],
        index_fn: F,
    ) -> Result<()>
    where
        F: Fn(&Document) -> Vec<(String, Vec<u8>, Vec<u8>)>,
    {
        for _attempt in 0..4 {
            match self.get_doc_raw(ks, col, id_key).await? {
                Some((old_raw, ver, _)) => {
                    if old_raw == new_raw {
                        return Ok(());
                    }
                    let old_doc: Document = bson::from_slice(&old_raw)?;
                    let old_x = index_fn(&old_doc);
                    if self
                        .cas_update_doc(ks, col, id_key, ver, new_raw, &old_x, new_x)
                        .await?
                    {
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

    async fn cas_insert_doc(
        &self,
        ks: &str,
        col: &str,
        id_key: &[u8],
        new_raw: &[u8],
        new_x: &[(String, Vec<u8>, Vec<u8>)],
    ) -> Result<bool> {
        self.write_x_entries(ks, col, id_key, new_x).await?;
        let stmt = self
            .prep(
                &format!("INSERT INTO {ks}.d_{col} (k, doc, v, lk) VALUES (?, ?, ?, ?) IF NOT EXISTS"),
                None,
            )
            .await?;
        let res = self
            .session
            .execute_unpaged(&stmt, (id_key, new_raw, 1i64, ""))
            .await?
            .into_rows_result()?;
        let applied = res
            .first_row::<(bool,)>()
            .map(|(a,)| a)
            .unwrap_or(false);
        if !applied {
            self.delete_x_entries(ks, col, id_key, new_x).await?;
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
        old_x: &[(String, Vec<u8>, Vec<u8>)],
        new_x: &[(String, Vec<u8>, Vec<u8>)],
    ) -> Result<bool> {
        let old_set: HashSet<&(String, Vec<u8>, Vec<u8>)> = old_x.iter().collect();
        let new_set: HashSet<&(String, Vec<u8>, Vec<u8>)> = new_x.iter().collect();
        let to_add: Vec<(String, Vec<u8>, Vec<u8>)> = new_x
            .iter()
            .filter(|e| !old_set.contains(e))
            .cloned()
            .collect();
        let to_del: Vec<(String, Vec<u8>, Vec<u8>)> = old_x
            .iter()
            .filter(|e| !new_set.contains(e))
            .cloned()
            .collect();

        if !to_add.is_empty() {
            self.write_x_entries(ks, col, id_key, &to_add).await?;
        }
        let stmt = self
            .prep(
                &format!("UPDATE {ks}.d_{col} SET doc = ?, v = ?, lk = '' WHERE k = ? IF v = ? AND lk = ''"),
                None,
            )
            .await?;
        let res = self
            .session
            .execute_unpaged(&stmt, (new_raw, expect_ver + 1, id_key, expect_ver))
            .await?
            .into_rows_result()?;
        let applied = res
            .maybe_first_row::<(bool,)>()
            .ok()
            .flatten()
            .map(|(a,)| a)
            .unwrap_or(false);
        if applied {
            if !to_del.is_empty() {
                let _ = self.delete_x_entries(ks, col, id_key, &to_del).await;
            }
        } else if !to_add.is_empty() {
            let _ = self.delete_x_entries(ks, col, id_key, &to_add).await;
        }
        Ok(applied)
    }

    async fn write_x_entries(
        &self,
        ks: &str,
        col: &str,
        id_key: &[u8],
        entries: &[(String, Vec<u8>, Vec<u8>)],
    ) -> Result<()> {
        if entries.is_empty() {
            return Ok(());
        }
        let stmt = self
            .prep(
                &format!("INSERT INTO {ks}.x_{col} (i, p, c, id) VALUES (?, ?, ?, ?)"),
                None,
            )
            .await?;
        if entries.len() == 1 {
            let (i, p, c) = &entries[0];
            self.session
                .execute_unpaged(&stmt, (i.as_str(), p.as_slice(), c.as_slice(), id_key))
                .await?;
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

    async fn delete_x_entries(
        &self,
        ks: &str,
        col: &str,
        id_key: &[u8],
        entries: &[(String, Vec<u8>, Vec<u8>)],
    ) -> Result<()> {
        if entries.is_empty() {
            return Ok(());
        }
        let stmt = self
            .prep(
                &format!("DELETE FROM {ks}.x_{col} WHERE i = ? AND p = ? AND c = ? AND id = ?"),
                None,
            )
            .await?;
        if entries.len() == 1 {
            let (i, p, c) = &entries[0];
            self.session
                .execute_unpaged(&stmt, (i.as_str(), p.as_slice(), c.as_slice(), id_key))
                .await?;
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

pub fn doc_i64(doc: &Document, k: &str) -> i64 {
    match doc.get(k) {
        Some(Bson::Int64(v)) => *v,
        Some(Bson::Int32(v)) => *v as i64,
        Some(Bson::Double(v)) => *v as i64,
        _ => 0,
    }
}

pub fn doc_f64(doc: &Document, k: &str) -> f64 {
    match doc.get(k) {
        Some(Bson::Double(v)) => *v,
        Some(Bson::Int64(v)) => *v as f64,
        Some(Bson::Int32(v)) => *v as f64,
        _ => 0.0,
    }
}

pub fn doc_dt(doc: &Document, k: &str) -> Option<DateTime<Utc>> {
    match doc.get(k) {
        Some(Bson::DateTime(dt)) => DateTime::from_timestamp_millis(dt.timestamp_millis()),
        _ => None,
    }
}

// ---------- docdb key encoding ----------

pub fn encode_str_key(s: &str) -> Vec<u8> {
    let mut b = Vec::with_capacity(s.len() + 3);
    b.push(4);
    for &byte in s.as_bytes() {
        if byte == 0 {
            b.push(0);
            b.push(0xFF);
        } else {
            b.push(byte);
        }
    }
    b.push(0);
    b.push(0);
    b
}

pub fn encode_null_key() -> Vec<u8> {
    vec![2, 0x10]
}

pub fn encode_datetime_key(dt: BsonDateTime) -> Vec<u8> {
    let millis = dt.timestamp_millis() as u64 ^ (1u64 << 63);
    let mut b = Vec::with_capacity(9);
    b.push(10);
    b.extend_from_slice(&millis.to_be_bytes());
    b
}

pub fn encode_bson_key(val: Option<&Bson>) -> Vec<u8> {
    match val {
        None | Some(Bson::Null) | Some(Bson::Undefined) => encode_null_key(),
        Some(Bson::String(s)) => encode_str_key(s),
        Some(Bson::DateTime(dt)) => encode_datetime_key(*dt),
        Some(Bson::Boolean(v)) => vec![9, if *v { 1 } else { 0 }],
        _ => encode_null_key(),
    }
}

pub fn invert_bytes(b: &[u8]) -> Vec<u8> {
    b.iter().map(|&x| !x).collect()
}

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

fn push_tid(doc: &Document, out: &mut Vec<(String, Vec<u8>, Vec<u8>)>) -> Vec<u8> {
    let tid_b = encode_bson_key(doc.get("tid"));
    if let Ok(t) = doc.get_str("tid") {
        if !t.is_empty() {
            out.push(("_tid".into(), tid_b.clone(), Vec::new()));
        }
    }
    tid_b
}

fn prediction_index_entries(doc: &Document) -> Vec<(String, Vec<u8>, Vec<u8>)> {
    let mut out = Vec::with_capacity(5);
    let tid_b = push_tid(doc, &mut out);
    let c_b = encode_bson_key(doc.get("c"));
    let status_b = encode_bson_key(doc.get("status"));
    let target_day_b = encode_bson_key(doc.get("target_day"));
    let eval_at_b = invert_bytes(&encode_bson_key(doc.get("eval_at")));
    let kind_b = encode_bson_key(doc.get("kind"));
    let made_day_b = invert_bytes(&encode_bson_key(doc.get("made_day")));
    let c_at_b = invert_bytes(&encode_bson_key(doc.get("c_at")));

    let mut c1 = c_b.clone();
    c1.extend_from_slice(&status_b);
    c1.extend_from_slice(&target_day_b);
    out.push(("tid_1_c_1_status_1_target_day_1".into(), tid_b.clone(), c1));

    let mut c2 = c_b.clone();
    c2.extend_from_slice(&eval_at_b);
    out.push(("tid_1_c_1_eval_at_-1".into(), tid_b.clone(), c2));

    let mut c3 = c_b.clone();
    c3.extend_from_slice(&kind_b);
    c3.extend_from_slice(&made_day_b);
    out.push(("tid_1_c_1_kind_1_made_day_-1".into(), tid_b.clone(), c3));

    let mut c4 = c_b;
    c4.extend_from_slice(&c_at_b);
    out.push(("tid_1_c_1_c_at_-1".into(), tid_b, c4));
    out
}

fn snapshot_index_entries(doc: &Document) -> Vec<(String, Vec<u8>, Vec<u8>)> {
    let mut out = Vec::with_capacity(2);
    let tid_b = push_tid(doc, &mut out);
    let mut c = encode_bson_key(doc.get("c"));
    c.extend_from_slice(&encode_bson_key(doc.get("kind")));
    c.extend_from_slice(&invert_bytes(&encode_bson_key(doc.get("made_day"))));
    out.push(("tid_1_c_1_kind_1_made_day_-1".into(), tid_b, c));
    out
}

fn pattern_doc_index_entries(doc: &Document) -> Vec<(String, Vec<u8>, Vec<u8>)> {
    let mut out = Vec::with_capacity(2);
    let tid_b = push_tid(doc, &mut out);
    let c = encode_bson_key(doc.get("c"));
    out.push(("tid_1_c_1".into(), tid_b, c));
    out
}

fn pattern_check_index_entries(doc: &Document) -> Vec<(String, Vec<u8>, Vec<u8>)> {
    let mut out = Vec::with_capacity(2);
    let tid_b = push_tid(doc, &mut out);
    let mut c = encode_bson_key(doc.get("c"));
    c.extend_from_slice(&encode_bson_key(doc.get("day")));
    out.push(("tid_1_c_1_day_1".into(), tid_b, c));
    out
}

pub fn fc_pred_index_entries(doc: &Document) -> Vec<(String, Vec<u8>, Vec<u8>)> {
    let mut out = Vec::with_capacity(4);
    let tid_b = push_tid(doc, &mut out);
    let c_b = encode_bson_key(doc.get("c"));
    let st_b = encode_bson_key(doc.get("st"));
    let to_b = encode_bson_key(doc.get("to"));
    let e_at_b = invert_bytes(&encode_bson_key(doc.get("e_at")));
    let hit_b = encode_bson_key(doc.get("hit"));

    let mut c1 = c_b.clone();
    c1.extend_from_slice(&st_b);
    c1.extend_from_slice(&to_b);
    out.push(("tid_1_c_1_st_1_to_1".into(), tid_b.clone(), c1));

    let mut c2 = c_b.clone();
    c2.extend_from_slice(&st_b);
    c2.extend_from_slice(&e_at_b);
    out.push(("tid_1_c_1_st_1_e_at_-1".into(), tid_b.clone(), c2));

    let mut c3 = c_b;
    c3.extend_from_slice(&st_b);
    c3.extend_from_slice(&hit_b);
    out.push(("tid_1_c_1_st_1_hit_1".into(), tid_b, c3));
    out
}

pub fn decode_prediction_bson(raw: &[u8]) -> Result<AiPredictionDoc> {
    let doc: Document = bson::from_slice(raw)?;
    Ok(AiPredictionDoc {
        id: doc.get_str("_id").unwrap_or_default().to_string(),
        tenant_id: doc.get_str("tid").unwrap_or_default().to_string(),
        metal: metal_from_bson(doc.get_str("c").unwrap_or_default()),
        kind: doc.get_str("kind").unwrap_or_default().to_string(),
        measure: doc.get_str("measure").unwrap_or_default().to_string(),
        target_id: doc.get_str("target_id").unwrap_or_default().to_string(),
        target_name: doc.get_str("target_name").unwrap_or_default().to_string(),
        made_day: doc.get_str("made_day").unwrap_or_default().to_string(),
        target_day: doc.get_str("target_day").unwrap_or_default().to_string(),
        horizon_days: doc_i64(&doc, "horizon_days") as i32,
        raw_predicted: doc_f64(&doc, "raw_pred"),
        predicted: doc_f64(&doc, "pred"),
        low: doc_f64(&doc, "low"),
        high: doc_f64(&doc, "high"),
        status: doc.get_str("status").unwrap_or_default().to_string(),
        actual: doc_f64(&doc, "actual"),
        abs_error: doc_f64(&doc, "abs_err"),
        pct_error: doc_f64(&doc, "pct_err"),
        within_range: doc.get_bool("in_rng").unwrap_or(false),
        achieved: doc.get_bool("achieved").unwrap_or(false),
        note: doc.get_str("note").unwrap_or_default().to_string(),
        evaluated_at: doc_dt(&doc, "eval_at"),
        created_at: doc_dt(&doc, "c_at").unwrap_or_else(Utc::now),
    })
}

pub fn decode_fc_pred_bson(raw: &[u8]) -> Result<FcPredDoc> {
    let doc: Document = bson::from_slice(raw)?;
    let mut models = HashMap::new();
    if let Ok(m) = doc.get_document("mods") {
        for (k, v) in m {
            let val = match v {
                Bson::Double(x) => *x,
                Bson::Int64(x) => *x as f64,
                Bson::Int32(x) => *x as f64,
                _ => 0.0,
            };
            models.insert(k.clone(), val);
        }
    }
    Ok(FcPredDoc {
        id: doc.get_str("_id").unwrap_or_default().to_string(),
        tenant_id: doc.get_str("tid").unwrap_or_default().to_string(),
        metal: metal_from_bson(doc.get_str("c").unwrap_or_default()),
        kind: doc.get_str("kind").unwrap_or_default().to_string(),
        measure: doc.get_str("ms").unwrap_or_default().to_string(),
        horizon: doc.get_str("hz").unwrap_or_default().to_string(),
        made: doc.get_str("made").unwrap_or_default().to_string(),
        from: doc.get_str("from").unwrap_or_default().to_string(),
        to: doc.get_str("to").unwrap_or_default().to_string(),
        predicted: doc_f64(&doc, "pred"),
        low: doc_f64(&doc, "low"),
        high: doc_f64(&doc, "high"),
        raw: doc_f64(&doc, "raw"),
        models,
        status: doc.get_str("st").unwrap_or_default().to_string(),
        actual: doc_f64(&doc, "act"),
        error: doc_f64(&doc, "err"),
        hit: doc.get_bool("hit").unwrap_or(false),
        judged_at: doc_dt(&doc, "e_at"),
    })
}
