package app

import (
	"compress/gzip"
	"context"
	"crypto/rand"
	"errors"
	"github.com/alicebob/miniredis/v2"
	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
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
	a := &App{cfg: cfg, mongo: m, db: m.Database(cfg.Database), redis: r, memory: memory, live: newLiveHub(r), index: newSearchIndex(cfg), indexQ: make(chan []Record, 256), streamN: map[string]int{}, quit: quit}
	a.mail = a.sendMail
	if err = a.ensureIndexes(ctx); err != nil {
		a.Close()
		return nil, err
	}
	a.claimRoot(ctx)
	go safely("search index", a.indexWorker)
	go safely("search sync", a.syncSearchIndex)
	go safely("search heal", a.healSearchIndex)
	go a.autoBackups()
	go a.autoClearRacks()
	go a.autoDeleteAccounts()
	go a.autoRemindAES()
	go a.autoMailReminders()
	if !callsLocked {
		go a.autoEndCalls()
	}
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
	route, took := c.FullPath(), time.Since(start)
	long := strings.HasPrefix(route, "/api/files") || strings.HasPrefix(route, "/api/backups") || strings.HasPrefix(route, "/api/root/dump/") || strings.HasPrefix(route, "/api/images") || strings.HasPrefix(route, "/api/scan/") || route == "/api/live" || route == "/api/public/links/:token/live" || route == "/api/public/calls/:id/events"
	if c.Writer.Status() >= 500 || (took > 2*time.Second && !long) {
		log.Printf("request %s %s %s: %d in %s", c.Writer.Header().Get("X-Request-ID"), c.Request.Method, route, c.Writer.Status(), took.Round(time.Millisecond))
	}
}
func (a *App) Router() *gin.Engine {
	gin.SetMode(gin.ReleaseMode)
	r := gin.New()
	// Uploads past this go to a temporary file: several at once must not fill the memory.
	r.MaxMultipartMemory = 8 << 20
	r.Use(gin.CustomRecovery(func(c *gin.Context, _ any) { fail(c, 500, "Something went wrong on the server. Please try again.") }))
	// Behind a reverse proxy (TRUSTED_PROXIES), sign-in rate limits use the browser's address it forwards.
	if len(a.cfg.TrustedProxies) > 0 {
		_ = r.SetTrustedProxies(a.cfg.TrustedProxies)
	} else {
		_ = r.SetTrustedProxies([]string{})
	}
	r.Use(func(c *gin.Context) {
		c.Header("X-Content-Type-Options", "nosniff")
		c.Header("X-Frame-Options", "DENY")
		c.Header("Referrer-Policy", "no-referrer")
		c.Header("Cache-Control", "no-store")
		c.Header("X-Request-ID", uuid.NewString())
		c.Header("Content-Security-Policy", "default-src 'none'; frame-ancestors 'none'")
		// Photos, files and replies load only into this site's own pages (a shop's <slug>.DOMAIN is the same site),
		// never as an <img> or script on another site's page.
		c.Header("Cross-Origin-Resource-Policy", "same-site")
		if a.cfg.SecureCookies {
			c.Header("Strict-Transport-Security", "max-age=31536000; includeSubDomains")
		}
		// Uploads, backups and their downloads move large bodies; everything else stays small and quick.
		limit, timeout := int64(1<<20), 12*time.Second
		if p := c.Request.URL.Path; strings.HasPrefix(p, "/api/files") || strings.HasPrefix(p, "/api/backups") || strings.HasPrefix(p, "/api/images") || strings.HasPrefix(p, "/api/root/dump/") {
			limit, timeout = maxVideoBytes+1<<20, time.Hour
			if strings.HasPrefix(p, "/api/backups") {
				limit, timeout = maxBackupUpload, 10*time.Minute
			} else if strings.HasPrefix(p, "/api/images") {
				limit, timeout = maxImageBytes+1<<20, 10*time.Minute
			}
			rc := http.NewResponseController(c.Writer)
			_ = rc.SetReadDeadline(time.Now().Add(timeout))
			_ = rc.SetWriteDeadline(time.Now().Add(timeout))
		} else if (strings.HasPrefix(p, "/api/scan/") && strings.HasSuffix(p, "/events")) || p == "/api/live" || (strings.HasPrefix(p, "/api/public/links/") && strings.HasSuffix(p, "/live")) || (strings.HasPrefix(p, "/api/public/calls/") && strings.HasSuffix(p, "/events")) {
			// Scan, live and call streams stay open while their page does (the browser reconnects if one drops).
			timeout = 12 * time.Hour
			rc := http.NewResponseController(c.Writer)
			_ = rc.SetReadDeadline(time.Time{})
			_ = rc.SetWriteDeadline(time.Time{})
		}
		c.Request.Body = http.MaxBytesReader(c.Writer, c.Request.Body, limit)
		if c.Request.Method != "GET" && c.Request.Method != "HEAD" && !a.allowedOrigin(c) {
			fail(c, 403, "Request origin is not allowed")
			return
		}
		ctx, cancel := context.WithTimeout(c.Request.Context(), timeout)
		defer cancel()
		c.Request = c.Request.WithContext(ctx)
		c.Next()
	}, logSlow, gzipJSON)
	r.GET("/api/health", func(c *gin.Context) {
		ctx, cancel := context.WithTimeout(c.Request.Context(), 2*time.Second)
		defer cancel()
		if a.mongo.Ping(ctx, nil) != nil || a.redis.Ping(ctx).Err() != nil {
			fail(c, 503, "Database services are unavailable")
			return
		}
		c.JSON(200, gin.H{"status": "ok", "message": "All services are running"})
	})
	pub := r.Group("/api/auth")
	pub.Use(a.rateLimit("auth", 15, time.Minute))
	pub.POST("/otp", a.sendOTP)
	pub.POST("/register", a.register)
	pub.POST("/login", a.login)
	pub.POST("/reset", a.resetPassword)
	pub.GET("/mpin", a.pinStatus)
	pub.POST("/mpin", a.pinLogin)
	pub.DELETE("/mpin", a.forgetPin)
	// Pages people outside the company open: links and customer care. Nothing here reads a team session.
	// Each page limits by address before it loads anything, so one visitor cannot use up a company's budget.
	// The general limit is wide: every product photo is a request, and a mobile network shares one address among many people.
	open := r.Group("/api/public")
	open.Use(a.rateLimit("public", 600, time.Minute))
	open.GET("/links/:token", a.publicLink, a.linkPage)
	open.GET("/links/:token/images/:id", a.publicLink, a.linkImage)
	open.GET("/links/:token/live", a.publicLink, a.shopLive)
	open.POST("/links/:token/sign-in", a.rateLimit("link-sign-in", 10, time.Minute), a.publicLink, a.linkSignIn)
	open.POST("/links/:token/sign-out", a.linkSignOut)
	open.GET("/links/:token/account", a.publicLink, a.linkAccount)
	open.POST("/links/:token/orders", a.rateLimit("link-order", 10, time.Minute), a.publicLink, a.placeWebOrder)
	// Calls: a customer rings from a shopping link or a live show invite; both sides of every call (team members
	// too) listen and signal here with their call's key (calls.go). Locked for now: each answers 423 (callsLocked).
	open.POST("/links/:token/calls", callRoute(a.rateLimit("call-new", 6, 10*time.Minute), a.publicLink, a.callShop)...)
	open.GET("/calls/:id", callRoute(a.invitePage)...)
	open.GET("/calls/:id/images/:img", callRoute(a.inviteImage)...)
	open.POST("/calls/:id/ring", callRoute(a.rateLimit("call-new", 6, 10*time.Minute), a.ringInvite)...)
	open.GET("/calls/:id/events", callRoute(a.callEvents)...)
	open.POST("/calls/:id/signal", callRoute(a.callSignal)...)
	open.POST("/calls/:id/end", callRoute(a.callEnd)...)
	open.GET("/orders/:track", a.trackWebOrder)
	open.GET("/shop-host", a.shopHost)
	open.POST("/care", a.rateLimit("care-new", 5, time.Minute), a.openTicket)
	open.POST("/care/check", a.rateLimit("care-check", 30, time.Minute), a.checkLink)
	open.GET("/care/:track", a.showTicket)
	open.POST("/care/:track", a.rateLimit("care-reply", 10, time.Minute), a.answerTicket)
	api := r.Group("/api")
	api.Use(a.authenticate, a.rateLimit("api", 240, time.Minute), a.watchStock, a.announce)
	api.GET("/auth/me", a.me)
	api.POST("/auth/logout", a.logout)
	api.GET("/live", a.liveEvents)
	api.PATCH("/account", a.updateAccount)
	api.GET("/firms", a.listFirms)
	api.POST("/firms", a.rateLimit("firms", 10, time.Hour), a.createFirm)
	api.POST("/firms/:id/switch", a.switchFirm)
	api.POST("/account/password", a.rateLimit("password", 10, time.Minute), a.changePassword)
	api.POST("/account/delete/code", a.rateLimit("password", 10, time.Minute), a.deleteCode)
	api.POST("/account/delete", a.rateLimit("password", 10, time.Minute), a.deleteAccount)
	api.GET("/devices", a.listDevices)
	api.DELETE("/devices/:id", a.removeDevice)
	api.POST("/devices/main/code", a.mainDeviceCode)
	api.POST("/devices/main", a.rateLimit("main-device", 10, time.Minute), a.setMainDevice)
	api.POST("/devices/mpin", a.rateLimit("password", 10, time.Minute), a.setPin)
	api.DELETE("/devices/pins/:id", a.removePin)
	api.PATCH("/company", a.updateCompany)
	api.PATCH("/company/print", a.updatePrint)
	api.PATCH("/company/settings", a.updateSettings)
	api.PUT("/company/work-templates", a.saveWorkTemplates)
	api.PUT("/company/process-types", a.saveProcessTypes)
	api.GET("/records/:kind", a.listRecords)
	api.POST("/records/:kind", a.createRecord)
	api.PATCH("/records/:kind", a.bulkUpdate)
	api.PATCH("/records/:kind/:id", a.updateRecord)
	api.DELETE("/records/:kind/:id", a.archiveRecord)
	api.POST("/records/:kind/:id/issue", a.issueInvoice)
	api.POST("/records/:kind/:id/convert", a.convertToInvoice)
	api.POST("/records/:kind/:id/stock", a.adjustStock)
	api.POST("/records/:kind/:id/shift", a.shiftRack)
	api.PUT("/records/:kind/:id/marginers", a.saveMarginers)
	api.POST("/records/:kind/:id/processes", a.addProcess)
	api.PATCH("/records/:kind/:id/processes/:pid", a.updateProcess)
	api.DELETE("/records/:kind/:id/processes/:pid", a.deleteProcess)
	api.POST("/records/:kind/:id/settle", a.settleParty)
	api.POST("/records/:kind/:id/pay", a.payRetail)
	api.DELETE("/records/:kind/:id/pay/:pid", a.unpayRetail)
	api.GET("/settlements", a.listSettlements)
	api.GET("/settlements/:id", a.getSettlement)
	api.DELETE("/settlements/:id", a.undoSettlement)
	api.GET("/calls", callRoute(a.listCalls)...)
	api.POST("/calls", callRoute(a.rateLimit("calls", 30, 10*time.Minute), a.startCall)...)
	api.POST("/calls/invites", callRoute(a.rateLimit("calls", 30, 10*time.Minute), a.createInvite)...)
	api.DELETE("/calls/invites/:id", callRoute(a.endInvite)...)
	api.POST("/calls/:id/answer", callRoute(a.answerCall)...)
	api.POST("/calls/:id/decline", callRoute(a.declineCall)...)
	api.GET("/scan/:channel/events", a.scanEvents)
	api.POST("/scan/:channel", a.sendScan)
	api.POST("/records/:kind/:id/comments", a.addComment)
	api.GET("/search", a.searchRecords)
	// AnnexPrime AI (ai.go): worked out here from the company's bills; reorders become purchase orders.
	api.GET("/ai", a.rateLimit("ai", 30, time.Minute), a.aiInsights)
	api.GET("/ai/reorder", a.rateLimit("ai", 30, time.Minute), a.aiReorder)
	api.POST("/ai/reorder", a.rateLimit("ai-send", 20, 10*time.Minute), a.aiSendReorder)
	api.GET("/products/search", func(c *gin.Context) { c.Request.URL.RawQuery += "&kind=products"; a.searchRecords(c) })
	api.POST("/images", a.uploadImage)
	api.GET("/images/:id", a.getImage)
	api.GET("/files", a.listFiles)
	api.POST("/files", a.uploadFile)
	api.GET("/files/:id", a.getFile)
	api.PATCH("/files/:id", a.moveFile)
	api.DELETE("/files/:id", a.deleteFile)
	api.GET("/reminders", a.listReminders)
	api.POST("/reminders", a.saveReminder)
	api.PATCH("/reminders/:id", a.saveReminder)
	api.DELETE("/reminders/:id", a.deleteReminder)
	api.POST("/reminders/:id/paid", a.payReminder)
	api.POST("/reminders/:id/undo", a.payReminder)
	api.POST("/reminders/:id/email", a.emailReminder)
	api.POST("/folders", a.saveFolder)
	api.PATCH("/folders/:id", a.saveFolder)
	api.DELETE("/folders/:id", a.deleteFolder)
	api.GET("/backups", a.listBackups)
	api.POST("/backups", a.createBackup)
	api.POST("/backups/upload", a.uploadBackup)
	api.GET("/backups/:id", a.downloadBackup)
	api.POST("/backups/:id/restore", a.restoreBackup)
	api.DELETE("/backups/:id", a.deleteBackup)
	api.POST("/root/dump/code", a.rateLimit("password", 10, time.Minute), a.dumpCode)
	api.POST("/root/dump", a.rateLimit("password", 10, time.Minute), a.dumpTicket)
	api.GET("/root/dump/:token", a.dumpDatabase)
	api.GET("/team", a.listTeam)
	api.POST("/team", a.createUser)
	api.PATCH("/team/:id", a.updateUser)
	api.GET("/audit", a.listAudit)
	api.GET("/audit/:id", a.getAudit)
	api.GET("/aes", a.listAES)
	// Find hands over a business's contact details, so scraping them stays slow: a person adds a few at a time.
	api.GET("/aes/find", a.rateLimit("aes-find", 60, time.Hour), a.findAES)
	api.GET("/aes/matches", a.listMatches)
	api.POST("/aes/added/:id", a.markAdded)
	api.POST("/aes/matches", a.decideMatch)
	api.GET("/notices", a.listNotices)
	api.POST("/notices/read", a.readNotices)
	api.GET("/links", a.listLinks)
	api.POST("/links", a.createLink)
	api.PATCH("/links/:id", a.updateLink)
	api.POST("/links/:id/state", a.setLinkState)
	api.DELETE("/links/:id", a.deleteLink)
	api.GET("/web-orders", a.listWebOrders)
	api.POST("/web-orders/:id/accept", a.acceptWebOrder)
	api.POST("/web-orders/:id/reject", a.rejectWebOrder)
	api.GET("/care", a.listTickets)
	api.GET("/care/safety", a.safetyReport)
	api.PATCH("/care/:id", a.setTicketStatus)
	api.POST("/care/:id/reply", a.replyTicket)
	if a.cfg.StaticDir != "" {
		r.NoRoute(a.static)
	}
	return r
}

// static serves the built frontend (STATIC_DIR, frontend/dist) in production, so one HTTPS address
// serves the app and its API. Paths that are not files get index.html; the app's router takes them.
func (a *App) static(c *gin.Context) {
	p := c.Request.URL.Path
	if strings.HasPrefix(p, "/api/") || (c.Request.Method != "GET" && c.Request.Method != "HEAD") {
		fail(c, 404, "Not found")
		return
	}
	// The app prints PDFs from blob: frames and draws QR codes and photos as data: images.
	c.Header("Content-Security-Policy", "default-src 'self'; img-src 'self' data: blob:; style-src 'self' 'unsafe-inline'; font-src 'self' data:; frame-src 'self' blob:; object-src 'self' blob:; base-uri 'none'; form-action 'self'; frame-ancestors 'none'")
	// Calls use the camera and microphone (calls.go); scanning uses the camera.
	c.Header("Permissions-Policy", "camera=(self), microphone=(self), geolocation=(), payment=()")
	// A page another site opens in a window cannot reach back into the app through window.opener, and the other way round.
	c.Header("Cross-Origin-Opener-Policy", "same-origin")
	c.Header("Cache-Control", "no-cache")
	clean := path.Clean("/" + p)
	file := filepath.Join(a.cfg.StaticDir, filepath.FromSlash(clean))
	// Only plain names inside the folder are files. On Windows path.Clean does not see "..\" or a drive,
	// so such a path would climb out to .env; ServeFile happens to refuse it, and this no longer relies on that.
	plain := !strings.ContainsAny(p, "\\:\x00") && !strings.Contains(clean, "/.") && (clean == "/" || filepath.IsLocal(filepath.FromSlash(clean[1:])))
	if info, err := os.Stat(file); !plain || err != nil || info.IsDir() {
		file = filepath.Join(a.cfg.StaticDir, "index.html")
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
	if slices.Contains(a.cfg.Origins, origin) {
		return true
	}
	u, err := url.Parse(origin)
	if err != nil || (u.Scheme != "http" && u.Scheme != "https") || u.Host == "" || u.Host != c.Request.Host {
		return false
	}
	return !a.cfg.Production || (u.Scheme == "https" && a.hostSlug(u.Host) != "")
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
	if !text || !strings.Contains(c.GetHeader("Accept-Encoding"), "gzip") || c.GetHeader("Range") != "" || strings.HasPrefix(p, "/api/images/") || strings.HasPrefix(p, "/api/files/") || strings.HasPrefix(p, "/api/backups/") || strings.HasPrefix(p, "/api/root/dump/") || strings.HasPrefix(p, "/api/scan/") || p == "/api/live" || strings.HasSuffix(p, "/live") || strings.HasSuffix(p, "/events") || strings.Contains(p, "/images/") {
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
	_, err = s.WithTransaction(ctx, func(tx context.Context) (any, error) { return nil, fn(tx) })
	return err
}
