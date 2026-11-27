package app

import (
	"context"
	"encoding/json"
	"errors"
	"log"
	"net/url"
	"strconv"
	"sync"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/redis/go-redis/v9"
)

// The analytics engine (intelmodels.go) runs live: a report is worked out when it is first asked for and kept in
// Redis, keyed by the company's data version. Every change that reaches the company's live channel (changed, in
// live.go) sets a new version, so the next request sees a fresh report; a quiet moment after the change the
// report is also worked out in the background for each metal someone looked at lately, and the page is told
// (area "intel") so it reloads from the cache. The gates are checked on every computation, so a model switches
// on by itself the first time the books reach what it needs.
//
// Redis keys, all under annexprime:<database>:intel:
//   ver:<tid>                    the data version (a timestamp; 30 days)
//   rep:<tid>:<metal>:<code>     the engine's latest report (48 hours), overwritten in place so a busy day leaves one,
//                                not one a save; it counts only while its version and day are the current ones.
//                                <code> is intelCode, so new models ignore old reports
//   ins:<tid>:<metal>:<code>     the same for the AI page's own tabs (GET /ai, ai.go), which the engine feeds
//   <kind>:…:lock:<ver>          held while one request works that version out (90 seconds)
//   metals:<kind>:<tid>          the metals looked at lately on each, for the background work (7 days)

// intelCode changes whenever the models or the report's shape change.
const intelCode = "3"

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

// intelTouched marks a company's books changed: a new data version, then the background work once it is quiet.
func (a *App) intelTouched(tid string) {
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	ver := strconv.FormatInt(time.Now().UnixNano(), 36)
	if err := a.redis.Set(ctx, a.intelKey("ver", tid), ver, 30*24*time.Hour).Err(); err != nil {
		log.Printf("intel version for %s: %v", tid, err)
		return
	}
	a.intelWarmLater(tid)
}

var (
	intelWarmMu sync.Mutex
	intelWarm   = map[string]*time.Timer{}
	// intelSlots limits how many reports are worked out at once, so a burst cannot take every core.
	intelSlots = make(chan struct{}, 2)
	// warmSlot is the background warm-ups' own: one at a time, and one that finds it taken is skipped (the page works the
	// report out when it opens). They used to share intelSlots and to run for every company that had opened AI insights
	// in the last 7 days, after each burst of saves: with many companies at work, both slots stayed busy recomputing
	// forecasts nobody was looking at, and a person opening the page waited behind them.
	warmSlot = make(chan struct{}, 1)
)

// warming marks a context as a background warm-up's (intelWarmLater).
type warming struct{}

// intelWatchFor is how long after a person last opened AI insights the reports are worked out ahead for them.
const intelWatchFor = time.Hour

// errWarmBusy: a background warm-up found its slot taken and gave way.
var errWarmBusy = errors.New("intel warm-up skipped: another is running")

// intelWarmLater waits for 20 quiet seconds after the last change (a bill saved in several steps is one change),
// then works out the report for each metal looked at lately and tells the open pages.
func (a *App) intelWarmLater(tid string) {
	intelWarmMu.Lock()
	defer intelWarmMu.Unlock()
	if t, ok := intelWarm[tid]; ok {
		t.Reset(20 * time.Second)
		return
	}
	intelWarm[tid] = time.AfterFunc(20*time.Second, func() {
		intelWarmMu.Lock()
		delete(intelWarm, tid)
		intelWarmMu.Unlock()
		select {
		case <-a.quit:
			return
		default:
		}
		a.spawn("intel warm-up", func() {
			ctx, cancel := context.WithTimeout(context.WithValue(context.Background(), warming{}, true), 3*time.Minute)
			defer cancel()
			if n, err := a.redis.Exists(ctx, a.intelKey("watch", tid)).Result(); err != nil || n == 0 {
				return // nobody opened the page lately: it works the report out when it opens
			}
			s, err := a.settingsFor(ctx, tid)
			if err != nil {
				return
			}
			warmed := false
			for _, kind := range []string{"ins", "rep"} {
				metals, err := a.redis.SMembers(ctx, a.intelKey("metals:"+kind, tid)).Result()
				if err != nil {
					continue
				}
				for _, m := range metals {
					metal := Metal(m)
					if !knownMetal(s, metal) {
						continue
					}
					imitation, unit := isImitation(s, metal), metalUnit(s, metal)
					if kind == "ins" {
						_, err = a.insightsFor(ctx, tid, metal, imitation, unit, false)
					} else {
						load := func(ctx context.Context) (*intelData, error) { return a.intelLoad(ctx, tid, metal, imitation, unit) }
						_, err = a.intelFor(ctx, tid, metal, false, load)
					}
					if errors.Is(err, errWarmBusy) {
						return
					}
					if err != nil {
						log.Printf("intel warm-up (%s) for %s %s: %v", kind, tid, m, err)
						continue
					}
					warmed = true
				}
			}
			if warmed {
				a.changed(tid, "intel", "")
			}
		})
	})
}

func metalUnit(s Settings, m Metal) string {
	for _, x := range s.Metals {
		if x.Name == string(m) {
			return x.Unit
		}
	}
	return "g"
}

// liveCached returns what compute gives for a company's books as they are now: from Redis when it is there for
// this data version and day, else worked out by one request at a time (others wait for it) and stored, one per
// company, metal and kind, overwritten in place. fresh works it out again regardless. cached says it came from Redis.
func liveCached[T any](a *App, ctx context.Context, kind, tid string, metal Metal, fresh bool, compute func(ver, today string) (T, error)) (T, bool, error) {
	var zero T
	ver, err := a.redis.Get(ctx, a.intelKey("ver", tid)).Result()
	if errors.Is(err, redis.Nil) {
		ver, err = "0", nil
	}
	if err != nil {
		return zero, false, err
	}
	today := dayString(todayNumber())
	key := a.intelKey(kind, tid, url.PathEscape(string(metal)), intelCode)
	lock := key + ":lock:" + ver
	set := a.intelKey("metals:"+kind, tid) // the metals looked at lately, for the background work
	pipe := a.redis.TxPipeline()
	pipe.SAdd(ctx, set, string(metal))
	pipe.Expire(ctx, set, 7*24*time.Hour)
	background := ctx.Value(warming{}) != nil
	if !background {
		pipe.Set(ctx, a.intelKey("watch", tid), "1", intelWatchFor)
	}
	_, _ = pipe.Exec(ctx)
	type envelope struct {
		Version string          `json:"v"`
		Today   string          `json:"d"`
		Data    json.RawMessage `json:"data"`
	}
	read := func() (T, bool) {
		raw, err := a.redis.Get(ctx, key).Bytes()
		if err != nil {
			return zero, false
		}
		var e envelope
		var v T
		if json.Unmarshal(raw, &e) != nil || e.Version != ver || e.Today != today || json.Unmarshal(e.Data, &v) != nil {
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
	if background {
		select {
		case warmSlot <- struct{}{}:
			defer func() { <-warmSlot }()
		default:
			return zero, false, errWarmBusy
		}
	} else {
		select {
		case intelSlots <- struct{}{}:
		case <-ctx.Done():
			return zero, false, ctx.Err()
		}
		defer func() { <-intelSlots }()
	}
	v, err := compute(ver, today)
	if err != nil {
		return zero, false, err
	}
	data, err := json.Marshal(v)
	if err != nil {
		return zero, false, err
	}
	if raw, err := json.Marshal(envelope{Version: ver, Today: today, Data: data}); err == nil {
		if err := a.redis.Set(context.WithoutCancel(ctx), key, raw, 48*time.Hour).Err(); err != nil {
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
