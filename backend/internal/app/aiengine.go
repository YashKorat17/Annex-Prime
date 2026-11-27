package app

import (
	"cmp"
	"math"
	"slices"
	"strings"

	"annexprime/backend/internal/algorithms/quant"
)

// The analytics engine's models feeding the AI page's own tabs (ai.go). Each uses the same gate as its entry on the
// Models tab (intelmodels.go), so a tab shows a model's numbers exactly when the Models tab says it is running:
//   - Sales forecast: SARIMA and a Kalman filter join the ensemble (RunModels, algorithms/aimath.go);
//   - Demand: each product's weekly rhythm by Berlekamp–Massey, and the groups' target stock mix by Black–Litterman;
//   - Reordering: a stock rule learned by Q-learning beside the plan's order-up-to level;
//   - Customers: each customer's chance to buy in 30 days by gradient-boosted trees, and the time bills take to be paid
//     by Metropolis–Hastings;
//   - The briefing: the sales regime (hidden Markov model), the fine rate today (Gaussian process) and payments that
//     exactly pay a set of open invoices (subset sum).

// intelByID finds an entry of intelSpecs; filled at start, as the entries' own models call ready.
var intelByID map[string]*intelSpec

func init() {
	intelByID = map[string]*intelSpec{}
	for i := range intelSpecs {
		intelByID[intelSpecs[i].id] = &intelSpecs[i]
	}
}

// ready says whether the engine entry id may run on these books (its gate on the Models tab).
func (d *intelData) ready(id string) bool {
	s, ok := intelByID[id]
	if !ok || s.gate == nil {
		return false
	}
	open, _, _ := openGate(s.gate(d), s.anyGate)
	return open
}

// rhythm is a product's weekly sold / not-sold pattern read by Berlekamp–Massey (see quant.Regular).
type rhythm struct {
	Regular    bool   `json:"regular"`
	Complexity int    `json:"complexity"`
	Weeks      int    `json:"weeks"`
	Next       bool   `json:"next"` // the register expects a sale next week
	Hits       int    `json:"hits"` // right calls over the last Tested weeks
	Tested     int    `json:"tested"`
	Pattern    string `json:"pattern"`
}

// rhythms reads each product with 3+ weeks of sales over the engine's weeks (16 at least).
func (d *intelData) rhythms() map[string]rhythm {
	out := map[string]rhythm{}
	if !d.ready("berlekamp_massey") {
		return out
	}
	for k, w := range d.productWeeks {
		bits := make([]byte, len(w))
		var sold int
		for i, v := range w {
			if v > 0 {
				bits[i] = 1
				sold++
			}
		}
		if sold < 3 {
			continue
		}
		r := quant.Regular(bits)
		out[k] = rhythm{Regular: r.Regular, Complexity: r.Complexity, Weeks: r.Weeks, Next: r.Next == 1, Hits: r.Hits, Tested: r.Tested, Pattern: r.Pattern}
	}
	return out
}

// groupMix sets each group's target share of stock by Black–Litterman: the prior is the stock held now by group, the
// view the last 90 days' sales by group, trusted as far as the group's weeks of sales allow; the risk is the
// covariance of the groups' weekly sales. Move is the net weight to add (or, negative, cut) for the same total stock.
func groupMix(groups []groupDemand, list []productDemand, d *intelData) {
	if d.weeks < 8 || len(groups) < 3 {
		return
	}
	idx := map[string]int{}
	for i, g := range groups {
		idx[g.Group] = i
	}
	weeks := make([][]float64, len(groups))
	view := make([]float64, len(groups))
	for i := range weeks {
		weeks[i] = make([]float64, d.weeks)
	}
	for _, p := range list {
		i, ok := idx[cmp.Or(p.Group, "No group")]
		if !ok {
			continue
		}
		view[i] += math.Max(0, p.Sold90)
		for t, v := range d.productWeeks[p.ID] {
			weeks[i][t] += v
		}
	}
	prior := make([]float64, len(groups))
	conf := make([]float64, len(groups))
	var ps, vs float64
	for i, g := range groups {
		prior[i] = float64(max(0, g.Stock))
		ps += prior[i]
		vs += view[i]
		var seen float64
		for _, v := range weeks[i] {
			if v > 0 {
				seen++
			}
		}
		conf[i] = math.Min(1, seen/12)
	}
	if ps == 0 || vs == 0 {
		return
	}
	for i := range groups {
		prior[i] /= ps
		view[i] /= vs
	}
	bl, ok := quant.BlackLitterman(relCov(weeks), prior, view, conf)
	if !ok {
		return
	}
	for i := range groups {
		hold, target := quant.Round(prior[i], 4), bl.Posterior[i]
		move := (target - prior[i]) * ps
		groups[i].Hold, groups[i].Target, groups[i].Move = &hold, &target, &move
	}
}

// learnedRule is a stock rule learned by Q-learning in a simulator built from the product's weekly sales, with a
// lost sale costing as the service level asks (the critical ratio s/(1−s) of holding a week) and an order twice a
// week's holding: order up to UpTo when stock is at or under At. Checked against the base-stock rule.
type learnedRule struct {
	UpTo     int64   `json:"upTo"` // mg
	At       int64   `json:"at"`   // mg
	Fill     float64 `json:"fill"` // the share of demand it served in simulation
	Better   bool    `json:"better"`
	BaseUpTo int64   `json:"baseUpTo"` // the base-stock rule's level, mg
}

// learnRules learns rules for the products with the most demand (up to 15) that sold in 6+ weeks of 12+.
func learnRules(items []reorderItem, d *intelData, service int) {
	if d.weeks < 12 {
		return
	}
	order := make([]int, 0, len(items))
	for i, it := range items {
		var sold int
		for _, v := range d.productWeeks[it.ID] {
			if v > 0 {
				sold++
			}
		}
		if sold >= 6 && it.PerDay > 0 {
			order = append(order, i)
		}
	}
	slices.SortFunc(order, func(x, y int) int { return cmp.Compare(items[y].PerDay, items[x].PerDay) })
	s := float64(service) / 100
	for n, i := range order[:min(15, len(order))] {
		p := quant.LearnStock(d.productWeeks[items[i].ID], s/(1-s), 2, uint64(301+n))
		if p.Unit == 0 {
			continue
		}
		items[i].Learned = &learnedRule{UpTo: int64(p.OrderUpTo * 1000), At: int64(p.ReorderAt * 1000), Fill: p.FillRate, Better: p.Better, BaseUpTo: int64(p.BaseLevel * 1000)}
	}
}

// buyChances scores every customer's chance to buy in the next 30 days with gradient-boosted trees trained on the
// books' own past (each customer as of every week, labelled by whether they bought in the 30 days after). auc is
// the ranking's quality on the latest quarter of those weeks, held out of training.
func (d *intelData) buyChances() (chance map[string]float64, auc float64, ok bool) {
	if !d.ready("gbdt") {
		return nil, 0, false
	}
	x, y, cuts := d.snapshots()
	if len(cuts) == 0 || len(x) == 0 {
		return nil, 0, false
	}
	split := cuts[len(cuts)*3/4]
	var xtr, xte [][]float64
	var ytr, yte []float64
	all := make([][]float64, len(x))
	for i := range x {
		f := x[i][:len(x[i])-1]
		all[i] = f
		if x[i][len(x[i])-1] < float64(split) {
			xtr, ytr = append(xtr, f), append(ytr, y[i])
		} else {
			xte, yte = append(xte, f), append(yte, y[i])
		}
	}
	auc = 0.5
	if len(xtr) > 20 && len(xte) > 5 {
		m := quant.FitGBDT(xtr, ytr, 60, 3, 0.15)
		sc := make([]float64, len(xte))
		for i := range xte {
			sc[i] = m.Prob(xte[i])
		}
		auc = quant.AUC(sc, yte)
	}
	m := quant.FitGBDT(all, y, 60, 3, 0.15)
	chance = map[string]float64{}
	for k, p := range d.parties {
		if f, ok := partyFeatures(p.days, p.amounts, d.end); ok {
			chance[k] = quant.Round(m.Prob(f[:len(f)-1]), 3)
		}
	}
	return chance, quant.Round(auc, 3), true
}

// payInsight is how long bills on credit take to be paid (Metropolis–Hastings over a log-normal, open bills counted
// as still waiting) and what the open bills should bring in over the next 30 days. Days; money in paise.
type payInsight struct {
	Median    float64 `json:"median"`
	Low       float64 `json:"low"`
	High      float64 `json:"high"`
	Within30  float64 `json:"within30"`
	Paid      int     `json:"paid"`
	Open      int     `json:"open"`
	OpenDue   int64   `json:"openDue"`
	Collect30 int64   `json:"collect30"`
}

func (d *intelData) payInsight() *payInsight {
	if !d.ready("mcmc") {
		return nil
	}
	p := quant.PayTimes(d.payObs, 51)
	return &payInsight{Median: p.Median, Low: p.MedianLow, High: p.MedianHigh, Within30: p.Within30, Paid: p.Paid, Open: p.Open, OpenDue: int64(math.Round(p.OpenDue * 100)), Collect30: int64(math.Round(p.Collect30 * 100))}
}

// paymentMatch is a payment received without a bill named that exactly pays a set of that customer's open invoices.
type paymentMatch struct {
	Payment    string   `json:"payment"`
	PaymentID  string   `json:"paymentId"`
	Customer   string   `json:"customer"`
	CustomerID string   `json:"customerId"`
	Invoices   []string `json:"invoices"`
	By         string   `json:"by"` // amount or fine
	Paise      int64    `json:"paise,omitempty"`
	FineMg     int64    `json:"fineMg,omitempty"`
}

// paymentMatches searches every combination of up to 30 of the customer's open invoices (made on or before the
// payment) for one adding up to the payment: to ₹1 by amount, to 5 mg by fine for a fine payment.
func (d *intelData) paymentMatches() (out []paymentMatch, tried int) {
	for _, p := range d.receipts {
		pd, _ := dayNumber(p.Date)
		var cands []Record
		for _, r := range d.openBills[p.CustomerID] {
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
		target, tol, by := p.AmountPaise, int64(100), "amount"
		if target <= 0 {
			target, tol, by = p.FineMg, 5, "fine"
		}
		values := make([]int64, len(cands))
		for i, r := range cands {
			if by == "amount" {
				values[i] = r.AmountPaise - r.PaidPaise
				continue
			}
			for _, l := range r.Lines {
				values[i] += lineFineMg(l)
			}
		}
		idx, ok := quant.SubsetSum(values, target, tol)
		if !ok {
			continue
		}
		m := paymentMatch{Payment: p.Code, PaymentID: p.ID, Customer: d.b.customers[p.CustomerID].Name, CustomerID: p.CustomerID, By: by}
		if by == "amount" {
			m.Paise = p.AmountPaise
		} else {
			m.FineMg = p.FineMg
		}
		for _, i := range idx {
			m.Invoices = append(m.Invoices, cands[i].Code)
		}
		out = append(out, m)
	}
	return out, tried
}

// engineBrief is what the briefing adds from the engine; each part only when its model runs.
type engineBrief struct {
	Regime  *regimeBrief   `json:"regime,omitempty"`
	Rate    *rateBrief     `json:"rate,omitempty"`
	Matches []paymentMatch `json:"matches,omitempty"`
}

// regimeBrief: the sales regime today by the hidden Markov model's Viterbi path (quiet, normal, busy; or quiet,
// busy with two), how many days it has lasted, and the chance tomorrow is in the busiest one.
type regimeBrief struct {
	State        string  `json:"state"`
	RunDays      int     `json:"runDays"`
	BusyTomorrow float64 `json:"busyTomorrow"`
	States       int     `json:"states"`
}

// rateBrief: the fine rate today and in 7 days by a Gaussian process over the readings, paise a gram, with their
// standard deviations.
type rateBrief struct {
	Now     int64 `json:"now"`
	NowSD   int64 `json:"nowSd"`
	Ahead   int64 `json:"ahead"`
	AheadSD int64 `json:"aheadSd"`
}

func (d *intelData) brief() engineBrief {
	var e engineBrief
	if d.ready("hmm") {
		if h := quant.HMM(log1pAll(d.amount), math.Expm1); h.K > 0 {
			labels := []string{"quiet", "normal", "busy"}
			if h.K == 2 {
				labels = []string{"quiet", "busy"}
			}
			e.Regime = &regimeBrief{State: labels[h.Now], RunDays: h.RunDays, BusyTomorrow: h.Next[h.K-1], States: h.K}
		}
	}
	if len(d.rates) >= 5 {
		first := float64(d.rates[0].Day)
		var days, vals []float64
		for _, o := range d.rates {
			days = append(days, float64(o.Day)-first)
			vals = append(vals, o.Value)
		}
		g := quant.GP(days, vals, float64(d.b.today)-first)
		e.Rate = &rateBrief{Now: int64(math.Round(g.Now * 100)), NowSD: int64(math.Round(g.NowSD * 100)), Ahead: int64(math.Round(g.Ahead * 100)), AheadSD: int64(math.Round(g.AheadSD * 100))}
	}
	e.Matches, _ = d.paymentMatches()
	return e
}
