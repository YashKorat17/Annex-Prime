//! Keys. An _id and each index entry are stored as bytes whose order is MongoDB's order of the values they hold
//! (compare in value.rs), so ScyllaDB's sorted partitions give a range of values ($gt, $lt), a sort and a prefix
//! (a regular expression starting ^abc) by reading bytes in order. Every value's bytes start with its class, and
//! no value's bytes are the start of another's, so a key of several fields is their bytes one after another, and one
//! field's value can be matched by the bytes it starts with. A field sorted descending in an index is stored with
//! every byte inverted, which reverses its order. The bytes are exactly the Go docdb's, so data written by either
//! reads the same.

use bson::{doc, Bson};

use super::value::{class, number};

/// null, or a missing field
pub const NULL_BYTE: u8 = 0x10;
/// an empty array, which MongoDB indexes as undefined: {f: null} does not match it
pub const EMPTY_BYTE: u8 = 0x08;

/// IVal is one value of an index entry: a field's value, a missing field, or an empty array.
#[derive(Clone, Debug, PartialEq)]
pub enum IVal {
    Missing,
    Empty,
    V(Bson),
}

impl IVal {
}

pub fn append_ival(b: &mut Vec<u8>, v: &IVal) {
    match v {
        IVal::Missing => b.extend_from_slice(&[2, NULL_BYTE]),
        IVal::Empty => b.extend_from_slice(&[2, EMPTY_BYTE]),
        IVal::V(x) => append_key(b, x),
    }
}

pub fn append_key(b: &mut Vec<u8>, v: &Bson) {
    match v {
        Bson::MinKey => b.push(1),
        Bson::Null | Bson::Undefined => b.extend_from_slice(&[2, NULL_BYTE]),
        Bson::Int32(_) | Bson::Int64(_) | Bson::Double(_) | Bson::Decimal128(_) => append_number(b, v),
        Bson::String(s) | Bson::Symbol(s) => {
            b.push(4);
            append_text(b, s);
        }
        Bson::Document(d) => {
            b.push(5);
            for (k, e) in d.iter() {
                b.push(1);
                b.push(class(e));
                append_text(b, k);
                append_key(b, e);
            }
            b.push(0);
        }
        Bson::Array(a) => {
            b.push(6);
            for e in a {
                b.push(1);
                append_key(b, e);
            }
            b.push(0);
        }
        Bson::Binary(x) => {
            b.push(7);
            b.extend_from_slice(&(x.bytes.len() as u32).to_be_bytes());
            b.push(u8::from(x.subtype));
            b.extend_from_slice(&x.bytes);
        }
        Bson::ObjectId(o) => {
            b.push(8);
            b.extend_from_slice(&o.bytes());
        }
        Bson::Boolean(x) => b.extend_from_slice(&[9, *x as u8]),
        Bson::DateTime(t) => {
            b.push(10);
            b.extend_from_slice(&((t.timestamp_millis() as u64) ^ (1 << 63)).to_be_bytes());
        }
        Bson::Timestamp(t) => {
            b.push(11);
            b.extend_from_slice(&t.time.to_be_bytes());
            b.extend_from_slice(&t.increment.to_be_bytes());
        }
        Bson::RegularExpression(r) => {
            b.push(12);
            append_text(b, &r.pattern);
            append_text(b, &r.options);
        }
        Bson::MaxKey => b.push(13),
        other => {
            // Code, JavaScript and the like: kept whole, in no particular order.
            let raw = bson::to_vec(&doc! {"v": other.clone()}).unwrap_or_default();
            b.push(14);
            b.extend_from_slice(&(raw.len() as u32).to_be_bytes());
            b.extend_from_slice(&raw);
        }
    }
}

/// key_of is a value's key bytes.
pub fn key_of(v: &Bson) -> Vec<u8> {
    let mut b = Vec::with_capacity(24);
    append_key(&mut b, v);
    b
}

/// append_text writes text with each 0 byte doubled as 0 255, then 0 0, so text never runs into what follows it and
/// shorter text sorts before longer text it starts.
pub fn append_text(b: &mut Vec<u8>, s: &str) {
    for &c in s.as_bytes() {
        if c == 0 {
            b.extend_from_slice(&[0, 0xFF]);
        } else {
            b.push(c);
        }
    }
    b.extend_from_slice(&[0, 0]);
}

/// text_prefix is the bytes every text starting with s starts with.
pub fn text_prefix(s: &str) -> Vec<u8> {
    let mut b = vec![4];
    append_text(&mut b, s);
    b.truncate(b.len() - 2);
    b
}

/// decode_text_key recovers an uninverted UTF-8 string encoded by append_key/append_text.
pub fn decode_text_key(c: &[u8]) -> Option<String> {
    if c.len() < 3 || c[0] != 4 {
        return None;
    }
    let mut out = Vec::with_capacity(c.len() - 3);
    let mut i = 1;
    while i < c.len() {
        let b = c[i];
        if b == 0 {
            if i + 1 >= c.len() {
                return None;
            }
            if c[i + 1] == 0 {
                return String::from_utf8(out).ok();
            }
            if c[i + 1] == 0xFF {
                out.push(0);
                i += 2;
                continue;
            }
            return None;
        }
        out.push(b);
        i += 1;
    }
    None
}

/// append_number writes a number as its nearest float (ordered bits), the integer's difference from that float, and
/// its type: equal numbers of any type share their first 17 bytes, and integers past 2^53 still sort exactly.
fn append_number(b: &mut Vec<u8>, v: &Bson) {
    let (i, mut f, is_int) = number(v).unwrap_or((0, 0.0, true));
    let mut delta: i64 = 0;
    if is_int {
        f = i as f64;
        if f >= 9.223_372_036_854_776e18 {
            delta = (i as u64).wrapping_sub(1u64 << 63) as i64;
        } else {
            delta = i.wrapping_sub(f as i64);
        }
    }
    if f == 0.0 {
        f = 0.0; // -0 is 0
    }
    let mut bits = f.to_bits();
    if f.is_nan() {
        bits = 0;
    } else if bits >> 63 == 0 {
        bits ^= 1 << 63;
    } else {
        bits = !bits;
    }
    b.push(3);
    b.extend_from_slice(&bits.to_be_bytes());
    b.extend_from_slice(&((delta as u64) ^ (1 << 63)).to_be_bytes());
    b.push(match v {
        Bson::Int32(_) => 1,
        Bson::Int64(_) => 2,
        Bson::Decimal128(_) => 4,
        _ => 3,
    });
}

/// eq_prefix is the bytes every key equal to v starts with: a number's without its type, any other value's whole.
pub fn eq_prefix(v: &Bson) -> Vec<u8> {
    let mut k = key_of(v);
    if k[0] == 3 {
        k.truncate(17);
    }
    k
}

/// invert flips every byte from start on: a descending field.
pub fn invert(b: &mut [u8], start: usize) {
    for x in &mut b[start..] {
        *x = !*x;
    }
}

/// append_field writes one index field, inverted when the index sorts it descending.
pub fn append_field(b: &mut Vec<u8>, v: &IVal, desc: bool) {
    let n = b.len();
    append_ival(b, v);
    if desc {
        invert(b, n);
    }
}

/// successor is the first key after every key starting with p: the end of a prefix's range (None: no end).
pub fn successor(p: &[u8]) -> Option<Vec<u8>> {
    let mut out = p.to_vec();
    for i in (0..out.len()).rev() {
        if out[i] < 0xFF {
            out[i] += 1;
            out.truncate(i + 1);
            return Some(out);
        }
    }
    None
}
