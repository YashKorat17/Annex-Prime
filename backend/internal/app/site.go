package app

import (
	"cmp"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/gin-gonic/gin"
	"go.mongodb.org/mongo-driver/v2/bson"
	"annexprime/backend/internal/docdb/options"
)

// The public site's data: what the web app's /plans and /downloads pages show anyone, signed in or not. The plans are
// the ones root made in the root console (root.go → Plans) and left on; the downloads are the installers in
// DOWNLOAD_DIR (AnnexOne Desktop's .msi, which scripts/Build-PrinterMsi.ps1 puts there). Nothing here reads a session;
// the public rate limit covers both.

// sitePlan is a plan as the Plans page shows it: no counts, no dates, nothing about who is on it.
type sitePlan struct {
	ID           string   `json:"id"`
	Name         string   `json:"name"`
	About        string   `json:"about"`
	PricePaise   int64    `json:"pricePaise"`
	Days         int      `json:"days"`
	Features     []string `json:"features"`
	MaxUsers     int      `json:"maxUsers"`
	MaxCompanies int      `json:"maxCompanies"`
	StorageMB    int      `json:"storageMb"`
	Default      bool     `json:"default"`
}

// SiteFlags are the public site's switches, set in the root console (meta "site"). PlansPage shows the Plans page and the
// links to it, in the site and the workspace; it is off until root turns it on, once PhonePe or a bank account takes the price (payments.go).
type SiteFlags struct {
	PlansPage bool `bson:"plans" json:"plansPage"`
}

type cachedSiteFlags struct {
	flags SiteFlags
	until time.Time
}

func (a *App) siteFlags(ctx context.Context) SiteFlags {
	if c := a.hotSite.Load(); c != nil && time.Now().Before(c.until) {
		return c.flags
	}
	var f SiteFlags
	if a.db.Collection("meta").FindOne(ctx, bson.M{"_id": "site"}).Decode(&f) == nil || true {
		a.hotSite.Store(&cachedSiteFlags{flags: f, until: time.Now().Add(15 * time.Second)})
	}
	return f
}

// siteInfo: GET /api/public/site, the site's switches, for anyone.
func (a *App) siteInfo(c *gin.Context) {
	c.Header("Cache-Control", "public, max-age=5")
	ok(c, 200, "Site", a.siteFlags(c.Request.Context()))
}

// saveSiteFlags: PUT /api/root/site {plansPage}, from the root console's Plans.
func (a *App) saveSiteFlags(c *gin.Context) {
	var in SiteFlags
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid site settings", err)
		return
	}
	ctx := c.Request.Context()
	before := a.siteFlags(ctx)
	if _, err := a.db.Collection("meta").UpdateOne(ctx, bson.M{"_id": "site"}, bson.M{"$set": bson.M{"plans": in.PlansPage, "at": time.Now().UTC(), "by": actor(c).ID}}, options.UpdateOne().SetUpsert(true)); err != nil {
		dbError(c, err)
		return
	}
	a.hotSite.Store(&cachedSiteFlags{flags: in, until: time.Now().Add(15 * time.Second)})
	words := "The Plans page is hidden"
	if in.PlansPage {
		words = "The Plans page is shown"
	}
	if err := a.auditChange(ctx, c, "changed site", "meta", "site", words, before, in); err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, words, in)
}

// sitePlans: GET /api/public/plans, the plans that can be given now (cheapest first), every feature a plan can open, and
// open: no plan is the default, so a new account keeps every feature until root gives it a plan.
func (a *App) sitePlans(c *gin.Context) {
	plans, err := a.readPlans(c.Request.Context())
	if err != nil {
		dbError(c, err)
		return
	}
	out, open := []sitePlan{}, true
	for _, p := range plans {
		if p.Default {
			open = false
		}
		if !p.Active {
			continue
		}
		features := p.Features
		if features == nil {
			features = []string{}
		}
		out = append(out, sitePlan{p.ID, p.Name, p.About, p.PricePaise, p.Days, features, p.MaxUsers, p.MaxFirms, p.StorageMB, p.Default})
	}
	c.Header("Cache-Control", "no-cache")
	ok(c, 200, fmt.Sprintf("%d plans", len(out)), gin.H{"plans": out, "features": featureList, "maxCompanies": maxFirms, "open": open})
}

// siteDownload is one installer in DOWNLOAD_DIR.
type siteDownload struct {
	File    string    `json:"file"`
	App     string    `json:"app"`
	Version string    `json:"version"`
	Kind    string    `json:"kind"` // msi or exe
	Size    int64     `json:"size"`
	SHA256  string    `json:"sha256"`
	At      time.Time `json:"updatedAt"`
	URL     string    `json:"url"`
}

var (
	// An installer's name: letters, digits, dots, dashes, underscores and spaces, ending .msi or .exe.
	installerName = regexp.MustCompile(`^[A-Za-z0-9][A-Za-z0-9 ._-]{0,150}\.(?i:msi|exe)$`)
	versionIn     = regexp.MustCompile(`(\d+)\.(\d+)\.(\d+)`)
	// SHA-256 of each installer, worked out once for its size and time.
	sums   = map[string]fileSum{}
	sumsMu sync.Mutex
)

type fileSum struct {
	size int64
	at   time.Time
	sum  string
}

// sumOf is a file's SHA-256, from the cache while its size and time stay the same.
func sumOf(path string, info os.FileInfo) (string, error) {
	sumsMu.Lock()
	s, seen := sums[path]
	sumsMu.Unlock()
	if seen && s.size == info.Size() && s.at.Equal(info.ModTime()) {
		return s.sum, nil
	}
	f, err := os.Open(path)
	if err != nil {
		return "", err
	}
	defer f.Close()
	h := sha256.New()
	if _, err = io.Copy(h, f); err != nil {
		return "", err
	}
	sum := hex.EncodeToString(h.Sum(nil))
	sumsMu.Lock()
	sums[path] = fileSum{info.Size(), info.ModTime(), sum}
	sumsMu.Unlock()
	return sum, nil
}

// installers lists DOWNLOAD_DIR's installers, newest version first. A missing folder is an empty list.
func (a *App) installers() ([]siteDownload, error) {
	entries, err := os.ReadDir(a.cfg.DownloadDir)
	if os.IsNotExist(err) {
		return []siteDownload{}, nil
	}
	if err != nil {
		return nil, err
	}
	out := []siteDownload{}
	for _, e := range entries {
		name := e.Name()
		if e.IsDir() || !installerName.MatchString(name) {
			continue
		}
		info, err := e.Info()
		if err != nil || !info.Mode().IsRegular() {
			continue
		}
		sum, err := sumOf(filepath.Join(a.cfg.DownloadDir, name), info)
		if err != nil {
			return nil, err
		}
		d := siteDownload{File: name, Kind: strings.ToLower(strings.TrimPrefix(filepath.Ext(name), ".")), Size: info.Size(), SHA256: sum, At: info.ModTime().UTC(), URL: "/api/public/downloads/" + name}
		base := strings.TrimSuffix(name, filepath.Ext(name))
		if m := versionIn.FindStringIndex(base); m != nil {
			d.Version, base = base[m[0]:m[1]], base[:m[0]]
		}
		d.App = strings.Join(strings.FieldsFunc(base, func(r rune) bool { return r == '-' || r == '_' || r == ' ' }), " ")
		out = append(out, d)
	}
	slices.SortFunc(out, func(x, y siteDownload) int {
		return cmp.Or(strings.Compare(x.App, y.App), -compareVersions(x.Version, y.Version), y.At.Compare(x.At))
	})
	return out, nil
}

// compareVersions orders "1.10.0" after "1.9.2"; a name without one comes first.
func compareVersions(x, y string) int {
	xs, ys := versionIn.FindStringSubmatch(x), versionIn.FindStringSubmatch(y)
	if xs == nil || ys == nil {
		return cmp.Compare(len(xs), len(ys))
	}
	for i := 1; i <= 3; i++ {
		a, _ := strconv.Atoi(xs[i])
		b, _ := strconv.Atoi(ys[i])
		if a != b {
			return cmp.Compare(a, b)
		}
	}
	return 0
}

// siteDownloads: GET /api/public/downloads, the installers this server offers.
func (a *App) siteDownloads(c *gin.Context) {
	list, err := a.installers()
	if err != nil {
		fail(c, 500, "The downloads could not be read")
		return
	}
	c.Header("Cache-Control", "no-cache")
	ok(c, 200, fmt.Sprintf("%d downloads", len(list)), list)
}

// siteDownload: GET /api/public/downloads/:file, one installer by its listed name; nothing else in the folder or beside it.
func (a *App) siteDownload(c *gin.Context) {
	name := c.Param("file")
	if !installerName.MatchString(name) || name != filepath.Base(name) {
		fail(c, 404, "No such download")
		return
	}
	path := filepath.Join(a.cfg.DownloadDir, name)
	info, err := os.Stat(path)
	if err != nil || !info.Mode().IsRegular() {
		fail(c, 404, "No such download")
		return
	}
	if strings.EqualFold(filepath.Ext(name), ".msi") {
		c.Header("Content-Type", "application/x-msi")
	}
	c.Header("Cache-Control", "no-cache")
	c.Header("X-Content-Type-Options", "nosniff")
	c.FileAttachment(path, name)
}

// uploadDownload: POST /api/downloads (root only), saves an installer (.msi or .exe) in DOWNLOAD_DIR with its version.
func (a *App) uploadDownload(c *gin.Context) {
	if !a.isRoot(actor(c)) {
		fail(c, 403, "Only the root account can upload the printing application")
		return
	}
	defer func() {
		if c.Request.MultipartForm != nil {
			_ = c.Request.MultipartForm.RemoveAll()
		}
	}()
	header, err := c.FormFile("file")
	if err != nil {
		if strings.Contains(strings.ToLower(err.Error()), "too large") {
			fail(c, 413, "The installer file is too large (maximum 1 GB)")
			return
		}
		fail(c, 400, "Choose an AnnexOne Desktop installer file (.msi or .exe)")
		return
	}
	ext := strings.ToLower(filepath.Ext(header.Filename))
	if ext != ".msi" && ext != ".exe" {
		fail(c, 400, "The installer must be a .msi or .exe file")
		return
	}

	version := strings.TrimSpace(c.Request.FormValue("version"))
	version = strings.TrimPrefix(strings.TrimPrefix(version, "v"), "V")
	if version != "" {
		if m := versionIn.FindString(version); m != "" {
			version = m
		} else {
			fail(c, 400, "Enter a valid 3-part version number, such as 1.4.0")
			return
		}
	} else {
		if m := versionIn.FindStringSubmatch(header.Filename); len(m) > 0 {
			version = m[0]
		} else {
			fail(c, 400, "Enter the version (e.g. 1.4.0) or include it in the installer filename")
			return
		}
	}

	name := fmt.Sprintf("AnnexOne-Desktop-%s-x64%s", version, ext)
	if err := os.MkdirAll(a.cfg.DownloadDir, 0o755); err != nil {
		fail(c, 500, "The downloads folder could not be prepared")
		return
	}
	targetPath := filepath.Join(a.cfg.DownloadDir, name)

	src, err := header.Open()
	if err != nil {
		fail(c, 400, "The uploaded file could not be read")
		return
	}
	defer src.Close()

	dst, err := os.Create(targetPath)
	if err != nil {
		fail(c, 500, "The installer could not be saved")
		return
	}
	defer dst.Close()

	h := sha256.New()
	w := io.MultiWriter(dst, h)
	size, err := io.Copy(w, src)
	if err != nil {
		_ = os.Remove(targetPath)
		fail(c, 500, "The installer could not be written")
		return
	}

	sum := hex.EncodeToString(h.Sum(nil))
	info, _ := os.Stat(targetPath)
	modTime := time.Now().UTC()
	if info != nil {
		modTime = info.ModTime().UTC()
	}
	sumsMu.Lock()
	sums[targetPath] = fileSum{size, modTime, sum}
	sumsMu.Unlock()

	d := siteDownload{
		File:    name,
		App:     "AnnexOne Desktop",
		Version: version,
		Kind:    strings.TrimPrefix(ext, "."),
		Size:    size,
		SHA256:  sum,
		At:      modTime,
		URL:     "/api/public/downloads/" + name,
	}

	_ = a.auditChange(c.Request.Context(), c, "uploaded printing installer "+name, "system", "downloads", name, nil, gin.H{
		"file": name, "version": version, "size": size, "sha256": sum,
	})

	ok(c, 200, fmt.Sprintf("AnnexOne Desktop %s uploaded successfully", version), d)
}

// deleteDownload: DELETE /api/downloads/:file (root only), removes an installer from DOWNLOAD_DIR.
func (a *App) deleteDownload(c *gin.Context) {
	if !a.isRoot(actor(c)) {
		fail(c, 403, "Only the root account can delete installers")
		return
	}
	name := c.Param("file")
	if !installerName.MatchString(name) || name != filepath.Base(name) {
		fail(c, 400, "Invalid installer filename")
		return
	}
	path := filepath.Join(a.cfg.DownloadDir, name)
	if err := os.Remove(path); err != nil {
		if os.IsNotExist(err) {
			fail(c, 404, "Installer not found")
			return
		}
		fail(c, 500, "Could not remove the installer")
		return
	}
	sumsMu.Lock()
	delete(sums, path)
	sumsMu.Unlock()

	_ = a.auditChange(c.Request.Context(), c, "deleted installer "+name, "system", "downloads", name, nil, nil)
	ok(c, 200, "Installer removed", gin.H{"file": name})
}
