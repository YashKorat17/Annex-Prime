//! docdb: AnnexOne's documents in ScyllaDB, answering the calls the app made of MongoDB — find, find_one, count,
//! distinct, aggregate, insert, update, replace, delete, find_one_and_update, bulk writes, indexes and transactions —
//! with the same filters, updates and pipelines, the same results and the same errors (no document, duplicate key
//! 11000). Its tables and the bytes in them never change shape, so data written by any version reads back.
//!
//! Storage. Each database is a keyspace and each collection three tables:
//!
//!   - d_<name>: one row a document, by its _id (k, an order-keeping encoding of the _id, see keys.rs): the document
//!     itself as BSON (doc), a version that grows with every write (v), and the transaction holding it, if one is (lk).
//!   - x_<name>: the index entries. An index is a sorted list of keys; the entries of one index for one value of its
//!     first field (most often the company, tid) are one partition (i, p), sorted by the rest of the key (c), so a list
//!     of a company's records newest first, or its records of one customer, is one read of one partition, in order.
//!     Every collection also gets an index of its company (_tid).
//!   - u_<name>: one row a value a unique index holds, claimed with a lightweight transaction (IF NOT EXISTS), so two
//!     documents never take one code, email or QR code.
//!
//! Writes. A document changes by compare-and-set on its version (IF v = ?), so concurrent writes are applied one after
//! another. Index entries for the new version are written before the document and the stale ones removed after, so a
//! query never misses a document; a query also checks each document it reads against its filter. Multi-document
//! transactions (with_transaction) lock their documents, write a commit record and then apply it; one cut off
//! part-way is finished or undone by whoever meets its locks next, or at start (tx.rs).

pub mod eval;
mod exec;
pub mod filter;
pub mod index;
pub mod keys;
pub mod mode;
mod schema;
mod tx;
pub mod update;
pub mod value;

use std::fmt;
use std::sync::Arc;

use bson::{Bson, Document};
use dashmap::DashMap;
use rustc_hash::{FxBuildHasher, FxHashMap};
use scylla::client::session::Session;
use scylla::statement::prepared::PreparedStatement;
use serde::de::DeserializeOwned;

pub use index::IndexModel;
pub use tx::in_tx;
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
            DbError::NoDocuments => f.write_str("docdb: no documents in result"),
            DbError::Duplicate(i) => write!(f, "duplicate key error index: {i}"),
            DbError::BulkDuplicate(v) => match v.first() {
                Some((_, i)) => write!(f, "duplicate key error index: {i}"),
                None => f.write_str("docdb: bulk write exception"),
            },
            DbError::TxConflict => f.write_str("docdb: concurrent transaction conflict"),
            DbError::Msg(m) => write!(f, "docdb: {m}"),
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

/// The client: one ScyllaDB session for every keyspace, its schema and its prepared statements.
pub struct Client {
    pub session: Arc<Session>,
    schema: schema::SchemaManager,
    default_ks: String,
    stmts: DashMap<String, PreparedStatement, FxBuildHasher>,
}

impl Client {
    /// from_session makes a client over a connected session, ensures the keyspaces exist and finishes any
    /// transaction an earlier run left committed but unapplied.
    pub async fn from_session(session: Arc<Session>, rf: i32, default_ks: &str, keyspaces: &[&str]) -> DbResult<Arc<Client>> {
        let c = Arc::new(Client {
            session,
            schema: schema::SchemaManager::new(rf),
            default_ks: default_ks.to_string(),
            stmts: DashMap::with_hasher_and_shard_amount(FxBuildHasher, 64),
        });
        for ks in keyspaces.iter().filter(|k| !k.is_empty()) {
            c.ensure_keyspace(ks).await?;
            c.recover_pending_txs(ks).await;
        }
        Ok(c)
    }

    pub fn database(self: &Arc<Self>, name: &str) -> Database {
        Database { client: self.clone(), name: Arc::from(name) }
    }

    /// prep prepares a statement once and keeps it.
    pub(crate) async fn prep(&self, cql: &str) -> DbResult<PreparedStatement> {
        if let Some(s) = self.stmts.get(cql) {
            return Ok(s.clone());
        }
        let stmt = self.session.prepare(cql).await.map_err(DbError::db)?;
        self.stmts.insert(cql.to_string(), stmt.clone());
        Ok(stmt)
    }

    pub async fn ping(&self) -> DbResult<()> {
        self.session.query_unpaged("SELECT now() FROM system.local", &[]).await.map_err(DbError::db)?;
        Ok(())
    }
}

/// A database: one keyspace.
#[derive(Clone)]
pub struct Database {
    client: Arc<Client>,
    name: Arc<str>,
}

impl Database {
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn collection(&self, name: &str) -> Collection {
        Collection { client: self.client.clone(), ks: self.name.clone(), name: Arc::from(name) }
    }
    pub async fn list_collection_names(&self) -> DbResult<Vec<String>> {
        self.client.list_collections(&self.name).await
    }
}

/// A collection inside a keyspace.
#[derive(Clone)]
pub struct Collection {
    client: Arc<Client>,
    ks: Arc<str>,
    name: Arc<str>,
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

/// A document a find returned: its stored bytes (when no projection changed it) and/or the decoded document.
pub struct Found {
    pub raw: Option<bytes::Bytes>,
    pub doc: Option<Document>,
}

impl Found {
    pub fn into_doc(self) -> DbResult<Document> {
        match (self.doc, self.raw) {
            (Some(d), _) => Ok(d),
            (None, Some(r)) => bson::from_slice(&r).map_err(DbError::db),
            _ => Ok(Document::new()),
        }
    }
    pub fn decode<T: DeserializeOwned>(&self) -> DbResult<T> {
        mode::with_bson(|| match (&self.raw, &self.doc) {
            (Some(r), _) => bson::from_slice(r).map_err(DbError::db),
            (None, Some(d)) => bson::from_document(d.clone()).map_err(DbError::db),
            _ => bson::from_document(Document::new()).map_err(DbError::db),
        })
    }
}

impl Collection {
    pub fn ks(&self) -> &str {
        &self.ks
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

    pub async fn insert_one(&self, doc: Document) -> DbResult<Bson> {
        self.insert_doc(doc).await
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

    pub async fn delete_one(&self, filter: Document) -> DbResult<i64> {
        self.delete_matching(filter, false).await
    }

    pub async fn delete_many(&self, filter: Document) -> DbResult<i64> {
        self.delete_matching(filter, true).await
    }

    pub fn indexes(&self) -> IndexView {
        IndexView { col: self.clone() }
    }

    pub async fn drop(&self) -> DbResult<()> {
        self.client.drop_collection(&self.ks, &self.name).await
    }
}

/// IndexView manages a collection's indexes and backfills existing rows when new indexes are added.
pub struct IndexView {
    col: Collection,
}

impl IndexView {
    pub async fn create_one(&self, m: IndexModel) -> DbResult<String> {
        Ok(self.create_many(vec![m]).await?.into_iter().next().unwrap_or_default())
    }
    pub async fn create_many(&self, models: Vec<IndexModel>) -> DbResult<Vec<String>> {
        self.col.create_indexes(models).await
    }
    pub async fn drop_one(&self, name: &str) -> DbResult<()> {
        self.col.drop_index(name).await
    }
    pub async fn list_names(&self) -> DbResult<Vec<String>> {
        let ci = self.col.client.col_info(&self.col.ks, &self.col.name).await?;
        Ok(ci.defs.iter().map(|d| d.name.clone()).collect())
    }
}
