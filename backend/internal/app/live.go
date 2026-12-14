package app

import (
	"context"
	"encoding/json"
	"fmt"
	"log"
	"net/http"
	"strings"
	"sync"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/redis/go-redis/v9"
)

// Live updates: every change a company makes is announced on a Redis channel, and each signed-in page
// listens on /api/live and reloads the list that changed, so a bill issued on one device shows on the
// others at once. The announcement names only the list; pages read the rows through the usual API, under
// their own role.

func (a *App) liveKey(tid string) string { return "annexprime:" + a.cfg.Database + ":live:" + tid }

// liveHub shares one Redis subscription among every live, shop and scan stream this API serves: a channel is
// subscribed while at least one page listens on it, and each message goes to that channel's pages. Before it,
// each open tab held a Redis connection (and its reader) of its own, so connections grew with the tabs.
// go-redis reconnects the subscription by itself and subscribes its channels again after Redis comes back.
type liveHub struct {
	mu    sync.Mutex
	sub   *redis.PubSub
	pages map[string]map[chan string]struct{} // Redis channel → the pages listening on it
	onMsg func(channel string)
}

// pageBuffer is how many messages a page may fall behind before it misses one: a page that is that far behind
// (a stalled phone) reloads at the next one anyway.
const pageBuffer = 64

func newLiveHub(r *redis.Client) *liveHub {
	h := &liveHub{sub: r.Subscribe(context.Background()), pages: map[string]map[chan string]struct{}{}}
	go safely("live updates", h.run)
	return h
}

func (h *liveHub) setOnMsg(fn func(channel string)) {
	h.mu.Lock()
	h.onMsg = fn
	h.mu.Unlock()
}

// run hands each message to the pages of its channel, never waiting for a slow one.
func (h *liveHub) run() {
	for m := range h.sub.Channel() {
		h.mu.Lock()
		fn := h.onMsg
		for page := range h.pages[m.Channel] {
			select {
			case page <- m.Payload:
			default:
			}
		}
		h.mu.Unlock()
		if fn != nil {
			fn(m.Channel)
		}
	}
}

// join starts listening on a channel for one page; leave ends it, and the channel's subscription goes with
// its last page.
func (h *liveHub) join(ctx context.Context, key string) (<-chan string, func(), error) {
	page := make(chan string, pageBuffer)
	h.mu.Lock()
	defer h.mu.Unlock()
	if len(h.pages[key]) == 0 {
		if err := h.sub.Subscribe(ctx, key); err != nil {
			// go-redis keeps the channel to subscribe again after a reconnect; no page waits for it now.
			done, cancel := context.WithTimeout(context.Background(), 2*time.Second)
			defer cancel()
			_ = h.sub.Unsubscribe(done, key)
			return nil, nil, err
		}
		h.pages[key] = map[chan string]struct{}{}
	}
	h.pages[key][page] = struct{}{}
	return page, func() { h.leave(key, page) }, nil
}

func (h *liveHub) leave(key string, page chan string) {
	h.mu.Lock()
	defer h.mu.Unlock()
	delete(h.pages[key], page)
	if len(h.pages[key]) > 0 {
		return
	}
	delete(h.pages, key)
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	// A failure leaves nothing behind: go-redis forgets the channel first, and a reconnect does not bring it back.
	_ = h.sub.Unsubscribe(ctx, key)
}

func (h *liveHub) close() { _ = h.sub.Close() }

type liveMsg struct {
	tid, area, tab string
}

// changed invalidates local caches immediately and enqueues Redis list-version bump + pub/sub publish in background workers.
func (a *App) changed(tid, area, tab string) {
	if tid == "" {
		return
	}
	if area == "all" {
		a.lists.clear()
		a.hotCompanies.clear()
		a.hotCategories.clear()
	} else {
		a.lists.bump(tid)
		a.hotCompanies.forget(tid)
	}
	msg := liveMsg{tid: tid, area: area, tab: tab}
	select {
	case a.liveQ <- msg:
	default:
		a.spawn("live publish", func() { a.publishChanged(msg) })
	}
}

func (a *App) liveWorker() {
	for {
		select {
		case <-a.quit:
			return
		case msg := <-a.liveQ:
			a.publishChanged(msg)
		}
	}
}

func (a *App) publishChanged(msg liveMsg) {
	payload, _ := json.Marshal(map[string]string{"area": msg.area, "tab": msg.tab})
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	if !intelQuiet[msg.area] {
		pipe := a.redis.TxPipeline()
		pipe.Incr(ctx, a.listVerKey(msg.tid))
		pipe.Expire(ctx, a.listVerKey(msg.tid), 30*24*time.Hour)
		pipe.Publish(ctx, a.liveKey(msg.tid), payload)
		if _, err := pipe.Exec(ctx); err != nil {
			log.Printf("live update for %s failed: %v", msg.tid, err)
		}
		return
	}
	if err := a.redis.Publish(ctx, a.liveKey(msg.tid), payload).Err(); err != nil {
		log.Printf("live update for %s failed: %v", msg.tid, err)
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
	case c.FullPath() == "/api/posts/:id/seen" || c.FullPath() == "/api/posts/:id/watch" || strings.HasPrefix(c.FullPath(), "/api/posts/uploads") || strings.HasPrefix(c.FullPath(), "/api/storage/uploads"):
		return // a view changes nothing the viewer's company lists, nor does a part of an upload
	case area == "chat":
		return // messages reach both businesses' pages through their events (chat.go)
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
	mine, tid, uid := c.GetString("sessionKey"), tenant(c), actor(c).ID
	a.stream(c, uid, a.liveKey(tid), "Live updates are unavailable", func(payload string) bool {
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

// maxStreams is how many live and scan streams one person (or one address, for shop visitors) may hold open
// on this server at once: a few per open tab is normal, and the cap keeps one account from tying up
// connections. ponytail: a mobile network shares one address among many visitors; raise it for shops if their
// pages report live stock unavailable.
const maxStreams = 30

// openStream counts one more stream for who, unless they hold maxStreams already; closeStream counts it off.
// Someone with none open leaves the count, so it holds only who is streaming now.
func (a *App) openStream(who string) bool {
	a.streamMu.Lock()
	defer a.streamMu.Unlock()
	if a.streamN[who] >= maxStreams {
		return false
	}
	a.streamN[who]++
	return true
}

func (a *App) closeStream(who string) {
	a.streamMu.Lock()
	defer a.streamMu.Unlock()
	if a.streamN[who] <= 1 {
		delete(a.streamN, who)
	} else {
		a.streamN[who]--
	}
}

// stream sends what is published on key to the page as server-sent events until the page closes. ended,
// when given, runs after each message and every 25 seconds (payload blank), and stops the stream on true.
func (a *App) stream(c *gin.Context, who, key, unavailable string, ended func(payload string) bool) {
	if !a.openStream(who) {
		fail(c, 429, "Too many open pages; close some tabs and try again")
		return
	}
	defer a.closeStream(who)
	messages, leave, err := a.live.join(c.Request.Context(), key)
	if err != nil {
		fail(c, 503, unavailable)
		return
	}
	defer leave()
	c.Header("Content-Type", "text/event-stream")
	c.Header("X-Accel-Buffering", "no")
	c.Status(http.StatusOK)
	_, _ = c.Writer.WriteString(": connected\n\n")
	c.Writer.Flush()
	// Comments keep proxies and the browser from closing an idle stream.
	ping := time.NewTicker(25 * time.Second)
	defer ping.Stop()
	for {
		payload := ""
		select {
		case <-c.Request.Context().Done():
			return
		case payload = <-messages:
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
