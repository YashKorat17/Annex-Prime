package shop

import (
	"testing"
	"time"
)

func TestRanking(t *testing.T) {
	now := time.Date(2026, 11, 17, 12, 0, 0, 0, time.UTC)
	// A view today outweighs the same view a half-life ago by exactly two, and newer events always weigh more.
	if r := heat(heatView, now) / heat(heatView, now.Add(-halfLife)); r < 1.999 || r > 2.001 {
		t.Fatalf("heat should double each half-life, got ratio %v", r)
	}
	// Ten views three half-lives ago lose to two views now (10/8 = 1.25 < 2).
	if heat(10*heatView, now.Add(-3*halfLife)) >= heat(2*heatView, now) {
		t.Fatal("old views should cool down below fresh ones")
	}
	// One 5-star rating does not beat forty 4.8-star ones; no rating sits at the prior.
	if bayes(5, 1) >= bayes(192, 40) {
		t.Fatalf("bayes(5,1)=%v should rank under bayes(192,40)=%v", bayes(5, 1), bayes(192, 40))
	}
	if bayes(0, 0) != priorStars || average(0, 0) != 0 || average(14, 3) != 4.7 {
		t.Fatal("prior or plain average is wrong")
	}
	// 10 g at 92.5 touch + 5 wastage = 9.75 g fine at ₹100 a gram is ₹975; a fixed price wins; no weight is on request.
	v := Variant{TouchBps: 9250, WastageBps: 500, RatePaise: 10000, WeightMg: 10000}
	if got := v.unitPaise(); got != 97500 {
		t.Fatalf("unit price %d, want 97500", got)
	}
	if (Variant{PricePaise: 5000, WeightMg: 10000, RatePaise: 1}).unitPaise() != 5000 || (Variant{RatePaise: 100}).unitPaise() != 0 {
		t.Fatal("fixed price or price on request is wrong")
	}
	// Brass: no touch, weight × rate.
	if (Variant{WeightMg: 2500, RatePaise: 80000}).unitPaise() != 200000 {
		t.Fatal("imitation metal price is wrong")
	}
	if fromPaise([]Variant{{}, {PricePaise: 900}, {PricePaise: 700}}) != 700 {
		t.Fatal("lowest price is wrong")
	}
	// Verified always sorts first, then the chosen field.
	if d := sortBy("rating"); d[0].Key != "ver" || d[1].Key != "stars" {
		t.Fatalf("sort %v", d)
	}
	if d := sortBy("nonsense"); d[1].Key != "hot" {
		t.Fatalf("unknown sort should be trending, got %v", d)
	}
}
