//! The news, in the first layer and the second (v1.76 in the Deep Dive; its own file, every hour and in five time frames
//! since v1.85). The same for every company, so none of it has a tid, by design.
//!
//!   news        (statistics data) _id (a hash of the link), title, src, link, region (india or global), topic (gold,
//!               silver, market, business, politics, world), day (IST), at, words (every word of the headline and every
//!               two-word phrase, the paper's own name left out): headlines read every hour, of bullion and of the whole
//!               market, business and politics, in India and the world. Kept 400 days.
//!   news_model  (statistics relations) _id "GOLD" or "SILVER" for the next day, "GOLD:1h" and so on for the other time
//!               frames: words [{w, x, n}] (each word's weight x: how much MCX's move after the news it was in was above
//!               or below the usual one, in percent, drawn toward a starting guess while it is seldom seen), topics
//!               [{r, t, n, hits, checked, gain}], days (the news periods learned from), base (the usual move), usual
//!               (its usual size), hit and checked (below), slope, at. Worked out once a day from every headline.
//!
//! How a weight is learned. Every headline is set against MCX's price at the end of the hour (or day) it came out in, and
//! what the price did in the time frame after: 1 and 4 trading hours, the next trading day, 3 of them, and 5 (a week).
//! News that comes while MCX is shut is set against the last price before. A word counts once in a period, however many
//! headlines held it. A move is counted up to three times the usual one, so that one crash does not become the weight of
//! every word in that day's papers.
//!
//! How it is checked. The periods are walked in order: each is scored by what the ones before it had taught, compared with
//! the move that followed, and only then learned from. So the hit rate is that of a prediction, not of a memory.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::LazyLock;
use std::time::Duration;

use bson::{doc, Bson, Document};
use chrono::{DateTime, Utc};
use regex::Regex;
use rustc_hash::{FxHashMap, FxHasher};
use sha2::{Digest, Sha256};

use crate::db::{FindOpts, WriteModel};
use crate::general::book::{day_string, today_number};
use crate::general::util::{ist, now};
use crate::general::A;

const USER_AGENT: &str = crate::commodities::mcx::MCX_USER_AGENT;

/// FEEDS are the news read every hour: region, topic and the address of the public news feed. Bullion and MCX first,
/// then the whole market, business and politics of India and the world: every headline's words are indexed and weighed,
/// so news that is not about gold (a war, an election, a budget, the dollar) still counts as far as it moved the price.
const FEEDS: [(&str, &str, &str); 24] = [
    ("india", "gold", "https://news.google.com/rss/search?q=gold+price+india&hl=en-IN&gl=IN&ceid=IN:en"),
    ("india", "gold", "https://news.google.com/rss/search?q=MCX+gold&hl=en-IN&gl=IN&ceid=IN:en"),
    ("india", "silver", "https://news.google.com/rss/search?q=silver+price+india&hl=en-IN&gl=IN&ceid=IN:en"),
    ("india", "market", "https://news.google.com/rss/search?q=MCX+commodity+market&hl=en-IN&gl=IN&ceid=IN:en"),
    ("india", "market", "https://news.google.com/rss/search?q=sensex+nifty+stock+market&hl=en-IN&gl=IN&ceid=IN:en"),
    ("india", "market", "https://news.google.com/rss/search?q=rupee+RBI+inflation&hl=en-IN&gl=IN&ceid=IN:en"),
    ("india", "business", "https://news.google.com/rss/headlines/section/topic/BUSINESS?hl=en-IN&gl=IN&ceid=IN:en"),
    ("india", "business", "https://news.google.com/rss/search?q=india+economy+budget+GST&hl=en-IN&gl=IN&ceid=IN:en"),
    ("india", "politics", "https://news.google.com/rss/headlines/section/topic/NATION?hl=en-IN&gl=IN&ceid=IN:en"),
    ("india", "politics", "https://news.google.com/rss/search?q=india+government+election+policy&hl=en-IN&gl=IN&ceid=IN:en"),
    ("india", "politics", "https://news.google.com/rss/search?q=gold+silver+import+duty&hl=en-IN&gl=IN&ceid=IN:en"),
    ("india", "world", "https://news.google.com/rss/headlines/section/topic/WORLD?hl=en-IN&gl=IN&ceid=IN:en"),
    ("global", "gold", "https://news.google.com/rss/search?q=gold+prices+comex&hl=en-US&gl=US&ceid=US:en"),
    ("global", "silver", "https://news.google.com/rss/search?q=silver+prices+comex&hl=en-US&gl=US&ceid=US:en"),
    ("global", "market", "https://news.google.com/rss/search?q=stock+market+wall+street&hl=en-US&gl=US&ceid=US:en"),
    ("global", "market", "https://news.google.com/rss/search?q=federal+reserve+dollar+inflation&hl=en-US&gl=US&ceid=US:en"),
    ("global", "market", "https://news.google.com/rss/search?q=oil+prices+opec&hl=en-US&gl=US&ceid=US:en"),
    ("global", "market", "https://news.google.com/rss/search?q=bond+yields+treasury&hl=en-US&gl=US&ceid=US:en"),
    ("global", "business", "https://news.google.com/rss/headlines/section/topic/BUSINESS?hl=en-US&gl=US&ceid=US:en"),
    ("global", "business", "https://news.google.com/rss/search?q=world+economy+recession+tariffs&hl=en-US&gl=US&ceid=US:en"),
    ("global", "politics", "https://news.google.com/rss/headlines/section/topic/NATION?hl=en-US&gl=US&ceid=US:en"),
    ("global", "politics", "https://news.google.com/rss/search?q=geopolitical+tension+war+sanctions&hl=en-US&gl=US&ceid=US:en"),
    ("global", "world", "https://news.google.com/rss/headlines/section/topic/WORLD?hl=en-US&gl=US&ceid=US:en"),
    ("global", "world", "https://news.google.com/rss/search?q=china+economy+trade&hl=en-US&gl=US&ceid=US:en"),
];

static ITEM_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<item>(.*?)</item>").expect("regex"));
static TAG_RE: LazyLock<HashMap<&'static str, Regex>> = LazyLock::new(|| {
    ["title", "link", "pubDate", "source"].into_iter().map(|t| (t, Regex::new(&format!(r"(?s)<{t}[^>]*>(.*?)</{t}>")).expect("regex"))).collect()
});

/// PRIOR is each word's starting weight (the next-day move it points to, in percent) before the shop's market has
/// shown its own: what moves bullion as generally understood. The data then draws each away from it.
const PRIOR: [(&str, f64); 52] = [
    ("rate cut", 0.4), ("cut", 0.1), ("war", 0.3), ("tension", 0.3), ("tensions", 0.3), ("geopolitical", 0.3), ("safe haven", 0.4),
    ("haven", 0.3), ("inflation", 0.2), ("weak dollar", 0.3), ("dollar weaken", 0.3), ("rally", 0.3), ("surge", 0.3), ("record", 0.2),
    ("high", 0.15), ("rise", 0.2), ("gain", 0.2), ("jump", 0.3), ("soar", 0.3), ("buying", 0.2), ("demand", 0.15), ("stimulus", 0.2),
    ("recession", 0.2), ("crisis", 0.3), ("uncertainty", 0.2), ("duty hike", 0.3), ("central bank", 0.1), ("conflict", 0.3),
    ("sanction", 0.2), ("attack", 0.3), ("hike", -0.2), ("rate hike", -0.4), ("strong dollar", -0.3), ("dollar strengthen", -0.3),
    ("selloff", -0.3), ("sell", -0.1), ("slump", -0.3), ("fall", -0.2), ("drop", -0.2), ("plunge", -0.4), ("decline", -0.2),
    ("profit booking", -0.3), ("ceasefire", -0.3), ("peace", -0.2), ("yield", -0.1), ("tumble", -0.3), ("low", -0.1),
    ("weak demand", -0.3), ("duty cut", -0.4), ("slip", -0.2), ("ease", -0.1), ("dip", -0.15),
];

/// SHRINK is how many periods a word's own record counts as much as its starting weight.
const SHRINK: f64 = 4.0;
/// TELLING is how many of a headline's words say what it says: the ones weighed most, either way (the many words that say
/// little would otherwise wash every headline out to nothing).
const TELLING: usize = 5;
/// LEARN_FIRST is how many periods are only learned from before the weights are checked against what follows.
const LEARN_FIRST: usize = 10;

/// Frame is how far after the news the price is looked at.
pub struct Frame {
    /// the end of its model's _id; blank for the next day, the one the Deep Dive has always read
    pub id: &'static str,
    pub name: &'static str,
    /// counted in the hours MCX traded, else in its days
    hours: bool,
    steps: usize,
}

pub const FRAMES: [Frame; 5] = [
    Frame { id: "1h", name: "1 hour", hours: true, steps: 1 },
    Frame { id: "4h", name: "4 hours", hours: true, steps: 4 },
    Frame { id: "", name: "1 day", hours: false, steps: 1 },
    Frame { id: "3d", name: "3 days", hours: false, steps: 3 },
    Frame { id: "7d", name: "1 week", hours: false, steps: 5 },
];
/// NEXT_DAY is the place of the next day among them: the starting weights are its moves.
const NEXT_DAY: usize = 2;
const SYMS: [&str; 2] = ["GOLD", "SILVER"];
const LEARNERS: usize = SYMS.len() * FRAMES.len();

fn model_id(sym: &str, frame: &str) -> String {
    if frame.is_empty() { sym.to_string() } else { format!("{sym}:{frame}") }
}

// ---------- reading ----------

/// decode turns a feed's text into plain words: its CDATA, entities and tags gone.
fn decode(s: &str) -> String {
    let s = s.trim().trim_start_matches("<![CDATA[").trim_end_matches("]]>");
    let s = s.replace("&amp;", "&").replace("&quot;", "\"").replace("&#39;", "'").replace("&apos;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&nbsp;", " ");
    static TAGS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]+>").expect("regex"));
    TAGS.replace_all(&s, " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// stem cuts a plural or a third-person s: "falls" is "fall", "rallies" "rally", "crashes" "crash".
fn stem(w: &str) -> String {
    if w.len() > 4 && w.ends_with("ies") {
        return format!("{}y", &w[..w.len() - 3]);
    }
    if w.len() > 4 && ["shes", "ches", "sses", "xes"].iter().any(|e| w.ends_with(e)) {
        return w[..w.len() - 2].to_string();
    }
    if w.len() > 3 && w.ends_with('s') && !w.ends_with("ss") {
        return w[..w.len() - 1].to_string();
    }
    w.to_string()
}

/// words_of indexes every word of a headline (a bare number is no word) and every two-word phrase ("rate cut"), each
/// once. No word is left out by a list: what a word says is learned from the price moves that followed it, and a word
/// that is in every headline ("the", "gold") learns a weight of about nothing.
fn words_of(title: &str) -> Vec<String> {
    let raw: Vec<String> = title.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().any(char::is_alphabetic)).map(stem).collect();
    let mut out: Vec<String> = Vec::new();
    for w in &raw {
        if !out.contains(w) {
            out.push(w.clone());
        }
    }
    for p in raw.windows(2) {
        let pair = format!("{} {}", p[0], p[1]);
        if !out.contains(&pair) {
            out.push(pair);
        }
    }
    out.truncate(80);
    out
}

/// bare is a headline without the paper's name, which the feed writes at its end ("… - Reuters"), at times after the
/// paper's own ("… | Daily Sabah - Daily Sabah"): a paper is no news. A name with no mark before it is part of the news
/// ("a fee to fund BBC - BBC").
fn bare<'a>(title: &'a str, src: &str) -> &'a str {
    const MARKS: [char; 3] = ['-', '–', '|'];
    let mut t = title;
    while let Some(cut) = t.strip_suffix(src).map(str::trim_end).filter(|c| !src.is_empty() && c.len() >= 12 && c.ends_with(MARKS)) {
        t = cut.trim_end_matches([' ', '-', '–', '|']);
    }
    t
}

/// HOLLOW are words that say nothing by themselves, and the calendar's: they are weighed like all the others, but a list
/// of telling words leaves them out, and the phrases they stand in ("of union", "gold at").
const HOLLOW: &str = " the an of in on at to by for from with into onto over under after before amid among between near about against vs via per \
    is are was be been being has have had will would can could may might shall should do doe did not no nor and or but if than then so as \
    that this these those there here it its re ve ll they we you he she our your their his her who what why how when where which \
    say said tell told get got go went make made take took see seen know come still yet again further all any every each more most much many some other just also even thi versu alway plu new \
    one two three four five first second new latest live today tomorrow yesterday now day week month year time hour check key big top \
    monday tuesday wednesday thursday friday saturday sunday january february march april june july august september october november december jan feb mar apr jun jul aug sep sept oct nov dec ";

/// tells says whether a word or phrase means something on its own.
pub fn tells(word: &str) -> bool {
    word.split(' ').all(|w| w.len() > 1 && !HOLLOW.contains(&format!(" {w} ")))
}

/// MAX_FEED is as much of a feed's reply as is read: a hundred headlines are far under it.
const MAX_FEED: usize = 4 << 20;

/// read reads the news feeds and keeps the headlines not kept yet; headlines over 400 days old go.
pub async fn read(a: &A) -> anyhow::Result<usize> {
    let mut kept = 0usize;
    let mut silent: Vec<String> = Vec::new();
    let col = a.pop.collection("news");
    for (region, topic, url) in FEEDS {
        // A site that is down is left alone for the rest of its feeds, instead of waiting for each of them in turn.
        let site = url.split('/').nth(2).unwrap_or(url);
        let got = async {
            let asked = a.http.get(url).header("User-Agent", USER_AGENT).timeout(Duration::from_secs(20));
            let mut r = crate::general::breaker::call(site, asked).await?.error_for_status().map_err(|e| e.without_url())?;
            let mut raw: Vec<u8> = Vec::new();
            while let Some(part) = r.chunk().await.map_err(|e| e.without_url())? {
                raw.extend_from_slice(&part);
                if raw.len() > MAX_FEED {
                    break;
                }
            }
            Ok::<_, anyhow::Error>(String::from_utf8_lossy(&raw).into_owned())
        };
        let text = match got.await {
            Ok(t) => t,
            Err(e) => {
                silent.push(format!("{region} {topic}: {e}"));
                continue;
            }
        };
        let mut items: Vec<(String, Document)> = Vec::new();
        for item in ITEM_RE.captures_iter(&text).take(100) {
            let body = &item[1];
            let get = |t: &str| TAG_RE.get(t).and_then(|re| re.captures(body)).map(|c| decode(&c[1])).unwrap_or_default();
            let (title, link, src) = (get("title"), get("link"), get("source"));
            if !(10..=500).contains(&title.len()) || src.len() > 200 || link.len() > 2000 || !link.starts_with("http") {
                continue;
            }
            let at: DateTime<Utc> = DateTime::parse_from_rfc2822(&get("pubDate")).map(|t| t.with_timezone(&Utc)).unwrap_or_else(|_| Utc::now());
            let day = at.with_timezone(&ist()).format("%Y-%m-%d").to_string();
            let id = hex::encode(&Sha256::digest(link.as_bytes())[..12]);
            let words: Vec<Bson> = words_of(bare(&title, &src)).into_iter().map(Bson::String).collect();
            items.push((id, doc! {"title": &title, "src": &src, "link": &link, "region": region, "topic": topic, "day": &day, "at": bson::DateTime::from_millis(at.timestamp_millis()), "words": words}));
        }
        // Read every hour, most of a feed is what it held an hour ago: only what is new is written.
        let ids: Vec<&str> = items.iter().map(|x| x.0.as_str()).collect();
        let held: HashSet<String> = col.find(doc! {"_id": {"$in": ids}}, FindOpts::new().projection(doc! {"_id": 1})).await?.iter().filter_map(|d| d.get_str("_id").ok().map(String::from)).collect();
        for (id, set) in items.into_iter().filter(|x| !held.contains(&x.0)) {
            match col.update_one_opts(doc! {"_id": &id}, doc! {"$setOnInsert": set}, crate::db::UpdateOpts::upsert()).await {
                Ok(r) if r.upserted > 0 => kept += 1,
                Ok(_) => {}
                Err(e) => tracing::warn!("news store: {e}"),
            }
        }
    }
    if !silent.is_empty() {
        tracing::warn!("market news: {} of {} feeds did not answer ({})", silent.len(), FEEDS.len(), silent[0]);
    }
    let old = Utc::now() - chrono::Duration::days(400);
    let _ = col.delete_many(doc! {"day": {"$lt": old.with_timezone(&ist()).format("%Y-%m-%d").to_string()}}).await;
    Ok(kept)
}

// ---------- learning ----------

/// Bars are a contract's prices in order: the number of the hour (or the day) each belongs to, and the last price in it.
type Bars = Vec<(i64, f64)>;

/// GAP is how old the last price before a headline may be, and how long a pause a time frame may hold beside its own
/// length: a weekend with a holiday on each side.
const GAP_HOURS: i64 = 120;
const GAP_DAYS: i64 = 5;

fn base_of(bars: &Bars, key: i64, gap: i64) -> Option<usize> {
    let i = bars.partition_point(|b| b.0 <= key).checked_sub(1)?;
    (key - bars[i].0 <= gap).then_some(i)
}

/// move_after is the price's move, in percent, from a bar to the one some steps on.
fn move_after(bars: &Bars, i: usize, steps: usize, gap: i64) -> Option<f64> {
    let (from, to) = (bars.get(i)?, bars.get(i + steps)?);
    (to.0 - from.0 <= gap + steps as i64 && from.1 > 0.0).then(|| (to.1 / from.1 - 1.0) * 100.0)
}

/// Word is what each learner (a contract and a time frame) has seen of a word: the moves after it, summed, and in how
/// many periods it was.
#[derive(Default, Clone)]
struct Word {
    sum: [f32; LEARNERS],
    n: [u16; LEARNERS],
}

/// Line is a headline while it is learned from: which topic it is of, and its words by hash (a year's words and phrases
/// are a million strings; only the ones kept in the end need their letters).
struct Line {
    topic: usize,
    words: Vec<(u64, Box<str>)>,
}

#[derive(Default, Clone, Copy)]
struct TopicTally {
    n: usize,
    checked: usize,
    hits: usize,
    gain: f64,
}

/// Learner walks one contract's news in one time frame.
#[derive(Default)]
struct Learner {
    /// the usual move, its usual size, and the most a move counts
    base: f64,
    usual: f64,
    cap: f64,
    /// how large this frame's moves are against the next day's, which the starting weights are for
    prior_x: f64,
    /// the period being gathered: the bar its headlines are set against, and the headlines
    at: Option<usize>,
    lines: Vec<std::sync::Arc<Line>>,
    periods: usize,
    checked: usize,
    hits: usize,
    /// the score's products with itself and with the move, for how much of a score came true
    ss: f64,
    sm: f64,
    topics: Vec<TopicTally>,
}

/// Lesson is everything learned in one walk over the news.
struct Lesson {
    words: FxHashMap<u64, Word>,
    names: FxHashMap<u64, Box<str>>,
    prior: FxHashMap<u64, f64>,
    learners: Vec<Learner>,
}

fn hash_of(w: &str) -> u64 {
    let mut h = FxHasher::default();
    w.hash(&mut h);
    h.finish()
}

/// said is what a headline says by its most telling words: their weights' average.
fn said(mut weights: Vec<f64>) -> f64 {
    if weights.is_empty() {
        return 0.0;
    }
    weights.sort_by(|x, y| y.abs().total_cmp(&x.abs()));
    weights.truncate(TELLING);
    weights.iter().sum::<f64>() / weights.len() as f64
}

impl Lesson {
    /// weight is what a learner knows of a word so far; None of one it has hardly seen and nothing is known of.
    fn weight(&self, l: usize, h: u64) -> Option<f64> {
        let p = self.prior.get(&h).copied().unwrap_or(0.0) * self.learners[l].prior_x;
        let (s, n) = self.words.get(&h).map_or((0.0, 0), |w| (f64::from(w.sum[l]), w.n[l]));
        (n >= 2 || p != 0.0).then(|| (s + p * SHRINK) / (f64::from(n) + SHRINK))
    }

    /// close ends a learner's period: it is scored by what the ones before it taught, checked against the move that
    /// followed, and then learned from. A period whose move is not known yet teaches nothing.
    fn close(&mut self, l: usize, bars: &Bars, steps: usize, gap: i64) {
        let lines = std::mem::take(&mut self.learners[l].lines);
        let Some(m) = self.learners[l].at.take().and_then(|i| move_after(bars, i, steps, gap)) else { return };
        if lines.is_empty() || self.learners[l].usual <= 0.0 {
            return;
        }
        let m = m.clamp(-self.learners[l].cap, self.learners[l].cap) - self.learners[l].base;
        let mut by_topic: FxHashMap<usize, (f64, usize)> = FxHashMap::default();
        let mut sum = 0.0;
        for line in &lines {
            let s = said(line.words.iter().filter_map(|(h, _)| self.weight(l, *h)).collect());
            sum += s;
            let t = by_topic.entry(line.topic).or_default();
            t.0 += s;
            t.1 += 1;
        }
        let score = sum / lines.len() as f64;
        let k = &mut self.learners[l];
        let telling = k.periods >= LEARN_FIRST && m.abs() >= k.usual * 0.1;
        if telling {
            k.checked += 1;
            k.hits += usize::from((score > 0.0) == (m > 0.0));
            k.ss += score * score;
            k.sm += score * m;
        }
        for (topic, (s, n)) in by_topic {
            if k.topics.len() <= topic {
                k.topics.resize(topic + 1, TopicTally::default());
            }
            let t = &mut k.topics[topic];
            t.n += 1;
            if telling {
                let s = s / n as f64;
                t.checked += 1;
                t.hits += usize::from((s > 0.0) == (m > 0.0));
                t.gain += m * s.signum();
            }
        }
        k.periods += 1;
        let mut seen: HashSet<u64, std::hash::BuildHasherDefault<FxHasher>> = HashSet::default();
        for line in &lines {
            for (h, w) in &line.words {
                if seen.insert(*h) {
                    let e = self.words.entry(*h).or_default();
                    e.sum[l] += m as f32;
                    e.n[l] = e.n[l].saturating_add(1);
                    if e.n[l] == 2 && !self.names.contains_key(h) {
                        self.names.insert(*h, w.clone());
                    }
                }
            }
        }
    }
}

/// hour_bars are a contract's hourly prices (market.rs mcx_ticks), and day_bars its daily closes, oldest first.
async fn hour_bars(a: &A, sym: &str, from: i32) -> Bars {
    let since = bson::DateTime::from_millis((i64::from(from) * 86_400 - 19_800) * 1000);
    let rows = a.db.collection("mcx_ticks").find(doc! {"sym": sym, "at": {"$gte": since}}, FindOpts::new().projection(doc! {"at": 1, "px": 1})).await.unwrap_or_default();
    let mut out: Bars = rows.iter().filter_map(|d| Some((d.get_datetime("at").ok()?.timestamp_millis().div_euclid(3_600_000), crate::general::util::bson_i64(d.get("px")) as f64))).filter(|b| b.1 > 0.0).collect();
    out.sort_by_key(|b| b.0);
    out
}

async fn day_bars(a: &A, sym: &str, from: i32) -> Bars {
    super::mcx_closes(a, sym, from).await.into_iter().map(|(d, c)| (i64::from(d), c as f64)).collect()
}

/// drop_papers takes the papers' names out of the words of the headlines kept before v1.85, a day at a time.
async fn drop_papers(a: &A, from: i32, today: i32) -> anyhow::Result<()> {
    let col = a.pop.collection("news");
    for d in from..=today {
        let mut writes: Vec<WriteModel> = Vec::new();
        for r in col.find(doc! {"day": day_string(d)}, FindOpts::new().projection(doc! {"title": 1, "src": 1})).await? {
            let (title, src) = (r.get_str("title").unwrap_or_default(), r.get_str("src").unwrap_or_default());
            let clean = bare(title, src);
            if clean.len() < title.len() {
                writes.push(WriteModel::UpdateOne { filter: doc! {"_id": r.get_str("_id").unwrap_or_default()}, update: doc! {"$set": {"words": words_of(clean)}}.into(), upsert: false, array_filters: Vec::new() });
            }
        }
        for chunk in writes.chunks(500) {
            col.bulk_write(chunk.to_vec(), false).await?;
        }
    }
    Ok(())
}

/// learn works every word's and topic's weight out for both contracts in every time frame, in one walk over the news, a
/// day at a time, so a year of headlines is never in memory at once.
pub async fn learn(a: &A) -> anyhow::Result<()> {
    let today = today_number();
    let from = today - 400;
    // Before the first lesson in every time frame, once.
    if matches!(a.rel.collection("news_model").count_limit(doc! {"_id": "GOLD:7d"}, 1).await, Ok(0)) {
        drop_papers(a, from, today).await?;
    }
    let mut bars: Vec<[Bars; 2]> = Vec::new();
    for sym in SYMS {
        bars.push([hour_bars(a, sym, from).await, day_bars(a, sym, from).await]);
    }
    let frame = |l: usize| (&FRAMES[l % FRAMES.len()], l / FRAMES.len());
    let bars_of = |l: usize| {
        let (f, sym) = frame(l);
        (&bars[sym][usize::from(!f.hours)], f.steps, if f.hours { GAP_HOURS } else { GAP_DAYS })
    };
    let mut learners: Vec<Learner> = Vec::with_capacity(LEARNERS);
    for l in 0..LEARNERS {
        let (b, steps, gap) = bars_of(l);
        let moves: Vec<f64> = (0..b.len()).filter_map(|i| move_after(b, i, steps, gap)).collect();
        let usual = moves.iter().map(|m| m.abs()).sum::<f64>() / moves.len().max(1) as f64;
        let cap = usual * 3.0;
        let base = moves.iter().map(|m| m.clamp(-cap, cap)).sum::<f64>() / moves.len().max(1) as f64;
        learners.push(Learner { base, usual, cap, ..Default::default() });
    }
    for l in 0..LEARNERS {
        let day = learners[l / FRAMES.len() * FRAMES.len() + NEXT_DAY].usual;
        learners[l].prior_x = if day > 0.0 { learners[l].usual / day } else { 1.0 };
    }
    let mut lesson = Lesson { words: FxHashMap::default(), names: FxHashMap::default(), prior: PRIOR.iter().map(|(w, x)| (hash_of(w), *x)).collect(), learners };
    let mut topics: Vec<(String, String)> = Vec::new();
    let news = a.pop.collection("news");
    for (i, d) in (from..=today).enumerate() {
        let mut rows = news.find(doc! {"day": day_string(d)}, FindOpts::new().projection(doc! {"words": 1, "region": 1, "topic": 1, "at": 1})).await?;
        rows.sort_by_key(|r| r.get_datetime("at").map(|t| t.timestamp_millis()).unwrap_or(0));
        for r in &rows {
            let key = (r.get_str("region").unwrap_or_default().to_string(), r.get_str("topic").unwrap_or_default().to_string());
            let topic = topics.iter().position(|t| *t == key).unwrap_or_else(|| {
                topics.push(key);
                topics.len() - 1
            });
            let hour = r.get_datetime("at").map(|t| t.timestamp_millis().div_euclid(3_600_000)).unwrap_or(i64::from(d) * 24);
            let words = r.get_array("words").map(|ws| ws.iter().filter_map(Bson::as_str).map(|w| (hash_of(w), Box::from(w))).collect()).unwrap_or_default();
            let line = std::sync::Arc::new(Line { topic, words });
            for l in 0..LEARNERS {
                let (b, steps, gap) = bars_of(l);
                let at = base_of(b, if frame(l).0.hours { hour } else { i64::from(d) }, gap);
                if at.is_none() {
                    continue;
                }
                if lesson.learners[l].at != at {
                    lesson.close(l, b, steps, gap);
                    lesson.learners[l].at = at;
                }
                lesson.learners[l].lines.push(line.clone());
            }
        }
        // A word seen in one period alone, a month ago or more, teaches nothing: it is let go.
        if i % 30 == 29 {
            let prior = &lesson.prior;
            lesson.words.retain(|h, w| prior.contains_key(h) || w.n.iter().any(|n| *n >= 2));
        }
    }
    for l in 0..LEARNERS {
        let (b, steps, gap) = bars_of(l);
        lesson.close(l, b, steps, gap);
    }
    let stamp = now();
    for l in 0..LEARNERS {
        let (f, sym) = frame(l);
        let k = &lesson.learners[l];
        if k.periods == 0 {
            continue;
        }
        let mut words: Vec<(&str, f64, u16)> = Vec::new();
        for (h, name) in &lesson.names {
            let n = lesson.words.get(h).map_or(0, |w| w.n[l]);
            if let (true, Some(x)) = (n >= 2, lesson.weight(l, *h)) {
                words.push((name, x, n));
            }
        }
        for (w, p) in PRIOR {
            if lesson.words.get(&hash_of(w)).is_none_or(|x| x.n[l] < 2) {
                words.push((w, p * k.prior_x, 0));
            }
        }
        let telling = |x: &(&str, f64, u16)| x.1.abs() * f64::from(x.2 + 1).sqrt();
        words.sort_by(|x, y| telling(y).total_cmp(&telling(x)));
        words.truncate(if f.id.is_empty() { 5000 } else { 3000 });
        let round = |x: f64| (x * 10000.0).round() / 10000.0;
        let list: Vec<Bson> = words.iter().map(|(w, x, n)| Bson::Document(doc! {"w": *w, "x": round(*x), "n": i64::from(*n)})).collect();
        let by_topic: Vec<Bson> = k.topics.iter().enumerate().filter(|(_, t)| t.n > 0).map(|(i, t)| {
            let (r, name) = &topics[i];
            Bson::Document(doc! {"r": r, "t": name, "n": t.n as i64, "checked": t.checked as i64, "hits": t.hits as i64, "gain": round(t.gain / t.checked.max(1) as f64)})
        }).collect();
        // How much of a score came true, drawn toward nothing while few periods were checked, and never more than all.
        let slope = if k.ss > 0.0 { (k.sm / k.ss * k.checked as f64 / (k.checked as f64 + 20.0)).clamp(0.0, 1.0) } else { 0.0 };
        let set = doc! {
            "sym": SYMS[sym], "frame": f.id, "words": list, "topics": by_topic, "days": k.periods as i64, "base": round(k.base), "usual": round(k.usual),
            "hit": if k.checked > 0 { k.hits as f64 / k.checked as f64 } else { 0.0 }, "checked": k.checked as i64, "slope": round(slope), "at": stamp.bson(),
        };
        a.rel.collection("news_model").upsert_one(doc! {"_id": model_id(SYMS[sym], f.id)}, doc! {"$set": set}).await?;
    }
    Ok(())
}

// ---------- what others read ----------

/// Topic is how one kind of news has gone with the price in a time frame: how often its way was the price's, and the
/// average move that way (its weight; below zero, the price went against it).
#[derive(Clone)]
pub struct Topic {
    pub region: String,
    pub topic: String,
    pub periods: i64,
    pub checked: i64,
    pub hits: i64,
    pub gain: f64,
}

/// Model is what was learned of a contract in a time frame.
#[derive(Default)]
pub struct Model {
    pub words: HashMap<String, (f64, usize)>,
    pub topics: Vec<Topic>,
    pub periods: usize,
    pub usual: f64,
    pub hit: f64,
    pub checked: usize,
    pub slope: f64,
    pub at: String,
}

impl Model {
    /// score is what a headline's words point to: the move after it, in percent, above or below the usual one.
    pub fn score(&self, words: &[String]) -> f64 {
        said(words.iter().filter_map(|w| self.words.get(w).map(|x| x.0)).collect())
    }
}

/// model reads what was learned of a contract in a time frame ("" for the next day); before the first lesson, the
/// starting weights alone.
pub async fn model(a: &A, sym: &str, frame: &str) -> Model {
    let mut out = Model::default();
    if let Ok(Some(m)) = a.rel.collection("news_model").find_one(doc! {"_id": model_id(sym, frame)}, FindOpts::new()).await {
        let (int, num) = (|d: &Document, k: &str| crate::general::util::bson_i64(d.get(k)), |d: &Document, k: &str| d.get_f64(k).unwrap_or(0.0));
        for w in m.get_array("words").into_iter().flatten().filter_map(Bson::as_document) {
            out.words.insert(w.get_str("w").unwrap_or_default().to_string(), (num(w, "x"), int(w, "n") as usize));
        }
        for t in m.get_array("topics").into_iter().flatten().filter_map(Bson::as_document) {
            let text = |k: &str| t.get_str(k).unwrap_or_default().to_string();
            out.topics.push(Topic { region: text("r"), topic: text("t"), periods: int(t, "n"), checked: int(t, "checked"), hits: int(t, "hits"), gain: num(t, "gain") });
        }
        out.periods = int(&m, "days") as usize;
        out.usual = num(&m, "usual");
        out.hit = num(&m, "hit");
        out.checked = int(&m, "checked") as usize;
        out.slope = num(&m, "slope");
        out.at = m.get_datetime("at").map(|t| t.to_chrono().to_rfc3339()).unwrap_or_default();
    }
    if out.words.is_empty() {
        out.words = PRIOR.iter().map(|(w, x)| (w.to_string(), (*x, 0))).collect();
    }
    out
}

/// Headline is one kept piece of news.
pub struct Headline {
    pub title: String,
    pub src: String,
    pub link: String,
    pub region: String,
    pub topic: String,
    pub day: String,
    pub at: i64,
    pub words: Vec<String>,
}

/// headlines are the news of some days, the newest first.
pub async fn headlines(a: &A, from: i32, to: i32, most: i64) -> Vec<Headline> {
    let start = |day: i32| bson::DateTime::from_millis((i64::from(day) * 86_400 - 19_800) * 1000);
    let q = doc! {"at": {"$gte": start(from), "$lt": start(to + 1)}};
    let rows = a.pop.collection("news").find(q, FindOpts::new().sort(doc! {"at": -1}).limit(most)).await.unwrap_or_default();
    rows.iter()
        .map(|d| {
            let text = |k: &str| d.get_str(k).unwrap_or_default().to_string();
            Headline {
                title: bare(&text("title"), &text("src")).to_string(),
                src: text("src"),
                link: text("link"),
                region: text("region"),
                topic: text("topic"),
                day: text("day"),
                at: d.get_datetime("at").map(|t| t.timestamp_millis()).unwrap_or(0),
                words: d.get_array("words").map(|w| w.iter().filter_map(Bson::as_str).map(String::from).collect()).unwrap_or_default(),
            }
        })
        .collect()
}
