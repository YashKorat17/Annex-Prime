package app

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"slices"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"annexprime/backend/internal/docdb"
	"annexprime/backend/internal/docdb/options"
)

// The API's middleware, by name (routes.go puts them in front of the routes). Every request passes the first four;
// the others guard the routes they are named on.
//
//	recoverPanic   a panic answers 500 instead of ending the API
//	requestGuard   security headers, body size and time limits, the browser-origin check
//	blockedDevice  a browser or client blocked after suspicious activity gets no further (block.go)
//	logSlow        logs failed and slow requests by route (server.go)
//	gzipJSON       compresses API replies and the app's files (server.go)
//	rateLimit      requests a minute per person (signed in) or address (auth.go)
//	riskCheck      scores every sign-in, code and M-Pin try first (risk.go)
//	authenticate   a browser session: the person and their company (auth.go)
//	printerAuth    an AnnexOne Desktop token: its computer and company (printer.go)
//	entitled       the account's plan opens the route's feature, and root has not suspended it (plans.go)
//	rootOnly       the root console: the root account, signed in on master, in its registered company (root.go)
//	rootUnlocked   and the account's password confirmed on this session lately (root.go)
//	publicLink     a public link or shop page by its token (links.go)
//	ownBody        no request names an owner: tid, user and creator fields are taken out of JSON bodies
//	ownData        an :id on the route must be the signed-in company's (or person's, or computer's), or it is 404
//	permit         the role may view (GET) or add, change and delete (the rest) the route's module
//	selfOnly       a person's own ID only, unless they are the owner or an admin
//	watchStock     low-stock check after a change (notify.go)
//	announce       live "changed" event to the company's open pages after a change (live.go)
//
// What a request should never do (another site's page, a forged token, another company's IDs, a role's closed routes,
// floods, the root console by anyone else) gives its browser suspicious points (strike, block.go); enough of them in
// an hour block it.

// recoverPanic answers a panic in a handler with a 500, so one bad request never stops the API.
func recoverPanic() gin.HandlerFunc {
	return gin.CustomRecovery(func(c *gin.Context, _ any) { fail(c, 500, "Something went wrong on the server. Please try again.") })
}

// Body limits: uploads and backups move large bodies, a print job may carry the PDF the app shows; everything else
// stays small and quick.
const (
	smallBody          = 1 << 20
	printBody          = 16 << 20 // a 10 MB PDF in base64 and its job
	maxInstallerUpload = 1 << 30  // 1 GB for desktop installer uploads (.msi, .exe)
	maxPostUpload      = 72 << 20 // the form: small files sent whole and the covers; big ones go up in parts (uploads.go)
)

// streams are the routes that stay open while their page or app does (each reconnects if one drops).
func streaming(p string) bool {
	return (strings.HasPrefix(p, "/api/scan/") && strings.HasSuffix(p, "/events")) || p == "/api/live" || asDesktop(p) == "/api/desktop/events" || p == "/api/printing/input/stream"
}

// requestGuard sets the security headers of every reply, caps the body and the time a request may take, and refuses
// a change sent from another site's page.
func (a *App) requestGuard(c *gin.Context) {
	c.Header("X-Content-Type-Options", "nosniff")
	c.Header("X-Frame-Options", "DENY")
	c.Header("Referrer-Policy", "no-referrer")
	c.Header("Cache-Control", "no-store")
	c.Header("X-Request-ID", uuid.NewString())
	// The web app compares it with its own version and offers a reload when the server runs a newer one.
	c.Header("X-App-Version", a.cfg.Version)
	c.Header("Content-Security-Policy", "default-src 'none'; frame-ancestors 'none'")
	// Photos, files and replies load only into this site's own pages (a shop's <slug>.DOMAIN is the same site),
	// never as an <img> or script on another site's page.
	c.Header("Cross-Origin-Resource-Policy", "same-site")
	if a.cfg.SecureCookies {
		c.Header("Strict-Transport-Security", "max-age=31536000; includeSubDomains")
	}
	limit, timeout := int64(smallBody), 12*time.Second
	p := c.Request.URL.Path
	switch {
	case strings.HasPrefix(p, "/api/backups") || strings.HasPrefix(p, "/api/images"):
		limit, timeout = maxBackupUpload, 10*time.Minute
		if strings.HasPrefix(p, "/api/images") {
			limit = maxImageBytes + 1<<20
		}
		rc := http.NewResponseController(c.Writer)
		_ = rc.SetReadDeadline(time.Now().Add(timeout))
		_ = rc.SetWriteDeadline(time.Now().Add(timeout))
	case strings.HasPrefix(p, "/api/root/downloads") || strings.HasPrefix(p, "/api/public/downloads"):
		limit, timeout = maxInstallerUpload, 10*time.Minute
		rc := http.NewResponseController(c.Writer)
		_ = rc.SetReadDeadline(time.Now().Add(timeout))
		_ = rc.SetWriteDeadline(time.Now().Add(timeout))
	case p == "/api/posts" && c.Request.Method == "POST":
		limit, timeout = maxPostUpload, 10*time.Minute
		rc := http.NewResponseController(c.Writer)
		_ = rc.SetReadDeadline(time.Now().Add(timeout))
		_ = rc.SetWriteDeadline(time.Now().Add(timeout))
	case strings.HasPrefix(p, "/api/posts/uploads/") && c.Request.Method == "PUT":
		limit, timeout = uploadChunk+1<<20, 10*time.Minute
		rc := http.NewResponseController(c.Writer)
		_ = rc.SetReadDeadline(time.Now().Add(timeout))
		_ = rc.SetWriteDeadline(time.Now().Add(timeout))
	case strings.HasPrefix(p, "/api/chat/with/") && strings.HasSuffix(p, "/photo"):
		limit, timeout = maxPhotoBytes+maxThumbBytes+1<<20, 5*time.Minute
		rc := http.NewResponseController(c.Writer)
		_ = rc.SetReadDeadline(time.Now().Add(timeout))
		_ = rc.SetWriteDeadline(time.Now().Add(timeout))
	case strings.HasPrefix(p, "/api/posts/") && strings.Contains(p, "/media/"):
		// A video streams for as long as it plays.
		timeout = 30 * time.Minute
		rc := http.NewResponseController(c.Writer)
		_ = rc.SetWriteDeadline(time.Now().Add(timeout))
	case p == "/api/storage/files" && c.Request.Method == "POST":
		limit, timeout = maxSingleStorageUpload+1<<20, 10*time.Minute
		rc := http.NewResponseController(c.Writer)
		_ = rc.SetReadDeadline(time.Now().Add(timeout))
		_ = rc.SetWriteDeadline(time.Now().Add(timeout))
	case strings.HasPrefix(p, "/api/storage/uploads/") && c.Request.Method == "PUT":
		limit, timeout = storageUploadChunk+1<<20, 10*time.Minute
		rc := http.NewResponseController(c.Writer)
		_ = rc.SetReadDeadline(time.Now().Add(timeout))
		_ = rc.SetWriteDeadline(time.Now().Add(timeout))
	case strings.HasPrefix(p, "/api/storage/uploads/") && strings.HasSuffix(p, "/finish") && c.Request.Method == "POST":
		limit, timeout = maxThumbBytes+1<<20, 5*time.Minute
		rc := http.NewResponseController(c.Writer)
		_ = rc.SetReadDeadline(time.Now().Add(timeout))
		_ = rc.SetWriteDeadline(time.Now().Add(timeout))
	case p == "/api/printing/jobs" || (strings.HasPrefix(asDesktop(p), "/api/desktop/jobs/") && strings.HasSuffix(p, "/file")):
		limit, timeout = printBody, 90*time.Second
		rc := http.NewResponseController(c.Writer)
		_ = rc.SetReadDeadline(time.Now().Add(timeout))
		_ = rc.SetWriteDeadline(time.Now().Add(timeout))
	case strings.HasPrefix(asDesktop(p), "/api/desktop/layouts") && (c.Request.Method == "POST" || c.Request.Method == "PUT"):
		limit, timeout = 8<<20, 60*time.Second
		rc := http.NewResponseController(c.Writer)
		_ = rc.SetReadDeadline(time.Now().Add(timeout))
		_ = rc.SetWriteDeadline(time.Now().Add(timeout))
	case streaming(p):
		timeout = 12 * time.Hour
		rc := http.NewResponseController(c.Writer)
		_ = rc.SetReadDeadline(time.Time{})
		_ = rc.SetWriteDeadline(time.Time{})
	}
	c.Request.Body = http.MaxBytesReader(c.Writer, c.Request.Body, limit)
	// AnnexOne Desktop's API takes its token in the Authorization header, never a cookie, so another site's page
	// cannot send it; the desktop app's requests carry no browser origin.
	if c.Request.Method != "GET" && c.Request.Method != "HEAD" && !isDesktop(p) && !a.allowedOrigin(c) {
		a.strike(c, strikeOrigin, "a change sent from another site's page")
		fail(c, 403, "Request origin is not allowed")
		return
	}
	ctx, cancel := context.WithTimeout(c.Request.Context(), timeout)
	defer cancel()
	c.Request = c.Request.WithContext(ctx)
	c.Next()
}

// ownerKeys are fields that say whose something is. The server sets them from the session; a body that names them
// would be trying to add or move data into another company or person, so they are taken out before any handler reads it.
var ownerKeys = []string{"tid", "tenantId", "tenant_id", "tenant", "own", "owner", "ownerId", "root", "uid", "userId", "createdBy", "updatedBy", "deletedBy"}

// ownBody takes ownerKeys out of a JSON body, at its top level and one level down (PATCH /company {details: {...}}).
func ownBody(c *gin.Context) {
	if c.Request.Method == "GET" || c.Request.Method == "HEAD" || c.Request.Body == nil || !strings.HasPrefix(c.ContentType(), "application/json") {
		c.Next()
		return
	}
	raw, err := io.ReadAll(c.Request.Body)
	if err != nil {
		fail(c, 413, "The request is too large")
		return
	}
	if out, changed := stripOwners(raw); changed {
		raw = out
	}
	c.Request.Body = io.NopCloser(bytes.NewReader(raw))
	c.Request.ContentLength = int64(len(raw))
	c.Next()
}

// stripOwners is raw without ownerKeys at any JSON depth (objects or arrays); changed says whether there were any.
func stripOwners(raw []byte) ([]byte, bool) {
	body := bytes.TrimSpace(raw)
	if len(body) == 0 || (body[0] != '{' && body[0] != '[') {
		return raw, false
	}
	// Fast path: if neither any protected key nor unicode escape appears in raw JSON, skip decode+marshal entirely.
	maybe := bytes.Contains(body, []byte("\\u"))
	if !maybe {
		for _, k := range ownerKeys {
			if bytes.Contains(body, []byte(k)) {
				maybe = true
				break
			}
		}
	}
	if !maybe {
		return raw, false
	}
	dec := json.NewDecoder(bytes.NewReader(body))
	dec.UseNumber()
	var parsed any
	if dec.Decode(&parsed) != nil {
		return raw, false
	}
	if !stripOwnerValue(parsed) {
		return raw, false
	}
	out, err := json.Marshal(parsed)
	if err != nil {
		return raw, false
	}
	return out, true
}

func stripOwnerValue(v any) bool {
	changed := false
	switch x := v.(type) {
	case map[string]any:
		for key, val := range x {
			if slices.Contains(ownerKeys, key) {
				delete(x, key)
				changed = true
				continue
			}
			if stripOwnerValue(val) {
				changed = true
			}
		}
	case []any:
		for _, item := range x {
			if stripOwnerValue(item) {
				changed = true
			}
		}
	}
	return changed
}

// owner says where the ID in a route parameter lives and whose it must be (see ownData).
type owner struct {
	param string // the route parameter holding the ID
	coll  string // its collection; blank: the record kind's (:kind)
	field string // the field holding the ID; blank: _id
	who   string // "" the company; "uid" the signed-in person; "dev" the signed-in printing computer; "firm" one of the person's companies
	quiet string // the 404's words
}

// Owners of the API's routes.
var (
	ownRecord    = owner{param: "id"}
	ownSettle    = owner{param: "id", coll: "settlements"}
	ownReminder  = owner{param: "id", coll: "reminders"}
	ownPlanner   = owner{param: "id", coll: "planners"}
	ownTicket    = owner{param: "id", coll: "tickets"}
	ownImage     = owner{param: "id", coll: "images"}
	ownAudit     = owner{param: "id", coll: "audit"}
	ownTeam      = owner{param: "id", coll: "users"}
	ownPrinter   = owner{param: "id", coll: "printing_devices"}
	ownPin       = owner{param: "id", coll: "mpins", field: "ref", who: "uid"}
	ownFirm      = owner{param: "id", who: "firm"}
	ownDeviceJob = owner{param: "id", coll: "printing_jobs", who: "dev", quiet: "This computer has no such job"}
	ownProblem   = owner{param: "id", coll: "problems", quiet: "No such problem report"}
)

// ownData lets a request through only when the ID its route names belongs to the signed-in company (or person, or
// printing computer). Another company's ID answers 404, as if there were none, so IDs cannot be probed; each one
// tried is a suspicious point for the browser. Handlers still name the company in every query; this guard stops a
// request before any of them runs.
func (a *App) ownData(o owner) gin.HandlerFunc {
	return func(c *gin.Context) {
		id := c.Param(o.param)
		words := cmpOr(o.quiet, "Not found")
		if id == "" || len(id) > 128 {
			a.strike(c, strikeNotOwn, "an ID that is no ID")
			fail(c, 404, words)
			return
		}
		s := c.MustGet("session").(Session)
		if o.who == "firm" {
			if !slices.Contains(firmIDs(actor(c)), id) {
				a.strike(c, strikeNotOwn, "a company that is not on the account")
				fail(c, 404, "This company is not on your account")
				return
			}
			c.Next()
			return
		}
		coll := o.coll
		if coll == "" {
			if _, known := kinds[c.Param("kind")]; !known {
				fail(c, 404, "Unknown module")
				return
			}
			coll = c.Param("kind")
		}
		filter := bson.M{cmpOr(o.field, "_id"): id}
		ownerKey := ""
		switch o.who {
		case "uid":
			filter["uid"] = s.UserID
		case "dev":
			filter["tid"], filter["dev"] = s.TenantID, printerOf(c).ID
		default:
			filter["tid"] = s.TenantID
			ownerKey = coll + "|" + cmpOr(o.field, "_id") + "|" + id
			if rawTid, cached := a.hotOwners.get(ownerKey); cached && string(rawTid) == s.TenantID {
				c.Next()
				return
			}
		}
		err := a.col(coll).FindOne(c.Request.Context(), filter, options.FindOne().SetProjection(bson.M{"_id": 1})).Err()
		if errors.Is(err, docdb.ErrNoDocuments) {
			a.strike(c, strikeNotOwn, "an ID that is not the company's ("+coll+")")
			fail(c, 404, words)
			return
		}
		if err != nil {
			dbError(c, err)
			return
		}
		if ownerKey != "" {
			a.hotOwners.put(ownerKey, []byte(s.TenantID))
		}
		c.Next()
	}
}

// permit lets the person's role view (GET) a module, or add, change and delete its records (any other method), as
// canRead and canWrite say. The module is area, or the route's :kind. The app never offers a role what it closes, so
// asking anyway is a suspicious point.
func (a *App) permit(area string) gin.HandlerFunc {
	return func(c *gin.Context) {
		kind, role := cmpOr(area, c.Param("kind")), actor(c).Role
		if c.Request.Method == "GET" || c.Request.Method == "HEAD" {
			if !canRead(role, kind) {
				a.strike(c, strikeRole, "a "+role+" asked to read "+shortText(kind, 30))
				fail(c, 403, "Your role does not allow this")
				return
			}
		} else if !canWrite(role, kind) {
			a.strike(c, strikeRole, "a "+role+" asked to change "+shortText(kind, 30))
			fail(c, 403, "Your role does not allow this action")
			return
		}
		c.Next()
	}
}

// selfOnly lets a person act on their own ID (the route's param) only; the owner and admins act on anyone's.
func (a *App) selfOnly(param string) gin.HandlerFunc {
	return func(c *gin.Context) {
		if u := actor(c); u.ID != c.Param(param) && u.Role != "owner" && u.Role != "admin" {
			a.strike(c, strikeRole, "a "+u.Role+" asked to change someone else's account")
			fail(c, 403, "You can change only your own account")
			return
		}
		c.Next()
	}
}

// ----- the signed-in person, read from Redis -----

// userTTL is how long Redis keeps a copy of a user, so a request reads its signed-in person from memory instead of
// MongoDB. Every change to a user forgets it at once (forgetUser); the short life covers any change made elsewhere.
const userTTL = 20 * time.Second

func (a *App) userKey(id string) string { return "annexprime:" + a.cfg.Database + ":user:" + id }

// activeUser is the account id while it may work in company tid: active, not being deleted, and of that company
// or running it as a firm. The copy in Redis keeps no password hash (withHash reads it when a check needs it).
func (a *App) activeUser(ctx context.Context, id, tid string) (User, error) {
	var u User
	key := a.userKey(id)
	raw, hot := a.hotUsers.get(key)
	var err error
	if !hot {
		raw, err = a.redis.Get(ctx, key).Bytes()
	}
	if err != nil || bson.Unmarshal(raw, &u) != nil || u.ID != id {
		u, hot = User{}, false
		v, sfErr, _ := a.userGroup.Do(id, func() (any, error) {
			var loaded User
			if e := a.db.Collection("users").FindOne(ctx, bson.M{"_id": id}, options.FindOne().SetProjection(bson.M{"pwd_h": 0})).Decode(&loaded); e != nil {
				return User{}, e
			}
			if b, e := bson.Marshal(loaded); e == nil {
				_ = a.redis.Set(ctx, key, b, userTTL).Err()
				a.hotUsers.put(key, b)
			}
			return loaded, nil
		})
		if sfErr != nil {
			return User{}, sfErr
		}
		u = v.(User)
		hot = true
	}
	if !hot && raw != nil {
		a.hotUsers.put(key, raw)
	}
	if !u.Active || u.DeleteAt != nil || (u.TenantID != tid && !slices.Contains(u.Firms, tid)) {
		return User{}, docdb.ErrNoDocuments
	}
	return u, nil
}

// forgetUser drops the Redis copies of users after a change to them.
func (a *App) forgetUser(ctx context.Context, ids ...string) {
	keys := make([]string, 0, len(ids))
	for _, id := range ids {
		if id != "" {
			keys = append(keys, a.userKey(id))
		}
	}
	if len(keys) > 0 {
		a.hotUsers.forget(keys...)
		_ = a.redis.Del(context.WithoutCancel(ctx), keys...).Err()
	}
}

// withHash is u with its password hash, for a password check of the signed-in person.
func (a *App) withHash(ctx context.Context, u User) User {
	if u.PasswordHash != "" || u.ID == "" {
		return u
	}
	var full User
	if a.db.Collection("users").FindOne(ctx, bson.M{"_id": u.ID}, options.FindOne().SetProjection(bson.M{"pwd_h": 1})).Decode(&full) == nil {
		u.PasswordHash = full.PasswordHash
	}
	return u
}
