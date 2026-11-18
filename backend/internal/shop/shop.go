// Package shop is the AnnexOne Shop: one marketplace where every business on the server lists its products and buys
// from the others, with its own database, its own image files and its own ranking (rank.go). It knows nothing of the
// app around it but what Host hands it, so it can move to an application of its own: give it a MongoDB database, a
// folder for photos and a Host, and mount Routes behind your own sign-in.
//
//	listings  what sellers list: a product's photos and description, its category and metal, and variants (touch,
//	          wastage, rate, weight, price), with views, searches, orders and ratings counted on it
//	orders    one buyer's order of one listing's variants, moving placed → accepted → shipped → received (or rejected,
//	          cancelled); a received order may be rated once
//	ratings   one per received order (its ID), 1–5 stars and a few words
//	images    the photos listings show, kept under dir/<seller>/; any signed-in business may open them
//	seen      one view per business, listing and day, so opening a page again does not count again (expires itself)
package shop

import (
	"context"
	"errors"
	"log"
	"time"

	"github.com/gin-gonic/gin"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// Viewer is who calls, as the host knows them. Listings and orders belong to a business (CompanyID), never a person.
type Viewer struct {
	CompanyID   string
	CompanyName string
	City        string
	UserName    string
	// Root: the host's root account. Its listings carry the Verified badge and always come first; it may give the badge to
	// other listings too.
	Root bool
	// CanSell lists products and answers orders; CanBuy places orders and rates them.
	CanSell bool
	CanBuy  bool
}

// Host is what the shop needs from the application it runs in.
type Host struct {
	// Viewer is the signed-in caller of a request that passed the host's own sign-in.
	Viewer func(c *gin.Context) Viewer
	// Categories is the list a listing's category is one of, in its order.
	Categories func(ctx context.Context) []string
	// Notify tells a business something in the host's own notifications, with the page it opens; nil: no notifications.
	Notify func(companyID, text, link string)
}

// Service is the shop on one database and one folder of photos.
type Service struct {
	db   *mongo.Database
	dir  string
	host Host
}

// New makes the shop. dir holds its photos.
func New(db *mongo.Database, dir string, host Host) *Service {
	return &Service{db: db, dir: dir, host: host}
}

func (s *Service) col(name string) *mongo.Collection { return s.db.Collection(name) }

// EnsureIndexes makes the indexes every list and sort uses; run it once at start-up.
func (s *Service) EnsureIndexes(ctx context.Context) error {
	idx := func(keys bson.D) mongo.IndexModel { return mongo.IndexModel{Keys: keys} }
	// Every sort starts with the Verified badge (rank.go), on active listings.
	sorted := func(field string, order int) mongo.IndexModel {
		return idx(bson.D{{Key: "act", Value: 1}, {Key: "ver", Value: -1}, {Key: field, Value: order}, {Key: "_id", Value: 1}})
	}
	sets := map[string][]mongo.IndexModel{
		"listings": {sorted("hot", -1), sorted("st.v", -1), sorted("st.s", -1), sorted("st.o", -1), sorted("stars", -1), sorted("c_at", -1),
			idx(bson.D{{Key: "seller", Value: 1}, {Key: "u_at", Value: -1}})},
		"orders":  {idx(bson.D{{Key: "buyer", Value: 1}, {Key: "c_at", Value: -1}}), idx(bson.D{{Key: "seller", Value: 1}, {Key: "c_at", Value: -1}})},
		"ratings": {idx(bson.D{{Key: "lst", Value: 1}, {Key: "at", Value: -1}})},
		"images":  {idx(bson.D{{Key: "co", Value: 1}})},
		"seen":    {{Keys: bson.D{{Key: "at", Value: 1}}, Options: options.Index().SetExpireAfterSeconds(int32((48 * time.Hour).Seconds()))}},
	}
	for name, models := range sets {
		if _, err := s.col(name).Indexes().CreateMany(ctx, models); err != nil {
			return err
		}
	}
	return nil
}

// Routes mounts the shop on g (the host's /api/shop), which the host's sign-in already guards.
//
//	GET    /listings              the shop: ?q= &category= (or &cats=a,b) &metal= &seller= &sort= (rank.go) &limit= &offset=
//	GET    /listings/:id          one listing with its latest ratings; counts a view
//	POST   /listings              list a product (sellers)
//	PATCH  /listings/:id          change your listing
//	DELETE /listings/:id          take your listing off the shop
//	POST   /listings/:id/verify   {verified}: root gives or takes the Verified badge
//	GET    /mine                  your listings, paused ones too
//	POST   /images                a photo for a listing (multipart file)
//	GET    /images/:id            a listing's photo
//	GET    /orders                ?side=buying|selling: your orders
//	POST   /orders                {listingId, lines: [{variantId, qty}], note}: order
//	POST   /orders/:id            {status, reason}: move an order on (orders.go says who may)
//	POST   /orders/:id/rate       {stars, text}: rate a received order, once
func (s *Service) Routes(g *gin.RouterGroup) {
	g.GET("/listings", s.listListings)
	g.GET("/listings/:id", s.getListing)
	g.POST("/listings", s.createListing)
	g.PATCH("/listings/:id", s.updateListing)
	g.DELETE("/listings/:id", s.deleteListing)
	g.POST("/listings/:id/verify", s.verifyListing)
	g.GET("/mine", s.myListings)
	g.POST("/images", s.uploadImage)
	g.GET("/images/:id", s.getImage)
	g.GET("/orders", s.listOrders)
	g.POST("/orders", s.placeOrder)
	g.POST("/orders/:id", s.moveOrder)
	g.POST("/orders/:id/rate", s.rateOrder)
}

// DropSeller takes a business the host deleted off the shop: its listings and photos. Orders stay, as the other party's
// history; they keep the names and lines they were placed with.
func (s *Service) DropSeller(ctx context.Context, companyID string) error {
	if companyID == "" {
		return nil
	}
	if _, err := s.col("listings").DeleteMany(ctx, bson.M{"seller": companyID}); err != nil {
		return err
	}
	if _, err := s.col("images").DeleteMany(ctx, bson.M{"co": companyID}); err != nil {
		return err
	}
	return s.dropFiles(companyID)
}

// notify tells a business something, when the host takes notifications.
func (s *Service) notify(companyID, text, link string) {
	if s.host.Notify != nil && companyID != "" {
		s.host.Notify(companyID, text, link)
	}
}

// Every reply is {message, data} (ok) or {error} (fail), as the host's own API answers.
func ok(c *gin.Context, status int, message string, data any) {
	body := gin.H{"message": message}
	if data != nil {
		body["data"] = data
	}
	c.JSON(status, body)
}

func fail(c *gin.Context, status int, message string) {
	c.AbortWithStatusJSON(status, gin.H{"error": message})
}

// problem is a refusal the person can act on (422), as against a database failure.
type problem string

func (p problem) Error() string { return string(p) }

func dbFail(c *gin.Context, err error) {
	var p problem
	switch {
	case errors.As(err, &p):
		fail(c, 422, string(p))
	case errors.Is(err, mongo.ErrNoDocuments):
		fail(c, 404, "Not found on the AnnexOne Shop")
	default:
		log.Printf("shop: request %s failed: %v", c.Writer.Header().Get("X-Request-ID"), err)
		fail(c, 500, "The AnnexOne Shop could not save that; try again")
	}
}

// SellerListings is a business's listings, paused ones too, newest change first: the host's root console reads them.
func (s *Service) SellerListings(ctx context.Context, companyID string, skip, limit int64) ([]Listing, int64, error) {
	filter := bson.M{"seller": companyID}
	total, err := s.col("listings").CountDocuments(ctx, filter)
	if err != nil {
		return nil, 0, err
	}
	rows := []Listing{}
	cur, err := s.col("listings").Find(ctx, filter, options.Find().SetSort(bson.D{{Key: "u_at", Value: -1}, {Key: "_id", Value: 1}}).SetSkip(skip).SetLimit(limit))
	if err == nil {
		err = cur.All(ctx, &rows)
	}
	for i := range rows {
		rows[i] = shown(rows[i])
	}
	return rows, total, err
}

// CompanyOrders is the shop orders a business placed or took, newest first: the host's root console reads them.
func (s *Service) CompanyOrders(ctx context.Context, companyID string, skip, limit int64) ([]Order, int64, error) {
	filter := bson.M{"$or": bson.A{bson.M{"seller": companyID}, bson.M{"buyer": companyID}}}
	total, err := s.col("orders").CountDocuments(ctx, filter)
	if err != nil {
		return nil, 0, err
	}
	rows := []Order{}
	cur, err := s.col("orders").Find(ctx, filter, options.Find().SetSort(bson.D{{Key: "c_at", Value: -1}, {Key: "_id", Value: 1}}).SetSkip(skip).SetLimit(limit))
	if err == nil {
		err = cur.All(ctx, &rows)
	}
	return rows, total, err
}
