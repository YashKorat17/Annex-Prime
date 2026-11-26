package app

import (
	"context"
	"sync"
	"time"

	"github.com/gin-gonic/gin"
)

// GET /api/status, open to anyone: {"app":"AnnexOne","status":"ok"} (200) while MongoDB and Redis answer, or
// {"app":"AnnexOne","status":"down"} (503) when either does not. AnnexOne Desktop reads app to know the address is an
// AnnexOne server (it refused one without it: "No AnnexOne server answers"), and scripts/Production.ps1 reads status.
// There is no HTML page and no other detail: what runs where, and how busy it is, is nobody's business outside.
//
// The answer is worked out at most once every 3 seconds and shared, and it never touches the rate limit on the way in,
// so it still answers when Redis is the thing that is down.

// statusFresh is how long one answer is shared.
const statusFresh = 3 * time.Second

// statusCache is the last answer and when it was made.
type statusCache struct {
	mu sync.Mutex
	at time.Time
	ok bool
}

// status: GET /api/status.
func (a *App) status(c *gin.Context) {
	if a.statusOK(c.Request.Context()) {
		c.JSON(200, gin.H{"app": "AnnexOne", "status": "ok"})
		return
	}
	c.JSON(503, gin.H{"app": "AnnexOne", "status": "down"})
}

// statusOK is the shared answer, checked afresh when it is older than statusFresh.
func (a *App) statusOK(ctx context.Context) bool {
	a.statusLast.mu.Lock()
	defer a.statusLast.mu.Unlock()
	if time.Since(a.statusLast.at) < statusFresh {
		return a.statusLast.ok
	}
	// A request that gave up still leaves a whole answer for the next one.
	ctx, cancel := context.WithTimeout(context.WithoutCancel(ctx), 2*time.Second)
	defer cancel()
	var mongoErr, redisErr error
	var wg sync.WaitGroup
	wg.Go(func() { mongoErr = a.mongo.Ping(ctx, nil) })
	wg.Go(func() { redisErr = a.redis.Ping(ctx).Err() })
	wg.Wait()
	a.statusLast.at, a.statusLast.ok = time.Now(), mongoErr == nil && redisErr == nil
	return a.statusLast.ok
}
