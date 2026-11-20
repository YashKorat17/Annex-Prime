package app

import (
	"cmp"
	"context"
	"encoding/json"
	"fmt"
	"maps"
	"math"
	"slices"
	"strconv"
	"strings"
	"time"

	"annexprime/backend/internal/quant"

	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// AnnexOne's analytics engine: every model of the list the business asked for, matched to the data it fits.
// Each entry names the data it reads and the question it answers, and has a gate: what it needs before its answer
// means anything (days of sales, fine-rate readings, customers, paid bills). An entry runs when its gate is met,
// waits (showing how far along the books are) when not, and a few say plainly they never apply, as nothing in the
// books has the structure they work on. Gates are checked on every computation, so as the books grow each model
// switches itself on; intel.go keeps the result in Redis until the books change. The maths is in package quant.
// Models work in rupees and grams; their results say so.

// intelData is the books, shaped once for every model.
type intelData struct {
	b        *aiBook
	unit     string // the metal's weight unit, g or kg, for the words
	end      int    // yesterday: the last full day
	from     int    // the daily series' first day
	amount   []float64
	weight   []float64
	bills    []float64
	saleDays int
	weeks    int
	// Weekly grams sold, oldest week first, ending yesterday: by product and by group.
	productWeeks map[string][]float64
	groupWeeks   map[string][]float64
	names        map[string]string // product key → name
	groupOfKey   map[string]string
	rates        []quant.Obs // the fine rate, ₹ a gram, the last reading of each day
	payObs       []quant.PayObs
	paidObs      int
	parties      map[string]*intelParty
	receipts     []Record            // received payments not tied to an invoice, the last 180 days
	openBills    map[string][]Record // customer ID → their open sales invoices
	stockTouch   map[int64]float64   // touch (bps) → grams in stock
	soldTouch    map[int64]float64   // touch → grams sold in the last 90 days
	groupStock   map[string]float64
	stockFine    float64 // grams of fine in stock
	saleLines    int     // product lines sold in the last 365 days
}

type intelParty struct {
	key, name, id string
	days          []int
	amounts       []float64
}

func (d *intelData) wt(grams float64) string {
	if d.unit == "kg" {
		return strconv.FormatFloat(grams/1000, 'f', 3, 64) + " kg"
	}
	return strconv.FormatFloat(grams, 'f', 3, 64) + " g"
}

// inr writes rupees the Indian way: ₹12,34,567.
func inr(v float64) string {
	neg := v < 0
	n := int64(math.Round(math.Abs(v)))
	s := strconv.FormatInt(n, 10)
	if len(s) > 3 {
		head, tail := s[:len(s)-3], s[len(s)-3:]
		var parts []string
		for len(head) > 2 {
			parts = append([]string{head[len(head)-2:]}, parts...)
			head = head[:len(head)-2]
		}
		if head != "" {
			parts = append([]string{head}, parts...)
		}
		s = strings.Join(parts, ",") + "," + tail
	}
	if neg {
		return "−₹" + s
	}
	return "₹" + s
}

func pctText(v float64) string {
	if v != 0 && math.Abs(v) < 0.01 {
		return strconv.FormatFloat(v*100, 'f', 1, 64) + "%"
	}
	return strconv.FormatFloat(v*100, 'f', 0, 64) + "%"
}
func num(v float64, d int) string {
	return strconv.FormatFloat(v, 'f', d, 64)
}

// intelLoad reads the books the models need: the AI page's (aiLoad) and the payments.
func (a *App) intelLoad(ctx context.Context, tid string, metal Metal, imitation bool, unit string) (*intelData, error) {
	b, err := a.aiLoad(ctx, tid, metal, imitation)
	if err != nil {
		return nil, err
	}
	pays, err := a.findRecords(ctx, "payments", bson.M{"tid": tid, "c": metalBSON(metal), "is_delete": bson.M{"$ne": true}},
		options.Find().SetProjection(bson.M{"code": 1, "cus_id": 1, "inv_id": 1, "dir": 1, "amt": 1, "fine": 1, "parts": 1, "method": 1, "date": 1}))
	if err != nil {
		return nil, err
	}
	return newIntelData(b, pays, unit), nil
}

// newIntelData shapes a book and its payments for the models.
func newIntelData(b *aiBook, pays []Record, unit string) *intelData {
	d := &intelData{b: b, unit: cmp.Or(unit, "g"), end: b.today - 1, productWeeks: map[string][]float64{}, groupWeeks: map[string][]float64{}, names: map[string]string{},
		groupOfKey: map[string]string{}, parties: map[string]*intelParty{}, openBills: map[string][]Record{}, stockTouch: map[int64]float64{}, soldTouch: map[int64]float64{}, groupStock: map[string]float64{}}
	d.from = max(b.dataStart(), d.end-729)
	n := max(0, d.end-d.from+1)
	d.amount, d.weight, d.bills = make([]float64, n), make([]float64, n), make([]float64, n)
	d.weeks = min(52, n/7)
	groupOf := func(key string) string {
		if g, ok := b.groupOf[key]; ok && g != "" {
			return g
		}
		if p, ok := b.byProduct[key]; ok && p.Group != "" {
			return p.Group
		}
		return "Other"
	}
	rateBy := map[int]float64{}
	paidOn := map[string]int{} // invoice ID → its last linked payment's day
	for _, p := range pays {
		day, ok := dayNumber(p.Date)
		if !ok {
			continue
		}
		for _, part := range p.Parts {
			if part.Mode == "cut" && part.RatePaise > 0 {
				rateBy[day] = float64(part.RatePaise) / 100
			}
		}
		if p.Direction != "received" {
			continue
		}
		if p.InvoiceID != "" {
			paidOn[p.InvoiceID] = max(paidOn[p.InvoiceID], day)
		} else if day >= b.today-180 && (p.AmountPaise > 0 || p.FineMg > 0) {
			d.receipts = append(d.receipts, p)
		}
	}
	for _, r := range b.bills {
		day, ok := dayNumber(r.Date)
		if !ok {
			continue
		}
		sign := saleSign(r)
		for _, l := range r.Lines {
			if l.FineRatePaise > 0 {
				rateBy[day] = float64(l.FineRatePaise) / 100
			}
		}
		if day >= d.from && day <= d.end {
			i := day - d.from
			d.amount[i] += sign * float64(r.AmountPaise) / 100
			d.weight[i] += sign * measureOf(r, "weight") / 1000
			if sign > 0 {
				d.bills[i]++
			}
		}
		week := -1
		if d.weeks > 0 && day <= d.end && day > d.end-7*d.weeks {
			week = d.weeks - 1 - (d.end-day)/7
		}
		for _, l := range r.Lines {
			key := l.ProductID
			name := ""
			if p, ok := b.byProduct[key]; ok {
				name = p.Name
			}
			if key == "" {
				key = "d:" + strings.ToLower(strings.TrimSpace(l.Description))
			}
			d.names[key] = cmp.Or(name, l.Description, d.names[key], "Product")
			g := groupOf(l.ProductID)
			d.groupOfKey[key] = g
			grams := sign * float64(lineNet(l)) / 1000
			if week >= 0 {
				if d.productWeeks[key] == nil {
					d.productWeeks[key] = make([]float64, d.weeks)
				}
				if d.groupWeeks[g] == nil {
					d.groupWeeks[g] = make([]float64, d.weeks)
				}
				d.productWeeks[key][week] += grams
				d.groupWeeks[g][week] += grams
			}
			if sign > 0 && day > b.today-365 {
				d.saleLines++
			}
			if sign > 0 && day > b.today-90 && l.TouchBps > 0 {
				d.soldTouch[l.TouchBps] += grams
			}
		}
		if sign <= 0 || r.IsSettle {
			continue
		}
		key, name, _ := b.partyKey(r)
		if key != "" {
			p := d.parties[key]
			if p == nil {
				p = &intelParty{key: key, name: name, id: r.CustomerID}
				d.parties[key] = p
			}
			p.days = append(p.days, day)
			p.amounts = append(p.amounts, float64(r.AmountPaise)/100)
		}
		// Time to pay: a paid bill's last payment, or an open bill still waiting (counted as at least this long).
		due := float64(r.AmountPaise-r.PaidPaise) / 100
		switch {
		case r.Status == "paid":
			last := -1
			if r.Kind == "retail" {
				for _, p := range r.Pays {
					if pd, ok := dayNumber(p.Date); ok {
						last = max(last, pd)
					}
				}
			} else if pd, ok := paidOn[r.ID]; ok {
				last = pd
			}
			// A retail bill paid in full at the counter the same day was never credit: it says nothing of how
			// long customers take to pay.
			if last >= 0 && !(r.Kind == "retail" && last <= day) {
				d.payObs = append(d.payObs, quant.PayObs{Days: float64(max(0, last-day))})
				d.paidObs++
			}
		case (r.Status == "issued" || r.Status == "partial") && due > 0:
			d.payObs = append(d.payObs, quant.PayObs{Days: float64(max(0, b.today-day)), Open: true, Due: due})
			if r.Kind == "invoices" && r.CustomerID != "" {
				d.openBills[r.CustomerID] = append(d.openBills[r.CustomerID], r)
			}
		}
	}
	for _, v := range d.amount {
		if v > 0 {
			d.saleDays++
		}
	}
	for _, day := range slices.Sorted(maps.Keys(rateBy)) {
		d.rates = append(d.rates, quant.Obs{Day: day, Value: rateBy[day]})
	}
	for _, p := range d.parties {
		idx := make([]int, len(p.days))
		for i := range idx {
			idx[i] = i
		}
		slices.SortStableFunc(idx, func(x, y int) int { return p.days[x] - p.days[y] })
		days, amts := make([]int, len(idx)), make([]float64, len(idx))
		for i, k := range idx {
			days[i], amts[i] = p.days[k], p.amounts[k]
		}
		p.days, p.amounts = days, amts
	}
	for _, p := range b.products {
		for _, s := range p.Stocks {
			if s.WeightMg <= 0 {
				continue
			}
			g := float64(s.WeightMg) / 1000
			d.stockTouch[s.TouchBps] += g
			d.groupStock[groupOf(p.ID)] += g
			d.stockFine += g * float64(s.TouchBps) / 10000
		}
	}
	return d
}

// ---------- The registry ----------

type intelFact struct {
	Label string `json:"label"`
	Value string `json:"value"`
}

// IntelModel is one entry of the report.
type IntelModel struct {
	ID       string      `json:"id"`
	Name     string      `json:"name"`
	Covers   []string    `json:"covers"`  // the names on the business's list this entry answers
	Reads    string      `json:"reads"`   // the data it reads
	Answers  string      `json:"answers"` // the question it answers
	Status   string      `json:"status"`  // active, waiting, never or failed
	Need     []string    `json:"need,omitempty"`
	Progress float64     `json:"progress"` // 0–1: how far the books are towards its gate
	Summary  string      `json:"summary,omitempty"`
	Facts    []intelFact `json:"facts,omitempty"`
	Result   any         `json:"result,omitempty"`
	Ms       int64       `json:"ms"`
}

type intelNeed struct {
	label      string
	have, need float64
}

type intelSpec struct {
	id, name       string
	covers         []string
	reads, answers string
	never          string // set: the model never applies to these books, and why
	gate           func(d *intelData) []intelNeed
	run            func(d *intelData) (summary string, facts []intelFact, result any, err error)
	anyGate        bool // the gate's needs are alternatives: one met is enough
}

func needs(n ...intelNeed) []intelNeed { return n }
func have(label string, h, n float64) intelNeed {
	return intelNeed{label: label, have: h, need: n}
}

// openGate says whether a model may run, what it still needs, and how far along the books are.
func openGate(list []intelNeed, any bool) (bool, []string, float64) {
	var missing []string
	prog, best, met := 1.0, 0.0, false
	for _, n := range list {
		p := 1.0
		if n.need > 0 {
			p = math.Min(1, n.have/n.need)
		}
		prog = math.Min(prog, p)
		best = math.Max(best, p)
		if n.have >= n.need {
			met = true
			continue
		}
		missing = append(missing, fmt.Sprintf("%s: %s of %s", n.label, num(n.have, 0), num(n.need, 0)))
	}
	if any {
		return met, missing, quant.Round(best, 3)
	}
	return len(missing) == 0, missing, quant.Round(prog, 3)
}

func (d *intelData) rateSpan() float64 {
	if len(d.rates) < 2 {
		return 0
	}
	return float64(d.rates[len(d.rates)-1].Day - d.rates[0].Day)
}

func (d *intelData) days() float64      { return float64(len(d.amount)) }
func (d *intelData) sold() float64      { return float64(d.saleDays) }
func (d *intelData) billCount() float64 { return quant.Sum(d.bills) }

// activeKeys are the product (or group) keys with at least minWeeks weeks of sales, the busiest first, up to top.
func activeKeys(weeks map[string][]float64, minWeeks, top int) []string {
	type kv struct {
		k    string
		tot  float64
		seen int
	}
	var list []kv
	for k, w := range weeks {
		var s float64
		var c int
		for _, v := range w {
			if v > 0 {
				s += v
				c++
			}
		}
		if c >= minWeeks {
			list = append(list, kv{k, s, c})
		}
	}
	slices.SortFunc(list, func(a, b kv) int {
		if c := cmp.Compare(b.tot, a.tot); c != 0 {
			return c
		}
		return strings.Compare(a.k, b.k)
	})
	var out []string
	for _, e := range list[:min(top, len(list))] {
		out = append(out, e.k)
	}
	return out
}

func (d *intelData) gbm() quant.GBMFit { return quant.FitGBM(d.rates) }

// stockValue is the stock's fine at the latest rate, in rupees.
func (d *intelData) stockValue() float64 {
	if len(d.rates) == 0 {
		return 0
	}
	return d.stockFine * d.rates[len(d.rates)-1].Value
}

func log1pAll(xs []float64) []float64 {
	out := make([]float64, len(xs))
	for i, v := range xs {
		out[i] = math.Log1p(math.Max(0, v))
	}
	return out
}

// relCov is the covariance of series each divided by its own mean, so items of any size compare, with a small
// ridge so it stays invertible over few weeks.
func relCov(series [][]float64) [][]float64 {
	k := len(series)
	rel := make([][]float64, k)
	for i, s := range series {
		m := math.Max(quant.Mean(s), 1e-9)
		rel[i] = make([]float64, len(s))
		for t, v := range s {
			rel[i][t] = v / m
		}
	}
	cov := quant.Zeros(k, k)
	var tr float64
	for i := range k {
		for j := range k {
			mi, mj := quant.Mean(rel[i]), quant.Mean(rel[j])
			var s float64
			for t := range rel[i] {
				s += (rel[i][t] - mi) * (rel[j][t] - mj)
			}
			cov[i][j] = s / float64(max(1, len(rel[i])-1))
		}
		tr += cov[i][i]
	}
	for i := range k {
		cov[i][i] += 1e-3*tr/float64(k) + 1e-9
	}
	return cov
}

var intelSpecs = []intelSpec{
	{
		id: "entropy", name: "Shannon entropy and index of coincidence", covers: []string{"Shannon Entropy & Index of Coincidence"},
		reads:   "Bill lines by product, spend by customer, bills by weekday and payment methods (last year)",
		answers: "How spread out or concentrated is the business: how many products and customers really carry it?",
		gate: func(d *intelData) []intelNeed {
			return needs(have("product lines sold in a year", float64(d.saleLines), 10))
		},
		run: func(d *intelData) (string, []intelFact, any, error) {
			products, customers, weekdays, methods := map[string]float64{}, map[string]float64{}, map[string]float64{}, map[string]float64{}
			cut := d.b.today - 365
			for _, r := range d.b.bills {
				day, ok := dayNumber(r.Date)
				if !ok || day <= cut || saleSign(r) <= 0 {
					continue
				}
				weekdays[weekdayNames[weekdayOfDay(day)]]++
				for _, l := range r.Lines {
					key := cmp.Or(l.ProductID, "d:"+strings.ToLower(l.Description))
					products[d.names[key]]++
				}
				if k, name, _ := d.b.partyKey(r); k != "" {
					customers[name+" "+k[len(k)-min(4, len(k)):]] += float64(r.AmountPaise) / 100
				}
				for _, p := range r.Pays {
					for _, part := range p.Parts {
						methods[cmp.Or(part.Method, part.Mode)]++
					}
				}
			}
			for _, p := range d.receipts {
				for _, part := range p.Parts {
					methods[cmp.Or(part.Method, part.Mode)]++
				}
			}
			out := map[string]quant.Diversity{"products": quant.DiversityOf(products, true), "customers": quant.DiversityOf(customers, false), "weekdays": quant.DiversityOf(weekdays, true), "methods": quant.DiversityOf(methods, true)}
			p, c := out["products"], out["customers"]
			s := fmt.Sprintf("Sales spread like %s equally selling products out of %d sold (evenness %s).", num(p.Effective, 1), p.K, num(p.Evenness, 2))
			facts := []intelFact{{"Products, effective", num(p.Effective, 1) + " of " + strconv.Itoa(p.K)}, {"Product IoC vs even", num(p.IoC, 3) + " vs " + num(p.IoCRandom, 3)}}
			if c.K > 0 {
				s += fmt.Sprintf(" The top customer holds %s of spend; two random rupees come from the same customer %s of the time (%s for an even spread).", pctText(c.TopShare), pctText(c.IoC), pctText(c.IoCRandom))
				facts = append(facts, intelFact{"Top customer's share", pctText(c.TopShare)}, intelFact{"Customers, effective", num(c.Effective, 1) + " of " + strconv.Itoa(c.K)})
			}
			if w := out["weekdays"]; w.K > 0 {
				facts = append(facts, intelFact{"Weekday evenness", num(w.Evenness, 2)})
			}
			return s, facts, out, nil
		},
	},
	{
		id: "fourier", name: "Fourier transform (periodogram)", covers: []string{"Fourier & Wavelet Transforms"},
		reads:   "Daily sales (₹), up to two years",
		answers: "Do sales repeat on a cycle — weekly, fortnightly, monthly — and is it real or noise (Fisher's g test)?",
		gate: func(d *intelData) []intelNeed {
			return needs(have("days of history", d.days(), 28), have("days with a sale", d.sold(), 8))
		},
		run: func(d *intelData) (string, []intelFact, any, error) {
			s := quant.Spectral(d.amount, 3)
			c := s.Cycles[0]
			verdict := "not distinguishable from noise"
			if s.P < 0.05 {
				verdict = "a real cycle"
			}
			return fmt.Sprintf("The strongest cycle repeats every %s days and carries %s of the day-to-day variation: %s (p = %s).", num(c.Period, 1), pctText(c.Share), verdict, num(s.P, 3)),
				[]intelFact{{"Strongest period", num(c.Period, 1) + " days"}, {"Its share", pctText(c.Share)}, {"Fisher's g p-value", num(s.P, 4)}}, s, nil
		},
	},
	{
		id: "wavelet", name: "Wavelet transform (Haar MODWT)", covers: []string{"Fourier & Wavelet Transforms"},
		reads:   "Daily sales (₹)",
		answers: "At which time scale do sales move — day to day, weekly or monthly — and where is the smoothed trend heading?",
		gate: func(d *intelData) []intelNeed {
			return needs(have("days of history", d.days(), 32), have("days with a sale", d.sold(), 8))
		},
		run: func(d *intelData) (string, []intelFact, any, error) {
			w := quant.HaarMODWT(d.amount, 5)
			top := w.Levels[0]
			for _, l := range w.Levels {
				if l.Share > top.Share {
					top = l
				}
			}
			var facts []intelFact
			for _, l := range w.Levels {
				facts = append(facts, intelFact{fmt.Sprintf("Changes over %d day%s", l.Scale, map[bool]string{true: "", false: "s"}[l.Scale == 1]), pctText(l.Share)})
			}
			dir := "flat"
			if w.TrendChange > 0.05 {
				dir = "rising"
			} else if w.TrendChange < -0.05 {
				dir = "falling"
			}
			return fmt.Sprintf("Most of the movement (%s) is over %d-day spans; the smoothed trend is %s (%s).", pctText(top.Share), top.Scale, dir, pctText(w.TrendChange)), facts, w, nil
		},
	},
	{
		id: "kalman", name: "Kalman filter (local linear trend)", covers: []string{"Kalman & Particle Filters"},
		reads:   "Daily sales (₹); fine-rate readings on the days a bill or fine cut had one",
		answers: "What is the true daily sales level under the noise, which way is it sloping, and what is the fine rate today?",
		gate: func(d *intelData) []intelNeed {
			return needs(have("days of history", d.days(), 14), have("days with a sale", d.sold(), 5))
		},
		run: func(d *intelData) (string, []intelFact, any, error) {
			k := quant.Kalman(d.amount, 30, true)
			res := map[string]any{"sales": k}
			dir := "flat"
			if math.Abs(k.Slope) > 2*k.SlopeSE {
				dir = map[bool]string{true: "rising", false: "falling"}[k.Slope > 0]
			}
			facts := []intelFact{{"Sales level a day", inr(k.Level)}, {"Slope a day", inr(k.Slope) + " ± " + inr(k.SlopeSE)}, {"Next 30 days", inr(k.Sum) + " ± " + inr(1.2816*k.SumSE)}}
			s := fmt.Sprintf("Underlying sales are about %s a day and %s; the next 30 days come to about %s (80%%: %s – %s).", inr(k.Level), dir, inr(k.Sum), inr(math.Max(0, k.Sum-1.2816*k.SumSE)), inr(k.Sum+1.2816*k.SumSE))
			if len(d.rates) >= 3 {
				first := d.rates[0].Day
				y := make([]float64, d.b.today-first+1)
				for i := range y {
					y[i] = math.NaN()
				}
				for _, o := range d.rates {
					y[o.Day-first] = o.Value
				}
				r := quant.Kalman(y, 7, false)
				res["rate"] = r
				facts = append(facts, intelFact{"Fine rate today (filtered)", inr(r.Level) + " ± " + inr(r.NextSE) + " a gram"})
				s += fmt.Sprintf(" The fine rate filtered to today is %s a gram.", inr(r.Level))
			}
			return s, facts, res, nil
		},
	},
	{
		id: "particle", name: "Particle filter (Poisson bills a day)", covers: []string{"Kalman & Particle Filters"},
		reads:   "Sale bills a day",
		answers: "How many bills a day is the shop making right now, and is the pace rising — read as counts, not as a bell curve?",
		gate: func(d *intelData) []intelNeed {
			return needs(have("days of history", d.days(), 14), have("bills", d.billCount(), 5))
		},
		run: func(d *intelData) (string, []intelFact, any, error) {
			p := quant.Particle(d.bills, 21)
			return fmt.Sprintf("About %s bills a day now (90%%: %s – %s), against %s two weeks ago; %s of the filter's particles sit above that.", num(p.Rate, 2), num(p.Low, 2), num(p.High, 2), num(p.Before, 2), pctText(p.RisingP)),
				[]intelFact{{"Bills a day now", num(p.Rate, 2)}, {"Two weeks ago", num(p.Before, 2)}, {"Chance it is higher", pctText(p.RisingP)}}, p, nil
		},
	},
	{
		id: "arima", name: "ARIMA / SARIMA", covers: []string{"ARIMA / SARIMA"},
		reads:   "Daily sales (₹)",
		answers: "What will the next 30 days bring, from the series' own autocorrelation and weekly season (order picked by AIC), and does it beat repeating last week?",
		gate: func(d *intelData) []intelNeed {
			return needs(have("days of history", d.days(), 56), have("days with a sale", d.sold(), 20))
		},
		run: func(d *intelData) (string, []intelFact, any, error) {
			f, err := quant.Arima(d.amount, 7, 30)
			if err != nil {
				return "", nil, nil, err
			}
			res := map[string]any{"fit": f}
			facts := []intelFact{{"Model (AIC)", f.Order}, {"Next 30 days", inr(f.Sum)}, {"80% interval", inr(math.Max(0, f.SumLow)) + " – " + inr(f.SumHigh)}, {"Residuals white (Ljung–Box p)", num(f.LjungP, 3)}}
			s := fmt.Sprintf("%s forecasts %s over the next 30 days (80%%: %s – %s).", f.Order, inr(f.Sum), inr(math.Max(0, f.SumLow)), inr(f.SumHigh))
			if len(d.amount) >= 84 {
				n := len(d.amount)
				if fc, err := f.Refit(d.amount[:n-28], 28); err == nil {
					skill, mae, maeN := quant.Skill(d.amount[n-28:], fc, quant.SeasonalNaive(d.amount[:n-28], 7, 28))
					res["backtest"] = map[string]float64{"skill": skill, "mae": mae, "maeNaive": maeN}
					facts = append(facts, intelFact{"Skill over last week's repeat", pctText(skill)})
					s += fmt.Sprintf(" On the last 28 days it was %s %s than repeating the week before.", pctText(math.Abs(skill)), map[bool]string{true: "better", false: "worse"}[skill >= 0])
				}
			}
			return s, facts, res, nil
		},
	},
	{
		id: "garch", name: "GARCH, EGARCH and GJR-GARCH", covers: []string{"GARCH Family (GARCH, EGARCH, GJR-GARCH)"},
		reads:   "Day-to-day changes of the fine rate (readings no more than a week apart)",
		answers: "How volatile is the metal price now, do calm and wild spells cluster, do falls shake it more than rises, and what could the stock lose?",
		gate: func(d *intelData) []intelNeed {
			r, _ := quant.Returns(d.rates, 7)
			return needs(have("fine-rate changes", float64(len(r)), 100))
		},
		run: func(d *intelData) (string, []intelFact, any, error) {
			r, _ := quant.Returns(d.rates, 7)
			g := quant.Garch(r)
			v := d.stockValue()
			facts := []intelFact{{"Model (AIC)", g.Best.Name}, {"Daily volatility", num(g.DailyVol*100, 2) + "%"}, {"A year", num(g.AnnualVol*100, 1) + "%"}, {"Shock half-life", num(g.HalfLife, 1) + " days"}, {"Volatility clusters (ARCH-LM p)", num(g.ArchLMP, 3)}}
			s := fmt.Sprintf("%s fits best: the fine rate moves about %s%% a day (%s%% a year); a shock to volatility halves in %s days.", g.Best.Name, num(g.DailyVol*100, 2), num(g.AnnualVol*100, 1), num(g.HalfLife, 1))
			if g.Leverage {
				s += " Falls raise volatility more than rises."
			}
			if v > 0 {
				facts = append(facts, intelFact{"Stock at risk, 1 day (95%)", inr(1.6449 * g.DailyVol * v)}, intelFact{"30 days (95%)", inr(1.6449 * g.Vol30 * v)})
				s += fmt.Sprintf(" On %s of stock, a bad day (1 in 20) costs %s.", inr(v), inr(1.6449*g.DailyVol*v))
			}
			return s, facts, g, nil
		},
	},
	{
		id: "sde", name: "Stochastic differential equations (GBM, Ornstein–Uhlenbeck) with Itô's calculus", covers: []string{"Stochastic Differential Equations (SDEs) & Itô's Calculus"},
		reads:   "Fine-rate readings (geometric Brownian motion); daily sales (Ornstein–Uhlenbeck)",
		answers: "Where is the fine rate likely to be in 30 days, and how fast does a busy or slow spell of sales fade?",
		anyGate: true,
		gate: func(d *intelData) []intelNeed {
			return needs(have("fine-rate readings", float64(len(d.rates)), 20), have("days of sales history", d.days(), 30))
		},
		run: func(d *intelData) (string, []intelFact, any, error) {
			res := map[string]any{}
			var s []string
			var facts []intelFact
			if len(d.rates) >= 20 && d.rateSpan() >= 14 {
				g := d.gbm()
				res["gbm"] = g
				s = append(s, fmt.Sprintf("The fine rate drifts %s a year at %s volatility (Itô's correction σ²/2 = %s); in 30 days it is likely %s – %s a gram, median %s.", pctText(g.Mu), pctText(g.Sigma), num(g.ItoTerm*100, 2)+"%", inr(g.Low30), inr(g.High30), inr(g.Median30)))
				facts = append(facts, intelFact{"Rate drift a year", pctText(g.Mu) + " ± " + pctText(g.MuSE)}, intelFact{"Volatility a year", pctText(g.Sigma)}, intelFact{"Rate in 30 days (90%)", inr(g.Low30) + " – " + inr(g.High30)})
			}
			if len(d.amount) >= 30 {
				o := quant.FitOU(d.amount)
				res["ou"] = o
				if o.Reverts {
					s = append(s, fmt.Sprintf("Daily sales pull back to about %s a day; a busy or slow spell fades by half in %s days.", inr(o.Mu), num(o.HalfLife, 1)))
					facts = append(facts, intelFact{"Sales' long-run level", inr(o.Mu)}, intelFact{"Spell half-life", num(o.HalfLife, 1) + " days"})
				} else {
					s = append(s, "Daily sales carry no memory from one day to the next.")
				}
			}
			if len(s) == 0 {
				return "", nil, nil, fmt.Errorf("the fine-rate readings span under two weeks")
			}
			return strings.Join(s, " "), facts, res, nil
		},
	},
	{
		id: "montecarlo", name: "Monte Carlo and quasi-Monte Carlo simulation", covers: []string{"Monte Carlo & Quasi-Monte Carlo Simulations"},
		reads:   "Daily sales (block bootstrap of whole weeks); fine rate and stock (price paths)",
		answers: "What range of sales could the next 30 days bring, and what could the stock lose if the price moves?",
		gate: func(d *intelData) []intelNeed {
			return needs(have("days of history", d.days(), 28), have("days with a sale", d.sold(), 8))
		},
		run: func(d *intelData) (string, []intelFact, any, error) {
			y := d.amount[max(0, len(d.amount)-364):]
			p10, p50, p90, beat := quant.Bootstrap30(y, 30, 4000, 31)
			res := map[string]any{"sales": map[string]float64{"p10": p10, "p50": p50, "p90": p90, "beatLast30": beat}}
			facts := []intelFact{{"Next 30 days, median", inr(p50)}, {"10% – 90%", inr(p10) + " – " + inr(p90)}, {"Chance to beat the last 30", pctText(beat)}}
			s := fmt.Sprintf("Across 4,000 simulated months the next 30 days bring %s – %s (median %s), with a %s chance of beating the last 30.", inr(p10), inr(p90), inr(p50), pctText(beat))
			if v := d.stockValue(); v > 0 && len(d.rates) >= 20 && d.rateSpan() >= 14 {
				g := d.gbm()
				va := quant.StockVaR(v, g.LogDrift/365, g.Sigma/math.Sqrt(365), 30, 16000, 32)
				res["stock"] = va
				facts = append(facts, intelFact{"Stock 30-day VaR (95%)", inr(va.VaR95)}, intelFact{"Expected shortfall", inr(va.CVaR95)}, intelFact{"QMC error vs MC", num(va.QMCGain, 1) + "× smaller"})
				s += fmt.Sprintf(" The stock (%s) loses more than %s in 30 days 1 time in 20; quasi-Monte Carlo pins the expected value %s× more precisely than plain sampling.", inr(v), inr(va.VaR95), num(va.QMCGain, 1))
			}
			return s, facts, res, nil
		},
	},
	{
		id: "hmm", name: "Hidden Markov model (Baum–Welch fit, Viterbi path)", covers: []string{"Hidden Markov Models (HMM)", "Baum-Welch & Viterbi Algorithms"},
		reads:   "Daily sales (log ₹)",
		answers: "Which hidden regime is the shop in — quiet, normal or busy — how long do regimes last, and what is likely tomorrow?",
		gate: func(d *intelData) []intelNeed {
			return needs(have("days of history", d.days(), 60), have("days with a sale", d.sold(), 20))
		},
		run: func(d *intelData) (string, []intelFact, any, error) {
			h := quant.HMM(log1pAll(d.amount), math.Expm1)
			if h.K == 0 {
				return "", nil, nil, fmt.Errorf("no fit")
			}
			label := []string{"quiet", "normal", "busy"}
			if h.K == 2 {
				label = []string{"quiet", "busy"}
			}
			var facts []intelFact
			for i := range h.K {
				facts = append(facts, intelFact{strings.ToUpper(label[i][:1]) + label[i][1:] + " regime", fmt.Sprintf("typical %s a day, lasts %s days, %s of days", inr(h.Means[i]), num(h.Duration[i], 1), pctText(h.Share[i]))})
			}
			facts = append(facts, intelFact{"Tomorrow busy", pctText(h.Next[h.K-1])})
			return fmt.Sprintf("Sales switch between %d regimes. The shop has been %s for %d day%s (Viterbi); tomorrow is %s likely to be %s.", h.K, label[h.Now], h.RunDays, map[bool]string{true: "", false: "s"}[h.RunDays == 1], pctText(h.Next[h.K-1]), label[h.K-1]), facts, h, nil
		},
	},
	{
		id: "gbdt", name: "Gradient-boosted decision trees", covers: []string{"Gradient Boosted Decision Trees (XGBoost, LightGBM, CatBoost)"},
		reads:   "Each customer's history as of past dates (recency, frequency, spend, gaps), labelled by whether they bought in the next 30 days",
		answers: "Which customers will buy in the next 30 days? Trained on the past, tested on later dates it never saw.",
		gate: func(d *intelData) []intelNeed {
			x, y, _ := d.snapshots()
			pos := quant.Sum(y)
			return needs(have("days of history", d.days(), 120), have("labelled snapshots", float64(len(x)), 150), have("snapshots that bought", pos, 15), have("snapshots that did not", float64(len(y))-pos, 15))
		},
		run: func(d *intelData) (string, []intelFact, any, error) {
			x, y, cuts := d.snapshots()
			split := cuts[len(cuts)*3/4]
			var xtr, xte [][]float64
			var ytr, yte []float64
			for i := range x {
				if x[i][len(x[i])-1] < float64(split) {
					xtr, ytr = append(xtr, x[i][:len(x[i])-1]), append(ytr, y[i])
				} else {
					xte, yte = append(xte, x[i][:len(x[i])-1]), append(yte, y[i])
				}
			}
			auc := 0.5
			if len(xtr) > 20 && len(xte) > 5 {
				m := quant.FitGBDT(xtr, ytr, 60, 3, 0.15)
				sc := make([]float64, len(xte))
				for i := range xte {
					sc[i] = m.Prob(xte[i])
				}
				auc = quant.AUC(sc, yte)
			}
			all := make([][]float64, len(x))
			for i := range x {
				all[i] = x[i][:len(x[i])-1]
			}
			m := quant.FitGBDT(all, y, 60, 3, 0.15)
			type pick struct {
				name string
				p    float64
			}
			var picks []pick
			for _, p := range d.parties {
				if f, ok := partyFeatures(p.days, p.amounts, d.end); ok {
					picks = append(picks, pick{p.name, m.Prob(f)})
				}
			}
			slices.SortFunc(picks, func(a, b pick) int { return cmp.Compare(b.p, a.p) })
			var top []map[string]any
			var names []string
			for _, p := range picks[:min(10, len(picks))] {
				top = append(top, map[string]any{"name": p.name, "chance": quant.Round(p.p, 3)})
				names = append(names, fmt.Sprintf("%s (%s)", p.name, pctText(p.p)))
			}
			feat := []string{"days since last bill", "bills in a year", "bills in 90 days", "change in 90-day bills", "log of average bill", "days a customer", "usual gap", "days since last over usual gap"}
			best := 0
			for i, g := range m.Gain {
				if g > m.Gain[best] {
					best = i
				}
			}
			facts := []intelFact{{"Test AUC (later dates)", num(auc, 3)}, {"Base rate", pctText(quant.Mean(y))}, {"Strongest signal", feat[best]}}
			s := fmt.Sprintf("Ranks customers with AUC %s on dates it was not trained on (0.5 is a coin toss). Most likely to buy in 30 days: %s.", num(auc, 2), strings.Join(names[:min(3, len(names))], ", "))
			return s, facts, map[string]any{"auc": quant.Round(auc, 4), "snapshots": len(x), "top": top, "gain": m.Gain, "features": feat}, nil
		},
	},
	{
		id: "rl", name: "Reinforcement learning (Q-learning stock policy)", covers: []string{"Deep Reinforcement Learning (PPO, DQN)"},
		reads:   "Each top product's weekly sales, as a simulator of demand",
		answers: "How much of each product should be ordered at each stock level to balance holding cost against lost sales? Learned by trial in a simulator, checked against the textbook base-stock rule.",
		gate: func(d *intelData) []intelNeed {
			return needs(have("weeks of history", float64(d.weeks), 12), have("products with 6+ weeks of sales", float64(len(activeKeys(d.productWeeks, 6, 99))), 1))
		},
		run: func(d *intelData) (string, []intelFact, any, error) {
			var out []map[string]any
			var facts []intelFact
			var better int
			keys := activeKeys(d.productWeeks, 6, 5)
			for i, k := range keys {
				p := quant.LearnStock(d.productWeeks[k], 9, 2, uint64(41+i))
				if p.Unit == 0 {
					continue
				}
				if p.Better {
					better++
				}
				out = append(out, map[string]any{"product": d.names[k], "policy": p})
				facts = append(facts, intelFact{d.names[k], fmt.Sprintf("order up to %s when under %s; serves %s of demand", d.wt(p.OrderUpTo), d.wt(p.ReorderAt+p.Unit), pctText(p.FillRate))})
			}
			if len(out) == 0 {
				return "", nil, nil, fmt.Errorf("no product had a usable week")
			}
			return fmt.Sprintf("Learned weekly order rules for %d products (costs: a lost sale 9× a week's holding, an order 2×); %d match or beat the base-stock rule in simulation. PPO and DQN's network are not needed: one stock level is a small table, which tabular Q-learning solves exactly.", len(out), better), facts, out, nil
		},
	},
	{
		id: "lstm", name: "LSTM network", covers: []string{"Transformers & Long Short-Term Memory Networks (LSTM)"},
		reads:   "Daily sales (₹) over a 14-day window with the weekday",
		answers: "Can a recurrent network forecast sales better than repeating last week? Trained on all but the last 28 days and scored on them.",
		gate: func(d *intelData) []intelNeed {
			return needs(have("days of history", d.days(), 365), have("days with a sale", d.sold(), 120))
		},
		run: func(d *intelData) (string, []intelFact, any, error) { return d.neural("LSTM") },
	},
	{
		id: "transformer", name: "Transformer (self-attention)", covers: []string{"Transformers & Long Short-Term Memory Networks (LSTM)"},
		reads:   "Daily sales (₹) over a 14-day window with the weekday",
		answers: "Can attention over the last two weeks forecast sales better than repeating last week? Trained on all but the last 28 days and scored on them.",
		gate: func(d *intelData) []intelNeed {
			return needs(have("days of history", d.days(), 365), have("days with a sale", d.sold(), 120))
		},
		run: func(d *intelData) (string, []intelFact, any, error) { return d.neural("Transformer") },
	},
	{
		id: "coint", name: "Cointegration and vector error correction (VECM)", covers: []string{"Cointegration & Vector Error Correction Models (VECM)"},
		reads:   "Weekly grams sold of the top product groups",
		answers: "Do two product groups share a long-run link, so that when one runs ahead the other catches up — and which one leads?",
		gate: func(d *intelData) []intelNeed {
			return needs(have("weeks of history", float64(d.weeks), 26), have("groups with 8+ weeks of sales", float64(len(activeKeys(d.groupWeeks, 8, 99))), 2))
		},
		run: func(d *intelData) (string, []intelFact, any, error) {
			keys := activeKeys(d.groupWeeks, 8, 5)
			var pairs []map[string]any
			var facts []intelFact
			var linked []string
			for i := range keys {
				for j := i + 1; j < len(keys); j++ {
					p := quant.Coint(log1pAll(d.groupWeeks[keys[i]]), log1pAll(d.groupWeeks[keys[j]]))
					pairs = append(pairs, map[string]any{"a": keys[i], "b": keys[j], "test": p})
					if p.Cointegrate {
						lead := ""
						switch p.Leader {
						case "a":
							lead = keys[i] + " leads"
						case "b":
							lead = keys[j] + " leads"
						}
						linked = append(linked, keys[i]+" & "+keys[j])
						facts = append(facts, intelFact{keys[i] + " & " + keys[j], strings.TrimPrefix(fmt.Sprintf("%s; a gap halves in %s weeks", lead, num(p.HalfLife, 1)), "; ")})
					}
				}
			}
			if len(linked) == 0 {
				return fmt.Sprintf("Tested %d pairs of groups: none share a long-run link (Engle–Granger at 5%%); each group moves on its own, or the weeks are still too few to tell.", len(pairs)), nil, pairs, nil
			}
			return fmt.Sprintf("%d of %d group pairs are cointegrated: %s. When one runs ahead, expect the other to follow.", len(linked), len(pairs), strings.Join(linked, ", ")), facts, pairs, nil
		},
	},
	{
		id: "pca", name: "Principal component analysis", covers: []string{"Principal Component Analysis (PCA)"},
		reads:   "Weekly grams sold of the top 15 products",
		answers: "How many independent forces drive product sales, and which products move together?",
		gate: func(d *intelData) []intelNeed {
			return needs(have("weeks of history", float64(d.weeks), 8), have("products sold in 2+ weeks", float64(len(activeKeys(d.productWeeks, 2, 99))), 3))
		},
		run: func(d *intelData) (string, []intelFact, any, error) {
			keys := activeKeys(d.productWeeks, 2, 15)
			x := quant.Zeros(d.weeks, len(keys))
			for j, k := range keys {
				for i, v := range log1pAll(d.productWeeks[k]) {
					x[i][j] = v
				}
			}
			p := quant.PCA(x, 3)
			if len(p.Components) == 0 {
				return "", nil, nil, fmt.Errorf("no product varied")
			}
			top := func(c quant.Component, n int) []string {
				idx := make([]int, len(keys))
				for i := range idx {
					idx[i] = i
				}
				slices.SortFunc(idx, func(a, b int) int { return cmp.Compare(math.Abs(c.Loadings[b]), math.Abs(c.Loadings[a])) })
				var out []string
				for _, i := range idx[:min(n, len(idx))] {
					out = append(out, d.names[keys[i]])
				}
				return out
			}
			var facts []intelFact
			var comps []map[string]any
			for i, c := range p.Components {
				facts = append(facts, intelFact{fmt.Sprintf("Component %d", i+1), fmt.Sprintf("%s of variation: %s", pctText(c.Explained), strings.Join(top(c, 3), ", "))})
				load := map[string]float64{}
				for j, k := range keys {
					load[d.names[k]] = c.Loadings[j]
				}
				comps = append(comps, map[string]any{"explained": c.Explained, "loadings": load})
			}
			return fmt.Sprintf("%d independent drivers (eigenvalue > 1) behind %d products; the first explains %s and moves %s together.", p.Kaiser, p.Columns, pctText(p.Components[0].Explained), strings.Join(top(p.Components[0], 3), ", ")), facts, map[string]any{"kaiser": p.Kaiser, "components": comps}, nil
		},
	},
	{
		id: "hrp", name: "Hierarchical risk parity", covers: []string{"Black-Litterman & Hierarchical Risk Parity (HRP)"},
		reads:   "Weekly grams sold by product group (relative to each group's average)",
		answers: "How should a stock budget be split across groups so that no one cluster of similar-moving groups carries the demand risk?",
		gate: func(d *intelData) []intelNeed {
			return needs(have("weeks of history", float64(d.weeks), 12), have("groups with 4+ weeks of sales", float64(len(activeKeys(d.groupWeeks, 4, 99))), 3))
		},
		run: func(d *intelData) (string, []intelFact, any, error) {
			keys := activeKeys(d.groupWeeks, 4, 8)
			series := make([][]float64, len(keys))
			for i, k := range keys {
				series[i] = d.groupWeeks[k]
			}
			h := quant.HRP(relCov(series))
			w := map[string]float64{}
			var facts []intelFact
			for _, i := range h.Order {
				w[keys[i]] = h.Weights[i]
				facts = append(facts, intelFact{keys[i], pctText(h.Weights[i])})
			}
			return fmt.Sprintf("A risk-balanced split of the stock budget over %d groups (steadier demand gets more): %s.", len(keys), joinFacts(facts, 4)), facts, map[string]any{"weights": w}, nil
		},
	},
	{
		id: "black_litterman", name: "Black–Litterman stock mix", covers: []string{"Black-Litterman & Hierarchical Risk Parity (HRP)"},
		reads:   "Stock held by group (the prior) and the last 90 days' sales by group (the view), with weekly sales for the risk",
		answers: "What stock mix blends what you hold with what sells, trusting the sales view as far as its weeks of evidence allow?",
		gate: func(d *intelData) []intelNeed {
			var stocked float64
			for _, v := range d.groupStock {
				if v > 0 {
					stocked++
				}
			}
			return needs(have("weeks of history", float64(d.weeks), 8), have("groups selling", float64(len(activeKeys(d.groupWeeks, 1, 99))), 3), have("groups in stock", stocked, 1))
		},
		run: func(d *intelData) (string, []intelFact, any, error) {
			keys := activeKeys(d.groupWeeks, 1, 6)
			var series [][]float64
			prior, view, conf := make([]float64, len(keys)), make([]float64, len(keys)), make([]float64, len(keys))
			var ps, vs float64
			for i, k := range keys {
				w := d.groupWeeks[k]
				series = append(series, w)
				prior[i] = d.groupStock[k]
				for _, v := range w[max(0, len(w)-13):] {
					view[i] += math.Max(0, v)
				}
				var seen float64
				for _, v := range w {
					if v > 0 {
						seen++
					}
				}
				conf[i] = math.Min(1, seen/12)
				ps += prior[i]
				vs += view[i]
			}
			if ps == 0 || vs == 0 {
				return "", nil, nil, fmt.Errorf("no stock or no recent sales in these groups")
			}
			for i := range keys {
				prior[i] /= ps
				view[i] /= vs
			}
			bl, ok := quant.BlackLitterman(relCov(series), prior, view, conf)
			if !ok {
				return "", nil, nil, fmt.Errorf("the risk matrix could not be inverted")
			}
			var facts []intelFact
			type mv struct {
				k     string
				grams float64
			}
			var moves []mv
			for i, k := range keys {
				g := (bl.Posterior[i] - prior[i]) * ps
				moves = append(moves, mv{k, g})
				facts = append(facts, intelFact{k, fmt.Sprintf("hold %s, sells %s, target %s (%s%s)", pctText(prior[i]), pctText(view[i]), pctText(bl.Posterior[i]), map[bool]string{true: "+", false: "−"}[g >= 0], d.wt(math.Abs(g)))})
			}
			slices.SortFunc(moves, func(a, b mv) int { return cmp.Compare(math.Abs(b.grams), math.Abs(a.grams)) })
			s := fmt.Sprintf("Biggest shift for the same total stock: %s %s of %s", map[bool]string{true: "add", false: "cut"}[moves[0].grams >= 0], d.wt(math.Abs(moves[0].grams)), moves[0].k)
			if len(moves) > 1 {
				s += fmt.Sprintf(", %s %s of %s", map[bool]string{true: "add", false: "cut"}[moves[1].grams >= 0], d.wt(math.Abs(moves[1].grams)), moves[1].k)
			}
			return s + ".", facts, map[string]any{"groups": keys, "fit": bl}, nil
		},
	},
	{
		id: "kelly", name: "Kelly criterion (metal versus cash)", covers: []string{"Kelly Criterion"},
		reads:   "The fine rate's drift and volatility (geometric Brownian motion) against a 6.5% safe rate",
		answers: "Does holding metal beyond what trade needs grow capital faster than cash, and what share would the growth-optimal (Kelly) rule hold?",
		gate: func(d *intelData) []intelNeed {
			return needs(have("fine-rate readings", float64(len(d.rates)), 60), have("days the readings span", d.rateSpan(), 90))
		},
		run: func(d *intelData) (string, []intelFact, any, error) {
			g := d.gbm()
			k := quant.Kelly(g.Mu, g.Sigma, 0.065, g.MuSE)
			facts := []intelFact{{"Edge over cash a year", pctText(k.Edge)}, {"Full Kelly", pctText(k.Full)}, {"Half Kelly", pctText(k.Half)}, {"Edge certain (2 SE)", map[bool]string{true: "yes", false: "no"}[k.Sure]}}
			if !k.Sure {
				return fmt.Sprintf("The metal's edge over cash (%s a year) is within its own noise (± %s): the Kelly rule says hold only the metal trade needs.", pctText(k.Edge), pctText(2*g.MuSE)), facts, map[string]any{"kelly": k, "gbm": g}, nil
			}
			return fmt.Sprintf("Metal beats cash by %s a year at %s volatility: Kelly would put %s of spare capital in metal; half Kelly (%s) keeps most of the growth with half the swings.", pctText(k.Edge), pctText(g.Sigma), pctText(quant.Clamp(k.Full, -1, 3)), pctText(quant.Clamp(k.Half, -1, 3))), facts, map[string]any{"kelly": k, "gbm": g}, nil
		},
	},
	{
		id: "mcmc", name: "Markov chain Monte Carlo (Metropolis–Hastings)", covers: []string{"Markov Chain Monte Carlo (MCMC) / Metropolis-Hastings"},
		reads:   "Days from each credit bill to its payment (counter sales paid the same day left out); open bills count as still waiting (censored)",
		answers: "How long do customers take to pay, how sure is that, and what will the open bills bring in over the next 30 days?",
		gate: func(d *intelData) []intelNeed {
			return needs(have("paid bills with a payment date", float64(d.paidObs), 5))
		},
		run: func(d *intelData) (string, []intelFact, any, error) {
			p := quant.PayTimes(d.payObs, 51)
			facts := []intelFact{{"Median days to pay", num(p.Median, 1) + " (90%: " + num(p.MedianLow, 1) + " – " + num(p.MedianHigh, 1) + ")"}, {"Paid within 30 days", pctText(p.Within30)}, {"Open bills owe", inr(p.OpenDue)}, {"Expected in 30 days", inr(p.Collect30)}, {"Chains agree (R̂)", num(p.RHat, 3)}}
			return fmt.Sprintf("A bill on credit is paid in about %s days (90%% credible: %s – %s); %s are paid within 30 days. Of %s owed on %d open bills, about %s should come in over the next 30 days.", num(p.Median, 1), num(p.MedianLow, 1), num(p.MedianHigh, 1), pctText(p.Within30), inr(p.OpenDue), p.Open, inr(p.Collect30)), facts, p, nil
		},
	},
	{
		id: "bayes", name: "Bayesian inference (Gamma–Poisson)", covers: []string{"Bayesian Inference & Variational Bayes"},
		reads:   "Sale bills a day, by weekday",
		answers: "How many bills a day, honestly uncertain while the books are young, which weekday is truly busiest, and what will the next week bring?",
		gate:    func(d *intelData) []intelNeed { return needs(have("days of history", d.days(), 7)) },
		run: func(d *intelData) (string, []intelFact, any, error) {
			wds := make([]int, len(d.bills))
			for i := range wds {
				wds[i] = weekdayOfDay(d.from + i)
			}
			g := quant.GammaPoisson(d.bills, wds, weekdayOfDay(d.b.today), 61)
			facts := []intelFact{{"Bills a day (90%)", num(g.Rate, 2) + " (" + num(g.Low, 2) + " – " + num(g.High, 2) + ")"}, {"Busiest weekday", weekdayNames[g.Busiest] + ", " + pctText(g.BusiestP) + " sure"}, {"Next 7 days", num(g.Week, 0) + " bills (" + num(g.WeekLow, 0) + " – " + num(g.WeekHigh, 0) + ")"}, {"At least one bill today", pctText(g.AtLeastOne)}}
			return fmt.Sprintf("%s bills a day (90%% credible %s – %s). %s is the busiest weekday with %s certainty; the next 7 days should bring %s – %s bills.", num(g.Rate, 2), num(g.Low, 2), num(g.High, 2), weekdayNames[g.Busiest], pctText(g.BusiestP), num(g.WeekLow, 0), num(g.WeekHigh, 0)), facts, g, nil
		},
	},
	{
		id: "vb", name: "Variational Bayes (Gaussian mixture of customers)", covers: []string{"Bayesian Inference & Variational Bayes"},
		reads:   "Each customer's total spend, number of bills and days since the last",
		answers: "How many natural customer segments do the books support — learned, not chosen — and what does each look like?",
		gate: func(d *intelData) []intelNeed {
			return needs(have("customers who bought", float64(len(d.parties)), 15))
		},
		run: func(d *intelData) (string, []intelFact, any, error) {
			pts := d.partyPoints()
			v := quant.VBGMM(pts, 6, 71)
			var facts []intelFact
			var segs []map[string]any
			for i, s := range v.Segments {
				spend, bills, rec := math.Expm1(s.Centre[0]), math.Expm1(s.Centre[1]), s.Centre[2]
				facts = append(facts, intelFact{fmt.Sprintf("Segment %d (%s)", i+1, pctText(s.Share)), fmt.Sprintf("%d customers, ~%s spend, ~%s bills, last bought ~%s days ago", s.Size, inr(spend), num(bills, 1), num(rec, 0))})
				segs = append(segs, map[string]any{"share": s.Share, "size": s.Size, "spend": quant.Round(spend, 0), "bills": quant.Round(bills, 2), "recencyDays": quant.Round(rec, 1)})
			}
			return fmt.Sprintf("Started with %d segments; the evidence keeps %d.", v.Start, v.Kept), facts, map[string]any{"segments": segs, "iterations": v.Iter}, nil
		},
	},
	{
		id: "gp", name: "Gaussian process", covers: []string{"Gaussian Processes"},
		reads:   "Fine-rate readings on the days a bill or fine cut had one (irregular), or weekly sales",
		answers: "What is the fine rate today and next week between sparse readings, with error bars that widen where data is thin?",
		anyGate: true,
		gate: func(d *intelData) []intelNeed {
			return needs(have("fine-rate readings", float64(len(d.rates)), 5), have("weeks of sales", float64(d.weeks), 6))
		},
		run: func(d *intelData) (string, []intelFact, any, error) {
			if len(d.rates) >= 5 {
				first := float64(d.rates[0].Day)
				var days, vals []float64
				for _, o := range d.rates {
					days = append(days, float64(o.Day)-first)
					vals = append(vals, o.Value)
				}
				g := quant.GP(days, vals, float64(d.b.today)-first)
				return fmt.Sprintf("The fine rate today is about %s a gram (± %s), and %s in a week (± %s); readings more than %s days apart move independently.", inr(g.Now), inr(1.6449*g.NowSD), inr(g.Ahead), inr(1.6449*g.AheadSD), num(g.LengthDays, 0)),
					[]intelFact{{"Rate today", inr(g.Now) + " ± " + inr(1.6449*g.NowSD)}, {"In 7 days", inr(g.Ahead) + " ± " + inr(1.6449*g.AheadSD)}, {"Length scale", num(g.LengthDays, 0) + " days"}, {"Readings", strconv.Itoa(g.N)}}, map[string]any{"rate": g}, nil
			}
			var days, vals []float64
			for i := range d.weeks {
				var s float64
				for _, w := range d.groupWeeks {
					s += w[i]
				}
				days = append(days, float64(i*7))
				vals = append(vals, s)
			}
			g := quant.GP(days, vals, float64(d.weeks*7))
			return fmt.Sprintf("Weekly sales run at about %s a week now (± %s); next week %s (± %s).", d.wt(g.Now), d.wt(1.6449*g.NowSD), d.wt(g.Ahead), d.wt(1.6449*g.AheadSD)),
				[]intelFact{{"A week now", d.wt(g.Now)}, {"Next week", d.wt(g.Ahead)}}, map[string]any{"weekly": g}, nil
		},
	},
	{
		id: "lyapunov", name: "Dynamical systems (largest Lyapunov exponent)", covers: []string{"Dynamical Systems & Chaos Theory (Lyapunov Exponents)"},
		reads:   "Daily sales (₹), delay-embedded in 5 dimensions",
		answers: "Are sales sensitive and chaotic (forecasts decay fast), or just noise around a pattern? Checked against shuffled copies.",
		gate: func(d *intelData) []intelNeed {
			return needs(have("days of history", d.days(), 200), have("days with a sale", d.sold(), 60))
		},
		run: func(d *intelData) (string, []intelFact, any, error) {
			l := quant.Lyapunov(d.amount, 81)
			words := map[string]string{"stable": "stable: nearby states do not drift apart", "noise": "noise-like: the exponent is no higher than for the same days shuffled, so the order of days holds no chaos", "chaotic": "sensitive (chaotic): small differences grow, so detailed forecasts fade after about " + num(l.Horizon, 0) + " days"}
			return "Sales are " + words[l.Verdict] + ".", []intelFact{{"λ a day", num(l.Lambda, 4)}, {"Shuffled copies", num(l.Shuffled, 4)}, {"Verdict", l.Verdict}}, l, nil
		},
	},
	{
		id: "tda", name: "Topological data analysis (persistent homology)", covers: []string{"Topological Data Analysis (TDA) & Persistent Homology"},
		reads:   "Customers as points (spend, bills, recency); daily sales as a sliding-window point cloud",
		answers: "How many well-separated customer clusters are there (H0), and does the sales pattern trace a loop, the shape of a repeating cycle (H1)?",
		anyGate: true,
		gate: func(d *intelData) []intelNeed {
			return needs(have("customers who bought", float64(len(d.parties)), 10), have("days of history", d.days(), 42))
		},
		run: func(d *intelData) (string, []intelFact, any, error) {
			res := map[string]any{}
			var s []string
			var facts []intelFact
			if len(d.parties) >= 10 {
				pts := d.partyPoints()
				for j := range 3 {
					col := make([]float64, len(pts))
					for i := range pts {
						col[i] = pts[i][j]
					}
					m, sd := quant.Mean(col), math.Max(quant.Std(col), 1e-9)
					for i := range pts {
						pts[i][j] = (pts[i][j] - m) / sd
					}
				}
				h := quant.Homology(quant.Landmarks(pts, 40))
				res["customers"] = h
				s = append(s, fmt.Sprintf("Customers fall into %d well-separated cluster%s.", h.Clusters, map[bool]string{true: "", false: "s"}[h.Clusters == 1]))
				facts = append(facts, intelFact{"Customer clusters (H0)", strconv.Itoa(h.Clusters)})
			}
			if len(d.amount) >= 42 && d.saleDays >= 14 {
				y := d.amount[max(0, len(d.amount)-180):]
				h := quant.Homology(quant.Landmarks(quant.SlidingWindow(y, 7), 40))
				rng := quant.Rng(91)
				var shuf []float64
				for range 3 {
					c := slices.Clone(y)
					rng.Shuffle(len(c), func(a, b int) { c[a], c[b] = c[b], c[a] })
					shuf = append(shuf, quant.Homology(quant.Landmarks(quant.SlidingWindow(c, 7), 40)).MaxLoop)
				}
				res["cycle"] = map[string]any{"homology": h, "shuffled": shuf}
				ratio := h.MaxLoop / math.Max(quant.Mean(shuf), 1e-9)
				facts = append(facts, intelFact{"Weekly loop (H1)", num(h.MaxLoop, 3)}, intelFact{"Same days shuffled", num(quant.Mean(shuf), 3)})
				if ratio > 1.3 {
					s = append(s, fmt.Sprintf("The week's sales trace a clear loop, %s× stronger than shuffled days: a real weekly shape.", num(ratio, 1)))
				} else {
					s = append(s, "The sales show no loop stronger than shuffled days: no steady weekly shape yet.")
				}
			}
			if len(s) == 0 {
				return "", nil, nil, fmt.Errorf("too few sale days for the cycle")
			}
			return strings.Join(s, " "), facts, res, nil
		},
	},
	{
		id: "wasserstein", name: "Optimal transport (Wasserstein distance)", covers: []string{"Optimal Transport & Wasserstein Metrics"},
		reads:   "Stock by touch against the touches sold in 90 days; bill sizes this month against the three before",
		answers: "How far is the stock's purity mix from what customers buy — and the cheapest way to close the gap? Have bill sizes drifted?",
		anyGate: true,
		gate: func(d *intelData) []intelNeed {
			var stock float64
			for _, v := range d.stockTouch {
				stock += v
			}
			var touchSold float64
			for _, v := range d.soldTouch {
				if v > 0 {
					touchSold++
				}
			}
			recent, before := d.billWindows()
			return needs(have("touches both stocked and sold", math.Min(touchSold, float64(len(d.stockTouch))), 1), have("bills in the last 30 days", float64(len(recent)), 5), have("bills in the 90 before", float64(len(before)), 5))
		},
		run: func(d *intelData) (string, []intelFact, any, error) {
			res := map[string]any{}
			var s []string
			var facts []intelFact
			if len(d.stockTouch) > 0 && len(d.soldTouch) > 0 {
				var a, b []quant.Mass
				var total float64
				for t, g := range d.stockTouch {
					a = append(a, quant.Mass{At: float64(t) / 100, Weight: g})
					total += g
				}
				for t, g := range d.soldTouch {
					b = append(b, quant.Mass{At: float64(t) / 100, Weight: math.Max(0, g)})
				}
				w := quant.Wasserstein1(a, b)
				res["touch"] = w
				s = append(s, fmt.Sprintf("The stock's purity sits %s points of touch from what sells (earth mover's distance).", num(w.W1, 2)))
				facts = append(facts, intelFact{"Touch gap (W1)", num(w.W1, 2) + " points"})
				if len(w.Moves) > 0 {
					m := w.Moves[0]
					s = append(s, fmt.Sprintf("The biggest leg: %s of stock at %s%% would better be %s%%.", d.wt(m.Weight*total), num(m.From, 2), num(m.To, 2)))
					facts = append(facts, intelFact{"Biggest move", fmt.Sprintf("%s from %s%% to %s%%", d.wt(m.Weight*total), num(m.From, 2), num(m.To, 2))})
				}
			}
			if recent, before := d.billWindows(); len(recent) >= 5 && len(before) >= 5 {
				w := quant.Wasserstein1(recent, before)
				res["bills"] = w
				med := quant.Quantile(func() []float64 {
					var v []float64
					for _, m := range before {
						v = append(v, m.At)
					}
					return v
				}(), 0.5)
				dir := "smaller"
				if w.Shift < 0 { // Shift is mean(before) − mean(recent)
					dir = "larger"
				}
				s = append(s, fmt.Sprintf("Bills this month differ from the three before by %s in size (%s of a median bill), mostly %s.", inr(w.W1), pctText(w.W1/math.Max(med, 1)), dir))
				facts = append(facts, intelFact{"Bill-size drift (W1)", inr(w.W1)})
			}
			if len(s) == 0 {
				return "", nil, nil, fmt.Errorf("nothing to compare")
			}
			return strings.Join(s, " "), facts, res, nil
		},
	},
	{
		id: "berlekamp_massey", name: "Berlekamp–Massey (linear complexity)", covers: []string{"Berlekamp-Massey Algorithm"},
		reads:   "Each product's weekly sold / not-sold pattern, as bits",
		answers: "Which products sell on a regular rhythm (short linear feedback register) rather than at random, and will they sell next week?",
		gate: func(d *intelData) []intelNeed {
			return needs(have("weeks of history", float64(d.weeks), 16), have("products sold in 3+ weeks", float64(len(activeKeys(d.productWeeks, 3, 99))), 1))
		},
		run: func(d *intelData) (string, []intelFact, any, error) {
			var out []map[string]any
			var facts []intelFact
			var regular, hits, tested int
			for _, k := range activeKeys(d.productWeeks, 3, 12) {
				bits := make([]byte, len(d.productWeeks[k]))
				for i, v := range d.productWeeks[k] {
					if v > 0 {
						bits[i] = 1
					}
				}
				r := quant.Regular(bits)
				out = append(out, map[string]any{"product": d.names[k], "test": r})
				hits += r.Hits
				tested += r.Tested
				if r.Regular {
					regular++
					facts = append(facts, intelFact{d.names[k], fmt.Sprintf("pattern %s, complexity %d of ~%s; next week: %s", r.Pattern, r.Complexity, num(r.Expected, 0), map[int]string{1: "sale", 0: "none"}[r.Next])})
				}
			}
			acc := 0.0
			if tested > 0 {
				acc = float64(hits) / float64(tested)
			}
			return fmt.Sprintf("%d of %d steady sellers follow a regular weekly rhythm (linear complexity a quarter of the weeks or less). Called week by week, the registers were right %s of the time.", regular, len(out), pctText(acc)), facts, out, nil
		},
	},
	{
		id: "subset_sum", name: "Payment matching (exact subset-sum search)", covers: []string{"Groebner Basis & SAT Solvers"},
		reads:   "Payments received without a bill named, against that customer's open invoices",
		answers: "Which open invoices does each unlinked payment exactly pay? A satisfiability question solved by exhaustive meet-in-the-middle search.",
		gate: func(d *intelData) []intelNeed {
			var ready float64
			for _, p := range d.receipts {
				if len(d.openBills[p.CustomerID]) >= 2 {
					ready++
				}
			}
			return needs(have("unlinked payments with 2+ open invoices", ready, 1))
		},
		run: func(d *intelData) (string, []intelFact, any, error) {
			var out []map[string]any
			var facts []intelFact
			tried := 0
			for _, p := range d.receipts {
				open := d.openBills[p.CustomerID]
				pd, _ := dayNumber(p.Date)
				var cands []Record
				for _, r := range open {
					if rd, ok := dayNumber(r.Date); ok && rd <= pd {
						cands = append(cands, r)
					}
				}
				if len(cands) < 2 {
					continue
				}
				slices.SortFunc(cands, func(a, b Record) int { return strings.Compare(b.Date, a.Date) })
				cands = cands[:min(30, len(cands))]
				tried++
				var values []int64
				target, tol, kind := p.AmountPaise, int64(100), "amount"
				if target <= 0 {
					target, tol, kind = p.FineMg, 5, "fine"
				}
				for _, r := range cands {
					if kind == "amount" {
						values = append(values, r.AmountPaise-r.PaidPaise)
					} else {
						var f int64
						for _, l := range r.Lines {
							f += lineFineMg(l)
						}
						values = append(values, f)
					}
				}
				idx, ok := quant.SubsetSum(values, target, tol)
				if !ok {
					continue
				}
				var codes []string
				for _, i := range idx {
					codes = append(codes, cands[i].Code)
				}
				name := d.b.customers[p.CustomerID].Name
				out = append(out, map[string]any{"payment": p.Code, "paymentId": p.ID, "customer": name, "invoices": codes, "by": kind})
				what := inr(float64(p.AmountPaise) / 100)
				if kind == "fine" {
					what = d.wt(float64(p.FineMg)/1000) + " fine"
				}
				facts = append(facts, intelFact{p.Code + " · " + name, what + " = " + strings.Join(codes, " + ")})
			}
			if len(out) == 0 {
				return fmt.Sprintf("Checked %d unlinked payment%s against every combination of open invoices: none adds up exactly.", tried, map[bool]string{true: "", false: "s"}[tried == 1]), nil, out, nil
			}
			return fmt.Sprintf("%d of %d unlinked payments equal an exact set of open invoices: link them to close those bills.", len(out), tried), facts, out, nil
		},
	},
	{
		id: "groebner", name: "Gröbner bases", covers: []string{"Groebner Basis & SAT Solvers"},
		never: "Gröbner bases solve systems of polynomial equations. Every relation in the books is linear and solved directly (fine = net weight × (touch + wastage); amount = weight × rate + labour), so there is no polynomial system to solve. The SAT side of this item is the payment matching above.",
	},
	{
		id: "cryptanalysis", name: "Differential and linear cryptanalysis", covers: []string{"Differential & Linear Cryptanalysis"},
		never: "These attack block ciphers by tracing how input differences or linear masks pass through rounds. Nothing in the books is ciphertext under an unknown key, so there is nothing for them to attack; the app's own security (passwords, sessions, TLS) is not something to break.",
	},
	{
		id: "lattice", name: "Lattice reduction (LLL, BKZ)", covers: []string{"Lattice Reduction Algorithms (LLL / BKZ)"},
		never: "LLL and BKZ find short vectors in integer lattices, used for integer relations and low-density subset sums. Payment matching is the one subset-sum in the books, and at book sizes (30 open invoices a payment at most) the exact meet-in-the-middle search above finds every answer that LLL could only approximate.",
	},
	{
		id: "factoring", name: "Pollard's rho and Shor's algorithm", covers: []string{"Pollard's Rho & Shor's Algorithm"},
		never: "Both factor integers or take discrete logarithms (Shor's needs a quantum computer). No number in the books has factors that mean anything: amounts, weights and codes are measurements and labels, not products of secret primes.",
	},
}

func joinFacts(f []intelFact, n int) string {
	var parts []string
	for _, x := range f[:min(n, len(f))] {
		parts = append(parts, x.Label+" "+x.Value)
	}
	return strings.Join(parts, ", ")
}

// neural trains one of the sequence models within its time budget.
func (d *intelData) neural(name string) (string, []intelFact, any, error) {
	f := quant.TrainSeq(name, d.amount, weekdayOfDay(d.from), 14, 28, 30, 101, 12*time.Second)
	facts := []intelFact{{"Skill over last week's repeat", pctText(f.Skill)}, {"Next 30 days", inr(f.Sum)}, {"Parameters", strconv.Itoa(f.Params)}, {"Epochs", fmt.Sprintf("%d (%s)", f.Epochs, f.Stopped)}}
	verdict := fmt.Sprintf("beat repeating the week before by %s", pctText(f.Skill))
	if f.Skill <= 0 {
		verdict = fmt.Sprintf("did not beat repeating the week before (%s), so its forecast is shown for comparison only", pctText(f.Skill))
	}
	return fmt.Sprintf("On the last 28 days, unseen in training, the %s %s. It forecasts %s for the next 30 days.", name, verdict, inr(f.Sum)), facts, f, nil
}

// partyFeatures describe a customer as of day cut; the last element is cut itself (for the time split).
func partyFeatures(days []int, amounts []float64, cut int) ([]float64, bool) {
	var n, f365, f90, fPrev int
	var spend float64
	first, last := -1, -1
	for i, d := range days {
		if d > cut {
			break
		}
		if first < 0 {
			first = d
		}
		last = d
		n++
		spend += amounts[i]
		if d > cut-365 {
			f365++
		}
		if d > cut-90 {
			f90++
		} else if d > cut-180 {
			fPrev++
		}
	}
	if n == 0 {
		return nil, false
	}
	rec, tenure := float64(cut-last), float64(cut-first)
	gap := tenure + 30
	if n > 1 {
		gap = float64(last-first) / float64(n-1)
	}
	return []float64{rec, float64(f365), float64(f90), float64(f90 - fPrev), math.Log1p(math.Max(0, spend/float64(n))), tenure, gap, rec / math.Max(gap, 1), float64(cut)}, true
}

// snapshots are every customer as of every seventh day with 30 days after it to see: features and whether they
// bought within those 30 days; cuts lists the days used.
func (d *intelData) snapshots() (x [][]float64, y []float64, cuts []int) {
	for cut := d.from + 60; cut <= d.end-30; cut += 7 {
		cuts = append(cuts, cut)
	}
	if len(cuts) > 80 {
		cuts = cuts[len(cuts)-80:]
	}
	for _, cut := range cuts {
		for _, k := range slices.Sorted(maps.Keys(d.parties)) {
			p := d.parties[k]
			f, ok := partyFeatures(p.days, p.amounts, cut)
			if !ok {
				continue
			}
			label := 0.0
			for _, day := range p.days {
				if day > cut && day <= cut+30 {
					label = 1
					break
				}
			}
			x = append(x, f)
			y = append(y, label)
		}
	}
	return x, y, cuts
}

// partyPoints are customers as (log spend, log bills, days since the last bill), in a fixed order.
func (d *intelData) partyPoints() [][]float64 {
	var pts [][]float64
	for _, k := range slices.Sorted(maps.Keys(d.parties)) {
		p := d.parties[k]
		pts = append(pts, []float64{math.Log1p(quant.Sum(p.amounts)), math.Log1p(float64(len(p.days))), float64(d.b.today - p.days[len(p.days)-1])})
	}
	return pts
}

// billWindows are the sale bills of the last 30 days and of the 90 before, as masses at their amounts.
func (d *intelData) billWindows() (recent, before []quant.Mass) {
	for _, r := range d.b.bills {
		day, ok := dayNumber(r.Date)
		if !ok || saleSign(r) <= 0 {
			continue
		}
		m := quant.Mass{At: float64(r.AmountPaise) / 100, Weight: 1}
		switch {
		case day > d.b.today-30:
			recent = append(recent, m)
		case day > d.b.today-120:
			before = append(before, m)
		}
	}
	return recent, before
}

// runIntel checks every gate and runs what is ready, each model guarded so one failure is reported, not fatal.
func runIntel(d *intelData) []IntelModel {
	out := make([]IntelModel, 0, len(intelSpecs))
	for _, s := range intelSpecs {
		m := IntelModel{ID: s.id, Name: s.name, Covers: s.covers, Reads: s.reads, Answers: s.answers}
		if s.never != "" {
			m.Status, m.Summary = "never", s.never
			out = append(out, m)
			continue
		}
		ok, missing, prog := openGate(s.gate(d), s.anyGate)
		m.Progress = prog
		if !ok {
			m.Status, m.Need = "waiting", missing
			out = append(out, m)
			continue
		}
		start := time.Now()
		func() {
			defer func() {
				if r := recover(); r != nil {
					m.Status, m.Summary = "failed", fmt.Sprint(r)
				}
			}()
			summary, facts, result, err := s.run(d)
			if err != nil {
				m.Status, m.Summary = "failed", err.Error()
				return
			}
			m.Status, m.Summary, m.Facts, m.Result = "active", summary, facts, result
			if _, err := json.Marshal(result); err != nil { // a stray NaN or infinity must not lose the whole report
				m.Result = nil
				m.Facts = append(m.Facts, intelFact{"Details", "left out: " + err.Error()})
			}
		}()
		m.Ms = time.Since(start).Milliseconds()
		out = append(out, m)
	}
	return out
}
