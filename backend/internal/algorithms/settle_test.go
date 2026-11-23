package algorithms

import "testing"

func statuses(r SettleResult) []string {
	out := make([]string, len(r.Bills))
	for i, b := range r.Bills {
		out[i] = b.Status
	}
	return out
}

func same(t *testing.T, got, want []string) {
	t.Helper()
	if len(got) != len(want) {
		t.Fatalf("got %v, want %v", got, want)
	}
	for i := range got {
		if got[i] != want[i] {
			t.Fatalf("got %v, want %v", got, want)
		}
	}
}

func TestSettleFIFO(t *testing.T) {
	r := Settle(SettleInput{Today: "2026-11-30",
		Bills:   []SettleBill{{ID: "a", Date: "2026-11-01", AmountPaise: 1000}, {ID: "b", Date: "2026-11-05", AmountPaise: 500}},
		Credits: []SettleCredit{{ID: "p", Date: "2026-11-10", AmountPaise: 1200}}})
	same(t, statuses(r), []string{BillPaid, BillPartial})
	if r.Bills[1].DuePaise != 300 || r.OldestOpen != "2026-11-05" || r.OldestOpenDays != 25 {
		t.Fatalf("unexpected %+v", r)
	}
}

func TestSettleExact(t *testing.T) {
	// 500 pays the second bill exactly, not part of the first.
	r := Settle(SettleInput{
		Bills:   []SettleBill{{ID: "a", Date: "2026-11-01", AmountPaise: 1000}, {ID: "b", Date: "2026-11-05", AmountPaise: 500}},
		Credits: []SettleCredit{{ID: "p", Date: "2026-11-10", AmountPaise: 500}}})
	same(t, statuses(r), []string{BillUnpaid, BillPaid})
	if !r.Bills[1].Exact {
		t.Fatal("want an exact match")
	}
}

func TestSettleOwedAndLinks(t *testing.T) {
	// The books say 600 is still owed: the newest bills hold it; a link stays on its bill; fine settles apart.
	r := Settle(SettleInput{
		Bills: []SettleBill{{ID: "a", Date: "2026-11-01", AmountPaise: 1000, FineMg: 2000}, {ID: "b", Date: "2026-11-05", AmountPaise: 500, LinkedPaise: 100}},
		Owed:  &SettleOwed{AmountPaise: 600, FineMg: 0}})
	same(t, statuses(r), []string{BillPartial, BillPartial})
	if r.Bills[0].DuePaise != 200 || r.Bills[1].DuePaise != 400 || r.Bills[0].DueFineMg != 0 {
		t.Fatalf("unexpected %+v", r.Bills[0])
	}
	r = Settle(SettleInput{Bills: []SettleBill{{ID: "a", Date: "2026-11-01", AmountPaise: 1000}}, Owed: &SettleOwed{AmountPaise: -200}})
	if r.Bills[0].Status != BillPaid || r.AdvancePaise != 200 {
		t.Fatalf("unexpected %+v", r)
	}
}

func TestDueAlert(t *testing.T) {
	if on, days := DueAlert(5000, 0, 1000, 0, "2026-10-01", "2026-10-10", "2026-11-20", 30); !on || days != 41 {
		t.Fatalf("want an alert after 41 days, got %v %d", on, days)
	}
	if on, _ := DueAlert(5000, 0, 1000, 0, "2026-11-01", "", "2026-11-20", 30); on {
		t.Fatal("too recent")
	}
	if on, _ := DueAlert(500, 0, 1000, 0, "2026-01-01", "", "2026-11-20", 30); on {
		t.Fatal("under the amount")
	}
}
