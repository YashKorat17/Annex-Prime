//! docidx: the indexes the document store (docdb.rs) reads by name. Each names its fields in order (true for a
//! descending one) and the documents it holds (its partial filter); a document's entries in it are order-preserving
//! byte keys of those fields' values, which callers build their ranges with (p: the first field's value, c: the rest).
//! MongoDB keeps the real indexes (general/indexes.rs builds them, these included); docdb turns a range of keys into a
//! MongoDB query and checks each document it reads against the range, so a read returns exactly the entries asked for.

use bson::{doc, Bson, Document};

use crate::docdb::{encode_datetime_key, encode_null_key, encode_str_key, invert_bytes};

pub type UEntry = (String, Vec<u8>);

/// GLOBAL_BUCKETS: an index across companies spreads its entries over this many buckets of the record's key, so a
/// read of the oldest or the due takes the first ones of each bucket.
pub const GLOBAL_BUCKETS: u32 = 8;

#[inline]
pub fn fnv1a_bucket(id_key: &[u8]) -> u8 {
    let mut h: u32 = 2166136261;
    for &b in id_key {
        h ^= b as u32;
        h = h.wrapping_mul(16777619);
    }
    (h % GLOBAL_BUCKETS) as u8
}

#[inline]
pub fn encode_number_key(i: Option<i64>, f_opt: Option<f64>, tag: u8) -> Vec<u8> {
    let (f, delta) = match i {
        Some(iv) => {
            let fv = iv as f64;
            let d = if fv >= 9.223_372_036_854_776e18 {
                (iv as u64).wrapping_sub(1u64 << 63) as i64
            } else {
                iv.wrapping_sub(fv as i64)
            };
            (fv, d)
        }
        None => (f_opt.unwrap_or(0.0), 0i64),
    };
    let f = if f == 0.0 { 0.0 } else { f };
    let mut bits = f.to_bits();
    if f.is_nan() {
        bits = 0;
    } else if bits >> 63 == 0 {
        bits ^= 1u64 << 63;
    } else {
        bits = !bits;
    }
    let mut out = Vec::with_capacity(18);
    out.push(3);
    out.extend_from_slice(&bits.to_be_bytes());
    out.extend_from_slice(&((delta as u64) ^ (1u64 << 63)).to_be_bytes());
    out.push(tag);
    out
}

pub fn encode_bson_val(val: Option<&Bson>, eq_only: bool) -> Vec<u8> {
    match val {
        Some(Bson::String(s)) => encode_str_key(s),
        Some(Bson::Boolean(v)) => vec![9, u8::from(*v)],
        Some(Bson::DateTime(dt)) => encode_datetime_key(*dt),
        Some(Bson::Int32(n)) => {
            let mut v = encode_number_key(Some(*n as i64), None, 1);
            if eq_only { v.truncate(17); }
            v
        }
        Some(Bson::Int64(n)) => {
            let mut v = encode_number_key(Some(*n), None, 2);
            if eq_only { v.truncate(17); }
            v
        }
        Some(Bson::Double(n)) => {
            let mut v = encode_number_key(None, Some(*n), 3);
            if eq_only { v.truncate(17); }
            v
        }
        Some(Bson::ObjectId(oid)) => {
            let mut v = Vec::with_capacity(13);
            v.push(8);
            v.extend_from_slice(&oid.bytes());
            v
        }
        Some(Bson::Binary(bin)) => {
            let mut v = Vec::with_capacity(6 + bin.bytes.len());
            v.push(7);
            v.extend_from_slice(&(bin.bytes.len() as u32).to_be_bytes());
            v.push(bin.subtype.into());
            v.extend_from_slice(&bin.bytes);
            v
        }
        _ => encode_null_key(),
    }
}

#[inline]
pub fn is_empty_array(val: Option<&Bson>) -> bool {
    matches!(val, Some(Bson::Array(a)) if a.is_empty())
}

fn encode_field_val(val: Option<&Bson>, desc: bool) -> Vec<u8> {
    let b = if is_empty_array(val) { vec![2, 0x08] } else { encode_bson_val(val, false) };
    if desc { invert_bytes(&b) } else { b }
}

fn eq_prefix_val(val: Option<&Bson>) -> Vec<u8> {
    if is_empty_array(val) { vec![2, 0x08] } else { encode_bson_val(val, true) }
}

fn extract_vals<'a>(val: &'a Bson, parts: &[&str], out: &mut Vec<Option<&'a Bson>>) {
    if parts.is_empty() {
        if let Bson::Array(arr) = val {
            if arr.is_empty() {
                out.push(Some(val));
            } else {
                for el in arr {
                    out.push(Some(el));
                }
            }
        } else {
            out.push(Some(val));
        }
        return;
    }
    match val {
        Bson::Document(d) => match d.get(parts[0]) {
            Some(next) => extract_vals(next, &parts[1..], out),
            None => out.push(None),
        },
        Bson::Array(arr) => {
            if let Ok(idx) = parts[0].parse::<usize>() {
                match arr.get(idx) {
                    Some(next) => extract_vals(next, &parts[1..], out),
                    None => out.push(None),
                }
                return;
            }
            if arr.is_empty() {
                out.push(None);
                return;
            }
            let before = out.len();
            for el in arr {
                if el.as_document().is_some() {
                    extract_vals(el, parts, out);
                }
            }
            if out.len() == before {
                out.push(None);
            }
        }
        _ => out.push(None),
    }
}

fn field_vals<'a>(doc: &'a Document, path: &str) -> Vec<Option<&'a Bson>> {
    let parts: Vec<&str> = path.split('.').collect();
    let mut raw = Vec::new();
    match doc.get(parts[0]) {
        Some(v) => extract_vals(v, &parts[1..], &mut raw),
        None => raw.push(None),
    }
    if raw.len() <= 1 {
        return raw;
    }
    let mut seen = Vec::with_capacity(raw.len());
    let mut out = Vec::with_capacity(raw.len());
    for v in raw {
        let k = eq_prefix_val(v);
        if !seen.contains(&k) {
            seen.push(k);
            out.push(v);
        }
    }
    out
}

#[derive(Clone, Copy)]
enum Partial {
    None,
    Filled(&'static str),
    FilledNoDelete(&'static str),
    Live,
    BoolTrue(&'static str),
    EqStr(&'static str, &'static str),
    Exists(&'static str),
    CompanyEmailUnique,
    RootTrue,
    FilledAt(&'static str),
}

fn matches_partial(p: Partial, doc: &Document) -> bool {
    let str_filled = |f: &str| doc.get_str(f).is_ok_and(|s| !s.is_empty());
    let is_true = |f: &str| doc.get_bool(f).unwrap_or(false);
    // A flag may sit inside a part of the document (set.pc_on is the pc_on of set), so it is read along its path:
    // reading the dotted name as one field found no company, and the hourly product auto-remove never ran.
    let path_true = |f: &str| field_vals(doc, f).into_iter().flatten().any(|v| matches!(v, Bson::Boolean(true)));
    let has_elem_filled = |path: &str| {
        let vals = field_vals(doc, path);
        vals.into_iter().flatten().any(|v| v.as_str().is_some_and(|s| !s.is_empty()))
    };
    match p {
        Partial::None => true,
        Partial::Filled(f) => str_filled(f),
        Partial::FilledNoDelete(f) => str_filled(f) && matches!(doc.get("is_delete"), None | Some(Bson::Null)),
        Partial::Live => !is_true("is_delete") && !is_true("is_settle"),
        Partial::BoolTrue(f) => path_true(f),
        Partial::EqStr(f, want) => doc.get_str(f).ok() == Some(want),
        Partial::Exists(f) => doc.contains_key(f),
        Partial::CompanyEmailUnique => str_filled("email") && matches!(doc.get("own"), None | Some(Bson::Null)),
        Partial::RootTrue => is_true("root"),
        Partial::FilledAt(path) => has_elem_filled(path),
    }
}

#[derive(Clone, Copy)]
pub struct IdxSpec {
    pub name: &'static str,
    pub fields: &'static [(&'static str, bool)],
    pub unique: bool,
    partial: Partial,
    bucketed: bool,
}

impl IdxSpec {
    /// bucketed reports an index across companies, whose p is the record's bucket and c its first field's value.
    pub fn bucketed(&self) -> bool {
        self.bucketed
    }

    /// holds reports whether the index holds this document (its partial filter).
    pub fn holds(&self, doc: &Document) -> bool {
        matches_partial(self.partial, doc)
    }

    /// filter is a MongoDB query that every document the index holds matches (it may match a few more, which holds
    /// leaves out), so a read through the index never scans documents the index cannot hold.
    pub fn filter(&self) -> Document {
        match self.partial {
            Partial::None => Document::new(),
            Partial::Filled(f) | Partial::FilledAt(f) => doc! {f: {"$gt": ""}},
            Partial::FilledNoDelete(f) => doc! {f: {"$gt": ""}, "is_delete": Bson::Null},
            Partial::Live => doc! {"is_delete": {"$ne": true}, "is_settle": {"$ne": true}},
            Partial::BoolTrue(f) => doc! {f: true},
            Partial::EqStr(f, want) => doc! {f: want},
            Partial::Exists(f) => doc! {f: {"$exists": true}},
            Partial::CompanyEmailUnique => doc! {"email": {"$gt": ""}, "own": Bson::Null},
            Partial::RootTrue => doc! {"root": true},
        }
    }

    /// partial_filter is the index's partialFilterExpression for MongoDB (empty for an index of every document), or
    /// None when MongoDB cannot keep it: "not deleted" needs $ne, which partial indexes refuse; the index with the same
    /// keys and no filter serves those reads.
    pub fn partial_filter(&self) -> Option<Document> {
        match self.partial {
            Partial::Live => None,
            _ => Some(self.filter()),
        }
    }
}

const fn s(name: &'static str, fields: &'static [(&'static str, bool)]) -> IdxSpec {
    IdxSpec { name, fields, unique: false, partial: Partial::None, bucketed: false }
}
const fn sb(name: &'static str, fields: &'static [(&'static str, bool)]) -> IdxSpec {
    IdxSpec { name, fields, unique: false, partial: Partial::None, bucketed: true }
}
const fn sp(name: &'static str, fields: &'static [(&'static str, bool)], partial: Partial) -> IdxSpec {
    IdxSpec { name, fields, unique: false, partial, bucketed: false }
}
const fn spb(name: &'static str, fields: &'static [(&'static str, bool)], partial: Partial) -> IdxSpec {
    IdxSpec { name, fields, unique: false, partial, bucketed: true }
}
const fn su(name: &'static str, fields: &'static [(&'static str, bool)]) -> IdxSpec {
    IdxSpec { name, fields, unique: true, partial: Partial::None, bucketed: false }
}
const fn sup(name: &'static str, fields: &'static [(&'static str, bool)], partial: Partial) -> IdxSpec {
    IdxSpec { name, fields, unique: true, partial, bucketed: false }
}

pub static MELTING_IDX: &[IdxSpec] = &[
    su("tid_1_code_1", &[("tid", false), ("code", false)]),
    s("tid_1_c_1_date_-1", &[("tid", false), ("c", false), ("date", true)]),
    s("tid_1_c_1_u_at_-1", &[("tid", false), ("c", false), ("u_at", true)]),
    s("tid_1_c_1_status_1_date_-1", &[("tid", false), ("c", false), ("status", false), ("date", true)]),
    s("tid_1_c_at_-1__id_1", &[("tid", false), ("c_at", true), ("_id", false)]),
    s("tid_1_u_at_1", &[("tid", false), ("u_at", false)]),
];

static STORAGE_ITEMS_IDX: &[IdxSpec] = &[
    s("tid_1_parent_1_type_-1_name_1", &[("tid", false), ("parent", false), ("type", true), ("name", false)]),
    s("tid_1_parent_1_name_1", &[("tid", false), ("parent", false), ("name", false)]),
    s("tid_1_type_1", &[("tid", false), ("type", false)]),
    s("tid_1_u_at_-1", &[("tid", false), ("u_at", true)]),
    sup("share_tok_1", &[("share_tok", false)], Partial::Filled("share_tok")),
];

static STORAGE_UPLOADS_IDX: &[IdxSpec] = &[
    s("tid_1", &[("tid", false)]),
    sb("at_1", &[("at", false)]),
];

static REMINDERS_IDX: &[IdxSpec] = &[
    s("tid_1_due_1__id_1", &[("tid", false), ("due", false), ("_id", false)]),
    spb("due_1", &[("due", false)], Partial::BoolTrue("mail")),
    sup("tid_1_src_k_1_src_id_1", &[("tid", false), ("src_k", false), ("src_id", false)], Partial::Filled("src_k")),
];

static PLANNERS_IDX: &[IdxSpec] = &[
    s("tid_1_u_at_-1", &[("tid", false), ("u_at", true)]),
    sp("ms.due_1", &[("ms.due", false)], Partial::FilledAt("ms.due")),
];

static AUDIT_IDX: &[IdxSpec] = &[
    s("tid_1_at_-1__id_-1", &[("tid", false), ("at", true), ("_id", true)]),
    s("tid_1_rec_id_1_at_-1__id_-1", &[("tid", false), ("rec_id", false), ("at", true), ("_id", true)]),
    s("tid_1_entity_1_at_-1__id_-1", &[("tid", false), ("entity", false), ("at", true), ("_id", true)]),
    s("tid_1_act_id_1_at_-1__id_-1", &[("tid", false), ("act_id", false), ("at", true), ("_id", true)]),
    s("tid_1_action_1_at_-1__id_-1", &[("tid", false), ("action", false), ("at", true), ("_id", true)]),
    sb("at_-1", &[("at", true)]),
];

static NOTICES_IDX: &[IdxSpec] = &[
    s("tid_1_at_-1__id_1", &[("tid", false), ("at", true), ("_id", false)]),
    s("tid_1_arch_1_at_-1__id_1", &[("tid", false), ("arch", false), ("at", true), ("_id", false)]),
];

static WORKS_IDX: &[IdxSpec] = &[
    su("tid_1_code_1", &[("tid", false), ("code", false)]),
    s("tid_1_c_at_-1__id_1", &[("tid", false), ("c_at", true), ("_id", false)]),
    s("tid_1_u_at_1", &[("tid", false), ("u_at", false)]),
    sp("live_1", &[("tid", false), ("c_at", true), ("_id", false)], Partial::Live),
    s("tid_1_cus_id_1", &[("tid", false), ("cus_id", false)]),
    sp("tid_1_stl_id_1", &[("tid", false), ("stl_id", false)], Partial::Filled("stl_id")),
    sp("tid_1_prc_id_1", &[("tid", false), ("prc_id", false)], Partial::Filled("prc_id")),
    sp("tid_1_aff_id_1", &[("tid", false), ("aff_id", false)], Partial::Filled("aff_id")),
    sp("tid_1_aff_src_1", &[("tid", false), ("aff_src", false)], Partial::Filled("aff_src")),
    sp("tid_1_prc_cus_1", &[("tid", false), ("prc_cus", false)], Partial::Filled("prc_cus")),
    sp("open_1", &[("open", false)], Partial::BoolTrue("open")),
    sp("tid_1_open_1", &[("tid", false), ("open", false)], Partial::BoolTrue("open")),
    sp("tid_1_dn_d_-1", &[("tid", false), ("dn_d", true)], Partial::Filled("dn_d")),
];

static EMPLOYEES_IDX: &[IdxSpec] = &[
    su("tid_1_code_1", &[("tid", false), ("code", false)]),
    s("tid_1_c_at_-1__id_1", &[("tid", false), ("c_at", true), ("_id", false)]),
    s("tid_1_u_at_1", &[("tid", false), ("u_at", false)]),
    sp("live_1", &[("tid", false), ("c_at", true), ("_id", false)], Partial::Live),
    sp("tid_1_cus_id_1", &[("tid", false), ("cus_id", false)], Partial::Filled("cus_id")),
    s("tid_1_name_1", &[("tid", false), ("name", false)]),
    sp("tid_1_e_type_1", &[("tid", false), ("e_type", false)], Partial::EqStr("e_type", "self")),
];

static COMMODITIES_IDX: &[IdxSpec] = &[
    su("tid_1_code_1", &[("tid", false), ("code", false)]),
    s("tid_1_c_at_-1__id_1", &[("tid", false), ("c_at", true), ("_id", false)]),
    s("tid_1_u_at_1", &[("tid", false), ("u_at", false)]),
    sp("live_1", &[("tid", false), ("c_at", true), ("_id", false)], Partial::Live),
    sp("tid_1_cus_id_1", &[("tid", false), ("cus_id", false)], Partial::Filled("cus_id")),
    sp("tid_1_pay_id_1", &[("tid", false), ("pay_id", false)], Partial::Filled("pay_id")),
    s("tid_1_c_1_date_1", &[("tid", false), ("c", false), ("date", false)]),
];

static EXPENSES_IDX: &[IdxSpec] = &[
    su("tid_1_code_1", &[("tid", false), ("code", false)]),
    s("tid_1_c_at_-1__id_1", &[("tid", false), ("c_at", true), ("_id", false)]),
    s("tid_1_u_at_1", &[("tid", false), ("u_at", false)]),
    sp("live_1", &[("tid", false), ("c_at", true), ("_id", false)], Partial::Live),
    sp("tid_1_cus_id_1", &[("tid", false), ("cus_id", false)], Partial::Filled("cus_id")),
];

static CUSTOMERS_IDX: &[IdxSpec] = &[
    su("tid_1_code_1", &[("tid", false), ("code", false)]),
    s("tid_1_c_at_-1__id_1", &[("tid", false), ("c_at", true), ("_id", false)]),
    s("tid_1_u_at_1", &[("tid", false), ("u_at", false)]),
    sp("live_1", &[("tid", false), ("c_at", true), ("_id", false)], Partial::Live),
    sp("tid_1_cus_id_1", &[("tid", false), ("cus_id", false)], Partial::Filled("cus_id")),
    s("tid_1_name_1", &[("tid", false), ("name", false)]),
    sp("gstin_1", &[("gstin", false)], Partial::Filled("gstin")),
    sp("uname_1", &[("uname", false)], Partial::Filled("uname")),
    sp("tid_1_gstin_1", &[("tid", false), ("gstin", false)], Partial::Filled("gstin")),
    s("tid_1_phones_1", &[("tid", false), ("phones", false)]),
    sp("phk_1", &[("phk", false)], Partial::Exists("phk")),
];

static PRODUCTS_IDX: &[IdxSpec] = &[
    su("tid_1_code_1", &[("tid", false), ("code", false)]),
    s("tid_1_c_at_-1__id_1", &[("tid", false), ("c_at", true), ("_id", false)]),
    s("tid_1_u_at_1", &[("tid", false), ("u_at", false)]),
    sp("live_1", &[("tid", false), ("c_at", true), ("_id", false)], Partial::Live),
    sp("tid_1_cus_id_1", &[("tid", false), ("cus_id", false)], Partial::Filled("cus_id")),
    s("tid_1_name_1", &[("tid", false), ("name", false)]),
    sup("tid_1_qr_1", &[("tid", false), ("qr", false)], Partial::FilledNoDelete("qr")),
    s("tid_1_qr_1_is_delete_1", &[("tid", false), ("qr", false), ("is_delete", false)]),
    sp("phk_1", &[("phk", false)], Partial::Exists("phk")),
    s("tid_1_c_1_grp_1_name_1", &[("tid", false), ("c", false), ("grp", false), ("name", false)]),
    sp("tid_1_cat_live", &[("tid", false), ("cat", false)], Partial::FilledNoDelete("cat")),
    s("tid_1_imgs_1", &[("tid", false), ("imgs", false)]),
    s("tid_1_min_wt_1", &[("tid", false), ("min_wt", false)]),
    s("tid_1_st_grp.min_wt_1", &[("tid", false), ("st_grp.min_wt", false)]),
    sp("tid_1_prc.cus_id_1", &[("tid", false), ("prc.cus_id", false)], Partial::FilledAt("prc.cus_id")),
    sp("tid_1_prc.emp_id_1", &[("tid", false), ("prc.emp_id", false)], Partial::FilledAt("prc.emp_id")),
    sp("tid_1_prc.emp_ids_1", &[("tid", false), ("prc.emp_ids", false)], Partial::FilledAt("prc.emp_ids")),
];

static COMPANIES_IDX: &[IdxSpec] = &[
    su("slug_1", &[("slug", false)]),
    sup("uname_1", &[("uname", false)], Partial::Filled("uname")),
    sup("email_1", &[("email", false)], Partial::CompanyEmailUnique),
    sup("gstin_1", &[("gstin", false)], Partial::Filled("gstin")),
    s("email_1_own_1", &[("email", false), ("own", false)]),
    sp("set.rc_on_1", &[("set.rc_on", false)], Partial::BoolTrue("set.rc_on")),
    // The hourly product auto-remove (productclear.rs) reads only the companies that turned it on.
    sp("set.pc_on_1", &[("set.pc_on", false)], Partial::BoolTrue("set.pc_on")),
    s("state_1_c_at_-1", &[("state", false), ("c_at", true)]),
    sp("logo_img_1", &[("logo_img", false)], Partial::Filled("logo_img")),
    spb("del_at_1", &[("del_at", false)], Partial::Exists("del_at")),
];

static ORDERS_IDX: &[IdxSpec] = &[
    su("tid_1_code_1", &[("tid", false), ("code", false)]),
    s("tid_1_c_at_-1__id_1", &[("tid", false), ("c_at", true), ("_id", false)]),
    s("tid_1_u_at_1", &[("tid", false), ("u_at", false)]),
    sp("live_1", &[("tid", false), ("c_at", true), ("_id", false)], Partial::Live),
    s("tid_1_cus_id_1", &[("tid", false), ("cus_id", false)]),
    s("tid_1_lines.pro_id_1", &[("tid", false), ("lines.pro_id", false)]),
    sp("tid_1_conv_id_1", &[("tid", false), ("conv_id", false)], Partial::Filled("conv_id")),
    sp("aes_to_1_aes_at_-1__id_1", &[("aes_to", false), ("aes_at", true), ("_id", false)], Partial::Filled("aes_to")),
    sp("aes_accept.sign_1", &[("aes_accept.sign", false)], Partial::Filled("aes_accept.sign")),
    spb("due_1", &[("due", false)], Partial::Filled("due")),
];

static USERS_IDX: &[IdxSpec] = &[
    su("tid_1_email_1", &[("tid", false), ("email", false)]),
    sup("email_1", &[("email", false)], Partial::Filled("email")),
    sup("uname_1", &[("uname", false)], Partial::Filled("uname")),
    sup("root_1", &[("root", false)], Partial::RootTrue),
    s("firms_1", &[("firms", false)]),
    sb("del_at_1", &[("del_at", false)]),
    sp("tid_1_role_id_1", &[("tid", false), ("role_id", false)], Partial::Filled("role_id")),
];

static RACKS_IDX: &[IdxSpec] = &[
    su("tid_1_code_1", &[("tid", false), ("code", false)]),
    s("tid_1_c_at_-1__id_1", &[("tid", false), ("c_at", true), ("_id", false)]),
    s("tid_1_u_at_1", &[("tid", false), ("u_at", false)]),
    sp("live_1", &[("tid", false), ("c_at", true), ("_id", false)], Partial::Live),
    sp("tid_1_cus_id_1", &[("tid", false), ("cus_id", false)], Partial::Filled("cus_id")),
    s("tid_1_name_1", &[("tid", false), ("name", false)]),
    sup("tid_1_qr_1", &[("tid", false), ("qr", false)], Partial::FilledNoDelete("qr")),
    s("tid_1_qr_1_is_delete_1", &[("tid", false), ("qr", false), ("is_delete", false)]),
    s("tid_1_r_items.pro_id_1", &[("tid", false), ("r_items.pro_id", false)]),
    s("tid_1_min_wt_1", &[("tid", false), ("min_wt", false)]),
];

static PRODUCT_LABELS_IDX: &[IdxSpec] = &[
    su("tid_1_tag_1", &[("tid", false), ("tag", false)]),
    s("tid_1_pro_id_1_c_at_-1", &[("tid", false), ("pro_id", false), ("c_at", true)]),
    s("tid_1_pro_id_1_rng_id_1_c_at_-1", &[("tid", false), ("pro_id", false), ("rng_id", false), ("c_at", true)]),
    s("tid_1_pro_id_1_net_1", &[("tid", false), ("pro_id", false), ("net", false)]),
    s("tid_1_bat_id_1_c_at_1", &[("tid", false), ("bat_id", false), ("c_at", false)]),
];

static LABEL_BATCHES_IDX: &[IdxSpec] = &[
    s("tid_1_pro_id_1_c_at_-1", &[("tid", false), ("pro_id", false), ("c_at", true)]),
    s("tid_1_pro_id_1_touch_1_c_at_-1", &[("tid", false), ("pro_id", false), ("touch", false), ("c_at", true)]),
];

static PRODUCT_LABEL_COUNTS_IDX: &[IdxSpec] = &[
    s("tid_1_pro_id_1", &[("tid", false), ("pro_id", false)]),
];

static TICKETS_IDX: &[IdxSpec] = &[
    su("trk_1", &[("trk", false)]),
    s("tid_1_c_at_-1", &[("tid", false), ("c_at", true)]),
];

static PROBLEMS_IDX: &[IdxSpec] = &[
    s("tid_1_c_at_-1", &[("tid", false), ("c_at", true)]),
    s("tid_1_uid_1_c_at_-1", &[("tid", false), ("uid", false), ("c_at", true)]),
    sb("status_1_c_at_-1", &[("status", false), ("c_at", true)]),
    sb("c_at_-1", &[("c_at", true)]),
];

static PRINTING_DEVICES_IDX: &[IdxSpec] = &[
    sup("tok_h_1", &[("tok_h", false)], Partial::Filled("tok_h")),
    sup("tid_1_cid_1", &[("tid", false), ("cid", false)], Partial::Filled("cid")),
    s("uid_1", &[("uid", false)]),
    s("tid_1_name_1", &[("tid", false), ("name", false)]),
    sp("tid_1_is_def_1", &[("tid", false), ("is_def", false)], Partial::BoolTrue("is_def")),
    s("tid_1_seen_-1", &[("tid", false), ("seen", true)]),
];

static PRINTING_JOBS_IDX: &[IdxSpec] = &[
    s("tid_1_dev_1_status_1_c_at_1", &[("tid", false), ("dev", false), ("status", false), ("c_at", false)]),
    s("tid_1_c_at_-1", &[("tid", false), ("c_at", true)]),
    sb("c_at_1", &[("c_at", false)]),
];

static PRINTING_LAYOUTS_IDX: &[IdxSpec] = &[
    s("tid_1_u_at_-1", &[("tid", false), ("u_at", true)]),
];

static PRINTING_FILES_IDX: &[IdxSpec] = &[
    sb("c_at_1", &[("c_at", false)]),
];

static MPINS_IDX: &[IdxSpec] = &[
    s("tid_1_uid_1_ref_1", &[("tid", false), ("uid", false), ("ref", false)]),
    s("dev_1", &[("dev", false)]),
    s("uid_1_c_at_1", &[("uid", false), ("c_at", false)]),
    s("ref_1_uid_1", &[("ref", false), ("uid", false)]),
];

static INVOICES_IDX: &[IdxSpec] = &[
    su("tid_1_code_1", &[("tid", false), ("code", false)]),
    s("tid_1_c_at_-1__id_1", &[("tid", false), ("c_at", true), ("_id", false)]),
    s("tid_1_u_at_1", &[("tid", false), ("u_at", false)]),
    sp("live_1", &[("tid", false), ("c_at", true), ("_id", false)], Partial::Live),
    s("tid_1_cus_id_1", &[("tid", false), ("cus_id", false)]),
    s("tid_1_lines.pro_id_1_date_1", &[("tid", false), ("lines.pro_id", false), ("date", false)]),
    sp("tid_1_stl_id_1", &[("tid", false), ("stl_id", false)], Partial::Filled("stl_id")),
    sp("aes_to_1_aes_at_-1__id_1", &[("aes_to", false), ("aes_at", true), ("_id", false)], Partial::Filled("aes_to")),
    sp("aes_accept.sign_1", &[("aes_accept.sign", false)], Partial::Filled("aes_accept.sign")),
    s("tid_1_date_1", &[("tid", false), ("date", false)]),
    sp("tid_1_aff_id_1", &[("tid", false), ("aff_id", false)], Partial::Filled("aff_id")),
];

static ESTIMATES_IDX: &[IdxSpec] = &[
    su("tid_1_code_1", &[("tid", false), ("code", false)]),
    s("tid_1_c_at_-1__id_1", &[("tid", false), ("c_at", true), ("_id", false)]),
    s("tid_1_u_at_1", &[("tid", false), ("u_at", false)]),
    sp("live_1", &[("tid", false), ("c_at", true), ("_id", false)], Partial::Live),
    s("tid_1_cus_id_1", &[("tid", false), ("cus_id", false)]),
    s("tid_1_lines.pro_id_1", &[("tid", false), ("lines.pro_id", false)]),
    sp("tid_1_conv_id_1", &[("tid", false), ("conv_id", false)], Partial::Filled("conv_id")),
];

static PAYMENTS_IDX: &[IdxSpec] = &[
    su("tid_1_code_1", &[("tid", false), ("code", false)]),
    s("tid_1_c_at_-1__id_1", &[("tid", false), ("c_at", true), ("_id", false)]),
    s("tid_1_u_at_1", &[("tid", false), ("u_at", false)]),
    sp("live_1", &[("tid", false), ("c_at", true), ("_id", false)], Partial::Live),
    s("tid_1_cus_id_1", &[("tid", false), ("cus_id", false)]),
    sp("tid_1_stl_id_1", &[("tid", false), ("stl_id", false)], Partial::Filled("stl_id")),
    sp("aes_to_1_aes_at_-1__id_1", &[("aes_to", false), ("aes_at", true), ("_id", false)], Partial::Filled("aes_to")),
    sp("aes_accept.sign_1", &[("aes_accept.sign", false)], Partial::Filled("aes_accept.sign")),
];

static RETAIL_IDX: &[IdxSpec] = &[
    su("tid_1_code_1", &[("tid", false), ("code", false)]),
    s("tid_1_c_at_-1__id_1", &[("tid", false), ("c_at", true), ("_id", false)]),
    s("tid_1_u_at_1", &[("tid", false), ("u_at", false)]),
    sp("live_1", &[("tid", false), ("c_at", true), ("_id", false)], Partial::Live),
    sp("tid_1_cus_id_1", &[("tid", false), ("cus_id", false)], Partial::Filled("cus_id")),
    s("tid_1_lines.pro_id_1_date_1", &[("tid", false), ("lines.pro_id", false), ("date", false)]),
    s("tid_1_date_1", &[("tid", false), ("date", false)]),
    sp("tid_1_aff_id_1", &[("tid", false), ("aff_id", false)], Partial::Filled("aff_id")),
];

static SIGNINS_IDX: &[IdxSpec] = &[
    s("lk_1_at_-1", &[("lk", false), ("at", true)]),
    s("at_1", &[("at", false)]),
];

static IMAGES_IDX: &[IdxSpec] = &[
    s("tid_1_use_1_c_at_-1", &[("tid", false), ("use", false), ("c_at", true)]),
];

pub fn specs_for(col: &str) -> &'static [IdxSpec] {
    match col {
        "melting" => MELTING_IDX,
        "storage_items" => STORAGE_ITEMS_IDX,
        "storage_uploads" => STORAGE_UPLOADS_IDX,
        "reminders" => REMINDERS_IDX,
        "planners" => PLANNERS_IDX,
        "audit" => AUDIT_IDX,
        "notices" => NOTICES_IDX,
        "works" => WORKS_IDX,
        "employees" => EMPLOYEES_IDX,
        "commodities" => COMMODITIES_IDX,
        "expenses" => EXPENSES_IDX,
        "customers" => CUSTOMERS_IDX,
        "products" => PRODUCTS_IDX,
        "companies" => COMPANIES_IDX,
        "orders" => ORDERS_IDX,
        "users" => USERS_IDX,
        "racks" => RACKS_IDX,
        "product_labels" => PRODUCT_LABELS_IDX,
        "label_batches" => LABEL_BATCHES_IDX,
        "product_label_counts" => PRODUCT_LABEL_COUNTS_IDX,
        "tickets" => TICKETS_IDX,
        "problems" => PROBLEMS_IDX,
        "printing_devices" => PRINTING_DEVICES_IDX,
        "printing_jobs" => PRINTING_JOBS_IDX,
        "printing_layouts" => PRINTING_LAYOUTS_IDX,
        "printing_files" => PRINTING_FILES_IDX,
        "mpins" => MPINS_IDX,
        "invoices" => INVOICES_IDX,
        "estimates" => ESTIMATES_IDX,
        "payments" => PAYMENTS_IDX,
        "retail" => RETAIL_IDX,
        "signins" => SIGNINS_IDX,
        "images" => IMAGES_IDX,
        _ => &[],
    }
}

/// all_specs lists every collection that has indexes here, with them.
pub fn all_specs() -> impl Iterator<Item = (&'static str, &'static [IdxSpec])> {
    [
        "melting", "storage_items", "storage_uploads", "reminders", "planners", "audit", "notices", "works", "employees",
        "commodities", "expenses", "customers", "products", "companies", "orders", "users", "racks", "product_labels",
        "label_batches", "product_label_counts", "tickets", "problems", "printing_devices", "printing_jobs",
        "printing_layouts", "printing_files", "mpins", "invoices", "estimates", "payments", "retail", "signins", "images",
    ]
    .into_iter()
    .map(|col| (col, specs_for(col)))
}

/// combos are the documents' value combinations for an index's fields: one per element of each array field, at most
/// 4096 (MongoDB itself refuses an index entry set larger than that).
fn combos<'a>(fvals: &[Vec<Option<&'a Bson>>]) -> Vec<Vec<Option<&'a Bson>>> {
    fn walk<'a>(fvals: &[Vec<Option<&'a Bson>>], depth: usize, cur: &mut Vec<Option<&'a Bson>>, out: &mut Vec<Vec<Option<&'a Bson>>>) {
        if out.len() >= 4096 {
            return;
        }
        if depth == fvals.len() {
            out.push(cur.clone());
            return;
        }
        for &v in &fvals[depth] {
            cur.push(v);
            walk(fvals, depth + 1, cur, out);
            cur.pop();
        }
    }
    let mut out = Vec::new();
    walk(fvals, 0, &mut Vec::with_capacity(fvals.len()), &mut out);
    out
}

/// entries_of are a document's entries in an index of these fields, each (p, c) once: p the first field's value
/// (in a bucketed index the record's bucket), c the other fields' values in order, a descending field's inverted.
pub fn entries_of<S: AsRef<str>>(fields: &[(S, bool)], bucketed: bool, doc: &Document, id_key: &[u8]) -> Vec<(Vec<u8>, Vec<u8>)> {
    if fields.is_empty() {
        return Vec::new();
    }
    let fvals: Vec<Vec<Option<&Bson>>> = fields.iter().map(|(f, _)| field_vals(doc, f.as_ref())).collect();
    let mut out: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    for combo in combos(&fvals) {
        let pair = if bucketed {
            (vec![fnv1a_bucket(id_key)], encode_field_val(combo[0], fields[0].1))
        } else {
            let mut c = Vec::new();
            for j in 1..combo.len() {
                c.extend_from_slice(&encode_field_val(combo[j], fields[j].1));
            }
            (eq_prefix_val(combo[0]), c)
        };
        if !out.contains(&pair) {
            out.push(pair);
        }
    }
    out
}

/// spec_entries are a document's entries in one of these indexes: none when its partial filter leaves it out.
pub fn spec_entries(spec: &IdxSpec, doc: &Document, id_key: &[u8]) -> Vec<(Vec<u8>, Vec<u8>)> {
    if !spec.holds(doc) {
        return Vec::new();
    }
    entries_of(spec.fields, spec.bucketed, doc, id_key)
}

/// unique_keys are a document's keys in the collection's unique indexes (each field's value as an equality key, in
/// order), which find_one_unique matches a looked-up key against.
pub fn unique_keys(col: &str, doc: &Document) -> Vec<UEntry> {
    let mut us = Vec::new();
    for spec in specs_for(col).iter().filter(|s| s.unique && s.holds(doc)) {
        let fvals: Vec<Vec<Option<&Bson>>> = spec.fields.iter().map(|(f, _)| field_vals(doc, f)).collect();
        for combo in combos(&fvals) {
            let mut uk = Vec::new();
            for v in &combo {
                uk.extend_from_slice(&eq_prefix_val(*v));
            }
            us.push((spec.name.to_string(), uk));
        }
    }
    us
}
