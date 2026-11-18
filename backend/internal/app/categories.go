package app

import (
	"context"
	"fmt"
	"slices"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// Product categories are AnnexOne's own, one list for every company: Bangles, Kada, Ring… The root account changes
// and adds them in its console (root console → Categories); everyone else picks from the list. A product saved before
// the list keeps its category until it is changed, and the AnnexOne Shop files its listings under the same list.
var defaultCategories = []string{"Bangles", "Kada", "Ring", "Chain", "Ear-Rings", "Raw Material", "Others"}

const maxCategories = 100

// categories is the list, in root's order (meta "categories"); none saved yet is defaultCategories.
func (a *App) categories(ctx context.Context) []string {
	var doc struct {
		List []string `bson:"list"`
	}
	if err := a.db.Collection("meta").FindOne(ctx, bson.M{"_id": "categories"}).Decode(&doc); err != nil || len(doc.List) == 0 {
		return slices.Clone(defaultCategories)
	}
	return doc.List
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

// pickCategory checks a product's category against the list. was is the category the product has now: one saved
// before the list (or since taken off it by root) may stay as it is, but a product cannot move to one off the list.
func (a *App) pickCategory(ctx context.Context, name, was string) (string, error) {
	name = strings.TrimSpace(name)
	if name == "" {
		return "", nil
	}
	list := a.categories(ctx)
	if c := categoryOf(list, name); c != "" {
		return c, nil
	}
	if was != "" && strings.EqualFold(name, was) {
		return was, nil
	}
	return "", businessError("Choose a category from the list: " + strings.Join(list, ", "))
}

// listCategories: GET /categories, the list every product form and the AnnexOne Shop offer.
func (a *App) listCategories(c *gin.Context) {
	list := a.categories(c.Request.Context())
	ok(c, 200, fmt.Sprintf("%d categories", len(list)), list)
}

// saveCategories: PUT /root/categories {categories}, root's list in its order. Names keep the spelling root types
// (Ear-Rings); one listed twice, in any case, is kept once. A category taken off the list stays on the products that
// have it until they are edited.
func (a *App) saveCategories(c *gin.Context) {
	var in struct {
		Categories []string `json:"categories"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid categories", err)
		return
	}
	list := []string{}
	for _, name := range in.Categories {
		name = strings.Join(strings.Fields(name), " ")
		if name == "" || categoryOf(list, name) != "" {
			continue
		}
		if len(name) > 80 {
			fail(c, 400, "A category name is at most 80 characters")
			return
		}
		list = append(list, name)
	}
	if len(list) == 0 || len(list) > maxCategories {
		fail(c, 400, fmt.Sprintf("Keep 1–%d categories", maxCategories))
		return
	}
	ctx := c.Request.Context()
	before := a.categories(ctx)
	if _, err := a.db.Collection("meta").UpdateOne(ctx, bson.M{"_id": "categories"}, bson.M{"$set": bson.M{"list": list, "at": time.Now().UTC(), "by": actor(c).ID}}, options.UpdateOne().SetUpsert(true)); err != nil {
		dbError(c, err)
		return
	}
	if err := a.auditChange(ctx, c, "changed categories", "meta", "categories", strings.Join(list, ", "), map[string]any{"categories": before}, map[string]any{"categories": list}); err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, "Categories saved", list)
}
