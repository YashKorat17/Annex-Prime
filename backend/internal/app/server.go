package app

import (
	"bytes"
	"compress/gzip"
	"context"
	"crypto/rand"
	"encoding/json"
	"errors"
	"fmt"
	"github.com/alicebob/miniredis/v2"
	"github.com/gin-gonic/gin"
	"github.com/redis/go-redis/v9"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
	"io"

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
	"time"
)

type App struct {
	cfg      Config
	mongo    *mongo.Client
	db       *mongo.Database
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
	// kafka carries events (kafka.go); nil when USE_KAFKA is off, and the API handles them itself.
	kafka *kafkaBus
	// shops are the shops' own SQLite databases open now (shopdb.go).
	shops shopStore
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

func New(ctx context.Context, cfg Config) (*App, error) {
	// Idle connections close after a while instead of being held for good; AppName tells this API's connections
	// apart in MongoDB's own logs and currentOp.
	m, err := mongo.Connect(options.Client().ApplyURI(cfg.MongoURI).SetBSONOptions(&options.BSONOptions{DefaultDocumentM: true, NilSliceAsEmpty: true}).SetServerSelectionTimeout(8 * time.Second).SetConnectTimeout(5 * time.Second).SetMinPoolSize(4).SetMaxConnIdleTime(5 * time.Minute).SetAppName("annexprime"))
	if err != nil {
		return nil, err
	}
	if err = m.Ping(ctx, nil); err != nil {
		_ = m.Disconnect(context.Background())
		return nil, err
	}
	// Every Redis call is one small read or write on this machine or the private network, so a slow one means
	// Redis is in trouble: the request hears so in seconds instead of piling up behind it. A request's own
	// deadline counts too. Pub/sub waits for messages without a read timeout of its own (see liveHub).
	opts := &redis.Options{Addr: cfg.RedisAddr, Password: cfg.RedisPassword, DialTimeout: 5 * time.Second, ReadTimeout: 3 * time.Second, WriteTimeout: 3 * time.Second,
		ContextTimeoutEnabled: true, PoolTimeout: 4 * time.Second, MinIdleConns: 2, ConnMaxIdleTime: 5 * time.Minute}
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
	a := &App{cfg: cfg, mongo: m, db: m.Database(cfg.Database), redis: r, memory: memory, live: newLiveHub(r), index: newSearchIndex(cfg), indexQ: make(chan []Record, 256), streamN: map[string]int{}, quit: quit, started: time.Now()}
	a.mail = a.sendMail
	if a.pinSecret, a.pinSecretID, err = loadPinSecret(cfg); err != nil {
		a.Close()
		return nil, err
	}
	if err = a.ensureIndexes(ctx); err != nil {
		a.Close()
		return nil, err
	}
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
	a.linkOrdersOnce(ctx)
	a.loadBlocks(ctx)
	if err = a.startKafka(); err != nil {
		a.Close()
		return nil, err
	}
	go safely("search index", a.indexWorker)
	go safely("search sync", a.syncSearchIndex)
	go safely("search heal", a.healSearchIndex)
	go a.autoBackups()
	go a.autoClearRacks()
	go a.autoDeleteAccounts()
	go a.autoRemindAES()
	go a.autoMailReminders()
	go a.autoWorkDue()
	go a.autoCustomerDues()
	go a.autoExpireStories()
	go safely("shop databases", a.shopLoop)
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
		a.closeKafka()
		ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
		defer cancel()
		_ = a.mongo.Disconnect(ctx)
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
// A shop's own address, <slug>.<DOMAIN>, serves the site its link shows (sites.go), not the app.
func (a *App) static(c *gin.Context) {
	p := c.Request.URL.Path
	if strings.HasPrefix(p, "/api/") || (c.Request.Method != "GET" && c.Request.Method != "HEAD") {
		fail(c, 404, "Not found")
		return
	}
	if slug := a.hostSlug(c.Request.Host); slug != "" {
		a.serveSite(c, slug, p)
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
	file := filepath.Join(a.cfg.StaticDir, filepath.FromSlash(clean))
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
	if info, err := os.Stat(file); !plain || err != nil || info.IsDir() || (a.onMaster(c) && clean == "/index.html") {
		file = filepath.Join(a.cfg.StaticDir, page)
	} else if strings.HasPrefix(p, "/assets/") {
		c.Header("Cache-Control", "public, max-age=31536000, immutable") // Vite names these by content hash
	}
	http.ServeFile(c.Writer, c.Request, file)
}

// allowedOrigin admits changes from an APP_ORIGIN origin and from the page's own address: outside production
// any (a phone opening the Vite frontend on this PC's Wi-Fi IP, whichever IP that is today), in production a
// shop's own web address, <slug>.<DOMAIN>, which this app serves too. Vite's proxy and Caddy pass the browser's
// Host through, so a same-origin page has Origin host == Host; another site's page does not. Sessions and CSRF
// tokens are still required on top.
func (a *App) allowedOrigin(c *gin.Context) bool {
	origin := c.GetHeader("Origin")
	if origin == "" {
		return true
	}
	if slices.Contains(a.cfg.Origins, origin) {
		return true
	}
	u, err := url.Parse(origin)
	if err != nil || (u.Scheme != "http" && u.Scheme != "https") || u.Host == "" || u.Host != c.Request.Host {
		return false
	}
	return !a.cfg.Production || (u.Scheme == "https" && (a.hostSlug(u.Host) != "" || bareHost(u.Host) == a.masterHost()))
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

type gzipWriter struct {
	gin.ResponseWriter
	gz *gzip.Writer
}

func (w *gzipWriter) Write(b []byte) (int, error) {
	if w.gz == nil {
		w.gz = gzipPool.Get().(*gzip.Writer)
		w.gz.Reset(w.ResponseWriter)
	}
	return w.gz.Write(b)
}
func (w *gzipWriter) WriteString(s string) (int, error) { return w.Write([]byte(s)) }

// WriteHeader drops the uncompressed length a static file sets.
func (w *gzipWriter) WriteHeader(code int) {
	w.Header().Del("Content-Length")
	w.ResponseWriter.WriteHeader(code)
}

// gzipJSON compresses API JSON, and the frontend's scripts, styles and pages, for browsers that accept
// gzip. Images, fonts, files and backups are already compressed or streamed, so they pass through untouched.
func gzipJSON(c *gin.Context) {
	p := c.Request.URL.Path
	text := strings.HasPrefix(p, "/api/") || slices.Contains([]string{"", ".js", ".css", ".html", ".svg", ".json", ".ttf"}, path.Ext(p))
	if !text || !strings.Contains(c.GetHeader("Accept-Encoding"), "gzip") || c.GetHeader("Range") != "" || strings.HasPrefix(p, "/api/images/") || strings.HasPrefix(p, "/api/backups/") || strings.HasPrefix(p, "/api/scan/") || p == "/api/live" || strings.HasSuffix(p, "/live") || strings.HasSuffix(p, "/events") || strings.HasSuffix(p, "/stream") || strings.HasSuffix(p, "/file") || strings.Contains(p, "/images/") || strings.Contains(p, "/media/") {
		c.Next()
		return
	}
	c.Header("Content-Encoding", "gzip")
	c.Header("Vary", "Accept-Encoding")
	w := &gzipWriter{ResponseWriter: c.Writer}
	c.Writer = w
	c.Next()
	if w.gz != nil {
		_ = w.gz.Close()
		gzipPool.Put(w.gz)
	} else if !w.Written() || w.Status() == 204 {
		w.Header().Del("Content-Encoding")
	}
}
func fail(c *gin.Context, status int, message string) {
	c.AbortWithStatusJSON(status, gin.H{"error": message})
}
func dbError(c *gin.Context, err error) {
	if errors.Is(err, mongo.ErrNoDocuments) {
		fail(c, 404, "Record not found")
	} else if mongo.IsDuplicateKeyError(err) {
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
	s, err := a.mongo.StartSession()
	if err != nil {
		return err
	}
	defer s.EndSession(ctx)
	// Activity-log entries reach the kept files (usage.go) only once the transaction commits; a retry starts over.
	var batch []Audit
	_, err = s.WithTransaction(ctx, func(tx context.Context) (any, error) {
		batch = batch[:0]
		return nil, fn(context.WithValue(tx, auditBatch{}, &batch))
	})
	if err == nil {
		a.keepLogs(batch...)
	}
	return err
}
