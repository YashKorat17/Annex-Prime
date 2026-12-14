package app

import (
	"context"
	"errors"
	"fmt"
	"log"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"annexprime/backend/internal/docdb"
	"annexprime/backend/internal/docdb/options"
)

// workTypes work out an entry from what was typed in. A company names its own templates (Company.WorkTemplates),
// each on one of these; the frontend's workTypes says which fields each form and table shows. Every type takes
// product rows (WorkItems, optional). "multi" (net weight × rate over many products) was one of them until
// 2026-11-14, when every template took many products: its works and templates are net weight × rate now (legacyType).
var workTypes = map[string]func(r *Record, step, gStep int64) error{"weight": weightWork, "piece": pieceWork, "both": bothWork, "diff": diffWork}

// legacyType names a work type of an earlier version by the one that works it out now.
func legacyType(t string) string {
	if t == "multi" {
		return "weight"
	}
	return t
}

// hasPieces: the types whose works keep rows of pieces × rate.
func hasPieces(t string) bool { return t == "piece" || t == "both" }

// workOpen says a work is unfinished: what it is paid on is not filled in yet. Net weight × rate: no net weight;
// pieces × rate: no pieces; both: either; difference + rate: no return weight. Such a work is given out and not
// back: it shows at the top of Works with the days it should take (workdue.go), and its amount counts only what
// is filled in. Mirrors the frontend's workOpen.
func workOpen(r Record) bool {
	var pieces int64
	for _, p := range r.PieceRows {
		pieces += p.Pieces
	}
	switch r.Type {
	case "weight":
		return r.NetMg == 0
	case "piece":
		return pieces == 0
	case "both":
		return r.NetMg == 0 || pieces == 0
	case "diff":
		return r.ReturnMg == 0
	}
	return false
}

// weighed checks weight and return weight.
func weighed(r *Record, need bool) error {
	if (need && r.WeightMg < 1) || r.WeightMg < 0 || r.WeightMg > maxWeight || r.ReturnMg < 0 || r.ReturnMg > maxWeight {
		return businessError("Enter a weight and return weight within the supported range")
	}
	return nil
}

// returned checks weight, return weight and net weight. Net weight is typed by the user; left out, the work is
// unfinished (workOpen). Return weight and net weight may exceed the given weight.
func returned(r *Record, need bool) error {
	if err := weighed(r, need); err != nil {
		return err
	}
	if r.NetMg < 0 || r.NetMg > maxWeight {
		return businessError("Enter a net weight within the supported range")
	}
	return nil
}

// rateMilliOf returns the rate in thousandths of a rupee (0.1 paisa), using milli when set or paise * 10.
func rateMilliOf(paise, milli int64) int64 {
	if milli != 0 {
		return milli
	}
	return paise * 10
}

// normalizeRate keeps paise synced to round(milli / 10) and clears milli when it is a whole paisa.
func normalizeRate(paise, milli *int64) {
	if *milli != 0 {
		*paise = (*milli + 5) / 10
		if *milli%10 == 0 {
			*milli = 0
		}
	}
}

// perGramMilli is a weight (mg) × a rate per gram in thousandths of a rupee, returning paise.
func perGramMilli(mg, rateMilli int64) (int64, error) {
	if rateMilli < 0 || rateMilli > maxMoney*10 {
		return 0, businessError("Rates are outside the supported range")
	}
	if rateMilli > 0 && float64(mg)*float64(rateMilli)/10000.0 > float64(maxMoney) {
		return 0, businessError("The amount is outside the supported range")
	}
	return (mg*rateMilli + 5000) / 10000, nil
}

// perPieceMilli is pieces × a rate per piece in thousandths of a rupee, returning paise.
func perPieceMilli(pieces, rateMilli int64) (int64, error) {
	if rateMilli < 0 || rateMilli > maxMoney*10 {
		return 0, businessError("Rates are outside the supported range")
	}
	if rateMilli > 0 && float64(pieces)*float64(rateMilli)/10.0 > float64(maxMoney) {
		return 0, businessError("The amount is outside the supported range")
	}
	return (pieces*rateMilli + 5) / 10, nil
}

// weightWork: net weight × rate. amount = net weight (rounded to gStep) × rate per gram; ₹0 until the net weight is in.
func weightWork(r *Record, _, gStep int64) (err error) {
	normalizeRate(&r.RatePaise, &r.RateMilli)
	if err = returned(r, true); err == nil {
		r.AmountPaise, err = perGramMilli(roundFine(r.NetMg, gStep), rateMilliOf(r.RatePaise, r.RateMilli))
	}
	return err
}

// pieceWork: pieces × rate. Weight, return and net are kept; amount = Σ pieces × rate per piece of its rows. A row
// may wait for its pieces (its name and rate typed when the work is given out): it comes to ₹0 until they are in.
func pieceWork(r *Record, _, _ int64) error {
	if err := returned(r, false); err != nil {
		return err
	}
	if len(r.PieceRows) > 50 {
		return businessError("Up to 50 rows of pieces × rate")
	}
	r.AmountPaise, r.RatePaise, r.RateMilli = 0, 0, 0
	for i := range r.PieceRows {
		p := &r.PieceRows[i]
		p.Name = titleWords(p.Name)
		normalizeRate(&p.RatePaise, &p.RateMilli)
		normalizeRate(&p.CustomerRate, &p.CustomerRateMilli)
		rm := rateMilliOf(p.RatePaise, p.RateMilli)
		if len(p.Name) > 80 || p.Pieces < 0 || p.Pieces > 1000000 || rm < 0 || rm > maxMoney*10 {
			return businessError("Each row takes 0–1,000,000 pieces and a rate in range")
		}
		amt, err := perPieceMilli(p.Pieces, rm)
		if err != nil {
			return businessError("Each row takes 0–1,000,000 pieces and a rate in range")
		}
		p.AmountPaise = amt
		if r.AmountPaise += p.AmountPaise; r.AmountPaise > maxMoney {
			return businessError("The amount is outside the supported range")
		}
	}
	return nil
}

// bothWork: pieces × rate and net weight × rate at once (Wax: the pieces made and the wax by weight).
// amount = Σ pieces × rate per piece of its rows + net weight (rounded to gStep) × rate per gram.
func bothWork(r *Record, step, gStep int64) error {
	if err := returned(r, true); err != nil {
		return err
	}
	normalizeRate(&r.RatePaise, &r.RateMilli)
	rate, rateM := r.RatePaise, r.RateMilli
	if err := pieceWork(r, step, gStep); err != nil { // pieceWork clears the rate: a piece work has none of its own
		return err
	}
	r.RatePaise, r.RateMilli = rate, rateM
	byWeight, err := perGramMilli(roundFine(r.NetMg, gStep), rateMilliOf(rate, rateM))
	if err != nil {
		return err
	}
	if r.AmountPaise += byWeight; r.AmountPaise > maxMoney {
		return businessError("The amount is outside the supported range")
	}
	return nil
}

// diffWork: difference + rate. fine = roundFine(weight − return weight, step) once return weight is entered (0 while open); amount = roundFine(weight, gStep) × rate per gram.
func diffWork(r *Record, step, gStep int64) (err error) {
	normalizeRate(&r.RatePaise, &r.RateMilli)
	if err = weighed(r, true); err != nil {
		return err
	}
	r.FineMg, r.NetMg = 0, 0
	if r.ReturnMg > 0 {
		r.FineMg = roundFine(r.WeightMg-r.ReturnMg, step)
	}
	r.AmountPaise, err = perGramMilli(roundFine(r.WeightMg, gStep), rateMilliOf(r.RatePaise, r.RateMilli))
	return err
}

// checkItems checks a work's product rows (optional on every type): each named, weighed and of a touch of 0–100%.
// A row may name a product the company has (ProductID) or only be typed by name.
func checkItems(r *Record) error {
	if len(r.WorkItems) > 100 {
		return businessError("Up to 100 products on a work")
	}
	var total int64
	for i := range r.WorkItems {
		p := &r.WorkItems[i]
		p.Name = titleWords(p.Name)
		p.Reason = strings.TrimSpace(p.Reason)
		if p.Name == "" || len(p.Name) > 80 || p.WeightMg < 1 || p.WeightMg > maxWeight || p.TouchBps < 0 || p.TouchBps > 10000 {
			return businessError("Each product needs a name, a weight and a touch of 0–100%")
		}
		if !p.HasReturn {
			p.ReturnMg = 0
			p.Reason = ""
		} else if p.ReturnMg < 0 || p.ReturnMg > maxWeight {
			return businessError("Each product return weight must be in the supported range")
		}
		if len(p.Reason) > 200 {
			return businessError("A product stock reason can be up to 200 characters")
		}
		if total += p.WeightMg; total > maxWeight {
			return businessError("The total weight is outside the supported range")
		}
	}
	return nil
}

// fillWorkItems names each product row after its product, which must be of the work's metal. A row whose
// product is gone keeps its name and loses the link, so an older work can still be edited.
func (a *App) fillWorkItems(ctx context.Context, tid string, r *Record) error {
	for i := range r.WorkItems {
		p := &r.WorkItems[i]
		if p.ProductID == "" {
			continue
		}
		product, e := a.getRecord(ctx, tid, "products", p.ProductID)
		if errors.Is(e, docdb.ErrNoDocuments) {
			p.ProductID = ""
			continue
		} else if e != nil {
			return e
		}
		if product.Metal != r.Metal {
			return businessError(product.Name + " is " + string(product.Metal) + "; this work is " + string(r.Metal))
		}
		p.Name = product.Name
	}
	if !slices.ContainsFunc(r.WorkItems, func(p WorkItem) bool { return p.ProductID != "" }) {
		r.RemoveStock = false
	}
	return nil
}

// workStock takes the weight of a work's products off their stock, each at its touch, when the work says so
// (RemoveStock), or puts it back (dir −1) before the work is edited or deleted. Racks follow, as with Adjust stock.
// A product deleted since has no stock to put back.
func (a *App) workStock(ctx context.Context, c *gin.Context, r Record, dir int64) error {
	if !r.RemoveStock {
		return nil
	}
	reason := "given out for work"
	if dir < 0 {
		reason = "work reversed"
	}
	for _, p := range r.WorkItems {
		if p.ProductID == "" || p.WeightMg == 0 {
			continue
		}
		takeMg := p.WeightMg
		itemReason := reason
		if p.HasReturn {
			// When a product-wise return weight is given, returnMg is the new remaining weight
			// and only the difference (given weight - return weight) adjusts product stock with an automatic reason.
			takeMg = p.WeightMg - p.ReturnMg
			if dir > 0 {
				itemReason = fmt.Sprintf("work difference (given %s, returned %s)", qtyLabel(p.WeightMg, 0), qtyLabel(p.ReturnMg, 0))
			}
		}
		if takeMg == 0 {
			continue
		}
		if !canWrite(actor(c).Role, "products") {
			return businessError("Your role cannot change product stock: untick Remove the weight from stock")
		}
		product, e := a.getRecord(ctx, tenant(c), "products", p.ProductID)
		if errors.Is(e, docdb.ErrNoDocuments) && dir < 0 {
			continue
		} else if e != nil {
			return e
		}
		if dir > 0 && takeMg > 0 {
			i := slices.IndexFunc(product.Stocks, func(s Stock) bool { return s.TouchBps == p.TouchBps })
			if i < 0 && p.TouchBps == 0 {
				return businessError("Enter the touch of " + product.Name + " to take it off stock")
			}
			if i < 0 || product.Stocks[i].WeightMg < takeMg {
				held := int64(0)
				if i >= 0 {
					held = product.Stocks[i].WeightMg
				}
				return businessError(fmt.Sprintf("Only %s of %s is in stock%s, less than the %s removed by this work", qtyLabel(held, 0), product.Name, touchAt(p.TouchBps), qtyLabel(takeMg, 0)))
			}
		}
		if _, e = a.changeStock(ctx, c, product, p.TouchBps, -dir*takeMg, 0, r.Code+" · "+itemReason); e != nil {
			return e
		}
	}
	return nil
}

// priceWork fills a work entry from its template's type; the API always works out net weight, fine and
// amount itself. Entries saved before templates name only their type ("weight").
func (a *App) priceWork(ctx context.Context, tid string, r *Record) error {
	var company Company
	if err := a.readCompany(ctx, tid, &company); err != nil {
		return err
	}
	if r.TemplateID != "" {
		i := slices.IndexFunc(company.WorkTemplates, func(t WorkTemplate) bool { return t.ID == r.TemplateID })
		if i < 0 {
			return businessError("This work template was removed; choose another")
		}
		r.Type = company.WorkTemplates[i].Type
	}
	r.Type = legacyType(r.Type)
	price, ok := workTypes[r.Type]
	if !ok {
		return businessError("Choose a work template")
	}
	if !hasPieces(r.Type) {
		r.PieceRows = nil
	}
	if r.Type != "diff" {
		r.FineMg = 0
	}
	// Product rows, on every type: products picked (stock may move) or typed by name (never).
	if err := a.fillWorkItems(ctx, tid, r); err != nil {
		return err
	}
	if err := checkItems(r); err != nil {
		return err
	}
	s := settingsOf(company)
	if err := price(r, fineStep(s, r.Metal), gramStep(s, r.Metal)); err != nil {
		return err
	}
	r.Open = workOpen(*r)
	return nil
}

// finishWork keeps a priced work's return date (DoneDate) and late notice (DueSent). An unfinished work has no return
// date. A finished one keeps the day typed (from the work's date to tomorrow, India's day), else, when it was saved
// unfinished before (before), today: the day it came back. Entered finished without one, it stays blank, as nobody
// knows how long it took. Finishing it, or moving its date, lets a late notice go out again.
func finishWork(r *Record, before *Record) error {
	if r.Open {
		r.DoneDate = ""
		if before != nil && before.Date != r.Date {
			r.DueSent = ""
		}
		return nil
	}
	r.DueSent = ""
	today := time.Now().In(istZone)
	if r.DoneDate == "" && before != nil && before.Open {
		r.DoneDate = today.Format(time.DateOnly)
	}
	if r.DoneDate == "" {
		return nil
	}
	if !validDay(r.DoneDate) || r.DoneDate < r.Date || r.DoneDate > today.AddDate(0, 0, 1).Format(time.DateOnly) {
		return businessError("The return date is from the work's date to today")
	}
	return nil
}

// postWork applies a work entry or a work payment to the employee's closing amount (and, on a difference + rate
// work, its difference weight in the work's metal), or reverses it (dir −1). As with customers, negative means
// we owe them: work adds to what we owe, a payment takes off it.
func (a *App) postWork(ctx context.Context, c *gin.Context, r Record, dir int64) (*PartyBalance, error) {
	label := " · "
	if dir < 0 {
		label = " reversed · "
	}
	var metal Metal
	var fineMg int64
	if r.Kind == "works" && r.Type == "diff" {
		metal, fineMg = r.Metal, dir*r.FineMg
	} else if r.Kind == "wages" && r.FineMg != 0 {
		metal, fineMg = r.Metal, -dir*r.FineMg
	}
	return a.postParty(ctx, c, "employees", r.CustomerID, r.Code+label+strings.ToLower(singular[r.Kind]), metal, map[string]int64{"works": -1, "wages": 1}[r.Kind]*dir*r.AmountPaise, fineMg)
}

// employeeTemplates keeps the templates an employee is linked to that the company has, once each.
func (a *App) employeeTemplates(ctx context.Context, tid string, ids []string) ([]string, error) {
	if len(ids) == 0 {
		return nil, nil
	}
	var company Company
	if err := a.readCompany(ctx, tid, &company); err != nil {
		return nil, err
	}
	out := []string{}
	for _, id := range ids {
		if !slices.Contains(out, id) && slices.ContainsFunc(company.WorkTemplates, func(t WorkTemplate) bool { return t.ID == id }) {
			out = append(out, id)
		}
	}
	return out, nil
}

// saveWorkTemplates replaces the company's work templates: PUT /company/work-templates {templates}.
// Whoever can enter works can name them. A removed template leaves its works as they are.
func (a *App) saveWorkTemplates(c *gin.Context) {
	if !requireWrite(c, "works") {
		return
	}
	var in struct {
		Templates []WorkTemplate `json:"templates"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid templates", err)
		return
	}
	if len(in.Templates) > 50 {
		fail(c, 400, "Up to 50 work templates")
		return
	}
	for i := range in.Templates {
		t := &in.Templates[i]
		t.Name = titleWords(t.Name)
		if len(t.Name) < 2 || len(t.Name) > 60 {
			fail(c, 400, "A template's name is 2–60 characters")
			return
		}
		if t.Type = legacyType(t.Type); workTypes[t.Type] == nil {
			fail(c, 400, "Choose a work type for "+t.Name)
			return
		}
		if t.Days < 0 || t.Days > 365 {
			fail(c, 400, "A template's days are 1–365 (blank: "+strconv.Itoa(defaultWorkDays)+")")
			return
		}
		if slices.ContainsFunc(in.Templates[:i], func(x WorkTemplate) bool { return strings.EqualFold(x.Name, t.Name) }) {
			fail(c, 400, "Two templates are named "+t.Name)
			return
		}
		if _, err := uuid.Parse(t.ID); err != nil {
			t.ID = uuid.NewString()
		}
	}
	var after Company
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		var before Company
		if e := a.readCompany(ctx, tenant(c), &before); e != nil {
			return e
		}
		after = before
		after.WorkTemplates = in.Templates
		// A process type on a template removed here loses the link (see process.go); products' steps keep theirs.
		after.ProcessTypes = slices.Clone(before.ProcessTypes)
		for i := range after.ProcessTypes {
			if t := &after.ProcessTypes[i]; !slices.ContainsFunc(in.Templates, func(w WorkTemplate) bool { return w.ID == t.TemplateID }) {
				t.TemplateID = ""
			}
		}
		set := bson.M{"w_tpl": in.Templates}
		if len(after.ProcessTypes) > 0 {
			set["prc_t"] = after.ProcessTypes
		}
		if _, e := a.db.Collection("companies").UpdateOne(ctx, bson.M{"_id": tenant(c)}, bson.M{"$set": set}); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "updated work templates", "companies", after.ID, after.Name, before, after)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	ok(c, 200, "Work templates saved", after)
}

// reconcileEmployeeWeights runs once at start-up to clear fine stored on unfinished diff works from an earlier
// version (where ReturnMg == 0 had stored the whole weight) and restore fineMg on work payments whose posted
// balance recorded a weight change before createRecord cleared the field.
func (a *App) reconcileEmployeeWeights(ctx context.Context) {
	const key = "employee-weights-reconciled-v1"
	if n, err := a.db.Collection("meta").CountDocuments(ctx, bson.M{"_id": key}); err != nil || n > 0 {
		return
	}
	var changed []Record
	tids := map[string]bool{}
	cur, err := a.col("works").Find(ctx, bson.M{"type": "diff", "is_delete": bson.M{"$ne": true}, "is_settle": bson.M{"$ne": true}})
	if err != nil {
		log.Printf("works: reconcile employee weights (works) failed: %v", err)
		return
	}
	var works []Record
	if err = cur.All(ctx, &works); err != nil {
		log.Printf("works: reconcile employee weights (works decode) failed: %v", err)
		return
	}
	for _, item := range works {
		if item.ReturnMg > 0 || item.FineMg == 0 {
			continue
		}
		var updated Record
		err := a.tx(ctx, func(tctx context.Context) error {
			w, e := a.getRecord(tctx, item.TenantID, "works", item.ID)
			if e != nil {
				if errors.Is(e, docdb.ErrNoDocuments) {
					return nil
				}
				return e
			}
			if w.Type != "diff" || w.ReturnMg > 0 || w.FineMg == 0 {
				return nil
			}
			oldFine := w.FineMg
			now := time.Now().UTC().Truncate(time.Millisecond)
			w.FineMg = 0
			if w.Balance != nil {
				b := *w.Balance
				b.AfterFineMg -= oldFine
				w.Balance = &b
			}
			w.UpdatedAt = now
			if e = a.saveRecord(tctx, w); e != nil {
				return e
			}
			if w.CustomerID != "" && w.Metal != "" {
				if _, e = a.col("employees").UpdateOne(tctx, bson.M{"_id": w.CustomerID, "tid": w.TenantID, "is_delete": bson.M{"$ne": true}, "is_settle": bson.M{"$ne": true}},
					bson.M{"$inc": bson.M{fineField("cl_", w.Metal): -oldFine}, "$set": bson.M{"u_at": now}}); e != nil {
					return e
				}
			}
			updated = w
			return nil
		})
		if err != nil {
			log.Printf("works: reconcile diff work %s failed: %v", item.ID, err)
			return
		}
		if updated.ID != "" {
			changed = append(changed, updated)
			tids[updated.TenantID] = true
		}
	}
	cur, err = a.col("wages").Find(ctx, bson.M{"is_delete": bson.M{"$ne": true}, "is_settle": bson.M{"$ne": true}})
	if err != nil {
		log.Printf("wages: reconcile employee weights (wages) failed: %v", err)
		return
	}
	var wages []Record
	if err = cur.All(ctx, &wages); err != nil {
		log.Printf("wages: reconcile employee weights (wages decode) failed: %v", err)
		return
	}
	for _, item := range wages {
		if item.FineMg != 0 || item.Balance == nil || item.Balance.BeforeFineMg == item.Balance.AfterFineMg {
			continue
		}
		var updated Record
		err := a.tx(ctx, func(tctx context.Context) error {
			w, e := a.getRecord(tctx, item.TenantID, "wages", item.ID)
			if e != nil {
				if errors.Is(e, docdb.ErrNoDocuments) {
					return nil
				}
				return e
			}
			if w.FineMg != 0 || w.Balance == nil || w.Balance.BeforeFineMg == w.Balance.AfterFineMg {
				return nil
			}
			w.FineMg = w.Balance.BeforeFineMg - w.Balance.AfterFineMg
			w.UpdatedAt = time.Now().UTC().Truncate(time.Millisecond)
			if e = a.saveRecord(tctx, w); e != nil {
				return e
			}
			updated = w
			return nil
		})
		if err != nil {
			log.Printf("wages: reconcile wage %s failed: %v", item.ID, err)
			return
		}
		if updated.ID != "" {
			changed = append(changed, updated)
			tids[updated.TenantID] = true
		}
	}
	if len(changed) > 0 {
		a.indexRecords(changed...)
		for tid := range tids {
			a.changed(tid, "records", "")
		}
		log.Printf("work: reconciled employee weights on %d works/wages", len(changed))
	}
	_, _ = a.db.Collection("meta").UpdateOne(ctx, bson.M{"_id": key}, bson.M{"$set": bson.M{"at": time.Now().UTC()}}, options.UpdateOne().SetUpsert(true))
}
