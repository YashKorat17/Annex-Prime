//! Links: pages of the business's products that anyone with the address opens (/catalog/<token>). The Links page makes
//! them, and the PDF Maker makes one of a brochure. A link keeps what it is made of: which products and CAD designs (or
//! every product of some categories, also those added later), how it looks, which details show, the words changed for it,
//! and what stands around them: banners, pages such as About us, how to reach the business. It never keeps the details
//! themselves: they are worked out from the records each time the page asks, so a new photo, rate or stock shows by
//! itself, and what is deleted leaves the page.
//!
//! What goes out is the finished card, line by line, exactly as the PDF says it (PdfMaker.svelte productCard, designCard
//! and edited, which this mirrors), and never the record behind it: a detail that is not ticked, or was hidden or written
//! over for the brochure, does not leave the server.
//!
//! These pages are open to the whole internet, so a crowd, or a flood, must cost next to nothing. A link is worked out
//! once in FRESH however many ask for it (view), its reply is packed once and sent as it is, a page that has it already
//! gets 304, and searching and sorting happen in the visitor's browser: no address here makes the server look for
//! anything. A photo's row is read once in a while and its file goes out with a name and a time that let the network in
//! front of the server (Cloudflare) answer the next visitors itself. The visitors have places of their own (guard.rs
//! visit), so they wait for each other and never keep the people at work waiting.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::Write;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use bson::{doc, Bson};
use bytes::Bytes;
use dashmap::DashMap;
use serde::Deserialize;
use serde_json::{json, Value};

use super::desktopdata::money;
use super::files::serve_upload;
use super::guard::NoGzip;
use super::hot::Hot;
use super::plans::access_for;
use super::shelf::{shelf_of, Shelf, StorageItem, Who};
use super::records::valid_images;
use super::storage::{brochure_design, is_picture, maker_of, may_give, send_picture};
use super::store::{find_records, live_scope, read_company, records_by_id};
use super::util::{new_id, now, random_token, sha256_hex, short_text};
use super::web::{biz, done, fail, ok, Ctx, Res, E};
use super::{audit, guard, statics, A};
use crate::commodities::metals::{group_path_of, group_range, metals_of, plain_float, touch_label};
use crate::commodities::models::{MetalSetting, RangeGroup, Stock, WeightRange};
use crate::db::FindOpts;
use crate::m::{from_doc, to_doc, Time, Zero};
use crate::mdl::{Company, Image, Record};
use crate::model;

/// The most a brochure holds, as the PDF Maker's own limit, and the most links a company keeps.
const MAX_PICKS: usize = 500;
const MAX_LINKS: i64 = 50;
/// The most a link's page shows, with the products that come by themselves (LinkAuto), and how many of the newest are
/// looked through for them.
const MAX_SHOWN: usize = 1000;
const LOOK_THROUGH: i64 = 3000;
/// MAX_WORDS is the most text a link's page holds, in bytes: one item with long words of its own stands under each of its range
/// groups, and every visitor's copy of the page is made in memory. A thousand products with their details are about 1 MB.
const MAX_WORDS: usize = 6 << 20;
const MAX_BANNERS: usize = 8;
const MAX_PAGES: usize = 8;
/// How long a brochure worked out for one visitor serves the next ones: a page of photos asks once for each of them. A link
/// taken away on another server is gone here within it too.
const FRESH: Duration = Duration::from_secs(15);
/// VISITS is how many requests of one address for links' pages pass in a minute (guard.rs visit): a phone company puts
/// thousands of people behind one address, and an open page asks twice a minute.
pub const VISITS: i64 = 300;
/// How long a photo stays with the visitor's browser, and with the network in front of the server, which answers the
/// next visitors with its own copy: ten minutes, so a photo of a link that was closed is soon gone from there too.
const PHOTO_KEPT: &str = "public, max-age=86400, s-maxage=600";

/// LINES are the details a card can show, by the names the PDF Maker ticks them with.
const LINES: [&str; 12] = ["code", "category", "touch", "ranges", "stock", "rate", "wastage", "hsn", "weight", "size", "stones", "notes"];
/// LABELS are what the cards call them; a change made for the brochure goes by them.
const LABELS: [&str; 11] = ["Code", "Category", "Purity", "Sizes", "Weight", "In stock", "Rate", "Wastage", "HSN", "Size", "Stones"];
/// The headings of what has none of its own.
const OTHERS: &str = "Other products";
const CAD: &str = "CAD designs";

model! {
    /// BrochureEdit is what the brochure says of one item in place of its record: facts by their label (blank hides one),
    /// more lines of its own, and the photos that show, the main one first.
    pub struct BrochureEdit {
        title: String => "title" o, "title" o;
        notes: Option<String> => "notes" o, "notes" o;
        facts: BTreeMap<String, String> => "facts" o, "facts" o;
        more: Vec<(String, String)> => "more" o, "more" o;
        photos: Option<Vec<String>> => "imgs" o, "photos" o;
    }
}

model! {
    /// BrochurePick is one product or design in a brochure. groups: the range groups a product came from, so that only its
    /// touches in them show; a blank one says every touch.
    pub struct BrochurePick {
        kind: String => "kind" o, "kind";
        id: String => "id" o, "id";
        groups: Vec<String> => "grps" o, "groups";
        edit: Option<BrochureEdit> => "edit" o, "edit" o;
    }
}

model! {
    /// BrochureLook is how it looks. paper, wide and per are the PDF's alone, kept so the brochure opens again as it was.
    pub struct BrochureLook {
        style: String => "style" o, "style";
        photos: i64 => "photos" o, "photos";
        title: String => "title" o, "title";
        subtitle: String => "sub" o, "subtitle";
        paper: String => "paper" o, "paper";
        wide: bool => "wide" o, "wide";
        per: i64 => "per" o, "per";
        accent: String => "accent" o, "accent";
        cover: bool => "cover" o, "cover";
        fill: bool => "fill" o, "fill";
        contact: bool => "contact" o, "contact";
    }
}

model! {
    /// LinkAuto is the products that come onto a link by themselves, those added later too: all of these metals and
    /// categories (none named: every one; a blank category: what has none), with a photo or in stock alone when asked.
    pub struct LinkAuto {
        on: bool => "on" o, "on";
        metals: Vec<String> => "mets" o, "metals";
        categories: Vec<String> => "cats" o, "categories";
        photo: bool => "photo" o, "photo";
        stock: bool => "stock" o, "stock";
    }
}

model! {
    /// LinkBanner is one of the wide pictures at the top of a link's page, with the words over it. to is where its button
    /// leads: "products", page: and the ID of one of the link's pages, or in: and a heading of its products.
    pub struct LinkBanner {
        image: String => "img" o, "image";
        title: String => "title" o, "title";
        text: String => "text" o, "text";
        button: String => "btn" o, "button";
        to: String => "to" o, "to";
    }
}

model! {
    /// LinkPage is a page of words beside the products, in the menu by its title: About us, and whatever else is added.
    pub struct LinkPage {
        id: String => "id" o, "id";
        title: String => "title" o, "title";
        text: String => "text" o, "text";
        image: String => "img" o, "image";
    }
}

model! {
    /// LinkContact is how a link's visitors reach the business. instagram, facebook, youtube and map are addresses on
    /// those sites and on no other (place).
    pub struct LinkContact {
        phone: String => "phone" o, "phone";
        whatsapp: String => "wa" o, "whatsapp";
        email: String => "email" o, "email";
        address: String => "addr" o, "address";
        hours: String => "hours" o, "hours";
        instagram: String => "insta" o, "instagram";
        facebook: String => "fb" o, "facebook";
        youtube: String => "yt" o, "youtube";
        map: String => "map" o, "map";
    }
}

model! {
    /// LinkSite is what a link's page shows around its products. notice is the line above the menu.
    pub struct LinkSite {
        notice: String => "notice" o, "notice";
        banners: Vec<LinkBanner> => "banners" o, "banners";
        pages: Vec<LinkPage> => "pages" o, "pages";
        contact: LinkContact => "contact" o, "contact";
    }
}

model! {
    /// Brochure is one link. by is what its items stand under: "", category or range; show the details ticked. name is what
    /// the business calls the link in its own list; off: its page is closed until it is opened again. What came with
    /// the Links page (name, auto, site) is None when a request leaves it out, which then changes nothing of it. giver is who
    /// saved it last, by ID: its designs show for as long as that person may give them.
    pub struct Brochure {
        id: String => "_id" o, "id";
        tenant_id: String => "tid" o, "-";
        token: String => "tok" o, "token";
        name: Option<String> => "name" o, "name" o;
        picks: Vec<BrochurePick> => "picks", "picks";
        auto: Option<LinkAuto> => "auto" o, "auto" o;
        look: BrochureLook => "look" o, "look";
        show: Vec<String> => "show" o, "show";
        by: String => "by" o, "by";
        site: Option<LinkSite> => "site" o, "site" o;
        off: bool => "off" o, "off";
        made_by: String => "made_by" o, "madeBy";
        giver: String => "gvr" o, "-";
        created_at: Time => "c_at" o, "createdAt";
        updated_at: Time => "u_at" o, "updatedAt";
    }
}

model! {
    /// LinkRow is a link as the app lists it; what it is made of comes with the link itself (one_brochure).
    pub struct LinkRow {
        id: String => "id", "id";
        token: String => "tok", "token";
        name: String => "name", "name";
        title: String => "title", "title";
        items: i64 => "items", "items";
        auto: bool => "auto", "auto";
        off: bool => "off", "off";
        made_by: String => "made_by", "madeBy";
        created_at: Time => "c_at", "createdAt";
        updated_at: Time => "u_at", "updatedAt";
    }
}

fn row_of(b: &Brochure) -> LinkRow {
    LinkRow {
        id: b.id.clone(),
        token: b.token.clone(),
        name: b.name.clone().unwrap_or_default(),
        title: b.look.title.clone(),
        items: b.picks.len() as i64,
        auto: b.auto.as_ref().is_some_and(|x| x.on),
        off: b.off,
        made_by: b.made_by.clone(),
        created_at: b.created_at,
        updated_at: b.updated_at,
    }
}

fn valid_ref(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn cut(s: &str, n: usize) -> String {
    s.trim().chars().take(n).collect()
}

fn one_of(v: &str, list: &[&str]) -> String {
    list.iter().find(|x| **x == v).or(list.first()).map(|x| x.to_string()).unwrap_or_default()
}

fn clean_edit(e: BrochureEdit) -> Option<BrochureEdit> {
    let out = BrochureEdit {
        title: short_text(&e.title, 160),
        notes: e.notes.map(|n| cut(&n, 2000)),
        facts: e.facts.into_iter().filter(|(k, _)| LABELS.contains(&k.as_str())).map(|(k, v)| (k, cut(&v, 600))).collect(),
        more: e.more.iter().map(|(k, v)| (short_text(k, 60), cut(v, 600))).filter(|(k, v)| !k.is_empty() || !v.is_empty()).take(20).collect(),
        photos: e.photos.map(|p| p.into_iter().filter(|i| valid_ref(i)).take(5).collect()),
    };
    (!out.is_zero()).then_some(out)
}

/// place takes the address of the business on a site it is known for, whose addresses start with one of these. No other
/// address goes on a link: its page stands under AnnexOne's own name, and must not send its visitors just anywhere.
fn place(v: &str, name: &str, starts: &[&str]) -> Result<String, E> {
    let v = v.trim();
    if v.is_empty() {
        return Ok(String::new());
    }
    let low = v.to_ascii_lowercase();
    let from = if low.starts_with("https://") { 8 } else if low.starts_with("http://") { 7 } else { 0 };
    let rest = low[from..].strip_prefix("www.").unwrap_or(&low[from..]);
    let odd = |c: char| c.is_whitespace() || c.is_control() || matches!(c, '"' | '\'' | '<' | '>' | '\\' | '`');
    if v.len() > 500 || v.contains(odd) || !starts.iter().any(|s| rest.starts_with(s)) {
        return Err(biz(format!("Paste the {name} address as the app or the browser gives it (https://{}…)", starts[0])));
    }
    Ok(format!("https://{}", &v[from..]))
}

fn image_ref(id: String) -> String {
    if valid_ref(&id) { id } else { String::new() }
}

/// site_images are the pictures of a link's banners and pages.
fn site_images(s: &LinkSite) -> Vec<String> {
    s.banners.iter().map(|x| &x.image).chain(s.pages.iter().map(|x| &x.image)).filter(|i| !i.is_empty()).cloned().collect()
}

/// clean_site takes the banners, pages and contact of a link, and leaves out the ones with nothing in them.
fn clean_site(s: LinkSite) -> Result<LinkSite, E> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut pages: Vec<LinkPage> = Vec::new();
    for p in s.pages.into_iter().take(MAX_PAGES) {
        let (title, text, image) = (short_text(&p.title, 40), cut(&p.text, 8000), image_ref(p.image));
        if text.is_empty() && image.is_empty() {
            continue;
        }
        if title.is_empty() {
            return Err(biz("Give every page a name: it stands in the menu"));
        }
        let id = if valid_ref(&p.id) && !seen.contains(&p.id) { p.id } else { new_id() };
        seen.insert(id.clone());
        pages.push(LinkPage { id, title, text, image });
    }
    let leads = |to: &str| to == "products" || to.strip_prefix("page:").is_some_and(|id| seen.contains(id)) || to.strip_prefix("in:").is_some_and(|h| !h.is_empty());
    let banners = s
        .banners
        .into_iter()
        .map(|b| {
            let to = cut(&b.to, 200);
            LinkBanner { image: image_ref(b.image), title: short_text(&b.title, 90), text: short_text(&b.text, 240), button: short_text(&b.button, 30), to: if leads(&to) { to } else { String::new() } }
        })
        .filter(|b| !b.image.is_empty() || !b.title.is_empty())
        .take(MAX_BANNERS)
        .collect();
    let c = s.contact;
    let digits: String = c.whatsapp.chars().filter(char::is_ascii_digit).collect();
    if !digits.is_empty() && !(10..=15).contains(&digits.len()) {
        return Err(biz("Enter the WhatsApp number with its country code, such as 91 98250 12345"));
    }
    Ok(LinkSite {
        notice: short_text(&s.notice, 160),
        banners,
        pages,
        contact: LinkContact {
            phone: short_text(&c.phone, 60),
            // A number of ten digits is one of India's.
            whatsapp: if digits.len() == 10 { format!("91{digits}") } else { digits },
            email: short_text(&c.email, 120),
            address: cut(&c.address, 400),
            hours: cut(&c.hours, 300),
            instagram: place(&c.instagram, "Instagram", &["instagram.com/"])?,
            facebook: place(&c.facebook, "Facebook", &["facebook.com/", "m.facebook.com/", "fb.com/", "fb.me/"])?,
            youtube: place(&c.youtube, "YouTube", &["youtube.com/", "m.youtube.com/", "youtu.be/"])?,
            map: place(&c.map, "Google Maps", &["maps.app.goo.gl/", "goo.gl/maps/", "maps.google.com/", "google.com/maps", "google.co.in/maps"])?,
        },
    })
}

fn clean_auto(x: LinkAuto) -> LinkAuto {
    let names = |l: Vec<String>| l.iter().map(|n| short_text(n, 120)).collect::<BTreeSet<_>>().into_iter().take(200).collect::<Vec<_>>();
    LinkAuto { metals: names(x.metals).into_iter().filter(|m| !m.is_empty()).collect(), categories: names(x.categories), ..x }
}

/// called_now puts what a brochure says of an item's purity under that label: before v2.14 the label was Touch.
fn called_now(mut b: Brochure) -> Brochure {
    for e in b.picks.iter_mut().filter_map(|p| p.edit.as_mut()) {
        if let Some(say) = e.facts.remove("Touch") {
            e.facts.entry("Purity".into()).or_insert(say);
        }
    }
    b
}

/// clean takes what a brochure is made of from what was sent, each item once, and leaves out anything the page knows nothing of.
fn clean(i: Brochure) -> Result<Brochure, E> {
    let i = called_now(i);
    let mut seen: HashSet<String> = HashSet::new();
    let picks: Vec<BrochurePick> = i
        .picks
        .into_iter()
        .filter(|p| (p.kind == "product" || p.kind == "design") && valid_ref(&p.id) && seen.insert(p.id.clone()))
        .map(|p| BrochurePick { groups: p.groups.into_iter().filter(|g| g.is_empty() || valid_ref(g)).take(100).collect(), edit: p.edit.and_then(clean_edit), kind: p.kind, id: p.id })
        .collect();
    if picks.len() > MAX_PICKS {
        return Err(biz(format!("A brochure holds up to {MAX_PICKS}")));
    }
    let l = i.look;
    Ok(Brochure {
        picks,
        name: i.name.map(|n| short_text(&n, 60)),
        auto: i.auto.map(clean_auto),
        site: i.site.map(clean_site).transpose()?,
        look: BrochureLook {
            style: one_of(&l.style, &["cards", "list", "photos", "table"]),
            photos: l.photos.clamp(0, 5),
            title: short_text(&l.title, 80),
            subtitle: short_text(&l.subtitle, 160),
            paper: one_of(&l.paper, &["A4", "A5"]),
            per: l.per.clamp(1, 20),
            accent: one_of(&l.accent, &["", "blue", "green", "maroon", "gold", "purple"]),
            ..l
        },
        show: LINES.iter().filter(|k| i.show.iter().any(|s| s == *k)).map(|k| k.to_string()).collect(),
        by: one_of(&i.by, &["", "category", "range"]),
        ..Default::default()
    })
}

async fn find(a: &A, c: &Ctx) -> Result<Brochure, E> {
    a.db.collection("brochures").find_one_as::<Brochure>(doc! {"_id": c.param("id"), "tid": c.tenant()}, FindOpts::new()).await?.map(called_now).ok_or_else(|| E::Http(404, "This link was deleted".into()))
}

fn title_of(b: &Brochure) -> &str {
    if b.look.title.is_empty() { "Product brochure" } else { &b.look.title }
}

/// list_brochures: GET /api/brochures, the company's links, the newest first, without what they are made of.
pub async fn list_brochures(a: A, c: Ctx) -> Res {
    // How many items a link holds is counted in the database: five hundred of them on each of fifty links stay there.
    let docs = a
        .db
        .collection("brochures")
        .aggregate(vec![
            doc! {"$match": {"tid": c.tenant()}},
            doc! {"$sort": {"c_at": -1}},
            doc! {"$limit": MAX_LINKS},
            doc! {"$set": {"items": {"$size": {"$ifNull": ["$picks", []]}}}},
            doc! {"$unset": ["picks", "site", "show"]},
        ])
        .await?;
    let rows: Vec<LinkRow> = docs
        .into_iter()
        .filter_map(|d| {
            let items = super::records_ext::gi64(&d, "items");
            Some(LinkRow { items, ..row_of(&from_doc::<Brochure>(d).ok()?) })
        })
        .collect();
    ok(200, &format!("{} links", rows.len()), &rows)
}

/// one_brochure: GET /api/brochures/:id, a link with all it is made of, to change it.
pub async fn one_brochure(a: A, c: Ctx) -> Res {
    ok(200, "Link", &find(&a, &c).await?)
}

/// save_brochure: POST /api/brochures {picks, auto, look, show, by, name, site} makes a link, PATCH /api/brochures/:id
/// changes what one shows (its address stays). The PDF Maker sends the brochure alone, so what a request does not name
/// (name, auto, site) stays as it was. It saves the link it has open by itself as the brochure changes, so the activity
/// log notes such a change once in ten minutes and not with every tick.
pub async fn save_brochure(a: A, c: Ctx) -> Res {
    let input: Brochure = c.bind("Send the link as JSON")?;
    let mut r = clean(input)?;
    if r.picks.iter().any(|p| p.kind == "design") {
        let who = Who::new(&c.actor().id, &c.actor().role, c.actor().root);
        let shelf = shelf_of(&a.old, c.tenant()).await.map_err(E::from)?;
        // One deleted since is passed over, as the page passes over it.
        for p in r.picks.iter().filter(|p| p.kind == "design") {
            let Some(it) = shelf.get(&p.id) else { continue };
            if brochure_design(&shelf, &p.id).is_none() || !may_give(&shelf, &who, &p.id) {
                return Err(biz(format!("{} is private, or yours to see alone: take it out of the brochure to show it on a link", short_text(&it.name, 80))).into());
            }
        }
    }
    // Two people making links at once must not pass the limit together.
    let _lock = a.lock_tenant(c.tenant()).await;
    let before = if c.param("id").is_empty() {
        if a.db.collection("brochures").count(doc! {"tid": c.tenant()}).await? >= MAX_LINKS {
            return Err(fail(409, format!("A company keeps up to {MAX_LINKS} links; delete one first")));
        }
        None
    } else {
        Some(find(&a, &c).await?)
    };
    if let Some(b) = &before {
        r.name = r.name.or_else(|| b.name.clone());
        r.auto = r.auto.or_else(|| b.auto.clone());
        r.site = r.site.or_else(|| b.site.clone());
        r.off = b.off;
    }
    // Its banners and pages go to people outside, so their pictures are the company's own and no private design's.
    if let Some(s) = &r.site {
        let had = before.as_ref().and_then(|b| b.site.as_ref()).map(site_images).unwrap_or_default();
        let new: Vec<String> = site_images(s).into_iter().filter(|i| !had.contains(i)).collect::<BTreeSet<_>>().into_iter().collect();
        valid_images(&a, &c, &new, &[]).await?;
    }
    if r.picks.is_empty() && !r.auto.as_ref().is_some_and(|x| x.on) {
        return Err(biz("Choose what the link shows first: products by category, or products and designs one by one").into());
    }
    let t = now();
    r.id = before.as_ref().map(|b| b.id.clone()).unwrap_or_else(new_id);
    r.tenant_id = c.tenant().to_string();
    r.token = before.as_ref().map(|b| b.token.clone()).unwrap_or_else(new_token);
    r.made_by = before.as_ref().map(|b| b.made_by.clone()).unwrap_or_else(|| c.actor().name.clone());
    r.giver = c.actor().id.clone();
    r.created_at = before.as_ref().map(|b| b.created_at).unwrap_or(t);
    r.updated_at = t;
    let noted = before.as_ref().is_none_or(|b| t.ms() - b.updated_at.ms() > 600_000);
    let (ar, cr, rr, fresh) = (&a, &c, &r, before.is_none());
    audit::tx(&a, || async move {
        ar.db.collection("brochures").replace_one(doc! {"_id": &rr.id, "tid": cr.tenant()}, to_doc(rr), fresh).await?;
        if noted {
            let detail = format!("{} · {}", title_of(rr), if rr.auto.as_ref().is_some_and(|x| x.on) { "products by category".to_string() } else { format!("{} items", rr.picks.len()) });
            audit::change(ar, cr, if fresh { "made a link" } else { "updated a link" }, "brochures", &rr.id, &detail, None, None).await?;
        }
        Ok::<_, crate::db::DbError>(())
    })
    .await?;
    forget(&r.token);
    ok(if fresh { 201 } else { 200 }, if fresh { "The link is ready" } else { "Saved: the link shows it now" }, &row_of(&r))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct StateIn {
    off: Option<bool>,
    renew: bool,
}

/// brochure_state: POST /api/brochures/:id/state {off, renew}. off closes the link's page until it is opened again; renew
/// gives the link a new address, and the old one, which went to the wrong people, opens nothing from then on.
pub async fn brochure_state(a: A, c: Ctx) -> Res {
    let input: StateIn = c.bind("Say what to do with the link")?;
    let _lock = a.lock_tenant(c.tenant()).await;
    let was = find(&a, &c).await?;
    let mut r = was.clone();
    r.off = input.off.unwrap_or(r.off);
    if input.renew {
        r.token = new_token();
    }
    let (say, noted) = match (input.renew, r.off == was.off, r.off) {
        (true, ..) => ("The link has a new address; the old one opens nothing now", "gave a link a new address"),
        (_, true, _) => return ok(200, "Nothing changed", &row_of(&r)),
        (_, _, true) => ("The link is closed: its page shows nothing until you open it again", "closed a link"),
        _ => ("The link is open", "opened a link"),
    };
    r.updated_at = now();
    let (ar, cr, rr) = (&a, &c, &r);
    audit::tx(&a, || async move {
        ar.db.collection("brochures").replace_one(doc! {"_id": &rr.id, "tid": cr.tenant()}, to_doc(rr), false).await?;
        audit::change(ar, cr, noted, "brochures", &rr.id, title_of(rr), None, None).await
    })
    .await?;
    forget(&was.token);
    forget(&r.token);
    ok(200, say, &row_of(&r))
}

/// delete_brochure: DELETE /api/brochures/:id. Its address opens nothing from then on.
pub async fn delete_brochure(a: A, c: Ctx) -> Res {
    let r = find(&a, &c).await?;
    let (ar, cr, rr) = (&a, &c, &r);
    audit::tx(&a, || async move {
        ar.db.collection("brochures").delete_one(doc! {"_id": &rr.id, "tid": cr.tenant()}).await?;
        audit::change(ar, cr, "deleted a link", "brochures", &rr.id, title_of(rr), None, None).await
    })
    .await?;
    forget(&r.token);
    done(200, "The link is deleted: its address opens nothing now")
}

// ----- the page a visitor opens -----

/// View is a link worked out for its visitors: its reply as it goes out, packed once for all of them, the images and
/// picture files they may ask for, those of the images that are pictures of its CAD designs, and what a chat shows of the address (statics.rs with_head).
struct View {
    at: Instant,
    tid: String,
    etag: String,
    raw: Bytes,
    gz: Bytes,
    images: HashSet<String>,
    files: HashSet<String>,
    cads: HashSet<String>,
    card: statics::Card,
}

/// VIEWS are the links worked out lately, by their token; WORKING the ones being worked out now, so a crowd that comes
/// at once waits for the first one's; NONE the addresses that open nothing, asked for a moment ago.
static VIEWS: LazyLock<DashMap<String, Arc<View>>> = LazyLock::new(DashMap::new);
static WORKING: LazyLock<DashMap<String, Arc<tokio::sync::Mutex<()>>>> = LazyLock::new(DashMap::new);
static NONE: LazyLock<Hot<()>> = LazyLock::new(|| Hot::new(FRESH, 20_000));
/// PICS are the rows of the photos sent lately: an image never changes under its ID, so a page of photos asks the
/// database once for each and not once for each visitor.
static PICS: LazyLock<Hot<Arc<Image>>> = LazyLock::new(|| Hot::new(Duration::from_secs(900), 40_000));

fn new_token() -> String {
    random_token().chars().take(32).collect()
}

/// real_token says an address can be a link's at all: anything else is refused without a look in the database.
fn real_token(t: &str) -> bool {
    t.len() == 32 && t.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// forget lets a changed link be worked out again for the next visitor.
fn forget(token: &str) {
    VIEWS.remove(token);
    NONE.forget(token);
}

fn gone() -> Response {
    fail(404, "This link has ended")
}

fn fresh(token: &str) -> Option<Arc<View>> {
    VIEWS.get(token).filter(|v| v.at.elapsed() < FRESH).map(|v| v.value().clone())
}

async fn view(a: &A, token: &str) -> Result<Arc<View>, Response> {
    if !real_token(token) {
        return Err(gone());
    }
    if let Some(v) = fresh(token) {
        return Ok(v);
    }
    if NONE.get(token).is_some() {
        return Err(gone());
    }
    if WORKING.len() > 5000 {
        WORKING.clear();
    }
    let turn = WORKING.entry(token.to_string()).or_default().clone();
    let _one = turn.lock().await;
    // Somebody else worked it out, or found nothing, while this one waited.
    if let Some(v) = fresh(token) {
        return Ok(v);
    }
    if NONE.get(token).is_some() {
        return Err(gone());
    }
    let round = NONE.round(token);
    // The token is looked up across companies: it is the whole right to the link.
    let found = a.db.collection("brochures").find_one_as::<Brochure>(doc! {"tok": token}, FindOpts::new()).await?.filter(|b| !b.off).map(called_now);
    let made = match &found {
        Some(b) => build(a, b).await,
        None => Err(gone()),
    };
    WORKING.remove(token);
    match made {
        Ok(v) => {
            let v = Arc::new(v);
            if VIEWS.len() > 200 {
                VIEWS.retain(|_, v| v.at.elapsed() < FRESH);
            }
            // Changed while it was worked out: this visitor gets it, and nobody after.
            if NONE.round(token) == round {
                VIEWS.insert(token.to_string(), v.clone());
            }
            Ok(v)
        }
        Err(r) => {
            VIEWS.remove(token);
            if r.status() == StatusCode::NOT_FOUND {
                NONE.put_since(token, (), round);
            }
            Err(r)
        }
    }
}

/// open_brochure: GET /api/public/brochures/:token, the link as its products and designs are now. The reply is the one kept
/// for all its visitors; a page that has it already is told so in a few bytes.
pub async fn open_brochure(a: A, c: Ctx) -> Res {
    let v = view(&a, c.param("token")).await?;
    let mut h = HeaderMap::new();
    if let Ok(tag) = HeaderValue::from_str(&format!("\"{}\"", v.etag)) {
        h.insert(header::ETAG, tag);
    }
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
    h.insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
    h.insert("x-robots-tag", HeaderValue::from_static("noindex, nofollow"));
    // A proxy on the way may have marked the tag as weak, or with the packing it used.
    let mut r = if c.header("If-None-Match").contains(&v.etag) {
        (StatusCode::NOT_MODIFIED, h).into_response()
    } else {
        h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json; charset=utf-8"));
        let body = if statics::takes(c.header("Accept-Encoding"), "gzip") {
            h.insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
            v.gz.clone()
        } else {
            v.raw.clone()
        };
        h.insert(header::CONTENT_LENGTH, HeaderValue::from(body.len()));
        (StatusCode::OK, h, Body::from(body)).into_response()
    };
    r.extensions_mut().insert(NoGzip);
    Ok(r)
}

/// brochure_photo: GET /api/public/brochures/:token/media/:id, a photo the link shows or the business's logo on it, and no
/// other image of the company: <id>.jpg, or <id>-s.jpg for the small copy. The ending says nothing of what is inside (the
/// reply's type does); it is there because the network in front of the server keeps files named so and nothing else.
pub async fn brochure_photo(a: A, c: Ctx) -> Res {
    let v = view(&a, c.param("token")).await?;
    let missing = || fail(404, "This photo is not on the link any more");
    let name = c.param("id");
    let name = name.strip_suffix(".jpg").unwrap_or(name);
    let (id, small) = match name.strip_suffix("-s") {
        Some(id) => (id, true),
        None => (name, c.query("size") == "thumb"),
    };
    let mut r = if v.images.contains(id) {
        let img = match PICS.get(id).filter(|i| i.tenant_id == v.tid) {
            Some(i) => i,
            None => {
                let found: Option<Image> = a.files.collection("images").find_one_as(doc! {"_id": id, "tid": &v.tid}, FindOpts::new()).await?;
                let i = Arc::new(found.ok_or_else(missing)?);
                PICS.put(id, i.clone());
                i
            }
        };
        // A product or a banner may carry a CAD design's picture: it goes out only while a design that has it is not private.
        if img.used_for == "cad" && !v.cads.contains(id) {
            let shelf = shelf_of(&a.old, &v.tid).await.map_err(E::from)?;
            let mut on = shelf.carrying(id).peekable();
            if on.peek().is_some() && on.all(|x| shelf.closed(x)) {
                return Err(missing());
            }
        }
        let (path, kind) = if small && !img.thumb.is_empty() { (&img.thumb, &img.thumb_type) } else { (&img.path, &img.mime) };
        match serve_upload(&a, &c, path, kind, Some(img.created_at), &[]).await {
            Ok(r) => r,
            // A small copy that went missing: the whole photo in its place.
            Err(_) if small => serve_upload(&a, &c, &img.path, &img.mime, Some(img.created_at), &[]).await.map_err(|_| missing())?,
            Err(_) => return Err(missing()),
        }
    } else if let Some(file) = id.strip_prefix("file-").filter(|f| v.files.contains(*f)) {
        let shelf = shelf_of(&a.old, &v.tid).await.map_err(E::from)?;
        let it = brochure_design(&shelf, file).ok_or_else(missing)?;
        send_picture(&a.old, &c.headers, it, small).await
    } else {
        return Err(missing());
    };
    if r.status().as_u16() < 400 {
        r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static(PHOTO_KEPT));
    }
    r.headers_mut().insert("x-robots-tag", HeaderValue::from_static("noindex, nofollow"));
    Ok(r)
}

/// link_page: GET /catalog/:token, the app's page with the link's own name, words and picture in its head, which is all that
/// WhatsApp and the like read of an address they show. The page itself asks for the rest. Whatever goes wrong here, the
/// plain page goes out, which says it to the visitor in its own words.
pub async fn link_page(a: A, c: Ctx) -> Res {
    let token = c.param("token").to_string();
    if !c.master && real_token(&token) && a.statics.is_some() {
        if let Ok(_place) = guard::visit(&a, &c, "links", VISITS, 60).await {
            if let Ok(Ok(v)) = tokio::time::timeout(Duration::from_secs(2), view(&a, &token)).await {
                if let Some(r) = statics::with_head(&a, &c, &format!("/catalog/{token}"), &v.card) {
                    return Ok(r);
                }
            }
        }
    }
    Ok(statics::serve(a, c.method.clone(), c.path.clone(), c.headers.clone()).await)
}

/// Card is one item as the page draws it. A photo is an image's ID, or file- and a design's ID when its own file is the picture.
struct Card {
    id: String,
    title: String,
    section: String,
    notes: String,
    photos: Vec<String>,
    facts: Vec<(String, String)>,
}

impl Card {
    /// words is how much text a card holds, in bytes.
    fn words(&self) -> usize {
        let facts: usize = self.facts.iter().map(|(k, v)| k.len() + v.len()).sum();
        self.title.len() + self.section.len() + self.notes.len() + facts
    }
}

/// by_itself is the products that come onto a link without being chosen one by one, the newest first.
async fn by_itself(a: &A, tid: &str, x: &LinkAuto) -> Result<Vec<Record>, E> {
    let mut f = live_scope(tid);
    if !x.metals.is_empty() {
        f.insert("c", doc! {"$in": x.metals.clone()});
    }
    if !x.categories.is_empty() {
        let mut names: Vec<Bson> = x.categories.iter().map(|n| Bson::String(n.clone())).collect();
        if x.categories.iter().any(|n| n.is_empty()) {
            names.push(Bson::Null);
        }
        f.insert("cat", doc! {"$in": names});
    }
    let mut rows = find_records(a, "products", f, FindOpts::new().sort(doc! {"c_at": -1, "_id": 1}).limit(LOOK_THROUGH)).await?;
    rows.retain(|r| (!x.photo || !r.images.is_empty()) && (!x.stock || r.stocks.iter().any(held)));
    Ok(rows)
}

fn pack(raw: &[u8]) -> Vec<u8> {
    let mut w = flate2::write::GzEncoder::new(Vec::with_capacity(raw.len() / 4 + 64), flate2::Compression::new(6));
    let _ = w.write_all(raw);
    w.finish().unwrap_or_default()
}

async fn build(a: &A, b: &Brochure) -> Result<View, Response> {
    let tid = &b.tenant_id;
    let co = read_company(a, tid).await.map_err(|_| gone())?;
    // A business that is closing, or that AnnexOne suspended, shows nothing, as its people open nothing.
    if co.delete_at.is_some() || !access_for(a, tid).await?.suspended.is_empty() {
        return Err(gone());
    }
    let ids: Vec<String> = b.picks.iter().filter(|p| p.kind == "product").map(|p| p.id.clone()).collect();
    let mut products = records_by_id(a, tid, "products", &ids).await?;
    let mut picks = b.picks.clone();
    // One chosen by hand keeps its place and the words changed for it; the others follow.
    if let Some(x) = b.auto.as_ref().filter(|x| x.on) {
        for r in by_itself(a, tid, x).await? {
            if !products.contains_key(&r.id) {
                picks.push(BrochurePick { kind: "product".into(), id: r.id.clone(), groups: vec![String::new()], edit: None });
                products.insert(r.id.clone(), r);
            }
        }
    }
    let shelf = if picks.iter().any(|p| p.kind == "design") { Some(shelf_of(&a.old, tid).await.map_err(E::from)?) } else { None };
    // Whoever saved the link last must still be one who may give its designs: someone who left the team, or whom a design was
    // closed to since, shows it to nobody outside any more. A link saved before links kept who that was goes on as it is.
    let giver = if shelf.is_some() { maker_of(&a.old, tid, &b.giver).await } else { Ok(None) };
    let given = |s: &Shelf, id: &str| match &giver {
        Ok(None) => true,
        Ok(Some(w)) => may_give(s, w, id),
        Err(()) => false,
    };
    let m = Maker { b, co: &co, metals: metals_of(&co.settings.clone().unwrap_or_default()) };
    let mut cards: Vec<Card> = Vec::new();
    let mut cads: HashSet<String> = HashSet::new();
    let mut words = 0;
    for p in &picks {
        if cards.len() >= MAX_SHOWN || words >= MAX_WORDS {
            break;
        }
        // An ID is looked up as what the pick says it is: a design's sent as a product's would pass the check that asks who may
        // give a design (save_brochure).
        if p.kind == "design" {
            if let Some(d) = shelf.as_ref().and_then(|s| brochure_design(s, &p.id).filter(|_| given(s, &p.id))) {
                let own = d.specs.as_ref().map(|s| s.images.clone()).unwrap_or_default();
                let x = edited(m.design(d), p, &own);
                words += x.words();
                cards.push(x);
                cads.extend(own);
            }
        } else if let Some(r) = products.get(&p.id) {
            for x in m.products(r, p) {
                let x = edited(x, p, &r.images);
                words += x.words();
                cards.push(x);
                if cards.len() >= MAX_SHOWN || words >= MAX_WORDS {
                    break;
                }
            }
        }
    }
    // A page has room for all the photos of an item, one behind the other; a look that says how many shows no more.
    let most = if b.look.photos > 0 { b.look.photos as usize } else { 5 };
    let (mut images, mut files): (HashSet<String>, HashSet<String>) = Default::default();
    if !co.logo.is_empty() {
        images.insert(co.logo.clone());
    }
    for x in &mut cards {
        x.photos.truncate(most);
        for id in &x.photos {
            match id.strip_prefix("file-") {
                Some(f) => files.insert(f.to_string()),
                None => images.insert(id.clone()),
            };
        }
    }
    let l = &b.look;
    let site = b.site.clone().unwrap_or_default();
    images.extend(site_images(&site));
    let items: Vec<Value> = cards.iter().map(|x| json!({"id": x.id, "title": x.title, "section": x.section, "notes": x.notes, "photos": x.photos, "facts": x.facts})).collect();
    let mut business = json!({"name": co.name, "logo": co.logo});
    if l.contact {
        business["phone"] = json!(co.phone);
        business["email"] = json!(co.email);
        business["place"] = json!([co.city.as_str(), co.state.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", "));
    }
    let body = json!({"message": "Link", "data": {
        "title": title_of(b), "subtitle": l.subtitle, "style": l.style, "accent": l.accent, "cover": l.cover, "fill": l.fill, "by": b.by,
        "business": business, "items": items, "notice": site.notice, "banners": crate::m::json(&site.banners), "pages": crate::m::json(&site.pages),
        "contact": crate::m::json(&site.contact),
    }});
    // What a chat shows of the address: the first picture of the page is the one people know it by.
    let first = site.banners.iter().map(|x| x.image.as_str()).chain(cards.iter().flat_map(|x| x.photos.iter().map(String::as_str))).chain([co.logo.as_str()]).find(|i| !i.is_empty()).unwrap_or("");
    let card = statics::Card {
        title: if title_of(b) == co.name { co.name.clone() } else { format!("{} · {}", title_of(b), co.name) },
        about: if l.subtitle.is_empty() { format!("{} {} by {}", cards.len(), if cards.len() == 1 { "design" } else { "designs" }, co.name) } else { l.subtitle.clone() },
        image: if first.is_empty() { String::new() } else { format!("/api/public/brochures/{}/media/{first}-s.jpg", b.token) },
    };
    let raw = serde_json::to_vec(&body).map_err(|_| fail(500, "The page could not be made; try again in a moment"))?;
    let etag = sha256_hex(&String::from_utf8_lossy(&raw)).chars().take(24).collect();
    Ok(View { at: Instant::now(), tid: tid.clone(), etag, gz: Bytes::from(pack(&raw)), raw: Bytes::from(raw), images, files, cads, card })
}

/// edited puts the changes made for the brochure over what the record says. Photos chosen but deleted since are passed over.
fn edited(mut x: Card, p: &BrochurePick, own: &[String]) -> Card {
    let Some(e) = &p.edit else { return x };
    if !e.title.is_empty() {
        x.title = e.title.clone();
    }
    if let Some(n) = &e.notes {
        x.notes = n.clone();
    }
    if let Some(photos) = &e.photos {
        let chosen: Vec<String> = photos.iter().filter(|i| own.contains(i)).take(5).cloned().collect();
        if photos.is_empty() || !chosen.is_empty() {
            x.photos = chosen;
        }
    }
    x.facts = x
        .facts
        .into_iter()
        .filter_map(|(label, was)| match e.facts.get(&label) {
            None => Some((label, was)),
            Some(say) if say.is_empty() => None,
            Some(say) => Some((label, say.clone())),
        })
        .chain(e.more.iter().cloned())
        .collect();
    x
}

/// Maker says a record's details as the app does.
struct Maker<'a> {
    b: &'a Brochure,
    co: &'a Company,
    metals: Vec<MetalSetting>,
}

/// held is stock there is to sell.
fn held(s: &Stock) -> bool {
    !s.unfinished && (s.weight_mg > 0 || s.pieces > 0)
}

fn span(lo: i64, hi: i64) -> String {
    format!("{} – {}", touch_label(lo), touch_label(hi))
}

/// indian groups a whole number's digits as India writes them: 1,23,456.
fn indian(digits: &str) -> String {
    if digits.len() <= 3 {
        return digits.to_string();
    }
    let (head, tail) = digits.split_at(digits.len() - 3);
    let mut out = String::new();
    for (i, ch) in head.chars().enumerate() {
        if i > 0 && (head.len() - i) % 2 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    format!("{out},{tail}")
}

/// weight is a weight in its metal's unit and decimals: "1,234.500 g".
fn weight(m: &MetalSetting, mg: i64) -> String {
    let (per, unit) = if m.unit == "kg" { (1_000_000.0, "kg") } else { (1000.0, "g") };
    let text = format!("{:.*}", m.decimals.clamp(0, 6) as usize, mg.max(0) as f64 / per);
    match text.split_once('.') {
        Some((whole, rest)) => format!("{}.{rest} {unit}", indian(whole)),
        None => format!("{} {unit}", indian(&text)),
    }
}

/// range_text is a weight range as the app writes it (types.ts weightRangeText), an open end as "and above".
fn range_text(m: &MetalSetting, w: &WeightRange, by_size: bool) -> String {
    let bounds = if w.min_mg > 0 && w.max_mg == w.min_mg {
        weight(m, w.min_mg)
    } else if w.max_mg > 0 {
        format!("{} – {}", weight(m, w.min_mg), weight(m, w.max_mg))
    } else {
        format!("{} and above", weight(m, w.min_mg))
    };
    let head = if w.name.is_empty() { bounds } else { format!("{} ({bounds})", w.name) };
    match (by_size, w.size.is_empty(), w.sizes.is_empty()) {
        (true, false, _) => format!("{} · {head}", w.size),
        (false, _, false) => format!("{head} · {}", w.sizes.join(", ")),
        _ => head,
    }
}

impl Maker<'_> {
    fn metal(&self, name: &str) -> MetalSetting {
        self.metals.iter().find(|m| m.name == name).cloned().unwrap_or_else(|| MetalSetting { unit: "g".into(), decimals: 3, ..Default::default() })
    }

    /// facts keeps the details that are ticked and have something to say. The category is the heading when items stand
    /// under theirs, so a card does not say it again.
    fn facts(&self, rows: Vec<(&str, &str, String)>) -> Vec<(String, String)> {
        rows.into_iter().filter(|(key, _, v)| !v.is_empty() && self.shows(key) && (*key != "category" || self.b.by != "category")).map(|(_, label, v)| (label.to_string(), v)).collect()
    }

    fn shows(&self, key: &str) -> bool {
        self.b.show.iter().any(|s| s == key)
    }

    fn stocks_in<'s>(&self, r: &'s Record, groups: &[&RangeGroup]) -> Vec<&'s Stock> {
        let fits = |g: &RangeGroup, t: i64| group_range(&self.co.range_groups, g).is_none_or(|(lo, hi)| t >= lo && t <= hi);
        r.stocks.iter().filter(|s| held(s) && (groups.is_empty() || groups.iter().any(|g| fits(g, s.touch_bps)))).collect()
    }

    /// products is a product's cards: one, or grouped by range one under each group it came from (or, added another way,
    /// each it holds stock in), with that range's touches.
    fn products(&self, r: &Record, p: &BrochurePick) -> Vec<Card> {
        let all = &self.co.range_groups;
        let from: Vec<&RangeGroup> = if p.groups.iter().any(|g| g.is_empty()) { Vec::new() } else { all.iter().filter(|g| p.groups.contains(&g.id)).collect() };
        if self.b.by != "range" {
            let section = match self.b.by.as_str() {
                "category" if r.category.trim().is_empty() => OTHERS.to_string(),
                "category" => r.category.trim().to_string(),
                _ => String::new(),
            };
            return vec![self.product(r, &from, section)];
        }
        let mut at = from;
        if at.is_empty() {
            let mut mine: Vec<&RangeGroup> = all.iter().filter(|g| g.metal == r.metal && g.product_ids.contains(&r.id)).collect();
            mine.sort_by(|x, y| (x.max_touch_bps > 0, x.min_touch_bps, x.max_touch_bps, &x.name).cmp(&(y.max_touch_bps > 0, y.min_touch_bps, y.max_touch_bps, &y.name)));
            at = mine.iter().copied().filter(|g| !self.stocks_in(r, &[*g]).is_empty()).collect();
            if at.is_empty() {
                at = mine.into_iter().take(1).collect();
            }
        }
        if at.is_empty() {
            return vec![self.product(r, &[], OTHERS.to_string())];
        }
        at.iter()
            .map(|g| {
                let path = group_path_of(all, g);
                let section = match group_range(all, g) {
                    Some((lo, hi)) => format!("{path} · {}", span(lo, hi)),
                    None => path,
                };
                self.product(r, &[*g], section)
            })
            .collect()
    }

    fn product(&self, r: &Record, groups: &[&RangeGroup], section: String) -> Card {
        let m = self.metal(r.metal.as_str());
        let stocks = self.stocks_in(r, groups);
        let touches: Vec<i64> = stocks.iter().map(|s| s.touch_bps).filter(|t| *t > 0).collect::<BTreeSet<_>>().into_iter().collect();
        // Many touches are said as their span; none in stock, as the group's range.
        let touch = match (touches.first(), touches.last(), groups) {
            (Some(lo), Some(hi), _) if touches.len() > 6 => span(*lo, *hi),
            (Some(_), ..) => touches.iter().map(|t| touch_label(*t)).collect::<Vec<_>>().join(", "),
            (_, _, [g]) => group_range(&self.co.range_groups, g).map_or_else(|| r.purity.clone(), |(lo, hi)| span(lo, hi)),
            _ => r.purity.clone(),
        };
        let by_size = r.range_type == "size_to_weights";
        let (mg, pcs) = stocks.iter().fold((0, 0), |(w, p), s| (w + s.weight_mg, p + s.pieces));
        let stock = match (stocks.is_empty(), pcs, mg) {
            (true, ..) => String::new(),
            (_, 0, _) => weight(&m, mg),
            (_, _, 0) => format!("{} pcs", indian(&pcs.to_string())),
            _ => format!("{} · {} pcs", weight(&m, mg), indian(&pcs.to_string())),
        };
        let per = if m.kind == "imitation" && m.qty == "pcs" { "pc" } else { "g" };
        Card {
            id: format!("{}/{}", r.id, groups.iter().map(|g| g.id.as_str()).collect::<Vec<_>>().join("+")),
            title: r.name.clone(),
            section,
            notes: if self.shows("notes") { r.notes.clone() } else { String::new() },
            photos: r.images.iter().take(5).cloned().collect(),
            facts: self.facts(vec![
                ("code", "Code", r.code.clone()),
                ("category", "Category", r.category.clone()),
                ("touch", "Purity", touch),
                ("ranges", if by_size { "Sizes" } else { "Weight" }, r.weight_ranges.iter().map(|w| range_text(&m, w, by_size)).collect::<Vec<_>>().join("\n")),
                ("stock", "In stock", stock),
                ("rate", "Rate", if r.sale_rate_paise != 0 { format!("{} / {per}", money(r.sale_rate_paise)) } else { String::new() }),
                ("wastage", "Wastage", if r.sale_wastage_bps != 0 { touch_label(r.sale_wastage_bps) } else { String::new() }),
                ("hsn", "HSN", r.hsn.clone()),
            ]),
        }
    }

    fn design(&self, d: &StorageItem) -> Card {
        let s = d.specs.clone().unwrap_or_default();
        let m = self.metal(self.co.settings.as_ref().map(|x| x.metal.as_str()).unwrap_or(""));
        let size = [("X", s.x_um), ("Y", s.y_um), ("Z", s.z_um)].iter().filter(|(_, v)| *v != 0).map(|(k, v)| format!("{k} {}", plain_float(*v as f64 / 1000.0))).collect::<Vec<_>>().join(" × ");
        let (pcs, carat) = s.stones.iter().fold((0, 0), |(p, c), x| (p + x.pieces, c + x.carat_milli));
        let stones = match (pcs, carat) {
            (0, _) => String::new(),
            (_, 0) => format!("{pcs} {}", if pcs == 1 { "stone" } else { "stones" }),
            _ => format!("{pcs} {} · {} ct", if pcs == 1 { "stone" } else { "stones" }, plain_float(carat as f64 / 1000.0)),
        };
        let title = match d.name.rsplit_once('.') {
            Some((name, ext)) if !name.is_empty() && (2..=5).contains(&ext.len()) && ext.bytes().all(|b| b.is_ascii_alphanumeric()) => name,
            _ => &d.name,
        };
        let photos = if !s.images.is_empty() {
            s.images.iter().take(5).cloned().collect()
        } else if is_picture(d) {
            vec![format!("file-{}", d.id)]
        } else {
            // The PDF Maker draws a picture of an STL or OBJ file in the browser; the link has it once it is kept with the design.
            Vec::new()
        };
        Card {
            id: d.id.clone(),
            title: title.to_string(),
            section: match self.b.by.as_str() {
                "category" if !s.category.trim().is_empty() => s.category.trim().to_string(),
                "category" | "range" => CAD.to_string(),
                _ => String::new(),
            },
            notes: if self.shows("notes") { s.notes.clone() } else { String::new() },
            photos,
            facts: self.facts(vec![
                ("code", "Code", s.code.clone()),
                ("category", "Category", s.category.clone()),
                ("weight", "Weight", if s.weight_mg != 0 { weight(&m, s.weight_mg) } else { String::new() }),
                ("size", "Size", if size.is_empty() { size } else { format!("{size} mm") }),
                ("stones", "Stones", stones),
            ]),
        }
    }
}
