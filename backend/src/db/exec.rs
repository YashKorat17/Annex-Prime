//! Reading documents for a plan, and every collection operation built on it.

use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::sync::Arc;

use bson::{Bson, Document};
use bytes::Bytes;
use futures::future::BoxFuture;
use futures::stream::{self, StreamExt};
use rustc_hash::{FxHashMap, FxHashSet};
use scylla::value::CqlValue;

use super::eval::{project_doc, run_pipeline, sort_by_spec};
use super::filter::{compile, conjuncts, expand, resolve, Node};
use super::index::{build_doc_index_entries, compile_index_model, IndexDef, IndexEntry, IndexModel, PlanKind, QueryPlan};
use super::keys::{decode_text_key, eq_prefix, key_of};
use super::schema::ColInfo;
use super::tx::{current_tx, in_tx, is_doc_expired, doc_ttl_seconds, TxOp, TxState};
use super::update::{apply_prepared, apply_update, prepare_update, upsert_seed, Update};
use super::value::number;
use super::{BulkWriteResult, Client, Collection, DbError, DbResult, FindAndModify, FindOpts, Found, UpdateResult, WriteModel};

pub(crate) struct StoredRow {
    pub id_key: Vec<u8>,
    pub raw: Bytes,
    pub doc: Option<Document>,
    pub ver: i64,
}

impl StoredRow {
    fn doc(&self) -> &Document {
        static EMPTY: std::sync::LazyLock<Document> = std::sync::LazyLock::new(Document::new);
        self.doc.as_ref().unwrap_or(&EMPTY)
    }
}

fn decode(raw: &[u8]) -> DbResult<Document> {
    bson::from_slice(raw).map_err(DbError::db)
}

fn filter_rows(rows: Vec<StoredRow>, n: &Node) -> Vec<StoredRow> {
    rows.into_iter().filter(|r| n.matches(r.doc())).collect()
}

/// extract_or_assign_id gives a document without an _id a new one (a UUID), first.
fn extract_or_assign_id(doc: Document) -> (Document, Bson, Vec<u8>) {
    match doc.get("_id") {
        Some(id) if !matches!(id, Bson::Null) => {
            let id = id.clone();
            let k = key_of(&id);
            (doc, id, k)
        }
        _ => {
            let id = Bson::String(uuid::Uuid::new_v4().to_string());
            let mut out = Document::new();
            out.insert("_id", id.clone());
            for (k, v) in doc {
                if k != "_id" {
                    out.insert(k, v);
                }
            }
            let k = key_of(&id);
            (out, id, k)
        }
    }
}

fn to_raw(doc: &Document) -> DbResult<Bytes> {
    let mut v = Vec::with_capacity(256);
    doc.to_writer(&mut v).map_err(DbError::db)?;
    Ok(Bytes::from(v))
}

struct HeapItem {
    c: Vec<u8>,
    id: Vec<u8>,
    part: usize,
    idx: usize,
    reverse: bool,
}

impl PartialEq for HeapItem {
    fn eq(&self, o: &Self) -> bool {
        self.c == o.c
    }
}
impl Eq for HeapItem {}
impl PartialOrd for HeapItem {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for HeapItem {
    fn cmp(&self, o: &Self) -> Ordering {
        // BinaryHeap pops the greatest: ascending order wants the smallest c first.
        if self.reverse {
            self.c.cmp(&o.c)
        } else {
            o.c.cmp(&self.c)
        }
    }
}

impl Client {
    async fn read_by_id(&self, tx: Option<&TxState>, ci: &ColInfo, id_key: &[u8]) -> DbResult<Option<StoredRow>> {
        if let Some(tx) = tx {
            if let Some(st) = tx.get_overlay(&ci.ks, &ci.col, id_key) {
                if st.gone {
                    return Ok(None);
                }
                let doc = decode(&st.raw)?;
                return Ok(Some(StoredRow { id_key: id_key.to_vec(), raw: st.raw, doc: Some(doc), ver: st.ver }));
            }
            if let Some((raw, ver)) = tx.get_read(&ci.ks, &ci.col, id_key) {
                if raw.is_empty() {
                    return Ok(None);
                }
                let doc = decode(&raw)?;
                return Ok(Some(StoredRow { id_key: id_key.to_vec(), raw, doc: Some(doc), ver }));
            }
        }
        let stmt = self.prep(&ci.t.q_get_doc).await?;
        let res = self.session.execute_unpaged(&stmt, (id_key,)).await.map_err(DbError::db)?;
        let rows = res.into_rows_result().map_err(DbError::db)?;
        let row = rows.maybe_first_row::<(Option<Vec<u8>>, Option<i64>, Option<String>)>().map_err(DbError::db)?;
        let (raw, ver) = match row {
            Some((Some(raw), ver, _)) if !raw.is_empty() => (raw, ver.unwrap_or(0)),
            _ => {
                if let Some(tx) = tx {
                    tx.put_read(&ci.ks, &ci.col, id_key, Bytes::new(), 0);
                }
                return Ok(None);
            }
        };
        let doc = decode(&raw)?;
        if ci.has_ttl && is_doc_expired(&doc, &ci.defs) {
            return Ok(None);
        }
        let raw = Bytes::from(raw);
        if let Some(tx) = tx {
            tx.put_read(&ci.ks, &ci.col, id_key, raw.clone(), ver);
        }
        Ok(Some(StoredRow { id_key: id_key.to_vec(), raw, doc: Some(doc), ver }))
    }

    /// read_by_ids reads documents by their _id keys, in the keys' order, leaving out those that are gone.
    async fn read_by_ids(&self, tx: Option<&TxState>, ci: &ColInfo, keys: &[Vec<u8>], need_doc: bool) -> DbResult<Vec<StoredRow>> {
        if keys.is_empty() {
            return Ok(Vec::new());
        }
        if keys.len() == 1 && need_doc {
            return Ok(self.read_by_id(tx, ci, &keys[0]).await?.into_iter().collect());
        }
        let mut results: Vec<Option<StoredRow>> = (0..keys.len()).map(|_| None).collect();
        let mut missing: Vec<usize> = Vec::new();
        for (i, k) in keys.iter().enumerate() {
            if let Some(tx) = tx {
                if let Some(st) = tx.get_overlay(&ci.ks, &ci.col, k) {
                    if !st.gone {
                        let doc = if need_doc { decode(&st.raw).ok() } else { None };
                        if !need_doc || doc.is_some() {
                            results[i] = Some(StoredRow { id_key: k.clone(), raw: st.raw, doc, ver: st.ver });
                        }
                    }
                    continue;
                }
                if let Some((raw, ver)) = tx.get_read(&ci.ks, &ci.col, k) {
                    if !raw.is_empty() {
                        let doc = if need_doc { decode(&raw).ok() } else { None };
                        if !need_doc || doc.is_some() {
                            results[i] = Some(StoredRow { id_key: k.clone(), raw, doc, ver });
                        }
                    }
                    continue;
                }
            }
            missing.push(i);
        }
        if !missing.is_empty() {
            let stmt = self.prep(&ci.t.q_batch_get_doc).await?;
            // Chunks of positions, not of borrowed keys: closures over borrowed arguments break Send futures.
            let chunks: Vec<Vec<usize>> = missing.chunks(100).map(<[usize]>::to_vec).collect();
            let fetched: Vec<DbResult<Vec<StoredRow>>> = stream::iter(chunks)
                .map(|idxs: Vec<usize>| {
                    let stmt = &stmt;
                    async move {
                        let chunk: Vec<&[u8]> = idxs.iter().map(|&i| keys[i].as_slice()).collect();
                        let res = self.session.execute_unpaged(stmt, (chunk,)).await.map_err(DbError::db)?;
                        let rows = res.into_rows_result().map_err(DbError::db)?;
                        let mut out = Vec::with_capacity(rows.rows_num());
                        for row in rows.rows::<(Vec<u8>, Option<Vec<u8>>, Option<i64>)>().map_err(DbError::db)? {
                            let (k, raw, ver) = row.map_err(DbError::db)?;
                            let Some(raw) = raw.filter(|r| !r.is_empty()) else { continue };
                            let mut doc = None;
                            if need_doc || ci.has_ttl {
                                let Ok(d) = decode(&raw) else { continue };
                                if ci.has_ttl && is_doc_expired(&d, &ci.defs) {
                                    continue;
                                }
                                doc = Some(d);
                            }
                            let raw = Bytes::from(raw);
                            let ver = ver.unwrap_or(0);
                            if let Some(tx) = tx {
                                tx.put_read(&ci.ks, &ci.col, &k, raw.clone(), ver);
                            }
                            out.push(StoredRow { id_key: k, raw, doc: if need_doc { doc } else { None }, ver });
                        }
                        Ok(out)
                    }
                })
                .buffer_unordered(16)
                .collect()
                .await;
            let mut by_key: FxHashMap<Vec<u8>, StoredRow> = FxHashMap::default();
            for f in fetched {
                for r in f? {
                    by_key.insert(r.id_key.clone(), r);
                }
            }
            for i in missing {
                results[i] = by_key.remove(&keys[i]);
            }
        }
        Ok(results.into_iter().flatten().collect())
    }

    fn exec_plan<'a>(
        &'a self,
        tx: Option<&'a TxState>,
        ci: &'a ColInfo,
        n: &'a Node,
        plan: &'a QueryPlan,
        sort: &'a Document,
        skip: i64,
        limit: i64,
    ) -> BoxFuture<'a, DbResult<Vec<StoredRow>>> {
        Box::pin(async move {
            if plan.kind == PlanKind::Empty {
                return Ok(Vec::new());
            }
            let need = if limit > 0 && (plan.sort_exact || sort.is_empty()) { skip + limit } else { 0 };
            let mut rows: Vec<StoredRow> = match plan.kind {
                PlanKind::ById => filter_rows(self.read_by_ids(tx, ci, &plan.ids, true).await?, n),
                PlanKind::Index => self.exec_index_plan(tx, ci, n, plan, need, true).await?,
                PlanKind::OrUnion => {
                    let mut rows = Vec::new();
                    let mut seen = FxHashSet::default();
                    let empty = Document::new();
                    for br in &plan.branches {
                        let mut br_limit = 0;
                        if sort.is_empty() && need > 0 {
                            br_limit = need - rows.len() as i64;
                            if br_limit <= 0 {
                                break;
                            }
                        }
                        for r in self.exec_plan(tx, ci, n, br, &empty, 0, br_limit).await? {
                            if seen.insert(r.id_key.clone()) {
                                rows.push(r);
                            }
                        }
                        if sort.is_empty() && need > 0 && rows.len() as i64 >= need {
                            break;
                        }
                    }
                    rows
                }
                PlanKind::Scan => {
                    let mut rows = Vec::new();
                    let mut stmt = self.prep(&ci.t.q_scan_docs).await?;
                    stmt.set_page_size(500);
                    let pager = self.session.execute_iter(stmt, &[]).await.map_err(DbError::db)?;
                    let mut it = pager.rows_stream::<(Vec<u8>, Option<Vec<u8>>, Option<i64>)>().map_err(DbError::db)?;
                    while let Some(row) = it.next().await {
                        let (k, raw, ver) = row.map_err(DbError::db)?;
                        let Some(raw) = raw.filter(|r| !r.is_empty()) else { continue };
                        let Ok(doc) = decode(&raw) else { continue };
                        if ci.has_ttl && is_doc_expired(&doc, &ci.defs) {
                            continue;
                        }
                        if n.matches(&doc) {
                            rows.push(StoredRow { id_key: k, raw: Bytes::from(raw), doc: Some(doc), ver: ver.unwrap_or(0) });
                            if tx.is_none() && sort.is_empty() && need > 0 && rows.len() as i64 >= need {
                                break;
                            }
                        }
                    }
                    rows
                }
                PlanKind::Empty => Vec::new(),
            };
            // Writes this transaction staged that the index or scan did not see.
            if let Some(tx) = tx {
                if plan.kind != PlanKind::ById {
                    rows = merge_tx_overlay(tx, ci, rows, n);
                }
            }
            if !sort.is_empty() && (!plan.sort_exact || tx.is_some()) {
                sort_by_spec(&mut rows, sort, StoredRow::doc);
            }
            if skip > 0 {
                if skip as usize >= rows.len() {
                    return Ok(Vec::new());
                }
                rows.drain(..skip as usize);
            }
            if limit > 0 && rows.len() as i64 > limit {
                rows.truncate(limit as usize);
            }
            Ok(rows)
        })
    }

    async fn exec_index_plan(&self, tx: Option<&TxState>, ci: &ColInfo, n: &Node, plan: &QueryPlan, need: i64, need_doc: bool) -> DbResult<Vec<StoredRow>> {
        let idx = plan.idx.as_ref().expect("index plan");
        let trust_index = plan.index_only && !ci.has_ttl;
        // Without the documents' bytes decoded, only an index-only plan may skip the filter.
        let decode_docs = need_doc || !trust_index;
        let range_vals = |p: &[u8], limit: i64| -> Vec<CqlValue> {
            let mut v = vec![CqlValue::Text(idx.name.clone()), CqlValue::Blob(p.to_vec())];
            if !plan.c_lo.is_empty() {
                v.push(CqlValue::Blob(plan.c_lo.clone()));
            }
            if !plan.c_hi.is_empty() {
                v.push(CqlValue::Blob(plan.c_hi.clone()));
            }
            if limit > 0 {
                v.push(CqlValue::Int(limit.min(i32::MAX as i64) as i32));
            }
            v
        };

        // One partition, and an order that is the index's or none: stream entries in batches until enough match.
        if plan.partitions.len() == 1 && (plan.sort_exact || plan.unordered || !need_doc) {
            let has_limit = need > 0;
            let cql_limit = if has_limit && trust_index { need } else { 0 };
            let cql = ci.t.range_cql("c, id", !plan.c_lo.is_empty(), !plan.c_hi.is_empty(), plan.reverse, cql_limit > 0);
            let mut stmt = self.prep(&cql).await?;
            stmt.set_page_size(if has_limit { (need * 2).clamp(16, 2000) as i32 } else { 1000 });
            let pager = self.session.execute_iter(stmt, range_vals(&plan.partitions[0], cql_limit)).await.map_err(DbError::db)?;
            let mut it = pager.rows_stream::<(Vec<u8>, Vec<u8>)>().map_err(DbError::db)?;
            let mut out: Vec<StoredRow> = Vec::new();
            let mut seen = FxHashSet::default();
            let mut batch_cap: usize = if has_limit {
                if need == 1 {
                    1
                } else {
                    need.clamp(32, 512) as usize
                }
            } else {
                256
            };
            let mut batch: Vec<Vec<u8>> = Vec::with_capacity(batch_cap.min(512));
            let mut done = false;
            while let Some(row) = it.next().await {
                let (_, id) = row.map_err(DbError::db)?;
                if !seen.insert(id.clone()) {
                    continue;
                }
                batch.push(id);
                if batch.len() >= batch_cap {
                    let fetched = self.read_by_ids(tx, ci, &batch, decode_docs).await?;
                    batch.clear();
                    if trust_index && !need_doc {
                        out.extend(fetched);
                    } else {
                        out.extend(fetched.into_iter().filter(|r| n.matches(r.doc())));
                    }
                    if batch_cap < 256 {
                        batch_cap = (batch_cap * 16).min(256);
                    }
                    if has_limit && out.len() as i64 >= need {
                        done = true;
                        break;
                    }
                }
            }
            if !done && !batch.is_empty() && (!has_limit || (out.len() as i64) < need) {
                let fetched = self.read_by_ids(tx, ci, &batch, decode_docs).await?;
                if trust_index && !need_doc {
                    out.extend(fetched);
                } else {
                    out.extend(fetched.into_iter().filter(|r| n.matches(r.doc())));
                }
            }
            if has_limit && out.len() as i64 > need {
                out.truncate(need as usize);
            }
            return Ok(out);
        }

        // Several partitions ($in, or a bucketed global range index): read their entries in parallel.
        let per_part_limit = if idx.bucketed && plan.sort_exact && need > 0 { (need * 2).max(64) } else { 0 };
        let cql_limit = per_part_limit * 4;
        let cql = ci.t.range_cql("c, id", !plan.c_lo.is_empty(), !plan.c_hi.is_empty(), plan.reverse, cql_limit > 0);
        let stmt = self.prep(&cql).await?;
        let part_hits: Vec<DbResult<(usize, Vec<(Vec<u8>, Vec<u8>)>)>> = stream::iter(0..plan.partitions.len())
            .map(|pi: usize| {
                let mut stmt = stmt.clone();
                stmt.set_page_size(500);
                let vals = range_vals(&plan.partitions[pi], cql_limit);
                async move {
                    let pager = self.session.execute_iter(stmt, vals).await.map_err(DbError::db)?;
                    let mut it = pager.rows_stream::<(Vec<u8>, Vec<u8>)>().map_err(DbError::db)?;
                    let mut hits = Vec::new();
                    while let Some(row) = it.next().await {
                        hits.push(row.map_err(DbError::db)?);
                        if per_part_limit > 0 && hits.len() as i64 >= cql_limit {
                            break;
                        }
                    }
                    Ok((pi, hits))
                }
            })
            .buffer_unordered(16)
            .collect()
            .await;
        let mut parts: Vec<Vec<(Vec<u8>, Vec<u8>)>> = vec![Vec::new(); plan.partitions.len()];
        for r in part_hits {
            let (pi, hits) = r?;
            parts[pi] = hits;
        }
        let mut ordered: Vec<Vec<u8>> = Vec::new();
        let mut seen = FxHashSet::default();
        let chunked = |ordered: Vec<Vec<u8>>| async move {
            let mut out = Vec::new();
            for chunk in ordered.chunks(128) {
                for r in self.read_by_ids(tx, ci, chunk, true).await? {
                    if n.matches(r.doc()) {
                        out.push(r);
                        if out.len() as i64 >= need {
                            return Ok::<_, DbError>(out);
                        }
                    }
                }
            }
            Ok(out)
        };
        if idx.bucketed && plan.sort_exact {
            // A k-way merge of the buckets by the clustering column.
            let mut heap = BinaryHeap::new();
            for (pi, hits) in parts.iter().enumerate() {
                if let Some((c, id)) = hits.first() {
                    heap.push(HeapItem { c: c.clone(), id: id.clone(), part: pi, idx: 0, reverse: plan.reverse });
                }
            }
            while let Some(it) = heap.pop() {
                if seen.insert(it.id.clone()) {
                    ordered.push(it.id);
                }
                let next = it.idx + 1;
                if let Some((c, id)) = parts[it.part].get(next) {
                    heap.push(HeapItem { c: c.clone(), id: id.clone(), part: it.part, idx: next, reverse: plan.reverse });
                }
            }
            if need > 0 {
                return chunked(ordered).await;
            }
        } else {
            for hits in &parts {
                for (_, id) in hits {
                    if seen.insert(id.clone()) {
                        ordered.push(id.clone());
                    }
                }
            }
            if plan.unordered && need > 0 {
                return chunked(ordered).await;
            }
        }
        Ok(filter_rows(self.read_by_ids(tx, ci, &ordered, true).await?, n))
    }
}

fn merge_tx_overlay(tx: &TxState, ci: &ColInfo, rows: Vec<StoredRow>, n: &Node) -> Vec<StoredRow> {
    let staged = tx.staged_in(&ci.ks, &ci.col);
    if staged.is_empty() {
        return rows;
    }
    let mut order: Vec<Vec<u8>> = rows.iter().map(|r| r.id_key.clone()).collect();
    let mut by_id: FxHashMap<Vec<u8>, StoredRow> = rows.into_iter().map(|r| (r.id_key.clone(), r)).collect();
    for (k, st) in staged {
        if st.gone {
            by_id.remove(&k);
            continue;
        }
        let Ok(doc) = decode(&st.raw) else {
            by_id.remove(&k);
            continue;
        };
        if is_doc_expired(&doc, &ci.defs) {
            by_id.remove(&k);
            continue;
        }
        if n.matches(&doc) {
            if !by_id.contains_key(&k) {
                order.push(k.clone());
            }
            by_id.insert(k.clone(), StoredRow { id_key: k, raw: st.raw, doc: Some(doc), ver: st.ver });
        } else {
            by_id.remove(&k);
        }
    }
    let mut out = Vec::with_capacity(by_id.len());
    for k in order {
        if let Some(r) = by_id.remove(&k) {
            out.push(r);
        }
    }
    out
}

impl Collection {
    async fn info(&self) -> DbResult<Arc<ColInfo>> {
        self.client.col_info(&self.ks, &self.name).await
    }

    pub(crate) async fn find_found(&self, filter: &Document, opts: &FindOpts) -> DbResult<Vec<Found>> {
        let n = compile(filter)?;
        let empty = Document::new();
        let sort = opts.sort.as_ref().unwrap_or(&empty);
        let proj = opts.projection.as_ref().filter(|p| !p.is_empty());
        let ci = self.info().await?;
        let plan = super::index::plan_query(&n, sort, &ci.defs);
        let tx = current_tx();
        let (skip, limit) = (opts.skip, opts.limit);
        let raw_only = proj.is_none()
            && plan.kind == PlanKind::Index
            && plan.index_only
            && plan.partitions.len() == 1
            && !ci.has_ttl
            && tx.is_none()
            && (plan.sort_exact || sort.is_empty());
        let mut rows = if raw_only {
            let need = if limit > 0 { skip + limit } else { 0 };
            let mut rows = self.client.exec_index_plan(None, &ci, &n, &plan, need, false).await?;
            if skip > 0 {
                if skip as usize >= rows.len() {
                    rows.clear();
                } else {
                    rows.drain(..skip as usize);
                }
            }
            if limit > 0 && rows.len() as i64 > limit {
                rows.truncate(limit as usize);
            }
            rows
        } else {
            self.client.exec_plan(tx.as_deref(), &ci, &n, &plan, sort, skip, limit).await?
        };
        Ok(rows
            .drain(..)
            .map(|r| match proj {
                Some(p) => Found { raw: None, doc: Some(project_doc(r.doc(), p)) },
                None => Found { raw: Some(r.raw), doc: r.doc },
            })
            .collect())
    }

    /// count_limit counts the matching documents, up to limit (0: all).
    pub async fn count_limit(&self, filter: Document, limit: i64) -> DbResult<i64> {
        let n = compile(&filter)?;
        let ci = self.info().await?;
        let empty = Document::new();
        let plan = super::index::plan_query(&n, &empty, &ci.defs);
        let tx = current_tx();
        let s = &self.client.session;
        // An index-only count reads no documents.
        if plan.kind == PlanKind::Index && plan.index_only && tx.is_none() && plan.partitions.len() == 1 {
            let name = plan.idx_name().to_string();
            if plan.c_lo.is_empty() && plan.c_hi.is_empty() && limit == 0 && (name == "_tid" || name == "live_1") {
                if let Ok(stmt) = self.client.prep(&ci.t.q_count_tid).await {
                    if let Ok(res) = s.execute_unpaged(&stmt, (name.as_str(), plan.partitions[0].as_slice())).await {
                        if let Ok(rows) = res.into_rows_result() {
                            if let Ok(Some((cnt,))) = rows.maybe_first_row::<(i64,)>() {
                                return Ok(cnt);
                            }
                        }
                    }
                }
            }
            if !ci.has_ttl {
                let cql = ci.t.range_cql("id", !plan.c_lo.is_empty(), !plan.c_hi.is_empty(), false, false);
                let mut stmt = self.client.prep(&cql).await?;
                stmt.set_page_size(if limit > 0 { (limit * 2).clamp(16, 1000) as i32 } else { 1000 });
                let mut vals = vec![CqlValue::Text(name), CqlValue::Blob(plan.partitions[0].clone())];
                if !plan.c_lo.is_empty() {
                    vals.push(CqlValue::Blob(plan.c_lo.clone()));
                }
                if !plan.c_hi.is_empty() {
                    vals.push(CqlValue::Blob(plan.c_hi.clone()));
                }
                let pager = s.execute_iter(stmt, vals).await.map_err(DbError::db)?;
                let mut it = pager.rows_stream::<(Vec<u8>,)>().map_err(DbError::db)?;
                let mut seen = FxHashSet::default();
                let mut cnt = 0i64;
                while let Some(row) = it.next().await {
                    let (id,) = row.map_err(DbError::db)?;
                    if seen.insert(id) {
                        cnt += 1;
                        if limit > 0 && cnt >= limit {
                            break;
                        }
                    }
                }
                return Ok(cnt);
            }
        }
        // A scan counts as it streams, without keeping the documents.
        if plan.kind == PlanKind::Scan && tx.is_none() {
            let mut stmt = self.client.prep(&ci.t.q_scan_docs).await?;
            stmt.set_page_size(500);
            let pager = s.execute_iter(stmt, &[]).await.map_err(DbError::db)?;
            let mut it = pager.rows_stream::<(Vec<u8>, Option<Vec<u8>>, Option<i64>)>().map_err(DbError::db)?;
            let mut cnt = 0i64;
            while let Some(row) = it.next().await {
                let (_, raw, _) = row.map_err(DbError::db)?;
                let Some(raw) = raw.filter(|r| !r.is_empty()) else { continue };
                let Ok(doc) = decode(&raw) else { continue };
                if ci.has_ttl && is_doc_expired(&doc, &ci.defs) {
                    continue;
                }
                if n.matches(&doc) {
                    cnt += 1;
                    if limit > 0 && cnt >= limit {
                        break;
                    }
                }
            }
            return Ok(cnt);
        }
        let rows = self.client.exec_plan(tx.as_deref(), &ci, &n, &plan, &empty, 0, limit).await?;
        Ok(rows.len() as i64)
    }

    /// scan_each streams every document of the collection to f, a page at a time, without keeping them: for work that
    /// reads a whole collection once (backups). It stops at the first error f gives.
    pub async fn scan_each<F>(&self, mut f: F) -> DbResult<i64>
    where
        F: FnMut(Document) -> DbResult<()>,
    {
        let ci = self.info().await?;
        let mut stmt = self.client.prep(&ci.t.q_scan_docs).await?;
        stmt.set_page_size(500);
        let pager = self.client.session.execute_iter(stmt, &[]).await.map_err(DbError::db)?;
        let mut it = pager.rows_stream::<(Vec<u8>, Option<Vec<u8>>, Option<i64>)>().map_err(DbError::db)?;
        let mut cnt = 0i64;
        while let Some(row) = it.next().await {
            let (_, raw, _) = row.map_err(DbError::db)?;
            let Some(raw) = raw.filter(|r| !r.is_empty()) else { continue };
            let Ok(doc) = decode(&raw) else { continue };
            if ci.has_ttl && is_doc_expired(&doc, &ci.defs) {
                continue;
            }
            f(doc)?;
            cnt += 1;
        }
        Ok(cnt)
    }

    /// distinct is the different values a field holds among the matching documents.
    pub async fn distinct(&self, field: &str, filter: Document) -> DbResult<Vec<Bson>> {
        let n = compile(&filter)?;
        let ci = self.info().await?;
        let empty = Document::new();
        let plan = super::index::plan_query(&n, &empty, &ci.defs);
        let tx = current_tx();
        if let (PlanKind::Index, Some(idx)) = (plan.kind, plan.idx.as_ref()) {
            if !ci.has_ttl
                && tx.is_none()
                && plan.partitions.len() == 1
                && idx.fields.len() == 2
                && idx.fields[1].path == field
                && !idx.fields[1].desc
                && idx.partial.is_some()
            {
                // When every constraint but field 0's is implied by the partial index, the entries' c are the values.
                if let Some(vals) = self.distinct_from_entries(&ci, &n, &plan, idx).await? {
                    return Ok(vals);
                }
            }
            if plan.index_only && !ci.has_ttl && tx.is_none() && !field.contains('.') && plan.partitions.len() == 1 {
                let rows = self.client.exec_index_plan(None, &ci, &n, &plan, 0, false).await?;
                let mut seen_s = FxHashSet::default();
                let mut seen_k = FxHashSet::default();
                let mut vals = Vec::new();
                for r in rows {
                    let Ok(doc) = decode(&r.raw) else { continue };
                    match doc.get(field) {
                        None | Some(Bson::Null) => {}
                        Some(Bson::String(s)) => {
                            if seen_s.insert(s.clone()) {
                                vals.push(Bson::String(s.clone()));
                            }
                        }
                        Some(Bson::Array(a)) => {
                            for v in a {
                                if seen_k.insert(eq_prefix(v)) {
                                    vals.push(v.clone());
                                }
                            }
                        }
                        Some(v) => {
                            if seen_k.insert(eq_prefix(v)) {
                                vals.push(v.clone());
                            }
                        }
                    }
                }
                return Ok(vals);
            }
        }
        let rows = self.client.exec_plan(tx.as_deref(), &ci, &n, &plan, &empty, 0, 0).await?;
        let parts: Vec<String> = field.split('.').map(str::to_string).collect();
        let mut seen = FxHashSet::default();
        let mut vals = Vec::new();
        for r in &rows {
            for v in expand(&resolve(r.doc(), &parts)).into_iter().flatten() {
                if seen.insert(eq_prefix(v)) {
                    vals.push(v.clone());
                }
            }
        }
        Ok(vals)
    }

    async fn distinct_from_entries(&self, ci: &ColInfo, n: &Node, plan: &QueryPlan, idx: &Arc<IndexDef>) -> DbResult<Option<Vec<Bson>>> {
        let conj = conjuncts(n);
        let mut by: FxHashMap<&str, Vec<&super::filter::Op>> = FxHashMap::default();
        let mut extra = false;
        for c in &conj {
            match c {
                Node::Path(p) => by.entry(p.path.as_str()).or_default().extend(p.ops.iter()),
                _ => extra = true,
            }
        }
        if extra || by.is_empty() {
            return Ok(None);
        }
        let mut partial: FxHashMap<&str, &Vec<super::filter::Op>> = FxHashMap::default();
        if let Some(p) = &idx.partial {
            for pc in conjuncts(p) {
                if let Node::Path(pn) = pc {
                    partial.insert(pn.path.as_str(), &pn.ops);
                }
            }
        }
        for (path, ops) in &by {
            if *path == idx.fields[0].path && ops.len() == 1 && ops[0].kind == super::filter::OpKind::Eq {
                continue;
            }
            let Some(reqs) = partial.get(path).filter(|r| !r.is_empty()) else { return Ok(None) };
            for qo in ops {
                if !reqs.iter().any(|req| super::index::op_implied_pub(req, qo)) {
                    return Ok(None);
                }
            }
        }
        let cql = ci.t.range_cql("c", !plan.c_lo.is_empty(), !plan.c_hi.is_empty(), false, false);
        let mut stmt = self.client.prep(&cql).await?;
        stmt.set_page_size(2000);
        let mut vals = vec![CqlValue::Text(idx.name.clone()), CqlValue::Blob(plan.partitions[0].clone())];
        if !plan.c_lo.is_empty() {
            vals.push(CqlValue::Blob(plan.c_lo.clone()));
        }
        if !plan.c_hi.is_empty() {
            vals.push(CqlValue::Blob(plan.c_hi.clone()));
        }
        let pager = self.client.session.execute_iter(stmt, vals).await.map_err(DbError::db)?;
        let mut it = pager.rows_stream::<(Vec<u8>,)>().map_err(DbError::db)?;
        let mut prev: Vec<u8> = Vec::new();
        let mut out = Vec::new();
        while let Some(row) = it.next().await {
            let (c,) = row.map_err(DbError::db)?;
            if c.is_empty() || c == prev {
                continue;
            }
            if let Some(s) = decode_text_key(&c) {
                prev = c;
                out.push(Bson::String(s));
            }
        }
        Ok(Some(out))
    }

    /// aggregate runs a pipeline; a leading $match (and $sort, $limit) is planned on the indexes.
    pub async fn aggregate(&self, stages: Vec<Document>) -> DbResult<Vec<Document>> {
        let mut filter = Document::new();
        let mut sort = Document::new();
        let mut limit = 0i64;
        let mut consumed = 0;
        let single = |d: &Document, k: &str| d.len() == 1 && d.keys().next().map(String::as_str) == Some(k);
        if let Some(Bson::Document(m)) = stages.first().filter(|s| single(s, "$match")).and_then(|s| s.get("$match")) {
            filter = m.clone();
            consumed = 1;
            if let Some(Bson::Document(s)) = stages.get(1).filter(|s| single(s, "$sort")).and_then(|s| s.get("$sort")) {
                sort = s.clone();
                consumed = 2;
                if let Some(l) = stages.get(2).filter(|s| single(s, "$limit")).and_then(|s| s.get("$limit")) {
                    if let Some((i, f, is_int)) = number(l) {
                        limit = if is_int { i } else { f as i64 };
                        consumed = 3;
                    }
                }
            }
        }
        let n = compile(&filter)?;
        let ci = self.info().await?;
        let plan = super::index::plan_query(&n, &sort, &ci.defs);
        let tx = current_tx();
        let rows = self.client.exec_plan(tx.as_deref(), &ci, &n, &plan, &sort, 0, limit).await?;
        let docs: Vec<Document> = rows.into_iter().filter_map(|r| r.doc).collect();
        run_pipeline(docs, &stages[consumed..])
    }

    pub(crate) async fn insert_doc(&self, doc: Document) -> DbResult<Bson> {
        let (doc, id, id_key) = extract_or_assign_id(doc);
        let raw = to_raw(&doc)?;
        let op = TxOp { ks: self.ks.to_string(), col: self.name.to_string(), id_key, new_raw: raw, is_insert: true, ..Default::default() };
        self.client.exec_op(op).await?;
        Ok(id)
    }

    /// append_many writes new documents of an append-only log, 16 at a time, without the compare-and-set of an insert
    /// (see Client::append_doc): for logs written on every request, whose documents get a fresh ID and never change.
    /// Not inside a transaction: a log entry is written whatever the request's changes did.
    pub async fn append_many(&self, docs: Vec<Document>) -> DbResult<()> {
        let results: Vec<DbResult<()>> = stream::iter(docs)
            .map(|d| async move {
                let (doc, _, id_key) = extract_or_assign_id(d);
                let raw = to_raw(&doc)?;
                self.client.append_doc(&self.ks, &self.name, id_key, raw).await
            })
            .buffer_unordered(16)
            .collect()
            .await;
        results.into_iter().collect()
    }

    /// insert_many inserts documents; ordered stops at the first duplicate, unordered tries them all (at once).
    pub async fn insert_many(&self, docs: Vec<Document>, ordered: bool) -> DbResult<Vec<Bson>> {
        let mut errs: Vec<(usize, String)> = Vec::new();
        let mut ids = Vec::with_capacity(docs.len());
        if !ordered && !in_tx() && docs.len() > 1 {
            let results: Vec<(usize, DbResult<Bson>)> = stream::iter(docs.into_iter().enumerate())
                .map(|(i, d)| async move { (i, self.insert_doc(d).await) })
                .buffer_unordered(16)
                .collect()
                .await;
            let mut sorted = results;
            sorted.sort_by_key(|(i, _)| *i);
            for (i, r) in sorted {
                match r {
                    Ok(id) => ids.push(id),
                    Err(DbError::Duplicate(name)) => errs.push((i, name)),
                    Err(e) => return Err(e),
                }
            }
        } else {
            for (i, d) in docs.into_iter().enumerate() {
                match self.insert_doc(d).await {
                    Ok(id) => ids.push(id),
                    Err(DbError::Duplicate(name)) => {
                        errs.push((i, name));
                        if ordered {
                            return Err(DbError::BulkDuplicate(errs));
                        }
                    }
                    Err(e) => return Err(e),
                }
            }
        }
        if !errs.is_empty() {
            return Err(DbError::BulkDuplicate(errs));
        }
        Ok(ids)
    }

    pub(crate) async fn update_matching(&self, filter: Document, update: Update, upsert: bool, multi: bool, af: &[Document]) -> DbResult<UpdateResult> {
        let n = compile(&filter)?;
        let ci = self.info().await?;
        let prep = prepare_update(&update, af)?;
        let empty = Document::new();
        let tx = current_tx();
        for _ in 0..6 {
            let plan = super::index::plan_query(&n, &empty, &ci.defs);
            let rows = self.client.exec_plan(tx.as_deref(), &ci, &n, &plan, &empty, 0, if multi { 0 } else { 1 }).await?;
            if rows.is_empty() {
                if !upsert {
                    return Ok(UpdateResult::default());
                }
                // A new document from the filter's equality fields and the update.
                let seed = upsert_seed(&filter);
                let new_doc = apply_prepared(Some(&seed), &prep, &filter, true)?;
                let (new_doc, id, id_key) = extract_or_assign_id(new_doc);
                let raw = to_raw(&new_doc)?;
                let op = TxOp { ks: self.ks.to_string(), col: self.name.to_string(), id_key, new_raw: raw, is_insert: true, ..Default::default() };
                match self.client.exec_op(op).await {
                    Err(DbError::TxConflict) => continue,
                    Err(e) => return Err(e),
                    Ok(()) => return Ok(UpdateResult { upserted: 1, upserted_id: Some(id), ..Default::default() }),
                }
            }
            let mut res = UpdateResult::default();
            let mut retry = false;
            for r in rows {
                let new_doc = apply_prepared(r.doc.as_ref(), &prep, &filter, false)?;
                let new_raw = to_raw(&new_doc)?;
                res.matched += 1;
                if new_raw == r.raw {
                    continue;
                }
                let op = TxOp {
                    ks: self.ks.to_string(),
                    col: self.name.to_string(),
                    id_key: r.id_key,
                    old_raw: r.raw,
                    new_raw,
                    expect_ver: r.ver,
                    ..Default::default()
                };
                match self.client.exec_op(op).await {
                    Err(DbError::TxConflict) if tx.is_none() => {
                        retry = true;
                        break;
                    }
                    Err(e) => return Err(e),
                    Ok(()) => res.modified += 1,
                }
            }
            if !retry {
                return Ok(res);
            }
        }
        Err(DbError::TxConflict)
    }

    /// replace_one replaces the first matching document whole, keeping its _id.
    pub async fn replace_one(&self, filter: Document, replacement: Document, upsert: bool) -> DbResult<UpdateResult> {
        let n = compile(&filter)?;
        let ci = self.info().await?;
        let empty = Document::new();
        let tx = current_tx();
        for _ in 0..6 {
            let plan = super::index::plan_query(&n, &empty, &ci.defs);
            let rows = self.client.exec_plan(tx.as_deref(), &ci, &n, &plan, &empty, 0, 1).await?;
            let Some(r) = rows.into_iter().next() else {
                if !upsert {
                    return Ok(UpdateResult::default());
                }
                let mut doc = replacement.clone();
                if !doc.contains_key("_id") {
                    if let Some(idv) = filter.get("_id") {
                        let mut d = Document::new();
                        d.insert("_id", idv.clone());
                        d.extend(doc);
                        doc = d;
                    }
                }
                let (doc, id, id_key) = extract_or_assign_id(doc);
                let raw = to_raw(&doc)?;
                let op = TxOp { ks: self.ks.to_string(), col: self.name.to_string(), id_key, new_raw: raw, is_insert: true, ..Default::default() };
                match self.client.exec_op(op).await {
                    Err(DbError::TxConflict) => continue,
                    Err(e) => return Err(e),
                    Ok(()) => return Ok(UpdateResult { upserted: 1, upserted_id: Some(id), ..Default::default() }),
                }
            };
            let mut doc = replacement.clone();
            doc.insert("_id", r.doc().get("_id").cloned().unwrap_or(Bson::Null));
            let raw = to_raw(&doc)?;
            if raw == r.raw {
                return Ok(UpdateResult { matched: 1, ..Default::default() });
            }
            let op = TxOp {
                ks: self.ks.to_string(),
                col: self.name.to_string(),
                id_key: r.id_key,
                old_raw: r.raw,
                new_raw: raw,
                expect_ver: r.ver,
                ..Default::default()
            };
            match self.client.exec_op(op).await {
                Err(DbError::TxConflict) if tx.is_none() => continue,
                Err(e) => return Err(e),
                Ok(()) => return Ok(UpdateResult { matched: 1, modified: 1, ..Default::default() }),
            }
        }
        Err(DbError::TxConflict)
    }

    pub(crate) async fn delete_matching(&self, filter: Document, multi: bool) -> DbResult<i64> {
        let n = compile(&filter)?;
        let ci = self.info().await?;
        let empty = Document::new();
        let tx = current_tx();
        let plan = super::index::plan_query(&n, &empty, &ci.defs);
        let rows = self.client.exec_plan(tx.as_deref(), &ci, &n, &plan, &empty, 0, if multi { 0 } else { 1 }).await?;
        let mut deleted = 0;
        for r in rows {
            let op = TxOp {
                ks: self.ks.to_string(),
                col: self.name.to_string(),
                id_key: r.id_key,
                old_raw: r.raw,
                expect_ver: r.ver,
                is_delete: true,
                ..Default::default()
            };
            self.client.exec_op(op).await?;
            deleted += 1;
        }
        Ok(deleted)
    }

    /// find_one_and_delete deletes the first matching document (by the sort) and returns it.
    pub async fn find_one_and_delete(&self, filter: Document, sort: Option<Document>, projection: Option<Document>) -> DbResult<Option<Document>> {
        let n = compile(&filter)?;
        let ci = self.info().await?;
        let sort = sort.unwrap_or_default();
        let tx = current_tx();
        for _ in 0..6 {
            let plan = super::index::plan_query(&n, &sort, &ci.defs);
            let rows = self.client.exec_plan(tx.as_deref(), &ci, &n, &plan, &sort, 0, 1).await?;
            let Some(r) = rows.into_iter().next() else { return Ok(None) };
            let doc = r.doc.clone().unwrap_or_default();
            let op = TxOp {
                ks: self.ks.to_string(),
                col: self.name.to_string(),
                id_key: r.id_key,
                old_raw: r.raw,
                expect_ver: r.ver,
                is_delete: true,
                ..Default::default()
            };
            match self.client.exec_op(op).await {
                Err(DbError::TxConflict) if tx.is_none() => continue,
                Err(e) => return Err(e),
                Ok(()) => {}
            }
            return Ok(Some(match projection.as_ref().filter(|p| !p.is_empty()) {
                Some(p) => project_doc(&doc, p),
                None => doc,
            }));
        }
        Err(DbError::TxConflict)
    }

    /// find_one_and_update updates the first matching document (by the sort) and returns it, before or after.
    pub async fn find_one_and_update(&self, filter: Document, update: impl Into<Update>, o: FindAndModify) -> DbResult<Option<Document>> {
        let update = update.into();
        let n = compile(&filter)?;
        let ci = self.info().await?;
        let sort = o.sort.clone().unwrap_or_default();
        let proj = o.projection.as_ref().filter(|p| !p.is_empty());
        let tx = current_tx();
        for _ in 0..6 {
            let plan = super::index::plan_query(&n, &sort, &ci.defs);
            let rows = self.client.exec_plan(tx.as_deref(), &ci, &n, &plan, &sort, 0, 1).await?;
            let Some(r) = rows.into_iter().next() else {
                if !o.upsert {
                    return Ok(None);
                }
                let seed = upsert_seed(&filter);
                let new_doc = apply_update(Some(&seed), &update, &filter, &[], true)?;
                let (new_doc, _, id_key) = extract_or_assign_id(new_doc);
                let raw = to_raw(&new_doc)?;
                let op = TxOp { ks: self.ks.to_string(), col: self.name.to_string(), id_key, new_raw: raw, is_insert: true, ..Default::default() };
                match self.client.exec_op(op).await {
                    Err(DbError::TxConflict) => continue,
                    Err(e) => return Err(e),
                    Ok(()) => {}
                }
                if !o.return_after {
                    return Ok(None);
                }
                return Ok(Some(match proj {
                    Some(p) => project_doc(&new_doc, p),
                    None => new_doc,
                }));
            };
            let new_doc = apply_update(r.doc.as_ref(), &update, &filter, &[], false)?;
            let new_raw = to_raw(&new_doc)?;
            if new_raw != r.raw {
                let op = TxOp {
                    ks: self.ks.to_string(),
                    col: self.name.to_string(),
                    id_key: r.id_key.clone(),
                    old_raw: r.raw.clone(),
                    new_raw,
                    expect_ver: r.ver,
                    ..Default::default()
                };
                match self.client.exec_op(op).await {
                    Err(DbError::TxConflict) if tx.is_none() => continue,
                    Err(e) => return Err(e),
                    Ok(()) => {}
                }
            }
            let out = if o.return_after { new_doc } else { r.doc.unwrap_or_default() };
            return Ok(Some(match proj {
                Some(p) => project_doc(&out, p),
                None => out,
            }));
        }
        Err(DbError::TxConflict)
    }

    async fn run_model(&self, idx: usize, m: WriteModel, res: &parking_lot::Mutex<BulkWriteResult>) -> DbResult<()> {
        let WriteModel::UpdateOne { filter, update, upsert, array_filters } = m;
        let r = self.update_matching(filter, update, upsert, false, &array_filters).await?;
        let mut g = res.lock();
        g.matched += r.matched;
        g.modified += r.modified;
        g.upserted += r.upserted;
        if let Some(id) = r.upserted_id {
            g.upserted_ids.insert(idx as i64, id);
        }
        Ok(())
    }

    /// bulk_write runs write models in order (stopping at the first duplicate), or unordered at once.
    pub async fn bulk_write(&self, models: Vec<WriteModel>, ordered: bool) -> DbResult<BulkWriteResult> {
        let res = parking_lot::Mutex::new(BulkWriteResult::default());
        let mut errs: Vec<(usize, String)> = Vec::new();
        if ordered || in_tx() {
            for (i, m) in models.into_iter().enumerate() {
                match self.run_model(i, m, &res).await {
                    Ok(()) => {}
                    Err(DbError::Duplicate(name)) => {
                        errs.push((i, name));
                        if ordered {
                            return Err(DbError::BulkDuplicate(errs));
                        }
                    }
                    Err(e) => return Err(e),
                }
            }
        } else {
            let results: Vec<(usize, DbResult<()>)> = stream::iter(models.into_iter().enumerate())
                .map(|(i, m)| {
                    let res = &res;
                    async move { (i, self.run_model(i, m, res).await) }
                })
                .buffer_unordered(16)
                .collect()
                .await;
            let mut first = None;
            for (i, r) in results {
                match r {
                    Ok(()) => {}
                    Err(DbError::Duplicate(name)) => errs.push((i, name)),
                    Err(e) => {
                        first.get_or_insert(e);
                    }
                }
            }
            if let Some(e) = first {
                return Err(e);
            }
        }
        if !errs.is_empty() {
            errs.sort_by_key(|(i, _)| *i);
            return Err(DbError::BulkDuplicate(errs));
        }
        Ok(res.into_inner())
    }

    /// create_indexes adds indexes and backfills the existing documents' entries for the new ones.
    pub(crate) async fn create_indexes(&self, models: Vec<IndexModel>) -> DbResult<Vec<String>> {
        let ci = self.info().await?;
        let mut by_name: FxHashSet<String> = ci.defs.iter().map(|d| d.name.clone()).collect();
        let mut added: Vec<Arc<IndexDef>> = Vec::new();
        let mut names = Vec::new();
        let mut next = ci.defs.clone();
        for m in &models {
            let def = compile_index_model(m)?;
            names.push(def.name.clone());
            if !by_name.insert(def.name.clone()) {
                continue;
            }
            let def = Arc::new(def);
            added.push(def.clone());
            next.push(def);
        }
        if added.is_empty() {
            return Ok(names);
        }
        let client = &self.client;
        let mut stmt = client.prep(&ci.t.q_scan_kd).await?;
        stmt.set_page_size(1000);
        let pager = client.session.execute_iter(stmt, &[]).await.map_err(DbError::db)?;
        let rows = pager.rows_stream::<(Vec<u8>, Option<Vec<u8>>)>().map_err(DbError::db)?;
        let added = &added;
        let next_ref = &next;
        let t = &ci.t;
        let results: Vec<DbResult<()>> = rows
            .map(|row| async move {
                let (k, raw) = row.map_err(DbError::db)?;
                let Some(raw) = raw.filter(|r| !r.is_empty()) else { return Ok(()) };
                let Ok(doc) = decode(&raw) else { return Ok(()) };
                let (xs, us) = build_doc_index_entries(&doc, &k, added);
                let ttl = doc_ttl_seconds(&doc, next_ref);
                if !us.is_empty() {
                    client.claim_unique_keys(t, &k, &[], &us, ttl).await?;
                }
                if !xs.is_empty() {
                    client.write_index_entries(t, &k, &[], &xs, ttl).await?;
                }
                Ok(())
            })
            .buffer_unordered(24)
            .collect()
            .await;
        for r in results {
            r?;
        }
        client.save_indexes(&self.ks, &self.name, next).await?;
        Ok(names)
    }

    pub(crate) async fn drop_index(&self, name: &str) -> DbResult<()> {
        let ci = self.info().await?;
        let Some(target) = ci.defs.iter().find(|d| d.name == name).cloned() else { return Ok(()) };
        let kept: Vec<Arc<IndexDef>> = ci.defs.iter().filter(|d| d.name != name).cloned().collect();
        // Save the new list first, so new writes stop maintaining the index, then remove its entries.
        self.client.save_indexes(&self.ks, &self.name, kept).await?;
        let mut stmt = self.client.prep(&ci.t.q_scan_kd).await?;
        stmt.set_page_size(500);
        let pager = self.client.session.execute_iter(stmt, &[]).await.map_err(DbError::db)?;
        let mut it = pager.rows_stream::<(Vec<u8>, Option<Vec<u8>>)>().map_err(DbError::db)?;
        let one = [target];
        while let Some(Ok((k, raw))) = it.next().await {
            let Some(raw) = raw.filter(|r| !r.is_empty()) else { continue };
            let Ok(doc) = decode(&raw) else { continue };
            let (xs, us): (Vec<IndexEntry>, Vec<IndexEntry>) = build_doc_index_entries(&doc, &k, &one);
            self.client.delete_index_entries(&ci.t, &k, &xs).await;
            self.client.release_unique_keys(&ci.t, &k, &us).await;
        }
        Ok(())
    }
}
