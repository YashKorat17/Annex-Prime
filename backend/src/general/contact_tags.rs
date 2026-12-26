//! Tags on the Contacts page: words a company makes (Silver wholesaler, Gives credit) and puts on anyone the page lists.
//! The page finds people by them, also from a sentence (lib/contactsearch.ts).
//!
//! Most people on that page are none of its own contacts but customers, employees and the buyers on retail bills. So what
//! is on a person is a document of its own, named after where the person is from and their ID there (customers:…,
//! employees:…, added:…, retail:… and the buyer's number), and their records stay as they are. It holds the tags' IDs, so
//! a tag renamed reads its new name everywhere at once.

use std::collections::HashSet;

use bson::{doc, Document};
use serde::Deserialize;
use serde_json::json;

use super::store::records_by_id;
use super::util::{new_id, now, short_text};
use super::web::{biz, done, fail, ok, Ctx, Res, E};
use super::{audit, A};
use crate::auth::can_read;
use crate::db::{DbError, FindOpts};
use crate::m::{to_doc, Time};
use crate::model;

/// The most tags a company makes, one person has, and people have; the page holds them all, to search as one types.
const MAX_TAGS: i64 = 300;
const MAX_ON_ONE: usize = 20;
const MAX_TAGGED: i64 = 50_000;

model! {
    /// Tag is one tag. low is its name in small letters: no two of a company differ only by capitals.
    pub struct Tag {
        id: String => "_id" o, "id";
        tenant_id: String => "tid" o, "-";
        name: String => "name" o, "name";
        low: String => "low" o, "-";
        created_at: Time => "c_at" o, "createdAt";
    }
}

model! {
    /// Tagged is what is on one person. who is where they are from and their ID there.
    pub struct Tagged {
        id: String => "_id" o, "-";
        tenant_id: String => "tid" o, "-";
        who: String => "who" o, "who";
        tag_ids: Vec<String> => "tag_ids" o, "tagIds";
        updated_at: Time => "u_at" o, "updatedAt";
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct TagIn {
    name: String,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct TaggedIn {
    who: String,
    tag_ids: Vec<String>,
}

/// key is the ID of the document of one person's tags.
fn key(tid: &str, who: &str) -> String {
    format!("{tid}:{who}")
}

/// opens is whether the role sees the people of one kind, as the page lists them for it.
fn opens(role: &str, from: &str) -> bool {
    match from {
        // The customers' right opens the page itself (routes.rs).
        "customers" | "added" => true,
        "employees" | "retail" => can_read(role, from),
        _ => false,
    }
}

fn mine(c: &Ctx) -> Document {
    doc! {"_id": c.param("id"), "tid": c.tenant()}
}

async fn find(a: &A, c: &Ctx) -> Result<Tag, E> {
    a.db.collection("contact_tags").find_one_as::<Tag>(mine(c), FindOpts::new()).await?.ok_or_else(|| E::Http(404, "This tag was deleted".into()))
}

/// list_tags: GET /api/contacts/tags, the company's tags by name, and who has which.
pub async fn list_tags(a: A, c: Ctx) -> Res {
    let (tags, tagged) = tokio::join!(
        async { a.db.collection("contact_tags").find_as::<Tag>(doc! {"tid": c.tenant()}, FindOpts::new().sort(doc! {"low": 1}).limit(MAX_TAGS)).await },
        async { a.db.collection("tagged_contacts").find_as::<Tagged>(doc! {"tid": c.tenant()}, FindOpts::new().limit(MAX_TAGGED)).await },
    );
    let (tags, mut tagged) = (tags?, tagged?);
    tagged.retain(|t| opens(&c.actor().role, t.who.split(':').next().unwrap_or_default()));
    ok(200, &format!("{} tags", tags.len()), &json!({"tags": tags, "tagged": tagged}))
}

/// save_tag: POST /api/contacts/tags {name} makes a tag, PATCH /api/contacts/tags/:id renames one.
pub async fn save_tag(a: A, c: Ctx) -> Res {
    let i: TagIn = c.bind("Send the tag as JSON")?;
    let name = short_text(&i.name, 41);
    if name.chars().count() > 40 || !name.chars().any(char::is_alphanumeric) {
        return Err(biz("Enter the tag's name in up to 40 characters").into());
    }
    let low = name.to_lowercase();
    // Two people adding at once must not make the same tag twice, or pass the limit together.
    let _lock = a.lock_tenant(c.tenant()).await;
    let col = a.db.collection("contact_tags");
    let before = if c.param("id").is_empty() { None } else { Some(find(&a, &c).await?) };
    let same: Option<Tag> = col.find_one_as(doc! {"tid": c.tenant(), "low": &low}, FindOpts::new()).await?;
    if let Some(x) = same.filter(|x| before.as_ref().is_none_or(|b| b.id != x.id)) {
        return Err(biz(format!("There is a tag {} already", x.name)).into());
    }
    if before.is_none() && col.count(doc! {"tid": c.tenant()}).await? >= MAX_TAGS {
        return Err(fail(409, format!("A company keeps up to {MAX_TAGS} tags; delete some first")));
    }
    let r = Tag {
        id: before.as_ref().map(|b| b.id.clone()).unwrap_or_else(new_id),
        tenant_id: c.tenant().to_string(),
        name,
        low,
        created_at: before.as_ref().map(|b| b.created_at).unwrap_or_else(now),
    };
    let action = if before.is_some() { "renamed contact tag" } else { "created contact tag" };
    let (ar, cr, rr, br) = (&a, &c, &r, &before);
    audit::tx(&a, || async move {
        ar.db.collection("contact_tags").replace_one(doc! {"_id": &rr.id, "tid": cr.tenant()}, to_doc(rr), br.is_none()).await?;
        audit::change(ar, cr, action, "contacts", &rr.id, &rr.name, br.as_ref().map(audit::snap).as_ref(), Some(&audit::snap(rr))).await
    })
    .await?;
    ok(if before.is_some() { 200 } else { 201 }, &format!("{} saved", r.name), &r)
}

/// delete_tag: DELETE /api/contacts/tags/:id takes the tag off everyone who has it; the people stay.
pub async fn delete_tag(a: A, c: Ctx) -> Res {
    let _lock = a.lock_tenant(c.tenant()).await;
    let r = find(&a, &c).await?;
    let (ar, cr, rr) = (&a, &c, &r);
    audit::tx(&a, || async move {
        let on = ar.db.collection("tagged_contacts");
        on.delete_many(doc! {"tid": cr.tenant(), "tag_ids": [&rr.id]}).await?;
        on.update_many(doc! {"tid": cr.tenant(), "tag_ids": &rr.id}, doc! {"$pull": {"tag_ids": &rr.id}, "$set": {"u_at": now()}}).await?;
        ar.db.collection("contact_tags").delete_one(mine(cr)).await?;
        audit::change(ar, cr, "deleted contact tag", "contacts", &rr.id, &rr.name, Some(&audit::snap(rr)), None).await
    })
    .await?;
    done(200, &format!("{} deleted", r.name))
}

/// person is the name of whom who means, after checking that they are the company's and open to the role.
async fn person(a: &A, c: &Ctx, who: &str) -> Result<String, E> {
    let gone = || E::Http(404, "This person is no longer in your contacts".into());
    let (from, id) = who.split_once(':').filter(|(_, id)| (1..=200).contains(&id.len())).ok_or_else(gone)?;
    if !opens(&c.actor().role, from) {
        return Err(E::Http(403, "Your role does not allow this action".into()));
    }
    match from {
        // A retail buyer is no record: their bills name them, and the page tells them apart by number (retailbuyers.ts).
        "retail" => Ok(format!("Retail buyer {}", id.trim_start_matches("n:"))),
        "added" => {
            let x = a.db.collection("contacts").find_one(doc! {"_id": id, "tid": c.tenant()}, FindOpts::new().projection(doc! {"name": 1})).await?;
            Ok(x.ok_or_else(gone)?.get_str("name").unwrap_or_default().to_string())
        }
        _ => Ok(records_by_id(a, c.tenant(), from, &[id.to_string()]).await?.remove(id).ok_or_else(gone)?.name),
    }
}

/// save_tagged: PUT /api/contacts/tagged {who, tagIds} puts these tags on one person, in place of those they had.
pub async fn save_tagged(a: A, c: Ctx) -> Res {
    let i: TaggedIn = c.bind("Send the tags as JSON")?;
    let tid = c.tenant();
    let name = person(&a, &c, &i.who).await?;
    let mut seen = HashSet::new();
    let ids: Vec<String> = i.tag_ids.into_iter().filter(|id| seen.insert(id.clone())).collect();
    if ids.len() > MAX_ON_ONE {
        return Err(biz(format!("One person has up to {MAX_ON_ONE} tags")).into());
    }
    // A tag deleted meanwhile must not come back on a person.
    let _lock = a.lock_tenant(tid).await;
    let held: Vec<Tag> = if ids.is_empty() { Vec::new() } else { a.db.collection("contact_tags").find_as(doc! {"tid": tid, "_id": {"$in": &ids}}, FindOpts::new().sort(doc! {"low": 1})).await? };
    let col = a.db.collection("tagged_contacts");
    let id = key(tid, &i.who);
    let before: Option<Tagged> = col.find_one_as(doc! {"_id": &id, "tid": tid}, FindOpts::new()).await?;
    if before.is_none() && col.count(doc! {"tid": tid}).await? >= MAX_TAGGED {
        return Err(fail(409, format!("Up to {MAX_TAGGED} people can have tags")));
    }
    let r = Tagged { id, tenant_id: tid.to_string(), who: i.who, tag_ids: held.iter().map(|t| t.id.clone()).collect(), updated_at: now() };
    let names = held.iter().map(|t| t.name.as_str()).collect::<Vec<_>>().join(", ");
    let detail = format!("{name} · {}", if names.is_empty() { "no tags" } else { &names });
    let (ar, cr, rr, br, dr) = (&a, &c, &r, &before, &detail);
    audit::tx(&a, || async move {
        let col = ar.db.collection("tagged_contacts");
        if rr.tag_ids.is_empty() {
            col.delete_one(doc! {"_id": &rr.id, "tid": cr.tenant()}).await?;
        } else {
            col.replace_one(doc! {"_id": &rr.id, "tid": cr.tenant()}, to_doc(rr), br.is_none()).await?;
        }
        audit::change(ar, cr, "tagged contact", "contacts", &rr.who, dr, br.as_ref().map(audit::snap).as_ref(), Some(&audit::snap(rr))).await
    })
    .await?;
    ok(200, &format!("Tags of {name} saved"), &r)
}

/// forget takes the tags of a contact that is being deleted with it.
pub async fn forget(a: &A, tid: &str, contact: &str) -> Result<(), DbError> {
    a.db.collection("tagged_contacts").delete_one(doc! {"_id": key(tid, &format!("added:{contact}")), "tid": tid}).await?;
    Ok(())
}

/// join gives the tags of a contact that is going to the one it becomes part of, beside those that one has.
pub async fn join(a: &A, tid: &str, from: &str, to: &str) -> Result<(), DbError> {
    let col = a.db.collection("tagged_contacts");
    let who = format!("added:{to}");
    let read = |who: String| col.find_one_as::<Tagged>(doc! {"_id": key(tid, &who), "tid": tid}, FindOpts::new());
    let Some(old) = read(format!("added:{from}")).await? else { return Ok(()) };
    let mut r = read(who.clone()).await?.unwrap_or_else(|| Tagged { id: key(tid, &who), tenant_id: tid.to_string(), who, ..Default::default() });
    for t in old.tag_ids {
        if r.tag_ids.len() < MAX_ON_ONE && !r.tag_ids.contains(&t) {
            r.tag_ids.push(t);
        }
    }
    r.updated_at = now();
    col.replace_one(doc! {"_id": &r.id, "tid": tid}, to_doc(&r), true).await?;
    forget(a, tid, from).await
}
