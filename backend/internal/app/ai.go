package app

import (
	"annexprime/backend/internal/algorithms"
	"annexprime/backend/internal/patterns"
	"cmp"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"maps"
	"math"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"annexprime/backend/internal/docdb/options"
)

// AnnexOne AI, worked out on the server from the company's own bills of one metal (the models are in internal/algorithms/aimath.go):
//   - GET  /ai?metal=           sales forecast (amount, net weight and fine), product demand and customers;
//   - GET  /ai/reorder?metal=   the reorder plan, step by step: demand and trend, lead time from past purchase
//     orders, the supplier with the best margin, the purity mix to buy, when stock runs out and when to order;
//   - POST /ai/reorder          sends the chosen lines as purchase orders, one per supplier; a supplier on
//     AnnexOne gets theirs on its AES page (shareOrder).
// Amounts are paise, weights and fine milligrams, dates YYYY-MM-DD (India's day).

var istZone = time.FixedZone("IST", 19800)

// Days are counted from 1970-01-01 (a Thursday), so date sums are integer sums.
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
func roundTo(v float64, d int) float64 {
	p := math.Pow(10, float64(d))
	return math.Round(v*p) / p
}

// lineFineMg is a line's fine; rupee lines (retail, With Tax) carry none, so their metal's touch and wastage give it.
func lineFineMg(l Line) int64 {
	if l.FineMg > 0 {
		return l.FineMg
	}
	return (lineNet(l)*(l.TouchBps+l.WastageBps) + 5000) / 10000
}

// saleSign: sales and retail bills count up, sales returns down; purchases and drafts are no sale.
func saleSign(r Record) float64 {
	if (r.Kind != "invoices" && r.Kind != "retail") || r.Status == "draft" {
		return 0
	}
	switch r.Type {
	case "", "sales", "retail":
		return 1
	case "sales_return":
		return -1
	}
	return 0
}

// measureOf is a bill's amount with tax, its net weight or its fine.
func measureOf(r Record, measure string) float64 {
	var s int64
	switch measure {
	case "weight":
		for _, l := range r.Lines {
			s += lineNet(l)
		}
	case "fine":
		for _, l := range r.Lines {
			s += lineFineMg(l)
		}
	default:
		s = r.AmountPaise
	}
	return float64(s)
}

// aiBook is what the models read: one company's bills, products, customers and orders of one metal.
// Settled documents count: they were real sales.
type aiBook struct {
	tid       string
	metal     Metal
	imitation bool
	today     int
	company   Company
	metalDef  MetalSetting
	bills     []Record // sales, retail and sales returns
	purchases []Record // purchase invoices
	products  []Record
	works     []Record
	byProduct     map[string]Record
	customers     map[string]Record
	phoneCustomer map[string]string // normalized 10-digit phone -> customer ID
	orders        []Record
	invoiceOn map[string]int // invoice ID → its day, for purchase orders' lead times
	aesBills  []Record          // invoices other companies on AnnexOne sent this one (TenantID: the seller)
	fineRate  int64             // the latest fine rate a gram, from retail bills or fine cuts; 0 when unknown
	groupOf   map[string]string // product ID → the first range group it is in (Products → Range groups)
}

func (a *App) aiLoad(ctx context.Context, tid string, metal Metal, imitation bool) (*aiBook, error) {
	b := &aiBook{tid: tid, metal: metal, imitation: imitation, today: todayNumber(), byProduct: map[string]Record{}, customers: map[string]Record{}, phoneCustomer: map[string]string{}, invoiceOn: map[string]int{}}
	live := func(extra bson.M) bson.M {
		f := bson.M{"tid": tid, "is_delete": bson.M{"$ne": true}}
		for k, v := range extra {
			f[k] = v
		}
		return f
	}
	m := metalBSON(metal)
	invoiceProj := options.Find().SetProjection(bson.M{
		"code": 1, "date": 1, "type": 1, "status": 1, "amt": 1, "paid": 1, "cus_id": 1, "is_settle": 1, "lines": 1,
	})
	invoices, err := a.findRecords(ctx, "invoices", live(bson.M{"c": m, "status": bson.M{"$ne": "draft"}}), invoiceProj)
	if err != nil {
		return nil, err
	}
	for _, r := range invoices {
		if d, ok := dayNumber(r.Date); ok {
			b.invoiceOn[r.ID] = d
		}
		if r.Type == "purchase" {
			b.purchases = append(b.purchases, r)
		} else if saleSign(r) != 0 {
			b.bills = append(b.bills, r)
		}
	}
	retailProj := options.Find().SetProjection(bson.M{
		"code": 1, "date": 1, "type": 1, "status": 1, "amt": 1, "paid": 1, "cus_id": 1, "name": 1, "phones": 1, "pays": 1, "is_settle": 1, "lines": 1,
	})
	retail, err := a.findRecords(ctx, "retail", live(bson.M{"c": m}), retailProj)
	if err != nil {
		return nil, err
	}
	rateDay := ""
	for _, r := range retail {
		if saleSign(r) != 0 {
			b.bills = append(b.bills, r)
		}
		for _, l := range r.Lines {
			if l.FineRatePaise > 0 && r.Date >= rateDay {
				rateDay, b.fineRate = r.Date, l.FineRatePaise
			}
		}
	}
	cuts, err := a.findRecords(ctx, "payments", live(bson.M{"c": m, "parts.mode": "cut"}), options.Find().SetSort(bson.D{{Key: "date", Value: -1}}).SetLimit(5).SetProjection(bson.M{"parts": 1, "date": 1}))
	if err != nil {
		return nil, err
	}
	for _, r := range cuts {
		for _, p := range r.Parts {
			if p.Mode == "cut" && p.RatePaise > 0 && r.Date > rateDay {
				rateDay, b.fineRate = r.Date, p.RatePaise
			}
		}
	}
	prodProj := options.Find().SetProjection(bson.M{
		"code": 1, "name": 1, "grp": 1, "stk": 1, "c_at": 1,
		"s_rate": 1, "p_rate": 1, "s_wst": 1, "p_wst": 1,
		"pf_s_rate": 1, "pf_p_rate": 1, "pf_s_wst": 1, "pf_p_wst": 1, "prc": 1,
	})
	if b.products, err = a.findRecords(ctx, "products", live(bson.M{"c": m}), prodProj); err != nil {
		return nil, err
	}
	var company Company
	if err = a.readCompany(ctx, tid, &company); err != nil {
		return nil, err
	}
	b.company = company
	for _, ms := range metalsOf(settingsOf(company)) {
		if ms.Name == string(metal) {
			b.metalDef = ms
			break
		}
	}
	b.groupOf = productGroupNames(company)
	for _, p := range b.products {
		b.byProduct[p.ID] = p
	}
	if b.works, err = a.findRecords(ctx, "works", live(bson.M{"c": m}), options.Find().SetProjection(bson.M{"date": 1, "amt": 1, "type": 1, "net": 1, "wt": 1, "w_pcs": 1, "prc_id": 1, "prc_own": 1, "prc_g_rate": 1, "prc_pcs": 1, "prc_p_rate": 1})); err != nil {
		return nil, err
	}
	customers, err := a.findRecords(ctx, "customers", live(nil), options.Find().SetProjection(bson.M{"name": 1, "bus_n": 1, "phones": 1, "gstin": 1, "uname": 1, "aes_ok": 1, "tid": 1}))
	if err != nil {
		return nil, err
	}
	for _, c := range customers {
		b.customers[c.ID] = c
		for _, p := range c.Phones {
			if pk := phoneKey(p); pk != "" && b.phoneCustomer[pk] == "" {
				b.phoneCustomer[pk] = c.ID
			}
		}
	}
	orderProj := options.Find().SetProjection(bson.M{
		"type": 1, "status": 1, "date": 1, "cus_id": 1, "conv_id": 1, "aes_to": 1, "lines": 1,
	})
	if b.orders, err = a.findRecords(ctx, "orders", live(bson.M{"c": m}), orderProj); err != nil {
		return nil, err
	}
	b.aesBills, err = a.findRecords(ctx, "invoices", bson.M{"aes_to": tid, "c": m, "is_delete": bson.M{"$ne": true}}, options.Find().SetProjection(bson.M{"tid": 1, "date": 1, "type": 1}))
	return b, err
}

// aiMetal reads ?metal= (the metal the app works in), the company's own when blank.
func (a *App) aiMetal(c *gin.Context) (Metal, bool, error) {
	s, err := a.settingsFor(c.Request.Context(), tenant(c))
	if err != nil {
		return "", false, err
	}
	m := Metal(strings.TrimSpace(c.Query("metal")))
	if m == "" {
		m = cmp.Or(s.Metal, "Gold")
	}
	if !knownMetal(s, m) {
		return "", false, businessError("Choose a metal from Settings → Metal and weights")
	}
	return m, isImitation(s, m), nil
}

// ---------- Sales forecast ----------

const z80 = 1.2816 // 8 in 10 outcomes fall inside ±1.28 standard errors

type aiRange struct {
	Value float64 `json:"value"`
	Low   float64 `json:"low"`
	High  float64 `json:"high"`
}
type aiDay struct {
	Date  string  `json:"date"`
	Value float64 `json:"value"`
	Low   float64 `json:"low,omitempty"`
	High  float64 `json:"high,omitempty"`
}
type aiMonth struct {
	Month    string   `json:"month"`
	Actual   *float64 `json:"actual,omitempty"`
	Forecast *float64 `json:"forecast,omitempty"`
	Low      *float64 `json:"low,omitempty"`
	High     *float64 `json:"high,omitempty"`
}

// salesForecast is one measure's forecast to the end of the third month ahead.
type salesForecast struct {
	Ready    bool                    `json:"ready"`
	Early    bool                    `json:"early"` // an average day only, from under two weeks of sales (see earlyForecast)
	Method   string                  `json:"method"`
	Festival bool                    `json:"festival"`
	Days     []aiDay                 `json:"days"`    // from today
	History  []aiDay                 `json:"history"` // the last 26 weeks, to yesterday
	Next7    aiRange                 `json:"next7"`
	Next30   aiRange                 `json:"next30"`
	Next90   aiRange                 `json:"next90"`
	Last30   float64                 `json:"last30"`
	Change   *float64                `json:"change"`
	Accuracy *float64                `json:"accuracy"`
	Weekday  []float64               `json:"weekday"` // average a day, Monday first, the last six months
	Months   []aiMonth               `json:"months"`
	Models   []algorithms.ModelScore `json:"models"`
	Trend    algorithms.TrendTest    `json:"trend"`      // weekly sales, the last 26 weeks; slope a week
	Share    float64                 `json:"trendShare"` // the slope as a share of an average week
	// The repeating patterns found in the series and how each did on its check (internal/patterns); the active ones
	// make up mult, the factor of a day the forecast and the product demand use.
	Patterns []patterns.Pattern `json:"-"`
	factors  []float64          // the months of the year, when that pattern is active
	mult     func(day int) float64
}

func ptr(v float64) *float64 { return &v }

func (b *aiBook) forecast(measure string) salesForecast {
	byDay, first, todaySoFar := map[int]float64{}, 0, 0.0
	for _, r := range b.bills {
		d, ok := dayNumber(r.Date)
		if !ok {
			continue
		}
		v := saleSign(r) * measureOf(r, measure)
		if d == b.today {
			todaySoFar += v
		}
		if d > b.today-1 {
			continue
		}
		byDay[d] += v
		if first == 0 || d < first {
			first = d
		}
	}
	return b.forecastSeries(byDay, first, todaySoFar)
}

// profitDailySeries computes daily rupee profit (paise) and fine profit (mg) using (touch + sale wastage) less
// (stock touch + purchase wastage), product-wise/metal-wide rates, and customer process works profit.
func (b *aiBook) profitDailySeries() (amtDay map[int]float64, fineDay map[int]float64, first int, todayAmt, todayFine float64) {
	amtDay, fineDay = map[int]float64{}, map[int]float64{}
	end := b.today - 1
	add := func(d int, amt, fine float64) {
		if d == b.today {
			todayAmt += amt
			todayFine += fine
		}
		if d > end {
			return
		}
		if amt != 0 {
			amtDay[d] += amt
		}
		if fine != 0 {
			fineDay[d] += fine
		}
		if (amt != 0 || fine != 0) && (first == 0 || d < first) {
			first = d
		}
	}
	for _, r := range b.bills {
		sign := saleSign(r)
		d, ok := dayNumber(r.Date)
		if sign == 0 || !ok {
			continue
		}
		retail := r.Kind == "retail" || r.Type == "retail"
		for _, l := range r.Lines {
			if l.ProductID == "" {
				continue
			}
			p, known := b.byProduct[l.ProductID]
			if !known {
				continue
			}
			net := float64(lineNet(l))
			metalLine := !b.imitation && ((retail && l.RateType == "retail" && l.RetailUnit != "fixed") || (!retail && l.RateType != "qty"))
			// Actual billed wastage on the invoice line comes first so real profit is counted; saved product/metal defaults fill in when blank.
			saleW := cmp.Or(l.WastageBps, p.ProfitSaleWastageBps, p.SaleWastageBps, b.metalDef.SaleWastageBps)
			buyW := cmp.Or(p.ProfitPurchaseWastageBps, p.PurchaseWastageBps, b.metalDef.PurchaseWastageBps)
			wastage := metalLine && saleW > 0 && buyW > 0
			saleTouch, buyTouch := l.TouchBps, l.stockTouch()
			touchDiff := int64(0)
			if metalLine && saleTouch > 0 && buyTouch > 0 {
				touchDiff = saleTouch - buyTouch
			}
			fineDiff := touchDiff
			if wastage {
				fineDiff += saleW - buyW
			}
			saleRate := cmp.Or(p.ProfitSaleRatePaise, p.SaleRatePaise, b.metalDef.SaleRatePaise)
			buyRate := cmp.Or(p.ProfitPurchaseRatePaise, p.PurchaseRatePaise, b.metalDef.PurchaseRatePaise)
			hasLineRate := !retail && (l.RateType == "weight" || l.RateType == "piece") && l.RatePaise > 0
			rate := (retail && buyRate > 0) || (!retail && buyRate > 0 && (hasLineRate || saleRate > 0))
			if !wastage && touchDiff == 0 && !rate {
				continue
			}
			var da, df float64
			if retail {
				if wastage || touchDiff != 0 {
					fineRate := float64(rateMilliOf(l.FineRatePaise, l.FineRateMilli)) / 10.0
					da += sign * math.Round(net*fineRate*float64(fineDiff)/10000.0/1000.0)
				}
				if rate {
					metalSold := 0.0
					if l.RetailUnit != "fixed" {
						metalSold = math.Round(net * float64(retailRate(l)) / 1000.0)
					}
					making := float64(l.AmountPaise-l.DiscountPaise) - metalSold
					cost := float64(l.Pieces * buyRate)
					if l.RateType != "piece" && l.RetailUnit != "pc" && l.RetailUnit != "fixed" {
						cost = math.Round(net * float64(buyRate) / 1000.0)
					}
					da += sign * (making - cost)
				}
			} else {
				if wastage || touchDiff != 0 {
					df += math.Round(sign * net * float64(fineDiff) / 10000.0)
				}
				if rate {
					if l.RateType == "weight" && l.RatePaise > 0 {
						da += math.Round(sign * net * (float64(l.RatePaise)/1000.0 - float64(buyRate)) / 1000.0)
					} else if l.RateType == "piece" && l.RatePaise > 0 {
						da += sign * (float64(l.Pieces*l.RatePaise) - math.Round(net*float64(buyRate)/1000.0))
					} else {
						da += math.Round(sign * net * float64(saleRate-buyRate) / 1000.0)
					}
				}
			}
			add(d, da, df)
		}
	}
	byStep := map[string][]Record{}
	for _, w := range b.works {
		if w.ProcessID != "" {
			byStep[w.ProcessID] = append(byStep[w.ProcessID], w)
		}
	}
	for _, p := range b.products {
		for _, step := range p.Processes {
			if step.CustomerID == "" || step.CustomerID == selfCustomer {
				continue
			}
			sw := byStep[step.ID]
			if len(sw) > 0 {
				carried := false
				for _, w := range sw {
					billed := workCharge(b.company, step, w, !carried)
					carried = carried || !w.ProcessOwn
					if d, ok := dayNumber(w.Date); ok {
						add(d, float64(billed-w.AmountPaise), 0)
					}
				}
			} else if step.Status == "done" && step.CompletedAt != nil {
				dayStr := step.CompletedAt.In(istZone).Format("2006-01-02")
				if d, ok := dayNumber(dayStr); ok {
					billed := workCharge(b.company, step, Record{}, true)
					grams, pieces := rateBasis(b.company, step.TemplateID)
					cost := int64(0)
					if !grams && !pieces {
						cost = step.EmpRate
					}
					add(d, float64(billed-cost), 0)
				}
			}
		}
	}
	return amtDay, fineDay, first, todayAmt, todayFine
}

func (b *aiBook) forecastSeries(byDay map[int]float64, first int, todaySoFar float64) salesForecast {
	end := b.today - 1
	t0 := dayTime(b.today)
	monthKey := func(k int) string {
		return time.Date(t0.Year(), t0.Month()+time.Month(k), 1, 0, 0, 0, 0, time.UTC).Format("2006-01")
	}
	thisMonth := monthKey(0)
	out := salesForecast{Days: []aiDay{}, History: []aiDay{}, Weekday: make([]float64, 7), Months: []aiMonth{}, Models: []algorithms.ModelScore{}, Trend: algorithms.TrendTest{P: 1}, Patterns: []patterns.Pattern{}}
	actualBy := map[string]float64{thisMonth: todaySoFar}
	var y []float64
	from := end
	if first > 0 {
		from = max(first, end-729)
		y = make([]float64, end-from+1)
		for i := range y {
			y[i] = byDay[from+i]
			actualBy[dayString(from + i)[:7]] += y[i]
		}
	}
	n := len(y)
	for i := max(0, n-182); i < n; i++ {
		out.History = append(out.History, aiDay{Date: dayString(from + i), Value: y[i]})
	}
	var seen [7]float64
	for i := max(0, n-182); i < n; i++ {
		out.Weekday[weekdayOfDay(from+i)] += y[i]
		seen[weekdayOfDay(from+i)]++
	}
	for w := range out.Weekday {
		if seen[w] > 0 {
			out.Weekday[w] /= seen[w]
		}
	}
	out.Last30 = algorithms.Sum(y[max(0, n-30):])
	if n >= 28 {
		weeks := make([]float64, 0, 26)
		for i := n - (min(n, 182)/7)*7; i+7 <= n; i += 7 {
			weeks = append(weeks, algorithms.Sum(y[i:i+7]))
		}
		out.Trend = algorithms.MannKendall(weeks)
		if avg := algorithms.Mean(weeks); avg > 0 {
			out.Share = out.Trend.Slope / avg
		}
	}
	past := func() {
		for k := -12; k <= 0; k++ {
			out.Months = append(out.Months, aiMonth{Month: monthKey(k), Actual: ptr(actualBy[monthKey(k)])})
		}
	}
	if !slices.ContainsFunc(y, func(v float64) bool { return v != 0 }) {
		past()
		return out
	}
	// The repeating patterns (internal/patterns), each checked on days it did not learn from; the active ones
	// (months of the year, weeks of the month, festivals) are taken out of the history before the models read it
	// and put back on the days ahead, so a festival just past does not lift the level the models carry forward.
	out.Patterns = patterns.Find(y, from)
	out.mult = patterns.Multiplier(out.Patterns)
	for _, p := range out.Patterns {
		if p.Kind == "yearly" && p.Used() {
			out.factors = p.Factors
		}
	}
	if n < 14 {
		b.earlyForecast(&out, y, monthKey, actualBy, todaySoFar)
		return out
	}
	factor := func(i int) float64 {
		if out.mult == nil {
			return 1
		}
		return out.mult(from + i)
	}
	// To the end of the third month ahead.
	lastDay, _ := dayNumber(time.Date(t0.Year(), t0.Month()+4, 1, 0, 0, 0, 0, time.UTC).Format("2006-01-02"))
	H := lastDay - 1 - b.today + 1
	ens := algorithms.ForecastEnsemble(y, weekdayOfDay(from), dayTime(from).YearDay()-1, H, factor)
	forecastBy := map[string]float64{}
	countBy := map[string]int{}
	factorBy := map[string]float64{}
	for h := 1; h <= H; h++ {
		f := factor(n + h - 1)
		v := math.Max(0, ens.Path[h-1]*f)
		spread := z80 * ens.Sigma * f
		date := dayString(b.today + h - 1)
		out.Days = append(out.Days, aiDay{Date: date, Value: v, Low: math.Max(0, v-spread), High: v + spread})
		// Today's sales so far are in the month's actual already: only the rest of today is still to come.
		if h == 1 {
			v = math.Max(0, v-todaySoFar)
		}
		forecastBy[date[:7]] += v
		countBy[date[:7]]++
		factorBy[date[:7]] += f
	}
	total := func(k int) aiRange {
		k = min(k, len(out.Days))
		v, fs := 0.0, 0.0
		for _, d := range out.Days[:k] {
			v += d.Value
		}
		for h := 1; h <= k; h++ {
			fs += factor(n + h - 1)
		}
		spread := z80 * algorithms.SumSpread(ens.Sigma, ens.Rho, k) * fs / math.Max(1, float64(k))
		return aiRange{Value: v, Low: math.Max(0, v-spread), High: v + spread}
	}
	out.Ready, out.Festival, out.Accuracy, out.Models = true, out.mult != nil, ens.Accuracy, ens.Models
	out.Next7, out.Next30, out.Next90 = total(7), total(30), total(90)
	out.Change = changeOn(out.Next30.Value, out.Last30, n)
	for k := -12; k <= 3; k++ {
		key := monthKey(k)
		row := aiMonth{Month: key}
		if k <= 0 {
			row.Actual = ptr(actualBy[key])
		}
		if f, ok := forecastBy[key]; ok {
			mf := factorBy[key] / math.Max(1, float64(countBy[key]))
			spread := z80 * algorithms.SumSpread(ens.Sigma, ens.Rho, countBy[key]) * mf
			sold := 0.0
			if row.Actual != nil {
				sold = *row.Actual
			}
			v := sold + f
			row.Forecast, row.Low, row.High = ptr(v), ptr(math.Max(sold, v-spread)), ptr(v+spread)
		}
		out.Months = append(out.Months, row)
	}
	parts := make([]string, 0, len(ens.Models))
	for _, m := range ens.Models {
		parts = append(parts, fmt.Sprintf("%s %d%%", m.Name, int(math.Round(m.Weight*100))))
	}
	out.Method = "Ensemble of " + strings.Join(parts, ", ")
	used := []string{}
	for _, p := range out.Patterns {
		if p.Used() {
			used = append(used, strings.ToLower(p.Title))
		}
	}
	if len(used) > 0 {
		out.Method += ", with the checked patterns: " + strings.Join(used, ", ")
	}
	return out
}

// changeOn is the next 30 days against the last 30 at the same pace a day: with fewer than 30 days of sales so far,
// the last 30 hold only those days, and setting them against 30 days ahead would show growth that is not there.
func changeOn(next30, last30 float64, n int) *float64 {
	before := last30 / float64(max(1, min(n, 30))) * 30
	if before <= 0 {
		return nil
	}
	return ptr((next30 - before) / before)
}

// earlyForecast is the forecast from under two weeks of sales, too few for the models (Holt-Winters and the seasonal
// naive need two weeks, the weekday pattern four): the average day so far held for the days ahead, its range from how
// much the days varied, growing with the square root of the days added up. It shows from the first full day of sales,
// marked early, and the models take over at two weeks.
func (b *aiBook) earlyForecast(out *salesForecast, y []float64, monthKey func(int) string, actualBy map[string]float64, todaySoFar float64) {
	n := len(y)
	level := math.Max(0, algorithms.Mean(y))
	sigma := level
	if n > 1 {
		sigma = math.Sqrt(algorithms.Var(y))
	}
	t0 := dayTime(b.today)
	lastDay, _ := dayNumber(time.Date(t0.Year(), t0.Month()+4, 1, 0, 0, 0, 0, time.UTC).Format("2006-01-02"))
	forecastBy, countBy := map[string]float64{}, map[string]int{}
	for h := 1; h <= lastDay-b.today; h++ {
		date := dayString(b.today + h - 1)
		out.Days = append(out.Days, aiDay{Date: date, Value: level, Low: math.Max(0, level-z80*sigma), High: level + z80*sigma})
		if h == 1 {
			forecastBy[date[:7]] += math.Max(0, level-todaySoFar) // today's sales so far are in the actual already
		} else {
			forecastBy[date[:7]] += level
		}
		countBy[date[:7]]++
	}
	total := func(k int) aiRange {
		k = min(k, len(out.Days))
		v, spread := level*float64(k), z80*sigma*math.Sqrt(float64(k))
		return aiRange{Value: v, Low: math.Max(0, v-spread), High: v + spread}
	}
	out.Ready, out.Early = true, true
	out.Next7, out.Next30, out.Next90 = total(7), total(30), total(90)
	out.Change = changeOn(out.Next30.Value, out.Last30, n)
	for k := -12; k <= 3; k++ {
		key := monthKey(k)
		row := aiMonth{Month: key}
		if k <= 0 {
			row.Actual = ptr(actualBy[key])
		}
		if f, ok := forecastBy[key]; ok {
			sold := 0.0
			if row.Actual != nil {
				sold = *row.Actual
			}
			spread := z80 * sigma * math.Sqrt(float64(countBy[key]))
			row.Forecast, row.Low, row.High = ptr(sold+f), ptr(math.Max(sold, sold+f-spread)), ptr(sold+f+spread)
		}
		out.Months = append(out.Months, row)
	}
	out.Method = fmt.Sprintf("Early estimate: your average day over the %d day%s since your first bill. The forecasting models take over after 14 days of sales.", n, map[bool]string{true: "", false: "s"}[n == 1])
}

// seasonAhead is how much busier the next 30 days are than the last eight weeks, by the forecast's checked patterns
// (months of the year, weeks of the month, festivals): a product's rate is measured on its recent days, which
// already carry their season, so it is scaled by the change ahead, not by the season again. 1 with none active.
func (b *aiBook) seasonAhead(f salesForecast) float64 {
	return patterns.Ahead(f.mult, b.today, 30, 56)
}

// ---------- Product demand ----------

type productDemand struct {
	ID        string   `json:"id"`
	Name      string   `json:"name"`
	Code      string   `json:"code"`
	Group     string   `json:"group"`
	Stock     int64    `json:"stock"`
	PerDay    float64  `json:"perDay"` // net mg a day now, after fading and season
	Next30    float64  `json:"next30"` // net mg over the next 30 days, trend included
	Prob7     float64  `json:"prob7"`  // chance of at least one sale in 7 days
	Prob30    float64  `json:"prob30"` // and in 30
	NextIn    *int     `json:"nextIn"` // days to the next sale at the usual gap; nil: unlikely soon
	LastSold  string   `json:"lastSold"`
	Sales     int      `json:"sales"` // sale lines in the last year
	Trend     string   `json:"trend"` // rising, falling, steady, new or blank
	TrendP    float64  `json:"trendP"`
	Slope     float64  `json:"slope"` // Sen's slope of weekly net weight, mg a week per week
	Class     string   `json:"class"` // smooth, erratic, intermittent or lumpy
	Method    string   `json:"method"`
	ADI       float64  `json:"adi"`
	CV2       float64  `json:"cv2"`
	Sigma     float64  `json:"sigma"` // spread of a day's demand, the last 90 days
	Cover     *float64 `json:"cover"` // days the stock lasts at the forecast pace; nil: no demand
	Sold30    float64  `json:"sold30"`
	Sold90    float64  `json:"sold90"`
	Sold365   float64  `json:"sold365"`
	Returned  float64  `json:"returned"`         // net mg returned in the last year
	Committed int64    `json:"committed"`        // open customer orders
	OnOrder   int64    `json:"onOrder"`          // open purchase orders
	Waiting   int64    `json:"waiting"`          // web orders not yet accepted
	Rhythm    *rhythm  `json:"rhythm,omitempty"` // its weekly pattern by Berlekamp–Massey (aiengine.go), once 16 weeks exist
	trendOn   bool
}

// at is the forecast demand t days from today: the rate plus the trend when the trend is significant.
func (d productDemand) at(t int) float64 {
	if !d.trendOn {
		return d.PerDay
	}
	return math.Max(0, d.PerDay+d.Slope/49*float64(t))
}

// lasting is how many days stock lasts at the forecast pace; nil when it never runs out within ten years.
func (d productDemand) lasting(stock float64) *float64 {
	if d.PerDay <= 0 && !d.trendOn {
		return nil
	}
	left := stock
	for t := 1; t <= 3650; t++ {
		use := d.at(t)
		if use >= left {
			v := float64(t-1) + left/math.Max(use, 1e-9)
			return &v
		}
		left -= use
	}
	return nil
}

// scale multiplies the demand (rate, trend and the next 30 days) by f, and works out again how long the stock lasts:
// cover read from the rate before a correction said something the page's other figures did not.
func (d *productDemand) scale(f float64) {
	f = math.Max(0, f)
	d.PerDay *= f
	d.Next30 *= f
	d.Slope *= f
	if d.Cover != nil || d.PerDay > 0 {
		d.Cover = d.lasting(float64(d.Stock - d.Committed))
	}
}

// openOrder is an order still to be filled.
func openOrder(r Record) bool {
	return r.ConvertedID == "" && slices.Contains([]string{"open", "in_progress", "ready"}, r.Status)
}

// dataStart is the first day the company has a bill or purchase of this metal: before it, no sale is no sign of no
// demand, as the books were simply not kept here yet.
func (b *aiBook) dataStart() int {
	first := b.today
	for _, list := range [][]Record{b.bills, b.purchases} {
		for _, r := range list {
			if d, ok := dayNumber(r.Date); ok && d < first {
				first = d
			}
		}
	}
	return first
}

// demand reads each product's daily sales over its own history: from the first day it could have sold (the later of a
// year ago, the company's first bill here, and the day the product was added or first sold) to yesterday, with today
// added only once it has a sale (a day not over yet says nothing when it has none). Counting the days before a
// business or a product began as days without sales made every product of a new business look like one that sells
// once in months, and its demand close to nothing.
func (b *aiBook) demand(season float64) []productDemand {
	yearAgo, start := b.today-364, b.dataStart()
	sold, returned := map[string]map[int]float64{}, map[string]float64{}
	saleDays, lines, last, firstSale := map[string]map[int]bool{}, map[string]int{}, map[string]string{}, map[string]int{}
	for _, r := range b.bills {
		s := saleSign(r)
		d, ok := dayNumber(r.Date)
		if !ok || d < yearAgo || d > b.today {
			continue
		}
		for _, l := range r.Lines {
			if l.ProductID == "" {
				continue
			}
			if sold[l.ProductID] == nil {
				sold[l.ProductID] = map[int]float64{}
			}
			sold[l.ProductID][d] += s * float64(lineNet(l))
			if s > 0 {
				lines[l.ProductID]++
				if saleDays[l.ProductID] == nil {
					saleDays[l.ProductID] = map[int]bool{}
				}
				saleDays[l.ProductID][d] = true
				if r.Date > last[l.ProductID] {
					last[l.ProductID] = r.Date
				}
				if f, seen := firstSale[l.ProductID]; !seen || d < f {
					firstSale[l.ProductID] = d
				}
			} else {
				returned[l.ProductID] += float64(lineNet(l))
			}
		}
	}
	committed, onOrder, waiting := map[string]int64{}, map[string]int64{}, map[string]int64{}
	for _, o := range b.orders {
		if !openOrder(o) {
			continue
		}
		for _, l := range o.Lines {
			if o.Type == "purchase" {
				onOrder[l.ProductID] += lineNet(l)
			} else {
				committed[l.ProductID] += lineNet(l)
			}
		}
	}
	out := make([]productDemand, 0, len(b.products))
	for _, p := range b.products {
		d := productDemand{ID: p.ID, Name: p.Name, Code: p.Code, Group: b.groupOf[p.ID], Stock: stockOf(p), Committed: committed[p.ID], OnOrder: onOrder[p.ID], Waiting: waiting[p.ID], Returned: returned[p.ID], LastSold: last[p.ID], Sales: lines[p.ID], TrendP: 1}
		days := sold[p.ID]
		if days == nil {
			out = append(out, d)
			continue
		}
		within := func(n int) (s float64) {
			for day, v := range days {
				if day > b.today-n {
					s += math.Max(0, v)
				}
			}
			return s
		}
		d.Sold30, d.Sold90, d.Sold365 = within(30), within(90), within(365)
		// The product's own history: from the first day it could sell to yesterday, and today once it sold.
		from := max(yearAgo, start)
		if f, seen := firstSale[p.ID]; seen {
			began := f
			if c, ok := dayNumber(p.CreatedAt.In(istZone).Format("2006-01-02")); ok && !p.CreatedAt.IsZero() && c < began {
				began = c
			}
			from = max(from, began)
		}
		end := b.today - 1
		if days[b.today] > 0 {
			end = b.today
		}
		if end < from {
			out = append(out, d)
			continue
		}
		y := make([]float64, end-from+1)
		for i := range y {
			y[i] = math.Max(0, days[from+i])
		}
		if !slices.ContainsFunc(y, func(v float64) bool { return v > 0 }) {
			out = append(out, d)
			continue
		}
		n := len(y)
		d.Class, d.ADI, d.CV2 = algorithms.DemandClass(y)
		since := 0
		for i := n - 1; i >= 0 && y[i] == 0; i-- {
			since++
		}
		alive := 1.0
		switch d.Class {
		case "smooth", "erratic":
			d.Method, d.PerDay = "Exponential smoothing", algorithms.SESLevel(y)
		case "intermittent":
			rate, interval, gap, _ := algorithms.Croston(y, 0.15)
			d.Method, d.PerDay = "Croston (SBA)", rate
			// Demand that stopped long ago fades: past twice its usual gap, by the gaps it overstays.
			if float64(gap) > 2*interval {
				alive = math.Exp(-(float64(gap) - 2*interval) / interval)
			}
			d.PerDay *= alive
		case "lumpy":
			d.Method, d.PerDay = "Teunter-Syntetos-Babai", algorithms.TSB(y, 0.1, 0.1)
		}
		if n < 28 {
			d.Method += fmt.Sprintf(", from %d days of sales", n)
		}
		d.PerDay *= season
		// Trend: weekly net weight over the last 26 whole weeks it has (four at least); a product that began selling
		// in the last 30 days, after the business had kept its books here for a while, is "new".
		weeks := make([]float64, 0, 26)
		for i := n - min(26, n/7)*7; i+7 <= n; i += 7 {
			weeks = append(weeks, algorithms.Sum(y[i:i+7]))
		}
		t := algorithms.MannKendall(weeks)
		d.TrendP, d.Slope = t.P, t.Slope
		switch {
		case d.Sales < 3:
		case from-start >= 30 && n <= 30 && d.Sold30 > 0:
			d.Trend = "new"
		case len(weeks) < 4:
		case t.P < 0.1 && t.Slope > 0:
			d.Trend, d.trendOn = "rising", true
		case t.P < 0.1 && t.Slope < 0:
			d.Trend, d.trendOn = "falling", true
		default:
			d.Trend = "steady"
		}
		for i := 1; i <= 30; i++ {
			d.Next30 += d.at(i)
		}
		// The chance of a sale: weekly counts of sale days over the weeks it has, a negative binomial when over-dispersed.
		counts := make([]float64, min(52, max(1, (b.today-from+1+6)/7)))
		for day := range saleDays[p.ID] {
			if w := (b.today - day) / 7; w < len(counts) {
				counts[len(counts)-1-w]++
			}
		}
		scale := alive * season
		if d.PerDay > 0 {
			scale *= d.Next30 / (d.PerDay * 30)
		}
		d.Prob7 = 1 - algorithms.NoSaleChance(counts, scale, 1)
		d.Prob30 = 1 - algorithms.NoSaleChance(counts, scale, 30.0/7)
		if alive >= 0.05 && d.ADI > 0 {
			next := max(0, int(math.Round(d.ADI))-since)
			d.NextIn = &next
		}
		d.Sigma = math.Sqrt(algorithms.Var(y[max(0, n-90):]))
		d.Cover = d.lasting(float64(d.Stock - d.Committed))
		out = append(out, d)
	}
	slices.SortFunc(out, func(x, y productDemand) int {
		return cmp.Or(algorithms.CmpFloat(y.Prob7, x.Prob7), algorithms.CmpFloat(y.Next30, x.Next30), cmp.Compare(x.Name, y.Name))
	})
	return out
}

// stockOf is a product's stock at every touch.
func stockOf(p Record) int64 {
	var s int64
	for _, st := range p.Stocks {
		s += st.WeightMg
	}
	return s
}

type groupDemand struct {
	Group    string  `json:"group"`
	Next30   float64 `json:"next30"`
	Stock    int64   `json:"stock"`
	Products int     `json:"products"`
	Rising   int     `json:"rising"`
	// The stock mix by Black–Litterman (groupMix, aiengine.go): the share of stock held now, the target share, and
	// the net weight (mg) to add, negative to cut, for the same total stock. Absent before 8 weeks and 3 groups.
	Hold   *float64 `json:"hold,omitempty"`
	Target *float64 `json:"target,omitempty"`
	Move   *float64 `json:"move,omitempty"`
}

func groupsOf(list []productDemand) []groupDemand {
	by := map[string]*groupDemand{}
	for _, d := range list {
		if d.PerDay <= 0 {
			continue
		}
		g := cmp.Or(d.Group, "No group")
		row := by[g]
		if row == nil {
			row = &groupDemand{Group: g}
			by[g] = row
		}
		row.Next30 += d.Next30
		row.Stock += d.Stock
		row.Products++
		if d.Trend == "rising" || d.Trend == "new" {
			row.Rising++
		}
	}
	out := make([]groupDemand, 0, len(by))
	for _, g := range by {
		out = append(out, *g)
	}
	slices.SortFunc(out, func(x, y groupDemand) int { return algorithms.CmpFloat(y.Next30, x.Next30) })
	return out
}

// ---------- Customers ----------

// customerMeasure is a customer in one measure: amount (paise) or fine (mg).
type customerMeasure struct {
	Spend   float64 `json:"spend"`   // all their purchases, returns off
	AvgBill float64 `json:"avgBill"` // an average visit
	Value12 float64 `json:"value12"` // expected over the next 12 months
	M       int     `json:"m"`       // money score 1–5 (fifths)
	Segment string  `json:"segment"`
}

type customerInsight struct {
	Key        string          `json:"key"`
	ID         string          `json:"id,omitempty"`
	Name       string          `json:"name"`
	Phone      string          `json:"phone"`
	Visits     int             `json:"visits"`
	First      string          `json:"first"`
	Last       string          `json:"last"`
	Recency    int             `json:"recency"`
	Gap        *float64        `json:"gap"`
	NextDate   string          `json:"nextDate"`
	Due        string          `json:"due"` // overdue, soon or blank
	Alive      float64         `json:"alive"`
	Churn      float64         `json:"churn"`
	Expected12 float64         `json:"expected12"` // visits expected in the next 12 months
	R          int             `json:"r"`
	F          int             `json:"f"`
	Amount     customerMeasure `json:"amount"`
	Fine       customerMeasure `json:"fine"`
	Weight     float64         `json:"weight"`
	Groups     []string        `json:"groups"`
	Weekday    string          `json:"weekday"`
	// Buy30 is the chance they buy in the next 30 days by gradient-boosted trees (buyChances, aiengine.go).
	Buy30 *float64 `json:"buy30,omitempty"`
}

type productPair struct {
	A          string  `json:"a"`
	B          string  `json:"b"`
	Bills      int     `json:"bills"`
	Lift       float64 `json:"lift"`
	Confidence float64 `json:"confidence"`
}

type customerReport struct {
	List          []customerInsight         `json:"list"`
	Total         int                       `json:"total"`
	RepeatRate    float64                   `json:"repeatRate"`
	MedianGap     *float64                  `json:"medianGap"`
	TotalValue12  map[string]float64        `json:"totalValue12,omitempty"` // measure -> sum of Value12 across all buyers
	Count         map[string]map[string]int `json:"count"`                  // measure → segment → customers
	Pairs         []productPair             `json:"pairs"`
	Baskets       int                       `json:"baskets"`
	Model         string                    `json:"model"`
	BuyAUC        *float64                  `json:"buyAuc,omitempty"` // how well Buy30 ranked customers on held-out weeks
	Pay           *payInsight               `json:"pay,omitempty"`    // how long credit bills take to be paid
	rawValue12    float64                   // TotalValue12's amount before the learnt correction
}

var weekdayNames = []string{"Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"}

// fifths scores 1–5 by fifths of the list (5 the best), using midpoint rank for ties; low says lower is better.
func fifths(values []float64, low bool) func(float64) int {
	sorted := slices.Clone(values)
	slices.Sort(sorted)
	return func(v float64) int {
		if len(sorted) < 5 {
			return 3
		}
		lo, _ := slices.BinarySearch(sorted, v)
		hi := lo
		for hi < len(sorted) && sorted[hi] == sorted[lo] {
			hi++
		}
		mid := (lo + hi - 1) / 2
		s := min(5, 1+mid*5/len(sorted))
		if low {
			return 6 - s
		}
		return s
	}
}

func segmentOf(r, f, m, visits int) string {
	if visits == 1 {
		switch {
		case r >= 4:
			return "new"
		case r >= 2:
			return "oneTime"
		}
		return "lost"
	}
	switch {
	case r >= 4 && f >= 4 && m >= 4:
		return "champions"
	case r <= 2 && f >= 4 && m >= 4:
		return "cantLose"
	case r <= 2 && f >= 3:
		return "atRisk"
	case f >= 4 || (f >= 3 && r >= 3):
		return "loyal"
	case r >= 4:
		return "promising"
	case r == 3:
		return "attention"
	}
	return "hibernating"
}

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

// partyKey: a customer of an invoice is their account; a retail buyer is matched by phone to an account or grouped by normalized phone, else name.
func (b *aiBook) partyKey(r Record) (key, name, phone string) {
	if r.CustomerID != "" {
		c := b.customers[r.CustomerID]
		phone = ""
		if len(c.Phones) > 0 {
			phone = c.Phones[0]
		}
		return "c:" + r.CustomerID, cmp.Or(c.Name, r.CustomerName, r.Name, "Customer"), phone
	}
	if len(r.Phones) > 0 {
		if pk := phoneKey(r.Phones[0]); pk != "" {
			if cid := b.phoneCustomer[pk]; cid != "" {
				c := b.customers[cid]
				return "c:" + cid, cmp.Or(c.Name, r.Name, "Customer"), r.Phones[0]
			}
			return "p:" + pk, cmp.Or(r.Name, "Walk-in buyer"), r.Phones[0]
		}
	}
	if n := strings.TrimSpace(r.Name); n != "" {
		return "n:" + strings.ToLower(n), n, ""
	}
	return "", "", ""
}

func (b *aiBook) customerReport(maxRows int) customerReport {
	yearAgo := b.today - 365
	type acc struct {
		key, id, name, phone string
		dates                map[int]bool
		spend, fine, weight  float64
		spendYear, fineYear  float64
		billed, billedFine   float64
		visitsYear           map[int]bool
		groups               map[string]float64
		days                 [7]int
	}
	accs := map[string]*acc{}
	var baskets []map[string]bool
	for _, r := range b.bills {
		s := saleSign(r)
		key, name, phone := b.partyKey(r)
		d, ok := dayNumber(r.Date)
		if s == 0 || key == "" || !ok {
			continue
		}
		a := accs[key]
		if a == nil {
			a = &acc{key: key, name: name, phone: phone, dates: map[int]bool{}, visitsYear: map[int]bool{}, groups: map[string]float64{}}
			if strings.HasPrefix(key, "c:") {
				a.id = r.CustomerID
			}
			accs[key] = a
		}
		amount, fine := s*float64(r.AmountPaise), s*measureOf(r, "fine")
		a.spend += amount
		a.fine += fine
		a.weight += s * measureOf(r, "weight")
		if d >= yearAgo {
			a.spendYear += amount
			a.fineYear += fine
		}
		if s > 0 {
			if !a.dates[d] {
				a.days[weekdayOfDay(d)]++
			}
			a.dates[d] = true
			a.billed += float64(r.AmountPaise)
			a.billedFine += fine
			if d >= yearAgo {
				a.visitsYear[d] = true
			}
			basket := map[string]bool{}
			for _, l := range r.Lines {
				if g := b.groupOf[l.ProductID]; g != "" {
					a.groups[g] += float64(lineNet(l))
					basket[g] = true
				}
			}
			if len(basket) > 0 {
				baskets = append(baskets, basket)
			}
		}
	}
	rows := make([]*acc, 0, len(accs))
	for _, a := range accs {
		if len(a.dates) > 0 {
			rows = append(rows, a)
		}
	}
	report := customerReport{
		List:         []customerInsight{},
		TotalValue12: map[string]float64{"amount": 0, "fine": 0},
		Pairs:        []productPair{},
		Count:        map[string]map[string]int{"amount": {}, "fine": {}},
		Total:        len(rows),
	}
	if len(rows) == 0 {
		return report
	}
	sorted := func(a *acc) []int {
		ds := make([]int, 0, len(a.dates))
		for d := range a.dates {
			ds = append(ds, d)
		}
		slices.Sort(ds)
		return ds
	}
	dates := make([][]int, len(rows))
	recency, freq, money, fineTotal := make([]float64, len(rows)), make([]float64, len(rows)), make([]float64, len(rows)), make([]float64, len(rows))
	for i, a := range rows {
		dates[i] = sorted(a)
		recency[i] = float64(b.today - dates[i][len(dates[i])-1])
		freq[i], money[i], fineTotal[i] = float64(len(dates[i])), math.Max(0, a.spend), math.Max(0, a.fine)
	}
	rScore, fScore, mScore, mFine := fifths(recency, true), fifths(freq, false), fifths(money, false), fifths(fineTotal, false)

	// BG/NBD over repeat visits (weeks), customers sharing the same three numbers counted together.
	type triple struct{ x, tx, T float64 }
	groups := map[triple]float64{}
	repeaters := 0
	for i := range rows {
		ds := dates[i]
		t := triple{float64(len(ds) - 1), float64(ds[len(ds)-1]-ds[0]) / 7, float64(b.today-ds[0]) / 7}
		groups[t]++
		if t.x > 0 {
			repeaters++
		}
	}
	var model algorithms.BGNBD
	modelled := false
	if len(rows) >= 30 && repeaters >= 5 {
		x, tx, T, w := []float64{}, []float64{}, []float64{}, []float64{}
		for t, n := range groups {
			x, tx, T, w = append(x, t.x), append(tx, t.tx), append(T, t.T), append(w, n)
		}
		model, modelled = algorithms.FitBGNBD(x, tx, T, w)
	}
	// Gamma-Gamma over repeat buyers' average visit, in amount and in fine.
	var ggN, ggM, ggNF, ggF []float64
	for i, a := range rows {
		v := float64(len(dates[i]))
		if v >= 2 && a.billed > 0 {
			ggN, ggM = append(ggN, v), append(ggM, a.billed/v)
		}
		if v >= 2 && a.billedFine > 0 {
			ggNF, ggF = append(ggNF, v), append(ggF, a.billedFine/v)
		}
	}
	ggAmount, okAmount := algorithms.FitGammaGamma(ggN, ggM)
	ggFine, okFine := algorithms.FitGammaGamma(ggNF, ggF)
	report.Model = "RFM fifths"
	if modelled {
		r, alpha, ba, bb := model.Params()
		report.Model = fmt.Sprintf("BG/NBD (r %.2f, α %.1f, a %.2f, b %.2f)", r, alpha, ba, bb)
		if okAmount {
			gp, gq, _ := ggAmount.Params()
			report.Model += fmt.Sprintf(" with Gamma-Gamma spend (p %.2f, q %.2f)", gp, gq)
		}
	}
	var gapsOfRepeat []float64
	list := make([]customerInsight, 0, len(rows))
	for i, a := range rows {
		ds := dates[i]
		visits, lastDay := len(ds), ds[len(ds)-1]
		c := customerInsight{Key: a.key, ID: a.id, Name: a.name, Phone: a.phone, Visits: visits, First: dayString(ds[0]), Last: dayString(lastDay), Recency: b.today - lastDay, Weight: a.weight, Groups: []string{}}
		var gap float64
		if visits > 1 {
			gap = float64(lastDay-ds[0]) / float64(visits-1)
			c.Gap = ptr(gap)
			gapsOfRepeat = append(gapsOfRepeat, gap)
			next := lastDay + int(math.Round(gap))
			c.NextDate = dayString(next)
			switch {
			case next < b.today && float64(c.Recency) <= 2.5*gap:
				c.Due = "overdue"
			case next >= b.today && next-b.today <= 14:
				c.Due = "soon"
			}
		}
		avg, avgFine := a.billed/float64(visits), a.billedFine/float64(visits)
		spendA, spendF := avg, avgFine
		if okAmount && visits >= 2 && a.billed > 0 {
			if v := ggAmount.Spend(float64(visits), avg); !math.IsNaN(v) && !math.IsInf(v, 0) && v >= 0 {
				spendA = v
			}
		}
		if okFine && visits >= 2 && a.billedFine > 0 {
			if v := ggFine.Spend(float64(visits), avgFine); !math.IsNaN(v) && !math.IsInf(v, 0) && v >= 0 {
				spendF = v
			}
		}
		if modelled {
			x, tx, T := float64(visits-1), float64(lastDay-ds[0])/7, float64(b.today-ds[0])/7
			c.Alive = model.Alive(x, tx, T)
			c.Expected12 = model.Expected(x, tx, T, 52)
		} else {
			// Without enough buyers for the model: past the usual gap a customer is less and less likely to return.
			if gap > 0 {
				c.Alive = math.Exp(-math.Max(0, float64(c.Recency)-gap) / gap)
				c.Expected12 = math.Min(52, 365/math.Max(gap, 7)) * c.Alive
			} else {
				c.Alive = 1 - math.Min(0.95, float64(c.Recency)/400)
				c.Expected12 = 0.3 * c.Alive
			}
		}
		if math.IsNaN(c.Alive) || math.IsInf(c.Alive, 0) {
			c.Alive = 0
		}
		c.Alive = algorithms.Clamp(c.Alive, 0, 1)
		if math.IsNaN(c.Expected12) || math.IsInf(c.Expected12, 0) || c.Expected12 < 0 {
			c.Expected12 = 0
		}
		c.Churn = 1 - c.Alive
		c.R, c.F = rScore(recency[i]), fScore(freq[i])
		valA := math.Max(0, c.Expected12*spendA)
		valF := math.Max(0, c.Expected12*spendF)
		report.TotalValue12["amount"] += valA
		report.TotalValue12["fine"] += valF
		c.Amount = customerMeasure{Spend: a.spend, AvgBill: avg, Value12: valA, M: mScore(money[i])}
		c.Fine = customerMeasure{Spend: a.fine, AvgBill: avgFine, Value12: valF, M: mFine(fineTotal[i])}
		c.Amount.Segment = segmentOf(c.R, c.F, c.Amount.M, visits)
		c.Fine.Segment = segmentOf(c.R, c.F, c.Fine.M, visits)
		report.Count["amount"][c.Amount.Segment]++
		report.Count["fine"][c.Fine.Segment]++
		type kv struct {
			k string
			v float64
		}
		gs := make([]kv, 0, len(a.groups))
		for k, v := range a.groups {
			gs = append(gs, kv{k, v})
		}
		slices.SortFunc(gs, func(x, y kv) int { return algorithms.CmpFloat(y.v, x.v) })
		for _, g := range gs[:min(2, len(gs))] {
			c.Groups = append(c.Groups, g.k)
		}
		best := slices.Max(a.days[:])
		if visits >= 3 && best >= 2 {
			c.Weekday = weekdayNames[slices.Index(a.days[:], best)]
		}
		list = append(list, c)
	}
	slices.SortFunc(list, func(x, y customerInsight) int { return algorithms.CmpFloat(y.Amount.Value12, x.Amount.Value12) })
	report.List = list[:min(len(list), maxRows)]
	report.RepeatRate = float64(len(gapsOfRepeat)) / float64(len(rows))
	if len(gapsOfRepeat) > 0 {
		report.MedianGap = ptr(algorithms.Median(gapsOfRepeat))
	}
	// Bought together: product groups on the same bill more often than chance (lift 1.2+, on 3 bills or more).
	report.Baskets = len(baskets)
	single, both := map[string]int{}, map[[2]string]int{}
	for _, basket := range baskets {
		g := make([]string, 0, len(basket))
		for k := range basket {
			g = append(g, k)
		}
		slices.Sort(g)
		for i, x := range g {
			single[x]++
			for _, y := range g[i+1:] {
				both[[2]string{x, y}]++
			}
		}
	}
	n := float64(len(baskets))
	for k, c := range both {
		na, nb := float64(single[k[0]]), float64(single[k[1]])
		p := productPair{A: k[0], B: k[1], Bills: c, Lift: float64(c) * n / (na * nb), Confidence: float64(c) / math.Min(na, nb)}
		if p.Bills >= 3 && p.Lift >= 1.2 {
			report.Pairs = append(report.Pairs, p)
		}
	}
	slices.SortFunc(report.Pairs, func(x, y productPair) int {
		return algorithms.CmpFloat(y.Lift*math.Log(1+float64(y.Bills)), x.Lift*math.Log(1+float64(x.Bills)))
	})
	report.Pairs = report.Pairs[:min(8, len(report.Pairs))]
	return report
}

// GET /ai?metal=&fresh=1 : the forecast in every measure, demand by product and group, customers, and what the
// analytics engine adds to them (aiengine.go). Kept in Redis until the books change (liveCached, intel.go).
func (a *App) aiInsights(c *gin.Context) {
	if !requireRead(c, "invoices") || !requireRead(c, "products") {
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
	raw, err := a.insightsFor(ctx, tenant(c), metal, imitation, metalUnit(s, metal), c.Query("fresh") == "1")
	if err != nil {
		dbError(c, err)
		return
	}
	if !fullAI(actor(c)) {
		if raw, err = statisticsOnly(raw); err != nil {
			dbError(c, err)
			return
		}
		ok(c, 200, "Statistics", raw)
		return
	}
	ok(c, 200, "AI insights", raw)
}

// fullAI: root, and the people root lets in (User.AIFull, root.go aiAccess), use every model of AI insights: the
// forecasts, patterns, the prediction database, reordering and the analytics engine. Everyone else's page is Statistics
// with Demand and Customers (statisticsOnly).
func fullAI(u User) bool { return u.Root || u.AIFull }

// aiFullOnly answers 403 to a model of AI insights asked for by someone root has not let in (fullAI).
func aiFullOnly(c *gin.Context) bool {
	if !fullAI(actor(c)) {
		fail(c, 403, "AI insights' forecasts and models are for the root account and the people it lets in")
		return false
	}
	return true
}

// statisticsOnly keeps of the AI page what Statistics shows: demand by product and group, and customers; the forecasts,
// patterns, prediction history and the analytics engine stay out.
func statisticsOnly(raw json.RawMessage) (json.RawMessage, error) {
	var all map[string]json.RawMessage
	if err := json.Unmarshal(raw, &all); err != nil {
		return nil, err
	}
	out := map[string]json.RawMessage{"full": json.RawMessage("false")}
	for _, k := range []string{"metal", "imitation", "today", "demand", "groups", "customers"} {
		if v, found := all[k]; found {
			out[k] = v
		}
	}
	return json.Marshal(out)
}

func (a *App) insightsFor(ctx context.Context, tid string, metal Metal, imitation bool, unit string, fresh bool) (json.RawMessage, error) {
	raw, _, err := liveCached(a, ctx, "ins", tid, metal, fresh, func(ver, today string) (json.RawMessage, error) {
		d, err := a.intelLoad(ctx, tid, metal, imitation, unit)
		if err != nil {
			return nil, err
		}
		return json.Marshal(a.insightsOf(ctx, tid, d, metal, imitation))
	})
	return raw, err
}

// insightsOf works out the AI page from the books, evaluates past predictions against actuals in statistics,
// applies historical calibration feedback, and persists the new predictions back to statistics.
func (a *App) insightsOf(ctx context.Context, tid string, d *intelData, metal Metal, imitation bool) gin.H {
	b := d.b
	cal, statsReport := a.evaluatePastPredictions(ctx, tid, metal, b)
	pAmtDay, pFineDay, pFirst, pTodayAmt, pTodayFine := b.profitDailySeries()

	// Run the independent forecast ensembles concurrently.
	var fAmt, fWeight, fFine, pfAmt, pfFine salesForecast
	var wg sync.WaitGroup
	wg.Add(3)
	go func() { defer wg.Done(); fAmt = b.forecast("amount") }()
	go func() { defer wg.Done(); fWeight = b.forecast("weight") }()
	go func() { defer wg.Done(); pfAmt = b.forecastSeries(pAmtDay, pFirst, pTodayAmt) }()
	if !imitation {
		wg.Add(2)
		go func() { defer wg.Done(); fFine = b.forecast("fine") }()
		go func() { defer wg.Done(); pfFine = b.forecastSeries(pFineDay, pFirst, pTodayFine) }()
	}
	wg.Wait()

	rawForecast := map[string]salesForecast{}
	forecast := map[string]salesForecast{"amount": fAmt, "weight": fWeight}
	if !imitation {
		forecast["fine"] = fFine
	}
	for k, f := range forecast {
		var rf salesForecast
		applyForecastCalibration(&f, calibrationFor(cal, "sales_forecast", k), &rf)
		rawForecast[k] = rf
		forecast[k] = f
	}
	rawProfitForecast := map[string]salesForecast{}
	profitForecast := map[string]salesForecast{"amount": pfAmt}
	if !imitation {
		profitForecast["fine"] = pfFine
	}
	for k, f := range profitForecast {
		var rf salesForecast
		applyForecastCalibration(&f, calibrationFor(cal, "profit", k), &rf)
		rawProfitForecast[k] = rf
		profitForecast[k] = f
	}
	demand := b.demand(b.seasonAhead(forecast["weight"]))
	rawDemand := append([]productDemand{}, demand...)
	if dCal := cal["demand"]; dCal.bias != 1 {
		for i := range demand {
			demand[i].scale(dCal.bias)
		}
	}
	rhythms := d.rhythms()
	for i := range demand {
		if r, ok := rhythms[demand[i].ID]; ok {
			demand[i].Rhythm = &r
		}
	}
	groups := groupsOf(demand)
	groupMix(groups, demand, d)
	customers := b.customerReport(1000)
	customers.rawValue12 = customers.TotalValue12["amount"]
	if cCal := cal["customers"]; cCal.bias != 1 {
		for i := range customers.List {
			customers.List[i].Amount.Value12 = math.Max(0, customers.List[i].Amount.Value12*cCal.bias)
			customers.List[i].Fine.Value12 = math.Max(0, customers.List[i].Fine.Value12*cCal.bias)
		}
		for k, v := range customers.TotalValue12 {
			customers.TotalValue12[k] = math.Max(0, v*cCal.bias)
		}
	}
	if chance, auc, ok := d.buyChances(); ok {
		customers.BuyAUC = &auc
		for i := range customers.List {
			if p, ok := chance[customers.List[i].Key]; ok {
				customers.List[i].Buy30 = &p
			}
		}
	}
	customers.Pay = d.payInsight()
	found := b.discoverPatterns(forecast["amount"], profitForecast["amount"], pAmtDay, demand, customers, statsReport)
	todayStr := dayString(b.today)
	// The checked patterns of every series, kept with their history in the statistics database (aipatterns.go).
	series := map[string][]patterns.Pattern{"sales:amount": forecast["amount"].Patterns, "sales:weight": forecast["weight"].Patterns, "profit:amount": profitForecast["amount"].Patterns}
	if !imitation {
		series["sales:fine"], series["profit:fine"] = forecast["fine"].Patterns, profitForecast["fine"].Patterns
	}
	out := gin.H{
		"metal": metal, "imitation": imitation, "today": todayStr,
		"forecast": forecast, "profitForecast": profitForecast, "demand": demand, "groups": groups, "customers": customers,
		"engine": d.brief(), "statistics": statsReport, "patterns": found, "patternBook": a.patternBook(ctx, tid, metal, todayStr, series),
	}
	a.persistAIInsights(ctx, tid, metal, todayStr, forecast, rawForecast, profitForecast, rawProfitForecast, demand, rawDemand, customers, out)
	return out
}

type aiPattern struct {
	ID     string `json:"id"`
	Kind   string `json:"kind"` // weekday | monthly | seasonal | product | customer | learning
	Title  string `json:"title"`
	Detail string `json:"detail"`
	Metric string `json:"metric,omitempty"`
	Impact string `json:"impact,omitempty"` // positive | negative | neutral
}

type aiPatterns struct {
	Items       []aiPattern `json:"items"`
	MonthPart   []float64   `json:"monthPart"`   // average daily sales: days 1–10, 11–20, 21–31
	MonthProfit []float64   `json:"monthProfit"` // average daily profit: days 1–10, 11–20, 21–31
	BestWeekday string      `json:"bestWeekday,omitempty"`
	SlowWeekday string      `json:"slowWeekday,omitempty"`
	PeakMonth   string      `json:"peakMonth,omitempty"`
	ErrorTrend  string      `json:"errorTrend,omitempty"`
}

func (b *aiBook) discoverPatterns(salesF, profitF salesForecast, profitByDay map[int]float64, demand []productDemand, customers customerReport, stats aiStatisticsReport) aiPatterns {
	out := aiPatterns{
		Items:       []aiPattern{},
		MonthPart:   make([]float64, 3),
		MonthProfit: make([]float64, 3),
		ErrorTrend:  "pending",
	}
	if len(salesF.Weekday) == 7 && slices.ContainsFunc(salesF.Weekday, func(v float64) bool { return v > 0 }) {
		bestI, slowI := 0, 0
		var sum float64
		var nonzero int
		for i, v := range salesF.Weekday {
			sum += v
			if v > salesF.Weekday[bestI] {
				bestI = i
			}
			if v < salesF.Weekday[slowI] {
				slowI = i
			}
			if v > 0 {
				nonzero++
			}
		}
		avg := sum / 7
		if avg > 0 && nonzero >= 2 {
			out.BestWeekday, out.SlowWeekday = weekdayNames[bestI], weekdayNames[slowI]
			lift := (salesF.Weekday[bestI] - avg) / avg * 100
			out.Items = append(out.Items, aiPattern{
				ID:     "weekday-peak",
				Kind:   "weekday",
				Title:  fmt.Sprintf("%s is your peak sales day", weekdayNames[bestI]),
				Detail: fmt.Sprintf("Sales on %s average %+.0f%% vs your daily mean; %s is the quietest day.", weekdayNames[bestI], lift, weekdayNames[slowI]),
				Metric: fmt.Sprintf("%+.0f%%", lift),
				Impact: "positive",
			})
		}
	}

	var sSum, pSum [3]float64
	var sCnt [3]int
	seenDays := map[int]bool{}
	daySales := map[int]float64{}
	for _, r := range b.bills {
		d, ok := dayNumber(r.Date)
		if !ok || d < b.today-365 || d >= b.today {
			continue
		}
		daySales[d] += saleSign(r) * float64(r.AmountPaise)
		seenDays[d] = true
	}
	for d := range seenDays {
		dom := dayTime(d).Day()
		bucket := 0
		if dom > 20 {
			bucket = 2
		} else if dom > 10 {
			bucket = 1
		}
		sSum[bucket] += daySales[d]
		pSum[bucket] += profitByDay[d]
		sCnt[bucket]++
	}
	bestPart := -1
	for i := 0; i < 3; i++ {
		if sCnt[i] > 0 {
			out.MonthPart[i] = roundTo(sSum[i]/float64(sCnt[i]), 0)
			out.MonthProfit[i] = roundTo(pSum[i]/float64(sCnt[i]), 0)
			if bestPart < 0 || out.MonthPart[i] > out.MonthPart[bestPart] {
				bestPart = i
			}
		}
	}
	if bestPart >= 0 && slices.ContainsFunc(out.MonthPart, func(v float64) bool { return v > 0 }) {
		partNames := []string{"Early month (1st–10th)", "Mid month (11th–20th)", "Late month (21st–end)"}
		avgP := (out.MonthPart[0] + out.MonthPart[1] + out.MonthPart[2]) / 3
		if avgP > 0 {
			lift := (out.MonthPart[bestPart] - avgP) / avgP * 100
			out.Items = append(out.Items, aiPattern{
				ID:     "month-cycle",
				Kind:   "monthly",
				Title:  fmt.Sprintf("%s drives the strongest daily sales", partNames[bestPart]),
				Detail: fmt.Sprintf("Across the past year, %s averages %+.0f%% above the overall daily average.", strings.ToLower(partNames[bestPart]), lift),
				Metric: fmt.Sprintf("%+.0f%%", lift),
				Impact: "neutral",
			})
		}
	}

	var peakM string
	var peakV float64
	for _, m := range salesF.Months {
		if m.Actual != nil && *m.Actual > peakV {
			peakV = *m.Actual
			peakM = m.Month
		}
	}
	if peakM != "" && peakV > 0 {
		out.PeakMonth = peakM
		if t, err := time.Parse("2006-01", peakM); err == nil {
			label := t.Format("Jan 2006")
			out.Items = append(out.Items, aiPattern{
				ID:     "seasonal-peak",
				Kind:   "seasonal",
				Title:  fmt.Sprintf("%s recorded your highest monthly volume", label),
				Detail: map[bool]string{true: "13+ months of history detected; festival and wedding seasonality weights are active in sales and profit forecasts.", false: "Seasonal festival weighting joins automatically once 13 full months of bills accumulate."}[salesF.Festival],
				Metric: label,
				Impact: "positive",
			})
		}
	}

	rising, rhythms := 0, 0
	var topRhythm string
	for _, d := range demand {
		if d.Trend == "rising" || d.Trend == "new" {
			rising++
		}
		if d.Rhythm != nil && d.Rhythm.Regular {
			rhythms++
			if topRhythm == "" {
				topRhythm = d.Name
			}
		}
	}
	if rising > 0 || rhythms > 0 {
		out.Items = append(out.Items, aiPattern{
			ID:     "product-velocity",
			Kind:   "product",
			Title:  fmt.Sprintf("%d rising products · %d repeating weekly rhythms", rising, rhythms),
			Detail: map[bool]string{true: fmt.Sprintf("Berlekamp–Massey detected repeating weekly purchase cycles led by %s.", topRhythm), false: "Mann-Kendall trend detection tracks significant product growth across your weekly sales."}[topRhythm != ""],
			Metric: fmt.Sprintf("%d active", rising+rhythms),
			Impact: "positive",
		})
	}

	if profitF.Ready && profitF.Change != nil {
		chg := *profitF.Change * 100
		out.Items = append(out.Items, aiPattern{
			ID:     "profit-momentum",
			Kind:   "monthly",
			Title:  fmt.Sprintf("Profit forecast %s by %.0f%% vs last 30 days", map[bool]string{true: "up", false: "down"}[chg >= 0], math.Abs(chg)),
			Detail: "Computed from your historical sales, retail margins, works profit, and product/general rate & wastage defaults.",
			Metric: fmt.Sprintf("%+.0f%%", chg),
			Impact: map[bool]string{true: "positive", false: "negative"}[chg >= 0],
		})
	}

	if len(customers.Pairs) > 0 {
		top := customers.Pairs[0]
		out.Items = append(out.Items, aiPattern{
			ID:     "basket-pair",
			Kind:   "customer",
			Title:  fmt.Sprintf("%s and %s are bought together %.1f× more than chance", top.A, top.B, top.Lift),
			Detail: fmt.Sprintf("In %d bills (%.0f%% confidence), buyers of %s also bought %s.", top.Bills, top.Confidence*100, top.A, top.B),
			Metric: fmt.Sprintf("%.1f× lift", top.Lift),
			Impact: "positive",
		})
	}

	if stats.Evaluated >= 4 && len(stats.ErrorHistory) >= 4 {
		n := len(stats.ErrorHistory)
		half := n / 2
		var earlyErr, lateErr float64
		for i := 0; i < half; i++ {
			earlyErr += stats.ErrorHistory[i].PctError
		}
		for i := half; i < n; i++ {
			lateErr += stats.ErrorHistory[i].PctError
		}
		earlyAvg := earlyErr / float64(half)
		lateAvg := lateErr / float64(n-half)
		diff := lateAvg - earlyAvg
		switch {
		case diff <= -2.0:
			out.ErrorTrend = "improving"
		case diff >= 2.0:
			out.ErrorTrend = "widening"
		default:
			out.ErrorTrend = "stable"
		}
		out.Items = append(out.Items, aiPattern{
			ID:     "learning-loop",
			Kind:   "learning",
			Title:  fmt.Sprintf("Self-correction loop: %.1f%% hit rate across %d checks", stats.AccuracyPct, stats.Evaluated),
			Detail: fmt.Sprintf("Recent average error is %.1f%% (vs %.1f%% earlier). Learned calibration automatically adjusts future sales, profit, and demand predictions.", lateAvg, earlyAvg),
			Metric: fmt.Sprintf("%.1f%% err", lateAvg),
			Impact: map[bool]string{true: "positive", false: "neutral"}[lateAvg <= earlyAvg],
		})
	} else if !stats.Empty {
		out.Items = append(out.Items, aiPattern{
			ID:     "learning-baseline",
			Kind:   "learning",
			Title:  fmt.Sprintf("%d predictions stored in statistics database", stats.TotalPredictions),
			Detail: "As target windows complete, actual bills and profits are checked against predictions to learn error patterns and calibrate future forecasts.",
			Metric: fmt.Sprintf("%d pending", stats.Pending),
			Impact: "neutral",
		})
	}
	return out
}

// ---------- Reordering ----------

// leadStats is how long purchase orders took to arrive, in days.
type leadStats struct {
	Days   float64 `json:"days"`
	Sigma  float64 `json:"sigma"`
	P90    float64 `json:"p90"`
	N      int     `json:"n"`
	Source string  `json:"source"` // supplier, company or default
}

func statsOf(leads []float64, source string) leadStats {
	return leadStats{Days: algorithms.Mean(leads), Sigma: math.Sqrt(algorithms.Var(leads)), P90: algorithms.Quantile(leads, 0.9), N: len(leads), Source: source}
}

// leadTimes are the days from each purchase order to its arrival: the purchase invoice it became or, for one
// sent on AES, the first invoice that supplier's company sent this one on or after it (within 120 days).
func (b *aiBook) leadTimes() map[string][]float64 {
	bySeller := map[string][]int{}
	for _, r := range b.aesBills {
		if d, ok := dayNumber(r.Date); ok && r.Type != "purchase" {
			bySeller[r.TenantID] = append(bySeller[r.TenantID], d)
		}
	}
	for _, days := range bySeller {
		slices.Sort(days)
	}
	out := map[string][]float64{}
	for _, o := range b.orders {
		if o.Type != "purchase" || o.Status == "cancelled" {
			continue
		}
		placed, ok := dayNumber(o.Date)
		if !ok {
			continue
		}
		if got, done := b.invoiceOn[o.ConvertedID]; o.ConvertedID != "" && done {
			out[o.CustomerID] = append(out[o.CustomerID], float64(max(0, got-placed)))
			continue
		}
		if o.AESTo != "" {
			days := bySeller[o.AESTo]
			if i, _ := slices.BinarySearch(days, placed); i < len(days) && days[i]-placed <= 120 {
				out[o.CustomerID] = append(out[o.CustomerID], float64(days[i]-placed))
			}
		}
	}
	return out
}

// terms are a party's usual terms on one product, weighted to the latest and the larger lines (half-life days).
type terms struct {
	FinePct float64 // touch + wastage, basis points
	Labour  float64 // paise a gram of net weight
	weight  float64
	Net     int64
	Lines   int
	Last    string
	last    Line
}

func (t *terms) add(l Line, age int, halfLife float64) {
	net := float64(lineNet(l))
	if net <= 0 {
		return
	}
	w := math.Pow(0.5, float64(age)/halfLife) * net
	fine, labour := float64(l.TouchBps+l.WastageBps), 0.0
	switch l.RateType {
	case "piece":
		labour = float64(l.AmountPaise) / (net / 1000)
	case "qty":
		fine, labour = 0, float64(l.RatePaise) // a With Tax line's rate is the whole price a gram
	case "retail":
		labour = float64(l.RatePaise)
	default:
		labour = float64(l.RatePaise) / 1000 // per kg
	}
	t.FinePct = (t.FinePct*t.weight + fine*w) / (t.weight + w)
	t.Labour = (t.Labour*t.weight + labour*w) / (t.weight + w)
	t.weight += w
	t.Net += lineNet(l)
	t.Lines++
}

// price is the money a gram of net weight at these terms, at a fine rate a gram.
func (t terms) price(fineRate int64) float64 { return t.FinePct/10000*float64(fineRate) + t.Labour }

type vendorPick struct {
	ID         string    `json:"id"`
	Name       string    `json:"name"`
	OnAES      bool      `json:"onAes"`   // the supplier is on AnnexOne: the order reaches it on AES
	AESName    string    `json:"aesName"` // its business name there
	Source     string    `json:"source"`  // product (bought this product), group (only others of its group) or orders (only ordered it so far)
	Bought     int64     `json:"bought"`  // net mg bought from them, last two years
	Buys       int       `json:"buys"`
	LastDate   string    `json:"lastDate"`
	FinePct    float64   `json:"finePct"`    // their touch + wastage, basis points
	Labour     float64   `json:"labour"`     // their labour, paise a gram
	Margin     *float64  `json:"margin"`     // our sale price less their price, paise a gram; nil without a fine rate
	FineMargin float64   `json:"fineMargin"` // our touch + wastage less theirs, basis points
	Lead       leadStats `json:"lead"`
	WastageBps int64     `json:"wastageBps"` // their last line's terms, which the purchase order repeats
	RatePaise  int64     `json:"ratePaise"`
	RateType   string    `json:"rateType"`
	// Past purchase orders of this product to them (two years, not cancelled): how much, how many, the last and the
	// usual size of one order (weighted to the latest). Who is usually ordered from comes first.
	Ordered   int64  `json:"ordered"`
	Orders    int    `json:"orders"`
	LastOrder string `json:"lastOrder"`
	LastQty   int64  `json:"lastQty"`
	UsualQty  int64  `json:"usualQty"`
	score     float64
	habit     float64
}

type purityShare struct {
	TouchBps int64   `json:"touchBps"`
	Share    float64 `json:"share"`
	WeightMg int64   `json:"weightMg"`
}

type reorderItem struct {
	productDemand
	Position   int64         `json:"position"` // stock − open customer orders + open purchase orders
	Lead       leadStats     `json:"lead"`
	Daily      float64       `json:"daily"`  // forecast demand a day over the lead time and cover
	Safety     float64       `json:"safety"` // safety stock, mg
	Point      float64       `json:"point"`  // reorder point, mg
	UpTo       float64       `json:"upTo"`   // order-up-to level, mg
	Qty        int64         `json:"qty"`    // to order now, whole grams; 0 when not yet due
	PlanQty    int64         `json:"planQty"`
	OrderIn    *int          `json:"orderIn"`    // days until the order should go; nil: not within a year
	OrderBy    string        `json:"orderBy"`    // that day
	StockoutIn *float64      `json:"stockoutIn"` // days until stock less open orders runs out; nil: not within ten years
	Urgency    string        `json:"urgency"`    // now, soon, planned, ok or over
	Vendor     *vendorPick   `json:"vendor"`
	Vendors    []vendorPick  `json:"vendors"`
	Purity     []purityShare `json:"purity"`
	SalesMix   []purityShare `json:"salesMix"`          // the touches customers buy, every one, by share (demand alone)
	UsualQty   int64         `json:"usualQty"`          // the usual size of a past order of it, 0: never ordered
	QtyBasis   string        `json:"qtyBasis"`          // demand, or usual: the usual order size, which demand takes
	Learned    *learnedRule  `json:"learned,omitempty"` // a rule learned by Q-learning, to compare (learnRules, aiengine.go)
	Sale       *terms        `json:"-"`
}

var serviceZ = map[int]float64{90: 1.2816, 95: 1.6449, 99: 2.3263}

// GET /ai/reorder?metal=&service=95&cover=30&lead=7&all=1 : the reorder plan. lead is the default lead time when no
// purchase order has arrived yet; service the chance of not running out (90, 95 or 99); cover the days an order
// should last after it arrives; all lists every product, those without demand too (urgency idle), as the low stock
// tab needs for its priorities and orders.
func (a *App) aiReorder(c *gin.Context) {
	if !requireRead(c, "invoices") || !requireRead(c, "products") {
		return
	}
	metal, imitation, err := a.aiMetal(c)
	if err != nil {
		operationError(c, err)
		return
	}
	service, _ := strconv.Atoi(c.DefaultQuery("service", "95"))
	z, known := serviceZ[service]
	if !known {
		service, z = 95, serviceZ[95]
	}
	cover, _ := strconv.Atoi(c.DefaultQuery("cover", "30"))
	cover = min(max(cover, 7), 180)
	defLead, _ := strconv.Atoi(c.DefaultQuery("lead", "7"))
	defLead = min(max(defLead, 1), 120)
	every := c.Query("all") == "1"
	ctx, cancel := context.WithTimeout(c.Request.Context(), 2*time.Minute)
	defer cancel()
	tid := tenant(c)
	cacheKind := fmt.Sprintf("reo:%d:%d:%d:%t", service, cover, defLead, every)
	raw, _, err := liveCached(a, ctx, cacheKind, tid, metal, c.Query("fresh") == "1", func(_, _ string) (json.RawMessage, error) {
		return a.reorderOf(ctx, tid, metal, imitation, service, z, cover, defLead, every)
	})
	if err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, "Reorder plan", raw)
}

func (a *App) reorderOf(ctx context.Context, tid string, metal Metal, imitation bool, service int, z float64, cover, defLead int, every bool) (json.RawMessage, error) {
	b, err := a.aiLoad(ctx, tid, metal, imitation)
	if err != nil {
		return nil, err
	}
	weight := b.forecast("weight")
	cal, statsReport := a.evaluatePastPredictions(ctx, tid, metal, b)
	demand := b.demand(b.seasonAhead(weight))
	// Adjust demand expectations by learned historical accuracy ratios between demand & reorder models.
	reorderBias := clampFloat(0.5*(cal["demand"].bias+cal["reorder"].bias), 0.75, 1.35)
	if reorderBias != 1 {
		for i := range demand {
			demand[i].scale(reorderBias)
		}
	}

	// Step 2: lead times, by supplier and for the company.
	leads := b.leadTimes()
	var all []float64
	for _, l := range leads {
		all = append(all, l...)
	}
	company := leadStats{Days: float64(defLead), Sigma: 0.25 * float64(defLead), P90: float64(defLead), Source: "default"}
	if len(all) >= 2 {
		company = statsOf(all, "company")
	}
	leadOf := func(vendor string) leadStats {
		if l := leads[vendor]; len(l) >= 2 {
			return statsOf(l, "supplier")
		}
		return company
	}

	// Step 3: each supplier's terms on each product (two years), and ours to customers (one year).
	bought, boughtGroup := map[string]map[string]*terms{}, map[string]map[string]*terms{}
	for _, r := range b.purchases {
		d, ok := dayNumber(r.Date)
		if !ok || b.today-d > 730 || r.CustomerID == "" {
			continue
		}
		for _, l := range r.Lines {
			p, known := b.byProduct[l.ProductID]
			if !known {
				continue
			}
			for _, into := range []struct {
				m   map[string]map[string]*terms
				key string
			}{{bought, p.ID}, {boughtGroup, b.groupOf[p.ID]}} {
				if into.key == "" {
					continue
				}
				if into.m[into.key] == nil {
					into.m[into.key] = map[string]*terms{}
				}
				t := into.m[into.key][r.CustomerID]
				if t == nil {
					t = &terms{}
					into.m[into.key][r.CustomerID] = t
				}
				t.add(l, b.today-d, 120)
				if r.Date >= t.Last {
					t.Last, t.last = r.Date, l
				}
			}
		}
	}
	sale, mix := map[string]*terms{}, map[string]map[int64]float64{}
	for _, r := range b.bills {
		d, ok := dayNumber(r.Date)
		if !ok || saleSign(r) <= 0 || b.today-d > 365 {
			continue
		}
		for _, l := range r.Lines {
			if l.ProductID == "" {
				continue
			}
			if sale[l.ProductID] == nil {
				sale[l.ProductID], mix[l.ProductID] = &terms{}, map[int64]float64{}
			}
			sale[l.ProductID].add(l, b.today-d, 90)
			// Step 4: the purity customers buy, weighted to the latest (half-life 60 days) and the larger lines.
			mix[l.ProductID][l.stockTouch()] += math.Pow(0.5, float64(b.today-d)/60) * float64(lineNet(l))
		}
	}
	// Step 3b: past purchase orders (two years, not cancelled), weighted to the latest (half-life 120 days): who each
	// product was ordered from, at which touches, and how much an order; their lines' terms stand in for a party
	// never invoiced yet.
	type lot struct {
		qty, w float64
	}
	type habit struct {
		weight    float64
		net       int64
		orders    int
		last      string
		lastQty   int64
		lots      []lot
		lineTerms terms
	}
	ordered, orderMix, lots := map[string]map[string]*habit{}, map[string]map[int64]float64{}, map[string][]lot{}
	for _, o := range b.orders {
		d, ok := dayNumber(o.Date)
		if o.Type != "purchase" || o.Status == "cancelled" || o.CustomerID == "" || !ok || b.today-d > 730 {
			continue
		}
		decay := math.Pow(0.5, float64(b.today-d)/120)
		per := map[string]int64{}
		for _, l := range o.Lines {
			if _, known := b.byProduct[l.ProductID]; !known || lineNet(l) <= 0 {
				continue
			}
			per[l.ProductID] += lineNet(l)
			if orderMix[l.ProductID] == nil {
				orderMix[l.ProductID] = map[int64]float64{}
			}
			orderMix[l.ProductID][l.orderTouch()] += decay * float64(lineNet(l))
			if ordered[l.ProductID] == nil {
				ordered[l.ProductID] = map[string]*habit{}
			}
			h := ordered[l.ProductID][o.CustomerID]
			if h == nil {
				h = &habit{}
				ordered[l.ProductID][o.CustomerID] = h
			}
			h.lineTerms.add(l, b.today-d, 120)
			if o.Date >= h.lineTerms.Last {
				h.lineTerms.Last, h.lineTerms.last = o.Date, l
			}
		}
		for id, qty := range per {
			h := ordered[id][o.CustomerID]
			h.weight += decay * float64(qty)
			h.net += qty
			h.orders++
			h.lots = append(h.lots, lot{float64(qty), decay})
			lots[id] = append(lots[id], lot{float64(qty), decay})
			if o.Date >= h.last {
				h.last, h.lastQty = o.Date, qty
			}
		}
	}
	// usual is the weighted median size of an order.
	usual := func(list []lot) int64 {
		if len(list) == 0 {
			return 0
		}
		sorted := slices.Clone(list)
		slices.SortFunc(sorted, func(x, y lot) int { return algorithms.CmpFloat(x.qty, y.qty) })
		total := 0.0
		for _, l := range sorted {
			total += l.w
		}
		run := 0.0
		for _, l := range sorted {
			if run += l.w; run >= total/2 {
				return int64(l.qty)
			}
		}
		return int64(sorted[len(sorted)-1].qty)
	}
	// shares turns weights by touch into shares that add up to 1.
	shares := func(m map[int64]float64) map[int64]float64 {
		total := 0.0
		for _, v := range m {
			total += v
		}
		out := map[int64]float64{}
		for t, v := range m {
			if total > 0 {
				out[t] = v / total
			}
		}
		return out
	}
	aes := map[string]Company{}
	aesFor := func(id string) (Company, bool) {
		if to, seen := aes[id]; seen {
			return to, to.ID != ""
		}
		party, known := b.customers[id]
		var to Company
		if known {
			if found, sure, e := a.aesTarget(ctx, b.tid, party); e == nil && sure {
				to = found
			}
		}
		aes[id] = to
		return to, to.ID != ""
	}

	items := make([]reorderItem, 0)
	for _, d := range demand {
		idle := d.PerDay <= 0 && d.Committed == 0 && !d.trendOn
		if idle && !every {
			continue
		}
		it := reorderItem{productDemand: d, Position: d.Stock - d.Committed + d.OnOrder, Sale: sale[d.ID]}
		// The supplier: the best margin a gram (our price less theirs at today's fine rate); without a fine rate,
		// the lowest touch + wastage, then labour. Ties go to the shorter lead time.
		candidates, source := bought[d.ID], "product"
		if len(candidates) == 0 {
			if g := b.groupOf[d.ID]; g != "" {
				candidates, source = boughtGroup[g], "group"
			}
		}
		// Whoever this product was ordered from before is a candidate too, at the terms of those orders until invoiced.
		candidates = maps.Clone(candidates)
		if candidates == nil {
			candidates = map[string]*terms{}
		}
		from := map[string]string{}
		for id, h := range ordered[d.ID] {
			if _, has := candidates[id]; !has {
				t := h.lineTerms
				candidates[id], from[id] = &t, "orders"
			}
		}
		for id, t := range candidates {
			v := vendorPick{ID: id, Name: cmp.Or(b.customers[id].Name, "Supplier"), Source: cmp.Or(from[id], source), Bought: t.Net, Buys: t.Lines, LastDate: t.Last, FinePct: roundTo(t.FinePct, 1), Labour: roundTo(t.Labour, 2), Lead: leadOf(id),
				WastageBps: t.last.WastageBps, RatePaise: t.last.RatePaise, RateType: cmp.Or(t.last.RateType, "weight")}
			if from[id] == "orders" {
				v.Bought, v.Buys, v.LastDate = 0, 0, ""
			}
			if h := ordered[d.ID][id]; h != nil {
				v.Ordered, v.Orders, v.LastOrder, v.LastQty, v.UsualQty, v.habit = h.net, h.orders, h.last, h.lastQty, usual(h.lots), h.weight
			}
			if it.Sale != nil {
				v.FineMargin = roundTo(it.Sale.FinePct-t.FinePct, 1)
				if b.fineRate > 0 {
					v.Margin = ptr(roundTo(it.Sale.price(b.fineRate)-t.price(b.fineRate), 2))
				}
			}
			if b.fineRate > 0 {
				v.score = -t.price(b.fineRate)
			} else {
				v.score = -(t.FinePct*1e6 + t.Labour)
			}
			it.Vendors = append(it.Vendors, v)
		}
		// The party it is usually ordered from comes first (most ordered, weighted to the latest), then the best margin.
		slices.SortFunc(it.Vendors, func(x, y vendorPick) int {
			return cmp.Or(algorithms.CmpFloat(y.habit, x.habit), algorithms.CmpFloat(y.score, x.score), algorithms.CmpFloat(x.Lead.Days, y.Lead.Days), cmp.Compare(x.Name, y.Name))
		})
		it.Vendors = it.Vendors[:min(3, len(it.Vendors))]
		for i := range it.Vendors {
			if to, on := aesFor(it.Vendors[i].ID); on {
				it.Vendors[i].OnAES, it.Vendors[i].AESName = true, to.Name
			}
		}
		it.Lead = company
		if len(it.Vendors) > 0 {
			it.Vendor = &it.Vendors[0]
			it.Lead = it.Vendor.Lead
		}
		// Step 5: safety stock against both demand and lead time varying, σ = √(L·σd² + d²·σL²);
		// the reorder point covers the lead time and the order-up-to level the cover days as well.
		L := math.Max(1, it.Lead.Days)
		span := int(math.Ceil(L)) + cover
		for t := 1; t <= span; t++ {
			it.Daily += d.at(t)
		}
		it.Daily /= float64(span)
		it.Safety = z * math.Sqrt(L*d.Sigma*d.Sigma+it.Daily*it.Daily*it.Lead.Sigma*it.Lead.Sigma)
		it.Point = it.Daily*L + it.Safety
		it.UpTo = it.Daily*(L+float64(cover)) + it.Safety
		pos := float64(it.Position)
		it.StockoutIn = d.lasting(pos)
		// When the position falls to the reorder point: the day the order should go.
		if pos <= it.Point {
			zero := 0
			it.OrderIn = &zero
		} else {
			left := pos
			for t := 1; t <= 365; t++ {
				left -= d.at(t)
				if left <= it.Point {
					in := t
					it.OrderIn = &in
					break
				}
			}
		}
		gram := func(mg float64) int64 { return int64(math.Ceil(math.Max(0, mg)/1000)) * 1000 }
		if it.OrderIn != nil && !idle {
			it.OrderBy = dayString(b.today + *it.OrderIn)
			it.PlanQty = gram(it.UpTo - it.Point)
			if *it.OrderIn == 0 {
				it.Qty = gram(it.UpTo - pos)
				it.PlanQty = it.Qty
			}
		}
		// The quantity: what demand needs; when the usual order (from the chosen party, else from anyone) is bigger
		// and demand takes it within half as much again of the lead time and cover, the usual order.
		it.QtyBasis = "demand"
		if it.Vendor != nil && it.Vendor.Orders >= 2 {
			it.UsualQty = it.Vendor.UsualQty
		} else {
			it.UsualQty = usual(lots[d.ID])
		}
		if need := cmp.Or(it.Qty, it.PlanQty); need > 0 && it.UsualQty > need && float64(it.UsualQty) <= 1.5*it.Daily*(L+float64(cover)) {
			if it.Qty > 0 {
				it.Qty = gram(float64(it.UsualQty))
			}
			it.PlanQty, it.QtyBasis = gram(float64(it.UsualQty)), "usual"
		}
		switch {
		case idle:
			it.Urgency = "idle"
		case it.Qty > 0 && (it.StockoutIn == nil || *it.StockoutIn <= L || pos <= it.Safety):
			it.Urgency = "now"
		case it.Qty > 0:
			it.Urgency = "soon"
		case it.OrderIn != nil && *it.OrderIn <= 30:
			it.Urgency = "planned"
		case d.PerDay > 0 && float64(d.Stock) > d.PerDay*180:
			it.Urgency = "over"
		default:
			it.Urgency = "ok"
		}
		if it.Urgency == "now" && it.StockoutIn != nil && *it.StockoutIn > L && pos > it.Safety {
			it.Urgency = "soon"
		}
		// Step 4: the purity mix to buy: the touches that make up 90% of recent sales, blended with the touches it was
		// ordered at before (sales 60%, orders 40%), the order split by them.
		it.Purity, it.SalesMix = []purityShare{}, []purityShare{}
		sold, past := shares(mix[d.ID]), shares(orderMix[d.ID])
		for t, v := range sold {
			it.SalesMix = append(it.SalesMix, purityShare{TouchBps: t, Share: roundTo(v, 3)})
		}
		slices.SortFunc(it.SalesMix, func(x, y purityShare) int { return algorithms.CmpFloat(y.Share, x.Share) })
		soldPart, pastPart := 1.0, 1.0
		if len(sold) > 0 && len(past) > 0 {
			soldPart, pastPart = 0.6, 0.4
		}
		blend := map[int64]float64{}
		for t, v := range sold {
			blend[t] += v * soldPart
		}
		for t, v := range past {
			blend[t] += v * pastPart
		}
		if len(blend) > 0 && !b.imitation {
			type tv struct {
				t int64
				v float64
			}
			list := make([]tv, 0, len(blend))
			for t, v := range blend {
				list = append(list, tv{t, v})
			}
			slices.SortFunc(list, func(x, y tv) int { return algorithms.CmpFloat(y.v, x.v) })
			kept, sum := []tv{}, 0.0
			for _, x := range list {
				if sum >= 0.9 || len(kept) >= 4 {
					break
				}
				kept, sum = append(kept, x), sum+x.v
			}
			qty := cmp.Or(it.Qty, it.PlanQty)
			var given int64
			for i, x := range kept {
				share := x.v / sum
				w := int64(math.Ceil(float64(qty)*share/1000)) * 1000
				if i == len(kept)-1 {
					w = max(0, qty-given)
				}
				given += w
				it.Purity = append(it.Purity, purityShare{TouchBps: x.t, Share: roundTo(share, 3), WeightMg: w})
			}
		} else if !b.imitation {
			if touch := latestTouch(b.byProduct[d.ID]); touch > 0 {
				it.Purity = append(it.Purity, purityShare{TouchBps: touch, Share: 1, WeightMg: cmp.Or(it.Qty, it.PlanQty)})
			}
		}
		items = append(items, it)
	}
	rank := map[string]int{"now": 0, "soon": 1, "planned": 2, "ok": 3, "over": 4}
	slices.SortFunc(items, func(x, y reorderItem) int {
		ox, oy := 9999, 9999
		if x.OrderIn != nil {
			ox = *x.OrderIn
		}
		if y.OrderIn != nil {
			oy = *y.OrderIn
		}
		return cmp.Or(cmp.Compare(rank[x.Urgency], rank[y.Urgency]), cmp.Compare(ox, oy), cmp.Compare(x.Name, y.Name))
	})
	learnRules(items, newIntelData(b, nil, ""), service)
	todayStr := dayString(b.today)
	a.persistReorderPredictions(ctx, tid, metal, todayStr, cover, items)
	return json.Marshal(gin.H{"metal": metal, "imitation": imitation, "today": todayStr, "service": service, "cover": cover, "lead": company, "defaultLead": defLead, "fineRatePaise": b.fineRate, "items": items, "statistics": statsReport})
}

// latestTouch is the touch a product's stock last came in at.
func latestTouch(p Record) int64 {
	var touch int64
	var at time.Time
	for _, s := range p.Stocks {
		if s.WeightMg > 0 && (touch == 0 || s.AddedAt.After(at)) {
			touch, at = s.TouchBps, s.AddedAt
		}
	}
	return touch
}

// reorderSend is POST /ai/reorder: purchase orders to make, one for each party (a supplier, or any customer). The
// AI page and the low stock tab send it. Each order may carry a due date and notes, and each line the name the party
// knows the product by (label), a comment for them (note) and a touch range (touchBps up to touchToBps), printed on the
// order and its slip, and the low stock rows it was ordered for (lowFor: range group ids, "own").
type reorderSend struct {
	Metal  Metal `json:"metal"`
	Orders []struct {
		VendorID string `json:"vendorId"`
		DueDate  string `json:"dueDate"`
		Notes    string `json:"notes"`
		Remind   bool   `json:"remind"` // remind on the due date in Annex Reminder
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

// aiSendReorder makes the purchase orders. Each line repeats the supplier's last terms on that product
// (wastage, labour rate), else the product's purchase wastage; a supplier on AnnexOne gets its order on AES.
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
	// Everything is checked before the first order is made, so a refused line leaves none half sent.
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
		// The supplier's last purchase line of each product: its terms carry over to the order.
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
					// A piece rate needs pieces: as many as the last line held a gram, at least one.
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
