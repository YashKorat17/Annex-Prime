package app

import (
	"cmp"
	"context"
	"errors"
	"fmt"
	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"annexprime/backend/internal/docdb"
	"annexprime/backend/internal/docdb/options"
	"golang.org/x/sync/errgroup"
	"maps"
	"math"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"
)

var kinds = map[string]string{"retail": "RTL", "customers": "CUS", "products": "PRD", "racks": "RAC", "invoices": "INV", "estimates": "EST", "payments": "PAY", "orders": "ORD", "expenses": "EXP", "commodities": "COM", "employees": "EMP", "works": "WRK", "wages": "WGE"}

// metalKinds belong to one metal (Gold, Silver, Brass…), so one metal's data never shows in another: each
// metal is a book of its own, and a new one starts empty. A rack holds products of its own metal only.
// Customers belong to every metal in their Metals list instead (see partyIn).
var metalKinds = []string{"products", "racks", "invoices", "retail", "estimates", "orders", "payments", "commodities", "expenses", "employees", "works", "wages"}

// lineKinds are the documents with product lines; no other kind keeps lines (createRecord drops them).
var lineKinds = []string{"invoices", "retail", "estimates", "orders"}

func isSelfEmployee(r Record) bool { return r.Kind == "employees" && r.EmployeeType == "self" }

// ensureSelfEmployee creates the built-in Self (Company) employee for a tenant if missing.
func (a *App) ensureSelfEmployee(ctx context.Context, tid string) error {
	if tid == "" {
		return nil
	}
	if _, seen := a.selfEmpSeen.Load(tid); seen {
		return nil
	}
	filter := bson.M{"tid": tid, "e_type": "self", "is_delete": bson.M{"$ne": true}, "is_settle": bson.M{"$ne": true}}
	_, err := a.findRecord(ctx, "employees", filter)
	if err == nil {
		a.selfEmpSeen.Store(tid, struct{}{})
		return nil
	}
	if !errors.Is(err, docdb.ErrNoDocuments) {
		return err
	}
	a.selfMu.Lock()
	defer a.selfMu.Unlock()
	if _, err := a.findRecord(ctx, "employees", filter); err == nil {
		a.selfEmpSeen.Store(tid, struct{}{})
		return nil
	} else if !errors.Is(err, docdb.ErrNoDocuments) {
		return err
	}
	id := uuid.NewString()
	now := time.Now().UTC()
	r := Record{
		ID:           id,
		TenantID:     tid,
		Kind:         "employees",
		Code:         kinds["employees"] + "-" + strings.ToUpper(id[:8]),
		Name:         "Self",
		EmployeeType: "self",
		Notes:        "Company",
		Status:       "active",
		CreatedAt:    now,
		UpdatedAt:    now,
	}
	if _, err = a.col("employees").InsertOne(ctx, r); err != nil {
		return err
	}
	a.selfEmpSeen.Store(tid, struct{}{})
	a.indexRecords(r)
	a.changed(tid, "records", "")
	return nil
}

// ensureSelfEmployees backfills the built-in Self employee for existing companies at startup and removes any duplicates.
func (a *App) ensureSelfEmployees(ctx context.Context) {
	cur, err := a.col("employees").Find(ctx, bson.M{"e_type": "self", "is_delete": bson.M{"$ne": true}, "is_settle": bson.M{"$ne": true}}, options.Find().SetProjection(bson.M{"_id": 1, "tid": 1, "c_at": 1}))
	byTid := map[string][]Record{}
	if err == nil {
		var rows []Record
		if cur.All(ctx, &rows) == nil {
			for _, r := range rows {
				byTid[r.TenantID] = append(byTid[r.TenantID], r)
			}
		}
	}
	now := time.Now().UTC()
	for tid, list := range byTid {
		if len(list) >= 1 {
			a.selfEmpSeen.Store(tid, struct{}{})
		}
		if len(list) <= 1 {
			continue
		}
		slices.SortFunc(list, func(x, y Record) int { return x.CreatedAt.Compare(y.CreatedAt) })
		keepID := list[0].ID
		for _, dup := range list[1:] {
			for _, k := range []string{"works", "wages"} {
				_, _ = a.col(k).UpdateMany(ctx, bson.M{"tid": tid, "cus_id": dup.ID}, setFields(bson.M{"cus_id": keepID, "u_at": now}))
			}
			_, _ = a.col("employees").UpdateOne(ctx, bson.M{"_id": dup.ID, "tid": tid}, setFields(bson.M{"is_delete": true, "u_at": now}))
		}
		a.changed(tid, "records", "")
	}
	cCur, err := a.db.Collection("companies").Find(ctx, bson.M{}, options.Find().SetProjection(bson.M{"_id": 1}))
	if err != nil {
		return
	}
	var cos []Company
	if cCur.All(ctx, &cos) != nil {
		return
	}
	for _, co := range cos {
		if len(byTid[co.ID]) == 0 {
			_ = a.ensureSelfEmployee(ctx, co.ID)
		}
	}
}

// sameBook holds a document to its party's metal: an employee works in one metal only (except Self which represents the company); a customer joins the
// document's metal (partyIn).
func (a *App) sameBook(ctx context.Context, tid string, party Record, m Metal) error {
	if party.Kind == "customers" {
		if m == "" || slices.Contains(party.Metals, m) {
			return nil
		}
		return a.partyIn(ctx, tid, party.ID, m)
	}
	if isSelfEmployee(party) {
		return nil
	}
	if party.Metal != m {
		return businessError(party.Name + " works in " + string(party.Metal) + "; switch to " + string(party.Metal) + " in the header")
	}
	return nil
}

// partyIn puts a customer in a metal's book when a document of that metal is made for them. Customers are
// picked within one metal, so this matters for those found another way (a web order, the API).
func (a *App) partyIn(ctx context.Context, tid, id string, m Metal) error {
	if m == "" {
		return nil
	}
	_, err := a.col("customers").UpdateOne(ctx, bson.M{"_id": id, "tid": tid}, bson.M{"$addToSet": bson.M{"cs": metalBSON(m)}})
	return err
}

// singular names a kind in messages: "Customer saved".
// labelOf is a record's kind in words: an expense entry that came in is an Income.
func labelOf(r Record) string {
	if r.Kind == "expenses" && r.Direction == "income" {
		return "Income"
	}
	return singular[r.Kind]
}

var singular = map[string]string{"retail": "Retail invoice", "customers": "Customer", "products": "Product", "racks": "Rack", "invoices": "Invoice", "estimates": "Estimate", "payments": "Payment", "orders": "Order", "expenses": "Expense", "commodities": "Metal stock entry", "employees": "Employee", "works": "Work", "wages": "Work payment"}

// partyOf is the kind of party a record belongs to: work and work payments to employees, the rest to customers.
func partyOf(kind string) string {
	if kind == "works" || kind == "wages" {
		return "employees"
	}
	return "customers"
}

// partyWords names a party in messages: "Select an employee".
var partyWords = map[string]string{"customers": "a customer", "employees": "an employee"}

// labelTag is a product label's own ID (scan.ts labelCode *N): 4 to 12 capital letters and digits.
var labelTag = regexp.MustCompile(`^[A-Z0-9]{4,12}$`)

type businessError string

func (e businessError) Error() string { return string(e) }

// partyTypes: who a customer record is to the business (Record.PartyType); blank is both.
var partyTypes = []string{"", "customer", "vendor", "both"}

func operationError(c *gin.Context, err error) {
	var b businessError
	if errors.As(err, &b) {
		fail(c, 422, string(b))
	} else {
		dbError(c, err)
	}
}
func scope(c *gin.Context) bson.M {
	return bson.M{"tid": tenant(c), "is_delete": bson.M{"$ne": true}, "is_settle": bson.M{"$ne": true}}
}

// getRecord finds a live record: deleted and settled ones cannot be edited, posted against or linked to.
func (a *App) getRecord(ctx context.Context, tid, kind, id string) (Record, error) {
	return a.findRecord(ctx, kind, bson.M{"_id": id, "tid": tid, "is_delete": bson.M{"$ne": true}, "is_settle": bson.M{"$ne": true}})
}
func (a *App) listRecords(c *gin.Context) {
	if _, ok := kinds[c.Param("kind")]; !ok {
		fail(c, 404, "Unknown module")
		return
	}
	if !requireRead(c, c.Param("kind")) {
		return
	}
	if c.Param("kind") == "employees" && c.Query("after") == "" && c.Query("since") == "" && c.Query("q") == "" {
		_ = a.ensureSelfEmployee(c.Request.Context(), tenant(c))
	}
	filter := scope(c)
	q := strings.TrimSpace(c.Query("q"))
	if len(q) > 100 {
		fail(c, 400, "Search is too long")
		return
	}
	if q != "" {
		or, err := a.textFilter(c.Request.Context(), tenant(c), q)
		if err != nil {
			dbError(c, err)
			return
		}
		filter["$or"] = or
	}
	page, _ := strconv.ParseInt(c.DefaultQuery("page", "1"), 10, 64)
	// 15 a page unless the request asks for more (defaultLimit); the app asks for 2000 and follows next.
	limit, _ := strconv.ParseInt(c.DefaultQuery("limit", strconv.Itoa(defaultLimit)), 10, 64)
	kind := c.Param("kind")
	// since: what changed after the app's last load of this list (its reply's cursor), see changedSince.
	if since, delta := c.GetQuery("since"); delta && q == "" {
		a.changedSince(c, kind, since)
		return
	}
	// after: where the page before ended (its reply's next), blank for the first. The app loads whole lists so:
	// a page starts where the last one ended, never stepping over the records before it, and needs no count.
	if after, keyset := c.GetQuery("after"); keyset {
		if limit < 1 || limit > maxKeysetPage {
			fail(c, 400, fmt.Sprintf("Limit must be 1–%d", maxKeysetPage))
			return
		}
		if after == "" && q == "" && a.heldFirstPage(c, kind, filter, limit) {
			return
		}
		if !a.takeSeat(c) {
			return
		}
		leave := sync.OnceFunc(a.leaveSeat) // the seat covers the reading, not the sending
		defer leave()
		// Taken before the read, so a save that lands while the pages load comes again in the first delta.
		cursor := syncCursor(time.Now())
		rows, next, err := a.pageAfter(c.Request.Context(), kind, filter, after, limit)
		if err != nil {
			operationError(c, err)
			return
		}
		a.withNames(c.Request.Context(), rows)
		leave()
		c.JSON(200, gin.H{"message": fmt.Sprintf("%d %s found", len(rows), kind), "data": rows, "next": next, "limit": limit, "cursor": cursor})
		return
	}
	if page < 1 || page > 500 || limit < 1 || limit > 200 {
		fail(c, 400, "Page must be 1–500 and limit 1–200")
		return
	}
	if page == 1 && q == "" && a.heldPagedPage(c, kind, filter, page, limit) {
		return
	}
	if !a.takeSeat(c) {
		return
	}
	leave := sync.OnceFunc(a.leaveSeat)
	defer leave()
	rows, err := a.findRecords(c.Request.Context(), kind, filter, options.Find().SetSort(bson.D{{Key: "c_at", Value: -1}, {Key: "_id", Value: 1}}).SetSkip((page-1)*limit).SetLimit(limit))
	if err != nil {
		dbError(c, err)
		return
	}
	a.withNames(c.Request.Context(), rows)
	// Only a full page can have more after it; a short one is the end of the list, so its total needs no count.
	total := (page-1)*limit + int64(len(rows))
	if int64(len(rows)) == limit {
		if total, err = a.col(kind).CountDocuments(c.Request.Context(), filter); err != nil {
			dbError(c, err)
			return
		}
	}
	leave()
	c.JSON(200, gin.H{"message": fmt.Sprintf("%d %s found", total, kind), "data": rows, "total": total, "page": page, "limit": limit})
}

// maxKeysetPage is the most records one keyset page holds. The app loads whole lists, and from far away (a phone in
// India on a server in Europe) every page in turn costs a round trip, so a list of a few thousand comes in one.
const maxKeysetPage = 2000

// Delta loads. The app keeps every list in memory; after a save, a live update from another device or a reconnect it
// used to load them all again, every record of every kind, for each open tab. Now it asks each list only for what
// changed since its last load: every save stamps u_at (a balance or stock moved by a bill too), deletes and
// settlements included, and the (tid, u_at) index finds those at once.
//
// syncOverlap goes back before the time a load started, so a save whose transaction began before that time and
// committed after it still comes in the next delta (a request lasts at most 12 s, see requestGuard); records it
// sends twice are replaced by themselves. Past maxDelta, the app loads the list whole instead.
const (
	syncOverlap = 30 * time.Second
	maxDelta    = 1000
)

// syncCursor is where the next delta starts, for a load that began at t: Unix milliseconds.
func syncCursor(t time.Time) int64 { return t.Add(-syncOverlap).UnixMilli() }

// changedSince answers ?since=<cursor>: the live records of the kind changed at or after it (data, with their
// names), the IDs of those deleted or settled since (gone), and the cursor of the next delta; or {full: true} when
// more changed than a delta holds (a restore, a bulk edit), and the app reloads the list.
func (a *App) changedSince(c *gin.Context, kind, since string) {
	ms, err := strconv.ParseInt(since, 10, 64)
	if err != nil || ms <= 0 {
		fail(c, 400, "This list position is not valid; reload the page")
		return
	}
	cursor := syncCursor(time.Now())
	ctx := c.Request.Context()
	rows, err := a.findRecords(ctx, kind, bson.M{"tid": tenant(c), "u_at": bson.M{"$gte": time.UnixMilli(ms).UTC()}}, options.Find().SetSort(bson.D{{Key: "u_at", Value: 1}}).SetLimit(maxDelta+1))
	if err != nil {
		dbError(c, err)
		return
	}
	if len(rows) > maxDelta {
		c.JSON(200, gin.H{"message": "Reload the list", "full": true, "data": []Record{}, "cursor": cursor})
		return
	}
	live, gone := make([]Record, 0, len(rows)), []string{}
	for _, r := range rows {
		if r.IsDelete || r.IsSettle {
			gone = append(gone, r.ID)
		} else {
			live = append(live, r)
		}
	}
	a.withNames(ctx, live)
	c.JSON(200, gin.H{"message": fmt.Sprintf("%d %s changed", len(live)+len(gone), kind), "data": live, "gone": gone, "cursor": cursor})
}

// recordsByID reads live records of one kind in one query; a missing ID is simply not in the map.
func (a *App) recordsByID(ctx context.Context, tid, kind string, ids []string) (map[string]Record, error) {
	found := map[string]Record{}
	if len(ids) == 0 {
		return found, nil
	}
	rows, err := a.findRecords(ctx, kind, bson.M{"_id": bson.M{"$in": ids}, "tid": tid, "is_delete": bson.M{"$ne": true}, "is_settle": bson.M{"$ne": true}})
	if err != nil {
		return nil, err
	}
	for _, r := range rows {
		found[r.ID] = r
	}
	return found, nil
}

// textMatch finds records holding q in their own fields; textFilter adds the names of what they point at.
func textMatch(q string) bson.A {
	pattern := bson.M{"$regex": regexp.QuoteMeta(q), "$options": "i"}
	out := bson.A{}
	for _, field := range []string{"name", "code", "phones", "bus_n", "hsn", "qr", "cat", "grp", "email", "gstin", "uname", "addr", "city", "purity"} {
		out = append(out, bson.M{field: pattern})
	}
	return out
}

// Monetary values are integer paise; weights are integer milligrams; touch,
// wastage and tax are integer hundredths of a percent (9160 = 91.60%).
const maxMoney int64 = 1000000000000
const maxWeight int64 = 100000000000

func abs(v int64) int64 { return max(v, -v) }
func validateRecord(r Record) error {
	if len(r.Name) > 160 || len(r.BusinessName) > 160 || len(r.Code) > 50 || len(r.Notes) > 2000 || len(r.Address) > 500 || len(r.City) > 80 || len(r.State) > 80 || len(r.GSTIN) > 30 || len(r.Category) > 80 || len(r.Group) > 240 || len(r.Purity) > 20 || len(r.Method) > 40 || len(r.HSN) > 20 || len(r.QRCode) > 100 || len(r.Phones) > 10 || len(r.Images) > 8 || len(r.Stocks) > 100 || len(r.StockGroups) > 30 || len(r.RackItems) > 200 {
		return businessError("One or more fields are too long")
	}
	for _, phone := range r.Phones {
		if !validPhone(phone) {
			return businessError("Each phone number needs 7–15 digits; use only digits, spaces, +, - and brackets")
		}
	}
	// Every customer has a number to reach them by (2026-11-16, for safety). Older customers without one
	// keep it until they are next edited; that edit asks for it.
	if r.Kind == "customers" && len(r.Phones) == 0 {
		return businessError(phoneRequired)
	}
	if !validGSTIN(r.GSTIN) {
		return businessError("GSTIN must be 15 characters, like 24ABCDE1234F1Z5")
	}
	if r.Username != "" && !usernamePattern.MatchString(r.Username) {
		return businessError(usernameRule)
	}
	if !validHSN(r.HSN) {
		return businessError("HSN code must be 4–8 digits")
	}
	if r.Email != "" && !validEmail(r.Email) {
		return businessError("Enter a valid email with a supported domain (Gmail, Yahoo, Microsoft, anxme.in)")
	}
	for _, v := range []int64{r.AmountPaise, r.RatePaise, r.SaleRatePaise, r.PurchaseRatePaise, r.ProfitSaleRatePaise, r.ProfitPurchaseRatePaise, r.CreditLimitPaise, r.DebitLimitPaise} {
		if v < 0 || v > maxMoney {
			return businessError("Amounts and rates are outside the supported range")
		}
	}
	if len(r.CreditFineMg) > 20 || len(r.DebitFineMg) > 20 {
		return businessError("Fine limits are kept for up to 20 metals")
	}
	for _, by := range []map[string]int64{r.CreditFineMg, r.DebitFineMg} {
		for m, v := range by {
			if len(m) > 40 || v < 0 || v > maxWeight {
				return businessError("Fine limits cannot be negative or past the supported weight")
			}
		}
	}
	if r.WeightMg < 0 || r.WeightMg > maxWeight || r.BoxWeightMg < 0 || r.BoxWeightMg > maxWeight || r.MinStockMg < 0 || r.MinStockMg > maxWeight || abs(r.OpeningPaise) > maxMoney || abs(r.OpeningFineGoldMg) > maxWeight || abs(r.OpeningFineSilverMg) > maxWeight {
		return businessError("Weights and opening balances are outside the supported range")
	}
	for _, v := range []int64{r.TaxBps, r.SaleWastageBps, r.PurchaseWastageBps, r.ProfitSaleWastageBps, r.ProfitPurchaseWastageBps, r.MinTouchBps, r.MaxTouchBps} {
		if v < 0 || v > 10000 {
			return businessError("Tax, wastage and touch must be between 0 and 100 percent")
		}
	}
	// Touch 0 is an imitation metal's stock; purityRules holds each metal to its own.
	touches := map[int64]bool{}
	for _, s := range r.Stocks {
		if s.TouchBps < 0 || s.TouchBps > 10000 || s.WeightMg < 0 || s.WeightMg > maxWeight || s.Pieces < 0 || s.Pieces > 1000000 || touches[s.TouchBps] {
			return businessError("Each stock line needs a different touch of 0.01–100% and a valid weight")
		}
		touches[s.TouchBps] = true
	}
	for _, g := range r.StockGroups {
		if strings.TrimSpace(g.Name) == "" || len(g.Name) > 80 || g.MinTouchBps < 0 || g.MaxTouchBps < 1 || g.MaxTouchBps > 10000 || g.MinTouchBps > g.MaxTouchBps || g.MinStockMg < 0 || g.MinStockMg > maxWeight {
			return businessError("Each stock group needs a name, a touch range from low to high within 0–100% and a valid minimum")
		}
	}
	for _, item := range r.RackItems {
		if item.TouchBps < 0 || item.TouchBps > 10000 || item.WeightMg < 0 || item.WeightMg > maxWeight || item.Pieces < 0 || item.Pieces > 1000000 || item.WeightMg+item.Pieces == 0 {
			return businessError("Each rack line needs a touch of 0.01–100% and a weight")
		}
	}
	if slices.Contains([]string{"customers", "products", "racks", "expenses", "commodities", "employees", "works"}, r.Kind) && len(r.Name) < 2 {
		return businessError("A name or description of at least 2 characters is required")
	}
	// Which metals exist is the company's (checkMetal); here only that one is chosen.
	if slices.Contains(metalKinds, r.Kind) && r.Metal == "" {
		return businessError("Select a metal")
	}
	if len(r.OpeningFine) > 30 || len(r.OpeningAmounts) > 30 || len(r.Metals) > 30 {
		return businessError("Too many metals in the opening balance")
	}
	for m, mg := range r.OpeningFine {
		if !validMetalName(m) || abs(mg) > maxWeight {
			return businessError("Opening balances are outside the supported range")
		}
	}
	for m, paise := range r.OpeningAmounts {
		if !validMetalName(m) || abs(paise) > maxMoney {
			return businessError("Opening balances are outside the supported range")
		}
	}
	if r.Kind == "commodities" && r.Direction != "check" && (r.WeightMg <= 0 || (r.Direction != "in" && r.Direction != "out")) {
		return businessError("Choose add or remove, and a weight greater than zero")
	}
	if r.Kind == "expenses" && r.AmountPaise <= 0 {
		return businessError("Amount must be greater than zero")
	}
	if r.Kind == "wages" && (r.AmountPaise < 0 || abs(r.FineMg) > maxWeight || (r.AmountPaise == 0 && r.FineMg == 0)) {
		return businessError("Enter an amount or a weight")
	}
	// Expenses & Incomes: an entry is money spent (Direction "", or "expense") or money that came in ("income").
	if r.Kind == "expenses" && r.Direction != "" && r.Direction != "income" {
		return businessError("Choose expense or income")
	}
	if r.Kind == "wages" && !slices.Contains(payMethods, r.Method) {
		return businessError("Choose how it was paid")
	}
	for _, s := range []string{r.Date, r.DueDate} {
		if s != "" {
			if _, err := time.Parse("2006-01-02", s); err != nil {
				return businessError("Dates must use YYYY-MM-DD")
			}
		}
	}
	return nil
}
func touchLabel(bps int64) string { return strconv.FormatFloat(float64(bps)/100, 'f', -1, 64) + "%" }

// lowPlaces cleans an order line's LowFor: trimmed, blanks and repeats dropped; up to 50 places of up to 64 characters.
func lowPlaces(places []string) ([]string, error) {
	var out []string
	for _, p := range places {
		if p = strings.TrimSpace(p); p != "" && !slices.Contains(out, p) {
			out = append(out, p)
		}
	}
	if len(out) > 50 || slices.ContainsFunc(out, func(p string) bool { return len(p) > 64 }) {
		return nil, businessError("A line was ordered for too many low stock rows")
	}
	return out, nil
}

// cleanList trims entries and drops blanks, e.g. phone numbers typed with spare commas.
func cleanList(values []string) []string {
	out := []string{}
	for _, v := range values {
		if v = strings.TrimSpace(v); v != "" {
			out = append(out, v)
		}
	}
	return out
}

// sumBags totals a line's bags (count × bag weight per row); priceLine deducts the total bag
// weight from the line's weight. A line without bags has no bag weight.
func sumBags(line *Line) error {
	if len(line.Bags) > 100 {
		return businessError("A line can have up to 100 bag rows")
	}
	line.BagCount, line.BagWeightMg = 0, 0
	for _, b := range line.Bags {
		if b.Count < 1 || b.Count > 10000 || b.BagWeightMg < 0 || b.BagWeightMg > maxWeight/10000 {
			return businessError("Each bag row needs 1–10,000 bags and a valid bag weight")
		}
		line.BagCount += b.Count
		line.BagWeightMg += b.Count * b.BagWeightMg
	}
	return nil
}

// priceLine fills a line from its product and the entered weight, bags, wastage and labour rate
// (per kg of net weight, or per piece), or the rates of a With Tax or retail line (see Line);
// the API always works out net weight, fine, amount and tax itself. An imitation metal's line has no
// touch, wastage or fine, and may be counted in pieces alone.
func priceLine(line *Line, p Record, imitation bool, step, gStep int64) error {
	hsn, gst := line.HSN, line.TaxBps
	if p.ID != "" {
		line.Description, line.HSN, line.Metal, line.TaxBps = p.Name, p.HSN, p.Metal, p.TaxBps
	} else {
		if strings.TrimSpace(line.Description) == "" {
			line.Description = "Custom Item"
		}
		line.Description = titleWords(line.Description)
	}
	normalizeRate(&line.RatePaise, &line.RateMilli)
	normalizeRate(&line.FineRatePaise, &line.FineRateMilli)
	rm := rateMilliOf(line.RatePaise, line.RateMilli)
	fm := rateMilliOf(line.FineRatePaise, line.FineRateMilli)
	if line.WastageBps < 0 || line.WastageBps > 10000 || rm < 0 || rm > maxMoney*10 || fm < 0 || fm > maxMoney*10 || line.Pieces < 0 || line.Pieces > 1000000 {
		return businessError("Wastage, rate and pieces are outside the supported range")
	}
	if imitation {
		if line.RateType == "retail" {
			return businessError(string(line.Metal) + " has no touch, so it has no retail lines; use a sales invoice")
		}
		line.TouchBps, line.WastageBps, line.StockTouchBps = 0, 0, 0
	}
	line.NetWeightMg = line.WeightMg - line.BagWeightMg
	if line.NetWeightMg < 0 || (line.NetWeightMg == 0 && (!imitation || line.Pieces < 1)) {
		return businessError("Net weight must be more than zero; check the bags and bag weight")
	}
	line.FineMg = rawFine(*line)
	if line.RateType != "retail" {
		line.FineRatePaise, line.FineRateMilli, line.RetailUnit = 0, 0, ""
	}
	units, per := roundFine(line.NetWeightMg, step), int64(1000000) // rate is per kg; weight is in mg
	switch line.RateType {
	case "piece":
		if line.Pieces < 1 {
			return businessError("Enter the number of pieces for a per-piece rate")
		}
		units, per = line.Pieces, 1
	case "qty":
		if !validHSN(hsn) || gst < 0 || gst > 10000 {
			return businessError("HSN code must be 4–8 digits, and GST between 0 and 100 percent")
		}
		line.HSN, line.TaxBps, line.FineMg, per = hsn, gst, 0, 1000
		units = roundFine(line.NetWeightMg, gStep)
		if imitation && line.NetWeightMg == 0 { // a metal counted in pieces (General): its rate is a piece's
			units, per = line.Pieces, 1
		}
	case "retail":
		line.FineMg = 0
		return priceRetail(line, gStep)
	default:
		line.RateType, line.Pieces = "weight", max(line.Pieces, 0)
	}
	if rm > 0 && float64(units)*float64(rm)/float64(per*10) > float64(maxMoney) {
		return businessError("Line total exceeds the supported amount")
	}
	line.AmountPaise = (units*rm + per*5) / (per * 10)
	return nil
}

// rawFine is a line's fine to the milligram: net weight × (touch + wastage). With Tax and retail lines are priced in
// rupees and hold none, and an imitation metal's line has no touch. priceLines rounds it to the metal's decimals.
func rawFine(l Line) int64 {
	if l.RateType == "qty" || l.RateType == "retail" {
		return 0
	}
	return (l.NetWeightMg*(l.TouchBps+l.WastageBps) + 5000) / 10000
}

// retailRateMilli is what one gram of a retail line costs before labour: fine rate × (touch + wastage), in thousandths of ₹.
func retailRateMilli(l Line) int64 {
	return (rateMilliOf(l.FineRatePaise, l.FineRateMilli)*(l.TouchBps+l.WastageBps) + 5000) / 10000
}

// retailRate is retailRateMilli rounded to paise.
func retailRate(l Line) int64 {
	return (retailRateMilli(l) + 5) / 10
}

// shareDiscount spreads a bill's discount over its lines by their amounts, the last line taking the
// rounding, so tax falls on what is left. float64 holds the product, which can pass int64; it is
// rounded to a paisa like the app's own sum.
func shareDiscount(lines []Line, discount, subtotal int64) {
	left := discount
	for i := range lines {
		share := left
		if i < len(lines)-1 {
			share = int64(math.Round(float64(lines[i].AmountPaise) * float64(discount) / float64(max(subtotal, 1))))
		}
		lines[i].DiscountPaise = min(share, lines[i].AmountPaise)
		left -= share
	}
}

// interState says the party is outside the company's state, so a bill charges IGST instead of CGST
// and SGST. A GSTIN starts with its state's code, which decides when both have one; otherwise the
// state names do, and a party without a state counts as local.
func interState(company Company, party Record) bool {
	if len(company.GSTIN) == 15 && len(party.GSTIN) == 15 {
		return company.GSTIN[:2] != party.GSTIN[:2]
	}
	return company.State != "" && party.State != "" && !strings.EqualFold(company.State, party.State)
}
func (a *App) priceLines(ctx context.Context, tid string, r *Record) error {
	if len(r.Lines) < 1 || len(r.Lines) > 100 {
		return businessError("Add between 1 and 100 product lines")
	}
	var company Company
	if err := a.readCompany(ctx, tid, &company); err != nil {
		return err
	}
	// A retail bill (its own table) has no customer: a counter sale, taxed within the state (CGST + SGST).
	var party Record
	if r.Kind != "retail" {
		var err error
		if party, err = a.getRecord(ctx, tid, "customers", r.CustomerID); err != nil {
			return businessError("Select a customer from this company")
		}
	}
	// A business under the composition scheme, or not registered, charges no GST: what it sells goes without tax
	// (its purchases still carry their seller's).
	gst := gstOf(company)
	if gst.taxFree() && (r.Kind == "retail" || ((r.Kind == "invoices" || r.Kind == "estimates") && (typeOf(r.Type) == "sales" || typeOf(r.Type) == "sales_return"))) {
		r.NoTax = true
	}
	r.IGST = !r.NoTax && r.Kind != "retail" && interState(company, party)
	s := settingsOf(company)
	imitation, step, gStep := isImitation(s, r.Metal), fineStep(s, r.Metal), gramStep(s, r.Metal)
	if imitation && r.Type == "retail" {
		return businessError(string(r.Metal) + " has no touch, so it has no retail invoices; use a sales invoice")
	}
	// One query for all of a bill's products and racks, not one for each of up to 100 lines inside a transaction.
	productIDs, rackIDs := make([]string, 0, len(r.Lines)), make([]string, 0, len(r.Lines))
	for _, line := range r.Lines {
		if line.ProductID != "" {
			productIDs = append(productIDs, line.ProductID)
		}
		if line.RackID != "" {
			rackIDs = append(rackIDs, line.RackID)
		}
	}
	products, err := a.recordsByID(ctx, tid, "products", productIDs)
	if err != nil {
		return err
	}
	racks, err := a.recordsByID(ctx, tid, "racks", rackIDs)
	if err != nil {
		return err
	}
	var subtotal int64
	for i := range r.Lines {
		line := &r.Lines[i]
		if err := sumBags(line); err != nil {
			return err
		}
		if imitation {
			if line.WeightMg < 0 || line.WeightMg > maxWeight || line.WeightMg+line.Pieces == 0 {
				return businessError("Each line needs a weight or pieces")
			}
			line.TouchBps = 0
		} else if line.WeightMg < 1 || line.WeightMg > maxWeight || line.TouchBps < 1 || line.TouchBps > 10000 {
			return businessError("Each line needs a weight and a touch of 0.01–100%")
		}
		p, known := products[line.ProductID]
		if known {
			if p.Metal != r.Metal {
				return businessError("Every product on a " + string(r.Metal) + " document must be " + string(r.Metal) + "; " + p.Name + " is " + string(p.Metal))
			}
		} else {
			line.ProductID = ""
			line.Metal = r.Metal
			line.StockTouchBps = 0
			line.RackID = ""
			p = Record{Metal: r.Metal}
		}
		// An order's line may carry the name the party knows the product by and a comment for them; other documents none.
		line.Label, line.Note = strings.Join(strings.Fields(line.Label), " "), strings.TrimSpace(line.Note)
		if r.Kind != "orders" || strings.EqualFold(line.Label, p.Name) {
			line.Label = ""
		}
		if r.Kind != "orders" {
			line.Note = ""
		}
		if len(line.Label) > 120 || len(line.Note) > 300 || strings.Count(line.Note, "\n") > 5 {
			return businessError("A line's name for the party is up to 120 characters, and its comment up to 300 on up to 6 lines")
		}
		// An order's line may ask for a touch range (touch up to TouchToBps) and remember the low stock rows it was made for.
		if r.Kind != "orders" || imitation || line.TouchToBps == line.TouchBps {
			line.TouchToBps = 0
		}
		if line.TouchToBps != 0 && (line.TouchToBps < line.TouchBps || line.TouchToBps > 10000) {
			return businessError("A touch range runs from the line's touch up to at most 100%")
		}
		if r.Kind != "orders" {
			line.LowFor = nil
		}
		if line.LowFor, err = lowPlaces(line.LowFor); err != nil {
			return err
		}
		// A label scanned twice is one piece on the bill twice: each label's tag goes on a document once.
		if line.Tag = strings.ToUpper(strings.TrimSpace(line.Tag)); line.Tag != "" {
			if !labelTag.MatchString(line.Tag) || line.ProductID == "" {
				line.Tag = ""
			}
		}
		var cleanTags []string
		for _, rawTag := range line.Tags {
			t := strings.ToUpper(strings.TrimSpace(rawTag))
			if t != "" && labelTag.MatchString(t) && line.ProductID != "" && t != line.Tag && !slices.Contains(cleanTags, t) {
				cleanTags = append(cleanTags, t)
			}
		}
		line.Tags = cleanTags
		for j := range i {
			if line.Tag != "" && (r.Lines[j].Tag == line.Tag || slices.Contains(r.Lines[j].Tags, line.Tag)) {
				return businessError("The label " + line.Tag + " of " + p.Name + " is on this bill twice; remove one of its lines")
			}
			for _, t := range line.Tags {
				if r.Lines[j].Tag == t || slices.Contains(r.Lines[j].Tags, t) {
					return businessError("The label " + t + " of " + p.Name + " is on this bill twice; remove one of its lines")
				}
			}
		}
		line.RangeID = strings.TrimSpace(line.RangeID)
		if len(line.RangeID) > 64 || line.ProductID == "" || (r.Kind != "invoices" && r.Kind != "retail" && r.Kind != "estimates") {
			line.RangeID = ""
			line.RangeRemoveCount = 0
		}
		if line.RangeRemoveCount < 0 {
			line.RangeRemoveCount = 0
		} else if line.RangeRemoveCount > 10000 {
			return businessError("Range removal count is too large")
		}
		if line.RangeRemoveCount == 0 {
			line.RangeID = ""
		}
		// A metal without touch (General) has no retail lines (fine rate × touch + wastage): its retail bills take
		// lines by weight or by piece, priced as on any other bill.
		retailLine := line.RateType == "retail" || (imitation && r.Type == "retail" && (line.RateType == "weight" || line.RateType == "piece"))
		if (r.Type == "retail") != retailLine {
			return businessError("A retail invoice takes retail lines, and only a retail invoice does")
		}
		if r.NoTax && line.RateType == "qty" {
			return businessError("A without-tax bill cannot hold With Tax lines")
		}
		if err = priceLine(line, p, imitation, step, gStep); err != nil {
			return err
		}
		// The fine kept is the one the bill shows: to the metal's decimals, so its lines add up to its total and the
		// party's balance moves by what they see.
		line.FineMg = roundFine(line.FineMg, step)
		if line.StockTouchBps < 0 || line.StockTouchBps > 10000 {
			return businessError("Stock purity must be between 0.01 and 100%")
		}
		if line.StockTouchBps == line.TouchBps {
			line.StockTouchBps = 0
		}
		line.RackName = ""
		if line.RackID != "" {
			rack, known := racks[line.RackID]
			if !known {
				return businessError("A selected rack is unavailable")
			}
			if rack.Metal != r.Metal {
				return businessError("Rack " + rack.Name + " holds " + string(rack.Metal) + ", not " + string(r.Metal))
			}
			line.RackName = rack.Name
		}
		if subtotal += line.AmountPaise; subtotal > maxMoney {
			return businessError("Invoice total is too large")
		}
	}
	if r.Type != "retail" {
		r.DiscountPaise = 0
	}
	if r.DiscountPaise < 0 || r.DiscountPaise > subtotal {
		return businessError("The discount cannot be more than the bill")
	}
	shareDiscount(r.Lines, r.DiscountPaise, subtotal)
	total := subtotal - r.DiscountPaise
	for i := range r.Lines {
		line := &r.Lines[i]
		taxable := line.AmountPaise - line.DiscountPaise
		if line.ProductID != "" && line.RateType != "qty" {
			line.TaxBps = gst.slabFor(*line, products[line.ProductID].TaxByPrice, taxable)
		}
		switch {
		case r.NoTax:
			line.TaxBps, line.TaxPaise = 0, 0
		case r.IGST:
			line.TaxPaise = (taxable*line.TaxBps + 5000) / 10000
		default:
			// Inside the state, CGST and SGST are each half the slab, in equal rupees.
			line.TaxPaise = 2 * ((taxable*line.TaxBps + 10000) / 20000)
		}
		total += line.TaxPaise
	}
	if total > maxMoney {
		return businessError("Invoice total is too large")
	}
	// A fine-only bill (rate 0) is valid: the party owes metal, not money.
	r.TaxBps = 0
	r.AmountPaise = total
	return nil
}
func (a *App) validImages(ctx context.Context, tid string, ids []string) error {
	if len(ids) == 0 {
		return nil
	}
	n, err := a.files.Collection("images").CountDocuments(ctx, bson.M{"_id": bson.M{"$in": ids}, "tid": tid})
	if err != nil {
		return err
	}
	if int(n) != len(ids) || len(slices.Compact(slices.Sorted(slices.Values(ids)))) != len(ids) {
		return businessError("An image is missing; upload it again")
	}
	return nil
}
func sortStocks(stocks []Stock) []Stock {
	stocks = slices.DeleteFunc(stocks, func(s Stock) bool { return s.WeightMg == 0 && s.Pieces == 0 })
	slices.SortFunc(stocks, func(a, b Stock) int { return cmp.Compare(a.TouchBps, b.TouchBps) })
	return stocks
}

// cleanGroups gives product stock group names capital first letters and gives new groups an ID.
func cleanGroups(groups []StockGroup) []StockGroup {
	for i := range groups {
		groups[i].Name = titleWords(groups[i].Name)
		if groups[i].ID == "" {
			groups[i].ID = uuid.NewString()
		}
	}
	return groups
}

// mergeRack joins a rack's lines of one product and touch, and dates each: a line keeps its added
// date unless weight or pieces were added to it, and its used date unless they changed.
func mergeRack(before, items []RackItem) []RackItem {
	now := time.Now().UTC().Truncate(time.Millisecond)
	same := func(x RackItem) func(RackItem) bool {
		return func(y RackItem) bool { return x.ProductID == y.ProductID && x.TouchBps == y.TouchBps }
	}
	out := []RackItem{}
	for _, item := range items {
		if i := slices.IndexFunc(out, same(item)); i >= 0 {
			out[i].WeightMg += item.WeightMg
			out[i].Pieces += item.Pieces
		} else {
			out = append(out, item)
		}
	}
	for i := range out {
		out[i].AddedAt, out[i].UsedAt = now, now
		if j := slices.IndexFunc(before, same(out[i])); j >= 0 {
			if out[i].WeightMg <= before[j].WeightMg && out[i].Pieces <= before[j].Pieces {
				out[i].AddedAt = before[j].AddedAt
			}
			if out[i].WeightMg == before[j].WeightMg && out[i].Pieces == before[j].Pieces {
				out[i].UsedAt = before[j].UsedAt
			}
		}
	}
	return out
}

// fillRack checks each rack line's product is of the rack's metal, copies its name and totals the rack weight.
func (a *App) fillRack(ctx context.Context, tid string, r *Record) error {
	r.WeightMg = 0
	for i := range r.RackItems {
		p, err := a.getRecord(ctx, tid, "products", r.RackItems[i].ProductID)
		if err != nil {
			return businessError("A product on this rack is unavailable")
		}
		if p.Metal != r.Metal {
			return businessError(p.Name + " is " + string(p.Metal) + "; rack " + r.Name + " holds " + string(r.Metal) + " only")
		}
		r.RackItems[i].ProductName = p.Name
		r.WeightMg += r.RackItems[i].WeightMg
	}
	if r.WeightMg > maxWeight {
		return businessError("Rack weight is outside the supported range")
	}
	return nil
}
func (a *App) createRecord(c *gin.Context) {
	kind := c.Param("kind")
	prefix, known := kinds[kind]
	if !known {
		fail(c, 404, "Unknown module")
		return
	}
	if !requireWrite(c, kind) {
		return
	}
	var r Record
	if err := c.ShouldBindJSON(&r); err != nil {
		badBody(c, "Invalid record", err)
		return
	}
	var extra []Record
	r.ID = uuid.NewString()
	r.TenantID = tenant(c)
	r.Kind = kind
	r.IsDelete = false
	r.DeletedAt = nil
	r.DeletedBy = ""
	r.PaidPaise = 0
	r.ConvertedID = ""
	r.Comments = nil
	r.Pays = nil // a retail bill's payments come only through payRetail
	r.Balance = nil
	r.IGST, r.BookMg = false, 0
	r.AESTo, r.AESName, r.AESAt, r.AESConv = "", "", time.Time{}, ""
	r.IsSettle, r.SettleID, r.SettledDocs = false, "", 0
	r.ClosingPaise, r.ClosingFineGoldMg, r.ClosingFineSilverMg, r.ClosingFine, r.ClosingAmounts = 0, 0, 0, nil, nil
	r.Username, r.AESNo = strings.ToLower(strings.TrimSpace(r.Username)), ""
	r.Marginers = nil     // saved only by saveMarginers
	r.EmployeeCosts = nil // saved only by saveEmployeeCosts
	r.Processes = nil     // changed only through process.go
	r.ReminderID = ""     // set only by a payment marked on a reminder
	r.Remind = r.Remind && kind == "orders"
	if kind != "works" {
		r.ProcessID, r.ProcessProduct = "", ""
	}
	if kind != "customers" {
		r.OpeningAmounts = nil
	} else {
		// A customer's opening amount is per metal; OpeningPaise is their sum.
		r.OpeningAmounts = nonZero(r.OpeningAmounts)
		r.OpeningPaise = sumAmounts(r.OpeningAmounts)
		r.ClosingAmounts = maps.Clone(r.OpeningAmounts)
	}
	if kind == "customers" || kind == "employees" {
		r.ClosingPaise, r.ClosingFineGoldMg, r.ClosingFineSilverMg, r.ClosingFine = r.OpeningPaise, r.OpeningFineGoldMg, r.OpeningFineSilverMg, maps.Clone(r.OpeningFine)
	} else {
		r.OpeningFine = nil
	}
	if kind != "employees" {
		r.TemplateIDs, r.EmployeeType, r.AffInvoiceBps, r.AffWorks = nil, "", 0, nil
	}
	// The partner a bill or work names; the commission and a commission entry's source are the API's own.
	if !slices.Contains(affiliateKinds, kind) {
		r.AffiliateID, r.AffiliateBps = "", 0
	}
	r.AffiliatePaise, r.AffSource = 0, ""
	if kind != "works" {
		r.TemplateID, r.PieceRows, r.WorkItems, r.RemoveStock = "", nil, nil, false
	}
	if kind != "customers" {
		r.Username, r.AESOk, r.PartyType = "", "", ""
	} else if !slices.Contains(partyTypes, r.PartyType) {
		fail(c, 400, "Choose customer, vendor or both")
		return
	} else if r.PartyType == "both" {
		r.PartyType = "" // blank is both, as for customers saved before
	}
	if kind == "invoices" {
		r.Type = typeOf(r.Type)
		if _, ok := invoiceSign[r.Type]; !ok {
			fail(c, 400, "Choose sales, retail, purchase, sales return or purchase return")
			return
		}
	} else if kind == "estimates" {
		r.Type = typeOf(r.Type)
		if r.Type == "retail" || invoiceSign[r.Type] == 0 {
			fail(c, 400, "Choose sales, purchase, sales return or purchase return")
			return
		}
	} else if kind == "orders" {
		r.Type = orderType(r.Type)
	} else if kind == "retail" {
		r.Type = "retail"
		if e := cleanRetail(&r); e != nil {
			operationError(c, e)
			return
		}
	} else if kind != "works" {
		r.Type = ""
	}
	if kind != "works" {
		r.ReturnMg, r.NetMg = 0, 0
	}
	if kind != "invoices" && kind != "retail" && kind != "estimates" {
		r.NoTax = false
		if kind != "retail" {
			r.DiscountPaise = 0
		}
	} else if kind != "retail" {
		r.DiscountPaise = 0
	}
	// A new form starts with every field's default (GST 3%, Bank transfer); only the kinds that use them keep them.
	if kind != "products" {
		r.TaxBps, r.TaxByPrice = 0, false
	}
	if kind != "payments" && kind != "expenses" && kind != "wages" {
		r.Method = ""
	}
	if !slices.Contains(metalKinds, kind) {
		r.Metal = ""
	}
	if kind != "customers" {
		r.Metals = nil
		if kind != "retail" { // a retail bill keeps its buyer's city
			r.City = ""
		}
	} else {
		r.Metals = slices.Compact(slices.Sorted(slices.Values(r.Metals))) // the metal the form is in
	}
	r.Name, r.BusinessName, r.Category, r.City, r.State, r.Group = titleWords(r.Name), titleWords(r.BusinessName), titleWords(r.Category), titleWords(r.City), titleWords(r.State), groupPath(r.Group)
	// A customer's state is picked from the list of states (indianStates), or left blank.
	if r.State != "" {
		st, known := stateOf(r.State)
		if !known {
			fail(c, 400, "Choose the state from the list of states")
			return
		}
		r.State = st
	}
	// A product's category is one of the company's (categories.go), in the list's spelling; a new one joins the list.
	if kind == "products" {
		cat, e := a.pickCategory(c.Request.Context(), tenant(c), r.Category)
		if e != nil {
			operationError(c, e)
			return
		}
		r.Category = cat
	}
	if kind != "customers" {
		r.CreditFineMg, r.DebitFineMg = nil, nil
	} else {
		r.CreditFineMg, r.DebitFineMg = nonZero(r.CreditFineMg), nonZero(r.DebitFineMg)
	}
	r.GSTIN = strings.ToUpper(strings.TrimSpace(r.GSTIN))
	r.Email = strings.ToLower(strings.TrimSpace(r.Email))
	r.Phones = cleanList(r.Phones)
	r.Stocks = sortStocks(r.Stocks)
	r.StockGroups = cleanGroups(r.StockGroups)
	r.QRCode = strings.TrimSpace(r.QRCode)
	if kind != "products" {
		r.StockGroups = nil
		r.RangeType = ""
		r.WeightRanges = nil
	} else {
		var e error
		r.RangeType = cleanRangeType(r.RangeType)
		if r.WeightRanges, e = cleanWeightRanges(r.WeightRanges); e != nil {
			operationError(c, e)
			return
		}
	}
	if kind != "racks" {
		r.RackItems, r.RackQty, r.Box, r.BoxWeightMg = nil, "", false, 0
	}
	if !slices.Contains(lineKinds, kind) {
		r.Lines = nil
	}
	r.SoldIn = "" // set only when a sale empties a box
	// Racks keep their rack group. Products' own groups became range groups (2026-11-16): a new product has none.
	if kind != "racks" {
		r.Group = ""
	}
	if kind != "commodities" {
		r.PaymentID = ""
	} else {
		// Manual metal stock entries; fine payments make their own.
		r.PaymentID, r.CustomerID = "", ""
		if r.Direction == "check" {
			r.Name = "Stock Check"
		}
	}
	if r.Code == "" {
		r.Code = prefix + "-" + strings.ToUpper(r.ID[:8])
	}
	if kind != "products" && kind != "racks" {
		r.QRCode = ""
	} else if r.QRCode == "" {
		r.QRCode = r.Code
	}
	r.CreatedAt = time.Now().UTC()
	r.UpdatedAt = r.CreatedAt
	for i := range r.Stocks {
		r.Stocks[i].AddedAt = r.CreatedAt
	}
	if r.Date == "" {
		r.Date = time.Now().In(time.FixedZone("IST", 19800)).Format("2006-01-02")
	}
	// An invoice saved as Pending (status draft, v1.67) posts nothing: no stock moves and the party's amount and fine
	// stay as they are until it is confirmed (issueInvoice).
	pending := kind == "invoices" && r.Status == "draft"
	switch kind {
	case "invoices", "retail":
		// Saving an invoice issues it: stock and the party balance post at once, unless it is saved as Pending.
		// A retail bill posts stock only.
		r.Status = "issued"
		if pending {
			r.Status = "draft"
		}
	case "estimates":
		r.Status = "draft"
	case "orders":
		r.Status = "open"
	case "payments":
		r.Status = "completed"
	case "expenses", "works", "wages":
		r.Status = "recorded"
	default:
		r.Status = "active"
	}
	if err := validateRecord(r); err != nil {
		operationError(c, err)
		return
	}
	seller := "" // the company whose AES invoice this one was converted from
	unlock := a.lockTenant(tenant(c))
	defer unlock()
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		extra = nil // a retried transaction starts again
		if e := a.validImages(ctx, tenant(c), r.Images); e != nil {
			return e
		}
		if kind == "products" {
			sell, e := a.cleanSell(ctx, tenant(c), r.Sell)
			if e != nil {
				return e
			}
			r.Sell = sell
			if r.Retail, e = cleanRetailPrice(r.Retail); e != nil {
				return e
			}
		} else {
			r.Sell, r.Retail, r.OnProfile = nil, nil, false
		}
		if e := a.checkMetal(ctx, tenant(c), &r); e != nil {
			return e
		}
		if kind == "customers" || kind == "employees" {
			r.ClosingFine = maps.Clone(r.OpeningFine)                                               // without the imitation metals' fine checkMetal took out
			r.ClosingFineGoldMg, r.ClosingFineSilverMg = r.OpeningFineGoldMg, r.OpeningFineSilverMg // to the decimals checkMetal rounded them to
		}
		if kind == "employees" {
			if r.EmployeeType == "self" {
				r.EmployeeType = ""
			}
			var e error
			if r.TemplateIDs, e = a.employeeTemplates(ctx, tenant(c), r.TemplateIDs); e != nil {
				return e
			}
			if e = a.cleanAffiliate(ctx, tenant(c), &r); e != nil {
				return e
			}
		}
		if r.CustomerID != "" {
			customer, e := a.getRecord(ctx, tenant(c), partyOf(kind), r.CustomerID)
			if e != nil {
				if errors.Is(e, docdb.ErrNoDocuments) {
					return businessError("Select " + partyWords[partyOf(kind)] + " from this company")
				}
				return e
			}
			if e = a.sameBook(ctx, tenant(c), customer, r.Metal); e != nil {
				return e
			}
			r.CustomerName = customer.Name
		} else if kind == "invoices" || kind == "estimates" || kind == "orders" || kind == "payments" || kind == "works" || kind == "wages" {
			return businessError("Select " + partyWords[partyOf(kind)])
		}
		if kind == "invoices" || kind == "retail" || kind == "estimates" || kind == "orders" {
			if e := a.priceLines(ctx, tenant(c), &r); e != nil {
				return e
			}
			if e := a.priceAffiliate(ctx, tenant(c), &r); e != nil {
				return e
			}
		}
		if kind == "retail" {
			if _, e := a.postInvoice(ctx, c, r); e != nil {
				return e
			}
		}
		if kind == "orders" {
			if e := a.shareOrder(ctx, tenant(c), &r); e != nil {
				return e
			}
		}
		if e := a.aesSource(ctx, tenant(c), &r); e != nil {
			return e
		}
		if kind == "invoices" && !pending {
			balance, e := a.postInvoice(ctx, c, r)
			if e != nil {
				return e
			}
			r.Balance = balance
			if e = a.shareInvoice(ctx, tenant(c), &r); e != nil {
				return e
			}
		}
		if kind == "racks" {
			r.RackItems = mergeRack(nil, r.RackItems)
			if e := a.fillRack(ctx, tenant(c), &r); e != nil {
				return e
			}
			if e := a.postRack(ctx, c, nil, r, r.KeepStock); e != nil {
				return e
			}
		}
		if kind == "works" {
			if e := a.priceWork(ctx, tenant(c), &r); e != nil {
				return e
			}
			if e := finishWork(&r, nil); e != nil {
				return e
			}
			if e := a.priceAffiliate(ctx, tenant(c), &r); e != nil {
				return e
			}
			if e := a.linkWork(ctx, c, nil, &r); e != nil {
				return e
			}
			r.ProcessCustomerID, r.ProcessCustomerAmountPaise, r.ChargeSettle = "", 0, "" // never the request's: billWork works them out
			if e := a.billWork(ctx, c, &r); e != nil {
				return e
			}
			if e := a.workStock(ctx, c, r, 1); e != nil {
				return e
			}
			if !r.Open {
				if e := a.closeWorkReminder(ctx, r); e != nil {
					return e
				}
			}
		}
		if kind == "works" || kind == "wages" {
			balance, e := a.postWork(ctx, c, r, 1)
			if e != nil {
				return e
			}
			r.Balance = balance
		}
		if kind == "payments" {
			metal, e := a.postPayment(ctx, c, &r)
			if e != nil {
				return e
			}
			if metal != nil {
				extra = append(extra, *metal)
			}
			if e = a.shareInvoice(ctx, tenant(c), &r); e != nil {
				return e
			}
		} else if kind == "commodities" {
			r.Parts, r.Cash, r.ReturnPaise, r.FineMg, r.CutFineMg, r.CutPaise = nil, nil, 0, 0, 0, 0
			if r.Direction == "check" {
				var e error
				if r.BookMg, e = a.bookMetal(ctx, tenant(c), r.Metal, r.Date); e != nil {
					return e
				}
			} else if e := a.moveMetal(ctx, tenant(c), r.Metal, signedMetal(r)); e != nil {
				return e
			}
		} else {
			fine := r.FineMg    // a difference work's weight − return, or a work payment's weight
			flow := r.Direction // Expenses & Incomes keep whether money went out or came in
			r.Direction, r.Parts, r.Cash, r.ReturnPaise, r.FineMg, r.CutFineMg, r.CutPaise = "", nil, nil, 0, 0, 0, 0
			if kind == "expenses" && flow == "income" {
				r.Direction = flow
			}
			if kind == "works" || kind == "wages" {
				r.FineMg = fine
			}
		}
		if e := a.saveNewRecord(ctx, r); e != nil {
			return e
		}
		if e := a.invoiceOrder(ctx, c, r); e != nil {
			return e
		}
		var e error
		if seller, e = a.aesConverted(ctx, tenant(c), r, true); e != nil {
			return e
		}
		// An affiliate partner's commission on it is their own work entry (affiliate.go).
		more, e := a.syncCommission(ctx, c, r, true)
		if e != nil {
			return e
		}
		extra = append(extra, more...)
		return a.auditChange(ctx, c, "created "+kind, kind, r.ID, r.Code, nil, r)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	a.hotOwners.put(kind+"|_id|"+r.ID, []byte(r.TenantID))
	a.hotNames.put(kind+"|"+r.TenantID+"|"+r.ID, []byte(r.Name))
	a.indexRecords(append(extra, r)...)
	a.emitShared("", r)
	a.spawn("customer check", func() { a.askCustomer(r) })
	a.changed(seller, "records", "")
	message := labelOf(r) + " " + r.Code + " saved"
	if kind == "invoices" {
		message += ". Stock and the party balance are posted."
	} else if kind == "retail" {
		message += ". Stock is posted."
	}
	ok(c, 201, message, a.named(c.Request.Context(), r))
}
type affectedTouchDoc struct {
	ID           string `json:"id"`
	Kind         string `json:"kind"`
	Code         string `json:"code"`
	Type         string `json:"type"`
	Date         string `json:"date"`
	CustomerName string `json:"customerName,omitempty"`
	ProductName  string `json:"productName"`
	FromTouchBps int64  `json:"fromTouchBps"`
	ToTouchBps   int64  `json:"toTouchBps"`
}

// prepareTouchMigration updates posted stock-out sales/retail bills when a stock-in invoice changes a product's
// purchase touch or in-store stock touch (oldTouch -> newTouch). Call preUnpost() before unposting the edited
// purchase invoice, and call postRepost() after re-posting it so sales re-deduct from newTouch safely.
func (a *App) prepareTouchMigration(ctx context.Context, c *gin.Context, before Record, inLines []Line) (affected []affectedTouchDoc, preUnpost func() error, postRepost func() ([]Record, error), err error) {
	if invoiceSign[typeOf(before.Type)] >= 0 {
		return nil, nil, nil, nil
	}
	tid := tenant(c)
	s, e := a.settingsFor(ctx, tid)
	if e != nil {
		return nil, nil, nil, e
	}
	if isImitation(s, before.Metal) {
		return nil, nil, nil, nil
	}
	type pair struct {
		productID string
		oldTouch  int64
		newTouch  int64
	}
	// Match positional occurrences of each product between old and new lines to detect touch renames.
	oldByProd := map[string][]Line{}
	for _, l := range before.Lines {
		if l.ProductID != "" {
			oldByProd[l.ProductID] = append(oldByProd[l.ProductID], l)
		}
	}
	newByProd := map[string][]Line{}
	for _, l := range inLines {
		if l.ProductID != "" {
			newByProd[l.ProductID] = append(newByProd[l.ProductID], l)
		}
	}
	seenMove := map[pair]bool{}
	var moves []pair
	needWeight := map[struct {
		pid   string
		touch int64
	}]int64{}
	for pid, oldList := range oldByProd {
		newList := newByProd[pid]
		for i, ol := range oldList {
			if i >= len(newList) {
				break
			}
			ot, nt := ol.stockTouch(), newList[i].stockTouch()
			if ot > 0 && nt > 0 && ot != nt {
				k := pair{pid, ot, nt}
				if !seenMove[k] {
					seenMove[k] = true
					moves = append(moves, k)
				}
				net := ol.NetWeightMg
				if net == 0 {
					net = ol.WeightMg
				}
				needWeight[struct {
					pid   string
					touch int64
				}{pid, ot}] += net
			}
		}
	}
	if len(moves) == 0 {
		return nil, nil, nil, nil
	}
	type linePatch struct {
		lineIndex int
		productID string
		netMg     int64
		rackID    string
		oldTouch  int64
		newTouch  int64
	}
	type docPlan struct {
		before  Record
		after   Record
		patches []linePatch
	}
	var plans []docPlan
	prodIDs := map[string]bool{}
	for _, m := range moves {
		prodIDs[m.productID] = true
	}
	prodNames := map[string]string{}
	pidList := make([]string, 0, len(prodIDs))
	for pid := range prodIDs {
		pidList = append(pidList, pid)
	}
	prods, e := a.recordsByID(ctx, tid, "products", pidList)
	if e != nil {
		return nil, nil, nil, e
	}
	for pid, p := range prods {
		prodNames[pid] = p.Name
	}
	// Inspect posted stock-out invoices and retail bills of this metal.
	var candidates []Record
	invRows, e := a.findRecords(ctx, "invoices", bson.M{
		"tid": tid, "c": metalBSON(before.Metal), "is_delete": bson.M{"$ne": true}, "status": bson.M{"$ne": "draft"},
		"type":         bson.M{"$in": []string{"", "sales", "purchase_return", "retail"}},
		"lines.pro_id": bson.M{"$in": pidList},
	})
	if e != nil {
		return nil, nil, nil, e
	}
	candidates = append(candidates, invRows...)
	retRows, e := a.findRecords(ctx, "retail", bson.M{
		"tid": tid, "c": metalBSON(before.Metal), "is_delete": bson.M{"$ne": true},
		"lines.pro_id": bson.M{"$in": pidList},
	})
	if e != nil {
		return nil, nil, nil, e
	}
	candidates = append(candidates, retRows...)
	slices.SortFunc(candidates, func(x, y Record) int {
		if x.Date != y.Date {
			return cmp.Compare(x.Date, y.Date)
		}
		return cmp.Compare(x.CreatedAt.UnixMilli(), y.CreatedAt.UnixMilli())
	})
	a.withNames(ctx, candidates)
	for _, m := range moves {
		budget := needWeight[struct {
			pid   string
			touch int64
		}{m.productID, m.oldTouch}]
		// Prefer bills on or after the purchase date; include earlier bills only if stock at oldTouch is still short.
		curProd := prods[m.productID]
		curOld := stockAt(curProd, m.oldTouch).WeightMg
		short := max(int64(0), budget-curOld)
		onOrAfter := make([]int, 0)
		earlier := make([]int, 0)
		for ci, cand := range candidates {
			has := false
			for _, l := range cand.Lines {
				if l.ProductID == m.productID && l.stockTouch() == m.oldTouch {
					has = true
					break
				}
			}
			if !has {
				continue
			}
			if cand.Date >= before.Date {
				onOrAfter = append(onOrAfter, ci)
			} else {
				earlier = append(earlier, ci)
			}
		}
		slices.Reverse(earlier)
		ordered := append(onOrAfter, earlier...)
		migratedWt := int64(0)
		for _, ci := range ordered {
			isEarly := candidates[ci].Date < before.Date
			if isEarly && migratedWt >= short {
				continue
			}
			if !isEarly && budget > 0 && migratedWt >= budget && migratedWt >= short {
				break
			}
			doc := candidates[ci]
			pi := slices.IndexFunc(plans, func(p docPlan) bool { return p.before.Kind == doc.Kind && p.before.ID == doc.ID })
			var dp *docPlan
			if pi < 0 {
				afterDoc := doc
				afterDoc.Lines = append([]Line(nil), doc.Lines...)
				plans = append(plans, docPlan{before: doc, after: afterDoc})
				dp = &plans[len(plans)-1]
			} else {
				dp = &plans[pi]
			}
			var lineWt int64
			for li := range dp.after.Lines {
				l := &dp.after.Lines[li]
				if l.ProductID == m.productID && l.stockTouch() == m.oldTouch {
					net := l.NetWeightMg
					if net == 0 {
						net = l.WeightMg
					}
					if l.TouchBps == m.newTouch {
						l.StockTouchBps = 0
					} else {
						l.StockTouchBps = m.newTouch
					}
					dp.patches = append(dp.patches, linePatch{
						lineIndex: li, productID: m.productID, netMg: net, rackID: l.RackID,
						oldTouch: m.oldTouch, newTouch: m.newTouch,
					})
					lineWt += net
				}
			}
			if lineWt > 0 {
				migratedWt += lineWt
				affected = append(affected, affectedTouchDoc{
					ID: doc.ID, Kind: doc.Kind, Code: doc.Code, Type: typeOf(doc.Type),
					Date: doc.Date, CustomerName: doc.CustomerName,
					ProductName: prodNames[m.productID], FromTouchBps: m.oldTouch, ToTouchBps: m.newTouch,
				})
			}
		}
	}
	if len(plans) == 0 {
		return nil, nil, nil, nil
	}
	preUnpost = func() error {
		for _, dp := range plans {
			for _, lp := range dp.patches {
				if _, e := a.moveStock(ctx, tid, lp.productID, lp.oldTouch, lp.netMg, 0); e != nil {
					return e
				}
				if lp.rackID != "" {
					if rack, err := a.getRecord(ctx, tid, "racks", lp.rackID); err == nil && !rack.IsDelete {
						_, _ = a.moveRack(ctx, c, lp.rackID, lp.productID, lp.oldTouch, lp.netMg, 0, dp.before.Code+" touch shift reversal")
					}
				}
			}
		}
		return nil
	}
	postRepost = func() ([]Record, error) {
		var out []Record
		now := time.Now().UTC().Truncate(time.Millisecond)
		for _, dp := range plans {
			for _, lp := range dp.patches {
				ok, e := a.moveStock(ctx, tid, lp.productID, lp.newTouch, -lp.netMg, 0)
				if e != nil {
					return nil, e
				}
				if !ok {
					return nil, businessError(fmt.Sprintf("Insufficient stock for %s%s when updating %s", prodNames[lp.productID], touchAt(lp.newTouch), dp.before.Code))
				}
				if lp.rackID != "" {
					if rack, err := a.getRecord(ctx, tid, "racks", lp.rackID); err == nil && !rack.IsDelete {
						if held := heldOn(rack, lp.productID, lp.newTouch); held.WeightMg > 0 {
							take := min(lp.netMg, held.WeightMg)
							if take > 0 {
								_, _ = a.moveRack(ctx, c, lp.rackID, lp.productID, lp.newTouch, -take, 0, dp.before.Code+" touch shifted")
							}
						}
					}
				}
				if afterProd, err := a.getRecord(ctx, tid, "products", lp.productID); err == nil {
					_ = a.trimRacks(ctx, c, afterProd, lp.newTouch, dp.before.Code+" touch shifted")
				}
			}
			dp.after.UpdatedAt = now
			if e := a.saveRecord(ctx, dp.after); e != nil {
				return nil, e
			}
			if e := a.auditChange(ctx, c, "updated in-store touch", dp.after.Kind, dp.after.ID, dp.after.Code+" · from "+before.Code, dp.before, dp.after); e != nil {
				return nil, e
			}
			out = append(out, dp.after)
		}
		return out, nil
	}
	return affected, preUnpost, postRepost, nil
}

func (a *App) updateRecord(c *gin.Context) {
	kind := c.Param("kind")
	if _, ok := kinds[kind]; !ok {
		fail(c, 404, "Unknown module")
		return
	}
	if !requireWrite(c, kind) {
		return
	}
	var in Record
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid update", err)
		return
	}
	unlock := a.lockRecord(c.Param("id"))
	defer unlock()
	var saved Record
	var extra []Record
	var affected, blocked []affectedTouchDoc
	var reached Company // a customer whose new username or GSTIN sent its invoices somewhere
	var sent int64
	wasTo, relinked := "", false
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		extra, affected, sent = nil, nil, 0 // a retried transaction starts again
		r, e := a.getRecord(ctx, tenant(c), kind, c.Param("id"))
		if e != nil {
			return e
		}
		before := r
		wasTo = r.AESTo
		if e = aesLocked(r); e != nil {
			return e
		}
		in.Name, in.BusinessName, in.Category = titleWords(in.Name), titleWords(in.BusinessName), titleWords(in.Category)
		// A record keeps its date unless a new one is sent.
		in.Date = cmp.Or(in.Date, r.Date)
		switch kind {
		case "customers":
			r.Name, r.BusinessName, r.Email, r.Phones, r.Address, r.City, r.State, r.GSTIN, r.Notes = in.Name, in.BusinessName, strings.ToLower(strings.TrimSpace(in.Email)), cleanList(in.Phones), in.Address, titleWords(in.City), titleWords(in.State), strings.ToUpper(strings.TrimSpace(in.GSTIN)), in.Notes
			// A corrected opening balance shifts the closing balance by the same difference, metal by
			// metal; an imitation metal holds no fine. An edit without amounts per metal keeps them.
			s, e := a.settingsFor(ctx, tenant(c))
			if e != nil {
				return e
			}
			in.Kind = kind
			_ = purityRules(s, &in)
			if in.OpeningAmounts == nil {
				in.OpeningAmounts = r.OpeningAmounts
			}
			in.OpeningAmounts = nonZero(in.OpeningAmounts)
			for m := range joinKeys(r.OpeningAmounts, in.OpeningAmounts) {
				if d := in.OpeningAmounts[m] - r.OpeningAmounts[m]; d != 0 {
					r.addClosingAmount(Metal(m), d)
				}
			}
			r.ClosingAmounts = nonZero(r.ClosingAmounts)
			in.OpeningPaise = sumAmounts(in.OpeningAmounts)
			r.ClosingPaise += in.OpeningPaise - r.OpeningPaise
			r.ClosingFineGoldMg += in.OpeningFineGoldMg - r.OpeningFineGoldMg
			r.ClosingFineSilverMg += in.OpeningFineSilverMg - r.OpeningFineSilverMg
			for m := range joinKeys(r.OpeningFine, in.OpeningFine) {
				r.addClosingFine(Metal(m), in.OpeningFine[m]-r.OpeningFine[m])
			}
			r.OpeningFineGoldMg, r.OpeningFineSilverMg, r.OpeningPaise, r.CreditLimitPaise, r.DebitLimitPaise, r.OpeningFine, r.OpeningAmounts = in.OpeningFineGoldMg, in.OpeningFineSilverMg, in.OpeningPaise, in.CreditLimitPaise, in.DebitLimitPaise, in.OpeningFine, in.OpeningAmounts
			// Fine limits are per metal: an edit without them keeps them; the form sends every metal's, the one it is in changed.
			if in.CreditFineMg != nil {
				r.CreditFineMg = nonZero(in.CreditFineMg)
			}
			if in.DebitFineMg != nil {
				r.DebitFineMg = nonZero(in.DebitFineMg)
			}
			// Find confirms a company; an edit without it leaves the answer given on the AES page.
			r.Username, r.AESOk = strings.ToLower(strings.TrimSpace(in.Username)), cmp.Or(in.AESOk, r.AESOk)
			if relinked = r.Username != before.Username || r.GSTIN != before.GSTIN || r.AESOk != before.AESOk; relinked {
				if reached, sent, _, e = a.shareCustomer(ctx, tenant(c), r); e != nil {
					return e
				}
			}
		case "employees":
			r.Name, r.Phones, r.Address, r.Notes = in.Name, cleanList(in.Phones), in.Address, in.Notes
			// As with customers, a corrected opening balance shifts the closing balance by the same difference,
			// rounded to the metal's decimals and without imitation metals.
			s, e := a.settingsFor(ctx, tenant(c))
			if e != nil {
				return e
			}
			in.Kind = kind
			_ = purityRules(s, &in)
			r.ClosingPaise += in.OpeningPaise - r.OpeningPaise
			r.OpeningPaise = in.OpeningPaise
			r.ClosingFineGoldMg += in.OpeningFineGoldMg - r.OpeningFineGoldMg
			r.ClosingFineSilverMg += in.OpeningFineSilverMg - r.OpeningFineSilverMg
			r.OpeningFineGoldMg, r.OpeningFineSilverMg = in.OpeningFineGoldMg, in.OpeningFineSilverMg
			if in.OpeningFine != nil {
				for m := range joinKeys(r.OpeningFine, in.OpeningFine) {
					r.addClosingFine(Metal(m), in.OpeningFine[m]-r.OpeningFine[m])
				}
				r.OpeningFine = nonZero(in.OpeningFine)
			}
			if r.TemplateIDs, e = a.employeeTemplates(ctx, tenant(c), in.TemplateIDs); e != nil {
				return e
			}
			// An affiliate partner's tag and commissions; one that bills or works still name stays a partner.
			if before.EmployeeType == "self" {
				r.EmployeeType = "self"
				r.Metal = ""
			} else if in.EmployeeType == "self" {
				r.EmployeeType = ""
			} else {
				r.EmployeeType = in.EmployeeType
			}
			r.AffInvoiceBps, r.AffWorks = in.AffInvoiceBps, in.AffWorks
			if e = a.cleanAffiliate(ctx, tenant(c), &r); e != nil {
				return e
			}
			if before.EmployeeType == "affiliate" && r.EmployeeType != "affiliate" {
				used, e := a.affiliateInUse(ctx, tenant(c), r.ID)
				if e != nil {
					return e
				}
				if used {
					return businessError(r.Name + " earns commission on bills or works; take them off those first")
				}
			}
		case "works", "wages":
			if e = commissionFixed(r); e != nil {
				return e
			}
			// The old entry is reversed and the corrected one posted, in this one transaction.
			if _, e = a.postWork(ctx, c, r, -1); e != nil {
				return e
			}
			if e = a.workStock(ctx, c, r, -1); e != nil {
				return e
			}
			employee, e := a.getRecord(ctx, tenant(c), "employees", in.CustomerID)
			if e != nil {
				return businessError("Select an employee from this company")
			}
			if e = a.sameBook(ctx, tenant(c), employee, r.Metal); e != nil {
				return e
			}
			r.CustomerID, r.CustomerName, r.Date, r.Notes = employee.ID, employee.Name, in.Date, in.Notes
			if kind == "works" {
				r.Type, r.Name, r.WeightMg, r.ReturnMg, r.NetMg, r.RatePaise = cmp.Or(in.Type, r.Type), in.Name, in.WeightMg, in.ReturnMg, in.NetMg, in.RatePaise
				r.TemplateID, r.PieceRows, r.WorkItems, r.RemoveStock, r.StockReason = in.TemplateID, in.PieceRows, in.WorkItems, in.RemoveStock, in.StockReason
				r.ProcessID, r.ProcessProduct, r.MarkDone = in.ProcessID, in.ProcessProduct, in.MarkDone
				r.ProcessOwn, r.ProcessGramRate, r.ProcessPieces, r.ProcessPieceRate = in.ProcessOwn, in.ProcessGramRate, in.ProcessPieces, in.ProcessPieceRate
				r.AffiliateID, r.AffiliateBps, r.DoneDate = in.AffiliateID, in.AffiliateBps, in.DoneDate
				if e = a.priceWork(ctx, tenant(c), &r); e != nil {
					return e
				}
				if e = finishWork(&r, &before); e != nil {
					return e
				}
				if e = a.priceAffiliate(ctx, tenant(c), &r); e != nil {
					return e
				}
				if e = a.linkWork(ctx, c, &before, &r); e != nil {
					return e
				}
				if e = a.billWork(ctx, c, &r); e != nil {
					return e
				}
				if e = a.workStock(ctx, c, r, 1); e != nil {
					return e
				}
				if !r.Open {
					if e = a.closeWorkReminder(ctx, r); e != nil {
						return e
					}
				}
			} else {
				r.AmountPaise, r.Method, r.FineMg = in.AmountPaise, in.Method, in.FineMg
				if e = a.checkMetal(ctx, tenant(c), &r); e != nil {
					return e
				}
			}
			if r.Balance, e = a.postWork(ctx, c, r, 1); e != nil {
				return e
			}
		case "products":
			// Metal never changes here. Stock changes only as moves with a reason, so a sale made while
			// the form was open stays counted.
			if e = a.validImages(ctx, tenant(c), in.Images); e != nil {
				return e
			}
			if len(in.StockMoves) > 0 && (len(strings.TrimSpace(in.StockReason)) < 3 || len(in.StockReason) > 500) {
				return businessError("Enter a reason of at least 3 characters for the stock change")
			}
			s, e := a.settingsFor(ctx, tenant(c))
			if e != nil {
				return e
			}
			imitation := isImitation(s, r.Metal)
			for _, m := range in.StockMoves {
				if !imitation {
					m.Pieces = 0
				}
				if !validTouch(imitation, m.TouchBps) || (m.WeightMg == 0 && m.Pieces == 0) || abs(m.WeightMg) > maxWeight || abs(m.Pieces) > 1000000 {
					return businessError(map[bool]string{false: "Each stock change needs a touch of 0.01–100% and a weight", true: "Each stock change needs a weight or pieces"}[imitation])
				}
				if r, e = a.changeStock(ctx, c, r, m.TouchBps, m.WeightMg, m.Pieces, in.StockReason); e != nil {
					return e
				}
			}
			if in.Category, e = a.pickCategory(ctx, tenant(c), in.Category); e != nil {
				return e
			}
			r.Name, r.Category, r.HSN, r.TaxBps, r.QRCode, r.Notes, r.Images, r.Phones = in.Name, in.Category, in.HSN, in.TaxBps, strings.TrimSpace(in.QRCode), in.Notes, in.Images, cleanList(in.Phones)
			r.TaxByPrice = in.TaxByPrice
			r.SaleRatePaise, r.PurchaseRatePaise, r.SaleWastageBps, r.PurchaseWastageBps, r.MinStockMg = in.SaleRatePaise, in.PurchaseRatePaise, in.SaleWastageBps, in.PurchaseWastageBps, in.MinStockMg
			// Its own auto-remove weight (the stats service's productclear.rs); 0 uses Settings' default.
			r.ClearMg = min(max(in.ClearMg, 0), maxWeight)
			if r.Sell, e = a.cleanSell(ctx, tenant(c), in.Sell); e != nil {
				return e
			}
			if r.Retail, e = cleanRetailPrice(in.Retail); e != nil {
				return e
			}
			r.RangeType = cleanRangeType(in.RangeType)
			if r.WeightRanges, e = cleanWeightRanges(in.WeightRanges); e != nil {
				return e
			}
			r.OnProfile = in.OnProfile
			// Stock groups and the product's own group stay as stored: range groups replaced them both.
			if r.QRCode == "" {
				r.QRCode = r.Code
			}
			if e = purityRules(s, &r); e != nil {
				return e
			}
		case "racks":
			// Stock moves by the difference from what the rack holds now, so a form opened before a sale
			// or a shift would undo it.
			if in.Rev != "" && in.Rev != revOf(r) {
				return businessError("This rack changed while you were editing it; open it again")
			}
			if in.RackQty != r.RackQty {
				s, e := a.settingsFor(ctx, tenant(c))
				if e != nil {
					return e
				}
				if e = rackQtyChange(r, in.RackQty, isImitation(s, r.Metal)); e != nil {
					return e
				}
			}
			r.Name, r.QRCode, r.Notes, r.RackItems, r.Group = in.Name, strings.TrimSpace(in.QRCode), in.Notes, mergeRack(r.RackItems, in.RackItems), groupPath(in.Group)
			r.MinStockMg = in.MinStockMg // the rack's own low weight; 0 follows Settings.RackLowMg
			r.RackQty, r.Box, r.BoxWeightMg = in.RackQty, in.Box, in.BoxWeightMg
			if r.QRCode == "" {
				r.QRCode = r.Code
			}
			if e = a.checkMetal(ctx, tenant(c), &r); e != nil {
				return e
			}
			if e = a.fillRack(ctx, tenant(c), &r); e != nil {
				return e
			}
			if e = a.postRack(ctx, c, before.RackItems, r, in.KeepStock); e != nil {
				return e
			}
		case "commodities":
			r.Name, r.Purity, r.Notes = in.Name, in.Purity, in.Notes
			if in.Date != "" {
				r.Date = in.Date
			}
			// A stock check moves nothing: only what was weighed changes, and the computer's stock with its date.
			if r.Direction == "check" {
				r.WeightMg = in.WeightMg
				if r.Date != before.Date {
					if r.BookMg, e = a.bookMetal(ctx, tenant(c), r.Metal, r.Date); e != nil {
						return e
					}
				}
				break
			}
			// A fine payment's entry follows its payment; a manual entry's new weight or direction moves the balance by the difference.
			if r.PaymentID == "" && in.WeightMg > 0 && (in.Direction == "in" || in.Direction == "out") {
				next := r
				next.WeightMg, next.Direction = in.WeightMg, in.Direction
				if e = a.moveMetal(ctx, tenant(c), r.Metal, signedMetal(next)-signedMetal(r)); e != nil {
					return businessError("This change would put " + string(r.Metal) + " metal stock below zero")
				}
				r = next
			}
		case "expenses":
			r.Name, r.Category, r.AmountPaise, r.Method, r.Date, r.Notes, r.Direction = in.Name, in.Category, in.AmountPaise, in.Method, in.Date, in.Notes, in.Direction
		case "payments":
			// The old payment is reversed and the corrected one posted, in this one transaction.
			removed, e := a.unpostPayment(ctx, c, r)
			if e != nil {
				return e
			}
			if removed != nil {
				extra = append(extra, *removed)
			}
			customer, e := a.getRecord(ctx, tenant(c), "customers", in.CustomerID)
			if e != nil {
				return businessError("Select a customer from this company")
			}
			if e = a.sameBook(ctx, tenant(c), customer, r.Metal); e != nil {
				return e
			}
			r.CustomerID, r.CustomerName, r.Direction, r.Parts, r.Cash, r.ReturnPaise, r.AmountPaise, r.Method, r.FineMg, r.CutFineMg, r.RatePaise, r.InvoiceID, r.Date, r.Notes = customer.ID, customer.Name, in.Direction, in.Parts, in.Cash, in.ReturnPaise, in.AmountPaise, in.Method, in.FineMg, in.CutFineMg, in.RatePaise, in.InvoiceID, in.Date, in.Notes
			metal, e := a.postPayment(ctx, c, &r)
			if e != nil {
				return e
			}
			if metal != nil {
				extra = append(extra, *metal)
			}
			if e = a.shareInvoice(ctx, tenant(c), &r); e != nil {
				return e
			}
		case "retail":
			if len(r.Pays) > 0 {
				return businessError("Payments are taken on " + r.Code + ": take them back first to change the bill")
			}
			if e = a.unpostInvoice(ctx, c, r); e != nil {
				return e
			}
			in.Type = "retail"
			if e = cleanRetail(&in); e != nil {
				return e
			}
			r.Name, r.BusinessName, r.Phones, r.City, r.Lines, r.Date, r.Notes, r.DiscountPaise = in.Name, in.BusinessName, in.Phones, in.City, in.Lines, in.Date, in.Notes, in.DiscountPaise
			r.AffiliateID, r.AffiliateBps = in.AffiliateID, in.AffiliateBps
			if e = a.priceLines(ctx, tenant(c), &r); e != nil {
				return e
			}
			if e = a.priceAffiliate(ctx, tenant(c), &r); e != nil {
				return e
			}
			if _, e = a.postInvoice(ctx, c, r); e != nil {
				return e
			}
		case "orders", "invoices", "estimates":
			if kind == "orders" && in.Status != "" && in.Status != r.Status {
				allowed := map[string][]string{"open": {"in_progress", "cancelled"}, "in_progress": {"ready", "cancelled"}, "ready": {"completed", "cancelled"}}
				if !slices.Contains(allowed[r.Status], in.Status) {
					return businessError("This order cannot move from " + strings.ReplaceAll(r.Status, "_", " ") + " to " + strings.ReplaceAll(in.Status, "_", " "))
				}
				r.Status = in.Status
				break
			}
			// An issued invoice is reversed (stock and balance) and the corrected one posted again.
			posted := kind == "invoices" && r.Status != "draft"
			var postTouchRepost func() ([]Record, error)
			if posted {
				var preTouchUnpost func() error
				var e error
				affected, preTouchUnpost, postTouchRepost, e = a.prepareTouchMigration(ctx, c, r, in.Lines)
				if e != nil {
					return e
				}
				// v1.67: a confirmed purchase whose stock at a touch is already on later bills keeps that touch: the change is
				// refused and those bills are listed (affectedInvoices), instead of rewriting them. A Pending one changes freely.
				if len(affected) > 0 {
					blocked = affected
					return businessError("The stock of " + r.Code + " at that touch is already on " + strconv.Itoa(len(affected)) + " bill(s), so its touch cannot change")
				}
				if preTouchUnpost != nil {
					if e = preTouchUnpost(); e != nil {
						return e
					}
				}
				if e = a.unpostInvoice(ctx, c, r); e != nil {
					return e
				}
			}
			customer, e := a.getRecord(ctx, tenant(c), "customers", in.CustomerID)
			if e != nil {
				return businessError("Select a customer from this company")
			}
			if e = a.sameBook(ctx, tenant(c), customer, r.Metal); e != nil {
				return e
			}
			if kind == "invoices" || kind == "estimates" {
				t := typeOf(in.Type)
				if _, ok := invoiceSign[t]; !ok || (kind == "estimates" && t == "retail") {
					return businessError("Choose sales, purchase, sales return or purchase return")
				}
				r.Type, r.NoTax = t, in.NoTax
				if kind == "invoices" {
					r.DiscountPaise = in.DiscountPaise
				} else {
					r.DiscountPaise = 0
				}
				r.AffiliateID, r.AffiliateBps = in.AffiliateID, in.AffiliateBps
			}
			if kind == "orders" {
				r.Type = orderType(in.Type)
				r.Remind = in.Remind
			}
			r.Name, r.CustomerID, r.CustomerName, r.Lines, r.Date, r.DueDate, r.Notes = in.Name, customer.ID, customer.Name, in.Lines, in.Date, in.DueDate, in.Notes
			if e = a.priceLines(ctx, tenant(c), &r); e != nil {
				return e
			}
			if e = a.priceAffiliate(ctx, tenant(c), &r); e != nil {
				return e
			}
			if kind == "orders" {
				if e = a.shareOrder(ctx, tenant(c), &r); e != nil {
					return e
				}
			}
			// A Pending invoice saved as Pending again stays unposted; saved without it, it is confirmed and posts.
			if kind == "invoices" && r.Status == "draft" && in.Status == "draft" {
				break
			}
			if kind == "invoices" {
				if r.Balance, e = a.postInvoice(ctx, c, r); e != nil {
					return e
				}
				if postTouchRepost != nil {
					moreTouch, e := postTouchRepost()
					if e != nil {
						return e
					}
					extra = append(extra, moreTouch...)
				}
				if r.Status == "draft" {
					r.Status = "issued"
				}
				if e = a.shareInvoice(ctx, tenant(c), &r); e != nil {
					return e
				}
			}
		}
		if e = validateRecord(r); e != nil {
			return e
		}
		r.UpdatedAt = time.Now().UTC()
		if e = a.saveRecord(ctx, r); e != nil {
			return e
		}
		more, e := a.syncCommission(ctx, c, r, true)
		if e != nil {
			return e
		}
		extra = append(extra, more...)
		saved = r
		return a.auditChange(ctx, c, "updated "+kind, kind, r.ID, r.Code, before, r)
	})
	if err != nil {
		if len(blocked) > 0 {
			c.JSON(409, gin.H{"error": err.Error(), "affectedInvoices": blocked})
			return
		}
		operationError(c, err)
		return
	}
	a.hotNames.forget(kind + "|" + tenant(c) + "|" + saved.ID)
	a.indexRecords(append(extra, saved)...)
	a.emitShared(wasTo, saved)
	a.emitDelivered(reached.ID, sent)
	if relinked {
		a.spawn("customer check", func() { a.askCustomer(saved) })
	}
	if len(affected) > 0 {
		c.JSON(200, gin.H{
			"message":          labelOf(saved) + " " + saved.Code + " updated",
			"data":             a.named(c.Request.Context(), saved),
			"affectedInvoices": affected,
		})
		return
	}
	ok(c, 200, labelOf(saved)+" "+saved.Code+" updated", a.named(c.Request.Context(), saved))
}

// bulkEdit is one change for many products: fields left out stay as they are on each product.
type bulkEdit struct {
	IDs                []string `json:"ids"`
	Category           *string  `json:"category"`
	Group              *string  `json:"group"` // the product or rack group; blank takes them out of their group
	HSN                *string  `json:"hsn"`
	TaxBps             *int64   `json:"taxBps"`
	SaleRatePaise      *int64   `json:"saleRatePaise"`
	PurchaseRatePaise  *int64   `json:"purchaseRatePaise"`
	SaleWastageBps     *int64   `json:"saleWastageBps"`
	PurchaseWastageBps *int64   `json:"purchaseWastageBps"`
	MinStockMg         *int64   `json:"minStockMg"`
	// Statistics' own rates and wastages, for its profit only (see Record.ProfitSaleRatePaise).
	ProfitSaleRatePaise      *int64 `json:"profitSaleRatePaise"`
	ProfitPurchaseRatePaise  *int64 `json:"profitPurchaseRatePaise"`
	ProfitSaleWastageBps     *int64 `json:"profitSaleWastageBps"`
	ProfitPurchaseWastageBps *int64 `json:"profitPurchaseWastageBps"`
	// Change catalog: whether the products are public (on every shopping link's site) and on the AnnexMart profile.
	Public    *bool `json:"public"`
	OnProfile *bool `json:"onProfile"`
}

// apply changes one product.
func (in bulkEdit) apply(r *Record) {
	for _, f := range []struct{ to, from *int64 }{{&r.TaxBps, in.TaxBps}, {&r.SaleRatePaise, in.SaleRatePaise}, {&r.PurchaseRatePaise, in.PurchaseRatePaise}, {&r.SaleWastageBps, in.SaleWastageBps}, {&r.PurchaseWastageBps, in.PurchaseWastageBps}, {&r.MinStockMg, in.MinStockMg},
		{&r.ProfitSaleRatePaise, in.ProfitSaleRatePaise}, {&r.ProfitPurchaseRatePaise, in.ProfitPurchaseRatePaise}, {&r.ProfitSaleWastageBps, in.ProfitSaleWastageBps}, {&r.ProfitPurchaseWastageBps, in.ProfitPurchaseWastageBps}} {
		if f.from != nil {
			*f.to = *f.from
		}
	}
	if in.Category != nil {
		r.Category = *in.Category // bulkUpdate put it in the list's spelling
	}
	if in.Group != nil {
		r.Group = groupPath(*in.Group)
	}
	if in.HSN != nil {
		r.HSN = strings.TrimSpace(*in.HSN)
	}
	if in.Public != nil {
		if r.Sell == nil {
			r.Sell = &ProductSell{}
		}
		r.Sell.NoLinks = !*in.Public
	}
	if in.OnProfile != nil {
		r.OnProfile = *in.OnProfile
	}
}

// bulkUpdate applies one edit to many products or racks in one transaction: if any refuses it, none change.
func (a *App) bulkUpdate(c *gin.Context) {
	kind := c.Param("kind")
	if kind != "products" && kind != "racks" {
		fail(c, 404, "Unknown module")
		return
	}
	if !requireWrite(c, kind) {
		return
	}
	var in bulkEdit
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid update", err)
		return
	}
	if kind == "racks" { // a rack takes only its group
		in = bulkEdit{IDs: in.IDs, Group: in.Group}
	} else if in.Group != nil { // products are grouped in range groups now (Products → Range groups)
		fail(c, 400, "Products are grouped under Products → Range groups")
		return
	} else if in.Category != nil { // a new category for them all is the list's spelling, or joins it; blank clears it
		cat, e := a.pickCategory(c.Request.Context(), tenant(c), *in.Category)
		if e != nil {
			operationError(c, e)
			return
		}
		in.Category = &cat
	}
	in.IDs = slices.Compact(slices.Sorted(slices.Values(in.IDs)))
	// ponytail: 1,000 keeps one transaction inside the request timeout; batch the calls if a company lists more.
	if len(in.IDs) < 1 || len(in.IDs) > 1000 {
		fail(c, 422, "Choose between 1 and 1,000 "+kind)
		return
	}
	one := strings.ToLower(singular[kind])
	var saved []Record
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		saved = nil // a retried transaction starts again
		rows, e := a.findRecords(ctx, kind, bson.M{"_id": bson.M{"$in": in.IDs}, "tid": tenant(c), "is_delete": bson.M{"$ne": true}})
		if e != nil {
			return e
		}
		if len(rows) != len(in.IDs) {
			return businessError("A selected " + one + " is unavailable; reload and try again")
		}
		s, e := a.settingsFor(ctx, tenant(c))
		if e != nil {
			return e
		}
		for _, before := range rows {
			r := before
			in.apply(&r)
			if e = purityRules(s, &r); e == nil {
				e = validateRecord(r)
			}
			if e != nil {
				return businessError(r.Name + ": " + e.Error())
			}
			r.UpdatedAt = time.Now().UTC()
			if e = a.saveRecord(ctx, r); e != nil {
				return e
			}
			if e = a.auditChange(ctx, c, "updated "+kind, kind, r.ID, r.Code, before, r); e != nil {
				return e
			}
			saved = append(saved, r)
		}
		return nil
	})
	if err != nil {
		operationError(c, err)
		return
	}
	for _, s := range saved {
		a.hotNames.forget(kind + "|" + s.TenantID + "|" + s.ID)
	}
	a.indexRecords(saved...)
	a.withNames(c.Request.Context(), saved)
	ok(c, 200, fmt.Sprintf("%d %s%s updated", len(saved), one, map[bool]string{true: "", false: "s"}[len(saved) == 1]), saved)
}
func (a *App) archiveRecord(c *gin.Context) {
	kind := c.Param("kind")
	if _, ok := kinds[kind]; !ok {
		fail(c, 404, "Unknown module")
		return
	}
	if !requireWrite(c, kind) {
		return
	}
	unlock := a.lockRecord(c.Param("id"))
	defer unlock()
	var deleted Record
	var extra []Record
	message, seller := "", ""
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		extra, message = nil, ""
		r, e := a.getRecord(ctx, tenant(c), kind, c.Param("id"))
		if e != nil {
			return e
		}
		if !canSoftDelete(r) {
			if isSelfEmployee(r) {
				return businessError("Self (Company) is a built-in default employee and cannot be deleted")
			}
			return businessError("This metal stock entry was made by a fine payment; delete or edit the payment instead")
		}
		if e = aesLocked(r); e != nil {
			return e
		}
		// Posted records are reversed first: an issued invoice's stock and balance, a payment's balance, invoice and metal stock.
		switch {
		case kind == "commodities":
			if e = a.moveMetal(ctx, tenant(c), r.Metal, -signedMetal(r)); e != nil {
				return businessError("Deleting this entry would put " + r.Metal + " metal stock below zero")
			}
		case kind == "retail":
			if len(r.Pays) > 0 {
				return businessError("Payments are taken on " + r.Code + ": take them back first")
			}
			if e = a.unpostInvoice(ctx, c, r); e != nil {
				return e
			}
			message = ". Its stock is back."
		case kind == "invoices" && r.Status != "draft":
			if e = a.unpostInvoice(ctx, c, r); e != nil {
				return e
			}
			// The estimate or order it came from can be invoiced again; the order's reminder opens again.
			orders, e := a.findRecords(ctx, "orders", bson.M{"tid": tenant(c), "conv_id": r.ID})
			if e != nil {
				return e
			}
			for source, status := range map[string]string{"estimates": "draft", "orders": "ready"} {
				if _, e = a.col(source).UpdateOne(ctx, bson.M{"tid": tenant(c), "conv_id": r.ID, "is_delete": bson.M{"$ne": true}}, bson.M{"$set": bson.M{"status": status}, "$unset": bson.M{"conv_id": ""}}); e != nil {
					return e
				}
			}
			for _, o := range orders {
				o.Status, o.ConvertedID = "ready", ""
				if e = a.syncOrderReminder(ctx, o); e != nil {
					return e
				}
			}
			message = ". Its stock and the party balance are reversed."
		case kind == "payments":
			removed, e := a.unpostPayment(ctx, c, r)
			if e != nil {
				return e
			}
			if removed != nil {
				extra = append(extra, *removed)
			}
			message = ". Everything it posted (balance, invoice, metal stock) is reversed."
		case kind == "works" || kind == "wages":
			if e = commissionFixed(r); e != nil {
				return e
			}
			if _, e = a.postWork(ctx, c, r, -1); e != nil {
				return e
			}
			if e = a.workStock(ctx, c, r, -1); e != nil {
				return e
			}
			if e = a.chargeWork(ctx, c, &r, "", 0); e != nil {
				return e
			}
			if e = a.linkWork(ctx, c, &r, nil); e != nil {
				return e
			}
			message = ". The employee and customer balances are reversed."
		}
		if kind == "customers" || kind == "products" || kind == "employees" {
			// What may point at it, each by an index: a party (cus_id) from any kind of record, a product from the
			// lines of bills, estimates and orders (the only kinds that keep lines) and from racks. One match is enough.
			uses := map[string]bson.M{}
			if kind == "products" {
				for _, doc := range lineKinds {
					uses[doc] = bson.M{"lines.pro_id": r.ID}
				}
				uses["racks"] = bson.M{"r_items.pro_id": r.ID}
			}
			if kind == "customers" { // only documents that can hold a customer's ID or process steps
				uses = map[string]bson.M{
					"invoices":  {"cus_id": r.ID},
					"estimates": {"cus_id": r.ID},
					"orders":    {"cus_id": r.ID},
					"payments":  {"cus_id": r.ID},
					"products":  {"$or": bson.A{bson.M{"cus_id": r.ID}, bson.M{"prc.cus_id": r.ID}}},
					"works":     {"prc_cus": r.ID},
				}
			}
			if kind == "employees" { // process steps given to them, and bills and works they are the affiliate partner of
				for _, k := range recordKinds {
					uses[k] = bson.M{"cus_id": r.ID}
				}
				uses["products"] = bson.M{"$or": bson.A{bson.M{"prc.emp_id": r.ID}, bson.M{"prc.emp_ids": r.ID}}}
				for _, k := range affiliateKinds {
					uses[k] = bson.M{"$or": bson.A{bson.M{"cus_id": r.ID}, bson.M{"aff_id": r.ID}}}
				}
			}
			g, gctx := errgroup.WithContext(ctx)
			g.SetLimit(8)
			for k, used := range uses {
				k, used := k, used
				g.Go(func() error {
					cur, e := a.col(k).Find(gctx, merge(bson.M{"tid": tenant(c), "is_delete": bson.M{"$ne": true}}, used), options.Find().SetProjection(bson.M{"code": 1, "name": 1}).SetLimit(3))
					if e != nil {
						return e
					}
					var refs []Record
					if e = cur.All(gctx, &refs); e != nil {
						return e
					}
					if len(refs) > 0 {
						names := make([]string, 0, len(refs))
						for _, ref := range refs {
							if ref.Code != "" {
								names = append(names, ref.Code)
							} else if ref.Name != "" {
								names = append(names, ref.Name)
							}
						}
						label := r.Name
						if label == "" {
							label = r.Code
						}
						what := k
						if s, ok := singular[k]; ok {
							what = strings.ToLower(s) + "(s)"
						}
						refList := strings.Join(names, ", ")
						if refList != "" {
							refList = " (" + refList + ")"
						}
						return businessError(fmt.Sprintf("Cannot delete %s because it is still referenced in %s%s. Remove or update those records first.", label, what, refList))
					}
					return nil
				})
			}
			if e := g.Wait(); e != nil {
				return e
			}
		}
		before := r
		now := time.Now().UTC()
		r.IsDelete = true
		r.DeletedAt = &now
		r.DeletedBy = actor(c).ID
		r.UpdatedAt = now
		_, e = a.col(kind).UpdateOne(ctx, bson.M{"_id": r.ID, "tid": tenant(c)}, bson.M{"$set": bson.M{"is_delete": true, "d_at": now, "d_by": actor(c).ID, "u_at": now}})
		if e != nil {
			return e
		}
		// A deleted order's reminder goes with it.
		if e = a.syncOrderReminder(ctx, r); e != nil {
			return e
		}
		deleted = r
		if seller, e = a.aesConverted(ctx, tenant(c), r, false); e != nil {
			return e
		}
		// Its affiliate partner's commission goes with it (or, settled, is taken back by a new entry).
		if r.Kind == "works" || r.Kind == "retail" || (r.Kind == "invoices" && before.Status != "draft") {
			more, e := a.syncCommission(ctx, c, r, false)
			if e != nil {
				return e
			}
			extra = append(extra, more...)
		}
		return a.auditChange(ctx, c, "deleted "+kind, kind, r.ID, r.Code+" · soft deleted", before, r)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	t := deleted.TenantID
	if t == "" {
		t = seller
	}
	a.hotNames.forget(kind + "|" + t + "|" + deleted.ID)
	a.hotOwners.forget(kind + "|_id|" + deleted.ID)
	a.indexRecords(append(extra, deleted)...)
	a.emitShared(deleted.AESTo, deleted)
	a.changed(seller, "records", "")
	ok(c, 200, labelOf(deleted)+" "+deleted.Code+" deleted"+message, nil)
}
func (a *App) issueInvoice(c *gin.Context) {
	if c.Param("kind") != "invoices" {
		fail(c, 404, "Unsupported action")
		return
	}
	if !requireWrite(c, "invoices") {
		return
	}
	var issued Record
	var commission []Record
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		r, e := a.getRecord(ctx, tenant(c), "invoices", c.Param("id"))
		if e != nil {
			return e
		}
		if r.Status != "draft" {
			return businessError("Only a draft invoice can be issued")
		}
		changedAt := time.Now().UTC().Truncate(time.Millisecond)
		res, e := a.col("invoices").UpdateOne(ctx, bson.M{"_id": r.ID, "tid": tenant(c), "status": "draft"}, bson.M{"$set": bson.M{"status": "issued", "u_at": changedAt}})
		if e != nil {
			return e
		}
		if res.ModifiedCount != 1 {
			return businessError("Only a draft invoice can be issued")
		}
		balance, e := a.postInvoice(ctx, c, r)
		if e != nil {
			return e
		}
		after := r
		after.Status, after.Balance = "issued", balance
		after.UpdatedAt = changedAt
		if e = a.shareInvoice(ctx, tenant(c), &after); e != nil {
			return e
		}
		if e = a.priceAffiliate(ctx, tenant(c), &after); e != nil {
			return e
		}
		if e = a.saveRecord(ctx, after); e != nil {
			return e
		}
		if commission, e = a.syncCommission(ctx, c, after, true); e != nil {
			return e
		}
		issued = after
		return a.auditChange(ctx, c, "issued invoice", "invoices", r.ID, r.Code+" · stock and balance posted", r, after)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	a.indexRecords(commission...)
	a.emitShared("", issued)
	ok(c, 200, "Invoice issued. Stock and the customer balance are posted.", nil)
}
func (a *App) dropEmptyStock(ctx context.Context, tid, id string) error {
	_, err := a.col("products").UpdateOne(ctx, bson.M{"_id": id, "tid": tid}, bson.M{"$pull": bson.M{"stk": bson.M{"wt": held(int64(0)), "pcs": held(int64(0))}}})
	return err
}

// invoiceOrder completes the order a new invoice was made from (Record.FromOrder: Convert to invoice, step by step,
// where the party, bill type, products and figures were chosen on the way), as convertToInvoice does: the order must
// still be open, in progress or ready, not invoiced, and in the bill's metal. Deleting the invoice opens it again.
func (a *App) invoiceOrder(ctx context.Context, c *gin.Context, inv Record) error {
	if inv.Kind != "invoices" || inv.FromOrder == "" {
		return nil
	}
	o, err := a.getRecord(ctx, tenant(c), "orders", inv.FromOrder)
	if err != nil {
		return businessError("The order this invoice is made from is deleted")
	}
	if !slices.Contains([]string{"open", "in_progress", "ready", "completed"}, o.Status) || o.ConvertedID != "" {
		state := strings.ReplaceAll(o.Status, "_", " ")
		if o.ConvertedID != "" {
			state = "invoiced"
		}
		return businessError("Only an order not invoiced yet and not cancelled can be invoiced; " + o.Code + " is " + state)
	}
	if o.Metal != inv.Metal {
		return businessError(o.Code + " is in " + string(o.Metal) + ": its invoice must be in " + string(o.Metal) + " too")
	}
	picked := map[int]bool{}
	for _, idx := range inv.FromOrderLines {
		if idx < 0 || idx >= len(o.Lines) {
			return businessError("Selected order line is out of range")
		}
		picked[idx] = true
	}
	if len(picked) > 0 && len(picked) < len(o.Lines) {
		remaining := make([]Line, 0, len(o.Lines)-len(picked))
		for i, l := range o.Lines {
			if !picked[i] {
				remaining = append(remaining, l)
			}
		}
		after := o
		after.Lines = remaining
		after.UpdatedAt = inv.CreatedAt
		if err = a.priceLines(ctx, tenant(c), &after); err != nil {
			return err
		}
		if _, err = a.col("orders").UpdateOne(ctx, bson.M{"_id": o.ID, "tid": tenant(c)}, bson.M{"$set": bson.M{"lines": after.Lines, "amt": after.AmountPaise, "igst": after.IGST, "u_at": inv.CreatedAt}}); err != nil {
			return err
		}
		return a.auditChange(ctx, c, "partially invoiced order", "orders", o.ID, inv.Code, o, after)
	}
	after := o
	after.Status, after.ConvertedID, after.UpdatedAt = "completed", inv.ID, inv.CreatedAt
	if _, err = a.col("orders").UpdateOne(ctx, bson.M{"_id": o.ID, "tid": tenant(c)}, bson.M{"$set": bson.M{"status": after.Status, "conv_id": inv.ID, "u_at": inv.CreatedAt}}); err != nil {
		return err
	}
	// Invoiced, the order is done: its reminder closes.
	if err = a.syncOrderReminder(ctx, after); err != nil {
		return err
	}
	if after.Kind == "works" && after.IsDelete {
		if err = a.closeWorkReminder(ctx, after); err != nil {
			return err
		}
	}
	return a.auditChange(ctx, c, "converted order", "orders", o.ID, inv.Code, o, after)
}

// convertToInvoice turns a draft estimate, or an order still open (open, in progress or ready), into an invoice,
// issued like every saved invoice: its stock and the party balance post at once. The order is completed by it.
func (a *App) convertToInvoice(c *gin.Context) {
	kind := c.Param("kind")
	// An order completed by hand (its steps on the order's page) can still be invoiced once.
	from := map[string][]string{"estimates": {"draft"}, "orders": {"open", "in_progress", "ready", "completed"}}[kind]
	if from == nil {
		fail(c, 404, "Unsupported action")
		return
	}
	if !requireWrite(c, "invoices") {
		return
	}
	var opts struct {
		NoTax *bool `json:"noTax"`
	}
	_ = c.ShouldBindJSON(&opts)
	var result Record
	var extra []Record
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		extra = nil
		r, e := a.getRecord(ctx, tenant(c), kind, c.Param("id"))
		if e != nil {
			return e
		}
		if !slices.Contains(from, r.Status) || r.ConvertedID != "" {
			return businessError(map[string]string{"estimates": "Only a draft estimate can be converted", "orders": "Only an order not invoiced yet and not cancelled can be invoiced; this one is " + strings.ReplaceAll(r.Status, "_", " ")}[kind])
		}
		if len(r.Lines) == 0 {
			return businessError("Add product lines before invoicing")
		}
		customer, e := a.getRecord(ctx, tenant(c), "customers", r.CustomerID)
		if e != nil {
			return businessError("The customer of " + r.Code + " is deleted; edit it to choose another first")
		}
		result = r
		result.ID = uuid.NewString()
		// Estimates keep their own bill type (sales, purchase, sales return, purchase return) and tax choice;
		// purchase orders become purchase invoices.
		billType := "sales"
		if kind == "orders" && r.Type == "purchase" {
			billType = "purchase"
		} else if kind == "estimates" && invoiceSign[typeOf(r.Type)] != 0 && typeOf(r.Type) != "retail" {
			billType = typeOf(r.Type)
		}
		if opts.NoTax != nil {
			result.NoTax = *opts.NoTax
		}
		result.Kind, result.Type, result.Status, result.Name, result.Comments, result.CustomerName = "invoices", billType, "issued", "", nil, customer.Name
		result.AESAdded, result.AESRemind, result.AESConv = nil, nil, ""
		result.Code = "INV-" + strings.ToUpper(result.ID[:8])
		result.CreatedAt = time.Now().UTC().Truncate(time.Millisecond)
		result.UpdatedAt = result.CreatedAt
		// The bill is made today, at today's tax: a quote's date and validity are not a bill's date and due date.
		result.Date, result.DueDate = result.CreatedAt.In(time.FixedZone("IST", 19800)).Format("2006-01-02"), ""
		if e = a.priceLines(ctx, tenant(c), &result); e != nil {
			return e
		}
		if e = a.priceAffiliate(ctx, tenant(c), &result); e != nil {
			return e
		}
		if result.Balance, e = a.postInvoice(ctx, c, result); e != nil {
			return e
		}
		if e = a.shareInvoice(ctx, tenant(c), &result); e != nil {
			return e
		}
		if e = a.saveRecord(ctx, result); e != nil {
			return e
		}
		more, e := a.syncCommission(ctx, c, result, true)
		if e != nil {
			return e
		}
		extra = append(extra, more...)
		after := r
		after.Status = map[string]string{"estimates": "converted", "orders": "completed"}[kind]
		after.ConvertedID = result.ID
		after.UpdatedAt = result.CreatedAt
		set := bson.M{"status": after.Status, "conv_id": result.ID, "u_at": result.CreatedAt}
		// Converted estimates auto-remove from the estimates list so they don't linger beside the issued invoice.
		if kind == "estimates" {
			by := actor(c).ID
			after.IsDelete, after.DeletedAt, after.DeletedBy = true, &result.CreatedAt, by
			set["is_delete"], set["d_at"], set["d_by"] = true, result.CreatedAt, by
		}
		if _, e = a.col(kind).UpdateOne(ctx, bson.M{"_id": r.ID, "tid": tenant(c)}, bson.M{"$set": set}); e != nil {
			return e
		}
		// Invoiced, the order is done: its reminder closes.
		if e = a.syncOrderReminder(ctx, after); e != nil {
			return e
		}
		if e = a.auditChange(ctx, c, "created invoices", "invoices", result.ID, result.Code+" · from "+r.Code, nil, result); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "converted "+strings.TrimSuffix(kind, "s"), kind, r.ID, result.Code, r, after)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	a.indexRecords(append(extra, result)...)
	a.emitShared("", result)
	if result.Type == "purchase" {
		ok(c, 201, "Purchase invoice "+result.Code+" issued. Stock and the supplier balance are posted.", result)
		return
	}
	ok(c, 201, "Invoice "+result.Code+" issued. Stock and the customer balance are posted.", result)
}

// adjustStock adds or removes weight (milligrams). Products hold weight per touch;
// a new touch starts a new stock line, which is how it joins any matching stock group.
func (a *App) adjustStock(c *gin.Context) {
	kind := c.Param("kind")
	if kind == "racks" {
		a.rackStock(c)
		return
	}
	if kind != "products" {
		fail(c, 404, "Unsupported action")
		return
	}
	if !requireWrite(c, kind) {
		return
	}
	var in struct {
		Delta    int64  `json:"delta"`
		Pieces   int64  `json:"pieces"` // imitation metals only
		TouchBps int64  `json:"touchBps"`
		Reason   string `json:"reason"`
	}
	if c.ShouldBindJSON(&in) != nil || (in.Delta == 0 && in.Pieces == 0) || abs(in.Delta) > maxWeight || abs(in.Pieces) > 1000000 || len(strings.TrimSpace(in.Reason)) < 3 || len(in.Reason) > 500 || in.TouchBps < 0 || in.TouchBps > 10000 {
		fail(c, 400, "Enter a non-zero weight, a touch of 0.01–100% and a reason of at least 3 characters")
		return
	}
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		r, e := a.getRecord(ctx, tenant(c), kind, c.Param("id"))
		if e != nil {
			return e
		}
		s, e := a.settingsFor(ctx, tenant(c))
		if e != nil {
			return e
		}
		imitation := isImitation(s, r.Metal)
		if !imitation {
			in.Pieces = 0
		}
		if !validTouch(imitation, in.TouchBps) || (in.Delta == 0 && in.Pieces == 0) {
			return touchError(r.Metal, imitation)
		}
		_, e = a.changeStock(ctx, c, r, in.TouchBps, in.Delta, in.Pieces, in.Reason)
		return e
	})
	if err != nil {
		operationError(c, err)
		return
	}
	ok(c, 200, "Stock saved", nil)
}

// rackStock places scanned product weight on a rack and adds the same weight to the product's
// stock at that touch, in one transaction; a write conflict retries it with fresh documents.
// keepStock places weight already in stock, so only the rack changes.
func (a *App) rackStock(c *gin.Context) {
	if !requireWrite(c, "racks") || !requireWrite(c, "products") {
		return
	}
	var in struct {
		ProductID string `json:"productId"`
		TouchBps  int64  `json:"touchBps"`
		WeightMg  int64  `json:"weightMg"`
		Pieces    int64  `json:"pieces"` // racks that count pieces
		KeepStock bool   `json:"keepStock"`
		Remove    bool   `json:"remove"`
	}
	if c.ShouldBindJSON(&in) != nil || in.ProductID == "" || in.TouchBps < 0 || in.TouchBps > 10000 || in.WeightMg < 0 || in.WeightMg > maxWeight || in.Pieces < 0 || in.Pieces > 1000000 || in.WeightMg+in.Pieces == 0 {
		fail(c, 400, "Scan a product, then enter a touch of 0.01–100% and a weight")
		return
	}
	var rack, product Record
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		r, e := a.getRecord(ctx, tenant(c), "racks", c.Param("id"))
		if e != nil {
			return e
		}
		p, e := a.getRecord(ctx, tenant(c), "products", in.ProductID)
		if e != nil {
			return businessError("The scanned product is unavailable")
		}
		s, e := a.settingsFor(ctx, tenant(c))
		if e != nil {
			return e
		}
		imitation := isImitation(s, r.Metal)
		if !validTouch(imitation, in.TouchBps) {
			return touchError(r.Metal, imitation)
		}
		// The rack takes what it counts; a precious metal's pieces are the rack's own count, not stock.
		weight, pieces := rackHolds(r, imitation)
		if !weight {
			in.WeightMg = 0
		}
		if !pieces {
			in.Pieces = 0
		}
		if in.WeightMg+in.Pieces < 1 || (weight && !pieces && in.WeightMg < 1) || (pieces && !weight && in.Pieces < 1) {
			return businessError("Rack " + r.Name + " counts " + rackQtyWords(weight, pieces) + "; enter that")
		}
		stockPcs := in.Pieces
		if !imitation {
			stockPcs = 0
		}
		sign := int64(1)
		detail := fmt.Sprintf("%s: +%s%s · placed on rack %s", p.Code, qtyLabel(in.WeightMg, in.Pieces), touchAt(in.TouchBps), r.Name)
		if in.Remove {
			sign = -1
			detail = fmt.Sprintf("%s: -%s%s · removed from rack %s", p.Code, qtyLabel(in.WeightMg, in.Pieces), touchAt(in.TouchBps), r.Name)
		}
		product = p
		if in.KeepStock {
			if !in.Remove {
				if e = a.checkPlaced(ctx, tenant(c), p, in.TouchBps, in.WeightMg, stockPcs); e != nil {
					return e
				}
			}
		} else if in.WeightMg > 0 || stockPcs > 0 {
			if ok, e := a.moveStock(ctx, tenant(c), p.ID, in.TouchBps, sign*in.WeightMg, sign*stockPcs); e != nil || !ok {
				if in.Remove && e == nil {
					held := stockAt(p, in.TouchBps)
					return businessError(fmt.Sprintf("Cannot remove %s of %s%s from %s and product stock: %s only holds %s in stock%s (some stock may have already been billed on an invoice, used in a work, or adjusted elsewhere).", qtyLabel(in.WeightMg, stockPcs), p.Name, touchAt(in.TouchBps), r.Name, p.Name, qtyLabel(held.WeightMg, held.Pieces), touchAt(in.TouchBps)))
				}
				return cmp.Or(e, error(businessError("Stock changed while saving; retry")))
			}
			if product, e = a.getRecord(ctx, tenant(c), "products", p.ID); e != nil {
				return e
			}
			if e = a.auditChange(ctx, c, "adjusted stock", "products", p.ID, detail, p, product); e != nil {
				return e
			}
		}
		rack, e = a.moveRack(ctx, c, r.ID, p.ID, in.TouchBps, sign*in.WeightMg, sign*in.Pieces, detail)
		return e
	})
	if err != nil {
		operationError(c, err)
		return
	}
	a.indexRecords(rack, product)
	message := fmt.Sprintf("Added %s of %s to rack %s and to stock", qtyLabel(in.WeightMg, in.Pieces), product.Name, rack.Name)
	if in.Remove {
		message = fmt.Sprintf("Removed %s of %s from rack %s and from stock", qtyLabel(in.WeightMg, in.Pieces), product.Name, rack.Name)
		if in.KeepStock || (in.WeightMg == 0 && in.TouchBps > 0) {
			message = fmt.Sprintf("Removed %s of %s from rack %s", qtyLabel(in.WeightMg, in.Pieces), product.Name, rack.Name)
		}
	} else if in.KeepStock || (in.WeightMg == 0 && in.TouchBps > 0) {
		message = fmt.Sprintf("Placed %s of %s on rack %s", qtyLabel(in.WeightMg, in.Pieces), product.Name, rack.Name)
	}
	ok(c, 200, message, a.named(c.Request.Context(), rack))
}

// moveRack puts weight and pieces of a product at one touch on a rack (positive) or takes them off
// (negative), and audits the rack. Product stock is not touched; callers move it when it changes too.
// A line holding nothing more leaves the rack.
func (a *App) moveRack(ctx context.Context, c *gin.Context, rackID, productID string, touchBps, delta, pcs int64, detail string) (Record, error) {
	r, e := a.getRecord(ctx, tenant(c), "racks", rackID)
	if e != nil {
		return r, businessError("A selected rack is unavailable")
	}
	before := r
	r.RackItems = slices.Clone(r.RackItems)
	r.Fills = slices.Clone(r.Fills)
	now := time.Now().UTC().Truncate(time.Millisecond)
	i := slices.IndexFunc(r.RackItems, func(x RackItem) bool { return x.ProductID == productID && x.TouchBps == touchBps })
	held := RackItem{}
	if i >= 0 {
		held = r.RackItems[i]
	}
	switch {
	case held.WeightMg+delta < 0 || held.Pieces+pcs < 0 || (i < 0 && delta <= 0 && pcs <= 0):
		return r, businessError(fmt.Sprintf("Cannot remove %s from %s: %s only holds %s of that product%s (it may have already been billed on an invoice, shifted to another rack, or trimmed when product stock dropped).", qtyLabel(-min(delta, 0), -min(pcs, 0)), r.Name, r.Name, qtyLabel(held.WeightMg, held.Pieces), touchAt(touchBps)))
	case i >= 0 && held.WeightMg+delta == 0 && held.Pieces+pcs == 0:
		r.RackItems = slices.Delete(r.RackItems, i, i+1)
	case i >= 0:
		r.RackItems[i].WeightMg += delta
		r.RackItems[i].Pieces += pcs
		r.RackItems[i].UsedAt = now
		if delta > 0 || pcs > 0 {
			r.RackItems[i].AddedAt = now
		}
	default:
		r.RackItems = append(r.RackItems, RackItem{ProductID: productID, TouchBps: touchBps, WeightMg: delta, Pieces: pcs, AddedAt: now, UsedAt: now})
	}
	markFill(&r, productID, touchBps, held, delta, pcs)
	if e = a.fillRack(ctx, tenant(c), &r); e != nil {
		return r, e
	}
	if e = validateRecord(r); e != nil {
		return r, e
	}
	r.UpdatedAt = now
	if e = a.saveRecord(ctx, r); e != nil {
		return r, e
	}
	return r, a.auditChange(ctx, c, "updated racks", "racks", r.ID, detail, before, r)
}

// markFill keeps a normal rack's refill marks as the stats service does (records_ext.rs, mark_fill): stock coming on
// raises the line's mark to what the rack now holds; stock leaving on a bill or a trim leaves the mark (set to what
// the rack held before, if it had none), so mark − now is what a temporary rack can refill. Temporary racks and boxes
// keep none.
func markFill(r *Record, productID string, touchBps int64, held RackItem, delta, pcs int64) {
	if r.Temp || r.Box {
		r.Fills = nil
		return
	}
	i := slices.IndexFunc(r.Fills, func(x RackItem) bool { return x.ProductID == productID && x.TouchBps == touchBps })
	nowWt, nowPcs := held.WeightMg+delta, held.Pieces+pcs
	switch {
	case (delta > 0 || pcs > 0) && i < 0:
		r.Fills = append(r.Fills, RackItem{ProductID: productID, TouchBps: touchBps, WeightMg: nowWt, Pieces: nowPcs})
	case delta > 0 || pcs > 0:
		r.Fills[i].WeightMg, r.Fills[i].Pieces = max(r.Fills[i].WeightMg, nowWt), max(r.Fills[i].Pieces, nowPcs)
	case i < 0 && (held.WeightMg > 0 || held.Pieces > 0):
		r.Fills = append(r.Fills, RackItem{ProductID: productID, TouchBps: touchBps, WeightMg: held.WeightMg, Pieces: held.Pieces})
	}
}

// shiftRack moves product weight at one touch from this rack to another; product stock stays as it is.
func (a *App) shiftRack(c *gin.Context) {
	if c.Param("kind") != "racks" {
		fail(c, 404, "Unsupported action")
		return
	}
	if !requireWrite(c, "racks") {
		return
	}
	var in struct {
		ToRackID  string `json:"toRackId"`
		ProductID string `json:"productId"`
		TouchBps  int64  `json:"touchBps"`
		WeightMg  int64  `json:"weightMg"`
		Pieces    int64  `json:"pieces"` // racks that count pieces
	}
	if c.ShouldBindJSON(&in) != nil || in.ToRackID == "" || in.ToRackID == c.Param("id") || in.ProductID == "" || in.WeightMg < 0 || in.WeightMg > maxWeight || in.Pieces < 0 || in.Pieces > 1000000 || in.WeightMg+in.Pieces == 0 {
		fail(c, 400, "Choose a product line, a weight above zero and another rack")
		return
	}
	var from, to Record
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		r, e := a.getRecord(ctx, tenant(c), "racks", c.Param("id"))
		if e != nil {
			return e
		}
		target, e := a.getRecord(ctx, tenant(c), "racks", in.ToRackID)
		if e != nil {
			return businessError("The rack to shift to is unavailable")
		}
		if target.Metal != r.Metal {
			return businessError("Rack " + target.Name + " holds " + string(target.Metal) + ", not " + string(r.Metal))
		}
		s, e := a.settingsFor(ctx, tenant(c))
		if e != nil {
			return e
		}
		if weight, pieces := rackHolds(target, isImitation(s, target.Metal)); (in.WeightMg > 0 && !weight) || (in.Pieces > 0 && !pieces) {
			return businessError("Rack " + target.Name + " counts " + rackQtyWords(weight, pieces) + " only")
		}
		detail := fmt.Sprintf("Shifted %s%s from rack %s to rack %s", qtyLabel(in.WeightMg, in.Pieces), touchAt(in.TouchBps), r.Name, target.Name)
		if from, e = a.moveRack(ctx, c, r.ID, in.ProductID, in.TouchBps, -in.WeightMg, -in.Pieces, detail); e != nil {
			return e
		}
		to, e = a.moveRack(ctx, c, target.ID, in.ProductID, in.TouchBps, in.WeightMg, in.Pieces, detail)
		return e
	})
	if err != nil {
		operationError(c, err)
		return
	}
	a.indexRecords(from, to)
	ok(c, 200, fmt.Sprintf("Shifted %s to rack %s", qtyLabel(in.WeightMg, in.Pieces), to.Name), a.named(c.Request.Context(), from))
}

// canSoftDelete: every record except the built-in Self employee and a metal stock entry made by a fine payment.
// Posted ones are reversed as they are deleted; customers and products in use are kept (archiveRecord checks).
func canSoftDelete(r Record) bool {
	return (r.Kind != "commodities" || r.PaymentID == "") && !isSelfEmployee(r)
}
