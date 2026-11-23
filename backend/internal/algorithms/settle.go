package algorithms

import (
	"cmp"
	"slices"
	"time"
)

// Settling bills: which of a party's bills its payments paid. A payment may name the bill it pays (a link set by
// hand), but most do not, so the bills' paid, part paid or unpaid state is worked out here from the data the caller
// sends: the bills, the payments that named none, and, when the books know it, what the party still owes. Nothing here
// reads the database; the app (internal/app) and the web app (frontend/src/lib/algorithms.ts, the same rules) shape the
// books and ask. Amount (paise) and fine (mg) settle apart, as a party owes each on its own.
//
//  1. What a payment linked to a bill paid stays on that bill.
//  2. A payment that pays exactly what one bill still asks (its amount and its fine), dated on or after it, pays that
//     bill: the oldest such bill.
//  3. What is left pays the oldest bills first (first in, first out).
//
// When Owed is given (the party's balance as the books hold it, which also counts opening balances, returns and fine
// cuts), the payments can pay no more than the bills ask beyond it: the newest bills hold what is still owed.

// SettleBill is one bill to settle: what it asks and what a payment linked to it paid.
type SettleBill struct {
	ID           string
	Date         string // YYYY-MM-DD; bills of one day keep the order they were sent in
	AmountPaise  int64
	FineMg       int64
	LinkedPaise  int64 // paid by payments that name this bill
	LinkedFineMg int64
	Paid         bool // marked paid outright: it asks nothing more
}

// SettleCredit is a payment (or anything else that pays) that names no bill.
type SettleCredit struct {
	ID          string
	Date        string
	AmountPaise int64
	FineMg      int64
}

// SettleOwed is what the party still owes on these bills, as its books hold it.
type SettleOwed struct {
	AmountPaise int64
	FineMg      int64
}

// SettleInput is what Settle works from. Owed nil: the credits alone pay the bills.
type SettleInput struct {
	Bills   []SettleBill
	Credits []SettleCredit
	Owed    *SettleOwed
	// Today, for each bill's age (YYYY-MM-DD); blank: today in India.
	Today string
}

// Bill statuses Settle gives.
const (
	BillPaid    = "paid"
	BillPartial = "partial"
	BillUnpaid  = "unpaid"
)

// SettledBill is one bill after settling, in the order the bills were sent.
type SettledBill struct {
	ID         string
	PaidPaise  int64 // linked and settled together
	PaidFineMg int64
	DuePaise   int64
	DueFineMg  int64
	Status     string
	// Exact: a payment that named no bill paid exactly this one (rule 2), Credits: the payments that paid it.
	Exact   bool
	Credits []string
	AgeDays int // days since the bill's date
}

// SettleResult is every bill settled, what the payments had left over (an advance), and the oldest bill still open.
type SettleResult struct {
	Bills          []SettledBill
	AdvancePaise   int64
	AdvanceFineMg  int64
	DuePaise       int64
	DueFineMg      int64
	OldestOpen     string // the date of the oldest bill still asking something; blank: none
	OldestOpenDays int
	Open           int // bills still asking something
}

// Settle works out which bills the payments paid (see the rules above).
func Settle(in SettleInput) SettleResult {
	today := in.Today
	if today == "" {
		today = time.Now().In(time.FixedZone("IST", 19800)).Format(time.DateOnly)
	}
	// The bills oldest first; one day keeps the order sent.
	order := make([]int, len(in.Bills))
	for i := range order {
		order[i] = i
	}
	slices.SortStableFunc(order, func(a, b int) int { return cmp.Compare(in.Bills[a].Date, in.Bills[b].Date) })
	out := make([]SettledBill, len(in.Bills))
	var askPaise, askFine int64
	for i, b := range in.Bills {
		s := SettledBill{ID: b.ID, PaidPaise: clamp(b.LinkedPaise, 0, max(b.AmountPaise, 0)), PaidFineMg: clamp(b.LinkedFineMg, 0, max(b.FineMg, 0))}
		if b.Paid {
			s.PaidPaise, s.PaidFineMg = max(b.AmountPaise, 0), max(b.FineMg, 0)
		}
		s.DuePaise, s.DueFineMg = max(b.AmountPaise, 0)-s.PaidPaise, max(b.FineMg, 0)-s.PaidFineMg
		s.AgeDays = daysBetween(b.Date, today)
		askPaise, askFine = askPaise+s.DuePaise, askFine+s.DueFineMg
		out[i] = s
	}
	// What the payments can pay: all of them, or with the balance known, what the bills ask beyond it.
	var poolPaise, poolFine int64
	if in.Owed != nil {
		poolPaise, poolFine = max(askPaise-max(in.Owed.AmountPaise, 0), 0), max(askFine-max(in.Owed.FineMg, 0), 0)
		if in.Owed.AmountPaise < 0 {
			poolPaise -= in.Owed.AmountPaise // paid ahead: an advance on top
		}
		if in.Owed.FineMg < 0 {
			poolFine -= in.Owed.FineMg
		}
	} else {
		for _, c := range in.Credits {
			poolPaise, poolFine = poolPaise+max(c.AmountPaise, 0), poolFine+max(c.FineMg, 0)
		}
	}
	// Rule 2: a payment that pays exactly one bill's due, the oldest such bill dated on or before it.
	credits := slices.Clone(in.Credits)
	slices.SortStableFunc(credits, func(a, b SettleCredit) int { return cmp.Compare(a.Date, b.Date) })
	for _, c := range credits {
		if (c.AmountPaise <= 0 && c.FineMg <= 0) || c.AmountPaise < 0 || c.FineMg < 0 || c.AmountPaise > poolPaise || c.FineMg > poolFine {
			continue
		}
		for _, i := range order {
			s, b := &out[i], in.Bills[i]
			if s.DuePaise == c.AmountPaise && s.DueFineMg == c.FineMg && (c.Date == "" || b.Date <= c.Date) {
				s.PaidPaise, s.PaidFineMg, s.DuePaise, s.DueFineMg, s.Exact = s.PaidPaise+s.DuePaise, s.PaidFineMg+s.DueFineMg, 0, 0, true
				s.Credits = append(s.Credits, c.ID)
				poolPaise, poolFine = poolPaise-c.AmountPaise, poolFine-c.FineMg
				break
			}
		}
	}
	// Rule 3: the rest, oldest bill first.
	for _, i := range order {
		s := &out[i]
		if p := min(s.DuePaise, poolPaise); p > 0 {
			s.PaidPaise, s.DuePaise, poolPaise = s.PaidPaise+p, s.DuePaise-p, poolPaise-p
		}
		if f := min(s.DueFineMg, poolFine); f > 0 {
			s.PaidFineMg, s.DueFineMg, poolFine = s.PaidFineMg+f, s.DueFineMg-f, poolFine-f
		}
	}
	res := SettleResult{Bills: out, AdvancePaise: poolPaise, AdvanceFineMg: poolFine}
	for _, i := range order {
		s := &out[i]
		switch {
		case s.DuePaise <= 0 && s.DueFineMg <= 0:
			s.Status = BillPaid
		case s.PaidPaise > 0 || s.PaidFineMg > 0:
			s.Status = BillPartial
		default:
			s.Status = BillUnpaid
		}
		if s.Status != BillPaid {
			res.Open++
			res.DuePaise, res.DueFineMg = res.DuePaise+s.DuePaise, res.DueFineMg+s.DueFineMg
			if res.OldestOpen == "" {
				res.OldestOpen, res.OldestOpenDays = in.Bills[i].Date, s.AgeDays
			}
		}
	}
	return res
}

// DueAlert says whether a party is due a reminder: it owes at least minPaise and minFineMg (0: any; at least one of
// the two must be owed) and its last payment is more than days old; with no payment yet, its first bill. A new bill
// does not restart the count: only a payment does. It gives how many days.
func DueAlert(owedPaise, owedFineMg, minPaise, minFineMg int64, lastPayment, firstBill, today string, days int) (bool, int) {
	if days < 1 || (owedPaise <= 0 && owedFineMg <= 0) || owedPaise < minPaise || owedFineMg < minFineMg {
		return false, 0
	}
	since := lastPayment
	if since == "" {
		since = firstBill
	}
	if since == "" {
		return false, 0
	}
	age := daysBetween(since, today)
	return age > days, age
}

func clamp(v, lo, hi int64) int64 { return min(max(v, lo), hi) }

// daysBetween counts whole days from one YYYY-MM-DD date to another (0 when either is not a date or to is earlier).
func daysBetween(from, to string) int {
	a, e1 := time.Parse(time.DateOnly, firstN(from, 10))
	b, e2 := time.Parse(time.DateOnly, firstN(to, 10))
	if e1 != nil || e2 != nil || b.Before(a) {
		return 0
	}
	return int(b.Sub(a).Hours() / 24)
}

func firstN(s string, n int) string {
	if len(s) > n {
		return s[:n]
	}
	return s
}
