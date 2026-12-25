//! Which server does the rounds. Any number of servers may run behind Caddy on one database and one Redis; every one of
//! them answers requests, and one of them, the leader, does what must happen once: reminders, dues, the daily backup, the
//! statistics' rounds. It holds a lease in Redis and renews it; when it stops, another takes over within LEASE. Without
//! Redis there is one server, and it leads.
//!
//! What a server keeps to itself is also told to the others here: that a backup is being put back (backup.rs closed).

use std::time::{Duration, Instant};

use parking_lot::Mutex;

use super::util::new_id;
use super::{backup, ram, A};
use crate::kv::{Op, Val};

/// LEASE is how long the leader's word holds, RENEW how often it gives it anew.
const LEASE: Duration = Duration::from_secs(30);
const RENEW: Duration = Duration::from_secs(10);
/// MARGIN: a leader stops believing it leads this long before the others may take over.
const MARGIN: Duration = Duration::from_secs(5);

static UNTIL: Mutex<Option<Instant>> = Mutex::new(None);

/// leads says whether this server is the leader now.
pub fn leads() -> bool {
    UNTIL.lock().is_some_and(|t| Instant::now() < t)
}

/// turn waits until this server leads: a round calls it first, so on the other servers it waits there, and starts at
/// once on the one that takes over.
pub async fn turn() {
    while !leads() {
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

/// ask takes the lease when it is free, or renews this server's own.
async fn ask(a: &A, key: &str, me: &str) {
    let asked = Instant::now();
    let took = a.kv.run(vec![Op::SetNx(key.into(), me.as_bytes().to_vec(), Some(LEASE)), Op::Get(key.into())]).await;
    // Redis not answering keeps the lease as it is: it ends by itself, here MARGIN before it does there.
    let Ok(vals) = took else { return };
    let mine = matches!(vals.get(1), Some(Val::Bytes(b)) if b == me.as_bytes());
    let held = mine && a.kv.one(Op::Expire(key.into(), LEASE)).await.is_ok_and(|v| v.int() == 1);
    let was = leads();
    *UNTIL.lock() = held.then_some(asked + LEASE - MARGIN);
    if held && !was {
        tracing::info!("this server does the rounds");
    }
}

/// start asks for the lease before the rounds begin, then keeps asking until the server stops, which gives it back so
/// that another takes over at once.
pub async fn start(a: &A) {
    let (key, me) = (format!("annexprime:{}:leader", a.cfg.database), new_id());
    ask(a, &key, &me).await;
    let b = a.clone();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = b.quit.cancelled() => {
                    *UNTIL.lock() = None;
                    let _ = b.kv.one(Op::Release(key, me.into_bytes())).await;
                    return;
                }
                _ = tokio::time::sleep(RENEW) => ask(&b, &key, &me).await,
            }
        }
    });
    if a.kv.enabled {
        tokio::spawn(share_closed(a.clone()));
    }
}

/// share_closed tells the other servers while this one puts a backup back, and hears it from them, once a second: they
/// answer "try again" too then, and read everything anew when it is done.
async fn share_closed(a: A) {
    const HOLD: Duration = Duration::from_secs(15);
    let (key, me) = (format!("annexprime:{}:closed", a.cfg.database), new_id().into_bytes());
    let mut telling = false;
    loop {
        tokio::select! {
            _ = a.quit.cancelled() => return,
            _ = tokio::time::sleep(Duration::from_secs(1)) => {}
        }
        if backup::closed_here() {
            telling = a.kv.one(Op::Set(key.clone(), me.clone(), Some(HOLD))).await.is_ok() || telling;
            continue;
        }
        if telling {
            let _ = a.kv.one(Op::Release(key.clone(), me.clone())).await;
            telling = false;
            continue;
        }
        // Not known (Redis away): as it was.
        let Ok(v) = a.kv.one(Op::Exists(key.clone())).await else { continue };
        if backup::closed_elsewhere(v.int() > 0) {
            a.lists.clear();
            a.hot.users.clear();
            a.hot.companies.clear();
            a.hot.categories.clear();
            ram::forget("");
        }
    }
}
