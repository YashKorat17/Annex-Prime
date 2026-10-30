package app

import (
	"encoding/json"
	"net/http/httptest"
	"slices"
	"strings"
	"testing"

	"github.com/gin-gonic/gin"
)

func TestAuditRedactsSecretsAndRetainsIdentity(t *testing.T) {
	snapshot, err := auditSnapshot(User{ID: "u1", Name: "Owner", Email: "owner@example.test", Role: "owner", PasswordHash: "hidden-password"})
	if err != nil {
		t.Fatal(err)
	}
	raw, _ := json.Marshal(snapshot)
	if strings.Contains(string(raw), "hidden-password") || snapshot["email"] != "owner@example.test" {
		t.Fatal("invalid user audit snapshot")
	}
	snapshot, err = auditSnapshot(map[string]any{"password": "hidden-secret", "nested": map[string]any{"access_token": "hidden-secret", "phone": "visible"}, "rows": []any{map[string]any{"authorization": "hidden-secret", "name": "visible"}}})
	if err != nil {
		t.Fatal(err)
	}
	raw, _ = json.Marshal(snapshot)
	if strings.Contains(string(raw), "hidden-secret") || !strings.Contains(string(raw), "visible") {
		t.Fatal("audit redaction failed")
	}
}
func TestAuditChanges(t *testing.T) {
	before := map[string]any{"name": "Before", "quantity": float64(12), "unchanged": true, "is_delete": false}
	after := map[string]any{"name": "After", "quantity": float64(8), "unchanged": true, "is_delete": true}
	changes := auditChanges(before, after)
	if len(changes) != 3 {
		t.Fatalf("got %#v", changes)
	}
	if changes[0].Field != "is_delete" || changes[0].Before != false || changes[0].After != true {
		t.Fatal("deletion change missing")
	}
	if changes[1].Before != "Before" || changes[1].After != "After" || changes[2].Before != float64(12) || changes[2].After != float64(8) {
		t.Fatal("exact changes missing")
	}
}

// Posted records can be deleted because archiveRecord reverses them; only a fine payment's metal entry is kept.
func TestSoftDeleteProtectsPostedLedger(t *testing.T) {
	if canSoftDelete(Record{Kind: "commodities", PaymentID: "pay"}) {
		t.Error("a fine payment's metal stock entry was deletable on its own")
	}
	for _, r := range []Record{{Kind: "customers"}, {Kind: "products"}, {Kind: "invoices", Status: "draft"}, {Kind: "invoices", Status: "issued"}, {Kind: "payments", Status: "completed"}, {Kind: "expenses", Status: "recorded"}, {Kind: "orders", Status: "in_progress"}, {Kind: "commodities"}} {
		if !canSoftDelete(r) {
			t.Errorf("safe deletion rejected for %s/%s", r.Kind, r.Status)
		}
	}
}
func TestRolesAndValidation(t *testing.T) {
	checks := []struct {
		role, kind string
		want       bool
	}{{"owner", "team", true}, {"admin", "products", true}, {"manager", "team", false}, {"accountant", "invoices", true}, {"accountant", "products", false}, {"staff", "customers", true}, {"staff", "payments", false}, {"viewer", "customers", false}, {"unknown", "invoices", false}}
	for _, c := range checks {
		if canWrite(c.role, c.kind) != c.want {
			t.Errorf("wrong permission %s/%s", c.role, c.kind)
		}
	}
	valid := Record{Kind: "products", Name: "Gold ring", Metal: "Gold", TaxBps: 300, SaleRatePaise: 12345, Stocks: []Stock{{TouchBps: 9160, WeightMg: 1000}}, Date: "2026-10-26"}
	if err := validateRecord(valid); err != nil {
		t.Fatal(err)
	}
	bad := []Record{valid, valid, valid, valid, valid, valid}
	bad[0].SaleRatePaise = -1
	bad[1].TaxBps = 10001
	bad[2].Date = "2026-02-31"
	bad[3].Stocks = []Stock{{TouchBps: 9160, WeightMg: 1}, {TouchBps: 9160, WeightMg: 2}}
	bad[4].Stocks = []Stock{{TouchBps: 0, WeightMg: 1}}
	bad[5].StockGroups = []StockGroup{{Name: "40–50", MinTouchBps: 5000, MaxTouchBps: 4000}}
	for i, r := range bad {
		if validateRecord(r) == nil {
			t.Errorf("invalid case %d accepted", i)
		}
	}
}
func TestPriceLineUsesBagsTouchWastageAndRate(t *testing.T) {
	line := Line{TouchBps: 9160, WeightMg: 10500, Bags: []Bag{{Count: 2, BagWeightMg: 250}}, WastageBps: 250, RatePaise: 100000000}
	if err := sumBags(&line); err != nil {
		t.Fatal(err)
	}
	if err := priceLine(&line, Record{Name: "Bangle", HSN: "7113", Metal: "Gold", TaxBps: 300}); err != nil {
		t.Fatal(err)
	}
	// Net 10.5 g − 0.5 g of bags = 10 g; fine 10 g × (91.60% + 2.50%) = 9.410 g; amount 10 g × ₹10,00,000/kg = ₹10,000; 3% tax = ₹300.
	if line.NetWeightMg != 10000 || line.FineMg != 9410 || line.AmountPaise != 1000000 || line.TaxPaise != 30000 || line.Metal != "Gold" || line.RateType != "weight" {
		t.Fatalf("got %+v", line)
	}
	line = Line{TouchBps: 9160, WeightMg: 5000, RateType: "piece", Pieces: 3, RatePaise: 50000}
	if err := priceLine(&line, Record{}); err != nil || line.AmountPaise != 150000 || line.FineMg != 4580 {
		t.Fatalf("piece rate: %+v %v", line, err)
	}
	for _, bad := range []Line{{TouchBps: 9160, WeightMg: 1000, BagWeightMg: 1000}, {TouchBps: 9160, WeightMg: 1000, RateType: "piece"}, {TouchBps: 10000, WeightMg: maxWeight, WastageBps: 10000, RatePaise: maxMoney}} {
		if priceLine(&bad, Record{}) == nil {
			t.Fatalf("invalid line accepted: %+v", bad)
		}
	}
}
func TestEmbedMatchesTyposAndCodes(t *testing.T) {
	dot := func(a, b *sparseVector) (s float32) {
		weights := map[uint32]float32{}
		for i, index := range a.Indices {
			weights[index] = a.Values[i]
		}
		for i, index := range b.Indices {
			s += weights[index] * b.Values[i]
		}
		return
	}
	payal := embed(recordText(Record{Name: "Silver payal fancy", Category: "Anklets", Metal: "Silver", Code: "PRD-388A5E36", QRCode: "PRD-388A5E36", HSN: "7113"}))
	bangle := embed(recordText(Record{Name: "Classic gold bangle", Category: "Bangles", Metal: "Gold", Code: "PRD-9F2C11AA", QRCode: "PRD-9F2C11AA"}))
	for query, want := range map[string]*sparseVector{"paayal": payal, "payl": payal, "bangel": bangle, "gold bangl": bangle, "PRD-9F2C11AA": bangle} {
		other := payal
		if want == payal {
			other = bangle
		}
		if got := dot(embed(query), want); got < 0.08 || got <= dot(embed(query), other) {
			t.Errorf("%q scored %.3f against its product and %.3f against the other", query, got, dot(embed(query), other))
		}
	}
	if embed(" -- ") != nil {
		t.Fatal("empty text must not produce a vector")
	}
}
func TestOriginsAcceptLoopbackAlias(t *testing.T) {
	t.Setenv("APP_ORIGIN", "http://localhost:5173, http://192.168.1.20:5173")
	cfg, err := LoadConfig()
	if err != nil {
		t.Fatal(err)
	}
	if !slices.Equal(cfg.Origins, []string{"http://localhost:5173", "http://127.0.0.1:5173", "http://192.168.1.20:5173"}) {
		t.Fatalf("got %v", cfg.Origins)
	}
	t.Setenv("APP_ORIGIN", "http://localhost:5173/app")
	if _, err = LoadConfig(); err == nil {
		t.Fatal("origin with a path accepted")
	}
}

// Outside production, a page may change data from its own address (a phone on this PC's Wi-Fi IP).
func TestOriginAllowsOwnAddressInDevelopment(t *testing.T) {
	a := &App{cfg: Config{Origins: []string{"http://localhost:5173"}}}
	check := func(origin, host string) bool {
		c, _ := gin.CreateTestContext(httptest.NewRecorder())
		c.Request = httptest.NewRequest("POST", "https://"+host+"/api/auth/login", nil)
		c.Request.Header.Set("Origin", origin)
		return a.allowedOrigin(c)
	}
	if !check("http://localhost:5173", "localhost:5173") || !check("https://192.168.1.7:5173", "192.168.1.7:5173") {
		t.Fatal("listed origin or own address refused")
	}
	if check("https://attacker.example", "192.168.1.7:5173") || check("", "192.168.1.7:5173") || check("null", "192.168.1.7:5173") {
		t.Fatal("another site's origin accepted")
	}
	a.cfg.Production = true
	if check("https://192.168.1.7:5173", "192.168.1.7:5173") {
		t.Fatal("production accepted an unlisted origin")
	}
}
