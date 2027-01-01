use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::Json;
use base64::Engine as _;
use bson::{doc, Bson, Document};
use chrono::Utc;
use dashmap::DashMap;
use futures::stream::StreamExt;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::auth::{
    access_for, active_user_public, authenticate_actor_ex, can_write, client_ip,
    desktop_plan, enforce_csrf, enforce_plan, enforce_public_rate_limit, enforce_rate_limit_named,
    fail_resp, require_read, require_write, AuthedActor,
};
use crate::db::FindOpts;
use crate::docdb::{encode_str_key, successor};
use crate::general::handlers::AppState;
use crate::models::Access;
use crate::ops::{
    bson_now_ms, new_token, new_uuid, ok_val, spawn_audit, AppErr,
};
use crate::general::records_ext::{bson_dt_rfc, gbool, gdt_ms, gi64, gstr, set_s};
use crate::general::auth::{
    account_try_key, authenticate_login, device_gate, fail_key, find_login_target, give_try, remember_device, spend_try, PrivLoginRequest, MAX_ACCOUNT_FAILS,
};
use crate::general::guard::const_eq;
use crate::general::live;
use crate::general::util::{bcrypt_ok, sha256_hex, DUMMY_HASH};
use crate::kv::Op;
use crate::general::settings::{company_doc_to_json, firm_companies, load_pin_secret, pin_hash, pin_live, update_company_print};

const PRINTER_PREFIX: &str = "apt_";
const PRINTER_ONLINE_TTL: u64 = 45;
const PRINTER_BEAT_DEFAULT: i64 = 60;
const MAX_LAYOUTS: usize = 100;
/// MAX_LAYOUTS_BYTES is how much a company's layouts take together: every list of them, and so every opening of the label page and
/// of the designer, reads them all.
const MAX_LAYOUTS_BYTES: i64 = 16 << 20;
/// MAX_LAYOUT_BYTES is one layout with the pictures drawn into it. All of a company's are read together to list them.
const MAX_LAYOUT_BYTES: usize = 2 << 20;
/// MAX_JOB_TEXT is what a print job may carry in itself; a PDF or a picture is a file of its own.
const MAX_JOB_TEXT: usize = 1 << 20;
/// MAX_WAITING is how many jobs wait for one computer.
const MAX_WAITING: usize = 50;
/// MAX_JOB is the longest one job is, whole: its layout, its data, its page and the rest.
const MAX_JOB: usize = 4 << 20;
/// MAX_WAITING_BYTES is how much the jobs on their way to one computer take together: they are read when it connects.
const MAX_WAITING_BYTES: i64 = 32 << 20;
/// How much one company's print jobs take a day: their files, which are kept for two days, and the jobs themselves, kept for
/// ninety. A busy shop prints a few dozen megabytes.
const DAY_FILES: i64 = 600 << 20;
const DAY_JOBS: i64 = 100 << 20;
/// PRINTED is what each company's jobs took today: the day, the files' bytes and the jobs'.
static PRINTED: std::sync::LazyLock<DashMap<String, (i64, i64, i64)>> = std::sync::LazyLock::new(DashMap::new);

/// day_has_room counts a job for its company, unless the day holds no more of them.
fn day_has_room(tid: &str, file: i64, job: i64) -> bool {
    let today = Utc::now().timestamp() / 86_400;
    if PRINTED.len() > 10_000 {
        PRINTED.retain(|_, v| v.0 == today);
    }
    let mut had = PRINTED.entry(tid.to_string()).or_insert((today, 0, 0));
    if had.0 != today {
        *had = (today, 0, 0);
    }
    if had.1 + file > DAY_FILES || had.2 + job > DAY_JOBS {
        return false;
    }
    had.1 += file;
    had.2 += job;
    true
}

/// size_of is how many documents a filter finds in a collection and their bytes together, worked out in the database.
async fn size_of(col: &str, filter: Document) -> Result<(i64, i64), AppErr> {
    let Some(a) = live::app() else { return Ok((0, 0)) };
    let all = a.db.collection(col).aggregate(vec![doc! {"$match": filter}, doc! {"$group": {"_id": null, "n": {"$sum": 1}, "bytes": {"$sum": {"$bsonSize": "$$ROOT"}}}}]).await.map_err(|e| AppErr::Internal(e.into()))?;
    Ok(all.first().map(|d| (gi64(d, "n"), gi64(d, "bytes"))).unwrap_or_default())
}

fn bytes_of(d: &Document) -> usize {
    bson::serialize_to_vec(d).map_or(usize::MAX, |v| v.len())
}
/// Wrong passwords for one login from one address before AnnexOne Desktop's sign-in rests for 15 minutes.
const MAX_DESKTOP_FAILS: i64 = 5;
const TOO_MANY_WRONG: &str = "Too many wrong passwords. Try again in 15 minutes, or reset your password.";
const MAX_PRINT_FILE: usize = 10 << 20;

static INPUT_LAST_DOC: std::sync::LazyLock<DashMap<String, Document>> = std::sync::LazyLock::new(DashMap::new);
static INPUT_PENDING: std::sync::LazyLock<DashMap<String, bool>> = std::sync::LazyLock::new(DashMap::new);
/// DESKTOP_TOKENS keeps, a minute at a time, the company and person each AnnexOne Desktop token reads the API as, so a
/// layout's or the Studio's reads cost no database read each.
static DESKTOP_TOKENS: std::sync::LazyLock<DashMap<String, (std::time::Instant, String, String)>> = std::sync::LazyLock::new(DashMap::new);

fn p_tok_hash(tok: &str) -> String { hex::encode(Sha256::digest(tok.as_bytes())) }
fn print_dev_key(state: &AppState, tid: &str, dev_id: &str) -> String { format!("annexprime:{}:print:device:{tid}:{dev_id}", state.cfg.database) }
fn print_beat_key(state: &AppState, tid: &str, dev_id: &str) -> String { format!("{}:beat", print_dev_key(state, tid, dev_id)) }
fn print_chan(state: &AppState, tid: &str, dev_id: &str) -> String { format!("annexprime:{}:print:chan:{tid}:{dev_id}", state.cfg.database) }
fn print_bcast(state: &AppState, tid: &str) -> String { format!("annexprime:{}:print:chan:{tid}:broadcast", state.cfg.database) }
fn print_input_chan(state: &AppState, tid: &str) -> String { format!("annexprime:{}:print:input:{tid}", state.cfg.database) }

fn short_text(s: &str, max_chars: usize) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max_chars).collect()
}

fn printer_beat_ttl(every: i64) -> u64 {
    let e = if every <= 0 { PRINTER_BEAT_DEFAULT } else { every.clamp(10, 120) };
    (e * 5 / 2) as u64
}

/// device_id_of is the device a computer is to a private company: its install ID.
pub fn device_id_of(dev: &Document) -> String {
    let cid = gstr(dev, "cid");
    format!("desktop:{}", sha256_hex(if cid.is_empty() { gstr(dev, "_id") } else { cid }.as_str()))
}

/// kept_out says a private company no longer opens on this computer, though it signed in before (its owner made the
/// company private since, or blocked the computer). It answers from the kept copy of the company, so each request asks.
async fn kept_out(dev: &Document, tid: &str) -> bool {
    let Some(a) = crate::general::live::app() else { return true };
    match crate::general::store::read_company(&a, tid).await {
        Ok(c) => crate::general::auth::device_kept_out(&c, &device_id_of(dev)),
        Err(_) => true,
    }
}

/// forget_token has a computer's token read nothing more at once (desktop_owner keeps tokens a minute).
pub fn forget_token(dev: &Document) {
    DESKTOP_TOKENS.remove(&gstr(dev, "tok_h"));
}

/// companies_of is the companies this computer may switch to, as AnnexOne Desktop lists them. A private one shows only
/// while the computer works in it: the web app's switch hides them too, and they open by signing in with their own
/// username.
async fn companies_of(state: &AppState, user: &Document, here: &Document) -> Vec<Value> {
    let all = firm_companies(state, user).await;
    let out: Vec<Value> = all.iter().filter(|c| !gbool(c, "priv") || gstr(c, "_id") == gstr(here, "_id")).map(printer_co_json).collect();
    if out.is_empty() { vec![printer_co_json(here)] } else { out }
}

/// Who may sign a computer in to AnnexOne Desktop: owner, admin, manager, or a custom role that opens Printing.
fn printer_role_ok(role: &str) -> bool { matches!(role, "owner" | "admin" | "manager") || crate::general::roles::level(role, "printing").unwrap_or(0) > 0 }

fn printer_user_json(u: &Document) -> Value {
    json!({
        "id": gstr(u, "_id"), "name": gstr(u, "name"), "username": gstr(u, "uname"),
        "email": gstr(u, "email"), "role": crate::general::roles::label(&gstr(u, "role")),
    })
}

fn printer_co_json(c: &Document) -> Value {
    json!({
        "id": gstr(c, "_id"), "name": gstr(c, "name"),
        "username": gstr(c, "uname"), "city": gstr(c, "city"),
        // How the company's barcodes and QR codes look (Settings → Printing): the start of every code drawn in a layout.
        "codes": super::settings::print_codes_json(c),
    })
}

fn device_to_json(d: &Document, user_name: &str, online: bool) -> Value {
    let connected = !gstr(d, "tok_h").is_empty();
    let printers: Vec<Value> = d.get_array("printers").ok().map(|a| a.iter().filter_map(Bson::as_document).map(|p| {
        json!({
            "name": gstr(p, "name"), "isDefault": gbool(p, "is_def"),
            "status": gstr(p, "status"), "kind": gstr(p, "kind"),
        })
    }).collect()).unwrap_or_default();
    let ports: Vec<String> = d.get_array("ports").ok().map(|a| a.iter().filter_map(Bson::as_str).map(String::from).collect()).unwrap_or_default();
    let mut m = json!({
        "id": gstr(d, "_id"), "name": gstr(d, "name"), "hostname": gstr(d, "hostname"),
        "os": gstr(d, "os"), "ip": gstr(d, "ip"), "version": gstr(d, "ver"),
        "printers": printers, "defaultPrinter": gstr(d, "def_printer"),
        "isDefault": gbool(d, "is_def"), "ports": ports,
        "userId": gstr(d, "uid"), "userName": user_name,
        "connected": connected, "online": online && connected,
    });
    let mo = m.as_object_mut().unwrap();
    if let Some(at) = bson_dt_rfc(d, "in_at") { mo.insert("signedInAt".into(), json!(at)); }
    if let Some(at) = bson_dt_rfc(d, "seen") { mo.insert("lastSeen".into(), json!(at)); }
    if let Some(at) = bson_dt_rfc(d, "c_at") { mo.insert("createdAt".into(), json!(at)); }
    if let Ok(pc) = d.get_document("port_cfg") { mo.insert("portConfig".into(), bson_doc_to_json(pc)); }
    if let Ok(li) = d.get_document("last_in") { mo.insert("lastInput".into(), device_input_to_json(li)); }
    m
}

fn bson_doc_to_json(d: &Document) -> Value {
    let mut m = Map::new();
    for (k, v) in d { m.insert(k.clone(), bson_val_to_json(v)); }
    Value::Object(m)
}

fn bson_val_to_json(v: &Bson) -> Value {
    match v {
        Bson::Null => Value::Null,
        Bson::Boolean(b) => json!(b),
        Bson::Int32(n) => json!(n),
        Bson::Int64(n) => json!(n),
        Bson::Double(f) => json!(f),
        Bson::String(s) => json!(s),
        Bson::DateTime(dt) => json!(chrono::DateTime::<Utc>::from_timestamp_millis(dt.timestamp_millis()).map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)).unwrap_or_default()),
        Bson::Array(a) => Value::Array(a.iter().map(bson_val_to_json).collect()),
        Bson::Document(d) => bson_doc_to_json(d),
        other => json!(other.to_string()),
    }
}

fn json_to_bson(v: &Value) -> Bson {
    match v {
        Value::Null => Bson::Null,
        Value::Bool(b) => Bson::Boolean(*b),
        Value::Number(n) => if let Some(i) = n.as_i64() { Bson::Int64(i) } else { Bson::Double(n.as_f64().unwrap_or(0.0)) },
        Value::String(s) => Bson::String(s.clone()),
        Value::Array(a) => Bson::Array(a.iter().map(json_to_bson).collect()),
        Value::Object(m) => {
            let mut d = Document::new();
            for (k, val) in m { d.insert(k.clone(), json_to_bson(val)); }
            Bson::Document(d)
        }
    }
}

fn device_input_to_json(d: &Document) -> Value {
    let mut o = json!({
        "deviceId": gstr(d, "dev_id"), "deviceName": gstr(d, "dev_name"),
        "port": gstr(d, "port"), "rawValue": gstr(d, "raw"), "trimmedValue": gstr(d, "trimmed"),
        "timestamp": bson_dt_rfc(d, "at").unwrap_or_default(),
    });
    let oo = o.as_object_mut().unwrap();
    let num = d.get_f64("num").or_else(|_| d.get_i64("num").map(|n| n as f64)).unwrap_or(0.0);
    if num != 0.0 { oo.insert("numericValue".into(), json!(num)); }
    for (jk, bk) in [("unit", "unit"), ("kind", "kind"), ("scale", "scale")] {
        let s = gstr(d, bk);
        if !s.is_empty() { oo.insert(jk.into(), json!(s)); }
    }
    if let Ok(vals) = d.get_array("vals") {
        let vs: Vec<Value> = vals.iter().filter_map(Bson::as_document).map(|x| {
            json!({
                "field": gstr(x, "f"), "label": gstr(x, "l"), "trimmedValue": gstr(x, "t"),
                "numericValue": x.get_f64("n").or_else(|_| x.get_i64("n").map(|n| n as f64)).unwrap_or(0.0),
                "unit": gstr(x, "u"),
            })
        }).collect();
        if !vs.is_empty() { oo.insert("values".into(), Value::Array(vs)); }
    }
    o
}

fn job_doc_to_json(d: &Document) -> Value {
    let mut o = json!({
        "id": gstr(d, "_id"), "deviceId": gstr(d, "dev"), "type": gstr(d, "type"),
        "title": gstr(d, "title"), "autoPrint": gbool(d, "auto"), "status": gstr(d, "status"),
        "createdAt": bson_dt_rfc(d, "c_at").unwrap_or_default(),
    });
    let oo = o.as_object_mut().unwrap();
    for (jk, bk) in [("printer", "printer"), ("content", "content"), ("url", "url"), ("fileType", "f_type"), ("error", "err"), ("createdBy", "by")] {
        let s = gstr(d, bk);
        if !s.is_empty() { oo.insert(jk.into(), json!(s)); }
    }
    if gi64(d, "copies") != 0 { oo.insert("copies".into(), json!(gi64(d, "copies"))); }
    if gbool(d, "file") { oo.insert("file".into(), json!(true)); }
    if gi64(d, "size") != 0 { oo.insert("size".into(), json!(gi64(d, "size"))); }
    if let Ok(pg) = d.get_document("page") { oo.insert("page".into(), bson_doc_to_json(pg)); }
    if let Ok(lay) = d.get_document("layout") { oo.insert("layout".into(), layout_doc_to_json(lay, false)); }
    let dj = gstr(d, "data");
    if !dj.is_empty() {
        if let Ok(parsed) = serde_json::from_str::<Value>(&dj) { oo.insert("data".into(), parsed); }
    }
    if let Some(ua) = bson_dt_rfc(d, "u_at") { oo.insert("updatedAt".into(), json!(ua)); }
    o
}

fn layout_doc_to_json(d: &Document, preset: bool) -> Value {
    let mut m = json!({
        "id": gstr(d, "_id"), "name": gstr(d, "name"), "type": gstr(d, "type"),
        "paper": gstr(d, "paper"), "widthMm": d.get_f64("w_mm").or_else(|_| d.get_i64("w_mm").map(|n| n as f64)).unwrap_or(50.0),
        "heightMm": d.get_f64("h_mm").or_else(|_| d.get_i64("h_mm").map(|n| n as f64)).unwrap_or(25.0),
        "isDefault": gbool(d, "is_def"),
        "margins": d.get_document("mrg").map(|mg| json!({
            "top": mg.get_f64("t").unwrap_or(0.0), "right": mg.get_f64("r").unwrap_or(0.0),
            "bottom": mg.get_f64("b").unwrap_or(0.0), "left": mg.get_f64("l").unwrap_or(0.0),
        })).unwrap_or_else(|_| json!({ "top": 0, "right": 0, "bottom": 0, "left": 0 })),
        "elements": d.get_array("elements").ok().map(|a| a.iter().map(bson_val_to_json).collect::<Vec<_>>()).unwrap_or_default(),
    });
    let mo = m.as_object_mut().unwrap();
    if preset { mo.insert("preset".into(), json!(true)); }
    if gbool(d, "use_type") { mo.insert("useForType".into(), json!(true)); }
    for (jk, bk) in [("fontFamily", "font"), ("background", "bg"), ("description", "desc"), ("updatedBy", "u_by")] {
        let s = gstr(d, bk);
        if !s.is_empty() { mo.insert(jk.into(), json!(s)); }
    }
    if let Ok(fs) = d.get_array("fonts") { mo.insert("fonts".into(), Value::Array(fs.iter().map(bson_val_to_json).collect())); }
    if let Ok(lp) = d.get_document("lp") { mo.insert("labelProps".into(), bson_doc_to_json(lp)); }
    if let Ok(vs) = d.get_array("vars") { mo.insert("variables".into(), Value::Array(vs.iter().map(bson_val_to_json).collect())); }
    if let Some(ca) = bson_dt_rfc(d, "c_at") { mo.insert("createdAt".into(), json!(ca)); }
    if let Some(ua) = bson_dt_rfc(d, "u_at") { mo.insert("updatedAt".into(), json!(ua)); }
    m
}

fn preset_layouts_json() -> Vec<Value> {
    vec![
        json!({
            "id": "preset-product-50x25", "name": "Product QR label 50 × 25 mm", "type": "product",
            "paper": "label", "widthMm": 50.0, "heightMm": 25.0, "isDefault": true, "preset": true,
            "margins": { "top": 0, "right": 0, "bottom": 0, "left": 0 },
            "elements": [
                { "id": "p1", "type": "field", "field": "name", "x": 1, "y": 0.8, "width": 44, "height": 4.6, "fontSize": 10, "fontWeight": "bold", "align": "center" },
                { "id": "p2", "type": "field", "field": "grossWeight", "label": "Gross Wt :", "x": 1, "y": 6.5, "width": 30, "height": 3.6, "fontSize": 7, "align": "left" },
                { "id": "p3", "type": "field", "field": "lessWeight", "label": "Less Wt :", "x": 1, "y": 10.2, "width": 30, "height": 3.6, "fontSize": 7, "align": "left" },
                { "id": "p4", "type": "field", "field": "netWeight", "label": "Net Wt :", "x": 1, "y": 13.9, "width": 30, "height": 3.6, "fontSize": 7, "fontWeight": "bold", "align": "left" },
                { "id": "p5", "type": "field", "field": "mark", "x": 1, "y": 19.2, "width": 30, "height": 4.4, "fontSize": 10, "fontWeight": "bold", "align": "center" },
                { "id": "p6", "type": "qrcode", "field": "qrCode", "x": 32.5, "y": 6.2, "width": 11, "height": 11 },
                { "id": "p7", "type": "field", "field": "code", "x": 31.5, "y": 18, "width": 13, "height": 3, "fontSize": 5.5, "align": "center" },
                { "id": "p8", "type": "line", "x": 45.2, "y": 0, "width": 0.3, "height": 25, "stroke": 0.3 },
                { "id": "p9", "type": "field", "field": "size", "label": "SIZE ", "x": 45.6, "y": 0, "width": 4.4, "height": 25, "fontSize": 6, "fontWeight": "bold", "align": "center", "rotate": 270 }
            ]
        }),
        json!({
            "id": "preset-product-barcode-50x25", "name": "Product barcode label 50 × 25 mm", "type": "product",
            "paper": "label", "widthMm": 50.0, "heightMm": 25.0, "isDefault": false, "preset": true,
            "margins": { "top": 1, "right": 1, "bottom": 1, "left": 1 },
            "elements": [
                { "id": "k1", "type": "field", "field": "name", "x": 2, "y": 1.5, "width": 46, "height": 5, "fontSize": 9, "fontWeight": "bold", "align": "center" },
                { "id": "k2", "type": "field", "field": "netWeight", "label": "Net ", "x": 2, "y": 7.5, "width": 22, "height": 4, "fontSize": 7, "align": "left" },
                { "id": "k4", "type": "field", "field": "touch", "label": "Purity ", "x": 26, "y": 7.5, "width": 22, "height": 4, "fontSize": 7, "align": "right" },
                { "id": "k3", "type": "barcode", "field": "qrCode", "x": 3, "y": 14, "width": 44, "height": 9, "barcodeType": "CODE128", "showValue": true }
            ]
        }),
    ]
}

/// layout_types_json are the types a layout can be: the built-in ones, then one for each API the company made (apis.rs).
fn layout_types_json(actor: &AuthedActor, own: &[crate::general::apis::LabelApi]) -> Vec<Value> {
    let defs: [(&str, &str, &str, &[&str], &str); 10] = [
        ("product", "Product label", "label", &["products"], "A tag or label on a product"),
        ("invoice", "Invoice", "sheet", &["invoices", "retail", "estimates", "orders"], "Invoices, retail bills, estimates and orders"),
        ("retail", "Retail invoice", "roll", &["retail", "invoices", "estimates", "orders"], "Counter & retail bills, thermal receipts"),
        ("rack", "Rack label", "label", &["racks", "products"], "A shelf, tray or safe label"),
        ("customer", "Party card", "label", &["customers", "employees"], "An address label or parcel sticker"),
        ("payment", "Payment", "sheet", &["payments"], "Payment receipts and vouchers"),
        ("work", "Work", "sheet", &["works"], "A work entry"),
        ("statement", "Customer statement", "sheet", &["customers"], "A customer's statement for a period"),
        ("employee", "Employee statement", "sheet", &["employees"], "An employee's statement"),
        ("custom", "Custom layout", "label", &["products", "invoices", "retail", "estimates", "orders", "payments", "works", "racks", "customers", "employees", "wages", "expenses", "commodities"], "Custom layouts with your own size, paper, and fields"),
    ];
    // Each type with every variable its jobs carry (desktopdata.rs fills them), so the designer offers what prints.
    let mut out: Vec<Value> = defs.iter().map(|(k, n, p, recs, desc)| {
        json!({ "key": k, "name": n, "paper": p, "records": recs, "description": desc, "variables": crate::general::desktopdata::type_variables(k) })
    }).collect();
    let catalog = if own.is_empty() { Vec::new() } else { crate::general::desktopdata::catalog(actor) };
    for x in own {
        // An API on a module this person may not read is not theirs to print.
        let Some(module) = catalog.iter().find(|m| m["kind"] == x.kind.as_str()) else { continue };
        let vars = module["variables"].as_array().cloned().unwrap_or_default();
        let about = if x.about.is_empty() { format!("Your API on {}", x.kind) } else { x.about.clone() };
        out.push(json!({ "key": x.type_key(), "name": x.name, "paper": "label", "records": [x.kind], "description": about, "api": true, "variables": x.variables(&vars) }));
    }
    out
}

// =========================================================================
// Auth for AnnexOne Desktop (`apt_` token) — NEVER opens browser routes
// =========================================================================

async fn authenticate_printer(state: &AppState, headers: &HeaderMap, feature: &str) -> Result<(AuthedActor, Document, Access), Response> {
    let auth_hdr = headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or("");
    let tok = if auth_hdr.len() > 7 && auth_hdr[..7].eq_ignore_ascii_case("bearer ") {
        auth_hdr[7..].trim()
    } else { "" };
    if !tok.starts_with(PRINTER_PREFIX) || tok.len() != PRINTER_PREFIX.len() + 64 {
        return Err(fail_resp(401, "Sign in to AnnexOne Desktop"));
    }
    let th = p_tok_hash(tok);
    let Some((dev, _)) = state.db.find_one_unique(&state.db.main_db, "printing_devices", "tok_h_1", &encode_str_key(&th)).await.ok().flatten() else {
        return Err(fail_resp(401, "This computer was signed out of AnnexOne Desktop. Sign in again."));
    };
    let tid = gstr(&dev, "tid");
    let uid = gstr(&dev, "uid");
    if kept_out(&dev, &tid).await {
        return Err(fail_resp(401, "This company is private now and does not open on this computer. Sign in again, and its owner can accept the computer."));
    }
    let user = active_user_public(&state.db, &state.redis, &state.auth, &uid, &tid).await?;
    if !printer_role_ok(&user.role) {
        let did = gstr(&dev, "_id");
        let _ = state.db.update_doc_with(&state.db.main_db, "printing_devices", &did, |old| {
            let mut n = old.clone(); n.remove("tok_h"); Ok(Some((n, ())))
        }).await;
        return Err(fail_resp(401, "The account that signed in this computer can no longer print for the company. Sign in again."));
    }
    let access = access_for(&state.db, &state.redis, &state.auth, &tid).await.map_err(|_| fail_resp(503, "Could not check your plan; try again in a moment"))?;
    if !access.suspended.is_empty() {
        return Err(fail_resp(423, &format!("AnnexOne suspended this account: {}. Report a problem from Customer care, or contact AnnexOne.", access.suspended)));
    }
    let need = if feature.is_empty() { "printing" } else { feature };
    if !access.has(need) {
        if access.free || access.plan.eq_ignore_ascii_case("free") {
            return Err(fail_resp(402, "Free plan accounts cannot use AnnexOne Desktop. Please upgrade to a paid plan."));
        }
        return Err(fail_resp(402, &format!("Your plan ({}) does not include {need}. Ask AnnexOne to change your plan.", access.plan)));
    }
    let actor = AuthedActor {
        tenant_id: tid, user_id: user.id, name: user.name, email: user.email, role: user.role,
        root: user.root, ai_full: user.ai_full, upload_mb: user.upload_mb, csrf: String::new(), bearer: true,
        ip: client_ip(headers), ua: headers.get("user-agent").and_then(|v| v.to_str().ok()).unwrap_or("").to_string(),
    };
    enforce_rate_limit_named(&actor, "printer", 240, 60, &state.redis).await?;
    Ok((actor, dev, access))
}

/// desktop_owner is the company and person an AnnexOne Desktop token (apt_…) reads the rest of the API as (guard.rs and
/// auth.rs take it in place of a session, for GETs alone): the one who signed this computer in, while it stays signed in
/// and that person may still print for the company (owner, admin or manager). None for anything else.
pub async fn desktop_owner(db: &crate::docdb::DocDb, tok: &str) -> Option<(String, String)> {
    if !tok.starts_with(PRINTER_PREFIX) || tok.len() != PRINTER_PREFIX.len() + 64 {
        return None;
    }
    let th = p_tok_hash(tok);
    if let Some(e) = DESKTOP_TOKENS.get(&th) {
        if e.0.elapsed() < Duration::from_secs(60) {
            return Some((e.1.clone(), e.2.clone()));
        }
    }
    let (dev, _) = db.find_one_unique(&db.main_db, "printing_devices", "tok_h_1", &encode_str_key(&th)).await.ok().flatten()?;
    let (tid, uid) = (gstr(&dev, "tid"), gstr(&dev, "uid"));
    let (user, _) = db.get_doc(&db.main_db, "users", &uid).await.ok().flatten()?;
    if !printer_role_ok(&gstr(&user, "role")) || kept_out(&dev, &tid).await {
        DESKTOP_TOKENS.remove(&th);
        return None;
    }
    DESKTOP_TOKENS.insert(th, (std::time::Instant::now(), tid.clone(), uid.clone()));
    Some((tid, uid))
}

pub async fn to_printer(state: &AppState, tid: &str, dev_id: &str, event: &str, data: Value) -> i64 {
    let payload = json!({ "e": event, "d": data }).to_string();
    let ch = if dev_id.is_empty() { print_bcast(state, tid) } else { print_chan(state, tid, dev_id) };
    state.redis.publish_raw(&ch, &payload).await.unwrap_or(0)
}

async fn online_flags(state: &AppState, devs: &[Document]) -> Vec<bool> {
    if devs.is_empty() { return Vec::new(); }
    let mut keys = Vec::with_capacity(devs.len() * 2);
    for d in devs {
        let tid = gstr(d, "tid");
        let id = gstr(d, "_id");
        keys.push(print_dev_key(state, &tid, &id));
        keys.push(print_beat_key(state, &tid, &id));
    }
    let ex = state.redis.exists_many(&keys).await;
    ex.chunks(2).map(|c| c.first().copied().unwrap_or(false) && c.get(1).copied().unwrap_or(false)).collect()
}

/// MAX_DEVICES is how many computers a company has in AnnexOne Desktop.
const MAX_DEVICES: usize = 100;

async fn upsert_printing_device(
    state: &AppState,
    tid: &str,
    cid: &str,
    uid: &str,
    tok_h: &str,
    name: &str,
    hostname: &str,
    os: &str,
    ver: &str,
    ip: &str,
) -> Result<Document, AppErr> {
    let mut uk = encode_str_key(tid);
    uk.extend_from_slice(&encode_str_key(cid));
    let now = bson_now_ms();
    let existing = state.db.find_one_unique(&state.db.main_db, "printing_devices", "tid_1_cid_1", &uk).await?;
    let mut dev = if let Some((old, _)) = existing {
        let id = gstr(&old, "_id");
        // Whoever was signed in on it before stops hearing of its jobs now: their open stream ends with their token.
        forget_token(&old);
        let _ = to_printer(state, tid, &id, "replaced", json!({})).await;
        let res = state.db.update_doc_with(&state.db.main_db, "printing_devices", &id, |cur| {
            let mut n = cur.clone();
            n.insert("name", name); set_s(&mut n, "hostname", hostname); set_s(&mut n, "os", os);
            set_s(&mut n, "ver", ver); n.insert("ip", ip); n.insert("seen", now); n.insert("uid", uid);
            n.insert("in_at", now); n.insert("tok_h", tok_h);
            Ok(Some((n, ())))
        }).await?;
        res.map(|(_, a, _)| a).unwrap_or(old)
    } else {
        // The computers signed in longest ago make room, so the list stays one a person can look through.
        let mut held = state.db.find_docs_by_tid(&state.db.main_db, "printing_devices", tid).await?;
        if held.len() >= MAX_DEVICES {
            held.sort_by_key(|(d, _)| gdt_ms(d, "seen"));
            for (old, _) in held.iter().take(held.len() + 1 - MAX_DEVICES) {
                forget_token(old);
                let old_id = gstr(old, "_id");
                let _ = to_printer(state, tid, &old_id, "replaced", json!({})).await;
                state.db.delete_doc(&state.db.main_db, "printing_devices", &old_id).await?;
            }
        }
        let id = new_uuid();
        let mut d = doc! {
            "_id": &id, "tid": tid, "cid": cid, "name": name, "ip": ip, "seen": now,
            "uid": uid, "in_at": now, "tok_h": tok_h, "c_at": now,
        };
        set_s(&mut d, "hostname", hostname);
        set_s(&mut d, "os", os);
        set_s(&mut d, "ver", ver);
        state.db.insert_doc(&state.db.main_db, "printing_devices", &id, &d).await?;
        d
    };
    let defs = state.db.query_idx_docs(&state.db.main_db, "printing_devices", "tid_1_is_def_1", encode_str_key(tid), None, None, false, false, Some(1)).await.unwrap_or_default();
    if defs.is_empty() {
        let id = gstr(&dev, "_id");
        dev.insert("is_def", true);
        let _ = state.db.update_doc_with(&state.db.main_db, "printing_devices", &id, |cur| {
            let mut n = cur.clone(); n.insert("is_def", true); Ok(Some((n, ())))
        }).await;
    }
    Ok(dev)
}

// =========================================================================
// /api/desktop/* and /api/printer/* handlers
// =========================================================================

pub async fn printer_login(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    if let Err(r) = enforce_public_rate_limit(&headers, "printer-login", 10, 60, &state.redis).await { return r; }
    let login = body.get("login").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
    let pw = body.get("password").and_then(Value::as_str).unwrap_or("");
    let cid = body.get("clientId").and_then(Value::as_str).unwrap_or("");
    if pw.is_empty() || pw.len() > 72 || login.is_empty() || login.len() > 254 {
        return fail_resp(400, "Enter your email or username, and your password");
    }
    if !(16..=64).contains(&cid.len()) || !cid.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return fail_resp(400, "Update AnnexOne Desktop: this copy sent no install ID");
    }
    let ip = client_ip(&headers);
    let wrong = || fail_resp(401, "Email, username or password is incorrect");
    let Some(a) = live::app() else { return fail_resp(503, "The server is restarting; try again in a moment") };
    // The same checks as signing in on the web (auth.rs), with the same counts: an active account, wrong passwords from
    // this address and for the account from every address, the company the login or its password names, and the devices
    // a private company opens on.
    let fails = fail_key(&ip, &login);
    if !spend_try(&a, &fails, MAX_DESKTOP_FAILS).await { return fail_resp(429, TOO_MANY_WRONG); }
    let Ok((user, company, target)) = find_login_target(&a, &login).await else {
        // As long as a real check takes, so the time of the answer does not say whether the account exists.
        bcrypt_ok(pw, DUMMY_HASH).await;
        return wrong();
    };
    let device = device_id_of(&doc! {"cid": cid});
    let tries = account_try_key(&a, &user.id, &device).await;
    if !spend_try(&a, &tries, MAX_ACCOUNT_FAILS).await {
        bcrypt_ok(pw, DUMMY_HASH).await;
        return fail_resp(429, TOO_MANY_WRONG);
    }
    let (company, home, mut matched) = authenticate_login(&a, &user, company, &target, pw, true).await;
    // A company without a password of its own opens with the account's, as it does on the company switch below.
    if !matched && company.id == target && company.firm_password.is_empty() && !company.private {
        matched = bcrypt_ok(pw, &user.password_hash).await;
    }
    if !matched {
        return wrong();
    }
    give_try(&a, &tries).await;
    state.redis.del(&fails).await;
    let (user_doc, co_doc) = match (state.db.get_doc(&state.db.main_db, "users", &user.id).await, state.db.get_doc(&state.db.main_db, "companies", &company.id).await) {
        (Ok(Some((u, _))), Ok(Some((c, _)))) => (u, c),
        _ => return fail_resp(503, "Could not sign in; try again in a moment"),
    };
    if !printer_role_ok(&gstr(&user_doc, "role")) {
        return fail_resp(403, "Only the owner, an admin or a manager can sign in AnnexOne Desktop");
    }
    if user_doc.get_datetime("del_at").is_ok() || co_doc.get_datetime("del_at").is_ok() {
        return fail_resp(423, "This account is locked while it is being deleted. Sign in on the web to keep it.");
    }
    let tid = gstr(&co_doc, "_id");
    let access = match access_for(&state.db, &state.redis, &state.auth, &tid).await {
        Ok(x) => x,
        Err(_) => return fail_resp(503, "Could not check your plan; try again in a moment"),
    };
    if access.free || access.plan.eq_ignore_ascii_case("free") {
        return fail_resp(402, "Free plan accounts cannot use AnnexOne Desktop. Please upgrade to a paid plan.");
    }
    if !access.has("printing") {
        return fail_resp(402, "Your plan does not include AnnexOne Desktop, or the account is suspended. Ask AnnexOne to change your plan.");
    }
    let name_in = short_text(body.get("name").and_then(Value::as_str).unwrap_or(""), 60);
    let host_in = short_text(body.get("hostname").and_then(Value::as_str).unwrap_or(""), 80);
    let name = if !name_in.is_empty() { name_in } else if !host_in.is_empty() { host_in.clone() } else { "Printing computer".into() };
    // This computer is one device to a private company, by its install ID. Asking again renews the request it made, so
    // the owner is asked once; once they accept it, signing in here again goes through.
    remember_device(&a, &user.id, &device).await;
    let ask = PrivLoginRequest { id: sha256_hex(&format!("{tid}:{device}"))[..32].into(), device_id: device, device_name: format!("AnnexOne Desktop on {name}"), home, ..Default::default() };
    match device_gate(&a, &user, &company, ask).await {
        Ok(None) => {}
        Ok(Some(_)) => return fail_resp(403, &format!("{} opens only on devices its owner accepted. Accept this computer in AnnexOne on a device already signed in, then sign in here again.", company.name)),
        Err(r) => return r,
    }
    let token = format!("{PRINTER_PREFIX}{}", new_token());
    let dev = match upsert_printing_device(
        &state, &tid, cid, &gstr(&user_doc, "_id"), &p_tok_hash(&token), &name, &host_in,
        &short_text(body.get("os").and_then(Value::as_str).unwrap_or(""), 80),
        &short_text(body.get("version").and_then(Value::as_str).unwrap_or(""), 20), &ip,
    ).await {
        Ok(d) => d,
        Err(e) => return e.into_response("printer_login"),
    };
    if !crate::general::auth::secrets_hold(&a, &user.id, &user.password_hash, &company.id, &company.firm_password, company.private).await {
        super::settings::end_printer(&state, &dev, crate::general::auth::CHANGED_NOW).await;
        return fail_resp(409, crate::general::auth::CHANGED_NOW);
    }
    state.redis.publish_changed(&tid, "printing", "", false);
    spawn_audit(&state.db, &AuthedActor {
        tenant_id: tid.clone(), user_id: gstr(&user_doc, "_id"), name: gstr(&user_doc, "name"), email: gstr(&user_doc, "email"), role: gstr(&user_doc, "role"),
        root: false, ai_full: false, upload_mb: 0, csrf: String::new(), bearer: true, ip: ip.clone(), ua: "AnnexOne Desktop".into(),
    }, "signed in on AnnexOne Desktop", "printing_devices", &gstr(&dev, "_id"), &format!("Signed in on {name}"), "POST", "/api/desktop/login", None::<&Value>, None::<&Value>);
    ok_val(
        StatusCode::OK,
        &format!("Signed in as {} · {}", gstr(&user_doc, "name"), gstr(&co_doc, "name")),
        json!({
            "token": token, "device": device_to_json(&dev, &gstr(&user_doc, "name"), false),
            "user": printer_user_json(&user_doc), "company": printer_co_json(&co_doc),
            "companies": companies_of(&state, &user_doc, &co_doc).await,
            "plan": desktop_plan(&access),
        }),
    )
}

pub async fn printer_me(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let (actor, dev, access) = match authenticate_printer(&state, &headers, "").await { Ok(v) => v, Err(r) => return r };
    let Some((co, _)) = state.db.get_doc(&state.db.main_db, "companies", &actor.tenant_id).await.ok().flatten() else {
        return fail_resp(404, "Company not found");
    };
    let Some((u, _)) = state.db.get_doc(&state.db.main_db, "users", &actor.user_id).await.ok().flatten() else {
        return fail_resp(401, "Account unavailable");
    };
    let on = online_flags(&state, std::slice::from_ref(&dev)).await.first().copied().unwrap_or(false);
    ok_val(
        StatusCode::OK,
        &format!("Signed in as {} · {}", actor.name, gstr(&co, "name")),
        json!({
            "device": device_to_json(&dev, &actor.name, on), "user": printer_user_json(&u),
            "company": printer_co_json(&co),
            "companies": companies_of(&state, &u, &co).await,
            "plan": desktop_plan(&access),
        }),
    )
}

pub async fn printer_switch_company(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let (actor, dev, _) = match authenticate_printer(&state, &headers, "").await { Ok(v) => v, Err(r) => return r };
    let target_id = body.get("companyId").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let mpin = body.get("mpin").and_then(Value::as_str).unwrap_or("");
    if target_id.is_empty() { return fail_resp(400, "Select a company and enter its M-PIN"); }
    let Some((u, _)) = state.db.get_doc(&state.db.main_db, "users", &actor.user_id).await.ok().flatten() else {
        return fail_resp(401, "Account unavailable");
    };
    let fids: Vec<String> = std::iter::once(gstr(&u, "tid")).chain(u.get_array("firms").ok().into_iter().flat_map(|a| a.iter().filter_map(Bson::as_str).map(String::from))).collect();
    if !fids.contains(&target_id) { return fail_resp(404, "This company is not on your account"); }
    let Some((target_co, _)) = state.db.get_doc(&state.db.main_db, "companies", &target_id).await.ok().flatten() else {
        return fail_resp(404, "Company not found");
    };
    if target_co.get_datetime("del_at").is_ok() { return fail_resp(423, "This company is locked while it is being deleted"); }
    if gbool(&target_co, "priv") { return fail_resp(423, &format!("{} is private: sign in to it directly with its own password", gstr(&target_co, "name"))); }
    let t_access = match access_for(&state.db, &state.redis, &state.auth, &target_id).await {
        Ok(x) => x,
        Err(_) => return fail_resp(503, "Could not check your plan; try again in a moment"),
    };
    if t_access.free || t_access.plan.eq_ignore_ascii_case("free") || !t_access.has("printing") {
        return fail_resp(402, "Free plan accounts cannot use AnnexOne Desktop. Please upgrade to a paid plan.");
    }
    // Tries are counted before they are checked, so ones sent side by side cannot pass the limit, and for the person and
    // the company they switch to, from whatever computer: an M-Pin has only a million values.
    let tries = format!("annexprime:desktop-switch:{}:{target_id}", actor.user_id);
    let tries_day = format!("{tries}:day");
    for (key, secs, most) in [(&tries, 15 * 60, 5), (&tries_day, 24 * 3600, 20)] {
        match state.redis.incr_rate_limit(key, secs).await {
            Ok(n) if n <= most => {}
            Ok(_) => return fail_resp(429, &format!("Too many wrong tries for {}. Try again later, or sign in to it with its own username and password.", gstr(&target_co, "name"))),
            Err(_) => return fail_resp(503, "Could not switch company; try again in a moment"),
        }
    }
    let mut matched = false;
    let digits = mpin.len() == 6 && mpin.bytes().all(|b| b.is_ascii_digit());
    if let (true, Ok((secret, kid))) = (digits, load_pin_secret(&state)) {
        let rows = state.db.query_idx_docs(&state.db.main_db, "mpins", "uid_1_c_at_1", encode_str_key(&actor.user_id), None, None, false, false, None).await.unwrap_or_default();
        for (p, _) in rows {
            if gstr(&p, "tid") != target_id || !pin_live(&p, &kid) { continue; }
            let salt = p.get_binary_generic("salt").map(|b| b.as_slice()).unwrap_or(&[]);
            let hash = p.get_binary_generic("hash").map(|b| b.as_slice()).unwrap_or(&[]);
            if const_eq(&pin_hash(&secret, &gstr(&p, "dev"), &target_id, mpin, salt), hash) {
                matched = true;
                let pk = gstr(&p, "_id");
                let now = bson_now_ms();
                let _ = state.db.update_doc_with(&state.db.main_db, "mpins", &pk, |old| {
                    let mut n = old.clone(); n.insert("fails", 0i64); n.insert("used", now); Ok(Some((n, ())))
                }).await;
                break;
            }
        }
    }
    if !matched {
        let h = if target_id == gstr(&u, "tid") || gstr(&target_co, "fpw_h").is_empty() { gstr(&u, "pwd_h") } else { gstr(&target_co, "fpw_h") };
        matched = bcrypt_ok(mpin, &h).await;
    }
    if !matched { return fail_resp(422, &format!("Incorrect M-PIN or password for {}", gstr(&target_co, "name"))); }
    // Only wrong tries count: this one is taken off the day's again.
    state.redis.del(&tries).await;
    let _ = state.redis.one(Op::IncrWindow(tries_day, -1, Duration::from_secs(24 * 3600))).await;

    let cid = if gstr(&dev, "cid").is_empty() { gstr(&dev, "_id") } else { gstr(&dev, "cid") };
    let token = format!("{PRINTER_PREFIX}{}", new_token());
    let new_dev = match upsert_printing_device(
        &state, &target_id, &cid, &actor.user_id, &p_tok_hash(&token),
        &gstr(&dev, "name"), &gstr(&dev, "hostname"), &gstr(&dev, "os"), &gstr(&dev, "ver"), &client_ip(&headers),
    ).await {
        Ok(d) => d,
        Err(e) => return e.into_response("printer_switch_company"),
    };
    let holds = match live::app() {
        Some(a) => crate::general::auth::secrets_hold(&a, &actor.user_id, &gstr(&u, "pwd_h"), &target_id, &gstr(&target_co, "fpw_h"), false).await,
        None => false,
    };
    if !holds {
        super::settings::end_printer(&state, &new_dev, crate::general::auth::CHANGED_NOW).await;
        return fail_resp(409, crate::general::auth::CHANGED_NOW);
    }
    if gstr(&dev, "tid") != target_id {
        let old_id = gstr(&dev, "_id");
        let _ = state.db.update_doc_with(&state.db.main_db, "printing_devices", &old_id, |old| {
            let mut n = old.clone(); n.remove("tok_h"); Ok(Some((n, ())))
        }).await;
        let _ = to_printer(&state, &gstr(&dev, "tid"), &old_id, "revoked", json!({ "message": format!("Switched to {}", gstr(&target_co, "name")) })).await;
        state.redis.del(&print_dev_key(&state, &gstr(&dev, "tid"), &old_id)).await;
        state.redis.publish_changed(&gstr(&dev, "tid"), "printing", "", false);
    }
    state.redis.publish_changed(&target_id, "printing", "", false);
    ok_val(
        StatusCode::OK,
        &format!("Switched to {}", gstr(&target_co, "name")),
        json!({
            "token": token, "device": device_to_json(&new_dev, &actor.name, false),
            "user": printer_user_json(&u), "company": printer_co_json(&target_co),
            "companies": companies_of(&state, &u, &target_co).await,
            "plan": desktop_plan(&t_access),
        }),
    )
}

pub async fn printer_heartbeat(State(state): State<Arc<AppState>>, headers: HeaderMap, body: Option<Json<Value>>) -> Response {
    let (actor, dev, _) = match authenticate_printer(&state, &headers, "").await { Ok(v) => v, Err(r) => return r };
    let b = body.map(|Json(v)| v).unwrap_or(Value::Null);
    let every = b.get("every").and_then(Value::as_i64).unwrap_or(0);
    let bk = print_beat_key(&state, &actor.tenant_id, &gstr(&dev, "_id"));
    let back = state.redis.set_get_ex(&bk, "1", printer_beat_ttl(every)).await.ok().flatten().is_none();
    let mut changed = false;
    let printers_in = b.get("printers").and_then(Value::as_array).cloned();
    let def_p = b.get("defaultPrinter").and_then(Value::as_str).map(|s| short_text(s, 200));
    let name_in = b.get("name").and_then(Value::as_str).map(|s| short_text(s, 60));
    let ver_in = b.get("version").and_then(Value::as_str).map(|s| short_text(s, 20));
    let need_write = printers_in.is_some()
        || def_p.as_deref().is_some_and(|p| !p.is_empty() && p != gstr(&dev, "def_printer"))
        || name_in.as_deref().is_some_and(|n| !n.is_empty() && n != gstr(&dev, "name"))
        || ver_in.as_deref().is_some_and(|v| !v.is_empty() && v != gstr(&dev, "ver"));
    if need_write {
        let ip = client_ip(&headers);
        let now = bson_now_ms();
        let did = gstr(&dev, "_id");
        let _ = state.db.update_doc_with(&state.db.main_db, "printing_devices", &did, |old| {
            let mut n = old.clone();
            if let Some(ref ps) = printers_in {
                let list: Vec<Bson> = ps.iter().take(64).filter_map(|p| {
                    let nm = short_text(p.get("name").and_then(Value::as_str).unwrap_or(""), 200);
                    if nm.is_empty() { return None; }
                    let kind = p.get("kind").and_then(Value::as_str).unwrap_or("document");
                    let k = if matches!(kind, "label" | "receipt" | "document" | "virtual") { kind } else { "document" };
                    let mut pd = doc! { "name": nm, "kind": k };
                    if p.get("isDefault").and_then(Value::as_bool).unwrap_or(false) { pd.insert("is_def", true); }
                    set_s(&mut pd, "status", &short_text(p.get("status").and_then(Value::as_str).unwrap_or(""), 40));
                    Some(Bson::Document(pd))
                }).collect();
                n.insert("printers", list);
            }
            if let Some(ref p) = def_p { if !p.is_empty() { n.insert("def_printer", p); } }
            if let Some(ref nm) = name_in { if !nm.is_empty() { n.insert("name", nm); } }
            if let Some(ref v) = ver_in { if !v.is_empty() { n.insert("ver", v); } }
            n.insert("seen", now); n.insert("ip", &ip);
            Ok(Some((n, ())))
        }).await;
        changed = true;
    }
    if changed || back { state.redis.publish_changed(&actor.tenant_id, "printing", "", false); }
    ok_val(StatusCode::OK, "Up to date", Value::Null)
}

pub async fn printer_logout(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let (actor, dev, _) = match authenticate_printer(&state, &headers, "").await { Ok(v) => v, Err(r) => return r };
    let did = gstr(&dev, "_id");
    let _ = state.db.update_doc_with(&state.db.main_db, "printing_devices", &did, |old| {
        let mut n = old.clone(); n.remove("tok_h"); Ok(Some((n, ())))
    }).await;
    forget_token(&dev);
    let _ = to_printer(&state, &actor.tenant_id, &did, "revoked", json!({ "message": "Signed out" })).await;
    state.redis.del(&print_dev_key(&state, &actor.tenant_id, &did)).await;
    state.redis.publish_changed(&actor.tenant_id, "printing", "", false);
    ok_val(StatusCode::OK, "Signed out", Value::Null)
}

pub async fn printer_events(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let (actor, dev, _) = match authenticate_printer(&state, &headers, "").await { Ok(v) => v, Err(r) => return r };
    let tid = actor.tenant_id.clone();
    let did = gstr(&dev, "_id");
    let Some(slot) = crate::general::live::app().and_then(|a| crate::general::live::open_stream(&a, &format!("desktop:{did}"))) else {
        return fail_resp(429, "This computer has too many connections open; the app tries again");
    };
    let mut ps = match state.redis.pubsub().await {
        Ok(p) => p,
        Err(_) => return fail_resp(503, "Live printing is unavailable; the app tries again"),
    };
    if ps.subscribe(print_chan(&state, &tid, &did)).await.is_err() || ps.subscribe(print_bcast(&state, &tid)).await.is_err() {
        return fail_resp(503, "Live printing is unavailable; the app tries again");
    }
    let conn_id = new_token()[..16].to_string();
    let dk = print_dev_key(&state, &tid, &did);
    let bk = print_beat_key(&state, &tid, &did);
    let _ = state.redis.set_str_ex(&dk, &conn_id, PRINTER_ONLINE_TTL).await;
    let _ = state.redis.set_str_ex(&bk, "1", printer_beat_ttl(0)).await;
    state.redis.publish_changed(&tid, "printing", "", false);

    // Load queued/sent jobs waiting in the last 24h.
    let since_ms = Utc::now().timestamp_millis() - 24 * 3600 * 1000;
    let mut pending_events = Vec::new();
    for st in ["queued", "sent"] {
        let mut c_lo = encode_str_key(&did);
        c_lo.extend_from_slice(&encode_str_key(st));
        let c_hi = successor(&c_lo);
        let rows = state.db.query_idx_docs(&state.db.main_db, "printing_jobs", "tid_1_dev_1_status_1_c_at_1", encode_str_key(&tid), Some(c_lo), c_hi, false, false, Some(MAX_WAITING as i32)).await.unwrap_or_default();
        for (j, _) in rows {
            if gdt_ms(&j, "c_at") >= since_ms {
                let data = job_doc_to_json(&j).to_string();
                pending_events.push(Ok::<Event, Infallible>(Event::default().event("job").data(data)));
                if st == "queued" {
                    let jid = gstr(&j, "_id");
                    let now = bson_now_ms();
                    let _ = state.db.update_doc_with(&state.db.main_db, "printing_jobs", &jid, |old| {
                        let mut n = old.clone(); n.insert("status", "sent"); n.insert("u_at", now); Ok(Some((n, ())))
                    }).await;
                }
            }
        }
    }

    let st_clone = state.clone();
    let (role, token) = (actor.role.clone(), crate::general::guard::desktop_token(&headers).to_string());
    let tid_c = tid.clone();
    let dk_c = dk.clone();
    let conn_c = conn_id.clone();
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Event, Infallible>>(64);
    tokio::spawn(async move {
        let _slot = slot;
        let _ = tx.send(Ok(Event::default().comment("connected"))).await;
        for ev in pending_events { if tx.send(ev).await.is_err() { return; } }
        let mut msg_stream = ps.into_on_message();
        let mut ping = tokio::time::interval(Duration::from_secs(15));
        ping.tick().await;
        loop {
            tokio::select! {
                _ = tx.closed() => break,
                _ = ping.tick() => {
                    if !st_clone.redis.exists(&bk).await { break; }
                    if desktop_owner(&st_clone.db, &token).await.is_none() {
                        let gone = json!({ "message": "This computer was signed out of AnnexOne Desktop. Sign in again." }).to_string();
                        let _ = tx.send(Ok(Event::default().event("revoked").data(gone))).await;
                        break;
                    }
                    let _ = st_clone.redis.set_str_ex(&dk_c, &conn_c, PRINTER_ONLINE_TTL).await;
                    if tx.send(Ok(Event::default().comment("ping"))).await.is_err() { break; }
                }
                opt = msg_stream.next() => {
                    let Some(msg) = opt else { break };
                    let Ok(payload) = msg.get_payload::<String>() else { continue };
                    let Ok(ev) = serde_json::from_str::<Value>(&payload) else { continue };
                    let ename = ev.get("e").and_then(Value::as_str).unwrap_or("");
                    if ename.is_empty() { continue; }
                    if ename == "replaced" { break; }
                    // A notice reaches the computers of those whose role opens what it is about, as on the web.
                    if ename == "notice" && !crate::general::roles::notice_opens(&role, ev.pointer("/d/link").and_then(Value::as_str).unwrap_or("")) { continue; }
                    let edata = ev.get("d").cloned().unwrap_or_else(|| json!({})).to_string();
                    if tx.send(Ok(Event::default().event(ename).data(edata))).await.is_err() { break; }
                    if ename == "revoked" { break; }
                }
            }
        }
        st_clone.redis.release_if_eq(&dk_c, &conn_c).await;
        st_clone.redis.publish_changed(&tid_c, "printing", "", false);
    });

    let mut resp = Sse::new(tokio_stream::wrappers::ReceiverStream::new(rx))
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)).text("ping"))
        .into_response();
    resp.headers_mut().insert(axum::http::header::HeaderName::from_static("x-accel-buffering"), HeaderValue::from_static("no"));
    resp
}

pub async fn printer_job_file(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let (actor, dev, _) = match authenticate_printer(&state, &headers, "").await { Ok(v) => v, Err(r) => return r };
    let Some((f, _)) = state.db.get_doc(&state.db.files_db, "printing_files", &id).await.ok().flatten() else {
        return fail_resp(404, "This job's file is gone (files are kept for two days); send the job again");
    };
    if gstr(&f, "tid") != actor.tenant_id || gstr(&f, "dev") != gstr(&dev, "_id") {
        return fail_resp(404, "This job's file is gone (files are kept for two days); send the job again");
    }
    let mime = gstr(&f, "type");
    let data = f.get_binary_generic("data").cloned().unwrap_or_default();
    let mut resp = Response::new(axum::body::Body::from(data));
    resp.headers_mut().insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if let Ok(hv) = HeaderValue::from_str(&mime) { resp.headers_mut().insert(CONTENT_TYPE, hv); }
    resp
}

pub async fn printer_job_status(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>, Json(body): Json<Value>) -> Response {
    let (actor, dev, _) = match authenticate_printer(&state, &headers, "").await { Ok(v) => v, Err(r) => return r };
    let status = body.get("status").and_then(Value::as_str).unwrap_or("");
    if !matches!(status, "received" | "printing" | "printed" | "failed" | "cancelled") {
        return fail_resp(400, "Status must be one of received, printing, printed, failed, cancelled");
    }
    let did = gstr(&dev, "_id");
    let err_s = short_text(body.get("error").and_then(Value::as_str).unwrap_or(""), 300);
    let prn_s = short_text(body.get("printer").and_then(Value::as_str).unwrap_or(""), 200);
    let now = bson_now_ms();
    let res = state.db.update_doc_with(&state.db.main_db, "printing_jobs", &id, |old| {
        if gstr(old, "tid") != actor.tenant_id || gstr(old, "dev") != did { return Ok(None); }
        let mut n = old.clone();
        n.insert("status", status); n.insert("u_at", now);
        if err_s.is_empty() { n.remove("err"); } else { n.insert("err", &err_s); }
        if !prn_s.is_empty() { n.insert("printer", &prn_s); }
        Ok(Some((n, ())))
    }).await;
    match res {
        Ok(Some(_)) => {
            state.redis.publish_changed(&actor.tenant_id, "printing", "", false);
            ok_val(StatusCode::OK, &format!("Job {status}"), Value::Null)
        }
        Ok(None) => fail_resp(404, "This computer has no such job"),
        Err(e) => AppErr::Internal(e).into_response("printer_job_status"),
    }
}

pub async fn printer_layout_types(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let (actor, _, _) = match authenticate_printer(&state, &headers, "").await { Ok(v) => v, Err(r) => return r };
    let list = layout_types_json(&actor, &crate::general::apis::apis_of(&state, &actor.tenant_id).await);
    ok_val(StatusCode::OK, &format!("{} layout types", list.len()), list)
}

pub async fn printer_list_layouts(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let (actor, _, _) = match authenticate_printer(&state, &headers, "").await { Ok(v) => v, Err(r) => return r };
    list_layouts_inner(&state, &actor.tenant_id).await
}

async fn list_layouts_inner(state: &AppState, tid: &str) -> Response {
    let _seat = match crate::general::guard::old_seat().await { Ok(s) => s, Err(r) => return r };
    let mut list = preset_layouts_json();
    if let Ok(rows) = state.db.query_idx_docs(&state.db.main_db, "printing_layouts", "tid_1_u_at_-1", encode_str_key(tid), None, None, false, false, Some(MAX_LAYOUTS as i32)).await {
        for (d, _) in rows { list.push(layout_doc_to_json(&d, false)); }
    }
    ok_val(StatusCode::OK, &format!("{} layouts", list.len()), list)
}

/// clean_elements is a layout's elements as they are kept: a list of up to 500. Their sizes and places are numbers and
/// their colours read as colours, since pages and computers draw them as they come; what does not is left out. A picture's
/// address on this server is one of a stored image: whoever opens the label asks for it as themselves.
fn clean_elements(v: &Value) -> Option<Vec<Bson>> {
    const NUMBERS: [&str; 8] = ["x", "y", "width", "height", "rotate", "fontSize", "stroke", "quiet"];
    let list = v.as_array().filter(|a| a.len() <= 500)?;
    let colour = |s: &str| s.len() <= 40 && s.chars().all(|c| c.is_ascii_alphanumeric() || "#(),.% -_".contains(c));
    let clean = |e: &Map<String, Value>| {
        let kept = e.iter().filter(|(k, v)| match k.as_str() {
            k if NUMBERS.contains(&k) => v.is_number() || v.as_str().is_some_and(|s| s.trim().parse::<f64>().is_ok_and(f64::is_finite)),
            "color" | "fill" => v.as_str().is_some_and(colour),
            "value" if e.get("type").and_then(Value::as_str) == Some("image") => v.as_str().is_none_or(|s| {
                let id = s.trim().strip_prefix("/api/images/").map(|x| x.strip_suffix("?size=thumb").unwrap_or(x));
                !s.trim_start().starts_with(['/', '\\']) || id.is_some_and(|x| (1..=64).contains(&x.len()) && x.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
            }),
            _ => true,
        });
        json_to_bson(&Value::Object(kept.map(|(k, v)| (k.clone(), v.clone())).collect()))
    };
    Some(list.iter().filter_map(Value::as_object).map(clean).collect())
}

pub async fn printer_save_layout(State(state): State<Arc<AppState>>, headers: HeaderMap, id_opt: Option<Path<String>>, Json(body): Json<Value>) -> Response {
    let (actor, _, _) = match authenticate_printer(&state, &headers, "layouts").await { Ok(v) => v, Err(r) => return r };
    let id = id_opt.map(|Path(s)| s).unwrap_or_default();
    if id.starts_with("preset-") { return fail_resp(400, "A built-in layout cannot be changed; save it as a new layout"); }
    let name = short_text(body.get("name").and_then(Value::as_str).unwrap_or(""), 80);
    if let Err(r) = require_write(&actor, "printing") { return r; }
    let ltype = body.get("type").and_then(Value::as_str).unwrap_or("custom").trim().to_string();
    let paper = body.get("paper").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let w_mm = body.get("widthMm").and_then(Value::as_f64).unwrap_or(0.0);
    let h_mm = body.get("heightMm").and_then(Value::as_f64).unwrap_or(0.0);
    if name.is_empty() || !(5.0..=2000.0).contains(&w_mm) || !(0.0..=5000.0).contains(&h_mm) {
        return fail_resp(400, "Name the layout in 1–80 characters and keep width 5–2000 mm");
    }
    if !paper.is_empty() && !matches!(paper.as_str(), "label" | "roll" | "sheet") {
        return fail_resp(400, "A layout prints on a label, a roll or a sheet");
    }
    let tid = &actor.tenant_id;
    let now = bson_now_ms();
    let (others, held) = match size_of("printing_layouts", doc! {"tid": tid, "_id": {"$ne": &id}}).await {
        Ok(v) => v,
        Err(e) => return e.into_response("printer_save_layout"),
    };
    let lid = if id.is_empty() {
        if others >= MAX_LAYOUTS as i64 { return fail_resp(409, &format!("A company keeps up to {MAX_LAYOUTS} layouts")); }
        format!("LAY-{}", new_uuid()[..8].to_ascii_uppercase())
    } else { id.clone() };
    let mut d = doc! {
        "_id": &lid, "tid": tid, "name": &name, "type": &ltype, "w_mm": w_mm, "h_mm": h_mm,
        "u_by": &actor.name, "u_at": now, "c_at": now,
    };
    set_s(&mut d, "paper", &paper);
    set_s(&mut d, "font", body.get("fontFamily").and_then(Value::as_str).unwrap_or(""));
    set_s(&mut d, "bg", body.get("background").and_then(Value::as_str).unwrap_or(""));
    set_s(&mut d, "desc", body.get("description").and_then(Value::as_str).unwrap_or(""));
    let use_for = body.get("useForType").and_then(Value::as_bool).unwrap_or(false);
    if use_for { d.insert("use_type", true); }
    if let Some(m) = body.get("margins").and_then(Value::as_object) {
        d.insert("mrg", doc! {
            "t": m.get("top").and_then(Value::as_f64).unwrap_or(0.0),
            "r": m.get("right").and_then(Value::as_f64).unwrap_or(0.0),
            "b": m.get("bottom").and_then(Value::as_f64).unwrap_or(0.0),
            "l": m.get("left").and_then(Value::as_f64).unwrap_or(0.0),
        });
    }
    if let Some(els) = body.get("elements") {
        let Some(els) = clean_elements(els) else { return fail_resp(400, "A layout holds up to 500 elements"); };
        d.insert("elements", els);
    }
    if let Some(fs) = body.get("fonts") { d.insert("fonts", json_to_bson(fs)); }
    if let Some(lp) = body.get("labelProps") { d.insert("lp", json_to_bson(lp)); }
    // Variables made for this layout alone (a label made before any API): their names, labels and sample values.
    if let Some(vs) = body.get("variables").and_then(Value::as_array) { d.insert("vars", vs.iter().take(80).map(json_to_bson).collect::<Vec<_>>()); }
    let size = bytes_of(&d);
    if size > MAX_LAYOUT_BYTES {
        return fail_resp(413, "A layout can be up to 2 MB; use smaller pictures in it");
    }
    if held + size as i64 > MAX_LAYOUTS_BYTES {
        return fail_resp(413, &format!("All layouts together can be up to {} MB; use smaller pictures in them, or delete some", MAX_LAYOUTS_BYTES >> 20));
    }
    if id.is_empty() {
        if let Err(e) = state.db.insert_doc(&state.db.main_db, "printing_layouts", &lid, &d).await {
            return AppErr::from(e).into_response("printer_save_layout");
        }
    } else {
        let Some((old, _)) = state.db.get_doc(&state.db.main_db, "printing_layouts", &lid).await.ok().flatten() else {
            return fail_resp(422, "No such layout");
        };
        if gstr(&old, "tid") != *tid { return fail_resp(422, "No such layout"); }
        if let Ok(cat) = old.get_datetime("c_at") { d.insert("c_at", *cat); }
        let d_c = d.clone();
        let _ = state.db.update_doc_with(&state.db.main_db, "printing_layouts", &lid, |_| Ok(Some((d_c.clone(), ())))).await;
    }
    if use_for {
        if let Ok(rows) = state.db.find_docs_by_tid(&state.db.main_db, "printing_layouts", tid).await {
            for (o, _) in rows {
                let oid = gstr(&o, "_id");
                if oid != lid && gstr(&o, "type") == ltype && gbool(&o, "use_type") {
                    let _ = state.db.update_doc_with(&state.db.main_db, "printing_layouts", &oid, |cur| {
                        let mut n = cur.clone(); n.insert("use_type", false); Ok(Some((n, ())))
                    }).await;
                }
            }
        }
    }
    spawn_audit(&state.db, &actor, if id.is_empty() { "created print layout" } else { "updated print layout" }, "printing", &lid, &name, if id.is_empty() { "POST" } else { "PUT" }, "/api/desktop/layouts", None::<&Value>, None::<&Value>);
    let _ = to_printer(&state, tid, "", "layouts", json!({ "id": lid })).await;
    state.redis.publish_changed(tid, "printing", "", false);
    ok_val(StatusCode::OK, &format!("{name} saved"), layout_doc_to_json(&d, false))
}

pub async fn printer_create_layout(State(state): State<Arc<AppState>>, headers: HeaderMap, body: Json<Value>) -> Response {
    printer_save_layout(State(state), headers, None, body).await
}

pub async fn printer_update_layout(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>, body: Json<Value>) -> Response {
    printer_save_layout(State(state), headers, Some(Path(id)), body).await
}

pub async fn printer_delete_layout(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let (actor, _, _) = match authenticate_printer(&state, &headers, "layouts").await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = require_write(&actor, "printing") { return r; }
    let tid = &actor.tenant_id;
    let Some((old, _)) = state.db.get_doc(&state.db.main_db, "printing_layouts", &id).await.ok().flatten() else {
        return fail_resp(404, "No such layout");
    };
    if gstr(&old, "tid") != *tid { return fail_resp(404, "No such layout"); }
    let _ = state.db.delete_doc(&state.db.main_db, "printing_layouts", &id).await;
    spawn_audit(&state.db, &actor, "deleted print layout", "printing", &id, &gstr(&old, "name"), "DELETE", "/api/desktop/layouts", None::<&Value>, None::<&Value>);
    let _ = to_printer(&state, tid, "", "layouts", json!({ "id": id })).await;
    state.redis.publish_changed(tid, "printing", "", false);
    state.redis.publish_changed(tid, "company", "", false);
    ok_val(StatusCode::OK, "Layout deleted", Value::Null)
}

#[derive(Deserialize)]
pub struct DesktopDataQuery {
    pub q: Option<String>,
    pub limit: Option<i64>,
    #[serde(rename = "type")]
    pub layout_type: Option<String>,
    pub with: Option<String>,
}

/// GET /api/desktop/data: every module the person's role reads, the layout types each fills and what its records relate
/// to (a customer's invoices, a bill's party…).
pub async fn desktop_sources(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let (actor, _, _) = match authenticate_printer(&state, &headers, "").await { Ok(v) => v, Err(r) => return r };
    let out = crate::general::desktopdata::sources_json(&actor, &crate::general::apis::apis_of(&state, &actor.tenant_id).await);
    ok_val(StatusCode::OK, &format!("{} data sources", out.len()), out)
}

/// GET /api/desktop/data/{kind}?q=&limit= — a module's records, newest first, by name, code, party, phone or city.
pub async fn desktop_records(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(kind): Path<String>, Query(q): Query<DesktopDataQuery>) -> Response {
    let (actor, _, _) = match authenticate_printer(&state, &headers, "").await { Ok(v) => v, Err(r) => return r };
    if !crate::general::desktopdata::is_source(&kind) {
        return fail_resp(404, &format!("Layouts do not print {kind}"));
    }
    let _seat = match may_read_data(&state, &actor, &kind).await { Ok(s) => s, Err(r) => return r };
    let limit = q.limit.unwrap_or(20);
    if !(1..=200).contains(&limit) { return fail_resp(400, "Limit must be 1–200"); }
    match crate::general::desktopdata::records_of(&state, &actor, &kind, q.q.as_deref().unwrap_or(""), limit as usize).await {
        Ok(out) => ok_val(StatusCode::OK, &format!("{} {kind}", out.len()), out),
        Err(e) => AppErr::Internal(e).into_response("desktop_records"),
    }
}

/// may_read_data checks that the role and the plan open a kind of record, and takes a place among the heavy reads: this
/// reads the company's records whole.
async fn may_read_data(state: &AppState, actor: &AuthedActor, kind: &str) -> Result<tokio::sync::OwnedSemaphorePermit, Response> {
    require_read(actor, kind)?;
    crate::auth::enforce_plan(actor, crate::general::plans::kind_feature(kind), &state.db, &state.redis, &state.auth).await?;
    let Some(a) = crate::general::live::app() else { return Err(fail_resp(503, "The server is restarting; try again in a moment")) };
    crate::general::guard::take_seat(&a).await
}

/// layout_data_map is what a layout of type_key prints for one record: desktopdata.rs fills every variable of the type,
/// the record as the API sends it and what it relates to.
async fn layout_data_map(state: &AppState, actor: &AuthedActor, type_key: &str, kind: &str, id: &str) -> Result<Map<String, Value>, AppErr> {
    crate::general::desktopdata::record_data(state, actor, type_key, kind, id, &[]).await.map(|(m, _)| m)
}

/// GET /api/desktop/data/{kind}/{id}?type=&with= — one record's variables for a layout type, the record itself and its
/// relations (with: the relation keys to fill, comma separated; none: all of them). relations names each with its count.
pub async fn desktop_record_data(State(state): State<Arc<AppState>>, headers: HeaderMap, Path((kind, id)): Path<(String, String)>, Query(q): Query<DesktopDataQuery>) -> Response {
    let (actor, _, _) = match authenticate_printer(&state, &headers, "").await { Ok(v) => v, Err(r) => return r };
    let _seat = match may_read_data(&state, &actor, &kind).await { Ok(s) => s, Err(r) => return r };
    let tkey = q.layout_type.clone().filter(|t| !t.is_empty()).unwrap_or_else(|| crate::general::desktopdata::type_of(&kind).to_string());
    let with: Vec<String> = q.with.as_deref().unwrap_or("").split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    match crate::general::desktopdata::record_data(&state, &actor, &tkey, &kind, &id, &with).await {
        Ok((data, relations)) => ok_val(StatusCode::OK, &format!("{tkey} from {kind}"), json!({ "type": tkey, "kind": kind, "id": id, "data": data, "relations": relations, "web": [] })),
        Err(e) => e.into_response("desktop_record_data"),
    }
}

/// POST /api/desktop/input — publishes immediately to Redis SSE and coalesces DB writes per device (2s flush).
pub async fn printer_device_input(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(mut body): Json<Value>) -> Response {
    let kind_s = if body.get("kind").and_then(Value::as_str) == Some("scanner") { "scanner" } else { "scale" };
    let need = if kind_s == "scanner" { "barcode" } else { "scale" };
    let (actor, dev, _) = match authenticate_printer(&state, &headers, need).await { Ok(v) => v, Err(r) => return r };
    let port = body.get("port").and_then(Value::as_str).unwrap_or("").trim().to_string();
    if port.is_empty() { return fail_resp(400, "Port and input value required"); }
    // A weight or a scanned code: what is longer is not one, and every open page would be sent it.
    if serde_json::to_vec(&body).map_or(true, |v| v.len() > 4096) { return fail_resp(413, "This is too long for a scale or a scanner"); }
    let dev_id = gstr(&dev, "_id");
    let dev_name = gstr(&dev, "name");
    let now = bson_now_ms();
    let now_rfc = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let Some(bo) = body.as_object_mut() else { return fail_resp(400, "Send the device's input as a JSON object") };
    // local says a page got it from its own computer's scale (scale.svelte.ts): nothing that came through the server is that.
    bo.remove("local");
    bo.insert("deviceId".into(), json!(dev_id));
    bo.insert("deviceName".into(), json!(dev_name));
    bo.insert("kind".into(), json!(kind_s));
    bo.insert("timestamp".into(), json!(now_rfc));

    let mut li_doc = doc! {
        "dev_id": &dev_id, "dev_name": &dev_name, "port": &port, "kind": kind_s, "at": now,
        "raw": body.get("rawValue").and_then(Value::as_str).unwrap_or(""),
        "trimmed": body.get("trimmedValue").and_then(Value::as_str).unwrap_or(""),
    };
    if let Some(n) = body.get("numericValue").and_then(Value::as_f64) { if n.is_finite() { li_doc.insert("num", n); } }
    set_s(&mut li_doc, "unit", body.get("unit").and_then(Value::as_str).unwrap_or(""));
    set_s(&mut li_doc, "scale", &short_text(body.get("scale").and_then(Value::as_str).unwrap_or(""), 60));

    // Coalesce high-frequency scale updates to one DB write every 2 seconds while keeping SSE real-time.
    INPUT_LAST_DOC.insert(dev_id.clone(), li_doc);
    if INPUT_PENDING.insert(dev_id.clone(), true).is_none() {
        let st = state.clone();
        let did_c = dev_id.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(2)).await;
            INPUT_PENDING.remove(&did_c);
            if let Some((_, latest)) = INPUT_LAST_DOC.remove(&did_c) {
                let ts = bson_now_ms();
                let _ = st.db.update_doc_with(&st.db.main_db, "printing_devices", &did_c, |old| {
                    let mut n = old.clone(); n.insert("last_in", latest.clone()); n.insert("seen", ts); Ok(Some((n, ())))
                }).await;
            }
        });
    }
    let _ = state.redis.publish_raw(&print_input_chan(&state, &actor.tenant_id), &body.to_string()).await;
    ok_val(StatusCode::OK, "Device input received", body)
}

pub async fn printer_update_ports(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let (actor, dev, _) = match authenticate_printer(&state, &headers, "").await { Ok(v) => v, Err(r) => return r };
    let did = gstr(&dev, "_id");
    let ports: Vec<String> = body.get("ports").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect()).unwrap_or_default();
    if ports.len() > 64 || serde_json::to_vec(&body).map_or(true, |v| v.len() > 64 << 10) { return fail_resp(413, "Too many ports"); }
    let port_cfg = body.get("portConfig").filter(|v| !v.is_null()).map(json_to_bson);
    let now = bson_now_ms();
    let _ = state.db.update_doc_with(&state.db.main_db, "printing_devices", &did, |old| {
        let mut n = old.clone();
        n.insert("ports", ports.clone());
        n.insert("seen", now);
        if let Some(ref pc) = port_cfg { n.insert("port_cfg", pc.clone()); }
        Ok(Some((n, ())))
    }).await;
    state.redis.publish_changed(&actor.tenant_id, "printing", "", false);
    ok_val(StatusCode::OK, "Ports updated", Value::Null)
}

pub async fn printer_notices(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let (actor, _, _) = match authenticate_printer(&state, &headers, "").await { Ok(v) => v, Err(r) => return r };
    let rows = state.db.query_idx_docs(&state.db.main_db, "notices", "tid_1_at_-1__id_1", encode_str_key(&actor.tenant_id), None, None, false, false, Some(25)).await.unwrap_or_default();
    let out: Vec<Value> = rows.into_iter().map(|(n, _)| n).filter(|n| !gbool(n, "arch") && !gbool(n, "read") && crate::general::roles::notice_opens(&actor.role, &gstr(n, "link"))).map(|n| {
        let kind = gstr(&n, "kind");
        let title = crate::general::events::notice_title(&kind);
        json!({
            "id": gstr(&n, "_id"), "kind": kind, "title": title, "body": gstr(&n, "text"),
            "link": gstr(&n, "link"), "from": gstr(&n, "from"), "ref": gstr(&n, "ref"),
            "at": bson_dt_rfc(&n, "at").unwrap_or_default(),
        })
    }).collect();
    ok_val(StatusCode::OK, &format!("{} unread notices", out.len()), out)
}

pub async fn legacy_get_print_settings(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let (actor, _, _) = match authenticate_printer(&state, &headers, "").await { Ok(v) => v, Err(r) => return r };
    let Some((co, _)) = state.db.get_doc(&state.db.main_db, "companies", &actor.tenant_id).await.ok().flatten() else {
        return fail_resp(404, "Company not found");
    };
    let cj = company_doc_to_json(&co);
    ok_val(StatusCode::OK, "Print settings", json!({ "print": cj.get("print"), "canEdit": can_write(&actor.role, "team") }))
}

pub async fn legacy_save_print_settings(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let (actor, _, _) = match authenticate_printer(&state, &headers, "").await { Ok(v) => v, Err(r) => return r };
    if let Err(r) = require_write(&actor, "team") { return r; }
    update_company_print(&state, &actor, &body).await
}

// =========================================================================
// Web app /api/printing/* routes (browser sessions)
// =========================================================================

async fn auth_printing(state: &AppState, method: &Method, headers: &HeaderMap, feature: &str) -> Result<AuthedActor, Response> {
    let (actor, _, _) = authenticate_actor_ex(headers, &state.db, &state.redis, &state.auth, false).await?;
    enforce_csrf(method, headers, &actor)?;
    enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await?;
    enforce_plan(&actor, feature, &state.db, &state.redis, &state.auth).await?;
    Ok(actor)
}

pub async fn list_printing_devices(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let actor = match auth_printing(&state, &Method::GET, &headers, "printing").await { Ok(a) => a, Err(r) => return r };
    let rows = state.db.query_idx_docs(&state.db.main_db, "printing_devices", "tid_1_name_1", encode_str_key(&actor.tenant_id), None, None, false, false, None).await.unwrap_or_default();
    let devs: Vec<Document> = rows.into_iter().map(|(d, _)| d).collect();
    let uids: Vec<Vec<u8>> = devs.iter().map(|d| encode_str_key(&gstr(d, "uid"))).collect();
    let (on, u_rows) = tokio::join!(online_flags(&state, &devs), state.db.batch_get_docs(&state.db.main_db, "users", &uids));
    let u_rows = u_rows.unwrap_or_default();
    let mut unames = std::collections::HashMap::new();
    for (_, raw, _) in u_rows {
        if let Ok(u) = bson::deserialize_from_slice::<Document>(&raw) { unames.insert(gstr(&u, "_id"), gstr(&u, "name")); }
    }
    // Every role prints and weighs, so each hears of the computers; where one is, who signed it in and what was last read
    // on it is for a role that opens Printing.
    let whole = crate::auth::can_read(&actor.role, "printing");
    let out: Vec<Value> = devs.iter().enumerate().map(|(i, d)| {
        let nm = unames.get(&gstr(d, "uid")).map(String::as_str).unwrap_or("");
        let mut v = device_to_json(d, nm, on.get(i).copied().unwrap_or(false));
        if let Some(m) = v.as_object_mut().filter(|_| !whole) {
            for k in ["hostname", "ip", "userId", "userName"] { m.insert(k.into(), json!("")); }
            m.remove("lastInput");
        }
        v
    }).collect();
    ok_val(StatusCode::OK, &format!("{} printing computer(s)", out.len()), out)
}

pub async fn set_default_printing_device(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>, body: Option<Json<Value>>) -> Response {
    let actor = match auth_printing(&state, &Method::POST, &headers, "printing").await { Ok(a) => a, Err(r) => return r };
    if let Err(r) = require_write(&actor, "printing") { return r; }
    let tid = &actor.tenant_id;
    let Some((dev, _)) = state.db.get_doc(&state.db.main_db, "printing_devices", &id).await.ok().flatten() else {
        return fail_resp(404, "Record not found");
    };
    if gstr(&dev, "tid") != *tid { return fail_resp(404, "Record not found"); }
    let dp = body.and_then(|Json(v)| v.get("defaultPrinter").and_then(Value::as_str).map(String::from)).unwrap_or_default();
    if !dp.is_empty() && !dev.get_array("printers").ok().is_some_and(|a| a.iter().filter_map(Bson::as_document).any(|p| gstr(p, "name") == dp)) {
        return fail_resp(400, &format!("{} has no printer named {dp}", gstr(&dev, "name")));
    }
    let all = state.db.find_docs_by_tid(&state.db.main_db, "printing_devices", tid).await.unwrap_or_default();
    for (d, _) in all {
        let did = gstr(&d, "_id");
        if did != id && gbool(&d, "is_def") {
            let _ = state.db.update_doc_with(&state.db.main_db, "printing_devices", &did, |cur| {
                let mut n = cur.clone(); n.remove("is_def"); Ok(Some((n, ())))
            }).await;
        }
    }
    let _ = state.db.update_doc_with(&state.db.main_db, "printing_devices", &id, |cur| {
        let mut n = cur.clone(); n.insert("is_def", true);
        if !dp.is_empty() { n.insert("def_printer", &dp); }
        Ok(Some((n, ())))
    }).await;
    ok_val(StatusCode::OK, &format!("{} is the default printing computer", gstr(&dev, "name")), Value::Null)
}

pub async fn delete_printing_device(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let actor = match auth_printing(&state, &Method::DELETE, &headers, "printing").await { Ok(a) => a, Err(r) => return r };
    if let Err(r) = require_write(&actor, "printing") { return r; }
    let tid = &actor.tenant_id;
    let Some((dev, _)) = state.db.get_doc(&state.db.main_db, "printing_devices", &id).await.ok().flatten() else {
        return fail_resp(404, "Record not found");
    };
    if gstr(&dev, "tid") != *tid { return fail_resp(404, "Record not found"); }
    let _ = state.db.delete_doc(&state.db.main_db, "printing_devices", &id).await;
    forget_token(&dev);
    let _ = to_printer(&state, tid, &id, "revoked", json!({ "message": format!("This computer was removed from {}'s printing settings.", actor.name) })).await;
    state.redis.del(&print_dev_key(&state, tid, &id)).await;
    spawn_audit(&state.db, &actor, "removed printer", "printing_devices", &id, &format!("Removed the printing computer {}", gstr(&dev, "name")), "DELETE", &format!("/api/printing/devices/{id}"), None::<&Value>, None::<&Value>);
    ok_val(StatusCode::OK, &format!("{} removed; AnnexOne Desktop there is signed out", gstr(&dev, "name")), Value::Null)
}

pub async fn control_device_port(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>, Json(body): Json<Value>) -> Response {
    let actor = match auth_printing(&state, &Method::POST, &headers, "printing").await { Ok(a) => a, Err(r) => return r };
    if let Err(r) = require_write(&actor, "printing") { return r; }
    let action = body.get("action").and_then(Value::as_str).unwrap_or("");
    if action != "open" && action != "close" { return fail_resp(400, "Action must be 'open' or 'close'"); }
    let tid = &actor.tenant_id;
    let port = body.get("port").and_then(Value::as_str).unwrap_or("").to_string();
    let baud = body.get("baudRate").and_then(Value::as_i64).filter(|&b| b > 0).unwrap_or(9600);
    let trim_mode = body.get("trimMode").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or("auto").to_string();
    let unit = body.get("unit").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or("g").to_string();
    let ss = body.get("sliceStart").and_then(Value::as_i64).unwrap_or(0);
    let se = body.get("sliceEnd").and_then(Value::as_i64).unwrap_or(0);
    let rx = body.get("regex").and_then(Value::as_str).unwrap_or("").to_string();
    let now = bson_now_ms();
    let mut cfg = doc! { "port": &port, "baud": baud, "open": action == "open", "trim_mode": &trim_mode, "slice_s": ss, "slice_e": se, "regex": &rx, "unit": &unit };
    let _ = state.db.update_doc_with(&state.db.main_db, "printing_devices", &id, |old| {
        if gstr(old, "tid") != *tid { return Ok(None); }
        let mut n = old.clone();
        if let Ok(prev) = old.get_document("port_cfg") {
            if let Ok(nm) = prev.get_str("name") { cfg.insert("name", nm); }
            if let Some(ls) = prev.get("lines") { cfg.insert("lines", ls.clone()); }
            if port.is_empty() { cfg.insert("port", gstr(prev, "port")); }
        }
        n.insert("port_cfg", cfg.clone()); n.insert("seen", now);
        Ok(Some((n, ())))
    }).await;
    let heard = to_printer(&state, tid, &id, "port_command", json!({
        "action": action, "port": port, "baudRate": baud, "trimMode": trim_mode,
        "sliceStart": ss, "sliceEnd": se, "regex": rx, "unit": unit,
    })).await;
    state.redis.publish_changed(tid, "printing", "", false);
    let mut msg = format!("Port {action} command sent to device");
    if heard == 0 { msg.push_str(" (Device is currently offline; command queued for reconnection)"); }
    ok_val(StatusCode::OK, &msg, bson_doc_to_json(&cfg))
}

pub async fn device_input_stream(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let actor = match auth_printing(&state, &Method::GET, &headers, "printing").await { Ok(a) => a, Err(r) => return r };
    crate::general::live::old_stream(&actor.user_id, &headers, &print_input_chan(&state, &actor.tenant_id), "device_input", "Live input stream is unavailable; check that Redis is running").await
}

/// GET /api/printing/labels: the layouts made on the company's own APIs (apis.rs), light ({id, name, paper, kind}), each with
/// the kind of record it prints: the web app offers them in that record's menu and on its page.
pub async fn list_api_labels(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let actor = match auth_printing(&state, &Method::GET, &headers, "printing").await { Ok(a) => a, Err(r) => return r };
    let tid = &actor.tenant_id;
    let own = crate::general::apis::apis_of(&state, tid).await;
    let mut out: Vec<Value> = Vec::new();
    if !own.is_empty() {
        let rows = state.db.query_idx_docs(&state.db.main_db, "printing_layouts", "tid_1_u_at_-1", encode_str_key(tid), None, None, false, false, Some(MAX_LAYOUTS as i32)).await.unwrap_or_default();
        for (d, _) in rows {
            let Some(x) = own.iter().find(|x| x.type_key() == gstr(&d, "type")) else { continue };
            if require_read(&actor, &x.kind).is_ok() && !gbool(&d, "hidden") {
                out.push(json!({ "id": gstr(&d, "_id"), "name": gstr(&d, "name"), "paper": gstr(&d, "paper"), "kind": x.kind }));
            }
        }
    }
    ok_val(StatusCode::OK, &format!("{} labels", out.len()), out)
}

pub async fn list_web_layouts(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let actor = match auth_printing(&state, &Method::GET, &headers, "printing").await { Ok(a) => a, Err(r) => return r };
    list_layouts_inner(&state, &actor.tenant_id).await
}

pub async fn submit_print_job(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let actor = match auth_printing(&state, &Method::POST, &headers, "instant").await { Ok(a) => a, Err(r) => return r };
    if actor.role == "viewer" { return fail_resp(403, "Your role does not allow printing"); }
    if let Err(r) = enforce_rate_limit_named(&actor, "print-jobs", 120, 60, &state.redis).await { return r; }
    let tid = &actor.tenant_id;
    let job_id = format!("JOB-{}", new_uuid()[..8].to_ascii_uppercase());
    let jtype = body.get("type").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
    let copies = body.get("copies").and_then(Value::as_i64).unwrap_or(1).clamp(1, 99);
    let auto_print = body.get("autoPrint").and_then(Value::as_bool).unwrap_or(true);
    let mut title: String = body.get("title").and_then(Value::as_str).unwrap_or("").trim().chars().take(120).collect();
    let layout_id = body.get("layoutId").and_then(Value::as_str).unwrap_or("");
    let layout_type = body.get("layoutType").and_then(Value::as_str).unwrap_or("");

    let mut job_doc = doc! { "_id": &job_id, "tid": tid, "auto": auto_print, "copies": copies, "by": &actor.name, "status": "queued", "c_at": bson_now_ms() };
    let mut file_doc: Option<Document> = None;

    if !layout_id.is_empty() || !layout_type.is_empty() || jtype == "layout" {
        // One layout is read, not all: the one named, or the company's own marked for the type, a built-in one of the type, or
        // the company's newest of it.
        let preset = |k: &str, v: &str| preset_layouts_json().into_iter().find(|l| l.get(k).and_then(Value::as_str) == Some(v));
        let found = if !layout_id.is_empty() {
            match preset("id", layout_id) {
                Some(l) => Some(l),
                None => state.db.get_doc(&state.db.main_db, "printing_layouts", layout_id).await.ok().flatten().filter(|(d, _)| gstr(d, "tid") == *tid).map(|(d, _)| layout_doc_to_json(&d, false)),
            }
        } else {
            let Some(a) = live::app() else { return fail_resp(503, "The server is restarting; try again in a moment") };
            let newest = |only: Document| {
                let a = a.clone();
                async move { a.db.collection("printing_layouts").find(only, FindOpts::new().sort(doc! {"u_at": -1}).limit(1)).await.unwrap_or_default().pop().map(|d| layout_doc_to_json(&d, false)) }
            };
            match newest(doc! {"tid": tid, "type": layout_type, "use_type": true}).await {
                Some(l) => Some(l),
                None => match preset("type", layout_type) {
                    Some(l) => Some(l),
                    None => newest(doc! {"tid": tid, "type": layout_type}).await,
                },
            }
        };
        let Some(layout_json) = found else { return fail_resp(422, "That layout is no longer there; choose another, or print the PDF"); };
        let mut data = if let Some(rec) = body.get("record").and_then(Value::as_object) {
            let rk = rec.get("kind").and_then(Value::as_str).unwrap_or("");
            let rid = rec.get("id").and_then(Value::as_str).unwrap_or("");
            if !rid.is_empty() {
                if let Err(r) = require_read(&actor, rk) { return r; }
                match layout_data_map(&state, &actor, layout_json.get("type").and_then(Value::as_str).unwrap_or(""), rk, rid).await {
                    Ok(m) => m,
                    Err(e) => return e.into_response("submit_print_job_data"),
                }
            } else { Map::new() }
        } else { Map::new() };
        // The page's own figures go over the record's: a label's weights and touch. What one of the company's own APIs
        // (apis.rs) answers for a document stays as the API says, by whatever name.
        let api = layout_json.get("type").and_then(Value::as_str).is_some_and(|t| t.starts_with(crate::general::apis::TYPE))
            && body.pointer("/record/kind").and_then(Value::as_str) != Some("products");
        if let Some(ov) = body.get("data").and_then(Value::as_object) {
            for (k, v) in ov {
                if !api || !data.contains_key(k) { data.insert(k.clone(), v.clone()); }
            }
        }
        job_doc.insert("type", "layout");
        job_doc.insert("layout", json_to_bson(&layout_json));
        job_doc.insert("data", Value::Object(data).to_string());
        if title.is_empty() { title = layout_json.get("name").and_then(Value::as_str).unwrap_or("Layout").to_string(); }
    } else {
        if !matches!(jtype.as_str(), "html" | "text" | "receipt" | "image" | "pdf" | "raw") {
            return fail_resp(400, "Send a layoutId or layoutType, or a type of html, text, receipt, image, pdf, raw");
        }
        let b64 = body.get("base64").and_then(Value::as_str).unwrap_or("");
        if !b64.is_empty() && (jtype == "pdf" || jtype == "image") {
            let raw_b64 = if b64.starts_with("data:") { b64.split_once(";base64,").map(|(_, r)| r).unwrap_or(b64) } else { b64 };
            let clean: String = raw_b64.chars().filter(|c| !c.is_whitespace()).collect();
            let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(&clean) else { return fail_resp(422, "The print job's file is not valid base64"); };
            if bytes.len() > MAX_PRINT_FILE { return fail_resp(422, "The file is over 10 MB; print a shorter period or fewer pages"); }
            let mime = if jtype == "pdf" && bytes.starts_with(b"%PDF-") {
                "application/pdf"
            } else if jtype == "image" && bytes.starts_with(&[0x89, b'P', b'N', b'G']) { "image/png" }
            else if jtype == "image" && bytes.starts_with(&[0xFF, 0xD8, 0xFF]) { "image/jpeg" }
            else if jtype == "image" && bytes.starts_with(b"GIF") { "image/gif" }
            else if jtype == "image" && bytes.len() >= 12 && &bytes[8..12] == b"WEBP" { "image/webp" }
            else { return fail_resp(422, "Invalid print file format"); };
            job_doc.insert("file", true);
            job_doc.insert("f_type", mime);
            job_doc.insert("size", bytes.len() as i64);
            file_doc = Some(doc! {
                "_id": &job_id, "tid": tid, "type": mime, "c_at": bson_now_ms(),
                "data": bson::Binary { subtype: bson::spec::BinarySubtype::Generic, bytes },
            });
        }
        job_doc.insert("type", &jtype);
        set_s(&mut job_doc, "content", body.get("content").and_then(Value::as_str).unwrap_or(""));
        // The computer opens the address and prints what it gets, from inside the shop's own network: only AnnexOne's
        // own files are printed by address.
        let url = body.get("url").and_then(Value::as_str).unwrap_or("").trim();
        if file_doc.is_none() && !url.is_empty() {
            let own = |x: &str| crate::general::live::app().is_some_and(|a| a.cfg.origins.iter().any(|o| x.strip_prefix(o.as_str()).is_some_and(|r| r.starts_with('/'))));
            if !own(url) && !(url.starts_with('/') && !url.starts_with("//")) {
                return fail_resp(422, "Send the file itself; a job prints only AnnexOne's own files by address");
            }
            set_s(&mut job_doc, "url", url);
        }
        if let Some(pg) = body.get("page").filter(|v| !v.is_null()) { job_doc.insert("page", json_to_bson(pg)); }
        if let Some(d) = body.get("data").filter(|v| !v.is_null()) { job_doc.insert("data", d.to_string()); }
        if title.is_empty() { title = jtype.clone(); }
    }
    set_s(&mut job_doc, "title", &title);
    if ["content", "data"].iter().any(|k| gstr(&job_doc, k).len() > MAX_JOB_TEXT) {
        return fail_resp(413, "This is too long to print in one job; print a shorter period or fewer pages");
    }
    // local: the web app runs inside AnnexOne Desktop and prints on this very computer: it needs the job (a layout
    // filled with the record's values) and nothing sent to a computer, stored or queued.
    if body.get("local").and_then(Value::as_bool) == Some(true) {
        return ok_val(StatusCode::OK, "Ready to print on this computer", job_doc_to_json(&job_doc));
    }

    let want_dev = body.get("deviceId").and_then(Value::as_str).unwrap_or("").trim();
    let target = if !want_dev.is_empty() {
        let Some((d, _)) = state.db.get_doc(&state.db.main_db, "printing_devices", want_dev).await.ok().flatten() else {
            return fail_resp(404, "Printing computer not found");
        };
        if gstr(&d, "tid") != *tid || gstr(&d, "tok_h").is_empty() {
            return fail_resp(422, &format!("{} is signed out of AnnexOne Desktop; sign in there again", gstr(&d, "name")));
        }
        d
    } else {
        let all: Vec<Document> = state.db.find_docs_by_tid(&state.db.main_db, "printing_devices", tid).await.unwrap_or_default()
            .into_iter().map(|(d, _)| d).filter(|d| !gstr(d, "tok_h").is_empty()).collect();
        if let Some(def) = all.iter().find(|d| gbool(d, "is_def")) {
            def.clone()
        } else if !all.is_empty() {
            let on = online_flags(&state, &all).await;
            all.iter().enumerate().find(|(i, _)| on.get(*i).copied().unwrap_or(false)).map(|(_, d)| d.clone()).unwrap_or_else(|| all[0].clone())
        } else {
            return fail_resp(422, "No computer is signed in to AnnexOne Desktop. Install it beside your printer and sign in there.");
        }
    };
    let dev_id = gstr(&target, "_id");
    let dev_name = gstr(&target, "name");
    let printer = short_text([
        body.get("printer").and_then(Value::as_str).unwrap_or(""),
        body.get("printerName").and_then(Value::as_str).unwrap_or(""),
        &gstr(&target, "def_printer"),
    ].into_iter().find(|s| !s.is_empty()).unwrap_or(""), 200);
    // The jobs on their way to the computer: those that wait for it, and those sent that it has said nothing of yet. It gets
    // them all again when it connects (printer_events), those of the last day.
    let since = bson::DateTime::from_millis(Utc::now().timestamp_millis() - 24 * 3600 * 1000);
    let way = doc! {"tid": tid, "dev": &dev_id, "status": {"$in": ["queued", "sent"]}, "c_at": {"$gte": since}};
    let (queued, held) = match size_of("printing_jobs", way).await {
        Ok(v) => v,
        Err(e) => return e.into_response("submit_print_job"),
    };
    job_doc.insert("dev", &dev_id);
    set_s(&mut job_doc, "printer", &printer);
    let size = bytes_of(&job_doc);
    if size > MAX_JOB {
        return fail_resp(413, "This is too long to print in one job; print a shorter period or fewer pages");
    }
    if queued >= MAX_WAITING as i64 || held + size as i64 > MAX_WAITING_BYTES {
        return fail_resp(429, &format!("{dev_name} has {queued} jobs waiting; turn it on, or wait until it has printed some"));
    }
    if !day_has_room(tid, gi64(&job_doc, "size"), size as i64) {
        return fail_resp(429, "Your business has printed as much today as AnnexOne keeps; print again tomorrow, or save the PDF and print that");
    }

    if let Some(mut fd) = file_doc {
        fd.insert("dev", &dev_id);
        if let Err(e) = state.db.insert_doc(&state.db.files_db, "printing_files", &job_id, &fd).await {
            return AppErr::from(e).into_response("submit_print_job_file");
        }
    }
    if let Err(e) = state.db.insert_doc(&state.db.main_db, "printing_jobs", &job_id, &job_doc).await {
        return AppErr::from(e).into_response("submit_print_job");
    }
    let heard = to_printer(&state, tid, &dev_id, "job", job_doc_to_json(&job_doc)).await;
    if heard > 0 {
        job_doc.insert("status", "sent");
        let now = bson_now_ms();
        let _ = state.db.update_doc_with(&state.db.main_db, "printing_jobs", &job_id, |old| {
            if gstr(old, "status") != "queued" { return Ok(None); }
            let mut n = old.clone(); n.insert("status", "sent"); n.insert("u_at", now); Ok(Some((n, ())))
        }).await;
    }
    let msg = if gstr(&job_doc, "status") == "queued" {
        format!("{dev_name} is offline; the job prints when it connects")
    } else if !printer.is_empty() {
        format!("Sent to {dev_name} · {printer}")
    } else {
        format!("Sent to {dev_name}")
    };
    ok_val(StatusCode::OK, &msg, job_doc_to_json(&job_doc))
}
