//! The models of the commodities (gold, silver and any metal a company adds): the metal's name and how it is stored, a
//! company's setting of each metal, the touch ranges and weight ranges products are grouped in, and the stock a product
//! holds at a touch. crate::mdl offers them too, so a record's own fields name them as before. Run scripts/gen-fields.py
//! after a field here changes.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::m::{json_mode, Time, Zero};
use crate::mdl::Mg;
use crate::model;

/// Metal is "Gold", "Silver" or a metal the company added (Settings.Metals) in the API. Gold and Silver are stored
/// short, as c: "G" or "S"; an added metal by its name, which is at least 2 characters.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Metal(pub String);

impl Metal {
    pub fn as_str(&self) -> &str {
        &self.0
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// bson is how the metal is stored, for filters written by hand.
    pub fn bson(&self) -> &str {
        metal_bson(&self.0)
    }
}

impl std::fmt::Display for Metal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for Metal {
    fn from(s: &str) -> Metal {
        Metal(s.to_string())
    }
}

/// metal_bson is how a metal name is stored.
pub fn metal_bson(m: &str) -> &str {
    match m {
        "Gold" => "G",
        "Silver" => "S",
        o => o,
    }
}

/// metal_name is the API name of a stored metal.
pub fn metal_name(s: &str) -> &str {
    match s {
        "G" => "Gold",
        "S" => "Silver",
        o => o,
    }
}

impl Zero for Metal {
    fn is_zero(&self) -> bool {
        self.0.is_empty()
    }
}

impl Serialize for Metal {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        if json_mode() {
            s.serialize_str(&self.0)
        } else {
            s.serialize_str(metal_bson(&self.0))
        }
    }
}

impl<'de> Deserialize<'de> for Metal {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = Option::<String>::deserialize(d)?.unwrap_or_default();
        if json_mode() {
            Ok(Metal(s))
        } else {
            Ok(Metal(metal_name(&s).to_string()))
        }
    }
}

model! {
    /// RangeGroup is a named touch range of one metal, such as "Chain 50–60", holding the products chosen for it.
    pub struct RangeGroup {
        id: String => "id" o, "id";
        name: String => "name" o, "name";
        metal: Metal => "c" o, "metal";
        parent: String => "par" o, "parent" o;
        min_touch_bps: i64 => "min_t" o, "minTouchBps";
        max_touch_bps: i64 => "max_t" o, "maxTouchBps";
        min_stock_mg: i64 => "min_wt" o, "minStockMg";
        product_ids: Vec<String> => "pro_ids" o, "productIds";
        product_mins: Mg => "p_min" o, "productMins" o;
    }
}

impl RangeGroup {
    /// min_of is a product's minimum in the group: its own, else the group's for each product.
    pub fn min_of(&self, product_id: &str) -> i64 {
        self.product_mins.get(product_id).copied().unwrap_or(self.min_stock_mg)
    }
}

model! {
    /// MetalSetting is one metal the company works in and how its weights show.
    pub struct MetalSetting {
        name: String => "name" o, "name";
        kind: String => "type" o, "type";
        unit: String => "unit" o, "unit";
        decimals: i64 => "w_dec" o, "decimals";
        qty: String => "qty" o, "qty" o;
        sale_rate_paise: i64 => "s_rate" o, "saleRatePaise" o;
        purchase_rate_paise: i64 => "p_rate" o, "purchaseRatePaise" o;
        sale_wastage_bps: i64 => "s_wst" o, "saleWastageBps" o;
        purchase_wastage_bps: i64 => "p_wst" o, "purchaseWastageBps" o;
        /// Statistics' profit on a bill line whose product is not among the products: a rate a gram (paise) and a
        /// wastage (fine, at the bill's fine rate), each the profit itself, not a sale or purchase figure.
        profit_rate_paise: i64 => "pf_rate" o, "profitRatePaise" o;
        profit_wastage_bps: i64 => "pf_wst" o, "profitWastageBps" o;
    }
}

model! {
    /// Stock is the weight a product holds at one touch.
    pub struct Stock {
        touch_bps: i64 => "touch", "touchBps";
        weight_mg: i64 => "wt" o, "weightMg";
        pieces: i64 => "pcs" o, "pieces" o;
        added_at: Time => "at" o, "addedAt" o;
        /// unfinished: the stock at this touch is still being made (unfinished goods): it stays off bills and racks
        /// until it is marked finished.
        unfinished: bool => "unf" o, "unfinished" o;
    }
}

model! {
    /// StockGroup was a product's own touch range until range groups replaced it on 2026-11-16.
    pub struct StockGroup {
        id: String => "id" o, "id";
        name: String => "name" o, "name";
        min_touch_bps: i64 => "min_t" o, "minTouchBps";
        max_touch_bps: i64 => "max_t" o, "maxTouchBps";
        min_stock_mg: i64 => "min_wt" o, "minStockMg";
    }
}

model! {
    /// WeightRange is an informational bracket on a product used to group generated barcode pieces.
    pub struct WeightRange {
        id: String => "id" o, "id";
        name: String => "name" o, "name" o;
        min_mg: i64 => "min_wt" o, "minMg";
        max_mg: i64 => "max_wt" o, "maxMg";
        size: String => "size" o, "size" o;
        sizes: Vec<String> => "sizes" o, "sizes" o;
    }
}
