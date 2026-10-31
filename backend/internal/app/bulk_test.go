package app

import "testing"

func TestBulkEditApply(t *testing.T) {
	rate, category, group := int64(500000), " silver  payal ", " gold chain "
	before := Record{SaleRatePaise: 100, PurchaseRatePaise: 200, Category: "Old", StockGroups: []StockGroup{{ID: "kept", Name: "Touch 40", MinTouchBps: 4000, MaxTouchBps: 5000, MinStockMg: 1}}}
	r := before
	bulkEdit{SaleRatePaise: &rate, Category: &category, Group: &group, StockGroups: []StockGroup{{Name: "touch 40", MinTouchBps: 4100, MaxTouchBps: 4900, MinStockMg: 9}, {Name: "Fine", MaxTouchBps: 10000}}}.apply(&r)
	if r.SaleRatePaise != rate || r.PurchaseRatePaise != 200 || r.Category != "Silver Payal" || r.Group != "Gold Chain" {
		t.Fatalf("fields: %+v", r)
	}
	none := ""
	bulkEdit{Group: &none}.apply(&r)
	if r.Group != "" {
		t.Fatalf("group not cleared: %+v", r)
	}
	if len(r.StockGroups) != 2 || r.StockGroups[0].ID != "kept" || r.StockGroups[0].MinTouchBps != 4100 || r.StockGroups[1].ID == "" {
		t.Fatalf("groups: %+v", r.StockGroups)
	}
	// The audit log's before copy keeps the old group.
	if before.StockGroups[0].MinTouchBps != 4000 {
		t.Fatalf("before changed: %+v", before.StockGroups)
	}
}
