package app

import (
	"context"
	"encoding/json"
	"fmt"
	"reflect"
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
