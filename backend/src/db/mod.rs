//! db: AnnexOne's documents in MongoDB, through the official driver: find, find_one, count, distinct, aggregate,
//! insert, update, replace, delete, find_one_and_update, bulk writes, indexes and transactions, with the filters,
//! updates and pipelines the app writes, and its errors (no document, a duplicate key, MongoDB's code 11000, and a
//! transaction that met another writer).
//!
//! Each of the app's databases (the books, AnnexMart, the uploads' records, and the statistics' three: data, relations
//! and predictions) is a MongoDB database, and each kind of document one of its collections; documents are stored as the
//! app writes them.
//!
//! Transactions. with_transaction starts a MongoDB transaction on a session the calling task holds: every call made
//! inside it, on any collection of any database, joins that session, so its writes commit together or not at all.
//! A transaction that met another writer's change to the same document (TransientTransactionError) runs again from the
//! start. MongoDB runs transactions only on a replica set: compose runs one node as the set rs0.

pub mod index;
pub mod mode;
pub mod update;

use std::fmt;
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use bson::{Bson, Document, RawDocumentBuf};
use futures::stream::{self, StreamExt, TryStreamExt};
use mongodb::error::{ErrorKind, WriteFailure, TRANSIENT_TRANSACTION_ERROR, UNKNOWN_TRANSACTION_COMMIT_RESULT};
use mongodb::options::ReturnDocument;
use mongodb::ClientSession;
use rustc_hash::FxHashMap;
use serde::de::DeserializeOwned;

pub use index::IndexModel;
pub use update::Update;

/// DbError is a call's failure: no document, a duplicate key (MongoDB's code 11000), a transaction conflict, or the
/// database's own error.
#[derive(Debug)]
pub enum DbError {
    NoDocuments,
    Duplicate(String),
    BulkDuplicate(Vec<(usize, String)>),
    TxConflict,
    Msg(String),
    Db(anyhow::Error),
}

impl fmt::Display for DbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DbError::NoDocuments => f.write_str("db: no documents in result"),
            DbError::Duplicate(i) => write!(f, "duplicate key error index: {i}"),
            DbError::BulkDuplicate(v) => match v.first() {
                Some((_, i)) => write!(f, "duplicate key error index: {i}"),
                None => f.write_str("db: bulk write exception"),
            },
            DbError::TxConflict => f.write_str("db: concurrent transaction conflict"),
            DbError::Msg(m) => write!(f, "db: {m}"),
            DbError::Db(e) => write!(f, "{e:#}"),
        }
    }
}

impl std::error::Error for DbError {}

impl DbError {
    pub fn msg(m: impl Into<String>) -> DbError {
        DbError::Msg(m.into())
    }
    pub fn db(e: impl Into<anyhow::Error>) -> DbError {
        DbError::Db(e.into())
    }
    /// is_dup reports whether this is a unique constraint conflict (code 11000).
    pub fn is_dup(&self) -> bool {
        matches!(self, DbError::Duplicate(_)) || matches!(self, DbError::BulkDuplicate(v) if !v.is_empty())
    }
    pub fn is_no_docs(&self) -> bool {
        matches!(self, DbError::NoDocuments)
    }
    pub fn is_timeout(&self) -> bool {
        match self {
            DbError::Db(e) => {
                let s = format!("{e:#}").to_ascii_lowercase();
                s.contains("timeout") || s.contains("timed out")
            }
            _ => false,
        }
    }
}

pub type DbResult<T> = Result<T, DbError>;

/// dup_index is the name of the index a duplicate key error names ("… index: tid_1_code_1 dup key: …").
pub fn dup_index(msg: &str) -> String {
    msg.split("index: ").nth(1).and_then(|s| s.split_whitespace().next()).unwrap_or("").to_string()
}

/// map_err turns the driver's error into the app's: a duplicate key names its index, and an error that MongoDB marks
/// as a transaction's conflict with another writer also marks the running transaction to run again.
pub fn map_err(e: mongodb::error::Error) -> DbError {
    let transient = e.contains_label(TRANSIENT_TRANSACTION_ERROR);
    if transient {
        if let Some(tx) = current_tx() {
            tx.conflict.store(true, Ordering::Relaxed);
        }
    }
    let mapped = match e.kind.as_ref() {
        ErrorKind::Write(WriteFailure::WriteError(we)) if we.code == 11000 => Some(DbError::Duplicate(dup_index(&we.message))),
        ErrorKind::Command(ce) if ce.code == 11000 => Some(DbError::Duplicate(dup_index(&ce.message))),
        ErrorKind::InsertMany(im) => im
            .write_errors
            .as_ref()
            .map(|ws| ws.iter().filter(|w| w.code == 11000).map(|w| (w.index, dup_index(&w.message))).collect::<Vec<_>>())
            .filter(|d| !d.is_empty())
            .map(DbError::BulkDuplicate),
        _ => None,
    };
    match mapped {
        Some(m) => m,
        None if transient => DbError::TxConflict,
        None => DbError::Db(anyhow::Error::new(e)),
    }
}

/// Tx is a running transaction: its session, and whether MongoDB reported a conflict with another writer.
pub struct Tx {
    pub(crate) session: tokio::sync::Mutex<ClientSession>,
    conflict: AtomicBool,
}

tokio::task_local! {
    static TX: Arc<Tx>;
}

/// in_tx reports whether this task runs inside a multi-document transaction.
pub fn in_tx() -> bool {
    TX.try_with(|_| ()).is_ok()
}

pub(crate) fn current_tx() -> Option<Arc<Tx>> {
    TX.try_with(|t| t.clone()).ok()
}

/// with_session! runs a driver call inside the task's transaction (or the one given) when there is one, else on its own.
macro_rules! with_session {
    ($call:expr) => {
        with_session!(current_tx(), $call)
    };
    ($tx:expr, $call:expr) => {
        match $tx {
            Some(tx) => {
                let mut s = tx.session.lock().await;
                $call.session(&mut *s).await
            }
            None => $call.await,
        }
    };
}

pub(crate) use with_session;

/// Rows is a running find, read a document at a time: inside the transaction it was started in, or on its own.
pub(crate) enum Rows {
    Own(Box<mongodb::Cursor<RawDocumentBuf>>),
    Joined(Arc<Tx>, Box<mongodb::SessionCursor<RawDocumentBuf>>),
}

impl Rows {
    pub(crate) async fn start(f: mongodb::action::Find<'_, RawDocumentBuf>, tx: Option<Arc<Tx>>) -> DbResult<Rows> {
        let Some(tx) = tx else { return Ok(Rows::Own(Box::new(f.await.map_err(map_err)?))) };
        let cur = f.session(&mut *tx.session.lock().await).await.map_err(map_err)?;
        Ok(Rows::Joined(tx, Box::new(cur)))
    }

    pub(crate) async fn next(&mut self) -> DbResult<Option<RawDocumentBuf>> {
        match self {
            Rows::Own(cur) => cur.try_next().await,
            Rows::Joined(tx, cur) => cur.next(&mut *tx.session.lock().await).await.transpose(),
        }
        .map_err(map_err)
    }

    pub(crate) async fn all(mut self) -> DbResult<Vec<RawDocumentBuf>> {
        let mut out = Vec::new();
        while let Some(r) = self.next().await? {
            out.push(r);
        }
        Ok(out)
    }
}

fn jitter_ms() -> u64 {
    5 + (getrandom::u32().expect("the system has random numbers") % 25) as u64
}

/// The client: one MongoDB client (its connection pool) for every database.
pub struct Client {
    pub inner: mongodb::Client,
    default_db: String,
}

impl Client {
    pub fn new(inner: mongodb::Client, default_db: &str) -> Arc<Client> {
        Arc::new(Client { inner, default_db: default_db.to_string() })
    }

    pub fn database(self: &Arc<Self>, name: &str) -> Database {
        let name = if name.is_empty() { self.default_db.as_str() } else { name };
        Database { client: self.clone(), name: Arc::from(name), inner: self.inner.database(name) }
    }

    pub async fn ping(&self) -> DbResult<()> {
        self.inner.database("admin").run_command(bson::doc! {"ping": 1}).await.map_err(map_err)?;
        Ok(())
    }

    /// with_transaction runs f inside a transaction and commits its writes atomically, running the whole of f again
    /// (up to 12 times) when another writer got there first. An error from f itself ends it without writing anything.
    /// Inside a transaction already, f joins it: MongoDB has no nested transactions, and the outer one commits all.
    pub async fn with_transaction<T, E, F, Fut>(&self, mut f: F) -> Result<T, E>
    where
        F: FnMut() -> Fut,
        Fut: Future<Output = Result<T, E>>,
        E: From<DbError>,
    {
        if in_tx() {
            return f().await;
        }
        const MAX_ATTEMPTS: usize = 12;
        let mut last = DbError::TxConflict;
        for attempt in 0..MAX_ATTEMPTS {
            let mut s = self.inner.start_session().await.map_err(map_err)?;
            s.start_transaction().await.map_err(map_err)?;
            let tx = Arc::new(Tx { session: tokio::sync::Mutex::new(s), conflict: AtomicBool::new(false) });
            let out = TX.scope(tx.clone(), f()).await;
            let conflict = tx.conflict.load(Ordering::Relaxed);
            let mut s = tx.session.lock().await;
            match out {
                Err(e) => {
                    let _ = s.abort_transaction().await;
                    if !conflict || attempt + 1 == MAX_ATTEMPTS {
                        return Err(e);
                    }
                }
                Ok(v) => {
                    let mut unknown = 0;
                    loop {
                        match s.commit_transaction().await {
                            Ok(()) => return Ok(v),
                            // The commit's answer was lost (a network blip): committing again is safe.
                            Err(e) if e.contains_label(UNKNOWN_TRANSACTION_COMMIT_RESULT) && unknown < 5 => unknown += 1,
                            Err(e) if e.contains_label(TRANSIENT_TRANSACTION_ERROR) => {
                                last = map_err(e);
                                break;
                            }
                            Err(e) => return Err(map_err(e).into()),
                        }
                    }
                }
            }
            drop(s);
            tokio::time::sleep(Duration::from_millis(jitter_ms())).await;
        }
        Err(last.into())
    }
}

/// A database.
#[derive(Clone)]
pub struct Database {
    client: Arc<Client>,
    name: Arc<str>,
    inner: mongodb::Database,
}

impl Database {
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn collection(&self, name: &str) -> Collection {
        Collection {
            client: self.client.clone(),
            db_name: self.name.clone(),
            docs: self.inner.collection::<Document>(name),
            raw: self.inner.collection::<RawDocumentBuf>(name),
        }
    }
    pub async fn list_collection_names(&self) -> DbResult<Vec<String>> {
        self.inner.list_collection_names().await.map_err(map_err)
    }
}

/// A collection inside a database: docs reads and writes documents, raw reads them as their stored bytes.
#[derive(Clone)]
pub struct Collection {
    #[allow(dead_code)]
    client: Arc<Client>,
    db_name: Arc<str>,
    docs: mongodb::Collection<Document>,
    raw: mongodb::Collection<RawDocumentBuf>,
}

/// Options of a find: sort, projection, skip and limit (0: none).
#[derive(Debug, Clone, Default)]
pub struct FindOpts {
    pub sort: Option<Document>,
    pub projection: Option<Document>,
    pub skip: i64,
    pub limit: i64,
}

impl FindOpts {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn sort(mut self, s: Document) -> Self {
        self.sort = Some(s);
        self
    }
    pub fn projection(mut self, p: Document) -> Self {
        self.projection = Some(p);
        self
    }
    pub fn skip(mut self, n: i64) -> Self {
        self.skip = n;
        self
    }
    pub fn limit(mut self, n: i64) -> Self {
        self.limit = n;
        self
    }
}

/// Options of an update.
#[derive(Debug, Clone, Default)]
pub struct UpdateOpts {
    pub upsert: bool,
    pub array_filters: Vec<Document>,
}

impl UpdateOpts {
    pub fn upsert() -> Self {
        UpdateOpts { upsert: true, array_filters: Vec::new() }
    }
}

/// Options of find_one_and_update.
#[derive(Debug, Clone, Default)]
pub struct FindAndModify {
    pub sort: Option<Document>,
    pub projection: Option<Document>,
    pub upsert: bool,
    /// return the document as it is after the update (MongoDB's ReturnDocument.After)
    pub return_after: bool,
}

#[derive(Debug, Clone, Default)]
pub struct UpdateResult {
    pub matched: i64,
    pub modified: i64,
    pub upserted: i64,
    pub upserted_id: Option<Bson>,
}

#[derive(Debug, Clone)]
pub enum WriteModel {
    UpdateOne { filter: Document, update: Update, upsert: bool, array_filters: Vec<Document> },
}

#[derive(Debug, Clone, Default)]
pub struct BulkWriteResult {
    pub matched: i64,
    pub modified: i64,
    pub upserted: i64,
    pub upserted_ids: FxHashMap<i64, Bson>,
}

/// A document a find returned: its stored bytes and/or the decoded document.
pub struct Found {
    pub raw: Option<bytes::Bytes>,
    pub doc: Option<Document>,
}

impl Found {
    fn of(r: RawDocumentBuf) -> Found {
        Found { raw: Some(bytes::Bytes::from(r.into_bytes())), doc: None }
    }
    pub fn into_doc(self) -> DbResult<Document> {
        match (self.doc, self.raw) {
            (Some(d), _) => Ok(d),
            (None, Some(r)) => bson::deserialize_from_slice(&r).map_err(DbError::db),
            _ => Ok(Document::new()),
        }
    }
    pub fn decode<T: DeserializeOwned>(&self) -> DbResult<T> {
        mode::with_bson(|| match (&self.raw, &self.doc) {
            (Some(r), _) => bson::deserialize_from_slice(r).map_err(DbError::db),
            (None, Some(d)) => bson::deserialize_from_document(d.clone()).map_err(DbError::db),
            _ => bson::deserialize_from_document(Document::new()).map_err(DbError::db),
        })
    }
}

/// with_id gives a document without an _id the app's kind of ID, a UUID string, first in the document.
fn with_id(doc: Document) -> (Document, Bson) {
    match doc.get("_id") {
        Some(id) if !matches!(id, Bson::Null) => {
            let id = id.clone();
            (doc, id)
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
            (out, id)
        }
    }
}

impl Collection {
    pub fn db_name(&self) -> &str {
        &self.db_name
    }

    /// find_found reads the matching documents as their stored bytes, in the task's transaction when there is one.
    pub(crate) async fn find_found(&self, filter: &Document, opts: &FindOpts) -> DbResult<Vec<Found>> {
        let mut f = self.raw.find(filter.clone());
        if let Some(s) = opts.sort.as_ref().filter(|s| !s.is_empty()) {
            f = f.sort(s.clone());
        }
        if let Some(p) = opts.projection.as_ref().filter(|p| !p.is_empty()) {
            f = f.projection(p.clone());
        }
        if opts.skip > 0 {
            f = f.skip(opts.skip as u64);
        }
        if opts.limit > 0 {
            f = f.limit(opts.limit);
        }
        Ok(Rows::start(f, current_tx()).await?.all().await?.into_iter().map(Found::of).collect())
    }

    /// find returns every document matching the filter.
    pub async fn find(&self, filter: Document, opts: FindOpts) -> DbResult<Vec<Document>> {
        self.find_found(&filter, &opts).await?.into_iter().map(Found::into_doc).collect()
    }

    /// find_as decodes every matching document into T.
    pub async fn find_as<T: DeserializeOwned>(&self, filter: Document, opts: FindOpts) -> DbResult<Vec<T>> {
        self.find_found(&filter, &opts).await?.iter().map(Found::decode).collect()
    }

    pub async fn find_one(&self, filter: Document, opts: FindOpts) -> DbResult<Option<Document>> {
        let opts = FindOpts { limit: 1, ..opts };
        match self.find_found(&filter, &opts).await?.into_iter().next() {
            Some(f) => Ok(Some(f.into_doc()?)),
            None => Ok(None),
        }
    }

    pub async fn find_one_as<T: DeserializeOwned>(&self, filter: Document, opts: FindOpts) -> DbResult<Option<T>> {
        let opts = FindOpts { limit: 1, ..opts };
        match self.find_found(&filter, &opts).await?.first() {
            Some(f) => Ok(Some(f.decode()?)),
            None => Ok(None),
        }
    }

    pub async fn count(&self, filter: Document) -> DbResult<i64> {
        self.count_limit(filter, 0).await
    }

    /// count_limit counts the matching documents, up to limit (0: all).
    pub async fn count_limit(&self, filter: Document, limit: i64) -> DbResult<i64> {
        let mut c = self.docs.count_documents(filter);
        if limit > 0 {
            c = c.limit(limit as u64);
        }
        let n = with_session!(c).map_err(map_err)?;
        Ok(n as i64)
    }

    /// scan_each streams every matching document of the collection to f, a batch at a time, without keeping them: for work
    /// that reads a whole collection (backups) or goes across companies (reminders). It stops at the first error f gives.
    pub async fn scan_each<F>(&self, filter: Document, mut f: F) -> DbResult<i64>
    where
        F: FnMut(Document) -> DbResult<()>,
    {
        let mut cur = self.docs.find(filter).batch_size(500).await.map_err(map_err)?;
        let mut cnt = 0i64;
        while let Some(doc) = cur.try_next().await.map_err(map_err)? {
            f(doc)?;
            cnt += 1;
        }
        Ok(cnt)
    }

    /// distinct is the different values a field holds among the matching documents (an array's each element).
    pub async fn distinct(&self, field: &str, filter: Document) -> DbResult<Vec<Bson>> {
        let vals = with_session!(self.docs.distinct(field, filter)).map_err(map_err)?;
        Ok(vals.into_iter().filter(|v| !matches!(v, Bson::Null)).collect())
    }

    /// aggregate runs a pipeline on the server.
    pub async fn aggregate(&self, stages: Vec<Document>) -> DbResult<Vec<Document>> {
        let agg = self.docs.aggregate(stages).allow_disk_use(true);
        match current_tx() {
            Some(tx) => {
                let mut s = tx.session.lock().await;
                let mut cur = agg.session(&mut *s).await.map_err(map_err)?;
                let mut out = Vec::new();
                while let Some(d) = cur.next(&mut s).await {
                    out.push(d.map_err(map_err)?);
                }
                Ok(out)
            }
            None => agg.await.map_err(map_err)?.try_collect().await.map_err(map_err),
        }
    }

    pub async fn insert_one(&self, doc: Document) -> DbResult<Bson> {
        let (doc, id) = with_id(doc);
        with_session!(self.docs.insert_one(&doc)).map_err(map_err)?;
        Ok(id)
    }

    /// append_many writes new documents of an append-only log at once, unordered: for logs written on every request,
    /// whose documents get a fresh ID and never change. Not inside a transaction: a log entry is written whatever the
    /// request's changes did.
    pub async fn append_many(&self, docs: Vec<Document>) -> DbResult<()> {
        if docs.is_empty() {
            return Ok(());
        }
        let docs: Vec<Document> = docs.into_iter().map(|d| with_id(d).0).collect();
        self.docs.insert_many(&docs).ordered(false).await.map_err(map_err)?;
        Ok(())
    }

    /// insert_many inserts documents; ordered stops at the first duplicate, unordered tries them all.
    pub async fn insert_many(&self, docs: Vec<Document>, ordered: bool) -> DbResult<Vec<Bson>> {
        if docs.is_empty() {
            return Ok(Vec::new());
        }
        let (docs, ids): (Vec<Document>, Vec<Bson>) = docs.into_iter().map(with_id).unzip();
        with_session!(self.docs.insert_many(&docs).ordered(ordered)).map_err(map_err)?;
        Ok(ids)
    }

    pub async fn update_one(&self, filter: Document, update: impl Into<Update>) -> DbResult<UpdateResult> {
        self.update_matching(filter, update.into(), false, false, &[]).await
    }

    pub async fn update_one_opts(&self, filter: Document, update: impl Into<Update>, o: UpdateOpts) -> DbResult<UpdateResult> {
        self.update_matching(filter, update.into(), o.upsert, false, &o.array_filters).await
    }

    pub async fn update_many(&self, filter: Document, update: impl Into<Update>) -> DbResult<UpdateResult> {
        self.update_matching(filter, update.into(), false, true, &[]).await
    }

    pub async fn upsert_one(&self, filter: Document, update: impl Into<Update>) -> DbResult<UpdateResult> {
        self.update_matching(filter, update.into(), true, false, &[]).await
    }

    async fn update_matching(&self, filter: Document, update: Update, upsert: bool, multi: bool, af: &[Document]) -> DbResult<UpdateResult> {
        let update = if upsert { update.for_upsert(&filter) } else { update };
        let mods = update.into_mods();
        let mut act = if multi { self.docs.update_many(filter, mods) } else { self.docs.update_one(filter, mods) };
        if upsert {
            act = act.upsert(true);
        }
        if !af.is_empty() {
            act = act.array_filters(af.to_vec());
        }
        let r = with_session!(act).map_err(map_err)?;
        Ok(UpdateResult {
            matched: r.matched_count as i64,
            modified: r.modified_count as i64,
            upserted: i64::from(r.upserted_id.is_some()),
            upserted_id: r.upserted_id,
        })
    }

    pub async fn replace_one(&self, filter: Document, replacement: Document, upsert: bool) -> DbResult<UpdateResult> {
        let replacement = if upsert && !filter.contains_key("_id") { with_id(replacement).0 } else { replacement };
        let mut act = self.docs.replace_one(filter, &replacement);
        if upsert {
            act = act.upsert(true);
        }
        let r = with_session!(act).map_err(map_err)?;
        Ok(UpdateResult {
            matched: r.matched_count as i64,
            modified: r.modified_count as i64,
            upserted: i64::from(r.upserted_id.is_some()),
            upserted_id: r.upserted_id,
        })
    }

    pub async fn delete_one(&self, filter: Document) -> DbResult<i64> {
        let r = with_session!(self.docs.delete_one(filter)).map_err(map_err)?;
        Ok(r.deleted_count as i64)
    }

    pub async fn delete_many(&self, filter: Document) -> DbResult<i64> {
        let r = with_session!(self.docs.delete_many(filter)).map_err(map_err)?;
        Ok(r.deleted_count as i64)
    }

    pub async fn find_one_and_delete(&self, filter: Document, sort: Option<Document>, projection: Option<Document>) -> DbResult<Option<Document>> {
        let mut act = self.docs.find_one_and_delete(filter);
        if let Some(s) = sort.filter(|s| !s.is_empty()) {
            act = act.sort(s);
        }
        if let Some(p) = projection.filter(|p| !p.is_empty()) {
            act = act.projection(p);
        }
        with_session!(act).map_err(map_err)
    }

    pub async fn find_one_and_update(&self, filter: Document, update: impl Into<Update>, o: FindAndModify) -> DbResult<Option<Document>> {
        let update: Update = update.into();
        let update = if o.upsert { update.for_upsert(&filter) } else { update };
        let mut act = self.docs.find_one_and_update(filter, update.into_mods());
        if let Some(s) = o.sort.filter(|s| !s.is_empty()) {
            act = act.sort(s);
        }
        if let Some(p) = o.projection.filter(|p| !p.is_empty()) {
            act = act.projection(p);
        }
        if o.upsert {
            act = act.upsert(true);
        }
        if o.return_after {
            act = act.return_document(ReturnDocument::After);
        }
        with_session!(act).map_err(map_err)
    }

    /// bulk_write runs updates one by one in order (stopping at the first duplicate), or unordered 16 at a time.
    pub async fn bulk_write(&self, models: Vec<WriteModel>, ordered: bool) -> DbResult<BulkWriteResult> {
        let mut res = BulkWriteResult::default();
        let mut errs: Vec<(usize, String)> = Vec::new();
        let add = |res: &mut BulkWriteResult, i: usize, r: UpdateResult| {
            res.matched += r.matched;
            res.modified += r.modified;
            res.upserted += r.upserted;
            if let Some(id) = r.upserted_id {
                res.upserted_ids.insert(i as i64, id);
            }
        };
        if ordered || in_tx() {
            for (i, m) in models.into_iter().enumerate() {
                let WriteModel::UpdateOne { filter, update, upsert, array_filters } = m;
                match self.update_matching(filter, update, upsert, false, &array_filters).await {
                    Ok(r) => add(&mut res, i, r),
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
            let mut results: Vec<(usize, DbResult<UpdateResult>)> = stream::iter(models.into_iter().enumerate())
                .map(|(i, m)| async move {
                    let WriteModel::UpdateOne { filter, update, upsert, array_filters } = m;
                    (i, self.update_matching(filter, update, upsert, false, &array_filters).await)
                })
                .buffer_unordered(16)
                .collect()
                .await;
            results.sort_by_key(|(i, _)| *i);
            for (i, r) in results {
                match r {
                    Ok(r) => add(&mut res, i, r),
                    Err(DbError::Duplicate(name)) => errs.push((i, name)),
                    Err(e) => return Err(e),
                }
            }
        }
        if !errs.is_empty() {
            return Err(DbError::BulkDuplicate(errs));
        }
        Ok(res)
    }

    pub fn indexes(&self) -> IndexView {
        IndexView { col: self.clone() }
    }

    pub async fn drop(&self) -> DbResult<()> {
        self.docs.drop().await.map_err(map_err)
    }
}

/// IndexView manages a collection's indexes.
pub struct IndexView {
    col: Collection,
}

/// is_conflict reports an index that exists under the name with other keys or options (codes 85 and 86).
fn is_conflict(e: &mongodb::error::Error) -> bool {
    matches!(e.kind.as_ref(), ErrorKind::Command(ce) if ce.code == 85 || ce.code == 86)
}

impl IndexView {
    pub async fn create_one(&self, m: IndexModel) -> DbResult<String> {
        Ok(self.create_many(vec![m]).await?.into_iter().next().unwrap_or_default())
    }

    /// create_many builds the indexes; one that exists with other keys or options under its name (an earlier
    /// version's) is dropped and built again as declared now.
    pub async fn create_many(&self, models: Vec<IndexModel>) -> DbResult<Vec<String>> {
        let mut names = Vec::with_capacity(models.len());
        for m in models {
            let name = m.index_name();
            match self.col.docs.create_index(m.to_mongo()).await {
                Ok(_) => {}
                Err(e) if is_conflict(&e) => {
                    let _ = self.col.docs.drop_index(&name).await;
                    self.col.docs.create_index(m.to_mongo()).await.map_err(map_err)?;
                }
                Err(e) => return Err(map_err(e)),
            }
            names.push(name);
        }
        Ok(names)
    }

    /// drop_one drops an index; one that is not there is already gone.
    pub async fn drop_one(&self, name: &str) -> DbResult<()> {
        match self.col.docs.drop_index(name).await {
            Ok(()) => Ok(()),
            Err(e) if matches!(e.kind.as_ref(), ErrorKind::Command(ce) if ce.code == 27 || ce.code == 26) => Ok(()),
            Err(e) => Err(map_err(e)),
        }
    }

    /// list_names lists the collection's indexes (none for a collection that does not exist yet).
    pub async fn list_names(&self) -> DbResult<Vec<String>> {
        match self.col.docs.list_index_names().await {
            Ok(v) => Ok(v),
            Err(e) if matches!(e.kind.as_ref(), ErrorKind::Command(ce) if ce.code == 26) => Ok(Vec::new()),
            Err(e) => Err(map_err(e)),
        }
    }
}
