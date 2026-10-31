package app

import (
	"testing"
	"time"
)

func TestSplitIdle(t *testing.T) {
	now := time.Date(2026, 10, 31, 12, 0, 0, 0, time.UTC)
	s := Settings{RackClear: true, RackClearMg: 300000, RackClearAfter: 6, RackClearUnit: "months"}
	since := rackClearSince(s, now)
	old, recent := now.AddDate(0, -7, 0), now.AddDate(0, -1, 0)
	line := func(productID string, touchBps, weightMg int64, usedAt time.Time) RackItem {
		return RackItem{ProductID: productID, ProductName: productID, TouchBps: touchBps, WeightMg: weightMg, UsedAt: usedAt}
	}
	rack := Record{UpdatedAt: recent, RackItems: []RackItem{
		line("a", 5550, 300000, old),    // the user's stock A: at the limit and unused, so it goes
		line("b", 5450, 2300000, old),   // too heavy
		line("c", 5350, 3400000, old),   // too heavy
		line("d", 5550, 100000, recent), // moved lately
		line("e", 5550, 100000, old),    // on a recent bill
		line("f", 5550, 100000, time.Time{}),
		{ProductID: "g", TouchBps: 5550, WeightMg: 100000, AddedAt: old},
	}}
	keep, gone := splitIdle(rack, s, since, map[stockKey]bool{{"e", 5550}: true, {"a", 9999}: true})
	ids := func(rows []RackItem) (out string) {
		for _, x := range rows {
			out += x.ProductID
		}
		return out
	}
	// f has no dates, so it takes the rack's recent one; g has only its added date.
	if ids(gone) != "ag" || ids(keep) != "bcdef" {
		t.Fatalf("gone %q, kept %q", ids(gone), ids(keep))
	}
}

func TestRackClearTime(t *testing.T) {
	now := time.Date(2026, 10, 31, 0, 0, 0, 0, time.UTC)
	if got := rackClearSince(Settings{RackClearAfter: 2, RackClearUnit: "months"}, now).Format(time.DateOnly); got != "2026-08-31" {
		t.Fatal(got)
	}
	if got := rackClearSince(Settings{RackClearAfter: 45, RackClearUnit: "days"}, now).Format(time.DateOnly); got != "2026-09-16" {
		t.Fatal(got)
	}
	if got := rackClearLabel(Settings{RackClearAfter: 1, RackClearUnit: "months"}); got != "1 month" {
		t.Fatal(got)
	}
	if got := rackClearLabel(Settings{RackClearAfter: 12, RackClearUnit: "months"}); got != "12 months" {
		t.Fatal(got)
	}
	for _, c := range []struct {
		after int
		unit  string
		want  bool
	}{{1, "months", true}, {6, "months", true}, {3, "months", false}, {0, "days", false}, {90, "days", true}, {3651, "days", false}, {6, "", false}} {
		if validRackClear(c.after, c.unit) != c.want {
			t.Fatal(c)
		}
	}
}

func TestMergeRackKeepsUsedDateUnlessWeightChanged(t *testing.T) {
	old := time.Date(2026, 1, 2, 0, 0, 0, 0, time.UTC)
	before := []RackItem{{ProductID: "a", TouchBps: 1, WeightMg: 10, AddedAt: old, UsedAt: old}, {ProductID: "b", TouchBps: 1, WeightMg: 10, AddedAt: old, UsedAt: old}}
	out := mergeRack(before, []RackItem{{ProductID: "a", TouchBps: 1, WeightMg: 10}, {ProductID: "b", TouchBps: 1, WeightMg: 8}})
	if !out[0].UsedAt.Equal(old) || !out[0].AddedAt.Equal(old) {
		t.Fatal("an unchanged line keeps its dates", out[0])
	}
	if out[1].UsedAt.Equal(old) || !out[1].AddedAt.Equal(old) {
		t.Fatal("weight taken off is a use, not an addition", out[1])
	}
}
