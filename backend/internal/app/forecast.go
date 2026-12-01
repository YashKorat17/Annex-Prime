package app

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"log"
	"math"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"

	"annexprime/backend/internal/algorithms"
	"annexprime/backend/internal/docdb"
	"github.com/gin-gonic/gin"
	"go.mongodb.org/mongo-driver/v2/bson"
	"annexprime/backend/internal/docdb/options"
)

// Predictions (GET /api/ai/forecast): the company's sales of one metal and the MCX price of that metal, predicted for
// tomorrow, the next 15 days, next calendar month and the next 30 days, with what the price does to sales.
//
//   - It collects every sale bill of the metal (invoices and retail, returns off), the MCX closes and hours stored by
//     mcxstore.go, the predictions it saved before, and counts what the AI page's statistics database holds.
//   - Six sales models and four price models are backtested on the company's own past: each is asked, at many past
//     days, what came next, and its error is measured for each horizon separately. A model's weight in a horizon is
//     the inverse square of its error there, so the blend leans on whichever model has been right for that span.
//   - Two sales models read the price: a ridge regression on the weekday, the part of the month, recent sales and the
//     price's level and moves, and a price-adjusted average that applies the company's own price elasticity to the
//     price expected ahead. The price matters more because it moves what a gram costs the customer.
//   - Every day's predictions are saved (fc_predictions in the statistics database, the first of the day stands). Once a
//     horizon has passed they are checked against what happened: inside the range is an achievement, outside an error.
//     Those results feed the next predictions twice: each model's live error joins its backtest error in the weights,
//     and the blend's own lean (it ran high or low) becomes a bounded correction.
//   - Relations: weekly price against weekly weight sold (correlation and elasticity, the trend taken out), sales on days
//     the price rose, held or fell, the lag of price moves on sales, sales by price band, and how purity (touch),
//     wastage, labour rate and products sell as the price changes.
//
// The report is worked out once for each version of the books and day (liveCached, kind "fc") and again when a new MCX
// hour is stored. Amounts are paise, weights mg, MCX prices paise a kilogram.

// fcH is how far a model path reaches: all of next month from any day of this one.
const fcH = 64

var fcHorizonKeys = []string{"day", "15d", "month", "30d"}

// fcWindow is a horizon's span as series indices, counted from an origin o (the last whole day, yesterday): o+1 is
// today, so tomorrow is o+2.
func fcWindow(key string, start, o int) (from, to int) {
	switch key {
	case "day":
		return o + 2, o + 2
	case "15d":
		return o + 2, o + 16
	case "30d":
		return o + 2, o + 31
	}
	t := dayTime(start + o + 1)
	first := time.Date(t.Year(), t.Month()+1, 1, 0, 0, 0, 0, time.UTC)
	last := first.AddDate(0, 1, -1)
	return int(first.Unix()/86400) - start, int(last.Unix()/86400) - start
}

// fcBucket is the horizon whose weights a single day h ahead of the origin uses.
func fcBucket(h int) int {
	switch {
	case h <= 8:
		return 0
	case h <= 16:
		return 1
	}
	return 3
}

// ---------- The report ----------

type fcModel struct {
	Key    string   `json:"key"`
	Name   string   `json:"name"`
	Weight float64  `json:"weight"`         // its share of the prediction, 0–1
	Error  float64  `json:"error"`          // backtest error: share of the actual missed (sales) or mean share off (price); -1 unknown
	Live   *float64 `json:"live,omitempty"` // the same on saved predictions that have come true
	Value  float64  `json:"value"`          // what it predicts for the horizon
}

type fcHorizon struct {
	Key    string    `json:"key"` // day | 15d | month | 30d
	From   string    `json:"from"`
	To     string    `json:"to"`
	Value  float64   `json:"value"`
	Low    float64   `json:"low"`  // 8 in 10 outcomes fall between Low and High, from the backtests' misses
	High   float64   `json:"high"` //
	Last   float64   `json:"last"` // sales: the same number of days just past; price: today's
	Error  float64   `json:"error"`
	Live   *float64  `json:"live,omitempty"`
	Hits   int       `json:"hits"`   // saved predictions of this horizon that came true inside their range
	Judged int       `json:"judged"` // saved predictions of this horizon checked so far
	Bias   float64   `json:"bias"`   // the correction learned from them, 1 = none
	Tests  int       `json:"tests"`  // backtests behind Error
	Models []fcModel `json:"models"`
}

type fcDay struct {
	Day    string   `json:"day"`
	Actual *float64 `json:"actual,omitempty"`
	Value  float64  `json:"value,omitempty"`
	Low    float64  `json:"low,omitempty"`
	High   float64  `json:"high,omitempty"`
	Price  int64    `json:"price,omitempty"` // MCX paise a kg: the day's close, or the one expected ahead
}

type fcSales struct {
	Ready      bool        `json:"ready"`
	Reason     string      `json:"reason,omitempty"`
	TodaySoFar float64     `json:"todaySoFar"`
	TodayValue float64     `json:"todayValue"` // expected for the whole of today
	Horizons   []fcHorizon `json:"horizons"`
	Days       []fcDay     `json:"days"`    // tomorrow on, 30 days
	History    []fcDay     `json:"history"` // the last 60 days
	// PriceEffect: the regression's change in sales when the metal is 1% dearer than its year's average, as a fraction.
	PriceEffect *float64 `json:"priceEffect,omitempty"`
}

type fcPoint struct {
	At string `json:"at"`
	P  int64  `json:"p"`
}

type fcPrice struct {
	Symbol   string      `json:"symbol"`
	Now      int64       `json:"now"` // paise a kg
	NowAt    string      `json:"nowAt"`
	Expiry   string      `json:"expiry"`
	Change1  float64     `json:"change1"` // the last session's move, as a fraction
	Change7  float64     `json:"change7"`
	Change30 float64     `json:"change30"`
	Vol      float64     `json:"vol"` // a session's usual move over the last 60, as a fraction
	Horizons []fcHorizon `json:"horizons"`
	Days     []fcDay     `json:"days"`  // 30 days ahead
	Hours    []fcPoint   `json:"hours"` // the stored hours of the last 7 days
	Past     []fcPoint   `json:"past"`  // daily closes of the last year
}

type fcMove struct {
	Key    string  `json:"key"` // falling | steady | rising
	Days   int     `json:"days"`
	Index  float64 `json:"index"`       // weight sold against a usual day of that weekday, 1 = usual
	Amount float64 `json:"amountIndex"` // the same for the amount
}

type fcLag struct {
	Days int     `json:"days"` // the price move over this many days before the sale day
	Corr float64 `json:"corr"`
	P    float64 `json:"p"`
	N    int     `json:"n"`
}

type fcBand struct {
	From   int64   `json:"from"` // MCX paise a kg
	To     int64   `json:"to"`
	Days   int     `json:"days"`
	Weight float64 `json:"weight"` // a day
	Amount float64 `json:"amount"` // a day
	Bills  float64 `json:"bills"`  // a day
	Index  float64 `json:"index"`  // weight a day against all days', 1 = the same
}

type fcGroup struct {
	Key      string  `json:"key"`
	Label    string  `json:"label,omitempty"` // products: the name; touch, wastage and rate bands are labelled by the page
	From     int64   `json:"from"`
	To       int64   `json:"to"`
	Weight   float64 `json:"weight"` // net mg sold, returns off
	Amount   float64 `json:"amount"`
	Share    float64 `json:"share"` // of all weight sold
	Bills    int     `json:"bills"`
	AvgPrice float64 `json:"avgPrice"` // the MCX price its sales met, weight-weighted, paise a kg
	PriceGap float64 `json:"priceGap"` // AvgPrice against all sales', as a fraction
	Corr     float64 `json:"corr"`     // its weekly share of weight against the weekly price (log)
	P        float64 `json:"p"`
	Lean     string  `json:"lean"`    // high | low | "": sells more when the price is high, or low
	Touch    float64 `json:"touch"`   // average touch, bps, weight-weighted
	Wastage  float64 `json:"wastage"` // average wastage, bps
	Weeks    int     `json:"weeks"`   // weeks it sold in
}

type fcRelations struct {
	Ready             bool      `json:"ready"`
	Reason            string    `json:"reason,omitempty"`
	Weeks             int       `json:"weeks"`
	Corr              float64   `json:"corr"` // weekly log price against weekly log weight sold
	CorrP             float64   `json:"corrP"`
	Elasticity        float64   `json:"elasticity"` // weight sold changes this many % for 1% dearer metal, trend taken out
	ElasticityP       float64   `json:"elasticityP"`
	R2                float64   `json:"r2"`
	AmountElasticity  float64   `json:"amountElasticity"`
	AmountElasticityP float64   `json:"amountElasticityP"`
	Moves             []fcMove  `json:"moves"`
	Lags              []fcLag   `json:"lags"`
	Bands             []fcBand  `json:"bands"`
	Purity            []fcGroup `json:"purity"`
	Wastage           []fcGroup `json:"wastage"`
	Rates             []fcGroup `json:"rates"`
	RateType          string    `json:"rateType"` // how the rate bands' rates count (Line.RateType)
	Products          []fcGroup `json:"products"`
}

type fcMonth struct {
	Month  string  `json:"month"` // YYYY-MM
	Amount float64 `json:"amount"`
	Weight float64 `json:"weight"`
	Bills  int     `json:"bills"`
	Price  int64   `json:"price"` // average MCX close, paise a kg
}

type fcPatterns struct {
	Weekday       [7]float64            `json:"weekday"`       // amount a day, Monday first, the last 26 weeks
	WeekdayWeight [7]float64            `json:"weekdayWeight"` // weight a day
	MonthPart     [3]float64            `json:"monthPart"`     // amount a day: days 1–10, 11–20, 21–31
	Months        []fcMonth             `json:"months"`        // the last 12 months, this one included
	Trend         algorithms.TrendTest  `json:"trend"`         // weekly weight, the last 26 weeks (Mann–Kendall, Sen's slope)
	TrendShare    float64               `json:"trendShare"`    // the slope as a share of an average week
	AmountTrend   *algorithms.TrendTest `json:"amountTrend,omitempty"`
}

type fcData struct {
	Bills       int    `json:"bills"`
	Lines       int    `json:"lines"`
	SaleDays    int    `json:"saleDays"`
	HistoryDays int    `json:"historyDays"`
	FirstDay    string `json:"firstDay"`
	Products    int    `json:"products"`
	Customers   int    `json:"customers"`
	MCXDays     int64  `json:"mcxDays"`
	MCXHours    int64  `json:"mcxHours"`
	Saved       int64  `json:"saved"`      // predictions this page saved
	Statistics  int64  `json:"statistics"` // predictions the AI page's statistics database holds for this metal
}

type fcRecordRow struct {
	Kind    string  `json:"kind"`
	Measure string  `json:"measure"`
	Horizon string  `json:"horizon"`
	Judged  int     `json:"judged"`
	Hits    int     `json:"hits"`
	Error   float64 `json:"error"`
	Bias    float64 `json:"bias"`
}

type fcRecord struct {
	Saved    int64         `json:"saved"`
	Pending  int64         `json:"pending"`
	Judged   int64         `json:"judged"`
	Hits     int64         `json:"hits"`
	Accuracy float64       `json:"accuracy"` // hits / judged
	Streak   int           `json:"streak"`   // tomorrow's sales predictions in a row that came true
	Rows     []fcRecordRow `json:"rows"`
	Recent   []fcPredDoc   `json:"recent"`
}

type fcReport struct {
	Metal      Metal               `json:"metal"`
	Imitation  bool                `json:"imitation"`
	Today      string              `json:"today"`
	Symbol     string              `json:"symbol"` // GOLD, SILVER, or "" when the metal follows no MCX contract
	MCXAt      string              `json:"mcxAt"`  // the latest MCX hour behind it
	ComputedAt time.Time           `json:"computedAt"`
	Ms         int64               `json:"ms"`
	Data       fcData              `json:"data"`
	Sales      map[string]*fcSales `json:"sales"`            // amount and weight
	Profit     map[string]*fcSales `json:"profit,omitempty"` // real statistics profit in amount and fine
	Price      *fcPrice            `json:"price,omitempty"`
	Relations  fcRelations         `json:"relations"`
	Patterns   fcPatterns          `json:"patterns"`
	Record     fcRecord            `json:"record"`
}

// fcPredDoc is one saved prediction (fc_predictions, statistics database).
type fcPredDoc struct {
	ID       string             `bson:"_id" json:"id"`
	TenantID string             `bson:"tid" json:"-"`
	Metal    Metal              `bson:"c" json:"metal"`
	Kind     string             `bson:"kind" json:"kind"`  // sales | profit | price
	Measure  string             `bson:"ms" json:"measure"` // amount | weight | fine | kg
	Horizon  string             `bson:"hz" json:"horizon"`
	Made     string             `bson:"made" json:"made"`
	From     string             `bson:"from" json:"from"`
	To       string             `bson:"to" json:"to"`
	Pred     float64            `bson:"pred" json:"predicted"`
	Low      float64            `bson:"low" json:"low"`
	High     float64            `bson:"high" json:"high"`
	Raw      float64            `bson:"raw" json:"raw"` // before the learned correction
	Models   map[string]float64 `bson:"mods,omitempty" json:"-"`
	Status   string             `bson:"st" json:"status"` // pending | done
	Actual   float64            `bson:"act,omitempty" json:"actual"`
	Error    float64            `bson:"err,omitempty" json:"error"` // |predicted − actual| / |actual|
	Hit      bool               `bson:"hit,omitempty" json:"hit"`
	JudgedAt *time.Time         `bson:"e_at,omitempty" json:"judgedAt,omitempty"`
	MadeAt   time.Time          `bson:"c_at" json:"-"`
}

func (a *App) fcCol() *docdb.Collection { return a.statsDB().Collection("fc_predictions") }

// ensureForecastIndexes: pending predictions are found by their last day, checked ones newest first.
func (a *App) ensureForecastIndexes(ctx context.Context) error {
	_, err := a.fcCol().Indexes().CreateMany(ctx, []docdb.IndexModel{
		{Keys: bson.D{{Key: "tid", Value: 1}, {Key: "c", Value: 1}, {Key: "st", Value: 1}, {Key: "to", Value: 1}}},
		{Keys: bson.D{{Key: "tid", Value: 1}, {Key: "c", Value: 1}, {Key: "st", Value: 1}, {Key: "e_at", Value: -1}}},
		{Keys: bson.D{{Key: "tid", Value: 1}, {Key: "c", Value: 1}, {Key: "st", Value: 1}, {Key: "hit", Value: 1}}},
	})
	return err
}

func fcID(parts ...string) string {
	h := sha256.Sum256([]byte(strings.Join(parts, "|")))
	return hex.EncodeToString(h[:12])
}

// ---------- Small statistics ----------

func fcMean(y []float64, from, to int) float64 {
	from, to = max(from, 0), min(to, len(y)-1)
	s, n := 0.0, 0
	for i := from; i <= to; i++ {
		s += y[i]
		n++
	}
	if n == 0 {
		return 0
	}
	return s / float64(n)
}

// fcMeanPos is the mean of the positive values (known prices) in a span.
func fcMeanPos(y []float64, from, to int) float64 {
	from, to = max(from, 0), min(to, len(y)-1)
	s, n := 0.0, 0
	for i := from; i <= to; i++ {
		if y[i] > 0 {
			s += y[i]
			n++
		}
	}
	if n == 0 {
		return 0
	}
	return s / float64(n)
}

func fcPearson(x, y []float64) float64 {
	n := float64(len(x))
	if len(x) < 3 || len(x) != len(y) {
		return 0
	}
	mx, my := algorithms.Mean(x), algorithms.Mean(y)
	var sxy, sxx, syy float64
	for i := range x {
		sxy += (x[i] - mx) * (y[i] - my)
		sxx += (x[i] - mx) * (x[i] - mx)
		syy += (y[i] - my) * (y[i] - my)
	}
	if sxx <= 0 || syy <= 0 || n < 3 {
		return 0
	}
	return sxy / math.Sqrt(sxx*syy)
}

// fcCorrP is the two-sided p-value of a correlation r over n pairs (t-test, normal tail).
func fcCorrP(r float64, n int) float64 {
	if n < 4 || math.Abs(r) >= 1 {
		return 1
	}
	t := r * math.Sqrt(float64(n-2)/(1-r*r))
	return math.Erfc(math.Abs(t) / math.Sqrt2)
}

// fcSolve solves A x = b by Gaussian elimination with partial pivoting; nil when A is singular.
func fcSolve(A [][]float64, b []float64) []float64 {
	n := len(b)
	m := make([][]float64, n)
	for i := range A {
		m[i] = append(slices.Clone(A[i]), b[i])
	}
	for col := 0; col < n; col++ {
		p := col
		for r := col + 1; r < n; r++ {
			if math.Abs(m[r][col]) > math.Abs(m[p][col]) {
				p = r
			}
		}
		if math.Abs(m[p][col]) < 1e-12 {
			return nil
		}
		m[col], m[p] = m[p], m[col]
		for r := 0; r < n; r++ {
			if r == col {
				continue
			}
			f := m[r][col] / m[col][col]
			for c := col; c <= n; c++ {
				m[r][c] -= f * m[col][c]
			}
		}
	}
	x := make([]float64, n)
	for i := range x {
		x[i] = m[i][n] / m[i][i]
	}
	return x
}

// fcOLS fits y on X (rows with an intercept column first) by least squares; it returns the coefficients, their
// two-sided p-values and R². ok false with too few rows or a singular fit.
func fcOLS(X [][]float64, y []float64) (beta, p []float64, r2 float64, ok bool) {
	n, k := len(X), 0
	if n > 0 {
		k = len(X[0])
	}
	if n <= k+2 {
		return nil, nil, 0, false
	}
	xtx := make([][]float64, k)
	for i := range xtx {
		xtx[i] = make([]float64, k)
	}
	xty := make([]float64, k)
	for r, row := range X {
		for i := 0; i < k; i++ {
			xty[i] += row[i] * y[r]
			for j := 0; j < k; j++ {
				xtx[i][j] += row[i] * row[j]
			}
		}
	}
	if beta = fcSolve(xtx, xty); beta == nil {
		return nil, nil, 0, false
	}
	my := algorithms.Mean(y)
	var rss, tss float64
	for r, row := range X {
		f := 0.0
		for i := range row {
			f += beta[i] * row[i]
		}
		rss += (y[r] - f) * (y[r] - f)
		tss += (y[r] - my) * (y[r] - my)
	}
	if tss > 0 {
		r2 = 1 - rss/tss
	}
	s2 := rss / float64(n-k)
	p = make([]float64, k)
	for j := range p {
		e := make([]float64, k)
		e[j] = 1
		col := fcSolve(xtx, e)
		p[j] = 1
		if col != nil && col[j] > 0 && s2 > 0 {
			p[j] = math.Erfc(math.Abs(beta[j]/math.Sqrt(s2*col[j])) / math.Sqrt2)
		}
	}
	return beta, p, r2, true
}

// ---------- Sales models ----------

// fcCtx is what the sales models read at an origin: the series, the MCX price of each day (0 unknown), the weekday
// factors, the fitted regression, the weekly price elasticity and, for the live forecast, the price expected ahead.
type fcCtx struct {
	start   int
	y       []float64
	price   []float64
	f       [7]float64
	ridge   *fcRidge
	beta    float64
	hasBeta bool
	ahead   func(day int) float64
}

type fcSalesModel struct {
	key, name string
	path      func(c *fcCtx, o int) []float64
}

var fcSalesModels = []fcSalesModel{
	{"same", "Same weekday, last 4 weeks", fcSameWeekday},
	{"avg28", "28-day average", fcAverage28},
	{"level", "Smoothed level", fcSmoothed},
	{"trend", "Damped trend", fcDampedTrend},
	{"ridge", "Price regression", fcRidgePath},
	{"priceavg", "Price-adjusted average", fcPriceAdjusted},
}

// fcWeekdayFactors are each weekday's sales against the average day over the 26 weeks to o, pulled toward 1 when
// a weekday has been seen few times.
func fcWeekdayFactors(y []float64, start, o int) [7]float64 {
	var sum, cnt [7]float64
	total, n := 0.0, 0.0
	for i := max(0, o-181); i <= o; i++ {
		w := weekdayOfDay(start + i)
		sum[w] += y[i]
		cnt[w]++
		total += y[i]
		n++
	}
	f := [7]float64{1, 1, 1, 1, 1, 1, 1}
	if n == 0 || total <= 0 {
		return f
	}
	mean := total / n
	for w := range f {
		if cnt[w] > 0 {
			raw := sum[w] / cnt[w] / mean
			f[w] = 1 + (raw-1)*cnt[w]/(cnt[w]+4)
		}
	}
	return f
}

func (c *fcCtx) wf(i int) float64 { return c.f[weekdayOfDay(c.start+i)] }

func fcSameWeekday(c *fcCtx, o int) []float64 {
	out := make([]float64, fcH)
	for h := 1; h <= fcH; h++ {
		k := (h + 6) / 7
		s, n := 0.0, 0.0
		for j := 0; j < 4; j++ {
			if i := o + h - 7*(k+j); i >= 0 {
				s += c.y[i]
				n++
			}
		}
		if n > 0 {
			out[h-1] = s / n
		}
	}
	return out
}

func fcAverage28(c *fcCtx, o int) []float64 {
	level := fcMean(c.y, o-27, o)
	out := make([]float64, fcH)
	for h := 1; h <= fcH; h++ {
		out[h-1] = level * c.wf(o+h)
	}
	return out
}

// deseason walks the 180 days to o with the weekday taken out, calling step with each day's level-free value.
func (c *fcCtx) deseason(o int, step func(v float64)) {
	for i := max(0, o-179); i <= o; i++ {
		if f := c.wf(i); f >= 0.05 {
			step(c.y[i] / f)
		}
	}
}

func fcSmoothed(c *fcCtx, o int) []float64 {
	level := fcMean(c.y, o-179, o-166)
	c.deseason(o, func(v float64) { level += 0.08 * (v - level) })
	out := make([]float64, fcH)
	for h := 1; h <= fcH; h++ {
		out[h-1] = max(0, level*c.wf(o+h))
	}
	return out
}

func fcDampedTrend(c *fcCtx, o int) []float64 {
	const alpha, beta, phi = 0.12, 0.02, 0.9
	level, trend, first := fcMean(c.y, o-179, o-166), 0.0, true
	c.deseason(o, func(v float64) {
		if first {
			first = false
			return
		}
		prev := level
		level = alpha*v + (1-alpha)*(level+phi*trend)
		trend = beta*(level-prev) + (1-beta)*phi*trend
	})
	out := make([]float64, fcH)
	damp := 0.0
	for h := 1; h <= fcH; h++ {
		damp += math.Pow(phi, float64(h))
		out[h-1] = max(0, (level+damp*trend)*c.wf(o+h))
	}
	return out
}

func fcPriceAdjusted(c *fcCtx, o int) []float64 {
	out := fcAverage28(c, o)
	p28 := fcMeanPos(c.price, o-27, o)
	if !c.hasBeta || p28 <= 0 || c.price[o] <= 0 {
		return out
	}
	for h := 1; h <= fcH; h++ {
		p := c.price[o]
		if c.ahead != nil {
			if v := c.ahead(c.start + o + h); v > 0 {
				p = v
			}
		}
		out[h-1] *= algorithms.Clamp(math.Exp(c.beta*math.Log(p/p28)), 0.6, 1.6)
	}
	return out
}

// fcRidge is the price regression: one day's sales from its weekday, its part of the month, the last 7, 28 and 91
// days' sales, how far ahead it is, and the price's level against its year and its moves over 7 and 30 days.
type fcRidge struct {
	beta, mean, sd []float64
	scale          float64
	priceCoef      float64 // sales (as a share of an average day) for one log unit of price above the year's average
}

const fcFeatures = 16

func (c *fcCtx) features(o, h int, x []float64) {
	clear(x)
	t := c.start + o + h
	x[0] = 1
	if w := weekdayOfDay(t); w < 6 {
		x[1+w] = 1
	}
	if dom := dayTime(t).Day(); dom > 20 {
		x[8] = 1
	} else if dom > 10 {
		x[7] = 1
	}
	x[9], x[10], x[11] = fcMean(c.y, o-6, o), fcMean(c.y, o-27, o), fcMean(c.y, o-90, o)
	x[12] = float64(min(h, 31))
	if p := c.price[o]; p > 0 {
		if pm := fcMeanPos(c.price, o-364, o); pm > 0 {
			x[13] = math.Log(p / pm)
		}
		if p7 := c.price[max(0, o-7)]; p7 > 0 {
			x[14] = math.Log(p / p7)
		}
		if p30 := c.price[max(0, o-30)]; p30 > 0 {
			x[15] = math.Log(p / p30)
		}
	}
}

// fitRidge fits the regression on what was known by day until (every target on or before it).
func (c *fcCtx) fitRidge(until int) *fcRidge {
	scale := fcMean(c.y, 0, until)
	if until < 90 || scale <= 0 {
		return nil
	}
	var rows [][]float64
	var ys []float64
	for o := 28; o < until; o += 2 {
		for h := 1; h <= 31 && o+h <= until; h += 2 {
			x := make([]float64, fcFeatures)
			c.features(o, h, x)
			rows = append(rows, x)
			ys = append(ys, c.y[o+h]/scale)
		}
	}
	if len(rows) < 150 {
		return nil
	}
	r := &fcRidge{mean: make([]float64, fcFeatures), sd: make([]float64, fcFeatures), scale: scale}
	for j := 9; j < fcFeatures; j++ {
		col := make([]float64, len(rows))
		for i, x := range rows {
			col[i] = x[j]
		}
		r.mean[j], r.sd[j] = algorithms.Mean(col), math.Sqrt(algorithms.Var(col))
	}
	xtx := make([][]float64, fcFeatures)
	for i := range xtx {
		xtx[i] = make([]float64, fcFeatures)
	}
	xty := make([]float64, fcFeatures)
	for i, x := range rows {
		r.standard(x)
		for a := range x {
			xty[a] += x[a] * ys[i]
			for b := range x {
				xtx[a][b] += x[a] * x[b]
			}
		}
	}
	// A light penalty on everything but the intercept keeps the fit steady when features move together.
	lambda := 0.002 * float64(len(rows))
	for j := 1; j < fcFeatures; j++ {
		xtx[j][j] += lambda
	}
	if r.beta = fcSolve(xtx, xty); r.beta == nil {
		return nil
	}
	if r.sd[13] > 0 {
		r.priceCoef = r.beta[13] / r.sd[13]
	}
	return r
}

func (r *fcRidge) standard(x []float64) {
	for j := 9; j < fcFeatures; j++ {
		if r.sd[j] > 1e-9 {
			x[j] = (x[j] - r.mean[j]) / r.sd[j]
		} else {
			x[j] = 0
		}
	}
}

func fcRidgePath(c *fcCtx, o int) []float64 {
	if c.ridge == nil {
		return fcAverage28(c, o)
	}
	out := make([]float64, fcH)
	x := make([]float64, fcFeatures)
	for h := 1; h <= fcH; h++ {
		c.features(o, h, x)
		c.ridge.standard(x)
		v := 0.0
		for j := range x {
			v += c.ridge.beta[j] * x[j]
		}
		out[h-1] = max(0, v*c.ridge.scale)
	}
	return out
}

// fcWeeks sums the series and averages the price by Monday-to-Sunday weeks within [from, to], keeping whole weeks
// with a price on at least five days.
func fcWeeks(start int, y, price []float64, from, to int) (keys []int, sums, prices []float64) {
	type wk struct{ sum, p, np, days float64 }
	byWeek := map[int]*wk{}
	for i := max(from, 0); i <= min(to, len(y)-1); i++ {
		k := (start + i + 3) / 7
		w := byWeek[k]
		if w == nil {
			w = &wk{}
			byWeek[k] = w
		}
		w.sum += y[i]
		w.days++
		if price[i] > 0 {
			w.p += price[i]
			w.np++
		}
	}
	for k, w := range byWeek {
		if w.days == 7 && w.np >= 5 {
			keys = append(keys, k)
		}
	}
	slices.Sort(keys)
	for _, k := range keys {
		w := byWeek[k]
		sums = append(sums, w.sum)
		prices = append(prices, w.p/w.np)
	}
	return
}

// fcElasticity fits log weekly sales on log weekly price and a time trend over [from, to]: how many % sales move for
// 1% on the price, its p-value, R² and the weeks used.
func fcElasticity(start int, y, price []float64, from, to int) (beta, p, r2 float64, weeks int, ok bool) {
	keys, sums, prices := fcWeeks(start, y, price, from, to)
	var X [][]float64
	var ly []float64
	for i := range keys {
		if sums[i] > 0 && prices[i] > 0 {
			X = append(X, []float64{1, math.Log(prices[i]), float64(keys[i]-keys[0]) / 52})
			ly = append(ly, math.Log(sums[i]))
		}
	}
	if len(X) < 12 {
		return 0, 1, 0, len(X), false
	}
	b, ps, r2, fit := fcOLS(X, ly)
	if !fit {
		return 0, 1, 0, len(X), false
	}
	return b[1], ps[1], r2, len(X), true
}

// betaUntil is the elasticity the price-adjusted model uses at an origin: the fit to that day, trusted less as its
// p-value grows (none at 0.5 or more) and kept within ±3.
func (c *fcCtx) betaUntil(o int) (float64, bool) {
	b, p, _, _, ok := fcElasticity(c.start, c.y, c.price, max(0, o-729), o)
	if !ok {
		return 0, false
	}
	return algorithms.Clamp(b, -3, 3) * max(0, 1-p/0.5), true
}

// ---------- Live results of saved predictions ----------

// fcLive is what the saved predictions of one kind, measure and horizon showed once checked.
type fcLive struct {
	judged, hits int
	absErr, act  float64            // sales: summed misses and actuals
	pctErr       float64            // price: summed shares off
	raw          float64            // sales: summed raw predictions; price: summed log(actual/raw)
	models       map[string]float64 // sales: summed misses; price: summed shares off
	modelN       map[string]int
}

func (l *fcLive) err(kind string) float64 {
	if kind == "price" {
		return l.pctErr / float64(max(l.judged, 1))
	}
	if l.act <= 0 {
		return 1
	}
	return l.absErr / l.act
}

func (l *fcLive) modelErr(kind, key string) (float64, int) {
	n := l.modelN[key]
	if n == 0 {
		return 0, 0
	}
	if kind == "price" {
		return l.models[key] / float64(n), n
	}
	if l.act <= 0 {
		return 1, n
	}
	return l.models[key] / l.act, n
}

// bias is the bounded correction the checked predictions call for: sales by the ratio of actual to raw predictions,
// the price by their mean log ratio, both pulled toward none until ten have been checked.
func (l *fcLive) bias(kind string) float64 {
	if l == nil || l.judged == 0 {
		return 1
	}
	k := float64(l.judged) / float64(l.judged+10)
	if kind == "price" {
		return math.Exp(algorithms.Clamp(l.raw/float64(l.judged)*k, -0.05, 0.05))
	}
	if l.raw <= 0 {
		return 1
	}
	return algorithms.Clamp(1+(l.act/l.raw-1)*k, 0.75, 1.33)
}

// ---------- Sales forecast ----------

// fcSalesFor backtests the models on the company's past, weighs them by horizon, and predicts.
func fcSalesFor(c *fcCtx, live map[string]*fcLive, kind, measure string) *fcSales {
	y, start, ahead := c.y, c.start, c.ahead
	T := len(y)
	out := &fcSales{Horizons: []fcHorizon{}, Days: []fcDay{}, History: []fcDay{}}
	saleDays := 0
	for _, v := range y {
		if (kind == "profit" && v != 0) || (kind != "profit" && v > 0) {
			saleDays++
		}
	}
	if T < 35 || saleDays < 14 {
		out.Reason = "Predictions start after five weeks of history with at least 14 days of sales."
		return out
	}
	nM := len(fcSalesModels)
	type sample struct {
		hz   int
		sums []float64
		act  float64
	}
	type daySample struct {
		h    int
		vals []float64
		act  float64
	}
	var samples []sample
	var days []daySample
	// Origins every third day over the last 270, oldest first, so the regression and elasticity refitted along the way
	// only ever know the past of the origins they serve.
	first := max(56, T-3-270)
	k := 0
	for o := first; o <= T-3; o += 3 {
		if k%4 == 0 {
			c.ridge = c.fitRidge(o)
			c.beta, c.hasBeta = c.betaUntil(o)
		}
		k++
		c.f, c.ahead = fcWeekdayFactors(y, start, o), nil
		paths := make([][]float64, nM)
		for m, model := range fcSalesModels {
			paths[m] = model.path(c, o)
		}
		for hz, key := range fcHorizonKeys {
			from, to := fcWindow(key, start, o)
			if to > T-1 || to-o > fcH {
				continue
			}
			s := sample{hz: hz, sums: make([]float64, nM)}
			for i := from; i <= to; i++ {
				s.act += y[i]
				for m := range paths {
					s.sums[m] += paths[m][i-o-1]
				}
			}
			samples = append(samples, s)
		}
		for h := 2; h <= 31 && o+h <= T-1; h++ {
			d := daySample{h: h, vals: make([]float64, nM), act: y[o+h]}
			for m := range paths {
				d.vals[m] = paths[m][h-1]
			}
			days = append(days, d)
		}
	}
	// Each horizon's errors and weights: backtest error joined by the live error of saved predictions.
	weights := make([][]float64, len(fcHorizonKeys))
	errs := make([][]float64, len(fcHorizonKeys))
	tests := make([]int, len(fcHorizonKeys))
	ensErr := make([]float64, len(fcHorizonKeys))
	q10, q90 := make([]float64, len(fcHorizonKeys)), make([]float64, len(fcHorizonKeys))
	for hz, key := range fcHorizonKeys {
		abs, act := make([]float64, nM), 0.0
		for _, s := range samples {
			if s.hz != hz {
				continue
			}
			tests[hz]++
			act += s.act
			for m := range abs {
				abs[m] += math.Abs(s.sums[m] - s.act)
			}
		}
		errs[hz], weights[hz] = make([]float64, nM), make([]float64, nM)
		l := live[kind+":"+measure+":"+key]
		total := 0.0
		for m, model := range fcSalesModels {
			e := -1.0
			if tests[hz] >= 4 && math.Abs(act) > 0 {
				e = abs[m] / math.Abs(act)
			}
			errs[hz][m] = e
			blended := e
			if l != nil {
				if le, n := l.modelErr(kind, model.key); n > 0 {
					lam := float64(n) / float64(n+8)
					if e < 0 {
						blended = le
					} else {
						blended = (1-lam)*e + lam*le
					}
				}
			}
			w := 1.0
			if blended >= 0 {
				w = 1 / math.Pow(max(blended, 0.03), 2)
			}
			weights[hz][m] = w
			total += w
		}
		for m := range weights[hz] {
			weights[hz][m] /= total
		}
		var ratios []float64
		ensAbs := 0.0
		for _, s := range samples {
			if s.hz != hz {
				continue
			}
			ens := 0.0
			for m := range s.sums {
				ens += weights[hz][m] * s.sums[m]
			}
			ensAbs += math.Abs(ens - s.act)
			if ens > 0 {
				ratios = append(ratios, s.act/ens)
			}
		}
		ensErr[hz] = -1
		if tests[hz] >= 4 && math.Abs(act) > 0 {
			ensErr[hz] = ensAbs / math.Abs(act)
		}
		if len(ratios) >= 8 {
			q10[hz], q90[hz] = algorithms.Quantile(ratios, 0.1), algorithms.Quantile(ratios, 0.9)
		} else {
			e := ensErr[hz]
			if e < 0 {
				e = 0.5
			}
			q10[hz], q90[hz] = max(0, 1-z80*e), 1+z80*e
		}
	}
	// Single days' ranges: the backtests' misses on single days, by how far ahead the day was.
	r10, r90 := map[int]float64{}, map[int]float64{}
	for _, b := range []int{0, 1, 3} {
		var res []float64
		for _, d := range days {
			if fcBucket(d.h) != b {
				continue
			}
			ens := 0.0
			for m := range d.vals {
				ens += weights[b][m] * d.vals[m]
			}
			res = append(res, d.act-ens)
		}
		if len(res) >= 10 {
			r10[b], r90[b] = algorithms.Quantile(res, 0.1), algorithms.Quantile(res, 0.9)
		}
	}
	// The prediction from yesterday, the last whole day, with the price expected ahead.
	o := T - 1
	c.ahead = ahead
	c.ridge = c.fitRidge(o)
	c.beta, c.hasBeta = c.betaUntil(o)
	c.f = fcWeekdayFactors(y, start, o)
	paths := make([][]float64, nM)
	for m, model := range fcSalesModels {
		paths[m] = model.path(c, o)
	}
	blend := func(b, h int) float64 {
		v := 0.0
		for m := range paths {
			v += weights[b][m] * paths[m][h-1]
		}
		return v
	}
	biasOf := func(hz int) float64 { return live[kind+":"+measure+":"+fcHorizonKeys[hz]].bias(kind) }
	out.TodayValue = blend(0, 1) * biasOf(0)
	for hz, key := range fcHorizonKeys {
		from, to := fcWindow(key, start, o)
		h := fcHorizon{Key: key, From: dayString(start + from), To: dayString(start + to), Error: ensErr[hz], Tests: tests[hz], Bias: biasOf(hz), Models: []fcModel{}}
		raw := 0.0
		for m, model := range fcSalesModels {
			v := 0.0
			for i := from; i <= to; i++ {
				v += paths[m][i-o-1]
			}
			raw += weights[hz][m] * v
			fm := fcModel{Key: model.key, Name: model.name, Weight: weights[hz][m], Error: errs[hz][m], Value: v}
			if l := live[kind+":"+measure+":"+key]; l != nil {
				if le, n := l.modelErr(kind, model.key); n > 0 {
					fm.Live = &le
				}
			}
			h.Models = append(h.Models, fm)
		}
		h.Value = raw * h.Bias
		h.Low, h.High = h.Value*q10[hz], h.Value*q90[hz]
		n := to - from + 1
		for i := max(0, T-n); i < T; i++ {
			h.Last += y[i]
		}
		if l := live[kind+":"+measure+":"+key]; l != nil && l.judged > 0 {
			e := l.err(kind)
			h.Live, h.Hits, h.Judged = &e, l.hits, l.judged
		}
		out.Horizons = append(out.Horizons, h)
	}
	for h := 2; h <= 31; h++ {
		b := fcBucket(h)
		v := blend(b, h) * biasOf(b)
		d := fcDay{Day: dayString(start + o + h), Value: v, Low: v * q10[0], High: v * q90[0]}
		if lo, found := r10[b]; found {
			if kind == "sales" {
				d.Low, d.High = max(0, v+lo*biasOf(b)), max(v, v+r90[b]*biasOf(b))
			} else {
				d.Low, d.High = v+lo*biasOf(b), max(v, v+r90[b]*biasOf(b))
			}
		}
		if c.ahead != nil {
			d.Price = int64(math.Round(c.ahead(start + o + h)))
		}
		out.Days = append(out.Days, d)
	}
	for i := max(0, T-60); i < T; i++ {
		v := y[i]
		out.History = append(out.History, fcDay{Day: dayString(start + i), Actual: &v, Price: int64(math.Round(c.price[i]))})
	}
	if c.ridge != nil && c.price[o] > 0 && c.ridge.priceCoef != 0 {
		e := fin(c.ridge.priceCoef * math.Log(1.01))
		out.PriceEffect = &e
	}
	finHorizons(out.Horizons)
	finDays(out.Days)
	out.TodayValue = fin(out.TodayValue)
	out.Ready = true
	return out
}

// ---------- Price forecast ----------

type fcPriceModel struct {
	key, name string
	path      func(lp []float64, o int) []float64 // log prices for h = 1..fcH
}

var fcPriceModels = []fcPriceModel{
	{"last", "Last price holds", func(lp []float64, o int) []float64 {
		out := make([]float64, fcH)
		for h := range out {
			out[h] = lp[o]
		}
		return out
	}},
	{"drift", "90-day drift", func(lp []float64, o int) []float64 {
		mu := (lp[o] - lp[max(0, o-90)]) / float64(min(90, max(o, 1)))
		out := make([]float64, fcH)
		for h := range out {
			out[h] = lp[o] + mu*float64(h+1)
		}
		return out
	}},
	{"holt", "Damped trend", func(lp []float64, o int) []float64 {
		const alpha, beta, phi = 0.4, 0.03, 0.97
		from := max(0, o-179)
		level, trend := lp[from], 0.0
		for i := from + 1; i <= o; i++ {
			prev := level
			level = alpha*lp[i] + (1-alpha)*(level+phi*trend)
			trend = beta*(level-prev) + (1-beta)*phi*trend
		}
		out := make([]float64, fcH)
		damp := 0.0
		for h := range out {
			damp += math.Pow(phi, float64(h+1))
			out[h] = level + damp*trend
		}
		return out
	}},
	{"revert", "Pull to 60-day average", func(lp []float64, o int) []float64 {
		m := fcMean(lp, o-59, o)
		var sxy, sxx float64
		for i := max(1, o-119); i <= o; i++ {
			sxy += (lp[i] - m) * (lp[i-1] - m)
			sxx += (lp[i-1] - m) * (lp[i-1] - m)
		}
		rho := 0.97
		if sxx > 0 {
			rho = algorithms.Clamp(sxy/sxx, 0.9, 0.999)
		}
		out := make([]float64, fcH)
		for h := range out {
			out[h] = m + (lp[o]-m)*math.Pow(rho, float64(h+1))
		}
		return out
	}},
}

// fcPriceWindow is a price horizon's target days from an origin day number: the next session (a weekday), the close
// 15 and 30 days on, and the average over next calendar month.
func fcPriceWindow(key string, day int) (from, to int) {
	switch key {
	case "day":
		d := day + 1
		for weekdayOfDay(d) >= 5 {
			d++
		}
		return d, d
	case "15d":
		return day + 15, day + 15
	case "30d":
		return day + 30, day + 30
	}
	t := dayTime(day)
	first := time.Date(t.Year(), t.Month()+1, 1, 0, 0, 0, 0, time.UTC)
	return int(first.Unix() / 86400), int(first.AddDate(0, 1, -1).Unix() / 86400)
}

// fcPriceFor backtests the price models on the stored closes and predicts the price; it also returns the expected
// price of any day ahead, which the price-adjusted sales model reads.
func fcPriceFor(closes []mcxDay, today int, live map[string]*fcLive) (*fcPrice, func(day int) float64) {
	closes = slices.DeleteFunc(slices.Clone(closes), func(d mcxDay) bool { return d.Close <= 0 })
	if len(closes) < 30 {
		return nil, nil
	}
	first, _ := dayNumber(closes[0].Day)
	n := today - first + 1
	if n < 30 {
		return nil, nil
	}
	lp, raw := make([]float64, n), make([]float64, n)
	byDay := map[int]int64{}
	for _, d := range closes {
		if k, ok := dayNumber(d.Day); ok && d.Close > 0 {
			byDay[k] = d.Close
		}
	}
	cur := float64(closes[0].Close)
	for i := range lp {
		if v, ok := byDay[first+i]; ok {
			cur = float64(v)
		}
		raw[i], lp[i] = cur, math.Log(cur)
	}
	// A session's usual move: the spread of log changes between distinct closes over the last 60 sessions.
	var rets []float64
	prev := 0.0
	for _, d := range closes[max(0, len(closes)-61):] {
		if prev > 0 && d.Close > 0 {
			rets = append(rets, math.Log(float64(d.Close)/prev))
		}
		prev = float64(d.Close)
	}
	vol := 0.0
	if len(rets) >= 2 {
		vol = fin(math.Sqrt(algorithms.Var(rets)))
	}
	nM := len(fcPriceModels)
	type sample struct {
		hz   int
		logs []float64
		act  float64
	}
	var samples []sample
	o := n - 1
	for oo := max(120, o-365); oo <= o-1; oo += 2 {
		paths := make([][]float64, nM)
		for m, model := range fcPriceModels {
			paths[m] = model.path(lp, oo)
		}
		for hz, key := range fcHorizonKeys {
			from, to := fcPriceWindow(key, first+oo)
			if to-first > o || to-first-oo > fcH {
				continue
			}
			s := sample{hz: hz, logs: make([]float64, nM)}
			for d := from; d <= to; d++ {
				s.act += raw[d-first]
				for m := range paths {
					s.logs[m] += math.Exp(paths[m][d-first-oo-1])
				}
			}
			cnt := float64(to - from + 1)
			s.act /= cnt
			for m := range s.logs {
				s.logs[m] = math.Log(s.logs[m] / cnt)
			}
			samples = append(samples, s)
		}
	}
	out := &fcPrice{Symbol: closes[len(closes)-1].Sym, Expiry: closes[len(closes)-1].Exp, Vol: vol, Horizons: []fcHorizon{}, Days: []fcDay{}, Hours: []fcPoint{}, Past: []fcPoint{}}
	weights := make([][]float64, len(fcHorizonKeys))
	paths := make([][]float64, nM)
	for m, model := range fcPriceModels {
		paths[m] = model.path(lp, o)
	}
	for hz, key := range fcHorizonKeys {
		l := live["price:kg:"+key]
		errs := make([]float64, nM)
		cnt := 0
		for _, s := range samples {
			if s.hz != hz {
				continue
			}
			cnt++
			for m := range errs {
				errs[m] += math.Abs(math.Exp(s.logs[m])/s.act - 1)
			}
		}
		weights[hz] = make([]float64, nM)
		total := 0.0
		for m, model := range fcPriceModels {
			e := -1.0
			if cnt >= 10 {
				e = errs[m] / float64(cnt)
			}
			errs[m] = e
			blended := e
			if l != nil {
				if le, k := l.modelErr("price", model.key); k > 0 {
					lam := float64(k) / float64(k+8)
					if e < 0 {
						blended = le
					} else {
						blended = (1-lam)*e + lam*le
					}
				}
			}
			w := 1.0
			if blended >= 0 {
				w = 1 / math.Pow(max(blended, 0.002), 2)
			}
			weights[hz][m] = w
			total += w
		}
		for m := range weights[hz] {
			weights[hz][m] /= total
		}
		var logRatios []float64
		ensErr := 0.0
		for _, s := range samples {
			if s.hz != hz {
				continue
			}
			ens := 0.0
			for m := range s.logs {
				ens += weights[hz][m] * s.logs[m]
			}
			logRatios = append(logRatios, math.Log(s.act)-ens)
			ensErr += math.Abs(s.act/math.Exp(ens) - 1)
		}
		from, to := fcPriceWindow(key, today)
		h := fcHorizon{Key: key, From: dayString(from), To: dayString(to), Last: raw[o], Error: -1, Tests: cnt, Bias: l.bias("price"), Models: []fcModel{}}
		if cnt >= 10 {
			h.Error = ensErr / float64(cnt)
		}
		logEns := 0.0
		for m, model := range fcPriceModels {
			v := 0.0
			for d := from; d <= to; d++ {
				v += math.Exp(paths[m][d-today-1])
			}
			v /= float64(to - from + 1)
			logEns += weights[hz][m] * math.Log(v)
			fm := fcModel{Key: model.key, Name: model.name, Weight: weights[hz][m], Error: errs[m], Value: v}
			if l != nil {
				if le, k := l.modelErr("price", model.key); k > 0 {
					fm.Live = &le
				}
			}
			h.Models = append(h.Models, fm)
		}
		h.Value = math.Exp(logEns) * h.Bias
		if len(logRatios) >= 15 {
			h.Low, h.High = h.Value*math.Exp(algorithms.Quantile(logRatios, 0.1)), h.Value*math.Exp(algorithms.Quantile(logRatios, 0.9))
		} else {
			spread := z80 * vol * math.Sqrt(float64(to-today))
			h.Low, h.High = h.Value*math.Exp(-spread), h.Value*math.Exp(spread)
		}
		if l != nil && l.judged > 0 {
			e := l.err("price")
			h.Live, h.Hits, h.Judged = &e, l.hits, l.judged
		}
		out.Horizons = append(out.Horizons, h)
	}
	path := make([]float64, fcH)
	for h := 1; h <= fcH; h++ {
		b := fcBucket(h)
		v := 0.0
		for m := range paths {
			v += weights[b][m] * paths[m][h-1]
		}
		path[h-1] = math.Exp(v) * out.Horizons[b].Bias
		if h <= 30 {
			spread := z80 * vol * math.Sqrt(float64(h))
			out.Days = append(out.Days, fcDay{Day: dayString(today + h), Value: path[h-1], Low: path[h-1] * math.Exp(-spread), High: path[h-1] * math.Exp(spread)})
		}
	}
	ahead := func(day int) float64 {
		if day <= today {
			if i := day - first; i >= 0 && i < n {
				return raw[i]
			}
			return 0
		}
		return path[min(day-today, fcH)-1]
	}
	at := func(back int) float64 { return raw[max(0, o-back)] }
	out.Now = int64(raw[o])
	out.Change7, out.Change30 = raw[o]/at(7)-1, raw[o]/at(30)-1
	if len(closes) >= 2 && closes[len(closes)-2].Close > 0 {
		out.Change1 = float64(closes[len(closes)-1].Close)/float64(closes[len(closes)-2].Close) - 1
	}
	for _, d := range closes {
		if k, _ := dayNumber(d.Day); k > today-366 {
			out.Past = append(out.Past, fcPoint{At: d.Day, P: d.Close})
		}
	}
	finHorizons(out.Horizons)
	finDays(out.Days)
	out.Change1, out.Change7, out.Change30 = fin(out.Change1), fin(out.Change7), fin(out.Change30)
	return out, ahead
}

// ---------- Relations ----------

// fcRelationsOf relates the company's sales to the MCX price over the last two years: weekly correlation and
// elasticity, sales on days the price rose, held or fell, the lag of price moves, price bands, and how purity, wastage,
// labour rate and products sell as the price changes.
func fcRelationsOf(b *aiBook, start int, weight, amount, bills, price []float64) fcRelations {
	rel := fcRelations{Moves: []fcMove{}, Lags: []fcLag{}, Bands: []fcBand{}, Purity: []fcGroup{}, Wastage: []fcGroup{}, Rates: []fcGroup{}, Products: []fcGroup{}}
	T := len(weight)
	from := max(0, T-730)
	priced := 0
	for i := from; i < T; i++ {
		if price[i] > 0 {
			priced++
		}
	}
	if priced < 30 {
		rel.Reason = "The relations start once a month of MCX prices overlaps your sales."
		return rel
	}
	if beta, p, r2, weeks, ok := fcElasticity(start, weight, price, from, T-1); ok {
		rel.Elasticity, rel.ElasticityP, rel.R2, rel.Weeks = beta, p, r2, weeks
	}
	if beta, p, _, _, ok := fcElasticity(start, amount, price, from, T-1); ok {
		rel.AmountElasticity, rel.AmountElasticityP = beta, p
	}
	keys, sums, prices := fcWeeks(start, weight, price, from, T-1)
	var lw, lpw []float64
	for i := range keys {
		if sums[i] > 0 {
			lw, lpw = append(lw, math.Log(sums[i])), append(lpw, math.Log(prices[i]))
		}
	}
	rel.Corr = fcPearson(lpw, lw)
	rel.CorrP = fcCorrP(rel.Corr, len(lw))
	if rel.Weeks == 0 {
		rel.Weeks = len(lw)
	}
	// A day's sales against a usual day: its weekday's factor times the 28 days before it.
	f := fcWeekdayFactors(weight, start, T-1)
	fa := fcWeekdayFactors(amount, start, T-1)
	index := func(y []float64, f [7]float64, i int) (float64, bool) {
		base := fcMean(y, i-28, i-1) * f[weekdayOfDay(start+i)]
		if i < 28 || base <= 0 {
			return 0, false
		}
		return y[i] / base, true
	}
	moves := map[string]*fcMove{"falling": {Key: "falling"}, "steady": {Key: "steady"}, "rising": {Key: "rising"}}
	for i := max(from, 29); i < T; i++ {
		if weekdayOfDay(start+i) >= 5 || price[i] <= 0 || price[i-1] <= 0 {
			continue
		}
		iw, ok1 := index(weight, f, i)
		ia, ok2 := index(amount, fa, i)
		if !ok1 || !ok2 {
			continue
		}
		r := price[i]/price[i-1] - 1
		key := "steady"
		if r < -0.004 {
			key = "falling"
		} else if r > 0.004 {
			key = "rising"
		}
		m := moves[key]
		m.Days++
		m.Index += iw
		m.Amount += ia
	}
	for _, key := range []string{"falling", "steady", "rising"} {
		m := moves[key]
		if m.Days > 0 {
			m.Index /= float64(m.Days)
			m.Amount /= float64(m.Days)
		}
		rel.Moves = append(rel.Moves, *m)
	}
	for _, k := range []int{1, 3, 7, 30} {
		var xs, ys []float64
		for i := max(from, 29+k); i < T; i++ {
			if price[i-1] <= 0 || price[i-1-k] <= 0 {
				continue
			}
			if iw, ok := index(weight, f, i); ok {
				xs, ys = append(xs, price[i-1]/price[i-1-k]-1), append(ys, iw)
			}
		}
		r := fcPearson(xs, ys)
		rel.Lags = append(rel.Lags, fcLag{Days: k, Corr: r, P: fcCorrP(r, len(xs)), N: len(xs)})
	}
	// Five price bands of equal days.
	var ps []float64
	for i := from; i < T; i++ {
		if price[i] > 0 {
			ps = append(ps, price[i])
		}
	}
	edges := []float64{}
	for q := 0; q <= 5; q++ {
		edges = append(edges, algorithms.Quantile(ps, float64(q)/5))
	}
	allW, allDays := 0.0, 0
	bands := make([]fcBand, 5)
	for i := from; i < T; i++ {
		if price[i] <= 0 {
			continue
		}
		k := 4
		for q := 1; q < 5; q++ {
			if price[i] < edges[q] {
				k = q - 1
				break
			}
		}
		bands[k].Days++
		bands[k].Weight += weight[i]
		bands[k].Amount += amount[i]
		bands[k].Bills += bills[i]
		allW += weight[i]
		allDays++
	}
	for k := range bands {
		bd := &bands[k]
		bd.From, bd.To = int64(edges[k]), int64(edges[k+1])
		if bd.Days > 0 {
			bd.Weight /= float64(bd.Days)
			bd.Amount /= float64(bd.Days)
			bd.Bills /= float64(bd.Days)
			if allW > 0 {
				bd.Index = bd.Weight / (allW / float64(allDays))
			}
			rel.Bands = append(rel.Bands, *bd)
		}
	}
	rel.Purity, rel.Wastage, rel.Rates, rel.RateType, rel.Products = fcGroups(b, start, from, T, price)
	rel.Corr, rel.CorrP, rel.Elasticity, rel.ElasticityP, rel.R2, rel.AmountElasticity, rel.AmountElasticityP = fin(rel.Corr), fin(rel.CorrP), fin(rel.Elasticity), fin(rel.ElasticityP), fin(rel.R2), fin(rel.AmountElasticity), fin(rel.AmountElasticityP)
	for i := range rel.Moves {
		rel.Moves[i].Index, rel.Moves[i].Amount = fin(rel.Moves[i].Index), fin(rel.Moves[i].Amount)
	}
	for i := range rel.Lags {
		rel.Lags[i].Corr, rel.Lags[i].P = fin(rel.Lags[i].Corr), fin(rel.Lags[i].P)
	}
	rel.Ready = true
	return rel
}

// fcGroups walks the sale lines of the last two years and groups them by touch, wastage, labour rate band and product.
func fcGroups(b *aiBook, start, from, T int, price []float64) (purity, wastage, rates []fcGroup, rateType string, products []fcGroup) {
	type acc struct {
		g      fcGroup
		pw     float64 // Σ weight × price
		tw, ww float64 // Σ weight × touch, × wastage
		bills  map[string]bool
		weeks  map[int]float64
	}
	type lineAt struct {
		l    Line
		bill string
		i    int
		sign float64
	}
	var lines []lineAt
	rateTypes := map[string]float64{}
	for _, r := range b.bills {
		s := saleSign(r)
		d, ok := dayNumber(r.Date)
		if s == 0 || !ok || d-start < from || d-start >= T || price[d-start] <= 0 {
			continue
		}
		for _, l := range r.Lines {
			if lineNet(l) == 0 && l.AmountPaise == 0 {
				continue
			}
			lines = append(lines, lineAt{l, r.ID, d - start, s})
			if l.RatePaise > 0 && l.RateType != "piece" {
				rateTypes[l.RateType] += float64(lineNet(l))
			}
		}
	}
	best := -1.0
	for t, w := range rateTypes {
		if w > best {
			best, rateType = w, t
		}
	}
	var rs []float64
	for _, x := range lines {
		if x.l.RatePaise > 0 && x.l.RateType == rateType {
			rs = append(rs, float64(x.l.RatePaise))
		}
	}
	// Few distinct rates (a shop's price list) group by the rate itself; many group into five bands of equal lines.
	distinct := slices.Compact(slices.Sorted(slices.Values(rs)))
	exactRates := len(distinct) <= 8
	rateEdges := []float64{}
	if !exactRates && len(rs) >= 10 {
		for q := 0; q <= 5; q++ {
			rateEdges = append(rateEdges, algorithms.Quantile(rs, float64(q)/5))
		}
	}
	totalW, totalPW := 0.0, 0.0
	weekTotal := map[int]float64{}
	groups := [4]map[string]*acc{{}, {}, {}, {}}
	add := func(g int, key string, x lineAt, from, to int64, label string) {
		a := groups[g][key]
		if a == nil {
			a = &acc{g: fcGroup{Key: key, From: from, To: to, Label: label}, bills: map[string]bool{}, weeks: map[int]float64{}}
			groups[g][key] = a
		}
		w := float64(lineNet(x.l)) * x.sign
		a.g.Weight += w
		a.g.Amount += float64(x.l.AmountPaise) * x.sign
		a.pw += w * price[x.i]
		a.tw += w * float64(x.l.TouchBps)
		a.ww += w * float64(x.l.WastageBps)
		a.bills[x.bill] = true
		a.weeks[(start+x.i+3)/7] += w
	}
	for _, x := range lines {
		w := float64(lineNet(x.l)) * x.sign
		totalW += w
		totalPW += w * price[x.i]
		weekTotal[(start+x.i+3)/7] += w
		if x.l.TouchBps > 0 {
			add(0, itoa(x.l.TouchBps), x, x.l.TouchBps, x.l.TouchBps, "")
		}
		add(1, itoa(x.l.WastageBps), x, x.l.WastageBps, x.l.WastageBps, "")
		if exactRates && x.l.RatePaise > 0 && x.l.RateType == rateType {
			add(2, itoa(x.l.RatePaise), x, x.l.RatePaise, x.l.RatePaise, "")
		} else if len(rateEdges) == 6 && x.l.RatePaise > 0 && x.l.RateType == rateType {
			k := 4
			for q := 1; q < 5; q++ {
				if float64(x.l.RatePaise) < rateEdges[q] {
					k = q - 1
					break
				}
			}
			add(2, itoa(int64(k)), x, int64(rateEdges[k]), int64(rateEdges[k+1]), "")
		}
		if x.l.ProductID != "" {
			name := x.l.Description
			if p, ok := b.byProduct[x.l.ProductID]; ok && p.Name != "" {
				name = p.Name
			}
			add(3, x.l.ProductID, x, 0, 0, name)
		}
	}
	if totalW <= 0 {
		return []fcGroup{}, []fcGroup{}, []fcGroup{}, rateType, []fcGroup{}
	}
	avgPrice := totalPW / totalW
	weekPrice := map[int]float64{}
	{
		keys, _, prices := fcWeeks(start, make([]float64, len(price)), price, from, T-1)
		for i, k := range keys {
			weekPrice[k] = prices[i]
		}
	}
	finish := func(g int, most int, byKey bool) []fcGroup {
		var list []fcGroup
		for _, a := range groups[g] {
			if a.g.Weight <= 0 {
				continue
			}
			x := &a.g
			x.Share, x.Bills, x.Weeks = x.Weight/totalW, len(a.bills), len(a.weeks)
			x.AvgPrice = a.pw / x.Weight
			x.PriceGap = x.AvgPrice/avgPrice - 1
			x.Touch, x.Wastage = a.tw/x.Weight, a.ww/x.Weight
			var shares, lps []float64
			for k, p := range weekPrice {
				if t := weekTotal[k]; t > 0 {
					shares, lps = append(shares, a.weeks[k]/t), append(lps, math.Log(p))
				}
			}
			x.Corr = fin(fcPearson(lps, shares))
			x.P = fin(fcCorrP(x.Corr, len(shares)))
			if len(shares) >= 12 && math.Abs(x.Corr) >= 0.25 && x.P < 0.1 {
				x.Lean = map[bool]string{true: "high", false: "low"}[x.Corr > 0]
			}
			list = append(list, *x)
		}
		slices.SortFunc(list, func(p, q fcGroup) int { return algorithms.CmpFloat(q.Weight, p.Weight) })
		if len(list) > most {
			list = list[:most]
		}
		if byKey {
			slices.SortFunc(list, func(p, q fcGroup) int { return int(q.From - p.From) })
		}
		if list == nil {
			list = []fcGroup{}
		}
		return list
	}
	return finish(0, 8, true), finish(1, 8, true), finish(2, 8, true), rateType, finish(3, 12, false)
}

func itoa(v int64) string { return strconv.FormatInt(v, 10) }

// fin keeps a figure JSON can carry: NaN and infinities (a ratio of nothing) become 0.
func fin(v float64) float64 {
	if math.IsNaN(v) || math.IsInf(v, 0) {
		return 0
	}
	return v
}

// finish makes every figure of a horizon list finite.
func finHorizons(hs []fcHorizon) {
	for i := range hs {
		h := &hs[i]
		h.Value, h.Low, h.High, h.Last, h.Error, h.Bias = fin(h.Value), fin(h.Low), fin(h.High), fin(h.Last), fin(h.Error), fin(h.Bias)
		for j := range h.Models {
			m := &h.Models[j]
			m.Weight, m.Error, m.Value = fin(m.Weight), fin(m.Error), fin(m.Value)
		}
	}
}

func finDays(ds []fcDay) {
	for i := range ds {
		ds[i].Value, ds[i].Low, ds[i].High = fin(ds[i].Value), fin(ds[i].Low), fin(ds[i].High)
	}
}

// ---------- Patterns ----------

func fcPatternsOf(start int, amount, weight, bills, price []float64) fcPatterns {
	var p fcPatterns
	T := len(amount)
	var cnt [7]float64
	for i := max(0, T-182); i < T; i++ {
		w := weekdayOfDay(start + i)
		p.Weekday[w] += amount[i]
		p.WeekdayWeight[w] += weight[i]
		cnt[w]++
	}
	for w := range cnt {
		if cnt[w] > 0 {
			p.Weekday[w] /= cnt[w]
			p.WeekdayWeight[w] /= cnt[w]
		}
	}
	var part, partN [3]float64
	for i := max(0, T-365); i < T; i++ {
		k := min((dayTime(start+i).Day()-1)/10, 2)
		part[k] += amount[i]
		partN[k]++
	}
	for k := range part {
		if partN[k] > 0 {
			p.MonthPart[k] = part[k] / partN[k]
		}
	}
	type month struct {
		m          fcMonth
		ps, pn     float64
		billsFloat float64
	}
	byMonth := map[string]*month{}
	var order []string
	todayM := dayTime(todayNumber()).Format("2006-01")
	for i := max(0, T-400); i <= T; i++ {
		key := dayTime(start + i).Format("2006-01")
		if i == T {
			key = todayM
		}
		m := byMonth[key]
		if m == nil {
			m = &month{m: fcMonth{Month: key}}
			byMonth[key] = m
			order = append(order, key)
		}
		if i < T {
			m.m.Amount += amount[i]
			m.m.Weight += weight[i]
			m.billsFloat += bills[i]
			if price[i] > 0 {
				m.ps += price[i]
				m.pn++
			}
		}
	}
	if len(order) > 12 {
		order = order[len(order)-12:]
	}
	for _, k := range order {
		m := byMonth[k]
		m.m.Bills = int(m.billsFloat)
		if m.pn > 0 {
			m.m.Price = int64(m.ps / m.pn)
		}
		p.Months = append(p.Months, m.m)
	}
	if p.Months == nil {
		p.Months = []fcMonth{}
	}
	var weeks, amounts []float64
	for e := T; e-7 >= 0 && len(weeks) < 26; e -= 7 {
		s, a := 0.0, 0.0
		for i := e - 7; i < e; i++ {
			s += weight[i]
			a += amount[i]
		}
		weeks, amounts = append(weeks, s), append(amounts, a)
	}
	slices.Reverse(weeks)
	slices.Reverse(amounts)
	p.Trend = algorithms.MannKendall(weeks)
	p.Trend.Tau, p.Trend.P, p.Trend.Slope = fin(p.Trend.Tau), fin(p.Trend.P), fin(p.Trend.Slope)
	if m := algorithms.Mean(weeks); m > 0 {
		p.TrendShare = fin(p.Trend.Slope / m)
	}
	at := algorithms.MannKendall(amounts)
	at.Tau, at.P, at.Slope = fin(at.Tau), fin(at.P), fin(at.Slope)
	p.AmountTrend = &at
	return p
}

// ---------- Saving and checking predictions ----------

// fcEvaluate checks the saved predictions whose last day has passed against what happened.
func (a *App) fcEvaluate(ctx context.Context, tid string, metal Metal, today int, start int, series map[string][]float64, priceOn func(day int) float64) {
	cur, err := a.fcCol().Find(ctx, bson.M{"tid": tid, "c": metal, "st": "pending", "to": bson.M{"$lt": dayString(today)}}, options.Find().SetLimit(800))
	if err != nil {
		log.Printf("predictions of %s: %v", tid, err)
		return
	}
	var docs []fcPredDoc
	if err := cur.All(ctx, &docs); err != nil {
		log.Printf("predictions of %s: %v", tid, err)
		return
	}
	now := time.Now().UTC().Truncate(time.Millisecond)
	var evalModels []docdb.WriteModel
	for _, d := range docs {
		from, ok1 := dayNumber(d.From)
		to, ok2 := dayNumber(d.To)
		if !ok1 || !ok2 {
			continue
		}
		act, known := 0.0, true
		switch d.Kind {
		case "sales":
			y := series[d.Measure]
			if y == nil {
				continue
			}
			for day := from; day <= to; day++ {
				if i := day - start; i >= 0 && i < len(y) {
					act += y[i]
				}
			}
		case "profit":
			y := series["profit:"+d.Measure]
			if y == nil {
				continue
			}
			for day := from; day <= to; day++ {
				if i := day - start; i >= 0 && i < len(y) {
					act += y[i]
				}
			}
		case "price":
			n := 0.0
			for day := from; day <= to; day++ {
				if p := priceOn(day); p > 0 {
					act += p
					n++
				}
			}
			if n == 0 {
				known = false
			} else {
				act /= n
			}
		}
		if !known {
			// No close was stored for those days (the price feed was down): such a prediction cannot be judged.
			if to < today-14 {
				evalModels = append(evalModels, docdb.NewUpdateOneModel().SetFilter(bson.M{"_id": d.ID, "tid": tid}).SetUpdate(bson.M{"$set": bson.M{"st": "void", "e_at": now}}))
			}
			continue
		}
		e := math.Abs(d.Pred-act) / max(math.Abs(act), 1)
		hit := act >= d.Low && act <= d.High
		evalModels = append(evalModels, docdb.NewUpdateOneModel().SetFilter(bson.M{"_id": d.ID, "tid": tid, "st": "pending"}).SetUpdate(bson.M{"$set": bson.M{"st": "done", "act": act, "err": e, "hit": hit, "e_at": now}}))
	}
	if len(evalModels) > 0 {
		if _, err := a.fcCol().BulkWrite(ctx, evalModels, options.BulkWrite().SetOrdered(false)); err != nil {
			log.Printf("predictions of %s: %v", tid, err)
		}
	}
}

// fcLiveStats reads the checked predictions (the latest 800) into each horizon's live results and the record.
func (a *App) fcLiveStats(ctx context.Context, tid string, metal Metal) (map[string]*fcLive, fcRecord) {
	live := map[string]*fcLive{}
	rec := fcRecord{Rows: []fcRecordRow{}, Recent: []fcPredDoc{}}
	col := a.fcCol()
	var wg sync.WaitGroup
	wg.Go(func() { rec.Saved, _ = col.CountDocuments(ctx, bson.M{"tid": tid, "c": metal}) })
	wg.Go(func() { rec.Pending, _ = col.CountDocuments(ctx, bson.M{"tid": tid, "c": metal, "st": "pending"}) })
	wg.Go(func() { rec.Judged, _ = col.CountDocuments(ctx, bson.M{"tid": tid, "c": metal, "st": "done"}) })
	wg.Go(func() { rec.Hits, _ = col.CountDocuments(ctx, bson.M{"tid": tid, "c": metal, "st": "done", "hit": true}) })
	wg.Wait()
	if rec.Judged > 0 {
		rec.Accuracy = float64(rec.Hits) / float64(rec.Judged)
	}
	cur, err := col.Find(ctx, bson.M{"tid": tid, "c": metal, "st": "done"}, options.Find().SetSort(bson.D{{Key: "e_at", Value: -1}}).SetLimit(800))
	if err != nil {
		return live, rec
	}
	var docs []fcPredDoc
	if cur.All(ctx, &docs) != nil {
		return live, rec
	}
	streakOpen := true
	for i, d := range docs {
		if i < 20 {
			rec.Recent = append(rec.Recent, d)
		}
		if d.Kind == "sales" && d.Measure == "amount" && d.Horizon == "day" && streakOpen {
			if d.Hit {
				rec.Streak++
			} else {
				streakOpen = false
			}
		}
		key := d.Kind + ":" + d.Measure + ":" + d.Horizon
		l := live[key]
		if l == nil {
			l = &fcLive{models: map[string]float64{}, modelN: map[string]int{}}
			live[key] = l
		}
		l.judged++
		if d.Hit {
			l.hits++
		}
		if d.Kind == "price" {
			if d.Actual > 0 && d.Raw > 0 {
				l.pctErr += math.Abs(d.Pred/d.Actual - 1)
				l.raw += math.Log(d.Actual / d.Raw)
			}
			for m, v := range d.Models {
				if d.Actual > 0 {
					l.models[m] += math.Abs(v/d.Actual - 1)
					l.modelN[m]++
				}
			}
			continue
		}
		l.absErr += math.Abs(d.Pred - d.Actual)
		l.act += math.Abs(d.Actual)
		l.raw += d.Raw
		for m, v := range d.Models {
			l.models[m] += math.Abs(v - d.Actual)
			l.modelN[m]++
		}
	}
	for key, l := range live {
		parts := strings.SplitN(key, ":", 3)
		rec.Rows = append(rec.Rows, fcRecordRow{Kind: parts[0], Measure: parts[1], Horizon: parts[2], Judged: l.judged, Hits: l.hits, Error: l.err(parts[0]), Bias: l.bias(parts[0])})
	}
	slices.SortFunc(rec.Rows, func(p, q fcRecordRow) int {
		return strings.Compare(p.Kind+p.Measure+itoa(int64(slices.Index(fcHorizonKeys, p.Horizon))), q.Kind+q.Measure+itoa(int64(slices.Index(fcHorizonKeys, q.Horizon))))
	})
	return live, rec
}

// fcSave keeps today's predictions; the first of the day stands, so a later look cannot rewrite what was predicted.
func (a *App) fcSave(ctx context.Context, tid string, metal Metal, today string, sales, profit map[string]*fcSales, price *fcPrice) {
	now := time.Now().UTC().Truncate(time.Millisecond)
	var models []docdb.WriteModel
	put := func(kind, measure string, h fcHorizon) {
		mods := map[string]float64{}
		for _, m := range h.Models {
			mods[m.Key] = m.Value
		}
		raw := h.Value
		if h.Bias > 0 {
			raw = h.Value / h.Bias
		}
		d := fcPredDoc{ID: fcID(tid, string(metal), today, kind, measure, h.Key), TenantID: tid, Metal: metal, Kind: kind, Measure: measure, Horizon: h.Key, Made: today, From: h.From, To: h.To, Pred: h.Value, Low: h.Low, High: h.High, Raw: raw, Models: mods, Status: "pending", MadeAt: now}
		models = append(models, docdb.NewUpdateOneModel().SetFilter(bson.M{"_id": d.ID}).SetUpdate(bson.M{"$setOnInsert": d}).SetUpsert(true))
	}
	for measure, s := range sales {
		if s != nil && s.Ready {
			for _, h := range s.Horizons {
				put("sales", measure, h)
			}
		}
	}
	for measure, p := range profit {
		if p != nil && p.Ready {
			for _, h := range p.Horizons {
				put("profit", measure, h)
			}
		}
	}
	if price != nil {
		for _, h := range price.Horizons {
			put("price", "kg", h)
		}
	}
	if len(models) == 0 {
		return
	}
	if _, err := a.fcCol().BulkWrite(ctx, models, options.BulkWrite().SetOrdered(false)); err != nil {
		log.Printf("saving predictions of %s: %v", tid, err)
	}
}

// ---------- The page ----------

// aiForecast: GET /api/ai/forecast?metal=&fresh=1 is the Predictions page: sales and the MCX price predicted by horizon,
// the relations between them, the patterns of the past and the record of earlier predictions. Like the AI page's
// forecasts it is for root and the people root lets in (fullAI).
func (a *App) aiForecast(c *gin.Context) {
	if !requireRead(c, "invoices") || !requireRead(c, "products") || !aiFullOnly(c) {
		return
	}
	metal, imitation, err := a.aiMetal(c)
	if err != nil {
		operationError(c, err)
		return
	}
	ctx, cancel := context.WithTimeout(c.Request.Context(), 2*time.Minute)
	defer cancel()
	tid := tenant(c)
	sym := mcxSymbolFor(metal, imitation)
	cacheKind := "fc"
	if sym != "" {
		if items, e := a.ensureActiveMCXExpiries(ctx, sym); e == nil && len(items) > 0 {
			if def := defaultMCXExpiry(items); def != "" {
				cacheKind = "fc:" + def
			}
		}
	}
	compute := func(_, _ string) (fcReport, error) { return a.forecastOf(ctx, tid, metal, imitation, sym) }
	rep, _, err := liveCached(a, ctx, cacheKind, tid, metal, c.Query("fresh") == "1", compute)
	if err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, "Predictions", rep)
}

// forecastOf collects the data, checks earlier predictions, predicts, relates and saves today's predictions.
func (a *App) forecastOf(ctx context.Context, tid string, metal Metal, imitation bool, sym string) (fcReport, error) {
	began := time.Now()
	b, err := a.aiLoad(ctx, tid, metal, imitation)
	if err != nil {
		return fcReport{}, err
	}
	today := b.today
	rep := fcReport{Metal: metal, Imitation: imitation, Today: dayString(today), Symbol: sym, Sales: map[string]*fcSales{}, Profit: map[string]*fcSales{}}
	// The daily series, from the first sale (at most three years back) to yesterday; today so far apart.
	start := today
	for _, r := range b.bills {
		if d, ok := dayNumber(r.Date); ok && d < start && d >= today-1095 {
			start = d
		}
	}
	T := today - start
	amount, weight, bills := make([]float64, T), make([]float64, T), make([]float64, T)
	var todayAmt, todayWt float64
	lines := 0
	for _, r := range b.bills {
		s := saleSign(r)
		d, ok := dayNumber(r.Date)
		if !ok || d < start || d > today {
			continue
		}
		lines += len(r.Lines)
		if d == today {
			todayAmt += s * measureOf(r, "amount")
			todayWt += s * measureOf(r, "weight")
			continue
		}
		amount[d-start] += s * measureOf(r, "amount")
		weight[d-start] += s * measureOf(r, "weight")
		if s > 0 {
			bills[d-start]++
		}
	}
	saleDays := 0
	for _, v := range amount {
		if v > 0 {
			saleDays++
		}
	}
	rep.Data = fcData{Bills: len(b.bills), Lines: lines, SaleDays: saleDays, HistoryDays: T, FirstDay: dayString(start), Products: len(b.products), Customers: len(b.customers)}
	rep.Data.Statistics, _ = a.statsDB().Collection("ai_predictions").CountDocuments(ctx, bson.M{"tid": tid, "c": metal})
	// The MCX closes over the same days (carried over weekends and holidays) and the latest hours, using the default expiry.
	price := make([]float64, max(T, 0))
	var closes []mcxDay
	var defExp string
	if sym != "" {
		if items, ierr := a.ensureActiveMCXExpiries(ctx, sym); ierr == nil && len(items) > 0 {
			defExp = defaultMCXExpiry(items)
		}
		if closes, err = a.mcxCloses(ctx, sym, dayString(min(start, today-400)-10)); err != nil {
			return fcReport{}, err
		}
		// If the stored tail closes belong to another expiry than the configured default, overlay recent daily bars from defExp.
		if defExp != "" && (len(closes) == 0 || closes[len(closes)-1].Exp != defExp) {
			nowUnix := time.Now().Unix()
			if daily, derr := mcxChart(ctx, sym, defExp, "1D", nowUnix-35*86400, nowUnix); derr == nil && len(daily) > 0 {
				factor := mcxKgFactor(sym, "")
				byDay := map[string]mcxDay{}
				for _, d := range closes {
					byDay[d.Day] = d
				}
				for _, b := range daily {
					t := time.Unix(b.T, 0)
					wd := t.In(istZone).Weekday()
					day := t.In(istZone).Format("2006-01-02")
					if wd == time.Saturday || wd == time.Sunday || day >= defExp {
						continue
					}
					byDay[day] = mcxDay{Sym: sym, Day: day, Exp: defExp, Close: paiseKg(b.C, factor)}
				}
				closes = make([]mcxDay, 0, len(byDay))
				for _, d := range byDay {
					closes = append(closes, d)
				}
				slices.SortFunc(closes, func(x, y mcxDay) int { return strings.Compare(x.Day, y.Day) })
			}
		}
		cur := 0.0
		j := 0
		for i := range price {
			for j < len(closes) && closes[j].Day <= dayString(start+i) {
				cur = float64(closes[j].Close)
				j++
			}
			price[i] = cur
		}
		rep.Data.MCXDays, _ = a.db.Collection("mcx_days").CountDocuments(ctx, bson.M{"sym": sym})
		rep.Data.MCXHours, _ = a.db.Collection("mcx_ticks").CountDocuments(ctx, bson.M{"sym": sym})
	}
	priceOn := func(day int) float64 {
		s := dayString(day)
		k, found := slices.BinarySearchFunc(closes, s, func(d mcxDay, t string) int { return strings.Compare(d.Day, t) })
		if found {
			return float64(closes[k].Close)
		}
		return 0
	}
	pAmtDay, pFineDay, _, pTodayAmt, pTodayFine := b.profitDailySeries()
	profitAmt := make([]float64, T)
	profitFine := make([]float64, T)
	for i := range T {
		d := start + i
		profitAmt[i] = pAmtDay[d]
		profitFine[i] = pFineDay[d]
	}
	series := map[string][]float64{"amount": amount, "weight": weight, "profit:amount": profitAmt}
	if !imitation {
		series["profit:fine"] = profitFine
	}
	a.fcEvaluate(ctx, tid, metal, today, start, series, priceOn)
	live, record := a.fcLiveStats(ctx, tid, metal)
	rep.Record = record
	var ahead func(day int) float64
	if sym != "" {
		rep.Price, ahead = fcPriceFor(closes, today, live)
		if rep.Price != nil {
			t, found := a.mcxLatest(ctx, sym)
			if found {
				rep.Price.NowAt, rep.MCXAt = t.At.UTC().Format(time.RFC3339), t.At.UTC().Format(time.RFC3339)
				// A stored hour of a session after the last close is newer than it; otherwise the close (the session's
				// settled price, which the predictions start from) stands.
				if len(closes) > 0 && t.At.In(istZone).Format("2006-01-02") > closes[len(closes)-1].Day && (defExp == "" || t.Exp == defExp) {
					rep.Price.Now = t.Price
				}
				if t.Exp != "" {
					rep.Price.Expiry = t.Exp
				}
			}
			if defExp != "" && rep.Price.Expiry != defExp {
				rep.Price.Expiry = defExp
				if q, qerr := a.fetchMCXQuote(ctx, sym, false); qerr == nil && q.pricePaise > 0 {
					rep.Price.Now = q.pricePaise
					if q.Expiry != "" {
						rep.Price.Expiry = q.Expiry
					}
					if !q.updated.IsZero() {
						ts := q.updated.UTC().Format(time.RFC3339)
						rep.Price.NowAt, rep.MCXAt = ts, ts
					}
				}
			}
			if hours, err := a.mcxHours(ctx, sym, time.Now().UTC().Add(-7*24*time.Hour)); err == nil {
				for _, h := range hours {
					if defExp == "" || h.Exp == defExp {
						rep.Price.Hours = append(rep.Price.Hours, fcPoint{At: h.At.UTC().Format(time.RFC3339), P: h.Price})
					}
				}
				if len(rep.Price.Hours) == 0 && defExp != "" {
					nowUnix := time.Now().Unix()
					if hourly, herr := mcxChart(ctx, sym, defExp, "60", nowUnix-7*86400, nowUnix); herr == nil {
						factor := mcxKgFactor(sym, "")
						for _, b := range hourly {
							t := time.Unix(b.T, 0)
							wd := t.In(istZone).Weekday()
							if wd != time.Saturday && wd != time.Sunday {
								rep.Price.Hours = append(rep.Price.Hours, fcPoint{At: t.UTC().Truncate(time.Hour).Format(time.RFC3339), P: paiseKg(b.C, factor)})
							}
						}
					}
				}
			}
		} else if t, found := a.mcxLatest(ctx, sym); found {
			rep.MCXAt = t.At.UTC().Format(time.RFC3339)
		}
	}
	for _, measure := range []string{"amount", "weight"} {
		y := series[measure]
		total := 0.0
		for _, v := range y {
			total += math.Abs(v)
		}
		if total == 0 && measure == "weight" {
			continue
		}
		c := &fcCtx{start: start, y: y, price: price, ahead: ahead}
		rep.Sales[measure] = fcSalesFor(c, live, "sales", measure)
	}
	if s := rep.Sales["amount"]; s != nil {
		s.TodaySoFar = todayAmt
	}
	if s := rep.Sales["weight"]; s != nil {
		s.TodaySoFar = todayWt
	}
	for _, measure := range []string{"amount", "fine"} {
		if imitation && measure == "fine" {
			continue
		}
		y := series["profit:"+measure]
		total := 0.0
		for _, v := range y {
			total += math.Abs(v)
		}
		if total == 0 {
			continue
		}
		c := &fcCtx{start: start, y: y, price: price, ahead: ahead}
		rep.Profit[measure] = fcSalesFor(c, live, "profit", measure)
	}
	if p := rep.Profit["amount"]; p != nil {
		p.TodaySoFar = pTodayAmt
	}
	if p := rep.Profit["fine"]; p != nil {
		p.TodaySoFar = pTodayFine
	}
	if sym != "" && T > 0 {
		rep.Relations = fcRelationsOf(b, start, weight, amount, bills, price)
	} else {
		rep.Relations = fcRelations{Reason: "This metal follows no MCX contract, so there is no price to relate.", Moves: []fcMove{}, Lags: []fcLag{}, Bands: []fcBand{}, Purity: []fcGroup{}, Wastage: []fcGroup{}, Rates: []fcGroup{}, Products: []fcGroup{}}
	}
	if T > 0 {
		rep.Patterns = fcPatternsOf(start, amount, weight, bills, price)
	} else {
		rep.Patterns.Months = []fcMonth{}
	}
	a.fcSave(ctx, tid, metal, dayString(today), rep.Sales, rep.Profit, rep.Price)
	// Today's predictions are among those saved and waiting now.
	var wg2 sync.WaitGroup
	wg2.Go(func() { rep.Record.Saved, _ = a.fcCol().CountDocuments(ctx, bson.M{"tid": tid, "c": metal}) })
	wg2.Go(func() { rep.Record.Pending, _ = a.fcCol().CountDocuments(ctx, bson.M{"tid": tid, "c": metal, "st": "pending"}) })
	wg2.Wait()
	rep.Data.Saved = rep.Record.Saved
	rep.ComputedAt = time.Now().UTC()
	rep.Ms = time.Since(began).Milliseconds()
	return rep, nil
}
