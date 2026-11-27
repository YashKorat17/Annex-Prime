package app

import (
	"context"
	"database/sql"
	"path/filepath"
	"testing"
)

// A site's tables are checked, written into their own SQLite file and read back; a visitor's answer is checked by type.
func TestSiteDataTablesAndValues(t *testing.T) {
	if _, msg := cleanSiteTables([]SiteTable{{Name: "Bad Name", Columns: []SiteColumn{{Name: "a", Type: "text"}}}}); msg == "" {
		t.Fatal("a table name with capitals and a space must be refused")
	}
	if _, msg := cleanSiteTables([]SiteTable{{Name: "faqs", Columns: []SiteColumn{{Name: "id", Type: "text"}}}}); msg == "" {
		t.Fatal("a column named id must be refused")
	}
	tables, msg := cleanSiteTables([]SiteTable{{
		Name: "offers", Read: true,
		Columns: []SiteColumn{{Name: "title", Type: "text"}, {Name: "price", Type: "number"}, {Name: "live", Type: "bool"}},
		Rows:    []map[string]any{{"id": "a", "title": "Making 20% off", "price": "1500", "live": true}, {"title": "Free coin", "price": 0.0}},
	}})
	if msg != "" {
		t.Fatal(msg)
	}
	a := &App{cfg: Config{UploadDir: t.TempDir()}}
	ctx := context.Background()
	name, err := a.writeSiteData(ctx, "site-1", 2, tables)
	if err != nil || name != "site-1-v2.db" {
		t.Fatalf("writeSiteData: %q %v", name, err)
	}
	db, err := sql.Open("sqlite", "file:"+filepath.Join(a.siteDataDir(), name)+"?mode=ro")
	if err != nil {
		t.Fatal(err)
	}
	var n int
	var price float64
	if err = db.QueryRowContext(ctx, `SELECT COUNT(*), SUM(price) FROM "offers"`).Scan(&n, &price); err != nil || n != 2 || price != 1500 {
		t.Fatalf("rows %d, price sum %v, err %v", n, price, err)
	}
	db.Close() // Windows removes no file still open: the server retries old ones on the next upload
	// A new version writes a new file and removes the old one.
	if name, err = a.writeSiteData(ctx, "site-1", 3, nil); err != nil || name != "" {
		t.Fatalf("no tables: %q %v", name, err)
	}
	if left, _ := filepath.Glob(filepath.Join(a.siteDataDir(), "site-1-v*.db")); len(left) != 0 {
		t.Fatalf("old files left: %v", left)
	}

	email := SiteColumn{Name: "email", Label: "Email", Type: "email", Required: true}
	if _, p := siteValue(email, "", true); p == "" {
		t.Fatal("a required email left blank must be refused")
	}
	if _, p := siteValue(email, "not-an-email", true); p == "" {
		t.Fatal("a wrong email must be refused")
	}
	if v, p := siteValue(SiteColumn{Name: "n", Type: "number"}, "12.5", true); p != "" || v != 12.5 {
		t.Fatalf("number: %v %q", v, p)
	}
	if _, p := siteValue(SiteColumn{Name: "pic", Type: "image"}, "x.png", true); p == "" {
		t.Fatal("a visitor cannot send a picture name")
	}
}
