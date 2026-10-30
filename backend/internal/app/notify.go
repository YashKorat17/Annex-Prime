package app

import (
	"context"
	"fmt"
	"log"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"go.mongodb.org/mongo-driver/v2/bson"
)

// lowStock says why a product is low, or nothing: its total stock at or under its minimum, or a stock
// group's stock at or under the group's minimum. The same test as the app's "Low stock" badge.
func lowStock(p Record, weight func(int64) string) []string {
	var total int64
	for _, s := range p.Stocks {
		total += s.WeightMg
	}
	why := []string{}
	if p.MinStockMg > 0 && total <= p.MinStockMg {
		why = append(why, fmt.Sprintf("%s in stock, minimum %s", weight(total), weight(p.MinStockMg)))
	}
	for _, g := range p.StockGroups {
		var held int64
		for _, s := range p.Stocks {
			if s.TouchBps >= g.MinTouchBps && s.TouchBps <= g.MaxTouchBps {
				held += s.WeightMg
			}
		}
		if g.MinStockMg > 0 && held <= g.MinStockMg {
			why = append(why, fmt.Sprintf("%s (touch %s–%s): %s, minimum %s", g.Name, touchLabel(g.MinTouchBps), touchLabel(g.MaxTouchBps), weight(held), weight(g.MinStockMg)))
		}
	}
	return why
}

// watchStock checks for low stock after every change to records (invoices, stock adjustments, racks,
// conversions) and after a restore, once the change is saved.
func (a *App) watchStock(c *gin.Context) {
	c.Next()
	if p := c.FullPath(); c.Request.Method != "GET" && c.Writer.Status() < 300 && (strings.HasPrefix(p, "/api/records/") || p == "/api/backups/:id/restore") {
		go a.notifyLowStock(tenant(c))
	}
}

// notifyLowStock emails the company (Settings.MailTo, or its business email) about products that have
// just gone low. Redis remembers which products are low, so each one is emailed once each time it drops,
// and again only after its stock was back above the minimum.
// ponytail: reads every product with a minimum after each change; narrow it to the changed products past a few thousand.
func (a *App) notifyLowStock(tid string) {
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	var company Company
	if err := a.db.Collection("companies").FindOne(ctx, bson.M{"_id": tid}).Decode(&company); err != nil {
		return
	}
	set := settingsOf(company)
	if !set.LowStockMail {
		return
	}
	weight := func(mg int64) string {
		return strconv.FormatFloat(float64(mg)/1000, 'f', set.WeightDecimals, 64) + " g"
	}
	products := []Record{}
	cur, err := a.db.Collection("records").Find(ctx, bson.M{"tid": tid, "kind": "products", "is_delete": bson.M{"$ne": true}, "$or": bson.A{bson.M{"min_wt": bson.M{"$gt": 0}}, bson.M{"st_grp.min_wt": bson.M{"$gt": 0}}}})
	if err == nil {
		err = cur.All(ctx, &products)
	}
	if err != nil {
		log.Printf("low stock: reading products failed: %v", err)
		return
	}
	key := "annexprime:" + a.cfg.Database + ":low-stock:" + tid
	known, err := a.redis.SMembers(ctx, key).Result()
	if err != nil {
		log.Printf("low stock: %v", err)
		return
	}
	low, fresh, lines := []string{}, []string{}, []string{}
	for _, p := range products {
		why := lowStock(p, weight)
		if len(why) == 0 {
			continue
		}
		low = append(low, p.ID)
		if added, e := a.redis.SAdd(ctx, key, p.ID).Result(); e == nil && added == 1 {
			fresh = append(fresh, p.ID)
			lines = append(lines, fmt.Sprintf("- %s (%s, %s): %s", p.Name, p.Code, p.Metal, strings.Join(why, "; ")))
		}
	}
	// Products back above their minimum (or deleted) can be emailed again when they next go low.
	for _, id := range known {
		if !slices.Contains(low, id) {
			a.redis.SRem(ctx, key, id)
		}
	}
	if len(fresh) == 0 {
		return
	}
	to := set.MailTo
	if len(to) == 0 {
		to = []string{company.Email}
	}
	subject := fmt.Sprintf("Low stock: %d product%s at %s", len(fresh), map[bool]string{true: "", false: "s"}[len(fresh) == 1], strings.Join(strings.Fields(company.Name), " "))
	body := "These products are at or under their minimum stock:\r\n\r\n" + strings.Join(lines, "\r\n") + "\r\n\r\nYou get one email each time a product goes low. Change who gets these in AnnexPrime: Settings, Notifications.\r\n"
	for _, addr := range to {
		if err = a.mail(addr, subject, body); err != nil {
			log.Printf("low stock email to %s failed: %v", addr, err)
			// Not emailed: the next change tries again.
			for _, id := range fresh {
				a.redis.SRem(ctx, key, id)
			}
		}
	}
}
