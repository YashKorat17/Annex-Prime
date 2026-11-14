package app

import (
	"context"
	"errors"
	"fmt"
	"slices"
	"strings"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
)

// workTypes work out an entry from what was typed in. A company names its own templates (Company.WorkTemplates),
// each on one of these; the frontend's workTypes says which fields each form and table shows.
var workTypes = map[string]func(r *Record) error{"weight": weightWork, "piece": pieceWork, "both": bothWork, "diff": diffWork, "multi": multiWork}

// hasPieces: the types whose works keep rows of pieces × rate.
func hasPieces(t string) bool { return t == "piece" || t == "both" }

// weighed checks weight and return weight.
func weighed(r *Record, need bool) error {
	if (need && r.WeightMg < 1) || r.WeightMg < 0 || r.WeightMg > maxWeight || r.ReturnMg < 0 || r.ReturnMg > r.WeightMg {
		return businessError("Enter a weight, and a return weight of no more than that")
	}
	return nil
}

// returned checks weight, return weight and net weight. Net weight is typed by the user: the return weight after
// what was taken off it, or the weight when nothing came back, so it is no more than that. The difference (what
// was taken off) is shown, not stored.
func returned(r *Record, need bool) error {
	if err := weighed(r, need); err != nil {
		return err
	}
	limit := r.WeightMg
	if r.ReturnMg > 0 {
		limit = r.ReturnMg
	}
	if r.NetMg < 0 || r.NetMg > limit || (need && r.NetMg < 1) {
		return businessError("Enter a net weight of no more than the return weight (the weight, when nothing came back)")
	}
	return nil
}

// perGram is a weight × a rate per gram, in paise.
func perGram(mg, rate int64) (int64, error) {
	if rate < 0 || rate > maxMoney {
		return 0, businessError("Rates are outside the supported range")
	}
	if rate > 0 && mg > maxMoney*1000/rate {
		return 0, businessError("The amount is outside the supported range")
	}
	return (mg*rate + 500) / 1000, nil
}

// weightWork: net weight × rate. amount = net weight (typed) × rate per gram.
func weightWork(r *Record) (err error) {
	if err = returned(r, true); err == nil {
		r.AmountPaise, err = perGram(r.NetMg, r.RatePaise)
	}
	return err
}

// pieceWork: pieces × rate. Weight, return and net are kept; amount = Σ pieces × rate per piece of its rows.
func pieceWork(r *Record) error {
	if err := returned(r, false); err != nil {
		return err
	}
	if len(r.PieceRows) < 1 || len(r.PieceRows) > 50 {
		return businessError("Add between 1 and 50 rows of pieces × rate")
	}
	r.AmountPaise, r.RatePaise = 0, 0
	for i := range r.PieceRows {
		p := &r.PieceRows[i]
		p.Name = titleWords(p.Name)
		if len(p.Name) > 80 || p.Pieces < 1 || p.Pieces > 1000000 || p.RatePaise < 0 || p.RatePaise > maxMoney || (p.RatePaise > 0 && p.Pieces > maxMoney/p.RatePaise) {
			return businessError("Each row needs 1–1,000,000 pieces and a rate in range")
		}
		p.AmountPaise = p.Pieces * p.RatePaise
		if r.AmountPaise += p.AmountPaise; r.AmountPaise > maxMoney {
			return businessError("The amount is outside the supported range")
		}
	}
	return nil
}

// bothWork: pieces × rate and net weight × rate at once (Wax: the pieces made and the wax by weight).
// amount = Σ pieces × rate per piece of its rows + net weight (typed) × rate per gram.
func bothWork(r *Record) error {
	if err := returned(r, true); err != nil {
		return err
	}
	rate := r.RatePaise
	if err := pieceWork(r); err != nil { // pieceWork clears the rate: a piece work has none of its own
		return err
	}
	r.RatePaise = rate
	byWeight, err := perGram(r.NetMg, rate)
	if err != nil {
		return err
	}
	if r.AmountPaise += byWeight; r.AmountPaise > maxMoney {
		return businessError("The amount is outside the supported range")
	}
	return nil
}

// diffWork: difference + rate. fine = weight − return weight; amount = weight × rate per gram.
func diffWork(r *Record) (err error) {
	if err = weighed(r, true); err != nil {
		return err
	}
	r.FineMg, r.NetMg = r.WeightMg-r.ReturnMg, 0
	r.AmountPaise, err = perGram(r.WeightMg, r.RatePaise)
	return err
}

// checkItems checks a work's product rows and returns their total weight. A multi-product work needs at least one;
// on the other types they are optional (the products the employee took).
func checkItems(r *Record, need bool) (int64, error) {
	if (need && len(r.WorkItems) < 1) || len(r.WorkItems) > 100 {
		return 0, businessError("Add between 1 and 100 products")
	}
	var total int64
	for i := range r.WorkItems {
		p := &r.WorkItems[i]
		p.Name = titleWords(p.Name)
		if p.Name == "" || len(p.Name) > 80 || p.WeightMg < 1 || p.WeightMg > maxWeight || p.TouchBps < 0 || p.TouchBps > 10000 {
			return 0, businessError("Each product needs a name, a weight and a touch of 0–100%")
		}
		if total += p.WeightMg; total > maxWeight {
			return 0, businessError("The total weight is outside the supported range")
		}
	}
	return total, nil
}

// multiWork: net weight × rate over several products. total weight = Σ product weights;
// net weight is typed as on weightWork; amount = net × rate per gram.
func multiWork(r *Record) (err error) {
	if r.WeightMg, err = checkItems(r, true); err != nil {
		return err
	}
	return weightWork(r)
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
		if errors.Is(e, mongo.ErrNoDocuments) {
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
		if !canWrite(actor(c).Role, "products") {
			return businessError("Your role cannot change product stock: untick Remove the weight from stock")
		}
		product, e := a.getRecord(ctx, tenant(c), "products", p.ProductID)
		if errors.Is(e, mongo.ErrNoDocuments) && dir < 0 {
			continue
		} else if e != nil {
			return e
		}
		if dir > 0 {
			i := slices.IndexFunc(product.Stocks, func(s Stock) bool { return s.TouchBps == p.TouchBps })
			if i < 0 && p.TouchBps == 0 {
				return businessError("Enter the touch of " + product.Name + " to take it off stock")
			}
			if i < 0 || product.Stocks[i].WeightMg < p.WeightMg {
				held := int64(0)
				if i >= 0 {
					held = product.Stocks[i].WeightMg
				}
				return businessError(fmt.Sprintf("Only %s of %s is in stock%s, less than the %s on this work", qtyLabel(held, 0), product.Name, touchAt(p.TouchBps), qtyLabel(p.WeightMg, 0)))
			}
		}
		if _, e = a.changeStock(ctx, c, product, p.TouchBps, -dir*p.WeightMg, 0, r.Code+" · "+reason); e != nil {
			return e
		}
	}
	return nil
}

// priceWork fills a work entry from its template's type; the API always works out net weight, fine and
// amount itself. Entries saved before templates name only their type ("weight").
func (a *App) priceWork(ctx context.Context, tid string, r *Record) error {
	if r.TemplateID != "" {
		var company Company
		if err := a.readCompany(ctx, tid, &company); err != nil {
			return err
		}
		i := slices.IndexFunc(company.WorkTemplates, func(t WorkTemplate) bool { return t.ID == r.TemplateID })
		if i < 0 {
			return businessError("This work template was removed; choose another")
		}
		r.Type = company.WorkTemplates[i].Type
	}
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
	// Product rows: the products of a multi-product work, optional on the others.
	if err := a.fillWorkItems(ctx, tid, r); err != nil {
		return err
	}
	if r.Type != "multi" {
		if _, err := checkItems(r, false); err != nil {
			return err
		}
	}
	return price(r)
}

// postWork applies a work entry or a work payment to the employee's closing amount, or reverses it (dir −1).
// As with customers, negative means we owe them: work adds to what we owe, a payment takes off it.
func (a *App) postWork(ctx context.Context, c *gin.Context, r Record, dir int64) (*PartyBalance, error) {
	label := " · "
	if dir < 0 {
		label = " reversed · "
	}
	return a.postParty(ctx, c, "employees", r.CustomerID, r.Code+label+strings.ToLower(singular[r.Kind]), "", map[string]int64{"works": -1, "wages": 1}[r.Kind]*dir*r.AmountPaise, 0)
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
		if _, ok := workTypes[t.Type]; !ok {
			fail(c, 400, "Choose a work type for "+t.Name)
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
