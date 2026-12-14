use std::future::Future;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use anyhow::{Context, Result};
use bytes::Bytes;
use chrono::{FixedOffset, Timelike, Utc};
use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use tokio::sync::mpsc;

use crate::config::Config;
use crate::models::metal_from_bson;

const INTEL_CODE: &str = "4";
const REDIS_POOL_SIZE: usize = 32;
const SEARCH_QUEUE_CAP: usize = 8192;
const LIVE_QUEUE_CAP: usize = 4096;

static RATE_LIMIT_SCRIPT: LazyLock<redis::Script> = LazyLock::new(|| {
    redis::Script::new(
        "local n = redis.call('INCR', KEYS[1])\n\
         if n == 1 then redis.call('EXPIRE', KEYS[1], ARGV[1]) end\n\
         return n",
    )
});

static RELEASE_SCRIPT: LazyLock<redis::Script> = LazyLock::new(|| {
    redis::Script::new(
        "if redis.call('GET', KEYS[1]) == ARGV[1] then return redis.call('DEL', KEYS[1]) end return 0",
    )
});

#[derive(Clone)]
pub struct RedisCache {
    pub enabled: bool,
    pub client: Option<redis::Client>,
    pool: Arc<Vec<ConnectionManager>>,
    rr: Arc<AtomicUsize>,
    pub database: String,
    index_tx: Option<mpsc::Sender<SearchEntry>>,
    live_tx: Option<mpsc::Sender<PublishJob>>,
}

pub enum SearchEntry {
    Delete(String),
    Upsert {
        key: String,
        tid: String,
        kind: String,
        code: String,
        qr: String,
        name: String,
        txt: String,
        stamp: i64,
    },
}

struct PublishJob {
    tid: String,
    payload: String,
    bump_lver: bool,
}

#[derive(Deserialize)]
struct CacheEnvelopeOwned {
    s: String,
    d: String,
    data: Box<RawValue>,
}

#[derive(Serialize)]
struct CacheEnvelopeRef<'a> {
    s: &'a str,
    d: &'a str,
    data: &'a RawValue,
}

impl RedisCache {
    pub async fn connect(cfg: &Config) -> Result<Self> {
        if !cfg.use_redis {
            return Ok(Self {
                enabled: false,
                client: None,
                pool: Arc::new(Vec::new()),
                rr: Arc::new(AtomicUsize::new(0)),
                database: cfg.database.clone(),
                index_tx: None,
                live_tx: None,
            });
        }
        let (host, port) = match cfg.redis_addr.rsplit_once(':') {
            Some((h, p)) => (h, p.parse::<u16>().unwrap_or(6379)),
            None => (cfg.redis_addr.as_str(), 6379),
        };
        let url = if cfg.redis_password.is_empty() {
            format!("redis://{host}:{port}/0")
        } else {
            format!("redis://:{}@{host}:{port}/0", urlencoding::encode(&cfg.redis_password))
        };
        let client = redis::Client::open(url).context("open redis client")?;
        let mut conns = Vec::with_capacity(REDIS_POOL_SIZE);
        for _ in 0..REDIS_POOL_SIZE {
            conns.push(ConnectionManager::new(client.clone()).await.context("connect redis manager")?);
        }
        let (index_tx, mut index_rx) = mpsc::channel::<SearchEntry>(SEARCH_QUEUE_CAP);
        let (live_tx, mut live_rx) = mpsc::channel::<PublishJob>(LIVE_QUEUE_CAP);

        let mut idx_conn = conns[0].clone();
        tokio::spawn(async move {
            let mut batch = Vec::with_capacity(64);
            while let Some(first) = index_rx.recv().await {
                batch.push(first);
                while batch.len() < 64 {
                    match index_rx.try_recv() {
                        Ok(item) => batch.push(item),
                        Err(_) => break,
                    }
                }
                flush_search_pipe(&mut idx_conn, &batch).await;
                batch.clear();
            }
        });

        let mut live_conn = conns[1 % conns.len()].clone();
        let db_live = cfg.database.clone();
        tokio::spawn(async move {
            let mut batch = Vec::with_capacity(64);
            while let Some(first) = live_rx.recv().await {
                batch.push(first);
                while batch.len() < 64 {
                    match live_rx.try_recv() {
                        Ok(item) => batch.push(item),
                        Err(_) => break,
                    }
                }
                let mut pipe = redis::pipe();
                for j in &batch {
                    let live_key = format!("annexprime:{db_live}:live:{}", j.tid);
                    if j.bump_lver {
                        let lver_key = format!("annexprime:{db_live}:lver:{}", j.tid);
                        pipe.cmd("INCR").arg(&lver_key).ignore()
                            .cmd("EXPIRE").arg(&lver_key).arg(30 * 24 * 3600i64).ignore();
                    }
                    pipe.cmd("PUBLISH").arg(live_key).arg(&j.payload).ignore();
                }
                let _: std::result::Result<(), _> = pipe.query_async(&mut live_conn).await;
                batch.clear();
            }
        });

        Ok(Self {
            enabled: true,
            client: Some(client),
            pool: Arc::new(conns),
            rr: Arc::new(AtomicUsize::new(0)),
            database: cfg.database.clone(),
            index_tx: Some(index_tx),
            live_tx: Some(live_tx),
        })
    }

    #[inline]
    pub fn conn(&self) -> Option<ConnectionManager> {
        self.pick()
    }

    #[inline]
    fn pick(&self) -> Option<ConnectionManager> {
        if self.pool.is_empty() {
            return None;
        }
        let idx = self.rr.fetch_add(1, Ordering::Relaxed) % self.pool.len();
        Some(self.pool[idx].clone())
    }

    pub async fn ping(&self) -> Result<()> {
        let Some(mut conn) = self.pick() else { return Ok(()) };
        let _: String = redis::cmd("PING").query_async(&mut conn).await?;
        Ok(())
    }

    pub async fn get_bytes(&self, key: &str) -> Result<Option<Vec<u8>>> {
        let Some(mut conn) = self.pick() else { return Ok(None) };
        Ok(conn.get(key).await?)
    }

    pub async fn set_bytes_ex(&self, key: &str, val: &[u8], ttl_secs: u64) -> Result<()> {
        let Some(mut conn) = self.pick() else { return Ok(()) };
        let _: () = conn.set_ex(key, val, ttl_secs).await?;
        Ok(())
    }

    pub async fn set_nx_ex(&self, key: &str, val: &str, ttl_secs: u64) -> Result<bool> {
        let Some(mut conn) = self.pick() else { return Ok(true) };
        let r: Option<String> = redis::cmd("SET")
            .arg(key)
            .arg(val)
            .arg("NX")
            .arg("EX")
            .arg(ttl_secs)
            .query_async(&mut conn)
            .await?;
        Ok(r.is_some())
    }

    pub async fn del(&self, key: &str) {
        if let Some(mut conn) = self.pick() {
            let _: std::result::Result<(), _> = conn.del(key).await;
        }
    }

    pub async fn del_many(&self, keys: &[String]) {
        if keys.is_empty() {
            return;
        }
        if let Some(mut conn) = self.pick() {
            let _: std::result::Result<(), _> = conn.del(keys).await;
        }
    }

    pub async fn set_str_ex(&self, key: &str, val: &str, ttl_secs: u64) -> Result<()> {
        let Some(mut conn) = self.pick() else { return Ok(()) };
        let _: () = conn.set_ex(key, val, ttl_secs).await?;
        Ok(())
    }

    pub async fn set_get_ex(&self, key: &str, val: &str, ttl_secs: u64) -> Result<Option<String>> {
        let Some(mut conn) = self.pick() else { return Ok(None) };
        let prev: Option<String> = redis::cmd("SET")
            .arg(key)
            .arg(val)
            .arg("EX")
            .arg(ttl_secs)
            .arg("GET")
            .query_async(&mut conn)
            .await?;
        Ok(prev)
    }

    pub async fn release_if_eq(&self, key: &str, expected: &str) {
        if let Some(mut conn) = self.pick() {
            let _: std::result::Result<i64, _> =
                RELEASE_SCRIPT.key(key).arg(expected).invoke_async(&mut conn).await;
        }
    }

    pub async fn exists(&self, key: &str) -> bool {
        let Some(mut conn) = self.pick() else { return false };
        conn.exists::<_, i64>(key).await.unwrap_or(0) > 0
    }

    pub async fn exists_many(&self, keys: &[String]) -> Vec<bool> {
        if keys.is_empty() {
            return Vec::new();
        }
        let Some(mut conn) = self.pick() else { return vec![false; keys.len()] };
        let mut pipe = redis::pipe();
        for k in keys {
            pipe.cmd("EXISTS").arg(k);
        }
        let vals: Vec<i64> = pipe.query_async(&mut conn).await.unwrap_or_else(|_| vec![0; keys.len()]);
        vals.into_iter().map(|v| v > 0).collect()
    }

    pub async fn publish_raw(&self, channel: &str, payload: &str) -> Result<i64> {
        let Some(mut conn) = self.pick() else {
            anyhow::bail!("redis unavailable");
        };
        Ok(conn.publish(channel, payload).await?)
    }

    pub async fn incr_rate_limit(&self, key: &str, window_secs: i64) -> Result<i64> {
        let Some(mut conn) = self.pick() else { return Ok(1) };
        Ok(RATE_LIMIT_SCRIPT.key(key).arg(window_secs).invoke_async(&mut conn).await?)
    }

    pub async fn ttl_secs(&self, key: &str) -> Result<i64> {
        let Some(mut conn) = self.pick() else { return Ok(-2) };
        Ok(redis::cmd("TTL").arg(key).query_async(&mut conn).await?)
    }

    pub async fn mget_bytes(&self, keys: &[String]) -> Vec<Option<Vec<u8>>> {
        if keys.is_empty() {
            return Vec::new();
        }
        let Some(mut conn) = self.pick() else { return vec![None; keys.len()] };
        conn.mget(keys).await.unwrap_or_else(|_| vec![None; keys.len()])
    }

    pub fn build_search_entry(&self, tid: &str, kind: &str, id: &str, doc: &bson::Document, stamp: i64) -> Option<SearchEntry> {
        if !self.enabled || id.len() != 36 {
            return None;
        }
        let key = format!("rs:rec:{}:{id}", self.database);
        let dead = doc.get_bool("is_delete").unwrap_or(false) || doc.get_bool("is_settle").unwrap_or(false);
        if dead {
            return Some(SearchEntry::Delete(key));
        }
        let name = doc
            .get_str("name")
            .or_else(|_| doc.get_str("bus_n"))
            .unwrap_or("")
            .trim()
            .to_string();
        let code = doc.get_str("code").unwrap_or("").trim().to_ascii_lowercase();
        let qr = doc.get_str("qr").unwrap_or("").trim().to_ascii_lowercase();
        let mut parts = Vec::with_capacity(20);
        for f in [
            "name", "bus_n", "cus_n", "code", "cat", "grp", "purity", "hsn",
            "email", "gstin", "uname", "method", "addr", "city", "type", "status", "date", "notes",
        ] {
            if let Ok(s) = doc.get_str(f) {
                let s = s.trim();
                if !s.is_empty() { parts.push(s.to_string()); }
            }
        }
        if let Ok(c) = doc.get_str("c") {
            let m = metal_from_bson(c);
            if !m.is_empty() { parts.push(m); }
        }
        if let Ok(st_grp) = doc.get_document("st_grp") {
            if let Ok(gn) = st_grp.get_str("name") {
                if !gn.is_empty() { parts.push(gn.to_string()); }
            }
        }
        if let Ok(lines) = doc.get_array("lines") {
            for ld in lines.iter().filter_map(bson::Bson::as_document) {
                for lf in ["desc", "rac_name"] {
                    if let Ok(s) = ld.get_str(lf) {
                        if !s.is_empty() { parts.push(s.to_string()); }
                    }
                }
            }
        }
        if let Ok(ritems) = doc.get_array("r_items") {
            for rd in ritems.iter().filter_map(bson::Bson::as_document) {
                if let Ok(s) = rd.get_str("pro_name") {
                    if !s.is_empty() { parts.push(s.to_string()); }
                }
            }
        }
        if !qr.is_empty() && qr != code { parts.push(qr.clone()); }
        if let Ok(phones) = doc.get_array("phones") {
            for p in phones.iter().filter_map(bson::Bson::as_str) {
                parts.push(p.to_string());
                let digits: String = p.chars().filter(char::is_ascii_digit).collect();
                if !digits.is_empty() { parts.push(digits); }
            }
        }
        let txt = parts.join(" ").to_lowercase();
        if txt.is_empty() {
            return Some(SearchEntry::Delete(key));
        }
        Some(SearchEntry::Upsert {
            key,
            tid: tid.to_string(),
            kind: kind.to_string(),
            code,
            qr,
            name,
            txt,
            stamp,
        })
    }

    pub async fn flush_search_entries(&self, batch: Vec<SearchEntry>) {
        if batch.is_empty() {
            return;
        }
        let Some(mut conn) = self.pick() else { return };
        for chunk in batch.chunks(128) {
            flush_search_pipe(&mut conn, chunk).await;
        }
    }

    /// Syncs a live record into Redis 8.10 RediSearch (`rs:rec:<db>:<id>`), or deletes it when removed/settled.
    pub fn index_record_search(&self, tid: &str, kind: &str, id: &str, doc: &bson::Document) {
        let Some(entry) = self.build_search_entry(tid, kind, id, doc, Utc::now().timestamp_millis()) else {
            return;
        };
        if let Some(tx) = &self.index_tx {
            if let Err(mpsc::error::TrySendError::Full(entry)) = tx.try_send(entry) {
                let Some(mut conn) = self.pick() else { return };
                tokio::spawn(async move {
                    flush_search_pipe(&mut conn, &[entry]).await;
                });
            }
        }
    }

    pub fn database(&self) -> &str {
        &self.database
    }

    pub async fn sadd_str(&self, key: &str, member: &str) {
        if let Some(mut conn) = self.pick() {
            let _: std::result::Result<(), _> = conn.sadd(key, member).await;
        }
    }

    pub async fn remove_record_search(&self, id: &str) {
        let Some(mut conn) = self.pick() else { return };
        let key = format!("rs:rec:{}:{id}", self.database);
        let _: std::result::Result<(), _> = conn.del(&key).await;
    }

    /// Creates the Redis 8.10 RediSearch index if it does not already exist.
    pub async fn ensure_search_index(&self) {
        let Some(mut conn) = self.pick() else { return };
        let idx = format!("idx:annexprime:{}:records", self.database);
        let prefix = format!("rs:rec:{}:", self.database);
        let ok: std::result::Result<redis::Value, _> = redis::cmd("FT.INFO").arg(&idx).query_async(&mut conn).await;
        if ok.is_ok() {
            return;
        }
        let res: std::result::Result<redis::Value, _> = redis::cmd("FT.CREATE")
            .arg(&idx)
            .arg("ON").arg("HASH")
            .arg("PREFIX").arg("1").arg(&prefix)
            .arg("STOPWORDS").arg("0")
            .arg("SCHEMA")
            .arg("tid").arg("TAG")
            .arg("kind").arg("TAG")
            .arg("code").arg("TAG")
            .arg("qr").arg("TAG")
            .arg("name").arg("TEXT").arg("WEIGHT").arg("4")
            .arg("txt").arg("TEXT").arg("WEIGHT").arg("1")
            .query_async(&mut conn)
            .await;
        if let Err(e) = res {
            tracing::warn!("RediSearch FT.CREATE {idx}: {e}");
        } else {
            tracing::info!("RediSearch index {idx} ready");
        }
    }

    /// Queries Redis 8.10 RediSearch and returns matching `(id, kind)` pairs in rank order.
    pub async fn ft_search_records(&self, query: &str, limit: usize) -> anyhow::Result<Vec<(String, String)>> {
        let Some(mut conn) = self.pick() else {
            anyhow::bail!("redis unavailable");
        };
        let idx = format!("idx:annexprime:{}:records", self.database);
        let prefix = format!("rs:rec:{}:", self.database);
        let val: redis::Value = redis::cmd("FT.SEARCH")
            .arg(&idx)
            .arg(query)
            .arg("RETURN").arg("1").arg("kind")
            .arg("LIMIT").arg("0").arg(limit)
            .query_async(&mut conn)
            .await?;
        let mut out = Vec::new();
        if let redis::Value::Array(items) = val {
            let mut i = 1;
            while i + 1 < items.len() {
                let raw_key = match &items[i] {
                    redis::Value::BulkString(b) => String::from_utf8_lossy(b).into_owned(),
                    redis::Value::SimpleString(s) => s.clone(),
                    _ => String::new(),
                };
                let mut kind = String::new();
                if let redis::Value::Array(fields) = &items[i + 1] {
                    let mut j = 0;
                    while j + 1 < fields.len() {
                        let fk = match &fields[j] {
                            redis::Value::BulkString(b) => String::from_utf8_lossy(b).into_owned(),
                            redis::Value::SimpleString(s) => s.clone(),
                            _ => String::new(),
                        };
                        if fk == "kind" {
                            kind = match &fields[j + 1] {
                                redis::Value::BulkString(b) => String::from_utf8_lossy(b).into_owned(),
                                redis::Value::SimpleString(s) => s.clone(),
                                _ => String::new(),
                            };
                        }
                        j += 2;
                    }
                }
                if let Some(id) = raw_key.strip_prefix(&prefix) {
                    out.push((id.to_string(), kind));
                }
                i += 2;
            }
        }
        Ok(out)
    }

    pub async fn pubsub(&self) -> Result<redis::aio::PubSub> {
        let client = self.client.as_ref().ok_or_else(|| anyhow::anyhow!("redis unavailable"))?;
        Ok(client.get_async_pubsub().await?)
    }

    pub async fn srem_str(&self, key: &str, member: &str) {
        if let Some(mut conn) = self.pick() {
            let _: std::result::Result<(), _> = conn.srem(key, member).await;
        }
    }

    pub async fn srem_many(&self, key: &str, members: &[String]) {
        if members.is_empty() {
            return;
        }
        if let Some(mut conn) = self.pick() {
            let _: std::result::Result<(), _> = conn.srem(key, members).await;
        }
    }

    pub async fn smembers_str(&self, key: &str) -> Vec<String> {
        let Some(mut conn) = self.pick() else { return Vec::new() };
        conn.smembers(key).await.unwrap_or_default()
    }

    /// Announces a tenant mutation to Redis via bounded queue so SSE streams, list caches, and hot caches stay in sync.
    pub fn publish_changed(&self, tid: &str, area: &str, tab: &str, bump_lver: bool) {
        if !self.enabled || tid.is_empty() {
            return;
        }
        let job = PublishJob {
            tid: tid.to_string(),
            payload: serde_json::json!({ "area": area, "tab": tab }).to_string(),
            bump_lver,
        };
        if let Some(tx) = &self.live_tx {
            if let Err(mpsc::error::TrySendError::Full(job)) = tx.try_send(job) {
                let Some(mut conn) = self.pick() else { return };
                let db = self.database.clone();
                tokio::spawn(async move {
                    let live_key = format!("annexprime:{db}:live:{}", job.tid);
                    if job.bump_lver {
                        let lver_key = format!("annexprime:{db}:lver:{}", job.tid);
                        let mut pipe = redis::pipe();
                        pipe.atomic()
                            .cmd("INCR").arg(&lver_key).ignore()
                            .cmd("EXPIRE").arg(&lver_key).arg(30 * 24 * 3600i64).ignore()
                            .cmd("PUBLISH").arg(&live_key).arg(&job.payload).ignore();
                        let _: std::result::Result<(), _> = pipe.query_async(&mut conn).await;
                    } else {
                        let _: std::result::Result<(), _> = conn.publish(live_key, &job.payload).await;
                    }
                });
            }
        }
    }

    pub fn intel_key(&self, kind: &str, tid: &str, metal: &str) -> String {
        format!("annexprime:{}:intel:{kind}:{tid}:{}:{INTEL_CODE}", self.database, urlencoding::encode(metal))
    }

    /// Half-day IST slot cache + distributed lock coalescing (mirrors Go's `liveCached`),
    /// returning raw JSON bytes for `data` without re-parsing/re-serializing on cache hits.
    pub async fn live_cached_raw<T, F, Fut>(
        &self,
        kind: &str,
        tid: &str,
        metal: &str,
        fresh: bool,
        compute: F,
    ) -> Result<(Bytes, bool)>
    where
        T: Serialize,
        F: FnOnce(String, String) -> Fut,
        Fut: Future<Output = Result<T>>,
    {
        let (today, slot) = ai_slot();
        if !self.enabled {
            let v = compute(slot, today).await?;
            return Ok((Bytes::from(serde_json::to_vec(&v)?), false));
        }
        let key = self.intel_key(kind, tid, metal);
        let lock_key = format!("{key}:lock:{slot}");
        let expected_prefix = format!(r#"{{"s":"{slot}","d":"{today}","data":"#);
        let read_cached = || async {
            let raw = self.get_bytes(&key).await.ok()??;
            if raw.starts_with(expected_prefix.as_bytes()) && raw.ends_with(b"}") {
                return Some(Bytes::copy_from_slice(&raw[expected_prefix.len()..raw.len() - 1]));
            }
            let env = serde_json::from_slice::<CacheEnvelopeOwned>(&raw).ok()?;
            (env.s == slot && env.d == today).then(|| Bytes::copy_from_slice(env.data.get().as_bytes()))
        };

        if !fresh {
            if let Some(v) = read_cached().await {
                return Ok((v, true));
            }
        }

        let mut owns_lock = self.set_nx_ex(&lock_key, "1", 90).await.unwrap_or(false);

        if !owns_lock {
            for attempt in 0..240 {
                let wait_ms = if attempt < 12 { 50 } else { 150 };
                tokio::time::sleep(Duration::from_millis(wait_ms)).await;
                if let Some(v) = read_cached().await {
                    return Ok((v, true));
                }
                if self.set_nx_ex(&lock_key, "1", 90).await.unwrap_or(false) {
                    owns_lock = true;
                    break;
                }
            }
            if !owns_lock {
                if let Some(v) = read_cached().await {
                    return Ok((v, true));
                }
            }
        }

        let result = compute(slot.clone(), today.clone()).await;
        if owns_lock {
            self.del(&lock_key).await;
        }
        let val = result?;
        let data_raw = serde_json::value::to_raw_value(&val)?;
        let out_bytes = Bytes::copy_from_slice(data_raw.get().as_bytes());
        if let Ok(raw) = serde_json::to_vec(&CacheEnvelopeRef { s: &slot, d: &today, data: &data_raw }) {
            let _ = self.set_bytes_ex(&key, &raw, 24 * 3600).await;
        }
        Ok((out_bytes, false))
    }
}

async fn flush_search_pipe(conn: &mut ConnectionManager, batch: &[SearchEntry]) {
    if batch.is_empty() {
        return;
    }
    let mut pipe = redis::pipe();
    for entry in batch {
        match entry {
            SearchEntry::Delete(key) => {
                pipe.cmd("DEL").arg(key).ignore();
            }
            SearchEntry::Upsert { key, tid, kind, code, qr, name, txt, stamp } => {
                pipe.cmd("HSET")
                    .arg(key)
                    .arg("tid").arg(tid)
                    .arg("kind").arg(kind)
                    .arg("code").arg(code)
                    .arg("qr").arg(qr)
                    .arg("name").arg(name)
                    .arg("txt").arg(txt)
                    .arg("sync").arg(*stamp)
                    .ignore();
            }
        }
    }
    let _: std::result::Result<(), _> = pipe.query_async(conn).await;
}

pub fn ai_slot() -> (String, String) {
    let ist = FixedOffset::east_opt(19800).unwrap();
    let now = Utc::now().with_timezone(&ist);
    let today = now.format("%Y-%m-%d").to_string();
    let half = if now.hour() >= 12 { "1" } else { "0" };
    let slot = format!("{today}:{half}");
    (today, slot)
}
