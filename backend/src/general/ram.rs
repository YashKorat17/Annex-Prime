//! What RAM holds of a company while it is in use (v1.74): its record lists (pages.rs), the books the AI figures are
//! worked from (board.rs), the statistics' layers (layers/mod.rs) and its Storage (shelf.rs). Each is read from the
//! database once, then only what changed since. Nobody asking for IDLE lets go of all of it; a sign-out does after
//! LEAVING, unless somebody else of the company is still at work and asks meanwhile.

use std::sync::LazyLock;
use std::time::Duration;

use chrono::Utc;
use dashmap::DashMap;

use super::{board, layers, pages, shelf};

const IDLE: Duration = Duration::from_secs(20 * 60);
const LEAVING: Duration = Duration::from_secs(2 * 60);

/// When each company last asked for something held here (milliseconds).
static USED: LazyLock<DashMap<String, i64>> = LazyLock::new(DashMap::new);

/// touch marks a company in use.
pub fn touch(tid: &str) {
    let now = Utc::now().timestamp_millis();
    match USED.get_mut(tid) {
        Some(mut at) => *at = now,
        None => {
            USED.insert(tid.to_string(), now);
        }
    }
}

/// in_use says whether anything of a company is held. The daily walk over every company (deepdive.rs) lets go of one that
/// was not in use as soon as it is done with it: thousands of them would fill the RAM long before IDLE is over.
pub fn in_use(tid: &str) -> bool {
    USED.contains_key(tid)
}

/// leave is a sign-out: the company's data goes soon, unless it is asked for again.
pub fn leave(tid: &str) {
    if let Some(mut at) = USED.get_mut(tid) {
        *at = Utc::now().timestamp_millis() - (IDLE - LEAVING).as_millis() as i64;
    }
}

/// forget lets go of one company, or with no company of all of them (a backup put back).
pub fn forget(tid: &str) {
    if tid.is_empty() {
        USED.clear();
    } else {
        USED.remove(tid);
    }
    pages::forget(tid);
    board::forget(tid);
    layers::forget(tid);
    shelf::forget(tid);
}

/// sweep lets go of the companies nobody uses, once a minute.
pub fn sweep() {
    tokio::spawn(async {
        loop {
            tokio::time::sleep(Duration::from_secs(60)).await;
            let before = Utc::now().timestamp_millis() - IDLE.as_millis() as i64;
            let idle: Vec<String> = USED.iter().filter(|e| *e.value() < before).map(|e| e.key().clone()).collect();
            for tid in &idle {
                forget(tid);
            }
            if !idle.is_empty() {
                tracing::debug!("ram: let go of {} companies not in use", idle.len());
            }
        }
    });
}
