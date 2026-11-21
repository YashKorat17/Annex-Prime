package app

import (
	"context"
	"encoding/json"
	"fmt"
	"math"
	"strings"
	"sync/atomic"
	"testing"
	"time"

	"annexprime/backend/internal/algorithms/quant"

	"github.com/alicebob/miniredis/v2"
	"github.com/redis/go-redis/v9"
)

// syntheticBook is two years of a busy silver business: busier Saturdays and a slow festive swing, a fine rate
// that wanders as geometric Brownian motion, 60 account customers who buy at their own pace and pay invoices after
// a few weeks, walk-in retail buyers who pay at the counter, 12 products in 4 groups, stock at three touches, and
// two payments that were never tied to their invoices.
func syntheticBook(days int) (*aiBook, []Record) {
	rng := quant.Rng(2026)
	today := todayNumber()
	b := &aiBook{today: today, byProduct: map[string]Record{}, customers: map[string]Record{}, invoiceOn: map[string]int{}, groupOf: map[string]string{}}
	groups := []string{"Chain", "Payal", "Kada", "Coins"}
	for i := range 12 {
		p := Record{ID: fmt.Sprintf("p%d", i), Kind: "products", Name: fmt.Sprintf("%s %d", groups[i%4], i), Group: groups[i%4], CreatedAt: dayTime(today - days),
			Stocks: []Stock{{TouchBps: 9200, WeightMg: int64(200000 + 50000*i)}, {TouchBps: 8000, WeightMg: int64(100000 + 30000*i)}}}
		if i%3 == 0 {
			p.Stocks = append(p.Stocks, Stock{TouchBps: 7000, WeightMg: 150000})
		}
		b.products = append(b.products, p)
		b.byProduct[p.ID] = p
		b.groupOf[p.ID] = p.Group // Products → Range groups
	}
	pace := make([]float64, 60)
	for c := range 60 {
		id := fmt.Sprintf("c%d", c)
		b.customers[id] = Record{ID: id, Name: fmt.Sprintf("Customer %d", c)}
		pace[c] = math.Exp(rng.NormFloat64()) / 25 // bills a day
	}
	var pays []Record
	rate := 90.0 // ₹ a gram of fine
	n := 0
	for day := today - days; day < today; day++ {
		rate *= math.Exp(0.0002 + 0.012*rng.NormFloat64())
		wd := weekdayOfDay(day)
		season := 1 + 0.4*math.Sin(2*math.Pi*float64(day)/365)
		busy := 1.0
		if wd == 5 {
			busy = 2.2
		}
		mkLines := func() []Line {
			var lines []Line
			for range 1 + rng.IntN(3) {
				i := rng.IntN(12)
				if rng.Float64() < 0.4 {
					i = rng.IntN(4) // the first products sell most
				}
				touch := []int64{9200, 8000, 8000, 7000}[rng.IntN(4)]
				wt := int64(5000 + rng.IntN(60000))
				lines = append(lines, Line{ProductID: fmt.Sprintf("p%d", i), TouchBps: touch, WeightMg: wt, NetWeightMg: wt, FineMg: wt * touch / 10000, FineRatePaise: int64(rate * 100)})
			}
			return lines
		}
		amountOf := func(ls []Line) int64 {
			var s int64
			for _, l := range ls {
				s += int64(float64(l.FineMg) / 1000 * rate * 115) // paise: fine × rate plus labour
			}
			return s
		}
		for c := range 60 {
			if rng.Float64() >= pace[c]*busy*season {
				continue
			}
			n++
			ls := mkLines()
			r := Record{ID: fmt.Sprintf("inv%d", n), Kind: "invoices", Type: "sales", Status: "issued", Code: fmt.Sprintf("INV-%d", n), CustomerID: fmt.Sprintf("c%d", c), Date: dayString(day), Lines: ls, AmountPaise: amountOf(ls)}
			delay := int(math.Exp(math.Log(20) + 0.5*rng.NormFloat64()))
			if day+delay < today {
				r.Status, r.PaidPaise = "paid", r.AmountPaise
				pays = append(pays, Record{ID: "pay" + r.ID, Kind: "payments", Direction: "received", CustomerID: r.CustomerID, InvoiceID: r.ID, AmountPaise: r.AmountPaise, Date: dayString(day + delay), Parts: []PayPart{{Mode: "cash", Method: []string{"Cash", "UPI", "Bank"}[rng.IntN(3)], AmountPaise: r.AmountPaise}}})
			}
			b.bills = append(b.bills, r)
		}
		for range int(math.Round(busy * season * 2 * rng.Float64())) {
			n++
			ls := mkLines()
			amt := amountOf(ls)
			b.bills = append(b.bills, Record{ID: fmt.Sprintf("rt%d", n), Kind: "retail", Type: "retail", Status: "paid", Name: "Walk-in", Phones: []string{fmt.Sprintf("98%08d", rng.IntN(300))}, Date: dayString(day), Lines: ls, AmountPaise: amt, PaidPaise: amt,
				Pays: []RetailPay{{Date: dayString(day), AmountPaise: amt, Parts: []PayPart{{Mode: "cash", Method: "Cash", AmountPaise: amt}}}}})
		}
	}
	// Two payments for an exact pair of a customer's open invoices, never tied to them.
	open := map[string][]Record{}
	for _, r := range b.bills {
		if r.Kind == "invoices" && r.Status == "issued" {
			open[r.CustomerID] = append(open[r.CustomerID], r)
		}
	}
	made := 0
	for c, list := range open {
		if len(list) >= 3 && made < 2 {
			made++
			pays = append(pays, Record{ID: "lump" + c, Kind: "payments", Code: "PAY-LUMP-" + c, Direction: "received", CustomerID: c, AmountPaise: list[0].AmountPaise + list[2].AmountPaise, Date: dayString(today - 1), Parts: []PayPart{{Mode: "cash", Method: "Cash"}}})
		}
	}
	return b, pays
}

// Two years of books: every model that applies switches on, none fails, and the whole report stays fast.
func TestIntelAllModelsOnRichBooks(t *testing.T) {
	if testing.Short() {
		t.Skip("trains the neural models")
	}
	b, pays := syntheticBook(730)
	start := time.Now()
	d := newIntelData(b, pays, "g")
	models := runIntel(d)
	took := time.Since(start)
	for _, m := range models {
		t.Logf("%-16s %-7s %5dms  %s", m.ID, m.Status, m.Ms, m.Summary)
		switch {
		case m.Status == "never":
		case m.Status != "active":
			t.Errorf("%s is %s: %v %s", m.ID, m.Status, m.Need, m.Summary)
		case len(m.Facts) == 0 && m.ID != "coint":
			t.Errorf("%s has no facts", m.ID)
		}
	}
	if took > 90*time.Second {
		t.Errorf("the report took %v", took)
	}
	if got := len(models); got != len(intelSpecs) {
		t.Errorf("%d entries for %d specs", got, len(intelSpecs))
	}
	for _, m := range models {
		if m.ID == "subset_sum" && !strings.Contains(m.Summary, "equal an exact set") {
			t.Errorf("payment matching missed the planted pairs: %s", m.Summary)
		}
	}
}

// A book five days old: the models wait, saying what they need, and nothing fails.
func TestIntelWaitsOnYoungBooks(t *testing.T) {
	b, pays := syntheticBook(5)
	models := runIntel(newIntelData(b, pays, "g"))
	waiting := 0
	for _, m := range models {
		switch m.Status {
		case "failed":
			t.Errorf("%s failed: %s", m.ID, m.Summary)
		case "waiting":
			waiting++
			if len(m.Need) == 0 || m.Progress >= 1 {
				t.Errorf("%s waits without saying for what: %+v", m.ID, m)
			}
		}
	}
	if waiting < 15 {
		t.Errorf("only %d models wait on five days of books", waiting)
	}
}

// The report is worked out once, served from Redis after that, and worked out again once the books change.
func TestIntelCacheFollowsChanges(t *testing.T) {
	mr := miniredis.RunT(t)
	a := &App{cfg: Config{Database: "test"}, redis: redis.NewClient(&redis.Options{Addr: mr.Addr()}), quit: make(chan struct{})}
	close(a.quit) // no background warm-up in a test
	b, pays := syntheticBook(20)
	var loads atomic.Int32
	load := func(context.Context) (*intelData, error) {
		loads.Add(1)
		return newIntelData(b, pays, "g"), nil
	}
	ctx := t.Context()
	first, err := a.intelFor(ctx, "t1", "Silver", false, load)
	if err != nil {
		t.Fatal(err)
	}
	second, err := a.intelFor(ctx, "t1", "Silver", false, load)
	if err != nil {
		t.Fatal(err)
	}
	if loads.Load() != 1 || first.Cached || !second.Cached {
		t.Fatalf("loads %d, cached %v then %v", loads.Load(), first.Cached, second.Cached)
	}
	a.intelTouched("t1")
	third, err := a.intelFor(ctx, "t1", "Silver", false, load)
	if err != nil {
		t.Fatal(err)
	}
	if loads.Load() != 2 || third.Cached || third.Version == first.Version {
		t.Fatalf("after a change: loads %d cached %v version %s (was %s)", loads.Load(), third.Cached, third.Version, first.Version)
	}
	if _, err := a.intelFor(ctx, "t1", "Silver", true, load); err != nil || loads.Load() != 3 {
		t.Fatalf("fresh: loads %d err %v", loads.Load(), err)
	}
	if keys, _ := a.redis.Keys(ctx, a.intelKey("rep", "*")).Result(); len(keys) != 1 {
		t.Fatalf("one report a company and metal, found %v", keys)
	}
	if ms, _ := a.redis.SMembers(ctx, a.intelKey("metals:rep", "t1")).Result(); len(ms) != 1 || ms[0] != "Silver" {
		t.Fatalf("metals looked at: %v", ms)
	}
	if !intelQuiet["intel"] || intelQuiet["records"] {
		t.Fatal("the engine's own announcement must not change the version, and records must")
	}
}

// The AI page's own tabs carry the engine's models once the books allow: SARIMA and the Kalman filter in the
// forecast blend, rhythms in demand, the stock mix on groups, the chance to buy and days to pay on customers, and
// the regime, fine rate and payment matches in the briefing. Young books carry none of them and nothing breaks.
func TestInsightsCarryTheEngine(t *testing.T) {
	if testing.Short() {
		t.Skip("fits every model")
	}
	b, pays := syntheticBook(730)
	start := time.Now()
	h := insightsOf(newIntelData(b, pays, "g"), "Silver", false)
	t.Logf("insights in %v", time.Since(start))
	f := h["forecast"].(map[string]salesForecast)["amount"]
	names := map[string]float64{}
	for _, m := range f.Models {
		names[m.Name] = m.Weight
	}
	t.Logf("ensemble weights %v", names)
	if _, ok := names["SARIMA"]; !ok {
		t.Error("SARIMA is not in the forecast blend")
	}
	if _, ok := names["Kalman filter"]; !ok {
		t.Error("the Kalman filter is not in the forecast blend")
	}
	rhythmic := 0
	for _, d := range h["demand"].([]productDemand) {
		if d.Rhythm != nil {
			rhythmic++
		}
	}
	if rhythmic == 0 {
		t.Error("no product has a rhythm")
	}
	var shares float64
	for _, g := range h["groups"].([]groupDemand) {
		if g.Target == nil {
			t.Errorf("group %s has no target mix", g.Group)
			continue
		}
		shares += *g.Target
	}
	if math.Abs(shares-1) > 0.01 {
		t.Errorf("target shares add to %v", shares)
	}
	c := h["customers"].(customerReport)
	scored := 0
	for _, x := range c.List {
		if x.Buy30 != nil {
			scored++
		}
	}
	if c.BuyAUC == nil || scored == 0 || c.Pay == nil || c.Pay.Median < 15 || c.Pay.Median > 25 {
		t.Errorf("customers: auc %v scored %d pay %+v", c.BuyAUC, scored, c.Pay)
	}
	e := h["engine"].(engineBrief)
	if e.Regime == nil || e.Rate == nil || len(e.Matches) != 2 {
		t.Errorf("briefing: %+v", e)
	}
	if _, err := json.Marshal(h); err != nil {
		t.Fatal(err)
	}
	young, ypays := syntheticBook(5)
	y := insightsOf(newIntelData(young, ypays, "g"), "Silver", false)
	if y["customers"].(customerReport).BuyAUC != nil || y["engine"].(engineBrief).Regime != nil {
		t.Error("young books show models that need more data")
	}
	items := []reorderItem{}
	for _, d := range h["demand"].([]productDemand) {
		items = append(items, reorderItem{productDemand: d})
	}
	learnRules(items, newIntelData(b, nil, ""), 95)
	learned := 0
	for _, it := range items {
		if it.Learned != nil {
			learned++
		}
	}
	if learned == 0 {
		t.Error("no reorder rule learned")
	}
}
