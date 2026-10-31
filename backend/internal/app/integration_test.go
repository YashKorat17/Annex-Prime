package app

import (
	"archive/zip"
	"bytes"
	"context"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"mime/multipart"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
)

type testClient struct {
	router   *gin.Engine
	cookie   *http.Cookie
	csrf, ip string
}

func (c *testClient) request(method, path string, body any) *httptest.ResponseRecorder {
	raw, _ := json.Marshal(body)
	req := httptest.NewRequest(method, path, bytes.NewReader(raw))
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("Origin", "http://localhost:5173")
	req.Header.Set("User-Agent", "AnnexPrime integration test")
	req.Header.Set("X-CSRF-Token", c.csrf)
	req.RemoteAddr = c.ip + ":1234"
	if c.cookie != nil {
		req.AddCookie(c.cookie)
	}
	w := httptest.NewRecorder()
	c.router.ServeHTTP(w, req)
	return w
}
func expectStatus(t *testing.T, w *httptest.ResponseRecorder, status int) {
	t.Helper()
	if w.Code != status {
		t.Fatalf("expected HTTP %d; received %d: %s", status, w.Code, w.Body.String())
	}
}
func recordResponse(t *testing.T, w *httptest.ResponseRecorder) Record {
	t.Helper()
	expectStatus(t, w, 201)
	var r struct {
		Message string `json:"message"`
		Data    Record `json:"data"`
	}
	if err := json.Unmarshal(w.Body.Bytes(), &r); err != nil {
		t.Fatal(err)
	}
	if r.Message == "" {
		t.Fatal("response without a message", w.Body.String())
	}
	return r.Data
}
func (c *testClient) authenticate(t *testing.T, w *httptest.ResponseRecorder) User {
	t.Helper()
	expectStatus(t, w, 200)
	var result struct {
		User User   `json:"user"`
		CSRF string `json:"csrfToken"`
	}
	if err := json.Unmarshal(w.Body.Bytes(), &result); err != nil {
		t.Fatal(err)
	}
	c.csrf = result.CSRF
	for _, cookie := range w.Result().Cookies() {
		if cookie.Name == "annexprime_session" {
			c.cookie = cookie
		}
	}
	if c.cookie == nil || !c.cookie.HttpOnly || c.cookie.SameSite != http.SameSiteStrictMode {
		t.Fatal("session cookie protections missing")
	}
	return result.User
}
func TestIntegrationIsolationTransactionsAndAudit(t *testing.T) {
	if os.Getenv("ANNEX_INTEGRATION") != "1" {
		t.Skip("Set ANNEX_INTEGRATION=1 with project MongoDB and Redis running")
	}
	for _, file := range []string{"../../../.env", "../../.env"} {
		if err := loadEnvFile(file); err != nil {
			t.Fatal(err)
		}
	}
	cfg, err := LoadConfig()
	if err != nil {
		t.Fatal(err)
	}
	cfg.Database = "annexprime_test_" + strings.ReplaceAll(uuid.NewString(), "-", "")
	cfg.Origins = []string{"http://localhost:5173"}
	cfg.SecureCookies = false
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	a, err := New(ctx, cfg)
	cancel()
	if err != nil {
		t.Fatal(err)
	}
	clients := []*testClient{}
	testTenant := ""
	t.Cleanup(func() {
		ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
		defer cancel()
		for _, client := range clients {
			if client.cookie != nil {
				_ = a.redis.Del(ctx, sessionKey(client.cookie.Value)).Err()
			}
		}
		if testTenant != "" {
			_ = a.index.call(ctx, "POST", "/points/delete?wait=true", gin.H{"filter": gin.H{"must": []gin.H{{"key": "tenantId", "match": gin.H{"value": testTenant}}}}}, nil)
		}
		if strings.HasPrefix(a.db.Name(), "annexprime_test_") {
			_ = a.db.Drop(ctx)
		}
		a.Close()
	})
	codes := map[string]string{}
	var mailMu sync.Mutex
	a.mail = func(to, subject, body string) error {
		mailMu.Lock()
		defer mailMu.Unlock()
		codes[to] = subject[len(subject)-6:]
		return nil
	}
	cfg.UploadDir, cfg.FilesDir, cfg.BackupDir = t.TempDir(), t.TempDir(), t.TempDir()
	a.cfg.UploadDir, a.cfg.FilesDir, a.cfg.BackupDir = cfg.UploadDir, cfg.FilesDir, cfg.BackupDir
	router := a.Router()
	first := &testClient{router: router, ip: "192.0.2.41"}
	second := &testClient{router: router, ip: "192.0.2.42"}
	clients = append(clients, first, second)
	// upload posts one file as multipart form data, with any extra form fields (name, value, …).
	upload := func(client *testClient, url, name string, content []byte, fields ...string) *httptest.ResponseRecorder {
		var buf bytes.Buffer
		mw := multipart.NewWriter(&buf)
		for i := 0; i+1 < len(fields); i += 2 {
			_ = mw.WriteField(fields[i], fields[i+1])
		}
		fw, _ := mw.CreateFormFile("file", name)
		_, _ = fw.Write(content)
		_ = mw.Close()
		req := httptest.NewRequest("POST", url, &buf)
		req.Header.Set("Content-Type", mw.FormDataContentType())
		req.Header.Set("User-Agent", "AnnexPrime integration test")
		req.RemoteAddr = client.ip + ":1234"
		req.Header.Set("Origin", "http://localhost:5173")
		req.Header.Set("X-CSRF-Token", client.csrf)
		req.AddCookie(client.cookie)
		w := httptest.NewRecorder()
		router.ServeHTTP(w, req)
		return w
	}
	png, _ := base64.StdEncoding.DecodeString("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==")
	password := "A strong test password!"
	register := func(client *testClient, name, email string) User {
		expectStatus(t, client.request("POST", "/api/auth/otp", gin.H{"email": email, "purpose": "register"}), 200)
		details := gin.H{"company": name, "slug": "test-" + uuid.NewString(), "businessType": "Retailer", "phone": "+91 98765 43210", "address": "12 Test Market", "city": "ahmedabad", "state": "Gujarat", "pincode": "380001", "name": "test owner", "email": email, "password": password, "otp": "000000"}
		if codes[email] == "000000" {
			details["otp"] = "111111"
		}
		expectStatus(t, client.request("POST", "/api/auth/register", details), 422)
		details["otp"] = codes[email]
		u := client.authenticate(t, client.request("POST", "/api/auth/register", details))
		expectStatus(t, client.request("POST", "/api/auth/register", details), 422) // a code works once
		if u.Name != "Test Owner" {
			t.Fatal("owner name not in title case", u.Name)
		}
		_ = a.redis.Del(context.Background(), otpKey("register", email)+":wait").Err()
		return u
	}
	noAuth := &testClient{router: router, ip: "192.0.2.43"}
	owner := register(first, "Company A", "owner@example.test")
	register(second, "Company B", "second@example.test")
	// A new owner signs in with the email or the username, and a taken username does not spend the emailed code.
	signer := &testClient{router: router, ip: "192.0.2.44"}
	withUsername := func(email, username string) gin.H {
		_ = a.redis.Del(context.Background(), otpKey("register", email)+":wait").Err()
		expectStatus(t, signer.request("POST", "/api/auth/otp", gin.H{"email": email, "purpose": "register"}), 200)
		return gin.H{"company": "Company N", "slug": "test-" + uuid.NewString(), "businessType": "Retailer", "phone": "+91 98765 43210", "address": "12 Test Market", "city": "ahmedabad", "state": "Gujarat", "pincode": "380001", "name": "test owner", "username": username, "email": email, "password": password, "otp": codes[email]}
	}
	if u := signer.authenticate(t, signer.request("POST", "/api/auth/register", withUsername("named@example.test", " Suresh.Shah "))); u.Username != "suresh.shah" {
		t.Fatal("username not saved in lower case", u.Username)
	}
	taken := withUsername("taken@example.test", "suresh.shah")
	expectStatus(t, signer.request("POST", "/api/auth/register", taken), 409)
	taken["username"] = "suresh-2"
	signer.authenticate(t, signer.request("POST", "/api/auth/register", taken))
	expectStatus(t, signer.request("POST", "/api/auth/register", withUsername("bad@example.test", "no spaces allowed")), 400)
	for _, login := range []string{"suresh.shah", " SURESH.SHAH ", "named@example.test", "NAMED@example.test"} {
		signer.authenticate(t, signer.request("POST", "/api/auth/login", gin.H{"login": login, "password": password}))
	}
	expectStatus(t, signer.request("POST", "/api/auth/login", gin.H{"login": "suresh.shah", "password": "the wrong password"}), 401)
	// One email, one account: a second company cannot register with it.
	expectStatus(t, noAuth.request("POST", "/api/auth/otp", gin.H{"email": "owner@example.test", "purpose": "register"}), 200)
	expectStatus(t, noAuth.request("POST", "/api/auth/register", gin.H{"company": "Company C", "slug": "test-" + uuid.NewString(), "businessType": "Retailer", "phone": "+91 98765 43210", "address": "12 Test Market", "city": "ahmedabad", "state": "Gujarat", "pincode": "380001", "name": "copy cat", "email": "owner@example.test", "password": password, "otp": codes["owner@example.test"]}), 409)
	_ = a.redis.Del(context.Background(), otpKey("register", "owner@example.test")+":wait").Err()

	expectStatus(t, noAuth.request("GET", "/api/records/customers", nil), 401)
	customer := recordResponse(t, first.request("POST", "/api/records/customers", gin.H{"name": "Original customer", "code": "C-TEST", "email": "customer@example.test", "is_delete": true, "tenantId": "spoofed"}))
	if customer.ID == "" || customer.IsDelete {
		t.Fatal("server-controlled identity/deletion fields were not reset")
	}
	var dbOwner User
	if err = a.db.Collection("users").FindOne(context.Background(), bson.M{"_id": owner.ID}).Decode(&dbOwner); err != nil {
		t.Fatal(err)
	}
	testTenant = dbOwner.TenantID
	saved, err := a.getRecord(context.Background(), dbOwner.TenantID, "customers", customer.ID)
	if err != nil || saved.TenantID == "spoofed" {
		t.Fatal("tenant identity was client-controlled", err)
	}
	expectStatus(t, second.request("PATCH", "/api/records/customers/"+customer.ID, gin.H{"name": "Intruder"}), 404)
	expectStatus(t, second.request("DELETE", "/api/records/customers/"+customer.ID, nil), 404)
	otherList := second.request("GET", "/api/records/customers", nil)
	expectStatus(t, otherList, 200)
	if strings.Contains(otherList.Body.String(), customer.ID) {
		t.Fatal("cross-company read leaked")
	}
	oldCSRF := first.csrf
	first.csrf = "wrong"
	expectStatus(t, first.request("PATCH", "/api/records/customers/"+customer.ID, gin.H{"name": "Bad CSRF"}), 403)
	first.csrf = oldCSRF
	badReq := httptest.NewRequest("POST", "/api/auth/login", strings.NewReader(`{}`))
	badReq.Header.Set("Origin", "https://attacker.example")
	badResp := httptest.NewRecorder()
	router.ServeHTTP(badResp, badReq)
	expectStatus(t, badResp, 403)
	expectStatus(t, first.request("PATCH", "/api/records/customers/"+customer.ID, gin.H{"name": "Updated customer", "businessName": "Updated Traders", "email": "customer@example.test", "phones": []string{"12345678", " ", "87654321"}, "openingPaise": -5000, "openingFineSilverMg": 1500, "creditLimitPaise": 100000}), 200)
	updated, err := a.getRecord(context.Background(), dbOwner.TenantID, "customers", customer.ID)
	if err != nil || !slices.Equal(updated.Phones, []string{"12345678", "87654321"}) || updated.OpeningPaise != -5000 || updated.OpeningFineSilverMg != 1500 || updated.BusinessName != "Updated Traders" {
		t.Fatal("customer fields were not saved", updated, err)
	}
	product := recordResponse(t, first.request("POST", "/api/records/products", gin.H{"name": "Gold ring", "code": "P-TEST", "metal": "Gold", "taxBps": 300, "saleRatePaise": 100000, "stocks": []gin.H{{"touchBps": 9160, "weightMg": 2000}}}))
	if product.QRCode != "P-TEST" {
		t.Fatal("QR code did not default to the product code")
	}
	expectStatus(t, first.request("POST", "/api/records/products", gin.H{"name": "Same QR", "metal": "Gold", "qrCode": "P-TEST"}), 409)
	// Images: stored on disk as <company>/products/<year>/<month>/<id>.png, described in MongoDB.
	image := upload(first, "/api/images", "ring.png", png, "use", "products")
	expectStatus(t, image, 201)
	var uploaded struct{ Data Image }
	if _ = json.Unmarshal(image.Body.Bytes(), &uploaded); uploaded.Data.ID == "" || uploaded.Data.Use != "products" || uploaded.Data.Name != "ring.png" || uploaded.Data.Size != int64(len(png)) {
		t.Fatal("image reply", image.Body.String())
	}
	var storedImage Image
	_ = a.db.Collection("images").FindOne(context.Background(), bson.M{"_id": uploaded.Data.ID}).Decode(&storedImage)
	if onDisk, err := os.ReadFile(a.uploadPath(storedImage.Path)); err != nil || !bytes.Equal(onDisk, png) || !strings.HasPrefix(storedImage.Path, dbOwner.TenantID+"/products/") || !strings.HasSuffix(storedImage.Path, uploaded.Data.ID+".png") {
		t.Fatal("image not stored under its company's products folder", storedImage.Path, err)
	}
	expectStatus(t, upload(first, "/api/images", "x.svg", []byte("<svg></svg>")), 400)
	expectStatus(t, upload(first, "/api/images", "x.png", png, "use", "../escape"), 400)
	expectStatus(t, second.request("PATCH", "/api/records/products/"+product.ID, gin.H{"name": "Gold ring", "images": []string{uploaded.Data.ID}}), 404)
	expectStatus(t, first.request("PATCH", "/api/records/products/"+product.ID, gin.H{"name": "Gold ring", "taxBps": 300, "saleRatePaise": 100000, "hsn": "7113", "images": []string{uploaded.Data.ID}}), 200)
	if got := first.request("GET", "/api/images/"+uploaded.Data.ID, nil); got.Code != 200 || !bytes.Equal(got.Body.Bytes(), png) {
		t.Fatal("image download", got.Code)
	}
	expectStatus(t, second.request("GET", "/api/images/"+uploaded.Data.ID, nil), 404)
	found := first.request("GET", "/api/products/search?q=P-TEST", nil)
	expectStatus(t, found, 200)
	var search struct {
		Data   []Record `json:"data"`
		Engine string   `json:"engine"`
	}
	if err = json.Unmarshal(found.Body.Bytes(), &search); err != nil || len(search.Data) == 0 || search.Data[0].ID != product.ID {
		t.Fatal("exact QR/code search failed", found.Body.String())
	}
	if search.Engine == "qdrant" {
		fuzzy := first.request("GET", "/api/products/search?q=gold+rng", nil)
		if !strings.Contains(fuzzy.Body.String(), product.ID) || strings.Contains(second.request("GET", "/api/products/search?q=gold+rng", nil).Body.String(), product.ID) {
			t.Fatal("Qdrant search missed the product or crossed companies", fuzzy.Body.String())
		}
	}
	expectStatus(t, first.request("PATCH", "/api/records/products/"+product.ID, gin.H{"name": "Gold ring", "taxBps": 300, "saleRatePaise": 100000, "stockGroups": []gin.H{{"name": "Touch 90-92", "minTouchBps": 9000, "maxTouchBps": 9200, "minStockMg": 5000}}}), 200)
	if g, _ := a.getRecord(context.Background(), dbOwner.TenantID, "products", product.ID); len(g.StockGroups) != 1 || g.StockGroups[0].ID == "" {
		t.Fatal("product stock group not saved with an ID", g.StockGroups)
	}
	expectStatus(t, first.request("PATCH", "/api/records/products/"+product.ID, gin.H{"name": "Gold ring", "stockGroups": []gin.H{{"name": "Backwards", "minTouchBps": 9200, "maxTouchBps": 9000}}}), 422)
	// A bulk edit changes only what it sends, on every chosen product or on none.
	bulkTwin := recordResponse(t, first.request("POST", "/api/records/products", gin.H{"name": "Gold chain", "metal": "Gold", "taxBps": 500, "saleRatePaise": 7000}))
	bulkIDs := []string{product.ID, bulkTwin.ID}
	expectStatus(t, first.request("PATCH", "/api/records/products", gin.H{"ids": bulkIDs, "purchaseRatePaise": 90000, "minStockMg": 2000, "stockGroups": []gin.H{{"name": "touch 90-92", "minTouchBps": 9100, "maxTouchBps": 9200, "minStockMg": 1000}, {"name": "Fine", "minTouchBps": 9900, "maxTouchBps": 10000}}}), 200)
	ring, _ := a.getRecord(context.Background(), dbOwner.TenantID, "products", product.ID)
	chain, _ := a.getRecord(context.Background(), dbOwner.TenantID, "products", bulkTwin.ID)
	if ring.PurchaseRatePaise != 90000 || chain.MinStockMg != 2000 || ring.SaleRatePaise != 100000 || chain.SaleRatePaise != 7000 || chain.TaxBps != 500 || len(ring.StockGroups) != 2 || ring.StockGroups[0].MinTouchBps != 9100 || len(chain.StockGroups) != 2 || chain.StockGroups[0].ID == ring.StockGroups[0].ID {
		t.Fatalf("bulk edit: %+v %+v", ring, chain)
	}
	expectStatus(t, first.request("PATCH", "/api/records/products", gin.H{"ids": bulkIDs, "saleRatePaise": 1, "hsn": "12"}), 422)
	expectStatus(t, first.request("PATCH", "/api/records/products", gin.H{"ids": bulkIDs, "saleRatePaise": 1, "stockGroups": []gin.H{{"name": "Backwards", "minTouchBps": 9200, "maxTouchBps": 9000}}}), 422)
	expectStatus(t, second.request("PATCH", "/api/records/products", gin.H{"ids": bulkIDs, "saleRatePaise": 1}), 422)
	expectStatus(t, first.request("PATCH", "/api/records/customers", gin.H{"ids": []string{customer.ID}}), 404)
	if g, _ := a.getRecord(context.Background(), dbOwner.TenantID, "products", bulkTwin.ID); g.SaleRatePaise != 7000 {
		t.Fatal("a refused bulk edit changed a product", g.SaleRatePaise)
	}
	invoiceInput := gin.H{"customerId": customer.ID, "metal": "Gold", "amountPaise": 1, "lines": []gin.H{{"productId": product.ID, "touchBps": 9160, "weightMg": 1000, "ratePaise": 100000000, "amountPaise": 1, "fineMg": 1}}}
	expectStatus(t, second.request("POST", "/api/records/invoices", invoiceInput), 422)
	expectStatus(t, first.request("POST", "/api/records/invoices", gin.H{"customerId": customer.ID, "type": "gift", "lines": invoiceInput["lines"]}), 400)
	inv := recordResponse(t, first.request("POST", "/api/records/invoices", invoiceInput))
	// 1 g net at Rs 10,00,000/kg = Rs 1,000.00, plus 3% tax = Rs 1,030.00; fine 1 g × 91.6% = 0.916 g.
	if inv.AmountPaise != 103000 || inv.Type != "sales" || inv.Lines[0].FineMg != 916 {
		t.Fatalf("client-controlled totals accepted: %d %+v", inv.AmountPaise, inv.Lines)
	}
	// A without-tax invoice charges no tax; products of the other metal are refused.
	plain := recordResponse(t, first.request("POST", "/api/records/invoices", gin.H{"customerId": customer.ID, "metal": "Gold", "noTax": true, "lines": invoiceInput["lines"]}))
	if plain.AmountPaise != 100000 || plain.Lines[0].TaxPaise != 0 || !plain.NoTax {
		t.Fatalf("without-tax invoice charged tax: %d %+v", plain.AmountPaise, plain.Lines)
	}
	expectStatus(t, first.request("DELETE", "/api/records/invoices/"+plain.ID, nil), 200)
	// The party's state decides the tax: CGST and SGST at home, IGST elsewhere, fixed when the bill is saved.
	away := recordResponse(t, first.request("POST", "/api/records/customers", gin.H{"name": "Away Party", "state": "maharashtra"}))
	if away.State != "Maharashtra" {
		t.Fatal("customer state not in title case", away.State)
	}
	local := recordResponse(t, first.request("POST", "/api/records/estimates", gin.H{"customerId": customer.ID, "metal": "Gold", "lines": invoiceInput["lines"]}))
	inter := recordResponse(t, first.request("POST", "/api/records/estimates", gin.H{"customerId": away.ID, "metal": "Gold", "igst": false, "lines": invoiceInput["lines"]}))
	if local.IGST || !inter.IGST || local.AmountPaise != 103000 || inter.AmountPaise != 103000 {
		t.Fatalf("tax split: local %v %d, other state %v %d", local.IGST, local.AmountPaise, inter.IGST, inter.AmountPaise)
	}
	expectStatus(t, first.request("DELETE", "/api/records/estimates/"+local.ID, nil), 200)
	expectStatus(t, first.request("DELETE", "/api/records/estimates/"+inter.ID, nil), 200)
	expectStatus(t, first.request("DELETE", "/api/records/customers/"+away.ID, nil), 200)
	expectStatus(t, first.request("POST", "/api/records/invoices", gin.H{"customerId": customer.ID, "metal": "Silver", "lines": invoiceInput["lines"]}), 422)
	balance := func(paise, gold, silver int64) {
		t.Helper()
		got, err := a.getRecord(context.Background(), dbOwner.TenantID, "customers", customer.ID)
		if err != nil || got.ClosingPaise != paise || got.ClosingFineGoldMg != gold || got.ClosingFineSilverMg != silver {
			t.Fatalf("closing balance %d/%d/%d, want %d/%d/%d (%v)", got.ClosingPaise, got.ClosingFineGoldMg, got.ClosingFineSilverMg, paise, gold, silver, err)
		}
	}
	// Saving an invoice issues it: stock and balance post at once, and there is no draft to issue.
	if inv.Status != "issued" || inv.Balance == nil {
		t.Fatal("saved invoice was not issued", inv.Status)
	}
	expectStatus(t, first.request("POST", "/api/records/invoices/"+inv.ID+"/issue", nil), 422)
	p, err := a.getRecord(context.Background(), dbOwner.TenantID, "products", product.ID)
	if err != nil || len(p.Stocks) != 1 || p.Stocks[0].WeightMg != 1000 {
		t.Fatal("invoice stock was not deducted exactly once", p.Stocks, err)
	}
	balance(98000, 916, 1500)
	expectStatus(t, first.request("POST", "/api/records/payments", gin.H{"invoiceId": inv.ID, "amountPaise": 1000}), 422)
	expectStatus(t, first.request("POST", "/api/records/payments", gin.H{"customerId": customer.ID, "metal": "Gold", "invoiceId": inv.ID, "amountPaise": 103001}), 422)
	expectStatus(t, first.request("POST", "/api/records/payments", gin.H{"customerId": customer.ID, "metal": "Gold", "invoiceId": inv.ID, "direction": "paid", "amountPaise": 1000}), 422)
	var wg sync.WaitGroup
	responses := make([]*httptest.ResponseRecorder, 2)
	for i := range responses {
		wg.Add(1)
		go func(i int) {
			defer wg.Done()
			responses[i] = first.request("POST", "/api/records/payments", gin.H{"code": fmt.Sprintf("PAY-CONCURRENT-%d", i), "customerId": customer.ID, "metal": "Gold", "invoiceId": inv.ID, "amountPaise": 60000, "method": "Bank transfer"})
		}(i)
	}
	wg.Wait()
	successes := 0
	for _, w := range responses {
		if w.Code == 201 {
			successes++
		} else {
			expectStatus(t, w, 422)
		}
	}
	if successes != 1 {
		t.Fatalf("expected exactly one concurrent payment to succeed, got %d", successes)
	}
	expectStatus(t, first.request("POST", "/api/records/payments", gin.H{"customerId": customer.ID, "metal": "Gold", "invoiceId": inv.ID, "amountPaise": 43000, "method": "Cash"}), 201)
	paid, err := a.getRecord(context.Background(), dbOwner.TenantID, "invoices", inv.ID)
	if err != nil || paid.PaidPaise != 103000 || paid.Status != "paid" {
		t.Fatal("invoice payment ledger is inconsistent", err)
	}
	// An invoice with payments set against it stays until those payments are changed.
	expectStatus(t, first.request("DELETE", "/api/records/invoices/"+inv.ID, nil), 422)
	balance(-5000, 916, 1500)
	expectStatus(t, first.request("POST", "/api/records/payments", gin.H{"customerId": customer.ID, "metal": "Gold", "fineMg": 916}), 201)
	balance(-5000, 0, 1500)
	metalStock := func(gold, silver int64) {
		t.Helper()
		var co Company
		if err := a.db.Collection("companies").FindOne(context.Background(), bson.M{"_id": dbOwner.TenantID}).Decode(&co); err != nil || co.GoldMg != gold || co.SilverMg != silver {
			t.Fatalf("metal stock %d/%d, want %d/%d (%v)", co.GoldMg, co.SilverMg, gold, silver, err)
		}
	}
	// Fine received comes into metal stock as an entry tied to its payment, which cannot be deleted.
	metalStock(916, 0)
	var fineEntry Record
	if err = a.db.Collection("records").FindOne(context.Background(), bson.M{"tid": dbOwner.TenantID, "kind": "commodities", "pay_id": bson.M{"$gt": ""}}).Decode(&fineEntry); err != nil || fineEntry.Direction != "in" || fineEntry.WeightMg != 916 {
		t.Fatal("fine payment made no metal stock entry", err)
	}
	expectStatus(t, first.request("DELETE", "/api/records/commodities/"+fineEntry.ID, nil), 422)
	expectStatus(t, first.request("POST", "/api/records/commodities", gin.H{"name": "melting loss", "metal": "Gold", "direction": "out", "weightMg": 1000}), 422)
	manual := recordResponse(t, first.request("POST", "/api/records/commodities", gin.H{"name": "melting loss", "metal": "Gold", "direction": "out", "weightMg": 16}))
	if manual.Name != "Melting Loss" {
		t.Fatal("metal stock entry name not in title case", manual.Name)
	}
	metalStock(900, 0)
	expectStatus(t, first.request("DELETE", "/api/records/commodities/"+manual.ID, nil), 200)
	// A stock check keeps what was weighed against the computer's stock that day and moves nothing.
	check := recordResponse(t, first.request("POST", "/api/records/commodities", gin.H{"metal": "Gold", "direction": "check", "weightMg": 1000, "bookMg": 5}))
	if check.Name != "Stock Check" || check.WeightMg != 1000 || check.BookMg != 916 {
		t.Fatalf("stock check: %q weighed %d, computer %d", check.Name, check.WeightMg, check.BookMg)
	}
	old := recordResponse(t, first.request("POST", "/api/records/commodities", gin.H{"metal": "Gold", "direction": "check", "weightMg": 0, "date": "2020-01-01"}))
	if old.BookMg != 0 {
		t.Fatal("a check counted entries after its date", old.BookMg)
	}
	expectStatus(t, first.request("PATCH", "/api/records/commodities/"+old.ID, gin.H{"name": old.Name, "direction": "in", "weightMg": 950, "date": check.Date}), 200)
	edited, _ := a.getRecord(context.Background(), dbOwner.TenantID, "commodities", old.ID)
	if edited.Direction != "check" || edited.WeightMg != 950 || edited.BookMg != 916 {
		t.Fatalf("edited stock check: %+v", edited)
	}
	metalStock(916, 0)
	expectStatus(t, first.request("DELETE", "/api/records/commodities/"+check.ID, nil), 200)
	expectStatus(t, first.request("DELETE", "/api/records/commodities/"+old.ID, nil), 200)
	metalStock(916, 0)
	// Posted records can be edited and deleted: the API reverses them and posts the corrected one.
	stockAt := func(want int64) {
		t.Helper()
		p, _ := a.getRecord(context.Background(), dbOwner.TenantID, "products", product.ID)
		i := slices.IndexFunc(p.Stocks, func(s Stock) bool { return s.TouchBps == 9160 })
		if i < 0 || p.Stocks[i].WeightMg != want {
			t.Fatalf("stock at 91.6%% is %v, want %d", p.Stocks, want)
		}
	}
	line := func(mg int) []gin.H {
		return []gin.H{{"productId": product.ID, "touchBps": 9160, "weightMg": mg, "ratePaise": 100000}}
	}
	posted := recordResponse(t, first.request("POST", "/api/records/invoices", gin.H{"customerId": customer.ID, "metal": "Gold", "noTax": true, "lines": line(200)}))
	stockAt(800)
	balance(-4980, 183, 1500)
	expectStatus(t, first.request("PATCH", "/api/records/invoices/"+posted.ID, gin.H{"customerId": customer.ID, "noTax": true, "lines": line(500)}), 200)
	stockAt(500)
	balance(-4950, 458, 1500)
	pay := recordResponse(t, first.request("POST", "/api/records/payments", gin.H{"customerId": customer.ID, "metal": "Gold", "invoiceId": posted.ID, "amountPaise": 50, "method": "Cash", "fineMg": 100}))
	balance(-5000, 358, 1500)
	metalStock(1016, 0)
	expectStatus(t, first.request("DELETE", "/api/records/invoices/"+posted.ID, nil), 422)
	expectStatus(t, first.request("PATCH", "/api/records/payments/"+pay.ID, gin.H{"customerId": customer.ID, "direction": "received", "amountPaise": 50, "method": "Cash", "fineMg": 200}), 200)
	if got, _ := a.getRecord(context.Background(), dbOwner.TenantID, "invoices", posted.ID); got.PaidPaise != 0 || got.Status != "issued" {
		t.Fatal("editing a payment off its invoice left it allocated", got.PaidPaise, got.Status)
	}
	balance(-5000, 258, 1500)
	metalStock(1116, 0)
	expectStatus(t, first.request("DELETE", "/api/records/payments/"+pay.ID, nil), 200)
	balance(-4950, 458, 1500)
	metalStock(916, 0)
	if n, _ := a.db.Collection("records").CountDocuments(context.Background(), bson.M{"tid": dbOwner.TenantID, "pay_id": pay.ID, "is_delete": bson.M{"$ne": true}}); n != 0 {
		t.Fatal("a deleted payment kept its metal stock entry")
	}
	expectStatus(t, first.request("DELETE", "/api/records/invoices/"+posted.ID, nil), 200)
	stockAt(1000)
	balance(-5000, 0, 1500)
	metalStock(916, 0)
	// Rate cut: 1.5 g fine silver at Rs 100/g settles the fine and adds Rs 150 to the amount.
	cut := recordResponse(t, first.request("POST", "/api/records/payments", gin.H{"customerId": customer.ID, "metal": "Silver", "cutFineMg": 1500, "ratePaise": 10000, "cutPaise": 1}))
	if cut.CutPaise != 15000 || cut.AmountPaise != 0 {
		t.Fatalf("rate cut amount %d", cut.CutPaise)
	}
	balance(10000, 0, 0)
	expectStatus(t, first.request("POST", "/api/records/payments", gin.H{"customerId": customer.ID, "metal": "Gold", "direction": "paid", "amountPaise": 2500, "method": "Cash"}), 201)
	balance(12500, 0, 0)
	// One payment holds cash, fine and a rate cut together: Rs 10 cash, 10 mg fine gold and
	// 20 mg cut at Rs 1,000/g (Rs 20). Only the fine part enters metal stock.
	both := recordResponse(t, first.request("POST", "/api/records/payments", gin.H{"customerId": customer.ID, "metal": "Gold", "amountPaise": 1000, "method": "Cash", "fineMg": 10, "cutFineMg": 20, "ratePaise": 100000}))
	if both.AmountPaise != 1000 || both.FineMg != 10 || both.CutPaise != 2000 {
		t.Fatalf("combined payment %d/%d/%d", both.AmountPaise, both.FineMg, both.CutPaise)
	}
	balance(13500, -30, 0)
	metalStock(926, 0)
	// Rows: Rs 5 cash and Rs 3 UPI, 5 mg fine, and fine cuts of 10 mg at Rs 1,000/g and 10 mg at Rs 2,000/g
	// (Rs 30): the amount moves −8 + 30, the fine −25 mg; deleting it puts everything back.
	rows := recordResponse(t, first.request("POST", "/api/records/payments", gin.H{"customerId": customer.ID, "metal": "Gold", "parts": []gin.H{
		{"mode": "cash", "amountPaise": 500, "method": "Cash"}, {"mode": "cash", "amountPaise": 300, "method": "UPI"}, {"mode": "fine", "fineMg": 5},
		{"mode": "cut", "fineMg": 10, "ratePaise": 100000}, {"mode": "cut", "fineMg": 10, "ratePaise": 200000}}}))
	if rows.AmountPaise != 800 || rows.Method != "Cash, UPI" || rows.FineMg != 5 || rows.CutFineMg != 20 || rows.CutPaise != 3000 || len(rows.Parts) != 5 {
		t.Fatalf("payment rows %+v", rows)
	}
	balance(13500+2200, -55, 0)
	metalStock(931, 0)
	expectStatus(t, first.request("DELETE", "/api/records/payments/"+rows.ID, nil), 200)
	balance(13500, -30, 0)
	metalStock(926, 0)
	expectStatus(t, first.request("POST", "/api/records/payments", gin.H{"customerId": customer.ID, "metal": "Gold"}), 422)
	purchase := recordResponse(t, first.request("POST", "/api/records/invoices", gin.H{"customerId": customer.ID, "metal": "Gold", "type": "purchase", "lines": []gin.H{{"productId": product.ID, "touchBps": 9250, "weightMg": 3000, "bags": []gin.H{{"count": 2, "bagWeightMg": 500}}, "ratePaise": 1000000}}}))
	p, _ = a.getRecord(context.Background(), dbOwner.TenantID, "products", product.ID)
	if len(p.Stocks) != 2 || p.Stocks[1].TouchBps != 9250 || p.Stocks[1].WeightMg != 2000 {
		t.Fatal("purchase did not add net stock at its touch", p.Stocks)
	}
	// 2 g net × Rs 10,000/kg = Rs 20 + 3% = Rs 20.60 owed to the vendor; fine 2 g × 92.5% = 1.85 g.
	balance(13500-2060, -30-1850, 0)
	rack := recordResponse(t, first.request("POST", "/api/records/racks", gin.H{"name": "Rack A1", "weightMg": 1, "keepStock": true, "rackItems": []gin.H{{"productId": product.ID, "productName": "spoofed", "touchBps": 9160, "weightMg": 700}, {"productId": product.ID, "touchBps": 9250, "weightMg": 300}}}))
	if rack.WeightMg != 1000 || rack.RackItems[0].ProductName != "Gold Ring" || rack.QRCode != rack.Code {
		t.Fatal("rack weight, product name or QR code not set by the API", rack)
	}
	expectStatus(t, first.request("POST", "/api/records/racks", gin.H{"name": "Rack A2", "qrCode": rack.QRCode}), 409)
	expectStatus(t, first.request("POST", "/api/records/racks", gin.H{"name": "Rack A3", "rackItems": []gin.H{{"productId": "missing", "touchBps": 9160, "weightMg": 1}}}), 422)
	// Scanning a product onto a rack adds the weight to the rack and to the product's stock.
	expectStatus(t, first.request("POST", "/api/records/racks/"+rack.ID+"/stock", gin.H{"productId": product.ID, "touchBps": 9160, "weightMg": 250}), 200)
	scanned, _ := a.getRecord(context.Background(), dbOwner.TenantID, "racks", rack.ID)
	p, _ = a.getRecord(context.Background(), dbOwner.TenantID, "products", product.ID)
	if scanned.WeightMg != 1250 || scanned.RackItems[0].WeightMg != 950 || p.Stocks[0].WeightMg != 1250 {
		t.Fatal("rack scan did not add to rack and stock", scanned.RackItems, p.Stocks)
	}
	expectStatus(t, second.request("POST", "/api/records/racks/"+rack.ID+"/stock", gin.H{"productId": product.ID, "touchBps": 9160, "weightMg": 250}), 404)
	// Shifting moves rack weight to another rack; product stock stays as it is.
	shelf := recordResponse(t, first.request("POST", "/api/records/racks", gin.H{"name": "shelf b"}))
	shift := func(from, to string, weight int64) *httptest.ResponseRecorder {
		return first.request("POST", "/api/records/racks/"+from+"/shift", gin.H{"toRackId": to, "productId": product.ID, "touchBps": 9160, "weightMg": weight})
	}
	expectStatus(t, shift(rack.ID, shelf.ID, 951), 422)
	expectStatus(t, shift(rack.ID, rack.ID, 1), 400)
	expectStatus(t, shift(rack.ID, shelf.ID, 200), 200)
	scanned, _ = a.getRecord(context.Background(), dbOwner.TenantID, "racks", rack.ID)
	moved, _ := a.getRecord(context.Background(), dbOwner.TenantID, "racks", shelf.ID)
	if scanned.RackItems[0].WeightMg != 750 || moved.WeightMg != 200 || moved.RackItems[0].ProductName != "Gold Ring" {
		t.Fatal("rack shift did not move the weight", scanned.RackItems, moved.RackItems)
	}
	// A purchase line stores its net weight on its rack; a sale from a rack needs that weight there.
	intoRack := recordResponse(t, first.request("POST", "/api/records/invoices", gin.H{"customerId": customer.ID, "metal": "Gold", "type": "purchase", "lines": []gin.H{{"productId": product.ID, "rackId": shelf.ID, "touchBps": 9250, "weightMg": 1000}}}))
	if intoRack.Lines[0].RackName != "Shelf B" {
		t.Fatal("line rack name not set", intoRack.Lines[0])
	}
	moved, _ = a.getRecord(context.Background(), dbOwner.TenantID, "racks", shelf.ID)
	if moved.WeightMg != 1200 || len(moved.RackItems) != 2 {
		t.Fatal("purchase did not store on its rack", moved.RackItems)
	}
	issued, _ := a.getRecord(context.Background(), dbOwner.TenantID, "invoices", intoRack.ID)
	if issued.Balance == nil || issued.Balance.AfterFineMg-issued.Balance.BeforeFineMg != -925 {
		t.Fatal("issued invoice has no balance before and after", issued.Balance)
	}
	expectStatus(t, first.request("POST", "/api/records/invoices", gin.H{"customerId": customer.ID, "metal": "Gold", "lines": []gin.H{{"productId": product.ID, "rackId": shelf.ID, "touchBps": 9160, "weightMg": 201}}}), 422)
	// A scan reaches only a page listening on its channel, within the same company.
	channel := uuid.NewString()
	expectStatus(t, first.request("POST", "/api/scan/not-a-channel", gin.H{"productId": product.ID}), 400)
	expectStatus(t, first.request("POST", "/api/scan/"+channel, gin.H{"productId": product.ID}), 404)
	listener := a.redis.Subscribe(context.Background(), "annexprime:scan:"+dbOwner.TenantID+":"+channel)
	if _, err = listener.Receive(context.Background()); err != nil {
		t.Fatal(err)
	}
	expectStatus(t, second.request("POST", "/api/scan/"+channel, gin.H{"productId": product.ID}), 404)
	expectStatus(t, first.request("POST", "/api/scan/"+channel, gin.H{"productId": product.ID, "rackId": shelf.ID, "touchBps": 9160}), 200)
	if m := <-listener.Channel(); !strings.Contains(m.Payload, `"productId":"`+product.ID+`"`) || !strings.Contains(m.Payload, `"rackId":"`+shelf.ID+`"`) {
		t.Fatal("scan not published", m.Payload)
	}
	expectStatus(t, first.request("POST", "/api/scan/"+channel, gin.H{}), 400)
	expectStatus(t, first.request("POST", "/api/scan/"+channel, gin.H{"device": "phone-1"}), 200)
	if m := <-listener.Channel(); !strings.Contains(m.Payload, `"device":"phone-1"`) {
		t.Fatal("device hello not published", m.Payload)
	}
	_ = listener.Close()
	// Orders: priced lines, edits while open, then ready and invoiced (issued at once).
	order := recordResponse(t, first.request("POST", "/api/records/orders", gin.H{"customerId": customer.ID, "metal": "Gold", "dueDate": "2030-01-01", "lines": []gin.H{{"productId": product.ID, "touchBps": 9160, "weightMg": 2000, "ratePaise": 100000}}}))
	if order.Status != "open" || order.AmountPaise != 206 {
		t.Fatal("order not priced", order.Status, order.AmountPaise)
	}
	expectStatus(t, first.request("POST", "/api/records/orders/"+order.ID+"/convert", nil), 422)
	expectStatus(t, first.request("PATCH", "/api/records/orders/"+order.ID, gin.H{"customerId": customer.ID, "name": "wedding set", "lines": []gin.H{{"productId": product.ID, "touchBps": 9160, "weightMg": 4000, "ratePaise": 100000}}}), 200)
	for _, status := range []string{"in_progress", "ready"} {
		expectStatus(t, first.request("PATCH", "/api/records/orders/"+order.ID, gin.H{"status": status}), 200)
	}
	expectStatus(t, first.request("PATCH", "/api/records/orders/"+order.ID, gin.H{"customerId": customer.ID, "lines": []gin.H{}}), 422)
	// Only 1.25 g is in stock at 91.6%: invoicing the 4 g order fails until stock arrives.
	expectStatus(t, first.request("POST", "/api/records/orders/"+order.ID+"/convert", nil), 422)
	expectStatus(t, first.request("POST", "/api/records/products/"+product.ID+"/stock", gin.H{"delta": 4000, "touchBps": 9160, "reason": "Made for the order"}), 200)
	fromOrder := recordResponse(t, first.request("POST", "/api/records/orders/"+order.ID+"/convert", nil))
	if fromOrder.Kind != "invoices" || fromOrder.Status != "issued" || fromOrder.Balance == nil || fromOrder.AmountPaise != 412 {
		t.Fatal("order did not become an issued invoice", fromOrder.Status, fromOrder.AmountPaise)
	}
	if o, _ := a.getRecord(context.Background(), dbOwner.TenantID, "orders", order.ID); o.Status != "completed" || o.ConvertedID != fromOrder.ID || o.Name != "Wedding Set" {
		t.Fatal("order not completed by invoicing", o.Status, o.Name)
	}
	comment := first.request("POST", "/api/records/invoices/"+purchase.ID+"/comments", gin.H{"text": "Checked on the scale"})
	expectStatus(t, comment, 201)
	expectStatus(t, second.request("POST", "/api/records/invoices/"+purchase.ID+"/comments", gin.H{"text": "x"}), 404)
	secondProduct := recordResponse(t, first.request("POST", "/api/records/products", gin.H{"name": "Gold chain", "metal": "Gold", "saleRatePaise": 20000}))
	// The second line has no stock: the whole invoice is refused and the first line's stock stays.
	expectStatus(t, first.request("POST", "/api/records/invoices", gin.H{"customerId": customer.ID, "metal": "Gold", "lines": []gin.H{{"productId": product.ID, "touchBps": 9160, "weightMg": 1000}, {"productId": secondProduct.ID, "touchBps": 9250, "weightMg": 1000}}}), 422)
	p, _ = a.getRecord(context.Background(), dbOwner.TenantID, "products", product.ID)
	if len(p.Stocks) != 2 || p.Stocks[0].WeightMg != 1250 {
		t.Fatal("failed invoice leaked a stock deduction")
	}
	stock := "/api/records/products/" + secondProduct.ID + "/stock"
	expectStatus(t, first.request("POST", stock, gin.H{"delta": 5000, "reason": "Missing touch"}), 400)
	expectStatus(t, first.request("POST", stock, gin.H{"delta": 5000, "touchBps": 9250, "reason": "Opening stock"}), 200)
	expectStatus(t, first.request("POST", stock, gin.H{"delta": 2000, "touchBps": 8000, "reason": "Second touch"}), 200)
	expectStatus(t, first.request("POST", stock, gin.H{"delta": -6000, "touchBps": 9250, "reason": "Too much"}), 422)
	expectStatus(t, first.request("POST", stock, gin.H{"delta": -5000, "touchBps": 9250, "reason": "Sold out"}), 200)
	sp, _ := a.getRecord(context.Background(), dbOwner.TenantID, "products", secondProduct.ID)
	if len(sp.Stocks) != 1 || sp.Stocks[0].TouchBps != 8000 || sp.Stocks[0].WeightMg != 2000 || sp.Stocks[0].AddedAt.IsZero() {
		t.Fatal("stock lines were not kept per touch", sp.Stocks)
	}
	// Rack and product stock stay together. Edit a rack: weight added enters stock, a line removed or
	// moved to another product leaves it; a stale form and an over-placement are refused.
	stockOf := func(id string, touch int64) int64 {
		x, _ := a.getRecord(context.Background(), dbOwner.TenantID, "products", id)
		for _, s := range x.Stocks {
			if s.TouchBps == touch {
				return s.WeightMg
			}
		}
		return 0
	}
	bin := recordResponse(t, first.request("POST", "/api/records/racks", gin.H{"name": "Bin", "rackItems": []gin.H{{"productId": secondProduct.ID, "touchBps": 7000, "weightMg": 1000}}}))
	if bin.RackItems[0].AddedAt.IsZero() || stockOf(secondProduct.ID, 7000) != 1000 {
		t.Fatal("a new rack's lines did not enter stock", bin.RackItems, stockOf(secondProduct.ID, 7000))
	}
	binPath := "/api/records/racks/" + bin.ID
	expectStatus(t, first.request("PATCH", binPath, gin.H{"name": "Bin", "baseAt": bin.UpdatedAt.Add(-time.Hour), "rackItems": []gin.H{{"productId": secondProduct.ID, "touchBps": 7000, "weightMg": 1}}}), 422)
	if stockOf(secondProduct.ID, 7000) != 1000 {
		t.Fatal("a stale rack form moved stock")
	}
	expectStatus(t, first.request("PATCH", binPath, gin.H{"name": "Bin", "rackItems": []gin.H{{"productId": secondProduct.ID, "touchBps": 7000, "weightMg": 400}, {"productId": secondProduct.ID, "touchBps": 7500, "weightMg": 150}}}), 200)
	if stockOf(secondProduct.ID, 7000) != 400 || stockOf(secondProduct.ID, 7500) != 150 {
		t.Fatal("rack edit did not move product stock", stockOf(secondProduct.ID, 7000), stockOf(secondProduct.ID, 7500))
	}
	expectStatus(t, first.request("PATCH", binPath, gin.H{"name": "Bin", "rackItems": []gin.H{{"productId": product.ID, "touchBps": 7500, "weightMg": 150}}}), 200)
	if stockOf(secondProduct.ID, 7000) != 0 || stockOf(secondProduct.ID, 7500) != 0 || stockOf(product.ID, 7500) != 150 {
		t.Fatal("changing a rack line's product did not move stock from one to the other")
	}
	// Placing only records the rack, up to what no rack holds yet.
	expectStatus(t, first.request("POST", binPath+"/stock", gin.H{"productId": secondProduct.ID, "touchBps": 8000, "weightMg": 2001, "keepStock": true}), 422)
	expectStatus(t, first.request("POST", binPath+"/stock", gin.H{"productId": secondProduct.ID, "touchBps": 8000, "weightMg": 1500, "keepStock": true}), 200)
	if stockOf(secondProduct.ID, 8000) != 2000 {
		t.Fatal("placing stock on a rack changed the stock")
	}
	// The product form: moves with a reason. Stock below what racks hold takes it off them, and so does a sale without a rack.
	productPath := "/api/records/products/" + secondProduct.ID
	moves := gin.H{"name": "Gold chain", "stockMoves": []gin.H{{"touchBps": 8000, "weightMg": -700}, {"touchBps": 8200, "weightMg": 300}}}
	expectStatus(t, first.request("PATCH", productPath, moves), 422)
	moves["stockReason"] = "Counted"
	expectStatus(t, first.request("PATCH", productPath, moves), 200)
	bin, _ = a.getRecord(context.Background(), dbOwner.TenantID, "racks", bin.ID)
	if stockOf(secondProduct.ID, 8000) != 1300 || stockOf(secondProduct.ID, 8200) != 300 || bin.WeightMg != 150+1300 {
		t.Fatal("product form did not move stock and trim the rack", stockOf(secondProduct.ID, 8000), bin.RackItems)
	}
	expectStatus(t, first.request("POST", "/api/records/invoices", gin.H{"customerId": customer.ID, "metal": "Gold", "lines": []gin.H{{"productId": secondProduct.ID, "touchBps": 8000, "weightMg": 300}}}), 201)
	if bin, _ = a.getRecord(context.Background(), dbOwner.TenantID, "racks", bin.ID); bin.WeightMg != 150+1000 {
		t.Fatal("a sale without a rack left more on the rack than in stock", bin.RackItems)
	}
	// A purchase billed at 50% and stored at 50.5%: fine follows the bill, stock and rack the stored purity, also when reversed.
	bought := recordResponse(t, first.request("POST", "/api/records/invoices", gin.H{"customerId": customer.ID, "metal": "Gold", "type": "purchase", "lines": []gin.H{{"productId": secondProduct.ID, "rackId": bin.ID, "touchBps": 5000, "stockTouchBps": 5050, "weightMg": 1000}}}))
	if bought.Lines[0].FineMg != 500 || stockOf(secondProduct.ID, 5050) != 1000 || stockOf(secondProduct.ID, 5000) != 0 {
		t.Fatal("stock purity not kept apart from the bill", bought.Lines[0], stockOf(secondProduct.ID, 5050))
	}
	if bin, _ = a.getRecord(context.Background(), dbOwner.TenantID, "racks", bin.ID); !slices.ContainsFunc(bin.RackItems, func(i RackItem) bool { return i.TouchBps == 5050 && i.WeightMg == 1000 }) {
		t.Fatal("purchase not stored on the rack at its stock purity", bin.RackItems)
	}
	expectStatus(t, first.request("DELETE", "/api/records/invoices/"+bought.ID, nil), 200)
	if stockOf(secondProduct.ID, 5050) != 0 {
		t.Fatal("deleting the purchase left its stock purity in stock")
	}
	sale := recordResponse(t, first.request("POST", "/api/records/invoices", gin.H{"customerId": customer.ID, "metal": "Gold", "lines": []gin.H{{"productId": secondProduct.ID, "touchBps": 8000, "stockTouchBps": 5050, "weightMg": 1}}}))
	if sale.Lines[0].StockTouchBps != 0 {
		t.Fatal("stock purity is for purchases only", sale.Lines[0])
	}
	estimate := recordResponse(t, first.request("POST", "/api/records/estimates", gin.H{"customerId": customer.ID, "metal": "Gold", "lines": []gin.H{{"productId": product.ID, "touchBps": 9160, "weightMg": 1000}}}))
	expectStatus(t, first.request("DELETE", "/api/records/estimates/"+estimate.ID, nil), 200)
	var deleted Record
	if err = a.db.Collection("records").FindOne(context.Background(), bson.M{"_id": estimate.ID, "tid": dbOwner.TenantID}).Decode(&deleted); err != nil || !deleted.IsDelete || deleted.DeletedBy != owner.ID || deleted.DeletedAt == nil {
		t.Fatal("soft-deleted document or metadata missing", err)
	}
	liveList := first.request("GET", "/api/records/estimates", nil)
	if strings.Contains(liveList.Body.String(), estimate.ID) {
		t.Fatal("soft-deleted estimate visible in active records")
	}
	unused := recordResponse(t, first.request("POST", "/api/records/customers", gin.H{"name": "Disposable test customer"}))
	expectStatus(t, first.request("DELETE", "/api/records/customers/"+unused.ID, nil), 200)
	// A deleted customer is gone from lists and search, and no invoice, estimate or payment can use it.
	for _, path := range []string{"/api/records/customers", "/api/search?q=Disposable"} {
		if got := first.request("GET", path, nil); strings.Contains(got.Body.String(), unused.ID) {
			t.Fatal("deleted customer still listed", path)
		}
	}
	for _, kind := range []string{"invoices", "estimates", "orders"} {
		expectStatus(t, first.request("POST", "/api/records/"+kind, gin.H{"customerId": unused.ID, "metal": "Gold", "lines": []gin.H{{"productId": product.ID, "touchBps": 9160, "weightMg": 1}}}), 422)
	}
	expectStatus(t, first.request("POST", "/api/records/payments", gin.H{"customerId": unused.ID, "metal": "Gold", "amountPaise": 100}), 422)
	expectStatus(t, first.request("DELETE", "/api/records/customers/"+customer.ID, nil), 422)
	teamResponse := first.request("POST", "/api/team", gin.H{"name": "Read Only", "email": "viewer@example.test", "password": password, "role": "viewer"})
	expectStatus(t, teamResponse, 201)
	var created struct{ Data User }
	_ = json.Unmarshal(teamResponse.Body.Bytes(), &created)
	viewerUser := created.Data
	viewer := &testClient{router: router, ip: "192.0.2.44"}
	clients = append(clients, viewer)
	viewer.authenticate(t, viewer.request("POST", "/api/auth/login", gin.H{"login": "viewer@example.test", "password": password}))
	expectStatus(t, viewer.request("POST", "/api/records/customers", gin.H{"name": "Forbidden"}), 403)
	expectStatus(t, viewer.request("GET", "/api/audit", nil), 403)
	expectStatus(t, first.request("PATCH", "/api/team/"+viewerUser.ID, gin.H{"role": "viewer", "active": false}), 200)
	expectStatus(t, viewer.request("GET", "/api/records/customers", nil), 401)
	auditResponse := first.request("GET", "/api/audit?limit=200", nil)
	expectStatus(t, auditResponse, 200)
	var auditResult struct {
		Data []Audit `json:"data"`
	}
	if err = json.Unmarshal(auditResponse.Body.Bytes(), &auditResult); err != nil {
		t.Fatal(err)
	}
	// stockLines reads a snapshot's stock as touch:weight, without the dates it carries.
	stockLines := func(v any) string {
		out := ""
		rows, _ := v.([]any)
		for _, row := range rows {
			s, _ := row.(map[string]any)
			out += fmt.Sprintf("%v:%v ", s["touchBps"], s["weightMg"])
		}
		return out
	}
	foundUpdate, foundDelete, foundStock := false, false, false
	for _, event := range auditResult.Data {
		if event.ActorID == "" || event.ActorEmail == "" || event.ActorRole == "" || event.RequestID == "" || event.IP == "" || event.UserAgent == "" {
			t.Fatal("audit identity or request metadata missing", event.Action, event.Path, event.Detail)
		}
		if event.RecordID == customer.ID && event.Action == "updated customers" {
			foundUpdate = event.Before["name"] == "Original Customer" && event.After["name"] == "Updated Customer"
		}
		if event.RecordID == estimate.ID && event.Action == "deleted estimates" {
			foundDelete = event.Before["is_delete"] == false && event.After["is_delete"] == true
		}
		if event.RecordID == product.ID && event.Action == "stock moved" {
			foundStock = stockLines(event.Before["stocks"]) == "9160:2000 " && stockLines(event.After["stocks"]) == "9160:1000 "
		}
	}
	if !foundUpdate || !foundDelete || !foundStock {
		t.Fatalf("missing audit update=%v delete=%v stock=%v", foundUpdate, foundDelete, foundStock)
	}
	auditText := auditResponse.Body.String()
	if strings.Contains(auditText, "passwordHash") || strings.Contains(auditText, password) || strings.Contains(auditText, "csrfToken") {
		t.Fatal("secret found in audit output")
	}
	otherAudit := second.request("GET", "/api/audit?recordId="+customer.ID, nil)
	if strings.Contains(otherAudit.Body.String(), customer.ID) {
		t.Fatal("cross-company audit leaked")
	}
	// Rack auto-remove: small lines unused for the set time leave the rack and stay in stock; heavy or recently billed lines stay.
	idle := recordResponse(t, first.request("POST", "/api/records/racks", gin.H{"name": "Idle", "rackItems": []gin.H{{"productId": secondProduct.ID, "touchBps": 6000, "weightMg": 300}, {"productId": secondProduct.ID, "touchBps": 6100, "weightMg": 2300}, {"productId": secondProduct.ID, "touchBps": 6200, "weightMg": 300}}}))
	oldBuy := recordResponse(t, first.request("POST", "/api/records/invoices", gin.H{"customerId": customer.ID, "metal": "Gold", "type": "purchase", "date": "2024-01-15", "lines": []gin.H{{"productId": secondProduct.ID, "rackId": idle.ID, "touchBps": 6300, "weightMg": 200}}}))
	expectStatus(t, first.request("POST", "/api/records/invoices", gin.H{"customerId": customer.ID, "metal": "Gold", "lines": []gin.H{{"productId": secondProduct.ID, "touchBps": 6200, "weightMg": 1}}}), 201)
	longAgo := time.Now().UTC().AddDate(-2, 0, 0)
	if _, err = a.db.Collection("records").UpdateOne(context.Background(), bson.M{"_id": idle.ID}, bson.M{"$set": bson.M{"r_items.$[].u_at": longAgo, "r_items.$[].at": longAgo}}); err != nil {
		t.Fatal(err)
	}
	rackRule := gin.H{"metal": "Gold", "weightDecimals": 3, "lowStockMail": true, "rackClear": true, "rackClearMg": 300, "rackClearAfter": 3, "rackClearUnit": "months"}
	expectStatus(t, first.request("PATCH", "/api/company/settings", rackRule), 400)
	rackRule["rackClearAfter"] = 6
	ruled := first.request("PATCH", "/api/company/settings", rackRule)
	expectStatus(t, ruled, 200)
	if !strings.Contains(ruled.Body.String(), "2 unused rack lines removed") {
		t.Fatal("saving the rule did not report what came off", ruled.Body.String())
	}
	idle, _ = a.getRecord(context.Background(), dbOwner.TenantID, "racks", idle.ID)
	if idle.WeightMg != 2300+299 || len(idle.RackItems) != 2 || idle.RackItems[0].TouchBps != 6100 || idle.RackItems[1].TouchBps != 6200 {
		t.Fatal("auto-remove took the wrong lines", idle.WeightMg, idle.RackItems)
	}
	if stockOf(secondProduct.ID, 6000) != 300 || stockOf(secondProduct.ID, 6300) != 200 {
		t.Fatal("auto-remove changed product stock", stockOf(secondProduct.ID, 6000), stockOf(secondProduct.ID, 6300))
	}
	var cleared Audit
	if err = a.db.Collection("audit").FindOne(context.Background(), bson.M{"tid": dbOwner.TenantID, "action": "auto-removed rack stock", "rec_id": idle.ID}).Decode(&cleared); err != nil || cleared.Actor != "Automatic" || !strings.Contains(cleared.Detail, "not used for 6 months") {
		t.Fatal("auto-remove was not logged", err, cleared)
	}
	if removed, e := a.clearRacks(context.Background(), Company{ID: dbOwner.TenantID, Settings: &Settings{RackClear: true, RackClearMg: 300, RackClearAfter: 6, RackClearUnit: "months"}}); e != nil || removed != 0 {
		t.Fatal("a second check should find nothing", removed, e)
	}
	// The purchase stored on the rack still reverses though its line has gone.
	expectStatus(t, first.request("DELETE", "/api/records/invoices/"+oldBuy.ID, nil), 200)
	if stockOf(secondProduct.ID, 6300) != 0 {
		t.Fatal("reversing the purchase left its stock")
	}
	rackRule["rackClear"] = false
	expectStatus(t, first.request("PATCH", "/api/company/settings", rackRule), 200)
	// Files: upload, list, view, refuse other companies and HTML, delete.
	pdf := []byte("%PDF-1.4\n1 0 obj<<>>endobj\ntrailer<<>>\n%%EOF")
	up := upload(first, "/api/files", "../Bill of sale.pdf", pdf)
	expectStatus(t, up, 201)
	var stored struct{ Data File }
	_ = json.Unmarshal(up.Body.Bytes(), &stored)
	if stored.Data.Name != "Bill of sale.pdf" || stored.Data.Type != "application/pdf" {
		t.Fatal("file name or type", stored.Data)
	}
	var storedFile File
	_ = a.db.Collection("files").FindOne(context.Background(), bson.M{"_id": stored.Data.ID}).Decode(&storedFile)
	if !strings.HasPrefix(storedFile.Path, dbOwner.TenantID+"/files/") || !strings.HasSuffix(storedFile.Path, stored.Data.ID+".pdf") {
		t.Fatal("file not stored under its company's files folder", storedFile.Path)
	}
	expectStatus(t, upload(first, "/api/files", "page.html", []byte("<script>alert(1)</script>")), 400)
	expectStatus(t, upload(first, "/api/files", "fake.pdf", []byte("not a pdf")), 400)
	// Videos: refused unless the bytes are a video, played by byte range, downloaded whole, left out of backups.
	expectStatus(t, upload(first, "/api/files", "fake.mp4", []byte("this is not a video")), 400)
	movie := append([]byte("\x00\x00\x00\x18ftypisom"), make([]byte, 1<<20)...)
	up = upload(first, "/api/files", "Shop tour.mov", movie)
	expectStatus(t, up, 201)
	var video struct{ Data File }
	_ = json.Unmarshal(up.Body.Bytes(), &video)
	if video.Data.Type != "video/mp4" {
		t.Fatal("video type", video.Data)
	}
	play := func(query, byteRange string) *httptest.ResponseRecorder {
		req := httptest.NewRequest("GET", "/api/files/"+video.Data.ID+query, nil)
		req.Header.Set("Range", byteRange)
		req.RemoteAddr = first.ip + ":1234"
		req.AddCookie(first.cookie)
		w := httptest.NewRecorder()
		router.ServeHTTP(w, req)
		return w
	}
	if w := play("", "bytes=0-99"); w.Code != 206 || w.Body.Len() != 100 || w.Header().Get("Content-Range") != fmt.Sprintf("bytes 0-99/%d", len(movie)) {
		t.Fatal("first piece", w.Code, w.Body.Len(), w.Header())
	}
	if w := play("", fmt.Sprintf("bytes=%d-", len(movie)-100)); w.Code != 206 || !bytes.Equal(w.Body.Bytes(), movie[len(movie)-100:]) {
		t.Fatal("last piece", w.Code, w.Body.Len())
	}
	if w := play("", ""); w.Code != 200 || w.Body.Len() != len(movie) || !strings.Contains(w.Header().Get("Content-Security-Policy"), "media-src 'self'") || !strings.HasPrefix(w.Header().Get("Content-Disposition"), "inline") {
		t.Fatal("video without a range", w.Code, w.Body.Len(), w.Header())
	}
	if w := play("?download=1", ""); w.Body.Len() != len(movie) || !strings.HasPrefix(w.Header().Get("Content-Disposition"), "attachment") {
		t.Fatal("video download", w.Body.Len(), w.Header())
	}
	videoZip := filepath.Join(t.TempDir(), "backup.zip")
	if _, _, err := a.writeBackup(context.Background(), dbOwner.TenantID, videoZip); err != nil {
		t.Fatal(err)
	}
	zr, err := zip.OpenReader(videoZip)
	if err != nil {
		t.Fatal(err)
	}
	for _, entry := range zr.File {
		if strings.HasSuffix(entry.Name, ".mov") {
			t.Fatal("video copied into a backup", entry.Name)
		}
	}
	zr.Close()
	expectStatus(t, first.request("DELETE", "/api/files/"+video.Data.ID, nil), 200)
	got := first.request("GET", "/api/files/"+stored.Data.ID, nil)
	if got.Code != 200 || !bytes.Equal(got.Body.Bytes(), pdf) || !strings.HasPrefix(got.Header().Get("Content-Disposition"), "inline") {
		t.Fatal("file download", got.Code, got.Header())
	}
	expectStatus(t, second.request("GET", "/api/files/"+stored.Data.ID, nil), 404)
	// Backups: a backup holds data and files; restoring it brings back what was deleted after it.
	backup := first.request("POST", "/api/backups", nil)
	expectStatus(t, backup, 202)
	var started struct{ Data Backup }
	_ = json.Unmarshal(backup.Body.Bytes(), &started)
	deadline := time.Now().Add(30 * time.Second)
	for {
		var b Backup
		_ = a.db.Collection("backups").FindOne(context.Background(), bson.M{"_id": started.Data.ID}).Decode(&b)
		if b.Status == "ready" {
			break
		}
		if b.Status == "failed" || time.Now().After(deadline) {
			t.Fatal("backup did not finish", b)
		}
		time.Sleep(200 * time.Millisecond)
	}
	expectStatus(t, first.request("DELETE", "/api/files/"+stored.Data.ID, nil), 200)
	expectStatus(t, first.request("GET", "/api/files/"+stored.Data.ID, nil), 404)
	_ = os.Remove(a.uploadPath(storedImage.Path))
	expectStatus(t, first.request("GET", "/api/images/"+uploaded.Data.ID, nil), 404)
	expectStatus(t, first.request("DELETE", "/api/records/customers/"+unused.ID, nil), 404)
	expectStatus(t, second.request("POST", "/api/backups/"+started.Data.ID+"/restore", gin.H{"confirm": "RESTORE"}), 404)
	expectStatus(t, first.request("POST", "/api/backups/"+started.Data.ID+"/restore", gin.H{"confirm": "yes"}), 400)
	expectStatus(t, first.request("POST", "/api/backups/"+started.Data.ID+"/restore", gin.H{"confirm": "RESTORE"}), 200)
	got = first.request("GET", "/api/files/"+stored.Data.ID, nil)
	if got.Code != 200 || !bytes.Equal(got.Body.Bytes(), pdf) {
		t.Fatal("restored file", got.Code)
	}
	if got = first.request("GET", "/api/images/"+uploaded.Data.ID, nil); got.Code != 200 || !bytes.Equal(got.Body.Bytes(), png) {
		t.Fatal("restored image", got.Code)
	}
	// Uploads from before UPLOAD_DIR (image bytes in MongoDB, files as FILES_DIR/<company>/<id>) move into it.
	oldImage, oldFile := uuid.NewString(), uuid.NewString()
	_, _ = a.db.Collection("images").InsertOne(context.Background(), bson.M{"_id": oldImage, "tid": dbOwner.TenantID, "type": "image/png", "data": png, "c_at": time.Now()})
	_, _ = a.db.Collection("files").InsertOne(context.Background(), bson.M{"_id": oldFile, "tid": dbOwner.TenantID, "name": "Old.pdf", "type": "application/pdf", "size": len(pdf), "c_at": time.Now(), "is_delete": false})
	if err = writeFile(filepath.Join(a.cfg.FilesDir, dbOwner.TenantID, oldFile), bytes.NewReader(pdf)); err != nil {
		t.Fatal(err)
	}
	if err = a.migrateUploads(context.Background()); err != nil {
		t.Fatal(err)
	}
	if got = first.request("GET", "/api/images/"+oldImage, nil); got.Code != 200 || !bytes.Equal(got.Body.Bytes(), png) {
		t.Fatal("old image not moved", got.Code)
	}
	if got = first.request("GET", "/api/files/"+oldFile, nil); got.Code != 200 || !bytes.Equal(got.Body.Bytes(), pdf) {
		t.Fatal("old file not moved", got.Code)
	}
	if n, _ := a.db.Collection("images").CountDocuments(context.Background(), bson.M{"data": bson.M{"$exists": true}}); n != 0 {
		t.Fatal("image bytes left in MongoDB")
	}
	metalStock(926, 0)
	if r, _ := a.getRecord(context.Background(), dbOwner.TenantID, "orders", order.ID); r.Status != "completed" {
		t.Fatal("records not restored")
	}
	// An email, a GSTIN and a username belong to one account across all companies.
	expectStatus(t, second.request("POST", "/api/team", gin.H{"name": "Copy Cat", "email": "OWNER@example.test", "password": password, "role": "staff"}), 409)
	business := gin.H{"name": "Company A", "businessType": "Retailer", "email": "owner@example.test", "phone": "+91 98765 43210", "address": "12 Test Market", "city": "Ahmedabad", "state": "Gujarat", "pincode": "380001", "gstin": "24ABCDE1234F1Z5"}
	expectStatus(t, first.request("PATCH", "/api/company", business), 200)
	business["email"] = "second@example.test"
	if taken := second.request("PATCH", "/api/company", business); taken.Code != 409 || !strings.Contains(taken.Body.String(), "GSTIN") {
		t.Fatal("a second company took the GSTIN", taken.Code, taken.Body.String())
	}
	business["email"], business["gstin"] = "owner@example.test", ""
	expectStatus(t, second.request("PATCH", "/api/company", business), 409)
	expectStatus(t, first.request("PATCH", "/api/account", gin.H{"username": "not a name"}), 400)
	named := first.request("PATCH", "/api/account", gin.H{"username": " Ramesh.Patel "})
	expectStatus(t, named, 200)
	if taken := second.request("PATCH", "/api/account", gin.H{"username": "ramesh.PATEL"}); taken.Code != 409 || !strings.Contains(taken.Body.String(), "username") {
		t.Fatal("a second account took the username", taken.Code, taken.Body.String())
	}
	expectStatus(t, second.request("PATCH", "/api/account", gin.H{"username": ""}), 200) // blanks never collide
	expectStatus(t, noAuth.request("POST", "/api/auth/login", gin.H{"login": "RAMESH.patel", "password": "wrong password here"}), 401)
	(&testClient{router: router, ip: "192.0.2.44"}).authenticate(t, noAuth.request("POST", "/api/auth/login", gin.H{"login": "ramesh.patel", "password": password}))
	// Password reset by emailed code ends the old sessions.
	expectStatus(t, noAuth.request("POST", "/api/auth/otp", gin.H{"email": "viewer@example.test", "purpose": "reset"}), 200)
	if codes["viewer@example.test"] != "" {
		t.Fatal("reset code sent to an inactive account")
	}
	expectStatus(t, noAuth.request("POST", "/api/auth/otp", gin.H{"email": "owner@example.test", "purpose": "reset"}), 200)
	newPassword := "Another strong password!"
	expectStatus(t, noAuth.request("POST", "/api/auth/reset", gin.H{"email": "owner@example.test", "otp": codes["owner@example.test"], "password": newPassword}), 200)
	expectStatus(t, first.request("GET", "/api/records/customers", nil), 401)
	first.authenticate(t, first.request("POST", "/api/auth/login", gin.H{"login": "owner@example.test", "password": newPassword}))
	searched := first.request("GET", "/api/search?q=Original", nil)
	expectStatus(t, searched, 200)
	expectStatus(t, first.request("POST", "/api/auth/logout", nil), 200)
	expectStatus(t, first.request("GET", "/api/records/customers", nil), 401)
	// Documents written before schema 4 (as an old backup restores them) are upgraded in place.
	bg := context.Background()
	legacy := []any{
		bson.M{"_id": "old-product", "tid": testTenant, "kind": "products", "code": "OLD-1", "name": "old payal", "metal": "Silver", "is_delete": false},
		bson.M{"_id": "old-invoice", "tid": testTenant, "kind": "invoices", "code": "OLD-2", "metal": "Gold", "lines": bson.A{bson.M{"desc": "old payal", "metal": "Silver"}}, "is_delete": false},
		bson.M{"_id": "old-cut", "tid": testTenant, "kind": "payments", "code": "OLD-3", "mode": "rate_cut", "metal": "Silver", "fine": 1500, "amt": 15000, "rate": 10000, "is_delete": false},
		bson.M{"_id": "old-cash", "tid": testTenant, "kind": "payments", "code": "OLD-4", "mode": "amount", "metal": "", "inv_id": "old-invoice", "amt": 500, "is_delete": false},
		bson.M{"_id": "old-customer", "tid": testTenant, "kind": "customers", "code": "OLD-5", "name": "old customer", "metal": "Gold", "mode": "", "is_delete": false},
	}
	if _, err = a.db.Collection("records").InsertMany(bg, legacy); err != nil {
		t.Fatal(err)
	}
	if err = a.upgradeRecords(bg, testTenant); err != nil {
		t.Fatal(err)
	}
	op, _ := a.getRecord(bg, testTenant, "products", "old-product")
	oi, _ := a.getRecord(bg, testTenant, "invoices", "old-invoice")
	ocut, _ := a.getRecord(bg, testTenant, "payments", "old-cut")
	ocash, _ := a.getRecord(bg, testTenant, "payments", "old-cash")
	oc, _ := a.getRecord(bg, testTenant, "customers", "old-customer")
	if op.Metal != "Silver" || op.Name != "Old Payal" || oi.Metal != "Silver" || oi.Lines[0].Metal != "Silver" || oi.Lines[0].Description != "Old Payal" || oc.Metal != "" || oc.Name != "Old Customer" {
		t.Fatalf("names or metals not upgraded: %+v / %+v / %q", op, oi.Lines, oc.Metal)
	}
	if ocut.CutFineMg != 1500 || ocut.CutPaise != 15000 || ocut.FineMg != 0 || ocut.AmountPaise != 0 || ocash.Metal != "Silver" || ocash.AmountPaise != 500 {
		t.Fatalf("payments not upgraded: %+v / %+v", ocut, ocash)
	}
	if n, _ := a.db.Collection("records").CountDocuments(bg, bson.M{"tid": testTenant, "$or": bson.A{bson.M{"metal": bson.M{"$exists": true}}, bson.M{"lines.metal": bson.M{"$exists": true}}, bson.M{"mode": bson.M{"$exists": true}}}}); n != 0 {
		t.Fatalf("%d documents still hold metal or mode", n)
	}
}
