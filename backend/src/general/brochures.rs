//! The PDF Maker's links: a brochure as a page that anyone with its address opens (/catalog/<token>). The link keeps what
//! the brochure is made of (which products and CAD designs, how it looks, which details show, the words changed for it),
//! never the details themselves: they are worked out from the records each time the page asks, so a new photo, rate or
//! stock shows by itself, and what is deleted leaves the page.
//!
//! What goes out is the finished card, line by line, exactly as the PDF says it (PdfMaker.svelte productCard, designCard
//! and edited, which this mirrors), and never the record behind it: a detail that is not ticked, or was hidden or written
//! over for the brochure, does not leave the server.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use axum::response::Response;
use bson::doc;
use dashmap::DashMap;
use serde_json::{json, Value};

use super::desktopdata::money;
use super::files::send_image;
use super::plans::access_for;
use super::shelf::{shelf_of, StorageItem, Who};
use super::storage::{brochure_design, is_picture, may_give, send_picture};
use super::store::{read_company, records_by_id};
use super::util::{new_id, now, random_token, short_text};
use super::web::{biz, done, fail, ok, Ctx, Res, E};
use super::{audit, A};
use crate::commodities::metals::{group_path_of, group_range, metals_of, plain_float, touch_label};
use crate::commodities::models::{MetalSetting, RangeGroup, Stock, WeightRange};
use crate::db::FindOpts;
use crate::m::{to_doc, Time, Zero};
use crate::mdl::{Company, Image, Record};
use crate::model;

/// The most a brochure holds, as the PDF Maker's own limit, and the most links a company keeps.
const MAX_PICKS: usize = 500;
const MAX_LINKS: i64 = 50;
/// How long a brochure worked out for one visitor serves the next ones: a page of photos asks once for each of them. A link
/// taken away on another server is gone here within it too.
const FRESH: Duration = Duration::from_secs(15);

/// LINES are the details a card can show, by the names the PDF Maker ticks them with.
const LINES: [&str; 12] = ["code", "category", "touch", "ranges", "stock", "rate", "wastage", "hsn", "weight", "size", "stones", "notes"];
/// LABELS are what the cards call them; a change made for the brochure goes by them.
const LABELS: [&str; 11] = ["Code", "Category", "Touch", "Sizes", "Weight", "In stock", "Rate", "Wastage", "HSN", "Size", "Stones"];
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
    /// Brochure is one link. by is what its items stand under: "", category or range; show the details ticked.
    pub struct Brochure {
        id: String => "_id" o, "id";
        tenant_id: String => "tid" o, "-";
        token: String => "tok" o, "token";
        picks: Vec<BrochurePick> => "picks", "picks";
        look: BrochureLook => "look" o, "look";
        show: Vec<String> => "show" o, "show";
        by: String => "by" o, "by";
        made_by: String => "made_by" o, "madeBy";
        created_at: Time => "c_at" o, "createdAt";
        updated_at: Time => "u_at" o, "updatedAt";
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

/// clean takes what a brochure is made of from what was sent, each item once, and leaves out anything the page knows nothing of.
fn clean(i: Brochure) -> Result<Brochure, E> {
    let mut seen: HashSet<String> = HashSet::new();
    let picks: Vec<BrochurePick> = i
        .picks
        .into_iter()
        .filter(|p| (p.kind == "product" || p.kind == "design") && valid_ref(&p.id) && seen.insert(p.id.clone()))
        .map(|p| BrochurePick { groups: p.groups.into_iter().filter(|g| g.is_empty() || valid_ref(g)).take(100).collect(), edit: p.edit.and_then(clean_edit), kind: p.kind, id: p.id })
        .collect();
    if picks.is_empty() {
        return Err(biz("Add products or designs to the brochure first"));
    }
    if picks.len() > MAX_PICKS {
        return Err(biz(format!("A brochure holds up to {MAX_PICKS}")));
    }
    let l = i.look;
    Ok(Brochure {
        picks,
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
    a.db.collection("brochures").find_one_as::<Brochure>(doc! {"_id": c.param("id"), "tid": c.tenant()}, FindOpts::new()).await?.ok_or_else(|| E::Http(404, "This link was deleted".into()))
}

fn title_of(b: &Brochure) -> &str {
    if b.look.title.is_empty() { "Product brochure" } else { &b.look.title }
}

/// list_brochures: GET /api/brochures, the company's links, the newest first.
pub async fn list_brochures(a: A, c: Ctx) -> Res {
    let rows: Vec<Brochure> = a.db.collection("brochures").find_as(doc! {"tid": c.tenant()}, FindOpts::new().sort(doc! {"c_at": -1}).limit(MAX_LINKS)).await?;
    ok(200, &format!("{} links", rows.len()), &rows)
}

/// save_brochure: POST /api/brochures {picks, look, show, by} makes a link, PATCH /api/brochures/:id changes what one shows
/// (its address stays). The PDF Maker saves the link it has open by itself as the brochure changes, so the activity log
/// notes such a change once in ten minutes and not with every tick.
pub async fn save_brochure(a: A, c: Ctx) -> Res {
    let input: Brochure = c.bind("Send the brochure as JSON")?;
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
    let t = now();
    r.id = before.as_ref().map(|b| b.id.clone()).unwrap_or_else(new_id);
    r.tenant_id = c.tenant().to_string();
    r.token = before.as_ref().map(|b| b.token.clone()).unwrap_or_else(|| random_token().chars().take(32).collect());
    r.made_by = before.as_ref().map(|b| b.made_by.clone()).unwrap_or_else(|| c.actor().name.clone());
    r.created_at = before.as_ref().map(|b| b.created_at).unwrap_or(t);
    r.updated_at = t;
    let noted = before.as_ref().is_none_or(|b| t.ms() - b.updated_at.ms() > 600_000);
    let (ar, cr, rr, fresh) = (&a, &c, &r, before.is_none());
    audit::tx(&a, || async move {
        ar.db.collection("brochures").replace_one(doc! {"_id": &rr.id, "tid": cr.tenant()}, to_doc(rr), fresh).await?;
        if noted {
            let detail = format!("{} · {} items", title_of(rr), rr.picks.len());
            audit::change(ar, cr, if fresh { "made a brochure link" } else { "updated a brochure link" }, "brochures", &rr.id, &detail, None, None).await?;
        }
        Ok::<_, crate::db::DbError>(())
    })
    .await?;
    VIEWS.remove(&r.token);
    ok(if fresh { 201 } else { 200 }, if fresh { "The link is ready" } else { "The link shows the brochure as it is now" }, &r)
}

/// delete_brochure: DELETE /api/brochures/:id. Its address opens nothing from then on.
pub async fn delete_brochure(a: A, c: Ctx) -> Res {
    let r = find(&a, &c).await?;
    let (ar, cr, rr) = (&a, &c, &r);
    audit::tx(&a, || async move {
        ar.db.collection("brochures").delete_one(doc! {"_id": &rr.id, "tid": cr.tenant()}).await?;
        audit::change(ar, cr, "deleted a brochure link", "brochures", &rr.id, title_of(rr), None, None).await
    })
    .await?;
    VIEWS.remove(&r.token);
    done(200, "The link is deleted: its address opens nothing now")
}

// ----- the page a visitor opens -----

/// View is a brochure worked out for its visitors, with the images and picture files they may ask for.
struct View {
    at: Instant,
    tid: String,
    body: Value,
    images: HashSet<String>,
    files: HashSet<String>,
}

static VIEWS: LazyLock<DashMap<String, Arc<View>>> = LazyLock::new(DashMap::new);

fn gone() -> Response {
    fail(404, "This link has ended")
}

async fn view(a: &A, token: &str) -> Result<Arc<View>, Response> {
    let token = token.trim();
    if !(16..=100).contains(&token.len()) {
        return Err(gone());
    }
    let kept = VIEWS.get(token).filter(|v| v.at.elapsed() < FRESH).map(|v| v.value().clone());
    if let Some(v) = kept {
        return Ok(v);
    }
    // The token is looked up across companies: it is the whole right to the brochure.
    let Some(b) = a.db.collection("brochures").find_one_as::<Brochure>(doc! {"tok": token}, FindOpts::new()).await? else {
        VIEWS.remove(token);
        return Err(gone());
    };
    let v = Arc::new(build(a, &b).await?);
    if VIEWS.len() > 2000 {
        VIEWS.retain(|_, v| v.at.elapsed() < FRESH);
    }
    VIEWS.insert(token.to_string(), v.clone());
    Ok(v)
}

/// open_brochure: GET /api/public/brochures/:token, the brochure as its products and designs are now.
pub async fn open_brochure(a: A, c: Ctx) -> Res {
    let v = view(&a, c.param("token")).await?;
    ok(200, "Brochure", &v.body)
}

/// brochure_photo: GET /api/public/brochures/:token/media/:id (?size=thumb for the small copy), a photo the brochure shows, or
/// the business's logo on it, and no other image of the company.
pub async fn brochure_photo(a: A, c: Ctx) -> Res {
    let v = view(&a, c.param("token")).await?;
    let id = c.param("id");
    if v.images.contains(id) {
        let img: Option<Image> = a.files.collection("images").find_one_as(doc! {"_id": id, "tid": &v.tid}, FindOpts::new()).await?;
        if let Some(img) = img {
            return send_image(&a, &c, &img).await;
        }
    } else if let Some(file) = id.strip_prefix("file-").filter(|f| v.files.contains(*f)) {
        let shelf = shelf_of(&a.old, &v.tid).await.map_err(E::from)?;
        if let Some(it) = brochure_design(&shelf, file) {
            return Ok(send_picture(&a.old, &c.headers, it, c.query("size") == "thumb").await);
        }
    }
    Err(fail(404, "This photo is not in the brochure any more"))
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

async fn build(a: &A, b: &Brochure) -> Result<View, Response> {
    let tid = &b.tenant_id;
    let co = read_company(a, tid).await.map_err(|_| gone())?;
    // A business that is closing, or that AnnexOne suspended, shows nothing, as its people open nothing.
    if co.delete_at.is_some() || !access_for(a, tid).await?.suspended.is_empty() {
        return Err(gone());
    }
    let ids: Vec<String> = b.picks.iter().filter(|p| p.kind == "product").map(|p| p.id.clone()).collect();
    let products = records_by_id(a, tid, "products", &ids).await?;
    let shelf = if b.picks.iter().any(|p| p.kind == "design") { Some(shelf_of(&a.old, tid).await.map_err(E::from)?) } else { None };
    let m = Maker { b, co: &co, metals: metals_of(&co.settings.clone().unwrap_or_default()) };
    let mut cards: Vec<Card> = Vec::new();
    for p in &b.picks {
        if let Some(r) = products.get(&p.id) {
            cards.extend(m.products(r, p).into_iter().map(|x| edited(x, p, &r.images)));
        } else if let Some(d) = shelf.as_ref().and_then(|s| brochure_design(s, &p.id)) {
            let own = d.specs.as_ref().map(|s| s.images.clone()).unwrap_or_default();
            cards.push(edited(m.design(d), p, &own));
        }
    }
    // As many photos of each as the PDF shows (brochure.ts photosShown).
    let most = if b.look.style == "table" { 1 } else if b.look.photos > 0 { b.look.photos as usize } else if b.look.per <= 2 { 5 } else { 1 };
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
    let items: Vec<Value> = cards.iter().map(|x| json!({"id": x.id, "title": x.title, "section": x.section, "notes": x.notes, "photos": x.photos, "facts": x.facts})).collect();
    let mut business = json!({"name": co.name, "logo": co.logo});
    if l.contact {
        business["phone"] = json!(co.phone);
        business["email"] = json!(co.email);
        business["place"] = json!([co.city.as_str(), co.state.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", "));
    }
    let body = json!({
        "title": title_of(b), "subtitle": l.subtitle, "style": l.style, "accent": l.accent, "cover": l.cover, "fill": l.fill, "by": b.by,
        "business": business, "items": items,
    });
    Ok(View { at: Instant::now(), tid: tid.clone(), body, images, files })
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
                ("touch", "Touch", touch),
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
