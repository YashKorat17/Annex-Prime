package app

import (
	"context"
	"errors"
	"slices"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// Annex Reminder (More apps): what the company has to pay and when — salaries, vendor and purchase bills, rent,
// loan instalments, tax, utilities — each due on a date, once or again every week, month, quarter or year,
// optionally for an employee or a customer/supplier. Marking one paid keeps the payment in its history and moves a
// repeating reminder to its next date; a one-time reminder closes. Reminders only remind: they post nothing to
// any balance, and the payment itself is still entered under Payments or Work payments.
// They are finance, so they follow the expenses permission: staff and viewers see none.

var (
	reminderTypes   = []string{"salary", "bill", "purchase", "rent", "loan", "tax", "utility", "other"}
	reminderRepeats = []string{"once", "weekly", "monthly", "quarterly", "yearly"}
)

const (
	maxReminders    = 1000
	maxReminderPaid = 60 // the newest payments kept on a reminder
)

// Reminder is one payment to remember. DueDate is the next time it falls due; Day is the day of the month
// a monthly, quarterly or yearly reminder keeps (31 falls on the month's last day).
type Reminder struct {
	ID          string         `bson:"_id" json:"id"`
	TenantID    string         `bson:"tid" json:"-"`
	Title       string         `bson:"title" json:"title"`
	Type        string         `bson:"type" json:"type"`
	AmountPaise int64          `bson:"amt,omitempty" json:"amountPaise"`
	DueDate     string         `bson:"due" json:"dueDate"`
	Day         int            `bson:"day,omitempty" json:"-"`
	Repeat      string         `bson:"rep" json:"repeat"`
	PartyKind   string         `bson:"p_kind,omitempty" json:"partyKind,omitempty"`
	PartyID     string         `bson:"p_id,omitempty" json:"partyId,omitempty"`
	Notes       string         `bson:"notes,omitempty" json:"notes,omitempty"`
	RemindDays  int            `bson:"before,omitempty" json:"remindDays"`
	Done        bool           `bson:"done,omitempty" json:"done"`
	Paid        []ReminderPaid `bson:"paid,omitempty" json:"paid,omitempty"`
	CreatedAt   time.Time      `bson:"c_at" json:"createdAt"`
	CreatedBy   string         `bson:"c_by,omitempty" json:"-"`
	UpdatedAt   time.Time      `bson:"u_at" json:"updatedAt"`
}

// ReminderPaid is one time a reminder was marked paid: the due date it settled, when it was paid, how much and by whom.
type ReminderPaid struct {
	DueDate     string `bson:"due" json:"dueDate"`
	Date        string `bson:"date" json:"date"`
	AmountPaise int64  `bson:"amt,omitempty" json:"amountPaise"`
	Note        string `bson:"note,omitempty" json:"note,omitempty"`
	By          string `bson:"by,omitempty" json:"by,omitempty"`
}

type reminderInput struct {
	Title       string `json:"title"`
	Type        string `json:"type"`
	AmountPaise int64  `json:"amountPaise"`
	DueDate     string `json:"dueDate"`
	Repeat      string `json:"repeat"`
	PartyKind   string `json:"partyKind"`
	PartyID     string `json:"partyId"`
	Notes       string `json:"notes"`
	RemindDays  int    `json:"remindDays"`
	Done        *bool  `json:"done"`
}

func validDay(s string) bool {
	_, err := time.Parse(time.DateOnly, s)
	return err == nil
}

// nextDue is the date after due for a repeat: a week on, or 1, 3 or 12 months on at the kept day of the month,
// on the month's last day when it is shorter (31 January, 28 February, 31 March).
func nextDue(due, repeat string, day int) string {
	t, err := time.Parse(time.DateOnly, due)
	if err != nil {
		return due
	}
	months := map[string]int{"monthly": 1, "quarterly": 3, "yearly": 12}[repeat]
	if repeat == "weekly" {
		return t.AddDate(0, 0, 7).Format(time.DateOnly)
	}
	if months == 0 {
		return due
	}
	if day < 1 || day > 31 {
		day = t.Day()
	}
	first := time.Date(t.Year(), t.Month()+time.Month(months), 1, 0, 0, 0, 0, time.UTC)
	last := first.AddDate(0, 1, -1).Day()
	return time.Date(first.Year(), first.Month(), min(day, last), 0, 0, 0, 0, time.UTC).Format(time.DateOnly)
}

// cleanReminder checks a reminder's fields and the party it names.
func (a *App) cleanReminder(ctx context.Context, tid string, in *reminderInput) error {
	in.Title = titleWords(in.Title)
	in.Notes = strings.TrimSpace(in.Notes)
	switch {
	case len(in.Title) < 2 || len(in.Title) > 100:
		return businessError("Name the reminder in 2–100 characters, such as Shop Rent or Salary")
	case !slices.Contains(reminderTypes, in.Type):
		return businessError("Choose what the reminder is for")
	case in.AmountPaise < 0 || in.AmountPaise > maxMoney:
		return businessError("The amount is outside the supported range")
	case !validDay(in.DueDate):
		return businessError("Choose the date it is due")
	case !slices.Contains(reminderRepeats, in.Repeat):
		return businessError("Choose once, every week, month, quarter or year")
	case len(in.Notes) > 500:
		return businessError("Notes are up to 500 characters")
	case in.RemindDays < 0 || in.RemindDays > 60:
		return businessError("Remind 0–60 days before")
	case in.PartyKind != "" && in.PartyKind != "customers" && in.PartyKind != "employees":
		return businessError("A reminder is for an employee, a customer or supplier, or no one")
	}
	if in.PartyKind == "" || in.PartyID == "" {
		in.PartyKind, in.PartyID = "", ""
		return nil
	}
	party, err := a.getRecord(ctx, tid, in.PartyKind, in.PartyID)
	if errors.Is(err, mongo.ErrNoDocuments) || (err == nil && party.IsDelete) {
		return businessError("The person this reminder is for was removed; choose another")
	}
	return err
}

// listReminders: GET /reminders, the company's reminders, the soonest due first.
func (a *App) listReminders(c *gin.Context) {
	if !requireRead(c, "expenses") {
		return
	}
	cur, err := a.db.Collection("reminders").Find(c.Request.Context(), bson.M{"tid": tenant(c)}, options.Find().SetSort(bson.D{{Key: "due", Value: 1}, {Key: "_id", Value: 1}}).SetLimit(maxReminders))
	if err != nil {
		dbError(c, err)
		return
	}
	list := []Reminder{}
	if err = cur.All(c.Request.Context(), &list); err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, "Reminders", list)
}

// reminderOf reads one of the company's reminders.
func (a *App) reminderOf(ctx context.Context, tid, id string) (Reminder, error) {
	var r Reminder
	err := a.db.Collection("reminders").FindOne(ctx, bson.M{"_id": id, "tid": tid}).Decode(&r)
	if errors.Is(err, mongo.ErrNoDocuments) {
		return r, businessError("This reminder was deleted")
	}
	return r, err
}

// saveReminder: POST /reminders adds one; PATCH /reminders/:id changes it (done: false opens a closed one again).
// The payments it holds stay.
func (a *App) saveReminder(c *gin.Context) {
	if !requireWrite(c, "expenses") {
		return
	}
	var in reminderInput
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid reminder", err)
		return
	}
	id := c.Param("id")
	var saved Reminder
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		if e := a.cleanReminder(ctx, tenant(c), &in); e != nil {
			return e
		}
		day, _ := time.Parse(time.DateOnly, in.DueDate)
		now := time.Now().UTC().Truncate(time.Millisecond)
		if id == "" {
			if n, e := a.db.Collection("reminders").CountDocuments(ctx, bson.M{"tid": tenant(c)}); e != nil {
				return e
			} else if n >= maxReminders {
				return businessError("A company keeps up to 1,000 reminders; delete old ones first")
			}
			saved = Reminder{ID: uuid.NewString(), TenantID: tenant(c), Title: in.Title, Type: in.Type, AmountPaise: in.AmountPaise, DueDate: in.DueDate, Day: day.Day(), Repeat: in.Repeat, PartyKind: in.PartyKind, PartyID: in.PartyID, Notes: in.Notes, RemindDays: in.RemindDays, CreatedAt: now, CreatedBy: actor(c).ID, UpdatedAt: now}
			if _, e := a.db.Collection("reminders").InsertOne(ctx, saved); e != nil {
				return e
			}
			return a.auditChange(ctx, c, "created reminder", "reminders", saved.ID, saved.Title, nil, saved)
		}
		before, e := a.reminderOf(ctx, tenant(c), id)
		if e != nil {
			return e
		}
		saved = before
		saved.Title, saved.Type, saved.AmountPaise, saved.Repeat, saved.PartyKind, saved.PartyID, saved.Notes, saved.RemindDays, saved.UpdatedAt = in.Title, in.Type, in.AmountPaise, in.Repeat, in.PartyKind, in.PartyID, in.Notes, in.RemindDays, now
		if in.DueDate != before.DueDate {
			saved.DueDate, saved.Day = in.DueDate, day.Day()
		}
		if in.Done != nil {
			saved.Done = *in.Done
		}
		if _, e = a.db.Collection("reminders").ReplaceOne(ctx, bson.M{"_id": id, "tid": tenant(c)}, saved); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "updated reminder", "reminders", saved.ID, saved.Title, before, saved)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	ok(c, map[bool]int{true: 201, false: 200}[id == ""], "Reminder "+saved.Title+" saved", saved)
}

// deleteReminder: DELETE /reminders/:id. Payments entered for it stay where they were entered.
func (a *App) deleteReminder(c *gin.Context) {
	if !requireWrite(c, "expenses") {
		return
	}
	var gone Reminder
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		var e error
		if gone, e = a.reminderOf(ctx, tenant(c), c.Param("id")); e != nil {
			return e
		}
		if _, e = a.db.Collection("reminders").DeleteOne(ctx, bson.M{"_id": gone.ID, "tid": tenant(c)}); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "deleted reminder", "reminders", gone.ID, gone.Title, gone, nil)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	ok(c, 200, "Reminder "+gone.Title+" deleted", nil)
}

// payReminder: POST /reminders/:id/paid {date, amountPaise, note} marks the due date paid. A repeating
// reminder moves to its next date; a one-time one closes. POST /reminders/:id/undo takes the last payment
// back, to the date it settled.
func (a *App) payReminder(c *gin.Context) {
	if !requireWrite(c, "expenses") {
		return
	}
	var in struct {
		Date        string `json:"date"`
		AmountPaise int64  `json:"amountPaise"`
		Note        string `json:"note"`
	}
	undo := strings.HasSuffix(c.FullPath(), "/undo")
	if !undo {
		if err := c.ShouldBindJSON(&in); err != nil {
			badBody(c, "Invalid payment", err)
			return
		}
		if in.Note = strings.TrimSpace(in.Note); !validDay(in.Date) || in.AmountPaise < 0 || in.AmountPaise > maxMoney || len(in.Note) > 200 {
			fail(c, 400, "Enter the date it was paid, an amount of zero or more and a note of up to 200 characters")
			return
		}
	}
	var saved Reminder
	message := ""
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		before, e := a.reminderOf(ctx, tenant(c), c.Param("id"))
		if e != nil {
			return e
		}
		saved = before
		saved.Paid = slices.Clone(before.Paid)
		saved.UpdatedAt = time.Now().UTC().Truncate(time.Millisecond)
		action := "paid reminder"
		if undo {
			if len(saved.Paid) == 0 {
				return businessError("Nothing was marked paid on this reminder")
			}
			last := saved.Paid[len(saved.Paid)-1]
			saved.Paid = saved.Paid[:len(saved.Paid)-1]
			saved.DueDate, saved.Done, action = last.DueDate, false, "took back reminder payment"
			message = "Payment taken back; " + saved.Title + " is due on " + saved.DueDate + " again"
		} else {
			if before.Done {
				return businessError("This reminder is closed; open it again to mark it paid")
			}
			saved.Paid = append(saved.Paid, ReminderPaid{DueDate: before.DueDate, Date: in.Date, AmountPaise: in.AmountPaise, Note: in.Note, By: actor(c).Name})
			if len(saved.Paid) > maxReminderPaid {
				saved.Paid = saved.Paid[len(saved.Paid)-maxReminderPaid:]
			}
			if before.Repeat == "once" {
				saved.Done = true
				message = saved.Title + " paid and closed"
			} else {
				saved.DueDate = nextDue(before.DueDate, before.Repeat, before.Day)
				message = saved.Title + " paid; next due on " + saved.DueDate
			}
		}
		if _, e = a.db.Collection("reminders").ReplaceOne(ctx, bson.M{"_id": saved.ID, "tid": tenant(c)}, saved); e != nil {
			return e
		}
		return a.auditChange(ctx, c, action, "reminders", saved.ID, saved.Title, before, saved)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	ok(c, 200, message, saved)
}
