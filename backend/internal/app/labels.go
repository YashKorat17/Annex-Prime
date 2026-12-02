package app

import (
	"context"
	"errors"
	"slices"
	"strconv"
	"strings"
	"time"
	"unicode/utf8"

	"annexprime/backend/internal/docdb"
	"annexprime/backend/internal/docdb/options"
	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
)

// Generated product barcode labels (/api/labels): when a weighed label is generated in Print label
// (ProductLabels.svelte), it is saved here and matched to the product's informational WeightRanges.
// Per-range piece counts and net weights are maintained in product_label_counts for <10 ms reads even
// when a product holds millions of generated labels. When an invoice scans that label (*N tag) and
// posts, the label is removed from here automatically; otherwise the user can remove it manually.

const maxWeightRanges = 50

// LabelRangeCount holds the pre-aggregated piece count and total net weight for one weight range.
type LabelRangeCount struct {
	Pieces int64 `bson:"pcs" json:"pieces"`
	NetMg  int64 `bson:"net" json:"netMg"`
}

// ProductLabelSummary is one O(1) document per product holding total and per-range piece counts.
type ProductLabelSummary struct {
	ID        string                     `bson:"_id" json:"-"`
	TenantID  string                     `bson:"tid" json:"-"`
	ProductID string                     `bson:"pro_id" json:"productId"`
	Total     LabelRangeCount            `bson:"tot" json:"total"`
	Ranges    map[string]LabelRangeCount `bson:"rng" json:"ranges"`
}

func summaryID(tid, pid string) string { return tid + "/" + pid }
func rangeKey(id string) string {
	if id == "" {
		return "_other"
	}
	return id
}

func (a *App) bumpLabelSummary(ctx context.Context, tid, pid, rngID string, deltaPcs, deltaNetMg int64) error {
	rk := rangeKey(rngID)
	_, err := a.col("product_label_counts").UpdateOne(ctx,
		bson.M{"_id": summaryID(tid, pid), "tid": tid},
		bson.M{
			"$setOnInsert": bson.M{"tid": tid, "pro_id": pid},
			"$inc": bson.M{
				"tot.pcs":             deltaPcs,
				"tot.net":             deltaNetMg,
				"rng." + rk + ".pcs": deltaPcs,
				"rng." + rk + ".net": deltaNetMg,
			},
		},
		options.UpdateOne().SetUpsert(true),
	)
	return err
}

// rebuildLabelSummary computes per-range piece counts for a product from product_labels once and caches it.
func (a *App) rebuildLabelSummary(ctx context.Context, tid, pid string, ranges []WeightRange) (ProductLabelSummary, error) {
	sum := ProductLabelSummary{
		ID:        summaryID(tid, pid),
		TenantID:  tid,
		ProductID: pid,
		Ranges:    map[string]LabelRangeCount{},
	}
	cur, err := a.col("product_labels").Find(ctx, bson.M{"tid": tid, "pro_id": pid},
		options.Find().SetProjection(bson.M{"net": 1}))
	if err != nil {
		return sum, err
	}
	var rows []struct {
		NetMg int64 `bson:"net"`
	}
	if err := cur.All(ctx, &rows); err != nil {
		return sum, err
	}
	for _, row := range rows {
		rk := rangeKey(matchWeightRange(ranges, row.NetMg))
		cur := sum.Ranges[rk]
		cur.Pieces++
		cur.NetMg += row.NetMg
		sum.Ranges[rk] = cur
		sum.Total.Pieces++
		sum.Total.NetMg += row.NetMg
	}
	_, err = a.col("product_label_counts").ReplaceOne(ctx, bson.M{"_id": sum.ID, "tid": tid}, sum, options.Replace().SetUpsert(true))
	return sum, err
}

// ProductLabel is one generated weighed label stored for tracking inside a product's weight ranges.
type ProductLabel struct {
	ID        string    `bson:"_id" json:"id"`
	TenantID  string    `bson:"tid" json:"-"`
	ProductID string    `bson:"pro_id" json:"productId"`
	Tag       string    `bson:"tag" json:"tag"`
	RangeID   string    `bson:"rng_id,omitempty" json:"rangeId,omitempty"`
	TouchBps  int64     `bson:"touch,omitempty" json:"touchBps,omitempty"`
	GrossMg   int64     `bson:"gross,omitempty" json:"grossMg,omitempty"`
	BagMg     int64     `bson:"bag,omitempty" json:"bagMg,omitempty"`
	NetMg     int64     `bson:"net" json:"netMg"`
	Size      string    `bson:"size,omitempty" json:"size,omitempty"`
	By        string    `bson:"by,omitempty" json:"by,omitempty"`
	CreatedAt time.Time `bson:"c_at" json:"createdAt"`
}

func cleanWeightRanges(in []WeightRange) ([]WeightRange, error) {
	if len(in) > maxWeightRanges {
		return nil, businessError("A product can have up to 50 weight ranges")
	}
	out := make([]WeightRange, 0, len(in))
	for _, r := range in {
		name := strings.TrimSpace(r.Name)
		if utf8.RuneCountInString(name) > 80 {
			return nil, businessError("Name a weight range in up to 80 characters")
		}
		if r.MinMg < 0 || r.MinMg > maxWeight || r.MaxMg < 0 || r.MaxMg > maxWeight {
			return nil, businessError("Weight range is outside the supported range")
		}
		if r.MaxMg > 0 && r.MaxMg < r.MinMg {
			return nil, businessError("Weight range maximum must be at least its minimum")
		}
		if name == "" && r.MinMg == 0 && r.MaxMg == 0 {
			continue
		}
		id := strings.TrimSpace(r.ID)
		if id == "" {
			id = uuid.NewString()
		}
		out = append(out, WeightRange{ID: id, Name: name, MinMg: r.MinMg, MaxMg: r.MaxMg})
	}
	if len(out) == 0 {
		return nil, nil
	}
	return out, nil
}

func matchWeightRange(ranges []WeightRange, netMg int64) string {
	for _, r := range ranges {
		if netMg >= r.MinMg && (r.MaxMg == 0 || netMg <= r.MaxMg) {
			return r.ID
		}
	}
	return ""
}

// listProductLabels: GET /api/labels?productId=&rangeId=&limit= lists active generated labels for a product, newest first.
func (a *App) listProductLabels(c *gin.Context) {
	if !requireRead(c, "products") {
		return
	}
	pid := strings.TrimSpace(c.Query("productId"))
	if pid == "" {
		fail(c, 400, "Choose a product")
		return
	}
	filter := bson.M{"tid": tenant(c), "pro_id": pid}
	if rid := strings.TrimSpace(c.Query("rangeId")); rid != "" {
		if rid == "_other" {
			filter["$or"] = []bson.M{{"rng_id": ""}, {"rng_id": bson.M{"$exists": false}}}
		} else {
			filter["rng_id"] = rid
		}
	}
	limit := int64(2000)
	if raw := strings.TrimSpace(c.Query("limit")); raw != "" {
		if n, err := strconv.ParseInt(raw, 10, 64); err == nil && n > 0 && n <= 5000 {
			limit = n
		}
	}
	ctx := c.Request.Context()
	cur, err := a.col("product_labels").Find(ctx, filter,
		options.Find().SetSort(bson.D{{Key: "c_at", Value: -1}}).SetLimit(limit))
	if err != nil {
		dbError(c, err)
		return
	}
	items := []ProductLabel{}
	if err := cur.All(ctx, &items); err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, "Labels", items)
}

// getProductLabelSummary: GET /api/labels/summary?productId= returns O(1) pre-aggregated piece counts
// and net weights per weight range in <10 ms, even when a product holds millions of generated labels.
func (a *App) getProductLabelSummary(c *gin.Context) {
	if !requireRead(c, "products") {
		return
	}
	pid := strings.TrimSpace(c.Query("productId"))
	if pid == "" {
		fail(c, 400, "Choose a product")
		return
	}
	ctx, tid := c.Request.Context(), tenant(c)
	var sum ProductLabelSummary
	err := a.col("product_label_counts").FindOne(ctx, bson.M{"_id": summaryID(tid, pid), "tid": tid}).Decode(&sum)
	if errors.Is(err, docdb.ErrNoDocuments) {
		p, perr := a.getRecord(ctx, tid, "products", pid)
		if perr != nil {
			operationError(c, perr)
			return
		}
		sum, err = a.rebuildLabelSummary(ctx, tid, pid, p.WeightRanges)
	}
	if err != nil {
		dbError(c, err)
		return
	}
	if sum.Ranges == nil {
		sum.Ranges = map[string]LabelRangeCount{}
	}
	ok(c, 200, "Label summary", sum)
}

// addProductWeightRange: POST /api/labels/weight-range adds one weight range to a product from Generate Code.
func (a *App) addProductWeightRange(c *gin.Context) {
	if !requireWrite(c, "products") {
		return
	}
	var in struct {
		ProductID string `json:"productId"`
		Name      string `json:"name"`
		MinMg     int64  `json:"minMg"`
		MaxMg     int64  `json:"maxMg"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Send the weight range as JSON", err)
		return
	}
	in.ProductID = strings.TrimSpace(in.ProductID)
	if in.ProductID == "" {
		fail(c, 400, "Choose a product")
		return
	}
	ctx, tid := c.Request.Context(), tenant(c)
	p, err := a.getRecord(ctx, tid, "products", in.ProductID)
	if err != nil {
		operationError(c, err)
		return
	}
	next := append(slices.Clone(p.WeightRanges), WeightRange{
		ID:    uuid.NewString(),
		Name:  strings.TrimSpace(in.Name),
		MinMg: in.MinMg,
		MaxMg: in.MaxMg,
	})
	cleaned, err := cleanWeightRanges(next)
	if err != nil {
		fail(c, 400, err.Error())
		return
	}
	now := time.Now().UTC().Truncate(time.Millisecond)
	if _, err := a.col("products").UpdateOne(ctx, bson.M{"_id": p.ID, "tid": tid}, bson.M{"$set": bson.M{"w_rng": cleaned, "u_at": now}}); err != nil {
		dbError(c, err)
		return
	}
	_, _ = a.col("product_label_counts").DeleteOne(ctx, bson.M{"_id": summaryID(tid, p.ID), "tid": tid})
	ok(c, 200, "Weight range added", cleaned)
}

// createProductLabel: POST /api/labels saves a generated weighed label and assigns its matching weight range.
func (a *App) createProductLabel(c *gin.Context) {
	if !requireWrite(c, "products") {
		return
	}
	var in struct {
		ProductID string `json:"productId"`
		Tag       string `json:"tag"`
		TouchBps  int64  `json:"touchBps"`
		GrossMg   int64  `json:"grossMg"`
		BagMg     int64  `json:"bagMg"`
		NetMg     int64  `json:"netMg"`
		Size      string `json:"size"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Send the label as JSON", err)
		return
	}
	in.ProductID = strings.TrimSpace(in.ProductID)
	in.Tag = strings.ToUpper(strings.TrimSpace(in.Tag))
	in.Size = strings.TrimSpace(in.Size)
	if in.ProductID == "" || !labelTag.MatchString(in.Tag) {
		fail(c, 400, "Send a valid product and label tag")
		return
	}
	if in.NetMg <= 0 || in.NetMg > maxWeight || in.GrossMg < 0 || in.GrossMg > maxWeight || in.BagMg < 0 || in.BagMg > maxWeight {
		fail(c, 400, "Enter a valid label weight")
		return
	}
	if in.TouchBps < 0 || in.TouchBps > 10000 {
		fail(c, 400, "Enter a touch up to 100%")
		return
	}
	if utf8.RuneCountInString(in.Size) > 24 {
		in.Size = string([]rune(in.Size)[:24])
	}
	ctx, tid := c.Request.Context(), tenant(c)
	p, err := a.getRecord(ctx, tid, "products", in.ProductID)
	if err != nil {
		operationError(c, err)
		return
	}
	item := ProductLabel{
		ID:        uuid.NewString(),
		TenantID:  tid,
		ProductID: p.ID,
		Tag:       in.Tag,
		RangeID:   matchWeightRange(p.WeightRanges, in.NetMg),
		TouchBps:  in.TouchBps,
		GrossMg:   in.GrossMg,
		BagMg:     in.BagMg,
		NetMg:     in.NetMg,
		Size:      in.Size,
		By:        actor(c).Name,
		CreatedAt: time.Now().UTC().Truncate(time.Millisecond),
	}
	if _, err := a.col("product_labels").InsertOne(ctx, item); err != nil {
		dbError(c, err)
		return
	}
	_ = a.bumpLabelSummary(ctx, tid, p.ID, item.RangeID, 1, item.NetMg)
	ok(c, 201, "Label saved", item)
}

// deleteProductLabel: DELETE /api/labels/:id manually removes a generated label from the product's weight range and database.
func (a *App) deleteProductLabel(c *gin.Context) {
	if !requireWrite(c, "products") {
		return
	}
	ctx, tid, id := c.Request.Context(), tenant(c), strings.TrimSpace(c.Param("id"))
	var item ProductLabel
	err := a.col("product_labels").FindOne(ctx, bson.M{"_id": id, "tid": tid}).Decode(&item)
	if errors.Is(err, docdb.ErrNoDocuments) {
		fail(c, 404, "Label not found")
		return
	}
	if err != nil {
		dbError(c, err)
		return
	}
	res, err := a.col("product_labels").DeleteOne(ctx, bson.M{"_id": id, "tid": tid})
	if err != nil {
		dbError(c, err)
		return
	}
	if res.DeletedCount == 0 {
		fail(c, 404, "Label not found")
		return
	}
	_ = a.bumpLabelSummary(ctx, tid, item.ProductID, item.RangeID, -1, -item.NetMg)
	ok(c, 200, "Label removed", nil)
}

// consumeProductLabels removes generated labels scanned onto an invoice from the database and decrements counts.
func (a *App) consumeProductLabels(ctx context.Context, tid string, lines []Line) error {
	var tags []string
	for _, l := range lines {
		if t := strings.ToUpper(strings.TrimSpace(l.Tag)); t != "" && !slices.Contains(tags, t) {
			tags = append(tags, t)
		}
	}
	if len(tags) == 0 {
		return nil
	}
	cur, err := a.col("product_labels").Find(ctx, bson.M{"tid": tid, "tag": bson.M{"$in": tags}},
		options.Find().SetProjection(bson.M{"pro_id": 1, "rng_id": 1, "net": 1}))
	if err == nil {
		var removed []ProductLabel
		if cur.All(ctx, &removed) == nil {
			for _, item := range removed {
				_ = a.bumpLabelSummary(ctx, tid, item.ProductID, item.RangeID, -1, -item.NetMg)
			}
		}
	}
	_, err = a.col("product_labels").DeleteMany(ctx, bson.M{"tid": tid, "tag": bson.M{"$in": tags}})
	return err
}
