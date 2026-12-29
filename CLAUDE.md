# AnnexOne (Annex Prime)

ERP for jewellers and metal traders (gold, silver, imitation): customers, products, racks, invoices, retail bills,
estimates, orders, payments, works and wages, stock, statistics, shops and shopping links, AES (bills sent between
businesses) and contacts. Live at https://one.anxme.in; the root console is https://master.one.anxme.in.

## Stack

- `backend/` — one Rust crate: Axum 0.8 on Tokio, MongoDB through the official driver (`src/db`, `docdb.rs`; BSON).
  Entry point `src/main.rs`. The API's modules are in `src/general` (what every business uses, one file per module:
  `records.rs`, `record_ops.rs`, `settings.rs`, `roles.rs`, `contacts.rs`…, routes in `general/routes.rs`, guards in
  `general/guard.rs`) and `src/commodities` (Gold and Silver alone: metal stock, rates, MCX, melting,
  samples given for purity, with their models). What people read as **Purity** is `touch` in the code, the API and the
  stored data (`touchBps`, `touch.rs`, `/api/touch`): write Purity in every text that is shown.
  Other models in `src/mdl.rs`. Redis (sessions, rate limits, pub/sub) is optional (`USE_REDIS`); events and
  background emails are jobs kept in MongoDB (`general/jobs.rs`).
- `frontend/` — Svelte 5 (runes) + Vite 8 + Tailwind CSS 4 + shadcn-svelte (bits-ui 2). Not SvelteKit: a single-page
  app with its own router (`src/lib/router.svelte.ts`, `src/lib/routes.ts`). `master.html` / `src/master.ts` is the
  root console. Components in `src/lib/components` (`general` and `commodities`, split as the server is), shadcn kit in
  `src/lib/components/ui`.
- `Dockerfile` builds one distroless image (the API binary + built app). `compose.production.yaml` runs app, mongo
  (a one-node replica set), redis and caddy (HTTPS, `Caddyfile`).

## Skills in this repo

Load the matching one before working in that area (`.claude/skills/`):

- `annex-ui` — Svelte 5 pages and components, shadcn-svelte, Tailwind, the workspace store, i18n, phone layouts.
- `annex-database` — MongoDB document layer, collections, document shape (short bson names, `tid` first), indexes,
  queries at scale.
- `annex-server` — Axum handlers, routes and guards, replies, audit, list cache, uploads.
- `annex-deploy` — checks, a throwaway test stack, version + changelog, commit, push and deploy to production.

## Rules that always apply

- Several Claude sessions share `/root/Annex-Prime` on `main`. Build multi-file work in a git worktree
  (`git worktree add -b <branch> /root/<dir> HEAD`), rebase on `origin/main` before pushing, deploy an exact commit.
- Every user-visible change bumps `VERSION` (1.31 → 1.32) and adds plain-English lines to
  `frontend/src/lib/changelog.ts` under that version. Commit subject: `v1.32: <what changed, in users' words>`.
- Comments explain why and what for, in full plain sentences, above the code they describe. Keep the existing
  comments of code you edit. Code is dense: one-space indent in Svelte/TS, short lines of logic, no needless helpers.
- Money is integer paise (`amountPaise`), weights integer milligrams (`weightMg`), percentages basis points (`taxBps`).
  Never floats for stored amounts. Show them with `money()`, `grams()`, `percent()` from `src/lib/types.ts`.
- Every query names its company: `tid` (`c.tenant()` on the server). A document of another company is never read
  or written unless the feature is cross-company by design (AES, shops) and says so in a comment.
- The repo has no test files on purpose; do not add any unless asked. Check with `svelte-check`, `vite build`,
  `cargo clippy` (warnings are errors), and a throwaway stack (see `annex-deploy`).
- Never print or commit secrets: `.env` (mode 600) holds them; never regenerate `MONGO_PASSWORD` or `MONGO_KEY`.
