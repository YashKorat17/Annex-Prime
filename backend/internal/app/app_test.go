package app

import (
	"context"
	"encoding/json"
	"strings"
	"testing"
	"time"
)

func TestShopSQLiteSchemaAndRecords(t *testing.T) {
	ctx := context.Background()
	a := &App{cfg: Config{UploadDir: t.TempDir()}}
	linkID := "shop-test-1"
	tid := "tenant-1"

	db, err := a.openShopDB(ctx, linkID, tid)
	if err != nil {
		t.Fatalf("openShopDB failed: %v", err)
	}
	defer a.closeShop(linkID)

	var version int
	if err := db.QueryRowContext(ctx, `PRAGMA user_version`).Scan(&version); err != nil || version != 3 {
		t.Fatalf("expected user_version 3, got %d (err=%v)", version, err)
	}

	now := time.Now().UTC().Truncate(time.Millisecond)
	order := WebOrder{
		ID:         "ord-1",
		TenantID:   tid,
		LinkID:     linkID,
		Code:       "WEB-ORD1",
		Track:      "trk-ord-1",
		Status:     "new",
		Kind:       Retail,
		Metal:      "Gold",
		TotalPaise: 50000,
		Buyer:      WebBuyer{Name: "Asha", Phone: "9876543210"},
		Lines:      []WebLine{{ProductID: "p1", Name: "Ring", Pieces: 1, AmountPaise: 50000}},
		Pay:        &WebPay{State: "paid", Gateway: "razorpay", AmountPaise: 50000},
		CreatedAt:  now,
		UpdatedAt:  now,
	}
	a.syncShopOrder(ctx, order)

	ticket := Ticket{
		ID:       "tic-1",
		TenantID: tid,
		LinkID:   linkID,
		Code:     "CARE-1",
		Track:    "trk-tic-1",
		Topic:    "fraud",
		Status:   "open",
		Name:     "Asha",
		Phone:    "9876543210",
		Messages: []TicketMessage{{ID: "m1", From: "customer", By: "Asha", Text: "Suspicious request", At: now}},
		CreatedAt: now,
		UpdatedAt: now,
	}
	a.syncShopCareTicket(ctx, ticket)
	a.recordShopSafety(ctx, linkID, tid, "safety_report", "high", "Asha", "127.0.0.1", "Fraud report opened")

	var ordCount, careCount, safeCount int
	if err := db.QueryRowContext(ctx, `SELECT COUNT(*) FROM orders WHERE code = ?`, order.Code).Scan(&ordCount); err != nil || ordCount != 1 {
		t.Fatalf("expected 1 order in SQLite, got %d (err=%v)", ordCount, err)
	}
	if err := db.QueryRowContext(ctx, `SELECT COUNT(*) FROM customer_care WHERE code = ?`, ticket.Code).Scan(&careCount); err != nil || careCount != 1 {
		t.Fatalf("expected 1 care ticket in SQLite, got %d (err=%v)", careCount, err)
	}
	if err := db.QueryRowContext(ctx, `SELECT COUNT(*) FROM safety_events WHERE severity = 'high'`).Scan(&safeCount); err != nil || safeCount != 1 {
		t.Fatalf("expected 1 safety event in SQLite, got %d (err=%v)", safeCount, err)
	}
}

func TestAIStatsActualsAndCalibration(t *testing.T) {
	today := todayNumber()
	madeDay := dayString(today - 8)
	targetDay := dayString(today - 2)

	b := &aiBook{
		today: today,
		metalDef: MetalSetting{
			Name: "Gold", SaleRatePaise: 50000, PurchaseRatePaise: 40000, SaleWastageBps: 800, PurchaseWastageBps: 500,
		},
		byProduct: map[string]Record{
			"prod-1": {ID: "prod-1", Name: "Chain", SaleRatePaise: 60000, PurchaseRatePaise: 45000, SaleWastageBps: 900, PurchaseWastageBps: 600},
			"prod-2": {ID: "prod-2", Name: "Ring"}, // relies on General metalDef defaults
		},
		bills: []Record{
			{
				ID: "inv-1", Kind: "invoices", Type: "sales", Date: dayString(today - 5),
				AmountPaise: 120000, WeightMg: 5000, FineMg: 4500, CustomerID: "cust-1",
				Lines: []Line{{ProductID: "prod-1", NetWeightMg: 5000, RateType: "weight"}},
			},
			{
				ID: "inv-2", Kind: "invoices", Type: "sales", Date: dayString(today - 3),
				AmountPaise: 80000, WeightMg: 3000, FineMg: 2700, CustomerID: "cust-1",
				Lines: []Line{{ProductID: "prod-2", NetWeightMg: 3000, RateType: "weight"}},
			},
		},
	}

	lookup := buildBookActualLookup(b)
	actualAmt, _, ok := lookup.measureOutcome(aiPredictionDoc{
		Kind: "sales_forecast", Measure: "amount", MadeDay: madeDay, TargetDay: targetDay,
	})
	if !ok || actualAmt != 200000 {
		t.Fatalf("expected actual sales amount 200000, got %v (ok=%v)", actualAmt, ok)
	}
	actualProfit, _, ok := lookup.measureOutcome(aiPredictionDoc{
		Kind: "profit", Measure: "amount", MadeDay: madeDay, TargetDay: targetDay,
	})
	// prod-1: 5g * (600-450)₹ = 750₹ (75000 paise); prod-2 (fallback metalDef): 3g * (500-400)₹ = 300₹ (30000 paise) => 105000 paise
	if !ok || actualProfit != 105000 {
		t.Fatalf("expected actual profit 105000, got %v (ok=%v)", actualProfit, ok)
	}

	actualProd, _, ok := lookup.measureOutcome(aiPredictionDoc{
		Kind: "demand", Measure: "weight", TargetID: "prod-1", MadeDay: madeDay, TargetDay: targetDay,
	})
	if !ok || actualProd != 5000 {
		t.Fatalf("expected actual product demand 5000, got %v (ok=%v)", actualProd, ok)
	}

	f := salesForecast{
		Ready:  true,
		Next7:  aiRange{Value: 1000, Low: 800, High: 1200},
		Next30: aiRange{Value: 4000, Low: 3200, High: 4800},
		Next90: aiRange{Value: 12000, Low: 9600, High: 14400},
		Days:   []aiDay{{Date: dayString(today), Value: 150, Low: 100, High: 200}},
		Months: []aiMonth{
			{Month: "2026-11", Actual: ptr(500), Forecast: ptr(1500), Low: ptr(1200), High: ptr(1800)},
			{Month: "2026-12", Forecast: ptr(2000), Low: ptr(1600), High: ptr(2400)},
		},
	}
	var raw salesForecast
	applyForecastCalibration(&f, aiCalibration{bias: 1.2, scale: 1.1}, &raw)
	if raw.Next7.Value != 1000 {
		t.Fatalf("expected raw Next7 1000, got %v", raw.Next7.Value)
	}
	if f.Next7.Value != 1200 {
		t.Fatalf("expected calibrated Next7 1200, got %v", f.Next7.Value)
	}
	// Month 2026-11: Actual 500 stays 500, remaining forecast 1000 * 1.2 = 1200 -> 1700 total; raw stays 1500.
	if *raw.Months[0].Forecast != 1500 {
		t.Fatalf("expected raw Month[0] Forecast 1500, got %v", *raw.Months[0].Forecast)
	}
	if *f.Months[0].Forecast != 1700 || *f.Months[1].Forecast != 2400 {
		t.Fatalf("expected calibrated Month Forecasts 1700 and 2400, got %v and %v", *f.Months[0].Forecast, *f.Months[1].Forecast)
	}
	calMap := map[string]aiCalibration{
		"sales_forecast":        {bias: 1.05, scale: 1.0},
		"sales_forecast:amount": {bias: 0.95, scale: 1.1},
	}
	if c := calibrationFor(calMap, "sales_forecast", "amount"); c.bias != 0.95 {
		t.Fatalf("expected measure-specific bias 0.95, got %v", c.bias)
	}
	if c := calibrationFor(calMap, "sales_forecast", "weight"); c.bias != 1.05 {
		t.Fatalf("expected kind fallback bias 1.05, got %v", c.bias)
	}
	if clampFloat(5.0, 0.75, 1.35) != 1.35 || clampFloat(0.1, 0.75, 1.35) != 0.75 {
		t.Fatalf("clampFloat bounds failed")
	}

	// Empty statistics fallback when mongo is nil
	a := &App{}
	cal, report := a.evaluatePastPredictions(context.Background(), "t1", "Gold", b)
	if !report.Empty || cal["sales_forecast"].bias != 1 {
		t.Fatalf("expected empty fallback stats with unit bias, got %+v %+v", report, cal)
	}
}

func TestAICustomerReportDedupAndSegmentation(t *testing.T) {
	today := todayNumber()
	b := &aiBook{
		today:     today,
		byProduct: map[string]Record{},
		customers: map[string]Record{
			"cust-1": {ID: "cust-1", Name: "Ramesh Jewellers", Phones: []string{"+91 98765 43210"}},
		},
		phoneCustomer: map[string]string{
			"9876543210": "cust-1",
		},
		bills: []Record{
			// Account invoice
			{ID: "i1", Kind: "invoices", Type: "sales", Date: dayString(today - 400), AmountPaise: 500000, CustomerID: "cust-1", Lines: []Line{{NetWeightMg: 10000, FineMg: 9000}}},
			// Retail walk-in with same phone (different formatting) and no CustomerID -> should merge into cust-1
			{ID: "r1", Kind: "retail", Type: "retail", Date: dayString(today - 20), AmountPaise: 250000, Phones: []string{"9876543210"}, Lines: []Line{{NetWeightMg: 5000, FineMg: 4500}}},
			// Separate walk-in buyer with +91 vs 10-digit
			{ID: "r2", Kind: "retail", Type: "retail", Date: dayString(today - 10), Name: "Sita", Phones: []string{"+919988776655"}, AmountPaise: 100000},
			{ID: "r3", Kind: "retail", Type: "retail", Date: dayString(today - 5), Name: "Sita", Phones: []string{"9988776655"}, AmountPaise: 120000},
			// Extra single-visit buyers so fifths() runs (>=5)
			{ID: "r4", Kind: "retail", Type: "retail", Date: dayString(today - 30), Name: "B1", Phones: []string{"9000000001"}, AmountPaise: 50000},
			{ID: "r5", Kind: "retail", Type: "retail", Date: dayString(today - 60), Name: "B2", Phones: []string{"9000000002"}, AmountPaise: 40000},
			{ID: "r6", Kind: "retail", Type: "retail", Date: dayString(today - 90), Name: "B3", Phones: []string{"9000000003"}, AmountPaise: 30000},
		},
	}

	rep := b.customerReport(100)
	if rep.Total != 5 {
		t.Fatalf("expected 5 deduplicated buyers, got %d", rep.Total)
	}
	var ramesh *customerInsight
	for i := range rep.List {
		if rep.List[i].Key == "c:cust-1" {
			ramesh = &rep.List[i]
			break
		}
	}
	if ramesh == nil {
		t.Fatalf("expected merged customer c:cust-1")
	}
	if ramesh.Visits != 2 || ramesh.Amount.Spend != 750000 {
		t.Fatalf("expected 2 merged visits and 750000 spend, got visits=%d spend=%v", ramesh.Visits, ramesh.Amount.Spend)
	}
	if rep.TotalValue12["amount"] <= 0 {
		t.Fatalf("expected positive totalValue12 amount, got %v", rep.TotalValue12["amount"])
	}
}

func TestWithShopHeadFullSEO(t *testing.T) {
	src := `<!doctype html><html><head><meta charset="utf-8"><title>Old</title></head><body><h1>Shop</h1></body></html>`
	head := `<title>Gold | Heritage</title><meta name="description" content="Hallmarked gold">`
	out := string(withShopHead([]byte(src), head, false))
	if strings.Contains(out, "<title>Old</title>") || !strings.Contains(out, `<title>Gold | Heritage</title>`) {
		t.Fatalf("unexpected head replacement output: %s", out)
	}
	if !json.Valid([]byte(`{"ok":true}`)) {
		t.Fatal("sanity json")
	}
}
