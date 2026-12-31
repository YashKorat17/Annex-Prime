use std::future::Future;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use bytes::Bytes;
use chrono::{FixedOffset, Timelike, Utc};
use redis::aio::{ConnectionManager, ConnectionManagerConfig};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use crate::config::Config;
use crate::kv::{add_to_pipe, val_of, Mem, Op, Val};

const INTEL_CODE: &str = "4";
const REDIS_POOL_SIZE: usize = 8;

#[derive(Clone)]
pub struct RedisCache {
    /// enabled: a real Redis; otherwise every command runs on mem, this process's own store (kv.rs).
    pub enabled: bool,
    pub mem: Option<Arc<Mem>>,
    pub client: Option<redis::Client>,
    pool: Arc<Vec<ConnectionManager>>,
    rr: Arc<AtomicUsize>,
    pub database: String,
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

/// client_of reaches the Redis at addr, host:port, with the password both have.
fn client_of(cfg: &Config, addr: &str) -> Result<redis::Client> {
    let (host, port) = match addr.rsplit_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().unwrap_or(6379)),
        None => (addr, 6379),
    };
    let url = if cfg.redis_password.is_empty() {
        format!("redis://{host}:{port}/0")
    } else {
        format!("redis://:{}@{host}:{port}/0", urlencoding::encode(&cfg.redis_password))
    };
    redis::Client::open(url).context("open redis client")
}

/// patient is how a connection waits for an answer: longer than any limit that run and search.rs set, so that those count. The
/// library's own limit is half a second. A Redis busy for that long made a save run without its key, which sent again was then
/// made twice, and left the search index resting.
fn patient() -> ConnectionManagerConfig {
    ConnectionManagerConfig::new().set_response_timeout(Some(Duration::from_secs(15)))
}

impl RedisCache {
    pub async fn connect(cfg: &Config) -> Result<Self> {
        if !cfg.use_redis {
            return Ok(Self {
                enabled: false,
                mem: Some(Mem::new()),
                client: None,
                pool: Arc::new(Vec::new()),
                rr: Arc::new(AtomicUsize::new(0)),
                database: cfg.database.clone(),
            });
        }
        let client = client_of(cfg, &cfg.redis_addr)?;
        let mut conns = Vec::with_capacity(REDIS_POOL_SIZE);
        for _ in 0..REDIS_POOL_SIZE {
            conns.push(ConnectionManager::new_with_config(client.clone(), patient()).await.context("connect redis manager")?);
        }
        Ok(Self {
            enabled: true,
            mem: None,
            client: Some(client),
            pool: Arc::new(conns),
            rr: Arc::new(AtomicUsize::new(0)),
            database: cfg.database.clone(),
        })
    }

    /// apart is the Redis for what companies can fill (config redis_bulk_addr), or main itself when it has none of its own. It
    /// connects when it is first needed: with it down the app still starts and signs people in, searches MongoDB and keeps
    /// no worked-out answers.
    pub fn apart(cfg: &Config, main: &Self) -> Result<Self> {
        if !main.enabled || cfg.redis_bulk_addr.is_empty() {
            return Ok(main.clone());
        }
        let client = client_of(cfg, &cfg.redis_bulk_addr)?;
        // It gives up sooner than the main one, as whatever asks here can go on without the answer.
        let opts = patient().set_number_of_retries(1).set_connection_timeout(Some(Duration::from_secs(1)));
        let mut conns = Vec::with_capacity(REDIS_POOL_SIZE);
        for _ in 0..REDIS_POOL_SIZE {
            conns.push(ConnectionManager::new_lazy_with_config(client.clone(), opts.clone()).context("open redis manager")?);
        }
        Ok(Self { client: Some(client), pool: Arc::new(conns), rr: Arc::new(AtomicUsize::new(0)), ..main.clone() })
    }

    #[inline]
    pub(crate) fn pick(&self) -> Option<ConnectionManager> {
        if self.pool.is_empty() {
            return None;
        }
        let idx = self.rr.fetch_add(1, Ordering::Relaxed) % self.pool.len();
        Some(self.pool[idx].clone())
    }

    /// run sends commands as one pipeline (atomic on Redis, one lock in memory) and reads every answer.
    pub async fn run(&self, ops: Vec<Op>) -> Result<Vec<Val>> {
        if ops.is_empty() {
            return Ok(Vec::new());
        }
        if let Some(mem) = &self.mem {
            return Ok(mem.run(ops));
        }
        let Some(mut conn) = self.pick() else { anyhow::bail!("redis unavailable") };
        let mut p = redis::pipe();
        if ops.len() > 1 {
            p.atomic();
        }
        for op in &ops {
            add_to_pipe(&mut p, op);
        }
        let vals: Vec<redis::Value> = tokio::time::timeout(Duration::from_secs(3), p.query_async(&mut conn))
            .await
            .map_err(|_| anyhow::anyhow!("redis timed out"))??;
        Ok(vals.into_iter().map(val_of).collect())
    }

    /// scan_keys lists the keys matching a pattern that ends in *, a few hundred at a time on Redis (SCAN, never KEYS).
    pub async fn scan_keys(&self, pattern: &str) -> Result<Vec<String>> {
        if let Some(mem) = &self.mem {
            return Ok(mem.keys(pattern.trim_end_matches('*')));
        }
        let Some(mut conn) = self.pick() else { anyhow::bail!("redis unavailable") };
        let mut out = Vec::new();
        let mut cursor: u64 = 0;
        loop {
            let (next, keys): (u64, Vec<String>) = tokio::time::timeout(
                Duration::from_secs(3),
                redis::cmd("SCAN").arg(cursor).arg("MATCH").arg(pattern).arg("COUNT").arg(500).query_async(&mut conn),
            )
            .await
            .map_err(|_| anyhow::anyhow!("redis timed out"))??;
            out.extend(keys);
            if next == 0 {
                return Ok(out);
            }
            cursor = next;
        }
    }

    /// one runs a single command.
    pub async fn one(&self, op: Op) -> Result<Val> {
        Ok(self.run(vec![op]).await?.pop().unwrap_or(Val::Nil))
    }

    pub async fn ping(&self) -> Result<()> {
        let Some(mut conn) = self.pick() else { return Ok(()) };
        let _: String = redis::cmd("PING").query_async(&mut conn).await?;
        Ok(())
    }

    pub async fn get_bytes(&self, key: &str) -> Result<Option<Vec<u8>>> {
        Ok(self.one(Op::Get(key.to_string())).await?.bytes())
    }

    pub async fn set_bytes_ex(&self, key: &str, val: &[u8], ttl_secs: u64) -> Result<()> {
        self.one(Op::Set(key.to_string(), val.to_vec(), Some(Duration::from_secs(ttl_secs)))).await?;
        Ok(())
    }

    pub async fn set_nx_ex(&self, key: &str, val: &str, ttl_secs: u64) -> Result<bool> {
        let v = self.one(Op::SetNx(key.to_string(), val.as_bytes().to_vec(), Some(Duration::from_secs(ttl_secs)))).await?;
        Ok(!v.is_nil() && v.int() != 0)
    }

    pub async fn del(&self, key: &str) {
        let _ = self.one(Op::Del(vec![key.to_string()])).await;
    }

    pub async fn del_many(&self, keys: &[String]) {
        if keys.is_empty() {
            return;
        }
        let _ = self.one(Op::Del(keys.to_vec())).await;
    }

    pub async fn set_str_ex(&self, key: &str, val: &str, ttl_secs: u64) -> Result<()> {
        self.set_bytes_ex(key, val.as_bytes(), ttl_secs).await
    }

    pub async fn set_get_ex(&self, key: &str, val: &str, ttl_secs: u64) -> Result<Option<String>> {
        Ok(self.one(Op::SetGet(key.to_string(), val.as_bytes().to_vec(), Duration::from_secs(ttl_secs))).await?.string())
    }

    pub async fn release_if_eq(&self, key: &str, expected: &str) {
        let _ = self.one(Op::Release(key.to_string(), expected.as_bytes().to_vec())).await;
    }

    pub async fn exists(&self, key: &str) -> bool {
        self.one(Op::Exists(key.to_string())).await.map(|v| v.int() > 0).unwrap_or(false)
    }

    pub async fn exists_many(&self, keys: &[String]) -> Vec<bool> {
        match self.run(keys.iter().map(|k| Op::Exists(k.clone())).collect()).await {
            Ok(v) => v.into_iter().map(|x| x.int() > 0).collect(),
            Err(_) => vec![false; keys.len()],
        }
    }

    pub async fn publish_raw(&self, channel: &str, payload: &str) -> Result<i64> {
        Ok(self.one(Op::Publish(channel.to_string(), payload.to_string())).await?.int())
    }

    pub async fn incr_rate_limit(&self, key: &str, window_secs: i64) -> Result<i64> {
        Ok(self.one(Op::IncrWindow(key.to_string(), 1, Duration::from_secs(window_secs.max(1) as u64))).await?.int())
    }

    pub async fn mget_bytes(&self, keys: &[String]) -> Vec<Option<Vec<u8>>> {
        if keys.is_empty() {
            return Vec::new();
        }
        match self.run(keys.iter().map(|k| Op::Get(k.clone())).collect()).await {
            Ok(v) => v.into_iter().map(Val::bytes).collect(),
            Err(_) => vec![None; keys.len()],
        }
    }

    /// index_record_search hands a saved record to the search index's queue (app/search.rs), or a removed or settled
    /// one to take out of it.
    pub fn index_record_search(&self, _tid: &str, kind: &str, _id: &str, doc: &bson::Document) {
        crate::general::search::enqueue_ext(kind, doc);
    }

    pub async fn pubsub(&self) -> Result<redis::aio::PubSub> {
        let client = self.client.as_ref().ok_or_else(|| anyhow::anyhow!("redis unavailable"))?;
        Ok(client.get_async_pubsub().await?)
    }

    pub async fn srem_str(&self, key: &str, member: &str) {
        let _ = self.one(Op::SRem(key.to_string(), vec![member.to_string()])).await;
    }

    pub async fn smembers_str(&self, key: &str) -> Vec<String> {
        self.one(Op::SMembers(key.to_string())).await.map(Val::strings).unwrap_or_default()
    }

    /// Announces a tenant mutation to Redis so the SSE live streams, list caches, and hot company caches stay in sync.
    /// publish_changed announces a change to the company's open pages (app/live.rs).
    pub fn publish_changed(&self, tid: &str, area: &str, tab: &str, bump_lver: bool) {
        crate::general::live::changed_ext(tid, area, tab, bump_lver);
    }

    /// The company's list version: a counter every save bumps (publish_changed).
    /// AI insights keep a company's book in RAM while it stays the same. None without Redis.
    pub async fn list_version(&self, tid: &str) -> Option<String> {
        if !self.enabled {
            return None;
        }
        let raw = self.get_bytes(&format!("annexprime:{}:lver:{tid}", self.database)).await.ok()??;
        Some(String::from_utf8_lossy(&raw).into_owned())
    }

    pub fn intel_key(&self, kind: &str, tid: &str, metal: &str) -> String {
        format!("annexprime:{}:intel:{kind}:{tid}:{}:{INTEL_CODE}", self.database, urlencoding::encode(metal))
    }

    /// Half-day IST slot cache + distributed lock coalescing,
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

        let got_lock = self.set_nx_ex(&lock_key, "1", 90).await.unwrap_or(false);

        if !got_lock {
            for attempt in 0..240 {
                let wait_ms = if attempt < 12 { 50 } else { 150 };
                tokio::time::sleep(Duration::from_millis(wait_ms)).await;
                if let Some(v) = read_cached().await {
                    return Ok((v, true));
                }
                if !self.exists(&lock_key).await {
                    break;
                }
            }
        }

        let result = compute(slot.clone(), today.clone()).await;
        if got_lock {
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

pub fn ai_slot() -> (String, String) {
    let ist = FixedOffset::east_opt(19800).unwrap();
    let now = Utc::now().with_timezone(&ist);
    let today = now.format("%Y-%m-%d").to_string();
    let half = if now.hour() >= 12 { "1" } else { "0" };
    let slot = format!("{today}:{half}");
    (today, slot)
}
