//! General: everything a business of any trade uses (records, bills, payments, works, files, settings, the root
//! console), and the server itself; the metals are in crate::commodities.
//!
//! The API server: one App holds the databases, Redis (or the in-process store), the caches and the queues every
//! request and background job shares. Routes are put up in routes.rs, behind the guards of guard.rs.

pub mod aes;
pub mod aes_pages;
pub mod ai;
pub mod apis;
pub mod archive;
pub mod audit;
pub mod auth;
pub mod backup;
pub mod block;
pub mod board;
pub mod book;
pub mod breaker;
pub mod brochures;
pub mod care;
pub mod contact_list;
pub mod contact_tags;
pub mod contacts;
pub mod dies;
pub mod deepdive;
pub mod desktop;
pub mod desktopdata;
pub mod events;
pub mod files;
pub mod forecast;
pub mod guard;
pub mod handlers;
pub mod hot;
pub mod indexes;
pub mod industry;
pub mod insights;
pub mod intel;
pub mod jobs;
pub mod labels;
pub mod layers;
pub mod lead;
pub mod ledger;
pub mod live;
pub mod loops;
pub mod mail;
pub mod notify;
pub mod once;
pub mod onhold;
pub mod orderfiles;
pub mod pages;
pub mod patterns;
pub mod pins;
pub mod plain;
pub mod planner;
pub mod plans;
pub mod process;
pub mod productclear;
pub mod record_more;
pub mod record_ops;
pub mod records;
pub mod records_ext;
pub mod related;
pub mod reminders;
pub mod reqlog;
pub mod retail_page;
pub mod risk;
pub mod roles;
pub mod root;
pub mod routes;
pub mod rowjson;
pub mod rowjson_fields;
pub mod s3;
pub mod scanner;
pub mod search;
pub mod settings;
pub mod settle;
pub mod site;
pub mod statics;
pub mod stats;
pub mod storage;
pub mod ram;
pub mod shelf;
pub mod store;
pub mod summary;
pub mod util;
pub mod web;
pub mod workdue;
pub mod workforce;
pub mod work_form;
pub mod works_page;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use tokio::sync::{mpsc, Semaphore};

use crate::cache::RedisCache;
use crate::config::Config;
use crate::db::{Client, Database};
use crate::general::handlers::AppState;
use crate::mdl::{Audit, Company, ReqLog, User};
use hot::{Hot, ListCache};
use plans::Access;

pub type A = Arc<App>;

/// Hots are the copies kept for a moment of what nearly every request reads (see hot.rs).
pub struct Hots {
    pub users: Hot<User>,
    pub access: Hot<Access>,
    pub companies: Hot<Arc<Company>>,
    pub blocks: Hot<()>,
    pub sessions: Hot<Arc<Vec<u8>>>,
    pub categories: Hot<Arc<Vec<u8>>>,
    pub owners: Hot<String>,
    pub names: Hot<String>,
}

/// LocalLimit counts a scope's requests a window in this process, 64 shards (localRateLimit).
pub struct LocalLimit {
    pub shards: Vec<Mutex<(i64, HashMap<String, i64>)>>,
}

pub struct App {
    pub cfg: Config,
    pub dbc: Arc<Client>,
    pub db: Database,
    /// files holds the uploads' collections (FILE_COLLECTIONS in store.rs).
    pub files: Database,
    /// The statistics have a database a layer (general/layers): pop holds what is gathered (prices, news, holidays,
    /// each company's own figures), rel how it hangs together, and pred what comes next and how wrong that was.
    pub pop: Database,
    pub rel: Database,
    pub pred: Database,
    /// kv is the Redis (or this process's memory) of sessions, limits, codes, blocks and live messages. What a company can
    /// make as large or as many as it likes never goes here: a full Redis forgets everybody's sign-ins and blocks.
    pub kv: RedisCache,
    /// bulk is the Redis for that: the search copy, the answers kept for changes sent twice and worked-out statistics. Each
    /// can be lost and made again. It is kv itself where the server has one Redis (config redis_bulk_addr).
    pub bulk: RedisCache,
    pub http: reqwest::Client,
    /// old is the state of the modules written before this server (settings, records_ext, desktop…): they share
    /// the databases, Redis and these caches' invalidation.
    pub old: Arc<AppState>,
    pub live: Arc<live::Hub>,
    pub hot: Hots,
    /// lists holds the first page of whole lists as sent, while they stay as they were.
    pub lists: ListCache,
    pub live_q: mpsc::Sender<live::LiveMsg>,
    pub audit_q: mpsc::Sender<Vec<Audit>>,
    pub log_q: mpsc::Sender<Vec<Audit>>,
    /// req_q carries every finished request to the request log's writer (reqlog.rs).
    pub req_q: mpsc::Sender<ReqLog>,
    /// job_wake wakes a worker of the jobs left to do after a request (jobs.rs).
    pub job_wake: tokio::sync::Notify,
    /// streams counts each person's (or shop visitor's) open live and scan streams.
    pub streams: Mutex<HashMap<String, i32>>,
    /// low_wait: companies with a low stock check waiting to run.
    pub low_wait: Mutex<HashSet<String>>,
    /// pin_secret is the server key M-Pins are hashed under; pin_secret_id names it on each M-Pin.
    pub pin_secret: Vec<u8>,
    pub pin_secret_id: String,
    pub status_last: Mutex<Option<(Instant, u16, bytes::Bytes)>>,
    /// audit_gen moves whenever new audit entries commit, keeping the cached activity-log counts exact.
    pub audit_gen: AtomicU64,
    /// self_emp_seen remembers companies whose Self employee is confirmed present.
    pub self_emp_seen: Mutex<HashSet<String>>,
    pub statics: Option<HashMap<String, statics::Entry>>,
    /// seats are the heavy reads running now; lanes the light reads; write_lanes the changes; searches the searches.
    pub seats: Arc<Semaphore>,
    pub lanes: Arc<Semaphore>,
    pub write_lanes: Arc<Semaphore>,
    /// visits: the visitors of the links' pages being answered now (guard.rs visit), apart from the people at work.
    pub visits: Arc<Semaphore>,
    pub searches: Arc<Semaphore>,
    /// tenant_locks serialize one company's write transactions, record_locks one record's changes, so MongoDB's
    /// transactions seldom meet each other's writes and run again.
    pub tenant_locks: Vec<tokio::sync::Mutex<()>>,
    pub record_locks: Vec<tokio::sync::Mutex<()>>,
    /// dflt is the default plan as last read, and when.
    pub dflt: Mutex<Option<(Instant, Option<crate::mdl::Plan>)>>,
    /// self_mu serializes creating a company's built-in Self employee.
    pub self_mu: tokio::sync::Mutex<()>,
    /// phone_keys_ready: every customer and product has its phone keys, so phone lookups use their index.
    pub phone_keys_ready: AtomicBool,
    pub local_limits: Mutex<HashMap<&'static str, Arc<LocalLimit>>>,
    pub quit: tokio_util::sync::CancellationToken,
}

/// cpus is how many processors the server may use.
pub fn cpus() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4)
}

impl App {
    /// new connects the new server's parts onto the state the older modules already opened.
    pub async fn new(old: Arc<AppState>) -> anyhow::Result<A> {
        let cfg = old.cfg.clone();
        // One MongoDB client serves both layers: the document store's pool is the books' too.
        let dbc = Client::new(old.db.mongo.clone(), &cfg.database);
        let (pin_secret, pin_secret_id) = crate::general::settings::load_pin_secret(&old)?;
        let (live_tx, live_rx) = mpsc::channel(16384);
        let (audit_tx, audit_rx) = mpsc::channel(16384);
        let (log_tx, log_rx) = mpsc::channel(16384);
        let (req_tx, req_rx) = mpsc::channel(65536);
        let n = cpus();
        let a = Arc::new(App {
            db: dbc.database(&cfg.database),
            files: dbc.database(&cfg.files_database),
            pop: dbc.database(&cfg.stats_db("data")),
            rel: dbc.database(&cfg.stats_db("relations")),
            pred: dbc.database(&cfg.stats_db("predictions")),
            dbc,
            kv: old.redis.clone(),
            bulk: old.bulk.clone(),
            http: old.http.clone(),
            live: live::Hub::new(old.redis.client.clone().filter(|_| old.redis.enabled)),
            hot: Hots {
                users: Hot::new(Duration::from_secs(10), 100_000),
                access: Hot::new(Duration::from_secs(10), 100_000),
                companies: Hot::new(Duration::from_secs(10), 100_000),
                blocks: Hot::new(Duration::from_secs(2), 65536),
                sessions: Hot::new(Duration::from_secs(2), 65536),
                categories: Hot::new(Duration::from_secs(10), 100_000),
                owners: Hot::new(Duration::from_secs(30), 200_000),
                names: Hot::new(Duration::from_secs(15), 200_000),
            },
            lists: ListCache::default(),
            live_q: live_tx,
            audit_q: audit_tx,
            log_q: log_tx,
            req_q: req_tx,
            job_wake: tokio::sync::Notify::new(),
            streams: Mutex::new(HashMap::new()),
            low_wait: Mutex::new(HashSet::new()),
            pin_secret,
            pin_secret_id,
            status_last: Mutex::new(None),
            audit_gen: AtomicU64::new(0),
            self_emp_seen: Mutex::new(HashSet::new()),
            statics: statics::load(&cfg.static_dir),
            seats: Arc::new(Semaphore::new((32 * n).max(192))),
            lanes: Arc::new(Semaphore::new((512 * n).max(4096))),
            write_lanes: Arc::new(Semaphore::new((32 * n).max(192))),
            visits: Arc::new(Semaphore::new((32 * n).max(128))),
            searches: Arc::new(Semaphore::new((4 * n).max(32))),
            tenant_locks: (0..2048).map(|_| tokio::sync::Mutex::new(())).collect(),
            record_locks: (0..2048).map(|_| tokio::sync::Mutex::new(())).collect(),
            dflt: Mutex::new(None),
            self_mu: tokio::sync::Mutex::new(()),
            phone_keys_ready: AtomicBool::new(false),
            local_limits: Mutex::new(HashMap::new()),
            quit: tokio_util::sync::CancellationToken::new(),
            old,
            cfg,
        });
        let _ = live::APP.set(Arc::downgrade(&a));
        // A change announced on another server (or by an older module) forgets this one's cached lists too.
        let w = Arc::downgrade(&a);
        a.live.set_on_msg(Box::new(move |ch: &str| {
            if let (Some(a), Some((_, tid))) = (w.upgrade(), ch.split_once(":live:")) {
                if !tid.is_empty() {
                    a.lists.bump(tid);
                    a.hot.companies.forget(tid);
                }
            }
        }));
        let live_rx = Arc::new(tokio::sync::Mutex::new(live_rx));
        for _ in 0..8 {
            tokio::spawn(live::live_worker(Arc::downgrade(&a), live_rx.clone()));
        }
        let audit_rx = Arc::new(tokio::sync::Mutex::new(audit_rx));
        for _ in 0..16 {
            tokio::spawn(audit::audit_worker(Arc::downgrade(&a), audit_rx.clone()));
        }
        tokio::spawn(audit::log_worker(a.cfg.log_dir.clone(), log_rx));
        tokio::spawn(reqlog::worker(Arc::downgrade(&a), a.cfg.log_dir.clone(), req_rx));
        Ok(a)
    }

    /// lock_tenant serializes concurrent write transactions of one company (FNV-1a over its ID, 2048 locks).
    pub async fn lock_tenant(&self, tid: &str) -> tokio::sync::MutexGuard<'_, ()> {
        let mut h: u32 = 2166136261;
        for b in tid.bytes() {
            h ^= b as u32;
            h = h.wrapping_mul(16777619);
        }
        self.tenant_locks[(h % 2048) as usize].lock().await
    }

    /// lock_record serializes concurrent changes to one record.
    pub async fn lock_record(&self, id: &str) -> tokio::sync::MutexGuard<'_, ()> {
        self.record_locks[hot::shard_of_wide(id) % 2048].lock().await
    }

    /// master_host: the root console's address (config MASTER_HOST, else master.<DOMAIN>). The one place that names
    /// it, so settings::on_master and the guards all agree.
    pub fn master_host(&self) -> String {
        self.cfg.master_host.clone()
    }

    pub fn user_key(&self, id: &str) -> String {
        format!("annexprime:{}:user:{id}", self.cfg.database)
    }

    /// forget_user drops the cached copies of users after a change to them, here, in Redis and in the older modules.
    pub async fn forget_user(&self, ids: &[&str]) {
        let keys: Vec<String> = ids.iter().filter(|id| !id.is_empty()).map(|id| self.user_key(id)).collect();
        if keys.is_empty() {
            return;
        }
        for k in &keys {
            self.hot.users.forget(k);
            self.old.auth.hot_users.remove(k);
        }
        let _ = self.kv.one(crate::kv::Op::Del(keys)).await;
    }
}

/// start runs what the server does once before it answers, and starts its background work.
pub async fn start(a: &A) -> anyhow::Result<()> {
    // Before the indexes, which would make the new databases' collections: a collection still in the main database is
    // then moved whole, its indexes with it.
    store::split_databases(a).await;
    store::split_statistics(a).await;
    indexes::ensure_indexes(a).await?;
    stats::reopen_skipped(a).await;
    // Blocks first: the start-up work below takes a while, and a slow one must not leave blocked devices let in.
    block::load_blocks(a).await;
    auth::claim_root(a).await;
    loops::sync_company_usernames(a).await;
    plans::desktop_parts_once(a).await;
    loops::ensure_self_employees(a).await;
    storage::bring_cads(a).await;
    // Which server does the rounds is settled before they begin; what was left to do when the server stopped is done now.
    lead::start(a).await;
    jobs::start(a);
    tokio::spawn(search::worker(a.clone()));
    let b = a.clone();
    tokio::spawn(async move {
        search::leave_main(&b).await;
        search::sync_search_index(&b).await;
    });
    tokio::spawn(search::heal_loop(a.clone()));
    loops::start_loops(a);
    // Gold, silver and the world's prices every minute, once the statistics' databases hold what the old one did.
    crate::commodities::metalrates::spawn_rate_loop(a);
    // Statistics: the festival dates, market days and market news, each company's layers once a day, and the stored Deep
    // Dives each half day.
    deepdive::start(a);
    ram::sweep();
    crate::commodities::market::auto_mcx(a);
    backup::auto_backups(a);
    Ok(())
}

/// stop gives the queued activity-log entries, log lines, requests and jobs a moment to be written before the
/// process ends.
pub async fn stop(a: &A) {
    let until = Instant::now() + Duration::from_secs(5);
    while Instant::now() < until
        && (a.audit_q.capacity() < a.audit_q.max_capacity()
            || a.log_q.capacity() < a.log_q.max_capacity()
            || a.req_q.capacity() < a.req_q.max_capacity()
            || jobs::busy())
    {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// forget_company drops every cached copy of a company, the older modules' too, after it changed.
pub fn forget_company(a: &A, tid: &str) {
    a.hot.companies.forget(tid);
    a.hot.categories.forget(tid);
    a.old.auth.hot_companies.remove(tid);
}
