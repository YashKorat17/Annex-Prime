//! When the metal markets trade (v1.85): MCX in India, COMEX in New York, and the holidays of London and Shanghai, the
//! other two cities that make the world's price. Every price kept a minute carries whether its market was open, so
//! nights, weekends and holidays are stored but never read as moves; predictions count trading days, not calendar ones.
//!
//!   market_days (statistics data database)  _id "MCX:2026-12-25", ex (MCX, COMEX, LONDON, SHANGHAI), day, name, closed
//!       (no session at all that day), from and to (minutes after midnight, India time, of the session it holds instead
//!       of the usual one; MCX alone), src, at. The same for every company: no tid, by design.
//!
//! MCX's list is read once a day from Upstox's public market calendar, which gives each day's MCX session, else from
//! Zerodha's, which only names the days. Both list the running year alone, so a year without a list yet has only the
//! days MCX never opens (FIXED). The world's come from Google's public holiday calendars, as the festivals do.
//!
//! MCX trades Monday to Friday from 09:00 to 23:30 India time, to 23:55 while New York is on winter time. On an Indian
//! holiday it mostly opens for the evening alone (17:00 on). COMEX trades from 18:00 to 17:00 the next day New York
//! time, Sunday evening to Friday; it closes on New Year's Day, Good Friday and Christmas, and at 14:30 on the other
//! big American holidays.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;
use std::time::Duration;

use bson::{doc, Document};
use parking_lot::RwLock;
use serde::Deserialize;

use crate::db::FindOpts;
use crate::general::book::{day_number, day_string, ist_day_of_millis, today_number, ymd_of_day};
use crate::general::util::now;
use crate::general::A;

const USER_AGENT: &str = super::mcx::MCX_USER_AGENT;

/// The markets a day is kept for.
pub const MCX: &str = "MCX";
pub const COMEX: &str = "COMEX";

const UPSTOX: &str = "https://api.upstox.com/v2/market/holidays";
const ZERODHA: &str = "https://zerodha.com/marketintel/holiday-calendar/?format=json";
/// WORLD are the public holiday calendars of the other markets' countries.
const WORLD: [(&str, &str); 3] = [
    (COMEX, "https://calendar.google.com/calendar/ical/en.usa%23holiday%40group.v.calendar.google.com/public/basic.ics"),
    ("LONDON", "https://calendar.google.com/calendar/ical/en.uk%23holiday%40group.v.calendar.google.com/public/basic.ics"),
    ("SHANGHAI", "https://calendar.google.com/calendar/ical/en.china%23holiday%40group.v.calendar.google.com/public/basic.ics"),
];

/// FIXED are the dates MCX never opens on, for a year whose list is not out yet (Good Friday is added to them).
const FIXED: [(u32, u32, &str); 4] = [(1, 26, "Republic Day"), (8, 15, "Independence Day"), (10, 2, "Gandhi Jayanti"), (12, 25, "Christmas")];

/// Minutes after midnight of MCX's usual day and of its evening session.
const OPEN: i64 = 9 * 60;
const EVENING: i64 = 17 * 60;

/// MarketDay is one day a market does not trade as usual.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MarketDay {
    pub ex: String,
    pub day: i32,
    pub name: String,
    pub closed: bool,
    /// the session it holds instead of the usual one, in minutes after midnight India time; 0 and 0 for none known
    pub from: i64,
    pub to: i64,
}

/// Book is what RAM holds of market_days: every day by market and date, and the years MCX's own list covers.
#[derive(Default)]
struct Book {
    days: HashMap<(String, i32), MarketDay>,
    years: HashSet<i32>,
}

static DAYS: LazyLock<RwLock<Book>> = LazyLock::new(Default::default);

// ---------- the clock ----------

/// ms_at is the moment a number of minutes after midnight, India time, of a day.
fn ms_at(day: i32, minutes: i64) -> i64 {
    (i64::from(day) * 86_400 - 19_800 + minutes * 60) * 1000
}

/// weekday is a day's place in the week: 0 Sunday to 6 Saturday.
pub fn weekday(day: i32) -> i32 {
    (day + 4).rem_euclid(7)
}

fn number(y: i32, m: u32, d: u32) -> i32 {
    day_number(&format!("{y:04}-{m:02}-{d:02}")).unwrap_or(0)
}

/// good_friday is the Friday before Easter Sunday (the Gregorian computus), which no country's list may leave out: every
/// metal market is closed on it.
fn good_friday(y: i32) -> i32 {
    let (a, b, c) = (y % 19, y / 100, y % 100);
    let (d, e) = (b / 4, b % 4);
    let g = (8 * b + 13) / 25;
    let h = (19 * a + b - d - g + 15) % 30;
    let (i, k) = (c / 4, c % 4);
    let l = (32 + 2 * e + 2 * i - h - k) % 7;
    let m = (a + 11 * h + 22 * l) / 451;
    let month = (h + l - 7 * m + 114) / 31;
    let day = (h + l - 7 * m + 114) % 31 + 1;
    number(y, month as u32, day as u32) - 2
}

/// ny_offset is New York's offset from UTC in milliseconds at a moment: summer time from the second Sunday of March to
/// the first Sunday of November, at 2 in the morning there.
fn ny_offset(ms: i64) -> i64 {
    let (y, _, _) = ymd_of_day(ms.div_euclid(86_400_000) as i32);
    let first_sunday = |m: u32| {
        let first = number(y, m, 1);
        first + (7 - weekday(first)).rem_euclid(7)
    };
    let starts = i64::from(first_sunday(3) + 7) * 86_400_000 + 7 * 3_600_000;
    let ends = i64::from(first_sunday(11)) * 86_400_000 + 6 * 3_600_000;
    if (starts..ends).contains(&ms) { -4 * 3_600_000 } else { -5 * 3_600_000 }
}

/// mcx_close is when MCX's usual day ends, in minutes after midnight: 25 minutes later while New York is on winter time.
fn mcx_close(day: i32) -> i64 {
    if ny_offset(ms_at(day, 23 * 60)) == -4 * 3_600_000 { 23 * 60 + 30 } else { 23 * 60 + 55 }
}

// ---------- the sessions ----------

/// special is how a day differs from an ordinary one on MCX, if it does.
fn special(book: &Book, day: i32) -> Option<MarketDay> {
    if let Some(d) = book.days.get(&(MCX.to_string(), day)) {
        return Some(d.clone());
    }
    let (y, m, d) = ymd_of_day(day);
    let named = |name: &str, closed: bool| MarketDay { ex: MCX.into(), day, name: name.into(), closed, from: if closed { 0 } else { OPEN }, to: if closed { 0 } else { EVENING } };
    // New Year's Day has its morning session alone each year (the world's markets are shut), which not every list says.
    if (m, d) == (1, 1) && !matches!(weekday(day), 0 | 6) {
        return Some(named("New Year's Day", false));
    }
    if book.years.contains(&y) {
        return None;
    }
    if good_friday(y) == day {
        return Some(named("Good Friday", true));
    }
    FIXED.iter().find(|f| (f.0, f.1) == (m, d)).map(|f| named(f.2, true))
}

fn session_in(book: &Book, day: i32) -> Option<(i64, i64)> {
    let weekend = matches!(weekday(day), 0 | 6);
    match special(book, day) {
        Some(s) if s.closed => None,
        // A day named with its hours holds them, on a weekend too (the Diwali and the Budget sessions).
        Some(s) if s.to > s.from => Some((ms_at(day, s.from), ms_at(day, s.to))),
        _ if weekend => None,
        _ => Some((ms_at(day, OPEN), ms_at(day, mcx_close(day)))),
    }
}

/// mcx_session is the time MCX trades on a day (from and to, in milliseconds); None on a day it does not open.
pub fn mcx_session(day: i32) -> Option<(i64, i64)> {
    session_in(&DAYS.read(), day)
}

/// mcx_open says whether MCX is trading at a moment, by its calendar.
pub fn mcx_open(ms: i64) -> bool {
    mcx_session(ist_day_of_millis(ms)).is_some_and(|(from, to)| (from..to).contains(&ms))
}

/// world_open says whether COMEX, where the world's gold and silver futures trade, is open at a moment.
pub fn world_open(ms: i64) -> bool {
    let local = ms + ny_offset(ms);
    let (day, minute) = (local.div_euclid(86_400_000) as i32, local.rem_euclid(86_400_000) / 60_000);
    // A trading day begins at 18:00 the evening before and ends at 17:00.
    let trade_day = match minute {
        m if m >= 18 * 60 => day + 1,
        m if m < 17 * 60 => day,
        _ => return false,
    };
    if matches!(weekday(trade_day), 0 | 6) {
        return false;
    }
    let (y, m, d) = ymd_of_day(trade_day);
    if (m, d) == (1, 1) || (m, d) == (12, 25) || good_friday(y) == trade_day {
        return false;
    }
    match DAYS.read().days.get(&(COMEX.to_string(), trade_day)) {
        Some(h) if h.closed => false,
        Some(_) => trade_day != day || minute < 14 * 60 + 30,
        None => true,
    }
}

/// is_trading_day says whether MCX holds any session on a day.
pub fn is_trading_day(day: i32) -> bool {
    mcx_session(day).is_some()
}

/// trading_day is the nth day MCX trades from a day on, that day itself being the first if it trades.
pub fn trading_day(from: i32, n: usize) -> i32 {
    let book = DAYS.read();
    let mut left = n.max(1);
    let mut day = from;
    // No holiday list closes MCX for weeks: the end is only against one read wrong.
    while day < from + 800 {
        if session_in(&book, day).is_some() {
            left -= 1;
            if left == 0 {
                break;
            }
        }
        day += 1;
    }
    day
}

/// days are the days from one to another that a market does not trade as usual, in order: MCX's (those of a year without
/// a list too) and the world's.
pub fn days(from: i32, to: i32) -> Vec<MarketDay> {
    let book = DAYS.read();
    let mut out: Vec<MarketDay> = (from..=to).filter_map(|d| special(&book, d)).collect();
    out.extend(book.days.values().filter(|d| d.ex != MCX && (from..=to).contains(&d.day)).cloned());
    out.sort_by_key(|d| (d.day, d.ex != MCX, d.ex.clone()));
    out
}

/// listed says whether MCX's own list of a year has been read.
pub fn listed(year: i32) -> bool {
    DAYS.read().years.contains(&year)
}

/// Clock is how the markets stand at a moment: whether each is open, and when MCX next opens or closes.
pub struct Clock {
    pub mcx: bool,
    pub world: bool,
    /// the moment MCX's session ends (while open) or its next one begins
    pub turns: i64,
    /// the holiday that keeps MCX shut today, or that shortens its day
    pub holiday: String,
}

pub fn clock(ms: i64) -> Clock {
    let today = ist_day_of_millis(ms);
    let holiday = special(&DAYS.read(), today).map(|d| d.name).unwrap_or_default();
    let session = mcx_session(today);
    if let Some((from, to)) = session {
        if (from..to).contains(&ms) {
            return Clock { mcx: true, world: world_open(ms), turns: to, holiday };
        }
        if ms < from {
            return Clock { mcx: false, world: world_open(ms), turns: from, holiday };
        }
    }
    let next = mcx_session(trading_day(today + 1, 1)).map_or(0, |s| s.0);
    Clock { mcx: false, world: world_open(ms), turns: next, holiday }
}

// ---------- reading the lists ----------

#[derive(Deserialize)]
struct Upstox {
    status: String,
    data: Vec<UpstoxDay>,
}

#[derive(Deserialize)]
struct UpstoxDay {
    date: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    closed_exchanges: Vec<String>,
    #[serde(default)]
    open_exchanges: Vec<UpstoxOpen>,
}

#[derive(Deserialize)]
struct UpstoxOpen {
    exchange: String,
    start_time: i64,
    end_time: i64,
}

#[derive(Deserialize)]
struct ZerodhaDay {
    title: String,
    date: String,
    #[serde(default)]
    holiday_properties: Vec<String>,
}

async fn text(a: &A, url: &str) -> anyhow::Result<String> {
    let res = a.http.get(url).header("User-Agent", USER_AGENT).header("Accept", "application/json, text/calendar, */*").timeout(Duration::from_secs(20)).send().await?.error_for_status()?;
    Ok(String::from_utf8_lossy(&super::market::read_up_to(res, 8 << 20).await?).into_owned())
}

/// upstox_days are the days MCX does not hold its usual session, with the one it holds.
fn upstox_days(body: &str) -> anyhow::Result<Vec<MarketDay>> {
    let list: Upstox = serde_json::from_str(body)?;
    if list.status != "success" {
        anyhow::bail!("answered {}", list.status);
    }
    let mut out = Vec::new();
    for h in list.data {
        let Some(day) = day_number(&h.date) else { continue };
        let name = h.description.trim().chars().take(80).collect::<String>();
        if h.closed_exchanges.iter().any(|e| e == MCX) {
            out.push(MarketDay { ex: MCX.into(), day, name, closed: true, from: 0, to: 0 });
            continue;
        }
        let Some(o) = h.open_exchanges.iter().find(|e| e.exchange == MCX) else { continue };
        let at = |ms: i64| (ms - ms_at(day, 0)).div_euclid(60_000).clamp(0, 24 * 60);
        let (from, to) = (at(o.start_time), at(o.end_time));
        // A settlement holiday (the banks' alone) trades as any day does.
        let usual = from <= OPEN && to >= mcx_close(day) && !matches!(weekday(day), 0 | 6);
        if to > from && !usual {
            out.push(MarketDay { ex: MCX.into(), day, name, closed: false, from, to });
        }
    }
    Ok(out)
}

/// zerodha_days are the same from Zerodha's list: MCX is shut on the days that name it, and opens for the evening on the
/// share market's other holidays.
fn zerodha_days(body: &str) -> anyhow::Result<Vec<MarketDay>> {
    let list: Vec<ZerodhaDay> = serde_json::from_str(body)?;
    let mut out = Vec::new();
    for h in list {
        let Some(day) = h.date.get(..10).and_then(day_number) else { continue };
        let has = |p: &str| h.holiday_properties.iter().any(|x| x == p);
        // The Diwali session's hour is not in this list; its day is a Sunday or an evening like the rest.
        if !has("trading") || h.title.contains("Muhurat") {
            continue;
        }
        let closed = has("mcx");
        let name = h.title.trim().chars().take(80).collect::<String>();
        if closed || !matches!(weekday(day), 0 | 6) {
            out.push(MarketDay { ex: MCX.into(), day, name, closed, from: if closed { 0 } else { EVENING }, to: if closed { 0 } else { mcx_close(day) } });
        }
    }
    Ok(out)
}

/// world_days are a country's public holidays out of its Google calendar. For New York (COMEX) only the days that change
/// its hours are kept, the ones it stays shut on marked closed.
fn world_days(ex: &str, ics: &str) -> Vec<MarketDay> {
    // A long line goes on in the next one, which starts with a space.
    let ics = ics.replace("\r\n ", "").replace("\n ", "");
    let mut out = Vec::new();
    for ev in ics.split("BEGIN:VEVENT").skip(1) {
        let field = |key: &str| ev.lines().find(|l| l.starts_with(key)).and_then(|l| l.split_once(':')).map(|x| x.1.trim().replace("\\,", ",")).unwrap_or_default();
        let (at, name, about) = (field("DTSTART"), field("SUMMARY"), field("DESCRIPTION"));
        if at.len() < 8 || !at.as_bytes()[..8].iter().all(u8::is_ascii_digit) || !about.starts_with("Public holiday") || name.contains("half-day") {
            continue;
        }
        let Some(day) = day_number(&format!("{}-{}-{}", &at[..4], &at[4..6], &at[6..8])) else { continue };
        let has = |w: &str| name.contains(w);
        let mut closed = true;
        if ex == COMEX {
            // The substitute of a New Year's Day on a Saturday is the last day of the old year, which trades.
            if has("New Year") && has("substitute") {
                continue;
            }
            closed = has("New Year") || has("Christmas") || has("Good Friday");
            let early = ["Martin Luther King", "Presidents", "Memorial Day", "Juneteenth", "Independence Day", "Labor Day", "Thanksgiving"].iter().any(|w| has(w));
            if !closed && !early {
                continue;
            }
        }
        out.push(MarketDay { ex: ex.into(), day, name: name.chars().take(80).collect(), closed, from: 0, to: 0 });
    }
    if ex == COMEX {
        // Good Friday is no public holiday in the USA, but no metal trades on it.
        let years: HashSet<i32> = out.iter().map(|d| ymd_of_day(d.day).0).collect();
        out.extend(years.into_iter().map(|y| MarketDay { ex: ex.into(), day: good_friday(y), name: "Good Friday".into(), closed: true, from: 0, to: 0 }));
    }
    out
}

/// keep stores a market's days, and lets go of the ones of the same years its list no longer has (a moon festival's date
/// is moved when the moon is seen).
async fn keep(a: &A, ex: &str, src: &str, list: &[MarketDay]) -> anyhow::Result<()> {
    let col = a.pop.collection("market_days");
    let years: HashSet<i32> = list.iter().map(|d| ymd_of_day(d.day).0).collect();
    let mut ids: Vec<String> = Vec::with_capacity(list.len());
    for d in list {
        let id = format!("{ex}:{}", day_string(d.day));
        let mut set = doc! {"ex": ex, "day": day_string(d.day), "name": &d.name, "closed": d.closed, "src": src, "at": now().bson()};
        let mut unset = Document::new();
        for (k, v) in [("from", d.from), ("to", d.to)] {
            if v > 0 {
                set.insert(k, v);
            } else {
                unset.insert(k, "");
            }
        }
        let mut update = doc! {"$set": set};
        if !unset.is_empty() {
            update.insert("$unset", unset);
        }
        col.upsert_one(doc! {"_id": &id}, update).await?;
        ids.push(id);
    }
    for y in years {
        col.delete_many(doc! {"ex": ex, "day": {"$gte": format!("{y}-01-01"), "$lte": format!("{y}-12-31")}, "_id": {"$nin": &ids}}).await?;
    }
    Ok(())
}

/// refresh reads every market's list again, once a day (deepdive.rs round). A list that does not answer leaves what was
/// read before.
pub async fn refresh(a: &A) {
    let (year, _, _) = ymd_of_day(today_number());
    let mut mcx: Option<(&str, Vec<MarketDay>)> = None;
    for (src, url) in [("upstox", UPSTOX), ("zerodha", ZERODHA)] {
        // The second list knows no hours, so it is only asked for a year nothing is known of.
        if src == "zerodha" && listed(year) {
            break;
        }
        let read = match text(a, url).await {
            Ok(body) => if src == "upstox" { upstox_days(&body) } else { zerodha_days(&body) },
            Err(e) => Err(e),
        };
        match read {
            // A few days are not a year's list, nor is last year's this one's.
            Ok(list) if list.iter().filter(|d| ymd_of_day(d.day).0 == year).count() >= 8 => {
                mcx = Some((src, list));
                break;
            }
            Ok(list) => tracing::warn!("market days: {src} lists {} days, too few of {year}", list.len()),
            Err(e) => tracing::warn!("market days: {src}: {e}"),
        }
    }
    if let Some((src, list)) = mcx {
        if let Err(e) = keep(a, MCX, src, &list).await {
            tracing::warn!("market days: keeping MCX's: {e}");
        }
    }
    let window = (today_number() - 800)..(today_number() + 800);
    for (ex, url) in WORLD {
        match text(a, url).await {
            Ok(ics) => {
                let list: Vec<MarketDay> = world_days(ex, &ics).into_iter().filter(|d| window.contains(&d.day)).collect();
                if list.len() >= 5 {
                    if let Err(e) = keep(a, ex, "google", &list).await {
                        tracing::warn!("market days: keeping {ex}'s: {e}");
                    }
                }
            }
            Err(e) => tracing::warn!("market days: {ex}: {e}"),
        }
    }
    load(a).await;
}

/// load puts the kept days into RAM.
pub async fn load(a: &A) {
    let rows = match a.pop.collection("market_days").find(doc! {}, FindOpts::new()).await {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!("market days: {e}");
            return;
        }
    };
    let mut book = Book::default();
    for d in rows {
        let Some(day) = d.get_str("day").ok().and_then(day_number) else { continue };
        let ex = d.get_str("ex").unwrap_or_default().to_string();
        let int = |k: &str| crate::general::util::bson_i64(d.get(k));
        if ex == MCX {
            book.years.insert(ymd_of_day(day).0);
        }
        book.days.insert((ex.clone(), day), MarketDay { ex, day, name: d.get_str("name").unwrap_or_default().into(), closed: d.get_bool("closed").unwrap_or(false), from: int("from"), to: int("to") });
    }
    *DAYS.write() = book;
}
