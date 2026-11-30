package app

import (
	"context"
	"encoding/json"
	"log"
	"net/url"
	"time"

	"github.com/gin-gonic/gin"
)

// The analytics engine (intelmodels.go), AI insights (ai.go), and Predictions (forecast.go) run at most twice
// a day (morning and afternoon/evening half-day windows in IST) rather than on every save or page open, and are
// cached in Redis under annexprime:<database>:intel:<kind>:<tid>:<metal>:<code>.
//
// intelCode changes whenever the models or report shapes change.
const intelCode = "4"

// IntelReport is GET /ai/models.
type IntelReport struct {
	Metal      Metal        `json:"metal"`
	Today      string       `json:"today"`
	Version    string       `json:"version"`
	ComputedAt time.Time    `json:"computedAt"`
	Ms         int64        `json:"ms"`
	Cached     bool         `json:"cached"`
	Profile    IntelProfile `json:"profile"`
	Counts     struct {
		Active  int `json:"active"`
		Waiting int `json:"waiting"`
		Never   int `json:"never"`
		Failed  int `json:"failed"`
	} `json:"counts"`
	Models []IntelModel `json:"models"`
}

// IntelProfile is what the books hold, the numbers the gates read.
type IntelProfile struct {
	HistoryDays    int     `json:"historyDays"`
	SaleDays       int     `json:"saleDays"`
	Bills          int     `json:"bills"`
	Weeks          int     `json:"weeks"`
	Products       int     `json:"products"`
	ProductsSold   int     `json:"productsSold"`
	Customers      int     `json:"customers"`
	RateReadings   int     `json:"rateReadings"`
	RateSpanDays   int     `json:"rateSpanDays"`
	PaidBills      int     `json:"paidBills"`
	OpenBills      int     `json:"openBills"`
	Unlinked       int     `json:"unlinkedPayments"`
	StockGrams     float64 `json:"stockGrams"`
	StockFineGrams float64 `json:"stockFineGrams"`
	FirstDay       string  `json:"firstDay,omitempty"`
}

func (a *App) intelKey(parts ...string) string {
	k := "annexprime:" + a.cfg.Database + ":intel"
	for _, p := range parts {
		k += ":" + p
	}
	return k
}

// intelQuiet are the live areas that change nothing the models read.
var intelQuiet = map[string]bool{"intel": true, "devices": true, "printing": true, "planner": true, "reminders": true, "notices": true, "problems": true, "root": true, "team": true, "access": true, "backups": true, "signed-out": true, "posts": true, "follows": true, "chat": true}

// intelSlots limits how many reports are worked out at once, so a burst cannot take every core.
var intelSlots = make(chan struct{}, 2)

// aiSlot returns today's IST date and half-day slot ("YYYY-MM-DD:0" for 00:00–11:59 IST,
// "YYYY-MM-DD:1" for 12:00–23:59 IST) so AI insights, predictions, and forecasts run twice per day.
func aiSlot() (today, slot string) {
	now := time.Now().In(istZone)
	today = now.Format("2006-01-02")
	half := "0"
	if now.Hour() >= 12 {
		half = "1"
	}
	return today, today + ":" + half
}

func metalUnit(s Settings, m Metal) string {
	for _, x := range s.Metals {
		if x.Name == string(m) {
			return x.Unit
		}
	}
	return "g"
}

// liveCached returns the report for the current half-day slot (2 runs/day): from Redis when already computed for
// this slot and day, else worked out by one request at a time (others wait for it) and cached for the rest of
// the half-day window. fresh recomputes explicitly when requested.
func liveCached[T any](a *App, ctx context.Context, kind, tid string, metal Metal, fresh bool, compute func(slot, today string) (T, error)) (T, bool, error) {
	var zero T
	today, slot := aiSlot()
	key := a.intelKey(kind, tid, url.PathEscape(string(metal)), intelCode)
	lock := key + ":lock:" + slot
	type envelope struct {
		Slot  string          `json:"s"`
		Today string          `json:"d"`
		Data  json.RawMessage `json:"data"`
	}
	read := func() (T, bool) {
		raw, err := a.redis.Get(ctx, key).Bytes()
		if err != nil {
			return zero, false
		}
		var e envelope
		var v T
		if json.Unmarshal(raw, &e) != nil || e.Slot != slot || e.Today != today || json.Unmarshal(e.Data, &v) != nil {
			return zero, false
		}
		return v, true
	}
	if !fresh {
		if v, ok := read(); ok {
			return v, true, nil
		}
	}
	got, err := a.redis.SetNX(ctx, lock, "1", 90*time.Second).Result()
	if err != nil {
		return zero, false, err
	}
	if !got {
		// Another request is working it out: wait for its result rather than do the same work twice.
		for range 200 {
			select {
			case <-ctx.Done():
				return zero, false, ctx.Err()
			case <-time.After(300 * time.Millisecond):
			}
			if v, ok := read(); ok {
				return v, true, nil
			}
			if n, _ := a.redis.Exists(ctx, lock).Result(); n == 0 {
				break
			}
		}
	} else {
		defer a.redis.Del(context.WithoutCancel(ctx), lock)
	}
	select {
	case intelSlots <- struct{}{}:
	case <-ctx.Done():
		return zero, false, ctx.Err()
	}
	defer func() { <-intelSlots }()
	v, err := compute(slot, today)
	if err != nil {
		return zero, false, err
	}
	data, err := json.Marshal(v)
	if err != nil {
		return zero, false, err
	}
	if raw, err := json.Marshal(envelope{Slot: slot, Today: today, Data: data}); err == nil {
		if err := a.redis.Set(context.WithoutCancel(ctx), key, raw, 24*time.Hour).Err(); err != nil {
			log.Printf("%s for %s not cached: %v", kind, tid, err)
		}
	}
	return v, false, nil
}

// intelFor is the engine's report (GET /ai/models) through liveCached; load reads the books.
func (a *App) intelFor(ctx context.Context, tid string, metal Metal, fresh bool, load func(context.Context) (*intelData, error)) (IntelReport, error) {
	rep, cached, err := liveCached(a, ctx, "rep", tid, metal, fresh, func(ver, today string) (IntelReport, error) {
		start := time.Now()
		d, err := load(ctx)
		if err != nil {
			return IntelReport{}, err
		}
		rep := IntelReport{Metal: metal, Today: today, Version: ver, ComputedAt: time.Now().UTC(), Profile: d.profile()}
		rep.Models = runIntel(d)
		for _, m := range rep.Models {
			switch m.Status {
			case "active":
				rep.Counts.Active++
			case "waiting":
				rep.Counts.Waiting++
			case "never":
				rep.Counts.Never++
			default:
				rep.Counts.Failed++
			}
		}
		rep.Ms = time.Since(start).Milliseconds()
		return rep, nil
	})
	rep.Cached = cached
	return rep, err
}

func (d *intelData) profile() IntelProfile {
	p := IntelProfile{HistoryDays: len(d.amount), SaleDays: d.saleDays, Bills: int(d.billCount()), Weeks: d.weeks, Products: len(d.b.products), ProductsSold: len(d.productWeeks), Customers: len(d.parties),
		RateReadings: len(d.rates), RateSpanDays: int(d.rateSpan()), PaidBills: d.paidObs, Unlinked: len(d.receipts), StockFineGrams: quantRound(d.stockFine)}
	for _, o := range d.payObs {
		if o.Open {
			p.OpenBills++
		}
	}
	for _, g := range d.stockTouch {
		p.StockGrams += g
	}
	p.StockGrams = quantRound(p.StockGrams)
	if len(d.amount) > 0 {
		p.FirstDay = dayString(d.from)
	}
	return p
}

func quantRound(v float64) float64 { return float64(int64(v*1000+0.5)) / 1000 }

// GET /ai/models?metal=&fresh=1 : every model of the analytics engine, with what it found or what it still needs.
func (a *App) aiModels(c *gin.Context) {
	if !aiFullOnly(c) || !requireRead(c, "invoices") || !requireRead(c, "products") {
		return
	}
	metal, imitation, err := a.aiMetal(c)
	if err != nil {
		operationError(c, err)
		return
	}
	s, err := a.settingsFor(c.Request.Context(), tenant(c))
	if err != nil {
		dbError(c, err)
		return
	}
	ctx, cancel := context.WithTimeout(c.Request.Context(), 2*time.Minute)
	defer cancel()
	tid, unit := tenant(c), metalUnit(s, metal)
	load := func(ctx context.Context) (*intelData, error) { return a.intelLoad(ctx, tid, metal, imitation, unit) }
	rep, err := a.intelFor(ctx, tid, metal, c.Query("fresh") == "1", load)
	if err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, "Analytics models", rep)
}
