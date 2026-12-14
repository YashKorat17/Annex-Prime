package app

import (
	"encoding/json"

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
	// What a product's label holds (scan.ts labelCode): the weighed piece's gross, bag, and net weight, a box's pieces, the label's ID.
	GrossMg  int64  `json:"grossMg,omitempty"`
	BagMg    int64  `json:"bagMg,omitempty"`
	WeightMg int64  `json:"weightMg,omitempty"`
	Pieces   int64  `json:"pieces,omitempty"`
	Tag      string `json:"tag,omitempty"`
	RangeID  string `json:"rangeId,omitempty"`
	By       string `json:"by"`
	Device   string `json:"device"`
	Bye      bool   `json:"bye"`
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
	a.stream(c, actor(c).ID, key, "Scanning is unavailable; check that Redis is running", nil)
}

// sendScan passes one scan to the page listening on the channel.
func (a *App) sendScan(c *gin.Context) {
	key, valid := scanKey(c)
	if !valid {
		return
	}
	var in Scan
	if c.ShouldBindJSON(&in) != nil || (in.ProductID == "" && in.RackID == "" && in.Device == "") || len(in.ProductID) > 64 || len(in.RackID) > 64 || len(in.Device) > 64 || len(in.RangeID) > 64 || in.TouchBps < 0 || in.TouchBps > 10000 || in.GrossMg < 0 || in.GrossMg > maxWeight || in.BagMg < 0 || in.BagMg > maxWeight || in.WeightMg < 0 || in.WeightMg > maxWeight || in.Pieces < 0 || in.Pieces > 1000000 || (in.Tag != "" && !labelTag.MatchString(in.Tag)) {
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
