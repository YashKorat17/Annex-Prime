package app

import (
	"encoding/json"
	"fmt"
	"net/http"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
)

// Scanning with a second device: a page (an invoice being made, a rack) shows a pairing QR code that
// holds a random channel. A phone signed in to the same company scans it, then sends each product
// (or rack line) it scans to that channel; Redis publishes it and the page receives it as a
// server-sent event. Channels live only while a page listens; nothing is stored.

// Scan is one scanned product, or a rack alone (rackId without productId: store the next lines there).
// A device ID alone is a phone saying it is still paired, so the page can count its devices; Bye says it left.
type Scan struct {
	ProductID string `json:"productId"`
	RackID    string `json:"rackId"`
	TouchBps  int64  `json:"touchBps"`
	By        string `json:"by"`
	Device    string `json:"device"`
	Bye       bool   `json:"bye"`
}

func scanKey(c *gin.Context) (string, bool) {
	if _, err := uuid.Parse(c.Param("channel")); err != nil {
		fail(c, 400, "This pairing code is not valid. Scan the code on the page again.")
		return "", false
	}
	return "annexprime:scan:" + tenant(c) + ":" + c.Param("channel"), true
}

// scanEvents streams the scans sent to a channel until the page closes.
func (a *App) scanEvents(c *gin.Context) {
	key, valid := scanKey(c)
	if !valid {
		return
	}
	sub := a.redis.Subscribe(c.Request.Context(), key)
	defer sub.Close()
	if _, err := sub.Receive(c.Request.Context()); err != nil {
		fail(c, 503, "Scanning is unavailable; check that Redis is running")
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
		select {
		case <-c.Request.Context().Done():
			return
		case m, open := <-messages:
			if !open {
				return
			}
			_, _ = fmt.Fprintf(c.Writer, "data: %s\n\n", m.Payload)
		case <-ping.C:
			_, _ = c.Writer.WriteString(": ping\n\n")
		}
		c.Writer.Flush()
	}
}

// sendScan passes one scan to the page listening on the channel.
func (a *App) sendScan(c *gin.Context) {
	key, valid := scanKey(c)
	if !valid {
		return
	}
	var in Scan
	if c.ShouldBindJSON(&in) != nil || (in.ProductID == "" && in.RackID == "" && in.Device == "") || len(in.ProductID) > 64 || len(in.RackID) > 64 || len(in.Device) > 64 || in.TouchBps < 0 || in.TouchBps > 10000 {
		fail(c, 400, "Scan a product or a rack")
		return
	}
	in.By = actor(c).Name
	payload, _ := json.Marshal(in)
	n, err := a.redis.Publish(c.Request.Context(), key, payload).Result()
	if err != nil {
		fail(c, 503, "Scanning is unavailable; check that Redis is running")
		return
	}
	if n == 0 {
		fail(c, 404, "The paired page is closed. Scan the pairing code on the page again.")
		return
	}
	ok(c, 200, "Sent", nil)
}
