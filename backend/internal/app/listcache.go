package app

import (
	"bytes"
	"compress/gzip"
	"container/list"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"strconv"
	"sync"
	"sync/atomic"
	"time"

	"annexprime/backend/internal/docdb"
	"annexprime/backend/internal/docdb/options"
	"github.com/gin-gonic/gin"
	"github.com/redis/go-redis/v9"
	"go.mongodb.org/mongo-driver/v2/bson"
)

const (
	listHoldFor   = 10 * time.Minute
	listHoldBytes = 256 << 20
	listShards    = 64
	localStampTTL = 250 * time.Millisecond
)

type heldList struct {
	key, stamp string
	gz         []byte
	at         time.Time
}

type listShard struct {
	mu    sync.Mutex
	m     map[string]*list.Element
	order *list.List
	bytes int
}

type localStamp struct {
	gen      uint64
	redisVal string
	until    time.Time
}

type stampShard struct {
	mu sync.RWMutex
	m  map[string]*localStamp
}

// listCache holds pre-compressed first pages sharded 64-way plus a fast local lver stamp cache
// so hot record list endpoints avoid global lock contention and duplicate Redis RTTs.
type listCache struct {
	shards    [listShards]listShard
	stamps    [listShards]stampShard
	clearGen  atomic.Uint64
	perShardB int
}

func newListCache() *listCache {
	l := &listCache{perShardB: max(1<<20, listHoldBytes/listShards)}
	for i := range l.shards {
		l.shards[i].m = map[string]*list.Element{}
		l.shards[i].order = list.New()
		l.stamps[i].m = map[string]*localStamp{}
	}
	return l
}

func (l *listCache) shardFor(key string) *listShard {
	return &l.shards[hotShardIdx(key)]
}

func (l *listCache) stampShardFor(tid string) *stampShard {
	return &l.stamps[hotShardIdx(tid)]
}

func (l *listCache) get(key, stamp string) []byte {
	s := l.shardFor(key)
	s.mu.Lock()
	defer s.mu.Unlock()
	el, ok := s.m[key]
	if !ok {
		return nil
	}
	h := el.Value.(*heldList)
	if h.stamp != stamp || time.Since(h.at) > listHoldFor {
		s.drop(el)
		return nil
	}
	s.order.MoveToFront(el)
	return h.gz
}

func (l *listCache) put(key, stamp string, gz []byte) {
	s := l.shardFor(key)
	s.mu.Lock()
	defer s.mu.Unlock()
	if el, ok := s.m[key]; ok {
		s.drop(el)
	}
	s.m[key] = s.order.PushFront(&heldList{key: key, stamp: stamp, gz: gz, at: time.Now()})
	s.bytes += len(gz)
	for s.bytes > l.perShardB && s.order.Len() > 0 {
		s.drop(s.order.Back())
	}
}

func (s *listShard) drop(el *list.Element) {
	h := el.Value.(*heldList)
	s.order.Remove(el)
	delete(s.m, h.key)
	s.bytes -= len(h.gz)
}

func (l *listCache) bump(tid string) {
	st := l.stampShardFor(tid)
	st.mu.Lock()
	entry := st.m[tid]
	if entry == nil {
		entry = &localStamp{}
		st.m[tid] = entry
	}
	entry.gen++
	entry.redisVal = ""
	entry.until = time.Time{}
	st.mu.Unlock()
}

func (l *listCache) currentGen(tid string) uint64 {
	cg := l.clearGen.Load()
	st := l.stampShardFor(tid)
	st.mu.RLock()
	entry := st.m[tid]
	var g uint64
	if entry != nil {
		g = entry.gen
	}
	st.mu.RUnlock()
	return cg ^ g
}

func (l *listCache) cachedStamp(tid string) (string, uint64, bool) {
	cg := l.clearGen.Load()
	now := time.Now()
	st := l.stampShardFor(tid)
	st.mu.RLock()
	entry := st.m[tid]
	if entry != nil && entry.redisVal != "" && now.Before(entry.until) {
		val, g := entry.redisVal, cg^entry.gen
		st.mu.RUnlock()
		return val, g, true
	}
	st.mu.RUnlock()
	return "", 0, false
}

func (l *listCache) storeStamp(tid, val string, genBefore uint64) {
	cg := l.clearGen.Load()
	st := l.stampShardFor(tid)
	st.mu.Lock()
	entry := st.m[tid]
	if entry == nil {
		entry = &localStamp{}
		st.m[tid] = entry
	}
	if (cg ^ entry.gen) == genBefore {
		entry.redisVal = val
		entry.until = time.Now().Add(localStampTTL)
	}
	st.mu.Unlock()
}

func (l *listCache) clear() {
	l.clearGen.Add(1)
	for i := range l.shards {
		s := &l.shards[i]
		s.mu.Lock()
		clear(s.m)
		s.order.Init()
		s.bytes = 0
		s.mu.Unlock()
		st := &l.stamps[i]
		st.mu.Lock()
		clear(st.m)
		st.mu.Unlock()
	}
}

func nameSources(kind string) []string {
	switch kind {
	case "invoices", "retail", "estimates", "orders":
		return []string{"customers", "products", "racks"}
	case "racks":
		return []string{"products"}
	case "works", "wages":
		return []string{"employees"}
	case "customers", "employees", "products":
		return nil
	}
	return []string{"customers"}
}

var byUpdated = bson.D{{Key: "tid", Value: 1}, {Key: "u_at", Value: 1}}

func (a *App) listVerKey(tid string) string { return "annexprime:" + a.cfg.Database + ":lver:" + tid }

func (a *App) listStamp(ctx context.Context, tid, kind string) (string, uint64, time.Time, error) {
	if cached, gen, ok := a.lists.cachedStamp(tid); ok {
		return cached, gen, time.Time{}, nil
	}
	gen := a.lists.currentGen(tid)
	if v, err := a.redis.Get(ctx, a.listVerKey(tid)).Result(); err == nil && v != "" {
		stamp := "v:" + v
		a.lists.storeStamp(tid, stamp, gen)
		return stamp, gen, time.Time{}, nil
	} else if errors.Is(err, redis.Nil) {
		_ = a.redis.SetNX(ctx, a.listVerKey(tid), "1", 30*24*time.Hour).Err()
		if v, err2 := a.redis.Get(ctx, a.listVerKey(tid)).Result(); err2 == nil && v != "" {
			stamp := "v:" + v
			a.lists.storeStamp(tid, stamp, gen)
			return stamp, gen, time.Time{}, nil
		}
	}
	sources := append([]string{kind}, nameSources(kind)...)
	parts, errs, lasts := make([]string, len(sources)), make([]error, len(sources)), make([]time.Time, len(sources))
	var wg sync.WaitGroup
	for i, k := range sources {
		wg.Add(1)
		go func() {
			defer wg.Done()
			var last struct {
				ID string    `bson:"_id"`
				At time.Time `bson:"u_at"`
			}
			err := a.col(k).FindOne(ctx, bson.M{"tid": tid}, options.FindOne().SetHint(byUpdated).SetSort(bson.D{{Key: "u_at", Value: -1}}).SetProjection(bson.M{"u_at": 1})).Decode(&last)
			if err != nil && !errors.Is(err, docdb.ErrNoDocuments) {
				errs[i] = err
				return
			}
			parts[i], lasts[i] = fmt.Sprintf("%s:%d:%s", k, last.At.UnixMilli(), last.ID), last.At
		}()
	}
	wg.Wait()
	newest := time.Time{}
	for i := range sources {
		if errs[i] != nil {
			return "", gen, newest, errs[i]
		}
		if lasts[i].After(newest) {
			newest = lasts[i]
		}
	}
	return fmt.Sprint(parts), gen, newest, nil
}

type errBusy struct{}

func (errBusy) Error() string { return "busy" }

func (a *App) sendHeldList(c *gin.Context, key, kind string, limit int64, build func(cursor int64) (gin.H, error)) bool {
	gw, gzipped := c.Writer.(*gzipWriter)
	if !gzipped {
		return false
	}
	ctx, tid := c.Request.Context(), tenant(c)
	cursor := syncCursor(time.Now())
	stamp, gen, newest, err := a.listStamp(ctx, tid, kind)
	if err != nil {
		return false
	}
	if gz := a.lists.get(key, stamp); gz != nil {
		gw.sendCompressed(gz)
		return true
	}
	res, err, _ := a.listGroup.Do(key+"|"+stamp, func() (any, error) {
		if gz := a.lists.get(key, stamp); gz != nil {
			return gz, nil
		}
		select {
		case a.seats <- struct{}{}:
		default:
			t := time.NewTimer(heavyWait)
			select {
			case a.seats <- struct{}{}:
				t.Stop()
			case <-t.C:
				return nil, errBusy{}
			}
		}
		defer a.leaveSeat()
		body, berr := build(cursor)
		if berr != nil {
			return nil, berr
		}
		raw, merr := json.Marshal(body)
		if merr != nil {
			return nil, merr
		}
		var buf bytes.Buffer
		z := gzipPool.Get().(*gzip.Writer)
		z.Reset(&buf)
		_, _ = z.Write(raw)
		_ = z.Close()
		gzipPool.Put(z)
		gz := buf.Bytes()
		if a.lists.currentGen(tid) == gen && (newest.IsZero() || time.Since(newest) > syncOverlap) {
			a.lists.put(key, stamp, gz)
		}
		return gz, nil
	})
	if err != nil {
		if _, busy := err.(errBusy); busy {
			c.Header("Retry-After", "2")
			fail(c, 503, "The server is busy; trying again in a moment")
			return true
		}
		operationError(c, err)
		return true
	}
	gw.sendCompressed(res.([]byte))
	return true
}

func (a *App) heldFirstPage(c *gin.Context, kind string, filter bson.M, limit int64) bool {
	ctx, tid := c.Request.Context(), tenant(c)
	key := tid + "|" + kind + "|" + strconv.FormatInt(limit, 10)
	return a.sendHeldList(c, key, kind, limit, func(cursor int64) (gin.H, error) {
		rows, next, err := a.pageAfter(ctx, kind, filter, "", limit)
		if err != nil {
			return nil, err
		}
		a.withNames(ctx, rows)
		return gin.H{"message": fmt.Sprintf("%d %s found", len(rows), kind), "data": rows, "next": next, "limit": limit, "cursor": cursor}, nil
	})
}

func (a *App) heldPagedPage(c *gin.Context, kind string, filter bson.M, page, limit int64) bool {
	ctx, tid := c.Request.Context(), tenant(c)
	key := fmt.Sprintf("%s|p|%s|%d|%d", tid, kind, page, limit)
	return a.sendHeldList(c, key, kind, limit, func(_ int64) (gin.H, error) {
		rows, err := a.findRecords(ctx, kind, filter, options.Find().SetSort(bson.D{{Key: "c_at", Value: -1}, {Key: "_id", Value: 1}}).SetSkip((page-1)*limit).SetLimit(limit))
		if err != nil {
			return nil, err
		}
		a.withNames(ctx, rows)
		total := (page-1)*limit + int64(len(rows))
		if int64(len(rows)) == limit {
			if total, err = a.col(kind).CountDocuments(ctx, filter); err != nil {
				return nil, err
			}
		}
		return gin.H{"message": fmt.Sprintf("%d %s found", total, kind), "data": rows, "total": total, "page": page, "limit": limit}, nil
	})
}

func (w *gzipWriter) sendCompressed(gz []byte) {
	w.Header().Set("Content-Type", "application/json; charset=utf-8")
	w.Header().Set("Content-Length", strconv.Itoa(len(gz)))
	w.ResponseWriter.WriteHeader(200)
	_, _ = w.ResponseWriter.Write(gz)
}
