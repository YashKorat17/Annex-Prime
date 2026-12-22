---
name: annex-database
description: Design or change AnnexOne data on MongoDB — collections, document fields (short bson names), indexes in indexes.rs, queries, aggregations and migrations that must stay fast at 40,000 companies and 120M records. Use before writing any query, filter, index or new collection.
---

# AnnexOne database (MongoDB)

## Store

- `backend/src/db` wraps the official MongoDB driver (find, count, distinct, aggregate, insert, update, replace,
  delete, find-one-and-update, bulk writes, indexes, transactions). The databases are `annexprime`, `annexfiles`,
  `annexmart` (`_dev` ones in development) and the statistics' three layers: `statistics_data` (`a.pop`: what is
  gathered, the minute prices, market holidays and news too), `statistics_relations` (`a.rel`) and
  `statistics_predictions` (`a.pred`). A new statistics method is one entry in `backend/src/general/layers`
  (`data.rs`, `relate.rs`, `predict.rs`; read the header of `layers/mod.rs`): its collection, index and page follow.
  Collection names must differ across all databases, as a backup tells collections apart by name. MongoDB runs as a
  one-node replica set (rs0), as transactions need one; a transaction joins every call of its task (read the header
  of `db/mod.rs`).
- The older modules (settings, records_ext, workforce…) read and write the same collections through `docdb.rs`: by
  key, by company, and by index name with byte-key ranges (`docidx.rs` holds those indexes' specs). docdb turns a
  range into a MongoDB query and checks each document against it. An index docdb reads must also exist in MongoDB:
  `indexes.rs` builds the docidx specs that `index_models` lacks.

## Shape

- One collection a record kind, named after it (`customers`, `products`, `racks`, `invoices`, `retail`, `estimates`,
  `orders`, `payments`, `expenses`, `commodities`, `employees`, `works`, `wages`, `settlements`), plus `companies`,
  `users`, `images`, `audit`, `posts`, `chats`… The model is `Record` in `backend/src/mdl.rs`.
- Every document holds its company: `tid`. IDs are UUID strings in `_id`.
- Short bson names, readable json names: in `model!`, `customer_id: String => "cus_id" o, "customerId";`.
  Check `mdl.rs` before naming a new field; reuse the established short names. A new or renamed `Record` field also
  needs `python3 scripts/gen-fields.py`, so the server pages (`pages.rs`) answer it as `/api/records` does.
- Documents hold only fields with a value (`o`, omitempty); `set_fields(doc)` (store.rs) builds `$set` + `$unset` so
  a cleared field is removed. Match an empty field with `held(v)` (`{$in: [v, null]}`).
- References by ID, never copied names (`with_names` fills names into replies).
- Money paise (i64), weight mg (i64), percent basis points. Times UTC, truncated to milliseconds (`util::now()`).
- Deleted records keep `is_delete: true`, settled ones `is_settle: true` (history stays); live ones store neither.

## Indexes (`backend/src/general/indexes.rs`)

- Nearly every index starts with `tid` — the `key(&[("field", 1), …])` helper prefixes it; `plain` does not.
- Cross-company lookups (AES `aes_to`, a logo by `logo_img`, phone keys `phk`) get their own index, partial where
  most documents lack the field: `filled(keys, "field")`, or `.partial(doc! {…})`.
- Indexes build at start (`general::start`). Retired ones go in `RETIRED_INDEXES` at the top of the file so they are
  dropped once their replacement is built.
- A new query needs an index that serves its filter **and** sort (company first, then equality fields, then the sort
  or range), never a walk through a collection. Partial indexes take no `$ne`: `indexes.rs` leaves such conditions out
  of the MongoDB index (the reads still apply them).

## Queries at scale

- Always filter by `tid`; live records use `live_scope(tid)` (store.rs: `is_delete` and `is_settle` not true).
  Never `find` a whole collection across companies.
- Lists page by cursor (`after` = last sort key, `page_after`), 2000 a page; no skip on big collections; no count
  unless a page is full; `count_limit(filter, 1)` for "any?".
- Delta loads: the `(tid, u_at)` index serves `?since=`; the list cache (`ListCache` in hot.rs) keys on the
  company's list version.
- Use projections for wide documents.
- Writes that must agree go in `audit::tx(&a, || async move {…})`, with optimistic guards in the filter
  (`"paid": held(before.paid_paise.into())`) and `modified != 1` → `biz("… changed meanwhile; try again")`.
- Every change writes the audit log: `ch(a, c, action, entity, id, detail, before, after)` (ledger.rs) or
  `audit::change(…)`.

## Migrations

Run once at start in `general::start`, guarded by a mark (like `r_pm`, `r_pg`) so the next start skips it; walk by
`_id` batches (`scan_each`), never load a whole collection.

## Local checks

Use `docker exec <mongo> mongosh` against a throwaway stack (databases `annexprime_dev`… when
`APP_ENV=development`); `explain()` a new query to see it uses its index. Never run writes against production without
the user's yes.
