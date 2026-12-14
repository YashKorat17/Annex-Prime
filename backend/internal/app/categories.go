package app

import (
	"context"
	"fmt"
	"slices"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"go.mongodb.org/mongo-driver/v2/bson"
)

// Product categories are each company's own: it makes them as it needs them (Bangles, Kada, Ring…). Typing a new one
// on a product adds it to the company's list (Company.Categories), and Settings → Metal and weights → Product
// categories renames their order, adds and removes them. A company that never saved a list starts with the categories
// its products already carry. A category taken off the list stays on the products that have it until they are edited.

const (
	maxCategories   = 200
	maxCategoryName = 80
)

// categories is the company's list, in its order: the saved one, or the categories of its products, sorted.
func (a *App) categories(ctx context.Context, tid string) []string {
	type cachedCats struct {
		List []string `bson:"l"`
	}
	if raw, ok := a.hotCategories.get(tid); ok {
		var wrap cachedCats
		if bson.Unmarshal(raw, &wrap) == nil {
			return append([]string{}, wrap.List...)
		}
	}
	var co Company
	if a.readCompany(ctx, tid, &co) == nil && (co.CategoriesSet || len(co.Categories) > 0) {
		out := append([]string{}, co.Categories...)
		if raw, err := bson.Marshal(cachedCats{List: out}); err == nil {
			a.hotCategories.put(tid, raw)
		}
		return out
	}
	used := []string{}
	_ = a.col("products").Distinct(ctx, "cat", bson.M{"tid": tid, "is_delete": bson.M{"$ne": true}, "cat": bson.M{"$gt": ""}}).Decode(&used)
	out := []string{}
	for _, c := range used {
		if c = cleanCategory(c); c != "" && categoryOf(out, c) == "" {
			out = append(out, c)
		}
	}
	slices.SortFunc(out, func(x, y string) int { return strings.Compare(strings.ToLower(x), strings.ToLower(y)) })
	if raw, err := bson.Marshal(cachedCats{List: out}); err == nil {
		a.hotCategories.put(tid, raw)
	}
	return out
}

// cleanCategory is a category name with its spaces tidied.
func cleanCategory(name string) string { return strings.Join(strings.Fields(name), " ") }

// cleanCategoryColor keeps a valid #rrggbb hex color, lowercased; anything else is blank.
func cleanCategoryColor(color string) string {
	color = strings.ToLower(strings.TrimSpace(color))
	if len(color) != 7 || color[0] != '#' {
		return ""
	}
	for _, r := range color[1:] {
		if !((r >= '0' && r <= '9') || (r >= 'a' && r <= 'f')) {
			return ""
		}
	}
	return color
}

// categoryOf is the list's own spelling of a category ("ear-rings" → "Ear-Rings"); "" when it is not on the list.
func categoryOf(list []string, name string) string {
	name = strings.TrimSpace(name)
	for _, c := range list {
		if strings.EqualFold(c, name) {
			return c
		}
	}
	return ""
}

// pickCategory is a product's category in the list's spelling; one not on the list yet is added to it, as typed.
func (a *App) pickCategory(ctx context.Context, tid, name string) (string, error) {
	name = cleanCategory(name)
	if name == "" {
		return "", nil
	}
	if len(name) > maxCategoryName {
		return "", businessError(fmt.Sprintf("A category name is at most %d characters", maxCategoryName))
	}
	list := a.categories(ctx, tid)
	if c := categoryOf(list, name); c != "" {
		return c, nil
	}
	if len(list) >= maxCategories {
		return "", businessError(fmt.Sprintf("Keep up to %d categories; remove some under Settings first", maxCategories))
	}
	list = append(list, name)
	if _, err := a.db.Collection("companies").UpdateOne(ctx, bson.M{"_id": tid}, bson.M{"$set": bson.M{"cats": list, "cats_set": true}}); err != nil {
		return "", err
	}
	a.hotCompanies.forget(tid)
	a.hotCategories.forget(tid)
	return name, nil
}

// listCategories: GET /categories, the company's list, which product forms, bulk edits and links offer.
func (a *App) listCategories(c *gin.Context) {
	list := a.categories(c.Request.Context(), tenant(c))
	ok(c, 200, fmt.Sprintf("%d categories", len(list)), list)
}

// saveCategories: PUT /categories {categories, colors}, the company's list in its order (write access to products).
// Names keep the spelling typed (Ear-Rings); one listed twice, in any case, is kept once. An empty list is allowed.
func (a *App) saveCategories(c *gin.Context) {
	if !requireWrite(c, "products") {
		return
	}
	var in struct {
		Categories []string          `json:"categories"`
		Colors     map[string]string `json:"colors"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid categories", err)
		return
	}
	list := []string{}
	for _, name := range in.Categories {
		name = cleanCategory(name)
		if name == "" || categoryOf(list, name) != "" {
			continue
		}
		if len(name) > maxCategoryName {
			fail(c, 400, fmt.Sprintf("A category name is at most %d characters", maxCategoryName))
			return
		}
		list = append(list, name)
	}
	if len(list) > maxCategories {
		fail(c, 400, fmt.Sprintf("Keep up to %d categories", maxCategories))
		return
	}
	colors := map[string]string{}
	for k, v := range in.Colors {
		if name := categoryOf(list, k); name != "" {
			if clr := cleanCategoryColor(v); clr != "" {
				colors[name] = clr
			}
		}
	}
	ctx, tid := c.Request.Context(), tenant(c)
	before := a.categories(ctx, tid)
	set := bson.M{"cats": list, "cats_set": true, "cats_at": time.Now().UTC()}
	upd := bson.M{"$set": set}
	if len(colors) > 0 {
		set["cat_clr"] = colors
	} else {
		upd["$unset"] = bson.M{"cat_clr": ""}
	}
	if _, err := a.db.Collection("companies").UpdateOne(ctx, bson.M{"_id": tid}, upd); err != nil {
		dbError(c, err)
		return
	}
	a.hotCompanies.forget(tid)
	a.hotCategories.forget(tid)
	if err := a.auditChange(ctx, c, "changed categories", "companies", tid, strings.Join(list, ", "), map[string]any{"categories": before}, map[string]any{"categories": list, "colors": colors}); err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, "Categories saved", list)
}
