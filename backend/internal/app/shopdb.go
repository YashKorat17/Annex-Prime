package app

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"log"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"time"

	"github.com/gin-gonic/gin"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
	_ "modernc.org/sqlite" // pure Go, so the API still builds with CGO_ENABLED=0
)

// Each shop's site (a shopping link at its own address) keeps its own SQLite database, UPLOAD_DIR/shopdata/<link ID>.db,
// holding only the shop's own customers: the shop accounts buyers make on the site (shoppers.go). Products, prices,
// stock, orders, payments and care reports stay in MongoDB and reach the site through the API, so sign-ups and sign-ins
// on many sites never load the company's database.
//
// A shop's database is made the first time the shop needs it; from v1.24 it starts with the company's shop accounts made
// before then (when one account was good on every shop of the business). One API process owns the files (compose runs one
// app container); whole-database backups carry a consistent copy of each (backup.go), and deleting the link deletes it.

const (
	shopIdleClose = 10 * time.Minute
	shopMaxOpen   = 200
	shopSchema    = `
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
);
PRAGMA user_version = 1;`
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
	if _, err = db.ExecContext(ctx, shopSchema); err == nil && errors.Is(statErr, os.ErrNotExist) && tid != "" {
		err = a.importShoppers(ctx, db, tid)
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
