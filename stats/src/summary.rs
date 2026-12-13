use std::collections::{HashMap, HashSet};

use chrono::{Datelike, NaiveDate, Utc};
use serde::Serialize;

use crate::book::{
    day_number, day_string, ist_zone, own_charge, rate_basis, rate_milli_of, sale_sign,
    work_units, AiBook, SELF_CUSTOMER,
};
use crate::models::{Line, MetalSetting, ProcessStep, RangeGroup, Record};

#[derive(Clone, Debug)]
pub struct SummaryParams {
    pub period: String,
    pub custom_from: String,
    pub custom_to: String,
    pub measure: String,
    pub profit_kind: String,
    pub missing_scope: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SummaryTiles {
    pub sales_paise: i64,
    pub sold_bills: usize,
    pub weight_mg: i64,
    pub pieces_sold: i64,
    pub fine_mg: i64,
    pub avg_bill_paise: i64,
    pub buyers_count: usize,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfitSummaryRow {
    pub id: String,
    pub name: String,
    pub sub: String,
    pub href: String,
    pub net: i64,
    pub fine: i64,
    pub amount: i64,
    pub retail: i64,
    pub used_general: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MissingProductRow {
    pub id: String,
    pub name: String,
    pub sub: String,
    pub href: String,
    pub tags: Vec<String>,
    pub uncounted: Vec<String>,
    pub covered_by_general: bool,
    pub sold_mg: i64,
    pub sale_rate_paise: i64,
    pub purchase_rate_paise: i64,
    pub sale_wastage_bps: i64,
    pub purchase_wastage_bps: i64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkProfitRow {
    pub name: String,
    pub steps: usize,
    pub works: usize,
    pub earned: i64,
    pub cost: i64,
    pub profit: i64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MonthlyPoint {
    pub month: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actual: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trend_forecast: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RankingRow {
    pub id: String,
    pub name: String,
    pub sub: String,
    pub href: String,
    pub weight: i64,
    pub fine: i64,
    pub amount: i64,
    pub bill_count: usize,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupRankRow {
    pub name: String,
    pub value: i64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PaceSummaryRow {
    pub id: String,
    pub name: String,
    pub sub: String,
    pub href: String,
    pub per_day: f64,
    pub stock: i64,
    pub days: Option<f64>,
    pub need: i64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LowSummaryRow {
    pub key: String,
    pub id: String,
    pub name: String,
    pub label: String,
    pub href: String,
    pub held: i64,
    pub min: i64,
    pub priority: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LowRackRow {
    pub id: String,
    pub name: String,
    pub code: String,
    pub href: String,
    pub weight_mg: i64,
    pub limit_mg: i64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatisticsSummaryReport {
    pub metal: String,
    pub imitation: bool,
    pub today: String,
    pub from: String,
    pub to: String,
    pub tiles: SummaryTiles,
    pub profits: Vec<ProfitSummaryRow>,
    pub fallback_lines: usize,
    pub missing_products: Vec<MissingProductRow>,
    pub work_profits: Vec<WorkProfitRow>,
    pub monthly_sales: Vec<MonthlyPoint>,
    pub monthly_profit: Vec<MonthlyPoint>,
    pub top_products: Vec<RankingRow>,
    pub top_customers: Vec<RankingRow>,
    pub by_group: Vec<GroupRankRow>,
    pub running_out: Vec<PaceSummaryRow>,
    pub slow: Vec<PaceSummaryRow>,
    pub low_stock: Vec<LowSummaryRow>,
    pub low_racks: Vec<LowRackRow>,
}

fn shift_months_str(date: &str, back_months: i32) -> String {
    let Ok(d) = NaiveDate::parse_from_str(date, "%Y-%m-%d") else {
        return date.to_string();
    };
    let mut y = d.year();
    let mut m = d.month() as i32 - back_months;
    while m <= 0 {
        m += 12;
        y -= 1;
    }
    while m > 12 {
        m -= 12;
        y += 1;
    }
    let next_m = if m == 12 { 1 } else { m + 1 };
    let next_y = if m == 12 { y + 1 } else { y };
    let last_day = NaiveDate::from_ymd_opt(next_y, next_m as u32, 1)
        .unwrap()
        .pred_opt()
        .unwrap()
        .day();
    let day = d.day().min(last_day);
    NaiveDate::from_ymd_opt(y, m as u32, day)
        .unwrap()
        .format("%Y-%m-%d")
        .to_string()
}

fn add_months_ym(ym: &str, delta: i32) -> String {
    let parts: Vec<&str> = ym.split('-').collect();
    if parts.len() < 2 {
        return ym.to_string();
    }
    let mut y: i32 = parts[0].parse().unwrap_or(2026);
    let mut m: i32 = parts[1].parse().unwrap_or(1) + delta;
    while m <= 0 {
        m += 12;
        y -= 1;
    }
    while m > 12 {
        m -= 12;
        y += 1;
    }
    format!("{y:04}-{m:02}")
}

fn period_range(today_str: &str, params: &SummaryParams) -> (String, String) {
    match params.period.as_str() {
        "all" => (String::new(), today_str.to_string()),
        "custom" => {
            let to = if params.custom_to.is_empty() {
                today_str.to_string()
            } else {
                params.custom_to.clone()
            };
            (params.custom_from.clone(), to)
        }
        p => {
            let months: i32 = p.trim_end_matches('m').parse().unwrap_or(1);
            (shift_months_str(today_str, months), today_str.to_string())
        }
    }
}

fn stock_total(p: &Record) -> i64 {
    p.stocks.iter().map(|s| s.weight_mg).sum()
}

fn bill_doc_fine(bill: &Record, metal: &str) -> i64 {
    bill.lines
        .iter()
        .filter(|l| l.metal.is_empty() || l.metal == metal)
        .map(|l| l.fine_mg)
        .sum()
}

fn line_fine_val(l: &Line) -> i64 {
    if l.fine_mg > 0 {
        l.fine_mg
    } else {
        let wt = if l.net_weight_mg != 0 {
            l.net_weight_mg
        } else {
            l.weight_mg
        };
        ((wt as f64) * ((l.touch_bps + l.wastage_bps) as f64) / 10000.0).round() as i64
    }
}

fn retail_metal_paise(l: &Line) -> i64 {
    if l.retail_unit == "fixed" {
        return 0;
    }
    let f_milli = rate_milli_of(l.fine_rate_paise, l.fine_rate_milli);
    let r_milli = ((f_milli as f64) * ((l.touch_bps + l.wastage_bps) as f64) / 10000.0).round();
    ((l.net_weight_mg as f64) * r_milli / 10000.0).round() as i64
}

struct LineProfitOut {
    metal_line: bool,
    own_sale_rate: i64,
    own_buy_rate: i64,
    own_sale_w: i64,
    own_buy_w: i64,
    eff_buy_w: i64,
    wastage: bool,
    touch_diff: i64,
    line_has_rate: bool,
    eff_buy_rate: i64,
    rate: bool,
    fine: i64,
    amount: i64,
    retail: i64,
}

fn eval_line_profit(
    imit: bool,
    metal_def: &MetalSetting,
    p: &Record,
    l: &Line,
    retail: bool,
    sign_x: i64,
) -> LineProfitOut {
    let own_sale_rate = if p.profit_sale_rate_paise != 0 {
        p.profit_sale_rate_paise
    } else {
        p.sale_rate_paise
    };
    let own_buy_rate = if p.profit_purchase_rate_paise != 0 {
        p.profit_purchase_rate_paise
    } else {
        p.purchase_rate_paise
    };
    let own_sale_w_prod = if p.profit_sale_wastage_bps != 0 {
        p.profit_sale_wastage_bps
    } else {
        p.sale_wastage_bps
    };
    let own_buy_w = if p.profit_purchase_wastage_bps != 0 {
        p.profit_purchase_wastage_bps
    } else {
        p.purchase_wastage_bps
    };
    let own_sale_w = if l.wastage_bps != 0 {
        l.wastage_bps
    } else {
        own_sale_w_prod
    };

    let metal_line = !imit
        && if retail {
            l.rate_type == "retail" && l.retail_unit != "fixed"
        } else {
            l.rate_type != "qty"
        };
    let eff_sale_w = if own_sale_w != 0 {
        own_sale_w
    } else {
        metal_def.sale_wastage_bps
    };
    let eff_buy_w = if own_buy_w != 0 {
        own_buy_w
    } else {
        metal_def.purchase_wastage_bps
    };
    let wastage = metal_line && eff_sale_w > 0 && eff_buy_w > 0;
    let sale_touch = l.touch_bps;
    let buy_touch = if l.stock_touch_bps != 0 {
        l.stock_touch_bps
    } else {
        sale_touch
    };
    let touch_diff = if metal_line && sale_touch > 0 && buy_touch > 0 {
        sale_touch - buy_touch
    } else {
        0
    };
    let fine_diff = touch_diff + if wastage { eff_sale_w - eff_buy_w } else { 0 };

    let line_has_rate = !retail && (l.rate_type == "weight" || l.rate_type == "piece") && l.rate_paise > 0;
    let eff_sale_rate: f64 = if line_has_rate && l.rate_type == "weight" {
        l.rate_paise as f64 / 1000.0
    } else if own_sale_rate != 0 {
        own_sale_rate as f64
    } else {
        metal_def.sale_rate_paise as f64
    };
    let eff_buy_rate = if own_buy_rate != 0 {
        own_buy_rate
    } else {
        metal_def.purchase_rate_paise
    };
    let rate = if retail {
        eff_buy_rate > 0
    } else {
        eff_buy_rate > 0 && (line_has_rate || eff_sale_rate > 0.0)
    };

    let mut fine = 0i64;
    let mut amount = 0i64;
    let mut retail_amt = 0i64;
    let net_f = l.net_weight_mg as f64;
    if retail {
        let metal_sold = retail_metal_paise(l);
        if wastage || touch_diff != 0 {
            let fine_rate = rate_milli_of(l.fine_rate_paise, l.fine_rate_milli) as f64 / 10.0;
            retail_amt += sign_x
                * ((net_f * fine_rate * fine_diff as f64) / 10000.0 / 1000.0).round() as i64;
        }
        if rate {
            let making = l.amount_paise - l.discount_paise - metal_sold;
            let cost = if l.rate_type == "piece" || l.retail_unit == "pc" || l.retail_unit == "fixed"
            {
                l.pieces * eff_buy_rate
            } else {
                ((net_f * eff_buy_rate as f64) / 1000.0).round() as i64
            };
            retail_amt += sign_x * (making - cost);
        }
    } else {
        if wastage || touch_diff != 0 {
            fine += (((sign_x as f64) * net_f * fine_diff as f64) / 10000.0).round() as i64;
        }
        if rate {
            if l.rate_type == "piece" && l.rate_paise > 0 {
                amount += sign_x
                    * (l.pieces * l.rate_paise
                        - ((net_f * eff_buy_rate as f64) / 1000.0).round() as i64);
            } else {
                amount += (((sign_x as f64) * net_f * (eff_sale_rate - eff_buy_rate as f64))
                    / 1000.0)
                    .round() as i64;
            }
        }
    }

    LineProfitOut {
        metal_line,
        own_sale_rate,
        own_buy_rate,
        own_sale_w,
        own_buy_w,
        eff_buy_w,
        wastage,
        touch_diff,
        line_has_rate,
        eff_buy_rate,
        rate,
        fine,
        amount,
        retail: retail_amt,
    }
}

fn work_billed_exact(
    book: &AiBook,
    step: &ProcessStep,
    w: &Record,
    step_works: &[&Record],
) -> i64 {
    if step.customer_id == SELF_CUSTOMER {
        return 0;
    }
    if w.process_own {
        return own_charge(w);
    }
    let (grams, pieces) = rate_basis(&book.company, &step.template_id);
    if grams || pieces {
        let (mg, pcs) = work_units(w);
        let mut s = 0i64;
        if grams {
            s += (mg as f64 * step.rate_paise as f64 / 1000.0).round() as i64;
        }
        if pieces {
            s += pcs * step.piece_rate;
        }
        return s;
    }
    let shared: Vec<&&Record> = step_works.iter().filter(|x| !x.process_own).collect();
    let total: i64 = if shared.is_empty() {
        w.amount_paise
    } else {
        shared.iter().map(|x| x.amount_paise).sum()
    };
    let count = shared.len().max(1);
    let share = if total != 0 {
        w.amount_paise as f64 / total as f64
    } else {
        1.0 / count as f64
    };
    (step.rate_paise as f64 * share).round() as i64
}

fn trend_line(ys: &[f64]) -> (f64, f64, f64) {
    let n = ys.len() as f64;
    let mx = (n - 1.0) / 2.0;
    let my = ys.iter().sum::<f64>() / n;
    let (mut num, mut den) = (0.0, 0.0);
    for (x, &y) in ys.iter().enumerate() {
        let dx = x as f64 - mx;
        num += dx * (y - my);
        den += dx * dx;
    }
    let b = if den != 0.0 { num / den } else { 0.0 };
    (mx, my, b)
}

fn priority_of(held: i64, min: i64) -> &'static str {
    if min <= 0 {
        return "low";
    }
    let short = ((min - held).max(0) as f64) / min as f64;
    if short >= 0.5 {
        "high"
    } else if short >= 0.2 {
        "medium"
    } else {
        "low"
    }
}

fn priority_rank(p: &str) -> u8 {
    match p {
        "high" => 0,
        "medium" => 1,
        _ => 2,
    }
}

fn range_group_range<'a>(groups: &'a [RangeGroup], g: &'a RangeGroup) -> Option<&'a RangeGroup> {
    if g.max_touch_bps > 0 {
        return Some(g);
    }
    let mut seen: HashSet<&str> = HashSet::new();
    seen.insert(&g.id);
    let mut cur_id = g.parent.as_str();
    for _ in 0..8 {
        if cur_id.is_empty() || seen.contains(cur_id) {
            break;
        }
        if let Some(pg) = groups.iter().find(|x| x.id == cur_id) {
            if pg.max_touch_bps > 0 {
                return Some(pg);
            }
            seen.insert(&pg.id);
            cur_id = pg.parent.as_str();
        } else {
            break;
        }
    }
    None
}

fn low_list_summary(book: &AiBook) -> Vec<LowSummaryRow> {
    let metal_groups: Vec<&RangeGroup> = book
        .company
        .range_groups
        .iter()
        .filter(|g| g.metal == book.metal)
        .collect();
    let owned_groups: Vec<RangeGroup> = metal_groups.iter().map(|&g| g.clone()).collect();
    let mut prod_map: HashMap<&str, &Record> = HashMap::new();
    for p in &book.products {
        if !p.is_settle {
            prod_map.insert(p.id.as_str(), p);
        }
    }

    let mut items: Vec<LowSummaryRow> = Vec::new();
    for g in &owned_groups {
        let range = range_group_range(&owned_groups, g);
        let path = crate::book::group_path_of(&owned_groups, g);
        let range_text = match range {
            Some(r) => format!(
                "touch {:.2}% – {:.2}%",
                r.min_touch_bps as f64 / 100.0,
                r.max_touch_bps as f64 / 100.0
            ),
            None => "every touch".into(),
        };
        for pid in &g.product_ids {
            let Some(&p) = prod_map.get(pid.as_str()) else {
                continue;
            };
            let held: i64 = p
                .stocks
                .iter()
                .filter(|s| {
                    range
                        .map(|r| s.touch_bps >= r.min_touch_bps && s.touch_bps <= r.max_touch_bps)
                        .unwrap_or(true)
                })
                .map(|s| s.weight_mg)
                .sum();
            let min = g.min_of(pid);
            if min > 0 && held <= min {
                let prio = priority_of(held, min).to_string();
                items.push(LowSummaryRow {
                    key: format!("{}:{}", g.id, pid),
                    id: p.id.clone(),
                    name: p.name.clone(),
                    label: format!("{path} · {range_text}"),
                    href: "/products?tab=low".into(),
                    held,
                    min,
                    priority: prio,
                });
            }
        }
    }

    for p in &book.products {
        if p.is_settle || p.min_stock_mg <= 0 {
            continue;
        }
        let held = stock_total(p);
        if held <= p.min_stock_mg {
            items.push(LowSummaryRow {
                key: p.id.clone(),
                id: p.id.clone(),
                name: p.name.clone(),
                label: p.code.clone(),
                href: "/products?tab=low".into(),
                held,
                min: p.min_stock_mg,
                priority: priority_of(held, p.min_stock_mg).to_string(),
            });
        }
    }

    items.sort_by(|a, b| {
        priority_rank(&a.priority)
            .cmp(&priority_rank(&b.priority))
            .then_with(|| (b.min - b.held).cmp(&(a.min - a.held)))
    });
    items
}

pub fn build_statistics_summary(book: &AiBook, params: &SummaryParams) -> StatisticsSummaryReport {
    let today_str = Utc::now().with_timezone(&ist_zone()).format("%Y-%m-%d").to_string();
    let this_month = today_str[..7].to_string();
    let (from, to) = period_range(&today_str, params);
    let active_measure = if book.imitation && params.measure == "fine" {
        "amount"
    } else {
        params.measure.as_str()
    };
    let active_profit_kind = if book.imitation {
        "amount"
    } else {
        params.profit_kind.as_str()
    };

    // Match frontend: live records exclude settled records
    let live_bills: Vec<&Record> = book.bills.iter().filter(|b| !b.is_settle).collect();
    let live_products: Vec<&Record> = book.products.iter().filter(|p| !p.is_settle).collect();

    let in_period: Vec<&Record> = live_bills
        .iter()
        .copied()
        .filter(|x| (from.is_empty() || x.date >= from) && (to.is_empty() || x.date <= to))
        .collect();
    let sold: Vec<&Record> = in_period
        .iter()
        .copied()
        .filter(|x| sale_sign(x) > 0.0)
        .collect();

    let mut sales_paise = 0i64;
    let mut weight_mg = 0i64;
    let mut pieces_sold = 0i64;
    let mut fine_mg = 0i64;
    for &x in &in_period {
        let sx = sale_sign(x) as i64;
        sales_paise += sx * x.amount_paise;
        weight_mg += sx * x.lines.iter().map(|l| l.net_weight_mg).sum::<i64>();
        pieces_sold += sx * x.lines.iter().map(|l| l.pieces).sum::<i64>();
        fine_mg += sx * bill_doc_fine(x, &book.metal);
    }
    let sold_sum: i64 = sold.iter().map(|x| x.amount_paise).sum();
    let avg_bill_paise = if sold.is_empty() {
        0
    } else {
        (sold_sum as f64 / sold.len() as f64).round() as i64
    };
    let buyers_count = sold
        .iter()
        .map(|x| book.party_key(x))
        .filter(|k| !k.is_empty())
        .collect::<HashSet<_>>()
        .len();

    let tiles = SummaryTiles {
        sales_paise,
        sold_bills: sold.len(),
        weight_mg,
        pieces_sold,
        fine_mg,
        avg_bill_paise,
        buyers_count,
    };

    // Profit book over selected period
    let mut profit_map: HashMap<String, ProfitSummaryRow> = HashMap::new();
    let mut sold_weight: HashMap<String, i64> = HashMap::new();
    let mut missing_tags: HashMap<String, Vec<String>> = HashMap::new();
    let mut uncounted_tags: HashMap<String, Vec<String>> = HashMap::new();
    let mut fallback_lines = 0usize;

    let note_tag = |map: &mut HashMap<String, Vec<String>>, id: &str, lbl: &str| {
        let arr = map.entry(id.to_string()).or_default();
        if !arr.iter().any(|s| s == lbl) {
            arr.push(lbl.to_string());
        }
    };

    for &x in &in_period {
        let retail = x.kind == "retail" || x.type_field == "retail";
        let sign_x = sale_sign(x) as i64;
        for l in &x.lines {
            if l.product_id.is_empty() {
                continue;
            }
            let Some(&p_idx) = book.by_product.get(&l.product_id) else {
                continue;
            };
            let p = &book.products[p_idx];
            if p.is_settle {
                continue;
            }
            *sold_weight.entry(p.id.clone()).or_insert(0) += sign_x * l.net_weight_mg;
            let lp = eval_line_profit(book.imitation, &book.metal_def, p, l, retail, sign_x);

            if lp.metal_line {
                if lp.own_buy_w == 0 {
                    note_tag(&mut missing_tags, &p.id, "No purchase wstg");
                }
                if lp.own_sale_w == 0 {
                    note_tag(&mut missing_tags, &p.id, "No sale wstg");
                }
                if !lp.wastage {
                    note_tag(
                        &mut uncounted_tags,
                        &p.id,
                        if lp.eff_buy_w == 0 {
                            "Purchase wstg"
                        } else {
                            "Sale wstg"
                        },
                    );
                }
            }
            if lp.own_buy_rate == 0 {
                note_tag(&mut missing_tags, &p.id, "No purchase rate");
            }
            if !retail && !lp.line_has_rate && lp.own_sale_rate == 0 {
                note_tag(&mut missing_tags, &p.id, "No sale rate");
            }
            if !lp.rate {
                note_tag(
                    &mut uncounted_tags,
                    &p.id,
                    if lp.eff_buy_rate == 0 {
                        "Purchase rate"
                    } else {
                        "Sale rate"
                    },
                );
            }

            let used_gen = (lp.metal_line
                && ((lp.own_buy_w == 0 && book.metal_def.purchase_wastage_bps > 0)
                    || (lp.own_sale_w == 0 && book.metal_def.sale_wastage_bps > 0)))
                || (lp.own_buy_rate == 0 && book.metal_def.purchase_rate_paise > 0)
                || (!retail
                    && !lp.line_has_rate
                    && lp.own_sale_rate == 0
                    && book.metal_def.sale_rate_paise > 0);
            if used_gen {
                fallback_lines += 1;
            }

            if !lp.wastage && lp.touch_diff == 0 && !lp.rate {
                continue;
            }
            let r = profit_map
                .entry(p.id.clone())
                .or_insert_with(|| ProfitSummaryRow {
                    id: p.id.clone(),
                    name: if p.name.is_empty() {
                        l.description.clone()
                    } else {
                        p.name.clone()
                    },
                    sub: p.code.clone(),
                    href: format!("/products/{}", p.id),
                    net: 0,
                    fine: 0,
                    amount: 0,
                    retail: 0,
                    used_general: false,
                });
            r.net += sign_x * l.net_weight_mg;
            r.used_general = r.used_general || used_gen;
            r.fine += lp.fine;
            r.amount += lp.amount;
            r.retail += lp.retail;
        }
    }

    let mut profits: Vec<ProfitSummaryRow> = profit_map.into_values().collect();
    profits.sort_by(|a, b| {
        (b.amount + b.retail)
            .cmp(&(a.amount + a.retail))
            .then_with(|| b.fine.cmp(&a.fine))
    });

    let mut missing_products = Vec::new();
    for &p in &live_products {
        if params.missing_scope != "all"
            && !sold_weight.contains_key(&p.id)
            && !missing_tags.contains_key(&p.id)
        {
            continue;
        }
        let sr = if p.profit_sale_rate_paise != 0 {
            p.profit_sale_rate_paise
        } else {
            p.sale_rate_paise
        };
        let br = if p.profit_purchase_rate_paise != 0 {
            p.profit_purchase_rate_paise
        } else {
            p.purchase_rate_paise
        };
        let sw = if p.profit_sale_wastage_bps != 0 {
            p.profit_sale_wastage_bps
        } else {
            p.sale_wastage_bps
        };
        let bw = if p.profit_purchase_wastage_bps != 0 {
            p.profit_purchase_wastage_bps
        } else {
            p.purchase_wastage_bps
        };
        let mut tags = Vec::new();
        if sr == 0 {
            tags.push("No sale rate".to_string());
        }
        if br == 0 {
            tags.push("No purchase rate".to_string());
        }
        if !book.imitation && sw == 0 {
            tags.push("No sale wstg".to_string());
        }
        if !book.imitation && bw == 0 {
            tags.push("No purchase wstg".to_string());
        }
        if tags.is_empty() {
            continue;
        }
        let covered_by_general = (sr == 0 && book.metal_def.sale_rate_paise > 0)
            || (br == 0 && book.metal_def.purchase_rate_paise > 0)
            || (!book.imitation
                && ((sw == 0 && book.metal_def.sale_wastage_bps > 0)
                    || (bw == 0 && book.metal_def.purchase_wastage_bps > 0)));
        missing_products.push(MissingProductRow {
            id: p.id.clone(),
            name: p.name.clone(),
            sub: p.code.clone(),
            href: format!("/products/{}", p.id),
            tags,
            uncounted: uncounted_tags.get(&p.id).cloned().unwrap_or_default(),
            covered_by_general,
            sold_mg: sold_weight.get(&p.id).copied().unwrap_or(0),
            sale_rate_paise: sr,
            purchase_rate_paise: br,
            sale_wastage_bps: sw,
            purchase_wastage_bps: bw,
        });
    }
    missing_products.sort_by(|a, b| {
        b.sold_mg
            .cmp(&a.sold_mg)
            .then_with(|| a.name.cmp(&b.name))
    });

    // Work profits over selected period
    let mut works_by_step: HashMap<&str, Vec<&Record>> = HashMap::new();
    for w in &book.works {
        if !w.is_settle && !w.process_id.is_empty() {
            works_by_step
                .entry(w.process_id.as_str())
                .or_default()
                .push(w);
        }
    }
    let mut wp_map: HashMap<String, WorkProfitRow> = HashMap::new();
    for &p in &live_products {
        for step in &p.processes {
            if step.customer_id.is_empty() || step.customer_id == SELF_CUSTOMER {
                continue;
            }
            let all_works = works_by_step
                .get(step.id.as_str())
                .map(|v| v.as_slice())
                .unwrap_or(&[]);
            let now: Vec<&&Record> = all_works
                .iter()
                .filter(|w| (from.is_empty() || w.date >= from) && (to.is_empty() || w.date <= to))
                .collect();
            let mut earned = 0i64;
            let mut cost = 0i64;
            if !all_works.is_empty() {
                for &&w in &now {
                    earned += work_billed_exact(book, step, w, all_works);
                    cost += w.amount_paise;
                }
            } else if step.status == "done" {
                let done_day = step
                    .completed_at
                    .map(|d| d.format("%Y-%m-%d").to_string())
                    .unwrap_or_default();
                if (from.is_empty() || done_day >= from) && (to.is_empty() || done_day <= to) {
                    let (grams, pieces) = rate_basis(&book.company, &step.template_id);
                    let flat = !grams && !pieces;
                    if flat {
                        earned = step.rate_paise;
                        cost = step.emp_rate;
                    }
                }
            }
            if now.is_empty() && earned == 0 && cost == 0 {
                continue;
            }
            let r = wp_map
                .entry(step.name.clone())
                .or_insert_with(|| WorkProfitRow {
                    name: step.name.clone(),
                    steps: 0,
                    works: 0,
                    earned: 0,
                    cost: 0,
                    profit: 0,
                });
            r.steps += 1;
            r.works += now.len();
            r.earned += earned;
            r.cost += cost;
            r.profit += earned - cost;
        }
    }
    let mut work_profits: Vec<WorkProfitRow> = wp_map.into_values().collect();
    work_profits.sort_by_key(|a| std::cmp::Reverse(a.profit));

    // Monthly sales & monthly profit across 16 months (this_month - 12 ..= this_month + 3)
    let months: Vec<String> = (-12..=3).map(|d| add_months_ym(&this_month, d)).collect();
    let mut month_sales: HashMap<String, f64> = HashMap::new();
    let mut month_profit_amt: HashMap<String, i64> = HashMap::new();
    let mut month_profit_fine: HashMap<String, i64> = HashMap::new();
    for &x in &live_bills {
        if x.date.len() < 7 {
            continue;
        }
        let ym = x.date[..7].to_string();
        let sx = sale_sign(x) as i64;
        let v = match active_measure {
            "amount" => sx * x.amount_paise,
            "fine" => sx * bill_doc_fine(x, &book.metal),
            _ => sx * x.lines.iter().map(|l| l.net_weight_mg).sum::<i64>(),
        };
        *month_sales.entry(ym.clone()).or_insert(0.0) += v as f64;

        let retail = x.kind == "retail" || x.type_field == "retail";
        for l in &x.lines {
            if l.product_id.is_empty() {
                continue;
            }
            let Some(&p_idx) = book.by_product.get(&l.product_id) else {
                continue;
            };
            let p = &book.products[p_idx];
            if p.is_settle {
                continue;
            }
            let lp = eval_line_profit(book.imitation, &book.metal_def, p, l, retail, sx);
            *month_profit_amt.entry(ym.clone()).or_insert(0) += lp.amount + lp.retail;
            if lp.fine != 0 {
                *month_profit_fine.entry(ym.clone()).or_insert(0) += lp.fine;
            }
        }
    }
    for &p in &live_products {
        for step in &p.processes {
            if step.customer_id.is_empty() || step.customer_id == SELF_CUSTOMER {
                continue;
            }
            let all_w = works_by_step
                .get(step.id.as_str())
                .map(|v| v.as_slice())
                .unwrap_or(&[]);
            if !all_w.is_empty() {
                for &w in all_w {
                    if w.date.len() >= 7 {
                        let k = w.date[..7].to_string();
                        *month_profit_amt.entry(k).or_insert(0) +=
                            work_billed_exact(book, step, w, all_w) - w.amount_paise;
                    }
                }
            } else if step.status == "done" {
                if let Some(ca) = step.completed_at {
                    let k = ca.format("%Y-%m").to_string();
                    let (grams, pieces) = rate_basis(&book.company, &step.template_id);
                    if !grams && !pieces {
                        *month_profit_amt.entry(k).or_insert(0) += step.rate_paise - step.emp_rate;
                    }
                }
            }
        }
    }

    let full_12: Vec<f64> = months[..12]
        .iter()
        .map(|m| month_sales.get(m).copied().unwrap_or(0.0))
        .collect();
    let start_idx = full_12.iter().position(|&v| v != 0.0);
    let trend = start_idx.and_then(|st| {
        if 12 - st >= 3 {
            Some((st, trend_line(&full_12[st..])))
        } else {
            None
        }
    });
    let monthly_sales: Vec<MonthlyPoint> = months
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let actual = if m <= &this_month {
                Some(month_sales.get(m).copied().unwrap_or(0.0))
            } else {
                None
            };
            let trend_forecast = trend.and_then(|(st, (mx, my, b))| {
                if i >= 12 {
                    let v = my + b * ((i - st) as f64 - mx);
                    Some(v.max(0.0).round())
                } else {
                    None
                }
            });
            MonthlyPoint {
                month: m.clone(),
                actual,
                trend_forecast,
            }
        })
        .collect();
    let monthly_profit: Vec<MonthlyPoint> = months
        .iter()
        .map(|m| {
            let actual = if m <= &this_month {
                let map = if active_profit_kind == "fine" {
                    &month_profit_fine
                } else {
                    &month_profit_amt
                };
                Some(map.get(m).copied().unwrap_or(0) as f64)
            } else {
                None
            };
            MonthlyPoint {
                month: m.clone(),
                actual,
                trend_forecast: None,
            }
        })
        .collect();

    // Rankings: topProducts, topCustomers, byGroup
    let mut prod_rank: HashMap<String, (RankingRow, HashSet<String>)> = HashMap::new();
    let mut cust_rank: HashMap<String, (RankingRow, HashSet<String>)> = HashMap::new();
    let mut group_sums: HashMap<String, i64> = HashMap::new();

    for &x in &in_period {
        let sx = sale_sign(x) as i64;
        for l in &x.lines {
            if !l.product_id.is_empty() {
                let p_opt = book.by_product.get(&l.product_id).map(|&i| &book.products[i]);
                let name = p_opt
                    .map(|p| p.name.clone())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| l.description.clone());
                let sub = p_opt.map(|p| p.code.clone()).unwrap_or_default();
                let href = if p_opt.is_some() {
                    format!("/products/{}", l.product_id)
                } else {
                    String::new()
                };
                let (row, docs) = prod_rank.entry(l.product_id.clone()).or_insert_with(|| {
                    (
                        RankingRow {
                            id: l.product_id.clone(),
                            name,
                            sub,
                            href,
                            weight: 0,
                            fine: 0,
                            amount: 0,
                            bill_count: 0,
                        },
                        HashSet::new(),
                    )
                });
                row.weight += sx * l.net_weight_mg;
                row.fine += sx * line_fine_val(l);
                row.amount += sx * l.amount_paise;
                docs.insert(x.id.clone());
            }

            let g = book
                .by_product
                .get(&l.product_id)
                .map(|&i| book.products[i].group.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or("No group");
            let val = match active_measure {
                "amount" => l.amount_paise,
                "fine" => line_fine_val(l),
                _ => l.net_weight_mg,
            };
            *group_sums.entry(g.to_string()).or_insert(0) += sx * val;
        }

        if !x.customer_id.is_empty() {
            let c_opt = book.customers.get(&x.customer_id);
            let name = c_opt
                .map(|c| c.name.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(x.customer_name.as_str())
                .to_string();
            let mut sub_parts = Vec::new();
            if let Some(c) = c_opt {
                if !c.code.is_empty() {
                    sub_parts.push(c.code.as_str());
                }
                if let Some(ph) = c.phones.first() {
                    if !ph.is_empty() {
                        sub_parts.push(ph.as_str());
                    }
                }
            }
            let (row, docs) = cust_rank.entry(x.customer_id.clone()).or_insert_with(|| {
                (
                    RankingRow {
                        id: x.customer_id.clone(),
                        name,
                        sub: sub_parts.join(" · "),
                        href: format!("/customers/{}", x.customer_id),
                        weight: 0,
                        fine: 0,
                        amount: 0,
                        bill_count: 0,
                    },
                    HashSet::new(),
                )
            });
            row.weight += sx * x.lines.iter().map(|l| l.net_weight_mg).sum::<i64>();
            row.fine += sx * bill_doc_fine(x, &book.metal);
            row.amount += sx * x.amount_paise;
            docs.insert(x.id.clone());
        }
    }

    let pick_metric = |r: &RankingRow| match active_measure {
        "amount" => r.amount,
        "fine" => r.fine,
        _ => r.weight,
    };
    let mut top_products: Vec<RankingRow> = prod_rank
        .into_values()
        .map(|(mut r, docs)| {
            r.bill_count = docs.len();
            r
        })
        .collect();
    top_products.sort_by_key(|a| std::cmp::Reverse(pick_metric(a)));

    let mut top_customers: Vec<RankingRow> = cust_rank
        .into_values()
        .map(|(mut r, docs)| {
            r.bill_count = docs.len();
            r
        })
        .collect();
    top_customers.sort_by_key(|a| std::cmp::Reverse(pick_metric(a)));

    let mut by_group: Vec<GroupRankRow> = group_sums
        .into_iter()
        .filter(|(_, v)| *v > 0)
        .map(|(name, value)| GroupRankRow { name, value })
        .collect();
    by_group.sort_by_key(|a| std::cmp::Reverse(a.value));

    // Stock pace (last 90 days)
    let since_90 = day_string(day_number(&today_str).unwrap_or(0) - 89);
    let mut sold_90: HashMap<&str, i64> = HashMap::new();
    for &x in &live_bills {
        if x.date >= since_90 {
            let sx = sale_sign(x) as i64;
            for l in &x.lines {
                *sold_90.entry(l.product_id.as_str()).or_insert(0) += sx * l.net_weight_mg;
            }
        }
    }
    let mut running_out = Vec::new();
    let mut slow = Vec::new();
    for &p in &live_products {
        let sold_mg = sold_90.get(p.id.as_str()).copied().unwrap_or(0).max(0);
        let per_day = sold_mg as f64 / 90.0;
        let stock = stock_total(p);
        let row = PaceSummaryRow {
            id: p.id.clone(),
            name: p.name.clone(),
            sub: p.code.clone(),
            href: format!("/products/{}", p.id),
            per_day,
            stock,
            days: if per_day > 0.0 {
                Some(stock as f64 / per_day)
            } else {
                None
            },
            need: ((per_day * 30.0) - stock as f64).round().max(0.0) as i64,
        };
        if per_day > 0.0 {
            running_out.push(row);
        } else if stock > 0 {
            slow.push(row);
        }
    }
    running_out.sort_by(|a, b| a.days.unwrap_or(f64::INFINITY).total_cmp(&b.days.unwrap_or(f64::INFINITY)));
    slow.sort_by_key(|a| std::cmp::Reverse(a.stock));

    // Low stock & low racks
    let low_stock = low_list_summary(book);
    let mut low_racks: Vec<LowRackRow> = book
        .racks
        .iter()
        .filter(|r| !r.is_settle && !r.is_box && r.rack_qty != "piece")
        .filter_map(|r| {
            let limit = if r.min_stock_mg != 0 {
                r.min_stock_mg
            } else {
                book.company.rack_low_mg
            };
            if limit > 0 && r.weight_mg <= limit {
                Some(LowRackRow {
                    id: r.id.clone(),
                    name: r.name.clone(),
                    code: r.code.clone(),
                    href: format!("/racks/{}", r.id),
                    weight_mg: r.weight_mg,
                    limit_mg: limit,
                })
            } else {
                None
            }
        })
        .collect();
    low_racks.sort_by_key(|a| a.weight_mg);

    StatisticsSummaryReport {
        metal: book.metal.clone(),
        imitation: book.imitation,
        today: today_str,
        from,
        to,
        tiles,
        profits,
        fallback_lines,
        missing_products,
        work_profits,
        monthly_sales,
        monthly_profit,
        top_products,
        top_customers,
        by_group,
        running_out,
        slow,
        low_stock,
        low_racks,
    }
}
