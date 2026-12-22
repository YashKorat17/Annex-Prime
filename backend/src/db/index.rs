//! Indexes as the app declares them (general/indexes.rs): their keys and options, turned into MongoDB's own index
//! models when they are built.

use std::time::Duration;

use bson::{Bson, Document};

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

    /// index_name is the index's own name, or MongoDB's default one for its keys (e.g. "tid_1_c_at_-1__id_1").
    pub fn index_name(&self) -> String {
        self.name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| default_index_name(&self.keys))
    }

    /// to_mongo is the driver's model of this index, named as the app names it so a later start finds it again.
    pub fn to_mongo(&self) -> mongodb::IndexModel {
        let mut o = mongodb::options::IndexOptions::default();
        o.name = Some(self.index_name());
        if self.unique {
            o.unique = Some(true);
        }
        if let Some(p) = self.partial.as_ref().filter(|p| !p.is_empty()) {
            o.partial_filter_expression = Some(p.clone());
        }
        // 0 seconds is a real setting: each document goes at the time its own field names (metal_rates' exp). It was read
        // as "never" before v1.85, so nothing with such an index was ever dropped.
        if let Some(t) = self.ttl.filter(|t| *t >= 0) {
            o.expire_after = Some(Duration::from_secs(t as u64));
        }
        let mut m = mongodb::IndexModel::default();
        m.keys = self.keys.clone();
        m.options = Some(o);
        m
    }
}

/// is_desc reports whether an index or sort value asks for descending order (-1).
pub fn is_desc(v: &Bson) -> bool {
    match v {
        Bson::Int32(n) => *n < 0,
        Bson::Int64(n) => *n < 0,
        Bson::Double(n) => *n < 0.0,
        _ => false,
    }
}

/// default_index_name builds MongoDB's name for an index of these keys: each field and its direction, joined by "_".
pub fn default_index_name(keys: &Document) -> String {
    let mut parts = Vec::with_capacity(keys.len() * 2);
    for (k, v) in keys {
        parts.push(k.clone());
        parts.push(if is_desc(v) { "-1".into() } else { "1".into() });
    }
    parts.join("_")
}
