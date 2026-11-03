package app

import (
	"context"
	"encoding/json"
	"fmt"
	"log"
	"net/http"
	"strings"
	"sync/atomic"
	"time"

	"github.com/gin-gonic/gin"
)

// Live updates: every change a company makes is announced on a Redis channel, and each signed-in page
// listens on /api/live and reloads the list that changed, so a bill issued on one device shows on the
// others at once. The announcement names only the list; pages read the rows through the usual API, under
// their own role.

func (a *App) liveKey(tid string) string { return "annexprime:" + a.cfg.Database + ":live:" + tid }

// changed tells a company's open pages that a list changed. tab is the page that made the change; it
// shows the change already. A missed announcement costs a stale list until the next reload, so it is only logged.
func (a *App) changed(tid, area, tab string) {
	if tid == "" {
		return
	}
	payload, _ := json.Marshal(map[string]string{"area": area, "tab": tab})
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	if err := a.redis.Publish(ctx, a.liveKey(tid), payload).Err(); err != nil {
		log.Printf("live update for %s failed: %v", tid, err)
	}
}

// announce follows every signed-in API call: a change that worked is announced by the first part of its
// path (records, files, links, care…). A restore replaces everything. Scans, sign-outs, photos (until a
// record uses them) and the account's own password change nothing anyone else lists.
func (a *App) announce(c *gin.Context) {
	c.Next()
	if c.Request.Method == "GET" || c.Writer.Status() >= 300 {
		return
	}
	area, _, _ := strings.Cut(strings.TrimPrefix(c.FullPath(), "/api/"), "/")
	switch {
	case c.FullPath() == "/api/backups/:id/restore":
		area = "all"
	case area == "scan" || area == "auth" || area == "images" || area == "account" || area == "":
		return
	}
	tab := c.GetHeader("X-Tab")
	if len(tab) > 32 {
		tab = "" // the app's own are 12 characters; anything longer is not one of its tabs
	}
	a.changed(tenant(c), area, tab)
}

// liveEvents streams the company's changes to one page until it closes or its session ends (signed out,
// signed out from another device, expired); then it says "signed-out" and the page goes to sign-in.
func (a *App) liveEvents(c *gin.Context) {
	mine := c.GetString("sessionKey")
	a.stream(c, a.liveKey(tenant(c)), "Live updates are unavailable", func(payload string) bool {
		if payload != "" && !strings.Contains(payload, `"area":"devices"`) {
			return false
		}
		n, err := a.redis.Exists(c.Request.Context(), mine).Result()
		if err != nil || n > 0 {
			return false
		}
		_, _ = c.Writer.WriteString("data: {\"area\":\"signed-out\"}\n\n")
		return true
	})
}

// maxStreams is how many live and scan streams one person may hold open on this server at once: a few
// per open tab is normal, and the cap keeps one account from tying up connections and Redis subscriptions.
const maxStreams = 30

// stream sends what is published on key to the page as server-sent events until the page closes. ended,
// when given, runs after each message and every 25 seconds (payload blank), and stops the stream on true.
func (a *App) stream(c *gin.Context, key, unavailable string, ended func(payload string) bool) {
	counter, _ := a.streams.LoadOrStore(actor(c).ID, new(atomic.Int32))
	open := counter.(*atomic.Int32)
	defer open.Add(-1)
	if open.Add(1) > maxStreams {
		fail(c, 429, "Too many open pages; close some tabs and try again")
		return
	}
	sub := a.redis.Subscribe(c.Request.Context(), key)
	defer sub.Close()
	if _, err := sub.Receive(c.Request.Context()); err != nil {
		fail(c, 503, unavailable)
		return
	}
	c.Header("Content-Type", "text/event-stream")
	c.Header("X-Accel-Buffering", "no")
	c.Status(http.StatusOK)
	_, _ = c.Writer.WriteString(": connected\n\n")
	c.Writer.Flush()
	// Comments keep proxies and the browser from closing an idle stream.
	ping := time.NewTicker(25 * time.Second)
	defer ping.Stop()
	messages := sub.Channel()
	for {
		payload := ""
		select {
		case <-c.Request.Context().Done():
			return
		case m, open := <-messages:
			if !open {
				return
			}
			payload = m.Payload
			_, _ = fmt.Fprintf(c.Writer, "data: %s\n\n", payload)
		case <-ping.C:
			_, _ = c.Writer.WriteString(": ping\n\n")
		}
		stop := ended != nil && ended(payload)
		c.Writer.Flush()
		if stop {
			return
		}
	}
}
