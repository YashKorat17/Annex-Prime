package shop

import "time"

// Weights are milligrams, money paise, touch and wastage hundredths of a percent (9250 = 92.50%), as in the host app.

// Listing is one product on the shop. A listing may come from one of the seller's products (ProductID, for their own
// reference) or be written here alone: a description and photos. Variants are what a buyer picks: one touch or
// another, one weight or another, each with its own wastage, rate and price.
type Listing struct {
	ID          string   `bson:"_id" json:"id"`
	Seller      string   `bson:"seller" json:"sellerId"`
	SellerName  string   `bson:"seller_n" json:"sellerName"`
	SellerCity  string   `bson:"seller_c,omitempty" json:"sellerCity,omitempty"`
	Verified    bool     `bson:"ver" json:"verified"`
	ProductID   string   `bson:"pro_id,omitempty" json:"productId,omitempty"`
	Title       string   `bson:"title" json:"title"`
	Description string   `bson:"desc,omitempty" json:"description"`
	Category    string   `bson:"cat,omitempty" json:"category"`
	Metal       string   `bson:"metal,omitempty" json:"metal"`
	Images      []string `bson:"imgs,omitempty" json:"images"`
	// Blocks are the description as the seller laid it out: paragraphs of text, some beside a photo. Description is
	// their text alone, for search and for listings saved before blocks.
	Blocks   []Block   `bson:"blks,omitempty" json:"blocks"`
	Variants []Variant `bson:"vars" json:"variants"`
	// Active: on the shop. A paused listing shows only to its seller.
	Active bool  `bson:"act" json:"active"`
	Stats  Stats `bson:"st" json:"stats"`
	// Hot is the trending score (rank.go), never sent; Stars is the rating the "Top rated" sort uses (a Bayesian average,
	// see bayes), Average the plain one shown.
	Hot       float64   `bson:"hot" json:"-"`
	Stars     float64   `bson:"stars" json:"-"`
	Average   float64   `bson:"-" json:"average"`
	From      int64     `bson:"-" json:"fromPaise"` // the lowest priced variant's price; 0: on request
	CreatedAt time.Time `bson:"c_at" json:"createdAt"`
	UpdatedAt time.Time `bson:"u_at" json:"updatedAt"`
}

// Block is one part of a listing's description: text, or text with a photo (one of the seller's shop photos).
type Block struct {
	Text  string `bson:"text,omitempty" json:"text"`
	Image string `bson:"img,omitempty" json:"image,omitempty"`
}

// Stats are what the shop counted on a listing.
type Stats struct {
	Views     int64 `bson:"v" json:"views"`    // businesses that opened it, once a day each
	Searches  int64 `bson:"s" json:"searches"` // searches it came up in, on their first page
	Orders    int64 `bson:"o" json:"orders"`   // orders placed, less those rejected or cancelled
	RatingSum int64 `bson:"rs" json:"-"`
	Ratings   int64 `bson:"rn" json:"ratings"`
}

// Rate units: what a variant's rate is for. A gram or a kilogram of fine (of weight with no touch) needs the piece's
// weight to price a piece; a piece's rate is its price, whatever it weighs.
const (
	PerGram  = "g"
	PerKg    = "kg"
	PerPiece = "pc"
)

// Tier is what a variant costs from MinQty pieces on: its own wastage and rate (0: the variant's own rate), so a
// bigger order can get a lower wastage or rate. The tier with the highest MinQty an order reaches applies.
type Tier struct {
	MinQty     int64 `bson:"min" json:"minQty"`
	WastageBps int64 `bson:"wst,omitempty" json:"wastageBps"`
	RatePaise  int64 `bson:"rate,omitempty" json:"ratePaise"`
}

// Variant is one choice of a listing. Its price is PricePaise a piece when set; otherwise the shop works it out from
// the rate in its unit (a gram, a kilogram or a piece) and, by weight, one piece's weight, touch and wastage
// (unitPaise). The weight is optional: without it a weight-rated variant is priced on request. Tiers change the
// wastage and rate for bigger orders.
type Variant struct {
	ID         string `bson:"id" json:"id"`
	Name       string `bson:"name" json:"name"`                  // what the buyer reads: "92.5 touch · 10 g"
	TouchBps   int64  `bson:"touch,omitempty" json:"touchBps"`   // purity; 0 on an imitation metal
	WastageBps int64  `bson:"wst,omitempty" json:"wastageBps"`   // added to the touch: the fine charged
	RatePaise  int64  `bson:"rate,omitempty" json:"ratePaise"`   // a RateUnit of fine, or of weight when there is no touch; a piece
	RateUnit   string `bson:"unit,omitempty" json:"rateUnit"`    // PerGram (blank too), PerKg or PerPiece
	Tiers      []Tier `bson:"tiers,omitempty" json:"tiers"`      // by MinQty, lowest first
	WeightMg   int64  `bson:"wt,omitempty" json:"weightMg"`      // one piece
	PricePaise int64  `bson:"price,omitempty" json:"pricePaise"` // a fixed price a piece, in place of the worked-out one
	MinQty     int64  `bson:"min,omitempty" json:"minQty"`       // the fewest pieces an order takes; 0 is 1
	InStock    bool   `bson:"stk,omitempty" json:"inStock"`
}

// Order is one buyer's order of one listing. Its lines keep the variant as it was when ordered, so changing the listing
// later never changes an order.
type Order struct {
	ID         string      `bson:"_id" json:"id"`
	Code       string      `bson:"code" json:"code"`
	Listing    string      `bson:"lst" json:"listingId"`
	Title      string      `bson:"title" json:"title"`
	Image      string      `bson:"img,omitempty" json:"image,omitempty"`
	Metal      string      `bson:"metal,omitempty" json:"metal,omitempty"`
	Seller     string      `bson:"seller" json:"sellerId"`
	SellerName string      `bson:"seller_n" json:"sellerName"`
	Buyer      string      `bson:"buyer" json:"buyerId"`
	BuyerName  string      `bson:"buyer_n" json:"buyerName"`
	BuyerCity  string      `bson:"buyer_c,omitempty" json:"buyerCity,omitempty"`
	PlacedBy   string      `bson:"by_n,omitempty" json:"placedBy,omitempty"`
	Lines      []OrderLine `bson:"lines" json:"lines"`
	TotalPaise int64       `bson:"total" json:"totalPaise"` // 0 with a line on request: the seller says the price
	Note       string      `bson:"note,omitempty" json:"note,omitempty"`
	Status     string      `bson:"status" json:"status"`                   // placed, accepted, shipped, received, rejected or cancelled
	Reason     string      `bson:"why,omitempty" json:"reason,omitempty"`  // why it was rejected or cancelled
	Rated      int64       `bson:"rated,omitempty" json:"rated,omitempty"` // the stars the buyer gave it
	History    []Step      `bson:"hist" json:"history"`
	CreatedAt  time.Time   `bson:"c_at" json:"createdAt"`
	UpdatedAt  time.Time   `bson:"u_at" json:"updatedAt"`
}

// OrderLine is one variant ordered, as it was then.
type OrderLine struct {
	VariantID   string `bson:"var" json:"variantId"`
	Name        string `bson:"name" json:"name"`
	TouchBps    int64  `bson:"touch,omitempty" json:"touchBps"`
	WastageBps  int64  `bson:"wst,omitempty" json:"wastageBps"`
	RatePaise   int64  `bson:"rate,omitempty" json:"ratePaise"`
	RateUnit    string `bson:"unit,omitempty" json:"rateUnit"`
	WeightMg    int64  `bson:"wt,omitempty" json:"weightMg"`
	UnitPaise   int64  `bson:"unit,omitempty" json:"unitPaise"`
	Qty         int64  `bson:"qty" json:"qty"`
	AmountPaise int64  `bson:"amt,omitempty" json:"amountPaise"`
}

// Step is one move of an order, by whom (a person's name, of the business that moved it).
type Step struct {
	Status string    `bson:"status" json:"status"`
	At     time.Time `bson:"at" json:"at"`
	By     string    `bson:"by,omitempty" json:"by,omitempty"`
}

// Rating is a buyer's word on a received order; its ID is the order's, so an order is rated once.
type Rating struct {
	ID        string    `bson:"_id" json:"id"`
	Listing   string    `bson:"lst" json:"listingId"`
	Seller    string    `bson:"seller" json:"-"`
	Buyer     string    `bson:"buyer" json:"-"`
	BuyerName string    `bson:"buyer_n" json:"buyerName"`
	Stars     int64     `bson:"stars" json:"stars"`
	Text      string    `bson:"text,omitempty" json:"text"`
	At        time.Time `bson:"at" json:"at"`
}

// Image is one listing photo; its file is dir/<Company>/<ID><ext>.
type Image struct {
	ID      string    `bson:"_id" json:"id"`
	Company string    `bson:"co" json:"-"`
	Type    string    `bson:"type" json:"type"`
	Size    int64     `bson:"size" json:"size"`
	File    string    `bson:"file" json:"-"`
	Thumb   string    `bson:"thumb,omitempty" json:"-"` // the small copy lists show (?size=thumb); blank: the file itself
	At      time.Time `bson:"at" json:"-"`
}
