package app

import (
	"cmp"
	"context"
	"errors"
	"fmt"
	"math"
	"strings"
	"time"

	"annexprime/backend/internal/docdb/options"
	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
)

// Shared date/unit/phone helpers used across the Go backend (MCX store, AES, works, usage).
// All AI, statistics, demand, customer insights, forecasting, and reorder planning live in Rust (stats/).

var istZone = time.FixedZone("IST", 19800)

func dayNumber(d string) (int, bool) {
	t, err := time.Parse("2006-01-02", d)
	if err != nil {
		return 0, false
	}
	return int(t.Unix() / 86400), true
}

func dayTime(n int) time.Time { return time.Unix(int64(n)*86400, 0).UTC() }
func dayString(n int) string  { return dayTime(n).Format("2006-01-02") }
func weekdayOfDay(n int) int  { return ((n+3)%7 + 7) % 7 } // Monday 0
func todayNumber() int        { n, _ := dayNumber(time.Now().In(istZone).Format("2006-01-02")); return n }
func lineNet(l Line) int64    { return cmp.Or(l.NetWeightMg, l.WeightMg) }

func digitsOf(s string) string {
	return strings.Map(func(r rune) rune {
		if r >= '0' && r <= '9' {
			return r
		}
		return -1
	}, s)
}

func phoneKey(s string) string {
	d := digitsOf(s)
	if len(d) > 10 {
		d = d[len(d)-10:]
	}
	return d
}

// POST /api/ai/reorder creates purchase orders, one per supplier.
type reorderSend struct {
	Metal  Metal `json:"metal"`
	Orders []struct {
		VendorID string `json:"vendorId"`
		DueDate  string `json:"dueDate"`
		Notes    string `json:"notes"`
		Remind   bool   `json:"remind"`
		Lines    []struct {
			ProductID  string   `json:"productId"`
			TouchBps   int64    `json:"touchBps"`
			TouchToBps int64    `json:"touchToBps"`
			WeightMg   int64    `json:"weightMg"`
			Pieces     int64    `json:"pieces"`
			Label      string   `json:"label"`
			Note       string   `json:"note"`
			LowFor     []string `json:"lowFor"`
		} `json:"lines"`
	} `json:"orders"`
}

type reorderSent struct {
	ID      string `json:"id"`
	Code    string `json:"code"`
	Vendor  string `json:"vendor"`
	OnAES   bool   `json:"onAes"`
	AESName string `json:"aesName"`
	Lines   int    `json:"lines"`
}

func (a *App) aiSendReorder(c *gin.Context) {
	if !requireWrite(c, "orders") {
		return
	}
	var in reorderSend
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid reorder", err)
		return
	}
	if len(in.Orders) == 0 || len(in.Orders) > 20 {
		fail(c, 400, "Send between 1 and 20 purchase orders at once")
		return
	}
	ctx, tid := c.Request.Context(), tenant(c)
	s, err := a.settingsFor(ctx, tid)
	if err != nil {
		dbError(c, err)
		return
	}
	if !knownMetal(s, in.Metal) {
		fail(c, 400, "Choose a metal from Settings → Metal and weights")
		return
	}
	var every []string
	for _, o := range in.Orders {
		if o.VendorID == "" || len(o.Lines) == 0 || len(o.Lines) > 100 {
			fail(c, 400, "Each purchase order needs a supplier and between 1 and 100 lines")
			return
		}
		if _, e := time.Parse("2006-01-02", o.DueDate); o.DueDate != "" && e != nil {
			fail(c, 400, "Enter the due date as a date")
			return
		}
		for _, l := range o.Lines {
			if l.WeightMg < 0 || l.WeightMg > maxWeight || l.Pieces < 0 || l.Pieces > 1000000 || l.WeightMg+l.Pieces == 0 {
				fail(c, 400, "Each line needs a weight")
				return
			}
			every = append(every, l.ProductID)
		}
	}
	products, err := a.recordsByID(ctx, tid, "products", every)
	if err != nil {
		dbError(c, err)
		return
	}
	for _, id := range every {
		if p, known := products[id]; !known || p.Metal != in.Metal {
			fail(c, 400, "A selected product is unavailable")
			return
		}
	}
	today := time.Now().In(istZone).Format("2006-01-02")
	var sent []reorderSent
	var saved []Record
	for _, o := range in.Orders {
		ids := make([]string, 0, len(o.Lines))
		for _, l := range o.Lines {
			ids = append(ids, l.ProductID)
		}
		past, e := a.findRecords(ctx, "invoices", bson.M{"tid": tid, "cus_id": o.VendorID, "type": "purchase", "status": bson.M{"$ne": "draft"}, "is_delete": bson.M{"$ne": true}, "lines.pro_id": bson.M{"$in": ids}},
			options.Find().SetSort(bson.D{{Key: "date", Value: -1}}).SetLimit(50).SetProjection(bson.M{"lines": 1, "date": 1}))
		if e != nil {
			dbError(c, e)
			return
		}
		lastLine := map[string]Line{}
		for _, r := range past {
			for _, l := range r.Lines {
				if _, seen := lastLine[l.ProductID]; !seen {
					lastLine[l.ProductID] = l
				}
			}
		}
		r := Record{ID: uuid.NewString(), TenantID: tid, Kind: "orders", Type: "purchase", Metal: in.Metal, CustomerID: o.VendorID, Status: "open", Date: today, DueDate: o.DueDate, Remind: o.Remind && o.DueDate != "", Notes: cmp.Or(strings.TrimSpace(o.Notes), "Reorder planned by AnnexOne AI")}
		r.Code = kinds["orders"] + "-" + strings.ToUpper(r.ID[:8])
		for _, l := range o.Lines {
			p := products[l.ProductID]
			line := Line{ProductID: l.ProductID, TouchBps: l.TouchBps, WeightMg: l.WeightMg, Pieces: l.Pieces, RateType: "weight", WastageBps: p.PurchaseWastageBps, Label: l.Label, Note: l.Note, TouchToBps: l.TouchToBps, LowFor: l.LowFor}
			if last, seen := lastLine[l.ProductID]; seen && last.RateType != "qty" && last.RateType != "retail" {
				line.WastageBps, line.RatePaise, line.RateType = last.WastageBps, last.RatePaise, cmp.Or(last.RateType, "weight")
				if line.RateType == "piece" && line.Pieces == 0 {
					line.Pieces = max(1, int64(math.Round(float64(last.Pieces)*float64(l.WeightMg)/math.Max(1, float64(lineNet(last))))))
				}
			}
			r.Lines = append(r.Lines, line)
		}
		r.CreatedAt = time.Now().UTC()
		r.UpdatedAt = r.CreatedAt
		err = a.tx(ctx, func(ctx context.Context) error {
			if e := a.checkMetal(ctx, tid, &r); e != nil {
				return e
			}
			vendor, e := a.getRecord(ctx, tid, "customers", r.CustomerID)
			if e != nil {
				return businessError("Select a supplier from this company")
			}
			if e = a.sameBook(ctx, tid, vendor, r.Metal); e != nil {
				return e
			}
			r.CustomerName = vendor.Name
			if e = a.priceLines(ctx, tid, &r); e != nil {
				return e
			}
			if e = validateRecord(r); e != nil {
				return e
			}
			if e = a.shareOrder(ctx, tid, &r); e != nil {
				return e
			}
			if e = a.saveRecord(ctx, r); e != nil {
				return e
			}
			return a.auditChange(ctx, c, "created orders", "orders", r.ID, r.Code+" · AI reorder", nil, r)
		})
		if err != nil {
			var be businessError
			if errors.As(err, &be) && len(sent) > 0 {
				err = businessError(fmt.Sprintf("%d purchase order%s made, then: %s", len(sent), map[bool]string{true: "", false: "s"}[len(sent) == 1], be))
			}
			operationError(c, err)
			return
		}
		saved = append(saved, r)
		sent = append(sent, reorderSent{ID: r.ID, Code: r.Code, Vendor: r.CustomerName, OnAES: r.AESTo != "", AESName: r.AESName, Lines: len(r.Lines)})
	}
	a.indexRecords(saved...)
	for _, r := range saved {
		a.emitShared("", r)
	}
	viaAES := 0
	for _, s := range sent {
		if s.OnAES {
			viaAES++
		}
	}
	message := fmt.Sprintf("%d purchase order%s made", len(sent), map[bool]string{true: "", false: "s"}[len(sent) == 1])
	if viaAES > 0 {
		message += fmt.Sprintf("; %d sent on AES to suppliers on AnnexOne", viaAES)
	}
	ok(c, 201, message, sent)
}
