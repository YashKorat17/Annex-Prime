package app

import (
	"context"
	"errors"
	"fmt"
	"regexp"
	"strconv"
	"strings"

	"github.com/gin-gonic/gin"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// The root console's view of every company's own data (/api/root/companies/:tid/data), read only: the records of each
// kind the company keeps (customers, products, invoices and the rest of kinds), and what it lists and orders on the
// AnnexOne Shop. Deleted records stay out; settled ones are in, as the company's history. Nothing here changes data.

// Shop kinds the root console reads beside the records: a company's listings, and the orders it placed or took.
const (
	rootShopListings = "listings"
	rootShopOrders   = "shop-orders"
	// rootActivity: the company's activity log, every person's entries, the master console's too.
	rootActivity = "activity"
)

// rootDataScope is every record of the company that is not deleted.
func rootDataScope(tid string) bson.M { return bson.M{"tid": tid, "is_delete": bson.M{"$ne": true}} }

// rootTenant reads the company a root data route names.
func (a *App) rootTenant(c *gin.Context) (Company, bool) {
	var co Company
	err := a.readCompany(c.Request.Context(), c.Param("tid"), &co)
	if errors.Is(err, mongo.ErrNoDocuments) {
		fail(c, 404, "No such company")
		return co, false
	}
	if err != nil {
		dbError(c, err)
		return co, false
	}
	return co, true
}

// rootCompanyData: GET /root/companies/:tid/data, the company and how many of each kind of record it keeps.
func (a *App) rootCompanyData(c *gin.Context) {
	co, found := a.rootTenant(c)
	if !found {
		return
	}
	ctx := c.Request.Context()
	counts := map[string]int64{}
	for kind := range kinds {
		n, err := a.col(kind).CountDocuments(ctx, rootDataScope(co.ID))
		if err != nil {
			dbError(c, err)
			return
		}
		counts[kind] = n
	}
	if _, n, err := a.shop.SellerListings(ctx, co.ID, 0, 1); err == nil {
		counts[rootShopListings] = n
	}
	if _, n, err := a.shop.CompanyOrders(ctx, co.ID, 0, 1); err == nil {
		counts[rootShopOrders] = n
	}
	if n, err := a.db.Collection("audit").CountDocuments(ctx, bson.M{"tid": co.ID}); err == nil {
		counts[rootActivity] = n
	}
	ok(c, 200, co.Name, gin.H{"company": co, "counts": counts})
}

// rootCompanyRecords: GET /root/companies/:tid/data/:kind?q=&page=&limit=, one kind of the company's records (or its
// shop listings, or shop orders), newest first, a page at a time; q searches records as the company's own lists do.
func (a *App) rootCompanyRecords(c *gin.Context) {
	co, found := a.rootTenant(c)
	if !found {
		return
	}
	kind := c.Param("kind")
	page, _ := strconv.ParseInt(c.DefaultQuery("page", "1"), 10, 64)
	limit, _ := strconv.ParseInt(c.DefaultQuery("limit", "50"), 10, 64)
	if page < 1 || page > 1000 || limit < 1 || limit > 200 {
		fail(c, 400, "Page must be 1–1000 and limit 1–200")
		return
	}
	ctx, skip := c.Request.Context(), (page-1)*limit
	reply := func(rows any, total int64) {
		c.JSON(200, gin.H{"message": fmt.Sprintf("%d %s", total, kind), "data": rows, "total": total, "page": page, "limit": limit})
	}
	switch kind {
	case rootShopListings:
		rows, total, err := a.shop.SellerListings(ctx, co.ID, skip, limit)
		if err != nil {
			dbError(c, err)
			return
		}
		reply(rows, total)
		return
	case rootShopOrders:
		rows, total, err := a.shop.CompanyOrders(ctx, co.ID, skip, limit)
		if err != nil {
			dbError(c, err)
			return
		}
		reply(rows, total)
		return
	case rootActivity:
		rows, total, err := a.activityPage(ctx, co.ID, c.Query("q"), skip, limit)
		if err != nil {
			operationError(c, err)
			return
		}
		reply(rows, total)
		return
	}
	if _, known := kinds[kind]; !known {
		fail(c, 404, "Unknown module")
		return
	}
	filter := rootDataScope(co.ID)
	if q := strings.TrimSpace(c.Query("q")); q != "" {
		if len(q) > 100 {
			fail(c, 400, "Search is too long")
			return
		}
		or, err := a.textFilter(ctx, co.ID, q)
		if err != nil {
			dbError(c, err)
			return
		}
		filter["$or"] = or
	}
	total, err := a.col(kind).CountDocuments(ctx, filter)
	if err != nil {
		dbError(c, err)
		return
	}
	rows, err := a.findRecords(ctx, kind, filter, options.Find().SetSort(bson.D{{Key: "c_at", Value: -1}, {Key: "_id", Value: 1}}).SetSkip(skip).SetLimit(limit))
	if err != nil {
		dbError(c, err)
		return
	}
	a.withNames(ctx, rows)
	reply(rows, total)
}

// rootActivityAll: GET /root/activity?q=&page=&limit=, every company's activity log in one list, newest first: every
// person's sign-ins and changes in the app, and what was done on the master console. Each row names its company.
func (a *App) rootActivityAll(c *gin.Context) {
	page, _ := strconv.ParseInt(c.DefaultQuery("page", "1"), 10, 64)
	limit, _ := strconv.ParseInt(c.DefaultQuery("limit", "50"), 10, 64)
	if page < 1 || page > 1000 || limit < 1 || limit > 200 {
		fail(c, 400, "Page must be 1–1000 and limit 1–200")
		return
	}
	ctx := c.Request.Context()
	rows, total, err := a.activityPage(ctx, "", c.Query("q"), (page-1)*limit, limit)
	if err != nil {
		operationError(c, err)
		return
	}
	names := map[string]string{}
	for i, r := range rows {
		if _, known := names[r.TenantID]; !known && r.TenantID != "" {
			var co Company
			if a.readCompany(ctx, r.TenantID, &co) == nil {
				names[r.TenantID] = co.Name
			} else {
				names[r.TenantID] = ""
			}
		}
		rows[i].Company = names[r.TenantID]
	}
	c.JSON(200, gin.H{"message": fmt.Sprintf("%d entries", total), "data": rows, "total": total, "page": page, "limit": limit})
}

// activityPage is one page of activity-log entries, newest first, without the records' before and after: one
// company's (tid) or every company's (tid blank), those whose person, action or details hold q.
func (a *App) activityPage(ctx context.Context, tid, q string, skip, limit int64) ([]Audit, int64, error) {
	filter := bson.M{}
	if tid != "" {
		filter["tid"] = tid
	}
	if q = strings.TrimSpace(q); q != "" {
		if len(q) > 100 {
			return nil, 0, businessError("Search is too long")
		}
		pattern := bson.M{"$regex": regexp.QuoteMeta(q), "$options": "i"}
		filter["$or"] = bson.A{bson.M{"actor": pattern}, bson.M{"act_em": pattern}, bson.M{"action": pattern}, bson.M{"detail": pattern}, bson.M{"ip": pattern}, bson.M{"rec_id": q}}
	}
	total, err := a.db.Collection("audit").CountDocuments(ctx, filter)
	if err != nil {
		return nil, 0, err
	}
	cur, err := a.db.Collection("audit").Find(ctx, filter, options.Find().SetSort(bson.D{{Key: "at", Value: -1}, {Key: "_id", Value: -1}}).SetSkip(skip).SetLimit(limit).SetProjection(bson.M{"before": 0, "after": 0}))
	if err != nil {
		return nil, 0, err
	}
	rows := []Audit{}
	if err = cur.All(ctx, &rows); err != nil {
		return nil, 0, err
	}
	return rows, total, nil
}
