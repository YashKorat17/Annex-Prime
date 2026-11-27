package app

import (
	"cmp"
	"context"
	"fmt"
	"log"
	"maps"
	"math"
	"slices"
	"strings"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
)

// Range groups (Products → Range groups) are the company's groups of products, such as "Chain 50–60": a name, a
// touch range or none, and a minimum, with the products chosen for it. Many groups may share a range under other
// names, and each counts only its own products. Groups nest (Chain / Rope 50–60). A group without a range takes its
// parent's, else every touch: that is a plain group such as Chain, which replaced the products' own groups. A group's
// stock is worked out, never stored: its products' stock lines with a touch in its range, so a purchase or stock added
// at 55% counts in the 50–60 groups of that product at once.

const (
	maxRangeGroups   = 200
	maxRangeProducts = 2000
	maxRangeDepth    = 6
)

// groupRange is the touch range a group counts: its own, else the nearest group above it with one, else every touch
// (ok false).
func groupRange(groups []RangeGroup, g RangeGroup) (lo, hi int64, ok bool) {
	for range maxRangeDepth + 1 {
		if g.MaxTouchBps > 0 {
			return g.MinTouchBps, g.MaxTouchBps, true
		}
		i := slices.IndexFunc(groups, func(x RangeGroup) bool { return x.ID == g.Parent && g.Parent != "" })
		if i < 0 {
			break
		}
		g = groups[i]
	}
	return 0, math.MaxInt64, false
}

// groupPathOf is a group's place among groups, "Chain / Rope 50–60".
func groupPathOf(groups []RangeGroup, g RangeGroup) string {
	names := []string{g.Name}
	for range maxRangeDepth {
		i := slices.IndexFunc(groups, func(x RangeGroup) bool { return x.ID == g.Parent && g.Parent != "" })
		if i < 0 {
			break
		}
		g = groups[i]
		names = append([]string{g.Name}, names...)
	}
	return strings.Join(names, " / ")
}

// rangeLabelOf says what a group counts: "touch 50%–60%", or "every touch".
func rangeLabelOf(groups []RangeGroup, g RangeGroup) string {
	if lo, hi, ok := groupRange(groups, g); ok {
		return "touch " + touchLabel(lo) + "–" + touchLabel(hi)
	}
	return "every touch"
}

// rangeHeld is what one product holds in a range group: its stock lines with a touch in the group's range, added together.
func rangeHeld(groups []RangeGroup, g RangeGroup, p Record) int64 {
	lo, hi, _ := groupRange(groups, g)
	var held int64
	for _, s := range p.Stocks {
		if s.TouchBps >= lo && s.TouchBps <= hi {
			held += s.WeightMg
		}
	}
	return held
}

// productGroupNames gives each product the place of the first group it is in (by place, A to Z): the group a shop link,
// a label and AnnexOne AI show for it, as the products' own groups did.
func productGroupNames(company Company) map[string]string {
	out := map[string]string{}
	for _, g := range company.RangeGroups {
		path := groupPathOf(company.RangeGroups, g)
		for _, id := range g.ProductIDs {
			if was, seen := out[id]; !seen || path < was {
				out[id] = path
			}
		}
	}
	return out
}

// groupProductIDs are the products of the groups of a metal at a place ("Chain") and every group inside it.
func groupProductIDs(company Company, metal Metal, place string) []string {
	ids := []string{}
	for _, g := range company.RangeGroups {
		if path := groupPathOf(company.RangeGroups, g); g.Metal == metal && (strings.EqualFold(path, place) || strings.HasPrefix(strings.ToLower(path), strings.ToLower(place)+" / ")) {
			ids = append(ids, g.ProductIDs...)
		}
	}
	return slices.Compact(slices.Sorted(slices.Values(ids)))
}

// groupsAbove are the indexes of the groups g sits in, nearest first (a loop stored before stops the climb).
func groupsAbove(groups []RangeGroup, g RangeGroup) []int {
	out, self := []int{}, g.ID
	for range maxRangeDepth * 2 {
		i := slices.IndexFunc(groups, func(x RangeGroup) bool { return g.Parent != "" && x.ID == g.Parent })
		if i < 0 || slices.Contains(out, i) || groups[i].ID == self {
			break
		}
		out = append(out, i)
		g = groups[i]
	}
	return out
}

// groupsInside are the indexes of every group inside the group id, at every level.
func groupsInside(groups []RangeGroup, id string) []int {
	out := []int{}
	var walk func(id string, level int)
	walk = func(id string, level int) {
		for i, x := range groups {
			if x.Parent == id && id != "" && x.ID != "" && !slices.Contains(out, i) && level < maxRangeDepth*2 {
				out = append(out, i)
				walk(x.ID, level+1)
			}
		}
	}
	walk(id, 0)
	return out
}

// movedOut is how many products left one group above, by its place.
type movedOut struct {
	path string
	n    int
}

// nestProducts keeps each product at one level of a branch of groups. A group inside another is part of it (Rope 40–50
// inside Chain 40–50 counts towards Chain), so a product the group at index at holds leaves every group above it, with
// its own minimum there; and a product a group inside it already holds is taken off it again, left where it was put
// (kept). Groups beside it are not touched: two groups in one parent may share a product at other touches.
func nestProducts(groups []RangeGroup, at int) (left []movedOut, kept int) {
	g := &groups[at]
	below := map[string]bool{}
	for _, i := range groupsInside(groups, g.ID) {
		for _, id := range groups[i].ProductIDs {
			below[id] = true
		}
	}
	if len(below) > 0 {
		own := g.ProductIDs[:0:0]
		for _, id := range g.ProductIDs {
			if below[id] {
				kept++
				delete(g.ProductMins, id)
			} else {
				own = append(own, id)
			}
		}
		g.ProductIDs = own
	}
	for _, i := range groupsAbove(groups, *g) {
		up := &groups[i]
		rest, n := up.ProductIDs[:0:0], 0
		for _, id := range up.ProductIDs {
			if slices.Contains(g.ProductIDs, id) {
				n++
				delete(up.ProductMins, id)
			} else {
				rest = append(rest, id)
			}
		}
		if n > 0 {
			up.ProductIDs = rest
			left = append(left, movedOut{groupPathOf(groups, *up), n})
		}
	}
	return left, kept
}

// rangeGroupsNested puts the rule nestProducts keeps on groups saved before it, once per company, at start-up and after
// a restore: a product in a group and in a group inside it stays in the inner one only. Nothing else changes.
func (a *App) rangeGroupsNested(ctx context.Context) {
	companies := a.db.Collection("companies")
	cur, err := companies.Find(ctx, bson.M{"r_nest": bson.M{"$ne": true}})
	if err != nil {
		log.Printf("nested groups: reading companies failed: %v", err)
		return
	}
	var list []Company
	if err = cur.All(ctx, &list); err != nil {
		log.Printf("nested groups: reading companies failed: %v", err)
		return
	}
	for _, company := range list {
		groups, moved := slices.Clone(company.RangeGroups), 0
		for i := range groups {
			groups[i].ProductIDs = slices.Clone(groups[i].ProductIDs)
			groups[i].ProductMins = maps.Clone(groups[i].ProductMins)
		}
		// Deepest first, so a product in three levels ends in the innermost.
		order := make([]int, len(groups))
		for i := range order {
			order[i] = i
		}
		slices.SortStableFunc(order, func(x, y int) int {
			return cmp.Compare(len(groupsAbove(groups, groups[y])), len(groupsAbove(groups, groups[x])))
		})
		for _, i := range order {
			if len(groups[i].ProductIDs) == 0 || groups[i].Parent == "" {
				continue
			}
			left, _ := nestProducts(groups, i)
			for _, x := range left {
				moved += x.n
			}
		}
		set := bson.M{"r_nest": true}
		if moved > 0 {
			set["r_grp"] = groups
		}
		if _, e := companies.UpdateOne(ctx, bson.M{"_id": company.ID, "r_nest": bson.M{"$ne": true}}, bson.M{"$set": set}); e != nil {
			log.Printf("nested groups: saving those of %s failed: %v", company.ID, e)
		} else if moved > 0 {
			log.Printf("nested groups: %s had %d product places in a group and a group inside it; each stays in the inner one", company.ID, moved)
		}
	}
}

// saveRangeGroup adds or changes one range group (PATCH /company {rangeGroup}), or deletes one ({dropRangeGroup: id}).
// One group a request, so two people editing different groups do not undo each other. Whoever can change products
// can change range groups. Deleting a group leaves its products and their stock as they are; the groups inside it move
// up to its parent.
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
		if g.ProductIDs == nil {
			g.ProductIDs = []string{}
		}
		if g.MaxTouchBps == 0 {
			g.MinTouchBps = 0 // no range: its parent's, else every touch
		}
		switch {
		case len(g.Name) < 2 || len(g.Name) > 60 || strings.Contains(g.Name, "/"):
			fail(c, 400, "A group's name is 2–60 characters, without /")
			return
		case g.MaxTouchBps != 0 && (g.MinTouchBps < 0 || g.MaxTouchBps < 1 || g.MaxTouchBps > 10000 || g.MinTouchBps > g.MaxTouchBps):
			fail(c, 400, "Enter a touch range from low to high within 0–100%, such as 50 to 60, or none")
			return
		case g.MinStockMg < 0 || g.MinStockMg > maxWeight:
			fail(c, 400, "Enter a valid minimum stock (0 is no alert)")
			return
		case len(g.ProductIDs) > maxRangeProducts:
			fail(c, 400, fmt.Sprintf("Up to %d products in %s", maxRangeProducts, g.Name))
			return
		}
		// A product's own minimum is kept only while it is in the group.
		for id, mg := range g.ProductMins {
			if !slices.Contains(g.ProductIDs, id) {
				delete(g.ProductMins, id)
			} else if mg < 0 || mg > maxWeight {
				fail(c, 400, "Enter a valid minimum stock for each product (0 is no alert)")
				return
			}
		}
	} else if in.DropRangeGroup == "" {
		fail(c, 400, "Say which range group to save or delete")
		return
	}
	message := "Group deleted; its products and stock stay"
	var after Company
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		var before Company
		if e := a.readCompany(ctx, tenant(c), &before); e != nil {
			return e
		}
		after = before
		groups := slices.Clone(before.RangeGroups)
		for i := range groups {
			groups[i].ProductMins = maps.Clone(groups[i].ProductMins) // the audit keeps before as it was
		}
		if g == nil {
			i := slices.IndexFunc(groups, func(x RangeGroup) bool { return x.ID == in.DropRangeGroup })
			if i < 0 {
				return businessError("This group was already deleted; reload the page")
			}
			gone := groups[i]
			groups = slices.Delete(groups, i, i+1)
			moved := 0
			for k := range groups {
				if groups[k].Parent == gone.ID {
					groups[k].Parent, moved = gone.Parent, moved+1
				}
			}
			if moved > 0 {
				message += fmt.Sprintf("; the %d group%s inside it moved up a level", moved, map[bool]string{true: "", false: "s"}[moved == 1])
			}
		} else {
			s := settingsOf(before)
			if !knownMetal(s, g.Metal) {
				return businessError("Choose a metal of the company for " + g.Name)
			}
			if isImitation(s, g.Metal) && g.MaxTouchBps != 0 {
				return businessError(string(g.Metal) + " has no touch, so its groups have no touch range")
			}
			// Its place: a group of the same metal, never itself or one inside it, at most six levels deep.
			if g.Parent != "" {
				i := slices.IndexFunc(groups, func(x RangeGroup) bool { return x.ID == g.Parent })
				if i < 0 || groups[i].Metal != g.Metal {
					return businessError("The group to put " + g.Name + " in was deleted or is of another metal; reload and try again")
				}
				depth, at := 1, groups[i]
				for {
					if at.ID == g.ID && g.ID != "" {
						return businessError(g.Name + " cannot go inside itself or a group inside it")
					}
					j := slices.IndexFunc(groups, func(x RangeGroup) bool { return x.ID == at.Parent && at.Parent != "" })
					if j < 0 {
						break
					}
					at, depth = groups[j], depth+1
					if depth > maxRangeDepth*2 {
						break // a loop stored before: stop climbing
					}
				}
				below := 0 // levels of groups inside the one being saved
				var deepest func(id string, level int)
				deepest = func(id string, level int) {
					below = max(below, level)
					for _, x := range groups {
						if x.Parent == id && x.ID != "" && level < maxRangeDepth*2 {
							deepest(x.ID, level+1)
						}
					}
				}
				if g.ID != "" {
					deepest(g.ID, 0)
				}
				if depth+1+below > maxRangeDepth {
					return businessError(fmt.Sprintf("Groups go up to %d levels deep", maxRangeDepth))
				}
			}
			if slices.ContainsFunc(groups, func(x RangeGroup) bool {
				return x.ID != g.ID && x.Metal == g.Metal && x.Parent == g.Parent && strings.EqualFold(x.Name, g.Name)
			}) {
				return businessError("Another " + string(g.Metal) + " group there is named " + g.Name + "; give this one another name")
			}
			// Only the company's own products of the group's metal, not deleted.
			if len(g.ProductIDs) > 0 {
				n, e := a.col("products").CountDocuments(ctx, bson.M{"_id": bson.M{"$in": g.ProductIDs}, "tid": tenant(c), "c": g.Metal, "is_delete": bson.M{"$ne": true}})
				if e != nil {
					return e
				}
				if n != int64(len(g.ProductIDs)) {
					return businessError("A chosen product is unavailable or of another metal; reload and try again")
				}
			}
			if i := slices.IndexFunc(groups, func(x RangeGroup) bool { return x.ID == g.ID }); g.ID != "" && i >= 0 {
				groups[i] = *g
			} else {
				if len(groups) >= maxRangeGroups {
					return businessError(fmt.Sprintf("Up to %d groups", maxRangeGroups))
				}
				g.ID = uuid.NewString()
				groups = append(groups, *g)
			}
			// A group inside another is part of it: a product ticked here leaves every group above it, and one a group
			// inside this one already holds stays there.
			at := slices.IndexFunc(groups, func(x RangeGroup) bool { return x.ID == g.ID })
			left, kept := nestProducts(groups, at)
			*g = groups[at]
			message = fmt.Sprintf("%s saved: %s, %d product%s", groupPathOf(groups, *g), rangeLabelOf(groups, *g), len(g.ProductIDs), plural(len(g.ProductIDs)))
			for _, x := range left {
				message += fmt.Sprintf("; %d product%s moved out of %s", x.n, plural(x.n), x.path)
			}
			if kept > 0 {
				message += fmt.Sprintf("; %d already in a group inside it stay%s there", kept, map[bool]string{true: "s", false: ""}[kept == 1])
			}
		}
		for i := range groups {
			if groups[i].ProductIDs == nil {
				groups[i].ProductIDs = []string{}
			}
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

// lowRanges lists each product at or under its minimum in a range group (its touches in the range added together),
// one line a group and product, so each is announced once each time it goes low.
func (a *App) lowRanges(ctx context.Context, company Company, weight func(int64) string) ([]lowItem, error) {
	ids := []string{}
	for _, g := range company.RangeGroups {
		for _, id := range g.ProductIDs {
			if g.minOf(id) > 0 {
				ids = append(ids, id)
			}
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
		for _, id := range g.ProductIDs {
			p, found := products[id]
			if min := g.minOf(id); found && min > 0 {
				if held := rangeHeld(company.RangeGroups, g, p); held <= min {
					low = append(low, lowItem{g.ID + ":" + id, fmt.Sprintf("- %s in %s (%s, %s): %s, minimum %s, short %s", p.Name, groupPathOf(company.RangeGroups, g), g.Metal, rangeLabelOf(company.RangeGroups, g), weight(held), weight(min), weight(min-held))})
				}
			}
		}
	}
	return low, nil
}

// rangeGroupsFromStock copies the products' own stock groups into range groups, once per company, at start-up and
// after a restore of an older backup. Products with the same metal, name and touch range make one group, each product
// keeping its own minimum from its stock group. A name used with two ranges gets its range added. Products keep their
// stock groups as stored: nothing is deleted. Groups copied before products had their own minimums in a group (r_mv
// without r_pm) get them back the same way; one whose minimum is still the sum of theirs, as that copy made it, then has
// none of its own, so a product added later starts without an alert.
func (a *App) rangeGroupsFromStock(ctx context.Context) {
	companies := a.db.Collection("companies")
	cur, err := companies.Find(ctx, bson.M{"r_pm": bson.M{"$ne": true}})
	if err != nil {
		log.Printf("range groups: reading companies failed: %v", err)
		return
	}
	var list []Company
	if err = cur.All(ctx, &list); err != nil {
		log.Printf("range groups: reading companies failed: %v", err)
		return
	}
	ranged := func(g RangeGroup) string {
		return fmt.Sprintf("%s %s–%s", g.Name, touchLabel(g.MinTouchBps), touchLabel(g.MaxTouchBps))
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
					made = append(made, RangeGroup{ID: uuid.NewString(), Name: titleWords(sg.Name), Metal: p.Metal, MinTouchBps: sg.MinTouchBps, MaxTouchBps: sg.MaxTouchBps, ProductMins: map[string]int64{}})
					i = len(made) - 1
				}
				if !slices.Contains(made[i].ProductIDs, p.ID) && len(made[i].ProductIDs) < maxRangeProducts {
					made[i].ProductIDs = append(made[i].ProductIDs, p.ID)
					made[i].ProductMins[p.ID] = sg.MinStockMg
				}
			}
		}
		groups := slices.Clone(company.RangeGroups)
		if company.RangeMoved {
			for i, g := range groups {
				j := slices.IndexFunc(made, func(m RangeGroup) bool {
					return m.Metal == g.Metal && m.MinTouchBps == g.MinTouchBps && m.MaxTouchBps == g.MaxTouchBps && (strings.EqualFold(g.Name, m.Name) || strings.EqualFold(g.Name, ranged(m)))
				})
				if len(g.ProductMins) > 0 || j < 0 {
					continue
				}
				mins, sum := map[string]int64{}, int64(0)
				for _, id := range g.ProductIDs {
					if mg, ok := made[j].ProductMins[id]; ok {
						mins[id], sum = mg, sum+mg
					}
				}
				if len(mins) == 0 {
					continue
				}
				if len(mins) == len(g.ProductIDs) && sum == g.MinStockMg {
					groups[i].MinStockMg = 0
				}
				groups[i].ProductMins = mins
			}
		} else {
			for _, g := range made {
				taken := func(name string) bool {
					return slices.ContainsFunc(groups, func(x RangeGroup) bool { return x.Metal == g.Metal && strings.EqualFold(x.Name, name) })
				}
				if taken(g.Name) {
					g.Name = ranged(g)
				}
				if taken(g.Name) || len(groups) >= maxRangeGroups {
					continue // already there, from an earlier copy or by hand
				}
				groups = append(groups, g)
			}
			slices.SortStableFunc(groups, func(x, y RangeGroup) int {
				return cmp.Or(cmp.Compare(x.MinTouchBps, y.MinTouchBps), cmp.Compare(x.MaxTouchBps, y.MaxTouchBps), strings.Compare(x.Name, y.Name))
			})
		}
		set := bson.M{"r_mv": true, "r_pm": true}
		if len(groups) > 0 {
			set["r_grp"] = groups
		}
		if _, e = companies.UpdateOne(ctx, bson.M{"_id": company.ID, "r_pm": bson.M{"$ne": true}}, bson.M{"$set": set}); e != nil {
			log.Printf("range groups: saving those of %s failed: %v", company.ID, e)
		} else if n := len(groups) - len(company.RangeGroups); n > 0 {
			log.Printf("range groups: %s got %d range groups from its products' stock groups (the products keep theirs)", company.ID, n)
		}
	}
}

// bornMigrated marks a new company as past the range-group migrations above and below: it has no products to copy, and
// unmarked, every start-up after it was made would read its products again to find nothing (with thousands of companies,
// minutes before the API answers).
func bornMigrated(c *Company) {
	c.RangeMoved, c.RangeMins, c.ProductGroupsMoved, c.RangeNested = true, true, true, true
}

// productGroupsToRange copies the products' own groups (grp, such as "Chain" or "Shop / Front Counter") into range
// groups without a range, once per company, at start-up and after a restore of an older backup: one group per metal
// and place, nested as the place says, each product in the group of its place. A group already there by that name and
// place is used, not made again. Products keep grp as stored: nothing is deleted. The new groups have no minimum (no
// alert); products' own minimums still warn as before.
func (a *App) productGroupsToRange(ctx context.Context) {
	companies := a.db.Collection("companies")
	cur, err := companies.Find(ctx, bson.M{"r_pg": bson.M{"$ne": true}})
	if err != nil {
		log.Printf("product groups: reading companies failed: %v", err)
		return
	}
	var list []Company
	if err = cur.All(ctx, &list); err != nil {
		log.Printf("product groups: reading companies failed: %v", err)
		return
	}
	for _, company := range list {
		products, e := a.findRecords(ctx, "products", bson.M{"tid": company.ID, "grp": bson.M{"$nin": bson.A{"", nil}}, "is_delete": bson.M{"$ne": true}})
		if e != nil {
			log.Printf("product groups: reading the products of %s failed: %v", company.ID, e)
			continue
		}
		slices.SortFunc(products, func(x, y Record) int {
			return cmp.Or(strings.Compare(x.Group, y.Group), strings.Compare(x.Name, y.Name))
		})
		groups, made, full := slices.Clone(company.RangeGroups), 0, false
		// placeOf finds or makes the group at each level of a place and returns the last one's index.
		placeOf := func(metal Metal, place string) int {
			parent, at := "", -1
			for _, name := range strings.Split(place, "/") {
				name = titleWords(strings.TrimSpace(name))
				if len(name) < 2 {
					continue
				}
				if len(name) > 60 {
					name = strings.TrimSpace(name[:60])
				}
				find := func(name string) int {
					return slices.IndexFunc(groups, func(x RangeGroup) bool {
						return x.Metal == metal && x.Parent == parent && strings.EqualFold(x.Name, name)
					})
				}
				// A group of that name with a touch range (copied from stock groups) counts only those touches, so the
				// product group gets its own name beside it.
				i := find(name)
				if i >= 0 && groups[i].MaxTouchBps > 0 {
					name = strings.TrimSpace(name[:min(len(name), 46)]) + " (Every Touch)"
					i = find(name)
				}
				if i < 0 {
					if len(groups) >= maxRangeGroups {
						full = true
						return at
					}
					groups = append(groups, RangeGroup{ID: uuid.NewString(), Name: name, Metal: metal, Parent: parent})
					i, made = len(groups)-1, made+1
				}
				parent, at = groups[i].ID, i
			}
			return at
		}
		for _, p := range products {
			if i := placeOf(p.Metal, p.Group); i >= 0 && !slices.Contains(groups[i].ProductIDs, p.ID) && len(groups[i].ProductIDs) < maxRangeProducts {
				groups[i].ProductIDs = append(groups[i].ProductIDs, p.ID)
			}
		}
		for i := range groups {
			slices.Sort(groups[i].ProductIDs)
		}
		set := bson.M{"r_pg": true}
		if len(groups) > 0 {
			set["r_grp"] = groups
		}
		if _, e = companies.UpdateOne(ctx, bson.M{"_id": company.ID, "r_pg": bson.M{"$ne": true}}, bson.M{"$set": set}); e != nil {
			log.Printf("product groups: saving those of %s failed: %v", company.ID, e)
			continue
		}
		if made > 0 {
			log.Printf("product groups: %s got %d groups from its products' own groups (the products keep theirs)", company.ID, made)
		}
		if full {
			log.Printf("product groups: %s reached %d groups; some products' own groups were not copied", company.ID, maxRangeGroups)
		}
	}
}
