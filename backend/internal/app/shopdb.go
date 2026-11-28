package app

import (
	"cmp"
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"log"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
	_ "modernc.org/sqlite" // pure Go, so the API still builds with CGO_ENABLED=0
)

// Each shop's site (a shopping link at its own address) keeps its own SQLite database, UPLOAD_DIR/shopdata/<link ID>.db,
// holding the site's own operational data:
//   - customers: the shop accounts buyers make on the site
//   - orders: web orders placed on this site/link
//   - customer_care: customer care & safety reports for this site/link
//   - safety_events: sign-in blocks, fraud/privacy alerts, and safety audit trail
//   - site_meta: SEO metadata & description snapshot

const (
	shopIdleClose = 10 * time.Minute
	shopMaxOpen   = 200
	shopSchemaV1  = `
CREATE TABLE IF NOT EXISTS customers(
	id TEXT PRIMARY KEY,
	name TEXT NOT NULL,
	phone TEXT NOT NULL,
	phone_key TEXT NOT NULL UNIQUE,
	email TEXT UNIQUE,
	pass_hash TEXT NOT NULL,
	buyer TEXT NOT NULL DEFAULT '{}',
	customer_id TEXT NOT NULL DEFAULT '',
	created_at INTEGER NOT NULL,
	last_at INTEGER NOT NULL DEFAULT 0
);`
	shopSchemaV2 = `
CREATE TABLE IF NOT EXISTS orders(
	id TEXT PRIMARY KEY,
	code TEXT NOT NULL,
	track TEXT NOT NULL UNIQUE,
	status TEXT NOT NULL,
	kind TEXT NOT NULL DEFAULT '',
	metal TEXT NOT NULL DEFAULT '',
	total_paise INTEGER NOT NULL DEFAULT 0,
	pay_state TEXT NOT NULL DEFAULT '',
	pay_gateway TEXT NOT NULL DEFAULT '',
	buyer TEXT NOT NULL DEFAULT '{}',
	lines TEXT NOT NULL DEFAULT '[]',
	note TEXT NOT NULL DEFAULT '',
	customer_id TEXT NOT NULL DEFAULT '',
	shopper_id TEXT NOT NULL DEFAULT '',
	order_id TEXT NOT NULL DEFAULT '',
	reason TEXT NOT NULL DEFAULT '',
	created_at INTEGER NOT NULL,
	updated_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_orders_created ON orders(created_at DESC);
CREATE TABLE IF NOT EXISTS customer_care(
	id TEXT PRIMARY KEY,
	code TEXT NOT NULL,
	track TEXT NOT NULL UNIQUE,
	topic TEXT NOT NULL,
	status TEXT NOT NULL,
	name TEXT NOT NULL,
	phone TEXT NOT NULL DEFAULT '',
	email TEXT NOT NULL DEFAULT '',
	messages TEXT NOT NULL DEFAULT '[]',
	created_at INTEGER NOT NULL,
	updated_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_care_updated ON customer_care(updated_at DESC);
CREATE TABLE IF NOT EXISTS safety_events(
	id TEXT PRIMARY KEY,
	event_type TEXT NOT NULL,
	severity TEXT NOT NULL DEFAULT 'info',
	actor TEXT NOT NULL DEFAULT '',
	ip TEXT NOT NULL DEFAULT '',
	detail TEXT NOT NULL DEFAULT '',
	created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_safety_created ON safety_events(created_at DESC);
CREATE TABLE IF NOT EXISTS site_meta(
	key TEXT PRIMARY KEY,
	value TEXT NOT NULL DEFAULT '',
	updated_at INTEGER NOT NULL
);
PRAGMA user_version = 2;`
	// v3 (2026-11-27): what visitors sent through a site's forms (the old site builder, before AnnexOne Cloud).
	shopSchemaV3 = `
CREATE TABLE IF NOT EXISTS site_entries(
	id TEXT PRIMARY KEY,
	tbl TEXT NOT NULL,
	data TEXT NOT NULL,
	ip TEXT NOT NULL DEFAULT '',
	created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS site_entries_tbl ON site_entries(tbl, created_at);
PRAGMA user_version = 3;`
)

// errShopperTaken: a shop account with this phone or email is already in the shop.
var errShopperTaken = errors.New("shop account taken")

// shopStore holds the open shop databases; one closes after shopIdleClose unused.
type shopStore struct {
	mu   sync.Mutex
	open map[string]*shopConn
}

type shopConn struct {
	db   *sql.DB
	used time.Time
}

func (a *App) shopDataDir() string { return filepath.Join(a.cfg.UploadDir, "shopdata") }

func (a *App) shopDBPath(linkID string) string {
	return filepath.Join(a.shopDataDir(), filepath.Base(linkID)+".db")
}

// shopDB opens a shop's database, making it on first use with the company's earlier shop accounts.
func (a *App) shopDB(ctx context.Context, link Link) (*sql.DB, error) {
	return a.openShopDB(ctx, link.ID, link.TenantID)
}

func (a *App) openShopDB(ctx context.Context, linkID, tid string) (*sql.DB, error) {
	if linkID == "" || strings.ContainsAny(linkID, `/\.`) {
		return nil, errors.New("no shop")
	}
	s := &a.shops
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.open == nil {
		s.open = map[string]*shopConn{}
	}
	if conn, ok := s.open[linkID]; ok {
		conn.used = time.Now()
		return conn.db, nil
	}
	if len(s.open) >= shopMaxOpen {
		s.closeIdle(0)
	}
	if err := os.MkdirAll(a.shopDataDir(), 0o750); err != nil {
		return nil, err
	}
	file := a.shopDBPath(linkID)
	_, statErr := os.Stat(file)
	db, err := sql.Open("sqlite", "file:"+file+"?_pragma=busy_timeout(5000)&_pragma=journal_mode(WAL)&_pragma=synchronous(NORMAL)")
	if err != nil {
		return nil, err
	}
	db.SetMaxOpenConns(1) // SQLite has one writer; one connection keeps writes in order
	var version int
	if err = db.QueryRowContext(ctx, `PRAGMA user_version`).Scan(&version); err == nil && version < 2 {
		if _, err = db.ExecContext(ctx, shopSchemaV1+shopSchemaV2); err == nil {
			if errors.Is(statErr, os.ErrNotExist) && tid != "" {
				err = a.importShoppers(ctx, db, tid)
			}
			if err == nil && tid != "" {
				err = a.importShopV2Data(ctx, db, linkID, tid)
			}
		}
	} else if err == nil && errors.Is(statErr, os.ErrNotExist) {
		_, err = db.ExecContext(ctx, shopSchemaV1+shopSchemaV2)
		if err == nil && tid != "" {
			err = a.importShoppers(ctx, db, tid)
		}
		if err == nil && tid != "" {
			err = a.importShopV2Data(ctx, db, linkID, tid)
		}
	}
	if err == nil {
		_, err = db.ExecContext(ctx, shopSchemaV3) // every table IF NOT EXISTS: safe on any version
	}
	if err != nil {
		db.Close()
		if errors.Is(statErr, os.ErrNotExist) {
			os.Remove(file) // made just now: the next try imports again
		}
		return nil, err
	}
	s.open[linkID] = &shopConn{db: db, used: time.Now()}
	return db, nil
}

// importShoppers copies the company's shop accounts kept in MongoDB before v1.24 into a new shop database.
func (a *App) importShoppers(ctx context.Context, db *sql.DB, tid string) error {
	if a.db == nil {
		return nil
	}
	cur, err := a.db.Collection("shoppers").Find(ctx, bson.M{"tid": tid}, options.Find().SetLimit(100000))
	if err != nil {
		return err
	}
	var old []Shopper
	if err = cur.All(ctx, &old); err != nil {
		return err
	}
	for _, s := range old {
		if err = insertShopper(ctx, db, s, true); err != nil {
			return err
		}
	}
	return nil
}

// closeIdle closes the databases unused for longer than idle (0: all of them). The caller holds mu.
func (s *shopStore) closeIdle(idle time.Duration) {
	for id, conn := range s.open {
		if time.Since(conn.used) >= idle {
			conn.db.Close()
			delete(s.open, id)
		}
	}
}

// closeShop closes one shop's database, before its file is replaced or removed.
func (a *App) closeShop(linkID string) {
	a.shops.mu.Lock()
	defer a.shops.mu.Unlock()
	if conn, ok := a.shops.open[linkID]; ok {
		conn.db.Close()
		delete(a.shops.open, linkID)
	}
}

// shopLoop closes the databases left unused.
func (a *App) shopLoop() {
	tick := time.NewTicker(time.Minute)
	defer tick.Stop()
	for {
		select {
		case <-a.quit:
			a.shops.mu.Lock()
			a.shops.closeIdle(0)
			a.shops.mu.Unlock()
			return
		case <-tick.C:
			a.shops.mu.Lock()
			a.shops.closeIdle(shopIdleClose)
			a.shops.mu.Unlock()
		}
	}
}

// removeShopData deletes a shop's database with its link.
func (a *App) removeShopData(linkID string) {
	a.closeShop(linkID)
	for _, suffix := range []string{"", "-wal", "-shm"} {
		if err := os.Remove(a.shopDBPath(linkID) + suffix); err != nil && !errors.Is(err, os.ErrNotExist) {
			log.Printf("removing the database of shop %s failed: %v", linkID, err)
		}
	}
}

// snapshotShops copies every shop's database into dir, consistent while the shops stay open (VACUUM INTO).
func (a *App) snapshotShops(ctx context.Context, dir string) ([]string, error) {
	files, _ := filepath.Glob(filepath.Join(a.shopDataDir(), "*.db"))
	out := []string{}
	for _, f := range files {
		id := strings.TrimSuffix(filepath.Base(f), ".db")
		db, err := a.openShopDB(ctx, id, "")
		if err != nil {
			return out, err
		}
		copyTo := filepath.Join(dir, id+".db")
		if _, err = db.ExecContext(ctx, `VACUUM INTO ?`, copyTo); err != nil {
			return out, err
		}
		out = append(out, copyTo)
	}
	return out, nil
}

// ----- shop accounts -----

const shopperColumns = `id, name, phone, email, pass_hash, buyer, customer_id, created_at, last_at`

func scanShopper(row interface{ Scan(...any) error }) (Shopper, error) {
	var s Shopper
	var email sql.NullString
	var buyer string
	var created, last int64
	if err := row.Scan(&s.ID, &s.Name, &s.Phone, &email, &s.PassHash, &buyer, &s.CustomerID, &created, &last); err != nil {
		return s, err
	}
	s.Email, s.PhoneKey = email.String, shopperPhone(s.Phone)
	_ = json.Unmarshal([]byte(buyer), &s.Buyer)
	s.CreatedAt = time.UnixMilli(created).UTC()
	if last > 0 {
		s.LastAt = time.UnixMilli(last).UTC()
	}
	return s, nil
}

// findShopper is the shop account a phone number or an email signs in with; sql.ErrNoRows when there is none.
func findShopper(ctx context.Context, db *sql.DB, login string) (Shopper, error) {
	if strings.Contains(login, "@") {
		return scanShopper(db.QueryRowContext(ctx, `SELECT `+shopperColumns+` FROM customers WHERE email = ?`, strings.ToLower(login)))
	}
	return scanShopper(db.QueryRowContext(ctx, `SELECT `+shopperColumns+` FROM customers WHERE phone_key = ?`, shopperPhone(login)))
}

// insertShopper adds a shop account; errShopperTaken when its phone or email is in the shop already (keep: leave it so).
func insertShopper(ctx context.Context, db *sql.DB, s Shopper, keep bool) error {
	buyer, _ := json.Marshal(s.Buyer)
	var email any
	if s.Email != "" {
		email = strings.ToLower(s.Email)
	}
	verb := "INSERT"
	if keep {
		verb = "INSERT OR IGNORE"
	}
	var last int64
	if !s.LastAt.IsZero() {
		last = s.LastAt.UnixMilli()
	}
	_, err := db.ExecContext(ctx, verb+` INTO customers(`+shopperColumns+`, phone_key) VALUES(?,?,?,?,?,?,?,?,?,?)`, s.ID, s.Name, s.Phone, email, s.PassHash, string(buyer), s.CustomerID, s.CreatedAt.UnixMilli(), last, shopperPhone(s.Phone))
	if err != nil && strings.Contains(err.Error(), "UNIQUE constraint failed") {
		return errShopperTaken
	}
	return err
}

// updateShopper sets columns of one shop account (named here in code, never by a visitor).
func updateShopper(ctx context.Context, db *sql.DB, id, set string, args ...any) error {
	_, err := db.ExecContext(ctx, `UPDATE customers SET `+set+` WHERE id = ?`, append(args, id)...)
	return err
}

// shopCustomers: GET /api/links/:id/customers, the shop accounts made on a shop's site, newest first.
func (a *App) shopCustomers(c *gin.Context) {
	if !requireRead(c, "links") {
		return
	}
	ctx := c.Request.Context()
	var link Link
	if err := a.db.Collection("links").FindOne(ctx, bson.M{"_id": c.Param("id"), "tid": tenant(c), "type": "shop"}).Decode(&link); err != nil {
		dbError(c, err)
		return
	}
	limit, good := listLimit(c, 1000)
	if !good {
		return
	}
	list, total, err := a.listShoppers(ctx, link, limit)
	if err != nil {
		log.Printf("listing the accounts of shop %s failed: %v", link.ID, err)
		fail(c, 503, "This shop's accounts cannot be read right now")
		return
	}
	c.JSON(200, gin.H{"message": link.Name, "data": list, "total": total, "limit": limit})
}

func (a *App) listShoppers(ctx context.Context, link Link, limit int64) ([]gin.H, int, error) {
	list := []gin.H{}
	db, err := a.shopDB(ctx, link)
	if err != nil {
		return list, 0, err
	}
	var total int
	if err = db.QueryRowContext(ctx, `SELECT COUNT(*) FROM customers`).Scan(&total); err != nil {
		return list, 0, err
	}
	rows, err := db.QueryContext(ctx, `SELECT `+shopperColumns+` FROM customers ORDER BY created_at DESC LIMIT ?`, limit)
	if err != nil {
		return list, 0, err
	}
	defer rows.Close()
	for rows.Next() {
		s, e := scanShopper(rows)
		if e != nil {
			return list, 0, e
		}
		row := gin.H{"id": s.ID, "name": s.Name, "phone": s.Phone, "email": s.Email, "city": s.Buyer.City, "inBooks": s.CustomerID != "", "createdAt": s.CreatedAt}
		if !s.LastAt.IsZero() {
			row["lastAt"] = s.LastAt
		}
		list = append(list, row)
	}
	return list, total, rows.Err()
}

// importShopV2Data backfills existing orders and customer care tickets for linkID when upgrading a shop SQLite DB.
func (a *App) importShopV2Data(ctx context.Context, db *sql.DB, linkID, tid string) error {
	if a.db == nil || linkID == "" {
		return nil
	}
	if cur, err := a.db.Collection("web_orders").Find(ctx, bson.M{"tid": tid, "lnk_id": linkID}, options.Find().SetLimit(20000)); err == nil {
		var orders []WebOrder
		if cur.All(ctx, &orders) == nil {
			for _, w := range orders {
				if err := upsertShopOrderTx(ctx, db, w); err != nil {
					return err
				}
			}
		}
	}
	if cur, err := a.db.Collection("tickets").Find(ctx, bson.M{"tid": tid, "lnk_id": linkID}, options.Find().SetLimit(20000)); err == nil {
		var tickets []Ticket
		if cur.All(ctx, &tickets) == nil {
			for _, t := range tickets {
				if err := upsertShopCareTx(ctx, db, t); err != nil {
					return err
				}
			}
		}
	}
	return nil
}

func upsertShopOrderTx(ctx context.Context, db *sql.DB, w WebOrder) error {
	buyer, _ := json.Marshal(w.Buyer)
	lines, _ := json.Marshal(w.Lines)
	payState, payGateway := "", ""
	if w.Pay != nil {
		payState, payGateway = w.Pay.State, w.Pay.Gateway
	}
	updated := cmp.Or(w.UpdatedAt, w.CreatedAt)
	_, err := db.ExecContext(ctx, `INSERT INTO orders(id, code, track, status, kind, metal, total_paise, pay_state, pay_gateway, buyer, lines, note, customer_id, shopper_id, order_id, reason, created_at, updated_at)
		VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)
		ON CONFLICT(id) DO UPDATE SET status=excluded.status, pay_state=excluded.pay_state, pay_gateway=excluded.pay_gateway, customer_id=excluded.customer_id, order_id=excluded.order_id, reason=excluded.reason, updated_at=excluded.updated_at`,
		w.ID, w.Code, w.Track, w.Status, w.Kind, string(w.Metal), w.TotalPaise, payState, payGateway, string(buyer), string(lines), w.Note, w.CustomerID, w.ShopperID, w.OrderID, w.Reason, w.CreatedAt.UnixMilli(), updated.UnixMilli())
	return err
}

func upsertShopCareTx(ctx context.Context, db *sql.DB, t Ticket) error {
	msgs, _ := json.Marshal(t.Messages)
	updated := cmp.Or(t.UpdatedAt, t.CreatedAt)
	_, err := db.ExecContext(ctx, `INSERT INTO customer_care(id, code, track, topic, status, name, phone, email, messages, created_at, updated_at)
		VALUES(?,?,?,?,?,?,?,?,?,?,?)
		ON CONFLICT(id) DO UPDATE SET status=excluded.status, messages=excluded.messages, updated_at=excluded.updated_at`,
		t.ID, t.Code, t.Track, t.Topic, t.Status, t.Name, t.Phone, t.Email, string(msgs), t.CreatedAt.UnixMilli(), updated.UnixMilli())
	return err
}

// syncShopOrder mirrors a web order into the shop's own SQLite database.
func (a *App) syncShopOrder(ctx context.Context, w WebOrder) {
	if w.LinkID == "" || w.ID == "" {
		return
	}
	db, err := a.openShopDB(ctx, w.LinkID, w.TenantID)
	if err != nil {
		log.Printf("shop sqlite order sync %s: %v", w.ID, err)
		return
	}
	if err := upsertShopOrderTx(ctx, db, w); err != nil {
		log.Printf("shop sqlite order write %s: %v", w.ID, err)
	}
}

// syncShopCareTicket mirrors a customer care ticket into the shop's own SQLite database.
func (a *App) syncShopCareTicket(ctx context.Context, t Ticket) {
	if t.LinkID == "" || t.ID == "" {
		return
	}
	db, err := a.openShopDB(ctx, t.LinkID, t.TenantID)
	if err != nil {
		log.Printf("shop sqlite care sync %s: %v", t.ID, err)
		return
	}
	if err := upsertShopCareTx(ctx, db, t); err != nil {
		log.Printf("shop sqlite care write %s: %v", t.ID, err)
	}
}

// recordShopSafety appends a safety/security event into the shop's own SQLite database.
func (a *App) recordShopSafety(ctx context.Context, linkID, tid, eventType, severity, actorName, ip, detail string) {
	if linkID == "" {
		return
	}
	db, err := a.openShopDB(ctx, linkID, tid)
	if err != nil {
		return
	}
	_, err = db.ExecContext(ctx, `INSERT INTO safety_events(id, event_type, severity, actor, ip, detail, created_at) VALUES(?,?,?,?,?,?,?)`,
		uuid.NewString(), eventType, cmp.Or(severity, "info"), actorName, ip, detail, time.Now().UTC().UnixMilli())
	if err != nil {
		log.Printf("shop sqlite safety write %s: %v", linkID, err)
	}
}

// shopSiteData: GET /api/links/:id/data returns the shop's own SQLite summary and latest orders, care reports, and safety events.
func (a *App) shopSiteData(c *gin.Context) {
	if !requireRead(c, "links") {
		return
	}
	ctx := c.Request.Context()
	var link Link
	if err := a.db.Collection("links").FindOne(ctx, bson.M{"_id": c.Param("id"), "tid": tenant(c), "type": "shop"}).Decode(&link); err != nil {
		dbError(c, err)
		return
	}
	limit, good := listLimit(c, 200)
	if !good {
		return
	}
	db, err := a.shopDB(ctx, link)
	if err != nil {
		fail(c, 503, "This shop's database cannot be read right now")
		return
	}
	var custCount, ordCount, careCount, safeCount int
	_ = db.QueryRowContext(ctx, `SELECT COUNT(*) FROM customers`).Scan(&custCount)
	_ = db.QueryRowContext(ctx, `SELECT COUNT(*) FROM orders`).Scan(&ordCount)
	_ = db.QueryRowContext(ctx, `SELECT COUNT(*) FROM customer_care`).Scan(&careCount)
	_ = db.QueryRowContext(ctx, `SELECT COUNT(*) FROM safety_events`).Scan(&safeCount)

	orders := []gin.H{}
	if rows, e := db.QueryContext(ctx, `SELECT id, code, track, status, kind, metal, total_paise, pay_state, customer_id, created_at FROM orders ORDER BY created_at DESC LIMIT ?`, limit); e == nil {
		defer rows.Close()
		for rows.Next() {
			var id, code, track, status, kind, metal, payState, custID string
			var total int64
			var created int64
			if rows.Scan(&id, &code, &track, &status, &kind, &metal, &total, &payState, &custID, &created) == nil {
				orders = append(orders, gin.H{"id": id, "code": code, "track": track, "status": status, "kind": kind, "metal": metal, "totalPaise": total, "payState": payState, "customerId": custID, "createdAt": time.UnixMilli(created).UTC()})
			}
		}
	}
	care := []gin.H{}
	if rows, e := db.QueryContext(ctx, `SELECT id, code, track, topic, status, name, phone, email, created_at, updated_at FROM customer_care ORDER BY updated_at DESC LIMIT ?`, limit); e == nil {
		defer rows.Close()
		for rows.Next() {
			var id, code, track, topic, status, name, phone, email string
			var created, updated int64
			if rows.Scan(&id, &code, &track, &topic, &status, &name, &phone, &email, &created, &updated) == nil {
				care = append(care, gin.H{"id": id, "code": code, "track": track, "topic": topic, "status": status, "name": name, "phone": phone, "email": email, "createdAt": time.UnixMilli(created).UTC(), "updatedAt": time.UnixMilli(updated).UTC()})
			}
		}
	}
	safety := []gin.H{}
	if rows, e := db.QueryContext(ctx, `SELECT id, event_type, severity, actor, ip, detail, created_at FROM safety_events ORDER BY created_at DESC LIMIT ?`, limit); e == nil {
		defer rows.Close()
		for rows.Next() {
			var id, evType, sev, act, ip, detail string
			var created int64
			if rows.Scan(&id, &evType, &sev, &act, &ip, &detail, &created) == nil {
				safety = append(safety, gin.H{"id": id, "eventType": evType, "severity": sev, "actor": act, "ip": ip, "detail": detail, "createdAt": time.UnixMilli(created).UTC()})
			}
		}
	}
	ok(c, 200, fmt.Sprintf("%s SQLite data", link.Name), gin.H{
		"database": filepath.Base(a.shopDBPath(link.ID)),
		"counts":   gin.H{"customers": custCount, "orders": ordCount, "customerCare": careCount, "safetyEvents": safeCount},
		"orders":   orders,
		"care":     care,
		"safety":   safety,
	})
}
