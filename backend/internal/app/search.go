package app

import (
	"bytes"
	"cmp"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"hash/fnv"
	"io"
	"log"
	"maps"
	"math"
	"net/http"
	"slices"
	"strings"
	"sync/atomic"
	"time"
	"unicode"

	"github.com/gin-gonic/gin"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// searchIndex keeps a searchable copy of every record (customers, products, racks, invoices…)
// in Qdrant, filtered by company and kind. MongoDB stays the source of truth: index failures
// are logged and search falls back to MongoDB.
type searchIndex struct {
	base, url, key string
	client         *http.Client
	down           atomic.Int64 // Unix time until which Qdrant is left alone, after a failure
	off            bool         // Qdrant is not used (cfg.Qdrant); search reads MongoDB only
}

// errSearchDown: Qdrant failed moments ago. With it down, every search and save would otherwise wait for
// the same timeout; a pause means MongoDB search answers at once until it may be back.
var errSearchDown = errors.New("qdrant is resting after a failure")

func (q *searchIndex) resting() bool { return q.off || time.Now().Unix() < q.down.Load() }
func (q *searchIndex) failed()       { q.down.Store(time.Now().Add(30 * time.Second).Unix()) }

func newSearchIndex(cfg Config) *searchIndex {
	return &searchIndex{base: cfg.QdrantURL + "/collections/", url: cfg.QdrantURL + "/collections/" + cfg.QdrantCollection, key: cfg.QdrantKey, client: &http.Client{Timeout: 5 * time.Second}, off: !cfg.Qdrant}
}
func (q *searchIndex) call(ctx context.Context, method, path string, body, out any) error {
	var reader io.Reader
	if body != nil {
		raw, err := json.Marshal(body)
		if err != nil {
			return err
		}
		reader = bytes.NewReader(raw)
	}
	url := q.url + path
	if strings.HasPrefix(path, "../") {
		url = q.base + strings.TrimPrefix(path, "../")
	}
	req, err := http.NewRequestWithContext(ctx, method, url, reader)
	if err != nil {
		return err
	}
	req.Header.Set("Content-Type", "application/json")
	if q.key != "" {
		req.Header.Set("api-key", q.key)
	}
	res, err := q.client.Do(req)
	if err != nil {
		return err
	}
	defer res.Body.Close()
	if res.StatusCode >= 300 {
		return fmt.Errorf("qdrant %s %s: HTTP %d", method, path, res.StatusCode)
	}
	if out == nil {
		return nil
	}
	return json.NewDecoder(res.Body).Decode(out)
}
func (q *searchIndex) ensure(ctx context.Context) error {
	// Collections of earlier versions (products only, then records without IDF) are replaced by this one.
	for _, old := range []string{"annexprime_product_search", "annexprime_record_search"} {
		_ = q.call(ctx, "DELETE", "../"+old, nil, nil)
	}
	// IDF weighs rare words and trigrams above ones most records share ("payal" over "silver").
	if q.call(ctx, "GET", "", nil, nil) != nil {
		if err := q.call(ctx, "PUT", "", gin.H{"sparse_vectors": gin.H{"text": gin.H{"modifier": "idf"}}}, nil); err != nil {
			return err
		}
	}
	// Every search filters by company, and most by kind.
	for _, field := range []gin.H{{"field_name": "tenantId", "field_schema": gin.H{"type": "keyword", "is_tenant": true}}, {"field_name": "kind", "field_schema": "keyword"}} {
		if err := q.call(ctx, "PUT", "/index?wait=true", field, nil); err != nil {
			return err
		}
	}
	return nil
}
func (q *searchIndex) upsert(ctx context.Context, rows []Record) error {
	if q.resting() {
		return errSearchDown
	}
	points, deleted := []gin.H{}, []string{}
	for _, p := range rows {
		if p.IsDelete || p.IsSettle {
			deleted = append(deleted, p.ID)
			continue
		}
		vector := embed(recordText(p))
		if vector == nil {
			deleted = append(deleted, p.ID)
			continue
		}
		points = append(points, gin.H{"id": p.ID, "vector": gin.H{"text": vector}, "payload": gin.H{"tenantId": p.TenantID, "kind": p.Kind, "code": p.Code, "name": p.Name}})
	}
	if len(points) > 0 {
		if err := q.call(ctx, "PUT", "/points?wait=true", gin.H{"points": points}, nil); err != nil {
			q.failed()
			return err
		}
	}
	if len(deleted) > 0 {
		if err := q.call(ctx, "POST", "/points/delete?wait=true", gin.H{"points": deleted}, nil); err != nil {
			q.failed()
			return err
		}
	}
	return nil
}
func (q *searchIndex) search(ctx context.Context, tid, kind, text string, limit int) ([]string, error) {
	if q.resting() {
		return nil, errSearchDown
	}
	vector := embed(text)
	if vector == nil {
		return []string{}, nil
	}
	var out struct {
		Result struct {
			Points []struct {
				ID    string  `json:"id"`
				Score float64 `json:"score"`
			} `json:"points"`
		} `json:"result"`
	}
	must := []gin.H{{"key": "tenantId", "match": gin.H{"value": tid}}}
	if kind != "" {
		must = append(must, gin.H{"key": "kind", "match": gin.H{"value": kind}})
	}
	err := q.call(ctx, "POST", "/points/query", gin.H{"query": vector, "using": "text", "limit": limit, "filter": gin.H{"must": must}}, &out)
	if err != nil {
		q.failed()
		return nil, err
	}
	// IDF scores have no fixed scale, so weak matches are cut relative to the best one.
	ids := []string{}
	for _, p := range out.Result.Points {
		if p.Score >= out.Result.Points[0].Score*0.3 {
			ids = append(ids, p.ID)
		}
	}
	return ids, nil
}

// recordText is what a record is found by: every name, code and detail a person may type. The name
// (or the customer, on documents) is repeated so it outweighs codes, categories and line descriptions.
func recordText(r Record) string {
	parts := []string{r.Name, r.Name, r.CustomerName, r.CustomerName, r.BusinessName, r.Code, r.Category, string(r.Metal), r.Purity, r.HSN, r.Email, r.GSTIN, r.Username, r.Method,
		r.Address, r.City, r.Type, r.Status, r.Date, r.Notes}
	if r.QRCode != r.Code {
		parts = append(parts, r.QRCode)
	}
	// Phones also as bare digits, so "9876543210" finds "+91 98765 43210".
	for _, p := range r.Phones {
		parts = append(parts, p, strings.Map(func(c rune) rune {
			if unicode.IsDigit(c) {
				return c
			}
			return -1
		}, p))
	}
	for _, l := range r.Lines {
		parts = append(parts, l.Description, l.RackName)
	}
	for _, i := range r.RackItems {
		parts = append(parts, i.ProductName)
	}
	for _, g := range r.StockGroups {
		parts = append(parts, g.Name)
	}
	parts = append(parts, r.Group)
	return strings.Join(parts, " ")
}

type sparseVector struct {
	Indices []uint32  `json:"indices"`
	Values  []float32 `json:"values"`
}

// embed turns text into a unit-length sparse vector of hashed words and character trigrams,
// or nil for text without letters or digits. Shared trigrams survive typos ("paayal" ~ "payal").
// ponytail: spelling-level matching without an embedding model; add a dense sentence-model vector
// if meaning-based matches ("band" ~ "ring") are needed. The next API start reindexes every product.
func embed(text string) *sparseVector {
	weights := map[uint32]float32{}
	add := func(feature string, weight float32) {
		h := fnv.New32a()
		h.Write([]byte(feature))
		weights[h.Sum32()] += weight
	}
	for _, word := range strings.FieldsFunc(strings.ToLower(text), func(r rune) bool { return !unicode.IsLetter(r) && !unicode.IsDigit(r) }) {
		add("w:"+word, 2)
		runes := []rune(" " + word + " ")
		for i := 0; i+3 <= len(runes); i++ {
			add(string(runes[i:i+3]), 1)
		}
	}
	if len(weights) == 0 {
		return nil
	}
	var norm float64
	for _, w := range weights {
		norm += float64(w * w)
	}
	v := &sparseVector{}
	for index, w := range weights {
		v.Indices = append(v.Indices, index)
		v.Values = append(v.Values, w/float32(math.Sqrt(norm)))
	}
	return v
}

// syncSearchIndex rebuilds the Qdrant copy on start (and after a restore) so it heals after Qdrant was down.
// ponytail: full resync per start; move to change streams or an outbox past a few hundred thousand records.
func (a *App) syncSearchIndex() {
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Minute)
	defer cancel()
	if a.index.off {
		log.Printf("search: Qdrant is off (USE_QDRANT), using MongoDB search")
		return
	}
	if err := a.index.ensure(ctx); err != nil {
		log.Printf("search: Qdrant is unavailable, using MongoDB search: %v", err)
		return
	}
	total := 0
	for _, kind := range slices.Sorted(maps.Keys(kinds)) {
		if err := a.syncKind(ctx, kind, &total); err != nil {
			log.Printf("search: syncing %s failed: %v", kind, err)
			return
		}
	}
	log.Printf("search: %d records synced to Qdrant", total)
}

// syncKind sends every record of one kind to Qdrant, 256 at a time, with the names they show.
func (a *App) syncKind(ctx context.Context, kind string, total *int) error {
	cur, err := a.col(kind).Find(ctx, bson.M{})
	if err != nil {
		return err
	}
	defer cur.Close(ctx)
	batch := []Record{}
	for more := true; more; {
		more = cur.Next(ctx)
		if more {
			p := Record{Kind: kind}
			if err = cur.Decode(&p); err != nil {
				return err
			}
			batch = append(batch, p)
		}
		if len(batch) == 256 || (!more && len(batch) > 0) {
			a.withNames(ctx, batch)
			if err = a.index.upsert(ctx, batch); err != nil {
				return err
			}
			*total += len(batch)
			batch = batch[:0]
		}
	}
	return cur.Err()
}

// indexRecords queues saved records for the search copy, so a save never waits for Qdrant. MongoDB is the
// source of truth: a full queue costs only search freshness, and the next API start resyncs.
func (a *App) indexRecords(rows ...Record) {
	if a.index.off {
		return
	}
	select {
	case a.indexQ <- rows:
	default:
		log.Printf("search: the queue is full; %d records wait for the next API start", len(rows))
	}
}

// indexWorker sends queued records to Qdrant, one batch at a time.
func (a *App) indexWorker() {
	for rows := range a.indexQ {
		safely("search update", func() {
			ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
			defer cancel()
			a.withNames(ctx, rows) // a record is found by the names it shows, which it does not store
			if err := a.index.upsert(ctx, rows); err != nil {
				log.Printf("search: index update failed; the next API start resyncs Qdrant: %v", err)
			}
		})
	}
}

// searchRecords is hybrid: an exact QR or code match first (typed, or sent by a barcode scanner),
// then records holding the typed text (MongoDB), then Qdrant's spelling-tolerant matches. Literal
// matches keep Qdrant's order among themselves. kind narrows it to one module.
func (a *App) searchRecords(c *gin.Context) {
	q, kind := strings.TrimSpace(c.Query("q")), c.Query("kind")
	if q == "" || len(q) > 100 {
		fail(c, 400, "Enter a search of up to 100 characters")
		return
	}
	if _, known := kinds[kind]; kind != "" && !known {
		fail(c, 404, "Unknown module")
		return
	}
	if kind != "" && !requireRead(c, kind) {
		return
	}
	ctx, tid := c.Request.Context(), tenant(c)
	base := bson.M{"tid": tid, "is_delete": bson.M{"$ne": true}, "is_settle": bson.M{"$ne": true}}
	// Every module, or the one asked for; staff and viewers never see what the company spends and pays its people.
	searched := []string{kind}
	if kind == "" {
		searched = slices.DeleteFunc(slices.Sorted(maps.Keys(kinds)), func(k string) bool {
			return (actor(c).Role == "staff" || actor(c).Role == "viewer") && slices.Contains(staffHidden, k)
		})
	}
	// The vector search runs beside the MongoDB ones, and has only a moment: it adds matches, it is not needed for them.
	type vectorHit struct {
		ids []string
		err error
	}
	vector := make(chan vectorHit, 1)
	go func() {
		defer func() {
			if r := recover(); r != nil {
				vector <- vectorHit{nil, fmt.Errorf("search stopped: %v", r)}
			}
		}()
		soon, cancel := context.WithTimeout(ctx, 1500*time.Millisecond)
		defer cancel()
		ids, err := a.index.search(soon, tid, kind, q, 30)
		vector <- vectorHit{ids, err}
	}()
	// find reads every searched module, newest first; limit keeps the newest of them all.
	find := func(extra bson.M, limit int64) ([]Record, error) {
		rows := []Record{}
		for _, k := range searched {
			opts := options.Find().SetSort(bson.D{{Key: "c_at", Value: -1}})
			if limit > 0 {
				opts.SetLimit(limit)
			}
			found, err := a.findRecords(ctx, k, merge(base, extra), opts)
			if err != nil {
				return nil, err
			}
			rows = append(rows, found...)
		}
		if limit > 0 {
			slices.SortStableFunc(rows, func(x, y Record) int { return y.CreatedAt.Compare(x.CreatedAt) })
			rows = rows[:min(int64(len(rows)), limit)]
		}
		return rows, nil
	}
	exact, err := find(bson.M{"$or": bson.A{bson.M{"qr": q}, bson.M{"code": q}}}, 0)
	if err != nil {
		dbError(c, err)
		return
	}
	or, err := a.textFilter(ctx, tid, q)
	if err != nil {
		dbError(c, err)
		return
	}
	literal, err := find(bson.M{"$or": or}, 30)
	if err != nil {
		dbError(c, err)
		return
	}
	engine, rank, similar := "qdrant", map[string]int{}, []Record{}
	hit := <-vector
	ids := hit.ids
	if hit.err != nil {
		if !errors.Is(hit.err, errSearchDown) {
			log.Printf("search: Qdrant query failed, using MongoDB only: %v", hit.err)
		}
		engine = "mongodb"
	} else if len(ids) > 0 {
		for i, id := range ids {
			rank[id] = i + 1
		}
		if similar, err = find(bson.M{"_id": bson.M{"$in": ids}}, 0); err != nil {
			dbError(c, err)
			return
		}
		slices.SortFunc(similar, func(x, y Record) int { return rank[x.ID] - rank[y.ID] })
	}
	// Records named by the text come first ("ramesh" finds the customer before his bills), then
	// Qdrant's order, then the rest (newest first).
	named := func(r Record) int {
		name, text := strings.ToLower(r.Name), strings.ToLower(q)
		switch {
		case strings.HasPrefix(name, text):
			return 0
		case strings.Contains(name, text):
			return 1
		}
		return 2
	}
	slices.SortStableFunc(literal, func(x, y Record) int {
		return cmp.Or(cmp.Compare(named(x), named(y)), cmp.Compare(cmp.Or(rank[x.ID], len(ids)+1), cmp.Or(rank[y.ID], len(ids)+1)))
	})
	rows := []Record{}
	for _, m := range slices.Concat(exact, literal, similar) {
		if !slices.ContainsFunc(rows, func(r Record) bool { return r.ID == m.ID }) {
			rows = append(rows, m)
		}
	}
	a.withNames(ctx, rows)
	c.JSON(200, gin.H{"message": fmt.Sprintf("%d matches", len(rows)), "data": rows, "engine": engine})
}
