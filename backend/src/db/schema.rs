//! Keyspaces and tables. Each database is a keyspace with z_tx (transactions' commit records) and z_meta (the
//! collections and their index lists); each collection is three tables, d_<name> (documents), x_<name> (index
//! entries) and u_<name> (unique claims). The index list of a collection is read from z_meta once and kept.

use std::sync::{Arc, LazyLock};

use parking_lot::RwLock;
use regex::Regex;
use rustc_hash::FxHashMap;

use super::index::{decode_stored_indexes, encode_stored_indexes, IndexDef};
use super::{Client, DbError};

static VALID_IDENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_]{1,44}$").unwrap());

/// The CQL of one collection, built once so every call reuses prepared statements.
#[derive(Debug)]
pub struct ColTables {
    pub d: String,
    pub x: String,
    pub q_get_doc: String,
    pub q_batch_get_doc: String,
    pub q_scan_docs: String,
    pub q_scan_kd: String,
    pub q_insert_doc: String,
    pub q_insert_doc_ttl: String,
    pub q_put_doc: String,
    pub q_put_doc_ttl: String,
    pub q_update_doc: String,
    pub q_update_doc_ttl: String,
    pub q_delete_doc: String,
    pub q_lock_insert_doc: String,
    pub q_lock_update_doc: String,
    pub q_unlock_del_doc: String,
    pub q_unlock_upd_doc: String,
    pub q_commit_del_doc: String,
    pub q_commit_upd_doc: String,
    pub q_commit_upd_doc_ttl: String,
    pub q_write_x: String,
    pub q_write_x_ttl: String,
    pub q_delete_x: String,
    pub q_claim_u: String,
    pub q_claim_u_ttl: String,
    pub q_release_u: String,
    pub q_count_tid: String,
}

impl ColTables {
    pub fn new(ks: &str, col: &str) -> ColTables {
        let (d, x, u) = (format!("{ks}.d_{col}"), format!("{ks}.x_{col}"), format!("{ks}.u_{col}"));
        ColTables {
            q_get_doc: format!("SELECT doc, v, lk FROM {d} WHERE k = ?"),
            q_batch_get_doc: format!("SELECT k, doc, v FROM {d} WHERE k IN ?"),
            q_scan_docs: format!("SELECT k, doc, v FROM {d}"),
            q_scan_kd: format!("SELECT k, doc FROM {d}"),
            q_insert_doc: format!("INSERT INTO {d} (k, doc, v, lk) VALUES (?, ?, ?, ?) IF NOT EXISTS"),
            q_insert_doc_ttl: format!("INSERT INTO {d} (k, doc, v, lk) VALUES (?, ?, ?, ?) IF NOT EXISTS USING TTL ?"),
            // Append-only logs write a fresh ID once and never change it, so they skip the compare-and-set.
            q_put_doc: format!("INSERT INTO {d} (k, doc, v, lk) VALUES (?, ?, ?, ?)"),
            q_put_doc_ttl: format!("INSERT INTO {d} (k, doc, v, lk) VALUES (?, ?, ?, ?) USING TTL ?"),
            q_update_doc: format!("UPDATE {d} SET doc = ?, v = ?, lk = '' WHERE k = ? IF v = ? AND lk = ''"),
            q_update_doc_ttl: format!("UPDATE {d} USING TTL ? SET doc = ?, v = ?, lk = '' WHERE k = ? IF v = ? AND lk = ''"),
            q_delete_doc: format!("DELETE FROM {d} WHERE k = ? IF v = ? AND lk = ''"),
            q_lock_insert_doc: format!("INSERT INTO {d} (k, doc, v, lk) VALUES (?, ?, 0, ?) IF NOT EXISTS"),
            q_lock_update_doc: format!("UPDATE {d} SET lk = ? WHERE k = ? IF v = ? AND lk = ''"),
            q_unlock_del_doc: format!("DELETE FROM {d} WHERE k = ? IF lk = ?"),
            q_unlock_upd_doc: format!("UPDATE {d} SET lk = '' WHERE k = ? IF lk = ?"),
            q_commit_del_doc: format!("DELETE FROM {d} WHERE k = ? IF lk = ?"),
            q_commit_upd_doc: format!("UPDATE {d} SET doc = ?, v = ?, lk = '' WHERE k = ? IF lk = ?"),
            q_commit_upd_doc_ttl: format!("UPDATE {d} USING TTL ? SET doc = ?, v = ?, lk = '' WHERE k = ? IF lk = ?"),
            q_write_x: format!("INSERT INTO {x} (i, p, c, id) VALUES (?, ?, ?, ?)"),
            q_write_x_ttl: format!("INSERT INTO {x} (i, p, c, id) VALUES (?, ?, ?, ?) USING TTL ?"),
            q_delete_x: format!("DELETE FROM {x} WHERE i = ? AND p = ? AND c = ? AND id = ?"),
            q_claim_u: format!("INSERT INTO {u} (i, k, id) VALUES (?, ?, ?) IF NOT EXISTS"),
            q_claim_u_ttl: format!("INSERT INTO {u} (i, k, id) VALUES (?, ?, ?) IF NOT EXISTS USING TTL ?"),
            q_release_u: format!("DELETE FROM {u} WHERE i = ? AND k = ? IF id = ?"),
            q_count_tid: format!("SELECT COUNT(*) FROM {x} WHERE i = ? AND p = ?"),
            d,
            x,
        }
    }

    /// range_cql is the index read for a plan: the partition, optional clustering bounds, order and limit.
    pub fn range_cql(&self, cols: &str, lo: bool, hi: bool, reverse: bool, limit: bool) -> String {
        let mut s = format!("SELECT {cols} FROM {} WHERE i = ? AND p = ?", self.x);
        if lo {
            s.push_str(" AND c >= ?");
        }
        if hi {
            s.push_str(" AND c < ?");
        }
        if reverse {
            s.push_str(" ORDER BY c DESC");
        }
        if limit {
            s.push_str(" LIMIT ?");
        }
        s
    }
}

/// What a call needs of a collection: its tables, its indexes and whether any of them expires documents.
#[derive(Debug)]
pub struct ColInfo {
    pub ks: String,
    pub col: String,
    pub t: ColTables,
    pub defs: Vec<Arc<IndexDef>>,
    pub has_ttl: bool,
}

pub struct SchemaManager {
    pub rf: i32,
    keyspaces: RwLock<FxHashMap<String, bool>>,
    collections: RwLock<FxHashMap<String, Arc<ColInfo>>>,
    ddl: tokio::sync::Mutex<()>,
}

impl SchemaManager {
    pub fn new(rf: i32) -> SchemaManager {
        SchemaManager {
            rf: rf.max(1),
            keyspaces: RwLock::new(FxHashMap::default()),
            collections: RwLock::new(FxHashMap::default()),
            ddl: tokio::sync::Mutex::new(()),
        }
    }
}

pub fn check_ident(name: &str) -> Result<(), DbError> {
    if !VALID_IDENT.is_match(name) {
        return Err(DbError::msg(format!("invalid identifier {name:?}")));
    }
    Ok(())
}

fn defs_have_ttl(defs: &[Arc<IndexDef>]) -> bool {
    defs.iter().any(|d| d.expire_after > 0)
}

impl Client {
    pub async fn ensure_keyspace(&self, ks: &str) -> Result<(), DbError> {
        check_ident(ks)?;
        if self.schema.keyspaces.read().contains_key(ks) {
            return Ok(());
        }
        let _g = self.schema.ddl.lock().await;
        if self.schema.keyspaces.read().contains_key(ks) {
            return Ok(());
        }
        let rf = self.schema.rf;
        self.ddl(&format!(
            "CREATE KEYSPACE IF NOT EXISTS {ks} WITH replication = {{'class': 'NetworkTopologyStrategy', 'replication_factor': {rf}}}"
        ))
        .await?;
        self.ddl(&format!("CREATE TABLE IF NOT EXISTS {ks}.z_tx (id text PRIMARY KEY, state text, ops blob, exp timestamp)")).await?;
        self.ddl(&format!("CREATE TABLE IF NOT EXISTS {ks}.z_meta (k text PRIMARY KEY, v blob)")).await?;
        self.schema.keyspaces.write().insert(ks.to_string(), true);
        Ok(())
    }

    async fn ddl(&self, cql: &str) -> Result<(), DbError> {
        self.session.query_unpaged(cql, &[]).await.map_err(DbError::db)?;
        Ok(())
    }

    /// col_info returns the collection's tables and indexes, creating its tables the first time.
    pub async fn col_info(&self, ks: &str, col: &str) -> Result<Arc<ColInfo>, DbError> {
        let full = format!("{ks}.{col}");
        if let Some(ci) = self.schema.collections.read().get(&full) {
            return Ok(ci.clone());
        }
        check_ident(col)?;
        self.ensure_keyspace(ks).await?;
        let _g = self.schema.ddl.lock().await;
        if let Some(ci) = self.schema.collections.read().get(&full) {
            return Ok(ci.clone());
        }
        let t = ColTables::new(ks, col);
        let x = format!("{ks}.x_{col}");
        let u = format!("{ks}.u_{col}");
        self.ddl(&format!("CREATE TABLE IF NOT EXISTS {} (k blob PRIMARY KEY, doc blob, v bigint, lk text)", t.d)).await?;
        self.ddl(&format!("CREATE TABLE IF NOT EXISTS {x} (i text, p blob, c blob, id blob, PRIMARY KEY ((i, p), c, id))")).await?;
        self.ddl(&format!("CREATE TABLE IF NOT EXISTS {u} (i text, k blob, id blob, PRIMARY KEY ((i, k)))")).await?;
        // Register the collection in z_meta and load its index list.
        let _ = self
            .session
            .query_unpaged(format!("INSERT INTO {ks}.z_meta (k, v) VALUES (?, ?)"), (format!("col:{col}"), vec![1u8]))
            .await;
        let mut defs = Vec::new();
        if let Ok(res) = self.session.query_unpaged(format!("SELECT v FROM {ks}.z_meta WHERE k = ?"), (format!("idx:{col}"),)).await {
            if let Ok(rows) = res.into_rows_result() {
                if let Ok(Some((Some(raw),))) = rows.maybe_first_row::<(Option<Vec<u8>>,)>() {
                    if !raw.is_empty() {
                        defs = decode_stored_indexes(&raw);
                    }
                }
            }
        }
        let has_ttl = defs_have_ttl(&defs);
        let ci = Arc::new(ColInfo { ks: ks.to_string(), col: col.to_string(), t, defs, has_ttl });
        self.schema.collections.write().insert(full, ci.clone());
        Ok(ci)
    }

    /// save_indexes keeps a collection's new index list, in memory first so writes from now on maintain it.
    pub async fn save_indexes(&self, ks: &str, col: &str, defs: Vec<Arc<IndexDef>>) -> Result<(), DbError> {
        let full = format!("{ks}.{col}");
        let raw = encode_stored_indexes(&defs);
        let ci = Arc::new(ColInfo {
            ks: ks.to_string(),
            col: col.to_string(),
            t: ColTables::new(ks, col),
            has_ttl: defs_have_ttl(&defs),
            defs,
        });
        self.schema.collections.write().insert(full, ci);
        self.session
            .query_unpaged(format!("INSERT INTO {ks}.z_meta (k, v) VALUES (?, ?)"), (format!("idx:{col}"), raw))
            .await
            .map_err(DbError::db)?;
        Ok(())
    }

    pub async fn list_collections(&self, ks: &str) -> Result<Vec<String>, DbError> {
        self.ensure_keyspace(ks).await?;
        let mut names = Vec::new();
        let mut stmt = self.prep(&format!("SELECT k FROM {ks}.z_meta")).await?;
        stmt.set_page_size(1000);
        let pager = self.session.execute_iter(stmt, &[]).await.map_err(DbError::db)?;
        let mut stream = pager.rows_stream::<(String,)>().map_err(DbError::db)?;
        use futures::StreamExt;
        while let Some(row) = stream.next().await {
            let (k,) = row.map_err(DbError::db)?;
            if let Some(name) = k.strip_prefix("col:") {
                names.push(name.to_string());
            }
        }
        Ok(names)
    }

    pub async fn drop_collection(&self, ks: &str, col: &str) -> Result<(), DbError> {
        self.ensure_keyspace(ks).await?;
        check_ident(col)?;
        self.schema.collections.write().remove(&format!("{ks}.{col}"));
        for prefix in ["d_", "x_", "u_"] {
            self.ddl(&format!("DROP TABLE IF EXISTS {ks}.{prefix}{col}")).await?;
        }
        let _ = self
            .session
            .query_unpaged(format!("DELETE FROM {ks}.z_meta WHERE k IN (?, ?)"), (format!("col:{col}"), format!("idx:{col}")))
            .await;
        Ok(())
    }
}
