//! Metals: Gold, Silver and the metals a company adds (Settings → Metal and weights). Each is a book of its own: its
//! decimals, its unit, and whether it is precious (weight at a touch, fine owed) or imitation (no touch, no fine).
//! Racks count weight, pieces or both (boxes are racks sold whole). Range groups count a product's stock lines whose
//! touch is in their range.

use crate::general::web::{biz, E};
use crate::general::A;
use crate::db::DbError;
use crate::mdl::{Company, MetalSetting, RangeGroup, Record, Settings};

/// MAX_MONEY and MAX_WEIGHT bound what a record may hold: ₹10,000 crore in paise, 100 tonnes in milligrams.
pub const MAX_MONEY: i64 = 1_000_000_000_000;
pub const MAX_WEIGHT: i64 = 100_000_000_000;

/// RECORD_KINDS are every kind of record, in the order the app lists them.
pub const RECORD_KINDS: [&str; 13] = ["retail", "customers", "products", "racks", "invoices", "estimates", "payments", "orders", "expenses", "commodities", "employees", "works", "wages"];

/// METAL_KINDS belong to one metal (Gold, Silver, Brass…), so one metal's data never shows in another: each metal is a
/// book of its own, and a new one starts empty. A rack holds products of its own metal only. Customers belong to
/// every metal in their Metals list instead (party_in).
pub const METAL_KINDS: [&str; 12] = ["products", "racks", "invoices", "retail", "estimates", "orders", "payments", "commodities", "expenses", "employees", "works", "wages"];

/// LINE_KINDS are the documents with product lines; no other kind keeps lines (create drops them).
pub const LINE_KINDS: [&str; 4] = ["invoices", "retail", "estimates", "orders"];

/// settings_of is a company's settings with their defaults: Gold first, three decimals, low-stock emails on.
pub fn settings_of(c: &Company) -> Settings {
    let mut s = c.settings.clone().unwrap_or_else(|| Settings { metal: "Gold".into(), weight_decimals: 3, low_stock_mail: true, ..Default::default() });
    s.metals = metals_of(&s);
    if !known_metal(&s, s.metal.as_str()) {
        s.metal = s.metals[0].name.as_str().into();
    }
    s
}

/// settings_for reads company tid's settings.
pub async fn settings_for(a: &A, tid: &str) -> Result<Settings, DbError> {
    Ok(settings_of(&crate::general::store::read_company(a, tid).await?))
}

/// metals_of is every metal the company works in, in its order. A company that never saved its metals works in Gold
/// and Silver; once saved, the list is the company's, and Gold or Silver may be gone from it. Gold and Silver are
/// always precious; a list saved before decimals per metal takes the company's.
pub fn metals_of(s: &Settings) -> Vec<MetalSetting> {
    if s.metals.is_empty() {
        let m = |n: &str| MetalSetting { name: n.into(), kind: "precious".into(), unit: "g".into(), decimals: s.weight_decimals, ..Default::default() };
        return vec![m("Gold"), m("Silver")];
    }
    let mut out = s.metals.clone();
    for x in &mut out {
        if x.name == "Gold" || x.name == "Silver" {
            x.kind = "precious".into();
        }
    }
    out
}

fn step_of(x: &MetalSetting, kg: bool) -> i64 {
    let mut step: i64 = if kg && x.unit == "kg" { 1_000_000 } else { 1000 };
    for _ in 0..x.decimals.clamp(0, 3) {
        step /= 10;
    }
    step
}

/// fine_step is the smallest fine a metal's bills, payments and balances keep, in milligrams: one of the last decimal
/// Settings shows its weights to (3 decimals of a gram: 1 mg; 0 decimals of a gram: 1 g; 0 decimals of a kg: 1 kg).
/// Weights as weighed (gross, bags, net, stock) stay to the milligram; only fine, which is owed, is rounded.
pub fn fine_step(s: &Settings, m: &str) -> i64 {
    metals_of(s).iter().find(|x| x.name == m).map(|x| step_of(x, true)).unwrap_or(1)
}

/// gram_step is the smallest gram weight shown for metal m at its Settings decimals (3 decimals: 1 mg; 2 decimals:
/// 10 mg). Used where weights and rates stay in grams (retail, With Tax lines, and works), whether or not heavy bills
/// use kg.
pub fn gram_step(s: &Settings, m: &str) -> i64 {
    metals_of(s).iter().find(|x| x.name == m).map(|x| step_of(x, false)).unwrap_or(1)
}

/// half_away divides, rounding half away from zero, so a minus row rounds as its plus row does.
pub fn half_away(n: i64, d: i64) -> i64 {
    if n < 0 {
        -((-n + d / 2) / d)
    } else {
        (n + d / 2) / d
    }
}

/// round_fine rounds a fine to its metal's step (fine_step), half away from zero.
pub fn round_fine(mg: i64, step: i64) -> i64 {
    if step <= 1 {
        mg
    } else {
        half_away(mg, step) * step
    }
}

pub fn known_metal(s: &Settings, m: &str) -> bool {
    metals_of(s).iter().any(|x| x.name == m)
}

/// is_imitation says a metal has no touch (Brass): its bills, stock and balances carry no fine.
pub fn is_imitation(s: &Settings, m: &str) -> bool {
    metals_of(s).iter().any(|x| x.name == m && x.kind == "imitation")
}

/// valid_metal_name: 2–30 letters, digits, spaces or hyphens, starting with a letter.
pub fn valid_metal_name(name: &str) -> bool {
    let b = name.as_bytes();
    (2..=30).contains(&b.len()) && b[0].is_ascii_alphabetic() && b[1..].iter().all(|c| c.is_ascii_alphanumeric() || *c == b' ' || *c == b'-')
}

/// touch_label is a touch in basis points as people write it: 9160 is "91.6%".
pub fn touch_label(bps: i64) -> String {
    format!("{}%", plain_float(bps as f64 / 100.0))
}

/// plain_float writes a number the shortest way that reads back the same.
pub fn plain_float(f: f64) -> String {
    // Rust writes an f64 in full decimals, never with an exponent, and as short as reads back the same.
    format!("{f}")
}

/// fine_text is a fine in grams for messages: "0.01 g".
pub fn fine_text(mg: i64) -> String {
    format!("{} g", plain_float(mg as f64 / 1000.0))
}

/// valid_touch holds a touch to its metal: none (0) on an imitation metal, 0.01–100% on a precious one.
pub fn valid_touch(imitation: bool, touch: i64) -> bool {
    if imitation {
        touch == 0
    } else {
        (1..=10000).contains(&touch)
    }
}

/// touch_at says where stock sits for messages: " at 91.6% touch", or nothing on an imitation metal.
pub fn touch_at(touch: i64) -> String {
    if touch == 0 {
        String::new()
    } else {
        format!(" at {} purity", touch_label(touch))
    }
}

/// qty_label is a weight with its pieces, when it has any: "12.500 g", "12.500 g · 4 pcs", or pieces alone: "4 pcs".
pub fn qty_label(mg: i64, pcs: i64) -> String {
    if mg == 0 && pcs != 0 {
        return format!("{pcs} pcs");
    }
    let mut s = format!("{:.3} g", mg as f64 / 1000.0);
    if pcs != 0 {
        s += &format!(" · {pcs} pcs");
    }
    s
}

/// check_metal refuses a record of a metal the company does not work in, and holds it to its metal's rules
/// (purity_rules).
pub async fn check_metal(a: &A, tid: &str, r: &mut Record) -> Result<(), E> {
    if !METAL_KINDS.contains(&r.kind.as_str()) && r.kind != "customers" {
        return Ok(());
    }
    let s = settings_for(a, tid).await?;
    if r.kind != "customers" && !known_metal(&s, r.metal.as_str()) {
        return Err(biz("Select a metal from Settings → Metal and weights"));
    }
    if r.kind == "customers" && (r.metals.is_empty() || r.metals.iter().any(|m| !known_metal(&s, m.as_str()))) {
        return Err(biz("A customer is made in a metal from Settings → Metal and weights"));
    }
    purity_rules(&s, r)
}

pub fn touch_error(m: &str, imitation: bool) -> E {
    if imitation {
        biz(format!("{m} has no purity; enter weight and pieces only"))
    } else {
        biz("Each stock and rack line needs a purity of 0.01–100%")
    }
}

/// purity_rules holds a record to how its metal works. An imitation metal has no touch: a product keeps one stock
/// line (weight and pieces) and no stock groups, wastage or purity; a payment takes cash only; and a customer has no
/// fine in it. A precious metal's stock is weight at a touch, without pieces. A rack counts weight, pieces or both
/// (rack_rules), at a touch on a precious metal.
pub fn purity_rules(s: &Settings, r: &mut Record) -> Result<(), E> {
    if r.kind == "customers" || r.kind == "employees" {
        let keys: Vec<String> = r.opening_fine.keys().cloned().collect();
        for m in keys {
            if is_imitation(s, &m) {
                r.opening_fine.remove(&m);
            } else if let Some(v) = r.opening_fine.get_mut(&m) {
                // To the metal's decimals, as bills keep fine.
                *v = round_fine(*v, fine_step(s, &m));
            }
        }
        r.opening_fine_gold_mg = round_fine(r.opening_fine_gold_mg, fine_step(s, "Gold"));
        r.opening_fine_silver_mg = round_fine(r.opening_fine_silver_mg, fine_step(s, "Silver"));
        return Ok(());
    }
    let m = r.metal.0.clone();
    let imitation = is_imitation(s, &m);
    match r.kind.as_str() {
        "products" => {
            if imitation {
                if !r.stock_groups.is_empty() {
                    return Err(biz(format!("{m} has no purity, so its products have no stock groups")));
                }
                if r.stocks.len() > 1 {
                    return Err(biz(format!("{m} has no purity, so a product holds one stock of weight and pieces")));
                }
                r.sale_wastage_bps = 0;
                r.purchase_wastage_bps = 0;
                r.purity.clear();
                r.min_touch_bps = 0;
                r.max_touch_bps = 0;
            }
            for st in &mut r.stocks {
                if !valid_touch(imitation, st.touch_bps) {
                    return Err(touch_error(&m, imitation));
                }
                if !imitation {
                    st.pieces = 0;
                }
            }
        }
        "racks" => {
            if r.rack_items.iter().any(|i| !valid_touch(imitation, i.touch_bps)) {
                return Err(touch_error(&m, imitation));
            }
            return rack_rules(r, imitation);
        }
        // Metal stock is fine; an imitation metal (General, Brass) has none, so it has no metal stock.
        "commodities" if imitation => return Err(biz(format!("{m} has no fine, so it has no metal stock"))),
        "payments" if imitation && r.parts.iter().any(|p| p.mode != "cash") => return Err(biz(format!("{m} has no fine, so its payments take cash rows only"))),
        "wages" => {
            if imitation && r.fine_mg != 0 {
                return Err(biz(format!("{m} has no fine, so work payments take an amount only")));
            }
            if !imitation && r.fine_mg != 0 {
                r.fine_mg = round_fine(r.fine_mg, fine_step(s, &m));
                if r.fine_mg == 0 && r.amount_paise == 0 {
                    return Err(biz(format!("Weight is less than the smallest fine {m} keeps ({}, Settings → Metal and weights)", fine_text(fine_step(s, &m)))));
                }
            }
        }
        _ => {}
    }
    Ok(())
}

/// RACK_QTYS: what a rack counts. Blank is the metal's own way: weight on a precious metal's rack, weight and pieces
/// on an imitation metal's.
pub const RACK_QTYS: [&str; 4] = ["", "weight", "piece", "both"];

/// rack_holds says whether a rack counts weight and whether it counts pieces (Record.rack_qty). A precious metal's
/// pieces on a rack are the rack's own count: its product stock is weight at a touch, so they move no stock; an
/// imitation metal's pieces are stock.
pub fn rack_holds(r: &Record, imitation: bool) -> (bool, bool) {
    match r.rack_qty.as_str() {
        "weight" => (true, false),
        "piece" => (false, true),
        "both" => (true, true),
        _ => (true, imitation),
    }
}

/// rack_rules holds a rack's lines to what it counts: what it does not count is dropped, and each line needs what it
/// does. Weight and pieces together need either, as an imitation metal's rack always did.
pub fn rack_rules(r: &mut Record, imitation: bool) -> Result<(), E> {
    if !RACK_QTYS.contains(&r.rack_qty.as_str()) {
        return Err(biz("Choose what the rack counts: weight, pieces, or weight and pieces"));
    }
    let (weight, pieces) = rack_holds(r, imitation);
    for item in &mut r.rack_items {
        if !weight {
            item.weight_mg = 0;
        }
        if !pieces {
            item.pieces = 0;
        }
        if weight && !pieces && item.weight_mg < 1 {
            return Err(biz("Each rack line needs a weight"));
        }
        if pieces && !weight && item.pieces < 1 {
            return Err(biz("Each rack line needs a number of pieces"));
        }
        if item.weight_mg + item.pieces < 1 {
            return Err(biz("Each rack line needs a weight or pieces"));
        }
    }
    Ok(())
}

pub const MAX_RANGE_DEPTH: usize = 6;

fn parent_of<'a>(groups: &'a [RangeGroup], g: &RangeGroup) -> Option<&'a RangeGroup> {
    if g.parent.is_empty() {
        return None;
    }
    groups.iter().find(|x| x.id == g.parent)
}

/// group_range is the touch range a group counts: its own, else the nearest group above it with one, else every
/// touch (None).
pub fn group_range(groups: &[RangeGroup], g: &RangeGroup) -> Option<(i64, i64)> {
    let mut g = g;
    for _ in 0..=MAX_RANGE_DEPTH {
        if g.max_touch_bps > 0 {
            return Some((g.min_touch_bps, g.max_touch_bps));
        }
        match parent_of(groups, g) {
            Some(p) => g = p,
            None => break,
        }
    }
    None
}

/// group_path_of is a group's place among groups, "Chain / Rope 50–60".
pub fn group_path_of(groups: &[RangeGroup], g: &RangeGroup) -> String {
    let mut names = vec![g.name.clone()];
    let mut g = g;
    for _ in 0..MAX_RANGE_DEPTH {
        match parent_of(groups, g) {
            Some(p) => {
                names.insert(0, p.name.clone());
                g = p;
            }
            None => break,
        }
    }
    names.join(" / ")
}

/// range_label_of says what a group counts: "touch 50%–60%", or "every touch".
pub fn range_label_of(groups: &[RangeGroup], g: &RangeGroup) -> String {
    match group_range(groups, g) {
        Some((lo, hi)) => format!("purity {}–{}", touch_label(lo), touch_label(hi)),
        None => "every purity".into(),
    }
}

/// range_held is what one product holds in a range group: its stock lines with a touch in the group's range, added
/// together.
pub fn range_held(groups: &[RangeGroup], g: &RangeGroup, p: &Record) -> i64 {
    let (lo, hi) = group_range(groups, g).unwrap_or((0, i64::MAX));
    p.stocks.iter().filter(|s| s.touch_bps >= lo && s.touch_bps <= hi).map(|s| s.weight_mg).sum()
}

