package app

import (
	"context"
	"encoding/json"
	"fmt"
	"log"
	"math"
	"net/http"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/gin-gonic/gin"
	"go.mongodb.org/mongo-driver/v2/bson"
	"annexprime/backend/internal/docdb"
	"annexprime/backend/internal/docdb/options"
	"golang.org/x/sync/errgroup"
)

// MCX price history: every trading hour the server stores the nearest-expiry Gold and Silver futures price (mcx.go reads
// the live quote from Moneycontrol), and keeps a daily close stitched from the nearest contract of each day. At start it
// also fills the past two years from Moneycontrol's chart history, so the Predictions page (forecast.go) can relate a
// company's sales to the price from the first day.
//
// Every price is stored in paise a kilogram, whatever unit MCX quotes it in (Gold is quoted a 10 grams, Silver a
// kilogram), so both metals read the same way everywhere.
//
// Market prices are the same for every company, so these two collections hold no tid: they are market data shared by
// all companies by design, never a company's own document.
//
//	mcx_ticks  _id "GOLD:2026-11-28T08" (symbol and the UTC hour; MCX candles start at :30 IST, which is a UTC hour)
//	           sym, exp (the contract's expiry), at (the hour), o h l px (open, high, low, last: paise a kg),
//	           vol and oi (the day's traded lots and open interest, live hours only), src (live or hist), u_at
//	mcx_days   _id "GOLD:2026-11-27", sym, day (IST date), exp, o h l c (paise a kg), src, u_at

// mcxSymbols are the MCX contracts stored.
var mcxSymbols = []string{"GOLD", "SILVER"}

// mcxUnitRe reads a quote unit such as "10GRMS", "KGS" or "1 GRMS".
var mcxUnitRe = regexp.MustCompile(`(?i)^\s*(\d*)\s*(GRMS?|GMS?|G|KGS?|KG)\s*$`)

// mcxKgFactor is what turns a price in the quote's unit into a price a kilogram: 100 for Gold's 10 grams, 1 for Silver's
// kilogram. Moneycontrol labels Gold's unit a bare "GRMS" (MCX quotes the 10-gram contract), so only a unit that names
// its number ("10GRMS", "100GRMS") or kilograms is read; anything else falls back to the contract's standard unit.
func mcxKgFactor(sym, unit string) float64 {
	if m := mcxUnitRe.FindStringSubmatch(unit); m != nil {
		kilos := strings.HasPrefix(strings.ToUpper(m[2]), "K")
		n, err := strconv.ParseFloat(m[1], 64)
		switch {
		case kilos && (m[1] == "" || (err == nil && n > 0)):
			if m[1] == "" {
				n = 1
			}
			return 1 / n
		case !kilos && err == nil && n > 0:
			return 1000 / n
		}
	}
	if sym == "GOLD" {
		return 100
	}
	return 1
}

// mcxQuoteUnit names the unit a factor stands for, as people read it: "10 g", "1 kg".
func mcxQuoteUnit(factor float64) string {
	if factor <= 1 {
		return strconv.FormatFloat(1/factor, 'f', -1, 64) + " kg"
	}
	return strconv.FormatFloat(1000/factor, 'f', -1, 64) + " g"
}

// paiseKg turns a rupee price in the quote's unit into integer paise a kilogram.
func paiseKg(rupees, factor float64) int64 { return int64(math.Round(rupees * factor * 100)) }

type mcxTick struct {
	ID    string    `bson:"_id" json:"-"`
	Sym   string    `bson:"sym" json:"symbol"`
	Exp   string    `bson:"exp" json:"expiry"`
	At    time.Time `bson:"at" json:"at"`
	Open  int64     `bson:"o,omitempty" json:"openPaise,omitempty"`
	High  int64     `bson:"h,omitempty" json:"highPaise,omitempty"`
	Low   int64     `bson:"l,omitempty" json:"lowPaise,omitempty"`
	Price int64     `bson:"px" json:"pricePaise"`
	Vol   int64     `bson:"vol,omitempty" json:"volume,omitempty"`
	OI    int64     `bson:"oi,omitempty" json:"openInterest,omitempty"`
	Src   string    `bson:"src" json:"source"`
}

type mcxDay struct {
	ID    string `bson:"_id" json:"-"`
	Sym   string `bson:"sym" json:"symbol"`
	Day   string `bson:"day" json:"day"`
	Exp   string `bson:"exp" json:"expiry"`
	Open  int64  `bson:"o,omitempty" json:"openPaise,omitempty"`
	High  int64  `bson:"h,omitempty" json:"highPaise,omitempty"`
	Low   int64  `bson:"l,omitempty" json:"lowPaise,omitempty"`
	Close int64  `bson:"c" json:"closePaise"`
	Src   string `bson:"src" json:"source"`
}

// ensureMCXIndexes: the hourly and daily prices are read by symbol and time, newest first; the kept quotes (mcx.go) by
// symbol, contract and time, newest first.
func (a *App) ensureMCXIndexes(ctx context.Context) error {
	if _, err := a.db.Collection("mcx_ticks").Indexes().CreateOne(ctx, docdb.IndexModel{Keys: bson.D{{Key: "sym", Value: 1}, {Key: "at", Value: -1}}}); err != nil {
		return err
	}
	if _, err := a.db.Collection("mcx_quotes").Indexes().CreateOne(ctx, docdb.IndexModel{Keys: bson.D{{Key: "sym", Value: 1}, {Key: "exp", Value: 1}, {Key: "at", Value: -1}}}); err != nil {
		return err
	}
	_, err := a.db.Collection("mcx_days").Indexes().CreateOne(ctx, docdb.IndexModel{Keys: bson.D{{Key: "sym", Value: 1}, {Key: "day", Value: -1}}})
	return err
}

// mcxTrading says whether MCX is open at t: Monday to Friday, 09:00 to 23:55 IST (the evening session runs to 23:30 in
// the US summer and 23:55 in its winter). Holidays are caught by the quote itself: its last trade stays old.
func mcxTrading(t time.Time) bool {
	t = t.In(istZone)
	if wd := t.Weekday(); wd == time.Saturday || wd == time.Sunday {
		return false
	}
	m := t.Hour()*60 + t.Minute()
	return m >= 9*60 && m <= 23*60+55
}

// autoMCX stores the price every trading hour, and once a day (and at start) fills the history from the charts.
func (a *App) autoMCX() {
	select {
	case <-a.quit:
		return
	case <-time.After(40 * time.Second):
	}
	safely("mcx history", a.fillMCXHistory)
	lastHour, lastFill := "", dayString(todayNumber())
	for {
		select {
		case <-a.quit:
			return
		case <-time.After(5 * time.Minute):
		}
		now := time.Now()
		if today := dayString(todayNumber()); today != lastFill && now.In(istZone).Hour() >= 1 {
			lastFill = today
			// The expiries are fetched again every day too, so a new contract shows before one is needed.
			safely("mcx expiries", a.refreshMCXDaily)
			safely("mcx history", a.fillMCXHistory)
		}
		hour := now.UTC().Format("2006-01-02T15")
		if !mcxTrading(now) || hour == lastHour {
			continue
		}
		safely("mcx hour", func() {
			if a.recordMCXHour() {
				lastHour = hour
			}
		})
	}
}

// recordMCXHour stores this hour's live price of each symbol from its default expiry contract; false when a quote
// could not be read (tried again in five minutes). A quote whose last trade is over two hours old is a holiday or a halt.
func (a *App) recordMCXHour() bool {
	ctx, cancel := context.WithTimeout(context.Background(), time.Minute)
	defer cancel()
	done := true
	for _, sym := range mcxSymbols {
		q, err := a.fetchMCXQuote(ctx, sym, false)
		if err != nil {
			log.Printf("mcx hour %s: %v", sym, err)
			done = false
			continue
		}
		// The other active contracts' whole quotes are kept too (mcx_quotes), so every contract has its hours.
		if items, err := a.ensureActiveMCXExpiries(ctx, sym); err == nil {
			for _, e := range items {
				if e.ExpiryDate != q.Expiry {
					_, _, _ = a.mcxQuoteFor(ctx, sym, e.ExpiryDate)
				}
			}
		}
		if q.updated.IsZero() || time.Since(q.updated) > 2*time.Hour {
			continue
		}
		at := time.Now().UTC().Truncate(time.Hour)
		px := q.pricePaise
		now := time.Now().UTC().Truncate(time.Millisecond)
		set := bson.M{"sym": sym, "exp": q.Expiry, "at": at, "px": px, "src": "live", "u_at": now}
		if q.volume > 0 {
			set["vol"] = q.volume
		}
		if q.openInterest > 0 {
			set["oi"] = q.openInterest
		}
		if _, err := a.db.Collection("mcx_ticks").UpdateOne(ctx, bson.M{"_id": sym + ":" + at.Format("2006-01-02T15")},
			bson.M{"$set": set, "$max": bson.M{"h": px}, "$min": bson.M{"l": px}, "$setOnInsert": bson.M{"o": px}},
			options.UpdateOne().SetUpsert(true)); err != nil {
			log.Printf("mcx hour %s: %v", sym, err)
			done = false
			continue
		}
		day := q.updated.In(istZone).Format("2006-01-02")
		dset := bson.M{"sym": sym, "day": day, "exp": q.Expiry, "c": px, "u_at": now}
		for k, v := range map[string]int64{"o": q.openPaise, "h": q.highPaise, "l": q.lowPaise} {
			if v > 0 {
				dset[k] = v
			}
		}
		if _, err := a.db.Collection("mcx_days").UpdateOne(ctx, bson.M{"_id": sym + ":" + day},
			bson.M{"$set": dset, "$setOnInsert": bson.M{"src": "live"}}, options.UpdateOne().SetUpsert(true)); err != nil {
			log.Printf("mcx day %s: %v", sym, err)
		}
	}
	return done
}

// mcxCandle is one bar of Moneycontrol's chart history, its time in Unix seconds and prices in the quote's unit.
type mcxCandle struct {
	T          int64
	O, H, L, C float64
}

// mcxChart reads a contract's bars ("60" hourly, "1D" daily) between from and to (Unix seconds). A contract
// Moneycontrol does not know answers no bars and no error.
func mcxChart(ctx context.Context, sym, expiry, resolution string, from, to int64) ([]mcxCandle, error) {
	url := fmt.Sprintf("https://priceapi.moneycontrol.com/techCharts/commodity/history?symbol=%s_%s_MCX&resolution=%s&from=%d&to=%d", sym, expiry, resolution, from, to)
	body, status, err := mcxGet(ctx, url)
	if err != nil {
		return nil, err
	}
	if status != http.StatusOK {
		return nil, fmt.Errorf("Moneycontrol charts answered HTTP %d", status)
	}
	var r struct {
		S string     `json:"s"`
		T []int64    `json:"t"`
		O []*float64 `json:"o"`
		H []*float64 `json:"h"`
		L []*float64 `json:"l"`
		C []*float64 `json:"c"`
	}
	if err := json.Unmarshal(body, &r); err != nil || r.S != "ok" {
		return nil, nil
	}
	at := func(xs []*float64, i int) float64 {
		if i < len(xs) && xs[i] != nil {
			return *xs[i]
		}
		return 0
	}
	out := make([]mcxCandle, 0, len(r.T))
	for i, t := range r.T {
		c := mcxCandle{T: t, O: at(r.O, i), H: at(r.H, i), L: at(r.L, i), C: at(r.C, i)}
		if c.C <= 0 {
			continue
		}
		if c.O <= 0 {
			c.O = c.C
		}
		out = append(out, c)
	}
	return out, nil
}

// mcxContract is one contract's history: its daily and hourly bars.
type mcxContract struct {
	expiry string
	daily  []mcxCandle
	hourly []mcxCandle
}

var mcxFilling sync.Mutex

// fillMCXHistory fills mcx_days and mcx_ticks from the chart history. The first time (under 200 days stored) it finds
// every contract of the last two years, trying the first week of each month (MCX contracts expire then); afterwards it
// reads only the active contracts' last weeks. History never overwrites a live hour's volume or open interest.
func (a *App) fillMCXHistory() {
	if !mcxFilling.TryLock() {
		return
	}
	defer mcxFilling.Unlock()
	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Minute)
	defer cancel()
	if err := a.ensureMCXIndexes(ctx); err != nil {
		log.Printf("mcx indexes: %v", err)
	}
	for _, sym := range mcxSymbols {
		stored, err := a.db.Collection("mcx_days").CountDocuments(ctx, bson.M{"sym": sym})
		if err != nil {
			log.Printf("mcx history %s: %v", sym, err)
			continue
		}
		active, err := a.ensureActiveMCXExpiries(ctx, sym)
		if err != nil {
			log.Printf("mcx history %s: %v", sym, err)
		}
		defExp := defaultMCXExpiry(active)
		now := time.Now().Unix()
		var contracts []mcxContract
		if stored < 200 {
			contracts = a.findMCXContracts(ctx, sym, now)
		}
		for i, e := range active {
			if (i >= 2 && e.ExpiryDate != defExp) || slices.ContainsFunc(contracts, func(c mcxContract) bool { return c.expiry == e.ExpiryDate }) {
				continue
			}
			from := now - 400*86400
			if stored >= 200 {
				from = now - 21*86400
			}
			daily, err := mcxChart(ctx, sym, e.ExpiryDate, "1D", from, now)
			if err != nil {
				log.Printf("mcx history %s %s: %v", sym, e.ExpiryDate, err)
				continue
			}
			contracts = append(contracts, mcxContract{expiry: e.ExpiryDate, daily: daily})
		}
		for i := range contracts {
			c := &contracts[i]
			from := now - 400*86400
			if stored >= 200 {
				from = now - 10*86400
			}
			if c.hourly, err = mcxChart(ctx, sym, c.expiry, "60", from, now); err != nil {
				log.Printf("mcx hours %s %s: %v", sym, c.expiry, err)
			}
		}
		if err := a.storeMCXContracts(ctx, sym, defExp, contracts); err != nil {
			log.Printf("mcx history %s: %v", sym, err)
		}
	}
}

// findMCXContracts finds the contracts that expired over the last two years and the ones running now, with their daily
// bars: a month's first week is tried day by day, five days at a time, until one answers.
func (a *App) findMCXContracts(ctx context.Context, sym string, now int64) []mcxContract {
	var out []mcxContract
	t := time.Now().In(istZone)
	first := time.Date(t.Year(), t.Month(), 1, 0, 0, 0, 0, time.UTC)
	for back := 25; back >= -8; back-- {
		month := first.AddDate(0, -back, 0)
		var found []mcxContract
		var mu sync.Mutex
		g, gctx := errgroup.WithContext(ctx)
		g.SetLimit(4)
		for _, d := range []int{5, 4, 3, 6, 2, 1, 7} {
			expiry := month.AddDate(0, 0, d-1).Format("2006-01-02")
			g.Go(func() error {
				exp, _ := time.Parse("2006-01-02", expiry)
				to := min(exp.Unix()+86400, now)
				daily, err := mcxChart(gctx, sym, expiry, "1D", to-420*86400, to)
				if err == nil && len(daily) > 0 {
					mu.Lock()
					found = append(found, mcxContract{expiry: expiry, daily: daily})
					mu.Unlock()
				}
				return nil
			})
		}
		_ = g.Wait()
		out = append(out, found...)
		time.Sleep(200 * time.Millisecond)
	}
	return out
}

// storeMCXContracts stitches the contracts into one series: past trading days come from the contract that was nearest
// then, while current/recent trading days prefer defExp (the root-configured default expiry) when available.
func (a *App) storeMCXContracts(ctx context.Context, sym, defExp string, contracts []mcxContract) error {
	slices.SortFunc(contracts, func(x, y mcxContract) int { return strings.Compare(x.expiry, y.expiry) })
	defIdx := -1
	if defExp != "" {
		defIdx = slices.IndexFunc(contracts, func(c mcxContract) bool { return c.expiry == defExp })
	}
	defFrom := dayString(todayNumber() - 30)
	factor := mcxKgFactor(sym, "")
	now := time.Now().UTC().Truncate(time.Millisecond)
	type bar struct {
		c   mcxCandle
		exp string
	}
	// pick keeps each key from defExp in the recent window when available, otherwise the nearest eligible contract.
	pick := func(bars func(c mcxContract) []mcxCandle, keyOf func(b mcxCandle) (key, day string, ok bool)) map[string]bar {
		byContract := make([]map[string]mcxCandle, len(contracts))
		keys := map[string]string{}
		for i, c := range contracts {
			byContract[i] = map[string]mcxCandle{}
			for _, b := range bars(c) {
				if key, day, ok := keyOf(b); ok && day < c.expiry {
					byContract[i][key] = b
					keys[key] = day
				}
			}
		}
		out := map[string]bar{}
		for key, day := range keys {
			if defIdx >= 0 && day >= defFrom && day < defExp {
				if b, ok := byContract[defIdx][key]; ok {
					out[key] = bar{b, defExp}
					continue
				}
			}
			tried := 0
			for i, c := range contracts {
				if c.expiry <= day {
					continue
				}
				if b, ok := byContract[i][key]; ok {
					out[key] = bar{b, c.expiry}
					break
				}
				if tried++; tried == 2 {
					break
				}
			}
		}
		return out
	}
	weekday := func(t time.Time) bool { wd := t.In(istZone).Weekday(); return wd != time.Saturday && wd != time.Sunday }
	days := pick(func(c mcxContract) []mcxCandle { return c.daily }, func(b mcxCandle) (string, string, bool) {
		t := time.Unix(b.T, 0)
		day := t.In(istZone).Format("2006-01-02")
		return day, day, weekday(t)
	})
	hours := pick(func(c mcxContract) []mcxCandle { return c.hourly }, func(b mcxCandle) (string, string, bool) {
		t := time.Unix(b.T, 0)
		return t.UTC().Truncate(time.Hour).Format("2006-01-02T15"), t.In(istZone).Format("2006-01-02"), weekday(t)
	})
	var dayModels, hourModels []docdb.WriteModel
	for day, b := range days {
		id := sym + ":" + day
		dayModels = append(dayModels, docdb.NewUpdateOneModel().SetFilter(bson.M{"_id": id}).SetUpsert(true).SetUpdate(bson.M{
			"$set":         bson.M{"sym": sym, "day": day, "exp": b.exp, "o": paiseKg(b.c.O, factor), "h": paiseKg(max(b.c.H, b.c.C), factor), "l": paiseKg(cmpLow(b.c.L, b.c.C), factor), "c": paiseKg(b.c.C, factor), "u_at": now},
			"$setOnInsert": bson.M{"src": "hist"},
		}))
	}
	for hour, b := range hours {
		at, _ := time.Parse("2006-01-02T15", hour)
		hourModels = append(hourModels, docdb.NewUpdateOneModel().SetFilter(bson.M{"_id": sym + ":" + hour}).SetUpsert(true).SetUpdate(bson.M{
			"$set":         bson.M{"sym": sym, "exp": b.exp, "at": at.UTC(), "o": paiseKg(b.c.O, factor), "h": paiseKg(max(b.c.H, b.c.C), factor), "l": paiseKg(cmpLow(b.c.L, b.c.C), factor), "px": paiseKg(b.c.C, factor), "u_at": now},
			"$setOnInsert": bson.M{"src": "hist"},
		}))
	}
	for col, list := range map[string][]docdb.WriteModel{"mcx_days": dayModels, "mcx_ticks": hourModels} {
		for i := 0; i < len(list); i += 1000 {
			if _, err := a.db.Collection(col).BulkWrite(ctx, list[i:min(i+1000, len(list))], options.BulkWrite().SetOrdered(false)); err != nil {
				return err
			}
		}
	}
	// A weekend day an earlier version stored from a far contract is not a session: drop it.
	if _, err := a.db.Collection("mcx_days").DeleteMany(ctx, bson.M{"sym": sym, "src": "hist", "day": bson.M{"$in": weekendDays(400)}}); err != nil {
		return err
	}
	if len(days)+len(hours) > 0 {
		log.Printf("mcx history %s: %d days and %d hours stored from %d contracts", sym, len(days), len(hours), len(contracts))
	}
	return nil
}

// weekendDays are the Saturdays and Sundays of the last n days, as dates.
func weekendDays(n int) []string {
	var out []string
	for d := todayNumber() - n; d <= todayNumber(); d++ {
		if weekdayOfDay(d) >= 5 {
			out = append(out, dayString(d))
		}
	}
	return out
}

// cmpLow is a bar's low, or its close when the low is missing.
func cmpLow(low, close float64) float64 {
	if low <= 0 {
		return close
	}
	return min(low, close)
}

// mcxSymbolFor is the MCX contract a metal follows: Gold and Silver (by name, so "Gold 22K" follows Gold too); an
// imitation or general metal follows none.
func mcxSymbolFor(metal Metal, imitation bool) string {
	n := strings.ToLower(string(metal))
	switch {
	case imitation:
		return ""
	case strings.Contains(n, "gold"):
		return "GOLD"
	case strings.Contains(n, "silver"):
		return "SILVER"
	}
	return ""
}

// mcxCloses are a symbol's daily closes from a day on (paise a kg), oldest first.
func (a *App) mcxCloses(ctx context.Context, sym, from string) ([]mcxDay, error) {
	var out []mcxDay
	cur, err := a.db.Collection("mcx_days").Find(ctx, bson.M{"sym": sym, "day": bson.M{"$gte": from}}, options.Find().SetSort(bson.D{{Key: "day", Value: 1}}))
	if err == nil {
		err = cur.All(ctx, &out)
	}
	return out, err
}

// mcxHours are a symbol's stored hours since a time, oldest first.
func (a *App) mcxHours(ctx context.Context, sym string, since time.Time) ([]mcxTick, error) {
	var out []mcxTick
	cur, err := a.db.Collection("mcx_ticks").Find(ctx, bson.M{"sym": sym, "at": bson.M{"$gte": since}}, options.Find().SetSort(bson.D{{Key: "at", Value: 1}}))
	if err == nil {
		err = cur.All(ctx, &out)
	}
	return out, err
}

// mcxLatest is a symbol's latest stored hour; ok false when none is stored yet.
func (a *App) mcxLatest(ctx context.Context, sym string) (mcxTick, bool) {
	var t mcxTick
	err := a.db.Collection("mcx_ticks").FindOne(ctx, bson.M{"sym": sym}, options.FindOne().SetSort(bson.D{{Key: "at", Value: -1}})).Decode(&t)
	return t, err == nil
}

// mcxHistory: GET /api/mcx/history?symbol=GOLD&hours=168&days=365 returns the stored hourly prices and daily closes of
// a symbol, every price in paise a kilogram.
func (a *App) mcxHistory(c *gin.Context) {
	sym := strings.ToUpper(strings.TrimSpace(c.DefaultQuery("symbol", "GOLD")))
	if !slices.Contains(mcxSymbols, sym) {
		fail(c, 400, "Choose GOLD or SILVER")
		return
	}
	hours, _ := strconv.Atoi(c.DefaultQuery("hours", "168"))
	days, _ := strconv.Atoi(c.DefaultQuery("days", "365"))
	hours, days = min(max(hours, 1), 24*90), min(max(days, 1), 800)
	ctx := c.Request.Context()
	ticks, err := a.mcxHours(ctx, sym, time.Now().UTC().Add(-time.Duration(hours)*time.Hour))
	if err != nil {
		dbError(c, err)
		return
	}
	closes, err := a.mcxCloses(ctx, sym, dayString(todayNumber()-days))
	if err != nil {
		dbError(c, err)
		return
	}
	if ticks == nil {
		ticks = []mcxTick{}
	}
	if closes == nil {
		closes = []mcxDay{}
	}
	ok(c, 200, "MCX history", gin.H{"symbol": sym, "unit": "kg", "hours": ticks, "days": closes})
}
