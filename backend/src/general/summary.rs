use std::cmp::Reverse;

use chrono::Datelike;
use rustc_hash::{FxHashMap, FxHashSet};
use serde::Serialize;

use crate::general::book::{
    day_number, day_string, rate_basis, rate_milli_of, sale_sign,
    work_charge, ymd_of_day, AiBook, SELF_CUSTOMER,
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
    /// What the reader's role opens: the works with their cost, the buyers, and the racks.
    pub works: bool,
    pub customers: bool,
    pub racks: bool,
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
    /// v1.76: the fine part of retail bills' profit (also in fine), counted as on invoices
    pub retail_fine: i64,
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
    /// the figures the product has of its own (saleRate, buyRate, saleWstg, buyWstg): they win over Statistics' own
    pub own: Vec<&'static str>,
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

fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

fn shift_months_ymd(y: i32, m: u32, d: u32, back_months: i32) -> String {
    let total = y * 12 + (m as i32 - 1) - back_months;
    let ny = total.div_euclid(12);
    let nm = (total.rem_euclid(12) + 1) as u32;
    let nd = d.min(days_in_month(ny, nm));
    format!("{ny:04}-{nm:02}-{nd:02}")
}

#[inline]
fn ym_slot(base_ym_minus_12: i32, y: i32, m: u32) -> Option<usize> {
    let idx = (y * 12 + (m as i32 - 1)) - base_ym_minus_12;
    usize::try_from(idx).ok().filter(|&i| i < 16)
}

fn parse_ym_slot(base_ym_minus_12: i32, s: &str) -> Option<usize> {
    let b = s.as_bytes();
    if b.len() < 7 || b[4] != b'-' {
        return None;
    }
    let y: i32 = s.get(..4)?.parse().ok()?;
    let m: u32 = s.get(5..7)?.parse().ok()?;
    if !(1..=12).contains(&m) {
        return None;
    }
    ym_slot(base_ym_minus_12, y, m)
}

fn period_range(y: i32, m: u32, d: u32, today_str: &str, params: &SummaryParams) -> (String, String) {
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
            (shift_months_ymd(y, m, d, months), today_str.to_string())
        }
    }
}

#[inline]
pub fn stock_total(p: &Record) -> i64 {
    p.stocks.iter().map(|s| s.weight_mg).sum()
}

#[inline]
fn bill_doc_fine(bill: &Record, metal: &str) -> i64 {
    bill.lines
        .iter()
        .filter(|l| l.metal.is_empty() || l.metal == metal)
        .map(|l| l.fine_mg)
        .sum()
}

#[inline]
fn line_fine_val(l: &Line) -> i64 {
    if l.fine_mg > 0 {
        l.fine_mg
    } else {
        let wt = if l.net_weight_mg != 0 { l.net_weight_mg } else { l.weight_mg };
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

pub(crate) struct LineProfitOut {
    metal_line: bool,
    own_sale_rate: i64,
    own_buy_rate: i64,
    own_sale_w: i64,
    own_buy_w: i64,
    wastage: bool,
    touch_diff: i64,
    line_has_rate: bool,
    eff_buy_rate: i64,
    rate: bool,
    pub(crate) fine: i64,
    pub(crate) amount: i64,
    pub(crate) retail: i64,
    /// the fine part of a retail line's profit, also inside fine
    pub(crate) retail_fine: i64,
}

pub(crate) fn eval_line_profit(
    imit: bool,
    metal_def: &MetalSetting,
    p: &Record,
    l: &Line,
    retail: bool,
    sign_x: i64,
) -> LineProfitOut {
    // v1.80: the product's own rates and wastages first; those Statistics set for profit only fill what the product
    // lacks. A copy saved there once went on hiding the product's later figures (4.5% purchase wastage over its 4%).
    let own_sale_rate = if p.sale_rate_paise != 0 { p.sale_rate_paise } else { p.profit_sale_rate_paise };
    // Without either, a product costs its category's default price.
    let own_buy_rate = [p.purchase_rate_paise, p.profit_purchase_rate_paise, p.category_rate_paise].into_iter().find(|v| *v != 0).unwrap_or(0);
    let own_sale_w_prod = if p.sale_wastage_bps != 0 { p.sale_wastage_bps } else { p.profit_sale_wastage_bps };
    let own_buy_w = if p.purchase_wastage_bps != 0 { p.purchase_wastage_bps } else { p.profit_purchase_wastage_bps };
    let own_sale_w = if l.wastage_bps != 0 { l.wastage_bps } else { own_sale_w_prod };

    let metal_line = !imit
        && if retail {
            l.rate_type == "retail" && l.retail_unit != "fixed"
        } else {
            l.rate_type != "qty"
        };
    let eff_buy_w = if own_buy_w != 0 { own_buy_w } else { metal_def.purchase_wastage_bps };
    let sale_touch = l.touch_bps;
    let buy_touch = if l.stock_touch_bps != 0 { l.stock_touch_bps } else { sale_touch };
    let touch_diff = if metal_line && sale_touch > 0 && buy_touch > 0 {
        sale_touch - buy_touch
    } else {
        0
    };
    // v1.76: fine profit is what the bill charged in fine less what that stock cost in fine, the same on sales
    // invoices and retail bills. Charged: the line's own fine (its touch and the wastage the bill put on it), not the
    // product's default wastage. Cost: the stock's touch and the purchase wastage (the product's, else the metal's;
    // none is a cost of none, not a reason to leave the line out, which hid most of the fine profit before).
    let wastage = metal_line && buy_touch > 0;
    let net_f = l.net_weight_mg as f64;
    // v1.80: sold is the net weight at the line's touch and wastage, as the cost is worked, not the bill's fine rounded
    // to the metal's decimals (half a gram of silver either way a line). A line with no touch keeps its own fine.
    let sold_fine = if !retail && sale_touch == 0 && l.fine_mg > 0 {
        l.fine_mg as f64
    } else {
        net_f * (sale_touch + l.wastage_bps) as f64 / 10000.0
    };
    let cost_fine = net_f * (buy_touch + eff_buy_w) as f64 / 10000.0;

    let line_milli = rate_milli_of(l.rate_paise, l.rate_milli);
    let line_has_rate = !retail && (l.rate_type == "weight" || l.rate_type == "piece") && line_milli > 0;
    let eff_sale_rate: f64 = if line_has_rate && l.rate_type == "weight" {
        l.rate_paise as f64 / 1000.0
    } else if own_sale_rate != 0 {
        own_sale_rate as f64
    } else {
        metal_def.sale_rate_paise as f64
    };
    let eff_buy_rate = if own_buy_rate != 0 { own_buy_rate } else { metal_def.purchase_rate_paise };
    let rate = if retail {
        eff_buy_rate > 0
    } else {
        eff_buy_rate > 0 && (line_has_rate || eff_sale_rate > 0.0)
    };

    let (mut fine, mut amount, mut retail_amt, mut retail_fine) = (0i64, 0i64, 0i64, 0i64);
    if wastage {
        let f = ((sign_x as f64) * (sold_fine - cost_fine)).round() as i64;
        fine += f;
        if retail {
            retail_fine += f;
        }
    }
    if retail {
        // The rate part, as on an invoice: the making charged (the line less its metal and discount) less the
        // purchase rate of that weight. The metal itself counts above, as fine.
        if rate {
            let metal_sold = retail_metal_paise(l);
            let making = l.amount_paise - l.discount_paise - metal_sold;
            let cost = if l.rate_type == "piece" || l.retail_unit == "pc" || l.retail_unit == "fixed" {
                l.pieces * eff_buy_rate
            } else {
                ((net_f * eff_buy_rate as f64) / 1000.0).round() as i64
            };
            retail_amt += sign_x * (making - cost);
        }
    } else if rate {
        if l.rate_type == "piece" && line_milli > 0 {
            // As the bill counts it: a piece's rate may have a third decimal (₹0.125).
            amount += sign_x
                * ((l.pieces * line_milli + 5) / 10
                    - ((net_f * eff_buy_rate as f64) / 1000.0).round() as i64);
        } else {
            amount += (((sign_x as f64) * net_f * (eff_sale_rate - eff_buy_rate as f64))
                / 1000.0)
                .round() as i64;
        }
    }
    LineProfitOut {
        metal_line,
        own_sale_rate,
        own_buy_rate,
        own_sale_w,
        own_buy_w,
        wastage,
        touch_diff,
        line_has_rate,
        eff_buy_rate,
        rate,
        fine,
        amount,
        retail: retail_amt,
        retail_fine,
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
    // A rate a gram or a piece bills the work as the server does, to the thousandth of a rupee the rate is kept in.
    if w.process_own || rate_basis(&book.company, &step.template_id) != (false, false) {
        return work_charge(&book.company, step, w, false);
    }
    let (mut total, mut count) = (0i64, 0usize);
    for &x in step_works {
        if !x.process_own {
            total += x.amount_paise;
            count += 1;
        }
    }
    let eff_total = if count == 0 { w.amount_paise } else { total };
    let share = if eff_total != 0 {
        w.amount_paise as f64 / eff_total as f64
    } else {
        1.0 / count.max(1) as f64
    };
    (step.rate_paise as f64 * share).round() as i64
}

fn trend_line(ys: &[f64]) -> (f64, f64, f64) {
    let n = ys.len() as f64;
    let mx = (n - 1.0) * 0.5;
    let my = ys.iter().sum::<f64>() / n;
    let (mut num, mut den) = (0.0, 0.0);
    for (x, &y) in ys.iter().enumerate() {
        let dx = x as f64 - mx;
        num += dx * (y - my);
        den += dx * dx;
    }
    (mx, my, if den != 0.0 { num / den } else { 0.0 })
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
    let mut seen: FxHashSet<&str> = FxHashSet::default();
    seen.insert(&g.id);
    let mut cur_id = g.parent.as_str();
    for _ in 0..8 {
        if cur_id.is_empty() || seen.contains(cur_id) {
            break;
        }
        let Some(pg) = groups.iter().find(|x| x.id == cur_id) else {
            break;
        };
        if pg.max_touch_bps > 0 {
            return Some(pg);
        }
        seen.insert(&pg.id);
        cur_id = pg.parent.as_str();
    }
    None
}

fn low_list_summary(book: &AiBook, live_products: &[&Record]) -> Vec<LowSummaryRow> {
    let owned_groups: Vec<RangeGroup> = book
        .company
        .range_groups
        .iter()
        .filter(|g| g.metal == book.metal)
        .cloned()
        .collect();
    let prod_map: FxHashMap<&str, &Record> = live_products
        .iter()
        .map(|&p| (p.id.as_str(), p))
        .collect();

    let mut items = Vec::new();
    for g in &owned_groups {
        let range = range_group_range(&owned_groups, g);
        let path = crate::general::book::group_path_of(&owned_groups, g);
        let range_text = match range {
            Some(r) => format!(
                "purity {:.2}% – {:.2}%",
                r.min_touch_bps as f64 / 100.0,
                r.max_touch_bps as f64 / 100.0
            ),
            None => "every purity".into(),
        };
        for pid in &g.product_ids {
            let Some(&p) = prod_map.get(pid.as_str()) else {
                continue;
            };
            let held: i64 = p
                .stocks
                .iter()
                .filter(|s| {
                    range.is_none_or(|r| s.touch_bps >= r.min_touch_bps && s.touch_bps <= r.max_touch_bps)
                })
                .map(|s| s.weight_mg)
                .sum();
            let min = g.min_of(pid);
            if min > 0 && held <= min {
                items.push(LowSummaryRow {
                    key: format!("{}:{}", g.id, pid),
                    id: p.id.clone(),
                    name: p.name.clone(),
                    label: format!("{path} · {range_text}"),
                    href: "/products?tab=low".into(),
                    held,
                    min,
                    priority: priority_of(held, min).to_string(),
                });
            }
        }
    }

    for &p in live_products {
        if p.min_stock_mg <= 0 {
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
    let today_n = crate::general::book::today_number();
    let (ty, tm, td) = ymd_of_day(today_n);
    let today_str = day_string(today_n);
    let (from, to) = period_range(ty, tm, td, &today_str, params);
    let from_day = (!from.is_empty()).then(|| day_number(&from)).flatten();
    let to_day = (!to.is_empty()).then(|| day_number(&to)).flatten();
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

    let live_products: Vec<&Record> = book.products.iter().map(|p| p.as_ref()).filter(|p| !p.is_settle).collect();

    let in_range = |r: &Record| -> bool {
        let ge_from = from.is_empty()
            || match (r.date_day, from_day) {
                (Some(rd), Some(fd)) => rd >= fd,
                _ => r.date >= from,
            };
        let le_to = to.is_empty()
            || match (r.date_day, to_day) {
                (Some(rd), Some(td)) => rd <= td,
                _ => r.date <= to,
            };
        ge_from && le_to
    };

    let since_90_day = today_n - 89;
    let since_90 = day_string(since_90_day);
    let base_ym_minus_12 = ty * 12 + (tm as i32 - 1) - 12;

    let mut sales_paise = 0i64;
    let mut weight_mg = 0i64;
    let mut pieces_sold = 0i64;
    let mut fine_mg = 0i64;
    let (mut sold_bills, mut sold_sum) = (0usize, 0i64);
    let mut buyers: FxHashSet<String> = FxHashSet::default();

    let mut profit_map: FxHashMap<&str, ProfitSummaryRow> = FxHashMap::default();
    let mut sold_weight: FxHashMap<&str, i64> = FxHashMap::default();
    let mut missing_tags: FxHashMap<&str, Vec<&'static str>> = FxHashMap::default();
    let mut uncounted_tags: FxHashMap<&str, Vec<&'static str>> = FxHashMap::default();
    let mut fallback_lines = 0usize;

    fn push_tag<'a>(
        m: &mut FxHashMap<&'a str, Vec<&'static str>>,
        k: &'a str,
        lbl: &'static str,
    ) {
        let arr = m.entry(k).or_default();
        if !arr.contains(&lbl) {
            arr.push(lbl);
        }
    }

    let mut prod_rank: FxHashMap<&str, (RankingRow, usize)> = FxHashMap::default();
    let mut cust_rank: FxHashMap<&str, (RankingRow, usize)> = FxHashMap::default();
    let mut group_sums: FxHashMap<&str, i64> = FxHashMap::default();
    let mut month_sales = [0.0f64; 16];
    let mut month_profit_amt = [0i64; 16];
    let mut month_profit_fine = [0i64; 16];
    let mut sold_90: FxHashMap<&str, i64> = FxHashMap::default();

    for (bi, x) in book.bills.iter().enumerate() {
        if x.is_settle {
            continue;
        }
        let sx = sale_sign(x) as i64;
        let line_net: i64 = x.lines.iter().map(|l| l.net_weight_mg).sum();
        let line_pcs: i64 = x.lines.iter().map(|l| l.pieces).sum();
        let b_fine = bill_doc_fine(x, &book.metal);
        let retail = x.kind == "retail" || x.type_field == "retail";

        let m_slot = if let Some(rd) = x.date_day {
            let (by, bm, _) = ymd_of_day(rd);
            ym_slot(base_ym_minus_12, by, bm)
        } else {
            parse_ym_slot(base_ym_minus_12, &x.date)
        };
        if let Some(ms) = m_slot {
            let v = match active_measure {
                "amount" => sx * x.amount_paise,
                "fine" => sx * b_fine,
                _ => sx * line_net,
            };
            month_sales[ms] += v as f64;
        }

        if x.date_day.map_or_else(|| x.date >= since_90, |rd| rd >= since_90_day) {
            for l in &x.lines {
                *sold_90.entry(l.product_id.as_str()).or_default() += sx * l.net_weight_mg;
            }
        }

        let period_hit = in_range(x);
        if period_hit {
            sales_paise += sx * x.amount_paise;
            weight_mg += sx * line_net;
            pieces_sold += sx * line_pcs;
            fine_mg += sx * b_fine;
            if sx > 0 {
                sold_bills += 1;
                sold_sum += x.amount_paise;
                let pk = book.party_key(x);
                if !pk.is_empty() {
                    buyers.insert(pk);
                }
            }
            if !x.customer_id.is_empty() {
                let c_opt = book.customers.get(&x.customer_id);
                let (row, last_bi) = cust_rank.entry(x.customer_id.as_str()).or_insert_with(|| {
                    let name = c_opt
                        .map(|c| c.name.as_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or(x.customer_name.as_str())
                        .to_string();
                    let mut sub = String::new();
                    if let Some(c) = c_opt {
                        if !c.code.is_empty() {
                            sub.push_str(&c.code);
                        }
                        if let Some(ph) = c.phones.first().filter(|p| !p.is_empty()) {
                            if !sub.is_empty() {
                                sub.push_str(" · ");
                            }
                            sub.push_str(ph);
                        }
                    }
                    (
                        RankingRow {
                            id: x.customer_id.clone(),
                            name,
                            sub,
                            href: format!("/customers/{}", x.customer_id),
                            weight: 0,
                            fine: 0,
                            amount: 0,
                            bill_count: 0,
                        },
                        usize::MAX,
                    )
                });
                row.weight += sx * line_net;
                row.fine += sx * b_fine;
                row.amount += sx * x.amount_paise;
                if *last_bi != bi {
                    *last_bi = bi;
                    row.bill_count += 1;
                }
            }
        }

        if period_hit || m_slot.is_some() {
            for l in &x.lines {
                let p_opt = if !l.product_id.is_empty() {
                    book.by_product
                        .get(&l.product_id)
                        .map(|&i| &book.products[i])
                } else {
                    None
                };
                if let Some(p) = p_opt.filter(|p| !p.is_settle) {
                    let lp = eval_line_profit(book.imitation, &book.metal_def, p, l, retail, sx);
                    if let Some(ms) = m_slot {
                        month_profit_amt[ms] += lp.amount + lp.retail;
                        month_profit_fine[ms] += lp.fine;
                    }
                    if period_hit {
                        *sold_weight.entry(p.id.as_str()).or_default() += sx * l.net_weight_mg;
                        if lp.metal_line {
                            if lp.own_buy_w == 0 {
                                push_tag(&mut missing_tags, p.id.as_str(), "No purchase wstg");
                            }
                            if lp.own_sale_w == 0 {
                                push_tag(&mut missing_tags, p.id.as_str(), "No sale wstg");
                            }
                            // Fine profit counts on every line with a touch; a missing purchase wastage counts as none.
                            if !lp.wastage {
                                push_tag(&mut uncounted_tags, p.id.as_str(), "Purity");
                            }
                        }
                        if lp.own_buy_rate == 0 {
                            push_tag(&mut missing_tags, p.id.as_str(), "No purchase rate");
                        }
                        if !retail && !lp.line_has_rate && lp.own_sale_rate == 0 {
                            push_tag(&mut missing_tags, p.id.as_str(), "No sale rate");
                        }
                        if !lp.rate {
                            push_tag(
                                &mut uncounted_tags,
                                p.id.as_str(),
                                if lp.eff_buy_rate == 0 { "Purchase rate" } else { "Sale rate" },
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
                        fallback_lines += usize::from(used_gen);
                        if lp.wastage || lp.touch_diff != 0 || lp.rate {
                            let r = profit_map.entry(p.id.as_str()).or_insert_with(|| ProfitSummaryRow {
                                id: p.id.clone(),
                                name: if p.name.is_empty() { l.description.clone() } else { p.name.clone() },
                                sub: p.code.clone(),
                                href: format!("/products/{}", p.id),
                                net: 0,
                                fine: 0,
                                amount: 0,
                                retail: 0,
                                retail_fine: 0,
                                used_general: false,
                            });
                            r.net += sx * l.net_weight_mg;
                            r.used_general = r.used_general || used_gen;
                            r.fine += lp.fine;
                            r.amount += lp.amount;
                            r.retail += lp.retail;
                            r.retail_fine += lp.retail_fine;
                        }
                    }
                }
                if period_hit {
                    if !l.product_id.is_empty() {
                        let (row, last_bi) = prod_rank.entry(l.product_id.as_str()).or_insert_with(|| {
                            (
                                RankingRow {
                                    id: l.product_id.clone(),
                                    name: p_opt
                                        .map(|p| p.name.clone())
                                        .filter(|s| !s.is_empty())
                                        .unwrap_or_else(|| l.description.clone()),
                                    sub: p_opt.map(|p| p.code.clone()).unwrap_or_default(),
                                    href: if p_opt.is_some() {
                                        format!("/products/{}", l.product_id)
                                    } else {
                                        String::new()
                                    },
                                    weight: 0,
                                    fine: 0,
                                    amount: 0,
                                    bill_count: 0,
                                },
                                usize::MAX,
                            )
                        });
                        row.weight += sx * l.net_weight_mg;
                        row.fine += sx * line_fine_val(l);
                        row.amount += sx * l.amount_paise;
                        if *last_bi != bi {
                            *last_bi = bi;
                            row.bill_count += 1;
                        }
                    }
                    let g = p_opt
                        .map(|p| p.group.as_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or("No group");
                    let val = match active_measure {
                        "amount" => l.amount_paise,
                        "fine" => line_fine_val(l),
                        _ => l.net_weight_mg,
                    };
                    *group_sums.entry(g).or_default() += sx * val;
                }
            }
        }
    }

    let tiles = SummaryTiles {
        sales_paise,
        sold_bills,
        weight_mg,
        pieces_sold,
        fine_mg,
        avg_bill_paise: if sold_bills == 0 {
            0
        } else {
            (sold_sum as f64 / sold_bills as f64).round() as i64
        },
        buyers_count: buyers.len(),
    };

    let mut profits: Vec<ProfitSummaryRow> = profit_map.into_values().collect();
    profits.sort_by(|a, b| {
        (b.amount + b.retail)
            .cmp(&(a.amount + a.retail))
            .then_with(|| b.fine.cmp(&a.fine))
    });

    let mut missing_products = Vec::new();
    for &p in &live_products {
        if params.missing_scope != "all"
            && !sold_weight.contains_key(p.id.as_str())
            && !missing_tags.contains_key(p.id.as_str())
        {
            continue;
        }
        // The figures profit works from: the product's own first, else those set here for profit (as eval_line_profit).
        let sr = if p.sale_rate_paise != 0 { p.sale_rate_paise } else { p.profit_sale_rate_paise };
        let br = if p.purchase_rate_paise != 0 { p.purchase_rate_paise } else { p.profit_purchase_rate_paise };
        let sw = if p.sale_wastage_bps != 0 { p.sale_wastage_bps } else { p.profit_sale_wastage_bps };
        let bw = if p.purchase_wastage_bps != 0 { p.purchase_wastage_bps } else { p.profit_purchase_wastage_bps };
        // Which of them are the product's own: Statistics cannot change those, only the product can.
        let own: Vec<&'static str> = [
            ("saleRate", p.sale_rate_paise),
            ("buyRate", p.purchase_rate_paise),
            ("saleWstg", p.sale_wastage_bps),
            ("buyWstg", p.purchase_wastage_bps),
        ]
        .into_iter()
        .filter(|&(_, v)| v != 0)
        .map(|(k, _)| k)
        .collect();
        let mut tags = Vec::new();
        if sr == 0 { tags.push("No sale rate".to_string()); }
        if br == 0 && p.category_rate_paise == 0 { tags.push("No purchase rate".to_string()); }
        if !book.imitation && sw == 0 { tags.push("No sale wstg".to_string()); }
        if !book.imitation && bw == 0 { tags.push("No purchase wstg".to_string()); }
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
            uncounted: uncounted_tags
                .get(p.id.as_str())
                .map_or_else(Vec::new, |v| v.iter().map(|&s| s.to_string()).collect()),
            covered_by_general,
            sold_mg: sold_weight.get(p.id.as_str()).copied().unwrap_or(0),
            sale_rate_paise: sr,
            purchase_rate_paise: br,
            sale_wastage_bps: sw,
            purchase_wastage_bps: bw,
            own,
        });
    }
    missing_products.sort_by(|a, b| b.sold_mg.cmp(&a.sold_mg).then_with(|| a.name.cmp(&b.name)));

    // Work profits over selected period + monthly work profit attribution.
    let mut works_by_step: FxHashMap<&str, Vec<&Record>> = FxHashMap::default();
    for w in &book.works {
        if !w.is_settle && !w.process_id.is_empty() {
            works_by_step.entry(w.process_id.as_str()).or_default().push(w);
        }
    }
    let mut wp_map: FxHashMap<&str, WorkProfitRow> = FxHashMap::default();
    for &p in live_products.iter().filter(|_| params.works) {
        for step in &p.processes {
            if step.customer_id.is_empty() || step.customer_id == SELF_CUSTOMER {
                continue;
            }
            let all_works = works_by_step.get(step.id.as_str()).map_or(&[][..], Vec::as_slice);
            let (mut earned, mut cost, mut now_len) = (0i64, 0i64, 0usize);
            if !all_works.is_empty() {
                for &w in all_works {
                    let billed = work_billed_exact(book, step, w, all_works);
                    if let Some(ms) = if let Some(rd) = w.date_day {
                        let (wy, wm, _) = ymd_of_day(rd);
                        ym_slot(base_ym_minus_12, wy, wm)
                    } else {
                        parse_ym_slot(base_ym_minus_12, &w.date)
                    } {
                        month_profit_amt[ms] += billed - w.amount_paise;
                    }
                    if in_range(w) {
                        earned += billed;
                        cost += w.amount_paise;
                        now_len += 1;
                    }
                }
            } else if step.status == "done" {
                let (grams, pieces) = rate_basis(&book.company, &step.template_id);
                if !grams && !pieces {
                    if let Some(ca) = step.completed_at {
                        if let Some(ms) = ym_slot(base_ym_minus_12, ca.year(), ca.month()) {
                            month_profit_amt[ms] += step.rate_paise - step.emp_rate;
                        }
                        let done_day = ca.format("%Y-%m-%d").to_string();
                        if (from.is_empty() || done_day >= from) && (to.is_empty() || done_day <= to) {
                            earned = step.rate_paise;
                            cost = step.emp_rate;
                        }
                    } else if from.is_empty() && "" <= to.as_str() {
                        earned = step.rate_paise;
                        cost = step.emp_rate;
                    }
                }
            }
            if now_len == 0 && earned == 0 && cost == 0 {
                continue;
            }
            let r = wp_map.entry(step.name.as_str()).or_insert_with(|| WorkProfitRow {
                name: step.name.clone(),
                steps: 0,
                works: 0,
                earned: 0,
                cost: 0,
                profit: 0,
            });
            r.steps += 1;
            r.works += now_len;
            r.earned += earned;
            r.cost += cost;
            r.profit += earned - cost;
        }
    }
    let mut work_profits: Vec<WorkProfitRow> = wp_map.into_values().collect();
    work_profits.sort_by_key(|a| Reverse(a.profit));

    let start_idx = month_sales[..12].iter().position(|&v| v != 0.0);
    let trend = start_idx.and_then(|st| (12 - st >= 3).then(|| (st, trend_line(&month_sales[st..12]))));
    let months: Vec<String> = (0..16)
        .map(|i| {
            let ym = base_ym_minus_12 + i;
            format!("{:04}-{:02}", ym.div_euclid(12), ym.rem_euclid(12) + 1)
        })
        .collect();
    let monthly_sales: Vec<MonthlyPoint> = months
        .iter()
        .enumerate()
        .map(|(i, m)| MonthlyPoint {
            month: m.clone(),
            actual: (i <= 12).then_some(month_sales[i]),
            trend_forecast: trend.and_then(|(st, (mx, my, b))| {
                (i >= 12).then(|| (my + b * ((i - st) as f64 - mx)).max(0.0).round())
            }),
        })
        .collect();
    let monthly_profit: Vec<MonthlyPoint> = months
        .iter()
        .enumerate()
        .map(|(i, m)| MonthlyPoint {
            month: m.clone(),
            actual: (i <= 12).then(|| {
                if active_profit_kind == "fine" {
                    month_profit_fine[i] as f64
                } else {
                    month_profit_amt[i] as f64
                }
            }),
            trend_forecast: None,
        })
        .collect();

    let pick_metric = |r: &RankingRow| match active_measure {
        "amount" => r.amount,
        "fine" => r.fine,
        _ => r.weight,
    };
    let mut top_products: Vec<RankingRow> = prod_rank.into_values().map(|(r, _)| r).collect();
    top_products.sort_by_key(|a| Reverse(pick_metric(a)));
    let mut top_customers: Vec<RankingRow> = cust_rank.into_values().map(|(r, _)| r).filter(|_| params.customers).collect();
    top_customers.sort_by_key(|a| Reverse(pick_metric(a)));
    let mut by_group: Vec<GroupRankRow> = group_sums
        .into_iter()
        .filter(|(_, v)| *v > 0)
        .map(|(name, v)| GroupRankRow { name: name.to_string(), value: v })
        .collect();
    by_group.sort_by_key(|a| Reverse(a.value));

    let (mut running_out, mut slow) = (Vec::new(), Vec::new());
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
            days: (per_day > 0.0).then(|| stock as f64 / per_day),
            need: ((per_day * 30.0) - stock as f64).round().max(0.0) as i64,
        };
        if per_day > 0.0 {
            running_out.push(row);
        } else if stock > 0 {
            slow.push(row);
        }
    }
    running_out.sort_by(|a, b| a.days.unwrap_or(f64::INFINITY).total_cmp(&b.days.unwrap_or(f64::INFINITY)));
    slow.sort_by_key(|a| Reverse(a.stock));

    let low_stock = low_list_summary(book, &live_products);
    let mut low_racks: Vec<LowRackRow> = book
        .racks
        .iter()
        .filter(|r| params.racks && !r.is_settle && !r.is_box && r.rack_qty != "piece")
        .filter_map(|r| {
            let limit = if r.min_stock_mg != 0 { r.min_stock_mg } else { book.company.rack_low_mg };
            (limit > 0 && r.weight_mg <= limit).then(|| LowRackRow {
                id: r.id.clone(),
                name: r.name.clone(),
                code: r.code.clone(),
                href: format!("/racks/{}", r.id),
                weight_mg: r.weight_mg,
                limit_mg: limit,
            })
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
