package app

import (
	"context"
	"errors"
	"fmt"
	"log"
	"slices"
	"strings"
	"time"
	"unicode/utf8"

	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"annexprime/backend/internal/docdb"
	"annexprime/backend/internal/docdb/options"
)

// Reminders another record keeps in step (Reminder.SrcKind, SrcID): an order with a due date that asks to be reminded
// (Record.Remind), and each milestone of a planner that does (planner.go). The record is the one that says: saving it
// writes the reminder's name, type, date and person, opens or closes it, or removes it when it stops reminding. The
// reminder keeps what is its own: its emails, and for an order how many days before it reminds (a milestone keeps
// those days itself; changed on the reminder, they are written back to it).

// reminderLink is what a record says of the reminder it keeps.
type reminderLink struct {
	Kind, ID   string // "orders" and the order's ID; "planners" and "<planner ID>:<milestone ID>"
	Want       bool   // it reminds; false: its reminder goes
	Open       bool   // still to do; false: its reminder closes (done, cancelled, invoiced)
	Title      string
	Type       string // "order" or "milestone"
	Due        string
	Notes      string
	PartyKind  string
	PartyID    string
	RemindDays int  // the days before its date it reminds, for a new reminder
	SetDays    bool // the record keeps RemindDays (a milestone's); else an existing reminder keeps its own (an order's)
}

// linkNotes cuts a record's notes to what a reminder holds (500 characters).
func linkNotes(s string) string {
	s = strings.TrimSpace(s)
	if r := []rune(s); len(r) > 500 {
		s = string(r[:499]) + "…"
	}
	return s
}

// linkTitle makes a reminder's name of 2–100 characters from a record's.
func linkTitle(s string) string {
	s = clipText(s, 100)
	if utf8.RuneCountInString(s) < 2 {
		s += " reminder"
	}
	return s
}

// syncReminder writes the reminder a record keeps, in the transaction of ctx: adds it, changes it, closes or opens it,
// or removes it. changed: something was written. A company at its limit of reminders gets no new one; the record still
// saves.
func (a *App) syncReminder(ctx context.Context, tid string, l reminderLink) (changed bool, err error) {
	col := a.db.Collection("reminders")
	filter := bson.M{"tid": tid, "src_k": l.Kind, "src_id": l.ID}
	var r Reminder
	err = col.FindOne(ctx, filter).Decode(&r)
	have := err == nil
	if err != nil && !errors.Is(err, docdb.ErrNoDocuments) {
		return false, err
	}
	if !l.Want || !validDay(l.Due) {
		if !have {
			return false, nil
		}
		_, err = col.DeleteOne(ctx, bson.M{"_id": r.ID, "tid": tid})
		return err == nil, err
	}
	now := time.Now().UTC().Truncate(time.Millisecond)
	title := linkTitle(l.Title)
	notes := linkNotes(l.Notes)
	day, _ := time.Parse(time.DateOnly, l.Due)
	if !have {
		if !l.Open {
			return false, nil // a closed record starts no reminder
		}
		n, e := col.CountDocuments(ctx, bson.M{"tid": tid})
		if e != nil {
			return false, e
		}
		if n >= maxReminders {
			return false, nil
		}
		r = Reminder{ID: uuid.NewString(), TenantID: tid, Title: title, Type: l.Type, DueDate: l.Due, Day: day.Day(), Repeat: "once", PartyKind: l.PartyKind, PartyID: l.PartyID, Notes: notes, RemindDays: min(max(l.RemindDays, 0), 60), SrcKind: l.Kind, SrcID: l.ID, CreatedAt: now, UpdatedAt: now}
		_, err = col.InsertOne(ctx, r)
		if err == nil && l.Open {
			a.notifyReminderIfDue(ctx, r)
		}
		return err == nil, err
	}
	next := r
	next.Title, next.Type, next.Repeat, next.Every, next.Unit, next.Until, next.Times = title, l.Type, "once", 0, "", "", 0
	next.PartyKind, next.PartyID, next.Notes, next.Done = l.PartyKind, l.PartyID, notes, !l.Open
	// An order's reminder marked done by hand for this due date stays done while the order keeps that date; a milestone's
	// follows its tick, which marking its reminder done set too.
	if l.Kind == "orders" && l.Open && r.Done && r.DueDate == l.Due && len(r.Paid) > 0 && r.Paid[len(r.Paid)-1].DueDate == l.Due {
		next.Done = true
	}
	if next.DueDate != l.Due {
		next.DueDate, next.Day = l.Due, day.Day()
	}
	if l.SetDays {
		next.RemindDays = min(max(l.RemindDays, 0), 60)
	}
	if next.RemindDays == r.RemindDays && next.Title == r.Title && next.Type == r.Type && next.Repeat == r.Repeat && next.Every == r.Every && next.Unit == r.Unit && next.Until == r.Until && next.Times == r.Times &&
		next.PartyKind == r.PartyKind && next.PartyID == r.PartyID && next.Notes == r.Notes && next.Done == r.Done && next.DueDate == r.DueDate {
		return false, nil
	}
	next.UpdatedAt = now
	_, err = col.ReplaceOne(ctx, bson.M{"_id": r.ID, "tid": tid}, next)
	if err == nil && !next.Done {
		a.notifyReminderIfDue(ctx, next)
	}
	return err == nil, err
}

// orderOpen: an order still to make or deliver.
func orderOpen(r Record) bool {
	return !r.IsDelete && r.ConvertedID == "" && slices.Contains([]string{"open", "in_progress", "ready"}, r.Status)
}

// orderLink is the reminder an order keeps: on its due date, for its party, while it is open.
func orderLink(r Record) reminderLink {
	what := "Order"
	if r.Type == "purchase" {
		what = "Purchase order"
	}
	title := strings.TrimSpace(what + " " + r.Code)
	if r.CustomerName != "" {
		title += " · " + r.CustomerName
	}
	notes := fmt.Sprintf("%d line%s", len(r.Lines), map[bool]string{true: "", false: "s"}[len(r.Lines) == 1])
	if n := strings.TrimSpace(r.Notes); n != "" {
		notes += " · " + n
	}
	return reminderLink{Kind: "orders", ID: r.ID, Want: r.Remind && r.DueDate != "" && !r.IsDelete, Open: orderOpen(r), Title: title, Type: "order", Due: r.DueDate, Notes: notes, PartyKind: "customers", PartyID: r.CustomerID, RemindDays: 1}
}

// companyHasReminders checks whether company tid's plan/privilege opens Annex Reminder ("reminders").
func (a *App) companyHasReminders(ctx context.Context, tid string) bool {
	acc, err := a.accessFor(ctx, tid)
	return err == nil && acc.has("reminders")
}

// syncOrderReminder keeps an order's reminder in step with it; when an open order's due date is reached and the
// company has the reminders privilege, it automatically enables reminding and generates a reminder.
func (a *App) syncOrderReminder(ctx context.Context, r Record) error {
	if r.Kind != "orders" {
		return nil
	}
	today := time.Now().In(ist).Format(time.DateOnly)
	if !r.Remind && orderOpen(r) && r.DueDate != "" && r.DueDate <= today && a.companyHasReminders(ctx, r.TenantID) {
		r.Remind = true
		_, _ = a.col("orders").UpdateOne(ctx, bson.M{"_id": r.ID, "tid": r.TenantID}, bson.M{"$set": bson.M{"remind": true}})
	}
	changed, err := a.syncReminder(ctx, r.TenantID, orderLink(r))
	if err == nil && changed {
		a.changed(r.TenantID, "reminders", "")
	}
	return err
}

// syncWorkReminder creates or updates a reminder when an unfinished work passes its predicted due date.
func (a *App) syncWorkReminder(ctx context.Context, r Record, d WorkDue, templates []WorkTemplate) error {
	if r.Kind != "works" || !a.companyHasReminders(ctx, r.TenantID) {
		return nil
	}
	what := r.Name
	if i := slices.IndexFunc(templates, func(t WorkTemplate) bool { return t.ID == r.TemplateID }); i >= 0 {
		what = templates[i].Name
	}
	title := strings.TrimSpace(r.Code + " " + what)
	if r.CustomerName != "" {
		title += " · " + r.CustomerName
	}
	notes := lateLine(r, d, templates)
	changed, err := a.syncReminder(ctx, r.TenantID, reminderLink{
		Kind:       "works",
		ID:         r.ID,
		Want:       !r.IsDelete && (r.Open && d.Late >= 1),
		Open:       r.Open && !r.IsDelete,
		Title:      title,
		Type:       "work",
		Due:        d.DueDate,
		Notes:      notes,
		PartyKind:  "employees",
		PartyID:    r.CustomerID,
		RemindDays: 0,
	})
	if err == nil && changed {
		a.changed(r.TenantID, "reminders", "")
	}
	return err
}

// closeWorkReminder closes or removes a work's reminder when the work is finished or deleted.
func (a *App) closeWorkReminder(ctx context.Context, r Record) error {
	if r.Kind != "works" {
		return nil
	}
	changed, err := a.syncReminder(ctx, r.TenantID, reminderLink{Kind: "works", ID: r.ID, Want: false})
	if err == nil && changed {
		a.changed(r.TenantID, "reminders", "")
	}
	return err
}

// autoDueReminders runs hourly to coordinate open orders and planner milestones whose due dates have been reached
// with Annex Reminder, using the company's reminders privilege.
func (a *App) autoDueReminders() {
	time.Sleep(4 * time.Minute)
	for {
		safely("due reminders", a.checkDueReminders)
		time.Sleep(time.Hour)
	}
}

func (a *App) checkDueReminders() {
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Minute)
	defer cancel()
	today := time.Now().In(ist).Format(time.DateOnly)
	// 1. Open orders whose due date is reached and Remind is not yet set.
	cur, err := a.col("orders").Find(ctx, bson.M{
		"due":       bson.M{"$gt": "", "$lte": today},
		"remind":    bson.M{"$ne": true},
		"is_delete": bson.M{"$ne": true},
		"conv":      bson.M{"$in": []any{"", nil}},
		"status":    bson.M{"$in": []string{"open", "in_progress", "ready"}},
	}, options.Find().SetLimit(2000))
	if err != nil {
		log.Printf("due reminders orders: %v", err)
	} else {
		var orders []Record
		_ = cur.All(ctx, &orders)
		a.withNames(ctx, orders)
		for _, o := range orders {
			if err := a.syncOrderReminder(ctx, o); err != nil {
				log.Printf("due order reminder %s: %v", o.ID, err)
			}
		}
	}
	// 2. Planners with open milestones whose due date is reached and Remind is not yet set.
	pcur, err := a.db.Collection("planners").Find(ctx, bson.M{
		"ms": bson.M{"$elemMatch": bson.M{
			"done":   bson.M{"$ne": true},
			"remind": bson.M{"$ne": true},
			"due":    bson.M{"$gt": "", "$lte": today},
		}},
	}, options.Find().SetLimit(2000))
	if err != nil {
		log.Printf("due reminders planners: %v", err)
		return
	}
	var planners []Planner
	_ = pcur.All(ctx, &planners)
	for _, p := range planners {
		if !a.companyHasReminders(ctx, p.TenantID) {
			continue
		}
		updated := false
		for i := range p.Milestones {
			m := &p.Milestones[i]
			if !m.Done && !m.Remind && m.DueDate != "" && m.DueDate <= today {
				m.Remind = true
				updated = true
			}
		}
		if updated {
			_, _ = a.db.Collection("planners").UpdateOne(ctx, bson.M{"_id": p.ID, "tid": p.TenantID}, bson.M{"$set": bson.M{"ms": p.Milestones}})
			if changed, err := a.syncPlannerReminders(ctx, p, nil); err == nil && changed {
				a.changed(p.TenantID, "reminders", "")
			}
		}
	}
}

// unlinkReminder turns reminding off on the record a deleted reminder followed: the order's Remind, the milestone's.
func (a *App) unlinkReminder(ctx context.Context, tid string, r Reminder) error {
	switch r.SrcKind {
	case "orders":
		_, err := a.col("orders").UpdateOne(ctx, bson.M{"_id": r.SrcID, "tid": tid}, bson.M{"$unset": bson.M{"remind": ""}})
		return err
	case "planners":
		plan, milestone, _ := strings.Cut(r.SrcID, ":")
		_, err := a.db.Collection("planners").UpdateOne(ctx, bson.M{"_id": plan, "tid": tid, "ms.id": milestone}, bson.M{"$set": bson.M{"ms.$.remind": false}})
		return err
	}
	return nil
}
