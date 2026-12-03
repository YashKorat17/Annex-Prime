# AnnexOne (Annex Prime)

ERP for jewellers and metal traders (gold, silver, imitation): customers, products, racks, invoices, retail bills,
estimates, orders, payments, works and wages, stock, statistics, shops and shopping links, AES (bills sent between
businesses), posts, reels and chat. Live at https://one.anxme.in; the root console is https://master.one.anxme.in.

## Stack

- `backend/` — Go 1.27, Gin, ScyllaDB (`internal/docdb` over `scylladb/gocql`, with `mongo-driver/v2/bson` for document
  encoding; the `mongo-db` branch keeps direct MongoDB v2 for local PCs). One package, `backend/internal/app`
  (one file per module: `retail.go`, `images.go`, `records.go`…), entry point `backend/cmd/server`. Redis (sessions,
  rate limits) and Qdrant (vector search) are optional (`USE_REDIS`, `USE_QDRANT`); async events run in-process (`events.go`).
- `frontend/` — Svelte 5 (runes) + Vite 8 + Tailwind CSS 4 + shadcn-svelte (bits-ui 2). Not SvelteKit: a single-page
  app with its own router (`src/lib/router.svelte.ts`, `src/lib/routes.ts`). `master.html` / `src/master.ts` is the
  root console. Components in `src/lib/components`, shadcn kit in `src/lib/components/ui`.
- `Dockerfile` builds one distroless image (API + built app). `compose.production.yaml` runs app, scylla, redis,
  qdrant and caddy (HTTPS, `Caddyfile`).

## Skills in this repo

Load the matching one before working in that area (`.claude/skills/`):

- `annex-ui` — Svelte 5 pages and components, shadcn-svelte, Tailwind, the workspace store, i18n, phone layouts.
- `annex-database` — MongoDB collections, document shape (short bson names, `tid` first), indexes, queries at scale.
- `annex-server` — Gin handlers, routes and guards, replies, audit, list cache, uploads.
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
- Every query names its company: `tid` (`tenant(c)` on the server). A document of another company is never read
  or written unless the feature is cross-company by design (AES, posts, chat, shops) and says so in a comment.
- The repo has no test files on purpose; do not add any unless asked. Check with `svelte-check`, `vite build`,
  `go build` + `go vet`, and a throwaway stack (see `annex-deploy`).
- Never print or commit secrets: `.env` (mode 600) holds them; never regenerate `MONGO_PASSWORD` or `MONGO_KEY`.
