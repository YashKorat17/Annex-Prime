package app

import (
	"context"
	"errors"
	"fmt"
	"log"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"annexprime/backend/internal/docdb"
	"annexprime/backend/internal/docdb/options"
)

// The root console (/api/root/*): the root account's view of the whole server. Every user of every company,
// subscription plans and who is on which, free access, suspending an account, problem reports from every company and
// device blocks. The server decides who opens it, never the app:
//
//  1. rootOnly: the signed-in account is root (User.Root, set only by claimRoot; ownBody takes "root" out of every
//     body), signed in on the master console (its password and a 10-digit code emailed to it, master.go), working
//     in the company it registered. Anyone else hears "Not found", and asking gives their browser suspicious points
//     (block.go).
//  2. rootUnlocked: this session confirmed the account's password in the last rootUnlockIdle, and at most
//     rootUnlockMax ago; signing in to master counts as confirming it. Wrong passwords count as suspicious too,
//     and five in 15 minutes stop trying.
//  3. Its own rate limit, and every change in the root company's activity log with the address it came from.

const (
	rootUnlockIdle = 15 * time.Minute // unused this long, the console locks
	rootUnlockMax  = 2 * time.Hour    // and this long after the password, whatever
)

// rootOnly lets only the root account in, signed in on master, in its registered company.
func (a *App) rootOnly(c *gin.Context) {
	u, s := actor(c), c.MustGet("session").(Session)
	switch {
	case !u.Root:
		a.strike(c, strikeRoot, "asked for the root console without being root")
		fail(c, 404, "Not found")
	case !a.onMaster(c) || !s.Master:
		// hostGate already keeps /api/root off every other address; this holds should a route move.
		fail(c, 404, "Not found")
	case s.TenantID != u.TenantID:
		fail(c, 403, "Switch to the company you registered to open the root console")
	default:
		c.Next()
	}
}

// rootUnlockKey holds when this session last confirmed the password, by the session's own hash.
func (a *App) rootUnlockKey(c *gin.Context) string { return a.rootUnlockFor(c.GetString("sessionKey")) }

// rootUnlockFor is rootUnlockKey for the session stored at key.
func (a *App) rootUnlockFor(key string) string {
	return "annexprime:" + a.cfg.Database + ":root-ok:" + strings.TrimPrefix(key, "annexprime:session:")
}

// rootUntil reads when this session's unlock ends; zero when it is locked.
func (a *App) rootUntil(c *gin.Context) time.Time {
	ctx, key := c.Request.Context(), a.rootUnlockKey(c)
	at, err := a.redis.Get(ctx, key).Int64()
	if err != nil {
		return time.Time{}
	}
	ttl, err := a.redis.TTL(ctx, key).Result()
	if err != nil || ttl <= 0 {
		return time.Time{}
	}
	idle, hard := time.Now().Add(ttl), time.Unix(at, 0).Add(rootUnlockMax)
	if hard.Before(idle) {
		return hard
	}
	return idle
}

// rootUnlocked lets a session in that confirmed the password lately (428 otherwise: the app asks for it), and keeps
// it open another rootUnlockIdle.
func (a *App) rootUnlocked(c *gin.Context) {
	until := a.rootUntil(c)
	if until.IsZero() || time.Now().After(until) {
		fail(c, 428, "Confirm your password to open the root console")
		return
	}
	_ = a.redis.Expire(c.Request.Context(), a.rootUnlockKey(c), rootUnlockIdle).Err()
	c.Next()
}

// rootLockState: GET /root/unlock, whether this session has the console open, and until when.
func (a *App) rootLockState(c *gin.Context) {
	until := a.rootUntil(c)
	if until.IsZero() || time.Now().After(until) {
		ok(c, 200, "Locked", gin.H{"unlocked": false})
		return
	}
	ok(c, 200, "Open", gin.H{"unlocked": true, "until": until.UTC()})
}

// unlockRoot: POST /root/unlock {password} opens the console for this session.
func (a *App) unlockRoot(c *gin.Context) {
	var in struct {
		Password string `json:"password"`
	}
	ctx, u := c.Request.Context(), actor(c)
	if c.ShouldBindJSON(&in) != nil || !accountPassword(a.withHash(ctx, u), in.Password) {
		a.strike(c, strikeRootPass, "a wrong password for the root console")
		if err := a.auditChange(ctx, c, "root console refused", "users", u.ID, "A wrong password for the root console", nil, nil); err != nil {
			log.Printf("activity log: %v", err)
		}
		fail(c, 422, "Your password is not right")
		return
	}
	now := time.Now()
	if err := a.redis.Set(ctx, a.rootUnlockKey(c), now.Unix(), rootUnlockIdle).Err(); err != nil {
		fail(c, 503, "Could not open the root console; try again")
		return
	}
	if err := a.auditChange(ctx, c, "opened root console", "users", u.ID, u.Name+" opened the root console on "+deviceName(c.Request.UserAgent()), nil, nil); err != nil {
		log.Printf("activity log: %v", err)
	}
	ok(c, 200, "Root console open", gin.H{"unlocked": true, "until": now.Add(rootUnlockIdle).UTC()})
}

// lockRoot: DELETE /root/unlock closes the console on this session.
func (a *App) lockRoot(c *gin.Context) {
	_ = a.redis.Del(c.Request.Context(), a.rootUnlockKey(c)).Err()
	ok(c, 200, "Root console locked", gin.H{"unlocked": false})
}

// ----- accounts -----

// RootAccount is one account as the root console lists it: its owner, its companies, its team and its plan.
type RootAccount struct {
	ID           string        `json:"id"` // the owner's user ID
	Name         string        `json:"name"`
	Email        string        `json:"email"`
	Username     string        `json:"username"`
	Root         bool          `json:"root,omitempty"`
	AIFull       bool          `json:"aiFull,omitempty"`   // root let the owner use every model of AI insights (aiAccess)
	LiveRate     bool          `json:"liveRate,omitempty"` // root let the owner see live rates (liveRateAccess)
	StorageMB    int           `json:"storageMb,omitempty"`
	Active       bool          `json:"active"`
	CreatedAt    time.Time     `json:"createdAt"`
	DeleteAt     *time.Time    `json:"deleteAt,omitempty"`
	Companies    []RootCompany `json:"companies"`
	Team         []RootMember  `json:"team"`
	Subscription *Subscription `json:"subscription,omitempty"`
	Access       Access        `json:"access"`
}

type RootCompany struct {
	ID        string    `json:"id"`
	Name      string    `json:"name"`
	Slug      string    `json:"slug"`
	GSTIN     string    `json:"gstin"`
	City      string    `json:"city"`
	State     string    `json:"state"`
	Main      bool      `json:"main"`
	CreatedAt time.Time `json:"createdAt"`
	// Verified: the AnnexMart badge (annexmart.go); a root account's companies carry it always.
	Verified bool `json:"verified,omitempty"`
}

type RootMember struct {
	ID        string    `json:"id"`
	AIFull    bool      `json:"aiFull,omitempty"`
	LiveRate  bool      `json:"liveRate,omitempty"`
	Name      string    `json:"name"`
	Email     string    `json:"email"`
	Username  string    `json:"username"`
	Role      string    `json:"role"`
	Active    bool      `json:"active"`
	Company   string    `json:"company"`
	CreatedAt time.Time `json:"createdAt"`
}

// rootAccounts: GET /root/accounts?q=&filter=&limit=&offset=, every account on the server, newest first. q finds an
// account by its owner, a company (name, company ID, GSTIN) or a team member; filter is subscribed, free, ended,
// none, default or suspended.
func (a *App) rootAccounts(c *gin.Context) {
	limit, err := strconv.Atoi(c.DefaultQuery("limit", "50"))
	if err != nil || limit < 1 || limit > 500 {
		fail(c, 400, "Limit must be 1–500")
		return
	}
	offset, err := strconv.Atoi(c.DefaultQuery("offset", "0"))
	if err != nil || offset < 0 {
		fail(c, 400, "Offset must be 0 or more")
		return
	}
	filter := c.Query("filter")
	if !slices.Contains([]string{"", "subscribed", "free", "ended", "none", "default", "suspended"}, filter) {
		fail(c, 400, "Filter is subscribed, free, ended, none, default or suspended")
		return
	}
	accounts, err := a.readAccounts(c.Request.Context())
	if err != nil {
		dbError(c, err)
		return
	}
	q := strings.ToLower(strings.TrimSpace(c.Query("q")))
	now := time.Now()
	accounts = slices.DeleteFunc(accounts, func(x RootAccount) bool {
		if q != "" && !strings.Contains(accountText(x), q) {
			return true
		}
		live := x.Subscription != nil && x.Access.Source == "subscription"
		switch filter {
		case "subscribed":
			return !live
		case "free":
			return !live || !x.Subscription.Free
		case "ended":
			return x.Subscription == nil || x.Subscription.EndsAt == nil || x.Subscription.EndsAt.After(now)
		case "none":
			return x.Subscription != nil || x.Root
		case "default":
			return x.Access.Source != "default" && x.Access.Source != "open"
		case "suspended":
			return x.Access.Suspended == ""
		}
		return false
	})
	total := len(accounts)
	accounts = accounts[min(offset, total):min(offset+limit, total)]
	c.JSON(200, gin.H{"message": fmt.Sprintf("%d accounts", total), "data": accounts, "total": total})
}

// accountText is what q finds an account by, in lower case.
func accountText(x RootAccount) string {
	parts := []string{x.Name, x.Email, x.Username}
	for _, co := range x.Companies {
		parts = append(parts, co.Name, co.Slug, co.GSTIN, co.City)
	}
	for _, m := range x.Team {
		parts = append(parts, m.Name, m.Email, m.Username)
	}
	return strings.ToLower(strings.Join(parts, " "))
}

// readAccounts reads every account with its companies, team, subscription and access, newest first.
func (a *App) readAccounts(ctx context.Context) ([]RootAccount, error) {
	var users []User
	cur, err := a.db.Collection("users").Find(ctx, bson.M{}, options.Find().SetProjection(bson.M{"pwd_h": 0}).SetLimit(20000))
	if err != nil {
		return nil, err
	}
	if err = cur.All(ctx, &users); err != nil {
		return nil, err
	}
	var companies []Company
	cur, err = a.db.Collection("companies").Find(ctx, bson.M{}, options.Find().SetProjection(bson.M{"name": 1, "slug": 1, "gstin": 1, "city": 1, "state": 1, "own": 1, "c_at": 1}).SetLimit(20000))
	if err != nil {
		return nil, err
	}
	if err = cur.All(ctx, &companies); err != nil {
		return nil, err
	}
	var subs []Subscription
	cur, err = a.db.Collection("subscriptions").Find(ctx, bson.M{})
	if err != nil {
		return nil, err
	}
	if err = cur.All(ctx, &subs); err != nil {
		return nil, err
	}
	plans, err := a.readPlans(ctx)
	if err != nil {
		return nil, err
	}
	byCompany := map[string]Company{}
	for _, co := range companies {
		byCompany[co.ID] = co
	}
	bySub := map[string]*Subscription{}
	for i := range subs {
		bySub[subs[i].ID] = &subs[i]
	}
	byPlan := map[string]*Plan{}
	var dflt *Plan
	for i := range plans {
		byPlan[plans[i].ID] = &plans[i]
		if plans[i].Default {
			dflt = &plans[i]
		}
	}
	team := map[string][]User{}
	for _, u := range users {
		if u.Role != "owner" {
			team[u.TenantID] = append(team[u.TenantID], u)
		}
	}
	now := time.Now().UTC()
	out := []RootAccount{}
	for _, o := range users {
		if o.Role != "owner" {
			continue
		}
		x := RootAccount{ID: o.ID, Name: o.Name, Email: o.Email, Username: o.Username, Root: o.Root, AIFull: o.AIFull, LiveRate: o.LiveRate, StorageMB: o.StorageMB, Active: o.Active, CreatedAt: o.CreatedAt, DeleteAt: o.DeleteAt, Companies: []RootCompany{}, Team: []RootMember{}, Subscription: bySub[o.ID]}
		for _, tid := range firmIDs(o) {
			co, found := byCompany[tid]
			if !found {
				continue
			}
			x.Companies = append(x.Companies, RootCompany{ID: co.ID, Name: co.Name, Slug: co.Slug, GSTIN: co.GSTIN, City: co.City, State: co.State, Main: tid == o.TenantID, CreatedAt: co.CreatedAt, Verified: co.Verified || o.Root})
			for _, m := range team[tid] {
				x.Team = append(x.Team, RootMember{ID: m.ID, AIFull: m.AIFull, LiveRate: m.LiveRate, Name: m.Name, Email: m.Email, Username: m.Username, Role: m.Role, Active: m.Active, Company: co.Name, CreatedAt: m.CreatedAt})
			}
		}
		var plan *Plan
		if x.Subscription != nil {
			plan = byPlan[x.Subscription.Plan]
		}
		x.Access = accessFrom(o, x.Subscription, plan, dflt, now)
		out = append(out, x)
	}
	slices.SortFunc(out, func(p, q RootAccount) int { return q.CreatedAt.Compare(p.CreatedAt) })
	return out, nil
}

// rootOverview: GET /root/overview, the server in numbers.
func (a *App) rootOverview(c *gin.Context) {
	ctx := c.Request.Context()
	counts := gin.H{}
	now := time.Now().UTC()
	for name, q := range map[string]struct {
		coll   string
		filter bson.M
	}{
		"accounts":      {"users", bson.M{"role": "owner"}},
		"users":         {"users", bson.M{}},
		"activeUsers":   {"users", bson.M{"active": true}},
		"companies":     {"companies", bson.M{}},
		"plans":         {"plans", bson.M{}},
		"subscriptions": {"subscriptions", bson.M{"$or": bson.A{bson.M{"to": nil}, bson.M{"to": bson.M{"$gt": now}}}}},
		"free":          {"subscriptions", bson.M{"free": true, "$or": bson.A{bson.M{"to": nil}, bson.M{"to": bson.M{"$gt": now}}}}},
		"ended":         {"subscriptions", bson.M{"to": bson.M{"$lte": now}}},
		"suspended":     {"users", bson.M{"susp": bson.M{"$exists": true}}},
		"problems":      {"problems", bson.M{"status": bson.M{"$ne": "resolved"}}},
		"blocks":        {"blocked_devices", bson.M{"lift_at": nil, "$or": bson.A{bson.M{"until": nil}, bson.M{"until": bson.M{"$gt": now}}}}},
	} {
		n, err := a.db.Collection(q.coll).CountDocuments(ctx, q.filter)
		if err != nil {
			dbError(c, err)
			return
		}
		counts[name] = n
	}
	dflt, err := a.defaultPlan(ctx)
	if err != nil {
		dbError(c, err)
		return
	}
	counts["defaultPlan"] = ""
	if dflt != nil {
		counts["defaultPlan"] = dflt.Name
	}
	ok(c, 200, "AnnexOne", counts)
}

// rootAccount reads the owner a root console route names; root itself, and team members, are no account.
func (a *App) rootAccount(c *gin.Context) (User, bool) {
	var u User
	err := a.db.Collection("users").FindOne(c.Request.Context(), bson.M{"_id": c.Param("id"), "role": "owner"}, options.FindOne().SetProjection(bson.M{"pwd_h": 0})).Decode(&u)
	if errors.Is(err, docdb.ErrNoDocuments) {
		fail(c, 404, "No such account")
		return u, false
	}
	if err != nil {
		dbError(c, err)
		return u, false
	}
	if u.Root {
		fail(c, 409, "The root account has every feature, and cannot be suspended")
		return u, false
	}
	return u, true
}

// lastDay reads YYYY-MM-DD as the end of that day in India.
func lastDay(day string) (time.Time, error) {
	t, err := time.ParseInLocation("2006-01-02", day, time.FixedZone("IST", 19800))
	return t.AddDate(0, 0, 1).UTC(), err
}

// giveSubscription: PUT /root/accounts/:id/subscription {planId | full, free, endsAt (YYYY-MM-DD, the last day;
// blank: no end), note} puts an account on a plan, or gives it full access, paid or free of charge.
func (a *App) giveSubscription(c *gin.Context) {
	var in struct {
		PlanID string `json:"planId"`
		Full   bool   `json:"full"`
		Free   bool   `json:"free"`
		EndsAt string `json:"endsAt"`
		Note   string `json:"note"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid subscription", err)
		return
	}
	owner, found := a.rootAccount(c)
	if !found {
		return
	}
	ctx, now := c.Request.Context(), time.Now().UTC().Truncate(time.Millisecond)
	sub := Subscription{ID: owner.ID, Full: in.Full, Free: in.Free, From: now, Note: shortText(in.Note, 300), By: actor(c).Name, At: now}
	name := "Full access"
	if !in.Full {
		var p Plan
		if err := a.db.Collection("plans").FindOne(ctx, bson.M{"_id": in.PlanID}).Decode(&p); err != nil {
			if errors.Is(err, docdb.ErrNoDocuments) {
				fail(c, 400, "Choose a plan, or full access")
				return
			}
			dbError(c, err)
			return
		}
		if !p.Active {
			fail(c, 409, p.Name+" is turned off; turn it on in Plans to give it")
			return
		}
		sub.Plan, name = p.ID, p.Name
	}
	if in.EndsAt != "" {
		end, err := lastDay(in.EndsAt)
		if err != nil || !end.After(now) || end.After(now.AddDate(30, 0, 0)) {
			fail(c, 400, "The last day is a date from today, up to 30 years ahead, or blank for no end")
			return
		}
		sub.EndsAt = &end
	}
	var before *Subscription
	var old Subscription
	if a.db.Collection("subscriptions").FindOne(ctx, bson.M{"_id": owner.ID}).Decode(&old) == nil {
		before = &old
		// The same plan given again keeps when it started.
		if old.Plan == sub.Plan && old.Full == sub.Full {
			sub.From = old.From
		}
	}
	err := a.tx(ctx, func(ctx context.Context) error {
		if _, e := a.db.Collection("subscriptions").ReplaceOne(ctx, bson.M{"_id": owner.ID}, sub, options.Replace().SetUpsert(true)); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "gave subscription", "subscriptions", owner.ID, owner.Name+" · "+name, before, sub)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	a.accessChanged(ctx, owner.ID)
	text := "AnnexOne put your account on " + name
	if sub.Free {
		text += ", free of charge"
	}
	if sub.EndsAt != nil {
		text += ", until " + dayLabel(sub.EndsAt.Add(-time.Second))
	}
	a.notice(ctx, owner.TenantID, Notice{Kind: noticeAccount, Text: text, Link: "/settings?tab=account", From: "AnnexOne"}, false)
	ok(c, 200, owner.Name+" is on "+name, sub)
}

// endSubscription: DELETE /root/accounts/:id/subscription ends an account's subscription now: it goes to the default plan.
func (a *App) endSubscription(c *gin.Context) {
	owner, found := a.rootAccount(c)
	if !found {
		return
	}
	ctx := c.Request.Context()
	var old Subscription
	if err := a.db.Collection("subscriptions").FindOne(ctx, bson.M{"_id": owner.ID}).Decode(&old); err != nil {
		if errors.Is(err, docdb.ErrNoDocuments) {
			fail(c, 404, owner.Name+" has no subscription")
			return
		}
		dbError(c, err)
		return
	}
	err := a.tx(ctx, func(ctx context.Context) error {
		if _, e := a.db.Collection("subscriptions").DeleteOne(ctx, bson.M{"_id": owner.ID}); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "ended subscription", "subscriptions", owner.ID, owner.Name, old, nil)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	a.accessChanged(ctx, owner.ID)
	a.notice(ctx, owner.TenantID, Notice{Kind: noticeAccount, Text: "AnnexOne ended your account's subscription", Link: "/settings?tab=account", From: "AnnexOne"}, false)
	ok(c, 200, owner.Name+"'s subscription ended", nil)
}

// suspendAccount: POST /root/accounts/:id/suspend {suspend, reason} stops an account (every company, the whole team) or
// lets it work again. A suspended account signs in only to read why and report a problem.
func (a *App) suspendAccount(c *gin.Context) {
	var in struct {
		Suspend bool   `json:"suspend"`
		Reason  string `json:"reason"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid request", err)
		return
	}
	in.Reason = shortText(in.Reason, 200)
	if in.Suspend && len(in.Reason) < 3 {
		fail(c, 400, "Say why, in 3–200 characters: the account reads it")
		return
	}
	owner, found := a.rootAccount(c)
	if !found {
		return
	}
	ctx := c.Request.Context()
	update, action := bson.M{"$unset": bson.M{"susp": ""}}, "resumed account"
	if in.Suspend {
		update, action = bson.M{"$set": bson.M{"susp": Suspension{At: time.Now().UTC(), Why: in.Reason, By: actor(c).Name}}}, "suspended account"
	}
	err := a.tx(ctx, func(ctx context.Context) error {
		if _, e := a.db.Collection("users").UpdateOne(ctx, bson.M{"_id": owner.ID}, update); e != nil {
			return e
		}
		return a.auditChange(ctx, c, action, "users", owner.ID, owner.Name+map[bool]string{true: " · " + in.Reason, false: ""}[in.Suspend], map[string]any{"suspended": owner.Suspended != nil}, map[string]any{"suspended": in.Suspend, "reason": in.Reason})
	})
	if err != nil {
		operationError(c, err)
		return
	}
	a.forgetUser(ctx, owner.ID)
	a.accessChanged(ctx, owner.ID)
	if in.Suspend {
		// Every person of the account signs in again, to the page that says why.
		var ids []string
		if e := a.db.Collection("users").Distinct(ctx, "_id", bson.M{"tid": bson.M{"$in": firmIDs(owner)}}).Decode(&ids); e == nil {
			for _, id := range append(ids, owner.ID) {
				if e = a.endSessions(ctx, id, ""); e != nil {
					log.Printf("suspend: signing out %s failed: %v", id, e)
				}
			}
		}
		ok(c, 200, owner.Name+"'s account is suspended", nil)
		return
	}
	a.notice(ctx, owner.TenantID, Notice{Kind: noticeAccount, Text: "AnnexOne lifted the suspension of your account", Link: "/", From: "AnnexOne"}, false)
	ok(c, 200, owner.Name+"'s account works again", nil)
}

// togglePersonFlag sets or clears a root-controlled per-user capability flag (ai_full or live_rate).
func (a *App) togglePersonFlag(c *gin.Context, bsonKey, jsonKey, rootMsg, onAction, offAction, onMsg, offMsg string) {
	var in struct {
		On bool `json:"on"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid request", err)
		return
	}
	ctx := c.Request.Context()
	var u User
	err := a.db.Collection("users").FindOne(ctx, bson.M{"_id": c.Param("id")}, options.FindOne().SetProjection(bson.M{"name": 1, "tid": 1, "firms": 1, "root": 1, bsonKey: 1})).Decode(&u)
	if errors.Is(err, docdb.ErrNoDocuments) {
		fail(c, 404, "No such person")
		return
	}
	if err != nil {
		dbError(c, err)
		return
	}
	if u.Root {
		fail(c, 409, rootMsg)
		return
	}
	was := u.AIFull
	if bsonKey == "live_rate" {
		was = u.LiveRate
	}
	update, action := bson.M{"$unset": bson.M{bsonKey: ""}}, offAction
	if in.On {
		update, action = bson.M{"$set": bson.M{bsonKey: true}}, onAction
	}
	err = a.tx(ctx, func(ctx context.Context) error {
		if _, e := a.db.Collection("users").UpdateOne(ctx, bson.M{"_id": u.ID}, update); e != nil {
			return e
		}
		return a.auditChange(ctx, c, action, "users", u.ID, u.Name, map[string]any{jsonKey: was}, map[string]any{jsonKey: in.On})
	})
	if err != nil {
		operationError(c, err)
		return
	}
	a.forgetUser(ctx, u.ID)
	// Open pages of the person's companies read who they are again.
	for _, tid := range firmIDs(u) {
		a.changed(tid, "access", "")
	}
	if in.On {
		ok(c, 200, u.Name+" "+onMsg, nil)
		return
	}
	ok(c, 200, u.Name+" "+offMsg, nil)
}

// aiAccess: POST /root/people/:id/ai {on} lets one person, an owner or a member of a team, use every model of AI insights
// (the forecasts, patterns, reordering and the analytics engine), or takes it back: they see Statistics, Demand and
// Customers then. Root has every model always.
func (a *App) aiAccess(c *gin.Context) {
	a.togglePersonFlag(c, "ai_full", "aiFull", "The root account has every AI model always", "gave AI insights", "took back AI insights", "can use every model of AI insights", "sees Statistics, Demand and Customers")
}

// liveRateAccess: POST /root/people/:id/live-rate {on} lets one person see live rates (MCX and live bullion feeds), or
// takes it back. The root account always sees live rates without needing permission.
func (a *App) liveRateAccess(c *gin.Context) {
	a.togglePersonFlag(c, "live_rate", "liveRate", "The root account always has live rate access", "gave live rates", "took back live rates", "can now view live rates", "no longer has live rate access")
}

// setStorageLimit: PATCH /root/accounts/:id/storage {storageMb} sets an account's storage limit in MB
// (-1: unlimited, 0: use plan or default 200 MB). Root accounts always have unlimited storage.
func (a *App) setStorageLimit(c *gin.Context) {
	var in struct {
		StorageMB int `json:"storageMb"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid storage limit", err)
		return
	}
	if in.StorageMB < -1 || in.StorageMB > 1048576 {
		fail(c, 400, "Storage limit must be -1 (unlimited), 0 (plan default), or 1–1048576 MB")
		return
	}
	ctx := c.Request.Context()
	u, found := a.rootAccount(c)
	if !found {
		return
	}
	if u.Root {
		fail(c, 409, "The root account has unlimited storage always")
		return
	}
	var upd bson.M
	if in.StorageMB == 0 {
		upd = bson.M{"$unset": bson.M{"st_mb": ""}}
	} else {
		upd = bson.M{"$set": bson.M{"st_mb": in.StorageMB}}
	}
	err := a.tx(ctx, func(ctx context.Context) error {
		if _, e := a.db.Collection("users").UpdateOne(ctx, bson.M{"_id": u.ID}, upd); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "set storage limit", "users", u.ID, u.Name, map[string]any{"storageMb": u.StorageMB}, map[string]any{"storageMb": in.StorageMB})
	})
	if err != nil {
		operationError(c, err)
		return
	}
	a.forgetUser(ctx, u.ID)
	for _, tid := range firmIDs(u) {
		a.changed(tid, "access", "")
	}
	msg := fmt.Sprintf("%s storage limit set to plan/default (200 MB)", u.Name)
	if in.StorageMB < 0 {
		msg = u.Name + " given unlimited storage"
	} else if in.StorageMB > 0 {
		msg = fmt.Sprintf("%s storage limit set to %d MB", u.Name, in.StorageMB)
	}
	ok(c, 200, msg, gin.H{"storageMb": in.StorageMB})
}

// ----- plans -----

func (a *App) readPlans(ctx context.Context) ([]Plan, error) {
	cur, err := a.db.Collection("plans").Find(ctx, bson.M{}, options.Find().SetSort(bson.D{{Key: "price", Value: 1}, {Key: "name", Value: 1}}))
	if err != nil {
		return nil, err
	}
	plans := []Plan{}
	err = cur.All(ctx, &plans)
	return plans, err
}

// listPlans: GET /root/plans, every plan with how many accounts are on it now, and the features a plan can open.
func (a *App) listPlans(c *gin.Context) {
	ctx := c.Request.Context()
	plans, err := a.readPlans(ctx)
	if err != nil {
		dbError(c, err)
		return
	}
	now := time.Now().UTC()
	cur, err := a.db.Collection("subscriptions").Aggregate(ctx, docdb.Pipeline{
		{{Key: "$match", Value: bson.M{"plan": bson.M{"$gt": ""}, "$or": bson.A{bson.M{"to": nil}, bson.M{"to": bson.M{"$gt": now}}}}}},
		{{Key: "$group", Value: bson.M{"_id": "$plan", "n": bson.M{"$sum": 1}}}},
	})
	if err != nil {
		dbError(c, err)
		return
	}
	var groups []struct {
		ID string `bson:"_id"`
		N  int64  `bson:"n"`
	}
	if err = cur.All(ctx, &groups); err != nil {
		dbError(c, err)
		return
	}
	on := map[string]int64{}
	for _, g := range groups {
		on[g.ID] = g.N
	}
	ok(c, 200, fmt.Sprintf("%d plans", len(plans)), gin.H{"plans": plans, "accounts": on, "features": featureList, "maxCompanies": maxFirms})
}

// cleanPlan tidies and checks a plan; the message says what to fix.
func cleanPlan(p *Plan) string {
	p.Name, p.About = strings.Join(strings.Fields(p.Name), " "), strings.TrimSpace(p.About)
	keep := []string{}
	for _, f := range featureList {
		if slices.Contains(p.Features, f.Key) {
			keep = append(keep, f.Key)
		}
	}
	for _, f := range p.Features {
		if !knownFeature(f) {
			return "Unknown feature " + shortText(f, 30)
		}
	}
	p.Features = keep
	switch {
	case len([]rune(p.Name)) < 2 || len([]rune(p.Name)) > 60:
		return "A plan's name is 2–60 characters"
	case len(p.About) > 300:
		return "Its description is up to 300 characters"
	case p.PricePaise < 0 || p.PricePaise > 100_000_000_00:
		return "The price is ₹0 to ₹10 crore"
	case p.Days < 0 || p.Days > 3660:
		return "A plan runs 1–3,660 days, or 0 for no end"
	case p.MaxUsers < 0 || p.MaxUsers > 1000:
		return "Team members are 0 (any number) to 1,000"
	case p.MaxFirms < 0 || p.MaxFirms > maxFirms:
		return fmt.Sprintf("Companies are 0 (up to %d) to %d", maxFirms, maxFirms)
	case p.Default && !p.Active:
		return "The default plan must be on"
	}
	return ""
}

// savePlan: POST /root/plans makes a plan, PATCH /root/plans/:id changes one. Marking it default takes that from the
// plan that had it.
func (a *App) savePlan(c *gin.Context) {
	var in Plan
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid plan", err)
		return
	}
	if msg := cleanPlan(&in); msg != "" {
		fail(c, 400, msg)
		return
	}
	ctx, now := c.Request.Context(), time.Now().UTC().Truncate(time.Millisecond)
	plans, err := a.readPlans(ctx)
	if err != nil {
		dbError(c, err)
		return
	}
	id := c.Param("id")
	var before *Plan
	if id != "" {
		i := slices.IndexFunc(plans, func(p Plan) bool { return p.ID == id })
		if i < 0 {
			fail(c, 404, "No such plan")
			return
		}
		before = &plans[i]
		in.ID, in.CreatedAt = id, before.CreatedAt
	} else {
		in.ID, in.CreatedAt = uuid.NewString(), now
	}
	in.UpdatedAt = now
	if slices.ContainsFunc(plans, func(p Plan) bool { return p.ID != in.ID && strings.EqualFold(p.Name, in.Name) }) {
		fail(c, 409, "Another plan is called "+in.Name)
		return
	}
	err = a.tx(ctx, func(ctx context.Context) error {
		if in.Default {
			if _, e := a.db.Collection("plans").UpdateMany(ctx, bson.M{"dflt": true, "_id": bson.M{"$ne": in.ID}}, bson.M{"$unset": bson.M{"dflt": ""}}); e != nil {
				return e
			}
		}
		if _, e := a.db.Collection("plans").ReplaceOne(ctx, bson.M{"_id": in.ID}, in, options.Replace().SetUpsert(true)); e != nil {
			return e
		}
		return a.auditChange(ctx, c, map[bool]string{true: "updated plan", false: "created plan"}[before != nil], "plans", in.ID, in.Name, before, in)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	a.forgetAllAccess(ctx)
	ok(c, map[bool]int{true: 200, false: 201}[before != nil], in.Name+" saved", in)
}

// deletePlan: DELETE /root/plans/:id, only while no live subscription is on it (an ended one goes to the default).
func (a *App) deletePlan(c *gin.Context) {
	ctx := c.Request.Context()
	var p Plan
	if err := a.db.Collection("plans").FindOne(ctx, bson.M{"_id": c.Param("id")}).Decode(&p); err != nil {
		if errors.Is(err, docdb.ErrNoDocuments) {
			fail(c, 404, "No such plan")
			return
		}
		dbError(c, err)
		return
	}
	now := time.Now().UTC()
	n, err := a.db.Collection("subscriptions").CountDocuments(ctx, bson.M{"plan": p.ID, "$or": bson.A{bson.M{"to": nil}, bson.M{"to": bson.M{"$gt": now}}}})
	if err != nil {
		dbError(c, err)
		return
	}
	if n > 0 {
		fail(c, 409, fmt.Sprintf("%d account%s on %s. Move them to another plan first, or turn it off so nobody new gets it.", n, map[bool]string{true: " is", false: "s are"}[n == 1], p.Name))
		return
	}
	err = a.tx(ctx, func(ctx context.Context) error {
		if _, e := a.db.Collection("plans").DeleteOne(ctx, bson.M{"_id": p.ID}); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "deleted plan", "plans", p.ID, p.Name, p, nil)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	a.forgetAllAccess(ctx)
	ok(c, 200, p.Name+" deleted", nil)
}
