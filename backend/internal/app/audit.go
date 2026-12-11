package app

import (
	"cmp"
	"context"
	"encoding/json"
	"fmt"
	"reflect"
	"slices"
	"sort"
	"strconv"
	"strings"
	"time"
	"unicode/utf8"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"annexprime/backend/internal/docdb/options"
)

// Snapshots use the public JSON model, which deliberately excludes password
// hashes and internal session credentials. The recursive denylist also protects
// future map-based audit inputs from accidentally persisting credentials.
func auditSnapshot(value any) (map[string]any, error) {
	result := map[string]any{}
	if value == nil {
		return result, nil
	}
	raw, err := json.Marshal(value)
	if err != nil {
		return nil, err
	}
	if err = json.Unmarshal(raw, &result); err != nil {
		return nil, err
	}
	if result == nil {
		result = map[string]any{}
	}
	// Replies leave out a record's deletion and settlement (see Record); the log keeps them as changes.
	r, isRecord := value.(Record)
	if p, isPointer := value.(*Record); isPointer && p != nil {
		r, isRecord = *p, true
	}
	if isRecord && r.IsDelete {
		result["is_delete"] = true
	}
	if isRecord && r.IsSettle {
		result["is_settle"] = true
	}
	sanitizeAuditMap(result)
	return result, nil
}
func sanitizeAuditMap(value map[string]any) {
	for key, item := range value {
		normalized := strings.ToLower(strings.ReplaceAll(strings.ReplaceAll(key, "_", ""), "-", ""))
		if strings.Contains(normalized, "password") || strings.Contains(normalized, "secret") || strings.Contains(normalized, "token") || strings.Contains(normalized, "cookie") || normalized == "authorization" {
			delete(value, key)
			continue
		}
		switch v := item.(type) {
		case map[string]any:
			sanitizeAuditMap(v)
		case []any:
			for _, entry := range v {
				if obj, ok := entry.(map[string]any); ok {
					sanitizeAuditMap(obj)
				}
			}
		}
	}
}
func auditChanges(before, after map[string]any) []AuditChange {
	keys := map[string]bool{}
	for k := range before {
		keys[k] = true
	}
	for k := range after {
		keys[k] = true
	}
	sorted := make([]string, 0, len(keys))
	for k := range keys {
		sorted = append(sorted, k)
	}
	sort.Strings(sorted)
	changes := []AuditChange{}
	for _, key := range sorted {
		old, oldOK := before[key]
		next, nextOK := after[key]
		if oldOK != nextOK || !reflect.DeepEqual(old, next) {
			changes = append(changes, AuditChange{Field: key, Before: old, After: next})
		}
	}
	return changes
}
func boundAuditText(value string, limit int) string {
	if len(value) <= limit {
		return value
	}
	value = value[:limit]
	for !utf8.ValidString(value) {
		value = value[:len(value)-1]
	}
	return value
}
func (a *App) auditChange(ctx context.Context, c *gin.Context, action, entity, id, detail string, before, after any) error {
	old, err := auditSnapshot(before)
	if err != nil {
		return err
	}
	next, err := auditSnapshot(after)
	if err != nil {
		return err
	}
	u := actor(c)
	event := Audit{ID: uuid.NewString(), TenantID: tenant(c), Actor: u.Name, ActorID: u.ID, ActorEmail: u.Email, ActorRole: u.Role, Action: action, Entity: entity, RecordID: id, Detail: detail, At: time.Now().UTC(), RequestID: c.Writer.Header().Get("X-Request-ID"), IP: c.ClientIP(), UserAgent: boundAuditText(c.Request.UserAgent(), 512), Method: c.Request.Method, Path: boundAuditText(c.Request.URL.Path, 1024), Before: old, After: next, Changes: auditChanges(old, next), Master: a.onMaster(c)}
	return a.saveAudit(ctx, event)
}
func (a *App) listAudit(c *gin.Context) {
	if c.Query("entity") == "products" && c.Query("recordId") != "" && c.Query("action") == "adjusted stock" {
		if !requireRead(c, "products") {
			return
		}
	} else if !requireWrite(c, "team") {
		return
	}
	page, err := strconv.ParseInt(c.DefaultQuery("page", "1"), 10, 64)
	if err != nil || page < 1 || page > 500 {
		fail(c, 400, "Audit page must be 1–500")
		return
	}
	limit, good := listLimit(c, 200)
	if !good {
		return
	}
	// The app's activity log is the company's own work in the app; what the root account does on the master console
	// (every company's accounts, plans, data and backups) is listed there alone (rootActivity).
	filter := bson.M{"tid": tenant(c), "$nor": masterEntries}
	for key, field := range map[string]string{"actorId": "act_id", "entity": "entity", "recordId": "rec_id", "action": "action"} {
		if value := c.Query(key); value != "" {
			if len(value) > 100 {
				fail(c, 400, "Audit filter is too long")
				return
			}
			filter[field] = value
		}
	}
	bounds := bson.M{}
	for key, op := range map[string]string{"from": "$gte", "to": "$lt"} {
		if value := c.Query(key); value != "" {
			date, e := time.ParseInLocation("2006-01-02", value, time.FixedZone("IST", 19800))
			if e != nil {
				fail(c, 400, "Audit dates must use YYYY-MM-DD")
				return
			}
			if key == "to" {
				date = date.AddDate(0, 0, 1)
			}
			bounds[op] = date
		}
	}
	if len(bounds) > 0 {
		filter["at"] = bounds
	}
	// The list leaves out each entry's full record before and after, the bulk of it; getAudit sends them for one entry.
	cur, err := a.db.Collection("audit").Find(c.Request.Context(), filter, options.Find().SetSort(bson.D{{Key: "at", Value: -1}, {Key: "_id", Value: -1}}).SetSkip((page-1)*limit).SetLimit(limit).SetProjection(bson.M{"before": 0, "after": 0}))
	if err != nil {
		dbError(c, err)
		return
	}
	rows := []Audit{}
	if err = cur.All(c.Request.Context(), &rows); err != nil {
		dbError(c, err)
		return
	}
	var total int64
	if int64(len(rows)) < limit {
		total = (page-1)*limit + int64(len(rows))
	} else {
		countKey := fmt.Sprintf("audit:%d:%s:%s:%s:%s:%s:%s:%s", a.auditGen.Load(), tenant(c), c.Query("actorId"), c.Query("entity"), c.Query("recordId"), c.Query("action"), c.Query("from"), c.Query("to"))
		if rawCnt, cached := a.hotAuditCount.get(countKey); cached && len(rawCnt) > 0 {
			if v, err := strconv.ParseInt(string(rawCnt), 10, 64); err == nil {
				total = v
				c.JSON(200, gin.H{"data": rows, "total": total, "page": page, "limit": limit})
				return
			}
		}
		total, err = a.db.Collection("audit").CountDocuments(c.Request.Context(), filter)
		if err != nil {
			dbError(c, err)
			return
		}
		a.hotAuditCount.put(countKey, []byte(strconv.FormatInt(total, 10)))
	}
	c.JSON(200, gin.H{"data": rows, "total": total, "page": page, "limit": limit})
}

// masterEntries matches what was done on the master console: marked so since v1.8, and before that known by the
// root console's and backups' paths.
var masterEntries = bson.A{bson.M{"mst": true}, bson.M{"path": bson.M{"$regex": "^/api/(root|backups)(/|$)"}}}

// getAudit is one activity log entry in full, with the record before and after the change.
func (a *App) getAudit(c *gin.Context) {
	if !requireWrite(c, "team") {
		return
	}
	var event Audit
	if err := a.db.Collection("audit").FindOne(c.Request.Context(), bson.M{"_id": c.Param("id"), "tid": tenant(c), "$nor": masterEntries}).Decode(&event); err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, event.Action, event)
}

// rackHistoryItem tracks one product's presence and last movement inside a rack.
type rackHistoryProduct struct {
	ProductID       string    `json:"productId"`
	ProductName     string    `json:"productName"`
	ProductCode     string    `json:"productCode,omitempty"`
	TouchBps        int64     `json:"touchBps"`
	InRackNow       bool      `json:"inRackNow"`
	CurrentWeightMg int64     `json:"currentWeightMg"`
	CurrentPieces   int64     `json:"currentPieces"`
	LastWeightMg    int64     `json:"lastWeightMg"`
	LastPieces      int64     `json:"lastPieces"`
	LastAction      string    `json:"lastAction"`
	LastDetail      string    `json:"lastDetail"`
	LastAt          time.Time `json:"lastAt"`
}

type rackHistoryDelta struct {
	ProductID      string `json:"productId"`
	ProductName    string `json:"productName"`
	TouchBps       int64  `json:"touchBps"`
	BeforeWeightMg int64  `json:"beforeWeightMg"`
	AfterWeightMg  int64  `json:"afterWeightMg"`
	DeltaWeightMg  int64  `json:"deltaWeightMg"`
	BeforePieces   int64  `json:"beforePieces"`
	AfterPieces    int64  `json:"afterPieces"`
	DeltaPieces    int64  `json:"deltaPieces"`
}

type rackHistoryEvent struct {
	ID        string             `json:"id"`
	At        time.Time          `json:"at"`
	Actor     string             `json:"actor"`
	ActorRole string             `json:"actorRole,omitempty"`
	Action    string             `json:"action"`
	Detail    string             `json:"detail"`
	Items     []rackHistoryDelta `json:"items,omitempty"`
}

func auditRackItems(raw any) []RackItem {
	if raw == nil {
		return nil
	}
	b, err := json.Marshal(raw)
	if err != nil {
		return nil
	}
	var out []RackItem
	if json.Unmarshal(b, &out) != nil {
		return nil
	}
	return out
}

type fineHistoryItem struct {
	ID           string    `json:"id"`
	At           time.Time `json:"at"`
	Actor        string    `json:"actor,omitempty"`
	Detail       string    `json:"detail"`
	BeforeFineMg int64     `json:"beforeFineMg"`
	AfterFineMg  int64     `json:"afterFineMg"`
	DeltaFineMg  int64     `json:"deltaFineMg"`
}

func auditInt64(raw any) int64 {
	switch v := raw.(type) {
	case int64:
		return v
	case int32:
		return int64(v)
	case int:
		return int64(v)
	case float64:
		return int64(v)
	}
	return 0
}

func auditMetalMap(raw any, metal string) int64 {
	m, ok := raw.(bson.M)
	if ok {
		return auditInt64(m[metal])
	}
	if gm, ok := raw.(map[string]any); ok {
		return auditInt64(gm[metal])
	}
	b, err := json.Marshal(raw)
	if err != nil {
		return 0
	}
	var parsed map[string]int64
	if json.Unmarshal(b, &parsed) == nil {
		return parsed[metal]
	}
	return 0
}

func auditFineDelta(changes []AuditChange, metal Metal) (beforeMg, afterMg int64, changed bool) {
	if metal == "" {
		return 0, 0, false
	}
	field := "closingFine"
	switch metal {
	case "Gold":
		field = "closingFineGoldMg"
	case "Silver":
		field = "closingFineSilverMg"
	}
	for _, ch := range changes {
		if ch.Field != field {
			continue
		}
		if field == "closingFine" {
			beforeMg = auditMetalMap(ch.Before, string(metal))
			afterMg = auditMetalMap(ch.After, string(metal))
		} else {
			beforeMg = auditInt64(ch.Before)
			afterMg = auditInt64(ch.After)
		}
		if beforeMg != afterMg {
			return beforeMg, afterMg, true
		}
	}
	return 0, 0, false
}

// recordHistory returns historical movements for a rack or recent fine history for a customer/invoice/payment.
func (a *App) recordHistory(c *gin.Context) {
	kind := c.Param("kind")
	if kind == "customers" || kind == "invoices" || kind == "payments" {
		ctx, tid, recID := c.Request.Context(), tenant(c), c.Param("id")
		rec, err := a.getRecord(ctx, tid, kind, recID)
		if err != nil {
			dbError(c, err)
			return
		}
		customerID := recID
		if kind != "customers" {
			customerID = rec.CustomerID
		}
		metal := cmp.Or(Metal(c.Query("metal")), rec.Metal, Metal("Gold"))
		customer := rec
		if kind != "customers" && customerID != "" {
			customer, err = a.getRecord(ctx, tid, "customers", customerID)
			if err != nil {
				customer = Record{}
			}
		}
		cur, err := a.db.Collection("audit").Find(ctx,
			bson.M{"tid": tid, "entity": "customers", "rec_id": customerID, "action": "balance posted", "$nor": masterEntries},
			options.Find().SetSort(bson.D{{Key: "at", Value: -1}, {Key: "_id", Value: -1}}).SetLimit(40).SetProjection(bson.M{"before": 0, "after": 0}),
		)
		if err != nil {
			dbError(c, err)
			return
		}
		var rows []Audit
		if err = cur.All(ctx, &rows); err != nil {
			dbError(c, err)
			return
		}
		var rawItems []struct {
			reqID string
			item  fineHistoryItem
		}
		for _, row := range rows {
			bMg, aMg, ok := auditFineDelta(row.Changes, metal)
			if !ok {
				continue
			}
			rawItems = append(rawItems, struct {
				reqID string
				item  fineHistoryItem
			}{
				reqID: row.RequestID,
				item: fineHistoryItem{
					ID: row.ID, At: row.At, Actor: row.Actor, Detail: row.Detail,
					BeforeFineMg: bMg, AfterFineMg: aMg, DeltaFineMg: aMg - bMg,
				},
			})
		}
		// Collapse reversal + repost inside the same request (e.g. editing an invoice/payment) into one net entry.
		items := make([]fineHistoryItem, 0, 3)
		for i := 0; i < len(rawItems) && len(items) < 3; i++ {
			curEntry := rawItems[i]
			if curEntry.reqID != "" && i+1 < len(rawItems) && rawItems[i+1].reqID == curEntry.reqID {
				merged := curEntry.item
				merged.BeforeFineMg = rawItems[i+1].item.BeforeFineMg
				merged.DeltaFineMg = merged.AfterFineMg - merged.BeforeFineMg
				i++
				if merged.DeltaFineMg == 0 {
					continue
				}
				items = append(items, merged)
				continue
			}
			items = append(items, curEntry.item)
		}
		var fineAt time.Time
		if len(items) > 0 {
			fineAt = items[0].At
		} else if !customer.UpdatedAt.IsZero() {
			fineAt = customer.UpdatedAt
		}
		var docFineAt time.Time
		if rec.Balance != nil && !rec.Balance.At.IsZero() {
			docFineAt = rec.Balance.At
		} else if !rec.UpdatedAt.IsZero() {
			docFineAt = rec.UpdatedAt
		}
		ok(c, 200, "Fine history", gin.H{
			"currentFineMg": customer.closingFine(metal),
			"fineAt":        fineAt,
			"docFineAt":     docFineAt,
			"items":         items,
		})
		return
	}
	if kind != "racks" {
		fail(c, 404, "History is not available for this record kind")
		return
	}
	ctx, tid, rackID := c.Request.Context(), tenant(c), c.Param("id")
	rack, err := a.getRecord(ctx, tid, "racks", rackID)
	if err != nil {
		dbError(c, err)
		return
	}
	cur, err := a.db.Collection("audit").Find(ctx,
		bson.M{"tid": tid, "entity": "racks", "rec_id": rackID, "$nor": masterEntries},
		options.Find().SetSort(bson.D{{Key: "at", Value: -1}, {Key: "_id", Value: -1}}).SetLimit(250).SetProjection(bson.M{"before": 0, "after": 0}),
	)
	if err != nil {
		dbError(c, err)
		return
	}
	var rows []Audit
	if err = cur.All(ctx, &rows); err != nil {
		dbError(c, err)
		return
	}
	type key struct {
		productID string
		touchBps  int64
	}
	nowMap := map[key]RackItem{}
	pids := map[string]bool{}
	for _, it := range rack.RackItems {
		nowMap[key{it.ProductID, it.TouchBps}] = it
		if it.ProductID != "" {
			pids[it.ProductID] = true
		}
	}
	seenOrder := []key{}
	seen := map[key]*rackHistoryProduct{}
	events := make([]rackHistoryEvent, 0, len(rows))
	for _, row := range rows {
		var beforeItems, afterItems []RackItem
		hasRackDiff := false
		for _, ch := range row.Changes {
			if ch.Field == "rackItems" {
				beforeItems = auditRackItems(ch.Before)
				afterItems = auditRackItems(ch.After)
				hasRackDiff = true
				break
			}
		}
		ev := rackHistoryEvent{ID: row.ID, At: row.At, Actor: row.Actor, ActorRole: row.ActorRole, Action: row.Action, Detail: row.Detail}
		if hasRackDiff {
			bMap, aMap := map[key]RackItem{}, map[key]RackItem{}
			keys := []key{}
			addKey := func(k key) {
				if k.productID != "" && !slices.Contains(keys, k) {
					keys = append(keys, k)
					pids[k.productID] = true
				}
			}
			for _, it := range beforeItems {
				k := key{it.ProductID, it.TouchBps}
				bMap[k] = it
				addKey(k)
			}
			for _, it := range afterItems {
				k := key{it.ProductID, it.TouchBps}
				aMap[k] = it
				addKey(k)
			}
			for _, k := range keys {
				bIt, aIt := bMap[k], aMap[k]
				name := aIt.ProductName
				if name == "" {
					name = bIt.ProductName
				}
				dW, dP := aIt.WeightMg-bIt.WeightMg, aIt.Pieces-bIt.Pieces
				if dW != 0 || dP != 0 || aIt.ProductID != bIt.ProductID {
					ev.Items = append(ev.Items, rackHistoryDelta{
						ProductID: k.productID, ProductName: name, TouchBps: k.touchBps,
						BeforeWeightMg: bIt.WeightMg, AfterWeightMg: aIt.WeightMg, DeltaWeightMg: dW,
						BeforePieces: bIt.Pieces, AfterPieces: aIt.Pieces, DeltaPieces: dP,
					})
					if _, exists := seen[k]; !exists {
						curIt, inNow := nowMap[k]
						seenOrder = append(seenOrder, k)
						lastWt, lastPcs := bIt.WeightMg, bIt.Pieces
						if aIt.WeightMg > 0 || aIt.Pieces > 0 {
							lastWt, lastPcs = aIt.WeightMg, aIt.Pieces
						}
						seen[k] = &rackHistoryProduct{
							ProductID: k.productID, ProductName: name, TouchBps: k.touchBps,
							InRackNow: inNow, CurrentWeightMg: curIt.WeightMg, CurrentPieces: curIt.Pieces,
							LastWeightMg: lastWt, LastPieces: lastPcs, LastAction: row.Action, LastDetail: row.Detail, LastAt: row.At,
						}
					}
				}
			}
		}
		if hasRackDiff || len(events) == 0 || row.Action != "" {
			events = append(events, ev)
		}
	}
	idList := make([]string, 0, len(pids))
	for id := range pids {
		idList = append(idList, id)
	}
	prods, _ := a.recordsByID(ctx, tid, "products", idList)
	products := make([]rackHistoryProduct, 0, len(seenOrder))
	for _, k := range seenOrder {
		hp := seen[k]
		if p, found := prods[k.productID]; found {
			hp.ProductName, hp.ProductCode = p.Name, p.Code
		}
		products = append(products, *hp)
	}
	for i := range events {
		for j := range events[i].Items {
			if p, found := prods[events[i].Items[j].ProductID]; found {
				events[i].Items[j].ProductName = p.Name
			}
		}
	}
	ok(c, 200, "Rack history", gin.H{"products": products, "events": events})
}
