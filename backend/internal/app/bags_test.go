package app

import "testing"

func TestSumBags(t *testing.T) {
	// 4000 mg weighed with 3 bags of 20 mg and 2 bags of 30 mg: 120 mg of bags, 3880 mg net.
	line := Line{WeightMg: 4000, Bags: []Bag{{Count: 3, BagWeightMg: 20}, {Count: 2, BagWeightMg: 30}}, TouchBps: 5000}
	if err := sumBags(&line); err != nil || line.WeightMg != 4000 || line.BagWeightMg != 120 || line.BagCount != 5 {
		t.Fatal("bag totals", line, err)
	}
	if err := priceLine(&line, Record{}); err != nil || line.NetWeightMg != 3880 || line.FineMg != 1940 {
		t.Fatal("net and fine after bags", line, err)
	}
	plain := Line{WeightMg: 1000, BagCount: 9, BagWeightMg: 400}
	if err := sumBags(&plain); err != nil || plain.BagWeightMg != 0 || plain.BagCount != 0 {
		t.Fatal("a line without bags has no bag weight", plain)
	}
	if err := sumBags(&Line{Bags: []Bag{{Count: 0, BagWeightMg: 10}}}); err == nil {
		t.Fatal("a bag row without bags must be rejected")
	}
	heavy := Line{WeightMg: 100, Bags: []Bag{{Count: 2, BagWeightMg: 50}}}
	if sumBags(&heavy) != nil || priceLine(&heavy, Record{}) == nil {
		t.Fatal("bags as heavy as the weight must leave no net weight and be rejected")
	}
}
