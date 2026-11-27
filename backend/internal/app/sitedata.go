package app

import (
	"cmp"
	"context"
	"database/sql"
	"encoding/json"
	"fmt"
	"net/mail"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
)

// A site's own database (2026-11-27, AnnexOne Desktop → Site builder → Database): tables the person designs in the
// builder, which keeps them in a SQLite file of its own and sends them with each upload. The server writes their rows
// into the site's SQLite database, UPLOAD_DIR/sitedata/<site>-v<version>.db (a new file each version, so a page still
// reading the old one is never cut off), and a site's pages read a table the builder opened to visitors through their
// link. What visitors send through a table's form goes into each shop's own database (shopdb.go, site_entries), never
// into the site's, so a new upload never loses it.

// SiteColumn is one column of a site's table; Type is how the builder and the form treat it.
type SiteColumn struct {
	Name     string `bson:"name" json:"name"`
	Label    string `bson:"label,omitempty" json:"label"`
	Type     string `bson:"type" json:"type"` // text, longtext, number, bool, date, image, email, phone, url
	Required bool   `bson:"req,omitempty" json:"required"`
}

// SiteTable is one table of a site's database. Read: visitors may read its rows. Insert: visitors may add rows through
// a form. Show: what visitors added shows to visitors too (reviews), not only to the business (enquiries).
type SiteTable struct {
	Name    string           `bson:"name" json:"name"`
	Label   string           `bson:"label,omitempty" json:"label"`
	Columns []SiteColumn     `bson:"cols" json:"columns"`
	Read    bool             `bson:"read,omitempty" json:"read"`
	Insert  bool             `bson:"ins,omitempty" json:"insert"`
	Show    bool             `bson:"show,omitempty" json:"showVisitor"`
	Rows    []map[string]any `bson:"-" json:"rows,omitempty"` // as uploaded; kept in the SQLite file only
}

const (
	siteMaxTables  = 20
	siteMaxColumns = 30
	siteMaxRows    = 5000
)

var (
	siteIdent     = regexp.MustCompile(`^[a-z][a-z0-9_]{0,39}$`)
	siteColTypes  = []string{"text", "longtext", "number", "bool", "date", "image", "email", "phone", "url"}
	siteDateValue = regexp.MustCompile(`^\d{4}-\d{2}-\d{2}$`)
)

// cleanSiteTables checks the builder's tables: names a SQL table may safely have, known column types, and no more
// than the limits. A message says what is wrong.
func cleanSiteTables(in []SiteTable) ([]SiteTable, string) {
	if len(in) > siteMaxTables {
		return nil, fmt.Sprintf("A site has up to %d tables", siteMaxTables)
	}
	out := make([]SiteTable, 0, len(in))
	seen := map[string]bool{}
	for _, t := range in {
		t.Name = strings.TrimSpace(t.Name)
		if !siteIdent.MatchString(t.Name) || strings.HasPrefix(t.Name, "sqlite") || seen[t.Name] {
			return nil, fmt.Sprintf("Table %q: a table's name is small letters, numbers and _, starting with a letter, and its own", t.Name)
		}
		seen[t.Name] = true
		if len(t.Columns) == 0 || len(t.Columns) > siteMaxColumns {
			return nil, fmt.Sprintf("Table %s: a table has 1 to %d columns", t.Name, siteMaxColumns)
		}
		if len(t.Rows) > siteMaxRows {
			return nil, fmt.Sprintf("Table %s: a table holds up to %d rows", t.Name, siteMaxRows)
		}
		cols := map[string]bool{"id": true}
		for i, col := range t.Columns {
			col.Name = strings.TrimSpace(col.Name)
			if !siteIdent.MatchString(col.Name) || cols[col.Name] {
				return nil, fmt.Sprintf("Table %s: column %q needs its own name of small letters, numbers and _ (not id)", t.Name, col.Name)
			}
			if !slices.Contains(siteColTypes, col.Type) {
				return nil, fmt.Sprintf("Table %s: column %s has no known type", t.Name, col.Name)
			}
			col.Label = trimTo(col.Label, 60)
			cols[col.Name] = true
			t.Columns[i] = col
		}
		t.Label = trimTo(t.Label, 60)
		out = append(out, t)
	}
	return out, ""
}

func trimTo(s string, n int) string {
	s = strings.TrimSpace(s)
	if r := []rune(s); len(r) > n {
		return string(r[:n])
	}
	return s
}

func (a *App) siteDataDir() string { return filepath.Join(a.cfg.UploadDir, "sitedata") }

// quoteIdent quotes a name for SQL; names are checked by siteIdent already, the quotes keep words SQL reserves usable.
func quoteIdent(s string) string { return `"` + strings.ReplaceAll(s, `"`, `""`) + `"` }

// writeSiteData writes a version's tables and their rows into a new SQLite file and answers its name ("" with no
// tables); the site's older files are removed after (one still open stays until the next upload tries again).
func (a *App) writeSiteData(ctx context.Context, siteID string, version int, tables []SiteTable) (string, error) {
	if err := os.MkdirAll(a.siteDataDir(), 0o750); err != nil {
		return "", err
	}
	name := ""
	if len(tables) > 0 {
		name = fmt.Sprintf("%s-v%d.db", filepath.Base(siteID), version)
		file := filepath.Join(a.siteDataDir(), name)
		tmp := file + ".tmp"
		_ = os.Remove(tmp)
		if err := writeSiteDB(ctx, tmp, tables); err != nil {
			_ = os.Remove(tmp)
			return "", err
		}
		if err := os.Rename(tmp, file); err != nil {
			_ = os.Remove(tmp)
			return "", err
		}
	}
	old, _ := filepath.Glob(filepath.Join(a.siteDataDir(), filepath.Base(siteID)+"-v*.db"))
	for _, f := range old {
		if filepath.Base(f) != name {
			_ = os.Remove(f)
		}
	}
	return name, nil
}

func writeSiteDB(ctx context.Context, file string, tables []SiteTable) error {
	db, err := sql.Open("sqlite", "file:"+file+"?_pragma=journal_mode(DELETE)")
	if err != nil {
		return err
	}
	defer db.Close()
	db.SetMaxOpenConns(1)
	tx, err := db.BeginTx(ctx, nil)
	if err != nil {
		return err
	}
	defer tx.Rollback()
	for _, t := range tables {
		defs := []string{"id TEXT PRIMARY KEY", "pos INTEGER NOT NULL"}
		names := []string{"id", "pos"}
		for _, col := range t.Columns {
			kind := "TEXT"
			switch col.Type {
			case "number":
				kind = "REAL"
			case "bool":
				kind = "INTEGER"
			}
			defs = append(defs, quoteIdent(col.Name)+" "+kind)
			names = append(names, quoteIdent(col.Name))
		}
		if _, err = tx.ExecContext(ctx, "CREATE TABLE "+quoteIdent(t.Name)+"("+strings.Join(defs, ", ")+")"); err != nil {
			return err
		}
		ins, err := tx.PrepareContext(ctx, "INSERT INTO "+quoteIdent(t.Name)+"("+strings.Join(names, ", ")+") VALUES("+strings.TrimSuffix(strings.Repeat("?,", len(names)), ",")+")")
		if err != nil {
			return err
		}
		for i, row := range t.Rows {
			id := strings.TrimSpace(fmt.Sprint(row["id"]))
			if id == "" || id == "<nil>" || len(id) > 64 {
				id = strconv.Itoa(i + 1)
			}
			args := []any{id, i}
			for _, col := range t.Columns {
				v, _ := siteValue(col, row[col.Name], false)
				args = append(args, v)
			}
			if _, err = ins.ExecContext(ctx, args...); err != nil {
				ins.Close()
				return fmt.Errorf("table %s, row %d: %w", t.Name, i+1, err)
			}
		}
		ins.Close()
	}
	return tx.Commit()
}

// siteValue is a cell as the column keeps it; visitor says a visitor typed it (a picture is the builder's only, and
// text is shorter). A message says what is wrong with a value a visitor sent.
func siteValue(col SiteColumn, raw any, visitor bool) (any, string) {
	text := ""
	switch v := raw.(type) {
	case nil:
	case string:
		text = strings.TrimSpace(v)
	case bool:
		text = strconv.FormatBool(v)
	case float64:
		text = strconv.FormatFloat(v, 'f', -1, 64)
	default:
		text = strings.TrimSpace(fmt.Sprint(v))
	}
	label := cmp.Or(col.Label, col.Name)
	if text == "" {
		if col.Required && visitor {
			return nil, label + " is needed"
		}
		if col.Type == "bool" {
			return 0, ""
		}
		return nil, ""
	}
	limit := 4000
	if visitor && col.Type != "longtext" {
		limit = 500
	}
	switch col.Type {
	case "number":
		n, err := strconv.ParseFloat(text, 64)
		if err != nil {
			return nil, label + " must be a number"
		}
		return n, ""
	case "bool":
		if text == "true" || text == "1" || strings.EqualFold(text, "yes") || text == "on" {
			return 1, ""
		}
		return 0, ""
	case "date":
		if !siteDateValue.MatchString(text) {
			return nil, label + " must be a date"
		}
	case "email":
		if _, err := mail.ParseAddress(text); err != nil || len(text) > 254 {
			return nil, label + " must be an email address"
		}
	case "phone":
		if d := digitsOf(text); len(d) < 7 || len(d) > 15 {
			return nil, label + " must be a phone number"
		}
	case "url":
		if !strings.HasPrefix(text, "https://") && !strings.HasPrefix(text, "http://") {
			return nil, label + " must be a web address (https://…)"
		}
	case "image":
		if visitor {
			return nil, label + " cannot be sent from the site"
		}
	}
	if r := []rune(text); len(r) > limit {
		if visitor {
			return nil, fmt.Sprintf("%s is too long (up to %d characters)", label, limit)
		}
		text = string(r[:limit])
	}
	return text, ""
}

// siteTableOf is a link's site and its table by name, or a message for the visitor.
func (a *App) siteTableOf(c *gin.Context) (*Site, SiteTable, bool) {
	link := c.MustGet("link").(Link)
	if link.Type != "shop" {
		fail(c, 404, "No such list here")
		return nil, SiteTable{}, false
	}
	s, err := a.linkSite(c.Request.Context(), link)
	if err != nil || s == nil {
		fail(c, 404, "No such list here")
		return nil, SiteTable{}, false
	}
	for _, t := range s.Tables {
		if t.Name == c.Param("table") {
			return s, t, true
		}
	}
	fail(c, 404, "No such list here")
	return nil, SiteTable{}, false
}

// siteTableRows: GET /api/public/links/:token/data/:table?limit=&offset=&q= gives a table's rows the builder opened to
// visitors, in the builder's order, then (Show) what visitors added, newest first.
func (a *App) siteTableRows(c *gin.Context) {
	s, t, found := a.siteTableOf(c)
	if !found {
		return
	}
	if !t.Read {
		fail(c, 403, "This list is not public")
		return
	}
	ctx := c.Request.Context()
	limit, _ := strconv.Atoi(c.DefaultQuery("limit", "50"))
	limit = min(max(limit, 1), 200)
	offset, _ := strconv.Atoi(c.DefaultQuery("offset", "0"))
	offset = max(offset, 0)
	q := strings.TrimSpace(c.Query("q"))
	rows := []gin.H{}
	if s.DataFile != "" {
		db, err := sql.Open("sqlite", "file:"+filepath.Join(a.siteDataDir(), filepath.Base(s.DataFile))+"?mode=ro&_pragma=query_only(1)&_pragma=trusted_schema(0)")
		if err != nil {
			fail(c, 503, "This list cannot be read right now")
			return
		}
		defer db.Close()
		cols := []string{"id"}
		var like []string
		for _, col := range t.Columns {
			cols = append(cols, quoteIdent(col.Name))
			if col.Type != "number" && col.Type != "bool" && col.Type != "image" {
				like = append(like, quoteIdent(col.Name)+" LIKE ? ESCAPE '\\'")
			}
		}
		query := "SELECT " + strings.Join(cols, ", ") + " FROM " + quoteIdent(t.Name)
		var args []any
		if q != "" && len(like) > 0 {
			pat := "%" + strings.NewReplacer(`\`, `\\`, "%", `\%`, "_", `\_`).Replace(q) + "%"
			query += " WHERE " + strings.Join(like, " OR ")
			for range like {
				args = append(args, pat)
			}
		}
		query += " ORDER BY pos LIMIT ? OFFSET ?"
		args = append(args, limit, offset)
		list, err := db.QueryContext(ctx, query, args...)
		if err != nil {
			fail(c, 503, "This list cannot be read right now")
			return
		}
		defer list.Close()
		for list.Next() {
			vals := make([]any, len(cols))
			ptrs := make([]any, len(cols))
			for i := range vals {
				ptrs[i] = &vals[i]
			}
			if list.Scan(ptrs...) != nil {
				continue
			}
			row := gin.H{"id": vals[0]}
			for i, col := range t.Columns {
				row[col.Name] = siteCell(col, vals[i+1])
			}
			rows = append(rows, row)
		}
	}
	if t.Show && offset == 0 {
		if extra, err := a.siteEntries(ctx, c.MustGet("link").(Link), t, max(0, limit-len(rows))); err == nil {
			for _, e := range extra {
				rows = append(rows, gin.H(e["values"].(map[string]any)))
			}
		}
	}
	ok(c, 200, fmt.Sprintf("%d rows", len(rows)), gin.H{"rows": rows, "columns": t.Columns})
}

func siteCell(col SiteColumn, v any) any {
	switch x := v.(type) {
	case []byte:
		return string(x)
	case int64:
		if col.Type == "bool" {
			return x != 0
		}
		return x
	}
	return v
}

// addSiteEntry: POST /api/public/links/:token/data/:table {values, website} keeps what a visitor sent through a table's
// form in the shop's own database. website is a field people never see: a form that fills it is a robot's.
func (a *App) addSiteEntry(c *gin.Context) {
	_, t, found := a.siteTableOf(c)
	if !found {
		return
	}
	if !t.Insert {
		fail(c, 403, "This form does not take answers")
		return
	}
	var in struct {
		Values  map[string]any `json:"values"`
		Website string         `json:"website"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid form", err)
		return
	}
	link := c.MustGet("link").(Link)
	if in.Website != "" {
		ok(c, 200, "Sent", nil) // a robot: thanked, and nothing kept
		return
	}
	values := map[string]any{}
	for _, col := range t.Columns {
		if col.Type == "image" {
			continue
		}
		v, problem := siteValue(col, in.Values[col.Name], true)
		if problem != "" {
			fail(c, 400, problem)
			return
		}
		if v != nil {
			values[col.Name] = v
		}
	}
	if len(values) == 0 {
		fail(c, 400, "Fill in the form first")
		return
	}
	ctx := c.Request.Context()
	db, err := a.shopDB(ctx, link)
	if err != nil {
		fail(c, 503, "This form cannot take answers right now. Please try again in a moment.")
		return
	}
	data, _ := json.Marshal(values)
	if _, err = db.ExecContext(ctx, `INSERT INTO site_entries(id, tbl, data, ip, created_at) VALUES(?, ?, ?, ?, ?)`, uuid.NewString(), t.Name, string(data), c.ClientIP(), time.Now().UnixMilli()); err != nil {
		fail(c, 503, "This form cannot take answers right now. Please try again in a moment.")
		return
	}
	a.changed(link.TenantID, "links", "")
	ok(c, 200, "Sent. Thank you!", nil)
}

// siteEntries is what visitors sent through a table's form on a link, newest first.
func (a *App) siteEntries(ctx context.Context, link Link, t SiteTable, limit int) ([]gin.H, error) {
	out := []gin.H{}
	if limit <= 0 {
		return out, nil
	}
	db, err := a.shopDB(ctx, link)
	if err != nil {
		return nil, err
	}
	rows, err := db.QueryContext(ctx, `SELECT id, data, created_at FROM site_entries WHERE tbl = ? ORDER BY created_at DESC LIMIT ?`, t.Name, limit)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	for rows.Next() {
		var id, data string
		var at int64
		if rows.Scan(&id, &data, &at) != nil {
			continue
		}
		values := map[string]any{}
		_ = json.Unmarshal([]byte(data), &values)
		values["id"] = id
		out = append(out, gin.H{"id": id, "values": values, "at": time.UnixMilli(at).UTC(), "link": link.Name, "linkId": link.ID})
	}
	return out, rows.Err()
}

// printerSiteEntries: GET /api/desktop/sites/:id/entries?table=&limit= is what visitors sent through the site's forms,
// on every shopping link that shows it, newest first (AnnexOne Desktop → Site builder → Database → Answers).
func (a *App) printerSiteEntries(c *gin.Context) {
	dev, ctx := printerOf(c), c.Request.Context()
	s, err := a.companySite(ctx, dev.TenantID, c.Param("id"))
	if err != nil {
		dbError(c, err)
		return
	}
	limit, _ := strconv.Atoi(c.DefaultQuery("limit", "200"))
	limit = min(max(limit, 1), 1000)
	cur, err := a.db.Collection("links").Find(ctx, bson.M{"tid": dev.TenantID, "type": "shop", "tpl": s.ID})
	if err != nil {
		dbError(c, err)
		return
	}
	var links []Link
	if err = cur.All(ctx, &links); err != nil {
		dbError(c, err)
		return
	}
	out := []gin.H{}
	for _, t := range s.Tables {
		if !t.Insert || (c.Query("table") != "" && c.Query("table") != t.Name) {
			continue
		}
		for _, l := range links {
			list, err := a.siteEntries(ctx, l, t, limit)
			if err != nil {
				continue
			}
			for _, e := range list {
				e["table"] = t.Name
				out = append(out, e)
			}
		}
	}
	slices.SortFunc(out, func(x, y gin.H) int { return y["at"].(time.Time).Compare(x["at"].(time.Time)) })
	if len(out) > limit {
		out = out[:limit]
	}
	ok(c, 200, fmt.Sprintf("%d answers", len(out)), gin.H{"entries": out, "links": len(links)})
}
