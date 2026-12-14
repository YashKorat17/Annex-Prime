package app

import (
	"context"
	"fmt"
	"regexp"
	"slices"
	"strings"

	"go.mongodb.org/mongo-driver/v2/bson"
)

// A metal the company adds is named in letters, digits, spaces and hyphens: its name is a stored field
// name (cl_fx.Brass), so dots and dollar signs cannot be in it. Two letters at least, so it never reads
// as Gold's or Silver's stored code.
var metalNamePattern = regexp.MustCompile(`^[A-Za-z][A-Za-z0-9 -]{1,29}$`)

func validMetalName(name string) bool { return metalNamePattern.MatchString(name) }

// metalsOf is every metal the company works in, in its order. A company that never saved its metals
// works in Gold and Silver; once saved, the list is the company's, and Gold or Silver may be gone from it.
// Gold and Silver are always precious; a list saved before decimals per metal takes the company's.
func metalsOf(s Settings) []MetalSetting {
	if len(s.Metals) == 0 {
		return []MetalSetting{{Name: "Gold", Type: "precious", Unit: "g", Decimals: s.WeightDecimals}, {Name: "Silver", Type: "precious", Unit: "g", Decimals: s.WeightDecimals}}
	}
	out := slices.Clone(s.Metals)
	for i := range out {
		if out[i].Name == "Gold" || out[i].Name == "Silver" {
			out[i].Type = "precious"
		}
	}
	return out
}

// fineStep is the smallest fine a metal's bills, payments and balances keep, in milligrams: one of the last decimal
// Settings shows its weights to (3 decimals of a gram: 1 mg; 0 decimals of a gram: 1 g; 0 decimals of a kg: 1 kg).
// Weights as weighed (gross, bags, net, stock) stay to the milligram; only fine, which is owed, is rounded.
func fineStep(s Settings, m Metal) int64 {
	for _, x := range metalsOf(s) {
		if x.Name != string(m) {
			continue
		}
		step := int64(1000)
		if x.Unit == "kg" {
			step = 1000000
		}
		for range min(max(x.Decimals, 0), 3) {
			step /= 10
		}
		return step
	}
	return 1
}

// gramStep is the smallest gram weight shown for metal m at its Settings decimals (3 decimals: 1 mg; 2 decimals: 10 mg).
// Used where weights and rates stay in grams (retail, With Tax lines, and works), regardless of whether heavy bills use kg.
func gramStep(s Settings, m Metal) int64 {
	for _, x := range metalsOf(s) {
		if x.Name != string(m) {
			continue
		}
		step := int64(1000)
		for range min(max(x.Decimals, 0), 3) {
			step /= 10
		}
		return step
	}
	return 1
}

// roundFine rounds a fine to its metal's step (fineStep), half away from zero, so a minus row rounds as its plus row does.
func roundFine(mg, step int64) int64 {
	if step <= 1 {
		return mg
	}
	return halfAway(mg, step) * step
}

func knownMetal(s Settings, m Metal) bool {
	return slices.ContainsFunc(metalsOf(s), func(x MetalSetting) bool { return x.Name == string(m) })
}

// isImitation says a metal has no touch (Brass): its bills, stock and balances carry no fine.
func isImitation(s Settings, m Metal) bool {
	return slices.ContainsFunc(metalsOf(s), func(x MetalSetting) bool { return x.Name == string(m) && x.Type == "imitation" })
}

func (a *App) settingsFor(ctx context.Context, tid string) (Settings, error) {
	var company Company
	err := a.readCompany(ctx, tid, &company)
	return settingsOf(company), err
}

// checkMetal refuses a record of a metal the company does not work in, and holds it to its metal's
// rules (purityRules).
func (a *App) checkMetal(ctx context.Context, tid string, r *Record) error {
	if !slices.Contains(metalKinds, r.Kind) && r.Kind != "customers" {
		return nil
	}
	s, err := a.settingsFor(ctx, tid)
	if err != nil {
		return err
	}
	if r.Kind != "customers" && !knownMetal(s, r.Metal) {
		return businessError("Select a metal from Settings → Metal and weights")
	}
	if r.Kind == "customers" && (len(r.Metals) == 0 || slices.ContainsFunc(r.Metals, func(m Metal) bool { return !knownMetal(s, m) })) {
		return businessError("A customer is made in a metal from Settings → Metal and weights")
	}
	return purityRules(s, r)
}

// validTouch holds a touch to its metal: none (0) on an imitation metal, 0.01–100% on a precious one.
func validTouch(imitation bool, touch int64) bool {
	if imitation {
		return touch == 0
	}
	return touch >= 1 && touch <= 10000
}

// touchAt says where stock sits for messages: " at 91.6% touch", or nothing on an imitation metal.
func touchAt(touch int64) string {
	if touch == 0 {
		return ""
	}
	return " at " + touchLabel(touch) + " touch"
}

// qtyLabel is a weight with its pieces, when it has any: "12.500 g", "12.500 g · 4 pcs", or pieces alone: "4 pcs".
func qtyLabel(mg, pcs int64) string {
	if mg == 0 && pcs != 0 {
		return fmt.Sprintf("%d pcs", pcs)
	}
	s := fmt.Sprintf("%.3f g", float64(mg)/1000)
	if pcs != 0 {
		s += fmt.Sprintf(" · %d pcs", pcs)
	}
	return s
}

// purityRules holds a record to how its metal works. An imitation metal has no touch: a product keeps one
// stock line (weight and pieces) and no stock groups, wastage or purity; a payment takes cash only; and a
// customer has no fine in it. A precious metal's stock is weight at a touch, without pieces. A rack counts
// weight, pieces or both (rackRules), at a touch on a precious metal.
func purityRules(s Settings, r *Record) error {
	if r.Kind == "customers" || r.Kind == "employees" {
		for m := range r.OpeningFine {
			if isImitation(s, Metal(m)) {
				delete(r.OpeningFine, m)
			} else {
				r.OpeningFine[m] = roundFine(r.OpeningFine[m], fineStep(s, Metal(m))) // to the metal's decimals, as bills keep fine
			}
		}
		r.OpeningFineGoldMg, r.OpeningFineSilverMg = roundFine(r.OpeningFineGoldMg, fineStep(s, "Gold")), roundFine(r.OpeningFineSilverMg, fineStep(s, "Silver"))
		return nil
	}
	imitation := isImitation(s, r.Metal)
	switch r.Kind {
	case "products":
		if imitation {
			if len(r.StockGroups) > 0 {
				return businessError(string(r.Metal) + " has no touch, so its products have no stock groups")
			}
			if len(r.Stocks) > 1 {
				return businessError(string(r.Metal) + " has no touch, so a product holds one stock of weight and pieces")
			}
			r.SaleWastageBps, r.PurchaseWastageBps, r.Purity, r.MinTouchBps, r.MaxTouchBps = 0, 0, "", 0, 0
		}
		for i, st := range r.Stocks {
			if !validTouch(imitation, st.TouchBps) {
				return touchError(r.Metal, imitation)
			}
			if !imitation {
				r.Stocks[i].Pieces = 0
			}
		}
	case "racks":
		for _, item := range r.RackItems {
			if !validTouch(imitation, item.TouchBps) {
				return touchError(r.Metal, imitation)
			}
		}
		return rackRules(r, imitation)
	case "commodities":
		// Metal stock is fine; an imitation metal (General, Brass) has none, so it has no metal stock.
		if imitation {
			return businessError(string(r.Metal) + " has no fine, so it has no metal stock")
		}
	case "payments":
		if imitation && slices.ContainsFunc(r.Parts, func(p PayPart) bool { return p.Mode != "cash" }) {
			return businessError(string(r.Metal) + " has no fine, so its payments take cash rows only")
		}
	case "wages":
		if imitation && r.FineMg != 0 {
			return businessError(string(r.Metal) + " has no fine, so work payments take an amount only")
		}
		if !imitation && r.FineMg != 0 {
			if r.FineMg = roundFine(r.FineMg, fineStep(s, r.Metal)); r.FineMg == 0 && r.AmountPaise == 0 {
				return businessError("Weight is less than the smallest fine " + string(r.Metal) + " keeps (" + fineText(fineStep(s, r.Metal)) + ", Settings → Metal and weights)")
			}
		}
	}
	return nil
}

func touchError(m Metal, imitation bool) error {
	if imitation {
		return businessError(string(m) + " has no touch; enter weight and pieces only")
	}
	return businessError("Each stock and rack line needs a touch of 0.01–100%")
}

// cleanMetals checks the metals sent with the settings: one to twenty, names unique, settings in range.
// Gold and Silver keep their names and are always precious.
func cleanMetals(in []MetalSetting) ([]MetalSetting, error) {
	if len(in) < 1 || len(in) > 20 {
		return nil, businessError("Keep 1 to 20 metals")
	}
	out := []MetalSetting{}
	for _, m := range in {
		m.Name = titleWords(strings.Join(strings.Fields(m.Name), " "))
		if strings.EqualFold(m.Name, "Gold") || strings.EqualFold(m.Name, "Silver") {
			m.Name, m.Type = map[bool]string{true: "Gold", false: "Silver"}[strings.EqualFold(m.Name, "Gold")], "precious"
		}
		if !validMetalName(m.Name) {
			return nil, businessError("A metal's name is 2–30 letters, digits, spaces or hyphens, starting with a letter")
		}
		if slices.ContainsFunc(out, func(x MetalSetting) bool { return strings.EqualFold(x.Name, m.Name) }) {
			return nil, businessError("Two metals are named " + m.Name)
		}
		if m.Type != "imitation" {
			m.Type = "precious"
		}
		if m.Unit != "kg" {
			m.Unit = "g"
		}
		if m.Qty != "pcs" || m.Type != "imitation" {
			m.Qty = ""
		}
		if m.Decimals < 0 || m.Decimals > 3 {
			return nil, businessError("Weights show 0 to 3 decimals")
		}
		if m.SaleRatePaise < 0 || m.SaleRatePaise > maxMoney || m.PurchaseRatePaise < 0 || m.PurchaseRatePaise > maxMoney || m.SaleWastageBps < 0 || m.SaleWastageBps > 10000 || m.PurchaseWastageBps < 0 || m.PurchaseWastageBps > 10000 {
			return nil, businessError("Default rates of " + m.Name + " are zero or more, and wastages 0–100%")
		}
		if m.Type == "imitation" { // no touch, so no wastage
			m.SaleWastageBps, m.PurchaseWastageBps = 0, 0
		}
		out = append(out, m)
	}
	return out, nil
}

// metalUses counts what holds a metal: records of it, deleted ones too (they can be seen in the activity
// log and may come back with a backup), shopping links and web orders on it, and any party's amount or fine in it.
func (a *App) metalUses(ctx context.Context, tid string, m Metal) (int64, error) {
	n, err := a.countIn(ctx, recordKinds, bson.M{"tid": tid, "$or": bson.A{bson.M{"c": metalBSON(m)}, bson.M{"cs": metalBSON(m)}}})
	if err != nil || n > 0 {
		return n, err
	}
	for _, col := range []string{"links", "web_orders"} {
		if n, err = a.db.Collection(col).CountDocuments(ctx, bson.M{"tid": tid, "c": metalBSON(m)}); err != nil || n > 0 {
			return n, err
		}
	}
	held := bson.A{}
	for _, f := range []string{fineField("cl_", m), fineField("op_", m), "cl_ax." + string(m), "op_ax." + string(m)} {
		held = append(held, bson.M{f: bson.M{"$nin": bson.A{0, nil}}})
	}
	return a.countIn(ctx, recordKinds, bson.M{"tid": tid, "$or": held})
}

// companyStock is the company's metal stock of one metal.
func companyStock(c Company, m Metal) int64 {
	switch m {
	case "Gold":
		return c.GoldMg
	case "Silver":
		return c.SilverMg
	}
	return c.MetalsMg[string(m)]
}

// joinKeys is every metal either balance map holds.
func joinKeys(a, b map[string]int64) map[string]bool {
	out := map[string]bool{}
	for k := range a {
		out[k] = true
	}
	for k := range b {
		out[k] = true
	}
	return out
}
