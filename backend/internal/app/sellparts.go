package app

import (
	"fmt"
	"slices"
	"strings"

	"github.com/google/uuid"
)

// The parts of a product's page on a shopping link (sell.go): its description, laid out in blocks, and its variants, what
// a buyer picks. Weights are milligrams, money paise, touch and wastage hundredths of a percent (9250 = 92.50%).

const (
	maxBlocks        = 20
	maxBlockText     = 2000
	maxTiers         = 10
	maxVariantWeight = int64(100_000_000) // 100 kg, one piece
)

// SellBlock is one part of a product's description: text, or text with a photo (one of the company's own images).
type SellBlock struct {
	Text  string `bson:"text,omitempty" json:"text"`
	Image string `bson:"img,omitempty" json:"image,omitempty"`
}

// Rate units: what a variant's rate is for. A gram or a kilogram of fine (of weight with no touch) needs the piece's
// weight to price a piece; a piece's rate is its price, whatever it weighs.
const (
	PerGram  = "g"
	PerKg    = "kg"
	PerPiece = "pc"
)

// SellTier is what a variant costs from MinQty pieces on: its own wastage and rate (0: the variant's own rate), so a
// bigger order can get a lower wastage or rate. The tier with the highest MinQty an order reaches applies.
type SellTier struct {
	MinQty     int64 `bson:"min" json:"minQty"`
	WastageBps int64 `bson:"wst,omitempty" json:"wastageBps"`
	RatePaise  int64 `bson:"rate,omitempty" json:"ratePaise"`
}

// SellVariant is one choice of a product. Its price is PricePaise a piece when set; otherwise the link works it out from
// the rate in its unit (a gram, a kilogram or a piece) and, by weight, one piece's weight, touch and wastage. The
// weight is optional: without it a weight-rated variant is priced on request. Tiers change the wastage and rate for
// bigger orders.
type SellVariant struct {
	ID         string     `bson:"id" json:"id"`
	Name       string     `bson:"name" json:"name"`                  // what the buyer reads: "92.5 touch · 10 g"
	TouchBps   int64      `bson:"touch,omitempty" json:"touchBps"`   // purity; 0 on an imitation metal
	WastageBps int64      `bson:"wst,omitempty" json:"wastageBps"`   // added to the touch: the fine charged
	RatePaise  int64      `bson:"rate,omitempty" json:"ratePaise"`   // a RateUnit of fine, or of weight when there is no touch; a piece
	RateUnit   string     `bson:"unit,omitempty" json:"rateUnit"`    // PerGram (blank too), PerKg or PerPiece
	Tiers      []SellTier `bson:"tiers,omitempty" json:"tiers"`      // by MinQty, lowest first
	WeightMg   int64      `bson:"wt,omitempty" json:"weightMg"`      // one piece
	PricePaise int64      `bson:"price,omitempty" json:"pricePaise"` // a fixed price a piece, in place of the worked-out one
	MinQty     int64      `bson:"min,omitempty" json:"minQty"`       // the fewest pieces an order takes; 0 is 1
	InStock    bool       `bson:"stk,omitempty" json:"inStock"`
}

// cleanBlocks tidies a description's parts and checks their length; it gives the parts kept and their photos.
func cleanBlocks(in []SellBlock) (blocks []SellBlock, images []string, err error) {
	if len(in) > maxBlocks {
		return nil, nil, fmt.Errorf("A description has up to %d parts", maxBlocks)
	}
	blocks, images = []SellBlock{}, []string{}
	for _, b := range in {
		b.Text, b.Image = strings.TrimSpace(b.Text), strings.TrimSpace(b.Image)
		if b.Text == "" && b.Image == "" {
			continue
		}
		if len(b.Text) > maxBlockText {
			return nil, nil, fmt.Errorf("Keep each part of the description under %d characters", maxBlockText)
		}
		if b.Image != "" {
			images = append(images, b.Image)
		}
		blocks = append(blocks, b)
	}
	return blocks, images, nil
}

// cleanVariants tidies variants (names, IDs, units, quantity prices lowest first) and checks them; the error is for
// the person.
func cleanVariants(vs []SellVariant) error {
	ids := map[string]bool{}
	for i := range vs {
		x := &vs[i]
		x.Name = strings.Join(strings.Fields(x.Name), " ")
		// A variant keeps its ID across edits, so orders still name it; a new or repeated one gets its own.
		if x.ID == "" || len(x.ID) > 64 || ids[x.ID] {
			x.ID = uuid.NewString()
		}
		ids[x.ID] = true
		switch {
		case x.Name == "" || len(x.Name) > 80:
			return fmt.Errorf("Name each variant in 1–80 characters, such as 92.5 touch · 10 g")
		case x.TouchBps < 0 || x.TouchBps > 10000 || x.WastageBps < 0 || x.WastageBps > 10000:
			return fmt.Errorf("%s: touch and wastage run 0–100%%", x.Name)
		case x.RatePaise < 0 || x.RatePaise > maxMoney || x.PricePaise < 0 || x.PricePaise > maxMoney:
			return fmt.Errorf("%s: the rate or price is outside the supported range", x.Name)
		case x.WeightMg < 0 || x.WeightMg > maxVariantWeight:
			return fmt.Errorf("%s: the weight is outside 0–100 kg", x.Name)
		case x.MinQty < 0 || x.MinQty > 1_000_000:
			return fmt.Errorf("%s: the least order is outside the supported range", x.Name)
		case x.RateUnit != "" && x.RateUnit != PerGram && x.RateUnit != PerKg && x.RateUnit != PerPiece:
			return fmt.Errorf("%s: a rate is a gram, a kilogram or a piece", x.Name)
		case len(x.Tiers) > maxTiers:
			return fmt.Errorf("%s: up to %d quantity prices", x.Name, maxTiers)
		}
		if x.RateUnit == PerGram {
			x.RateUnit = "" // the default, as products saved before units
		}
		// Quantity prices: each from a quantity above the least order, once, lowest first.
		seen := map[int64]bool{}
		for _, t := range x.Tiers {
			switch {
			case t.MinQty < 2 || t.MinQty > 1_000_000 || t.MinQty <= x.MinQty || seen[t.MinQty]:
				return fmt.Errorf("%s: each quantity price starts at its own quantity, above the least order", x.Name)
			case t.WastageBps < 0 || t.WastageBps > 10000:
				return fmt.Errorf("%s: wastage runs 0–100%%", x.Name)
			case t.RatePaise < 0 || t.RatePaise > maxMoney:
				return fmt.Errorf("%s: a quantity rate is outside the supported range", x.Name)
			}
			seen[t.MinQty] = true
		}
		slices.SortFunc(x.Tiers, func(a, b SellTier) int { return int(a.MinQty - b.MinQty) })
	}
	return nil
}
