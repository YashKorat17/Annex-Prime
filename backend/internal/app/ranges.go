package app

import (
	"cmp"
	"context"
	"fmt"
	"log"
	"slices"
	"strings"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
)

// Range groups (Products → Range groups) are the company's touch range groups, such as "Chain 50–60": a name, a
// touch range and a minimum, with the products chosen for it. Many groups may share a range under other names, and
// each counts only its own products. A group's stock is worked out, never stored: its products' stock lines with a
// touch in its range, so a purchase or stock added at 55% counts in the 50–60 groups of that product at once.

const (
	maxRangeGroups   = 200
	maxRangeProducts = 2000
)

// rangeHeld is a range group's stock: its products' stock lines with a touch in its range.
func rangeHeld(g RangeGroup, products map[string]Record) int64 {
	var held int64
	for _, id := range g.ProductIDs {
		for _, s := range products[id].Stocks {
			if s.TouchBps >= g.MinTouchBps && s.TouchBps <= g.MaxTouchBps {
				held += s.WeightMg
			}
		}
	}
	return held
}

// saveRangeGroup adds or changes one range group (PATCH /company {rangeGroup}), or deletes one ({dropRangeGroup: id}).
// One group a request, so two people editing different groups do not undo each other. Whoever can change products
// can change range groups. Deleting a group leaves its products and their stock as they are.
func (a *App) saveRangeGroup(c *gin.Context) {
	if !requireWrite(c, "products") {
		return
	}
	var in struct {
		RangeGroup     *RangeGroup `json:"rangeGroup"`
		DropRangeGroup string      `json:"dropRangeGroup"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid range group", err)
		return
	}
	g := in.RangeGroup
	if g != nil {
		g.Name = titleWords(g.Name)
		g.ProductIDs = slices.Compact(slices.Sorted(slices.Values(g.ProductIDs)))
		switch {
		case len(g.Name) < 2 || len(g.Name) > 60:
			fail(c, 400, "A range group's name is 2–60 characters")
			return
		case g.MinTouchBps < 0 || g.MaxTouchBps < 1 || g.MaxTouchBps > 10000 || g.MinTouchBps > g.MaxTouchBps:
			fail(c, 400, "Enter a touch range from low to high within 0–100%, such as 50 to 60")
			return
		case g.MinStockMg < 0 || g.MinStockMg > maxWeight:
			fail(c, 400, "Enter a valid minimum stock (0 is no alert)")
			return
		case len(g.ProductIDs) == 0 || len(g.ProductIDs) > maxRangeProducts:
			fail(c, 400, fmt.Sprintf("Choose 1 to %d products for %s", maxRangeProducts, g.Name))
			return
		}
	} else if in.DropRangeGroup == "" {
		fail(c, 400, "Say which range group to save or delete")
		return
	}
	message := "Range group deleted; its products and stock stay"
	var after Company
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		var before Company
		if e := a.readCompany(ctx, tenant(c), &before); e != nil {
			return e
		}
		after = before
		groups := slices.Clone(before.RangeGroups)
		if g == nil {
			i := slices.IndexFunc(groups, func(x RangeGroup) bool { return x.ID == in.DropRangeGroup })
			if i < 0 {
				return businessError("This range group was already deleted; reload the page")
			}
			groups = slices.Delete(groups, i, i+1)
		} else {
			s := settingsOf(before)
			if !knownMetal(s, g.Metal) {
				return businessError("Choose a metal of the company for " + g.Name)
			}
			if isImitation(s, g.Metal) {
				return businessError(string(g.Metal) + " has no touch, so it has no range groups")
			}
			if slices.ContainsFunc(groups, func(x RangeGroup) bool {
				return x.ID != g.ID && x.Metal == g.Metal && strings.EqualFold(x.Name, g.Name)
			}) {
				return businessError("Another " + string(g.Metal) + " range group is named " + g.Name + "; give this one another name")
			}
			// Only the company's own products of the group's metal, not deleted.
			n, e := a.col("products").CountDocuments(ctx, bson.M{"_id": bson.M{"$in": g.ProductIDs}, "tid": tenant(c), "c": g.Metal, "is_delete": bson.M{"$ne": true}})
			if e != nil {
				return e
			}
			if n != int64(len(g.ProductIDs)) {
				return businessError("A chosen product is unavailable or of another metal; reload and try again")
			}
			if i := slices.IndexFunc(groups, func(x RangeGroup) bool { return x.ID == g.ID }); g.ID != "" && i >= 0 {
				groups[i] = *g
			} else {
				if len(groups) >= maxRangeGroups {
					return businessError(fmt.Sprintf("Up to %d range groups", maxRangeGroups))
				}
				g.ID = uuid.NewString()
				groups = append(groups, *g)
			}
			message = fmt.Sprintf("%s saved: touch %s–%s, %d product%s", g.Name, touchLabel(g.MinTouchBps), touchLabel(g.MaxTouchBps), len(g.ProductIDs), map[bool]string{true: "", false: "s"}[len(g.ProductIDs) == 1])
		}
		after.RangeGroups = groups
		if _, e := a.db.Collection("companies").UpdateOne(ctx, bson.M{"_id": tenant(c)}, bson.M{"$set": bson.M{"r_grp": groups}}); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "updated range groups", "companies", after.ID, after.Name, before, after)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	ok(c, 200, message, after)
}

// lowRanges lists the range groups at or under their minimum, with what they hold.
func (a *App) lowRanges(ctx context.Context, company Company, weight func(int64) string) ([]lowItem, error) {
	ids := []string{}
	for _, g := range company.RangeGroups {
		if g.MinStockMg > 0 {
			ids = append(ids, g.ProductIDs...)
		}
	}
	if len(ids) == 0 {
		return nil, nil
	}
	rows, err := a.findRecords(ctx, "products", bson.M{"_id": bson.M{"$in": slices.Compact(slices.Sorted(slices.Values(ids)))}, "tid": company.ID, "is_delete": bson.M{"$ne": true}})
	if err != nil {
		return nil, err
	}
	products := map[string]Record{}
	for _, p := range rows {
		products[p.ID] = p
	}
	low := []lowItem{}
	for _, g := range company.RangeGroups {
		if held := rangeHeld(g, products); g.MinStockMg > 0 && held <= g.MinStockMg {
			low = append(low, lowItem{g.ID, fmt.Sprintf("- %s (%s, touch %s–%s): %s, minimum %s, short %s", g.Name, g.Metal, touchLabel(g.MinTouchBps), touchLabel(g.MaxTouchBps), weight(held), weight(g.MinStockMg), weight(g.MinStockMg-held))})
		}
	}
	return low, nil
}

// rangeGroupsFromStock copies the products' own stock groups into range groups, once per company, at start-up and
// after a restore of an older backup. Products with the same metal, name and touch range make one group, whose
// minimum is the sum of theirs, so it is low when they hold, together, what was each one's minimum or less. A name
// used with two ranges gets its range added. Products keep their stock groups as stored: nothing is deleted.
func (a *App) rangeGroupsFromStock(ctx context.Context) {
	companies := a.db.Collection("companies")
	cur, err := companies.Find(ctx, bson.M{"r_mv": bson.M{"$ne": true}})
	if err != nil {
		log.Printf("range groups: reading companies failed: %v", err)
		return
	}
	var list []Company
	if err = cur.All(ctx, &list); err != nil {
		log.Printf("range groups: reading companies failed: %v", err)
		return
	}
	for _, company := range list {
		products, e := a.findRecords(ctx, "products", bson.M{"tid": company.ID, "st_grp.0": bson.M{"$exists": true}, "is_delete": bson.M{"$ne": true}})
		if e != nil {
			log.Printf("range groups: reading the products of %s failed: %v", company.ID, e)
			continue
		}
		made := []RangeGroup{}
		for _, p := range products {
			for _, sg := range p.StockGroups {
				i := slices.IndexFunc(made, func(x RangeGroup) bool {
					return x.Metal == p.Metal && strings.EqualFold(x.Name, titleWords(sg.Name)) && x.MinTouchBps == sg.MinTouchBps && x.MaxTouchBps == sg.MaxTouchBps
				})
				if i < 0 {
					made = append(made, RangeGroup{ID: uuid.NewString(), Name: titleWords(sg.Name), Metal: p.Metal, MinTouchBps: sg.MinTouchBps, MaxTouchBps: sg.MaxTouchBps})
					i = len(made) - 1
				}
				if !slices.Contains(made[i].ProductIDs, p.ID) && len(made[i].ProductIDs) < maxRangeProducts {
					made[i].ProductIDs = append(made[i].ProductIDs, p.ID)
					made[i].MinStockMg += sg.MinStockMg
				}
			}
		}
		groups := slices.Clone(company.RangeGroups)
		for _, g := range made {
			taken := func(name string) bool {
				return slices.ContainsFunc(groups, func(x RangeGroup) bool { return x.Metal == g.Metal && strings.EqualFold(x.Name, name) })
			}
			if taken(g.Name) {
				g.Name = fmt.Sprintf("%s %s–%s", g.Name, touchLabel(g.MinTouchBps), touchLabel(g.MaxTouchBps))
			}
			if taken(g.Name) || len(groups) >= maxRangeGroups {
				continue // already there, from an earlier copy or by hand
			}
			groups = append(groups, g)
		}
		slices.SortStableFunc(groups, func(x, y RangeGroup) int {
			return cmp.Or(cmp.Compare(x.MinTouchBps, y.MinTouchBps), cmp.Compare(x.MaxTouchBps, y.MaxTouchBps), strings.Compare(x.Name, y.Name))
		})
		set := bson.M{"r_mv": true}
		if len(groups) > 0 {
			set["r_grp"] = groups
		}
		if _, e = companies.UpdateOne(ctx, bson.M{"_id": company.ID, "r_mv": bson.M{"$ne": true}}, bson.M{"$set": set}); e != nil {
			log.Printf("range groups: saving those of %s failed: %v", company.ID, e)
		} else if n := len(groups) - len(company.RangeGroups); n > 0 {
			log.Printf("range groups: %s got %d range groups from its products' stock groups (the products keep theirs)", company.ID, n)
		}
	}
}
