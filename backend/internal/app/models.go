package app

import (
	"maps"
	"time"

	"go.mongodb.org/mongo-driver/v2/bson"
)

// Stored field names are short (cus_id, inv_id, s_rate); JSON names stay descriptive for the browser.
// Every stored field is omitempty: a document holds only the fields that have a value (see store.go).
// Company holds the business details given at registration and the metal stock balances,
// which move only with metal stock entries (manual ones and fine payments).
type Company struct {
	ID           string `bson:"_id,omitempty" json:"id"`
	Name         string `bson:"name,omitempty" json:"name"`
	Slug         string `bson:"slug,omitempty" json:"slug"`
	Username     string `bson:"uname,omitempty" json:"username,omitempty"`
	Currency     string `bson:"cur,omitempty" json:"currency"`
	BusinessType string `bson:"b_type,omitempty" json:"businessType"`
	// WorksIn: what the business deals in, chosen on registering: "gold", "silver" or "general" (neither: an imitation
	// metal named General, with no touch or fine). It sets the company's first metals (worksInSettings); blank before v1.8.
	WorksIn string `bson:"works_in,omitempty" json:"worksIn,omitempty"`
	// Industry: what kind of business it is (industry.go): jewellery, clothing, catering… Blank before v1.23: read
	// from WorksIn (industryOf).
	Industry string `bson:"ind,omitempty" json:"industry,omitempty"`
	Email    string `bson:"email,omitempty" json:"email"`
	Phone    string `bson:"phone,omitempty" json:"phone"`
	Address  string `bson:"addr,omitempty" json:"address"`
	City     string `bson:"city,omitempty" json:"city"`
	State    string `bson:"state,omitempty" json:"state"`
	Pincode  string `bson:"pin,omitempty" json:"pincode"`
	GSTIN    string `bson:"gstin,omitempty" json:"gstin"`
	PAN      string `bson:"pan,omitempty" json:"pan"`
	// Bank is the account the business is paid into and UPI its UPI ID, saved with the business details (Settings →
	// Business); bills, estimates and orders print them as Pay to, and a UPI QR code pays what is due (print show "upiQr").
	Bank *BankDetails `bson:"bank,omitempty" json:"bank,omitempty"`
	UPI  string       `bson:"upi,omitempty" json:"upi"`
	// Logo is the business's logo (an uploaded image's ID), a business detail since v1.15: every printout carries it
	// at the top left beside the name, and anyone signed in may read it (getImage), as it goes on every bill.
	Logo string `bson:"logo_img,omitempty" json:"logo"`
	// LogoFit is how the logo sits in its box on printouts (Settings → Business): its height, the box's shape and the
	// part of the image shown. nil: as uploaded, 20 mm high, the whole image.
	LogoFit  *LogoFit `bson:"logo_fit,omitempty" json:"logoFit,omitempty"`
	GoldMg   int64    `bson:"fg,omitempty" json:"goldMg"`
	SilverMg int64    `bson:"fs,omitempty" json:"silverMg"`
	// MetalsMg is the metal stock of the metals the company made itself (Settings.Metals), by name.
	MetalsMg  map[string]int64 `bson:"fx,omitempty" json:"metalsMg,omitempty"`
	CreatedAt time.Time        `bson:"c_at,omitempty" json:"-"`
	// Print is how documents print; nil until first saved, when the app uses its defaults.
	Print *PrintSettings `bson:"print,omitempty" json:"print,omitempty"`
	// PrintRoutes is the computer and printer Instant Print sends each kind of document to (Settings → Printing & I/O
	// Devices); nil: the company's default printing computer and its default printer.
	PrintRoutes *PrintRoutes `bson:"p_rt,omitempty" json:"printRoutes,omitempty"`
	// Settings is how the company works; nil until first saved (see settingsOf).
	Settings *Settings `bson:"set,omitempty" json:"settings,omitempty"`
	// WorkTemplates are the company's own names for types of work, each on one work type (see work.go).
	WorkTemplates []WorkTemplate `bson:"w_tpl,omitempty" json:"workTemplates"`
	// ProcessTypes are the company's catalogue of making steps (Wax, Diamond Sitting…) put on products (see process.go).
	ProcessTypes []ProcessType `bson:"prc_t,omitempty" json:"processTypes"`
	// RangeGroups are the company's touch range groups (Products → Range groups; ranges.go), which replaced the
	// products' own stock groups on 2026-11-16. RangeMoved: those stock groups were copied into range groups once;
	// RangeMins: with each product's own minimum in its group. ProductGroupsMoved: the products' own groups (grp, the
	// Group wise tab, removed 2026-11-16) were copied once into range groups without a range, nested as their paths.
	RangeGroups        []RangeGroup `bson:"r_grp,omitempty" json:"rangeGroups"`
	RangeMoved         bool         `bson:"r_mv,omitempty" json:"-"`
	RangeMins          bool         `bson:"r_pm,omitempty" json:"-"`
	ProductGroupsMoved bool         `bson:"r_pg,omitempty" json:"-"`
	// RangeNested: a product held by a group and a group inside it was left in the inner one only (nestProducts), once.
	RangeNested bool `bson:"r_nest,omitempty" json:"-"`
	// The owner asked to delete the account: the business is locked and goes for good at DeleteAt (see account.go).
	DeleteAt *time.Time `bson:"del_at,omitempty" json:"-"`
	// Owner is the account a firm belongs to (see firms.go); blank (not stored) on a company registered on its
	// own; the unique business email index covers those only (own: null).
	Owner string `bson:"own,omitempty" json:"-"`
	// Privacy (Settings → Companies; privacy.go). FirmPassword: a firm's own password (bcrypt), with which the account's
	// email signs in straight to it. Private: off every other company's switch, no M-Pin, one device at a time; OnlyDevice:
	// the one device it opens on (blank: any); PrivDevices: the devices that signed in to it lately, newest first.
	FirmPassword string       `bson:"fpw_h,omitempty" json:"-"`
	Private      bool         `bson:"priv,omitempty" json:"private,omitempty"`
	OnlyDevice   string       `bson:"only_dev,omitempty" json:"-"`
	PrivDevices  []PrivDevice `bson:"priv_dev,omitempty" json:"-"`
	// DevMode is which devices a private company opens on (since v1.21): "" any device, one at a time; "selected" the
	// devices in AllowDevices; "this" the one device it was set on (AllowDevices holds it). Before v1.21 OnlyDevice
	// held one chosen device, which reads as selected.
	DevMode        string   `bson:"dev_mode,omitempty" json:"-"`
	AllowDevices   []string `bson:"allow_dev,omitempty" json:"-"`
	BlockedDevices []string `bson:"block_dev,omitempty" json:"-"`
	// Categories are the company's own product categories, in its order (categories.go); CategoryColors maps a category
	// name to its hex color (#rrggbb); CategoriesSet: a list was saved, so an empty one stays empty instead of offering
	// the products' own categories.
	Categories     []string          `bson:"cats,omitempty" json:"-"`
	CategoryColors map[string]string `bson:"cat_clr,omitempty" json:"categoryColors,omitempty"`
	CategoriesSet  bool              `bson:"cats_set,omitempty" json:"-"`
	CategoriesAt   *time.Time        `bson:"cats_at,omitempty" json:"-"`
	// Verified: the AnnexMart badge beside the business's name (annexmart.go), given or taken by the root account on
	// the master console; the root account's own companies carry it always. VerifiedAt: when it was given.
	Verified   bool       `bson:"verified,omitempty" json:"verified,omitempty"`
	VerifiedAt *time.Time `bson:"verified_at,omitempty" json:"-"`
}

// RangeGroup is a named touch range of one metal, such as "Chain 50–60", holding the products chosen for it. Many
// groups may share a range under other names. Its stock is its products' stock lines with a touch in the range, so
// stock bought or added at a touch counts in every group of that product whose range holds it, with nothing stored.
// Low stock is product by product: a product's stock lines in the range, added together, at its minimum or less
// (0: no alert). Its minimum is its own in ProductMins, else MinStockMg, the group's minimum for each product.
// A group may have no range (MaxTouchBps 0): it takes its parent's range, else every touch, which is how a plain
// group such as Chain works, and the only kind a metal without touch has. Parent is the group it sits in ("": top),
// so groups nest: Chain / Rope 50–60.
type RangeGroup struct {
	ID          string           `bson:"id,omitempty" json:"id"`
	Name        string           `bson:"name,omitempty" json:"name"`
	Metal       Metal            `bson:"c,omitempty" json:"metal"`
	Parent      string           `bson:"par,omitempty" json:"parent,omitempty"`
	MinTouchBps int64            `bson:"min_t,omitempty" json:"minTouchBps"`
	MaxTouchBps int64            `bson:"max_t,omitempty" json:"maxTouchBps"`
	MinStockMg  int64            `bson:"min_wt,omitempty" json:"minStockMg"`
	ProductIDs  []string         `bson:"pro_ids,omitempty" json:"productIds"`
	ProductMins map[string]int64 `bson:"p_min,omitempty" json:"productMins,omitempty"`
}

// minOf is a product's minimum in the group: its own, else the group's for each product.
func (g RangeGroup) minOf(productID string) int64 {
	if m, ok := g.ProductMins[productID]; ok {
		return m
	}
	return g.MinStockMg
}

// WorkTemplate is a name the company gives a type of work, such as "Polish" on net weight × rate. Days: how many
// days its works take to come back until the company's own finished works teach better (0: defaultWorkDays; workdue.go).
type WorkTemplate struct {
	ID   string `bson:"id,omitempty" json:"id"`
	Name string `bson:"name,omitempty" json:"name"`
	Type string `bson:"type,omitempty" json:"type"` // one of workTypes
	Days int    `bson:"days,omitempty" json:"days,omitempty"`
}

// ProcessType is one step of making a product the company does, from Annex Enterprise: Wax, Diamond Sitting,
// Filing & Buff… TemplateID optionally links it to the work template that does it (Wax on net weight × rate), and
// RatePaise is its usual rate to the customer and EmployeeRatePaise what the company usually pays the employee
// for it, both in its template's unit (see rateBasis): a gram, a piece, or for a whole step on no template; a
// template on pieces and weight at once (Wax) has its piece rates in PieceRatePaise and EmployeePieceRatePaise.
// A process put on a product copies them, so editing the catalogue leaves products as they are.
type ProcessType struct {
	ID                     string `bson:"id,omitempty" json:"id"`
	Name                   string `bson:"name,omitempty" json:"name"`
	TemplateID             string `bson:"tpl,omitempty" json:"templateId"`
	RatePaise              int64  `bson:"rate,omitempty" json:"ratePaise"`
	RateMilli              int64  `bson:"rate_m,omitempty" json:"rateMilli,omitempty"`
	EmployeeRatePaise      int64  `bson:"e_rate,omitempty" json:"employeeRatePaise"`
	EmployeeRateMilli      int64  `bson:"e_rate_m,omitempty" json:"employeeRateMilli,omitempty"`
	PieceRatePaise         int64  `bson:"p_rate,omitempty" json:"pieceRatePaise,omitempty"`
	PieceRateMilli         int64  `bson:"p_rate_m,omitempty" json:"pieceRateMilli,omitempty"`
	EmployeePieceRatePaise int64  `bson:"e_p_rate,omitempty" json:"employeePieceRatePaise,omitempty"`
	EmployeePieceRateMilli int64  `bson:"e_p_rate_m,omitempty" json:"employeePieceRateMilli,omitempty"`
}

// Process is one step on a product's making, in order. It is pending, in process (a work is linked to it, or it
// was started by hand) or done (finished by hand, or by the work in WorkID). EmployeeIDs are the employees it is
// given to, its group: one step can take several hands, and whoever saves a work linked to it joins them
// (EmployeeID is the one employee of steps saved before groups; see employees). Code is the product's code and the
// step's number: PRD-1A2B3C4D-P3. As Annex Enterprise's jobs, a step can be made for a customer (CustomerID) at the
// customer's rate (RatePaise), or for the company itself (CustomerID "self", selfCustomer); the customer's page
// lists them. EmployeeRatePaise is what the company pays the employee. Rates are in the unit of the step's work
// template (see rateBasis): a gram, a piece (a template on both keeps its piece rates in PieceRatePaise and
// EmpPieceRate), or the whole step on no template. A work linked to the step fills its rate from the employee's;
// what the customer pays is the customer's rate × what the step's works did, less their amounts the company's profit.
type Process struct {
	ID                string     `bson:"id,omitempty" json:"id"`
	Code              string     `bson:"code,omitempty" json:"code"`
	ProcessName       string     `bson:"prc_name,omitempty" json:"processName,omitempty"`
	Name              string     `bson:"name,omitempty" json:"name"`
	TemplateID        string     `bson:"tpl,omitempty" json:"templateId,omitempty"`
	CustomerID        string     `bson:"cus_id,omitempty" json:"customerId,omitempty"`
	RatePaise         int64      `bson:"rate,omitempty" json:"ratePaise,omitempty"`
	RateMilli         int64      `bson:"rate_m,omitempty" json:"rateMilli,omitempty"`
	PieceRate         int64      `bson:"p_rate,omitempty" json:"pieceRatePaise,omitempty"`
	PieceRateMilli    int64      `bson:"p_rate_m,omitempty" json:"pieceRateMilli,omitempty"`
	Status            string     `bson:"status,omitempty" json:"status"`
	EmployeeID        string     `bson:"emp_id,omitempty" json:"employeeId,omitempty"`
	EmployeeIDs       []string   `bson:"emp_ids,omitempty" json:"employeeIds,omitempty"`
	EmpRate           int64      `bson:"e_rate,omitempty" json:"employeeRatePaise,omitempty"`
	EmpRateMilli      int64      `bson:"e_rate_m,omitempty" json:"employeeRateMilli,omitempty"`
	EmpPieceRate      int64      `bson:"e_p_rate,omitempty" json:"employeePieceRatePaise,omitempty"`
	EmpPieceRateMilli int64      `bson:"e_p_rate_m,omitempty" json:"employeePieceRateMilli,omitempty"`
	WorkID            string     `bson:"w_id,omitempty" json:"workId,omitempty"`
	CreatedAt         time.Time  `bson:"c_at,omitempty" json:"createdAt,omitzero"`
	CompletedAt       *time.Time `bson:"done_at,omitempty" json:"completedAt,omitzero"`
}

// MetalSetting is one metal the company works in and how its weights show: Gold and Silver until the
// company removes them (a metal can go only while nothing holds it); precious or imitation metals (Brass)
// can be added. An imitation metal has no touch: no fine, no stock per touch, no stock groups, and its stock
// and racks hold weight and pieces. Unit g or kg and Decimals 0–3 are display only: weights are always
// stored in milligrams and typed in grams.
type MetalSetting struct {
	Name     string `bson:"name,omitempty" json:"name"`
	Type     string `bson:"type,omitempty" json:"type"` // precious or imitation
	Unit     string `bson:"unit,omitempty" json:"unit"`
	Decimals int    `bson:"w_dec,omitempty" json:"decimals"`
	// Qty is how an imitation metal (General) is counted on bills: blank by weight (in Unit), "pcs" by pieces, so its
	// bill lines take pieces and a rate per piece and no weight. A precious metal is always weighed.
	Qty string `bson:"qty,omitempty" json:"qty,omitempty"`
	// The metal's default rates (₹ a gram) and wastages, for Statistics' profit where a product has none of its own.
	SaleRatePaise      int64 `bson:"s_rate,omitempty" json:"saleRatePaise,omitempty"`
	PurchaseRatePaise  int64 `bson:"p_rate,omitempty" json:"purchaseRatePaise,omitempty"`
	SaleWastageBps     int64 `bson:"s_wst,omitempty" json:"saleWastageBps,omitempty"`
	PurchaseWastageBps int64 `bson:"p_wst,omitempty" json:"purchaseWastageBps,omitempty"`
}

// Settings: the metal the app opens in (OneMetal: the company works only in it, so there is no
// Gold | Silver switch), how many decimals weights show, the low stock and low rack emails (MailTo blank: the business email),
// RackClear: a rack line of RackClearMg or less, unused for RackClearAfter months or days, comes off its rack (see clearRacks),
// RackLowMg: the weight a rack counts as low at unless its own MinStockMg says otherwise (0: no alert),
// and AES: both directions are on until turned off, so settings saved before AES need no change.
type Settings struct {
	Metal          Metal    `bson:"c,omitempty" json:"metal"`
	OneMetal       bool     `bson:"one_c,omitempty" json:"oneMetal"`
	WeightDecimals int      `bson:"w_dec,omitempty" json:"weightDecimals"`
	LowStockMail   bool     `bson:"low_ml,omitempty" json:"lowStockMail"`
	MailTo         []string `bson:"ml_to,omitempty" json:"mailTo"`
	RackClear      bool     `bson:"rc_on,omitempty" json:"rackClear"`
	RackClearMg    int64    `bson:"rc_wt,omitempty" json:"rackClearMg"`
	RackClearAfter int      `bson:"rc_n,omitempty" json:"rackClearAfter"`
	RackClearUnit  string   `bson:"rc_u,omitempty" json:"rackClearUnit"` // months or days
	// Product auto-remove: the stats service's productclear.rs reads and runs it; kept here so a company saved by this
	// API keeps it.
	ProductClear      bool   `bson:"pc_on,omitempty" json:"productClear"`
	ProductClearMg    int64  `bson:"pc_wt,omitempty" json:"productClearMg"`
	ProductClearAfter int    `bson:"pc_n,omitempty" json:"productClearAfter"`
	ProductClearUnit  string `bson:"pc_u,omitempty" json:"productClearUnit"`
	RackLowMg         int64  `bson:"rl_wt,omitempty" json:"rackLowMg"`
	AESSendOff        bool   `bson:"aes_s_off,omitempty" json:"aesSendOff"`
	AESReceiveOff     bool   `bson:"aes_r_off,omitempty" json:"aesReceiveOff"`
	// Metals: every metal and its weight settings, in the company's order; none saved yet is Gold and Silver (see metalsOf).
	Metals []MetalSetting `bson:"metals,omitempty" json:"metals"`
	// The working month and day a new employee cost estimate starts with (see empcost.go): days in a month and minutes
	// in a day; 0 is 26 days and 8 hours.
	WorkDays    int `bson:"e_days,omitempty" json:"workDays"`
	WorkMinutes int `bson:"e_mins,omitempty" json:"workMinutes"`
	// Customer dues (Settings → Notifications; customerdues.go): with DueAlert on, a customer who still owes at least
	// DueMinPaise and DueMinFineMg (0: any) in a metal, and whose last payment in it (with none yet, its first bill there)
	// is more than DueDays old, gives a notification (and with DueMail an email to the notification addresses), again
	// every DueDays while it lasts.
	DueAlert     bool  `bson:"due_on,omitempty" json:"dueAlert"`
	DueDays      int   `bson:"due_d,omitempty" json:"dueDays"`
	DueMinPaise  int64 `bson:"due_amt,omitempty" json:"dueMinPaise"`
	DueMinFineMg int64 `bson:"due_fine,omitempty" json:"dueMinFineMg"`
	DueMail      bool  `bson:"due_ml,omitempty" json:"dueMail"`
	// RetailNoTax: a new retail bill starts Without tax (Settings → Metal and weights → Retail bills); each bill can
	// still choose. AESAccept is how an invoice received on AES is accepted (aes.go): "" with a click, "sign" with
	// a signature (the person's own saved one, or drawn on the pad there and then).
	RetailNoTax bool   `bson:"rt_ntx,omitempty" json:"retailNoTax"`
	AESAccept   string `bson:"aes_acc,omitempty" json:"aesAccept"`
	// GST is the company's GST setup (Settings → GST; industry.go); nil: its industry's, registered.
	GST *GSTSetup `bson:"gst,omitempty" json:"gst,omitempty"`
}

// GSTSetup is how the business charges GST. Scheme: "" registered (regular), "composition" (a bill of supply, no
// tax charged) or "none" (not registered: no tax charged). TaxBps and HSN: what a new product starts with.
// PriceSlab: products taxed by price take its low or high slab by the value of one piece (clothing, footwear).
// ITC: a restaurant or caterer takes input tax credit, so its services are 18%, not 5% (it sets the usual slab).
type GSTSetup struct {
	Scheme    string     `bson:"scheme,omitempty" json:"scheme"`
	TaxBps    int64      `bson:"tax,omitempty" json:"taxBps"`
	HSN       string     `bson:"hsn,omitempty" json:"hsn"`
	PriceSlab *PriceSlab `bson:"slab,omitempty" json:"priceSlab,omitempty"`
	ITC       bool       `bson:"itc,omitempty" json:"itc,omitempty"`
}

// PriceSlab: a piece worth up to LimitPaise (before tax) is taxed LowBps, above it HighBps.
type PriceSlab struct {
	LimitPaise int64 `bson:"lim" json:"limitPaise"`
	LowBps     int64 `bson:"low" json:"lowBps"`
	HighBps    int64 `bson:"high" json:"highBps"`
}

// PrintSettings: page size, which way the sheet lies, how many copies share one sheet, which copies print (Original,
// Duplicate, Triplicate), which business, party and document details show, the business's logo and the authorised
// signature (uploaded, or drawn on the signature pad and stored as an image).
type PrintSettings struct {
	PageSize string `bson:"size,omitempty" json:"pageSize"`
	// Orientation: "landscape", or blank for portrait. Two copies on one sheet lie side by side, so PerPage 2 is always
	// landscape (updatePrint sets it).
	Orientation string   `bson:"orient,omitempty" json:"orientation"`
	PerPage     int      `bson:"per_pg,omitempty" json:"perPage"`
	Copies      []string `bson:"copies,omitempty" json:"copies"`
	Show        []string `bson:"show" json:"show"`                    // stored even when empty: nothing ticked is a choice, unlike no choice yet
	SignImage   string   `bson:"sign_img,omitempty" json:"signImage"` // an uploaded image's ID, or none for a blank line
	SignLabel   string   `bson:"sign_l,omitempty" json:"signLabel"`
	// LogoImage: where the logo was kept before v1.15, when it moved to the business details (Company.Logo); read once
	// by moveLogos, never written again.
	LogoImage string `bson:"logo,omitempty" json:"logoImage,omitempty"`
	// How printouts look: the colour of the title, rules and table heads (printAccents; blank: black), the text size
	// (textSizes: xsmall, small, blank for normal, large, xlarge, xxlarge) and the page margins (narrow, normal or wide).
	Accent   string `bson:"accent,omitempty" json:"accent"`
	TextSize string `bson:"txt,omitempty" json:"textSize"`
	Margin   string `bson:"mrg,omitempty" json:"margin"`
	// Bills, estimates and orders: terms and conditions under the totals (the bank account and UPI ID they carry are
	// business details: Company.Bank, Company.UPI). Footer: a line at the foot of every page, such as a thank-you.
	Terms  string `bson:"terms,omitempty" json:"terms"`
	Footer string `bson:"foot,omitempty" json:"footer"`
	// Statement: the sheet of customer, employee and metal statements, apart from the bills' sheet above. None (or
	// blank fields) is A4 portrait, normal margins, one a page. A save without it keeps the one stored.
	Statement *StatementPrint `bson:"stmt,omitempty" json:"statement,omitempty"`
	// Pages: each print page's own settings (printpages.go: invoices with and without tax, statements, works…),
	// over these. A save without it keeps the pages stored (AnnexOne Desktop's Print settings page).
	Pages map[string]*PagePrint `bson:"pages,omitempty" json:"pages,omitempty"`
}

// StatementPrint is how statements lie on the page: size, orientation ("landscape" or blank for portrait), margins
// (narrow, wide or blank), 1 or 2 copies a sheet (two are always landscape) and the text size: one of textSizes or
// "normal", blank being the size invoices print at.
type StatementPrint struct {
	PageSize    string `bson:"size,omitempty" json:"pageSize"`
	Orientation string `bson:"orient,omitempty" json:"orientation"`
	Margin      string `bson:"mrg,omitempty" json:"margin"`
	PerPage     int    `bson:"per_pg,omitempty" json:"perPage"`
	TextSize    string `bson:"txt,omitempty" json:"textSize,omitempty"`
}

// PrintRoutes says where Instant Print sends each kind of document: AnnexOne Desktop on the company's printing
// computer prints it at once. Print always opens the browser's print dialog. Documents go as the very PDF the web app
// builds; product tags and barcodes print with the two built-in label layouts (printing.go).
type PrintRoutes struct {
	Invoice   PrintRoute `bson:"inv,omitempty" json:"invoice"`   // invoices, retail bills, estimates, orders and every other document
	Payment   PrintRoute `bson:"pay,omitempty" json:"payment"`   // payment receipts
	Statement PrintRoute `bson:"stm,omitempty" json:"statement"` // customer and employee statements
	Label     PrintRoute `bson:"lbl,omitempty" json:"label"`     // product tags and barcodes, rack labels
}

// PrintRoute is one kind of document's computer (blank: the company's default printing computer) and its printer
// (blank: that computer's default).
type PrintRoute struct {
	DeviceID string `bson:"dev,omitempty" json:"deviceId"`
	Printer  string `bson:"printer,omitempty" json:"printer"`
}

// BankDetails is the account a business is paid into, as printed on its bills.
// LogoFit frames the logo on printouts. Size is the box's height in mm on A4 (10–30; 0: 20). Shape is the box: "" the
// image's own shape (up to 1.7 times as wide as high), "square", or "wide" (1.7 : 1). Zoom (1–4) enlarges the image in the
// box; X and Y (0–1) say which part shows: 0 the left or top edge, 0.5 the middle, 1 the right or bottom edge.
type LogoFit struct {
	Size  float64 `bson:"size,omitempty" json:"size,omitempty"`
	Shape string  `bson:"shape,omitempty" json:"shape,omitempty"`
	Zoom  float64 `bson:"zoom,omitempty" json:"zoom,omitempty"`
	X     float64 `bson:"x" json:"x"`
	Y     float64 `bson:"y" json:"y"`
}

type BankDetails struct {
	Name    string `bson:"name,omitempty" json:"name"`       // the bank
	Holder  string `bson:"holder,omitempty" json:"holder"`   // the account's name
	Account string `bson:"account,omitempty" json:"account"` // its number
	IFSC    string `bson:"ifsc,omitempty" json:"ifsc"`
	Branch  string `bson:"branch,omitempty" json:"branch"`
}
type User struct {
	ID       string `bson:"_id,omitempty" json:"id"`
	TenantID string `bson:"tid,omitempty" json:"-"`
	Name     string `bson:"name,omitempty" json:"name"`
	Email    string `bson:"email,omitempty" json:"email"`
	Username string `bson:"uname,omitempty" json:"username"` // required to register; signs in like the email, and stays with one account for good
	// Signature is the person's own saved signature (an uploaded image's ID, Settings → Your account): accepting an
	// AES invoice with a signature uses it, or one drawn on the pad there and then.
	Signature    string    `bson:"sign,omitempty" json:"signature,omitempty"`
	PasswordHash string    `bson:"pwd_h,omitempty" json:"-"`
	Role         string    `bson:"role,omitempty" json:"role"`
	Active       bool      `bson:"active,omitempty" json:"active"`
	CreatedAt    time.Time `bson:"c_at,omitempty" json:"-"`
	MainDevice   string    `bson:"main_dev,omitempty" json:"-"` // hash of the device cookie of the browser that signs out the others
	// Root: the one root account of the whole server, for its whole life (see claimRoot). It alone uses backups.
	Root bool `bson:"root,omitempty" json:"root,omitempty"`
	// AIFull: root let this person use every model of AI insights (root.go aiAccess); without it, and not root, the
	// page is Statistics with Demand and Customers (fullAI).
	AIFull bool `bson:"ai_full,omitempty" json:"aiFull,omitempty"`
	// LiveRate: root let this person see live rates (MCX and live bullion feeds, root.go liveRateAccess); root always sees them.
	LiveRate bool `bson:"live_rate,omitempty" json:"liveRate,omitempty"`
	// StorageMB: custom storage limit in MB set by root (-1: unlimited, 0: use plan or default 200 MB).
	StorageMB int `bson:"st_mb,omitempty" json:"storageMb,omitempty"`
	// Firms: the other companies an owner's account runs besides TenantID, up to maxFirms in all (see firms.go).
	Firms []string `bson:"firms,omitempty" json:"-"`
	// LastFirm: the company the account worked in last; signing in again starts there when it opens (see firms.go).
	LastFirm string `bson:"last_tid,omitempty" json:"-"`
	// When the person asked to delete their account, it is locked and goes for good at DeleteAt (see account.go).
	DeleteAt *time.Time `bson:"del_at,omitempty" json:"-"`
	// Suspended: the root account stopped this owner's account, every company and the whole team (root.go, plans.go).
	Suspended *Suspension `bson:"susp,omitempty" json:"-"`
}

// Session is one sign-in, kept in Redis. Device is the hash of the browser's device cookie; Agent, IP,
// At and Seen let the person tell their devices apart. Sessions from before devices have none of them.
type Session struct {
	UserID   string    `json:"userId"`
	TenantID string    `json:"tenantId"`
	CSRF     string    `json:"csrf"`
	Device   string    `json:"device,omitempty"`
	Agent    string    `json:"agent,omitempty"`
	IP       string    `json:"ip,omitempty"`
	At       time.Time `json:"at"`
	Seen     time.Time `json:"seen"`
	// Home: this sign-in proved the account itself, with its password or the registered company's M-Pin (firms.go).
	Home bool `json:"home,omitempty"`
	// Master: signed in on the master console's address (master.go); such a session opens nothing else.
	Master bool `json:"master,omitempty"`
}

// Metal is "Gold", "Silver" or a metal the company added (Settings.Metals) in the API. Gold and Silver are
// stored short, as c: "G" or "S"; an added metal by its name, which is at least 2 characters.
// Products, racks, invoices, estimates, orders, payments and metal stock belong to one metal (the
// commodity chosen in the app's header); customers, expenses, employees and their work to none, though a
// customer's amount and fine are kept per metal.
type Metal string

func (m Metal) MarshalBSONValue() (byte, []byte, error) {
	s := string(m)
	if code, ok := map[Metal]string{"Gold": "G", "Silver": "S"}[m]; ok {
		s = code
	}
	t, b, err := bson.MarshalValue(s)
	return byte(t), b, err
}
func (m *Metal) UnmarshalBSONValue(t byte, b []byte) error {
	var s string
	if bson.Type(t) != bson.TypeNull {
		if err := bson.UnmarshalValue(bson.Type(t), b, &s); err != nil {
			return err
		}
	}
	*m = Metal(s)
	if name, ok := map[string]Metal{"G": "Gold", "S": "Silver"}[s]; ok {
		*m = name
	}
	return nil
}

// metalBSON is how a metal is stored, for filters written by hand.
func metalBSON(m Metal) string {
	if code, ok := map[Metal]string{"Gold": "G", "Silver": "S"}[m]; ok {
		return code
	}
	return string(m)
}

// fineField is where a fine balance of one metal is stored: prefix "cl_" or "op_" on parties
// (cl_fg, cl_fs, cl_fx.Brass), "" on the company (fg, fs, fx.Brass).
func fineField(prefix string, m Metal) string {
	switch m {
	case "Gold":
		return prefix + "fg"
	case "Silver":
		return prefix + "fs"
	}
	return prefix + "fx." + string(m)
}

// closingFine and openingFine read a party's fine in one metal; addClosingFine moves it.
func (r Record) closingFine(m Metal) int64 {
	switch m {
	case "Gold":
		return r.ClosingFineGoldMg
	case "Silver":
		return r.ClosingFineSilverMg
	}
	return r.ClosingFine[string(m)]
}

// closingAmount is a customer's amount in one metal; addClosingAmount moves it.
func (r Record) closingAmount(m Metal) int64 { return r.ClosingAmounts[string(m)] }
func (r *Record) addClosingAmount(m Metal, paise int64) {
	r.ClosingAmounts = maps.Clone(r.ClosingAmounts)
	if r.ClosingAmounts == nil {
		r.ClosingAmounts = map[string]int64{}
	}
	r.ClosingAmounts[string(m)] += paise
}

// nonZero drops a map's zero entries, so a metal nothing is owed in holds no key.
func nonZero(by map[string]int64) map[string]int64 {
	out := map[string]int64{}
	for k, v := range by {
		if v != 0 {
			out[k] = v
		}
	}
	if len(out) == 0 {
		return nil
	}
	return out
}

// sumAmounts is every metal's amount together: a customer's OpeningPaise and ClosingPaise.
func sumAmounts(by map[string]int64) int64 {
	var sum int64
	for _, v := range by {
		sum += v
	}
	return sum
}
func (r Record) openingFine(m Metal) int64 {
	switch m {
	case "Gold":
		return r.OpeningFineGoldMg
	case "Silver":
		return r.OpeningFineSilverMg
	}
	return r.OpeningFine[string(m)]
}
func (r *Record) addClosingFine(m Metal, mg int64) {
	switch m {
	case "Gold":
		r.ClosingFineGoldMg += mg
	case "Silver":
		r.ClosingFineSilverMg += mg
	default:
		r.ClosingFine = maps.Clone(r.ClosingFine)
		if r.ClosingFine == nil {
			r.ClosingFine = map[string]int64{}
		}
		r.ClosingFine[string(m)] += mg
	}
}

// Bag is a number of bags of one bag (packing) weight on a line.
type Bag struct {
	Count       int64 `bson:"cnt,omitempty" json:"count"`
	BagWeightMg int64 `bson:"bag_wt,omitempty" json:"bagWeightMg"`
}

// Line is a weight-based line. Bag count and bag weight are the totals of its bags.
// net = weight − bag weight; fine = net × (touch + wastage);
// amount = net × labour rate per kg, or pieces × rate per piece when RateType is "piece".
// The bills below are in rupees, so they carry no fine. RateType "qty" (With Tax bills): amount = net ×
// rate per gram, with the line's own HSN and GST. RateType "retail": rate of the quantity per gram =
// FineRatePaise × (touch + wastage), and amount = net × that rate + net × RatePaise (labour per gram).
type Line struct {
	ProductID   string `bson:"pro_id,omitempty" json:"productId"`
	Description string `bson:"desc,omitempty" json:"description"` // the product's name, stored for non-database products and read by withNames
	HSN         string `bson:"hsn,omitempty" json:"hsn"`
	Metal       Metal  `bson:"c,omitempty" json:"metal"`
	TouchBps    int64  `bson:"touch,omitempty" json:"touchBps"`
	WeightMg    int64  `bson:"wt,omitempty" json:"weightMg"`
	Bags        []Bag  `bson:"bags,omitempty" json:"bags"`
	BagCount    int64  `bson:"bag_c,omitempty" json:"bagCount"`
	BagWeightMg int64  `bson:"bag_wt,omitempty" json:"bagWeightMg"`
	NetWeightMg int64  `bson:"net,omitempty" json:"netWeightMg"`
	WastageBps  int64  `bson:"wst,omitempty" json:"wastageBps"`
	FineMg      int64  `bson:"fine,omitempty" json:"fineMg"`
	RateType    string `bson:"rate_t,omitempty" json:"rateType"`
	Pieces      int64  `bson:"pcs,omitempty" json:"pieces"`
	RatePaise   int64  `bson:"rate,omitempty" json:"ratePaise"`
	RateMilli   int64  `bson:"rate_m,omitempty" json:"rateMilli,omitempty"`
	TaxBps      int64  `bson:"tax,omitempty" json:"taxBps"`
	AmountPaise int64  `bson:"amt,omitempty" json:"amountPaise"`
	TaxPaise    int64  `bson:"tax_amt,omitempty" json:"taxPaise"`
	// Optional rack: issuing takes the net weight off it (stock out) or stores it there (stock in).
	RackID   string `bson:"rac_id,omitempty" json:"rackId"`
	RackName string `bson:"-" json:"rackName"` // read by withNames, never stored
	// The touch the stock moves at when it differs from the billed touch: bought at 50, stored at 50.50; sold at 51, taken from 50.50.
	StockTouchBps int64 `bson:"s_touch,omitempty" json:"stockTouchBps,omitempty"`
	FineRatePaise int64 `bson:"f_rate,omitempty" json:"fineRatePaise,omitempty"` // retail lines: the current fine rate per gram
	FineRateMilli int64 `bson:"f_rate_m,omitempty" json:"fineRateMilli,omitempty"`
	// Retail lines: how RatePaise counts: "" labour a gram on the metal's value, "pc" labour a piece on it, "fixed" a
	// fixed price a piece with no metal value (retailprice.go).
	RetailUnit    string `bson:"r_u,omitempty" json:"retailUnit,omitempty"`
	DiscountPaise int64  `bson:"disc,omitempty" json:"discountPaise,omitempty"` // this line's share of the bill's discount; tax falls on what is left
	// Orders only: the name the party reads for the product (blank: the product's own) and a comment for them, such as
	// "plain finish, 18 inch", both printed on the order and its slip.
	Label string `bson:"lbl,omitempty" json:"label,omitempty"`
	Note  string `bson:"note,omitempty" json:"note,omitempty"`
	// Orders only, precious metals: the touch range asked for, TouchBps up to TouchToBps (0: TouchBps exactly). Fine and amount
	// go by TouchBps, the low end.
	TouchToBps int64 `bson:"t_to,omitempty" json:"touchToBps,omitempty"`
	// Orders only: the low stock rows the line was ordered for, range group ids or "own" (the product's own minimum), so the
	// low stock tab tags only those rows Ordered; empty for a line made in the order form, tagged wherever its touch fits.
	LowFor []string `bson:"low,omitempty" json:"lowFor,omitempty"`
	// Tag: the ID of the product label the line was scanned from (Generate barcodes, scan.ts labelCode *N), so one
	// label goes on a document once; blank for lines typed or picked. Tags holds multiple picked labels; RangeID and
	// RangeRemoveCount record manual barcode removal by weight range when the piece was not scanned.
	Tag              string   `bson:"tag,omitempty" json:"tag,omitempty"`
	Tags             []string `bson:"tags,omitempty" json:"tags,omitempty"`
	RangeID          string   `bson:"rng_id,omitempty" json:"rangeId,omitempty"`
	RangeRemoveCount int64    `bson:"rng_rm,omitempty" json:"rangeRemoveCount,omitempty"`
}

// orderTouch is the touch an order line asks for: the middle of its range, or its stock touch.
func (l Line) orderTouch() int64 {
	if l.TouchToBps > 0 && l.StockTouchBps == 0 {
		return (l.TouchBps + l.TouchToBps) / 2
	}
	return l.stockTouch()
}

// stockTouch is the touch a line moves stock at.
func (l Line) stockTouch() int64 {
	if l.StockTouchBps > 0 {
		return l.StockTouchBps
	}
	return l.TouchBps
}

// PayPart is one row of a payment: cash (amount and method), fine metal (fine), or a fine cut, which
// settles fine at a rate per gram: amount = fine × rate. A fine or fine cut row may give the metal's
// weight and touch (purity), and then its fine is weight × touch.
type PayPart struct {
	Mode        string `bson:"mode,omitempty" json:"mode"` // cash, fine or cut
	AmountPaise int64  `bson:"amt,omitempty" json:"amountPaise"`
	Method      string `bson:"method,omitempty" json:"method"`
	FineMg      int64  `bson:"fine,omitempty" json:"fineMg"`
	RatePaise   int64  `bson:"rate,omitempty" json:"ratePaise"`
	RateMilli   int64  `bson:"rate_m,omitempty" json:"rateMilli,omitempty"`
	// RateKgPaise is a fine cut's rate a kg, sent in place of RatePaise when the metal is weighed in kg: a kg's rate in rupees
	// is not always a whole number of paise a gram. RatePaise then holds it a gram, rounded, for what reads a gram's rate.
	RateKgPaise int64 `bson:"rate_kg,omitempty" json:"rateKgPaise,omitempty"`
	WeightMg    int64 `bson:"wt,omitempty" json:"weightMg,omitempty"`
	TouchBps    int64 `bson:"touch,omitempty" json:"touchBps,omitempty"`
}

// NoteCount is how many notes or coins of one value the cash counter holds; "other" cash is one row of its amount.
type NoteCount struct {
	ValuePaise int64 `bson:"v,omitempty" json:"valuePaise"`
	Count      int64 `bson:"n,omitempty" json:"count"`
}

// PartyBalance is the party's closing amount and fine (in the document's metal) just before and
// after an invoice was issued or a payment posted.
type PartyBalance struct {
	BeforePaise  int64     `bson:"b_amt,omitempty" json:"beforePaise"`
	BeforeFineMg int64     `bson:"b_fine,omitempty" json:"beforeFineMg"`
	AfterPaise   int64     `bson:"a_amt,omitempty" json:"afterPaise"`
	AfterFineMg  int64     `bson:"a_fine,omitempty" json:"afterFineMg"`
	At           time.Time `bson:"at,omitempty" json:"at,omitzero"`
}
type Comment struct {
	ID   string    `bson:"id,omitempty" json:"id"`
	Text string    `bson:"text,omitempty" json:"text"`
	By   string    `bson:"by,omitempty" json:"by"`
	At   time.Time `bson:"at,omitempty" json:"at"`
}

// Stock is the weight a product holds at one touch (purity), in hundredths of a percent.
// AddedAt is when weight last came in; bills suggest the latest touch first. An imitation metal's
// product has one line, at touch 0, holding weight and Pieces; precious metals hold no pieces.
type Stock struct {
	TouchBps int64     `bson:"touch" json:"touchBps"`
	WeightMg int64     `bson:"wt,omitempty" json:"weightMg"`
	Pieces   int64     `bson:"pcs,omitempty" json:"pieces,omitempty"`
	AddedAt  time.Time `bson:"at,omitempty" json:"addedAt,omitzero"`
}

// StockGroup was a product's own touch range with a minimum weight, until range groups replaced it on 2026-11-16.
// Products keep what they had (st_grp, never sent to the app): rangeGroupsFromStock copied it into range groups.
type StockGroup struct {
	ID          string `bson:"id,omitempty" json:"id"`
	Name        string `bson:"name,omitempty" json:"name"`
	MinTouchBps int64  `bson:"min_t,omitempty" json:"minTouchBps"`
	MaxTouchBps int64  `bson:"max_t,omitempty" json:"maxTouchBps"`
	MinStockMg  int64  `bson:"min_wt,omitempty" json:"minStockMg"`
}

// WeightRange is an informational bracket on a product (such as 0–5 g) used to group generated barcode pieces.
// Depending on Record.RangeType, each entry is either one weight range holding multiple sizes ("weight_to_sizes")
// or one size holding a weight or weight range ("size_to_weights"). It never affects pricing or billing.
type WeightRange struct {
	ID    string   `bson:"id,omitempty" json:"id"`
	Name  string   `bson:"name,omitempty" json:"name,omitempty"`
	MinMg int64    `bson:"min_wt,omitempty" json:"minMg"`
	MaxMg int64    `bson:"max_wt,omitempty" json:"maxMg"`
	Size  string   `bson:"size,omitempty" json:"size,omitempty"`
	Sizes []string `bson:"sizes,omitempty" json:"sizes,omitempty"`
}

// RackItem is product weight at one touch kept on a rack; on an imitation metal's rack, weight and
// pieces at touch 0.
type RackItem struct {
	ProductID   string `bson:"pro_id,omitempty" json:"productId"`
	ProductName string `bson:"-" json:"productName"` // read by withNames, never stored
	TouchBps    int64  `bson:"touch" json:"touchBps"`
	WeightMg    int64  `bson:"wt,omitempty" json:"weightMg"`
	Pieces      int64  `bson:"pcs,omitempty" json:"pieces,omitempty"`
	// AddedAt is when weight last came onto the rack; UsedAt when its weight last changed either way.
	AddedAt time.Time `bson:"at,omitempty" json:"-"`
	UsedAt  time.Time `bson:"u_at,omitempty" json:"-"`
}
type Record struct {
	ID           string   `bson:"_id,omitempty" json:"id"`
	TenantID     string   `bson:"tid,omitempty" json:"-"`
	Kind         string   `bson:"-" json:"kind"` // the collection it lives in (see store.go), so never stored
	Code         string   `bson:"code,omitempty" json:"code,omitempty"`
	Name         string   `bson:"name,omitempty" json:"name,omitempty"`
	BusinessName string   `bson:"bus_n,omitempty" json:"businessName,omitempty"`
	Email        string   `bson:"email,omitempty" json:"email,omitempty"`
	Phones       []string `bson:"phones,omitempty" json:"phones,omitempty"`
	// PhoneKeys: each phone's last ten digits, written with the record (phonekeys.go), so a number is found by an index.
	PhoneKeys []string `bson:"phk,omitempty" json:"-"`
	Address   string   `bson:"addr,omitempty" json:"address,omitempty"`
	City      string   `bson:"city,omitempty" json:"city,omitempty"`
	State     string   `bson:"state,omitempty" json:"state,omitempty"` // customers: decides CGST + SGST or IGST (see interState)
	GSTIN     string   `bson:"gstin,omitempty" json:"gstin,omitempty"`
	Username  string   `bson:"uname,omitempty" json:"username,omitempty"` // customers: their AnnexOne username; it or their GSTIN sends them their invoices (see aes.go)
	// Customers: the company the seller confirmed holds their GSTIN rightly, and the one it turned down.
	AESOk string `bson:"aes_ok,omitempty" json:"aesOk,omitempty"`
	// Customers: who they are to the business: "customer" (buys from it), "vendor" (sells to it) or "both"; blank is both,
	// as for customers saved before. Sales pick customers and both, purchases vendors and both.
	PartyType           string `bson:"p_type,omitempty" json:"partyType,omitempty"`
	AESNo               string `bson:"aes_no,omitempty" json:"aesNo,omitempty"`
	OpeningFineGoldMg   int64  `bson:"op_fg,omitempty" json:"openingFineGoldMg,omitempty"`
	OpeningFineSilverMg int64  `bson:"op_fs,omitempty" json:"openingFineSilverMg,omitempty"`
	OpeningPaise        int64  `bson:"op_amt,omitempty" json:"openingPaise,omitempty"`
	CreditLimitPaise    int64  `bson:"cr_lim,omitempty" json:"creditLimitPaise,omitempty"`
	DebitLimitPaise     int64  `bson:"dr_lim,omitempty" json:"debitLimitPaise,omitempty"`
	// Customers: the fine they may owe you (credit) and the fine you may hold for them (debit), by metal name, as each
	// metal keeps its own fine; a metal without one has no limit. Like the amount limits, they warn and never refuse.
	CreditFineMg map[string]int64 `bson:"cr_fine,omitempty" json:"creditFineMg,omitempty"`
	DebitFineMg  map[string]int64 `bson:"dr_fine,omitempty" json:"debitFineMg,omitempty"`
	// Closing balances start at the opening ones and move as invoices issue and payments post.
	ClosingPaise        int64  `bson:"cl_amt,omitempty" json:"closingPaise,omitempty"`
	ClosingFineGoldMg   int64  `bson:"cl_fg,omitempty" json:"closingFineGoldMg,omitempty"`
	ClosingFineSilverMg int64  `bson:"cl_fs,omitempty" json:"closingFineSilverMg,omitempty"`
	Category            string `bson:"cat,omitempty" json:"category,omitempty"`
	Group               string `bson:"grp,omitempty" json:"group,omitempty"` // products and racks: a product group such as Chain, or a rack group; those sharing the name form it. "Shop / Front Counter" is a group inside a group (see groupPath)
	Metal               Metal  `bson:"c,omitempty" json:"metal,omitempty"`
	// Customers: the metals they show in, each a book of its own. One is made in a metal and joins another only
	// when a document of that metal is made for them (see partyIn), so a new metal starts with no customers.
	Metals             []Metal  `bson:"cs,omitempty" json:"metals,omitempty"`
	Purity             string   `bson:"purity,omitempty" json:"purity,omitempty"`
	HSN                string   `bson:"hsn,omitempty" json:"hsn,omitempty"`
	QRCode             string   `bson:"qr,omitempty" json:"qrCode,omitempty"`
	Images             []string `bson:"imgs,omitempty" json:"images,omitempty"`
	SaleRatePaise      int64    `bson:"s_rate,omitempty" json:"saleRatePaise,omitempty"`
	PurchaseRatePaise  int64    `bson:"p_rate,omitempty" json:"purchaseRatePaise,omitempty"`
	SaleWastageBps     int64    `bson:"s_wst,omitempty" json:"saleWastageBps,omitempty"`
	PurchaseWastageBps int64    `bson:"p_wst,omitempty" json:"purchaseWastageBps,omitempty"`
	// Products: the rates and wastages Statistics (AI insights) counts profit with, saved there. They are for that
	// count alone: the product's own rates and wastages above, and what bills fill in, never change with them.
	// Blank: the product's own, else the metal's default (MetalSetting).
	ProfitSaleRatePaise      int64        `bson:"pf_s_rate,omitempty" json:"profitSaleRatePaise,omitempty"`
	ProfitPurchaseRatePaise  int64        `bson:"pf_p_rate,omitempty" json:"profitPurchaseRatePaise,omitempty"`
	ProfitSaleWastageBps     int64        `bson:"pf_s_wst,omitempty" json:"profitSaleWastageBps,omitempty"`
	ProfitPurchaseWastageBps int64        `bson:"pf_p_wst,omitempty" json:"profitPurchaseWastageBps,omitempty"`
	MinStockMg               int64        `bson:"min_wt,omitempty" json:"minStockMg,omitempty"`
	Stocks                   []Stock      `bson:"stk,omitempty" json:"stocks,omitempty"`
	StockGroups              []StockGroup `bson:"st_grp,omitempty" json:"-"` // kept as stored; see StockGroup
	RackItems                []RackItem   `bson:"r_items,omitempty" json:"rackItems,omitempty"`
	// Products: how they show on shopping links and on the AnnexOne Shop (sell.go).
	Sell *ProductSell `bson:"sell,omitempty" json:"sell,omitempty"`
	// Products: how they sell on retail bills (retailprice.go): wastage and rate, by the gram, by the piece or a fixed
	// price a piece, and variants of their own. A retail line picks it (or a variant) to start with.
	Retail *RetailPrice `bson:"rtl,omitempty" json:"retail,omitempty"`
	// Products: shown on the business's AnnexMart profile, Products tab (annexmart.go).
	OnProfile bool `bson:"on_prof,omitempty" json:"onProfile,omitempty"`
	// Racks: what the rack counts (weight, piece or both; blank: weight, and pieces too on an imitation metal), and
	// whether it is a box, sold whole by scanning it on a bill and removed when a sale empties it (SoldIn: that
	// bill; reversing it brings the box back). See boxes.go.
	RackQty string `bson:"r_qty,omitempty" json:"rackQty,omitempty"`
	Box     bool   `bson:"box,omitempty" json:"box,omitempty"`
	// Racks (v1.66, kept by the stats service, stats/src/records_ext.rs): a temporary rack holds overflow stock that
	// refills the others; Fills are a normal rack's refill marks, the most it held of each product line since it was
	// last full, so a sale leaves the rack short by mark − now. Declared here so saving a rack keeps them.
	Temp  bool       `bson:"tmp,omitempty" json:"temp,omitempty"`
	Fills []RackItem `bson:"fill,omitempty" json:"fills,omitempty"`
	// Products (v1.67): the product's own auto-remove weight; a stock line of it or less that nothing used for Settings'
	// time comes off the product (the stats service's productclear.rs). 0 uses Settings' default weight.
	ClearMg int64 `bson:"clr_wt,omitempty" json:"clearMg,omitempty"`
	// Orders (v1.66, kept by the stats service): the invoices that took the order's lines, a part at a time or all at
	// once (stats/src/records_ext.rs convert_order_to_invoice). Declared here so a save of the order keeps them.
	InvoiceIDs  []string `bson:"invs,omitempty" json:"invoiceIds,omitempty"`
	BoxWeightMg int64    `bson:"box_wt,omitempty" json:"boxWeightMg,omitempty"`
	SoldIn      string   `bson:"sold,omitempty" json:"soldIn,omitempty"`
	MinTouchBps int64    `bson:"min_t,omitempty" json:"minTouchBps,omitempty"`
	MaxTouchBps int64    `bson:"max_t,omitempty" json:"maxTouchBps,omitempty"`
	WeightMg    int64    `bson:"wt,omitempty" json:"weightMg,omitempty"`
	BookMg      int64    `bson:"book_wt,omitempty" json:"bookMg,omitempty"`  // a metal stock check: the computer's stock that day; WeightMg is what was weighed
	ReturnMg    int64    `bson:"ret_wt,omitempty" json:"returnMg,omitempty"` // works: the weight that came back
	NetMg       int64    `bson:"net,omitempty" json:"netMg,omitempty"`       // works: the return weight after what was taken off it, typed in
	// Works: the template it was entered from, its piece rows (pieces × rate) and its products (name,
	// weight, touch; their weights add up to WeightMg). A difference work keeps weight − return in FineMg.
	// Employees: the templates they work on (TemplateIDs).
	TemplateID  string   `bson:"tpl_id,omitempty" json:"templateId,omitempty"`
	TemplateIDs []string `bson:"tpl_ids,omitempty" json:"templateIds,omitempty"`
	// Employees: an affiliate partner (EmployeeType "affiliate") earns commission on the bills and works that name
	// them: AffInvoiceBps of a bill's value before tax by default, and per work template a percent of the work's
	// amount or a fixed amount (AffWorks). See affiliate.go.
	EmployeeType  string    `bson:"e_type,omitempty" json:"employeeType,omitempty"`
	AffInvoiceBps int64     `bson:"a_inv,omitempty" json:"affInvoiceBps,omitempty"`
	AffWorks      []AffRule `bson:"a_wks,omitempty" json:"affWorks,omitempty"`
	// Bills (invoices, retail) and works: the partner who brought them, the commission percent (a bill's own, the
	// partner's default unless set; a work's from its template's rule, 0 for a fixed amount) and the commission the
	// API worked out, negative on a sales return. A commission entry (works of Type "commission") is the partner's
	// own work for it: AffSource is the bill or work it is for.
	AffiliateID    string `bson:"aff_id,omitempty" json:"affiliateId,omitempty"`
	AffiliateBps   int64  `bson:"aff_bps,omitempty" json:"affiliateBps,omitempty"`
	AffiliatePaise int64  `bson:"aff_amt,omitempty" json:"affiliatePaise,omitempty"`
	AffSource      string `bson:"aff_src,omitempty" json:"affiliateSource,omitempty"`
	// ReminderID: an expense Annex Reminder filed when a payment was marked on that reminder (reminders.go).
	ReminderID string `bson:"rem_id,omitempty" json:"reminderId,omitempty"`
	// MeltID: a metal stock out record auto-created by the Rust Melting Process module (stats/src/melting.rs).
	MeltID    string      `bson:"melt_id,omitempty" json:"meltId,omitempty"`
	PieceRows []WorkPiece `bson:"w_pcs,omitempty" json:"pieceRows,omitempty"`
	WorkItems []WorkItem  `bson:"w_items,omitempty" json:"workItems,omitempty"`
	// RemoveStock: the work took its products' weights off their stock (workStock); editing or deleting it puts them back.
	RemoveStock bool `bson:"rm_stk,omitempty" json:"removeStock,omitempty"`
	// Works: Open while what it is paid on is not filled in yet (workOpen, worked out on every save). DoneDate: the day
	// it came back, stamped when a work saved unfinished is finished (or typed on the form), blank when it was entered
	// finished without one; these teach how long a template's works take (workdue.go). DueSent: the day its late
	// notice went out, so it goes once; cleared when the work is finished or its date changes.
	Open     bool   `bson:"open,omitempty" json:"open,omitempty"`
	DoneDate string `bson:"dn_d,omitempty" json:"doneDate,omitempty"`
	DueSent  string `bson:"due_ntf,omitempty" json:"-"`
	// Works: the product process the work does and that product (see process.go). MarkDone is sent, never
	// stored: whether saving finishes the process (the default) or leaves it in process for another work.
	ProcessID                  string `bson:"prc_id,omitempty" json:"processId,omitempty"`
	ProcessProduct             string `bson:"prc_pro,omitempty" json:"processProductId,omitempty"`
	ProcessCustomerID          string `bson:"prc_cus,omitempty" json:"processCustomerId,omitempty"`
	ProcessCustomerAmountPaise int64  `bson:"prc_c_amt,omitempty" json:"processCustomerAmountPaise,omitempty"`
	// The settlement of that customer that closed the charge: it is in their opening balance, so it no longer changes.
	ChargeSettle string `bson:"prc_c_stl,omitempty" json:"processChargeSettled,omitempty"`
	MarkDone     *bool  `bson:"-" json:"markDone,omitempty"`
	// ProcessOwn: the work has its own prices for the step's customer, picked in the price window on saving it, in place of the
	// step's customer rate: each piece row's CustomerRate a piece, ProcessGramRate a gram of net weight (the weight on a
	// difference work), and on a work with no piece rows ProcessPieces typed there × ProcessPieceRate. See ownCharge.
	ProcessOwn            bool  `bson:"prc_own,omitempty" json:"processOwn,omitempty"`
	ProcessGramRate       int64 `bson:"prc_g_rate,omitempty" json:"processGramRatePaise,omitempty"`
	ProcessGramRateMilli  int64 `bson:"prc_g_rate_m,omitempty" json:"processGramRateMilli,omitempty"`
	ProcessPieces         int64 `bson:"prc_pcs,omitempty" json:"processPieces,omitempty"`
	ProcessPieceRate      int64 `bson:"prc_p_rate,omitempty" json:"processPieceRatePaise,omitempty"`
	ProcessPieceRateMilli int64 `bson:"prc_p_rate_m,omitempty" json:"processPieceRateMilli,omitempty"`
	// Products: the steps of making them (see process.go), changed only through /records/products/:id/processes
	// and by the works that do them.
	Processes []Process `bson:"prc,omitempty" json:"processes,omitempty"`
	// Products: informational weight ranges for grouping generated barcode pieces by net weight and size.
	RangeType    string        `bson:"rng_t,omitempty" json:"rangeType,omitempty"`
	WeightRanges []WeightRange `bson:"w_rng,omitempty" json:"weightRanges,omitempty"`
	// Customers and employees: fine in the metals the company added (Settings.Metals), by name; Gold and
	// Silver have their own fields above.
	OpeningFine map[string]int64 `bson:"op_fx,omitempty" json:"openingFine,omitempty"`
	ClosingFine map[string]int64 `bson:"cl_fx,omitempty" json:"closingFine,omitempty"`
	// Customers: the amount in each metal, by name, since one metal's bills and payments never show in
	// another; OpeningPaise and ClosingPaise hold their sum. Employees keep only OpeningPaise and ClosingPaise.
	OpeningAmounts map[string]int64 `bson:"op_ax,omitempty" json:"openingAmounts,omitempty"`
	ClosingAmounts map[string]int64 `bson:"cl_ax,omitempty" json:"closingAmounts,omitempty"`
	// Products: cost estimates (see marginer.go), saved only through PUT /records/products/:id/marginers.
	Marginers []Marginer `bson:"mgn,omitempty" json:"marginers,omitempty"`
	// Employees: cost estimates of their work (see empcost.go), saved only through PUT /records/employees/:id/costs.
	EmployeeCosts []EmployeeCost `bson:"e_cst,omitempty" json:"employeeCosts,omitempty"`
	RatePaise     int64          `bson:"rate,omitempty" json:"ratePaise,omitempty"`
	RateMilli     int64          `bson:"rate_m,omitempty" json:"rateMilli,omitempty"`
	AmountPaise   int64          `bson:"amt,omitempty" json:"amountPaise,omitempty"`
	PaidPaise     int64          `bson:"paid,omitempty" json:"paidPaise,omitempty"`
	TaxBps        int64          `bson:"tax,omitempty" json:"taxBps,omitempty"`
	// TaxByPrice: a product taxed by its price (GSTSetup.PriceSlab), not by TaxBps, on bills.
	TaxByPrice    bool   `bson:"tax_bp,omitempty" json:"taxByPrice,omitempty"`
	NoTax         bool   `bson:"no_tax,omitempty" json:"noTax,omitempty"`       // invoices: a without-tax bill charges no tax on any line
	IGST          bool   `bson:"igst,omitempty" json:"igst,omitempty"`          // bills: the party was in another state when saved, so tax is IGST, not CGST + SGST
	DiscountPaise int64  `bson:"disc,omitempty" json:"discountPaise,omitempty"` // retail invoices: taken off before tax
	CustomerID    string `bson:"cus_id,omitempty" json:"customerId,omitempty"`  // the party; on works and work payments, the employee
	CustomerName  string `bson:"-" json:"customerName,omitempty"`               // the party's name, read by withNames, never stored
	InvoiceID     string `bson:"inv_id,omitempty" json:"invoiceId,omitempty"`
	PaymentID     string `bson:"pay_id,omitempty" json:"paymentId,omitempty"` // metal stock: the fine payment that made the entry
	Type          string `bson:"type,omitempty" json:"type,omitempty"`        // invoices: sales, retail, purchase, sales_return, purchase_return; works: the template; settlements: the party's kind
	Direction     string `bson:"dir,omitempty" json:"direction,omitempty"`    // payments: received or paid; metal stock: in, out or check
	// A payment's rows (Parts) are any number of cash, fine and fine cut rows, posted together; the
	// fields below hold their totals: cash (amount, methods), fine, and fine cut (fine and amount).
	Parts []PayPart `bson:"parts,omitempty" json:"parts,omitempty"`
	// Cash counter: the notes taken over the counter and the change handed back; they pay the Cash rows exactly.
	Cash        []NoteCount `bson:"cash,omitempty" json:"cash,omitempty"`
	ReturnPaise int64       `bson:"ret,omitempty" json:"returnPaise,omitempty"`
	FineMg      int64       `bson:"fine,omitempty" json:"fineMg,omitempty"`
	CutFineMg   int64       `bson:"cut_fine,omitempty" json:"cutFineMg,omitempty"`
	CutPaise    int64       `bson:"cut_amt,omitempty" json:"cutPaise,omitempty"`
	Comments    []Comment   `bson:"cmts,omitempty" json:"comments,omitempty"`
	// Retail bills: the payments taken on the bill itself, at the counter or later (see retail.go).
	Pays        []RetailPay `bson:"pays,omitempty" json:"pays,omitempty"`
	ConvertedID string      `bson:"conv_id,omitempty" json:"convertedId,omitempty"`
	// Orders: the web order (a shopping link's) that accepting made it, so the order shows its buyer, delivery
	// address and payment (Link order).
	WebOrderID string `bson:"web_ord,omitempty" json:"webOrderId,omitempty"`
	Method     string `bson:"method,omitempty" json:"method,omitempty"`
	Status     string `bson:"status,omitempty" json:"status,omitempty"`
	Date       string `bson:"date,omitempty" json:"date,omitempty"`
	DueDate    string `bson:"due,omitempty" json:"dueDate,omitempty"`
	// Orders: remind on the due date in Annex Reminder; the order keeps that reminder in step (remindlinks.go).
	Remind  bool          `bson:"remind,omitempty" json:"remind,omitempty"`
	Notes   string        `bson:"notes,omitempty" json:"notes,omitempty"`
	Lines   []Line        `bson:"lines,omitempty" json:"lines,omitempty"`
	Balance *PartyBalance `bson:"bal,omitempty" json:"balance,omitempty"` // issued invoices and payments
	// Invoices: the company on AnnexOne this one reached, its name, and when it first did (see aes.go).
	AESTo   string    `bson:"aes_to,omitempty" json:"aesTo,omitempty"`
	AESName string    `bson:"-" json:"aesName,omitempty"` // read by withNames from aes_to, never stored
	AESAt   time.Time `bson:"aes_at,omitempty" json:"-"`
	// When the company it reached said it is in its own books (see markAdded), and when it was reminded it is not
	// (see remindAES). Every save by the seller clears both, as the copy in the books may need changing.
	AESAdded *time.Time `bson:"aes_add,omitempty" json:"aesAdded,omitzero"`
	// AESAccept: the receiving business accepted this invoice, payment or order on AES (aesaccept.go), with a click
	// or a signature. Taking it back takes both businesses: one asks, the other approves. While it is accepted the
	// sender cannot change or delete it.
	AESAccept *AESAcceptance `bson:"aes_accept,omitempty" json:"aesAccept,omitempty"`
	AESRemind *time.Time     `bson:"aes_rem,omitempty" json:"-"`
	// The code of the bill the company it reached converted it into (Convert into my books, see aesConverted), shown
	// on the seller's Sent tab. That bill's deletion, "not in my books" or the invoice going elsewhere takes it off.
	AESConv string `bson:"aes_cv,omitempty" json:"aesConverted,omitempty"`
	// Invoices: the invoice another company sent this one on AES that it was converted from (Convert into my books).
	// Set only when it is made (see aesSource) and kept through edits. It is the seller's own bill in this company's
	// books, so it never goes back to that seller, or to anyone, on AES (shareInvoice, deliver).
	AESFrom string `bson:"aes_from,omitempty" json:"aesFrom,omitempty"`
	// Sent with a new invoice, never stored: the order it is made from (Convert to invoice, step by step). Saving the
	// invoice removes the invoiced lines (FromOrderLines) or completes the order if all lines were invoiced; see invoiceOrder.
	FromOrder      string `bson:"-" json:"fromOrder,omitempty"`
	FromOrderLines []int  `bson:"-" json:"fromOrderLines,omitempty"`
	// When it was made and last saved, and its deletion, stay on the server: replies carry only Rev, a tag that
	// changes with every save (see revOf), so a form can tell the record changed while it was open.
	CreatedAt time.Time  `bson:"c_at,omitempty" json:"-"`
	UpdatedAt time.Time  `bson:"u_at,omitempty" json:"-"`
	Rev       string     `bson:"-" json:"rev,omitempty"`
	IsDelete  bool       `bson:"is_delete,omitempty" json:"-"`
	DeletedAt *time.Time `bson:"d_at,omitempty" json:"-"`
	DeletedBy string     `bson:"d_by,omitempty" json:"-"`
	// Settlement (see settle.go): a settled document is left out of every list, search and edit. SettleID is
	// the settlements record that closed it, and SettledDocs how many that record closed.
	IsSettle    bool   `bson:"is_settle,omitempty" json:"-"`
	SettleID    string `bson:"stl_id,omitempty" json:"-"`
	SettledDocs int64  `bson:"stl_n,omitempty" json:"settledDocs,omitempty"`
	// Sent with an edit, never stored. Product form: stock changes as signed weights per touch, with
	// their reason. Rack form: KeepStock leaves product stock alone; Rev (above) is the rack the form opened.
	StockMoves  []Stock `bson:"-" json:"stockMoves,omitempty"`
	StockReason string  `bson:"-" json:"stockReason,omitempty"`
	KeepStock   bool    `bson:"-" json:"keepStock,omitempty"`
}

// AffRule is an affiliate partner's commission on the works of one template: a percent of the work's amount (Mode
// "pct", Value in hundredths of a percent) or a fixed amount for each work (Mode "amt", Value in paise).
type AffRule struct {
	TemplateID string `bson:"tpl,omitempty" json:"templateId"`
	Mode       string `bson:"mode,omitempty" json:"mode"`
	Value      int64  `bson:"v,omitempty" json:"value"`
}

// WorkPiece is one row of a pieces work: pieces × rate per piece (the employee's). CustomerRate is what the process's
// customer pays a piece of this row, when the work has its own prices (Record.ProcessOwn).
type WorkPiece struct {
	Name              string `bson:"name,omitempty" json:"name"`
	Pieces            int64  `bson:"pcs,omitempty" json:"pieces"`
	RatePaise         int64  `bson:"rate,omitempty" json:"ratePaise"`
	RateMilli         int64  `bson:"rate_m,omitempty" json:"rateMilli,omitempty"`
	AmountPaise       int64  `bson:"amt,omitempty" json:"amountPaise"`
	CustomerRate      int64  `bson:"c_rate,omitempty" json:"customerRatePaise,omitempty"`
	CustomerRateMilli int64  `bson:"c_rate_m,omitempty" json:"customerRateMilli,omitempty"`
}

// WorkItem is one product given out on a work, on any template (optional). ProductID: the product it was picked from;
// blank on a product typed by name that is not in the company's products (or whose product is gone), which never moves stock.
type WorkItem struct {
	ProductID string `bson:"pro_id,omitempty" json:"productId,omitempty"`
	Name      string `bson:"name,omitempty" json:"name"`
	WeightMg  int64  `bson:"wt,omitempty" json:"weightMg"`
	ReturnMg  int64  `bson:"ret,omitempty" json:"returnMg,omitempty"`
	HasReturn bool   `bson:"hret,omitempty" json:"hasReturn,omitempty"`
	Reason    string `bson:"rsn,omitempty" json:"reason,omitempty"`
	TouchBps  int64  `bson:"touch,omitempty" json:"touchBps"`
}

// Marginer is one cost estimate of a product (a version): cost lines in groups, fixed material and
// other costs, and the margins of a cash and a debit (credit) quote. A product may hold several; the
// primary one is the product's answer. Totals are never stored: the app works them out (marginTotals).
type Marginer struct {
	ID            string        `bson:"id,omitempty" json:"id"`
	Name          string        `bson:"name,omitempty" json:"name"`
	Primary       bool          `bson:"main,omitempty" json:"primary"`
	Groups        []MarginGroup `bson:"grps,omitempty" json:"groups"`
	MaterialPaise int64         `bson:"mat,omitempty" json:"materialPaise"`
	OtherPaise    int64         `bson:"oth,omitempty" json:"otherPaise"`
	CashBps       int64         `bson:"cash,omitempty" json:"cashMarginBps"`
	DebitBps      int64         `bson:"debit,omitempty" json:"debitMarginBps"`
	GSTBps        int64         `bson:"gst,omitempty" json:"gstBps"`
	PiecesPerKg   int64         `bson:"pcs_kg,omitempty" json:"piecesPerKg"`
	Notes         string        `bson:"notes,omitempty" json:"notes"`
	UpdatedAt     time.Time     `bson:"u_at,omitempty" json:"updatedAt"`
}

// MarginGroup is a heading of cost lines, such as Melting, Wax or Other.
type MarginGroup struct {
	ID    string       `bson:"id,omitempty" json:"id"`
	Name  string       `bson:"name,omitempty" json:"name"`
	Lines []MarginLine `bson:"lines,omitempty" json:"lines"`
}

// MarginLine is one cost: a weight line bills qty × rate; a piece line bills pieces × qty (the weight of
// one piece) × rate, or pieces × rate when no weight is given. Qty is in thousandths of its unit (grams,
// kgs, pieces or unit); rates are paise per unit, CreditPaise the rate on credit (0: the same). Days is
// how long the step takes.
type MarginLine struct {
	ID          string `bson:"id,omitempty" json:"id"`
	Kind        string `bson:"kind,omitempty" json:"kind"` // weight or piece
	Name        string `bson:"name,omitempty" json:"name"`
	Pieces      int64  `bson:"pcs,omitempty" json:"pieces"`
	Qty         int64  `bson:"qty,omitempty" json:"qty"`
	Unit        string `bson:"unit,omitempty" json:"unit"`
	RatePaise   int64  `bson:"rate,omitempty" json:"ratePaise"`
	RateMilli   int64  `bson:"rate_m,omitempty" json:"rateMilli,omitempty"`
	CreditPaise int64  `bson:"cr_rate,omitempty" json:"creditPaise"`
	CreditMilli int64  `bson:"cr_rate_m,omitempty" json:"creditMilli,omitempty"`
	Days        int64  `bson:"days,omitempty" json:"days"`
}

// EmployeeCost is one cost estimate of an employee (a version), as a marginer is of a product: what the employee
// costs the company (Costs: pay and other costs, each a month's, a year's or a day's), their working days in a month
// and minutes in a day, and the work they give (Outputs), so that each gram, piece or hour of it has a cost and, at
// the rate the company charges for it, a profit. One is primary. Totals are never stored: the app works them out.
type EmployeeCost struct {
	ID        string      `bson:"id,omitempty" json:"id"`
	Name      string      `bson:"name,omitempty" json:"name"`
	Primary   bool        `bson:"main,omitempty" json:"primary"`
	Days      int64       `bson:"days,omitempty" json:"daysPerMonth"`
	Minutes   int64       `bson:"mins,omitempty" json:"minutesPerDay"`
	Costs     []CostLine  `bson:"costs,omitempty" json:"costs"`
	Outputs   []EmpOutput `bson:"outs,omitempty" json:"outputs"`
	Notes     string      `bson:"notes,omitempty" json:"notes"`
	UpdatedAt time.Time   `bson:"u_at,omitempty" json:"updatedAt"`
}

// CostLine is one thing an employee costs, such as Salary, Food, Room or Bonus: an amount a month, a year or a day.
type CostLine struct {
	ID          string `bson:"id,omitempty" json:"id"`
	Name        string `bson:"name,omitempty" json:"name"`
	AmountPaise int64  `bson:"amt,omitempty" json:"amountPaise"`
	Per         string `bson:"per,omitempty" json:"per"` // month, year or day
}

// EmpOutput is one work an employee gives: how much of it in a working day spent on it alone (Qty, in thousandths
// of its unit: a gram, a piece or an hour), the share of their working time it takes (ShareBps; none on any line
// splits the time evenly), what they are paid for each unit on top of their fixed pay (PayPaise: piece work), and
// what a customer is charged for each (ChargePaise; 0: not charged on its own). TemplateID: the work template it is.
type EmpOutput struct {
	ID          string `bson:"id,omitempty" json:"id"`
	Name        string `bson:"name,omitempty" json:"name"`
	TemplateID  string `bson:"tpl,omitempty" json:"templateId"`
	Unit        string `bson:"unit,omitempty" json:"unit"` // grams, pieces or hours
	Qty         int64  `bson:"qty,omitempty" json:"qty"`
	ShareBps    int64  `bson:"share,omitempty" json:"shareBps"`
	PayPaise    int64  `bson:"pay,omitempty" json:"payPaise"`
	PayMilli    int64  `bson:"pay_m,omitempty" json:"payMilli,omitempty"`
	ChargePaise int64  `bson:"chg,omitempty" json:"chargePaise"`
	ChargeMilli int64  `bson:"chg_m,omitempty" json:"chargeMilli,omitempty"`
}

// Image is a product photo or a signature; its bytes live on disk at UPLOAD_DIR/<path> (see uploadRel).
type Image struct {
	ID       string `bson:"_id,omitempty" json:"id"`
	TenantID string `bson:"tid,omitempty" json:"-"`
	Use      string `bson:"use,omitempty" json:"use"` // products, signatures, logos or banners: the folder it is stored in
	Name     string `bson:"name,omitempty" json:"name"`
	Type     string `bson:"type,omitempty" json:"type"`
	Size     int64  `bson:"size,omitempty" json:"size"`
	Path     string `bson:"path,omitempty" json:"-"`
	// Thumb is the small copy (?size=thumb) that lists and a shop's front show; blank: the photo itself.
	Thumb     string    `bson:"thumb,omitempty" json:"-"`
	ThumbType string    `bson:"thumb_t,omitempty" json:"-"`
	CreatedAt time.Time `bson:"c_at,omitempty" json:"-"`
	CreatedBy string    `bson:"c_by,omitempty" json:"-"`
}

// Notice is one entry in a company's notifications; reading or archiving it does so for everyone in the company.
// Kind is what it is about (the notice* names below), From whom it came or whom it is about, Ref the code or
// reference it names (an invoice, an order, a report). Notices from before kinds have none: the app reads the
// kind from the page they open.
type Notice struct {
	ID       string    `bson:"_id,omitempty" json:"id"`
	TenantID string    `bson:"tid,omitempty" json:"-"`
	Kind     string    `bson:"kind,omitempty" json:"kind,omitempty"`
	Text     string    `bson:"text,omitempty" json:"text"`
	Link     string    `bson:"link,omitempty" json:"link"` // the page it opens
	From     string    `bson:"from,omitempty" json:"from,omitempty"`
	Ref      string    `bson:"ref,omitempty" json:"ref,omitempty"`
	Read     bool      `bson:"read,omitempty" json:"read"`
	Archived bool      `bson:"arch,omitempty" json:"archived,omitempty"`
	At       time.Time `bson:"at,omitempty" json:"at"`
}

// The kinds of notification. The app gives each its name, icon and filter (Notices.svelte noticeKinds).
const (
	noticeAES      = "aes"      // invoices, payments and orders between companies on AnnexOne
	noticeMatch    = "match"    // a company holds a customer's GSTIN: confirm it
	noticeProcess  = "process"  // a maker finished a step of a customer's process
	noticeOrder    = "order"    // an order from a shopping link
	noticePayment  = "payment"  // a payment link was paid, or a customer says they paid
	noticeComment  = "comment"  // a buyer commented on a product
	noticeCare     = "care"     // a customer care report or reply
	noticeProblem  = "problem"  // a problem report to AnnexOne, or its answer
	noticeDue      = "due"      // customers who have not paid for their due days
	noticeWorkDue  = "work-due" // works past their due dates
	noticeMessage  = "message"  // a message from another business
	noticeSocial   = "social"   // follows and likes on AnnexMart
	noticeSecurity = "security" // a device blocked after suspicious activity
	noticePlan     = "plan"     // the account's plan was paid for, or a transfer was not found
	noticeAccount  = "account"  // AnnexOne changed the account's plan or suspension
	noticePayout   = "payout"   // AnnexOne paid out online payments
	noticeReminder = "reminder" // Annex Reminder due or approaching
)

// Link is a page shared outside the company and opened by its token (see links.go): a shopping link
// ("shop") or one customer's account behind a user ID and password ("customer"). ExpiresAt blank: no end.
type Link struct {
	ID          string     `bson:"_id,omitempty" json:"id"`
	TenantID    string     `bson:"tid,omitempty" json:"-"`
	Type        string     `bson:"type,omitempty" json:"type"`
	Token       string     `bson:"tok,omitempty" json:"token"`
	Name        string     `bson:"name,omitempty" json:"name"`
	Active      bool       `bson:"on,omitempty" json:"active"`
	ExpiresAt   *time.Time `bson:"exp,omitempty" json:"expiresAt,omitempty"`
	BannerImage string     `bson:"b_img,omitempty" json:"bannerImage"`
	BannerTitle string     `bson:"b_t,omitempty" json:"bannerTitle"`
	BannerText  string     `bson:"b_s,omitempty" json:"bannerText"`
	// The link's About us page, and whether its Contact us page shows the business address.
	About       string `bson:"abt,omitempty" json:"about"`
	ShowAddress bool   `bson:"s_addr,omitempty" json:"showAddress"`
	// What search engines and shared links showed of a shopping link (before AnnexOne Cloud): its description (up to 300
	// characters), search words, and NoIndex to keep it out of search altogether.
	Description string   `bson:"desc,omitempty" json:"description"`
	Keywords    []string `bson:"kw,omitempty" json:"keywords"`
	NoIndex     bool     `bson:"no_idx,omitempty" json:"noIndex"`
	// A shopping link's web address from before AnnexOne Cloud, unique across companies. Its address opens nothing now.
	Slug string `bson:"site,omitempty" json:"slug"`
	// Kind is what a shopping link sells: retail (a price a piece, no wastage or touch, paid at checkout) or wholesale
	// (by weight and touch, variants and quantity prices; the business confirms the price). Blank, links saved before
	// kinds, is wholesale. Pay is how a retail order is paid: online (on PhonePe at checkout, through AnnexOne's
	// gateway), both (the buyer chooses) or later (the business collects it). NoComments turns buyers' comments off.
	Kind       string `bson:"kind,omitempty" json:"kind"`
	Pay        string `bson:"pay,omitempty" json:"pay"`
	NoComments bool   `bson:"no_cmt,omitempty" json:"noComments"`
	// Shopping links: one metal, and its chosen products, else a product group, else all of them. Show is
	// what visitors see of each product (linkFields).
	Metal      Metal    `bson:"c,omitempty" json:"metal"`
	Group      string   `bson:"grp,omitempty" json:"group"`
	ProductIDs []string `bson:"pro_ids,omitempty" json:"productIds"`
	// Categories: the link shows the metal's products in these AnnexOne categories (a link names products, categories
	// or a group, one of them).
	Categories []string `bson:"cats,omitempty" json:"categories"`
	Show       []string `bson:"show" json:"show"` // stored even when empty: nothing ticked is a choice
	// Customer links: whose account, and the user ID and password the business gave them. Stamp changes
	// with either, which ends sessions signed in with the old ones.
	CustomerID   string    `bson:"cus_id,omitempty" json:"customerId"`
	CustomerName string    `bson:"-" json:"customerName"`
	Login        string    `bson:"login,omitempty" json:"login"`
	PasswordHash string    `bson:"pwd_h,omitempty" json:"-"`
	Stamp        string    `bson:"stamp,omitempty" json:"-"`
	Views        int64     `bson:"views,omitempty" json:"views"`
	Orders       int64     `bson:"orders,omitempty" json:"orders"`
	CreatedAt    time.Time `bson:"c_at,omitempty" json:"createdAt"`
	UpdatedAt    time.Time `bson:"u_at,omitempty" json:"-"`
	CreatedBy    string    `bson:"c_by,omitempty" json:"-"`
}

// WebBuyer is who placed a web order, as they gave it.
type WebBuyer struct {
	Name     string `bson:"name,omitempty" json:"name"`
	Business string `bson:"bus_n,omitempty" json:"business"`
	Phone    string `bson:"phone,omitempty" json:"phone"`
	Email    string `bson:"email,omitempty" json:"email"`
	Address  string `bson:"addr,omitempty" json:"address"`
	City     string `bson:"city,omitempty" json:"city"`
	State    string `bson:"state,omitempty" json:"state"`
	GSTIN    string `bson:"gstin,omitempty" json:"gstin"`
}

// WebLine is one product of a web order; a touch of 0 means the visitor could not choose one. A line of a variant names
// it; PricePaise is a piece's price when the link knew it (always on a retail link), and AmountPaise the line's.
type WebLine struct {
	ProductID   string `bson:"pro_id,omitempty" json:"productId"`
	Name        string `bson:"name,omitempty" json:"name"`
	Code        string `bson:"code,omitempty" json:"code"`
	VariantID   string `bson:"var_id,omitempty" json:"variantId,omitempty"`
	Variant     string `bson:"var,omitempty" json:"variant,omitempty"`
	TouchBps    int64  `bson:"touch,omitempty" json:"touchBps"`
	WeightMg    int64  `bson:"wt,omitempty" json:"weightMg"`
	Pieces      int64  `bson:"pcs,omitempty" json:"pieces"`
	PricePaise  int64  `bson:"price,omitempty" json:"pricePaise,omitempty"`
	AmountPaise int64  `bson:"amt,omitempty" json:"amountPaise,omitempty"`
	Note        string `bson:"note,omitempty" json:"note"`
}

// WebPay is a web order paid online through AnnexOne's PhonePe gateway (splits.go): each try is a PhonePe order of its
// own (Orders, newest last), State pending until one completes (paid), failed, or refunded when the business turns
// the order down.
type WebPay struct {
	AmountPaise int64     `bson:"amt" json:"amountPaise"`
	Orders      []string  `bson:"ords,omitempty" json:"-"`
	URL         string    `bson:"url,omitempty" json:"-"` // the newest try's PhonePe page, while it is open
	TriedAt     time.Time `bson:"t_at,omitempty" json:"-"`
	State       string    `bson:"st" json:"state"`
	Paid        *PaidBy   `bson:"paid,omitempty" json:"paid,omitempty"`
	Order       string    `bson:"ord,omitempty" json:"-"` // the try that was paid
	CheckedAt   time.Time `bson:"chk,omitempty" json:"-"`
	RefundID    string    `bson:"rf,omitempty" json:"-"`
	// Gateway: razorpay or phonepe when it was paid on the business's own account through a site of the old site builder
	// (before AnnexOne Cloud); blank on AnnexOne's PhonePe. AnnexOne no longer checks or refunds those.
	Gateway string `bson:"gw,omitempty" json:"gateway,omitempty"`
}

// WebOrder is an order placed on a shopping link. It waits here, outside the books, until the team
// accepts it, which makes an order record (OrderID); until then a stranger's form touches no customer or stock.
// Match says how the buyer is known: customer and annex mean they signed in, so it is certain; gstin, phone
// and email are what the system found to match, for the team to check; blank is a new buyer.
type WebOrder struct {
	ID       string `bson:"_id,omitempty" json:"id"`
	TenantID string `bson:"tid,omitempty" json:"-"`
	Code     string `bson:"code,omitempty" json:"code"`
	Track    string `bson:"trk,omitempty" json:"track"`
	LinkID   string `bson:"lnk_id,omitempty" json:"linkId"`
	LinkName string `bson:"lnk_n,omitempty" json:"linkName"`
	Metal    Metal  `bson:"c,omitempty" json:"metal"`
	// new, accepted or rejected; unpaid while an online payment is awaited (new once paid).
	Status       string    `bson:"status,omitempty" json:"status"`
	Kind         string    `bson:"kind,omitempty" json:"kind"` // the link's: retail or wholesale (blank)
	TotalPaise   int64     `bson:"total,omitempty" json:"totalPaise,omitempty"`
	Pay          *WebPay   `bson:"pay,omitempty" json:"pay,omitempty"`
	Buyer        WebBuyer  `bson:"buyer,omitempty" json:"buyer"`
	Note         string    `bson:"note,omitempty" json:"note"`
	Lines        []WebLine `bson:"lines,omitempty" json:"lines"`
	Match        string    `bson:"match,omitempty" json:"match"`
	CustomerID   string    `bson:"cus_id,omitempty" json:"customerId"`
	CustomerName string    `bson:"-" json:"customerName"`
	AnnexName    string    `bson:"aes_n,omitempty" json:"annexName"` // the AnnexOne company that signed in
	OrderID      string    `bson:"ord_id,omitempty" json:"orderId"`
	OrderCode    string    `bson:"-" json:"orderCode"`
	Reason       string    `bson:"why,omitempty" json:"reason"` // why it was rejected
	CreatedAt    time.Time `bson:"c_at,omitempty" json:"createdAt"`
	UpdatedAt    time.Time `bson:"u_at,omitempty" json:"-"`
	// Never stored: how far the accepted order has got.
	OrderStatus string `bson:"-" json:"orderStatus,omitempty"`
	// ShopperID: the shop account that placed it (shoppers.go). BuyerTID: the AnnexOne company that signed in to place
	// it, whose Orders → Sent lists it.
	ShopperID string `bson:"shp,omitempty" json:"shopperId,omitempty"`
	BuyerTID  string `bson:"by_tid,omitempty" json:"-"`
}

// TicketMessage is one message of a care ticket: From is customer or team.
type TicketMessage struct {
	ID   string    `bson:"id,omitempty" json:"id"`
	From string    `bson:"from,omitempty" json:"from"`
	By   string    `bson:"by,omitempty" json:"by"`
	Text string    `bson:"text,omitempty" json:"text"`
	At   time.Time `bson:"at,omitempty" json:"at"`
}

// Ticket is a customer's report to a business (see care.go); Track opens it without an account.
type Ticket struct {
	ID        string          `bson:"_id,omitempty" json:"id"`
	TenantID  string          `bson:"tid,omitempty" json:"-"`
	Code      string          `bson:"code,omitempty" json:"code"`
	Track     string          `bson:"trk,omitempty" json:"track"`
	Topic     string          `bson:"topic,omitempty" json:"topic"`
	Status    string          `bson:"status,omitempty" json:"status"` // open, working or resolved
	Name      string          `bson:"name,omitempty" json:"name"`
	Phone     string          `bson:"phone,omitempty" json:"phone"`
	Email     string          `bson:"email,omitempty" json:"email"`
	LinkID    string          `bson:"lnk_id,omitempty" json:"linkId,omitempty"`
	LinkName  string          `bson:"lnk_n,omitempty" json:"linkName"`
	Messages  []TicketMessage `bson:"msgs,omitempty" json:"messages"`
	CreatedAt time.Time       `bson:"c_at,omitempty" json:"createdAt"`
	UpdatedAt time.Time       `bson:"u_at,omitempty" json:"-"`
}
type AuditChange struct {
	Field  string `bson:"field,omitempty" json:"field"`
	Before any    `bson:"before,omitempty" json:"before"`
	After  any    `bson:"after,omitempty" json:"after"`
}
type Audit struct {
	ID         string    `bson:"_id,omitempty" json:"id"`
	TenantID   string    `bson:"tid,omitempty" json:"-"`
	Actor      string    `bson:"actor,omitempty" json:"actor"`
	ActorID    string    `bson:"act_id,omitempty" json:"actorId"`
	ActorEmail string    `bson:"act_em,omitempty" json:"actorEmail"`
	ActorRole  string    `bson:"act_role,omitempty" json:"actorRole"`
	Action     string    `bson:"action,omitempty" json:"action"`
	Entity     string    `bson:"entity,omitempty" json:"entity"`
	RecordID   string    `bson:"rec_id,omitempty" json:"recordId"`
	Detail     string    `bson:"detail,omitempty" json:"detail"`
	At         time.Time `bson:"at,omitempty" json:"at"`
	// Kept on the server, never sent: the request, the browser and the whole record before and after (its
	// changes are sent). Owners and administrators see who, when, from which address and what changed.
	RequestID string         `bson:"req_id,omitempty" json:"-"`
	IP        string         `bson:"ip,omitempty" json:"ip"`
	UserAgent string         `bson:"ua,omitempty" json:"-"`
	Method    string         `bson:"method,omitempty" json:"-"`
	Path      string         `bson:"path,omitempty" json:"-"`
	Before    map[string]any `bson:"before,omitempty" json:"-"`
	After     map[string]any `bson:"after,omitempty" json:"-"`
	Changes   []AuditChange  `bson:"changes,omitempty" json:"changes"`
	// Master: made on the master console (master.go). The app's own activity log leaves these out; the master console lists them.
	Master bool `bson:"mst,omitempty" json:"master,omitempty"`
	// Company: the company's name, filled in for the master console's list of every company's activity; never stored.
	Company string `bson:"-" json:"company,omitempty"`
}

// Backup is a zip of the whole database under BACKUP_DIR/database/<id>.zip (Whole), or, made before, of one
// company's data and files under BACKUP_DIR/<company>/<id>.zip (see backup.go). TenantID is the company a company
// backup holds, or the root account's company that started a whole one.
type Backup struct {
	ID        string    `bson:"_id,omitempty" json:"id"`
	TenantID  string    `bson:"tid,omitempty" json:"-"`
	Whole     bool      `bson:"all,omitempty" json:"whole"`
	Company   string    `bson:"co_n,omitempty" json:"company,omitempty"` // a company backup's company, by name
	Status    string    `bson:"status,omitempty" json:"status"`          // running, ready or failed
	Auto      bool      `bson:"auto,omitempty" json:"auto"`
	Size      int64     `bson:"size,omitempty" json:"size"`
	Counts    bson.M    `bson:"counts,omitempty" json:"counts"`
	Error     string    `bson:"err,omitempty" json:"error,omitempty"`
	CreatedAt time.Time `bson:"c_at,omitempty" json:"createdAt"`
	CreatedBy string    `bson:"c_by,omitempty" json:"-"`
	ByName    string    `bson:"by_n,omitempty" json:"createdByName"`
}
