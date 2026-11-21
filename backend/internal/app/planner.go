package app

import (
	"context"
	"errors"
	"fmt"
	"slices"
	"strings"
	"time"
	"unicode/utf8"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// Planner (More apps → Planner): a company's planners, each a name and its milestones. A milestone has a name, an
// optional due date and notes, and is ticked when done. A milestone with a due date that asks to be reminded keeps a
// reminder in Annex Reminder (type milestone; remindlinks.go): the planner writes its name, date and how many days
// before it reminds, ticking the milestone closes it, and marking that reminder done ticks the milestone. The planner
// follows the plan of the account like Annex Reminder (feature reminders); everyone reads it, and the owner, admins
// and managers change it.

const (
	maxPlanners   = 500
	maxMilestones = 100
)

// Planner is one planner: its name, notes and milestones in the order they were put.
type Planner struct {
	ID         string      `bson:"_id" json:"id"`
	TenantID   string      `bson:"tid" json:"-"`
	Name       string      `bson:"name" json:"name"`
	Notes      string      `bson:"notes,omitempty" json:"notes,omitempty"`
	Milestones []Milestone `bson:"ms" json:"milestones"`
	CreatedAt  time.Time   `bson:"c_at" json:"createdAt"`
	CreatedBy  string      `bson:"c_by,omitempty" json:"-"`
	UpdatedAt  time.Time   `bson:"u_at" json:"updatedAt"`
}

// Milestone is one step of a plan. Remind: it keeps a reminder on its due date, RemindDays before.
type Milestone struct {
	ID         string `bson:"id" json:"id"`
	Title      string `bson:"title" json:"title"`
	DueDate    string `bson:"due,omitempty" json:"dueDate,omitempty"`
	Remind     bool   `bson:"remind" json:"remind"`
	RemindDays int    `bson:"before,omitempty" json:"remindDays"`
	Done       bool   `bson:"done,omitempty" json:"done"`
	DoneOn     string `bson:"done_on,omitempty" json:"doneOn,omitempty"`
	Notes      string `bson:"notes,omitempty" json:"notes,omitempty"`
}

type plannerInput struct {
	Name       string      `json:"name"`
	Notes      string      `json:"notes"`
	Milestones []Milestone `json:"milestones"`
}

// milestoneKey is the SrcID of a milestone's reminder.
func milestoneKey(plan, milestone string) string { return plan + ":" + milestone }

// milestoneLink is the reminder a milestone keeps, named with its plan.
func milestoneLink(p Planner, m Milestone) reminderLink {
	return reminderLink{Kind: "planners", ID: milestoneKey(p.ID, m.ID), Want: m.Remind && m.DueDate != "", Open: !m.Done, Title: m.Title + " · " + p.Name, Type: "milestone", Due: m.DueDate, Notes: m.Notes, RemindDays: m.RemindDays, SetDays: true}
}

// cleanPlanner checks a planner and its milestones. before is the planner as it was (nil for a new one): a milestone keeps
// its ID when it names one of before's, and its done day when it stays done.
func cleanPlanner(in *plannerInput, before *Planner) error {
	in.Name = strings.Join(strings.Fields(in.Name), " ")
	in.Notes = strings.TrimSpace(in.Notes)
	switch n := utf8.RuneCountInString(in.Name); {
	case n < 2 || n > 100:
		return businessError("Name the planner in 2–100 characters, such as Diwali Collection or New Showroom")
	case utf8.RuneCountInString(in.Notes) > 1000:
		return businessError("A planner's notes are up to 1,000 characters")
	case len(in.Milestones) > maxMilestones:
		return businessError(fmt.Sprintf("A planner holds up to %d milestones", maxMilestones))
	}
	old := map[string]Milestone{}
	if before != nil {
		for _, m := range before.Milestones {
			old[m.ID] = m
		}
	}
	today := time.Now().In(ist).Format(time.DateOnly)
	seen := map[string]bool{}
	for i := range in.Milestones {
		m := &in.Milestones[i]
		m.Title = strings.Join(strings.Fields(m.Title), " ")
		m.Notes = strings.TrimSpace(m.Notes)
		m.DueDate = strings.TrimSpace(m.DueDate)
		switch n := utf8.RuneCountInString(m.Title); {
		case n < 1 || n > 120:
			return businessError(fmt.Sprintf("Name milestone %d in up to 120 characters", i+1))
		case m.DueDate != "" && !validDay(m.DueDate):
			return businessError("The due date of " + m.Title + " is not a date")
		case m.Remind && m.DueDate == "":
			return businessError("Give " + m.Title + " a due date to be reminded of it")
		case m.RemindDays < 0 || m.RemindDays > 60:
			return businessError("Remind 0–60 days before " + m.Title)
		case utf8.RuneCountInString(m.Notes) > 500:
			return businessError("The notes of " + m.Title + " are up to 500 characters")
		}
		was, known := old[m.ID]
		if !known || seen[m.ID] {
			m.ID = uuid.NewString()
		}
		seen[m.ID] = true
		switch {
		case !m.Done:
			m.DoneOn = ""
		case known && was.Done && was.DoneOn != "":
			m.DoneOn = was.DoneOn
		case !validDay(m.DoneOn):
			m.DoneOn = today
		}
	}
	return nil
}

// syncPlannerReminders keeps the reminders of a planner's milestones in step: each one's written, and those of milestones
// gone removed. changed: a reminder was written or removed.
func (a *App) syncPlannerReminders(ctx context.Context, p Planner, gone []Milestone) (changed bool, err error) {
	for _, m := range p.Milestones {
		did, e := a.syncReminder(ctx, p.TenantID, milestoneLink(p, m))
		if e != nil {
			return changed, e
		}
		changed = changed || did
	}
	for _, m := range gone {
		did, e := a.syncReminder(ctx, p.TenantID, reminderLink{Kind: "planners", ID: milestoneKey(p.ID, m.ID)})
		if e != nil {
			return changed, e
		}
		changed = changed || did
	}
	return changed, nil
}

// plannerOf reads one of the company's planners.
func (a *App) plannerOf(ctx context.Context, tid, id string) (Planner, error) {
	var p Planner
	err := a.db.Collection("planners").FindOne(ctx, bson.M{"_id": id, "tid": tid}).Decode(&p)
	if errors.Is(err, mongo.ErrNoDocuments) {
		return p, businessError("This planner was deleted")
	}
	return p, err
}

// listPlanners: GET /planner, the company's planners, the latest changed first.
func (a *App) listPlanners(c *gin.Context) {
	if !requireRead(c, "planner") {
		return
	}
	cur, err := a.db.Collection("planners").Find(c.Request.Context(), bson.M{"tid": tenant(c)}, options.Find().SetSort(bson.D{{Key: "u_at", Value: -1}}).SetLimit(maxPlanners))
	if err != nil {
		dbError(c, err)
		return
	}
	list := []Planner{}
	if err = cur.All(c.Request.Context(), &list); err != nil {
		dbError(c, err)
		return
	}
	for i := range list {
		if list[i].Milestones == nil {
			list[i].Milestones = []Milestone{}
		}
	}
	ok(c, 200, "Plans", list)
}

// savePlanner: POST /planner adds a planner; PATCH /planner/:id changes it, milestones and all. Their reminders follow.
func (a *App) savePlanner(c *gin.Context) {
	if !requireWrite(c, "planner") {
		return
	}
	var in plannerInput
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid planner", err)
		return
	}
	id, tid := c.Param("id"), tenant(c)
	var saved Planner
	reminded := false
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		now := time.Now().UTC().Truncate(time.Millisecond)
		if id == "" {
			if e := cleanPlanner(&in, nil); e != nil {
				return e
			}
			if n, e := a.db.Collection("planners").CountDocuments(ctx, bson.M{"tid": tid}); e != nil {
				return e
			} else if n >= maxPlanners {
				return businessError(fmt.Sprintf("A company keeps up to %d planners; delete old ones first", maxPlanners))
			}
			saved = Planner{ID: uuid.NewString(), TenantID: tid, Name: in.Name, Notes: in.Notes, Milestones: in.Milestones, CreatedAt: now, CreatedBy: actor(c).ID, UpdatedAt: now}
			if saved.Milestones == nil {
				saved.Milestones = []Milestone{}
			}
			if _, e := a.db.Collection("planners").InsertOne(ctx, saved); e != nil {
				return e
			}
			did, e := a.syncPlannerReminders(ctx, saved, nil)
			if e != nil {
				return e
			}
			reminded = did
			return a.auditChange(ctx, c, "created planner", "planners", saved.ID, saved.Name, nil, saved)
		}
		before, e := a.plannerOf(ctx, tid, id)
		if e != nil {
			return e
		}
		if e = cleanPlanner(&in, &before); e != nil {
			return e
		}
		saved = before
		saved.Name, saved.Notes, saved.Milestones, saved.UpdatedAt = in.Name, in.Notes, in.Milestones, now
		if saved.Milestones == nil {
			saved.Milestones = []Milestone{}
		}
		gone := slices.DeleteFunc(slices.Clone(before.Milestones), func(m Milestone) bool {
			return slices.ContainsFunc(saved.Milestones, func(x Milestone) bool { return x.ID == m.ID })
		})
		if _, e = a.db.Collection("planners").ReplaceOne(ctx, bson.M{"_id": id, "tid": tid}, saved); e != nil {
			return e
		}
		did, e := a.syncPlannerReminders(ctx, saved, gone)
		if e != nil {
			return e
		}
		reminded = did
		return a.auditChange(ctx, c, "updated planner", "planners", saved.ID, saved.Name, before, saved)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	if reminded {
		a.changed(tid, "reminders", "")
	}
	ok(c, map[bool]int{true: 201, false: 200}[id == ""], "Planner "+saved.Name+" saved", saved)
}

// deletePlanner: DELETE /planner/:id, the planner and its milestones' reminders.
func (a *App) deletePlanner(c *gin.Context) {
	if !requireWrite(c, "planner") {
		return
	}
	tid := tenant(c)
	var gone Planner
	reminded := false
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		var e error
		if gone, e = a.plannerOf(ctx, tid, c.Param("id")); e != nil {
			return e
		}
		if _, e = a.db.Collection("planners").DeleteOne(ctx, bson.M{"_id": gone.ID, "tid": tid}); e != nil {
			return e
		}
		res, e := a.db.Collection("reminders").DeleteMany(ctx, bson.M{"tid": tid, "src_k": "planners", "src_id": bson.M{"$regex": "^" + gone.ID + ":"}})
		if e != nil {
			return e
		}
		reminded = res.DeletedCount > 0
		return a.auditChange(ctx, c, "deleted planner", "planners", gone.ID, gone.Name, gone, nil)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	if reminded {
		a.changed(tid, "reminders", "")
	}
	ok(c, 200, "Planner "+gone.Name+" deleted", nil)
}

// doneMilestone: POST /planner/:id/milestones/:mid {done}, ticks a milestone done or open again; its reminder follows.
func (a *App) doneMilestone(c *gin.Context) {
	if !requireWrite(c, "planner") {
		return
	}
	var in struct {
		Done bool `json:"done"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid milestone", err)
		return
	}
	tid, mid := tenant(c), c.Param("mid")
	var saved Planner
	var m Milestone
	reminded := false
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		before, e := a.plannerOf(ctx, tid, c.Param("id"))
		if e != nil {
			return e
		}
		i := slices.IndexFunc(before.Milestones, func(x Milestone) bool { return x.ID == mid })
		if i < 0 {
			return businessError("This milestone was removed from the planner")
		}
		saved = before
		saved.Milestones = slices.Clone(before.Milestones)
		m = saved.Milestones[i]
		m.Done, m.DoneOn = in.Done, ""
		if in.Done {
			m.DoneOn = time.Now().In(ist).Format(time.DateOnly)
		}
		saved.Milestones[i], saved.UpdatedAt = m, time.Now().UTC().Truncate(time.Millisecond)
		if _, e = a.db.Collection("planners").ReplaceOne(ctx, bson.M{"_id": saved.ID, "tid": tid}, saved); e != nil {
			return e
		}
		if reminded, e = a.syncReminder(ctx, tid, milestoneLink(saved, m)); e != nil {
			return e
		}
		return a.auditChange(ctx, c, map[bool]string{true: "ticked milestone", false: "opened milestone"}[in.Done], "planners", saved.ID, m.Title+" · "+saved.Name, before, saved)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	if reminded {
		a.changed(tid, "reminders", "")
	}
	ok(c, 200, m.Title+map[bool]string{true: " done", false: " open again"}[in.Done], saved)
}

// tickMilestone marks the milestone a reminder follows done (on day) or open, when its reminder is marked done or
// taken back. A milestone or plan gone since changes nothing.
func (a *App) tickMilestone(ctx context.Context, tid, src string, done bool, day string) error {
	plan, milestone, _ := strings.Cut(src, ":")
	set := bson.M{"ms.$.done": done, "u_at": time.Now().UTC().Truncate(time.Millisecond)}
	if done && validDay(day) {
		set["ms.$.done_on"] = day
	}
	update := bson.M{"$set": set}
	if !done {
		update["$unset"] = bson.M{"ms.$.done_on": ""}
	}
	_, err := a.db.Collection("planners").UpdateOne(ctx, bson.M{"_id": plan, "tid": tid, "ms.id": milestone}, update)
	return err
}

// milestoneDays writes the days before its due date a milestone reminds, changed on its reminder.
func (a *App) milestoneDays(ctx context.Context, tid, src string, days int) error {
	plan, milestone, _ := strings.Cut(src, ":")
	_, err := a.db.Collection("planners").UpdateOne(ctx, bson.M{"_id": plan, "tid": tid, "ms.id": milestone}, bson.M{"$set": bson.M{"ms.$.before": days}})
	return err
}
