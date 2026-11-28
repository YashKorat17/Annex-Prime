package app

import (
	"context"
	"log"
	"time"

	"annexprime/backend/internal/docdb"
	"annexprime/backend/internal/patterns"

	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// The patterns the forecast found (internal/patterns) are kept in the statistics database: ai_patterns holds each one's
// latest state (factors, check, status, problem), one document per company, metal, series and pattern, and
// ai_pattern_checks one document a day per pattern with what its check said, so the page shows how often a pattern
// passed and how often it failed, not only today's word.

// patternCheck is one day's check of a pattern.
type patternCheck struct {
	Day    string  `json:"day"`
	Status string  `json:"status"`
	Gain   float64 `json:"gain"`
}

// patternHistory is what the checks said over the last 90 days.
type patternHistory struct {
	Checks int            `json:"checks"`
	Used   int            `json:"used"`   // days it passed and went into the forecast
	Errors int            `json:"errors"` // days it made predictions worse or could not be measured
	Weak   int            `json:"weak"`
	Since  string         `json:"since,omitempty"` // the first day it was kept
	Recent []patternCheck `json:"recent"`         // the last 14 checks, oldest first
}

type storedPattern struct {
	patterns.Pattern
	History patternHistory `json:"history"`
}

type patternDoc struct {
	ID        string           `bson:"_id"`
	TenantID  string           `bson:"tid"`
	Metal     Metal            `bson:"c"`
	Series    string           `bson:"series"` // sales:amount, sales:weight, sales:fine, profit:amount, profit:fine
	PatternID string           `bson:"pid"`
	Day       string           `bson:"day"` // the day it was last checked
	Pattern   patterns.Pattern `bson:"p"`
	First     string           `bson:"first"`
	UpdatedAt time.Time        `bson:"u_at"`
}

type patternCheckDoc struct {
	ID        string  `bson:"_id"`
	TenantID  string  `bson:"tid"`
	Metal     Metal   `bson:"c"`
	Series    string  `bson:"series"`
	PatternID string  `bson:"pid"`
	Day       string  `bson:"day"`
	Status    string  `bson:"status"`
	Gain      float64 `bson:"gain"`
}

// patternBook keeps today's patterns of every series and answers them with their history.
func (a *App) patternBook(ctx context.Context, tid string, metal Metal, today string, found map[string][]patterns.Pattern) map[string][]storedPattern {
	out := map[string][]storedPattern{}
	for series, list := range found {
		rows := make([]storedPattern, 0, len(list))
		for _, p := range list {
			rows = append(rows, storedPattern{Pattern: p, History: patternHistory{Recent: []patternCheck{}}})
		}
		out[series] = rows
	}
	if a.scylla == nil {
		return out
	}
	db := a.statsDB()
	now := time.Now().UTC()
	var latest, checks []mongo.WriteModel
	for series, list := range found {
		for _, p := range list {
			id := statPredID("pattern", tid, string(metal), series, p.ID)
			latest = append(latest, mongo.NewUpdateOneModel().SetFilter(bson.M{"_id": id}).SetUpsert(true).SetUpdate(bson.M{
				"$set":         bson.M{"tid": tid, "c": metal, "series": series, "pid": p.ID, "day": today, "p": p, "u_at": now},
				"$setOnInsert": bson.M{"first": today},
			}))
			gain := 0.0
			if p.Check != nil {
				gain = roundTo(p.Check.Gain, 4)
			}
			checks = append(checks, mongo.NewReplaceOneModel().SetFilter(bson.M{"_id": statPredID("pattern-check", tid, string(metal), series, p.ID, today)}).SetUpsert(true).SetReplacement(patternCheckDoc{
				ID: statPredID("pattern-check", tid, string(metal), series, p.ID, today), TenantID: tid, Metal: metal, Series: series, PatternID: p.ID, Day: today, Status: string(p.Status), Gain: gain,
			}))
		}
	}
	if len(latest) > 0 {
		if _, err := db.Collection("ai_patterns").BulkWrite(ctx, latest, options.BulkWrite().SetOrdered(false)); err != nil {
			log.Printf("statistics: storing patterns failed: %v", err)
		}
		if _, err := db.Collection("ai_pattern_checks").BulkWrite(ctx, checks, options.BulkWrite().SetOrdered(false)); err != nil {
			log.Printf("statistics: storing pattern checks failed: %v", err)
		}
	}
	since := map[string]string{}
	if cur, err := db.Collection("ai_patterns").Find(ctx, bson.M{"tid": tid, "c": metal}, options.Find().SetProjection(bson.M{"series": 1, "pid": 1, "first": 1})); err == nil {
		var docs []patternDoc
		if cur.All(ctx, &docs) == nil {
			for _, d := range docs {
				since[d.Series+"|"+d.PatternID] = d.First
			}
		}
	}
	from, _ := dayNumber(today)
	hist := map[string]*patternHistory{}
	if cur, err := db.Collection("ai_pattern_checks").Find(ctx, bson.M{"tid": tid, "c": metal, "day": bson.M{"$gt": dayString(from - 90)}}, options.Find().SetSort(bson.D{{Key: "day", Value: 1}})); err == nil {
		var docs []patternCheckDoc
		if cur.All(ctx, &docs) == nil {
			for _, d := range docs {
				key := d.Series + "|" + d.PatternID
				h := hist[key]
				if h == nil {
					h = &patternHistory{}
					hist[key] = h
				}
				h.Checks++
				switch patterns.Status(d.Status) {
				case patterns.Active:
					h.Used++
				case patterns.Failed:
					h.Errors++
				case patterns.Weak:
					h.Weak++
				}
				h.Recent = append(h.Recent, patternCheck{Day: d.Day, Status: d.Status, Gain: d.Gain})
			}
		}
	}
	for series, rows := range out {
		for i := range rows {
			key := series + "|" + rows[i].ID
			if h := hist[key]; h != nil {
				if len(h.Recent) > 14 {
					h.Recent = h.Recent[len(h.Recent)-14:]
				}
				rows[i].History = *h
			}
			rows[i].History.Since = since[key]
		}
	}
	return out
}

// ensurePatternIndexes is called with the statistics indexes (aistats.go).
func ensurePatternIndexes(ctx context.Context, db *docdb.Database) error {
	if _, err := db.Collection("ai_patterns").Indexes().CreateOne(ctx, mongo.IndexModel{Keys: bson.D{{Key: "tid", Value: 1}, {Key: "c", Value: 1}}}); err != nil {
		return err
	}
	_, err := db.Collection("ai_pattern_checks").Indexes().CreateOne(ctx, mongo.IndexModel{Keys: bson.D{{Key: "tid", Value: 1}, {Key: "c", Value: 1}, {Key: "day", Value: 1}}})
	return err
}
