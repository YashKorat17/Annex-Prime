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
	"net"
	"net/http"
	"slices"
	"strings"
	"sync"
	"sync/atomic"
	"time"
	"unicode"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// searchIndex keeps a searchable copy of every live record (customers, products, racks, invoices…) in Qdrant,
// filtered by company and kind. A point holds its words as a sparse vector and, as payload, only what search
// filters by (company, kind) and the stamp of the sync that wrote it: no names or codes, which MongoDB returns.
// MongoDB stays the source of truth: index failures are logged and search falls back to MongoDB.
type searchIndex struct {
	base, url, key string
	client         *http.Client
	down           atomic.Int64 // Unix time until which Qdrant is left alone, after a failure
	off            bool         // Qdrant is not used (cfg.Qdrant); search reads MongoDB only
	// stamp is the newest sync's stamp (Unix milliseconds), written on every point; a sync then deletes the
	// points that carry an older one, which are records deleted, settled or gone since (prune).
	stamp atomic.Int64
	gate  sync.RWMutex // a new stamp waits for writes still carrying the old one
	// stale: the whole copy must be written again (a sync failed, or Redis could not keep a company's dirty mark, see
	// searchDirty); healSearchIndex does it. A save that missed Qdrant marks only its company.
	stale   atomic.Bool
	syncing sync.Mutex // one resync at a time
}

// errSearchDown: Qdrant failed moments ago. With it down, every search and save would otherwise wait for
// the same timeout; a pause means MongoDB search answers at once until it may be back.
var errSearchDown = errors.New("qdrant is resting after a failure")

// maxQdrantReply bounds what one Qdrant reply may make the API hold (a search answers 30 IDs).
const maxQdrantReply = 4 << 20

func (q *searchIndex) resting() bool { return q.off || time.Now().Unix() < q.down.Load() }
func (q *searchIndex) failed()       { q.down.Store(time.Now().Add(30 * time.Second).Unix()) }

func newSearchIndex(cfg Config) *searchIndex {
	transport := &http.Transport{
		// Qdrant is on this machine or the private network: never through a proxy, which would see the API key.
		Proxy:                 nil,
		DialContext:           (&net.Dialer{Timeout: 3 * time.Second, KeepAlive: 30 * time.Second}).DialContext,
		MaxIdleConns:          16,
		MaxIdleConnsPerHost:   16,
		MaxConnsPerHost:       32,
		IdleConnTimeout:       90 * time.Second,
		ResponseHeaderTimeout: 30 * time.Second,
	}
	return &searchIndex{base: cfg.QdrantURL + "/collections/", url: cfg.QdrantURL + "/collections/" + cfg.QdrantCollection, key: cfg.QdrantKey, off: !cfg.Qdrant,
		// A redirect would carry the api-key header wherever it points, so none is followed.
		client: &http.Client{Timeout: time.Minute, Transport: transport, CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}}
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
	if rest, up := strings.CutPrefix(path, "../"); up {
		url = q.base + rest
	}
	req, err := http.NewRequestWithContext(ctx, method, url, reader)
	if err != nil {
		return err
	}
	if body != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	if q.key != "" {
		req.Header.Set("api-key", q.key)
	}
	res, err := q.client.Do(req)
	if err != nil {
		return err
	}
	defer func() {
		// Read to the end, the connection goes back to the pool for the next call instead of closing.
		_, _ = io.Copy(io.Discard, io.LimitReader(res.Body, 64<<10))
		_ = res.Body.Close()
	}()
	if res.StatusCode >= 300 {
		detail, _ := io.ReadAll(io.LimitReader(res.Body, 300))
		return fmt.Errorf("qdrant %s %s: HTTP %d %s", method, path, res.StatusCode, bytes.TrimSpace(detail))
	}
	if out == nil {
		return nil
	}
	return json.NewDecoder(io.LimitReader(res.Body, maxQdrantReply)).Decode(out)
}

// ensure makes the collection and its payload indexes. The sparse index lives on disk (memory-mapped), so
// Qdrant's memory stays small however many records there are; the operating system keeps the busy parts cached.
func (q *searchIndex) ensure(ctx context.Context) (made bool, err error) {
	// Collections of earlier versions (products only, then records without IDF) are replaced by this one.
	for _, old := range []string{"annexprime_product_search", "annexprime_record_search"} {
		_ = q.call(ctx, "DELETE", "../"+old, nil, nil)
	}
	var info struct {
		Result struct {
			Config struct {
				Params struct {
					Sparse map[string]struct {
						Index *struct {
							OnDisk *bool  `json:"on_disk"`
							Memory string `json:"memory"`
						} `json:"index"`
					} `json:"sparse_vectors"`
				} `json:"params"`
			} `json:"config"`
		} `json:"result"`
	}
	// IDF weighs rare words and trigrams above ones most records share ("payal" over "silver").
	// The payload (three small fields) stays on disk too; its indexes below are what filters read.
	if q.call(ctx, "GET", "", nil, &info) != nil {
		if err := q.call(ctx, "PUT", "", gin.H{"sparse_vectors": gin.H{"text": gin.H{"modifier": "idf", "index": gin.H{"on_disk": true}}}, "on_disk_payload": true}, nil); err != nil {
			return false, err
		}
		made = true
	} else if index := info.Result.Config.Params.Sparse["text"].Index; index == nil || ((index.OnDisk == nil || !*index.OnDisk) && index.Memory != "cold") {
		// A collection made by an earlier version keeps its sparse index in memory; Qdrant moves it to disk in the background.
		if err := q.call(ctx, "PATCH", "", gin.H{"sparse_vectors": gin.H{"text": gin.H{"index": gin.H{"on_disk": true}}}}, nil); err != nil {
			log.Printf("search: moving the Qdrant index to disk failed: %v", err)
		}
	}
	// Every search filters by company (is_tenant: Qdrant keeps each company's points together, so a search reads only
	// its own), and most by kind; a sync deletes by stamp, only ever by range, so the stamp needs no lookup index.
	for _, field := range []gin.H{
		{"field_name": "tenantId", "field_schema": gin.H{"type": "keyword", "is_tenant": true}},
		{"field_name": "kind", "field_schema": gin.H{"type": "keyword"}},
		{"field_name": "sync", "field_schema": gin.H{"type": "integer", "lookup": false, "range": true}},
	} {
		if err := q.call(ctx, "PUT", "/index?wait=true", field, nil); err != nil {
			return made, err
		}
	}
	return made, nil
}

// nextStamp starts a sync: from here on points carry a stamp newer than any written before. Writes still in
// flight with the older one finish first, so none of them lands after the sync's own write of the same record.
func (q *searchIndex) nextStamp() int64 {
	q.gate.Lock()
	defer q.gate.Unlock()
	next := max(time.Now().UnixMilli(), q.stamp.Load()+1)
	q.stamp.Store(next)
	return next
}

// upsert writes records' points; a caller notes a failure (searchDirty, or stale during a sync).
func (q *searchIndex) upsert(ctx context.Context, rows []Record) error {
	if q.resting() {
		return errSearchDown
	}
	q.gate.RLock()
	defer q.gate.RUnlock()
	stamp := q.stamp.Load()
	points, deleted := []gin.H{}, []string{}
	for _, p := range rows {
		// Qdrant takes UUIDs as point IDs; every record ID is one, and anything else would fail the whole batch.
		if _, err := uuid.Parse(p.ID); err != nil || len(p.ID) != 36 {
			continue
		}
		if p.IsDelete || p.IsSettle {
			deleted = append(deleted, p.ID)
			continue
		}
		vector := embed(recordText(p))
		if vector == nil {
			deleted = append(deleted, p.ID)
			continue
		}
		points = append(points, gin.H{"id": p.ID, "vector": gin.H{"text": vector}, "payload": gin.H{"tenantId": p.TenantID, "kind": p.Kind, "sync": stamp}})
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

// prune deletes the points the sync with this stamp did not write again (records deleted, settled or gone
// since, companies deleted) and points from before stamps. tid narrows it to one company.
func (q *searchIndex) prune(ctx context.Context, stamp int64, tid string) error {
	filter := gin.H{"should": []gin.H{{"key": "sync", "range": gin.H{"lt": stamp}}, {"is_empty": gin.H{"key": "sync"}}}}
	if tid != "" {
		filter["must"] = []gin.H{{"key": "tenantId", "match": gin.H{"value": tid}}}
	}
	if err := q.call(ctx, "POST", "/points/delete?wait=true", gin.H{"filter": filter}, nil); err != nil {
		q.failed()
		return err
	}
	return nil
}

// dropCompany deletes every point of a company that was deleted for good.
func (q *searchIndex) dropCompany(ctx context.Context, tid string) error {
	if q.off {
		return nil
	}
	if q.resting() {
		q.stale.Store(true) // the next full sync's prune removes them
		return errSearchDown
	}
	err := q.call(ctx, "POST", "/points/delete?wait=true", gin.H{"filter": gin.H{"must": []gin.H{{"key": "tenantId", "match": gin.H{"value": tid}}}}}, nil)
	if err != nil {
		q.failed()
		q.stale.Store(true)
	}
	return err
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
	// Qdrant gives up after 2 s rather than hold a search; the caller then searches MongoDB.
	err := q.call(ctx, "POST", "/points/query?timeout=2", gin.H{"query": vector, "using": "text", "limit": limit, "filter": gin.H{"must": must}, "with_payload": false, "with_vector": false}, &out)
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

// searchFields are the stored fields recordText reads, and the IDs withNames needs to fill in the names it
// shows: a sync reads only these, not whole records with their stock, comments and cost sheets.
var searchFields = bson.M{"tid": 1, "code": 1, "name": 1, "bus_n": 1, "email": 1, "phones": 1, "addr": 1, "city": 1, "gstin": 1, "uname": 1, "cat": 1, "grp": 1, "c": 1, "purity": 1,
	"hsn": 1, "qr": 1, "cus_id": 1, "type": 1, "method": 1, "status": 1, "date": 1, "notes": 1, "lines.pro_id": 1, "lines.rac_id": 1, "r_items.pro_id": 1, "st_grp.name": 1}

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
	v := &sparseVector{Indices: make([]uint32, 0, len(weights)), Values: make([]float32, 0, len(weights))}
	for index, w := range weights {
		v.Indices = append(v.Indices, index)
		v.Values = append(v.Values, w/float32(math.Sqrt(norm)))
	}
	return v
}

// syncSearchIndex rebuilds the Qdrant copy on start, and once Qdrant answers again after it missed changes
// (healSearchIndex): every live record is written with a new stamp, then every point with an older one goes,
// which takes out records deleted or settled since, and deleted companies too.
// ponytail: full resync per start; move to change streams or an outbox past a few hundred thousand records.
func (a *App) syncSearchIndex() {
	if a.index.off {
		log.Printf("search: Qdrant is off (USE_QDRANT), using MongoDB search")
		return
	}
	if !a.index.syncing.TryLock() {
		a.index.stale.Store(true) // one is running; the heal loop runs another after it
		return
	}
	defer a.index.syncing.Unlock()
	ctx, cancel := context.WithTimeout(context.Background(), fullSyncLimit)
	defer cancel()
	made, err := a.index.ensure(ctx)
	if err != nil {
		a.index.failed()
		a.index.stale.Store(true)
		log.Printf("search: Qdrant is unavailable, using MongoDB search: %v", err)
		return
	}
	// At start-up the copy is in step when a full sync finished into this collection before: the saves since went to it
	// one by one, and those that did not reach it marked their company (searchDirty), which the heal loop rewrites.
	if !made && !a.index.stale.Load() {
		if n, e := a.db.Collection("meta").CountDocuments(ctx, bson.M{"_id": searchSyncMeta}); e == nil && n > 0 {
			a.healDirty()
			return
		}
	}
	a.index.stale.Store(false)
	stamp := a.index.nextStamp()
	total := 0
	for _, kind := range slices.Sorted(maps.Keys(kinds)) {
		if err := a.syncKind(ctx, kind, bson.M{}, &total); err != nil {
			a.index.stale.Store(true)
			log.Printf("search: syncing %s failed: %v", kind, err)
			return
		}
	}
	if err := a.index.prune(ctx, stamp, ""); err != nil {
		a.index.stale.Store(true)
		log.Printf("search: removing old records from Qdrant failed: %v", err)
		return
	}
	if _, err := a.db.Collection("meta").UpdateOne(ctx, bson.M{"_id": searchSyncMeta}, bson.M{"$set": bson.M{"at": time.Now().UTC(), "n": total}}, options.UpdateOne().SetUpsert(true)); err != nil {
		log.Printf("search: %v", err)
	}
	log.Printf("search: %d records synced to Qdrant", total)
}

// Keeping the search copy in step. It used to be rewritten whole on every start-up and after any change that missed
// Qdrant: every record of every company, which on a large database (tens of millions of records) outlasted its 30
// minutes and then ran again every 5. Now the whole copy is written once (searchSyncMeta marks it done), and a save that
// does not reach Qdrant marks its company in a Redis set (searchDirty), which outlives a restart; the heal loop rewrites
// only those companies' points (resyncCompany).
const (
	searchSyncMeta = "search-sync-v1"
	fullSyncLimit  = 12 * time.Hour
)

func (a *App) searchDirtyKey() string { return "annexprime:" + a.cfg.Database + ":search-dirty" }

// searchDirty marks the companies of records whose save did not reach the search copy; past Redis too, the whole copy
// is rewritten.
func (a *App) searchDirty(tids ...string) {
	members := []any{}
	for _, tid := range tids {
		if tid != "" && !slices.Contains(members, any(tid)) {
			members = append(members, tid)
		}
	}
	if len(members) == 0 {
		return
	}
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	if err := a.redis.SAdd(ctx, a.searchDirtyKey(), members...).Err(); err != nil {
		a.index.stale.Store(true)
	}
}

func tidsOf(rows []Record) []string {
	out := make([]string, 0, len(rows))
	for _, r := range rows {
		out = append(out, r.TenantID)
	}
	return out
}

// healDirty rewrites the points of the companies marked dirty, a few at a time, while Qdrant answers.
func (a *App) healDirty() {
	for !a.index.resting() {
		ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
		tids, err := a.redis.SPopN(ctx, a.searchDirtyKey(), 20).Result()
		cancel()
		if err != nil || len(tids) == 0 {
			return
		}
		for _, tid := range tids {
			a.resyncCompany(tid)
		}
	}
}

// resyncCompany rewrites one company's points, after a restore replaced its records, and removes those of the
// records the restore took away. Other companies are left alone.
func (a *App) resyncCompany(tid string) {
	if a.index.off {
		return
	}
	a.index.syncing.Lock()
	defer a.index.syncing.Unlock()
	if a.index.resting() {
		a.searchDirty(tid)
		return
	}
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Minute)
	defer cancel()
	stamp := a.index.nextStamp()
	total := 0
	for _, kind := range slices.Sorted(maps.Keys(kinds)) {
		if err := a.syncKind(ctx, kind, bson.M{"tid": tid}, &total); err != nil {
			a.searchDirty(tid)
			log.Printf("search: syncing %s of %s failed: %v", kind, tid, err)
			return
		}
	}
	if err := a.index.prune(ctx, stamp, tid); err != nil {
		a.searchDirty(tid)
		log.Printf("search: removing old records of %s from Qdrant failed: %v", tid, err)
	}
}

// healSearchIndex resyncs once Qdrant is back after it missed changes, so search catches up without an API restart.
func (a *App) healSearchIndex() {
	if a.index.off {
		return
	}
	tick := time.NewTicker(5 * time.Minute)
	defer tick.Stop()
	for {
		select {
		case <-a.quit:
			return
		case <-tick.C:
			if a.index.resting() {
				continue
			}
			if a.index.stale.Load() {
				safely("search resync", a.syncSearchIndex)
			} else {
				safely("search heal", a.healDirty)
			}
		}
	}
}

// syncKind sends the live records of one kind matching where to Qdrant, 256 at a time, with the names they show.
func (a *App) syncKind(ctx context.Context, kind string, where bson.M, total *int) error {
	filter := merge(where, bson.M{"is_delete": bson.M{"$ne": true}, "is_settle": bson.M{"$ne": true}})
	cur, err := a.col(kind).Find(ctx, filter, options.Find().SetProjection(searchFields).SetBatchSize(256))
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
// source of truth: a full queue costs only search freshness, and a resync catches up (healSearchIndex).
func (a *App) indexRecords(rows ...Record) {
	if a.index.off {
		return
	}
	select {
	case a.indexQ <- rows:
	default:
		a.searchDirty(tidsOf(rows)...)
		log.Printf("search: the queue is full; %d records wait for their companies' resync", len(rows))
	}
}

// indexWorker sends queued records to Qdrant, one batch at a time. While Qdrant rests after a failure the
// batches are only noted, without reading their names: the resync once it is back brings them.
func (a *App) indexWorker() {
	for rows := range a.indexQ {
		if a.index.resting() {
			a.searchDirty(tidsOf(rows)...)
			continue
		}
		safely("search update", func() {
			ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
			defer cancel()
			a.withNames(ctx, rows) // a record is found by the names it shows, which it does not store
			if err := a.index.upsert(ctx, rows); err != nil {
				a.searchDirty(tidsOf(rows)...)
				log.Printf("search: index update failed; its company is resynced once Qdrant answers: %v", err)
			}
		})
	}
}

// literalBudget is how long search's text pass may read each module (searchRecords).
const literalBudget = 800 * time.Millisecond

// qrKinds are the kinds that carry a QR code (createRecord clears it on the rest).
var qrKinds = []string{"products", "racks"}

// searchRecords is hybrid: an exact QR or code match first (typed, or sent by a barcode scanner),
// then records holding the typed text (MongoDB), then Qdrant's spelling-tolerant matches. Literal
// matches keep Qdrant's order among themselves. kind narrows it to one module.
func (a *App) searchRecords(c *gin.Context) {
	// The best 15 unless the request asks for up to 60.
	limit, good := listLimit(c, 60)
	if !good {
		return
	}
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
		ids, err := a.index.search(soon, tid, kind, q, int(max(30, limit)))
		vector <- vectorHit{ids, err}
	}()
	// find reads every searched module at once, each newest first; limit keeps the newest of them all.
	// budget > 0 bounds each module's read: one that runs out gives what it found by then, nothing at worst.
	find := func(extra func(kind string) bson.M, limit int64, budget time.Duration) ([]Record, error) {
		found, errs := make([][]Record, len(searched)), make([]error, len(searched))
		var wg sync.WaitGroup
		for i, k := range searched {
			wg.Add(1)
			go func() {
				defer wg.Done()
				defer func() {
					if r := recover(); r != nil {
						errs[i] = fmt.Errorf("search stopped: %v", r)
					}
				}()
				opts := options.Find().SetSort(bson.D{{Key: "c_at", Value: -1}})
				if limit > 0 {
					opts.SetLimit(limit)
				}
				read := ctx
				if budget > 0 {
					var cancel context.CancelFunc
					read, cancel = context.WithTimeout(ctx, budget)
					defer cancel()
				}
				found[i], errs[i] = a.findRecords(read, k, merge(base, extra(k)), opts)
				if budget > 0 && errs[i] != nil && ctx.Err() == nil && (mongo.IsTimeout(errs[i]) || errors.Is(errs[i], context.DeadlineExceeded)) {
					found[i], errs[i] = nil, nil
				}
			}()
		}
		wg.Wait()
		if err := errors.Join(errs...); err != nil {
			return nil, err
		}
		rows := slices.Concat(found...)
		if limit > 0 {
			slices.SortStableFunc(rows, func(x, y Record) int { return y.CreatedAt.Compare(x.CreatedAt) })
			rows = rows[:min(int64(len(rows)), limit)]
		}
		return rows, nil
	}
	// A code is unique in its kind (one index lookup); only products and racks have QR codes as well.
	exact, err := find(func(k string) bson.M {
		if slices.Contains(qrKinds, k) {
			return bson.M{"$or": bson.A{bson.M{"qr": q}, bson.M{"code": q}}}
		}
		return bson.M{"code": q}
	}, 0, 0)
	if err != nil {
		dbError(c, err)
		return
	}
	or, err := a.textFilter(ctx, tid, q)
	if err != nil {
		dbError(c, err)
		return
	}
	// The text is looked for in every field of every record of each module, which no index serves: a rare word reads a
	// company's every record. That pass has literalBudget; on a busy server it gives what it found by then, and the exact
	// matches and Qdrant's carry the rest, so searches cannot hold the disk from everyone else.
	literal, err := find(func(string) bson.M { return bson.M{"$or": or} }, max(30, limit), literalBudget)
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
		if similar, err = find(func(string) bson.M { return bson.M{"_id": bson.M{"$in": ids}} }, 0, 0); err != nil {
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
	rows, seen := []Record{}, map[string]bool{}
	for _, m := range slices.Concat(exact, literal, similar) {
		if !seen[m.ID] && int64(len(rows)) < limit {
			seen[m.ID] = true
			rows = append(rows, m)
		}
	}
	a.withNames(ctx, rows)
	c.JSON(200, gin.H{"message": fmt.Sprintf("%d matches", len(rows)), "data": rows, "engine": engine})
}
