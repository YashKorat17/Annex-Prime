//! The built app (STATIC_DIR, frontend/dist): served from memory in production, so one HTTPS address serves the app
//! and its API. Paths that are not files get index.html; the app's router takes them. Also robots.txt, sitemap.xml and
//! the status the uptime checks read.

use std::collections::HashMap;
use std::io::Write;
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};

use super::guard::NoGzip;
use super::util::bare_host;
use super::web::{fail, Ctx, Res};
use super::A;

/// Entry is one file of the app, kept in memory with its Brotli copy (made by the build, vite.config.ts) and its gzip copy.
pub struct Entry {
    content_type: &'static str,
    etag: String,
    raw: bytes::Bytes,
    br: Option<bytes::Bytes>,
    gz: Option<bytes::Bytes>,
    immutable: bool,
}

fn content_type(ext: &str) -> &'static str {
    match ext {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "json" => "application/json; charset=utf-8",
        "wasm" => "application/wasm",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "txt" => "text/plain; charset=utf-8",
        "xml" => "application/xml; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn ext_of(p: &str) -> String {
    let last = p.rsplit('/').next().unwrap_or("");
    last.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default()
}

/// load reads every file of the app into memory, with a gzip copy of the text ones worth it.
pub fn load(dir: &str) -> Option<HashMap<String, Entry>> {
    if dir.is_empty() {
        return None;
    }
    let root = std::fs::canonicalize(dir).ok()?;
    let mut m = HashMap::new();
    let mut stack = vec![root.clone()];
    while let Some(d) = stack.pop() {
        let Ok(list) = std::fs::read_dir(&d) else { continue };
        for e in list.flatten() {
            let p = e.path();
            let Ok(t) = e.file_type() else { continue };
            if t.is_dir() {
                stack.push(p);
                continue;
            }
            let Ok(raw) = std::fs::read(&p) else { continue };
            let Ok(rel) = p.strip_prefix(&root) else { continue };
            let web = format!("/{}", rel.to_string_lossy().replace('\\', "/"));
            let ext = ext_of(&web);
            let mut h: u64 = 14695981039346656037;
            for b in &raw {
                h ^= *b as u64;
                h = h.wrapping_mul(1099511628211);
            }
            let mut gz = None;
            if ["html", "js", "mjs", "css", "svg", "json", "wasm", "txt", "xml", "ttf"].contains(&ext.as_str()) && raw.len() >= 512 {
                let mut w = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
                if w.write_all(&raw).is_ok() {
                    if let Ok(z) = w.finish() {
                        if z.len() < raw.len() {
                            gz = Some(bytes::Bytes::from(z));
                        }
                    }
                }
            }
            m.insert(web.clone(), Entry { content_type: content_type(&ext), etag: format!("\"{}-{h:x}\"", raw.len()), raw: bytes::Bytes::from(raw), br: None, gz, immutable: web.starts_with("/assets/") });
        }
    }
    // app.js.br is app.js for the browsers that take Brotli, not a file of its own.
    let small: Vec<String> = m.keys().filter(|k| k.ends_with(".br")).cloned().collect();
    for k in small {
        let Some(z) = m.remove(&k) else { continue };
        if let Some(e) = m.get_mut(k.trim_end_matches(".br")) {
            e.br = Some(z.raw).filter(|z| z.len() < e.gz.as_ref().unwrap_or(&e.raw).len());
        }
    }
    (!m.is_empty()).then_some(m)
}

/// takes says whether an Accept-Encoding header lists a coding, and not as refused (q=0).
pub fn takes(accept: &str, coding: &str) -> bool {
    accept.split(',').any(|x| {
        let (name, q) = x.split_once(';').unwrap_or((x, ""));
        name.trim().eq_ignore_ascii_case(coding) && q.trim().strip_prefix("q=").and_then(|n| n.parse::<f32>().ok()) != Some(0.0)
    })
}

/// clean_path is path.Clean of a rooted path: no empty, "." or ".." elements.
fn clean_path(p: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for part in p.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            x => out.push(x),
        }
    }
    format!("/{}", out.join("/"))
}

fn on_master(a: &A, headers: &HeaderMap) -> bool {
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("");
    bare_host(host) == a.master_host()
}

/// page_headers are what every page and file of the app goes out with.
fn page_headers() -> HeaderMap {
    let mut h = HeaderMap::new();
    // The app prints PDFs from blob: frames and draws QR codes and photos as data: images. 'wasm-unsafe-eval' lets the
    // camera scanner start its barcode and QR decoder (zxing-wasm, served from here) where the browser has none of its
    // own.
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; img-src 'self' data: blob:; media-src 'self' blob:; style-src 'self' 'unsafe-inline'; font-src 'self' data:; frame-src 'self' blob:; object-src 'self' blob:; base-uri 'none'; form-action 'self'; frame-ancestors 'none'"));
    // Scanning uses the camera.
    h.insert("permissions-policy", HeaderValue::from_static("camera=(self), microphone=(), geolocation=(), payment=()"));
    // A page another site opens in a window cannot reach back into the app through window.opener, and the other way
    // round.
    h.insert("cross-origin-opener-policy", HeaderValue::from_static("same-origin"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    h
}

/// Card is what a chat or another site shows of an address: a name, a line and a picture (a path of this server's).
pub struct Card {
    pub title: String,
    pub about: String,
    pub image: String,
}

/// with_head is the app's page with a name, a line and a picture of its own in the head (link_page in brochures.rs). WhatsApp
/// and the like read the head of an address they are sent, and run nothing of the page. None when the app's page is not
/// in memory (development) or not as it is expected.
pub fn with_head(a: &A, c: &Ctx, path: &str, card: &Card) -> Option<Response> {
    let page = std::str::from_utf8(&a.statics.as_ref()?.get("/index.html")?.raw).ok()?;
    let (before, rest) = page.split_once("<title>")?;
    let (_, after) = rest.split_once("</title>")?;
    // The app's own line about itself is taken out: this page is the business's.
    let before = match before.split_once("<meta name=\"description\"") {
        Some((x, y)) => format!("{x}{}", y.split_once('>')?.1),
        None => before.to_string(),
    };
    let base = site_base(a, c);
    let (title, about) = (html_escape(&card.title), html_escape(&card.about));
    let mut head = format!(
        "<title>{title}</title>\n    <meta name=\"description\" content=\"{about}\" />\n    <meta property=\"og:type\" content=\"website\" />\n    <meta property=\"og:title\" content=\"{title}\" />\n    <meta property=\"og:description\" content=\"{about}\" />\n    <meta property=\"og:url\" content=\"{}\" />",
        html_escape(&format!("{base}{path}"))
    );
    if !card.image.is_empty() {
        head += &format!("\n    <meta property=\"og:image\" content=\"{}\" />", html_escape(&format!("{base}{}", card.image)));
    }
    let mut h = page_headers();
    h.insert("x-robots-tag", HeaderValue::from_static("noindex, nofollow"));
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/html; charset=utf-8"));
    let mut r = (StatusCode::OK, h, format!("{before}{head}{after}")).into_response();
    r.extensions_mut().insert(NoGzip);
    Some(r)
}

/// serve answers every path the API's routes do not: the app's files, else its page.
pub async fn serve(a: A, method: Method, path: String, headers: HeaderMap) -> Response {
    let mut r = page(&a, &method, &path, &headers).await;
    r.extensions_mut().insert(NoGzip);
    r
}

async fn page(a: &A, method: &Method, p: &str, headers: &HeaderMap) -> Response {
    if p.starts_with("/api/") || (method != Method::GET && method != Method::HEAD) || a.cfg.static_dir.is_empty() {
        return fail(404, "Not found");
    }
    let master = on_master(a, headers);
    let mut base = page_headers();
    // The master console, and the pages that open for whoever was sent their address: no search engine lists them.
    if master || p.starts_with("/catalog/") || p.starts_with("/share/") {
        base.insert("x-robots-tag", HeaderValue::from_static("noindex, nofollow"));
    }
    let clean = clean_path(p);
    // The worker that reads CAD files (frontend cadworker.ts) runs the Rhino and STEP readers, whose bindings write small
    // functions of their own as they start. They may do so in that worker alone, which in turn reaches nothing: no page,
    // no request, no storage of the app's; the page hands it a file and gets a shape or a picture back.
    if clean.starts_with("/assets/cadworker-") {
        base.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; script-src 'self' 'unsafe-eval'"));
    }
    // Only plain names inside the folder are files.
    let mut plain = !p.contains(['\\', ':', '\0']) && !clean.contains("/.");
    // The master console's address serves its own page, and the app's address never serves that page.
    let page = if master { "master.html" } else { "index.html" };
    if clean == "/master.html" && !master {
        plain = false;
    }
    if let Some(cache) = &a.statics {
        let target = if !plain || (master && clean == "/index.html") || clean == "/" { format!("/{page}") } else { clean.clone() };
        let mut ent = cache.get(&target);
        if ent.is_none() && !target.starts_with("/assets/") {
            ent = cache.get(&format!("/{page}"));
        }
        if let Some(e) = ent {
            let mut h = base;
            if e.immutable {
                h.insert(header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=31536000, immutable"));
            }
            h.insert(header::CONTENT_TYPE, HeaderValue::from_static(e.content_type));
            if let Ok(v) = HeaderValue::from_str(&e.etag) {
                h.insert(header::ETAG, v);
            }
            let hv = |k: header::HeaderName| headers.get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
            let m = hv(header::IF_NONE_MATCH);
            if !m.is_empty() && m == e.etag {
                return (StatusCode::NOT_MODIFIED, h).into_response();
            }
            if e.br.is_some() || e.gz.is_some() {
                h.insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
            }
            if hv(header::RANGE).is_empty() {
                let accept = hv(header::ACCEPT_ENCODING);
                for (coding, copy) in [("br", &e.br), ("gzip", &e.gz)] {
                    let Some(z) = copy.as_ref().filter(|_| takes(&accept, coding)) else { continue };
                    h.insert(header::CONTENT_ENCODING, HeaderValue::from_static(coding));
                    h.insert(header::CONTENT_LENGTH, HeaderValue::from(z.len()));
                    return (StatusCode::OK, h, Body::from(z.clone())).into_response();
                }
            }
            h.insert(header::CONTENT_LENGTH, HeaderValue::from(e.raw.len()));
            return (StatusCode::OK, h, Body::from(e.raw.clone())).into_response();
        }
    }
    let dir = std::path::Path::new(&a.cfg.static_dir);
    let mut file = dir.join(clean.trim_start_matches('/'));
    let mut h = base;
    let is_file = tokio::fs::metadata(&file).await.map(|m| m.is_file()).unwrap_or(false);
    if !plain || !is_file || (master && clean == "/index.html") {
        file = dir.join(page);
    } else if p.starts_with("/assets/") {
        // Vite names these by content hash.
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=31536000, immutable"));
    }
    match tokio::fs::read(&file).await {
        Ok(raw) => {
            h.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type(&ext_of(&file.to_string_lossy()))));
            (StatusCode::OK, h, Body::from(raw)).into_response()
        }
        Err(_) => (StatusCode::NOT_FOUND, h, "404 page not found").into_response(),
    }
}

/// site_base is the public address of the site: https://<DOMAIN>, or the request's own.
pub fn site_base(a: &A, c: &Ctx) -> String {
    if !a.cfg.domain.is_empty() {
        return format!("https://{}", a.cfg.domain);
    }
    host_origin(c)
}

/// host_origin is the scheme and host the request came to, https behind Caddy (X-Forwarded-Proto).
pub fn host_origin(c: &Ctx) -> String {
    let scheme = if c.header("x-forwarded-proto") == "https" { "https" } else { "http" };
    format!("{scheme}://{}", c.header("host"))
}

fn text(content_type: &'static str, body: String) -> Response {
    let mut r = (StatusCode::OK, body).into_response();
    r.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    r
}

/// robots: GET /robots.txt. The workspace, customers' pages and the API stay out of search; the site is in.
pub async fn robots(a: A, c: Ctx) -> Res {
    if c.master {
        return Ok(text("text/plain; charset=utf-8", "User-agent: *\nDisallow: /\n".into()));
    }
    Ok(text(
        "text/plain; charset=utf-8",
        format!("User-agent: *\nAllow: /$\nAllow: /plans\nAllow: /downloads\nAllow: /privacy\nAllow: /terms\nDisallow: /api/\nDisallow: /login\nDisallow: /register\nDisallow: /s/\nDisallow: /c/\nDisallow: /t/\nDisallow: /pay/\nSitemap: {}/sitemap.xml\n", site_base(&a, &c)),
    ))
}

/// sitemap: GET /sitemap.xml, the site's own pages.
pub async fn sitemap(a: A, c: Ctx) -> Res {
    if c.master {
        return Err(fail(404, "Not found"));
    }
    let base = site_base(&a, &c);
    let mut b = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n");
    for p in ["/", "/plans", "/downloads"] {
        b += &format!("<url><loc>{}</loc></url>\n", html_escape(&format!("{base}{p}")));
    }
    b += "</urlset>\n";
    Ok(text("application/xml; charset=utf-8", b))
}

/// html_escape makes text safe inside a page's HTML.
pub fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '\'' => out.push_str("&#39;"),
            '"' => out.push_str("&#34;"),
            c => out.push(c),
        }
    }
    out
}

/// STATUS_FRESH is how long one answer is shared.
const STATUS_FRESH: Duration = Duration::from_secs(3);

/// status: GET /api/status, for uptime checks: the database and Redis answer. Checked afresh at most every few
/// seconds, so a flood of checks costs nothing.
pub async fn status(a: A, _c: Ctx) -> Res {
    if let Some((at, code, body)) = a.status_last.lock().as_ref() {
        if at.elapsed() < STATUS_FRESH {
            return Ok(json_bytes(*code, body.clone()));
        }
    }
    let ok = tokio::time::timeout(Duration::from_secs(2), async { tokio::join!(a.dbc.ping(), a.kv.ping()) }).await.map(|(d, r)| d.is_ok() && r.is_ok()).unwrap_or(false);
    let (code, body) = if ok { (200, bytes::Bytes::from_static(br#"{"app":"AnnexOne","status":"ok"}"#)) } else { (503, bytes::Bytes::from_static(br#"{"app":"AnnexOne","status":"down"}"#)) };
    *a.status_last.lock() = Some((Instant::now(), code, body.clone()));
    Ok(json_bytes(code, body))
}

fn json_bytes(code: u16, body: bytes::Bytes) -> Response {
    let mut r = (StatusCode::from_u16(code).unwrap_or(StatusCode::OK), body).into_response();
    r.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json; charset=utf-8"));
    r
}
