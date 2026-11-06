package app

import (
	"context"
	"fmt"
	"log"
	"strings"
	"time"

	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// validRackClear accepts the times Settings offers: 1, 2, 6 or 12 months, or any number of days up to ten years.
func validRackClear(after int, unit string) bool {
	return (unit == "months" && (after == 1 || after == 2 || after == 6 || after == 12)) || (unit == "days" && after >= 1 && after <= 3650)
}

// rackClearSince is the start of the time a line must have gone unused.
func rackClearSince(s Settings, now time.Time) time.Time {
	if s.RackClearUnit == "days" {
		return now.AddDate(0, 0, -s.RackClearAfter)
	}
	return now.AddDate(0, -s.RackClearAfter, 0)
}

// rackClearLabel words the time for the activity log: "6 months", "1 day".
func rackClearLabel(s Settings) string {
	return fmt.Sprintf("%d %s", s.RackClearAfter, strings.TrimSuffix(s.RackClearUnit, map[bool]string{true: "s"}[s.RackClearAfter == 1]))
}

// stockKey is a product at one touch.
type stockKey struct {
	productID string
	touchBps  int64
}

// lastMoved is when a rack line's weight last changed; lines saved before those dates existed use the rack's.
func lastMoved(i RackItem, rack Record) time.Time {
	if !i.UsedAt.IsZero() {
		return i.UsedAt
	}
	if !i.AddedAt.IsZero() {
		return i.AddedAt
	}
	return rack.UpdatedAt
}

// splitIdle sorts a rack's lines: those of the set weight or less that neither moved nor appeared on a
// bill since go, the rest stay.
func splitIdle(rack Record, s Settings, since time.Time, billed map[stockKey]bool) (keep, gone []RackItem) {
	keep = []RackItem{}
	for _, i := range rack.RackItems {
		// A line counted in pieces alone has no weight to judge by, so it stays.
		if i.WeightMg <= s.RackClearMg && (i.WeightMg > 0 || i.Pieces == 0) && lastMoved(i, rack).Before(since) && !billed[stockKey{i.ProductID, i.TouchBps}] {
			gone = append(gone, i)
		} else {
			keep = append(keep, i)
		}
	}
	return keep, gone
}

// billedSince lists the products and touches on issued invoices dated since then. A bill counts
// whichever rack, if any, it took the weight from: that stock is in use.
func (a *App) billedSince(ctx context.Context, tid string, since time.Time) (map[stockKey]bool, error) {
	// Retail bills, in their own table, sell from stock too.
	var bills []Record
	for _, kind := range []string{"invoices", "retail"} {
		some, e := a.findRecords(ctx, kind, bson.M{"tid": tid, "is_delete": bson.M{"$ne": true}, "status": bson.M{"$ne": "draft"}, "date": bson.M{"$gte": since.Format(time.DateOnly)}}, options.Find().SetProjection(bson.M{"lines.pro_id": 1, "lines.touch": 1, "lines.s_touch": 1}))
		if e != nil {
			return nil, e
		}
		bills = append(bills, some...)
	}
	billed := map[stockKey]bool{}
	for _, b := range bills {
		for _, l := range b.Lines {
			billed[stockKey{l.ProductID, l.stockTouch()}] = true
		}
	}
	return billed, nil
}

// clearRacks takes a company's small, unused lines off its racks and says how many went. Only the rack
// changes: product stock stays, so the weight can be placed on a rack again.
func (a *App) clearRacks(ctx context.Context, company Company) (int, error) {
	s := settingsOf(company)
	if !s.RackClear {
		return 0, nil
	}
	col := a.col("racks")
	// A box is sold whole, so nothing comes off it by itself.
	racks, e := a.findRecords(ctx, "racks", bson.M{"tid": company.ID, "is_delete": bson.M{"$ne": true}, "box": bson.M{"$ne": true}, "r_items.wt": bson.M{"$lte": s.RackClearMg}})
	if e != nil || len(racks) == 0 {
		return 0, e
	}
	a.withNames(ctx, racks)
	now := time.Now().UTC().Truncate(time.Millisecond)
	since := rackClearSince(s, now)
	billed, e := a.billedSince(ctx, company.ID, since)
	if e != nil {
		return 0, e
	}
	removed := 0
	for _, rack := range racks {
		keep, gone := splitIdle(rack, s, since, billed)
		if len(gone) == 0 {
			continue
		}
		after := rack
		after.RackItems, after.WeightMg, after.UpdatedAt = keep, 0, now
		for _, i := range keep {
			after.WeightMg += i.WeightMg
		}
		names := make([]string, len(gone))
		for n, i := range gone {
			names[n] = fmt.Sprintf("%s %s %.3f g", i.ProductName, touchLabel(i.TouchBps), float64(i.WeightMg)/1000)
		}
		detail := fmt.Sprintf("Rack %s: %s · %.3f g or less, not used for %s", rack.Name, strings.Join(names, ", "), float64(s.RackClearMg)/1000, rackClearLabel(s))
		changed := false
		// A rack someone changed since it was read waits for the next check.
		e = a.tx(ctx, func(ctx context.Context) error {
			res, e := col.UpdateOne(ctx, bson.M{"_id": rack.ID, "tid": company.ID, "u_at": rack.UpdatedAt}, setFields(bson.M{"r_items": keep, "wt": after.WeightMg, "u_at": now}))
			if changed = e == nil && res.ModifiedCount == 1; !changed {
				return e
			}
			return a.auditAuto(ctx, company.ID, "auto-removed rack stock", "racks", rack.ID, detail, rack, after)
		})
		if e != nil {
			return removed, e
		}
		if changed {
			removed += len(gone)
			a.indexRecords(after)
		}
	}
	return removed, nil
}

// auditAuto logs a change the app made by itself, with nobody signed in behind it.
func (a *App) auditAuto(ctx context.Context, tid, action, entity, id, detail string, before, after any) error {
	old, e := auditSnapshot(before)
	if e != nil {
		return e
	}
	next, e := auditSnapshot(after)
	if e != nil {
		return e
	}
	_, e = a.db.Collection("audit").InsertOne(ctx, Audit{ID: uuid.NewString(), TenantID: tid, Actor: "Automatic", Action: action, Entity: entity, RecordID: id, Detail: boundAuditText(detail, 2000), At: time.Now().UTC(), Before: old, After: next, Changes: auditChanges(old, next)})
	return e
}

// autoClearRacks checks every company that turned it on, soon after start and then hourly.
func (a *App) autoClearRacks() {
	time.Sleep(time.Minute)
	for {
		safely("rack auto-remove", a.clearDueRacks)
		time.Sleep(time.Hour)
	}
}
func (a *App) clearDueRacks() {
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Minute)
	defer cancel()
	cur, e := a.db.Collection("companies").Find(ctx, bson.M{"set.rc_on": true})
	if e != nil {
		log.Printf("rack auto-remove: %v", e)
		return
	}
	var companies []Company
	if e = cur.All(ctx, &companies); e != nil {
		log.Printf("rack auto-remove: %v", e)
		return
	}
	for _, c := range companies {
		removed, e := a.clearRacks(ctx, c)
		if e != nil {
			log.Printf("rack auto-remove for %s: %v", c.ID, e)
		}
		if removed > 0 {
			a.notifyLow(c.ID) // no request behind this change, so watchStock and announce do not see it
			a.changed(c.ID, "records", "")
		}
	}
}
