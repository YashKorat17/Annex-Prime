package app

import (
	"regexp"
	"slices"
	"strconv"
	"strings"

	"github.com/gin-gonic/gin"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// AnnexOne Desktop's data API (/api/desktop/data): the designer picks where a layout's values come from and sees them
// as a print job of that record would carry them, so it shows what the API really sends, not only the samples.
//
//	GET /data                  the sources: each kind of record layouts print, with the layout types that print it
//	GET /data/:kind?q=&limit=  that kind's records, newest first, to pick one
//	GET /data/:kind/:id?type=  the values a layout of that type gets from the record (layoutData)

// DataSource is one kind of record a layout can print.
type DataSource struct {
	Kind  string   `json:"kind"`
	Label string   `json:"label"`
	Types []string `json:"types"`
	Path  string   `json:"path"`
}

// DataRecord is a record to pick in the designer.
type DataRecord struct {
	ID   string `json:"id"`
	Code string `json:"code,omitempty"`
	Name string `json:"name"`
	Sub  string `json:"sub,omitempty"`
}

var dataKindLabels = map[string]string{
	"products": "Products", "racks": "Racks", "customers": "Customers", "employees": "Employees", "invoices": "Invoices",
	"retail": "Retail invoices", "estimates": "Estimates", "orders": "Orders", "payments": "Payments", "works": "Works",
}

// dataSources: the kinds layout types print, in the order the types name them, each with its types.
func dataSources() []DataSource {
	out := []DataSource{}
	for _, t := range layoutTypes {
		for _, k := range t.Records {
			i := slices.IndexFunc(out, func(s DataSource) bool { return s.Kind == k })
			if i < 0 {
				out = append(out, DataSource{Kind: k, Label: cmpOr(dataKindLabels[k], k), Path: desktopAPI + "/data/" + k})
				i = len(out) - 1
			}
			out[i].Types = append(out[i].Types, t.Key)
		}
	}
	return out
}

func dataSourceOf(kind string) (DataSource, bool) {
	for _, s := range dataSources() {
		if s.Kind == kind {
			return s, true
		}
	}
	return DataSource{}, false
}

// desktopSources: GET /desktop/data, the sources the signed-in role may read.
func (a *App) desktopSources(c *gin.Context) {
	role := actor(c).Role
	out := slices.DeleteFunc(dataSources(), func(s DataSource) bool { return !canRead(role, s.Kind) })
	ok(c, 200, strconv.Itoa(len(out))+" data sources", out)
}

// desktopRecords: GET /desktop/data/:kind?q=&limit=, up to limit (20, at most 50) records of the kind, newest first; q
// finds them by code or name.
func (a *App) desktopRecords(c *gin.Context) {
	kind := c.Param("kind")
	if _, found := dataSourceOf(kind); !found {
		fail(c, 404, "Layouts do not print "+kind)
		return
	}
	if !requireRead(c, kind) {
		return
	}
	limit, err := strconv.Atoi(c.DefaultQuery("limit", "20"))
	if err != nil || limit < 1 || limit > 50 {
		fail(c, 400, "Limit must be 1–50")
		return
	}
	ctx := c.Request.Context()
	filter := bson.M{"tid": tenant(c), "is_delete": bson.M{"$ne": true}}
	if q := strings.TrimSpace(shortText(c.Query("q"), 60)); q != "" {
		like := bson.M{"$regex": regexp.QuoteMeta(q), "$options": "i"}
		or := bson.A{bson.M{"code": like}, bson.M{"name": like}}
		// A bill, payment or work by its party's name.
		if parties, e := a.nameIDs(ctx, tenant(c), q, "customers", "employees"); e == nil && len(parties) > 0 {
			or = append(or, bson.M{"cus_id": bson.M{"$in": parties}})
		}
		filter["$or"] = or
	}
	rows, err := a.findRecords(ctx, kind, filter, options.Find().SetSort(bson.D{{Key: "c_at", Value: -1}, {Key: "_id", Value: -1}}).SetLimit(int64(limit)))
	if err != nil {
		dbError(c, err)
		return
	}
	a.withNames(ctx, rows)
	out := make([]DataRecord, 0, len(rows))
	for _, r := range rows {
		sub := []string{}
		for _, s := range []string{r.Date, string(r.Metal), r.Group} {
			if s != "" {
				sub = append(sub, s)
			}
		}
		out = append(out, DataRecord{ID: r.ID, Code: r.Code, Name: cmpOr(r.Name, r.CustomerName, r.Code, r.ID), Sub: strings.Join(sub, " · ")})
	}
	ok(c, 200, strconv.Itoa(len(out))+" "+cmpOr(dataKindLabels[kind], kind), out)
}

// desktopRecordData: GET /desktop/data/:kind/:id?type=, what a layout of the type (blank: the first that prints the
// kind) gets from the record: data, as a print job of it carries it. web names the type's variables the server leaves
// to the web app, which sends them with the job when it prints (a bill's lines and totals, a statement's entries).
func (a *App) desktopRecordData(c *gin.Context) {
	kind, id := c.Param("kind"), c.Param("id")
	source, found := dataSourceOf(kind)
	if !found {
		fail(c, 404, "Layouts do not print "+kind)
		return
	}
	if !requireRead(c, kind) {
		return
	}
	typeKey := cmpOr(c.Query("type"), source.Types[0])
	t, found := layoutTypeOf(typeKey)
	if !found {
		fail(c, 400, "Unknown layout type "+typeKey)
		return
	}
	if !slices.Contains(t.Records, kind) {
		fail(c, 400, t.Name+" layouts do not print "+cmpOr(dataKindLabels[kind], kind))
		return
	}
	data, err := a.layoutData(c.Request.Context(), c, typeKey, kind, id)
	if err != nil {
		operationError(c, err)
		return
	}
	web := []string{}
	for _, v := range t.Variables {
		if _, sent := data[v.Key]; !sent {
			web = append(web, v.Key)
		}
	}
	ok(c, 200, t.Name+" from "+cmpOr(dataKindLabels[kind], kind), gin.H{"type": typeKey, "kind": kind, "id": id, "data": data, "web": web})
}
