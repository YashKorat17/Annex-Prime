package app

import (
	"strings"
	"unicode/utf8"

	"github.com/google/uuid"
)

// A product's retail price (Products → Retail price): what a retail bill starts a line of it with. Its wastage goes on
// the touch (the metal's value is the fine rate × (touch + wastage) a gram), and its rate counts one of three ways:
//
//	""      labour a gram, on top of the metal's value (net × rate)
//	"pc"    labour a piece, on top of the metal's value (pieces × rate)
//	"fixed" a fixed price a piece, the metal's value left out (pieces × rate)
//
// Variants (a size, a design) carry their own wastage, rate and way, and may name a weight. Statistics counts a retail
// line's profit as what it sold for, less what it cost: the metal at the product's purchase wastage and its purchase rate.

const (
	maxRetailVariants = 50
	maxVariantName    = 60
)

// RetailPrice is a product's retail price and its variants.
type RetailPrice struct {
	WastageBps int64           `bson:"wst,omitempty" json:"wastageBps"`
	RatePaise  int64           `bson:"rate,omitempty" json:"ratePaise"`
	RateMilli  int64           `bson:"rate_m,omitempty" json:"rateMilli,omitempty"`
	Unit       string          `bson:"u,omitempty" json:"unit"`
	Variants   []RetailVariant `bson:"vars,omitempty" json:"variants"`
}

// RetailVariant is one variant of a product's retail price.
type RetailVariant struct {
	ID         string `bson:"id" json:"id"`
	Name       string `bson:"n" json:"name"`
	WastageBps int64  `bson:"wst,omitempty" json:"wastageBps"`
	RatePaise  int64  `bson:"rate,omitempty" json:"ratePaise"`
	RateMilli  int64  `bson:"rate_m,omitempty" json:"rateMilli,omitempty"`
	Unit       string `bson:"u,omitempty" json:"unit"`
	WeightMg   int64  `bson:"wt,omitempty" json:"weightMg"`
}

func validRetailUnit(u string) bool { return u == "" || u == "pc" || u == "fixed" }

// cleanRetailPrice checks a product's retail price; nothing set is none (nil).
func cleanRetailPrice(in *RetailPrice) (*RetailPrice, error) {
	if in == nil {
		return nil, nil
	}
	out := RetailPrice{WastageBps: in.WastageBps, RatePaise: in.RatePaise, RateMilli: in.RateMilli, Unit: in.Unit, Variants: []RetailVariant{}}
	normalizeRate(&out.RatePaise, &out.RateMilli)
	check := func(wst, rateM, wt int64, unit string) error {
		if wst < 0 || wst > 10000 || rateM < 0 || rateM > maxMoney*10 || wt < 0 || wt > maxWeight || !validRetailUnit(unit) {
			return businessError("Retail price: wastage is 0–100%, a rate and weight zero or more, by the gram, the piece or a fixed price")
		}
		return nil
	}
	if err := check(out.WastageBps, rateMilliOf(out.RatePaise, out.RateMilli), 0, out.Unit); err != nil {
		return nil, err
	}
	if len(in.Variants) > maxRetailVariants {
		return nil, businessError("A product has up to 50 retail variants")
	}
	names := map[string]bool{}
	for _, v := range in.Variants {
		v.Name = strings.Join(strings.Fields(v.Name), " ")
		if v.Name == "" && v.RatePaise == 0 && v.RateMilli == 0 && v.WastageBps == 0 && v.WeightMg == 0 {
			continue
		}
		if v.Name == "" || utf8.RuneCountInString(v.Name) > maxVariantName {
			return nil, businessError("Name each retail variant, in up to 60 characters")
		}
		if names[strings.ToLower(v.Name)] {
			return nil, businessError("Two retail variants are named " + v.Name)
		}
		names[strings.ToLower(v.Name)] = true
		normalizeRate(&v.RatePaise, &v.RateMilli)
		if err := check(v.WastageBps, rateMilliOf(v.RatePaise, v.RateMilli), v.WeightMg, v.Unit); err != nil {
			return nil, err
		}
		if _, err := uuid.Parse(v.ID); err != nil {
			v.ID = uuid.NewString()
		}
		out.Variants = append(out.Variants, v)
	}
	if out.WastageBps == 0 && out.RatePaise == 0 && out.RateMilli == 0 && out.Unit == "" && len(out.Variants) == 0 {
		return nil, nil
	}
	return &out, nil
}

// priceRetail prices a retail line: the metal's value (net × fine rate × (touch + wastage), none on a fixed price)
// and its rate by the gram, the piece or a fixed price a piece (RetailUnit). Weight is rounded to gStep (Settings decimals).
func priceRetail(line *Line, gStep int64) error {
	if !validRetailUnit(line.RetailUnit) {
		line.RetailUnit = ""
	}
	calcMg := roundFine(line.NetWeightMg, gStep)
	rateM := retailRateMilli(*line)
	rm := rateMilliOf(line.RatePaise, line.RateMilli)
	metal := func() (int64, error) {
		if rateM > 0 && float64(calcMg)*float64(rateM)/10000.0 > float64(maxMoney) {
			return 0, businessError("Line total exceeds the supported amount")
		}
		return (calcMg*rateM + 5000) / 10000, nil
	}
	switch line.RetailUnit {
	case "pc", "fixed":
		if line.Pieces < 1 {
			return businessError("Enter the number of pieces for a rate a piece")
		}
		var value int64
		if line.RetailUnit == "pc" {
			v, err := metal()
			if err != nil {
				return err
			}
			value = v
		}
		if rm > 0 && float64(line.Pieces)*float64(rm)/10.0 > float64(maxMoney-value) {
			return businessError("Line total exceeds the supported amount")
		}
		line.AmountPaise = value + (line.Pieces*rm+5)/10
	default:
		if rateM+rm > 0 && float64(calcMg)*float64(rateM+rm)/10000.0 > float64(maxMoney) {
			return businessError("Line total exceeds the supported amount")
		}
		line.Pieces = max(line.Pieces, 0)
		line.AmountPaise = (calcMg*rateM+5000)/10000 + (calcMg*rm+5000)/10000
	}
	return nil
}
