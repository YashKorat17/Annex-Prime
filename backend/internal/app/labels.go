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
// (ProductLabels.svelte), it is saved here without storing a static weight range ID. When fetched
// (/api/labels/summary or /api/labels), labels are matched in real time against the product's current
// WeightRanges and RangeType so any range edit immediately updates all counts and lists. When an invoice
// scans that label (*N tag) or removes labels manually by range and posts, the label is removed here automatically.

const maxWeightRanges = 50

// LabelRangeCount holds the piece count and total net weight for one weight range.
type LabelRangeCount struct {
	Pieces int64 `bson:"pcs" json:"pieces"`
	NetMg  int64 `bson:"net" json:"netMg"`
}

// ProductLabelSummary holds live total and per-range piece counts for one product.
type ProductLabelSummary struct {
	ID        string                     `bson:"_id" json:"-"`
	TenantID  string                     `bson:"tid" json:"-"`
	ProductID string                     `bson:"pro_id" json:"productId"`
	Total     LabelRangeCount            `bson:"tot" json:"total"`
	Ranges    map[string]LabelRangeCount `bson:"rng" json:"ranges"`
}

func rangeKey(id string) string {
	if id == "" {
		return "_other"
	}
	return id
}

// computeLabelSummary computes per-range piece counts and net weights for a product in real time
// by matching each saved label's net weight and size against the product's current WeightRanges.
func (a *App) computeLabelSummary(ctx context.Context, tid, pid string, p Record) (ProductLabelSummary, error) {
	sum := ProductLabelSummary{
		ProductID: pid,
		Ranges:    map[string]LabelRangeCount{},
	}
	cur, err := a.col("product_labels").Find(ctx, bson.M{"tid": tid, "pro_id": pid},
		options.Find().SetProjection(bson.M{"net": 1, "size": 1}))
	if err != nil {
		return sum, err
	}
	var rows []struct {
		NetMg int64  `bson:"net"`
		Size  string `bson:"size"`
	}
	if err := cur.All(ctx, &rows); err != nil {
		return sum, err
	}
	for _, row := range rows {
		matched := matchWeightRangeForProduct(p, row.NetMg, row.Size)
		rk := rangeKey(matched)
		c := sum.Ranges[rk]
		c.Pieces++
		c.NetMg += row.NetMg
		sum.Ranges[rk] = c
		sum.Total.Pieces++
		sum.Total.NetMg += row.NetMg
	}
	return sum, nil
}

// ProductLabel is one generated weighed label stored for tracking inside a product's weight ranges.
type ProductLabel struct {
	ID        string    `bson:"_id" json:"id"`
	TenantID  string    `bson:"tid" json:"-"`
	ProductID string    `bson:"pro_id" json:"productId"`
	RackID    string    `bson:"rac_id,omitempty" json:"rackId,omitempty"`
	BatchID   string    `bson:"bat_id,omitempty" json:"batchId,omitempty"`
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

// LabelBatch groups a set of generated barcodes for one product at one touch so all of them
// can be viewed, printed, or deleted together as a single batch. One touch can hold many batches.
type LabelBatch struct {
	ID         string    `bson:"_id" json:"id"`
	TenantID   string    `bson:"tid" json:"-"`
	ProductID  string    `bson:"pro_id" json:"productId"`
	TouchBps   int64     `bson:"touch" json:"touchBps"`
	Name       string    `bson:"name" json:"name"`
	RackID     string    `bson:"rac_id,omitempty" json:"rackId,omitempty"`
	RackName   string    `bson:"rac_nm,omitempty" json:"rackName,omitempty"`
	LabelCount int64     `bson:"cnt" json:"labelCount"`
	TotalNetMg int64     `bson:"net" json:"totalNetMg"`
	By         string    `bson:"by,omitempty" json:"by,omitempty"`
	CreatedAt  time.Time `bson:"c_at" json:"createdAt"`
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
	tid := tenant(c)
	filter := bson.M{"tid": tid}
	if pid != "" {
		filter["pro_id"] = pid
	}
	if tag != "" {
		filter["tag"] = tag
	}
	rid := strings.TrimSpace(c.Query("rangeId"))
	limit := int64(2000)
	if raw := strings.TrimSpace(c.Query("limit")); raw != "" {
		if n, err := strconv.ParseInt(raw, 10, 64); err == nil && n > 0 && n <= 5000 {
			limit = n
		}
	}
	ctx := c.Request.Context()
	findOpts := options.Find().SetSort(bson.D{{Key: "c_at", Value: -1}})
	if pid == "" || rid == "" || rid == "_all" {
		findOpts.SetLimit(limit)
	}
	cur, err := a.col("product_labels").Find(ctx, filter, findOpts)
	if err != nil {
		dbError(c, err)
		return
	}
	items := []ProductLabel{}
	if err := cur.All(ctx, &items); err != nil {
		dbError(c, err)
		return
	}
	if pid != "" {
		if p, perr := a.getRecord(ctx, tid, "products", pid); perr == nil {
			filtered := make([]ProductLabel, 0, len(items))
			for _, item := range items {
				matched := matchWeightRangeForProduct(p, item.NetMg, item.Size)
				item.RangeID = matched
				if rid == "_other" && matched != "" {
					continue
				}
				if rid != "" && rid != "_all" && rid != "_other" && matched != rid {
					continue
				}
				filtered = append(filtered, item)
				if int64(len(filtered)) >= limit {
					break
				}
			}
			items = filtered
		}
	}
	ok(c, 200, "Labels", items)
}

// getProductLabelSummary: GET /api/labels/summary?productId= computes live piece counts and net weights
// per weight range in real time against the product's current WeightRanges.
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
	p, err := a.getRecord(ctx, tid, "products", pid)
	if err != nil {
		operationError(c, err)
		return
	}
	sum, err := a.computeLabelSummary(ctx, tid, pid, p)
	if err != nil {
		dbError(c, err)
		return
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
	item.RangeID = matchWeightRangeForProduct(p, in.NetMg, in.Size)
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
	opts := options.Find().SetProjection(bson.M{"_id": 1, "net": 1, "size": 1})
	if len(in.IDs) > 0 {
		filter["_id"] = bson.M{"$in": in.IDs}
	} else {
		opts = opts.SetSort(bson.D{{Key: "c_at", Value: 1}})
		if in.RangeID == "" || in.RangeID == "_all" {
			opts = opts.SetLimit(in.Count)
		}
	}
	cur, err := a.col("product_labels").Find(ctx, filter, opts)
	if err != nil {
		dbError(c, err)
		return
	}
	var all []ProductLabel
	if err := cur.All(ctx, &all); err != nil {
		dbError(c, err)
		return
	}
	picked := all
	if len(in.IDs) == 0 && in.RangeID != "" && in.RangeID != "_all" {
		p, perr := a.getRecord(ctx, tid, "products", in.ProductID)
		if perr != nil {
			operationError(c, perr)
			return
		}
		picked = make([]ProductLabel, 0, min(int(in.Count), len(all)))
		for _, item := range all {
			matched := matchWeightRangeForProduct(p, item.NetMg, item.Size)
			if in.RangeID == "_other" && matched != "" {
				continue
			}
			if in.RangeID != "_other" && matched != in.RangeID {
				continue
			}
			picked = append(picked, item)
			if int64(len(picked)) >= in.Count {
				break
			}
		}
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
	ok(c, 200, "Removed "+strconv.FormatInt(res.DeletedCount, 10)+" label(s)", map[string]any{"removed": res.DeletedCount})
}

// consumeProductLabels removes generated labels scanned onto an invoice (or manually chosen by range) from the database.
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
		if _, err := a.col("product_labels").DeleteMany(ctx, bson.M{"tid": tid, "tag": bson.M{"$in": tags}}); err != nil {
			return err
		}
	}
	// Manual removal by range when the user did not scan individual barcodes.
	for _, l := range lines {
		if l.RangeRemoveCount <= 0 || l.ProductID == "" {
			continue
		}
		cur, err := a.col("product_labels").Find(ctx, bson.M{"tid": tid, "pro_id": l.ProductID},
			options.Find().SetProjection(bson.M{"_id": 1, "net": 1, "size": 1, "c_at": 1}).SetSort(bson.D{{Key: "c_at", Value: 1}}).SetLimit(500))
		if err != nil {
			return err
		}
		var all []ProductLabel
		if err := cur.All(ctx, &all); err != nil {
			return err
		}
		candidates := all
		if l.RangeID != "" && l.RangeID != "_all" {
			p, perr := a.getRecord(ctx, tid, "products", l.ProductID)
			if perr != nil {
				continue
			}
			candidates = make([]ProductLabel, 0, len(all))
			for _, item := range all {
				matched := matchWeightRangeForProduct(p, item.NetMg, item.Size)
				if l.RangeID == "_other" && matched != "" {
					continue
				}
				if l.RangeID != "_other" && matched != l.RangeID {
					continue
				}
				candidates = append(candidates, item)
			}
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
	}
	return nil
}

// listLabelBatches: GET /api/labels/batches?productId=&touchBps= lists batches for a product (optionally filtered by touch),
// with live remaining barcode counts and net weights from product_labels.
func (a *App) listLabelBatches(c *gin.Context) {
	if !requireRead(c, "products") {
		return
	}
	pid := strings.TrimSpace(c.Query("productId"))
	if pid == "" {
		fail(c, 400, "Choose a product")
		return
	}
	ctx, tid := c.Request.Context(), tenant(c)
	filter := bson.M{"tid": tid, "pro_id": pid}
	if raw := strings.TrimSpace(c.Query("touchBps")); raw != "" {
		if tb, err := strconv.ParseInt(raw, 10, 64); err == nil {
			filter["touch"] = tb
		}
	}
	cur, err := a.col("label_batches").Find(ctx, filter, options.Find().SetSort(bson.D{{Key: "c_at", Value: -1}}).SetLimit(200))
	if err != nil {
		dbError(c, err)
		return
	}
	batches := []LabelBatch{}
	if err := cur.All(ctx, &batches); err != nil {
		dbError(c, err)
		return
	}
	if len(batches) > 0 {
		ids := make([]string, len(batches))
		for i, b := range batches {
			ids[i] = b.ID
		}
		lcur, lerr := a.col("product_labels").Find(ctx, bson.M{"tid": tid, "bat_id": bson.M{"$in": ids}},
			options.Find().SetProjection(bson.M{"bat_id": 1, "net": 1}))
		if lerr == nil {
			var rows []struct {
				BatchID string `bson:"bat_id"`
				NetMg   int64  `bson:"net"`
			}
			if lcur.All(ctx, &rows) == nil {
				counts := map[string]LabelRangeCount{}
				for _, r := range rows {
					c := counts[r.BatchID]
					c.Pieces++
					c.NetMg += r.NetMg
					counts[r.BatchID] = c
				}
				for i := range batches {
					c := counts[batches[i].ID]
					batches[i].LabelCount = c.Pieces
					batches[i].TotalNetMg = c.NetMg
				}
			}
		}
	}
	ok(c, 200, "Batches", batches)
}

// createLabelBatch: POST /api/labels/batches creates a batch for a product and touch and saves all its
// barcodes in one request (attaching existing saved labels by tag or inserting new ones).
func (a *App) createLabelBatch(c *gin.Context) {
	if !requireWrite(c, "products") {
		return
	}
	var in struct {
		ProductID string `json:"productId"`
		TouchBps  int64  `json:"touchBps"`
		Name      string `json:"name"`
		RackID    string `json:"rackId"`
		Labels    []struct {
			Tag      string `json:"tag"`
			TouchBps int64  `json:"touchBps"`
			GrossMg  int64  `json:"grossMg"`
			BagMg    int64  `json:"bagMg"`
			NetMg    int64  `json:"netMg"`
			Size     string `json:"size"`
		} `json:"labels"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Send the batch as JSON", err)
		return
	}
	in.ProductID = strings.TrimSpace(in.ProductID)
	if in.ProductID == "" || len(in.Labels) == 0 || len(in.Labels) > 500 || in.TouchBps < 0 || in.TouchBps > 10000 {
		fail(c, 400, "Choose a product, touch, and 1–500 labels for the batch")
		return
	}
	ctx, tid := c.Request.Context(), tenant(c)
	p, err := a.getRecord(ctx, tid, "products", in.ProductID)
	if err != nil {
		operationError(c, err)
		return
	}
	rackName := ""
	if in.RackID != "" {
		if r, rerr := a.getRecord(ctx, tid, "racks", in.RackID); rerr == nil {
			rackName = r.Name
		} else {
			in.RackID = ""
		}
	}
	name := strings.TrimSpace(in.Name)
	if utf8.RuneCountInString(name) > 80 {
		name = string([]rune(name)[:80])
	}
	if name == "" {
		n, _ := a.col("label_batches").CountDocuments(ctx, bson.M{"tid": tid, "pro_id": p.ID, "touch": in.TouchBps})
		name = "Batch " + strconv.FormatInt(n+1, 10)
	}
	now := time.Now().UTC().Truncate(time.Millisecond)
	batchID := uuid.NewString()
	tags := make([]string, 0, len(in.Labels))
	for i := range in.Labels {
		t := strings.ToUpper(strings.TrimSpace(in.Labels[i].Tag))
		if t == "" || len(t) > 40 {
			fail(c, 400, "Each label needs a valid tag")
			return
		}
		if in.Labels[i].NetMg <= 0 || in.Labels[i].NetMg > maxWeight {
			fail(c, 400, "Each label needs a valid net weight")
			return
		}
		in.Labels[i].Tag = t
		tags = append(tags, t)
	}
	existingMap := map[string]ProductLabel{}
	if cur, e := a.col("product_labels").Find(ctx, bson.M{"tid": tid, "tag": bson.M{"$in": tags}}); e == nil {
		var existing []ProductLabel
		if cur.All(ctx, &existing) == nil {
			for _, ex := range existing {
				existingMap[ex.Tag] = ex
			}
		}
	}
	var toInsert []any
	var toAttach []string
	saved := make([]ProductLabel, 0, len(in.Labels))
	var totalNet int64
	for _, l := range in.Labels {
		tb := l.TouchBps
		if tb == 0 {
			tb = in.TouchBps
		}
		sz := cleanRangeSize(l.Size)
		if ex, ok := existingMap[l.Tag]; ok {
			toAttach = append(toAttach, ex.ID)
			ex.BatchID = batchID
			ex.RangeID = matchWeightRangeForProduct(p, ex.NetMg, ex.Size)
			saved = append(saved, ex)
			totalNet += ex.NetMg
			continue
		}
		item := ProductLabel{
			ID:        uuid.NewString(),
			TenantID:  tid,
			ProductID: p.ID,
			RackID:    in.RackID,
			BatchID:   batchID,
			Tag:       l.Tag,
			TouchBps:  tb,
			GrossMg:   l.GrossMg,
			BagMg:     l.BagMg,
			NetMg:     l.NetMg,
			Size:      sz,
			By:        actor(c).Name,
			CreatedAt: now,
		}
		toInsert = append(toInsert, item)
		item.RangeID = matchWeightRangeForProduct(p, item.NetMg, item.Size)
		saved = append(saved, item)
		totalNet += item.NetMg
	}
	batch := LabelBatch{
		ID:         batchID,
		TenantID:   tid,
		ProductID:  p.ID,
		TouchBps:   in.TouchBps,
		Name:       name,
		RackID:     in.RackID,
		RackName:   rackName,
		LabelCount: int64(len(saved)),
		TotalNetMg: totalNet,
		By:         actor(c).Name,
		CreatedAt:  now,
	}
	if _, err := a.col("label_batches").InsertOne(ctx, batch); err != nil {
		dbError(c, err)
		return
	}
	if len(toInsert) > 0 {
		if _, err := a.col("product_labels").InsertMany(ctx, toInsert); err != nil {
			dbError(c, err)
			return
		}
	}
	if len(toAttach) > 0 {
		_, _ = a.col("product_labels").UpdateMany(ctx, bson.M{"tid": tid, "_id": bson.M{"$in": toAttach}}, bson.M{"$set": bson.M{"bat_id": batchID}})
	}
	ok(c, 201, "Batch "+batch.Name+" saved", map[string]any{"batch": batch, "labels": saved})
}

// getLabelBatch: GET /api/labels/batches/:id returns one batch and all of its active barcodes in one view.
func (a *App) getLabelBatch(c *gin.Context) {
	if !requireRead(c, "products") {
		return
	}
	ctx, tid, id := c.Request.Context(), tenant(c), strings.TrimSpace(c.Param("id"))
	var batch LabelBatch
	err := a.col("label_batches").FindOne(ctx, bson.M{"_id": id, "tid": tid}).Decode(&batch)
	if errors.Is(err, docdb.ErrNoDocuments) {
		fail(c, 404, "Batch not found")
		return
	}
	if err != nil {
		dbError(c, err)
		return
	}
	cur, err := a.col("product_labels").Find(ctx, bson.M{"tid": tid, "bat_id": id}, options.Find().SetSort(bson.D{{Key: "c_at", Value: 1}}))
	if err != nil {
		dbError(c, err)
		return
	}
	labels := []ProductLabel{}
	if err := cur.All(ctx, &labels); err != nil {
		dbError(c, err)
		return
	}
	if p, perr := a.getRecord(ctx, tid, "products", batch.ProductID); perr == nil {
		for i := range labels {
			labels[i].RangeID = matchWeightRangeForProduct(p, labels[i].NetMg, labels[i].Size)
		}
	}
	var totalNet int64
	for _, l := range labels {
		totalNet += l.NetMg
	}
	batch.LabelCount = int64(len(labels))
	batch.TotalNetMg = totalNet
	ok(c, 200, "Batch", map[string]any{"batch": batch, "labels": labels})
}

// deleteLabelBatch: DELETE /api/labels/batches/:id deletes a batch and all barcodes belonging to it.
func (a *App) deleteLabelBatch(c *gin.Context) {
	if !requireWrite(c, "products") {
		return
	}
	ctx, tid, id := c.Request.Context(), tenant(c), strings.TrimSpace(c.Param("id"))
	res, err := a.col("label_batches").DeleteOne(ctx, bson.M{"_id": id, "tid": tid})
	if err != nil {
		dbError(c, err)
		return
	}
	if res.DeletedCount == 0 {
		fail(c, 404, "Batch not found")
		return
	}
	_, _ = a.col("product_labels").DeleteMany(ctx, bson.M{"tid": tid, "bat_id": id})
	ok(c, 200, "Batch deleted", nil)
}
