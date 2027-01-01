//! docdb: the document store the older modules read and write, on MongoDB: one document by key, a company's documents,
//! and ranges of an index's keys (docidx.rs). A key is a value's order-preserving bytes (encode_str_key for a text _id).
//! A range read becomes a MongoDB query on the index's fields, sorted as the index is; each document it returns is then
//! checked against the range by its own entries, so callers get exactly the entries they asked for, in the index's
//! order, as before. The statistics', MCX and AES reads are plain MongoDB queries on their own collections.
//!
//! A change through replace_doc_cas lands only on the document as it was read (compare and set): another writer's
//! change in between makes it fail, and update_doc_with reads again and retries.
//!
//! A change of several documents runs in ops::tx: every call here made inside it joins one MongoDB transaction.

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use bson::raw::{RawBsonRef, RawDocument};
use bson::{doc, Bson, DateTime as BsonDateTime, Document, RawDocumentBuf};
use chrono::{DateTime, Utc};
use dashmap::DashMap;
use futures::stream::{self, StreamExt};
use mongodb::options::ClientOptions;
use rustc_hash::{FxBuildHasher, FxHashMap};

use crate::auth::AuthState;
use crate::config::Config;
use crate::db::{current_tx, map_err, with_session, DbError, Rows, Tx};
use crate::docidx::{encode_bson_val, entries_of, fnv1a_bucket, spec_entries, specs_for, unique_keys, IdxSpec, GLOBAL_BUCKETS};
use crate::models::{metal_from_bson, metal_to_bson, AiPredictionDoc, FcPredDoc, McxDayBar, McxExpiryDoc, McxTickPoint};

tokio::task_local! {
    /// JOINED marks what an older module runs in its own transaction (ops::tx), whose calls here all join it. A newer
    /// module's transaction is left alone: what it asks of the older ones inside it (an order's reminder, with its
    /// notice) is written at once, whatever becomes of the transaction, as it may run several times.
    static JOINED: ();
}

/// joined runs f with every DocDb call it makes joining the task's transaction.
pub async fn joined<F: std::future::Future>(f: F) -> F::Output {
    JOINED.scope((), f).await
}

/// tx is the transaction DocDb's calls join: an older module's own, or none.
fn tx() -> Option<Arc<Tx>> {
    JOINED.try_with(|()| ()).ok().and_then(|()| current_tx())
}

/// DocRow is a document as read: its key, its BSON bytes and its version.
pub type DocRow = (Vec<u8>, Vec<u8>, i64);

/// Shape is an index as a range read walks it: its fields in order (true for descending), whether it is bucketed (an
/// index across companies), its docidx definition when it has one, and the query its partial filter adds.
struct Shape {
    fields: Vec<(String, bool)>,
    bucketed: bool,
    spec: Option<&'static IdxSpec>,
    filter: Document,
}

impl Shape {
    /// entries are a document's entries in this index (none when its partial filter leaves the document out).
    fn entries(&self, doc: &Document, key: &[u8]) -> Vec<(Vec<u8>, Vec<u8>)> {
        match self.spec {
            Some(spec) => spec_entries(spec, doc, key),
            None => entries_of(&self.fields, self.bucketed, doc, key),
        }
    }
}

/// Range is what a range read asks for: the first field's key p (a bucketed index's bucket), entries from lo (after it
/// when lo_strict) up to hi (not included), the index's order or its reverse, at most limit entries, and in a bucketed
/// index at most per_bucket entries of each bucket.
#[derive(Clone, Copy, Default)]
struct Range<'a> {
    p: Option<&'a [u8]>,
    lo: Option<&'a [u8]>,
    hi: Option<&'a [u8]>,
    lo_strict: bool,
    reverse: bool,
    limit: Option<usize>,
    per_bucket: Option<usize>,
}

/// Hit is a document a range read found: its key, its version and the document.
struct Hit {
    key: Vec<u8>,
    ver: i64,
    doc: Document,
}

#[derive(Clone)]
pub struct DocDb {
    pub mongo: mongodb::Client,
    pub main_db: String,
    pub files_db: String,
    /// The statistics' databases these reads use: gathered data (metal_rates), relations (ai_patterns) and predictions.
    pub stats_data_db: String,
    pub stats_rel_db: String,
    pub stats_pred_db: String,
    mcx_exp_cache: Arc<DashMap<String, (Instant, McxExpiryDoc), FxBuildHasher>>,
    /// shapes caches each index's shape by "collection/index" (None: an index nothing defines, which holds nothing).
    shapes: Arc<DashMap<String, Option<Arc<Shape>>, FxBuildHasher>>,
}

impl DocDb {
    pub fn clone_arc_fields(&self) -> Self { self.clone() }

    /// connect opens MongoDB (MONGODB_URI) and waits until it answers: a replica set that has just started takes a few
    /// seconds to elect its primary.
    pub async fn connect(cfg: &Config) -> Result<Self> {
        let mut opts = ClientOptions::parse(&cfg.mongodb_uri).await.context("read MONGODB_URI")?;
        opts.app_name = Some("annexone".into());
        opts.max_pool_size = Some(256);
        opts.min_pool_size = Some(4);
        opts.server_selection_timeout = Some(Duration::from_secs(10));
        opts.connect_timeout = Some(Duration::from_secs(8));
        let mongo = mongodb::Client::with_options(opts).context("open MongoDB")?;
        let mut tries = 0;
        loop {
            match mongo.database("admin").run_command(doc! {"ping": 1}).await {
                Ok(_) => break,
                Err(e) if tries < 45 => {
                    tries += 1;
                    tracing::warn!("MongoDB is not ready yet ({e}); trying again");
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
                Err(e) => return Err(anyhow::Error::new(e).context("connect MongoDB")),
            }
        }
        Ok(Self {
            mongo,
            main_db: cfg.database.clone(),
            files_db: cfg.files_database.clone(),
            stats_data_db: cfg.stats_db("data"),
            stats_rel_db: cfg.stats_db("relations"),
            stats_pred_db: cfg.stats_db("predictions"),
            mcx_exp_cache: Arc::new(DashMap::with_hasher_and_shard_amount(FxBuildHasher, 8)),
            shapes: Arc::new(DashMap::with_hasher_and_shard_amount(FxBuildHasher, 16)),
        })
    }

    fn coll(&self, dbn: &str, col: &str) -> mongodb::Collection<Document> {
        self.mongo.database(dbn).collection(col)
    }

    fn raw(&self, dbn: &str, col: &str) -> mongodb::Collection<RawDocumentBuf> {
        self.mongo.database(dbn).collection(col)
    }

    /// rows reads the documents a query finds, in the given order, as DocRows.
    async fn rows(&self, dbn: &str, col: &str, filter: Document, sort: Document, limit: Option<i64>) -> Result<Vec<DocRow>> {
        let coll = self.raw(dbn, col);
        let mut find = coll.find(filter).sort(sort);
        if let Some(n) = limit {
            if n <= 0 {
                return Ok(Vec::new());
            }
            find = find.limit(n);
        }
        Ok(Rows::start(find, tx()).await?.all().await?.into_iter().filter_map(row_of).collect())
    }

    pub async fn get_doc_raw(&self, dbn: &str, col: &str, id_key: &[u8]) -> Result<Option<(Vec<u8>, i64, String)>> {
        let Some(id) = id_of(id_key) else { return Ok(None) };
        let found = with_session!(tx(), self.raw(dbn, col).find_one(doc! {"_id": id})).map_err(map_err)?;
        Ok(found.map(|r| {
            let b = r.into_bytes();
            let v = ver_of(&b);
            (b, v, String::new())
        }))
    }

    /// batch_get_docs reads documents by key, in the keys' order (a key given twice comes once; a missing one not).
    pub async fn batch_get_docs(&self, dbn: &str, col: &str, id_keys: &[Vec<u8>]) -> Result<Vec<DocRow>> {
        if id_keys.is_empty() {
            return Ok(Vec::new());
        }
        let coll = self.raw(dbn, col);
        let chunks: Vec<Vec<Bson>> = id_keys.chunks(500).map(|c| c.iter().filter_map(|k| id_of(k)).collect()).collect();
        let found: Vec<Result<Vec<RawDocumentBuf>>> = stream::iter(chunks)
            .map(|ids| {
                let coll = coll.clone();
                async move {
                    Ok(Rows::start(coll.find(doc! {"_id": {"$in": ids}}), tx()).await?.all().await?)
                }
            })
            .buffer_unordered(8)
            .collect()
            .await;
        let mut map: FxHashMap<Vec<u8>, (Vec<u8>, i64)> = FxHashMap::with_capacity_and_hasher(id_keys.len(), FxBuildHasher);
        for res in found {
            for (k, b, v) in res?.into_iter().filter_map(row_of) {
                map.insert(k, (b, v));
            }
        }
        Ok(id_keys
            .iter()
            .filter_map(|k| map.remove_entry(k).map(|(ko, (doc, v))| (ko, doc, v)))
            .collect())
    }

    /// find_by_tid reads every document of a company, by key.
    pub async fn find_by_tid(&self, dbn: &str, col: &str, tid: &str) -> Result<Vec<DocRow>> {
        if tid.is_empty() {
            return Ok(Vec::new());
        }
        let found = Rows::start(self.raw(dbn, col).find(doc! {"tid": tid}), tx()).await?.all().await?;
        let mut rows: Vec<DocRow> = found.into_iter().filter(|r| r.get_str("tid").ok() == Some(tid)).filter_map(row_of).collect();
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(rows)
    }

    pub async fn find_default_plan(&self) -> Result<Option<Vec<u8>>> {
        let found = self.raw(&self.main_db, "plans").find_one(doc! {"dflt": true}).sort(doc! {"_id": 1}).await?;
        Ok(found.map(RawDocumentBuf::into_bytes))
    }

    /// find_aes_invoices_to reads the bills sent to a business over AES, the latest first.
    pub async fn find_aes_invoices_to(&self, tid: &str) -> Result<Vec<DocRow>> {
        if tid.is_empty() {
            return Ok(Vec::new());
        }
        // The newest 5,000: anyone may send a company bills, and no sender may make its book heavy to work out.
        self.rows(&self.main_db, "invoices", doc! {"aes_to": tid, "is_delete": {"$ne": true}}, doc! {"aes_at": -1, "_id": 1}, Some(5000)).await
    }

    pub async fn find_mcx_expiry_doc(&self, commodity: &str) -> Result<McxExpiryDoc> {
        if let Some(entry) = self.mcx_exp_cache.get(commodity) {
            if entry.0.elapsed() < Duration::from_secs(30) {
                return Ok(entry.1.clone());
            }
        }
        let k = encode_str_key(commodity);
        let doc_out = match self.get_doc_raw(&self.main_db, "mcx_expiries", &k).await? {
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
                    match elem.key().as_str() {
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

    /// find_mcx_days reads a symbol's daily closes from a day on, oldest first.
    pub async fn find_mcx_days(&self, sym: &str, from_day: &str) -> Result<Vec<McxDayBar>> {
        let docs = self.rows(&self.main_db, "mcx_days", doc! {"sym": sym, "day": {"$gte": from_day}}, doc! {"day": 1}, None).await?;
        let mut out = Vec::with_capacity(docs.len());
        for (_, raw, _) in docs {
            if let Ok(rd) = RawDocument::from_bytes(&raw) {
                let (mut day, mut expiry, mut close_paise) = (String::new(), String::new(), 0i64);
                for elem in rd.iter_elements().flatten() {
                    match elem.key().as_str() {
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

    /// find_mcx_ticks reads a symbol's prices since a time, oldest first.
    pub async fn find_mcx_ticks(&self, sym: &str, since: DateTime<Utc>) -> Result<Vec<McxTickPoint>> {
        let from = BsonDateTime::from_millis(since.timestamp_millis());
        let docs = self.rows(&self.main_db, "mcx_ticks", doc! {"sym": sym, "at": {"$gte": from}}, doc! {"at": 1}, None).await?;
        let mut out = Vec::with_capacity(docs.len());
        for (_, raw, _) in docs {
            if let Ok(rd) = RawDocument::from_bytes(&raw) {
                let (mut expiry, mut at, mut price_paise) = (String::new(), None, 0i64);
                for elem in rd.iter_elements().flatten() {
                    match elem.key().as_str() {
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

    /// count_mcx_docs counts a symbol's documents in an MCX collection (by the index's first field, the symbol).
    pub async fn count_mcx_docs(&self, col: &str, idx_name: &str, sym: &str) -> i64 {
        let field = self.shape(col, idx_name).map(|s| s.fields[0].0.clone()).unwrap_or_else(|| "sym".into());
        self.coll(&self.main_db, col).count_documents(doc! {field: sym}).await.map(|n| n as i64).unwrap_or(0)
    }

    /// find_aes_company finds the business an AES bill goes to: by username (a company's, or the company of an active
    /// user who has it), else by GSTIN. The flag says whether it was found by username. Several businesses may give the same
    /// GSTIN while none has it verified: then it is the one the seller confirmed (ok), or none (aes.rs, gstin_holders).
    pub async fn find_aes_company(&self, username: &str, gstin: &str, ok: &str) -> Result<Option<(Vec<u8>, bool)>> {
        let dbn = &self.main_db;
        if !username.is_empty() {
            if let Some(raw) = self.raw(dbn, "companies").find_one(doc! {"uname": username}).sort(doc! {"_id": 1}).await? {
                return Ok(Some((raw.into_bytes(), true)));
            }
            if let Some(uraw) = self.raw(dbn, "users").find_one(doc! {"uname": username}).sort(doc! {"_id": 1}).await? {
                if uraw.get_bool("active").unwrap_or(false) {
                    if let Ok(utid) = uraw.get_str("tid") {
                        if let Some((raw, _, _)) = self.get_doc_raw(dbn, "companies", &encode_str_key(utid)).await? {
                            return Ok(Some((raw, true)));
                        }
                    }
                }
            }
        }
        if !gstin.is_empty() {
            if let Some(raw) = self.raw(dbn, "companies").find_one(doc! {"gstin": gstin, "gstin_ok": true}).await? {
                return Ok(Some((raw.into_bytes(), false)));
            }
            if !ok.is_empty() {
                if let Some(raw) = self.raw(dbn, "companies").find_one(doc! {"_id": ok, "gstin": gstin}).await? {
                    return Ok(Some((raw.into_bytes(), false)));
                }
            }
        }
        Ok(None)
    }

    /// gstin_verified_for says whether a company other than tid (blank: any) has this GSTIN verified as its own.
    pub async fn gstin_verified_for(&self, gstin: &str, tid: &str) -> Result<bool> {
        Ok(self.raw(&self.main_db, "companies").find_one(doc! {"gstin": gstin, "gstin_ok": true, "_id": {"$ne": tid}}).projection(doc! {"_id": 1}).await?.is_some())
    }

    /// find_pending_predictions reads a company's predictions still waiting whose day has passed, the oldest first.
    pub async fn find_pending_predictions(
        &self,
        tid: &str,
        metal_bson: &str,
        today_str: &str,
        limit: i32,
    ) -> Result<Vec<(Vec<u8>, Vec<u8>, i64, AiPredictionDoc)>> {
        let q = doc! {"tid": tid, "c": metal_bson, "status": "pending", "target_day": {"$gte": "", "$lt": today_str}};
        let docs = self.rows(&self.stats_pred_db, "ai_predictions", q, doc! {"target_day": 1, "_id": 1}, Some(i64::from(limit) * 2)).await?;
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

    /// find_all_predictions reads a company's predictions of a metal, the newest first.
    pub async fn find_all_predictions(&self, tid: &str, metal_bson: &str, limit: i32) -> Result<Vec<AiPredictionDoc>> {
        let docs = self.rows(&self.stats_pred_db, "ai_predictions", doc! {"tid": tid, "c": metal_bson}, doc! {"c_at": -1, "_id": 1}, Some(i64::from(limit))).await?;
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
        Ok(self.coll(&self.stats_pred_db, "ai_predictions").count_documents(doc! {"tid": tid, "c": metal_bson}).await? as i64)
    }

    pub async fn save_snapshot(&self, snap_id: &str, doc: &Document) -> Result<()> {
        self.coll(&self.stats_pred_db, "ai_snapshots").replace_one(doc! {"_id": snap_id}, with_id(snap_id, doc)).upsert(true).await?;
        Ok(())
    }

    /// upsert_pending_predictions_batch updates each prediction's figures unless it was already judged, or adds it.
    pub async fn upsert_pending_predictions_batch(&self, updates: Vec<PendingUpsert>) -> Result<()> {
        if updates.is_empty() {
            return Ok(());
        }
        let coll = self.coll(&self.stats_pred_db, "ai_predictions");
        let futs = stream::iter(updates)
            .map(|u| {
                let coll = coll.clone();
                async move {
                    let set = doc! {"$set": {"raw_pred": u.raw_pred, "pred": u.pred, "low": u.low, "high": u.high}};
                    let r = coll.update_one(doc! {"_id": &u.id, "status": {"$ne": "evaluated"}}, set).await?;
                    if r.matched_count == 0 {
                        insert_new(&coll, with_id(&u.id, &u.insert_doc)).await?;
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

    /// apply_prediction_eval_batch stores each judged prediction, if it is still as it was read.
    pub async fn apply_prediction_eval_batch(&self, updates: Vec<(Vec<u8>, Vec<u8>, i64, Document)>) -> Result<()> {
        self.cas_batch(&self.stats_pred_db, "ai_predictions", updates, 24).await
    }

    // ---------- Patterns storage (ai_patterns, ai_pattern_checks) ----------

    /// upsert_pattern_docs_batch stores each pattern's latest state; a new one also keeps the day it was first seen.
    pub async fn upsert_pattern_docs_batch(&self, items: Vec<(String, Document, String)>) -> Result<()> {
        if items.is_empty() {
            return Ok(());
        }
        let coll = self.coll(&self.stats_rel_db, "ai_patterns");
        let futs = stream::iter(items)
            .map(|(id, mut set_doc, first_day)| {
                let coll = coll.clone();
                async move {
                    set_doc.remove("_id");
                    let mut update = Document::new();
                    if !set_doc.contains_key("first") {
                        update.insert("$setOnInsert", doc! {"first": first_day});
                    }
                    if !set_doc.is_empty() {
                        update.insert("$set", set_doc);
                    }
                    if !update.is_empty() {
                        coll.update_one(doc! {"_id": &id}, update).upsert(true).await?;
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

    /// upsert_pattern_checks_batch stores each day's check of a pattern, whole.
    pub async fn upsert_pattern_checks_batch(&self, items: Vec<(String, Document)>) -> Result<()> {
        if items.is_empty() {
            return Ok(());
        }
        let coll = self.coll(&self.stats_rel_db, "ai_pattern_checks");
        let futs = stream::iter(items)
            .map(|(id, doc)| {
                let coll = coll.clone();
                async move {
                    coll.replace_one(doc! {"_id": &id}, with_id(&id, &doc)).upsert(true).await?;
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

    /// find_patterns reads a company's patterns of a metal: (series, pattern ID, the day first seen).
    pub async fn find_patterns(&self, tid: &str, metal_bson: &str) -> Result<Vec<(String, String, String)>> {
        let docs = self.rows(&self.stats_rel_db, "ai_patterns", doc! {"tid": tid, "c": metal_bson}, doc! {"_id": 1}, None).await?;
        let mut out = Vec::with_capacity(docs.len());
        for (_, raw, _) in docs {
            if let Ok(rd) = RawDocument::from_bytes(&raw) {
                let (mut doc_tid, mut doc_c, mut series, mut pid, mut first) = ("", "", "", "", "");
                for elem in rd.iter_elements().flatten() {
                    if let Ok(RawBsonRef::String(s)) = elem.value() {
                        match elem.key().as_str() {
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

    /// find_pattern_checks reads a company's pattern checks of a metal after a day, by day.
    pub async fn find_pattern_checks(&self, tid: &str, metal_bson: &str, after_day: &str) -> Result<Vec<(String, String, String, String, f64)>> {
        let q = doc! {"tid": tid, "c": metal_bson, "day": {"$gt": after_day}};
        let docs = self.rows(&self.stats_rel_db, "ai_pattern_checks", q, doc! {"day": 1, "_id": 1}, None).await?;
        let mut out = Vec::with_capacity(docs.len());
        for (_, raw, _) in docs {
            if let Ok(rd) = RawDocument::from_bytes(&raw) {
                let (mut doc_tid, mut doc_c, mut series, mut pid, mut day, mut status, mut gain) = ("", "", "", "", "", "", 0.0);
                for elem in rd.iter_elements().flatten() {
                    match elem.key().as_str() {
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

    /// find_fc_pending reads a company's forecasts still waiting whose last day has passed.
    pub async fn find_fc_pending(&self, tid: &str, metal_bson: &str, today: &str) -> Result<Vec<(Vec<u8>, Vec<u8>, i64, FcPredDoc)>> {
        let q = doc! {"tid": tid, "c": metal_bson, "st": "pending", "to": {"$gte": "", "$lt": today}};
        let docs = self.rows(&self.stats_pred_db, "fc_predictions", q, doc! {"to": 1, "_id": 1}, None).await?;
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

    /// find_fc_done reads a company's judged forecasts, the latest judged first.
    pub async fn find_fc_done(&self, tid: &str, metal_bson: &str, limit: i32) -> Result<Vec<FcPredDoc>> {
        let q = doc! {"tid": tid, "c": metal_bson, "st": "done"};
        let docs = self.rows(&self.stats_pred_db, "fc_predictions", q, doc! {"e_at": -1, "_id": 1}, Some(i64::from(limit))).await?;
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
        let mut q = doc! {"tid": tid, "c": metal_bson, "st": status};
        if let Some(hit) = hit_only {
            q.insert("hit", hit);
        }
        Ok(self.coll(&self.stats_pred_db, "fc_predictions").count_documents(q).await? as i64)
    }

    /// apply_fc_eval_batch stores each judged forecast, if it is still as it was read.
    pub async fn apply_fc_eval_batch(&self, updates: Vec<(Vec<u8>, Vec<u8>, i64, Document)>) -> Result<()> {
        self.cas_batch(&self.stats_pred_db, "fc_predictions", updates, 16).await
    }

    /// upsert_fc_pending_batch updates each forecast's figures unless it was already judged, or adds it.
    pub async fn upsert_fc_pending_batch(&self, items: Vec<(String, Document)>) -> Result<()> {
        if items.is_empty() {
            return Ok(());
        }
        let coll = self.coll(&self.stats_pred_db, "fc_predictions");
        let futs = stream::iter(items)
            .map(|(id, insert_doc)| {
                let coll = coll.clone();
                async move {
                    let mut set = Document::new();
                    for k in ["pred", "low", "high", "raw", "mods"] {
                        if let Some(v) = insert_doc.get(k) {
                            set.insert(k, v.clone());
                        }
                    }
                    let matched = if set.is_empty() {
                        coll.count_documents(doc! {"_id": &id}).await? > 0
                    } else {
                        coll.update_one(doc! {"_id": &id, "st": {"$ne": "done"}}, doc! {"$set": set}).await?.matched_count > 0
                    };
                    if !matched {
                        insert_new(&coll, with_id(&id, &insert_doc)).await?;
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

    /// cas_batch stores each (key, bytes as read, version, new document) where the document is still as read.
    async fn cas_batch(&self, dbn: &str, col: &str, updates: Vec<(Vec<u8>, Vec<u8>, i64, Document)>, lanes: usize) -> Result<()> {
        if updates.is_empty() {
            return Ok(());
        }
        let coll = self.coll(dbn, col);
        let futs = stream::iter(updates)
            .map(|(id_key, old_raw, _ver, new_doc)| {
                let coll = coll.clone();
                async move {
                    let Some(id) = id_of(&id_key) else { return Ok(()) };
                    let old: Document = bson::deserialize_from_slice(&old_raw)?;
                    let next = with_id_bson(&id, &new_doc);
                    coll.replace_one(doc! {"_id": id, "$expr": {"$eq": ["$$ROOT", {"$literal": old}]}}, next).await?;
                    Ok::<(), anyhow::Error>(())
                }
            })
            .buffer_unordered(lanes)
            .collect::<Vec<_>>()
            .await;
        for r in futs {
            r?;
        }
        Ok(())
    }

    // ---------- Generic docdb CRUD & index query API ----------

    pub async fn get_doc(&self, dbn: &str, col: &str, id: &str) -> Result<Option<(Document, i64)>> {
        let Some((raw, ver, _)) = self.get_doc_raw(dbn, col, &encode_str_key(id)).await? else {
            return Ok(None);
        };
        Ok(Some((bson::deserialize_from_slice(&raw)?, ver)))
    }

    /// insert_doc adds a document under its ID; a taken ID or unique value fails as "duplicate key error on col.index".
    pub async fn insert_doc(&self, dbn: &str, col: &str, id: &str, doc: &Document) -> Result<()> {
        match with_session!(tx(), self.coll(dbn, col).insert_one(with_id(id, doc))) {
            Ok(_) => Ok(()),
            Err(e) => Err(dup_or(col, e)),
        }
    }

    /// replace_doc_cas replaces a document only if it is still old_doc (as read); false when another change came first.
    /// expect_ver is the version read with it, which old_doc already stands for.
    pub async fn replace_doc_cas(&self, dbn: &str, col: &str, id: &str, expect_ver: i64, old_doc: &Document, new_doc: &Document) -> Result<bool> {
        let _ = expect_ver;
        let filter = doc! {"_id": id, "$expr": {"$eq": ["$$ROOT", {"$literal": old_doc.clone()}]}};
        match with_session!(tx(), self.coll(dbn, col).replace_one(filter, with_id(id, new_doc))) {
            Ok(r) => Ok(r.matched_count == 1),
            Err(e) => Err(dup_or(col, e)),
        }
    }

    pub async fn update_doc_with<F, R>(&self, dbn: &str, col: &str, id: &str, mut f: F) -> Result<Option<(Document, Document, R)>>
    where
        F: FnMut(&Document) -> Result<Option<(Document, R)>>,
    {
        for _ in 0..10 {
            let Some((old_doc, ver)) = self.get_doc(dbn, col, id).await? else {
                return Ok(None);
            };
            let Some((new_doc, out)) = f(&old_doc)? else {
                return Ok(None);
            };
            if self.replace_doc_cas(dbn, col, id, ver, &old_doc, &new_doc).await? {
                return Ok(Some((old_doc, new_doc, out)));
            }
        }
        anyhow::bail!("conflict updating {col}/{id}; try again")
    }

    pub async fn delete_doc(&self, dbn: &str, col: &str, id: &str) -> Result<Option<Document>> {
        Ok(with_session!(tx(), self.coll(dbn, col).find_one_and_delete(doc! {"_id": id})).map_err(map_err)?)
    }

    /// find_one_unique finds the document holding a key (each field's equality key, in order) in a unique index.
    pub async fn find_one_unique(&self, dbn: &str, col: &str, idx_name: &str, uk: &[u8]) -> Result<Option<(Document, i64)>> {
        let Some(spec) = specs_for(col).iter().find(|s| s.name == idx_name && s.unique) else {
            return Ok(None);
        };
        let mut q = Document::new();
        let mut off = 0;
        for (f, _) in spec.fields {
            let Some((v, len)) = decode_val(&uk[off..], true) else { return Ok(None) };
            q.insert(*f, v);
            off += len;
        }
        let q = with_filter(q, &spec.filter());
        let mut cur = Rows::start(self.raw(dbn, col).find(q).sort(doc! {"_id": 1}).limit(64), tx()).await?;
        while let Some(raw) = cur.next().await? {
            let doc: Document = bson::deserialize_from_slice(raw.as_bytes())?;
            if unique_keys(col, &doc).iter().any(|(n, k)| n == idx_name && k.as_slice() == uk) {
                let ver = ver_of(raw.as_bytes());
                return Ok(Some((doc, ver)));
            }
        }
        Ok(None)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn query_idx_ids(
        &self,
        dbn: &str,
        col: &str,
        idx_name: &str,
        p: Vec<u8>,
        c_lo: Option<Vec<u8>>,
        c_hi: Option<Vec<u8>>,
        lo_strict: bool,
        reverse: bool,
        limit: Option<i32>,
    ) -> Result<Vec<Vec<u8>>> {
        let r = Range { p: Some(&p), lo: c_lo.as_deref(), hi: c_hi.as_deref(), lo_strict, reverse, limit: lim(limit), per_bucket: None };
        Ok(self.walk(dbn, col, idx_name, r).await?.into_iter().map(|h| h.key).collect())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn query_idx_docs(
        &self,
        dbn: &str,
        col: &str,
        idx_name: &str,
        p: Vec<u8>,
        c_lo: Option<Vec<u8>>,
        c_hi: Option<Vec<u8>>,
        lo_strict: bool,
        reverse: bool,
        limit: Option<i32>,
    ) -> Result<Vec<(Document, i64)>> {
        let r = Range { p: Some(&p), lo: c_lo.as_deref(), hi: c_hi.as_deref(), lo_strict, reverse, limit: lim(limit), per_bucket: None };
        Ok(self.walk(dbn, col, idx_name, r).await?.into_iter().map(|h| (h.doc, h.ver)).collect())
    }

    /// query_idx_docs_bucketed reads a range of an index across companies: from each bucket, at most limit_per_bucket.
    pub async fn query_idx_docs_bucketed(
        &self,
        dbn: &str,
        col: &str,
        idx_name: &str,
        c_lo: Option<Vec<u8>>,
        c_hi: Option<Vec<u8>>,
        limit_per_bucket: Option<i32>,
    ) -> Result<Vec<(Document, i64)>> {
        let r = Range { lo: c_lo.as_deref(), hi: c_hi.as_deref(), per_bucket: lim(limit_per_bucket), ..Range::default() };
        Ok(self.walk(dbn, col, idx_name, r).await?.into_iter().map(|h| (h.doc, h.ver)).collect())
    }

    /// count_idx counts the entries of an index in a range.
    pub async fn count_idx(&self, dbn: &str, col: &str, idx_name: &str, p: Vec<u8>, c_lo: Option<Vec<u8>>, c_hi: Option<Vec<u8>>) -> Result<i64> {
        let r = Range { p: Some(&p), lo: c_lo.as_deref(), hi: c_hi.as_deref(), ..Range::default() };
        let Some(sh) = self.shape(col, idx_name) else { return Ok(0) };
        let Some((q, _)) = plan(&sh, &r) else { return Ok(0) };
        let mut cur = Rows::start(self.raw(dbn, col).find(q), tx()).await?;
        let mut n = 0i64;
        while let Some(raw) = cur.next().await? {
            let doc: Document = bson::deserialize_from_slice(raw.as_bytes())?;
            let Some(id) = doc.get("_id") else { continue };
            n += sh.entries(&doc, &key_of(id)).into_iter().filter(|(p, c)| entry_in(&sh, &r, p, c)).count() as i64;
        }
        Ok(n)
    }

    pub async fn find_docs_by_tid(&self, dbn: &str, col: &str, tid: &str) -> Result<Vec<(Document, i64)>> {
        let rows = self.find_by_tid(dbn, col, tid).await?;
        let mut out = Vec::with_capacity(rows.len());
        for (_, raw, ver) in rows {
            if let Ok(doc) = bson::deserialize_from_slice::<Document>(&raw) {
                out.push((doc, ver));
            }
        }
        Ok(out)
    }

    /// shape is an index's shape by name: its docidx definition, else its definition in general/indexes.rs, else the
    /// fields its MongoDB default name spells ("tid_1_aff_id_1"). "_tid" is a company's documents.
    fn shape(&self, col: &str, idx: &str) -> Option<Arc<Shape>> {
        let k = format!("{col}/{idx}");
        if let Some(s) = self.shapes.get(&k) {
            return s.value().clone();
        }
        let s = if idx == "_tid" {
            Some(Shape { fields: vec![("tid".into(), false)], bucketed: false, spec: None, filter: Document::new() })
        } else if let Some(spec) = specs_for(col).iter().find(|s| s.name == idx) {
            let fields = spec.fields.iter().map(|&(f, d)| (f.to_string(), d)).collect();
            Some(Shape { fields, bucketed: spec.bucketed(), spec: Some(spec), filter: spec.filter() })
        } else if let Some(m) = crate::general::indexes::model(col, idx) {
            let fields = m.keys.iter().map(|(f, v)| (f.clone(), crate::db::index::is_desc(v))).collect();
            Some(Shape { fields, bucketed: false, spec: None, filter: m.partial.clone().unwrap_or_default() })
        } else {
            fields_of_name(idx).map(|fields| Shape { fields, bucketed: false, spec: None, filter: Document::new() })
        };
        let s = s.filter(|s| !s.fields.is_empty()).map(Arc::new);
        self.shapes.insert(k, s.clone());
        s
    }

    /// walk reads a range of an index. The query names the first field's value and every following field the range
    /// fixes, bounds the next one, and sorts by the rest as the index does; each document is then checked by its own
    /// entries. A limit counts entries, as an index read does, and a document comes once, at its first entry.
    async fn walk(&self, dbn: &str, col: &str, idx: &str, r: Range<'_>) -> Result<Vec<Hit>> {
        if r.limit == Some(0) || r.per_bucket == Some(0) {
            return Ok(Vec::new());
        }
        let Some(sh) = self.shape(col, idx) else { return Ok(Vec::new()) };
        let Some((q, sort)) = plan(&sh, &r) else { return Ok(Vec::new()) };
        let coll = self.raw(dbn, col);
        let mut find = coll.find(q).allow_disk_use(true);
        if !sort.is_empty() {
            find = find.sort(sort);
        }
        if let Some(l) = r.limit {
            find = find.batch_size(l.saturating_add(8).clamp(16, 1000) as u32);
        }
        let mut cur = Rows::start(find, tx()).await?;
        let buckets = GLOBAL_BUCKETS as usize;
        let mut hits: Vec<Hit> = Vec::new();
        let mut ents: Vec<(Vec<u8>, usize)> = Vec::new();
        let mut per = vec![0usize; buckets];
        // edge: once the limit is reached, the entry the last document starts at. Documents tied with it still come
        // (the final order breaks ties by key); the first one past it ends the read.
        let mut edge: Option<Vec<u8>> = None;
        while let Some(raw) = cur.next().await? {
            let Ok(doc) = bson::deserialize_from_slice::<Document>(raw.as_bytes()) else { continue };
            let Some(id) = doc.get("_id") else { continue };
            let key = key_of(id);
            let mut mine: Vec<Vec<u8>> = sh.entries(&doc, &key).into_iter().filter(|(p, c)| entry_in(&sh, &r, p, c)).map(|(_, c)| c).collect();
            if mine.is_empty() {
                continue;
            }
            mine.sort();
            let first = if r.reverse { mine.last() } else { mine.first() }.cloned().unwrap_or_default();
            if edge.as_ref().is_some_and(|e| *e != first) {
                break;
            }
            if let Some(pb) = r.per_bucket {
                let b = fnv1a_bucket(&key) as usize % buckets;
                if per[b] >= pb {
                    if per.iter().all(|&n| n >= pb) {
                        break;
                    }
                    continue;
                }
                per[b] += mine.len();
            }
            let i = hits.len();
            ents.extend(mine.into_iter().map(|c| (c, i)));
            hits.push(Hit { key, ver: ver_of(raw.as_bytes()), doc });
            if r.limit.is_some_and(|l| edge.is_none() && hits.len() >= l) {
                edge = Some(first);
            }
        }
        // The index's order: a bucketed index bucket by bucket, then by entry and key; reversed for a reverse read.
        let bucket = |i: usize| if sh.bucketed { fnv1a_bucket(&hits[i].key) } else { 0 };
        ents.sort_by(|a, b| {
            let o = a.0.cmp(&b.0).then_with(|| hits[a.1].key.cmp(&hits[b.1].key));
            bucket(a.1).cmp(&bucket(b.1)).then(if r.reverse { o.reverse() } else { o })
        });
        let mut taken = vec![0usize; buckets];
        let mut seen = vec![false; hits.len()];
        let mut order = Vec::with_capacity(hits.len());
        for (n, (_, i)) in ents.iter().enumerate() {
            if r.limit.is_some_and(|l| n >= l) {
                break;
            }
            if let Some(pb) = r.per_bucket {
                let b = bucket(*i) as usize % buckets;
                if taken[b] >= pb {
                    continue;
                }
                taken[b] += 1;
            }
            if !seen[*i] {
                seen[*i] = true;
                order.push(*i);
            }
        }
        let mut slots: Vec<Option<Hit>> = hits.into_iter().map(Some).collect();
        Ok(order.into_iter().filter_map(|i| slots[i].take()).collect())
    }

    /// Atomically adjusts a company's fine metal stock (`fg`, `fs`, or `fx.<metal>`) with CAS protection.
    /// Returns `Ok(Some(new_stock_mg))`, or `Ok(None)` if deducting would put stock below zero.
    pub async fn move_metal(&self, tid: &str, metal: &str, delta_mg: i64, auth: &AuthState) -> Result<Option<i64>> {
        if metal.is_empty() {
            anyhow::bail!("Select a metal");
        }
        for _ in 0..10 {
            let Some((old_doc, ver)) = self.get_doc(&self.main_db, "companies", tid).await? else {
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
            let nv = cur + delta_mg;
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
            if self.replace_doc_cas(&self.main_db, "companies", tid, ver, &old_doc, &next).await? {
                auth.hot_companies.remove(tid);
                return Ok(Some(nv));
            }
        }
        anyhow::bail!("Metal stock changed meanwhile; try again")
    }
}

/// plan turns a range read into a MongoDB query and sort, or None when the range names no first field's value.
fn plan(sh: &Shape, r: &Range<'_>) -> Option<(Document, Document)> {
    let n = sh.fields.len();
    let mut q = Document::new();
    let mut k = 0;
    if !sh.bucketed {
        let (v, _) = decode_val(r.p?, true)?;
        q.insert(sh.fields[0].0.clone(), v);
        k = 1;
    }
    // A field is fixed when every key from lo to hi starts with the same value for it (lo = value, hi = past it).
    let mut off = 0;
    if let (Some(lo), Some(hi)) = (r.lo, r.hi) {
        while k < n {
            let Some((v, len)) = seg(&lo[off..], sh.fields[k].1) else { break };
            match successor(&lo[..off + len]) {
                Some(s) if hi <= s.as_slice() => {}
                _ => break,
            }
            q.insert(sh.fields[k].0.clone(), v);
            off += len;
            k += 1;
        }
    }
    if k < n {
        let (field, desc) = (&sh.fields[k].0, sh.fields[k].1);
        let from_lo = r.lo.filter(|l| l.len() > off).and_then(|l| seg(&l[off..], desc).map(|(v, _)| v).or_else(|| floor(&l[off..], desc)));
        let from_hi = r
            .hi
            .filter(|h| h.len() > off && r.lo.map_or(off == 0, |l| h[..off] == l[..off]))
            .and_then(|h| seg(&h[off..], desc).map(|(v, _)| v));
        let (low, high) = if desc { (from_hi, from_lo) } else { (from_lo, from_hi) };
        if let Some(cond) = range_cond(low, high) {
            q.insert(field.clone(), cond);
        }
    }
    let mut sort = Document::new();
    for (f, d) in &sh.fields[k..] {
        sort.insert(f.clone(), if *d != r.reverse { -1 } else { 1 });
    }
    Some((with_filter(q, &sh.filter), sort))
}

/// entry_in reports whether an entry is in the range: its p is the one asked for (in a bucketed index, the bucket, if
/// one was named) and its c from lo up to hi.
fn entry_in(sh: &Shape, r: &Range<'_>, p: &[u8], c: &[u8]) -> bool {
    let p_ok = match r.p {
        Some(want) => p == want,
        None => sh.bucketed,
    };
    p_ok && r.lo.is_none_or(|l| if r.lo_strict { c > l } else { c >= l }) && r.hi.is_none_or(|h| c < h)
}

/// range_cond is a MongoDB condition every value from low to high matches (a few more may: the documents are checked
/// by their keys after). Types sort in the same order in both (null, numbers, text, binary, ObjectId, booleans, dates),
/// but MongoDB compares within one type only, so a bound alone is written as "not past it", which other types pass;
/// dates sort last, so "from a date on" needs no such care.
fn range_cond(low: Option<Bson>, high: Option<Bson>) -> Option<Document> {
    let num = |v: &Bson| matches!(v, Bson::Int32(_) | Bson::Int64(_) | Bson::Double(_));
    let array = |v: &Option<Bson>| matches!(v, Some(Bson::Array(_)));
    if array(&low) || array(&high) {
        return None;
    }
    match (low, high) {
        (Some(l), Some(h)) if (num(&l) && num(&h)) || std::mem::discriminant(&l) == std::mem::discriminant(&h) => Some(doc! {"$gte": l, "$lte": h}),
        (Some(l), Some(_)) => Some(doc! {"$not": {"$lt": l}}),
        (Some(l @ Bson::DateTime(_)), None) => Some(doc! {"$gte": l}),
        (Some(l), None) => Some(doc! {"$not": {"$lt": l}}),
        (None, Some(h)) => Some(doc! {"$not": {"$gt": h}}),
        (None, None) => None,
    }
}

/// with_filter adds an index's partial filter to a query; a field both name goes in $and, so neither condition is lost.
fn with_filter(mut q: Document, filter: &Document) -> Document {
    let mut and = Vec::new();
    for (k, v) in filter {
        if q.contains_key(k) {
            and.push(Bson::Document(doc! {k.clone(): v.clone()}));
        } else {
            q.insert(k.clone(), v.clone());
        }
    }
    if !and.is_empty() {
        q.insert("$and", and);
    }
    q
}

/// fields_of_name reads an index's fields from MongoDB's default name for it: "tid_1_c_at_-1__id_1" is tid, c_at
/// (descending) and _id. A name it cannot read (a custom one) gives None.
fn fields_of_name(name: &str) -> Option<Vec<(String, bool)>> {
    let mut out = Vec::new();
    let mut part: Vec<&str> = Vec::new();
    for t in name.split('_') {
        match t {
            "1" | "-1" if !part.is_empty() => {
                out.push((part.join("_"), t == "-1"));
                part.clear();
            }
            _ => part.push(t),
        }
    }
    (part.is_empty() && !out.is_empty()).then_some(out)
}

/// lim is a read's limit as a count (none asked: all).
fn lim(limit: Option<i32>) -> Option<usize> {
    limit.map(|n| n.max(0) as usize)
}

/// key_of is a document _id's key: its value's order-preserving bytes (encode_str_key for text).
fn key_of(id: &Bson) -> Vec<u8> {
    encode_bson_val(Some(id), false)
}

/// id_of is the _id a key stands for.
fn id_of(key: &[u8]) -> Option<Bson> {
    decode_val(key, false).map(|(v, _)| v)
}

/// row_of is a raw document as a DocRow (key, bytes, version), or None without an _id.
fn row_of(raw: RawDocumentBuf) -> Option<DocRow> {
    let id = Bson::try_from(raw.get("_id").ok()??).ok()?;
    let key = key_of(&id);
    let b = raw.into_bytes();
    let v = ver_of(&b);
    Some((key, b, v))
}

/// ver_of is a document's version: a hash of its bytes, which changes whenever the document does.
fn ver_of(raw: &[u8]) -> i64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in raw {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h as i64
}

/// with_id is a document stored under a text ID: _id first, as MongoDB keeps it.
fn with_id(id: &str, doc: &Document) -> Document {
    with_id_bson(&Bson::String(id.to_string()), doc)
}

fn with_id_bson(id: &Bson, doc: &Document) -> Document {
    let mut out = Document::new();
    out.insert("_id", id.clone());
    for (k, v) in doc {
        if k != "_id" {
            out.insert(k.clone(), v.clone());
        }
    }
    out
}

/// insert_new adds a document unless one with its ID already exists (another writer added it first).
async fn insert_new(coll: &mongodb::Collection<Document>, doc: Document) -> Result<()> {
    match coll.insert_one(doc).await {
        Ok(_) => Ok(()),
        Err(e) => match map_err(e) {
            DbError::Duplicate(_) => Ok(()),
            other => Err(other.into()),
        },
    }
}

/// dup_or names a duplicate key as the older store did ("duplicate key error on customers.tid_1_code_1"), which
/// callers look for; any other error passes as it is.
fn dup_or(col: &str, e: mongodb::error::Error) -> anyhow::Error {
    match map_err(e) {
        DbError::Duplicate(i) => {
            let idx = if i.is_empty() || i == "_id_" { "_id" } else { i.as_str() };
            anyhow::anyhow!("duplicate key error on {col}.{idx}")
        }
        other => other.into(),
    }
}

/// seg reads the value at the start of an index key's c: (value, its length in bytes); a descending field's bytes are
/// inverted.
fn seg(b: &[u8], desc: bool) -> Option<(Bson, usize)> {
    if desc {
        decode_val(&invert_bytes(b), false)
    } else {
        decode_val(b, false)
    }
}

/// floor is the least value of a type whose tag alone ends a key ([4]: any text), as a range's lower bound.
fn floor(b: &[u8], desc: bool) -> Option<Bson> {
    (!desc && b == [4]).then(|| Bson::String(String::new()))
}

/// decode_val reads one value's order-preserving bytes back: (value, length). An equality key (eq_only) keeps no
/// number type, so a whole number reads as Int64, which MongoDB matches with any number of that value.
fn decode_val(b: &[u8], eq_only: bool) -> Option<(Bson, usize)> {
    let be = |r: std::ops::Range<usize>| b.get(r).and_then(|s| <[u8; 8]>::try_from(s).ok()).map(u64::from_be_bytes);
    match *b.first()? {
        2 => match *b.get(1)? {
            0x10 => Some((Bson::Null, 2)),
            0x08 => Some((Bson::Array(Vec::new()), 2)),
            _ => None,
        },
        3 => {
            let bits = be(1..9)?;
            let delta = (be(9..17)? ^ (1u64 << 63)) as i64;
            let f = f64::from_bits(if bits >> 63 == 1 { bits ^ (1u64 << 63) } else { !bits });
            let int = if f >= 9.223_372_036_854_776e18 { (delta as u64).wrapping_add(1u64 << 63) as i64 } else { (f as i64).wrapping_add(delta) };
            if eq_only {
                let whole = delta != 0 || (f.fract() == 0.0 && f.abs() < 9.2e18);
                return Some((if whole { Bson::Int64(int) } else { Bson::Double(f) }, 17));
            }
            let v = match *b.get(17)? {
                1 => Bson::Int32(int as i32),
                2 => Bson::Int64(int),
                _ => Bson::Double(f),
            };
            Some((v, 18))
        }
        4 => {
            let mut out = Vec::new();
            let mut i = 1;
            loop {
                match *b.get(i)? {
                    0 => match *b.get(i + 1)? {
                        0 => return Some((Bson::String(String::from_utf8(out).ok()?), i + 2)),
                        0xFF => {
                            out.push(0);
                            i += 2;
                        }
                        _ => return None,
                    },
                    c => {
                        out.push(c);
                        i += 1;
                    }
                }
            }
        }
        7 => {
            let len = u32::from_be_bytes(<[u8; 4]>::try_from(b.get(1..5)?).ok()?) as usize;
            let subtype = (*b.get(5)?).into();
            let bytes = b.get(6..6 + len)?.to_vec();
            Some((Bson::Binary(bson::Binary { subtype, bytes }), 6 + len))
        }
        8 => Some((Bson::ObjectId(bson::oid::ObjectId::from_bytes(<[u8; 12]>::try_from(b.get(1..13)?).ok()?)), 13)),
        9 => Some((Bson::Boolean(*b.get(1)? != 0), 2)),
        10 => Some((Bson::DateTime(BsonDateTime::from_millis((be(1..9)? ^ (1u64 << 63)) as i64)), 9)),
        _ => None,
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
        let key = elem.key().as_str();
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
        let key = elem.key().as_str();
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
