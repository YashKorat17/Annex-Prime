package shop

import (
	"math"
	"time"

	"go.mongodb.org/mongo-driver/v2/bson"
)

// How the shop ranks. Every sort puts Verified listings first (the root account's own, and those root gave the badge),
// then orders by one of these, newest first among equals:
//
//	trending   hot: views, searches and orders lately, each counting half as much every halfLife (see heat)
//	viewed     businesses that opened it, once a day each
//	searched   searches it came up in
//	ordered    orders placed, less those rejected or cancelled
//	rating     stars: the Bayesian average (bayes), so one 5-star order does not beat forty 4.8-star ones
//	new        when it was listed
var sorts = map[string]string{"trending": "hot", "viewed": "st.v", "searched": "st.s", "ordered": "st.o", "rating": "stars", "new": "c_at"}

// sortBy is a listing query's sort: the badge, the chosen order (trending when unknown), then the newest.
func sortBy(name string) bson.D {
	field, known := sorts[name]
	if !known {
		field = "hot"
	}
	order := bson.D{{Key: "ver", Value: -1}, {Key: field, Value: -1}}
	if field != "c_at" {
		order = append(order, bson.E{Key: "c_at", Value: -1})
	}
	return append(order, bson.E{Key: "_id", Value: 1})
}

// What each thing a business does with a listing adds to its trending score, before time weighs it.
const (
	heatView   = 1.0
	heatSearch = 0.25
	heatOrder  = 10.0
)

// halfLife: a view or order counts half as much toward trending after three days.
const halfLife = 72 * time.Hour

var epoch = time.Date(2026, 1, 1, 0, 0, 0, 0, time.UTC)

// heat is what something of weight w done now adds to a listing's hot score. Every listing's score decays at the same
// rate, so instead of decaying each one the shop weighs new events more as time goes on: hot = Σ w·2^((t−epoch)/halfLife)
// sorts exactly as the decayed scores do, and one $inc keeps it current.
// ponytail: float64 holds up to 2^1023, which heat reaches about 8 years after epoch (2034); before then rebase: divide
// every hot by 2^k and move epoch k half-lives on.
func heat(w float64, now time.Time) float64 {
	return w * math.Exp2(float64(now.Sub(epoch))/float64(halfLife))
}

// The rating every listing starts from, and how many ratings that prior counts as.
const (
	priorStars = 3.5
	priorCount = 3.0
)

// bayes is a listing's rating for sorting: its stars pulled toward priorStars until it has many ratings.
func bayes(sum, count int64) float64 {
	return (float64(sum) + priorStars*priorCount) / (float64(count) + priorCount)
}

// average is the plain average shown, 0 with no ratings.
func average(sum, count int64) float64 {
	if count == 0 {
		return 0
	}
	return math.Round(float64(sum)*10/float64(count)) / 10
}

// share is a × b ÷ c rounded half up, for non-negative a, b and positive c.
func share(a, b, c int64) int64 { return (a*b + c/2) / c }

// at is the variant as an order of qty pieces prices it: the wastage and rate of the highest tier qty reaches.
func (v Variant) at(qty int64) Variant {
	best := int64(0)
	for _, t := range v.Tiers {
		if t.MinQty > best && qty >= t.MinQty {
			best = t.MinQty
			v.WastageBps = t.WastageBps
			if t.RatePaise > 0 {
				v.RatePaise = t.RatePaise
			}
		}
	}
	return v
}

// unitPaise is what one piece of a variant costs: its fixed price; else, rated by the piece, the rate; else its fine
// (weight × (touch + wastage)) at the rate a gram or a kilogram of fine, or weight × rate with no touch (an imitation
// metal). 0: price on request (no rate, or a weight-rated variant without its weight).
func (v Variant) unitPaise() int64 {
	if v.PricePaise > 0 {
		return v.PricePaise
	}
	if v.RatePaise <= 0 {
		return 0
	}
	if v.RateUnit == PerPiece {
		return v.RatePaise
	}
	if v.WeightMg <= 0 {
		return 0
	}
	per := int64(1000) // milligrams in a gram
	if v.RateUnit == PerKg {
		per = 1_000_000
	}
	if v.TouchBps <= 0 {
		return share(v.WeightMg, v.RatePaise, per)
	}
	fine := share(v.WeightMg, v.TouchBps+v.WastageBps, 10000)
	return share(fine, v.RatePaise, per)
}

// fromPaise is the lowest priced variant's price, for "from ₹…", at its best tier; 0 when none has a price.
func fromPaise(vs []Variant) int64 {
	var low int64
	for _, v := range vs {
		for _, q := range append([]int64{max(1, v.MinQty)}, tierQtys(v)...) {
			if p := v.at(q).unitPaise(); p > 0 && (low == 0 || p < low) {
				low = p
			}
		}
	}
	return low
}

func tierQtys(v Variant) []int64 {
	out := make([]int64, len(v.Tiers))
	for i, t := range v.Tiers {
		out[i] = t.MinQty
	}
	return out
}

// shown fills what a listing's reply works out: its average and its lowest price.
func shown(l Listing) Listing {
	l.Average, l.From = average(l.Stats.RatingSum, l.Stats.Ratings), fromPaise(l.Variants)
	if l.Images == nil {
		l.Images = []string{}
	}
	if l.Blocks == nil {
		l.Blocks = []Block{}
	}
	return l
}
