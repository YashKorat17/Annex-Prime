//! A filter is compiled once a call into a tree of nodes, then matched against each document the call reads. The
//! operators are the ones AnnexOne uses, with MongoDB's meaning: a field path reaches into arrays of documents
//! ("lines.pro_id"), a value matches an array that holds it, null matches a missing field, and $gt, $lt and the like
//! only compare values of one type ($gt: "" is any text that is not empty). An operator this module does not know
//! is an error, never a silent mismatch.

use std::sync::{Arc, LazyLock};

use bson::{Bson, Document};
use dashmap::DashMap;
use regex::Regex;
use rustc_hash::FxBuildHasher;

use super::eval::eval;
use super::value::{class, compare, equal, is_null, number, text, truthy, Val};
use super::DbError;

#[derive(Debug, Clone)]
pub enum Node {
    And(Vec<Node>),
    Or(Vec<Node>),
    Nor(Vec<Node>),
    /// $expr: an aggregation expression read against the document.
    Expr(Bson),
    /// one field path tested with one or more operators, all of which must hold.
    Path(PathNode),
}

#[derive(Debug, Clone)]
pub struct PathNode {
    pub path: String,
    pub parts: Vec<String>,
    pub ops: Vec<Op>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpKind {
    Eq,
    Ne,
    Gt,
    Gte,
    Lt,
    Lte,
    In,
    Nin,
    Exists,
    Regex,
    ElemMatch,
    Size,
    All,
    Not,
}

#[derive(Debug, Clone)]
pub struct Op {
    pub kind: OpKind,
    /// the value compared with; for a $regex operator its pattern and options (null for a bare regular expression).
    pub val: Bson,
    pub list: Vec<Bson>,
    pub re: Option<Arc<Regex>>,
    /// $elemMatch on documents
    pub sub: Option<Box<Node>>,
    /// $elemMatch on values, $not
    pub ops: Vec<Op>,
    /// $exists
    pub set: bool,
    /// $size
    pub size: i64,
}

impl Op {
    fn new(kind: OpKind) -> Op {
        Op { kind, val: Bson::Null, list: Vec::new(), re: None, sub: None, ops: Vec::new(), set: false, size: 0 }
    }
    fn with_val(kind: OpKind, val: Bson) -> Op {
        Op { val, ..Op::new(kind) }
    }
}

impl Node {
    pub fn matches(&self, d: &Document) -> bool {
        match self {
            Node::And(kids) => kids.iter().all(|c| c.matches(d)),
            Node::Or(kids) => kids.iter().any(|c| c.matches(d)),
            Node::Nor(kids) => !kids.iter().any(|c| c.matches(d)),
            Node::Expr(e) => match eval(e, d, None) {
                Ok(v) => truthy(v.as_ref()),
                Err(_) => false,
            },
            Node::Path(p) => {
                let mut vals = Vec::with_capacity(2);
                resolve_doc(d, &p.parts, &mut vals);
                holds(&vals, &p.ops)
            }
        }
    }
}

/// holds says whether every operator holds for the values a path reached.
pub fn holds(vals: &[Val], ops: &[Op]) -> bool {
    ops.iter().all(|o| o.test(vals))
}

/// compile turns a filter document into its node tree.
pub fn compile(d: &Document) -> Result<Node, DbError> {
    let mut out = Vec::with_capacity(d.len());
    for (k, v) in d {
        match k.as_str() {
            "$and" | "$or" | "$nor" => {
                let arr = match v {
                    Bson::Array(a) if !a.is_empty() => a,
                    _ => return Err(DbError::msg(format!("{k} needs a non-empty array"))),
                };
                let mut kids = Vec::with_capacity(arr.len());
                for x in arr {
                    match x {
                        Bson::Document(sub) => kids.push(compile(sub)?),
                        _ => return Err(DbError::msg(format!("{k} holds documents"))),
                    }
                }
                out.push(match k.as_str() {
                    "$and" => Node::And(kids),
                    "$or" => Node::Or(kids),
                    _ => Node::Nor(kids),
                });
            }
            "$expr" => out.push(Node::Expr(v.clone())),
            "$comment" => {}
            _ => {
                if k.starts_with('$') {
                    return Err(DbError::msg(format!("unknown top-level operator {k}")));
                }
                let ops = compile_ops(v)?;
                out.push(Node::Path(PathNode { path: k.clone(), parts: k.split('.').map(str::to_string).collect(), ops }));
            }
        }
    }
    Ok(Node::And(out))
}

/// is_ops says whether a value is an operator document ({$gt: 1}) rather than a document to compare with.
pub fn is_ops(v: &Bson) -> bool {
    match v {
        Bson::Document(d) => d.keys().next().is_some_and(|k| k.starts_with('$')),
        _ => false,
    }
}

/// compile_ops reads the operators of one field: {$gt: 1, $lt: 5}, a regular expression, or a value to equal.
pub fn compile_ops(v: &Bson) -> Result<Vec<Op>, DbError> {
    if let Bson::RegularExpression(r) = v {
        let re = regex(&r.pattern, &r.options)?;
        return Ok(vec![Op { re: Some(re), ..Op::new(OpKind::Regex) }]);
    }
    if !is_ops(v) {
        return Ok(vec![Op::with_val(OpKind::Eq, v.clone())]);
    }
    let Bson::Document(d) = v else { unreachable!() };
    let mut ops = Vec::with_capacity(d.len());
    let (mut pattern, mut options, mut has_regex) = (String::new(), String::new(), false);
    for (k, e) in d {
        match k.as_str() {
            "$eq" | "$ne" | "$gt" | "$gte" | "$lt" | "$lte" => {
                if let (Bson::RegularExpression(r), "$eq") = (e, k.as_str()) {
                    let re = regex(&r.pattern, &r.options)?;
                    ops.push(Op { re: Some(re), ..Op::new(OpKind::Regex) });
                    continue;
                }
                let kind = match k.as_str() {
                    "$eq" => OpKind::Eq,
                    "$ne" => OpKind::Ne,
                    "$gt" => OpKind::Gt,
                    "$gte" => OpKind::Gte,
                    "$lt" => OpKind::Lt,
                    _ => OpKind::Lte,
                };
                ops.push(Op::with_val(kind, e.clone()));
            }
            "$in" | "$nin" | "$all" => {
                let Bson::Array(arr) = e else {
                    return Err(DbError::msg(format!("{k} needs an array")));
                };
                let kind = match k.as_str() {
                    "$in" => OpKind::In,
                    "$nin" => OpKind::Nin,
                    _ => OpKind::All,
                };
                ops.push(Op { list: arr.clone(), ..Op::new(kind) });
            }
            "$exists" => ops.push(Op { set: truthy(Some(e)), ..Op::new(OpKind::Exists) }),
            "$regex" => {
                has_regex = true;
                match e {
                    Bson::String(s) => pattern = s.clone(),
                    Bson::RegularExpression(r) => {
                        pattern = r.pattern.clone();
                        options = format!("{}{}", r.options, options);
                    }
                    _ => return Err(DbError::msg("$regex needs text")),
                }
            }
            "$options" => options.push_str(text(e)),
            "$size" => {
                let Some((i, f, is_int)) = number(e) else {
                    return Err(DbError::msg("$size needs a whole number"));
                };
                if !is_int && f != (f as i64) as f64 {
                    return Err(DbError::msg("$size needs a whole number"));
                }
                ops.push(Op { size: if is_int { i } else { f as i64 }, ..Op::new(OpKind::Size) });
            }
            "$elemMatch" => {
                let Bson::Document(sub) = e else {
                    return Err(DbError::msg("$elemMatch needs a document"));
                };
                let first = sub.keys().next().map(String::as_str).unwrap_or("");
                let mut o = Op::new(OpKind::ElemMatch);
                if is_ops(e) && !first.starts_with("$and") && !first.starts_with("$or") && !first.starts_with("$nor") {
                    o.ops = compile_ops(e)?;
                } else {
                    o.sub = Some(Box::new(compile(sub)?));
                }
                ops.push(o);
            }
            "$not" => ops.push(Op { ops: compile_ops(e)?, ..Op::new(OpKind::Not) }),
            "$comment" => {}
            _ => return Err(DbError::msg(format!("unknown operator {k}"))),
        }
    }
    if has_regex {
        let re = regex(&pattern, &options)?;
        ops.push(Op {
            re: Some(re),
            val: Bson::RegularExpression(bson::Regex { pattern, options }),
            ..Op::new(OpKind::Regex)
        });
    }
    Ok(ops)
}

static REGEX_CACHE: LazyLock<DashMap<String, Arc<Regex>, FxBuildHasher>> =
    LazyLock::new(|| DashMap::with_hasher_and_shard_amount(FxBuildHasher, 16));

/// regex compiles a MongoDB regular expression with its options (i, m, s, x), once.
pub fn regex(pattern: &str, options: &str) -> Result<Arc<Regex>, DbError> {
    let key = format!("{options}/{pattern}");
    if let Some(re) = REGEX_CACHE.get(&key) {
        return Ok(re.clone());
    }
    let mut flags = String::new();
    let mut pattern = pattern.to_string();
    for o in options.chars() {
        match o {
            'i' | 'm' | 's' => flags.push(o),
            'x' => {
                // Extended: whitespace and # comments in the pattern are left out.
                let mut b = String::with_capacity(pattern.len());
                for line in pattern.split('\n') {
                    let line = line.split('#').next().unwrap_or("");
                    for w in line.split_whitespace() {
                        b.push_str(w);
                    }
                }
                pattern = b;
            }
            _ => {}
        }
    }
    if !flags.is_empty() {
        pattern = format!("(?{flags}){pattern}");
    }
    let re = Arc::new(Regex::new(&pattern).map_err(|e| DbError::msg(format!("bad regular expression: {e}")))?);
    if REGEX_CACHE.len() < 4096 {
        REGEX_CACHE.insert(key, re.clone());
    }
    Ok(re)
}

/// resolve_doc is every value a field path reaches in a document: through documents by name, through arrays by
/// position ("tags.0") or into each document they hold ("lines.pro_id"). A path that reaches nothing yields missing.
pub fn resolve_doc<'a>(d: &'a Document, parts: &[String], out: &mut Vec<Val<'a>>) {
    let Some((head, rest)) = parts.split_first() else {
        return;
    };
    match d.get(head) {
        None => out.push(None),
        Some(f) => resolve_val(f, rest, out),
    }
}

pub fn resolve_val<'a>(v: &'a Bson, parts: &[String], out: &mut Vec<Val<'a>>) {
    let Some(head) = parts.first() else {
        out.push(Some(v));
        return;
    };
    match v {
        Bson::Document(d) => resolve_doc(d, parts, out),
        Bson::Array(a) => {
            if let Some(i) = position(head) {
                match a.get(i) {
                    Some(e) => resolve_val(e, &parts[1..], out),
                    None => out.push(None),
                }
                return;
            }
            let start = out.len();
            for e in a {
                if let Bson::Document(d) = e {
                    resolve_doc(d, parts, out);
                }
            }
            if out.len() == start {
                out.push(None);
            }
        }
        _ => out.push(None),
    }
}

/// resolve is resolve_doc returning the values.
pub fn resolve<'a>(d: &'a Document, parts: &[String]) -> Vec<Val<'a>> {
    let mut out = Vec::with_capacity(2);
    resolve_doc(d, parts, &mut out);
    out
}

/// position reads a path part that names an array position: digits only.
pub fn position(s: &str) -> Option<usize> {
    if s.is_empty() || s.len() > 9 || !s.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

/// expand is the values a comparison looks at: a value, and each element of it when it is an array.
pub fn expand<'a>(vals: &[Val<'a>]) -> Vec<Val<'a>> {
    let mut out = Vec::with_capacity(vals.len() + 4);
    for v in vals {
        out.push(*v);
        if let Some(Bson::Array(a)) = v {
            out.extend(a.iter().map(Some));
        }
    }
    out
}

impl Op {
    pub fn test(&self, vals: &[Val]) -> bool {
        match self.kind {
            OpKind::Eq => eq_any(vals, &self.val),
            OpKind::Ne => !eq_any(vals, &self.val),
            OpKind::Gt | OpKind::Gte | OpKind::Lt | OpKind::Lte => {
                if is_null(Some(&self.val)) {
                    // $gte and $lte null are null's equality; $gt and $lt null match nothing.
                    return matches!(self.kind, OpKind::Gte | OpKind::Lte) && eq_any(vals, &Bson::Null);
                }
                let want = class(&self.val);
                for v in expand(vals) {
                    let Some(v) = v else { continue };
                    if class(v) != want {
                        continue;
                    }
                    let c = compare(v, &self.val);
                    let ok = match self.kind {
                        OpKind::Gt => c.is_gt(),
                        OpKind::Gte => c.is_ge(),
                        OpKind::Lt => c.is_lt(),
                        _ => c.is_le(),
                    };
                    if ok {
                        return true;
                    }
                }
                false
            }
            OpKind::In => in_any(vals, &self.list),
            OpKind::Nin => !in_any(vals, &self.list),
            OpKind::Exists => vals.iter().any(|v| v.is_some()) == self.set,
            OpKind::Regex => {
                let re = self.re.as_ref();
                for v in expand(vals) {
                    match v {
                        Some(Bson::String(s)) | Some(Bson::Symbol(s)) => {
                            if re.is_some_and(|re| re.is_match(s)) {
                                return true;
                            }
                        }
                        Some(Bson::RegularExpression(r)) => {
                            if let Bson::RegularExpression(want) = &self.val {
                                if r.pattern == want.pattern && r.options == want.options {
                                    return true;
                                }
                            }
                        }
                        _ => {}
                    }
                }
                false
            }
            OpKind::Size => vals.iter().any(|v| matches!(v, Some(Bson::Array(a)) if a.len() as i64 == self.size)),
            OpKind::ElemMatch => {
                for v in vals {
                    let Some(Bson::Array(a)) = v else { continue };
                    for e in a {
                        if let Some(sub) = &self.sub {
                            if let Bson::Document(d) = e {
                                if sub.matches(d) {
                                    return true;
                                }
                            }
                        } else if holds(&[Some(e)], &self.ops) {
                            return true;
                        }
                    }
                }
                false
            }
            OpKind::All => {
                if self.list.is_empty() {
                    return false;
                }
                for want in &self.list {
                    if let Bson::Document(d) = want {
                        if d.len() == 1 && d.keys().next().map(String::as_str) == Some("$elemMatch") {
                            match compile_ops(want) {
                                Ok(ops) if holds(vals, &ops) => continue,
                                _ => return false,
                            }
                        }
                    }
                    if !in_any(vals, std::slice::from_ref(want)) {
                        return false;
                    }
                }
                true
            }
            OpKind::Not => !holds(vals, &self.ops),
        }
    }
}

/// eq_any says whether a path's values equal want: one of them, an element of one that is an array, or, for null, a
/// missing field.
pub fn eq_any(vals: &[Val], want: &Bson) -> bool {
    if is_null(Some(want)) {
        return expand(vals).into_iter().any(is_null);
    }
    expand(vals).into_iter().any(|v| v.is_some_and(|v| equal(v, want)))
}

/// in_any is $in: a value equals one of the list, or matches one of its regular expressions.
pub fn in_any(vals: &[Val], list: &[Bson]) -> bool {
    for want in list {
        if let Bson::RegularExpression(r) = want {
            let Ok(re) = regex(&r.pattern, &r.options) else { continue };
            if expand(vals).into_iter().any(|v| matches!(v, Some(Bson::String(s)) if re.is_match(s))) {
                return true;
            }
            continue;
        }
        if eq_any(vals, want) {
            return true;
        }
    }
    false
}

/// conjuncts is the parts of a filter that must all hold: its top-level fields and those of top-level $ands.
pub fn conjuncts(n: &Node) -> Vec<&Node> {
    let mut out = Vec::new();
    push_conjuncts(n, &mut out);
    out
}

pub fn push_conjuncts<'a>(n: &'a Node, out: &mut Vec<&'a Node>) {
    match n {
        Node::And(kids) => {
            for c in kids {
                push_conjuncts(c, out);
            }
        }
        _ => out.push(n),
    }
}

