package app

import (
	"cmp"
	"context"
	"errors"
	"fmt"
	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"annexprime/backend/internal/docdb"
	"annexprime/backend/internal/docdb/options"
	"slices"
	"strings"
	"time"
)

// invoiceSign is +1 when the party owes us more and stock leaves us, −1 for the reverse.
var invoiceSign = map[string]int64{"sales": 1, "retail": 1, "purchase": -1, "sales_return": -1, "purchase_return": 1}

// postBalance moves a customer's closing amount and fine; see postParty.
func (a *App) postBalance(ctx context.Context, c *gin.Context, customerID, detail string, metal Metal, paise, fineMg int64) (*PartyBalance, error) {
	return a.postParty(ctx, c, "customers", customerID, detail, metal, paise, fineMg)
}

// postParty moves a party's closing amount and fine in the document's metal (positive = they owe us),
// audits the change and returns the balance before and after it. A customer's amount is kept per metal
// too (ClosingAmounts), and the balance it returns is that metal's; an employee's has no metal.
func (a *App) postParty(ctx context.Context, c *gin.Context, kind, customerID, detail string, metal Metal, paise, fineMg int64) (*PartyBalance, error) {
	before, e := a.getRecord(ctx, tenant(c), kind, customerID)
	if e != nil {
		return nil, businessError("The " + strings.ToLower(singular[kind]) + " for this entry is unavailable")
	}
	after := before
	after.ClosingPaise += paise
	inc := bson.M{"cl_amt": paise}
	perMetal := kind == "customers" && metal != ""
	amount := func(r Record) int64 {
		if perMetal {
			return r.closingAmount(metal)
		}
		return r.ClosingPaise
	}
	if perMetal && paise != 0 {
		after.addClosingAmount(metal, paise)
		inc["cl_ax."+string(metal)] = paise
	}
	if metal != "" && fineMg != 0 {
		after.addClosingFine(metal, fineMg)
		inc[fineField("cl_", metal)] = fineMg
	}
	if abs(after.ClosingPaise) > maxMoney || abs(amount(after)) > maxMoney || abs(after.closingFine(metal)) > maxWeight {
		return nil, businessError("The customer balance would be outside the supported range")
	}
	after.UpdatedAt = time.Now().UTC().Truncate(time.Millisecond)
	if _, e = a.col(kind).UpdateOne(ctx, bson.M{"_id": customerID, "tid": tenant(c)}, bson.M{"$inc": inc, "$set": bson.M{"u_at": after.UpdatedAt}}); e != nil {
		return nil, e
	}
	return &PartyBalance{amount(before), before.closingFine(metal), amount(after), after.closingFine(metal), after.UpdatedAt}, a.auditChange(ctx, c, "balance posted", kind, customerID, detail, before, after)
}

// moveStock adds or removes weight and pieces at one touch of a product (pieces only on an imitation
// metal, whose stock sits at touch 0); false means not enough stock.
func (a *App) moveStock(ctx context.Context, tid, productID string, touchBps, delta, pcs int64) (bool, error) {
	return a.moveStockKnown(ctx, tid, productID, nil, touchBps, delta, pcs)
}

func (a *App) moveStockKnown(ctx context.Context, tid, productID string, curProduct *Record, touchBps, delta, pcs int64) (bool, error) {
	col := a.col("products")
	base := bson.M{"_id": productID, "tid": tid, "is_delete": bson.M{"$ne": true}}
	changedAt := time.Now().UTC().Truncate(time.Millisecond)
	inc := bson.M{"stk.$.wt": delta}
	if pcs != 0 {
		inc["stk.$.pcs"] = pcs
	}
	if delta < 0 || pcs < 0 {
		// Something comes off: the line must hold it.
		match := bson.M{"touch": touchBps}
		if delta < 0 {
			match["wt"] = bson.M{"$gte": -delta}
		}
		if pcs < 0 {
			match["pcs"] = bson.M{"$gte": -pcs}
		}
		filter := bson.M{"stk": bson.M{"$elemMatch": match}}
		for k, v := range base {
			filter[k] = v
		}
		set := bson.M{"u_at": changedAt}
		if delta > 0 || pcs > 0 {
			set["stk.$.at"] = changedAt
		}
		res, e := col.UpdateOne(ctx, filter, bson.M{"$inc": inc, "$set": set})
		if e != nil || res.ModifiedCount != 1 {
			return false, e
		}
		if curProduct != nil {
			cur := stockAt(*curProduct, touchBps)
			if cur.WeightMg+delta > 0 || cur.Pieces+pcs > 0 {
				return true, nil
			}
		}
		return true, a.dropEmptyStock(ctx, tid, productID)
	}
	if delta == 0 && pcs == 0 {
		return true, nil
	}
	filter := bson.M{"stk.touch": touchBps}
	for k, v := range base {
		filter[k] = v
	}
	res, e := col.UpdateOne(ctx, filter, bson.M{"$inc": inc, "$set": bson.M{"u_at": changedAt, "stk.$.at": changedAt}})
	if e != nil || res.ModifiedCount == 1 {
		return e == nil, e
	}
	filter = bson.M{"stk.touch": bson.M{"$ne": touchBps}}
	for k, v := range base {
		filter[k] = v
	}
	res, e = col.UpdateOne(ctx, filter, bson.M{"$push": bson.M{"stk": bson.M{"$each": bson.A{Stock{TouchBps: touchBps, WeightMg: delta, Pieces: pcs, AddedAt: changedAt}}, "$sort": bson.M{"touch": 1}}}, "$set": bson.M{"u_at": changedAt}})
	return e == nil && res.ModifiedCount == 1, e
}

// changeStock moves a product's stock at one touch by hand (Adjust stock, the product form) and keeps
// the reason. Racks follow when stock falls below what they hold.
func (a *App) changeStock(ctx context.Context, c *gin.Context, r Record, touchBps, delta, pcs int64, reason string) (Record, error) {
	i := slices.IndexFunc(r.Stocks, func(s Stock) bool { return s.TouchBps == touchBps })
	current := Stock{}
	if i >= 0 {
		current = r.Stocks[i]
	} else if len(r.Stocks) >= 100 {
		return r, businessError("A product can hold up to 100 touches")
	}
	if current.WeightMg+delta < 0 || current.Pieces+pcs < 0 {
		rackNote := ""
		if lines, held, re := a.rackLines(ctx, tenant(c), r.ID, touchBps); re == nil && len(lines) > 0 {
			rackNote = fmt.Sprintf(" (%s is currently placed across %d rack%s)", qtyLabel(held.WeightMg, held.Pieces), len(lines), map[bool]string{true: "", false: "s"}[len(lines) == 1])
		}
		return r, businessError(fmt.Sprintf("Cannot remove %s of %s%s: only %s is currently in stock%s. Part of the stock may have already been billed on an invoice, used in a work, or adjusted elsewhere.", qtyLabel(-min(delta, 0), -min(pcs, 0)), r.Name, touchAt(touchBps), qtyLabel(current.WeightMg, current.Pieces), rackNote))
	}
	if current.WeightMg+delta > maxWeight || current.Pieces+pcs > 1000000 {
		return r, businessError("Adjustment would put stock outside the supported range")
	}
	if ok, e := a.moveStock(ctx, tenant(c), r.ID, touchBps, delta, pcs); e != nil || !ok {
		if e == nil && (delta < 0 || pcs < 0) {
			nowRec, re := a.getRecord(ctx, tenant(c), "products", r.ID)
			held := current
			if re == nil {
				held = stockAt(nowRec, touchBps)
			}
			return r, businessError(fmt.Sprintf("Could not remove %s of %s%s: only %s is in stock now (another invoice, work, or stock change reduced it). Refresh and try again.", qtyLabel(-min(delta, 0), -min(pcs, 0)), r.Name, touchAt(touchBps), qtyLabel(held.WeightMg, held.Pieces)))
		}
		return r, cmp.Or(e, error(businessError("Stock changed while saving; retry")))
	}
	after, e := a.getRecord(ctx, tenant(c), "products", r.ID)
	if e != nil {
		return r, e
	}
	detail := fmt.Sprintf("%s: %s%s · %s", r.Code, signedQty(delta, pcs), touchAt(touchBps), reason)
	if e = a.trimRacks(ctx, c, after, touchBps, detail); e != nil {
		return r, e
	}
	return after, a.auditChange(ctx, c, "adjusted stock", "products", r.ID, detail, r, after)
}

// signedQty is a change of weight, and of pieces when there are any: "+1.500 g", "-0.200 g · -3 pcs".
func signedQty(mg, pcs int64) string {
	s := fmt.Sprintf("%+.3f g", float64(mg)/1000)
	if pcs != 0 {
		s += fmt.Sprintf(" · %+d pcs", pcs)
	}
	return s
}

// rackLine is one rack's weight and pieces of a product at one touch.
type rackLine struct {
	rackID   string
	weightMg int64
	pieces   int64
}

// rackLines lists the racks holding a product at one touch, heaviest first, with their totals.
func (a *App) rackLines(ctx context.Context, tid, productID string, touchBps int64) ([]rackLine, Stock, error) {
	total := Stock{TouchBps: touchBps}
	racks, e := a.findRecords(ctx, "racks", bson.M{"tid": tid, "is_delete": bson.M{"$ne": true}, "r_items": bson.M{"$elemMatch": bson.M{"pro_id": productID, "touch": touchBps}}}, options.Find().SetProjection(bson.M{"r_items": 1}))
	if e != nil {
		return nil, total, e
	}
	lines := []rackLine{}
	for _, r := range racks {
		for _, i := range r.RackItems {
			if i.ProductID == productID && i.TouchBps == touchBps {
				lines = append(lines, rackLine{r.ID, i.WeightMg, i.Pieces})
				total.WeightMg += i.WeightMg
				total.Pieces += i.Pieces
			}
		}
	}
	slices.SortFunc(lines, func(x, y rackLine) int {
		return cmp.Or(cmp.Compare(y.weightMg, x.weightMg), cmp.Compare(y.pieces, x.pieces))
	})
	return lines, total, nil
}

// heldOn is what a rack holds of a product at one touch.
func heldOn(rack Record, productID string, touchBps int64) RackItem {
	if i := slices.IndexFunc(rack.RackItems, func(x RackItem) bool { return x.ProductID == productID && x.TouchBps == touchBps }); i >= 0 {
		return rack.RackItems[i]
	}
	return RackItem{}
}

// stockAt is what a product holds at one touch.
func stockAt(p Record, touchBps int64) Stock {
	if i := slices.IndexFunc(p.Stocks, func(s Stock) bool { return s.TouchBps == touchBps }); i >= 0 {
		return p.Stocks[i]
	}
	return Stock{TouchBps: touchBps}
}

// trimRacks keeps racks from holding more of a product than its stock at that touch: when stock has
// fallen below what they hold, the difference comes off them, the heaviest line first.
func (a *App) trimRacks(ctx context.Context, c *gin.Context, p Record, touchBps int64, detail string) error {
	lines, held, e := a.rackLines(ctx, tenant(c), p.ID, touchBps)
	if e != nil {
		return e
	}
	stock := stockAt(p, touchBps)
	over, overPcs := held.WeightMg-stock.WeightMg, held.Pieces-stock.Pieces
	// A precious metal's pieces on racks are the racks' own count, not stock, so only weight is trimmed.
	if touchBps > 0 {
		overPcs = 0
	}
	for _, l := range lines {
		if over <= 0 && overPcs <= 0 {
			break
		}
		take, takePcs := min(max(over, 0), l.weightMg), min(max(overPcs, 0), l.pieces)
		if take == 0 && takePcs == 0 {
			continue
		}
		if _, e = a.moveRack(ctx, c, l.rackID, p.ID, touchBps, -take, -takePcs, detail); e != nil {
			return e
		}
		over, overPcs = over-take, overPcs-takePcs
	}
	return nil
}

// checkPlaced refuses to place weight or pieces on a rack, without adding them to stock, beyond what racks leave free.
func (a *App) checkPlaced(ctx context.Context, tid string, p Record, touchBps, delta, pcs int64) error {
	_, held, e := a.rackLines(ctx, tid, p.ID, touchBps)
	if e != nil {
		return e
	}
	stock := stockAt(p, touchBps)
	free, freePcs := stock.WeightMg-held.WeightMg, stock.Pieces-held.Pieces
	if (delta > 0 && delta > free) || (pcs > 0 && pcs > freePcs) {
		return businessError(fmt.Sprintf("Only %s of %s%s is off the racks; add the rest as new stock", qtyLabel(max(free, 0), max(freePcs, 0)), p.Name, touchAt(touchBps)))
	}
	return nil
}

// postRack moves product stock by what a rack's new lines changed: weight and pieces added come into
// stock and those removed leave it, also when a line changes product or touch. keepStock only records
// what sits on the rack, which is how stock already in hand gets placed.
func (a *App) postRack(ctx context.Context, c *gin.Context, before []RackItem, r Record, keepStock bool) error {
	type line struct {
		productID string
		touchBps  int64
	}
	deltas := map[line]Stock{}
	add := func(i RackItem, sign int64) {
		d := deltas[line{i.ProductID, i.TouchBps}]
		d.WeightMg += sign * i.WeightMg
		d.Pieces += sign * i.Pieces
		deltas[line{i.ProductID, i.TouchBps}] = d
	}
	for _, i := range before {
		add(i, -1)
	}
	for _, i := range r.RackItems {
		add(i, 1)
	}
	for l, d := range deltas {
		delta, pcs := d.WeightMg, d.Pieces
		// A precious metal's pieces on a rack (touch above 0) are the rack's own count: only weight is stock.
		if l.touchBps > 0 {
			pcs = 0
		}
		if delta == 0 && pcs == 0 {
			continue
		}
		p, e := a.getRecord(ctx, tenant(c), "products", l.productID)
		if e != nil {
			return businessError("A product on this rack is unavailable")
		}
		if keepStock {
			if e = a.checkPlaced(ctx, tenant(c), p, l.touchBps, delta, pcs); e != nil {
				return e
			}
			continue
		}
		ok, e := a.moveStock(ctx, tenant(c), p.ID, l.touchBps, delta, pcs)
		if e != nil {
			return e
		}
		if !ok {
			held := stockAt(p, l.touchBps)
			return businessError(fmt.Sprintf("%s holds %s%s, less than what comes off this rack (%s); correct the product's stock first", p.Name, qtyLabel(held.WeightMg, held.Pieces), touchAt(l.touchBps), qtyLabel(-min(delta, 0), -min(pcs, 0))))
		}
		after, e := a.getRecord(ctx, tenant(c), "products", p.ID)
		if e != nil {
			return e
		}
		detail := fmt.Sprintf("%s: %s%s · rack %s edited", p.Code, signedQty(delta, pcs), touchAt(l.touchBps), r.Name)
		if e = a.auditChange(ctx, c, "adjusted stock", "products", p.ID, detail, p, after); e != nil {
			return e
		}
	}
	return nil
}

// payParts names the parts a payment holds, for audit details: "cash, fine, fine cut".
func payParts(r Record) string {
	parts := []string{}
	for _, p := range []struct {
		on   bool
		name string
	}{{r.AmountPaise != 0, "cash"}, {r.FineMg != 0, "fine"}, {r.CutFineMg != 0, "fine cut"}} {
		if p.on {
			parts = append(parts, p.name)
		}
	}
	return strings.Join(parts, ", ")
}

var payMethods = []string{"Cash", "Bank transfer", "UPI", "Card", "Cheque"}

// halfAway divides, rounding half away from zero, so a minus row rounds as its plus row does.
func halfAway(n, d int64) int64 {
	if n < 0 {
		return -((-n + d/2) / d)
	}
	return (n + d/2) / d
}

// sumPayment checks a payment's rows and totals them: cash amount and its methods, fine, and fine
// cut fine and amount (each row's fine × rate per gram). Requests without rows (older clients) send
// one total of each, which become rows. A row may be minus: it goes the other way, as when a customer
// paid too much and part is given back on the same payment (cash received 10,000 and −500).
// Each fine and fine cut row keeps its fine to the metal's decimals (step, fineStep), as the payment shows it, and a
// fine cut is priced on that fine.
func sumPayment(r *Record, step int64) error {
	if len(r.Parts) == 0 {
		if r.AmountPaise > 0 {
			method := r.Method
			if !slices.Contains(payMethods, method) {
				method = "Cash"
			}
			r.Parts = append(r.Parts, PayPart{Mode: "cash", AmountPaise: r.AmountPaise, Method: method})
		}
		if r.FineMg > 0 {
			r.Parts = append(r.Parts, PayPart{Mode: "fine", FineMg: r.FineMg})
		}
		if r.CutFineMg > 0 {
			r.Parts = append(r.Parts, PayPart{Mode: "cut", FineMg: r.CutFineMg, RatePaise: r.RatePaise})
		}
	}
	if len(r.Parts) == 0 || len(r.Parts) > 20 {
		return businessError("Enter 1 to 20 rows of cash, fine or fine cut")
	}
	r.AmountPaise, r.FineMg, r.CutFineMg, r.CutPaise, r.RatePaise = 0, 0, 0, 0, 0
	methods, rates := []string{}, []int64{}
	for i := range r.Parts {
		p := &r.Parts[i]
		switch p.Mode {
		case "cash":
			if p.AmountPaise == 0 || abs(p.AmountPaise) > maxMoney || !slices.Contains(payMethods, p.Method) {
				return businessError("Each cash row needs an amount and a method")
			}
			p.FineMg, p.RatePaise, p.RateKgPaise, p.WeightMg, p.TouchBps = 0, 0, 0, 0, 0
			r.AmountPaise += p.AmountPaise
			if !slices.Contains(methods, p.Method) {
				methods = append(methods, p.Method)
			}
		case "fine", "cut":
			// Weight and purity given: the fine is worked out from them, as on a bill line (91.6% of 10 g is 9.160 g).
			// The form leaves both off at 100%, sending the weight as the fine.
			if p.WeightMg != 0 || p.TouchBps != 0 {
				if p.WeightMg == 0 || abs(p.WeightMg) > maxWeight || p.TouchBps < 1 || p.TouchBps > 10000 {
					return businessError("A fine or fine cut row with a weight needs its purity too, up to 100%")
				}
				p.FineMg = halfAway(p.WeightMg*p.TouchBps, 10000)
			}
			if typed := p.FineMg; typed != 0 {
				if p.FineMg = roundFine(typed, step); p.FineMg == 0 {
					return businessError("A fine row of " + fineText(typed) + " is less than the smallest fine " + string(r.Metal) + " keeps (" + fineText(step) + ", Settings → Metal and weights)")
				}
			}
			if p.Mode == "cut" {
				// A rate a kg (metal weighed in kg) prices the row exactly; a rate a gram is the older and gram metals' way.
				if p.RateKgPaise != 0 {
					if p.FineMg == 0 || abs(p.FineMg) > maxWeight || p.RateKgPaise < 1 || p.RateKgPaise > maxMoney*1000000/abs(p.FineMg) {
						return businessError("Each fine cut row needs a weight and a rate per kg")
					}
					p.RatePaise, p.RateMilli, p.AmountPaise = halfAway(p.RateKgPaise, 1000), 0, halfAway(p.FineMg*p.RateKgPaise, 1000000)
				} else {
					normalizeRate(&p.RatePaise, &p.RateMilli)
					rm := rateMilliOf(p.RatePaise, p.RateMilli)
					if p.FineMg == 0 || abs(p.FineMg) > maxWeight || rm < 1 || float64(abs(p.FineMg))*float64(rm)/10000.0 > float64(maxMoney) {
						return businessError("Each fine cut row needs a weight and a rate per gram")
					}
					p.AmountPaise = halfAway(p.FineMg*rm, 10000)
				}
				p.Method = ""
				r.CutFineMg += p.FineMg
				r.CutPaise += p.AmountPaise
				rates = append(rates, cmp.Or(p.RateKgPaise, p.RatePaise*1000))
				break
			}
			if p.FineMg == 0 || abs(p.FineMg) > maxWeight {
				return businessError("Each fine row needs a weight")
			}
			p.AmountPaise, p.Method, p.RatePaise, p.RateKgPaise = 0, "", 0, 0
			r.FineMg += p.FineMg
		default:
			return businessError("Choose cash, fine or fine cut for each row")
		}
	}
	if abs(r.AmountPaise) > maxMoney || abs(r.CutPaise) > maxMoney || abs(r.FineMg) > maxWeight || abs(r.CutFineMg) > maxWeight {
		return businessError("Cash, fine and fine cut totals are outside the supported range")
	}
	if e := checkCounter(r); e != nil {
		return e
	}
	r.Method = strings.Join(methods, ", ")
	// The payment shows one rate (a gram's) when every fine cut uses it; rates are compared a kg.
	if len(rates) > 0 && !slices.ContainsFunc(rates, func(v int64) bool { return v != rates[0] }) {
		r.RatePaise = halfAway(rates[0], 1000)
	}
	return nil
}

// checkCounter holds a cash counter to its payment: the notes taken must equal the Cash rows plus the change given back.
func checkCounter(r *Record) error {
	if len(r.Cash) == 0 {
		r.ReturnPaise = 0
		return nil
	}
	if len(r.Cash) > 30 || r.ReturnPaise < 0 || r.ReturnPaise > maxMoney {
		return businessError("The cash counter is outside the supported range")
	}
	var counted, cash int64
	for _, n := range r.Cash {
		if n.ValuePaise < 1 || n.ValuePaise > maxMoney || n.Count < 1 || n.Count > 100000 || counted+n.ValuePaise*n.Count > 10*maxMoney {
			return businessError("Each cash counter row needs a value and a count")
		}
		counted += n.ValuePaise * n.Count
	}
	for _, p := range r.Parts {
		if p.Mode == "cash" && p.Method == "Cash" {
			cash += p.AmountPaise
		}
	}
	if counted != cash+r.ReturnPaise {
		return businessError("The notes counted do not match the cash taken and the change returned")
	}
	return nil
}

// postPayment settles a party's balance. Received payments reduce what they owe us; paid ones
// (to vendors) reduce what we owe them. One payment holds rows of cash, fine metal and fine cut
// together: cash moves the amount, fine moves metal, and a fine cut converts fine into an
// amount at the agreed rate per gram. Fine and fine cut are in the payment's metal.
// The fine part also moves metal stock: fine received comes in, fine paid goes out.
func (a *App) postPayment(ctx context.Context, c *gin.Context, r *Record) (*Record, error) {
	if r.Direction == "" {
		r.Direction = "received"
	}
	sign := map[string]int64{"received": 1, "paid": -1}[r.Direction]
	if sign == 0 {
		return nil, businessError("Choose received or paid")
	}
	s, e := a.settingsFor(ctx, tenant(c))
	if e != nil {
		return nil, e
	}
	if e := sumPayment(r, fineStep(s, r.Metal)); e != nil {
		return nil, e
	}
	if e = purityRules(s, r); e != nil {
		return nil, e
	}
	if r.InvoiceID != "" {
		if e := a.allocatePayment(ctx, c, r); e != nil {
			return nil, e
		}
	}
	balance, e := a.postBalance(ctx, c, r.CustomerID, r.Code+" · "+r.Direction+" "+payParts(*r), r.Metal, -sign*r.AmountPaise+sign*r.CutPaise, -sign*(r.FineMg+r.CutFineMg))
	if r.Balance = balance; e != nil || r.FineMg == 0 {
		return nil, e
	}
	entry := Record{ID: uuid.NewString(), TenantID: r.TenantID, Kind: "commodities", Metal: r.Metal, WeightMg: abs(r.FineMg), PaymentID: r.ID, CustomerID: r.CustomerID, CustomerName: r.CustomerName, Date: r.Date, Status: "active", CreatedAt: r.CreatedAt, UpdatedAt: r.CreatedAt}
	entry.Code = "COM-" + strings.ToUpper(entry.ID[:8])
	// Fine received comes in and fine paid goes out; a minus fine (given back) goes the other way.
	switch back := r.FineMg < 0; {
	case r.Direction == "paid" && back:
		entry.Direction, entry.Name = "in", titleWords("Fine Returned By "+r.CustomerName)
	case r.Direction == "paid":
		entry.Direction, entry.Name = "out", titleWords("Fine Paid To "+r.CustomerName)
	case back:
		entry.Direction, entry.Name = "out", titleWords("Fine Returned To "+r.CustomerName)
	default:
		entry.Direction, entry.Name = "in", titleWords("Fine Received From "+r.CustomerName)
	}
	if e := a.moveMetal(ctx, r.TenantID, r.Metal, signedMetal(entry)); e != nil {
		return nil, e
	}
	if e := a.saveRecord(ctx, entry); e != nil {
		return nil, e
	}
	return &entry, a.auditChange(ctx, c, "created commodities", "commodities", entry.ID, entry.Code+" · from "+r.Code, nil, entry)
}

// signedMetal is a metal stock entry's effect on the balance: + for in, − for out, none for a stock check.
func signedMetal(r Record) int64 {
	switch r.Direction {
	case "out":
		return -r.WeightMg
	case "check":
		return 0
	}
	return r.WeightMg
}

// bookMetal is the computer's stock of a metal at the end of a date: the sum of its entries up to
// then, as the metal stock statement adds them.
func (a *App) bookMetal(ctx context.Context, tid string, metal Metal, date string) (int64, error) {
	rows, err := a.findRecords(ctx, "commodities", bson.M{"tid": tid, "c": metalBSON(metal), "date": bson.M{"$lte": date}, "is_delete": bson.M{"$ne": true}}, options.Find().SetProjection(bson.M{"dir": 1, "wt": 1}))
	if err != nil {
		return 0, err
	}
	var mg int64
	for _, r := range rows {
		mg += signedMetal(r)
	}
	return mg, nil
}

// moveMetal changes the company's stock of one metal; it never lets the balance go below zero.
func (a *App) moveMetal(ctx context.Context, tid string, metal Metal, delta int64) error {
	if metal == "" {
		return businessError("Select a metal")
	}
	field := fineField("", metal)
	filter := bson.M{"_id": tid}
	if delta < 0 {
		filter[field] = bson.M{"$gte": -delta}
	}
	res, err := a.db.Collection("companies").UpdateOne(ctx, filter, bson.M{"$inc": bson.M{field: delta}})
	if err != nil {
		return err
	}
	if res.MatchedCount != 1 {
		return businessError("Not enough " + string(metal) + " in metal stock")
	}
	a.hotCompanies.forget(tid)
	return nil
}

// allocatePayment marks a payment's cash against an issued invoice of the same party:
// received money against a sales invoice, paid money against a purchase invoice.
func (a *App) allocatePayment(ctx context.Context, c *gin.Context, r *Record) error {
	inv, e := a.getRecord(ctx, tenant(c), "invoices", r.InvoiceID)
	if e != nil || inv.CustomerID != r.CustomerID || inv.Metal != r.Metal {
		return businessError("Invoice not found for this customer and metal")
	}
	want := map[string]string{"received": "sales", "paid": "purchase"}[r.Direction]
	if r.AmountPaise < 1 || strings.Replace(typeOf(inv.Type), "retail", "sales", 1) != want {
		return businessError("Link only cash received against a sales invoice, or paid against a purchase invoice")
	}
	if inv.Status != "issued" && inv.Status != "partial" {
		return businessError("Only issued, unpaid invoices accept payments")
	}
	if r.AmountPaise > inv.AmountPaise-inv.PaidPaise {
		return businessError("Payment exceeds the remaining balance")
	}
	paid := inv.PaidPaise + r.AmountPaise
	status := "partial"
	if paid == inv.AmountPaise {
		status = "paid"
	}
	changedAt := time.Now().UTC().Truncate(time.Millisecond)
	res, e := a.col("invoices").UpdateOne(ctx, bson.M{"_id": inv.ID, "tid": tenant(c), "paid": held(inv.PaidPaise)}, bson.M{"$set": bson.M{"paid": paid, "status": status, "u_at": changedAt}})
	if e != nil {
		return e
	}
	if res.ModifiedCount != 1 {
		return businessError("Invoice changed; retry payment")
	}
	after := inv
	after.PaidPaise, after.Status, after.UpdatedAt = paid, status, changedAt
	return a.auditChange(ctx, c, "payment allocated", "invoices", inv.ID, r.Code+" · "+inv.Code, inv, after)
}

// typeOf reads invoices saved before types existed as sales.
func typeOf(t string) string {
	if t == "" {
		return "sales"
	}
	return t
}

// postInvoice applies an issued invoice: stock moves at each touch (and on or off each line's rack),
// and the party's closing amount and fine move by the invoice totals, both signed by the invoice type.
func (a *App) postInvoice(ctx context.Context, c *gin.Context, r Record) (*PartyBalance, error) {
	b, err := a.applyInvoice(ctx, c, r, 1)
	if err != nil {
		return nil, err
	}
	if invoiceSign[typeOf(r.Type)] > 0 {
		if err := a.consumeProductLabels(ctx, tenant(c), r.Lines); err != nil {
			return nil, err
		}
	}
	return b, nil
}

// unpostInvoice reverses an issued invoice before it is edited or deleted: stock goes back at each
// touch and rack, and the party balance moves back. Cash set against it must be removed first.
func (a *App) unpostInvoice(ctx context.Context, c *gin.Context, r Record) error {
	if r.PaidPaise > 0 {
		return businessError("Payments are set against " + r.Code + ": edit or delete those payments first")
	}
	_, e := a.applyInvoice(ctx, c, r, -1)
	return e
}

// applyInvoice posts an invoice (dir 1) or reverses it (dir −1).
func (a *App) applyInvoice(ctx context.Context, c *gin.Context, r Record, dir int64) (*PartyBalance, error) {
	sign := invoiceSign[typeOf(r.Type)] * dir
	label := " · "
	if dir < 0 {
		label = " reversed · "
	}
	s, e := a.settingsFor(ctx, tenant(c))
	if e != nil {
		return nil, e
	}
	// An imitation metal's stock counts pieces too; a precious metal's pieces only price a line.
	imitation := isImitation(s, r.Metal)
	var fine int64
	for _, line := range r.Lines {
		fine += line.FineMg // every line is in the bill's metal (priceLines)
		if line.ProductID == "" {
			continue // Product not in database: do not deduct or add any stock
		}
		product, e := a.getRecord(ctx, tenant(c), "products", line.ProductID)
		if e != nil {
			continue // Product not found in database: do not deduct or add any stock
		}
		net := line.NetWeightMg
		if net == 0 && !imitation {
			net = line.WeightMg // drafts saved before bags existed
		}
		pcs := int64(0)
		if imitation {
			pcs = line.Pieces
		}
		touch := line.stockTouch()
		ok, e := a.moveStockKnown(ctx, tenant(c), product.ID, &product, touch, -sign*net, -sign*pcs)
		if e != nil {
			return nil, e
		}
		if !ok {
			return nil, businessError(fmt.Sprintf("Insufficient stock for %s%s", product.Name, touchAt(touch)))
		}
		after, e := a.getRecord(ctx, tenant(c), "products", product.ID)
		if e != nil {
			return nil, e
		}
		if e = a.auditChange(ctx, c, "stock moved", "products", product.ID, r.Code+label+product.Code, product, after); e != nil {
			return nil, e
		}
		if line.RackID != "" {
			// A rack deleted since the invoice was issued has nothing to put back, unless it is a box this invoice sold.
			rack, missing := a.getRecord(ctx, tenant(c), "racks", line.RackID)
			if missing != nil && dir < 0 {
				rack, missing = a.reviveBox(ctx, c, line.RackID, r)
			}
			if dir > 0 || missing == nil {
				// The rack moves what it counts: weight, pieces (the line's, on a precious metal too) or both.
				rackNet, rackPcs := net, line.Pieces
				if weight, pieces := rackHolds(rack, imitation); missing == nil {
					if !weight {
						rackNet = 0
					}
					if !pieces {
						rackPcs = 0
					}
				}
				move, movePcs := -sign*rackNet, -sign*rackPcs
				held := heldOn(rack, product.ID, touch)
				// Reversing weight that has since left the rack (auto-removed, shifted): take what is still there.
				if dir < 0 && (move < 0 || movePcs < 0) {
					if move < 0 {
						move = -min(rackNet, held.WeightMg)
					}
					if movePcs < 0 {
						movePcs = -min(rackPcs, held.Pieces)
					}
				}
				// A precious metal's pieces are the rack's own count: a bill takes no more than the rack holds.
				if !imitation && movePcs < 0 {
					movePcs = -min(-movePcs, held.Pieces)
				}
				if move != 0 || movePcs != 0 {
					if _, e = a.moveRack(ctx, c, line.RackID, product.ID, touch, move, movePcs, r.Code+label+product.Code); e != nil {
						return nil, e
					}
				}
			}
		}
		// Stock left: a line without a rack, or a reversal that found less on its rack, trims the racks.
		if sign > 0 {
			if e = a.trimRacks(ctx, c, after, touch, r.Code+label+product.Code); e != nil {
				return nil, e
			}
		}
	}
	// A box the bill emptied is sold whole, and goes.
	if dir > 0 && sign > 0 {
		if e = a.sellBoxes(ctx, c, r); e != nil {
			return nil, e
		}
	}
	if r.Kind == "retail" { // its own table: no customer, so no balance; what it still owes stays on the bill
		return nil, nil
	}
	return a.postBalance(ctx, c, r.CustomerID, r.Code+label+strings.ReplaceAll(typeOf(r.Type), "_", " "), r.Metal, sign*r.AmountPaise, sign*fine)
}

// unpostPayment reverses a payment before it is edited or deleted: its cash comes off the invoice,
// the party balance moves back, and the metal stock entry of its fine is reversed and deleted,
// which is returned for the search index.
func (a *App) unpostPayment(ctx context.Context, c *gin.Context, r Record) (*Record, error) {
	sign := map[string]int64{"received": 1, "paid": -1}[r.Direction]
	if r.InvoiceID != "" && r.AmountPaise > 0 {
		if inv, e := a.getRecord(ctx, tenant(c), "invoices", r.InvoiceID); e == nil {
			after := inv
			after.PaidPaise = max(inv.PaidPaise-r.AmountPaise, 0)
			after.Status = "issued"
			if after.PaidPaise > 0 {
				after.Status = "partial"
			}
			after.UpdatedAt = time.Now().UTC().Truncate(time.Millisecond)
			res, e := a.col("invoices").UpdateOne(ctx, bson.M{"_id": inv.ID, "tid": tenant(c), "paid": held(inv.PaidPaise)}, setFields(bson.M{"paid": after.PaidPaise, "status": after.Status, "u_at": after.UpdatedAt}))
			if e != nil {
				return nil, e
			}
			if res.ModifiedCount != 1 {
				return nil, businessError("Invoice changed; retry")
			}
			if e = a.auditChange(ctx, c, "payment removed", "invoices", inv.ID, r.Code+" · "+inv.Code, inv, after); e != nil {
				return nil, e
			}
		}
	}
	if _, e := a.postBalance(ctx, c, r.CustomerID, r.Code+" reversed · "+r.Direction+" "+payParts(r), r.Metal, sign*r.AmountPaise-sign*r.CutPaise, sign*(r.FineMg+r.CutFineMg)); e != nil {
		return nil, e
	}
	entry, e := a.findRecord(ctx, "commodities", bson.M{"tid": tenant(c), "pay_id": r.ID, "is_delete": bson.M{"$ne": true}})
	if errors.Is(e, docdb.ErrNoDocuments) {
		return nil, nil
	} else if e != nil {
		return nil, e
	}
	if e := a.moveMetal(ctx, tenant(c), entry.Metal, -signedMetal(entry)); e != nil {
		return nil, businessError("Reversing " + r.Code + " would put " + string(entry.Metal) + " metal stock below zero")
	}
	before := entry
	now := time.Now().UTC().Truncate(time.Millisecond)
	entry.IsDelete, entry.DeletedAt, entry.DeletedBy, entry.UpdatedAt = true, &now, actor(c).ID, now
	if _, e := a.col("commodities").UpdateOne(ctx, bson.M{"_id": entry.ID, "tid": tenant(c)}, bson.M{"$set": bson.M{"is_delete": true, "d_at": now, "d_by": actor(c).ID, "u_at": now}}); e != nil {
		return nil, e
	}
	return &entry, a.auditChange(ctx, c, "deleted commodities", "commodities", entry.ID, entry.Code+" · with "+r.Code, before, entry)
}

// addComment appends a note to an invoice or estimate; the document itself stays immutable.
func (a *App) addComment(c *gin.Context) {
	kind := c.Param("kind")
	if kind != "invoices" && kind != "estimates" {
		fail(c, 404, "Unsupported action")
		return
	}
	if !requireWrite(c, kind) {
		return
	}
	var in struct {
		Text string `json:"text"`
	}
	if c.ShouldBindJSON(&in) != nil || strings.TrimSpace(in.Text) == "" || len(in.Text) > 1000 {
		fail(c, 400, "Enter a comment of up to 1000 characters")
		return
	}
	comment := Comment{ID: uuid.NewString(), Text: strings.TrimSpace(in.Text), By: actor(c).Name, At: time.Now().UTC().Truncate(time.Millisecond)}
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		r, e := a.getRecord(ctx, tenant(c), kind, c.Param("id"))
		if e != nil {
			return e
		}
		res, e := a.col(kind).UpdateOne(ctx, bson.M{"_id": r.ID, "tid": tenant(c), "cmts.199": bson.M{"$exists": false}}, bson.M{"$push": bson.M{"cmts": comment}})
		if e != nil {
			return e
		}
		if res.ModifiedCount != 1 {
			return businessError("This document already has 200 comments")
		}
		after := r
		after.Comments = append(slices.Clone(r.Comments), comment)
		return a.auditChange(ctx, c, "commented", kind, r.ID, r.Code, r, after)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	ok(c, 201, "Comment added", comment)
}
