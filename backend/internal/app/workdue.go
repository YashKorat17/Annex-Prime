package app

import (
	"context"
	"encoding/json"
	"fmt"
	"log"
	"net/http"
	"net/url"
	"slices"
	"strings"
	"time"

	"annexprime/backend/internal/docdb/options"
	"go.mongodb.org/mongo-driver/v2/bson"
)

const defaultWorkDays = 3

// WorkDue is a predicted work completion entry returned by the Rust stats service.
type WorkDue struct {
	ID      string  `json:"id"`
	Days    int     `json:"days"`
	DueDate string  `json:"dueDate"`
	Late    int     `json:"late"`
	Learned int     `json:"learned"`
	Pace    float64 `json:"pace"`
}

// autoWorkDue tells companies of their late works, hourly.
func (a *App) autoWorkDue() {
	time.Sleep(6 * time.Minute)
	for {
		safely("late works", a.noticeLateWorks)
		time.Sleep(time.Hour)
	}
}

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
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, a.statsURL("/internal/works/due?tid="+url.QueryEscape(tid)), nil)
	if err != nil {
		return err
	}
	resp, err := statsHTTP.Do(req)
	if err != nil {
		return err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return fmt.Errorf("rust works due status %d", resp.StatusCode)
	}
	var payload struct {
		Today     string `json:"today"`
		LateItems []struct {
			WorkID string  `json:"workId"`
			Due    WorkDue `json:"due"`
			Line   string  `json:"line"`
		} `json:"lateItems"`
	}
	if err := json.NewDecoder(resp.Body).Decode(&payload); err != nil {
		return err
	}
	if len(payload.LateItems) == 0 {
		return nil
	}
	ids := make([]string, 0, len(payload.LateItems))
	for _, it := range payload.LateItems {
		ids = append(ids, it.WorkID)
	}
	byID, err := a.recordsByID(ctx, tid, "works", ids)
	if err != nil {
		return err
	}
	open := make([]Record, 0, len(byID))
	for _, it := range payload.LateItems {
		if r, ok := byID[it.WorkID]; ok {
			open = append(open, r)
		}
	}
	a.withNames(ctx, open)
	byID = map[string]Record{}
	for _, r := range open {
		byID[r.ID] = r
	}
	templates := company.WorkTemplates
	var lines []string
	link := "/works"
	for _, it := range payload.LateItems {
		r, ok := byID[it.WorkID]
		if !ok {
			continue
		}
		res, e := a.col("works").UpdateOne(ctx, bson.M{"_id": r.ID, "tid": tid, "open": true, "due_ntf": bson.M{"$exists": false}}, bson.M{"$set": bson.M{"due_ntf": payload.Today}})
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
		lines = append(lines, it.Line)
		if e := a.syncWorkReminder(ctx, r, it.Due, templates); e != nil {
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

// retireMultiWorks, once at start-up: moves legacy "multi" templates & works to net weight x rate.
func (a *App) retireMultiWorks(ctx context.Context) {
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
