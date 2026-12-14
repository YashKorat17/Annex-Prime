package app

import (
	"cmp"
	"context"
	"errors"
	"fmt"
	"log"
	"maps"
	"slices"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"time"
	"unicode"
	"unicode/utf8"

	"annexprime/backend/internal/docdb"
	"annexprime/backend/internal/docdb/options"
	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"github.com/redis/go-redis/v9"
	"go.mongodb.org/mongo-driver/v2/bson"
)

// searchIndex keeps a searchable copy of every live record in Redis 8.10 RediSearch hashes (rs:rec:<db>:<id>),
// replacing Qdrant so caching, pub/sub, sessions, and BM25/fuzzy search all run inside one Redis instance.
type searchIndex struct {
	redis   *redis.Client
	idxName string
	prefix  string
	down    atomic.Int64 // Unix time until which RediSearch is rested after a failure
	off     bool         // RediSearch disabled when real Redis is off (dev miniredis)
	stamp   atomic.Int64
	gate    sync.RWMutex
	stale   atomic.Bool
	syncing sync.Mutex
}

var errSearchDown = errors.New("redis search is resting after a failure")

func (q *searchIndex) resting() bool { return q.off || time.Now().Unix() < q.down.Load() }
func (q *searchIndex) failed()       { q.down.Store(time.Now().Add(30 * time.Second).Unix()) }

func newSearchIndex(cfg Config, r *redis.Client) *searchIndex {
	return &searchIndex{
		redis:   r,
		idxName: "idx:annexprime:" + cfg.Database + ":records",
		prefix:  "rs:rec:" + cfg.Database + ":",
		off:     !cfg.Redis,
	}
}

func (q *searchIndex) ensure(ctx context.Context) (made bool, err error) {
	if q.off {
		return false, nil
	}
	if err := q.redis.Do(ctx, "FT.INFO", q.idxName).Err(); err == nil {
		return false, nil
	}
	err = q.redis.Do(ctx,
		"FT.CREATE", q.idxName,
		"ON", "HASH",
		"PREFIX", "1", q.prefix,
		"NOOFFSETS", "NOHL",
		"SCHEMA",
		"tid", "TAG",
		"kind", "TAG",
		"code", "TAG",
		"qr", "TAG",
		"name", "TEXT", "WEIGHT", "5.0",
		"txt", "TEXT", "WEIGHT", "1.0",
		"sync", "NUMERIC",
	).Err()
	if err != nil && !strings.Contains(strings.ToLower(err.Error()), "already exists") {
		return false, err
	}
	return err == nil, nil
}

func (q *searchIndex) nextStamp() int64 {
	q.gate.Lock()
	defer q.gate.Unlock()
	next := max(time.Now().UnixMilli(), q.stamp.Load()+1)
	q.stamp.Store(next)
	return next
}

// escapeTag escapes RediSearch TAG punctuation so tenant IDs, codes and QR strings match literally.
func escapeTag(s string) string {
	var b strings.Builder
	b.Grow(len(s) + 8)
	for _, r := range s {
		switch r {
		case ',', '.', '<', '>', '{', '}', '[', ']', '"', '\'', ':', ';', '!', '@', '#', '$', '%', '^', '&', '*', '(', ')', '-', '+', '=', '~', '|', '\\', '/', ' ':
			b.WriteByte('\\')
		}
		b.WriteRune(r)
	}
	return b.String()
}

// upsert writes records as compact Redis hashes in one pipeline round-trip.
func (q *searchIndex) upsert(ctx context.Context, rows []Record) error {
	if q.resting() {
		return errSearchDown
	}
	q.gate.RLock()
	defer q.gate.RUnlock()
	stamp := q.stamp.Load()
	pipe := q.redis.Pipeline()
	ops := 0
	for _, p := range rows {
		if _, err := uuid.Parse(p.ID); err != nil || len(p.ID) != 36 {
			continue
		}
		key := q.prefix + p.ID
		if p.IsDelete || p.IsSettle {
			pipe.Del(ctx, key)
			ops++
			continue
		}
		txt := strings.TrimSpace(recordText(p))
		if txt == "" {
			pipe.Del(ctx, key)
			ops++
			continue
		}
		name := strings.TrimSpace(cmp.Or(p.Name, p.CustomerName, p.BusinessName))
		pipe.HSet(ctx, key,
			"tid", p.TenantID,
			"kind", p.Kind,
			"code", strings.ToLower(strings.TrimSpace(p.Code)),
			"qr", strings.ToLower(strings.TrimSpace(p.QRCode)),
			"name", name,
			"txt", strings.ToLower(txt),
			"sync", stamp,
		)
		ops++
	}
	if ops == 0 {
		return nil
	}
	if _, err := pipe.Exec(ctx); err != nil {
		q.failed()
		return err
	}
	return nil
}

// deleteByQuery deletes matching hash keys in batches of 1,000 via RediSearch NOCONTENT.
func (q *searchIndex) deleteByQuery(ctx context.Context, query string) error {
	for {
		res, err := q.redis.Do(ctx, "FT.SEARCH", q.idxName, query, "NOCONTENT", "LIMIT", "0", "1000").Result()
		if err != nil {
			q.failed()
			return err
		}
		ids, _ := parseFTSearchResults(res, "")
		if len(ids) == 0 {
			return nil
		}
		pipe := q.redis.Pipeline()
		for _, k := range ids {
			pipe.Del(ctx, k)
		}
		if _, err := pipe.Exec(ctx); err != nil {
			q.failed()
			return err
		}
		if len(ids) < 1000 {
			return nil
		}
	}
}

func (q *searchIndex) prune(ctx context.Context, stamp int64, tid string) error {
	query := fmt.Sprintf("@sync:[-inf (%d]", stamp)
	if tid != "" {
		query = fmt.Sprintf("@tid:{%s} %s", escapeTag(tid), query)
	}
	return q.deleteByQuery(ctx, query)
}

func (q *searchIndex) dropCompany(ctx context.Context, tid string) error {
	if q.off {
		return nil
	}
	if q.resting() {
		q.stale.Store(true)
		return errSearchDown
	}
	err := q.deleteByQuery(ctx, fmt.Sprintf("@tid:{%s}", escapeTag(tid)))
	if err != nil {
		q.stale.Store(true)
	}
	return err
}

func buildSearchTerms(text string) []string {
	var clauses []string
	seen := map[string]bool{}
	for _, w := range strings.FieldsFunc(strings.ToLower(text), func(r rune) bool { return !unicode.IsLetter(r) && !unicode.IsDigit(r) }) {
		if w == "" || seen[w] {
			continue
		}
		seen[w] = true
		n := utf8.RuneCountInString(w)
		switch {
		case n >= 7:
			clauses = append(clauses, fmt.Sprintf("(%s*|%%%%%s%%%%)", w, w))
		case n >= 4:
			clauses = append(clauses, fmt.Sprintf("(%s*|%%%s%%)", w, w))
		case n >= 2:
			clauses = append(clauses, w+"*")
		default:
			clauses = append(clauses, w)
		}
		if len(clauses) >= 12 {
			break
		}
	}
	return clauses
}

func (q *searchIndex) search(ctx context.Context, tid, kind, text string, limit int) ([]string, error) {
	if q.resting() {
		return nil, errSearchDown
	}
	terms := buildSearchTerms(text)
	clean := strings.ToLower(strings.TrimSpace(text))
	if len(terms) == 0 && clean == "" {
		return []string{}, nil
	}
	filter := "@tid:{" + escapeTag(tid) + "}"
	if kind != "" {
		filter += " @kind:{" + escapeTag(kind) + "}"
	}
	var matchParts []string
	if clean != "" && !strings.ContainsAny(clean, " \t\r\n") {
		esc := escapeTag(clean)
		matchParts = append(matchParts, "@code:{"+esc+"}", "@qr:{"+esc+"}")
	}
	if len(terms) > 0 {
		joined := strings.Join(terms, "|")
		matchParts = append(matchParts, "@name:("+joined+")", "@txt:("+joined+")")
	}
	query := filter + " (" + strings.Join(matchParts, " | ") + ")"
	res, err := q.redis.Do(ctx, "FT.SEARCH", q.idxName, query, "NOCONTENT", "WITHSCORES", "LIMIT", "0", strconv.Itoa(limit), "DIALECT", "2").Result()
	if err != nil {
		q.failed()
		return nil, err
	}
	ids, scores := parseFTSearchResults(res, q.prefix)
	if len(ids) == 0 {
		return []string{}, nil
	}
	if len(scores) == len(ids) && scores[0] > 0 {
		out := make([]string, 0, len(ids))
		minScore := scores[0] * 0.25
		for i, id := range ids {
			if scores[i] >= minScore {
				out = append(out, id)
			}
		}
		return out, nil
	}
	return ids, nil
}

// parseFTSearchResults handles both RESP2 ([]any) and RESP3 (map[any]any) RediSearch replies.
func parseFTSearchResults(raw any, stripPrefix string) ([]string, []float64) {
	trim := func(key string) string {
		if stripPrefix != "" {
			return strings.TrimPrefix(key, stripPrefix)
		}
		return key
	}
	toScore := func(v any) float64 {
		switch s := v.(type) {
		case float64:
			return s
		case string:
			f, _ := strconv.ParseFloat(s, 64)
			return f
		case int64:
			return float64(s)
		default:
			return 0
		}
	}
	switch r := raw.(type) {
	case map[any]any:
		resList, _ := r["results"].([]any)
		ids := make([]string, 0, len(resList))
		scores := make([]float64, 0, len(resList))
		for _, item := range resList {
			m, ok := item.(map[any]any)
			if !ok {
				continue
			}
			id, _ := m["id"].(string)
			if id == "" {
				continue
			}
			ids = append(ids, trim(id))
			if sc, ok := m["score"]; ok {
				scores = append(scores, toScore(sc))
			}
		}
		return ids, scores
	case []any:
		if len(r) <= 1 {
			return nil, nil
		}
		hasScores := len(r) >= 3
		if hasScores {
			if _, ok := r[2].(string); ok {
				if _, err := strconv.ParseFloat(r[2].(string), 64); err != nil {
					hasScores = false
				}
			} else if _, ok := r[2].(float64); !ok {
				hasScores = false
			}
		}
		ids := make([]string, 0, len(r))
		var scores []float64
		step := 1
		if hasScores {
			step = 2
			scores = make([]float64, 0, len(r)/2)
		}
		for i := 1; i < len(r); i += step {
			id, ok := r[i].(string)
			if !ok || id == "" {
				continue
			}
			ids = append(ids, trim(id))
			if hasScores && i+1 < len(r) {
				scores = append(scores, toScore(r[i+1]))
			}
		}
		return ids, scores
	default:
		return nil, nil
	}
}

func recordText(r Record) string {
	parts := []string{r.Name, r.Name, r.CustomerName, r.CustomerName, r.BusinessName, r.Code, r.Category, string(r.Metal), r.Purity, r.HSN, r.Email, r.GSTIN, r.Username, r.Method,
		r.Address, r.City, r.Type, r.Status, r.Date, r.Notes}
	if r.QRCode != r.Code {
		parts = append(parts, r.QRCode)
	}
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

var searchFields = bson.M{"tid": 1, "code": 1, "name": 1, "bus_n": 1, "email": 1, "phones": 1, "addr": 1, "city": 1, "gstin": 1, "uname": 1, "cat": 1, "grp": 1, "c": 1, "purity": 1,
	"hsn": 1, "qr": 1, "cus_id": 1, "type": 1, "method": 1, "status": 1, "date": 1, "notes": 1, "lines.pro_id": 1, "lines.rac_id": 1, "r_items.pro_id": 1, "st_grp.name": 1}

const (
	searchSyncMeta = "search-sync-redis-v1"
	fullSyncLimit  = 12 * time.Hour
)

func (a *App) syncSearchIndex() {
	if a.index.off {
		log.Printf("search: Redis 8.10 RediSearch is off (USE_REDIS=no), using ScyllaDB search")
		return
	}
	if !a.index.syncing.TryLock() {
		a.index.stale.Store(true)
		return
	}
	defer a.index.syncing.Unlock()
	ctx, cancel := context.WithTimeout(context.Background(), fullSyncLimit)
	defer cancel()
	made, err := a.index.ensure(ctx)
	if err != nil {
		a.index.failed()
		a.index.stale.Store(true)
		log.Printf("search: Redis 8.10 RediSearch unavailable, using ScyllaDB search: %v", err)
		return
	}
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
			log.Printf("search: syncing %s to Redis failed: %v", kind, err)
			return
		}
	}
	if err := a.index.prune(ctx, stamp, ""); err != nil {
		a.index.stale.Store(true)
		log.Printf("search: pruning old records from Redis failed: %v", err)
		return
	}
	if _, err := a.db.Collection("meta").UpdateOne(ctx, bson.M{"_id": searchSyncMeta}, bson.M{"$set": bson.M{"at": time.Now().UTC(), "n": total}}, options.UpdateOne().SetUpsert(true)); err != nil {
		log.Printf("search: %v", err)
	}
	log.Printf("search: %d records synced to Redis 8.10 RediSearch", total)
}

func (a *App) searchDirtyKey() string { return "annexprime:" + a.cfg.Database + ":search-dirty" }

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
			log.Printf("search: syncing %s of %s to Redis failed: %v", kind, tid, err)
			return
		}
	}
	if err := a.index.prune(ctx, stamp, tid); err != nil {
		a.searchDirty(tid)
		log.Printf("search: pruning old records of %s from Redis failed: %v", tid, err)
	}
}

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

func (a *App) indexWorker() {
	for rows := range a.indexQ {
		if a.index.resting() {
			a.searchDirty(tidsOf(rows)...)
			continue
		}
		safely("search update", func() {
			ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
			defer cancel()
			a.withNames(ctx, rows)
			if err := a.index.upsert(ctx, rows); err != nil {
				a.searchDirty(tidsOf(rows)...)
				log.Printf("search: Redis index update failed; company queued for resync: %v", err)
			}
		})
	}
}

const literalBudget = 800 * time.Millisecond

var qrKinds = []string{"products", "racks"}

// searchRecords combines exact QR/code lookups (ScyllaDB index) with Redis 8.10 RediSearch BM25/fuzzy search
// and a bounded ScyllaDB literal fallback.
func (a *App) searchRecords(c *gin.Context) {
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
	searched := []string{kind}
	if kind == "" {
		searched = slices.DeleteFunc(slices.Sorted(maps.Keys(kinds)), func(k string) bool {
			return (actor(c).Role == "staff" || actor(c).Role == "viewer") && slices.Contains(staffHidden, k)
		})
	}
	type searchHit struct {
		ids []string
		err error
	}
	rsCh := make(chan searchHit, 1)
	go func() {
		defer func() {
			if r := recover(); r != nil {
				rsCh <- searchHit{nil, fmt.Errorf("search stopped: %v", r)}
			}
		}()
		soon, cancel := context.WithTimeout(ctx, 1500*time.Millisecond)
		defer cancel()
		ids, err := a.index.search(soon, tid, kind, q, int(max(30, limit)))
		rsCh <- searchHit{ids, err}
	}()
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
				if budget > 0 && errs[i] != nil && ctx.Err() == nil && (docdb.IsTimeout(errs[i]) || errors.Is(errs[i], context.DeadlineExceeded)) {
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
	engine, rank, similar := "redis", map[string]int{}, []Record{}
	hit := <-rsCh
	ids := hit.ids
	if hit.err == nil {
		if len(ids) > 0 {
			for i, id := range ids {
				rank[id] = i + 1
			}
			if similar, err = find(func(string) bson.M { return bson.M{"_id": bson.M{"$in": ids}} }, 0, 0); err != nil {
				dbError(c, err)
				return
			}
			slices.SortFunc(similar, func(x, y Record) int { return rank[x.ID] - rank[y.ID] })
		}
	} else {
		if !errors.Is(hit.err, errSearchDown) {
			log.Printf("search: Redis 8.10 RediSearch failed, using ScyllaDB fallback: %v", hit.err)
		}
		engine = "scylladb"
	}
	// Run ScyllaDB literal scan only if Redis search missed or returned fewer than requested matches.
	var literal []Record
	if hit.err != nil || int64(len(exact)+len(similar)) < limit {
		or, err := a.textFilter(ctx, tid, q)
		if err != nil {
			dbError(c, err)
			return
		}
		if literal, err = find(func(string) bson.M { return bson.M{"$or": or} }, max(30, limit), literalBudget); err != nil {
			dbError(c, err)
			return
		}
	}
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
	for _, m := range slices.Concat(exact, similar, literal) {
		if !seen[m.ID] && int64(len(rows)) < limit {
			seen[m.ID] = true
			rows = append(rows, m)
		}
	}
	a.withNames(ctx, rows)
	c.JSON(200, gin.H{"message": fmt.Sprintf("%d matches", len(rows)), "data": rows, "engine": engine})
}
