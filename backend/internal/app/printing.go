package app

import (
	"bytes"
	"context"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"log"
	"math"
	"net/http"
	"slices"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"github.com/redis/go-redis/v9"
	"go.mongodb.org/mongo-driver/v2/bson"
	"annexprime/backend/internal/docdb"
	"annexprime/backend/internal/docdb/options"
)

// Printing with AnnexOne Desktop, the Windows desktop app beside a shop's printers. The app signs in once
// (printer.go) and keeps a stream open to /api/desktop/events; the web app sends it print jobs here (its Instant
// Print). A job is either ready content (html, text, receipt, image, pdf, raw), above all the PDF the web app built,
// or one of the two built-in product label layouts with the data its variables name (printvars.go). The web app's
// side is /api/printing/*: the company's printing computers, its jobs and the two layouts.

// PrintingDevice is a computer running AnnexOne Desktop for a company. It is made when the app signs in (by the
// app's install ID, cid, so signing in again on the same computer keeps it) and holds the printer token's hash.
type PrintingDevice struct {
	ID             string            `bson:"_id,omitempty" json:"id"`
	TenantID       string            `bson:"tid,omitempty" json:"-"`
	ClientID       string            `bson:"cid,omitempty" json:"-"`
	Name           string            `bson:"name,omitempty" json:"name"`
	Hostname       string            `bson:"hostname,omitempty" json:"hostname"`
	OS             string            `bson:"os,omitempty" json:"os"`
	IP             string            `bson:"ip,omitempty" json:"ip"`
	Version        string            `bson:"ver,omitempty" json:"version"`
	Printers       []PrinterInfo     `bson:"printers,omitempty" json:"printers"`
	DefaultPrinter string            `bson:"def_printer,omitempty" json:"defaultPrinter"`
	IsDefault      bool              `bson:"is_def,omitempty" json:"isDefault"`
	Ports          []string          `bson:"ports,omitempty" json:"ports,omitempty"`
	PortConfig     *DevicePortConfig `bson:"port_cfg,omitempty" json:"portConfig,omitempty"`
	LastInput      *DeviceInput      `bson:"last_in,omitempty" json:"lastInput,omitempty"`
	// UserID: who signed the app in (UserName is read by its ID for replies, never stored), and when.
	UserID     string    `bson:"uid,omitempty" json:"userId,omitempty"`
	UserName   string    `bson:"-" json:"userName,omitempty"`
	SignedInAt time.Time `bson:"in_at,omitempty" json:"signedInAt,omitzero"`
	// TokenHash is the SHA-256 of its printer token; none once the app signed out (Connected false).
	TokenHash string    `bson:"tok_h,omitempty" json:"-"`
	Connected bool      `bson:"-" json:"connected"`
	Online    bool      `bson:"-" json:"online"`
	LastSeen  time.Time `bson:"seen,omitempty" json:"lastSeen,omitzero"`
	CreatedAt time.Time `bson:"c_at,omitempty" json:"createdAt,omitzero"`
}

// PrinterInfo is a printer installed on a printing computer, as the app reports it.
type PrinterInfo struct {
	Name      string `bson:"name" json:"name"`
	IsDefault bool   `bson:"is_def,omitempty" json:"isDefault"`
	Status    string `bson:"status,omitempty" json:"status"`
	Kind      string `bson:"kind,omitempty" json:"kind"` // label, receipt, document or virtual
}

// DevicePortConfig holds the hardware serial/COM port configuration on a PrintingDevice.
type DevicePortConfig struct {
	Port       string `bson:"port,omitempty" json:"port"`          // e.g. "COM3"
	BaudRate   int    `bson:"baud,omitempty" json:"baudRate"`      // e.g. 9600
	Open       bool   `bson:"open,omitempty" json:"open"`          // whether port is currently open
	TrimMode   string `bson:"trim_mode,omitempty" json:"trimMode"` // "auto", "slice", "regex", "prefix_suffix"
	SliceStart int    `bson:"slice_s,omitempty" json:"sliceStart"` // e.g. 0
	SliceEnd   int    `bson:"slice_e,omitempty" json:"sliceEnd"`   // e.g. 8
	Regex      string `bson:"regex,omitempty" json:"regex"`        // regex pattern
	Unit       string `bson:"unit,omitempty" json:"unit"`          // "g", "kg", "pcs"
	// The device as made in AnnexOne Desktop (2026-11-26): its name and what each line of a reading is.
	Name  string           `bson:"name,omitempty" json:"name,omitempty"`
	Lines []DevicePortLine `bson:"lines,omitempty" json:"lines,omitempty"`
}

// DevicePortLine is one line of a scale's reading: weight, unitWeight, pieces or other, and its label.
type DevicePortLine struct {
	Field string `bson:"f" json:"field"`
	Label string `bson:"l,omitempty" json:"label,omitempty"`
}

// DeviceInput represents real-time data received from a hardware port (scale, scanner, sensor). Kind says what sends it,
// "scale" or "scanner" (AnnexOne Desktop's Scale & scanner page), as the plan opens each on its own (Weighing scale,
// Barcode scanner); blank, from an app before 1.7, is a scale.
type DeviceInput struct {
	DeviceID     string    `bson:"dev_id,omitempty" json:"deviceId"`
	DeviceName   string    `bson:"dev_name,omitempty" json:"deviceName,omitempty"`
	Port         string    `bson:"port" json:"port"`
	RawValue     string    `bson:"raw" json:"rawValue"`
	TrimmedValue string    `bson:"trimmed" json:"trimmedValue"`
	NumericValue float64   `bson:"num,omitempty" json:"numericValue,omitempty"`
	Unit         string    `bson:"unit,omitempty" json:"unit,omitempty"`
	Kind         string    `bson:"kind,omitempty" json:"kind,omitempty"`
	Timestamp    time.Time `bson:"at" json:"timestamp"`
	// A scale that sends several lines a reading (2026-11-26): the device made in AnnexOne Desktop and each line's
	// value, such as weight, unit weight and pieces. NumericValue stays the weight, as forms read it.
	Scale  string        `bson:"scale,omitempty" json:"scale,omitempty"`
	Values []DeviceValue `bson:"vals,omitempty" json:"values,omitempty"`
}

// DeviceValue is one line of a scale's reading. Field: weight, unitWeight, pieces or other.
type DeviceValue struct {
	Field   string  `bson:"f" json:"field"`
	Label   string  `bson:"l,omitempty" json:"label,omitempty"`
	Trimmed string  `bson:"t" json:"trimmedValue"`
	Numeric float64 `bson:"n,omitempty" json:"numericValue,omitempty"`
	Unit    string  `bson:"u,omitempty" json:"unit,omitempty"`
}

// cleanDeviceValues keeps up to 6 lines of a reading, each a known field with short text.
func cleanDeviceValues(in []DeviceValue) []DeviceValue {
	out := []DeviceValue{}
	for _, v := range in[:min(len(in), 6)] {
		if v.Field != "weight" && v.Field != "unitWeight" && v.Field != "pieces" {
			v.Field = "other"
		}
		v.Label, v.Trimmed, v.Unit = shortText(strings.TrimSpace(v.Label), 30), shortText(strings.TrimSpace(v.Trimmed), 60), shortText(strings.TrimSpace(v.Unit), 8)
		if math.IsNaN(v.Numeric) || math.IsInf(v.Numeric, 0) {
			v.Numeric = 0
		}
		out = append(out, v)
	}
	return out
}

// PrintJob is one print job for one printing computer, in the shape AnnexOne Desktop reads (its jobs.js).
// Status: queued (the computer was offline; sent when it connects), sent, received (held in the app for a person to
// print), printing, printed, failed or cancelled.
type PrintJob struct {
	ID        string           `bson:"_id,omitempty" json:"id"`
	TenantID  string           `bson:"tid,omitempty" json:"-"`
	DeviceID  string           `bson:"dev,omitempty" json:"deviceId"`
	Printer   string           `bson:"printer,omitempty" json:"printer,omitempty"`
	Type      string           `bson:"type,omitempty" json:"type"` // layout, html, text, receipt, image, pdf, raw
	Title     string           `bson:"title,omitempty" json:"title"`
	AutoPrint bool             `bson:"auto,omitempty" json:"autoPrint"`
	Copies    int              `bson:"copies,omitempty" json:"copies,omitempty"`
	Page      *PrintPageConfig `bson:"page,omitempty" json:"page,omitempty"`
	Content   string           `bson:"content,omitempty" json:"content,omitempty"`
	URL       string           `bson:"url,omitempty" json:"url,omitempty"`
	// File: the job's PDF or picture was sent with it (the web app's own PDF of a bill, say) and waits in
	// printing_files; the app downloads it from /api/desktop/jobs/:id/file with its token. FileType is its type.
	File     bool            `bson:"file,omitempty" json:"file,omitempty"`
	FileType string          `bson:"f_type,omitempty" json:"fileType,omitempty"`
	Size     int64           `bson:"size,omitempty" json:"size,omitempty"`
	Layout   *PrintingLayout `bson:"layout,omitempty" json:"layout,omitempty"`
	// Data is stored as its JSON (DataJSON): its keys are the sender's, which MongoDB field names may not hold.
	Data      any       `bson:"-" json:"data,omitempty"`
	DataJSON  string    `bson:"data,omitempty" json:"-"`
	Status    string    `bson:"status,omitempty" json:"status"`
	Error     string    `bson:"err,omitempty" json:"error,omitempty"`
	By        string    `bson:"by,omitempty" json:"createdBy,omitempty"`
	CreatedAt time.Time `bson:"c_at,omitempty" json:"createdAt"`
	UpdatedAt time.Time `bson:"u_at,omitempty" json:"updatedAt,omitzero"`
}

// unpack reads a stored job's data back.
func (j *PrintJob) unpack() {
	if j.DataJSON != "" && j.Data == nil {
		var data any
		if json.Unmarshal([]byte(j.DataJSON), &data) == nil {
			j.Data = data
		}
	}
}

// PrintPageConfig is a ready job's page (html, text, image, pdf); a layout job's page is its layout.
type PrintPageConfig struct {
	Size        string        `bson:"size,omitempty" json:"size,omitempty"` // A4, A5, Receipt80, Receipt58, Label50x25…
	Width       float64       `bson:"w,omitempty" json:"width,omitempty"`
	Height      float64       `bson:"h,omitempty" json:"height,omitempty"`
	Orientation string        `bson:"ori,omitempty" json:"orientation,omitempty"`
	Margins     MarginsConfig `bson:"mrg,omitempty" json:"margins"`
}

// MarginsConfig is a page's margins in mm.
type MarginsConfig struct {
	Top    float64 `bson:"t" json:"top"`
	Right  float64 `bson:"r" json:"right"`
	Bottom float64 `bson:"b" json:"bottom"`
	Left   float64 `bson:"l" json:"left"`
}

// PrintingLayout is a label drawn in millimetres: elements placed on a page of one layout type (printvars.go),
// printing that type's variables. There are only the two built in (presetLayouts), the product tag and the product
// barcode; IsDefault marks the one a job that names no layout prints with (the tag).
type LayoutFont struct {
	Name    string `bson:"name" json:"name"`
	DataURL string `bson:"data" json:"dataUrl"`
}

type PrintingLayout struct {
	ID          string          `bson:"_id,omitempty" json:"id"`
	TenantID    string          `bson:"tid,omitempty" json:"-"`
	Name        string          `bson:"name,omitempty" json:"name"`
	Type        string          `bson:"type,omitempty" json:"type"`
	Paper       string          `bson:"paper,omitempty" json:"paper"` // label, roll or sheet
	WidthMm     float64         `bson:"w_mm,omitempty" json:"widthMm"`
	HeightMm    float64         `bson:"h_mm,omitempty" json:"heightMm"` // 0: as tall as what it prints (a roll)
	Margins     MarginsConfig   `bson:"mrg" json:"margins"`
	IsDefault   bool            `bson:"is_def,omitempty" json:"isDefault"`
	Preset      bool            `bson:"-" json:"preset,omitempty"`
	Hidden      bool            `bson:"-" json:"hidden,omitempty"` // a built-in the company removed from its list
	Elements    []LayoutElement `bson:"elements,omitempty" json:"elements"`
	FontFamily  string          `bson:"font,omitempty" json:"fontFamily,omitempty"`
	Fonts       []LayoutFont    `bson:"fonts,omitempty" json:"fonts,omitempty"`
	Background  string          `bson:"bg,omitempty" json:"background,omitempty"`
	Description string          `bson:"desc,omitempty" json:"description,omitempty"`
	UseForType  bool            `bson:"use_type,omitempty" json:"useForType,omitempty"`
	Variables   []LayoutVar     `bson:"vars,omitempty" json:"variables,omitempty"`
	LabelProps  *LabelProps     `bson:"lp,omitempty" json:"labelProps,omitempty"`
	UpdatedBy   string          `bson:"u_by,omitempty" json:"updatedBy,omitempty"`
	CreatedAt   time.Time       `bson:"c_at,omitempty" json:"createdAt,omitzero"`
	UpdatedAt   time.Time       `bson:"u_at,omitempty" json:"updatedAt,omitzero"`
}

// LabelProps holds optional thermal label printer parameters stored on a label layout.
type LabelProps struct {
	Mode        string  `bson:"mode,omitempty" json:"mode,omitempty"`               // auto | tsclib | tspl | zpl | driver
	DPI         int     `bson:"dpi,omitempty" json:"dpi,omitempty"`                 // 203 | 300 | 600
	MediaType   string  `bson:"media,omitempty" json:"mediaType,omitempty"`         // gap | blinemark | continuous
	GapMm       float64 `bson:"gap,omitempty" json:"gapMm,omitempty"`               // gap or black-mark height in mm
	GapOffsetMm float64 `bson:"gap_off,omitempty" json:"gapOffsetMm,omitempty"`     // gap/mark offset in mm
	Speed       float64 `bson:"speed,omitempty" json:"speed,omitempty"`             // print speed (1-12 ips)
	Density     int     `bson:"density,omitempty" json:"density,omitempty"`         // darkness (0-15)
	Direction   string  `bson:"dir,omitempty" json:"direction,omitempty"`           // "0" | "1"
	Mirror      bool    `bson:"mirror,omitempty" json:"mirror,omitempty"`           // horizontal mirror
	ReferenceX  int     `bson:"ref_x,omitempty" json:"referenceX,omitempty"`        // origin X offset in dots
	ReferenceY  int     `bson:"ref_y,omitempty" json:"referenceY,omitempty"`        // origin Y offset in dots
	OffsetMm    float64 `bson:"off,omitempty" json:"offsetMm,omitempty"`            // media stop offset in mm
	ShiftX      int     `bson:"sh_x,omitempty" json:"shiftX,omitempty"`             // fine X shift in dots
	ShiftY      int     `bson:"sh_y,omitempty" json:"shiftY,omitempty"`             // fine Y shift in dots
	Peel        string  `bson:"peel,omitempty" json:"peel,omitempty"`               // off | on | tear | cutter
	Columns     int     `bson:"cols,omitempty" json:"columns,omitempty"`            // labels across (1-4)
	ColumnGapMm float64 `bson:"col_gap,omitempty" json:"columnGapMm,omitempty"`     // gap between columns in mm
	Rotate      int     `bson:"rot,omitempty" json:"rotate,omitempty"`              // 0 | 90 | 180 | 270
	Dither      bool    `bson:"dither,omitempty" json:"dither,omitempty"`           // Floyd-Steinberg halftone
}

// LayoutElement is one thing on a layout, placed in mm from the page's top left corner.
//   - text: Value, which may name variables as {{key}} ("Net: {{netWeight}} g").
//   - field: Label, then the variable Field's value, then Suffix ("Net Wt : 4.510 g").
//   - qrcode, barcode: a QR code or barcode of the variable Field, or of Value (with {{key}}) when Field is blank.
//   - table: the list variable Field, one row an item, in Columns.
//   - line (along its longer side), box, ellipse: drawn Stroke mm thick.
//   - image: the picture at the URL Value or in the variable Field.
type LayoutElement struct {
	ID            string        `bson:"id" json:"id"`
	Type          string        `bson:"type" json:"type"`
	Field         string        `bson:"field,omitempty" json:"field,omitempty"`
	Label         string        `bson:"label,omitempty" json:"label,omitempty"`
	Value         string        `bson:"val,omitempty" json:"value,omitempty"`
	Suffix        string        `bson:"suf,omitempty" json:"suffix,omitempty"`
	X             float64       `bson:"x" json:"x"`
	Y             float64       `bson:"y" json:"y"`
	Width         float64       `bson:"w" json:"width"`
	Height        float64       `bson:"h" json:"height"`
	FontSize      float64       `bson:"font_size,omitempty" json:"fontSize,omitempty"` // points
	FontWeight    string        `bson:"weight,omitempty" json:"fontWeight,omitempty"`  // normal or bold
	Align         string        `bson:"align,omitempty" json:"align,omitempty"`        // left, center or right
	Rotate        int           `bson:"rot,omitempty" json:"rotate,omitempty"`         // 0, 90, 180 or 270
	Stroke        float64       `bson:"stroke,omitempty" json:"stroke,omitempty"`      // line and box, mm
	Upper         bool          `bson:"upper,omitempty" json:"upper,omitempty"`        // capital letters
	BarcodeType   string        `bson:"barcode_type,omitempty" json:"barcodeType,omitempty"`
	ShowValue     bool          `bson:"show_val,omitempty" json:"showValue,omitempty"` // barcode: its text under the bars
	Columns       []TableColumn `bson:"cols,omitempty" json:"columns,omitempty"`
	Name          string        `bson:"name,omitempty" json:"name,omitempty"`
	FontFamily    string        `bson:"font,omitempty" json:"fontFamily,omitempty"`
	Italic        bool          `bson:"italic,omitempty" json:"italic,omitempty"`
	Underline     bool          `bson:"ul,omitempty" json:"underline,omitempty"`
	Color         string        `bson:"color,omitempty" json:"color,omitempty"`
	Valign        string        `bson:"valign,omitempty" json:"valign,omitempty"`
	LineHeight    float64       `bson:"lh,omitempty" json:"lineHeight,omitempty"`
	LetterSpacing float64       `bson:"ls,omitempty" json:"letterSpacing,omitempty"`
	LabelBold     bool          `bson:"lbold,omitempty" json:"labelBold,omitempty"`
	Fill          string        `bson:"fill,omitempty" json:"fill,omitempty"`
	BorderWidth   float64       `bson:"bw,omitempty" json:"borderWidth,omitempty"`
	BorderColor   string        `bson:"bc,omitempty" json:"borderColor,omitempty"`
	BorderStyle   string        `bson:"bs,omitempty" json:"borderStyle,omitempty"`
	Radius        float64       `bson:"rad,omitempty" json:"radius,omitempty"`
	Padding       float64       `bson:"pad,omitempty" json:"padding,omitempty"`
	Opacity       float64       `bson:"op,omitempty" json:"opacity,omitempty"`
	StrokeColor   string        `bson:"sc,omitempty" json:"strokeColor,omitempty"`
	StrokeStyle   string        `bson:"ss,omitempty" json:"strokeStyle,omitempty"`
	Ecc           string        `bson:"ecc,omitempty" json:"ecc,omitempty"`
	TableBorder   string        `bson:"tb,omitempty" json:"tableBorder,omitempty"`
	HeaderFill    string        `bson:"hf,omitempty" json:"headerFill,omitempty"`
	HeaderColor   string        `bson:"hc,omitempty" json:"headerColor,omitempty"`
	HeaderBold    bool          `bson:"hb,omitempty" json:"headerBold,omitempty"`
	Zebra         string        `bson:"zebra,omitempty" json:"zebra,omitempty"`
	Fit           string        `bson:"fit,omitempty" json:"fit,omitempty"`
	ShowIf        string        `bson:"show_if,omitempty" json:"showIf,omitempty"`
	Hidden        bool          `bson:"hidden,omitempty" json:"hidden,omitempty"`
	Locked        bool          `bson:"locked,omitempty" json:"locked,omitempty"`
}

// TableColumn is one column of a table element: an item variable, its heading and its share of the width (%).
type TableColumn struct {
	Field string  `bson:"field" json:"field"`
	Label string  `bson:"label,omitempty" json:"label"`
	Width float64 `bson:"w,omitempty" json:"width"`
	Align string  `bson:"align,omitempty" json:"align,omitempty"`
}

// printerEvent is a message on a printing computer's channel: e names the stream's event (job, layouts, revoked).
type printerEvent struct {
	E string `json:"e"`
	D any    `json:"d,omitempty"`
}

func (a *App) printDeviceKey(tid, deviceID string) string {
	return "annexprime:" + a.cfg.Database + ":print:device:" + tid + ":" + deviceID
}

// printBeatKey lives while the computer's heartbeats keep coming (printerBeatTTL).
func (a *App) printBeatKey(tid, deviceID string) string {
	return a.printDeviceKey(tid, deviceID) + ":beat"
}

func (a *App) printChannel(tid, deviceID string) string {
	return "annexprime:" + a.cfg.Database + ":print:chan:" + tid + ":" + deviceID
}

func (a *App) printBroadcastChannel(tid string) string {
	return "annexprime:" + a.cfg.Database + ":print:chan:" + tid + ":broadcast"
}

func (a *App) printInputChannel(tid string) string {
	return "annexprime:" + a.cfg.Database + ":print:input:" + tid
}

// toPrinter sends an event to one printing computer's stream (deviceID) or to all of the company's (blank); it
// says how many streams heard it.
func (a *App) toPrinter(ctx context.Context, tid, deviceID, event string, data any) (int64, error) {
	payload, err := json.Marshal(printerEvent{E: event, D: data})
	if err != nil {
		return 0, err
	}
	channel := a.printBroadcastChannel(tid)
	if deviceID != "" {
		channel = a.printChannel(tid, deviceID)
	}
	return a.redis.Publish(ctx, channel, payload).Result()
}

// ----- printing computers (the web app's Settings → Printing) -----

// withPrinterState fills what a device reply reads but does not store: who signed it in, and whether it holds a
// token and has its stream open now.
func (a *App) withPrinterState(ctx context.Context, list []PrintingDevice) {
	ids := make([]string, 0, len(list))
	for _, d := range list {
		ids = append(ids, d.UserID)
	}
	names := a.lookup(ctx, "users", "name", bson.M{}, ids)
	online := a.onlineDevices(ctx, list)
	for i := range list {
		list[i].UserName = names[list[i].UserID]
		list[i].Connected = list[i].TokenHash != ""
		list[i].Online = online[i] && list[i].Connected
	}
}

// onlineDevices says, in one Redis round trip, which of the computers are online now: their live stream is open
// and their heartbeat is recent (printerBeatDefault says why the stream alone is not enough).
func (a *App) onlineDevices(ctx context.Context, list []PrintingDevice) []bool {
	out := make([]bool, len(list))
	if len(list) == 0 {
		return out
	}
	pipe := a.redis.Pipeline()
	streams, beats := make([]*redis.IntCmd, len(list)), make([]*redis.IntCmd, len(list))
	for i, d := range list {
		streams[i] = pipe.Exists(ctx, a.printDeviceKey(d.TenantID, d.ID))
		beats[i] = pipe.Exists(ctx, a.printBeatKey(d.TenantID, d.ID))
	}
	_, _ = pipe.Exec(ctx)
	for i := range list {
		out[i] = streams[i].Val() > 0 && beats[i].Val() > 0
	}
	return out
}

// listPrintingDevices: GET /printing/devices.
func (a *App) listPrintingDevices(c *gin.Context) {
	ctx := c.Request.Context()
	var list []PrintingDevice
	cur, err := a.db.Collection("printing_devices").Find(ctx, bson.M{"tid": tenant(c)}, options.Find().SetSort(bson.D{{Key: "name", Value: 1}}))
	if err == nil {
		err = cur.All(ctx, &list)
	}
	if err != nil {
		dbError(c, err)
		return
	}
	if list == nil {
		list = []PrintingDevice{}
	}
	a.withPrinterState(ctx, list)
	ok(c, 200, fmt.Sprintf("%d printing computer(s)", len(list)), list)
}

// setDefaultPrintingDevice: POST /printing/devices/:id/default {defaultPrinter}: the computer (and its printer) jobs
// go to when they name none.
func (a *App) setDefaultPrintingDevice(c *gin.Context) {
	if !requireWrite(c, "printing") {
		return
	}
	var in struct {
		DefaultPrinter string `json:"defaultPrinter"`
	}
	_ = c.ShouldBindJSON(&in)
	tid, id, ctx := tenant(c), c.Param("id"), c.Request.Context()
	var dev PrintingDevice
	if err := a.db.Collection("printing_devices").FindOne(ctx, bson.M{"_id": id, "tid": tid}).Decode(&dev); err != nil {
		dbError(c, err)
		return
	}
	set := bson.M{"is_def": true}
	if in.DefaultPrinter != "" {
		if !slices.ContainsFunc(dev.Printers, func(p PrinterInfo) bool { return p.Name == in.DefaultPrinter }) {
			fail(c, 400, dev.Name+" has no printer named "+in.DefaultPrinter)
			return
		}
		set["def_printer"] = in.DefaultPrinter
	}
	err := a.tx(ctx, func(ctx context.Context) error {
		if _, e := a.db.Collection("printing_devices").UpdateMany(ctx, bson.M{"tid": tid, "_id": bson.M{"$ne": id}}, bson.M{"$unset": bson.M{"is_def": ""}}); e != nil {
			return e
		}
		if _, e := a.db.Collection("printing_devices").UpdateOne(ctx, bson.M{"_id": id, "tid": tid}, bson.M{"$set": set}); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "set default printer", "printing_devices", id, dev.Name+" prints jobs that name no computer", nil, set)
	})
	if err != nil {
		dbError(c, err)
		return
	}
	ok(c, 200, dev.Name+" is the default printing computer", nil)
}

// deletePrintingDevice: DELETE /printing/devices/:id removes a printing computer; its token goes with it, so the app
// there is signed out at once and has to sign in again.
func (a *App) deletePrintingDevice(c *gin.Context) {
	if !requireWrite(c, "printing") {
		return
	}
	tid, id, ctx := tenant(c), c.Param("id"), c.Request.Context()
	var dev PrintingDevice
	if err := a.db.Collection("printing_devices").FindOneAndDelete(ctx, bson.M{"_id": id, "tid": tid}).Decode(&dev); err != nil {
		dbError(c, err)
		return
	}
	_, _ = a.toPrinter(ctx, tid, id, "revoked", gin.H{"message": "This computer was removed from " + actor(c).Name + "'s printing settings."})
	_ = a.redis.Del(ctx, a.printDeviceKey(tid, id)).Err()
	if err := a.auditChange(ctx, c, "removed printer", "printing_devices", id, "Removed the printing computer "+dev.Name, dev, nil); err != nil {
		log.Printf("printing: audit of removing %s failed: %v", id, err)
	}
	ok(c, 200, dev.Name+" removed; AnnexOne Desktop there is signed out", nil)
}

// ----- print jobs -----

// targetDevice is the printing computer a job goes to: the one it names, else the company's default, else one
// online now, else any that is signed in.
func (a *App) targetDevice(ctx context.Context, tid, id string) (PrintingDevice, error) {
	var dev PrintingDevice
	devices := a.db.Collection("printing_devices")
	if id != "" {
		if err := devices.FindOne(ctx, bson.M{"_id": id, "tid": tid}).Decode(&dev); err != nil {
			return dev, err
		}
		if dev.TokenHash == "" {
			return dev, businessError(dev.Name + " is signed out of AnnexOne Desktop; sign in there again")
		}
		return dev, nil
	}
	signedIn := bson.M{"tid": tid, "tok_h": bson.M{"$gt": ""}}
	if err := devices.FindOne(ctx, merge(signedIn, bson.M{"is_def": true})).Decode(&dev); err == nil {
		return dev, nil
	}
	var all []PrintingDevice
	cur, err := devices.Find(ctx, signedIn, options.Find().SetSort(bson.D{{Key: "seen", Value: -1}}).SetLimit(20))
	if err == nil {
		err = cur.All(ctx, &all)
	}
	if err != nil {
		return dev, err
	}
	for i, on := range a.onlineDevices(ctx, all) {
		if on {
			return all[i], nil
		}
	}
	if len(all) > 0 {
		return all[0], nil
	}
	return dev, businessError("No computer is signed in to AnnexOne Desktop. Install it beside your printer and sign in there.")
}

// deliverJob saves a job and sends it to its computer's stream; a computer offline gets it when it connects
// (printerEvents sends what waited).
func (a *App) deliverJob(ctx context.Context, job *PrintJob) error {
	if job.Data != nil {
		data, err := json.Marshal(job.Data)
		if err != nil {
			return businessError("The print job's data is not valid")
		}
		job.DataJSON = string(data)
	}
	job.Status, job.CreatedAt = "queued", time.Now().UTC()
	if _, err := a.db.Collection("printing_jobs").InsertOne(ctx, job); err != nil {
		return err
	}
	heard, err := a.toPrinter(ctx, job.TenantID, job.DeviceID, "job", job)
	if err != nil {
		log.Printf("printing: sending job %s failed (it waits for the computer to reconnect): %v", job.ID, err)
		return nil
	}
	if heard > 0 {
		// Only while it is still queued: the app may have reported it printed already.
		_, _ = a.db.Collection("printing_jobs").UpdateOne(ctx, bson.M{"_id": job.ID, "status": "queued"}, bson.M{"$set": bson.M{"status": "sent", "u_at": time.Now().UTC()}})
		job.Status = "sent"
	}
	return nil
}

var readyJobTypes = []string{"html", "text", "receipt", "image", "pdf", "raw"}

// maxPrintFile is the largest PDF or picture a print job carries (a bill's PDF is a few hundred KB).
const maxPrintFile = 10 << 20

// printFile reads a job's base64 file (plain, or a data: URL) and says what it is; only PDFs and pictures print.
func printFile(kind, b64 string) ([]byte, string, error) {
	if _, rest, found := strings.Cut(b64, ";base64,"); found && strings.HasPrefix(b64, "data:") {
		b64 = rest
	}
	data, err := base64.StdEncoding.DecodeString(strings.Join(strings.Fields(b64), ""))
	if err != nil {
		return nil, "", businessError("The print job's file is not valid base64")
	}
	if len(data) > maxPrintFile {
		return nil, "", businessError("The file is over 10 MB; print a shorter period or fewer pages")
	}
	mime := http.DetectContentType(data)
	switch {
	case kind == "pdf" && bytes.HasPrefix(data, []byte("%PDF-")):
		return data, "application/pdf", nil
	case kind == "image" && (mime == "image/png" || mime == "image/jpeg" || mime == "image/gif" || mime == "image/webp"):
		return data, mime, nil
	}
	return nil, "", businessError("A " + kind + " job's file must be a " + map[bool]string{true: "PDF", false: "PNG, JPEG, GIF or WebP picture"}[kind == "pdf"])
}

// printFileDoc is a job's file, kept beside its job for two days (TTL on c_at) while the app downloads it.
type printFileDoc struct {
	ID        string    `bson:"_id"`
	TenantID  string    `bson:"tid"`
	DeviceID  string    `bson:"dev"`
	Type      string    `bson:"type"`
	Data      []byte    `bson:"data"`
	CreatedAt time.Time `bson:"c_at"`
}

// submitPrintJob: POST /printing/jobs prints on a printing computer. Either a layout, by layoutId or by layoutType
// (the type's default layout), with data from a record ({record: {kind, id}}) and the job's own data over it; or
// ready content: {type: html|text|raw, content}, {type: receipt, data}, {type: image|pdf, url} or {type: image|pdf,
// base64}: the file itself, such as the PDF the web app shows for a bill, which the app prints as it is.
func (a *App) submitPrintJob(c *gin.Context) {
	if actor(c).Role == "viewer" {
		fail(c, 403, "Your role does not allow printing")
		return
	}
	var in struct {
		DeviceID    string           `json:"deviceId"`
		Printer     string           `json:"printer"`
		PrinterName string           `json:"printerName"`
		Type        string           `json:"type"`
		Title       string           `json:"title"`
		AutoPrint   *bool            `json:"autoPrint"`
		Copies      int              `json:"copies"`
		Page        *PrintPageConfig `json:"page"`
		Content     string           `json:"content"`
		URL         string           `json:"url"`
		Base64      string           `json:"base64"`
		Data        map[string]any   `json:"data"`
		LayoutID    string           `json:"layoutId"`
		LayoutType  string           `json:"layoutType"`
		Record      *struct {
			Kind string `json:"kind"`
			ID   string `json:"id"`
		} `json:"record"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid print job", err)
		return
	}
	tid, ctx := tenant(c), c.Request.Context()
	var file *printFileDoc
	job := PrintJob{ID: "JOB-" + strings.ToUpper(uuid.NewString()[:8]), TenantID: tid, Type: strings.ToLower(strings.TrimSpace(in.Type)), Title: strings.TrimSpace(in.Title), AutoPrint: in.AutoPrint == nil || *in.AutoPrint, Copies: min(99, max(1, in.Copies)), By: actor(c).Name}
	if len(job.Title) > 120 {
		job.Title = job.Title[:120]
	}
	if in.LayoutID != "" || in.LayoutType != "" || job.Type == "layout" {
		layout, err := a.findLayout(ctx, tid, in.LayoutID, in.LayoutType)
		if err != nil {
			operationError(c, err)
			return
		}
		data := map[string]any{}
		if in.Record != nil && in.Record.ID != "" {
			if !requireRead(c, in.Record.Kind) {
				return
			}
			if data, err = a.layoutData(ctx, c, layout.Type, in.Record.Kind, in.Record.ID); err != nil {
				operationError(c, err)
				return
			}
		} else {
			var company Company
			if err = a.readCompany(ctx, tid, &company); err != nil {
				dbError(c, err)
				return
			}
			data = businessData(company, actor(c).Name)
		}
		for k, v := range in.Data {
			data[k] = v
		}
		job.Type, job.Layout, job.Data = "layout", &layout, data
		if job.Title == "" {
			job.Title = layout.Name
			for _, k := range []string{"number", "name"} {
				if s, _ := data[k].(string); s != "" {
					job.Title += " · " + s
					break
				}
			}
		}
	} else {
		switch {
		case !slices.Contains(readyJobTypes, job.Type):
			fail(c, 400, "Send a layoutId or layoutType, or a type of "+strings.Join(readyJobTypes, ", "))
			return
		case (job.Type == "html" || job.Type == "text" || job.Type == "raw") && in.Content == "":
			fail(c, 400, "A "+job.Type+" job needs its content")
			return
		case job.Type == "receipt" && len(in.Data) == 0:
			fail(c, 400, "A receipt job needs its data")
			return
		case (job.Type == "image" || job.Type == "pdf") && in.Base64 == "" && !strings.HasPrefix(in.URL, "https://") && !strings.HasPrefix(in.URL, "http://"):
			fail(c, 400, "An "+job.Type+" job needs the file (base64) or its http(s) address")
			return
		}
		if in.Base64 != "" && (job.Type == "image" || job.Type == "pdf") {
			data, mime, err := printFile(job.Type, in.Base64)
			if err != nil {
				operationError(c, err)
				return
			}
			file = &printFileDoc{ID: job.ID, TenantID: tid, Type: mime, Data: data}
			job.File, job.FileType, job.Size, in.URL = true, mime, int64(len(data)), ""
		}
		job.Content, job.URL, job.Page = in.Content, in.URL, in.Page
		// A page lies portrait or landscape; the web app sends a PDF's own sheet, so a landscape bill prints landscape.
		if p := job.Page; p != nil && p.Orientation != "" && p.Orientation != "landscape" {
			p.Orientation = "portrait"
		}
		if in.Data != nil {
			job.Data = in.Data
		}
		if job.Title == "" {
			job.Title = strings.ToUpper(job.Type[:1]) + job.Type[1:]
		}
	}
	dev, err := a.targetDevice(ctx, tid, in.DeviceID)
	if err != nil {
		operationError(c, err)
		return
	}
	job.DeviceID, job.Printer = dev.ID, cmpOr(in.Printer, in.PrinterName, dev.DefaultPrinter)
	if file != nil {
		// The file first: the app asks for it as soon as the job reaches it.
		file.DeviceID, file.CreatedAt = dev.ID, time.Now().UTC()
		if _, err = a.files.Collection("printing_files").InsertOne(ctx, file); err != nil {
			dbError(c, err)
			return
		}
	}
	if err = a.deliverJob(ctx, &job); err != nil {
		operationError(c, err)
		return
	}
	message := "Sent to " + dev.Name
	if job.Printer != "" {
		message += " · " + job.Printer
	}
	if job.Status == "queued" {
		message = dev.Name + " is offline; the job prints when it connects"
	}
	ok(c, 200, message, job)
}

// updatePrintRoutes: PATCH /company {printRoutes: {invoice, payment, statement, label}} saves the computer and printer
// Instant Print sends each kind of document to. Print itself always opens the browser's print dialog.
func (a *App) updatePrintRoutes(c *gin.Context) {
	if !requireWrite(c, "printing") {
		return
	}
	var in PrintRoutes
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid print settings", err)
		return
	}
	tid, ctx := tenant(c), c.Request.Context()
	for _, route := range []*PrintRoute{&in.Invoice, &in.Payment, &in.Statement, &in.Label} {
		route.DeviceID, route.Printer = strings.TrimSpace(route.DeviceID), shortText(route.Printer, 200)
		if route.DeviceID == "" {
			continue
		}
		var dev PrintingDevice
		if err := a.db.Collection("printing_devices").FindOne(ctx, bson.M{"_id": route.DeviceID, "tid": tid}).Decode(&dev); err != nil {
			if errors.Is(err, docdb.ErrNoDocuments) {
				fail(c, 400, "That printing computer is no longer there; choose another")
				return
			}
			dbError(c, err)
			return
		}
		if route.Printer != "" && !slices.ContainsFunc(dev.Printers, func(p PrinterInfo) bool { return p.Name == route.Printer }) {
			fail(c, 400, dev.Name+" has no printer named "+route.Printer)
			return
		}
	}
	var after Company
	err := a.tx(ctx, func(ctx context.Context) error {
		var before Company
		if e := a.readCompany(ctx, tid, &before); e != nil {
			return e
		}
		after = before
		after.PrintRoutes = &in
		if _, e := a.db.Collection("companies").UpdateOne(ctx, bson.M{"_id": tid}, bson.M{"$set": bson.M{"p_rt": in}}); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "updated print routes", "companies", tid, after.Name, before.PrintRoutes, in)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	ok(c, 200, "Printing saved", after)
}

// cmpOr is the first of values that is not blank.
func cmpOr(values ...string) string {
	for _, v := range values {
		if v != "" {
			return v
		}
	}
	return ""
}

// ----- layouts -----

// el and fieldEl build the built-in layouts' elements.
func el(id, typ, field string, x, y, w, h float64) LayoutElement {
	return LayoutElement{ID: id, Type: typ, Field: field, X: x, Y: y, Width: w, Height: h}
}

func fieldEl(id, field, label string, x, y, w, h, size float64, bold bool, align string) LayoutElement {
	e := el(id, "field", field, x, y, w, h)
	e.Label, e.FontSize, e.Align = label, size, align
	if bold {
		e.FontWeight = "bold"
	}
	return e
}

// The built-in layouts are a product's two labels, both 50 × 25 mm: the QR label, what Instant print QR code prints unless
// the company made a layout of its own for products (Settings → Printing → Products, or a layout AnnexOne Desktop uses for
// the type), and the barcode label (Code 128 of the product's QR code value, which is its code unless it holds a barcode of
// its own), what Instant print barcode prints.
const (
	productTagLayout     = "preset-product-50x25"
	productBarcodeLayout = "preset-product-barcode-50x25"
)

// presetLayouts are the built-in layouts, the only ones there are: the product QR label first (the type's default), then
// the product barcode label.
func presetLayouts() []PrintingLayout {
	m := func(v float64) MarginsConfig { return MarginsConfig{Top: v, Right: v, Bottom: v, Left: v} }
	tail := fieldEl("p9", "size", "SIZE ", 45.6, 0, 4.4, 25, 6, true, "center")
	tail.Rotate = 270
	rule := el("p8", "line", "", 45.2, 0, 0.3, 25)
	rule.Stroke = 0.3
	barcode := el("k3", "barcode", "qrCode", 3, 14, 44, 9)
	barcode.BarcodeType, barcode.ShowValue = "CODE128", true
	return []PrintingLayout{
		{
			ID: productTagLayout, Name: "Product QR label 50 × 25 mm", Type: "product", Paper: "label", WidthMm: 50, HeightMm: 25, IsDefault: true, Preset: true,
			Elements: []LayoutElement{
				fieldEl("p1", "name", "", 1, 0.8, 44, 4.6, 10, true, "center"),
				fieldEl("p2", "grossWeight", "Gross Wt :", 1, 6.5, 30, 3.6, 7, false, "left"),
				fieldEl("p3", "lessWeight", "Less Wt :", 1, 10.2, 30, 3.6, 7, false, "left"),
				fieldEl("p4", "netWeight", "Net Wt :", 1, 13.9, 30, 3.6, 7, true, "left"),
				fieldEl("p5", "mark", "", 1, 19.2, 30, 4.4, 10, true, "center"),
				el("p6", "qrcode", "qrCode", 32.5, 6.2, 11, 11),
				fieldEl("p7", "code", "", 31.5, 18, 13, 3, 5.5, false, "center"),
				rule,
				tail,
			},
		},
		{
			ID: productBarcodeLayout, Name: "Product barcode label 50 × 25 mm", Type: "product", Paper: "label", WidthMm: 50, HeightMm: 25, Margins: m(1), Preset: true,
			Elements: []LayoutElement{
				fieldEl("k1", "name", "", 2, 1.5, 46, 5, 9, true, "center"),
				fieldEl("k2", "netWeight", "Net ", 2, 7.5, 22, 4, 7, false, "left"),
				fieldEl("k4", "touch", "Touch ", 26, 7.5, 22, 4, 7, false, "right"),
				barcode,
			},
		},
	}
}

// findLayout is a layout by its ID, built in or the company's own (printpages.go); with none, the first of typeKey's
// (the product tag for products).
func (a *App) findLayout(ctx context.Context, tid, id, typeKey string) (PrintingLayout, error) {
	if id == "" && typeKey == "" {
		return PrintingLayout{}, businessError("Name the layout to print with")
	}
	list, err := a.allLayouts(ctx, tid)
	if err != nil {
		return PrintingLayout{}, err
	}
	if id != "" {
		for _, p := range list {
			if p.ID == id {
				return p, nil
			}
		}
		return PrintingLayout{}, businessError("That layout is no longer there; choose another, or print the PDF")
	}
	for _, p := range list {
		if !p.Preset && p.UseForType && p.Type == typeKey {
			return p, nil
		}
	}
	for _, p := range list {
		if p.Type == typeKey {
			return p, nil
		}
	}
	return PrintingLayout{}, businessError("That layout is no longer there; choose another, or print the PDF")
}

// ----- hardware device & COM port input (weighing scales, scanners) -----

// controlDevicePort: POST /api/printing/devices/:id/port sends "open" or "close" command to desktop agent.
// When "open", desktop agent connects to the specified COM port and starts streaming readings.
func (a *App) controlDevicePort(c *gin.Context) {
	if !requireWrite(c, "printing") {
		return
	}
	id, tid, ctx := c.Param("id"), tenant(c), c.Request.Context()
	var in struct {
		Action     string `json:"action"` // "open" or "close"
		Port       string `json:"port"`   // e.g. "COM3"
		BaudRate   int    `json:"baudRate"`
		TrimMode   string `json:"trimMode"`
		SliceStart int    `json:"sliceStart"`
		SliceEnd   int    `json:"sliceEnd"`
		Regex      string `json:"regex"`
		Unit       string `json:"unit"`
	}
	if err := c.ShouldBindJSON(&in); err != nil || (in.Action != "open" && in.Action != "close") {
		fail(c, 400, "Action must be 'open' or 'close'")
		return
	}
	if in.BaudRate <= 0 {
		in.BaudRate = 9600
	}
	if in.TrimMode == "" {
		in.TrimMode = "auto"
	}
	if in.Unit == "" {
		in.Unit = "g"
	}

	var dev PrintingDevice
	_ = a.db.Collection("printing_devices").FindOne(ctx, bson.M{"_id": id, "tid": tid}).Decode(&dev)
	cfg := &DevicePortConfig{
		Port:       in.Port,
		BaudRate:   in.BaudRate,
		Open:       in.Action == "open",
		TrimMode:   in.TrimMode,
		SliceStart: in.SliceStart,
		SliceEnd:   in.SliceEnd,
		Regex:      in.Regex,
		Unit:       in.Unit,
	}
	if dev.PortConfig != nil {
		cfg.Name = dev.PortConfig.Name
		cfg.Lines = dev.PortConfig.Lines
		if cfg.Port == "" {
			cfg.Port = dev.PortConfig.Port
		}
	}
	_, _ = a.db.Collection("printing_devices").UpdateOne(ctx,
		bson.M{"_id": id, "tid": tid},
		bson.M{"$set": bson.M{"port_cfg": cfg, "seen": time.Now().UTC()}},
	)

	// Send remote command via SSE to the desktop agent
	heard, err := a.toPrinter(ctx, tid, id, "port_command", gin.H{
		"action":     in.Action,
		"port":       in.Port,
		"baudRate":   in.BaudRate,
		"trimMode":   in.TrimMode,
		"sliceStart": in.SliceStart,
		"sliceEnd":   in.SliceEnd,
		"regex":      in.Regex,
		"unit":       in.Unit,
	})
	if err != nil {
		fail(c, 503, "Could not reach device message broker")
		return
	}

	msg := fmt.Sprintf("Port %s command sent to device", in.Action)
	if heard == 0 {
		msg += " (Device is currently offline; command queued for reconnection)"
	}
	a.changed(tid, "printing", "")
	ok(c, 200, msg, cfg)
}

// printerDeviceInput: POST /api/desktop/input receives serial device readings from AnnexOne Desktop.
func (a *App) printerDeviceInput(c *gin.Context) {
	dev := printerOf(c)
	var in DeviceInput
	if err := c.ShouldBindJSON(&in); err != nil || in.Port == "" {
		fail(c, 400, "Port and input value required")
		return
	}
	// A scale's weight needs Weighing scale in the plan, a scanner's code Barcode scanner (plans.go desktopParts).
	need := "scale"
	if in.Kind == "scanner" {
		need = "barcode"
	} else {
		in.Kind = "scale"
	}
	access, err := a.accessOf(c)
	if err != nil {
		fail(c, 503, "Could not check your plan; try again in a moment")
		return
	}
	if !access.has(need) {
		fail(c, 402, "Your plan ("+access.Plan+") does not include "+featureLabel(need)+". Ask AnnexOne to change your plan.")
		return
	}
	ctx := c.Request.Context()
	in.DeviceID = dev.ID
	in.DeviceName = dev.Name
	in.Timestamp = time.Now().UTC()
	in.Scale, in.Values = shortText(strings.TrimSpace(in.Scale), 60), cleanDeviceValues(in.Values)

	// Update device's last input in Mongo
	_, _ = a.db.Collection("printing_devices").UpdateOne(ctx,
		bson.M{"_id": dev.ID, "tid": dev.TenantID},
		bson.M{"$set": bson.M{"last_in": in, "seen": time.Now().UTC()}},
	)

	// Publish to company's live input SSE channel
	payload, err := json.Marshal(in)
	if err == nil {
		_, _ = a.redis.Publish(ctx, a.printInputChannel(dev.TenantID), payload).Result()
	}

	ok(c, 200, "Device input received", in)
}

// printerUpdatePorts: POST /api/desktop/ports updates the list of detected serial ports from the desktop app.
func (a *App) printerUpdatePorts(c *gin.Context) {
	dev := printerOf(c)
	var in struct {
		Ports      []string          `json:"ports"`
		PortConfig *DevicePortConfig `json:"portConfig,omitempty"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		fail(c, 400, "Ports list required")
		return
	}
	ctx := c.Request.Context()
	up := bson.M{"ports": in.Ports, "seen": time.Now().UTC()}
	if in.PortConfig != nil {
		up["port_cfg"] = in.PortConfig
	}
	_, err := a.db.Collection("printing_devices").UpdateOne(ctx,
		bson.M{"_id": dev.ID, "tid": dev.TenantID},
		bson.M{"$set": up},
	)
	if err != nil {
		dbError(c, err)
		return
	}
	a.changed(dev.TenantID, "printing", "")
	ok(c, 200, "Ports updated", nil)
}

// printerNotices: GET /api/desktop/notices returns recent unread reminder and company notices so AnnexOne Desktop
// can pop Windows notifications for due reminders even if the desktop app was closed when they fired.
func (a *App) printerNotices(c *gin.Context) {
	dev := printerOf(c)
	ctx := c.Request.Context()
	cur, err := a.db.Collection("notices").Find(ctx,
		bson.M{"tid": dev.TenantID, "arch": bson.M{"$ne": true}, "read": bson.M{"$ne": true}},
		options.Find().SetSort(bson.D{{Key: "at", Value: -1}, {Key: "_id", Value: 1}}).SetLimit(25),
	)
	if err != nil {
		dbError(c, err)
		return
	}
	var rows []Notice
	if err = cur.All(ctx, &rows); err != nil {
		dbError(c, err)
		return
	}
	out := make([]gin.H, 0, len(rows))
	for _, n := range rows {
		out = append(out, gin.H{
			"id":    n.ID,
			"kind":  n.Kind,
			"title": noticeTitle(n),
			"body":  n.Text,
			"link":  n.Link,
			"from":  n.From,
			"ref":   n.Ref,
			"at":    n.At,
		})
	}
	ok(c, 200, fmt.Sprintf("%d unread notices", len(out)), out)
}

// sendDeviceInput: POST /api/printing/input lets the web app push manual scale/scanner data.
func (a *App) sendDeviceInput(c *gin.Context) {
	tid, ctx := tenant(c), c.Request.Context()
	var in DeviceInput
	if err := c.ShouldBindJSON(&in); err != nil {
		fail(c, 400, "Device input payload required")
		return
	}
	if in.DeviceID == "" {
		in.DeviceID = "WEB-MANUAL"
		in.DeviceName = "Manual Device Entry"
	}
	if in.Port == "" {
		in.Port = "VIRTUAL"
	}
	in.Timestamp = time.Now().UTC()
	if in.TrimmedValue == "" && in.RawValue != "" {
		in.TrimmedValue = strings.TrimSpace(in.RawValue)
	}

	payload, err := json.Marshal(in)
	if err == nil {
		_, _ = a.redis.Publish(ctx, a.printInputChannel(tid), payload).Result()
	}
	ok(c, 200, "Input broadcasted to SSE stream", in)
}

// deviceInputStream: GET /api/printing/input/stream streams live device readings (scale weight, barcodes) to the browser.
func (a *App) deviceInputStream(c *gin.Context) {
	tid, ctx := tenant(c), c.Request.Context()
	c.Header("Content-Type", "text/event-stream")
	c.Header("Cache-Control", "no-cache")
	c.Header("Connection", "keep-alive")
	c.Header("X-Accel-Buffering", "no")
	c.Status(http.StatusOK)

	inChan, leaveChan, err := a.live.join(ctx, a.printInputChannel(tid))
	if err != nil {
		fail(c, 503, "Live input stream is unavailable; check that Redis is running")
		return
	}
	defer leaveChan()

	_, _ = c.Writer.WriteString(": connected\nretry: 3000\n\n")
	c.Writer.Flush()

	ping := time.NewTicker(15 * time.Second)
	defer ping.Stop()

	for {
		select {
		case <-ctx.Done():
			return
		case <-ping.C:
			_, _ = c.Writer.WriteString(": ping\n\n")
			c.Writer.Flush()
		case payload, ok := <-inChan:
			if !ok {
				return
			}
			_, _ = fmt.Fprintf(c.Writer, "event: device_input\ndata: %s\n\n", payload)
			c.Writer.Flush()
		}
	}
}
