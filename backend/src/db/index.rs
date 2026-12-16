//! Indexes and the query planner. An index entry is a partition (i = index name, p = the first field's value) sorted
//! by the rest of the key (c); a query picks the index whose entries are fewest to read for its filter and sort, or
//! the documents by _id, or a union of an $or's branches, or a scan. Every plan's documents are checked against the
//! whole filter after they are read, so a plan only decides what is read, never what matches.

use std::sync::{Arc, LazyLock};

use bson::{doc, Bson, Document};
use rustc_hash::{FxHashMap, FxHashSet};

use super::eval::is_desc;
use super::filter::{compile, conjuncts, position, push_conjuncts, Node, Op, OpKind};
use super::keys::{append_field, eq_prefix, invert, key_of, successor, text_prefix, IVal};
use super::value::{class, compare, equal, is_null};
use super::DbError;

pub const GLOBAL_BUCKETS: u8 = 8;

#[derive(Debug, Clone)]
pub struct IndexField {
    pub path: String,
    pub parts: Vec<String>,
    pub desc: bool,
}

#[derive(Debug)]
pub struct IndexDef {
    pub name: String,
    pub keys_doc: Document,
    pub fields: Vec<IndexField>,
    pub unique: bool,
    pub partial: Option<Node>,
    pub partial_doc: Option<Document>,
    pub expire_field: String,
    pub expire_after: i32,
    /// a 1-field non-unique range/sort index spread across GLOBAL_BUCKETS partitions
    pub bucketed: bool,
}

/// An index to create: its keys and options, as MongoDB's IndexModel.
#[derive(Debug, Clone, Default)]
pub struct IndexModel {
    pub keys: Document,
    pub name: Option<String>,
    pub unique: bool,
    pub partial: Option<Document>,
    pub ttl: Option<i32>,
}

impl IndexModel {
    pub fn new(keys: Document) -> Self {
        IndexModel { keys, ..Default::default() }
    }
    pub fn unique(mut self) -> Self {
        self.unique = true;
        self
    }
    pub fn name(mut self, n: &str) -> Self {
        self.name = Some(n.to_string());
        self
    }
    pub fn partial(mut self, p: Document) -> Self {
        self.partial = Some(p);
        self
    }
    pub fn ttl(mut self, secs: i32) -> Self {
        self.ttl = Some(secs);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IndexEntry {
    pub i: String,
    pub p: Vec<u8>,
    pub c: Vec<u8>,
    /// populated only when unique
    pub uk: Vec<u8>,
}

/// default_index_name builds the canonical index name (e.g. "tid_1_c_at_-1__id_1").
pub fn default_index_name(keys: &Document) -> String {
    let mut parts = Vec::with_capacity(keys.len() * 2);
    for (k, v) in keys {
        parts.push(k.clone());
        parts.push(if is_desc(v) { "-1".into() } else { "1".into() });
    }
    parts.join("_")
}

fn fields_of(keys: &Document) -> Vec<IndexField> {
    keys.iter()
        .map(|(k, v)| IndexField { path: k.clone(), parts: k.split('.').map(str::to_string).collect(), desc: is_desc(v) })
        .collect()
}

fn is_global_range_field(path: &str) -> bool {
    matches!(path, "at" | "c_at" | "u_at" | "del_at" | "due" | "to" | "exp" | "price")
}

pub fn compile_index_model(m: &IndexModel) -> Result<IndexDef, DbError> {
    if m.keys.is_empty() {
        return Err(DbError::msg("index keys cannot be empty"));
    }
    let name = m.name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| default_index_name(&m.keys));
    let fields = fields_of(&m.keys);
    let mut def = IndexDef {
        name,
        keys_doc: m.keys.clone(),
        fields,
        unique: m.unique,
        partial: None,
        partial_doc: None,
        expire_field: String::new(),
        expire_after: 0,
        bucketed: false,
    };
    if let Some(p) = &m.partial {
        def.partial = Some(compile(p)?);
        def.partial_doc = Some(p.clone());
    }
    if let Some(t) = m.ttl.filter(|t| *t > 0) {
        def.expire_field = def.fields[0].path.clone();
        def.expire_after = t;
    }
    // Single-field non-unique indexes on time/due/expiry/price fields are queried by range or global sort without
    // an equality value, so they spread across GLOBAL_BUCKETS partitions sorted by the clustering column c.
    if !def.unique && def.fields.len() == 1 && is_global_range_field(&def.fields[0].path) {
        def.bucketed = true;
    }
    Ok(def)
}

/// decode_stored_indexes reads the index list kept in z_meta (idx:<collection>).
pub fn decode_stored_indexes(raw: &[u8]) -> Vec<Arc<IndexDef>> {
    let Ok(wrap) = bson::from_slice::<Document>(raw) else { return Vec::new() };
    let Ok(list) = wrap.get_array("list") else { return Vec::new() };
    let mut out = Vec::with_capacity(list.len());
    for sp in list {
        let Bson::Document(sp) = sp else { continue };
        let keys = sp.get_document("keys").cloned().unwrap_or_default();
        let fields = fields_of(&keys);
        let partial_doc = sp.get_document("partial").ok().filter(|p| !p.is_empty()).cloned();
        let expire_after = match sp.get("ttl") {
            Some(Bson::Int32(n)) => *n,
            Some(Bson::Int64(n)) => *n as i32,
            _ => 0,
        };
        let unique = sp.get_bool("unique").unwrap_or(false);
        let mut def = IndexDef {
            name: sp.get_str("name").unwrap_or("").to_string(),
            keys_doc: keys,
            fields,
            unique,
            partial: None,
            partial_doc: partial_doc.clone(),
            expire_field: String::new(),
            expire_after,
            bucketed: false,
        };
        if let Some(p) = &partial_doc {
            def.partial = compile(p).ok();
        }
        if expire_after > 0 && !def.fields.is_empty() {
            def.expire_field = def.fields[0].path.clone();
        }
        if !def.unique && def.fields.len() == 1 && is_global_range_field(&def.fields[0].path) {
            def.bucketed = true;
        }
        out.push(Arc::new(def));
    }
    out
}

/// encode_stored_indexes writes the index list as the Go docdb did: {list: [{name, keys, unique?, partial?, ttl?}]}.
pub fn encode_stored_indexes(defs: &[Arc<IndexDef>]) -> Vec<u8> {
    let list: Vec<Bson> = defs
        .iter()
        .map(|d| {
            let mut sp = doc! {"name": &d.name, "keys": d.keys_doc.clone()};
            if d.unique {
                sp.insert("unique", true);
            }
            if let Some(p) = d.partial_doc.as_ref().filter(|p| !p.is_empty()) {
                sp.insert("partial", p.clone());
            }
            if d.expire_after != 0 {
                sp.insert("ttl", d.expire_after);
            }
            Bson::Document(sp)
        })
        .collect();
    bson::to_vec(&doc! {"list": list}).unwrap_or_default()
}

pub static TID_INDEX: LazyLock<Arc<IndexDef>> = LazyLock::new(|| {
    Arc::new(IndexDef {
        name: "_tid".into(),
        keys_doc: doc! {"tid": 1},
        fields: vec![IndexField { path: "tid".into(), parts: vec!["tid".into()], desc: false }],
        unique: false,
        partial: None,
        partial_doc: None,
        expire_field: String::new(),
        expire_after: 0,
        bucketed: false,
    })
});

/// bucket_of spreads an _id over the global range indexes' partitions (FNV-1a, as the Go docdb).
pub fn bucket_of(id_key: &[u8]) -> u8 {
    let mut h: u32 = 0x811c_9dc5;
    for &b in id_key {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    (h % GLOBAL_BUCKETS as u32) as u8
}

fn ival_prefix(v: &IVal) -> Vec<u8> {
    match v {
        IVal::Missing => vec![2, super::keys::NULL_BYTE],
        IVal::Empty => vec![2, super::keys::EMPTY_BYTE],
        IVal::V(b) => eq_prefix(b),
    }
}

/// index_field_values returns the distinct values one index field holds in doc.
fn index_field_values(doc: &Document, parts: &[String]) -> Vec<IVal> {
    let mut vals = Vec::with_capacity(1);
    extract_doc(doc, parts, &mut vals);
    if vals.len() <= 1 {
        return vals;
    }
    let mut seen = FxHashSet::default();
    vals.into_iter().filter(|v| seen.insert(ival_prefix(v))).collect()
}

fn extract_doc(d: &Document, parts: &[String], out: &mut Vec<IVal>) {
    match d.get(&parts[0]) {
        None => out.push(IVal::Missing),
        Some(f) => extract_val(f, &parts[1..], out),
    }
}

fn extract_val(v: &Bson, parts: &[String], out: &mut Vec<IVal>) {
    if parts.is_empty() {
        match v {
            Bson::Array(a) if a.is_empty() => out.push(IVal::Empty),
            Bson::Array(a) => out.extend(a.iter().map(|e| IVal::V(e.clone()))),
            _ => out.push(IVal::V(v.clone())),
        }
        return;
    }
    match v {
        Bson::Document(d) => extract_doc(d, parts, out),
        Bson::Array(a) => {
            if let Some(i) = position(&parts[0]) {
                match a.get(i) {
                    Some(e) => extract_val(e, &parts[1..], out),
                    None => out.push(IVal::Missing),
                }
                return;
            }
            if a.is_empty() {
                out.push(IVal::Missing);
                return;
            }
            let start = out.len();
            for e in a {
                if let Bson::Document(d) = e {
                    extract_doc(d, parts, out);
                }
            }
            if out.len() == start {
                out.push(IVal::Missing);
            }
        }
        _ => out.push(IVal::Missing),
    }
}

/// build_doc_index_entries produces all x_<col> and u_<col> entries for doc across all active indexes.
pub fn build_doc_index_entries(doc: &Document, id_key: &[u8], defs: &[Arc<IndexDef>]) -> (Vec<IndexEntry>, Vec<IndexEntry>) {
    let mut xs = Vec::with_capacity(defs.len() + 1);
    let mut us = Vec::new();
    // Always maintain _tid when the document carries a company.
    if let Some(t) = doc.get("tid") {
        if !is_null(Some(t)) && !matches!(t, Bson::String(s) if s.is_empty()) {
            xs.push(IndexEntry { i: TID_INDEX.name.clone(), p: eq_prefix(t), c: Vec::new(), uk: Vec::new() });
        }
    }
    for def in defs {
        if def.partial.as_ref().is_some_and(|p| !p.matches(doc)) {
            continue;
        }
        let field_vals: Vec<Vec<IVal>> = def.fields.iter().map(|f| index_field_values(doc, &f.parts)).collect();
        // Every combination of the fields' values, at most 4096.
        let mut combos: Vec<Vec<&IVal>> = Vec::new();
        fn walk<'a>(fv: &'a [Vec<IVal>], depth: usize, cur: &mut Vec<&'a IVal>, out: &mut Vec<Vec<&'a IVal>>) {
            if out.len() >= 4096 {
                return;
            }
            if depth == fv.len() {
                out.push(cur.clone());
                return;
            }
            for v in &fv[depth] {
                cur.push(v);
                walk(fv, depth + 1, cur, out);
                cur.pop();
            }
        }
        walk(&field_vals, 0, &mut Vec::with_capacity(field_vals.len()), &mut combos);
        let mut seen = FxHashSet::default();
        for combo in combos {
            let (p, c) = if def.bucketed {
                let mut c = Vec::with_capacity(24);
                append_field(&mut c, combo[0], def.fields[0].desc);
                (vec![bucket_of(id_key)], c)
            } else {
                let p = ival_prefix(combo[0]);
                let mut c = Vec::with_capacity(32);
                for (j, v) in combo.iter().enumerate().skip(1) {
                    append_field(&mut c, v, def.fields[j].desc);
                }
                (p, c)
            };
            if seen.insert((p.clone(), c.clone())) {
                xs.push(IndexEntry { i: def.name.clone(), p, c, uk: Vec::new() });
            }
            if def.unique {
                let mut uk = Vec::with_capacity(32);
                for v in &combo {
                    uk.extend_from_slice(&ival_prefix(v));
                }
                us.push(IndexEntry { i: def.name.clone(), p: Vec::new(), c: Vec::new(), uk });
            }
        }
    }
    (xs, us)
}

// ----- Query planning -----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanKind {
    Empty,
    ById,
    Index,
    OrUnion,
    Scan,
}

#[derive(Debug, Clone)]
pub struct QueryPlan {
    pub kind: PlanKind,
    pub ids: Vec<Vec<u8>>,
    pub idx: Option<Arc<IndexDef>>,
    /// partition keys p (or bucket IDs for a bucketed index)
    pub partitions: Vec<Vec<u8>>,
    /// clustering lower bound (inclusive; empty = unbounded)
    pub c_lo: Vec<u8>,
    /// clustering upper bound (exclusive; empty = unbounded)
    pub c_hi: Vec<u8>,
    pub reverse: bool,
    /// the index scan order already satisfies the requested sort
    pub sort_exact: bool,
    /// no sort was asked for (any order, so a LIMIT can stop early)
    pub unordered: bool,
    /// every top-level filter constraint is covered by the index prefix or its partial filter
    pub index_only: bool,
    pub eq_fields: usize,
    pub branches: Vec<QueryPlan>,
}

impl QueryPlan {
    fn of(kind: PlanKind) -> QueryPlan {
        QueryPlan {
            kind,
            ids: Vec::new(),
            idx: None,
            partitions: Vec::new(),
            c_lo: Vec::new(),
            c_hi: Vec::new(),
            reverse: false,
            sort_exact: false,
            unordered: false,
            index_only: false,
            eq_fields: 0,
            branches: Vec::new(),
        }
    }
    pub fn idx_name(&self) -> &str {
        self.idx.as_ref().map_or("", |i| i.name.as_str())
    }
}

type ByField<'a> = FxHashMap<String, Vec<&'a Op>>;

/// collect_constraints gathers field constraints across top-level conjuncts, the top-level $or nodes, and whether
/// any top-level constraint falls outside simple field operators ($or, $nor, $expr), which rules out index-only scans.
fn collect_constraints<'a>(conj: &[&'a Node]) -> (ByField<'a>, Vec<&'a Node>, bool) {
    let mut by: ByField = FxHashMap::default();
    let mut ors = Vec::new();
    let mut extra = false;
    for c in conj {
        match c {
            Node::Path(x) => {
                by.entry(x.path.clone()).or_default().extend(x.ops.iter());
                for o in &x.ops {
                    if o.kind == OpKind::ElemMatch {
                        if let Some(sub) = &o.sub {
                            for sc in conjuncts(sub) {
                                if let Node::Path(sn) = sc {
                                    by.entry(format!("{}.{}", x.path, sn.path)).or_default().extend(sn.ops.iter());
                                }
                            }
                        }
                    }
                }
            }
            Node::Or(_) => {
                ors.push(*c);
                extra = true;
            }
            _ => extra = true,
        }
    }
    (by, ors, extra)
}

/// plan_query plans a compiled filter.
pub fn plan_query(n: &Node, sort: &Document, defs: &[Arc<IndexDef>]) -> QueryPlan {
    plan_conj(&conjuncts(n), sort, defs)
}

fn plan_conj(conj: &[&Node], sort: &Document, defs: &[Arc<IndexDef>]) -> QueryPlan {
    let (by, ors, extra) = collect_constraints(conj);

    // 1. Direct _id lookup or _id $in.
    if let Some(ops) = by.get("_id") {
        for o in ops {
            if o.kind == OpKind::Eq {
                let mut p = QueryPlan::of(PlanKind::ById);
                p.ids = vec![key_of(&o.val)];
                return p;
            }
            if o.kind == OpKind::In {
                if o.list.is_empty() {
                    return QueryPlan::of(PlanKind::Empty);
                }
                if o.list.iter().all(|v| !matches!(v, Bson::RegularExpression(_))) {
                    let mut seen = FxHashSet::default();
                    let mut p = QueryPlan::of(PlanKind::ById);
                    for v in &o.list {
                        let k = key_of(v);
                        if seen.insert(k.clone()) {
                            p.ids.push(k);
                        }
                    }
                    return p;
                }
            }
        }
    }

    // 2. Score all indexes against top-level conjuncts and the sort.
    let best = pick_best_index(&by, extra, sort, defs);

    // 3. Without a narrowing index and with an $or, try the union of its branches, each with the outer filters.
    let weak = match &best {
        None => true,
        Some(b) => match &b.idx {
            None => true,
            Some(i) => i.name == "_tid" || (!i.unique && b.eq_fields <= 1 && b.c_lo.is_empty() && b.c_hi.is_empty()),
        },
    };
    if weak && !ors.is_empty() {
        for or in &ors {
            let Node::Or(branches) = or else { continue };
            let base: Vec<&Node> = conj.iter().copied().filter(|tc| !std::ptr::eq(*tc, *or)).collect();
            let mut plans = Vec::with_capacity(branches.len());
            let mut ok = true;
            for branch in branches {
                let mut comb = base.clone();
                push_conjuncts(branch, &mut comb);
                let bp = plan_conj(&comb, sort, defs);
                if bp.kind == PlanKind::Empty {
                    continue;
                }
                let selective = match bp.kind {
                    PlanKind::ById | PlanKind::OrUnion => true,
                    PlanKind::Index => bp.idx.as_ref().is_some_and(|i| {
                        i.name != "_tid"
                            && !i.bucketed
                            && (!bp.c_lo.is_empty() || !bp.c_hi.is_empty() || (i.unique && i.fields.len() == 1))
                    }),
                    _ => false,
                };
                if !selective {
                    ok = false;
                    break;
                }
                plans.push(bp);
            }
            if ok {
                if plans.is_empty() {
                    return QueryPlan::of(PlanKind::Empty);
                }
                let mut p = QueryPlan::of(PlanKind::OrUnion);
                p.branches = plans;
                return p;
            }
        }
    }
    best.unwrap_or_else(|| QueryPlan::of(PlanKind::Scan))
}

fn pick_best_index(by: &ByField, extra: bool, sort: &Document, defs: &[Arc<IndexDef>]) -> Option<QueryPlan> {
    let mut best: Option<QueryPlan> = None;
    let mut best_score = 0;
    for def in defs.iter().chain(std::iter::once(&*TID_INDEX)) {
        if def.partial.is_some() && !partial_satisfied(def, by) {
            continue;
        }
        if let (Some(p), score) = eval_index_plan(def, by, extra, sort) {
            if score > best_score {
                best = Some(p);
                best_score = score;
            }
        }
    }
    best
}

/// partial_satisfied is true only when the filter's constraints guarantee the index's partial filter holds.
fn partial_satisfied(def: &IndexDef, by: &ByField) -> bool {
    let Some(partial) = &def.partial else { return true };
    for c in conjuncts(partial) {
        let Node::Path(pn) = c else { return false };
        let Some(q) = by.get(&pn.path).filter(|q| !q.is_empty()) else { return false };
        if !pn.ops.iter().all(|req| op_implied(req, q)) {
            return false;
        }
    }
    true
}

/// op_implied_pub: one query operator guarantees a required one (for distinct's partial-index check).
pub fn op_implied_pub(req: &Op, qo: &Op) -> bool {
    op_implied(req, &[qo])
}

fn op_implied(req: &Op, q: &[&Op]) -> bool {
    for qo in q {
        match req.kind {
            OpKind::Eq => {
                if qo.kind == OpKind::Eq && equal(&qo.val, &req.val) {
                    return true;
                }
                if qo.kind == OpKind::In && !qo.list.is_empty() && qo.list.iter().all(|v| equal(v, &req.val)) {
                    return true;
                }
            }
            OpKind::Gt => {
                let same = |v: &Bson| class(v) == class(&req.val);
                if qo.kind == OpKind::Gt && same(&qo.val) && compare(&qo.val, &req.val).is_ge() {
                    return true;
                }
                if qo.kind == OpKind::Gte && same(&qo.val) && compare(&qo.val, &req.val).is_gt() {
                    return true;
                }
                if qo.kind == OpKind::Eq && same(&qo.val) && compare(&qo.val, &req.val).is_gt() {
                    return true;
                }
                if qo.kind == OpKind::In
                    && !qo.list.is_empty()
                    && qo.list.iter().all(|v| same(v) && compare(v, &req.val).is_gt())
                {
                    return true;
                }
            }
            OpKind::Exists => {
                if req.set {
                    if qo.kind == OpKind::Exists && qo.set {
                        return true;
                    }
                    if qo.kind == OpKind::Eq && !is_null(Some(&qo.val)) {
                        return true;
                    }
                    if matches!(qo.kind, OpKind::Gt | OpKind::Gte | OpKind::Lt | OpKind::Lte) && !is_null(Some(&qo.val)) {
                        return true;
                    }
                    if qo.kind == OpKind::In && !qo.list.is_empty() && qo.list.iter().all(|v| !is_null(Some(v))) {
                        return true;
                    }
                }
            }
            OpKind::Ne
                if qo.kind == OpKind::Ne && equal(&qo.val, &req.val) => {
                    return true;
                }
            _ => {}
        }
    }
    false
}

fn eval_index_plan(def: &Arc<IndexDef>, by: &ByField, extra: bool, sort: &Document) -> (Option<QueryPlan>, i32) {
    let empty: Vec<&Op> = Vec::new();
    if def.bucketed {
        // A 1-field bucketed index helps when its field has a range, or the sort starts with it.
        let f0 = &def.fields[0];
        let ops = by.get(&f0.path).unwrap_or(&empty);
        let (lo, hi, has_range) = range_bounds(&[], ops, f0.desc);
        let (sort_exact, reverse) = match_sort_with_eq(&def.fields, 0, sort);
        if !has_range && !sort_exact {
            return (None, 0);
        }
        let mut score = 15;
        if has_range {
            score += 20;
        }
        if sort_exact {
            score += 25;
        }
        let mut p = QueryPlan::of(PlanKind::Index);
        p.idx = Some(def.clone());
        p.partitions = (0..GLOBAL_BUCKETS).map(|b| vec![b]).collect();
        p.c_lo = lo;
        p.c_hi = hi;
        p.reverse = reverse;
        p.sort_exact = sort_exact;
        p.unordered = sort.is_empty();
        return (Some(p), score);
    }

    // A standard index: field 0 must have $eq or $in (at most 200 values).
    let f0 = &def.fields[0];
    let ops0 = by.get(&f0.path).unwrap_or(&empty);
    let mut partitions: Vec<Vec<u8>> = Vec::new();
    let mut eq_fields = 0usize;
    let mut eq_vals: FxHashMap<&str, &Bson> = FxHashMap::default();
    for o in ops0 {
        if o.kind == OpKind::Eq {
            partitions = vec![eq_prefix(&o.val)];
            eq_fields = 1;
            eq_vals.insert(f0.path.as_str(), &o.val);
            break;
        }
        if o.kind == OpKind::In {
            if o.list.is_empty() {
                return (Some(QueryPlan::of(PlanKind::Empty)), 10000);
            }
            if o.list.len() <= 200 && o.list.iter().all(|v| !matches!(v, Bson::RegularExpression(_))) {
                let mut seen = FxHashSet::default();
                partitions = o.list.iter().map(eq_prefix).filter(|p| seen.insert(p.clone())).collect();
            }
        }
    }
    if partitions.is_empty() {
        return (None, 0);
    }
    let mut score = 30;
    if def.name == "_tid" && !extra && by.len() == 1 && sort.is_empty() {
        score += 65; // prefer _tid for pure {tid: X} counts (server-side COUNT(*))
    }
    if partitions.len() == 1 {
        score += 30;
    } else {
        score += 5.max(25 - partitions.len() as i32 / 4);
    }
    if def.unique && eq_fields == def.fields.len() && partitions.len() == 1 {
        score += 30;
    }

    // Walk clustering fields 1..N for an equality prefix, then an optional range bound.
    let mut c_prefix: Vec<u8> = Vec::new();
    let (mut c_lo, mut c_hi): (Vec<u8>, Vec<u8>) = (Vec::new(), Vec::new());
    let mut has_range = false;
    for f in def.fields.iter().skip(1) {
        let f_ops = by.get(&f.path).unwrap_or(&empty);
        let mut eq_found = false;
        for o in f_ops {
            if o.kind == OpKind::Eq {
                // Numbers carry a 1-byte type tag: with fields after a number, match its equal-value prefix range.
                if class(&o.val) == 3 {
                    let mut p = eq_prefix(&o.val);
                    if f.desc {
                        invert(&mut p, 0);
                    }
                    c_lo = [c_prefix.as_slice(), p.as_slice()].concat();
                    c_hi = successor(&c_lo).unwrap_or_default();
                    has_range = true;
                    break;
                }
                append_field(&mut c_prefix, &IVal::V(o.val.clone()), f.desc);
                eq_fields += 1;
                eq_vals.insert(f.path.as_str(), &o.val);
                score += 50;
                eq_found = true;
                break;
            }
        }
        if has_range {
            break;
        }
        if !eq_found {
            let (lo, hi, rng) = range_bounds(&c_prefix, f_ops, f.desc);
            if rng {
                c_lo = lo;
                c_hi = hi;
                has_range = true;
                score += 35;
            }
            break;
        }
    }
    if !has_range && !c_prefix.is_empty() {
        c_hi = successor(&c_prefix).unwrap_or_default();
        c_lo = c_prefix.clone();
    }

    // Do the index fields after the equality-bound ones give the requested sort?
    let (mut sort_exact, mut reverse) = (false, false);
    if !sort.is_empty() && partitions.len() == 1 {
        (sort_exact, reverse) = match_sort_with_eq(&def.fields, eq_fields, sort);
        if sort_exact {
            score += 30;
        }
    }
    if def.partial.is_some() {
        score += 10;
    }

    // Is every top-level constraint covered by the equality prefix or guaranteed by the partial filter?
    let mut index_only = false;
    if !extra && partitions.len() == 1 && !has_range {
        let mut partial_paths: FxHashMap<&str, &Vec<Op>> = FxHashMap::default();
        if let Some(partial) = &def.partial {
            for pc in conjuncts(partial) {
                if let Node::Path(pn) = pc {
                    partial_paths.insert(pn.path.as_str(), &pn.ops);
                }
            }
        }
        let mut all = true;
        'paths: for (path, ops) in by {
            let eqv = eq_vals.get(path.as_str());
            for qo in ops {
                if let Some(ev) = eqv {
                    if qo.kind == OpKind::Eq && equal(&qo.val, ev) {
                        continue;
                    }
                }
                let covered = partial_paths.get(path.as_str()).is_some_and(|reqs| reqs.iter().any(|req| op_implied(req, &[*qo])));
                if !covered {
                    all = false;
                    break 'paths;
                }
            }
        }
        index_only = all;
    }

    let mut p = QueryPlan::of(PlanKind::Index);
    p.idx = Some(def.clone());
    p.partitions = partitions;
    p.c_lo = c_lo;
    p.c_hi = c_hi;
    p.reverse = reverse;
    p.sort_exact = sort_exact;
    p.unordered = sort.is_empty();
    p.index_only = index_only;
    p.eq_fields = eq_fields;
    (Some(p), score)
}

/// match_sort_with_eq checks whether the sort is given by the index fields after the equality-bound ones.
pub fn match_sort_with_eq(fields: &[IndexField], eq_count: usize, sort: &Document) -> (bool, bool) {
    if sort.is_empty() {
        return (false, false);
    }
    let eq_set: FxHashSet<&str> = fields.iter().take(eq_count).map(|f| f.path.as_str()).collect();
    let need: Vec<(&str, bool)> =
        sort.iter().filter(|(k, _)| !eq_set.contains(k.as_str())).map(|(k, v)| (k.as_str(), is_desc(v))).collect();
    if need.is_empty() {
        return (true, false);
    }
    let rem = &fields[eq_count.min(fields.len())..];
    if need.len() > rem.len() {
        return (false, false);
    }
    let (mut forward, mut backward) = (true, true);
    for (i, (path, desc)) in need.iter().enumerate() {
        if rem[i].path != *path {
            return (false, false);
        }
        if rem[i].desc != *desc {
            forward = false;
        } else {
            backward = false;
        }
    }
    if forward {
        return (true, false);
    }
    if backward {
        return (true, true);
    }
    (false, false)
}

/// range_bounds computes [lo, hi) for a clustering field given its prefix and operators.
fn range_bounds(prefix: &[u8], ops: &[&Op], desc: bool) -> (Vec<u8>, Vec<u8>, bool) {
    if ops.is_empty() {
        if !prefix.is_empty() {
            return (prefix.to_vec(), successor(prefix).unwrap_or_default(), true);
        }
        return (Vec::new(), Vec::new(), false);
    }
    let (mut lo, mut hi) = (Vec::new(), Vec::new());
    if !prefix.is_empty() {
        lo = prefix.to_vec();
        hi = successor(prefix).unwrap_or_default();
    }
    let mut ok = false;
    let mut tighten_lo = |cand: Vec<u8>, lo: &mut Vec<u8>| {
        if cand.is_empty() {
            return;
        }
        if lo.is_empty() || cand > *lo {
            *lo = cand;
        }
        ok = true;
    };
    let mut hi_set = false;
    let mut tighten_hi = |cand: Vec<u8>, hi: &mut Vec<u8>| {
        if cand.is_empty() {
            return;
        }
        if hi.is_empty() || cand < *hi {
            *hi = cand;
        }
        hi_set = true;
    };
    let cat = |a: &[u8], b: &[u8]| -> Vec<u8> { [a, b].concat() };
    for o in ops {
        match o.kind {
            OpKind::Gt | OpKind::Gte | OpKind::Lt | OpKind::Lte => {
                if is_null(Some(&o.val)) {
                    continue;
                }
                let c = class(&o.val);
                let val_bytes = if c == 3 { eq_prefix(&o.val) } else { key_of(&o.val) };
                if desc {
                    // Inverted bytes reverse the order: value > v <=> bytes < invert(v), value >= v <=> bytes <
                    // successor(invert(v)), value < v <=> bytes >= successor(invert(v)), value <= v <=> bytes >= invert(v).
                    let mut inv = val_bytes.clone();
                    invert(&mut inv, 0);
                    let full = cat(prefix, &inv);
                    let c_start = cat(prefix, &[!c]);
                    let c_end = successor(&c_start).unwrap_or_default();
                    tighten_lo(c_start, &mut lo);
                    tighten_hi(c_end, &mut hi);
                    match o.kind {
                        OpKind::Gt => tighten_hi(full, &mut hi),
                        OpKind::Gte => tighten_hi(successor(&full).unwrap_or_default(), &mut hi),
                        OpKind::Lt => tighten_lo(successor(&full).unwrap_or_default(), &mut lo),
                        _ => tighten_lo(full, &mut lo),
                    }
                } else {
                    let full = cat(prefix, &val_bytes);
                    tighten_lo(cat(prefix, &[c]), &mut lo);
                    tighten_hi(cat(prefix, &[c + 1]), &mut hi);
                    match o.kind {
                        OpKind::Gt => tighten_lo(successor(&full).unwrap_or_default(), &mut lo),
                        OpKind::Gte => tighten_lo(full, &mut lo),
                        OpKind::Lt => tighten_hi(full, &mut hi),
                        _ => tighten_hi(successor(&full).unwrap_or_default(), &mut hi),
                    }
                }
            }
            OpKind::Regex => {
                // An anchored prefix regex without case-insensitivity (^abc) bounds strings.
                if let Bson::RegularExpression(r) = &o.val {
                    if !r.options.contains('i') && !desc {
                        if let Some(pfx) = regex_literal_prefix(&r.pattern) {
                            let full = cat(prefix, &text_prefix(&pfx));
                            let end = successor(&full).unwrap_or_default();
                            tighten_lo(full, &mut lo);
                            tighten_hi(end, &mut hi);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    let ok = ok || hi_set;
    if !ok && !prefix.is_empty() {
        return (prefix.to_vec(), successor(prefix).unwrap_or_default(), true);
    }
    (lo, hi, ok)
}

/// regex_literal_prefix is the literal text an anchored pattern (^abc…) starts with, if any.
fn regex_literal_prefix(pattern: &str) -> Option<String> {
    let rest = pattern.strip_prefix('^')?.as_bytes();
    const META: &[u8] = b".*+?()[]{}|^$";
    let mut b: Vec<u8> = Vec::new();
    let mut i = 0;
    while i < rest.len() {
        let ch = rest[i];
        if ch == b'\\' && i + 1 < rest.len() {
            let next = rest[i + 1];
            if META.contains(&next) || next == b'\\' {
                b.push(next);
                i += 2;
                continue;
            }
            break;
        }
        if META.contains(&ch) {
            break;
        }
        b.push(ch);
        i += 1;
    }
    // A later '|' makes the prefix unsafe. (The Go docdb looked from the prefix's length on, which this keeps.)
    let tail = rest.get(b.len()..).unwrap_or(&[]);
    if tail.contains(&b'|') {
        return None;
    }
    let s = String::from_utf8(b).ok()?;
    (!s.is_empty()).then_some(s)
}

