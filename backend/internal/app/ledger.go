package app

import (
	"cmp"
	"context"
	"errors"
	"fmt"
	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"slices"
	"strings"
	"time"
)

// invoiceSign is +1 when the party owes us more and stock leaves us, −1 for the reverse.
var invoiceSign = map[string]int64{"sales": 1, "retail": 1, "purchase": -1, "sales_return": -1, "purchase_return": 1}

// fineByMetal splits a fine weight into the gold and silver balances.
func fineByMetal(metal Metal, mg int64) (gold, silver int64) {
	if metal == "Silver" {
		return 0, mg
	}
	return mg, 0
}

// postBalance moves a customer's closing amount and fine; see postParty.
func (a *App) postBalance(ctx context.Context, c *gin.Context, customerID, detail string, metal Metal, paise, goldMg, silverMg int64) (*PartyBalance, error) {
	return a.postParty(ctx, c, "customers", customerID, detail, metal, paise, goldMg, silverMg)
}

// postParty moves a party's closing amount and fine (positive = they owe us), audits the change
// and returns the balance before and after it, with the fine in the document's metal.
func (a *App) postParty(ctx context.Context, c *gin.Context, kind, customerID, detail string, metal Metal, paise, goldMg, silverMg int64) (*PartyBalance, error) {
	before, e := a.getRecord(ctx, tenant(c), kind, customerID)
	if e != nil {
		return nil, businessError("The " + strings.ToLower(singular[kind]) + " for this entry is unavailable")
	}
	after := before
	after.ClosingPaise += paise
	after.ClosingFineGoldMg += goldMg
	after.ClosingFineSilverMg += silverMg
	if abs(after.ClosingPaise) > maxMoney || abs(after.ClosingFineGoldMg) > maxWeight || abs(after.ClosingFineSilverMg) > maxWeight {
		return nil, businessError("The customer balance would be outside the supported range")
	}
	after.UpdatedAt = time.Now().UTC().Truncate(time.Millisecond)
	if _, e = a.db.Collection("records").UpdateOne(ctx, bson.M{"_id": customerID, "tid": tenant(c)}, bson.M{"$inc": bson.M{"cl_amt": paise, "cl_fg": goldMg, "cl_fs": silverMg}, "$set": bson.M{"u_at": after.UpdatedAt}}); e != nil {
		return nil, e
	}
	fine := func(r Record) int64 {
		if metal == "Silver" {
			return r.ClosingFineSilverMg
		}
		return r.ClosingFineGoldMg
	}
	return &PartyBalance{before.ClosingPaise, fine(before), after.ClosingPaise, fine(after)}, a.auditChange(ctx, c, "balance posted", kind, customerID, detail, before, after)
}

// moveStock adds (delta > 0) or removes weight at one touch of a product; false means not enough stock.
func (a *App) moveStock(ctx context.Context, tid, productID string, touchBps, delta int64) (bool, error) {
	col := a.db.Collection("records")
	base := bson.M{"_id": productID, "tid": tid, "kind": "products", "is_delete": bson.M{"$ne": true}}
	changedAt := time.Now().UTC().Truncate(time.Millisecond)
	if delta < 0 {
		filter := bson.M{"stk": bson.M{"$elemMatch": bson.M{"touch": touchBps, "wt": bson.M{"$gte": -delta}}}}
		for k, v := range base {
			filter[k] = v
		}
		res, e := col.UpdateOne(ctx, filter, bson.M{"$inc": bson.M{"stk.$.wt": delta}, "$set": bson.M{"u_at": changedAt}})
		if e != nil || res.ModifiedCount != 1 {
			return false, e
		}
		return true, a.dropEmptyStock(ctx, tid, productID)
	}
	filter := bson.M{"stk.touch": touchBps}
	for k, v := range base {
		filter[k] = v
	}
	res, e := col.UpdateOne(ctx, filter, bson.M{"$inc": bson.M{"stk.$.wt": delta}, "$set": bson.M{"u_at": changedAt, "stk.$.at": changedAt}})
	if e != nil || res.ModifiedCount == 1 {
		return e == nil, e
	}
	filter = bson.M{"stk.touch": bson.M{"$ne": touchBps}}
	for k, v := range base {
		filter[k] = v
	}
	res, e = col.UpdateOne(ctx, filter, bson.M{"$push": bson.M{"stk": bson.M{"$each": bson.A{Stock{TouchBps: touchBps, WeightMg: delta, AddedAt: changedAt}}, "$sort": bson.M{"touch": 1}}}, "$set": bson.M{"u_at": changedAt}})
	return e == nil && res.ModifiedCount == 1, e
}

// changeStock moves a product's stock at one touch by hand (Adjust stock, the product form) and keeps
// the reason. Racks follow when stock falls below what they hold.
func (a *App) changeStock(ctx context.Context, c *gin.Context, r Record, touchBps, delta int64, reason string) (Record, error) {
	i := slices.IndexFunc(r.Stocks, func(s Stock) bool { return s.TouchBps == touchBps })
	current := int64(0)
	if i >= 0 {
		current = r.Stocks[i].WeightMg
	} else if len(r.Stocks) >= 100 {
		return r, businessError("A product can hold up to 100 touches")
	}
	if current+delta < 0 || current+delta > maxWeight {
		return r, businessError("Adjustment would put stock below zero or outside the supported range")
	}
	if ok, e := a.moveStock(ctx, tenant(c), r.ID, touchBps, delta); e != nil || !ok {
		return r, cmp.Or(e, error(businessError("Stock changed while saving; retry")))
	}
	after, e := a.getRecord(ctx, tenant(c), "products", r.ID)
	if e != nil {
		return r, e
	}
	detail := fmt.Sprintf("%s: %+.3f g at %s touch · %s", r.Code, float64(delta)/1000, touchLabel(touchBps), reason)
	if e = a.trimRacks(ctx, c, after, touchBps, detail); e != nil {
		return r, e
	}
	return after, a.auditChange(ctx, c, "adjusted stock", "products", r.ID, detail, r, after)
}

// rackLine is one rack's weight of a product at one touch.
type rackLine struct {
	rackID   string
	weightMg int64
}

// rackLines lists the racks holding a product at one touch, heaviest first, with their total.
func (a *App) rackLines(ctx context.Context, tid, productID string, touchBps int64) ([]rackLine, int64, error) {
	cur, e := a.db.Collection("records").Find(ctx, bson.M{"tid": tid, "kind": "racks", "is_delete": bson.M{"$ne": true}, "r_items": bson.M{"$elemMatch": bson.M{"pro_id": productID, "touch": touchBps}}})
	if e != nil {
		return nil, 0, e
	}
	var racks []Record
	if e = cur.All(ctx, &racks); e != nil {
		return nil, 0, e
	}
	lines, total := []rackLine{}, int64(0)
	for _, r := range racks {
		for _, i := range r.RackItems {
			if i.ProductID == productID && i.TouchBps == touchBps {
				lines = append(lines, rackLine{r.ID, i.WeightMg})
				total += i.WeightMg
			}
		}
	}
	slices.SortFunc(lines, func(x, y rackLine) int { return cmp.Compare(y.weightMg, x.weightMg) })
	return lines, total, nil
}

// heldOn is what a rack holds of a product at one touch.
func heldOn(rack Record, productID string, touchBps int64) int64 {
	if i := slices.IndexFunc(rack.RackItems, func(x RackItem) bool { return x.ProductID == productID && x.TouchBps == touchBps }); i >= 0 {
		return rack.RackItems[i].WeightMg
	}
	return 0
}

// stockAt is what a product holds at one touch.
func stockAt(p Record, touchBps int64) int64 {
	if i := slices.IndexFunc(p.Stocks, func(s Stock) bool { return s.TouchBps == touchBps }); i >= 0 {
		return p.Stocks[i].WeightMg
	}
	return 0
}

// trimRacks keeps racks from holding more of a product than its stock at that touch: when stock has
// fallen below what they hold, the difference comes off them, the heaviest line first.
func (a *App) trimRacks(ctx context.Context, c *gin.Context, p Record, touchBps int64, detail string) error {
	lines, held, e := a.rackLines(ctx, tenant(c), p.ID, touchBps)
	if e != nil {
		return e
	}
	over := held - stockAt(p, touchBps)
	for _, l := range lines {
		if over <= 0 {
			break
		}
		take := min(over, l.weightMg)
		if _, e = a.moveRack(ctx, c, l.rackID, p.ID, touchBps, -take, detail); e != nil {
			return e
		}
		over -= take
	}
	return nil
}

// checkPlaced refuses to place weight on a rack, without adding it to stock, beyond what racks leave free.
func (a *App) checkPlaced(ctx context.Context, tid string, p Record, touchBps, delta int64) error {
	_, held, e := a.rackLines(ctx, tid, p.ID, touchBps)
	if e != nil {
		return e
	}
	if free := stockAt(p, touchBps) - held; delta > 0 && delta > free {
		return businessError(fmt.Sprintf("Only %.3f g of %s at %s touch is off the racks; add the rest as new stock", float64(max(free, 0))/1000, p.Name, touchLabel(touchBps)))
	}
	return nil
}

// postRack moves product stock by what a rack's new lines changed: weight added comes into stock and
// weight removed leaves it, also when a line changes product or touch. keepStock only records what
// sits on the rack, which is how stock already in hand gets placed.
func (a *App) postRack(ctx context.Context, c *gin.Context, before []RackItem, r Record, keepStock bool) error {
	type line struct {
		productID string
		touchBps  int64
	}
	deltas := map[line]int64{}
	for _, i := range before {
		deltas[line{i.ProductID, i.TouchBps}] -= i.WeightMg
	}
	for _, i := range r.RackItems {
		deltas[line{i.ProductID, i.TouchBps}] += i.WeightMg
	}
	for l, delta := range deltas {
		if delta == 0 {
			continue
		}
		p, e := a.getRecord(ctx, tenant(c), "products", l.productID)
		if e != nil {
			return businessError("A product on this rack is unavailable")
		}
		if keepStock {
			if e = a.checkPlaced(ctx, tenant(c), p, l.touchBps, delta); e != nil {
				return e
			}
			continue
		}
		ok, e := a.moveStock(ctx, tenant(c), p.ID, l.touchBps, delta)
		if e != nil {
			return e
		}
		if !ok {
			return businessError(fmt.Sprintf("%s holds %.3f g at %s touch, less than the %.3f g coming off this rack; correct the product's stock first", p.Name, float64(stockAt(p, l.touchBps))/1000, touchLabel(l.touchBps), float64(-delta)/1000))
		}
		after, e := a.getRecord(ctx, tenant(c), "products", p.ID)
		if e != nil {
			return e
		}
		detail := fmt.Sprintf("%s: %+.3f g at %s touch · rack %s edited", p.Code, float64(delta)/1000, touchLabel(l.touchBps), r.Name)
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
	}{{r.AmountPaise > 0, "cash"}, {r.FineMg > 0, "fine"}, {r.CutFineMg > 0, "fine cut"}} {
		if p.on {
			parts = append(parts, p.name)
		}
	}
	return strings.Join(parts, ", ")
}

var payMethods = []string{"Cash", "Bank transfer", "UPI", "Card", "Cheque"}

// sumPayment checks a payment's rows and totals them: cash amount and its methods, fine, and fine
// cut fine and amount (each row's fine × rate per gram). Requests without rows (older clients) send
// one total of each, which become rows.
func sumPayment(r *Record) error {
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
			if p.AmountPaise < 1 || p.AmountPaise > maxMoney || !slices.Contains(payMethods, p.Method) {
				return businessError("Each cash row needs an amount and a method")
			}
			p.FineMg, p.RatePaise = 0, 0
			r.AmountPaise += p.AmountPaise
			if !slices.Contains(methods, p.Method) {
				methods = append(methods, p.Method)
			}
		case "fine":
			if p.FineMg < 1 || p.FineMg > maxWeight {
				return businessError("Each fine row needs a fine weight")
			}
			p.AmountPaise, p.Method, p.RatePaise = 0, "", 0
			r.FineMg += p.FineMg
		case "cut":
			if p.FineMg < 1 || p.FineMg > maxWeight || p.RatePaise < 1 || p.RatePaise > maxMoney*1000/p.FineMg {
				return businessError("Each fine cut row needs a fine weight and a rate per gram")
			}
			p.Method, p.AmountPaise = "", (p.FineMg*p.RatePaise+500)/1000
			r.CutFineMg += p.FineMg
			r.CutPaise += p.AmountPaise
			rates = append(rates, p.RatePaise)
		default:
			return businessError("Choose cash, fine or fine cut for each row")
		}
	}
	if r.AmountPaise > maxMoney || r.CutPaise > maxMoney || r.FineMg > maxWeight || r.CutFineMg > maxWeight {
		return businessError("Cash, fine and fine cut totals are outside the supported range")
	}
	if e := checkCounter(r); e != nil {
		return e
	}
	r.Method = strings.Join(methods, ", ")
	// The payment shows one rate when every fine cut uses it.
	if len(rates) > 0 && !slices.ContainsFunc(rates, func(v int64) bool { return v != rates[0] }) {
		r.RatePaise = rates[0]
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
	if e := sumPayment(r); e != nil {
		return nil, e
	}
	if r.InvoiceID != "" {
		if e := a.allocatePayment(ctx, c, r); e != nil {
			return nil, e
		}
	}
	gold, silver := fineByMetal(r.Metal, -sign*(r.FineMg+r.CutFineMg))
	balance, e := a.postBalance(ctx, c, r.CustomerID, r.Code+" · "+r.Direction+" "+payParts(*r), r.Metal, -sign*r.AmountPaise+sign*r.CutPaise, gold, silver)
	if r.Balance = balance; e != nil || r.FineMg == 0 {
		return nil, e
	}
	entry := Record{ID: uuid.NewString(), TenantID: r.TenantID, Kind: "commodities", Metal: r.Metal, WeightMg: r.FineMg, PaymentID: r.ID, CustomerID: r.CustomerID, CustomerName: r.CustomerName, Date: r.Date, Status: "active", CreatedAt: r.CreatedAt, UpdatedAt: r.CreatedAt}
	entry.Code = "COM-" + strings.ToUpper(entry.ID[:8])
	entry.Direction, entry.Name = "in", titleWords("Fine Received From "+r.CustomerName)
	if r.Direction == "paid" {
		entry.Direction, entry.Name = "out", titleWords("Fine Paid To "+r.CustomerName)
	}
	if e := a.moveMetal(ctx, r.TenantID, r.Metal, signedMetal(entry)); e != nil {
		return nil, e
	}
	if _, e := a.db.Collection("records").InsertOne(ctx, entry); e != nil {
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
	cur, err := a.db.Collection("records").Find(ctx, bson.M{"tid": tid, "kind": "commodities", "c": metal, "date": bson.M{"$lte": date}, "is_delete": bson.M{"$ne": true}})
	if err != nil {
		return 0, err
	}
	var rows []Record
	if err = cur.All(ctx, &rows); err != nil {
		return 0, err
	}
	var mg int64
	for _, r := range rows {
		mg += signedMetal(r)
	}
	return mg, nil
}

// moveMetal changes the company's gold or silver stock; it never lets the balance go below zero.
func (a *App) moveMetal(ctx context.Context, tid string, metal Metal, delta int64) error {
	field := map[Metal]string{"Gold": "fg", "Silver": "fs"}[metal]
	if field == "" {
		return businessError("Select Gold or Silver")
	}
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
	res, e := a.db.Collection("records").UpdateOne(ctx, bson.M{"_id": inv.ID, "tid": tenant(c), "paid": inv.PaidPaise}, bson.M{"$set": bson.M{"paid": paid, "status": status, "u_at": changedAt}})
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
	return a.applyInvoice(ctx, c, r, 1)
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
	var gold, silver int64
	for _, line := range r.Lines {
		net := line.NetWeightMg
		if net == 0 {
			net = line.WeightMg // drafts saved before bags existed
		}
		product, e := a.getRecord(ctx, tenant(c), "products", line.ProductID)
		if e != nil {
			return nil, businessError("A product on this invoice is unavailable: " + line.Description)
		}
		touch := line.stockTouch()
		ok, e := a.moveStock(ctx, tenant(c), product.ID, touch, -sign*net)
		if e != nil {
			return nil, e
		}
		if !ok {
			return nil, businessError(fmt.Sprintf("Insufficient stock for %s at %s touch", line.Description, touchLabel(touch)))
		}
		after, e := a.getRecord(ctx, tenant(c), "products", product.ID)
		if e != nil {
			return nil, e
		}
		if e = a.auditChange(ctx, c, "stock moved", "products", product.ID, r.Code+label+product.Code, product, after); e != nil {
			return nil, e
		}
		if line.RackID != "" {
			// A rack deleted since the invoice was issued has nothing to put back.
			if rack, missing := a.getRecord(ctx, tenant(c), "racks", line.RackID); dir > 0 || missing == nil {
				move := -sign * net
				// Reversing weight that has since left the rack (auto-removed, shifted): take what is still there.
				if dir < 0 && move < 0 {
					move = -min(net, heldOn(rack, product.ID, touch))
				}
				if move != 0 {
					if _, e = a.moveRack(ctx, c, line.RackID, product.ID, touch, move, r.Code+label+product.Code); e != nil {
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
		g, s := fineByMetal(line.Metal, line.FineMg)
		gold, silver = gold+g, silver+s
	}
	return a.postBalance(ctx, c, r.CustomerID, r.Code+label+strings.ReplaceAll(typeOf(r.Type), "_", " "), r.Metal, sign*r.AmountPaise, sign*gold, sign*silver)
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
			res, e := a.db.Collection("records").UpdateOne(ctx, bson.M{"_id": inv.ID, "tid": tenant(c), "paid": inv.PaidPaise}, bson.M{"$set": bson.M{"paid": after.PaidPaise, "status": after.Status, "u_at": after.UpdatedAt}})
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
	gold, silver := fineByMetal(r.Metal, sign*(r.FineMg+r.CutFineMg))
	if _, e := a.postBalance(ctx, c, r.CustomerID, r.Code+" reversed · "+r.Direction+" "+payParts(r), r.Metal, sign*r.AmountPaise-sign*r.CutPaise, gold, silver); e != nil {
		return nil, e
	}
	var entry Record
	if e := a.db.Collection("records").FindOne(ctx, bson.M{"tid": tenant(c), "kind": "commodities", "pay_id": r.ID, "is_delete": bson.M{"$ne": true}}).Decode(&entry); errors.Is(e, mongo.ErrNoDocuments) {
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
	if _, e := a.db.Collection("records").UpdateOne(ctx, bson.M{"_id": entry.ID, "tid": tenant(c)}, bson.M{"$set": bson.M{"is_delete": true, "d_at": now, "d_by": actor(c).ID, "u_at": now}}); e != nil {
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
		res, e := a.db.Collection("records").UpdateOne(ctx, bson.M{"_id": r.ID, "tid": tenant(c), "cmts.199": bson.M{"$exists": false}}, bson.M{"$push": bson.M{"cmts": comment}})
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
