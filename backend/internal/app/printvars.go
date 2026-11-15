package app

import (
	"context"
	"net/url"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"go.mongodb.org/mongo-driver/v2/bson"
)

// Layout types (GET /api/printer/layout-types, and /api/printing/layout-types for the web app) are the kinds of
// printout a printing layout is made for. Each names its variables: the values a print job of that type carries in
// its data. AnnexPrime Printing's layout designer offers a type's variables as fields, QR codes, barcodes and tables,
// so a layout only ever asks for what the API sends. A job sent with a record (POST /api/printing/jobs {layoutId,
// record: {kind, id}}) gets its variables filled from that record here (layoutData); values in the job's own data
// (a tag's weights typed when printing it) go over them.

// LayoutVar is one value a layout type prints. Kind says what it holds: text, number, weight (grams, 3 decimals),
// money (₹), percent, date, qr (text meant for a QR code or barcode) or list (rows of Items, printed as a table).
type LayoutVar struct {
	Key    string      `json:"key"`
	Label  string      `json:"label"`
	Kind   string      `json:"kind"`
	Sample string      `json:"sample,omitempty"`
	Items  []LayoutVar `json:"items,omitempty"`
}

// LayoutType is a kind of printout: what it usually prints on (label, roll or sheet), the record kinds that fill it,
// and its variables (the business's own come with every type).
type LayoutType struct {
	Key         string      `json:"key"`
	Name        string      `json:"name"`
	Description string      `json:"description"`
	Paper       string      `json:"paper"`
	Records     []string    `json:"records"`
	Variables   []LayoutVar `json:"variables"`
}

func lv(key, label, kind, sample string) LayoutVar {
	return LayoutVar{Key: key, Label: label, Kind: kind, Sample: sample}
}

func listVar(key, label string, items ...LayoutVar) LayoutVar {
	return LayoutVar{Key: key, Label: label, Kind: "list", Items: items}
}

// businessVars print the company itself; every layout type has them.
var businessVars = []LayoutVar{
	lv("companyName", "Business name", "text", "Annex Jewellers"),
	lv("companyPhone", "Business phone", "text", "98250 00000"),
	lv("companyEmail", "Business email", "text", "shop@example.com"),
	lv("companyAddress", "Business address", "text", "12 MG Road"),
	lv("companyCity", "Business city", "text", "Surat"),
	lv("companyState", "Business state", "text", "Gujarat"),
	lv("companyGstin", "Business GSTIN", "text", "24AAAAA0000A1Z5"),
	lv("printedAt", "Printed on", "date", "15 Nov 2026, 10:30 am"),
	lv("printedBy", "Printed by", "text", "Owner"),
}

// partyVars name the customer a document is for.
var partyVars = []LayoutVar{
	lv("partyName", "Customer name", "text", "Shah Jewellers"),
	lv("partyBusiness", "Customer business", "text", "Shah Gold House"),
	lv("partyPhone", "Customer phone", "text", "98000 00000"),
	lv("partyAddress", "Customer address", "text", "44 Station Road"),
	lv("partyCity", "Customer city", "text", "Mumbai"),
	lv("partyState", "Customer state", "text", "Maharashtra"),
	lv("partyGstin", "Customer GSTIN", "text", "27BBBBB0000B1Z5"),
}

// taxVars are a bill's tax and totals.
var taxVars = []LayoutVar{
	lv("subtotal", "Amount before tax", "money", "₹47,087.38"),
	lv("discount", "Discount", "money", "₹0.00"),
	lv("tax", "Tax", "money", "₹1,412.62"),
	lv("cgst", "CGST", "money", "₹706.31"),
	lv("sgst", "SGST", "money", "₹706.31"),
	lv("igst", "IGST", "money", ""),
	lv("total", "Total", "money", "₹48,500.00"),
}

// layoutTypes are every layout type, in the order the designer offers them.
var layoutTypes = []LayoutType{
	{
		Key: "product", Name: "Product tag", Paper: "label", Records: []string{"products"},
		Description: "A tag or label on a product: its name, code, QR code, weights and touch. Weights typed when printing a tag go over the product's own.",
		Variables: []LayoutVar{
			lv("name", "Product name", "text", "Gold Ring 22K"),
			lv("code", "Product code", "text", "PRD-0012"),
			lv("qrCode", "QR code", "qr", "PRD-0012"),
			lv("group", "Product group", "text", "Rings"),
			lv("category", "Category", "text", "Ladies"),
			lv("metal", "Metal", "text", "Gold"),
			lv("purity", "Purity", "text", "22K"),
			lv("hsn", "HSN", "text", "7113"),
			lv("touch", "Touch %", "percent", "91.60"),
			lv("grossWeight", "Gross weight", "weight", "4.630"),
			lv("lessWeight", "Less weight", "weight", "0.120"),
			lv("netWeight", "Net weight", "weight", "4.510"),
			lv("pieces", "Pieces", "number", "1"),
			lv("size", "Size", "text", "7"),
			lv("mark", "Mark", "text", "AP-916"),
			lv("wastage", "Wastage %", "percent", "8.00"),
			lv("saleRate", "Sale rate", "money", "₹650.00"),
			lv("price", "Price", "money", "₹42,500.00"),
			lv("stockWeight", "Weight in stock", "weight", "25.300"),
		},
	},
	{
		Key: "rack", Name: "Rack label", Paper: "label", Records: []string{"racks"},
		Description: "A label on a rack, tray or box: its name, code, QR code and what it holds.",
		Variables: []LayoutVar{
			lv("name", "Rack name", "text", "Front Counter 1"),
			lv("code", "Rack code", "text", "RAC-0004"),
			lv("qrCode", "QR code", "qr", "RAC-0004"),
			lv("group", "Rack group", "text", "Shop"),
			lv("metal", "Metal", "text", "Gold"),
			lv("touchRange", "Touch range", "text", "91.00–92.00"),
			lv("weight", "Weight held", "weight", "125.400"),
			lv("pieces", "Pieces held", "number", "12"),
			lv("count", "Products on it", "number", "3"),
			listVar("products", "Products",
				lv("name", "Product", "text", "Gold Chain"),
				lv("touch", "Touch %", "percent", "91.60"),
				lv("weight", "Weight", "weight", "45.200"),
				lv("pieces", "Pieces", "number", "4"),
			),
		},
	},
	{
		Key: "customer", Name: "Customer card", Paper: "label", Records: []string{"customers"},
		Description: "An address label, envelope or card for a customer.",
		Variables: []LayoutVar{
			lv("name", "Customer name", "text", "Shah Jewellers"),
			lv("businessName", "Business name", "text", "Shah Gold House"),
			lv("code", "Customer code", "text", "CUS-0021"),
			lv("qrCode", "QR code", "qr", "CUS-0021"),
			lv("phone", "Phone", "text", "98000 00000"),
			lv("phones", "All phones", "text", "98000 00000, 98000 11111"),
			lv("email", "Email", "text", "shah@example.com"),
			lv("address", "Address", "text", "44 Station Road"),
			lv("city", "City", "text", "Mumbai"),
			lv("state", "State", "text", "Maharashtra"),
			lv("gstin", "GSTIN", "text", "27BBBBB0000B1Z5"),
			lv("username", "AnnexPrime username", "text", "shahgold"),
			lv("balance", "Amount due", "money", "₹12,500.00"),
		},
	},
	{
		Key: "invoice", Name: "Invoice", Paper: "sheet", Records: []string{"invoices", "estimates", "orders"},
		Description: "A sales or purchase invoice, an estimate or an order, with its lines, tax and totals.",
		Variables: slices.Concat([]LayoutVar{
			lv("title", "Title", "text", "Tax Invoice"),
			lv("number", "Number", "text", "INV-0042"),
			lv("qrCode", "Number as QR", "qr", "INV-0042"),
			lv("date", "Date", "date", "15 Nov 2026"),
			lv("dueDate", "Due date", "date", "30 Nov 2026"),
			lv("metal", "Metal", "text", "Gold"),
		}, partyVars, []LayoutVar{
			listVar("lines", "Lines",
				lv("no", "No.", "number", "1"),
				lv("description", "Product", "text", "Gold Chain 22K"),
				lv("hsn", "HSN", "text", "7113"),
				lv("touch", "Touch %", "percent", "91.60"),
				lv("weight", "Weight", "weight", "10.250"),
				lv("less", "Less", "weight", "0.250"),
				lv("net", "Net", "weight", "10.000"),
				lv("wastage", "Wastage %", "percent", "2.00"),
				lv("fine", "Fine", "weight", "9.360"),
				lv("pieces", "Pieces", "number", "1"),
				lv("rate", "Rate", "money", "₹4,700.00"),
				lv("amount", "Amount", "money", "₹47,087.38"),
				lv("tax", "Tax", "money", "₹1,412.62"),
			),
			lv("totalWeight", "Total weight", "weight", "10.250"),
			lv("totalNet", "Total net", "weight", "10.000"),
			lv("totalFine", "Total fine", "weight", "9.360"),
			lv("totalPieces", "Total pieces", "number", "1"),
		}, taxVars, []LayoutVar{
			lv("notes", "Notes", "text", "Thank you"),
			lv("terms", "Terms", "text", "Goods once sold are not taken back."),
			lv("upiQr", "UPI payment QR", "qr", "upi://pay?pa=shop@bank&pn=Annex%20Jewellers&am=48500.00&cu=INR"),
			lv("bankName", "Bank", "text", "State Bank of India"),
			lv("bankAccount", "Account number", "text", "00000000000"),
			lv("bankIfsc", "IFSC", "text", "SBIN0000000"),
			lv("balanceBefore", "Balance before", "money", "₹0.00"),
			lv("balanceAfter", "Balance after", "money", "₹48,500.00"),
		}),
	},
	{
		Key: "retail", Name: "Retail bill", Paper: "roll", Records: []string{"retail"},
		Description: "A counter bill for a walk-in buyer, with its lines, tax, payments and what is still due.",
		Variables: slices.Concat([]LayoutVar{
			lv("number", "Bill number", "text", "RTL-0105"),
			lv("qrCode", "Number as QR", "qr", "RTL-0105"),
			lv("date", "Date", "date", "15 Nov 2026"),
			lv("buyerName", "Buyer name", "text", "Walk-in Buyer"),
			lv("buyerBusiness", "Buyer business", "text", ""),
			lv("buyerPhone", "Buyer phone", "text", "98000 00000"),
			lv("buyerCity", "Buyer city", "text", "Surat"),
			listVar("lines", "Lines",
				lv("no", "No.", "number", "1"),
				lv("description", "Product", "text", "Gold Ring 22K"),
				lv("hsn", "HSN", "text", "7113"),
				lv("touch", "Touch %", "percent", "91.60"),
				lv("weight", "Weight", "weight", "4.630"),
				lv("net", "Net", "weight", "4.510"),
				lv("rate", "Rate a gram", "money", "₹6,850.00"),
				lv("making", "Making a gram", "money", "₹450.00"),
				lv("amount", "Amount", "money", "₹32,923.00"),
				lv("tax", "Tax", "money", "₹987.69"),
			),
			lv("totalWeight", "Total weight", "weight", "4.630"),
			lv("totalNet", "Total net", "weight", "4.510"),
		}, taxVars, []LayoutVar{
			lv("paid", "Paid", "money", "₹30,000.00"),
			lv("due", "Still due", "money", "₹3,910.69"),
			lv("status", "Paid status", "text", "Part paid"),
			listVar("payments", "Payments",
				lv("date", "Date", "date", "15 Nov 2026"),
				lv("method", "Paid by", "text", "Cash"),
				lv("amount", "Amount", "money", "₹30,000.00"),
			),
			lv("notes", "Notes", "text", ""),
			lv("terms", "Terms", "text", "Goods once sold are not taken back."),
			lv("upiQr", "UPI payment QR", "qr", "upi://pay?pa=shop@bank&pn=Annex%20Jewellers&am=3910.69&cu=INR"),
		}),
	},
	{
		Key: "payment", Name: "Payment receipt", Paper: "roll", Records: []string{"payments"},
		Description: "A receipt for money or fine metal received from, or paid to, a customer.",
		Variables: slices.Concat([]LayoutVar{
			lv("number", "Receipt number", "text", "PAY-0077"),
			lv("qrCode", "Number as QR", "qr", "PAY-0077"),
			lv("date", "Date", "date", "15 Nov 2026"),
			lv("direction", "Received or paid", "text", "Received"),
		}, partyVars, []LayoutVar{
			lv("amount", "Cash amount", "money", "₹25,000.00"),
			lv("methods", "Paid by", "text", "Cash, UPI"),
			lv("fine", "Fine metal", "weight", "2.500"),
			lv("cutFine", "Fine cut", "weight", ""),
			lv("cutAmount", "Fine cut amount", "money", ""),
			lv("notes", "Notes", "text", ""),
			lv("balanceBefore", "Balance before", "money", "₹48,500.00"),
			lv("balanceAfter", "Balance after", "money", "₹23,500.00"),
			lv("fineBefore", "Fine before", "weight", "5.000"),
			lv("fineAfter", "Fine after", "weight", "2.500"),
		}),
	},
	{
		Key: "statement", Name: "Statement", Paper: "sheet", Records: []string{"customers", "employees"},
		Description: "A customer's or employee's statement for a period: the balances, then each invoice, payment, work and work payment with the balance after it. The web app sends the period's figures and lines with the job.",
		Variables: slices.Concat([]LayoutVar{
			lv("title", "Title", "text", "Customer Statement"),
			lv("number", "Party code", "text", "CUS-0021"),
			lv("qrCode", "Code as QR", "qr", "CUS-0021"),
			lv("period", "Period", "text", "1 Apr 2026 to 15 Nov 2026"),
			lv("metal", "Metal", "text", "Gold"),
		}, partyVars, []LayoutVar{
			lv("opening", "Opening balance", "money", "₹12,500.00 Dr"),
			lv("debits", "Debits", "money", "₹48,500.00"),
			lv("credits", "Credits", "money", "₹25,000.00"),
			lv("closing", "Closing balance", "money", "₹36,000.00 Dr"),
			lv("openingFine", "Opening fine", "weight", "5.000 Dr"),
			lv("closingFine", "Closing fine", "weight", "2.500 Dr"),
			listVar("entries", "Entries",
				lv("date", "Date", "date", "15 Nov 2026"),
				lv("reference", "Reference", "text", "INV-0042"),
				lv("description", "Particulars", "text", "Sales invoice"),
				lv("fine", "Fine", "weight", "9.360"),
				lv("debit", "Debit", "money", "₹48,500.00"),
				lv("credit", "Credit", "money", ""),
				lv("balance", "Balance", "money", "₹61,000.00 Dr"),
			),
			lv("notes", "Note", "text", "Dr: payable by the customer; Cr: owed to the customer."),
		}),
	},
	{
		Key: "work", Name: "Work slip", Paper: "roll", Records: []string{"works"},
		Description: "A slip for work given to an employee or a karigar: the work type, weights and products.",
		Variables: []LayoutVar{
			lv("number", "Work number", "text", "WRK-0310"),
			lv("qrCode", "Number as QR", "qr", "WRK-0310"),
			lv("date", "Date", "date", "15 Nov 2026"),
			lv("returnDate", "Return date", "date", "18 Nov 2026"),
			lv("employeeName", "Employee", "text", "Ramesh Karigar"),
			lv("employeePhone", "Employee phone", "text", "98000 22222"),
			lv("workType", "Work type", "text", "Polish"),
			lv("weight", "Weight given", "weight", "120.500"),
			lv("returnWeight", "Weight back", "weight", "119.900"),
			lv("netWeight", "Net weight", "weight", "119.800"),
			lv("fine", "Fine", "weight", "0.600"),
			lv("pieces", "Pieces", "number", "24"),
			lv("rate", "Rate", "money", "₹15.00"),
			lv("amount", "Amount", "money", "₹1,797.00"),
			lv("notes", "Notes", "text", ""),
			listVar("products", "Products",
				lv("name", "Product", "text", "Gold Chain"),
				lv("weight", "Weight", "weight", "60.250"),
				lv("touch", "Touch %", "percent", "91.60"),
			),
		},
	},
	{
		Key: "custom", Name: "Custom", Paper: "label", Records: []string{},
		Description: "Anything else: name your own variables in the designer and send them in a job's data.",
		Variables:   []LayoutVar{},
	},
}

// allLayoutTypes are the layout types with the business's variables added to each.
func allLayoutTypes() []LayoutType {
	out := make([]LayoutType, len(layoutTypes))
	for i, t := range layoutTypes {
		t.Variables = slices.Concat(t.Variables, businessVars)
		out[i] = t
	}
	return out
}

func layoutTypeOf(key string) (LayoutType, bool) {
	for _, t := range allLayoutTypes() {
		if t.Key == key {
			return t, true
		}
	}
	return LayoutType{}, false
}

// listLayoutTypes: GET /printer/layout-types and /printing/layout-types.
func (a *App) listLayoutTypes(c *gin.Context) {
	types := allLayoutTypes()
	ok(c, 200, strconv.Itoa(len(types))+" layout types", types)
}

// gramsText writes milligrams as grams with 3 decimals; optional values are blank at zero.
func gramsText(mg int64) string { return strconv.FormatFloat(float64(mg)/1000, 'f', 3, 64) }
func gramsOpt(mg int64) string {
	if mg == 0 {
		return ""
	}
	return gramsText(mg)
}

// touchText writes hundredths of a percent as a percent with 2 decimals, blank at zero.
func touchText(bps int64) string {
	if bps == 0 {
		return ""
	}
	return strconv.FormatFloat(float64(bps)/100, 'f', 2, 64)
}

func moneyOpt(paise int64) string {
	if paise == 0 {
		return ""
	}
	return rupees(paise)
}

// owedRupees writes a balance as rupees with Dr (owed to the business) or Cr (owed by it), blank at zero.
func owedRupees(paise int64) string {
	switch {
	case paise > 0:
		return rupees(paise) + " Dr"
	case paise < 0:
		return rupees(-paise) + " Cr"
	}
	return ""
}

func countOpt(n int64) string {
	if n == 0 {
		return ""
	}
	return strconv.FormatInt(n, 10)
}

// dateText writes a stored day (2006-01-02) as 15 Nov 2026.
func dateText(day string) string {
	if t, err := time.Parse("2006-01-02", day); err == nil {
		return t.Format("2 Jan 2006")
	}
	return day
}

// upiLink is a UPI payment link for amount (blank when the business has no UPI ID or nothing is due); a QR code of it
// opens any UPI app at the amount.
func upiLink(company Company, paise int64, note string) string {
	if company.Print == nil || company.Print.UPI == "" || paise <= 0 {
		return ""
	}
	q := "pa=" + url.QueryEscape(company.Print.UPI) + "&pn=" + url.PathEscape(company.Name) + "&am=" + strconv.FormatFloat(float64(paise)/100, 'f', 2, 64) + "&cu=INR"
	if note != "" {
		q += "&tn=" + url.PathEscape(note)
	}
	return "upi://pay?" + q
}

// businessData fills businessVars.
func businessData(company Company, by string) map[string]any {
	ist := time.FixedZone("IST", 19800)
	return map[string]any{
		"companyName": company.Name, "companyPhone": company.Phone, "companyEmail": company.Email, "companyAddress": company.Address,
		"companyCity": company.City, "companyState": company.State, "companyGstin": company.GSTIN,
		"printedAt": time.Now().In(ist).Format("2 Jan 2006, 3:04 pm"), "printedBy": by,
	}
}

func firstPhone(r Record) string {
	if len(r.Phones) > 0 {
		return r.Phones[0]
	}
	return ""
}

// partyData fills partyVars from the document's customer (or, on a work, its employee).
func (a *App) partyData(ctx context.Context, tid, kind, id string, out map[string]any) Record {
	if id == "" {
		return Record{}
	}
	p, err := a.findRecord(ctx, kind, bson.M{"_id": id, "tid": tid})
	if err != nil {
		return Record{}
	}
	out["partyName"], out["partyBusiness"], out["partyPhone"] = p.Name, p.BusinessName, firstPhone(p)
	out["partyAddress"], out["partyCity"], out["partyState"], out["partyGstin"] = p.Address, p.City, p.State, p.GSTIN
	return p
}

// billTotals fills a bill's lines totals and tax: CGST and SGST halves, or IGST to another state.
func billTotals(r Record, out map[string]any) int64 {
	var weight, net, fine, pieces, amount, tax, discount int64
	for _, l := range r.Lines {
		weight, net, fine, pieces = weight+l.WeightMg, net+l.NetWeightMg, fine+l.FineMg, pieces+l.Pieces
		amount, tax, discount = amount+l.AmountPaise, tax+l.TaxPaise, discount+l.DiscountPaise
	}
	if r.DiscountPaise > 0 {
		discount = r.DiscountPaise
	}
	total := r.AmountPaise
	if total == 0 {
		total = amount + tax
	}
	out["totalWeight"], out["totalNet"], out["totalFine"], out["totalPieces"] = gramsText(weight), gramsText(net), gramsOpt(fine), countOpt(pieces)
	out["subtotal"], out["discount"], out["tax"], out["total"] = rupees(amount), moneyOpt(discount), moneyOpt(tax), rupees(total)
	out["cgst"], out["sgst"], out["igst"] = "", "", ""
	if tax > 0 {
		if r.IGST {
			out["igst"] = rupees(tax)
		} else {
			out["cgst"], out["sgst"] = rupees(tax/2), rupees(tax-tax/2)
		}
	}
	return total
}

func printTerms(company Company, out map[string]any) {
	out["terms"], out["bankName"], out["bankAccount"], out["bankIfsc"] = "", "", "", ""
	if company.Print == nil {
		return
	}
	out["terms"] = company.Print.Terms
	if b := company.Print.Bank; b != nil {
		out["bankName"], out["bankAccount"], out["bankIfsc"] = b.Name, b.Account, b.IFSC
	}
}

var invoiceTitles = map[string]string{"sales": "Tax Invoice", "retail": "Tax Invoice", "purchase": "Purchase Invoice", "sales_return": "Sales Return", "purchase_return": "Purchase Return"}

// layoutData fills a layout type's variables from one record of the company: the data of a print job sent with
// {record}. The record's kind must be one the type prints.
func (a *App) layoutData(ctx context.Context, c *gin.Context, typeKey, kind, id string) (map[string]any, error) {
	t, found := layoutTypeOf(typeKey)
	if !found {
		return nil, businessError("Unknown layout type " + typeKey)
	}
	if !slices.Contains(t.Records, kind) {
		return nil, businessError("A " + strings.ToLower(t.Name) + " layout cannot print " + kind)
	}
	tid := tenant(c)
	var company Company
	if err := a.readCompany(ctx, tid, &company); err != nil {
		return nil, err
	}
	r, err := a.findRecord(ctx, kind, bson.M{"_id": id, "tid": tid, "is_delete": bson.M{"$ne": true}})
	if err != nil {
		return nil, err
	}
	r = a.named(ctx, r)
	out := businessData(company, actor(c).Name)
	qr := r.QRCode
	if qr == "" {
		qr = r.Code
	}
	out["qrCode"] = qr
	switch typeKey {
	case "product":
		var weight, pieces int64
		var latest Stock
		for _, s := range r.Stocks {
			weight, pieces = weight+s.WeightMg, pieces+s.Pieces
			if s.AddedAt.After(latest.AddedAt) || latest.TouchBps == 0 {
				latest = s
			}
		}
		out["name"], out["code"], out["group"], out["category"], out["metal"], out["purity"], out["hsn"] = r.Name, r.Code, r.Group, r.Category, string(r.Metal), r.Purity, r.HSN
		out["touch"], out["wastage"], out["saleRate"], out["stockWeight"], out["pieces"] = touchText(latest.TouchBps), touchText(r.SaleWastageBps), moneyOpt(r.SaleRatePaise), gramsText(weight), countOpt(pieces)
		out["grossWeight"], out["lessWeight"], out["netWeight"], out["size"], out["mark"], out["price"] = "", "", "", "", "", ""
	case "rack":
		var weight, pieces int64
		rows := []map[string]string{}
		for _, it := range r.RackItems {
			weight, pieces = weight+it.WeightMg, pieces+it.Pieces
			rows = append(rows, map[string]string{"name": it.ProductName, "touch": touchText(it.TouchBps), "weight": gramsText(it.WeightMg), "pieces": countOpt(it.Pieces)})
		}
		span := ""
		if r.MinTouchBps > 0 || r.MaxTouchBps > 0 {
			span = touchText(r.MinTouchBps) + "–" + touchText(r.MaxTouchBps)
		}
		out["name"], out["code"], out["group"], out["metal"], out["touchRange"] = r.Name, r.Code, r.Group, string(r.Metal), span
		out["weight"], out["pieces"], out["count"], out["products"] = gramsText(weight), countOpt(pieces), strconv.Itoa(len(rows)), rows
	case "customer":
		out["name"], out["businessName"], out["code"], out["phone"], out["phones"] = r.Name, r.BusinessName, r.Code, firstPhone(r), strings.Join(r.Phones, ", ")
		out["email"], out["address"], out["city"], out["state"], out["gstin"], out["username"] = r.Email, r.Address, r.City, r.State, r.GSTIN, r.Username
		out["balance"] = moneyOpt(r.ClosingPaise)
	case "invoice":
		a.partyData(ctx, tid, "customers", r.CustomerID, out)
		title := invoiceTitles[r.Type]
		switch kind {
		case "estimates":
			title = "Estimate"
		case "orders":
			title = "Order"
		}
		if title == "" {
			title = "Invoice"
		}
		if r.NoTax && title == "Tax Invoice" {
			title = "Invoice"
		}
		rows := []map[string]string{}
		for i, l := range r.Lines {
			rows = append(rows, map[string]string{"no": strconv.Itoa(i + 1), "description": l.Description, "hsn": l.HSN, "touch": touchText(l.TouchBps),
				"weight": gramsOpt(l.WeightMg), "less": gramsOpt(l.BagWeightMg), "net": gramsOpt(l.NetWeightMg), "wastage": touchText(l.WastageBps), "fine": gramsOpt(l.FineMg),
				"pieces": countOpt(l.Pieces), "rate": moneyOpt(l.RatePaise), "amount": moneyOpt(l.AmountPaise), "tax": moneyOpt(l.TaxPaise)})
		}
		total := billTotals(r, out)
		out["title"], out["number"], out["date"], out["dueDate"], out["metal"], out["lines"], out["notes"] = title, r.Code, dateText(r.Date), dateText(r.DueDate), string(r.Metal), rows, r.Notes
		printTerms(company, out)
		out["upiQr"] = ""
		if strings.HasPrefix(r.Type, "sales") || r.Type == "retail" || kind != "invoices" {
			out["upiQr"] = upiLink(company, total, r.Code)
		}
		out["balanceBefore"], out["balanceAfter"] = "", ""
		if r.Balance != nil {
			out["balanceBefore"], out["balanceAfter"] = rupees(r.Balance.BeforePaise), rupees(r.Balance.AfterPaise)
		}
	case "retail":
		rows := []map[string]string{}
		for i, l := range r.Lines {
			rate := l.FineRatePaise * (l.TouchBps + l.WastageBps) / 10000
			rows = append(rows, map[string]string{"no": strconv.Itoa(i + 1), "description": l.Description, "hsn": l.HSN, "touch": touchText(l.TouchBps),
				"weight": gramsOpt(l.WeightMg), "net": gramsOpt(l.NetWeightMg), "rate": moneyOpt(rate), "making": moneyOpt(l.RatePaise), "amount": moneyOpt(l.AmountPaise), "tax": moneyOpt(l.TaxPaise)})
		}
		total := billTotals(r, out)
		due := max(0, total-r.PaidPaise)
		status := "Not paid"
		switch {
		case r.PaidPaise >= total:
			status = "Paid"
		case r.PaidPaise > 0:
			status = "Part paid"
		}
		pays := []map[string]string{}
		for _, p := range r.Pays {
			methods := []string{}
			for _, part := range p.Parts {
				if part.Method != "" && !slices.Contains(methods, part.Method) {
					methods = append(methods, part.Method)
				}
			}
			pays = append(pays, map[string]string{"date": dateText(p.Date), "method": strings.Join(methods, ", "), "amount": rupees(p.AmountPaise)})
		}
		out["number"], out["date"], out["buyerName"], out["buyerBusiness"], out["buyerPhone"], out["buyerCity"] = r.Code, dateText(r.Date), r.Name, r.BusinessName, firstPhone(r), r.City
		out["lines"], out["paid"], out["due"], out["status"], out["payments"], out["notes"] = rows, rupees(r.PaidPaise), rupees(due), status, pays, r.Notes
		printTerms(company, out)
		out["upiQr"] = upiLink(company, due, r.Code)
	case "payment":
		a.partyData(ctx, tid, "customers", r.CustomerID, out)
		direction := "Received"
		if r.Direction == "paid" {
			direction = "Paid"
		}
		methods := []string{}
		for _, part := range r.Parts {
			if part.Method != "" && !slices.Contains(methods, part.Method) {
				methods = append(methods, part.Method)
			}
		}
		if len(methods) == 0 && r.Method != "" {
			methods = append(methods, r.Method)
		}
		out["number"], out["date"], out["direction"], out["amount"], out["methods"] = r.Code, dateText(r.Date), direction, moneyOpt(r.AmountPaise), strings.Join(methods, ", ")
		out["fine"], out["cutFine"], out["cutAmount"], out["notes"] = gramsOpt(r.FineMg), gramsOpt(r.CutFineMg), moneyOpt(r.CutPaise), r.Notes
		out["balanceBefore"], out["balanceAfter"], out["fineBefore"], out["fineAfter"] = "", "", "", ""
		if b := r.Balance; b != nil {
			out["balanceBefore"], out["balanceAfter"], out["fineBefore"], out["fineAfter"] = rupees(b.BeforePaise), rupees(b.AfterPaise), gramsOpt(b.BeforeFineMg), gramsOpt(b.AfterFineMg)
		}
	case "statement":
		// The record is the party itself. The period's figures and lines come in the job's data (the web app works
		// them out as its own statement does); until then the balance is the party's balance now.
		title := "Customer Statement"
		if kind == "employees" {
			title = "Employee Statement"
		}
		out["partyName"], out["partyBusiness"], out["partyPhone"] = r.Name, r.BusinessName, firstPhone(r)
		out["partyAddress"], out["partyCity"], out["partyState"], out["partyGstin"] = r.Address, r.City, r.State, r.GSTIN
		out["title"], out["number"], out["metal"], out["period"] = title, r.Code, string(r.Metal), "Up to "+time.Now().In(time.FixedZone("IST", 19800)).Format("2 Jan 2006")
		out["opening"], out["debits"], out["credits"], out["closing"] = "", "", "", owedRupees(r.ClosingPaise)
		out["openingFine"], out["closingFine"], out["entries"], out["notes"] = "", "", []map[string]string{}, ""
	case "work":
		employee := a.partyData(ctx, tid, "employees", r.CustomerID, map[string]any{})
		workType := ""
		for _, w := range company.WorkTemplates {
			if w.ID == r.TemplateID {
				workType = w.Name
			}
		}
		var pieces int64
		for _, p := range r.PieceRows {
			pieces += p.Pieces
		}
		rows := []map[string]string{}
		for _, it := range r.WorkItems {
			rows = append(rows, map[string]string{"name": it.Name, "weight": gramsOpt(it.WeightMg), "touch": touchText(it.TouchBps)})
		}
		out["number"], out["date"], out["returnDate"], out["employeeName"], out["employeePhone"], out["workType"] = r.Code, dateText(r.Date), dateText(r.DoneDate), employee.Name, firstPhone(employee), workType
		out["weight"], out["returnWeight"], out["netWeight"], out["fine"], out["pieces"] = gramsOpt(r.WeightMg), gramsOpt(r.ReturnMg), gramsOpt(r.NetMg), gramsOpt(r.FineMg), countOpt(pieces)
		out["rate"], out["amount"], out["notes"], out["products"] = moneyOpt(r.RatePaise), moneyOpt(r.AmountPaise), r.Notes, rows
	}
	return out, nil
}
