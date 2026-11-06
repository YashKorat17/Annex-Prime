package app

import (
	"context"
	"slices"
	"strings"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
)

// workTypes work out an entry from what was typed in. A company names its own templates (Company.WorkTemplates),
// each on one of these; the frontend's workTypes says which fields each form and table shows. The first four are
// AnnexPrime's own; the rest are the works of Annex Enterprise, with its fields and billing.
var workTypes = map[string]func(r *Record) error{
	"weight": weightWork, "piece": pieceWork, "diff": diffWork, "multi": multiWork,
	"wax": waxWork, "diamond": diamondWork, "filing": filingWork, "tree": treeWork, "melting": meltingWork,
	"goldplating": platingWork, "solder": solderWork, "nachak": nachakWork, "other": otherWork,
}

// workModes are the ways the types that have a choice bill: the first is the default.
var workModes = map[string][]string{"wax": {"dies", "weight"}, "solder": {"weight", "piece", "point"}, "nachak": {"kg", "piece"}, "other": {"qty", "piece", "taka"}}

// workKeeps are the figures each type holds besides date, name, rate, amount and comment. priceWork clears the
// rest, so a work moved to another type keeps nothing of the old one.
var workKeeps = map[string][]string{
	"weight":      {"weight", "return", "net"},
	"piece":       {"weight", "return", "net", "rows"},
	"diff":        {"weight", "return", "fine"},
	"multi":       {"weight", "return", "net", "items"},
	"wax":         {"weight", "rows", "waxRate", "mode"},
	"diamond":     {"pieces", "rows", "qty", "returnQty"},
	"filing":      {"weight", "return", "pieces", "returnPieces"},
	"tree":        {"pieces"},
	"melting":     {"weight"},
	"goldplating": {"weight", "return", "plating"},
	"solder":      {"weight", "return", "net", "pieces", "points", "mode"},
	"nachak":      {"weight", "return", "net", "pieces", "mode"},
	"other":       {"qty", "unit", "pieces", "perPiece", "mode"},
}

// keepWorkFields clears what the work's type does not hold and gives a type with modes a valid one.
func keepWorkFields(r *Record) {
	keep := workKeeps[r.Type]
	for field, clear := range map[string]func(){
		"weight": func() { r.WeightMg = 0 }, "return": func() { r.ReturnMg = 0 }, "net": func() { r.NetMg = 0 }, "fine": func() { r.FineMg = 0 },
		"rows": func() { r.PieceRows = nil }, "items": func() { r.WorkItems = nil }, "pieces": func() { r.Pieces = 0 }, "returnPieces": func() { r.ReturnPieces = 0 },
		"qty": func() { r.Qty = 0 }, "returnQty": func() { r.ReturnQty = 0 }, "points": func() { r.Points = 0 }, "perPiece": func() { r.PerPiece = 0 },
		"unit": func() { r.Unit = "" }, "plating": func() { r.Plating = "" }, "waxRate": func() { r.WaxRatePaise = 0 }, "mode": func() { r.Mode = "" },
	} {
		if !slices.Contains(keep, field) {
			clear()
		}
	}
	if modes := workModes[r.Type]; modes != nil && !slices.Contains(modes, r.Mode) {
		r.Mode = modes[0]
	}
}

// counted checks the counts a work holds: weights, pieces, quantities (thousandths), points and the wax price.
func counted(r *Record) error {
	if r.WeightMg < 0 || r.WeightMg > maxWeight || r.ReturnMg < 0 || r.ReturnMg > maxWeight || r.NetMg < 0 || r.NetMg > maxWeight {
		return businessError("Weights are outside the supported range")
	}
	for _, n := range []int64{r.Pieces, r.ReturnPieces, r.Points, r.PerPiece} {
		if n < 0 || n > 10000000 {
			return businessError("Pieces, points and taka per piece are 0–10,000,000")
		}
	}
	if r.Qty < 0 || r.Qty > 10000000000 || r.ReturnQty < 0 || r.ReturnQty > 10000000000 {
		return businessError("Quantities are 0–10,000,000")
	}
	if r.WaxRatePaise < 0 || r.WaxRatePaise > maxMoney {
		return businessError("Rates are outside the supported range")
	}
	r.Unit, r.Plating = strings.Join(strings.Fields(r.Unit), " "), strings.Join(strings.Fields(r.Plating), " ")
	if len(r.Unit) > 20 || len(r.Plating) > 40 {
		return businessError("The unit is up to 20 characters and the plating up to 40")
	}
	return nil
}

// times is a count × a rate, in paise, rounded; per is what the count is counted in: 1 for whole numbers, 1,000
// for thousandths or milligrams by the gram, 1,000,000 for milligrams by the kilogram.
func times(n, rate, per int64) (int64, error) {
	if rate < 0 || rate > maxMoney {
		return 0, businessError("Rates are outside the supported range")
	}
	if n < 0 || (rate > 0 && n > maxMoney*per/rate) {
		return 0, businessError("The amount is outside the supported range")
	}
	return (n*rate + per/2) / per, nil
}

// rowAmounts checks rows of pieces × rate (a pieces work's pieces, a wax work's dies) and totals them. A die's
// number is kept as typed; a piece's name takes capitals.
func rowAmounts(rows []WorkPiece, what string, title bool) (int64, error) {
	if len(rows) < 1 || len(rows) > 50 {
		return 0, businessError("Add between 1 and 50 rows of " + what)
	}
	var sum int64
	for i := range rows {
		p := &rows[i]
		if title {
			p.Name = titleWords(p.Name)
		} else {
			p.Name = strings.Join(strings.Fields(p.Name), " ")
		}
		if len(p.Name) > 80 || p.Pieces < 1 || p.Pieces > 1000000 || p.RatePaise < 0 || p.RatePaise > maxMoney || (p.RatePaise > 0 && p.Pieces > maxMoney/p.RatePaise) {
			return 0, businessError("Each row needs 1–1,000,000 pieces and a rate in range")
		}
		p.AmountPaise = p.Pieces * p.RatePaise
		if sum += p.AmountPaise; sum > maxMoney {
			return 0, businessError("The amount is outside the supported range")
		}
	}
	return sum, nil
}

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
	r.RatePaise = 0
	var err error
	r.AmountPaise, err = rowAmounts(r.PieceRows, "pieces × rate", true)
	return err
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

// multiWork: net weight × rate over several products. total weight = Σ product weights;
// net weight is typed as on weightWork; amount = net × rate per gram.
func multiWork(r *Record) error {
	if len(r.WorkItems) < 1 || len(r.WorkItems) > 100 {
		return businessError("Add between 1 and 100 products")
	}
	r.WeightMg = 0
	for i := range r.WorkItems {
		p := &r.WorkItems[i]
		p.Name = titleWords(p.Name)
		if p.Name == "" || len(p.Name) > 80 || p.WeightMg < 1 || p.WeightMg > maxWeight || p.TouchBps < 0 || p.TouchBps > 10000 {
			return businessError("Each product needs a name, a weight and a touch of 0–100%")
		}
		if r.WeightMg += p.WeightMg; r.WeightMg > maxWeight {
			return businessError("The total weight is outside the supported range")
		}
	}
	return weightWork(r)
}

// The works of Annex Enterprise. Weights given out and received back are WeightMg and ReturnMg; what is billed
// differs by type, as in Enterprise's Work.ComputeTotal.

// waxWork: wax. By dies, Σ each die's pieces × its rate; by weight, weight × rate per gram. The wax itself is
// charged on top, by weight × its price per gram.
func waxWork(r *Record) (err error) {
	var labour int64
	if r.Mode == "dies" {
		r.RatePaise = 0
		labour, err = rowAmounts(r.PieceRows, "dies (die, pieces, rate)", false)
	} else {
		r.PieceRows = nil
		if r.WeightMg < 1 {
			return businessError("Enter the wax weight")
		}
		labour, err = perGram(r.WeightMg, r.RatePaise)
	}
	if err != nil {
		return err
	}
	wax, err := perGram(r.WeightMg, r.WaxRatePaise)
	if err != nil {
		return err
	}
	if r.AmountPaise = labour + wax; r.AmountPaise > maxMoney {
		return businessError("The amount is outside the supported range")
	}
	return nil
}

// diamondWork: diamond sitting. Pieces given, the sizes set (size and pieces), ADs set and ADs returned;
// amount = ADs set × rate per AD.
func diamondWork(r *Record) (err error) {
	if len(r.PieceRows) > 50 {
		return businessError("Add up to 50 sizes")
	}
	for i := range r.PieceRows {
		p := &r.PieceRows[i]
		p.Name, p.RatePaise, p.AmountPaise = strings.Join(strings.Fields(p.Name), " "), 0, 0
		if p.Name == "" || len(p.Name) > 40 || p.Pieces < 0 || p.Pieces > 10000000 {
			return businessError("Each size needs a name and 0–10,000,000 pieces")
		}
	}
	if r.Qty < 1 {
		return businessError("Enter the total ADs set")
	}
	r.AmountPaise, err = times(r.Qty, r.RatePaise, 1000)
	return err
}

// filingWork: filing and buff. Weight and pieces given, weight and pieces returned; amount = pieces returned × rate.
func filingWork(r *Record) (err error) {
	if r.ReturnPieces < 1 {
		return businessError("Enter the pieces returned")
	}
	r.AmountPaise, err = times(r.ReturnPieces, r.RatePaise, 1)
	return err
}

// treeWork: trees made × price per tree.
func treeWork(r *Record) (err error) {
	if r.Pieces < 1 {
		return businessError("Enter the number of trees")
	}
	r.AmountPaise, err = times(r.Pieces, r.RatePaise, 1)
	return err
}

// meltingWork: weight melted × rate per gram.
func meltingWork(r *Record) (err error) {
	if r.WeightMg < 1 {
		return businessError("Enter the weight melted")
	}
	r.AmountPaise, err = perGram(r.WeightMg, r.RatePaise)
	return err
}

// platingWork: gold plating of a kind (Gold, Rose Gold, PVD…). Weight given and received; plating adds weight,
// so the difference is received − given. Amount = weight received × rate per gram.
func platingWork(r *Record) (err error) {
	if r.ReturnMg < 1 {
		return businessError("Enter the weight received")
	}
	r.AmountPaise, err = perGram(r.ReturnMg, r.RatePaise)
	return err
}

// solderWork: solder. Weight given and received, then billed by net weight, pieces or solder points × rate.
func solderWork(r *Record) (err error) {
	switch r.Mode {
	case "piece":
		if r.NetMg, r.Points = 0, 0; r.Pieces < 1 {
			return businessError("Enter the pieces")
		}
		r.AmountPaise, err = times(r.Pieces, r.RatePaise, 1)
	case "point":
		if r.NetMg, r.Pieces = 0, 0; r.Points < 1 {
			return businessError("Enter the solder points")
		}
		r.AmountPaise, err = times(r.Points, r.RatePaise, 1)
	default:
		if r.Pieces, r.Points = 0, 0; r.NetMg < 1 {
			return businessError("Enter the net weight")
		}
		r.AmountPaise, err = perGram(r.NetMg, r.RatePaise)
	}
	return err
}

// nachakWork: nachak cutting. Weight given and received, then billed by kilograms (NetMg, rate per kg) or
// pieces × rate.
func nachakWork(r *Record) (err error) {
	if r.Mode == "piece" {
		if r.NetMg = 0; r.Pieces < 1 {
			return businessError("Enter the pieces")
		}
		r.AmountPaise, err = times(r.Pieces, r.RatePaise, 1)
		return err
	}
	if r.Pieces = 0; r.NetMg < 1 {
		return businessError("Enter the kilograms")
	}
	r.AmountPaise, err = times(r.NetMg, r.RatePaise, 1000000)
	return err
}

// otherWork: any other work, named by the work's name. Billed by a quantity in its own unit × rate, pieces ×
// rate, or pieces × taka (kadi) per piece × rate.
func otherWork(r *Record) (err error) {
	switch r.Mode {
	case "piece", "taka":
		r.Qty, r.Unit = 0, ""
		if r.Pieces < 1 || (r.Mode == "taka" && r.PerPiece < 1) {
			return businessError(map[bool]string{false: "Enter the pieces", true: "Enter the pieces and the taka per piece"}[r.Mode == "taka"])
		}
		if r.Mode == "piece" {
			r.PerPiece = 0
			r.AmountPaise, err = times(r.Pieces, r.RatePaise, 1)
			return err
		}
		r.AmountPaise, err = times(r.Pieces*r.PerPiece, r.RatePaise, 1000)
	default:
		if r.Pieces, r.PerPiece = 0, 0; r.Qty < 1 {
			return businessError("Enter the quantity")
		}
		r.AmountPaise, err = times(r.Qty, r.RatePaise, 1000)
	}
	return err
}

// priceWork fills a work entry from its template's type; the API always works out net weight, fine and
// amount itself. Entries saved before templates name only their type ("weight").
func (a *App) priceWork(ctx context.Context, tid string, r *Record) error {
	if r.TemplateID != "" {
		var company Company
		if err := a.db.Collection("companies").FindOne(ctx, bson.M{"_id": tid}).Decode(&company); err != nil {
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
	keepWorkFields(r)
	if err := counted(r); err != nil {
		return err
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
	if err := a.db.Collection("companies").FindOne(ctx, bson.M{"_id": tid}).Decode(&company); err != nil {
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
		if e := a.db.Collection("companies").FindOne(ctx, bson.M{"_id": tenant(c)}).Decode(&before); e != nil {
			return e
		}
		after = before
		after.WorkTemplates = in.Templates
		if _, e := a.db.Collection("companies").UpdateOne(ctx, bson.M{"_id": tenant(c)}, bson.M{"$set": bson.M{"w_tpl": in.Templates}}); e != nil {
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
