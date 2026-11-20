package app

import (
	"testing"
	"time"

	"go.mongodb.org/mongo-driver/v2/bson"
)

// A business that began keeping its books here 13 days ago, selling one product most days: the forecast shows an
// early estimate, and the product's demand is about what it sells a day, not the near nothing a year of empty days
// before the books began would make of it.
func TestNewBusinessDemandAndForecast(t *testing.T) {
	today := todayNumber()
	b := &aiBook{today: today, byProduct: map[string]Record{}, customers: map[string]Record{}, invoiceOn: map[string]int{}}
	p := Record{ID: "p1", Kind: "products", Name: "Payal", CreatedAt: dayTime(today - 13)}
	b.products = []Record{p}
	for i := 13; i >= 1; i-- {
		if i%4 == 0 {
			continue // a day without a sale now and then
		}
		b.bills = append(b.bills, Record{Kind: "invoices", Type: "sales", Status: "issued", Date: dayString(today - i), AmountPaise: 500000,
			Lines: []Line{{ProductID: "p1", WeightMg: 20000, NetWeightMg: 20000}}})
	}
	f := b.forecast("amount")
	if !f.Ready || !f.Early {
		t.Fatalf("forecast: ready %v early %v, want an early estimate", f.Ready, f.Early)
	}
	if f.Next30.Value <= 0 || f.Next30.Low > f.Next30.Value || f.Next30.High < f.Next30.Value {
		t.Fatalf("next 30 days %+v", f.Next30)
	}
	if f.Change == nil || *f.Change < -0.5 || *f.Change > 0.5 {
		t.Fatalf("change %v: the next 30 days should go at the same pace as the days so far", f.Change)
	}
	d := b.demand(1)
	if len(d) != 1 {
		t.Fatalf("demand rows %d", len(d))
	}
	// 10 sale days of 20 g in 13 days: about 15 g a day.
	if d[0].PerDay < 8000 || d[0].PerDay > 25000 {
		t.Fatalf("per day %.0f mg (%s, %s), want about 15000", d[0].PerDay, d[0].Class, d[0].Method)
	}
	if d[0].Prob7 < 0.9 {
		t.Fatalf("chance of a sale in 7 days %.2f, want near 1", d[0].Prob7)
	}
}

// A product that sells every few days through a year keeps a demand near its real rate.
func TestYearOfIntermittentDemand(t *testing.T) {
	today := todayNumber()
	b := &aiBook{today: today, byProduct: map[string]Record{}, customers: map[string]Record{}, invoiceOn: map[string]int{}}
	b.products = []Record{{ID: "p1", Kind: "products", Name: "Ring", CreatedAt: time.Now().AddDate(-2, 0, 0)}}
	for i := 364; i >= 1; i -= 5 {
		b.bills = append(b.bills, Record{Kind: "invoices", Type: "sales", Status: "issued", Date: dayString(today - i), AmountPaise: 100000,
			Lines: []Line{{ProductID: "p1", NetWeightMg: 10000}}})
	}
	d := b.demand(1)
	// 10 g every 5 days: 2 g a day.
	if d[0].PerDay < 1500 || d[0].PerDay > 2500 {
		t.Fatalf("per day %.0f mg (%s), want about 2000", d[0].PerDay, d[0].Class)
	}
	if f := b.forecast("amount"); !f.Ready || f.Early {
		t.Fatalf("a year of sales: ready %v early %v, want the full models", f.Ready, f.Early)
	}
}

// An invoice converted from one received on AES is the seller's own bill in the buyer's books: saving it clears any
// AES stamp instead of sending it back, and the bulk delivery to a customer leaves it out.
func TestConvertedInvoiceStaysOffAES(t *testing.T) {
	r := Record{Kind: "invoices", Status: "issued", AESFrom: "seller-bill", AESTo: "seller", AESAt: time.Now()}
	if err := (&App{}).shareInvoice(t.Context(), "buyer", &r); err != nil {
		t.Fatal(err)
	}
	if r.AESTo != "" || !r.AESAt.IsZero() {
		t.Fatalf("converted invoice still goes to %q", r.AESTo)
	}
	if f := aesOnly("invoices", bson.M{}); f["aes_from"] == nil {
		t.Fatalf("delivery filter %v takes converted invoices too", f)
	}
	// A sent invoice the buyer converted keeps the mark through the seller's edits, and loses it on leaving the buyer.
	sent := Record{Kind: "invoices", Status: "draft", AESTo: "buyer", AESConv: "INV-1"}
	if err := (&App{}).shareInvoice(t.Context(), "seller", &sent); err != nil {
		t.Fatal(err)
	}
	if sent.AESTo != "" || sent.AESConv != "" {
		t.Fatalf("invoice taken back from the buyer still says converted to %q", sent.AESConv)
	}
	if tid, err := (&App{}).aesConverted(t.Context(), "buyer", Record{Kind: "invoices", Code: "INV-2"}, true); tid != "" || err != nil {
		t.Fatalf("a bill not converted from AES marked %q (%v)", tid, err)
	}
}
