use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::Response;
use axum::Json;
use bson::{doc, Bson, DateTime as BsonDateTime, Document};
use chrono::{DateTime, Utc};
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};

use crate::auth::{
    authenticate_actor, enforce_csrf, enforce_plan, enforce_rate_limit_named, require_read,
    require_write, tab_header, AuthedActor,
};
use crate::docdb::encode_str_key;
use crate::general::handlers::AppState;
use crate::ops::{
    bson_now_ms, ist_today, new_uuid, ok_val, set_opt_bool, set_opt_i64, set_opt_str, spawn_audit,
    valid_day, AppErr,
};
use crate::general::reminders::{sync_reminder, ReminderLink};

const MAX_PLANNERS: usize = 500;
const MAX_MILESTONES: usize = 100;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Milestone {
    #[serde(default)] pub id: String,
    #[serde(default)] pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")] pub due_date: String,
    #[serde(default)] pub remind: bool,
    #[serde(default)] pub remind_days: i32,
    #[serde(default)] pub done: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")] pub done_on: String,
    #[serde(default, skip_serializing_if = "String::is_empty")] pub notes: String,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Planner {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")] pub notes: String,
    pub milestones: Vec<Milestone>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Deserialize)]
pub struct PlannerInput {
    #[serde(default)] pub name: String,
    #[serde(default)] pub notes: String,
    #[serde(default)] pub milestones: Vec<Milestone>,
}

#[derive(Deserialize)]
pub struct DoneBody { pub done: bool }

pub fn milestone_key(plan: &str, ms: &str) -> String {
    format!("{plan}:{ms}")
}

pub fn milestone_link(p: &Planner, m: &Milestone) -> ReminderLink {
    ReminderLink {
        kind: "planners".into(),
        id: milestone_key(&p.id, &m.id),
        want: m.remind && !m.due_date.is_empty(),
        open: !m.done,
        title: format!("{} · {}", m.title, p.name),
        r_type: "milestone".into(),
        due: m.due_date.clone(),
        notes: m.notes.clone(),
        party_kind: String::new(),
        party_id: String::new(),
        remind_days: m.remind_days,
        set_days: true,
    }
}

pub fn doc_to_planner(d: &Document) -> Planner {
    let milestones = d
        .get_array("ms")
        .ok()
        .map(|arr| {
            arr.iter()
                .filter_map(Bson::as_document)
                .map(|m| Milestone {
                    id: m.get_str("id").unwrap_or_default().into(),
                    title: m.get_str("title").unwrap_or_default().into(),
                    due_date: m.get_str("due").unwrap_or_default().into(),
                    remind: m.get_bool("remind").unwrap_or(false),
                    remind_days: m.get_i32("before").or_else(|_| m.get_i64("before").map(|v| v as i32)).unwrap_or(0),
                    done: m.get_bool("done").unwrap_or(false),
                    done_on: m.get_str("done_on").unwrap_or_default().into(),
                    notes: m.get_str("notes").unwrap_or_default().into(),
                })
                .collect()
        })
        .unwrap_or_default();
    Planner {
        id: d.get_str("_id").unwrap_or_default().into(),
        name: d.get_str("name").unwrap_or_default().into(),
        notes: d.get_str("notes").unwrap_or_default().into(),
        milestones,
        created_at: d.get_datetime("c_at").ok().and_then(|t| DateTime::from_timestamp_millis(t.timestamp_millis())).unwrap_or_else(Utc::now),
        updated_at: d.get_datetime("u_at").ok().and_then(|t| DateTime::from_timestamp_millis(t.timestamp_millis())).unwrap_or_else(Utc::now),
    }
}

pub fn planner_to_doc(p: &Planner, tid: &str, created_by: &str) -> Document {
    let ms: Vec<Bson> = p
        .milestones
        .iter()
        .map(|m| {
            let mut md = doc! { "id": &m.id, "title": &m.title, "remind": m.remind };
            set_opt_str(&mut md, "due", &m.due_date);
            set_opt_i64(&mut md, "before", m.remind_days as i64);
            set_opt_bool(&mut md, "done", m.done);
            set_opt_str(&mut md, "done_on", &m.done_on);
            set_opt_str(&mut md, "notes", &m.notes);
            Bson::Document(md)
        })
        .collect();
    let mut d = doc! {
        "_id": &p.id, "tid": tid, "name": &p.name, "ms": ms,
        "c_at": BsonDateTime::from_millis(p.created_at.timestamp_millis()),
        "u_at": BsonDateTime::from_millis(p.updated_at.timestamp_millis()),
    };
    set_opt_str(&mut d, "notes", &p.notes);
    set_opt_str(&mut d, "c_by", created_by);
    d
}

fn clean_planner(inp: &mut PlannerInput, before: Option<&Planner>) -> Result<(), AppErr> {
    inp.name = inp.name.split_whitespace().collect::<Vec<_>>().join(" ");
    inp.notes = inp.notes.trim().to_string();
    let n = inp.name.chars().count();
    if !(2..=100).contains(&n) {
        return Err(AppErr::Biz("Name the planner in 2–100 characters, such as Diwali Collection or New Showroom".into()));
    }
    if inp.notes.chars().count() > 1000 {
        return Err(AppErr::Biz("A planner's notes are up to 1,000 characters".into()));
    }
    if inp.milestones.len() > MAX_MILESTONES {
        return Err(AppErr::Biz(format!("A planner holds up to {MAX_MILESTONES} milestones")));
    }
    let old_map: FxHashMap<&str, &Milestone> = before
        .map(|p| p.milestones.iter().map(|m| (m.id.as_str(), m)).collect())
        .unwrap_or_default();
    let today = ist_today();
    let mut seen: FxHashMap<String, ()> = FxHashMap::default();
    for (i, m) in inp.milestones.iter_mut().enumerate() {
        m.title = m.title.split_whitespace().collect::<Vec<_>>().join(" ");
        m.notes = m.notes.trim().to_string();
        m.due_date = m.due_date.trim().to_string();
        let tn = m.title.chars().count();
        if !(1..=120).contains(&tn) {
            return Err(AppErr::Biz(format!("Name milestone {} in up to 120 characters", i + 1)));
        }
        if !m.due_date.is_empty() && !valid_day(&m.due_date) {
            return Err(AppErr::Biz(format!("The due date of {} is not a date", m.title)));
        }
        if m.remind && m.due_date.is_empty() {
            return Err(AppErr::Biz(format!("Give {} a due date to be reminded of it", m.title)));
        }
        if !(0..=60).contains(&m.remind_days) {
            return Err(AppErr::Biz(format!("Remind 0–60 days before {}", m.title)));
        }
        if m.notes.chars().count() > 500 {
            return Err(AppErr::Biz(format!("The notes of {} are up to 500 characters", m.title)));
        }
        let was = old_map.get(m.id.as_str()).copied();
        if was.is_none() || seen.contains_key(&m.id) {
            m.id = new_uuid();
        }
        seen.insert(m.id.clone(), ());
        if !m.done {
            m.done_on.clear();
        } else if let Some(w) = was.filter(|w| w.done && !w.done_on.is_empty()) {
            m.done_on = w.done_on.clone();
        } else if !valid_day(&m.done_on) {
            m.done_on = today.clone();
        }
    }
    Ok(())
}

pub async fn sync_planner_reminders(state: &AppState, tid: &str, p: &Planner, gone: &[Milestone]) -> Result<bool, AppErr> {
    let mut changed = false;
    for m in &p.milestones {
        if sync_reminder(state, tid, milestone_link(p, m)).await? {
            changed = true;
        }
    }
    for m in gone {
        let link = ReminderLink { kind: "planners".into(), id: milestone_key(&p.id, &m.id), ..Default::default() };
        if sync_reminder(state, tid, link).await? {
            changed = true;
        }
    }
    Ok(changed)
}

pub async fn tick_milestone(state: &AppState, tid: &str, src: &str, done: bool, day: &str) -> Result<(), AppErr> {
    let (plan_id, ms_id) = src.split_once(':').unwrap_or((src, ""));
    let now = bson_now_ms();
    let _ = state
        .db
        .update_doc_with(&state.db.main_ks, "planners", plan_id, |old| {
            if old.get_str("tid").ok() != Some(tid) {
                return Ok(None);
            }
            let mut p = doc_to_planner(old);
            let Some(m) = p.milestones.iter_mut().find(|x| x.id == ms_id) else {
                return Ok(None);
            };
            m.done = done;
            m.done_on = if done && valid_day(day) { day.to_string() } else { String::new() };
            let mut next = planner_to_doc(&p, tid, old.get_str("c_by").unwrap_or_default());
            next.insert("u_at", now);
            Ok(Some((next, ())))
        })
        .await?;
    Ok(())
}

pub async fn set_milestone_days(state: &AppState, tid: &str, src: &str, days: i32) -> Result<(), AppErr> {
    let (plan_id, ms_id) = src.split_once(':').unwrap_or((src, ""));
    let _ = state
        .db
        .update_doc_with(&state.db.main_ks, "planners", plan_id, |old| {
            if old.get_str("tid").ok() != Some(tid) { return Ok(None); }
            let mut p = doc_to_planner(old);
            let Some(m) = p.milestones.iter_mut().find(|x| x.id == ms_id) else { return Ok(None); };
            m.remind_days = days;
            let next = planner_to_doc(&p, tid, old.get_str("c_by").unwrap_or_default());
            Ok(Some((next, ())))
        })
        .await?;
    Ok(())
}

pub async fn unlink_milestone(state: &AppState, tid: &str, src: &str) -> Result<(), AppErr> {
    let (plan_id, ms_id) = src.split_once(':').unwrap_or((src, ""));
    let _ = state
        .db
        .update_doc_with(&state.db.main_ks, "planners", plan_id, |old| {
            if old.get_str("tid").ok() != Some(tid) { return Ok(None); }
            let mut p = doc_to_planner(old);
            let Some(m) = p.milestones.iter_mut().find(|x| x.id == ms_id) else { return Ok(None); };
            m.remind = false;
            let next = planner_to_doc(&p, tid, old.get_str("c_by").unwrap_or_default());
            Ok(Some((next, ())))
        })
        .await?;
    Ok(())
}

async fn auth_planner(state: &AppState, method: &Method, headers: &HeaderMap, write: bool) -> Result<AuthedActor, Response> {
    let actor = authenticate_actor(headers, &state.db, &state.redis, &state.auth).await?;
    enforce_csrf(method, headers, &actor)?;
    enforce_rate_limit_named(&actor, "api", 600, 60, &state.redis).await?;
    enforce_plan(&actor, "reminders", &state.db, &state.redis, &state.auth).await?;
    if write { require_write(&actor, "planner")?; } else { require_read(&actor, "planner")?; }
    Ok(actor)
}

/// GET /api/planner
pub async fn list_planners(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let actor = match auth_planner(&state, &Method::GET, &headers, false).await { Ok(a) => a, Err(r) => return r };
    match state.db.query_idx_docs(&state.db.main_ks, "planners", "tid_1_u_at_-1", encode_str_key(&actor.tenant_id), None, None, false, false, Some(MAX_PLANNERS as i32)).await {
        Ok(docs) => {
            let list: Vec<Planner> = docs.into_iter().map(|(d, _)| doc_to_planner(&d)).collect();
            ok_val(StatusCode::OK, "Plans", list)
        }
        Err(e) => AppErr::from(e).into_response("list_planners"),
    }
}

/// POST /api/planner
pub async fn create_planner(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(mut inp): Json<PlannerInput>) -> Response {
    let actor = match auth_planner(&state, &Method::POST, &headers, true).await { Ok(a) => a, Err(r) => return r };
    let tab = tab_header(&headers);
    if let Err(e) = clean_planner(&mut inp, None) { return e.into_response("create_planner"); }
    let tid = &actor.tenant_id;
    let cnt = state.db.count_idx(&state.db.main_ks, "planners", "tid_1_u_at_-1", encode_str_key(tid), None, None).await.unwrap_or(0);
    if cnt as usize >= MAX_PLANNERS {
        return AppErr::Biz(format!("A company keeps up to {MAX_PLANNERS} planners; delete old ones first")).into_response("create_planner");
    }
    let now = DateTime::from_timestamp_millis(Utc::now().timestamp_millis()).unwrap_or_else(Utc::now);
    let p = Planner { id: new_uuid(), name: inp.name, notes: inp.notes, milestones: inp.milestones, created_at: now, updated_at: now };
    let doc = planner_to_doc(&p, tid, &actor.user_id);
    if let Err(e) = state.db.insert_doc(&state.db.main_ks, "planners", &p.id, &doc).await {
        return AppErr::from(e).into_response("create_planner");
    }
    let reminded = sync_planner_reminders(&state, tid, &p, &[]).await.unwrap_or(false);
    state.redis.publish_changed(tid, "planner", &tab, false);
    if reminded { state.redis.publish_changed(tid, "reminders", "", false); }
    spawn_audit(&state.db, &actor, "created planner", "planners", &p.id, &p.name, "POST", "/api/planner", None::<&Planner>, Some(&p));
    ok_val(StatusCode::CREATED, &format!("Planner {} saved", p.name), p)
}

/// PATCH /api/planner/:id
pub async fn update_planner(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>, Json(mut inp): Json<PlannerInput>) -> Response {
    let actor = match auth_planner(&state, &Method::PATCH, &headers, true).await { Ok(a) => a, Err(r) => return r };
    let tab = tab_header(&headers);
    let tid = &actor.tenant_id;
    let Ok(Some((old_doc, ver))) = state.db.get_doc(&state.db.main_ks, "planners", &id).await else {
        return AppErr::Biz("This planner was deleted".into()).into_response("update_planner");
    };
    if old_doc.get_str("tid").ok() != Some(tid.as_str()) {
        return AppErr::Biz("This planner was deleted".into()).into_response("update_planner");
    }
    let before = doc_to_planner(&old_doc);
    if let Err(e) = clean_planner(&mut inp, Some(&before)) { return e.into_response("update_planner"); }
    let now = DateTime::from_timestamp_millis(Utc::now().timestamp_millis()).unwrap_or_else(Utc::now);
    let saved = Planner { id: before.id.clone(), name: inp.name, notes: inp.notes, milestones: inp.milestones, created_at: before.created_at, updated_at: now };
    let gone: Vec<Milestone> = before.milestones.iter().filter(|m| !saved.milestones.iter().any(|x| x.id == m.id)).cloned().collect();
    let new_doc = planner_to_doc(&saved, tid, old_doc.get_str("c_by").unwrap_or_default());
    match state.db.replace_doc_cas(&state.db.main_ks, "planners", &id, ver, &old_doc, &new_doc).await {
        Ok(true) => {}
        Ok(false) => return AppErr::Conflict("This planner changed meanwhile; reload and try again".into()).into_response("update_planner"),
        Err(e) => return AppErr::from(e).into_response("update_planner"),
    }
    let reminded = sync_planner_reminders(&state, tid, &saved, &gone).await.unwrap_or(false);
    state.redis.publish_changed(tid, "planner", &tab, false);
    if reminded { state.redis.publish_changed(tid, "reminders", "", false); }
    spawn_audit(&state.db, &actor, "updated planner", "planners", &saved.id, &saved.name, "PATCH", &format!("/api/planner/{id}"), Some(&before), Some(&saved));
    ok_val(StatusCode::OK, &format!("Planner {} saved", saved.name), saved)
}

/// DELETE /api/planner/:id
pub async fn delete_planner(State(state): State<Arc<AppState>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let actor = match auth_planner(&state, &Method::DELETE, &headers, true).await { Ok(a) => a, Err(r) => return r };
    let tab = tab_header(&headers);
    let tid = &actor.tenant_id;
    let Ok(Some((old_doc, _))) = state.db.get_doc(&state.db.main_ks, "planners", &id).await else {
        return AppErr::Biz("This planner was deleted".into()).into_response("delete_planner");
    };
    if old_doc.get_str("tid").ok() != Some(tid.as_str()) {
        return AppErr::Biz("This planner was deleted".into()).into_response("delete_planner");
    }
    let gone = doc_to_planner(&old_doc);
    let _ = state.db.delete_doc(&state.db.main_ks, "planners", &gone.id).await;
    let mut reminded = false;
    for m in &gone.milestones {
        let link = ReminderLink { kind: "planners".into(), id: milestone_key(&gone.id, &m.id), ..Default::default() };
        if sync_reminder(&state, tid, link).await.unwrap_or(false) { reminded = true; }
    }
    state.redis.publish_changed(tid, "planner", &tab, false);
    if reminded { state.redis.publish_changed(tid, "reminders", "", false); }
    spawn_audit(&state.db, &actor, "deleted planner", "planners", &gone.id, &gone.name, "DELETE", &format!("/api/planner/{id}"), Some(&gone), None::<&Planner>);
    ok_val(StatusCode::OK, &format!("Planner {} deleted", gone.name), serde_json::Value::Null)
}

/// POST /api/planner/:id/milestones/:mid
pub async fn done_milestone(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((id, mid)): Path<(String, String)>,
    Json(body): Json<DoneBody>,
) -> Response {
    let actor = match auth_planner(&state, &Method::POST, &headers, true).await { Ok(a) => a, Err(r) => return r };
    let tab = tab_header(&headers);
    let tid = &actor.tenant_id;
    let Ok(Some((old_doc, ver))) = state.db.get_doc(&state.db.main_ks, "planners", &id).await else {
        return AppErr::Biz("This planner was deleted".into()).into_response("done_milestone");
    };
    if old_doc.get_str("tid").ok() != Some(tid.as_str()) {
        return AppErr::Biz("This planner was deleted".into()).into_response("done_milestone");
    }
    let before = doc_to_planner(&old_doc);
    let mut saved = before.clone();
    let Some(pos) = saved.milestones.iter().position(|x| x.id == mid) else {
        return AppErr::Biz("This milestone was removed from the planner".into()).into_response("done_milestone");
    };
    saved.milestones[pos].done = body.done;
    saved.milestones[pos].done_on = if body.done { ist_today() } else { String::new() };
    saved.updated_at = DateTime::from_timestamp_millis(Utc::now().timestamp_millis()).unwrap_or_else(Utc::now);
    let m = saved.milestones[pos].clone();
    let new_doc = planner_to_doc(&saved, tid, old_doc.get_str("c_by").unwrap_or_default());
    match state.db.replace_doc_cas(&state.db.main_ks, "planners", &id, ver, &old_doc, &new_doc).await {
        Ok(true) => {}
        Ok(false) => return AppErr::Conflict("This planner changed meanwhile; reload and try again".into()).into_response("done_milestone"),
        Err(e) => return AppErr::from(e).into_response("done_milestone"),
    }
    let reminded = sync_reminder(&state, tid, milestone_link(&saved, &m)).await.unwrap_or(false);
    state.redis.publish_changed(tid, "planner", &tab, false);
    if reminded { state.redis.publish_changed(tid, "reminders", "", false); }
    spawn_audit(&state.db, &actor, if body.done { "ticked milestone" } else { "opened milestone" }, "planners", &saved.id, &format!("{} · {}", m.title, saved.name), "POST", &format!("/api/planner/{id}/milestones/{mid}"), Some(&before), Some(&saved));
    ok_val(StatusCode::OK, &format!("{}{}", m.title, if body.done { " done" } else { " open again" }), saved)
}
