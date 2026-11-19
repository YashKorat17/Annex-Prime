package app

import "testing"

// A fine cut row priced a kg is exact to the paisa however its rate falls a gram; one priced a gram works as before.
func TestSumPaymentCutRates(t *testing.T) {
	r := Record{Parts: []PayPart{
		{Mode: "cut", FineMg: 1500000, RateKgPaise: 9645500}, // 1.5 kg at ₹96,455 a kg
		{Mode: "cut", FineMg: 10000, RatePaise: 9645},        // 10 g at ₹96.45 a gram
	}}
	if err := sumPayment(&r); err != nil {
		t.Fatal(err)
	}
	if got := r.Parts[0].AmountPaise; got != 14468250 {
		t.Errorf("kg row amount = %d, want 14468250 (₹1,44,682.50)", got)
	}
	if got := r.Parts[0].RatePaise; got != 9646 {
		t.Errorf("kg row rate a gram = %d, want 9646", got)
	}
	if got := r.Parts[1].AmountPaise; got != 96450 {
		t.Errorf("gram row amount = %d, want 96450", got)
	}
	if r.CutFineMg != 1510000 || r.CutPaise != 14468250+96450 || r.RatePaise != 0 {
		t.Errorf("totals = %d mg, %d paise, rate %d", r.CutFineMg, r.CutPaise, r.RatePaise)
	}
	same := Record{Parts: []PayPart{{Mode: "cut", FineMg: 1000000, RateKgPaise: 9645000}, {Mode: "cut", FineMg: 2000, RatePaise: 9645}}}
	if err := sumPayment(&same); err != nil || same.RatePaise != 9645 {
		t.Errorf("shared rate = %d, %v; want 9645", same.RatePaise, err)
	}
	bad := Record{Parts: []PayPart{{Mode: "cut", FineMg: 1000, RateKgPaise: -5}}}
	if sumPayment(&bad) == nil {
		t.Error("a minus kg rate was taken")
	}
	cash := Record{Parts: []PayPart{{Mode: "cash", AmountPaise: 100, Method: "Cash", RateKgPaise: 5}}}
	if err := sumPayment(&cash); err != nil || cash.Parts[0].RateKgPaise != 0 {
		t.Errorf("cash row kept a rate: %d, %v", cash.Parts[0].RateKgPaise, err)
	}
}
