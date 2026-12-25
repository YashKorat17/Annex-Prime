//! Contacts: the people and businesses a company wants to keep a number for who are none of its records (a courier, a
//! hallmarking centre, a repairer). The Contacts page shows these together with everyone the company already has
//! (customers, employees and the buyers on its retail bills, which the page reads from their own lists), so this module
//! keeps only the ones added there. Who may look at or change customers may do so with contacts.

use bson::{doc, Document};
use serde::Deserialize;

use super::util::{new_id, now, phone_key, short_text, title_words};
use super::web::{biz, done, fail, ok, Ctx, Res, E};
use super::{audit, contact_tags, A};
use crate::db::FindOpts;
use crate::m::{to_doc, Time};
use crate::model;
use crate::ops::{valid_email, valid_phone};

/// The most contacts a company adds; the page holds them all, to search as one types.
const MAX_CONTACTS: i64 = 5000;
/// The most numbers one contact has.
const MAX_PHONES: usize = 5;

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

/// clean checks what was typed and tidies it as records are: names capitalised, one space between words, each number
/// once. A contact needs a way to be reached: a phone number or an email.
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
            phones.push(p);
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
    if notes.chars().count() > 1000 {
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
