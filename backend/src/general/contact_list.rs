//! The list of the Contacts page, 15 people at a time (v2.13): everyone a company has a number for, its customers, its
//! employees, the buyers on its retail bills and the contacts added there (contacts.rs), joined, searched and handed out
//! page by page here. Before, the page loaded all four whole, and joined and searched them itself.
//!
//! The joined list (Book) is held beside the lists it is made from (pages.rs), one for each set of lists a role may read: the
//! one of a role that opens no retail bills has no retail buyers in it. It is made anew once one of those lists changed, or
//! the contacts or their tags did (moved).
//!
//! A search finds the words typed anywhere in what is known of a person, and a number however it was written. It is read as
//! a sentence too: "silver wholesalers in Rajkot who give credit", "couriers not in Surat". A tag named in it counts as that
//! tag; any other word counts when somebody's tags, name, business, city, kind or notes hold it, in another form too
//! (wholesaler, wholesalers) or a letter off. Small words (who, give me) say nothing and are passed over; the others that
//! nobody has are told apart, for the page to say so. Everyone who answers all that counts is found. When nobody does,
//! those who answer the most of it are, the nearest first. No outside service is asked.

use std::cmp::Reverse;
use std::sync::{Arc, LazyLock, OnceLock};
use std::time::{Duration, Instant};

use bson::{doc, Bson, Document};
use regex::Regex;
use rustc_hash::{FxHashMap, FxHashSet};
use serde_json::{json, Value};

use super::contact_tags::{Tag, Tagged, MAX_TAGGED, MAX_TAGS};
use super::contacts::{Contact, MAX_CONTACTS};
use super::records_ext::gstr;
use super::util::{digits_of, new_id, phone_key};
use super::web::{biz, list_limit, ok, reply, Ctx, Res, E};
use super::{auth, guard, pages, related, A};
use crate::auth::can_read;
use crate::db::FindOpts;
use crate::kv::Op;

/// The list is made anew after this long, whatever Redis says of the contacts (version_key).
const AGAIN: Duration = Duration::from_secs(900);
/// The longest search, in characters.
const MAX_SEARCH: usize = 200;
/// How many words of one search are looked for a letter off when nobody has them as typed: each is compared with every word of
/// the company, of which a long list with long notes has a million.
const MAX_NEAR: usize = 6;

/// Words of a question that a name or a note may hold as well, where they would mean nothing: English, and Hindi and
/// Gujarati as they are typed in English letters.
static SMALL: LazyLock<FxHashSet<&'static str>> = LazyLock::new(|| {
    "a an and any all am are at be by can do does find for from get give gives giving has have having he her him his i in is it list \
     looking me my near need no of on or our please people person search she show some that the their them there they this to us want wants we what where \
     which who whom whose will with you your contact contacts number numbers someone everyone anybody \
     ka ke ki ko me mein se hai hain wala wale wali chahiye koi sab na ni nu ne ma thi che chhe vala mate joie"
        .split_whitespace()
        .collect()
});
/// Words that turn the next one round: who has it is left out.
const AGAINST: [&str; 9] = ["not", "without", "except", "excluding", "nahi", "nahin", "nathi", "sivay", "vagar"];

/// Kind is where a person of the list is from.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Customers,
    Employees,
    Retail,
    Added,
}

impl Kind {
    const ALL: [Kind; 4] = [Kind::Customers, Kind::Employees, Kind::Retail, Kind::Added];

    /// word names the kind in the page's tabs and in who a tag is on (contact_tags.rs).
    fn word(self) -> &'static str {
        match self {
            Kind::Customers => "customers",
            Kind::Employees => "employees",
            Kind::Retail => "retail",
            Kind::Added => "added",
        }
    }

    /// label is what the page calls one of them; a sentence finds people by it.
    fn label(self) -> &'static str {
        match self {
            Kind::Customers => "Customer",
            Kind::Employees => "Employee",
            Kind::Retail => "Retail buyer",
            Kind::Added => "Contact",
        }
    }
}

/// Person is one row of the list.
struct Person {
    kind: Kind,
    /// Their record's ID, their contact's, or a retail buyer's key (related.rs Buyer).
    id: String,
    name: String,
    business: String,
    /// What they are: a record's code, how many bills a buyer has, or what was written on the contact.
    about: String,
    phones: Vec<String>,
    email: String,
    address: String,
    city: String,
    state: String,
    notes: String,
    /// Their tags, by place in the book's.
    tags: Vec<usize>,
    /// In the list already as somebody else: the tab All leaves them out.
    known: bool,
}

impl Person {
    /// who names them for their tags: where they are from, and their ID there.
    fn who(&self) -> String {
        format!("{}:{}", self.kind.word(), self.id)
    }

    fn of_record(kind: Kind, d: &Document) -> Person {
        let phones = d.get_array("phones").ok().into_iter().flatten().filter_map(Bson::as_str).filter(|p| !p.is_empty()).map(String::from).collect();
        let text = |k: &str| gstr(d, k);
        Person {
            kind,
            id: text("_id"),
            name: text("name"),
            business: text("bus_n"),
            about: text("code"),
            phones,
            email: text("email"),
            address: text("addr"),
            city: text("city"),
            state: text("state"),
            notes: String::new(),
            tags: Vec::new(),
            known: false,
        }
    }
}

/// Book is a company's whole list by name, as one kind of role may read it.
pub(crate) struct Book {
    people: Vec<Person>,
    tags: Vec<Tag>,
    /// What a sentence is read against, made for the first one.
    words: OnceLock<Words>,
    /// What it was made from: the version of the contacts and their tags, and the change of the company's lists (Tenant::moved).
    version: Vec<u8>,
    moved: u64,
    made: Instant,
}

/// version_key holds the version of a company's contacts and their tags: a new random word with every change, by whichever
/// server made it, so each server knows whether the list in its RAM is still right. It outlasts AGAIN; missing, the version
/// is blank.
fn version_key(a: &A, tid: &str) -> String {
    format!("annexprime:{}:contacts:{tid}", a.cfg.database)
}
const VERSION_KEEP: Duration = Duration::from_secs(24 * 3600);

/// moved has every server make a company's list anew. contacts.rs and contact_tags.rs call it once a change is saved and
/// before they answer, so the page that asks right after its own save is shown it.
pub async fn moved(a: &A, tid: &str) {
    if let Err(e) = a.old.redis.one(Op::SetGet(version_key(a, tid), new_id().into_bytes(), VERSION_KEEP)).await {
        tracing::warn!("contacts of {tid}: the other servers were not told of a change: {e}");
    }
    pages::drop_people(tid).await;
}

/// book is the list as the role may read it: as held, or made now. Several asking at once make it once.
async fn book(a: &A, tid: &str, role: &str) -> Result<Arc<Book>, E> {
    let mut kinds = vec!["customers"];
    kinds.extend(["employees", "retail"].into_iter().filter(|k| can_read(role, k)));
    let mut t = pages::tenant(&a.old, tid, &kinds).await?;
    let moved = t.moved(&kinds);
    // The version is read before the contacts: a change saved in between has the list made once more, never missed. With
    // Redis away the list stays as it was.
    let version = a.old.redis.one(Op::Get(version_key(a, tid))).await.map(|v| v.bytes().unwrap_or_default()).ok();
    if let Some(b) = t.people(&kinds).filter(|b| b.moved == moved && b.made.elapsed() < AGAIN && version.as_ref().is_none_or(|v| *v == b.version)) {
        return Ok(b.clone());
    }
    let own = || doc! {"tid": tid};
    let (contacts, tags, tagged) = tokio::try_join!(
        async { a.db.collection("contacts").find_as::<Contact>(own(), FindOpts::new().limit(MAX_CONTACTS)).await },
        async { a.db.collection("contact_tags").find_as::<Tag>(own(), FindOpts::new().sort(doc! {"low": 1}).limit(MAX_TAGS)).await },
        async { a.db.collection("tagged_contacts").find_as::<Tagged>(own(), FindOpts::new().limit(MAX_TAGGED)).await },
    )?;
    let mut people = Vec::new();
    for kind in [Kind::Customers, Kind::Employees] {
        // The built-in Self employee is the company itself.
        people.extend(pages::list_of(&mut t, kind.word()).iter().filter(|d| gstr(d, "e_type") != "self").map(|d| Person::of_record(kind, d)));
    }
    let bills = pages::list_of(&mut t, "retail");
    let made = Book::new(people, &bills, contacts, tags, tagged, version.unwrap_or_default(), moved);
    let made = Arc::new(made);
    t.keep_people(kinds, made.clone());
    Ok(made)
}

impl Book {
    fn new(mut people: Vec<Person>, bills: &[Arc<Document>], contacts: Vec<Contact>, tags: Vec<Tag>, tagged: Vec<Tagged>, version: Vec<u8>, moved: u64) -> Book {
        // A retail buyer whose number is a customer's or an added contact's is that person, and so is an added contact whose
        // number is a customer's or an employee's: All lists each once.
        let keys = |phones: &[String]| phones.iter().map(|p| phone_key(p)).filter(|k| !k.is_empty()).collect::<Vec<_>>();
        let (mut reached, mut on_record): (FxHashSet<String>, FxHashSet<String>) = Default::default();
        for p in &people {
            if p.kind == Kind::Customers {
                reached.extend(keys(&p.phones));
            }
            on_record.extend(keys(&p.phones));
        }
        for x in &contacts {
            reached.extend(keys(&x.phones));
        }
        people.extend(related::buyers_of(bills, "").into_iter().map(|b| Person {
            kind: Kind::Retail,
            known: keys(&b.phones).iter().any(|k| reached.contains(k)),
            id: b.key,
            name: b.name,
            business: b.business,
            about: format!("{} bill{}", b.bills, if b.bills == 1 { "" } else { "s" }),
            phones: b.phones,
            email: String::new(),
            address: String::new(),
            city: b.city,
            state: b.state,
            notes: String::new(),
            tags: Vec::new(),
        }));
        people.extend(contacts.into_iter().map(|x| Person {
            kind: Kind::Added,
            known: keys(&x.phones).iter().any(|k| on_record.contains(k)),
            id: x.id,
            name: x.name,
            business: x.business_name,
            about: x.about,
            phones: x.phones,
            email: x.email,
            address: x.address,
            city: x.city,
            state: x.state,
            notes: x.notes,
            tags: Vec::new(),
        }));
        let at: FxHashMap<&str, usize> = tags.iter().enumerate().map(|(i, t)| (t.id.as_str(), i)).collect();
        let mut on: FxHashMap<String, Vec<usize>> = tagged.into_iter().map(|t| (t.who, t.tag_ids.iter().filter_map(|id| at.get(id.as_str()).copied()).collect())).collect();
        for p in &mut people {
            p.tags = on.remove(&p.who()).unwrap_or_default();
        }
        people.sort_by_cached_key(|p| (p.name.to_lowercase(), p.who()));
        Book { people, tags, words: OnceLock::new(), version, moved, made: Instant::now() }
    }

    /// text is what a search reads of a person, in small letters.
    fn text(&self, p: &Person) -> String {
        let mut words: Vec<&str> = vec![&p.name, &p.business, &p.about, &p.email, &p.address, &p.city, &p.state, &p.notes];
        words.extend(p.phones.iter().map(String::as_str));
        words.extend(p.tags.iter().map(|&i| self.tags[i].name.as_str()));
        words.join(" ").to_lowercase()
    }

    fn row(&self, p: &Person) -> Value {
        json!({
            "who": p.who(), "from": p.kind.word(), "id": p.id, "name": p.name, "businessName": p.business, "about": p.about, "phones": p.phones,
            "email": p.email, "address": p.address, "city": p.city, "state": p.state, "notes": p.notes,
            "tags": p.tags.iter().map(|&i| json!({ "id": self.tags[i].id, "name": self.tags[i].name })).collect::<Vec<_>>(),
        })
    }

    /// search is who answers what was typed, by their places in the list, and how a sentence was read, for the page to say
    /// so: what was looked for (used), what was left out (not), the words nobody has (unknown), and whether those found are
    /// only the nearest (near). Null when there is nothing to say.
    fn search(&self, typed: &str) -> (Vec<usize>, Value) {
        let typed = typed.trim().to_lowercase();
        let words: Vec<&str> = typed.split_whitespace().collect();
        if words.is_empty() {
            return ((0..self.people.len()).collect(), Value::Null);
        }
        // Words match anywhere in what is shown; a number typed with spaces or +91 finds the phone however it was written.
        let is_number = typed.chars().all(|c| c.is_ascii_digit() || c.is_whitespace() || "()+-".contains(c));
        let number = if is_number { digits_of(&typed) } else { String::new() };
        let has = |p: &str| digits_of(p).contains(&number) || (number.len() > 10 && phone_key(p) == phone_key(&number));
        let plain: Vec<usize> = (0..self.people.len())
            .filter(|&i| {
                let p = &self.people[i];
                (number.len() >= 3 && p.phones.iter().any(|x| has(x))) || {
                    let text = self.text(p);
                    words.iter().all(|w| text.contains(w))
                }
            })
            .collect();
        if is_number {
            return (plain, Value::Null);
        }
        let read = self.words.get_or_init(|| Words::new(self)).read(&typed, self.people.len());
        // One word says itself what it was read as.
        let turned = !read.not.is_empty();
        let near = !read.whole && (plain.is_empty() || turned);
        let asked = if words.len() > 1 && (turned || !read.used.is_empty()) {
            let unknown: &[String] = if plain.is_empty() || turned { &read.unknown } else { &[] };
            json!({ "used": read.used, "not": read.not, "unknown": unknown, "near": near })
        } else {
            Value::Null
        };
        let places = if near || turned {
            read.places
        } else if !read.whole || (!read.unknown.is_empty() && !plain.is_empty()) {
            plain
        } else {
            let mut both = read.places;
            both.extend(plain);
            both.sort_unstable();
            both.dedup();
            both
        };
        (places, asked)
    }
}

/// Words is what a sentence is read against: who holds each word, by their places in the list, and who has each tag.
struct Words {
    holders: FxHashMap<String, Vec<usize>>,
    /// The longest first, so "silver chain" is that tag before it is "silver".
    tags: Vec<Named>,
}

/// Named is a tag as a sentence names it. Two that read the same (Wholesaler, Wholesalers) are one.
struct Named {
    name: String,
    words: Vec<String>,
    on: FxHashSet<usize>,
}

/// Read is what a sentence was read as and who answers it, the nearest first. whole: they answer all of it.
struct Read {
    places: Vec<usize>,
    used: Vec<String>,
    not: Vec<String>,
    unknown: Vec<String>,
    whole: bool,
}

fn tokens(s: &str) -> Vec<String> {
    static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{L}\p{M}\p{N}]+").expect("the pattern of a word"));
    let low = s.to_lowercase();
    WORD.find_iter(&low).map(|m| m.as_str().to_string()).collect()
}

/// stem is the part of an English word its forms share: wholesale, wholesaler and wholesalers are all wholesal. Three letters
/// stay at least.
fn stem(w: &str) -> String {
    if w.len() < 4 || !w.bytes().all(|b| b.is_ascii_lowercase()) {
        return w.to_string();
    }
    if let Some(s) = w.strip_suffix("ies").filter(|s| !s.ends_with(['a', 'e', 'i', 'o', 'u'])) {
        return format!("{s}y");
    }
    for end in ["ings", "ing", "ers", "er", "es", "ed", "s", "e"] {
        if let Some(s) = w.strip_suffix(end).filter(|s| s.len() >= 3 && !(end == "s" && s.ends_with('s'))) {
            return s.to_string();
        }
    }
    w.to_string()
}

/// one_off is whether one letter added, dropped or changed, or two beside each other swapped, makes a into b.
fn one_off(a: &str, b: &str) -> bool {
    // Both from their first different letter on. Nothing is copied, as this runs for every word of a company.
    let same: usize = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).map(|(x, _)| x.len_utf8()).sum();
    let (x, y) = (&a[same..], &b[same..]);
    let (mut p, mut q) = (x.chars(), y.chars());
    let (p1, q1) = (p.next(), q.next());
    if p.as_str() == q.as_str() || p.as_str() == y || x == q.as_str() {
        return true;
    }
    let (p2, q2) = (p.next(), q.next());
    p2.is_some() && q2.is_some() && p1 == q2 && p2 == q1 && p.as_str() == q.as_str()
}

impl Words {
    fn new(book: &Book) -> Words {
        // Every tag of the company is one, a tag that nobody has yet too: it finds nobody.
        let mut tags: Vec<Named> = Vec::new();
        let place: Vec<usize> = book
            .tags
            .iter()
            .map(|t| {
                let words: Vec<String> = tokens(&t.name).iter().map(|w| stem(w)).collect();
                tags.iter().position(|x| x.words == words).unwrap_or_else(|| {
                    tags.push(Named { name: t.name.clone(), words, on: FxHashSet::default() });
                    tags.len() - 1
                })
            })
            .collect();
        let mut holders: FxHashMap<String, Vec<usize>> = FxHashMap::default();
        for (i, p) in book.people.iter().enumerate() {
            let mut add = |w: String| {
                let on = holders.entry(w).or_default();
                if on.last() != Some(&i) {
                    on.push(i);
                }
            };
            let said = [p.name.as_str(), &p.business, &p.about, &p.address, &p.city, &p.state, p.kind.label(), &p.notes].join(" ");
            tokens(&said).iter().for_each(|w| add(stem(w)));
            for &t in &p.tags {
                let tag = &mut tags[place[t]];
                tag.words.iter().cloned().for_each(&mut add);
                tag.on.insert(i);
            }
        }
        tags.sort_by_key(|t| Reverse(t.words.len()));
        Words { holders, tags }
    }

    /// who holds a word: one being typed finds what starts with it, and one that finds nobody may be a letter off, for as many
    /// words of a search as near still allows.
    fn who(&self, word: &str, near: &mut usize) -> FxHashSet<usize> {
        let s = stem(word);
        let take = |test: &dyn Fn(&str) -> bool| -> FxHashSet<usize> { self.holders.iter().filter(|(w, _)| test(w)).flat_map(|(_, on)| on.iter().copied()).collect() };
        let long = word.chars().count() >= 3;
        if !long {
            return self.holders.get(&s).into_iter().flatten().copied().collect();
        }
        let on = take(&|w| w == s || w.starts_with(word));
        if !on.is_empty() || *near == 0 || s.chars().count() < 4 || s.bytes().any(|b| b.is_ascii_digit()) {
            return on;
        }
        *near -= 1;
        take(&|w| w.chars().count() >= 4 && one_off(&s, w))
    }

    /// all_of is who holds every one of these words.
    fn all_of(&self, words: &[String]) -> Vec<usize> {
        let lists: Vec<&[usize]> = words.iter().map(|w| self.holders.get(w).map(Vec::as_slice).unwrap_or_default()).collect();
        let Some((first, rest)) = lists.split_first() else { return Vec::new() };
        first.iter().copied().filter(|i| rest.iter().all(|l| l.binary_search(i).is_ok())).collect()
    }

    fn read(&self, sentence: &str, people: usize) -> Read {
        let words = tokens(sentence);
        let stems: Vec<String> = words.iter().map(|w| stem(w)).collect();
        let (mut want, mut not): (Vec<(String, FxHashSet<usize>)>, Vec<(String, FxHashSet<usize>)>) = Default::default();
        let mut unknown = Vec::new();
        let (mut at, mut turned, mut near) = (0, false, MAX_NEAR);
        while at < words.len() {
            if let Some(tag) = self.tags.iter().find(|t| !t.words.is_empty() && stems[at..].starts_with(&t.words)) {
                let mut on = tag.on.clone();
                if turned {
                    not.push((tag.name.clone(), on));
                } else {
                    // Those whose own words say the same without the tag count too: silver and chain apart, or in a business's name.
                    on.extend(self.all_of(&tag.words));
                    want.push((tag.name.clone(), on));
                }
                at += tag.words.len();
                turned = false;
                continue;
            }
            let word = &words[at];
            at += 1;
            if AGAINST.contains(&word.as_str()) {
                turned = true;
                continue;
            }
            if SMALL.contains(word.as_str()) {
                continue;
            }
            let on = self.who(word, &mut near);
            if on.is_empty() {
                unknown.push(word.clone());
                continue;
            }
            if turned { &mut not } else { &mut want }.push((word.clone(), on));
            turned = false;
        }
        let mut hits: FxHashMap<usize, usize> = FxHashMap::default();
        // "Not in Surat" alone is everyone else.
        if want.is_empty() && !not.is_empty() {
            hits.extend((0..people).map(|i| (i, 0)));
        }
        for i in want.iter().flat_map(|(_, on)| on) {
            *hits.entry(*i).or_default() += 1;
        }
        for i in not.iter().flat_map(|(_, on)| on) {
            hits.remove(i);
        }
        let best = hits.values().copied().max().unwrap_or(0);
        let whole = best == want.len();
        // Short of all of it, half is the least that is worth showing.
        let least = if whole { best } else { want.len().div_ceil(2).max(1) };
        let mut found: Vec<(usize, usize)> = hits.into_iter().filter(|(_, n)| *n >= least).collect();
        found.sort_unstable_by_key(|&(i, n)| (Reverse(n), i));
        let names = |x: Vec<(String, FxHashSet<usize>)>| x.into_iter().map(|(name, _)| name).collect();
        Read { places: found.into_iter().map(|(i, _)| i).collect(), used: names(want), not: names(not), unknown, whole }
    }
}

/// list_people: GET /api/contacts/list?tab=all|customers|employees|retail|added&q=&from=&limit= answers the people of a tab who
/// come after the first `from`, 15 of them unless limit (up to 100) says otherwise: `{data: [{who, from, id, name, …, tags}],
/// total, counts, added, everyone, asked}`. total is how many the tab has, counts how many each tab has, both of what was
/// searched for; added how many were added on the page, and everyone how many there are, whatever was searched for; asked is
/// how a sentence was read (Book::search).
/// With all=1, for the .vcf export, which only the root account makes: everyone with a number or an email, each once, saying
/// of each whether the tab and the search list them (on).
pub async fn list_people(a: A, c: Ctx) -> Res {
    let (tab, q) = (c.query_or("tab", "all"), c.query("q"));
    if q.chars().count() > MAX_SEARCH {
        return Err(biz("Search is too long").into());
    }
    let limit = list_limit(&c, 100)? as usize;
    let from: usize = c.query("from").parse().unwrap_or(0);
    let all = c.query("all") == "1";
    if all && !auth::is_root(c.actor()) {
        return Err(E::Http(403, "Only the root account exports contacts".into()).into());
    }
    let _seat = if all || !q.is_empty() { Some(guard::take_seat(&a).await?) } else { None };
    let book = book(&a, c.tenant(), &c.actor().role).await?;
    // A search reads everything known of everybody, so it runs apart from the threads that answer every company.
    let (places, asked) = if q.is_empty() {
        book.search(q)
    } else {
        let (book, q) = (book.clone(), q.to_string());
        tokio::task::spawn_blocking(move || book.search(&q)).await.map_err(|e| E::from(anyhow::Error::from(e)))?
    };
    // "new" is for the form of a customer, which takes a number from here: everyone who is not a customer yet.
    let listed = |i: usize, tab: &str| {
        let p = &book.people[i];
        match tab {
            "all" => !p.known,
            "new" => !p.known && p.kind != Kind::Customers,
            _ => p.kind.word() == tab,
        }
    };
    if all {
        let on: FxHashSet<usize> = places.into_iter().filter(|&i| listed(i, tab)).collect();
        let reachable = book.people.iter().enumerate().filter(|(_, p)| !p.known && (!p.phones.is_empty() || !p.email.is_empty()));
        let rows: Vec<Value> = reachable
            .map(|(i, p)| {
                let mut row = book.row(p);
                row["on"] = on.contains(&i).into();
                row
            })
            .collect();
        return ok(200, &format!("{} people", rows.len()), &rows);
    }
    let mut counts = serde_json::Map::new();
    for t in ["all", "new"].into_iter().chain(Kind::ALL.map(Kind::word)) {
        counts.insert(t.into(), places.iter().filter(|&&i| listed(i, t)).count().into());
    }
    let total = counts.get(tab).and_then(Value::as_u64).unwrap_or(0);
    let rows: Vec<Value> = places.iter().filter(|&&i| listed(i, tab)).skip(from).take(limit).map(|&i| book.row(&book.people[i])).collect();
    let added = book.people.iter().filter(|p| p.kind == Kind::Added).count();
    reply(200, &json!({ "message": format!("{total} people"), "data": rows, "total": total, "counts": counts, "added": added, "everyone": book.people.len(), "asked": asked }))
}

/// tags is a company's tags by name, each with how many of the people the role sees have it (contact_tags.rs).
pub async fn tags(a: &A, tid: &str, role: &str) -> Result<Vec<Value>, E> {
    let book = book(a, tid, role).await?;
    let mut people = vec![0usize; book.tags.len()];
    book.people.iter().flat_map(|p| &p.tags).for_each(|&i| people[i] += 1);
    Ok(book.tags.iter().zip(people).map(|(t, n)| json!({ "id": t.id, "name": t.name, "people": n })).collect())
}
