package app

import (
	"cmp"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"log"
	"math"
	"slices"
	"time"

	"annexprime/backend/internal/docdb"
	"github.com/gin-gonic/gin"
	"go.mongodb.org/mongo-driver/v2/bson"
	"annexprime/backend/internal/docdb/options"
)

// AI predictions, accuracy tracking, and adaptive feedback live in a dedicated MongoDB database ("statistics" in
// production, "statistics_dev" in dev). If the database has no prior predictions yet, AI predicts normally using its
// base statistical models; every prediction batch (sales forecast, product demand, reordering, customers) is saved
// here so subsequent runs can verify past predictions against actual ledger outcomes, track all-time achievements and
// errors, and calibrate future predictions with bounded historical bias & interval feedback.

type aiPredictionDoc struct {
	ID           string     `bson:"_id" json:"id"`
	TenantID     string     `bson:"tid" json:"-"`
	Metal        Metal      `bson:"c" json:"metal"`
	Kind         string     `bson:"kind" json:"kind"` // sales_forecast | demand | reorder | customers
	Measure      string     `bson:"measure,omitempty" json:"measure,omitempty"`
	TargetID     string     `bson:"target_id,omitempty" json:"targetId,omitempty"`
	TargetName   string     `bson:"target_name" json:"targetName"`
	MadeDay      string     `bson:"made_day" json:"madeDay"`
	TargetDay    string     `bson:"target_day" json:"targetDay"`
	HorizonDays  int        `bson:"horizon_days" json:"horizonDays"`
	RawPredicted float64    `bson:"raw_pred" json:"rawPredicted"`
	Predicted    float64    `bson:"pred" json:"predicted"`
	Low          float64    `bson:"low,omitempty" json:"low,omitempty"`
	High         float64    `bson:"high,omitempty" json:"high,omitempty"`
	Status       string     `bson:"status" json:"status"` // pending | evaluated
	Actual       float64    `bson:"actual,omitempty" json:"actual,omitempty"`
	AbsError     float64    `bson:"abs_err,omitempty" json:"absError,omitempty"`
	PctError     float64    `bson:"pct_err,omitempty" json:"pctError,omitempty"`
	WithinRange  bool       `bson:"in_rng,omitempty" json:"withinRange"`
	Achieved     bool       `bson:"achieved,omitempty" json:"achieved"`
	Note         string     `bson:"note,omitempty" json:"note,omitempty"`
	EvaluatedAt  *time.Time `bson:"eval_at,omitempty" json:"evaluatedAt,omitempty"`
	CreatedAt    time.Time  `bson:"c_at" json:"createdAt"`
}

type aiKindStats struct {
	Total        int64   `json:"total"`
	Evaluated    int64   `json:"evaluated"`
	Pending      int64   `json:"pending"`
	Achievements int64   `json:"achievements"`
	Errors       int64   `json:"errors"`
	AccuracyPct  float64 `json:"accuracyPct"`
	MeanPctError float64 `json:"meanPctError"`
	BiasFactor   float64 `json:"biasFactor"`
	RangeScale   float64 `json:"rangeScale"`
}

type aiErrorPoint struct {
	Day        string  `json:"day"`
	Kind       string  `json:"kind"`
	TargetName string  `json:"targetName"`
	Predicted  float64 `json:"predicted"`
	Actual     float64 `json:"actual"`
	PctError   float64 `json:"pctError"`
	Achieved   bool    `json:"achieved"`
}

type aiStatisticsReport struct {
	Database         string                 `json:"database"`
	Empty            bool                   `json:"empty"`
	TotalPredictions int64                  `json:"totalPredictions"`
	Evaluated        int64                  `json:"evaluated"`
	Pending          int64                  `json:"pending"`
	Achievements     int64                  `json:"achievements"`
	Errors           int64                  `json:"errors"`
	AccuracyPct      float64                `json:"accuracyPct"`
	MeanPctError     float64                `json:"meanPctError"`
	Streak           int                    `json:"streak"`
	ByKind           map[string]aiKindStats `json:"byKind"`
	Recent           []aiPredictionDoc      `json:"recent"`
	ErrorHistory     []aiErrorPoint         `json:"errorHistory"`
	Note             string                 `json:"note,omitempty"`
}

type aiCalibration struct {
	bias  float64
	scale float64
}

// calibrationFor returns the per-(kind, measure) calibration if available, falling back to the kind-level calibration.
func calibrationFor(cal map[string]aiCalibration, kind, measure string) aiCalibration {
	if measure != "" {
		if c, ok := cal[kind+":"+measure]; ok {
			return c
		}
	}
	if c, ok := cal[kind]; ok {
		return c
	}
	return aiCalibration{bias: 1, scale: 1}
}

func (a *App) statsDB() *docdb.Database {
	name := cmp.Or(a.cfg.StatsDatabase, "statistics")
	return a.scylla.Database(name)
}

func (a *App) ensureStatsIndexes(ctx context.Context) error {
	db := a.statsDB()
	if _, err := db.Collection("ai_predictions").Indexes().CreateMany(ctx, []docdb.IndexModel{
		{Keys: bson.D{{Key: "tid", Value: 1}, {Key: "c", Value: 1}, {Key: "status", Value: 1}, {Key: "target_day", Value: 1}}},
		{Keys: bson.D{{Key: "tid", Value: 1}, {Key: "c", Value: 1}, {Key: "eval_at", Value: -1}}},
		{Keys: bson.D{{Key: "tid", Value: 1}, {Key: "c", Value: 1}, {Key: "kind", Value: 1}, {Key: "made_day", Value: -1}}},
		{Keys: bson.D{{Key: "tid", Value: 1}, {Key: "c", Value: 1}, {Key: "c_at", Value: -1}}},
	}); err != nil {
		return err
	}
	if _, err := db.Collection("ai_snapshots").Indexes().CreateOne(ctx, docdb.IndexModel{
		Keys: bson.D{{Key: "tid", Value: 1}, {Key: "c", Value: 1}, {Key: "kind", Value: 1}, {Key: "made_day", Value: -1}},
	}); err != nil {
		return err
	}
	return ensurePatternIndexes(ctx, db)
}

func statPredID(parts ...string) string {
	h := sha256.New()
	for _, p := range parts {
		h.Write([]byte(p))
		h.Write([]byte{0})
	}
	return hex.EncodeToString(h.Sum(nil))[:32]
}

// evaluatePastPredictions verifies matured pending predictions against actual ledger history in b, records
// achievements/errors back into the statistics database, and returns calibrated feedback multipliers & summary.
func (a *App) evaluatePastPredictions(ctx context.Context, tid string, metal Metal, b *aiBook) (map[string]aiCalibration, aiStatisticsReport) {
	cal := map[string]aiCalibration{
		"sales_forecast": {bias: 1, scale: 1},
		"profit":         {bias: 1, scale: 1},
		"demand":         {bias: 1, scale: 1},
		"reorder":        {bias: 1, scale: 1},
		"customers":      {bias: 1, scale: 1},
	}
	report := aiStatisticsReport{
		Database:     cmp.Or(a.cfg.StatsDatabase, "statistics"),
		Empty:        true,
		ByKind:       map[string]aiKindStats{},
		Recent:       []aiPredictionDoc{},
		ErrorHistory: []aiErrorPoint{},
	}
	if a.scylla == nil || b == nil {
		return cal, report
	}

	col := a.statsDB().Collection("ai_predictions")
	todayStr := dayString(b.today)
	yesterdayStr := dayString(b.today - 1)

	// 1. Evaluate pending matured predictions whose target window has completed (< todayStr).
	cur, err := col.Find(ctx, bson.M{
		"tid":        tid,
		"c":          metal,
		"status":     "pending",
		"target_day": bson.M{"$lt": todayStr},
	}, options.Find().SetSort(bson.D{{Key: "target_day", Value: 1}}).SetLimit(400))
	if err == nil {
		var pending []aiPredictionDoc
		if cur.All(ctx, &pending) == nil && len(pending) > 0 {
			actuals := buildBookActualLookup(b)
			now := time.Now().UTC()
			evalModels := make([]docdb.WriteModel, 0, len(pending))
			for _, p := range pending {
				actual, note, ok := actuals.measureOutcome(p)
				if !ok {
					// One that can never be checked (a kind or a day it cannot read) is set aside, not left pending
					// in front of the rest: only the oldest 400 are read each time.
					evalModels = append(evalModels, docdb.NewUpdateOneModel().SetFilter(bson.M{"_id": p.ID}).SetUpdate(bson.M{"$set": bson.M{"status": "skipped", "note": "Could not be checked", "eval_at": now}}))
					continue
				}
				absErr := actual - p.Predicted
				denom := math.Max(math.Abs(actual), math.Max(math.Abs(p.Predicted), 1))
				pctErr := math.Abs(absErr) / denom * 100
				within := true
				if p.High > p.Low && (actual < p.Low || actual > p.High) {
					within = false
				} else if p.High == 0 && p.Low == 0 && pctErr > 25 {
					within = false
				}
				// Achieved when within confidence interval or within reasonable forecast tolerance.
				tol := 25.0
				switch p.Kind {
				case "demand", "reorder":
					tol = 30.0
				case "customers":
					tol = 30.0
				}
				achieved := within || pctErr <= tol || (p.Predicted == 0 && actual == 0)
				if note == "" {
					if achieved {
						note = "Achieved within forecast range"
					} else if absErr > 0 {
						note = "Actual exceeded prediction"
					} else {
						note = "Actual below prediction"
					}
				}
				evalModels = append(evalModels, docdb.NewUpdateOneModel().SetFilter(bson.M{"_id": p.ID}).SetUpdate(bson.M{"$set": bson.M{
					"status":   "evaluated",
					"actual":   roundTo(actual, 2),
					"abs_err":  roundTo(absErr, 2),
					"pct_err":  roundTo(pctErr, 2),
					"in_rng":   within,
					"achieved": achieved,
					"note":     note,
					"eval_at":  now,
				}}))
			}
			if len(evalModels) > 0 {
				_, _ = col.BulkWrite(ctx, evalModels, options.BulkWrite().SetOrdered(false))
			}
		}
	}

	// 2. Summarize all-time stored statistics and learn self-correction factors from evaluated rows.
	allCur, err := col.Find(ctx, bson.M{"tid": tid, "c": metal}, options.Find().SetSort(bson.D{{Key: "c_at", Value: -1}}).SetLimit(2500))
	if err != nil {
		report.Note = "Statistics database temporarily unavailable; predicted using base models."
		return cal, report
	}
	var all []aiPredictionDoc
	if allCur.All(ctx, &all) != nil {
		return cal, report
	}
	if len(all) == 0 {
		report.Note = "Statistics database has no previous predictions yet; predicted using base models and saved baseline to database."
		return cal, report
	}
	report.Empty = false
	report.TotalPredictions = int64(len(all))

	type ratioObs struct {
		actual float64
		raw    float64
		within bool
	}
	kindObs := map[string][]ratioObs{}
	measureObs := map[string][]ratioObs{}
	evalDocs := make([]aiPredictionDoc, 0)
	byKind := map[string]*aiKindStats{}

	getKind := func(k string) *aiKindStats {
		if byKind[k] == nil {
			byKind[k] = &aiKindStats{BiasFactor: 1, RangeScale: 1}
		}
		return byKind[k]
	}

	for _, d := range all {
		ks := getKind(d.Kind)
		ks.Total++
		if d.Status != "evaluated" {
			ks.Pending++
			report.Pending++
			continue
		}
		ks.Evaluated++
		report.Evaluated++
		if d.Achieved {
			ks.Achievements++
			report.Achievements++
		} else {
			ks.Errors++
			report.Errors++
		}
		ks.MeanPctError += d.PctError
		report.MeanPctError += d.PctError
		evalDocs = append(evalDocs, d)
	}

	if report.Evaluated > 0 {
		report.AccuracyPct = roundTo(float64(report.Achievements)/float64(report.Evaluated)*100, 1)
		report.MeanPctError = roundTo(report.MeanPctError/float64(report.Evaluated), 1)
	}

	// Sort evaluated newest first (by evaluation time, then target/made day) for recent list, streak, and recency-weighted calibration.
	slices.SortFunc(evalDocs, func(a, b aiPredictionDoc) int {
		if a.EvaluatedAt != nil && b.EvaluatedAt != nil {
			if c := b.EvaluatedAt.Compare(*a.EvaluatedAt); c != 0 {
				return c
			}
		}
		if c := cmp.Compare(b.TargetDay, a.TargetDay); c != 0 {
			return c
		}
		return cmp.Compare(b.MadeDay, a.MadeDay)
	})
	for _, d := range evalDocs {
		raw := cmp.Or(d.RawPredicted, d.Predicted)
		if raw > 1e-6 && d.Actual >= 0 {
			obs := ratioObs{actual: d.Actual, raw: raw, within: d.WithinRange}
			kindObs[d.Kind] = append(kindObs[d.Kind], obs)
			if d.Measure != "" {
				measureObs[d.Kind+":"+d.Measure] = append(measureObs[d.Kind+":"+d.Measure], obs)
			}
		}
	}
	for _, d := range evalDocs {
		if !d.Achieved {
			break
		}
		report.Streak++
	}
	if len(evalDocs) > 25 {
		report.Recent = evalDocs[:25]
	} else {
		report.Recent = evalDocs
	}
	histTake := min(len(evalDocs), 40)
	for i := histTake - 1; i >= 0; i-- {
		d := evalDocs[i]
		report.ErrorHistory = append(report.ErrorHistory, aiErrorPoint{
			Day:        d.TargetDay,
			Kind:       d.Kind,
			TargetName: d.TargetName,
			Predicted:  d.Predicted,
			Actual:     d.Actual,
			PctError:   d.PctError,
			Achieved:   d.Achieved,
		})
	}

	computeCal := func(obs []ratioObs) (aiCalibration, bool) {
		if len(obs) < 2 {
			return aiCalibration{bias: 1, scale: 1}, false
		}
		take := obs
		if len(take) > 60 {
			take = take[:60]
		}
		var sumActual, sumRaw float64
		misses := 0
		for i, o := range take {
			// Recency decay + volume weighting prevents tiny-volume outlier days from skewing bias.
			wt := math.Pow(0.94, float64(i))
			sumActual += wt * o.actual
			sumRaw += wt * o.raw
			if !o.within {
				misses++
			}
		}
		if sumRaw <= 1e-6 {
			return aiCalibration{bias: 1, scale: 1}, false
		}
		aggRatio := clampFloat(sumActual/sumRaw, 0.5, 1.8)
		w := math.Min(float64(len(take))/10.0, 0.65)
		bias := roundTo(clampFloat(1.0+w*(aggRatio-1.0), 0.75, 1.35), 3)
		rScale := 1.0
		missRate := float64(misses) / float64(len(take))
		if len(take) >= 4 && missRate > 0.25 {
			rScale = roundTo(clampFloat(1.0+(missRate-0.25)*0.8, 1.0, 1.45), 3)
		}
		return aiCalibration{bias: bias, scale: rScale}, true
	}

	// Learn bounded self-correction multipliers per kind and per (kind, measure).
	for k, ks := range byKind {
		if ks.Evaluated > 0 {
			ks.AccuracyPct = roundTo(float64(ks.Achievements)/float64(ks.Evaluated)*100, 1)
			ks.MeanPctError = roundTo(ks.MeanPctError/float64(ks.Evaluated), 1)
		}
		if c, ok := computeCal(kindObs[k]); ok {
			ks.BiasFactor = c.bias
			ks.RangeScale = c.scale
			cal[k] = c
		}
		report.ByKind[k] = *ks
	}
	for km, obs := range measureObs {
		if c, ok := computeCal(obs); ok {
			cal[km] = c
		}
	}
	_ = yesterdayStr
	return cal, report
}

type bookActuals struct {
	today       int
	salesDaily  map[string]map[int]float64 // measure -> dayNumber -> total
	partySales  map[int]float64            // dayNumber -> amount bought by known buyers (an account, a phone or a name)
	profitDaily map[string]map[int]float64 // measure -> dayNumber -> profit
	prodDaily   map[string]map[int]float64 // productID -> dayNumber -> netWeightMg
	custDays    map[string][]int           // partyKey -> sorted sale dayNumbers
}

func buildBookActualLookup(b *aiBook) *bookActuals {
	pAmt, pFine, _, _, _ := b.profitDailySeries()
	out := &bookActuals{
		today: b.today,
		salesDaily: map[string]map[int]float64{
			"amount": {}, "weight": {}, "fine": {},
		},
		profitDaily: map[string]map[int]float64{
			"amount": pAmt, "fine": pFine,
		},
		prodDaily:  map[string]map[int]float64{},
		custDays:   map[string][]int{},
		partySales: map[int]float64{},
	}
	for _, r := range b.bills {
		d, ok := dayNumber(r.Date)
		if !ok || d >= b.today {
			continue
		}
		s := saleSign(r)
		for _, m := range []string{"amount", "weight", "fine"} {
			out.salesDaily[m][d] += s * measureOf(r, m)
		}
		if k, _, _ := b.partyKey(r); k != "" {
			out.partySales[d] += s * float64(r.AmountPaise)
			if s > 0 {
				out.custDays[k] = append(out.custDays[k], d)
			}
		}
		for _, l := range r.Lines {
			if l.ProductID == "" {
				continue
			}
			if out.prodDaily[l.ProductID] == nil {
				out.prodDaily[l.ProductID] = map[int]float64{}
			}
			out.prodDaily[l.ProductID][d] += s * float64(lineNet(l))
		}
	}
	return out
}

func (a *bookActuals) measureOutcome(p aiPredictionDoc) (float64, string, bool) {
	from, ok1 := dayNumber(p.MadeDay)
	to, ok2 := dayNumber(p.TargetDay)
	if !ok1 || !ok2 || to >= a.today || to < from {
		return 0, "", false
	}
	switch p.Kind {
	case "sales_forecast":
		m := cmp.Or(p.Measure, "amount")
		series := a.salesDaily[m]
		var total float64
		for d := from; d <= to; d++ {
			total += series[d]
		}
		return total, "", true
	case "profit":
		m := cmp.Or(p.Measure, "amount")
		series := a.profitDaily[m]
		var total float64
		for d := from; d <= to; d++ {
			total += series[d]
		}
		return total, "", true
	case "demand", "reorder":
		// As the demand reads a product's days: a day's sales less its returns, never below nothing (a return
		// does not undo another day's demand).
		series := a.prodDaily[p.TargetID]
		var total float64
		for d := from; d <= to; d++ {
			total += math.Max(0, series[d])
		}
		return total, "", true
	case "customers":
		if p.TargetID == "portfolio" {
			// What the known buyers bought: the prediction is theirs, and walk-in bills with no name or phone
			// would read as the customers buying more than predicted.
			var total float64
			for d := from; d <= to; d++ {
				total += a.partySales[d]
			}
			return total, "", true
		}
		days := a.custDays[p.TargetID]
		var hits float64
		for _, d := range days {
			if d >= from && d <= to {
				hits++
			}
		}
		return hits, "", true
	}
	return 0, "", false
}

func clampFloat(v, lo, hi float64) float64 {
	if math.IsNaN(v) || math.IsInf(v, 0) {
		return (lo + hi) / 2
	}
	if v < lo {
		return lo
	}
	if v > hi {
		return hi
	}
	return v
}

// applyForecastCalibration applies learned historical bias & interval scaling to a forecast without corrupting non-ready series.
func applyForecastCalibration(f *salesForecast, c aiCalibration, raw *salesForecast) {
	*raw = *f
	raw.Days = append([]aiDay{}, f.Days...)
	raw.Months = make([]aiMonth, len(f.Months))
	for i, m := range f.Months {
		cp := m
		if m.Actual != nil {
			cp.Actual = ptr(*m.Actual)
		}
		if m.Forecast != nil {
			cp.Forecast = ptr(*m.Forecast)
		}
		if m.Low != nil {
			cp.Low = ptr(*m.Low)
		}
		if m.High != nil {
			cp.High = ptr(*m.High)
		}
		raw.Months[i] = cp
	}
	if !f.Ready || (c.bias == 1 && c.scale == 1) {
		return
	}
	scaleRange := func(r *aiRange) {
		mid := math.Max(0, r.Value*c.bias)
		halfLow := math.Max(0, (r.Value-r.Low)*c.scale)
		halfHigh := math.Max(0, (r.High-r.Value)*c.scale)
		r.Value = mid
		r.Low = math.Max(0, mid-halfLow)
		r.High = mid + halfHigh
	}
	scaleRange(&f.Next7)
	scaleRange(&f.Next30)
	scaleRange(&f.Next90)
	if f.Last30 > 0 {
		f.Change = changeOn(f.Next30.Value, f.Last30, len(f.History))
	}
	for i := range f.Days {
		v := math.Max(0, f.Days[i].Value*c.bias)
		hl := math.Max(0, (f.Days[i].Value-f.Days[i].Low)*c.scale)
		hh := math.Max(0, (f.Days[i].High-f.Days[i].Value)*c.scale)
		f.Days[i].Value = v
		if f.Days[i].Low > 0 || f.Days[i].High > 0 {
			f.Days[i].Low = math.Max(0, v-hl)
			f.Days[i].High = v + hh
		}
	}
	for i := range f.Months {
		m := &f.Months[i]
		if m.Forecast == nil {
			continue
		}
		sold := 0.0
		if m.Actual != nil {
			sold = *m.Actual
		}
		origForecast := *m.Forecast
		rem := math.Max(0, origForecast-sold)
		calForecast := sold + rem*c.bias
		m.Forecast = ptr(calForecast)
		if m.Low != nil && m.High != nil {
			halfLow := math.Max(0, (origForecast-*m.Low)*c.scale)
			halfHigh := math.Max(0, (*m.High-origForecast)*c.scale)
			m.Low = ptr(math.Max(sold, calForecast-halfLow))
			m.High = ptr(calForecast + halfHigh)
		}
	}
}

// persistAIInsights saves a full insights snapshot plus individual prediction records into the statistics DB.
func (a *App) persistAIInsights(ctx context.Context, tid string, metal Metal, todayStr string, forecast, rawForecast, profitForecast, rawProfitForecast map[string]salesForecast, demand []productDemand, rawDemand []productDemand, customers customerReport, payload any) {
	if a.scylla == nil {
		return
	}
	db := a.statsDB()
	now := time.Now().UTC()

	// Save full insights snapshot for today (1 document per tid+metal+day).
	if rawJSON, err := json.Marshal(payload); err == nil {
		snapID := statPredID("snap", tid, string(metal), "insights", todayStr)
		_, _ = db.Collection("ai_snapshots").ReplaceOne(ctx, bson.M{"_id": snapID}, bson.M{
			"_id":      snapID,
			"tid":      tid,
			"c":        metal,
			"kind":     "insights",
			"made_day": todayStr,
			"data":     string(rawJSON),
			"u_at":     now,
		}, options.Replace().SetUpsert(true))
	}

	docs := make([]aiPredictionDoc, 0, 64)
	baseDay, _ := dayNumber(todayStr)
	addPred := func(doc aiPredictionDoc) {
		doc.ID = statPredID(tid, string(metal), doc.Kind, doc.Measure, doc.TargetID, doc.MadeDay, doc.TargetDay)
		doc.TenantID = tid
		doc.Metal = metal
		doc.Status = "pending"
		doc.CreatedAt = now
		docs = append(docs, doc)
	}

	// Sales forecast predictions (Next 1d, Next 7d, Next 30d) for each active measure.
	for measure, f := range forecast {
		if !f.Ready {
			continue
		}
		rf := rawForecast[measure]
		if len(f.Days) > 0 && len(rf.Days) > 0 {
			addPred(aiPredictionDoc{
				Kind: "sales_forecast", Measure: measure, TargetID: "day1", TargetName: "Next day sales (" + measure + ")",
				MadeDay: todayStr, TargetDay: f.Days[0].Date, HorizonDays: 1,
				RawPredicted: roundTo(rf.Days[0].Value, 2), Predicted: roundTo(f.Days[0].Value, 2),
				Low: roundTo(f.Days[0].Low, 2), High: roundTo(f.Days[0].High, 2),
			})
		}
		addPred(aiPredictionDoc{
			Kind: "sales_forecast", Measure: measure, TargetID: "next7", TargetName: "7-day sales (" + measure + ")",
			MadeDay: todayStr, TargetDay: dayString(baseDay + 6), HorizonDays: 7,
			RawPredicted: roundTo(rf.Next7.Value, 2), Predicted: roundTo(f.Next7.Value, 2),
			Low: roundTo(f.Next7.Low, 2), High: roundTo(f.Next7.High, 2),
		})
		addPred(aiPredictionDoc{
			Kind: "sales_forecast", Measure: measure, TargetID: "next30", TargetName: "30-day sales (" + measure + ")",
			MadeDay: todayStr, TargetDay: dayString(baseDay + 29), HorizonDays: 30,
			RawPredicted: roundTo(rf.Next30.Value, 2), Predicted: roundTo(f.Next30.Value, 2),
			Low: roundTo(f.Next30.Low, 2), High: roundTo(f.Next30.High, 2),
		})
	}

	// Profit forecast predictions (Next 1d, Next 7d, Next 30d) so profit is verified and calibrated on repeat cycles.
	for measure, f := range profitForecast {
		if !f.Ready {
			continue
		}
		rf := rawProfitForecast[measure]
		if len(f.Days) > 0 && len(rf.Days) > 0 {
			addPred(aiPredictionDoc{
				Kind: "profit", Measure: measure, TargetID: "day1", TargetName: "Next day profit (" + measure + ")",
				MadeDay: todayStr, TargetDay: f.Days[0].Date, HorizonDays: 1,
				RawPredicted: roundTo(rf.Days[0].Value, 2), Predicted: roundTo(f.Days[0].Value, 2),
				Low: roundTo(f.Days[0].Low, 2), High: roundTo(f.Days[0].High, 2),
			})
		}
		addPred(aiPredictionDoc{
			Kind: "profit", Measure: measure, TargetID: "next7", TargetName: "7-day profit (" + measure + ")",
			MadeDay: todayStr, TargetDay: dayString(baseDay + 6), HorizonDays: 7,
			RawPredicted: roundTo(rf.Next7.Value, 2), Predicted: roundTo(f.Next7.Value, 2),
			Low: roundTo(f.Next7.Low, 2), High: roundTo(f.Next7.High, 2),
		})
		addPred(aiPredictionDoc{
			Kind: "profit", Measure: measure, TargetID: "next30", TargetName: "30-day profit (" + measure + ")",
			MadeDay: todayStr, TargetDay: dayString(baseDay + 29), HorizonDays: 30,
			RawPredicted: roundTo(rf.Next30.Value, 2), Predicted: roundTo(f.Next30.Value, 2),
			Low: roundTo(f.Next30.Low, 2), High: roundTo(f.Next30.High, 2),
		})
	}

	// Top selling products' 30-day demand predictions.
	limit := min(len(demand), 25)
	for i := 0; i < limit; i++ {
		d := demand[i]
		rd := d.Next30
		if i < len(rawDemand) {
			rd = rawDemand[i].Next30
		}
		if d.Next30 <= 0 && rd <= 0 {
			continue
		}
		addPred(aiPredictionDoc{
			Kind: "demand", Measure: "weight", TargetID: d.ID, TargetName: d.Name,
			MadeDay: todayStr, TargetDay: dayString(baseDay + 29), HorizonDays: 30,
			RawPredicted: roundTo(rd, 2), Predicted: roundTo(d.Next30, 2),
			Low: roundTo(math.Max(0, d.Next30*0.65), 2), High: roundTo(d.Next30*1.35, 2),
		})
	}

	// Portfolio 30-day customer sales expectation: every known buyer (not only the listed 1000), the raw figure before
	// the learnt correction stored apart, so the correction is learnt from the model and not from itself.
	if customers.Total > 0 {
		total30 := customers.TotalValue12["amount"] * 30 / 365
		raw30 := customers.rawValue12 * 30 / 365
		if total30 > 0 {
			addPred(aiPredictionDoc{
				Kind: "customers", Measure: "amount", TargetID: "portfolio", TargetName: "Customer portfolio (30d)",
				MadeDay: todayStr, TargetDay: dayString(baseDay + 29), HorizonDays: 30,
				RawPredicted: roundTo(raw30, 2), Predicted: roundTo(total30, 2),
				Low: roundTo(total30*0.65, 2), High: roundTo(total30*1.35, 2),
			})
		}
	}

	if len(docs) == 0 {
		return
	}
	col := db.Collection("ai_predictions")
	models := make([]docdb.WriteModel, 0, len(docs))
	for _, doc := range docs {
		// Insert only if this exact day+target prediction isn't already recorded (or update only if still pending).
		models = append(models, docdb.NewUpdateOneModel().
			SetFilter(bson.M{"_id": doc.ID, "status": bson.M{"$ne": "evaluated"}}).
			SetUpdate(bson.M{
				"$set": bson.M{
					"raw_pred": doc.RawPredicted,
					"pred":     doc.Predicted,
					"low":      doc.Low,
					"high":     doc.High,
				},
				"$setOnInsert": bson.M{
					"tid":          doc.TenantID,
					"c":            doc.Metal,
					"kind":         doc.Kind,
					"measure":      doc.Measure,
					"target_id":    doc.TargetID,
					"target_name":  doc.TargetName,
					"made_day":     doc.MadeDay,
					"target_day":   doc.TargetDay,
					"horizon_days": doc.HorizonDays,
					"status":       "pending",
					"c_at":         now,
				},
			}).
			SetUpsert(true))
	}
	if _, err := col.BulkWrite(ctx, models, options.BulkWrite().SetOrdered(false)); err != nil {
		log.Printf("statistics: storing AI predictions failed: %v", err)
	}
}

// persistReorderPredictions saves reorder demand expectations in the statistics database.
func (a *App) persistReorderPredictions(ctx context.Context, tid string, metal Metal, todayStr string, coverDays int, items []reorderItem) {
	if a.scylla == nil || len(items) == 0 {
		return
	}
	db := a.statsDB()
	now := time.Now().UTC()
	baseDay, _ := dayNumber(todayStr)
	horizon := max(coverDays, 15)
	targetDay := dayString(baseDay + horizon - 1)

	col := db.Collection("ai_predictions")
	models := make([]docdb.WriteModel, 0, min(len(items), 30))
	for i := 0; i < len(items) && len(models) < 30; i++ {
		it := items[i]
		if it.Daily <= 0 || it.Qty <= 0 {
			continue
		}
		predUsage := it.Daily * float64(horizon)
		id := statPredID(tid, string(metal), "reorder", "weight", it.ID, todayStr, targetDay)
		models = append(models, docdb.NewUpdateOneModel().
			SetFilter(bson.M{"_id": id, "status": bson.M{"$ne": "evaluated"}}).
			SetUpdate(bson.M{
				"$set": bson.M{
					"raw_pred": roundTo(predUsage, 2),
					"pred":     roundTo(predUsage, 2),
					"low":      roundTo(predUsage*0.65, 2),
					"high":     roundTo(predUsage*1.35, 2),
				},
				"$setOnInsert": bson.M{
					"tid":          tid,
					"c":            metal,
					"kind":         "reorder",
					"measure":      "weight",
					"target_id":    it.ID,
					"target_name":  it.Name,
					"made_day":     todayStr,
					"target_day":   targetDay,
					"horizon_days": horizon,
					"status":       "pending",
					"c_at":         now,
				},
			}).
			SetUpsert(true))
	}
	if len(models) > 0 {
		if _, err := col.BulkWrite(ctx, models, options.BulkWrite().SetOrdered(false)); err != nil {
			log.Printf("statistics: storing reorder predictions failed: %v", err)
		}
	}
}

// aiStatistics: GET /api/ai/statistics?metal=... returns all-time stored predictions, achievements, errors, and calibration.
func (a *App) aiStatistics(c *gin.Context) {
	if !aiFullOnly(c) || !requireRead(c, "invoices") || !requireRead(c, "products") {
		return
	}
	metal, imitation, err := a.aiMetal(c)
	if err != nil {
		operationError(c, err)
		return
	}
	ctx, cancel := context.WithTimeout(c.Request.Context(), time.Minute)
	defer cancel()
	tid := tenant(c)
	report, _, err := liveCached(a, ctx, "stat", tid, metal, c.Query("fresh") == "1", func(_, _ string) (aiStatisticsReport, error) {
		b, err := a.aiLoad(ctx, tid, metal, imitation)
		if err != nil {
			return aiStatisticsReport{}, err
		}
		_, rep := a.evaluatePastPredictions(ctx, tid, metal, b)
		return rep, nil
	})
	if err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, "AI statistics", report)
}
