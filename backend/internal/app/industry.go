package app

import (
	"slices"
	"strings"
)

// A company's industry (Company.Industry) is what kind of business it is: jewellery, clothing, catering… chosen on
// registering and on a new company, changed under Settings → Business. It decides what the business works in
// (jewellery: gold or silver; any other: General, with no touch or fine, counted as the industry counts), the
// categories a new company starts with, and the GST setup it is offered (Settings.GST): the usual slab and HSN or
// SAC, the common rates to pick from on a product, and the industry's own rules (clothing and footwear: a slab by
// the value a piece; restaurants and caterers: 5% without input tax credit, 18% with). The app mirrors this table
// (types.ts industries). Companies from before industries have none: industryOf reads one from what they work in.
//
// The rates are the common ones under GST 2.0 (from 22 September 2025); each product keeps its own slab, so a
// business sets a rate its goods differ in on the product.

// gstRate is one common rate of an industry: what it is for, its HSN or SAC, and its slab.
type gstRate struct {
	Label  string `json:"label"`
	HSN    string `json:"hsn"`
	TaxBps int64  `json:"taxBps"`
}

// industry is one row of the table.
type industry struct {
	Key   string
	Name  string
	Gold  bool   // works in gold or silver (jewellery); every other industry works in General
	Count string // how General counts its goods: g, kg or pcs
	// The GST setup a company of the industry starts with.
	TaxBps    int64
	HSN       string
	PriceSlab *PriceSlab // nil: none
	Food      bool       // restaurants and caterers: 5% without input tax credit, 18% with
	Rates     []gstRate
	// Categories a new company of the industry starts with (Settings → Metal and weights → Product categories).
	Categories []string
}

// apparelSlab: clothing and footwear up to ₹2,500 a piece (or pair) are taxed 5%, above it 18%.
var apparelSlab = PriceSlab{LimitPaise: 250000, LowBps: 500, HighBps: 1800}

var industries = []industry{
	{Key: "jewellery", Name: "Jewellery", Gold: true, Count: "g", TaxBps: 300, HSN: "7113",
		Rates:      []gstRate{{"Gold and silver jewellery", "7113", 300}, {"Gold bullion and coins", "7108", 300}, {"Silver bars and articles", "7106", 300}, {"Cut and polished diamonds", "7102", 25}, {"Making charges (job work)", "998892", 500}, {"Imitation jewellery", "7117", 300}},
		Categories: []string{"Rings", "Chains", "Bangles", "Earrings", "Necklaces", "Pendants", "Bracelets", "Coins"}},
	{Key: "clothing", Name: "Clothing & textiles", Count: "pcs", TaxBps: 500, HSN: "6109", PriceSlab: &apparelSlab,
		Rates:      []gstRate{{"Knitted garments (T-shirts, hosiery)", "6109", 500}, {"Woven garments (shirts, trousers)", "6205", 500}, {"Sarees and dress material", "5407", 500}, {"Cotton fabric", "5208", 500}, {"Stitching and tailoring", "998821", 500}},
		Categories: []string{"Shirts", "T-Shirts", "Trousers", "Jeans", "Kurtas", "Sarees", "Kurtis", "Dresses", "Kids Wear", "Fabrics"}},
	{Key: "footwear", Name: "Footwear", Count: "pcs", TaxBps: 500, HSN: "6403", PriceSlab: &apparelSlab,
		Rates:      []gstRate{{"Leather footwear", "6403", 500}, {"Textile and sports footwear", "6404", 500}, {"Rubber and plastic footwear", "6402", 500}, {"Shoe care and accessories", "3405", 1800}},
		Categories: []string{"Men's Shoes", "Women's Footwear", "Kids' Footwear", "Sandals", "Slippers", "Sports Shoes"}},
	{Key: "catering", Name: "Catering & events", Count: "pcs", TaxBps: 500, HSN: "996337", Food: true,
		Rates:      []gstRate{{"Outdoor catering, without input tax credit", "996337", 500}, {"Catering at specified premises, with input tax credit", "996337", 1800}, {"Event and decoration services", "998596", 1800}, {"Tent and furniture hire", "997319", 1800}},
		Categories: []string{"Veg Menu", "Non-Veg Menu", "Starters", "Main Course", "Desserts", "Beverages", "Live Counters", "Services"}},
	{Key: "restaurant", Name: "Restaurant & café", Count: "pcs", TaxBps: 500, HSN: "996331", Food: true,
		Rates:      []gstRate{{"Restaurant service, without input tax credit", "996331", 500}, {"Restaurant in a hotel over ₹7,500 a room night", "996331", 1800}, {"Packaged drinks and water", "2202", 1800}},
		Categories: []string{"Starters", "Main Course", "Breads", "Rice", "Desserts", "Beverages", "Combos"}},
	{Key: "grocery", Name: "Grocery & FMCG", Count: "kg", TaxBps: 500, HSN: "2106",
		Rates:      []gstRate{{"Unbranded rice, flour, pulses", "1006", 0}, {"Packaged food and snacks", "2106", 500}, {"Soaps, shampoo, toothpaste", "3401", 500}, {"Ghee, butter, cheese", "0405", 500}, {"Aerated drinks", "2202", 4000}},
		Categories: []string{"Staples", "Packaged Food", "Snacks", "Beverages", "Dairy", "Personal Care", "Household"}},
	{Key: "electronics", Name: "Electronics & appliances", Count: "pcs", TaxBps: 1800, HSN: "8516",
		Rates:      []gstRate{{"Televisions", "8528", 1800}, {"Air conditioners", "8415", 1800}, {"Refrigerators and washing machines", "8418", 1800}, {"Kitchen appliances", "8516", 1800}, {"Repair service", "998713", 1800}},
		Categories: []string{"Televisions", "Air Conditioners", "Refrigerators", "Washing Machines", "Kitchen Appliances", "Accessories"}},
	{Key: "mobile", Name: "Mobiles & accessories", Count: "pcs", TaxBps: 1800, HSN: "8517",
		Rates:      []gstRate{{"Mobile phones", "8517", 1800}, {"Chargers and adapters", "8504", 1800}, {"Earphones and speakers", "8518", 1800}, {"Cases and screen guards", "3926", 1800}, {"Mobile repair", "998713", 1800}},
		Categories: []string{"Smartphones", "Feature Phones", "Chargers", "Cases & Covers", "Earphones", "Screen Guards"}},
	{Key: "pharmacy", Name: "Pharmacy & medical", Count: "pcs", TaxBps: 500, HSN: "3004",
		Rates:      []gstRate{{"Medicines", "3004", 500}, {"Medical devices and diagnostics", "9018", 500}, {"Bandages and dressings", "3005", 500}, {"Health supplements", "2106", 500}},
		Categories: []string{"Tablets", "Syrups", "Injections", "Ointments", "Medical Devices", "Wellness"}},
	{Key: "cosmetics", Name: "Beauty & cosmetics", Count: "pcs", TaxBps: 1800, HSN: "3304",
		Rates:      []gstRate{{"Make-up and skin care", "3304", 1800}, {"Hair oil and shampoo", "3305", 500}, {"Perfumes", "3303", 1800}, {"Soaps", "3401", 500}, {"Salon services", "999721", 500}},
		Categories: []string{"Skin Care", "Hair Care", "Makeup", "Fragrances", "Bath & Body"}},
	{Key: "hardware", Name: "Hardware & building material", Count: "pcs", TaxBps: 1800, HSN: "8205",
		Rates:      []gstRate{{"Hand tools", "8205", 1800}, {"Screws, nuts and bolts", "7318", 1800}, {"Paints and varnishes", "3208", 1800}, {"Cement", "2523", 1800}, {"Pipes and fittings", "3917", 1800}},
		Categories: []string{"Tools", "Fasteners", "Paints", "Plumbing", "Electricals", "Building Material"}},
	{Key: "furniture", Name: "Furniture & home", Count: "pcs", TaxBps: 1800, HSN: "9403",
		Rates:      []gstRate{{"Furniture", "9403", 1800}, {"Seats and sofas", "9401", 1800}, {"Mattresses", "9404", 1800}, {"Home decor", "6913", 500}},
		Categories: []string{"Sofas", "Beds", "Tables", "Chairs", "Wardrobes", "Home Decor"}},
	{Key: "stationery", Name: "Books & stationery", Count: "pcs", TaxBps: 1800, HSN: "9608",
		Rates:      []gstRate{{"Printed books", "4901", 0}, {"Exercise books and notebooks", "4820", 0}, {"Pens", "9608", 1800}, {"Office paper", "4802", 1800}, {"Art and craft", "9609", 500}},
		Categories: []string{"Books", "Notebooks", "Pens", "Office Supplies", "Art & Craft"}},
	{Key: "automobile", Name: "Auto parts & service", Count: "pcs", TaxBps: 1800, HSN: "8708",
		Rates:      []gstRate{{"Motor vehicle parts", "8708", 1800}, {"Lubricants", "2710", 1800}, {"Tyres", "4011", 1800}, {"Batteries", "8507", 1800}, {"Vehicle service and repair", "998714", 1800}},
		Categories: []string{"Engine Parts", "Brakes", "Lubricants", "Tyres", "Batteries", "Accessories", "Service"}},
	{Key: "other", Name: "Other goods", Count: "g", TaxBps: 1800, Rates: []gstRate{}, Categories: []string{}},
}

// industryByKey is the industry of key, or none.
func industryByKey(key string) (industry, bool) {
	i := slices.IndexFunc(industries, func(x industry) bool { return x.Key == key })
	if i < 0 {
		return industry{}, false
	}
	return industries[i], true
}

// industryOf is the company's industry: its own, else what it works in says (gold or silver: jewellery; else other).
func industryOf(c Company) industry {
	if i, ok := industryByKey(c.Industry); ok {
		return i
	}
	if c.WorksIn == "gold" || c.WorksIn == "silver" {
		i, _ := industryByKey("jewellery")
		return i
	}
	i, _ := industryByKey("other")
	return i
}

// newIndustry checks what a new company (registering, or another company of an account) chose: its industry and,
// for jewellery, gold or silver. Clients from before industries send only worksIn: gold or silver is jewellery and
// general is other. countBy blank takes the industry's own. It answers what the company works in and how it counts.
func newIndustry(key, worksIn, countBy string) (ind industry, works, count string, msg string) {
	key, worksIn = strings.ToLower(strings.TrimSpace(key)), strings.ToLower(strings.TrimSpace(worksIn))
	if key == "" {
		switch worksIn {
		case "gold", "silver":
			key = "jewellery"
		case "general":
			key = "other"
		}
	}
	ind, ok := industryByKey(key)
	if !ok {
		return ind, "", "", "Choose what kind of business it is: jewellery, clothing, catering…"
	}
	if ind.Gold {
		if worksIn != "gold" && worksIn != "silver" {
			return ind, "", "", "A jewellery business works in gold or silver: choose one"
		}
		return ind, worksIn, "", ""
	}
	if countBy == "" {
		countBy = ind.Count
	}
	return ind, "general", countBy, ""
}

// startGST is the GST setup a new company of the industry starts with: registered (regular), the industry's slab and
// HSN, its slab by price and, for food, without input tax credit.
func startGST(ind industry, scheme string) *GSTSetup {
	g := &GSTSetup{Scheme: scheme, TaxBps: ind.TaxBps, HSN: ind.HSN}
	if ind.PriceSlab != nil {
		s := *ind.PriceSlab
		g.PriceSlab = &s
	}
	return g
}

var gstSchemes = []string{"", "composition", "none"}

// cleanGST checks the GST setup saved with the settings; nil stays nil (the industry's, see gstOf).
func cleanGST(g *GSTSetup) error {
	if g == nil {
		return nil
	}
	g.HSN = strings.TrimSpace(g.HSN)
	switch {
	case !slices.Contains(gstSchemes, g.Scheme):
		return businessError("GST registration is regular, composition or not registered")
	case g.TaxBps < 0 || g.TaxBps > 10000 || (g.HSN != "" && !validHSN(g.HSN)):
		return businessError("The usual GST slab is 0–100%, and the HSN or SAC code 4–8 digits")
	}
	if s := g.PriceSlab; s != nil && (s.LimitPaise < 100 || s.LimitPaise > maxMoney || s.LowBps < 0 || s.LowBps > 10000 || s.HighBps < 0 || s.HighBps > 10000) {
		return businessError("The slab by price needs a value a piece above ₹1 and two slabs of 0–100%")
	}
	return nil
}

// gstOf is the company's GST setup: its own, else its industry's (registered).
func gstOf(c Company) GSTSetup {
	if s := settingsOf(c); s.GST != nil {
		return *s.GST
	}
	return *startGST(industryOf(c), "")
}

// taxFree says the business may not charge GST on its bills: under the composition scheme (a bill of supply) or
// not registered.
func (g GSTSetup) taxFree() bool {
	return g.Scheme == "composition" || g.Scheme == "none"
}

// slabFor is a line's slab: a product taxed by price (Record.TaxByPrice) takes the low or the high slab by what one
// piece comes to (the line's taxable value over its pieces, the whole line when it has none); any other keeps its
// own. Mirrors types.ts lineSlab.
func (g GSTSetup) slabFor(l Line, byPrice bool, taxable int64) int64 {
	s := g.PriceSlab
	if !byPrice || s == nil {
		return l.TaxBps
	}
	each := taxable
	if l.Pieces > 1 {
		each = taxable / l.Pieces
	}
	if each > s.LimitPaise {
		return s.HighBps
	}
	return s.LowBps
}

// startIndustry sets a new company's industry, what it works in, its first metals, its GST setup and its first
// categories; the message says what to fix. A business with no GSTIN is not registered for GST.
func startIndustry(c *Company, key, worksIn, countBy string, gst *GSTSetup) string {
	ind, works, count, msg := newIndustry(key, worksIn, countBy)
	if msg != "" {
		return msg
	}
	if c.Settings = worksInSettings(works, count); c.Settings == nil {
		return "Choose what the business works in: gold, silver or general"
	}
	c.Industry, c.WorksIn = ind.Key, works
	if gst == nil {
		gst = startGST(ind, "")
	}
	if err := cleanGST(gst); err != nil {
		return err.Error()
	}
	switch {
	case c.GSTIN == "" && gst.Scheme != "none":
		return "Enter the GSTIN, or set GST registration to Not registered"
	case c.GSTIN != "" && gst.Scheme == "none":
		return "A business with a GSTIN is registered for GST: choose regular or composition"
	}
	c.Settings.GST = gst
	if len(ind.Categories) > 0 {
		c.Categories, c.CategoriesSet = slices.Clone(ind.Categories), true
	}
	return ""
}

// worksInPrecious says the company works in a metal with touch (gold, silver or one of its own), so it is jewellery.
func worksInPrecious(c Company) bool {
	return slices.ContainsFunc(metalsOf(settingsOf(c)), func(m MetalSetting) bool { return m.Type != "imitation" })
}
