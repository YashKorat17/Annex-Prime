package app

import (
	"context"
	"errors"
	"fmt"
	"slices"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"annexprime/backend/internal/docdb"
	"annexprime/backend/internal/docdb/options"
)

// Print pages: Settings → Printing has a page for each kind of printout (printPages), as the web app's sidebar there
// lists them. A page follows the general print settings until it is given its own (Own): then its sheet, copies,
// colour, details, signature, terms and footer are its own (the logo is the business's, Company.Logo). Whatever Own says, a page may name a layout that
// AnnexOne Desktop made for its kind (LayoutID: Instant Print prints with it in place of the PDF), the computer and
// printer Instant Print sends it to (blank: the document's route, PrintRoutes) and how many times it prints (Prints).
var printPages = map[string]string{
	"invoice-tax": "invoice", // invoices with tax (the layout type each page's layouts are made for)
	"invoice":     "invoice", // invoices without tax
	"retail":      "retail",
	"delivery":    "invoice", // delivery slips of invoices and retail bills
	"estimates":   "invoice",
	"orders":      "invoice",
	"payments":    "payment",
	"works":       "work",
	"racks":       "rack",
	"products":    "product", // product QR labels: Instant print QR code and Print label
	"statement":   "statement", // customer statements
	"employee":    "employee",  // employee statements
}

// PagePrint is one print page's settings; the look (sheet to footer) counts only while Own is set.
type PagePrint struct {
	Own         bool     `bson:"own,omitempty" json:"own,omitempty"`
	PageSize    string   `bson:"size,omitempty" json:"pageSize,omitempty"`
	Orientation string   `bson:"orient,omitempty" json:"orientation,omitempty"`
	PerPage     int      `bson:"per_pg,omitempty" json:"perPage,omitempty"`
	Copies      []string `bson:"copies,omitempty" json:"copies,omitempty"`
	Show        []string `bson:"show,omitempty" json:"show,omitempty"`
	SignImage   string   `bson:"sign_img,omitempty" json:"signImage,omitempty"`
	SignLabel   string   `bson:"sign_l,omitempty" json:"signLabel,omitempty"`
	LogoImage   string   `bson:"logo,omitempty" json:"logoImage,omitempty"`
	Accent      string   `bson:"accent,omitempty" json:"accent,omitempty"`
	TextSize    string   `bson:"txt,omitempty" json:"textSize,omitempty"`
	Margin      string   `bson:"mrg,omitempty" json:"margin,omitempty"`
	Terms       string   `bson:"terms,omitempty" json:"terms,omitempty"`
	Footer      string   `bson:"foot,omitempty" json:"footer,omitempty"`
	LayoutID    string   `bson:"layout,omitempty" json:"layoutId,omitempty"`
	DeviceID    string   `bson:"dev,omitempty" json:"deviceId,omitempty"`
	Printer     string   `bson:"printer,omitempty" json:"printer,omitempty"`
	Prints      int      `bson:"n,omitempty" json:"prints,omitempty"`
}

// cleanPages tidies and checks the print pages; the message says what to fix. A page with nothing set is dropped.
func cleanPages(pages map[string]*PagePrint) (map[string]*PagePrint, string) {
	out := map[string]*PagePrint{}
	for key, p := range pages {
		if _, known := printPages[key]; !known {
			return nil, "Unknown print page " + key
		}
		if p == nil {
			continue
		}
		p.LayoutID, p.DeviceID, p.Printer, p.SignLabel = strings.TrimSpace(p.LayoutID), strings.TrimSpace(p.DeviceID), shortText(p.Printer, 200), strings.TrimSpace(p.SignLabel)
		p.LogoImage = "" // the logo is the business's own (Company.Logo), the same on every page
		if p.Prints < 0 || p.Prints > 99 {
			return nil, "A page prints 1 to 99 times"
		}
		if !p.Own {
			p = &PagePrint{LayoutID: p.LayoutID, DeviceID: p.DeviceID, Printer: p.Printer, Prints: p.Prints}
		} else {
			if p.Orientation == "portrait" {
				p.Orientation = ""
			}
			if p.PerPage == 2 {
				p.Orientation = "landscape"
			}
			valid := slices.Contains(pageSizes, p.PageSize) && (p.Orientation == "" || p.Orientation == "landscape") && (p.PerPage == 1 || p.PerPage == 2) && len(p.Copies) >= 1 && len(p.SignLabel) <= 60
			for _, list := range []struct{ got, allowed []string }{{p.Copies, copyNames}, {p.Show, printParts}} {
				for i, x := range list.got {
					valid = valid && slices.Contains(list.allowed, x) && !slices.Contains(list.got[:i], x)
				}
			}
			if !valid {
				return nil, "Each page with its own settings needs a page size, portrait or landscape, 1 or 2 copies a sheet, at least one copy and a signature label of up to 60 characters"
			}
			look := PrintSettings{Accent: p.Accent, TextSize: p.TextSize, Margin: p.Margin, Terms: p.Terms, Footer: p.Footer}
			if msg := cleanPrintLook(&look); msg != "" {
				return nil, msg
			}
			p.Accent, p.TextSize, p.Margin, p.Terms, p.Footer = look.Accent, look.TextSize, look.Margin, look.Terms, look.Footer
			if p.Show == nil {
				p.Show = []string{}
			}
		}
		if p.Own || p.LayoutID != "" || p.DeviceID != "" || p.Prints > 0 {
			out[key] = p
		}
	}
	if len(out) == 0 {
		return nil, ""
	}
	return out, ""
}

// checkPages checks what the pages name in the database: their images, layouts and printing computers.
func (a *App) checkPages(ctx context.Context, tid string, pages map[string]*PagePrint) error {
	for _, p := range pages {
		for _, id := range []string{p.SignImage, p.LogoImage} {
			if id != "" {
				if err := a.validImages(ctx, tid, []string{id}); err != nil {
					return err
				}
			}
		}
		if p.LayoutID != "" {
			if _, err := a.findLayout(ctx, tid, p.LayoutID, ""); err != nil {
				return err
			}
		}
		if p.DeviceID != "" {
			var dev PrintingDevice
			if err := a.db.Collection("printing_devices").FindOne(ctx, bson.M{"_id": p.DeviceID, "tid": tid}).Decode(&dev); err != nil {
				if errors.Is(err, docdb.ErrNoDocuments) {
					return businessError("A page names a printing computer that is no longer there; choose another")
				}
				return err
			}
			if p.Printer != "" && !slices.ContainsFunc(dev.Printers, func(x PrinterInfo) bool { return x.Name == p.Printer }) {
				return businessError(dev.Name + " has no printer named " + p.Printer)
			}
		}
	}
	return nil
}

// ----- layouts AnnexOne Desktop makes -----

// The company's own layouts live in printing_layouts beside the built-in ones (presetLayouts). AnnexOne Desktop
// makes, changes and deletes them (/api/desktop/layouts); the web app lists them for each print page.
const maxLayouts = 100

// companyLayouts are the company's own layouts, newest change first.
func (a *App) companyLayouts(ctx context.Context, tid string) ([]PrintingLayout, error) {
	cur, err := a.db.Collection("printing_layouts").Find(ctx, bson.M{"tid": tid}, options.Find().SetSort(bson.D{{Key: "u_at", Value: -1}}).SetLimit(maxLayouts))
	if err != nil {
		return nil, err
	}
	list := []PrintingLayout{}
	return list, cur.All(ctx, &list)
}

// allLayouts are the built-in layouts, then the company's.
func (a *App) allLayouts(ctx context.Context, tid string) ([]PrintingLayout, error) {
	own, err := a.companyLayouts(ctx, tid)
	return slices.Concat(presetLayouts(), own), err
}

// listCompanyLayouts: GET /printing/layouts (the web app) and GET /printer/layouts (AnnexOne Desktop): the built-in
// layouts and the company's own.
func (a *App) listCompanyLayouts(c *gin.Context) {
	list, err := a.allLayouts(c.Request.Context(), tenant(c))
	if err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, fmt.Sprintf("%d layouts", len(list)), list)
}

// cleanLayout checks a layout as AnnexOne Desktop sent it; the message says what to fix.
func cleanLayout(l *PrintingLayout) string {
	l.Name, l.Type, l.Paper = shortText(l.Name, 80), strings.TrimSpace(l.Type), strings.TrimSpace(l.Paper)
	if l.Type == "" {
		l.Type = "custom"
	}
	if _, ok := layoutTypeOf(l.Type); !ok {
		return "Choose a layout type: " + strings.Join(layoutTypeKeys(), ", ")
	}
	switch {
	case len(l.Name) < 1:
		return "Name the layout in 1–80 characters"
	case l.Paper != "" && l.Paper != "label" && l.Paper != "roll" && l.Paper != "sheet":
		return "A layout prints on a label, a roll or a sheet"
	case l.WidthMm < 5 || l.WidthMm > 2000 || l.HeightMm < 0 || l.HeightMm > 5000:
		return "A layout is 5–2000 mm wide and up to 5000 mm tall (0: as tall as what it prints)"
	case len(l.Elements) > 400:
		return "A layout holds up to 400 elements"
	case len(l.Fonts) > 10:
		return "A layout holds up to 10 uploaded fonts"
	}
	for i := range l.Fonts {
		f := &l.Fonts[i]
		f.Name = shortText(f.Name, 80)
		if f.Name == "" || !strings.HasPrefix(f.DataURL, "data:") || len(f.DataURL) > 2_500_000 {
			return "Each uploaded font needs a name and must be under 1.8 MB"
		}
	}
	for _, m := range []float64{l.Margins.Top, l.Margins.Right, l.Margins.Bottom, l.Margins.Left} {
		if m < 0 || m > 100 {
			return "Margins are 0–100 mm"
		}
	}
	for i := range l.Elements {
		e := &l.Elements[i]
		maxVal := 10000
		if e.Type == "image" {
			maxVal = 2_000_000
		}
		if e.ID == "" || len(e.ID) > 64 || len(e.Type) > 20 || len(e.Value) > maxVal || len(e.Label) > 400 || len(e.Suffix) > 100 || len(e.Columns) > 30 {
			return "An element of the layout is not valid"
		}
	}
	return ""
}

// layoutTypeKeys are the keys of every layout type.
func layoutTypeKeys() []string {
	keys := []string{}
	for _, t := range layoutTypes {
		keys = append(keys, t.Key)
	}
	return keys
}

// saveLayout: POST /printer/layouts makes a layout, PUT /printer/layouts/:id changes one of the company's own. Open
// pages of the company and its other computers reload their lists.
func (a *App) saveLayout(c *gin.Context) {
	var in PrintingLayout
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid layout", err)
		return
	}
	if msg := cleanLayout(&in); msg != "" {
		fail(c, 400, msg)
		return
	}
	tid, ctx, id, now := tenant(c), c.Request.Context(), c.Param("id"), time.Now().UTC().Truncate(time.Millisecond)
	if strings.HasPrefix(id, "preset-") {
		fail(c, 400, "A built-in layout cannot be changed; save it as a new layout")
		return
	}
	col := a.db.Collection("printing_layouts")
	in.TenantID, in.UpdatedBy, in.UpdatedAt, in.IsDefault, in.Preset, in.Hidden = tid, actor(c).Name, now, false, false, false
	if id == "" {
		if n, err := col.CountDocuments(ctx, bson.M{"tid": tid}); err != nil {
			dbError(c, err)
			return
		} else if n >= maxLayouts {
			fail(c, 409, fmt.Sprintf("A company keeps up to %d layouts", maxLayouts))
			return
		}
		in.ID, in.CreatedAt = "LAY-"+strings.ToUpper(uuid.NewString()[:8]), now
		if _, err := col.InsertOne(ctx, in); err != nil {
			dbError(c, err)
			return
		}
	} else {
		var before PrintingLayout
		if err := col.FindOne(ctx, bson.M{"_id": id, "tid": tid}).Decode(&before); err != nil {
			operationError(c, notFound(err, "No such layout"))
			return
		}
		in.ID, in.CreatedAt = id, before.CreatedAt
		if _, err := col.ReplaceOne(ctx, bson.M{"_id": id, "tid": tid}, in); err != nil {
			dbError(c, err)
			return
		}
	}
	if in.UseForType {
		_, _ = col.UpdateMany(ctx, bson.M{"tid": tid, "type": in.Type, "_id": bson.M{"$ne": in.ID}, "use_type": true}, bson.M{"$set": bson.M{"use_type": false}})
	}
	a.layoutsChanged(ctx, tid, in.ID)
	ok(c, 200, in.Name+" saved", in)
}

// deleteLayout: DELETE /printer/layouts/:id deletes one of the company's own layouts; pages that printed with it go
// back to the PDF.
func (a *App) deleteLayout(c *gin.Context) {
	tid, ctx, id := tenant(c), c.Request.Context(), c.Param("id")
	res, err := a.db.Collection("printing_layouts").DeleteOne(ctx, bson.M{"_id": id, "tid": tid})
	if err != nil {
		dbError(c, err)
		return
	}
	if res.DeletedCount == 0 {
		fail(c, 404, "No such layout")
		return
	}
	var company Company
	if a.readCompany(ctx, tid, &company) == nil && company.Print != nil {
		for key, p := range company.Print.Pages {
			if p != nil && p.LayoutID == id {
				_, _ = a.db.Collection("companies").UpdateOne(ctx, bson.M{"_id": tid}, bson.M{"$unset": bson.M{"print.pages." + key + ".layout": ""}})
			}
		}
	}
	a.layoutsChanged(ctx, tid, id)
	a.changed(tid, "company", "")
	ok(c, 200, "Layout deleted", nil)
}

// layoutsChanged tells the company's computers and open pages that its layouts changed.
func (a *App) layoutsChanged(ctx context.Context, tid, id string) {
	_, _ = a.toPrinter(ctx, tid, "", "layouts", gin.H{"id": id})
	a.changed(tid, "printing", "")
}

// notFound turns a missing document into a business error with message; any other error stays.
func notFound(err error, message string) error {
	if errors.Is(err, docdb.ErrNoDocuments) {
		return businessError(message)
	}
	return err
}
