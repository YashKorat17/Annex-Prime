//! The API portal (v1.73): data APIs a company makes for its own labels and layouts. An API stands on one module
//! (invoices, say) and answers a record of it as the fields its maker chose, by the names they gave them: from the
//! record itself, and from what it relates to. A Delivery API on invoices gives the invoice's number and date with its
//! customer's name, phone and address.
//!
//! To AnnexOne Desktop each API is one more type of layout, `api:<slug>`: the designer offers its fields
//! (GET /api/desktop/layout-types), and printing a layout of that type reads the API for the record printed, at that
//! moment (desktopdata.rs record_data). The same data is at GET /api/desktop/data/{kind}/{id}?type=api:<slug>.
//!
//! A field takes its value from a path ("number", "party.phone", "payments.0.amount", "record.notes"; over a list, every
//! row's, joined) or from a text with paths in it ("{{party.name}}, {{party.city}}").

use std::collections::BTreeSet;

use bson::doc;
use serde::Deserialize;
use serde_json::{json, Map, Value};

use super::desktopdata::{base_data, catalog, is_source, records_of};
use super::guard::require_read;
use super::util::{new_id, now, short_text};
use super::web::{biz, done, fail, ok, Ctx, Res, E};
use super::{audit, A};
use crate::auth::AuthedActor;
use crate::db::FindOpts;
use crate::general::handlers::AppState;
use crate::m::{to_doc, Time};
use crate::model;

/// What a layout's type begins with when it prints one of these APIs.
pub const TYPE: &str = "api:";
/// The most APIs a company makes, and fields one holds.
const MAX_APIS: usize = 100;
const MAX_FIELDS: usize = 80;

model! {
    /// ApiField is one value an API answers: its name, what people call it, and where the value comes from.
    pub struct ApiField {
        key: String => "key" o, "key";
        label: String => "label" o, "label";
        from: String => "from" o, "from";
    }
}

model! {
    /// LabelApi is one API a company made. Layouts name it by its slug, which never changes.
    pub struct LabelApi {
        id: String => "_id" o, "id";
        tenant_id: String => "tid" o, "-";
        name: String => "name" o, "name";
        slug: String => "slug" o, "slug";
        about: String => "about" o, "about";
        kind: String => "kind" o, "kind";
        fields: Vec<ApiField> => "fields", "fields";
        by: String => "by" o, "by";
        created_at: Time => "c_at" o, "createdAt";
        updated_at: Time => "u_at" o, "updatedAt";
    }
}

/// paths are the places a field's value is read from: its path, or each {{path}} of its text.
fn paths(from: &str) -> Vec<&str> {
    if !from.contains("{{") {
        return vec![from.trim()];
    }
    from.split("{{").skip(1).filter_map(|p| p.split_once("}}").map(|(x, _)| x.trim())).collect()
}

/// text is a value as it prints inside a text: a list's rows joined.
fn text(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => if *b { "Yes" } else { "No" }.into(),
        Value::Array(a) => a.iter().map(text).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", "),
        Value::Object(_) => String::new(),
        n => n.to_string(),
    }
}

/// at reads a path in a record's data. Over a list a number takes that row, and a name takes it from every row.
fn at(v: &Value, path: &str) -> Value {
    let (head, rest) = match path.split_once('.') {
        Some((h, r)) => (h, Some(r)),
        None => (path, None),
    };
    // What it walks through is only looked at: what it ends at alone is copied.
    let next = match v {
        Value::Object(m) => m.get(head),
        Value::Array(a) => match head.parse::<usize>() {
            Ok(n) => a.get(n),
            Err(_) => return Value::Array(a.iter().map(|x| at(x, path)).filter(|x| !x.is_null()).collect()),
        },
        _ => None,
    };
    match (next, rest) {
        (Some(x), Some(r)) => at(x, r),
        (Some(x), None) => x.clone(),
        (None, _) => Value::Null,
    }
}

/// MOST_TEXT is the longest text one field answers with. A path into a list of records is written once for each time a
/// text names it, so a short text could otherwise ask for hundreds of megabytes.
const MOST_TEXT: usize = 32 << 10;
/// MOST_ANSWER is how much one API answers with, in bytes, all its fields together, and MOST_PATHS how many places it reads
/// for that: a list of records may be a field's value too, and every field may name the same long one.
const MOST_ANSWER: usize = 2 << 20;
const MOST_PATHS: usize = 400;

/// weight is about how many bytes a value is as JSON.
fn weight(v: &Value) -> usize {
    match v {
        Value::String(s) => s.len() + 2,
        Value::Array(a) => a.iter().map(|x| weight(x) + 1).sum::<usize>() + 2,
        Value::Object(o) => o.iter().map(|(k, x)| k.len() + weight(x) + 4).sum::<usize>() + 2,
        _ => 8,
    }
}

/// written fills a text's {{paths}} from a record's data, up to MOST_TEXT and the paths left to read.
fn written(template: &str, data: &Value, left: &mut usize) -> String {
    let (mut out, mut rest) = (String::new(), template);
    while let Some((before, after)) = rest.split_once("{{") {
        out.push_str(before);
        let Some((path, tail)) = after.split_once("}}") else {
            out.push_str("{{");
            rest = after;
            break;
        };
        if *left == 0 {
            return out;
        }
        *left -= 1;
        let part = text(&at(data, path.trim()));
        if out.len() + part.len() > MOST_TEXT {
            out.extend(part.chars().take(MOST_TEXT.saturating_sub(out.len()) / 4));
            return out;
        }
        out.push_str(&part);
        rest = tail;
    }
    out.push_str(rest);
    out
}

impl LabelApi {
    /// type_key is the API as a type of layout.
    pub fn type_key(&self) -> String {
        format!("{TYPE}{}", self.slug)
    }

    /// heads are the first names of the paths the fields read: which relations the record's data must hold.
    fn heads(&self) -> Vec<String> {
        let set: BTreeSet<String> = self.fields.iter().flat_map(|f| paths(&f.from)).map(|p| p.split('.').next().unwrap_or("").to_string()).collect();
        set.into_iter().collect()
    }

    /// answer is what the API says of one record, from the record's whole data.
    fn answer(&self, data: &Map<String, Value>) -> Map<String, Value> {
        let whole = Value::Object(data.clone());
        let mut out = Map::new();
        let (mut left, mut room) = (MOST_PATHS, MOST_ANSWER);
        for f in &self.fields {
            let v = if f.from.contains("{{") {
                Value::String(written(&f.from, &whole, &mut left))
            } else if left == 0 {
                Value::Null
            } else {
                left -= 1;
                at(&whole, f.from.trim())
            };
            // A layout draws a list of rows as a table; a list of plain values is one line of text.
            let v = match v {
                Value::Array(a) if !a.iter().any(Value::is_object) => Value::String(text(&Value::Array(a))),
                Value::Null => Value::String(String::new()),
                v => v,
            };
            // Past what an answer holds, a field is blank.
            let size = weight(&v);
            let v = if size > room { Value::String(String::new()) } else { v };
            room -= size.min(room);
            out.insert(f.key.clone(), v);
        }
        out
    }

    /// variables are the API's fields as AnnexOne Desktop's designer offers them, each of the kind its value is.
    pub fn variables(&self, catalog: &[Value]) -> Vec<Value> {
        let mut out: Vec<Value> = self
            .fields
            .iter()
            .map(|f| {
                let found = catalog.iter().find(|v| v["key"] == f.from.trim());
                let mut v = json!({ "key": f.key, "label": if f.label.is_empty() { &f.key } else { &f.label }, "kind": found.map(|x| x["kind"].clone()).unwrap_or(json!("text")), "sample": "" });
                if let Some(items) = found.and_then(|x| x.get("items")) {
                    v["items"] = items.clone();
                }
                v
            })
            .collect();
        out.extend(super::desktopdata::business_variables().into_iter().filter(|b| !self.fields.iter().any(|f| b["key"] == f.key.as_str())));
        out
    }
}

/// apis_of are the company's APIs, for the Desktop's types and print jobs (the older modules' side of the database).
pub async fn apis_of(state: &AppState, tid: &str) -> Vec<LabelApi> {
    let rows = state.db.find_docs_by_tid(&state.db.main_db, "apis", tid).await.unwrap_or_default();
    let mut out: Vec<LabelApi> = rows.into_iter().filter_map(|(d, _)| crate::m::from_doc(d).ok()).collect();
    out.sort_by_key(|a| a.name.to_lowercase());
    out
}

/// run answers an API for one record: the fields it names, with the business's own details beside them.
pub async fn run(state: &AppState, actor: &AuthedActor, api: &LabelApi, kind: &str, id: &str) -> Result<(Map<String, Value>, Vec<Value>), crate::ops::AppErr> {
    if api.kind != kind {
        return Err(crate::ops::AppErr::Biz(format!("{} prints {}, not {kind}", api.name, api.kind)));
    }
    let (data, rels) = base_data(state, actor, super::desktopdata::type_of(kind), kind, id, &api.heads()).await?;
    let mut out: Map<String, Value> = super::desktopdata::business_variables().iter().filter_map(|b| b["key"].as_str()).filter_map(|k| data.get(k).map(|v| (k.to_string(), v.clone()))).collect();
    out.extend(api.answer(&data));
    Ok((out, rels))
}

// ----- the portal (the web app's Label APIs page) -----

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct ApiIn {
    name: String,
    about: String,
    kind: String,
    fields: Vec<ApiField>,
    /// A test run's record.
    record: String,
}

/// actor is the signed-in person as the Desktop's data code knows them.
fn actor(c: &Ctx) -> AuthedActor {
    let u = c.actor();
    AuthedActor {
        tenant_id: c.tenant().to_string(),
        user_id: u.id.clone(),
        name: u.name.clone(),
        email: u.email.clone(),
        role: u.role.clone(),
        root: u.root,
        ai_full: u.ai_full,
        upload_mb: u.upload_mb,
        csrf: String::new(),
        bearer: false,
        ip: c.ip.clone(),
        ua: c.header("user-agent").to_string(),
    }
}

/// clean_fields tidies an API's fields: names a layout can hold, each once, each reading something.
fn clean_fields(fields: Vec<ApiField>) -> Result<Vec<ApiField>, E> {
    let mut out: Vec<ApiField> = Vec::new();
    for f in fields {
        let f = ApiField { key: f.key.trim().to_string(), label: short_text(f.label.trim(), 60), from: f.from.trim().to_string() };
        if f.key.is_empty() && f.from.is_empty() {
            continue;
        }
        let named = f.key.len() <= 40 && f.key.starts_with(|ch: char| ch.is_ascii_alphabetic()) && f.key.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_');
        if !named {
            return Err(biz(format!("Name the field \"{}\" with letters, digits and _, starting with a letter", short_text(&f.key, 40))));
        }
        if f.from.is_empty() || f.from.len() > 400 {
            return Err(biz(format!("Choose where {} comes from", f.key)));
        }
        if out.iter().any(|x| x.key == f.key) {
            return Err(biz(format!("Two fields are called {}", f.key)));
        }
        // Past the limit it stops at once, as each field is compared with all those kept.
        if out.len() == MAX_FIELDS {
            return Err(biz(format!("An API answers 1 to {MAX_FIELDS} fields")));
        }
        out.push(f);
    }
    if out.is_empty() {
        return Err(biz(format!("An API answers 1 to {MAX_FIELDS} fields")));
    }
    if out.iter().map(|f| paths(&f.from).len()).sum::<usize>() > MOST_PATHS {
        return Err(biz(format!("An API reads up to {MOST_PATHS} values; name fewer in its texts")));
    }
    Ok(out)
}

async fn all(a: &A, tid: &str) -> Result<Vec<LabelApi>, E> {
    Ok(a.db.collection("apis").find_as::<LabelApi>(doc! {"tid": tid}, FindOpts::new().limit(MAX_APIS as i64)).await?)
}

/// tell has the designers on the company's computers read the APIs again (its open pages hear of it from the route).
async fn tell(a: &A, tid: &str) {
    super::desktop::to_printer(&a.old, tid, "", "layouts", json!({})).await;
}

/// list_apis: GET /api/apis, the company's APIs by name, and what an API can stand on (modules, with every value a
/// field can take from each).
pub async fn list_apis(a: A, c: Ctx) -> Res {
    let mut rows = all(&a, c.tenant()).await?;
    rows.sort_by_key(|r| r.name.to_lowercase());
    let rows: Vec<Value> = rows.iter().map(crate::m::json).collect();
    super::web::reply(200, &json!({"message": format!("{} label APIs", rows.len()), "data": rows, "modules": catalog(&actor(&c))}))
}

/// save_api: POST /api/apis {name, about, kind, fields: [{key, label, from}]} makes an API, PATCH /api/apis/:id changes
/// one. Its slug stays what it was made with, since layouts name it.
pub async fn save_api(a: A, c: Ctx) -> Res {
    let i: ApiIn = c.bind("Invalid API")?;
    let name = short_text(i.name.trim(), 60);
    if name.chars().count() < 2 {
        return Err(fail(400, "Name the API in 2 to 60 characters"));
    }
    if !is_source(&i.kind) {
        return Err(fail(400, "Choose what the API stands on"));
    }
    require_read(&c, &i.kind)?;
    let tid = c.tenant().to_string();
    // One save at a time, so two at once cannot both be the hundredth.
    let _lock = a.lock_tenant(&tid).await;
    let rows = all(&a, &tid).await?;
    let id = c.param("id").to_string();
    let before = if id.is_empty() {
        if rows.len() >= MAX_APIS {
            return Err(fail(409, format!("A company keeps up to {MAX_APIS} label APIs")));
        }
        None
    } else {
        Some(rows.iter().find(|r| r.id == id).cloned().ok_or_else(|| fail(404, "No such API"))?)
    };
    let t = now();
    let slug = match &before {
        Some(b) => b.slug.clone(),
        None => {
            // delivery-note, then delivery-note-2 when that one is taken; a name with no letters of its own is api.
            let base: String = name.to_lowercase().split(|ch: char| !ch.is_ascii_alphanumeric()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join("-");
            let base = if base.is_empty() { "api".to_string() } else { base };
            (1..).map(|n| if n == 1 { base.clone() } else { format!("{base}-{n}") }).find(|s| !rows.iter().any(|r| r.slug == *s)).unwrap_or(base)
        }
    };
    let api = LabelApi {
        id: before.as_ref().map(|b| b.id.clone()).unwrap_or_else(new_id),
        tenant_id: tid.clone(),
        name,
        slug,
        about: short_text(i.about.trim(), 200),
        kind: i.kind,
        fields: clean_fields(i.fields)?,
        by: c.actor().name.clone(),
        created_at: before.as_ref().map(|b| b.created_at).unwrap_or(t),
        updated_at: t,
    };
    let action = if before.is_some() { "updated label API" } else { "created label API" };
    let (ar, cr, pr, br) = (&a, &c, &api, &before);
    audit::tx(&a, || async move {
        ar.db.collection("apis").replace_one(doc! {"_id": &pr.id, "tid": cr.tenant()}, to_doc(pr), true).await?;
        audit::change(ar, cr, action, "apis", &pr.id, &pr.name, br.as_ref().map(audit::snap).as_ref(), Some(&audit::snap(pr))).await
    })
    .await?;
    tell(&a, &tid).await;
    ok(if before.is_some() { 200 } else { 201 }, &format!("{} saved", api.name), &api)
}

/// delete_api: DELETE /api/apis/:id, only while no layout prints it.
pub async fn delete_api(a: A, c: Ctx) -> Res {
    let Some(api) = a.db.collection("apis").find_one_as::<LabelApi>(doc! {"_id": c.param("id"), "tid": c.tenant()}, FindOpts::new()).await? else {
        return Err(fail(404, "No such API"));
    };
    let n = a.db.collection("printing_layouts").count(doc! {"tid": c.tenant(), "type": api.type_key()}).await?;
    if n > 0 {
        return Err(fail(409, format!("{n} layout{} {}. Delete them in AnnexOne Desktop first.", if n == 1 { " prints" } else { "s print" }, api.name)));
    }
    let (ar, cr, pr) = (&a, &c, &api);
    audit::tx(&a, || async move {
        ar.db.collection("apis").delete_one(doc! {"_id": &pr.id, "tid": cr.tenant()}).await?;
        audit::change(ar, cr, "deleted label API", "apis", &pr.id, &pr.name, Some(&audit::snap(pr)), None).await
    })
    .await?;
    tell(&a, c.tenant()).await;
    done(200, &format!("{} deleted", api.name))
}

/// test_api: POST /api/apis/test {kind, fields, record} answers an API as it would for a record, before it is saved.
pub async fn test_api(a: A, c: Ctx) -> Res {
    let i: ApiIn = c.bind("Invalid API")?;
    if !is_source(&i.kind) {
        return Err(fail(400, "Choose what the API stands on"));
    }
    require_read(&c, &i.kind)?;
    let api = LabelApi { name: "The API".into(), kind: i.kind.clone(), fields: clean_fields(i.fields)?, ..Default::default() };
    let (data, _) = run(&a.old, &actor(&c), &api, &i.kind, &i.record).await.map_err(|e| e.into_response("test_api"))?;
    // The business's details come with every answer; the test shows the API's own fields.
    let own: Map<String, Value> = data.into_iter().filter(|(k, _)| api.fields.iter().any(|f| f.key == *k)).collect();
    ok(200, "What the API answers", &own)
}

/// api_records: GET /api/apis/records?kind=&q= is a module's records to test an API on, newest first.
pub async fn api_records(a: A, c: Ctx) -> Res {
    let kind = c.query("kind");
    if !is_source(kind) {
        return Err(fail(400, "Choose what the API stands on"));
    }
    require_read(&c, kind)?;
    let rows = records_of(&a.old, &actor(&c), kind, c.query("q"), 20).await.map_err(E::from)?;
    ok(200, &format!("{} records", rows.len()), &rows)
}
