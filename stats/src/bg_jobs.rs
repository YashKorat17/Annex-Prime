use std::sync::Arc;
use std::time::Duration;

use bson::{doc, Bson};
use chrono::Utc;
use rustc_hash::FxHashSet;

use crate::docdb::encode_str_key;
use crate::handlers::AppState;
use crate::ops::{bson_now_ms, create_notice, new_uuid};
use crate::records_ext::{gbool, gdt_ms, gi64, gstr};

/// Starts background maintenance loops ported from Go (`rackclear`, `customerdues`, `phonekeys`, `ensureSelfEmployees`, `autoDeleteAccounts`).
pub fn spawn_all_bg_jobs(state: Arc<AppState>) {
    let s1 = state.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(5)).await;
        ensure_self_employees(&s1).await;
        fill_phone_keys(&s1).await;
    });

    let s2 = state.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(3600));
        tick.tick().await;
        loop {
            tick.tick().await;
            auto_clear_racks(&s2).await;
            auto_delete_accounts(&s2).await;
            auto_customer_dues(&s2).await;
        }
    });
}

async fn ensure_self_employees(state: &AppState) {
    let Ok(companies) = state.db.scan_col_docs(&state.db.main_ks, "companies").await else { return };
    let mut created = 0usize;
    for (co, _) in companies {
        let tid = gstr(&co, "_id");
        if tid.is_empty() { continue; }
        let emps = state.db.find_docs_by_tid(&state.db.main_ks, "employees", &tid).await.unwrap_or_default();
        if emps.iter().any(|(d, _)| gstr(d, "e_type") == "self" && !gbool(d, "is_delete")) {
            continue;
        }
        let id = new_uuid();
        let co_name = gstr(&co, "name");
        let code = format!("SELF-{}", &id[..4].to_ascii_uppercase());
        let d = doc! {
            "_id": &id,
            "tid": &tid,
            "code": &code,
            "name": if co_name.is_empty() { "Self" } else { co_name.as_str() },
            "e_type": "self",
            "c_at": bson_now_ms(),
            "u_at": bson_now_ms(),
        };
        if state.db.insert_doc(&state.db.main_ks, "employees", &id, &d).await.is_ok() {
            created += 1;
        }
    }
    if created > 0 {
        tracing::info!("bg_jobs: ensured {created} self employee records");
    }
}

fn phone_key_of(raw: &str) -> String {
    let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
    if digits.len() >= 10 {
        digits[digits.len() - 10..].to_string()
    } else {
        String::new()
    }
}

async fn fill_phone_keys(state: &AppState) {
    let mark = "fill:phk-v1";
    if state.db.get_doc(&state.db.main_ks, "meta", mark).await.ok().flatten().is_some() {
        return;
    }
    let mut updated = 0usize;
    for col in ["customers", "products"] {
        if let Ok(rows) = state.db.scan_col_docs(&state.db.main_ks, col).await {
            for (d, _) in rows {
                if d.contains_key("phk") || gbool(&d, "is_delete") {
                    continue;
                }
                let mut phks: Vec<Bson> = Vec::new();
                if let Ok(arr) = d.get_array("phones") {
                    for p in arr.iter().filter_map(Bson::as_str) {
                        let k = phone_key_of(p);
                        if !k.is_empty() {
                            phks.push(Bson::String(k));
                        }
                    }
                }
                if !phks.is_empty() {
                    let id = gstr(&d, "_id");
                    if state
                        .db
                        .update_doc_with(&state.db.main_ks, col, &id, |old| {
                            let mut n = old.clone();
                            n.insert("phk", phks.clone());
                            Ok(Some((n, ())))
                        })
                        .await
                        .is_ok()
                    {
                        updated += 1;
                    }
                }
            }
        }
    }
    let _ = state
        .db
        .upsert_doc_unchecked(
            &state.db.main_ks,
            "meta",
            mark,
            &doc! { "_id": mark, "at": bson_now_ms(), "n": updated as i64 },
        )
        .await;
}

async fn auto_clear_racks(state: &AppState) {
    let Ok(companies) = state.db.scan_col_docs(&state.db.main_ks, "companies").await else { return };
    let now_ms = Utc::now().timestamp_millis();
    for (co, _) in companies {
        let Ok(set) = co.get_document("set") else { continue };
        if !gbool(set, "rc_on") {
            continue;
        }
        let max_mg = gi64(set, "rc_wt");
        let after = gi64(set, "rc_n");
        let unit = gstr(set, "rc_u");
        let days = if unit == "days" { after } else { after * 30 };
        if days <= 0 { continue; }
        let since_ms = now_ms - days * 86_400_000;
        let since_day = chrono::DateTime::from_timestamp_millis(since_ms)
            .map(|d| d.format("%Y-%m-%d").to_string())
            .unwrap_or_default();
        let tid = gstr(&co, "_id");

        let mut billed: FxHashSet<(String, i64)> = FxHashSet::default();
        for kind in ["invoices", "retail"] {
            let bills = state.db.find_docs_by_tid(&state.db.main_ks, kind, &tid).await.unwrap_or_default();
            for (b, _) in bills {
                if gbool(&b, "is_delete") || gstr(&b, "status") == "draft" || gstr(&b, "date") < since_day {
                    continue;
                }
                if let Ok(lines) = b.get_array("lines") {
                    for l in lines.iter().filter_map(Bson::as_document) {
                        let pid = gstr(l, "pro_id");
                        let st = gi64(l, "s_touch");
                        let touch = if st > 0 { st } else { gi64(l, "touch") };
                        billed.insert((pid, touch));
                    }
                }
            }
        }

        let racks = state.db.find_docs_by_tid(&state.db.main_ks, "racks", &tid).await.unwrap_or_default();
        for (r, _) in racks {
            if gbool(&r, "is_delete") || gbool(&r, "box") { continue; }
            let rid = gstr(&r, "_id");
            let r_updated = gdt_ms(&r, "u_at");
            let Ok(items) = r.get_array("r_items") else { continue };
            let mut keep = Vec::new();
            let mut removed = 0usize;
            for iv in items {
                let Some(it) = iv.as_document() else { continue };
                let wt = gi64(it, "wt");
                let pcs = gi64(it, "pcs");
                let moved = {
                    let u = gdt_ms(it, "u_at");
                    let a = gdt_ms(it, "a_at");
                    if u > 0 { u } else if a > 0 { a } else { r_updated }
                };
                let key = (gstr(it, "pro_id"), gi64(it, "touch"));
                if wt <= max_mg && (wt > 0 || pcs == 0) && moved < since_ms && !billed.contains(&key) {
                    removed += 1;
                } else {
                    keep.push(iv.clone());
                }
            }
            if removed > 0 {
                let total_wt: i64 = keep.iter().filter_map(Bson::as_document).map(|d| gi64(d, "wt")).sum();
                let _ = state
                    .db
                    .update_doc_with(&state.db.main_ks, "racks", &rid, |old| {
                        let mut n = old.clone();
                        n.insert("r_items", keep.clone());
                        n.insert("wt", total_wt);
                        n.insert("u_at", bson_now_ms());
                        Ok(Some((n, ())))
                    })
                    .await;
                state.redis.publish_changed(&tid, "records", "", true);
            }
        }
    }
}

async fn auto_delete_accounts(state: &AppState) {
    let now_ms = Utc::now().timestamp_millis();
    let Ok(users) = state.db.scan_col_docs(&state.db.main_ks, "users").await else { return };
    for (u, _) in users {
        let del_at = gdt_ms(&u, "del_at");
        if del_at > 0 && del_at <= now_ms {
            let uid = gstr(&u, "_id");
            let tid = gstr(&u, "tid");
            tracing::info!("bg_jobs: deleting expired scheduled account {uid}");
            let _ = state.db.delete_doc(&state.db.main_ks, "users", &uid).await;
            let _ = state
                .db
                .update_doc_with(&state.db.main_ks, "companies", &tid, |old| {
                    let mut n = old.clone();
                    n.insert("del_at", bson_now_ms());
                    Ok(Some((n, ())))
                })
                .await;
            state.auth.hot_users.remove(&uid);
            state.auth.hot_companies.remove(&tid);
        }
    }
}

async fn auto_customer_dues(state: &AppState) {
    let Ok(companies) = state.db.scan_col_docs(&state.db.main_ks, "companies").await else { return };
    let today_key = Utc::now().format("%Y-%m-%d").to_string();
    for (co, _) in companies {
        let Ok(set) = co.get_document("set") else { continue };
        if !gbool(set, "due_on") {
            continue;
        }
        let tid = gstr(&co, "_id");
        let min_amt = gi64(set, "due_amt");
        let min_fine = gi64(set, "due_fine");
        let lock_key = format!("annexprime:{}:due-alert:{tid}:{today_key}", state.redis.database());
        if !state.redis.set_nx_ex(&lock_key, "1", 23 * 3600).await.unwrap_or(false) {
            continue;
        }
        let customers = state
            .db
            .query_idx_docs(&state.db.main_ks, "customers", "live_1", encode_str_key(&tid), None, None, false, false, Some(500))
            .await
            .unwrap_or_default();
        let due_count = customers
            .iter()
            .filter(|(c, _)| {
                let cl_amt = gi64(c, "cl_amt").abs();
                let mut cl_fine = gi64(c, "cl_fg").abs().max(gi64(c, "cl_fs").abs());
                if let Ok(fx) = c.get_document("cl_fx") {
                    for v in fx.values() {
                        if let Some(n) = v.as_i64().or_else(|| v.as_i32().map(i64::from)) {
                            cl_fine = cl_fine.max(n.abs());
                        }
                    }
                }
                (min_amt > 0 && cl_amt >= min_amt) || (min_fine > 0 && cl_fine >= min_fine)
            })
            .count();
        if due_count > 0 {
            create_notice(
                &state.db,
                &tid,
                "due",
                &format!("{due_count} party account(s) have pending dues"),
                "/customers",
                "",
                &today_key,
            )
            .await;
        }
    }
}
