package app

import (
	"context"
	"log"
	"time"

	"annexprime/backend/internal/shop"

	"github.com/gin-gonic/gin"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// The AnnexOne Shop (package shop) runs on its own database (SHOP_MONGODB_DATABASE) and its own photo folder
// (SHOP_UPLOAD_DIR), and knows this app only through the Host below: who is signing in, the product categories, and
// the notifications. Moving it to an application of its own means giving it that Host there.

// shopBridge is what the shop asks of this app.
func (a *App) shopBridge() shop.Host {
	return shop.Host{Viewer: a.shopViewer, Categories: a.categories, Notify: a.shopNotify}
}

// shopViewer is the signed-in person's company on the shop. The root account's listings carry the Verified badge;
// those who may change products sell, those who may take orders buy.
func (a *App) shopViewer(c *gin.Context) shop.Viewer {
	u, tid := actor(c), tenant(c)
	var co Company
	if err := a.db.Collection("companies").FindOne(c.Request.Context(), bson.M{"_id": tid}, options.FindOne().SetProjection(bson.M{"name": 1, "city": 1})).Decode(&co); err != nil {
		log.Printf("shop: reading company %s failed: %v", tid, err)
	}
	return shop.Viewer{CompanyID: tid, CompanyName: co.Name, City: co.City, UserName: u.Name, Root: a.isRoot(u), CanSell: canWrite(u.Role, "products"), CanBuy: canWrite(u.Role, "orders")}
}

// shopNotify puts a shop event in a company's notifications (the bell), after the request that caused it.
func (a *App) shopNotify(tid, text, link string) {
	a.spawn("shop notice", func() {
		ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
		defer cancel()
		a.notice(ctx, tid, text, link, false)
		a.changed(tid, "shop", "")
	})
}
