use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::Response;
use axum::Json;
use bson::{doc, Bson, DateTime as BsonDateTime, Document};
use chrono::{Datelike, DateTime, NaiveDate, Timelike, Utc};
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};

use crate::auth::{
    access_for, authenticate_actor, enforce_csrf, enforce_plan, enforce_rate_limit_named,
    load_company, require_read, require_write, tab_header, AuthedActor,
};
use crate::docdb::encode_str_key;
use crate::general::handlers::AppState;
use crate::models::{metal_to_bson, Company};
use crate::ops::{
    bson_now_ms, clean_list, code_of, create_notice, ist_now, ist_today, new_uuid, ok_val, rupees,
    set_opt_bool, set_opt_i64, set_opt_str, spawn_audit, title_words, valid_day,
    valid_email, AppErr, MAX_MONEY,
};
use crate::general::planner::{doc_to_planner, set_milestone_days, sync_planner_reminders, tick_milestone, unlink_milestone};

const MAX_REMINDERS: usize = 1000;
const MAX_PAID_HIST: usize = 60;
const MAX_MAIL_TO: usize = 5;
const REMINDER_MAIL_HOUR: u32 = 8;
const MAIL_FOOTER: &str = "\r\n\r\nMark it paid or done in AnnexOne: More apps, Annex Reminder. Change who gets these emails, or turn them off, in the reminder's Email setting.\r\n";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReminderPaid {
    #[serde(default)] pub due_date: String,
    #[serde(default)] pub date: String,
    #[serde(default)] pub amount_paise: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")] pub note: String,
    #[serde(default, skip_serializing_if = "String::is_empty")] pub by: String,
    #[serde(default, skip_serializing_if = "String::is_empty")] pub expense_id: String,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reminder {
    pub id: String,
    #[serde(skip)] pub tenant_id: String,
    pub title: String,
    #[serde(rename = "type")] pub r_type: String,
    pub flow: String,
    pub amount_paise: i64,
    pub due_date: String,
    #[serde(skip)] pub day: i32,
    pub repeat: String,
    #[serde(skip_serializing_if = "is_zero_i32")] pub every: i32,
    #[serde(skip_serializing_if = "String::is_empty")] pub unit: String,
    #[serde(skip_serializing_if = "String::is_empty")] pub until: String,
    #[serde(skip_serializing_if = "is_zero_i32")] pub times: i32,
    pub count: i32,
    #[serde(skip_serializing_if = "String::is_empty")] pub party_kind: String,
    #[serde(skip_serializing_if = "String::is_empty")] pub party_id: String,
    #[serde(skip_serializing_if = "String::is_empty")] pub notes: String,
    pub remind_days: i32,
    pub mail: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")] pub mail_to: Vec<String>,
    #[serde(skip)] pub mail_for: String,
    #[serde(skip)] pub mail_step: i32,
    #[serde(skip)] pub notice_for: String,
    #[serde(skip)] pub notice_step: i32,
    #[serde(skip_serializing_if = "Option::is_none")] pub mailed_at: Option<DateTime<Utc>>,
    pub done: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")] pub paid: Vec<ReminderPaid>,
    #[serde(skip_serializing_if = "String::is_empty")] pub source_kind: String,
    #[serde(skip_serializing_if = "String::is_empty")] pub source_id: String,
    #[serde(skip)] pub created_at: DateTime<Utc>,
    #[serde(skip)] pub created_by: String,
    #[serde(skip)] pub updated_at: DateTime<Utc>,
}

fn is_zero_i32(v: &i32) -> bool { *v == 0 }

#[derive(Clone, Debug, Default)]
pub struct ReminderLink {
    pub kind: String,
    pub id: String,
    pub want: bool,
    pub open: bool,
    pub title: String,
    pub r_type: String,
    pub due: String,
    pub notes: String,
    pub party_kind: String,
    pub party_id: String,
    pub remind_days: i32,
    pub set_days: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReminderInput {
    #[serde(default)] pub title: String,
    #[serde(default, rename = "type")] pub r_type: String,
    #[serde(default)] pub flow: String,
    #[serde(default)] pub amount_paise: i64,
    #[serde(default)] pub due_date: String,
    #[serde(default)] pub repeat: String,
    #[serde(default)] pub every: i32,
    #[serde(default)] pub unit: String,
    #[serde(default)] pub until: String,
    #[serde(default)] pub times: i32,
    #[serde(default)] pub party_kind: String,
    #[serde(default)] pub party_id: String,
    #[serde(default)] pub notes: String,
    #[serde(default)] pub remind_days: i32,
    #[serde(default)] pub mail: bool,
    #[serde(default)] pub mail_to: Vec<String>,
    pub done: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PayBody {
    #[serde(default)] pub undo: bool,
    #[serde(default)] pub date: String,
    #[serde(default)] pub amount_paise: i64,
    #[serde(default)] pub note: String,
    pub expense: Option<bool>,
    #[serde(default)] pub method: String,
    #[serde(default)] pub metal: String,
}

#[derive(Deserialize)]
pub struct LimitQuery { pub limit: Option<i32> }

fn type_label(t: &str) -> &'static str {
    match t {
        "salary" => "Salary",
        "bill" => "Vendor Bill",
        "purchase" => "Purchase Payment",
        "rent" => "Rent",
        "loan" => "Loan / EMI",
        "tax" => "Tax / GST",
        "utility" => "Electricity & Utilities",
        "order" => "Order",
        "milestone" => "Milestone",
        "work" => "Work",
        "task" => "Task",
        "call" => "Phone Call",
        "follow" => "Follow-up",
        "meeting" => "Meeting",
        "delivery" => "Delivery",
        "renewal" => "Renewal",
        "event" => "Birthday / Event",
        _ => "Other",
    }
}

/// is_task: a reminder of something to do, not of money (v1.84). It keeps no amount, files nothing under Expenses, and
/// is marked done instead of paid; repeats, end dates and emails work as on a payment.
fn is_task(t: &str) -> bool {
    matches!(t, "task" | "call" | "follow" | "meeting" | "delivery" | "renewal" | "event")
}

fn valid_type(t: &str) -> bool {
    matches!(t, "salary" | "bill" | "purchase" | "rent" | "loan" | "tax" | "utility" | "other" | "order" | "milestone" | "work") || is_task(t)
}

fn valid_repeat(r: &str) -> bool {
    matches!(r, "once" | "daily" | "weekly" | "biweekly" | "monthly" | "bimonthly" | "quarterly" | "halfyearly" | "yearly" | "custom")
}

fn repeat_step(rep: &str, every: i32, unit: &str) -> (i64, i32) {
    match rep {
        "daily" => (1, 0),
        "weekly" => (7, 0),
        "biweekly" => (14, 0),
        "monthly" => (0, 1),
        "bimonthly" => (0, 2),
        "quarterly" => (0, 3),
        "halfyearly" => (0, 6),
        "yearly" => (0, 12),
        "custom" if every >= 1 => match unit {
            "day" => (every as i64, 0),
            "week" => (7 * every as i64, 0),
            "month" => (0, every),
            "year" => (0, 12 * every),
            _ => (0, 0),
        },
        _ => (0, 0),
    }
}

fn days_in_month(y: i32, m: u32) -> u32 {
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    NaiveDate::from_ymd_opt(ny, nm, 1).and_then(|d| d.pred_opt()).map(|d| d.day()).unwrap_or(28)
}

fn next_due(r: &Reminder) -> String {
    let Ok(t) = NaiveDate::parse_from_str(&r.due_date, "%Y-%m-%d") else { return r.due_date.clone() };
    let (days, months) = repeat_step(&r.repeat, r.every, &r.unit);
    if days > 0 {
        return (t + chrono::Duration::days(days)).format("%Y-%m-%d").to_string();
    }
    if months == 0 { return r.due_date.clone(); }
    let keep_day = if (1..=31).contains(&r.day) { r.day as u32 } else { t.day() };
    let total_m = (t.year() * 12 + (t.month() as i32 - 1)) + months;
    let ny = total_m.div_euclid(12);
    let nm = (total_m.rem_euclid(12) + 1) as u32;
    let last = days_in_month(ny, nm);
    NaiveDate::from_ymd_opt(ny, nm, keep_day.min(last)).map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_else(|| r.due_date.clone())
}

fn reminder_step(r: &Reminder, today: &str) -> i32 {
    if r.done { return 0; }
    let (Ok(due), Ok(now)) = (NaiveDate::parse_from_str(&r.due_date, "%Y-%m-%d"), NaiveDate::parse_from_str(today, "%Y-%m-%d")) else { return 0 };
    let d = (due - now).num_days();
    if d < 0 { 3 } else if d == 0 { 2 } else if d <= r.remind_days as i64 { 1 } else { 0 }
}

fn reminder_when(r: &Reminder, today: &str) -> String {
    if r.done { return "closed".into(); }
    let (Ok(due), Ok(now)) = (NaiveDate::parse_from_str(&r.due_date, "%Y-%m-%d"), NaiveDate::parse_from_str(today, "%Y-%m-%d")) else { return String::new() };
    match (due - now).num_days() {
        d if d < -1 => format!("{} days overdue", -d),
        -1 => "1 day overdue".into(),
        0 => "due today".into(),
        1 => "due tomorrow".into(),
        d => format!("due in {d} days"),
    }
}

fn mail_targets(co: &Company, r: &Reminder) -> Vec<String> {
    if !r.mail_to.is_empty() { return r.mail_to.clone(); }
    if !co.mail_to.is_empty() { return co.mail_to.clone(); }
    if !co.email.is_empty() { return vec![co.email.clone()]; }
    Vec::new()
}

pub fn doc_to_reminder(d: &Document) -> Reminder {
    let paid = d.get_array("paid").ok().map(|arr| {
        arr.iter().filter_map(Bson::as_document).map(|p| ReminderPaid {
            due_date: p.get_str("due").unwrap_or_default().into(),
            date: p.get_str("date").unwrap_or_default().into(),
            amount_paise: p.get_i64("amt").or_else(|_| p.get_i32("amt").map(i64::from)).unwrap_or(0),
            note: p.get_str("note").unwrap_or_default().into(),
            by: p.get_str("by").unwrap_or_default().into(),
            expense_id: p.get_str("exp_id").unwrap_or_default().into(),
        }).collect()
    }).unwrap_or_default();
    let mail_to = d.get_array("ml_to").ok().map(|arr| arr.iter().filter_map(Bson::as_str).map(String::from).collect()).unwrap_or_default();
    Reminder {
        id: d.get_str("_id").unwrap_or_default().into(),
        tenant_id: d.get_str("tid").unwrap_or_default().into(),
        title: d.get_str("title").unwrap_or_default().into(),
        r_type: d.get_str("type").unwrap_or("other").into(),
        flow: d.get_str("flow").unwrap_or_default().into(),
        amount_paise: d.get_i64("amt").or_else(|_| d.get_i32("amt").map(i64::from)).unwrap_or(0),
        due_date: d.get_str("due").unwrap_or_default().into(),
        day: d.get_i32("day").or_else(|_| d.get_i64("day").map(|v| v as i32)).unwrap_or(0),
        repeat: d.get_str("rep").unwrap_or("once").into(),
        every: d.get_i32("every").or_else(|_| d.get_i64("every").map(|v| v as i32)).unwrap_or(0),
        unit: d.get_str("unit").unwrap_or_default().into(),
        until: d.get_str("until").unwrap_or_default().into(),
        times: d.get_i32("times").or_else(|_| d.get_i64("times").map(|v| v as i32)).unwrap_or(0),
        count: d.get_i32("n").or_else(|_| d.get_i64("n").map(|v| v as i32)).unwrap_or(0),
        party_kind: d.get_str("p_kind").unwrap_or_default().into(),
        party_id: d.get_str("p_id").unwrap_or_default().into(),
        notes: d.get_str("notes").unwrap_or_default().into(),
        remind_days: d.get_i32("before").or_else(|_| d.get_i64("before").map(|v| v as i32)).unwrap_or(0),
        mail: d.get_bool("mail").unwrap_or(false),
        mail_to,
        mail_for: d.get_str("ml_for").unwrap_or_default().into(),
        mail_step: d.get_i32("ml_st").or_else(|_| d.get_i64("ml_st").map(|v| v as i32)).unwrap_or(0),
        notice_for: d.get_str("ntf_for").unwrap_or_default().into(),
        notice_step: d.get_i32("ntf_st").or_else(|_| d.get_i64("ntf_st").map(|v| v as i32)).unwrap_or(0),
        mailed_at: d.get_datetime("ml_at").ok().and_then(|t| DateTime::from_timestamp_millis(t.timestamp_millis())),
        done: d.get_bool("done").unwrap_or(false),
        paid,
        source_kind: d.get_str("src_k").unwrap_or_default().into(),
        source_id: d.get_str("src_id").unwrap_or_default().into(),
        created_at: d.get_datetime("c_at").ok().and_then(|t| DateTime::from_timestamp_millis(t.timestamp_millis())).unwrap_or_else(Utc::now),
        created_by: d.get_str("c_by").unwrap_or_default().into(),
        updated_at: d.get_datetime("u_at").ok().and_then(|t| DateTime::from_timestamp_millis(t.timestamp_millis())).unwrap_or_else(Utc::now),
    }
}

pub fn reminder_to_doc(r: &Reminder) -> Document {
    let mut d = doc! {
        "_id": &r.id, "tid": &r.tenant_id, "title": &r.title, "type": &r.r_type,
        "due": &r.due_date, "rep": &r.repeat,
        "c_at": BsonDateTime::from_millis(r.created_at.timestamp_millis()),
        "u_at": BsonDateTime::from_millis(r.updated_at.timestamp_millis()),
    };
    set_opt_str(&mut d, "flow", &r.flow);
    set_opt_i64(&mut d, "amt", r.amount_paise);
    set_opt_i64(&mut d, "day", r.day as i64);
    set_opt_i64(&mut d, "every", r.every as i64);
    set_opt_str(&mut d, "unit", &r.unit);
    set_opt_str(&mut d, "until", &r.until);
    set_opt_i64(&mut d, "times", r.times as i64);
    set_opt_i64(&mut d, "n", r.count as i64);
    set_opt_str(&mut d, "p_kind", &r.party_kind);
    set_opt_str(&mut d, "p_id", &r.party_id);
    set_opt_str(&mut d, "notes", &r.notes);
    set_opt_i64(&mut d, "before", r.remind_days as i64);
    set_opt_bool(&mut d, "mail", r.mail);
    if !r.mail_to.is_empty() { d.insert("ml_to", r.mail_to.clone()); }
    set_opt_str(&mut d, "ml_for", &r.mail_for);
    set_opt_i64(&mut d, "ml_st", r.mail_step as i64);
    set_opt_str(&mut d, "ntf_for", &r.notice_for);
    set_opt_i64(&mut d, "ntf_st", r.notice_step as i64);
    if let Some(ma) = r.mailed_at { d.insert("ml_at", BsonDateTime::from_millis(ma.timestamp_millis())); }
    set_opt_bool(&mut d, "done", r.done);
    if !r.paid.is_empty() {
        let paid: Vec<Bson> = r.paid.iter().map(|p| {
            let mut pd = doc! { "due": &p.due_date, "date": &p.date };
            set_opt_i64(&mut pd, "amt", p.amount_paise);
            set_opt_str(&mut pd, "note", &p.note);
            set_opt_str(&mut pd, "by", &p.by);
            set_opt_str(&mut pd, "exp_id", &p.expense_id);
            Bson::Document(pd)
        }).collect();
        d.insert("paid", paid);
    }
    set_opt_str(&mut d, "src_k", &r.source_kind);
    set_opt_str(&mut d, "src_id", &r.source_id);
    set_opt_str(&mut d, "c_by", &r.created_by);
    d
}

fn link_title(s: &str) -> String {
    let mut t: String = s.trim().chars().take(100).collect();
    if t.chars().count() < 2 { t.push_str(" reminder"); }
    t
}

fn link_notes(s: &str) -> String {
    let t = s.trim();
    if t.chars().count() > 500 {
        let mut out: String = t.chars().take(499).collect();
        out.push('…');
        out
    } else {
        t.to_string()
    }
}

pub async fn sync_reminder(state: &AppState, tid: &str, l: ReminderLink) -> Result<bool, AppErr> {
    let mut uk = encode_str_key(tid);
    uk.extend_from_slice(&encode_str_key(&l.kind));
    uk.extend_from_slice(&encode_str_key(&l.id));
    let existing = state.db.find_one_unique(&state.db.main_db, "reminders", "tid_1_src_k_1_src_id_1", &uk).await?;
    if !l.want || !valid_day(&l.due) {
        let Some((d, _)) = existing else { return Ok(false); };
        let id = d.get_str("_id").unwrap_or_default();
        let _ = state.db.delete_doc(&state.db.main_db, "reminders", id).await?;
        return Ok(true);
    }
    let now = DateTime::from_timestamp_millis(Utc::now().timestamp_millis()).unwrap_or_else(Utc::now);
    let title = link_title(&l.title);
    let notes = link_notes(&l.notes);
    let day = NaiveDate::parse_from_str(&l.due, "%Y-%m-%d").map(|d| d.day() as i32).unwrap_or(1);

    let Some((old_doc, ver)) = existing else {
        if !l.open { return Ok(false); }
        let cnt = state.db.count_idx(&state.db.main_db, "reminders", "tid_1_due_1__id_1", encode_str_key(tid), None, None).await.unwrap_or(0);
        if cnt as usize >= MAX_REMINDERS { return Ok(false); }
        let r = Reminder {
            id: new_uuid(), tenant_id: tid.into(), title, r_type: l.r_type, due_date: l.due, day,
            repeat: "once".into(), party_kind: l.party_kind, party_id: l.party_id, notes,
            remind_days: l.remind_days.clamp(0, 60), source_kind: l.kind, source_id: l.id,
            created_at: now, updated_at: now, ..Default::default()
        };
        let doc = reminder_to_doc(&r);
        state.db.insert_doc(&state.db.main_db, "reminders", &r.id, &doc).await?;
        if l.open { notify_if_due(state, &r).await; }
        return Ok(true);
    };

    let r = doc_to_reminder(&old_doc);
    let mut next = r.clone();
    next.title = title; next.r_type = l.r_type; next.repeat = "once".into();
    next.every = 0; next.unit.clear(); next.until.clear(); next.times = 0;
    next.party_kind = l.party_kind; next.party_id = l.party_id; next.notes = notes;
    next.done = !l.open;
    if l.kind == "orders" && l.open && r.done && r.due_date == l.due && r.paid.last().is_some_and(|p| p.due_date == l.due) {
        next.done = true;
    }
    if next.due_date != l.due { next.due_date = l.due; next.day = day; }
    if l.set_days { next.remind_days = l.remind_days.clamp(0, 60); }
    if next.remind_days == r.remind_days && next.title == r.title && next.r_type == r.r_type && next.repeat == r.repeat
        && next.party_kind == r.party_kind && next.party_id == r.party_id && next.notes == r.notes && next.done == r.done && next.due_date == r.due_date {
        return Ok(false);
    }
    next.updated_at = now;
    let nd = reminder_to_doc(&next);
    let _ = state.db.replace_doc_cas(&state.db.main_db, "reminders", &r.id, ver, &old_doc, &nd).await?;
    if !next.done { notify_if_due(state, &next).await; }
    Ok(true)
}

async fn party_name(state: &AppState, tid: &str, kind: &str, id: &str) -> String {
    if id.is_empty() || (kind != "customers" && kind != "employees") { return String::new(); }
    state.db.get_doc(&state.db.main_db, kind, id).await.ok().flatten()
        .filter(|(d, _)| d.get_str("tid").ok() == Some(tid) && !d.get_bool("is_delete").unwrap_or(false))
        .and_then(|(d, _)| d.get_str("name").ok().map(String::from))
        .unwrap_or_default()
}

async fn notify_if_due(state: &AppState, r: &Reminder) {
    if r.done || r.due_date.is_empty() { return; }
    let today = ist_today();
    let step = reminder_step(r, &today);
    if step <= 0 || (r.notice_for == r.due_date && r.notice_step >= step) { return; }
    let claimed = state.db.update_doc_with(&state.db.main_db, "reminders", &r.id, |old| {
        if old.get_str("tid").ok() != Some(r.tenant_id.as_str()) || old.get_bool("done").unwrap_or(false) || old.get_str("due").ok() != Some(r.due_date.as_str()) {
            return Ok(None);
        }
        let cur_for = old.get_str("ntf_for").unwrap_or("");
        let cur_st = old.get_i32("ntf_st").or_else(|_| old.get_i64("ntf_st").map(|v| v as i32)).unwrap_or(0);
        if cur_for == r.due_date && cur_st >= step { return Ok(None); }
        let mut next = old.clone();
        next.insert("ntf_for", &r.due_date);
        next.insert("ntf_st", step);
        Ok(Some((next, ())))
    }).await.ok().flatten().is_some();
    if !claimed { return; }
    let mut text = format!("{} · {}", r.title, reminder_when(r, &today));
    if r.amount_paise > 0 { text.push_str(&format!(" ({})", rupees(r.amount_paise))); }
    let p = party_name(state, &r.tenant_id, &r.party_kind, &r.party_id).await;
    let from = if p.is_empty() { type_label(&r.r_type).to_string() } else { p };
    create_notice(&state.db, &r.tenant_id, "reminder", &text, "/reminders", &from, &r.title).await;
    state.redis.publish_changed(&r.tenant_id, "notices", "", false);
}

async fn clean_reminder(state: &AppState, tid: &str, inp: &mut ReminderInput) -> Result<(), AppErr> {
    inp.title = title_words(&inp.title);
    inp.notes = inp.notes.trim().to_string();
    if inp.flow != "receive" { inp.flow.clear(); }
    if is_task(&inp.r_type) { inp.flow.clear(); inp.amount_paise = 0; }
    inp.until = inp.until.trim().to_string();
    if inp.repeat != "custom" { inp.every = 0; inp.unit.clear(); }
    if inp.repeat == "once" { inp.until.clear(); inp.times = 0; }
    let addrs = clean_list(std::mem::take(&mut inp.mail_to));
    for e in &addrs {
        if !valid_email(e) { return Err(AppErr::Biz(format!("{e} is not an email address"))); }
    }
    inp.mail_to = addrs;
    if !(2..=100).contains(&inp.title.chars().count()) {
        return Err(AppErr::Biz("Name the reminder in 2–100 characters, such as Shop Rent or Salary".into()));
    }
    if !valid_type(&inp.r_type) { return Err(AppErr::Biz("Choose what the reminder is for".into())); }
    if !(0..=MAX_MONEY).contains(&inp.amount_paise) { return Err(AppErr::Biz("The amount is outside the supported range".into())); }
    if !valid_day(&inp.due_date) { return Err(AppErr::Biz("Choose the date it is due".into())); }
    if !valid_repeat(&inp.repeat) { return Err(AppErr::Biz("Choose how often it repeats".into())); }
    if inp.repeat == "custom" && (!(1..=365).contains(&inp.every) || !matches!(inp.unit.as_str(), "day" | "week" | "month" | "year")) {
        return Err(AppErr::Biz("Repeat every 1–365 days, weeks, months or years".into()));
    }
    if !inp.until.is_empty() && (!valid_day(&inp.until) || inp.until < inp.due_date) {
        return Err(AppErr::Biz("The end date is on or after the date it is due".into()));
    }
    if !(0..=1000).contains(&inp.times) { return Err(AppErr::Biz("End after 1–1,000 times, or never".into())); }
    if inp.notes.chars().count() > 500 { return Err(AppErr::Biz("Notes are up to 500 characters".into())); }
    if !(0..=60).contains(&inp.remind_days) { return Err(AppErr::Biz("Remind 0–60 days before".into())); }
    if inp.mail_to.len() > MAX_MAIL_TO { return Err(AppErr::Biz("A reminder emails up to 5 addresses".into())); }
    if !inp.party_kind.is_empty() && inp.party_kind != "customers" && inp.party_kind != "employees" {
        return Err(AppErr::Biz("A reminder is for an employee, a customer or supplier, or no one".into()));
    }
    if inp.party_kind.is_empty() || inp.party_id.is_empty() {
        inp.party_kind.clear(); inp.party_id.clear();
        return Ok(());
    }
    let ok = state.db.get_doc(&state.db.main_db, &inp.party_kind, &inp.party_id).await?.is_some_and(|(d, _)| {
        d.get_str("tid").ok() == Some(tid) && !d.get_bool("is_delete").unwrap_or(false) && !d.get_bool("is_settle").unwrap_or(false)
    });
    if !ok { return Err(AppErr::Biz("The person this reminder is for was removed; choose another".into())); }
    Ok(())
}

async fn auth_reminders(state: &AppState, method: &Method, headers: &HeaderMap, write: bool) -> Result<AuthedActor, Response> {
    let actor = authenticate_actor(headers, &state.db, &state.redis, &state.auth).await?;
    enforce_csrf(method, headers, &actor)?;
    enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await?;
    enforce_plan(&actor, "reminders", &state.db, &state.redis, &state.auth).await?;
    if write { require_write(&actor, "expenses")?; } else { require_read(&actor, "expenses")?; }
    Ok(actor)
}

/// GET /api/reminders?limit=
pub async fn list_reminders(State(state): State<Arc<AppState>>, headers: HeaderMap, Query(q): Query<LimitQuery>) -> Response {
    let actor = match auth_reminders(&state, &Method::GET, &headers, false).await { Ok(a) => a, Err(r) => return r };
    let limit = q.limit.unwrap_or(15).clamp(1, MAX_REMINDERS as i32);
    match state.db.query_idx_docs(&state.db.main_db, "reminders", "tid_1_due_1__id_1", encode_str_key(&actor.tenant_id), None, None, false, false, Some(limit)).await {
        Ok(docs) => {
            let list: Vec<Reminder> = docs.into_iter().map(|(d, _)| doc_to_reminder(&d)).collect();
            ok_val(StatusCode::OK, "Reminders", list)
        }
        Err(e) => AppErr::from(e).into_response("list_reminders"),
    }
}

/// POST /api/reminders
pub async fn create_reminder(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(mut inp): Json<ReminderInput>) -> Response {
    let actor = match auth_reminders(&state, &Method::POST, &headers, true).await { Ok(a) => a, Err(r) => return r };
    let tab = tab_header(&headers);
    let tid = &actor.tenant_id;
    if let Err(e) = clean_reminder(&state, tid, &mut inp).await { return e.into_response("create_reminder"); }
    let cnt = state.db.count_idx(&state.db.main_db, "reminders", "tid_1_due_1__id_1", encode_str_key(tid), None, None).await.unwrap_or(0);
    if cnt as usize >= MAX_REMINDERS {
        return AppErr::Biz("A company keeps up to 1,000 reminders; delete old ones first".into()).into_response("create_reminder");
    }
    let day = NaiveDate::parse_from_str(&inp.due_date, "%Y-%m-%d").map(|d| d.day() as i32).unwrap_or(1);
    let now = DateTime::from_timestamp_millis(Utc::now().timestamp_millis()).unwrap_or_else(Utc::now);
    let r = Reminder {
        id: new_uuid(), tenant_id: tid.clone(), title: inp.title, r_type: inp.r_type, flow: inp.flow,
        amount_paise: inp.amount_paise, due_date: inp.due_date, day, repeat: inp.repeat, every: inp.every,
        unit: inp.unit, until: inp.until, times: inp.times, party_kind: inp.party_kind, party_id: inp.party_id,
        notes: inp.notes, remind_days: inp.remind_days, mail: inp.mail, mail_to: inp.mail_to,
        created_at: now, created_by: actor.user_id.clone(), updated_at: now, ..Default::default()
    };
    if let Err(e) = state.db.insert_doc(&state.db.main_db, "reminders", &r.id, &reminder_to_doc(&r)).await {
        return AppErr::from(e).into_response("create_reminder");
    }
    notify_if_due(&state, &r).await;
    state.redis.publish_changed(tid, "reminders", &tab, false);
    spawn_audit(&state.db, &actor, "created reminder", "reminders", &r.id, &r.title, "POST", "/api/reminders", None::<&Reminder>, Some(&r));
    ok_val(StatusCode::CREATED, &format!("Reminder {} saved", r.title), r)
}

/// PATCH /api/reminders/:id
pub async fn update_reminder(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>, Json(mut inp): Json<ReminderInput>) -> Response {
    let actor = match auth_reminders(&state, &Method::PATCH, &headers, true).await { Ok(a) => a, Err(r) => return r };
    let tab = tab_header(&headers);
    let tid = &actor.tenant_id;
    if let Err(e) = clean_reminder(&state, tid, &mut inp).await { return e.into_response("update_reminder"); }
    let Ok(Some((old_doc, ver))) = state.db.get_doc(&state.db.main_db, "reminders", &id).await else {
        return AppErr::Biz("This reminder was deleted".into()).into_response("update_reminder");
    };
    if old_doc.get_str("tid").ok() != Some(tid.as_str()) {
        return AppErr::Biz("This reminder was deleted".into()).into_response("update_reminder");
    }
    let before = doc_to_reminder(&old_doc);
    if let Err(r) = may_change(&actor, &before) { return r; }
    let mut saved = before.clone();
    let now = DateTime::from_timestamp_millis(Utc::now().timestamp_millis()).unwrap_or_else(Utc::now);
    saved.updated_at = now;
    saved.notes = inp.notes; saved.remind_days = inp.remind_days; saved.mail = inp.mail; saved.mail_to = inp.mail_to; saved.flow = inp.flow;
    if before.source_kind.is_empty() {
        saved.title = inp.title; saved.r_type = inp.r_type; saved.amount_paise = inp.amount_paise;
        saved.repeat = inp.repeat; saved.every = inp.every; saved.unit = inp.unit; saved.until = inp.until; saved.times = inp.times;
        saved.party_kind = inp.party_kind; saved.party_id = inp.party_id;
        if inp.due_date != before.due_date {
            saved.day = NaiveDate::parse_from_str(&inp.due_date, "%Y-%m-%d").map(|d| d.day() as i32).unwrap_or(1);
            saved.due_date = inp.due_date;
        }
        if let Some(d) = inp.done { saved.done = d; }
    }
    match state.db.replace_doc_cas(&state.db.main_db, "reminders", &id, ver, &old_doc, &reminder_to_doc(&saved)).await {
        Ok(true) => {}
        Ok(false) => return AppErr::Conflict("This reminder changed meanwhile; try again".into()).into_response("update_reminder"),
        Err(e) => return AppErr::from(e).into_response("update_reminder"),
    }
    if saved.source_kind == "planners" && saved.remind_days != before.remind_days {
        let _ = set_milestone_days(&state, tid, &saved.source_id, saved.remind_days).await;
        state.redis.publish_changed(tid, "planner", "", false);
    }
    notify_if_due(&state, &saved).await;
    state.redis.publish_changed(tid, "reminders", &tab, false);
    spawn_audit(&state.db, &actor, "updated reminder", "reminders", &saved.id, &saved.title, "PATCH", &format!("/api/reminders/{id}"), Some(&before), Some(&saved));
    ok_val(StatusCode::OK, &format!("Reminder {} saved", saved.title), saved)
}

/// DELETE /api/reminders/:id
pub async fn delete_reminder(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let actor = match auth_reminders(&state, &Method::DELETE, &headers, true).await { Ok(a) => a, Err(r) => return r };
    let tab = tab_header(&headers);
    let tid = &actor.tenant_id;
    let Ok(Some((old_doc, _))) = state.db.get_doc(&state.db.main_db, "reminders", &id).await else {
        return AppErr::Biz("This reminder was deleted".into()).into_response("delete_reminder");
    };
    if old_doc.get_str("tid").ok() != Some(tid.as_str()) {
        return AppErr::Biz("This reminder was deleted".into()).into_response("delete_reminder");
    }
    let gone = doc_to_reminder(&old_doc);
    if let Err(r) = may_change(&actor, &gone) { return r; }
    let _ = state.db.delete_doc(&state.db.main_db, "reminders", &gone.id).await;
    match gone.source_kind.as_str() {
        "orders" => {
            let _ = state.db.update_doc_with(&state.db.main_db, "orders", &gone.source_id, |old| {
                if old.get_str("tid").ok() != Some(tid.as_str()) { return Ok(None); }
                let mut next = old.clone();
                next.remove("remind");
                Ok(Some((next, ())))
            }).await;
            state.redis.publish_changed(tid, "records", "", true);
        }
        "planners" => {
            let _ = unlink_milestone(&state, tid, &gone.source_id).await;
            state.redis.publish_changed(tid, "planner", "", false);
        }
        _ => {}
    }
    state.redis.publish_changed(tid, "reminders", &tab, false);
    spawn_audit(&state.db, &actor, "deleted reminder", "reminders", &gone.id, &gone.title, "DELETE", &format!("/api/reminders/{id}"), Some(&gone), None::<&Reminder>);
    ok_val(StatusCode::OK, &format!("Reminder {} deleted", gone.title), serde_json::Value::Null)
}

/// POST /api/reminders/:id/paid
pub async fn pay_reminder(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>, Json(mut inp): Json<PayBody>) -> Response {
    let actor = match auth_reminders(&state, &Method::POST, &headers, true).await { Ok(a) => a, Err(r) => return r };
    let tab = tab_header(&headers);
    let tid = &actor.tenant_id;
    inp.method = inp.method.trim().to_string();
    if inp.method.len() > 40 {
        return AppErr::Bad("Choose how it was paid".into()).into_response("pay_reminder");
    }
    if !inp.undo {
        inp.note = inp.note.trim().to_string();
        if !valid_day(&inp.date) || !(0..=MAX_MONEY).contains(&inp.amount_paise) || inp.note.chars().count() > 200 {
            return AppErr::Bad("Enter the date it was paid, an amount of zero or more and a note of up to 200 characters".into()).into_response("pay_reminder");
        }
    }
    let Ok(Some((old_doc, ver))) = state.db.get_doc(&state.db.main_db, "reminders", &id).await else {
        return AppErr::Biz("This reminder was deleted".into()).into_response("pay_reminder");
    };
    if old_doc.get_str("tid").ok() != Some(tid.as_str()) {
        return AppErr::Biz("This reminder was deleted".into()).into_response("pay_reminder");
    }
    let before = doc_to_reminder(&old_doc);
    if let Err(r) = may_change(&actor, &before) { return r; }
    let task = is_task(&before.r_type);
    if task { inp.amount_paise = 0; inp.expense = Some(false); }
    let did = if task { "done" } else { "paid" };
    let mut saved = before.clone();
    saved.updated_at = DateTime::from_timestamp_millis(Utc::now().timestamp_millis()).unwrap_or_else(Utc::now);
    let mut exp_changed = false;

    let action: &str;

    let (mut new_expense, mut drop_expense) = (None::<Document>, String::new());
    let msg: String = if inp.undo {
        action = if task { "opened reminder again" } else { "took back reminder payment" };
        let Some(last) = saved.paid.pop() else {
            return AppErr::Biz(format!("Nothing was marked {did} on this reminder")).into_response("pay_reminder");
        };
        saved.due_date = last.due_date;
        saved.done = false;
        saved.count = saved.count.max(before.paid.len() as i32).saturating_sub(1).max(0);
        let mut m = if task { format!("{} is due on {} again", saved.title, saved.due_date) } else { format!("Payment taken back; {} is due on {} again", saved.title, saved.due_date) };
        if !last.expense_id.is_empty() {
            let old_e = state.db.get_doc(&state.db.main_db, "expenses", &last.expense_id).await.ok().flatten().map(|(d, _)| d);
            if let Some(old_e) = old_e.filter(|d| d.get_str("tid").ok() == Some(tid.as_str()) && !d.get_bool("is_delete").unwrap_or(false)) {
                exp_changed = true;
                m.push_str(&format!(", and expense {} is taken off", old_e.get_str("code").unwrap_or_default()));
                drop_expense = last.expense_id;
            }
        }
        m
    } else {
        action = if task { "finished reminder" } else { "paid reminder" };
        if before.done {
            return AppErr::Biz(format!("This reminder is closed; open it again to mark it {did}")).into_response("pay_reminder");
        }
        let mut paid = ReminderPaid {
            due_date: before.due_date.clone(), date: inp.date.clone(), amount_paise: inp.amount_paise,
            note: inp.note.clone(), by: actor.name.clone(), expense_id: String::new(),
        };
        let mut added_code = String::new();
        if inp.expense.unwrap_or(true) && inp.amount_paise > 0 && before.source_kind.is_empty() {
            let co = load_company(&state.db, &state.auth, tid).await.unwrap_or_default();
            let metal = if co.known_metal(&inp.metal) { inp.metal.clone() } else { co.first_metal() };
            let mut notes = Vec::new();
            if !paid.note.is_empty() { notes.push(paid.note.clone()); }
            let pn = party_name(&state, tid, &before.party_kind, &before.party_id).await;
            if !pn.is_empty() { notes.push(format!("For {pn}")); }
            notes.push(format!("From Annex Reminder, due {}", paid.due_date));
            let ename = {
                let t = title_words(&before.title);
                if t.chars().count() < 2 { type_label(&before.r_type).to_string() } else { t }
            };
            let eid = new_uuid();
            let code = code_of("EXP", &eid);
            let now = bson_now_ms();
            let mut ed = doc! {
                "_id": &eid, "tid": tid, "code": &code, "name": &ename, "cat": type_label(&before.r_type),
                "amt": paid.amount_paise, "method": if inp.method.is_empty() { "Cash" } else { inp.method.as_str() },
                "date": &paid.date, "notes": notes.join(" · "), "c": metal_to_bson(&metal),
                "status": "recorded", "rem_id": &before.id, "c_at": now, "u_at": now,
            };
            if before.flow == "receive" { ed.insert("dir", "income"); }
            new_expense = Some(ed);
            paid.expense_id = eid;
            added_code = code;
            exp_changed = true;
        }
        saved.paid.push(paid);
        if saved.paid.len() > MAX_PAID_HIST {
            let drain = saved.paid.len() - MAX_PAID_HIST;
            saved.paid.drain(0..drain);
        }
        saved.count = before.count.max(before.paid.len() as i32) + 1;
        let next_d = next_due(&before);
        let mut m = if !before.source_kind.is_empty() {
            saved.done = true; format!("{} done and closed", saved.title)
        } else if before.repeat == "once" {
            saved.done = true; format!("{} {did} and closed", saved.title)
        } else if before.times > 0 && saved.count >= before.times {
            saved.done = true; format!("{} {did}; that was {} of {}, so it closed", saved.title, saved.count, before.times)
        } else if !before.until.is_empty() && next_d > before.until {
            saved.done = true; format!("{} {did}; it ended on {}, so it closed", saved.title, before.until)
        } else {
            saved.due_date = next_d; format!("{} {did}; next due on {}", saved.title, saved.due_date)
        };
        if !added_code.is_empty() { m.push_str(&format!(" · added to Expenses as {added_code}")); }
        m
    };

    // The reminder and its expense are saved together or not at all.
    let done = crate::ops::tx(|| async {
        if !state.db.replace_doc_cas(&state.db.main_db, "reminders", &id, ver, &old_doc, &reminder_to_doc(&saved)).await? {
            return Err(AppErr::Conflict("This reminder changed meanwhile; try again".into()));
        }
        if let Some(ed) = &new_expense {
            state.db.insert_doc(&state.db.main_db, "expenses", ed.get_str("_id").unwrap_or_default(), ed).await?;
        }
        if !drop_expense.is_empty() {
            let now = bson_now_ms();
            state.db.update_doc_with(&state.db.main_db, "expenses", &drop_expense, |old| {
                let mut next = old.clone();
                next.insert("is_delete", true); next.insert("d_at", now); next.insert("d_by", &actor.user_id); next.insert("u_at", now);
                Ok(Some((next, ())))
            }).await?;
        }
        Ok(())
    })
    .await;
    if let Err(e) = done { return e.into_response("pay_reminder"); }
    if saved.source_kind == "planners" {
        let _ = tick_milestone(&state, tid, &saved.source_id, saved.done, &inp.date).await;
        state.redis.publish_changed(tid, "planner", "", false);
    }
    if exp_changed { state.redis.publish_changed(tid, "records", "", true); }
    state.redis.publish_changed(tid, "reminders", &tab, false);
    spawn_audit(&state.db, &actor, action, "reminders", &saved.id, &saved.title, "POST", &format!("/api/reminders/{id}/paid"), Some(&before), Some(&saved));
    ok_val(StatusCode::OK, &msg, saved)
}

/// POST /api/reminders/:id/email
pub async fn email_reminder(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let actor = match auth_reminders(&state, &Method::POST, &headers, true).await { Ok(a) => a, Err(r) => return r };
    let tid = &actor.tenant_id;
    let Ok(Some((old_doc, _))) = state.db.get_doc(&state.db.main_db, "reminders", &id).await else {
        return AppErr::Biz("This reminder was deleted".into()).into_response("email_reminder");
    };
    if old_doc.get_str("tid").ok() != Some(tid.as_str()) {
        return AppErr::Biz("This reminder was deleted".into()).into_response("email_reminder");
    }
    let r = doc_to_reminder(&old_doc);
    let co = match load_company(&state.db, &state.auth, tid).await { Ok(c) => c, Err(e) => return AppErr::Internal(e).into_response("email_reminder") };
    let to = mail_targets(&co, &r);
    if to.is_empty() {
        return AppErr::Bad("Add an email address to the reminder, or one under Settings, Notifications".into()).into_response("email_reminder");
    }
    let rkey = format!("annexprime:{}:reminder-mail:{}", state.db.main_db, r.id);
    if !state.redis.set_nx_ex(&rkey, "1", 60).await.unwrap_or(true) {
        return AppErr::TooMany("This reminder was just emailed; try again in a minute".into()).into_response("email_reminder");
    }
    let today = ist_today();
    let party = party_name(&state, tid, &r.party_kind, &r.party_id).await;
    let subject = format!("Reminder: {}, {}", r.title, reminder_when(&r, &today));
    let body = format!("To remember at {}:\r\n\r\n{}{}", co.name, reminder_line(&r, &party, &today), MAIL_FOOTER);
    let Some(a) = super::live::app() else { return AppErr::BadGateway("The email could not be sent; try again in a while".into()).into_response("email_reminder") };
    let mut sent = Vec::new();
    for addr in to {
        if !mail_room(&state, tid).await { return AppErr::TooMany("Your company sent 200 reminder emails today; the rest can go tomorrow".into()).into_response("email_reminder"); }
        if super::mail::send(&a, &addr, &subject, &body).await.is_ok() { sent.push(addr); }
    }
    if sent.is_empty() {
        return AppErr::BadGateway("The email could not be sent; try again in a while".into()).into_response("email_reminder");
    }
    let now = bson_now_ms();
    let _ = state.db.update_doc_with(&state.db.main_db, "reminders", &r.id, |old| {
        let mut n = old.clone(); n.insert("ml_at", now); Ok(Some((n, ())))
    }).await;
    ok_val(StatusCode::OK, &format!("Emailed {} to {}", r.title, sent.join(", ")), serde_json::Value::Null)
}

/// mail_room counts one reminder email of a company: 200 a day. A reminder goes to any address its writer typed, so
/// without a limit a company could mail strangers in AnnexOne's name.
async fn mail_room(state: &AppState, tid: &str) -> bool {
    state.redis.incr_rate_limit(&format!("annexprime:limit:reminder-mail:{tid}"), 86400).await.is_ok_and(|n| n <= 200)
}

/// may_change says whether a person may change a reminder: one kept by a planner or an order also ticks its milestone or
/// its order, so it takes the right to change those.
fn may_change(actor: &AuthedActor, r: &Reminder) -> Result<(), Response> {
    match r.source_kind.as_str() {
        "" => Ok(()),
        "planners" => require_write(actor, "planner"),
        kind => require_write(actor, kind),
    }
}

fn reminder_line(r: &Reminder, party: &str, today: &str) -> String {
    let mut line = format!("- {}", r.title);
    if r.amount_paise > 0 { line.push_str(&format!(": {}", rupees(r.amount_paise))); }
    line.push_str(&format!(", {} ({})", reminder_when(r, today), r.due_date));
    if !party.is_empty() { line.push_str(&format!(", for {party}")); }
    if !r.notes.is_empty() {
        line.push_str("\r\n  ");
        line.push_str(&r.notes.split_whitespace().collect::<Vec<_>>().join(" "));
    }
    line
}

// ---------- Background loops ----------

pub fn spawn_reminder_loops(state: Arc<AppState>) {
    let s1 = state.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(25)).await;
        loop {
            super::lead::turn().await;
            run_mail_and_notices(&s1).await;
            tokio::time::sleep(Duration::from_secs(1800)).await;
        }
    });
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(180)).await;
        loop {
            super::lead::turn().await;
            run_due_coordinator(&state).await;
            tokio::time::sleep(Duration::from_secs(3600)).await;
        }
    });
}

async fn run_mail_and_notices(state: &AppState) {
    let now_ist = ist_now();
    let today = now_ist.format("%Y-%m-%d").to_string();
    let horizon = (now_ist.date_naive() + chrono::Duration::days(60)).format("%Y-%m-%d").to_string();
    let mailing = now_ist.hour() >= REMINDER_MAIL_HOUR;
    let Some(a) = super::live::app() else { return };

    // Every company's open reminders go by once, and only those with something to say now are kept, so no company's
    // many reminders keep another's from being read.
    let mut by_co: FxHashMap<String, Vec<(Reminder, i32)>> = FxHashMap::default();
    let read = a.db.collection("reminders").scan_each(doc! {"due": {"$gt": "", "$lte": &horizon}, "done": {"$ne": true}}, |d| {
        let r = doc_to_reminder(&d);
        let step = reminder_step(&r, &today);
        let notice = r.notice_for != r.due_date || r.notice_step < step;
        let mail = mailing && r.mail && (r.mail_for != r.due_date || r.mail_step < step);
        if step > 0 && (notice || mail) { by_co.entry(r.tenant_id.clone()).or_default().push((r, step)); }
        Ok(())
    }).await;
    if let Err(e) = read { tracing::warn!("reading due reminders: {e}"); }

    for (tid, due) in by_co {
        // A suspended company, or one whose plan ended, gets no notices and sends no mail.
        if !access_for(&state.db, &state.redis, &state.auth, &tid).await.is_ok_and(|x| x.suspended.is_empty() && x.has("reminders")) { continue; }
        let mut list = Vec::new();
        for (r, step) in due {
            if r.notice_for != r.due_date || r.notice_step < step { notify_if_due(state, &r).await; }
            if mailing && r.mail && (r.mail_for != r.due_date || r.mail_step < step) { list.push((r, step)); }
        }
        if list.is_empty() { continue; }
        let Ok(co) = load_company(&state.db, &state.auth, &tid).await else { continue };
        if co.deleting { continue; }
        let mut lines: FxHashMap<String, Vec<String>> = FxHashMap::default();
        for (r, step) in list {
            let claimed = state.db.update_doc_with(&state.db.main_db, "reminders", &r.id, |old| {
                if old.get_bool("done").unwrap_or(false) || old.get_str("due").ok() != Some(r.due_date.as_str()) { return Ok(None); }
                let cf = old.get_str("ml_for").unwrap_or("");
                let cs = old.get_i32("ml_st").or_else(|_| old.get_i64("ml_st").map(|v| v as i32)).unwrap_or(0);
                if cf == r.due_date && cs >= step { return Ok(None); }
                let mut n = old.clone(); n.insert("ml_for", &r.due_date); n.insert("ml_st", step); n.insert("ml_at", bson_now_ms());
                Ok(Some((n, ())))
            }).await.ok().flatten().is_some();
            if !claimed { continue; }
            let p = party_name(state, &tid, &r.party_kind, &r.party_id).await;
            let ln = reminder_line(&r, &p, &today);
            for addr in mail_targets(&co, &r) {
                lines.entry(addr).or_default().push(ln.clone());
            }
        }
        for (addr, body_lines) in lines {
            if !mail_room(state, &tid).await { break; }
            let subject = format!("Reminder: {} thing(s) to remember at {}", body_lines.len(), co.name);
            let body = format!("To remember at {}:\r\n\r\n{}{}", co.name, body_lines.join("\r\n"), MAIL_FOOTER);
            super::jobs::mail_later(&tid, &addr, &subject, &body);
        }
        state.redis.publish_changed(&tid, "reminders", "", false);
    }
}

async fn run_due_coordinator(state: &AppState) {
    let today = ist_today();
    let Some(a) = super::live::app() else { return };
    // Orders past their date within the last two months and still open, of every company: each is reminded of once, so
    // what is left to do stays small and one company's old orders never hide another's.
    let since = (ist_now().date_naive() - chrono::Duration::days(60)).format("%Y-%m-%d").to_string();
    let mut due_orders: Vec<String> = Vec::new();
    let open = doc! {"due": {"$gte": &since, "$lte": &today}, "status": {"$in": ["open", "in_progress", "ready"]}, "remind": {"$ne": true}, "is_delete": {"$ne": true}};
    let read = a.db.collection("orders").scan_each(open, |d| {
        due_orders.push(d.get_str("_id").unwrap_or_default().to_string());
        Ok(())
    }).await;
    if let Err(e) = read { tracing::warn!("reading due orders: {e}"); }
    for id in due_orders {
        let Some((od, ver)) = state.db.get_doc(&state.db.main_db, "orders", &id).await.ok().flatten() else { continue };
        if od.get_bool("is_delete").unwrap_or(false) || od.get_bool("remind").unwrap_or(false) { continue; }
        let conv = od.get_str("conv_id").unwrap_or("");
        let status = od.get_str("status").unwrap_or("");
        if !conv.is_empty() || !matches!(status, "open" | "in_progress" | "ready") { continue; }
        let due = od.get_str("due").unwrap_or("");
        if due.is_empty() || due > today.as_str() { continue; }
        let tid = od.get_str("tid").unwrap_or_default();
        if !access_for(&state.db, &state.redis, &state.auth, tid).await.is_ok_and(|a| a.has("reminders")) { continue; }
        let oid = od.get_str("_id").unwrap_or_default();
        let mut next = od.clone();
        next.insert("remind", true);
        if state.db.replace_doc_cas(&state.db.main_db, "orders", oid, ver, &od, &next).await.unwrap_or(false) {
            let code = od.get_str("code").unwrap_or_default();
            let what = if od.get_str("type").ok() == Some("purchase") { "Purchase order" } else { "Order" };
            let link = ReminderLink {
                kind: "orders".into(), id: oid.into(), want: true, open: true,
                title: format!("{what} {code}"), r_type: "order".into(), due: due.into(),
                notes: od.get_str("notes").unwrap_or_default().into(),
                party_kind: "customers".into(), party_id: od.get_str("cus_id").unwrap_or_default().into(),
                remind_days: 1, set_days: false,
            };
            if sync_reminder(state, tid, link).await.unwrap_or(false) {
                state.redis.publish_changed(tid, "reminders", "", false);
            }
        }
    }
    // Planners with a milestone due in the last 14 days through today.
    let since = (ist_now().date_naive() - chrono::Duration::days(14)).format("%Y-%m-%d").to_string();
    let mut due_planners: Vec<String> = Vec::new();
    let read = a.db.collection("planners").scan_each(doc! {"ms.due": {"$gte": &since, "$lte": &today}}, |d| {
        due_planners.push(d.get_str("_id").unwrap_or_default().to_string());
        Ok(())
    }).await;
    if let Err(e) = read { tracing::warn!("reading due planners: {e}"); }
    for id in due_planners {
        let Some((pd, _)) = state.db.get_doc(&state.db.main_db, "planners", &id).await.ok().flatten() else { continue };
        let tid = pd.get_str("tid").unwrap_or_default().to_string();
        if tid.is_empty() { continue; }
        let pl = doc_to_planner(&pd);
        if !access_for(&state.db, &state.redis, &state.auth, &tid).await.is_ok_and(|a| a.has("reminders")) { continue; }
        if sync_planner_reminders(state, &tid, &pl, &[]).await.unwrap_or(false) {
            state.redis.publish_changed(&tid, "reminders", "", false);
        }
    }
}
