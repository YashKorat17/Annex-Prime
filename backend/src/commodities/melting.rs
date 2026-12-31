use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::Response;
use axum::Json;
use bson::{doc, Bson, DateTime as BsonDateTime, Document};
use chrono::{DateTime, Utc};
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};

use crate::auth::{
    authenticate_actor, can_read, enforce_csrf, enforce_plan, enforce_rate_limit_named, load_company,
    load_company_fresh, require_read, require_write, tab_header, AuthedActor,
};
use crate::db::FindOpts;
use crate::docdb::{encode_str_key, successor};
use crate::general::handlers::AppState;
use crate::general::store::search_words;
use crate::models::{metal_from_bson, metal_to_bson, Company};
use crate::ops::{
    bson_now_ms, code_of, grams_label, half_away, ist_today, new_uuid, ok_json_bytes, ok_val,
    set_opt_bool, set_opt_i64, set_opt_str, spawn_audit, title_words, touch_label, valid_day,
    AppErr, MAX_WEIGHT,
};
use crate::general::shelf::int_of;

const MAX_INPUTS: usize = 100;
const MAX_GROUPS: usize = 50;
const MAX_PLAN_ITEMS: usize = 200;
const SUG_TTL_SECS: u64 = 600;
/// The batches one page of the list brings, and the most a page asks for again after a change, as many as it shows.
const LIST_PAGE: i64 = 15;
const LIST_MOST: i64 = 100;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeltInput {
    #[serde(default)] pub id: String,
    #[serde(default)] pub label: String,
    #[serde(default)] pub kind: String, // "metal" | "fine" | "alloy"
    #[serde(default)] pub weight_mg: i64,
    #[serde(default)] pub touch_bps: i64,
    #[serde(default)] pub fine_mg: i64,
    #[serde(default)] pub deduct_stock: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")] pub commodity_id: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeltGroup {
    #[serde(default)] pub id: String,
    #[serde(default)] pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")] pub notes: String,
    #[serde(default)] pub total_weight_mg: i64,
    #[serde(default)] pub total_pieces: i64,
    #[serde(default)] pub item_count: usize,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeltPlanItem {
    #[serde(default)] pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")] pub group_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")] pub product_id: String,
    #[serde(default)] pub product_name: String,
    #[serde(default)] pub die_name: String,
    #[serde(default)] pub weight_mg: i64,
    #[serde(default)] pub pieces: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")] pub notes: String,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FineSuggestion {
    pub mode: String, // "balanced" | "exact_possible" | "alloy_over" | "fine_over" | "need_fine_only" | "need_alloy_only"
    pub fine_touch_bps: i64,
    pub target_weight_mg: i64,
    pub target_fine_mg: i64,
    pub fine_needed_mg: i64,          // fine to add to hit target weight + touch (when >= 0)
    pub alloy_needed_mg: i64,         // alloy to add to hit target weight + touch (when >= 0)
    pub min_fine_for_touch_mg: i64,   // fine needed to bring current mix up to target touch
    pub alloy_for_touch_mg: i64,      // alloy needed to bring current mix down to target touch
    pub resulting_weight_mg: i64,     // total weight after adding suggested fine/alloy for touch
    pub excess_alloy_mg: i64,         // > 0 when existing alloy exceeds what target weight allows
    pub excess_fine_mg: i64,          // > 0 when existing fine exceeds target fine
    pub stock_short_mg: i64,          // > 0 when suggested fine exceeds available metal stock
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeltCalc {
    pub total_input_mg: i64,
    pub total_input_fine_mg: i64,
    pub total_stock_deducted_mg: i64,
    pub mix_touch_bps: i64,
    pub plan_total_mg: i64,
    pub plan_total_pieces: i64,
    pub weight_diff_mg: i64,    // post_melt_mg - pre_melt_mg (negative = melting loss)
    pub loss_pct_bps: i64,      // abs(diff) / pre_melt_mg in bps
    pub target_weight_diff_mg: i64, // total_input_mg - effective_target_mg
    pub available_stock_mg: i64,
    pub suggestion: FineSuggestion,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeltBatch {
    pub id: String,
    pub metal: String,
    pub code: String,
    pub name: String,
    pub date: String,
    pub status: String, // "planning" | "melting" | "completed"
    pub target_touch_bps: i64,
    #[serde(default)] pub fine_touch_bps: i64,
    #[serde(default)] pub target_weight_mg: i64,
    #[serde(default)] pub post_melt_mg: i64,
    #[serde(default)] pub actual_touch_bps: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")] pub notes: String,
    #[serde(default)] pub inputs: Vec<MeltInput>,
    #[serde(default)] pub groups: Vec<MeltGroup>,
    #[serde(default)] pub plan_items: Vec<MeltPlanItem>,
    #[serde(default, skip_serializing)] pub created_by: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(skip_deserializing)] pub calc: MeltCalc,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeltSaveBody {
    pub metal: Option<String>,
    pub name: Option<String>,
    pub date: Option<String>,
    pub status: Option<String>,
    pub target_touch_bps: Option<i64>,
    pub fine_touch_bps: Option<i64>,
    pub target_weight_mg: Option<i64>,
    pub post_melt_mg: Option<i64>,
    pub actual_touch_bps: Option<i64>,
    pub notes: Option<String>,
    pub inputs: Option<Vec<MeltInput>>,
    pub groups: Option<Vec<MeltGroup>>,
    pub plan_items: Option<Vec<MeltPlanItem>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeltListQuery {
    pub metal: Option<String>,
    pub status: Option<String>,
    pub q: Option<String>,
    pub limit: Option<i64>,
    pub after: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeltSugQuery {
    pub metal: Option<String>,
    pub q: Option<String>,
    pub product: Option<String>,
    pub die: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddFineBody {
    #[serde(default)] pub weight_mg: i64,
    #[serde(default)] pub touch_bps: i64,
    #[serde(default)] pub label: String,
    pub deduct_stock: Option<bool>,
}

// ---------- Exact integer math ----------

pub fn compute_calc(batch: &mut MeltBatch, stock_mg: i64) {
    let mut total_in = 0i64;
    let mut total_fine = 0i64;
    let mut stock_ded = 0i64;
    for inp in &mut batch.inputs {
        inp.fine_mg = if inp.kind == "alloy" {
            0
        } else {
            half_away(inp.weight_mg.saturating_mul(inp.touch_bps), 10_000)
        };
        total_in = total_in.saturating_add(inp.weight_mg);
        total_fine = total_fine.saturating_add(inp.fine_mg);
        if inp.deduct_stock && inp.kind != "alloy" {
            stock_ded = stock_ded.saturating_add(inp.fine_mg);
        }
    }
    let mix_touch = if total_in > 0 {
        half_away(total_fine.saturating_mul(10_000), total_in)
    } else {
        0
    };

    // Recompute per-group totals in one O(n) pass.
    let mut grp_map: FxHashMap<&str, (i64, i64, usize)> = FxHashMap::default();
    let mut plan_total = 0i64;
    let mut plan_pcs = 0i64;
    for it in &batch.plan_items {
        plan_total = plan_total.saturating_add(it.weight_mg);
        plan_pcs = plan_pcs.saturating_add(it.pieces);
        if !it.group_id.is_empty() {
            let e = grp_map.entry(it.group_id.as_str()).or_insert((0, 0, 0));
            e.0 = e.0.saturating_add(it.weight_mg);
            e.1 = e.1.saturating_add(it.pieces);
            e.2 += 1;
        }
    }
    for g in &mut batch.groups {
        let (wt, pcs, cnt) = grp_map.get(g.id.as_str()).copied().unwrap_or((0, 0, 0));
        g.total_weight_mg = wt;
        g.total_pieces = pcs;
        g.item_count = cnt;
    }

    let weight_diff = if batch.post_melt_mg > 0 && total_in > 0 {
        batch.post_melt_mg - total_in
    } else {
        0
    };
    let loss_pct_bps = if batch.post_melt_mg > 0 && total_in > 0 {
        half_away(weight_diff.unsigned_abs() as i64 * 10_000, total_in)
    } else {
        0
    };

    let t = batch.target_touch_bps.clamp(0, 10_000);
    let tf = if batch.fine_touch_bps > t && batch.fine_touch_bps <= 10_000 {
        batch.fine_touch_bps
    } else {
        10_000
    };
    let eff_target_wt = if batch.target_weight_mg > 0 { batch.target_weight_mg } else { plan_total };

    let mut sug = FineSuggestion {
        mode: "balanced".to_string(),
        fine_touch_bps: tf,
        target_weight_mg: eff_target_wt,
        ..Default::default()
    };

    if t > 0 {
        // Compute pure-touch adjustment for current input weight.
        let num_fine = (total_in as i128) * (t as i128) - (total_fine as i128) * 10_000i128;
        let den_fine = (tf - t) as i128;
        let min_fine_touch = if num_fine > 0 && den_fine > 0 {
            ((num_fine + den_fine / 2) / den_fine) as i64
        } else {
            0
        };
        let alloy_for_touch = if num_fine < 0 {
            let target_w_from_fine = half_away(total_fine.saturating_mul(10_000), t);
            (target_w_from_fine - total_in).max(0)
        } else {
            0
        };

        sug.min_fine_for_touch_mg = min_fine_touch;
        sug.alloy_for_touch_mg = alloy_for_touch;

        if eff_target_wt > 0 {
            let target_fine = half_away(eff_target_wt.saturating_mul(t), 10_000);
            sug.target_fine_mg = target_fine;
            let df = target_fine - total_fine;
            let dw = eff_target_wt - total_in;
            if df == 0 && dw == 0 {
                sug.mode = "balanced".into();
                sug.resulting_weight_mg = total_in;
            } else if df >= 0 {
                // Fine needed at touch `tf` to supply `df` fine.
                let fine_wt_needed = if tf == 10_000 { df } else { half_away(df.saturating_mul(10_000), tf) };
                let alloy_needed = dw - fine_wt_needed;
                if alloy_needed >= 0 {
                    sug.mode = "exact_possible".into();
                    sug.fine_needed_mg = fine_wt_needed;
                    sug.alloy_needed_mg = alloy_needed;
                    sug.resulting_weight_mg = eff_target_wt;
                } else {
                    // Existing alloy in inputs exceeds allowed alloy for eff_target_wt at touch t.
                    sug.mode = "alloy_over".into();
                    sug.fine_needed_mg = min_fine_touch;
                    sug.excess_alloy_mg = -alloy_needed;
                    sug.resulting_weight_mg = total_in + min_fine_touch;
                }
            } else {
                sug.mode = "fine_over".into();
                sug.excess_fine_mg = -df;
                sug.resulting_weight_mg = total_in + alloy_for_touch;
            }
        } else if min_fine_touch > 0 {
            sug.mode = "need_fine_only".into();
            sug.fine_needed_mg = min_fine_touch;
            sug.resulting_weight_mg = total_in + min_fine_touch;
        } else if alloy_for_touch > 0 {
            sug.mode = "need_alloy_only".into();
            sug.alloy_needed_mg = alloy_for_touch;
            sug.resulting_weight_mg = total_in + alloy_for_touch;
        } else {
            sug.mode = "balanced".into();
            sug.resulting_weight_mg = total_in;
        }
    }

    let check_fine = if sug.fine_needed_mg > 0 { sug.fine_needed_mg } else { 0 };
    let check_pure = if tf == 10_000 { check_fine } else { half_away(check_fine.saturating_mul(tf), 10_000) };
    if check_pure > stock_mg {
        sug.stock_short_mg = check_pure - stock_mg;
    }

    batch.calc = MeltCalc {
        total_input_mg: total_in,
        total_input_fine_mg: total_fine,
        total_stock_deducted_mg: stock_ded,
        mix_touch_bps: mix_touch,
        plan_total_mg: plan_total,
        plan_total_pieces: plan_pcs,
        weight_diff_mg: weight_diff,
        loss_pct_bps,
        target_weight_diff_mg: if eff_target_wt > 0 { total_in - eff_target_wt } else { 0 },
        available_stock_mg: stock_mg,
        suggestion: sug,
    };
}

// ---------- BSON encode / decode ----------

fn batch_to_doc(b: &MeltBatch, tid: &str, is_delete: bool) -> Document {
    let inputs: Vec<Bson> = b
        .inputs
        .iter()
        .map(|x| {
            let mut d = doc! {
                "id": &x.id,
                "label": &x.label,
                "kind": &x.kind,
                "wt": x.weight_mg,
                "touch": x.touch_bps,
                "fine": x.fine_mg,
            };
            set_opt_bool(&mut d, "ded", x.deduct_stock);
            set_opt_str(&mut d, "com_id", &x.commodity_id);
            Bson::Document(d)
        })
        .collect();
    let groups: Vec<Bson> = b
        .groups
        .iter()
        .map(|g| {
            let mut d = doc! { "id": &g.id, "name": &g.name };
            set_opt_str(&mut d, "notes", &g.notes);
            Bson::Document(d)
        })
        .collect();
    let plan_items: Vec<Bson> = b
        .plan_items
        .iter()
        .map(|it| {
            let mut d = doc! {
                "id": &it.id,
                "p_name": &it.product_name,
                "die": &it.die_name,
                "wt": it.weight_mg,
            };
            set_opt_str(&mut d, "g_id", &it.group_id);
            set_opt_str(&mut d, "pro_id", &it.product_id);
            set_opt_i64(&mut d, "pcs", it.pieces);
            set_opt_str(&mut d, "notes", &it.notes);
            Bson::Document(d)
        })
        .collect();

    let mut d = doc! {
        "_id": &b.id,
        "tid": tid,
        "c": metal_to_bson(&b.metal),
        "code": &b.code,
        "name": &b.name,
        "date": &b.date,
        "status": &b.status,
        "t_touch": b.target_touch_bps,
        "f_touch": if b.fine_touch_bps > 0 { b.fine_touch_bps } else { 10_000 },
        "c_at": BsonDateTime::from_millis(b.created_at.timestamp_millis()),
        "u_at": BsonDateTime::from_millis(b.updated_at.timestamp_millis()),
    };
    set_opt_i64(&mut d, "t_wt", b.target_weight_mg);
    set_opt_i64(&mut d, "post_wt", b.post_melt_mg);
    set_opt_i64(&mut d, "act_t", b.actual_touch_bps);
    set_opt_str(&mut d, "notes", &b.notes);
    set_opt_str(&mut d, "c_by", &b.created_by);
    if !inputs.is_empty() { d.insert("inputs", inputs); }
    if !groups.is_empty() { d.insert("grps", groups); }
    if !plan_items.is_empty() { d.insert("items", plan_items); }
    if is_delete { d.insert("is_delete", true); }
    d
}

fn doc_dt(d: &Document, k: &str) -> DateTime<Utc> {
    d.get_datetime(k)
        .ok()
        .and_then(|dt| DateTime::from_timestamp_millis(dt.timestamp_millis()))
        .unwrap_or_else(Utc::now)
}

pub fn doc_to_batch(d: &Document) -> MeltBatch {
    let inputs = d
        .get_array("inputs")
        .ok()
        .map(|arr| {
            arr.iter()
                .filter_map(Bson::as_document)
                .map(|x| MeltInput {
                    id: x.get_str("id").unwrap_or_default().into(),
                    label: x.get_str("label").unwrap_or_default().into(),
                    kind: x.get_str("kind").unwrap_or("metal").into(),
                    weight_mg: int_of(x, "wt"),
                    touch_bps: int_of(x, "touch"),
                    fine_mg: int_of(x, "fine"),
                    deduct_stock: x.get_bool("ded").unwrap_or(false),
                    commodity_id: x.get_str("com_id").unwrap_or_default().into(),
                })
                .collect()
        })
        .unwrap_or_default();
    let groups = d
        .get_array("grps")
        .ok()
        .map(|arr| {
            arr.iter()
                .filter_map(Bson::as_document)
                .map(|g| MeltGroup {
                    id: g.get_str("id").unwrap_or_default().into(),
                    name: g.get_str("name").unwrap_or_default().into(),
                    notes: g.get_str("notes").unwrap_or_default().into(),
                    ..Default::default()
                })
                .collect()
        })
        .unwrap_or_default();
    let plan_items = d
        .get_array("items")
        .ok()
        .map(|arr| {
            arr.iter()
                .filter_map(Bson::as_document)
                .map(|it| MeltPlanItem {
                    id: it.get_str("id").unwrap_or_default().into(),
                    group_id: it.get_str("g_id").unwrap_or_default().into(),
                    product_id: it.get_str("pro_id").unwrap_or_default().into(),
                    product_name: it.get_str("p_name").unwrap_or_default().into(),
                    die_name: it.get_str("die").unwrap_or_default().into(),
                    weight_mg: int_of(it, "wt"),
                    pieces: int_of(it, "pcs"),
                    notes: it.get_str("notes").unwrap_or_default().into(),
                })
                .collect()
        })
        .unwrap_or_default();
    MeltBatch {
        id: d.get_str("_id").unwrap_or_default().into(),
        metal: metal_from_bson(d.get_str("c").unwrap_or("G")),
        code: d.get_str("code").unwrap_or_default().into(),
        name: d.get_str("name").unwrap_or_default().into(),
        date: d.get_str("date").unwrap_or_default().into(),
        status: d.get_str("status").unwrap_or("planning").into(),
        target_touch_bps: int_of(d, "t_touch"),
        fine_touch_bps: {
            let v = int_of(d, "f_touch");
            if v > 0 { v } else { 10_000 }
        },
        target_weight_mg: int_of(d, "t_wt"),
        post_melt_mg: int_of(d, "post_wt"),
        actual_touch_bps: int_of(d, "act_t"),
        notes: d.get_str("notes").unwrap_or_default().into(),
        inputs,
        groups,
        plan_items,
        created_by: d.get_str("c_by").unwrap_or_default().into(),
        created_at: doc_dt(d, "c_at"),
        updated_at: doc_dt(d, "u_at"),
        calc: MeltCalc::default(),
    }
}

// ---------- Validation & Metal Stock synchronization ----------

fn resolve_precious_metal(co: &Company, requested: Option<&str>) -> Result<String, AppErr> {
    let m = requested
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            if !co.default_metal.is_empty() && !co.is_imitation(&co.default_metal) {
                co.default_metal.clone()
            } else {
                co.metals
                    .iter()
                    .find(|x| x.kind != "imitation")
                    .map(|x| x.name.clone())
                    .unwrap_or_else(|| "Gold".into())
            }
        });
    if !co.known_metal(&m) {
        return Err(AppErr::Biz("Choose a metal from Settings → Metal and weights".into()));
    }
    if co.is_imitation(&m) {
        return Err(AppErr::Biz(format!("{m} has no purity or fine, so it has no melting process")));
    }
    Ok(m)
}

fn clean_batch_fields(b: &mut MeltBatch, before: Option<&MeltBatch>) -> Result<(), AppErr> {
    b.name = b.name.split_whitespace().collect::<Vec<_>>().join(" ");
    if b.name.chars().count() > 120 {
        return Err(AppErr::Biz("Batch name can be up to 120 characters".into()));
    }
    if b.notes.chars().count() > 1500 {
        return Err(AppErr::Biz("Notes can be up to 1,500 characters".into()));
    }
    if b.date.is_empty() {
        b.date = ist_today();
    } else if !valid_day(&b.date) {
        return Err(AppErr::Biz("Enter a valid date (YYYY-MM-DD)".into()));
    }
    if !matches!(b.status.as_str(), "planning" | "melting" | "completed") {
        b.status = "planning".into();
    }
    if b.target_touch_bps < 1 || b.target_touch_bps > 10_000 {
        return Err(AppErr::Biz("Target purity must be between 0.01% and 100%".into()));
    }
    if b.fine_touch_bps == 0 {
        b.fine_touch_bps = 10_000;
    } else if b.fine_touch_bps < 1 || b.fine_touch_bps > 10_000 {
        return Err(AppErr::Biz("Fine purity must be between 0.01% and 100%".into()));
    }
    if b.target_weight_mg < 0 || b.target_weight_mg > MAX_WEIGHT || b.post_melt_mg < 0 || b.post_melt_mg > MAX_WEIGHT {
        return Err(AppErr::Biz("Weights are outside the supported range".into()));
    }
    if b.actual_touch_bps < 0 || b.actual_touch_bps > 10_000 {
        return Err(AppErr::Biz("Actual purity must be between 0% and 100%".into()));
    }
    if b.inputs.len() > MAX_INPUTS {
        return Err(AppErr::Biz(format!("Up to {MAX_INPUTS} melting weight rows per batch")));
    }
    if b.groups.len() > MAX_GROUPS {
        return Err(AppErr::Biz(format!("Up to {MAX_GROUPS} groups per batch")));
    }
    if b.plan_items.len() > MAX_PLAN_ITEMS {
        return Err(AppErr::Biz(format!("Up to {MAX_PLAN_ITEMS} planning rows per batch")));
    }

    let old_com: FxHashMap<&str, &str> = before
        .map(|prev| {
            prev.inputs
                .iter()
                .filter(|x| !x.commodity_id.is_empty())
                .map(|x| (x.id.as_str(), x.commodity_id.as_str()))
                .collect()
        })
        .unwrap_or_default();

    // Deduplicate client-supplied row IDs so stock links never collide.
    let mut seen_in_ids: FxHashMap<String, ()> = FxHashMap::default();
    for inp in &mut b.inputs {
        if inp.id.trim().is_empty() || inp.id.len() > 64 || seen_in_ids.contains_key(&inp.id) {
            inp.id = new_uuid();
        }
        seen_in_ids.insert(inp.id.clone(), ());
        inp.label = inp.label.split_whitespace().collect::<Vec<_>>().join(" ");
        if inp.label.chars().count() > 100 {
            return Err(AppErr::Biz("Weight row label can be up to 100 characters".into()));
        }
        match inp.kind.as_str() {
            "fine" => {
                if inp.touch_bps == 0 {
                    inp.touch_bps = b.fine_touch_bps;
                }
            }
            "alloy" => {
                inp.touch_bps = 0;
                inp.deduct_stock = false;
            }
            _ => {
                inp.kind = "metal".into();
                inp.deduct_stock = false;
            }
        }
        if inp.weight_mg < 0 || inp.weight_mg > MAX_WEIGHT || inp.touch_bps < 0 || inp.touch_bps > 10_000 {
            return Err(AppErr::Biz("Each melting row needs a valid weight and purity (0–100%)".into()));
        }
        inp.fine_mg = if inp.kind == "alloy" {
            0
        } else {
            half_away(inp.weight_mg.saturating_mul(inp.touch_bps), 10_000)
        };
        if let Some(&cid) = old_com.get(inp.id.as_str()) {
            inp.commodity_id = cid.to_string();
        } else {
            inp.commodity_id.clear();
        }
    }

    let mut group_ids: FxHashMap<String, ()> = FxHashMap::default();
    for g in &mut b.groups {
        if g.id.trim().is_empty() || g.id.len() > 64 || group_ids.contains_key(&g.id) {
            g.id = new_uuid();
        }
        g.name = title_words(&g.name);
        if g.name.is_empty() || g.name.chars().count() > 80 {
            return Err(AppErr::Biz("Each planning group needs a name (1–80 characters)".into()));
        }
        if g.notes.chars().count() > 300 {
            return Err(AppErr::Biz("Group notes can be up to 300 characters".into()));
        }
        group_ids.insert(g.id.clone(), ());
    }

    let mut seen_item_ids: FxHashMap<String, ()> = FxHashMap::default();
    for it in &mut b.plan_items {
        if it.id.trim().is_empty() || it.id.len() > 64 || seen_item_ids.contains_key(&it.id) {
            it.id = new_uuid();
        }
        seen_item_ids.insert(it.id.clone(), ());
        if it.product_id.len() > 64 {
            it.product_id.clear();
        }
        it.product_name = title_words(&it.product_name);
        it.die_name = it.die_name.split_whitespace().collect::<Vec<_>>().join(" ");
        it.notes = it.notes.trim().to_string();
        if !it.group_id.is_empty() && !group_ids.contains_key(&it.group_id) {
            it.group_id.clear();
        }
        if it.product_name.is_empty() && it.die_name.is_empty() {
            return Err(AppErr::Biz("Each planning row needs a product name or die/dias size".into()));
        }
        if it.product_name.chars().count() > 120 || it.die_name.chars().count() > 80 || it.notes.chars().count() > 300 {
            return Err(AppErr::Biz("Planning row text is too long".into()));
        }
        if it.weight_mg < 0 || it.weight_mg > MAX_WEIGHT || it.pieces < 0 || it.pieces > 1_000_000 {
            return Err(AppErr::Biz("Planning weight and pieces must be valid".into()));
        }
    }
    Ok(())
}

/// Atomically reconciles linked `commodities` entries and company fine stock when fine inputs change.
async fn sync_fine_stock(
    state: &AppState,
    tid: &str,
    batch: &mut MeltBatch,
    before: Option<&MeltBatch>,
) -> Result<bool, AppErr> {
    let mut old_by_id: FxHashMap<String, (String, i64)> = FxHashMap::default();
    if let Some(prev) = before {
        for inp in &prev.inputs {
            if !inp.commodity_id.is_empty() {
                old_by_id.insert(inp.id.clone(), (inp.commodity_id.clone(), if inp.deduct_stock { inp.fine_mg } else { 0 }));
            }
        }
    }

    let mut old_total = 0i64;
    let mut new_total = 0i64;
    for (_, prev_mg) in old_by_id.values() {
        old_total += *prev_mg;
    }
    for inp in &batch.inputs {
        if inp.deduct_stock && inp.kind != "alloy" {
            new_total += inp.fine_mg;
        }
    }
    let net_stock_delta = old_total - new_total; // negative means deducting MORE from stock

    if net_stock_delta != 0 {
        let res = state.db.move_metal(tid, &batch.metal, net_stock_delta, &state.auth).await?;
        if res.is_none() {
            let co = load_company_fresh(&state.db, &state.auth, tid).await?;
            return Err(AppErr::Biz(format!(
                "Only {} of fine {} is in metal stock, less than the {} needed",
                grams_label(co.stock_mg(&batch.metal)),
                batch.metal,
                grams_label(-net_stock_delta)
            )));
        }
    }

    let mut stock_changed = net_stock_delta != 0;
    let mut kept_com_ids = FxHashMap::default();
    let now = bson_now_ms();
    let b_id = batch.id.clone();
    let b_code = batch.code.clone();
    let b_name = batch.name.clone();
    let b_metal = batch.metal.clone();
    let b_date = batch.date.clone();

    for inp in &mut batch.inputs {
        let want_mg = if inp.deduct_stock && inp.kind != "alloy" { inp.fine_mg } else { 0 };
        let prev = old_by_id.get(&inp.id).cloned();
        let make_lbl = |row_label: &str| {
            let base = if row_label.is_empty() { "Melting Fine" } else { row_label };
            format!("{base} · {b_code}")
        };
        let make_note = |row: &MeltInput| {
            format!(
                "Auto-deducted for Melting Process {}{} ({} @ {} purity)",
                b_code,
                if b_name.is_empty() { String::new() } else { format!(" · {b_name}") },
                grams_label(row.weight_mg),
                touch_label(row.touch_bps)
            )
        };
        match (want_mg > 0, prev) {
            (true, Some((cid, prev_mg))) if !cid.is_empty() => {
                kept_com_ids.insert(inp.id.clone(), ());
                inp.commodity_id = cid.clone();
                if prev_mg != want_mg || before.is_some_and(|p| p.date != b_date) {
                    let lbl = make_lbl(&inp.label);
                    let note = make_note(inp);
                    let _ = state
                        .db
                        .update_doc_with(&state.db.main_db, "commodities", &cid, |old| {
                            if old.get_str("tid").ok() != Some(tid) {
                                return Ok(None);
                            }
                            let mut next = old.clone();
                            next.insert("name", &lbl);
                            next.insert("wt", want_mg);
                            next.insert("date", &b_date);
                            next.insert("notes", &note);
                            next.insert("u_at", now);
                            next.remove("is_delete");
                            Ok(Some((next, ())))
                        })
                        .await?;
                    stock_changed = true;
                }
            }
            (true, _) => {
                let cid = new_uuid();
                let cdoc = doc! {
                    "_id": &cid,
                    "tid": tid,
                    "code": code_of("COM", &cid),
                    "c": metal_to_bson(&b_metal),
                    "name": make_lbl(&inp.label),
                    "dir": "out",
                    "wt": want_mg,
                    "purity": touch_label(inp.touch_bps),
                    "date": &b_date,
                    "status": "active",
                    "notes": make_note(inp),
                    "melt_id": &b_id,
                    "c_at": now,
                    "u_at": now,
                };
                state.db.insert_doc(&state.db.main_db, "commodities", &cid, &cdoc).await?;
                inp.commodity_id = cid;
                stock_changed = true;
            }
            (false, Some((cid, _))) => {
                if !cid.is_empty() {
                    let _ = soft_delete_commodity(state, tid, &cid).await;
                    stock_changed = true;
                }
                inp.commodity_id.clear();
            }
            (false, None) => {
                inp.commodity_id.clear();
            }
        }
    }

    // Soft-delete any commodity rows whose fine inputs were removed from the batch.
    for (inp_id, (cid, _)) in old_by_id {
        if !cid.is_empty() && !kept_com_ids.contains_key(&inp_id) && !batch.inputs.iter().any(|x| x.commodity_id == cid) {
            let _ = soft_delete_commodity(state, tid, &cid).await;
            stock_changed = true;
        }
    }
    Ok(stock_changed)
}

async fn soft_delete_commodity(state: &AppState, tid: &str, cid: &str) -> Result<(), AppErr> {
    let now = bson_now_ms();
    let _ = state
        .db
        .update_doc_with(&state.db.main_db, "commodities", cid, |old| {
            if old.get_str("tid").ok() != Some(tid) || old.get_bool("is_delete").unwrap_or(false) {
                return Ok(None);
            }
            let mut next = old.clone();
            next.insert("is_delete", true);
            next.insert("d_at", now);
            next.insert("u_at", now);
            Ok(Some((next, ())))
        })
        .await?;
    Ok(())
}

fn sug_cache_key(db: &str, tid: &str, metal: &str) -> String {
    format!("annexprime:{db}:melt_sug:{tid}:{}", urlencoding::encode(metal))
}

async fn invalidate_sug(state: &AppState, tid: &str, metal: &str) {
    state.bulk.del(&sug_cache_key(&state.db.main_db, tid, metal)).await;
}

// ---------- Suggestion Mode Engine ----------

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DieStat {
    die_name: String,
    count: usize,
    total_weight_mg: i64,
    avg_weight_mg: i64,
    avg_pieces: i64,
    last_date: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProductDieSug {
    product_name: String,
    product_id: String,
    total_uses: usize,
    dies: Vec<DieStat>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DieProductItem {
    product_name: String,
    product_id: String,
    count: usize,
    avg_weight_mg: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DieProductSug {
    die_name: String,
    total_uses: usize,
    products: Vec<DieProductItem>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SuggestedGroupItem {
    product_id: String,
    product_name: String,
    die_name: String,
    avg_weight_mg: i64,
    avg_pieces: i64,
    count: usize,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SuggestedGroup {
    name: String,
    source: String, // "group" | "pair"
    count: usize,
    total_avg_weight_mg: i64,
    last_date: String,
    items: Vec<SuggestedGroupItem>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TouchStat {
    touch_bps: i64,
    count: usize,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProductChoice {
    id: String,
    name: String,
    code: String,
}

/// One melting that was weighed before and after: what went in and how much more or less came out. The page judges a
/// difference by the ones before it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WeighedMelt {
    id: String,
    code: String,
    name: String,
    date: String,
    input_mg: i64,
    diff_mg: i64, // weight after melting less the input (negative = loss)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MeltSuggestions {
    batches_analyzed: usize,
    product_dies: Vec<ProductDieSug>,
    die_products: Vec<DieProductSug>,
    groups: Vec<SuggestedGroup>,
    dies: Vec<String>,
    touches: Vec<TouchStat>,
    products: Vec<ProductChoice>,
    /// The meltings weighed before and after, newest first. A copy kept by an older version lacks it, does not parse, and
    /// is made anew.
    weighed: Vec<WeighedMelt>,
}

async fn load_suggestions_cached(state: &AppState, tid: &str, metal: &str) -> Result<MeltSuggestions, AppErr> {
    let key = sug_cache_key(&state.db.main_db, tid, metal);
    if state.redis.enabled {
        if let Ok(Some(raw)) = state.bulk.get_bytes(&key).await {
            if let Ok(sug) = serde_json::from_slice::<MeltSuggestions>(&raw) {
                return Ok(sug);
            }
        }
    }

    let c_lo = encode_str_key(metal_to_bson(metal));
    let c_hi = successor(&c_lo);
    let (batch_docs, prod_docs) = tokio::try_join!(
        state.db.query_idx_docs(
            &state.db.main_db,
            "melting",
            "tid_1_c_1_date_-1_c_at_-1__id_-1",
            encode_str_key(tid),
            Some(c_lo),
            c_hi,
            false,
            false,
            Some(500),
        ),
        crate::general::pages::list(state, tid, "products"),
    )?;

    let m_bson = metal_to_bson(metal);
    let mut products: Vec<ProductChoice> = prod_docs
        .into_iter()
        .filter(|d| d.get_str("c").is_ok_and(|c| c == m_bson || metal_from_bson(c).eq_ignore_ascii_case(metal)))
        .map(|d| ProductChoice {
            id: d.get_str("_id").unwrap_or_default().into(),
            name: d.get_str("name").unwrap_or_default().into(),
            code: d.get_str("code").unwrap_or_default().into(),
        })
        .collect();
    products.sort_by_key(|a| a.name.to_lowercase());

    let mut analyzed = 0usize;
    let mut weighed: Vec<WeighedMelt> = Vec::new();
    let mut prod_die: FxHashMap<String, (String, String, FxHashMap<String, (String, usize, i64, i64, String)>)> = FxHashMap::default();
    let mut die_prod: FxHashMap<String, (String, FxHashMap<String, (String, String, usize, i64)>)> = FxHashMap::default();
    let mut die_counts: FxHashMap<String, (String, usize)> = FxHashMap::default();
    let mut touch_counts: FxHashMap<i64, usize> = FxHashMap::default();
    // Group history keyed by lowercase group name.
    let mut grp_hist: FxHashMap<String, (String, usize, String, FxHashMap<(String, String), (String, String, String, usize, i64, i64)>)> = FxHashMap::default();

    for (d, _) in batch_docs {
        if d.get_bool("is_delete").unwrap_or(false) {
            continue;
        }
        let b = doc_to_batch(&d);
        analyzed += 1;
        // Without either of the two weights there is no difference to learn from.
        let input_mg: i64 = b.inputs.iter().map(|x| x.weight_mg).sum();
        if b.post_melt_mg > 0 && input_mg > 0 {
            weighed.push(WeighedMelt {
                id: b.id.clone(),
                code: b.code.clone(),
                name: b.name.clone(),
                date: b.date.clone(),
                input_mg,
                diff_mg: b.post_melt_mg - input_mg,
            });
        }
        if b.target_touch_bps > 0 {
            *touch_counts.entry(b.target_touch_bps).or_insert(0) += 1;
        }
        let gname_by_id: FxHashMap<&str, &str> = b
            .groups
            .iter()
            .map(|g| (g.id.as_str(), g.name.as_str()))
            .collect();

        let mut seen_groups_in_batch: FxHashMap<String, ()> = FxHashMap::default();
        for it in &b.plan_items {
            let p_disp = it.product_name.trim();
            let d_disp = it.die_name.trim();
            let p_key = p_disp.to_lowercase();
            let d_key = d_disp.to_lowercase();

            if !d_key.is_empty() {
                let dc = die_counts.entry(d_key.clone()).or_insert_with(|| (d_disp.to_string(), 0));
                dc.1 += 1;
            }
            if !p_key.is_empty() && !d_key.is_empty() {
                let pd = prod_die.entry(p_key.clone()).or_insert_with(|| (p_disp.to_string(), it.product_id.clone(), FxHashMap::default()));
                if pd.1.is_empty() && !it.product_id.is_empty() {
                    pd.1 = it.product_id.clone();
                }
                let ds = pd.2.entry(d_key.clone()).or_insert_with(|| (d_disp.to_string(), 0, 0, 0, String::new()));
                ds.1 += 1;
                ds.2 = ds.2.saturating_add(it.weight_mg);
                ds.3 = ds.3.saturating_add(it.pieces);
                if b.date > ds.4 { ds.4 = b.date.clone(); }

                let dp = die_prod.entry(d_key.clone()).or_insert_with(|| (d_disp.to_string(), FxHashMap::default()));
                let ps = dp.1.entry(p_key.clone()).or_insert_with(|| (p_disp.to_string(), it.product_id.clone(), 0, 0));
                ps.2 += 1;
                ps.3 = ps.3.saturating_add(it.weight_mg);
            }

            if let Some(&gn) = gname_by_id.get(it.group_id.as_str()) {
                let gkey = gn.to_lowercase();
                if !gkey.is_empty() {
                    let gh = grp_hist.entry(gkey.clone()).or_insert_with(|| (gn.to_string(), 0, String::new(), FxHashMap::default()));
                    if seen_groups_in_batch.insert(gkey, ()).is_none() {
                        gh.1 += 1;
                    }
                    if b.date > gh.2 { gh.2 = b.date.clone(); }
                    let mk = (p_key.clone(), d_key.clone());
                    let mi = gh.3.entry(mk).or_insert_with(|| (it.product_id.clone(), p_disp.to_string(), d_disp.to_string(), 0, 0, 0));
                    if mi.0.is_empty() && !it.product_id.is_empty() { mi.0 = it.product_id.clone(); }
                    mi.3 += 1;
                    mi.4 = mi.4.saturating_add(it.weight_mg);
                    mi.5 = mi.5.saturating_add(it.pieces);
                }
            }
        }
    }

    let mut product_dies: Vec<ProductDieSug> = prod_die
        .into_iter()
        .map(|(_, (pname, pid, dies_map))| {
            let mut dies: Vec<DieStat> = dies_map
                .into_values()
                .map(|(dn, cnt, tot_wt, tot_pcs, last_date)| DieStat {
                    die_name: dn,
                    count: cnt,
                    total_weight_mg: tot_wt,
                    avg_weight_mg: if cnt > 0 { tot_wt / cnt as i64 } else { 0 },
                    avg_pieces: if cnt > 0 { tot_pcs / cnt as i64 } else { 0 },
                    last_date,
                })
                .collect();
            dies.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| b.total_weight_mg.cmp(&a.total_weight_mg)));
            let total_uses = dies.iter().map(|x| x.count).sum();
            dies.truncate(12);
            ProductDieSug { product_name: pname, product_id: pid, total_uses, dies }
        })
        .collect();
    product_dies.sort_by_key(|d| std::cmp::Reverse(d.total_uses));

    let mut die_products: Vec<DieProductSug> = die_prod
        .into_iter()
        .map(|(_, (dname, pmap))| {
            let mut prods: Vec<DieProductItem> = pmap
                .into_values()
                .map(|(pn, pid, cnt, tot_wt)| DieProductItem {
                    product_name: pn,
                    product_id: pid,
                    count: cnt,
                    avg_weight_mg: if cnt > 0 { tot_wt / cnt as i64 } else { 0 },
                })
                .collect();
            prods.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| b.avg_weight_mg.cmp(&a.avg_weight_mg)));
            let total_uses = prods.iter().map(|x| x.count).sum();
            prods.truncate(12);
            DieProductSug { die_name: dname, total_uses, products: prods }
        })
        .collect();
    die_products.sort_by_key(|d| std::cmp::Reverse(d.total_uses));

    let mut groups: Vec<SuggestedGroup> = grp_hist
        .into_values()
        .map(|(gname, cnt, last_date, mmap)| {
            let mut items: Vec<SuggestedGroupItem> = mmap
                .into_values()
                .map(|(pid, pn, dn, icnt, tot_wt, tot_pcs)| SuggestedGroupItem {
                    product_id: pid,
                    product_name: pn,
                    die_name: dn,
                    avg_weight_mg: if icnt > 0 { tot_wt / icnt as i64 } else { 0 },
                    avg_pieces: if icnt > 0 { tot_pcs / icnt as i64 } else { 0 },
                    count: icnt,
                })
                .collect();
            items.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| b.avg_weight_mg.cmp(&a.avg_weight_mg)));
            items.truncate(30);
            let total_avg_weight_mg = items.iter().map(|x| x.avg_weight_mg).sum();
            SuggestedGroup { name: gname, source: "group".into(), count: cnt, total_avg_weight_mg, last_date, items }
        })
        .collect();

    // Also add smart auto-grouped suggestions by product → its most used dies.
    for pd in product_dies.iter().take(15) {
        if pd.dies.is_empty() {
            continue;
        }
        let gname = format!("{} (Top Dies)", pd.product_name);
        if groups.iter().any(|g| g.name.eq_ignore_ascii_case(&gname)) {
            continue;
        }
        let items: Vec<SuggestedGroupItem> = pd
            .dies
            .iter()
            .take(5)
            .map(|ds| SuggestedGroupItem {
                product_id: pd.product_id.clone(),
                product_name: pd.product_name.clone(),
                die_name: ds.die_name.clone(),
                avg_weight_mg: ds.avg_weight_mg,
                avg_pieces: ds.avg_pieces,
                count: ds.count,
            })
            .collect();
        let total_avg_weight_mg = items.iter().map(|x| x.avg_weight_mg).sum();
        let last_date = pd.dies.first().map(|x| x.last_date.clone()).unwrap_or_default();
        groups.push(SuggestedGroup {
            name: gname,
            source: "pair".into(),
            count: pd.total_uses,
            total_avg_weight_mg,
            last_date,
            items,
        });
    }
    groups.sort_by(|a, b| {
        let sa = u8::from(a.source == "group");
        let sb = u8::from(b.source == "group");
        sb.cmp(&sa)
            .then_with(|| b.count.cmp(&a.count))
            .then_with(|| b.last_date.cmp(&a.last_date))
    });
    groups.truncate(40);

    let mut dies_vec: Vec<(String, usize)> = die_counts.into_values().collect();
    dies_vec.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let dies: Vec<String> = dies_vec.into_iter().take(100).map(|(n, _)| n).collect();

    let mut touches: Vec<TouchStat> = touch_counts
        .into_iter()
        .map(|(touch_bps, count)| TouchStat { touch_bps, count })
        .collect();
    touches.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| b.touch_bps.cmp(&a.touch_bps)));
    if touches.is_empty() {
        let defaults: &[i64] = if metal.eq_ignore_ascii_case("Silver") {
            &[9250, 8350, 8000, 7500, 7000, 5500]
        } else {
            &[9160, 8330, 7500, 6250, 5850, 9950]
        };
        touches = defaults.iter().map(|&t| TouchStat { touch_bps: t, count: 0 }).collect();
    }

    let out = MeltSuggestions {
        batches_analyzed: analyzed,
        product_dies,
        die_products,
        groups,
        dies,
        touches,
        products,
        weighed,
    };
    if state.redis.enabled {
        if let Ok(raw) = serde_json::to_vec(&out) {
            let _ = state.bulk.set_bytes_ex(&key, &raw, SUG_TTL_SECS).await;
        }
    }
    Ok(out)
}

// ---------- Auth helper ----------

async fn auth_melting(
    state: &AppState,
    method: &Method,
    headers: &HeaderMap,
    write: bool,
) -> Result<AuthedActor, Response> {
    let actor = authenticate_actor(headers, &state.db, &state.redis, &state.auth).await?;
    enforce_csrf(method, headers, &actor)?;
    enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await?;
    enforce_plan(&actor, "", &state.db, &state.redis, &state.auth).await?;
    if write {
        require_write(&actor, "commodities")?;
    } else {
        require_read(&actor, "commodities")?;
    }
    Ok(actor)
}

// ---------- HTTP Handlers ----------

/// lots is the collection of melting batches, for what docdb does not do: a list in order of three fields, a search, and
/// sums.
fn lots(state: &AppState) -> crate::db::Collection {
    crate::db::Client::new(state.db.mongo.clone(), &state.cfg.database).database(&state.cfg.database).collection("melting")
}

/// after_lot matches the batches that come after the one a cursor names, in the list's order: newest day first, on a day
/// the one made last first. The day stands outside the choice too, so the index is entered at it.
fn after_lot(cursor: &str) -> Result<Document, AppErr> {
    let wrong = || AppErr::Biz("The list moved on; reload it".into());
    let mut parts = cursor.splitn(3, '.');
    let (Some(day), Some(at), Some(id)) = (parts.next(), parts.next(), parts.next()) else { return Err(wrong()) };
    let at: i64 = at.parse().map_err(|_| wrong())?;
    if !valid_day(day) || id.is_empty() || id.len() > 64 {
        return Err(wrong());
    }
    let at = BsonDateTime::from_millis(at);
    Ok(doc! {"date": {"$lte": day}, "$or": [
        {"date": {"$lt": day}},
        {"date": day, "c_at": {"$lt": at}},
        {"date": day, "c_at": at, "_id": {"$lt": id}},
    ]})
}

/// holding matches the batches that hold every word of a search, each in any of their texts: the code, the name, the
/// notes, a group, a product or a die.
fn holding(q: &str) -> Option<Bson> {
    const FIELDS: [&str; 6] = ["code", "name", "notes", "grps.name", "items.p_name", "items.die"];
    let mut words = search_words(q);
    if words.is_empty() && !q.is_empty() {
        words.push(q.to_string());
    }
    let each: Vec<Bson> = words
        .iter()
        .map(|w| {
            let has = doc! {"$regex": regex::escape(w), "$options": "i"};
            Bson::Document(doc! {"$or": FIELDS.iter().map(|f| Bson::Document(doc! {*f: has.clone()})).collect::<Vec<_>>()})
        })
        .collect();
    (!each.is_empty()).then_some(Bson::Array(each))
}

/// MeltSums is what the list says about all of a metal's batches: how many there are of each status, the fine they took
/// from stock, and of those weighed before and after, what went in and what was lost.
#[derive(Default)]
struct MeltSums {
    planning: i64,
    melting: i64,
    completed: i64,
    fine_mg: i64,
    weighed_mg: i64,
    loss_mg: i64,
}

/// sums adds up the batches a filter matches, in the database: the page is sent a few of them, and never the rest to count.
/// The fine and the loss are counted as compute_calc does for one batch.
async fn sums(state: &AppState, filter: Document) -> Result<MeltSums, AppErr> {
    let both = doc! {"$and": [{"$gt": ["$in", 0]}, {"$gt": ["$post", 0]}]};
    let rows = lots(state)
        .aggregate(vec![
            doc! {"$match": filter},
            doc! {"$project": {
                "status": 1,
                "in": {"$sum": "$inputs.wt"},
                "post": {"$ifNull": ["$post_wt", 0]},
                "fine": {"$sum": {"$map": {"input": {"$ifNull": ["$inputs", []]}, "as": "x", "in": {"$cond": [{"$and": [{"$eq": ["$$x.ded", true]}, {"$ne": ["$$x.kind", "alloy"]}]}, "$$x.fine", 0]}}}},
            }},
            doc! {"$group": {
                "_id": "$status",
                "n": {"$sum": 1},
                "fine": {"$sum": "$fine"},
                "in": {"$sum": {"$cond": [both.clone(), "$in", 0]}},
                "loss": {"$sum": {"$cond": [both, {"$max": [0, {"$subtract": ["$in", "$post"]}]}, 0]}},
            }},
        ])
        .await
        .map_err(|e| AppErr::Internal(e.into()))?;
    let mut out = MeltSums::default();
    for d in rows {
        let n = int_of(&d, "n");
        match d.get_str("_id").unwrap_or("planning") {
            "completed" => out.completed += n,
            "melting" => out.melting += n,
            _ => out.planning += n,
        }
        out.fine_mg += int_of(&d, "fine");
        out.weighed_mg += int_of(&d, "in");
        out.loss_mg += int_of(&d, "loss");
    }
    Ok(out)
}

/// GET /api/melting?metal=&status=&q=&limit=&after= lists a metal's batches, newest first, 15 at a time: next is where the
/// following ones start, empty at the end. The first page says how many there are of each status (of the ones the search
/// finds, when there is one) and, without a search, what all of them come to.
pub async fn list_melting(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<MeltListQuery>,
) -> Response {
    let actor = match auth_melting(&state, &Method::GET, &headers, false).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    // Up to five hundred batches with all their pieces, or the company's products and dies: heavy reads, few at a time.
    let _seat = match crate::general::guard::old_seat().await { Ok(s) => s, Err(r) => return r };
    match list_melting_inner(&state, &actor.tenant_id, q).await {
        Ok(bytes) => ok_json_bytes(StatusCode::OK, bytes),
        Err(e) => e.into_response("list_melting"),
    }
}

async fn list_melting_inner(state: &AppState, tid: &str, q: MeltListQuery) -> Result<Vec<u8>, AppErr> {
    let co = load_company_fresh(&state.db, &state.auth, tid).await?;
    let metal = resolve_precious_metal(&co, q.metal.as_deref())?;
    let stock_mg = co.stock_mg(&metal);
    let limit = q.limit.unwrap_or(LIST_PAGE).clamp(1, LIST_MOST);
    let status = q.status.as_deref().unwrap_or("").trim();
    let after = q.after.as_deref().unwrap_or("").trim();
    let text: String = q.q.as_deref().unwrap_or("").trim().chars().take(100).collect();

    let whole = doc! {"tid": tid, "c": metal_to_bson(&metal), "is_delete": {"$ne": true}};
    let mut found = whole.clone();
    let holds = holding(&text);
    if let Some(words) = &holds {
        found.insert("$and", words.clone());
    }
    let mut page = found.clone();
    if !status.is_empty() && status != "all" {
        page.insert("status", status);
    }
    if !after.is_empty() {
        page.extend(after_lot(after)?);
    }
    // One more than is shown says whether there are others after them.
    let opts = FindOpts::new().sort(doc! {"date": -1, "c_at": -1, "_id": -1}).limit(limit + 1);
    let read = async { lots(state).find(page, opts).await.map_err(|e| AppErr::Internal(e.into())) };
    let count = async {
        if after.is_empty() { sums(state, found).await.map(Some) } else { Ok(None) }
    };
    let (mut docs, counted) = tokio::try_join!(read, count)?;
    let more = docs.len() as i64 > limit;
    docs.truncate(limit as usize);
    let batches: Vec<MeltBatch> = docs
        .iter()
        .map(|d| {
            let mut b = doc_to_batch(d);
            compute_calc(&mut b, stock_mg);
            b
        })
        .collect();
    let next = batches.last().filter(|_| more).map(|b| format!("{}.{}.{}", b.date, b.created_at.timestamp_millis(), b.id)).unwrap_or_default();

    let mut payload = serde_json::json!({
        "message": format!("{} melting batches", batches.len()),
        "data": batches,
        "next": next,
        "availableStockMg": stock_mg,
        "metal": metal,
    });
    if let Some(n) = counted {
        payload["counts"] = serde_json::json!({
            "all": n.planning + n.melting + n.completed,
            "planning": n.planning,
            "melting": n.melting,
            "completed": n.completed,
        });
        if holds.is_none() {
            payload["summary"] = serde_json::json!({
                "active": n.planning + n.melting,
                "totalLossMg": n.loss_mg,
                "weighedMg": n.weighed_mg,
                "totalFineUsedMg": n.fine_mg,
            });
        }
    }
    serde_json::to_vec(&payload).map_err(|e| AppErr::Internal(e.into()))
}

/// GET /api/melting/suggestions?metal=&q=&product=&die=&limit=
pub async fn melting_suggestions(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<MeltSugQuery>,
) -> Response {
    let actor = match auth_melting(&state, &Method::GET, &headers, false).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    let _seat = match crate::general::guard::old_seat().await { Ok(s) => s, Err(r) => return r };
    match melting_suggestions_inner(&state, &actor, q).await {
        Ok(v) => ok_val(StatusCode::OK, "Suggestions", v),
        Err(e) => e.into_response("melting_suggestions"),
    }
}

async fn melting_suggestions_inner(state: &AppState, actor: &AuthedActor, q: MeltSugQuery) -> Result<MeltSuggestions, AppErr> {
    let tid = &actor.tenant_id;
    let co = load_company(&state.db, &state.auth, tid).await?;
    let metal = resolve_precious_metal(&co, q.metal.as_deref())?;
    let mut sug = load_suggestions_cached(state, tid, &metal).await?;
    // The company's product list is for people who may read products; the kept copy is everybody's.
    if !can_read(&actor.role, "products") {
        sug.products.clear();
    }
    let limit = q.limit.unwrap_or(20).clamp(1, 50);
    let prod_q = q.product.as_deref().unwrap_or("").trim().to_lowercase();
    let die_q = q.die.as_deref().unwrap_or("").trim().to_lowercase();
    let text_q = q.q.as_deref().unwrap_or("").trim().to_lowercase();

    if !prod_q.is_empty() {
        sug.product_dies.retain(|p| p.product_name.to_lowercase().contains(&prod_q));
        sug.groups.retain(|g| {
            g.name.to_lowercase().contains(&prod_q)
                || g.items.iter().any(|it| it.product_name.to_lowercase().contains(&prod_q))
        });
    }
    if !die_q.is_empty() {
        sug.die_products.retain(|d| d.die_name.to_lowercase().contains(&die_q));
        sug.groups.retain(|g| {
            g.name.to_lowercase().contains(&die_q)
                || g.items.iter().any(|it| it.die_name.to_lowercase().contains(&die_q))
        });
    }
    if !text_q.is_empty() {
        sug.groups.retain(|g| {
            g.name.to_lowercase().contains(&text_q)
                || g.items.iter().any(|it| {
                    it.product_name.to_lowercase().contains(&text_q)
                        || it.die_name.to_lowercase().contains(&text_q)
                })
        });
        sug.dies.retain(|d| d.to_lowercase().contains(&text_q));
        sug.products.retain(|p| p.name.to_lowercase().contains(&text_q) || p.code.to_lowercase().contains(&text_q));
    }
    sug.product_dies.truncate(limit);
    sug.die_products.truncate(limit);
    sug.groups.truncate(limit);
    Ok(sug)
}

/// GET /api/melting/:id
pub async fn get_melting(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let actor = match auth_melting(&state, &Method::GET, &headers, false).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    match get_melting_inner(&state, &actor.tenant_id, &id).await {
        Ok(b) => ok_val(StatusCode::OK, "Melting batch", b),
        Err(e) => e.into_response("get_melting"),
    }
}

async fn get_melting_inner(state: &AppState, tid: &str, id: &str) -> Result<MeltBatch, AppErr> {
    let Some((doc, _)) = state.db.get_doc(&state.db.main_db, "melting", id).await? else {
        return Err(AppErr::NotFound("Melting batch not found".into()));
    };
    if doc.get_str("tid").ok() != Some(tid) || doc.get_bool("is_delete").unwrap_or(false) {
        return Err(AppErr::NotFound("Melting batch not found".into()));
    }
    let mut b = doc_to_batch(&doc);
    let co = load_company_fresh(&state.db, &state.auth, tid).await?;
    let stk = co.stock_mg(&b.metal);
    compute_calc(&mut b, stk);
    Ok(b)
}

/// POST /api/melting
pub async fn create_melting(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<MeltSaveBody>,
) -> Response {
    let actor = match auth_melting(&state, &Method::POST, &headers, true).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    let tab = tab_header(&headers);
    match create_melting_inner(&state, &actor, body, &tab).await {
        Ok(b) => ok_val(StatusCode::CREATED, &format!("Melting batch {} created", b.code), b),
        Err(e) => e.into_response("create_melting"),
    }
}

async fn create_melting_inner(state: &AppState, actor: &AuthedActor, body: MeltSaveBody, tab: &str) -> Result<MeltBatch, AppErr> {
    let tid = &actor.tenant_id;
    let co = load_company_fresh(&state.db, &state.auth, tid).await?;
    let metal = resolve_precious_metal(&co, body.metal.as_deref())?;
    let id = new_uuid();
    let now = Utc::now();
    let now = DateTime::from_timestamp_millis(now.timestamp_millis()).unwrap_or(now);

    let mut b = MeltBatch {
        id: id.clone(),
        metal: metal.clone(),
        code: code_of("MLT", &id),
        name: body.name.unwrap_or_default(),
        date: body.date.unwrap_or_else(ist_today),
        status: body.status.unwrap_or_else(|| "planning".into()),
        target_touch_bps: body.target_touch_bps.unwrap_or(9160),
        fine_touch_bps: body.fine_touch_bps.unwrap_or(10_000),
        target_weight_mg: body.target_weight_mg.unwrap_or(0),
        post_melt_mg: body.post_melt_mg.unwrap_or(0),
        actual_touch_bps: body.actual_touch_bps.unwrap_or(0),
        notes: body.notes.unwrap_or_default(),
        inputs: body.inputs.unwrap_or_default(),
        groups: body.groups.unwrap_or_default(),
        plan_items: body.plan_items.unwrap_or_default(),
        created_by: actor.user_id.clone(),
        created_at: now,
        updated_at: now,
        calc: MeltCalc::default(),
    };
    clean_batch_fields(&mut b, None)?;

    // The batch and the metal stock it takes are saved together or not at all.
    let (mut b, stock_changed) = crate::ops::tx(|| async {
        let mut b = b.clone();
        let stock_changed = sync_fine_stock(state, tid, &mut b, None).await?;
        let doc = batch_to_doc(&b, tid, false);
        state.db.insert_doc(&state.db.main_db, "melting", &b.id, &doc).await?;
        Ok((b, stock_changed))
    })
    .await?;
    invalidate_sug(state, tid, &metal).await;
    let new_stock = if stock_changed {
        load_company_fresh(&state.db, &state.auth, tid).await.map(|c| c.stock_mg(&metal)).unwrap_or(co.stock_mg(&metal))
    } else {
        co.stock_mg(&metal)
    };
    compute_calc(&mut b, new_stock);
    state.redis.publish_changed(tid, if stock_changed { "records" } else { "melting" }, tab, stock_changed);
    spawn_audit(&state.db, actor, "created melting batch", "melting", &b.id, &format!("{} {}", b.code, b.name), "POST", "/api/melting", None::<&MeltBatch>, Some(&b));
    Ok(b)
}

/// PATCH /api/melting/:id
pub async fn update_melting(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<MeltSaveBody>,
) -> Response {
    let actor = match auth_melting(&state, &Method::PATCH, &headers, true).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    let tab = tab_header(&headers);
    match update_melting_inner(&state, &actor, &id, body, &tab).await {
        Ok(b) => ok_val(StatusCode::OK, &format!("Melting batch {} saved", b.code), b),
        Err(e) => e.into_response("update_melting"),
    }
}

async fn update_melting_inner(state: &AppState, actor: &AuthedActor, id: &str, body: MeltSaveBody, tab: &str) -> Result<MeltBatch, AppErr> {
    let tid = &actor.tenant_id;
    // The batch and the metal stock it takes are saved together or not at all.
    let (before, mut next, stock_changed) = crate::ops::tx(|| async {
        let body = body.clone();
        let Some((old_doc, ver)) = state.db.get_doc(&state.db.main_db, "melting", id).await? else {
            return Err(AppErr::NotFound("Melting batch not found".into()));
        };
        if old_doc.get_str("tid").ok() != Some(tid.as_str()) || old_doc.get_bool("is_delete").unwrap_or(false) {
            return Err(AppErr::NotFound("Melting batch not found".into()));
        }
        let before = doc_to_batch(&old_doc);
        let mut next = before.clone();
        if let Some(v) = body.name { next.name = v; }
        if let Some(v) = body.date { next.date = v; }
        if let Some(v) = body.status { next.status = v; }
        if let Some(v) = body.target_touch_bps { next.target_touch_bps = v; }
        if let Some(v) = body.fine_touch_bps { next.fine_touch_bps = v; }
        if let Some(v) = body.target_weight_mg { next.target_weight_mg = v; }
        if let Some(v) = body.post_melt_mg { next.post_melt_mg = v; }
        if let Some(v) = body.actual_touch_bps { next.actual_touch_bps = v; }
        if let Some(v) = body.notes { next.notes = v; }
        if let Some(v) = body.inputs { next.inputs = v; }
        if let Some(v) = body.groups { next.groups = v; }
        if let Some(v) = body.plan_items { next.plan_items = v; }
        let now = Utc::now();
        next.updated_at = DateTime::from_timestamp_millis(now.timestamp_millis()).unwrap_or(now);

        clean_batch_fields(&mut next, Some(&before))?;
        let stock_changed = sync_fine_stock(state, tid, &mut next, Some(&before)).await?;
        let new_doc = batch_to_doc(&next, tid, false);
        if !state.db.replace_doc_cas(&state.db.main_db, "melting", id, ver, &old_doc, &new_doc).await? {
            return Err(AppErr::Conflict("This melting batch changed meanwhile; reload and try again".into()));
        }
        Ok((before, next, stock_changed))
    })
    .await?;
    invalidate_sug(state, tid, &next.metal).await;
    let co = load_company_fresh(&state.db, &state.auth, tid).await?;
    let stk = co.stock_mg(&next.metal);
    compute_calc(&mut next, stk);
    state.redis.publish_changed(tid, if stock_changed { "records" } else { "melting" }, tab, stock_changed);
    spawn_audit(&state.db, actor, "updated melting batch", "melting", &next.id, &format!("{} {}", next.code, next.name), "PATCH", &format!("/api/melting/{id}"), Some(&before), Some(&next));
    Ok(next)
}

/// POST /api/melting/:id/add-fine — appends fine (defaults to suggested fine) and auto-deducts from metal stock.
pub async fn add_melting_fine(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<AddFineBody>,
) -> Response {
    let actor = match auth_melting(&state, &Method::POST, &headers, true).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    let tab = tab_header(&headers);
    match add_melting_fine_inner(&state, &actor, &id, body, &tab).await {
        Ok((b, added_mg)) => ok_val(StatusCode::OK, &format!("Added {} fine and updated metal stock", grams_label(added_mg)), b),
        Err(e) => e.into_response("add_melting_fine"),
    }
}

async fn add_melting_fine_inner(state: &AppState, actor: &AuthedActor, id: &str, body: AddFineBody, tab: &str) -> Result<(MeltBatch, i64), AppErr> {
    let tid = &actor.tenant_id;
    // The batch and the metal stock it takes are saved together or not at all.
    let (before, mut next, stock_changed, fine_mg) = crate::ops::tx(|| async {
        let Some((old_doc, ver)) = state.db.get_doc(&state.db.main_db, "melting", id).await? else {
            return Err(AppErr::NotFound("Melting batch not found".into()));
        };
        if old_doc.get_str("tid").ok() != Some(tid.as_str()) || old_doc.get_bool("is_delete").unwrap_or(false) {
            return Err(AppErr::NotFound("Melting batch not found".into()));
        }
        let before = doc_to_batch(&old_doc);
        let co = load_company_fresh(&state.db, &state.auth, tid).await?;
        let mut calc_copy = before.clone();
        compute_calc(&mut calc_copy, co.stock_mg(&before.metal));

        let weight_mg = if body.weight_mg > 0 {
            body.weight_mg
        } else if calc_copy.calc.suggestion.fine_needed_mg > 0 {
            calc_copy.calc.suggestion.fine_needed_mg
        } else {
            calc_copy.calc.suggestion.min_fine_for_touch_mg
        };
        if !(1..=MAX_WEIGHT).contains(&weight_mg) {
            return Err(AppErr::Biz("No fine metal is currently required, or enter a weight above zero".into()));
        }
        let touch_bps = if body.touch_bps > 0 && body.touch_bps <= 10_000 {
            body.touch_bps
        } else {
            before.fine_touch_bps
        };
        let deduct = body.deduct_stock.unwrap_or(true);
        let fine_mg = half_away(weight_mg.saturating_mul(touch_bps), 10_000);
        if before.inputs.len() >= MAX_INPUTS || body.label.chars().count() > 100 {
            return Err(AppErr::Biz(format!("A batch takes up to {MAX_INPUTS} metals, each with a label of up to 100 characters")));
        }
        let label = if body.label.trim().is_empty() {
            "Fine Added".into()
        } else {
            body.label.trim().to_string()
        };

        let mut next = before.clone();
        next.inputs.push(MeltInput {
            id: new_uuid(),
            label,
            kind: "fine".into(),
            weight_mg,
            touch_bps,
            fine_mg,
            deduct_stock: deduct,
            commodity_id: String::new(),
        });
        let now = Utc::now();
        next.updated_at = DateTime::from_timestamp_millis(now.timestamp_millis()).unwrap_or(now);

        let stock_changed = sync_fine_stock(state, tid, &mut next, Some(&before)).await?;
        let new_doc = batch_to_doc(&next, tid, false);
        if !state.db.replace_doc_cas(&state.db.main_db, "melting", id, ver, &old_doc, &new_doc).await? {
            return Err(AppErr::Conflict("This melting batch changed meanwhile; reload and try again".into()));
        }
        Ok((before, next, stock_changed, fine_mg))
    })
    .await?;
    invalidate_sug(state, tid, &next.metal).await;
    let co_after = load_company_fresh(&state.db, &state.auth, tid).await?;
    let stk = co_after.stock_mg(&next.metal);
    compute_calc(&mut next, stk);
    state.redis.publish_changed(tid, if stock_changed { "records" } else { "melting" }, tab, stock_changed);
    spawn_audit(&state.db, actor, "added melting fine", "melting", &next.id, &format!("{} · +{}", next.code, grams_label(fine_mg)), "POST", &format!("/api/melting/{id}/add-fine"), Some(&before), Some(&next));
    Ok((next, fine_mg))
}

/// DELETE /api/melting/:id — soft-deletes batch and restores any deducted fine back into metal stock.
pub async fn delete_melting(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let actor = match auth_melting(&state, &Method::DELETE, &headers, true).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    let tab = tab_header(&headers);
    match delete_melting_inner(&state, &actor, &id, &tab).await {
        Ok((code, restored)) => {
            let msg = if restored > 0 {
                format!("Melting batch {code} deleted and {} fine returned to metal stock", grams_label(restored))
            } else {
                format!("Melting batch {code} deleted")
            };
            ok_val(StatusCode::OK, &msg, serde_json::Value::Null)
        }
        Err(e) => e.into_response("delete_melting"),
    }
}

async fn delete_melting_inner(state: &AppState, actor: &AuthedActor, id: &str, tab: &str) -> Result<(String, i64), AppErr> {
    let tid = &actor.tenant_id;
    // The batch goes and its fine comes back together or not at all, so two people deleting it at once return it once.
    let (before, stock_changed) = crate::ops::tx(|| async {
        let Some((old_doc, ver)) = state.db.get_doc(&state.db.main_db, "melting", id).await? else {
            return Err(AppErr::NotFound("Melting batch not found".into()));
        };
        if old_doc.get_str("tid").ok() != Some(tid.as_str()) || old_doc.get_bool("is_delete").unwrap_or(false) {
            return Err(AppErr::NotFound("Melting batch not found".into()));
        }
        let before = doc_to_batch(&old_doc);
        let mut empty = before.clone();
        empty.inputs.clear();
        let stock_changed = sync_fine_stock(state, tid, &mut empty, Some(&before)).await?;
        let mut del_doc = old_doc.clone();
        del_doc.insert("is_delete", true);
        del_doc.insert("d_at", bson_now_ms());
        del_doc.insert("d_by", &actor.user_id);
        del_doc.insert("u_at", bson_now_ms());
        if !state.db.replace_doc_cas(&state.db.main_db, "melting", id, ver, &old_doc, &del_doc).await? {
            return Err(AppErr::Conflict("This melting batch changed meanwhile; try again".into()));
        }
        Ok((before, stock_changed))
    })
    .await?;
    let restored: i64 = before.inputs.iter().filter(|x| x.deduct_stock && x.kind != "alloy").map(|x| x.fine_mg).sum();
    invalidate_sug(state, tid, &before.metal).await;
    state.redis.publish_changed(tid, if stock_changed { "records" } else { "melting" }, tab, stock_changed);
    spawn_audit(&state.db, actor, "deleted melting batch", "melting", &before.id, &before.code, "DELETE", &format!("/api/melting/{id}"), Some(&before), None::<&MeltBatch>);
    Ok((before.code, restored))
}
