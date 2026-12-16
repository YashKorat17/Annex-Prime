//! Update documents ($set, $setOnInsert, $unset, $inc, $min, $max, $push, $addToSet, $pull, with the positional
//! `$` and `$[ident]` array operators) and update pipelines, applied the way the Go docdb applied them.

use std::cmp::Ordering;

use bson::{Bson, Document};
use rustc_hash::FxHashMap;

use super::eval::{is_desc, remove_path, run_pipeline, set_path_doc, sort_docs};
use super::filter::{compile, compile_ops, holds, is_ops, Node};
use super::value::{compare, equal, is_null, number};
use super::DbError;

/// An update: operators ({$set: …}) or a pipeline of stages.
#[derive(Debug, Clone)]
pub enum Update {
    Doc(Document),
    Pipeline(Vec<Document>),
}

impl From<Document> for Update {
    fn from(d: Document) -> Self {
        Update::Doc(d)
    }
}

impl From<Vec<Document>> for Update {
    fn from(p: Vec<Document>) -> Self {
        Update::Pipeline(p)
    }
}

pub struct PreparedUpdate {
    pipe: Option<Vec<Document>>,
    ops: Vec<(String, Document)>,
    af_nodes: FxHashMap<String, Node>,
}

pub fn prepare_update(update: &Update, array_filters: &[Document]) -> Result<PreparedUpdate, DbError> {
    let u = match update {
        Update::Pipeline(p) => return Ok(PreparedUpdate { pipe: Some(p.clone()), ops: Vec::new(), af_nodes: FxHashMap::default() }),
        Update::Doc(d) => d,
    };
    let mut af_nodes = FxHashMap::default();
    for af in array_filters {
        let Some(first) = af.keys().next() else { continue };
        let ident = first.split('.').next().unwrap_or("").to_string();
        let mut sub = Document::new();
        let pre = format!("{ident}.");
        for (k, v) in af {
            if let Some(rest) = k.strip_prefix(&pre) {
                sub.insert(rest, v.clone());
            } else if *k == ident {
                sub.insert("", v.clone());
            }
        }
        af_nodes.insert(ident, compile(&sub)?);
    }
    let mut ops = Vec::with_capacity(u.len());
    for (k, v) in u {
        if !k.starts_with('$') {
            return Err(DbError::msg(format!("update operator must start with $: {k}")));
        }
        match v {
            Bson::Document(spec) => ops.push((k.clone(), spec.clone())),
            _ => return Err(DbError::msg(format!("{k} needs a document"))),
        }
    }
    Ok(PreparedUpdate { pipe: None, ops, af_nodes })
}

/// apply_update applies an update to doc (None when inserting through an upsert). filter resolves the positional
/// '$' array element; array filters resolve '$[elem]'.
pub fn apply_update(
    doc: Option<&Document>,
    update: &Update,
    filter: &Document,
    array_filters: &[Document],
    is_insert: bool,
) -> Result<Document, DbError> {
    let prep = prepare_update(update, array_filters)?;
    apply_prepared(doc, &prep, filter, is_insert)
}

pub fn apply_prepared(doc: Option<&Document>, prep: &PreparedUpdate, filter: &Document, is_insert: bool) -> Result<Document, DbError> {
    if let Some(pipe) = &prep.pipe {
        let base = doc.cloned().unwrap_or_default();
        let mut res = run_pipeline(vec![base.clone()], pipe)?;
        return Ok(if res.is_empty() { base } else { res.swap_remove(0) });
    }
    let mut out = doc.cloned().unwrap_or_default();
    let af = &prep.af_nodes;
    for (op, spec) in &prep.ops {
        match op.as_str() {
            "$set" => {
                for (k, v) in spec {
                    let parts: Vec<&str> = k.split('.').collect();
                    set_field_parts(&mut out, &parts, v.clone(), filter, af, &[]);
                }
            }
            "$setOnInsert" => {
                if !is_insert {
                    continue;
                }
                for (k, v) in spec {
                    let parts: Vec<&str> = k.split('.').collect();
                    set_field_parts(&mut out, &parts, v.clone(), filter, af, &[]);
                }
            }
            "$unset" => {
                for k in spec.keys() {
                    let parts: Vec<&str> = k.split('.').collect();
                    remove_path(&mut out, &parts);
                }
            }
            "$inc" => {
                for (k, v) in spec {
                    let parts: Vec<&str> = k.split('.').collect();
                    inc_val(&mut out, &parts, v, filter, af, &[]);
                }
            }
            "$min" | "$max" => {
                for (k, v) in spec {
                    let parts: Vec<&str> = k.split('.').collect();
                    min_max_val(&mut out, &parts, v, op == "$min");
                }
            }
            "$push" => {
                for (k, v) in spec {
                    let parts: Vec<&str> = k.split('.').collect();
                    push_val(&mut out, &parts, v);
                }
            }
            "$addToSet" => {
                for (k, v) in spec {
                    let parts: Vec<&str> = k.split('.').collect();
                    add_to_set_val(&mut out, &parts, v);
                }
            }
            "$pull" => {
                for (k, v) in spec {
                    let parts: Vec<&str> = k.split('.').collect();
                    pull_val(&mut out, &parts, v)?;
                }
            }
            _ => return Err(DbError::msg(format!("unknown update operator {op}"))),
        }
    }
    Ok(out)
}

fn is_positional(p: &str) -> bool {
    p == "$" || (p.starts_with("$[") && p.ends_with(']'))
}

fn set_field_parts(d: &mut Document, parts: &[&str], val: Bson, filter: &Document, af: &FxHashMap<String, Node>, prefix: &[&str]) {
    if parts.len() == 1 {
        d.insert(parts[0], val);
        return;
    }
    let head = parts[0];
    let mut cur_path: Vec<&str> = prefix.to_vec();
    cur_path.push(head);
    if head == "$" {
        return;
    }
    if parts.len() >= 2 && is_positional(parts[1]) {
        let arr_path = cur_path.join(".");
        let Some(Bson::Array(arr)) = d.get_mut(head) else { return };
        if parts[1] == "$" {
            let Some(idx) = find_positional_index(arr, &arr_path, filter) else { return };
            if parts.len() == 2 {
                arr[idx] = val;
            } else if let Bson::Document(elem) = &mut arr[idx] {
                set_field_parts(elem, &parts[2..], val, filter, af, &cur_path);
            }
        } else {
            let ident = &parts[1][2..parts[1].len() - 1];
            let node = af.get(ident);
            for item in arr.iter_mut() {
                let hit = match item {
                    Bson::Document(elem) => node.is_none_or(|n| n.matches(elem)),
                    _ => false,
                };
                if !hit {
                    continue;
                }
                if parts.len() == 2 {
                    *item = val.clone();
                } else if let Bson::Document(elem) = item {
                    set_field_parts(elem, &parts[2..], val.clone(), filter, af, &cur_path);
                }
            }
        }
        return;
    }
    if !matches!(d.get(head), Some(Bson::Document(_))) {
        d.insert(head, Document::new());
    }
    if let Some(Bson::Document(sub)) = d.get_mut(head) {
        set_field_parts(sub, &parts[1..], val, filter, af, &cur_path);
    }
}

/// find_positional_index finds the first element of arr matching the filter's conditions on arr_path (either
/// arr_path: {$elemMatch: …} or dotted arr_path.field: value conditions).
fn find_positional_index(arr: &[Bson], arr_path: &str, filter: &Document) -> Option<usize> {
    let mut conds: Vec<Node> = Vec::new();
    let pre = format!("{arr_path}.");
    for (k, v) in filter {
        if k == arr_path {
            if let Bson::Document(em) = v {
                if let Some(Bson::Document(sub)) = em.get("$elemMatch") {
                    for (sk, sv) in sub {
                        let mut one = Document::new();
                        one.insert(sk.clone(), sv.clone());
                        conds.push(compile(&one).ok()?);
                    }
                }
            }
        } else if let Some(rest) = k.strip_prefix(&pre) {
            let mut one = Document::new();
            one.insert(rest, v.clone());
            conds.push(compile(&one).ok()?);
        }
    }
    if conds.is_empty() {
        return if arr.is_empty() { None } else { Some(0) };
    }
    let n = Node::And(conds);
    arr.iter().position(|e| matches!(e, Bson::Document(ed) if n.matches(ed)))
}

fn inc_val(d: &mut Document, parts: &[&str], delta: &Bson, filter: &Document, af: &FxHashMap<String, Node>, prefix: &[&str]) {
    let mut cur_path: Vec<&str> = prefix.to_vec();
    cur_path.push(parts[0]);
    if parts.len() >= 2 && is_positional(parts[1]) {
        let arr_path = cur_path.join(".");
        let Some(Bson::Array(arr)) = d.get_mut(parts[0]) else { return };
        if parts[1] == "$" {
            let Some(idx) = find_positional_index(arr, &arr_path, filter) else { return };
            if parts.len() > 2 {
                if let Bson::Document(elem) = &mut arr[idx] {
                    inc_val(elem, &parts[2..], delta, filter, af, &cur_path);
                }
            }
        } else {
            let ident = &parts[1][2..parts[1].len() - 1];
            let node = af.get(ident);
            for item in arr.iter_mut() {
                if let Bson::Document(elem) = item {
                    if node.is_none_or(|n| n.matches(elem)) && parts.len() > 2 {
                        inc_val(elem, &parts[2..], delta, filter, af, &cur_path);
                    }
                }
            }
        }
        return;
    }
    if parts.len() > 1 {
        if !matches!(d.get(parts[0]), Some(Bson::Document(_))) {
            d.insert(parts[0], Document::new());
        }
        if let Some(Bson::Document(sub)) = d.get_mut(parts[0]) {
            inc_val(sub, &parts[1..], delta, filter, af, &cur_path);
        }
        return;
    }
    let cur = d.get(parts[0]);
    if is_null(cur) {
        d.insert(parts[0], delta.clone());
        return;
    }
    let cur = cur.unwrap();
    let (Some((ci, cf, c_int)), Some((di, df, d_int))) = (number(cur), number(delta)) else { return };
    let next = if c_int && d_int {
        if let (Bson::Int32(_), Bson::Int32(_)) = (cur, delta) {
            Bson::Int32(ci.wrapping_add(di) as i32)
        } else {
            Bson::Int64(ci.wrapping_add(di))
        }
    } else {
        let cf = if c_int { ci as f64 } else { cf };
        let df = if d_int { di as f64 } else { df };
        Bson::Double(cf + df)
    };
    d.insert(parts[0], next);
}

fn min_max_val(d: &mut Document, parts: &[&str], val: &Bson, is_min: bool) {
    if parts.len() > 1 {
        if !matches!(d.get(parts[0]), Some(Bson::Document(_))) {
            d.insert(parts[0], Document::new());
        }
        if let Some(Bson::Document(sub)) = d.get_mut(parts[0]) {
            min_max_val(sub, &parts[1..], val, is_min);
        }
        return;
    }
    let set = match d.get(parts[0]) {
        None => true,
        Some(cur) => {
            let c = compare(val, cur);
            (is_min && c == Ordering::Less) || (!is_min && c == Ordering::Greater)
        }
    };
    if set {
        d.insert(parts[0], val.clone());
    }
}

fn push_val(d: &mut Document, parts: &[&str], spec: &Bson) {
    if parts.len() > 1 {
        if !matches!(d.get(parts[0]), Some(Bson::Document(_))) {
            d.insert(parts[0], Document::new());
        }
        if let Some(Bson::Document(sub)) = d.get_mut(parts[0]) {
            push_val(sub, &parts[1..], spec);
        }
        return;
    }
    let mut arr = match d.get(parts[0]) {
        Some(Bson::Array(a)) => a.clone(),
        _ => Vec::new(),
    };
    if let (Bson::Document(sd), true) = (spec, is_ops(spec)) {
        if let Some(Bson::Array(items)) = sd.get("$each") {
            arr.extend(items.iter().cloned());
        }
        match sd.get("$sort") {
            Some(Bson::Document(sort)) => {
                if arr.iter().all(|e| matches!(e, Bson::Document(_))) {
                    let mut docs: Vec<Document> = arr
                        .drain(..)
                        .map(|e| match e {
                            Bson::Document(x) => x,
                            _ => Document::new(),
                        })
                        .collect();
                    sort_docs(&mut docs, sort);
                    arr = docs.into_iter().map(Bson::Document).collect();
                }
            }
            Some(s) if number(s).is_some() => {
                let desc = is_desc(s);
                arr.sort_by(|a, b| {
                    let c = compare(a, b);
                    if desc {
                        c.reverse()
                    } else {
                        c
                    }
                });
            }
            _ => {}
        }
        d.insert(parts[0], arr);
        return;
    }
    arr.push(spec.clone());
    d.insert(parts[0], arr);
}

fn add_to_set_val(d: &mut Document, parts: &[&str], spec: &Bson) {
    if parts.len() > 1 {
        if !matches!(d.get(parts[0]), Some(Bson::Document(_))) {
            d.insert(parts[0], Document::new());
        }
        if let Some(Bson::Document(sub)) = d.get_mut(parts[0]) {
            add_to_set_val(sub, &parts[1..], spec);
        }
        return;
    }
    let mut arr = match d.get(parts[0]) {
        Some(Bson::Array(a)) => a.clone(),
        _ => Vec::new(),
    };
    let mut items = vec![spec.clone()];
    if let (Bson::Document(sd), true) = (spec, is_ops(spec)) {
        if let Some(Bson::Array(list)) = sd.get("$each") {
            items = list.clone();
        }
    }
    for item in items {
        if !arr.iter().any(|ex| equal(ex, &item)) {
            arr.push(item);
        }
    }
    d.insert(parts[0], arr);
}

fn pull_val(d: &mut Document, parts: &[&str], cond: &Bson) -> Result<(), DbError> {
    if parts.len() > 1 {
        if let Some(Bson::Document(sub)) = d.get_mut(parts[0]) {
            pull_val(sub, &parts[1..], cond)?;
        }
        return Ok(());
    }
    let Some(Bson::Array(arr)) = d.get(parts[0]) else { return Ok(()) };
    let next: Vec<Bson> = match cond {
        Bson::Document(cd) if !is_ops(cond) => {
            let n = compile(cd)?;
            arr.iter().filter(|e| !matches!(e, Bson::Document(ed) if n.matches(ed))).cloned().collect()
        }
        _ => {
            let ops = compile_ops(cond)?;
            arr.iter().filter(|e| !holds(&[Some(e)], &ops)).cloned().collect()
        }
    };
    d.insert(parts[0], next);
    Ok(())
}

/// upsert_seed takes the top-level equality fields of a filter (like _id, tid, sym) for an upsert's insert.
pub fn upsert_seed(fd: &Document) -> Document {
    let mut seed = Document::new();
    for (k, v) in fd {
        if k.starts_with('$') {
            continue;
        }
        let parts: Vec<&str> = k.split('.').collect();
        if !is_ops(v) {
            if !matches!(v, Bson::RegularExpression(_)) {
                set_path_doc(&mut seed, &parts, v.clone());
            }
        } else if let Bson::Document(d) = v {
            if let Some(eqv) = d.get("$eq") {
                set_path_doc(&mut seed, &parts, eqv.clone());
            }
        }
    }
    seed
}
