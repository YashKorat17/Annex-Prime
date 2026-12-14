package app

import (
	"bytes"
	"compress/gzip"
	"context"
	"crypto/rand"
	"encoding/json"
	"errors"
	"fmt"
	"annexprime/backend/internal/docdb"
	"github.com/alicebob/miniredis/v2"
	"github.com/gin-gonic/gin"
	"github.com/redis/go-redis/v9"
	"io"
	"io/fs"

	"log"
	"net/http"
	"net/url"
	"os"
	"path"
	"path/filepath"
	"runtime/debug"
	"slices"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"annexprime/backend/internal/docdb/options"
	"golang.org/x/sync/singleflight"
)

type App struct {
	cfg      Config
	scylla   *docdb.Client
	db       *docdb.Database
	// mart holds AnnexMart's collections and files the uploads' (martCollections, fileCollections in store.go).
	mart, files *docdb.Database
	redis    *redis.Client
	memory   *miniredis.Miniredis // stands in for Redis when cfg.Redis is off
	live     *liveHub             // the one Redis subscription every live, shop and scan stream shares
	index    *searchIndex
	indexQ   chan []Record                        // records waiting to reach the search copy
	mail     func(to, subject, body string) error // sends one plain-text email
	jobs     sync.WaitGroup                       // work running after its request ended
	lowWait  sync.Map                             // companies with a low stock check waiting to run
	streamMu sync.Mutex
	streamN  map[string]int // user ID (or a shop visitor's address) → their open live and scan streams
	quit     chan struct{}  // closed by Close: background loops stop
	shut     sync.Once
	// pinSecret is the server key M-Pins are hashed under (mpin.go); pinSecretID names it on each M-Pin.
	pinSecret   []byte
	pinSecretID string
	// started is when this API started; statusLast is /api/status's last answer (status.go).
	started    time.Time
	statusLast statusCache
	// eventQ carries background events handled by worker goroutines (events.go).
	eventQ  chan Event
	eventWG sync.WaitGroup
	// hotUsers, hotAccess, hotCompanies, hotBlocks, hotSessions, hotAuditCount, hotCategories, hotOwners, hotNames cache frequent reads across 64 shards (hot.go).
	hotUsers, hotAccess, hotCompanies, hotBlocks, hotSessions, hotAuditCount, hotCategories, hotOwners, hotNames *hotCache
	// lists holds the first page of whole lists as sent, while they stay as they were (listcache.go).
	lists *listCache
	// hotSite caches public site flags lock-free (site.go).
	hotSite atomic.Pointer[cachedSiteFlags]
	// auditGen bumps atomically whenever new audit entries commit, keeping hotAuditCount exact.
	auditGen atomic.Uint64
	// selfEmpSeen remembers companies whose Self employee is confirmed present (records.go).
	selfEmpSeen sync.Map
	// staticCache holds pre-compressed frontend assets in memory so static requests do zero disk/gzip work.
	staticCache map[string]*staticEntry
	// seats are the heavy reads running now, heavySeats at most (admit.go).
	seats chan struct{}
	// lanes are the light reads running now (admit.go).
	lanes chan struct{}
	// writeLanes are the mutating requests running now (admit.go).
	writeLanes chan struct{}
	// searches are the searches running now (admit.go searchSeated).
	searches chan struct{}
	// auditQ buffers committed transaction audit entries for background persistence outside 2PC.
	auditQ chan []Audit
	// liveQ buffers Redis pub/sub and list-version invalidation off request hot paths.
	liveQ chan liveMsg
	// logQ buffers JSONL activity-log appends to a background writer.
	logQ    chan []Audit
	logDone chan struct{}
	// tenantLocks serializes concurrent transactions for the same company to prevent LWT conflict storms.
	tenantLocks [2048]sync.Mutex
	// recordLocks serializes concurrent mutations targeting the same record ID so Scylla LWTs never contend on hot records.
	recordLocks [2048]sync.Mutex
	// userGroup, accessGroup, and listGroup coalesce concurrent cold-cache reads for the same user, tenant, or list page.
	userGroup, accessGroup, listGroup singleflight.Group
	// dflt is the default plan as last read, at dfltAt (plans.go defaultPlan).
	dfltMu sync.Mutex
	dflt   *Plan
	dfltAt time.Time
	// selfMu serializes creating a company's built-in Self employee so concurrent requests cannot insert duplicates.
	selfMu sync.Mutex
	// phoneKeysReady: every customer and product has its phone keys, so phone lookups use their index (phonekeys.go).
	phoneKeysReady atomic.Bool
}

// safely runs fn and logs a panic instead of letting it end the API: gin's recovery guards requests only,
// so one bad record in background work would otherwise stop the app for every company.
func safely(name string, fn func()) {
	defer func() {
		if r := recover(); r != nil {
			log.Printf("%s stopped: %v\n%s", name, r, debug.Stack())
		}
	}()
	fn()
}

// spawn runs work that outlives its request; Close gives it a moment to finish.
func (a *App) spawn(name string, fn func()) {
	a.jobs.Add(1)
	go func() {
		defer a.jobs.Done()
		safely(name, fn)
	}()
}

// Connection pool for Redis. Every signed-in request reads Redis, so under 10k concurrent users
// a large pool avoids waiting on connections.
const (
	redisPool = 512
)

func New(ctx context.Context, cfg Config) (*App, error) {
	m, err := docdb.Connect(ctx, docdb.Config{
		Hosts:             cfg.ScyllaHosts,
		Port:              cfg.ScyllaPort,
		Username:          cfg.ScyllaUser,
		Password:          cfg.ScyllaPassword,
		DefaultKeyspace:   cfg.Database,
		ReplicationFactor: cfg.ScyllaRF,
		Keyspaces:         []string{cfg.Database, cfg.MartDatabase, cfg.FilesDatabase, cfg.StatsDatabase},
	})
	if err != nil {
		return nil, err
	}
	if err = m.Ping(ctx); err != nil {
		_ = m.Disconnect(context.Background())
		return nil, err
	}
	// Every Redis call is one small read or write on this machine or the private network, so a slow one means
	// Redis is in trouble: the request hears so in seconds instead of piling up behind it. A request's own
	// deadline counts too. Pub/sub waits for messages without a read timeout of its own (see liveHub).
	opts := &redis.Options{Addr: cfg.RedisAddr, Password: cfg.RedisPassword, DialTimeout: 5 * time.Second, ReadTimeout: 3 * time.Second, WriteTimeout: 3 * time.Second,
		ContextTimeoutEnabled: true, PoolTimeout: 4 * time.Second, PoolSize: redisPool, MinIdleConns: 32, ConnMaxIdleTime: 5 * time.Minute}
	quit := make(chan struct{})
	var memory *miniredis.Miniredis
	if !cfg.Redis {
		// ponytail: Redis inside this process, on 127.0.0.1 behind a random password; sessions, codes and rate
		// limits end with each API start. USE_REDIS=yes in production keeps them in a real Redis.
		memory = miniredis.NewMiniRedis()
		opts.Password = rand.Text()
		memory.RequireAuth(opts.Password)
		if err = memory.StartAddr("127.0.0.1:0"); err != nil {
			_ = m.Disconnect(context.Background())
			return nil, err
		}
		opts.Addr = memory.Addr()
		// It expires keys only when told that time passed; the clock stops with the API.
		go func() {
			tick := time.NewTicker(time.Second)
			defer tick.Stop()
			for {
				select {
				case <-quit:
					return
				case <-tick.C:
					memory.FastForward(time.Second)
				}
			}
		}()
	}
	r := redis.NewClient(opts)
	if err = r.Ping(ctx).Err(); err != nil {
		close(quit)
		_ = m.Disconnect(context.Background())
		_ = r.Close()
		if memory != nil {
			memory.Close()
		}
		return nil, err
	}
	a := &App{
		cfg:           cfg,
		scylla:        m,
		db:            m.Database(cfg.Database),
		mart:          m.Database(cfg.MartDatabase),
		files:         m.Database(cfg.FilesDatabase),
		redis:         r,
		memory:        memory,
		live:          newLiveHub(r),
		index:         newSearchIndex(cfg, r),
		indexQ:        make(chan []Record, 256),
		eventQ:        make(chan Event, 16384),
		auditQ:        make(chan []Audit, 16384),
		liveQ:         make(chan liveMsg, 16384),
		logQ:          make(chan []Audit, 16384),
		logDone:       make(chan struct{}),
		streamN:       map[string]int{},
		quit:          quit,
		started:       time.Now(),
		hotUsers:      newHotCache(),
		hotAccess:     newHotCache(),
		hotCompanies:  newHotCache(),
		hotBlocks:     newHotCacheTTL(2*time.Second, 65536),
		hotSessions:   newHotCacheTTL(2*time.Second, 65536),
		hotAuditCount: newHotCacheTTL(5*time.Second, 65536),
		hotCategories: newHotCache(),
		hotOwners:     newHotCacheTTL(30*time.Second, 200000),
		hotNames:      newHotCacheTTL(15*time.Second, 200000),
		lists:         newListCache(),
		staticCache:   loadStaticCache(cfg.StaticDir),
		seats:         make(chan struct{}, heavySeats),
		lanes:         make(chan struct{}, lanes),
		writeLanes:    make(chan struct{}, writeLanes),
		searches:      make(chan struct{}, searchSeats),
	}
	a.mail = a.sendMail
	if a.pinSecret, a.pinSecretID, err = loadPinSecret(cfg); err != nil {
		a.Close()
		return nil, err
	}
	// Before the indexes, which would make the new databases' collections: a collection still in the main database is
	// then moved whole, its indexes with it.
	a.splitDatabases(ctx)
	if err = a.ensureIndexes(ctx); err != nil {
		a.Close()
		return nil, err
	}
	// Blocks first: the migrations below share the start-up time, and a slow one must not leave blocked devices let in.
	a.loadBlocks(ctx)
	a.claimRoot(ctx)
	a.syncCompanyUsernames(ctx)
	a.dropFirmPasswords(ctx)
	a.moveBankToDetails(ctx)
	a.moveLogos(ctx)
	a.rangeGroupsFromStock(ctx)
	a.productGroupsToRange(ctx)
	a.rangeGroupsNested(ctx)
	a.pinsV2(ctx)
	a.desktopPartsOnce(ctx)
	a.retireMultiWorks(ctx)
	a.ensureSelfEmployees(ctx)
	a.reconcileEmployeeWeights(ctx)
	a.startEventWorkers()
	for range 16 {
		go safely("audit writer", a.auditWorker)
	}
	for range 8 {
		go safely("live publisher", a.liveWorker)
	}
	go safely("activity log file", a.logWorker)
	go safely("search index", a.indexWorker)
	go safely("search sync", a.syncSearchIndex)
	go safely("search heal", a.healSearchIndex)
	a.live.setOnMsg(func(ch string) {
		if _, tid, ok := strings.Cut(ch, ":live:"); ok && tid != "" {
			a.lists.bump(tid)
			a.hotCompanies.forget(tid)
		}
	})
	go a.autoBackups()
	go a.autoClearRacks()
	go a.autoDeleteAccounts()
	go a.autoRemindAES()
	// autoMailReminders and autoDueReminders moved to the Rust stats service (stats/src/reminders.rs).
	go a.autoWorkDue()
	go a.autoCustomerDues()
	if a.cfg.AnnexMart {
		go a.autoExpireStories()
	}
	go safely("mcx prices", a.autoMCX)
	go safely("phone keys", a.fillPhoneKeys)
	return a, nil
}
func (a *App) Close() {
	a.shut.Do(func() {
		close(a.quit)
		done := make(chan struct{})
		go func() {
			a.jobs.Wait()
			close(done)
		}()
		select {
		case <-done:
		case <-time.After(5 * time.Second):
		}
		// Saves still waiting for the search copy mark their companies, which the next start rewrites.
	drain:
		for {
			select {
			case rows := <-a.indexQ:
				a.searchDirty(tidsOf(rows)...)
			default:
				break drain
			}
		}
	drainAudit:
		for {
			select {
			case batch := <-a.auditQ:
				a.writeAuditBatch(batch)
			default:
				break drainAudit
			}
		}
	drainLive:
		for {
			select {
			case msg := <-a.liveQ:
				a.publishChanged(msg)
			default:
				break drainLive
			}
		}
		select {
		case <-a.logDone:
		case <-time.After(3 * time.Second):
		}
		evDone := make(chan struct{})
		go func() {
			a.eventWG.Wait()
			close(evDone)
		}()
		select {
		case <-evDone:
		case <-time.After(5 * time.Second):
		}
	drainEvents:
		for {
			select {
			case e := <-a.eventQ:
				a.handleEvent(e)
			default:
				break drainEvents
			}
		}
		ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
		defer cancel()
		_ = a.scylla.Disconnect(ctx)
		a.live.close()
		_ = a.redis.Close()
		if a.memory != nil {
			a.memory.Close()
		}
	})
}

// logSlow leaves a line for requests that failed or took long, by their route so a link's token stays out of
// the log. The request ID ties it to what the person saw and to the activity log.
func logSlow(c *gin.Context) {
	start := time.Now()
	c.Next()
	route, took := asDesktop(c.FullPath()), time.Since(start)
	long := strings.HasPrefix(route, "/api/backups") || strings.HasPrefix(route, "/api/images") || route == "/api/posts" || route == "/api/posts/:id/media/:n" || strings.HasPrefix(route, "/api/scan/") || route == "/api/live" || route == "/api/public/links/:token/live" || route == "/api/desktop/events" || route == "/api/printing/input/stream" || route == "/api/printing/jobs" || route == "/api/desktop/jobs/:id/file" || strings.HasPrefix(route, "/api/public/downloads") || strings.HasPrefix(route, "/api/downloads") || strings.HasPrefix(route, "/api/root/downloads")
	if c.Writer.Status() >= 500 || (took > 2*time.Second && !long) {
		log.Printf("request %s %s %s: %d in %s", c.Writer.Header().Get("X-Request-ID"), c.Request.Method, route, c.Writer.Status(), took.Round(time.Millisecond))
	}
}

// static serves the built frontend (STATIC_DIR, frontend/dist) in production, so one HTTPS address
// serves the app and its API. Paths that are not files get index.html; the app's router takes them.
func (a *App) static(c *gin.Context) {
	p := c.Request.URL.Path
	if strings.HasPrefix(p, "/api/") || (c.Request.Method != "GET" && c.Request.Method != "HEAD") {
		fail(c, 404, "Not found")
		return
	}
	if a.cfg.StaticDir == "" {
		fail(c, 404, "Not found")
		return
	}
	// The app prints PDFs from blob: frames and draws QR codes and photos as data: images. 'wasm-unsafe-eval' lets the camera
	// scanner start its barcode and QR decoder (zxing-wasm, served from here) where the browser has none of its own.
	c.Header("Content-Security-Policy", "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; img-src 'self' data: blob:; media-src 'self' blob:; style-src 'self' 'unsafe-inline'; font-src 'self' data:; frame-src 'self' blob:; object-src 'self' blob:; base-uri 'none'; form-action 'self'; frame-ancestors 'none'")
	// Scanning uses the camera.
	c.Header("Permissions-Policy", "camera=(self), microphone=(), geolocation=(), payment=()")
	// A page another site opens in a window cannot reach back into the app through window.opener, and the other way round.
	c.Header("Cross-Origin-Opener-Policy", "same-origin")
	c.Header("Cache-Control", "no-cache")
	if a.onMaster(c) {
		c.Header("X-Robots-Tag", "noindex, nofollow")
	}
	clean := path.Clean("/" + p)
	// AnnexMart has no public pages since v1.20 (it lives inside the app): its old /m addresses go to the home page.
	if !a.onMaster(c) && (clean == "/m" || strings.HasPrefix(clean, "/m/")) {
		c.Redirect(http.StatusMovedPermanently, "/")
		return
	}
	// Only plain names inside the folder are files. On Windows path.Clean does not see "..\" or a drive,
	// so such a path would climb out to .env; ServeFile happens to refuse it, and this no longer relies on that.
	plain := !strings.ContainsAny(p, "\\:\x00") && !strings.Contains(clean, "/.") && (clean == "/" || filepath.IsLocal(filepath.FromSlash(clean[1:])))
	// The master console's address serves its own page (master.go), and the app's address never serves that page.
	page := "index.html"
	if a.onMaster(c) {
		page = "master.html"
	}
	if clean == "/master.html" && !a.onMaster(c) {
		plain = false
	}
	if a.staticCache != nil {
		target := clean
		if !plain || (a.onMaster(c) && clean == "/index.html") || clean == "/" {
			target = "/" + page
		}
		ent, ok := a.staticCache[target]
		if !ok && !strings.HasPrefix(target, "/assets/") {
			ent, ok = a.staticCache["/"+page]
		}
		if ok {
			if ent.immutable {
				c.Header("Cache-Control", "public, max-age=31536000, immutable")
			}
			c.Header("Content-Type", ent.contentType)
			c.Header("ETag", ent.etag)
			if match := c.GetHeader("If-None-Match"); match != "" && match == ent.etag {
				c.Status(http.StatusNotModified)
				return
			}
			if len(ent.gz) > 0 && strings.Contains(c.GetHeader("Accept-Encoding"), "gzip") && c.GetHeader("Range") == "" {
				c.Header("Content-Encoding", "gzip")
				c.Header("Vary", "Accept-Encoding")
				c.Header("Content-Length", strconv.Itoa(len(ent.gz)))
				c.Writer.WriteHeader(http.StatusOK)
				if c.Request.Method != http.MethodHead {
					_, _ = c.Writer.Write(ent.gz)
				}
				return
			}
			c.Header("Content-Length", strconv.Itoa(len(ent.raw)))
			c.Writer.WriteHeader(http.StatusOK)
			if c.Request.Method != http.MethodHead {
				_, _ = c.Writer.Write(ent.raw)
			}
			return
		}
	}
	file := filepath.Join(a.cfg.StaticDir, filepath.FromSlash(clean))
	if info, err := os.Stat(file); !plain || err != nil || info.IsDir() || (a.onMaster(c) && clean == "/index.html") {
		file = filepath.Join(a.cfg.StaticDir, page)
	} else if strings.HasPrefix(p, "/assets/") {
		c.Header("Cache-Control", "public, max-age=31536000, immutable") // Vite names these by content hash
	}
	http.ServeFile(c.Writer, c.Request, file)
}

type staticEntry struct {
	contentType string
	etag        string
	raw         []byte
	gz          []byte
	immutable   bool
}

func loadStaticCache(dir string) map[string]*staticEntry {
	if dir == "" {
		return nil
	}
	abs, err := filepath.Abs(dir)
	if err != nil {
		return nil
	}
	m := map[string]*staticEntry{}
	_ = filepath.WalkDir(abs, func(fpath string, d fs.DirEntry, err error) error {
		if err != nil || d.IsDir() {
			return nil
		}
		rel, err := filepath.Rel(abs, fpath)
		if err != nil {
			return nil
		}
		raw, err := os.ReadFile(fpath)
		if err != nil {
			return nil
		}
		webPath := "/" + filepath.ToSlash(rel)
		ext := strings.ToLower(path.Ext(webPath))
		var h uint64 = 14695981039346656037
		for _, b := range raw {
			h ^= uint64(b)
			h *= 1099511628211
		}
		ent := &staticEntry{
			contentType: staticContentType(ext),
			etag:        fmt.Sprintf(`"%d-%x"`, len(raw), h),
			raw:         raw,
			immutable:   strings.HasPrefix(webPath, "/assets/"),
		}
		switch ext {
		case ".html", ".js", ".mjs", ".css", ".svg", ".json", ".wasm", ".txt", ".xml", ".ttf":
			if len(raw) >= 512 {
				var buf bytes.Buffer
				if zw, zerr := gzip.NewWriterLevel(&buf, gzip.BestCompression); zerr == nil {
					_, _ = zw.Write(raw)
					_ = zw.Close()
					if buf.Len() < len(raw) {
						ent.gz = buf.Bytes()
					}
				}
			}
		}
		m[webPath] = ent
		return nil
	})
	if len(m) == 0 {
		return nil
	}
	return m
}

func staticContentType(ext string) string {
	switch ext {
	case ".html":
		return "text/html; charset=utf-8"
	case ".js", ".mjs":
		return "application/javascript; charset=utf-8"
	case ".css":
		return "text/css; charset=utf-8"
	case ".svg":
		return "image/svg+xml"
	case ".json":
		return "application/json; charset=utf-8"
	case ".wasm":
		return "application/wasm"
	case ".png":
		return "image/png"
	case ".jpg", ".jpeg":
		return "image/jpeg"
	case ".webp":
		return "image/webp"
	case ".ico":
		return "image/x-icon"
	case ".woff2":
		return "font/woff2"
	case ".ttf":
		return "font/ttf"
	case ".txt":
		return "text/plain; charset=utf-8"
	case ".xml":
		return "application/xml; charset=utf-8"
	default:
		return "application/octet-stream"
	}
}

// allowedOrigin admits changes from an APP_ORIGIN origin and from the page's own address: outside production
// any (a phone opening the Vite frontend on this PC's Wi-Fi IP, whichever IP that is today), in production a
// shop's own web address, <slug>.<DOMAIN>, which this app serves too. Vite's proxy and Caddy pass the browser's
// Host through, so a same-origin page has Origin host == Host; another site's page does not. Sessions and CSRF
// tokens are still required on top.
func (a *App) allowedOrigin(c *gin.Context) bool {
	origin := c.GetHeader("Origin")
	if origin == "" {
		return c.GetHeader("Sec-Fetch-Site") != "cross-site"
	}
	if slices.Contains(a.cfg.Origins, origin) {
		return true
	}
	u, err := url.Parse(origin)
	if err != nil || (u.Scheme != "http" && u.Scheme != "https") || u.Host == "" || u.Host != c.Request.Host {
		return false
	}
	return !a.cfg.Production || (u.Scheme == "https" && ((a.cfg.Domain != "" && bareHost(u.Host) == a.cfg.Domain) || bareHost(u.Host) == a.masterHost()))
}

// defaultLimit is how many rows every list API sends when the request names no limit. A page that shows a whole list
// asks for up to that list's most (its max) in limit, and follows next where the list has one (records).
const defaultLimit = 15

// listLimit reads a list's limit: defaultLimit unless the request asks for 1 to max.
func listLimit(c *gin.Context, max int64) (int64, bool) {
	raw := c.Query("limit")
	if raw == "" {
		return defaultLimit, true
	}
	n, err := strconv.ParseInt(raw, 10, 64)
	if err != nil || n < 1 || n > max {
		fail(c, 400, fmt.Sprintf("Limit must be 1–%d", max))
		return 0, false
	}
	return n, true
}

// part is one change of several that share a route; see byPart.
type part struct {
	key    string          // the JSON body's top-level key that picks it
	inner  bool            // the handler reads what the key holds, not the whole body
	handle gin.HandlerFunc // what answers it
}

// byPart answers one route for several changes to one thing, so the API keeps one address for it instead of one per
// change: the first part whose key the JSON body holds at its top level answers, else whole does (nil: refused).
// PATCH /company {"print": {...}} saves the print settings; POST /devices/main {} emails a code and {"code": ...}
// uses it. Bodies are small JSON (the 1 MB cap); uploads never pass here.
func byPart(whole gin.HandlerFunc, parts ...part) gin.HandlerFunc {
	return func(c *gin.Context) {
		raw, err := io.ReadAll(c.Request.Body)
		if err != nil {
			fail(c, 413, "The request is too large")
			return
		}
		var top map[string]json.RawMessage
		_ = json.Unmarshal(raw, &top) // a body that is not an object names no part
		handle := whole
		for _, p := range parts {
			if inner, found := top[p.key]; found {
				if handle = p.handle; p.inner {
					raw = inner
				}
				break
			}
		}
		if handle == nil {
			fail(c, 400, "Say what to change")
			return
		}
		c.Request.Body = io.NopCloser(bytes.NewReader(raw))
		handle(c)
	}
}

// ok is every successful response: a message for the person, plus the data when there is some.
func ok(c *gin.Context, status int, message string, data any) {
	body := gin.H{"message": message}
	if data != nil {
		body["data"] = data
	}
	c.JSON(status, body)
}

var gzipPool = sync.Pool{New: func() any { w, _ := gzip.NewWriterLevel(io.Discard, gzip.BestSpeed); return w }}

// The compressed reply is held and sent in one write with its length, instead of the 4 KB pieces net/http writes a
// streamed body in: a list of 800 bills (130 KB) took some 30 system calls and chunked framing, a third of the API's
// CPU under load. Past gzipHold it is sent on in pieces of that size, so a large file never sits whole in memory.
// A reply under gzipMin goes out as it is: most API replies are a few hundred bytes, which gzip makes no smaller and
// costs a compressor's start each time.
const gzipHold, gzipMin = 1 << 20, 1 << 10

var heldPool = sync.Pool{New: func() any { return new(bytes.Buffer) }}

type gzipWriter struct {
	gin.ResponseWriter
	small []byte // the reply while it is under gzipMin
	wrote bool   // the handler wrote a body
	gz    *gzip.Writer
	held  *bytes.Buffer
	sent  bool // part of the body went out already: the rest follows unsized
}

func (w *gzipWriter) Write(b []byte) (int, error) {
	w.wrote = true
	if w.gz == nil {
		if len(w.small)+len(b) < gzipMin {
			w.small = append(w.small, b...)
			return len(b), nil
		}
		w.held = heldPool.Get().(*bytes.Buffer)
		w.held.Reset()
		w.gz = gzipPool.Get().(*gzip.Writer)
		w.gz.Reset(heldSink{w})
		if len(w.small) > 0 {
			if _, err := w.gz.Write(w.small); err != nil {
				return 0, err
			}
			w.small = nil
		}
	}
	return w.gz.Write(b)
}

// heldSink takes what gzip makes, sending it on in pieces once it grows past gzipHold.
type heldSink struct{ w *gzipWriter }

func (s heldSink) Write(b []byte) (int, error) {
	n, _ := s.w.held.Write(b)
	if s.w.held.Len() >= gzipHold {
		s.w.sent = true
		if _, err := s.w.ResponseWriter.Write(s.w.held.Bytes()); err != nil {
			return n, err
		}
		s.w.held.Reset()
	}
	return n, nil
}

// finish sends what is held, sized when it is the whole body: as it is when small, else compressed.
func (w *gzipWriter) finish() {
	if w.gz == nil {
		w.Header().Del("Content-Encoding")
		w.Header().Set("Content-Length", strconv.Itoa(len(w.small)))
		_, _ = w.ResponseWriter.Write(w.small)
		return
	}
	_ = w.gz.Close()
	gzipPool.Put(w.gz)
	if !w.sent {
		w.Header().Set("Content-Length", strconv.Itoa(w.held.Len()))
	}
	if w.held.Len() > 0 {
		_, _ = w.ResponseWriter.Write(w.held.Bytes())
	}
	if w.held.Cap() <= 4*gzipHold {
		heldPool.Put(w.held)
	}
	w.held = nil
}
func (w *gzipWriter) WriteString(s string) (int, error) { return w.Write([]byte(s)) }

// WriteHeader drops the uncompressed length a static file sets.
func (w *gzipWriter) WriteHeader(code int) {
	w.Header().Del("Content-Length")
	w.ResponseWriter.WriteHeader(code)
}

var gwPool = sync.Pool{New: func() any { return new(gzipWriter) }}

// gzipJSON compresses API JSON, and the frontend's scripts, styles and pages, for browsers that accept
// gzip. Images, fonts, files and backups are already compressed or streamed, so they pass through untouched.
func (a *App) gzipJSON(c *gin.Context) {
	p := c.Request.URL.Path
	if a.staticCache != nil && !strings.HasPrefix(p, "/api/") && p != "/robots.txt" && p != "/sitemap.xml" {
		c.Next()
		return
	}
	text := strings.HasPrefix(p, "/api/") || slices.Contains([]string{"", ".js", ".css", ".html", ".svg", ".json", ".ttf"}, path.Ext(p))
	if !text || !strings.Contains(c.GetHeader("Accept-Encoding"), "gzip") || c.GetHeader("Range") != "" || strings.HasPrefix(p, "/api/images/") || strings.HasPrefix(p, "/api/backups/") || strings.HasPrefix(p, "/api/scan/") || p == "/api/live" || strings.HasSuffix(p, "/live") || strings.HasSuffix(p, "/events") || strings.HasSuffix(p, "/stream") || strings.HasSuffix(p, "/file") || strings.Contains(p, "/images/") || strings.Contains(p, "/media/") {
		c.Next()
		return
	}
	c.Header("Content-Encoding", "gzip")
	c.Header("Vary", "Accept-Encoding")
	w := gwPool.Get().(*gzipWriter)
	*w = gzipWriter{ResponseWriter: c.Writer, small: w.small[:0]}
	c.Writer = w
	// A handler that panics leaves its held reply unsent: the recovery's 500 goes out plain instead.
	defer func() {
		if r := recover(); r != nil {
			c.Writer = w.ResponseWriter
			w.Header().Del("Content-Encoding")
			w.Header().Del("Content-Length")
			w.ResponseWriter = nil
			w.gz = nil
			w.held = nil
			gwPool.Put(w)
			panic(r)
		}
	}()
	c.Next()
	if w.wrote {
		w.finish()
	} else if !w.Written() || w.Status() == 204 {
		w.Header().Del("Content-Encoding")
	}
	c.Writer = w.ResponseWriter
	w.ResponseWriter = nil
	w.gz = nil
	w.held = nil
	if cap(w.small) <= gzipMin {
		w.small = w.small[:0]
	} else {
		w.small = nil
	}
	gwPool.Put(w)
}
func fail(c *gin.Context, status int, message string) {
	c.AbortWithStatusJSON(status, gin.H{"error": message})
}
func dbError(c *gin.Context, err error) {
	if errors.Is(err, docdb.ErrNoDocuments) {
		fail(c, 404, "Record not found")
	} else if docdb.IsDuplicateKeyError(err) {
		fail(c, 409, takenMessage(err))
	} else {
		log.Printf("request %s database operation failed: %v", c.Writer.Header().Get("X-Request-ID"), err)
		fail(c, 500, "The operation could not be saved")
	}
}

// takenWords says what is already taken, by its stored field.
var takenWords = map[string]string{"uname": "This username is taken; choose another", "gstin": "This GSTIN already belongs to another company", "slug": "This company ID is taken; choose another", "email": "This email already belongs to another account", "login": "Another customer already has this user ID; choose another", "site": "Another shop already has this web address; choose another"}

// takenMessage names what is already taken, from the index a save collided with.
func takenMessage(err error) string {
	for field, words := range takenWords {
		if strings.Contains(err.Error(), field+"_1") {
			return words
		}
	}
	return "This code or QR code already exists"
}
func tenant(c *gin.Context) string { return c.MustGet("session").(Session).TenantID }
func actor(c *gin.Context) User    { return c.MustGet("user").(User) }
func (a *App) tx(ctx context.Context, fn func(context.Context) error) error {
	s, err := a.scylla.StartSession()
	if err != nil {
		return err
	}
	defer s.EndSession(ctx)
	// Activity-log entries reach the kept files (usage.go) and audit collection only once the transaction commits; a retry starts over.
	var batch []Audit
	_, err = s.WithTransaction(ctx, func(tx context.Context) (any, error) {
		batch = batch[:0]
		return nil, fn(context.WithValue(tx, auditBatch{}, &batch))
	})
	if err == nil {
		a.keepLogs(batch...)
		if len(batch) > 0 {
			a.auditGen.Add(1)
			cp := slices.Clone(batch)
			select {
			case a.auditQ <- cp:
			default:
				a.spawn("audit write", func() { a.writeAuditBatch(cp) })
			}
		}
	}
	return err
}

func (a *App) auditWorker() {
	for {
		select {
		case <-a.quit:
			return
		case batch := <-a.auditQ:
			a.writeAuditBatch(batch)
		}
	}
}

func (a *App) writeAuditBatch(batch []Audit) {
	if len(batch) == 0 {
		return
	}
	docs := make([]any, len(batch))
	for i, e := range batch {
		docs[i] = e
	}
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	if _, err := a.db.Collection("audit").InsertMany(ctx, docs, options.InsertMany().SetOrdered(false)); err != nil {
		log.Printf("audit write failed: %v", err)
	}
}

// lockTenant serializes concurrent write transactions for the same company in memory so they don't collide on ScyllaDB LWTs.
func (a *App) lockTenant(tid string) func() {
	var h uint32 = 2166136261
	for i := 0; i < len(tid); i++ {
		h ^= uint32(tid[i])
		h *= 16777619
	}
	mu := &a.tenantLocks[h%uint32(len(a.tenantLocks))]
	mu.Lock()
	return mu.Unlock
}

// lockRecord serializes concurrent updates/deletes on the same record ID to avoid CAS retry storms.
func (a *App) lockRecord(id string) func() {
	mu := &a.recordLocks[hotShardIdx(id)%len(a.recordLocks)]
	mu.Lock()
	return mu.Unlock
}
