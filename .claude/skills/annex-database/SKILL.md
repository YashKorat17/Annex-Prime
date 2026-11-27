---
name: annex-database
description: Design or change AnnexOne MongoDB data — collections, document fields (short bson names), indexes in indexes.go, queries, aggregations and migrations that must stay fast at 40,000 companies and 120M records. Use before writing any Mongo query, filter, index or new collection.
---

# AnnexOne database (MongoDB 9, driver v2)

## Shape

- One collection a record kind, named after it (`customers`, `products`, `racks`, `invoices`, `retail`, `estimates`,
  `orders`, `payments`, `expenses`, `commodities`, `employees`, `works`, `wages`, `settlements`), plus `companies`,
  `users`, `images`, `audit`, `posts`, `chat`… The Go model is `Record` in `models.go`.
- Every document holds its company: `tid`. IDs are UUID strings in `_id`.
- Short bson names, readable json names: `bson:"cus_id" json:"customerId"`, `bson:"u_at"`, `bson:"amt"`.
  Check `models.go` before naming a new field; reuse the established short names.
- Documents hold only fields with a value (`omitempty`); `setFields(bson.M{...})` builds `$set` + `$unset` so a
  cleared field is removed. Match an empty field with `held(v)` (`{$in: [v, nil]}`).
- References by ID, never copied names (`withNames` fills names into replies).
- Money paise (int64), weight mg (int64), percent basis points. Times UTC, truncated to milliseconds.
- Deleted records keep `is_delete: true`, settled ones `is_settle: true` (history stays); live ones store neither.

## Indexes (`backend/internal/app/indexes.go`)

- Every index starts with `tid` — use the `key("field", 1, …)` helper, which prefixes it.
- Cross-company lookups (AES `aes_to`, a logo by `logo_img`, a signature by `aes_accept.sign`, phone keys `phk`)
  get their own index, partial where most documents lack the field: `Options: filled("field")`.
- Unique indexes build at start; others build in the background (`buildIndexes`). Retired ones go in `retiredIndexes`
  at the top of the file so they are dropped once their replacement is built.
- A new query needs an index that serves its filter **and** sort. Before shipping, `explain` it on a big tenant:
  `IXSCAN`, never `COLLSCAN`, keys examined ≈ documents returned.

## Queries at scale

- Always filter by `tid`; live records add `"is_delete": bson.M{"$ne": true}, "is_settle": bson.M{"$ne": true}` (`scope(c)` in `records.go` builds exactly that). Never `Find` a whole collection across companies.
- Lists page by cursor (`after` = last `_id`/sort key), 2000 a page; no `Skip` on big collections; no count unless a
  page is full.
- Delta loads: `u_at` index `(tid, u_at)` serves `?since=`; the list cache (`listcache.go`) keys on it.
- Use projections for wide documents; `CountDocuments(..., options.Count().SetLimit(1))` for "any?".
- Writes that must agree go in `a.tx(ctx, func(ctx) error {...})` (replica set `rs0`), with optimistic guards in the
  filter (`"paid": held(before.PaidPaise)`) and `ModifiedCount != 1` → `businessError("… changed meanwhile; try again")`.
- Every change writes the audit log: `a.auditChange(ctx, c, action, entity, id, detail, before, after)`.

## Migrations

Run once at start in `app.New`, guarded by a mark (like `r_pm`, `r_pg`) so the next start skips it; walk by
`_id` batches, never load a whole collection.

## Local checks

Mongo MCP may be unavailable; use `docker exec <mongo> mongosh` against a throwaway stack (database
`annexprime_dev` when `APP_ENV=development`). Never run writes against production without the user's yes.
