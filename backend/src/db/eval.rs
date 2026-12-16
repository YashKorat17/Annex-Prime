//! Aggregation expressions, find projections, sorts and the pipeline stages AnnexOne uses ($match, $sort, $skip,
//! $limit, $unwind, $group, $set/$addFields, $unset, $project, $facet), as the Go docdb evaluated them.

use std::cmp::Ordering;

use bson::{Bson, Document};
use chrono::{Datelike, FixedOffset, TimeZone, Timelike};
use rustc_hash::FxHashMap;

use super::filter::{compile, expand, position, resolve};
use super::keys::key_of;
use super::value::{compare, compare_val, equal, is_null, number, text, truthy, Val};
use super::DbError;

/// The value of an expression: None is a missing field.
pub type EvalVal = Option<Bson>;

/// eval evaluates a MongoDB aggregation expression against doc (and optional stage variables).
pub fn eval(expr: &Bson, doc: &Document, vars: Option<&FxHashMap<String, Bson>>) -> Result<EvalVal, DbError> {
    match expr {
        Bson::String(s) => {
            if let Some(name) = s.strip_prefix("$$") {
                return Ok(vars.and_then(|v| v.get(name).cloned()));
            }
            if let Some(path) = s.strip_prefix('$') {
                let parts: Vec<String> = path.split('.').map(str::to_string).collect();
                return Ok(eval_path_doc(doc, &parts));
            }
            Ok(Some(expr.clone()))
        }
        Bson::Document(d) => {
            if d.keys().next().is_some_and(|k| k.starts_with('$')) {
                return eval_op(d, doc, vars);
            }
            let mut out = Document::new();
            for (k, e) in d {
                out.insert(k.clone(), eval(e, doc, vars)?.unwrap_or(Bson::Null));
            }
            Ok(Some(Bson::Document(out)))
        }
        Bson::Array(a) => {
            let mut out = Vec::with_capacity(a.len());
            for item in a {
                out.push(eval(item, doc, vars)?.unwrap_or(Bson::Null));
            }
            Ok(Some(Bson::Array(out)))
        }
        _ => Ok(Some(expr.clone())),
    }
}

/// eval_path resolves a dotted field path for aggregation expressions: missing yields None, scalar paths yield the
/// value, and traversing an array of documents collects an array of field values.
pub fn eval_path_doc(d: &Document, parts: &[String]) -> EvalVal {
    let Some((head, rest)) = parts.split_first() else {
        return Some(Bson::Document(d.clone()));
    };
    d.get(head).and_then(|f| eval_path(f, rest))
}

fn eval_path(v: &Bson, parts: &[String]) -> EvalVal {
    let Some(head) = parts.first() else {
        return Some(v.clone());
    };
    match v {
        Bson::Document(d) => eval_path_doc(d, parts),
        Bson::Array(a) => {
            if let Some(i) = position(head) {
                return a.get(i).and_then(|e| eval_path(e, &parts[1..]));
            }
            let mut out = Vec::new();
            for e in a {
                if let Bson::Document(d) = e {
                    if let Some(sub) = eval_path_doc(d, parts) {
                        out.push(sub);
                    }
                }
            }
            Some(Bson::Array(out))
        }
        _ => None,
    }
}

fn arr<'a>(arg: &'a Bson, what: &str) -> Result<&'a Vec<Bson>, DbError> {
    match arg {
        Bson::Array(a) => Ok(a),
        _ => Err(DbError::msg(format!("{what} expects array"))),
    }
}

fn eval_op(d: &Document, doc: &Document, vars: Option<&FxHashMap<String, Bson>>) -> Result<EvalVal, DbError> {
    let (op, arg) = d.iter().next().ok_or_else(|| DbError::msg("empty expression"))?;
    match op.as_str() {
        "$literal" => Ok(Some(arg.clone())),
        "$ifNull" => {
            let a = match arg {
                Bson::Array(a) if a.len() >= 2 => a,
                _ => return Err(DbError::msg("$ifNull expects [expr, fallback]")),
            };
            for e in &a[..a.len() - 1] {
                let v = eval(e, doc, vars)?;
                if !is_null(v.as_ref()) {
                    return Ok(v);
                }
            }
            eval(&a[a.len() - 1], doc, vars)
        }
        "$cond" => {
            let (c, t, e) = match arg {
                Bson::Array(a) => {
                    if a.len() != 3 {
                        return Err(DbError::msg("$cond expects 3 elements"));
                    }
                    (a[0].clone(), a[1].clone(), a[2].clone())
                }
                Bson::Document(x) => (
                    x.get("if").cloned().unwrap_or(Bson::Null),
                    x.get("then").cloned().unwrap_or(Bson::Null),
                    x.get("else").cloned().unwrap_or(Bson::Null),
                ),
                _ => return Err(DbError::msg("$cond expects array or object")),
            };
            let cv = eval(&c, doc, vars)?;
            if truthy(cv.as_ref()) {
                eval(&t, doc, vars)
            } else {
                eval(&e, doc, vars)
            }
        }
        "$eq" | "$ne" | "$gt" | "$gte" | "$lt" | "$lte" => {
            let a = match arg {
                Bson::Array(a) if a.len() == 2 => a,
                _ => return Err(DbError::msg(format!("{op} expects 2 elements"))),
            };
            let x = eval(&a[0], doc, vars)?.unwrap_or(Bson::Null);
            let y = eval(&a[1], doc, vars)?.unwrap_or(Bson::Null);
            let c = compare(&x, &y);
            Ok(Some(Bson::Boolean(match op.as_str() {
                "$eq" => equal(&x, &y),
                "$ne" => !equal(&x, &y),
                "$gt" => c == Ordering::Greater,
                "$gte" => c != Ordering::Less,
                "$lt" => c == Ordering::Less,
                _ => c != Ordering::Greater,
            })))
        }
        "$and" => {
            for item in arr(arg, "$and")? {
                if !truthy(eval(item, doc, vars)?.as_ref()) {
                    return Ok(Some(Bson::Boolean(false)));
                }
            }
            Ok(Some(Bson::Boolean(true)))
        }
        "$or" => {
            for item in arr(arg, "$or")? {
                if truthy(eval(item, doc, vars)?.as_ref()) {
                    return Ok(Some(Bson::Boolean(true)));
                }
            }
            Ok(Some(Bson::Boolean(false)))
        }
        "$not" => {
            let inner = match arg {
                Bson::Array(a) if a.len() == 1 => &a[0],
                _ => arg,
            };
            Ok(Some(Bson::Boolean(!truthy(eval(inner, doc, vars)?.as_ref()))))
        }
        "$multiply" => {
            let (mut ip, mut fp, mut use_float) = (1i64, 1f64, false);
            for item in arr(arg, "$multiply")? {
                let v = eval(item, doc, vars)?;
                if is_null(v.as_ref()) {
                    return Ok(Some(Bson::Null));
                }
                let (i, f, is_int) = v.as_ref().and_then(number).ok_or_else(|| DbError::msg("$multiply needs numbers"))?;
                if is_int && !use_float {
                    ip = ip.wrapping_mul(i);
                    fp = ip as f64;
                } else {
                    if !use_float {
                        fp = ip as f64;
                        use_float = true;
                    }
                    fp *= f;
                }
            }
            Ok(Some(if use_float { Bson::Double(fp) } else { Bson::Int64(ip) }))
        }
        "$add" => {
            let (mut is, mut fs, mut use_float) = (0i64, 0f64, false);
            for item in arr(arg, "$add")? {
                let v = eval(item, doc, vars)?;
                if is_null(v.as_ref()) {
                    return Ok(Some(Bson::Null));
                }
                let (i, f, is_int) = v.as_ref().and_then(number).ok_or_else(|| DbError::msg("$add needs numbers"))?;
                if is_int && !use_float {
                    is = is.wrapping_add(i);
                } else {
                    if !use_float {
                        fs = is as f64;
                        use_float = true;
                    }
                    fs += f;
                }
            }
            Ok(Some(if use_float { Bson::Double(fs) } else { Bson::Int64(is) }))
        }
        "$subtract" => {
            let a = match arg {
                Bson::Array(a) if a.len() == 2 => a,
                _ => return Err(DbError::msg("$subtract expects 2 elements")),
            };
            let x = eval(&a[0], doc, vars)?;
            let y = eval(&a[1], doc, vars)?;
            if is_null(x.as_ref()) || is_null(y.as_ref()) {
                return Ok(Some(Bson::Null));
            }
            let (Some((ai, af, a_int)), Some((bi, bf, b_int))) = (x.as_ref().and_then(number), y.as_ref().and_then(number)) else {
                return Err(DbError::msg("$subtract needs numbers"));
            };
            if a_int && b_int {
                return Ok(Some(Bson::Int64(ai.wrapping_sub(bi))));
            }
            let af = if a_int { ai as f64 } else { af };
            let bf = if b_int { bi as f64 } else { bf };
            Ok(Some(Bson::Double(af - bf)))
        }
        "$size" => match eval(arg, doc, vars)? {
            Some(Bson::Array(a)) => Ok(Some(Bson::Int32(a.len() as i32))),
            _ => Ok(Some(Bson::Int32(0))),
        },
        "$dateToString" => {
            let Bson::Document(spec) = arg else {
                return Err(DbError::msg("$dateToString expects document"));
            };
            let dv = eval(spec.get("date").unwrap_or(&Bson::Null), doc, vars)?;
            if is_null(dv.as_ref()) {
                return Ok(Some(Bson::Null));
            }
            let Some(Bson::DateTime(dt)) = dv else {
                return Err(DbError::msg("$dateToString needs DateTime"));
            };
            let offset = spec.get("timezone").map(text).and_then(parse_tz).unwrap_or(0);
            let tz = FixedOffset::east_opt(offset).unwrap_or(FixedOffset::east_opt(0).unwrap());
            let t = tz.from_utc_datetime(&dt.to_chrono().naive_utc());
            let f = spec.get("format").map(text).filter(|s| !s.is_empty()).unwrap_or("%Y-%m-%dT%H:%M:%S.%LZ");
            Ok(Some(Bson::String(format_date_mongo(&t, f))))
        }
        _ => Err(DbError::msg(format!("unknown expression operator {op}"))),
    }
}

/// parse_tz reads a time zone as seconds east of UTC: UTC, an offset (+05:30) or India's zone by name.
fn parse_tz(tz: &str) -> Option<i32> {
    if tz.is_empty() || tz == "UTC" || tz == "Z" {
        return Some(0);
    }
    let b = tz.as_bytes();
    if tz.len() >= 5 && (b[0] == b'+' || b[0] == b'-') {
        let sign = if b[0] == b'-' { -1 } else { 1 };
        let clean = tz[1..].replace(':', "");
        if clean.len() == 4 {
            if let (Ok(h), Ok(m)) = (clean[..2].parse::<i32>(), clean[2..].parse::<i32>()) {
                return Some(sign * (h * 3600 + m * 60));
            }
        }
    }
    match tz {
        "Asia/Kolkata" | "Asia/Calcutta" => Some(5 * 3600 + 30 * 60),
        _ => None,
    }
}

fn format_date_mongo<T: Datelike + Timelike>(t: &T, f: &str) -> String {
    let mut out = String::with_capacity(f.len() + 8);
    let mut chars = f.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '%' {
            let rep = match chars.peek() {
                Some('Y') => Some(format!("{:04}", t.year())),
                Some('m') => Some(format!("{:02}", t.month())),
                Some('d') => Some(format!("{:02}", t.day())),
                Some('H') => Some(format!("{:02}", t.hour())),
                Some('M') => Some(format!("{:02}", t.minute())),
                Some('S') => Some(format!("{:02}", t.second())),
                Some('L') => Some(format!("{:03}", t.nanosecond() / 1_000_000)),
                _ => None,
            };
            if let Some(r) = rep {
                chars.next();
                out.push_str(&r);
                continue;
            }
        }
        out.push(c);
    }
    out
}

/// project_doc applies a MongoDB find projection to doc.
pub fn project_doc(doc: &Document, proj: &Document) -> Document {
    if proj.is_empty() {
        return doc.clone();
    }
    let (mut include_id, mut has_id_spec, mut inclusive, mut exclusive) = (true, false, false, false);
    for (k, v) in proj {
        if k == "_id" {
            has_id_spec = true;
            include_id = truthy(Some(v));
            continue;
        }
        if truthy(Some(v)) {
            inclusive = true;
        } else {
            exclusive = true;
        }
    }
    if !inclusive && !exclusive {
        // Only _id was mentioned (e.g. {_id: 0} or {_id: 1})
        if has_id_spec && !include_id {
            let mut out = doc.clone();
            out.remove("_id");
            return out;
        }
        if has_id_spec && include_id {
            let mut out = Document::new();
            if let Some(id) = doc.get("_id") {
                out.insert("_id", id.clone());
            }
            return out;
        }
        return doc.clone();
    }
    if inclusive {
        let mut out = Document::new();
        if include_id {
            if let Some(id) = doc.get("_id") {
                out.insert("_id", id.clone());
            }
        }
        for (k, v) in proj {
            if k == "_id" || !truthy(Some(v)) {
                continue;
            }
            let parts: Vec<&str> = k.split('.').collect();
            copy_path(&mut out, doc, &parts);
        }
        return out;
    }
    // Exclusive projection: copy doc without excluded paths.
    let mut out = doc.clone();
    if has_id_spec && !include_id {
        out.remove("_id");
    }
    for (k, v) in proj {
        if k == "_id" || truthy(Some(v)) {
            continue;
        }
        let parts: Vec<&str> = k.split('.').collect();
        remove_path(&mut out, &parts);
    }
    out
}

pub fn copy_path(dst: &mut Document, src: &Document, parts: &[&str]) {
    let Some((head, rest)) = parts.split_first() else { return };
    let Some(v) = src.get(*head) else { return };
    if rest.is_empty() {
        dst.insert(*head, v.clone());
        return;
    }
    match v {
        Bson::Document(x) => {
            let mut sub = match dst.get(*head) {
                Some(Bson::Document(e)) => e.clone(),
                _ => Document::new(),
            };
            copy_path(&mut sub, x, rest);
            if !sub.is_empty() {
                dst.insert(*head, sub);
            }
        }
        Bson::Array(x) => {
            let mut arr = match dst.get(*head) {
                Some(Bson::Array(e)) if e.len() == x.len() => e.clone(),
                _ => vec![Bson::Document(Document::new()); x.len()],
            };
            let mut any_set = false;
            for (i, elem) in x.iter().enumerate() {
                if let Bson::Document(d) = elem {
                    let mut sub = match &arr[i] {
                        Bson::Document(e) => e.clone(),
                        _ => Document::new(),
                    };
                    copy_path(&mut sub, d, rest);
                    if !sub.is_empty() {
                        any_set = true;
                    }
                    arr[i] = Bson::Document(sub);
                }
            }
            if any_set || x.is_empty() {
                dst.insert(*head, arr);
            }
        }
        _ => {}
    }
}

pub fn remove_path<S: AsRef<str>>(d: &mut Document, parts: &[S]) {
    let Some((head, rest)) = parts.split_first() else { return };
    if rest.is_empty() {
        d.remove(head.as_ref());
        return;
    }
    match d.get_mut(head.as_ref()) {
        Some(Bson::Document(x)) => remove_path(x, rest),
        Some(Bson::Array(x)) => {
            for elem in x.iter_mut() {
                if let Bson::Document(sub) = elem {
                    remove_path(sub, rest);
                }
            }
        }
        _ => {}
    }
}

/// set_path_doc sets a plain dotted path (no $ positional operators) on d.
pub fn set_path_doc<S: AsRef<str>>(d: &mut Document, parts: &[S], val: Bson) {
    let Some((head, rest)) = parts.split_first() else { return };
    if rest.is_empty() {
        d.insert(head.as_ref(), val);
        return;
    }
    let mut sub = match d.get(head.as_ref()) {
        Some(Bson::Document(x)) => x.clone(),
        _ => Document::new(),
    };
    set_path_doc(&mut sub, rest, val);
    d.insert(head.as_ref(), sub);
}

/// sort_key_desc says whether a sort or index direction value is descending.
pub fn is_desc(v: &Bson) -> bool {
    match number(v) {
        Some((i, f, is_int)) => {
            if is_int {
                i < 0
            } else {
                f < 0.0
            }
        }
        None => false,
    }
}

/// sort_docs orders docs (stably) according to a MongoDB sort specification.
pub fn sort_docs(docs: &mut [Document], spec: &Document) {
    sort_by_spec(docs, spec, |d| d);
}

/// sort_by_spec orders any items holding a document by a sort specification, stably.
pub fn sort_by_spec<T, F: Fn(&T) -> &Document>(items: &mut [T], spec: &Document, get: F) {
    if spec.is_empty() || items.len() <= 1 {
        return;
    }
    let keys: Vec<(Vec<String>, bool)> =
        spec.iter().map(|(k, v)| (k.split('.').map(str::to_string).collect(), is_desc(v))).collect();
    items.sort_by(|a, b| {
        for (parts, desc) in &keys {
            let (da, db) = (get(a), get(b));
            let va = sort_val(da, parts, *desc);
            let vb = sort_val(db, parts, *desc);
            let c = compare_val(va, vb);
            if c != Ordering::Equal {
                return if *desc { c.reverse() } else { c };
            }
        }
        Ordering::Equal
    });
}

fn sort_val<'a>(d: &'a Document, parts: &[String], desc: bool) -> Val<'a> {
    let vals = resolve(d, parts);
    // For arrays, the minimum element sorts ascending and the maximum descending.
    let expanded = expand(&vals);
    let mut it = expanded.into_iter();
    let mut best = it.next().flatten();
    for v in it {
        let c = compare_val(v, best);
        if (!desc && c == Ordering::Less) || (desc && c == Ordering::Greater) {
            best = v;
        }
    }
    best
}

fn num_arg(v: &Bson, what: &str) -> Result<i64, DbError> {
    let (i, f, is_int) = number(v).ok_or_else(|| DbError::msg(format!("{what} needs a number")))?;
    Ok(if is_int { i } else { f as i64 })
}

/// run_pipeline executes MongoDB aggregation pipeline stages over docs.
pub fn run_pipeline(docs: Vec<Document>, stages: &[Document]) -> Result<Vec<Document>, DbError> {
    let mut cur = docs;
    for st in stages {
        if st.len() != 1 {
            return Err(DbError::msg("pipeline stage must have 1 key"));
        }
        let (name, arg) = st.iter().next().unwrap();
        match name.as_str() {
            "$match" => {
                let Bson::Document(f) = arg else { return Err(DbError::msg("$match needs a document")) };
                let n = compile(f)?;
                cur.retain(|d| n.matches(d));
            }
            "$sort" => {
                let Bson::Document(s) = arg else { return Err(DbError::msg("$sort needs a document")) };
                sort_docs(&mut cur, s);
            }
            "$skip" => {
                let i = num_arg(arg, "$skip")?;
                if i <= 0 {
                    continue;
                }
                if i as usize >= cur.len() {
                    cur.clear();
                } else {
                    cur.drain(..i as usize);
                }
            }
            "$limit" => {
                let i = num_arg(arg, "$limit")?;
                if i < 0 {
                    return Err(DbError::msg("$limit must be non-negative"));
                }
                cur.truncate(i as usize);
            }
            "$unwind" => cur = stage_unwind(cur, arg)?,
            "$group" => {
                let Bson::Document(g) = arg else { return Err(DbError::msg("$group needs a document")) };
                cur = stage_group(&cur, g)?;
            }
            "$set" | "$addFields" => {
                let Bson::Document(s) = arg else { return Err(DbError::msg("$set needs a document")) };
                let mut next = Vec::with_capacity(cur.len());
                for d in &cur {
                    let mut cp = d.clone();
                    for (k, e) in s {
                        if let Some(v) = eval(e, d, None)? {
                            let parts: Vec<&str> = k.split('.').collect();
                            set_path_doc(&mut cp, &parts, v);
                        }
                    }
                    next.push(cp);
                }
                cur = next;
            }
            "$unset" => {
                let fields: Vec<String> = match arg {
                    Bson::String(s) => vec![s.clone()],
                    Bson::Array(a) => a.iter().map(|f| text(f).to_string()).collect(),
                    _ => Vec::new(),
                };
                for d in cur.iter_mut() {
                    for f in &fields {
                        let parts: Vec<&str> = f.split('.').collect();
                        remove_path(d, &parts);
                    }
                }
            }
            "$project" => {
                let Bson::Document(p) = arg else { return Err(DbError::msg("$project needs a document")) };
                cur = stage_project(&cur, p)?;
            }
            "$facet" => {
                let Bson::Document(fd) = arg else { return Err(DbError::msg("$facet needs a document")) };
                let mut res = Document::new();
                for (k, v) in fd {
                    let Bson::Array(a) = v else {
                        return Err(DbError::msg(format!("$facet branch {k} must be array")));
                    };
                    let mut sub = Vec::with_capacity(a.len());
                    for s in a {
                        match s {
                            Bson::Document(sd) => sub.push(sd.clone()),
                            _ => return Err(DbError::msg("a pipeline stage must be a document")),
                        }
                    }
                    let out = run_pipeline(cur.clone(), &sub)?;
                    res.insert(k.clone(), Bson::Array(out.into_iter().map(Bson::Document).collect()));
                }
                cur = vec![res];
            }
            _ => return Err(DbError::msg(format!("unknown pipeline stage {name}"))),
        }
    }
    Ok(cur)
}

fn stage_unwind(docs: Vec<Document>, arg: &Bson) -> Result<Vec<Document>, DbError> {
    let (path, preserve) = match arg {
        Bson::String(s) => (s.clone(), false),
        Bson::Document(x) => (
            text(x.get("path").unwrap_or(&Bson::Null)).to_string(),
            x.get("preserveNullAndEmptyArrays").is_some_and(|p| truthy(Some(p))),
        ),
        _ => return Err(DbError::msg("$unwind expects string or document")),
    };
    let path = path.strip_prefix('$').unwrap_or(&path).to_string();
    let parts: Vec<String> = path.split('.').map(str::to_string).collect();
    let mut out = Vec::with_capacity(docs.len());
    for d in docs {
        let v = eval_path_doc(&d, &parts);
        let Some(Bson::Array(a)) = v else {
            if preserve && is_null(v.as_ref()) {
                out.push(d);
            }
            continue;
        };
        if a.is_empty() {
            if preserve {
                let mut cp = d;
                remove_path(&mut cp, &parts);
                out.push(cp);
            }
            continue;
        }
        for elem in a {
            let mut cp = d.clone();
            set_path_doc(&mut cp, &parts, elem);
            out.push(cp);
        }
    }
    Ok(out)
}

fn stage_group(docs: &[Document], spec: &Document) -> Result<Vec<Document>, DbError> {
    let id_expr = spec.get("_id").ok_or_else(|| DbError::msg("$group requires _id"))?;
    let mut accs: Vec<(&str, &str, &Bson)> = Vec::new();
    for (k, v) in spec {
        if k == "_id" {
            continue;
        }
        match v {
            Bson::Document(ad) if ad.len() == 1 => {
                let (op, a) = ad.iter().next().unwrap();
                accs.push((k.as_str(), op.as_str(), a));
            }
            _ => return Err(DbError::msg(format!("$group accumulator {k} must be 1-key doc"))),
        }
    }
    struct Bucket {
        id: Bson,
        vals: Vec<Bson>,
    }
    let mut order: Vec<Vec<u8>> = Vec::new();
    let mut buckets: FxHashMap<Vec<u8>, Bucket> = FxHashMap::default();
    for d in docs {
        let gid = eval(id_expr, d, None)?.unwrap_or(Bson::Null);
        let gk = key_of(&gid);
        if !buckets.contains_key(&gk) {
            let vals = accs
                .iter()
                .map(|(_, op, _)| match *op {
                    "$sum" => Bson::Int64(0),
                    "$addToSet" | "$push" => Bson::Array(Vec::new()),
                    _ => Bson::Null,
                })
                .collect();
            buckets.insert(gk.clone(), Bucket { id: gid, vals });
            order.push(gk.clone());
        }
        let b = buckets.get_mut(&gk).unwrap();
        for (i, (_, op, a)) in accs.iter().enumerate() {
            let v = eval(a, d, None)?;
            match *op {
                "$sum" => {
                    if is_null(v.as_ref()) {
                        continue;
                    }
                    let Some((vi, vf, v_int)) = v.as_ref().and_then(number) else { continue };
                    let (ci, cf, c_int) = number(&b.vals[i]).unwrap_or((0, 0.0, true));
                    b.vals[i] = if c_int && v_int {
                        Bson::Int64(ci.wrapping_add(vi))
                    } else {
                        let cf = if c_int { ci as f64 } else { cf };
                        let vf = if v_int { vi as f64 } else { vf };
                        Bson::Double(cf + vf)
                    };
                }
                "$min" | "$max" => {
                    if is_null(v.as_ref()) {
                        continue;
                    }
                    let v = v.unwrap();
                    let c = compare(&v, &b.vals[i]);
                    if matches!(b.vals[i], Bson::Null)
                        || (*op == "$min" && c == Ordering::Less)
                        || (*op == "$max" && c == Ordering::Greater)
                    {
                        b.vals[i] = v;
                    }
                }
                "$first" => {
                    if matches!(b.vals[i], Bson::Null) {
                        b.vals[i] = v.unwrap_or(Bson::Null);
                    }
                }
                "$last" => b.vals[i] = v.unwrap_or(Bson::Null),
                "$push" => {
                    if let (Some(v), Bson::Array(a)) = (v, &mut b.vals[i]) {
                        a.push(v);
                    }
                }
                "$addToSet" => {
                    if let (Some(v), Bson::Array(a)) = (v, &mut b.vals[i]) {
                        if !a.iter().any(|p| equal(p, &v)) {
                            a.push(v);
                        }
                    }
                }
                other => return Err(DbError::msg(format!("unknown accumulator {other}"))),
            }
        }
    }
    let mut out = Vec::with_capacity(order.len());
    for gk in order {
        let b = buckets.remove(&gk).unwrap();
        let mut row = Document::new();
        row.insert("_id", b.id);
        for ((name, op, _), mut val) in accs.iter().zip(b.vals) {
            if *op == "$sum" {
                if let Bson::Double(f) = val {
                    if f.is_nan() {
                        val = Bson::Double(0.0);
                    }
                }
            }
            row.insert(*name, val);
        }
        out.push(row);
    }
    Ok(out)
}

fn is_expr_doc(v: &Bson) -> bool {
    matches!(v, Bson::Document(d) if d.keys().next().is_some_and(|k| k.starts_with('$')))
}

fn stage_project(docs: &[Document], spec: &Document) -> Result<Vec<Document>, DbError> {
    let (mut include_id, mut has_id, mut has_expr_or_include) = (true, false, false);
    for (k, v) in spec {
        let is_ref = matches!(v, Bson::String(s) if s.starts_with('$'));
        if k == "_id" {
            has_id = true;
            if is_ref || matches!(v, Bson::Document(_)) {
                has_expr_or_include = true;
            } else {
                include_id = truthy(Some(v));
            }
            continue;
        }
        if is_ref || matches!(v, Bson::Document(_)) || truthy(Some(v)) {
            has_expr_or_include = true;
        }
    }
    if !has_expr_or_include && (!has_id || !include_id) {
        return Ok(docs.iter().map(|d| project_doc(d, spec)).collect());
    }
    let split: Vec<Vec<&str>> = spec.keys().map(|k| k.split('.').collect()).collect();
    let mut out = Vec::with_capacity(docs.len());
    for d in docs {
        let mut row = Document::new();
        if include_id {
            if let Some(id) = d.get("_id") {
                row.insert("_id", id.clone());
            }
        }
        for (j, (k, v)) in spec.iter().enumerate() {
            if k == "_id" {
                if has_id && !include_id {
                    continue;
                }
                if let Bson::String(s) = v {
                    if s.starts_with('$') {
                        row.insert("_id", eval(v, d, None)?.unwrap_or(Bson::Null));
                    }
                }
                continue;
            }
            if matches!(v, Bson::String(_)) || is_expr_doc(v) {
                if let Some(x) = eval(v, d, None)? {
                    row.insert(k.clone(), x);
                }
            } else if truthy(Some(v)) {
                copy_path(&mut row, d, &split[j]);
            }
        }
        out.push(row);
    }
    Ok(out)
}

