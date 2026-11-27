package app

import (
	"bytes"
	"context"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"html"
	"io"
	"log"
	"maps"
	"math"
	"net/http"
	"net/url"
	"os"
	"path"
	"path/filepath"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// Sites (2026-11-26): websites made in AnnexOne Desktop's site builder. The desktop app uploads a site only once it has
// built it: its files, the values of its secret env variables, its local variables' defaults, its pricing rules and how
// it is paid. A shopping link picks a site as its template and shows it at its own address, <slug>.<DOMAIN> (or
// /w/<token>/ on a server without a DOMAIN); the link sets the local variables, never the env ones.
//
// The site's own script (the builder's site.js) reads the link's products and places, tracks, pays for and cancels
// orders through the public link API (links.go). The server works out every price from the rules (expr.go) and talks to
// the payment gateway, Razorpay or PhonePe, on the business's own account with the env values, which never leave it.
// An account builds defaultSites sites unless its plan says more or fewer; root builds any number.

const (
	defaultSites  = 3
	maxSiteFiles  = 400
	maxSiteBytes  = 40 << 20 // the whole site, decoded
	maxSiteFile   = 10 << 20
	maxSiteUpload = 60 << 20 // the upload, as base64 in JSON
	maxSiteVars   = 50
	maxSiteRules  = 50
)

// SiteRule is one pricing rule: a name and its formula, worked out in order, each seeing the ones before. The rule named
// "price" is a piece's price in rupees: a site with one sells retail (a price a piece); one without takes orders by
// weight that the business prices, as wholesale links do.
type SiteRule struct {
	Name string `bson:"name" json:"name"`
	Expr string `bson:"expr" json:"expr"`
}

// Site is one uploaded site of a company. Env holds each secret sealed under the server key; only their names are sent.
type Site struct {
	ID          string            `bson:"_id" json:"id"`
	TenantID    string            `bson:"tid" json:"-"`
	Owner       string            `bson:"own" json:"-"`
	Name        string            `bson:"name" json:"name"`
	Title       string            `bson:"title,omitempty" json:"title,omitempty"`
	About       string            `bson:"desc,omitempty" json:"description"` // for search, when its link has none
	Keywords    []string          `bson:"kw,omitempty" json:"keywords,omitempty"`
	Author      string            `bson:"author,omitempty" json:"author,omitempty"`
	OGImage     string            `bson:"og_img,omitempty" json:"ogImage,omitempty"`
	Version     int               `bson:"ver,omitempty" json:"version"`
	Files     int               `bson:"files,omitempty" json:"files"`
	Bytes     int64             `bson:"bytes,omitempty" json:"bytes"`
	Env       map[string][]byte `bson:"env,omitempty" json:"-"`
	EnvNames  []string          `bson:"-" json:"env"`
	Vars      map[string]string `bson:"vars,omitempty" json:"vars"`
	Rules     []SiteRule        `bson:"rules,omitempty" json:"rules"`
	Gateway   string            `bson:"gw,omitempty" json:"gateway"` // razorpay, phonepe, or blank: no online payment
	Pay       string            `bson:"pay,omitempty" json:"pay"`    // a priced site's orders: online, both or later
	// Tables: the site's own database (sitedata.go), their rows in DataFile under UPLOAD_DIR/sitedata.
	Tables    []SiteTable       `bson:"tbl,omitempty" json:"tables"`
	DataFile  string            `bson:"dbf,omitempty" json:"-"`
	By        string            `bson:"by,omitempty" json:"-"`
	CreatedAt time.Time         `bson:"c_at" json:"createdAt"`
	UpdatedAt time.Time         `bson:"u_at" json:"updatedAt"`
}

var (
	varName = regexp.MustCompile(`^[A-Za-z_][A-Za-z0-9_]{0,39}$`)
	envName = regexp.MustCompile(`^[A-Z][A-Z0-9_]{1,39}$`)
	// siteTypes are the files a site may hold, by extension, and what they are served as.
	siteTypes = map[string]string{
		".html": "text/html; charset=utf-8", ".css": "text/css; charset=utf-8", ".js": "text/javascript; charset=utf-8", ".json": "application/json",
		".txt": "text/plain; charset=utf-8", ".xml": "application/xml", ".png": "image/png", ".jpg": "image/jpeg", ".jpeg": "image/jpeg",
		".webp": "image/webp", ".gif": "image/gif", ".svg": "image/svg+xml", ".ico": "image/x-icon", ".avif": "image/avif",
		".woff": "font/woff", ".woff2": "font/woff2", ".mp4": "video/mp4", ".webm": "video/webm",
	}
	// gatewayEnv are the env variables each gateway needs, as the builder names them.
	gatewayEnv = map[string][]string{
		"razorpay": {"RAZORPAY_KEY_ID", "RAZORPAY_KEY_SECRET"},
		"phonepe":  {"PHONEPE_CLIENT_ID", "PHONEPE_CLIENT_SECRET"},
	}
	// productFields are the names a rule reads of a product (productVars).
	productFields = []string{"weight", "stock", "pieces", "touch", "rate", "wastage", "tax", "labour", "labourUnit", "retailWastage", "name", "code", "category", "metal", "purity"}
)

func (s Site) shown() Site {
	s.EnvNames = append([]string{}, slices.Sorted(maps.Keys(s.Env))...) // [] rather than null for a site without any
	return s
}

func (s *Site) priced() bool {
	return s != nil && slices.ContainsFunc(s.Rules, func(r SiteRule) bool { return r.Name == "price" })
}

func (a *App) siteDir(id string) string { return filepath.Join(a.cfg.UploadDir, "sites", id) }

func (a *App) siteEnv(s *Site, name string) string {
	if s == nil || len(s.Env[name]) == 0 {
		return ""
	}
	return a.openSecret("site:"+s.ID+":"+name, s.Env[name])
}

// companySite is one of the company's sites.
func (a *App) companySite(ctx context.Context, tid, id string) (Site, error) {
	var s Site
	err := a.db.Collection("sites").FindOne(ctx, bson.M{"_id": id, "tid": tid}).Decode(&s)
	return s, err
}

// linkSite is the site a shopping link shows; nil for a link without one.
func (a *App) linkSite(ctx context.Context, l Link) (*Site, error) {
	if l.Site == "" {
		return nil, nil
	}
	s, err := a.companySite(ctx, l.TenantID, l.Site)
	if errors.Is(err, mongo.ErrNoDocuments) {
		return nil, nil
	}
	return &s, err
}

// linkVars are a link's local variables: the site's defaults, with the link's own values over them.
func linkVars(s *Site, l Link) map[string]string {
	out := map[string]string{}
	if s == nil {
		return out
	}
	for k, v := range s.Vars {
		out[k] = v
		if own, set := l.Vars[k]; set {
			out[k] = own
		}
	}
	return out
}

// cleanLinkVars keeps the values a link gives the site's local variables.
func cleanLinkVars(s Site, in map[string]string) (map[string]string, error) {
	out := map[string]string{}
	for k, v := range in {
		if _, known := s.Vars[k]; !known {
			continue // a variable the site no longer has
		}
		if v = strings.TrimSpace(v); len(v) > 500 {
			return nil, businessError("Keep " + k + " to 500 characters")
		}
		out[k] = v
	}
	return out, nil
}

// productVars are what a rule reads of a product: weight is a piece's (its whole stock when pieces are not counted).
func productVars(p Record) map[string]any {
	var mg, pcs int64
	for _, s := range p.Stocks {
		mg, pcs = mg+s.WeightMg, pcs+s.Pieces
	}
	each := pieceWeight(p)
	if pcs == 0 {
		each = mg
	}
	v := map[string]any{
		"weight": float64(each) / 1000, "stock": float64(mg) / 1000, "pieces": float64(pcs), "touch": float64(heaviestTouch(p)) / 100,
		"rate": float64(p.SaleRatePaise) / 100, "wastage": float64(p.SaleWastageBps) / 100, "tax": float64(p.TaxBps) / 100,
		"labour": 0.0, "labourUnit": "", "retailWastage": 0.0,
		"name": p.Name, "code": p.Code, "category": p.Category, "metal": string(p.Metal), "purity": p.Purity,
	}
	if p.Retail != nil {
		v["labour"], v["labourUnit"], v["retailWastage"] = float64(p.Retail.RatePaise)/100, p.Retail.Unit, float64(p.Retail.WastageBps)/100
	}
	return v
}

// siteVars adds the link's local variables (numbers where they read as one) to a product's.
func siteVars(base map[string]any, vars map[string]string) map[string]any {
	for k, v := range vars {
		if _, taken := base[k]; taken {
			continue // a product's own field wins over a variable of the same name
		}
		if n, err := strconv.ParseFloat(strings.TrimSpace(v), 64); err == nil {
			base[k] = n
		} else {
			base[k] = v
		}
	}
	return base
}

// calc works out the site's rules for a product, in order. A rule that fails is left out, and so are the rules after it
// that need it; the product then has no price online.
func (s *Site) calc(p Record, vars map[string]string) map[string]any {
	out := map[string]any{}
	if s == nil || len(s.Rules) == 0 {
		return out
	}
	env := siteVars(productVars(p), vars)
	for _, r := range s.Rules {
		v, err := evalExpr(r.Expr, env)
		if err != nil {
			continue
		}
		if n, isNum := v.(float64); isNum {
			v = math.Round(n*100) / 100
		}
		env[r.Name], out[r.Name] = v, v
	}
	return out
}

// sitePrice is a piece's price in paise by the price rule; 0 when it has none.
func sitePrice(calc map[string]any) int64 {
	n, isNum := calc["price"].(float64)
	if !isNum || n <= 0 || n*100 > float64(maxMoney) {
		return 0
	}
	return int64(math.Round(n * 100))
}

// ----- AnnexOne Desktop: /api/printer/sites -----

// siteRoom is how many sites the account may still build; -1: any number.
func (a *App) siteRoom(c *gin.Context, tid string) (left, most int, err error) {
	x, err := a.accessOf(c)
	if err != nil {
		return 0, 0, err
	}
	if x.MaxSites < 0 {
		return -1, -1, nil
	}
	owner, err := a.ownerOf(c.Request.Context(), tid)
	if err != nil {
		return 0, 0, err
	}
	n, err := a.db.Collection("sites").CountDocuments(c.Request.Context(), bson.M{"own": owner})
	return max(x.MaxSites-int(n), 0), x.MaxSites, err
}

// printerSites: GET /api/printer/sites, the company's sites and how many the account can build.
func (a *App) printerSites(c *gin.Context) {
	tid := printerOf(c).TenantID
	var list []Site
	cur, err := a.db.Collection("sites").Find(c.Request.Context(), bson.M{"tid": tid}, options.Find().SetSort(bson.D{{Key: "c_at", Value: 1}}))
	if err == nil {
		err = cur.All(c.Request.Context(), &list)
	}
	if err != nil {
		dbError(c, err)
		return
	}
	for i := range list {
		list[i] = list[i].shown()
	}
	left, most, err := a.siteRoom(c, tid)
	if err != nil {
		fail(c, 503, "Could not check your plan; try again in a moment")
		return
	}
	ok(c, 200, fmt.Sprintf("%d sites", len(list)), gin.H{"sites": list, "left": left, "max": most, "domain": a.cfg.Domain})
}

type siteFile struct {
	Path string `json:"path"`
	Data string `json:"data"` // base64
}

// siteUpload is a built site as AnnexOne Desktop sends it. Env: values typed now (blank keeps the stored one);
// EnvNames: every env variable the site has (stored ones not named are dropped).
type siteUpload struct {
	Name        string   `json:"name"`
	Title       string   `json:"title"`
	Description string   `json:"description"` // what search shows of a shop with this site when its link has none
	Keywords    []string `json:"keywords"`
	Author      string   `json:"author"`
	OGImage     string   `json:"ogImage"`

	Files    []siteFile        `json:"files"`
	Env      map[string]string `json:"env"`
	EnvNames []string          `json:"envNames"`
	Vars     map[string]string `json:"vars"`
	Rules    []SiteRule        `json:"rules"`
	Gateway  string            `json:"gateway"`
	Pay      string            `json:"pay"`
	Tables   []SiteTable       `json:"tables"` // the site's database, rows included (sitedata.go)
}

// printerSaveSite: POST /api/printer/sites makes a site, PUT /api/printer/sites/:id uploads a new build of one.
func (a *App) printerSaveSite(c *gin.Context) {
	dev, u, ctx := printerOf(c), actor(c), c.Request.Context()
	var in siteUpload
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid site", err)
		return
	}
	var s Site
	now := time.Now().UTC().Truncate(time.Millisecond)
	if id := c.Param("id"); id != "" {
		var err error
		if s, err = a.companySite(ctx, dev.TenantID, id); err != nil {
			dbError(c, err)
			return
		}
	} else {
		left, most, err := a.siteRoom(c, dev.TenantID)
		if err != nil {
			fail(c, 503, "Could not check your plan; try again in a moment")
			return
		}
		if left == 0 {
			fail(c, 402, fmt.Sprintf("Your plan builds up to %d sites. Delete one, or ask AnnexOne to change your plan.", most))
			return
		}
		owner, err := a.ownerOf(ctx, dev.TenantID)
		if err != nil {
			dbError(c, err)
			return
		}
		s = Site{ID: uuid.NewString(), TenantID: dev.TenantID, Owner: owner, CreatedAt: now}
	}
	before := s
	if msg := a.fillSite(&s, in); msg != "" {
		fail(c, 400, msg)
		return
	}
	files, total, msg := cleanSiteFiles(in.Files)
	if msg != "" {
		fail(c, 400, msg)
		return
	}
	tables, msg := cleanSiteTables(in.Tables)
	if msg != "" {
		fail(c, 400, msg)
		return
	}
	if err := a.writeSite(s.ID, files); err != nil {
		log.Printf("sites: writing %s: %v", s.ID, err)
		fail(c, 500, "The site could not be saved on the server; try again")
		return
	}
	dataFile, err := a.writeSiteData(ctx, s.ID, s.Version+1, tables)
	if err != nil {
		log.Printf("sites: writing the database of %s: %v", s.ID, err)
		fail(c, 400, "The site's database could not be written: "+err.Error())
		return
	}
	for i := range tables {
		tables[i].Rows = nil
	}
	s.Tables, s.DataFile = tables, dataFile
	s.Version, s.Files, s.Bytes, s.By, s.UpdatedAt = s.Version+1, len(files), total, u.Name, now
	if _, err := a.db.Collection("sites").ReplaceOne(ctx, bson.M{"_id": s.ID}, s, options.Replace().SetUpsert(true)); err != nil {
		dbError(c, err)
		return
	}
	_ = a.auditChange(ctx, c, "uploaded site", "links", s.ID, s.Name, before.shown(), s.shown())
	a.changed(s.TenantID, "links", "")
	ok(c, 200, fmt.Sprintf("%s is on the server (version %d)", s.Name, s.Version), s.shown())
}

// fillSite checks a site's name, variables, rules and payment, and copies them on; a message says what is wrong.
func (a *App) fillSite(s *Site, in siteUpload) string {
	s.Name = strings.TrimSpace(in.Name)
	if n := len([]rune(s.Name)); n < 2 || n > 60 {
		return "A site's name is 2–60 characters"
	}
	if s.About = strings.Join(strings.Fields(in.Description), " "); len([]rune(s.About)) > 300 {
		return "Keep a site's description to 300 characters"
	}
	s.Title = clipText(in.Title, 80)
	s.Author = clipText(in.Author, 80)
	s.OGImage = shortText(in.OGImage, 300)
	if len(in.Keywords) > 30 {
		return "Use up to 30 SEO keywords"
	}
	kw := make([]string, 0, len(in.Keywords))
	for _, k := range in.Keywords {
		if k = clipText(k, 40); k != "" {
			kw = append(kw, k)
		}
	}
	s.Keywords = kw
	if len(in.Vars) > maxSiteVars || len(in.EnvNames) > maxSiteVars {
		return fmt.Sprintf("A site has up to %d variables of each kind", maxSiteVars)
	}
	vars := map[string]string{}
	for k, v := range in.Vars {
		if !varName.MatchString(k) || slices.Contains(productFields, k) {
			return "Variable " + shortText(k, 40) + ": a name is letters, numbers and _, starting with a letter, and not a product field"
		}
		if len(v) > 500 {
			return "Keep variable " + k + " to 500 characters"
		}
		vars[k] = strings.TrimSpace(v)
	}
	env := map[string][]byte{}
	for _, k := range in.EnvNames {
		if !envName.MatchString(k) {
			return "Env variable " + shortText(k, 40) + ": a name is capital letters, numbers and _"
		}
		value := in.Env[k]
		if len(value) > 2000 {
			return "Keep " + k + " to 2,000 characters"
		}
		if value == "" {
			if old, kept := s.Env[k]; kept {
				env[k] = old
			}
			continue
		}
		sealed, err := a.sealSecret("site:"+s.ID+":"+k, value)
		if err != nil {
			return "The server could not keep " + k + " safe; try again"
		}
		env[k] = sealed
	}
	if len(in.Rules) > maxSiteRules {
		return fmt.Sprintf("A site has up to %d pricing rules", maxSiteRules)
	}
	// Each rule is tried on a product of zeros, so a name it does not know is caught now rather than on the shop.
	try, seen := siteVars(productVars(Record{}), vars), map[string]bool{}
	rules := []SiteRule{}
	for _, r := range in.Rules {
		r.Name, r.Expr = strings.TrimSpace(r.Name), strings.TrimSpace(r.Expr)
		if !varName.MatchString(r.Name) || seen[r.Name] || slices.Contains(productFields, r.Name) {
			return "Rule " + shortText(r.Name, 40) + ": give each rule its own name of letters, numbers and _"
		}
		v, err := evalExpr(r.Expr, try)
		if err != nil && !strings.Contains(err.Error(), "divides by zero") {
			return "Rule " + r.Name + ": " + err.Error()
		}
		if v == nil {
			v = 0.0
		}
		seen[r.Name], try[r.Name] = true, v
		rules = append(rules, r)
	}
	switch in.Gateway {
	case "", "razorpay", "phonepe":
	default:
		return "The gateway is Razorpay, PhonePe or none"
	}
	for _, k := range gatewayEnv[in.Gateway] {
		if len(env[k]) == 0 {
			return k + " is needed for " + map[string]string{"razorpay": "Razorpay", "phonepe": "PhonePe"}[in.Gateway] + ": add it under Env variables"
		}
	}
	pay := cmpOr(in.Pay, PayLater)
	if in.Gateway == "" {
		pay = PayLater
	}
	if pay != PayOnline && pay != PayBoth && pay != PayLater {
		return "Choose how orders are paid: online, online or later, or later"
	}
	s.Vars, s.Env, s.Rules, s.Gateway, s.Pay = vars, env, rules, in.Gateway, pay
	return ""
}

type cleanFile struct {
	path string
	data []byte
}

// cleanSiteFiles decodes and checks a build's files: plain paths inside the site, of the types sites hold, with an
// index.html at the top.
func cleanSiteFiles(in []siteFile) ([]cleanFile, int64, string) {
	if len(in) < 1 || len(in) > maxSiteFiles {
		return nil, 0, fmt.Sprintf("A site has 1 to %d files", maxSiteFiles)
	}
	var out []cleanFile
	var total int64
	seen := map[string]bool{}
	for _, f := range in {
		p := strings.TrimPrefix(path.Clean("/"+strings.ReplaceAll(f.Path, "\\", "/")), "/")
		if p == "" || strings.ContainsAny(p, ":\x00") || strings.Contains("/"+p, "/.") || !filepath.IsLocal(filepath.FromSlash(p)) || seen[strings.ToLower(p)] {
			return nil, 0, "A file has a path the site cannot hold: " + shortText(f.Path, 80)
		}
		if _, known := siteTypes[strings.ToLower(path.Ext(p))]; !known {
			return nil, 0, "Sites hold pages, styles, scripts, images, fonts and videos; " + shortText(p, 80) + " is none of them"
		}
		data, err := base64.StdEncoding.DecodeString(f.Data)
		if err != nil || len(data) > maxSiteFile {
			return nil, 0, fmt.Sprintf("%s is unreadable or over %d MB", shortText(p, 80), maxSiteFile>>20)
		}
		if total += int64(len(data)); total > maxSiteBytes {
			return nil, 0, fmt.Sprintf("A site is up to %d MB in all", maxSiteBytes>>20)
		}
		seen[strings.ToLower(p)] = true
		out = append(out, cleanFile{p, data})
	}
	if !seen["index.html"] {
		return nil, 0, "The build has no index.html"
	}
	return out, total, ""
}

// writeSite puts a build's files in place of the site's last ones: written to a folder of their own, then swapped in.
func (a *App) writeSite(id string, files []cleanFile) error {
	dir := a.siteDir(id)
	next, old := dir+".new-"+randomWord(6, payAlphabet), dir+".old-"+randomWord(6, payAlphabet)
	for _, f := range files {
		to := filepath.Join(next, filepath.FromSlash(f.path))
		if err := os.MkdirAll(filepath.Dir(to), 0o755); err != nil {
			return err
		}
		if err := os.WriteFile(to, f.data, 0o644); err != nil {
			_ = os.RemoveAll(next)
			return err
		}
	}
	if _, err := os.Stat(dir); err == nil {
		if err = os.Rename(dir, old); err != nil {
			_ = os.RemoveAll(next)
			return err
		}
	}
	if err := os.Rename(next, dir); err != nil {
		_ = os.Rename(old, dir)
		return err
	}
	return os.RemoveAll(old)
}

// printerDeleteSite: DELETE /api/printer/sites/:id, a site no link shows any more.
func (a *App) printerDeleteSite(c *gin.Context) {
	dev, ctx := printerOf(c), c.Request.Context()
	s, err := a.companySite(ctx, dev.TenantID, c.Param("id"))
	if err != nil {
		dbError(c, err)
		return
	}
	var using Link
	if a.db.Collection("links").FindOne(ctx, bson.M{"tid": s.TenantID, "tpl": s.ID}).Decode(&using) == nil {
		fail(c, 409, "Link "+using.Name+" shows "+s.Name+". Choose another template on it (AnnexOne → Links) first.")
		return
	}
	if _, err = a.db.Collection("sites").DeleteOne(ctx, bson.M{"_id": s.ID, "tid": s.TenantID}); err != nil {
		dbError(c, err)
		return
	}
	if err = os.RemoveAll(a.siteDir(s.ID)); err != nil {
		log.Printf("sites: removing the files of %s: %v", s.ID, err)
	}
	_, _ = a.writeSiteData(ctx, s.ID, 0, nil) // with no tables: removes the site's database files
	_ = a.auditChange(ctx, c, "deleted site", "links", s.ID, s.Name, s.shown(), nil)
	a.changed(s.TenantID, "links", "")
	ok(c, 200, s.Name+" deleted", nil)
}

// listSites: GET /api/sites, the templates a shopping link can pick.
func (a *App) listSites(c *gin.Context) {
	var list []Site
	cur, err := a.db.Collection("sites").Find(c.Request.Context(), bson.M{"tid": tenant(c)}, options.Find().SetSort(bson.D{{Key: "name", Value: 1}}))
	if err == nil {
		err = cur.All(c.Request.Context(), &list)
	}
	if err != nil {
		dbError(c, err)
		return
	}
	for i := range list {
		list[i] = list[i].shown()
	}
	ok(c, 200, fmt.Sprintf("%d sites", len(list)), list)
}

// ----- serving -----

// siteFiles: GET /w/<token or address>/<file>, a shop's site on a server without a DOMAIN for shops' own addresses.
func (a *App) siteFiles(c *gin.Context) {
	a.serveSite(c, c.Param("key"), c.Param("path"))
}

// serveSite sends a file of the site a shopping link shows; a path that is no file gets the site's index.html, as the
// site's pages are its own (#product/…, #cart, #order/…).
func (a *App) serveSite(c *gin.Context, key, file string) {
	ctx := c.Request.Context()
	var link Link
	filter := linkFilter(key)
	if filter == nil || a.db.Collection("links").FindOne(ctx, merge(filter, bson.M{"type": "shop"})).Decode(&link) != nil {
		sitePage(c, 404, "No shop here", "Check the address you were given.")
		return
	}
	if st := link.state(time.Now()); st != "active" {
		sitePage(c, 410, link.Name, "This shop is closed right now. Ask the business that sent it.")
		return
	}
	if has, err := a.companyHas(ctx, link.TenantID, "links"); err != nil || !has {
		sitePage(c, 410, link.Name, "This shop is closed right now. Ask the business that sent it.")
		return
	}
	dir := a.siteDir(link.Site)
	clean := path.Clean("/" + file)
	asked := clean
	plain := link.Site != "" && !strings.ContainsAny(file, "\\:\x00") && !strings.Contains(clean, "/.") && (clean == "/" || filepath.IsLocal(filepath.FromSlash(clean[1:])))
	full := filepath.Join(dir, filepath.FromSlash(clean))
	if info, err := os.Stat(full); !plain || err != nil || info.IsDir() {
		full, clean = filepath.Join(dir, "index.html"), "/index.html"
	}
	kind, known := siteTypes[strings.ToLower(path.Ext(clean))]
	if _, err := os.Stat(full); link.Site == "" || err != nil || !known {
		sitePage(c, 200, link.Name, "This shop is being set up. Come back soon.")
		return
	}
	// The site's scripts are its own files; Razorpay's checkout is the one script from elsewhere, for paying. The page
	// itself carries the shop's head (shopseo.go), whose one line of script runs by its nonce.
	var page []byte
	nonce, status := "", 200
	if clean == "/index.html" {
		var err error
		if page, err = os.ReadFile(full); err != nil {
			sitePage(c, 503, link.Name, "This shop cannot open right now. Please try again in a moment.")
			return
		}
		var co Company
		nonce = randomToken()[:22]
		deep, product := asked != "/" && asked != "/index.html", shopProductPage(asked)
		if err = a.readCompany(ctx, link.TenantID, &co); err == nil {
			var head string
			var found bool
			if head, found, err = a.shopHead(ctx, c, link, co, product, nonce, deep); err == nil {
				page = withShopHead(page, head, deep)
				if product != "" && !found {
					status = 404 // a product the shop does not sell (any more): the site still opens, and search drops the page
				}
			}
		}
		if err != nil {
			log.Printf("writing the head of shop %s failed: %v", link.ID, err) // the site opens with its own head
		}
		if link.NoIndex {
			c.Header("X-Robots-Tag", "noindex, nofollow")
		}
	}
	scripts := "'self'"
	if nonce != "" {
		scripts += " 'nonce-" + nonce + "'"
	}
	c.Header("Content-Security-Policy", "default-src 'self'; script-src "+scripts+" https://checkout.razorpay.com; style-src 'self' 'unsafe-inline' https://fonts.googleapis.com; font-src 'self' data: https://fonts.gstatic.com; img-src 'self' data: blob: https:; media-src 'self' blob:; connect-src 'self' https://*.razorpay.com; frame-src https://*.razorpay.com https://www.youtube-nocookie.com https://www.google.com; base-uri 'self'; form-action 'self'; frame-ancestors 'none'; object-src 'none'")
	c.Header("X-Content-Type-Options", "nosniff")
	c.Header("Referrer-Policy", "strict-origin-when-cross-origin")
	c.Header("Content-Type", kind)
	if page != nil {
		c.Header("Cache-Control", "no-cache")
		c.Data(status, kind, page)
		return
	}
	c.Header("Cache-Control", "public, max-age=300")
	http.ServeFile(c.Writer, c.Request, full)
}

// sitePage is a plain page in place of a shop's site.
func sitePage(c *gin.Context, status int, title, text string) {
	c.Header("Cache-Control", "no-store")
	c.Header("X-Robots-Tag", "noindex")
	c.Header("Content-Security-Policy", "default-src 'none'; style-src 'unsafe-inline'")
	c.Data(status, "text/html; charset=utf-8", []byte(`<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>`+html.EscapeString(title)+`</title><body style="margin:0;display:grid;place-items:center;min-height:100vh;font-family:system-ui,sans-serif;background:#fafafa;color:#111"><main style="max-width:28rem;padding:2rem;text-align:center"><h1 style="font-size:1.4rem">`+html.EscapeString(title)+`</h1><p style="color:#555">`+html.EscapeString(text)+`</p></main></body></html>`))
}

// ----- payments on the business's own gateway -----

// siteOnline: orders on the site can be paid online now, on the business's own Razorpay or PhonePe.
func (a *App) siteOnline(s *Site) bool {
	if s == nil || s.Gateway == "" || s.Pay == PayLater {
		return false
	}
	for _, k := range gatewayEnv[s.Gateway] {
		if a.siteEnv(s, k) == "" {
			return false
		}
	}
	return true
}

func (a *App) sitePhonePe(s *Site) phonePe {
	live := strings.ToLower(a.siteEnv(s, "PHONEPE_LIVE"))
	return phonePe{ClientID: a.siteEnv(s, "PHONEPE_CLIENT_ID"), Secret: a.siteEnv(s, "PHONEPE_CLIENT_SECRET"), Version: cmpOr(a.siteEnv(s, "PHONEPE_CLIENT_VERSION"), "1"), Live: live == "1" || live == "true" || live == "yes" || live == "live"}
}

// razorpay calls Razorpay's API with the site's keys.
func (a *App) razorpay(ctx context.Context, s *Site, method, route string, in, out any) error {
	var body io.Reader
	if in != nil {
		raw, err := json.Marshal(in)
		if err != nil {
			return err
		}
		body = bytes.NewReader(raw)
	}
	req, err := http.NewRequestWithContext(ctx, method, "https://api.razorpay.com/v1"+route, body)
	if err != nil {
		return err
	}
	req.SetBasicAuth(a.siteEnv(s, "RAZORPAY_KEY_ID"), a.siteEnv(s, "RAZORPAY_KEY_SECRET"))
	req.Header.Set("Content-Type", "application/json")
	res, err := phonePeHTTP.Do(req)
	if err != nil {
		return businessError("Razorpay did not answer; try again")
	}
	defer res.Body.Close()
	raw, _ := io.ReadAll(io.LimitReader(res.Body, 1<<20))
	if res.StatusCode >= 300 {
		var e struct {
			Error struct {
				Description string `json:"description"`
			} `json:"error"`
		}
		_ = json.Unmarshal(raw, &e)
		return businessError("Razorpay: " + cmpOr(shortText(e.Error.Description, 200), res.Status))
	}
	return json.Unmarshal(raw, out)
}

// siteCheckout opens a payment for a web order on the site's gateway: a Razorpay order the page opens Razorpay's
// checkout with (reply), or a PhonePe page to go to (redirect). order is the gateway's order ID.
func (a *App) siteCheckout(ctx context.Context, s *Site, w WebOrder, co Company, origin string) (order, redirect string, reply gin.H, err error) {
	switch s.Gateway {
	case "razorpay":
		var out struct {
			ID string `json:"id"`
		}
		if err = a.razorpay(ctx, s, "POST", "/orders", gin.H{"amount": w.Pay.AmountPaise, "currency": "INR", "receipt": shortText(w.Code, 40), "notes": gin.H{"track": w.Track}}, &out); err != nil {
			return
		}
		if out.ID == "" {
			return "", "", nil, businessError("Razorpay gave no order; try again")
		}
		return out.ID, "", a.razorpayReply(s, w, co, out.ID), nil
	case "phonepe":
		order = "AOS" + randomWord(20, payAlphabet)
		var out struct {
			RedirectURL string `json:"redirectUrl"`
		}
		body := gin.H{"merchantOrderId": order, "amount": w.Pay.AmountPaise, "expireAfter": 1200,
			"paymentFlow": gin.H{"type": "PG_CHECKOUT", "message": shortText("Order "+w.Code+" from "+co.Name, 100), "merchantUrls": gin.H{"redirectUrl": origin + "/#order/" + w.Track}}}
		if err = a.sitePhonePe(s).call(ctx, "POST", "/checkout/v2/pay", body, &out); err != nil {
			return
		}
		if !strings.HasPrefix(out.RedirectURL, "https://") {
			return "", "", nil, businessError("PhonePe gave no page to pay on; try again")
		}
		return order, out.RedirectURL, gin.H{"redirectUrl": out.RedirectURL}, nil
	}
	return "", "", nil, businessError("This shop takes no online payment")
}

// razorpayReply is what the site's page opens Razorpay's checkout with: the public key ID only, never the secret.
func (a *App) razorpayReply(s *Site, w WebOrder, co Company, order string) gin.H {
	return gin.H{"razorpay": gin.H{"key": a.siteEnv(s, "RAZORPAY_KEY_ID"), "orderId": order, "amount": w.Pay.AmountPaise, "currency": "INR", "name": co.Name, "description": "Order " + w.Code,
		"prefill": gin.H{"name": w.Buyer.Name, "email": w.Buyer.Email, "contact": w.Buyer.Phone}}}
}

// siteFirstPaid asks the site's gateway about a web order's tries, newest first (as firstPaid does on AnnexOne's).
// Nothing a page says is taken: only the gateway's answer pays an order.
func (a *App) siteFirstPaid(ctx context.Context, w WebOrder) (order string, paid PaidBy, done bool, err error) {
	s, err := a.companySite(ctx, w.TenantID, w.Pay.Site)
	if err != nil {
		return "", paid, false, err
	}
	failed := 0
	for i := len(w.Pay.Orders) - 1; i >= 0; i-- {
		o := w.Pay.Orders[i]
		if s.Gateway == "razorpay" {
			var out struct {
				Items []struct {
					ID        string `json:"id"`
					Status    string `json:"status"`
					Method    string `json:"method"`
					CreatedAt int64  `json:"created_at"`
				} `json:"items"`
			}
			if err = a.razorpay(ctx, &s, "GET", "/orders/"+url.PathEscape(o)+"/payments", nil, &out); err != nil {
				return "", paid, false, err
			}
			for _, p := range out.Items {
				if p.Status == "captured" {
					return o, PaidBy{At: time.Unix(p.CreatedAt, 0).UTC(), Method: "razorpay", Ref: shortText(p.ID, 80), Mode: shortText(p.Method, 30)}, true, nil
				}
			}
			continue // a Razorpay order can be tried again until it is paid
		}
		var st phonePeStatus
		if err = a.sitePhonePe(&s).call(ctx, "GET", "/checkout/v2/order/"+url.PathEscape(o)+"/status?details=true", nil, &st); err != nil {
			return "", paid, false, err
		}
		switch st.State {
		case "COMPLETED":
			return o, st.completed(), true, nil
		case "FAILED":
			failed++
		}
	}
	return "", paid, failed == len(w.Pay.Orders) && failed > 0, nil
}

// siteRefund sends a paid web order's money back on the site's gateway.
func (a *App) siteRefund(ctx context.Context, w WebOrder, refundID string) error {
	s, err := a.companySite(ctx, w.TenantID, w.Pay.Site)
	if err != nil {
		return businessError("The site this order was paid on is gone; send the money back from your gateway's dashboard")
	}
	if s.Gateway == "razorpay" {
		if w.Pay.Paid == nil || w.Pay.Paid.Ref == "" {
			return businessError("Razorpay's payment is not known; send the money back from Razorpay's dashboard")
		}
		var out struct {
			ID string `json:"id"`
		}
		return a.razorpay(ctx, &s, "POST", "/payments/"+url.PathEscape(w.Pay.Paid.Ref)+"/refund", gin.H{"amount": w.Pay.AmountPaise, "receipt": refundID}, &out)
	}
	var out struct {
		State string `json:"state"`
	}
	if err = a.sitePhonePe(&s).call(ctx, "POST", "/payments/v2/refund", gin.H{"merchantRefundId": refundID, "originalMerchantOrderId": w.Pay.Order, "amount": w.Pay.AmountPaise}, &out); err != nil {
		return err
	}
	if out.State == "FAILED" {
		return businessError("PhonePe could not send the payment back; send it from PhonePe's dashboard")
	}
	return nil
}

// requestOrigin is the address the request came to, for a gateway to send the buyer back to the same site.
func requestOrigin(c *gin.Context) string {
	origin := hostOrigin(c)
	if strings.HasPrefix(c.GetHeader("Referer"), origin+"/w/") {
		if key, _, _ := strings.Cut(strings.TrimPrefix(c.GetHeader("Referer"), origin+"/w/"), "/"); key != "" {
			origin += "/w/" + url.PathEscape(key)
		}
	}
	return origin
}

// cancelWebOrder: POST /api/public/orders/:track/cancel, the buyer calls off an order the business has not answered.
// One paid online gets its money back first; if the gateway refuses, the order stays as it is.
func (a *App) cancelWebOrder(c *gin.Context) {
	ctx := c.Request.Context()
	var w WebOrder
	if !tokenPattern.MatchString(c.Param("track")) || a.db.Collection("web_orders").FindOne(ctx, bson.M{"trk": c.Param("track")}).Decode(&w) != nil {
		fail(c, 404, "We could not find this order")
		return
	}
	_ = a.refreshWebPay(ctx, &w, true)
	if w.Status != "new" && w.Status != "unpaid" {
		fail(c, 409, "This order has been answered; contact the business to change it")
		return
	}
	if w.Pay != nil && w.Pay.State == "paid" {
		if err := a.refundWebPay(ctx, &w); err != nil {
			operationError(c, err)
			return
		}
	}
	now := time.Now().UTC().Truncate(time.Millisecond)
	res, err := a.db.Collection("web_orders").UpdateOne(ctx, bson.M{"_id": w.ID, "status": bson.M{"$in": bson.A{"new", "unpaid"}}}, bson.M{"$set": bson.M{"status": "rejected", "why": "Cancelled by the buyer", "u_at": now}})
	if err != nil {
		dbError(c, err)
		return
	}
	if res.ModifiedCount == 0 {
		fail(c, 409, "This order has been answered; contact the business to change it")
		return
	}
	a.visitorAudit(c, w.TenantID, w.Buyer.Name, "cancelled web order", "links", w.LinkID, w.Code)
	a.shopChanged(w.TenantID)
	ok(c, 200, "Order "+w.Code+" cancelled", gin.H{"status": "rejected"})
}

// paySiteOrderAgain opens the site's gateway again for an unpaid web order (payWebOrder): a try of the last 15 minutes is
// given again, and an order takes up to 10 tries.
func (a *App) paySiteOrderAgain(c *gin.Context, w WebOrder, co Company) {
	ctx := c.Request.Context()
	s, err := a.companySite(ctx, w.TenantID, w.Pay.Site)
	if err != nil || !a.siteOnline(&s) {
		fail(c, 409, "Online payment is not available right now. Contact "+co.Name+".")
		return
	}
	if last := len(w.Pay.Orders) - 1; w.Pay.State == "pending" && last >= 0 && time.Since(w.Pay.TriedAt) < 15*time.Minute {
		if s.Gateway == "razorpay" {
			ok(c, 200, "Opening Razorpay", a.razorpayReply(&s, w, co, w.Pay.Orders[last]))
			return
		}
		if w.Pay.URL != "" {
			ok(c, 200, "Opening PhonePe", gin.H{"redirectUrl": w.Pay.URL})
			return
		}
	}
	if len(w.Pay.Orders) >= 10 {
		fail(c, 429, "This order was tried many times. Contact "+co.Name+".")
		return
	}
	order, page, reply, err := a.siteCheckout(ctx, &s, w, co, requestOrigin(c))
	if err != nil {
		operationError(c, err)
		return
	}
	now := time.Now().UTC().Truncate(time.Millisecond)
	if _, err := a.db.Collection("web_orders").UpdateOne(ctx, bson.M{"_id": w.ID, "status": "unpaid"}, bson.M{"$push": bson.M{"pay.ords": order}, "$set": bson.M{"pay.url": page, "pay.t_at": now, "pay.st": "pending"}}); err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, "Opening "+map[string]string{"razorpay": "Razorpay", "phonepe": "PhonePe"}[s.Gateway], reply)
}
