package app

import (
	"context"
	"errors"
	"fmt"
	"log"

	"github.com/gin-gonic/gin"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// Link orders in Orders (since v1.21). Orders has two tabs: Received, the orders customers placed with the business
// (those made by accepting a shopping link's web order carry a Link order tag and show its buyer, delivery address and
// payment), and Sent, the business's own purchase orders and the orders it placed on other businesses' shopping links
// while signed in with its AnnexOne account.

// webOrderOf: GET /web-orders/of/:order, the web order an order was made from, for its page: who ordered, where it
// goes, how it is paid and its tracking page.
func (a *App) webOrderOf(c *gin.Context) {
	if !requireRead(c, "orders") {
		return
	}
	ctx := c.Request.Context()
	var w WebOrder
	err := a.db.Collection("web_orders").FindOne(ctx, bson.M{"tid": tenant(c), "ord_id": c.Param("order")}).Decode(&w)
	if errors.Is(err, mongo.ErrNoDocuments) {
		fail(c, 404, "This order did not come from a shopping link")
		return
	}
	if err != nil {
		dbError(c, err)
		return
	}
	out := gin.H{"id": w.ID, "code": w.Code, "track": w.Track, "linkName": w.LinkName, "kind": w.Kind, "buyer": w.Buyer, "note": w.Note, "match": w.Match, "annexName": w.AnnexName,
		"account": w.ShopperID != "", "totalPaise": w.TotalPaise, "paidPaise": a.webPaid(ctx, []WebOrder{w})[w.ID], "createdAt": w.CreatedAt, "lines": w.Lines}
	if w.Pay != nil {
		pay := gin.H{"state": w.Pay.State, "amountPaise": w.Pay.AmountPaise}
		if w.Pay.Paid != nil {
			pay["at"], pay["mode"], pay["ref"] = w.Pay.Paid.At, w.Pay.Paid.Mode, cmpOr(w.Pay.Paid.Ref, w.Pay.Order)
		}
		out["pay"] = pay
	}
	var asks []PayLink
	if cur, e := a.db.Collection("pay_links").Find(ctx, bson.M{"tid": w.TenantID, "web_id": w.ID}, options.Find().SetSort(bson.D{{Key: "c_at", Value: -1}}).SetLimit(10)); e == nil && cur.All(ctx, &asks) == nil {
		list := []gin.H{}
		for _, l := range asks {
			list = append(list, gin.H{"code": l.Code, "amountPaise": l.AmountPaise, "status": l.shown().Status})
		}
		out["payLinks"] = list
	}
	ok(c, 200, w.Code, out)
}

// sentWebOrders: GET /web-orders/sent, the orders this company placed on other businesses' shopping links signed in
// with its AnnexOne account, newest first, each with its seller and tracking page.
func (a *App) sentWebOrders(c *gin.Context) {
	if !requireRead(c, "orders") {
		return
	}
	ctx := c.Request.Context()
	cur, err := a.db.Collection("web_orders").Find(ctx, bson.M{"by_tid": tenant(c)}, options.Find().SetSort(bson.D{{Key: "c_at", Value: -1}}).SetLimit(200))
	rows := []WebOrder{}
	if err == nil {
		err = cur.All(ctx, &rows)
	}
	if err != nil {
		dbError(c, err)
		return
	}
	sellers := map[string]string{}
	paid := a.webPaid(ctx, rows)
	out := make([]gin.H, 0, len(rows))
	for _, w := range rows {
		if _, known := sellers[w.TenantID]; !known {
			var co Company
			if a.readCompany(ctx, w.TenantID, &co) == nil {
				sellers[w.TenantID] = co.Name
			}
		}
		var pieces, mg int64
		for _, l := range w.Lines {
			pieces, mg = pieces+l.Pieces, mg+l.WeightMg
		}
		row := gin.H{"code": w.Code, "track": w.Track, "seller": sellers[w.TenantID], "linkName": w.LinkName, "kind": w.Kind, "metal": w.Metal, "status": a.webStatus(ctx, w),
			"totalPaise": w.TotalPaise, "paidPaise": paid[w.ID], "items": len(w.Lines), "pieces": pieces, "weightMg": mg, "createdAt": w.CreatedAt}
		if w.Pay != nil {
			row["pay"] = w.Pay.State
		}
		out = append(out, row)
	}
	ok(c, 200, fmt.Sprintf("%d orders", len(out)), out)
}

// linkOrdersOnce marks the orders made from web orders before v1.21 with their web order (Record.WebOrderID), once.
func (a *App) linkOrdersOnce(ctx context.Context) {
	cur, err := a.db.Collection("web_orders").Find(ctx, bson.M{"ord_id": bson.M{"$gt": ""}}, options.Find().SetProjection(bson.M{"ord_id": 1, "tid": 1}))
	if err != nil {
		log.Printf("link orders: reading web orders failed: %v", err)
		return
	}
	var rows []WebOrder
	if err = cur.All(ctx, &rows); err != nil {
		log.Printf("link orders: reading web orders failed: %v", err)
		return
	}
	n := 0
	for _, w := range rows {
		res, e := a.col("orders").UpdateOne(ctx, bson.M{"_id": w.OrderID, "tid": w.TenantID, "web_ord": bson.M{"$exists": false}}, bson.M{"$set": bson.M{"web_ord": w.ID}})
		if e != nil {
			log.Printf("link orders: marking %s failed: %v", w.OrderID, e)
			continue
		}
		n += int(res.ModifiedCount)
	}
	if n > 0 {
		log.Printf("link orders: %d orders marked with their web order", n)
	}
}
