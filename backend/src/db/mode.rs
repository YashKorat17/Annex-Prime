//! Which names a model uses. A model (crate::m) has two names for each field, as a Go struct has a bson and a json
//! tag: its short stored name and its API name. Serde gives one name a field, so a model asks this switch which to use:
//! the API's (the default, so axum's JSON in and out needs nothing) or the stored one, which every database read and
//! write turns on for its own synchronous encode or decode.

use std::cell::Cell;

thread_local! {
    static BSON: Cell<bool> = const { Cell::new(false) };
}

/// json_mode reports whether models use their API (JSON) names now.
#[inline]
pub fn json_mode() -> bool {
    !BSON.with(Cell::get)
}

/// with_bson runs f with models using their stored names, then puts the switch back.
#[inline]
pub fn with_bson<R>(f: impl FnOnce() -> R) -> R {
    struct Reset(bool);
    impl Drop for Reset {
        fn drop(&mut self) {
            BSON.with(|b| b.set(self.0));
        }
    }
    let prev = BSON.with(|b| b.replace(true));
    let _r = Reset(prev);
    f()
}

/// with_json runs f with models using their API names (inside a stored-name encode, for a field kept as JSON).
#[inline]
pub fn with_json<R>(f: impl FnOnce() -> R) -> R {
    struct Reset(bool);
    impl Drop for Reset {
        fn drop(&mut self) {
            BSON.with(|b| b.set(self.0));
        }
    }
    let prev = BSON.with(|b| b.replace(false));
    let _r = Reset(prev);
    f()
}
