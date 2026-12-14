package app

import (
	"context"
	"fmt"
	"log"
	"strconv"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/redis/go-redis/v9"
	"go.mongodb.org/mongo-driver/v2/bson"
)

// lowStock says why a product is low, or nothing: its total stock at or under its minimum. The same test as
// the app's "Low stock" badge. Touch ranges are range groups now, each low on its own (lowRanges).
func lowStock(p Record, weight func(int64) string) []string {
	var total int64
	for _, s := range p.Stocks {
		total += s.WeightMg
	}
	why := []string{}
	if p.MinStockMg > 0 && total <= p.MinStockMg {
		why = append(why, fmt.Sprintf("%s in stock, minimum %s", weight(total), weight(p.MinStockMg)))
	}
	return why
}

// lowRack says why a rack is low, or nothing: its weight at or under its own low weight, or the default
// in Settings. An empty rack counts. A box (sold whole) and a rack counting pieces alone have no low weight.
// The same test as the app's isLowRack.
func lowRack(r Record, s Settings, weight func(int64) string) string {
	if r.Box || r.RackQty == "piece" {
		return ""
	}
	limit := r.MinStockMg
	if limit == 0 {
		limit = s.RackLowMg
	}
	if limit <= 0 || r.WeightMg > limit {
		return ""
	}
	held := "Empty"
	if r.WeightMg > 0 {
		held = weight(r.WeightMg)
	}
	return fmt.Sprintf("%s, low at %s", held, weight(limit))
}

// watchStock checks for low stock and low racks after every change to records (invoices, stock
// adjustments, racks, conversions), after a restore and after Settings (the low rack weight), once the
// change is saved.
// Only saves that can move stock count: of products, racks, bills and works (which may take their products' stock), and
// a record's stock, rack or conversion actions. A customer, expense or payment saved used to start the check too, which
// reads every product and rack of the company: at a few saves a second, a tenth of the API's work.
func (a *App) watchStock(c *gin.Context) {
	c.Next()
	p := c.FullPath()
	if c.Request.Method == "GET" || c.Writer.Status() >= 300 {
		return
	}
	moves := p == "/api/backups/:id/restore" || p == "/api/company/settings" || p == "/api/company"
	if strings.HasPrefix(p, "/api/records/") {
		moves = stockKinds[c.Param("kind")] || strings.HasSuffix(p, "/stock") || strings.HasSuffix(p, "/shift") || strings.HasSuffix(p, "/convert") || strings.HasSuffix(p, "/issue")
	}
	if moves {
		a.checkLowSoon(tenant(c))
	}
}

// stockKinds are the records whose saves can move a product's or rack's stock.
var stockKinds = map[string]bool{"products": true, "racks": true, "invoices": true, "retail": true, "works": true}

// checkLowSoon runs one check a few seconds after a run of changes, not one per change: a check reads every
// product and rack with a limit, and scanning stock in makes many changes a minute. It sees them all.
func (a *App) checkLowSoon(tid string) {
	if _, waiting := a.lowWait.LoadOrStore(tid, true); waiting {
		return
	}
	time.AfterFunc(10*time.Second, func() {
		a.lowWait.Delete(tid)
		safely("low stock check", func() { a.notifyLow(tid) })
	})
}

// lowItem is a record that is low and its line in the email.
type lowItem struct{ id, line string }

// lowNotice is one kind of low alert: its Redis set and the words of its email.
type lowNotice struct{ name, title, noun, intro, after string }

var (
	lowStockNotice = lowNotice{"low-stock", "Low stock", "product", "These products are at or under their minimum stock:", "You get one email each time a product goes low."}
	lowRackNotice  = lowNotice{"low-racks", "Low rack alert", "rack", "These racks are at or under their low weight:", "Open AnnexOne and press the bell at the top to fill each rack or remove it. You get one email each time a rack goes low."}
	lowRangeNotice = lowNotice{"low-ranges", "Range group low", "product", "These products hold their minimum stock or less in a range group, their touches in its range added together:", "Products, Range groups shows each group's products and touches. You get one email each time a product goes low in a group."}
)

// notifyLow emails the company about products and racks that have just gone low, in one email for each.
// ponytail: reads every product with a minimum and every rack after each change; narrow it to the changed ones past a few thousand.
func (a *App) notifyLow(tid string) {
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	var company Company
	if err := a.readCompany(ctx, tid, &company); err != nil {
		return
	}
	set := settingsOf(company)
	if !set.LowStockMail {
		return
	}
	weight := func(mg int64) string {
		return strconv.FormatFloat(float64(mg)/1000, 'f', set.WeightDecimals, 64) + " g"
	}
	if low, err := a.lowProducts(ctx, tid, weight); err != nil {
		log.Printf("low stock: reading products failed: %v", err)
	} else {
		a.mailLow(ctx, company, set, lowStockNotice, low)
	}
	if low, err := a.lowRacks(ctx, tid, set, weight); err != nil {
		log.Printf("low racks: reading racks failed: %v", err)
	} else {
		a.mailLow(ctx, company, set, lowRackNotice, low)
	}
	if low, err := a.lowRanges(ctx, company, weight); err != nil {
		log.Printf("low range groups: reading products failed: %v", err)
	} else {
		a.mailLow(ctx, company, set, lowRangeNotice, low)
	}
}

// lowProducts lists the products at or under a minimum.
func (a *App) lowProducts(ctx context.Context, tid string, weight func(int64) string) ([]lowItem, error) {
	products, err := a.findRecords(ctx, "products", bson.M{"tid": tid, "is_delete": bson.M{"$ne": true}, "min_wt": bson.M{"$gt": 0}})
	if err != nil {
		return nil, err
	}
	low := []lowItem{}
	for _, p := range products {
		if why := lowStock(p, weight); len(why) > 0 {
			low = append(low, lowItem{p.ID, fmt.Sprintf("- %s (%s, %s): %s", p.Name, p.Code, p.Metal, strings.Join(why, "; "))})
		}
	}
	return low, nil
}

// lowRacks lists the racks at or under their low weight. With no default in Settings, only racks with
// their own low weight can be.
func (a *App) lowRacks(ctx context.Context, tid string, set Settings, weight func(int64) string) ([]lowItem, error) {
	filter := bson.M{"tid": tid, "is_delete": bson.M{"$ne": true}}
	if set.RackLowMg == 0 {
		filter["min_wt"] = bson.M{"$gt": 0}
	}
	racks, err := a.findRecords(ctx, "racks", filter)
	if err != nil {
		return nil, err
	}
	low := []lowItem{}
	for _, r := range racks {
		if why := lowRack(r, set, weight); why != "" {
			low = append(low, lowItem{r.ID, fmt.Sprintf("- %s (%s): %s", r.Name, r.Code, why)})
		}
	}
	return low, nil
}

// lowKeep is how long Redis remembers what is low without a check: each check renews it, so only a company
// that changed nothing for that long is forgotten (and may get one email again), and a deleted one goes.
const lowKeep = 30 * 24 * time.Hour

// mailLow emails the company (Settings.MailTo, or its business email) about the listed records that have
// just gone low. Redis remembers which are low, so each one is emailed once each time it drops, and again
// only after it was back above its limit. The check is one round trip, however many records it covers.
func (a *App) mailLow(ctx context.Context, company Company, set Settings, n lowNotice, items []lowItem) {
	key := "annexprime:" + a.cfg.Database + ":" + n.name + ":" + company.ID
	known, err := a.redis.SMembers(ctx, key).Result()
	if err != nil {
		log.Printf("%s: %v", n.name, err)
		return
	}
	low := map[string]bool{}
	pipe := a.redis.Pipeline()
	added := make([]*redis.IntCmd, len(items))
	for i, x := range items {
		low[x.id] = true
		added[i] = pipe.SAdd(ctx, key, x.id)
	}
	// Records back above their limit (or deleted) can be emailed again when they next go low.
	for _, id := range known {
		if !low[id] {
			pipe.SRem(ctx, key, id)
		}
	}
	pipe.Expire(ctx, key, lowKeep)
	if _, err = pipe.Exec(ctx); err != nil {
		log.Printf("%s: %v", n.name, err)
		return
	}
	fresh, lines := []string{}, []string{}
	for i, x := range items {
		if added[i].Val() == 1 {
			fresh = append(fresh, x.id)
			lines = append(lines, x.line)
		}
	}
	if len(fresh) == 0 {
		return
	}
	to := set.MailTo
	if len(to) == 0 {
		to = []string{company.Email}
	}
	subject := fmt.Sprintf("%s: %d %s%s at %s", n.title, len(fresh), n.noun, map[bool]string{true: "", false: "s"}[len(fresh) == 1], strings.Join(strings.Fields(company.Name), " "))
	body := n.intro + "\r\n\r\n" + strings.Join(lines, "\r\n") + "\r\n\r\n" + n.after + " Change who gets these in AnnexOne: Settings, Notifications.\r\n"
	for _, addr := range to {
		if err = a.mail(addr, subject, body); err != nil {
			log.Printf("%s email to %s failed: %v", n.name, addr, err)
			// Not emailed: the next change tries again.
			_ = a.redis.SRem(ctx, key, fresh).Err()
		}
	}
}
