//! The request side of the API: what a handler gets (Ctx), how it answers (ok, fail, db errors), and how a route is
//! put together from its guards and its handler. Every reply is {message, data} (ok) or {error} (fail), as before.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::RawPathParams;
use axum::http::header::{self, HeaderName, HeaderValue};
use axum::http::{HeaderMap, Method, Request, StatusCode};
use axum::response::Response;
use axum::routing::{on, MethodFilter};
use dashmap::DashMap;
use parking_lot::Mutex;
use serde::de::DeserializeOwned;
use serde::Serialize;

use super::guard::{self, G};
use super::plans::Access;
use super::A;
use crate::db::DbError;
use crate::mdl::{Session, User};

pub type Res = Result<Response, Response>;
pub type BoxFut = Pin<Box<dyn Future<Output = Res> + Send>>;
/// H is a handler: it takes the request and answers it (an Err is an answer too, sent as it is).
pub type H = Arc<dyn Fn(A, Ctx) -> BoxFut + Send + Sync>;

/// h makes a handler of an async fn.
pub fn h<F, Fut>(f: F) -> H
where
    F: Fn(A, Ctx) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Res> + Send + 'static,
{
    Arc::new(move |a, c| Box::pin(f(a, c)))
}

tokio::task_local! {
    /// REQ_ID is the request a log line belongs to (X-Request-ID), for the lines written far from the request.
    pub static REQ_ID: String;
}

/// req_id is the running request's ID, or blank outside one.
pub fn req_id() -> String {
    REQ_ID.try_with(Clone::clone).unwrap_or_default()
}

/// ClientIp and ReqId are what the outer middleware worked out, handed on to the route.
#[derive(Clone)]
pub struct ClientIp(pub String);
#[derive(Clone)]
pub struct ReqId(pub String);
#[derive(Clone)]
pub struct Master(pub bool);
/// Prefetched is the session blockedDevice read with its own keys, in the same round trip; raw None: no such session.
#[derive(Clone)]
pub struct Prefetched {
    pub key: String,
    pub raw: Option<Vec<u8>>,
}

/// Locals are what a handler leaves for the route around it: headers and cookies to send, and who signed in.
#[derive(Default)]
pub struct Locals {
    pub out: Vec<(HeaderName, HeaderValue)>,
    pub login: String,
}

/// Ctx is one request as a handler sees it.
pub struct Ctx {
    pub method: Method,
    pub path: String,
    /// route is the route's pattern, /api/records/:kind/:id, as the guards and logs name routes.
    pub route: &'static str,
    params: Vec<(String, String)>,
    query: Vec<(String, String)>,
    pub headers: HeaderMap,
    pub body: Bytes,
    /// stream is the body not read yet, for the routes that take large uploads.
    pub stream: Mutex<Option<Body>>,
    pub ip: String,
    pub master: bool,
    pub req_id: String,
    pub session: Option<Session>,
    pub session_key: String,
    pub user: Option<User>,
    pub access: Option<Access>,
    pub prefetched: Option<Prefetched>,
    pub device_id: String,
    pub resume: String,
    pub locals: Arc<Mutex<Locals>>,
}

impl Ctx {
    pub fn param(&self, name: &str) -> &str {
        self.params.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str()).unwrap_or("")
    }
    /// query is a query parameter's first value, blank without one.
    pub fn query(&self, name: &str) -> &str {
        self.query.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str()).unwrap_or("")
    }
    /// query_opt is a query parameter's first value, None when the request has no such parameter (blank is Some).
    pub fn query_opt(&self, name: &str) -> Option<String> {
        self.query.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone())
    }
    pub fn has_query(&self, name: &str) -> bool {
        self.query.iter().any(|(k, _)| k == name)
    }
    pub fn query_or<'a>(&'a self, name: &str, dflt: &'a str) -> &'a str {
        self.query.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str()).unwrap_or(dflt)
    }
    pub fn header(&self, name: &str) -> &str {
        self.headers.get(name).and_then(|v| v.to_str().ok()).unwrap_or("")
    }
    pub fn ua(&self) -> &str {
        self.header("user-agent")
    }
    pub fn content_type(&self) -> &str {
        self.header("content-type").split(';').next().unwrap_or("").trim()
    }
    /// cookie is a request cookie's value.
    pub fn cookie(&self, name: &str) -> Option<&str> {
        for v in self.headers.get_all(header::COOKIE) {
            for part in v.to_str().unwrap_or("").split(';') {
                if let Some((k, val)) = part.trim().split_once('=') {
                    if k == name {
                        return Some(val.trim_matches('"'));
                    }
                }
            }
        }
        None
    }
    /// set_cookie sets a cookie under /api, strict and out of reach of scripts (max_age < 0 removes it).
    pub fn set_cookie(&self, name: &str, value: &str, max_age: i64, secure: bool) {
        let mut s = format!("{name}={value}; Path=/api; HttpOnly; SameSite=Strict");
        if max_age < 0 {
            s.push_str("; Max-Age=0");
        } else if max_age > 0 {
            let expires = chrono::Utc::now() + chrono::Duration::seconds(max_age);
            s.push_str(&format!("; Max-Age={max_age}; Expires={}", expires.format("%a, %d %b %Y %H:%M:%S GMT")));
        }
        if secure {
            s.push_str("; Secure");
        }
        if let Ok(v) = HeaderValue::from_str(&s) {
            self.locals.lock().out.push((header::SET_COOKIE, v));
        }
    }
    /// json reads the body as JSON into T.
    pub fn json<T: DeserializeOwned>(&self) -> Result<T, serde_json::Error> {
        crate::db::mode::with_json(|| serde_json::from_slice(&self.body))
    }
    /// bind reads the body as JSON, or answers 400 with what is wrong with it: "Invalid record: lines.weightMg must be a
    /// whole number".
    pub fn bind<T: DeserializeOwned>(&self, what: &str) -> Result<T, Response> {
        let mut de = serde_json::Deserializer::from_slice(&self.body);
        let got = crate::db::mode::with_json(|| {
            let v = serde_path_to_error::deserialize::<_, T>(&mut de).map_err(|e| (e.path().to_string(), e.into_inner()))?;
            de.end().map_err(|e| (String::new(), e))?;
            Ok::<T, (String, serde_json::Error)>(v)
        });
        got.map_err(|(path, e)| fail(400, format!("{what}: {}", bad_body_reason(&self.body, &path, &e))))
    }
    pub fn session(&self) -> &Session {
        self.session.as_ref().expect("route without a session")
    }
    pub fn tenant(&self) -> &str {
        self.session.as_ref().map(|s| s.tenant_id.as_str()).unwrap_or("")
    }
    pub fn actor(&self) -> &User {
        self.user.as_ref().expect("route without a user")
    }
    pub fn set_user(&mut self, u: User) {
        self.locals.lock().login = u.email.clone();
        self.user = Some(u);
        self.identify();
    }
    pub fn set_session(&mut self, s: Session) {
        self.session = Some(s);
        self.identify();
    }
    /// identify tells the request log who sent this request, once both the person and their company are known.
    fn identify(&self) {
        if let Some(u) = &self.user {
            let tid = if self.tenant().is_empty() { u.tenant_id.as_str() } else { self.tenant() };
            super::reqlog::identify(tid, &u.id, &u.name, &u.role);
        }
    }
}

/// FormFile is one file of a multipart form, read whole.
pub struct FormFile {
    pub name: String,
    pub data: Bytes,
}

/// Form is a request's form, multipart or URL-encoded: its fields and files, each by its field's name.
#[derive(Default)]
pub struct Form {
    pub fields: Vec<(String, String)>,
    pub files: Vec<(String, FormFile)>,
}

impl Form {
    /// value is a field's first value, blank without one (gin's PostForm).
    pub fn value(&self, name: &str) -> &str {
        self.fields.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str()).unwrap_or("")
    }
    /// file is a field's first file (gin's FormFile).
    pub fn file(&self, name: &str) -> Option<&FormFile> {
        self.files.iter().find(|(k, _)| k == name).map(|(_, f)| f)
    }
}

impl Ctx {
    /// read_body takes the request's body in, where one was sent and is not read yet (take_body). The room a large one takes
    /// is given back when the answer is made.
    pub async fn read_body(&mut self, body: Body) -> Result<Option<Room>, Response> {
        let (tid, uid) = self.session.as_ref().map(|s| (s.tenant_id.clone(), s.user_id.clone())).unwrap_or_default();
        let (bytes, room) = take_body(body, &tid, &uid).await?;
        if !bytes.is_empty() {
            self.body = bytes;
        }
        Ok(room)
    }

    /// form reads the body as a form: multipart (fields and files) or URL-encoded; any other body is an empty form,
    /// as gin reads one. The body is already whole in memory and within its route's limit (guard.rs), so the parts are
    /// read with no limit of their own.
    pub async fn form(&self) -> Form {
        let mut out = Form::default();
        match self.content_type() {
            "application/x-www-form-urlencoded" => out.fields = url_pairs(std::str::from_utf8(&self.body).unwrap_or("")),
            "multipart/form-data" => {
                let Some(mut mp) = self.multipart(Body::from(self.body.clone())) else { return out };
                while let Ok(Some(field)) = mp.next_field().await {
                    let name = field.name().unwrap_or("").to_string();
                    match field.file_name().map(str::to_string) {
                        Some(file) => {
                            let Ok(data) = field.bytes().await else { break };
                            out.files.push((name, FormFile { name: file, data }));
                        }
                        None => {
                            let Ok(v) = field.text().await else { break };
                            out.fields.push((name, v));
                        }
                    }
                }
            }
            _ => {}
        }
        out
    }

    /// multipart reads a body as multipart parts, by the boundary its Content-Type names.
    fn multipart(&self, body: Body) -> Option<multer::Multipart<'static>> {
        let ct = self.headers.get(header::CONTENT_TYPE)?.to_str().ok()?;
        let boundary = multer::parse_boundary(ct).ok()?;
        Some(multer::Multipart::new(body.into_data_stream(), boundary))
    }

    /// form_to_disk reads a streamed multipart body: its fields in memory, and the first file of the field named file
    /// written as it arrives to a new file in dir (".upload-<id>", for the handler to rename), never whole in memory. Other
    /// files are read past. A file past limit bytes answers 413; a body that is no multipart form gives no file.
    pub async fn form_to_disk(&mut self, file: &str, dir: &std::path::Path, limit: u64) -> Result<(Form, Option<DiskFile>), Response> {
        use sha2::Digest;
        use tokio::io::AsyncWriteExt;
        let body = self.stream.get_mut().take().unwrap_or_else(|| Body::from(self.body.clone()));
        let (mut form, mut saved) = (Form::default(), None);
        let Some(mut mp) = self.multipart(body) else { return Ok((form, None)) };
        // A body past its route's limit (guard.rs) stops the stream part-way.
        let unreadable = |e: multer::Error| {
            if e.to_string().contains("length limit exceeded") {
                fail(413, "The file is too large")
            } else {
                fail(400, "The uploaded file could not be read")
            }
        };
        while let Some(mut field) = mp.next_field().await.map_err(unreadable)? {
            let name = field.name().unwrap_or("").to_string();
            let Some(file_name) = field.file_name().map(str::to_string) else {
                form.fields.push((name, field.text().await.map_err(unreadable)?));
                continue;
            };
            if name != file || saved.is_some() {
                while field.chunk().await.map_err(unreadable)?.is_some() {}
                continue;
            }
            if tokio::fs::create_dir_all(dir).await.is_err() {
                return Err(fail(500, "The upload could not be stored"));
            }
            let path = dir.join(format!(".upload-{}", uuid::Uuid::new_v4()));
            let Ok(mut out) = tokio::fs::File::create(&path).await else { return Err(fail(500, "The upload could not be stored")) };
            let (mut sum, mut size) = (sha2::Sha256::new(), 0u64);
            let res: Result<(), Response> = async {
                while let Some(chunk) = field.chunk().await.map_err(unreadable)? {
                    size += chunk.len() as u64;
                    if size > limit {
                        return Err(fail(413, "The file is too large"));
                    }
                    sum.update(&chunk);
                    out.write_all(&chunk).await.map_err(|_| fail(500, "The upload could not be stored"))?;
                }
                out.flush().await.map_err(|_| fail(500, "The upload could not be stored"))
            }
            .await;
            if let Err(e) = res {
                let _ = tokio::fs::remove_file(&path).await;
                return Err(e);
            }
            saved = Some(DiskFile { name: file_name, path, size, sha256: hex::encode(sum.finalize()) });
        }
        Ok((form, saved))
    }
}

/// DiskFile is a file of a streamed form, written to disk: its name as sent, where it is, its size and SHA-256.
pub struct DiskFile {
    pub name: String,
    pub path: std::path::PathBuf,
    pub size: u64,
    pub sha256: String,
}

/// bad_body_reason says in a few words why a JSON body could not be read.
pub fn bad_body_reason(body: &[u8], path: &str, e: &serde_json::Error) -> String {
    if body.iter().all(u8::is_ascii_whitespace) {
        return "nothing was sent".into();
    }
    if e.classify() != serde_json::error::Category::Data {
        return "it is not valid JSON".into();
    }
    // A path can hold a map key the sender chose, so a long one is cut short; list positions are left out.
    let mut field = String::new();
    let mut depth = 0;
    for ch in path.chars() {
        match ch {
            '[' => depth += 1,
            ']' => depth -= 1,
            _ if depth == 0 => field.push(ch),
            _ => {}
        }
    }
    let field = field.trim_matches('.').to_string();
    if field.is_empty() {
        return "it could not be read".into();
    }
    let m = e.to_string();
    let want = if m.contains("expected a string") || m.contains("expected a borrowed string") {
        "text"
    } else if m.contains("expected a boolean") {
        "true or false"
    } else if ["expected i64", "expected u64", "expected i32", "expected u32", "expected i16", "expected u16", "expected u8", "expected i8", "expected usize"].iter().any(|x| m.contains(x)) {
        "a whole number"
    } else if m.contains("expected f64") || m.contains("expected f32") {
        "a number"
    } else if m.contains("expected a sequence") {
        "a list"
    } else if m.contains("expected a map") || m.contains("expected struct") {
        "an object"
    } else {
        "a valid value"
    };
    let field = if field.len() > 60 { "a field".to_string() } else { field };
    format!("{field} must be {want}")
}

/// E is what the work behind a handler fails with: the database, a business rule (422), or an answer of its own.
#[derive(Debug)]
pub enum E {
    Db(DbError),
    Biz(String),
    Http(u16, String),
}

impl From<DbError> for E {
    fn from(e: DbError) -> Self {
        E::Db(e)
    }
}
impl From<anyhow::Error> for E {
    fn from(e: anyhow::Error) -> Self {
        E::Db(DbError::db(e))
    }
}
impl std::fmt::Display for E {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            E::Db(e) => write!(f, "{e}"),
            E::Biz(s) | E::Http(_, s) => f.write_str(s),
        }
    }
}

/// biz is a business error: what the person did cannot be done, in words (422).
pub fn biz(m: impl Into<String>) -> E {
    E::Biz(m.into())
}

impl From<E> for Response {
    fn from(e: E) -> Self {
        match e {
            E::Db(d) => d.into(),
            E::Biz(s) => fail(422, s),
            E::Http(status, s) => fail(status, s),
        }
    }
}

impl From<DbError> for Response {
    fn from(e: DbError) -> Self {
        db_error(&e)
    }
}

/// TAKEN_WORDS say what is already taken, by its stored field.
pub const TAKEN_WORDS: [(&str, &str); 6] = [
    ("uname", "This username is taken; choose another"),
    ("gstin", "This GSTIN already belongs to another company. If it is yours, leave it blank for now and write to Customer care: we check it and free it for you"),
    ("slug", "This company ID is taken; choose another"),
    ("email", "This email already belongs to another account"),
    ("login", "Another customer already has this user ID; choose another"),
    ("site", "Another shop already has this web address; choose another"),
];

pub fn taken_words(field: &str) -> &'static str {
    TAKEN_WORDS.iter().find(|(f, _)| *f == field).map(|(_, w)| *w).unwrap_or("This code or QR code already exists")
}

/// taken_message names what is already taken, from the index a save collided with.
pub fn taken_message(e: &DbError) -> &'static str {
    let s = e.to_string();
    TAKEN_WORDS.iter().find(|(f, _)| s.contains(&format!("{f}_1"))).map(|(_, w)| *w).unwrap_or("This code or QR code already exists")
}

/// db_error answers a database failure: 404 for a missing document, 409 for a value already taken, else 500.
pub fn db_error(e: &DbError) -> Response {
    if e.is_no_docs() {
        fail(404, "Record not found")
    } else if e.is_dup() {
        fail(409, taken_message(e))
    } else {
        tracing::warn!("request {} database operation failed: {e}", req_id());
        fail(500, "The operation could not be saved")
    }
}

fn json_bytes(status: u16, body: Vec<u8>) -> Response {
    let mut r = Response::new(Body::from(body));
    *r.status_mut() = StatusCode::from_u16(status).unwrap_or(StatusCode::OK);
    r.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json; charset=utf-8"));
    r
}

/// reply answers with any JSON value, as gin.H replies did.
pub fn reply<T: Serialize + ?Sized>(status: u16, v: &T) -> Res {
    Ok(reply_resp(status, v))
}

pub fn reply_resp<T: Serialize + ?Sized>(status: u16, v: &T) -> Response {
    match crate::db::mode::with_json(|| serde_json::to_vec(v)) {
        Ok(b) => json_bytes(status, b),
        Err(e) => {
            tracing::error!("request {}: encoding the reply failed: {e}", req_id());
            fail(500, "Something went wrong on the server. Please try again.")
        }
    }
}

/// ok is every successful response: a message for the person, plus the data.
pub fn ok<T: Serialize + ?Sized>(status: u16, message: &str, data: &T) -> Res {
    let mut out = Vec::with_capacity(128);
    out.extend_from_slice(b"{\"message\":");
    serde_json::to_writer(&mut out, message).ok();
    out.extend_from_slice(b",\"data\":");
    if let Err(e) = crate::db::mode::with_json(|| serde_json::to_writer(&mut out, data)) {
        tracing::error!("request {}: encoding the reply failed: {e}", req_id());
        return Err(fail(500, "Something went wrong on the server. Please try again."));
    }
    out.push(b'}');
    Ok(json_bytes(status, out))
}

/// done is ok without data.
pub fn done(status: u16, message: &str) -> Res {
    let mut out = Vec::with_capacity(32 + message.len());
    out.extend_from_slice(b"{\"message\":");
    serde_json::to_writer(&mut out, message).ok();
    out.push(b'}');
    Ok(json_bytes(status, out))
}

/// fail is every error response: {"error": message}.
pub fn fail(status: u16, message: impl AsRef<str>) -> Response {
    let mut out = Vec::with_capacity(32 + message.as_ref().len());
    out.extend_from_slice(b"{\"error\":");
    serde_json::to_writer(&mut out, message.as_ref()).ok();
    out.push(b'}');
    json_bytes(status, out)
}

/// err is fail as a handler's early answer.
pub fn err<T>(status: u16, message: impl AsRef<str>) -> Result<T, Response> {
    Err(fail(status, message))
}

/// list_limit reads a list's limit: DEFAULT_LIMIT unless the request asks for 1 to max.
pub const DEFAULT_LIMIT: i64 = 15;
pub fn list_limit(c: &Ctx, max: i64) -> Result<i64, Response> {
    let raw = c.query("limit");
    if raw.is_empty() {
        return Ok(DEFAULT_LIMIT);
    }
    match raw.parse::<i64>() {
        Ok(n) if (1..=max).contains(&n) => Ok(n),
        _ => err(400, format!("Limit must be 1–{max}")),
    }
}

/// Part is one change of several that share a route (by_part): the JSON body's top-level key that picks it, whether
/// the handler reads what the key holds instead of the whole body, and the handler.
pub struct Part {
    pub key: &'static str,
    pub inner: bool,
    pub h: H,
}

pub fn part(key: &'static str, inner: bool, h: H) -> Part {
    Part { key, inner, h }
}

/// by_part answers one route for several changes to one thing: the first part whose key the body holds at its top
/// level answers, else whole does (None: refused). PATCH /company {"print": {...}} saves the print settings.
pub fn by_part(whole: Option<H>, parts: Vec<Part>) -> H {
    let parts = Arc::new(parts);
    Arc::new(move |a, mut c| {
        let whole = whole.clone();
        let parts = parts.clone();
        Box::pin(async move {
            let top: Option<serde_json::Map<String, serde_json::Value>> = serde_json::from_slice(&c.body).ok();
            let mut handle = whole;
            if let Some(top) = &top {
                for p in parts.iter() {
                    if let Some(inner) = top.get(p.key) {
                        handle = Some(p.h.clone());
                        if p.inner {
                            c.body = Bytes::from(serde_json::to_vec(inner).unwrap_or_default());
                        }
                        break;
                    }
                }
            }
            match handle {
                Some(h) => h(a, c).await,
                None => err(400, "Say what to change"),
            }
        })
    })
}

/// BIG_BODIES is how many megabytes of large bodies (photos, PDFs) are in memory at once.
const BIG_BODIES: u32 = 512;
static BIG: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(BIG_BODIES as usize);
/// SMALL is the longest body that takes no room: a few of them weigh nothing.
const SMALL: u64 = 64 << 10;
/// How many large bodies one person has under way at once, and one company: the next waits until one of its own is done, so
/// nobody's slow uploads take the room of other companies.
const BIG_OF_PERSON: usize = 6;
const BIG_OF_COMPANY: usize = 12;
static SHARES: LazyLock<DashMap<String, Arc<tokio::sync::Semaphore>>> = LazyLock::new(DashMap::new);

/// Share is one of the places a person or a company has for large bodies, until it is dropped.
struct Share {
    key: String,
    held: Option<tokio::sync::OwnedSemaphorePermit>,
}

impl Share {
    async fn take(key: String, most: usize) -> Share {
        let places = SHARES.entry(key.clone()).or_insert_with(|| Arc::new(tokio::sync::Semaphore::new(most))).value().clone();
        let mut share = Share { key, held: None };
        share.held = places.acquire_owned().await.ok();
        share
    }
}

impl Drop for Share {
    fn drop(&mut self) {
        self.held = None;
        SHARES.remove_if(&self.key, |_, places| Arc::strong_count(places) == 1);
    }
}

/// Room is what a large body holds while it is in memory: its megabytes, and a place of its sender's and their company's.
pub struct Room {
    _mb: tokio::sync::SemaphorePermit<'static>,
    _person: Share,
    _company: Share,
}

/// take_body reads a request's body whole. One that may be large waits for room first: all of them together never hold more
/// than BIG_BODIES megabytes. The room is taken by what a body says it will be, before it arrives, so it has to arrive in
/// a time that fits its size: two minutes, and a second for every 16 KB.
pub async fn take_body(body: Body, tid: &str, uid: &str) -> Result<(Bytes, Option<Room>), Response> {
    let most = axum::body::HttpBody::size_hint(&body).upper().unwrap_or(1 << 30);
    if most == 0 {
        return Ok((Bytes::new(), None));
    }
    // Somebody not signed in sends small ones alone (guard.rs), and has no place of their own to wait for.
    let room = if most <= SMALL || uid.is_empty() {
        None
    } else {
        let mb = u32::try_from(most.div_ceil(1 << 20)).unwrap_or(u32::MAX).min(BIG_BODIES);
        // The person's own place comes first, so that one who sends many holds one line of their company and no more.
        let person = Share::take(format!("u:{uid}"), BIG_OF_PERSON).await;
        let company = Share::take(format!("t:{tid}"), BIG_OF_COMPANY).await;
        match tokio::time::timeout(Duration::from_secs(30), BIG.acquire_many(mb)).await {
            Ok(Ok(p)) => Some(Room { _mb: p, _person: person, _company: company }),
            _ => return Err(guard::busy()),
        }
    };
    match tokio::time::timeout(Duration::from_secs(120 + (most >> 14)), axum::body::to_bytes(body, usize::MAX)).await {
        Ok(Ok(b)) => Ok((b, room)),
        Ok(Err(_)) => Err(fail(413, "The request is too large")),
        Err(_) => Err(fail(408, "The request took too long to arrive; please try again")),
    }
}

/// Spec is one route: its pattern, its guards in order, its handler and whether it streams its body.
pub struct Spec {
    pub route: &'static str,
    pub guards: Vec<G>,
    pub h: H,
    pub stream_body: bool,
}

/// Routes collects the API's routes onto an axum router.
pub struct Routes {
    pub r: axum::Router<()>,
    pub a: A,
}

/// API_GROUP are the guards of the signed-in app (/api/*), in their order.
pub fn api_group() -> Vec<G> {
    vec![G::Auth, G::LocalRate("api", 600, 60), G::Entitled, G::OwnBody, G::Post]
}

impl Routes {
    pub fn new(a: A) -> Self {
        Routes { r: axum::Router::new(), a }
    }

    /// add puts a route up: method, pattern (/api/records/:kind), guards and handler.
    pub fn add(&mut self, method: Method, route: &'static str, guards: Vec<G>, h: H) {
        self.add_spec(method, Spec { route, guards, h, stream_body: false });
    }

    /// api is add under the signed-in app's guards; route is the path after /api.
    pub fn api(&mut self, method: Method, route: &'static str, guards: Vec<G>, h: H) {
        let mut all = api_group();
        all.extend(guards);
        self.add_spec(method, Spec { route, guards: all, h, stream_body: false });
    }

    /// api_stream is api for a route that reads a large body itself, as it arrives (Ctx::form_to_disk, Ctx::take_body).
    pub fn api_stream(&mut self, method: Method, route: &'static str, guards: Vec<G>, h: H) {
        let mut all = api_group();
        all.extend(guards);
        self.add_spec(method, Spec { route, guards: all, h, stream_body: true });
    }

    pub fn add_spec(&mut self, method: Method, spec: Spec) {
        let path = axum_path(spec.route);
        let a = self.a.clone();
        let spec = Arc::new(spec);
        let filter = MethodFilter::try_from(method).unwrap_or(MethodFilter::GET);
        let r = std::mem::take(&mut self.r);
        self.r = r.route(
            &path,
            on(filter, move |params: RawPathParams, req: Request<Body>| {
                let a = a.clone();
                let spec = spec.clone();
                let params: Vec<(String, String)> = params.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
                async move { dispatch(a, spec, params, req).await }
            }),
        );
    }
}

/// axum_path writes /api/x/:id as /api/x/{id}.
fn axum_path(route: &str) -> String {
    route
        .split('/')
        .map(|s| if let Some(name) = s.strip_prefix(':') { format!("{{{name}}}") } else { s.to_string() })
        .collect::<Vec<_>>()
        .join("/")
}

fn parse_query(q: &str) -> Vec<(String, String)> {
    url_pairs(q)
}

/// url_pairs reads a query string, decoding + and %XX.
pub fn url_pairs(q: &str) -> Vec<(String, String)> {
    q.split('&')
        .filter(|s| !s.is_empty())
        .map(|kv| {
            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
            (decode_component(k), decode_component(v))
        })
        .collect()
}

fn decode_component(s: &str) -> String {
    let s = s.replace('+', " ");
    urlencoding::decode(&s).map(|c| c.into_owned()).unwrap_or(s)
}

async fn dispatch(a: A, spec: Arc<Spec>, params: Vec<(String, String)>, req: Request<Body>) -> Response {
    let (parts, body) = req.into_parts();
    let ip = parts.extensions.get::<ClientIp>().map(|x| x.0.clone()).unwrap_or_else(|| "127.0.0.1".into());
    let req_id = parts.extensions.get::<ReqId>().map(|x| x.0.clone()).unwrap_or_default();
    let master = parts.extensions.get::<Master>().map(|x| x.0).unwrap_or(false);
    let prefetched = parts.extensions.get::<Prefetched>().cloned();
    let c = Ctx {
        method: parts.method,
        path: parts.uri.path().to_string(),
        route: spec.route,
        params,
        query: parse_query(parts.uri.query().unwrap_or("")),
        headers: parts.headers,
        body: Bytes::new(),
        stream: Mutex::new(None),
        ip,
        master,
        req_id: req_id.clone(),
        session: None,
        session_key: String::new(),
        user: None,
        access: None,
        prefetched,
        device_id: String::new(),
        resume: String::new(),
        locals: Arc::new(Mutex::new(Locals::default())),
    };
    let locals = c.locals.clone();
    let res = REQ_ID.scope(req_id, guard::run(a, spec, c, body)).await;
    let mut resp = match res {
        Ok(r) | Err(r) => r,
    };
    let out = std::mem::take(&mut locals.lock().out);
    for (k, v) in out {
        if k == header::SET_COOKIE {
            resp.headers_mut().append(k, v);
        } else {
            resp.headers_mut().insert(k, v);
        }
    }
    resp
}

