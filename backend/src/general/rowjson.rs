//! Records answered exactly as /api/records answers them (the Record model's JSON in mdl.rs), straight from the stored
//! documents a page holds (pages.rs): the field table comes from the model! definitions (scripts/gen-fields.py writes
//! rowjson_fields.rs), stored metals ("G", "S") read as their names, times as the API writes them (RFC 3339, trailing
//! zeros of the fraction dropped), and the names the records API's with_names fills (party, each line's product and
//! rack, each rack line's product, the company an AES bill went to) from the name maps.

use bson::{Bson, Document};
use rustc_hash::FxHashMap;
use serde_json::{json, Map, Value};

use crate::general::rowjson_fields::RECORD;
use crate::models::metal_from_bson;
use crate::ops::rev_of;
use crate::general::records_ext::{gstr, NameMaps};

/// One stored field: its bson name, the JSON name the API answers, and how its value reads.
pub struct F {
    pub b: &'static str,
    pub j: &'static str,
    pub t: T,
}

pub enum T {
    Plain,
    Metal,
    MetalArr,
    Time,
    One(&'static [F]),
    Arr(&'static [F]),
}

/// A bson time as the API's JSON writes a time: 2026-12-15T15:16:55.729Z, 2026-12-15T15:16:55Z.
fn time_json(ms: i64) -> Value {
    let Some(t) = chrono::DateTime::from_timestamp_millis(ms) else { return Value::Null };
    let frac = format!("{:03}", ms.rem_euclid(1000));
    let frac = frac.trim_end_matches('0');
    json!(format!("{}{}{}Z", t.format("%Y-%m-%dT%H:%M:%S"), if frac.is_empty() { "" } else { "." }, frac))
}

/// Any value with no field table of its own (strings, numbers, maps of metal to amount, lists of strings).
fn plain(v: &Bson) -> Option<Value> {
    Some(match v {
        Bson::String(s) => json!(s),
        Bson::Int32(n) => json!(n),
        Bson::Int64(n) => json!(n),
        Bson::Double(f) => json!(f),
        Bson::Boolean(b) => json!(b),
        Bson::DateTime(d) => time_json(d.timestamp_millis()),
        Bson::Array(a) => Value::Array(a.iter().filter_map(plain).collect()),
        Bson::Document(d) => Value::Object(d.iter().filter_map(|(k, v)| plain(v).map(|j| (k.clone(), j))).collect()),
        _ => return None,
    })
}

fn val(t: &T, v: &Bson) -> Option<Value> {
    match t {
        T::Plain => plain(v),
        T::Metal => v.as_str().map(|s| json!(metal_from_bson(s))),
        T::MetalArr => v.as_array().map(|a| Value::Array(a.iter().filter_map(Bson::as_str).map(|s| json!(metal_from_bson(s))).collect())),
        T::Time => match v {
            Bson::DateTime(d) => Some(time_json(d.timestamp_millis())),
            _ => None,
        },
        T::One(fs) => v.as_document().map(|d| Value::Object(obj(fs, d))),
        T::Arr(fs) => v.as_array().map(|a| Value::Array(a.iter().filter_map(Bson::as_document).map(|d| Value::Object(obj(fs, d))).collect())),
    }
}

/// A stored document's fields under their JSON names, as far as the table knows them.
pub fn obj(fs: &[F], d: &Document) -> Map<String, Value> {
    let mut m = Map::new();
    for f in fs {
        if let Some(v) = d.get(f.b) {
            if let Some(j) = val(&f.t, v) {
                m.insert(f.j.to_string(), j);
            }
        }
    }
    m
}

/// A record of a kind (its collection) as the records API answers it, before its names: with its kind and revision.
pub fn record(kind: &str, d: &Document) -> Map<String, Value> {
    let mut m = obj(&RECORD, d);
    m.insert("kind".into(), json!(kind));
    let u_at = d.get_datetime("u_at").map(|t| t.timestamp_millis()).unwrap_or(0);
    let rev = rev_of(&gstr(d, "_id"), u_at);
    if !rev.is_empty() {
        m.insert("rev".into(), json!(rev));
    }
    m
}

/// part is a record cut to the fields a page shows of it beside its own record (related.rs), by their JSON names, and its
/// lines to `lines`. Its ID and kind always come, and "part": a cut record is only shown, the app never saves one.
pub fn part(kind: &str, d: &Document, fields: &[&str], lines: &[&str]) -> Map<String, Value> {
    let mut m = Map::new();
    for f in RECORD.iter().filter(|f| f.j == "id" || fields.contains(&f.j)) {
        let Some(v) = d.get(f.b) else { continue };
        let j = match &f.t {
            T::Arr(fs) if f.j == "lines" => v.as_array().map(|a| Value::Array(a.iter().filter_map(Bson::as_document).map(|l| Value::Object(few(fs, l, lines))).collect())),
            t => val(t, v),
        };
        if let Some(j) = j {
            m.insert(f.j.to_string(), j);
        }
    }
    m.insert("kind".into(), json!(kind));
    m.insert("part".into(), json!(true));
    m
}

/// few is obj for some of the fields only.
fn few(fs: &[F], d: &Document, keep: &[&str]) -> Map<String, Value> {
    fs.iter().filter(|f| keep.contains(&f.j)).filter_map(|f| d.get(f.b).and_then(|v| val(&f.t, v)).map(|j| (f.j.to_string(), j))).collect()
}

/// hide_rates takes what employees are paid for each type of process out of a company's JSON, for a role that reads neither
/// works nor wages.
pub fn hide_rates(role: &str, company: &mut Value) {
    if crate::auth::can_read(role, "works") || crate::auth::can_read(role, "wages") {
        return;
    }
    for t in company.get_mut("processTypes").and_then(Value::as_array_mut).into_iter().flatten().filter_map(Value::as_object_mut) {
        t.retain(|k, _| !k.starts_with("employee"));
    }
}

/// seen is records' JSON as a role reads them, for a reply to a change: a product without who makes its steps and what they
/// are paid (hide_pay), whoever changed it.
pub fn seen<T: serde::Serialize>(role: &str, kind: &str, rows: &T) -> Value {
    let mut v = crate::m::json(rows);
    hide_pay(role, kind, &mut v);
    v
}

/// hide_pay takes who makes a product's steps and what they are paid out of its JSON (a record, or a list of them), for
/// a role that does not read works.
pub fn hide_pay(role: &str, kind: &str, v: &mut Value) {
    if kind != "products" || crate::auth::can_read(role, "works") {
        return;
    }
    for r in match v { Value::Array(a) => a.iter_mut().collect::<Vec<_>>(), one => vec![one] } {
        for p in r.get_mut("processes").and_then(Value::as_array_mut).into_iter().flatten().filter_map(Value::as_object_mut) {
            for k in ["employeeId", "employeeIds", "employeeRatePaise", "employeeRateMilli", "employeePieceRatePaise", "employeePieceRateMilli"] {
                p.remove(k);
            }
        }
    }
}

/// The names the records API's with_names gives a record: its party (an employee on works and wages, else a customer), each line's
/// product name (as its description) and rack, each rack line's product, and the company an AES bill went to.
pub fn name(kind: &str, d: &Document, m: &mut Map<String, Value>, names: &NameMaps, companies: &FxHashMap<String, String>) {
    let party = gstr(d, "cus_id");
    if !party.is_empty() {
        let of = if kind == "works" || kind == "wages" { &names.employees } else { &names.customers };
        if let Some(n) = of.get(&party) {
            m.insert("customerName".into(), json!(n));
        }
    }
    if let Some(n) = companies.get(&gstr(d, "aes_to")) {
        m.insert("aesName".into(), json!(n));
    }
    if let Some(Value::Array(lines)) = m.get_mut("lines") {
        for l in lines.iter_mut().filter_map(Value::as_object_mut) {
            if let Some(n) = l.get("productId").and_then(Value::as_str).and_then(|id| names.products.get(id)).cloned() {
                l.insert("description".into(), json!(n));
            }
            if let Some(n) = l.get("rackId").and_then(Value::as_str).and_then(|id| names.racks.get(id)).cloned() {
                l.insert("rackName".into(), json!(n));
            }
        }
    }
    if let Some(Value::Array(items)) = m.get_mut("rackItems") {
        for i in items.iter_mut().filter_map(Value::as_object_mut) {
            let n = i.get("productId").and_then(Value::as_str).and_then(|id| names.products.get(id)).cloned().unwrap_or_default();
            i.insert("productName".into(), json!(n));
        }
    }
}
