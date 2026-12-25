//! Circuit breakers for the services outside this server that a request or a round waits on: the mail server, S3, the
//! metal prices and the news. One that fails FAILS times in a row is left alone for a while, so nobody waits out its whole
//! timeout again and again for an answer that will not come; then one call tries it, and the others go on when it answers.
//!
//! Only a service that is down counts (no connection, no answer in time, a 5xx): one that answers "no such address" or
//! "not found" works. Each server keeps its own count, as each has its own line to the service.

use std::sync::LazyLock;
use std::time::{Duration, Instant};

use dashmap::DashMap;

/// FAILS in a row open a breaker.
const FAILS: u32 = 5;
/// FIRST is how long it then stays open, twice as long each time the try after it fails, up to LONGEST.
const FIRST: Duration = Duration::from_secs(30);
const LONGEST: Duration = Duration::from_secs(2 * 60);
/// TRY is how long the one call that tries a service again has it to itself.
const TRY: Duration = Duration::from_secs(30);

#[derive(Default)]
struct State {
    fails: u32,
    /// Nobody calls the service before this; None: it works, as far as is known.
    until: Option<Instant>,
}

static ALL: LazyLock<DashMap<&'static str, State>> = LazyLock::new(DashMap::new);

/// Open is the answer of a service left alone for now.
#[derive(Debug)]
pub struct Open(pub &'static str);

impl std::fmt::Display for Open {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} is not answering; it is tried again shortly", self.0)
    }
}

impl std::error::Error for Open {}

/// ready says whether the service may be called now. After a wait one caller gets a yes, and has TRY to say how it went
/// (note) before the next one may.
pub fn ready(name: &'static str) -> Result<(), Open> {
    let Some(mut s) = ALL.get_mut(name) else { return Ok(()) };
    let Some(until) = s.until else { return Ok(()) };
    if Instant::now() < until {
        return Err(Open(name));
    }
    s.until = Some(Instant::now() + TRY);
    Ok(())
}

/// note keeps how a call went: up is whether the service answered at all.
pub fn note(name: &'static str, up: bool) {
    if up {
        if ALL.remove(name).is_some_and(|(_, s)| s.until.is_some()) {
            tracing::info!("{name} answers again");
        }
        return;
    }
    let mut s = ALL.entry(name).or_default();
    s.fails = s.fails.saturating_add(1);
    if s.fails < FAILS {
        return;
    }
    let wait = (FIRST * 2u32.pow((s.fails - FAILS).min(8))).min(LONGEST);
    if s.fails == FAILS {
        tracing::warn!("{name} failed {FAILS} times in a row; left alone for {} seconds", wait.as_secs());
    }
    s.until = Some(Instant::now() + wait);
}

/// call runs one HTTP request to the service through its breaker.
pub async fn call(name: &'static str, req: reqwest::RequestBuilder) -> anyhow::Result<reqwest::Response> {
    ready(name)?;
    let res = req.send().await;
    note(name, res.as_ref().is_ok_and(|r| !r.status().is_server_error()));
    // The address may carry a key or a contract: the error is told without it.
    Ok(res.map_err(|e| e.without_url())?)
}
