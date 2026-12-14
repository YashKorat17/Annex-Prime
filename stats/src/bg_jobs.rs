use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use chrono::{Datelike, Duration as ChronoDur, NaiveDate, Timelike, Utc};
use futures::stream::{self, StreamExt};
use tokio::time::sleep;

use crate::auth::load_company_fresh;
use crate::docdb::{encode_datetime_key, encode_str_key, successor};
use crate::handlers::AppState;
use crate::models::{metal_from_bson, metal_to_bson};
use crate::ops::{
    bson_now_ms, create_notice, grams_label, ist_now, ist_offset, ist_today, rupees, send_mail,
};
use crate::records_ext::{gbool, gi64, gstr};
use crate::root_console::invalidate_all_access;
use crate::workforce::ensure_self_employee;
use bson::{doc, Bson, DateTime as BsonDateTime, Document};

pub fn spawn_all_bg_jobs(state: Arc<AppState>) {
    tokio::spawn(ensure_self_employees(state.clone()));
    tokio::spawn(fill_phone_keys(state.clone()));
    tokio::spawn(auto_clear_racks(state.clone()));
    tokio::spawn(auto_delete_accounts(state.clone()));
    tokio::spawn(auto_customer_dues(state));
}

pub(crate) fn phone_keys_7(phones: &[String]) -> Vec<Bson> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for raw in phones {
        let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
        if digits.len() >= 7 {
            let key = if digits.len() >= 10 {
                digits[digits.len() - 10..].to_string()
            } else {
                digits
            };
            if seen.insert(key.clone()) {
                out.push(Bson::String(key));
            }
        }
    }
    out
}

/// Ensures every live company has a self-employee document indexed under `e_type = "self"`.
async fn ensure_self_employees(state: Arc<AppState>) {
    sleep(Duration::from_secs(20)).await;
    let mut tids: Vec<String> = Vec::new();
    let _ = state
        .db
        .stream_col_docs_with(&state.db.main_ks, "companies", |co, _ver| {
            if !co.contains_key("del_at") {
                let tid = gstr(&co, "_id");
                if !tid.is_empty() {
                    tids.push(tid);
                }
            }
            Ok(())
        })
        .await;

    let e_lo = encode_str_key("self");
    let e_hi = successor(&e_lo);
    let _ = stream::iter(tids)
        .for_each_concurrent(8, |tid| {
            let state = state.clone();
            let lo = e_lo.clone();
            let hi = e_hi.clone();
            async move {
                let has_self = state
                    .db
                    .query_idx_docs(
                        &state.db.main_ks,
                        "employees",
                        "tid_1_e_type_1",
                        encode_str_key(&tid),
                        Some(lo),
                        hi,
                        false,
                        false,
                        Some(1),
                    )
                    .await
                    .map(|rows| rows.iter().any(|(d, _)| !gbool(d, "is_delete")))
                    .unwrap_or(true);
                if !has_self {
                    ensure_self_employee(&state, &tid).await;
                }
            }
        })
        .await;
}

/// One-time migration filling `phk` on existing `customers` and `products` (Go parity `phone-keys-v1`).
async fn fill_phone_keys(state: Arc<AppState>) {
    sleep(Duration::from_secs(30)).await;
    let mark = "phone-keys-v1";
    if state
        .db
        .get_doc(&state.db.main_ks, "meta", mark)
        .await
        .ok()
        .flatten()
        .is_some()
    {
        return;
    }

    let had_err = Arc::new(std::sync::atomic::AtomicBool::new(false));
    for col in ["customers", "products"] {
        let mut ids = Vec::new();
        let res = state
            .db
            .stream_col_docs_with(&state.db.main_ks, col, |doc, _ver| {
                if !doc.contains_key("phk") {
                    let id = gstr(&doc, "_id");
                    if !id.is_empty() {
                        ids.push(id);
                    }
                }
                Ok(())
            })
            .await;
        if res.is_err() {
            had_err.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        stream::iter(ids)
            .for_each_concurrent(16, |id| {
                let state = state.clone();
                let had_err = had_err.clone();
                async move {
                    let upd = state
                        .db
                        .update_doc_with(&state.db.main_ks, col, &id, |old| {
                            if old.contains_key("phk") {
                                return Ok(None);
                            }
                            let phones: Vec<String> = old
                                .get_array("phones")
                                .ok()
                                .map(|arr| {
                                    arr.iter()
                                        .filter_map(Bson::as_str)
                                        .map(ToString::to_string)
                                        .collect()
                                })
                                .unwrap_or_default();
                            let keys = phone_keys_7(&phones);
                            let mut next = old.clone();
                            next.insert("phk", keys);
                            Ok(Some((next, ())))
                        })
                        .await;
                    if upd.is_err() {
                        had_err.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                }
            })
            .await;
    }

    if !had_err.load(std::sync::atomic::Ordering::Relaxed) {
        let d = doc! { "_id": mark, "at": bson_now_ms() };
        let _ = state.db.insert_doc(&state.db.main_ks, "meta", mark, &d).await;
    }
}

fn subtract_ist_months(d: NaiveDate, months: i64) -> NaiveDate {
    let total_months = (d.year() * 12 + (d.month() as i32 - 1)) - (months.max(0) as i32);
    let yr = total_months.div_euclid(12);
    let mo = (total_months.rem_euclid(12) + 1) as u32;
    let mut day = d.day();
    while day > 1 {
        if let Some(nd) = NaiveDate::from_ymd_opt(yr, mo, day) {
            return nd;
        }
        day -= 1;
    }
    NaiveDate::from_ymd_opt(yr, mo, 1).unwrap_or(d)
}

fn line_stock_touch(line: &Document) -> i64 {
    let st = gi64(line, "s_touch");
    if st != 0 {
        st
    } else {
        gi64(line, "touch")
    }
}

fn rack_line_last_moved_ms(it: &Document, rack_uat_ms: i64) -> i64 {
    for f in ["u_at", "a_at", "at"] {
        if let Ok(dt) = it.get_datetime(f) {
            return dt.timestamp_millis();
        }
    }
    rack_uat_ms
}

/// Clears idle, underweight lines from non-box racks for a single company (used both by settings and scheduler).
pub(crate) async fn clear_racks_for_company(state: &AppState, co: &Document) -> anyhow::Result<usize> {
    let Ok(set) = co.get_document("set") else {
        return Ok(0);
    };
    if !gbool(set, "rc_on") || co.contains_key("del_at") {
        return Ok(0);
    }
    let tid = gstr(co, "_id");
    if tid.is_empty() {
        return Ok(0);
    }
    let rc_wt = gi64(set, "rc_wt");
    let rc_n = gi64(set, "rc_n");
    let rc_u = gstr(set, "rc_u");
    if rc_wt <= 0 || rc_n <= 0 {
        return Ok(0);
    }

    let now = Utc::now();
    let now_ist = now.with_timezone(&ist_offset());
    let since_day_nd = if rc_u == "months" {
        subtract_ist_months(now_ist.date_naive(), rc_n)
    } else {
        now_ist.date_naive() - ChronoDur::days(rc_n)
    };
    let since_day = since_day_nd.format("%Y-%m-%d").to_string();
    let since_ms = since_day_nd
        .and_hms_opt(0, 0, 0)
        .and_then(|ndt| ndt.and_local_timezone(ist_offset()).single())
        .map(|dt| dt.with_timezone(&Utc).timestamp_millis())
        .unwrap_or_else(|| (now - ChronoDur::days(rc_n.max(1))).timestamp_millis());

    let c_lo = Some(encode_str_key(&since_day));
    let tid_key = encode_str_key(&tid);
    let (inv_res, ret_res, racks_res) = tokio::join!(
        state.db.query_idx_docs(
            &state.db.main_ks,
            "invoices",
            "tid_1_date_1",
            tid_key.clone(),
            c_lo.clone(),
            None,
            false,
            false,
            None,
        ),
        state.db.query_idx_docs(
            &state.db.main_ks,
            "retail",
            "tid_1_date_1",
            tid_key,
            c_lo,
            None,
            false,
            false,
            None,
        ),
        state.db.find_docs_by_tid(&state.db.main_ks, "racks", &tid),
    );

    let mut billed: HashSet<(String, i64)> = HashSet::new();
    for docs in [inv_res?, ret_res?] {
        for (doc, _) in docs {
            if gbool(&doc, "is_delete") || gstr(&doc, "status") == "draft" {
                continue;
            }
            if let Ok(lines) = doc.get_array("lines") {
                for l in lines.iter().filter_map(Bson::as_document) {
                    let pid = gstr(l, "pro_id");
                    if !pid.is_empty() {
                        billed.insert((pid, line_stock_touch(l)));
                    }
                }
            }
        }
    }

    let co_name = gstr(co, "name");
    let mut cleared = 0usize;
    let candidate_ids: Vec<(String, i64)> = racks_res?
        .into_iter()
        .filter(|(r, _)| !gbool(r, "is_delete") && !gbool(r, "box"))
        .filter_map(|(r, _)| {
            let rack_uat = r.get_datetime("u_at").map(|d| d.timestamp_millis()).unwrap_or(0);
            let items = r.get_array("r_items").ok()?;
            let has_idle = items.iter().filter_map(Bson::as_document).any(|it| {
                let wt = gi64(it, "wt");
                let pcs = gi64(it, "pcs");
                let pid = gstr(it, "pro_id");
                let touch = gi64(it, "touch");
                wt <= rc_wt
                    && (wt > 0 || pcs == 0)
                    && rack_line_last_moved_ms(it, rack_uat) < since_ms
                    && !billed.contains(&(pid, touch))
            });
            has_idle.then(|| (gstr(&r, "_id"), rack_uat))
        })
        .collect();

    for (rid, _seen_uat) in candidate_ids {
        let billed_ref = &billed;
        let upd = state
            .db
            .update_doc_with(&state.db.main_ks, "racks", &rid, |old| {
                if gbool(old, "is_delete") || gbool(old, "box") {
                    return Ok(None);
                }
                let rack_uat = old.get_datetime("u_at").map(|d| d.timestamp_millis()).unwrap_or(0);
                let Ok(items) = old.get_array("r_items") else {
                    return Ok(None);
                };
                let mut keep = Vec::with_capacity(items.len());
                let mut removed = 0usize;
                for it in items.iter().filter_map(Bson::as_document) {
                    let wt = gi64(it, "wt");
                    let pcs = gi64(it, "pcs");
                    let pid = gstr(it, "pro_id");
                    let touch = gi64(it, "touch");
                    if wt <= rc_wt
                        && (wt > 0 || pcs == 0)
                        && rack_line_last_moved_ms(it, rack_uat) < since_ms
                        && !billed_ref.contains(&(pid, touch))
                    {
                        removed += 1;
                    } else {
                        keep.push(Bson::Document(it.clone()));
                    }
                }
                if removed == 0 {
                    return Ok(None);
                }
                let mut next = old.clone();
                next.insert("r_items", keep);
                next.insert("u_at", bson_now_ms());
                Ok(Some((next, removed)))
            })
            .await?;

        if let Some((_before, after, removed)) = upd {
            cleared += removed;
            state.redis.index_record_search(&tid, "racks", &rid, &after);
            let a_id = crate::ops::new_uuid();
            let a_doc = doc! {
                "_id": &a_id,
                "tid": &tid,
                "u_n": "Automatic",
                "act": format!("removed {removed} unused rack line(s) (≤ {rc_wt} mg, unused ≥ {rc_n} {rc_u})"),
                "col": "racks",
                "rid": &rid,
                "r_n": gstr(&after, "name"),
                "mth": "SYSTEM",
                "pth": "auto/rack-clear",
                "at": bson_now_ms(),
            };
            let _ = state.db.insert_doc_append(&state.db.main_ks, "audit", &a_id, &a_doc).await;
            let _ = &co_name;
        }
    }

    if cleared > 0 {
        state.redis.publish_changed(&tid, "records", "", true);
    }
    Ok(cleared)
}

/// Hourly loop clearing unused small rack lines on companies with `set.rc_on = true`.
async fn auto_clear_racks(state: Arc<AppState>) {
    sleep(Duration::from_secs(90)).await;
    loop {
        if let Ok(cos) = state
            .db
            .query_idx_docs(
                &state.db.main_ks,
                "companies",
                "set.rc_on_1",
                vec![9, 1],
                None,
                None,
                false,
                false,
                None,
            )
            .await
        {
            for (co, _) in cos {
                if let Err(e) = clear_racks_for_company(&state, &co).await {
                    tracing::warn!("auto_clear_racks {}: {e:#}", gstr(&co, "_id"));
                }
            }
        }
        sleep(Duration::from_secs(3600)).await;
    }
}

async fn purge_company_data(state: &AppState, tid: &str) {
    if tid.is_empty() {
        return;
    }
    let tid_key = encode_str_key(tid);
    if let Ok(cols) = state.db.list_collections(&state.db.main_ks).await {
        for col in cols {
            if matches!(col.as_str(), "companies" | "users" | "backups" | "meta" | "plans") {
                continue;
            }
            if let Ok(docs) = state.db.find_docs_by_tid(&state.db.main_ks, &col, tid).await {
                for (d, _) in docs {
                    let id = gstr(&d, "_id");
                    if !id.is_empty() {
                        let _ = state.db.delete_doc(&state.db.main_ks, &col, &id).await;
                        state.redis.remove_record_search(&id).await;
                    }
                }
            }
        }
    }
    if let Ok(scols) = state.db.list_collections(&state.db.stats_ks).await {
        for col in scols {
            if let Ok(docs) = state.db.find_docs_by_tid(&state.db.stats_ks, &col, tid).await {
                for (d, _) in docs {
                    let id = gstr(&d, "_id");
                    if !id.is_empty() {
                        let _ = state.db.delete_doc(&state.db.stats_ks, &col, &id).await;
                    }
                }
            }
        }
    }
    // Revoke any sessions belonging to users whose primary tenant matches `tid`.
    if let Ok(users) = state
        .db
        .query_idx_docs(&state.db.main_ks, "users", "tid_1", tid_key, None, None, false, false, None)
        .await
    {
        for (u, _) in users {
            let uid = gstr(&u, "_id");
            if !uid.is_empty() {
                let sk = crate::auth::user_sessions_key(&uid);
                let toks = state.redis.smembers_str(&sk).await;
                let sess_keys: Vec<String> = toks.iter().map(|t| crate::auth::session_key(t)).collect();
                if !sess_keys.is_empty() {
                    state.redis.del_many(&sess_keys).await;
                }
                state.redis.del(&sk).await;
                state.auth.hot_users.remove(&uid);
            }
        }
    }
    let _ = state.db.delete_doc(&state.db.main_ks, "profiles", tid).await;
    let _ = state.db.delete_doc(&state.db.main_ks, "companies", tid).await;
    state.auth.hot_companies.remove(tid);
    state.auth.hot_access.remove(tid);
    let _ = tokio::fs::remove_dir_all(crate::ops::upload_path(&state.cfg, tid)).await;
    let _ = &state.db;
}

/// Permanently deletes scheduled-for-deletion users and companies past `del_at` using the `del_at_1` index.
async fn auto_delete_accounts(state: Arc<AppState>) {
    sleep(Duration::from_secs(120)).await;
    loop {
        let now_key = encode_datetime_key(BsonDateTime::from_millis(Utc::now().timestamp_millis()));
        let (due_users, due_cos) = tokio::join!(
            state.db.query_idx_docs_bucketed_ex(
                &state.db.main_ks,
                "users",
                "del_at_1",
                None,
                Some(now_key.clone()),
                false,
                Some(100),
            ),
            state.db.query_idx_docs_bucketed_ex(
                &state.db.main_ks,
                "companies",
                "del_at_1",
                None,
                Some(now_key),
                false,
                Some(100),
            ),
        );

        let mut purged_tids = HashSet::new();
        if let Ok(users) = due_users {
            for (u, _) in users {
                if gbool(&u, "root") {
                    continue;
                }
                let uid = gstr(&u, "_id");
                let role = gstr(&u, "role");
                let sk = crate::auth::user_sessions_key(&uid);
                let toks = state.redis.smembers_str(&sk).await;
                let sess_keys: Vec<String> = toks.iter().map(|t| crate::auth::session_key(t)).collect();
                if !sess_keys.is_empty() {
                    state.redis.del_many(&sess_keys).await;
                }
                state.redis.del(&sk).await;
                if let Ok(pins) = state
                    .db
                    .query_idx_docs(
                        &state.db.main_ks,
                        "mpins",
                        "uid_1",
                        encode_str_key(&uid),
                        None,
                        None,
                        false,
                        false,
                        None,
                    )
                    .await
                {
                    for (p, _) in pins {
                        let _ = state.db.delete_doc(&state.db.main_ks, "mpins", &gstr(&p, "_id")).await;
                    }
                }
                // Only owners cascade-delete their owned firms; team members only remove their user row.
                if role == "owner" {
                    let mut owned: HashSet<String> = HashSet::new();
                    let main_tid = gstr(&u, "tid");
                    if !main_tid.is_empty() {
                        owned.insert(main_tid);
                    }
                    if let Ok(firms) = u.get_array("firms") {
                        for f in firms.iter().filter_map(Bson::as_str) {
                            if !f.is_empty() {
                                owned.insert(f.to_string());
                            }
                        }
                    }
                    for tid in owned {
                        if let Ok(Some((co, _))) = state.db.get_doc(&state.db.main_ks, "companies", &tid).await {
                            let co_own = gstr(&co, "own");
                            if co_own.is_empty() || co_own == uid {
                                purge_company_data(&state, &tid).await;
                                purged_tids.insert(tid);
                            }
                        }
                    }
                }
                let _ = state.db.delete_doc(&state.db.main_ks, "users", &uid).await;
                state.auth.hot_users.remove(&uid);
            }
        }

        if let Ok(cos) = due_cos {
            for (co, _) in cos {
                let tid = gstr(&co, "_id");
                if !tid.is_empty() && !gbool(&co, "root") && !purged_tids.contains(&tid) {
                    purge_company_data(&state, &tid).await;
                }
            }
        }

        if !purged_tids.is_empty() {
            invalidate_all_access(&state).await;
        }
        sleep(Duration::from_secs(3600)).await;
    }
}

fn customer_closing_amount(c: &Document, metal: &str, primary_metal: &str) -> i64 {
    if let Ok(ax) = c.get_document("cl_ax") {
        gi64(ax, metal)
    } else if metal == primary_metal {
        gi64(c, "cl_amt")
    } else {
        0
    }
}

fn customer_closing_fine(c: &Document, metal: &str) -> i64 {
    match metal {
        "Gold" => gi64(c, "cl_fg"),
        "Silver" => gi64(c, "cl_fs"),
        other => c.get_document("cl_fx").ok().map(|fx| gi64(fx, other)).unwrap_or(0),
    }
}

fn days_between_iso(from: &str, to: &str) -> i64 {
    let Ok(f) = NaiveDate::parse_from_str(from, "%Y-%m-%d") else {
        return 0;
    };
    let Ok(t) = NaiveDate::parse_from_str(to, "%Y-%m-%d") else {
        return 0;
    };
    (t - f).num_days().max(0)
}

fn due_alert_check(
    owed_paise: i64,
    owed_fine_mg: i64,
    min_paise: i64,
    min_fine_mg: i64,
    last_payment: &str,
    first_bill: &str,
    today: &str,
    days: i64,
) -> (bool, i64) {
    if days < 1
        || (owed_paise <= 0 && owed_fine_mg <= 0)
        || owed_paise < min_paise
        || owed_fine_mg < min_fine_mg
    {
        return (false, 0);
    }
    let since = if !last_payment.is_empty() {
        last_payment
    } else {
        first_bill
    };
    if since.is_empty() {
        return (false, 0);
    }
    let age = days_between_iso(since, today);
    (age > days, age)
}

/// Hourly loop sending once-per-`due_d`-days customer due notifications and optional emails after 09:00 IST.
async fn auto_customer_dues(state: Arc<AppState>) {
    sleep(Duration::from_secs(480)).await;
    loop {
        if ist_now().hour() < 9 {
            sleep(Duration::from_secs(3600)).await;
            continue;
        }
        let today = ist_today();
        let now = Utc::now();
        if let Ok(cos) = state
            .db
            .query_idx_docs(
                &state.db.main_ks,
                "companies",
                "set.due_on_1",
                vec![9, 1],
                None,
                None,
                false,
                false,
                None,
            )
            .await
        {
            for (co_doc, _) in cos {
                if co_doc.contains_key("del_at") {
                    continue;
                }
                let tid = gstr(&co_doc, "_id");
                let Ok(co) = load_company_fresh(&state.db, &state.auth, &tid).await else {
                    continue;
                };
                let Ok(set) = co_doc.get_document("set") else {
                    continue;
                };
                let due_d = gi64(set, "due_d");
                if !gbool(set, "due_on") || due_d < 1 {
                    continue;
                }
                let min_amt = gi64(set, "due_amt");
                let min_fine = gi64(set, "due_fine");
                let due_ml = gbool(set, "due_ml");

                let (inv_res, pay_res, cust_res) = tokio::join!(
                    state.db.find_docs_by_tid(&state.db.main_ks, "invoices", &tid),
                    state.db.find_docs_by_tid(&state.db.main_ks, "payments", &tid),
                    state.db.find_docs_by_tid(&state.db.main_ks, "customers", &tid),
                );
                let Ok(invs) = inv_res else { continue };
                let Ok(pays) = pay_res else { continue };
                let Ok(custs) = cust_res else { continue };

                // (first, last) dates keyed by (cus_id, bson_metal)
                let mut bill_dates: HashMap<(String, String), (String, String)> = HashMap::new();
                for (d, _) in &invs {
                    if gbool(d, "is_delete") {
                        continue;
                    }
                    if !matches!(gstr(d, "status").as_str(), "issued" | "partial" | "paid") {
                        continue;
                    }
                    let cid = gstr(d, "cus_id");
                    let day = gstr(d, "date");
                    let cb = metal_to_bson(&metal_from_bson(&gstr(d, "c"))).to_string();
                    if cid.is_empty() || day.is_empty() {
                        continue;
                    }
                    let ent = bill_dates
                        .entry((cid, cb))
                        .or_insert_with(|| (day.clone(), day.clone()));
                    if day < ent.0 {
                        ent.0 = day.clone();
                    }
                    if day > ent.1 {
                        ent.1 = day;
                    }
                }

                let mut pay_last: HashMap<(String, String), String> = HashMap::new();
                for (d, _) in &pays {
                    if gbool(d, "is_delete")
                        || gstr(d, "status") != "completed"
                        || gstr(d, "dir") == "paid"
                    {
                        continue;
                    }
                    let cid = gstr(d, "cus_id");
                    let day = gstr(d, "date");
                    let cb = metal_to_bson(&metal_from_bson(&gstr(d, "c"))).to_string();
                    if cid.is_empty() || day.is_empty() {
                        continue;
                    }
                    pay_last
                        .entry((cid, cb))
                        .and_modify(|prev| {
                            if day > *prev {
                                *prev = day.clone();
                            }
                        })
                        .or_insert(day);
                }

                let again_ms = (now - ChronoDur::days(due_d)).timestamp_millis();
                let mut lines: Vec<String> = Vec::new();
                let mut link = "/customers".to_string();

                for (c, _) in &custs {
                    if gbool(c, "is_delete") || gbool(c, "is_settle") {
                        continue;
                    }
                    let pid = gstr(c, "_id");
                    let cname = gstr(c, "name");
                    for m in &co.metals {
                        let owed = customer_closing_amount(c, &m.name, &co.default_metal);
                        let fine = if m.kind == "imitation" {
                            0
                        } else {
                            customer_closing_fine(c, &m.name)
                        };
                        let key = (pid.clone(), metal_to_bson(&m.name).to_string());
                        let (first_bill, last_bill) = bill_dates
                            .get(&key)
                            .map(|(f, l)| (f.as_str(), l.as_str()))
                            .unwrap_or(("", ""));
                        let last_pay = pay_last.get(&key).map(String::as_str).unwrap_or("");
                        let (on, days) = due_alert_check(
                            owed,
                            fine,
                            min_amt,
                            min_fine,
                            last_pay,
                            first_bill,
                            &today,
                            due_d,
                        );
                        if !on {
                            continue;
                        }

                        // Atomic claim per (tid, customer, metal) so repeated ticks / multi-pods never duplicate.
                        let dn_id = format!("{tid}|{pid}|{}", m.name);
                        let claimed = state
                            .db
                            .upsert_doc_with(&state.db.main_ks, "due_notices", &dn_id, |cur| {
                                if let Some(prev) = cur {
                                    let last_at = prev
                                        .get_datetime("at")
                                        .map(|dt| dt.timestamp_millis())
                                        .unwrap_or(0);
                                    if last_at > again_ms {
                                        return Ok(None);
                                    }
                                }
                                Ok(Some((
                                    doc! { "_id": &dn_id, "tid": &tid, "at": bson_now_ms() },
                                    (),
                                )))
                            })
                            .await
                            .ok()
                            .flatten()
                            .is_some();
                        if !claimed {
                            continue;
                        }

                        let mut owes = Vec::new();
                        if owed > 0 {
                            owes.push(rupees(owed));
                        }
                        if fine > 0 {
                            owes.push(format!(
                                "{} g fine {}",
                                grams_label(fine),
                                m.name.to_ascii_lowercase()
                            ));
                        }
                        let mut when = Vec::new();
                        if !last_pay.is_empty() {
                            when.push(format!("last payment {last_pay}"));
                        } else {
                            when.push("no payment yet".to_string());
                            when.push(format!("first bill {first_bill}"));
                        }
                        if !last_bill.is_empty() && last_bill != first_bill {
                            when.push(format!("last bill {last_bill}"));
                        }
                        lines.push(format!(
                            "{cname} owes {} in {}, no payment for {days} days ({})",
                            owes.join(" and "),
                            m.name,
                            when.join(", ")
                        ));
                        link = format!("/customers/{pid}");
                    }
                }

                if !lines.is_empty() {
                    let text = if lines.len() == 1 {
                        lines[0].clone()
                    } else {
                        link = "/customers".to_string();
                        let more = &lines[..lines.len().min(3)];
                        let mut s = format!(
                            "{} customers have not paid for over {due_d} days: {}",
                            lines.len(),
                            more.join("; ")
                        );
                        if lines.len() > 3 {
                            s.push('…');
                        }
                        s
                    };
                    create_notice(&state.db, &tid, "due", &text, &link, "", "").await;

                    if due_ml {
                        let body = format!(
                            "{}.\r\n\r\nSee them in AnnexOne under Customers. Change this in Settings, Notifications, Customer dues.\r\n",
                            lines.join(".\r\n")
                        );
                        let recipients: Vec<String> = if !co.mail_to.is_empty() {
                            co.mail_to.clone()
                        } else if !co.email.is_empty() {
                            vec![co.email.clone()]
                        } else {
                            Vec::new()
                        };
                        for to in recipients {
                            let cfg = state.cfg.clone();
                            let body_c = body.clone();
                            tokio::spawn(async move {
                                let _ = send_mail(&cfg, &to, "Customer dues on AnnexOne", &body_c).await;
                            });
                        }
                    }
                }
            }
        }
        sleep(Duration::from_secs(3600)).await;
    }
}
