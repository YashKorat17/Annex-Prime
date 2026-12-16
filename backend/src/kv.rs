//! The key-value store every request leans on: sessions, rate limits, codes, blocks, live versions and the pub/sub
//! channels of live pages. Production keeps it in Redis (USE_REDIS=yes); without Redis it lives in this process, as
//! the Go API's miniredis did, so sessions, codes and limits end with each start but everything works the same.
//!
//! Callers speak in Redis terms (`Op`), one command or a whole pipeline at a time, and get `Val`s back. A pipeline
//! runs as one MULTI/EXEC on Redis; in memory it runs under one lock, so it is just as atomic.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use parking_lot::Mutex;

/// One command of a pipeline. Keys and members are strings; values are bytes (sessions and users are JSON or BSON).
#[derive(Clone, Debug)]
pub enum Op {
    Get(String),
    /// SET key value [EX ttl]; ttl None keeps it until deleted.
    Set(String, Vec<u8>, Option<Duration>),
    /// SET key value NX [EX ttl]; Int(1) when it was set.
    SetNx(String, Vec<u8>, Option<Duration>),
    /// SET key value EX ttl GET: the value before, or Nil.
    SetGet(String, Vec<u8>, Duration),
    Del(Vec<String>),
    Exists(String),
    Incr(String),
    Expire(String, Duration),
    /// TTL key in seconds: -2 when the key is missing, -1 when it never expires.
    Ttl(String),
    SAdd(String, Vec<String>),
    SRem(String, Vec<String>),
    SMembers(String),
    SPop(String, usize),
    LPush(String, Vec<u8>),
    LTrim(String, i64, i64),
    LRange(String, i64, i64),
    Publish(String, String),
    /// INCRBY key n, then EXPIRE key window when it has no expiry yet (the Go API's limitScript and strikeScript).
    IncrWindow(String, i64, Duration),
    /// SET key new KEEPTTL only while it still holds old (swapScript); Int(1) when it did.
    Swap(String, Vec<u8>, Vec<u8>),
    /// DEL key only while it still holds value (releaseScript); Int(1) when it did.
    Release(String, Vec<u8>),
    HSet(String, Vec<(String, String)>),
    /// Checks a one-time code against the hash kept in key (checkOTPScript): Int(0) right (the code is used up),
    /// Int(-1) none or expired, Int(-2) too many wrong tries (the code is cancelled), Int(1) wrong.
    CheckCode(String, String, i64),
}

/// One command's answer.
#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Nil,
    Int(i64),
    Bytes(Vec<u8>),
    List(Vec<Vec<u8>>),
}

impl Val {
    pub fn int(&self) -> i64 {
        match self {
            Val::Int(n) => *n,
            Val::Bytes(b) => std::str::from_utf8(b).ok().and_then(|s| s.parse().ok()).unwrap_or(0),
            _ => 0,
        }
    }
    pub fn bytes(self) -> Option<Vec<u8>> {
        match self {
            Val::Bytes(b) => Some(b),
            _ => None,
        }
    }
    pub fn string(self) -> Option<String> {
        self.bytes().and_then(|b| String::from_utf8(b).ok())
    }
    pub fn strings(self) -> Vec<String> {
        match self {
            Val::List(l) => l.into_iter().filter_map(|b| String::from_utf8(b).ok()).collect(),
            _ => Vec::new(),
        }
    }
    pub fn is_nil(&self) -> bool {
        matches!(self, Val::Nil)
    }
}

enum Item {
    Str(Vec<u8>),
    Set(HashSet<String>),
    List(VecDeque<Vec<u8>>),
    Hash(HashMap<String, String>),
}

struct Entry {
    item: Item,
    until: Option<Instant>,
}

/// The in-process store: one map behind one lock, which a pipeline holds for all its commands. Requests make a few
/// short calls each, so one lock is plenty for a development PC; production uses Redis.
#[derive(Default)]
pub struct Mem {
    m: Mutex<HashMap<String, Entry>>,
}

/// Messages published in memory reach the live hub through this hook (live.rs sets it).
pub static MEM_PUBLISH: OnceLock<Box<dyn Fn(&str, &str) + Send + Sync>> = OnceLock::new();

fn range_of(len: usize, start: i64, stop: i64) -> Option<(usize, usize)> {
    let n = len as i64;
    let s = if start < 0 { (n + start).max(0) } else { start };
    let e = if stop < 0 { n + stop } else { stop.min(n - 1) };
    if s > e || s >= n {
        return None;
    }
    Some((s as usize, e as usize))
}

impl Mem {
    pub fn new() -> Arc<Self> {
        let m = Arc::new(Self::default());
        // Expired keys go at once when touched; the rest are swept every half minute so the map never grows on them.
        let weak = Arc::downgrade(&m);
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(30));
            loop {
                tick.tick().await;
                let Some(m) = weak.upgrade() else { return };
                let now = Instant::now();
                m.m.lock().retain(|_, e| e.until.is_none_or(|u| u > now));
            }
        });
        m
    }

    pub fn run(&self, ops: Vec<Op>) -> Vec<Val> {
        let mut published = Vec::new();
        let out = {
            let mut m = self.m.lock();
            let now = Instant::now();
            ops.into_iter().map(|op| Self::one(&mut m, now, op, &mut published)).collect()
        };
        if let Some(hook) = MEM_PUBLISH.get() {
            for (ch, payload) in published {
                hook(&ch, &payload);
            }
        }
        out
    }

    /// keys lists the live keys that start with prefix.
    pub fn keys(&self, prefix: &str) -> Vec<String> {
        let now = Instant::now();
        self.m.lock().iter().filter(|(k, e)| k.starts_with(prefix) && e.until.is_none_or(|u| u > now)).map(|(k, _)| k.clone()).collect()
    }

    fn live<'a>(m: &'a mut HashMap<String, Entry>, now: Instant, key: &str) -> Option<&'a mut Entry> {
        if m.get(key).is_some_and(|e| e.until.is_some_and(|u| u <= now)) {
            m.remove(key);
        }
        m.get_mut(key)
    }

    fn one(m: &mut HashMap<String, Entry>, now: Instant, op: Op, published: &mut Vec<(String, String)>) -> Val {
        match op {
            Op::Get(k) => match Self::live(m, now, &k) {
                Some(Entry { item: Item::Str(v), .. }) => Val::Bytes(v.clone()),
                _ => Val::Nil,
            },
            Op::Set(k, v, ttl) => {
                m.insert(k, Entry { item: Item::Str(v), until: ttl.map(|t| now + t) });
                Val::Int(1)
            }
            Op::SetNx(k, v, ttl) => {
                if Self::live(m, now, &k).is_some() {
                    return Val::Int(0);
                }
                m.insert(k, Entry { item: Item::Str(v), until: ttl.map(|t| now + t) });
                Val::Int(1)
            }
            Op::SetGet(k, v, ttl) => {
                let prev = match Self::live(m, now, &k) {
                    Some(Entry { item: Item::Str(p), .. }) => Val::Bytes(p.clone()),
                    _ => Val::Nil,
                };
                m.insert(k, Entry { item: Item::Str(v), until: Some(now + ttl) });
                prev
            }
            Op::Del(keys) => {
                let mut n = 0;
                for k in keys {
                    if Self::live(m, now, &k).is_some() {
                        n += 1;
                    }
                    m.remove(&k);
                }
                Val::Int(n)
            }
            Op::Exists(k) => Val::Int(Self::live(m, now, &k).is_some() as i64),
            Op::Incr(k) => Self::incr(m, now, &k, 1),
            Op::Expire(k, ttl) => match Self::live(m, now, &k) {
                Some(e) => {
                    e.until = Some(now + ttl);
                    Val::Int(1)
                }
                None => Val::Int(0),
            },
            Op::Ttl(k) => match Self::live(m, now, &k) {
                Some(Entry { until: Some(u), .. }) => Val::Int(u.saturating_duration_since(now).as_secs() as i64),
                Some(_) => Val::Int(-1),
                None => Val::Int(-2),
            },
            Op::SAdd(k, members) => {
                let e = Self::live(m, now, &k).is_some();
                if !e {
                    m.insert(k.clone(), Entry { item: Item::Set(HashSet::new()), until: None });
                }
                match m.get_mut(&k) {
                    Some(Entry { item: Item::Set(s), .. }) => Val::Int(members.into_iter().filter(|x| s.insert(x.clone())).count() as i64),
                    _ => Val::Int(0),
                }
            }
            Op::SRem(k, members) => match Self::live(m, now, &k) {
                Some(Entry { item: Item::Set(s), .. }) => {
                    let n = members.iter().filter(|x| s.remove(*x)).count() as i64;
                    if s.is_empty() {
                        m.remove(&k);
                    }
                    Val::Int(n)
                }
                _ => Val::Int(0),
            },
            Op::SMembers(k) => match Self::live(m, now, &k) {
                Some(Entry { item: Item::Set(s), .. }) => Val::List(s.iter().map(|x| x.as_bytes().to_vec()).collect()),
                _ => Val::List(Vec::new()),
            },
            Op::SPop(k, n) => match Self::live(m, now, &k) {
                Some(Entry { item: Item::Set(s), .. }) => {
                    let take: Vec<String> = s.iter().take(n).cloned().collect();
                    for x in &take {
                        s.remove(x);
                    }
                    if s.is_empty() {
                        m.remove(&k);
                    }
                    Val::List(take.into_iter().map(String::into_bytes).collect())
                }
                _ => Val::List(Vec::new()),
            },
            Op::LPush(k, v) => {
                if Self::live(m, now, &k).is_none() {
                    m.insert(k.clone(), Entry { item: Item::List(VecDeque::new()), until: None });
                }
                match m.get_mut(&k) {
                    Some(Entry { item: Item::List(l), .. }) => {
                        l.push_front(v);
                        Val::Int(l.len() as i64)
                    }
                    _ => Val::Int(0),
                }
            }
            Op::LTrim(k, start, stop) => {
                if let Some(Entry { item: Item::List(l), .. }) = Self::live(m, now, &k) {
                    match range_of(l.len(), start, stop) {
                        Some((s, e)) => {
                            l.truncate(e + 1);
                            l.drain(..s);
                        }
                        None => l.clear(),
                    }
                }
                Val::Int(1)
            }
            Op::LRange(k, start, stop) => match Self::live(m, now, &k) {
                Some(Entry { item: Item::List(l), .. }) => match range_of(l.len(), start, stop) {
                    Some((s, e)) => Val::List(l.iter().skip(s).take(e - s + 1).cloned().collect()),
                    None => Val::List(Vec::new()),
                },
                _ => Val::List(Vec::new()),
            },
            Op::Publish(ch, payload) => {
                published.push((ch, payload));
                Val::Int(1)
            }
            Op::IncrWindow(k, n, window) => {
                let v = Self::incr(m, now, &k, n);
                if let Some(e) = m.get_mut(&k) {
                    if e.until.is_none() {
                        e.until = Some(now + window);
                    }
                }
                v
            }
            Op::Swap(k, old, new) => match Self::live(m, now, &k) {
                Some(e) if matches!(&e.item, Item::Str(v) if *v == old) => {
                    e.item = Item::Str(new);
                    Val::Int(1)
                }
                _ => Val::Nil,
            },
            Op::Release(k, v) => {
                if matches!(Self::live(m, now, &k), Some(Entry { item: Item::Str(cur), .. }) if *cur == v) {
                    m.remove(&k);
                    return Val::Int(1);
                }
                Val::Int(0)
            }
            Op::CheckCode(k, want, max) => {
                let res = match Self::live(m, now, &k) {
                    Some(Entry { item: Item::Hash(h), .. }) if h.get("hash").is_some_and(|x| !x.is_empty()) => {
                        let tries = h.get("tries").and_then(|t| t.parse::<i64>().ok()).unwrap_or(0) + 1;
                        h.insert("tries".into(), tries.to_string());
                        if tries > max {
                            -2
                        } else if !want.is_empty() && h.get("hash") == Some(&want) {
                            0
                        } else if tries >= max {
                            -2
                        } else {
                            1
                        }
                    }
                    _ => return Val::Int(-1),
                };
                if res != 1 {
                    m.remove(&k);
                }
                Val::Int(res)
            }
            Op::HSet(k, fields) => {
                if Self::live(m, now, &k).is_none() {
                    m.insert(k.clone(), Entry { item: Item::Hash(HashMap::new()), until: None });
                }
                if let Some(Entry { item: Item::Hash(h), .. }) = m.get_mut(&k) {
                    for (f, v) in fields {
                        h.insert(f, v);
                    }
                }
                Val::Int(1)
            }
        }
    }

    fn incr(m: &mut HashMap<String, Entry>, now: Instant, k: &str, by: i64) -> Val {
        match Self::live(m, now, k) {
            Some(e) => {
                let cur = match &e.item {
                    Item::Str(v) => std::str::from_utf8(v).ok().and_then(|s| s.parse::<i64>().ok()).unwrap_or(0),
                    _ => 0,
                };
                let n = cur + by;
                e.item = Item::Str(n.to_string().into_bytes());
                Val::Int(n)
            }
            None => {
                m.insert(k.to_string(), Entry { item: Item::Str(by.to_string().into_bytes()), until: None });
                Val::Int(by)
            }
        }
    }
}

/// The Lua scripts of the Go API, for Redis: EVAL sends their source, so a Redis restarted with an empty script cache
/// never fails a pipeline.
pub const INCR_WINDOW_LUA: &str = "local n=redis.call('INCRBY',KEYS[1],ARGV[1]); if redis.call('TTL',KEYS[1])<0 then redis.call('EXPIRE',KEYS[1],ARGV[2]) end; return n";
pub const SWAP_LUA: &str = "if redis.call('GET',KEYS[1])==ARGV[1] then redis.call('SET',KEYS[1],ARGV[2],'KEEPTTL') return 1 end return false";
/// CHECK_CODE_LUA is the Go API's checkOTPScript.
const CHECK_CODE_LUA: &str = r"
local h = redis.call('HGET', KEYS[1], 'hash')
if not h or h == '' then
    return -1
end
local tries = redis.call('HINCRBY', KEYS[1], 'tries', 1)
local maxTries = tonumber(ARGV[2])
if tries > maxTries then
    redis.call('DEL', KEYS[1])
    return -2
end
if ARGV[1] ~= '' and h == ARGV[1] then
    redis.call('DEL', KEYS[1])
    return 0
end
if tries >= maxTries then
    redis.call('DEL', KEYS[1])
    return -2
end
return 1
";

pub const RELEASE_LUA: &str = "if redis.call('GET', KEYS[1]) == ARGV[1] then return redis.call('DEL', KEYS[1]) end return 0";

/// Adds one Op to a Redis pipeline. Scripts go as EVAL (a pipeline cannot resend a script missing from Redis's cache).
pub fn add_to_pipe(p: &mut redis::Pipeline, op: &Op) {
    match op {
        Op::Get(k) => {
            p.cmd("GET").arg(k);
        }
        Op::Set(k, v, ttl) => {
            let c = p.cmd("SET").arg(k).arg(v.as_slice());
            if let Some(t) = ttl {
                c.arg("PX").arg(t.as_millis().max(1) as u64);
            }
        }
        Op::SetNx(k, v, ttl) => {
            let c = p.cmd("SET").arg(k).arg(v.as_slice()).arg("NX");
            if let Some(t) = ttl {
                c.arg("PX").arg(t.as_millis().max(1) as u64);
            }
        }
        Op::SetGet(k, v, ttl) => {
            p.cmd("SET").arg(k).arg(v.as_slice()).arg("PX").arg(ttl.as_millis().max(1) as u64).arg("GET");
        }
        Op::Del(keys) => {
            p.cmd("DEL").arg(keys);
        }
        Op::Exists(k) => {
            p.cmd("EXISTS").arg(k);
        }
        Op::Incr(k) => {
            p.cmd("INCR").arg(k);
        }
        Op::Expire(k, t) => {
            p.cmd("PEXPIRE").arg(k).arg(t.as_millis().max(1) as u64);
        }
        Op::Ttl(k) => {
            p.cmd("TTL").arg(k);
        }
        Op::SAdd(k, m) => {
            p.cmd("SADD").arg(k).arg(m);
        }
        Op::SRem(k, m) => {
            p.cmd("SREM").arg(k).arg(m);
        }
        Op::SMembers(k) => {
            p.cmd("SMEMBERS").arg(k);
        }
        Op::SPop(k, n) => {
            p.cmd("SPOP").arg(k).arg(*n);
        }
        Op::LPush(k, v) => {
            p.cmd("LPUSH").arg(k).arg(v.as_slice());
        }
        Op::LTrim(k, s, e) => {
            p.cmd("LTRIM").arg(k).arg(*s).arg(*e);
        }
        Op::LRange(k, s, e) => {
            p.cmd("LRANGE").arg(k).arg(*s).arg(*e);
        }
        Op::Publish(ch, v) => {
            p.cmd("PUBLISH").arg(ch).arg(v);
        }
        Op::IncrWindow(k, n, w) => {
            p.cmd("EVAL").arg(INCR_WINDOW_LUA).arg(1).arg(k).arg(*n).arg(w.as_secs().max(1));
        }
        Op::Swap(k, old, new) => {
            p.cmd("EVAL").arg(SWAP_LUA).arg(1).arg(k).arg(old.as_slice()).arg(new.as_slice());
        }
        Op::Release(k, v) => {
            p.cmd("EVAL").arg(RELEASE_LUA).arg(1).arg(k).arg(v.as_slice());
        }
        Op::CheckCode(k, want, max) => {
            p.cmd("EVAL").arg(CHECK_CODE_LUA).arg(1).arg(k).arg(want).arg(*max);
        }
        Op::HSet(k, fields) => {
            let c = p.cmd("HSET").arg(k);
            for (f, v) in fields {
                c.arg(f).arg(v);
            }
        }
    }
}

/// Reads a Redis reply as a Val.
pub fn val_of(v: redis::Value) -> Val {
    match v {
        redis::Value::Nil => Val::Nil,
        redis::Value::Int(n) => Val::Int(n),
        redis::Value::BulkString(b) => Val::Bytes(b),
        redis::Value::SimpleString(s) => Val::Bytes(s.into_bytes()),
        redis::Value::Okay => Val::Int(1),
        redis::Value::Boolean(b) => Val::Int(b as i64),
        redis::Value::Array(items) | redis::Value::Set(items) => Val::List(
            items
                .into_iter()
                .filter_map(|x| match x {
                    redis::Value::BulkString(b) => Some(b),
                    redis::Value::SimpleString(s) => Some(s.into_bytes()),
                    _ => None,
                })
                .collect(),
        ),
        _ => Val::Nil,
    }
}
