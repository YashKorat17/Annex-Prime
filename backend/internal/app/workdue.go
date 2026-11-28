package app

import (
	"annexprime/backend/internal/algorithms"
	"context"
	"fmt"
	"log"
	"math"
	"slices"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// Work due dates: how many days a work should take to come back, learned from the company's own works, as AnnexOne
// AI learns sales (ai.go). A work is unfinished (Open, workOpen) from the day it is given out (its date) until what it
// is paid on is filled in; finishing it stamps its return date (DoneDate, finishWork).
//
// For each template (works on no template: by type), from its finished works with a return date in the last year
// (the latest 200), days = return date − work date and grams = the weight given:
//   - the line days = a + b × grams through them, fitted robustly (Theil–Sen: b is the median of the pairwise
//     slopes, never below 0 as more weight never takes less time, and a the median of days − b × grams; with fewer
//     than 3 works or one weight, b is 0 and a their median), so a heavier work is given longer;
//   - blended with the template's starting days (WorkTemplate.Days, else defaultWorkDays) by how many works taught
//     it: (dueTrust × start + n × line) / (dueTrust + n). With none, the starting days stand; the first few works
//     move it a little, many works decide it.
//   - An employee usually faster or slower than that (the geometric mean of (days + 1) / (expected + 1) over their
//     finished works on any template, shrunk toward 1 the same way) scales it, within ½–2×.
// A work's expected days are that, rounded up (at least 1); it is due on its date + those days, and late after.
// Unfinished works show at the top of Works; a late one gets one notice (autoWorkDue).

const (
	defaultWorkDays = 3   // a template's starting days when it names none
	dueTrust        = 3.0 // how many finished works the starting days count as
	dueLearnWorks   = 200 // the latest finished works a template learns from
)

// dueFit is one template's line, before an employee's pace.
type dueFit struct {
	start   float64 // starting days
	n       int     // finished works it learned from
	a, b    float64 // days = a + b × grams, unblended
	medianG float64 // the usual weight given, for a work given out with none
	maxDays float64 // the longest any took, so a far heavier work is not given years
}

func fitDue(start float64, grams, days []float64) dueFit {
	f := dueFit{start: start, n: len(days)}
	if f.n == 0 {
		return f
	}
	f.medianG, f.maxDays = algorithms.Median(grams), slices.Max(days)
	if f.n >= 3 {
		slopes := make([]float64, 0, f.n*(f.n-1)/2)
		for i := range grams {
			for j := i + 1; j < len(grams); j++ {
				if dx := grams[j] - grams[i]; math.Abs(dx) > 1e-6 {
					slopes = append(slopes, (days[j]-days[i])/dx)
				}
			}
		}
		if len(slopes) > 0 {
			f.b = math.Max(0, algorithms.Median(slopes))
		}
	}
	rest := make([]float64, f.n)
	for i := range days {
		rest[i] = days[i] - f.b*grams[i]
	}
	f.a = algorithms.Median(rest)
	return f
}

// days a work of so many grams should take on this template (fractional; the caller rounds up).
func (f dueFit) days(grams float64) float64 {
	if f.n == 0 {
		return f.start
	}
	if grams <= 0 {
		grams = f.medianG
	}
	line := algorithms.Clamp(f.a+f.b*grams, 0, 2*f.maxDays+f.start)
	return (dueTrust*f.start + float64(f.n)*line) / (dueTrust + float64(f.n))
}

// dueKey groups a work by its template, or its type when it has none (or a removed one).
func dueKey(r Record, templates []WorkTemplate) string {
	if slices.ContainsFunc(templates, func(t WorkTemplate) bool { return t.ID == r.TemplateID }) {
		return r.TemplateID
	}
	return "type:" + legacyType(r.Type)
}

// dueBook is a company's learned days: a line for each template, a pace for each employee.
type dueBook struct {
	templates []WorkTemplate
	fits      map[string]dueFit
	pace      map[string]float64 // employee ID → their pace (1: as the line says)
	paceN     map[string]int
	today     int
}

// WorkDue is an unfinished work's expected days. Learned: how many finished works taught its template's days (0:
// the starting days alone); Pace: its employee's usual pace (1.2: 20% slower), 1 when unknown.
type WorkDue struct {
	ID      string  `json:"id"`
	Days    int     `json:"days"`
	DueDate string  `json:"dueDate"`
	Late    int     `json:"late"` // days past its due date; 0 while not late
	Learned int     `json:"learned"`
	Pace    float64 `json:"pace"`
}

// TemplateDue is what a template learned: its starting days, how many finished works taught it, and what a work of
// the usual weight takes now (Days, before an employee's pace). PerTenGrams: the extra days each 10 g brings.
type TemplateDue struct {
	TemplateID  string  `json:"templateId"`
	Start       int     `json:"start"`
	Learned     int     `json:"learned"`
	Days        float64 `json:"days"`
	UsualGrams  float64 `json:"usualGrams"`
	PerTenGrams float64 `json:"perTenGrams"`
}

func (a *App) dueLoad(ctx context.Context, tid string) (*dueBook, error) {
	var company Company
	if err := a.readCompany(ctx, tid, &company); err != nil {
		return nil, err
	}
	b := &dueBook{templates: company.WorkTemplates, fits: map[string]dueFit{}, pace: map[string]float64{}, paceN: map[string]int{}, today: todayNumber()}
	since := dayString(b.today - 365)
	done, err := a.findRecords(ctx, "works", bson.M{"tid": tid, "is_delete": bson.M{"$ne": true}, "dn_d": bson.M{"$gte": since}},
		options.Find().SetSort(bson.D{{Key: "dn_d", Value: -1}}).SetLimit(20000).SetProjection(bson.M{"tpl_id": 1, "type": 1, "wt": 1, "date": 1, "dn_d": 1, "cus_id": 1}))
	if err != nil {
		return nil, err
	}
	type learnt struct {
		r     Record
		grams float64
		days  float64
	}
	byKey := map[string][]learnt{}
	for _, r := range done {
		from, ok1 := dayNumber(r.Date)
		to, ok2 := dayNumber(r.DoneDate)
		if !ok1 || !ok2 || to < from {
			continue
		}
		k := dueKey(r, b.templates)
		if len(byKey[k]) < dueLearnWorks { // newest first
			byKey[k] = append(byKey[k], learnt{r, float64(r.WeightMg) / 1000, float64(to - from)})
		}
	}
	for _, t := range b.templates {
		b.fits[t.ID] = dueFit{start: float64(startDays(t))}
	}
	for k, list := range byKey {
		grams, days := make([]float64, len(list)), make([]float64, len(list))
		for i, x := range list {
			grams[i], days[i] = x.grams, x.days
		}
		start := float64(defaultWorkDays) // works on no template
		if f, ok := b.fits[k]; ok {
			start = f.start
		}
		b.fits[k] = fitDue(start, grams, days)
	}
	// Each employee's pace against the lines, in logs so 2× slower and 2× faster weigh the same.
	logs := map[string]float64{}
	for k, list := range byKey {
		f := b.fits[k]
		for _, x := range list {
			if x.r.CustomerID != "" {
				logs[x.r.CustomerID] += math.Log((x.days + 1) / (f.days(x.grams) + 1))
				b.paceN[x.r.CustomerID]++
			}
		}
	}
	for id, sum := range logs {
		b.pace[id] = algorithms.Clamp(math.Exp(sum/(float64(b.paceN[id])+dueTrust)), 0.5, 2)
	}
	return b, nil
}

// startDays is a template's starting days.
func startDays(t WorkTemplate) int {
	if t.Days > 0 {
		return t.Days
	}
	return defaultWorkDays
}

// due works out one unfinished work's expected days.
func (b *dueBook) due(r Record) WorkDue {
	f, ok := b.fits[dueKey(r, b.templates)]
	if !ok {
		f = dueFit{start: defaultWorkDays}
	}
	pace := 1.0
	if p, ok := b.pace[r.CustomerID]; ok {
		pace = p
	}
	days := max(1, int(math.Ceil(f.days(float64(r.WeightMg)/1000)*pace-1e-9)))
	w := WorkDue{ID: r.ID, Days: days, Learned: f.n, Pace: roundTo(pace, 2)}
	if from, ok := dayNumber(r.Date); ok {
		w.DueDate = dayString(from + days)
		w.Late = max(0, b.today-(from+days))
	}
	return w
}

// openWorks are a company's unfinished works (all metals).
func (a *App) openWorks(ctx context.Context, tid string) ([]Record, error) {
	return a.findRecords(ctx, "works", bson.M{"tid": tid, "open": true, "is_delete": bson.M{"$ne": true}, "is_settle": bson.M{"$ne": true}}, options.Find().SetLimit(5000))
}

// aiWorks answers GET /ai/works: each unfinished work's expected days and due date, and what each template learned.
func (a *App) aiWorks(c *gin.Context) {
	if !requireRead(c, "works") {
		return
	}
	ctx := c.Request.Context()
	b, err := a.dueLoad(ctx, tenant(c))
	if err != nil {
		dbError(c, err)
		return
	}
	open, err := a.openWorks(ctx, tenant(c))
	if err != nil {
		dbError(c, err)
		return
	}
	works := make([]WorkDue, 0, len(open))
	for _, r := range open {
		works = append(works, b.due(r))
	}
	templates := make([]TemplateDue, 0, len(b.templates))
	for _, t := range b.templates {
		f := b.fits[t.ID]
		templates = append(templates, TemplateDue{TemplateID: t.ID, Start: startDays(t), Learned: f.n, Days: roundTo(f.days(f.medianG), 1), UsualGrams: roundTo(f.medianG, 3),
			PerTenGrams: roundTo(10*f.b*float64(f.n)/(dueTrust+float64(f.n)), 2)})
	}
	ok(c, 200, "Work due dates", gin.H{"today": dayString(b.today), "works": works, "templates": templates})
}

// autoWorkDue tells companies of their late works, hourly.
func (a *App) autoWorkDue() {
	time.Sleep(6 * time.Minute)
	for {
		safely("late works", a.noticeLateWorks)
		time.Sleep(time.Hour)
	}
}

// noticeLateWorks gives each unfinished work one notice once it is past its due date (DueSent marks it; finishing
// the work or moving its date clears it). A company with more than 3 new late works at once gets one notice for them all.
func (a *App) noticeLateWorks() {
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Minute)
	defer cancel()
	var tids []string
	if err := a.col("works").Distinct(ctx, "tid", bson.M{"open": true, "due_ntf": bson.M{"$exists": false}, "is_delete": bson.M{"$ne": true}, "is_settle": bson.M{"$ne": true}}).Decode(&tids); err != nil {
		log.Printf("late works: %v", err)
		return
	}
	for _, tid := range tids {
		var company Company
		if a.readCompany(ctx, tid, &company) != nil || company.DeleteAt != nil {
			continue
		}
		if err := a.noticeLate(ctx, company); err != nil {
			log.Printf("late works of %s: %v", tid, err)
		}
	}
}

func (a *App) noticeLate(ctx context.Context, company Company) error {
	tid := company.ID
	open, err := a.findRecords(ctx, "works", bson.M{"tid": tid, "open": true, "due_ntf": bson.M{"$exists": false}, "is_delete": bson.M{"$ne": true}, "is_settle": bson.M{"$ne": true}}, options.Find().SetLimit(5000))
	if err != nil || len(open) == 0 {
		return err
	}
	b, err := a.dueLoad(ctx, tid)
	if err != nil {
		return err
	}
	a.withNames(ctx, open)
	today := dayString(b.today)
	var lines []string
	link := "/works"
	for _, r := range open {
		d := b.due(r)
		if d.Late < 1 {
			continue
		}
		// Claimed first, so two runs at once send nothing twice.
		res, e := a.col("works").UpdateOne(ctx, bson.M{"_id": r.ID, "tid": tid, "open": true, "due_ntf": bson.M{"$exists": false}}, bson.M{"$set": bson.M{"due_ntf": today}})
		if e != nil {
			return e
		}
		if res.ModifiedCount == 0 {
			continue
		}
		if len(lines) == 0 {
			link = "/works/" + r.ID
		} else {
			link = "/works"
		}
		lines = append(lines, lateLine(r, d, b.templates))
		if e := a.syncWorkReminder(ctx, r, d, b.templates); e != nil {
			log.Printf("work reminder %s: %v", r.ID, e)
		}
	}
	if len(lines) > 3 {
		a.notice(ctx, tid, Notice{Kind: noticeWorkDue, Text: fmt.Sprintf("%d works are past their due dates and not finished: %s…", len(lines), strings.Join(lines[:3], "; ")), Link: "/works"}, false)
		return nil
	}
	for _, line := range lines {
		a.notice(ctx, tid, Notice{Kind: noticeWorkDue, Text: line, Link: link}, false)
	}
	return nil
}

// lateLine says which work is late, with whom and by how much.
func lateLine(r Record, d WorkDue, templates []WorkTemplate) string {
	what := r.Name
	if i := slices.IndexFunc(templates, func(t WorkTemplate) bool { return t.ID == r.TemplateID }); i >= 0 {
		what = templates[i].Name
	}
	who := ""
	if r.CustomerName != "" {
		who = " with " + r.CustomerName
	}
	due, _ := time.Parse(time.DateOnly, d.DueDate)
	return fmt.Sprintf("%s %s%s is not finished: expected in %d day%s, by %s (%d day%s late)", r.Code, what, who, d.Days, plural(d.Days), due.Format("2 Jan"), d.Late, plural(d.Late))
}

func plural(n int) string {
	if n == 1 {
		return ""
	}
	return "s"
}

// retireMultiWorks, once at start-up: "net weight × rate, many products" became net weight × rate when every
// template took many products (2026-11-14). Its templates and works move over; a work's figures stay as they are.
func (a *App) retireMultiWorks(ctx context.Context) {
	// Once: works have no index by type, so the look for old ones read every work of every company at each start-up.
	if n, err := a.db.Collection("meta").CountDocuments(ctx, bson.M{"_id": "multi-works-retired"}); err != nil || n > 0 {
		return
	}
	defer func() {
		if ctx.Err() == nil {
			_, _ = a.db.Collection("meta").UpdateOne(ctx, bson.M{"_id": "multi-works-retired"}, bson.M{"$set": bson.M{"at": time.Now().UTC()}}, options.UpdateOne().SetUpsert(true))
		}
	}()
	res, err := a.db.Collection("companies").UpdateMany(ctx, bson.M{"w_tpl.type": "multi"}, bson.M{"$set": bson.M{"w_tpl.$[t].type": "weight"}},
		options.UpdateMany().SetArrayFilters([]any{bson.M{"t.type": "multi"}}))
	if err != nil {
		log.Printf("works: moving many-products templates to net weight × rate failed: %v", err)
	} else if res.ModifiedCount > 0 {
		log.Printf("works: %d companies' many-products templates are net weight × rate now", res.ModifiedCount)
	}
	if res, err = a.col("works").UpdateMany(ctx, bson.M{"type": "multi"}, bson.M{"$set": bson.M{"type": "weight"}}); err != nil {
		log.Printf("works: moving many-products works to net weight × rate failed: %v", err)
	} else if res.ModifiedCount > 0 {
		log.Printf("works: %d many-products works are net weight × rate now", res.ModifiedCount)
	}
}
