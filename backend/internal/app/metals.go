package app

import (
	"context"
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

// metalsOf is every metal the company works in: Gold and Silver first, always, with their saved weight
// settings or the company's decimals, then the metals it added.
func metalsOf(s Settings) []MetalSetting {
	out := []MetalSetting{}
	for _, name := range []string{"Gold", "Silver"} {
		m := MetalSetting{Name: name, Type: "precious", Unit: "g", Decimals: s.WeightDecimals}
		if i := slices.IndexFunc(s.Metals, func(x MetalSetting) bool { return x.Name == name }); i >= 0 {
			m.Unit, m.Decimals = s.Metals[i].Unit, s.Metals[i].Decimals
		}
		out = append(out, m)
	}
	for _, m := range s.Metals {
		if m.Name != "Gold" && m.Name != "Silver" {
			out = append(out, m)
		}
	}
	return out
}

func knownMetal(s Settings, m Metal) bool {
	return slices.ContainsFunc(metalsOf(s), func(x MetalSetting) bool { return x.Name == string(m) })
}

func (a *App) settingsFor(ctx context.Context, tid string) (Settings, error) {
	var company Company
	err := a.db.Collection("companies").FindOne(ctx, bson.M{"_id": tid}).Decode(&company)
	return settingsOf(company), err
}

// checkMetal refuses a new record of a metal the company does not work in.
func (a *App) checkMetal(ctx context.Context, tid string, r Record) error {
	if !slices.Contains(metalKinds, r.Kind) {
		return nil
	}
	s, err := a.settingsFor(ctx, tid)
	if err != nil {
		return err
	}
	if !knownMetal(s, r.Metal) {
		return businessError("Select a metal from Settings → Metal and weights")
	}
	return nil
}

// cleanMetals checks the metals sent with the settings: names unique, settings in range. Gold and
// Silver are added if missing, so they can never be removed.
func cleanMetals(in []MetalSetting) ([]MetalSetting, error) {
	if len(in) > 20 {
		return nil, businessError("Up to 20 metals")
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
		if m.Decimals < 0 || m.Decimals > 3 {
			return nil, businessError("Weights show 0 to 3 decimals")
		}
		out = append(out, m)
	}
	return metalsOf(Settings{Metals: out, WeightDecimals: 3}), nil
}

// metalUses counts what holds a metal: records of it, shopping links and web orders on it, and any metal stock.
func (a *App) metalUses(ctx context.Context, tid string, m Metal) (int64, error) {
	n, err := a.db.Collection("records").CountDocuments(ctx, bson.M{"tid": tid, "c": metalBSON(m)})
	if err != nil || n > 0 {
		return n, err
	}
	for _, col := range []string{"links", "web_orders"} {
		if n, err = a.db.Collection(col).CountDocuments(ctx, bson.M{"tid": tid, "c": metalBSON(m)}); err != nil || n > 0 {
			return n, err
		}
	}
	return a.db.Collection("records").CountDocuments(ctx, bson.M{"tid": tid, "$or": bson.A{bson.M{fineField("cl_", m): bson.M{"$nin": bson.A{0, nil}}}, bson.M{fineField("op_", m): bson.M{"$nin": bson.A{0, nil}}}}})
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
