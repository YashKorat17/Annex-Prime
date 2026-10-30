package app

import (
	"compress/gzip"
	"io"
	"net/http/httptest"
	"testing"
	"time"

	"github.com/gin-gonic/gin"
	"go.mongodb.org/mongo-driver/v2/bson"
)

func TestTitleWords(t *testing.T) {
	for in, want := range map[string]string{"silver payal chain": "Silver Payal Chain", "  YASH   patel ": "Yash Patel", "GSTIN traders": "Gstin Traders", "": "", "ā gold": "Ā Gold", "a-01": "A-01"} {
		if got := titleWords(in); got != want {
			t.Errorf("titleWords(%q) = %q, want %q", in, got, want)
		}
	}
}

// Upload paths (stored, or read from an uploaded backup) must stay inside their company's folder.
func TestInterState(t *testing.T) {
	home := Company{State: "Gujarat", GSTIN: "24ABCDE1234F1Z5"}
	for _, c := range []struct {
		party Record
		want  bool
	}{
		{Record{}, false},
		{Record{State: "GUJARAT"}, false},
		{Record{State: "Maharashtra"}, true},
		{Record{GSTIN: "24AAAAA1234F1Z5"}, false},
		{Record{GSTIN: "27AAAAA1234F1Z5"}, true},
		{Record{State: "Gujarat", GSTIN: "27AAAAA1234F1Z5"}, true}, // the GSTIN's state code wins
	} {
		if got := interState(home, c.party); got != c.want {
			t.Errorf("%+v: %v", c.party, got)
		}
	}
	if !interState(Company{State: "Gujarat"}, Record{State: "Goa", GSTIN: "24AAAAA1234F1Z5"}) {
		t.Error("a company without a GSTIN compares states")
	}
}
func TestValidUpload(t *testing.T) {
	at := time.Date(2026, 10, 30, 0, 0, 0, 0, time.UTC)
	if got := uploadRel("co1", "products", "img1", ".jpg", at); got != "co1/products/2026/10/img1.jpg" || !validUpload("co1", got) {
		t.Fatalf("uploadRel = %q", got)
	}
	for _, bad := range []string{"", "co2/files/2026/10/x.pdf", "co1/../co2/x.pdf", "co1/files/../../x", "/co1/x", "co1//x", "co1/./x", "co1"} {
		if validUpload("co1", bad) {
			t.Errorf("validUpload accepted %q", bad)
		}
	}
	if validUpload("", "/x") {
		t.Error("validUpload accepted an empty company")
	}
}

// Metal is Gold or Silver in the API and c: "G" or "S" in MongoDB.
func TestMetalBSON(t *testing.T) {
	raw, err := bson.Marshal(Record{Kind: "products", Metal: "Silver", Lines: []Line{{Metal: "Gold"}}})
	if err != nil {
		t.Fatal(err)
	}
	doc := bson.Raw(raw)
	if c, _ := doc.Lookup("c").StringValueOK(); c != "S" || doc.Lookup("metal").Type != 0 {
		t.Fatalf("stored metal %q, want c: \"S\" and no metal field", c)
	}
	if c, _ := doc.Lookup("lines", "0", "c").StringValueOK(); c != "G" {
		t.Fatalf("stored line metal %q, want G", c)
	}
	var back Record
	if err = bson.Unmarshal(raw, &back); err != nil || back.Metal != "Silver" || back.Lines[0].Metal != "Gold" {
		t.Fatalf("read back %q / %+v (%v)", back.Metal, back.Lines, err)
	}
	none, _ := bson.Marshal(Record{Kind: "customers"})
	if c, _ := bson.Raw(none).Lookup("c").StringValueOK(); c != "" {
		t.Fatalf("customer stored a metal %q", c)
	}
}

func TestBusinessFieldValidation(t *testing.T) {
	for phone, want := range map[string]bool{"+91 98765 43210": true, "079-2345678": true, "(022) 2345 6789": true, "12345": false, "98765abc10": false, "+91 98765 43210 99999": false} {
		if validPhone(phone) != want {
			t.Errorf("validPhone(%q) != %v", phone, want)
		}
	}
	if !validGSTIN("24ABCDE1234F1Z5") || validGSTIN("24ABCDE1234F1X5") || !validGSTIN("") {
		t.Error("GSTIN pattern")
	}
	if !validPAN("ABCDE1234F") || validPAN("ABCD1234F") || !validPincode("380001") || validPincode("080001") || !validHSN("7113") || validHSN("71a3") {
		t.Error("PAN, PIN code or HSN pattern")
	}
	if signedMetal(Record{Direction: "out", WeightMg: 5}) != -5 || signedMetal(Record{Direction: "in", WeightMg: 5}) != 5 {
		t.Error("metal stock entry sign")
	}
}

func TestGzipJSON(t *testing.T) {
	gin.SetMode(gin.ReleaseMode)
	r := gin.New()
	r.Use(gzipJSON)
	r.GET("/api/x", func(c *gin.Context) { ok(c, 200, "Hello", gin.H{"n": 1}) })
	r.GET("/api/empty", func(c *gin.Context) { c.Status(204) })
	req := httptest.NewRequest("GET", "/api/x", nil)
	req.Header.Set("Accept-Encoding", "gzip, deflate")
	w := httptest.NewRecorder()
	r.ServeHTTP(w, req)
	if w.Header().Get("Content-Encoding") != "gzip" {
		t.Fatal("JSON was not compressed")
	}
	zr, err := gzip.NewReader(w.Body)
	if err != nil {
		t.Fatal(err)
	}
	body, _ := io.ReadAll(zr)
	if string(body) != `{"data":{"n":1},"message":"Hello"}` {
		t.Fatalf("body %s", body)
	}
	req = httptest.NewRequest("GET", "/api/empty", nil)
	req.Header.Set("Accept-Encoding", "gzip")
	w = httptest.NewRecorder()
	r.ServeHTTP(w, req)
	if w.Code != 204 || w.Header().Get("Content-Encoding") != "" || w.Body.Len() != 0 {
		t.Fatalf("empty response changed: %d %q %d", w.Code, w.Header().Get("Content-Encoding"), w.Body.Len())
	}
}

// Production lets MongoDB run without a password only when every host is this machine.
func TestLoopbackURI(t *testing.T) {
	for uri, want := range map[string]bool{"mongodb://127.0.0.1:27017/?replicaSet=rs0&directConnection=true": true, "mongodb://localhost/annexprime": true, "mongodb://[::1]:27017": true,
		"mongodb://10.0.0.5:27017": false, "mongodb://127.0.0.1:27017,10.0.0.5:27017/?replicaSet=rs0": false, "mongodb+srv://cluster.example.net": false, "not a uri": false} {
		if loopbackURI(uri) != want {
			t.Errorf("loopbackURI(%q) = %v, want %v", uri, !want, want)
		}
	}
}
