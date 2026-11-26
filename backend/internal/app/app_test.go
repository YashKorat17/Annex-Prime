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
	if err := db.QueryRowContext(ctx, `PRAGMA user_version`).Scan(&version); err != nil || version != 2 {
		t.Fatalf("expected user_version 2, got %d (err=%v)", version, err)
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
