package app

import (
	"context"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"go.mongodb.org/mongo-driver/v2/bson"
)

// Layout types (GET /api/printer/layout-types, and /api/printing/layout-types for the web app) are the kinds of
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

// layoutTypes are every layout type: product labels.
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
	}
	return out, nil
}
