//! A company's industry (Company.industry) is what kind of business it is: jewellery, clothing, catering… chosen on
//! registering and on a new company, changed under Settings → Business. It decides what the business works in
//! (jewellery: gold or silver; any other: General, with no touch or fine, counted as the industry counts), the
//! categories a new company starts with, and the GST setup it is offered (Settings.gst): the usual slab and HSN or
//! SAC, the common rates to pick from on a product, and the industry's own rules (clothing and footwear: a slab by
//! the value a piece; restaurants and caterers: 5% without input tax credit, 18% with). The app mirrors this table
//! (types.ts industries). Companies from before industries have none: industry_of reads one from what they work in.
//! The server keeps only what it decides with; each industry's name and its common rates to pick from are the app's
//! (frontend/src/lib/industry.ts).
//!
//! The rates are the common ones under GST 2.0 (from 22 September 2025); each product keeps its own slab, so a
//! business sets a rate its goods differ in on the product. Also here: the checks of a business's details.

use crate::commodities::metals::{settings_of, MAX_MONEY};
use super::web::{biz, E};
use crate::mdl::{Company, GstSetup, Line, MetalSetting, PriceSlab, Settings};

/// Industry is one row of the table.
pub struct Industry {
    pub key: &'static str,
    /// Works in gold or silver (jewellery); every other industry works in General.
    pub gold: bool,
    /// How General counts its goods: g, kg or pcs.
    pub count: &'static str,
    pub tax_bps: i64,
    pub hsn: &'static str,
    pub price_slab: Option<(i64, i64, i64)>,
    /// Categories a new company of the industry starts with.
    pub categories: &'static [&'static str],
}

/// APPAREL_SLAB: clothing and footwear up to ₹2,500 a piece (or pair) are taxed 5%, above it 18%.
const APPAREL_SLAB: Option<(i64, i64, i64)> = Some((250000, 500, 1800));

pub static INDUSTRIES: [Industry; 15] = [
    Industry {
        key: "jewellery",
        gold: true,
        count: "g",
        tax_bps: 300,
        hsn: "7113",
        price_slab: None,
        categories: &["Rings", "Chains", "Bangles", "Earrings", "Necklaces", "Pendants", "Bracelets", "Coins"],
    },
    Industry {
        key: "clothing",
        gold: false,
        count: "pcs",
        tax_bps: 500,
        hsn: "6109",
        price_slab: APPAREL_SLAB,
        categories: &["Shirts", "T-Shirts", "Trousers", "Jeans", "Kurtas", "Sarees", "Kurtis", "Dresses", "Kids Wear", "Fabrics"],
    },
    Industry {
        key: "footwear",
        gold: false,
        count: "pcs",
        tax_bps: 500,
        hsn: "6403",
        price_slab: APPAREL_SLAB,
        categories: &["Men's Shoes", "Women's Footwear", "Kids' Footwear", "Sandals", "Slippers", "Sports Shoes"],
    },
    Industry {
        key: "catering",
        gold: false,
        count: "pcs",
        tax_bps: 500,
        hsn: "996337",
        price_slab: None,
        categories: &["Veg Menu", "Non-Veg Menu", "Starters", "Main Course", "Desserts", "Beverages", "Live Counters", "Services"],
    },
    Industry {
        key: "restaurant",
        gold: false,
        count: "pcs",
        tax_bps: 500,
        hsn: "996331",
        price_slab: None,
        categories: &["Starters", "Main Course", "Breads", "Rice", "Desserts", "Beverages", "Combos"],
    },
    Industry {
        key: "grocery",
        gold: false,
        count: "kg",
        tax_bps: 500,
        hsn: "2106",
        price_slab: None,
        categories: &["Staples", "Packaged Food", "Snacks", "Beverages", "Dairy", "Personal Care", "Household"],
    },
    Industry {
        key: "electronics",
        gold: false,
        count: "pcs",
        tax_bps: 1800,
        hsn: "8516",
        price_slab: None,
        categories: &["Televisions", "Air Conditioners", "Refrigerators", "Washing Machines", "Kitchen Appliances", "Accessories"],
    },
    Industry {
        key: "mobile",
        gold: false,
        count: "pcs",
        tax_bps: 1800,
        hsn: "8517",
        price_slab: None,
        categories: &["Smartphones", "Feature Phones", "Chargers", "Cases & Covers", "Earphones", "Screen Guards"],
    },
    Industry {
        key: "pharmacy",
        gold: false,
        count: "pcs",
        tax_bps: 500,
        hsn: "3004",
        price_slab: None,
        categories: &["Tablets", "Syrups", "Injections", "Ointments", "Medical Devices", "Wellness"],
    },
    Industry {
        key: "cosmetics",
        gold: false,
        count: "pcs",
        tax_bps: 1800,
        hsn: "3304",
        price_slab: None,
        categories: &["Skin Care", "Hair Care", "Makeup", "Fragrances", "Bath & Body"],
    },
    Industry {
        key: "hardware",
        gold: false,
        count: "pcs",
        tax_bps: 1800,
        hsn: "8205",
        price_slab: None,
        categories: &["Tools", "Fasteners", "Paints", "Plumbing", "Electricals", "Building Material"],
    },
    Industry {
        key: "furniture",
        gold: false,
        count: "pcs",
        tax_bps: 1800,
        hsn: "9403",
        price_slab: None,
        categories: &["Sofas", "Beds", "Tables", "Chairs", "Wardrobes", "Home Decor"],
    },
    Industry {
        key: "stationery",
        gold: false,
        count: "pcs",
        tax_bps: 1800,
        hsn: "9608",
        price_slab: None,
        categories: &["Books", "Notebooks", "Pens", "Office Supplies", "Art & Craft"],
    },
    Industry {
        key: "automobile",
        gold: false,
        count: "pcs",
        tax_bps: 1800,
        hsn: "8708",
        price_slab: None,
        categories: &["Engine Parts", "Brakes", "Lubricants", "Tyres", "Batteries", "Accessories", "Service"],
    },
    Industry { key: "other", gold: false, count: "g", tax_bps: 1800, hsn: "", price_slab: None, categories: &[] },
];

/// industry_by_key is the industry of key, or none.
pub fn industry_by_key(key: &str) -> Option<&'static Industry> {
    INDUSTRIES.iter().find(|x| x.key == key)
}

/// industry_of is the company's industry: its own, else what it works in says (gold or silver: jewellery; else
/// other).
pub fn industry_of(c: &Company) -> &'static Industry {
    if let Some(i) = industry_by_key(&c.industry) {
        return i;
    }
    if c.works_in == "gold" || c.works_in == "silver" {
        return industry_by_key("jewellery").expect("jewellery");
    }
    industry_by_key("other").expect("other")
}

/// new_industry checks what a new company (registering, or another company of an account) chose: its industry and,
/// for jewellery, gold or silver. Clients from before industries send only worksIn: gold or silver is jewellery and
/// general is other. count_by blank takes the industry's own. It answers what the company works in and how it
/// counts.
pub fn new_industry(key: &str, works_in: &str, count_by: &str) -> Result<(&'static Industry, String, String), &'static str> {
    let (mut key, works_in) = (key.trim().to_lowercase(), works_in.trim().to_lowercase());
    if key.is_empty() {
        match works_in.as_str() {
            "gold" | "silver" => key = "jewellery".into(),
            "general" => key = "other".into(),
            _ => {}
        }
    }
    let Some(ind) = industry_by_key(&key) else { return Err("Choose what kind of business it is: jewellery, clothing, catering…") };
    if ind.gold {
        if works_in != "gold" && works_in != "silver" {
            return Err("A jewellery business works in gold or silver: choose one");
        }
        return Ok((ind, works_in, String::new()));
    }
    let count = if count_by.is_empty() { ind.count.to_string() } else { count_by.to_string() };
    Ok((ind, "general".into(), count))
}

/// start_gst is the GST setup a new company of the industry starts with: its slab and HSN, its slab by price.
pub fn start_gst(ind: &Industry, scheme: &str) -> GstSetup {
    GstSetup { scheme: scheme.into(), tax_bps: ind.tax_bps, hsn: ind.hsn.into(), price_slab: ind.price_slab.map(|(l, lo, hi)| PriceSlab { limit_paise: l, low_bps: lo, high_bps: hi }), ..Default::default() }
}

pub const GST_SCHEMES: [&str; 3] = ["", "composition", "none"];

/// clean_gst checks the GST setup saved with the settings; None stays None (the industry's, see gst_of).
pub fn clean_gst(g: Option<&mut GstSetup>) -> Result<(), E> {
    let Some(g) = g else { return Ok(()) };
    g.hsn = g.hsn.trim().to_string();
    if !GST_SCHEMES.contains(&g.scheme.as_str()) {
        return Err(biz("GST registration is regular, composition or not registered"));
    }
    if g.tax_bps < 0 || g.tax_bps > 10000 || (!g.hsn.is_empty() && !valid_hsn(&g.hsn)) {
        return Err(biz("The usual GST slab is 0–100%, and the HSN or SAC code 4–8 digits"));
    }
    if let Some(s) = &g.price_slab {
        if s.limit_paise < 100 || s.limit_paise > MAX_MONEY || !(0..=10000).contains(&s.low_bps) || !(0..=10000).contains(&s.high_bps) {
            return Err(biz("The slab by price needs a value a piece above ₹1 and two slabs of 0–100%"));
        }
    }
    Ok(())
}

/// gst_of is the company's GST setup: its own, else its industry's (registered).
pub fn gst_of(c: &Company) -> GstSetup {
    settings_of(c).gst.unwrap_or_else(|| start_gst(industry_of(c), ""))
}

/// tax_free says the business may not charge GST on its bills: under the composition scheme (a bill of supply) or
/// not registered.
pub fn tax_free(g: &GstSetup) -> bool {
    g.scheme == "composition" || g.scheme == "none"
}

/// slab_for is a line's slab: a product taxed by price (Record.tax_by_price) takes the low or the high slab by what one
/// piece comes to (the line's taxable value over its pieces, the whole line when it has none); any other keeps its
/// own. Mirrors types.ts lineSlab.
pub fn slab_for(g: &GstSetup, l: &Line, by_price: bool, taxable: i64) -> i64 {
    let Some(s) = (if by_price { g.price_slab.as_ref() } else { None }) else { return l.tax_bps };
    let each = if l.pieces > 1 { taxable / l.pieces } else { taxable };
    if each > s.limit_paise {
        s.high_bps
    } else {
        s.low_bps
    }
}

/// GENERAL_METAL is the one metal of a business that works in neither gold nor silver: imitation, so no touch or
/// fine.
pub const GENERAL_METAL: &str = "General";

/// works_in_settings is a new company's settings from what it works in: that one metal only, with no metal switch;
/// None for anything else. General is counted by count_by: weight in g (blank) or kg, or pieces (pcs).
pub fn works_in_settings(works_in: &str, count_by: &str) -> Option<Settings> {
    let (name, kind) = match works_in {
        "gold" => ("Gold", "precious"),
        "silver" => ("Silver", "precious"),
        "general" => (GENERAL_METAL, "imitation"),
        _ => return None,
    };
    let mut m = MetalSetting { name: name.into(), kind: kind.into(), unit: "g".into(), decimals: 3, ..Default::default() };
    if works_in == "general" {
        match count_by {
            "kg" => m.unit = "kg".into(),
            "pcs" => m.qty = "pcs".into(),
            _ => {}
        }
    }
    Some(Settings { metal: name.into(), one_metal: true, weight_decimals: 3, low_stock_mail: true, metals: vec![m], ..Default::default() })
}

/// start_industry sets a new company's industry, what it works in, its first metals, its GST setup and its first
/// categories; the message says what to fix. A business with no GSTIN is not registered for GST.
pub fn start_industry(c: &mut Company, key: &str, works_in: &str, count_by: &str, gst: Option<GstSetup>) -> String {
    let (ind, works, count) = match new_industry(key, works_in, count_by) {
        Ok(x) => x,
        Err(m) => return m.to_string(),
    };
    c.settings = works_in_settings(&works, &count);
    if c.settings.is_none() {
        return "Choose what the business works in: gold, silver or general".into();
    }
    c.industry = ind.key.into();
    c.works_in = works;
    let mut gst = gst.unwrap_or_else(|| start_gst(ind, ""));
    if let Err(e) = clean_gst(Some(&mut gst)) {
        return e.to_string();
    }
    if c.gstin.is_empty() && gst.scheme != "none" {
        return "Enter the GSTIN, or set GST registration to Not registered".into();
    }
    if !c.gstin.is_empty() && gst.scheme == "none" {
        return "A business with a GSTIN is registered for GST: choose regular or composition".into();
    }
    if let Some(s) = c.settings.as_mut() {
        s.gst = Some(gst);
    }
    if !ind.categories.is_empty() {
        c.categories = ind.categories.iter().map(|s| s.to_string()).collect();
        c.categories_set = true;
    }
    String::new()
}

/// BUSINESS_TYPES are the kinds of business a company says it is.
pub const BUSINESS_TYPES: [&str; 6] = ["Retailer", "Wholesaler", "Manufacturer", "Refiner", "Trader", "Other"];

/// valid_phone accepts Indian and international numbers with spaces, dashes or brackets: 7–15 digits
/// (^\+?[0-9(][0-9 ()-]{5,18}[0-9]$).
pub fn valid_phone(p: &str) -> bool {
    let b = p.as_bytes();
    let body = b.strip_prefix(b"+").unwrap_or(b);
    if body.len() < 7 || body.len() > 20 {
        return false;
    }
    let (first, last) = (body[0], body[body.len() - 1]);
    let mid_ok = body[1..body.len() - 1].iter().all(|c| c.is_ascii_digit() || b" ()-".contains(c));
    let digits = p.chars().filter(|c| c.is_ascii_digit()).count();
    (first.is_ascii_digit() || first == b'(') && last.is_ascii_digit() && mid_ok && (7..=15).contains(&digits)
}

fn all(s: &[u8], f: fn(&u8) -> bool) -> bool {
    s.iter().all(f)
}

/// valid_gstin: blank, or ^[0-9]{2}[A-Z]{5}[0-9]{4}[A-Z][1-9A-Z]Z[0-9A-Z]$.
pub fn valid_gstin(s: &str) -> bool {
    let b = s.as_bytes();
    s.is_empty()
        || (b.len() == 15
            && all(&b[0..2], u8::is_ascii_digit)
            && all(&b[2..7], u8::is_ascii_uppercase)
            && all(&b[7..11], u8::is_ascii_digit)
            && b[11].is_ascii_uppercase()
            && (matches!(b[12], b'1'..=b'9') || b[12].is_ascii_uppercase())
            && b[13] == b'Z'
            && (b[14].is_ascii_digit() || b[14].is_ascii_uppercase()))
}

/// valid_pan: blank, or ^[A-Z]{5}[0-9]{4}[A-Z]$.
pub fn valid_pan(s: &str) -> bool {
    let b = s.as_bytes();
    s.is_empty() || (b.len() == 10 && all(&b[0..5], u8::is_ascii_uppercase) && all(&b[5..9], u8::is_ascii_digit) && b[9].is_ascii_uppercase())
}

/// valid_pincode: ^[1-9][0-9]{5}$.
pub fn valid_pincode(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 6 && matches!(b[0], b'1'..=b'9') && all(&b[1..], u8::is_ascii_digit)
}

/// valid_hsn: blank, or 4 to 8 digits.
pub fn valid_hsn(s: &str) -> bool {
    s.is_empty() || ((4..=8).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_digit()))
}

/// INDIAN_STATES are the states and union territories a business, customer or buyer is in, as the web app lists them
/// (frontend/src/lib/types.ts, indianStates), written as title_words writes them.
pub const INDIAN_STATES: [&str; 36] = [
    "Andhra Pradesh",
    "Arunachal Pradesh",
    "Assam",
    "Bihar",
    "Chhattisgarh",
    "Goa",
    "Gujarat",
    "Haryana",
    "Himachal Pradesh",
    "Jharkhand",
    "Karnataka",
    "Kerala",
    "Madhya Pradesh",
    "Maharashtra",
    "Manipur",
    "Meghalaya",
    "Mizoram",
    "Nagaland",
    "Odisha",
    "Punjab",
    "Rajasthan",
    "Sikkim",
    "Tamil Nadu",
    "Telangana",
    "Tripura",
    "Uttar Pradesh",
    "Uttarakhand",
    "West Bengal",
    "Andaman And Nicobar Islands",
    "Chandigarh",
    "Dadra And Nagar Haveli And Daman And Diu",
    "Delhi",
    "Jammu And Kashmir",
    "Ladakh",
    "Lakshadweep",
    "Puducherry",
];

/// state_of is a state as the list writes it, matched without regard to case or extra spaces; false for one not on
/// it.
pub fn state_of(s: &str) -> (String, bool) {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    match INDIAN_STATES.iter().find(|x| x.eq_ignore_ascii_case(&s)) {
        Some(x) => (x.to_string(), true),
        None => (s, false),
    }
}
