package app

import (
	"runtime"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
)

// Admission. A server asked for more than it can do makes every request slower, until they all outlast their time and
// fail together: 10,000 people opening the app within five minutes (each a few thousand records to read, decode and
// send) left every reply a minute late and most of them failed, the quick ones too. The heavy reads (a whole list
// read from the database, AI insights, search) take a seat first; one that finds none within heavyWait answers 503
// with Retry-After at once, and the app asks again a moment later (api.ts). Light requests (a delta, the signed-in
// person, notices…) never wait for a seat, so they stay quick while the heavy ones queue, and the heavy ones run at
// the rate the processors and disk allow instead of all at once.
// Sixteen a processor: a heavy read of a list not in memory mostly waits on the disk, and with fewer the disk and
// processors sat idle while requests queued (measured on the 40,000-company test database: 8 seats served 50 lists a
// second, unlimited 360 before every request slowed down).
var heavySeats = max(192, 32*runtime.GOMAXPROCS(0))

const heavyWait = 10 * time.Second

// takeSeat waits for a seat for a heavy read; false: it answered 503 (or the request ended) and the caller stops.
// The caller gives the seat back with leaveSeat.
func (a *App) takeSeat(c *gin.Context) bool {
	select {
	case a.seats <- struct{}{}:
		return true
	default:
	}
	t := time.NewTimer(heavyWait)
	defer t.Stop()
	select {
	case a.seats <- struct{}{}:
		return true
	case <-t.C:
	case <-c.Request.Context().Done():
	}
	c.Header("Retry-After", "2")
	fail(c, 503, "The server is busy; trying again in a moment")
	return false
}

func (a *App) leaveSeat() { <-a.seats }

// searchSeated is seated for search, with seats of its own: one search reads every module at once (a dozen reads in
// parallel, each over the company's records), so a few of them keep the disk as busy as many list loads; they wait for
// each other instead of for everyone.
func (a *App) searchSeated(c *gin.Context) {
	select {
	case a.searches <- struct{}{}:
	default:
		t := time.NewTimer(heavyWait)
		defer t.Stop()
		select {
		case a.searches <- struct{}{}:
		case <-t.C:
			c.Header("Retry-After", "2")
			fail(c, 503, "The server is busy; trying again in a moment")
			return
		case <-c.Request.Context().Done():
			return
		}
	}
	defer func() { <-a.searches }()
	c.Next()
}

// searchSeats is how many searches run at once.
var searchSeats = max(32, 4*runtime.GOMAXPROCS(0))

// seated is takeSeat for a whole route.
func (a *App) seated(c *gin.Context) {
	if !a.takeSeat(c) {
		return
	}
	defer a.leaveSeat()
	c.Next()
}

// Light reads take a lane, lanes of them at once; the rest wait their turn, in order, up to laneWait (then 503 with
// Retry-After). Ten thousand reads arriving in the same second (every open tab after a restart) otherwise all start
// together: each holds memory and a place in the Redis and MongoDB queues, the server does less work a second, and they
// outlast their time together. Queued, each runs at full speed and the last is answered in seconds. Heavy reads have
// their seats instead; streams, media, uploads and every change pass straight through.
var lanes = max(4096, 512*runtime.GOMAXPROCS(0))

const laneWait = 8 * time.Second

// Write admission: mutating requests queue here so burst load uses available DB/CPU concurrency without flooding Scylla.
var writeLanes = max(192, 32*runtime.GOMAXPROCS(0))

const writeWait = 10 * time.Second

func (a *App) admit(c *gin.Context) {
	p := c.Request.URL.Path
	if !strings.HasPrefix(p, "/api/") || p == "/api/status" || streaming(p) || heavyRead(c) ||
		strings.Contains(p, "/media") || strings.Contains(p, "/images/") || strings.HasPrefix(p, "/api/images") || strings.HasPrefix(p, "/api/backups") ||
		strings.Contains(p, "/downloads") || strings.HasSuffix(p, "/file") || strings.HasPrefix(p, "/api/public/") {
		c.Next()
		return
	}
	q, wait := a.lanes, laneWait
	if c.Request.Method != "GET" {
		q, wait = a.writeLanes, writeWait
	}
	select {
	case q <- struct{}{}:
	default:
		t := time.NewTimer(wait)
		select {
		case q <- struct{}{}:
			t.Stop()
		case <-t.C:
			c.Header("Retry-After", "2")
			fail(c, 503, "The server is busy; trying again in a moment")
			return
		case <-c.Request.Context().Done():
			t.Stop()
			return
		}
	}
	defer func() { <-q }()
	c.Next()
}

// heavyRead: the reads that take a seat (whole lists, AI insights, search), so they wait there and not in a lane.
func heavyRead(c *gin.Context) bool {
	p := c.Request.URL.Path
	if strings.HasPrefix(p, "/api/ai") || p == "/api/search" {
		return true
	}
	if !strings.HasPrefix(p, "/api/records/") || strings.Count(p, "/") != 3 {
		return false
	}
	q := c.Request.URL.Query()
	return !q.Has("since") && (q.Has("after") || q.Has("page") || q.Has("q"))
}
