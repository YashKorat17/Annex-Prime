//! Models: the app's records as Rust structs. Each field has a stored (BSON) name
//! and an API (JSON) name, and either may be left out when empty (omitempty). model! writes the struct and its
//! serde code; which names it uses is db::mode's switch, so one struct serves the database and the API.
//! Decoding is forgiving: a missing or null field is its type's zero.

use std::borrow::Cow;
use std::fmt;

use bson::{Bson, Document};
use chrono::{DateTime, SecondsFormat, Utc};
use serde::de::{DeserializeOwned, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

pub use crate::db::mode::{json_mode, with_bson, with_json};

/// Zero says whether a value is its type's zero, for omitempty.
pub trait Zero {
    fn is_zero(&self) -> bool;
}

impl Zero for String {
    fn is_zero(&self) -> bool {
        self.is_empty()
    }
}
impl Zero for &str {
    fn is_zero(&self) -> bool {
        self.is_empty()
    }
}
macro_rules! zero_num {
    ($($t:ty),*) => {$(impl Zero for $t { fn is_zero(&self) -> bool { *self == 0 as $t } })*};
}
zero_num!(i64, i32, u32, u64, usize, f64, f32, u8);
impl Zero for bool {
    fn is_zero(&self) -> bool {
        !*self
    }
}
impl<T> Zero for Vec<T> {
    fn is_zero(&self) -> bool {
        self.is_empty()
    }
}
impl<T> Zero for Option<T> {
    fn is_zero(&self) -> bool {
        self.is_none()
    }
}
impl<K, V, S> Zero for std::collections::HashMap<K, V, S> {
    fn is_zero(&self) -> bool {
        self.is_empty()
    }
}
impl<K, V> Zero for std::collections::BTreeMap<K, V> {
    fn is_zero(&self) -> bool {
        self.is_empty()
    }
}
impl Zero for Document {
    fn is_zero(&self) -> bool {
        self.is_empty()
    }
}
impl Zero for Bson {
    fn is_zero(&self) -> bool {
        matches!(self, Bson::Null)
    }
}
impl Zero for serde_json::Value {
    fn is_zero(&self) -> bool {
        self.is_null()
    }
}

/// Nullable decodes a field that may be null as its type's zero.
pub struct Nullable<T>(pub T);

impl<'de, T: Deserialize<'de> + Default> Deserialize<'de> for Nullable<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Nullable(Option::<T>::deserialize(d)?.unwrap_or_default()))
    }
}

/// Key is a map key, borrowed when the decoder can lend it.
pub struct Key<'a>(pub Cow<'a, str>);

impl<'de> Deserialize<'de> for Key<'de> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Key<'de>;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a field name")
            }
            fn visit_borrowed_str<E>(self, v: &'de str) -> Result<Key<'de>, E> {
                Ok(Key(Cow::Borrowed(v)))
            }
            fn visit_str<E>(self, v: &str) -> Result<Key<'de>, E> {
                Ok(Key(Cow::Owned(v.to_string())))
            }
            fn visit_string<E>(self, v: String) -> Result<Key<'de>, E> {
                Ok(Key(Cow::Owned(v)))
            }
        }
        d.deserialize_str(V)
    }
}

/// ZERO_TIME_MS is the time no date was given (year 1) in Unix milliseconds.
pub const ZERO_TIME_MS: i64 = -62_135_596_800_000;

/// Time is Unix milliseconds, stored as a BSON date and sent as RFC 3339 text.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Time(pub i64);

impl Default for Time {
    fn default() -> Self {
        Time(ZERO_TIME_MS)
    }
}

impl Zero for Time {
    fn is_zero(&self) -> bool {
        self.0 == ZERO_TIME_MS
    }
}

/// is_zero_time is whether a time was never set: serde leaves such a one out of a reply.
pub fn is_zero_time(t: &Time) -> bool {
    t.is_zero()
}

impl Time {
    pub fn now() -> Time {
        Time(Utc::now().timestamp_millis())
    }
    pub fn from_ms(ms: i64) -> Time {
        Time(ms)
    }
    pub fn ms(self) -> i64 {
        self.0
    }
    pub fn chrono(self) -> DateTime<Utc> {
        DateTime::from_timestamp_millis(self.0).unwrap_or_default()
    }
    pub fn from_chrono(t: DateTime<Utc>) -> Time {
        Time(t.timestamp_millis())
    }
    pub fn bson(self) -> bson::DateTime {
        bson::DateTime::from_millis(self.0)
    }
    pub fn add_secs(self, s: i64) -> Time {
        Time(self.0 + s * 1000)
    }
    pub fn add_ms(self, ms: i64) -> Time {
        Time(self.0 + ms)
    }
    pub fn is_zero(self) -> bool {
        self.0 == ZERO_TIME_MS
    }
    /// rfc3339 writes the time as RFC 3339 with the fraction's trailing zeros dropped.
    pub fn rfc3339(self) -> String {
        rfc3339_ms(self.0)
    }
    pub fn before(self, o: Time) -> bool {
        self.0 < o.0
    }
    pub fn after(self, o: Time) -> bool {
        self.0 > o.0
    }
}

impl From<Time> for Bson {
    fn from(t: Time) -> Bson {
        Bson::DateTime(t.bson())
    }
}

impl From<bson::DateTime> for Time {
    fn from(t: bson::DateTime) -> Time {
        Time(t.timestamp_millis())
    }
}

/// rfc3339_ms is the RFC 3339 text of Unix milliseconds in UTC.
pub fn rfc3339_ms(ms: i64) -> String {
    let Some(t) = DateTime::from_timestamp_millis(ms) else { return "0001-01-01T00:00:00Z".into() };
    let mut s = t.to_rfc3339_opts(SecondsFormat::Millis, true);
    // "...05.120Z" → "...05.12Z", "...05.000Z" → "...05Z"
    if let Some(dot) = s.rfind('.') {
        let end = s.len() - 1;
        let frac = s[dot + 1..end].trim_end_matches('0').to_string();
        if frac.is_empty() {
            s.replace_range(dot..end, "");
        } else {
            s.replace_range(dot + 1..end, &frac);
        }
    }
    s
}

/// parse_time reads RFC 3339 text (any zone) as a Time.
pub fn parse_time(s: &str) -> Option<Time> {
    DateTime::parse_from_rfc3339(s.trim()).ok().map(|t| Time(t.timestamp_millis()))
}

impl Serialize for Time {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        if json_mode() {
            s.serialize_str(&rfc3339_ms(self.0))
        } else {
            bson::DateTime::from_millis(self.0).serialize(s)
        }
    }
}

impl<'de> Deserialize<'de> for Time {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        if json_mode() {
            let s = Option::<String>::deserialize(d)?;
            match s {
                None => Ok(Time::default()),
                Some(s) if s.is_empty() => Ok(Time::default()),
                Some(s) => parse_time(&s).ok_or_else(|| serde::de::Error::custom(format!("parsing time {s:?}"))),
            }
        } else {
            let v = Bson::deserialize(d)?;
            Ok(match v {
                Bson::DateTime(t) => Time(t.timestamp_millis()),
                Bson::String(s) => parse_time(&s).unwrap_or_default(),
                Bson::Int64(n) => Time(n),
                _ => Time::default(),
            })
        }
    }
}

/// model! declares a model: its fields, each `name: Type => "stored" [omit], "api" [omit];`, where omit leaves the
/// field out while it holds its zero value and "-" leaves it out altogether.
#[macro_export]
macro_rules! model {
    ($(#[$m:meta])* $v:vis struct $name:ident { $( $(#[$fm:meta])* $f:ident : $t:ty => $b:literal $($bo:ident)? , $j:literal $($jo:ident)? ; )* }) => {
        $(#[$m])*
        #[derive(Clone, Debug, Default, PartialEq)]
        $v struct $name { $( $(#[$fm])* pub $f: $t, )* }

        #[allow(dead_code)]
        impl $name {
            /// BSON_FIELDS are the model's stored names, in order ("-" for the fields never stored).
            pub const BSON_FIELDS: &'static [&'static str] = &[$($b),*];
        }

        impl $crate::m::Zero for $name {
            fn is_zero(&self) -> bool {
                true $( && $crate::m::Zero::is_zero(&self.$f) )*
            }
        }

        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                use serde::ser::SerializeMap;
                let json = $crate::m::json_mode();
                let mut m = s.serialize_map(None)?;
                $(
                    {
                        let (k, omit): (&str, bool) = if json { ($j, !<[&str]>::is_empty(&[$(stringify!($jo))?])) } else { ($b, !<[&str]>::is_empty(&[$(stringify!($bo))?])) };
                        if k != "-" && !(omit && $crate::m::Zero::is_zero(&self.$f)) {
                            m.serialize_entry(k, &self.$f)?;
                        }
                    }
                )*
                m.end()
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                struct V;
                impl<'de> serde::de::Visitor<'de> for V {
                    type Value = $name;
                    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                        f.write_str(concat!("a ", stringify!($name)))
                    }
                    #[allow(unused_mut)]
                    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<$name, A::Error> {
                        let json = $crate::m::json_mode();
                        let mut out = $name::default();
                        while let Some(key) = map.next_key::<$crate::m::Key<'de>>()? {
                            let k: &str = &key.0;
                            $(
                                if k != "-" && k == (if json { $j } else { $b }) {
                                    out.$f = map.next_value::<$crate::m::Nullable<$t>>()?.0;
                                    continue;
                                }
                            )*
                            map.next_value::<serde::de::IgnoredAny>()?;
                        }
                        Ok(out)
                    }
                }
                d.deserialize_map(V)
            }
        }
    };
}

/// to_doc encodes a model with its stored names.
pub fn to_doc<T: Serialize>(v: &T) -> Document {
    with_bson(|| bson::serialize_to_document(v).unwrap_or_default())
}

/// to_bson encodes a value with stored names.
pub fn to_bson<T: Serialize>(v: &T) -> Bson {
    with_bson(|| bson::serialize_to_bson(v).unwrap_or(Bson::Null))
}

/// from_doc decodes a stored document into a model.
pub fn from_doc<T: DeserializeOwned>(d: Document) -> anyhow::Result<T> {
    Ok(with_bson(|| bson::deserialize_from_document(d))?)
}

/// from_raw decodes stored bytes into a model.
pub fn from_raw<T: DeserializeOwned>(raw: &[u8]) -> anyhow::Result<T> {
    Ok(with_bson(|| bson::deserialize_from_slice(raw))?)
}

/// json is a value's API JSON.
pub fn json<T: Serialize>(v: &T) -> serde_json::Value {
    with_json(|| serde_json::to_value(v).unwrap_or(serde_json::Value::Null))
}

/// bson_to_json is a stored value as the API answers it: dates as RFC 3339, numbers as numbers.
pub fn bson_to_json(v: &Bson) -> serde_json::Value {
    use serde_json::Value as J;
    match v {
        Bson::Null | Bson::Undefined => J::Null,
        Bson::Boolean(b) => J::Bool(*b),
        Bson::Int32(n) => J::from(*n),
        Bson::Int64(n) => J::from(*n),
        Bson::Double(f) => serde_json::Number::from_f64(*f).map_or(J::Null, J::Number),
        Bson::String(s) | Bson::Symbol(s) => J::String(s.clone()),
        Bson::DateTime(t) => J::String(rfc3339_ms(t.timestamp_millis())),
        Bson::Array(a) => J::Array(a.iter().map(bson_to_json).collect()),
        Bson::Document(d) => J::Object(d.iter().map(|(k, v)| (k.clone(), bson_to_json(v))).collect()),
        Bson::ObjectId(o) => J::String(o.to_hex()),
        Bson::Decimal128(d) => J::String(d.to_string()),
        Bson::Binary(b) => J::String(base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &b.bytes)),
        other => J::String(other.to_string()),
    }
}

/// json_to_bson is a JSON value as it is stored: whole numbers as int64.
pub fn json_to_bson(v: &serde_json::Value) -> Bson {
    use serde_json::Value as J;
    match v {
        J::Null => Bson::Null,
        J::Bool(b) => Bson::Boolean(*b),
        J::Number(n) => match n.as_i64() {
            Some(i) => Bson::Int64(i),
            None => Bson::Double(n.as_f64().unwrap_or(0.0)),
        },
        J::String(s) => Bson::String(s.clone()),
        J::Array(a) => Bson::Array(a.iter().map(json_to_bson).collect()),
        J::Object(o) => Bson::Document(o.iter().map(|(k, v)| (k.clone(), json_to_bson(v))).collect()),
    }
}
