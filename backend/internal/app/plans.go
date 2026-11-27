package app

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"log"
	"slices"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// Subscription plans. The root account (account.go) makes plans in its root console (root.go), each opening some of
// AnnexOne's features (featureList) with limits on team members and companies, and gives an account one: for a time
// or for good, paid or free of charge, or full access to everything. An account is its owner's: every company it runs
// and its whole team share the owner's plan. Without a live subscription an account is on the default plan; while no
// plan is marked default, it keeps every feature, as before plans existed.
//
// The server alone decides: entitled (below) runs on every signed-in call and refuses a feature the plan does not open,
// whatever a page shows or sends. The app only hides what the plan leaves out (the access every sign-in reply carries),
// so nobody is offered what would be refused.

// Feature is one part of AnnexOne a plan can open.
type Feature struct {
	Key   string `json:"key"`
	Label string `json:"label"`
	Group string `json:"group"`
	About string `json:"about"`
}

// featureList is every feature a plan can open, in the order the root console lists them. Customers, products, metal
// stock, settlements, settings, devices, search and the account itself are in every plan.
var featureList = []Feature{
	{"invoices", "Invoices", "Sales", "Wholesale invoices, issuing them and turning estimates into them"},
	{"retail", "Retail invoices", "Sales", "Counter bills and the payments taken on them"},
	{"estimates", "Estimates", "Sales", "Quotes that become invoices"},
	{"payments", "Payments", "Sales", "Cash, fine and fine-cut payments"},
	{"orders", "Orders", "Sales", "Customer orders to make or deliver"},
	{"racks", "Racks", "Inventory", "What sits on each rack, low rack alerts"},
	{"processes", "Processes", "Inventory", "Making steps on products and jobs for customers"},
	{"marginer", "Cost marginer", "Inventory", "Product cost estimates and employee costs"},
	{"expenses", "Expenses & Incomes", "Finance", "What the business spends and takes in"},
	{"reminders", "Annex Reminder", "Finance", "Salaries, vendor bills and payments due"},
	{"work", "Employees and works", "Work", "Workers, work given out and work payments"},
	{"aes", "Annex Ecosystem", "Online", "Invoices between companies on AnnexOne"},
	{"links", "Links", "Online", "Shopping and customer links, and the web orders they bring"},
	{"care", "Customer care", "Online", "Reports from customers and the safety report"},
	{"ai", "AI insights", "Insights", "Forecasts, reorders and customer scores"},
	{"scanner", "Phone scanner", "Insights", "Scanning products with a phone"},
	{"printing", "AnnexOne Desktop", "Workspace", "Signing a Windows PC in to AnnexOne Desktop, its print queue and printers"},
	// AnnexOne Desktop's parts (desktopParts): each also needs AnnexOne Desktop itself.
	{"instant", "Instant Print", "Workspace", "Bills, statements and labels sent to AnnexOne Desktop, printed at once without a dialog"},
	{"layouts", "Print layouts", "Workspace", "Creating and changing print layouts in AnnexOne Desktop's designer"},
	{"scale", "Weighing scale", "Workspace", "A weighing scale on AnnexOne Desktop's COM port, read into forms"},
	{"barcode", "Barcode scanner", "Workspace", "A barcode scanner on AnnexOne Desktop's COM port, read into forms"},
	{"team", "Team members", "Workspace", "People besides the owner who sign in"},
	{"firms", "More companies", "Workspace", "Registering more companies on one account"},
}

func knownFeature(key string) bool {
	return slices.ContainsFunc(featureList, func(f Feature) bool { return f.Key == key })
}

func featureLabel(key string) string {
	if i := slices.IndexFunc(featureList, func(f Feature) bool { return f.Key == key }); i >= 0 {
		return featureList[i].Label
	}
	return key
}

// Plan is one subscription plan (root console → Plans).
type Plan struct {
	ID         string   `bson:"_id,omitempty" json:"id"`
	Name       string   `bson:"name,omitempty" json:"name"`
	About      string   `bson:"about,omitempty" json:"about"`
	PricePaise int64    `bson:"price,omitempty" json:"pricePaise"`
	Days       int      `bson:"days,omitempty" json:"days"` // how long one subscription runs; 0: no end
	Features   []string `bson:"feat" json:"features"`
	MaxUsers   int      `bson:"m_usr,omitempty" json:"maxUsers"`      // active team members besides the owner; 0: any
	MaxFirms   int      `bson:"m_firm,omitempty" json:"maxCompanies"` // companies, the registered one too; 0: up to maxFirms
	// Sites the account can build in AnnexOne Desktop's site builder (sites.go); 0: defaultSites. Root builds any number.
	MaxSites int `bson:"m_site,omitempty" json:"maxSites"`
	// Default: accounts without a live subscription (new sign-ups, ended subscriptions) are on it. One plan at most.
	Default bool `bson:"dflt,omitempty" json:"default"`
	// Active: it can be given. A plan turned off stays on the accounts that have it until their subscription ends.
	Active    bool      `bson:"on,omitempty" json:"active"`
	CreatedAt time.Time `bson:"c_at,omitempty" json:"createdAt"`
	UpdatedAt time.Time `bson:"u_at,omitempty" json:"updatedAt"`
}

// Subscription is the plan root gave one account. Its ID is the account owner's user ID, so an account has one.
type Subscription struct {
	ID     string     `bson:"_id,omitempty" json:"accountId"`
	Plan   string     `bson:"plan,omitempty" json:"planId"`
	Full   bool       `bson:"full,omitempty" json:"full"` // every feature with no limits, without a plan
	Free   bool       `bson:"free,omitempty" json:"free"` // given free of charge
	From   time.Time  `bson:"from,omitempty" json:"startsAt"`
	EndsAt *time.Time `bson:"to,omitempty" json:"endsAt,omitempty"` // nil: no end
	Note   string     `bson:"note,omitempty" json:"note"`
	By     string     `bson:"by,omitempty" json:"by"`
	At     time.Time  `bson:"at,omitempty" json:"updatedAt"`
}

// Suspension: root stopped an account; it signs in only to read why and report a problem.
type Suspension struct {
	At  time.Time `bson:"at"`
	Why string    `bson:"why"`
	By  string    `bson:"by"`
}

// Access is what an account may use now. Every sign-in reply carries it, for the app to hide what it leaves out, and
// entitled checks every signed-in call against it.
type Access struct {
	Plan      string     `json:"plan"`             // the plan's name, or Full access, Every feature or Root
	PlanID    string     `json:"planId,omitempty"` // blank for full access
	Full      bool       `json:"full"`             // every feature, no limits
	Features  []string   `json:"features"`         // what it opens when not full
	MaxUsers  int        `json:"maxUsers,omitempty"`
	MaxFirms  int        `json:"maxCompanies,omitempty"`
	MaxSites  int        `json:"maxSites,omitempty"` // -1: any number (root)
	EndsAt    *time.Time `json:"endsAt,omitempty"`
	Free      bool       `json:"free,omitempty"`
	Source    string     `json:"source"`              // root, subscription, default or open (no default plan)
	Ended     *time.Time `json:"ended,omitempty"`     // a subscription that ended, now on the default
	Suspended string     `json:"suspended,omitempty"` // why root suspended the account
}

// desktopParts are the features of AnnexOne Desktop a plan opens one by one (2026-11-23); each also needs "printing",
// the app itself. Plans that had "printing" before were given all four once (desktopPartsOnce), so nothing they used
// closed.
var desktopParts = []string{"instant", "layouts", "scale", "barcode"}

// has: the access opens feature f ("" is in every plan).
func (x Access) has(f string) bool {
	if f == "" {
		return true
	}
	if (f == "printing" || slices.Contains(desktopParts, f)) && (x.Free || strings.EqualFold(x.Plan, "free")) {
		return false
	}
	if slices.Contains(desktopParts, f) && !x.has("printing") {
		return false
	}
	return x.Full || slices.Contains(x.Features, f)
}

// desktopPlan is what AnnexOne Desktop is told of the plan (printer.go: sign-in, me, switching company), to show what it
// opens and lock the rest: the plan's name and each of its parts.
func desktopPlan(x Access) gin.H {
	out := gin.H{"name": x.Plan, "full": x.Full, "desktop": x.has("printing")}
	for _, f := range desktopParts {
		out[f] = x.has(f)
	}
	// The site builder (sites.go) makes sites for Links, up to maxSites of them (-1: any number).
	out["sites"], out["maxSites"] = x.has("links"), x.MaxSites
	return out
}

// desktopPartsOnce gives every plan that opened AnnexOne Desktop before its parts were split the four parts, once
// (marked in meta), so their accounts keep Instant Print, layouts, the scale and the scanner.
func (a *App) desktopPartsOnce(ctx context.Context) {
	meta := a.db.Collection("meta")
	if n, err := meta.CountDocuments(ctx, bson.M{"_id": "plans-desktop-parts"}); err != nil || n > 0 {
		return
	}
	res, err := a.db.Collection("plans").UpdateMany(ctx, bson.M{"feat": "printing"}, bson.M{"$addToSet": bson.M{"feat": bson.M{"$each": desktopParts}}})
	if err != nil {
		log.Printf("plans: giving AnnexOne Desktop's parts to its plans failed: %v", err)
		return
	}
	if _, err = meta.InsertOne(ctx, bson.M{"_id": "plans-desktop-parts", "at": time.Now().UTC(), "plans": res.ModifiedCount}); err != nil {
		log.Printf("plans: marking AnnexOne Desktop's parts given failed: %v", err)
	}
	if res.ModifiedCount > 0 {
		log.Printf("plans: %d plans with AnnexOne Desktop got Instant Print, Print layouts, Weighing scale and Barcode scanner", res.ModifiedCount)
	}
}

func planAccess(p Plan) Access {
	return Access{Plan: p.Name, PlanID: p.ID, Features: p.Features, MaxUsers: p.MaxUsers, MaxFirms: p.MaxFirms, MaxSites: p.MaxSites}
}

// accessFrom works out an account's access from its owner, its subscription and that subscription's plan (nil when
// none, or deleted) and the default plan (nil when none) at now.
func accessFrom(owner User, sub *Subscription, plan, dflt *Plan, now time.Time) Access {
	var x Access
	switch {
	case owner.Root:
		return Access{Plan: "Root", Full: true, Source: "root", MaxSites: -1}
	case sub != nil && (sub.EndsAt == nil || sub.EndsAt.After(now)) && (sub.Full || plan != nil):
		x = Access{Plan: "Full access", Full: true}
		if !sub.Full {
			x = planAccess(*plan)
		}
		x.Source, x.EndsAt, x.Free = "subscription", sub.EndsAt, sub.Free
	case dflt != nil:
		x = planAccess(*dflt)
		x.Source = "default"
	default:
		x = Access{Plan: "Every feature", Full: true, Source: "open"}
	}
	if x.MaxSites == 0 {
		x.MaxSites = defaultSites // full access still builds the usual number of sites; only root builds more
	}
	if x.Source != "subscription" && sub != nil && sub.EndsAt != nil && !sub.EndsAt.After(now) {
		x.Ended = sub.EndsAt
	}
	if owner.Suspended != nil {
		x.Suspended = cmpOr(owner.Suspended.Why, "suspended")
	}
	return x
}

// accessTTL is how long Redis keeps an account's access. Every change forgets it at once: root's to one account
// (accessChanged) and to a plan (forgetAllAccess), and a subscription's end shortens it (accessFor). It was 30 seconds,
// so every company in use read its owner, subscription and plans again twice a minute: with thousands signed in, most
// of the API's work.
const accessTTL = 10 * time.Minute

func (a *App) accessKey(tid string) string { return "annexprime:" + a.cfg.Database + ":access:" + tid }

// accessFor is the access of the account that runs company tid, from Redis for a few seconds after each read, and
// never past the end of a subscription.
func (a *App) accessFor(ctx context.Context, tid string) (Access, error) {
	key := a.accessKey(tid)
	raw, hot := a.hotAccess.get(key)
	var err error
	if !hot {
		raw, err = a.redis.Get(ctx, key).Bytes()
	}
	if err == nil {
		var x Access
		if json.Unmarshal(raw, &x) == nil && (x.EndsAt == nil || x.EndsAt.After(time.Now())) {
			if !hot {
				a.hotAccess.put(key, raw)
			}
			return x, nil
		}
	}
	x, err := a.readAccess(ctx, tid)
	if err != nil {
		return Access{}, err
	}
	ttl := accessTTL
	if x.EndsAt != nil {
		ttl = min(ttl, max(time.Until(*x.EndsAt), time.Second))
	}
	if raw, e := json.Marshal(x); e == nil {
		_ = a.redis.Set(ctx, key, raw, ttl).Err()
		a.hotAccess.put(key, raw)
	}
	return x, nil
}

// readAccess reads the access of the account that runs company tid from MongoDB.
func (a *App) readAccess(ctx context.Context, tid string) (Access, error) {
	ownerID, err := a.ownerOf(ctx, tid)
	if err != nil && !errors.Is(err, mongo.ErrNoDocuments) {
		return Access{}, err
	}
	var owner User
	if ownerID != "" {
		if err = a.db.Collection("users").FindOne(ctx, bson.M{"_id": ownerID}, options.FindOne().SetProjection(bson.M{"root": 1, "susp": 1})).Decode(&owner); err != nil && !errors.Is(err, mongo.ErrNoDocuments) {
			return Access{}, err
		}
	}
	var sub *Subscription
	var plan *Plan
	if ownerID != "" && !owner.Root {
		var s Subscription
		switch err = a.db.Collection("subscriptions").FindOne(ctx, bson.M{"_id": ownerID}).Decode(&s); {
		case err == nil:
			sub = &s
			if s.Plan != "" {
				var p Plan
				if e := a.db.Collection("plans").FindOne(ctx, bson.M{"_id": s.Plan}).Decode(&p); e == nil {
					plan = &p
				} else if !errors.Is(e, mongo.ErrNoDocuments) {
					return Access{}, e
				}
			}
		case !errors.Is(err, mongo.ErrNoDocuments):
			return Access{}, err
		}
	}
	dflt, err := a.defaultPlan(ctx)
	if err != nil {
		return Access{}, err
	}
	return accessFrom(owner, sub, plan, dflt, time.Now().UTC()), nil
}

// defaultPlan is the plan accounts without a live subscription are on, or nil when root marked none.
// It is the same for every account, so it is kept here for a minute; a plan saved or deleted forgets it (forgetAllAccess).
func (a *App) defaultPlan(ctx context.Context) (*Plan, error) {
	a.dfltMu.Lock()
	if time.Since(a.dfltAt) < time.Minute {
		p := a.dflt
		a.dfltMu.Unlock()
		return p, nil
	}
	a.dfltMu.Unlock()
	var p Plan
	err := a.db.Collection("plans").FindOne(ctx, bson.M{"dflt": true}).Decode(&p)
	var found *Plan
	switch {
	case err == nil:
		found = &p
	case !errors.Is(err, mongo.ErrNoDocuments):
		return nil, err
	}
	a.dfltMu.Lock()
	a.dflt, a.dfltAt = found, time.Now()
	a.dfltMu.Unlock()
	return found, nil
}

// ownerOf is the user ID of the account that runs company tid: a firm names its owner, a registered company is its
// owner's own.
func (a *App) ownerOf(ctx context.Context, tid string) (string, error) {
	var co Company
	if err := a.db.Collection("companies").FindOne(ctx, bson.M{"_id": tid}, options.FindOne().SetProjection(bson.M{"own": 1})).Decode(&co); err != nil {
		return "", err
	}
	if co.Owner != "" {
		return co.Owner, nil
	}
	var u User
	err := a.db.Collection("users").FindOne(ctx, bson.M{"tid": tid, "role": "owner"}, options.FindOne().SetProjection(bson.M{"_id": 1})).Decode(&u)
	return u.ID, err
}

// accessChanged forgets the access of every company an account runs and tells their open pages, which reload with it.
func (a *App) accessChanged(ctx context.Context, ownerID string) {
	var owner User
	if err := a.db.Collection("users").FindOne(ctx, bson.M{"_id": ownerID}, options.FindOne().SetProjection(bson.M{"tid": 1, "firms": 1})).Decode(&owner); err != nil {
		log.Printf("plans: reading account %s failed: %v", ownerID, err)
		return
	}
	keys := []string{}
	for _, tid := range firmIDs(owner) {
		keys = append(keys, a.accessKey(tid))
	}
	a.hotAccess.forget(keys...)
	_ = a.redis.Del(context.WithoutCancel(ctx), keys...).Err()
	for _, tid := range firmIDs(owner) {
		a.changed(tid, "access", "")
	}
}

// forgetAllAccess drops every account's access from Redis after a plan changes, so it applies at once.
func (a *App) forgetAllAccess(ctx context.Context) {
	ctx = context.WithoutCancel(ctx)
	a.hotAccess.clear()
	a.dfltMu.Lock()
	a.dfltAt = time.Time{}
	a.dfltMu.Unlock()
	iter := a.redis.Scan(ctx, 0, a.accessKey("*"), 500).Iterator()
	keys := []string{}
	for iter.Next(ctx) {
		keys = append(keys, iter.Val())
	}
	if len(keys) > 0 {
		_ = a.redis.Del(ctx, keys...).Err()
	}
}

// accessReply is the access a sign-in reply carries; nil when it cannot be read now (the server still checks every call).
func (a *App) accessReply(ctx context.Context, tid string) any {
	x, err := a.accessFor(ctx, tid)
	if err != nil {
		log.Printf("plans: reading the access of %s failed: %v", tid, err)
		return nil
	}
	return x
}

// kindFeatures: the feature each kind of record needs; customers, products and metal stock need none.
var kindFeatures = map[string]string{"invoices": "invoices", "retail": "retail", "estimates": "estimates", "payments": "payments", "orders": "orders",
	"racks": "racks", "expenses": "expenses", "employees": "work", "works": "work", "wages": "work"}

// routeFeatures: the feature a route needs, by its path; the first that matches says. exact matches that route alone,
// else every route under it; method blank is any.
var routeFeatures = []struct {
	method, route, feature string
	exact                  bool
}{
	{"", "/api/reminders", "reminders", false},
	{"", "/api/planner", "reminders", false},
	{"", "/api/aes", "aes", false},
	{"", "/api/links", "links", false},
	{"", "/api/paylinks", "links", false},
	{"", "/api/payouts", "links", false},
	{"", "/api/link-comments", "links", false},
	{"", "/api/web-orders", "links", false},
	// Sites (sites.go): the templates links pick, and AnnexOne Desktop's site builder uploading them.
	{"", "/api/sites", "links", false},
	{"", "/api/desktop/sites", "links", false},
	{"", "/api/care", "care", false},
	{"", "/api/ai/works", "work", true},
	{"", "/api/ai", "ai", false},
	{"", "/api/scan/", "scanner", false},
	// AnnexOne Desktop's parts before the app itself; a scale or scanner reading is checked by its kind (printerDeviceInput).
	{"POST", "/api/printing/jobs", "instant", true},
	{"POST", "/api/desktop/layouts", "layouts", true},
	{"PUT", "/api/desktop/layouts/:id", "layouts", true},
	{"DELETE", "/api/desktop/layouts/:id", "layouts", true},
	{"", "/api/printing/", "printing", false},
	{"", "/api/desktop/", "printing", false},
	{"POST", "/api/team", "team", true},
	{"POST", "/api/firms", "firms", true},
}

// featureOf is the feature a request needs, from its route; "" for what every plan has.
func featureOf(c *gin.Context) string {
	route, method := asDesktop(c.FullPath()), c.Request.Method
	if strings.HasPrefix(route, "/api/records/:kind") {
		switch {
		case strings.Contains(route, "/processes"):
			return "processes"
		case strings.HasSuffix(route, "/marginers"), strings.HasSuffix(route, "/costs"):
			return "marginer"
		}
		return kindFeatures[c.Param("kind")]
	}
	for _, r := range routeFeatures {
		if (r.method == "" || r.method == method) && (route == r.route || (!r.exact && strings.HasPrefix(route, r.route))) {
			return r.feature
		}
	}
	return ""
}

// suspendedMay: what a suspended account still opens, to read why and report a problem.
func suspendedMay(route string) bool {
	return route == "/api/auth/me" || route == "/api/auth/logout" || route == "/api/live" || strings.HasPrefix(route, "/api/problems") || strings.HasPrefix(route, "/api/account") || strings.HasPrefix(route, "/api/devices")
}

// entitled lets a signed-in call through only when the account's plan opens the feature its route needs and root has
// not suspended the account. It reads the access once a request and keeps it for the handlers' limits (accessOf).
func (a *App) entitled(c *gin.Context) {
	x, err := a.accessFor(c.Request.Context(), tenant(c))
	if err != nil {
		log.Printf("request %s: reading the plan failed: %v", c.Writer.Header().Get("X-Request-ID"), err)
		fail(c, 503, "Could not check your plan; try again in a moment")
		return
	}
	c.Set("access", x)
	route := c.FullPath()
	if x.Suspended != "" && !suspendedMay(route) {
		fail(c, 423, "AnnexOne suspended this account: "+x.Suspended+". Report a problem from Customer care, or contact AnnexOne.")
		return
	}
	if f := featureOf(c); !x.has(f) {
		if (f == "printing" || isDesktop(route)) && (x.Free || strings.EqualFold(x.Plan, "free")) {
			fail(c, 402, "Free plan accounts cannot use AnnexOne Desktop. Please upgrade to a paid plan.")
			return
		}
		fail(c, 402, "Your plan ("+x.Plan+") does not include "+featureLabel(f)+". Ask AnnexOne to change your plan.")
		return
	}
	c.Next()
}

// accessOf is the access entitled read for this request, or reads it.
func (a *App) accessOf(c *gin.Context) (Access, error) {
	if x, found := c.Get("access"); found {
		return x.(Access), nil
	}
	return a.accessFor(c.Request.Context(), tenant(c))
}

// roomForMember refuses one more active team member past the plan's limit, counted over every company of the account.
func (a *App) roomForMember(c *gin.Context) bool {
	x, err := a.accessOf(c)
	if err != nil {
		dbError(c, err)
		return false
	}
	if x.Full || x.MaxUsers <= 0 {
		return true
	}
	ctx := c.Request.Context()
	ownerID, err := a.ownerOf(ctx, tenant(c))
	if err != nil {
		dbError(c, err)
		return false
	}
	var owner User
	if err = a.db.Collection("users").FindOne(ctx, bson.M{"_id": ownerID}, options.FindOne().SetProjection(bson.M{"tid": 1, "firms": 1})).Decode(&owner); err != nil {
		dbError(c, err)
		return false
	}
	n, err := a.db.Collection("users").CountDocuments(ctx, bson.M{"tid": bson.M{"$in": firmIDs(owner)}, "role": bson.M{"$ne": "owner"}, "active": true})
	if err != nil {
		dbError(c, err)
		return false
	}
	if n >= int64(x.MaxUsers) {
		fail(c, 402, fmt.Sprintf("Your plan (%s) has room for %d team member%s besides the owner. Ask AnnexOne to change your plan, or turn off someone who left.", x.Plan, x.MaxUsers, map[bool]string{true: "", false: "s"}[x.MaxUsers == 1]))
		return false
	}
	return true
}

// roomForFirm refuses one more company past the plan's limit; have is how many the account runs now.
func (a *App) roomForFirm(c *gin.Context, have int) bool {
	x, err := a.accessOf(c)
	if err != nil {
		dbError(c, err)
		return false
	}
	if !x.Full && x.MaxFirms > 0 && have >= x.MaxFirms {
		fail(c, 402, fmt.Sprintf("Your plan (%s) runs up to %d compan%s. Ask AnnexOne to change your plan.", x.Plan, x.MaxFirms, map[bool]string{true: "y", false: "ies"}[x.MaxFirms == 1]))
		return false
	}
	return true
}

// companyHas: the account that runs company tid may use feature f now (a public link's company, a printing computer's).
func (a *App) companyHas(ctx context.Context, tid, f string) (bool, error) {
	x, err := a.accessFor(ctx, tid)
	if err != nil {
		return false, err
	}
	if f == "printing" && (x.Free || strings.EqualFold(x.Plan, "free")) {
		return false, nil
	}
	return x.Suspended == "" && x.has(f), nil
}
