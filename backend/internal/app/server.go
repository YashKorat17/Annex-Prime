package app

import (
	"compress/gzip"
	"context"
	"errors"
	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"github.com/redis/go-redis/v9"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
	"io"
	"log"
	"net/http"
	"net/url"
	"os"
	"path"
	"path/filepath"
	"slices"
	"strings"
	"sync"
	"time"
)

type App struct {
	cfg   Config
	mongo *mongo.Client
	db    *mongo.Database
	redis *redis.Client
	index *searchIndex
	// mail sends one plain-text email; tests replace it to read verification codes.
	mail func(to, subject, body string) error
}

func New(ctx context.Context, cfg Config) (*App, error) {
	m, err := mongo.Connect(options.Client().ApplyURI(cfg.MongoURI).SetBSONOptions(&options.BSONOptions{DefaultDocumentM: true, NilSliceAsEmpty: true}).SetServerSelectionTimeout(8 * time.Second))
	if err != nil {
		return nil, err
	}
	if err = m.Ping(ctx, nil); err != nil {
		_ = m.Disconnect(context.Background())
		return nil, err
	}
	r := redis.NewClient(&redis.Options{Addr: cfg.RedisAddr, Password: cfg.RedisPassword, DialTimeout: 5 * time.Second})
	if err = r.Ping(ctx).Err(); err != nil {
		_ = m.Disconnect(context.Background())
		_ = r.Close()
		return nil, err
	}
	a := &App{cfg: cfg, mongo: m, db: m.Database(cfg.Database), redis: r, index: newSearchIndex(cfg)}
	a.mail = a.sendMail
	if err = a.migrate(ctx); err != nil {
		a.Close()
		return nil, err
	}
	// key builds an index on the company and the given fields (1 ascending, -1 descending).
	key := func(fields ...any) bson.D {
		d := bson.D{{Key: "tid", Value: 1}}
		for i := 0; i < len(fields); i += 2 {
			d = append(d, bson.E{Key: fields[i].(string), Value: fields[i+1]})
		}
		return d
	}
	// once allows a value on one document across all companies; blanks do not count.
	once := func(field string) mongo.IndexModel {
		return mongo.IndexModel{Keys: bson.D{{Key: field, Value: 1}}, Options: options.Index().SetUnique(true).SetPartialFilterExpression(bson.M{field: bson.M{"$gt": ""}})}
	}
	indexes := map[string][]mongo.IndexModel{
		"companies": {{Keys: bson.D{{Key: "slug", Value: 1}}, Options: options.Index().SetUnique(true)}, once("email"), once("gstin")},
		"users":     {{Keys: key("email", 1), Options: options.Index().SetUnique(true)}, once("email"), once("uname")},
		"files":     {{Keys: key("c_at", -1)}},
		"images":    {{Keys: key("use", 1, "c_at", -1)}},
		"backups":   {{Keys: key("c_at", -1)}, {Keys: key("auto", 1, "c_at", -1)}},
		// Lists and search read one company's kind newest first; product and rack QR codes are unique
		// within their kind, so a scan opens one record. The rest find what uses a customer, product or
		// payment before it changes or is deleted.
		"records": {
			{Keys: key("kind", 1, "code", 1), Options: options.Index().SetUnique(true)},
			{Keys: key("kind", 1, "c_at", -1)},
			{Keys: key("kind", 1, "qr", 1), Options: options.Index().SetUnique(true).SetPartialFilterExpression(bson.M{"is_delete": false, "qr": bson.M{"$gt": ""}})},
			{Keys: key("cus_id", 1, "kind", 1)},
			{Keys: key("lines.pro_id", 1)},
			{Keys: key("r_items.pro_id", 1)},
			{Keys: key("pay_id", 1)},
		},
		"audit": {{Keys: key("at", -1)}, {Keys: key("rec_id", 1, "at", -1)}, {Keys: key("entity", 1, "at", -1)}},
	}
	for name, models := range indexes {
		if _, err = a.db.Collection(name).Indexes().CreateMany(ctx, models); err != nil {
			a.Close()
			return nil, err
		}
	}
	go a.syncSearchIndex()
	go a.autoBackups()
	go a.autoClearRacks()
	return a, nil
}
func (a *App) Close() {
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	_ = a.mongo.Disconnect(ctx)
	_ = a.redis.Close()
}
func (a *App) Router() *gin.Engine {
	gin.SetMode(gin.ReleaseMode)
	r := gin.New()
	r.Use(gin.Recovery())
	// Behind a reverse proxy (TRUSTED_PROXIES), sign-in rate limits use the browser's address it forwards.
	_ = r.SetTrustedProxies(a.cfg.TrustedProxies)
	r.Use(func(c *gin.Context) {
		c.Header("X-Content-Type-Options", "nosniff")
		c.Header("X-Frame-Options", "DENY")
		c.Header("Referrer-Policy", "no-referrer")
		c.Header("Cache-Control", "no-store")
		c.Header("X-Request-ID", uuid.NewString())
		c.Header("Content-Security-Policy", "default-src 'none'; frame-ancestors 'none'")
		if a.cfg.SecureCookies {
			c.Header("Strict-Transport-Security", "max-age=31536000; includeSubDomains")
		}
		// Uploads, backups and their downloads move large bodies; everything else stays small and quick.
		limit, timeout := int64(1<<20), 12*time.Second
		if p := c.Request.URL.Path; strings.HasPrefix(p, "/api/files") || strings.HasPrefix(p, "/api/backups") || strings.HasPrefix(p, "/api/images") {
			limit, timeout = maxVideoBytes+1<<20, time.Hour
			if strings.HasPrefix(p, "/api/backups") {
				limit, timeout = maxBackupUpload, 10*time.Minute
			} else if strings.HasPrefix(p, "/api/images") {
				limit, timeout = maxImageBytes+1<<20, 10*time.Minute
			}
			rc := http.NewResponseController(c.Writer)
			_ = rc.SetReadDeadline(time.Now().Add(timeout))
			_ = rc.SetWriteDeadline(time.Now().Add(timeout))
		} else if strings.HasPrefix(p, "/api/scan/") && strings.HasSuffix(p, "/events") {
			// A scan stream stays open while its page does (the browser reconnects if it drops).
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
	}, gzipJSON)
	r.GET("/api/health", func(c *gin.Context) {
		if a.mongo.Ping(c.Request.Context(), nil) != nil || a.redis.Ping(c.Request.Context()).Err() != nil {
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
	api := r.Group("/api")
	api.Use(a.authenticate, a.rateLimit("api", 240, time.Minute), a.watchStock)
	api.GET("/auth/me", a.me)
	api.POST("/auth/logout", a.logout)
	api.PATCH("/account", a.updateAccount)
	api.PATCH("/company", a.updateCompany)
	api.PATCH("/company/print", a.updatePrint)
	api.PATCH("/company/settings", a.updateSettings)
	api.GET("/records/:kind", a.listRecords)
	api.POST("/records/:kind", a.createRecord)
	api.PATCH("/records/:kind", a.bulkUpdate)
	api.PATCH("/records/:kind/:id", a.updateRecord)
	api.DELETE("/records/:kind/:id", a.archiveRecord)
	api.POST("/records/:kind/:id/issue", a.issueInvoice)
	api.POST("/records/:kind/:id/convert", a.convertToInvoice)
	api.POST("/records/:kind/:id/stock", a.adjustStock)
	api.POST("/records/:kind/:id/shift", a.shiftRack)
	api.GET("/scan/:channel/events", a.scanEvents)
	api.POST("/scan/:channel", a.sendScan)
	api.POST("/records/:kind/:id/comments", a.addComment)
	api.GET("/search", a.searchRecords)
	api.GET("/products/search", func(c *gin.Context) { c.Request.URL.RawQuery += "&kind=products"; a.searchRecords(c) })
	api.POST("/images", a.uploadImage)
	api.GET("/images/:id", a.getImage)
	api.GET("/files", a.listFiles)
	api.POST("/files", a.uploadFile)
	api.GET("/files/:id", a.getFile)
	api.DELETE("/files/:id", a.deleteFile)
	api.GET("/backups", a.listBackups)
	api.POST("/backups", a.createBackup)
	api.POST("/backups/upload", a.uploadBackup)
	api.GET("/backups/:id", a.downloadBackup)
	api.POST("/backups/:id/restore", a.restoreBackup)
	api.DELETE("/backups/:id", a.deleteBackup)
	api.GET("/team", a.listTeam)
	api.POST("/team", a.createUser)
	api.PATCH("/team/:id", a.updateUser)
	api.GET("/audit", a.listAudit)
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
	c.Header("Cache-Control", "no-cache")
	file := filepath.Join(a.cfg.StaticDir, filepath.FromSlash(path.Clean("/"+p)))
	if info, err := os.Stat(file); err != nil || info.IsDir() {
		file = filepath.Join(a.cfg.StaticDir, "index.html")
	} else if strings.HasPrefix(p, "/assets/") {
		c.Header("Cache-Control", "public, max-age=31536000, immutable") // Vite names these by content hash
	}
	http.ServeFile(c.Writer, c.Request, file)
}

// allowedOrigin admits changes from an APP_ORIGIN origin and, outside production, from the page's own
// address: a phone opening the Vite frontend on this PC's Wi-Fi IP, whichever IP that is today.
// Vite's proxy passes the browser's Host through, so a same-origin page has Origin host == Host;
// another site's page does not. Sessions and CSRF tokens are still required on top.
func (a *App) allowedOrigin(c *gin.Context) bool {
	origin := c.GetHeader("Origin")
	if slices.Contains(a.cfg.Origins, origin) {
		return true
	}
	u, err := url.Parse(origin)
	return err == nil && !a.cfg.Production && (u.Scheme == "http" || u.Scheme == "https") && u.Host != "" && u.Host == c.Request.Host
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
	if !text || !strings.Contains(c.GetHeader("Accept-Encoding"), "gzip") || c.GetHeader("Range") != "" || strings.HasPrefix(p, "/api/images/") || strings.HasPrefix(p, "/api/files/") || strings.HasPrefix(p, "/api/backups/") || strings.HasPrefix(p, "/api/scan/") {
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

// takenMessage names what is already taken, from the index a save collided with.
func takenMessage(err error) string {
	for _, t := range [][2]string{{"uname_1", "This username is taken; choose another"}, {"gstin_1", "This GSTIN already belongs to another company"}, {"slug_1", "This company ID is taken; choose another"}, {"email_1", "This email already belongs to another account"}} {
		if strings.Contains(err.Error(), t[0]) {
			return t[1]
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
