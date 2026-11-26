package app

import (
	"cmp"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"log"
	"net"
	"net/http"
	"regexp"
	"slices"
	"strings"
	"time"
	"unicode"
	"unicode/utf8"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"github.com/redis/go-redis/v9"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
	"golang.org/x/crypto/bcrypt"
)

// Links are pages people outside the company open. A shopping link shows chosen products and takes orders; a
// customer link shows one customer their account behind a user ID and password.
//
// Everything public is built from a whitelist: a product passes through shownProduct and a bill through
// sharedCopy, so what the business hides never leaves the server. A link's end time and pause are checked on
// every request, and a visitor's session is a Redis entry of its own, never a team session. An order waits
// in web_orders until the team accepts it, so a stranger's form changes no customer, stock or balance.

const (
	linkSessionTTL  = 2 * time.Hour
	linkCookie      = "annexprime_link"
	maxLinkProducts = 500
	maxWebLines     = 50
	maxWebOrders    = 300 // a day on one link, so a script cannot bury the real orders
	maxAccountDocs  = 1000
	sellingDays     = 365 // Top selling counts the bills of the last year, Trending those of the last 30 days
	trendingDays    = 30
	topPlaces       = 12 // how many products each names
)

// linkFields are what a shopping link can show of a product; its category always shows, as a shop is laid out by
// category. A product's purchase rate, racks, minimums and stock groups are not among them and cannot be chosen.
var linkFields = []string{"photos", "code", "category", "group", "purity", "available", "weight", "touches", "rate", "wastage", "hsn", "tax", "notes"}

// retailFields are what a retail link can show: no weight, touch, rate or wastage, as it sells at a price a piece.
var retailFields = []string{"photos", "code", "category", "group", "purity", "available", "hsn", "notes"}

// Shopping link kinds (Link.Kind) and how a retail order is paid (Link.Pay).
const (
	Retail    = "retail"
	Wholesale = "wholesale"
	PayOnline = "online"
	PayBoth   = "both"
	PayLater  = "later"
	// An online order waits this long for its payment while it holds stock, and can be paid this long at all.
	unpaidHold = 30 * time.Minute
	unpaidLife = 24 * time.Hour
)

// kindOf is a shopping link's kind; links saved before kinds are wholesale.
func (l Link) kindOf() string {
	if l.Kind == Retail {
		return Retail
	}
	return Wholesale
}

// fieldsFor is what a link of this kind can show.
func fieldsFor(kind string) []string {
	if kind == Retail {
		return retailFields
	}
	return linkFields
}

// shownFields are what a link shows, of what links can show now: "calls", which links saved before calls were
// removed may hold, shows nothing.
func shownFields(show []string, kind string) []string {
	out := slices.DeleteFunc(slices.Clone(show), func(f string) bool { return !slices.Contains(fieldsFor(kind), f) })
	if !slices.Contains(out, "category") {
		out = append(out, "category")
	}
	return out
}

// tokenPattern is a link token or tracking code: 128 random bits.
var tokenPattern = regexp.MustCompile(`^[0-9a-f]{32}$`)

func newToken() string { return randomToken()[:32] }

// reservedSlugs are names a shop cannot take as its own web address: the site's own and common service names.
var reservedSlugs = []string{"www", "api", "app", "admin", "mail", "smtp", "ftp", "help", "care", "support", "status", "static", "assets", "cdn", "dev", "test", "staging", masterLabel}

// validSlug: a shop's own web address is one DNS label of 3–40 lowercase letters, numbers and single hyphens.
func validSlug(s string) bool { return len(s) >= 3 && len(s) <= 40 && slugPattern.MatchString(s) }

// linkFilter finds a link by its token, or a shopping link by its own web address; nil for anything else.
func linkFilter(key string) bson.M {
	switch {
	case tokenPattern.MatchString(key):
		return bson.M{"tok": key}
	case validSlug(key):
		return bson.M{"site": key}
	}
	return nil
}

// hostSlug is the shopping link a host such as shreeram.<DOMAIN> names, or "" for any other host.
func (a *App) hostSlug(host string) string {
	if h, _, err := net.SplitHostPort(host); err == nil {
		host = h
	}
	slug, found := strings.CutSuffix(strings.ToLower(host), "."+a.cfg.Domain)
	if a.cfg.Domain == "" || !found || !validSlug(slug) || slug == masterLabel {
		return ""
	}
	return slug
}

func istDate(t time.Time) string { return t.In(time.FixedZone("IST", 19800)).Format("2006-01-02") }

// state says whether a link opens now: active, paused or expired.
func (l Link) state(now time.Time) string {
	switch {
	case !l.Active:
		return "paused"
	case l.ExpiresAt != nil && !l.ExpiresAt.After(now):
		return "expired"
	}
	return "active"
}

// shopFilter finds a shopping link's products: those it names, else those of its categories, else those of its group (a
// range group's place, such as "Chain") and the groups inside it, else all of its metal; never one kept off links
// (ProductSell.NoLinks).
func shopFilter(l Link, company Company) bson.M {
	filter := bson.M{"tid": l.TenantID, "is_delete": bson.M{"$ne": true}, "sell.nol": bson.M{"$ne": true}}
	if l.Metal != "" { // a link with a site (sites.go) shows the public products of every metal
		filter["c"] = l.Metal
	}
	if len(l.ProductIDs) > 0 {
		filter["_id"] = bson.M{"$in": l.ProductIDs}
	} else if len(l.Categories) > 0 {
		filter["cat"] = bson.M{"$in": l.Categories}
	} else if l.Group != "" {
		filter["_id"] = bson.M{"$in": groupProductIDs(company, l.Metal, l.Group)}
	}
	return filter
}

// linkInput is the link form.
type linkInput struct {
	Type        string     `json:"type"`
	Name        string     `json:"name"`
	ExpiresAt   *time.Time `json:"expiresAt"`
	BannerImage string     `json:"bannerImage"`
	BannerTitle string     `json:"bannerTitle"`
	BannerText  string     `json:"bannerText"`
	About       string     `json:"about"`
	ShowAddress bool       `json:"showAddress"`
	Description string     `json:"description"`
	Keywords    []string   `json:"keywords"`
	NoIndex     bool       `json:"noIndex"`
	Slug        string     `json:"slug"`
	Metal       Metal      `json:"metal"`
	Group       string     `json:"group"`
	ProductIDs  []string   `json:"productIds"`
	Categories  []string   `json:"categories"`
	Show        []string   `json:"show"`
	Kind        string     `json:"kind"`
	Pay         string     `json:"pay"`
	NoComments  bool       `json:"noComments"`
	CustomerID  string     `json:"customerId"`
	Login       string     `json:"login"`
	Password    string     `json:"password"`
	// A shopping link: its template (a site built in AnnexOne Desktop) and the values of the site's local variables.
	SiteID string            `json:"siteId"`
	Vars   map[string]string `json:"vars"`
}

// fillLink checks the form and copies it onto a link. The password is hashed before the transaction opens.
func (a *App) fillLink(ctx context.Context, tid string, l *Link, in linkInput) error {
	l.Name, l.BannerImage, l.BannerTitle, l.BannerText = titleWords(in.Name), in.BannerImage, strings.TrimSpace(in.BannerTitle), strings.TrimSpace(in.BannerText)
	if len(l.Name) < 2 || len(l.Name) > 100 {
		return businessError("Give the link a name of 2–100 characters")
	}
	if len(l.BannerTitle) > 120 || len(l.BannerText) > 300 {
		return businessError("Keep the banner title to 120 characters and its text to 300")
	}
	l.About, l.ShowAddress = strings.TrimSpace(in.About), in.ShowAddress
	if len(l.About) > 3000 {
		return businessError("Keep the About us text to 3,000 characters")
	}
	// What search engines and shared links show (shopseo.go).
	l.Description, l.NoIndex, l.Keywords = strings.Join(strings.Fields(in.Description), " "), in.NoIndex, nil
	if utf8.RuneCountInString(l.Description) > 300 {
		return businessError("Keep the description for search to 300 characters")
	}
	for _, k := range in.Keywords {
		if k = strings.ToLower(strings.Join(strings.Fields(k), " ")); k != "" && !slices.Contains(l.Keywords, k) {
			l.Keywords = append(l.Keywords, k)
		}
	}
	if len(l.Keywords) > 15 || slices.ContainsFunc(l.Keywords, func(k string) bool { return utf8.RuneCountInString(k) > 40 }) {
		return businessError("Give up to 15 search words of 40 characters each")
	}
	// Only a shopping link gets its own web address; a customer link stays behind its token.
	l.Slug = ""
	if l.Type == "shop" {
		l.Slug = strings.ToLower(strings.TrimSpace(in.Slug))
	}
	if l.Slug != "" && (!validSlug(l.Slug) || tokenPattern.MatchString(l.Slug) || slices.Contains(reservedSlugs, l.Slug)) {
		return businessError("A web address is 3–40 lowercase letters, numbers or single hyphens, and not www, api, app or another reserved name")
	}
	if in.ExpiresAt != nil && !in.ExpiresAt.After(time.Now()) {
		return businessError("Choose an end time in the future")
	}
	l.ExpiresAt = in.ExpiresAt
	if l.BannerImage != "" {
		if e := a.validImages(ctx, tid, []string{l.BannerImage}); e != nil {
			return e
		}
	}
	if l.Type == "customer" {
		party, e := a.getRecord(ctx, tid, "customers", in.CustomerID)
		if e != nil {
			return businessError("Select a customer from this company")
		}
		login := strings.ToLower(strings.TrimSpace(in.Login))
		if !usernamePattern.MatchString(login) {
			return businessError("A user ID is 3–30 letters, numbers, dots, hyphens or underscores, starting with a letter or number")
		}
		l.CustomerID, l.CustomerName, l.Login = party.ID, party.Name, login
		return nil
	}
	// A shopping link is a site built in AnnexOne Desktop (sites.go), at its own address. Its products are the company's
	// public products of every metal (Public product on each, Change catalog on many), each with what it shows.
	site, e := a.companySite(ctx, tid, in.SiteID)
	if e != nil {
		return businessError("Choose a template: a site built and uploaded in AnnexOne Desktop's site builder")
	}
	if l.Vars, e = cleanLinkVars(site, in.Vars); e != nil {
		return e
	}
	l.Site, l.Metal, l.Group, l.ProductIDs, l.Categories, l.Show, l.NoComments = site.ID, "", "", nil, nil, slices.Clone(linkFields), true
	l.Kind, l.Pay = Wholesale, ""
	if site.priced() {
		l.Kind, l.Pay = Retail, site.Pay
	}
	return nil
}

// linkHash secures a customer's password. Eight characters is the floor: the business types it for someone, and wrong tries lock (maxFails).
func linkHash(c *gin.Context, password string) (string, bool) {
	if len(password) < 8 || len(password) > 72 {
		fail(c, 400, "A customer password must be 8–72 characters")
		return "", false
	}
	hash, err := bcrypt.GenerateFromPassword([]byte(password), 12)
	if err != nil {
		fail(c, 500, "Unable to secure password")
		return "", false
	}
	return string(hash), true
}

// listLinks: GET /links?limit=, newest first (15 unless asked, up to 1,000).
func (a *App) listLinks(c *gin.Context) {
	if !requireWrite(c, "links") {
		return
	}
	limit, good := listLimit(c, 1000)
	if !good {
		return
	}
	cur, err := a.db.Collection("links").Find(c.Request.Context(), bson.M{"tid": tenant(c)}, options.Find().SetSort(bson.D{{Key: "c_at", Value: -1}}).SetLimit(limit))
	if err != nil {
		dbError(c, err)
		return
	}
	rows := []Link{}
	if err = cur.All(c.Request.Context(), &rows); err != nil {
		dbError(c, err)
		return
	}
	// A customer link names its customer by ID; the name is read here.
	ids := []string{}
	for _, l := range rows {
		ids = append(ids, l.CustomerID)
	}
	names := a.lookup(c.Request.Context(), "customers", "name", bson.M{"tid": tenant(c)}, ids)
	for i := range rows {
		rows[i].CustomerName = names[rows[i].CustomerID]
	}
	ok(c, 200, fmt.Sprintf("%d links", len(rows)), rows)
}

func (a *App) createLink(c *gin.Context) {
	if !requireWrite(c, "links") {
		return
	}
	var in linkInput
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid link", err)
		return
	}
	if in.Type != "shop" && in.Type != "customer" {
		fail(c, 400, "Choose a shopping link or a customer link")
		return
	}
	hash := ""
	if in.Type == "customer" {
		var good bool
		if hash, good = linkHash(c, in.Password); !good {
			return
		}
	}
	now := time.Now().UTC().Truncate(time.Millisecond)
	l := Link{ID: uuid.NewString(), TenantID: tenant(c), Type: in.Type, Token: newToken(), Active: true, PasswordHash: hash, Stamp: newToken(), CreatedAt: now, UpdatedAt: now, CreatedBy: actor(c).Name}
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		if e := a.fillLink(ctx, tenant(c), &l, in); e != nil {
			return e
		}
		if _, e := a.db.Collection("links").InsertOne(ctx, l); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "created link", "links", l.ID, l.Name+" · "+l.Type, nil, l)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	ok(c, 201, l.Name+" is ready to share", l)
}

// updateLink changes everything but the address. A new user ID or password ends the customer's open session.
func (a *App) updateLink(c *gin.Context) {
	if !requireWrite(c, "links") {
		return
	}
	var in linkInput
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid link", err)
		return
	}
	hash := ""
	if in.Password != "" {
		var good bool
		if hash, good = linkHash(c, in.Password); !good {
			return
		}
	}
	var saved Link
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		var before Link
		if e := a.db.Collection("links").FindOne(ctx, bson.M{"_id": c.Param("id"), "tid": tenant(c)}).Decode(&before); e != nil {
			return e
		}
		saved = before
		if e := a.fillLink(ctx, tenant(c), &saved, in); e != nil {
			return e
		}
		if hash != "" {
			saved.PasswordHash = hash
		}
		if hash != "" || saved.Login != before.Login || saved.CustomerID != before.CustomerID {
			saved.Stamp = newToken()
		}
		saved.UpdatedAt = time.Now().UTC().Truncate(time.Millisecond)
		if _, e := a.db.Collection("links").ReplaceOne(ctx, bson.M{"_id": saved.ID, "tid": tenant(c)}, saved); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "updated link", "links", saved.ID, saved.Name, before, saved)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	ok(c, 200, saved.Name+" saved", saved)
}

// setLinkState pauses or resumes a link, or moves it to a new address when the old one reached the wrong people.
func (a *App) setLinkState(c *gin.Context) {
	if !requireWrite(c, "links") {
		return
	}
	var in struct {
		Active     *bool `json:"active"`
		NewAddress bool  `json:"newAddress"`
	}
	if c.ShouldBindJSON(&in) != nil || (in.Active == nil && !in.NewAddress) {
		fail(c, 400, "Choose what to change")
		return
	}
	var saved Link
	message := ""
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		var before Link
		if e := a.db.Collection("links").FindOne(ctx, bson.M{"_id": c.Param("id"), "tid": tenant(c)}).Decode(&before); e != nil {
			return e
		}
		saved = before
		if in.Active != nil {
			saved.Active = *in.Active
			message = saved.Name + map[bool]string{true: " is on", false: " is paused"}[saved.Active]
		}
		if in.NewAddress {
			saved.Token = newToken()
			message = saved.Name + " has a new address; the old one no longer opens"
		}
		saved.UpdatedAt = time.Now().UTC().Truncate(time.Millisecond)
		if _, e := a.db.Collection("links").ReplaceOne(ctx, bson.M{"_id": saved.ID, "tid": tenant(c)}, saved); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "updated link", "links", saved.ID, message, before, saved)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	ok(c, 200, message, saved)
}

// deleteLink stops a link for good. Orders placed on it stay, and keep their tracking pages.
func (a *App) deleteLink(c *gin.Context) {
	if !requireWrite(c, "links") {
		return
	}
	var l Link
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		if e := a.db.Collection("links").FindOneAndDelete(ctx, bson.M{"_id": c.Param("id"), "tid": tenant(c)}).Decode(&l); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "deleted link", "links", l.ID, l.Name, l, nil)
	})
	if err != nil {
		dbError(c, err)
		return
	}
	a.removeShopData(l.ID) // the shop's own accounts go with it
	ok(c, 200, l.Name+" deleted. Its address no longer opens.", nil)
}

// linkSeller is the business as a visitor sees it before signing in.
type linkSeller struct {
	Name         string `json:"name"`
	BusinessType string `json:"businessType"`
	Phone        string `json:"phone"`
	Email        string `json:"email"`
	City         string `json:"city"`
	State        string `json:"state"`
	GSTIN        string `json:"gstin"`
	// Only on a link set to show it (Link.ShowAddress), for its Contact us page.
	Address string `json:"address,omitempty"`
	Pincode string `json:"pincode,omitempty"`
}

func sellerOf(co Company) linkSeller {
	return linkSeller{Name: co.Name, BusinessType: co.BusinessType, Phone: co.Phone, Email: co.Email, City: co.City, State: co.State, GSTIN: co.GSTIN}
}

// shopTouch is one purity on offer; its weight shows only when the link shows weight.
type shopTouch struct {
	TouchBps int64 `json:"touchBps"`
	WeightMg int64 `json:"weightMg,omitempty"`
}

// shopProduct is what a visitor gets of a product.
type shopProduct struct {
	ID            string      `json:"id"`
	Name          string      `json:"name"`
	Code          string      `json:"code,omitempty"`
	Category      string      `json:"category,omitempty"`
	Group         string      `json:"group,omitempty"`
	Purity        string      `json:"purity,omitempty"`
	Images        []string    `json:"images,omitempty"`
	Available     *bool       `json:"available,omitempty"`
	WeightMg      int64       `json:"weightMg,omitempty"`
	Touches       []shopTouch `json:"touches,omitempty"`
	SaleRatePaise int64       `json:"saleRatePaise,omitempty"`
	WastageBps    int64       `json:"wastageBps,omitempty"`
	HSN           string      `json:"hsn,omitempty"`
	TaxBps        int64       `json:"taxBps,omitempty"`
	Notes         string      `json:"notes,omitempty"`
	// The product's own description and variants for buyers (ProductSell); variants carry their prices only when the
	// link shows the sale rate.
	Blocks   []SellBlock   `json:"blocks,omitempty"`
	Variants []SellVariant `json:"variants,omitempty"`
	Selling  int           `json:"selling,omitempty"`  // place among the link's top sellers, 1 the best (see placeSales)
	Trending int           `json:"trending,omitempty"` // the same over the last 30 days
	// Retail links: the price a piece (ProductSell.PiecePaise); each variant's is its PricePaise.
	PricePaise int64 `json:"pricePaise,omitempty"`
	// Buyers' comments: how many, and their stars on average in tenths (45 is 4.5), of those that gave stars.
	Comments int   `json:"comments,omitempty"`
	Stars    int64 `json:"stars,omitempty"`
	// A link with a site (sites.go): the product's metal, and what the site's pricing rules work out for it (price, in
	// rupees a piece, is PricePaise too).
	Metal Metal          `json:"metal,omitempty"`
	Calc  map[string]any `json:"calc,omitempty"`
}

// variantAt is a variant as an order of qty pieces buys it: the wastage and rate of the highest quantity price it reaches.
func variantAt(v SellVariant, qty int64) SellVariant {
	var best int64
	out := v
	for _, t := range v.Tiers {
		if t.MinQty > best && qty >= t.MinQty {
			best, out.WastageBps, out.RatePaise = t.MinQty, t.WastageBps, cmp.Or(t.RatePaise, v.RatePaise)
		}
	}
	return out
}

// piecePaise is what one piece of a variant costs (sell/types.ts unitPaise): its fixed price; a piece's rate; else its
// fine (weight × (touch + wastage)) at the rate a gram or kilogram of fine, or weight × rate with no touch. 0 is price
// on request: no rate, or no weight on a weight rate.
func piecePaise(v SellVariant) int64 {
	switch {
	case v.PricePaise > 0:
		return v.PricePaise
	case v.RatePaise <= 0:
		return 0
	case v.RateUnit == PerPiece:
		return v.RatePaise
	case v.WeightMg <= 0:
		return 0
	}
	per := int64(1000)
	if v.RateUnit == PerKg {
		per = 1_000_000
	}
	if v.TouchBps <= 0 {
		return (v.WeightMg*v.RatePaise + per/2) / per
	}
	fine := (v.WeightMg*(v.TouchBps+v.WastageBps) + 5000) / 10000
	return (fine*v.RatePaise + per/2) / per
}

// retailPrice is what a piece of a product costs on a retail link: its variant's price, else the product's own; 0 when
// the product has no price there (it then cannot be ordered online).
func retailPrice(p Record, variantID string) (int64, *SellVariant) {
	if p.Sell == nil {
		return 0, nil
	}
	if variantID != "" {
		for i, v := range p.Sell.Variants {
			if v.ID == variantID {
				return piecePaise(variantAt(v, 1)), &p.Sell.Variants[i]
			}
		}
		return 0, nil
	}
	return p.Sell.PiecePaise, nil
}

// heldStock is stock promised to web orders not yet invoiced, by product: lines of orders waiting for an
// answer, and of the open orders accepted ones became (the team may have changed them). A shop shows stock
// less these and takes no order beyond what is left, so a visitor never orders what another just took.
// ponytail: reads every accepted web order of these products each time; keep only recent ones if it slows.
func (a *App) heldStock(ctx context.Context, tid string, ids []string) (map[string][]Stock, error) {
	held := map[string][]Stock{}
	// An order waiting for its online payment holds stock for unpaidHold, so a buyer paying is not beaten to it.
	waitingFor := bson.A{bson.M{"status": bson.M{"$in": bson.A{"new", "accepted"}}}, bson.M{"status": "unpaid", "c_at": bson.M{"$gt": time.Now().Add(-unpaidHold)}}}
	cur, err := a.db.Collection("web_orders").Find(ctx, bson.M{"tid": tid, "$or": waitingFor, "lines.pro_id": bson.M{"$in": ids}})
	if err != nil {
		return nil, err
	}
	var waiting []WebOrder
	if err = cur.All(ctx, &waiting); err != nil {
		return nil, err
	}
	accepted := []string{}
	for _, w := range waiting {
		if w.Status == "accepted" {
			accepted = append(accepted, w.OrderID)
			continue
		}
		for _, l := range w.Lines {
			held[l.ProductID] = append(held[l.ProductID], Stock{TouchBps: l.TouchBps, WeightMg: l.WeightMg, Pieces: l.Pieces})
		}
	}
	if len(accepted) == 0 {
		return held, nil
	}
	open, err := a.findRecords(ctx, "orders", bson.M{"_id": bson.M{"$in": accepted}, "tid": tid, "status": bson.M{"$in": bson.A{"open", "in_progress", "ready"}}, "is_delete": bson.M{"$ne": true}}, options.Find().SetProjection(bson.M{"lines": 1}))
	if err != nil {
		return nil, err
	}
	for _, o := range open {
		for _, l := range o.Lines {
			held[l.ProductID] = append(held[l.ProductID], Stock{TouchBps: l.TouchBps, WeightMg: l.NetWeightMg, Pieces: l.Pieces})
		}
	}
	return held, nil
}

// takeStock takes weight and pieces off stock lines: the line at touch first, then the heaviest. A line
// left empty goes.
func takeStock(stocks []Stock, touch, mg, pcs int64) []Stock {
	out := slices.Clone(stocks)
	slices.SortStableFunc(out, func(x, y Stock) int {
		return cmp.Or(cmp.Compare(boolInt(y.TouchBps == touch), boolInt(x.TouchBps == touch)), cmp.Compare(y.WeightMg, x.WeightMg))
	})
	for i := range out {
		w, p := min(mg, out[i].WeightMg), min(pcs, out[i].Pieces)
		out[i].WeightMg, out[i].Pieces, mg, pcs = out[i].WeightMg-w, out[i].Pieces-p, mg-w, pcs-p
	}
	return sortStocks(out)
}

func boolInt(b bool) int {
	if b {
		return 1
	}
	return 0
}

// freeStock is a product's stock less what web orders hold of it.
func freeStock(p Record, held map[string][]Stock) []Stock {
	stocks := p.Stocks
	for _, h := range held[p.ID] {
		stocks = takeStock(stocks, h.TouchBps, h.WeightMg, h.Pieces)
	}
	return stocks
}

// unlockScript frees a lock only for the holder that took it.
var unlockScript = redis.NewScript(`if redis.call('GET',KEYS[1])==ARGV[1] then return redis.call('DEL',KEYS[1]) end; return 0`)

// shopLock lets one order at a time through a company's shops, so two visitors cannot both take the last of a product.
// Each lock holds its own random value: an order that ran past the lock's 10 seconds frees only its own lock, never
// the next order's.
func (a *App) shopLock(ctx context.Context, tid string) (func(), error) {
	key, mine := "annexprime:"+a.cfg.Database+":shop-order:"+tid, randomToken()
	for range 50 {
		got, err := a.redis.SetNX(ctx, key, mine, 10*time.Second).Result()
		if err != nil {
			return nil, err
		}
		if got {
			return func() {
				done, cancel := context.WithTimeout(context.Background(), 2*time.Second)
				defer cancel()
				_ = unlockScript.Run(done, a.redis, []string{key}, mine).Err()
			}, nil
		}
		select {
		case <-ctx.Done():
			return nil, ctx.Err()
		case <-time.After(100 * time.Millisecond):
		}
	}
	return nil, errors.New("another order is being placed")
}

// shownProduct copies only the fields this link shows, so a hidden field is not sent at all. A retail link shows a price
// a piece in place of weight, touches, rate and wastage, and only the variants that have a price.
func shownProduct(p Record, show []string, group, kind string) shopProduct {
	retail := kind == Retail
	has := func(field string) bool {
		return slices.Contains(show, field) && slices.Contains(fieldsFor(kind), field)
	}
	out := shopProduct{ID: p.ID, Name: p.Name, Category: p.Category}
	var total int64
	for _, s := range p.Stocks {
		total += s.WeightMg
	}
	if has("code") {
		out.Code = p.Code
	}
	if has("group") {
		out.Group = group // the first range group it is in
	}
	if has("purity") {
		out.Purity = p.Purity
	}
	if has("photos") {
		out.Images = p.Images
	}
	if has("available") {
		var pieces int64
		for _, s := range p.Stocks {
			pieces += s.Pieces
		}
		inStock := total > 0 || pieces > 0
		out.Available = &inStock
	}
	if has("weight") {
		out.WeightMg = total
	}
	if has("touches") {
		for _, s := range p.Stocks {
			if s.TouchBps == 0 {
				continue // an imitation metal's stock has no touch to show
			}
			touch := shopTouch{TouchBps: s.TouchBps}
			if has("weight") {
				touch.WeightMg = s.WeightMg
			}
			out.Touches = append(out.Touches, touch)
		}
	}
	if has("rate") {
		out.SaleRatePaise = p.SaleRatePaise
	}
	if has("wastage") {
		out.WastageBps = p.SaleWastageBps
	}
	if has("hsn") {
		out.HSN = p.HSN
	}
	if has("tax") {
		out.TaxBps = p.TaxBps
	}
	if has("notes") {
		out.Notes = p.Notes
	}
	if p.Sell != nil {
		if retail {
			out.PricePaise = p.Sell.PiecePaise
		}
		out.Blocks = p.Sell.Blocks
		if !has("photos") {
			out.Blocks = nil
			for _, b := range p.Sell.Blocks {
				if b.Text != "" {
					out.Blocks = append(out.Blocks, SellBlock{Text: b.Text})
				}
			}
		}
		for _, v := range p.Sell.Variants {
			if retail {
				price := piecePaise(variantAt(v, 1))
				if price <= 0 {
					continue
				}
				out.Variants = append(out.Variants, SellVariant{ID: v.ID, Name: v.Name, PricePaise: price, MinQty: v.MinQty, InStock: v.InStock})
				continue
			}
			if !has("rate") {
				v.RatePaise, v.PricePaise, v.Tiers = 0, 0, nil
			}
			if !has("wastage") {
				v.WastageBps = 0
				for i := range v.Tiers {
					v.Tiers[i].WastageBps = 0
				}
			}
			out.Variants = append(out.Variants, v)
		}
	}
	return out
}

// placeSales names a shopping link's top sellers from its company's issued sales and retail bills, less sales
// returns: Selling over the last year, Trending over the last 30 days. A bill counts once for a product however
// many of its lines sold it, so a ring sold often beats one heavy chain. Settled bills count, as they were sold.
// A visitor gets only the places, never a count.
func (a *App) placeSales(ctx context.Context, tid string, products []shopProduct) error {
	if len(products) == 0 {
		return nil
	}
	ids, at := make([]string, len(products)), map[string]int{}
	for i, p := range products {
		ids[i], at[p.ID] = p.ID, i
	}
	now := time.Now()
	since := istDate(now.AddDate(0, 0, -trendingDays))
	cur, err := a.col("invoices").Aggregate(ctx, bson.A{
		bson.M{"$match": bson.M{"tid": tid, "type": bson.M{"$nin": bson.A{"purchase", "purchase_return"}}, "status": bson.M{"$ne": "draft"},
			"is_delete": bson.M{"$ne": true}, "date": bson.M{"$gte": istDate(now.AddDate(0, 0, -sellingDays))}, "lines.pro_id": bson.M{"$in": ids}}},
		bson.M{"$unwind": "$lines"},
		bson.M{"$match": bson.M{"lines.pro_id": bson.M{"$in": ids}}},
		bson.M{"$group": bson.M{"_id": bson.M{"bill": "$_id", "pro": "$lines.pro_id"}, "type": bson.M{"$first": "$type"}, "date": bson.M{"$first": "$date"}}},
		bson.M{"$set": bson.M{"n": bson.M{"$cond": bson.A{bson.M{"$eq": bson.A{"$type", "sales_return"}}, -1, 1}}}},
		bson.M{"$group": bson.M{"_id": "$_id.pro", "all": bson.M{"$sum": "$n"}, "recent": bson.M{"$sum": bson.M{"$cond": bson.A{bson.M{"$gte": bson.A{"$date", since}}, "$n", 0}}}}},
	})
	if err != nil {
		return err
	}
	type sold struct {
		ID     string `bson:"_id"`
		All    int64  `bson:"all"`
		Recent int64  `bson:"recent"`
	}
	var sums []sold
	if err = cur.All(ctx, &sums); err != nil {
		return err
	}
	// The first topPlaces with a sale get a place, most first; a tie goes to the other count, then to the link's own order.
	rank := func(count, other func(s sold) int64, set func(p *shopProduct, place int)) {
		ranked := slices.DeleteFunc(slices.Clone(sums), func(s sold) bool { return count(s) <= 0 })
		slices.SortFunc(ranked, func(x, y sold) int {
			return cmp.Or(cmp.Compare(count(y), count(x)), cmp.Compare(other(y), other(x)), cmp.Compare(at[x.ID], at[y.ID]))
		})
		for i, s := range ranked[:min(len(ranked), topPlaces)] {
			set(&products[at[s.ID]], i+1)
		}
	}
	all, recent := func(s sold) int64 { return s.All }, func(s sold) int64 { return s.Recent }
	rank(all, recent, func(p *shopProduct, place int) { p.Selling = place })
	rank(recent, all, func(p *shopProduct, place int) { p.Trending = place })
	return nil
}

// publicLink loads the link in the address, by its token or a shop's own web address, and refuses one that is
// paused or over. Every public link route passes here, so an end time holds for an open page too. It runs after
// the address's rate limit.
func (a *App) publicLink(c *gin.Context) {
	ctx := c.Request.Context()
	var link Link
	err := mongo.ErrNoDocuments
	if filter := linkFilter(c.Param("token")); filter != nil {
		err = a.db.Collection("links").FindOne(ctx, filter).Decode(&link)
	}
	if errors.Is(err, mongo.ErrNoDocuments) {
		fail(c, 404, "This link does not exist. Ask the business that sent it for a new one.")
		return
	}
	if err != nil {
		dbError(c, err)
		return
	}
	switch link.state(time.Now()) {
	case "paused":
		fail(c, 410, "This link is paused. Ask the business that sent it.")
		return
	case "expired":
		fail(c, 410, "This link has ended. Ask the business that sent it for a new one.")
		return
	}
	var company Company
	if err = a.readCompany(ctx, link.TenantID, &company); err != nil {
		dbError(c, err)
		return
	}
	// A company whose plan no longer opens links (plans.go), or whose account is suspended, has its links closed.
	if has, e := a.companyHas(ctx, link.TenantID, "links"); e != nil {
		fail(c, 503, "This page is unavailable right now. Please try again in a moment.")
		return
	} else if !has {
		fail(c, 410, "This link is closed. Ask the business that sent it.")
		return
	}
	c.Set("link", link)
	c.Set("company", company)
	c.Next()
}

// shopHost answers Caddy's on-demand TLS check (Caddyfile, ?domain=<host>): a certificate is made only for the
// web address of a shopping link that exists, so made-up names cannot make the server ask for certificates.
func (a *App) shopHost(c *gin.Context) {
	// The master console's address (master.go) gets its certificate the same way.
	if a.cfg.Domain != "" && bareHost(c.Query("domain")) == a.masterHost() {
		ok(c, 200, "Master console", nil)
		return
	}
	slug := a.hostSlug(c.Query("domain"))
	if slug == "" || a.db.Collection("links").FindOne(c.Request.Context(), bson.M{"site": slug}, options.FindOne().SetProjection(bson.M{"_id": 1})).Err() != nil {
		fail(c, 404, "No shop has this address")
		return
	}
	ok(c, 200, "Shop found", nil)
}

// shopCatalog is what a shopping link sells now: its products (only those of ids, when given), each with the stock that
// is free and, on a link with a site, the price its rules work out. linkPage and the site's search pages (shopseo.go) share it.
type shopCatalog struct {
	rows     []Record
	products []shopProduct
	site     *Site
	kind     string
	vars     map[string]string
}

func (a *App) shopCatalog(ctx context.Context, link Link, company Company, ids []string) (shopCatalog, error) {
	filter := shopFilter(link, company)
	if ids != nil {
		filter = merge(filter, bson.M{"_id": bson.M{"$in": ids}})
	}
	rows, err := a.findRecords(ctx, "products", filter, options.Find().SetSort(bson.D{{Key: "name", Value: 1}}).SetLimit(maxLinkProducts))
	if err != nil {
		return shopCatalog{}, err
	}
	found := make([]string, len(rows))
	for i, p := range rows {
		found[i] = p.ID
	}
	held, err := a.heldStock(ctx, link.TenantID, found)
	if err != nil {
		return shopCatalog{}, err
	}
	site, err := a.linkSite(ctx, link)
	if err != nil {
		return shopCatalog{}, err
	}
	cat := shopCatalog{rows: rows, site: site, kind: link.kindOf(), vars: linkVars(site, link), products: make([]shopProduct, len(rows))}
	if site != nil {
		cat.kind = map[bool]string{true: Retail, false: Wholesale}[site.priced()]
	}
	places := productGroupNames(company)
	for i, p := range rows {
		p.Stocks = freeStock(p, held)
		if site == nil {
			cat.products[i] = shownProduct(p, link.Show, places[p.ID], link.kindOf())
			continue
		}
		// A site gets every field links can show; the server prices each product by the site's rules.
		cat.products[i] = shownProduct(p, linkFields, places[p.ID], Wholesale)
		cat.products[i].Metal, cat.products[i].Calc = p.Metal, site.calc(p, cat.vars)
		cat.products[i].PricePaise = sitePrice(cat.products[i].Calc)
	}
	return cat, nil
}

// linkPage is what a visitor sees first: the banner and the business, and on a shopping link its products.
func (a *App) linkPage(c *gin.Context) {
	ctx := c.Request.Context()
	link, company := c.MustGet("link").(Link), c.MustGet("company").(Company)
	if c.Query("view") == "1" {
		if _, err := a.db.Collection("links").UpdateOne(ctx, bson.M{"_id": link.ID}, bson.M{"$inc": bson.M{"views": 1}}); err != nil {
			log.Printf("counting a view of link %s failed: %v", link.ID, err)
		}
	}
	seller := sellerOf(company)
	if link.ShowAddress {
		seller.Address, seller.Pincode = company.Address, company.Pincode
	}
	page := gin.H{"type": link.Type, "name": link.Name, "bannerImage": link.BannerImage, "bannerTitle": link.BannerTitle, "bannerText": link.BannerText, "about": link.About, "seller": seller, "expiresAt": link.ExpiresAt}
	visit := a.linkVisit(c, link)
	if link.Type == "shop" {
		cat, err := a.shopCatalog(ctx, link, company, nil)
		if err != nil {
			dbError(c, err)
			return
		}
		products, site, kind, vars := cat.products, cat.site, cat.kind, cat.vars
		if err = a.placeSales(ctx, link.TenantID, products); err != nil {
			log.Printf("ranking the sales of link %s failed: %v", link.ID, err) // the shop opens without Top selling and Trending
		}
		if !link.NoComments {
			a.commentCounts(ctx, link.TenantID, products)
		}
		page["metal"], page["show"], page["products"] = link.Metal, shownFields(link.Show, kind), products
		page["kind"], page["comments"] = kind, !link.NoComments
		// Customer care and safety for the site's own pages: the care page (report a problem, check a link, stay safe) knows
		// the shop from ?link=; a buyer's orders are /my-orders and each one's page /t/<code>.
		page["description"], page["keywords"], page["care"] = link.Description, link.Keywords, a.publicURL()+"/help?link="+link.Token
		if site != nil {
			page["vars"], page["site"] = vars, gin.H{"name": site.Name, "version": site.Version}
		}
		// How a retail order can be paid now: online only when the gateway is on (the site's own, or AnnexOne's with the
		// business's account for its shares); a link set to online only takes no order while it is not.
		if kind == Retail {
			mode, online := link.Pay, a.onlineFor(ctx, company)
			if site != nil {
				mode, online = site.Pay, a.siteOnline(site)
				if online {
					page["gateway"] = site.Gateway
				}
			}
			ways := []string{}
			if mode != PayLater && online {
				ways = append(ways, PayOnline)
			}
			if mode != PayOnline {
				ways = append(ways, PayLater)
			}
			page["pay"] = ways
		}
	} else if visit != nil && (visit.Way != "customer" || visit.CustomerID != link.CustomerID) {
		visit = nil // a customer link opens only with that customer's own ID
	}
	if visit != nil {
		page["visitor"] = shopperView(visit)
	}
	ok(c, 200, link.Name, page)
}

// linkImage serves a link's banner, and the photos of its products when it shows photos, and no other image of the company.
func (a *App) linkImage(c *gin.Context) {
	ctx := c.Request.Context()
	link, id := c.MustGet("link").(Link), c.Param("id")
	allowed := id == link.BannerImage
	if !allowed && link.Type == "shop" && slices.Contains(link.Show, "photos") {
		allowed = a.col("products").FindOne(ctx, merge(shopFilter(link, c.MustGet("company").(Company)), bson.M{"$or": bson.A{bson.M{"imgs": id}, bson.M{"sell.blks.img": id}}}), options.FindOne().SetProjection(bson.M{"_id": 1})).Err() == nil
	}
	if !allowed {
		fail(c, 404, "Image not found")
		return
	}
	var img Image
	if err := a.db.Collection("images").FindOne(ctx, bson.M{"_id": id, "tid": link.TenantID}).Decode(&img); err != nil {
		dbError(c, err)
		return
	}
	f, kind, err := a.openImage(img, c.Query("size") == "thumb")
	if err != nil {
		fail(c, 404, "Image not found")
		return
	}
	defer f.Close()
	c.Header("Content-Type", kind)
	c.Header("Cache-Control", "public, max-age=3600")
	http.ServeContent(c.Writer, c.Request, "", img.CreatedAt, f)
}

// linkVisitor is who signed in on a link: with a customer's user ID (way customer) or an AnnexOne account
// (way annex). It lives in Redis under a hash of the cookie, as a team session does, and gives nothing in the app.
type linkVisitor struct {
	TenantID     string   `json:"tid"`
	Way          string   `json:"way"`
	LinkID       string   `json:"lnk"`
	Stamp        string   `json:"stamp"`
	Name         string   `json:"name"`
	CustomerID   string   `json:"cus"`
	CustomerName string   `json:"cusN"`
	Match        string   `json:"match"`
	AnnexName    string   `json:"annex"`
	Buyer        WebBuyer `json:"buyer"`
	// A shop account (shoppers.go): its ID, phone and email; an AnnexOne company: its ID, so its Orders → Sent lists it.
	ShopperID string `json:"shp,omitempty"`
	Phone     string `json:"ph,omitempty"`
	Email     string `json:"em,omitempty"`
	AnnexTID  string `json:"atid,omitempty"`
}

func linkSessionKey(token string) string {
	sum := sha256.Sum256([]byte(token))
	return "annexprime:link-session:" + hex.EncodeToString(sum[:])
}

// linkVisit reads the visitor signed in to this company, or nil. A customer's link is read again each time, so
// a new password, a pause or an end time ends what was signed in with it.
func (a *App) linkVisit(c *gin.Context, link Link) *linkVisitor {
	ctx := c.Request.Context()
	token, err := c.Cookie(linkCookie)
	if err != nil || len(token) != 64 {
		return nil
	}
	data, err := a.redis.Get(ctx, linkSessionKey(token)).Bytes()
	var v linkVisitor
	if err != nil || json.Unmarshal(data, &v) != nil || v.TenantID != link.TenantID {
		return nil
	}
	// A shop account belongs to one shop (shopdb.go); a session from before v1.24 names none and signs in again.
	if v.Way == "shop" && v.LinkID != link.ID {
		return nil
	}
	if v.Way == "customer" {
		var from Link
		if e := a.db.Collection("links").FindOne(ctx, bson.M{"_id": v.LinkID, "tid": link.TenantID}).Decode(&from); e != nil || from.Stamp != v.Stamp || from.state(time.Now()) != "active" {
			return nil
		}
	}
	return &v
}

// visitorAudit keeps what a visitor did in the company's activity log. A lost entry costs less than a refused page, so a failure is only logged.
func (a *App) visitorAudit(c *gin.Context, tid, who, action, entity, id, detail string) {
	event := Audit{ID: uuid.NewString(), TenantID: tid, Actor: who, ActorRole: "visitor", Action: action, Entity: entity, RecordID: id, Detail: boundAuditText(detail, 2000), At: time.Now().UTC(), RequestID: c.Writer.Header().Get("X-Request-ID"), IP: c.ClientIP(), UserAgent: boundAuditText(c.Request.UserAgent(), 512), Method: c.Request.Method, Path: c.FullPath(), Before: map[string]any{}, After: map[string]any{}, Changes: []AuditChange{}}
	if err := a.saveAudit(c.Request.Context(), event); err != nil {
		log.Printf("activity log for link %s failed: %v", id, err)
	}
	if action == "link sign-in refused" && entity == "links" && id != "" {
		a.recordShopSafety(c.Request.Context(), id, tid, "signin_refused", "warn", who, c.ClientIP(), detail)
	}
}

func customerBuyer(p Record) WebBuyer {
	b := WebBuyer{Name: p.Name, Business: p.BusinessName, Email: p.Email, Address: p.Address, City: p.City, State: p.State, GSTIN: p.GSTIN}
	if len(p.Phones) > 0 {
		b.Phone = p.Phones[0]
	}
	return b
}

// customerSignIn checks a customer's user ID and password. On a customer link they must be that customer's;
// on a shopping link any customer of the business may use theirs. Wrong tries count per user ID, from any address.
func (a *App) customerSignIn(c *gin.Context, link Link, login, password string) *linkVisitor {
	ctx := c.Request.Context()
	fails := failKey(c.ClientIP(), link.TenantID+":"+login)
	if a.lockedOut(ctx, fails) {
		fail(c, 429, "Too many wrong tries. Try again in 15 minutes, or ask the business to reset your password.")
		return nil
	}
	var from Link
	err := a.db.Collection("links").FindOne(ctx, bson.M{"tid": link.TenantID, "type": "customer", "login": login}).Decode(&from)
	if err != nil && !errors.Is(err, mongo.ErrNoDocuments) {
		dbError(c, err)
		return nil
	}
	hash := from.PasswordHash
	if hash == "" {
		hash = dummyHash
	}
	right := bcrypt.CompareHashAndPassword([]byte(hash), []byte(password)) == nil
	if err != nil || !right || from.state(time.Now()) != "active" || (link.Type == "customer" && from.CustomerID != link.CustomerID) {
		a.countFail(ctx, fails)
		a.visitorAudit(c, link.TenantID, "Link visitor", "link sign-in refused", "links", link.ID, "Wrong user ID or password for "+login+" on "+link.Name)
		fail(c, 401, "User ID or password is incorrect")
		return nil
	}
	party, err := a.getRecord(ctx, link.TenantID, "customers", from.CustomerID)
	if err != nil {
		fail(c, 410, "This account is closed. Ask the business that sent the link.")
		return nil
	}
	_ = a.redis.Del(ctx, fails).Err()
	a.visitorAudit(c, link.TenantID, party.Name, "customer signed in", "links", from.ID, party.Name+" signed in on "+link.Name)
	return &linkVisitor{TenantID: link.TenantID, Way: "customer", LinkID: from.ID, Stamp: from.Stamp, Name: party.Name, CustomerID: party.ID, CustomerName: party.Name, Match: "customer", Buyer: customerBuyer(party)}
}

// annexCustomer finds the business's customer an AnnexOne company is. A username or the seller's own
// confirmation is certain (annex). A GSTIN alone is not, as a company's GSTIN is typed in and unproved, so it
// only suggests the customer to the team (gstin).
func (a *App) annexCustomer(ctx context.Context, tid string, co Company) (Record, string, error) {
	var party Record
	cur, err := a.db.Collection("users").Find(ctx, bson.M{"tid": co.ID, "active": true, "uname": bson.M{"$gt": ""}})
	if err != nil {
		return party, "", err
	}
	var members []User
	if err = cur.All(ctx, &members); err != nil {
		return party, "", err
	}
	sure := bson.A{bson.M{"aes_ok": co.ID}}
	if co.Username != "" {
		sure = append(sure, bson.M{"uname": co.Username})
	}
	for _, u := range members {
		sure = append(sure, bson.M{"uname": u.Username})
	}
	live := bson.M{"tid": tid, "is_delete": bson.M{"$ne": true}}
	party, err = a.findRecord(ctx, "customers", merge(live, bson.M{"$or": sure}))
	if err == nil {
		return party, "annex", nil
	}
	if !errors.Is(err, mongo.ErrNoDocuments) {
		return party, "", err
	}
	if co.GSTIN == "" {
		return Record{}, "", nil
	}
	party, err = a.findRecord(ctx, "customers", merge(live, bson.M{"gstin": co.GSTIN}))
	if errors.Is(err, mongo.ErrNoDocuments) {
		return Record{}, "", nil
	}
	return party, "gstin", err
}

// annexSignIn checks an AnnexOne account on a shopping link. It shares the sign-in page's count of wrong
// passwords, so this door gives no extra guesses, and it opens nothing in the app.
func (a *App) annexSignIn(c *gin.Context, link Link, login, password string) *linkVisitor {
	ctx := c.Request.Context()
	fails := failKey(c.ClientIP(), login)
	if a.lockedOut(ctx, fails) {
		fail(c, 429, "Too many wrong passwords. Try again in 15 minutes, or reset your password.")
		return nil
	}
	u, company, targetCompanyID, err := a.findLoginTarget(ctx, login)
	if err != nil {
		_ = bcrypt.CompareHashAndPassword([]byte(dummyHash), []byte(password))
		a.countFail(ctx, fails)
		a.visitorAudit(c, link.TenantID, "Link visitor", "link sign-in refused", "links", link.ID, "Wrong AnnexOne sign-in on "+link.Name)
		fail(c, 401, "Email, username or password is incorrect")
		return nil
	}
	company, _, matched := a.authenticateLogin(ctx, u, company, targetCompanyID, password, u.Role == "owner")
	if !matched {
		a.countFail(ctx, fails)
		a.visitorAudit(c, link.TenantID, "Link visitor", "link sign-in refused", "links", link.ID, "Wrong AnnexOne sign-in on "+link.Name)
		fail(c, 401, "Email, username or password is incorrect")
		return nil
	}
	_ = a.redis.Del(ctx, fails).Err()
	if company.ID == link.TenantID {
		fail(c, 422, "This is your own business's link")
		return nil
	}
	party, match, err := a.annexCustomer(ctx, link.TenantID, company)
	if err != nil {
		dbError(c, err)
		return nil
	}
	v := linkVisitor{TenantID: link.TenantID, Way: "annex", Name: company.Name, Match: match, AnnexName: company.Name, AnnexTID: company.ID, CustomerID: party.ID, CustomerName: party.Name, Email: u.Email}
	v.Buyer = WebBuyer{Name: u.Name, Business: company.Name, Phone: company.Phone, Email: company.Email, Address: company.Address, City: company.City, State: company.State, GSTIN: company.GSTIN}
	if match == "annex" {
		v.Buyer = customerBuyer(party)
	}
	a.visitorAudit(c, link.TenantID, company.Name, "annex user signed in", "links", link.ID, company.Name+" signed in on "+link.Name)
	return &v
}

// linkSignIn starts a visitor's session; the cookie reaches only the public routes.
func (a *App) linkSignIn(c *gin.Context) {
	link := c.MustGet("link").(Link)
	var in struct {
		Way      string `json:"way"`
		Login    string `json:"login"`
		Password string `json:"password"`
	}
	if c.ShouldBindJSON(&in) != nil || in.Password == "" || len(in.Password) > 72 || strings.TrimSpace(in.Login) == "" || len(in.Login) > 254 {
		fail(c, 400, "Enter your ID and password")
		return
	}
	login := strings.ToLower(strings.TrimSpace(in.Login))
	var v *linkVisitor
	switch {
	case in.Way == "customer":
		v = a.customerSignIn(c, link, login, in.Password)
	case in.Way == "annex" && link.Type == "shop":
		v = a.annexSignIn(c, link, login, in.Password)
	case in.Way == "shop" && link.Type == "shop":
		v = a.shopperSignIn(c, link, login, in.Password)
	default:
		fail(c, 400, "Choose how to sign in")
	}
	if v == nil {
		return
	}
	a.startLinkSession(c, v, "Welcome, "+v.Name)
}

// startLinkSession signs a visitor in to the business's links: a new session, in a cookie only the public routes get.
func (a *App) startLinkSession(c *gin.Context, v *linkVisitor, words string) {
	ctx := c.Request.Context()
	if old, e := c.Cookie(linkCookie); e == nil {
		_ = a.redis.Del(ctx, linkSessionKey(old)).Err()
	}
	token := randomToken()
	data, err := json.Marshal(v)
	if err == nil {
		err = a.redis.Set(ctx, linkSessionKey(token), data, linkSessionTTL).Err()
	}
	if err != nil {
		fail(c, 503, "Cannot sign in right now; try again")
		return
	}
	c.SetSameSite(http.SameSiteStrictMode)
	c.SetCookie(linkCookie, token, int(linkSessionTTL.Seconds()), "/api/public", "", a.cfg.SecureCookies, true)
	ok(c, 200, words, shopperView(v))
}

func (a *App) linkSignOut(c *gin.Context) {
	if token, err := c.Cookie(linkCookie); err == nil {
		_ = a.redis.Del(c.Request.Context(), linkSessionKey(token)).Err()
	}
	c.SetSameSite(http.SameSiteStrictMode)
	c.SetCookie(linkCookie, "", -1, "/api/public", "", a.cfg.SecureCookies, true)
	ok(c, 200, "Signed out", nil)
}

// sharedPayment keeps what a payment receipt shows.
func sharedPayment(r Record) Record {
	return Record{ID: r.ID, Kind: r.Kind, Code: r.Code, Metal: r.Metal, Status: r.Status, Direction: r.Direction, Date: r.Date, Method: r.Method, Notes: r.Notes, Parts: r.Parts, AmountPaise: r.AmountPaise, FineMg: r.FineMg, CutFineMg: r.CutFineMg, CutPaise: r.CutPaise, RatePaise: r.RatePaise,
		InvoiceID: r.InvoiceID, CustomerID: r.CustomerID, CustomerName: r.CustomerName, Balance: r.Balance, CreatedAt: r.CreatedAt, UpdatedAt: r.UpdatedAt}
}

// linkAccount is a signed-in customer's own account: opening and last balance, invoices, payments and orders.
// Settled documents stay out, as in the app: their total is carried in the opening balance.
func (a *App) linkAccount(c *gin.Context) {
	ctx := c.Request.Context()
	link, company := c.MustGet("link").(Link), c.MustGet("company").(Company)
	v := a.linkVisit(c, link)
	if link.Type != "customer" || v == nil || v.Way != "customer" || v.CustomerID != link.CustomerID {
		fail(c, 401, "Please sign in")
		return
	}
	party, err := a.getRecord(ctx, link.TenantID, "customers", link.CustomerID)
	if err != nil {
		dbError(c, err)
		return
	}
	docs := func(kind string) ([]Record, error) {
		rows, e := a.findRecords(ctx, kind, bson.M{"tid": link.TenantID, "cus_id": party.ID, "status": bson.M{"$ne": "draft"}, "is_delete": bson.M{"$ne": true}, "is_settle": bson.M{"$ne": true}}, options.Find().SetSort(bson.D{{Key: "date", Value: -1}, {Key: "c_at", Value: -1}}).SetLimit(maxAccountDocs))
		a.withNames(ctx, rows)
		return rows, e
	}
	lists := map[string][]Record{}
	for _, kind := range []string{"invoices", "payments", "orders"} {
		rows, e := docs(kind)
		if e != nil {
			dbError(c, e)
			return
		}
		lists[kind] = make([]Record, len(rows))
		for i, r := range rows {
			if kind == "payments" {
				lists[kind][i] = sharedPayment(r)
			} else {
				lists[kind][i] = sharedCopy(r)
			}
		}
	}
	customer := Record{ID: party.ID, Kind: party.Kind, Code: party.Code, Name: party.Name, BusinessName: party.BusinessName, Email: party.Email, Phones: party.Phones, Address: party.Address, City: party.City, State: party.State, GSTIN: party.GSTIN,
		OpeningPaise: party.OpeningPaise, OpeningFineGoldMg: party.OpeningFineGoldMg, OpeningFineSilverMg: party.OpeningFineSilverMg, ClosingPaise: party.ClosingPaise, ClosingFineGoldMg: party.ClosingFineGoldMg, ClosingFineSilverMg: party.ClosingFineSilverMg,
		OpeningFine: party.OpeningFine, ClosingFine: party.ClosingFine, OpeningAmounts: party.OpeningAmounts, ClosingAmounts: party.ClosingAmounts}
	ok(c, 200, party.Name, gin.H{"company": sharedCompany(company), "customer": customer, "metals": settingsOf(company).Metals, "invoices": lists["invoices"], "payments": lists["payments"], "orders": lists["orders"]})
}

// cleanBuyer tidies and checks what a buyer typed; the message says what to fix.
func cleanBuyer(b WebBuyer) (WebBuyer, string) {
	b.Name, b.Business, b.City, b.State = titleWords(b.Name), titleWords(b.Business), titleWords(b.City), titleWords(b.State)
	b.Phone, b.Address = strings.TrimSpace(b.Phone), strings.TrimSpace(b.Address)
	b.Email, b.GSTIN = strings.ToLower(strings.TrimSpace(b.Email)), strings.ToUpper(strings.TrimSpace(b.GSTIN))
	switch {
	case len(b.Name) < 2 || len(b.Name) > 100:
		return b, "Enter your name"
	case !validPhone(b.Phone):
		return b, "Enter a valid phone number"
	case b.Email != "" && !validEmail(b.Email):
		return b, "Enter a valid email, or leave it blank"
	case len(b.Business) > 160 || len(b.Address) > 500 || len(b.City) > 80 || len(b.State) > 80:
		return b, "One of your details is too long"
	case !validGSTIN(b.GSTIN):
		return b, "Enter a valid 15-character GSTIN, or leave it blank"
	}
	if b.State != "" {
		st, known := stateOf(b.State)
		if !known {
			return b, "Choose your state from the list"
		}
		b.State = st
	}
	return b, ""
}

// guessCustomer looks for a customer with the buyer's GSTIN, phone or email, in that order. Anyone can type
// these, so the result goes only to the team to check: the buyer is told nothing about it.
func (a *App) guessCustomer(ctx context.Context, tid string, b WebBuyer) (Record, string) {
	live := bson.M{"tid": tid, "is_delete": bson.M{"$ne": true}}
	try := func(extra bson.M) (Record, bool) {
		party, err := a.findRecord(ctx, "customers", merge(live, extra))
		return party, err == nil
	}
	if b.GSTIN != "" {
		if party, found := try(bson.M{"gstin": b.GSTIN}); found {
			return party, "gstin"
		}
	}
	digits := strings.Map(func(r rune) rune {
		if unicode.IsDigit(r) {
			return r
		}
		return -1
	}, b.Phone)
	if len(digits) > 10 {
		digits = digits[len(digits)-10:]
	}
	if len(digits) >= 7 {
		// A number can be saved as +91 98765 43210, so spaces and signs may sit between the digits.
		if party, found := try(bson.M{"phones": bson.M{"$regex": strings.Join(strings.Split(digits, ""), `[^0-9]*`) + "$"}}); found {
			return party, "phone"
		}
	}
	if b.Email != "" {
		if party, found := try(bson.M{"email": b.Email}); found {
			return party, "email"
		}
	}
	return Record{}, ""
}

// placeWebOrder takes an order from a shopping link. Prices and product details come from the server, not the
// form, and the team sees who is certain and who only looks like a known customer. A wholesale line is a weight (and
// touch, pieces, a variant); a retail line is pieces of a product or one of its variants at its price a piece. A retail
// order paid online waits, unpaid, for PhonePe (on AnnexOne's gateway): the buyer is sent to pay, and the team hears of
// it once it is paid.
func (a *App) placeWebOrder(c *gin.Context) {
	ctx := c.Request.Context()
	link, company := c.MustGet("link").(Link), c.MustGet("company").(Company)
	if link.Type != "shop" {
		fail(c, 404, "This link does not take orders")
		return
	}
	var in struct {
		Buyer WebBuyer  `json:"buyer"`
		Note  string    `json:"note"`
		Pay   string    `json:"pay"`
		Lines []WebLine `json:"lines"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid order", err)
		return
	}
	// Only a signed-in buyer orders: a shop account, a customer ID or an AnnexOne account (shoppers.go).
	visit := a.linkVisit(c, link)
	if visit == nil {
		fail(c, 401, "Sign in or create an account to place your order")
		return
	}
	buyer, message := cleanBuyer(in.Buyer)
	if message != "" {
		fail(c, 400, message)
		return
	}
	in.Note = strings.TrimSpace(in.Note)
	if len(in.Note) > 1000 {
		fail(c, 400, "Keep your note to 1,000 characters")
		return
	}
	if len(in.Lines) < 1 || len(in.Lines) > maxWebLines {
		fail(c, 400, fmt.Sprintf("Add between 1 and %d products", maxWebLines))
		return
	}
	// A link with a site (sites.go) sells as its pricing rules say, and is paid on the business's own gateway.
	site, err := a.linkSite(ctx, link)
	if err != nil {
		dbError(c, err)
		return
	}
	vars := linkVars(site, link)
	retail, mode := link.kindOf() == Retail, link.Pay
	if site != nil {
		retail, mode = site.priced(), site.Pay
	}
	online := false
	if retail {
		switch {
		case mode == PayOnline || (mode == PayBoth && in.Pay == PayOnline):
			online = true
		case in.Pay != PayLater && in.Pay != "":
			fail(c, 400, "Choose how to pay")
			return
		}
		if online && (site == nil && !a.onlineFor(ctx, company) || site != nil && !a.siteOnline(site)) {
			fail(c, 409, "Online payment is not available right now. Contact "+company.Name+" to order.")
			return
		}
	}
	ids := make([]string, len(in.Lines))
	for i, l := range in.Lines {
		ids[i] = l.ProductID
	}
	unlock, err := a.shopLock(ctx, link.TenantID)
	if err != nil {
		fail(c, 503, "Many orders are coming in; try again in a moment")
		return
	}
	defer unlock()
	rows, err := a.findRecords(ctx, "products", merge(shopFilter(link, company), bson.M{"_id": bson.M{"$in": ids}}))
	var held map[string][]Stock
	if err == nil {
		held, err = a.heldStock(ctx, link.TenantID, ids)
	}
	if err != nil {
		dbError(c, err)
		return
	}
	lines := make([]WebLine, 0, len(in.Lines))
	var total int64
	metal := link.Metal
	for _, l := range in.Lines {
		i := slices.IndexFunc(rows, func(p Record) bool { return p.ID == l.ProductID })
		if i < 0 {
			fail(c, 422, "A product in your order is no longer on this link. Remove it and try again.")
			return
		}
		p := rows[i]
		// An order is of one metal, as orders in the books are; a site shows every metal, so its cart may hold two.
		if metal == "" {
			metal = p.Metal
		} else if p.Metal != metal {
			fail(c, 409, "Order one metal at a time: "+p.Name+" is "+string(p.Metal)+". Order it on its own.")
			return
		}
		line := WebLine{ProductID: p.ID, Name: p.Name, Code: p.Code, Note: strings.TrimSpace(l.Note)}
		if len(line.Note) > 300 {
			fail(c, 400, "Keep each product's note to 300 characters")
			return
		}
		if retail {
			if l.Pieces < 1 || l.Pieces > 10000 {
				fail(c, 400, "Enter how many pieces of "+p.Name+" you want")
				return
			}
			price, v := retailPrice(p, l.VariantID)
			if site != nil {
				price, v = sitePrice(site.calc(p, vars)), nil
			}
			if price <= 0 {
				fail(c, 409, p.Name+" has no price online now. Remove it, or contact "+company.Name+" for it.")
				return
			}
			line.Pieces, line.PricePaise = l.Pieces, price
			if v != nil {
				if l.Pieces < max(v.MinQty, 1) {
					fail(c, 400, fmt.Sprintf("%s %s is sold from %d pieces", p.Name, v.Name, v.MinQty))
					return
				}
				line.VariantID, line.Variant, line.TouchBps, line.WeightMg = v.ID, v.Name, v.TouchBps, v.WeightMg*l.Pieces
			}
			if line.PricePaise > maxMoney/line.Pieces {
				fail(c, 400, "This order is too large to take online")
				return
			}
			line.AmountPaise = line.PricePaise * line.Pieces
		} else {
			if l.WeightMg < 1 || l.WeightMg > maxWeight || l.Pieces < 0 || l.Pieces > 1000000 || l.TouchBps < 0 || l.TouchBps > 10000 {
				fail(c, 400, "Enter a weight for each product")
				return
			}
			line.WeightMg, line.Pieces = l.WeightMg, l.Pieces
			if slices.Contains(link.Show, "touches") {
				line.TouchBps = l.TouchBps
			}
			// A variant names itself on the line, with its price when the link shows rates and it has one.
			if p.Sell != nil && l.VariantID != "" {
				if j := slices.IndexFunc(p.Sell.Variants, func(v SellVariant) bool { return v.ID == l.VariantID }); j >= 0 {
					v := p.Sell.Variants[j]
					line.VariantID, line.Variant = v.ID, v.Name
					if slices.Contains(link.Show, "rate") && line.Pieces > 0 {
						if price := piecePaise(variantAt(v, line.Pieces)); price > 0 && price <= maxMoney/line.Pieces {
							line.PricePaise, line.AmountPaise = price, price*line.Pieces
						}
					}
				}
			}
		}
		// Only what is left after other web orders, and after this order's earlier lines, can be ordered: at the touch
		// chosen when there is one, and in pieces when the stock counts them.
		free := freeStock(p, held)
		var mg, pcs int64
		for _, s := range free {
			if line.TouchBps == 0 || s.TouchBps == line.TouchBps || retail {
				mg += s.WeightMg
			}
			pcs += s.Pieces
		}
		short := line.WeightMg > mg || (pcs > 0 && line.Pieces > pcs)
		if retail {
			short = mg+pcs == 0 || (pcs > 0 && line.Pieces > pcs) || (pcs == 0 && line.WeightMg > mg)
		}
		if short {
			left := "is no longer in stock in this quantity"
			if slices.Contains(link.Show, "weight") && !retail {
				left = "has only " + qtyLabel(mg, pcs) + touchAt(line.TouchBps) + " left"
			} else if retail && pcs > 0 {
				left = fmt.Sprintf("has only %d pieces left", pcs)
			}
			fail(c, 409, p.Name+" "+left+". Lower it or remove it, and order again.")
			return
		}
		held[line.ProductID] = append(held[line.ProductID], Stock{TouchBps: line.TouchBps, WeightMg: line.WeightMg, Pieces: line.Pieces})
		lines = append(lines, line)
		if total += line.AmountPaise; total > maxMoney {
			fail(c, 400, "This order is too large to take online")
			return
		}
	}
	if online && total < 100 {
		fail(c, 400, "An online payment is ₹1 or more")
		return
	}
	today := "annexprime:web-orders:" + link.ID + ":" + time.Now().UTC().Format(time.DateOnly)
	if n, e := a.bump(ctx, today, 24*time.Hour); e != nil {
		fail(c, 503, "Orders cannot be taken right now; try again")
		return
	} else if n > maxWebOrders {
		fail(c, 429, "This link has taken all the orders it can today. Contact the business directly.")
		return
	}
	now := time.Now().UTC().Truncate(time.Millisecond)
	w := WebOrder{ID: uuid.NewString(), TenantID: link.TenantID, Track: newToken(), LinkID: link.ID, LinkName: link.Name, Metal: metal, Status: "new", Buyer: buyer, Note: in.Note, Lines: lines, TotalPaise: total, CreatedAt: now, UpdatedAt: now}
	if retail {
		w.Kind = Retail
	}
	w.Code = "WEB-" + strings.ToUpper(w.ID[:8])
	w.CustomerID, w.CustomerName, w.Match, w.AnnexName = visit.CustomerID, visit.CustomerName, visit.Match, visit.AnnexName
	w.ShopperID, w.BuyerTID = visit.ShopperID, visit.AnnexTID
	if w.Match == "account" {
		w.CustomerName = a.lookup(ctx, "customers", "name", bson.M{"tid": link.TenantID}, []string{w.CustomerID})[w.CustomerID]
	}
	if w.CustomerID == "" {
		if party, how := a.guessCustomer(ctx, link.TenantID, buyer); how != "" {
			w.CustomerID, w.CustomerName, w.Match = party.ID, party.Name, how
		}
	}
	redirect, reply := "", gin.H{}
	if online && site != nil {
		w.Status, w.Pay = "unpaid", &WebPay{AmountPaise: total, TriedAt: now, State: "pending", Gateway: site.Gateway, Site: site.ID}
		order, page, extra, e := a.siteCheckout(ctx, site, w, company, requestOrigin(c))
		if e != nil {
			operationError(c, e)
			return
		}
		w.Pay.Orders, w.Pay.URL, redirect, reply = []string{order}, page, page, extra
	} else if online {
		order := "AOW" + randomWord(20, payAlphabet)
		page, e := a.checkout(ctx, order, total, "Order "+w.Code+" from "+company.Name, a.siteBase(c)+"/t/"+w.Track, company)
		if e != nil {
			operationError(c, e)
			return
		}
		w.Status, w.Pay, redirect = "unpaid", &WebPay{AmountPaise: total, Orders: []string{order}, URL: page, TriedAt: now, State: "pending"}, page
	}
	if _, err = a.db.Collection("web_orders").InsertOne(ctx, w); err != nil {
		dbError(c, err)
		return
	}
	a.syncShopOrder(ctx, w)
	if _, err = a.db.Collection("links").UpdateOne(ctx, bson.M{"_id": link.ID}, bson.M{"$inc": bson.M{"orders": 1}}); err != nil {
		log.Printf("counting an order on link %s failed: %v", link.ID, err)
	}
	a.saveShopperBuyer(c, visit, buyer)
	a.visitorAudit(c, link.TenantID, buyer.Name, "placed web order", "links", link.ID, w.Code+" on "+link.Name)
	a.shopChanged(link.TenantID)
	if !online {
		a.tellWebOrder(w, "")
		ok(c, 201, "Order "+w.Code+" placed", gin.H{"code": w.Code, "track": w.Track})
		return
	}
	reply["code"], reply["track"], reply["redirectUrl"] = w.Code, w.Track, redirect
	ok(c, 201, "Pay for "+w.Code+" to place it", reply)
}

// tellWebOrder tells the team of a web order: when it is placed, or when an online one is paid.
func (a *App) tellWebOrder(w WebOrder, paid string) {
	a.spawn("web order notice", func() {
		ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
		defer cancel()
		text := "New order " + w.Code + " from " + w.Buyer.Name + " on your link " + w.LinkName
		if paid != "" {
			text += ", paid " + paid + " online"
		}
		a.notice(ctx, w.TenantID, Notice{Kind: noticeOrder, Text: text, Link: "/links?tab=orders", From: w.Buyer.Name, Ref: w.Code}, false)
		a.mailCompany(w.TenantID, "New web order "+w.Code+" on AnnexOne", text+".\r\n\r\nAccept or reject it in AnnexOne under Links, Web orders.\r\n")
	})
}

// refreshWebPay asks PhonePe how an unpaid web order's tries stand, at most every 10 seconds unless forced. Paid, the
// order goes to the team (new) and its share into AnnexOne's books; an order turned down while its payment was open
// gets the money back at once.
func (a *App) refreshWebPay(ctx context.Context, w *WebOrder, force bool) error {
	if w.Pay == nil || w.Pay.State != "pending" || len(w.Pay.Orders) == 0 || (!force && time.Since(w.Pay.CheckedAt) < 10*time.Second) {
		return nil
	}
	now := time.Now().UTC().Truncate(time.Millisecond)
	_, _ = a.db.Collection("web_orders").UpdateOne(ctx, bson.M{"_id": w.ID}, bson.M{"$set": bson.M{"pay.chk": now}})
	w.Pay.CheckedAt = now
	var order string
	var paid PaidBy
	var done bool
	var err error
	if w.Pay.Gateway != "" {
		order, paid, done, err = a.siteFirstPaid(ctx, *w) // the business's own gateway (sites.go)
	} else {
		order, paid, done, err = a.firstPaid(ctx, w.Pay.Orders)
	}
	if err != nil {
		return err
	}
	if order == "" {
		if done {
			if _, e := a.db.Collection("web_orders").UpdateOne(ctx, bson.M{"_id": w.ID, "pay.st": "pending"}, bson.M{"$set": bson.M{"pay.st": "failed", "u_at": now}}); e == nil {
				w.Pay.State = "failed"
			}
		}
		return nil
	}
	set := bson.M{"pay.st": "paid", "pay.paid": paid, "pay.ord": order, "pay.url": "", "u_at": now}
	if w.Status == "unpaid" {
		set["status"] = "new"
	}
	res, err := a.db.Collection("web_orders").UpdateOne(ctx, bson.M{"_id": w.ID, "pay.st": bson.M{"$in": bson.A{"pending", "failed"}}}, bson.M{"$set": set})
	if err != nil || res.ModifiedCount == 0 {
		return err
	}
	w.Pay.State, w.Pay.Paid, w.Pay.Order = "paid", &paid, order
	if w.Status == "unpaid" {
		w.Status = "new"
	}
	a.syncShopOrder(ctx, *w)
	if w.Pay.Gateway == "" { // only AnnexOne's gateway holds a business's share to pay out
		a.recordSplit(ctx, w.TenantID, "web", w.ID, w.Code, w.Buyer.Name, order, w.Pay.AmountPaise, paid)
	}
	if w.Status == "rejected" {
		a.refundWebPay(ctx, w)
		return nil
	}
	a.tellWebOrder(*w, rupees(w.Pay.AmountPaise))
	a.shopChanged(w.TenantID)
	return nil
}

// refundWebPay sends a paid web order's money back on PhonePe and takes the business's share back off its books.
func (a *App) refundWebPay(ctx context.Context, w *WebOrder) error {
	if w.Pay == nil || w.Pay.State != "paid" || w.Pay.Order == "" {
		return nil
	}
	id := w.Pay.RefundID
	if id == "" {
		id = "AOR" + randomWord(20, payAlphabet)
	}
	refund := func() error { return a.refund(ctx, w.Pay.Order, id, w.Pay.AmountPaise) }
	if w.Pay.Gateway != "" {
		refund = func() error { return a.siteRefund(ctx, *w, id) }
	}
	if err := refund(); err != nil {
		_, _ = a.db.Collection("web_orders").UpdateOne(ctx, bson.M{"_id": w.ID}, bson.M{"$set": bson.M{"pay.rf": id}})
		return err
	}
	if _, err := a.db.Collection("web_orders").UpdateOne(ctx, bson.M{"_id": w.ID}, bson.M{"$set": bson.M{"pay.st": "refunded", "pay.rf": id}}); err != nil {
		return err
	}
	w.Pay.State, w.Pay.RefundID = "refunded", id
	a.syncShopOrder(ctx, *w)
	if w.Pay.Gateway == "" {
		a.refundSplit(ctx, w.Pay.Order, id)
	}
	return nil
}

// payWebOrder: POST /api/public/orders/:track/pay opens PhonePe again for an unpaid order, within a day of placing it.
// A try made in the last 15 minutes is given again; an order takes up to 10 tries.
func (a *App) payWebOrder(c *gin.Context) {
	ctx := c.Request.Context()
	var w WebOrder
	if !tokenPattern.MatchString(c.Param("track")) || a.db.Collection("web_orders").FindOne(ctx, bson.M{"trk": c.Param("track")}).Decode(&w) != nil {
		fail(c, 404, "We could not find this order")
		return
	}
	if err := a.refreshWebPay(ctx, &w, true); err != nil {
		log.Printf("payments: checking %s: %v", w.Code, err)
	}
	if w.Status != "unpaid" || w.Pay == nil {
		fail(c, 409, "This order needs no payment now")
		return
	}
	if time.Since(w.CreatedAt) > unpaidLife {
		fail(c, 410, "This order was not paid in time. Place it again.")
		return
	}
	var co Company
	if err := a.readCompany(ctx, w.TenantID, &co); err != nil {
		dbError(c, err)
		return
	}
	if w.Pay.Gateway != "" {
		a.paySiteOrderAgain(c, w, co)
		return
	}
	if w.Pay.State == "pending" && w.Pay.URL != "" && time.Since(w.Pay.TriedAt) < 15*time.Minute {
		ok(c, 200, "Opening PhonePe", gin.H{"redirectUrl": w.Pay.URL})
		return
	}
	if len(w.Pay.Orders) >= 10 {
		fail(c, 429, "This order was tried many times. Contact "+co.Name+".")
		return
	}
	order := "AOW" + randomWord(20, payAlphabet)
	page, err := a.checkout(ctx, order, w.Pay.AmountPaise, "Order "+w.Code+" from "+co.Name, a.siteBase(c)+"/t/"+w.Track, co)
	if err != nil {
		operationError(c, err)
		return
	}
	now := time.Now().UTC().Truncate(time.Millisecond)
	if _, err := a.db.Collection("web_orders").UpdateOne(ctx, bson.M{"_id": w.ID, "status": "unpaid"}, bson.M{"$push": bson.M{"pay.ords": order}, "$set": bson.M{"pay.url": page, "pay.t_at": now, "pay.st": "pending"}}); err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, "Opening PhonePe", gin.H{"redirectUrl": page})
}

// myWebOrders: POST /api/public/links/:token/my-orders {tracks}, My orders on a shop: the orders this browser placed
// on the business's links (it holds their tracking codes), and, for a visitor signed in, their own: placed signed in, or
// accepted under their account.
func (a *App) myWebOrders(c *gin.Context) {
	ctx := c.Request.Context()
	link := c.MustGet("link").(Link)
	var in struct {
		Tracks []string `json:"tracks"`
	}
	if c.ShouldBindJSON(&in) != nil || len(in.Tracks) > 30 {
		fail(c, 400, "Invalid list of orders")
		return
	}
	tracks := slices.DeleteFunc(slices.Clone(in.Tracks), func(t string) bool { return !tokenPattern.MatchString(t) })
	or := bson.A{bson.M{"trk": bson.M{"$in": tracks}}}
	v := a.linkVisit(c, link)
	if v != nil && v.CustomerID != "" {
		or = append(or, bson.M{"cus_id": v.CustomerID, "$or": bson.A{bson.M{"match": bson.M{"$in": bson.A{"customer", "annex"}}}, bson.M{"status": "accepted"}}})
	}
	if v != nil && v.ShopperID != "" {
		or = append(or, bson.M{"shp": v.ShopperID})
	}
	if v != nil && v.AnnexTID != "" {
		or = append(or, bson.M{"by_tid": v.AnnexTID})
	}
	cur, err := a.db.Collection("web_orders").Find(ctx, bson.M{"tid": link.TenantID, "$or": or}, options.Find().SetSort(bson.D{{Key: "c_at", Value: -1}}).SetLimit(60))
	rows := []WebOrder{}
	if err == nil {
		err = cur.All(ctx, &rows)
	}
	if err != nil {
		dbError(c, err)
		return
	}
	out, paid := make([]gin.H, 0, len(rows)), a.webPaid(ctx, rows)
	for _, w := range rows {
		var pieces int64
		names := []string{}
		for _, l := range w.Lines {
			pieces += max(l.Pieces, 1)
			if len(names) < 3 {
				names = append(names, l.Name)
			}
		}
		row := gin.H{"code": w.Code, "track": w.Track, "status": a.webStatus(ctx, w), "kind": w.Kind, "totalPaise": w.TotalPaise, "paidPaise": paid[w.ID], "items": len(w.Lines), "pieces": pieces, "names": names, "linkName": w.LinkName, "createdAt": w.CreatedAt}
		if w.Pay != nil {
			row["pay"] = w.Pay.State
		}
		out = append(out, row)
	}
	ok(c, 200, fmt.Sprintf("%d orders", len(out)), gin.H{"orders": out, "summary": shopSummary(out), "visitor": shopperView(v)})
}

// webStatus says how far a web order has got. Once accepted the order itself says; a deleted one is cancelled.
func (a *App) webStatus(ctx context.Context, w WebOrder) string {
	if w.Status == "unpaid" && time.Since(w.CreatedAt) > unpaidLife {
		return "expired" // never paid
	}
	if w.OrderID == "" {
		return w.Status
	}
	o, err := a.findRecord(ctx, "orders", bson.M{"_id": w.OrderID, "tid": w.TenantID, "is_delete": bson.M{"$ne": true}}, options.FindOne().SetProjection(bson.M{"status": 1}))
	if err != nil {
		return "cancelled"
	}
	return o.Status
}

// trackWebOrder is the buyer's tracking page: anyone with the code sees the order, and nothing else.
// It outlives the link, so a link's end does not cost a buyer their order's status.
func (a *App) trackWebOrder(c *gin.Context) {
	ctx := c.Request.Context()
	var w WebOrder
	err := mongo.ErrNoDocuments
	if tokenPattern.MatchString(c.Param("track")) {
		err = a.db.Collection("web_orders").FindOne(ctx, bson.M{"trk": c.Param("track")}).Decode(&w)
	}
	if errors.Is(err, mongo.ErrNoDocuments) {
		fail(c, 404, "We could not find this order. Check the address you were given.")
		return
	}
	if err != nil {
		dbError(c, err)
		return
	}
	if err = a.refreshWebPay(ctx, &w, false); err != nil {
		log.Printf("payments: checking %s: %v", w.Code, err)
	}
	var company Company
	if err = a.readCompany(ctx, w.TenantID, &company); err != nil {
		dbError(c, err)
		return
	}
	lines := make([]WebLine, len(w.Lines))
	for i, l := range w.Lines {
		lines[i] = WebLine{Name: l.Name, Code: l.Code, Variant: l.Variant, TouchBps: l.TouchBps, WeightMg: l.WeightMg, Pieces: l.Pieces, PricePaise: l.PricePaise, AmountPaise: l.AmountPaise, Note: l.Note}
		if w.Kind == Retail {
			lines[i].TouchBps, lines[i].WeightMg = 0, 0 // a retail buyer bought pieces at a price
		}
	}
	code := a.lookup(ctx, "orders", "code", bson.M{"tid": w.TenantID}, []string{w.OrderID})[w.OrderID]
	page := gin.H{"code": w.Code, "status": a.webStatus(ctx, w), "kind": w.Kind, "totalPaise": w.TotalPaise, "name": w.Buyer.Name, "metal": w.Metal, "lines": lines, "note": w.Note, "reason": w.Reason, "orderCode": code, "createdAt": w.CreatedAt, "seller": sellerOf(company), "canCancel": w.Status == "new" || w.Status == "unpaid"}
	if w.Pay != nil {
		pay := gin.H{"state": w.Pay.State, "amountPaise": w.Pay.AmountPaise}
		if w.Pay.Paid != nil {
			pay["at"], pay["mode"] = w.Pay.Paid.At, w.Pay.Paid.Mode
		}
		page["pay"] = pay
		online := a.onlineFor(ctx, company)
		if w.Pay.Gateway != "" {
			s, e := a.companySite(ctx, w.TenantID, w.Pay.Site)
			online = e == nil && a.siteOnline(&s)
			pay["gateway"] = w.Pay.Gateway
		}
		page["canPay"] = w.Status == "unpaid" && time.Since(w.CreatedAt) < unpaidLife && online
	}
	// Payment links the business made for this order: paid or open, each to pay on its own page.
	var asks []PayLink
	if cur, e := a.db.Collection("pay_links").Find(ctx, bson.M{"tid": w.TenantID, "web_id": w.ID, "st": bson.M{"$in": bson.A{"open", "claimed", "paid"}}}, options.Find().SetSort(bson.D{{Key: "c_at", Value: -1}}).SetLimit(10)); e == nil && cur.All(ctx, &asks) == nil {
		list := []gin.H{}
		for _, l := range asks {
			list = append(list, gin.H{"token": l.Token, "code": l.Code, "amountPaise": l.AmountPaise, "status": l.shown().Status})
		}
		page["payLinks"] = list
	}
	c.Header("Cache-Control", "no-store")
	ok(c, 200, w.Code, page)
}

// listWebOrders lists a company's web orders, newest first, with how far each accepted one has got.
func (a *App) listWebOrders(c *gin.Context) {
	if !requireWrite(c, "orders") {
		return
	}
	limit, good := listLimit(c, 500)
	if !good {
		return
	}
	ctx := c.Request.Context()
	// An online order never paid within a day is no order: the team does not see it.
	cur, err := a.db.Collection("web_orders").Find(ctx, bson.M{"tid": tenant(c), "$nor": bson.A{bson.M{"status": "unpaid", "c_at": bson.M{"$lt": time.Now().Add(-unpaidLife)}}}}, options.Find().SetSort(bson.D{{Key: "c_at", Value: -1}}).SetLimit(limit))
	if err != nil {
		dbError(c, err)
		return
	}
	rows := []WebOrder{}
	if err = cur.All(ctx, &rows); err != nil {
		dbError(c, err)
		return
	}
	ids := []string{}
	for _, w := range rows {
		if w.OrderID != "" {
			ids = append(ids, w.OrderID)
		}
	}
	orders, err := a.recordsByID(ctx, tenant(c), "orders", ids)
	if err != nil {
		dbError(c, err)
		return
	}
	// The order's code and the customer's name are read from them, deleted ones too.
	parties := []string{}
	for _, w := range rows {
		parties = append(parties, w.CustomerID)
	}
	codes, names := a.lookup(ctx, "orders", "code", bson.M{"tid": tenant(c)}, ids), a.lookup(ctx, "customers", "name", bson.M{"tid": tenant(c)}, parties)
	for i := range rows {
		rows[i].OrderCode, rows[i].CustomerName = codes[rows[i].OrderID], names[rows[i].CustomerID]
		if rows[i].OrderID != "" {
			rows[i].OrderStatus = "cancelled"
			if o, found := orders[rows[i].OrderID]; found {
				rows[i].OrderStatus = o.Status
			}
		}
	}
	ok(c, 200, fmt.Sprintf("%d web orders", len(rows)), rows)
}

// heaviestTouch is the product's stock line with the most weight, or 0 with no stock.
func heaviestTouch(p Record) int64 {
	var touch, held int64
	for _, s := range p.Stocks {
		if s.WeightMg > held {
			touch, held = s.TouchBps, s.WeightMg
		}
	}
	return touch
}

// acceptWebOrder turns a web order into an order in the books, under the customer the team chose, or a new
// customer made from what the buyer typed. Lines take the product's sale wastage and no labour rate, like a
// line added by hand; the team prices them on the order. An order moves no stock until it is invoiced.
func (a *App) acceptWebOrder(c *gin.Context) {
	if !requireWrite(c, "orders") {
		return
	}
	var in struct {
		CustomerID string  `json:"customerId"` // blank: a new customer
		Touches    []int64 `json:"touches"`    // by line; 0 keeps what the line holds
		Weights    []int64 `json:"weights"`    // by line, mg: a retail line without a weight needs one
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid answer", err)
		return
	}
	if in.CustomerID == "" && !requireWrite(c, "customers") {
		return
	}
	for _, t := range in.Touches {
		if t < 0 || t > 10000 {
			fail(c, 400, "Touch must be between 0.01 and 100%")
			return
		}
	}
	for _, wt := range in.Weights {
		if wt < 0 || wt > maxWeight {
			fail(c, 400, "A weight is outside the supported range")
			return
		}
	}
	var w WebOrder
	var order Record
	var made []Record
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		made, w = nil, WebOrder{} // a retried transaction starts again
		if e := a.db.Collection("web_orders").FindOne(ctx, bson.M{"_id": c.Param("id"), "tid": tenant(c)}).Decode(&w); e != nil {
			return e
		}
		if w.Status != "new" {
			return businessError("This order has already been answered")
		}
		now := time.Now().UTC().Truncate(time.Millisecond)
		var party Record
		if in.CustomerID != "" {
			var e error
			if party, e = a.getRecord(ctx, tenant(c), "customers", in.CustomerID); e != nil {
				return businessError("Select a customer from this company")
			}
			if e = a.partyIn(ctx, tenant(c), party.ID, w.Metal); e != nil {
				return e
			}
		} else {
			party = Record{ID: uuid.NewString(), TenantID: tenant(c), Kind: "customers", Name: w.Buyer.Name, BusinessName: w.Buyer.Business, Email: w.Buyer.Email, Phones: []string{w.Buyer.Phone}, Address: w.Buyer.Address, City: w.Buyer.City, State: w.Buyer.State, GSTIN: w.Buyer.GSTIN, Metals: []Metal{w.Metal}, Status: "active", Date: istDate(now), CreatedAt: now, UpdatedAt: now}
			party.Code = kinds["customers"] + "-" + strings.ToUpper(party.ID[:8])
			if e := validateRecord(party); e != nil {
				return e
			}
			if e := a.saveRecord(ctx, party); e != nil {
				return e
			}
			if e := a.auditChange(ctx, c, "created customers", "customers", party.ID, party.Code+" · from "+w.Code, nil, party); e != nil {
				return e
			}
			made = append(made, party)
		}
		notes := "From " + w.Code + "."
		if w.Kind == Retail {
			notes = "Retail order " + w.Code + ", " + rupees(w.TotalPaise) + " at its prices a piece."
		}
		if w.Pay != nil && w.Pay.State == "paid" && w.Pay.Paid != nil {
			notes += " Paid " + rupees(w.Pay.AmountPaise) + " online on PhonePe through AnnexOne (" + cmpOr(w.Pay.Paid.Ref, w.Pay.Order) + "); AnnexOne pays it out to you."
		}
		order = Record{ID: uuid.NewString(), TenantID: tenant(c), Kind: "orders", Metal: w.Metal, Status: "open", WebOrderID: w.ID, CustomerID: party.ID, CustomerName: party.Name, Notes: shortText(strings.TrimSpace(notes+" "+w.Note), 2000), Date: istDate(now), CreatedAt: now, UpdatedAt: now}
		s, e := a.settingsFor(ctx, tenant(c))
		if e != nil {
			return e
		}
		imitation := isImitation(s, w.Metal)
		order.Code = kinds["orders"] + "-" + strings.ToUpper(order.ID[:8])
		for i, l := range w.Lines {
			p, e := a.getRecord(ctx, tenant(c), "products", l.ProductID)
			if e != nil {
				return businessError(l.Name + " is no longer available. Reject this order, or restore the product.")
			}
			touch := l.TouchBps
			if i < len(in.Touches) && in.Touches[i] > 0 {
				touch = in.Touches[i]
			}
			if imitation {
				touch = 0 // an imitation metal has no touch
			} else if touch == 0 {
				touch = heaviestTouch(p)
			}
			if touch == 0 && !imitation {
				return businessError(l.Name + " holds no stock to take a touch from. Enter its touch.")
			}
			weight := l.WeightMg
			if i < len(in.Weights) && in.Weights[i] > 0 {
				weight = in.Weights[i]
			}
			if weight == 0 && w.Kind == Retail {
				weight = pieceWeight(p) * l.Pieces
			}
			if weight < 1 && !imitation {
				return businessError(l.Name + ": enter the weight of its " + fmt.Sprint(l.Pieces) + " pieces")
			}
			line := Line{ProductID: p.ID, TouchBps: touch, WeightMg: weight, WastageBps: p.SaleWastageBps, RateType: "weight", Pieces: l.Pieces, Label: l.Variant}
			// A retail line keeps the buyer's price a piece: its rate is that price before GST, which the order adds back.
			if w.Kind == Retail {
				line.WastageBps, line.RateType, line.RatePaise = 0, "piece", (l.PricePaise*10000+(10000+p.TaxBps)/2)/(10000+p.TaxBps)
			}
			order.Lines = append(order.Lines, line)
		}
		if e := a.priceLines(ctx, tenant(c), &order); e != nil {
			return e
		}
		if e := validateRecord(order); e != nil {
			return e
		}
		if e := a.saveRecord(ctx, order); e != nil {
			return e
		}
		if e := a.auditChange(ctx, c, "created orders", "orders", order.ID, order.Code+" · from "+w.Code, nil, order); e != nil {
			return e
		}
		before := w
		w.Status, w.OrderID, w.OrderCode, w.CustomerID, w.CustomerName, w.UpdatedAt = "accepted", order.ID, order.Code, party.ID, party.Name, now
		a.shopperAccepted(ctx, w)
		if _, e := a.db.Collection("web_orders").ReplaceOne(ctx, bson.M{"_id": w.ID, "tid": tenant(c)}, w); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "accepted web order", "links", w.ID, w.Code+" · "+order.Code, before, w)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	a.syncShopOrder(c.Request.Context(), w)
	a.indexRecords(append(made, order)...)
	ok(c, 200, "Order "+order.Code+" made from "+w.Code, order)
}

// pieceWeight is one piece of a product as its stock says: its weight over its pieces, 0 when it counts none.
func pieceWeight(p Record) int64 {
	var mg, pcs int64
	for _, s := range p.Stocks {
		mg, pcs = mg+s.WeightMg, pcs+s.Pieces
	}
	if pcs < 1 {
		return 0
	}
	return mg / pcs
}

// rejectWebOrder turns an order down; the buyer sees the reason on their tracking page. An order paid online gets its
// money back on PhonePe first: if PhonePe refuses, the order stays as it is. An unpaid one is simply closed.
func (a *App) rejectWebOrder(c *gin.Context) {
	if !requireWrite(c, "orders") {
		return
	}
	var in struct {
		Reason string `json:"reason"`
	}
	if c.ShouldBindJSON(&in) != nil || len(in.Reason) > 300 {
		fail(c, 400, "Keep the reason to 300 characters")
		return
	}
	var w WebOrder
	ctx := c.Request.Context()
	if err := a.db.Collection("web_orders").FindOne(ctx, bson.M{"_id": c.Param("id"), "tid": tenant(c)}).Decode(&w); err != nil {
		dbError(c, err)
		return
	}
	_ = a.refreshWebPay(ctx, &w, true)
	if w.Status != "new" && w.Status != "unpaid" {
		fail(c, 409, "This order has already been answered")
		return
	}
	refunded := false
	if w.Pay != nil && w.Pay.State == "paid" {
		if err := a.refundWebPay(ctx, &w); err != nil {
			operationError(c, err)
			return
		}
		refunded = true
	}
	err := a.tx(ctx, func(ctx context.Context) error {
		w = WebOrder{}
		if e := a.db.Collection("web_orders").FindOne(ctx, bson.M{"_id": c.Param("id"), "tid": tenant(c)}).Decode(&w); e != nil {
			return e
		}
		if w.Status != "new" && w.Status != "unpaid" {
			return businessError("This order has already been answered")
		}
		before := w
		w.Status, w.Reason, w.UpdatedAt = "rejected", strings.TrimSpace(in.Reason), time.Now().UTC().Truncate(time.Millisecond)
		if _, e := a.db.Collection("web_orders").ReplaceOne(ctx, bson.M{"_id": w.ID, "tid": tenant(c)}, w); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "rejected web order", "links", w.ID, w.Code, before, w)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	a.syncShopOrder(ctx, w)
	if refunded {
		ok(c, 200, "Order "+w.Code+" rejected; "+rupees(w.Pay.AmountPaise)+" goes back to the buyer on PhonePe", nil)
		return
	}
	ok(c, 200, "Order "+w.Code+" rejected", nil)
}
