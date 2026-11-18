package shop

import (
	"errors"
	"fmt"
	"log"
	"slices"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// How an order moves, and who moves it: the seller accepts, ships or rejects it; the buyer cancels it before it is
// accepted and says when it came. Only a received order can be rated.
var moves = map[string]struct {
	from []string
	by   string // seller or buyer
	verb string
}{
	"accepted":  {[]string{"placed"}, "seller", "accepted"},
	"rejected":  {[]string{"placed", "accepted"}, "seller", "turned down"},
	"shipped":   {[]string{"accepted"}, "seller", "sent"},
	"cancelled": {[]string{"placed"}, "buyer", "cancelled"},
	"received":  {[]string{"accepted", "shipped"}, "buyer", "received"},
}

// OrderInput is a buyer's order: pieces of one or more of a listing's variants.
type OrderInput struct {
	ListingID string `json:"listingId"`
	Lines     []struct {
		VariantID string `json:"variantId"`
		Qty       int64  `json:"qty"`
	} `json:"lines"`
	Note string `json:"note"`
}

// placeOrder: POST /orders. It counts toward "ordered" and trending, and tells the seller.
func (s *Service) placeOrder(c *gin.Context) {
	v := s.host.Viewer(c)
	if !v.CanBuy || v.CompanyID == "" {
		fail(c, 403, "Your role does not allow ordering on the AnnexOne Shop")
		return
	}
	var in OrderInput
	if err := c.ShouldBindJSON(&in); err != nil {
		fail(c, 400, "Invalid order")
		return
	}
	in.Note = strings.TrimSpace(in.Note)
	if len(in.Lines) < 1 || len(in.Lines) > maxVariants || len(in.Note) > 1000 {
		fail(c, 400, "Order 1–20 variants, with a note of up to 1,000 characters")
		return
	}
	ctx := c.Request.Context()
	var l Listing
	if err := s.col("listings").FindOne(ctx, bson.M{"_id": in.ListingID, "act": true}).Decode(&l); err != nil {
		dbFail(c, err)
		return
	}
	if l.Seller == v.CompanyID {
		fail(c, 409, "This is your own listing")
		return
	}
	o := Order{ID: uuid.NewString(), Listing: l.ID, Title: l.Title, Metal: l.Metal, Seller: l.Seller, SellerName: l.SellerName, Buyer: v.CompanyID, BuyerName: v.CompanyName,
		BuyerCity: v.City, PlacedBy: v.UserName, Note: in.Note, Status: "placed"}
	if len(l.Images) > 0 {
		o.Image = l.Images[0]
	}
	onRequest := false
	for _, x := range in.Lines {
		i := slices.IndexFunc(l.Variants, func(y Variant) bool { return y.ID == x.VariantID })
		if i < 0 {
			fail(c, 409, "A variant you picked changed; open the listing again")
			return
		}
		va := l.Variants[i]
		if x.Qty < max(1, va.MinQty) || x.Qty > 1_000_000 {
			fail(c, 400, fmt.Sprintf("%s: order at least %d", va.Name, max(1, va.MinQty)))
			return
		}
		// The order's quantity picks the tier: its wastage and rate are what the line keeps.
		priced := va.at(x.Qty)
		unit := priced.unitPaise()
		onRequest = onRequest || unit == 0
		o.Lines = append(o.Lines, OrderLine{VariantID: va.ID, Name: va.Name, TouchBps: priced.TouchBps, WastageBps: priced.WastageBps, RatePaise: priced.RatePaise, RateUnit: priced.RateUnit, WeightMg: priced.WeightMg, UnitPaise: unit, Qty: x.Qty, AmountPaise: unit * x.Qty})
		o.TotalPaise += unit * x.Qty
	}
	if onRequest {
		o.TotalPaise = 0 // a line on request: the seller says the whole price
	}
	now := time.Now().UTC().Truncate(time.Millisecond)
	o.Code, o.CreatedAt, o.UpdatedAt = "SHP-"+strings.ToUpper(o.ID[:8]), now, now
	o.History = []Step{{Status: "placed", At: now, By: v.UserName}}
	if _, err := s.col("orders").InsertOne(ctx, o); err != nil {
		dbFail(c, err)
		return
	}
	if _, err := s.col("listings").UpdateOne(ctx, bson.M{"_id": l.ID}, bson.M{"$inc": bson.M{"st.o": 1, "hot": heat(heatOrder, now)}}); err != nil {
		log.Printf("shop: counting order %s on %s failed: %v", o.ID, l.ID, err)
	}
	s.notify(l.Seller, fmt.Sprintf("%s ordered %s on the AnnexOne Shop (%s)", v.CompanyName, l.Title, o.Code), "/shop?tab=selling")
	ok(c, 201, "Order "+o.Code+" sent to "+l.SellerName, o)
}

// listOrders: GET /orders?side=buying|selling&status=, the business's orders, newest first.
func (s *Service) listOrders(c *gin.Context) {
	v := s.host.Viewer(c)
	side := map[string]string{"buying": "buyer", "selling": "seller"}[c.DefaultQuery("side", "buying")]
	if side == "" {
		fail(c, 400, "Ask for buying or selling")
		return
	}
	filter := bson.M{side: v.CompanyID}
	if st := c.Query("status"); st != "" {
		filter["status"] = st
	}
	ctx := c.Request.Context()
	// ponytail: the latest 200 a side; page it when a business has more open at once.
	cur, err := s.col("orders").Find(ctx, filter, options.Find().SetSort(bson.D{{Key: "c_at", Value: -1}}).SetLimit(200))
	if err != nil {
		dbFail(c, err)
		return
	}
	rows := []Order{}
	if err = cur.All(ctx, &rows); err != nil {
		dbFail(c, err)
		return
	}
	ok(c, 200, fmt.Sprintf("%d orders", len(rows)), rows)
}

// moveOrder: POST /orders/:id {status, reason} moves an order on, as moves says, and tells the other side.
func (s *Service) moveOrder(c *gin.Context) {
	v := s.host.Viewer(c)
	var in struct {
		Status string `json:"status"`
		Reason string `json:"reason"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		fail(c, 400, "Say what the order is now")
		return
	}
	m, known := moves[in.Status]
	if !known {
		fail(c, 400, "An order is accepted, shipped, received, rejected or cancelled")
		return
	}
	if (m.by == "seller" && !v.CanSell) || (m.by == "buyer" && !v.CanBuy) {
		fail(c, 403, "Your role does not allow this")
		return
	}
	in.Reason = strings.TrimSpace(in.Reason)
	if len(in.Reason) > 500 {
		fail(c, 400, "Keep the reason under 500 characters")
		return
	}
	now := time.Now().UTC().Truncate(time.Millisecond)
	set := bson.M{"status": in.Status, "u_at": now}
	if in.Reason != "" {
		set["why"] = in.Reason
	}
	var o Order
	err := s.col("orders").FindOneAndUpdate(c.Request.Context(), bson.M{"_id": c.Param("id"), m.by: v.CompanyID, "status": bson.M{"$in": m.from}},
		bson.M{"$set": set, "$push": bson.M{"hist": Step{Status: in.Status, At: now, By: v.UserName}}}, options.FindOneAndUpdate().SetReturnDocument(options.After)).Decode(&o)
	if errors.Is(err, mongo.ErrNoDocuments) {
		fail(c, 409, "This order cannot be "+m.verb+" now; reload it")
		return
	}
	if err != nil {
		dbFail(c, err)
		return
	}
	// An order that does not go ahead no longer counts as ordered.
	if in.Status == "rejected" || in.Status == "cancelled" {
		if _, e := s.col("listings").UpdateOne(c.Request.Context(), bson.M{"_id": o.Listing, "st.o": bson.M{"$gt": 0}}, bson.M{"$inc": bson.M{"st.o": -1}}); e != nil {
			log.Printf("shop: uncounting order %s failed: %v", o.ID, e)
		}
	}
	if m.by == "seller" {
		s.notify(o.Buyer, fmt.Sprintf("%s %s your AnnexOne Shop order %s", o.SellerName, m.verb, o.Code), "/shop?tab=buying")
	} else {
		s.notify(o.Seller, fmt.Sprintf("%s %s AnnexOne Shop order %s", o.BuyerName, m.verb, o.Code), "/shop?tab=selling")
	}
	ok(c, 200, "Order "+o.Code+" "+m.verb, o)
}

// rateOrder: POST /orders/:id/rate {stars, text}: the buyer of a received order rates it once. The rating's ID is the
// order's, so a second try is refused before anything is counted.
func (s *Service) rateOrder(c *gin.Context) {
	v := s.host.Viewer(c)
	if !v.CanBuy {
		fail(c, 403, "Your role does not allow this")
		return
	}
	var in struct {
		Stars int64  `json:"stars"`
		Text  string `json:"text"`
	}
	if err := c.ShouldBindJSON(&in); err != nil || in.Stars < 1 || in.Stars > 5 {
		fail(c, 400, "Give 1 to 5 stars")
		return
	}
	in.Text = strings.TrimSpace(in.Text)
	if len(in.Text) > 1000 {
		fail(c, 400, "Keep the review under 1,000 characters")
		return
	}
	ctx := c.Request.Context()
	var o Order
	if err := s.col("orders").FindOne(ctx, bson.M{"_id": c.Param("id"), "buyer": v.CompanyID}).Decode(&o); err != nil {
		dbFail(c, err)
		return
	}
	if o.Status != "received" {
		fail(c, 409, "Rate an order once it has come: mark it received first")
		return
	}
	r := Rating{ID: o.ID, Listing: o.Listing, Seller: o.Seller, Buyer: o.Buyer, BuyerName: v.CompanyName, Stars: in.Stars, Text: in.Text, At: time.Now().UTC().Truncate(time.Millisecond)}
	if _, err := s.col("ratings").InsertOne(ctx, r); mongo.IsDuplicateKeyError(err) {
		fail(c, 409, "You rated this order already")
		return
	} else if err != nil {
		dbFail(c, err)
		return
	}
	if _, err := s.col("orders").UpdateOne(ctx, bson.M{"_id": o.ID}, bson.M{"$set": bson.M{"rated": in.Stars}}); err != nil {
		log.Printf("shop: marking order %s rated failed: %v", o.ID, err)
	}
	// One pipeline update adds the stars and works out the sorting rating from the new totals, so two ratings at once
	// cannot overwrite each other.
	_, err := s.col("listings").UpdateOne(ctx, bson.M{"_id": o.Listing}, bson.A{
		bson.M{"$set": bson.M{"st.rs": bson.M{"$add": bson.A{"$st.rs", in.Stars}}, "st.rn": bson.M{"$add": bson.A{"$st.rn", 1}}}},
		bson.M{"$set": bson.M{"stars": bson.M{"$divide": bson.A{bson.M{"$add": bson.A{"$st.rs", priorStars * priorCount}}, bson.M{"$add": bson.A{"$st.rn", priorCount}}}}}},
	})
	if err != nil {
		log.Printf("shop: counting rating %s failed: %v", o.ID, err)
	}
	s.notify(o.Seller, fmt.Sprintf("%s rated %s %d of 5 on the AnnexOne Shop", v.CompanyName, o.Title, in.Stars), "/shop/"+o.Listing)
	o.Rated = in.Stars
	ok(c, 200, "Thank you: your rating is on the listing", o)
}
