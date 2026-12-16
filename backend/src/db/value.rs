//! Values as the document store sees them: MongoDB's order of types and values, so filters, sorts and index keys
//! agree with what the Go docdb (and MongoDB before it) did. A field a document lacks is `None` (missing); a filter's
//! null matches it, as in MongoDB.

use std::cmp::Ordering;

use bson::{Bson, Document};

/// A value a field path reached: `None` when the document has no such field.
pub type Val<'a> = Option<&'a Bson>;

/// class is a value's place in MongoDB's order of types: values of a lower class sort first, and the comparison
/// operators ($gt, $lt…) only compare values of one class (numbers with numbers, text with text).
pub fn class(v: &Bson) -> u8 {
    match v {
        Bson::MinKey => 1,
        Bson::Null | Bson::Undefined => 2,
        Bson::Int32(_) | Bson::Int64(_) | Bson::Double(_) | Bson::Decimal128(_) => 3,
        Bson::String(_) | Bson::Symbol(_) => 4,
        Bson::Document(_) => 5,
        Bson::Array(_) => 6,
        Bson::Binary(_) => 7,
        Bson::ObjectId(_) => 8,
        Bson::Boolean(_) => 9,
        Bson::DateTime(_) => 10,
        Bson::Timestamp(_) => 11,
        Bson::RegularExpression(_) => 12,
        Bson::MaxKey => 13,
        _ => 14,
    }
}

/// number reads a numeric value as an integer when it is one, else as a float.
pub fn number(v: &Bson) -> Option<(i64, f64, bool)> {
    match v {
        Bson::Int32(n) => Some((*n as i64, *n as f64, true)),
        Bson::Int64(n) => Some((*n, *n as f64, true)),
        Bson::Double(f) => Some((0, *f, false)),
        Bson::Decimal128(d) => Some((0, d.to_string().parse::<f64>().unwrap_or(f64::NAN), false)),
        _ => None,
    }
}

/// cmp_int_float compares an integer with a float exactly, even past 2^53 where a float cannot hold every integer.
/// NaN sorts below every number, as in MongoDB.
fn cmp_int_float(i: i64, f: f64) -> Ordering {
    if f.is_nan() {
        return Ordering::Greater;
    }
    if f >= 9.3e18 {
        return Ordering::Less;
    }
    if f <= -9.3e18 {
        return Ordering::Greater;
    }
    let fi = i as f64;
    if fi < f {
        return Ordering::Less;
    }
    if fi > f {
        return Ordering::Greater;
    }
    // i as f64 == f, so f is a whole number in range and f as i64 is exact.
    i.cmp(&(f as i64))
}

pub fn cmp_numbers(a: &Bson, b: &Bson) -> Ordering {
    let (ai, af, a_int) = number(a).unwrap_or((0, 0.0, true));
    let (bi, bf, b_int) = number(b).unwrap_or((0, 0.0, true));
    if a_int && b_int {
        return ai.cmp(&bi);
    }
    if a_int {
        return cmp_int_float(ai, bf);
    }
    if b_int {
        return cmp_int_float(bi, af).reverse();
    }
    match (af.is_nan(), bf.is_nan()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        _ => af.partial_cmp(&bf).unwrap_or(Ordering::Equal),
    }
}

/// text is a string or symbol's text.
pub fn text(v: &Bson) -> &str {
    match v {
        Bson::String(s) | Bson::Symbol(s) => s,
        _ => "",
    }
}

/// compare orders two values as MongoDB does: by class, then by value within it. Documents compare field by field
/// (type, name, value), arrays element by element, the shorter first when one is the start of the other.
pub fn compare(a: &Bson, b: &Bson) -> Ordering {
    let (ca, cb) = (class(a), class(b));
    if ca != cb {
        return ca.cmp(&cb);
    }
    match (a, b) {
        _ if ca == 3 => cmp_numbers(a, b),
        _ if ca == 4 => text(a).cmp(text(b)),
        (Bson::Document(da), Bson::Document(db)) => compare_docs(da, db),
        (Bson::Array(aa), Bson::Array(ab)) => {
            for (x, y) in aa.iter().zip(ab.iter()) {
                let c = compare(x, y);
                if c != Ordering::Equal {
                    return c;
                }
            }
            aa.len().cmp(&ab.len())
        }
        (Bson::Binary(ba), Bson::Binary(bb)) => ba
            .bytes
            .len()
            .cmp(&bb.bytes.len())
            .then_with(|| u8::from(ba.subtype).cmp(&u8::from(bb.subtype)))
            .then_with(|| ba.bytes.cmp(&bb.bytes)),
        (Bson::ObjectId(oa), Bson::ObjectId(ob)) => oa.bytes().cmp(&ob.bytes()),
        (Bson::Boolean(x), Bson::Boolean(y)) => x.cmp(y),
        (Bson::DateTime(x), Bson::DateTime(y)) => x.timestamp_millis().cmp(&y.timestamp_millis()),
        (Bson::Timestamp(x), Bson::Timestamp(y)) => x.time.cmp(&y.time).then(x.increment.cmp(&y.increment)),
        (Bson::RegularExpression(x), Bson::RegularExpression(y)) => {
            x.pattern.cmp(&y.pattern).then_with(|| x.options.cmp(&y.options))
        }
        _ => Ordering::Equal,
    }
}

/// compare_docs compares two documents field by field: the class of each value, its name, then the value.
pub fn compare_docs(da: &Document, db: &Document) -> Ordering {
    for ((ka, va), (kb, vb)) in da.iter().zip(db.iter()) {
        let c = class(va).cmp(&class(vb)).then_with(|| ka.as_str().cmp(kb.as_str())).then_with(|| compare(va, vb));
        if c != Ordering::Equal {
            return c;
        }
    }
    da.len().cmp(&db.len())
}

/// compare_val orders two values that may be missing: a missing field compares as null.
pub fn compare_val(a: Val, b: Val) -> Ordering {
    match (a, b) {
        (Some(x), Some(y)) => compare(x, y),
        (None, None) => Ordering::Equal,
        (None, Some(y)) => 2u8.cmp(&class(y)),
        (Some(x), None) => class(x).cmp(&2),
    }
}

/// equal says whether two values are the same to a filter: 5, 5.0 and int32(5) are.
pub fn equal(a: &Bson, b: &Bson) -> bool {
    class(a) == class(b) && compare(a, b) == Ordering::Equal
}

/// is_null: null, undefined or missing.
pub fn is_null(v: Val) -> bool {
    matches!(v, None | Some(Bson::Null) | Some(Bson::Undefined))
}

/// truthy is how $cond, $and and $expr read a value: false, null, missing and zero are false.
pub fn truthy(v: Val) -> bool {
    match v {
        None | Some(Bson::Null) | Some(Bson::Undefined) => false,
        Some(Bson::Boolean(b)) => *b,
        Some(x @ (Bson::Int32(_) | Bson::Int64(_) | Bson::Double(_) | Bson::Decimal128(_))) => {
            let (i, f, is_int) = number(x).unwrap_or((0, 0.0, true));
            if is_int {
                i != 0
            } else {
                f != 0.0
            }
        }
        _ => true,
    }
}
