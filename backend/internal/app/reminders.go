package app

import (
	"cmp"
	"context"
	"errors"
	"fmt"
	"log"
	"slices"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"annexprime/backend/internal/docdb"
	"annexprime/backend/internal/docdb/options"
)

// Annex Reminder (More apps): what the company has to pay or receive (Flow) and when — salaries, vendor and purchase bills, rent,
// loan instalments, tax, utilities — each due on a date, once or again (every day, week, 2 weeks, month, 2, 3 or
// 6 months, year, or every N days, weeks, months or years), until a date or for a number of times if it ends,
// optionally for an employee or a customer/supplier. Marking one paid keeps the payment in its history and moves a
// repeating reminder to its next date; a one-time reminder, or one past its end, closes. A payment marked on a
// reminder (a bill, a salary, rent, anything) goes into Expenses & Incomes by itself, as an expense (an income, on a receiving reminder) of its type that names the
// reminder (Record.ReminderID), unless the person unticks it; taking the payment back takes that expense off too.
// Reminders post nothing to any party's balance: a payment to a supplier or for an employee's work is still entered
// under Payments or Work payments.
// Some reminders follow another record (SrcKind, SrcID; syncReminder): an order with a due date that asks to be
// reminded, and a milestone of a planner (planner.go). The record keeps the reminder's name, date and person in step and
// closes it when the order is done or the milestone ticked; marking such a reminder done files no expense and ticks the
// milestone too, and deleting it turns the record's reminding off.
// A reminder can also email: when it starts reminding, on its due day and once when it is overdue (mailReminders),
// and at once with Email now. They are finance, so they follow the expenses permission: staff and viewers see none.

var (
	reminderTypes   = []string{"salary", "bill", "purchase", "rent", "loan", "tax", "utility", "other", "order", "milestone", "work"}
	reminderRepeats = []string{"once", "daily", "weekly", "biweekly", "monthly", "bimonthly", "quarterly", "halfyearly", "yearly", "custom"}
	reminderUnits   = []string{"day", "week", "month", "year"}
)

const (
	maxReminders    = 1000
	maxReminderPaid = 60 // the newest payments kept on a reminder
	maxReminderMail = 5  // addresses one reminder emails
	// reminderMailHour: reminder emails go from 8 in the morning, India time, not in the night.
	reminderMailHour = 8
)

// ist is India time, which the company's dates are in.
var ist = time.FixedZone("IST", 19800)

// Reminder is one payment to remember. DueDate is the next time it falls due; Day is the day of the month
// a reminder repeating by months or years keeps (31 falls on the month's last day). Repeat "custom" repeats every
// Every Units. Until (a date) and Times (how many payments) end a repeating reminder; Count is how many times it
// was marked paid in all (Paid keeps only the newest). Mail: it emails MailTo, or the company's notification
// addresses; MailFor and MailStep say which email (1 reminding, 2 due day, 3 overdue) went for which due date.
type Reminder struct {
	ID       string `bson:"_id" json:"id"`
	TenantID string `bson:"tid" json:"-"`
	Title    string `bson:"title" json:"title"`
	Type     string `bson:"type" json:"type"`
	// Flow: money the company pays ("") or receives ("receive"): a rent coming in, a customer's instalment. A payment
	// marked on a receiving reminder goes into Expenses & Incomes as an income.
	Flow        string         `bson:"flow,omitempty" json:"flow"`
	AmountPaise int64          `bson:"amt,omitempty" json:"amountPaise"`
	DueDate     string         `bson:"due" json:"dueDate"`
	Day         int            `bson:"day,omitempty" json:"-"`
	Repeat      string         `bson:"rep" json:"repeat"`
	Every       int            `bson:"every,omitempty" json:"every,omitempty"`
	Unit        string         `bson:"unit,omitempty" json:"unit,omitempty"`
	Until       string         `bson:"until,omitempty" json:"until,omitempty"`
	Times       int            `bson:"times,omitempty" json:"times,omitempty"`
	Count       int            `bson:"n,omitempty" json:"count"`
	PartyKind   string         `bson:"p_kind,omitempty" json:"partyKind,omitempty"`
	PartyID     string         `bson:"p_id,omitempty" json:"partyId,omitempty"`
	Notes       string         `bson:"notes,omitempty" json:"notes,omitempty"`
	RemindDays  int            `bson:"before,omitempty" json:"remindDays"`
	Mail        bool           `bson:"mail,omitempty" json:"mail"`
	MailTo     []string   `bson:"ml_to,omitempty" json:"mailTo,omitempty"`
	MailFor    string     `bson:"ml_for,omitempty" json:"-"`
	MailStep   int        `bson:"ml_st,omitempty" json:"-"`
	NoticeFor  string     `bson:"ntf_for,omitempty" json:"-"`
	NoticeStep int        `bson:"ntf_st,omitempty" json:"-"`
	MailedAt   *time.Time `bson:"ml_at,omitempty" json:"mailedAt,omitempty"`
	Done        bool           `bson:"done,omitempty" json:"done"`
	Paid        []ReminderPaid `bson:"paid,omitempty" json:"paid,omitempty"`
	// SrcKind and SrcID: the record this reminder follows, "orders" and the order's ID or "planners" and
	// "<planner ID>:<milestone ID>"; blank for a reminder of its own.
	SrcKind   string    `bson:"src_k,omitempty" json:"sourceKind,omitempty"`
	SrcID     string    `bson:"src_id,omitempty" json:"sourceId,omitempty"`
	CreatedAt time.Time `bson:"c_at" json:"-"`
	CreatedBy string    `bson:"c_by,omitempty" json:"-"`
	UpdatedAt time.Time `bson:"u_at" json:"-"`
}

// ReminderPaid is one time a reminder was marked paid: the due date it settled, when it was paid, how much and by whom.
type ReminderPaid struct {
	DueDate     string `bson:"due" json:"dueDate"`
	Date        string `bson:"date" json:"date"`
	AmountPaise int64  `bson:"amt,omitempty" json:"amountPaise"`
	Note        string `bson:"note,omitempty" json:"note,omitempty"`
	By          string `bson:"by,omitempty" json:"by,omitempty"`
	// ExpenseID: the expense the payment added to Expenses; blank when it went in none.
	ExpenseID string `bson:"exp_id,omitempty" json:"expenseId,omitempty"`
}

// reminderTypeNames name a reminder's type, as the expense of its payment is filed.
var reminderTypeNames = map[string]string{"salary": "Salary", "bill": "Vendor Bill", "purchase": "Purchase Payment", "rent": "Rent", "loan": "Loan / EMI", "tax": "Tax / GST", "utility": "Electricity & Utilities", "other": "Other", "order": "Order", "milestone": "Milestone", "work": "Work"}

type reminderInput struct {
	Title       string   `json:"title"`
	Type        string   `json:"type"`
	Flow        string   `json:"flow"`
	AmountPaise int64    `json:"amountPaise"`
	DueDate     string   `json:"dueDate"`
	Repeat      string   `json:"repeat"`
	Every       int      `json:"every"`
	Unit        string   `json:"unit"`
	Until       string   `json:"until"`
	Times       int      `json:"times"`
	PartyKind   string   `json:"partyKind"`
	PartyID     string   `json:"partyId"`
	Notes       string   `json:"notes"`
	RemindDays  int      `json:"remindDays"`
	Mail        bool     `json:"mail"`
	MailTo      []string `json:"mailTo"`
	Done        *bool    `json:"done"`
}

func validDay(s string) bool {
	_, err := time.Parse(time.DateOnly, s)
	return err == nil
}

// repeatStep is how far one repeat moves the due date: so many days, or so many months (a year is 12).
func repeatStep(repeat string, every int, unit string) (days, months int) {
	switch repeat {
	case "daily":
		return 1, 0
	case "weekly":
		return 7, 0
	case "biweekly":
		return 14, 0
	case "monthly":
		return 0, 1
	case "bimonthly":
		return 0, 2
	case "quarterly":
		return 0, 3
	case "halfyearly":
		return 0, 6
	case "yearly":
		return 0, 12
	case "custom":
		if every < 1 {
			return 0, 0
		}
		return map[string]int{"day": every, "week": 7 * every}[unit], map[string]int{"month": every, "year": 12 * every}[unit]
	}
	return 0, 0
}

// nextDue is the date after r's due date: days on, or months on at the kept day of the month, on the month's
// last day when it is shorter (31 January, 28 February, 31 March). A one-time reminder keeps its date.
func nextDue(r Reminder) string {
	t, err := time.Parse(time.DateOnly, r.DueDate)
	if err != nil {
		return r.DueDate
	}
	days, months := repeatStep(r.Repeat, r.Every, r.Unit)
	if days > 0 {
		return t.AddDate(0, 0, days).Format(time.DateOnly)
	}
	if months == 0 {
		return r.DueDate
	}
	day := r.Day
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
	if in.Flow != "receive" {
		in.Flow = ""
	}
	in.Until = strings.TrimSpace(in.Until)
	if in.Repeat != "custom" {
		in.Every, in.Unit = 0, ""
	}
	if in.Repeat == "once" {
		in.Until, in.Times = "", 0
	}
	addresses := []string{}
	for _, e := range cleanList(in.MailTo) {
		if !validEmail(e) {
			return businessError(e + " is not an email address")
		}
		if !slices.Contains(addresses, e) {
			addresses = append(addresses, e)
		}
	}
	in.MailTo = addresses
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
		return businessError("Choose how often it repeats")
	case in.Repeat == "custom" && (in.Every < 1 || in.Every > 365 || !slices.Contains(reminderUnits, in.Unit)):
		return businessError("Repeat every 1–365 days, weeks, months or years")
	case in.Until != "" && (!validDay(in.Until) || in.Until < in.DueDate):
		return businessError("The end date is on or after the date it is due")
	case in.Times < 0 || in.Times > 1000:
		return businessError("End after 1–1,000 times, or never")
	case len(in.Notes) > 500:
		return businessError("Notes are up to 500 characters")
	case in.RemindDays < 0 || in.RemindDays > 60:
		return businessError("Remind 0–60 days before")
	case len(in.MailTo) > maxReminderMail:
		return businessError("A reminder emails up to 5 addresses")
	case in.PartyKind != "" && in.PartyKind != "customers" && in.PartyKind != "employees":
		return businessError("A reminder is for an employee, a customer or supplier, or no one")
	}
	if in.PartyKind == "" || in.PartyID == "" {
		in.PartyKind, in.PartyID = "", ""
		return nil
	}
	party, err := a.getRecord(ctx, tid, in.PartyKind, in.PartyID)
	if errors.Is(err, docdb.ErrNoDocuments) || (err == nil && party.IsDelete) {
		return businessError("The person this reminder is for was removed; choose another")
	}
	return err
}

// listReminders: GET /reminders?limit=, the company's reminders, the soonest due first (15 unless asked, up to maxReminders).
func (a *App) listReminders(c *gin.Context) {
	if !requireRead(c, "expenses") {
		return
	}
	limit, good := listLimit(c, maxReminders)
	if !good {
		return
	}
	cur, err := a.db.Collection("reminders").Find(c.Request.Context(), bson.M{"tid": tenant(c)}, options.Find().SetSort(bson.D{{Key: "due", Value: 1}, {Key: "_id", Value: 1}}).SetLimit(limit))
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
	if errors.Is(err, docdb.ErrNoDocuments) {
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
			saved = Reminder{ID: uuid.NewString(), TenantID: tenant(c), Title: in.Title, Type: in.Type, Flow: in.Flow, AmountPaise: in.AmountPaise, DueDate: in.DueDate, Day: day.Day(), Repeat: in.Repeat, Every: in.Every, Unit: in.Unit, Until: in.Until, Times: in.Times, PartyKind: in.PartyKind, PartyID: in.PartyID, Notes: in.Notes, RemindDays: in.RemindDays, Mail: in.Mail, MailTo: in.MailTo, CreatedAt: now, CreatedBy: actor(c).ID, UpdatedAt: now}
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
		if before.SrcKind != "" {
			// Its order or planner keeps the name, type, date, repeat and person: only when to remind and the emails change here.
			saved.Notes, saved.RemindDays, saved.Mail, saved.MailTo, saved.UpdatedAt = in.Notes, in.RemindDays, in.Mail, in.MailTo, now
			saved.Flow = in.Flow
		} else {
			saved.Title, saved.Type, saved.AmountPaise, saved.Repeat, saved.Every, saved.Unit, saved.Until, saved.Times = in.Title, in.Type, in.AmountPaise, in.Repeat, in.Every, in.Unit, in.Until, in.Times
			saved.PartyKind, saved.PartyID, saved.Notes, saved.RemindDays, saved.Mail, saved.MailTo, saved.UpdatedAt = in.PartyKind, in.PartyID, in.Notes, in.RemindDays, in.Mail, in.MailTo, now
			saved.Flow = in.Flow
			if in.DueDate != before.DueDate {
				saved.DueDate, saved.Day = in.DueDate, day.Day()
			}
			if in.Done != nil {
				saved.Done = *in.Done
			}
		}
		if _, e = a.db.Collection("reminders").ReplaceOne(ctx, bson.M{"_id": id, "tid": tenant(c)}, saved); e != nil {
			return e
		}
		// A milestone keeps the days before it reminds itself: changed here, they are written back to it.
		if saved.SrcKind == "planners" && saved.RemindDays != before.RemindDays {
			if e = a.milestoneDays(ctx, tenant(c), saved.SrcID, saved.RemindDays); e != nil {
				return e
			}
		}
		return a.auditChange(ctx, c, "updated reminder", "reminders", saved.ID, saved.Title, before, saved)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	if saved.SrcKind == "planners" {
		a.changed(tenant(c), "planner", "")
	}
	a.notifyReminderIfDue(c.Request.Context(), saved)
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
		// The order or milestone it followed stops reminding, so it does not come back on the next save.
		if e = a.unlinkReminder(ctx, tenant(c), gone); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "deleted reminder", "reminders", gone.ID, gone.Title, gone, nil)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	switch gone.SrcKind {
	case "orders":
		a.changed(tenant(c), "records", "")
	case "planners":
		a.changed(tenant(c), "planner", "")
	}
	ok(c, 200, "Reminder "+gone.Title+" deleted", nil)
}

// payReminder: POST /reminders/:id/paid {date, amountPaise, note, expense, method, metal} marks the due date paid
// and, unless expense is false, adds the payment to Expenses (in the book of the metal the app is in, by method). A
// repeating reminder moves to its next date; a one-time one closes. {undo: true} takes the last payment back, to the
// date it settled, with its expense.
func (a *App) payReminder(c *gin.Context) {
	if !requireWrite(c, "expenses") {
		return
	}
	var in struct {
		Undo        bool   `json:"undo"` // takes the last payment back
		Date        string `json:"date"`
		AmountPaise int64  `json:"amountPaise"`
		Note        string `json:"note"`
		Expense     *bool  `json:"expense"` // add it to Expenses; left out: yes
		Method      string `json:"method"`
		Metal       string `json:"metal"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid payment", err)
		return
	}
	if in.Method = strings.TrimSpace(in.Method); len(in.Method) > 40 {
		fail(c, 400, "Choose how it was paid")
		return
	}
	undo := in.Undo
	if !undo {
		if in.Note = strings.TrimSpace(in.Note); !validDay(in.Date) || in.AmountPaise < 0 || in.AmountPaise > maxMoney || len(in.Note) > 200 {
			fail(c, 400, "Enter the date it was paid, an amount of zero or more and a note of up to 200 characters")
			return
		}
	}
	var saved Reminder
	var expense *Record // the expense the payment added, or the one taking it back took off
	message := ""
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		expense = nil // a retried transaction starts again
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
			saved.DueDate, saved.Done, saved.Count, action = last.DueDate, false, max(0, max(saved.Count, len(before.Paid))-1), "took back reminder payment"
			message = "Payment taken back; " + saved.Title + " is due on " + saved.DueDate + " again"
			if last.ExpenseID != "" {
				gone, e := a.dropReminderExpense(ctx, c, last.ExpenseID)
				if e != nil {
					return e
				}
				if gone != nil {
					expense = gone
					message += ", and expense " + gone.Code + " is taken off"
				}
			}
		} else {
			if before.Done {
				return businessError("This reminder is closed; open it again to mark it paid")
			}
			paid := ReminderPaid{DueDate: before.DueDate, Date: in.Date, AmountPaise: in.AmountPaise, Note: in.Note, By: actor(c).Name}
			if (in.Expense == nil || *in.Expense) && in.AmountPaise > 0 && before.SrcKind == "" {
				if expense, e = a.reminderExpense(ctx, c, before, paid, in.Method, in.Metal); e != nil {
					return e
				}
				paid.ExpenseID = expense.ID
			}
			saved.Paid = append(saved.Paid, paid)
			if len(saved.Paid) > maxReminderPaid {
				saved.Paid = saved.Paid[len(saved.Paid)-maxReminderPaid:]
			}
			// Reminders from before the count began count their kept payments.
			saved.Count = max(before.Count, len(before.Paid)) + 1
			next := nextDue(before)
			switch {
			case before.SrcKind != "":
				saved.Done = true
				message = saved.Title + " done and closed"
			case before.Repeat == "once":
				saved.Done = true
				message = saved.Title + " paid and closed"
			case before.Times > 0 && saved.Count >= before.Times:
				saved.Done = true
				message = fmt.Sprintf("%s paid; that was %d of %d, so it closed", saved.Title, saved.Count, before.Times)
			case before.Until != "" && next > before.Until:
				saved.Done = true
				message = saved.Title + " paid; it ended on " + before.Until + ", so it closed"
			default:
				saved.DueDate = next
				message = saved.Title + " paid; next due on " + saved.DueDate
			}
		}
		if _, e = a.db.Collection("reminders").ReplaceOne(ctx, bson.M{"_id": saved.ID, "tid": tenant(c)}, saved); e != nil {
			return e
		}
		// A milestone's reminder done ticks the milestone; taken back, it is open again.
		if saved.SrcKind == "planners" {
			if e = a.tickMilestone(ctx, tenant(c), saved.SrcID, saved.Done, in.Date); e != nil {
				return e
			}
		}
		return a.auditChange(ctx, c, action, "reminders", saved.ID, saved.Title, before, saved)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	if saved.SrcKind == "planners" {
		a.changed(tenant(c), "planner", "")
	}
	if expense != nil {
		a.indexRecords(*expense)
		a.changed(tenant(c), "records", "")
		if !undo {
			message += " · added to Expenses as " + expense.Code
		}
	}
	ok(c, 200, message, saved)
}

// reminderExpense files a payment marked on a reminder under Expenses: named as the reminder, of its type, paid on
// the day and by the method given, in the book of the metal the app is in (the company's first metal when that is
// not one of its own).
func (a *App) reminderExpense(ctx context.Context, c *gin.Context, r Reminder, paid ReminderPaid, method, metal string) (*Record, error) {
	s, err := a.settingsFor(ctx, tenant(c))
	if err != nil {
		return nil, err
	}
	m := Metal(metal)
	if !knownMetal(s, m) {
		m = Metal(metalsOf(s)[0].Name)
	}
	name := titleWords(r.Title)
	if len(name) < 2 {
		name = reminderTypeNames[r.Type]
	}
	notes := []string{}
	if paid.Note != "" {
		notes = append(notes, paid.Note)
	}
	if party := a.reminderParty(ctx, r); party != "" {
		notes = append(notes, "For "+party)
	}
	notes = append(notes, "From Annex Reminder, due "+paid.DueDate)
	direction, done := "", "paid on reminder "
	if r.Flow == "receive" {
		direction, done = "income", "received on reminder "
	}
	id, now := uuid.NewString(), time.Now().UTC().Truncate(time.Millisecond)
	e := Record{ID: id, TenantID: tenant(c), Kind: "expenses", Code: kinds["expenses"] + "-" + strings.ToUpper(id[:8]), Name: name, Category: cmp.Or(reminderTypeNames[r.Type], "Other"),
		AmountPaise: paid.AmountPaise, Method: cmp.Or(method, "Cash"), Date: paid.Date, Notes: strings.Join(notes, " · "), Metal: m, Status: "recorded", ReminderID: r.ID, Direction: direction, CreatedAt: now, UpdatedAt: now}
	if err = validateRecord(e); err != nil {
		return nil, err
	}
	if err = a.saveRecord(ctx, e); err != nil {
		return nil, err
	}
	return &e, a.auditChange(ctx, c, "created expenses", "expenses", e.ID, e.Code+" · "+done+r.Title, nil, e)
}

// dropReminderExpense takes off the expense a reminder payment added, when the payment is taken back. One already
// deleted by hand stays as it is (nil).
func (a *App) dropReminderExpense(ctx context.Context, c *gin.Context, id string) (*Record, error) {
	e, err := a.getRecord(ctx, tenant(c), "expenses", id)
	if err != nil {
		return nil, nil // deleted already: nothing to take off
	}
	before, now := e, time.Now().UTC()
	e.IsDelete, e.DeletedAt, e.DeletedBy, e.UpdatedAt = true, &now, actor(c).ID, now
	if _, err = a.col("expenses").UpdateOne(ctx, bson.M{"_id": e.ID, "tid": tenant(c)}, bson.M{"$set": bson.M{"is_delete": true, "d_at": now, "d_by": actor(c).ID, "u_at": now}}); err != nil {
		return nil, err
	}
	return &e, a.auditChange(ctx, c, "deleted expenses", "expenses", e.ID, e.Code+" · its reminder payment was taken back", before, e)
}

// reminderStep is which email a reminder is at on a day: 3 overdue, 2 due that day, 1 within its remind days,
// 0 none yet.
func reminderStep(r Reminder, today string) int {
	due, e1 := time.Parse(time.DateOnly, r.DueDate)
	now, e2 := time.Parse(time.DateOnly, today)
	if e1 != nil || e2 != nil || r.Done {
		return 0
	}
	switch d := int(due.Sub(now).Hours() / 24); {
	case d < 0:
		return 3
	case d == 0:
		return 2
	case d <= r.RemindDays:
		return 1
	}
	return 0
}

// reminderWhen says when a reminder falls due, from a day: "due in 3 days", "due today", "5 days overdue".
func reminderWhen(r Reminder, today string) string {
	due, _ := time.Parse(time.DateOnly, r.DueDate)
	now, _ := time.Parse(time.DateOnly, today)
	switch d := int(due.Sub(now).Hours() / 24); {
	case r.Done:
		return "closed"
	case d < -1:
		return fmt.Sprintf("%d days overdue", -d)
	case d == -1:
		return "1 day overdue"
	case d == 0:
		return "due today"
	case d == 1:
		return "due tomorrow"
	default:
		return fmt.Sprintf("due in %d days", d)
	}
}

// reminderLine is one reminder in an email: what, how much, when and for whom.
func reminderLine(r Reminder, party, today string) string {
	due, _ := time.Parse(time.DateOnly, r.DueDate)
	line := "- " + r.Title
	if r.AmountPaise > 0 {
		line += ": " + rupees(r.AmountPaise)
	}
	line += ", " + reminderWhen(r, today) + " (" + due.Format("Mon 2 Jan 2006") + ")"
	if party != "" {
		line += ", for " + party
	}
	if r.Notes != "" {
		line += "\r\n  " + strings.Join(strings.Fields(r.Notes), " ")
	}
	return line
}

// reminderMailTo is whom a reminder emails: its own addresses, else the company's notification addresses
// (Settings, Notifications), else the business email.
func reminderMailTo(company Company, r Reminder) []string {
	if len(r.MailTo) > 0 {
		return r.MailTo
	}
	if to := settingsOf(company).MailTo; len(to) > 0 {
		return to
	}
	if company.Email != "" {
		return []string{company.Email}
	}
	return nil
}

// reminderParty names the person a reminder is for, or nothing.
func (a *App) reminderParty(ctx context.Context, r Reminder) string {
	if r.PartyID == "" {
		return ""
	}
	if p, err := a.getRecord(ctx, r.TenantID, r.PartyKind, r.PartyID); err == nil && !p.IsDelete {
		return p.Name
	}
	return ""
}

const reminderMailFooter = "\r\n\r\nMark it paid in AnnexOne: More apps, Annex Reminder. Change who gets these emails, or turn them off, in the reminder's Email setting.\r\n"

// emailReminder: POST /reminders/:id/email emails the reminder now, to the same addresses as its own emails,
// whether or not it emails by itself. Once a minute per reminder at most.
func (a *App) emailReminder(c *gin.Context) {
	if !requireWrite(c, "expenses") {
		return
	}
	ctx := c.Request.Context()
	r, err := a.reminderOf(ctx, tenant(c), c.Param("id"))
	if err != nil {
		operationError(c, err)
		return
	}
	var company Company
	if err = a.readCompany(ctx, tenant(c), &company); err != nil {
		dbError(c, err)
		return
	}
	to := reminderMailTo(company, r)
	if len(to) == 0 {
		fail(c, 400, "Add an email address to the reminder, or one under Settings, Notifications")
		return
	}
	if fresh, e := a.redis.SetNX(ctx, "annexprime:"+a.cfg.Database+":reminder-mail:"+r.ID, 1, time.Minute).Result(); e != nil {
		dbError(c, e)
		return
	} else if !fresh {
		fail(c, 429, "This reminder was just emailed; try again in a minute")
		return
	}
	today := time.Now().In(ist).Format(time.DateOnly)
	subject := "Reminder: " + r.Title + ", " + reminderWhen(r, today)
	body := "A payment to remember at " + strings.Join(strings.Fields(company.Name), " ") + ":\r\n\r\n" + reminderLine(r, a.reminderParty(ctx, r), today) + reminderMailFooter
	sent := []string{}
	for _, addr := range to {
		if e := a.mail(addr, subject, body); e != nil {
			log.Printf("reminder email to %s failed: %v", addr, e)
			continue
		}
		sent = append(sent, addr)
	}
	if len(sent) == 0 {
		fail(c, 502, "The email could not be sent; try again in a while")
		return
	}
	now := time.Now().UTC().Truncate(time.Millisecond)
	if _, e := a.db.Collection("reminders").UpdateOne(ctx, bson.M{"_id": r.ID, "tid": tenant(c)}, bson.M{"$set": bson.M{"ml_at": now}}); e != nil {
		log.Printf("reminder email: %v", e)
	}
	ok(c, 200, "Emailed "+r.Title+" to "+strings.Join(sent, ", "), nil)
}

// autoMailReminders sends in-app reminder notifications (24x7) and reminder emails (from 8 AM IST).
func (a *App) autoMailReminders() {
	time.Sleep(15 * time.Second)
	for {
		safely("reminder notices", a.notifyReminders)
		safely("reminder emails", a.mailReminders)
		time.Sleep(30 * time.Minute)
	}
}

// notifyReminderIfDue creates an in-app topbar notification once per reminder due step (approaching, due today, overdue).
func (a *App) notifyReminderIfDue(ctx context.Context, r Reminder) {
	if r.Done || r.DueDate == "" {
		return
	}
	today := time.Now().In(ist).Format(time.DateOnly)
	step := reminderStep(r, today)
	if step <= 0 || (r.NoticeFor == r.DueDate && r.NoticeStep >= step) {
		return
	}
	res, e := a.db.Collection("reminders").UpdateOne(ctx,
		bson.M{"_id": r.ID, "tid": r.TenantID, "due": r.DueDate, "done": bson.M{"$ne": true}, "$or": bson.A{bson.M{"ntf_for": bson.M{"$ne": r.DueDate}}, bson.M{"ntf_st": bson.M{"$lt": step}}}},
		bson.M{"$set": bson.M{"ntf_for": r.DueDate, "ntf_st": step}},
	)
	if e != nil || res.ModifiedCount == 0 {
		return
	}
	text := r.Title + " · " + reminderWhen(r, today)
	if r.AmountPaise > 0 {
		text += " (" + rupees(r.AmountPaise) + ")"
	}
	party := a.reminderParty(ctx, r)
	from := cmp.Or(party, reminderTypeNames[r.Type])
	a.notice(ctx, r.TenantID, Notice{Kind: noticeReminder, Text: text, Link: "/reminders", From: from, Ref: r.Title}, false)
}

// notifyReminders scans active reminders whose remind window is reached and emits topbar notifications once per step.
func (a *App) notifyReminders() {
	now := time.Now().In(ist)
	ctx, cancel := context.WithTimeout(context.Background(), 3*time.Minute)
	defer cancel()
	cur, err := a.db.Collection("reminders").Find(ctx, bson.M{"done": bson.M{"$ne": true}, "due": bson.M{"$lte": now.AddDate(0, 0, 60).Format(time.DateOnly)}}, options.Find().SetLimit(20000))
	if err != nil {
		log.Printf("reminder notices: %v", err)
		return
	}
	var list []Reminder
	if err = cur.All(ctx, &list); err != nil {
		log.Printf("reminder notices: %v", err)
		return
	}
	today := now.Format(time.DateOnly)
	for _, r := range list {
		if step := reminderStep(r, today); step > 0 && (r.NoticeFor != r.DueDate || r.NoticeStep < step) {
			var company Company
			if a.readCompany(ctx, r.TenantID, &company) != nil || company.DeleteAt != nil {
				continue
			}
			a.notifyReminderIfDue(ctx, r)
		}
	}
}

// mailReminders sends each emailing reminder up to three emails for each due date: when it starts reminding
// (its remind days before), on its due day, and once the day after when it is still not marked paid. A
// reminder past more than one of these gets only the latest. Each address gets one email a run listing all of
// its reminders. Emails go from 8 in the morning, India time; a company being deleted gets none.
func (a *App) mailReminders() {
	now := time.Now().In(ist)
	if now.Hour() < reminderMailHour {
		return
	}
	today := now.Format(time.DateOnly)
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Minute)
	defer cancel()
	// Remind days are at most 60, so a reminder due later is not reminding yet.
	cur, err := a.db.Collection("reminders").Find(ctx, bson.M{"mail": true, "done": bson.M{"$ne": true}, "due": bson.M{"$lte": now.AddDate(0, 0, 60).Format(time.DateOnly)}}, options.Find().SetLimit(20000))
	if err != nil {
		log.Printf("reminder emails: %v", err)
		return
	}
	var list []Reminder
	if err = cur.All(ctx, &list); err != nil {
		log.Printf("reminder emails: %v", err)
		return
	}
	type due struct {
		r    Reminder
		step int
	}
	byCompany := map[string][]due{}
	for _, r := range list {
		if step := reminderStep(r, today); step > 0 && (r.MailFor != r.DueDate || r.MailStep < step) {
			byCompany[r.TenantID] = append(byCompany[r.TenantID], due{r, step})
		}
	}
	stamp := now.UTC().Truncate(time.Millisecond)
	for tid, rows := range byCompany {
		var company Company
		if a.readCompany(ctx, tid, &company) != nil || company.DeleteAt != nil {
			continue
		}
		lines := map[string][]string{}
		owners := map[string][]due{}
		for _, x := range rows {
			// Claimed first, so two runs at once send nothing twice.
			res, e := a.db.Collection("reminders").UpdateOne(ctx, bson.M{"_id": x.r.ID, "tid": tid, "due": x.r.DueDate, "done": bson.M{"$ne": true}, "$or": bson.A{bson.M{"ml_for": bson.M{"$ne": x.r.DueDate}}, bson.M{"ml_st": bson.M{"$lt": x.step}}}},
				bson.M{"$set": bson.M{"ml_for": x.r.DueDate, "ml_st": x.step, "ml_at": stamp}})
			if e != nil || res.ModifiedCount == 0 {
				continue
			}
			line := reminderLine(x.r, a.reminderParty(ctx, x.r), today)
			for _, addr := range reminderMailTo(company, x.r) {
				lines[addr] = append(lines[addr], line)
				owners[addr] = append(owners[addr], x)
			}
		}
		name := strings.Join(strings.Fields(company.Name), " ")
		for addr, body := range lines {
			subject := fmt.Sprintf("Reminder: %d payments to remember at %s", len(body), name)
			if len(body) == 1 {
				x := owners[addr][0]
				subject = "Reminder: " + x.r.Title + ", " + reminderWhen(x.r, today)
			}
			if e := a.mail(addr, subject, "Payments to remember at "+name+":\r\n\r\n"+strings.Join(body, "\r\n")+reminderMailFooter); e != nil {
				log.Printf("reminder email to %s failed: %v", addr, e)
				// Not sent: the next run tries again (other addresses may get it twice).
				for _, x := range owners[addr] {
					_, _ = a.db.Collection("reminders").UpdateOne(ctx, bson.M{"_id": x.r.ID, "ml_for": x.r.DueDate, "ml_st": x.step}, bson.M{"$set": bson.M{"ml_for": x.r.MailFor, "ml_st": x.r.MailStep}})
				}
			}
		}
		if len(lines) > 0 {
			a.changed(tid, "reminders", "")
		}
	}
}
