//! Contacts: the people and businesses a company wants to keep a number for who are none of its records (a courier, a
//! hallmarking centre, a repairer). The Contacts page shows these together with everyone the company already has
//! (customers, employees and the buyers on its retail bills, which the page reads from their own lists), so this module
//! keeps only the ones added there. Who may look at or change customers may do so with contacts.
//!
//! A phone's contacts come in from a .vcf file (import_contacts): the page reads the file and sends the people in it.
//! Somebody the company has already is brought up to date with what is new, a second number above all; the others are added.
//!
//! One number is one entry (v2.02): an Indian mobile number is kept as its ten digits, whatever was typed before them
//! (bare), and a number somebody in the list has is not added again (one_only). tidy_contacts does both to the contacts
//! from before.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use bson::{doc, Document};
use serde::Deserialize;
use serde_json::json;

use super::ledger::ch;
use super::store::{find_records, index_records, live_scope, records_by_id, save_record};
use super::util::{digits_of, new_id, now, phone_key, phone_keys, short_text, title_words};
use super::web::{biz, done, fail, ok, Ctx, Res, E};
use super::{audit, contact_tags, live, A};
use crate::db::FindOpts;
use crate::m::{to_doc, Time};
use crate::model;
use crate::ops::{valid_email, valid_phone};

/// The most contacts a company adds; the page holds them all, to search as one types.
const MAX_CONTACTS: i64 = 5000;
/// The most numbers one contact has, as many as a customer.
const MAX_PHONES: usize = 10;
/// The longest notes of a contact, in characters.
const MAX_NOTES: usize = 1000;
/// The most people one file brings at once.
const MAX_IMPORT: usize = 5000;

model! {
    /// Contact is one person or business added on the Contacts page. about says what they are to the company (Courier).
    pub struct Contact {
        id: String => "_id" o, "id";
        tenant_id: String => "tid" o, "-";
        name: String => "name" o, "name";
        business_name: String => "bus_n" o, "businessName";
        about: String => "about" o, "about";
        phones: Vec<String> => "phones" o, "phones";
        email: String => "email" o, "email";
        address: String => "addr" o, "address";
        city: String => "city" o, "city";
        state: String => "state" o, "state";
        notes: String => "notes" o, "notes";
        created_at: Time => "c_at" o, "createdAt";
        updated_at: Time => "u_at" o, "updatedAt";
    }
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct ContactIn {
    name: String,
    business_name: String,
    about: String,
    phones: Vec<String>,
    email: String,
    address: String,
    city: String,
    state: String,
    notes: String,
}

/// bare is an Indian mobile number as its ten digits alone, without the +91, 0091, 91 or 0 before them and without the
/// spaces in it, so one number is always written one way. Any other number, a landline or one abroad, stays as typed.
fn bare(p: &str) -> String {
    let d = digits_of(p);
    let before = match d.len() {
        10 => "",
        11 => "0",
        12 => "91",
        13 => "091",
        14 => "0091",
        _ => return p.to_string(),
    };
    // After a + comes a country, and only 91 is India: +98 7654 3210 is none of its numbers.
    let abroad = p.trim_start().starts_with('+') && before != "91";
    match d.strip_prefix(before) {
        Some(n) if !abroad && matches!(n.as_bytes().first(), Some(b'6'..=b'9')) => n.to_string(),
        _ => p.to_string(),
    }
}

/// clean checks what was typed and tidies it as records are: names capitalised, one space between words, each number
/// once and bare. A contact needs a way to be reached: a phone number or an email.
fn clean(i: &ContactIn) -> Result<Contact, E> {
    let name = title_words(&i.name);
    if !(2..=120).contains(&name.chars().count()) {
        return Err(biz("Enter the contact's name in 2 to 120 characters"));
    }
    let mut phones: Vec<String> = Vec::new();
    for p in i.phones.iter().map(|p| p.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|p| !p.is_empty()) {
        if !valid_phone(&p) {
            return Err(biz(format!("{} is not a phone number", short_text(&p, 30))));
        }
        if !phones.iter().any(|x| phone_key(x) == phone_key(&p)) {
            phones.push(bare(&p));
        }
    }
    if phones.len() > MAX_PHONES {
        return Err(biz(format!("A contact has up to {MAX_PHONES} phone numbers")));
    }
    let email = i.email.trim().to_lowercase();
    if !email.is_empty() && !valid_email(&email) {
        return Err(biz("Enter a valid email address"));
    }
    if phones.is_empty() && email.is_empty() {
        return Err(biz("Enter a phone number or an email"));
    }
    let notes = i.notes.trim().to_string();
    if notes.chars().count() > MAX_NOTES {
        return Err(biz("A contact's notes are up to 1,000 characters"));
    }
    Ok(Contact {
        name,
        business_name: short_text(&title_words(&i.business_name), 160),
        about: short_text(&i.about, 60),
        phones,
        email,
        address: short_text(&i.address, 300),
        city: short_text(&title_words(&i.city), 80),
        state: short_text(&title_words(&i.state), 80),
        notes,
        ..Default::default()
    })
}

/// mine matches the contact in the address, of the signed-in company alone.
fn mine(c: &Ctx) -> Document {
    doc! {"_id": c.param("id"), "tid": c.tenant()}
}

async fn find(a: &A, c: &Ctx) -> Result<Contact, E> {
    a.db.collection("contacts").find_one_as::<Contact>(mine(c), FindOpts::new()).await?.ok_or_else(|| E::Http(404, "This contact was deleted".into()))
}

/// list_contacts: GET /api/contacts, every contact the company added, by name.
pub async fn list_contacts(a: A, c: Ctx) -> Res {
    let rows: Vec<Contact> = a.db.collection("contacts").find_as(doc! {"tid": c.tenant()}, FindOpts::new().sort(doc! {"name": 1}).limit(MAX_CONTACTS)).await?;
    ok(200, &format!("{} contacts", rows.len()), &rows)
}

/// one_only refuses a number that is somebody's already, a contact's or a customer's, so nobody is in the list twice. The
/// numbers the contact had before are its own.
async fn one_only(a: &A, tid: &str, r: &Contact, before: Option<&Contact>) -> Result<(), E> {
    let had = before.map(|b| phone_keys(&b.phones)).unwrap_or_default();
    let new: Vec<String> = phone_keys(&r.phones).into_iter().filter(|k| !had.contains(k)).collect();
    if new.is_empty() {
        return Ok(());
    }
    let fields = || FindOpts::new().projection(doc! {"name": 1, "phones": 1});
    let taken = |phones: &[String]| phones.iter().find(|p| new.contains(&phone_key(p))).cloned();
    let others: Vec<Contact> = a.db.collection("contacts").find_as(doc! {"tid": tid, "_id": {"$ne": &r.id}}, fields().limit(MAX_CONTACTS)).await?;
    if let Some((x, p)) = others.iter().find_map(|x| taken(&x.phones).map(|p| (x, p))) {
        return Err(biz(format!("{} has the number {p} already; change that contact instead", x.name)));
    }
    let mut scope = live_scope(tid);
    scope.insert("phk", doc! {"$in": &new});
    if let Some(x) = find_records(a, "customers", scope, fields().limit(1)).await?.first() {
        return Err(biz(format!("{} is a customer with the number {} already", x.name, taken(&x.phones).unwrap_or_default())));
    }
    Ok(())
}

/// save_contact: POST /api/contacts {name, businessName, about, phones, email, address, city, state, notes} adds a
/// contact, PATCH /api/contacts/:id changes one.
pub async fn save_contact(a: A, c: Ctx) -> Res {
    let input: ContactIn = c.bind("Send the contact as JSON")?;
    let mut r = clean(&input)?;
    // Two people adding at once must not pass the limit together.
    let _lock = a.lock_tenant(c.tenant()).await;
    let before = if c.param("id").is_empty() {
        if a.db.collection("contacts").count(doc! {"tid": c.tenant()}).await? >= MAX_CONTACTS {
            return Err(fail(409, format!("A company keeps up to {MAX_CONTACTS} contacts; delete some first")));
        }
        None
    } else {
        Some(find(&a, &c).await?)
    };
    let t = now();
    r.id = before.as_ref().map(|b| b.id.clone()).unwrap_or_else(new_id);
    r.tenant_id = c.tenant().to_string();
    r.created_at = before.as_ref().map(|b| b.created_at).unwrap_or(t);
    r.updated_at = t;
    one_only(&a, c.tenant(), &r, before.as_ref()).await?;
    let action = if before.is_some() { "updated contact" } else { "created contact" };
    let (ar, cr, rr, br) = (&a, &c, &r, &before);
    audit::tx(&a, || async move {
        ar.db.collection("contacts").replace_one(doc! {"_id": &rr.id, "tid": cr.tenant()}, to_doc(rr), br.is_none()).await?;
        audit::change(ar, cr, action, "contacts", &rr.id, &rr.name, br.as_ref().map(audit::snap).as_ref(), Some(&audit::snap(rr))).await
    })
    .await?;
    ok(if before.is_some() { 200 } else { 201 }, &format!("{} saved", r.name), &r)
}

/// delete_contact: DELETE /api/contacts/:id. The activity log keeps a copy.
pub async fn delete_contact(a: A, c: Ctx) -> Res {
    let r = find(&a, &c).await?;
    let (ar, cr, rr) = (&a, &c, &r);
    audit::tx(&a, || async move {
        ar.db.collection("contacts").delete_one(mine(cr)).await?;
        contact_tags::forget(ar, cr.tenant(), &rr.id).await?;
        audit::change(ar, cr, "deleted contact", "contacts", &rr.id, &rr.name, Some(&audit::snap(rr)), None).await
    })
    .await?;
    done(200, &format!("{} deleted", r.name))
}

// ---------- a phone's contacts, from a .vcf file ----------

#[derive(Deserialize, Default)]
#[serde(default)]
struct ImportIn {
    contacts: Vec<ContactIn>,
    /// only count what the file would bring; nothing is saved
    check: bool,
}

/// Who already has a number: a contact added here (its place in the list), a customer, or an employee.
#[derive(Clone)]
enum Known {
    Added(usize),
    Customer(String),
    Employee,
}

/// tidy makes a contact of a person as a phone keeps them. A phone keeps short codes, half-typed addresses and people
/// under no name, which must not stop the rest of the file: what cannot be used is left out, and a person without a name
/// goes by their business, number or email. None when no number or email is left.
fn tidy(i: &ContactIn) -> Option<Contact> {
    let mut phones: Vec<String> = Vec::new();
    for p in i.phones.iter().map(|p| p.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|p| valid_phone(p)) {
        if phones.len() < MAX_PHONES && !phones.iter().any(|x| phone_key(x) == phone_key(&p)) {
            phones.push(p);
        }
    }
    let email = i.email.trim().to_lowercase();
    let email = if valid_email(&email) { email } else { String::new() };
    let first = phones.first().cloned().unwrap_or_default();
    let name = [&i.name, &i.business_name, &first, &email].into_iter().map(|s| short_text(s, 120)).find(|s| s.chars().count() >= 2)?;
    clean(&ContactIn {
        name,
        business_name: i.business_name.clone(),
        about: i.about.clone(),
        phones,
        email,
        address: i.address.clone(),
        city: i.city.clone(),
        state: i.state.clone(),
        notes: i.notes.trim().chars().take(MAX_NOTES).collect(),
    })
    .ok()
}

/// joined is how many numbers two contacts have together, each counted once.
fn joined(a: &Contact, b: &Contact) -> usize {
    a.phones.len() + b.phones.iter().filter(|p| !a.phones.iter().any(|x| phone_key(x) == phone_key(p))).count()
}

/// note adds a line to a contact's notes, unless they say it already or have no room for it. True when it did.
fn note(r: &mut Contact, x: &str) -> bool {
    if x.is_empty() || r.notes.contains(x) || r.notes.chars().count() + x.chars().count() >= MAX_NOTES {
        return false;
    }
    if !r.notes.is_empty() {
        r.notes.push('\n');
    }
    r.notes.push_str(x);
    true
}

/// merge brings what new knows and r does not into r: each number r lacks, and what r has blank. What r says already
/// stays as it is. An email other than r's, or a number past the most a contact has, goes into the notes, so no way to
/// reach the person is lost. True when r changed.
fn merge(r: &mut Contact, new: &Contact) -> bool {
    let mut changed = false;
    let mut left: Vec<String> = Vec::new();
    for p in &new.phones {
        if r.phones.iter().any(|x| phone_key(x) == phone_key(p)) {
            continue;
        }
        if r.phones.len() < MAX_PHONES {
            r.phones.push(p.clone());
            changed = true;
        } else {
            left.push(p.clone());
        }
    }
    for (to, from) in [
        (&mut r.business_name, &new.business_name),
        (&mut r.about, &new.about),
        (&mut r.address, &new.address),
        (&mut r.city, &new.city),
        (&mut r.state, &new.state),
        (&mut r.notes, &new.notes),
    ] {
        if to.is_empty() && !from.is_empty() {
            to.clone_from(from);
            changed = true;
        }
    }
    if r.email.is_empty() && !new.email.is_empty() {
        r.email.clone_from(&new.email);
        changed = true;
    } else if !new.email.is_empty() && r.email != new.email {
        left.push(new.email.clone());
    }
    for x in left {
        changed |= note(r, &x);
    }
    changed
}

/// import_contacts: POST /api/contacts/import {contacts: [{name, phones…}], check} takes in the people of a phone's .vcf
/// file. A person is somebody the company has when one of their numbers is, else (among the contacts added here) their
/// email, else their whole name; they get the numbers and details that are new, and the rest of the file becomes new
/// contacts. A customer gets the new numbers on their own record; an employee's record is left to the Employees page.
/// check only counts, for the page to ask before anything is saved.
pub async fn import_contacts(a: A, c: Ctx) -> Res {
    let input: ImportIn = c.bind("Send the contacts as JSON")?;
    if input.contacts.is_empty() {
        return Err(fail(422, "The file has no contacts in it"));
    }
    if input.contacts.len() > MAX_IMPORT {
        return Err(fail(422, "One file brings up to 5,000 contacts; split it into smaller ones"));
    }
    let tid = c.tenant();
    // Two people adding at once must not pass the limit together, nor add the same person twice.
    let _lock = a.lock_tenant(tid).await;
    let have: Vec<Contact> = a.db.collection("contacts").find_as(doc! {"tid": tid}, FindOpts::new().sort(doc! {"name": 1}).limit(MAX_CONTACTS)).await?;
    let phones_of = || FindOpts::new().projection(doc! {"phones": 1});
    let (customers, employees) = tokio::try_join!(find_records(&a, "customers", live_scope(tid), phones_of()), find_records(&a, "employees", live_scope(tid), phones_of()))?;

    // Who has each number; where several do, a contact added here comes before a customer, and a customer before an employee.
    let mut by_phone: HashMap<String, Known> = HashMap::new();
    for r in &employees {
        by_phone.extend(r.phones.iter().map(|p| (phone_key(p), Known::Employee)));
    }
    // How many numbers each customer has, those of the file counted in.
    let mut numbers: HashMap<String, usize> = HashMap::new();
    for r in &customers {
        numbers.insert(r.id.clone(), r.phones.len());
        by_phone.extend(r.phones.iter().map(|p| (phone_key(p), Known::Customer(r.id.clone()))));
    }
    let mut by_email: HashMap<String, usize> = HashMap::new();
    // A name two contacts share already says nothing about which of them is meant (None).
    let mut by_name: HashMap<String, Option<usize>> = HashMap::new();
    for (n, r) in have.iter().enumerate() {
        by_phone.extend(r.phones.iter().map(|p| (phone_key(p), Known::Added(n))));
        if !r.email.is_empty() {
            by_email.insert(r.email.clone(), n);
        }
        by_name.entry(r.name.to_lowercase()).and_modify(|x| *x = None).or_insert(Some(n));
    }

    // people are the contacts the company had and, after them, the file's new ones.
    let mut people = have.clone();
    let mut touched: BTreeSet<usize> = BTreeSet::new();
    let mut to_customers: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let (mut same, mut skipped) = (0usize, 0usize);
    for new in &input.contacts {
        let Some(new) = tidy(new) else {
            skipped += 1;
            continue;
        };
        let known = new
            .phones
            .iter()
            .find_map(|p| by_phone.get(&phone_key(p)).cloned())
            .or_else(|| by_email.get(&new.email).map(|n| Known::Added(*n)))
            .or_else(|| {
                // The same name with other numbers: one person's second number, as long as one contact holds it all.
                let n = by_name.get(&new.name.to_lowercase()).copied().flatten()?;
                let r = &people[n];
                (joined(r, &new) <= MAX_PHONES && (r.email.is_empty() || new.email.is_empty() || r.email == new.email)).then_some(Known::Added(n))
            });
        let at = match known {
            Some(Known::Added(n)) => {
                if !merge(&mut people[n], &new) {
                    same += 1;
                } else if n < have.len() {
                    touched.insert(n);
                }
                n
            }
            Some(Known::Customer(id)) => {
                let mut any = false;
                let held = numbers.entry(id.clone()).or_default();
                for p in &new.phones {
                    if *held >= MAX_PHONES || by_phone.contains_key(&phone_key(p)) {
                        continue;
                    }
                    *held += 1;
                    by_phone.insert(phone_key(p), Known::Customer(id.clone()));
                    to_customers.entry(id.clone()).or_default().push(p.clone());
                    any = true;
                }
                same += usize::from(!any);
                continue;
            }
            Some(Known::Employee) => {
                same += 1;
                continue;
            }
            None => {
                by_name.entry(new.name.to_lowercase()).and_modify(|x| *x = None).or_insert(Some(people.len()));
                people.push(new.clone());
                people.len() - 1
            }
        };
        for p in &people[at].phones {
            by_phone.entry(phone_key(p)).or_insert(Known::Added(at));
        }
        if !people[at].email.is_empty() {
            by_email.entry(people[at].email.clone()).or_insert(at);
        }
    }
    let (created, updated) = (people.len() - have.len(), touched.len() + to_customers.len());
    if people.len() as i64 > MAX_CONTACTS {
        return Err(fail(409, format!("A company keeps up to {MAX_CONTACTS} contacts; with this file it would have {}", people.len())));
    }
    let counts = json!({ "created": created, "updated": updated, "same": same, "skipped": skipped });
    if input.check {
        return ok(200, "Checked", &counts);
    }

    let t = now();
    for (n, r) in people.iter_mut().enumerate() {
        if n >= have.len() {
            (r.id, r.tenant_id, r.created_at, r.updated_at) = (new_id(), tid.to_string(), t, t);
        } else if touched.contains(&n) {
            r.updated_at = t;
        }
    }
    let (ar, cr, hr, pr, tr, wr) = (&a, &c, &have, &people, &touched, &to_customers);
    let changed = audit::tx(&a, || async move {
        let (a, c, tid) = (ar, cr, cr.tenant());
        let col = a.db.collection("contacts");
        for part in pr[hr.len()..].chunks(1000) {
            col.insert_many(part.iter().map(to_doc).collect(), true).await?;
        }
        if created > 0 {
            // One line for all the new ones: a phone holds thousands.
            let names: Vec<&str> = pr[hr.len()..].iter().take(200).map(|r| r.name.as_str()).collect();
            audit::change(a, c, "imported contacts", "contacts", "", &format!("{created} from a file"), None, Some(&json!({ "count": created, "names": names }))).await?;
        }
        for &n in tr {
            let r = &pr[n];
            col.replace_one(doc! {"_id": &r.id, "tid": tid}, to_doc(r), false).await?;
            audit::change(a, c, "updated contact", "contacts", &r.id, &r.name, Some(&audit::snap(&hr[n])), Some(&audit::snap(r))).await?;
        }
        let ids: Vec<String> = wr.keys().cloned().collect();
        let mut changed = Vec::new();
        for (id, before) in records_by_id(a, tid, "customers", &ids).await? {
            let mut r = before.clone();
            for p in &wr[&id] {
                if r.phones.len() < MAX_PHONES && !r.phones.iter().any(|x| phone_key(x) == phone_key(p)) {
                    r.phones.push(p.clone());
                }
            }
            r.updated_at = t;
            save_record(a, &r).await?;
            ch(a, c, "updated customers", "customers", &r.id, &r.code, Some(&before), Some(&r)).await?;
            changed.push(r);
        }
        Ok::<_, E>(changed)
    })
    .await?;
    if !changed.is_empty() {
        index_records(&a, &changed);
        // The route announces contacts alone; the customers' lists changed as well.
        live::changed(&a, tid, "records", "");
    }
    ok(200, &format!("{created} contacts added, {updated} brought up to date"), &counts)
}

// ---------- one number, one entry ----------

#[derive(Deserialize, Default)]
#[serde(default)]
struct TidyIn {
    /// only count what would change; nothing is saved
    check: bool,
}

/// absorb makes one contact of two that share a number: r keeps its own words, gets the numbers and details it lacks, and
/// what the other said differently, its name too, goes into the notes.
fn absorb(r: &mut Contact, other: &Contact) {
    merge(r, other);
    let kept = [&r.name, &r.business_name, &r.about, &r.address, &r.city, &r.state, &r.notes].map(|s| s.to_lowercase());
    let said = [&other.name, &other.business_name, &other.about, &other.address, &other.city, &other.state, &other.notes];
    for (x, _) in said.into_iter().zip(kept).filter(|(x, k)| x.to_lowercase() != *k) {
        note(r, x);
    }
}

/// tidy_contacts: POST /api/contacts/tidy {check} goes through the contacts added here: every Indian mobile number becomes
/// its ten digits, and contacts that share a number become one, the oldest, with the numbers, details and tags of all of
/// them. The activity log keeps a copy of each one taken away. Customers and employees are left to their own pages. check
/// only counts, for the page to ask before anything is saved.
pub async fn tidy_contacts(a: A, c: Ctx) -> Res {
    let input: TidyIn = c.bind("Send what to do as JSON")?;
    let tid = c.tenant();
    // Nobody adds a contact, or runs this a second time, in between.
    let _lock = a.lock_tenant(tid).await;
    let have: Vec<Contact> = a.db.collection("contacts").find_as(doc! {"tid": tid}, FindOpts::new().sort(doc! {"c_at": 1, "_id": 1}).limit(MAX_CONTACTS)).await?;
    let mut people = have.clone();
    // How many numbers are written anew or were on one contact twice, and whose they are.
    let mut numbers = 0usize;
    let mut touched: BTreeSet<usize> = BTreeSet::new();
    for (n, r) in people.iter_mut().enumerate() {
        let mut phones: Vec<String> = Vec::new();
        for p in &r.phones {
            let b = bare(p);
            let twice = phones.iter().any(|x| phone_key(x) == phone_key(&b));
            if twice || b != *p {
                numbers += 1;
                touched.insert(n);
            }
            if !twice {
                phones.push(b);
            }
        }
        r.phones = phones;
    }
    // into is the contact each becomes part of: itself, or an older one that has one of its numbers. A contact with the
    // numbers of two others brings all three together.
    let mut into: Vec<usize> = (0..people.len()).collect();
    let root = |into: &[usize], mut n: usize| {
        while into[n] != n {
            n = into[n];
        }
        n
    };
    let mut held: HashMap<String, usize> = HashMap::new();
    for (n, r) in people.iter().enumerate() {
        for k in phone_keys(&r.phones) {
            let (x, y) = (root(&into, *held.entry(k).or_insert(n)), root(&into, n));
            into[x.max(y)] = x.min(y);
        }
    }
    let gone: Vec<(usize, usize)> = (0..people.len()).map(|n| (n, root(&into, n))).filter(|(n, to)| n != to).collect();
    let counts = json!({ "numbers": numbers, "contacts": gone.len() });
    if input.check {
        return ok(200, "Checked", &counts);
    }

    let joined: BTreeSet<usize> = gone.iter().map(|(_, to)| *to).collect();
    for &(n, to) in &gone {
        let other = people[n].clone();
        absorb(&mut people[to], &other);
        touched.remove(&n);
    }
    touched.extend(&joined);
    let t = now();
    for &n in &touched {
        people[n].updated_at = t;
    }
    let (ar, cr, hr, pr, tr, gr, jr) = (&a, &c, &have, &people, &touched, &gone, &joined);
    audit::tx(&a, || async move {
        let (a, c, tid) = (ar, cr, cr.tenant());
        let col = a.db.collection("contacts");
        for &n in tr {
            col.replace_one(doc! {"_id": &pr[n].id, "tid": tid}, to_doc(&pr[n]), false).await?;
        }
        for &n in jr {
            audit::change(a, c, "updated contact", "contacts", &pr[n].id, &pr[n].name, Some(&audit::snap(&hr[n])), Some(&audit::snap(&pr[n]))).await?;
        }
        for &(n, to) in gr {
            let (r, to) = (&hr[n], &pr[to]);
            col.delete_one(doc! {"_id": &r.id, "tid": tid}).await?;
            contact_tags::join(a, tid, &r.id, &to.id).await?;
            audit::change(a, c, "deleted contact", "contacts", &r.id, &format!("{}: the same number as {}", r.name, to.name), Some(&audit::snap(r)), None).await?;
        }
        if numbers > 0 {
            // One line for all of them, as for an import.
            let names: Vec<&str> = tr.iter().take(200).map(|n| pr[*n].name.as_str()).collect();
            audit::change(a, c, "tidied contacts' numbers", "contacts", "", &format!("{numbers} numbers"), None, Some(&json!({ "count": numbers, "names": names }))).await?;
        }
        Ok::<_, E>(())
    })
    .await?;
    let many = |n: usize, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
    ok(200, &format!("{} tidied, {} removed", many(numbers, "number"), many(gone.len(), "duplicate contact")), &counts)
}
