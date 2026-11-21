package app

import (
	"strings"
	"testing"
	"time"
)

func TestCleanPlannerKeepsMilestoneIDs(t *testing.T) {
	before := &Planner{ID: "p1", Milestones: []Milestone{{ID: "m1", Title: "Designs", Done: true, DoneOn: "2026-11-01"}}}
	in := plannerInput{Name: "  Diwali   Collection ", Milestones: []Milestone{
		{ID: "m1", Title: "Designs", Done: true},
		{ID: "m1", Title: "Copy of designs"}, // a repeated id is a new milestone
		{ID: "made-up", Title: "Samples", DueDate: "2026-12-01", Remind: true, RemindDays: 3},
	}}
	if err := cleanPlanner(&in, before); err != nil {
		t.Fatal(err)
	}
	if in.Name != "Diwali Collection" {
		t.Fatalf("name %q", in.Name)
	}
	if in.Milestones[0].ID != "m1" || in.Milestones[0].DoneOn != "2026-11-01" {
		t.Fatalf("kept milestone %+v", in.Milestones[0])
	}
	if in.Milestones[1].ID == "m1" || in.Milestones[2].ID == "made-up" {
		t.Fatalf("new milestones must get new ids: %q %q", in.Milestones[1].ID, in.Milestones[2].ID)
	}
}

func TestCleanPlannerRefuses(t *testing.T) {
	for name, in := range map[string]plannerInput{
		"short name":        {Name: "A"},
		"remind no date":    {Name: "Plan", Milestones: []Milestone{{Title: "Step", Remind: true}}},
		"bad date":          {Name: "Plan", Milestones: []Milestone{{Title: "Step", DueDate: "2026-13-40"}}},
		"untitled":          {Name: "Plan", Milestones: []Milestone{{Title: "  "}}},
		"remind too early":  {Name: "Plan", Milestones: []Milestone{{Title: "Step", DueDate: "2026-12-01", Remind: true, RemindDays: 61}}},
		"too long a note":   {Name: "Plan", Milestones: []Milestone{{Title: "Step", Notes: strings.Repeat("x", 501)}}},
		"too long a remark": {Name: "Plan", Notes: strings.Repeat("x", 1001)},
	} {
		if err := cleanPlanner(&in, nil); err == nil {
			t.Errorf("%s: accepted", name)
		}
	}
}

func TestOrderLink(t *testing.T) {
	r := Record{ID: "o1", Kind: "orders", Code: "ORD-1", CustomerName: "Shreeji", CustomerID: "c1", Status: "open", DueDate: "2026-12-05", Remind: true, Lines: []Line{{}, {}}}
	l := orderLink(r)
	if !l.Want || !l.Open || l.Due != "2026-12-05" || l.PartyID != "c1" || l.Title != "Order ORD-1 · Shreeji" || l.Notes != "2 lines" {
		t.Fatalf("open order link %+v", l)
	}
	r.Status = "completed"
	if orderLink(r).Open {
		t.Fatal("a completed order is not open")
	}
	r.Status, r.ConvertedID = "ready", "inv1"
	if orderLink(r).Open {
		t.Fatal("an invoiced order is not open")
	}
	r.Remind = false
	if orderLink(r).Want {
		t.Fatal("an order not reminding wants no reminder")
	}
	r.Remind, r.IsDelete = true, true
	if orderLink(r).Want {
		t.Fatal("a deleted order wants no reminder")
	}
}

func TestPinExpiresSixtyDaysAfterSet(t *testing.T) {
	set := time.Now().Add(-10 * 24 * time.Hour)
	p := MPin{At: set, Used: time.Now()}
	if got := p.expiresAt(); !got.Equal(set.Add(pinMaxAge)) {
		t.Fatalf("expires %v, want %v", got, set.Add(pinMaxAge))
	}
	if p.pinAged() {
		t.Fatal("a 10-day-old M-Pin is not aged")
	}
	old := MPin{At: time.Now().Add(-61 * 24 * time.Hour), Used: time.Now()}
	if !old.pinAged() {
		t.Fatal("a 61-day-old M-Pin must expire, even used today")
	}
	idle := MPin{At: time.Now().Add(-5 * 24 * time.Hour)}
	if got := idle.expiresAt(); !got.Equal(idle.At.Add(pinMaxAge)) {
		t.Fatalf("an unused M-Pin still expires at 60 days, got %v", got)
	}
}
