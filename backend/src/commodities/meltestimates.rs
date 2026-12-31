//! Purity estimates (Melting → Purity estimator): pieces with their name, weight and purity, and the purity they would
//! melt to, kept under a name. An estimate may name the product it is for, whose page then shows it. It is a sum kept to
//! be looked at again and no more: it takes nothing from stock and is no melting batch.

use bson::{doc, Document};
use serde::Deserialize;
use serde_json::{json, Value};

use super::metals::{is_imitation, known_metal, settings_for, MAX_WEIGHT};
use crate::auth::can_read;
use crate::db::FindOpts;
use crate::general::store::{mine, records_by_id, search_words, BAD_CURSOR};
use crate::general::util::{new_id, now, short_text};
use crate::general::web::{biz, done, fail, ok, reply, Ctx, Res, E};
use crate::general::{audit, A};
use crate::m::{to_doc, Time};
use crate::mdl::Metal;
use crate::model;
use crate::ops::half_away;

/// The estimates a page of the list brings, the most a company keeps, and the most pieces in one, which is what a
/// melting batch has room for too.
const PAGE: i64 = 15;
const MAX_ESTIMATES: i64 = 5000;
const MAX_PIECES: usize = 100;

model! {
    /// EstimatePiece is one thing that would go into the melt. A purity of 0 is alloy.
    pub struct EstimatePiece {
        name: String => "name" o, "name";
        weight_mg: i64 => "wt" o, "weightMg";
        touch_bps: i64 => "touch" o, "touchBps";
    }
}

model! {
    /// MeltEstimate is one estimate. The weight, the fine and the purity of all its pieces are worked out here as it is
    /// saved. product_name and product_code are filled in for the page, for who may read products.
    pub struct MeltEstimate {
        id: String => "_id" o, "id";
        tenant_id: String => "tid" o, "-";
        metal: Metal => "c" o, "metal";
        name: String => "name" o, "name";
        product_id: String => "pro_id" o, "productId" o;
        product_name: String => "-", "productName" o;
        product_code: String => "-", "productCode" o;
        pieces: Vec<EstimatePiece> => "inputs" o, "pieces";
        weight_mg: i64 => "wt" o, "weightMg";
        fine_mg: i64 => "fine" o, "fineMg";
        touch_bps: i64 => "touch" o, "touchBps";
        created_by: String => "c_by" o, "-";
        created_at: Time => "c_at" o, "createdAt";
        updated_at: Time => "u_at" o, "updatedAt";
    }
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct PieceIn {
    name: String,
    weight_mg: i64,
    touch_bps: i64,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct EstimateIn {
    metal: String,
    name: String,
    product_id: String,
    pieces: Vec<PieceIn>,
}

/// named fills in the products the estimates are for. One who may not read products gets neither the name nor the link,
/// and a product that was deleted has no name any more.
async fn named(a: &A, c: &Ctx, rows: &mut [MeltEstimate]) -> Result<(), E> {
    if !can_read(&c.actor().role, "products") {
        rows.iter_mut().for_each(|r| r.product_id.clear());
        return Ok(());
    }
    let ids: Vec<String> = rows.iter().map(|r| r.product_id.clone()).filter(|id| !id.is_empty()).collect();
    let held = records_by_id(a, c.tenant(), "products", &ids).await?;
    for r in rows {
        if let Some(p) = held.get(&r.product_id) {
            (r.product_name, r.product_code) = (p.name.clone(), p.code.clone());
        }
    }
    Ok(())
}

/// list_estimates: GET /api/melting/estimates?metal=&q=&after= lists a metal's estimates, the last made first, 15 at a
/// time: next is where the following ones start, empty at the end, and the first page says how many there are. q finds them
/// by name or by a piece's name. With ?product= they are those of one product, of any metal.
pub async fn list_estimates(a: A, c: Ctx) -> Res {
    let mut filter = doc! {"tid": c.tenant()};
    let product = c.query("product");
    if !product.is_empty() {
        if !can_read(&c.actor().role, "products") {
            return Err(fail(403, "Your role does not open products"));
        }
        filter.insert("pro_id", product);
    } else {
        filter.insert("c", Metal::from(c.query("metal")).bson());
    }
    let words: Vec<Document> = search_words(&short_text(c.query("q"), 100))
        .iter()
        .map(|w| {
            let has = doc! {"$regex": regex::escape(w), "$options": "i"};
            doc! {"$or": [{"name": has.clone()}, {"inputs.name": has}]}
        })
        .collect();
    if !words.is_empty() {
        filter.insert("$and", words);
    }
    let col = a.db.collection("melt_estimates");
    let after = c.query("after");
    let mut page = filter.clone();
    if !after.is_empty() {
        let (at, id) = after.split_once('.').filter(|(_, id)| (1..=64).contains(&id.len())).ok_or_else(|| biz(BAD_CURSOR))?;
        let at = Time::from_ms(at.parse().map_err(|_| biz(BAD_CURSOR))?).bson();
        // The time stands outside the choice too, so the index is entered at it.
        page.insert("c_at", doc! {"$lte": at});
        page.insert("$or", vec![doc! {"c_at": {"$lt": at}}, doc! {"c_at": at, "_id": {"$lt": id}}]);
    }
    // One more than is shown says whether there are others after them.
    let opts = FindOpts::new().sort(doc! {"c_at": -1, "_id": -1}).limit(PAGE + 1);
    let (rows, total) = tokio::try_join!(col.find_as::<MeltEstimate>(page, opts), async {
        if after.is_empty() { col.count(filter).await.map(Some) } else { Ok(None) }
    })?;
    let mut rows = rows;
    let more = rows.len() as i64 > PAGE;
    rows.truncate(PAGE as usize);
    named(&a, &c, &mut rows).await?;
    let next = rows.last().filter(|_| more).map(|r| format!("{}.{}", r.created_at.ms(), r.id)).unwrap_or_default();
    let mut out = json!({"message": format!("{} purity estimates", rows.len()), "data": rows, "next": next});
    if let Some(n) = total {
        out["total"] = Value::from(n);
    }
    reply(200, &out)
}

async fn find(a: &A, c: &Ctx) -> Result<MeltEstimate, E> {
    a.db.collection("melt_estimates").find_one_as::<MeltEstimate>(mine(c), FindOpts::new()).await?.ok_or_else(|| E::Http(404, "This estimate was deleted".into()))
}

/// open_estimate: GET /api/melting/estimates/:id, one estimate, as a product's page links to it.
pub async fn open_estimate(a: A, c: Ctx) -> Res {
    let mut r = [find(&a, &c).await?];
    named(&a, &c, &mut r).await?;
    ok(200, &r[0].name, &r[0])
}

/// clean_pieces is the pieces as they are kept, with the weight, the fine and the purity of them all. It is the sum a
/// melting batch does for its mix (compute_calc), so both say the same purity of the same pieces.
fn clean_pieces(typed: Vec<PieceIn>) -> Result<(Vec<EstimatePiece>, i64, i64, i64), E> {
    if typed.is_empty() {
        return Err(biz("Add at least one piece with its weight and purity"));
    }
    if typed.len() > MAX_PIECES {
        return Err(biz(format!("An estimate has up to {MAX_PIECES} pieces")));
    }
    let (mut weight, mut fine) = (0i64, 0i64);
    let mut pieces = Vec::with_capacity(typed.len());
    for p in typed {
        if !(1..=MAX_WEIGHT).contains(&p.weight_mg) || !(0..=10_000).contains(&p.touch_bps) {
            return Err(biz("Each piece needs a weight above zero and a purity of 0–100%"));
        }
        weight += p.weight_mg;
        fine += half_away(p.weight_mg * p.touch_bps, 10_000);
        pieces.push(EstimatePiece { name: short_text(&p.name, 100), weight_mg: p.weight_mg, touch_bps: p.touch_bps });
    }
    Ok((pieces, weight, fine, half_away(fine * 10_000, weight)))
}

/// save_estimate: POST /api/melting/estimates {metal, name, productId, pieces: [{name, weightMg, touchBps}]} keeps an
/// estimate, PATCH /api/melting/estimates/:id changes one, which stays of its metal.
pub async fn save_estimate(a: A, c: Ctx) -> Res {
    let i: EstimateIn = c.bind("Send the estimate as JSON")?;
    let name = short_text(&i.name, 121);
    if !(1..=120).contains(&name.chars().count()) {
        return Err(biz("Enter a name for the estimate, in up to 120 characters").into());
    }
    let (pieces, weight_mg, fine_mg, touch_bps) = clean_pieces(i.pieces)?;
    let tid = c.tenant();
    // Two people adding at once must not pass the limit together.
    let _lock = a.lock_tenant(tid).await;
    let col = a.db.collection("melt_estimates");
    let before = if c.param("id").is_empty() { None } else { Some(find(&a, &c).await?) };
    let metal = match &before {
        Some(b) => b.metal.clone(),
        None => {
            let s = settings_for(&a, tid).await?;
            if !known_metal(&s, &i.metal) || is_imitation(&s, &i.metal) {
                return Err(biz("Choose a metal that has a purity").into());
            }
            if col.count(doc! {"tid": tid}).await? >= MAX_ESTIMATES {
                return Err(fail(409, format!("A company keeps up to {MAX_ESTIMATES} purity estimates; delete some first")));
            }
            Metal::from(i.metal.as_str())
        }
    };
    let was = before.as_ref().map(|b| b.product_id.clone()).unwrap_or_default();
    // Who may not read products is not told which one it is for, so their saving leaves it as it is. One deleted since may stay.
    let product_id = if can_read(&c.actor().role, "products") { i.product_id.trim().to_string() } else { was.clone() };
    if !product_id.is_empty() && product_id != was && !records_by_id(&a, tid, "products", std::slice::from_ref(&product_id)).await?.contains_key(&product_id) {
        return Err(biz("That product was deleted; choose another, or take it off the estimate").into());
    }
    let t = now();
    let r = MeltEstimate {
        id: before.as_ref().map(|b| b.id.clone()).unwrap_or_else(new_id),
        tenant_id: tid.to_string(),
        metal,
        name,
        product_id,
        pieces,
        weight_mg,
        fine_mg,
        touch_bps,
        created_by: before.as_ref().map(|b| b.created_by.clone()).unwrap_or_else(|| c.actor().id.clone()),
        created_at: before.as_ref().map(|b| b.created_at).unwrap_or(t),
        updated_at: t,
        ..Default::default()
    };
    let action = if before.is_some() { "updated purity estimate" } else { "created purity estimate" };
    let (ar, cr, rr, br) = (&a, &c, &r, &before);
    audit::tx(&a, || async move {
        ar.db.collection("melt_estimates").replace_one(doc! {"_id": &rr.id, "tid": cr.tenant()}, to_doc(rr), br.is_none()).await?;
        audit::change(ar, cr, action, "melting", &rr.id, &rr.name, br.as_ref().map(audit::snap).as_ref(), Some(&audit::snap(rr))).await
    })
    .await?;
    let mut out = [r];
    named(&a, &c, &mut out).await?;
    ok(if before.is_some() { 200 } else { 201 }, &format!("{} saved", out[0].name), &out[0])
}

/// delete_estimate: DELETE /api/melting/estimates/:id. The activity log keeps a copy.
pub async fn delete_estimate(a: A, c: Ctx) -> Res {
    let r = find(&a, &c).await?;
    let (ar, cr, rr) = (&a, &c, &r);
    audit::tx(&a, || async move {
        ar.db.collection("melt_estimates").delete_one(mine(cr)).await?;
        audit::change(ar, cr, "deleted purity estimate", "melting", &rr.id, &rr.name, Some(&audit::snap(rr)), None).await
    })
    .await?;
    done(200, &format!("{} deleted", r.name))
}
