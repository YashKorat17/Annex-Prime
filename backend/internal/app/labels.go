package app

import (
	"cmp"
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
// when a product holds millions of generated labels. When an invoice scans that label (*N tag) or
// removes labels manually by range and posts, the label is removed from here automatically.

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

// rebuildLabelSummary computes per-range piece counts for a product from product_labels once and caches it,
// reconciling any labels whose stored rangeId differs from the current weight range definitions.
func (a *App) rebuildLabelSummary(ctx context.Context, tid, pid string, p Record) (ProductLabelSummary, error) {
	sum := ProductLabelSummary{
		ID:        summaryID(tid, pid),
		TenantID:  tid,
		ProductID: pid,
		Ranges:    map[string]LabelRangeCount{},
	}
	cur, err := a.col("product_labels").Find(ctx, bson.M{"tid": tid, "pro_id": pid},
		options.Find().SetProjection(bson.M{"_id": 1, "net": 1, "size": 1, "rng_id": 1}))
	if err != nil {
		return sum, err
	}
	var rows []struct {
		ID      string `bson:"_id"`
		NetMg   int64  `bson:"net"`
		Size    string `bson:"size"`
		RangeID string `bson:"rng_id"`
	}
	if err := cur.All(ctx, &rows); err != nil {
		return sum, err
	}
	var updates []docdb.WriteModel
	for _, row := range rows {
		matched := matchWeightRangeForProduct(p, row.NetMg, row.Size)
		if matched != row.RangeID {
			if matched == "" {
				updates = append(updates, docdb.NewUpdateOneModel().SetFilter(bson.M{"_id": row.ID, "tid": tid}).SetUpdate(bson.M{"$unset": bson.M{"rng_id": ""}}))
			} else {
				updates = append(updates, docdb.NewUpdateOneModel().SetFilter(bson.M{"_id": row.ID, "tid": tid}).SetUpdate(bson.M{"$set": bson.M{"rng_id": matched}}))
			}
		}
		rk := rangeKey(matched)
		c := sum.Ranges[rk]
		c.Pieces++
		c.NetMg += row.NetMg
		sum.Ranges[rk] = c
		sum.Total.Pieces++
		sum.Total.NetMg += row.NetMg
	}
	for i := 0; i < len(updates); i += 500 {
		end := min(i+500, len(updates))
		_, _ = a.col("product_labels").BulkWrite(ctx, updates[i:end], options.BulkWrite().SetOrdered(false))
	}
	_, err = a.col("product_label_counts").ReplaceOne(ctx, bson.M{"_id": sum.ID, "tid": tid}, sum, options.Replace().SetUpsert(true))
	return sum, err
}

func (a *App) reconcileProductLabelRanges(ctx context.Context, tid string, p Record) {
	_, _ = a.rebuildLabelSummary(ctx, tid, p.ID, p)
}

// ProductLabel is one generated weighed label stored for tracking inside a product's weight ranges.
type ProductLabel struct {
	ID        string    `bson:"_id" json:"id"`
	TenantID  string    `bson:"tid" json:"-"`
	ProductID string    `bson:"pro_id" json:"productId"`
	RackID    string    `bson:"rac_id,omitempty" json:"rackId,omitempty"`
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

func cleanRangeType(raw string) string {
	switch strings.TrimSpace(raw) {
	case "size_to_weights":
		return "size_to_weights"
	case "weight_to_sizes":
		return "weight_to_sizes"
	default:
		return ""
	}
}

func cleanRangeSize(raw string) string {
	s := strings.TrimSpace(raw)
	if utf8.RuneCountInString(s) > 24 {
		s = string([]rune(s)[:24])
	}
	return s
}

func cleanRangeSizes(in []string) []string {
	var out []string
	var seen []string
	for _, raw := range in {
		s := cleanRangeSize(raw)
		if s == "" {
			continue
		}
		low := strings.ToLower(s)
		if slices.Contains(seen, low) {
			continue
		}
		seen = append(seen, low)
		out = append(out, s)
		if len(out) >= 50 {
			break
		}
	}
	return out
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
		size := cleanRangeSize(r.Size)
		sizes := cleanRangeSizes(r.Sizes)
		if name == "" && r.MinMg == 0 && r.MaxMg == 0 && size == "" && len(sizes) == 0 {
			continue
		}
		id := strings.TrimSpace(r.ID)
		if id == "" {
			id = uuid.NewString()
		}
		out = append(out, WeightRange{ID: id, Name: name, MinMg: r.MinMg, MaxMg: r.MaxMg, Size: size, Sizes: sizes})
	}
	if len(out) == 0 {
		return nil, nil
	}
	return out, nil
}

func weightFitsRange(r WeightRange, netMg int64) bool {
	return netMg >= r.MinMg && (r.MaxMg == 0 || netMg <= r.MaxMg)
}

func matchWeightRangeForProduct(p Record, netMg int64, size string) string {
	ranges := p.WeightRanges
	if len(ranges) == 0 {
		return ""
	}
	sizeNorm := strings.ToLower(strings.TrimSpace(size))
	if cleanRangeType(p.RangeType) == "size_to_weights" {
		if sizeNorm != "" {
			for _, r := range ranges {
				if strings.EqualFold(strings.TrimSpace(r.Size), sizeNorm) && weightFitsRange(r, netMg) {
					return r.ID
				}
			}
			for _, r := range ranges {
				if strings.TrimSpace(r.Size) == "" && weightFitsRange(r, netMg) {
					return r.ID
				}
			}
			return ""
		}
		for _, r := range ranges {
			if strings.TrimSpace(r.Size) == "" && weightFitsRange(r, netMg) {
				return r.ID
			}
		}
		var matches []string
		for _, r := range ranges {
			if weightFitsRange(r, netMg) {
				matches = append(matches, r.ID)
			}
		}
		if len(matches) == 1 {
			return matches[0]
		}
		return ""
	}
	// weight_to_sizes (default): prefer a range whose Sizes includes size when size is provided.
	if sizeNorm != "" {
		for _, r := range ranges {
			if !weightFitsRange(r, netMg) {
				continue
			}
			for _, s := range r.Sizes {
				if strings.EqualFold(strings.TrimSpace(s), sizeNorm) {
					return r.ID
				}
			}
		}
	}
	for _, r := range ranges {
		if weightFitsRange(r, netMg) && len(r.Sizes) == 0 {
			return r.ID
		}
	}
	for _, r := range ranges {
		if weightFitsRange(r, netMg) {
			return r.ID
		}
	}
	return ""
}

// listProductLabels: GET /api/labels?productId=&rangeId=&tag=&limit= lists active generated labels for a product, newest first.
func (a *App) listProductLabels(c *gin.Context) {
	if !requireRead(c, "products") {
		return
	}
	pid := strings.TrimSpace(c.Query("productId"))
	tag := strings.ToUpper(strings.TrimSpace(c.Query("tag")))
	if pid == "" && tag == "" {
		fail(c, 400, "Choose a product")
		return
	}
	filter := bson.M{"tid": tenant(c)}
	if pid != "" {
		filter["pro_id"] = pid
	}
	if tag != "" {
		filter["tag"] = tag
	}
	if rid := strings.TrimSpace(c.Query("rangeId")); rid != "" && rid != "_all" {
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
		sum, err = a.rebuildLabelSummary(ctx, tid, pid, p)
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

// addProductWeightRange: POST /api/labels/weight-range updates a product's range type and/or adds weight ranges from Generate Barcode.
func (a *App) addProductWeightRange(c *gin.Context) {
	if !requireWrite(c, "products") {
		return
	}
	var in struct {
		ProductID string        `json:"productId"`
		RangeType string        `json:"rangeType"`
		Name      string        `json:"name"`
		MinMg     int64         `json:"minMg"`
		MaxMg     int64         `json:"maxMg"`
		Size      string        `json:"size"`
		Sizes     []string      `json:"sizes"`
		Items     []WeightRange `json:"items"`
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
	rt := p.RangeType
	if in.RangeType != "" {
		rt = cleanRangeType(in.RangeType)
	}
	next := slices.Clone(p.WeightRanges)
	if len(in.Items) > 0 {
		for _, item := range in.Items {
			item.ID = uuid.NewString()
			next = append(next, item)
		}
	} else if strings.TrimSpace(in.Name) != "" || in.MinMg > 0 || in.MaxMg > 0 || strings.TrimSpace(in.Size) != "" || len(in.Sizes) > 0 {
		next = append(next, WeightRange{
			ID:    uuid.NewString(),
			Name:  strings.TrimSpace(in.Name),
			MinMg: in.MinMg,
			MaxMg: in.MaxMg,
			Size:  strings.TrimSpace(in.Size),
			Sizes: in.Sizes,
		})
	}
	cleaned, err := cleanWeightRanges(next)
	if err != nil {
		fail(c, 400, err.Error())
		return
	}
	now := time.Now().UTC().Truncate(time.Millisecond)
	if _, err := a.col("products").UpdateOne(ctx, bson.M{"_id": p.ID, "tid": tid}, setFields(bson.M{"w_rng": cleaned, "rng_t": rt, "u_at": now})); err != nil {
		dbError(c, err)
		return
	}
	p.RangeType, p.WeightRanges = rt, cleaned
	_, _ = a.col("product_label_counts").DeleteOne(ctx, bson.M{"_id": summaryID(tid, p.ID), "tid": tid})
	a.reconcileProductLabelRanges(ctx, tid, p)
	ok(c, 200, "Weight range saved", map[string]any{"rangeType": rt, "weightRanges": cleaned})
}

// deleteProductWeightRange: DELETE /api/labels/weight-range/:rid?productId= removes one weight range from a product.
func (a *App) deleteProductWeightRange(c *gin.Context) {
	if !requireWrite(c, "products") {
		return
	}
	pid := strings.TrimSpace(c.Query("productId"))
	rid := strings.TrimSpace(c.Param("rid"))
	if pid == "" || rid == "" {
		fail(c, 400, "Choose a product and weight range")
		return
	}
	ctx, tid := c.Request.Context(), tenant(c)
	p, err := a.getRecord(ctx, tid, "products", pid)
	if err != nil {
		operationError(c, err)
		return
	}
	next := slices.DeleteFunc(slices.Clone(p.WeightRanges), func(w WeightRange) bool { return w.ID == rid })
	if len(next) == 0 {
		next = nil
	}
	now := time.Now().UTC().Truncate(time.Millisecond)
	if _, err := a.col("products").UpdateOne(ctx, bson.M{"_id": p.ID, "tid": tid}, setFields(bson.M{"w_rng": next, "u_at": now})); err != nil {
		dbError(c, err)
		return
	}
	p.WeightRanges = next
	_, _ = a.col("product_label_counts").DeleteOne(ctx, bson.M{"_id": summaryID(tid, p.ID), "tid": tid})
	a.reconcileProductLabelRanges(ctx, tid, p)
	ok(c, 200, "Weight range removed", map[string]any{"rangeType": p.RangeType, "weightRanges": next})
}

// createProductLabel: POST /api/labels saves a generated weighed label and assigns its matching weight range.
func (a *App) createProductLabel(c *gin.Context) {
	if !requireWrite(c, "products") {
		return
	}
	var in struct {
		ProductID string `json:"productId"`
		RackID    string `json:"rackId"`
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
	in.RackID = strings.TrimSpace(in.RackID)
	in.Tag = strings.ToUpper(strings.TrimSpace(in.Tag))
	in.Size = cleanRangeSize(in.Size)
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
	ctx, tid := c.Request.Context(), tenant(c)
	p, err := a.getRecord(ctx, tid, "products", in.ProductID)
	if err != nil {
		operationError(c, err)
		return
	}
	if in.RackID != "" {
		if _, err := a.getRecord(ctx, tid, "racks", in.RackID); err != nil {
			in.RackID = ""
		}
	}
	item := ProductLabel{
		ID:        uuid.NewString(),
		TenantID:  tid,
		ProductID: p.ID,
		RackID:    in.RackID,
		Tag:       in.Tag,
		RangeID:   matchWeightRangeForProduct(p, in.NetMg, in.Size),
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

// removeProductLabels: POST /api/labels/remove manually removes generated labels by IDs or by product + range + count.
func (a *App) removeProductLabels(c *gin.Context) {
	if !requireWrite(c, "products") {
		return
	}
	var in struct {
		ProductID string   `json:"productId"`
		RangeID   string   `json:"rangeId"`
		Count     int64    `json:"count"`
		IDs       []string `json:"ids"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Send the removal request as JSON", err)
		return
	}
	in.ProductID = strings.TrimSpace(in.ProductID)
	in.RangeID = strings.TrimSpace(in.RangeID)
	if in.ProductID == "" || (len(in.IDs) == 0 && in.Count < 1) || in.Count > 5000 || len(in.IDs) > 500 {
		fail(c, 400, "Choose a product and the labels or count to remove")
		return
	}
	ctx, tid := c.Request.Context(), tenant(c)
	filter := bson.M{"tid": tid, "pro_id": in.ProductID}
	var opts = options.Find().SetProjection(bson.M{"_id": 1, "pro_id": 1, "rng_id": 1, "net": 1})
	if len(in.IDs) > 0 {
		filter["_id"] = bson.M{"$in": in.IDs}
	} else {
		if in.RangeID == "_other" {
			filter["$or"] = []bson.M{{"rng_id": ""}, {"rng_id": bson.M{"$exists": false}}}
		} else if in.RangeID != "" && in.RangeID != "_all" {
			filter["rng_id"] = in.RangeID
		}
		opts = opts.SetSort(bson.D{{Key: "c_at", Value: 1}}).SetLimit(in.Count)
	}
	cur, err := a.col("product_labels").Find(ctx, filter, opts)
	if err != nil {
		dbError(c, err)
		return
	}
	var picked []ProductLabel
	if err := cur.All(ctx, &picked); err != nil {
		dbError(c, err)
		return
	}
	if len(picked) == 0 {
		fail(c, 404, "No matching labels found in that range")
		return
	}
	ids := make([]string, len(picked))
	for i, item := range picked {
		ids[i] = item.ID
	}
	res, err := a.col("product_labels").DeleteMany(ctx, bson.M{"tid": tid, "_id": bson.M{"$in": ids}})
	if err != nil {
		dbError(c, err)
		return
	}
	for _, item := range picked {
		_ = a.bumpLabelSummary(ctx, tid, item.ProductID, item.RangeID, -1, -item.NetMg)
	}
	ok(c, 200, "Removed "+strconv.FormatInt(res.DeletedCount, 10)+" label(s)", map[string]any{"removed": res.DeletedCount})
}

// consumeProductLabels removes generated labels scanned onto an invoice (or manually chosen by range) from the database and decrements counts.
func (a *App) consumeProductLabels(ctx context.Context, tid string, lines []Line) error {
	var tags []string
	for _, l := range lines {
		if t := strings.ToUpper(strings.TrimSpace(l.Tag)); t != "" && !slices.Contains(tags, t) {
			tags = append(tags, t)
		}
		for _, raw := range l.Tags {
			if t := strings.ToUpper(strings.TrimSpace(raw)); t != "" && !slices.Contains(tags, t) {
				tags = append(tags, t)
			}
		}
	}
	if len(tags) > 0 {
		cur, err := a.col("product_labels").Find(ctx, bson.M{"tid": tid, "tag": bson.M{"$in": tags}},
			options.Find().SetProjection(bson.M{"_id": 1, "pro_id": 1, "rng_id": 1, "net": 1}))
		if err != nil {
			return err
		}
		var removed []ProductLabel
		if err := cur.All(ctx, &removed); err != nil {
			return err
		}
		if len(removed) > 0 {
			ids := make([]string, len(removed))
			for i, item := range removed {
				ids[i] = item.ID
			}
			if _, err := a.col("product_labels").DeleteMany(ctx, bson.M{"tid": tid, "_id": bson.M{"$in": ids}}); err != nil {
				return err
			}
			for _, item := range removed {
				_ = a.bumpLabelSummary(ctx, tid, item.ProductID, item.RangeID, -1, -item.NetMg)
			}
		}
	}
	// Manual removal by range when the user did not scan individual barcodes.
	for _, l := range lines {
		if l.RangeRemoveCount <= 0 || l.ProductID == "" {
			continue
		}
		filter := bson.M{"tid": tid, "pro_id": l.ProductID}
		if l.RangeID == "_other" {
			filter["$or"] = []bson.M{{"rng_id": ""}, {"rng_id": bson.M{"$exists": false}}}
		} else if l.RangeID != "" && l.RangeID != "_all" {
			filter["rng_id"] = l.RangeID
		}
		cur, err := a.col("product_labels").Find(ctx, filter,
			options.Find().SetProjection(bson.M{"_id": 1, "pro_id": 1, "rng_id": 1, "net": 1, "c_at": 1}).SetSort(bson.D{{Key: "c_at", Value: 1}}).SetLimit(500))
		if err != nil {
			return err
		}
		var candidates []ProductLabel
		if err := cur.All(ctx, &candidates); err != nil {
			return err
		}
		if len(candidates) == 0 {
			continue
		}
		if l.NetWeightMg > 0 {
			slices.SortStableFunc(candidates, func(x, y ProductLabel) int {
				return cmp.Compare(abs(x.NetMg-l.NetWeightMg), abs(y.NetMg-l.NetWeightMg))
			})
		}
		take := min(int(l.RangeRemoveCount), len(candidates))
		ids := make([]string, take)
		for i := range take {
			ids[i] = candidates[i].ID
		}
		if _, err := a.col("product_labels").DeleteMany(ctx, bson.M{"tid": tid, "_id": bson.M{"$in": ids}}); err != nil {
			return err
		}
		for i := range take {
			item := candidates[i]
			_ = a.bumpLabelSummary(ctx, tid, item.ProductID, item.RangeID, -1, -item.NetMg)
		}
	}
	return nil
}
