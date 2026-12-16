//! Writes. A single document's write claims its unique keys and writes its new index entries, then compare-and-sets
//! the document on its version, then removes stale entries and claims. A transaction (with_transaction) stages its
//! writes (reads inside it see them), then at commit claims every unique key, locks every document (lk), writes a
//! commit record in z_tx — the point of no return — and applies and unlocks each document. Whoever later meets a lock
//! whose transaction committed finishes it; a lock whose transaction never committed is released.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use bson::{doc, spec::BinarySubtype, Binary, Bson, Document};
use bytes::Bytes;
use chrono::Utc;
use futures::stream::{self, StreamExt};
use parking_lot::Mutex;
use rand_core::RngCore;
use rustc_hash::{FxHashMap, FxHashSet};
use scylla::serialize::row::SerializeRow;
use scylla::statement::batch::{Batch, BatchType};
use scylla::value::{CqlTimestamp, CqlValue, Row};

use super::index::{build_doc_index_entries, IndexDef, IndexEntry};
use super::schema::ColTables;
use super::{Client, DbError, DbResult};

tokio::task_local! {
    static TX: Arc<TxState>;
}

/// current_tx is the transaction this task runs inside, if any.
pub fn current_tx() -> Option<Arc<TxState>> {
    TX.try_with(|t| t.clone()).ok()
}

/// in_tx reports whether this task runs inside a multi-document transaction.
pub fn in_tx() -> bool {
    TX.try_with(|_| ()).is_ok()
}

/// TxOp is one document write within a transaction or a single-document compare-and-set.
#[derive(Debug, Clone, Default)]
pub struct TxOp {
    pub ks: String,
    pub col: String,
    pub id_key: Vec<u8>,
    /// empty on insert
    pub old_raw: Bytes,
    /// empty on delete
    pub new_raw: Bytes,
    /// 0 on insert
    pub expect_ver: i64,
    pub is_insert: bool,
    pub is_delete: bool,
    pub ttl_sec: i32,
    pub old_x: Vec<IndexEntry>,
    pub new_x: Vec<IndexEntry>,
    pub old_u: Vec<IndexEntry>,
    pub new_u: Vec<IndexEntry>,
}

pub struct TxState {
    pub id: String,
    inner: Mutex<TxInner>,
}

#[derive(Default)]
struct TxInner {
    ops: Vec<Option<TxOp>>,
    /// "ks.col|idKey" -> the latest staged op, so reads inside a transaction see its earlier writes
    overlay: FxHashMap<Vec<u8>, usize>,
    /// documents read by _id during this attempt, so one is not read twice
    reads: FxHashMap<Vec<u8>, (Bytes, i64)>,
}

fn overlay_key(ks: &str, col: &str, id_key: &[u8]) -> Vec<u8> {
    let mut k = Vec::with_capacity(ks.len() + col.len() + id_key.len() + 2);
    k.extend_from_slice(ks.as_bytes());
    k.push(b'.');
    k.extend_from_slice(col.as_bytes());
    k.push(b'|');
    k.extend_from_slice(id_key);
    k
}

/// A staged write as a read sees it: gone (deleted) or its new bytes, and the version it expects.
pub struct Staged {
    pub gone: bool,
    pub raw: Bytes,
    pub ver: i64,
}

impl TxState {
    fn new() -> TxState {
        TxState { id: uuid::Uuid::new_v4().to_string(), inner: Mutex::new(TxInner::default()) }
    }

    pub fn stage(&self, mut op: TxOp) {
        let mut g = self.inner.lock();
        let k = overlay_key(&op.ks, &op.col, &op.id_key);
        if let Some(&i) = g.overlay.get(&k) {
            // Merge with the earlier staged write of the same document: keep the stored version and bytes it expects.
            let prev = g.ops[i].as_ref().expect("staged op");
            op.expect_ver = prev.expect_ver;
            op.old_raw = prev.old_raw.clone();
            if prev.is_insert {
                if op.is_delete {
                    // Inserted then deleted within the same transaction: nothing to write.
                    g.ops[i] = None;
                    g.overlay.remove(&k);
                    return;
                }
                op.is_insert = true;
            }
            g.ops[i] = Some(op);
            return;
        }
        let i = g.ops.len();
        g.ops.push(Some(op));
        g.overlay.insert(k, i);
    }

    pub fn get_overlay(&self, ks: &str, col: &str, id_key: &[u8]) -> Option<Staged> {
        let g = self.inner.lock();
        let i = *g.overlay.get(&overlay_key(ks, col, id_key))?;
        let op = g.ops[i].as_ref()?;
        Some(Staged { gone: op.is_delete || op.new_raw.is_empty(), raw: op.new_raw.clone(), ver: op.expect_ver })
    }

    pub fn get_read(&self, ks: &str, col: &str, id_key: &[u8]) -> Option<(Bytes, i64)> {
        self.inner.lock().reads.get(&overlay_key(ks, col, id_key)).cloned()
    }

    pub fn put_read(&self, ks: &str, col: &str, id_key: &[u8], raw: Bytes, ver: i64) {
        self.inner.lock().reads.insert(overlay_key(ks, col, id_key), (raw, ver));
    }

    /// staged_in is every staged write of one collection, in the order staged.
    pub fn staged_in(&self, ks: &str, col: &str) -> Vec<(Vec<u8>, Staged)> {
        let g = self.inner.lock();
        g.ops
            .iter()
            .flatten()
            .filter(|op| op.ks == ks && op.col == col)
            .map(|op| {
                (op.id_key.clone(), Staged { gone: op.is_delete || op.new_raw.is_empty(), raw: op.new_raw.clone(), ver: op.expect_ver })
            })
            .collect()
    }

    fn take_ops(&self) -> Vec<TxOp> {
        let mut g = self.inner.lock();
        std::mem::take(&mut g.ops).into_iter().flatten().collect()
    }
}

/// doc_ttl_seconds is how long a document of a TTL-indexed collection has left, or 0 when it has no expiry.
pub fn doc_ttl_seconds(doc: &Document, defs: &[Arc<IndexDef>]) -> i32 {
    let now = Utc::now().timestamp_millis();
    for d in defs {
        if d.expire_after <= 0 || d.expire_field.is_empty() {
            continue;
        }
        if let Some(Bson::DateTime(dt)) = doc.get(&d.expire_field) {
            let exp = dt.timestamp_millis() + d.expire_after as i64 * 1000;
            let rem = ((exp - now) / 1000) as i32;
            return rem.max(1);
        }
    }
    0
}

/// is_doc_expired: the document has passed its TTL index's expiry.
pub fn is_doc_expired(doc: &Document, defs: &[Arc<IndexDef>]) -> bool {
    let now = Utc::now().timestamp_millis();
    for d in defs {
        if d.expire_after <= 0 || d.expire_field.is_empty() {
            continue;
        }
        if let Some(Bson::DateTime(dt)) = doc.get(&d.expire_field) {
            if now > dt.timestamp_millis() + d.expire_after as i64 * 1000 {
                return true;
            }
        }
    }
    false
}

/// The outcome of a lightweight transaction: applied, or the row's current lock, version and claim holder.
#[derive(Default)]
pub struct Cas {
    pub applied: bool,
    pub lk: String,
    pub v: i64,
    pub id: Vec<u8>,
}

fn diff_x(a: &[IndexEntry], b: &[IndexEntry]) -> Vec<IndexEntry> {
    if b.is_empty() {
        return a.to_vec();
    }
    let set: FxHashSet<(&str, &[u8], &[u8])> = b.iter().map(|e| (e.i.as_str(), e.p.as_slice(), e.c.as_slice())).collect();
    a.iter().filter(|e| !set.contains(&(e.i.as_str(), e.p.as_slice(), e.c.as_slice()))).cloned().collect()
}

fn diff_u(a: &[IndexEntry], b: &[IndexEntry]) -> Vec<IndexEntry> {
    if b.is_empty() {
        return a.to_vec();
    }
    let set: FxHashSet<(&str, &[u8])> = b.iter().map(|e| (e.i.as_str(), e.uk.as_slice())).collect();
    a.iter().filter(|e| !set.contains(&(e.i.as_str(), e.uk.as_slice()))).cloned().collect()
}

/// group_by_partition lists the positions of the entries of each partition (i, p), partitions in first-seen order.
fn group_by_partition(entries: &[IndexEntry]) -> Vec<Vec<usize>> {
    let mut order: Vec<(&str, &[u8])> = Vec::new();
    let mut by: FxHashMap<(&str, &[u8]), Vec<usize>> = FxHashMap::default();
    for (i, e) in entries.iter().enumerate() {
        let k = (e.i.as_str(), e.p.as_slice());
        by.entry(k)
            .or_insert_with(|| {
                order.push(k);
                Vec::new()
            })
            .push(i);
    }
    order.into_iter().filter_map(|k| by.remove(&k)).collect()
}

fn compute_entries(op: &mut TxOp, defs: &[Arc<IndexDef>]) -> DbResult<()> {
    if !op.old_raw.is_empty() {
        let d: Document = bson::from_slice(&op.old_raw).map_err(DbError::db)?;
        (op.old_x, op.old_u) = build_doc_index_entries(&d, &op.id_key, defs);
    }
    if !op.is_delete && !op.new_raw.is_empty() {
        let d: Document = bson::from_slice(&op.new_raw).map_err(DbError::db)?;
        (op.new_x, op.new_u) = build_doc_index_entries(&d, &op.id_key, defs);
    }
    Ok(())
}

fn encode_ops(ops: &[TxOp]) -> Vec<u8> {
    let bin = |b: &[u8]| Bson::Binary(Binary { subtype: BinarySubtype::Generic, bytes: b.to_vec() });
    let list: Vec<Bson> = ops
        .iter()
        .map(|op| {
            let mut d = doc! {"ks": &op.ks, "col": &op.col, "id_key": bin(&op.id_key)};
            if !op.old_raw.is_empty() {
                d.insert("old_raw", bin(&op.old_raw));
            }
            if !op.new_raw.is_empty() {
                d.insert("new_raw", bin(&op.new_raw));
            }
            d.insert("ver", op.expect_ver);
            if op.is_insert {
                d.insert("ins", true);
            }
            if op.is_delete {
                d.insert("del", true);
            }
            if op.ttl_sec != 0 {
                d.insert("ttl", op.ttl_sec);
            }
            Bson::Document(d)
        })
        .collect();
    bson::to_vec(&doc! {"ops": list}).unwrap_or_default()
}

fn decode_ops(raw: &[u8]) -> Vec<TxOp> {
    let Ok(d) = bson::from_slice::<Document>(raw) else { return Vec::new() };
    let Ok(list) = d.get_array("ops") else { return Vec::new() };
    let bytes = |d: &Document, k: &str| match d.get(k) {
        Some(Bson::Binary(b)) => b.bytes.clone(),
        _ => Vec::new(),
    };
    list.iter()
        .filter_map(|x| match x {
            Bson::Document(o) => Some(TxOp {
                ks: o.get_str("ks").unwrap_or("").to_string(),
                col: o.get_str("col").unwrap_or("").to_string(),
                id_key: bytes(o, "id_key"),
                old_raw: Bytes::from(bytes(o, "old_raw")),
                new_raw: Bytes::from(bytes(o, "new_raw")),
                expect_ver: match o.get("ver") {
                    Some(Bson::Int64(n)) => *n,
                    Some(Bson::Int32(n)) => *n as i64,
                    _ => 0,
                },
                is_insert: o.get_bool("ins").unwrap_or(false),
                is_delete: o.get_bool("del").unwrap_or(false),
                ttl_sec: o.get_i32("ttl").unwrap_or(0),
                ..Default::default()
            }),
            _ => None,
        })
        .collect()
}

fn jitter_ms() -> u64 {
    5 + (rand_core::OsRng.next_u32() % 25) as u64
}

impl Client {
    /// with_transaction runs f inside a transaction and commits its writes atomically, retrying the whole of f (up to
    /// 12 times) when another writer got there first. An error from f itself ends it without writing anything.
    pub async fn with_transaction<T, E, F, Fut>(&self, mut f: F) -> Result<T, E>
    where
        F: FnMut() -> Fut,
        Fut: Future<Output = Result<T, E>>,
        E: From<DbError>,
    {
        const MAX_ATTEMPTS: usize = 12;
        for attempt in 0..MAX_ATTEMPTS {
            let tx = Arc::new(TxState::new());
            let val = TX.scope(tx.clone(), f()).await?;
            match self.commit_tx(&tx).await {
                Ok(()) => return Ok(val),
                Err(DbError::TxConflict) if attempt + 1 < MAX_ATTEMPTS => {
                    tokio::time::sleep(Duration::from_millis(jitter_ms())).await;
                }
                Err(e) => return Err(e.into()),
            }
        }
        Err(DbError::TxConflict.into())
    }

    /// cas runs a lightweight transaction and reads its outcome by column name.
    pub(crate) async fn cas(&self, cql: &str, values: impl SerializeRow) -> DbResult<Cas> {
        let stmt = self.prep(cql).await?;
        let res = self.session.execute_unpaged(&stmt, values).await.map_err(DbError::db)?;
        let rows = res.into_rows_result().map_err(DbError::db)?;
        let mut out = Cas::default();
        let Some(row) = rows.maybe_first_row::<Row>().map_err(DbError::db)? else { return Ok(out) };
        for (spec, val) in rows.column_specs().iter().zip(row.columns) {
            match (spec.name(), val) {
                ("[applied]", Some(CqlValue::Boolean(b))) => out.applied = b,
                ("lk", Some(CqlValue::Text(s) | CqlValue::Ascii(s))) => out.lk = s,
                ("v", Some(CqlValue::BigInt(n))) => out.v = n,
                ("id", Some(CqlValue::Blob(b))) => out.id = b,
                _ => {}
            }
        }
        Ok(out)
    }

    /// exec_op stages a write inside a transaction, or applies it at once outside one.
    pub(crate) async fn exec_op(&self, op: TxOp) -> DbResult<()> {
        if let Some(tx) = current_tx() {
            tx.stage(op);
            return Ok(());
        }
        self.apply_single_op(op).await
    }

    /// append_doc writes one new document of an append-only log (a fresh ID, no unique index, never changed after):
    /// its index entries, then the document, by plain writes. An ordinary insert pays a compare-and-set (a Paxos round
    /// trip in ScyllaDB) to refuse a duplicate ID; a log that writes on every request cannot afford one, and needs none.
    pub(crate) async fn append_doc(&self, ks: &str, col: &str, id_key: Vec<u8>, raw: Bytes) -> DbResult<()> {
        let ci = self.col_info(ks, col).await?;
        let mut op = TxOp { ks: ks.to_string(), col: col.to_string(), id_key, new_raw: raw, is_insert: true, ..Default::default() };
        compute_entries(&mut op, &ci.defs)?;
        if !op.new_u.is_empty() {
            return Err(DbError::db(anyhow::anyhow!("{col} has a unique index: append_doc cannot keep it")));
        }
        if ci.has_ttl {
            if let Ok(d) = bson::from_slice::<Document>(&op.new_raw) {
                op.ttl_sec = doc_ttl_seconds(&d, &ci.defs);
            }
        }
        let t = &ci.t;
        // The index entries go first, as on every insert, so a document is never written that no query can find.
        self.write_index_entries(t, &op.id_key, &[], &op.new_x, op.ttl_sec).await?;
        let r = if op.ttl_sec > 0 {
            let stmt = self.prep(&t.q_put_doc_ttl).await?;
            self.session.execute_unpaged(&stmt, (op.id_key.as_slice(), &op.new_raw[..], 1i64, "", op.ttl_sec)).await
        } else {
            let stmt = self.prep(&t.q_put_doc).await?;
            self.session.execute_unpaged(&stmt, (op.id_key.as_slice(), &op.new_raw[..], 1i64, "")).await
        };
        r.map_err(DbError::db)?;
        Ok(())
    }

    /// apply_single_op writes one document by compare-and-set, without a commit record.
    pub(crate) async fn apply_single_op(&self, mut op: TxOp) -> DbResult<()> {
        let ci = self.col_info(&op.ks, &op.col).await?;
        compute_entries(&mut op, &ci.defs)?;
        if !op.is_delete && ci.has_ttl {
            if let Ok(d) = bson::from_slice::<Document>(&op.new_raw) {
                op.ttl_sec = doc_ttl_seconds(&d, &ci.defs);
            }
        }
        let t = &ci.t;
        let id = op.id_key.as_slice();
        let claimed = if op.is_insert {
            // On inserts, claim unique keys and write index entries together before the document.
            let (c, w) = tokio::join!(
                self.claim_unique_keys(t, id, &op.old_u, &op.new_u, op.ttl_sec),
                self.write_index_entries(t, id, &op.old_x, &op.new_x, op.ttl_sec)
            );
            match (c, w) {
                (Err(ce), w) => {
                    if w.is_ok() {
                        self.delete_index_entries(t, id, &op.new_x).await;
                    }
                    return Err(ce);
                }
                (Ok(cl), Err(we)) => {
                    self.release_unique_keys(t, id, &cl).await;
                    return Err(we);
                }
                (Ok(cl), Ok(())) => cl,
            }
        } else {
            // 1. Claim the unique keys the old document did not hold. 2. Write the new index entries before the
            // document, so a query never misses it.
            let cl = self.claim_unique_keys(t, id, &op.old_u, &op.new_u, op.ttl_sec).await?;
            if let Err(e) = self.write_index_entries(t, id, &op.old_x, &op.new_x, op.ttl_sec).await {
                self.release_unique_keys(t, id, &cl).await;
                return Err(e);
            }
            cl
        };

        // 3. Compare-and-set the document.
        let res = if op.is_insert {
            if op.ttl_sec > 0 {
                self.cas(&t.q_insert_doc_ttl, (id, &op.new_raw[..], 1i64, "", op.ttl_sec)).await
            } else {
                self.cas(&t.q_insert_doc, (id, &op.new_raw[..], 1i64, "")).await
            }
        } else if op.is_delete {
            self.cas(&t.q_delete_doc, (id, op.expect_ver)).await
        } else if op.ttl_sec > 0 {
            self.cas(&t.q_update_doc_ttl, (op.ttl_sec, &op.new_raw[..], op.expect_ver + 1, id, op.expect_ver)).await
        } else {
            self.cas(&t.q_update_doc, (&op.new_raw[..], op.expect_ver + 1, id, op.expect_ver)).await
        };
        let cas = match res {
            Ok(c) => c,
            Err(e) => {
                self.release_unique_keys(t, id, &claimed).await;
                return Err(e);
            }
        };
        if !cas.applied {
            if op.is_insert {
                self.release_unique_keys(t, id, &claimed).await;
                self.delete_index_entries(t, id, &op.new_x).await;
                return Err(DbError::Duplicate("_id_1".into()));
            }
            if !cas.lk.is_empty() {
                let _ = self.resolve_stale_lock(&op.ks, t, id, cas.v, &cas.lk).await;
            }
            self.release_unique_keys(t, id, &claimed).await;
            if !op.is_delete {
                self.delete_index_entries(t, id, &diff_x(&op.new_x, &op.old_x)).await;
            }
            return Err(DbError::TxConflict);
        }

        // 4. Remove stale index entries and unique claims now the document is written.
        let del_x = diff_x(&op.old_x, &op.new_x);
        let rel_u = diff_u(&op.old_u, &op.new_u);
        tokio::join!(self.delete_index_entries(t, id, &del_x), self.release_unique_keys(t, id, &rel_u));
        Ok(())
    }

    /// commit_tx commits a transaction's staged writes atomically (two-phase over lightweight transactions).
    pub(crate) async fn commit_tx(&self, tx: &TxState) -> DbResult<()> {
        let mut ops = tx.take_ops();
        if ops.is_empty() {
            return Ok(());
        }
        if ops.len() == 1 {
            return self.apply_single_op(ops.pop().unwrap()).await;
        }
        // The commit record goes to the main keyspace (or the first write's).
        let coord = if self.default_ks.is_empty() { ops[0].ks.clone() } else { self.default_ks.clone() };
        self.ensure_keyspace(&coord).await?;
        let mut infos = Vec::with_capacity(ops.len());
        for op in ops.iter_mut() {
            let ci = self.col_info(&op.ks, &op.col).await?;
            compute_entries(op, &ci.defs)?;
            if !op.is_delete && ci.has_ttl {
                if let Ok(d) = bson::from_slice::<Document>(&op.new_raw) {
                    op.ttl_sec = doc_ttl_seconds(&d, &ci.defs);
                }
            }
            infos.push(ci);
        }

        // 1. Claim the unique keys of every write.
        let to_claim: Vec<usize> = (0..ops.len()).filter(|&i| !diff_u(&ops[i].new_u, &ops[i].old_u).is_empty()).collect();
        let claims: Vec<(usize, DbResult<Vec<IndexEntry>>)> = stream::iter(to_claim)
            .map(|i: usize| {
                let (op, t) = (&ops[i], &infos[i].t);
                async move { (i, self.claim_unique_keys(t, &op.id_key, &op.old_u, &op.new_u, op.ttl_sec).await) }
            })
            .buffer_unordered(16)
            .collect()
            .await;
        let mut all_claimed: Vec<(usize, Vec<IndexEntry>)> = Vec::new();
        let mut first_err = None;
        for (i, r) in claims {
            match r {
                Ok(cl) if !cl.is_empty() => all_claimed.push((i, cl)),
                Ok(_) => {}
                Err(e) => {
                    first_err.get_or_insert(e);
                }
            }
        }
        let rollback_claims = |claimed: Vec<(usize, Vec<IndexEntry>)>| {
            let ops = &ops;
            let infos = &infos;
            async move {
                for (i, cl) in claimed {
                    self.release_unique_keys(&infos[i].t, &ops[i].id_key, &cl).await;
                }
            }
        };
        if let Some(e) = first_err {
            rollback_claims(all_claimed).await;
            return Err(e);
        }

        // 2. Lock every document.
        let txid = tx.id.as_str();
        let coord_ref = coord.as_str();
        let locks: Vec<(usize, DbResult<()>)> = stream::iter(0..ops.len())
            .map(|i: usize| {
                let (op, t) = (&ops[i], &infos[i].t);
                async move {
                    let r = async {
                        if op.is_insert {
                            let c = self.cas(&t.q_lock_insert_doc, (op.id_key.as_slice(), &[] as &[u8], txid)).await?;
                            if !c.applied {
                                if !c.lk.is_empty() {
                                    let _ = self.resolve_stale_lock(coord_ref, t, &op.id_key, c.v, &c.lk).await;
                                }
                                return Err(DbError::Duplicate("_id_1".into()));
                            }
                        } else {
                            let c = self.cas(&t.q_lock_update_doc, (txid, op.id_key.as_slice(), op.expect_ver)).await?;
                            if !c.applied {
                                if !c.lk.is_empty() {
                                    let _ = self.resolve_stale_lock(coord_ref, t, &op.id_key, c.v, &c.lk).await;
                                }
                                return Err(DbError::TxConflict);
                            }
                        }
                        Ok(())
                    }
                    .await;
                    (i, r)
                }
            })
            .buffer_unordered(16)
            .collect()
            .await;
        let mut locked = Vec::new();
        let mut first_err = None;
        for (i, r) in locks {
            match r {
                Ok(()) => locked.push(i),
                Err(e) => {
                    first_err.get_or_insert(e);
                }
            }
        }
        let rollback_locks = |locked: Vec<usize>| {
            let ops = &ops;
            let infos = &infos;
            async move {
                stream::iter(locked)
                    .for_each_concurrent(16, |i| async move {
                        let op = &ops[i];
                        let t = &infos[i].t;
                        let q = if op.is_insert { &t.q_unlock_del_doc } else { &t.q_unlock_upd_doc };
                        let _ = tokio::time::timeout(Duration::from_secs(5), self.cas(q, (op.id_key.as_slice(), txid))).await;
                    })
                    .await;
            }
        };
        if let Some(e) = first_err {
            rollback_locks(locked).await;
            rollback_claims(all_claimed).await;
            return Err(e);
        }

        // 3. The commit record: the point of no return.
        let exp = CqlTimestamp(Utc::now().timestamp_millis() + 5 * 60 * 1000);
        let q = format!("INSERT INTO {coord}.z_tx (id, state, ops, exp) VALUES (?, 'committed', ?, ?)");
        let rec = async {
            let stmt = self.prep(&q).await?;
            self.session.execute_unpaged(&stmt, (txid, encode_ops(&ops), exp)).await.map_err(DbError::db)?;
            Ok::<(), DbError>(())
        }
        .await;
        if let Err(e) = rec {
            rollback_locks(locked).await;
            rollback_claims(all_claimed).await;
            return Err(e);
        }

        // 4. Apply every write and release its lock.
        self.finish_committed_tx(&coord, txid, ops).await
    }

    async fn finish_committed_tx(&self, coord: &str, txid: &str, ops: Vec<TxOp>) -> DbResult<()> {
        let apply_one = |mut op: TxOp| async move {
            let ci = self.col_info(&op.ks, &op.col).await?;
            if op.old_x.is_empty() && op.new_x.is_empty() {
                let _ = compute_entries(&mut op, &ci.defs);
            }
            let t = &ci.t;
            let id = op.id_key.as_slice();
            self.write_index_entries(t, id, &op.old_x, &op.new_x, op.ttl_sec).await?;
            if op.is_delete {
                self.cas(&t.q_commit_del_doc, (id, txid)).await?;
            } else if op.ttl_sec > 0 {
                self.cas(&t.q_commit_upd_doc_ttl, (op.ttl_sec, &op.new_raw[..], op.expect_ver + 1, id, txid)).await?;
            } else {
                self.cas(&t.q_commit_upd_doc, (&op.new_raw[..], op.expect_ver + 1, id, txid)).await?;
            }
            let del_x = diff_x(&op.old_x, &op.new_x);
            let rel_u = diff_u(&op.old_u, &op.new_u);
            tokio::join!(self.delete_index_entries(t, id, &del_x), self.release_unique_keys(t, id, &rel_u));
            Ok::<(), DbError>(())
        };
        let results: Vec<DbResult<()>> = stream::iter(ops).map(apply_one).buffer_unordered(16).collect().await;
        if let Some(e) = results.into_iter().find_map(Result::err) {
            return Err(e);
        }
        if let Ok(stmt) = self.prep(&format!("DELETE FROM {coord}.z_tx WHERE id = ?")).await {
            let _ = self.session.execute_unpaged(&stmt, (txid,)).await;
        }
        Ok(())
    }

    /// resolve_stale_lock finishes a committed transaction or releases a lock whose transaction never committed.
    pub(crate) async fn resolve_stale_lock(&self, coord: &str, t: &ColTables, id_key: &[u8], row_ver: i64, txid: &str) -> DbResult<()> {
        if txid.is_empty() {
            return Ok(());
        }
        let unlock = || async move {
            let q = if row_ver == 0 { &t.q_unlock_del_doc } else { &t.q_unlock_upd_doc };
            let _ = self.cas(q, (id_key, txid)).await;
        };
        let stmt = self.prep(&format!("SELECT state, ops, exp FROM {coord}.z_tx WHERE id = ?")).await?;
        let Ok(res) = self.session.execute_unpaged(&stmt, (txid,)).await else { return Ok(()) };
        let Ok(rows) = res.into_rows_result() else { return Ok(()) };
        let row = match rows.maybe_first_row::<(Option<String>, Option<Vec<u8>>, Option<CqlTimestamp>)>() {
            Ok(Some(r)) => r,
            Ok(None) => {
                unlock().await;
                return Ok(());
            }
            Err(_) => return Ok(()),
        };
        let state = row.0.unwrap_or_default();
        if state == "committed" {
            let ops = decode_ops(&row.1.unwrap_or_default());
            if !ops.is_empty() {
                return Box::pin(self.finish_committed_tx(coord, txid, ops)).await;
            }
            return Ok(());
        }
        let exp = row.2.map_or(0, |t| t.0);
        if Utc::now().timestamp_millis() > exp {
            let q = format!("UPDATE {coord}.z_tx SET state = 'aborted' WHERE id = ? IF state = ?");
            let applied = self.cas(&q, (txid, state.as_str())).await.map(|c| c.applied).unwrap_or(false);
            if applied || state == "aborted" {
                unlock().await;
            }
        }
        Ok(())
    }

    /// recover_pending_txs finishes the committed transactions an earlier run left unapplied.
    pub(crate) async fn recover_pending_txs(&self, ks: &str) {
        let Ok(stmt) = self.prep(&format!("SELECT id, state, ops FROM {ks}.z_tx")).await else { return };
        let Ok(pager) = self.session.execute_iter(stmt, &[]).await else { return };
        let Ok(mut rows) = pager.rows_stream::<(String, Option<String>, Option<Vec<u8>>)>() else { return };
        let mut pending = Vec::new();
        while let Some(Ok((id, state, raw))) = rows.next().await {
            if state.as_deref() == Some("committed") {
                pending.push((id, decode_ops(&raw.unwrap_or_default())));
            }
        }
        for (id, ops) in pending {
            if !ops.is_empty() {
                let _ = self.finish_committed_tx(ks, &id, ops).await;
            }
        }
    }

    pub(crate) async fn claim_unique_keys(&self, t: &ColTables, id_key: &[u8], old_u: &[IndexEntry], new_u: &[IndexEntry], ttl: i32) -> DbResult<Vec<IndexEntry>> {
        let to_claim = diff_u(new_u, old_u);
        if to_claim.is_empty() {
            return Ok(Vec::new());
        }
        let claim_one = |u: IndexEntry| async move {
            let c = if ttl > 0 {
                self.cas(&t.q_claim_u_ttl, (u.i.as_str(), u.uk.as_slice(), id_key, ttl)).await?
            } else {
                self.cas(&t.q_claim_u, (u.i.as_str(), u.uk.as_slice(), id_key)).await?
            };
            if !c.applied && c.id != id_key {
                return Err(DbError::Duplicate(u.i));
            }
            Ok(if c.applied { Some(u) } else { None })
        };
        if to_claim.len() == 1 {
            return Ok(claim_one(to_claim.into_iter().next().unwrap()).await?.into_iter().collect());
        }
        let results: Vec<DbResult<Option<IndexEntry>>> = stream::iter(to_claim).map(claim_one).buffer_unordered(8).collect().await;
        let mut claimed = Vec::new();
        let mut first_err = None;
        for r in results {
            match r {
                Ok(Some(u)) => claimed.push(u),
                Ok(None) => {}
                Err(e) => {
                    first_err.get_or_insert(e);
                }
            }
        }
        if let Some(e) = first_err {
            self.release_unique_keys(t, id_key, &claimed).await;
            return Err(e);
        }
        Ok(claimed)
    }

    pub(crate) async fn release_unique_keys(&self, t: &ColTables, id_key: &[u8], list: &[IndexEntry]) {
        stream::iter(0..list.len())
            .for_each_concurrent(8, |i: usize| async move {
                let u = &list[i];
                let _ = self.cas(&t.q_release_u, (u.i.as_str(), u.uk.as_slice(), id_key)).await;
            })
            .await;
    }

    pub(crate) async fn write_index_entries(&self, t: &ColTables, id_key: &[u8], old_x: &[IndexEntry], new_x: &[IndexEntry], ttl: i32) -> DbResult<()> {
        let to_write = if ttl > 0 { new_x.to_vec() } else { diff_x(new_x, old_x) };
        if to_write.is_empty() {
            return Ok(());
        }
        let refs: Vec<&IndexEntry> = to_write.iter().collect();
        if refs.len() <= 32 {
            return self.x_batch(t, id_key, &refs, ttl, false).await;
        }
        // Group by partition (i, p) so large batches hit each partition together.
        let groups = group_by_partition(&to_write);
        let to_write = &to_write;
        let results: Vec<DbResult<()>> = stream::iter(groups)
            .map(|grp: Vec<usize>| async move {
                for chunk in grp.chunks(32) {
                    let refs: Vec<&IndexEntry> = chunk.iter().map(|&i| &to_write[i]).collect();
                    self.x_batch(t, id_key, &refs, ttl, false).await?;
                }
                Ok(())
            })
            .buffer_unordered(8)
            .collect()
            .await;
        results.into_iter().collect()
    }

    pub(crate) async fn delete_index_entries(&self, t: &ColTables, id_key: &[u8], to_del: &[IndexEntry]) {
        if to_del.is_empty() {
            return;
        }
        let refs: Vec<&IndexEntry> = to_del.iter().collect();
        if refs.len() <= 32 {
            let _ = self.x_batch(t, id_key, &refs, 0, true).await;
            return;
        }
        let groups = group_by_partition(to_del);
        stream::iter(groups)
            .for_each_concurrent(8, |grp: Vec<usize>| async move {
                for chunk in grp.chunks(32) {
                    let refs: Vec<&IndexEntry> = chunk.iter().map(|&i| &to_del[i]).collect();
                    let _ = self.x_batch(t, id_key, &refs, 0, true).await;
                }
            })
            .await;
    }

    /// x_batch writes (or deletes) index entries: one statement, or an unlogged batch of them.
    async fn x_batch(&self, t: &ColTables, id_key: &[u8], entries: &[&IndexEntry], ttl: i32, delete: bool) -> DbResult<()> {
        let cql = if delete {
            &t.q_delete_x
        } else if ttl > 0 {
            &t.q_write_x_ttl
        } else {
            &t.q_write_x
        };
        let stmt = self.prep(cql).await?;
        if entries.len() == 1 {
            let e = entries[0];
            let r = if ttl > 0 && !delete {
                self.session.execute_unpaged(&stmt, (e.i.as_str(), e.p.as_slice(), e.c.as_slice(), id_key, ttl)).await
            } else {
                self.session.execute_unpaged(&stmt, (e.i.as_str(), e.p.as_slice(), e.c.as_slice(), id_key)).await
            };
            r.map_err(DbError::db)?;
            return Ok(());
        }
        let mut batch = Batch::new(BatchType::Unlogged);
        for _ in entries {
            batch.append_statement(stmt.clone());
        }
        let r = if ttl > 0 && !delete {
            let vals: Vec<(&str, &[u8], &[u8], &[u8], i32)> =
                entries.iter().map(|e| (e.i.as_str(), e.p.as_slice(), e.c.as_slice(), id_key, ttl)).collect();
            self.session.batch(&batch, vals).await
        } else {
            let vals: Vec<(&str, &[u8], &[u8], &[u8])> = entries.iter().map(|e| (e.i.as_str(), e.p.as_slice(), e.c.as_slice(), id_key)).collect();
            self.session.batch(&batch, vals).await
        };
        r.map_err(DbError::db)?;
        Ok(())
    }
}
