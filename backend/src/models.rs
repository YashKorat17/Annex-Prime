use std::collections::HashMap;

use chrono::{DateTime, Utc};
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};

#[inline]
pub fn metal_to_bson(m: &str) -> &str {
    match m {
        "Gold" => "G",
        "Silver" => "S",
        other => other,
    }
}

#[inline]
pub fn metal_from_bson(s: &str) -> String {
    match s {
        "G" => "Gold".to_string(),
        "S" => "Silver".to_string(),
        other => other.to_string(),
    }
}

#[inline] pub fn is_zero_f64(v: &f64) -> bool { *v == 0.0 }
#[inline] pub fn is_zero_i64(v: &i64) -> bool { *v == 0 }
#[inline] pub fn is_zero_usize(v: &usize) -> bool { *v == 0 }
#[inline] fn is_zero_i32(v: &i32) -> bool { *v == 0 }
#[inline] pub fn is_false(v: &bool) -> bool { !*v }

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiPredictionDoc {
    pub id: String,
    #[serde(skip)]
    pub tenant_id: String,
    pub metal: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub measure: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub target_id: String,
    pub target_name: String,
    pub made_day: String,
    pub target_day: String,
    pub horizon_days: i32,
    pub raw_predicted: f64,
    pub predicted: f64,
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub low: f64,
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub high: f64,
    pub status: String,
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub actual: f64,
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub abs_error: f64,
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub pct_error: f64,
    #[serde(default)]
    pub within_range: bool,
    #[serde(default)]
    pub achieved: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evaluated_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiKindStats {
    pub total: i64,
    pub evaluated: i64,
    pub pending: i64,
    pub achievements: i64,
    pub errors: i64,
    pub accuracy_pct: f64,
    pub mean_pct_error: f64,
    pub bias_factor: f64,
    pub range_scale: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiErrorPoint {
    pub day: String,
    pub kind: String,
    pub target_name: String,
    pub predicted: f64,
    pub actual: f64,
    pub pct_error: f64,
    pub achieved: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiStatisticsReport {
    pub database: String,
    pub empty: bool,
    pub total_predictions: i64,
    pub evaluated: i64,
    pub pending: i64,
    pub achievements: i64,
    pub errors: i64,
    pub accuracy_pct: f64,
    pub mean_pct_error: f64,
    pub streak: i32,
    pub by_kind: HashMap<String, AiKindStats>,
    pub recent: Vec<AiPredictionDoc>,
    pub error_history: Vec<AiErrorPoint>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct AiCalibration {
    pub bias: f64,
    pub scale: f64,
}

impl Default for AiCalibration {
    fn default() -> Self { Self { bias: 1.0, scale: 1.0 } }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub user_id: String,
    pub tenant_id: String,
    #[serde(default)] pub csrf: String,
    #[serde(default)] pub device: String,
    #[serde(default)] pub agent: String,
    #[serde(default)] pub ip: String,
    pub at: DateTime<Utc>,
    pub seen: DateTime<Utc>,
    /// When the person last worked in the app (general/auth.rs keep); kept when a company switch writes the session.
    #[serde(default, skip_serializing_if = "Option::is_none")] pub used: Option<DateTime<Utc>>,
    #[serde(default)] pub home: bool,
    #[serde(default)] pub master: bool,
}

#[derive(Clone, Debug, Default)]
pub struct User {
    pub id: String,
    pub tenant_id: String,
    pub name: String,
    pub email: String,
    pub role: String,
    pub active: bool,
    pub root: bool,
    pub ai_full: bool,
    pub storage_mb: i32,
    /// How many MB of files the person may keep in Storage (the Team page); 0: no limit of their own.
    pub upload_mb: i64,
    pub firms: Vec<String>,
    pub deleted: bool,
    pub suspended_why: Option<String>,
    /// When the person was last signed out everywhere, in milliseconds, and the one session kept then (mdl.rs User).
    pub out_at: i64,
    pub out_keep: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Access {
    pub plan: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub plan_id: String,
    pub full: bool,
    #[serde(default)]
    pub features: Vec<String>,
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub max_users: i32,
    #[serde(default, rename = "maxCompanies", skip_serializing_if = "is_zero_i32")]
    pub max_firms: i32,
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub storage_mb: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ends_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub free: bool,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub suspended: String,
}

impl Access {
    pub fn has(&self, feature: &str) -> bool {
        if feature.is_empty() {
            return true;
        }
        let is_desktop_part = matches!(feature, "instant" | "layouts" | "scale" | "barcode");
        if (feature == "printing" || is_desktop_part)
            && (self.free || self.plan.eq_ignore_ascii_case("free"))
        {
            return false;
        }
        if is_desktop_part && !self.has("printing") {
            return false;
        }
        self.full || self.features.iter().any(|f| f == feature)
    }
}

#[derive(Clone, Debug, Default)]
pub struct MetalSetting {
    pub name: String,
    pub kind: String,
    pub unit: String,
    pub decimals: i32,
    pub sale_rate_paise: i64,
    pub purchase_rate_paise: i64,
    pub sale_wastage_bps: i64,
    pub purchase_wastage_bps: i64,
    /// Statistics' profit a gram (paise) and profit wastage (bps) on a line whose product is not among the products.
    pub profit_rate_paise: i64,
    pub profit_wastage_bps: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WorkTemplate {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub days: i32,
}

#[derive(Clone, Debug, Default)]
pub struct RangeGroup {
    pub id: String,
    pub name: String,
    pub metal: String,
    pub parent: String,
    pub min_touch_bps: i64,
    pub max_touch_bps: i64,
    pub min_stock_mg: i64,
    pub product_ids: Vec<String>,
    pub product_mins: FxHashMap<String, i64>,
}

impl RangeGroup {
    pub fn min_of(&self, product_id: &str) -> i64 {
        self.product_mins.get(product_id).copied().unwrap_or(self.min_stock_mg)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Company {
    pub id: String,
    pub name: String,
    pub email: String,
    pub owner: String,
    pub gold_mg: i64,
    pub silver_mg: i64,
    pub metals_mg: FxHashMap<String, i64>,
    pub default_metal: String,
    pub weight_decimals: i32,
    pub mail_to: Vec<String>,
    pub rack_low_mg: i64,
    /// Nearest touch range (basis points) for temporary-rack refills; 0 uses the 3% (300 bps) default.
    pub rack_refill_range_bps: i64,
    pub aes_send_off: bool,
    pub aes_receive_off: bool,
    pub metals: Vec<MetalSetting>,
    pub work_templates: Vec<WorkTemplate>,
    pub range_groups: Vec<RangeGroup>,
    /// What a gram (or a piece) of a product category costs, in paise, by the category's name in small letters.
    pub category_prices: FxHashMap<String, i64>,
    pub deleting: bool,
}

impl Company {
    /// rack_refill_range_bps_or_default is the nearest-touch range in basis points for temporary-rack refills (default 3%).
    pub fn rack_refill_range_bps_or_default(&self) -> i64 {
        if self.rack_refill_range_bps > 0 { self.rack_refill_range_bps } else { 300 }
    }

    /// category_price is the default price of a product's category, 0 when it has none.
    pub fn category_price(&self, category: &str) -> i64 {
        self.category_prices.get(&category.trim().to_lowercase()).copied().unwrap_or(0)
    }

    pub fn stock_mg(&self, metal: &str) -> i64 {
        match metal {
            "Gold" => self.gold_mg,
            "Silver" => self.silver_mg,
            other => self.metals_mg.get(other).copied().unwrap_or(0),
        }
    }

    pub fn decimals_for(&self, metal: &str) -> i32 {
        self.metals
            .iter()
            .find(|m| m.name == metal)
            .map(|m| m.decimals)
            .unwrap_or(self.weight_decimals)
            .clamp(0, 3)
    }

    pub fn fine_step(&self, metal: &str) -> i64 {
        let mut step = if self.unit_for(metal) == "kg" { 1_000_000i64 } else { 1_000i64 };
        for _ in 0..self.decimals_for(metal) {
            step /= 10;
        }
        step.max(1)
    }

    pub fn gram_step(&self, metal: &str) -> i64 {
        let mut step = 1_000i64;
        for _ in 0..self.decimals_for(metal) {
            step /= 10;
        }
        step.max(1)
    }

    pub fn first_metal(&self) -> String {
        self.metals.first().map(|m| m.name.clone()).unwrap_or_else(|| "Gold".into())
    }
    pub fn metal_def(&self, metal: &str) -> Option<MetalSetting> {
        if self.metals.is_empty() {
            return matches!(metal, "Gold" | "Silver").then(|| MetalSetting {
                name: metal.to_string(),
                kind: "precious".into(),
                ..Default::default()
            });
        }
        self.metals.iter().find(|m| m.name == metal).cloned().map(|mut m| {
            if m.name == "Gold" || m.name == "Silver" {
                m.kind = "precious".into();
            }
            m
        })
    }

    pub fn known_metal(&self, metal: &str) -> bool {
        if self.metals.is_empty() {
            matches!(metal, "Gold" | "Silver")
        } else {
            self.metals.iter().any(|m| m.name == metal)
        }
    }

    pub fn is_imitation(&self, metal: &str) -> bool {
        if matches!(metal, "Gold" | "Silver") {
            return false;
        }
        self.metals.iter().find(|m| m.name == metal).is_some_and(|m| m.kind == "imitation")
    }

    pub fn unit_for(&self, metal: &str) -> String {
        self.metals
            .iter()
            .find(|m| m.name == metal && !m.unit.is_empty())
            .map(|m| m.unit.clone())
            .unwrap_or_else(|| "g".into())
    }
}

#[derive(Clone, Debug, Default)]
pub struct Stock {
    pub touch_bps: i64,
    pub weight_mg: i64,
    pub added_at: String,
}

#[derive(Clone, Debug, Default)]
pub struct PayPart {
    pub mode: String,
    pub method: String,
    pub rate_paise: i64,
}

#[derive(Clone, Debug, Default)]
pub struct Line {
    pub product_id: String,
    pub description: String,
    pub metal: String,
    pub touch_bps: i64,
    pub touch_to_bps: i64,
    pub weight_mg: i64,
    pub net_weight_mg: i64,
    pub wastage_bps: i64,
    pub fine_mg: i64,
    pub rate_type: String,
    pub pieces: i64,
    pub rate_paise: i64,
    pub rate_milli: i64,
    pub amount_paise: i64,
    pub stock_touch_bps: i64,
    pub fine_rate_paise: i64,
    pub fine_rate_milli: i64,
    pub retail_unit: String,
    pub discount_paise: i64,
}

impl Line {
    #[inline] pub fn net_mg(&self) -> i64 { if self.net_weight_mg != 0 { self.net_weight_mg } else { self.weight_mg } }
    #[inline] pub fn fine_mg_eff(&self) -> i64 {
        if self.fine_mg > 0 { self.fine_mg } else { (self.net_mg() * (self.touch_bps + self.wastage_bps) + 5000) / 10000 }
    }
    #[inline] pub fn stock_touch(&self) -> i64 { if self.stock_touch_bps > 0 { self.stock_touch_bps } else { self.touch_bps } }
    #[inline] pub fn order_touch(&self) -> i64 { if self.touch_to_bps > 0 { self.touch_to_bps } else { self.touch_bps } }
}

#[derive(Clone, Debug, Default)]
pub struct WorkPiece {
    pub pieces: i64,
    pub weight_mg: i64,
    pub customer_rate: i64,
    pub customer_rate_milli: i64,
}

#[derive(Clone, Debug, Default)]
pub struct ProcessStep {
    pub id: String,
    pub name: String,
    pub template_id: String,
    pub customer_id: String,
    pub rate_paise: i64,
    pub rate_milli: i64,
    pub piece_rate: i64,
    pub piece_rate_milli: i64,
    pub status: String,
    pub emp_rate: i64,
    pub completed_at: Option<DateTime<Utc>>,
}

#[derive(Clone, Debug, Default)]
pub struct Record {
    pub id: String,
    pub tenant_id: String,
    pub kind: String,
    pub code: String,
    pub type_field: String,
    pub status: String,
    pub date: String,
    pub date_day: Option<i32>,
    pub due: String,
    pub converted_id: String,
    pub invoice_id: String,
    pub direction: String,
    pub aes_to: String,
    pub aes_ok: String,
    pub gstin: String,
    pub uname: String,
    pub amount_paise: i64,
    pub paid_paise: i64,
    pub customer_id: String,
    pub customer_name: String,
    pub name: String,
    pub phones: Vec<String>,
    pub lines: Vec<Line>,
    pub parts: Vec<PayPart>,
    pub pay_dates: Vec<String>,
    pub group: String,
    pub stocks: Vec<Stock>,
    pub min_stock_mg: i64,
    pub rack_qty: String,
    pub is_box: bool,
    pub sale_rate_paise: i64,
    pub purchase_rate_paise: i64,
    pub sale_wastage_bps: i64,
    pub purchase_wastage_bps: i64,
    pub profit_sale_rate_paise: i64,
    pub profit_purchase_rate_paise: i64,
    pub profit_sale_wastage_bps: i64,
    pub profit_purchase_wastage_bps: i64,
    /// A product's category, and that category's default price: its cost when it has no purchase rate (AiBook::build).
    pub category: String,
    pub category_rate_paise: i64,
    pub processes: Vec<ProcessStep>,
    pub weight_mg: i64,
    pub net_mg: i64,
    pub fine_mg: i64,
    pub piece_rows: Vec<WorkPiece>,
    pub template_id: String,
    pub open: bool,
    pub done_date: String,
    pub due_sent: String,
    pub process_id: String,
    pub process_own: bool,
    pub process_gram_rate: i64,
    pub process_gram_rate_milli: i64,
    pub process_pieces: i64,
    pub process_piece_rate: i64,
    pub process_piece_rate_milli: i64,
    pub created_at: Option<DateTime<Utc>>,
    pub is_settle: bool,
    pub is_delete: bool,
}

#[derive(Clone, Debug, Default)]
pub struct McxDayBar {
    pub day: String,
    pub expiry: String,
    pub close_paise: i64,
}

#[derive(Clone, Debug)]
pub struct McxTickPoint {
    pub expiry: String,
    pub at: DateTime<Utc>,
    pub price_paise: i64,
}

#[derive(Clone, Debug, Default)]
pub struct McxExpiryDoc {
    pub expiries: Vec<String>,
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub def: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FcPredDoc {
    pub id: String,
    #[serde(skip)] pub tenant_id: String,
    pub metal: String,
    pub kind: String,
    pub measure: String,
    pub horizon: String,
    pub made: String,
    pub from: String,
    pub to: String,
    pub predicted: f64,
    pub low: f64,
    pub high: f64,
    pub raw: f64,
    #[serde(skip)] pub models: HashMap<String, f64>,
    pub status: String,
    #[serde(default, skip_serializing_if = "is_zero_f64")] pub actual: f64,
    #[serde(default, skip_serializing_if = "is_zero_f64")] pub error: f64,
    #[serde(default, skip_serializing_if = "is_false")] pub hit: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub judged_at: Option<DateTime<Utc>>,
}

/// Wire payload for `POST /internal/stats/evaluate`.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BookActualsPayload {
    pub today: i32,
    pub sales_daily: HashMap<String, HashMap<i32, f64>>,
    pub party_sales: HashMap<i32, f64>,
    pub profit_daily: HashMap<String, HashMap<i32, f64>>,
    pub prod_daily: HashMap<String, HashMap<i32, f64>>,
    pub cust_days: HashMap<String, Vec<i32>>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RangeInput { pub value: f64, pub low: f64, pub high: f64 }

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DayInput {
    pub date: String,
    pub value: f64,
    #[serde(default)] pub low: f64,
    #[serde(default)] pub high: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForecastInput {
    pub ready: bool,
    #[serde(default)] pub days: Vec<DayInput>,
    pub next7: RangeInput,
    pub next30: RangeInput,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DemandInput { pub id: String, pub name: String, pub next30: f64 }

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistInsightsRequest {
    pub tid: String,
    pub metal: String,
    pub today_str: String,
    pub forecast: HashMap<String, ForecastInput>,
    pub raw_forecast: HashMap<String, ForecastInput>,
    pub profit_forecast: HashMap<String, ForecastInput>,
    pub raw_profit_forecast: HashMap<String, ForecastInput>,
    pub demand: Vec<DemandInput>,
    pub raw_demand: Vec<DemandInput>,
    pub customers_total: i64,
    pub customers_total_value12_amount: f64,
    pub customers_raw_value12: f64,
    #[serde(default)]
    pub snapshot_json: Option<Box<serde_json::value::RawValue>>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReorderItemInput { pub id: String, pub name: String, pub daily: f64, pub qty: i64 }

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistReorderRequest {
    pub tid: String,
    pub metal: String,
    pub today_str: String,
    pub cover_days: i32,
    pub items: Vec<ReorderItemInput>,
}
