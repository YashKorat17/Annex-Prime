//! Each kind of record has a collection of its own, named after it: customers, products, racks, invoices, estimates,
//! payments, orders, expenses, commodities (metal stock), employees, works, wages and settlements. A document holds
//! its company (tid) and points at others by their IDs: an invoice at its customer (cus_id), its products
//! (lines.pro_id) and racks (lines.rac_id), a rack at its products (r_items.pro_id). Names are never copied onto the
//! documents that point at them; with_names reads them when a reply needs them. A document holds only the fields that
//! have a value, and save_record removes a field that was cleared.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use bson::{doc, Bson, Document};
use futures::future::join_all;

use super::util::now;
use super::A;
use crate::db::{Collection, Database, DbError, FindOpts, UpdateOpts};
use crate::m::Time;
use crate::mdl::{Company, Record};

/// MART_COLLECTIONS are AnnexMart's; they live in a database of their own (MART_DATABASE).
pub const MART_COLLECTIONS: [&str; 11] = ["biz_blocks", "chat_messages", "chats", "follows", "post_likes", "post_tags", "post_views", "post_watches", "posts", "profiles", "reel_taste"];

/// FILE_COLLECTIONS describe the uploads; they live in a database of their own (FILES_DATABASE), apart from the
/// records that point at them; the bytes themselves stay in UPLOAD_DIR.
pub const FILE_COLLECTIONS: [&str; 6] = ["files", "images", "post_uploads", "printing_files", "storage_items", "storage_uploads"];

/// STATS_RELATIONS and STATS_PREDICTIONS are the collections of the one statistics database from before v1.85 that
/// belong to its second and third layer now (general/layers); every other one is gathered data, the first layer's.
const STATS_RELATIONS: [&str; 4] = ["ai_pattern_checks", "ai_patterns", "deepdive", "news_model"];
const STATS_PREDICTIONS: [&str; 3] = ["ai_predictions", "ai_snapshots", "fc_predictions"];

/// stats_home is the database a collection of that one statistics database lives in now, by its name.
pub fn stats_home<'a>(a: &'a A, name: &str) -> &'a Database {
    if STATS_RELATIONS.contains(&name) {
        &a.rel
    } else if STATS_PREDICTIONS.contains(&name) {
        &a.pred
    } else {
        &a.pop
    }
}

/// db_of is the database a collection lives in: AnnexMart's and the uploads' in their own, the rest in the main one.
pub fn db_of<'a>(a: &'a A, name: &str) -> &'a Database {
    if MART_COLLECTIONS.contains(&name) {
        &a.mart
    } else if FILE_COLLECTIONS.contains(&name) {
        &a.files
    } else {
        &a.db
    }
}

/// col is the collection a kind of record, or any collection by its name, lives in.
pub fn col(a: &A, name: &str) -> Collection {
    db_of(a, name).collection(name)
}

/// live_scope matches a company's live records: not deleted, not settled.
pub fn live_scope(tid: &str) -> Document {
    doc! {"tid": tid, "is_delete": {"$ne": true}, "is_settle": {"$ne": true}}
}

/// find_records reads records of one kind; they carry their kind, which is their collection and not stored.
pub async fn find_records(a: &A, kind: &str, filter: Document, opts: FindOpts) -> Result<Vec<Record>, DbError> {
    let mut rows: Vec<Record> = col(a, kind).find_as(filter, opts).await?;
    for r in &mut rows {
        r.kind = kind.to_string();
    }
    Ok(rows)
}

/// find_record reads one record of one kind (NoDocuments when there is none).
pub async fn find_record(a: &A, kind: &str, filter: Document, opts: FindOpts) -> Result<Record, DbError> {
    let mut r: Record = col(a, kind).find_one_as(filter, opts).await?.ok_or(DbError::NoDocuments)?;
    r.kind = kind.to_string();
    Ok(r)
}

/// get_record finds a live record: deleted and settled ones cannot be edited, posted against or linked to.
pub async fn get_record(a: &A, tid: &str, kind: &str, id: &str) -> Result<Record, DbError> {
    let mut f = live_scope(tid);
    f.insert("_id", id);
    find_record(a, kind, f, FindOpts::new()).await
}

/// records_by_id reads a company's live records of one kind by their IDs.
pub async fn records_by_id(a: &A, tid: &str, kind: &str, ids: &[String]) -> Result<HashMap<String, Record>, DbError> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let mut f = live_scope(tid);
    f.insert("_id", doc! {"$in": ids});
    Ok(find_records(a, kind, f, FindOpts::new()).await?.into_iter().map(|r| (r.id.clone(), r)).collect())
}

/// read_company reads a company by its ID; reads outside a transaction come from the hot copy.
pub async fn read_company(a: &A, id: &str) -> Result<Company, DbError> {
    let in_tx = crate::db::in_tx();
    if !in_tx {
        if let Some(c) = a.hot.companies.get(id) {
            return Ok((*c).clone());
        }
    }
    let round = a.hot.companies.round(id);
    let c: Company = a.db.collection("companies").find_one_as(doc! {"_id": id}, FindOpts::new()).await?.ok_or(DbError::NoDocuments)?;
    if !in_tx {
        a.hot.companies.put_since(id, Arc::new(c.clone()), round);
    }
    Ok(c)
}

/// page_cursor is where a page of a list ends, for the next page to start after: the last record's creation time in
/// milliseconds ("-" when it has none: those list last) and its ID.
pub fn page_cursor(r: &Record) -> String {
    if r.created_at.is_zero() {
        format!("-.{}", r.id)
    } else {
        format!("{}.{}", r.created_at.ms(), r.id)
    }
}

pub const BAD_CURSOR: &str = "This list position is not valid; reload the page";

/// page_after reads a page of a list newest first (c_at, then _id: the order of the list index) after the cursor, or
/// the first page when after is blank, and the cursor for the next page ("" at the end). Each step reads one range of
/// that index, so a page costs the same however far down the list it is.
pub async fn page_after(a: &A, kind: &str, filter: &Document, after: &str, limit: i64) -> Result<(Vec<Record>, String), super::web::E> {
    let newest = doc! {"c_at": -1, "_id": 1};
    let by_id = doc! {"_id": 1};
    let mut steps: Vec<(Document, Document)> = vec![(doc! {}, newest.clone())];
    if !after.is_empty() {
        let Some((at, id)) = after.split_once('.') else { return Err(super::web::biz(BAD_CURSOR)) };
        if id.is_empty() || id.len() > 64 {
            return Err(super::web::biz(BAD_CURSOR));
        }
        if at == "-" {
            steps = vec![(doc! {"c_at": null, "_id": {"$gt": id}}, by_id)];
        } else {
            let ms: i64 = at.parse().map_err(|_| super::web::biz(BAD_CURSOR))?;
            let t = Time::from_ms(ms).bson();
            steps = vec![(doc! {"c_at": t, "_id": {"$gt": id}}, by_id.clone()), (doc! {"c_at": {"$lt": t}}, newest), (doc! {"c_at": null}, by_id)];
        }
    }
    let mut rows = Vec::new();
    for (where_, order) in steps {
        if rows.len() as i64 >= limit {
            break;
        }
        let found = find_records(a, kind, merge(filter, where_), FindOpts::new().sort(order).limit(limit - rows.len() as i64)).await?;
        rows.extend(found);
    }
    let next = if rows.len() as i64 == limit { rows.last().map(page_cursor).unwrap_or_default() } else { String::new() };
    Ok((rows, next))
}

/// record_fields are every stored field of a record, except _id and tid, which name the document.
pub fn record_fields() -> impl Iterator<Item = &'static str> {
    Record::BSON_FIELDS.iter().copied().filter(|f| *f != "-" && *f != "_id" && *f != "tid")
}

/// record_doc is a record as stored, with the search keys of its phones (each one's last ten digits), however it is
/// saved, so a business's phone is found among every company's customers by its index.
pub fn record_doc(r: &Record) -> Document {
    let mut d = crate::m::to_doc(r);
    let keys = super::util::phone_keys(&r.phones);
    if keys.is_empty() {
        d.remove("phk");
    } else {
        d.insert("phk", keys);
    }
    d
}

/// index_records puts saved records in the search index (or takes deleted and settled ones out of it), after the
/// request: search may lag a save by a moment, never hold it up.
pub fn index_records(a: &A, rows: &[Record]) {
    super::search::enqueue(a, rows.to_vec());
}

/// ensure_self_employee creates a company's built-in Self employee (the company itself, for works it does) when it
/// has none.
pub async fn ensure_self_employee(a: &A, tid: &str) -> Result<(), DbError> {
    if tid.is_empty() || a.self_emp_seen.lock().contains(tid) {
        return Ok(());
    }
    let filter = doc! {"tid": tid, "e_type": "self", "is_delete": {"$ne": true}, "is_settle": {"$ne": true}};
    match find_record(a, "employees", filter.clone(), FindOpts::new()).await {
        Ok(_) => {
            a.self_emp_seen.lock().insert(tid.to_string());
            return Ok(());
        }
        Err(e) if !e.is_no_docs() => return Err(e),
        Err(_) => {}
    }
    let _one = a.self_mu.lock().await;
    match find_record(a, "employees", filter, FindOpts::new()).await {
        Ok(_) => {
            a.self_emp_seen.lock().insert(tid.to_string());
            return Ok(());
        }
        Err(e) if !e.is_no_docs() => return Err(e),
        Err(_) => {}
    }
    let id = super::util::new_id();
    let at = now();
    let r = Record {
        code: format!("EMP-{}", id[..8].to_uppercase()),
        id,
        tenant_id: tid.to_string(),
        kind: "employees".into(),
        name: "Self".into(),
        employee_type: "self".into(),
        notes: "Company".into(),
        status: "active".into(),
        created_at: at,
        updated_at: at,
        ..Default::default()
    };
    col(a, "employees").insert_one(record_doc(&r)).await?;
    a.self_emp_seen.lock().insert(tid.to_string());
    index_records(a, std::slice::from_ref(&r));
    super::live::changed(a, tid, "records", "");
    Ok(())
}

/// save_record writes a record, new or changed, as an upsert: the fields holding a value are set and every other
/// field is removed, so a value cleared in the app leaves the document.
pub async fn save_record(a: &A, r: &Record) -> Result<(), DbError> {
    let mut d = record_doc(r);
    d.remove("_id");
    d.remove("tid");
    let mut unset = Document::new();
    for f in record_fields() {
        if !d.contains_key(f) {
            unset.insert(f, "");
        }
    }
    let mut update = doc! {"$set": d};
    if !unset.is_empty() {
        update.insert("$unset", unset);
    }
    col(a, &r.kind).update_one_opts(doc! {"_id": &r.id, "tid": &r.tenant_id}, update, UpdateOpts::upsert()).await?;
    sync_order_reminder(a, r).await;
    Ok(())
}

/// save_new_record inserts a newly created record.
pub async fn save_new_record(a: &A, r: &Record) -> Result<(), DbError> {
    col(a, &r.kind).insert_one(record_doc(r)).await?;
    sync_order_reminder(a, r).await;
    Ok(())
}

/// sync_order_reminder keeps an order's reminder in step with it: its due date, party and whether it is still open.
async fn sync_order_reminder(a: &A, r: &Record) {
    if r.kind == "orders" {
        crate::general::records_ext::sync_order_reminder(&a.old, &r.tenant_id, &crate::m::to_doc(r)).await;
    }
}

/// empty_value is what a document does not store: zero, blank, false, null, or an empty list or document.
pub fn empty_value(v: &Bson) -> bool {
    match v {
        Bson::Null | Bson::Undefined => true,
        Bson::Boolean(b) => !b,
        Bson::Int32(n) => *n == 0,
        Bson::Int64(n) => *n == 0,
        Bson::Double(f) => *f == 0.0,
        Bson::String(s) => s.is_empty(),
        Bson::Array(x) => x.is_empty(),
        Bson::Document(d) => d.is_empty(),
        Bson::DateTime(t) => t.timestamp_millis() == Time::default().ms(),
        _ => false,
    }
}

/// set_fields is an update that sets the fields holding a value and removes the empty ones, as save_record does.
pub fn set_fields(fields: Document) -> Document {
    let (mut set, mut unset) = (Document::new(), Document::new());
    for (k, v) in fields {
        if empty_value(&v) {
            unset.insert(k, "");
        } else {
            set.insert(k, v);
        }
    }
    let mut update = Document::new();
    if !set.is_empty() {
        update.insert("$set", set);
    }
    if !unset.is_empty() {
        update.insert("$unset", unset);
    }
    update
}

/// held matches a stored field equal to v; a zero v is stored as no field at all, which this matches too.
pub fn held(v: Bson) -> Bson {
    if empty_value(&v) {
        Bson::Document(doc! {"$in": [v, Bson::Null]})
    } else {
        v
    }
}

/// merge is a copy of a filter with more conditions.
pub fn merge(x: &Document, y: Document) -> Document {
    let mut m = x.clone();
    for (k, v) in y {
        m.insert(k, v);
    }
    m
}

/// party_of is the kind of party a record belongs to: work and work payments to employees, the rest to customers.
pub fn party_of(kind: &str) -> &'static str {
    if kind == "works" || kind == "wages" {
        "employees"
    } else {
        "customers"
    }
}

/// party_kind is the kind of party a record's cus_id points at.
pub fn party_kind(r: &Record) -> String {
    if r.kind == "settlements" {
        r.kind_type.clone()
    } else {
        party_of(&r.kind).to_string()
    }
}

/// rev_of is a record's revision: a short tag that changes with every save, so a form can tell the record changed
/// while it was open.
pub fn rev_of(r: &Record) -> String {
    if r.updated_at.is_zero() {
        return String::new();
    }
    super::util::hash12(&format!("{}|{}", r.id, r.updated_at.ms()))
}

/// with_names fills the names records show but do not store, from the documents they point at: the party, each
/// line's product and rack, each rack line's product, and the company an invoice reached. One query per collection,
/// reading the name alone. A name that cannot be read stays blank: it only labels a record.
pub async fn with_names(a: &A, rows: &mut [Record]) {
    if rows.is_empty() {
        return;
    }
    type Ref = (String, String);
    let mut resolved: HashMap<String, HashMap<Ref, String>> = HashMap::new();
    let mut want: HashMap<String, HashSet<Ref>> = HashMap::new();
    let mut ask = |kind: &str, tid: &str, id: &str| {
        if id.is_empty() {
            return;
        }
        let k = (tid.to_string(), id.to_string());
        let done = resolved.entry(kind.to_string()).or_default();
        if done.contains_key(&k) {
            return;
        }
        if let Some(n) = a.hot.names.get(&format!("{kind}|{tid}|{id}")) {
            done.insert(k, n);
            return;
        }
        want.entry(kind.to_string()).or_default().insert(k);
    };
    for r in rows.iter() {
        ask(&party_kind(r), &r.tenant_id, &r.customer_id);
        for l in &r.lines {
            ask("products", &r.tenant_id, &l.product_id);
            ask("racks", &r.tenant_id, &l.rack_id);
        }
        for i in &r.rack_items {
            ask("products", &r.tenant_id, &i.product_id);
        }
        ask("companies", "", &r.aes_to);
    }
    let reads = want.into_iter().map(|(kind, refs)| async move {
        let mut ids: Vec<String> = refs.iter().map(|r| r.1.clone()).collect::<HashSet<_>>().into_iter().collect();
        ids.sort();
        let mut filter = doc! {"_id": {"$in": ids}};
        if kind != "companies" {
            let mut tids: Vec<String> = refs.iter().map(|r| r.0.clone()).collect::<HashSet<_>>().into_iter().collect();
            tids.sort();
            if tids.len() == 1 {
                filter.insert("tid", tids.remove(0));
            } else {
                filter.insert("tid", doc! {"$in": tids});
            }
        }
        let found = col(a, &kind).find(filter, FindOpts::new().projection(doc! {"name": 1, "tid": 1})).await;
        (kind, found)
    });
    for (kind, found) in join_all(reads).await {
        match found {
            Ok(docs) => {
                let m = resolved.entry(kind.clone()).or_default();
                for d in docs {
                    let tid = if kind == "companies" { "" } else { d.get_str("tid").unwrap_or("") };
                    let (id, name) = (d.get_str("_id").unwrap_or(""), d.get_str("name").unwrap_or(""));
                    a.hot.names.put(&format!("{kind}|{tid}|{id}"), name.to_string());
                    m.insert((tid.to_string(), id.to_string()), name.to_string());
                }
            }
            Err(e) => tracing::warn!("reading {kind} names failed: {e}"),
        }
    }
    let name = |kind: &str, tid: &str, id: &str| resolved.get(kind).and_then(|m| m.get(&(tid.to_string(), id.to_string()))).cloned().unwrap_or_default();
    for r in rows.iter_mut() {
        r.rev = rev_of(r);
        r.customer_name = name(&party_kind(r), &r.tenant_id, &r.customer_id);
        r.aes_name = name("companies", "", &r.aes_to);
        for l in &mut r.lines {
            let n = name("products", &r.tenant_id, &l.product_id);
            if !n.is_empty() {
                l.description = n;
            }
            l.rack_name = name("racks", &r.tenant_id, &l.rack_id);
        }
        for i in &mut r.rack_items {
            i.product_name = name("products", &r.tenant_id, &i.product_id);
        }
    }
}

/// named is with_names for one record.
pub async fn named(a: &A, r: Record) -> Record {
    let mut rows = [r];
    with_names(a, &mut rows).await;
    let [r] = rows;
    r
}

/// name_ids lists the IDs of a company's records of these kinds whose name holds q; at most 500 a kind.
pub async fn name_ids(a: &A, tid: &str, q: &str, kinds: &[&str]) -> Result<Vec<String>, DbError> {
    let mut ids = Vec::new();
    // Every word of the search must be in the name, in any order: "milan chain 1 line 24m" finds "24m 1 Line Milan Chain".
    let names: Vec<Bson> = search_words(q).iter().map(|w| Bson::Document(doc! {"name": {"$regex": regex::escape(w), "$options": "i"}})).collect();
    for kind in kinds {
        let mut filter = doc! {"tid": tid};
        if names.is_empty() {
            filter.insert("name", doc! {"$regex": regex::escape(q), "$options": "i"});
        } else {
            filter.insert("$and", names.clone());
        }
        let found = col(a, kind).find(filter, FindOpts::new().projection(doc! {"_id": 1}).limit(500)).await?;
        ids.extend(found.into_iter().filter_map(|d| d.get_str("_id").ok().map(str::to_string)));
    }
    Ok(ids)
}

/// text_match finds records holding q in their own fields; text_filter adds the names of what they point at.
pub fn text_match(q: &str) -> Vec<Bson> {
    const FIELDS: [&str; 14] = ["name", "code", "phones", "bus_n", "hsn", "qr", "cat", "grp", "email", "gstin", "uname", "addr", "city", "purity"];
    let any = |w: &str| -> Vec<Bson> {
        let pattern = doc! {"$regex": regex::escape(w), "$options": "i"};
        FIELDS.iter().map(|f| Bson::Document(doc! {*f: pattern.clone()})).collect()
    };
    let words = search_words(q);
    if words.len() < 2 {
        return any(q);
    }
    // A search of several words finds the records holding each of them, in any field and in any order, so the
    // words of a name typed in another order still find it.
    let all: Vec<Bson> = words.iter().map(|w| Bson::Document(doc! {"$or": any(w)})).collect();
    let mut out = vec![Bson::Document(doc! {"$and": all})];
    // The whole text in one field still counts, so a phone number or an address with spaces is found as typed.
    out.extend(any(q));
    out
}

/// search_words are a search's words, lower case, each once, at most 8: every one of them must match.
pub fn search_words(q: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in q.split_whitespace().map(str::to_lowercase) {
        if !w.is_empty() && !out.contains(&w) && out.len() < 8 {
            out.push(w);
        }
    }
    out
}

/// text_filter finds the records holding q: in their own fields, or in the name of the party, product or rack they
/// point at.
pub async fn text_filter(a: &A, tid: &str, q: &str) -> Result<Vec<Bson>, DbError> {
    let mut or = text_match(q);
    let parties = name_ids(a, tid, q, &["customers", "employees"]).await?;
    let products = name_ids(a, tid, q, &["products"]).await?;
    let racks = name_ids(a, tid, q, &["racks"]).await?;
    if !parties.is_empty() {
        or.push(Bson::Document(doc! {"cus_id": {"$in": parties}}));
    }
    if !products.is_empty() {
        or.push(Bson::Document(doc! {"lines.pro_id": {"$in": products.clone()}}));
        or.push(Bson::Document(doc! {"r_items.pro_id": {"$in": products}}));
    }
    if !racks.is_empty() {
        or.push(Bson::Document(doc! {"lines.rac_id": {"$in": racks}}));
    }
    Ok(or)
}

/// STOCK_KINDS are the records whose saves can move a product's or rack's stock.
const STOCK_KINDS: [&str; 5] = ["products", "racks", "invoices", "retail", "works"];

/// watch_stock checks the company's low stock soon after a change that can move it.
pub fn watch_stock(a: &A, route: &str, kind: &str, tid: &str) {
    let mut moves = route == "/api/backups/:id/restore" || route == "/api/company/settings" || route == "/api/company";
    if route.starts_with("/api/records/") {
        moves = STOCK_KINDS.contains(&kind) || route.ends_with("/stock") || route.ends_with("/shift") || route.ends_with("/convert") || route.ends_with("/issue");
    }
    if moves {
        check_low_soon(a, tid);
    }
}

/// check_low_soon runs one check a few seconds after a run of changes, not one per change: a check reads every
/// product and rack with a limit, and scanning stock in makes many changes a minute. It sees them all.
pub fn check_low_soon(a: &A, tid: &str) {
    if tid.is_empty() || !a.low_wait.lock().insert(tid.to_string()) {
        return;
    }
    let (a, tid) = (a.clone(), tid.to_string());
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(10)).await;
        a.low_wait.lock().remove(&tid);
        super::notify::notify_low(&a, &tid).await;
    });
}

/// split_databases moves AnnexMart's and the uploads' collections out of the main database into their own, and
/// loses nothing on the way: a collection is copied a thousand documents at a time, checked, and only then dropped.
pub async fn split_databases(a: &A) {
    let names = match a.db.list_collection_names().await {
        Ok(n) => n,
        Err(e) => {
            tracing::warn!("moving collections to their own databases: {e}");
            return;
        }
    };
    for name in names {
        if !MART_COLLECTIONS.contains(&name.as_str()) && !FILE_COLLECTIONS.contains(&name.as_str()) {
            continue;
        }
        move_collection(&a.db.collection(&name), &col(a, &name), &name).await;
    }
}

/// split_statistics moves what the one statistics database from before v1.85 holds to its layer's own database, in the
/// same way: gathered data, relations, predictions. The old database is gone once its last collection has moved.
pub async fn split_statistics(a: &A) {
    let old = a.dbc.database(&a.cfg.stats_database);
    match old.list_collection_names().await {
        Ok(names) => {
            for name in names {
                move_collection(&old.collection(&name), &stats_home(a, &name).collection(&name), &name).await;
            }
        }
        Err(e) => tracing::warn!("moving the statistics to their layers' databases: {e}"),
    }
}

/// move_collection moves one collection to another database; one that could not be moved stays, for the next start.
async fn move_collection(from: &Collection, to: &Collection, name: &str) {
    let res = match from.count_limit(doc! {}, 1).await {
        Ok(0) => {
            let _ = from.drop().await;
            return;
        }
        Ok(_) => merge_collection(from, to).await,
        Err(e) => Err(e),
    };
    match res {
        Ok(()) => tracing::info!("moved {name} to the {} database", to.db_name()),
        Err(e) => tracing::warn!("moving {name} to the {} database failed; it stays in {} for now: {e}", to.db_name(), from.db_name()),
    }
}

async fn merge_collection(from: &Collection, to: &Collection) -> Result<(), DbError> {
    let mut after: Option<Bson> = None;
    loop {
        let filter = match &after {
            Some(id) => doc! {"_id": {"$gt": id.clone()}},
            None => doc! {},
        };
        let docs = from.find(filter, FindOpts::new().sort(doc! {"_id": 1}).limit(1000)).await?;
        if docs.is_empty() {
            break;
        }
        let ids: Vec<Bson> = docs.iter().filter_map(|d| d.get("_id").cloned()).collect();
        after = ids.last().cloned();
        // A document already in to was written there after the move began, so it is the newer and stays.
        match to.insert_many(docs, false).await {
            Ok(_) => {}
            Err(e) if e.is_dup() => {}
            Err(e) => return Err(e),
        }
        let n = to.count(doc! {"_id": {"$in": ids.clone()}}).await?;
        if n != ids.len() as i64 {
            return Err(DbError::msg(format!("{} of {} documents did not arrive", ids.len() as i64 - n, ids.len())));
        }
    }
    from.drop().await
}

