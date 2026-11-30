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
	"time"

	"annexprime/backend/internal/docdb"
	"annexprime/backend/internal/docdb/options"
	"github.com/gin-gonic/gin"
	"github.com/redis/go-redis/v9"
	"go.mongodb.org/mongo-driver/v2/bson"
)

// Whole lists, held. Opening the app loads every list whole: for a company of 3,000 records that is 800 bills read,
// decoded, written as JSON and compressed, some 200 ms of the server for the bills alone, and the same again on each
// device, tab and reload while nothing changed. The first page of each list is kept here as sent (compressed), and a
// request is served it while the list is as it was: no record of its kind, nor of the parties, products and racks
// whose names it shows, was saved, added, deleted or settled since. Two index-only probes a kind tell (listStamp): how
// many records the company keeps, and when one was last saved, from the (tid, u_at) index.
//
// A list whose newest save is younger than syncOverlap is not kept, as a save may still be committing; a restore drops
// them all (changed "all"); none is served past listHoldFor, for a change made around the API's own saves. A reply
// served from here carries the cursor of when it was read, so the app's next delta brings anything since.
const (
	listHoldFor   = 10 * time.Minute
	listHoldBytes = 256 << 20
)

type heldList struct {
	key, stamp string
	gz         []byte
	at         time.Time
}

type listCache struct {
	mu    sync.Mutex
	m     map[string]*list.Element // key → element of order holding a *heldList
	order *list.List               // most recently served first
	bytes int
}

func newListCache() *listCache { return &listCache{m: map[string]*list.Element{}, order: list.New()} }

func (l *listCache) get(key, stamp string) []byte {
	l.mu.Lock()
	defer l.mu.Unlock()
	el, ok := l.m[key]
	if !ok {
		return nil
	}
	h := el.Value.(*heldList)
	if h.stamp != stamp || time.Since(h.at) > listHoldFor {
		l.drop(el)
		return nil
	}
	l.order.MoveToFront(el)
	return h.gz
}

func (l *listCache) put(key, stamp string, gz []byte) {
	l.mu.Lock()
	defer l.mu.Unlock()
	if el, ok := l.m[key]; ok {
		l.drop(el)
	}
	l.m[key] = l.order.PushFront(&heldList{key: key, stamp: stamp, gz: gz, at: time.Now()})
	l.bytes += len(gz)
	for l.bytes > listHoldBytes && l.order.Len() > 0 {
		l.drop(l.order.Back())
	}
}

// drop takes an element out; the caller holds mu.
func (l *listCache) drop(el *list.Element) {
	h := el.Value.(*heldList)
	l.order.Remove(el)
	delete(l.m, h.key)
	l.bytes -= len(h.gz)
}

func (l *listCache) clear() {
	l.mu.Lock()
	defer l.mu.Unlock()
	clear(l.m)
	l.order.Init()
	l.bytes = 0
}

// nameSources are the kinds whose names a list of kind shows (withNames): its party, its lines' products and racks.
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

// listStamp returns the company's current list version from Redis (bumped on every record/company mutation),
// sparing ScyllaDB full-partition COUNT(*) scans on every list open; falls back to u_at probes if Redis misses.
func (a *App) listStamp(ctx context.Context, tid, kind string) (string, time.Time, error) {
	if v, err := a.redis.Get(ctx, a.listVerKey(tid)).Result(); err == nil && v != "" {
		return "v:" + v, time.Time{}, nil
	} else if errors.Is(err, redis.Nil) {
		_ = a.redis.SetNX(ctx, a.listVerKey(tid), "1", 30*24*time.Hour).Err()
		if v, err2 := a.redis.Get(ctx, a.listVerKey(tid)).Result(); err2 == nil && v != "" {
			return "v:" + v, time.Time{}, nil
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
			return "", newest, errs[i]
		}
		if lasts[i].After(newest) {
			newest = lasts[i]
		}
	}
	return fmt.Sprint(parts), newest, nil
}

// heldFirstPage answers the first page of a whole list (after=, no search) from the held copy when the list is as it
// was, else reads it and keeps it. false: it did not answer (no compression asked for, or the probes failed), and the
// caller reads the list as before.
func (a *App) heldFirstPage(c *gin.Context, kind string, filter bson.M, limit int64) bool {
	gw, gzipped := c.Writer.(*gzipWriter)
	if !gzipped {
		return false
	}
	ctx, tid := c.Request.Context(), tenant(c)
	key := tid + "|" + kind + "|" + strconv.FormatInt(limit, 10)
	// The seat comes first: on a busy server a refused request should cost nothing, and the probes are reads too.
	if !a.takeSeat(c) {
		return true
	}
	// The seat covers the reading, not the sending: a reply to a phone far away takes round trips to arrive.
	leave := sync.OnceFunc(a.leaveSeat)
	defer leave()
	cursor := syncCursor(time.Now())
	stamp, newest, err := a.listStamp(ctx, tid, kind)
	if err != nil {
		return false
	}
	if gz := a.lists.get(key, stamp); gz != nil {
		leave()
		gw.sendCompressed(gz)
		return true
	}
	rows, next, err := a.pageAfter(ctx, kind, filter, "", limit)
	if err != nil {
		operationError(c, err)
		return true
	}
	a.withNames(ctx, rows)
	raw, err := json.Marshal(gin.H{"message": fmt.Sprintf("%d %s found", len(rows), kind), "data": rows, "next": next, "limit": limit, "cursor": cursor})
	if err != nil {
		return false
	}
	var buf bytes.Buffer
	z := gzipPool.Get().(*gzip.Writer)
	z.Reset(&buf)
	_, _ = z.Write(raw)
	_ = z.Close()
	gzipPool.Put(z)
	gz := buf.Bytes()
	stampAfter, _, errAfter := a.listStamp(ctx, tid, kind)
	if errAfter == nil && stampAfter == stamp && (newest.IsZero() || time.Since(newest) > syncOverlap) {
		a.lists.put(key, stamp, gz)
	}
	leave()
	gw.sendCompressed(gz)
	return true
}

// sendCompressed sends a reply compressed already, past the gzip this writer would add.
func (w *gzipWriter) sendCompressed(gz []byte) {
	w.Header().Set("Content-Type", "application/json; charset=utf-8")
	w.Header().Set("Content-Length", strconv.Itoa(len(gz)))
	w.ResponseWriter.WriteHeader(200)
	_, _ = w.ResponseWriter.Write(gz)
}
