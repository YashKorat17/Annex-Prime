---
name: annex-server
description: Add or change AnnexOne API endpoints (backend/, Rust, Axum) — routes and guards, handlers, request checks, replies, business errors, audit, permissions, rate limits, uploads and the list cache. Use for any backend .rs change or new server feature.
---

# AnnexOne server (Rust, Axum 0.8 on Tokio, one crate)

## Layout

- `backend/src/main.rs` — config (`config.rs`), the older modules' routes, `general::start` (indexes, start-up work,
  loops), `general::routes::router`, the outer guard (`general::guard::global`), compression, then the listener.
- `backend/src/general/routes.rs` — the routes of the newer modules, grouped by module, with the guards each passes.
  Read it first; add a route beside its module's others so it takes the same guards.
- One file a module in `backend/src/general` (what every business uses) and `backend/src/commodities` (Gold and Silver
  alone: `metals.rs`, `market.rs`, `mcx.rs`, `metalrates.rs`, `melting.rs`, `touch.rs` for samples given for purity, `models.rs`) (`records.rs`, `record_ops.rs`, `ledger.rs`, `payments.rs`, `aes.rs`,
  `contacts.rs`…). Models in `backend/src/mdl.rs` (`model!`: field, short BSON name, JSON name, `o` for
  omitempty), store helpers in `store.rs`, guards in `guard.rs` / `block.rs` / `risk.rs`, the request
  context and replies in `web.rs`, config in `config.rs`.
- The older modules (`settings.rs`, `records_ext.rs`, `workforce.rs`, `melting.rs`, `storage.rs`, `labels.rs`,
  `desktop.rs`, `care.rs`, `planner.rs`, `reminders.rs`, the AI and statistics files) put up their own routes in
  `main.rs` with `{id}` paths and check sign-in themselves (`auth.rs`). A static path there wins over a newer route
  with a `:param` in the same place.
- The database layer is `backend/src/db` (MongoDB, see `annex-database`); Redis is `backend/src/kv.rs`.
  `a.kv` holds sessions, limits, codes and blocks alone; what a company can make as large or as many as it likes (search
  copies, kept answers, worked-out figures) goes to `a.bulk`, and text somebody typed is hashed before it is part of a key.

## Guards

`r.api(method, "/api/…", guards, h(handler))` puts a route behind the signed-in app's guards (`api_group()`:
`G::Auth`, `G::LocalRate("api", 600, 60)`, `G::Entitled`, `G::OwnBody`, `G::Post`) and then the route's own:
`G::Permit(kind)` (the role may use the kind; `""` reads `:kind`), `G::Own(OWN_RECORD…)` (the ID in the path is the
company's), `G::Rate(scope, n, secs)` (Redis, across servers), `G::Risk(action)` (sign-in scoring),
`G::RootOnly` / `G::RootUnlocked` (master console). `r.add` puts up a public route with only the
guards given; `r.api_stream` one whose body the handler streams. Every request first passes `guard::global` (host
gate, lanes, body limits in `limits()`, origin check, blocked devices). Do not re-check what a guard checks; check
write access a guard does not cover with `require_write(&c, "products")?`.

A company's own roles (`roles.rs`) are closed by default: `gate` opens a path only when an area the role has lists it.
A new route that such roles should reach goes into that table (`need`), and a new area into `AREAS` there and in
`frontend/src/lib/roles.ts`.

## Handler pattern

```rust
/// pay_retail: POST /api/records/retail/:id/pay {date, parts, cash, returnPaise} takes a payment on a retail bill…
pub async fn pay_retail(a: A, c: Ctx) -> Res {
    let input: PayIn = c.bind("Send the payment as JSON")?;
    let (ar, cr) = (&a, &c);
    let r = audit::tx(&a, || async move {
        let (a, c) = (ar, cr);
        let mut r = get_record(a, c.tenant(), "retail", c.param("id")).await?;
        let before = r.clone();
        // … change r, save it with a guard on what it was …
        ch(a, c, "updated retail", "retail", &r.id, &r.code, Some(&before), Some(&r)).await?;
        Ok::<_, E>(r)
    })
    .await?;
    ok(200, "Payment taken", &r)
}
```

- Doc comment names the route, its body and what it does, in plain words.
- `c.tenant()` is the company, `c.actor()` the signed-in person. Every filter carries `"tid": c.tenant()`; live
  records use `live_scope(tid)` (store.rs).
- Replies: `ok(status, message, &data)` → `{message, data}`; `done(status, message)` → `{message}`;
  `Err(fail(status, message))` → `{error}`. Messages are user-facing sentences ("Enter the buyer's phone number").
- A rule the user broke: `return Err(biz("…"))` (an `E`), which replies 422 with that sentence. A database error
  (`E::Db`) maps not-found to 404 and a duplicate key to 409, and logs anything else as a plain 500, never leaking it.
- Changes: `audit::tx(&a, || async move {…})` runs them in one transaction (it may run the closure again after a
  conflict), and `ch(…)` / `audit::change(…)` writes the activity log with the before and after.
- Background work: `spawn("name", async move {…})` (logs a panic and carries on). Loops stop on `a.quit`.

## Lists, cache, events

- Lists page by cursor (`?limit=&after=`) and deltas (`?since=` cursor → changed + `gone`), see `records.rs`.
- `ListCache` (`hot.rs`) holds first pages under the company's list version; a save must go through the existing
  save helpers (`save_record`, `save_new_record`…) so `u_at` and the list version move and the cache and deltas see it.
- The app's list pages and Overview read `GET /api/page/{kind}` and `GET /api/overview` (`pages.rs`): each company's
  lists held in RAM, caught up through `u_at` when the list version moves, rows written as `/api/records` writes them
  by the field table in `rowjson_fields.rs`. After a `Record` field (or a struct it holds) changes in `mdl.rs`, run
  `python3 scripts/gen-fields.py` to write that table again. Paid states and credit scores are in `settle.rs`.
- A list's row holds only what its table shows: a column that needs another field adds it to `listed_fields` (`pages.rs`).
  A record's page reads `GET /api/related/{kind}/{id}` (`related.rs`): the record whole, the rows beside it cut to what the
  page shows (`part: true`, never saved). What opens on a click has its own address there (`…/statement`, `…/bills`,
  `…/unpaid`, `/api/page/{kind}/hints`); do not put it into the first answer.
- What Works and Retail show beside their rows (tabs, people, unfinished works, groups and sums; the period's figures and
  the buyers) is worked out from the lists in RAM too: `works_page.rs` and `retail_page.rs`; so is what the form of a work asks
  (`work_form.rs`). Of any list, `?ids=` gives the rows of those IDs as the list shows them (up to 200), and `?all=1` every
  row for an export, 5,000 a page.
- What pending (draft) invoices and works would move of each product is worked out from the lists in RAM, never stored:
  `GET /api/page/products/pending` (`onhold.rs`). A new kind of document that can wait as pending goes there too.
- A long list the browser need not hold is joined, searched and cut on the server, as Contacts is (`contact_list.rs`, 15 at a
  time): it is held beside the company's lists it is made from, and made anew when one of those moves or `moved` is called.
- Pages open to everyone (links, `brochures.rs`) take `G::Visit(scope, n, secs)` (limits and places apart from the people at
  work), work a thing out once for all who ask, and never search or sort on the server.
- Work left for after the reply is a job kept in MongoDB (`jobs.rs`), tried again until it is done, so it may run twice:
  events (`events.rs`: `emit`, and an arm in its `dispatch` for a new one) and emails nobody waits for (`jobs::mail`).
  One-time codes go out at once with `mail::send`.
- Several servers may run (`APP_REPLICAS`). A new round that must happen once waits for `lead::turn()` first; something
  kept in RAM needs a way to hear of another server's change (the list version, `shelf.rs`'s version, or a live message).
- Requests to an outside service go through its circuit breaker: `breaker::call("Name", request)`.
- Changes under the paths of `AREAS` in `once.rs` take an `Idempotency-Key`; a new area that saves records goes there and
  into `keyed` in `frontend/src/lib/api.ts`.

## Uploads and files

- Images: `POST /api/images` (`files.rs`), JPEG/PNG/WebP checked by bytes, 5 MB full + optional 512 KB `thumb`.
  Files live under `UPLOAD_DIR` (`upload_path`, `write_file`); `GET /api/images/:id?size=thumb` serves them
  `immutable`. The browser does the resizing (`prepareImage`).
- Open a stored file with `archive::open_upload` (or answer with `files::serve_upload`) and delete with
  `archive::forget_uploads`, never by its path: a file nobody opened for three months is in a zip under
  `<tid>/.archive`, and these bring it back or take it out. A stored file never changes; a new one gets a new path.
- Bodies are read whole up to their route's limit (`limits()` in guard.rs); post videos go up in parts that the
  handler streams to disk (`r.api_stream`, `c.stream`).
- What moves AnnexOne to another server is two zips (`backup.rs`): every collection comes along by itself, and of the disk what is
  under `UPLOAD_DIR` and the installers in `DOWNLOAD_DIR`. Files kept anywhere else stay behind until `write_backup`, `check` and
  `restore_files` know them. A zip comes up in parts of 8 MB (`send_backup`), as a proxy may refuse a larger request.

## Config

`config.rs` reads env (`.env` in production, mode 600). Add a setting there with a safe default and document it in
README → Configuration. Dev mode (`APP_ENV=development`) uses the `_dev` databases and logs emails' subjects.

## Check

```bash
cd backend && docker run --rm -v "$PWD":/src -v annex-cargo-registry:/usr/local/cargo/registry -v annex-cargo-git:/usr/local/cargo/git -v annex-rust-only-target:/src/target -w /src annex-rust-dev cargo clippy
```

There is no Rust toolchain on the host; that image and its volumes are the toolchain. Warnings are errors
(`[lints.rust] warnings = "deny"` in Cargo.toml), clippy's lints too. Without the image, make it once (an image made
before v1.75 lacks linux-headers, which the MongoDB driver's TLS library needs: make it again):

```bash
printf 'FROM rust:alpine\nRUN apk add --no-cache musl-dev linux-headers && rustup component add clippy rustfmt\n' | docker build -t annex-rust-dev -
```
