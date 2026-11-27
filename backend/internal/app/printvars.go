package app

import (
	"context"
	"log"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// Layout types (GET /api/desktop/layout-types, for AnnexOne Desktop's Labels page) are the kinds of
// printout a printing layout is made for. Only product labels print with a layout now: the two built-in ones, a tag
// and a barcode (printing.go). Every other printout is the PDF the web app builds, sent as it is. A job sent with a
// product (POST /api/printing/jobs {layoutId, record: {kind: "products", id}}) gets its variables filled from it here
// (layoutData); values in the job's own data (a tag's weights typed when printing it) go over them.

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

// layoutTypes are every layout type: product labels, and one for each kind of print page.
var layoutTypes = []LayoutType{
	{
		Key: "product", Name: "Product label", Paper: "label", Records: []string{"products"},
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
	// The print pages' layouts (printpages.go): a page of Settings → Printing may print with one in place of the PDF.
	// The web app sends their values with the job (it holds the books); a party's own come from here too.
	{
		Key: "invoice", Name: "Invoice", Paper: "sheet", Records: []string{"invoices", "retail", "estimates", "orders"},
		Description: "Invoices with and without tax, retail bills, estimates and orders: the party, the lines as a table, the totals and the balance.",
		Variables: slices.Concat(docVars, partyVars, []LayoutVar{
			lv("dueDate", "Due date", "date", "30 Nov 2026"),
			lv("metal", "Metal", "text", "Gold"),
			{Key: "lines", Label: "Lines", Kind: "list", Items: []LayoutVar{
				lv("no", "No.", "number", "1"), lv("description", "Product", "text", "Gold Ring 22K"), lv("hsn", "HSN", "text", "7113"),
				lv("touch", "Touch %", "percent", "91.60"), lv("weight", "Weight", "weight", "10.000"), lv("bagWeight", "Bag weight", "weight", "0.000"),
				lv("less", "Less weight", "weight", "0.000"), lv("netWeight", "Net weight", "weight", "10.000"), lv("net", "Net", "weight", "10.000"),
				lv("wastage", "Wastage %", "percent", "2.00"), lv("fine", "Fine", "weight", "9.360"),
				lv("pieces", "Pieces", "number", "1"), lv("rate", "Rate", "money", "₹650.00"), lv("amount", "Amount", "money", "₹6,500.00"),
				lv("tax", "GST", "money", "₹195.00"), lv("rack", "Rack", "text", "A-01"),
			}},
			lv("totalWeight", "Total weight", "weight", "10.000"), lv("totalNet", "Total net", "weight", "10.000"), lv("totalFine", "Total fine", "weight", "9.360"), lv("totalPieces", "Total pieces", "number", "1"),
			lv("subtotal", "Before tax", "money", "₹6,500.00"), lv("discount", "Discount", "money", ""), lv("taxTotal", "GST", "money", "₹195.00"), lv("tax", "Tax", "money", "₹195.00"),
			lv("cgst", "CGST", "money", "₹97.50"), lv("sgst", "SGST", "money", "₹97.50"), lv("igst", "IGST", "money", ""),
			lv("total", "Total", "money", "₹6,695.00"), lv("totalWords", "Total in words", "text", "Rupees Six Thousand Six Hundred Ninety Five Only"),
			lv("paid", "Paid", "money", "₹0.00"), lv("due", "Due", "money", "₹6,695.00"),
			lv("balanceBefore", "Balance before", "text", "₹10,000.00 receivable"), lv("balanceAfter", "Balance after", "text", "₹16,695.00 receivable"),
			lv("fineBefore", "Fine before", "text", "5.000 g receivable"), lv("fineAfter", "Fine after", "text", "14.360 g receivable"),
			lv("terms", "Terms and conditions", "text", "Goods once sold will not be taken back."),
		}),
	},
	{
		Key: "retail", Name: "Retail invoice", Paper: "roll", Records: []string{"retail", "invoices", "estimates", "orders"},
		Description: "Counter & retail bills, thermal receipts and customer copies.",
		Variables: slices.Concat(docVars, partyVars, []LayoutVar{
			lv("buyerName", "Buyer name", "text", "Anjali Verma"),
			lv("buyerPhone", "Buyer phone", "text", "98765 43210"),
			lv("buyerAddress", "Buyer address", "text", "22 Park Street"),
			lv("buyerGstin", "Buyer GSTIN", "text", ""),
			{Key: "lines", Label: "Items", Kind: "list", Items: []LayoutVar{
				lv("no", "No.", "number", "1"), lv("description", "Item", "text", "Gold Necklace 22K"),
				lv("weight", "Gross", "weight", "14.500"), lv("less", "Less", "weight", "0.500"), lv("net", "Net", "weight", "14.000"),
				lv("pieces", "Pcs", "number", "1"), lv("rate", "Rate", "money", "₹6,800.00"), lv("amount", "Amount", "money", "₹1,01,500.00"),
			}},
			lv("subtotal", "Subtotal", "money", "₹1,01,500.00"), lv("tax", "GST", "money", "₹3,045.00"),
			lv("total", "Total", "money", "₹1,04,545.00"), lv("paid", "Paid", "money", "₹1,04,545.00"), lv("due", "Due", "money", "₹0.00"),
			lv("terms", "Terms", "text", "Thank you for your business."),
		}),
	},
	{
		Key: "rack", Name: "Rack label", Paper: "label", Records: []string{"racks", "products"},
		Description: "A shelf, tray or safe label showing the rack code, name, its products and weights.",
		Variables: []LayoutVar{
			lv("name", "Rack name", "text", "Counter Tray A1"),
			lv("code", "Rack code", "text", "RK-A1"),
			lv("qrCode", "QR code", "qr", "RK-A1"),
			lv("group", "Rack group", "text", "Showroom"),
			lv("location", "Location", "text", "Showroom Safe 1"),
			lv("metal", "Metal", "text", "Gold"),
			lv("capacity", "Capacity", "weight", "2500.000"),
			lv("totalWeight", "Current weight", "weight", "842.650"),
			lv("pieces", "Pieces", "number", "64"),
			lv("count", "Product lines", "number", "3"),
			lv("touchRange", "Touch range", "text", "91.60 – 92.00"),
			lv("notes", "Notes", "text", "22K Ring Trays"),
			// The products on the rack, one line for each product and touch, as the rack holds them.
			{Key: "products", Label: "Products", Kind: "list", Items: []LayoutVar{
				lv("no", "No.", "number", "1"), lv("name", "Product", "text", "Gold Ring 22K"), lv("code", "Code", "text", "PRD-0012"),
				lv("qrCode", "QR code", "qr", "PRD-0012"), lv("group", "Group", "text", "Rings"), lv("touch", "Touch %", "percent", "91.60"),
				lv("weight", "Weight", "weight", "152.300"), lv("pieces", "Pieces", "number", "32"),
			}},
		},
	},
	{
		Key: "customer", Name: "Party card", Paper: "label", Records: []string{"customers", "employees"},
		Description: "An address label, parcel sticker or ledger summary for a customer or employee.",
		Variables: slices.Concat(partyVars, []LayoutVar{
			lv("partyEmail", "Party email", "text", "party@example.com"),
			lv("openingBalance", "Opening balance", "money", "₹10,000.00"),
			lv("closingBalance", "Closing balance", "money", "₹16,695.00"),
			lv("openingFine", "Opening fine", "weight", "5.000"),
			lv("closingFine", "Closing fine", "weight", "12.360"),
		}),
	},
	{
		Key: "payment", Name: "Payment", Paper: "sheet", Records: []string{"payments"},
		Description: "Payment receipts and vouchers: the party, each part (cash, fine, fine cut) and the balance after.",
		Variables: slices.Concat(docVars, partyVars, []LayoutVar{
			lv("direction", "Received or paid", "text", "Received"), lv("amount", "Amount", "money", "₹5,000.00"), lv("amountWords", "Amount in words", "text", "Rupees Five Thousand Only"),
			lv("method", "Method", "text", "Cash"), lv("fine", "Fine", "weight", "2.000"), lv("cutFine", "Fine cut", "weight", ""), lv("cutAmount", "Fine cut amount", "money", ""),
			{Key: "parts", Label: "Parts", Kind: "list", Items: []LayoutVar{lv("kind", "Kind", "text", "Cash"), lv("detail", "Detail", "text", "UPI"), lv("value", "Value", "text", "₹5,000.00")}},
			lv("balanceAfter", "Balance after", "text", "₹11,695.00 receivable"), lv("fineAfter", "Fine after", "text", "12.360 g receivable"),
		}),
	},
	{
		Key: "work", Name: "Work", Paper: "sheet", Records: []string{"works"},
		Description: "A work entry: the employee, the work, its weights, pieces and amount, and the products taken.",
		Variables: slices.Concat(docVars, partyVars, []LayoutVar{
			lv("work", "Work", "text", "Polish"), lv("weight", "Weight", "weight", "120.000"), lv("returnWeight", "Return weight", "weight", "119.200"),
			lv("netWeight", "Net weight", "weight", "0.800"), lv("pieces", "Pieces", "number", "24"), lv("amount", "Amount", "money", "₹1,200.00"),
			{Key: "items", Label: "Products", Kind: "list", Items: []LayoutVar{lv("name", "Product", "text", "Gold Ring 22K"), lv("weight", "Weight", "weight", "10.000"), lv("touch", "Touch %", "percent", "91.60")}},
		}),
	},
	{
		Key: "statement", Name: "Customer statement", Paper: "sheet", Records: []string{"customers"},
		Description: "A customer's statement for a period: opening, every bill and payment with the running balance, and closing.",
		Variables: slices.Concat(partyVars, statementVars, []LayoutVar{
			lv("fineOpening", "Opening fine", "text", "5.000 g receivable"), lv("fineClosing", "Closing fine", "text", "12.360 g receivable"),
			{Key: "entries", Label: "Entries", Kind: "list", Items: []LayoutVar{
				lv("date", "Date", "date", "12 Nov 2026"), lv("reference", "Reference", "text", "INV-0012"), lv("description", "Entry", "text", "Sales invoice"),
				lv("debit", "Debit", "money", "₹6,695.00"), lv("credit", "Credit", "money", ""), lv("fine", "Fine", "weight", "9.360"), lv("balance", "Balance", "text", "₹16,695.00 receivable"),
			}},
		}),
	},
	{
		Key: "employee", Name: "Employee statement", Paper: "sheet", Records: []string{"employees"},
		Description: "An employee's statement: works done and payments with the running balance.",
		Variables: slices.Concat(partyVars, statementVars, []LayoutVar{
			lv("workTotal", "Work done", "money", "₹12,000.00"), lv("paidTotal", "Paid", "money", "₹8,000.00"),
			{Key: "entries", Label: "Entries", Kind: "list", Items: []LayoutVar{
				lv("date", "Date", "date", "12 Nov 2026"), lv("reference", "Reference", "text", "WRK-0012"), lv("description", "Work or payment", "text", "Polish"),
				lv("weight", "Weight", "weight", "120.000"), lv("pieces", "Pieces", "number", "24"), lv("work", "Work amount", "money", "₹1,200.00"),
				lv("paid", "Paid", "money", ""), lv("balance", "Balance", "text", "₹4,000.00 payable"),
			}},
		}),
	},
	{
		Key: "custom", Name: "Custom layout", Paper: "label", Records: []string{"products", "invoices", "retail", "estimates", "orders", "payments", "works", "racks", "customers", "employees"},
		Description: "Custom layouts with your own size, paper, and fields.",
		Variables:   slices.Concat(docVars, partyVars),
	},
}

// docVars, partyVars and statementVars are shared by the print pages' layout types.
var (
	docVars = []LayoutVar{
		lv("title", "Document title", "text", "TAX INVOICE"), lv("number", "Number", "text", "INV-0012"), lv("date", "Date", "date", "12 Nov 2026"),
		lv("status", "Status", "text", "Issued"), lv("copy", "Copy", "text", "Original"), lv("notes", "Notes", "text", ""),
	}
	partyVars = []LayoutVar{
		lv("partyName", "Party name", "text", "Ramesh Patel"), lv("partyBusiness", "Party business", "text", "Patel Jewellers"),
		lv("partyPhone", "Party phone", "text", "98250 11111"), lv("partyAddress", "Party address", "text", "4 Station Road, Rajkot"),
		lv("partyGstin", "Party GSTIN", "text", "24BBBBB1111B1Z5"), lv("partyCode", "Party code", "text", "CUS-0004"),
	}
	statementVars = []LayoutVar{
		lv("from", "From", "date", "1 Nov 2026"), lv("to", "To", "date", "30 Nov 2026"),
		lv("opening", "Opening balance", "text", "₹10,000.00 receivable"), lv("closing", "Closing balance", "text", "₹16,695.00 receivable"),
	}
)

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

// listLayoutTypes: GET /desktop/layout-types.
func (a *App) listLayoutTypes(c *gin.Context) {
	types := allLayoutTypes()
	ok(c, 200, strconv.Itoa(len(types))+" layout types", types)
}

// gramsText writes milligrams as grams with 3 decimals.
func gramsText(mg int64) string { return strconv.FormatFloat(float64(mg)/1000, 'f', 3, 64) }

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

func countOpt(n int64) string {
	if n == 0 {
		return ""
	}
	return strconv.FormatInt(n, 10)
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

// layoutData fills a layout type's variables from one record of the company: the data of a print job sent with
// {record}. The record's kind must be one the type prints (a product).
func (a *App) layoutData(ctx context.Context, c *gin.Context, typeKey, kind, id string) (map[string]any, error) {
	if _, found := layoutTypeOf(typeKey); !found && typeKey != "" {
		return nil, businessError("Unknown layout type " + typeKey)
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
	if kind == "products" || typeKey == "product" {
		var weight, pieces int64
		var latest Stock
		for _, s := range r.Stocks {
			weight, pieces = weight+s.WeightMg, pieces+s.Pieces
			if s.AddedAt.After(latest.AddedAt) || latest.TouchBps == 0 {
				latest = s
			}
		}
		out["name"], out["code"], out["group"], out["category"], out["metal"], out["purity"], out["hsn"] = r.Name, r.Code, productGroupNames(company)[r.ID], r.Category, string(r.Metal), r.Purity, r.HSN
		out["touch"], out["wastage"], out["saleRate"], out["stockWeight"], out["pieces"] = touchText(latest.TouchBps), touchText(r.SaleWastageBps), moneyOpt(r.SaleRatePaise), gramsText(weight), countOpt(pieces)
		out["grossWeight"], out["lessWeight"], out["netWeight"], out["size"], out["mark"], out["price"] = "", "", "", "", "", ""
		if kind == "products" {
			return out, nil
		}
	}
	if kind == "racks" {
		var weight, pieces, low, high int64
		for _, item := range r.RackItems {
			weight += item.WeightMg
			pieces += item.Pieces
			if item.TouchBps > 0 {
				if low == 0 || item.TouchBps < low {
					low = item.TouchBps
				}
				high = max(high, item.TouchBps)
			}
		}
		touchRange := touchText(low)
		if high > low {
			touchRange += " – " + touchText(high)
		}
		out["name"], out["code"], out["group"], out["location"], out["metal"], out["notes"] = r.Name, r.Code, r.Group, cmpOr(r.Group, r.Address), string(r.Metal), r.Notes
		// weight: what layouts made before 1.29 named the current weight.
		out["capacity"], out["totalWeight"], out["weight"], out["pieces"] = gramsText(r.WeightMg), gramsText(weight), gramsText(weight), countOpt(pieces)
		out["count"], out["touchRange"], out["products"] = countOpt(int64(len(r.RackItems))), touchRange, a.rackProducts(ctx, tid, company, r)
		return out, nil
	}
	// The print pages' layouts: the record's own number and party; the web app sends the rest with the job.
	party := r
	if r.CustomerID != "" {
		if p, e := a.getRecord(ctx, tid, "customers", r.CustomerID); e == nil {
			party = p
		} else if p, e := a.getRecord(ctx, tid, "employees", r.CustomerID); e == nil {
			party = p
		}
	}
	if kind != "customers" && kind != "employees" {
		out["number"], out["date"], out["notes"] = r.Code, r.Date, r.Notes
	}
	addr := strings.Join(slices.DeleteFunc([]string{party.Address, party.City, party.State}, func(x string) bool { return x == "" }), ", ")
	phones := strings.Join(party.Phones, ", ")
	out["partyName"], out["partyBusiness"], out["partyPhone"], out["partyGstin"], out["partyCode"], out["partyEmail"] = cmpOr(party.Name, r.CustomerName), party.BusinessName, phones, party.GSTIN, party.Code, party.Email
	out["partyAddress"] = addr
	out["buyerName"], out["buyerPhone"], out["buyerAddress"], out["buyerGstin"] = cmpOr(r.CustomerName, party.Name), phones, addr, party.GSTIN
	return out, nil
}

// rackProducts are a rack's products as its label's table prints them: one row for each product and touch, in the
// rack's order, with the product's code, QR code and group.
func (a *App) rackProducts(ctx context.Context, tid string, company Company, rack Record) []map[string]any {
	ids := make([]string, 0, len(rack.RackItems))
	for _, item := range rack.RackItems {
		ids = append(ids, item.ProductID)
	}
	byID := map[string]Record{}
	if len(ids) > 0 {
		products, err := a.findRecords(ctx, "products", bson.M{"_id": bson.M{"$in": ids}, "tid": tid}, options.Find().SetProjection(bson.M{"name": 1, "code": 1, "qr": 1}))
		if err != nil {
			log.Printf("rack %s label: reading its products failed: %v", rack.ID, err)
		}
		for _, p := range products {
			byID[p.ID] = p
		}
	}
	groups := productGroupNames(company)
	out := make([]map[string]any, 0, len(rack.RackItems))
	for i, item := range rack.RackItems {
		p := byID[item.ProductID]
		out = append(out, map[string]any{
			"no": strconv.Itoa(i + 1), "name": cmpOr(item.ProductName, p.Name), "code": p.Code, "qrCode": cmpOr(p.QRCode, p.Code), "group": groups[item.ProductID],
			"touch": touchText(item.TouchBps), "weight": gramsText(item.WeightMg), "pieces": countOpt(item.Pieces),
		})
	}
	return out
}
