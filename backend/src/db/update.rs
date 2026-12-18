//! Updates: operator documents ($set, $setOnInsert, $unset, $inc, $push, $pull… with the positional `$` and
//! `$[ident]` array operators) or update pipelines, as MongoDB takes them.

use bson::{Bson, Document};
use mongodb::options::UpdateModifications;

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

impl Update {
    /// for_upsert gives a document an upsert inserts the app's kind of ID (a UUID string, as every insert gets one)
    /// instead of the ObjectId MongoDB would make, when the filter names no _id: records are read with string IDs.
    pub fn for_upsert(self, filter: &Document) -> Update {
        if filter.contains_key("_id") {
            return self;
        }
        let id = Bson::String(uuid::Uuid::new_v4().to_string());
        match self {
            Update::Doc(mut d) => {
                if d.keys().any(|k| !k.starts_with('$')) {
                    return Update::Doc(d);
                }
                let sets_id = ["$set", "$setOnInsert"].iter().any(|op| d.get_document(op).is_ok_and(|s| s.contains_key("_id")));
                if !sets_id {
                    match d.get_mut("$setOnInsert") {
                        Some(Bson::Document(s)) => {
                            s.insert("_id", id);
                        }
                        _ => {
                            d.insert("$setOnInsert", bson::doc! {"_id": id});
                        }
                    }
                }
                Update::Doc(d)
            }
            // A pipeline keeps a stored document's _id and gives a new one its UUID.
            Update::Pipeline(mut p) => {
                p.push(bson::doc! {"$set": {"_id": {"$ifNull": ["$_id", id]}}});
                Update::Pipeline(p)
            }
        }
    }

    /// into_mods is the update as the driver sends it.
    pub fn into_mods(self) -> UpdateModifications {
        match self {
            Update::Doc(d) => d.into(),
            Update::Pipeline(p) => p.into(),
        }
    }
}
