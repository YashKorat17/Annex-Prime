//! Custom roles (v1.73): a company's own roles beside the built-in ones (owner, admin, manager, accountant, staff,
//! viewer), each a name and what it may look at or change, area by area: a CAD designer who adds files to Storage, a
//! Wax Department that only sees and downloads them, a cashier with retail bills alone.
//!
//! A member's role is kept on their own document, written out whole: `Wax Department{storage:r,downloads:r}` (r looks, w also
//! changes), so every permission check reads it from the signed-in person with nothing more to load. role_id names the
//! role it came from; changing a role writes it again on everyone who has it.
//!
//! A custom role opens nothing it does not name. gate, asked by both sign-in checks (guard.rs, auth.rs), maps every
//! address of the API to the area it belongs to and refuses the rest, so an address added later is closed to custom
//! roles until it is named here. The handlers' own checks (Permit, require_write) then hold as they do for every role.

use axum::http::Method;
use bson::doc;
use serde::Deserialize;

use super::guard::require_write;
use super::util::{bcrypt_hash, new_id, now, short_text, title_words};
use super::web::{biz, done, fail, ok, Ctx, Res, E};
use super::{audit, live, A};
use crate::db::FindOpts;
use crate::m::{to_doc, Time};
use crate::model;
use crate::mdl::User;

/// AREAS are what a custom role can open, in the order the app lists them (frontend lib/roles.ts names them).
/// Files open to who is named on them, whatever the role (shelf.rs): storage:w adds files at Home, designs puts the CAD
/// Designer in the menu, and downloads asks for nothing since v2.02 but is on roles saved before.
pub const AREAS: [&str; 21] = [
    "overview", "customers", "products", "racks", "dies", "invoices", "retail", "estimates", "orders", "payments", "commodities", "expenses",
    "employees", "works", "wages", "planner", "statistics", "storage", "designs", "downloads", "printing",
];

/// BUILT_IN are the roles every company can give; owner is nobody's to give.
pub const BUILT_IN: [&str; 5] = ["admin", "manager", "accountant", "staff", "viewer"];

/// The most roles a company makes.
const MAX_ROLES: usize = 50;

model! {
    /// Role is one of a company's own roles: perms are area:r or area:w.
    pub struct Role {
        id: String => "_id" o, "id";
        tenant_id: String => "tid" o, "-";
        name: String => "name" o, "name";
        about: String => "about" o, "about";
        perms: Vec<String> => "perms", "perms";
        created_at: Time => "c_at" o, "createdAt";
        updated_at: Time => "u_at" o, "-";
    }
}

impl Role {
    /// written is the role as a member's document holds it.
    pub fn written(&self) -> String {
        format!("{}{{{}}}", self.name, self.perms.join(","))
    }
}

/// label is a role's name for people: a custom role without what it opens.
pub fn label(role: &str) -> &str {
    role.split('{').next().unwrap_or(role)
}

/// level is what a custom role may do in an area: 0 nothing, 1 look, 2 change too. None for a built-in role.
pub fn level(role: &str, area: &str) -> Option<u8> {
    let (_, perms) = role.split_once('{')?;
    let found = perms.trim_end_matches('}').split(',').find_map(|p| p.split_once(':').filter(|(k, _)| *k == area).map(|(_, v)| if v == "w" { 2 } else { 1 }));
    Some(found.unwrap_or(0))
}

/// Need is what an address asks of a custom role.
enum Need {
    /// The person's own account, or an address whose handler asks for the right itself.
    Open,
    Look(&'static str),
    Change(&'static str),
    Closed,
}

/// need says what a custom role must hold for a request, by its path.
fn need(method: &Method, path: &str) -> Need {
    let reads = method == Method::GET || method == Method::HEAD;
    let mut parts = path.trim_start_matches("/api/").split('/');
    let (first, second) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let area = match first {
        // Signing in and out, the person's own account and devices, live updates, notices, problem reports. Search and
        // settlements ask for the right of each kind they read; plans and companies are the owner's.
        "auth" | "live" | "notices" | "account" | "devices" | "firms" | "privacy" | "problems" | "plans" | "categories" | "scan" | "search" | "settlements" | "images" | "mcx" => return Need::Open,
        "company" if reads && matches!(second, "" | "metals") => return Need::Open,
        // Storage shows a person at least the files they are named on; it asks for the role's right itself (shelf.rs).
        "storage" => return Need::Open,
        "records" | "page" | "related" => match AREAS.iter().find(|a| **a == second) {
            Some(a) => a,
            None => return Need::Closed,
        },
        "overview" => "overview",
        "ai" if second == "works" => "works",
        // Asking for figures is reading, whatever the method.
        "ai" => return Need::Look("statistics"),
        "melting" => "commodities",
        // The PDF Maker's links show products to anyone who has them.
        "labels" | "brochures" => "products",
        "aes" | "touch" => "invoices",
        "care" | "contacts" => "customers",
        "dies" => "dies",
        "reminders" => "expenses",
        "planner" => "planner",
        // Printing what one may see is open; computers, ports and label APIs are not.
        "printing" if reads || second == "jobs" || second == "input" => return Need::Open,
        "printing" | "apis" => "printing",
        _ => return Need::Closed,
    };
    if reads {
        Need::Look(area)
    } else {
        Need::Change(area)
    }
}

/// gate says whether a role may send a request at all. Built-in roles always may: their routes' own checks decide.
pub fn gate(role: &str, method: &Method, path: &str) -> bool {
    if !role.contains('{') {
        return true;
    }
    match need(method, path) {
        Need::Open => true,
        Need::Closed => false,
        Need::Look(area) => level(role, area).unwrap_or(0) > 0,
        Need::Change(area) => level(role, area).unwrap_or(0) > 1,
    }
}

/// notice_opens says whether a role may see a notification, by the page it opens: a bill received is for who reads
/// invoices, a customer's dues for who reads customers, and a late work or a reminder with what is paid to whom is not for
/// staff and viewers, whose role closes those pages.
pub fn notice_opens(role: &str, link: &str) -> bool {
    let area = match link.trim_start_matches('/').split(['/', '?']).next().unwrap_or("") {
        "aes" => "invoices",
        "care" | "links" => "customers",
        "reminders" => "expenses",
        "processes" => "products",
        "metal-stock" => "commodities",
        kind => kind,
    };
    crate::auth::can_read(role, area)
}

/// CLOSED is what an address a custom role does not open answers (403).
pub const CLOSED: &str = "Your role does not open this";

// ----- the company's roles -----

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RoleIn {
    name: String,
    about: String,
    perms: Vec<String>,
}

/// clean_perms keeps each area once, in AREAS' order, and refuses anything that is no area.
fn clean_perms(given: &[String]) -> Result<Vec<String>, E> {
    if !given.iter().all(|p| p.split_once(':').is_some_and(|(k, v)| AREAS.contains(&k) && (v == "r" || v == "w"))) {
        return Err(biz("Choose what the role opens from the list"));
    }
    let out: Vec<String> = AREAS.iter().filter_map(|a| given.iter().find(|p| p.split_once(':').is_some_and(|(k, _)| k == *a)).cloned()).collect();
    if out.is_empty() {
        return Err(biz("Choose at least one thing the role opens"));
    }
    Ok(out)
}

async fn roles_of(a: &A, tid: &str) -> Result<Vec<Role>, E> {
    Ok(a.db.collection("roles").find_as::<Role>(doc! {"tid": tid}, FindOpts::new().limit(MAX_ROLES as i64)).await?)
}

/// list_roles: GET /api/roles, the company's own roles by name.
pub async fn list_roles(a: A, c: Ctx) -> Res {
    require_write(&c, "team")?;
    let mut rows = roles_of(&a, c.tenant()).await?;
    rows.sort_by_key(|r| r.name.to_lowercase());
    ok(200, &format!("{} roles", rows.len()), &rows)
}

/// save_role: POST /api/roles {name, about, perms: ["storage:w", "products:r"]} makes a role, PATCH /api/roles/:id changes
/// one, with everyone who has it: their open pages start again with what it opens now.
pub async fn save_role(a: A, c: Ctx) -> Res {
    require_write(&c, "team")?;
    let input: RoleIn = c.bind("Invalid role")?;
    let name = title_words(&input.name);
    if !(2..=40).contains(&name.chars().count()) || name.contains(['{', '}', ',', ':']) {
        return Err(fail(400, "Name the role in 2 to 40 characters, without { } , or :"));
    }
    let lower = name.to_lowercase();
    if lower == "owner" || lower == "root" || BUILT_IN.contains(&lower.as_str()) {
        return Err(fail(409, format!("{name} is a role every company has; choose another name")));
    }
    let tid = c.tenant().to_string();
    // A member given this role meanwhile (settings.rs) would keep what it was.
    let _lock = a.lock_tenant(&tid).await;
    let rows = roles_of(&a, &tid).await?;
    let id = c.param("id").to_string();
    if rows.iter().any(|r| r.id != id && r.name.to_lowercase() == lower) {
        return Err(fail(409, format!("Another role is called {name}")));
    }
    let before = if id.is_empty() {
        if rows.len() >= MAX_ROLES {
            return Err(fail(409, format!("A company keeps up to {MAX_ROLES} roles")));
        }
        None
    } else {
        Some(rows.into_iter().find(|r| r.id == id).ok_or_else(|| fail(404, "No such role"))?)
    };
    let t = now();
    let r = Role {
        id: before.as_ref().map(|b| b.id.clone()).unwrap_or_else(new_id),
        tenant_id: tid.clone(),
        name,
        about: short_text(input.about.trim(), 200),
        perms: clean_perms(&input.perms)?,
        created_at: before.as_ref().map(|b| b.created_at).unwrap_or(t),
        updated_at: t,
    };
    let members: Vec<User> = match &before {
        Some(_) => a.db.collection("users").find_as(doc! {"tid": &tid, "role_id": &r.id}, FindOpts::new().projection(doc! {"_id": 1})).await?,
        None => Vec::new(),
    };
    let action = if before.is_some() { "updated role" } else { "created role" };
    let (ar, cr, rr, br) = (&a, &c, &r, &before);
    audit::tx(&a, || async move {
        ar.db.collection("roles").replace_one(doc! {"_id": &rr.id, "tid": cr.tenant()}, to_doc(rr), true).await?;
        if br.is_some() {
            ar.db.collection("users").update_many(doc! {"tid": cr.tenant(), "role_id": &rr.id}, doc! {"$set": {"role": rr.written()}}).await?;
        }
        audit::change(ar, cr, action, "roles", &rr.id, &rr.name, br.as_ref().map(audit::snap).as_ref(), Some(&audit::snap(rr))).await
    })
    .await?;
    a.forget_user(&members.iter().map(|u| u.id.as_str()).collect::<Vec<_>>()).await;
    live::changed(&a, &tid, "role", &r.id);
    ok(if before.is_some() { 200 } else { 201 }, &format!("{} saved", r.name), &r)
}

/// delete_role: DELETE /api/roles/:id, only while nobody has it.
pub async fn delete_role(a: A, c: Ctx) -> Res {
    require_write(&c, "team")?;
    let _lock = a.lock_tenant(c.tenant()).await;
    let Some(r) = a.db.collection("roles").find_one_as::<Role>(doc! {"_id": c.param("id"), "tid": c.tenant()}, FindOpts::new()).await? else {
        return Err(fail(404, "No such role"));
    };
    let n = a.db.collection("users").count(doc! {"tid": c.tenant(), "role_id": &r.id}).await?;
    if n > 0 {
        return Err(fail(409, format!("{n} team member{} {}. Give them another role first.", if n == 1 { " is" } else { "s are" }, r.name)));
    }
    let (ar, cr, rr) = (&a, &c, &r);
    audit::tx(&a, || async move {
        ar.db.collection("roles").delete_one(doc! {"_id": &rr.id, "tid": cr.tenant()}).await?;
        audit::change(ar, cr, "deleted role", "roles", &rr.id, &rr.name, Some(&audit::snap(rr)), None).await
    })
    .await?;
    live::changed(&a, c.tenant(), "role", &r.id);
    done(200, &format!("{} deleted", r.name))
}

#[derive(Deserialize)]
struct PasswordIn {
    password: String,
}

/// reset_member_password: POST /api/team/:id/password {password} gives a team member a new password and signs them out
/// everywhere, M-Pins too: for someone who forgot theirs, or whose password others learnt. The owner's and one's own
/// are changed in the account's settings; an administrator's only by the owner.
pub async fn reset_member_password(a: A, c: Ctx) -> Res {
    require_write(&c, "team")?;
    let input: PasswordIn = c.bind("Send the new password as JSON")?;
    if !super::auth::valid_password(&input.password) {
        return Err(fail(400, "A password is 8 to 72 characters"));
    }
    let found = a.db.collection("users").find_one_as::<User>(doc! {"_id": c.param("id"), "tid": c.tenant()}, FindOpts::new().projection(doc! {"pwd_h": 0})).await?;
    let Some(u) = found else { return Err(fail(404, "No such team member")) };
    if u.role == "owner" || u.id == c.actor().id {
        return Err(fail(422, "Change this password in Settings → Your account"));
    }
    if u.role == "admin" && c.actor().role != "owner" {
        return Err(fail(403, "Only the owner can manage administrators"));
    }
    let Ok(hash) = bcrypt_hash(&input.password).await else { return Err(fail(500, "Unable to secure password")) };
    let (ar, cr, ur, hr) = (&a, &c, &u, &hash);
    audit::tx(&a, || async move {
        ar.db.collection("users").update_one(doc! {"_id": &ur.id, "tid": cr.tenant()}, doc! {"$set": {"pwd_h": hr}}).await?;
        audit::change(ar, cr, "reset member password", "users", &ur.id, &format!("{} gave {} a new password", cr.actor().name, ur.name), None, None).await
    })
    .await?;
    a.forget_user(&[&u.id]).await;
    let mut left = false;
    if let Err(e) = super::auth::end_sessions(&a, &u.id, "").await {
        tracing::warn!("member password: could not end the sessions of {}: {e}", u.id);
        left = true;
    }
    if let Err(e) = super::pins::drop_pins(&a, &u.id, "").await {
        tracing::warn!("member password: could not remove the M-Pins of {}: {e}", u.id);
        left = true;
    }
    live::changed(&a, c.tenant(), "devices", "");
    // Said plainly: whoever resets a password to shut somebody out must know that they are still in.
    if left {
        return Err(fail(503, format!("{} has the new password, but could not be signed out everywhere. Set it again in a minute.", u.name)));
    }
    done(200, &format!("{} signs in with the new password now", u.name))
}
