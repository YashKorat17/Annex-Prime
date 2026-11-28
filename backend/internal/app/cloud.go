package app

import (
	"bytes"
	"context"
	"crypto/subtle"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log"
	"net"
	"net/http"
	"net/http/httputil"
	"net/url"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// AnnexOne Cloud (2026-11-28, v1.33) hosts the websites people make themselves: a Next.js, SvelteKit, Nuxt, Astro or Vite
// project, any Node server (AnnexOne Desktop's full app: Svelte with its own SQLite backend), or plain HTML. It replaced
// the site builder's templates (sites.go), which only shopping links showed: a site now runs all of its own logic, and
// takes from AnnexOne only its company's public products and details (cloudData), at /_annex on its own address.
//
// AnnexOne Desktop uploads the project (a zip in parts), the runner (backend/internal/cloud, the compose service cloud,
// which alone holds the Docker socket) unpacks and checks it, and the Build button builds it in a Node container and puts
// it live at <slug>.<CLOUD_DOMAIN>. Each site is limited like a small VPS: disk, memory, CPU, build time, upload size and
// bandwidth a month (CloudLimits), root changing them per site. An account makes one site; root any number.
//
// This side keeps who may do what (the company's owner and admins), the site's record in cloud_sites, its env values
// (sealed under the server key), and passes visitors on to the runner, counting their bytes against the bandwidth.

// CloudLimits are what a site may use; root sets them per site (rootCloudLimits), new sites get the server's defaults.
type CloudLimits struct {
	DiskMB       int  `bson:"disk" json:"diskMb"`
	MemoryMB     int  `bson:"mem" json:"memoryMb"`
	CPUMilli     int  `bson:"cpu" json:"cpuMilli"` // thousandths of a processor core
	BandwidthGB  int  `bson:"bw" json:"bandwidthGb"`
	UploadMB     int  `bson:"up" json:"uploadMb"`
	BuildMinutes int  `bson:"bmin" json:"buildMinutes"`
	RPM          int  `bson:"rpm" json:"requestsPerMinute"` // a visitor's requests a minute
	Egress       bool `bson:"egress,omitempty" json:"egress"`  // the site's server may reach the internet
}

// CloudCheck is the runner's report on the uploaded version (cloud.Report).
type CloudCheck struct {
	Framework string   `bson:"fw" json:"framework"`
	Label     string   `bson:"lbl" json:"label"`
	Mode      string   `bson:"mode" json:"mode"`
	Install   string   `bson:"inst,omitempty" json:"install"`
	Build     string   `bson:"build,omitempty" json:"build"`
	Start     string   `bson:"start,omitempty" json:"start"`
	Output    string   `bson:"out,omitempty" json:"output"`
	Node      string   `bson:"node,omitempty" json:"node"`
	Manager   string   `bson:"pm,omitempty" json:"manager"`
	Files     int      `bson:"files" json:"files"`
	Bytes     int64    `bson:"bytes" json:"bytes"`
	Skipped   int      `bson:"skip,omitempty" json:"skipped"`
	Warnings  []string `bson:"warn,omitempty" json:"warnings"`
	Errors    []string `bson:"err,omitempty" json:"errors"`
	At        time.Time `bson:"at" json:"at"`
}

// CloudUsage is the site's bandwidth this month (Month, yyyy-mm) and its disk as the runner last measured it.
type CloudUsage struct {
	Month     string `bson:"m,omitempty" json:"month"`
	Bytes     int64  `bson:"b,omitempty" json:"bytes"`
	Requests  int64  `bson:"r,omitempty" json:"requests"`
	DiskBytes int64  `bson:"d,omitempty" json:"diskBytes"`
}

// CloudSite is one hosted site. State: new (nothing uploaded), checked, check_failed, building, build_failed, running,
// stopped, crashed. Version is the newest upload, Live the version running.
type CloudSite struct {
	ID        string            `bson:"_id" json:"id"`
	TenantID  string            `bson:"tid" json:"-"`
	Owner     string            `bson:"own" json:"-"`
	Name      string            `bson:"name" json:"name"`
	Slug      string            `bson:"slug" json:"slug"`
	State     string            `bson:"st" json:"state"`
	Message   string            `bson:"msg,omitempty" json:"message"`
	Version   int               `bson:"ver,omitempty" json:"version"`
	BuildVer  int               `bson:"b_ver,omitempty" json:"buildVersion"`
	Live      int               `bson:"live,omitempty" json:"liveVersion"`
	Check     *CloudCheck       `bson:"chk,omitempty" json:"check"`
	Limits    CloudLimits       `bson:"lim" json:"limits"`
	Env       map[string][]byte `bson:"env,omitempty" json:"-"`
	EnvNames  []string          `bson:"-" json:"env"`
	Usage     CloudUsage        `bson:"use" json:"usage"`
	By        string            `bson:"by,omitempty" json:"-"`
	CreatedAt time.Time         `bson:"c_at" json:"createdAt"`
	UpdatedAt time.Time         `bson:"u_at" json:"updatedAt"`
	BuiltAt   *time.Time        `bson:"b_at,omitempty" json:"builtAt"`
	LiveAt    *time.Time        `bson:"l_at,omitempty" json:"liveAt"`
	// What the reply adds: the address, the company (root's list) and the runner's word on it now.
	URL     string       `bson:"-" json:"url"`
	Company string       `bson:"-" json:"company,omitempty"`
	Run     *cloudStatus `bson:"-" json:"run,omitempty"`
}

// cloudStatus is the runner's answer for a site (cloud.Status).
type cloudStatus struct {
	Build struct {
		Ver       int       `json:"ver"`
		State     string    `json:"state"`
		StartedAt time.Time `json:"startedAt"`
		EndedAt   time.Time `json:"endedAt"`
		Exit      int       `json:"exit"`
		Error     string    `json:"error"`
	} `json:"build"`
	Mode     string    `json:"mode"`
	Ver      int       `json:"ver"`
	Running  bool      `json:"running"`
	State    string    `json:"state"`
	Restarts int       `json:"restarts"`
	Exit     int       `json:"exit"`
	OOM      bool      `json:"oom"`
	Since    time.Time `json:"since"`
	Disk     int64     `json:"disk"`
	Note     string    `json:"note"`
}

const (
	cloudPart     = 8 << 20 // an upload goes in parts of up to 8 MB (the request limit in guard.go)
	cloudSites    = 1       // sites an account makes; root makes any number
	maxCloudEnv   = 60
	maxCloudValue = 8 << 10
)

var (
	cloudEnvName   = regexp.MustCompile(`^[A-Z][A-Z0-9_]{0,63}$`)
	cloudUploadID  = regexp.MustCompile(`^[a-f0-9]{16,64}$`)
	cloudReserved  = []string{"PORT", "HOST", "HOSTNAME", "HOME", "NODE_OPTIONS", "NODE_ENV", "ORIGIN", "PATH"}
	errCloudOff    = businessError("AnnexOne Cloud is not set up on this server (CLOUD_URL and CLOUD_KEY)")
	cloudStates    = []string{"new", "checked", "check_failed", "building", "build_failed", "running", "stopped", "crashed"}
)

// cloudHub is what visitor traffic needs fast: sites by address for a few seconds, bytes and requests not yet written,
// and each visitor's requests this minute.
type cloudHub struct {
	bySlug sync.Map // slug → cloudEntry
	mu     sync.Mutex
	meter  map[string]*cloudMeter // site ID → counts since the last write
	window int64
	hits   map[string]int // site ID + visitor address → requests this minute
}

type cloudEntry struct {
	site CloudSite
	at   time.Time
}

type cloudMeter struct{ bytes, reqs atomic.Int64 }

func newCloudHub() *cloudHub {
	return &cloudHub{meter: map[string]*cloudMeter{}, hits: map[string]int{}}
}

func (a *App) cloudOn() bool { return a.cfg.CloudURL != "" && a.cfg.CloudKey != "" }

// cloudDomain is where sites live: CLOUD_DOMAIN, else DOMAIN. A domain of its own (not under the app's) keeps a site's
// scripts from setting cookies the app's address would read.
func (a *App) cloudDomain() string {
	if a.cfg.CloudDomain != "" {
		return a.cfg.CloudDomain
	}
	return a.cfg.Domain
}

// cloudSlug is the site a host such as shreeram.<CLOUD_DOMAIN> names, or "" for any other host.
func (a *App) cloudSlug(host string) string {
	domain := a.cloudDomain()
	if domain == "" {
		return ""
	}
	if h, _, err := net.SplitHostPort(host); err == nil {
		host = h
	}
	slug, found := strings.CutSuffix(strings.ToLower(host), "."+domain)
	if !found || !validSlug(slug) || slug == masterLabel || slices.Contains(reservedSlugs, slug) {
		return ""
	}
	return slug
}

func (a *App) cloudURL(slug string) string {
	domain := a.cloudDomain()
	if domain == "" {
		return ""
	}
	scheme := "https://"
	if !a.cfg.SecureCookies {
		scheme = "http://"
	}
	return scheme + slug + "." + domain
}

// defaultCloudLimits are a new site's limits (CLOUD_* in .env).
func (a *App) defaultCloudLimits() CloudLimits {
	return CloudLimits{DiskMB: a.cfg.CloudDiskMB, MemoryMB: a.cfg.CloudMemoryMB, CPUMilli: a.cfg.CloudCPUMilli, BandwidthGB: a.cfg.CloudBandwidthGB, UploadMB: a.cfg.CloudUploadMB, BuildMinutes: a.cfg.CloudBuildMinutes, RPM: a.cfg.CloudRPM}
}

// shown is the site as replies send it: env names only, its address.
func (a *App) shownCloud(s CloudSite) CloudSite {
	s.EnvNames = []string{}
	for name := range s.Env {
		s.EnvNames = append(s.EnvNames, name)
	}
	slices.Sort(s.EnvNames)
	s.URL = a.cloudURL(s.Slug)
	if s.Usage.Month != time.Now().UTC().Format("2006-01") {
		s.Usage.Bytes, s.Usage.Requests = 0, 0
	}
	return s
}

// runner calls the cloud runner: JSON in and out, or raw when body is a reader of a zip.
func (a *App) runner(ctx context.Context, method, path string, body io.Reader, out any) error {
	if !a.cloudOn() {
		return errCloudOff
	}
	req, err := http.NewRequestWithContext(ctx, method, strings.TrimRight(a.cfg.CloudURL, "/")+path, body)
	if err != nil {
		return err
	}
	req.Header.Set("X-Cloud-Key", a.cfg.CloudKey)
	if body != nil {
		req.Header.Set("Content-Type", "application/octet-stream")
	}
	res, err := http.DefaultClient.Do(req)
	if err != nil {
		log.Printf("cloud runner %s %s: %v", method, path, err)
		return businessError("AnnexOne Cloud is not answering right now; try again in a minute")
	}
	defer res.Body.Close()
	raw, err := io.ReadAll(io.LimitReader(res.Body, 4<<20))
	if err != nil {
		return err
	}
	if res.StatusCode >= 400 {
		var e struct{ Error string }
		if json.Unmarshal(raw, &e) == nil && e.Error != "" {
			return businessError(e.Error)
		}
		log.Printf("cloud runner %s %s: %d %s", method, path, res.StatusCode, raw)
		return businessError("AnnexOne Cloud could not do that; try again in a minute")
	}
	if s, isText := out.(*string); isText {
		*s = string(raw)
		return nil
	}
	if out != nil {
		return json.Unmarshal(raw, out)
	}
	return nil
}

func jsonBody(v any) io.Reader {
	raw, _ := json.Marshal(v)
	return bytes.NewReader(raw)
}

// cloudManager: only the company's owner and admins (and root) put up, build, change or delete its site.
func cloudManager(c *gin.Context) bool {
	if u := actor(c); u.Root || u.Role == "owner" || u.Role == "admin" {
		return true
	}
	fail(c, 403, "Only the owner or an admin manages the company's site")
	return false
}

// cloudRoom is how many more sites the account may make (-1: any number) and its most.
func (a *App) cloudRoom(c *gin.Context) (left, most int, err error) {
	x, err := a.accessOf(c)
	if err != nil {
		return 0, 0, err
	}
	if x.MaxSites < 0 || actor(c).Root {
		return -1, -1, nil
	}
	owner, err := a.ownerOf(c.Request.Context(), tenant(c))
	if err != nil {
		return 0, 0, err
	}
	n, err := a.db.Collection("cloud_sites").CountDocuments(c.Request.Context(), bson.M{"own": owner})
	return max(cloudSites-int(n), 0), cloudSites, err
}

// cloudSiteOf is the site in the path, the company's own; it answers 404 for any other.
func (a *App) cloudSiteOf(c *gin.Context) (CloudSite, bool) {
	var s CloudSite
	if err := a.db.Collection("cloud_sites").FindOne(c.Request.Context(), bson.M{"_id": c.Param("id"), "tid": tenant(c)}).Decode(&s); err != nil {
		dbError(c, err)
		return s, false
	}
	return s, true
}

// forgetCloud drops a site from the address cache, so a change shows to the next visitor.
func (a *App) forgetCloud(slug string) { a.cloud.bySlug.Delete(slug) }

// setCloud writes fields of a site and answers it as it is now.
func (a *App) setCloud(ctx context.Context, s *CloudSite, set bson.M) error {
	set["u_at"] = time.Now().UTC().Truncate(time.Millisecond)
	if err := a.db.Collection("cloud_sites").FindOneAndUpdate(ctx, bson.M{"_id": s.ID}, bson.M{"$set": set}, options.FindOneAndUpdate().SetReturnDocument(options.After)).Decode(s); err != nil {
		return err
	}
	a.forgetCloud(s.Slug)
	return nil
}

// ----- the company's own site: /api/cloud (web app) and /api/desktop/cloud (AnnexOne Desktop) -----

// cloudList: GET /cloud, the company's sites, how many more the account may make, and the limits a new one gets.
func (a *App) cloudList(c *gin.Context) {
	ctx := c.Request.Context()
	var list []CloudSite
	cur, err := a.db.Collection("cloud_sites").Find(ctx, bson.M{"tid": tenant(c)}, options.Find().SetSort(bson.D{{Key: "c_at", Value: 1}}).SetLimit(200))
	if err == nil {
		err = cur.All(ctx, &list)
	}
	if err != nil {
		dbError(c, err)
		return
	}
	for i := range list {
		list[i] = a.shownCloud(list[i])
	}
	left, most, err := a.cloudRoom(c)
	if err != nil {
		fail(c, 503, "Could not check your plan; try again in a moment")
		return
	}
	ok(c, 200, fmt.Sprintf("%d sites", len(list)), gin.H{"sites": list, "left": left, "max": most, "domain": a.cloudDomain(), "on": a.cloudOn(), "limits": a.defaultCloudLimits(), "partBytes": cloudPart})
}

// cleanCloudSlug checks a site's address: one DNS label, not reserved, not another site's.
func (a *App) cleanCloudSlug(ctx context.Context, slug, except string) (string, error) {
	slug = strings.ToLower(strings.TrimSpace(slug))
	if !validSlug(slug) || tokenPattern.MatchString(slug) || slices.Contains(reservedSlugs, slug) || slug == masterLabel {
		return "", businessError("An address is 3–40 lowercase letters, numbers or single hyphens, and not www, api, app or another reserved name")
	}
	if n, err := a.db.Collection("cloud_sites").CountDocuments(ctx, bson.M{"slug": slug, "_id": bson.M{"$ne": except}}); err != nil {
		return "", err
	} else if n > 0 {
		return "", businessError(slug + " is taken; choose another address")
	}
	return slug, nil
}

// cloudCreate: POST /cloud/sites {name, slug} makes the company's site, empty until a project is uploaded.
func (a *App) cloudCreate(c *gin.Context) {
	if !cloudManager(c) {
		return
	}
	var in struct{ Name, Slug string }
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid site", err)
		return
	}
	ctx := c.Request.Context()
	left, most, err := a.cloudRoom(c)
	if err != nil {
		fail(c, 503, "Could not check your plan; try again in a moment")
		return
	}
	if left == 0 {
		fail(c, 402, fmt.Sprintf("Your account has its %d site. Upload a new version to it, or delete it to make another.", most))
		return
	}
	name := titleWords(in.Name)
	if len(name) < 2 || len(name) > 80 {
		fail(c, 422, "Give the site a name of 2–80 characters")
		return
	}
	slug, err := a.cleanCloudSlug(ctx, in.Slug, "")
	if err != nil {
		operationError(c, err)
		return
	}
	owner, err := a.ownerOf(ctx, tenant(c))
	if err != nil {
		dbError(c, err)
		return
	}
	now := time.Now().UTC().Truncate(time.Millisecond)
	s := CloudSite{ID: "cs-" + strings.ReplaceAll(uuid.NewString(), "-", "")[:20], TenantID: tenant(c), Owner: owner, Name: name, Slug: slug, State: "new", Limits: a.defaultCloudLimits(), Usage: CloudUsage{Month: now.Format("2006-01")}, By: actor(c).ID, CreatedAt: now, UpdatedAt: now}
	if _, err = a.db.Collection("cloud_sites").InsertOne(ctx, s); err != nil {
		if mongo.IsDuplicateKeyError(err) {
			fail(c, 409, slug+" is taken; choose another address")
			return
		}
		dbError(c, err)
		return
	}
	if err = a.auditChange(ctx, c, "created cloud site", "cloud_sites", s.ID, name+" at "+a.cloudURL(slug), nil, s); err != nil {
		log.Printf("activity log: %v", err)
	}
	ok(c, 201, name+" is ready for its first upload", a.shownCloud(s))
}

// cloudGet: GET /cloud/sites/:id, the site with the runner's word on it now (and its state brought up to date).
func (a *App) cloudGet(c *gin.Context) {
	s, found := a.cloudSiteOf(c)
	if !found {
		return
	}
	a.syncCloud(c.Request.Context(), &s)
	ok(c, 200, s.Name, a.shownCloud(s))
}

// syncCloud reads the runner's status and moves the site's state with it: a build that ended, a server that crashed or
// came back, a site stopped for its disk. A runner that does not answer changes nothing.
func (a *App) syncCloud(ctx context.Context, s *CloudSite) {
	if !a.cloudOn() || s.State == "new" {
		return
	}
	var st cloudStatus
	if err := a.runner(ctx, "GET", "/sites/"+s.ID, nil, &st); err != nil {
		return
	}
	s.Run, s.Usage.DiskBytes = &st, st.Disk
	set := bson.M{"use.d": st.Disk}
	switch {
	case s.State == "building" && st.Build.State == "failed" && st.Build.Ver == s.BuildVer:
		set["st"], set["msg"] = "build_failed", st.Build.Error
	case s.State == "building" && st.Build.State == "built" && st.Build.Ver == s.BuildVer && time.Since(st.Build.EndedAt) > time.Minute:
		// Built, and the build's own watcher (cloudBuild) did not put it live: the API restarted meanwhile.
		a.spawn("cloud go live", func() { a.goLive(context.Background(), s.ID, s.BuildVer) })
	case s.Live > 0 && s.State != "building":
		switch st.State {
		case "running":
			if s.State != "running" {
				set["st"], set["msg"] = "running", ""
			}
		case "crashed":
			set["st"], set["msg"] = "crashed", fmt.Sprintf("The server stopped (exit code %d%s) and is being restarted. See the server log.", st.Exit, map[bool]string{true: ", out of memory", false: ""}[st.OOM])
		case "stopped":
			if s.State == "running" {
				set["st"], set["msg"] = "stopped", cmpOr(st.Note, "Stopped")
			}
		}
	}
	_ = a.setCloud(ctx, s, set)
	s.Run = &st
}

// cloudUpdate: PATCH /cloud/sites/:id {name, slug, env: [{name, value, keep}]} renames the site, moves its address, or
// sets its env variables: a value given replaces the one kept, keep keeps it, a name left out is dropped. A changed env
// reaches the running site at its next build or restart.
func (a *App) cloudUpdate(c *gin.Context) {
	if !cloudManager(c) {
		return
	}
	var in struct {
		Name *string `json:"name"`
		Slug *string `json:"slug"`
		Env  *[]struct {
			Name  string `json:"name"`
			Value string `json:"value"`
			Keep  bool   `json:"keep"`
		} `json:"env"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid site", err)
		return
	}
	s, found := a.cloudSiteOf(c)
	if !found {
		return
	}
	ctx, set, before := c.Request.Context(), bson.M{}, s
	if in.Name != nil {
		name := titleWords(*in.Name)
		if len(name) < 2 || len(name) > 80 {
			fail(c, 422, "Give the site a name of 2–80 characters")
			return
		}
		set["name"] = name
	}
	if in.Slug != nil && strings.TrimSpace(*in.Slug) != s.Slug {
		slug, err := a.cleanCloudSlug(ctx, *in.Slug, s.ID)
		if err != nil {
			operationError(c, err)
			return
		}
		a.forgetCloud(s.Slug)
		set["slug"] = slug
	}
	if in.Env != nil {
		if len(*in.Env) > maxCloudEnv {
			fail(c, 422, fmt.Sprintf("A site has up to %d env variables", maxCloudEnv))
			return
		}
		env := map[string][]byte{}
		for _, e := range *in.Env {
			name := strings.TrimSpace(e.Name)
			switch {
			case !cloudEnvName.MatchString(name):
				fail(c, 422, name+": an env name is capital letters, numbers and _, starting with a letter")
				return
			case slices.Contains(cloudReserved, name) || strings.HasPrefix(name, "ANNEX_"):
				fail(c, 422, name+" is set by AnnexOne Cloud; choose another name")
				return
			case len(e.Value) > maxCloudValue:
				fail(c, 422, name+" is over 8 KB")
				return
			case e.Keep && e.Value == "":
				if old, kept := s.Env[name]; kept {
					env[name] = old
				}
				continue
			}
			sealed, err := a.sealSecret("cloud:"+s.ID+":"+name, e.Value)
			if err != nil {
				fail(c, 500, "Could not keep the env values safely")
				return
			}
			env[name] = sealed
		}
		set["env"] = env
	}
	if len(set) == 0 {
		ok(c, 200, "Nothing changed", a.shownCloud(s))
		return
	}
	if err := a.setCloud(ctx, &s, set); err != nil {
		dbError(c, err)
		return
	}
	if err := a.auditChange(ctx, c, "changed cloud site", "cloud_sites", s.ID, s.Name, a.shownCloud(before), a.shownCloud(s)); err != nil {
		log.Printf("activity log: %v", err)
	}
	msg := "Site saved"
	if in.Env != nil && s.Live > 0 {
		msg = "Saved. Restart the site (or build again, for values used while building) to use the new env values."
	}
	ok(c, 200, msg, a.shownCloud(s))
}

// cloudDelete: DELETE /cloud/sites/:id stops the site and removes it and its files for good; its address is free again.
func (a *App) cloudDelete(c *gin.Context) {
	if !cloudManager(c) {
		return
	}
	s, found := a.cloudSiteOf(c)
	if !found {
		return
	}
	a.deleteCloud(c, s)
}

func (a *App) deleteCloud(c *gin.Context, s CloudSite) {
	ctx := c.Request.Context()
	if a.cloudOn() && s.State != "new" {
		if err := a.runner(ctx, "DELETE", "/sites/"+s.ID, nil, nil); err != nil {
			operationError(c, err)
			return
		}
	}
	if _, err := a.db.Collection("cloud_sites").DeleteOne(ctx, bson.M{"_id": s.ID}); err != nil {
		dbError(c, err)
		return
	}
	a.forgetCloud(s.Slug)
	_ = os.RemoveAll(filepath.Join(a.cfg.UploadDir, "cloud-uploads", s.ID))
	if err := a.auditChange(ctx, c, "deleted cloud site", "cloud_sites", s.ID, s.Name+" at "+a.cloudURL(s.Slug), a.shownCloud(s), nil); err != nil {
		log.Printf("activity log: %v", err)
	}
	ok(c, 200, s.Name+" deleted. Its address no longer opens.", nil)
}

// cloudUpload: PUT /cloud/sites/:id/upload?upload=&part=&parts= takes one part of a project's zip (AnnexOne Desktop
// sends them in order, cloudPart bytes each). The last part hands the whole zip to the runner, which unpacks and checks
// it: the reply is the site with its check, and Build opens when the check found nothing wrong.
func (a *App) cloudUpload(c *gin.Context) {
	if !cloudManager(c) {
		return
	}
	s, found := a.cloudSiteOf(c)
	if !found {
		return
	}
	up := c.Query("upload")
	part, e1 := strconv.Atoi(c.Query("part"))
	parts, e2 := strconv.Atoi(c.Query("parts"))
	most := max(s.Limits.UploadMB, 1) << 20
	switch {
	case !cloudUploadID.MatchString(up) || e1 != nil || e2 != nil || part < 0 || parts < 1 || part >= parts:
		fail(c, 400, "Send upload, part and parts")
		return
	case parts > most/cloudPart+1:
		fail(c, 413, fmt.Sprintf("The project is over this site's %d MB upload limit. Leave node_modules and build folders out.", s.Limits.UploadMB))
		return
	case s.State == "building":
		fail(c, 409, "A build is running; upload when it has finished")
		return
	case !a.cloudOn():
		operationError(c, errCloudOff)
		return
	}
	dir := filepath.Join(a.cfg.UploadDir, "cloud-uploads", s.ID, up)
	if err := os.MkdirAll(dir, 0o700); err != nil {
		fail(c, 500, "Could not take the upload")
		return
	}
	f, err := os.Create(filepath.Join(dir, fmt.Sprintf("%05d", part)))
	if err != nil {
		fail(c, 500, "Could not take the upload")
		return
	}
	n, err := io.Copy(f, io.LimitReader(c.Request.Body, cloudPart+1))
	f.Close()
	if err != nil || n > cloudPart {
		fail(c, 400, "A part broke off or is over 8 MB; upload again")
		return
	}
	if part < parts-1 {
		ok(c, 202, fmt.Sprintf("Part %d of %d", part+1, parts), gin.H{"part": part, "parts": parts})
		return
	}
	defer os.RemoveAll(filepath.Join(a.cfg.UploadDir, "cloud-uploads", s.ID))
	// Every part is here: they go to the runner one after another as one zip.
	readers, total := make([]io.Reader, 0, parts), int64(0)
	for i := range parts {
		pf, err := os.Open(filepath.Join(dir, fmt.Sprintf("%05d", i)))
		if err != nil {
			fail(c, 400, fmt.Sprintf("Part %d is missing; upload again", i+1))
			return
		}
		defer pf.Close()
		if info, e := pf.Stat(); e == nil {
			total += info.Size()
		}
		readers = append(readers, pf)
	}
	if total > int64(most) {
		fail(c, 413, fmt.Sprintf("The project is over this site's %d MB upload limit", s.Limits.UploadMB))
		return
	}
	ctx := c.Request.Context()
	ver := s.Version + 1
	var rep CloudCheck
	if err := a.runner(ctx, "PUT", fmt.Sprintf("/sites/%s/source?ver=%d&max=%d", s.ID, ver, max(int64(s.Limits.DiskMB)<<20/4, total)), io.MultiReader(readers...), &rep); err != nil {
		operationError(c, err)
		return
	}
	rep.At = time.Now().UTC().Truncate(time.Millisecond)
	state, msg := "checked", fmt.Sprintf("Version %d checked: %s. Build it to put it live.", ver, cmpOr(rep.Label, rep.Framework))
	if len(rep.Errors) > 0 {
		state, msg = "check_failed", rep.Errors[0]
	}
	if s.Live > 0 && state == "check_failed" {
		state = s.State // the live version keeps running; only the new upload failed its check
	}
	if err := a.setCloud(ctx, &s, bson.M{"ver": ver, "chk": rep, "st": state, "msg": msg}); err != nil {
		dbError(c, err)
		return
	}
	if err := a.auditChange(ctx, c, "uploaded cloud site", "cloud_sites", s.ID, fmt.Sprintf("%s version %d: %s, %d files", s.Name, ver, cmpOr(rep.Label, "not runnable"), rep.Files), nil, nil); err != nil {
		log.Printf("activity log: %v", err)
	}
	ok(c, 200, msg, a.shownCloud(s))
}

// cloudEnvList is the site's env variables as NAME=value, opened for the runner.
func (a *App) cloudEnvList(s CloudSite) []string {
	out := make([]string, 0, len(s.Env))
	for name, sealed := range s.Env {
		out = append(out, name+"="+a.openSecret("cloud:"+s.ID+":"+name, sealed))
	}
	slices.Sort(out)
	return out
}

// cloudBuild: POST /cloud/sites/:id/build builds the newest checked upload. The reply comes at once; GET /cloud/sites/:id
// follows the build, and the site goes live by itself once it is built.
func (a *App) cloudBuild(c *gin.Context) {
	if !cloudManager(c) {
		return
	}
	s, found := a.cloudSiteOf(c)
	if !found {
		return
	}
	switch {
	case s.Check == nil || s.Version == 0:
		fail(c, 409, "Upload the project first")
		return
	case len(s.Check.Errors) > 0:
		fail(c, 409, "Fix what the check found, then upload again: "+s.Check.Errors[0])
		return
	case s.State == "building":
		fail(c, 409, "A build is already running")
		return
	}
	ctx := c.Request.Context()
	b := gin.H{"ver": s.Version, "install": s.Check.Install, "build": s.Check.Build, "mode": s.Check.Mode, "output": s.Check.Output, "env": a.cloudEnvList(s), "memoryMb": s.Limits.MemoryMB, "cpuMilli": s.Limits.CPUMilli, "minutes": s.Limits.BuildMinutes}
	if err := a.runner(ctx, "POST", "/sites/"+s.ID+"/build", jsonBody(b), nil); err != nil {
		operationError(c, err)
		return
	}
	ver := s.Version
	if err := a.setCloud(ctx, &s, bson.M{"st": "building", "b_ver": ver, "msg": fmt.Sprintf("Building version %d", ver)}); err != nil {
		dbError(c, err)
		return
	}
	if err := a.auditChange(ctx, c, "built cloud site", "cloud_sites", s.ID, fmt.Sprintf("%s version %d", s.Name, ver), nil, nil); err != nil {
		log.Printf("activity log: %v", err)
	}
	id, minutes := s.ID, s.Limits.BuildMinutes
	a.spawn("cloud build", func() {
		// The build is followed here until it ends, then the new version goes live.
		ctx, cancel := context.WithTimeout(context.Background(), time.Duration(minutes+3)*time.Minute)
		defer cancel()
		for {
			select {
			case <-ctx.Done():
				return
			case <-a.quit:
				return
			case <-time.After(3 * time.Second):
			}
			var st cloudStatus
			if a.runner(ctx, "GET", "/sites/"+id, nil, &st) != nil || st.Build.Ver != ver || st.Build.State == "queued" || st.Build.State == "building" {
				continue
			}
			if st.Build.State == "built" {
				a.goLive(ctx, id, ver)
			} else {
				var site CloudSite
				if a.db.Collection("cloud_sites").FindOne(ctx, bson.M{"_id": id}).Decode(&site) == nil {
					_ = a.setCloud(ctx, &site, bson.M{"st": "build_failed", "msg": cmpOr(st.Build.Error, "The build failed. See the build log.")})
				}
			}
			return
		}
	})
	ok(c, 202, fmt.Sprintf("Building version %d", ver), a.shownCloud(s))
}

// goLive runs a built version and marks the site running (live), or tells why it could not start.
func (a *App) goLive(ctx context.Context, id string, ver int) {
	var s CloudSite
	if err := a.db.Collection("cloud_sites").FindOne(ctx, bson.M{"_id": id}).Decode(&s); err != nil {
		return
	}
	if err := a.startCloud(ctx, &s, ver); err != nil {
		_ = a.setCloud(ctx, &s, bson.M{"st": "build_failed", "msg": "Built, but the site could not start: " + err.Error()})
		return
	}
	now := time.Now().UTC().Truncate(time.Millisecond)
	_ = a.setCloud(ctx, &s, bson.M{"st": "running", "live": ver, "b_at": now, "l_at": now, "msg": fmt.Sprintf("Version %d is live at %s", ver, a.cloudURL(s.Slug))})
}

// startCloud asks the runner to run version ver as the site's limits and env say now.
func (a *App) startCloud(ctx context.Context, s *CloudSite, ver int) error {
	if s.Check == nil {
		return businessError("Upload the project first")
	}
	run := gin.H{"ver": ver, "mode": s.Check.Mode, "output": s.Check.Output, "start": s.Check.Start, "env": a.cloudEnvList(*s), "memoryMb": s.Limits.MemoryMB, "cpuMilli": s.Limits.CPUMilli, "diskMb": s.Limits.DiskMB, "egress": s.Limits.Egress, "url": a.cloudURL(s.Slug)}
	return a.runner(ctx, "POST", "/sites/"+s.ID+"/start", jsonBody(run), nil)
}

// cloudStart: POST /cloud/sites/:id/start runs the live version again (a restart, when it runs), with today's env.
func (a *App) cloudStart(c *gin.Context) {
	if !cloudManager(c) {
		return
	}
	s, found := a.cloudSiteOf(c)
	if !found {
		return
	}
	a.restartCloud(c, s)
}

func (a *App) restartCloud(c *gin.Context, s CloudSite) {
	ctx := c.Request.Context()
	if s.Live == 0 {
		fail(c, 409, "Build the site first")
		return
	}
	if s.State == "building" {
		fail(c, 409, "A build is running; it starts the site when it ends")
		return
	}
	if err := a.startCloud(ctx, &s, s.Live); err != nil {
		operationError(c, err)
		return
	}
	if err := a.setCloud(ctx, &s, bson.M{"st": "running", "msg": fmt.Sprintf("Version %d is live at %s", s.Live, a.cloudURL(s.Slug))}); err != nil {
		dbError(c, err)
		return
	}
	if err := a.auditChange(ctx, c, "started cloud site", "cloud_sites", s.ID, s.Name, nil, nil); err != nil {
		log.Printf("activity log: %v", err)
	}
	ok(c, 200, s.Name+" is running", a.shownCloud(s))
}

// cloudStop: POST /cloud/sites/:id/stop takes the site offline; visitors see that it is stopped.
func (a *App) cloudStop(c *gin.Context) {
	if !cloudManager(c) {
		return
	}
	s, found := a.cloudSiteOf(c)
	if !found {
		return
	}
	a.stopCloud(c, s, "Stopped")
}

func (a *App) stopCloud(c *gin.Context, s CloudSite, why string) {
	ctx := c.Request.Context()
	if s.Live == 0 {
		fail(c, 409, "The site is not running")
		return
	}
	if err := a.runner(ctx, "POST", "/sites/"+s.ID+"/stop", nil, nil); err != nil {
		operationError(c, err)
		return
	}
	if err := a.setCloud(ctx, &s, bson.M{"st": "stopped", "msg": why}); err != nil {
		dbError(c, err)
		return
	}
	if err := a.auditChange(ctx, c, "stopped cloud site", "cloud_sites", s.ID, s.Name+": "+why, nil, nil); err != nil {
		log.Printf("activity log: %v", err)
	}
	ok(c, 200, s.Name+" stopped", a.shownCloud(s))
}

// cloudLogs: GET /cloud/sites/:id/logs?kind=build|run&tail= is the build's log or the server's last lines, as text.
func (a *App) cloudLogs(c *gin.Context) {
	s, found := a.cloudSiteOf(c)
	if !found {
		return
	}
	kind := map[bool]string{true: "run", false: "build"}[c.Query("kind") == "run"]
	tail, _ := strconv.Atoi(c.Query("tail"))
	var text string
	if s.State != "new" {
		if err := a.runner(c.Request.Context(), "GET", fmt.Sprintf("/sites/%s/logs?kind=%s&tail=%d", s.ID, kind, min(max(tail, 100), 2000)), nil, &text); err != nil {
			operationError(c, err)
			return
		}
	}
	ok(c, 200, "Log", gin.H{"kind": kind, "text": text})
}

// ----- root: every company's site and its limits (/api/root/cloud) -----

// rootCloud: GET /root/cloud, every site on the server with its company, newest first.
func (a *App) rootCloud(c *gin.Context) {
	ctx := c.Request.Context()
	var list []CloudSite
	cur, err := a.db.Collection("cloud_sites").Find(ctx, bson.M{}, options.Find().SetSort(bson.D{{Key: "c_at", Value: -1}}).SetLimit(1000))
	if err == nil {
		err = cur.All(ctx, &list)
	}
	if err != nil {
		dbError(c, err)
		return
	}
	tids := make([]string, 0, len(list))
	for _, s := range list {
		tids = append(tids, s.TenantID)
	}
	names := map[string]string{}
	var cos []Company
	if cur, err := a.db.Collection("companies").Find(ctx, bson.M{"_id": bson.M{"$in": tids}}, options.Find().SetProjection(bson.M{"name": 1})); err == nil && cur.All(ctx, &cos) == nil {
		for _, co := range cos {
			names[co.ID] = co.Name
		}
	}
	for i := range list {
		list[i] = a.shownCloud(list[i])
		list[i].Company = names[list[i].TenantID]
	}
	ok(c, 200, fmt.Sprintf("%d sites", len(list)), gin.H{"sites": list, "on": a.cloudOn(), "domain": a.cloudDomain(), "limits": a.defaultCloudLimits()})
}

// rootCloudSite is any company's site, for root.
func (a *App) rootCloudSite(c *gin.Context) (CloudSite, bool) {
	var s CloudSite
	if err := a.db.Collection("cloud_sites").FindOne(c.Request.Context(), bson.M{"_id": c.Param("id")}).Decode(&s); err != nil {
		dbError(c, err)
		return s, false
	}
	return s, true
}

// rootCloudLimits: PATCH /root/cloud/:id {limits} sets what the site may use; memory, CPU and the internet reach the
// running site at once (it restarts), the rest at its next upload or build.
func (a *App) rootCloudLimits(c *gin.Context) {
	var in struct {
		Limits CloudLimits `json:"limits"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid limits", err)
		return
	}
	l := in.Limits
	switch {
	case l.DiskMB < 50 || l.DiskMB > 200_000:
		fail(c, 422, "Disk is 50 MB to 200 GB")
		return
	case l.MemoryMB < 64 || l.MemoryMB > 64_000:
		fail(c, 422, "Memory is 64 MB to 64 GB")
		return
	case l.CPUMilli < 50 || l.CPUMilli > 32_000:
		fail(c, 422, "CPU is 0.05 to 32 cores")
		return
	case l.BandwidthGB < 1 || l.BandwidthGB > 100_000:
		fail(c, 422, "Bandwidth is 1 GB to 100 TB a month")
		return
	case l.UploadMB < 1 || l.UploadMB > 4_000:
		fail(c, 422, "An upload is 1 MB to 4 GB")
		return
	case l.BuildMinutes < 1 || l.BuildMinutes > 120:
		fail(c, 422, "A build takes 1 to 120 minutes")
		return
	case l.RPM < 10 || l.RPM > 100_000:
		fail(c, 422, "A visitor makes 10 to 100,000 requests a minute")
		return
	}
	s, found := a.rootCloudSite(c)
	if !found {
		return
	}
	ctx, before := c.Request.Context(), s.Limits
	if err := a.setCloud(ctx, &s, bson.M{"lim": l}); err != nil {
		dbError(c, err)
		return
	}
	msg := "Limits saved"
	if s.Live > 0 && (s.State == "running" || s.State == "crashed") && (before.MemoryMB != l.MemoryMB || before.CPUMilli != l.CPUMilli || before.Egress != l.Egress || before.DiskMB != l.DiskMB) {
		if err := a.startCloud(ctx, &s, s.Live); err != nil {
			msg = "Limits saved; the site did not restart: " + err.Error()
		} else {
			msg = "Limits saved; the site restarted with them"
		}
	}
	if err := a.auditChange(ctx, c, "changed cloud site limits", "cloud_sites", s.ID, s.Name, before, l); err != nil {
		log.Printf("activity log: %v", err)
	}
	ok(c, 200, msg, a.shownCloud(s))
}

// rootCloudStop, rootCloudStart and rootCloudDelete: POST /root/cloud/:id/stop|start, DELETE /root/cloud/:id.
func (a *App) rootCloudStop(c *gin.Context) {
	if s, found := a.rootCloudSite(c); found {
		a.stopCloud(c, s, "Stopped by AnnexOne")
	}
}

func (a *App) rootCloudStart(c *gin.Context) {
	if s, found := a.rootCloudSite(c); found {
		a.restartCloud(c, s)
	}
}

func (a *App) rootCloudDelete(c *gin.Context) {
	if s, found := a.rootCloudSite(c); found {
		a.deleteCloud(c, s)
	}
}

// ----- visitors: <slug>.<CLOUD_DOMAIN> -----

// cloudBySlug is the site at an address, kept 10 seconds so a busy site costs no read a request.
func (a *App) cloudBySlug(ctx context.Context, slug string) (CloudSite, bool) {
	if v, found := a.cloud.bySlug.Load(slug); found {
		if e := v.(cloudEntry); time.Since(e.at) < 10*time.Second {
			return e.site, e.site.ID != ""
		}
	}
	var s CloudSite
	err := a.db.Collection("cloud_sites").FindOne(ctx, bson.M{"slug": slug}, options.FindOne().SetProjection(bson.M{"env": 0, "chk": 0})).Decode(&s)
	if err != nil && !errors.Is(err, mongo.ErrNoDocuments) {
		return s, false
	}
	a.cloud.bySlug.Store(slug, cloudEntry{site: s, at: time.Now()})
	return s, s.ID != ""
}

// visit counts a visitor's request this minute; false past the site's limit.
func (h *cloudHub) visit(site, ip string, limit int) bool {
	h.mu.Lock()
	defer h.mu.Unlock()
	if w := time.Now().Unix() / 60; w != h.window {
		h.window, h.hits = w, map[string]int{}
	}
	key := site + "|" + ip
	h.hits[key]++
	return h.hits[key] <= limit
}

func (h *cloudHub) meterOf(id string) *cloudMeter {
	h.mu.Lock()
	defer h.mu.Unlock()
	m := h.meter[id]
	if m == nil {
		m = &cloudMeter{}
		h.meter[id] = m
	}
	return m
}

// countingWriter counts the bytes a visitor is sent.
type countingWriter struct {
	gin.ResponseWriter
	n *atomic.Int64
}

func (w countingWriter) Write(b []byte) (int, error) {
	n, err := w.ResponseWriter.Write(b)
	w.n.Add(int64(n))
	return n, err
}

func (w countingWriter) Unwrap() http.ResponseWriter { return w.ResponseWriter }

// serveCloud answers a visitor of a site's address: /_annex here, everything else from the site on the runner. It runs
// first (hostGate), so nothing of the app answers on a site's address.
func (a *App) serveCloud(c *gin.Context, slug string) {
	ctx := c.Request.Context()
	s, found := a.cloudBySlug(ctx, slug)
	if !found {
		cloudPage(c, 404, "No site here", "No site has this address. Check it for typing mistakes.")
		return
	}
	if !a.cloud.visit(s.ID, c.ClientIP(), max(s.Limits.RPM, 10)) {
		c.Header("Retry-After", "60")
		cloudPage(c, 429, "Too many requests", "Wait a minute and try again.")
		return
	}
	m := a.cloud.meterOf(s.ID)
	month := time.Now().UTC().Format("2006-01")
	used := m.bytes.Load()
	if s.Usage.Month == month {
		used += s.Usage.Bytes
	}
	if s.Limits.BandwidthGB > 0 && used > int64(s.Limits.BandwidthGB)<<30 {
		cloudPage(c, 509, "This site is resting", "It has used its bandwidth for the month. Its owner can ask for more.")
		return
	}
	m.reqs.Add(1)
	c.Writer = countingWriter{ResponseWriter: c.Writer, n: &m.bytes}
	// A page or a stream may take its time; a visitor's upload, 25 MB at most.
	rc := http.NewResponseController(c.Writer)
	_ = rc.SetReadDeadline(time.Now().Add(5 * time.Minute))
	_ = rc.SetWriteDeadline(time.Now().Add(30 * time.Minute))
	c.Request.Body = http.MaxBytesReader(c.Writer, c.Request.Body, 25<<20)
	if rest, isData := strings.CutPrefix(c.Request.URL.Path, "/_annex/"); isData {
		a.cloudData(c, s, rest)
		return
	}
	if s.Live == 0 {
		cloudPage(c, 503, "Coming soon", s.Name+" is being built. Try again in a few minutes.")
		return
	}
	if s.State == "stopped" {
		cloudPage(c, 503, "This site is not running", "Its owner has stopped it for now.")
		return
	}
	target, err := url.Parse(strings.TrimRight(a.cfg.CloudURL, "/"))
	if err != nil {
		cloudPage(c, 502, "This site is not reachable", "Try again in a minute.")
		return
	}
	proto := "http"
	if c.Request.TLS != nil || a.cfg.SecureCookies {
		proto = "https"
	}
	p := &httputil.ReverseProxy{
		Rewrite: func(pr *httputil.ProxyRequest) {
			pr.SetURL(target)
			pr.Out.URL.Path, pr.Out.URL.RawPath = "/proxy/"+s.ID+pr.In.URL.Path, ""
			pr.Out.Host = target.Host
			pr.Out.Header.Set("X-Cloud-Key", a.cfg.CloudKey)
			pr.Out.Header.Set("X-Forwarded-Host", pr.In.Host)
			pr.Out.Header.Set("X-Forwarded-Proto", proto)
			pr.Out.Header.Set("X-Forwarded-For", c.ClientIP())
			pr.Out.Header.Set("X-Real-Ip", c.ClientIP())
		},
		FlushInterval: -1,
		ErrorHandler: func(w http.ResponseWriter, _ *http.Request, err error) {
			log.Printf("cloud site %s: %v", s.ID, err)
			w.Header().Set("Content-Type", "text/html; charset=utf-8")
			w.WriteHeader(502)
			_, _ = io.WriteString(w, cloudHTML("This site is not reachable", "AnnexOne Cloud did not answer. Try again in a minute."))
		},
	}
	p.ServeHTTP(c.Writer, c.Request)
	c.Abort()
}

// cloudMeterLoop writes the bytes and requests counted every 30 seconds, onto this month's usage.
func (a *App) cloudMeterLoop() {
	for {
		select {
		case <-a.quit:
			return
		case <-time.After(30 * time.Second):
		}
		a.cloud.mu.Lock()
		meters := a.cloud.meter
		a.cloud.meter = map[string]*cloudMeter{}
		a.cloud.mu.Unlock()
		month := time.Now().UTC().Format("2006-01")
		ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
		for id, m := range meters {
			b, r := m.bytes.Load(), m.reqs.Load()
			if b == 0 && r == 0 {
				continue
			}
			col := a.db.Collection("cloud_sites")
			res, err := col.UpdateOne(ctx, bson.M{"_id": id, "use.m": month}, bson.M{"$inc": bson.M{"use.b": b, "use.r": r}})
			if err == nil && res.MatchedCount == 0 {
				// The first count of a new month starts it afresh.
				_, err = col.UpdateOne(ctx, bson.M{"_id": id}, bson.M{"$set": bson.M{"use.m": month, "use.b": b, "use.r": r}})
			}
			if err != nil {
				log.Printf("cloud usage of %s: %v", id, err)
			}
		}
		cancel()
	}
}

func cloudHTML(title, text string) string {
	return fmt.Sprintf(`<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta name="robots" content="noindex"><title>%[1]s</title><style>body{margin:0;min-height:100vh;display:grid;place-items:center;font:15px/1.6 ui-sans-serif,system-ui,sans-serif;background:radial-gradient(60rem 30rem at 50%% -10%%,#eef2ff,#fafafa);color:#18181b}main{max-width:28rem;padding:2rem;text-align:center}h1{font-size:1.375rem;letter-spacing:-.02em;margin:0 0 .5rem}p{color:#71717a;margin:0}small{display:block;margin-top:2.5rem;color:#a1a1aa;font-size:.75rem;letter-spacing:.08em;text-transform:uppercase}</style></head><body><main><h1>%[1]s</h1><p>%[2]s</p><small>AnnexOne Cloud</small></main></body></html>`, htmlText(title), htmlText(text))
}

func htmlText(s string) string {
	return strings.NewReplacer("&", "&amp;", "<", "&lt;", ">", "&gt;", `"`, "&quot;").Replace(s)
}

// cloudPage is a short page of AnnexOne Cloud's own, for a visitor when the site cannot answer.
func cloudPage(c *gin.Context, status int, title, text string) {
	c.Header("Cache-Control", "no-store")
	c.Data(status, "text/html; charset=utf-8", []byte(cloudHTML(title, text)))
	c.Abort()
}

// ----- the site's data: /_annex on its address, and the runner's /api/cloud/feed for its server -----

// cloudFeed: /api/cloud/feed/:site/*path is the runner passing on a site server's /_annex call; the shared key proves it.
func (a *App) cloudFeed(c *gin.Context) {
	if !a.cloudOn() || c.GetHeader("X-Cloud-Key") == "" || subtle.ConstantTimeCompare([]byte(c.GetHeader("X-Cloud-Key")), []byte(a.cfg.CloudKey)) != 1 {
		fail(c, 404, "Not found")
		return
	}
	var s CloudSite
	if err := a.db.Collection("cloud_sites").FindOne(c.Request.Context(), bson.M{"_id": c.Param("site")}, options.FindOne().SetProjection(bson.M{"env": 0})).Decode(&s); err != nil {
		dbError(c, err)
		return
	}
	a.cloudData(c, s, strings.TrimPrefix(c.Param("path"), "/"))
}

// cloudProduct is a product as a site gets it: what a shopping link could show of it (shownProduct, no purchase rate,
// racks or minimums), its metal, and its price a piece when it has one.
type cloudProduct struct {
	shopProduct
	ImageURLs []string `json:"imageUrls,omitempty"`
}

// cloudData answers a site's read of its company: company, products[/<id>] (?q, category, metal, limit, after),
// categories and images/<id> (?size=thumb). Only public products (Public product on each, Change catalog on many) and
// the company's own details go out; nothing of another company, and nothing is written.
func (a *App) cloudData(c *gin.Context, s CloudSite, rest string) {
	ctx := c.Request.Context()
	c.Header("Cache-Control", "public, max-age=30")
	c.Header("Access-Control-Allow-Origin", a.cloudURL(s.Slug))
	if c.Request.Method != http.MethodGet && c.Request.Method != http.MethodHead {
		c.JSON(405, gin.H{"error": "AnnexOne's data is read only"})
		return
	}
	var co Company
	if err := a.readCompany(ctx, s.TenantID, &co); err != nil {
		c.JSON(404, gin.H{"error": "The site's company is gone"})
		return
	}
	parts := strings.Split(strings.Trim(rest, "/"), "/")
	public := bson.M{"tid": s.TenantID, "is_delete": bson.M{"$ne": true}, "sell.nol": bson.M{"$ne": true}}
	shown := func(rows []Record) []cloudProduct {
		ids := make([]string, len(rows))
		for i, p := range rows {
			ids[i] = p.ID
		}
		held, _ := a.heldStock(ctx, s.TenantID, ids)
		places := productGroupNames(co)
		out := make([]cloudProduct, len(rows))
		for i, p := range rows {
			p.Stocks = freeStock(p, held)
			sp := shownProduct(p, linkFields, places[p.ID], Wholesale)
			sp.Metal = p.Metal
			if price, _ := retailPrice(p, ""); price > 0 {
				sp.PricePaise = price
			}
			out[i] = cloudProduct{shopProduct: sp}
			for _, img := range sp.Images {
				out[i].ImageURLs = append(out[i].ImageURLs, "/_annex/images/"+img)
			}
		}
		return out
	}
	switch {
	case parts[0] == "" || parts[0] == "company":
		d := gin.H{"name": co.Name, "businessType": co.BusinessType, "phone": co.Phone, "email": co.Email, "address": co.Address, "city": co.City, "state": co.State, "pincode": co.Pincode, "gstin": co.GSTIN, "site": a.cloudURL(s.Slug)}
		if co.Logo != "" {
			d["logo"] = "/_annex/images/" + co.Logo
		}
		c.JSON(200, gin.H{"data": d})
	case parts[0] == "categories":
		var list []string
		if err := a.col("products").Distinct(ctx, "cat", public).Decode(&list); err != nil {
			c.JSON(500, gin.H{"error": "Could not read the categories"})
			return
		}
		list = slices.DeleteFunc(list, func(s string) bool { return s == "" })
		slices.Sort(list)
		c.JSON(200, gin.H{"data": list})
	case parts[0] == "products" && len(parts) == 2:
		rows, err := a.findRecords(ctx, "products", merge(public, bson.M{"_id": parts[1]}), options.Find().SetLimit(1))
		if err != nil || len(rows) == 0 {
			c.JSON(404, gin.H{"error": "No such product"})
			return
		}
		c.JSON(200, gin.H{"data": shown(rows)[0]})
	case parts[0] == "products":
		filter := public
		if q := strings.TrimSpace(c.Query("q")); q != "" && len(q) <= 60 {
			filter = merge(filter, bson.M{"$or": bson.A{bson.M{"name": bson.M{"$regex": regexp.QuoteMeta(q), "$options": "i"}}, bson.M{"code": q}}})
		}
		if cat := c.Query("category"); cat != "" {
			filter = merge(filter, bson.M{"cat": cat})
		}
		if metal := c.Query("metal"); metal != "" {
			filter = merge(filter, bson.M{"c": metal})
		}
		if after := c.Query("after"); after != "" {
			filter = merge(filter, bson.M{"_id": bson.M{"$gt": after}})
		}
		limit, _ := strconv.Atoi(c.Query("limit"))
		limit = min(max(limit, 1), 100)
		if c.Query("limit") == "" {
			limit = 50
		}
		rows, err := a.findRecords(ctx, "products", filter, options.Find().SetSort(bson.D{{Key: "_id", Value: 1}}).SetLimit(int64(limit)))
		if err != nil {
			c.JSON(500, gin.H{"error": "Could not read the products"})
			return
		}
		next := ""
		if len(rows) == limit {
			next = rows[len(rows)-1].ID
		}
		c.JSON(200, gin.H{"data": shown(rows), "next": next})
	case parts[0] == "images" && len(parts) == 2:
		id := parts[1]
		allowed := id == co.Logo || a.col("products").FindOne(ctx, merge(public, bson.M{"$or": bson.A{bson.M{"imgs": id}, bson.M{"sell.blks.img": id}}}), options.FindOne().SetProjection(bson.M{"_id": 1})).Err() == nil
		if !allowed {
			c.JSON(404, gin.H{"error": "No such image"})
			return
		}
		var img Image
		if err := a.db.Collection("images").FindOne(ctx, bson.M{"_id": id, "tid": s.TenantID}).Decode(&img); err != nil {
			c.JSON(404, gin.H{"error": "No such image"})
			return
		}
		f, kind, err := a.openImage(img, c.Query("size") == "thumb")
		if err != nil {
			c.JSON(404, gin.H{"error": "No such image"})
			return
		}
		defer f.Close()
		c.Header("Content-Type", kind)
		c.Header("Cache-Control", "public, max-age=86400")
		http.ServeContent(c.Writer, c.Request, "", img.CreatedAt, f)
	default:
		c.JSON(404, gin.H{"error": "Ask for company, products, products/<id>, categories or images/<id>"})
	}
}
