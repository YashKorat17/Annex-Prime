use std::future::Future;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use bytes::Bytes;
use chrono::{FixedOffset, Timelike, Utc};
use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use crate::config::Config;

const INTEL_CODE: &str = "4";
const REDIS_POOL_SIZE: usize = 32;

#[derive(Clone)]
pub struct RedisCache {
    pub enabled: bool,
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

impl RedisCache {
    pub async fn connect(cfg: &Config) -> Result<Self> {
        if !cfg.use_redis {
            return Ok(Self {
                enabled: false,
                pool: Arc::new(Vec::new()),
                rr: Arc::new(AtomicUsize::new(0)),
                database: cfg.database.clone(),
            });
        }
        let (host, port) = match cfg.redis_addr.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p.parse::<u16>().unwrap_or(6379)),
            None => (cfg.redis_addr.clone(), 6379),
        };
        let url = if cfg.redis_password.is_empty() {
            format!("redis://{host}:{port}/0")
        } else {
            format!(
                "redis://:{}@{host}:{port}/0",
                urlencoding::encode(&cfg.redis_password)
            )
        };
        let client = redis::Client::open(url).context("open redis client")?;
        let mut conns = Vec::with_capacity(REDIS_POOL_SIZE);
        for _ in 0..REDIS_POOL_SIZE {
            let mgr = ConnectionManager::new(client.clone())
                .await
                .context("connect redis manager")?;
            conns.push(mgr);
        }
        Ok(Self {
            enabled: true,
            pool: Arc::new(conns),
            rr: Arc::new(AtomicUsize::new(0)),
            database: cfg.database.clone(),
        })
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
        let Some(mut conn) = self.pick() else {
            return Ok(());
        };
        let _: String = redis::cmd("PING").query_async(&mut conn).await?;
        Ok(())
    }

    pub async fn get_bytes(&self, key: &str) -> Result<Option<Vec<u8>>> {
        let Some(mut conn) = self.pick() else {
            return Ok(None);
        };
        let val: Option<Vec<u8>> = conn.get(key).await?;
        Ok(val)
    }

    pub async fn set_bytes_ex(&self, key: &str, val: &[u8], ttl_secs: u64) -> Result<()> {
        let Some(mut conn) = self.pick() else {
            return Ok(());
        };
        let _: () = conn.set_ex(key, val, ttl_secs).await?;
        Ok(())
    }

    pub async fn incr_rate_limit(&self, key: &str, window_secs: i64) -> Result<i64> {
        let Some(mut conn) = self.pick() else {
            return Ok(1);
        };
        let script = redis::Script::new(
            "local n = redis.call('INCR', KEYS[1])\n\
             if n == 1 then redis.call('EXPIRE', KEYS[1], ARGV[1]) end\n\
             return n",
        );
        let n: i64 = script.key(key).arg(window_secs).invoke_async(&mut conn).await?;
        Ok(n)
    }

    pub fn intel_key(&self, kind: &str, tid: &str, metal: &str) -> String {
        format!(
            "annexprime:{}:intel:{}:{}:{}:{}",
            self.database,
            kind,
            tid,
            urlencoding::encode(metal),
            INTEL_CODE
        )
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
            let raw = serde_json::to_vec(&v)?;
            return Ok((Bytes::from(raw), false));
        }
        let key = self.intel_key(kind, tid, metal);
        let lock_key = format!("{key}:lock:{slot}");

        let expected_prefix = format!(r#"{{"s":"{slot}","d":"{today}","data":"#);
        let read_cached = || async {
            if let Ok(Some(raw)) = self.get_bytes(&key).await {
                if raw.starts_with(expected_prefix.as_bytes()) && raw.ends_with(b"}") {
                    let slice = &raw[expected_prefix.len()..raw.len() - 1];
                    return Some(Bytes::copy_from_slice(slice));
                }
                if let Ok(env) = serde_json::from_slice::<CacheEnvelopeOwned>(&raw) {
                    if env.s == slot && env.d == today {
                        return Some(Bytes::copy_from_slice(env.data.get().as_bytes()));
                    }
                }
            }
            None
        };

        if !fresh {
            if let Some(v) = read_cached().await {
                return Ok((v, true));
            }
        }

        let mut got_lock = false;
        if let Some(mut conn) = self.pick() {
            let res: Option<String> = redis::cmd("SET")
                .arg(&lock_key)
                .arg("1")
                .arg("NX")
                .arg("EX")
                .arg(90)
                .query_async(&mut conn)
                .await
                .unwrap_or(None);
            got_lock = res.is_some();
        }

        if !got_lock {
            for _ in 0..200 {
                tokio::time::sleep(Duration::from_millis(300)).await;
                if let Some(v) = read_cached().await {
                    return Ok((v, true));
                }
                if let Some(mut conn) = self.pick() {
                    let exists: i64 = conn.exists(&lock_key).await.unwrap_or(0);
                    if exists == 0 {
                        break;
                    }
                }
            }
        }

        let result = compute(slot.clone(), today.clone()).await;
        if got_lock {
            if let Some(mut conn) = self.pick() {
                let _: std::result::Result<(), _> = conn.del(&lock_key).await;
            }
        }
        let val = result?;
        let data_raw = serde_json::value::to_raw_value(&val)?;
        let out_bytes = Bytes::copy_from_slice(data_raw.get().as_bytes());
        if let Ok(raw) = serde_json::to_vec(&CacheEnvelopeRef {
            s: &slot,
            d: &today,
            data: &data_raw,
        }) {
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
