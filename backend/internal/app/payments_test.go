package app

import (
	"strconv"
	"testing"
)

func TestSumPayment(t *testing.T) {
	// Cash ₹5,000 + UPI ₹3,000 + 10 g fine + fine cuts of 25 g at ₹100/g and 1.5 g at ₹200/g.
	r := Record{Parts: []PayPart{{Mode: "cash", AmountPaise: 500000, Method: "Cash"}, {Mode: "cash", AmountPaise: 300000, Method: "UPI"}, {Mode: "fine", FineMg: 10000, Method: "Cash"},
		{Mode: "cut", FineMg: 25000, RatePaise: 10000}, {Mode: "cut", FineMg: 1500, RatePaise: 20000}}}
	if err := sumPayment(&r); err != nil || r.AmountPaise != 800000 || r.Method != "Cash, UPI" || r.FineMg != 10000 || r.CutFineMg != 26500 || r.CutPaise != 250000+30000 || r.RatePaise != 0 || r.Parts[2].Method != "" {
		t.Fatal("payment totals", r, err)
	}
	// A request without rows (older clients) sends one total of each.
	old := Record{AmountPaise: 1000, FineMg: 10, CutFineMg: 20, RatePaise: 100000}
	if err := sumPayment(&old); err != nil || len(old.Parts) != 3 || old.Method != "Cash" || old.CutPaise != 2000 || old.RatePaise != 100000 {
		t.Fatal("payment without rows", old, err)
	}
	for _, bad := range [][]PayPart{{}, {{Mode: "cash", AmountPaise: 100, Method: "Gold coins"}}, {{Mode: "cut", FineMg: 1000}}, {{Mode: "fine"}}, {{Mode: "barter", AmountPaise: 1}}} {
		if sumPayment(&Record{Parts: bad}) == nil {
			t.Fatal("must be rejected", bad)
		}
	}
}

func TestLowStock(t *testing.T) {
	g := func(mg int64) string { return strconv.FormatInt(mg, 10) }
	p := Record{MinStockMg: 1000, Stocks: []Stock{{TouchBps: 4500, WeightMg: 600}, {TouchBps: 9160, WeightMg: 500}},
		StockGroups: []StockGroup{{Name: "40–50", MinTouchBps: 4000, MaxTouchBps: 5000, MinStockMg: 600}, {Name: "Fine", MinTouchBps: 9000, MaxTouchBps: 10000, MinStockMg: 400}}}
	if why := lowStock(p, g); len(why) != 1 {
		t.Fatal("only the 40–50 group is at its minimum", why)
	}
	p.MinStockMg = 1100
	if why := lowStock(p, g); len(why) != 2 {
		t.Fatal("total at its minimum counts too", why)
	}
	if why := lowStock(Record{Stocks: []Stock{{TouchBps: 9160}}}, g); len(why) != 0 {
		t.Fatal("no minimum, no alert", why)
	}
}
