//! Dies (/dies): the company's dies, each with a code of its own (its sticker's QR code holds it), its photos, a category of
//! the CAD Designer's, the CAD designs it was made from and the products it makes. Scanning a die opens all of them.
//!
//! A die keeps only the IDs of its designs, products and photos. A photo taken from a CAD design is the design's own image,
//! named here a second time and never copied: an image's ID, or file- and the design's ID when the design's file is itself a
//! picture. So one file on the disk serves both, and everyone who opens the dies sees it there.
//!
//! What a die names shows by its own rules: a design to who may see it in Storage (shelf.rs), a product to who reads
//! products. Saving a die keeps the links the person saving it does not see.

use std::collections::HashSet;
use std::sync::Arc;

use bson::{doc, Document};
use serde::Deserialize;
use serde_json::json;

use super::shelf::{int_of, shelf_of, Shelf, StorageItem, Who};
use super::storage::{cad_category_named, cad_design, design_by_code, is_picture, send_picture};
use super::store::records_by_id;
use super::util::{new_id, now, title_words};
use super::web::{biz, done, fail, ok, Ctx, Res, E};
use super::{audit, A};
use crate::auth::can_read;
use crate::db::{DbError, FindOpts};
use crate::m::{to_doc, Time};
use crate::mdl::Image;
use crate::model;

/// The most dies a company keeps; the page holds them all, to search as one types.
const MAX_DIES: i64 = 5000;
const MAX_PHOTOS: usize = 12;
const MAX_DESIGNS: usize = 30;
const MAX_PRODUCTS: usize = 300;
/// What the codes given here start with, and what a CAD design's own code does.
const PREFIX: &str = "DIE-";
const DESIGN: &str = "CAD-";

model! {
    /// Die is one die. images are photos by ID, the main one first.
    pub struct Die {
        id: String => "_id" o, "id";
        tenant_id: String => "tid" o, "-";
        code: String => "code" o, "code";
        name: String => "name" o, "name";
        category: String => "cat" o, "category";
        images: Vec<String> => "imgs" o, "images";
        design_ids: Vec<String> => "dsgn_ids" o, "designIds";
        product_ids: Vec<String> => "pro_ids" o, "productIds";
        created_at: Time => "c_at" o, "createdAt";
        updated_at: Time => "u_at" o, "updatedAt";
    }
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct DieIn {
    code: String,
    name: String,
    category: String,
    images: Vec<String>,
    design_ids: Vec<String>,
    product_ids: Vec<String>,
}

/// Sight is what the person asking may see of what the dies name.
struct Sight {
    shelf: Arc<Shelf>,
    who: Who,
    products: bool,
}

impl Sight {
    async fn of(a: &A, c: &Ctx) -> Result<Sight, E> {
        let u = c.actor();
        Ok(Sight { shelf: shelf_of(&a.old, c.tenant()).await?, who: Who::new(&u.id, &u.role, u.root), products: can_read(&u.role, "products") })
    }

    /// design is a linked design as the person gets it, None when it is gone or not open to them.
    fn design(&self, id: &str) -> Option<StorageItem> {
        let it = cad_design(&self.shelf, id)?;
        let can = self.shelf.can(it, &self.who);
        can.see.then(|| it.seen(can, self.who.boss))
    }

    /// gives is whether the person may put a design's picture on a die, where everyone who opens the dies sees it: a private
    /// design's is the owner's alone to give.
    fn gives(&self, it: &StorageItem) -> bool {
        self.who.boss || (self.shelf.can(it, &self.who).see && !self.shelf.closed(it))
    }

    /// shown is a die without what the person does not see, and without photos whose design is gone with its file.
    fn shown(&self, mut r: Die) -> Die {
        r.design_ids.retain(|id| self.design(id).is_some());
        r.images.retain(|i| i.strip_prefix("file-").is_none_or(|f| self.shelf.get(f).is_some_and(|x| is_picture(x))));
        if !self.products {
            r.product_ids.clear();
        }
        r
    }
}

/// uniq keeps each ID once, in the order they came.
fn uniq(ids: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    ids.into_iter().map(|i| i.trim().to_string()).filter(|i| (1..=80).contains(&i.len()) && seen.insert(i.clone())).collect()
}

/// clean_code is a code as it is kept: capitals, a dash for a space. Blank asks for the next number.
fn clean_code(typed: &str) -> Result<String, E> {
    let code = typed.split_whitespace().collect::<Vec<_>>().join("-").to_uppercase();
    if code.len() > 30 || !code.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b)) {
        return Err(biz("A die's code is up to 30 letters, digits, dashes, dots and underscores"));
    }
    // Stickers printed for dies before v1.98 hold the design's code, and open the die by it (open_die).
    if code.starts_with(DESIGN) {
        return Err(biz("Codes that start with CAD- are the CAD designs'; choose another"));
    }
    Ok(code)
}

/// number is the number in a code given here (DIE-0012).
fn number(code: &str) -> Option<i64> {
    code.strip_prefix(PREFIX)?.parse().ok().filter(|n| (1..1_000_000_000).contains(n))
}

/// mark is the document holding the highest number of a deleted die. It has no code, which the lists of dies ask for.
fn mark(tid: &str) -> String {
    format!("last-{tid}")
}

/// next_code is the number after the highest one in use or on a die deleted since, whose sticker may still be about.
async fn next_code(a: &A, tid: &str) -> Result<String, E> {
    let col = a.db.collection("dies");
    let gone = col.find_one(doc! {"_id": mark(tid)}, FindOpts::new()).await?.map_or(0, |d| int_of(&d, "n"));
    // "." comes right after "-", so this reads every code that starts with DIE- from the index of codes.
    let held: Vec<Die> = col.find_as(doc! {"tid": tid, "code": {"$gte": PREFIX, "$lt": "DIE."}}, FindOpts::new().projection(doc! {"code": 1})).await?;
    let last = held.iter().filter_map(|d| number(&d.code)).max().unwrap_or(0).max(gone);
    Ok(format!("{PREFIX}{:04}", last + 1))
}

/// all matches the company's dies.
fn all(c: &Ctx) -> Document {
    doc! {"tid": c.tenant(), "code": {"$gt": ""}}
}

fn mine(c: &Ctx) -> Document {
    doc! {"_id": c.param("id"), "tid": c.tenant(), "code": {"$gt": ""}}
}

async fn find(a: &A, c: &Ctx) -> Result<Die, E> {
    a.db.collection("dies").find_one_as::<Die>(mine(c), FindOpts::new()).await?.ok_or_else(|| E::Http(404, "This die was deleted".into()))
}

/// list_dies: GET /api/dies (?product= those that make one product), by code.
pub async fn list_dies(a: A, c: Ctx) -> Res {
    let mut filter = all(&c);
    if !c.query("product").is_empty() {
        filter.insert("pro_ids", c.query("product"));
    }
    let (see, rows) = tokio::join!(Sight::of(&a, &c), async { a.db.collection("dies").find_as::<Die>(filter, FindOpts::new().sort(doc! {"code": 1}).limit(MAX_DIES)).await });
    let see = see?;
    let rows: Vec<Die> = rows?.into_iter().map(|r| see.shown(r)).collect();
    ok(200, &format!("{} dies", rows.len()), &rows)
}

/// open_die: GET /api/dies/:code, a die with its CAD designs, as scanning it opens it. The code of a design finds the first
/// die made from it: that is what the stickers printed in the CAD Designer before v1.98 hold.
pub async fn open_die(a: A, c: Ctx) -> Res {
    let see = Sight::of(&a, &c).await?;
    let code = c.param("id").trim().to_uppercase();
    let mut filter = all(&c);
    if code.starts_with(DESIGN) {
        let design = design_by_code(&see.shelf, &code).map(|x| x.id.clone()).filter(|id| see.design(id).is_some());
        filter.insert("dsgn_ids", design.ok_or_else(|| E::Http(404, format!("Nothing has the code {code}")))?);
    } else {
        filter.insert("code", &code);
    }
    let found: Option<Die> = a.db.collection("dies").find_one_as(filter, FindOpts::new().sort(doc! {"code": 1})).await?;
    let die = see.shown(found.ok_or_else(|| E::Http(404, format!("No die has the code {code}")))?);
    let designs: Vec<StorageItem> = die.design_ids.iter().filter_map(|id| see.design(id)).collect();
    ok(200, &die.name, &json!({"die": die, "designs": designs}))
}

/// check_photos refuses a new photo that is not the company's, or that the person may not show to everyone who opens the dies.
async fn check_photos(a: &A, c: &Ctx, see: &Sight, new: &[&String]) -> Result<(), E> {
    let (files, ids): (Vec<&str>, Vec<&str>) = new.iter().map(|i| i.as_str()).partition(|i| i.starts_with("file-"));
    let held: Vec<Image> = if ids.is_empty() { Vec::new() } else { a.files.collection("images").find_as(doc! {"_id": {"$in": &ids}, "tid": c.tenant()}, FindOpts::new()).await? };
    let on_design = |id: &str| see.shelf.all().any(|x| x.specs.as_ref().is_some_and(|s| s.images.iter().any(|i| i == id)) && see.gives(x));
    let good = ids.iter().all(|id| {
        held.iter().find(|x| x.id == *id).is_some_and(|x| match x.used_for.as_str() {
            "dies" | "products" => true,
            "cad" => x.created_by == c.actor().id || on_design(id),
            _ => false,
        })
    }) && files.iter().filter_map(|f| f.strip_prefix("file-")).all(|f| {
        cad_design(&see.shelf, f).is_some_and(|x| {
            let can = see.shelf.can(x, &see.who);
            is_picture(x) && see.gives(x) && can.load && !can.once
        })
    });
    if good {
        Ok(())
    } else {
        Err(biz("A photo is missing, or is a private design's; take it off or choose another"))
    }
}

/// save_die: POST /api/dies {code, name, category, images, designIds, productIds} adds a die, PATCH /api/dies/:id changes one.
/// With no code it gets the next number; its code is its own among the company's dies.
pub async fn save_die(a: A, c: Ctx) -> Res {
    let i: DieIn = c.bind("Send the die as JSON")?;
    let name = title_words(&i.name);
    if !(1..=120).contains(&name.chars().count()) {
        return Err(biz("Enter the die's name in up to 120 characters").into());
    }
    let mut code = clean_code(&i.code)?;
    let see = Sight::of(&a, &c).await?;
    let tid = c.tenant();
    // Two people adding at once must not get the same number, or pass the limit together.
    let _lock = a.lock_tenant(tid).await;
    let col = a.db.collection("dies");
    let before = if c.param("id").is_empty() {
        if col.count(all(&c)).await? >= MAX_DIES {
            return Err(fail(409, format!("A company keeps up to {MAX_DIES} dies; delete some first")));
        }
        None
    } else {
        Some(find(&a, &c).await?)
    };
    let was = before.clone().unwrap_or_default();
    if code.is_empty() {
        code = if was.code.is_empty() { next_code(&a, tid).await? } else { was.code.clone() };
    }
    if code != was.code {
        let other: Option<Die> = col.find_one_as(doc! {"tid": tid, "code": &code}, FindOpts::new()).await?;
        if let Some(x) = other {
            return Err(biz(format!("{code} is already the code of {}", x.name)).into());
        }
    }
    let category = match i.category.trim() {
        "" => String::new(),
        // One the die has already stays, though the CAD Designer may have it no more.
        want if want == was.category => want.to_string(),
        want => cad_category_named(&see.shelf, want).ok_or_else(|| biz("Choose one of the CAD Designer's categories"))?,
    };
    // Designs: those chosen, and those linked before that this person does not see. One deleted since leaves the die.
    let mut design_ids = uniq(i.design_ids);
    if design_ids.iter().any(|id| see.design(id).is_none() && !was.design_ids.contains(id)) {
        return Err(biz("A CAD file was deleted, or is not open to you; take it off and choose it again").into());
    }
    design_ids.retain(|id| see.design(id).is_some());
    design_ids.extend(was.design_ids.iter().filter(|id| cad_design(&see.shelf, id).is_some() && see.design(id).is_none()).cloned());
    let product_ids = if see.products {
        let ids = uniq(i.product_ids);
        let held = records_by_id(&a, tid, "products", &ids).await?;
        ids.into_iter().filter(|id| held.contains_key(id)).collect()
    } else {
        was.product_ids.clone()
    };
    let images = uniq(i.images);
    if images.len() > MAX_PHOTOS || design_ids.len() > MAX_DESIGNS || product_ids.len() > MAX_PRODUCTS {
        return Err(biz(format!("A die has up to {MAX_PHOTOS} photos, {MAX_DESIGNS} CAD files and {MAX_PRODUCTS} products")).into());
    }
    let new: Vec<&String> = images.iter().filter(|id| !was.images.contains(id)).collect();
    check_photos(&a, &c, &see, &new).await?;
    let t = now();
    let r = Die {
        id: before.as_ref().map(|b| b.id.clone()).unwrap_or_else(new_id),
        tenant_id: tid.to_string(),
        code,
        name,
        category,
        images,
        design_ids,
        product_ids,
        created_at: before.as_ref().map(|b| b.created_at).unwrap_or(t),
        updated_at: t,
    };
    let action = if before.is_some() { "updated die" } else { "created die" };
    let (ar, cr, rr, br) = (&a, &c, &r, &before);
    audit::tx(&a, || async move {
        ar.db.collection("dies").replace_one(doc! {"_id": &rr.id, "tid": cr.tenant()}, to_doc(rr), br.is_none()).await?;
        let detail = format!("{} · {}", rr.code, rr.name);
        audit::change(ar, cr, action, "dies", &rr.id, &detail, br.as_ref().map(audit::snap).as_ref(), Some(&audit::snap(rr))).await
    })
    .await?;
    let message = format!("{} · {} saved", r.code, r.name);
    ok(if before.is_some() { 200 } else { 201 }, &message, &see.shown(r))
}

/// delete_die: DELETE /api/dies/:id. Its designs, products and photos stay where they are; the activity log keeps a copy.
pub async fn delete_die(a: A, c: Ctx) -> Res {
    let _lock = a.lock_tenant(c.tenant()).await;
    let r = find(&a, &c).await?;
    let (ar, cr, rr) = (&a, &c, &r);
    audit::tx(&a, || async move {
        let col = ar.db.collection("dies");
        col.delete_one(mine(cr)).await?;
        if let Some(n) = number(&rr.code) {
            let id = mark(cr.tenant());
            let had = col.find_one(doc! {"_id": &id}, FindOpts::new()).await?.map_or(0, |d| int_of(&d, "n"));
            col.replace_one(doc! {"_id": &id, "tid": cr.tenant()}, doc! {"_id": &id, "tid": cr.tenant(), "n": n.max(had)}, true).await?;
        }
        let detail = format!("{} · {}", rr.code, rr.name);
        audit::change(ar, cr, "deleted die", "dies", &rr.id, &detail, Some(&audit::snap(rr)), None).await
    })
    .await?;
    done(200, &format!("{} deleted", r.name))
}

/// carries is whether a die of the company shows a photo.
pub async fn carries(a: &A, tid: &str, image: &str) -> Result<bool, DbError> {
    Ok(a.db.collection("dies").count_limit(doc! {"tid": tid, "imgs": image}, 1).await? > 0)
}

/// design_photo answers GET /api/images/file-<design> (?size=thumb): a design whose own file is the picture, for who may take
/// that file, and for everyone who opens the dies once one of them shows it.
pub async fn design_photo(a: &A, c: &Ctx, design: &str) -> Res {
    let see = Sight::of(a, c).await?;
    let missing = || fail(404, "This photo went away with its CAD file");
    let Some(it) = see.shelf.get(design).filter(|x| x.kind == "file" && is_picture(x)) else { return Err(missing()) };
    let can = see.shelf.can(it, &see.who);
    let theirs = can.see && can.load && !can.once;
    if !theirs && !(can_read(&c.actor().role, "dies") && carries(a, c.tenant(), c.param("id")).await?) {
        return Err(missing());
    }
    Ok(send_picture(&a.old, &c.headers, it, c.query("size") == "thumb").await)
}
