---
name: annex-server
description: Add or change AnnexOne Go API endpoints (backend/internal/app, Gin) — routes and guards, handlers, request checks, replies, business errors, audit, permissions, rate limits, uploads and the list cache. Use for any backend .go change or new server feature.
---

# AnnexOne server (Go 1.27, Gin, one package)

## Layout

- `backend/cmd/server/main.go` — config (`app.LoadConfig`), `app.New` (migrations, indexes), HTTP server timeouts.
- `backend/internal/app/routes.go` — every route, grouped by module, with the guard list in its header comment.
  Read it first; add a route to its module's group so it inherits that group's guards.
- One file a module (`retail.go`, `images.go`, `payments.go`, `aes.go`…). Models in `models.go`, Mongo helpers in
  `store.go`, record CRUD in `records.go`, guards in `guard.go` / `block.go` / `admit.go`, config in `config.go`.

## Guards (already on the groups)

`/api/*` (signed in): `authenticate`, `localRateLimit("api", 240, time.Minute)`, `entitled` (plan feature),
`ownBody`, `watchStock`, `announce`, then per module `permit(kind)`, `ownData`. Public routes: `rateLimit` +
`publicLink`. Root console: `rootOnly`, `rootUnlocked`. Do not re-check what the group checks; do check write
access in a handler that the group does not cover: `if !requireWrite(c, "products") { return }`.

## Handler pattern

```go
// payRetail: POST /records/retail/:id/pay {date, parts, cash, returnPaise} takes a payment on a retail bill…
func (a *App) payRetail(c *gin.Context) {
	var in struct{ Date string `json:"date"` }
	if err := c.ShouldBindJSON(&in); err != nil {
		fail(c, 400, "Send the payment as JSON")
		return
	}
	ctx := c.Request.Context()
	r, err := a.retailBill(ctx, c)
	if err != nil {
		operationError(c, err)
		return
	}
	// … change r, write it with a guard on what it was, audit it …
	ok(c, 200, "Payment taken", r)
}
```

- Doc comment names the route, its body and what it does, in plain words.
- `tenant(c)` is the company, `actor(c)` the user. Every filter carries `"tid": tenant(c)`.
- Replies: `ok(c, status, message, data)` → `{message, data}`; `fail(c, status, message)` → `{error}`.
  Messages are user-facing sentences ("Enter the buyer's phone number").
- A rule the user broke: return `businessError("…")` from the inner function; reply with
  `operationError(c, err)` (422 with that sentence, else `dbError`). `dbError(c, err)` alone maps not-found to 404,
  a duplicate key to 409 and logs any other database error as a plain 500, never leaking it.
- Changes: `a.tx(ctx, func(ctx context.Context) error {...})`, update with `setFields(...)`, guard concurrent edits in
  the filter, then `a.auditChange(ctx, c, action, entity, id, detail, before, after)`.
- Background work: `go safely("name", func() {...})` (recovers and logs panics). Stop on `<-a.quit`.

## Lists, cache, events

- Lists page by cursor (`?limit=&after=`) and deltas (`?since=` cursor → changed + `gone`), see `records.go`.
- `listcache.go` holds first pages; a save of a kind (or the parties/products/racks it names) must bump its `u_at`
  so the cache and deltas see it — go through the existing save helpers rather than raw `UpdateOne` where one exists.
- Kafka topics `annexprime.*` (`kafka.go`) are optional; the app falls back to in-process handling.

## Uploads and files

- Images: `POST /api/images` (`images.go`), `use` = products | signatures | logos | banners, JPEG/PNG/WebP checked by
  bytes, 5 MB full + optional 512 KB `thumb`. Files live under `UPLOAD_DIR` via `uploadRel` / `writeFile`;
  `GET /api/images/:id?size=thumb` serves them `immutable`. The browser does the resizing (`prepareImage`).
- `r.MaxMultipartMemory` is 8 MB; bigger parts spool to disk.

## Config

`config.go` reads env (`.env` in production, mode 600). Add a setting there with a safe default and document it in
README → Configuration. Dev mode (`APP_ENV=development`) uses database `annexprime_dev` and logs emails' subjects.

## Check

```bash
cd backend && docker run --rm -v "$PWD":/src -v annex-gocache:/go -w /src golang:1.27-alpine sh -c 'go build ./... && go vet ./...'
```

There is no Go toolchain on the host; that image (and the `annex-gocache` volume) is the toolchain.
