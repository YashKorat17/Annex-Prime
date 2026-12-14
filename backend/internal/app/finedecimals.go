package app

import (
	"context"
	"fmt"
	"strconv"

	"github.com/gin-gonic/gin"
	"go.mongodb.org/mongo-driver/v2/bson"
)

// Fine to the metal's decimals (Settings → Metal and weights). A bill keeps each line's fine, and a payment each fine
// and fine cut row's, to the decimals the company shows its weights to (fineStep): what a bill or payment shows is
// what moves the party's balance, so its lines add up to its total, and the statement, the customer list and the
// dues add up the very figures the person sees. Nothing is worked out again when a page loads, and no total is kept
// that its documents do not add up to. Weights as weighed (gross, bags, net, product and metal stock entries typed by
// hand) stay to the milligram: they are what the scale said, and stock is counted against them.
//
// When a metal's decimals or unit change, reworkFine works the fine of the company's open documents in it out again
// at the new step from what they keep exactly (a line's net weight × touch + wastage, a row's weight × purity), and
// moves each party's balance, a fine cut's amount and the metal stock by the difference. Going back to more decimals
// therefore gives the exact fine back; only a fine typed alone (no weight and purity) keeps the figure it was rounded
// to. Settled documents stay as they were: what they left is the party's opening fine, which is rounded instead.

// roundOpenFine: POST /company/fine-decimals {metal}: works the fine of a metal's open bills, payments and opening fines out
// again at its decimals now. Entries made before fine was kept to the decimals hold it to the milligram; this brings
// them in line once, and finds nothing to do after.
func (a *App) roundOpenFine(c *gin.Context) {
	if !requireWrite(c, "team") {
		return
	}
	var in struct {
		Metal Metal `json:"metal"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid request", err)
		return
	}
	n := 0
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		s, e := a.settingsFor(ctx, tenant(c))
		if e != nil {
			return e
		}
		if !knownMetal(s, in.Metal) || isImitation(s, in.Metal) {
			return businessError("Choose a metal with fine from Settings → Metal and weights")
		}
		n, e = a.reworkFine(ctx, c, s, in.Metal)
		return e
	})
	if err != nil {
		operationError(c, err)
		return
	}
	if n == 0 {
		ok(c, 200, fmt.Sprintf("Open bills and payments of %s already keep fine to its decimals", in.Metal), gin.H{"changed": 0})
		return
	}
	a.changed(tenant(c), "records", "")
	ok(c, 200, fmt.Sprintf("%d open bills, payments and balances of %s now keep fine to its decimals", n, in.Metal), gin.H{"changed": n})
}

// fineText writes milligrams as grams with only the decimals they need: "0.4 g", "1 g", "1000 g".
func fineText(mg int64) string { return strconv.FormatFloat(float64(mg)/1000, 'f', -1, 64) + " g" }

// fineMove is what a rework moves on one party: its amount (fine cuts priced again) and its fine.
type fineMove struct{ paise, fineMg int64 }

// reworkFine works the fine of every open bill, estimate, order and payment of metal m, and the parties' opening fine,
// out again at the metal's step under settings s, inside the caller's transaction. It returns how many documents and
// parties changed.
func (a *App) reworkFine(ctx context.Context, c *gin.Context, s Settings, m Metal) (int, error) {
	if isImitation(s, m) {
		return 0, nil
	}
	tid, step := tenant(c), fineStep(s, m)
	detail := string(m) + " fine to " + strconv.Itoa(decimalsOf(s, m)) + " decimals (Settings)"
	open := bson.M{"tid": tid, "c": metalBSON(m), "is_delete": bson.M{"$ne": true}, "is_settle": bson.M{"$ne": true}}
	moves, order, changed := map[string]fineMove{}, []string{}, 0
	move := func(party string, paise, fine int64) {
		if _, seen := moves[party]; !seen {
			order = append(order, party)
		}
		mv := moves[party]
		mv.paise, mv.fineMg = mv.paise+paise, mv.fineMg+fine
		moves[party] = mv
	}
	for _, kind := range []string{"invoices", "estimates", "orders"} {
		docs, err := a.findRecords(ctx, kind, open)
		if err != nil {
			return 0, err
		}
		for _, r := range docs {
			before, diff, touched := r, int64(0), false
			r.Lines = append([]Line(nil), r.Lines...)
			for i := range r.Lines {
				l := &r.Lines[i]
				exact := rawFine(*l)
				if l.NetWeightMg == 0 {
					exact = l.FineMg // a line saved before net weights: its fine as it was
				}
				if f := roundFine(exact, step); f != l.FineMg {
					diff, l.FineMg, touched = diff+f-l.FineMg, f, true
				}
			}
			if !touched {
				continue
			}
			if err = a.saveRecord(ctx, r); err != nil {
				return 0, err
			}
			if err = a.auditChange(ctx, c, "fine rounded", kind, r.ID, r.Code+" · "+detail, before, r); err != nil {
				return 0, err
			}
			changed++
			// An issued bill moved its party's fine by its lines; a draft, an estimate and an order moved nothing.
			if kind == "invoices" && r.Status != "draft" && diff != 0 {
				move(r.CustomerID, 0, invoiceSign[typeOf(r.Type)]*diff)
			}
		}
	}
	payments, err := a.findRecords(ctx, "payments", open)
	if err != nil {
		return 0, err
	}
	for _, r := range payments {
		before := r
		sign := map[string]int64{"received": 1, "paid": -1}[r.Direction]
		if sign == 0 {
			sign = 1
		}
		r.Parts = append([]PayPart(nil), r.Parts...)
		var fine, cutFine, cutPaise int64
		for i := range r.Parts {
			p := &r.Parts[i]
			if p.Mode != "fine" && p.Mode != "cut" {
				continue
			}
			exact := p.FineMg
			if p.WeightMg != 0 && p.TouchBps != 0 {
				exact = halfAway(p.WeightMg*p.TouchBps, 10000)
			}
			f := roundFine(exact, step)
			if f == 0 || f == p.FineMg {
				continue // a row is never left without fine: one below the step keeps what it has
			}
			if p.Mode == "cut" {
				amount := halfAway(f*p.RatePaise, 1000)
				if p.RateKgPaise != 0 {
					amount = halfAway(f*p.RateKgPaise, 1000000)
				}
				cutFine, cutPaise, p.AmountPaise = cutFine+f-p.FineMg, cutPaise+amount-p.AmountPaise, amount
			} else {
				fine += f - p.FineMg
			}
			p.FineMg = f
		}
		if fine == 0 && cutFine == 0 && cutPaise == 0 {
			continue
		}
		// The fine part is a metal stock entry; a total that would vanish or turn round is left as it is.
		if after := r.FineMg + fine; fine != 0 && (after == 0 || (after < 0) != (r.FineMg < 0)) {
			continue
		}
		r.FineMg, r.CutFineMg, r.CutPaise = r.FineMg+fine, r.CutFineMg+cutFine, r.CutPaise+cutPaise
		if fine != 0 {
			entry, missing := a.findRecord(ctx, "commodities", bson.M{"tid": tid, "pay_id": r.ID, "is_delete": bson.M{"$ne": true}})
			if missing == nil {
				was := entry
				entry.WeightMg = abs(r.FineMg)
				if err = a.moveMetal(ctx, tid, m, signedMetal(entry)-signedMetal(was)); err != nil {
					return 0, businessError("Rounding " + r.Code + "'s fine would put " + string(m) + " metal stock below zero")
				}
				if err = a.saveRecord(ctx, entry); err != nil {
					return 0, err
				}
				if err = a.auditChange(ctx, c, "fine rounded", "commodities", entry.ID, entry.Code+" · "+detail, was, entry); err != nil {
					return 0, err
				}
			}
		}
		if err = a.saveRecord(ctx, r); err != nil {
			return 0, err
		}
		if err = a.auditChange(ctx, c, "fine rounded", "payments", r.ID, r.Code+" · "+detail, before, r); err != nil {
			return 0, err
		}
		changed++
		// As postPayment: a fine cut adds to what the party owes in money and takes off their fine, like fine paid.
		move(r.CustomerID, sign*cutPaise, -sign*(fine+cutFine))
	}
	// A party's opening fine (typed, or left by settling) is rounded too; its closing fine moves with it.
	parties, err := a.findRecords(ctx, "customers", bson.M{"tid": tid, "is_delete": bson.M{"$ne": true}, fineField("op_", m): bson.M{"$nin": bson.A{0, nil}}})
	if err != nil {
		return 0, err
	}
	for _, p := range parties {
		was := p.openingFine(m)
		if f := roundFine(was, step); f != was {
			if _, err = a.col("customers").UpdateOne(ctx, bson.M{"_id": p.ID, "tid": tid}, bson.M{"$set": bson.M{fineField("op_", m): f}}); err != nil {
				return 0, err
			}
			move(p.ID, 0, f-was)
		}
	}
	for _, id := range order {
		mv := moves[id]
		if mv.paise == 0 && mv.fineMg == 0 {
			continue
		}
		// A party since deleted has no balance left to move.
		if _, missing := a.getRecord(ctx, tid, "customers", id); missing != nil {
			continue
		}
		if _, err = a.postParty(ctx, c, "customers", id, detail, m, mv.paise, mv.fineMg); err != nil {
			return 0, err
		}
		changed++
	}
	return changed, nil
}

// decimalsOf is how many decimals Settings shows a metal's weights to.
func decimalsOf(s Settings, m Metal) int {
	for _, x := range metalsOf(s) {
		if x.Name == string(m) {
			return x.Decimals
		}
	}
	return 3
}
