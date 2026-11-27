package app

import (
	"context"
	"encoding/json"
	"fmt"
	"log"
	"net/http"
	"slices"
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

// shopKey is where a company's shopping links hear that what they show may have changed: stock, an order
// placed or answered, a link edited. Visitors get only {"area":"shop"} and read the page again.
func (a *App) shopKey(tid string) string { return "annexprime:" + a.cfg.Database + ":shop:" + tid }

// liveHub shares one Redis subscription among every live, shop and scan stream this API serves: a channel is
// subscribed while at least one page listens on it, and each message goes to that channel's pages. Before it,
// each open tab held a Redis connection (and its reader) of its own, so connections grew with the tabs.
// go-redis reconnects the subscription by itself and subscribes its channels again after Redis comes back.
type liveHub struct {
	mu    sync.Mutex
	sub   *redis.PubSub
	pages map[string]map[chan string]struct{} // Redis channel → the pages listening on it
}

// pageBuffer is how many messages a page may fall behind before it misses one: a page that is that far behind
// (a stalled phone) reloads at the next one anyway.
const pageBuffer = 64

func newLiveHub(r *redis.Client) *liveHub {
	h := &liveHub{sub: r.Subscribe(context.Background()), pages: map[string]map[chan string]struct{}{}}
	go safely("live updates", h.run)
	return h
}

// run hands each message to the pages of its channel, never waiting for a slow one.
func (h *liveHub) run() {
	for m := range h.sub.Channel() {
		h.mu.Lock()
		for page := range h.pages[m.Channel] {
			select {
			case page <- m.Payload:
			default:
			}
		}
		h.mu.Unlock()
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

// shopChanged tells every open shop page of a company to read its products again.
func (a *App) shopChanged(tid string) {
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	if err := a.redis.Publish(ctx, a.shopKey(tid), `{"area":"shop"}`).Err(); err != nil {
		log.Printf("shop update for %s failed: %v", tid, err)
	}
}

// shopLive streams a shopping link's changes to a visitor's page, so an order placed anywhere shows at once
// as less stock on every open page. Counted per address, as visitors have no account.
func (a *App) shopLive(c *gin.Context) {
	link := c.MustGet("link").(Link)
	if link.Type != "shop" {
		fail(c, 404, "This link has no shop")
		return
	}
	a.stream(c, "ip:"+c.ClientIP(), a.shopKey(link.TenantID), "Live stock is unavailable", nil)
}

// changed tells a company's open pages that a list changed. tab is the page that made the change; it
// shows the change already. A missed announcement costs a stale list until the next reload, so it is only logged.
func (a *App) changed(tid, area, tab string) {
	if tid == "" {
		return
	}
	if area == "all" {
		a.lists.clear() // a restore: records may come back as they were, with older stamps
	}
	if !intelQuiet[area] {
		a.intelTouched(tid) // the analytics engine's reports are of the old books now (intel.go)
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
	case c.FullPath() == "/api/posts/:id/seen" || c.FullPath() == "/api/posts/:id/watch" || strings.HasPrefix(c.FullPath(), "/api/posts/uploads"):
		return // a view changes nothing the viewer's company lists, nor does a part of an upload
	case area == "chat":
		return // messages reach both businesses' pages through their events (chat.go)
	}
	// Stock, web orders and links are what a shop shows.
	if area == "all" || area == "links" || area == "web-orders" || (area == "records" && slices.Contains([]string{"products", "invoices", "retail", "racks"}, c.Param("kind"))) {
		a.shopChanged(tenant(c))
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
