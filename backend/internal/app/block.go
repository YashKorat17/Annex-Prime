package app

import (
	"context"
	"errors"
	"fmt"
	"log"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"github.com/redis/go-redis/v9"
	"go.mongodb.org/mongo-driver/v2/bson"
	"annexprime/backend/internal/docdb"
	"annexprime/backend/internal/docdb/options"
)

// Device blocks. The guards (guard.go, auth.go, risk.go, root.go) give suspicious points (strike) to the browser a
// request came from (its device cookie) and to its client (its address and TLS fingerprint, as the sign-in risk check
// reads them): a page from another site, a forged security token, someone else's IDs, a role's forbidden routes,
// floods past the rate limits, sign-ins the risk check dropped or locked, the root console asked for by anyone else.
// Enough points within an hour block it (blockedDevice refuses every API call from it):
//
//   - a browser for deviceBlockFor, or until root lifts it, and its sessions on that browser end;
//   - a client for clientBlockFor, except for browsers that signed in here before (riskKey known), so one bad device
//     behind a shop's shared address does not lock its whole team out, while a script dropping its cookies stays out.
//
// Every block is kept in blocked_devices for the root console (lift it, or keep it until lifted) and told to the
// company whose session it hit. The root account's main device is never blocked automatically.

const (
	strikeWindow   = time.Hour
	deviceStrikes  = 10 // points in strikeWindow that block a browser
	clientStrikes  = 20 // and a client
	deviceBlockFor = 24 * time.Hour
	clientBlockFor = time.Hour
)

// Points a guard gives, by what it saw.
const (
	strikeOrigin   = 3  // a change sent from another site's page
	strikeCSRF     = 2  // a session's change without its security token (an old tab reloads on the first; see api.ts)
	strikeNotOwn   = 1  // an ID that is not the company's (or none)
	strikeRole     = 2  // a route the role never opens, which the app does not offer it
	strikeFlood    = 3  // past a rate limit
	strikeFloodBig = 10 // three times past it
	strikeDropped  = 5  // a sign-in the risk check dropped as high risk
	strikeLocked   = 2  // another try while locked after wrong ones
	strikeRoot     = 5  // the root console asked for by someone who is not root
	strikeRootPass = 3  // a wrong password to unlock the root console
	strikeKey      = 3  // an M-Pin signed with a key that is not the device's
)

// Block is one blocked browser or client.
type Block struct {
	ID       string     `bson:"_id,omitempty" json:"id"`
	Kind     string     `bson:"kind,omitempty" json:"kind"` // device or client
	Key      string     `bson:"key,omitempty" json:"-"`
	IP       string     `bson:"ip,omitempty" json:"ip"`
	Device   string     `bson:"dev_n,omitempty" json:"device"` // Chrome on Windows
	UserID   string     `bson:"uid,omitempty" json:"-"`
	User     string     `bson:"user,omitempty" json:"user"` // whose session it hit: name and email
	TenantID string     `bson:"tid,omitempty" json:"-"`
	Company  string     `bson:"co,omitempty" json:"company"`
	Reasons  []string   `bson:"why,omitempty" json:"reasons"`
	Points   int64      `bson:"pts,omitempty" json:"points"`
	At       time.Time  `bson:"at,omitempty" json:"at"`
	Until    *time.Time `bson:"until,omitempty" json:"until,omitempty"` // nil: until root lifts it
	LiftedAt *time.Time `bson:"lift_at,omitempty" json:"liftedAt,omitempty"`
	LiftedBy string     `bson:"lift_by,omitempty" json:"liftedBy,omitempty"`
}

// strikeScript adds points in a window and gives the counter its end in the same step (see limitScript).
var strikeScript = redis.NewScript(`local n=redis.call('INCRBY',KEYS[1],ARGV[1]); if redis.call('TTL',KEYS[1])<0 then redis.call('EXPIRE',KEYS[1],ARGV[2]) end; return n`)

func (a *App) blockKey(kind, id string) string {
	return "annexprime:" + a.cfg.Database + ":block:" + kind + ":" + id
}
func (a *App) strikeKey(kind, id string) string {
	return "annexprime:" + a.cfg.Database + ":strike:" + kind + ":" + id
}
func (a *App) strikeWhyKey(kind, id string) string {
	return "annexprime:" + a.cfg.Database + ":strike-why:" + kind + ":" + id
}

// clientOf is the client a request came from: its address and the TLS fingerprint of its connection (blank behind a
// proxy that ends TLS), as the risk check names it.
func clientOf(c *gin.Context) string {
	hello, _ := helloFor(c.Request)
	return hash12(c.ClientIP() + "|" + hello.FP)
}

// strike gives a request's browser and client points for something suspicious; enough of them blocks it.
func (a *App) strike(c *gin.Context, points int, why string) {
	ctx := context.WithoutCancel(c.Request.Context())
	dev, client := deviceOf(c), clientOf(c)
	line := time.Now().UTC().Format("15:04") + " " + why
	window := int(strikeWindow.Seconds())
	pipe := a.redis.TxPipeline()
	var devN *redis.Cmd
	if dev != "" {
		// Eval, not Run: in a pipeline a script missing from Redis's cache cannot be sent again.
		devN = strikeScript.Eval(ctx, pipe, []string{a.strikeKey("dev", dev)}, points, window)
		pipe.LPush(ctx, a.strikeWhyKey("dev", dev), line)
		pipe.LTrim(ctx, a.strikeWhyKey("dev", dev), 0, 9)
		pipe.Expire(ctx, a.strikeWhyKey("dev", dev), strikeWindow)
	}
	clientN := strikeScript.Eval(ctx, pipe, []string{a.strikeKey("client", client)}, points, window)
	pipe.LPush(ctx, a.strikeWhyKey("client", client), line)
	pipe.LTrim(ctx, a.strikeWhyKey("client", client), 0, 9)
	pipe.Expire(ctx, a.strikeWhyKey("client", client), strikeWindow)
	if _, err := pipe.Exec(ctx); err != nil {
		log.Printf("suspicious: counting %q from %s failed: %v", why, c.ClientIP(), err)
		return
	}
	log.Printf("suspicious: %s (%d points) from %s, %s", why, points, c.ClientIP(), deviceName(c.Request.UserAgent()))
	if devN != nil {
		if n, _ := devN.Int64(); n >= deviceStrikes {
			a.block(ctx, c, "device", dev, n)
			return
		}
	}
	if n, _ := clientN.Int64(); n >= clientStrikes {
		a.block(ctx, c, "client", client, n)
	}
}

// block blocks a browser (kind device) or a client, keeps the block for the root console, ends the browser's sessions
// and tells the company whose session it hit.
func (a *App) block(ctx context.Context, c *gin.Context, kind, id string, points int64) {
	short := map[string]string{"device": "dev", "client": "client"}[kind]
	if kind == "device" {
		// The root account's main device stays open: root lifts blocks from it.
		if n, err := a.db.Collection("users").CountDocuments(ctx, bson.M{"root": true, "main_dev": id}); err == nil && n > 0 {
			log.Printf("suspicious: the root account's main device reached %d points; not blocked", points)
			return
		}
	}
	reasons, _ := a.redis.LRange(ctx, a.strikeWhyKey(short, id), 0, 9).Result()
	now := time.Now().UTC().Truncate(time.Millisecond)
	until := now.Add(map[string]time.Duration{"device": deviceBlockFor, "client": clientBlockFor}[kind])
	b := Block{ID: uuid.NewString(), Kind: kind, Key: id, IP: c.ClientIP(), Device: deviceName(c.Request.UserAgent()), Reasons: reasons, Points: points, At: now, Until: &until}
	var who User
	if u, found := c.Get("user"); found {
		who = u.(User)
		b.UserID, b.User = who.ID, strings.TrimSpace(who.Name+" · "+who.Email)
	}
	if s, found := c.Get("session"); found {
		b.TenantID = s.(Session).TenantID
		var co Company
		if a.db.Collection("companies").FindOne(ctx, bson.M{"_id": b.TenantID}, options.FindOne().SetProjection(bson.M{"name": 1})).Decode(&co) == nil {
			b.Company = co.Name
		}
	}
	// Only the first call over the line blocks; the ones running alongside find it set.
	set, err := a.redis.SetNX(ctx, a.blockKey(short, id), b.ID, time.Until(until)).Result()
	if err != nil || !set {
		return
	}
	if _, err = a.db.Collection("blocked_devices").InsertOne(ctx, b); err != nil {
		log.Printf("suspicious: keeping the block of %s failed: %v", b.IP, err)
	}
	a.hotBlocks.clear()
	_ = a.redis.Del(ctx, a.strikeKey(short, id), a.strikeWhyKey(short, id)).Err()
	log.Printf("blocked: %s %s (%s) at %s with %d points: %s", kind, b.Device, b.User, b.IP, points, strings.Join(reasons, "; "))
	if kind == "device" && who.ID != "" {
		if err = a.endDeviceSessions(ctx, who.ID, id); err != nil {
			log.Printf("blocked: ending the sessions of %s on the blocked device failed: %v", who.ID, err)
		}
	}
	if b.TenantID != "" {
		text := fmt.Sprintf("A device was blocked after suspicious activity: %s at %s", b.Device, b.IP)
		if b.User != "" {
			text += ", signed in as " + who.Name
		}
		a.spawn("block notice", func() {
			noticeCtx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
			defer cancel()
			a.notice(noticeCtx, b.TenantID, Notice{Kind: noticeSecurity, Text: text+". If it was yours, report a problem from Customer care on another device.", Link: "/settings?tab=devices", Ref: b.IP}, false)
		})
	}
	if root, e := a.rootUser(ctx); e == nil {
		a.changed(root.TenantID, "root", "")
	}
}

// endDeviceSessions signs a person out on one browser.
func (a *App) endDeviceSessions(ctx context.Context, userID, device string) error {
	sessions, err := a.sessionsOf(ctx, userID)
	if err != nil {
		return err
	}
	keys := []string{}
	for key, s := range sessions {
		if s.Device == device {
			keys = append(keys, key)
		}
	}
	if len(keys) == 0 {
		return nil
	}
	pipe := a.redis.TxPipeline()
	pipe.Del(ctx, keys...)
	pipe.SRem(ctx, userSessionsKey(userID), keys)
	a.hotSessions.forget(keys...)
	_, err = pipe.Exec(ctx)
	return err
}

// blockedDevice refuses every API call from a blocked browser, and from a blocked client unless the browser signed in
// here before. The status page stays open.
func (a *App) blockedDevice(c *gin.Context) {
	p := c.Request.URL.Path
	if !strings.HasPrefix(p, "/api/") || p == "/api/status" {
		c.Next()
		return
	}
	dev := deviceOf(c)
	clientIP := clientOf(c)
	bCacheKey := clientIP + "|" + dev
	token, _ := sessionToken(c)
	hasTok := len(token) == 64

	// Fast path: check sharded local RAM caches before hitting Redis over the network.
	_, bOK := a.hotBlocks.get(bCacheKey)
	if bOK {
		if !hasTok {
			c.Next()
			return
		}
		if sRaw, sOK := a.hotSessions.get(sessionKey(token)); sOK {
			c.Set("prefetched", prefetched{key: sessionKey(token), raw: sRaw})
			c.Next()
			return
		}
	}

	keys := []string{a.blockKey("client", clientIP), a.blockKey("dev", cmpOr(dev, "-")), riskKey("known", cmpOr(dev, "-"))}
	if hasTok {
		keys = append(keys, sessionKey(token))
	}
	vals, err := a.redis.MGet(c.Request.Context(), keys...).Result()
	if err != nil {
		c.Next()
		return
	}
	if len(keys) == 4 {
		p := prefetched{key: keys[3]}
		if v, ok := vals[3].(string); ok {
			p.raw = []byte(v)
			a.hotSessions.put(keys[3], p.raw)
		}
		c.Set("prefetched", p)
	}
	if (dev != "" && vals[1] != nil) || (vals[0] != nil && (dev == "" || vals[2] == nil)) {
		c.Header("Connection", "close")
		c.AbortWithStatusJSON(403, gin.H{"error": "This device is blocked after suspicious activity. Try again later, or ask AnnexOne to lift the block.", "blocked": true})
		return
	}
	a.hotBlocks.put(bCacheKey, []byte{1})
	c.Next()
}

// loadBlocks puts the blocks still running back in Redis at start-up, as an API without a Redis of its own (miniredis)
// forgets them on every start.
func (a *App) loadBlocks(ctx context.Context) {
	now := time.Now().UTC()
	cur, err := a.db.Collection("blocked_devices").Find(ctx, bson.M{"lift_at": nil, "$or": bson.A{bson.M{"until": nil}, bson.M{"until": bson.M{"$gt": now}}}})
	if err != nil {
		log.Printf("blocks: reading them failed: %v", err)
		return
	}
	var rows []Block
	if err = cur.All(ctx, &rows); err != nil {
		log.Printf("blocks: reading them failed: %v", err)
		return
	}
	for _, b := range rows {
		ttl := time.Duration(0) // none: until root lifts it
		if b.Until != nil {
			if ttl = time.Until(*b.Until); ttl <= 0 {
				continue
			}
		}
		_ = a.redis.Set(ctx, a.blockKey(map[string]string{"device": "dev", "client": "client"}[b.Kind], b.Key), b.ID, ttl).Err()
	}
	if len(rows) > 0 {
		log.Printf("blocks: %d running", len(rows))
	}
}

// listBlocks: GET /root/blocks, the blocks still running first, then the last ones that ended.
func (a *App) listBlocks(c *gin.Context) {
	cur, err := a.db.Collection("blocked_devices").Find(c.Request.Context(), bson.M{}, options.Find().SetSort(bson.D{{Key: "at", Value: -1}}).SetLimit(300))
	if err != nil {
		dbError(c, err)
		return
	}
	rows := []Block{}
	if err = cur.All(c.Request.Context(), &rows); err != nil {
		dbError(c, err)
		return
	}
	now := time.Now()
	running := 0
	for _, b := range rows {
		if b.running(now) {
			running++
		}
	}
	ok(c, 200, fmt.Sprintf("%d blocks running", running), gin.H{"blocks": rows, "deviceStrikes": deviceStrikes, "clientStrikes": clientStrikes, "deviceHours": int(deviceBlockFor.Hours()), "clientHours": int(clientBlockFor.Hours())})
}

func (b Block) running(now time.Time) bool {
	return b.LiftedAt == nil && (b.Until == nil || b.Until.After(now))
}

// findBlock reads the block a root console route names.
func (a *App) findBlock(c *gin.Context) (Block, bool) {
	var b Block
	err := a.db.Collection("blocked_devices").FindOne(c.Request.Context(), bson.M{"_id": c.Param("id")}).Decode(&b)
	if errors.Is(err, docdb.ErrNoDocuments) {
		fail(c, 404, "No such block")
		return b, false
	}
	if err != nil {
		dbError(c, err)
		return b, false
	}
	return b, true
}

// liftBlock: DELETE /root/blocks/:id lets the browser or client in again, its points cleared.
func (a *App) liftBlock(c *gin.Context) {
	b, found := a.findBlock(c)
	if !found {
		return
	}
	ctx, short := c.Request.Context(), map[string]string{"device": "dev", "client": "client"}[b.Kind]
	now := time.Now().UTC().Truncate(time.Millisecond)
	if _, err := a.db.Collection("blocked_devices").UpdateOne(ctx, bson.M{"_id": b.ID}, bson.M{"$set": bson.M{"lift_at": now, "lift_by": actor(c).Name}}); err != nil {
		dbError(c, err)
		return
	}
	// Only the block this is: a newer one on the same browser stays.
	_ = releaseScript.Run(ctx, a.redis, []string{a.blockKey(short, b.Key)}, b.ID).Err()
	_ = a.redis.Del(ctx, a.strikeKey(short, b.Key), a.strikeWhyKey(short, b.Key)).Err()
	if err := a.auditChange(ctx, c, "lifted device block", "blocked_devices", b.ID, b.Device+" at "+b.IP, map[string]any{"blocked": true}, map[string]any{"blocked": false}); err != nil {
		log.Printf("activity log for block %s failed: %v", b.ID, err)
	}
	ok(c, 200, b.Device+" at "+b.IP+" can sign in again", nil)
}

// keepBlock: PATCH /root/blocks/:id {forGood: true} keeps a running block until root lifts it.
func (a *App) keepBlock(c *gin.Context) {
	var in struct {
		ForGood bool `json:"forGood"`
	}
	if c.ShouldBindJSON(&in) != nil || !in.ForGood {
		fail(c, 400, "Say forGood to keep the block until you lift it")
		return
	}
	b, found := a.findBlock(c)
	if !found {
		return
	}
	if !b.running(time.Now()) {
		fail(c, 409, "This block has ended; it cannot be kept")
		return
	}
	ctx, short := c.Request.Context(), map[string]string{"device": "dev", "client": "client"}[b.Kind]
	if _, err := a.db.Collection("blocked_devices").UpdateOne(ctx, bson.M{"_id": b.ID}, bson.M{"$unset": bson.M{"until": ""}}); err != nil {
		dbError(c, err)
		return
	}
	if err := a.redis.Set(ctx, a.blockKey(short, b.Key), b.ID, 0).Err(); err != nil {
		fail(c, 503, "Could not keep the block; try again")
		return
	}
	if err := a.auditChange(ctx, c, "kept device block", "blocked_devices", b.ID, b.Device+" at "+b.IP, map[string]any{"until": b.Until}, map[string]any{"until": "lifted by root"}); err != nil {
		log.Printf("activity log for block %s failed: %v", b.ID, err)
	}
	ok(c, 200, b.Device+" at "+b.IP+" stays blocked until you lift it", nil)
}
