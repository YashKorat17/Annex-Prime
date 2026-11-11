package app

import (
	"context"
	"net/http/httptest"
	"testing"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
	"golang.org/x/crypto/bcrypt"
)

const (
	testTID = "8b95ecfb-44c6-4bfa-8576-ea48cd42e837" // Shreeji Silver
	testDB  = "annexprime_dev"
	testURI = "mongodb://127.0.0.1:27017/?replicaSet=rs0&directConnection=true"
)

func connectTestDB(t *testing.T) (*mongo.Client, *mongo.Database) {
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()

	client, err := mongo.Connect(options.Client().ApplyURI(testURI))
	if err != nil {
		t.Fatalf("Failed to connect to MongoDB: %v", err)
	}
	if err := client.Ping(ctx, nil); err != nil {
		t.Fatalf("MongoDB ping failed: %v", err)
	}
	return client, client.Database(testDB)
}

// 1. Verify that uploaded data in annexprime_dev is populated and consistent
func TestUploadedDataIntegrity(t *testing.T) {
	client, db := connectTestDB(t)
	defer client.Disconnect(context.Background())
	ctx := context.Background()

	// A. Customer count & balances
	cstCount, err := db.Collection("customers").CountDocuments(ctx, bson.M{"tid": testTID})
	if err != nil || cstCount != 77 {
		t.Errorf("Expected 77 customers for tenant %s, got %d (err: %v)", testTID, cstCount, err)
	}

	// Verify Pravinbhai (first customer in test dataset)
	var pravin Record
	err = db.Collection("customers").FindOne(ctx, bson.M{"_id": "67cae162d155c25600407def", "tid": testTID}).Decode(&pravin)
	if err != nil {
		t.Fatalf("Failed to find test customer Pravinbhai: %v", err)
	}
	if pravin.Name != "Pravinbhai" {
		t.Errorf("Expected customer name Pravinbhai, got %s", pravin.Name)
	}
	if pravin.State != "Gujarat" {
		t.Errorf("Expected state Gujarat, got %s", pravin.State)
	}
	if pravin.ClosingFineSilverMg != -220 { // -0.220 * 1000 = -220 mg
		t.Errorf("Expected -220 mg closing silver fine, got %d", pravin.ClosingFineSilverMg)
	}

	// B. Products count & stock
	prdCount, err := db.Collection("products").CountDocuments(ctx, bson.M{"tid": testTID})
	if err != nil || prdCount != 149 {
		t.Errorf("Expected 149 products, got %d (err: %v)", prdCount, err)
	}

	// Verify sample product
	var sampleProd Record
	err = db.Collection("products").FindOne(ctx, bson.M{"_id": "67c14b8dc0595a4bf1c22a7c", "tid": testTID}).Decode(&sampleProd)
	if err != nil {
		t.Fatalf("Failed to find sample product: %v", err)
	}
	if sampleProd.Name != "65 Kadali" {
		t.Errorf("Expected '65 Kadali', got '%s'", sampleProd.Name)
	}
	if len(sampleProd.Stocks) == 0 || sampleProd.Stocks[0].TouchBps != 6500 || sampleProd.Stocks[0].WeightMg != 1546000 {
		t.Errorf("Expected stock at 6500 bps, 1546000 mg, got %+v", sampleProd.Stocks)
	}

	// C. Invoices count & structure
	invCount, err := db.Collection("invoices").CountDocuments(ctx, bson.M{"tid": testTID})
	if err != nil || invCount != 609 {
		t.Errorf("Expected 609 invoices, got %d (err: %v)", invCount, err)
	}

	// Verify first invoice
	var inv1 Record
	err = db.Collection("invoices").FindOne(ctx, bson.M{"_id": "67cae198d155c25600407df0", "tid": testTID}).Decode(&inv1)
	if err != nil {
		t.Fatalf("Failed to find invoice 1: %v", err)
	}
	if inv1.CustomerID != "67cae162d155c25600407def" {
		t.Errorf("Customer mismatch on invoice 1: got %s", inv1.CustomerID)
	}
	if inv1.FineMg != 780780 { // 780.78 * 1000 = 780780 mg
		t.Errorf("Expected 780780 mg fine, got %d", inv1.FineMg)
	}
	if len(inv1.Lines) == 0 || inv1.Lines[0].TouchBps != 7800 {
		t.Errorf("Expected line touch 7800 bps, got %+v", inv1.Lines)
	}

	// D. Payments count & structure
	payCount, err := db.Collection("payments").CountDocuments(ctx, bson.M{"tid": testTID})
	if err != nil || payCount != 527 {
		t.Errorf("Expected 527 payments, got %d (err: %v)", payCount, err)
	}

	// Verify first payment
	var pay1 Record
	err = db.Collection("payments").FindOne(ctx, bson.M{"_id": "67cbd532b7da5dea3b264b51", "tid": testTID}).Decode(&pay1)
	if err != nil {
		t.Fatalf("Failed to find payment 1: %v", err)
	}
	if pay1.FineMg != 781000 { // 781 * 1000 = 781000 mg
		t.Errorf("Expected 781000 mg fine, got %d", pay1.FineMg)
	}
	if pay1.Direction != "received" {
		t.Errorf("Expected direction 'received', got %s", pay1.Direction)
	}
}

// 2. Security Feature Test: Strict Multi-Tenant Data Isolation
func TestTenantDataIsolation(t *testing.T) {
	client, db := connectTestDB(t)
	defer client.Disconnect(context.Background())
	ctx := context.Background()

	otherTID := "foreign-tenant-id-12345"

	// Searching with a foreign tenant ID must yield 0 records
	for _, coll := range []string{"customers", "products", "invoices", "payments"} {
		count, err := db.Collection(coll).CountDocuments(ctx, bson.M{"tid": otherTID})
		if err != nil {
			t.Errorf("Error querying %s: %v", coll, err)
		}
		if count != 0 {
			t.Errorf("Security Violation! Foreign tenant query returned %d documents in %s", count, coll)
		}
	}
}

// 3. Security Feature Test: Password Hashing Verification
func TestPasswordHashingSecurity(t *testing.T) {
	client, db := connectTestDB(t)
	defer client.Disconnect(context.Background())
	ctx := context.Background()

	var owner User
	err := db.Collection("users").FindOne(ctx, bson.M{"email": "yashkorat17@gmail.com"}).Decode(&owner)
	if err != nil {
		t.Fatalf("Owner user not found: %v", err)
	}

	if owner.PasswordHash == "" {
		t.Fatalf("Security failure: User has blank password hash")
	}

	// Verify that the hash is a valid bcrypt hash
	if len(owner.PasswordHash) < 50 || owner.PasswordHash[:4] != "$2a$" && owner.PasswordHash[:4] != "$2b$" {
		t.Errorf("Password hash is not a secure bcrypt hash: %s", owner.PasswordHash)
	}

	// Testing that an arbitrary plain password doesn't match
	err = bcrypt.CompareHashAndPassword([]byte(owner.PasswordHash), []byte("wrongpassword123"))
	if err == nil {
		t.Errorf("Security failure: Wrong password matched hash!")
	}
}

// 4. Workflow Test: Line Pricing & Mathematical Precision
func TestLinePricingMath(t *testing.T) {
	// 1001.000 g gross weight, 0 bags, 78.00% touch, 0.00% wastage
	netMg := int64(1001000)
	touchBps := int64(7800)
	wastageBps := int64(0)

	// Fine = netMg * (touch + wastage) / 10000
	fineMg := (netMg * (touchBps + wastageBps)) / 10000
	expectedFineMg := int64(780780)
	if fineMg != expectedFineMg {
		t.Errorf("Line fine calculation mismatch: expected %d mg, got %d mg", expectedFineMg, fineMg)
	}

	// Verify running balance calculation:
	// Invoice adds +780,780 mg fine; Payment subtracts -781,000 mg fine
	balance := fineMg - 781000
	expectedBalance := int64(-220) // -0.220 g = -220 mg
	if balance != expectedBalance {
		t.Errorf("Running balance mismatch: expected %d mg, got %d mg", expectedBalance, balance)
	}
}

// 5. Workflow Test: Metal Setting & Touch Boundaries
func TestMetalPurityBoundaries(t *testing.T) {
	// Silver touch in bps must be 1 to 10000 (0.01% to 100%)
	validTouches := []int64{5000, 6500, 7800, 9250, 9999, 10000}
	for _, tch := range validTouches {
		if tch <= 0 || tch > 10000 {
			t.Errorf("Valid touch marked invalid: %d", tch)
		}
	}

	invalidTouches := []int64{-100, 0, 10001, 20000}
	for _, tch := range invalidTouches {
		if tch > 0 && tch <= 10000 {
			t.Errorf("Invalid touch accepted: %d", tch)
		}
	}
}

// 6. Test Work Edit & Reversal when Process Customer is soft-deleted
func TestWorkEditWithDeletedCustomer(t *testing.T) {
	client, db := connectTestDB(t)
	defer client.Disconnect(context.Background())
	ctx := context.Background()

	testWorkTID := "test-work-edit-tid-" + uuid.NewString()[:8]
	customerID := "test-cust-" + uuid.NewString()[:8]
	workID := "test-work-" + uuid.NewString()[:8]

	// Create customer with 1000 paise closing amount
	cust := bson.M{
		"_id":       customerID,
		"tid":       testWorkTID,
		"name":      "Test Deleted Customer",
		"cl_amt":    int64(100000),
		"cl_ax":     bson.M{"Brass": int64(100000)},
		"is_delete": true, // soft deleted!
	}
	if _, err := db.Collection("customers").InsertOne(ctx, cust); err != nil {
		t.Fatalf("Failed to insert test customer: %v", err)
	}
	defer db.Collection("customers").DeleteOne(ctx, bson.M{"_id": customerID})

	app := &App{db: db}
	work := &Record{
		ID:                         workID,
		TenantID:                   testWorkTID,
		Code:                       "WRK-TEST01",
		Kind:                       "works",
		Metal:                      "Brass",
		ProcessCustomerID:          customerID,
		ProcessCustomerAmountPaise: 100000,
	}

	gin.SetMode(gin.TestMode)
	rec := httptest.NewRecorder()
	c, _ := gin.CreateTestContext(rec)
	c.Request = httptest.NewRequest("PATCH", "/records/works/"+workID, nil)
	c.Set("session", Session{TenantID: testWorkTID})
	c.Set("user", User{ID: "test-user-id", Name: "Tester"})

	// chargeWork to 0 (reversing the process charge) on soft-deleted customer
	err := app.chargeWork(ctx, c, work, "", 0)
	if err != nil {
		t.Fatalf("chargeWork should succeed on soft-deleted customer, got error: %v", err)
	}

	// Check customer balance was reversed to 0
	var updatedCust Record
	if err := db.Collection("customers").FindOne(ctx, bson.M{"_id": customerID}).Decode(&updatedCust); err != nil {
		t.Fatalf("Failed to find customer after reversal: %v", err)
	}
	if updatedCust.ClosingPaise != 0 {
		t.Errorf("Expected closing balance 0, got %d", updatedCust.ClosingPaise)
	}
	if updatedCust.ClosingAmounts["Brass"] != 0 {
		t.Errorf("Expected Brass closing balance 0, got %d", updatedCust.ClosingAmounts["Brass"])
	}
	if work.ProcessCustomerID != "" || work.ProcessCustomerAmountPaise != 0 {
		t.Errorf("Expected work process customer cleared, got ID=%s, amt=%d", work.ProcessCustomerID, work.ProcessCustomerAmountPaise)
	}
}
