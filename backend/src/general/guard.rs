//! The API's guards. Every request passes the outer ones (global): a panic answers 500, the host gate splits the app
//! from the master console, admission queues light reads and changes, the request guard sets the security headers,
//! caps the body and the time and refuses a change from another site's page, blocked devices get no further, slow
//! and failed requests are logged, and JSON replies are compressed. The others guard the routes they are named on
//! (routes.rs), in their order:
//!
//!   rate limits     requests a window per person (signed in) or address
//!   visit           the pages anyone may open: a limit of their own, and places apart from the people at work
//!   risk check      scores every sign-in, code and M-Pin try first (risk.rs)
//!   authenticate    a browser session: the person and their company
//!   entitled        the account's plan opens the route's feature, and root has not suspended it (plans.rs)
//!   root only       the root console: the root account, signed in on master, in its registered company
//!   root unlocked   and the account's password confirmed on this session lately
//!   own body        no request names an owner: tid, user and creator fields are taken out of JSON bodies
//!   own data        an :id on the route must be the signed-in company's (or person's), or it is 404
//!   permit          the role may view (GET) or add, change and delete (the rest) the route's module
//!   self only       a person's own ID only, unless they are the owner or an admin
//!   post            after a change: the live "changed" event to the company's pages, and the low-stock check
//!
//! What a request should never do gives its browser suspicious points (block.rs); enough of them in an hour block it.

use std::net::{IpAddr, SocketAddr};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, OnceLock};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::header::{self, HeaderValue};
use axum::http::{HeaderMap, Method};
use axum::middleware::Next;
use axum::response::Response;
use bson::doc;
use serde_json::Value;

use super::block;
use super::live;
use super::plans;
use super::risk;
use super::roles;
use super::util::{self, bare_host, cmp_or, firm_ids, session_key, short_text};
use super::web::{fail, ClientIp, Ctx, Master, Prefetched, ReqId, Res, Spec};
use super::A;
use crate::db::FindOpts;
use crate::kv::Op;
use crate::mdl::{Session, User};

/// G is one guard a route names.
#[derive(Clone)]
pub enum G {
    /// authenticate: the browser session, its person and company.
    Auth,
    /// LocalRate counts in this process (the limit every signed-in request passes).
    LocalRate(&'static str, i64, u64),
    /// Rate counts in Redis, across servers: scope, most requests, window in seconds.
    Rate(&'static str, i64, u64),
    Entitled,
    OwnBody,
    /// Post: after a change that worked, announce it to the company's pages and check its stock (watchStock).
    Post,
    /// Visit(scope, max, secs): the limit of the pages anyone may open, and a place among their visitors (visit).
    Visit(&'static str, i64, u64),
    Risk(&'static str),
    Own(Owner),
    Permit(&'static str),
    Seated,
    SearchSeated,
    RootOnly,
    RootUnlocked,
}

/// Owner says where the ID in a route parameter lives and whose it must be (see own_data).
#[derive(Clone, Copy)]
pub struct Owner {
    pub param: &'static str,
    /// coll: its collection; blank: the record kind's (:kind).
    pub coll: &'static str,
    /// field holding the ID; blank: _id.
    pub field: &'static str,
    /// who: "" the company; "uid" the signed-in person; "firm" one of the person's companies.
    pub who: &'static str,
    /// quiet: the 404's words.
    pub quiet: &'static str,
}

const fn owner(coll: &'static str) -> Owner {
    Owner { param: "id", coll, field: "", who: "", quiet: "" }
}

pub const OWN_RECORD: Owner = owner("");
pub const OWN_SETTLE: Owner = owner("settlements");

/// KINDS are the record modules and their code prefixes.
pub const KINDS: [(&str, &str); 13] = [
    ("retail", "RTL"),
    ("customers", "CUS"),
    ("products", "PRD"),
    ("racks", "RAC"),
    ("invoices", "INV"),
    ("estimates", "EST"),
    ("payments", "PAY"),
    ("orders", "ORD"),
    ("expenses", "EXP"),
    ("commodities", "COM"),
    ("employees", "EMP"),
    ("works", "WRK"),
    ("wages", "WGE"),
];

pub fn known_kind(kind: &str) -> bool {
    KINDS.iter().any(|(k, _)| *k == kind)
}

// ----- the outer guards, on every request -----

/// Body limits: uploads and backups move large bodies, a print job may carry the PDF the app shows; everything else
/// stays small and quick.
const SMALL_BODY: usize = 1 << 20;
const MAX_INSTALLER: usize = 1 << 30;
const UPLOAD_CHUNK: usize = 8 << 20;
const MAX_IMAGE: usize = 5 << 20;
const MAX_THUMB: usize = 512 << 10;
const PRINT_BODY: usize = 16 << 20;

/// MAX_PARTS is how many commas a print job or layout has: every value of a JSON text becomes many times its size in memory,
/// and sixteen megabytes of nothing but small numbers would be hundreds. A PDF in it is one value.
const MAX_PARTS: usize = 400_000;

/// ANON_BODY is the largest body taken from somebody not signed in: a form's worth.
const ANON_BODY: usize = 256 << 10;
/// BODY_WAIT is how long a small body may take to arrive.
const BODY_WAIT: Duration = Duration::from_secs(12);
/// MAX_SENDING is how many bodies one address may be sending at once without being signed in.
const MAX_SENDING: usize = 40;

static SENDING: LazyLock<parking_lot::Mutex<HashMap<String, usize>>> = LazyLock::new(Default::default);

/// Sending counts a body on its way from an address until it is dropped.
struct Sending(String);

impl Sending {
    fn start(ip: &str, known: bool) -> Option<Sending> {
        if known {
            return Some(Sending(String::new()));
        }
        let net = super::util::net_of(ip);
        let mut all = SENDING.lock();
        let n = all.entry(net.clone()).or_insert(0);
        if *n >= MAX_SENDING {
            return None;
        }
        *n += 1;
        Some(Sending(net))
    }
}

impl Drop for Sending {
    fn drop(&mut self) {
        if self.0.is_empty() {
            return;
        }
        let mut all = SENDING.lock();
        if let Some(n) = all.get_mut(&self.0) {
            *n -= 1;
            if *n == 0 {
                all.remove(&self.0);
            }
        }
    }
}

pub const DESKTOP_API: &str = "/api/desktop";
pub const LEGACY_DESKTOP_API: &str = "/api/printer";

/// as_desktop names AnnexOne Desktop's old /api/printer routes by their new /api/desktop ones.
pub fn as_desktop(p: &str) -> String {
    match p.strip_prefix(LEGACY_DESKTOP_API) {
        Some(rest) if rest.starts_with('/') => format!("{DESKTOP_API}{rest}"),
        _ => p.to_string(),
    }
}

pub fn is_desktop(p: &str) -> bool {
    as_desktop(p).starts_with("/api/desktop/")
}

/// desktop_token is AnnexOne Desktop's token (apt_…) when the request carries it as its bearer, else "".
pub fn desktop_token(h: &HeaderMap) -> &str {
    let auth = h.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).unwrap_or("");
    match auth.get(..7) {
        Some(b) if b.eq_ignore_ascii_case("bearer ") && auth[7..].trim().starts_with("apt_") => auth[7..].trim(),
        _ => "",
    }
}

/// desktop_reads is what AnnexOne Desktop's token may do besides its own routes (v1.71): read (GET) any of the company's
/// API as the person who signed the computer in, with that person's role, so a layout, a label or the Studio can show any
/// list or record and what it relates to. Changes, and the account's own security (sign-in, devices, firms, backups,
/// root, live streams), stay with the app.
fn desktop_reads(method: &Method, p: &str) -> bool {
    const CLOSED: [&str; 10] = ["/api/root", "/api/backups", "/api/devices", "/api/account", "/api/firms", "/api/privacy", "/api/live", "/api/scan", "/api/pins", "/api/mpin"];
    (method == Method::GET || method == Method::HEAD)
        && !(p.starts_with("/api/auth/") && p != "/api/auth/me")
        && !CLOSED.iter().any(|x| p == *x || p.strip_prefix(x).is_some_and(|r| r.starts_with('/')))
}

/// streaming: the routes that stay open while their page or app does.
pub fn streaming(p: &str) -> bool {
    (p.starts_with("/api/scan/") && p.ends_with("/events")) || p == "/api/live" || as_desktop(p) == "/api/desktop/events" || p == "/api/printing/input/stream"
}

/// limits are a request's body cap and time.
fn limits(method: &Method, p: &str) -> (usize, Duration) {
    let m = |x: &Method| method == x;
    let mins = |n: u64| Duration::from_secs(60 * n);
    if p.starts_with("/api/images") {
        (MAX_IMAGE + (1 << 20), mins(10))
    } else if p.starts_with("/api/backups") {
        // Only a part of a backup on its way back is large.
        (if p.starts_with("/api/backups/uploads/") && m(&Method::PUT) { super::backup::UPLOAD_PART + (1 << 20) } else { SMALL_BODY }, mins(10))
    } else if p.starts_with("/api/root/downloads") || p.starts_with("/api/public/downloads") {
        (if p == "/api/root/downloads" && m(&Method::POST) { MAX_INSTALLER } else { SMALL_BODY }, mins(10))
    } else if p.starts_with("/api/records/") && p.ends_with("/email") {
        // A PDF sent by email may be up to MAX_SEND_PDF (record_more.rs); the small body cap would
        // turn a bill with photos away before its handler could read it.
        (super::record_more::MAX_SEND_PDF + (1 << 20), mins(5))
    } else if p.starts_with("/api/records/") && p.ends_with("/files") && m(&Method::POST) {
        // A photo or document of an order (orderfiles.rs), with a photo's small copy.
        (super::orderfiles::MAX_ORDER_FILE + (1 << 20), mins(10))
    } else if p == "/api/contacts/import" {
        // A phone's whole address book (contacts.rs), without its photos.
        (8 << 20, mins(2))
    } else if p == "/api/storage/files" && m(&Method::POST) {
        (super::storage::MAX_SINGLE_UPLOAD as usize + (1 << 20), mins(10))
    } else if p.starts_with("/api/storage/uploads/") && m(&Method::PUT) {
        (UPLOAD_CHUNK + (1 << 20), mins(10))
    } else if p.starts_with("/api/storage/uploads/") && p.ends_with("/finish") && m(&Method::POST) {
        (MAX_THUMB + (1 << 20), mins(5))
    } else if p == "/api/printing/jobs" || (as_desktop(p).starts_with("/api/desktop/jobs/") && p.ends_with("/file")) {
        (PRINT_BODY, Duration::from_secs(90))
    } else if as_desktop(p).starts_with("/api/desktop/layouts") && (m(&Method::POST) || m(&Method::PUT)) {
        (8 << 20, Duration::from_secs(60))
    } else if streaming(p) {
        (SMALL_BODY, Duration::from_secs(12 * 3600))
    } else if p.starts_with("/api/storage/") && p.ends_with("/file") || p.starts_with("/api/public/storage/") || p.contains("/media") || p.starts_with("/api/downloads") {
        // Files go out as long as they take.
        (SMALL_BODY, mins(30))
    } else {
        (SMALL_BODY, Duration::from_secs(12))
    }
}

/// master_api is every API path the master console has; the rest of the API is not there.
fn master_api(method: &Method, p: &str) -> bool {
    match p {
        "/api/status" | "/api/auth/me" | "/api/auth/first" | "/api/live" => method == Method::GET,
        "/api/auth/login" | "/api/auth/logout" | "/api/auth/keep" => method == Method::POST,
        _ if p == "/api/public/downloads" || p.starts_with("/api/public/downloads/") => method == Method::GET,
        _ => p == "/api/backups" || p.starts_with("/api/backups/") || p == "/api/root" || p.starts_with("/api/root/"),
    }
}

/// master_only is the API that answers on master and nowhere else.
fn master_only(p: &str) -> bool {
    p == "/api/root" || p.starts_with("/api/root/") || p == "/api/backups" || p.starts_with("/api/backups/")
}

static TRUSTED: OnceLock<Vec<(IpAddr, u8)>> = OnceLock::new();

/// trusted is TRUSTED_PROXIES as address ranges.
fn trusted(a: &A) -> &'static [(IpAddr, u8)] {
    TRUSTED.get_or_init(|| {
        a.cfg
            .trusted_proxies
            .iter()
            .filter_map(|s| {
                let (ip, bits) = s.split_once('/').unwrap_or((s, ""));
                let ip: IpAddr = ip.trim().parse().ok()?;
                let max = if ip.is_ipv4() { 32 } else { 128 };
                Some((ip, bits.trim().parse().unwrap_or(max).min(max)))
            })
            .collect()
    })
}

fn in_range(ip: IpAddr, (net, bits): (IpAddr, u8)) -> bool {
    match (ip, net) {
        (IpAddr::V4(a), IpAddr::V4(b)) => bits == 0 || (u32::from(a) ^ u32::from(b)) >> (32 - bits as u32) == 0,
        (IpAddr::V6(a), IpAddr::V6(b)) => bits == 0 || (u128::from(a) ^ u128::from(b)) >> (128 - bits as u32) == 0,
        _ => false,
    }
}

/// client_ip is the address a request came from: the peer's, or, behind a trusted proxy, the last address before
/// the trusted ones in X-Forwarded-For (or X-Real-IP), as gin's ClientIP reads it.
fn client_ip(a: &A, peer: Option<IpAddr>, headers: &HeaderMap) -> String {
    let Some(peer) = peer else { return "127.0.0.1".into() };
    let peer = match peer {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(peer),
        v4 => v4,
    };
    let ranges = trusted(a);
    let is_trusted = |ip: IpAddr| ranges.iter().any(|r| in_range(ip, *r));
    if is_trusted(peer) {
        for name in ["x-forwarded-for", "x-real-ip"] {
            let Some(v) = headers.get(name).and_then(|v| v.to_str().ok()) else { continue };
            let items: Vec<&str> = v.split(',').collect();
            for i in (0..items.len()).rev() {
                let s = items[i].trim();
                let Ok(ip) = s.parse::<IpAddr>() else { break };
                if i == 0 || !is_trusted(ip) {
                    return s.to_string();
                }
            }
        }
    }
    peer.to_string()
}

/// cross_site is a browser's own word that another site's page made it send the request.
fn cross_site(headers: &HeaderMap) -> bool {
    headers.get("sec-fetch-site").and_then(|v| v.to_str().ok()) == Some("cross-site")
}

/// allowed_origin admits changes from an APP_ORIGIN origin and from the page's own address: outside production any,
/// in production the app's own address or the master console's. Sessions and CSRF tokens are still required on top.
fn allowed_origin(a: &A, headers: &HeaderMap, host: &str) -> bool {
    let origin = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()).unwrap_or("");
    if origin.is_empty() {
        return !cross_site(headers);
    }
    if a.cfg.origins.iter().any(|o| o == origin) {
        return true;
    }
    let Some((scheme, rest)) = origin.split_once("://") else { return false };
    let o_host = rest.split('/').next().unwrap_or("");
    if (scheme != "http" && scheme != "https") || o_host.is_empty() || o_host != host {
        return false;
    }
    !a.cfg.production || (scheme == "https" && ((!a.cfg.domain.is_empty() && bare_host(o_host) == a.cfg.domain) || bare_host(o_host) == a.master_host()))
}

/// token_of is the session a request carries: its cookie, else a bearer token (header, or ?token= for a GET stream).
pub fn token_of(headers: &HeaderMap, method: &Method, path: &str, query: &str) -> (String, bool) {
    for v in headers.get_all(header::COOKIE) {
        for part in v.to_str().unwrap_or("").split(';') {
            if let Some(t) = part.trim().strip_prefix("annexprime_session=") {
                if t.len() == 64 {
                    return (t.to_string(), false);
                }
            }
        }
    }
    let auth = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).unwrap_or("");
    if auth.len() >= 7 && auth[..7].eq_ignore_ascii_case("bearer ") {
        return (auth[7..].trim().to_string(), true);
    }
    if method == Method::GET && streaming(path) {
        for (k, v) in super::web::url_pairs(query) {
            if k == "token" && v.len() == 64 {
                return (v, false);
            }
        }
    }
    (String::new(), false)
}

/// NoGzip marks a reply the compression layer leaves as it is (files, streams, images).
#[derive(Clone, Copy)]
pub struct NoGzip;

/// Zip marks a file its handler found gzip makes smaller: the compression layer packs it as it goes out.
#[derive(Clone, Copy)]
pub struct Zip;

/// compress_when lets the compression layer gzip a reply the outer guard allowed (no NoGzip): files, streams and
/// images go out as they are.
pub fn compress_when(_s: axum::http::StatusCode, _v: axum::http::Version, _h: &HeaderMap, ext: &axum::http::Extensions) -> bool {
    ext.get::<NoGzip>().is_none() || ext.get::<Zip>().is_some()
}

/// RoutePattern is the route that answered, for the slow-request log (a path may hold a link's token).
#[derive(Clone, Copy)]
pub struct RoutePattern(pub &'static str);

fn gzip_ok(a: &A, p: &str, headers: &HeaderMap) -> bool {
    if a.statics.is_some() && !p.starts_with("/api/") && p != "/robots.txt" && p != "/sitemap.xml" {
        return false;
    }
    let ext = p.rsplit('/').next().and_then(|last| last.rsplit_once('.').map(|(_, e)| e)).unwrap_or("");
    let text = p.starts_with("/api/") || ["", "js", "css", "html", "svg", "json", "ttf"].contains(&ext);
    text && !headers.contains_key(header::RANGE)
        && !p.starts_with("/api/images/")
        && !p.starts_with("/api/backups/")
        && !p.starts_with("/api/scan/")
        && p != "/api/live"
        && !p.ends_with("/live")
        && !p.ends_with("/events")
        && !p.ends_with("/stream")
        && !p.ends_with("/file")
        && !p.contains("/files/")
        && !p.contains("/images/")
        && !p.contains("/media/")
}

/// long: routes that may take minutes, which the slow-request log leaves out.
fn long(route: &str) -> bool {
    let r = as_desktop(route);
    r.starts_with("/api/backups")
        || r.starts_with("/api/images")
        || r.starts_with("/api/scan/")
        || r == "/api/live"
        || r == "/api/desktop/events"
        || r == "/api/printing/input/stream"
        || r == "/api/printing/jobs"
        || r.starts_with("/api/desktop/jobs/") && r.ends_with("/file")
        || r.starts_with("/api/public/downloads")
        || r.starts_with("/api/downloads")
        || r.starts_with("/api/root/downloads")
        || r.starts_with("/api/storage")
        || r.starts_with("/api/public/storage")
}

/// heavy_read: the reads that take a seat (whole lists, AI insights, search), so they wait there and not in a lane.
fn heavy_read(p: &str, query: &str) -> bool {
    if p.starts_with("/api/ai") || p == "/api/search" || p == "/api/melting" || p == "/api/melting/suggestions" {
        return true;
    }
    if !p.starts_with("/api/records/") || p.matches('/').count() != 3 {
        return false;
    }
    let q = super::web::url_pairs(query);
    let has = |k: &str| q.iter().any(|(n, _)| n == k);
    !has("since") && (has("after") || has("page") || has("q"))
}

pub fn busy() -> Response {
    let mut r = fail(503, "The server is busy; trying again in a moment");
    r.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from_static("2"));
    r
}

/// SECURITY are the headers of every reply.
fn secure(a: &A, r: &mut Response, req_id: &str) {
    let h = r.headers_mut();
    h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    h.insert("x-frame-options", HeaderValue::from_static("DENY"));
    h.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    h.entry(header::CACHE_CONTROL).or_insert(HeaderValue::from_static("no-store"));
    if let Ok(v) = HeaderValue::from_str(req_id) {
        h.insert("x-request-id", v);
    }
    // The web app compares it with its own version and offers a reload when the server runs a newer one.
    if let Some(v) = &a.old.version_hdr {
        h.insert("x-app-version", v.clone());
    }
    h.entry(header::CONTENT_SECURITY_POLICY).or_insert(HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'"));
    // Photos, files and replies load only into this site's own pages, never as an <img> or script on another site's.
    h.insert("cross-origin-resource-policy", HeaderValue::from_static("same-site"));
    if a.cfg.secure_cookies {
        h.insert(header::STRICT_TRANSPORT_SECURITY, HeaderValue::from_static("max-age=31536000; includeSubDomains"));
    }
}

/// global runs the outer guards around every request, the older modules' routes too.
pub async fn global(State(a): State<A>, req: Request, next: Next) -> Response {
    let start = Instant::now();
    let req_id = uuid::Uuid::new_v4().to_string();
    let (mut parts, body) = req.into_parts();
    let path = parts.uri.path().to_string();
    let query = parts.uri.query().unwrap_or("").to_string();
    let method = parts.method.clone();
    // The request's clock and, once a sign-in check reads the session, who sent it: for the request log.
    let here = super::reqlog::Here::new(start, &method, &path);
    let peer = parts.extensions.get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip());
    let ip = client_ip(&a, peer, &parts.headers);
    // The older modules read the address from X-Forwarded-For: they hear the one worked out here.
    if let Ok(v) = HeaderValue::from_str(&ip) {
        parts.headers.insert("x-forwarded-for", v);
    }
    let host = parts.headers.get(header::HOST).and_then(|v| v.to_str().ok()).map(str::to_string).or_else(|| parts.uri.authority().map(|x| x.to_string())).unwrap_or_default();
    let master = bare_host(&host) == a.master_host();
    parts.extensions.insert(ClientIp(ip.clone()));
    parts.extensions.insert(ReqId(req_id.clone()));
    parts.extensions.insert(Master(master));
    let api = path.starts_with("/api/") || path == "/api";
    // The browser or app that sent it, kept for the request log (the headers move on with the request).
    let parts_agent = if api { parts.headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).map(str::to_string) } else { None };
    let gz = gzip_ok(&a, &path, &parts.headers);
    // A download that names itself (?dl=), and the company of who asked for it.
    let download = if api && method == Method::GET {
        query.split('&').find_map(|q| q.strip_prefix("dl=")).filter(|n| n.len() == 16 && n.bytes().all(|b| b.is_ascii_hexdigit())).map(str::to_string)
    } else {
        None
    };
    let mut asker = None;

    let mut resp = 'answer: {
        // The host gate splits the two services before anything else runs.
        if api && ((master && !master_api(&method, &path)) || (!master && master_only(&path))) {
            break 'answer fail(404, "Not found");
        }
        if api && super::backup::closed(&path) {
            let mut r = fail(503, "AnnexOne is putting a backup back; try again in a few minutes");
            r.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from_static("60"));
            break 'answer r;
        }
        if api && !is_desktop(&path) && !desktop_token(&parts.headers).is_empty() && !desktop_reads(&method, &path) {
            break 'answer fail(403, "AnnexOne Desktop reads the API; make changes in the app");
        }
        // Admission: light reads take a lane, changes a write lane; the rest pass straight through.
        let admitted = path.starts_with("/api/")
            && path != "/api/status"
            && !streaming(&path)
            && !heavy_read(&path, &query)
            && !path.contains("/media")
            && !path.contains("/images/")
            && !path.starts_with("/api/images")
            // A file on its way over a slow line would hold a lane for minutes.
            && path != "/api/storage/files"
            && !path.starts_with("/api/storage/uploads/")
            && !path.starts_with("/api/backups")
            && !path.contains("/downloads")
            && !path.ends_with("/file")
            && !path.starts_with("/api/public/");
        // The request guard: body cap, time, and the browser-origin check for changes.
        let (limit, timeout) = limits(&method, &path);
        // AnnexOne Desktop's API takes its token in the Authorization header, never a cookie, so another site's
        // page cannot send it; the desktop app's requests carry no browser origin.
        if method != Method::GET && method != Method::HEAD && !is_desktop(&path) && !allowed_origin(&a, &parts.headers, &host) {
            // No points for it: the visitor's browser sends these when any other site's page tells it to, and points
            // would let that page get the visitor's whole network blocked. The refusal is all it takes.
            tracing::info!("refused a change sent from another site's page, from {}", util::net_of(&ip));
            break 'answer fail(403, "Request origin is not allowed");
        }
        // Reads too: a page elsewhere may make its visitor's browser ask for the API a hundred times a minute, and the points for
        // that would get the visitor's whole network blocked. Nobody is signed in on such a request (the cookies stay with
        // the app), so only what is open to everyone answers it.
        if api && cross_site(&parts.headers) && !path.starts_with("/api/public/") && path != "/api/status" && !is_desktop(&path) && desktop_token(&parts.headers).is_empty() {
            break 'answer fail(403, "Request origin is not allowed");
        }
        // A blocked browser or client gets no further; the status page stays open.
        if api && path != "/api/status" {
            match blocked(&a, &ip, &method, &path, &query, &parts.headers).await {
                Ok(Some(p)) => {
                    parts.extensions.insert(p);
                }
                Ok(None) => {}
                Err(r) => break 'answer r,
            }
        }
        if download.is_some() {
            asker = parts.extensions.get::<Prefetched>().and_then(|p| super::once::company(p.raw.as_deref()));
        }
        // A body longer than the small ones is only for somebody signed in: the older routes read it before they look
        // at who sent it.
        let known = parts.extensions.get::<Prefetched>().is_some_and(|p| p.raw.is_some());
        let owner = if limit > SMALL_BODY && !known { super::desktop::desktop_owner(&a.old.db, desktop_token(&parts.headers)).await } else { None };
        let limit = match limit {
            n if n <= SMALL_BODY && known => n,
            n if n <= SMALL_BODY => n.min(ANON_BODY),
            n if known || owner.is_some() => n,
            _ => ANON_BODY,
        };
        // A change sent with a key of its own is made once, however often it arrives (once.rs).
        let mut once = super::once::key_of(&method, &path, &parts.headers).and_then(|k| {
            let p = parts.extensions.get::<Prefetched>()?;
            Some((k.to_string(), super::once::who(&p.key, p.raw.as_deref())?, bytes::Bytes::new()))
        });
        // Print jobs and layouts go to the older modules, which read a body with no room taken for it: it is taken in here, as
        // the newer routes take theirs (web.rs), and the room is held until the answer.
        let printing = limit > SMALL_BODY && method != Method::GET && (path == "/api/printing/jobs" || as_desktop(&path).starts_with("/api/desktop/layouts"));
        let mut room = None;
        // A small body is taken in before the request takes a lane, so senders of slow bodies hold up only themselves.
        let body = if admitted && method != Method::GET && method != Method::HEAD && limit <= SMALL_BODY {
            let Some(_sending) = Sending::start(&ip, known) else { break 'answer busy() };
            let asked = Instant::now();
            let read = tokio::time::timeout(BODY_WAIT, axum::body::to_bytes(body, limit)).await;
            // What a slow line took of the request's time is logged apart from the server's own work.
            here.waited(asked.elapsed());
            match read {
                Ok(Ok(b)) => {
                    if let Some(o) = &mut once {
                        o.2 = b.clone();
                    }
                    Body::from(b)
                }
                Ok(Err(_)) => break 'answer fail(413, "The request is too large"),
                Err(_) => break 'answer fail(408, "The request took too long to arrive; please try again"),
            }
        } else if printing {
            once = None;
            let (tid, uid) = owner
                .or_else(|| {
                    let s: crate::mdl::Session = serde_json::from_slice(parts.extensions.get::<Prefetched>()?.raw.as_deref()?).ok()?;
                    Some((s.tenant_id, s.user_id))
                })
                .unwrap_or_default();
            match super::web::take_body(Body::new(http_body_util::Limited::new(body, limit)), &tid, &uid).await {
                Ok((b, _)) if b.iter().filter(|x| **x == b',').count() > MAX_PARTS => break 'answer fail(413, "This is too long to print in one job; print a shorter period or fewer pages"),
                Ok((b, held)) => {
                    room = held;
                    Body::from(b)
                }
                Err(r) => break 'answer r,
            }
        } else {
            // A long body is not read here, so nothing says what a key was given for.
            once = None;
            Body::new(http_body_util::Limited::new(body, limit))
        };
        let lane = if admitted && limit <= SMALL_BODY {
            let (sem, wait) = if method == Method::GET { (&a.lanes, 8) } else { (&a.write_lanes, 10) };
            match sem.clone().try_acquire_owned() {
                Ok(p) => Some(p),
                Err(_) => match tokio::time::timeout(Duration::from_secs(wait), sem.clone().acquire_owned()).await {
                    Ok(Ok(p)) => Some(p),
                    _ => break 'answer busy(),
                },
            }
        } else {
            None
        };
        let req = Request::from_parts(parts, body);
        let (clock, id, m, p) = (here.clone(), req_id.clone(), method.clone(), path.clone());
        let go = async move {
            let (_lane, _room) = (lane, room);
            match tokio::time::timeout(timeout, super::reqlog::within(clock, next.run(req))).await {
                Ok(r) => r,
                Err(_) => {
                    tracing::warn!("request {id} {m} {p}: out of time after {}s", timeout.as_secs());
                    busy()
                }
            }
        };
        match once {
            Some((key, who, sent)) => super::once::run(&a, &who, &key, &method, &format!("{path}?{query}"), &sent, Box::pin(go)).await,
            None => go.await,
        }
    };
    secure(&a, &mut resp, &req_id);
    // The browser takes a download by itself and tells the page nothing. One that names itself (?dl=) is answered with a
    // cookie of that name, which the page can read: the status of the reply, so its button waits until the file begins.
    // Once the last of the file is out, the company's live channel says so, and the page says "Downloaded".
    if let Some(name) = download {
        let safe = if a.cfg.secure_cookies { "; Secure" } else { "" };
        if let Ok(v) = HeaderValue::from_str(&format!("annexprime_dl_{name}={}; Path=/; Max-Age=60; SameSite=Strict{safe}", resp.status().as_u16())) {
            resp.headers_mut().append(header::SET_COOKIE, v);
        }
        if let Some(tid) = asker.filter(|_| resp.status().is_success()) {
            resp = live::until_sent(&a, tid, name, resp);
        }
    }
    if !gz {
        resp.extensions_mut().insert(NoGzip);
    }
    let route = resp.extensions().get::<RoutePattern>().map(|r| r.0.to_string()).unwrap_or_else(|| path.clone());
    let took = start.elapsed();
    let status = resp.status().as_u16();
    if status >= 500 || (took > Duration::from_secs(2) && !long(&route)) {
        tracing::warn!("request {req_id} {method} {route}: {status} in {}ms", took.as_millis());
    }
    // Every API request goes in the request log with its latency, reads too; the status checks of monitors do not. Nor does
    // a visit to a link's page, which is nobody's of a company and dozens of requests at a time: only what went wrong
    // there is kept, so a crowd or a flood of visitors writes nothing to the database or the disk.
    let visit = route.starts_with("/api/public/brochures/") && (status < 400 || status == 404 || status == 429 || status == 503);
    if api && path != "/api/status" && !visit {
        let agent = parts_agent.as_deref().unwrap_or("");
        // A public link's path holds its token, which opens the file: the log keeps the route's pattern instead.
        let path = if path.starts_with("/api/public/") && !route.is_empty() { route.clone() } else { path };
        super::reqlog::record(&a, &here, super::reqlog::Seen { method: method.as_str(), path: &path, route: &route, status, took, ip: &ip, agent, req_id: &req_id, master });
    }
    resp
}

/// blocked refuses a blocked browser, and a blocked client unless the browser signed in here before. It reads the
/// session in the same Redis round trip, for authenticate.
async fn blocked(a: &A, ip: &str, method: &Method, path: &str, query: &str, headers: &HeaderMap) -> Result<Option<Prefetched>, Response> {
    let dev = block::device_of_headers(headers);
    let client = block::client_of(ip);
    let cache_key = format!("{client}|{dev}");
    let (token, _) = token_of(headers, method, path, query);
    let has_tok = token.len() == 64;
    // Fast path: the local copies before Redis.
    if a.hot.blocks.get(&cache_key).is_some() {
        if !has_tok {
            return Ok(None);
        }
        let key = session_key(&token);
        if let Some(raw) = a.hot.sessions.get(&key) {
            return Ok(Some(Prefetched { key, raw: Some(raw.to_vec()) }));
        }
    }
    let mut keys = vec![block::block_key(a, "client", &client), block::block_key(a, "dev", cmp_or(&[&dev, "-"])), risk::risk_key(&["known", cmp_or(&[&dev, "-"])])];
    if has_tok {
        keys.push(session_key(&token));
    }
    let Ok(vals) = a.kv.run(keys.iter().map(|k| Op::Get(k.clone())).collect()).await else { return Ok(None) };
    let mut pre = None;
    if keys.len() == 4 {
        let raw = vals.get(3).cloned().and_then(|v| v.bytes());
        if let Some(r) = &raw {
            a.hot.sessions.put(&keys[3], Arc::new(r.clone()));
        }
        pre = Some(Prefetched { key: keys[3].clone(), raw });
    }
    let nil = |i: usize| vals.get(i).is_none_or(|v| v.is_nil());
    if (!dev.is_empty() && !nil(1)) || (!nil(0) && (dev.is_empty() || nil(2))) {
        let mut r = super::web::reply_resp(403, &serde_json::json!({"error": "This device is blocked after suspicious activity. Try again later, or ask AnnexOne to lift the block.", "blocked": true}));
        r.headers_mut().insert(header::CONNECTION, HeaderValue::from_static("close"));
        return Err(r);
    }
    a.hot.blocks.put(&cache_key, ());
    Ok(pre)
}

// ----- the route guards -----

/// Hold is what a guard keeps until the handler is done: a seat, or work to do after it.
enum Hold {
    Permit(#[allow(dead_code)] tokio::sync::OwnedSemaphorePermit),
    Post { tid: String, tab: String, kind: String },
    Risk(Box<risk::After>),
}

/// run passes a request through its route's guards, then to its handler, then through what the guards do after.
pub async fn run(a: A, spec: Arc<Spec>, mut c: Ctx, body: Body) -> Res {
    let mut own = false;
    let mut holds: Vec<Hold> = Vec::new();
    // The body is read once the guards that need none of it have passed: before it, nobody makes the server hold tens of
    // megabytes. The sign-in checks read the login from it, so theirs (small) comes first.
    let mut unread = body;
    for g in &spec.guards {
        match g {
            G::Auth => authenticate(&a, &mut c).await?,
            G::LocalRate(scope, max, secs) => local_rate(&a, &c, scope, *max, *secs)?,
            G::Rate(scope, max, secs) => rate_limit(&a, &c, scope, *max, *secs).await?,
            G::Visit(scope, max, secs) => holds.push(Hold::Permit(visit(&a, &c, scope, *max, *secs).await?)),
            G::Entitled => entitled(&a, &mut c).await?,
            G::OwnBody => own = true,
            G::Post => holds.push(Hold::Post { tid: c.tenant().to_string(), tab: c.header("x-tab").to_string(), kind: c.param("kind").to_string() }),
            G::Risk(action) => {
                let body = std::mem::take(&mut unread);
                let _room = c.read_body(body).await?;
                holds.push(Hold::Risk(Box::new(risk::check(&a, &c, action).await?)));
            }
            G::Own(o) => own_data(&a, &c, o).await?,
            G::Permit(area) => permit(&a, &c, area)?,
            G::Seated => holds.push(Hold::Permit(seat(&a.seats).await?)),
            G::SearchSeated => holds.push(Hold::Permit(seat(&a.searches).await?)),
            G::RootOnly => root_only(&a, &c)?,
            G::RootUnlocked => root_unlocked(&a, &c).await?,
        }
    }
    let _room = if spec.stream_body {
        *c.stream.get_mut() = Some(unread);
        None
    } else {
        c.read_body(unread).await?
    };
    if own {
        own_body(&mut c);
    }
    let method = c.method.clone();
    let route = spec.route;
    let locals = c.locals.clone();
    let res = (spec.h)(a.clone(), c).await;
    let status = match &res {
        Ok(r) | Err(r) => r.status().as_u16(),
    };
    for h in holds.into_iter().rev() {
        match h {
            Hold::Post { tid, tab, kind } => {
                if method != Method::GET && status < 300 {
                    live::announce(&a, route, &tid, &tab);
                    super::store::watch_stock(&a, route, &kind, &tid);
                }
            }
            Hold::Risk(after) => {
                let login = locals.lock().login.clone();
                risk::outcome(&a, *after, status, route, &login).await
            }
            Hold::Permit(_) => {}
        }
    }
    res.map(|mut r| {
        r.extensions_mut().insert(RoutePattern(route));
        r
    })
    .map_err(|mut r| {
        r.extensions_mut().insert(RoutePattern(route));
        r
    })
}

/// seat waits for a seat for a heavy read, at most ten seconds (then 503: the app asks again a moment later).
async fn seat(sem: &Arc<tokio::sync::Semaphore>) -> Result<tokio::sync::OwnedSemaphorePermit, Response> {
    if let Ok(p) = sem.clone().try_acquire_owned() {
        return Ok(p);
    }
    match tokio::time::timeout(Duration::from_secs(10), sem.clone().acquire_owned()).await {
        Ok(Ok(p)) => Ok(p),
        _ => Err(busy()),
    }
}

/// take_seat is seat for a handler that decides itself whether it is heavy (a records list).
pub async fn take_seat(a: &A) -> Result<tokio::sync::OwnedSemaphorePermit, Response> {
    seat(&a.seats).await
}

/// old_seat is take_seat for the older modules, which know the app only once it runs.
pub async fn old_seat() -> Result<Option<tokio::sync::OwnedSemaphorePermit>, Response> {
    match live::app() {
        Some(a) => take_seat(&a).await.map(Some),
        None => Ok(None),
    }
}

fn identity(c: &Ctx) -> String {
    match &c.session {
        Some(s) => format!("{}:{}", s.tenant_id, s.user_id),
        None => super::util::net_of(&c.ip),
    }
}

/// over_limit answers 429 to the request that made count n of a window allowing max. Past the limit once is a
/// suspicious point or three; three times past it is a flood, which blocks the browser.
fn over_limit(a: &A, c: &Ctx, scope: &str, n: i64, max: i64, secs: u64) -> Result<(), Response> {
    if n <= max {
        return Ok(());
    }
    if cross_site(&c.headers) {
        // What another site's page made the visitor's browser send (public addresses alone, see global) gets the answer and no
        // points: they would be the visitor's.
    } else if n == max + 1 {
        block::strike(a, c.who(), block::STRIKE_FLOOD, format!("past the {scope} rate limit"));
    } else if n == 3 * max {
        block::strike(a, c.who(), block::STRIKE_FLOOD_BIG, format!("three times past the {scope} rate limit"));
    }
    let mut r = fail(429, "Too many requests. Please try again later.");
    if let Ok(v) = HeaderValue::from_str(&secs.to_string()) {
        r.headers_mut().insert(header::RETRY_AFTER, v);
    }
    Err(r)
}

/// rate_limit counts requests a window in Redis, per person when signed in, else per address.
pub async fn rate_limit(a: &A, c: &Ctx, scope: &str, max: i64, secs: u64) -> Result<(), Response> {
    let bucket = chrono::Utc::now().timestamp() / secs as i64;
    let key = format!("annexprime:limit:{scope}:{}:{bucket}", identity(c));
    match a.kv.one(Op::IncrWindow(key, 1, Duration::from_secs(secs))).await {
        Ok(v) => over_limit(a, c, scope, v.int(), max, secs),
        Err(_) => Err(fail(503, "Authentication service unavailable")),
    }
}

/// local_rate is rate_limit counted in this process, for the limit every signed-in request passes.
fn local_rate(a: &A, c: &Ctx, scope: &'static str, max: i64, secs: u64) -> Result<(), Response> {
    over_limit(a, c, scope, local_count(a, c, scope, secs), max, secs)
}

/// visit is the guard of a link's page and its photos (brochures.rs), which anyone with the address opens. A phone company
/// puts thousands of people behind one address, and a link sent to hundreds of customers is opened by many of them at
/// once: going past the limit is only refused, with no suspicious points, until it is plainly a flood, ten times past it.
/// The place it takes is one of the visitors' own, so a crowd of them waits for each other, for a moment, and never holds
/// up the people at work.
pub async fn visit(a: &A, c: &Ctx, scope: &'static str, max: i64, secs: u64) -> Result<tokio::sync::OwnedSemaphorePermit, Response> {
    let n = local_count(a, c, scope, secs);
    if n > max {
        if n == 10 * max {
            block::strike(a, c.who(), block::STRIKE_FLOOD_BIG, format!("ten times past the {scope} rate limit"));
        }
        let mut r = fail(429, "Too many requests. Please try again in a minute.");
        r.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from(secs));
        return Err(r);
    }
    match tokio::time::timeout(Duration::from_secs(3), a.visits.clone().acquire_owned()).await {
        Ok(Ok(p)) => Ok(p),
        _ => Err(busy()),
    }
}

/// local_count counts a request in its window, across 64 shards, and says how many the person or address has made in it.
fn local_count(a: &A, c: &Ctx, scope: &'static str, secs: u64) -> i64 {
    let lim = a
        .local_limits
        .lock()
        .entry(scope)
        .or_insert_with(|| Arc::new(super::LocalLimit { shards: (0..64).map(|_| parking_lot::Mutex::new((0, std::collections::HashMap::new()))).collect() }))
        .clone();
    let who = identity(c);
    let w = chrono::Utc::now().timestamp() / secs as i64;
    let mut sh = lim.shards[super::hot::shard_of(&who)].lock();
    if sh.0 != w {
        sh.0 = w;
        sh.1.clear();
    }
    let e = sh.1.entry(who).or_insert(0);
    *e += 1;
    *e
}

/// USER_TTL is how long Redis keeps a copy of a user; every change to a user forgets it at once.
const USER_TTL: Duration = Duration::from_secs(20);

/// active_user is the account id while it may work in company tid: active, not being deleted, and of that company
/// or running it as a firm. The copies keep no password hash. Err(None): no such account (or not here).
pub async fn active_user(a: &A, id: &str, tid: &str) -> Result<User, Option<crate::db::DbError>> {
    let key = a.user_key(id);
    let mut u = a.hot.users.get(&key);
    let round = a.hot.users.round(&key);
    if u.is_none() {
        if let Ok(v) = a.kv.one(Op::Get(key.clone())).await {
            if let Some(raw) = v.bytes() {
                if let Ok(x) = crate::m::from_raw::<User>(&raw) {
                    if x.id == id {
                        a.hot.users.put_since(&key, x.clone(), round);
                        u = Some(x);
                    }
                }
            }
        }
    }
    let u = match u {
        Some(u) => u,
        None => {
            let found: Option<User> = a.db.collection("users").find_one_as(doc! {"_id": id}, FindOpts::new().projection(doc! {"pwd_h": 0})).await.map_err(Some)?;
            let Some(x) = found else { return Err(None) };
            // A change made while this was read (a role taken away, the account closed) has forgotten the copies: this one, read
            // before it, is then used for this request alone and kept nowhere.
            if a.hot.users.put_since(&key, x.clone(), round) {
                let raw = bson::serialize_to_vec(&crate::m::to_doc(&x)).unwrap_or_default();
                let _ = a.kv.one(Op::Set(key.clone(), raw, Some(USER_TTL))).await;
                if a.hot.users.round(&key) != round {
                    let _ = a.kv.one(Op::Del(vec![key.clone()])).await;
                }
            }
            x
        }
    };
    if !u.active || u.delete_at.is_some() || (u.tenant_id != tid && !u.firms.iter().any(|f| f == tid)) {
        return Err(None);
    }
    Ok(u)
}

/// with_hash is u with its password hash, for a password check of the signed-in person.
pub async fn with_hash(a: &A, mut u: User) -> User {
    if !u.password_hash.is_empty() || u.id.is_empty() {
        return u;
    }
    if let Ok(Some(d)) = a.db.collection("users").find_one(doc! {"_id": &u.id}, FindOpts::new().projection(doc! {"pwd_h": 1})).await {
        u.password_hash = d.get_str("pwd_h").unwrap_or("").to_string();
    }
    u
}

fn busy_retry(msg: &str) -> Response {
    let mut r = fail(503, msg);
    r.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from_static("2"));
    r
}

/// authenticate reads the session the request carries, its person and company. Only a session that is gone signs
/// the person out (401: the app goes to sign-in); Redis slow or down answers 503, which the app tries again.
async fn authenticate(a: &A, c: &mut Ctx) -> Result<(), Response> {
    let (token, bearer) = token_of(&c.headers, &c.method, &c.path, &query_string(c));
    // AnnexOne Desktop's token reads the API as the person who signed the computer in (global lets it read alone).
    if bearer && token.starts_with("apt_") {
        let Some((tid, uid)) = crate::general::desktop::desktop_owner(&a.old.db, &token).await else {
            return Err(fail(401, "This computer was signed out of AnnexOne Desktop. Sign in again."));
        };
        let u = match active_user(a, &uid, &tid).await {
            Ok(u) => u,
            Err(None) => return Err(fail(401, "Account unavailable")),
            Err(Some(_)) => return Err(busy_retry("The server is busy; trying again")),
        };
        let now = util::now();
        c.session = Some(Session { user_id: uid, tenant_id: tid, agent: "AnnexOne Desktop".into(), ip: c.ip.clone(), at: now, seen: now, ..Default::default() });
        c.set_user(u);
        return opens(c);
    }
    if token.len() != 64 {
        return Err(fail(401, "Please sign in"));
    }
    let key = session_key(&token);
    let data = match c.prefetched.take() {
        Some(p) if p.key == key => p.raw,
        _ => match a.kv.one(Op::Get(key.clone())).await {
            Ok(v) => v.bytes(),
            Err(_) => return Err(busy_retry("The server is busy; trying again")),
        },
    };
    let Some(data) = data else { return Err(fail(401, "Session expired. Please sign in.")) };
    let Ok(mut s) = crate::db::mode::with_json(|| serde_json::from_slice::<Session>(&data)) else {
        return Err(fail(401, "Session expired. Please sign in."));
    };
    // A session works on the address it was made on: the app's or the master console's.
    if s.master != c.master {
        return Err(fail(401, "Please sign in"));
    }
    // Left unused too long: the session ends here, whatever an open tab went on asking by itself.
    if super::auth::idle(&s) {
        a.hot.sessions.forget(&key);
        a.old.auth.hot_sessions.remove(&key);
        let _ = a.kv.run(vec![Op::Del(vec![key.clone(), root_unlock_for(a, &key)]), Op::SRem(util::user_sessions_key(&s.user_id), vec![key])]).await;
        return Err(fail(401, super::auth::IDLE_OUT));
    }
    // Last seen, for the devices list: once a minute is close enough, and only over the session as read, so requests
    // running alongside a company switch never switch it back.
    if util::now().ms() - s.seen.ms() > 60_000 {
        s.seen = util::now();
        s.ip = c.ip.clone();
        if let Ok(seen) = crate::db::mode::with_json(|| serde_json::to_vec(&s)) {
            a.hot.sessions.forget(&key);
            let (kv, k) = (a.kv.clone(), key.clone());
            tokio::spawn(async move {
                let _ = kv.one(Op::Swap(k, data, seen)).await;
            });
        }
    }
    let u = match active_user(a, &s.user_id, &s.tenant_id).await {
        Ok(u) => u,
        Err(None) => return Err(fail(401, "Account unavailable")),
        Err(Some(_)) => return Err(busy_retry("The server is busy; trying again")),
    };
    // Signed out everywhere since this session began (end_sessions).
    if u.out_keep != key && u.out_at.is_some_and(|t| s.at.ms() < t.ms()) {
        return Err(fail(401, "Session expired. Please sign in."));
    }
    if !bearer && c.method != Method::GET && !const_eq(c.header("x-csrf-token").as_bytes(), s.csrf.as_bytes()) {
        c.session = Some(s);
        c.user = Some(u);
        block::strike(a, c.who(), block::STRIKE_CSRF, "a change without the session's security token".into());
        return Err(fail(403, "Invalid security token"));
    }
    // A tab names the firm it shows; after a switch in another tab it must reload. Signing out works from any tab.
    let firm = c.header("x-firm");
    if !firm.is_empty() && firm != s.tenant_id && c.route != "/api/auth/logout" {
        return Err(fail(412, "You switched to another firm in another tab. This page reloads to show it."));
    }
    c.session = Some(s);
    c.session_key = key;
    c.set_user(u);
    opens(c)
}

/// opens refuses a custom role every address it does not name (roles.rs gate); the route's own checks come after.
fn opens(c: &Ctx) -> Result<(), Response> {
    if roles::gate(&c.actor().role, &c.method, &c.path) {
        Ok(())
    } else {
        Err(fail(403, roles::CLOSED))
    }
}

fn query_string(c: &Ctx) -> String {
    if c.has_query("token") {
        format!("token={}", c.query("token"))
    } else {
        String::new()
    }
}

pub fn const_eq(x: &[u8], y: &[u8]) -> bool {
    if x.len() != y.len() {
        return false;
    }
    x.iter().zip(y).fold(0u8, |acc, (p, q)| acc | (p ^ q)) == 0
}

/// entitled lets a signed-in call through only when the account's plan opens the feature its route needs and root has
/// not suspended the account. It keeps the access for the handlers' limits.
async fn entitled(a: &A, c: &mut Ctx) -> Result<(), Response> {
    let x = match plans::access_for(a, c.tenant()).await {
        Ok(x) => x,
        Err(e) => {
            tracing::warn!("request {}: reading the plan failed: {e}", c.req_id);
            return Err(fail(503, "Could not check your plan; try again in a moment"));
        }
    };
    let route = c.route;
    if !x.suspended.is_empty() && !plans::suspended_may(route) {
        return Err(fail(423, format!("AnnexOne suspended this account: {}. Report a problem from Customer care, or contact AnnexOne.", x.suspended)));
    }
    let mut f = plans::feature_of(route, c.method.as_str(), c.param("kind"));
    // Whatever AnnexOne Desktop's token opens, the plan has to have AnnexOne Desktop.
    if x.has(f) && !x.has("printing") && c.session.as_ref().is_some_and(|s| s.csrf.is_empty() && s.agent == "AnnexOne Desktop") {
        f = "printing";
    }
    if !x.has(f) {
        if (f == "printing" || is_desktop(route)) && (x.free || x.plan.eq_ignore_ascii_case("free")) {
            return Err(fail(402, "Free plan accounts cannot use AnnexOne Desktop. Please upgrade to a paid plan."));
        }
        return Err(fail(402, format!("Your plan ({}) does not include {}. Ask AnnexOne to change your plan.", x.plan, plans::feature_label(f))));
    }
    c.access = Some(x);
    Ok(())
}

/// OWNER_KEYS are fields that say whose something is. The server sets them from the session; a body that names them
/// would be trying to add or move data into another company or person, so they are taken out before any handler.
pub const OWNER_KEYS: [&str; 13] = ["tid", "tenantId", "tenant_id", "tenant", "own", "owner", "ownerId", "root", "uid", "userId", "createdBy", "updatedBy", "deletedBy"];

fn own_body(c: &mut Ctx) {
    if c.method == Method::GET || c.method == Method::HEAD || !c.content_type().starts_with("application/json") {
        return;
    }
    if let Some(out) = strip_owners(&c.body) {
        c.body = out.into();
    }
}

/// strip_owners is raw without OWNER_KEYS at any JSON depth; None when there were none.
pub fn strip_owners(raw: &[u8]) -> Option<Vec<u8>> {
    let body = raw.trim_ascii();
    if body.is_empty() || (body[0] != b'{' && body[0] != b'[') {
        return None;
    }
    // Fast path: no protected key and no escape anywhere, nothing to read.
    let has = |needle: &[u8]| body.windows(needle.len()).any(|w| w == needle);
    if !has(b"\\u") && !OWNER_KEYS.iter().any(|k| has(k.as_bytes())) {
        return None;
    }
    let mut v: Value = serde_json::from_slice(body).ok()?;
    fn strip(v: &mut Value) -> bool {
        let mut changed = false;
        match v {
            Value::Object(m) => {
                let before = m.len();
                m.retain(|k, _| !OWNER_KEYS.contains(&k.as_str()));
                changed = m.len() != before;
                for x in m.values_mut() {
                    changed |= strip(x);
                }
            }
            Value::Array(items) => {
                for x in items {
                    changed |= strip(x);
                }
            }
            _ => {}
        }
        changed
    }
    if !strip(&mut v) {
        return None;
    }
    serde_json::to_vec(&v).ok()
}

/// own_data lets a request through only when the ID its route names belongs to the signed-in company (or person).
/// Another company's ID answers 404, as if there were none, so IDs cannot be probed; each one tried is a suspicious
/// point for the browser. Handlers still name the company in every query.
async fn own_data(a: &A, c: &Ctx, o: &Owner) -> Result<(), Response> {
    let id = c.param(o.param);
    let words = cmp_or(&[o.quiet, "Not found"]);
    if id.is_empty() || id.len() > 128 {
        block::strike(a, c.who(), block::STRIKE_NOT_OWN, "an ID that is no ID".into());
        return Err(fail(404, words));
    }
    let s = c.session();
    if o.who == "firm" {
        if !firm_ids(c.actor()).iter().any(|f| f == id) {
            block::strike(a, c.who(), block::STRIKE_NOT_OWN, "a company that is not on the account".into());
            return Err(fail(404, "This company is not on your account"));
        }
        return Ok(());
    }
    let coll = if o.coll.is_empty() {
        let kind = c.param("kind");
        if !known_kind(kind) {
            return Err(fail(404, "Unknown module"));
        }
        kind
    } else {
        o.coll
    };
    let field = cmp_or(&[o.field, "_id"]);
    let mut filter = doc! {field: id};
    let mut owner_key = String::new();
    if o.who == "uid" {
        filter.insert("uid", &s.user_id);
    } else {
        filter.insert("tid", &s.tenant_id);
        owner_key = format!("{coll}|{field}|{id}");
        if a.hot.owners.get(&owner_key).is_some_and(|t| t == s.tenant_id) {
            return Ok(());
        }
    }
    match super::store::col(a, coll).find_one(filter, FindOpts::new().projection(doc! {"_id": 1})).await {
        Ok(Some(_)) => {
            if !owner_key.is_empty() {
                a.hot.owners.put(&owner_key, s.tenant_id.clone());
            }
            Ok(())
        }
        Ok(None) => {
            block::strike(a, c.who(), block::STRIKE_NOT_OWN, format!("an ID that is not the company's ({coll})"));
            Err(fail(404, words))
        }
        Err(e) => Err(super::web::db_error(&e)),
    }
}

pub use crate::auth::{can_read, can_write};

pub fn require_write(c: &Ctx, kind: &str) -> Result<(), Response> {
    if can_write(&c.actor().role, kind) {
        Ok(())
    } else {
        Err(fail(403, "Your role does not allow this action"))
    }
}

pub fn require_read(c: &Ctx, kind: &str) -> Result<(), Response> {
    if can_read(&c.actor().role, kind) {
        Ok(())
    } else {
        Err(fail(403, "Your role does not allow this"))
    }
}

/// server_only keeps the statistics' mathematics to the server and the root account that runs it: people read what comes of
/// it in plain words (plain.rs).
pub fn server_only(c: &Ctx) -> Result<(), Response> {
    if c.actor().root {
        Ok(())
    } else {
        Err(fail(403, "These figures are for the server only; open Statistics"))
    }
}

/// permit lets the person's role view (GET) a module, or change it (any other method). The app never offers a role
/// what it closes, so asking anyway is a suspicious point.
fn permit(a: &A, c: &Ctx, area: &str) -> Result<(), Response> {
    let kind = cmp_or(&[area, c.param("kind")]);
    let role = c.actor().role.as_str();
    if c.method == Method::GET || c.method == Method::HEAD {
        if !can_read(role, kind) {
            block::strike(a, c.who(), block::STRIKE_ROLE, format!("a {} asked to read {}", roles::label(role), short_text(kind, 30)));
            return Err(fail(403, "Your role does not allow this"));
        }
    } else if !can_write(role, kind) {
        block::strike(a, c.who(), block::STRIKE_ROLE, format!("a {} asked to change {}", roles::label(role), short_text(kind, 30)));
        return Err(fail(403, "Your role does not allow this action"));
    }
    Ok(())
}

/// root_only lets only the root account in, signed in on master, in its registered company.
fn root_only(a: &A, c: &Ctx) -> Result<(), Response> {
    let (u, s) = (c.actor(), c.session());
    if !u.root {
        block::strike(a, c.who(), block::STRIKE_ROOT, "asked for the root console without being root".into());
        return Err(fail(404, "Not found"));
    }
    if !c.master || !s.master {
        return Err(fail(404, "Not found"));
    }
    if s.tenant_id != u.tenant_id {
        return Err(fail(403, "Switch to the company you registered to open the root console"));
    }
    Ok(())
}

/// ROOT_UNLOCK_IDLE: unused this long, the console locks; ROOT_UNLOCK_MAX: and this long after the password, whatever.
pub const ROOT_UNLOCK_IDLE: Duration = Duration::from_secs(15 * 60);
pub const ROOT_UNLOCK_MAX: i64 = 2 * 3600;

/// root_unlock_for holds when the session stored at key last confirmed the password.
pub fn root_unlock_for(a: &A, key: &str) -> String {
    format!("annexprime:{}:root-ok:{}", a.cfg.database, key.strip_prefix("annexprime:session:").unwrap_or(key))
}

/// root_until reads when this session's unlock ends, in unix seconds; 0 when it is locked.
pub async fn root_until(a: &A, c: &Ctx) -> i64 {
    let key = root_unlock_for(a, &c.session_key);
    let Ok(v) = a.kv.run(vec![Op::Get(key.clone()), Op::Ttl(key)]).await else { return 0 };
    let at = v.first().map(|x| x.int()).unwrap_or(0);
    let ttl = v.get(1).map(|x| x.int()).unwrap_or(-2);
    if at == 0 || ttl <= 0 {
        return 0;
    }
    let now = chrono::Utc::now().timestamp();
    (now + ttl).min(at + ROOT_UNLOCK_MAX)
}

/// root_unlocked lets a session in that confirmed the password lately (428 otherwise: the app asks for it), and keeps
/// it open another ROOT_UNLOCK_IDLE.
async fn root_unlocked(a: &A, c: &Ctx) -> Result<(), Response> {
    let until = root_until(a, c).await;
    if until == 0 || chrono::Utc::now().timestamp() > until {
        return Err(fail(428, "Confirm your password to open the root console"));
    }
    let _ = a.kv.one(Op::Expire(root_unlock_for(a, &c.session_key), ROOT_UNLOCK_IDLE)).await;
    Ok(())
}
