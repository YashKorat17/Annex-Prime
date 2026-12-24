//! Copies kept for a moment of what nearly every signed-in request reads (the signed-in person, company settings,
//! sessions, blocks, the account's plan), and the first pages of whole lists as sent. Sharded 64 ways so thousands of
//! lookups at once never wait on one lock.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use bytes::Bytes;
use parking_lot::{Mutex, RwLock};

pub const SHARDS: usize = 64;

/// shard_of is FNV-1a over the key.
pub fn shard_of(key: &str) -> usize {
    let mut h: u64 = 14695981039346656037;
    for b in key.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    (h & (SHARDS as u64 - 1)) as usize
}

/// Hot keeps values for ttl, at most max over all shards before a shard starts again.
pub struct Hot<V: Clone> {
    shards: Vec<RwLock<HashMap<String, (V, Instant)>>>,
    /// gens counts, a shard each, how often something of it was forgotten: a value read before that is not kept after it.
    gens: Vec<AtomicU64>,
    ttl: Duration,
    per_shard: usize,
}

impl<V: Clone> Hot<V> {
    pub fn new(ttl: Duration, total_max: usize) -> Self {
        Hot { shards: (0..SHARDS).map(|_| RwLock::new(HashMap::new())).collect(), gens: (0..SHARDS).map(|_| AtomicU64::new(0)).collect(), ttl, per_shard: (total_max / SHARDS + 1).max(64) }
    }

    pub fn get(&self, key: &str) -> Option<V> {
        let s = self.shards[shard_of(key)].read();
        match s.get(key) {
            Some((v, until)) if Instant::now() < *until => Some(v.clone()),
            _ => None,
        }
    }

    pub fn put(&self, key: &str, v: V) {
        self.put_if(key, v, None);
    }

    /// round is asked before a value is read, and given to put_since with it.
    pub fn round(&self, key: &str) -> u64 {
        self.gens[shard_of(key)].load(Ordering::Acquire)
    }

    /// put_since keeps a value read since round, unless the key was forgotten meanwhile: the value may then be the one
    /// from before the change (a role taken away, a device blocked). It says whether it was kept.
    pub fn put_since(&self, key: &str, v: V, round: u64) -> bool {
        self.put_if(key, v, Some(round))
    }

    fn put_if(&self, key: &str, v: V, round: Option<u64>) -> bool {
        let now = Instant::now();
        let i = shard_of(key);
        let mut s = self.shards[i].write();
        if round.is_some_and(|g| g != self.gens[i].load(Ordering::Acquire)) {
            return false;
        }
        if s.len() >= self.per_shard {
            s.retain(|_, (_, until)| now < *until);
            if s.len() >= self.per_shard {
                s.clear();
            }
        }
        s.insert(key.to_string(), (v, now + self.ttl));
        true
    }

    pub fn forget(&self, key: &str) {
        let i = shard_of(key);
        let mut s = self.shards[i].write();
        self.gens[i].fetch_add(1, Ordering::Release);
        s.remove(key);
    }

    pub fn clear(&self) {
        for (s, g) in self.shards.iter().zip(&self.gens) {
            let mut s = s.write();
            g.fetch_add(1, Ordering::Release);
            s.clear();
        }
    }
}

/// HOLD_FOR is how long a list's first page is kept as sent; HOLD_BYTES all of them together.
const HOLD_FOR: Duration = Duration::from_secs(600);
const HOLD_BYTES: usize = 256 << 20;
const LOCAL_STAMP_TTL: Duration = Duration::from_millis(250);

struct Held {
    stamp: String,
    gz: Bytes,
    at: Instant,
}

#[derive(Default)]
struct ListShard {
    m: HashMap<String, Held>,
    order: VecDeque<String>,
    bytes: usize,
}

#[derive(Default, Clone)]
struct Stamp {
    generation: u64,
    val: String,
    until: Option<Instant>,
}

/// ListCache holds pre-compressed first pages of lists, each with the stamp (the company's list version) it was made
/// at, so a page is sent again only while nothing it lists changed.
pub struct ListCache {
    shards: Vec<Mutex<ListShard>>,
    stamps: Vec<RwLock<HashMap<String, Stamp>>>,
    clear_gen: AtomicU64,
    per_shard: usize,
}

impl Default for ListCache {
    fn default() -> Self {
        ListCache {
            shards: (0..SHARDS).map(|_| Mutex::new(ListShard::default())).collect(),
            stamps: (0..SHARDS).map(|_| RwLock::new(HashMap::new())).collect(),
            clear_gen: AtomicU64::new(0),
            per_shard: (HOLD_BYTES / SHARDS).max(1 << 20),
        }
    }
}

impl ListCache {
    pub fn get(&self, key: &str, stamp: &str) -> Option<Bytes> {
        let mut s = self.shards[shard_of(key)].lock();
        let fresh = {
            let h = s.m.get(key)?;
            h.stamp == stamp && h.at.elapsed() <= HOLD_FOR
        };
        if !fresh {
            if let Some(h) = s.m.remove(key) {
                s.bytes -= h.gz.len();
                s.order.retain(|k| k != key);
            }
            return None;
        }
        if let Some(pos) = s.order.iter().position(|k| k == key) {
            if let Some(k) = s.order.remove(pos) {
                s.order.push_front(k);
            }
        }
        s.m.get(key).map(|h| h.gz.clone())
    }

    pub fn put(&self, key: &str, stamp: &str, gz: Bytes) {
        let mut s = self.shards[shard_of(key)].lock();
        if let Some(old) = s.m.remove(key) {
            s.bytes -= old.gz.len();
            s.order.retain(|k| k != key);
        }
        s.bytes += gz.len();
        s.m.insert(key.to_string(), Held { stamp: stamp.to_string(), gz, at: Instant::now() });
        s.order.push_front(key.to_string());
        while s.bytes > self.per_shard {
            let Some(last) = s.order.pop_back() else { break };
            if let Some(h) = s.m.remove(&last) {
                s.bytes -= h.gz.len();
            }
        }
    }

    /// bump marks a company's lists changed here and now, before Redis hears of it.
    pub fn bump(&self, tid: &str) {
        let mut st = self.stamps[shard_of(tid)].write();
        let e = st.entry(tid.to_string()).or_default();
        e.generation += 1;
        e.val.clear();
        e.until = None;
    }

    pub fn current_gen(&self, tid: &str) -> u64 {
        let cg = self.clear_gen.load(Ordering::Acquire);
        cg ^ self.stamps[shard_of(tid)].read().get(tid).map(|e| e.generation).unwrap_or(0)
    }

    /// cached_stamp is the company's list version as read from Redis a moment ago.
    pub fn cached_stamp(&self, tid: &str) -> Option<(String, u64)> {
        let cg = self.clear_gen.load(Ordering::Acquire);
        let st = self.stamps[shard_of(tid)].read();
        let e = st.get(tid)?;
        (!e.val.is_empty() && e.until.is_some_and(|u| Instant::now() < u)).then(|| (e.val.clone(), cg ^ e.generation))
    }

    pub fn store_stamp(&self, tid: &str, val: &str, gen_before: u64) {
        let cg = self.clear_gen.load(Ordering::Acquire);
        let mut st = self.stamps[shard_of(tid)].write();
        let e = st.entry(tid.to_string()).or_default();
        if cg ^ e.generation == gen_before {
            e.val = val.to_string();
            e.until = Some(Instant::now() + LOCAL_STAMP_TTL);
        }
    }

    pub fn clear(&self) {
        self.clear_gen.fetch_add(1, Ordering::AcqRel);
        for s in &self.shards {
            *s.lock() = ListShard::default();
        }
        for s in &self.stamps {
            s.write().clear();
        }
    }
}

/// shard_of_wide is FNV-1a over the key, all of it, for tables wider than 64 (the record locks).
pub fn shard_of_wide(key: &str) -> usize {
    let mut h: u64 = 14695981039346656037;
    for b in key.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    h as usize
}
